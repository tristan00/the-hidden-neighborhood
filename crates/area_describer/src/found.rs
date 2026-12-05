use crate::authority::SourceKind;
use crate::build::{clip_line, clip_polygon, metres, tag, v2, Projection};
use crate::osm::{assemble_rings, Osm, Tags};
use area::{Barrier, Crossing, CrossingMarkings, Entrance, Fixture, FixtureKind, Ground, GroundKind, Kerb, KerbKind, Tree, Vec2, Watercourse, WatercourseKind, Wire, WireKind};

#[derive(Clone, Debug, Default)]
pub struct Found {
    pub title: String,
    pub source: SourceKind,
    pub ground: Vec<Ground>,
    pub barriers: Vec<Barrier>,
    pub trees: Vec<Tree>,
    pub fixtures: Vec<Fixture>,
    pub kerbs: Vec<Kerb>,
    pub wires: Vec<Wire>,
    pub watercourses: Vec<Watercourse>,
    pub entrances: Vec<Entrance>,
    pub buildings: Vec<BuildingFact>,
    pub streets: Vec<StreetFact>,
    pub features: Vec<area::Feature>,
    pub complete: Vec<FixtureKind>,
    pub street_surfaces: bool,
    pub public_trees: bool,
}

impl Found {
    pub fn counts(&self) -> String {
        let lists = [
            ("ground", self.ground.len()),
            ("barriers", self.barriers.len()),
            ("trees", self.trees.len()),
            ("fixtures", self.fixtures.len()),
            ("kerbs", self.kerbs.len()),
            ("watercourses", self.watercourses.len()),
            ("buildings", self.buildings.len()),
            ("streets", self.streets.len()),
            ("features", self.features.len()),
        ];
        let some: Vec<String> = lists.iter().filter(|l| l.1 > 0).map(|(k, n)| format!("{n} {k}")).collect();
        if some.is_empty() { "nothing in the square".into() } else { some.join(", ") }
    }
}

#[derive(Clone, Debug, Default)]
pub struct BuildingFact {
    pub at: Vec<Vec2>,
    pub kind: Option<area::BuildingKind>,
    pub height_m: Option<f32>,
    pub storeys: Option<f32>,
    pub year: Option<u16>,
    pub wall: Option<area::Wall>,
    pub roof: Option<area::RoofMaterial>,
    pub style: Option<area::HouseStyle>,
    pub units: Option<u16>,
    pub frame: Option<area::Frame>,
    pub basement: Option<bool>,
    pub solar: Option<bool>,
    pub garage: Option<area::GarageRecord>,
    pub purpose: Option<String>,
    pub part: Option<area::BuildingPart>,
}

#[derive(Clone, Debug, Default)]
pub struct StreetFact {
    pub line: Vec<Vec2>,
    pub width_m: Option<f32>,
    pub lanes: Option<u8>,
    pub speed_limit_kph: Option<u16>,
    pub name: Option<String>,
    pub aadt: Option<u32>,
    pub surface: Option<area::StreetSurface>,
    pub bridge: Option<bool>,
    pub cycle_lane_sides: Option<area::Sides>,
    pub oneway: Option<bool>,
    pub rail: bool,
    pub tram: bool,
}

fn is(t: &Tags, k: &str, vals: &[&str]) -> bool {
    tag(t, k).is_some_and(|v| vals.contains(&v))
}

fn yes_no(t: &Tags, k: &str) -> Option<bool> {
    match tag(t, k)? {
        "no" | "none" => Some(false),
        _ => Some(true),
    }
}

pub fn kerb_kind(t: &Tags) -> Option<KerbKind> {
    match tag(t, "kerb")? {
        "raised" | "regular" => Some(KerbKind::Raised),
        "lowered" | "rolled" => Some(KerbKind::Lowered),
        "flush" | "no" => Some(KerbKind::Flush),
        _ => None,
    }
}

