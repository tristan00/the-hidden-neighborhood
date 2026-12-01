
use bevy::prelude::*;
use sim::map::{country, dense_core, era, Building, BuildingKind, Era, MapData, WallKind};

use crate::surface::Surface;

fn srgb(r: u8, g: u8, b: u8) -> Color {
    Color::srgb_u8(r, g, b)
}

#[derive(Clone, Copy)]
pub struct Streets {
    pub pavement: (Surface, Color),
    pub kerb: Color,
    pub road: (Surface, Color),
    pub paved_core: (Surface, Color),
}

pub fn streets(map: &MapData) -> Streets {
    let asphalt = (Surface::Asphalt, srgb(70, 71, 73));
    let granite = srgb(140, 138, 133);
    let s = match country(map) {
        "GB" | "IE" => Streets {
            pavement: if dense_core(map) { (Surface::Flags, srgb(150, 148, 142)) } else { (Surface::Asphalt, srgb(92, 91, 89)) },
            kerb: granite,
            road: asphalt,
            paved_core: (Surface::Flags, srgb(146, 144, 138)),
        },
        "US" | "CA" => Streets {
            pavement: (Surface::Sidewalk, srgb(158, 154, 146)),
            kerb: srgb(168, 164, 156),
            road: asphalt,
            paved_core: (Surface::Sidewalk, srgb(170, 166, 158)),
        },
        "NL" | "BE" => Streets {
            pavement: (Surface::Tiles, srgb(156, 151, 144)),
            kerb: srgb(150, 146, 140),
            road: (Surface::BrickPaving, srgb(106, 86, 78)),
            paved_core: (Surface::BrickPaving, srgb(100, 70, 60)),
        },
        "DE" | "AT" | "PL" | "CZ" => Streets {
            pavement: (Surface::Mosaic, srgb(136, 132, 126)),
            kerb: granite,
            road: asphalt,
            paved_core: (Surface::Mosaic, srgb(130, 126, 120)),
        },
        "FR" => Streets {
            pavement: if dense_core(map) { (Surface::Flags, srgb(164, 158, 148)) } else { (Surface::Asphalt, srgb(108, 102, 98)) },
            kerb: granite,
            road: asphalt,
            paved_core: (Surface::Flags, srgb(160, 154, 144)),
        },
        "CH" => Streets {
            pavement: (Surface::Asphalt, srgb(98, 98, 98)),
            kerb: granite,
            road: asphalt,
            paved_core: (Surface::Asphalt, srgb(104, 104, 104)),
        },
        "ES" | "IT" | "PT" => Streets {
            pavement: (Surface::Flags, srgb(164, 158, 148)),
            kerb: granite,
            road: asphalt,
            paved_core: (Surface::Flags, srgb(160, 154, 144)),
        },
        "AU" | "NZ" => Streets {
            pavement: (Surface::Asphalt, srgb(84, 84, 84)),
            kerb: srgb(78, 81, 86),
            road: asphalt,
            paved_core: (Surface::Asphalt, srgb(88, 88, 88)),
        },
        _ => Streets {
            pavement: (Surface::Sidewalk, srgb(172, 168, 160)),
            kerb: srgb(160, 156, 150),
            road: asphalt,
            paved_core: (Surface::Sidewalk, srgb(166, 162, 154)),
        },
    };
    s
}

