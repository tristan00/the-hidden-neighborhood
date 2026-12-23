pub mod interiors;
pub mod lod;
pub mod pack;
pub mod stats;
pub(crate) mod vehicle;

use crate::assets::{ChunkBatcher, ModelLibrary};
use crate::camera::to_bevy;
use crate::defs::Defs;
use crate::light::{self, occlusion, Conditions};
use crate::material::{self, DrainWell, Table, World};
use crate::TheMap;
use anyhow::Result;
use bevy::camera::visibility::VisibilityRange;
use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use map::schema::{Map, Prop};
use render_kit::{Grid, Mesh as Tris, Piece};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet, HashMap};

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Tier {
    pub from: f64,
    pub cell: f64,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct StreamDef {
    pub chunk: f64,
    pub fade: f64,
    pub tiers: Vec<Tier>,
    pub draw_call_budget: usize,
    pub wet_only: Vec<String>,
    pub percentile: f64,
    pub clip_luma: f64,
    pub luma: [f64; 3],
}

#[derive(Resource, Clone, Copy)]
pub struct Detail {
    pub tiers: bool,
}

#[derive(Resource, Default, Clone)]
pub struct WorldGameProps {
    pub cars: Vec<map::game::Car>,
    pub dens: Vec<map::game::Den>,
    pub skip_props: BTreeSet<usize>,
    pub offline_interiors: Option<BTreeSet<usize>>,
    pub wet: bool,
    pub sheet: bool,
}

#[derive(Resource, Default)]
pub struct DrainWellIndex {
    pub wells: Vec<DrainWell>,
    last_cam: Option<Vec3>,
}

pub struct Draw {
    pub dry: bool,
    pub wet: bool,
    pub year: i64,
    pub live: bool,
    pub interior_filter: Option<BTreeSet<usize>>,
}

pub(crate) const CAR_PALETTE: [[u8; 3]; 10] = [
    [214, 214, 210],
    [146, 150, 154],
    [62, 66, 70],
    [24, 25, 28],
    [30, 44, 72],
    [92, 22, 24],
    [178, 180, 180],
    [84, 96, 104],
    [40, 58, 50],
    [120, 110, 94],
];

pub fn is_vehicle_prop(kind: &str) -> bool {
    matches!(kind, "car" | "saloon" | "sedan" | "hatchback" | "bus" | "tram" | "truck" | "lorry" | "van" | "pickup" | "suv" | "bicycle" | "bike" | "box")
}

pub fn vehicle_glb_key(kind: &str, length: f64, spot: &str) -> &'static str {
    let k = kind.to_ascii_lowercase();
    let s = spot.to_ascii_lowercase();
    match k.as_str() {
        "tram" => return "vehicles/tram",
        "bus" => return "vehicles/bus",
        "bicycle" | "bike" => return "vehicles/bicycle",
        "box" | "truck" | "lorry" => return "vehicles/box",
        "pickup" => return "vehicles/pickup",
        "van" => return "vehicles/van",
        "suv" => return "vehicles/suv",
        "hatchback" => return "vehicles/hatchback",
        "saloon" | "sedan" => return "vehicles/saloon",
        _ => {}
    }
    if s.contains("tram") {
        return "vehicles/tram";
    }
    if s.contains("bus") || length >= 8.5 {
        return "vehicles/bus";
    }
    if s.contains("bicycle") || s.contains("bike") || (length > 0.0 && length < 2.3) {
        return "vehicles/bicycle";
    }
    if length >= 6.0 {
        return "vehicles/box";
    }
    if length >= 5.15 {
        return "vehicles/van";
    }
    if length >= 4.95 {
        return "vehicles/pickup";
    }
    if length >= 4.60 {
        return "vehicles/suv";
    }
    if length > 0.0 && length < 4.25 {
        return "vehicles/hatchback";
    }
    "vehicles/saloon"
}

pub fn prop_glb_key(p: &Prop) -> Option<&'static str> {
    let form = p.attrs.get("form").map(String::as_str).unwrap_or("");
    let is_open = form == "open" || p.attrs.get("open").is_some_and(|v| v == "1" || v == "true");
    match p.kind.as_str() {
        "utility_pole" => {
            if form == "transformer" || p.attrs.contains_key("transformer") {
                Some("props/utility_pole_transformer")
            } else {
                Some("props/utility_pole")
            }
        }
        "utility_pole_transformer" => Some("props/utility_pole_transformer"),
        "power_tower" => Some("props/power_tower"),
        "telecom_mast" => Some("props/telecom_mast"),
        "cabinet" => Some("props/cabinet"),
        "transformer" => Some("props/transformer"),
        "ev_charger" => Some("props/ev_charger"),
        "charging_station" => Some("props/charging_station"),
        "meter_box" => Some("props/meter_box"),
        "street_lamp" => {
            if form == "gas" || p.attrs.get("lamp_type").is_some_and(|v| v == "gas") {
                Some("props/street_lamp_gas")
            } else if form == "post_top" || (p.height > 0.0 && p.height < 4.5) {
                Some("props/street_lamp_post_top")
            } else {
                Some("props/street_lamp")
            }
        }
        "street_lamp_post_top" => Some("props/street_lamp_post_top"),
        "street_lamp_gas" => Some("props/street_lamp_gas"),
        "traffic_signal" => {
            if form == "mast" || form == "mast_arm" || p.attrs.get("mount").is_some_and(|v| v == "mast_arm") {
                Some("props/traffic_signal_mast")
            } else {
                Some("props/traffic_signal")
            }
        }
        "traffic_signal_mast" => Some("props/traffic_signal_mast"),
        "manhole" => Some("props/manhole"),
        "storm_inlet" if matches!(form, "grate_inlet" | "grate") => Some("props/grate_inlet"),
        "storm_inlet" => Some("props/storm_inlet"),
        "culvert_end" => Some("props/culvert_end"),
        "fire_hydrant" => Some("props/fire_hydrant"),
        "bench" => Some("props/bench"),
        "picnic_table" => Some("props/picnic_table"),
        "cafe_table" => Some("props/cafe_table"),
        "bus_stop" | "bus_shelter" | "shelter" if p.bus_shelter() => Some("props/bus_stop"),
        "bus_stop" => Some("props/bus_stop_flag"),
        "shelter" => Some("props/shelter"),
        "bollard" => {
            if form == "refuge" {
                Some("props/refuge_bollard")
            } else {
                Some("props/bollard")
            }
        }
        "refuge_bollard" => Some("props/refuge_bollard"),
        "trash_can" | "waste_basket" => Some("props/trash_can"),
        "wheelie_bin" => Some(if is_open { "props/wheelie_bin_open" } else { "props/wheelie_bin" }),
        "wheelie_bin_open" => Some("props/wheelie_bin_open"),
        "dumpster" | "waste_disposal" => Some(if is_open { "props/dumpster_open" } else { "props/dumpster" }),
        "dumpster_open" => Some("props/dumpster_open"),
        "recycling" => Some("props/recycling"),
        "mailbox" => Some(if form == "rural" { "props/rural_mailbox" } else { "props/mailbox" }),
        "post_box" => Some("props/post_box"),
        "rural_mailbox" => Some("props/rural_mailbox"),
        "planter" => Some("props/planter"),
        "fountain" => Some("props/fountain"),
        "bicycle_parking" => Some("props/bicycle_parking"),
        "parking_meter" => Some("props/parking_meter"),
        "vending_machine" => Some("props/vending_machine"),
        "atm" => Some("props/atm"),
        "parcel_locker" => Some("props/parcel_locker"),
        "drinking_water" => Some("props/drinking_water"),
        "telephone" => Some("props/telephone"),
        "cctv" | "surveillance" | "camera" => Some("props/cctv"),
        "stop_sign" => Some("props/stop_sign"),
        "yield_sign" => Some("props/yield_sign"),
        "speed_limit_sign" => Some("props/speed_limit_sign"),
        "street_name_sign" => Some("props/street_name_sign"),
        "blade_sign" => Some("props/blade_sign"),
        "billboard" => Some("props/billboard"),
        "sign" | "road_sign" => match p.text.to_ascii_lowercase().as_str() {
            "stop" => Some("props/stop_sign"),
            "yield" | "give_way" => Some("props/yield_sign"),
            "speed_limit" | "maxspeed" => Some("props/speed_limit_sign"),
            _ => None,
        },
        "shed" => Some("props/shed"),
        "greenhouse" => Some("props/greenhouse"),
        "pergola" => Some("props/pergola"),
        "trellis" => Some("props/trellis"),
        "bbq" | "grill" | "barbecue" => Some("props/bbq"),
        "garden_chair" => Some("props/garden_chair"),
        "garden_table" => Some("props/garden_table"),
        "parasol" => Some("props/parasol"),
        "raised_bed" => Some("props/raised_bed"),
        "woodpile" => Some("props/woodpile"),
        "compost" => Some("props/compost"),
        "washing_line" => Some("props/washing_line"),
        "kennel" => Some("props/kennel"),
        "bird_bath" => Some("props/bird_bath"),
        "bird_feeder" => Some("props/bird_feeder"),
        "coop" | "chicken_coop" => Some("props/coop"),
        "pot" | "flower_pot" | "planter_pot" => Some("props/pot"),
        "pallet" => Some("props/pallet"),
        "crate" => Some("props/crate"),
        "hot_tub" => Some("props/hot_tub"),
        "pet_bowl" => Some("props/pet_bowl"),
        "grease_trap" => Some("props/grease_trap"),
        "loading_dock" => Some("props/loading_dock"),
        "swing" => Some("props/swing"),
        "slide" => Some("props/slide"),
        "seesaw" => Some("props/seesaw"),
        "springer" => Some("props/springer"),
        "sandpit" => Some("props/sandpit"),
        "climbing_frame" => Some("props/climbing_frame"),
        "goal" => Some("props/goal"),
        "basketball_hoop" => Some("props/basketball_hoop"),
        "table_tennis" => Some("props/table_tennis"),
        "fitness_station" => Some("props/fitness_station"),
        "trampoline" => Some("props/trampoline"),
        "play_set" | "play_structure" => Some("props/play_set"),
        "condenser" => Some("arch/condenser"),
        "flower_clump" | "flower" => Some("flora/flower_clump"),
        "fern" => Some("flora/fern"),
        "bramble" => Some("flora/bramble"),
        "log" | "fallen_log" => Some("flora/log"),
        "rock_pile" | "boulder" => Some("flora/rock_pile"),
        _ => None,
    }
}

