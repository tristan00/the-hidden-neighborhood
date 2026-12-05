use sim::map::{centroid, BuildingKind, FenceMaterial, MapData, Vec2, WallKind};

const EVERGREEN_DEFAULT: f64 = 0.22;
const STREET_COHERENCE: f64 = 0.75;
const STONE_PALETTE: [[u8; 3]; 4] = [[164, 158, 146], [150, 146, 138], [176, 168, 152], [142, 138, 132]];
const RENDER_PALETTE: [[u8; 3]; 5] = [[226, 220, 206], [218, 210, 194], [232, 228, 218], [212, 204, 188], [220, 216, 206]];

fn area_kind(kind: BuildingKind) -> area::BuildingKind {
    match kind {
        BuildingKind::House => area::BuildingKind::House,
        BuildingKind::Terrace => area::BuildingKind::Terrace,
        BuildingKind::Apartments => area::BuildingKind::Apartments,
        BuildingKind::Shop => area::BuildingKind::Shop,
        BuildingKind::School => area::BuildingKind::School,
        BuildingKind::Restaurant => area::BuildingKind::Restaurant,
        BuildingKind::Shed => area::BuildingKind::Shed,
        BuildingKind::Garage => area::BuildingKind::Garage,
        BuildingKind::Greenhouse => area::BuildingKind::Greenhouse,
        BuildingKind::Other => area::BuildingKind::Other,
    }
}

pub fn height(kind: BuildingKind, storeys: Option<f32>) -> f32 {
    if let Some(s) = storeys.filter(|s| *s > 0.0) {
        return (s.floor().max(1.0) * 3.0 + 1.0).clamp(2.5, 300.0);
    }
    area_kind(kind).default_height()
}

fn unit(mut h: u64) -> f64 {
    h ^= h >> 29;
    h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h ^= h >> 32;
    h = h.wrapping_mul(0x94D0_49BB_1331_11EB);
    h ^= h >> 31;
    (h % 10_000) as f64 / 10_000.0
}

