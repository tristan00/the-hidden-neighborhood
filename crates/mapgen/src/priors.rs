use sim::map::{BuildingKind, FenceMaterial, MapData, RoofShape, Vec2, WallKind};

pub fn height(kind: BuildingKind, storeys: Option<f32>) -> f32 {
    if let Some(s) = storeys.filter(|s| *s > 0.0) {
        return (s.floor().max(1.0) * 3.0 + 1.0).clamp(2.5, 300.0);
    }
    match kind {
        BuildingKind::House => 7.0,
        BuildingKind::Terrace => 9.0,
        BuildingKind::Apartments => 15.0,
        BuildingKind::Shop | BuildingKind::Restaurant => 5.0,
        BuildingKind::School => 9.0,
        BuildingKind::Shed | BuildingKind::Greenhouse => 2.5,
        BuildingKind::Garage => 3.0,
        BuildingKind::Other => 6.0,
    }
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
    let share = match m.country.as_str() {
        "US" | "CA" | "DE" | "AT" | "CH" | "CZ" | "PL" | "DK" | "SE" | "NO" | "FI" => 0.2,
        "GB" | "IE" => 0.12,
        _ => 0.1,
    };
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

pub fn country(lat: f64, lon: f64, known: &str) -> String {
    if !known.is_empty() {
        return known.to_ascii_uppercase();
    }
    let within = |s: f64, n: f64, w: f64, e: f64| (s..n).contains(&lat) && (w..e).contains(&lon);
    let guess = if within(24.0, 49.0, -125.0, -66.0) {
        "US"
    } else if within(41.0, 72.0, -141.0, -52.0) {
        "CA"
    } else if within(49.8, 61.0, -8.2, 2.0) {
        "GB"
    } else if within(51.3, 53.6, 3.3, 7.2) {
        "NL"
    } else if within(47.3, 55.0, 6.0, 15.0) {
        "DE"
    } else if within(42.3, 51.1, -4.9, 7.7) {
        "FR"
    } else if within(-45.0, -10.0, 110.0, 155.0) {
        "AU"
    } else {
        ""
    };
    guess.into()
}

#[derive(Clone, Copy)]
struct Setting<'a> {
    lat: f64,
    lon: f64,
    country: &'a str,
    rural: bool,
}

fn us_mix(kind: BuildingKind, lat: f64, lon: f64, era: u8) -> [f64; 4] {
    let west = lon < -104.0;
    let bay = west && lat >= 36.5 && lon < -121.0;
    if kind == BuildingKind::Apartments {
        return if west { [0.1, 0.15, 0.75, 0.0] } else { [0.8, 0.05, 0.15, 0.0] };
    }
    if kind == BuildingKind::Terrace {
        return if west { [0.05, if bay { 0.75 } else { 0.25 }, if bay { 0.2 } else { 0.7 }, 0.0] } else { [0.82, 0.08, 0.05, 0.05] };
    }
    let mut mix = if (37.0..49.0).contains(&lat) && (-117.0..-104.0).contains(&lon) {
        [0.55, 0.3, 0.13, 0.02]
    } else if west && lat >= 42.0 {
        [0.05, 0.85, 0.1, 0.0]
    } else if bay {
        [0.03, 0.55, 0.42, 0.0]
    } else if west {
        [0.05, 0.12, 0.83, 0.0]
    } else if lat >= 41.0 && lon > -74.0 {
        [0.1, 0.85, 0.02, 0.03]
    } else if lat < 37.0 && lon < -97.5 {
        [0.6, 0.1, 0.3, 0.0]
    } else if lat < 37.0 {
        [0.6, 0.3, 0.1, 0.0]
    } else {
        [0.3, 0.55, 0.1, 0.05]
    };
    let k: [f64; 4] = match era {
        1 => [0.6, 1.5, 1.0, 1.0],
        2 => [1.5, 0.8, 1.4, 1.5],
        3 => [1.3, 1.0, 1.0, 0.6],
        4 => [0.8, 1.3, 1.2, 0.5],
        _ => [1.0; 4],
    };
    for (m, k) in mix.iter_mut().zip(k) {
        *m *= k;
    }
    mix
}