pub fn den_glb_key(kind: &str) -> &'static str {
    match kind {
        "drey" => "props/den_drey",
        "hollow" => "props/den_hollow",
        "nest" | "roof" | "chimney" => "props/den_nest",
        "under" => "props/den_under",
        _ => "props/den_burrow",
    }
}

pub fn arch_glb_key(kind: &str) -> Option<&'static str> {
    let k = kind.strip_prefix("wall/").unwrap_or(kind);
    match k {
        "chimney" => Some("arch/chimney"),
        "condenser" => Some("arch/condenser"),
        "rooftop_unit" => Some("arch/rooftop_unit"),
        "hvac" => Some("arch/hvac"),
        "vent" => Some("arch/vent"),
        "skylight" => Some("arch/skylight"),
        "solar_panel" => Some("arch/solar_panel"),
        "awning" => Some("arch/awning"),
        "canopy" => Some("arch/canopy"),
        "balcony" => Some("arch/balcony"),
        "porch" => Some("arch/porch"),
        "stoop" => Some("arch/stoop"),
        "fire_escape" => Some("arch/fire_escape"),
        "lantern" => Some("arch/lantern"),
        "hose_reel" => Some("arch/hose_reel"),
        "doormat" => Some("arch/doormat"),
        "letterbox" => Some("arch/letterbox"),
        "bay_window" => Some("arch/bay_window"),
        "dormer" => Some("arch/dormer"),
        "cat_flap" => Some("arch/cat_flap"),
        "blade_sign" => Some("props/blade_sign"),
        "bollard" => Some("props/bollard"),
        "loading_dock" => Some("props/loading_dock"),
        "meter_box" => Some("props/meter_box"),
        _ => None,
    }
}

pub fn furniture_glb_key(kind: &str) -> Option<&'static str> {
    let k = kind.strip_prefix("furniture/").unwrap_or(kind);
    match k {
        "bed_double" | "bed" => Some("furniture/bed_double"),
        "bed_single" => Some("furniture/bed_single"),
        "nightstand" => Some("furniture/nightstand"),
        "wardrobe" | "dresser" | "closet" => Some("furniture/wardrobe"),
        "sofa" | "couch" => Some("furniture/sofa"),
        "armchair" => Some("furniture/armchair"),
        "bookshelf" | "bookcase" => Some("furniture/bookshelf"),
        "floor_lamp" | "lamp" => Some("furniture/floor_lamp"),
        "coffee_table" => Some("furniture/coffee_table"),
        "rug" | "carpet" => Some("furniture/rug"),
        "tv" => Some("furniture/tv"),
        "dining_table" => Some("furniture/dining_table"),
        "table" => Some("furniture/table"),
        "chair" => Some("furniture/chair"),
        "office_chair" => Some("furniture/office_chair"),
        "desk" => Some("furniture/desk"),
        "school_desk" => Some("furniture/school_desk"),
        "kitchen_counter" | "counter" => Some("furniture/kitchen_counter"),
        "kitchen_counter_short" => Some("furniture/kitchen_counter_short"),
        "kitchen_island" => Some("furniture/kitchen_island"),
        "cooker" | "stove" | "oven" => Some("furniture/cooker"),
        "fridge" | "refrigerator" => Some("furniture/fridge"),
        "kitchen_bin" | "bin" => Some("furniture/kitchen_bin"),
        "pantry" => Some("furniture/pantry"),
        "toilet" => Some("furniture/toilet"),
        "basin" | "sink" => Some("furniture/basin"),
        "bathtub" | "tub" => Some("furniture/bathtub"),
        "shower" => Some("furniture/shower"),
        "shop_shelf" => Some("furniture/shop_shelf"),
        "shelving" | "shelf" => Some("furniture/shelving"),
        "shop_counter" => Some("furniture/shop_counter"),
        "workbench" => Some("furniture/workbench"),
        "furnace" => Some("furniture/furnace"),
        "water_heater" => Some("furniture/water_heater"),
        "ceiling_light" | "light" => Some("furniture/ceiling_light"),
        "pet_bowl" => Some("props/pet_bowl"),
        _ => None,
    }
}

fn is_large_prop(key: &str) -> bool {
    matches!(
        key,
        "props/street_lamp"
            | "props/street_lamp_post_top"
            | "props/street_lamp_gas"
            | "props/bus_stop"
            | "props/shelter"
            | "props/billboard"
            | "props/shed"
            | "props/greenhouse"
            | "props/pergola"
            | "props/fountain"
            | "props/loading_dock"
            | "props/play_set"
    )
}

const GRATE_RECESS: f64 = 0.034;
const GRATE_BAR_TOP: f64 = 0.037;

fn grate_ring(p: &Prop) -> Vec<[f64; 2]> {
    let (s, c) = p.yaw.sin_cos();
    let half = |key, base: f64| {
        let size = p.attrs.get(key).and_then(|v| v.trim().parse::<f64>().ok()).filter(|&v| v > 0.1);
        0.5 * base * size.map_or(1.0, |x| (x / base).clamp(0.6, 2.0))
    };
    let x = half("w", 0.84);
    let y = half("d", 0.32);
    [[-x, -y], [x, -y], [x, y], [-x, y], [-x, -y]].map(|[a, b]| {
        [p.p[0] + c * a + s * b, p.p[1] - s * a + c * b]
    }).to_vec()
}

enum SurfaceHeight {
    Fixed(f64),
    Bridge(map::schema::Bridge),
}

struct SurfaceEntry {
    rings: Vec<Vec<[f64; 2]>>,
    ring_bb: Vec<[f64; 4]>,
    height: SurfaceHeight,
}

pub struct SurfaceIndex {
    entries: Vec<SurfaceEntry>,
    grid: HashMap<(i64, i64), Vec<(u32, u32)>>,
    inv_cell: f64,
    ground: Option<render_kit::Grid>,
}

impl SurfaceIndex {
    pub fn build(map: &Map) -> SurfaceIndex {
        const CELL: f64 = 32.0;
        let inv_cell = 1.0 / CELL;
        let mut entries = Vec::new();
        let mut grid: HashMap<(i64, i64), Vec<(u32, u32)>> = HashMap::new();
        let has_raised_bridge = map.bridges.iter().any(|br| !br.rings.is_empty() && br.line.len() >= 2 && br.deck.len() == br.line.len());
        let ground = if has_raised_bridge {
            let banks = map.barriers.iter().any(|b| b.kind == map::ground::RETAINING).then(|| map::ground::Ground::new(map)).flatten();
            banks.map(|g| g.terrain).as_ref().or(map.terrain.as_ref()).map(|t| render_kit::Grid {
                cell: t.cell,
                x0: t.x0,
                y0: t.y0,
                nx: t.nx,
                ny: t.ny,
                z: std::sync::Arc::from(t.z.as_slice()),
            })
        } else {
            None
        };
        let mut insert = |rings: Vec<Vec<[f64; 2]>>, height: SurfaceHeight| {
            let idx = entries.len() as u32;
            let mut ring_bb = Vec::with_capacity(rings.len());
            for (ri, ring) in rings.iter().enumerate() {
                let bb = render_kit::plane::bbox(std::slice::from_ref(ring));
                let gx0 = (bb[0] * inv_cell).floor() as i64;
                let gx1 = (bb[2] * inv_cell).floor() as i64;
                let gy0 = (bb[1] * inv_cell).floor() as i64;
                let gy1 = (bb[3] * inv_cell).floor() as i64;
                for gy in gy0..=gy1 {
                    for gx in gx0..=gx1 {
                        grid.entry((gx, gy)).or_default().push((idx, ri as u32));
                    }
                }
                ring_bb.push(bb);
            }
            entries.push(SurfaceEntry { rings, ring_bb, height });
        };
        for s in &map.surfaces {
            if !s.rings.is_empty() {
                let z = render_ground::surface_cap_z(&s.kind, s.lift);
                if z > 0.0 {
                    insert(s.rings.clone(), SurfaceHeight::Fixed(z));
                }
            }
        }
        for p in map.props.iter().filter(|p| p.kind == "storm_inlet") {
            let z = render_ground::surface_cap_z("asphalt", 0.0) + GRATE_BAR_TOP - GRATE_RECESS;
            insert(vec![grate_ring(p)], SurfaceHeight::Fixed(z));
        }
        for br in &map.bridges {
            if br.rings.is_empty() {
                continue;
            }
            if br.line.len() >= 2 && br.deck.len() == br.line.len() {
                insert(br.rings.clone(), SurfaceHeight::Bridge(br.clone()));
            } else {
                let z = render_ground::surface_cap_z("bridge", 0.0);
                if z > 0.0 {
                    insert(br.rings.clone(), SurfaceHeight::Fixed(z));
                }
            }
        }
        SurfaceIndex { entries, grid, inv_cell, ground }
    }

