use std::path::PathBuf;
use std::process::ExitCode;

use bevy::prelude::*;
use bevy::render::view::screenshot::{save_to_disk, Screenshot};
use sim::humans::{Growing, Thing, ThingKind};
use sim::map::Vec2;
use sim::map::*;

use crate::camera::FollowCamera;
use crate::engine::{LocoIntent, ModelRegistry, SpawnCx};
use crate::Settings;

struct Exhibit {
    name: String,
    at: Vec2,
    wide: f32,
    tall: f32,
}

#[derive(Resource)]
struct Gallery {
    out: PathBuf,
    shows: Vec<Exhibit>,
    people: Vec<(Vec2, String, f32)>,
    shot: usize,
    since: f32,
    taken: bool,
}

struct Hall {
    map: MapData,
    shows: Vec<Exhibit>,
    next: Vec2,
    row: f32,
}

const SIDE: f32 = 520.0;

impl Hall {
    fn place(&mut self, name: impl Into<String>, wide: f32, tall: f32) -> Vec2 {
        let gap = wide.max(tall * 0.5) + 9.0 + if tall > 4.5 { tall * 0.9 } else { 0.0 };
        if self.next.x + gap > SIDE - 20.0 {
            self.next = Vec2::new(24.0, self.next.y + self.row);
            self.row = 0.0;
        }
        let at = Vec2::new(self.next.x + gap * 0.5, self.next.y + gap * 0.5);
        self.next.x += gap;
        self.row = self.row.max(gap);
        self.shows.push(Exhibit { name: name.into(), at, wide, tall });
        at
    }

    fn prop(&mut self, kind: PropKind, model: &str, text: &str, wide: f32, tall: f32) {
        let name: String = format!("{kind:?}{model}").chars().filter(|c| c.is_alphanumeric()).collect();
        let at = self.place(name, wide, tall);
        if tall < 0.4 {
            self.map.areas.push(Area::new(AreaKind::Paved, rect(at.x - wide - 0.5, at.y - wide - 0.5, at.x + wide + 0.5, at.y + wide + 0.5)));
        }
        if kind == PropKind::StreetSign { self.map.sign_names.push((at, "Elm Street".into(), Vec2::new(1.0, 0.0))); }
        self.map.fixture_details.push(sim::map::FixtureDetail { prop: self.map.props.len() as u32, model: Some(model.into()), text: Some(text.into()), ..Default::default() });
        self.map.props.push(Prop { kind, pos: at });
        self.map.prop_facing.push((at, Vec2::new(0.0, -1.0)));
    }

    fn thing(&mut self, kind: ThingKind, look: u32, growing: Growing, r: f32, h: f32) {
        let pos = self.place(format!("{kind:?}{look}"), r * 2.0, h);
        self.map.things.push(Thing { kind, pos, facing: Vec2::new(0.0, -1.0), radius_m: r, height_m: h, property: None, seeds: 0, growing, from_prop: None, from_yard: None, look });
    }

    fn yard(&mut self, kind: YardKind, w: f32, d: f32, h: f32, note: &str) {
        let c = self.place(format!("{kind:?}{note}"), w, h.max(0.3));
        let sides = if matches!(kind, YardKind::Shrub | YardKind::Trampoline | YardKind::HotTub) { 14 } else { 4 };
        let outline = if sides == 4 { rect(c.x - w * 0.5, c.y - d * 0.5, c.x + w * 0.5, c.y + d * 0.5) } else { (0..sides).map(|k| { let a = k as f32 * std::f32::consts::TAU / sides as f32; Vec2::new(c.x + a.cos() * w * 0.5, c.y + a.sin() * d * 0.5) }).collect() };
        self.map.yard_objects.push(YardObject { kind, outline, height_m: h, colour: None, surface: None, source: Source::Osm });
    }