fn mix(kind: BuildingKind, s: Setting, era: u8) -> [f64; 4] {
    let (lat, lon) = (s.lat, s.lon);
    let within = |lo: f64, hi: f64, w: f64, e: f64| (lo..hi).contains(&lat) && (w..e).contains(&lon);
    let attached = matches!(kind, BuildingKind::Terrace | BuildingKind::Apartments);
    match s.country {
        "US" => us_mix(kind, lat, lon, era),
        "CA" => [0.4, 0.55, 0.05, 0.0],
        "GB" => {
            if lat >= 55.0 && lon < -1.8 {
                [0.2, 0.0, 0.4, 0.4]
            } else if within(49.8, 51.3, -6.5, -3.6) {
                [0.15, 0.0, 0.5, 0.35]
            } else if within(51.25, 51.6, -2.8, -2.2) {
                [0.25, 0.0, 0.35, 0.4]
            } else if lon < -3.0 && within(51.3, 53.5, -5.5, -3.0) {
                [0.3, 0.0, 0.35, 0.35]
            } else if attached {
                [0.9, 0.0, 0.07, 0.03]
            } else if s.rural {
                [0.5, 0.03, 0.2, 0.27]
            } else {
                [0.78, 0.02, 0.15, 0.05]
            }
        }
        "IE" => [0.15, 0.0, 0.8, 0.05],
        "NL" => if era == 4 { [0.75, 0.05, 0.2, 0.0] } else { [0.92, 0.0, 0.08, 0.0] },
        "BE" => [0.8, 0.0, 0.18, 0.02],
        "DE" => {
            if lat >= 52.3 {
                [0.6, 0.0, 0.4, 0.0]
            } else if lat >= 50.5 && lon < 9.5 {
                if attached { [0.25, 0.0, 0.75, 0.0] } else { [0.35, 0.02, 0.63, 0.0] }
            } else {
                [0.08, 0.04, 0.88, 0.0]
            }
        }
        "FR" => {
            if lat >= 50.0 && lon > 1.5 {
                [0.75, 0.0, 0.25, 0.0]
            } else if within(43.0, 44.4, 0.6, 2.4) {
                [0.45, 0.0, 0.5, 0.05]
            } else if kind == BuildingKind::Apartments && era == 1 {
                [0.0, 0.0, 0.55, 0.45]
            } else {
                [0.04, 0.01, 0.8, 0.15]
            }
        }
        "CH" | "AT" | "LI" => if s.rural { [0.02, 0.3, 0.66, 0.02] } else { [0.03, 0.07, 0.88, 0.02] },
        "DK" => [0.8, 0.05, 0.15, 0.0],
        "NO" | "SE" | "FI" => [0.15, 0.7, 0.15, 0.0],
        "AU" => [0.65, 0.25, 0.1, 0.0],
        "NZ" => [0.2, 0.62, 0.18, 0.0],
        _ if within(35.0, 72.0, -10.0, 45.0) => [0.05, 0.0, 0.85, 0.1],
        _ => [0.4, 0.3, 0.3, 0.0],
    }
}

fn era(year: u16) -> u8 {
    match year {
        0 => 0,
        ..1919 => 1,
        ..1946 => 2,
        ..1986 => 3,
        _ => 4,
    }
}

fn wall(kind: BuildingKind, s: Setting, year: u16, r: f64) -> WallKind {
    if kind == BuildingKind::Greenhouse {
        return WallKind::Glass;
    }
    let m = mix(kind, s, era(year));
    if !matches!(kind, BuildingKind::House | BuildingKind::Terrace | BuildingKind::Apartments) {
        return match kind {
            BuildingKind::Restaurant | BuildingKind::School | BuildingKind::Other | BuildingKind::Garage if m[2] >= 0.5 => WallKind::Plaster,
            _ => kind.default_wall(),
        };
    }
    let total: f64 = m.iter().sum();
    let mut acc = 0.0;
    for (k, share) in [WallKind::Brick, WallKind::Wood, WallKind::Plaster, WallKind::Stone].into_iter().zip(m) {
        acc += share / total;
        if r < acc {
            return k;
        }
    }
    WallKind::Brick
}