    pub fn at(&self, p: [f64; 2]) -> f64 {
        let key = ((p[0] * self.inv_cell).floor() as i64, (p[1] * self.inv_cell).floor() as i64);
        let Some(bucket) = self.grid.get(&key) else {
            return 0.0;
        };
        let mut best = 0.0f64;
        for run in bucket.chunk_by(|a, b| a.0 == b.0) {
            let e = &self.entries[run[0].0 as usize];
            if matches!(e.height, SurfaceHeight::Fixed(z) if z <= best) {
                continue;
            }
            let mut hit = false;
            for &(_, ri) in run {
                let bb = e.ring_bb[ri as usize];
                if p[0] >= bb[0] && p[0] <= bb[2] && p[1] >= bb[1] && p[1] <= bb[3] && render_kit::plane::inside(std::slice::from_ref(&e.rings[ri as usize]), p) {
                    hit = !hit;
                }
            }
            if !hit {
                continue;
            }
            match &e.height {
                SurfaceHeight::Fixed(z) => best = *z,
                SurfaceHeight::Bridge(br) => {
                    let base = self.ground.as_ref().map_or(0.0, |g| g.at(p));
                    let z = render_ground::bridge_deck_z(br, self.ground.as_ref(), p) - base;
                    if z > best {
                        best = z;
                    }
                }
            }
        }
        best
    }
}

fn pick_car_colour(p: [f64; 2], heading: f64) -> [u8; 3] {
    let h = ((p[0] * 12.9898 + p[1] * 78.233 + heading * 37.719).sin() * 43758.5453).fract().abs();
    CAR_PALETTE[(h * CAR_PALETTE.len() as f64) as usize % CAR_PALETTE.len()]
}

fn parked_model(car: &map::game::Car) -> &'static str {
    if matches!(car.spot.as_str(), "drive" | "bay" | "kerb" | "garage") && (4.3..=4.7).contains(&car.length) {
        let x = (car.p[0] * 100.0).round() as i64;
        let y = (car.p[1] * 100.0).round() as i64;
        let hash = x.wrapping_mul(73856093) ^ y.wrapping_mul(19349663);
        return match hash.rem_euclid(8) {
            0..=2 => "vehicles/hatchback",
            3..=4 => "vehicles/suv",
            _ => "vehicles/saloon",
        };
    }
    vehicle_glb_key("", car.length, &car.spot)
}

pub fn pieces(map: &Map, game: Option<&map::game::GameLayer>, defs: &Defs, w: &Draw) -> Result<Vec<Piece>> {
    let Draw { dry, wet, year, live, ref interior_filter } = *w;
    let ground = map.terrain.as_ref().map(|t| Grid {
        cell: t.cell,
        x0: t.x0,
        y0: t.y0,
        nx: t.nx,
        ny: t.ny,
        z: std::sync::Arc::from(t.z.as_slice()),
    });
    let g = ground.as_ref();

    let mut skip: BTreeSet<usize> = game.filter(|_| live).map(|l| l.things.iter().filter_map(|t| render_things::prop_of(&t.from)).collect()).unwrap_or_default();
    if !wet {
        skip.extend(map.props.iter().enumerate().filter(|(_, p)| defs.stream.wet_only.contains(&p.kind)).map(|(i, _)| i));
    }

    let things_map = Map {
        meta: map.meta.clone(),
        barriers: map.barriers.clone(),
        wires: map.wires.clone(),
        bridges: map.bridges.clone(),
        props: map
            .props
            .iter()
            .enumerate()
            .filter(|(i, p)| !skip.contains(i) && !is_vehicle_prop(&p.kind) && prop_glb_key(p).is_none())
            .map(|(_, p)| p.clone())
            .collect(),
        terrain: map.terrain.clone(),
        ..Default::default()
    };

    let buildings_map = Map {
        meta: map.meta.clone(),
        season: map.season.clone(),
        buildings: map
            .buildings
            .iter()
            .map(|b| {
                let mut bc = b.clone();
                bc.elements.retain(|e| arch_glb_key(&e.kind).is_none());
                bc
            })
            .collect(),
        interiors: if live {
            Vec::new()
        } else if let Some(filter) = interior_filter {
            map.interiors.iter().filter(|it| filter.contains(&it.building)).cloned().collect()
        } else {
            map.interiors.clone()
        },
        ..Default::default()
    };

    let interior_buildings: std::collections::BTreeSet<usize> = map.interiors.iter().map(|it| it.building).collect();
    let (ground_res, buildings_res, things_res) = std::thread::scope(|s| {
        let tg = s.spawn(move || render_ground::pieces_in(map, g, dry));
        let tb = s.spawn(|| {
            if live {
                render_buildings::exterior_pieces_with_interiors(&buildings_map, g, Some(year), &interior_buildings)
            } else {
                render_buildings::pieces_in(&buildings_map, g, Some(year))
            }
        });
        let tt = s.spawn(|| render_things::pieces(&things_map, g));
        (
            tg.join().expect("render_ground thread panicked"),
            tb.join().expect("render_buildings thread panicked"),
            tt.join().expect("render_things thread panicked"),
        )
    });
    let mut all = ground_res?;
    all.extend(buildings_res?);
    all.extend(things_res?);
    for p in &all {
        defs.materials.row(&p.material)?;
    }
    Ok(all)
}

pub fn collect_drain_wells(map: &Map) -> Vec<DrainWell> {
    let ground = |p: [f64; 2]| map.terrain.as_ref().map_or(0.0, |t| t.at(p));
    let mut wells = Vec::new();
    for net in &map.networks {
        if net.kind != "storm_drain" && net.kind != "sewer" {
            continue;
        }
        for node in &net.nodes {
            let is_open = matches!(
                node.kind.as_str(),
                "curb_inlet" | "grate_inlet" | "storm_inlet" | "curb" | "grate" | "outfall" | "culvert_portal"
            );
            if !is_open {
                continue;
            }
            let gz = ground(node.p);
            let fl = node.facing[0].hypot(node.facing[1]);
            let f = if fl > 1e-4 { [node.facing[0] / fl, node.facing[1] / fl] } else { [0.0, 1.0] };
            let axis = Vec2::new(f[0] as f32, -f[1] as f32).normalize_or(Vec2::NEG_Y);
            let (hw, hd, hh, cy) = match node.kind.as_str() {
                "outfall" | "culvert_portal" => {
                    let r = node.radius.max(0.45);
                    let z_mid = gz + node.z + r;
                    ((r * 1.05) as f32, (r * 1.15) as f32, (r * 1.1) as f32, z_mid as f32)
                }
                _ => {
                    let w = if node.aperture_w > 0.1 { node.aperture_w } else { node.radius.max(0.32) * 2.0 };
                    let d = if node.aperture_h > 0.1 { node.aperture_h } else { 0.42 };
                    ((w * 0.34).clamp(0.12, 0.32) as f32, (d * 0.34).clamp(0.12, 0.26) as f32, 0.38f32, gz as f32)
                }
            };
            wells.push(DrainWell {
                center: Vec3::new(node.p[0] as f32, cy, -node.p[1] as f32),
                axis,
                half_w: hw,
                half_d: hd,
                half_h: hh,
            });
        }
    }
    for t in &map.tunnels {
        let ends = [(t.portal[0], t.line.first(), t.line.get(1)), (t.portal[1], t.line.last(), t.line.len().checked_sub(2).and_then(|i| t.line.get(i)))];
        for (open, p_opt, n_opt) in ends {
            if !open {
                continue;
            }
            let (Some(&p), Some(&next)) = (p_opt, n_opt) else { continue };
            let gz = ground(p);
            let dx = next[0] - p[0];
            let dy = next[1] - p[1];
            let l = dx.hypot(dy).max(1e-4);
            let axis = Vec2::new((dx / l) as f32, -(dy / l) as f32).normalize_or(Vec2::NEG_Y);
            wells.push(DrainWell {
                center: Vec3::new(p[0] as f32, (gz + t.height * 0.45) as f32, -p[1] as f32),
                axis,
                half_w: (t.width * 0.5).max(0.5) as f32,
                half_d: 1.2,
                half_h: (t.height * 0.55).max(0.5) as f32,
            });
        }
    }
    wells
}

pub fn update_drain_wells(
    cams: Query<&Transform, (With<Camera3d>, Without<crate::ui::minimap::PlanCamera>)>,
    index: Option<ResMut<DrainWellIndex>>,
    mut table: ResMut<Table>,
    mut materials: ResMut<Assets<World>>,
) {
    let Some(mut idx) = index else { return };
    if idx.wells.is_empty() {
        return;
    }
    let Some(cam) = cams.iter().next().map(|t| t.translation) else { return };
    if idx.last_cam.is_some_and(|p| p.distance_squared(cam) < 9.0) {
        return;
    }
    idx.last_cam = Some(cam);
    const MAX_DIST2: f32 = 85.0 * 85.0;
    let mut near: Vec<(f32, DrainWell)> = idx
        .wells
        .iter()
        .filter_map(|&w| {
            let d2 = w.center.distance_squared(cam);
            (d2 <= MAX_DIST2).then_some((d2, w))
        })
        .collect();
    near.sort_by(|a, b| a.0.total_cmp(&b.0));
    near.truncate(16);
    let list: Vec<DrainWell> = near.into_iter().map(|(_, w)| w).collect();
    material::set_drain_wells(&mut table, &mut materials, &list);
}