pub fn paving(s: sim::map::StreetSurface) -> Option<(Surface, Color)> {
    use sim::map::StreetSurface;
    Some(match s {
        StreetSurface::Asphalt => (Surface::Asphalt, srgb(70, 71, 73)),
        StreetSurface::Concrete => (Surface::Concrete, srgb(147, 145, 139)),
        StreetSurface::PavingStones => return None,
        StreetSurface::Sett => (Surface::Setts, srgb(112, 108, 102)),
        StreetSurface::Gravel => (Surface::Gravel, srgb(145, 137, 119)),
        StreetSurface::Dirt => (Surface::Soil, srgb(119, 102, 76)),
        StreetSurface::Grass => (Surface::Grass, srgb(104, 124, 72)),
        StreetSurface::Sand => (Surface::Sand, srgb(196, 176, 134)),
        StreetSurface::Rubber => (Surface::Safety, srgb(150, 78, 62)),
        StreetSurface::ArtificialTurf => (Surface::Grass, srgb(58, 112, 62)),
        StreetSurface::Woodchips => (Surface::Chips, srgb(136, 102, 70)),
        StreetSurface::Wood => (Surface::Boards, srgb(140, 112, 82)),
        StreetSurface::Clay => (Surface::Soil, srgb(168, 96, 66)),
    })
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
    let (s, c) = a.surface.and_then(paving).unwrap_or(match country(map) {
        "US" | "CA" => (Surface::Chips, srgb(136, 102, 70)),
        "FR" => (Surface::Safety, srgb(74, 120, 104)),
        "NL" | "DE" => (Surface::Sand, srgb(196, 176, 134)),
        _ => (Surface::Safety, srgb(104, 92, 84)),
    });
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
    let asphalt = (Surface::Asphalt, srgb(84, 84, 85));
    let concrete = (Surface::Concrete, srgb(163, 159, 151));
    let block = (Surface::BrickPaving, srgb(134, 112, 98));
    let gravel = (Surface::Gravel, srgb(168, 158, 138));
    let odds = match country(map) {
        "US" | "CA" if map.region == "na_east" => [(6, asphalt), (4, concrete)],
        "US" | "CA" | "AU" | "NZ" => [(1, asphalt), (9, concrete)],
        "GB" | "IE" => [(5, block), (5, asphalt)],
        "NL" | "BE" | "DE" | "AT" => [(8, block), (2, gravel)],
        _ => [(5, gravel), (5, concrete)],
    };
    if seed % 10 < odds[0].0 { odds[0].1 } else { odds[1].1 }
}

pub fn wall(wall: WallKind, map: &MapData) -> (Surface, f32) {
    let c = country(map);
    match wall {
        WallKind::Brick => {
            let flemish = matches!(c, "GB" | "IE" | "NL" | "BE");
            (Surface::Brick, if flemish { 0.8 } else { 0.2 })
        }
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
    if b.wall_source != sim::map::Source::Generated || b.wall_colour.is_some() || !matches!(b.kind, BuildingKind::House | BuildingKind::Terrace) || !(2.5..9.5).contains(&b.height) || b.height < 4.5 && b.roof.shape != sim::map::RoofShape::Gambrel || b.storey_count() > 3 { return None; }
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
        Some(M::ClayTile) => return Surface::ClayTile,
        Some(M::Metal) => return Surface::Metal,
        Some(M::Slate) => return Surface::Slate,
        Some(M::Shingle | M::Wood) => return Surface::Shingle,
        Some(M::Bitumen) => return Surface::Membrane,
        Some(M::Glass) => return Surface::Glass,
        Some(M::Green) => return Surface::Grass,
        Some(M::Other) | None => {}
    }
    match country(map) {
        "US" | "CA" => Surface::Shingle,
        "AU" | "NZ" => {
            if matches!(b.kind, BuildingKind::Shed | BuildingKind::Garage) {
                Surface::Metal
            } else {
                Surface::ClayTile
            }
        }
        "GB" | "IE" => Surface::Slate,
        "NL" | "BE" | "DE" | "AT" | "FR" | "CH" | "PL" | "CZ" => Surface::ClayTile,
        _ => Surface::Shingle,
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
            (f.bay_w, f.win_w, f.win_h, f.panes) = (2.8, 2.0, f.win_h.max(1.5), (2, 1));
            (f.shutters, f.balcony) = (false, None);
        }
        _ => {}
    }
}