fn spot(p: Vec2, salt: u64) -> u64 {
    ((p.x * 3.1).floor() as i64 as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ ((p.y * 2.3).floor() as i64 as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F) ^ salt
}

pub fn evergreens(m: &mut MapData) {
    let share = m.ecology.as_ref().and_then(|e| e.evergreen_share).map(f64::from).unwrap_or(EVERGREEN_DEFAULT);
    let at: Vec<(Vec2, bool)> = m.trees.iter().map(|t| {
        let p = m.props[t.prop as usize].pos;
        (p, m.roads.iter().any(|w| sim::map::dist_to_way(p, w) < w.width * 0.5 + 4.0))
    }).collect();
    for (t, (p, street)) in m.trees.iter_mut().zip(at) {
        if street || t.palm || t.leaf_type.is_some() || t.leaf_cycle.is_some() || t.genus.is_some() {
            continue;
        }
        let narrow = t.height_measured && t.crown_radius_m < 0.25 * t.height_m;
        if unit(spot(p, 4241)) < share * if narrow { 2.5 } else { 1.0 } {
            t.leaf_type = Some(sim::map::LeafType::Needleleaved);
        }
    }
}

fn wall(kind: BuildingKind, r: f64) -> WallKind {
    match kind {
        BuildingKind::Greenhouse => WallKind::Glass,
        BuildingKind::House | BuildingKind::Terrace | BuildingKind::Apartments => {
            if r < 0.35 { WallKind::Plaster } else if r < 0.70 { WallKind::Brick } else if r < 0.90 { WallKind::Wood } else { WallKind::Stone }
        }
        _ => kind.default_wall(),
    }
}

fn framed(b: &sim::map::Building, usual: WallKind) -> WallKind {
    use area::Frame;
    match (b.frame, usual) {
        (Some(Frame::Masonry), WallKind::Wood | WallKind::Metal) => WallKind::Brick,
        (Some(Frame::Wood), WallKind::Stone | WallKind::Concrete | WallKind::Metal) => WallKind::Wood,
        (Some(Frame::Manufactured), _) => WallKind::Metal,
        (Some(Frame::Concrete), WallKind::Wood) => WallKind::Concrete,
        _ => usual,
    }
}

fn pick_palette(palette: &[[u8; 3]], r: f64) -> [u8; 3] {
    palette[(r * 7919.0) as usize % palette.len()]
}

fn find(parent: &mut [usize], mut i: usize) -> usize {
    while parent[i] != i {
        parent[i] = parent[parent[i]];
        i = parent[i];
    }
    i
}

fn attached_groups(m: &MapData) -> Vec<usize> {
    let n = m.buildings.len();
    let mut parent: Vec<usize> = (0..n).collect();
    let boxes: Vec<(Vec2, Vec2)> = m.buildings.iter().map(|b| sim::map::bbox(&b.footprint)).collect();
    let joins = |b: &sim::map::Building| !matches!(b.kind, BuildingKind::Shed | BuildingKind::Greenhouse);
    for i in 0..n {
        for j in i + 1..n {
            let ((a0, a1), (b0, b1)) = (boxes[i], boxes[j]);
            if a0.x > b1.x + 0.3 || b0.x > a1.x + 0.3 || a0.y > b1.y + 0.3 || b0.y > a1.y + 0.3 || !joins(&m.buildings[i]) || !joins(&m.buildings[j]) {
                continue;
            }
            if crate::fill::shares_wall(&m.buildings[i].footprint, &m.buildings[j].footprint, 4) {
                let (ri, rj) = (find(&mut parent, i), find(&mut parent, j));
                parent[ri.max(rj)] = ri.min(rj);
            }
        }
    }
    (0..n).map(|i| find(&mut parent, i)).collect()
}

fn street_key(m: &MapData, p: Vec2) -> u64 {
    let Some((ri, w)) = m.roads.iter().enumerate().filter(|(_, w)| !w.service).min_by(|a, b| sim::map::dist_to_way(p, a.1).total_cmp(&sim::map::dist_to_way(p, b.1))) else { return 0 };
    let side = w.points.windows(2).min_by(|a, b| sim::map::dist_seg(p, a[0], a[1]).total_cmp(&sim::map::dist_seg(p, b[0], b[1]))).map_or(0, |s| ((s[1] - s[0]).cross(p - s[0]) > 0.0) as u64);
    let name = w.name.as_deref().map_or(ri as u64, |n| n.bytes().fold(0xCBF2_9CE4_8422_2325u64, |a, c| (a ^ c as u64).wrapping_mul(0x100_0000_01B3)));
    name.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ side
}

pub fn rural(m: &MapData) -> bool {
    let homes = m.buildings.iter().filter(|b| matches!(b.kind, BuildingKind::House | BuildingKind::Terrace)).count();
    let open: f32 = m.areas.iter().filter(|a| a.kind.green() || a.kind == sim::map::AreaKind::Water).map(|a| sim::map::signed_area(&a.polygon).abs()).sum();
    let built: f32 = m.buildings.iter().map(|b| sim::map::signed_area(&b.footprint).abs()).sum();
    homes < 15 || built < 0.12 * (m.width * m.height - open).max(1.0)
}

pub fn materials(m: &mut MapData, wall_known: &[bool], _roof_known: &[bool]) {
    let group = attached_groups(m);
    let n = m.buildings.len();
    let home = |b: &sim::map::Building| matches!(b.kind, BuildingKind::House | BuildingKind::Terrace | BuildingKind::Apartments);
    let observed: Vec<(BuildingKind, Vec2, WallKind)> = (0..n).filter(|&i| wall_known[i] && home(&m.buildings[i])).map(|i| (m.buildings[i].kind, centroid(&m.buildings[i].footprint), m.buildings[i].wall)).collect();
    let year_of = |m: &MapData, i: usize| m.buildings[i].year.unwrap_or_else(|| {
        let c = centroid(&m.buildings[i].footprint);
        m.lots.iter().find(|l| sim::map::point_in_polygon(c, &l.outline)).map_or(0, |l| l.year_built)
    });
    for g in (0..n).filter(|&i| group[i] == i) {
        let members: Vec<usize> = (0..n).filter(|&i| group[i] == g).collect();
        let lead = members.iter().copied().filter(|&i| home(&m.buildings[i])).max_by(|&a, &b| sim::map::signed_area(&m.buildings[a].footprint).abs().total_cmp(&sim::map::signed_area(&m.buildings[b].footprint).abs())).unwrap_or(g);
        let c = centroid(&m.buildings[lead].footprint);
        let year = members.iter().map(|&i| year_of(m, i)).find(|y| *y > 0).or_else(|| m.demographics.as_ref().and_then(|d| d.median_year_built)).unwrap_or(0);
        let r_street = unit(street_key(m, c) ^ 0x5717);
        let r = if unit(spot(c, 3)) < STREET_COHERENCE { r_street } else { unit(spot(c, 0)) };
        let seen: Vec<WallKind> = members.iter().filter(|&&i| wall_known[i] && home(&m.buildings[i])).map(|&i| m.buildings[i].wall).collect();
        let grouped = members.iter().filter(|&&i| home(&m.buildings[i])).count() >= 2;
        let kind = match m.buildings[lead].kind {
            BuildingKind::House if grouped => BuildingKind::Terrace,
            k => k,
        };
        let nearby: Vec<WallKind> = observed.iter().filter(|(k, q, _)| *k == m.buildings[lead].kind && c.dist(*q) < 100.0).map(|o| o.2).collect();
        let majority = |v: &[WallKind]| v.iter().copied().find(|w| v.iter().filter(|o| *o == w).count() * 4 >= v.len() * 3);
        let wall = majority(&seen).filter(|_| !seen.is_empty())
            .or_else(|| (nearby.len() >= 3).then(|| majority(&nearby)).flatten())
            .unwrap_or_else(|| framed(&m.buildings[lead], wall(kind, r)));
        let colour = members.iter().find_map(|&i| m.buildings[i].wall_colour.filter(|_| m.buildings[i].wall == wall || !wall_known[i])).or_else(|| match wall {
            WallKind::Stone if grouped => Some(pick_palette(&STONE_PALETTE, r_street)),
            _ => None,
        });
        for &i in &members {
            let b = &mut m.buildings[i];
            let own = home(b) || (grouped && !matches!(b.kind, BuildingKind::Greenhouse));
            if !wall_known[i] {
                b.wall = if own { wall } else { framed(b, self::wall(b.kind, r)) };
            }
            if matches!(b.wall, WallKind::Brick | WallKind::Stone) && b.wall_colour.is_none() && grouped {
                b.wall_colour = colour.filter(|_| b.wall == wall);
            }
            if b.year.is_none() && year > 0 && grouped {
                b.year = Some(year);
            }
        }
    }
}

pub fn dress_fences(m: &mut MapData) {
    let base = |material, height_m, colour| Some(sim::map::BarrierBase { height_m, material, colour });
    let rural = rural(m);
    for fi in 0..m.fences.len() {
        let f = &m.fences[fi];
        if f.form.is_some() || f.colour.is_some() || f.base.is_some() || f.points.len() < 2 {
            continue;
        }
        let (a, b) = (f.points[(f.points.len() - 1) / 2], f.points[(f.points.len() - 1) / 2 + 1]);
        let mid = a.lerp(b, 0.5);
        let front = m.roads.iter().any(|w| sim::map::dist_to_way(mid, w) < w.outer_half() + 7.0);
        let lot = m.lots.iter().position(|l| sim::map::point_in_polygon(mid, &l.outline) || sim::map::dist_to_boundary(&l.outline, mid) < 0.5).unwrap_or(fi) as u64;
        let r = unit(street_key(m, mid) ^ lot.wrapping_mul(0x2545_F491_4F6C_DD1D));
        let r2 = unit(lot ^ 0x0F3D);
        let house = m.buildings.iter().filter(|b| matches!(b.kind, BuildingKind::House | BuildingKind::Terrace)).min_by(|a, b| sim::map::dist_to_boundary(&a.footprint, mid).total_cmp(&sim::map::dist_to_boundary(&b.footprint, mid)));
        let house_brick = house.filter(|b| b.wall == WallKind::Brick).and_then(|b| b.wall_colour);
        let f = &mut m.fences[fi];
        match f.material {
            FenceMaterial::Wood if rural && !front && f.height < 1.5 => f.form = Some(sim::map::BarrierForm::Rail),
            FenceMaterial::Wood if front && f.height < 1.3 && r < 0.4 => f.form = Some(sim::map::BarrierForm::Picket),
            FenceMaterial::Stone if front && f.height >= 1.2 && r2 < 0.65 => {
                let wall = 0.5 + 0.4 * r as f32;
                f.base = base(area::BarrierMaterial::Stone, wall, Some(pick_palette(&RENDER_PALETTE, r2)));
                f.material = FenceMaterial::Metal;
                f.height = f.height.max(wall + 0.6);
                f.colour = Some(if r < 0.4 { [236, 236, 232] } else if r < 0.75 { [46, 52, 48] } else { [70, 78, 74] });
                f.top_width_cm = FenceMaterial::Metal.default_top_width_cm();
                f.see_through_cm = FenceMaterial::Metal.default_see_through_cm();
            }
            FenceMaterial::Stone if r2 < 0.75 => f.base = base(area::BarrierMaterial::Stone, f.height - 0.04, Some(pick_palette(&RENDER_PALETTE, r2))),
            FenceMaterial::Brick => f.colour = house_brick,
            FenceMaterial::Metal if front => f.base = base(area::BarrierMaterial::Stone, 0.25, None),
            _ => {}
        }
        if f.base.is_some_and(|b| b.height_m >= f.height - 0.02) {
            f.base = None;
        }
    }
}

pub fn fence_material(walled: bool) -> FenceMaterial {
    if walled { FenceMaterial::Stone } else { FenceMaterial::Wood }
}

pub fn barrier_height(m: FenceMaterial) -> f32 {
    match m {
        FenceMaterial::Hedge => 1.4,
        FenceMaterial::ChainLink | FenceMaterial::Metal => 1.2,
        FenceMaterial::GuardRail => 0.78,
        FenceMaterial::TrafficBarrier => 0.85,
        _ => 1.5,
    }
}