const BUCKET_VEHICLE: u8 = 0;
const BUCKET_LARGE: u8 = 1;
const BUCKET_SMALL: u8 = 2;

#[allow(clippy::too_many_arguments)]
fn batch_vehicle_instance(
    batcher: &mut ChunkBatcher,
    lib: &mut ModelLibrary,
    table: &Table,
    defs: &Defs,
    weather: &crate::light::weather::Weather,
    place: material::look::Place,
    map: &Map,
    surfaces: &SurfaceIndex,
    key: &str,
    p: [f64; 2],
    heading: f64,
    length: f64,
    width: f64,
    height: f64,
    colour: [u8; 3],
    images: &mut Assets<Image>,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<World>,
) {
    let Some(model) = lib.get_or_load(key, table, defs, weather, place, images, meshes, materials) else { return };
    let chassis = vehicle::Chassis::fit(&model, length, width, height);
    let xform = chassis.place(p, heading, |q| {
        let lift = surfaces.at(q);
        let road = if lift > 0.0 { lift } else { render_ground::surface_cap_z("asphalt", 0.0) };
        map.terrain.as_ref().map_or(0.0, |t| t.at(q)) + road
    });
    if length >= 2.3 && width >= 1.0 {
        table.parked_shade(images, p, heading, length, width);
    }
    let bucket = if key == "vehicles/bicycle" { BUCKET_SMALL } else { BUCKET_VEHICLE };
    for mut part in model.parts {
        if part.is_emissive_lamp {
            part.mat = lib.parked_lens(&part, materials);
        }
        let part_tint = if part.is_paint { Some(colour) } else { None };
        batcher.push_part(&part, xform, part_tint, bucket);
    }
}

#[allow(clippy::too_many_arguments)]
pub fn spawn_furniture_for(
    commands: &mut Commands,
    lib: &mut ModelLibrary,
    table: &Table,
    defs: &Defs,
    weather: &crate::light::weather::Weather,
    place: material::look::Place,
    bl: &map::schema::Building,
    it: &map::layers::Interior,
    images: &mut Assets<Image>,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<World>,
    out_ents: &mut Vec<Entity>,
) {
    let ground = bl.ground.unwrap_or(0.0);
    let range = VisibilityRange { start_margin: 0.0..0.0, end_margin: 48.0..55.0, use_aabb: true };
    let bb = render_kit::plane::bbox(&bl.rings);
    let center = if bb[0].is_finite() {
        to_bevy([(bb[0] + bb[2]) * 0.5, (bb[1] + bb[3]) * 0.5, ground + bl.base])
    } else {
        Vec3::ZERO
    };
    let mut batcher = ChunkBatcher::local(center);
    for lvl in &it.levels {
        let floor_z = ground + bl.base + lvl.z;
        for p in &lvl.furniture {
            let Some(key) = furniture_glb_key(&p.kind) else { continue };
            let Some(model) = lib.get_or_load(key, table, defs, weather, place, images, meshes, materials) else { continue };
            let size = model.bounds_max - model.bounds_min;
            let req_w = p.attrs.get("width").or_else(|| p.attrs.get("w")).and_then(|v| v.trim().parse::<f64>().ok()).unwrap_or(0.0);
            let req_d = p.attrs.get("depth").or_else(|| p.attrs.get("d")).and_then(|v| v.trim().parse::<f64>().ok()).unwrap_or(0.0);
            let sx = if req_w > 0.1 && size.x > 0.05 { ((req_w as f32) / size.x).clamp(0.65, 1.75) } else { 1.0 };
            let sz = if req_d > 0.1 && size.z > 0.05 { ((req_d as f32) / size.z).clamp(0.65, 1.75) } else { 1.0 };
            let sy = if p.height > 0.1 && size.y > 0.05 { ((p.height as f32) / size.y).clamp(0.65, 1.75) } else { 1.0 };
            let ceiling_mount = p.attrs.get("mount").is_some_and(|m| m == "ceiling") || key == "furniture/ceiling_light";
            let z = if ceiling_mount {
                (floor_z + lvl.height - (size.y * sy) as f64).max(floor_z + 1.5)
            } else {
                floor_z
            };
            let xform = Transform::from_translation(to_bevy([p.p[0], p.p[1], z]))
                .with_rotation(Quat::from_rotation_y(-p.yaw as f32))
                .with_scale(Vec3::new(sx, sy, sz));
            let tint = p.attrs.get("colour").and_then(|c| map::colour::parse(c));
            for (pi, part) in model.parts.iter().enumerate() {
                let part_tint = tint.filter(|_| pi == 0);
                batcher.push_part(part, xform, part_tint, 0);
            }
        }
    }
    let built = batcher.build();
    for chunk in built {
        out_ents.push(
            commands
                .spawn((
                    Mesh3d(meshes.add(chunk.mesh)),
                    MeshMaterial3d(chunk.mat),
                    Transform::from_translation(chunk.center),
                    range.clone(),
                    NotShadowCaster,
                    DespawnOnExit(crate::AppState::Playing),
                ))
                .id(),
        );
    }
}

pub fn release_static_geom(mut lib: ResMut<ModelLibrary>) {
    lib.release_static_geom();
}

fn ground_footprint(m: &Map, surfaces: Option<&SurfaceIndex>, p: [f64; 2], yaw: f64, half_x: f64, half_z: f64) -> (f64, f64, f32, f32) {
    let at = |q: [f64; 2]| m.terrain.as_ref().map_or(0.0, |t| t.at(q)) + surfaces.map_or(0.0, |index| index.at(q));
    let fwd = [yaw.sin(), yaw.cos()];
    let side = [fwd[1], -fwd[0]];
    let hx = half_x.max(0.12);
    let hz = half_z.max(0.12);
    let z_c = at(p);
    let z_fl = at([p[0] + fwd[0] * hz - side[0] * hx, p[1] + fwd[1] * hz - side[1] * hx]);
    let z_fr = at([p[0] + fwd[0] * hz + side[0] * hx, p[1] + fwd[1] * hz + side[1] * hx]);
    let z_bl = at([p[0] - fwd[0] * hz - side[0] * hx, p[1] - fwd[1] * hz - side[1] * hx]);
    let z_br = at([p[0] - fwd[0] * hz + side[0] * hx, p[1] - fwd[1] * hz + side[1] * hx]);
    let mut z_min = z_c.min(z_fl).min(z_fr).min(z_bl).min(z_br);
    if let Some(t) = m.terrain.as_ref().filter(|t| t.nx > 0 && t.ny > 0 && t.cell > 0.0) {
        let r = hx.max(hz);
        let i0 = ((p[0] - r - t.x0) / t.cell).floor().max(0.0) as usize;
        let j0 = ((p[1] - r - t.y0) / t.cell).floor().max(0.0) as usize;
        let i1 = (((p[0] + r - t.x0) / t.cell).ceil().max(0.0) as usize).min(t.nx - 1);
        let j1 = (((p[1] + r - t.y0) / t.cell).ceil().max(0.0) as usize).min(t.ny - 1);
        for j in j0..=j1 {
            for i in i0..=i1 {
                let vx = t.x0 + i as f64 * t.cell;
                let vy = t.y0 + j as f64 * t.cell;
                if (vx - p[0]).hypot(vy - p[1]) <= r + t.cell * 0.75 {
                    z_min = z_min.min(t.z[j * t.nx + i] as f64);
                }
            }
        }
    }
    let pitch = (((z_fl + z_fr) - (z_bl + z_br)) / (4.0 * hz)).atan().clamp(-0.35, 0.35) as f32;
    let roll = (((z_fr + z_br) - (z_fl + z_bl)) / (4.0 * hx)).atan().clamp(-0.35, 0.35) as f32;
    (z_c, z_min, pitch, roll)
}