fn crossing(t: &Tags) -> (FixtureKind, Crossing) {
    let kind = tag(t, "crossing").unwrap_or("");
    let markings = match tag(t, "crossing:markings").or_else(|| tag(t, "crossing_ref")).unwrap_or("") {
        "no" => None,
        "zebra" | "zebra:bicolour" | "zebra:double" | "zebra:paired" | "tiger" => Some(CrossingMarkings::Zebra),
        "ladder" | "ladder:skewed" | "ladder:paired" => Some(CrossingMarkings::Ladder),
        "lines" | "lines:paired" | "dashes" | "lines:rb23" => Some(CrossingMarkings::Lines),
        "dots" => Some(CrossingMarkings::Dots),
        "" if kind == "zebra" => Some(CrossingMarkings::Zebra),
        "" if !matches!(kind, "marked" | "uncontrolled" | "traffic_signals") => None,
        _ => Some(CrossingMarkings::Marked),
    };
    let out = Crossing {
        markings,
        signals: yes_no(t, "crossing:signals").or((kind == "traffic_signals").then_some(true)),
        island: yes_no(t, "crossing:island"),
        tactile: yes_no(t, "tactile_paving"),
        raised: tag(t, "traffic_calming").map(|v| v == "table"),
        kerb: kerb_kind(t),
    };
    (if markings.is_some() { FixtureKind::Crossing } else { FixtureKind::UnmarkedCrossing }, out)
}

fn amenity(v: &str, t: &Tags) -> Option<FixtureKind> {
    use FixtureKind::*;
    Some(match v {
        "bench" | "lounger" => Bench,
        "waste_basket" | "waste_disposal" => WasteBin,
        "recycling" if tag(t, "recycling_type") != Some("centre") => Recycling,
        "grit_bin" => GritBin,
        "post_box" => PostBox,
        "telephone" => PhoneBox,
        "bicycle_parking" => CycleStand,
        "charging_station" => ChargingPoint,
        "vending_machine" if is(t, "vending", &["parking_tickets", "public_transport_tickets"]) => TicketMachine,
        "vending_machine" => VendingMachine,
        "parking_meter" => ParkingMeter,
        "drinking_water" | "water_point" => DrinkingFountain,
        "fountain" => Fountain,
        "shelter" => Shelter,
        "toilets" if !t.contains_key("building") => Toilets,
        "clock" => Pole,
        _ => return None,
    })
}

fn fixture(t: &Tags) -> Option<(FixtureKind, Option<String>)> {
    use FixtureKind::*;
    let own = |k: &str| tag(t, k).map(str::to_string);
    Some(match (tag(t, "highway"), tag(t, "barrier"), tag(t, "amenity")) {
        (Some("stop"), _, _) => (StopSign, None),
        (Some("give_way"), _, _) => (GiveWay, None),
        (Some("traffic_signals"), _, _) => (TrafficSignals, None),
        (Some("street_lamp"), _, _) => (StreetLight, own("lamp_type").or_else(|| own("lamp_mount"))),
        (Some("bus_stop"), _, _) => (BusStop, None),
        (Some("turning_circle" | "turning_loop"), _, _) => (TurningCircle, None),
        (Some("mini_roundabout"), _, _) => (MiniRoundabout, None),
        (Some("speed_camera"), _, _) => (Camera, None),
        (_, Some("bollard" | "block"), _) => (Bollard, own("bollard")),
        (_, Some("gate" | "swing_gate" | "wicket_gate" | "kissing_gate" | "hampshire_gate" | "sliding_gate" | "full-height_turnstile" | "turnstile" | "stile" | "entrance"), _) => (Gate, own("barrier")),
        (_, Some("lift_gate"), _) => (LiftGate, None),
        (_, Some("cycle_barrier" | "motorcycle_barrier" | "bus_trap" | "horse_stile"), _) => (CycleBarrier, own("barrier")),
        (_, _, Some(v)) if amenity(v, t).is_some() => (amenity(v, t)?, (v == "waste_disposal").then(|| "container".into())),
        _ if tag(t, "traffic_calming").is_some_and(|v| v != "yes") => (TrafficCalming, own("traffic_calming")),
        _ if is(t, "railway", &["tram_stop"]) => (TramStop, None),
        _ if is(t, "leisure", &["picnic_table"]) => (PicnicTable, None),
        _ if is(t, "leisure", &["fitness_station"]) => (FitnessEquipment, own("fitness_station")),
        _ if is(t, "leisure", &["bleachers"]) => (Bench, Some("bleachers".into())),
        _ if t.contains_key("playground") && !is(t, "leisure", &["playground"]) => (PlayEquipment, own("playground")),
        _ if is(t, "tourism", &["artwork"]) => (Artwork, own("artwork_type")),
        _ if is(t, "tourism", &["information"]) && !is(t, "information", &["office", "visitor_centre"]) => (InformationBoard, own("information")),
        _ if is(t, "historic", &["memorial", "monument", "wayside_cross"]) => (Memorial, own("memorial")),
        _ if is(t, "power", &["pole"]) => (UtilityPole, None),
        _ if is(t, "power", &["tower"]) => (Mast, None),
        _ if is(t, "power", &["transformer", "substation"]) => (Transformer, None),
        _ if is(t, "power", &["cabinet"]) => (Cabinet, Some("power".into())),
        _ if tag(t, "advertising").is_some_and(|v| !matches!(v, "no" | "none")) => (Billboard, own("advertising")),
        _ if is(t, "emergency", &["fire_hydrant"]) => (Hydrant, own("fire_hydrant:type")),
        _ if is(t, "emergency", &["defibrillator"]) => (Defibrillator, None),
        _ => match tag(t, "man_made")? {
            "flagpole" => (Flagpole, None),
            "mast" | "antenna" => (Mast, own("tower:type")),
            "street_cabinet" => (Cabinet, own("street_cabinet")),
            "utility_box" => (Cabinet, Some("utility_box".into())),
            "surveillance" => (Camera, None),
            "charge_point" => (ChargingPoint, None),
            "utility_pole" => (UtilityPole, None),
            "manhole" => (Manhole, own("manhole")),
            "planter" => (Planter, None),
            "water_tap" => (DrinkingFountain, None),
            _ => return None,
        },
    })
}