    fn fence(&mut self, material: FenceMaterial, form: Option<BarrierForm>, h: f32, base: Option<BarrierBase>, gate: bool) {
        let c = self.place(format!("Fence{material:?}{}{}{}", form.map_or(String::new(), |f| format!("{f:?}")), if base.is_some() { "OnWall" } else { "" }, if gate { "Gate" } else { "" }), 5.0, h);
        let mut f = Fence::of(vec![Vec2::new(c.x - 2.5, c.y), Vec2::new(c.x + 2.5, c.y)], h, material);
        (f.form, f.base) = (form, base);
        if gate {
            self.map.openings.push(Opening { source: Source::Generated, fence: self.map.fences.len() as u32, s0: 2.0, s1: 3.0, bottom_cm: 0.0, top_cm: h * 100.0, kind: OpeningKind::Gate });
        }
        self.map.fences.push(f);
    }

    #[allow(clippy::too_many_arguments)]
    fn house(&mut self, name: &str, kind: BuildingKind, w: f32, d: f32, h: f32, wall: WallKind, shape: RoofShape, year: u16, tile: bool) {
        let c = self.place(name, w, h + 2.0);
        let mut b = Building::new(kind, rect(c.x - w * 0.5, c.y - d * 0.5, c.x + w * 0.5, c.y + d * 0.5), h);
        b.wall = wall;
        b.year = Some(year);
        b.storeys = ((h - 0.3) / 2.9).round().max(1.0);
        b.roof = Roof { shape, rise_m: if shape == RoofShape::Flat { 0.0 } else { d * 0.32 }, ridge_dir: Vec2::new(1.0, 0.0), material: tile.then_some(area::RoofMaterial::ClayTile), ..Roof::default() };
        self.map.buildings.push(b);
    }

    fn tree(&mut self, name: &str, genus: Option<TreeGenus>, palm: bool, h: f32, crown: f32, low: f32) {
        let pos = self.place(name, crown * 2.0, h);
        self.map.trees.push(Tree { prop: self.map.props.len() as u32, height_m: h, trunk_radius_m: 0.03 + h * 0.014, crown_radius_m: crown, lowest_branch_m: low, palm, source: Source::Osm, height_measured: true, leaf_type: None, leaf_cycle: None, genus, species: None });
        self.map.props.push(Prop { kind: PropKind::Tree, pos });
    }
}

fn rect(x0: f32, y0: f32, x1: f32, y1: f32) -> Vec<Vec2> {
    vec![Vec2::new(x0, y0), Vec2::new(x1, y0), Vec2::new(x1, y1), Vec2::new(x0, y1)]
}

