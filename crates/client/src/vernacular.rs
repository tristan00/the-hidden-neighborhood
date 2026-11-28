//! How a place builds and paves, by country and region: what its pavements, kerbs, side streets, walls and roofs
//! are made of. The description says where things are and, where a source saw it, what they are made of; this says
//! how that material is laid there (a London brick wall is Flemish bond, a Brooklyn one stretcher bond), and fills
//! in the usual material where no source saw one.

use bevy::prelude::*;
use sim::map::{Building, BuildingKind, MapData, WallKind};

use crate::surface::Surface;

fn srgb(r: u8, g: u8, b: u8) -> Color {
    Color::srgb_u8(r, g, b)
}

/// The country the place is in, from the map, else guessed from its region.
pub fn country(map: &MapData) -> &str {
    if !map.country.is_empty() {
        return map.country.as_str();
    }
    match map.region.as_str() {
        "uk_ireland" => "GB",
        "na_east" | "na_west" => "US",
        "au_east" | "au_south" => "AU",
        "nz" => "NZ",
        _ => "",
    }
}

#[derive(Clone, Copy)]
pub struct Streets {
    pub pavement: (Surface, Color),
    pub kerb: Color,
    pub road: (Surface, Color),
    /// What open ground with nothing mapped on it is: lawn in a suburb, paving in a dense core.
    pub paved_core: (Surface, Color),
}