fn clay_tile_country(lat: f64, lon: f64) -> bool {
    let california = (32.5..42.0).contains(&lat) && (-124.5..-114.1).contains(&lon);
    let southwest = (31.3..37.3).contains(&lat) && (-115.0..-103.0).contains(&lon);
    let texas = ((25.8..29.9).contains(&lat) && (-100.5..-96.5).contains(&lon)) || ((31.3..32.2).contains(&lat) && (-106.7..-104.0).contains(&lon));
    let florida = (24.4..31.0).contains(&lat) && (-87.7..-79.8).contains(&lon);
    california || southwest || texas || florida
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

fn clay_tile(wall: WallKind, s: Setting, r: f64) -> bool {
    if clay_tile_country(s.lat, s.lon) {
        return wall == WallKind::Plaster && r >= 0.33;
    }
    let share = match s.country {
        "GB" | "IE" => 0.2,
        "NL" | "BE" | "DK" | "LU" => 0.45,
        "DE" | "AT" | "CH" | "CZ" | "PL" => 0.55,
        "FR" => if s.lat < 46.5 { 0.85 } else { 0.65 },
        "IT" | "ES" | "PT" | "GR" | "HR" | "SI" => 0.9,
        "AU" | "NZ" => 0.6,
        _ => 0.0,
    };
    r < share
}

fn brick_colour(s: Setting, era: u8, r: f64) -> Option<[u8; 3]> {
    let (lat, lon) = (s.lat, s.lon);
    let stock = s.country == "GB" && (((51.2..51.8).contains(&lat) && (-0.7..0.5).contains(&lon)) || ((52.0..52.6).contains(&lat) && (-0.2..1.8).contains(&lon)));
    let nyc = (40.5..40.92).contains(&lat) && (-74.27..-73.68).contains(&lon);
    let palette: &[[u8; 3]] = match s.country {
        "GB" | "IE" if stock && r < 0.7 => &[[176, 150, 112], [168, 140, 104], [184, 158, 120]],
        "GB" | "IE" => &[[150, 78, 60], [140, 72, 56], [160, 88, 66], [128, 70, 58]],
        "NL" | "BE" | "DK" => return None,
        "DE" => &[[150, 72, 56], [120, 60, 50], [170, 92, 66]],
        "US" if nyc && era <= 1 => &[[104, 74, 60], [96, 68, 56], [116, 84, 66], [150, 70, 52]],
        "US" | "CA" => &[[156, 82, 64], [146, 76, 60], [170, 96, 74], [124, 70, 58]],
        _ => &[[160, 90, 70], [150, 82, 64], [176, 104, 80]],
    };
    Some(palette[(r * 7919.0) as usize % palette.len()])
}

fn stone_colour(r: f64) -> [u8; 3] {
    [[186, 176, 160], [164, 158, 150], [206, 196, 176], [150, 142, 132]][(r * 7919.0) as usize % 4]
}

fn find(parent: &mut [usize], mut i: usize) -> usize {
    while parent[i] != i {
        parent[i] = parent[parent[i]];
        i = parent[i];
    }
    i
}

fn centroid(p: &[Vec2]) -> Vec2 {
    let n = p.len().max(1) as f32;
    Vec2::new(p.iter().map(|q| q.x).sum::<f32>() / n, p.iter().map(|q| q.y).sum::<f32>() / n)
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
    let side = w.points.windows(2).min_by(|a, b| sim::map::dist_seg(p, a[0], a[1]).total_cmp(&sim::map::dist_seg(p, b[0], b[1]))).map_or(0, |s| ((s[1].x - s[0].x) * (p.y - s[0].y) - (s[1].y - s[0].y) * (p.x - s[0].x) > 0.0) as u64);
    let name = w.name.as_deref().map_or(ri as u64, |n| n.bytes().fold(0xCBF2_9CE4_8422_2325u64, |a, c| (a ^ c as u64).wrapping_mul(0x100_0000_01B3)));
    name.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ side
}

const STREET_COHERENCE: f64 = 0.75;

pub fn rural(m: &MapData) -> bool {
    let homes = m.buildings.iter().filter(|b| matches!(b.kind, BuildingKind::House | BuildingKind::Terrace)).count();
    let open: f32 = m.areas.iter().filter(|a| a.kind.green() || a.kind == sim::map::AreaKind::Water).map(|a| sim::map::signed_area(&a.polygon).abs()).sum();
    let built: f32 = m.buildings.iter().map(|b| sim::map::signed_area(&b.footprint).abs()).sum();
    homes < 15 || built < 0.12 * (m.width * m.height - open).max(1.0)
}

pub fn materials(m: &mut MapData, wall_known: &[bool], roof_known: &[bool]) {
    let (lat, lon) = m.lat_lon;
    let cc = country(lat, lon, &m.country);
    let s = Setting { lat, lon, country: &cc, rural: rural(m) };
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
        let year = members.iter().map(|&i| year_of(m, i)).find(|y| *y > 0).unwrap_or(0);
        let r_street = unit(street_key(m, c) ^ 0x5717);
        let r = if unit(spot(c, 3)) < STREET_COHERENCE { r_street } else { unit(spot(c, 0)) };
        let seen: Vec<WallKind> = members.iter().filter(|&&i| wall_known[i] && home(&m.buildings[i])).map(|&i| m.buildings[i].wall).collect();
        let grouped = members.iter().filter(|&&i| home(&m.buildings[i])).count() >= 2;
        let kind = match m.buildings[lead].kind {
            BuildingKind::House if grouped => BuildingKind::Terrace,
            k => k,
        };
        let nearby: Vec<WallKind> = observed.iter().filter(|(k, q, _)| *k == m.buildings[lead].kind && (c.x - q.x).hypot(c.y - q.y) < 100.0).map(|o| o.2).collect();
        let majority = |v: &[WallKind]| v.iter().copied().find(|w| v.iter().filter(|o| *o == w).count() * 4 >= v.len() * 3);
        let wall = majority(&seen).filter(|_| !seen.is_empty())
            .or_else(|| (nearby.len() >= 3).then(|| majority(&nearby)).flatten())
            .unwrap_or_else(|| framed(&m.buildings[lead], wall(kind, s, year, r)));
        let colour = members.iter().find_map(|&i| m.buildings[i].wall_colour.filter(|_| m.buildings[i].wall == wall || !wall_known[i])).or_else(|| match wall {
            WallKind::Brick if grouped => brick_colour(s, era(year), r_street),
            WallKind::Stone if grouped => Some(stone_colour(r_street)),
            _ => None,
        });
        let clay = clay_tile(wall, s, if unit(spot(c, 5)) < STREET_COHERENCE { unit(street_key(m, c) ^ 811) } else { unit(spot(c, 811)) });
        for &i in &members {
            let b = &mut m.buildings[i];
            let own = home(b) || (grouped && !matches!(b.kind, BuildingKind::Greenhouse));
            if !wall_known[i] {
                b.wall = if own { wall } else { framed(b, self::wall(b.kind, s, year, r)) };
                if matches!(b.wall, WallKind::Brick | WallKind::Stone) && b.wall_colour.is_none() && grouped {
                    b.wall_colour = colour.filter(|_| b.wall == wall);
                }
            }
            if b.year.is_none() && year > 0 && grouped {
                b.year = Some(year);
            }
            if !roof_known[i] && b.roof.shape != RoofShape::Flat {
                let tiled = if own { clay } else { clay_tile(b.wall, s, unit(spot(centroid(&b.footprint), 811))) };
                b.roof.material = tiled.then_some(area::RoofMaterial::ClayTile);
            }
        }
    }
}