fn gallery(country: &str) -> (MapData, Vec<Exhibit>, Vec<(Vec2, String, f32)>) {
    let mut map = test_map();
    map.buildings.clear();
    map.roads.clear();
    map.paths.clear();
    map.areas.clear();
    map.fences.clear();
    map.props.clear();
    map.openings.clear();
    map.trees.clear();
    map.drainpipes.clear();
    map.yard_objects.clear();
    map.roof_links.clear();
    map.lots.clear();
    (map.width, map.height, map.spawn) = (SIDE, SIDE, Vec2::new(8.0, 8.0));
    map.areas.push(Area::new(AreaKind::Yard, rect(0.0, 0.0, SIDE, SIDE)));
    map.roads.push(Way::new(vec![Vec2::new(0.0, 3.0), Vec2::new(SIDE, 3.0)], 5.0));
    map.country = country.into();
    map.lat_lon = match country {
        "US" => (40.7, -80.0),
        "GB" => (52.2, 0.1),
        "NL" => (52.0, 4.5),
        "FR" => (48.8, 2.3),
        _ => (51.1, 13.7),
    };
    map.region = match country {
        "GB" => "uk_ireland",
        "US" => "na_east",
        _ => "europe_central",
    }.into();
    let mut l = Hall { map, shows: Vec::new(), next: Vec2::new(24.0, 24.0), row: 0.0 };
    for (k, w, h) in [(PropKind::Bin, 0.7, 1.0), (PropKind::Dumpster, 3.0, 1.4), (PropKind::Compost, 1.0, 0.8), (PropKind::Deck, 3.6, 1.0), (PropKind::Mailbox, 0.5, 1.2), (PropKind::StreetSign, 1.2, 2.7)] {
        l.prop(k, "", "", w, h);
    }
    use area::FixtureKind as X;
    for (k, model, text, w, h) in [
        (X::StreetLight, "", "", 1.2, 6.0), (X::StreetLight, "gas", "", 0.8, 4.2), (X::Hydrant, "", "", 0.4, 0.8), (X::StopSign, "", "", 0.8, 2.7), (X::GiveWay, "", "", 0.8, 2.6), (X::TrafficSignals, "", "", 2.4, 4.4), (X::Crossing, "", "", 0.8, 3.2), (X::UtilityPole, "", "", 2.2, 9.0), (X::SpeedLimit, "", "", 0.7, 2.6), (X::SpeedZone, "", "", 0.7, 2.6), (X::UnmarkedCrossing, "", "", 1.8, 0.1), (X::TrafficSign, "", "NO PARKING ANY TIME", 0.6, 2.6), (X::TrafficSign, "W1", "", 0.9, 2.6), (X::StreetNameSign, "", "Elm Street", 1.3, 2.7), (X::KerbRamp, "", "", 2.3, 0.2), (X::TrafficCalming, "hump", "", 5.0, 0.3), (X::TrafficCalming, "cushion", "", 5.0, 0.3), (X::TrafficCalming, "bump", "", 5.0, 0.3), (X::TrafficCalming, "table", "", 6.0, 0.3), (X::MiniRoundabout, "", "", 4.2, 0.2), (X::Bollard, "", "", 0.4, 1.0), (X::Gate, "gate", "", 3.4, 1.4), (X::Gate, "kissing_gate", "", 1.8, 1.4), (X::LiftGate, "", "", 5.0, 1.3), (X::CycleBarrier, "", "", 2.6, 1.2), (X::BusStop, "", "Park Road", 0.8, 2.9), (X::TramStop, "", "Markt", 0.8, 2.9), (X::Shelter, "", "Park Road", 4.0, 2.5), (X::Bench, "", "", 2.0, 0.9), (X::PicnicTable, "", "", 1.9, 0.8), (X::WasteBin, "", "", 0.7, 1.3), (X::WasteBin, "container", "", 1.8, 1.6), (X::Recycling, "", "", 4.0, 1.8), (X::GritBin, "", "", 1.1, 0.9), (X::PostBox, "", "", 0.8, 1.5), (X::PhoneBox, "", "", 1.1, 2.5), (X::CycleStand, "", "", 2.2, 1.1), (X::CycleStand, "locker", "", 3.4, 1.4), (X::ChargingPoint, "", "", 0.6, 1.6), (X::TicketMachine, "", "", 0.6, 2.1), (X::VendingMachine, "", "", 1.1, 1.9), (X::ParkingMeter, "", "", 0.4, 1.5), (X::DrinkingFountain, "", "", 0.7, 1.1), (X::Fountain, "", "", 4.6, 2.7), (X::Artwork, "sculpture", "", 1.6, 2.6), (X::Memorial, "war_memorial", "", 2.4, 4.2), (X::Memorial, "bust", "", 1.0, 2.1), (X::Memorial, "stolperstein", "ANNA LEVY", 0.13, 0.05), (X::Flagpole, "", "", 2.2, 8.0), (X::InformationBoard, "board", "", 1.8, 2.4), (X::InformationBoard, "guidepost", "", 1.8, 2.4), (X::Cabinet, "", "", 1.1, 1.4), (X::Transformer, "", "", 2.8, 2.3), (X::Mast, "", "", 2.0, 18.0), (X::Camera, "", "", 1.0, 4.8), (X::Defibrillator, "", "", 0.6, 1.9), (X::Manhole, "", "", 0.8, 0.1), (X::Drain, "", "", 0.9, 0.1), (X::Planter, "", "", 1.4, 1.1), (X::Toilets, "", "", 4.0, 2.9), (X::Pole, "", "", 0.4, 5.0),
        (X::PlayEquipment, "swing", "", 4.2, 2.5), (X::PlayEquipment, "slide", "", 4.0, 2.3), (X::PlayEquipment, "climbing_frame", "", 4.6, 3.2), (X::PlayEquipment, "seesaw", "", 3.2, 1.2), (X::PlayEquipment, "springer", "", 1.4, 1.2), (X::PlayEquipment, "roundabout", "", 2.2, 1.1), (X::PlayEquipment, "sandpit", "", 4.0, 0.8), (X::PlayEquipment, "basket_swing", "", 3.2, 2.7), (X::PlayEquipment, "zipline", "", 14.0, 3.2), (X::PlayEquipment, "skate_ramp", "", 8.4, 2.4), (X::PlayEquipment, "goal", "", 5.4, 2.2), (X::PlayEquipment, "basketball_hoop", "", 2.4, 4.0), (X::PlayEquipment, "table_tennis", "", 3.0, 1.1), (X::PlayEquipment, "bandstand", "", 8.0, 6.2), (X::PlayEquipment, "balance_beam", "", 3.0, 0.6), (X::FitnessEquipment, "gym_pullup", "", 4.2, 2.5), (X::FitnessEquipment, "gym_dip", "", 2.6, 1.4), (X::FitnessEquipment, "gym_situp", "", 2.6, 1.4), (X::FitnessEquipment, "gym_bike", "", 2.4, 1.6), (X::FitnessEquipment, "gym_crosstrainer", "", 2.4, 1.8),
    ] {
        l.prop(PropKind::Fixture(k), model, text, w, h);
    }
    for (k, g, r, h, n) in [(ThingKind::Pot, Growing::Plant, 0.2, 0.35, 2), (ThingKind::RaisedBed, Growing::Vegetables, 0.7, 0.35, 1), (ThingKind::TrashCan, Growing::Nothing, 0.35, 1.0, 2), (ThingKind::Compost, Growing::Nothing, 0.45, 0.9, 1), (ThingKind::GardenChair, Growing::Nothing, 0.35, 0.9, 3), (ThingKind::GardenTable, Growing::Nothing, 0.6, 0.74, 2), (ThingKind::Bbq, Growing::Nothing, 0.3, 1.0, 2), (ThingKind::PetBowl, Growing::Nothing, 0.2, 0.1, 1), (ThingKind::Kennel, Growing::Nothing, 0.55, 0.9, 1), (ThingKind::WashingLine, Growing::Nothing, 1.4, 2.0, 1)] {
        for look in 0..n {
            l.thing(k, look, g, r, h);
        }
    }
    for (k, w, d, h, note) in [(YardKind::Pool, 8.0, 4.0, 0.1, ""), (YardKind::Pool, 4.0, 4.0, 1.1, "Raised"), (YardKind::HotTub, 2.0, 2.0, 0.9, ""), (YardKind::Deck, 4.0, 3.0, 0.45, ""), (YardKind::RaisedBed, 2.4, 1.2, 0.35, ""), (YardKind::GardenBed, 4.0, 1.5, 0.08, ""), (YardKind::Trampoline, 3.4, 3.4, 0.9, ""), (YardKind::PlaySet, 4.5, 2.5, 2.2, ""), (YardKind::Woodpile, 2.0, 0.6, 1.0, ""), (YardKind::Greenhouse, 3.0, 2.2, 2.2, ""), (YardKind::Shrub, 1.4, 1.4, 1.1, "A"), (YardKind::Shrub, 0.9, 0.9, 0.7, "B"), (YardKind::Shrub, 1.0, 1.0, 1.8, "C"), (YardKind::Shrub, 1.8, 1.8, 1.3, "D"), (YardKind::Steps, 1.2, 1.4, 0.9, "")] {
        l.yard(k, w, d, h, note);
    }
    for (name, len, wide, high) in crate::car::sizes() {
        l.yard(YardKind::Car, len, wide, high, name);
    }
    use BarrierForm as B;
    use FenceMaterial as F;
    let base = Some(BarrierBase { height_m: 0.5, material: area::BarrierMaterial::Brick, colour: None });
    for (m, f, h, b, gate) in [(F::Wood, None, 1.8, None, false), (F::Wood, Some(B::Picket), 1.0, None, true), (F::Wood, Some(B::Panel), 1.8, None, false), (F::Wood, Some(B::Rail), 1.2, None, false), (F::Wood, Some(B::Slat), 1.6, None, false), (F::ChainLink, None, 1.5, None, false), (F::Metal, None, 1.2, None, true), (F::Metal, Some(B::Rail), 1.1, None, false), (F::Metal, Some(B::Panel), 1.6, None, false), (F::Brick, None, 1.2, None, true), (F::Stone, None, 1.0, None, false), (F::Hedge, None, 1.4, None, false), (F::Metal, None, 1.4, base, false), (F::Wood, None, 1.8, None, true)] {
        l.fence(m, f, h, b, gate);
    }
    use BuildingKind as K;
    use RoofShape as R;
    use WallKind as W;
    let local: &[(&str, BuildingKind, f32, f32, f32, WallKind, RoofShape, u16, bool)] = match country {
        "US" => &[("HouseVictorian", K::House, 9.0, 11.0, 6.6, W::Wood, R::Gabled, 1895, false), ("HouseRow", K::Terrace, 7.0, 12.0, 10.4, W::Brick, R::Flat, 1885, false), ("HouseCraftsman", K::House, 10.0, 10.0, 3.4, W::Wood, R::Gabled, 1922, false), ("HouseColonial", K::House, 13.0, 9.0, 5.9, W::Wood, R::Gabled, 1986, false), ("HouseRanch", K::House, 16.0, 9.0, 3.1, W::Brick, R::Hipped, 1960, false), ("HouseMasonryFlats", K::Apartments, 14.0, 16.0, 10.2, W::Brick, R::Flat, 1915, false)],
        "GB" => &[("HouseSemi", K::House, 8.0, 9.0, 5.6, W::Brick, R::Hipped, 1934, true), ("HouseTerraceRow", K::Terrace, 5.4, 9.0, 5.9, W::Brick, R::Gabled, 1892, false), ("HouseBungalow", K::House, 11.0, 8.0, 2.7, W::Brick, R::Hipped, 1965, true), ("HouseRendered", K::House, 8.0, 8.0, 5.4, W::Plaster, R::Gabled, 1955, true), ("HouseEstate", K::House, 9.0, 8.0, 5.3, W::Brick, R::Gabled, 2004, true), ("HouseStoneVilla", K::House, 10.0, 9.0, 6.2, W::Stone, R::Gabled, 1880, false)],
        "NL" => &[("HouseRijtjes", K::Terrace, 6.0, 9.0, 5.6, W::Brick, R::Gabled, 1932, true), ("HouseGallery", K::Apartments, 26.0, 11.0, 14.0, W::Brick, R::Flat, 1968, false), ("HouseCube", K::House, 9.0, 9.0, 6.2, W::Brick, R::Flat, 2010, false)],
        "FR" => &[("HousePavillon", K::House, 9.0, 8.0, 5.8, W::Stone, R::Hipped, 1928, true), ("HouseImmeuble", K::Apartments, 18.0, 12.0, 17.5, W::Plaster, R::Flat, 1895, false), ("HouseCite", K::Apartments, 28.0, 11.0, 14.0, W::Concrete, R::Flat, 1968, false), ("HouseEnduit", K::House, 11.0, 8.0, 3.2, W::Plaster, R::Gabled, 1978, true)],
        _ => &[("HouseGruenderzeit", K::Apartments, 18.0, 13.0, 15.0, W::Plaster, R::Hipped, 1902, true), ("HouseVilla", K::House, 12.0, 11.0, 7.0, W::Plaster, R::Hipped, 1908, true), ("HouseBlock", K::Apartments, 28.0, 10.0, 9.0, W::Plaster, R::Gabled, 1955, true), ("HouseEinfamilien", K::House, 10.0, 9.0, 4.2, W::Plaster, R::Gabled, 1996, true)],
    };
    for &(n, k, w, d, h, wall, shape, year, tile) in local.iter().chain(&[
        ("HouseWoodGable", K::House, 11.0, 8.5, 5.8, W::Wood, R::Gabled, 1930, false),
        ("HouseModern", K::House, 12.0, 9.0, 6.2, W::Plaster, R::Flat, 2010, false),
        ("Shed", K::Shed, 3.0, 2.2, 2.2, W::Wood, R::Gabled, 1990, false),
        ("Garage", K::Garage, 6.0, 6.0, 2.6, W::Wood, R::Gabled, 1990, false),
        ("Shop", K::Shop, 14.0, 10.0, 4.5, W::Brick, R::Flat, 1930, false),
        ("School", K::School, 24.0, 14.0, 7.0, W::Brick, R::Flat, 1960, false),
        ("GreenhouseBig", K::Greenhouse, 5.0, 3.0, 2.4, W::Glass, R::Gabled, 1990, false),
    ]) {
        l.house(n, k, w, d, h, wall, shape, year, tile);
    }
    for (k, x, w, deep, h) in [(YardKind::Porch, 0.0, 3.6, 2.0, 0.6), (YardKind::Bay, -2.6, 2.4, 0.9, 2.7), (YardKind::Deck, 0.0, 5.0, 3.0, 0.45)] {
        l.house(&format!("{k:?}OnHouse"), K::House, 9.0, 7.0, 5.6, W::Brick, R::Gabled, 1962, false);
        let c = l.shows.last().expect("a house").at;
        l.map.yard_objects.push(YardObject { kind: k, outline: rect(c.x + x - w * 0.5, c.y - 3.5 - deep, c.x + x + w * 0.5, c.y - 3.5), height_m: h, colour: None, surface: None, source: Source::Osm });
    }
    use TreeGenus as G;
    for (n, g, p, h, r, low) in [("TreeOak", Some(G::Quercus), false, 13.0, 5.5, 2.4), ("TreeLinden", Some(G::Tilia), false, 15.0, 4.4, 2.4), ("TreeElm", Some(G::Zelkova), false, 13.0, 5.0, 2.6), ("TreeAsh", Some(G::Fraxinus), false, 14.0, 4.6, 3.0), ("TreeChestnut", Some(G::Aesculus), false, 15.0, 5.2, 2.2), ("TreeFruit", Some(G::Malus), false, 5.0, 2.4, 1.4), ("TreeGum", Some(G::Eucalyptus), false, 19.0, 5.0, 5.0), ("TreeOlive", Some(G::Olea), false, 6.0, 2.8, 1.5), ("TreeMesquite", Some(G::Prosopis), false, 6.0, 4.0, 1.4), ("TreeMaple", Some(G::Acer), false, 11.0, 4.2, 2.0), ("TreeBirch", Some(G::Betula), false, 12.0, 2.8, 2.4), ("TreePlane", Some(G::Platanus), false, 18.0, 6.5, 3.5), ("TreePine", Some(G::Pinus), false, 15.0, 3.6, 6.0), ("TreeCedar", Some(G::Cedrus), false, 16.0, 6.0, 2.0), ("TreeSpruce", Some(G::Picea), false, 14.0, 3.0, 1.2), ("TreeRedwood", Some(G::Sequoia), false, 28.0, 4.0, 4.0), ("TreeCypress", Some(G::Cupressus), false, 9.0, 1.1, 0.5), ("TreePoplar", Some(G::Populus), false, 16.0, 2.2, 1.6), ("TreeWillow", Some(G::Salix), false, 10.0, 4.6, 1.8), ("TreeCherry", Some(G::Prunus), false, 6.0, 2.8, 1.6), ("TreePalm", None, true, 12.0, 2.6, 8.0), ("TreeYoung", None, false, 4.0, 1.2, 1.5)] {
        l.tree(n, g, p, h, r, low);
    }
    let people = (0..6u32).map(|i| {
        let age = [30, 8, 70, 45, 16, 25][i as usize];
        let h = [1.75, 1.25, 1.65, 1.8, 1.7, 1.62][i as usize];
        (l.place(format!("Person{i}"), 0.6, h), format!("person:{}:{age}:{}", i * 7 + 3, (h * 100.0) as u32), h)
    }).collect();
    (l.map, l.shows, people)
}