fn fixture_at(t: &Tags, p: Vec2) -> Option<Fixture> {
    let mut f = Fixture::at(FixtureKind::Crossing, p);
    let number = |k: &str| tag(t, k).and_then(|s| s.parse::<f32>().ok()).filter(|d| d.is_finite());
    f.direction_deg = number("direction").or_else(|| number("camera:direction")).map(|d| d.rem_euclid(360.0));
    f.height_m = tag(t, "height").and_then(metres).filter(|h| *h < 100.0).map(|h| h as f32);
    if is(t, "highway", &["crossing"]) {
        let (kind, c) = crossing(t);
        f.kind = kind;
        f.crossing = Some(c);
    } else if let Some((kind, speed)) = crate::observations::speed_sign(t) {
        f.kind = kind;
        f.speed_limit_kph = Some(speed);
    } else if let Some((kind, model)) = fixture(t) {
        f.kind = kind;
        f.model = if kind == FixtureKind::TurningCircle { tag(t, "diameter").map(str::to_string) } else { model };
        f.text = tag(t, "name").filter(|_| matches!(kind, FixtureKind::BusStop | FixtureKind::TramStop | FixtureKind::Memorial | FixtureKind::Artwork | FixtureKind::Billboard)).map(str::to_string);
    } else if let Some(code) = tag(t, "traffic_sign").filter(|v| !matches!(*v, "no" | "none" | "city_limit")) {
        f.kind = FixtureKind::TrafficSign;
        f.text = (code != "yes").then(|| code.to_string());
    } else if (is(t, "barrier", &["kerb"]) || t.contains_key("kerb")) && matches!(kerb_kind(t), Some(KerbKind::Lowered | KerbKind::Flush)) {
        f.kind = FixtureKind::KerbRamp;
    } else {
        return None;
    }
    Some(f)
}

pub fn clip_ring(ring: &[(f64, f64)], size: f64) -> Option<Vec<Vec2>> {
    let c: Vec<Vec2> = clip_polygon(ring, size).into_iter().map(v2).collect();
    (c.len() >= 3 && area::geom::signed_area(&c).abs() >= 0.3).then_some(c)
}

pub fn clip_path(line: &[(f64, f64)], size: f64) -> Vec<Vec<Vec2>> {
    clip_line(line, size).into_iter().map(|p| p.into_iter().map(v2).collect::<Vec<Vec2>>()).filter(|p| area::geom::line_length(p) >= 0.3).collect()
}

