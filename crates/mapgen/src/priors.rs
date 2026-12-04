use serde::Deserialize;
use sim::map::{centroid, BuildingKind, FenceMaterial, MapData, RoofShape, Vec2, WallKind};
use std::collections::HashMap;
use std::sync::OnceLock;

#[derive(Deserialize)]
struct WallMixRule {
    #[serde(default)]
    countries: Vec<String>,
    #[serde(default)]
    kinds: Vec<String>,
    lat: Option<[f64; 2]>,
    lon: Option<[f64; 2]>,
    attached: Option<bool>,
    rural: Option<bool>,
    era: Option<u8>,
    #[serde(default)]
    us_era: bool,
    mix: [f64; 4],
}

#[derive(Deserialize)]
struct ClayShareRule {
    countries: Vec<String>,
    lat: Option<[f64; 2]>,
    share: f64,
}

#[derive(Deserialize)]
struct BrickRule {
    #[serde(default)]
    countries: Vec<String>,
    #[serde(default)]
    boxes: Vec<[f64; 4]>,
    max_era: Option<u8>,
    max_r: Option<f64>,
    colours: Vec<[u8; 3]>,
}

#[derive(Deserialize)]
struct FrontRule {
    #[serde(default)]
    countries: Vec<String>,
    walled: Option<bool>,
    terrace: Option<bool>,
    historic: Option<bool>,
    options: Vec<(f64, String, f32)>,
}

#[derive(Deserialize)]
struct RegionalPriors {
    evergreen_default: f64,
    evergreen_shares: HashMap<String, f64>,
    us_era_mult: [[f64; 4]; 5],
    wall_mix: Vec<WallMixRule>,
    clay_tile_plaster_boxes: Vec<[f64; 4]>,
    clay_tile_shares: Vec<ClayShareRule>,
    brick_palettes: Vec<BrickRule>,
    stone_palette: Vec<[u8; 3]>,
    render_palette: Vec<[u8; 3]>,
    front_fences: Vec<FrontRule>,
}

fn data() -> &'static RegionalPriors {
    static DATA: OnceLock<RegionalPriors> = OnceLock::new();
    DATA.get_or_init(|| serde_json::from_str(include_str!("../models/regional_priors.json")).expect("valid regional_priors.json"))
}

fn in_box(lat: f64, lon: f64, b: [f64; 4]) -> bool {
    (b[0]..b[1]).contains(&lat) && (b[2]..b[3]).contains(&lon)
}

fn in_range(v: f64, r: Option<[f64; 2]>) -> bool {
    r.is_none_or(|[lo, hi]| (lo..hi).contains(&v))
}

fn has_cc(list: &[String], cc: &str) -> bool {
    list.is_empty() || list.iter().any(|c| c == cc)
}

fn parse_fence_mat(s: &str) -> FenceMaterial {
    match s {
        "stone" => FenceMaterial::Stone,
        "brick" => FenceMaterial::Brick,
        "hedge" => FenceMaterial::Hedge,
        "metal" => FenceMaterial::Metal,
        "chain_link" => FenceMaterial::ChainLink,
        _ => FenceMaterial::Wood,
    }
}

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
    let d = data();
    let share = m.ecology.as_ref().and_then(|e| e.evergreen_share).map(f64::from).unwrap_or_else(|| d.evergreen_shares.get(m.country.as_str()).copied().unwrap_or(d.evergreen_default));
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
    area::country_at(lat, lon).unwrap_or("").into()
}

#[derive(Clone, Copy)]
struct Setting<'a> {
    lat: f64,
    lon: f64,
    country: &'a str,
    rural: bool,
}

fn kind_name(kind: BuildingKind) -> &'static str {
    match kind {
        BuildingKind::Apartments => "apartments",
        BuildingKind::Terrace => "terrace",
        BuildingKind::House => "house",
        _ => "other",
    }
}

fn mix(kind: BuildingKind, s: Setting, era: u8) -> [f64; 4] {
    let d = data();
    let attached = matches!(kind, BuildingKind::Terrace | BuildingKind::Apartments);
    let kn = kind_name(kind);
    let rule = d.wall_mix.iter().find(|r| {
        has_cc(&r.countries, s.country)
            && (r.kinds.is_empty() || r.kinds.iter().any(|k| k == kn))
            && in_range(s.lat, r.lat)
            && in_range(s.lon, r.lon)
            && r.attached.is_none_or(|a| a == attached)
            && r.rural.is_none_or(|ru| ru == s.rural)
            && r.era.is_none_or(|e| e == era)
    });
    let Some(r) = rule else { return [0.4, 0.3, 0.3, 0.0] };
    let mut m = r.mix;
    if r.us_era {
        for (v, k) in m.iter_mut().zip(d.us_era_mult[(era as usize).min(4)]) {
            *v *= k;
        }
    }
    m
}