pub fn streets(map: &MapData) -> Streets {
    let asphalt = (Surface::Asphalt, srgb(70, 71, 73));
    let granite = srgb(140, 138, 133);
    let s = match country(map) {
        "GB" | "IE" => Streets {
            pavement: (Surface::Flags, srgb(150, 148, 142)),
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
            road: asphalt,
            paved_core: (Surface::BrickPaving, srgb(100, 70, 60)),
        },
        "DE" | "AT" | "PL" | "CZ" => Streets {
            pavement: (Surface::Mosaic, srgb(136, 132, 126)),
            kerb: granite,
            road: asphalt,
            paved_core: (Surface::Mosaic, srgb(130, 126, 120)),
        },
        "FR" => Streets {
            pavement: if dense_core(map) { (Surface::Flags, srgb(164, 158, 148)) } else { (Surface::Asphalt, srgb(118, 96, 90)) },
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

pub fn road(w: &sim::map::Way, map: &MapData) -> (Surface, Color) {
    use sim::map::StreetSurface;
    match w.surface {
        Some(StreetSurface::Concrete) => (Surface::Concrete, srgb(147, 145, 139)),
        Some(StreetSurface::PavingStones) => (Surface::BrickPaving, srgb(128, 113, 103)),
        Some(StreetSurface::Sett) => (Surface::Setts, srgb(112, 108, 102)),
        Some(StreetSurface::Gravel) => (Surface::Gravel, srgb(145, 137, 119)),
        Some(StreetSurface::Dirt) => (Surface::Soil, srgb(119, 102, 76)),
        Some(StreetSurface::Grass) => (Surface::Grass, srgb(104, 124, 72)),
        None if w.unpaved => (Surface::Gravel, srgb(145, 137, 119)),
        None if matches!(country(map), "NL" | "BE") && w.width < 7.0 && w.lanes.unwrap_or(0) < 2 && w.center_marking != Some(true) => (Surface::BrickPaving, srgb(126, 90, 76)),
        _ => streets(map).road,
    }
}

/// Share of the map under buildings: above about a quarter the place is a dense core with paved ground between.
pub fn built_share(map: &MapData) -> f32 {
    let area: f32 = map.buildings.iter().map(|b| crate::geom::signed_area(&b.footprint).abs()).sum();
    area / (map.width * map.height).max(1.0)
}

pub fn dense_core(map: &MapData) -> bool {
    built_share(map) > 0.24
}

/// How a wall of this material is laid in this place, and the variant the shader reads (brick bond, board width).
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

pub fn upper_wall(b: &Building, map: &MapData) -> Option<(WallKind, Color)> {
    if b.wall_source != sim::map::Source::Generated || b.wall_colour.is_some() || !matches!(b.kind, BuildingKind::House | BuildingKind::Terrace) || !(2.5..9.5).contains(&b.height) || b.height < 4.5 && b.roof.shape != sim::map::RoofShape::Gambrel || b.storey_count() > 3 { return None; }
    let p = crate::world_mesh::centroid(&b.footprint);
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

/// What a pitched roof is covered with: clay or metal where the data says, else the place's usual covering.
pub fn pitched_roof(b: &Building, map: &MapData) -> Surface {
    if b.roof.clay_tile {
        return Surface::ClayTile;
    }
    if b.roof.metal {
        return Surface::Metal;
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

/// The period a building's front belongs to, from its year where a register gives one, else what its kind and
/// place make most likely (a terrace in a dense old core is old).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Era {
    /// Before 1919: sash windows, stone or brick lintels, cornices.
    Historic,
    /// 1919-1945.
    Interwar,
    /// 1946-1985: wide plain openings, little trim.
    Postwar,
    /// After 1985.
    Recent,
}

pub fn era(b: &Building, map: &MapData) -> Era {
    match b.year {
        Some(y) if y < 1919 => Era::Historic,
        Some(y) if y < 1946 => Era::Interwar,
        Some(y) if y < 1986 => Era::Postwar,
        Some(_) => Era::Recent,
        None => {
            let old_core = dense_core(map) && matches!(b.wall, WallKind::Brick | WallKind::Stone | WallKind::Plaster);
            match b.kind {
                BuildingKind::Terrace | BuildingKind::Apartments | BuildingKind::Shop | BuildingKind::Restaurant if old_core => Era::Historic,
                BuildingKind::Terrace if matches!(country(map), "GB" | "IE" | "NL" | "BE") => Era::Historic,
                BuildingKind::Other | BuildingKind::School => Era::Postwar,
                _ => Era::Interwar,
            }
        }
    }
}

/// How a front is composed: storey height, window size and spacing, glazing bars, and the trim around them.
#[derive(Clone, Copy, Debug)]
pub struct Facade {
    pub storey_h: f32,
    /// Height of the first window sill above the ground.
    pub sill0: f32,
    pub bay_w: f32,
    pub win_w: f32,
    pub win_h: f32,
    /// Glazing bars: columns and rows of panes in one window.
    pub panes: (u8, u8),
    pub frame: Color,
    /// A lintel above each window: its colour, or none.
    pub lintel: Option<Color>,
    /// A projecting sill under each window.
    pub sill: Option<Color>,
    /// A band at each floor line.
    pub string_course: Option<Color>,
    /// A cornice along the top of a flat-roofed front.
    pub cornice: Option<Color>,
    /// How deep the window sits in the wall (deep in old masonry, flush in modern fronts).
    pub reveal: f32,
    pub shutters: bool,
    pub porch: bool,
    pub bay_storeys: u8,
    pub balcony: Option<(Color, bool)>,
    pub dormers: bool,
}

fn pitched_roof_less(b: &Building) -> bool {
    sim::map::pitched_roof(b).is_none() && (b.roof_faces.is_empty() || b.roof.shape == sim::map::RoofShape::Flat)
}

fn pick<T: Copy>(items: &[T], h: u32) -> T {
    items[h as usize % items.len()]
}

pub fn facade(b: &Building, map: &MapData, wall_c: Color, seed: u32) -> Facade {
    let c = country(map);
    let e = era(b, map);
    let white = srgb(232, 230, 222);
    let stone = srgb(206, 198, 180);
    let dark_frame = srgb(38, 36, 34);
    let tall = b.storeys >= 3.0 || b.height > 8.5;
    let mut f = Facade {
        storey_h: 3.0,
        sill0: 0.95,
        bay_w: 2.6,
        win_w: 1.0,
        win_h: 1.5,
        panes: (1, 2),
        frame: white,
        lintel: None,
        sill: Some(stone),
        string_course: None,
        cornice: None,
        reveal: 0.1,
        shutters: false,
        porch: false,
        bay_storeys: 0,
        balcony: None,
        dormers: false,
    };
    match e {
        Era::Historic => match c {
            "GB" | "IE" => {
                f.storey_h = 3.1;
                f.bay_w = 2.3;
                f.win_w = 0.95;
                f.win_h = 1.65;
                f.panes = (2, 2);
                f.lintel = Some(if b.wall == WallKind::Brick { stone } else { white });
                f.string_course = (b.wall == WallKind::Brick && tall).then_some(stone);
                f.cornice = Some(white);
                f.reveal = 0.11;
            }
            "US" | "CA" => {
                f.storey_h = 3.4;
                f.bay_w = 2.0;
                f.win_w = 0.95;
                f.win_h = 1.8;
                f.panes = (1, 2);
                f.frame = pick(&[dark_frame, srgb(70, 46, 34), white], seed);
                f.lintel = Some(stone);
                f.cornice = Some(pick(&[dark_frame, srgb(72, 52, 42), srgb(120, 104, 88)], seed >> 3));
                f.reveal = 0.14;
            }
            "NL" | "BE" => {
                f.storey_h = 3.2;
                f.bay_w = 1.9;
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
                f.storey_h = 3.6;
                f.bay_w = 2.4;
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
                f.storey_h = 3.3;
                f.bay_w = 2.4;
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
            f.storey_h = 2.9;
            f.bay_w = 2.6;
            f.win_w = 1.3;
            f.win_h = 1.4;
            f.panes = (2, 2);
            f.lintel = (b.wall == WallKind::Brick).then_some(crate::paint::shade(wall_c, 0.85));
            f.shutters = matches!(c, "US" | "CA") && matches!(b.wall, WallKind::Wood) && seed >> 5 & 1 == 0;
            f.reveal = 0.08;
        }
        Era::Postwar => {
            f.storey_h = 2.8;
            f.bay_w = 3.0;
            f.win_w = 2.0;
            f.win_h = 1.3;
            f.panes = (2, 1);
            f.frame = pick(&[white, srgb(150, 150, 148), srgb(90, 70, 52)], seed);
            f.sill = Some(srgb(150, 150, 146));
            f.reveal = 0.05;
        }
        Era::Recent => {
            f.storey_h = 2.9;
            f.bay_w = 3.0;
            f.win_w = 1.8;
            f.win_h = 1.9;
            f.panes = (1, 1);
            f.frame = srgb(58, 60, 62);
            f.sill = None;
            f.reveal = 0.04;
        }
    }
    if b.storeys >= 1.0 {
        let measured = (b.height - 0.3) / b.storey_count().max(1) as f32;
        if (2.5..4.5).contains(&measured) {
            f.storey_h = measured;
        }
    }
    let old = matches!(e, Era::Historic | Era::Interwar);
    let house = matches!(b.kind, BuildingKind::House | BuildingKind::Terrace);
    let storeys = b.storey_count();
    f.porch = matches!(c, "US" | "CA" | "AU" | "NZ") && b.kind == BuildingKind::House && storeys <= 2 && (old || seed >> 7 & 3 == 0);
    f.bay_storeys = match c {
        "GB" | "IE" if house && old => if e == Era::Historic && storeys >= 2 { 2 } else { 1 },
        "US" | "CA" if house && e == Era::Historic && b.wall == WallKind::Wood && !dense_core(map) || map.region == "na_west" && house && old => storeys.min(3),
        _ => 0,
    };
    f.balcony = (b.kind == BuildingKind::Apartments && storeys >= 3 || matches!(b.kind, BuildingKind::Other | BuildingKind::Terrace) && storeys >= if b.kind == BuildingKind::Terrace { 5 } else { 4 } && seed >> 13 & 3 != 0).then(|| match (c, e) {
        ("FR" | "ES" | "IT" | "PT" | "BE", Era::Historic | Era::Interwar) => (dark_frame, true),
        _ => (pick(&[white, srgb(150, 152, 150), srgb(90, 92, 96), crate::paint::mix(wall_c, white, 0.5)], seed >> 9), false),
    });
    f.dormers = house && b.roof.rise_m >= 2.6 && matches!(c, "GB" | "IE" | "US" | "CA" | "FR" | "DE" | "NL" | "BE" | "CH" | "AT") && seed >> 11 & 3 != 0;
    if pitched_roof_less(b) && old && b.kind != BuildingKind::House && storeys >= 2 {
        f.cornice = f.cornice.or(Some(crate::paint::shade(wall_c, 0.8)));
    }
    let proportion = 0.92 + (seed % 5) as f32 * 0.04;
    f.bay_w *= proportion;
    f.win_w *= proportion;
    f.shutters |= c == "FR" && b.storey_count() < 4 && matches!(b.kind, BuildingKind::House | BuildingKind::Terrace) && matches!(e, Era::Historic | Era::Interwar);
    if f.shutters { f.win_w = f.win_w.min(1.25); }
    f.sill0 = (f.storey_h - f.win_h) * 0.55;
    f
}

/// A front's wall colour where the place has a well-known building material: London stock brick, Brooklyn
/// brownstone, Dutch brick, Berlin render. `None` keeps the colour the generic palette gives.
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