#[allow(clippy::too_many_arguments)]
pub fn spawn_world_glbs(
    mut commands: Commands,
    map: Res<TheMap>,
    defs: Res<Defs>,
    conditions: Res<Conditions>,
    quality: Option<Res<crate::quality::Graphics>>,
    detail: Res<Detail>,
    game_props: Res<WorldGameProps>,
    table: Res<Table>,
    mut lib: ResMut<ModelLibrary>,
    mut images: ResMut<Assets<Image>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<World>>,
) {
    if game_props.sheet {
        return;
    }
    let m: &Map = &map.0;
    let lighting = light::lighting(&conditions, &m.meta, &defs.light);
    let place = light::place(m, &lighting, &defs.light);
    let ground = |p: [f64; 2]| m.terrain.as_ref().map_or(0.0, |t| t.at(p));

    let surfaces = SurfaceIndex::build(m);

    let far_scale = quality.as_deref().copied().unwrap_or_default().spec().prop_far_scale;
    let large_scale = far_scale.max(0.58);
    let small_scale = far_scale.max(0.62);
    let veh_range = VisibilityRange { start_margin: 0.0..0.0, end_margin: (190.0 * large_scale + 32.0)..(215.0 * large_scale + 32.0), use_aabb: true };
    let large_range = VisibilityRange { start_margin: 0.0..0.0, end_margin: (170.0 * large_scale + 32.0)..(195.0 * large_scale + 32.0), use_aabb: true };
    let small_range = VisibilityRange { start_margin: 0.0..0.0, end_margin: (136.0 * small_scale + 32.0)..(156.0 * small_scale + 32.0), use_aabb: true };

    let num = |p: &Prop, k: &str| p.attrs.get(k).and_then(|v| v.trim().parse::<f64>().ok());
    let mut batcher = ChunkBatcher::new(64.0);
    let mut parked = Vec::<map::gx::Footprint>::new();
    let mut fixtures = Vec::new();

    for (i, p) in m.props.iter().enumerate() {
        if game_props.skip_props.contains(&i) {
            continue;
        }
        if !game_props.wet && defs.stream.wet_only.contains(&p.kind) {
            continue;
        }
        if is_vehicle_prop(&p.kind) {
            if p.kind == "car" {
                let footprint = p.car_footprint();
                if !p.filled_by.is_empty() && parked.iter().any(|old| old.overlaps(footprint, 0.0)) {
                    continue;
                }
                parked.push(footprint);
            }
            let length = num(p, "length").unwrap_or(if p.kind == "bicycle" || p.kind == "bike" { 1.75 } else { 4.45 });
            let width = num(p, "width").unwrap_or(if p.kind == "bicycle" || p.kind == "bike" { 0.65 } else { 1.82 });
            let key = if p.kind == "car" && (4.25..4.95).contains(&length) && (1.0..1.56).contains(&p.height) {
                "vehicles/saloon"
            } else {
                vehicle_glb_key(&p.kind, length, "")
            };
            let colour = p.attrs.get("colour").and_then(|c| map::colour::parse(c)).unwrap_or_else(|| pick_car_colour(p.p, p.yaw));
            batch_vehicle_instance(
                &mut batcher,
                &mut lib,
                &table,
                &defs,
                &conditions.weather,
                place,
                m,
                &surfaces,
                key,
                p.p,
                p.yaw,
                length,
                width,
                p.height,
                colour,
                &mut images,
                &mut meshes,
                &mut materials,
            );
            continue;
        }
        let Some(key) = prop_glb_key(p) else { continue };
        let Some(model) = lib.get_or_load(key, &table, &defs, &conditions.weather, place, &mut images, &mut meshes, &mut materials) else {
            continue;
        };
        let size = model.bounds_max - model.bounds_min;
        let large = is_large_prop(key);
        let lamp = defs.light.lamps.kinds.contains(&p.kind);
        let height = if lamp && p.height <= 0.15 {
            defs.light.lamps.height
        } else if p.bus_shelter() && p.height <= 1.0 {
            size.y as f64
        } else {
            p.height
        };
        let sy = if height > 0.15 && size.y > 0.15 && large {
            ((height as f32) / size.y).clamp(0.55, 2.2)
        } else {
            1.0
        };
        let (sx, sz) = if lamp {
            let body = sy.sqrt().clamp(0.80, 1.25);
            (body, body)
        } else {
            let sx = num(p, "w").filter(|&v| v > 0.1).map_or(1.0, |v| ((v as f32) / size.x.max(0.1)).clamp(0.6, 2.0));
            let sz = num(p, "d").filter(|&v| v > 0.1).map_or(1.0, |v| ((v as f32) / size.z.max(0.1)).clamp(0.6, 2.0));
            (sx, sz)
        };
        let min_y_shift = (model.bounds_min.y * sy) as f64;
        let lift = surfaces.at(p.p);
        let road_z = render_ground::surface_cap_z("asphalt", 0.0);
        let half_x = (size.x * sx * 0.45) as f64;
        let half_z = if lamp { half_x } else { (size.z * sz * 0.45) as f64 };
        let (z_c, z_min, pitch, roll) = ground_footprint(m, (p.kind != "storm_inlet").then_some(&surfaces), p.p, p.yaw, half_x, half_z);
        let (z_base, tilt_pitch, tilt_roll) = if p.kind == "storm_inlet" {
            (z_c + road_z - GRATE_RECESS, pitch, roll)
        } else if key == "props/bus_stop_flag" {
            (z_c - 0.02, 0.0, 0.0)
        } else if p.kind == "manhole" {
            (ground(p.p) + lift.max(road_z) - 0.005, pitch, roll)
        } else if key.starts_with("flora/") {
            let drop = (z_c - z_min).min(2.0);
            (z_c - drop - 0.04, pitch, roll)
        } else {
            let drop = (z_c - z_min).min(2.0);
            (z_c - drop, 0.0, 0.0)
        };
        let rot = Quat::from_rotation_y(-p.yaw as f32) * Quat::from_rotation_x(tilt_pitch) * Quat::from_rotation_z(tilt_roll);
        let xform = Transform::from_translation(to_bevy([p.p[0], p.p[1], z_base - min_y_shift]))
            .with_rotation(rot)
            .with_scale(Vec3::new(sx, sy, sz));
        if lamp {
            fixtures.extend(light::lamps::fixture(p, &model, xform, &defs.light.lamps));
        }
        let bucket = if large { BUCKET_LARGE } else { BUCKET_SMALL };
        for part in &model.parts {
            batcher.push_part(part, xform, None, bucket);
        }
    }

    light::lamps::spawn(&mut commands, fixtures, &defs.light.lamps, &defs.light.planck);

    for car in &game_props.cars {
        if car.spot == "garage" {
            continue;
        }
        if car.length >= 2.3 {
            let footprint = map::gx::Footprint::new(car.p, car.dir, car.length, car.width);
            if parked.iter().any(|old| old.overlaps(footprint, 0.0)) {
                continue;
            }
            parked.push(footprint);
        }
        let heading = car.dir[0].atan2(car.dir[1]);
        let key = parked_model(car);
        let colour = pick_car_colour(car.p, heading);
        batch_vehicle_instance(
            &mut batcher,
            &mut lib,
            &table,
            &defs,
            &conditions.weather,
            place,
            m,
            &surfaces,
            key,
            car.p,
            heading,
            car.length,
            car.width,
            0.0,
            colour,
            &mut images,
            &mut meshes,
            &mut materials,
        );
    }

    let in_water_surface = |p: [f64; 2]| -> bool {
        m.water.iter().any(|wt| render_kit::plane::inside(&wt.rings, p))
            || m.surfaces.iter().any(|s| matches!(s.kind.as_str(), "water" | "pool" | "hot_tub") && render_kit::plane::inside(&s.rings, p))
    };
    for den in &game_props.dens {
        let key = den_glb_key(&den.kind);
        let Some(model) = lib.get_or_load(key, &table, &defs, &conditions.weather, place, &mut images, &mut meshes, &mut materials) else {
            continue;
        };
        let fl = den.facing[0].hypot(den.facing[1]);
        let yaw = if fl > 1e-4 { (den.facing[0] / fl).atan2(den.facing[1] / fl) } else { 0.0 };
        let g_surf = ground(den.p) + surfaces.at(den.p);
        let size = model.bounds_max - model.bounds_min;
        let ground_hosted = !den.z.is_finite() || den.z <= g_surf + 0.35;
        if ground_hosted && in_water_surface(den.p) {
            continue;
        }
        let scale = if ground_hosted { Vec3::splat(1.22) } else { Vec3::ONE };
        let (z, rot) = if ground_hosted {
            let half_x = (size.x * 0.42).max(0.25) as f64;
            let half_z = (size.z * 0.42).max(0.25) as f64;
            let (z_c, z_min, pitch, roll) = ground_footprint(m, Some(&surfaces), den.p, yaw, half_x, half_z);
            let drop = (z_c - z_min).min(0.10);
            let z_g = (z_c - drop) - (model.bounds_min.y as f64) * (scale.y as f64) - 0.02;
            (z_g, Quat::from_rotation_y(-yaw as f32) * Quat::from_rotation_x(pitch) * Quat::from_rotation_z(-roll))
        } else {
            (den.z, Quat::from_rotation_y(-yaw as f32))
        };
        let xform = Transform::from_translation(to_bevy([den.p[0], den.p[1], z])).with_rotation(rot).with_scale(scale);
        for part in &model.parts {
            batcher.push_part(part, xform, None, BUCKET_SMALL);
        }
    }

    for yo in &m.yard_objects {
        if yo.rings.is_empty() || yo.kind == "pool" {
            continue;
        }
        let dummy = Prop {
            kind: yo.kind.clone(),
            p: [0.0, 0.0],
            yaw: 0.0,
            height: yo.height,
            text: String::new(),
            source: String::new(),
            inferred: false,
            attrs: BTreeMap::new(),
            filled_by: String::new(),
        };
        let Some(key) = prop_glb_key(&dummy) else { continue };
        let Some(model) = lib.get_or_load(key, &table, &defs, &conditions.weather, place, &mut images, &mut meshes, &mut materials) else {
            continue;
        };
        let bb = render_kit::plane::bbox(&yo.rings);
        let cx = (bb[0] + bb[2]) * 0.5;
        let cy = (bb[1] + bb[3]) * 0.5;
        let long = yo
            .rings
            .first()
            .and_then(|r| r.windows(2).filter_map(|w| render_kit::plane::dir(w[0], w[1])).max_by(|a, b| a.1.total_cmp(&b.1)))
            .map_or([1.0, 0.0], |x| x.0);
        let yaw = long[0].atan2(long[1]);
        let size = model.bounds_max - model.bounds_min;
        let bw = (bb[2] - bb[0]).max(0.4) as f32;
        let bd = (bb[3] - bb[1]).max(0.4) as f32;
        let sx = (bw / size.x.max(0.2)).clamp(0.6, 2.2);
        let sz = (bd / size.z.max(0.2)).clamp(0.6, 2.2);
        let sy = if yo.height > 0.2 { ((yo.height as f32) / size.y.max(0.2)).clamp(0.6, 2.2) } else { 1.0 };
        let min_y_shift = (model.bounds_min.y * sy) as f64;
        let (z_c, z_min, _, _) = ground_footprint(m, Some(&surfaces), [cx, cy], yaw, (bw * 0.45) as f64, (bd * 0.45) as f64);
        let drop = (z_c - z_min).min(0.85);
        let xform = Transform::from_translation(to_bevy([cx, cy, (z_c - drop) - min_y_shift]))
            .with_rotation(Quat::from_rotation_y(-yaw as f32))
            .with_scale(Vec3::new(sx, sy, sz));
        let bucket = if is_large_prop(key) { BUCKET_LARGE } else { BUCKET_SMALL };
        for part in &model.parts {
            batcher.push_part(part, xform, None, bucket);
        }
    }

    let bld_defs = render_buildings::Defs::load().ok();
    for bl in &m.buildings {
        let bg = bl.ground.unwrap_or(0.0);
        let has_roof_el = bl.elements.iter().any(|e| matches!(e.kind.as_str(), "solar_panel" | "skylight" | "dormer" | "chimney" | "rooftop_unit" | "hvac" | "vent"));
        let under = has_roof_el.then(|| bld_defs.as_ref().and_then(|d| render_buildings::roof_under(bl, d))).flatten();
        for e in &bl.elements {
            let Some(key) = arch_glb_key(&e.kind) else { continue };
            let Some(model) = lib.get_or_load(key, &table, &defs, &conditions.weather, place, &mut images, &mut meshes, &mut materials) else {
                continue;
            };
            let dl = e.dir[0].hypot(e.dir[1]);
            let fx = if dl > 1e-5 { e.dir[0] / dl } else { 0.0 };
            let fy = if dl > 1e-5 { e.dir[1] / dl } else { 1.0 };
            let yaw = fx.atan2(fy);
            let size = model.bounds_max - model.bounds_min;
            let mut sx = if e.size[0] > 0.08 && size.x > 0.05 { ((e.size[0] as f32) / size.x).clamp(0.45, 2.5) } else { 1.0 };
            let mut sz = if e.size[1] > 0.08 && size.z > 0.05 { ((e.size[1] as f32) / size.z).clamp(0.45, 2.5) } else { 1.0 };
            let mut sy = if e.size[2] > 0.08 && size.y > 0.05 { ((e.size[2] as f32) / size.y).clamp(0.45, 2.5) } else { 1.0 };
            if e.kind == "solar_panel" {
                sx = sx.clamp(0.45, 1.8);
                sz = sz.clamp(0.45, 1.6);
                sy = 1.0;
            }
            let mut anchor = e.p;
            if e.kind == "loading_dock" {
                sy = (e.size[2] as f32 / 1.20).clamp(0.75, 1.3);
                let reach = (model.bounds_max.z * sz) as f64 - 0.035;
                anchor = [e.p[0] + fx * reach, e.p[1] + fy * reach];
            }
            let min_y_shift = (model.bounds_min.y * sy) as f64;
            let mut z = bg + e.z - min_y_shift;
            if e.kind == "doormat" {
                let landing = bl.elements.iter().find_map(|o| {
                    let d2 = (o.p[0] - e.p[0]).powi(2) + (o.p[1] - e.p[1]).powi(2);
                    if d2 > 0.95 * 0.95 {
                        return None;
                    }
                    match o.kind.as_str() {
                        "steps" | "stoop" => Some(bg + o.z + o.size[2]),
                        "porch" => Some(bg + bl.floor.unwrap_or(0.6)),
                        _ => None,
                    }
                });
                z = landing.map_or(ground(e.p) + 0.008, |lz| lz + 0.004) - min_y_shift;
            } else if matches!(e.kind.as_str(), "porch" | "stoop") {
                let front_pt = [e.p[0] + fx * e.size[1] * 0.5, e.p[1] + fy * e.size[1] * 0.5];
                let g_min = ground(e.p).min(ground(front_pt));
                if e.z <= 0.05 {
                    z = g_min.min(bg + e.z) - 0.14 - min_y_shift;
                } else if g_min < bg + e.z + 0.02 {
                    let bot = g_min - 0.14;
                    let top = bg + e.z + e.size[2];
                    if size.y > 0.05 && top > bot {
                        sy = (((top - bot) as f32) / size.y).clamp(0.45, 4.0);
                    }
                    z = bot - (model.bounds_min.y * sy) as f64;
                }
            } else if matches!(e.kind.as_str(), "condenser" | "meter_box" | "hose_reel") && e.z <= 0.05 {
                z = ground(e.p).max(bg + e.z - 0.12) - min_y_shift;
            } else if e.kind == "dormer" {
                z = bg + dormer_base_z(under.as_ref(), e.p, [fx, fy], e.size[1], e.z) - min_y_shift;
            } else if matches!(e.kind.as_str(), "solar_panel" | "skylight" | "chimney" | "rooftop_unit" | "hvac" | "vent") {
                if let Some(rz) = under.as_ref().and_then(|u| u.z(e.p)) {
                    let sink = if e.kind == "chimney" { 0.14 } else { 0.0 };
                    z = bg + rz - sink - min_y_shift;
                }
            }
            let (pitch, roll) = if matches!(e.kind.as_str(), "solar_panel" | "skylight") {
                if let Some([dzx, dzy]) = under.as_ref().and_then(|u| u.slope_at(e.p)) {
                    let df = dzx * fx + dzy * fy;
                    let dr = dzx * fy - dzy * fx;
                    (df.atan().clamp(-0.95, 0.95) as f32, (-dr).atan().clamp(-0.75, 0.75) as f32)
                } else {
                    (0.0, 0.0)
                }
            } else {
                (0.0, 0.0)
            };
            let rot = Quat::from_rotation_y(-yaw as f32) * Quat::from_rotation_x(pitch) * Quat::from_rotation_z(-roll);
            let xform = Transform::from_translation(to_bevy([anchor[0], anchor[1], z]))
                .with_rotation(rot)
                .with_scale(Vec3::new(sx, sy, sz));
            let bucket = BUCKET_SMALL;
            for part in &model.parts {
                batcher.push_part(part, xform, None, bucket);
            }
        }
    }

    let built = batcher.build();
    for chunk in built {
        let range = match chunk.bucket {
            BUCKET_VEHICLE => veh_range.clone(),
            BUCKET_LARGE => large_range.clone(),
            _ => small_range.clone(),
        };
        let mut e = commands.spawn((
            Mesh3d(meshes.add(chunk.mesh)),
            MeshMaterial3d(chunk.mat),
            Transform::from_translation(chunk.center),
            range,
            DespawnOnExit(crate::AppState::Playing),
        ));
        if chunk.bucket == BUCKET_SMALL {
            e.insert(NotShadowCaster);
        }
    }

    if let Some(ref filter) = game_props.offline_interiors {
        let mut ents = Vec::new();
        for it in &m.interiors {
            if !filter.contains(&it.building) {
                continue;
            }
            let Some(bl) = m.buildings.get(it.building) else { continue };
            spawn_furniture_for(
                &mut commands,
                &mut lib,
                &table,
                &defs,
                &conditions.weather,
                place,
                bl,
                it,
                &mut images,
                &mut meshes,
                &mut materials,
                &mut ents,
            );
        }
    } else if !detail.tiers {
        let mut ents = Vec::new();
        for it in &m.interiors {
            let Some(bl) = m.buildings.get(it.building) else { continue };
            spawn_furniture_for(
                &mut commands,
                &mut lib,
                &table,
                &defs,
                &conditions.weather,
                place,
                bl,
                it,
                &mut images,
                &mut meshes,
                &mut materials,
                &mut ents,
            );
        }
    }

    let wells = collect_drain_wells(m);
    commands.insert_resource(DrainWellIndex { wells, last_cam: None });
}