fn watercourse(t: &Tags) -> Option<(WatercourseKind, bool)> {
    let kind = match tag(t, "waterway")? {
        "river" => WatercourseKind::River,
        "canal" => WatercourseKind::Canal,
        "stream" | "tidal_channel" => WatercourseKind::Stream,
        "ditch" | "drain" => WatercourseKind::Ditch,
        _ => return None,
    };
    Some((kind, is(t, "tunnel", &["yes", "culvert"]) || is(t, "covered", &["yes"])))
}

fn overhead(t: &Tags) -> Option<WireKind> {
    if is(t, "location", &["underground", "underwater"]) {
        None
    } else if is(t, "power", &["line", "minor_line"]) {
        Some(WireKind::Power)
    } else if is(t, "communication", &["line"]) || is(t, "telecom", &["line"]) {
        Some(WireKind::Telephone)
    } else {
        None
    }
}

pub fn osm(osm: &Osm, proj: &Projection) -> Found {
    let mut out = Found { source: SourceKind::Osm, ..Default::default() };
    let size = proj.size as f32;
    let inside = |p: &Vec2| p.x >= 0.0 && p.y >= 0.0 && p.x <= size && p.y <= size;
    for n in &osm.nodes {
        let p = v2(proj.project(n.pos));
        if !inside(&p) {
            continue;
        }
        out.fixtures.extend(fixture_at(&n.tags, p));
        if is(&n.tags, "highway", &["bus_stop"]) || is(&n.tags, "railway", &["tram_stop"]) {
            if is(&n.tags, "shelter", &["yes"]) {
                out.fixtures.push(Fixture::at(FixtureKind::Shelter, p));
            }
            if is(&n.tags, "bench", &["yes"]) {
                out.fixtures.push(Fixture::at(FixtureKind::Bench, p));
            }
            if is(&n.tags, "bin", &["yes"]) {
                out.fixtures.push(Fixture::at(FixtureKind::WasteBin, p));
            }
        }
        if let Some(kind) = tag(&n.tags, "entrance").filter(|k| !matches!(*k, "no" | "emergency" | "exit")) {
            out.entrances.push(Entrance { position: p, main: matches!(kind, "main" | "shop") });
        }
        solar(&n.tags, &[p], &mut out);
    }
    for w in osm.ways.iter().filter(|w| w.geom.len() >= 2) {
        let line: Vec<(f64, f64)> = w.geom.iter().map(|&p| proj.project(p)).collect();
        let t = &w.tags;
        let ring = (line.len() >= 4 && line.first() == line.last()).then(|| clip_ring(&line[..line.len() - 1], proj.size)).flatten();
        if is(t, "barrier", &["kerb"]) {
            out.kerbs.extend(clip_path(&line, proj.size).into_iter().map(|line| Kerb { line, kind: kerb_kind(t) }));
        } else if let Some((kind, culvert)) = watercourse(t) {
            let width_m = tag(t, "width").and_then(metres).map(|v| v as f32);
            let name = tag(t, "name").map(str::to_string);
            out.watercourses.extend(clip_path(&line, proj.size).into_iter().map(|line| Watercourse { kind, line, culvert, width_m, name: name.clone() }));
        } else if let Some(kind) = overhead(t) {
            out.wires.extend(clip_path(&line, proj.size).into_iter().map(|line| Wire { kind, line }));
        } else if is(t, "footway", &["crossing"]) || is(t, "cycleway", &["crossing"]) {
            for piece in clip_path(&line, proj.size) {
                let p = area::geom::polyline_at(&piece, area::geom::line_length(&piece) * 0.5);
                if inside(&p) {
                    let (kind, c) = crossing(t);
                    let mut f = Fixture::at(kind, p);
                    f.crossing = Some(c);
                    out.fixtures.push(f);
                }
            }
        } else if !t.contains_key("highway") && !t.contains_key("building") && (ring.is_none() || crate::build::classify_ground(t).is_none()) {
            let middle = match &ring {
                Some(r) => Some(area::geom::centroid(r)),
                None => clip_path(&line, proj.size).first().map(|p| p[p.len() / 2]),
            };
            out.fixtures.extend(middle.filter(|p| inside(p)).and_then(|p| fixture_at(t, p)));
        }
        if let Some(r) = &ring {
            canopy(t, r, &mut out);
            if is(t, "amenity", &["parking"])
                && !is(t, "parking", &["underground", "multi-storey", "rooftop"])
                && is(t, "lit", &["yes", "24/7", "automatic", "limited", "sunset-sunrise"])
            {
                let c = area::geom::centroid(r);
                if inside(&c) {
                    out.fixtures.push(Fixture::at(FixtureKind::StreetLight, c));
                }
            }
            solar(t, r, &mut out);
            part(t, r, &mut out);
        }
    }
    for r in &osm.relations {
        for ring in assemble_rings(&r.outers) {
            let ring: Vec<_> = ring.iter().map(|&p| proj.project(p)).collect();
            if let Some(ring) = clip_ring(&ring, proj.size) {
                canopy(&r.tags, &ring, &mut out);
                part(&r.tags, &ring, &mut out);
            }
        }
    }
    out
}

