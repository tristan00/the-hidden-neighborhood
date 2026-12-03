use std::collections::HashMap;
use std::sync::LazyLock;

use bevy::prelude::*;
use serde::Deserialize;
use sim::map::{country, dense_core, era, Building, BuildingKind, Era, MapData, WallKind};

use crate::geom::pick;
use crate::surface::Surface;

fn rgb([r, g, b]: [u8; 3]) -> Color {
    Color::srgb_u8(r, g, b)
}

fn srgb(r: u8, g: u8, b: u8) -> Color {
    Color::srgb_u8(r, g, b)
}

type SurfCol = (Surface, [u8; 3]);

fn surf((s, c): SurfCol) -> (Surface, Color) {
    (s, rgb(c))
}

#[derive(Deserialize)]
struct StreetRule {
    pavement: SurfCol,
    #[serde(default)]
    dense: Option<SurfCol>,
    kerb: [u8; 3],
    road: SurfCol,
    paved_core: SurfCol,
}

#[derive(Deserialize)]
struct HistoricRule {
    win_w: f32,
    win_h: f32,
    panes: (u8, u8),
    reveal: f32,
    #[serde(default)]
    frames: Vec<[u8; 3]>,
    #[serde(default)]
    lintel: Option<[u8; 3]>,
    #[serde(default)]
    sill: Option<[u8; 3]>,
    #[serde(default)]
    cornice: Vec<[u8; 3]>,
    #[serde(default)]
    band: bool,
}

#[derive(Deserialize)]
struct VernacularData {
    streets: HashMap<String, StreetRule>,
    paving: HashMap<String, SurfCol>,
    playgrounds: HashMap<String, SurfCol>,
    drives: HashMap<String, (u32, SurfCol, SurfCol)>,
    historic: HashMap<String, HistoricRule>,
    wall_colours: HashMap<String, Vec<[u8; 3]>>,
}

static DATA: LazyLock<VernacularData> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../assets/data/vernacular.json")).expect("vernacular.json")
});

#[derive(Clone, Copy)]
pub struct Streets {
    pub pavement: (Surface, Color),
    pub kerb: Color,
    pub road: (Surface, Color),
    pub paved_core: (Surface, Color),
}

pub fn streets(map: &MapData) -> Streets {
    let key = match country(map) {
        "GB" | "IE" => "gb",
        "US" | "CA" => "us",
        "NL" | "BE" => "nl",
        "DE" | "AT" | "PL" | "CZ" => "de",
        "FR" => "fr",
        "CH" => "ch",
        "ES" | "IT" | "PT" => "es",
        "AU" | "NZ" => "au",
        _ => "default",
    };
    let r = &DATA.streets[key];
    let pavement = if dense_core(map) { r.dense.unwrap_or(r.pavement) } else { r.pavement };
    Streets { pavement: surf(pavement), kerb: rgb(r.kerb), road: surf(r.road), paved_core: surf(r.paved_core) }
}

pub fn paving(s: sim::map::StreetSurface) -> Option<(Surface, Color)> {
    DATA.paving.get(&format!("{s:?}")).copied().map(surf)
}

pub fn pitch(a: &sim::map::Area) -> (Color, Surface, f32) {
    let sport = a.sport.as_deref().unwrap_or("");
    let (s, c) = match a.surface.and_then(paving) {
        Some((Surface::Asphalt, _)) | None if sport.contains("tennis") => (Surface::Asphalt, srgb(58, 104, 84)),
        Some((Surface::Soil, c)) => (Surface::Gravel, c),
        Some(p) => p,
        None if ["basketball", "skateboard", "multi", "netball", "cycling"].iter().any(|k| sport.contains(k)) => (Surface::Asphalt, srgb(88, 88, 90)),
        None => (Surface::Grass, crate::paint::grass(0.98)),
    };
    (c, s, 0.0)
}