pub fn reach(pieces: &[Piece]) -> f64 {
    let (lo, hi) = pieces
        .iter()
        .filter_map(|p| p.mesh.bounds())
        .filter(|(a, b)| a.iter().all(|v| v.is_finite()) && b.iter().all(|v| v.is_finite()))
        .fold(([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]), |(lo, hi), (a, b)| {
            (
                [lo[0].min(a[0] as f64), lo[1].min(a[1] as f64), lo[2].min(a[2] as f64)],
                [hi[0].max(b[0] as f64), hi[1].max(b[1] as f64), hi[2].max(b[2] as f64)],
            )
        });
    if !lo[0].is_finite() || !hi[0].is_finite() {
        return 1000.0;
    }
    ((hi[0] - lo[0]).powi(2) + (hi[1] - lo[1]).powi(2) + (hi[2] - lo[2]).powi(2)).sqrt()
}

pub struct Chunk {
    pub row: String,
    pub centre: [f64; 3],
    pub tris: Tris,
    pub sky: Vec<f32>,
    pub lod: bool,
}

fn chunk_sky(row: &str, sky: f32) -> f32 {
    if row == "glass/clear" {
        0.20
    } else if row.starts_with("inner_wall") || row == "floor" || row.starts_with("floor/") || row == "stair" {
        sky.max(1.0)
    } else {
        sky
    }
}

