use std::collections::HashMap;
use std::sync::LazyLock;

use bevy::prelude::*;
use serde::Deserialize;
use sim::map::{dense_core, Building, BuildingKind, Era, MapData, WallKind};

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
}

#[derive(Deserialize)]
struct VernacularData {
    street: StreetRule,
    paving: HashMap<String, SurfCol>,
    playground: SurfCol,
    drive: (u32, SurfCol, SurfCol),
    historic: HistoricRule,
}

static DATA: LazyLock<VernacularData> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../assets/data/materials.json")).expect("materials.json")
});

#[derive(Clone, Copy)]
pub struct Streets {
    pub pavement: (Surface, Color),
    pub kerb: Color,
    pub road: (Surface, Color),
    pub paved_core: (Surface, Color),
}

pub fn streets(map: &MapData) -> Streets {
    let r = &DATA.street;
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

pub fn playground(a: &sim::map::Area) -> (Color, Surface, f32) {
    let (s, c) = a.surface.and_then(paving).unwrap_or_else(|| surf(DATA.playground));
    (c, s, 0.0)
}

pub fn road(w: &sim::map::Way, map: &MapData) -> (Surface, Color) {
    use sim::map::StreetSurface;
    match w.surface {
        Some(StreetSurface::PavingStones) => (Surface::BrickPaving, srgb(128, 113, 103)),
        Some(s) => paving(s).unwrap(),
        None if w.unpaved => (Surface::Gravel, srgb(145, 137, 119)),
        _ => streets(map).road,
    }
}

pub fn drive(seed: u32) -> (Surface, Color) {
    let (cut, a, b) = DATA.drive;
    surf(if seed % 10 < cut { a } else { b })
}

pub fn wall(wall: WallKind, seed: u32) -> (Surface, f32) {
    match wall {
        WallKind::Brick => (Surface::Brick, if seed & 1 == 0 { 0.25 } else { 0.75 }),
        WallKind::Wood => (Surface::Weatherboard, if seed & 1 == 0 { 0.15 } else { 0.45 }),
        WallKind::Plaster => (Surface::Render, 0.0),
        WallKind::Stone => (Surface::Stone, if seed & 1 == 0 { 0.25 } else { 0.75 }),
        WallKind::Concrete => (Surface::Concrete, 0.0),
        WallKind::Glass => (Surface::Glass, 0.08),
        WallKind::Metal => (Surface::Metal, 0.0),
    }
}

pub fn plinth(b: &Building) -> (Surface, Color) {
    match b.wall {
        WallKind::Stone => (Surface::Stone, srgb(140, 134, 124)),
        WallKind::Plaster => (Surface::Render, srgb(156, 152, 144)),
        _ => (Surface::Concrete, srgb(136, 133, 127)),
    }
}

pub fn pitched_roof(b: &Building) -> Surface {
    use area::RoofMaterial as M;
    match b.roof.material {
        Some(M::ClayTile) => Surface::ClayTile,
        Some(M::Metal) => Surface::Metal,
        Some(M::Slate) => Surface::Slate,
        Some(M::Shingle | M::Wood) => Surface::Shingle,
        Some(M::Bitumen) => Surface::Membrane,
        Some(M::Glass) => Surface::Glass,
        Some(M::Green) => Surface::Grass,
        Some(M::Other) | None => Surface::Shingle,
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
    pub era: Era,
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
    pub hood: Hood,
    pub entry: Entry,
    pub eaves: Eaves,
    pub quoins: Option<Color>,
    pub rustic: bool,
}

impl Facade {
    pub fn plain(frame: Color) -> Facade {
        Facade { era: Era::Interwar, storey_h: 3.0, sill0: 0.95, bay_w: 2.6, win_w: 1.0, win_h: 1.5, panes: (1, 2), frame, lintel: None, sill: None, string_course: None, cornice: None, reveal: 0.14, shutters: false, bay_storeys: 0, hood: Hood::None, entry: Entry::Plain, eaves: Eaves::Plain, quoins: None, rustic: false }
    }
}

fn fit(f: &mut Facade, b: &Building) {
    match b.purpose.as_deref() {
        Some("place_of_worship" | "church" | "chapel" | "cathedral" | "mosque" | "synagogue") => {
            (f.storey_h, f.bay_w, f.win_w, f.win_h) = (b.height, 3.2, 1.0, (b.height * 0.5).clamp(1.6, 5.0));
            (f.panes, f.hood, f.eaves, f.shutters) = ((2, 6), Hood::Arch, Eaves::Plain, false);
            f.sill0 = (b.height - f.win_h) * 0.5;
        }
        Some("industrial" | "manufacture" | "warehouse" | "storage" | "hangar" | "stable" | "barn" | "farm_auxiliary" | "car_wash" | "service") => {
            (f.storey_h, f.bay_w, f.win_w, f.win_h) = (b.height, 5.0, 2.8, 0.8);
            (f.panes, f.hood, f.entry, f.eaves, f.shutters) = ((3, 1), Hood::None, Entry::Slab, Eaves::Plain, false);
            (f.lintel, f.string_course, f.cornice, f.quoins, f.rustic) = (None, None, None, None, false);
            f.sill0 = (b.height - 1.4).max(1.4);
        }
        Some("office" | "government" | "civic" | "public" | "hospital" | "clinic" | "doctors" | "health_centre" | "library" | "townhall" | "fire_station" | "police") => {
            (f.bay_w, f.win_w, f.win_h, f.panes, f.shutters) = (2.8, 2.0, f.win_h.max(1.5), (2, 1), false);
        }
        _ => {}
    }
}

fn dress(f: &mut Facade, b: &Building, map: &MapData, e: Era, wall_c: Color, seed: u32) {
    let masonry = matches!(b.wall, WallKind::Brick | WallKind::Stone);
    let house = matches!(b.kind, BuildingKind::House | BuildingKind::Terrace);
    let trim = srgb(228, 226, 218);
    if map.is_arid() && b.wall == WallKind::Plaster && pitched_roof_less(b) {
        (f.eaves, f.reveal, f.lintel) = (Eaves::Vigas, 0.22, Some(srgb(112, 78, 52)));
        f.frame = pick(&[srgb(86, 58, 40), srgb(52, 92, 98), srgb(70, 46, 36), srgb(228, 224, 212)], seed >> 4);
    } else {
        let grand = e == Era::Historic && b.storey_count() >= 3;
        f.hood = if grand { Hood::Pediment } else if masonry { Hood::Soldier } else { Hood::None };
        f.rustic = grand && b.wall == WallKind::Plaster;
        f.quoins = (e == Era::Historic && house || grand && seed >> 5 & 1 == 0).then_some(crate::paint::mix(wall_c, trim, 0.6));
        f.entry = match e {
            Era::Historic | Era::Interwar => Entry::Portal,
            _ if house && !pitched_roof_less(b) => Entry::Gable,
            _ => Entry::Slab,
        };
        if grand || e == Era::Historic { f.eaves = Eaves::Brackets }
    }
    if f.hood != Hood::None && f.lintel.is_none() {
        f.lintel = Some(if masonry { crate::paint::shade(wall_c, 0.82) } else { trim });
    }
}

fn pitched_roof_less(b: &Building) -> bool {
    sim::map::pitched_roof(b).is_none() && (b.roof_faces.is_empty() || b.roof.shape == sim::map::RoofShape::Flat)
}

fn frame_colour(e: Era, wall: WallKind, style: Option<area::HouseStyle>, seed: u32) -> Color {
    let bronze = srgb(58, 48, 40);
    let charcoal = srgb(46, 50, 54);
    let stained = srgb(112, 78, 50);
    let walnut = srgb(84, 58, 40);
    let sage = srgb(94, 108, 96);
    let slate = srgb(76, 88, 98);
    let cream = srgb(214, 208, 194);
    let putty = srgb(186, 180, 168);
    let s = seed >> 1;
    if style == Some(area::HouseStyle::Contemporary) || matches!(wall, WallKind::Glass | WallKind::Metal) {
        return pick(&[charcoal, bronze, slate, srgb(62, 66, 70)], s);
    }
    match (e, wall) {
        (Era::Historic, WallKind::Brick | WallKind::Stone) => pick(&[bronze, stained, cream, sage, charcoal, walnut], s),
        (Era::Historic, WallKind::Plaster) => pick(&[stained, sage, slate, cream, bronze], s),
        (Era::Historic, WallKind::Wood) => pick(&[cream, sage, walnut, slate, bronze], s),
        (Era::Historic, _) => pick(&[bronze, charcoal, slate, cream], s),
        (Era::Interwar, WallKind::Wood) => pick(&[cream, stained, sage, bronze, putty], s),
        (Era::Interwar, _) => pick(&[bronze, charcoal, cream, stained, slate], s),
        (Era::Postwar, WallKind::Concrete | WallKind::Plaster) => pick(&[charcoal, bronze, putty, slate, stained], s),
        (Era::Postwar, _) => pick(&[bronze, putty, charcoal, stained, cream], s),
        (Era::Recent, WallKind::Wood) => pick(&[charcoal, bronze, cream, sage, stained], s),
        (Era::Recent, _) => pick(&[charcoal, bronze, slate, putty], s),
    }
}

fn reveal_depth(e: Era, wall: WallKind, seed: u32) -> f32 {
    let jitter = (seed % 3) as f32 * 0.015;
    match (wall, e) {
        (WallKind::Brick | WallKind::Stone, Era::Historic) => (0.19 + jitter).min(0.22),
        (WallKind::Brick | WallKind::Stone, Era::Interwar) => 0.17 + jitter * 0.5,
        (WallKind::Brick | WallKind::Stone, _) => 0.16 + jitter * 0.5,
        (WallKind::Plaster, Era::Historic) => 0.18 + jitter,
        (WallKind::Plaster, Era::Interwar) => 0.16,
        (WallKind::Concrete, Era::Historic | Era::Interwar) => 0.16,
        (WallKind::Wood, Era::Historic | Era::Interwar) => 0.14,
        (WallKind::Wood | WallKind::Glass | WallKind::Metal, _) => 0.12 + jitter * 0.5,
        _ => 0.14,
    }
}

pub fn facade(b: &Building, map: &MapData, wall_c: Color, seed: u32) -> Facade {
    let style = sim::map::style(b, map, seed);
    let e = style.era;
    let stone = srgb(206, 198, 180);
    let frame = frame_colour(e, b.wall, b.style, seed);
    let mut f = Facade { era: e, sill: Some(stone), storey_h: style.storey_h, bay_w: style.bay_w, bay_storeys: style.bay_storeys, reveal: reveal_depth(e, b.wall, seed), ..Facade::plain(frame) };
    match e {
        Era::Historic => {
            let r = &DATA.historic;
            (f.win_w, f.win_h, f.panes) = (r.win_w, r.win_h, r.panes);
            f.reveal = f.reveal.max(r.reveal);
            if !r.frames.is_empty() { f.frame = rgb(pick(&r.frames, seed)); }
            if let Some(l) = r.lintel { f.lintel = Some(rgb(l)); }
            if let Some(s) = r.sill { f.sill = Some(rgb(s)); }
            if !r.cornice.is_empty() { f.cornice = Some(rgb(pick(&r.cornice, seed >> 3))); }
        }
        Era::Interwar => {
            (f.win_w, f.win_h, f.panes) = (1.3, 1.4, (2, 2));
            f.lintel = (b.wall == WallKind::Brick).then_some(crate::paint::shade(wall_c, 0.85));
            f.shutters = b.wall == WallKind::Wood && seed >> 5 & 1 == 0;
        }
        Era::Postwar => {
            (f.win_w, f.win_h, f.panes) = (1.8, 1.35, (2, 1));
            f.sill = Some(srgb(150, 150, 146));
        }
        Era::Recent => {
            let home = matches!(b.kind, BuildingKind::House | BuildingKind::Terrace) && !pitched_roof_less(b);
            (f.win_w, f.win_h, f.panes) = (1.8, 1.9, if home { (2, 1) } else { (1, 1) });
            f.sill = home.then_some(stone);
        }
    }
    let old = matches!(e, Era::Historic | Era::Interwar);
    if pitched_roof_less(b) && old && b.kind != BuildingKind::House && b.storey_count() >= 2 {
        f.cornice = f.cornice.or(Some(crate::paint::shade(wall_c, 0.8)));
    }
    f.win_w *= 0.92 + (seed % 5) as f32 * 0.04;
    dress(&mut f, b, map, e, wall_c, seed);
    if let Some(hs) = b.style {
        use area::HouseStyle as H;
        match hs {
            H::Contemporary => {
                (f.win_w, f.win_h, f.panes) = (f.win_w.max(1.8), f.win_h.max(1.7), (1, 1));
                (f.shutters, f.hood, f.entry, f.eaves) = (false, Hood::None, Entry::Slab, Eaves::Plain);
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

#[cfg(test)]
mod tests {
    use super::*;
    use sim::map::{test_map, Vec2};

    #[test]
    fn facade_reveals_and_frames_vary_by_era_and_wall() {
        let map = test_map();
        let poly = vec![Vec2::new(0.0, 0.0), Vec2::new(10.0, 0.0), Vec2::new(10.0, 8.0), Vec2::new(0.0, 8.0)];
        let wall_c = srgb(180, 140, 120);
        let mut frames = Vec::new();
        for (year, wall, lo, hi) in [
            (1890, WallKind::Brick, 0.16, 0.22),
            (1900, WallKind::Stone, 0.16, 0.22),
            (1930, WallKind::Wood, 0.12, 0.15),
            (2015, WallKind::Glass, 0.12, 0.15),
            (2010, WallKind::Metal, 0.12, 0.15),
        ] {
            let mut b = Building::new(BuildingKind::Apartments, poly.clone(), 9.0);
            b.year = Some(year);
            b.wall = wall;
            for seed in 0..8 {
                let fa = facade(&b, &map, wall_c, seed * 7 + 3);
                assert!(fa.reveal >= lo && fa.reveal <= hi, "reveal {} out of [{}, {}] for ({year}, {wall:?})", fa.reveal, lo, hi);
                frames.push(fa.frame.to_srgba().to_u8_array());
            }
        }
        frames.sort();
        frames.dedup();
        assert!(frames.len() >= 4);
    }
}