pub fn playground(a: &sim::map::Area, map: &MapData) -> (Color, Surface, f32) {
    let key = match country(map) {
        "US" | "CA" => "us",
        "FR" => "fr",
        "NL" | "DE" => "sand",
        _ => "default",
    };
    let (s, c) = a.surface.and_then(paving).unwrap_or_else(|| surf(DATA.playgrounds[key]));
    (c, s, 0.0)
}

pub fn road(w: &sim::map::Way, map: &MapData) -> (Surface, Color) {
    use sim::map::StreetSurface;
    match w.surface {
        Some(StreetSurface::PavingStones) => (Surface::BrickPaving, srgb(128, 113, 103)),
        Some(s) => paving(s).unwrap(),
        None if w.unpaved => (Surface::Gravel, srgb(145, 137, 119)),
        None if matches!(country(map), "NL" | "BE") && w.width < 7.0 && w.lanes.unwrap_or(0) < 2 && w.center_marking != Some(true) => (Surface::BrickPaving, srgb(126, 90, 76)),
        _ => streets(map).road,
    }
}

pub fn drive(map: &MapData, seed: u32) -> (Surface, Color) {
    let key = match country(map) {
        "US" | "CA" if map.region == "na_east" => "na_east",
        "US" | "CA" | "AU" | "NZ" => "concrete",
        "GB" | "IE" => "gb",
        "NL" | "BE" | "DE" | "AT" => "eu",
        _ => "default",
    };
    let (cut, a, b) = DATA.drives[key];
    surf(if seed % 10 < cut { a } else { b })
}

pub fn wall(wall: WallKind, map: &MapData) -> (Surface, f32) {
    let c = country(map);
    match wall {
        WallKind::Brick => (Surface::Brick, if matches!(c, "GB" | "IE" | "NL" | "BE") { 0.8 } else { 0.2 }),
        WallKind::Wood => (Surface::Weatherboard, if matches!(c, "AU" | "NZ") { 0.7 } else { 0.2 }),
        WallKind::Plaster => (Surface::Render, 0.0),
        WallKind::Stone => (Surface::Stone, 0.4),
        WallKind::Concrete => (Surface::Concrete, 0.0),
        WallKind::Glass => (Surface::Plain, 0.0),
        WallKind::Metal => (Surface::Metal, 0.0),
    }
}

pub fn plinth(b: &Building, map: &MapData) -> (Surface, Color) {
    match b.wall {
        WallKind::Stone => (Surface::Stone, srgb(140, 134, 124)),
        WallKind::Brick if matches!(country(map), "GB" | "IE" | "NL" | "BE") => (Surface::Brick, srgb(96, 72, 62)),
        WallKind::Plaster => (Surface::Render, srgb(156, 152, 144)),
        _ => (Surface::Concrete, srgb(136, 133, 127)),
    }
}

pub fn upper_wall(b: &Building, map: &MapData) -> Option<(WallKind, Color)> {
    if b.wall_source != sim::map::Source::Generated || b.wall_colour.is_some() || !matches!(b.kind, BuildingKind::House | BuildingKind::Terrace) || !(2.5..9.5).contains(&b.height) || b.height < 4.5 && b.roof.shape != sim::map::RoofShape::Gambrel || b.storey_count() > 3 {
        return None;
    }
    let p = sim::map::centroid(&b.footprint);
    let road = map.roads.iter().min_by(|a, c| sim::map::dist_to_way(p, a).total_cmp(&sim::map::dist_to_way(p, c)));
    let group = road.and_then(|r| r.name.as_deref()).unwrap_or(&map.region).bytes().fold(2166136261u32, |a, c| (a ^ c as u32).wrapping_mul(16777619));
    let period = era(b, map);
    match (country(map), b.wall) {
        ("NL" | "BE", WallKind::Brick) if period == Era::Recent && b.roof.shape == sim::map::RoofShape::Flat || matches!(period, Era::Postwar | Era::Recent) && group % 3 != 0 => Some((WallKind::Plaster, srgb(224, 226, 220))),
        ("GB" | "IE", WallKind::Brick) if matches!(period, Era::Interwar | Era::Recent) && group % 3 == 0 => Some((WallKind::Plaster, srgb(232, 228, 214))),
        ("US" | "CA", WallKind::Brick | WallKind::Stone) if b.roof.shape == sim::map::RoofShape::Gambrel => Some((WallKind::Wood, srgb(226, 226, 216))),
        _ => None,
    }
}