pub fn run(mut settings: Settings) -> ExitCode {
    let out = settings.objects.clone().expect("--objects");
    std::fs::create_dir_all(&out).expect("the objects folder");
    let (mut map, mut shows, people) = gallery(&settings.map);
    if let Some(only) = &settings.animal {
        shows.retain(|e| only.split(',').any(|o| e.name.starts_with(o)));
    }
    map.build_index();
    settings.fixed_camera = Some((4.0, 4.0, 1.0));
    settings.animal = None;
    let mut app = App::new();
    app.add_plugins(crate::screen::plugins("Urban Life - objects", &settings));
    crate::sandbox::configure(&mut app, map, settings);
    app.insert_resource(Gallery { out, shows, people, shot: 0, since: 0.0, taken: false })
        .add_systems(Startup, people_in.after(crate::sandbox::spawn_world))
        .add_systems(PostUpdate, shoot.before(TransformSystems::Propagate));
    app.run();
    ExitCode::SUCCESS
}

fn people_in(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>, mut mats: ResMut<Assets<StandardMaterial>>, g: Res<Gallery>, registry: Res<ModelRegistry>) {
    let mut cx = SpawnCx { commands: &mut commands, meshes: &mut meshes, mats: &mut mats };
    for (p, id, h) in &g.people {
        if let Some(e) = registry.spawn(&mut cx, id, *h, Transform::from_translation(crate::geom::to_bevy(*p, 0.02)).with_rotation(Quat::from_rotation_y(std::f32::consts::PI)), id) {
            cx.commands.entity(e).insert(LocoIntent::default());
        }
    }
}