fn dress(f: &mut Facade, b: &Building, map: &MapData, e: Era, wall_c: Color, seed: u32) {
    let (lat, lon) = map.lat_lon;
    let desert = map.region == "na_west" && lat < 36.0 && lon > -118.0;
    let masonry = matches!(b.wall, WallKind::Brick | WallKind::Stone);
    let house = matches!(b.kind, BuildingKind::House | BuildingKind::Terrace);
    let flat = pitched_roof_less(b);
    let stone = srgb(206, 198, 180);
    let trim = srgb(228, 226, 218);
    match country(map) {
        "US" | "CA" if desert => {
            f.eaves = if flat { Eaves::Vigas } else { Eaves::Rafters };
            f.reveal = 0.22;
            f.lintel = Some(srgb(112, 78, 52));
            f.frame = pick(&[srgb(86, 58, 40), srgb(52, 92, 98), srgb(70, 46, 36), srgb(228, 224, 212)], seed >> 4);
        }
        "US" | "CA" => {
            match (e, masonry) {
                (Era::Historic, true) => {
                    f.hood = pick(&[Hood::Arch, Hood::Arch, Hood::Soldier], seed >> 6);
                    f.entry = Entry::Portal;
                    f.eaves = Eaves::Brackets;
                    f.quoins = (seed >> 8 & 3 == 0).then_some(stone);
                }
                (Era::Interwar, true) => {
                    f.hood = Hood::Soldier;
                    f.entry = Entry::Portal;
                }
                (_, true) => {
                    f.hood = Hood::Soldier;
                    f.entry = Entry::Gable;
                }
                (Era::Historic | Era::Interwar, false) => {
                    f.eaves = if seed >> 8 & 1 == 0 || b.storey_count() < 2 { Eaves::Rafters } else { Eaves::Brackets };
                    f.entry = Entry::Portal;
                }
                _ => f.entry = if seed >> 6 & 1 == 0 { Entry::Portal } else { Entry::Gable },
            }
        }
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

fn pick<T: Copy>(items: &[T], h: u32) -> T {
    items[h as usize % items.len()]
}

pub fn facade(b: &Building, map: &MapData, wall_c: Color, seed: u32) -> Facade {
    let c = country(map);
    let style = sim::map::style(b, map, seed);
    let e = style.era;
    let white = srgb(232, 230, 222);
    let stone = srgb(206, 198, 180);
    let dark_frame = srgb(38, 36, 34);
    let tall = b.storeys >= 3.0 || b.height > 8.5;
    let mut f = Facade { sill: Some(stone), storey_h: style.storey_h, bay_w: style.bay_w, bay_storeys: style.bay_storeys, ..Facade::plain(white) };
    match e {
        Era::Historic => match c {
            "GB" | "IE" => {
                f.win_w = 0.95;
                f.win_h = 1.65;
                f.panes = (2, 2);
                f.lintel = Some(if b.wall == WallKind::Brick { stone } else { white });
                f.string_course = (b.wall == WallKind::Brick && tall).then_some(stone);
                f.cornice = Some(white);
                f.reveal = 0.11;
            }
            "US" | "CA" => {
                f.win_w = 0.95;
                f.win_h = 1.8;
                f.panes = (1, 2);
                f.frame = pick(&[dark_frame, srgb(70, 46, 34), white], seed);
                f.lintel = Some(stone);
                f.cornice = Some(pick(&[dark_frame, srgb(72, 52, 42), srgb(120, 104, 88)], seed >> 3));
                f.reveal = 0.14;
            }
            "NL" | "BE" => {
                f.win_w = 1.1;
                f.win_h = 1.9;
                f.panes = (2, 3);
                f.frame = pick(&[white, white, srgb(32, 52, 40), dark_frame], seed);
                f.lintel = Some(white);
                f.sill = Some(white);
                f.cornice = Some(white);
                f.reveal = 0.09;
            }
            "DE" | "AT" | "PL" | "CZ" => {
                f.win_w = 1.15;
                f.win_h = 1.9;
                f.panes = (2, 3);
                let band = crate::paint::mix(wall_c, white, 0.5);
                f.lintel = Some(band);
                f.sill = Some(band);
                f.string_course = Some(band);
                f.cornice = Some(band);
                f.reveal = 0.16;
            }
            "AU" | "NZ" => {
                f.win_w = 1.0;
                f.win_h = 1.7;
                f.panes = (1, 2);
                f.lintel = Some(stone);
                f.reveal = 0.1;
            }
            _ => {
                f.lintel = Some(stone);
                f.panes = (2, 2);
            }
        },
        Era::Interwar => {
            f.win_w = 1.3;
            f.win_h = 1.4;
            f.panes = (2, 2);
            f.lintel = (b.wall == WallKind::Brick).then_some(crate::paint::shade(wall_c, 0.85));
            f.shutters = matches!(c, "US" | "CA") && matches!(b.wall, WallKind::Wood) && seed >> 5 & 1 == 0;
            f.reveal = 0.08;
        }
        Era::Postwar | Era::Recent if matches!(c, "US" | "CA") && matches!(b.kind, BuildingKind::House | BuildingKind::Terrace) && !pitched_roof_less(b) => {
            f.win_w = 1.05;
            f.win_h = 1.5;
            f.panes = (3, 2);
            f.sill = Some(white);
            f.shutters = b.wall != WallKind::Plaster && seed >> 5 & 3 != 0;
            f.reveal = 0.06;
        }
        Era::Postwar => {
            f.win_w = 2.0;
            f.win_h = 1.3;
            f.panes = (2, 1);
            f.frame = pick(&[white, srgb(150, 150, 148), srgb(90, 70, 52)], seed);
            f.sill = Some(srgb(150, 150, 146));
            f.reveal = 0.05;
        }
        Era::Recent => {
            f.win_w = 1.8;
            f.win_h = 1.9;
            f.panes = (1, 1);
            let home = matches!(b.kind, BuildingKind::House | BuildingKind::Terrace) && !pitched_roof_less(b);
            f.frame = if home { pick(&[white, white, srgb(58, 60, 62)], seed) } else { srgb(58, 60, 62) };
            f.panes = if home { (2, 1) } else { (1, 1) };
            f.sill = home.then_some(stone);
            f.reveal = 0.04;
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
    let proportion = 0.92 + (seed % 5) as f32 * 0.04;
    f.win_w *= proportion;
    f.shutters |= c == "FR" && b.storey_count() < 4 && matches!(b.kind, BuildingKind::House | BuildingKind::Terrace) && matches!(e, Era::Historic | Era::Interwar);
    dress(&mut f, b, map, e, wall_c, seed);
    if let Some(hs) = b.style {
        use area::HouseStyle as H;
        match hs {
            H::Contemporary => {
                (f.win_w, f.win_h, f.panes) = (f.win_w.max(1.8), f.win_h.max(1.7), (1, 1));
                (f.frame, f.shutters, f.hood, f.entry, f.eaves) = (dark_frame, false, Hood::None, Entry::Slab, Eaves::Plain);
            }
            H::Ranch | H::RaisedRanch | H::SplitLevel => {
                (f.win_w, f.panes) = ((f.win_w * 1.25).min(2.1), (2, 1));
                if !matches!(hs, H::Ranch) { f.shutters = false; }
                f.entry = Entry::Gable;
            }
            H::Colonial => {
                (f.win_w, f.panes, f.shutters, f.entry) = (f.win_w.min(1.1), (3, 2), b.wall != WallKind::Plaster, Entry::Portal);
            }
            H::Cape => {
                (f.win_w, f.panes, f.shutters) = (f.win_w.min(1.05), (2, 2), b.wall != WallKind::Plaster);
            }
            H::Bungalow => {
                (f.panes, f.eaves, f.entry) = ((3, 2), Eaves::Rafters, Entry::Gable);
            }
            H::Townhouse => {
                (f.win_w, f.entry) = (f.win_w.min(1.1), Entry::Portal);
            }
            H::MultiFamily | H::Conventional => {}
        }
    }
    if f.shutters { f.win_w = f.win_w.min(1.25); }
    f.sill0 = (f.storey_h - f.win_h) * 0.55;
    fit(&mut f, b);
    f
}

pub fn wall_colour(b: &Building, map: &MapData, seed: u32) -> Option<Color> {
    let c = country(map);
    let (lat, lon) = map.lat_lon;
    let nyc = (40.5..40.92).contains(&lat) && (-74.27..-73.68).contains(&lon);
    let k = 0.92 + (seed >> 9 & 15) as f32 / 15.0 * 0.16;
    let v = |r: f32, g: f32, bl: f32| Color::srgb((r * k / 255.0).min(1.0), (g * k / 255.0).min(1.0), (bl * k / 255.0).min(1.0));
    let historic = era(b, map) == Era::Historic;
    match (c, b.wall) {
        ("GB" | "IE", WallKind::Brick) => Some(pick(
            &[v(176.0, 150.0, 112.0), v(168.0, 140.0, 104.0), v(184.0, 158.0, 120.0), v(150.0, 78.0, 60.0), v(160.0, 132.0, 98.0)],
            seed,
        )),
        ("GB" | "IE", WallKind::Plaster) => Some(pick(&[v(236.0, 232.0, 222.0), v(232.0, 224.0, 204.0), v(226.0, 226.0, 220.0)], seed)),
        ("US", WallKind::Brick | WallKind::Stone) if nyc && historic && matches!(b.kind, BuildingKind::Terrace | BuildingKind::House) => Some(pick(
            &[v(104.0, 74.0, 60.0), v(96.0, 68.0, 56.0), v(116.0, 84.0, 66.0), v(150.0, 70.0, 52.0), v(196.0, 186.0, 166.0)],
            seed,
        )),
        ("NL" | "BE", WallKind::Brick) => Some(pick(&[v(112.0, 58.0, 44.0), v(92.0, 54.0, 44.0), v(128.0, 70.0, 52.0), v(74.0, 46.0, 40.0)], seed)),
        ("DE" | "AT", WallKind::Plaster) => Some(pick(
            &[v(226.0, 210.0, 176.0), v(214.0, 190.0, 150.0), v(200.0, 196.0, 186.0), v(222.0, 190.0, 168.0), v(190.0, 196.0, 190.0), v(232.0, 224.0, 200.0)],
            seed,
        )),
        _ => None,
    }
}