pub fn front(cc: &str, walled: bool, terrace: bool, historic: bool, roll: f64) -> Option<(FenceMaterial, f32)> {
    let pick = |opts: &[(f64, FenceMaterial, f32)]| {
        let mut acc = 0.0;
        opts.iter().find(|o| { acc += o.0; roll < acc }).map(|o| (o.1, o.2))
    };
    match cc {
        _ if walled => pick(&[(0.85, FenceMaterial::Stone, 1.6), (0.1, FenceMaterial::Hedge, 1.5)]),
        "US" | "CA" if historic => pick(&[(if terrace { 0.5 } else { 0.25 }, FenceMaterial::Metal, 1.1)]),
        "US" | "CA" => pick(&[(0.04, FenceMaterial::Wood, 1.0)]),
        "GB" | "IE" if terrace => pick(&[(0.8, FenceMaterial::Brick, 0.8), (0.1, FenceMaterial::Hedge, 1.0)]),
        "GB" | "IE" => pick(&[(0.5, FenceMaterial::Brick, 0.8), (0.24, FenceMaterial::Hedge, 1.0), (0.1, FenceMaterial::Wood, 1.0)]),
        "NL" | "BE" | "DK" => pick(&[(0.45, FenceMaterial::Hedge, 0.9), (0.15, FenceMaterial::Brick, 0.5)]),
        "AU" | "NZ" => pick(&[(0.4, FenceMaterial::Brick, 0.9), (0.15, FenceMaterial::Wood, 1.0)]),
        "DE" | "AT" | "CH" | "LI" | "CZ" | "PL" => pick(&[(0.35, FenceMaterial::Metal, 1.1), (0.25, FenceMaterial::Hedge, 1.1), (0.15, FenceMaterial::Wood, 1.0)]),
        _ => pick(&[(0.3, FenceMaterial::Metal, 1.2), (0.25, FenceMaterial::Stone, 1.0)]),
    }
}

fn render_colour(r: f64) -> [u8; 3] {
    [[236, 232, 222], [228, 218, 198], [214, 206, 190], [240, 236, 228], [222, 210, 186]][(r * 7919.0) as usize % 5]
}