fn merge_row(row: String, mut items: Vec<Tris>, sky_map: &occlusion::SkyMap) -> Option<Chunk> {
    if items.is_empty() {
        return None;
    }
    let tris = if items.len() == 1 {
        items.pop().unwrap()
    } else {
        let n: usize = items.iter().map(|m| m.positions.len()).sum();
        let mut tris = Tris {
            positions: Vec::with_capacity(n),
            normals: Vec::with_capacity(n),
            uvs: Vec::with_capacity(n),
            colours: Vec::with_capacity(n),
            wear: Vec::with_capacity(n),
        };
        for m in items {
            tris.positions.extend_from_slice(&m.positions);
            tris.normals.extend_from_slice(&m.normals);
            tris.uvs.extend_from_slice(&m.uvs);
            tris.colours.extend_from_slice(&m.colours);
            tris.wear.extend_from_slice(&m.wear);
        }
        tris
    };
    let sky: Vec<f32> = tris.positions.iter().zip(&tris.normals).map(|(p, n)| chunk_sky(&row, sky_map.at(p, n))).collect();
    Some(Chunk { row, centre: [0.0; 3], tris, sky, lod: false })
}

pub fn chunks(pieces: Vec<Piece>, defs: &Defs, chunked: bool, half_bound: Option<f64>) -> Result<Vec<Chunk>> {
    use rayon::prelude::*;
    let mut row_names: Vec<String> = vec![];
    let mut row_idx_map: BTreeMap<String, usize> = BTreeMap::new();
    let mut row_ids: Vec<usize> = Vec::with_capacity(pieces.len());
    let mut solid: Vec<bool> = Vec::with_capacity(pieces.len());
    for p in &pieces {
        let (k, r) = defs.materials.row(&p.material)?;
        solid.push(r.solid);
        let id = match row_idx_map.get(k) {
            Some(&id) => id,
            None => {
                let id = row_names.len();
                row_names.push(k.to_string());
                row_idx_map.insert(k.to_string(), id);
                id
            }
        };
        row_ids.push(id);
    }
    let sky_map = {
        let meshes: Vec<&Tris> = pieces.iter().map(|p| &p.mesh).collect();
        occlusion::bake_map(&meshes, &solid, &defs.light.occlusion, half_bound)
    };
    let n_rows = row_names.len();
    let mut by_row: Vec<Vec<Tris>> = (0..n_rows).map(|_| Vec::new()).collect();
    for (p, row_id) in pieces.into_iter().zip(row_ids) {
        if !p.mesh.is_empty() {
            by_row[row_id].push(p.mesh);
        }
    }
    if !chunked {
        let out: Vec<Chunk> = row_names
            .into_par_iter()
            .zip(by_row.into_par_iter())
            .filter_map(|(row, items)| merge_row(row, items, &sky_map))
            .collect();
        return Ok(out);
    }
    const MERGE_ROW_TRIS: usize = 60_000;
    const FINE_ROW_TRIS: usize = 240_000;
    let base_size = defs.stream.chunk;
    let per_row: Vec<Vec<Chunk>> = by_row
        .into_par_iter()
        .enumerate()
        .map(|(row_id, items)| {
            let row_tris: usize = items.iter().map(|m| m.triangles()).sum();
            if row_tris <= MERGE_ROW_TRIS {
                return merge_row(row_names[row_id].clone(), items, &sky_map).into_iter().collect();
            }
            let size = if row_tris > FINE_ROW_TRIS { base_size } else { base_size * 2.0 };
            let inv_size = 1.0 / size;
            let mut map: map::gx::GridMap<(i64, i64), usize> = map::gx::GridMap::default();
            let mut list: Vec<((i64, i64), Chunk)> = Vec::new();
            let mut last_key: (i64, i64) = (i64::MAX, i64::MAX);
            let mut last_idx: usize = 0;
            for m in items {
                for t in 0..m.triangles() {
                    let v0 = 3 * t;
                    let p0 = m.positions[v0];
                    let p1 = m.positions[v0 + 1];
                    let p2 = m.positions[v0 + 2];
                    let cx = (p0[0] as f64 + p1[0] as f64 + p2[0] as f64) * (1.0 / 3.0);
                    let cy = (p0[1] as f64 + p1[1] as f64 + p2[1] as f64) * (1.0 / 3.0);
                    let wide = ((p0[0] - p1[0]).abs() as f64 > size)
                        || ((p0[1] - p1[1]).abs() as f64 > size)
                        || ((p1[0] - p2[0]).abs() as f64 > size)
                        || ((p1[1] - p2[1]).abs() as f64 > size)
                        || ((p2[0] - p0[0]).abs() as f64 > size)
                        || ((p2[1] - p0[1]).abs() as f64 > size);
                    let cell = if !wide { ((cx * inv_size).floor() as i64, (cy * inv_size).floor() as i64) } else { (i64::MIN, i64::MIN) };
                    let idx = if cell == last_key {
                        last_idx
                    } else {
                        let i = *map.entry(cell).or_insert_with(|| {
                            let centre = if cell.0 != i64::MIN { [(cell.0 as f64 + 0.5) * size, (cell.1 as f64 + 0.5) * size, 0.0] } else { [0.0; 3] };
                            let idx = list.len();
                            list.push((cell, Chunk { row: row_names[row_id].clone(), centre, tris: Tris::default(), sky: vec![], lod: true }));
                            idx
                        });
                        last_key = cell;
                        last_idx = i;
                        i
                    };
                    let ch = &mut list[idx].1;
                    let centre = ch.centre;
                    for k in v0..v0 + 3 {
                        let q = m.positions[k];
                        let nrm = m.normals[k];
                        ch.tris.positions.push([(q[0] as f64 - centre[0]) as f32, (q[1] as f64 - centre[1]) as f32, q[2]]);
                        ch.tris.normals.push(nrm);
                        ch.tris.uvs.push(m.uvs[k]);
                        ch.tris.colours.push(m.colours[k]);
                        ch.tris.wear.push(m.wear[k]);
                        ch.sky.push(chunk_sky(&row_names[row_id], sky_map.at(&q, &nrm)));
                    }
                }
            }
            list.sort_by_key(|(cell, _)| *cell);
            list.into_iter().map(|(_, ch)| ch).collect()
        })
        .collect();
    Ok(per_row.into_iter().flatten().collect())
}

fn srgb_lut() -> &'static [f32; 256] {
    static LUT: std::sync::OnceLock<[f32; 256]> = std::sync::OnceLock::new();
    LUT.get_or_init(|| std::array::from_fn(|i| LinearRgba::from(Color::srgb_u8(i as u8, 0, 0)).red))
}

fn vertices_with(mut m: Tris, sky: Option<&[f32]>, default_sky: f32) -> pack::Vertices {
    let lut = srgb_lut();
    let to_bevy_in_place = |v: &mut [f32; 3]| {
        let [x, y, z] = *v;
        *v = [x, z, -y];
    };
    let rgb = |c: &[u8; 3], a: f32| [lut[c[0] as usize], lut[c[1] as usize], lut[c[2] as usize], a];
    let colours = if m.positions.len() >= 65_536 {
        use rayon::prelude::*;
        m.positions.par_iter_mut().for_each(to_bevy_in_place);
        m.normals.par_iter_mut().for_each(to_bevy_in_place);
        match sky {
            Some(s) => m.colours.par_iter().zip(s.par_iter()).map(|(c, &a)| rgb(c, a)).collect(),
            None => m.colours.par_iter().map(|c| rgb(c, default_sky)).collect(),
        }
    } else {
        m.positions.iter_mut().for_each(to_bevy_in_place);
        m.normals.iter_mut().for_each(to_bevy_in_place);
        match sky {
            Some(s) => m.colours.iter().zip(s).map(|(c, &a)| rgb(c, a)).collect(),
            None => m.colours.iter().map(|c| rgb(c, default_sky)).collect(),
        }
    };
    pack::Vertices { positions: m.positions, normals: m.normals, uvs: m.uvs, tangents: Vec::new(), colours, wear: m.wear }
}

pub fn mesh(m: Tris, sky: Option<&[f32]>) -> Mesh {
    let v = vertices_with(m, sky, 1.0);
    let packed = pack::indexed(&v);
    drop(v);
    packed.compressed()
}

pub(crate) fn grass_mesh(m: Tris, sky: &[f32], indices: Vec<u32>) -> Mesh {
    let v = vertices_with(m, Some(sky), 1.0);
    let mut mesh = Mesh::new(bevy::mesh::PrimitiveTopology::TriangleList, bevy::asset::RenderAssetUsages::RENDER_WORLD)
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, v.positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, v.normals)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, v.uvs)
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, v.colours);
    if !indices.is_empty() {
        mesh.insert_indices(bevy::mesh::Indices::U32(indices));
    }
    mesh
}

pub fn dynamic_mesh(m: Tris, sky: Option<&[f32]>) -> Mesh {
    pack::dynamic(vertices_with(m, sky, 1.0))
}

#[derive(Resource)]
pub struct Chunks(pub Vec<Chunk>);

const MAX_CHUNK_TRIS: usize = 120_000;

const MIN_LOD_TRIS: usize = 20_000;

fn split_chunk(mut c: Chunk, out: &mut Vec<Chunk>) {
    let max_v = MAX_CHUNK_TRIS * 3;
    if c.tris.positions.len() <= max_v {
        out.push(c);
        return;
    }
    let start = out.len();
    while c.tris.positions.len() > max_v {
        let at = c.tris.positions.len() - max_v;
        let tris = Tris {
            positions: c.tris.positions.split_off(at),
            normals: c.tris.normals.split_off(at),
            uvs: c.tris.uvs.split_off(at),
            colours: c.tris.colours.split_off(at),
            wear: c.tris.wear.split_off(at),
        };
        let sky = c.sky.split_off(at);
        out.push(Chunk { row: c.row.clone(), centre: c.centre, tris, sky, lod: c.lod });
    }
    out.push(c);
    out[start..].reverse();
}