const VIEWS: [(&str, f32, f32); 2] = [("near", 155.0, 0.0), ("far", 190.0, 10.0)];

fn shoot(time: Res<Time<Real>>, mut g: ResMut<Gallery>, mut commands: Commands, mut cam: Query<(&mut Transform, &mut Projection), With<FollowCamera>>, mut exit: MessageWriter<AppExit>) {
    let Ok((mut t, mut lens)) = cam.single_mut() else { return };
    let Some(e) = g.shows.get(g.shot / VIEWS.len()) else {
        g.since += time.delta_secs();
        if g.since > 1.0 {
            exit.write(AppExit::Success);
        }
        return;
    };
    let (label, turn, far) = VIEWS[g.shot % VIEWS.len()];
    let span = e.wide.max(e.tall * 1.5) + 0.25;
    let dist = if far > 0.0 { far.max(span * 1.5) } else { span * 1.05 + 0.3 };
    let eye = if far > 0.0 { 0.6 } else if e.tall < 0.4 { (e.wide * 0.9).clamp(0.3, 1.6) } else { (e.tall * 0.5).clamp(0.35, 1.6) };
    let target = crate::geom::to_bevy(e.at, if far > 0.0 { e.tall * 0.45 } else { e.tall * 0.5 });
    let a = turn.to_radians();
    let from = crate::geom::to_bevy(Vec2::new(e.at.x + a.sin() * dist, e.at.y + a.cos() * dist), eye);
    *t = Transform::from_translation(from).looking_at(target, Vec3::Y);
    if let Projection::Perspective(p) = &mut *lens {
        p.fov = if far > 0.0 { 0.9 } else { 0.85 };
        p.near = 0.02;
    }
    g.since += time.delta_secs();
    if g.since > if g.shot == 0 { 6.0 } else { 0.35 } && !g.taken {
        let path = g.out.join(format!("{:03}_{}_{label}.png", g.shot / VIEWS.len(), g.shows[g.shot / VIEWS.len()].name));
        commands.spawn(Screenshot::primary_window()).observe(save_to_disk(path));
        g.taken = true;
    } else if g.taken {
        g.shot += 1;
        g.since = 0.0;
        g.taken = false;
    }
}