pub fn dress_fences(m: &mut MapData) {
    let (lat, lon) = m.lat_lon;
    let cc = country(lat, lon, &m.country);
    let base = |material, height_m, colour| Some(sim::map::BarrierBase { height_m, material, colour });
    let rural = rural(m);
    let old = crate::streets::old(m);
    for fi in 0..m.fences.len() {
        let f = &m.fences[fi];
        if f.form.is_some() || f.colour.is_some() || f.base.is_some() || f.points.len() < 2 {
            continue;
        }
        let (a, b) = (f.points[(f.points.len() - 1) / 2], f.points[(f.points.len() - 1) / 2 + 1]);
        let mid = Vec2::new((a.x + b.x) * 0.5, (a.y + b.y) * 0.5);
        let front = m.roads.iter().any(|w| sim::map::dist_to_way(mid, w) < w.outer_half() + 7.0);
        let lot = m.lots.iter().position(|l| sim::map::point_in_polygon(mid, &l.outline) || sim::map::dist_to_boundary(&l.outline, mid) < 0.5).unwrap_or(fi) as u64;
        let r = unit(street_key(m, mid) ^ lot.wrapping_mul(0x2545_F491_4F6C_DD1D));
        let r2 = unit(lot ^ 0x0F3D);
        let house = m.buildings.iter().filter(|b| matches!(b.kind, BuildingKind::House | BuildingKind::Terrace)).min_by(|a, b| sim::map::dist_to_boundary(&a.footprint, mid).total_cmp(&sim::map::dist_to_boundary(&b.footprint, mid)));
        let house_brick = house.filter(|b| b.wall == WallKind::Brick).and_then(|b| b.wall_colour);
        let us = matches!(cc.as_str(), "US" | "CA");
        let f = &mut m.fences[fi];
        match f.material {
            FenceMaterial::Wood | FenceMaterial::ChainLink if us && old && front && f.height < 1.5 => {
                *f = sim::map::Fence { source: f.source, ..sim::map::Fence::of(std::mem::take(&mut f.points), f.height, FenceMaterial::Metal) };
            }
            FenceMaterial::Wood if us && f.height < 1.3 => {
                f.form = Some(sim::map::BarrierForm::Picket);
                f.colour = (r < 0.75).then_some([236, 236, 230]);
            }
            FenceMaterial::Wood if us && r < 0.3 && lon > -100.0 => f.colour = Some([234, 234, 228]),
            FenceMaterial::Wood if rural && !front && f.height < 1.5 => f.form = Some(sim::map::BarrierForm::Rail),
            FenceMaterial::Wood if front && f.height < 1.3 && r < 0.4 => {
                f.form = Some(sim::map::BarrierForm::Picket);
                f.colour = matches!(cc.as_str(), "GB" | "IE" | "AU" | "NZ").then_some([236, 236, 230]);
            }
            FenceMaterial::Stone if front && f.height >= 1.2 && r2 < 0.65 => {
                let wall = 0.5 + 0.4 * r as f32;
                f.base = base(area::BarrierMaterial::Stone, wall, Some(render_colour(r2)));
                f.material = FenceMaterial::Metal;
                f.height = f.height.max(wall + 0.6);
                f.colour = Some(if r < 0.4 { [236, 236, 232] } else if r < 0.75 { [46, 52, 48] } else { [70, 78, 74] });
                f.top_width_cm = FenceMaterial::Metal.default_top_width_cm();
                f.see_through_cm = FenceMaterial::Metal.default_see_through_cm();
            }
            FenceMaterial::Stone if r2 < 0.75 => f.base = base(area::BarrierMaterial::Stone, f.height - 0.04, Some(render_colour(r2))),
            FenceMaterial::Brick => f.colour = house_brick,
            FenceMaterial::Metal if front => f.base = base(area::BarrierMaterial::Stone, if us { 0.35 } else { 0.25 }, None),
            _ => {}
        }
        if f.base.is_some_and(|b| b.height_m >= f.height - 0.02) {
            f.base = None;
        }
    }
}

pub fn fence_material(region: &str, h: f32, front: bool, walled: bool) -> FenceMaterial {
    let low = h < 1.45;
    if walled {
        return FenceMaterial::Stone;
    }
    match region {
        "na_west" if low => FenceMaterial::Wood,
        "na_east" if low => if front { FenceMaterial::Wood } else { FenceMaterial::ChainLink },
        "uk_ireland" if low && front && h < 1.2 => FenceMaterial::Brick,
        "europe_central" if low => if front { FenceMaterial::Metal } else { FenceMaterial::ChainLink },
        "au_east" | "au_south" if low && front => FenceMaterial::Brick,
        _ => FenceMaterial::Wood,
    }
}

pub fn barrier_height(m: FenceMaterial) -> f32 {
    match m {
        FenceMaterial::Hedge => 1.4,
        FenceMaterial::ChainLink | FenceMaterial::Metal => 1.2,
        _ => 1.5,
    }
}