pub fn pitched_roof(b: &Building, map: &MapData) -> Surface {
    use area::RoofMaterial as M;
    match b.roof.material {
        Some(M::ClayTile) => Surface::ClayTile,
        Some(M::Metal) => Surface::Metal,
        Some(M::Slate) => Surface::Slate,
        Some(M::Shingle | M::Wood) => Surface::Shingle,
        Some(M::Bitumen) => Surface::Membrane,
        Some(M::Glass) => Surface::Glass,
        Some(M::Green) => Surface::Grass,
        Some(M::Other) | None => match country(map) {
            "AU" | "NZ" if matches!(b.kind, BuildingKind::Shed | BuildingKind::Garage) => Surface::Metal,
            "AU" | "NZ" | "NL" | "BE" | "DE" | "AT" | "FR" | "CH" | "PL" | "CZ" => Surface::ClayTile,
            "GB" | "IE" => Surface::Slate,
            _ => Surface::Shingle,
        },
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hood {
    None,
    Arch,
    Soldier,
    Pediment,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Entry {
    Plain,
    Gable,
    Slab,
    Portal,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Eaves {
    Plain,
    Brackets,
    Rafters,
    Vigas,
}

#[derive(Clone, Copy, Debug)]
pub struct Facade {
    pub storey_h: f32,
    pub sill0: f32,
    pub bay_w: f32,
    pub win_w: f32,
    pub win_h: f32,
    pub panes: (u8, u8),
    pub frame: Color,
    pub lintel: Option<Color>,
    pub sill: Option<Color>,
    pub string_course: Option<Color>,
    pub cornice: Option<Color>,
    pub reveal: f32,
    pub shutters: bool,
    pub bay_storeys: u8,
    pub balcony: Option<(Color, bool)>,
    pub hood: Hood,
    pub entry: Entry,
    pub eaves: Eaves,
    pub quoins: Option<Color>,
    pub rustic: bool,
}

impl Facade {
    pub fn plain(frame: Color) -> Facade {
        Facade { storey_h: 3.0, sill0: 0.95, bay_w: 2.6, win_w: 1.0, win_h: 1.5, panes: (1, 2), frame, lintel: None, sill: None, string_course: None, cornice: None, reveal: 0.1, shutters: false, bay_storeys: 0, balcony: None, hood: Hood::None, entry: Entry::Plain, eaves: Eaves::Plain, quoins: None, rustic: false }
    }
}

fn fit(f: &mut Facade, b: &Building) {
    match b.purpose.as_deref() {
        Some("place_of_worship" | "church" | "chapel" | "cathedral" | "mosque" | "synagogue") => {
            (f.storey_h, f.bay_w, f.win_w, f.win_h) = (b.height, 3.2, 1.0, (b.height * 0.5).clamp(1.6, 5.0));
            (f.panes, f.hood, f.eaves, f.shutters, f.balcony) = ((2, 6), Hood::Arch, Eaves::Plain, false, None);
            f.sill0 = (b.height - f.win_h) * 0.5;
        }
        Some("industrial" | "manufacture" | "warehouse" | "storage" | "hangar" | "stable" | "barn" | "farm_auxiliary" | "car_wash" | "service") => {
            (f.storey_h, f.bay_w, f.win_w, f.win_h) = (b.height, 5.0, 2.8, 0.8);
            (f.panes, f.hood, f.entry, f.eaves, f.shutters, f.balcony) = ((3, 1), Hood::None, Entry::Slab, Eaves::Plain, false, None);
            (f.lintel, f.string_course, f.cornice, f.quoins, f.rustic) = (None, None, None, None, false);
            f.sill0 = (b.height - 1.4).max(1.4);
        }
        Some("office" | "government" | "civic" | "public" | "hospital" | "clinic" | "doctors" | "health_centre" | "library" | "townhall" | "fire_station" | "police") => {
            (f.bay_w, f.win_w, f.win_h, f.panes, f.shutters, f.balcony) = (2.8, 2.0, f.win_h.max(1.5), (2, 1), false, None);
        }
        _ => {}
    }
}

fn dress(f: &mut Facade, b: &Building, map: &MapData, e: Era, wall_c: Color, seed: u32) {
    let (lat, lon) = map.lat_lon;
    let desert = map.region == "na_west" && lat < 36.0 && lon > -118.0;
    let masonry = matches!(b.wall, WallKind::Brick | WallKind::Stone);
    let house = matches!(b.kind, BuildingKind::House | BuildingKind::Terrace);
    let (stone, trim) = (srgb(206, 198, 180), srgb(228, 226, 218));
    match country(map) {
        "US" | "CA" if desert => {
            (f.eaves, f.reveal, f.lintel) = (if pitched_roof_less(b) { Eaves::Vigas } else { Eaves::Rafters }, 0.22, Some(srgb(112, 78, 52)));
            f.frame = pick(&[srgb(86, 58, 40), srgb(52, 92, 98), srgb(70, 46, 36), srgb(228, 224, 212)], seed >> 4);
        }
        "US" | "CA" => match (e, masonry) {
            (Era::Historic, true) => {
                (f.hood, f.entry, f.eaves) = (pick(&[Hood::Arch, Hood::Arch, Hood::Soldier], seed >> 6), Entry::Portal, Eaves::Brackets);
                f.quoins = (seed >> 8 & 3 == 0).then_some(stone);
            }
            (Era::Interwar, true) => (f.hood, f.entry) = (Hood::Soldier, Entry::Portal),
            (_, true) => (f.hood, f.entry) = (Hood::Soldier, Entry::Gable),
            (Era::Historic | Era::Interwar, false) => {
                f.eaves = if seed >> 8 & 1 == 0 || b.storey_count() < 2 { Eaves::Rafters } else { Eaves::Brackets };
                f.entry = Entry::Portal;
            }
            _ => f.entry = if seed >> 6 & 1 == 0 { Entry::Portal } else { Entry::Gable },
        },
        "GB" | "IE" => {
            f.hood = match e {
                Era::Historic if masonry => Hood::Arch,
                Era::Interwar | Era::Postwar if masonry => Hood::Soldier,
                _ => Hood::None,
            };
            f.entry = match e { Era::Historic => Entry::Portal, Era::Postwar => Entry::Slab, _ => Entry::Gable };
            f.quoins = (e == Era::Historic && b.wall == WallKind::Stone).then_some(stone);
        }
        "NL" | "BE" => {
            f.hood = if masonry { Hood::Soldier } else { Hood::None };
            f.entry = if e == Era::Historic { Entry::Portal } else { Entry::Slab };
        }
        _ => {
            let grand = e == Era::Historic && b.storey_count() >= 3;
            f.hood = if grand { Hood::Pediment } else if masonry { Hood::Soldier } else { Hood::None };
            f.rustic = grand && b.wall == WallKind::Plaster;
            f.quoins = (e == Era::Historic && house || grand && seed >> 5 & 1 == 0).then_some(crate::paint::mix(wall_c, trim, 0.6));
            f.entry = if matches!(e, Era::Historic | Era::Interwar) { Entry::Portal } else { Entry::Slab };
            if grand || e == Era::Historic { f.eaves = Eaves::Brackets }
        }
    }
    if f.hood != Hood::None && f.lintel.is_none() {
        f.lintel = Some(if masonry { crate::paint::shade(wall_c, 0.82) } else { trim });
    }
}

fn pitched_roof_less(b: &Building) -> bool {
    sim::map::pitched_roof(b).is_none() && (b.roof_faces.is_empty() || b.roof.shape == sim::map::RoofShape::Flat)
}

pub fn facade(b: &Building, map: &MapData, wall_c: Color, seed: u32) -> Facade {
    let c = country(map);
    let style = sim::map::style(b, map, seed);
    let e = style.era;
    let (white, stone, dark_frame) = (srgb(232, 230, 222), srgb(206, 198, 180), srgb(38, 36, 34));
    let tall = b.storeys >= 3.0 || b.height > 8.5;
    let mut f = Facade { sill: Some(stone), storey_h: style.storey_h, bay_w: style.bay_w, bay_storeys: style.bay_storeys, ..Facade::plain(white) };
    match e {
        Era::Historic => {
            let key = match c { "GB" | "IE" => "gb", "US" | "CA" => "us", "NL" | "BE" => "nl", "DE" | "AT" | "PL" | "CZ" => "de", "AU" | "NZ" => "au", _ => "default" };
            let r = &DATA.historic[key];
            (f.win_w, f.win_h, f.panes, f.reveal) = (r.win_w, r.win_h, r.panes, r.reveal);
            if !r.frames.is_empty() { f.frame = rgb(pick(&r.frames, seed)); }
            if let Some(l) = r.lintel { f.lintel = Some(rgb(l)); }
            if let Some(s) = r.sill { f.sill = Some(rgb(s)); }
            if !r.cornice.is_empty() { f.cornice = Some(rgb(pick(&r.cornice, seed >> 3))); }
            if key == "gb" {
                f.lintel = Some(if b.wall == WallKind::Brick { stone } else { white });
                f.string_course = (b.wall == WallKind::Brick && tall).then_some(stone);
            } else if r.band {
                let band = crate::paint::mix(wall_c, white, 0.5);
                (f.lintel, f.sill, f.string_course, f.cornice) = (Some(band), Some(band), Some(band), Some(band));
            }
        }
        Era::Interwar => {
            (f.win_w, f.win_h, f.panes, f.reveal) = (1.3, 1.4, (2, 2), 0.08);
            f.lintel = (b.wall == WallKind::Brick).then_some(crate::paint::shade(wall_c, 0.85));
            f.shutters = matches!(c, "US" | "CA") && matches!(b.wall, WallKind::Wood) && seed >> 5 & 1 == 0;
        }
        Era::Postwar | Era::Recent if matches!(c, "US" | "CA") && matches!(b.kind, BuildingKind::House | BuildingKind::Terrace) && !pitched_roof_less(b) => {
            (f.win_w, f.win_h, f.panes, f.sill, f.reveal) = (1.05, 1.5, (3, 2), Some(white), 0.06);
            f.shutters = b.wall != WallKind::Plaster && seed >> 5 & 3 != 0;
        }
        Era::Postwar => {
            (f.win_w, f.win_h, f.panes, f.reveal) = (2.0, 1.3, (2, 1), 0.05);
            f.frame = pick(&[white, srgb(150, 150, 148), srgb(90, 70, 52)], seed);
            f.sill = Some(srgb(150, 150, 146));
        }
        Era::Recent => {
            let home = matches!(b.kind, BuildingKind::House | BuildingKind::Terrace) && !pitched_roof_less(b);
            (f.win_w, f.win_h, f.panes, f.reveal) = (1.8, 1.9, if home { (2, 1) } else { (1, 1) }, 0.04);
            f.frame = if home { pick(&[white, white, srgb(58, 60, 62)], seed) } else { srgb(58, 60, 62) };
            f.sill = home.then_some(stone);
        }
    }
    let old = matches!(e, Era::Historic | Era::Interwar);
    let storeys = b.storey_count();
    f.balcony = (b.kind == BuildingKind::Apartments && storeys >= 3 || matches!(b.kind, BuildingKind::Other | BuildingKind::Terrace) && storeys >= if b.kind == BuildingKind::Terrace { 5 } else { 4 } && seed >> 13 & 3 != 0).then(|| match (c, e) {
        ("FR" | "ES" | "IT" | "PT" | "BE", Era::Historic | Era::Interwar) => (dark_frame, true),
        _ => (pick(&[white, srgb(150, 152, 150), srgb(90, 92, 96), crate::paint::mix(wall_c, white, 0.5)], seed >> 9), false),
    });
    if pitched_roof_less(b) && old && b.kind != BuildingKind::House && storeys >= 2 {
        f.cornice = f.cornice.or(Some(crate::paint::shade(wall_c, 0.8)));
    }
    f.win_w *= 0.92 + (seed % 5) as f32 * 0.04;
    f.shutters |= c == "FR" && storeys < 4 && matches!(b.kind, BuildingKind::House | BuildingKind::Terrace) && old;
    dress(&mut f, b, map, e, wall_c, seed);
    if let Some(hs) = b.style {
        use area::HouseStyle as H;
        match hs {
            H::Contemporary => {
                (f.win_w, f.win_h, f.panes) = (f.win_w.max(1.8), f.win_h.max(1.7), (1, 1));
                (f.frame, f.shutters, f.hood, f.entry, f.eaves) = (dark_frame, false, Hood::None, Entry::Slab, Eaves::Plain);
            }
            H::Ranch | H::RaisedRanch | H::SplitLevel => {
                (f.win_w, f.panes, f.entry) = ((f.win_w * 1.25).min(2.1), (2, 1), Entry::Gable);
                if !matches!(hs, H::Ranch) { f.shutters = false; }
            }
            H::Colonial => (f.win_w, f.panes, f.shutters, f.entry) = (f.win_w.min(1.1), (3, 2), b.wall != WallKind::Plaster, Entry::Portal),
            H::Cape => (f.win_w, f.panes, f.shutters) = (f.win_w.min(1.05), (2, 2), b.wall != WallKind::Plaster),
            H::Bungalow => (f.panes, f.eaves, f.entry) = ((3, 2), Eaves::Rafters, Entry::Gable),
            H::Townhouse => (f.win_w, f.entry) = (f.win_w.min(1.1), Entry::Portal),
            H::MultiFamily | H::Conventional => {}
        }
    }
    if f.shutters { f.win_w = f.win_w.min(1.25); }
    f.sill0 = (f.storey_h - f.win_h) * 0.55;
    fit(&mut f, b);
    f
}

pub fn wall_colour(b: &Building, map: &MapData, seed: u32) -> Option<Color> {
    let (lat, lon) = map.lat_lon;
    let nyc = (40.5..40.92).contains(&lat) && (-74.27..-73.68).contains(&lon);
    let key = match (country(map), b.wall) {
        ("GB" | "IE", WallKind::Brick) => "gb_brick",
        ("GB" | "IE", WallKind::Plaster) => "gb_plaster",
        ("US", WallKind::Brick | WallKind::Stone) if nyc && era(b, map) == Era::Historic && matches!(b.kind, BuildingKind::Terrace | BuildingKind::House) => "nyc_historic",
        ("NL" | "BE", WallKind::Brick) => "nl_brick",
        ("DE" | "AT", WallKind::Plaster) => "de_plaster",
        _ => return None,
    };
    let k = 0.92 + (seed >> 9 & 15) as f32 / 15.0 * 0.16;
    let [r, g, bl] = pick(&DATA.wall_colours[key], seed);
    Some(Color::srgb((r as f32 * k / 255.0).min(1.0), (g as f32 * k / 255.0).min(1.0), (bl as f32 * k / 255.0).min(1.0)))
}