fn canopy(t: &Tags, ring: &[Vec2], out: &mut Found) {
    let is_canopy = is(t, "building", &["roof"])
        || (is(t, "covered", &["yes"]) && !t.contains_key("building") && !t.contains_key("highway") && !t.contains_key("waterway"));
    if is_canopy {
        out.features.push(area::Feature {
            kind: area::FeatureKind::Canopy,
            outline: ring.to_vec(),
            height_m: tag(t, "height").and_then(metres).filter(|h| *h < 40.0).map(|h| h as f32),
            colour: tag(t, "roof:colour").or_else(|| tag(t, "colour")).and_then(crate::observations::colour),
            surface: None,
        });
    }
}

fn solar(t: &Tags, at: &[Vec2], out: &mut Found) {
    if is(t, "power", &["generator"]) && is(t, "generator:source", &["solar"]) {
        out.buildings.push(BuildingFact { at: at.to_vec(), solar: Some(true), ..Default::default() });
    }
}

fn part(t: &Tags, ring: &[Vec2], out: &mut Found) {
    if t.contains_key("building") && !is(t, "building", &["no", "roof"]) {
        let number = |k: &str| tag(t, k).and_then(|v| v.parse::<f32>().ok());
        let units = number("building:flats").filter(|n| *n >= 1.0).map(|n| n as u16);
        let basement = number("building:levels:underground").map(|n| n > 0.0);
        let storeys = (tag(t, "house") == Some("bungalow") || tag(t, "building") == Some("bungalow")).then_some(1.0);
        if units.is_some() || basement.is_some() || storeys.is_some() {
            out.buildings.push(BuildingFact { at: ring.to_vec(), units, basement, storeys, ..Default::default() });
        }
    }
    if !t.contains_key("building:part") || is(t, "building:part", &["no"]) {
        return;
    }
    let mut b = crate::scene::Building::new(crate::scene::BuildingKind::Other, ring.to_vec(), 0.0);
    crate::build::osm_roof(t, &mut b);
    let number = |k: &str| tag(t, k).and_then(metres).map(|v| v as f32);
    let base_m = number("min_height").or_else(|| tag(t, "building:min_level").and_then(|v| v.parse::<f32>().ok()).filter(|v| *v > 0.0).map(|v| v * 3.0));
    let wall = crate::build::tagged_wall(t);
    let wall_colour = tag(t, "building:colour").or_else(|| tag(t, "building:color")).and_then(crate::observations::colour);
    let part = area::BuildingPart { outline: ring.to_vec(), storeys: b.observed_storeys.value, base_m, top_m: number("height"), roof: crate::export::roof(&b).0, wall, wall_colour };
    out.buildings.push(BuildingFact { at: ring.to_vec(), part: Some(part), ..Default::default() });
}

pub fn describe_ground(g: &mut Ground, t: &Tags) {
    g.surface = tag(t, "surface").and_then(crate::observations::surface);
    g.sport = tag(t, "sport").map(|v| v.split(';').next().unwrap_or(v).to_string());
    g.name = tag(t, "name").map(str::to_string);
    g.capacity = tag(t, "capacity").and_then(|v| v.parse().ok()).or((tag(t, "amenity") == Some("parking_space")).then_some(1));
    g.leaf_type = match tag(t, "leaf_type") {
        Some("broadleaved") => Some(area::LeafType::Broadleaved),
        Some("needleleaved") => Some(area::LeafType::Needleleaved),
        _ => None,
    };
    if g.kind == GroundKind::Pitch && g.sport.is_none() {
        g.sport = is(t, "leisure", &["track"]).then(|| "athletics".into());
    }
}