fn era(year: u16) -> u8 {
    match year {
        0 => 0,
        1..1919 => 1,
        1919..1946 => 2,
        1946..1986 => 3,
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
    let d = data();
    if d.clay_tile_plaster_boxes.iter().any(|&b| in_box(s.lat, s.lon, b)) {
        return wall == WallKind::Plaster && r >= 0.33;
    }
    let share = d.clay_tile_shares.iter().find(|c| has_cc(&c.countries, s.country) && in_range(s.lat, c.lat)).map_or(0.0, |c| c.share);
    r < share
}

fn brick_colour(s: Setting, era: u8, r: f64) -> Option<[u8; 3]> {
    let rule = data().brick_palettes.iter().find(|p| {
        has_cc(&p.countries, s.country)
            && (p.boxes.is_empty() || p.boxes.iter().any(|&b| in_box(s.lat, s.lon, b)))
            && p.max_era.is_none_or(|e| era <= e)
            && p.max_r.is_none_or(|mr| r < mr)
    })?;
    (!rule.colours.is_empty()).then(|| rule.colours[(r * 7919.0) as usize % rule.colours.len()])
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
            .unwrap_or_else(|| framed(&m.buildings[lead], wall(kind, s, year, r)));
        let colour = members.iter().find_map(|&i| m.buildings[i].wall_colour.filter(|_| m.buildings[i].wall == wall || !wall_known[i])).or_else(|| match wall {
            WallKind::Brick if grouped => brick_colour(s, era(year), r_street),
            WallKind::Stone if grouped => Some(pick_palette(&data().stone_palette, r_street)),
            _ => None,
        });
        let clay = clay_tile(wall, s, if unit(spot(c, 5)) < STREET_COHERENCE { unit(street_key(m, c) ^ 811) } else { unit(spot(c, 811)) });
        for &i in &members {
            let b = &mut m.buildings[i];
            let own = home(b) || (grouped && !matches!(b.kind, BuildingKind::Greenhouse));
            if !wall_known[i] {
                b.wall = if own { wall } else { framed(b, self::wall(b.kind, s, year, r)) };
            }
            if matches!(b.wall, WallKind::Brick | WallKind::Stone) && b.wall_colour.is_none() && grouped {
                b.wall_colour = colour.filter(|_| b.wall == wall);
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
    let rule = data().front_fences.iter().find(|r| {
        has_cc(&r.countries, cc)
            && r.walled.is_none_or(|w| w == walled)
            && r.terrace.is_none_or(|t| t == terrace)
            && r.historic.is_none_or(|h| h == historic)
    })?;
    let mut acc = 0.0;
    rule.options.iter().find(|o| { acc += o.0; roll < acc }).map(|o| (parse_fence_mat(&o.1), o.2))
}

pub fn dress_fences(m: &mut MapData) {
    let (lat, lon) = m.lat_lon;
    let cc = country(lat, lon, &m.country);
    let base = |material, height_m, colour| Some(sim::map::BarrierBase { height_m, material, colour });
    let rural = rural(m);
    let old = crate::streets::old(m);
    let render = &data().render_palette;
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
                f.base = base(area::BarrierMaterial::Stone, wall, Some(pick_palette(render, r2)));
                f.material = FenceMaterial::Metal;
                f.height = f.height.max(wall + 0.6);
                f.colour = Some(if r < 0.4 { [236, 236, 232] } else if r < 0.75 { [46, 52, 48] } else { [70, 78, 74] });
                f.top_width_cm = FenceMaterial::Metal.default_top_width_cm();
                f.see_through_cm = FenceMaterial::Metal.default_see_through_cm();
            }
            FenceMaterial::Stone if r2 < 0.75 => f.base = base(area::BarrierMaterial::Stone, f.height - 0.04, Some(pick_palette(render, r2))),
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
    if walled {
        return FenceMaterial::Stone;
    }
    let low = h < 1.45;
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