const LAYERED_GROUND: &[&str] = &["ground", "asphalt", "paving", "concrete", "sidewalk", "sett", "gravel", "soil", "mulch", "litter", "grass", "curb", "marking", "track", "deck"];

#[allow(clippy::too_many_arguments)]
pub fn spawn(
    mut commands: Commands,
    mut chunks: ResMut<Chunks>,
    defs: Res<Defs>,
    detail: Res<Detail>,
    quality: Option<Res<crate::quality::Graphics>>,
    map: Res<TheMap>,
    table: Res<Table>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut stats: ResMut<stats::Stats>,
) {
    use rayon::prelude::*;
    let s = &defs.stream;
    let is_low = quality.as_deref().copied().unwrap_or_default().distance == crate::quality::QualityPreset::Low;
    let use_tiers = detail.tiers && !s.tiers.is_empty();
    let raw = std::mem::take(&mut chunks.0);
    let mut list = Vec::with_capacity(raw.len());
    for c in raw {
        split_chunk(c, &mut list);
    }
    commands.remove_resource::<Chunks>();
    let half = map.0.meta.half_size;
    let batch_chunks = rayon::current_num_threads().clamp(8, 24);
    let mut rest = list;
    while !rest.is_empty() {
        let take = rest.len().min(batch_chunks);
        let batch: Vec<Chunk> = rest.drain(..take).collect();
        let built: Vec<(String, [f64; 3], usize, bool, Vec<(Mesh, Option<VisibilityRange>)>)> = batch
            .into_par_iter()
            .map(|c| {
                let Chunk { row, centre, tris, sky, lod } = c;
                let tri_count = tris.triangles();
                let layered = LAYERED_GROUND.contains(&row.as_str());
                let is_backdrop = lod && centre == [0.0; 3] && half > 0.0;
                let chunk_max_dist = if half > 0.0 {
                    (centre[0].abs() + half).hypot(centre[1].abs() + half) + 80.0
                } else {
                    f64::INFINITY
                };
                let boards = row == "floor/boards";
                if is_low && lod && !layered && !boards && tri_count > 12_000 {
                    let cell = if matches!(row.as_str(), "wire" | "trim" | "frame") { 0.45 } else { 0.30 };
                    let (m, tsky) = lod::cluster(&tris, &sky, cell);
                    let chosen = if m.triangles() >= 12 && m.triangles() < tri_count {
                        mesh(m, Some(&tsky))
                    } else {
                        mesh(tris, Some(&sky))
                    };
                    return (row, centre, tri_count, is_backdrop, vec![(chosen, None)]);
                }
                let tier_this = use_tiers && lod && tri_count > MIN_LOD_TRIS && !(is_low && layered);
                let mut entries = Vec::with_capacity(1 + if tier_this { s.tiers.len() } else { 0 });
                if !tier_this {
                    entries.push((mesh(tris, Some(&sky)), None));
                } else {
                    let fade = s.fade.max(0.0) as f32;
                    let offset = if boards {
                        let radius = tris.bounds().map_or(0.0, |(lo, hi)| 0.5 * Vec3::from(hi).distance(Vec3::from(lo)));
                        (radius as f64 + s.fade - s.tiers[0].from).max(0.0)
                    } else {
                        0.0
                    };
                    let mut kept_tiers: Vec<(f32, Mesh)> = Vec::with_capacity(s.tiers.len());
                    let mut prev_tris = tri_count;
                    for t in &s.tiers {
                        if !is_backdrop && t.from + offset > chunk_max_dist {
                            continue;
                        }
                        let (m, tsky) = lod::cluster(&tris, &sky, t.cell);
                        let m_tris = m.triangles();
                        if m_tris == 0 || m_tris * 100 > prev_tris * 85 {
                            continue;
                        }
                        prev_tris = m_tris;
                        kept_tiers.push(((t.from + offset) as f32, mesh(m, Some(&tsky))));
                    }
                    if kept_tiers.is_empty() {
                        entries.push((mesh(tris, Some(&sky)), None));
                    } else {
                        let first_from = kept_tiers[0].0;
                        entries.push((
                            mesh(tris, Some(&sky)),
                            Some(VisibilityRange { start_margin: 0.0..0.0, end_margin: first_from..first_from + fade, use_aabb: true }),
                        ));
                        let mut it = kept_tiers.into_iter().peekable();
                        while let Some((from, m)) = it.next() {
                            let end = it.peek().map_or(f32::INFINITY, |n| n.0);
                            entries.push((
                                m,
                                Some(VisibilityRange { start_margin: from..from + fade, end_margin: end..end + fade, use_aabb: true }),
                            ));
                        }
                    }
                }
                (row, centre, tri_count, is_backdrop, entries)
            })
            .collect();
        for (row, centre, tris, is_backdrop, entries) in built {
            let place = Transform::from_translation(to_bevy(centre));
            let material = MeshMaterial3d(table.handles[&row].clone());
            let casts = defs.materials.row(&row).map_or(true, |(_, r)| r.cast_shadows) && !is_backdrop;
            stats.add(tris);
            for (m, range) in entries {
                let far_lod = range.as_ref().is_some_and(|r| r.start_margin.start >= 60.0);
                let mut entity = match range {
                    Some(r) => commands.spawn((Mesh3d(meshes.add(m)), material.clone(), place, r, DespawnOnExit(crate::AppState::Playing))),
                    None => commands.spawn((Mesh3d(meshes.add(m)), material.clone(), place, DespawnOnExit(crate::AppState::Playing))),
                };
                if !casts || far_lod {
                    entity.insert(NotShadowCaster);
                }
            }
        }
    }
}

fn dormer_base_z(under: Option<&render_buildings::Under>, e_p: [f64; 2], dir: [f64; 2], depth: f64, e_z: f64) -> f64 {
    let front = [e_p[0] + dir[0] * depth, e_p[1] + dir[1] * depth];
    let fz = under.and_then(|u| u.z(front)).unwrap_or(e_z);
    under.and_then(|u| u.z(e_p)).map_or(fz, |bz| fz.min(bz))
}

#[cfg(test)]
mod grate_tests {
    use super::*;

    #[test]
    fn grate_contact_follows_the_rotated_bars() {
        map::defs::init(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let mut m = Map::default();
        m.props.push(Prop {
            kind: "storm_inlet".into(), p: [0.0; 2], yaw: std::f64::consts::FRAC_PI_2,
            height: 0.16, text: String::new(), source: String::new(), inferred: false,
            attrs: Default::default(), filled_by: String::new(),
        });
        let index = SurfaceIndex::build(&m);
        let base = render_ground::surface_cap_z("asphalt", 0.0);
        assert!((index.at([0.0, 0.36]) - base - 0.003).abs() < 1e-6);
        assert_eq!(index.at([0.18, 0.0]), 0.0);
    }

    #[test]
    fn surface_index_snaps_above_raised_bridge_decks() {
        map::defs::init(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let mut m = Map::default();
        m.terrain = Some(map::schema::Terrain {
            x0: -50.0,
            y0: -50.0,
            cell: 10.0,
            nx: 11,
            ny: 11,
            z: vec![5.0; 121],
            ..Default::default()
        });
        m.surfaces.push(map::schema::Surface {
            kind: "asphalt".into(),
            rings: vec![vec![[-30.0, -30.0], [30.0, -30.0], [30.0, 30.0], [-30.0, 30.0], [-30.0, -30.0]]],
            ..Default::default()
        });
        m.bridges.push(map::schema::Bridge {
            kind: "road".into(),
            rings: vec![vec![[-20.0, -5.0], [20.0, -5.0], [20.0, 5.0], [-20.0, 5.0], [-20.0, -5.0]]],
            line: vec![[-20.0, 0.0], [20.0, 0.0]],
            deck: vec![8.0, 12.0],
            ..Default::default()
        });
        let index = SurfaceIndex::build(&m);
        let g = map::ground::Ground::new(&m).unwrap();
        let on_bridge = g.at([0.0, 0.0]) + index.at([0.0, 0.0]);
        assert!((on_bridge - 15.0).abs() < 1e-6, "expected 15.0 on bridge deck, got {on_bridge}");
        let off_bridge = g.at([0.0, 15.0]) + index.at([0.0, 15.0]);
        assert!((off_bridge - (5.0 + render_ground::surface_cap_z("asphalt", 0.0))).abs() < 1e-6);
    }

    #[test]
    fn dormer_anchors_from_front_eave_not_back_slope() {
        map::defs::init(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let d = render_buildings::Defs::load().unwrap();
        let bl = map::schema::Building {
            rings: vec![vec![[-5.0, -4.0], [5.0, -4.0], [5.0, 4.0], [-5.0, 4.0], [-5.0, -4.0]]],
            base: 0.0,
            eave: 6.0,
            ridge: 9.0,
            roof: "gabled".into(),
            roof_dir: [1.0, 0.0],
            ..Default::default()
        };
        let under = render_buildings::roof_under(&bl, &d);
        assert!(under.is_some());
        let z = dormer_base_z(under.as_ref(), [0.0, 2.0], [0.0, 1.0], 2.0, 6.0);
        assert!((z - 6.0).abs() < 1e-4, "expected dormer base at front eave 6.0, got {z}");
    }
}
