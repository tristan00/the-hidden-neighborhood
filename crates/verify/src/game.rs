//! The game check: what a game layer must hold, read from map.json and game.json. The walk grid
//! and the route graph's reach are made again from the map with the game crate's own code, so the
//! check finds a layer that does not match its map or was edited by hand, and counts what the
//! map itself leaves unreachable; it is not an independent model of walking. Counted:
//! - every home's front door reachable on foot from its kerb (the person body, public ground and
//!   its own lot), and its yard from the front door or through the house by its back door;
//! - every den reachable for its species from the largest piece of ground the species reaches
//!   (the grid plus route links its body can use: climbs, branches, roof jumps, drains);
//! - cars on drivable ground or in a garage; things not inside buildings unless they belong to one;
//! - references resolve, the layer's map hash matches the map, and building the layer again from
//!   the map gives the same bytes.
//! Writes `game_check.json` beside the layer. Values: `defs/game_check.toml`.

use anyhow::{Context, Result};
use game::grid::pass::Walker;
use game::grid::Grid;
use game::route::reach::Reach;
use game::wildlife::dens::{access_of, Access};
use map::game::GameLayer;
use map::ledger::Ledger;
use map::schema::Map;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    /// failures named per check
    examples: usize,
    /// walk classes (defs/game/grid.toml) that are lawn and planting, measured on routes
    lawn_classes: Vec<String>,
    draw: Draw,
}

/// what a route crosses: metres on lawn, through buildings and off drivable ground, and barriers
/// crossed where no gate is
#[derive(Default)]
struct Crossed {
    lawn: f64,
    building: f64,
    off_drive: f64,
    barriers: usize,
}

fn measure(g: &Grid, lawn: &[String], line: &[map::schema::Pt], m: &mut Crossed) {
    let mut last: Option<(usize, f64)> = None;
    game::grid::raster::cells_on(&g.f, line, |k, s| {
        let ds = last.map(|(_, s0)| s - s0).unwrap_or(0.0);
        if lawn.iter().any(|c| c == g.class_name(k)) {
            m.lawn += ds;
        }
        if g.bld[k] != 0 && g.top[k] > 0.0 && !g.passage[k] {
            m.building += ds;
        }
        if !g.drive[k] {
            m.off_drive += ds;
        }
        if g.bar[k] != 0 && g.gate[k] == 0 && last.is_none_or(|(k0, _)| g.bar[k0] != g.bar[k]) {
            m.barriers += 1;
        }
        last = Some((k, s));
    });
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Draw {
    path: [u8; 3],
    door: [u8; 3],
    back_door: [u8; 3],
    kerb: [u8; 3],
    car: [u8; 3],
    den: [u8; 3],
    kingdom: [u8; 3],
    spawn: [u8; 3],
    dot_px: f64,
    line_px: f64,
    kingdom_px: f64,
}

/// the map's plan with the game layer over it: front paths, doors, back doors, kerb points, cars,
/// dens, kingdom borders and the spawn point
fn draw(map: &Map, layer: &GameLayer, d: &Draw, out: &Path) -> Result<()> {
    crate::plan::render(map, out, None, None)?;
    let mut img = image::open(out)?.to_rgb8();
    let half = map.meta.half_size;
    let k = img.width() as f64 / (2.0 * half);
    let px = |q: map::schema::Pt| ((q[0] + half) * k, (half - q[1]) * k);
    let dot = |img: &mut image::RgbImage, q: (f64, f64), r: f64, c: [u8; 3]| {
        let (w, h) = (img.width() as i64, img.height() as i64);
        for y in (q.1 - r).floor() as i64..=(q.1 + r).ceil() as i64 {
            for x in (q.0 - r).floor() as i64..=(q.0 + r).ceil() as i64 {
                if x >= 0 && y >= 0 && x < w && y < h && (x as f64 + 0.5 - q.0).hypot(y as f64 + 0.5 - q.1) <= r {
                    img.put_pixel(x as u32, y as u32, image::Rgb(c));
                }
            }
        }
    };
    let line = |img: &mut image::RgbImage, l: &[map::schema::Pt], c: [u8; 3], wpx: f64| {
        for s in l.windows(2) {
            let (a, b) = (px(s[0]), px(s[1]));
            let n = (a.0 - b.0).hypot(a.1 - b.1).ceil().max(1.0) as usize;
            for i in 0..=n {
                let t = i as f64 / n as f64;
                dot(img, (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t), wpx * 0.5, c);
            }
        }
    };
    for kg in &layer.kingdoms {
        for r in &kg.rings {
            line(&mut img, r, d.kingdom, d.kingdom_px);
        }
    }
    for h in layer.homes.iter().filter(|h| h.unit == 0) {
        line(&mut img, &h.path, d.path, d.line_px);
    }
    let dot2 = |img: &mut image::RgbImage, q: map::schema::Pt, c: [u8; 3]| dot(img, px(q), d.dot_px, c);
    for h in layer.homes.iter().filter(|h| h.unit == 0) {
        dot2(&mut img, h.kerb, d.kerb);
        dot2(&mut img, h.door, d.door);
        if let Some(b) = h.back_door {
            dot2(&mut img, b, d.back_door);
        }
    }
    for c in &layer.cars {
        dot2(&mut img, c.p, d.car);
    }
    for dn in &layer.dens {
        dot2(&mut img, dn.p, d.den);
    }
    dot2(&mut img, layer.plan.spawn, d.spawn);
    img.save(out)?;
    Ok(())
}

struct Count {
    tested: usize,
    failed: Vec<String>,
}

impl Count {
    fn new() -> Count {
        Count { tested: 0, failed: vec![] }
    }
    fn test(&mut self, ok: bool, what: impl FnOnce() -> String) {
        self.tested += 1;
        if !ok {
            self.failed.push(what());
        }
    }
    fn json(&self, n: usize) -> Value {
        json!({"tested": self.tested, "failed": self.failed.len(), "examples": self.failed.iter().take(n).collect::<Vec<_>>()})
    }
}

/// the largest set of a reach by standable cells
fn main_set(r: &mut Reach, cells: usize) -> (Option<usize>, usize, usize) {
    let mut size: BTreeMap<usize, usize> = BTreeMap::new();
    let mut standable = 0;
    for k in 0..cells {
        if let Some(s) = r.of_cell(k) {
            *size.entry(s).or_default() += 1;
            standable += 1;
        }
    }
    let best = size.iter().max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(a.0))).map(|(s, n)| (*s, *n));
    (best.map(|b| b.0), best.map(|b| b.1).unwrap_or(0), standable)
}

pub fn check(map: &Map, layer: &GameLayer, dir: &Path) -> Result<Value> {
    let d: Def = map::defs::load("game_check")?;
    let n = d.examples;
    let g = Grid::build(map)?;
    let private = game::access::private_lots(map)?;
    let bodies = game::body::all()?;
    let pd = game::path::pd()?;
    let person = bodies.get("person").context("the person body")?;
    let w = Walker::new(&g, person, map, &private);
    let parts = game::path::parts(&w);
    let part_at = |q| game::path::nearest(&w, q, pd.snap).map(|k| parts[k]);
    let mut part_size: BTreeMap<u32, usize> = BTreeMap::new();
    for p in parts.iter().filter(|p| **p != u32::MAX) {
        *part_size.entry(*p).or_default() += 1;
    }
    // the parts that hold some street (any carriageway cell): a door on none is in an enclosed court
    let on_street: std::collections::BTreeSet<u32> = parts.iter().enumerate().filter(|(k, p)| **p != u32::MAX && g.road[*k]).map(|x| *x.1).collect();
    let mut door_why: BTreeMap<&str, usize> = BTreeMap::new();
    let mut person_reach = Reach::new(&w, &layer.route, pd.snap);
    let mut through_building = 0;

    // homes: the door's part is the kerb's; a yard cell is in it too
    let (mut doors, mut yards) = (Count::new(), Count::new());
    let mut yard_cells = [0usize; 2];
    for (hi, h) in layer.homes.iter().enumerate() {
        if h.unit > 0 {
            continue;
        }
        let door = part_at(h.door);
        let kerb = part_at(h.kerb);
        // separate ground may still be joined through a building (its doors, rooms and stairs)
        let mut set = |q| game::path::nearest(&w, q, pd.snap).and_then(|k| person_reach.of_cell(k));
        let joined = door.is_some() && kerb.is_some() && set(h.door) == set(h.kerb);
        let why = match (door, kerb) {
            _ if g.f.at(h.door).is_none() => "door beyond the map's edge",
            (None, _) => "no standing room at the door",
            (_, None) => "no standing room at the kerb",
            (Some(a), Some(b)) if a != b && !joined && !on_street.contains(&a) => "door in an enclosed court (no mapped way to a street)",
            (Some(a), Some(b)) if a != b && !joined => "door and kerb on separate ground",
            (Some(a), Some(b)) if a != b => {
                through_building += 1;
                ""
            }
            _ => "",
        };
        if !why.is_empty() {
            *door_why.entry(why).or_default() += 1;
        }
        let size = |p: Option<u32>| p.and_then(|p| part_size.get(&p)).copied().unwrap_or(0);
        doors.test(why.is_empty(), || format!("home {hi} (building {}): {why}; door {:?} on {} cells, kerb {:?} on {}", h.building, h.door, size(door), h.kerb, size(kerb)));
        if h.garden.is_empty() {
            continue;
        }
        let mut cells = vec![];
        for r in &h.garden {
            game::grid::raster::cells_in(&g.f, std::slice::from_ref(r), |k| cells.push(k));
        }
        let standing: Vec<usize> = cells.into_iter().filter(|k| parts[*k] != u32::MAX).collect();
        if standing.is_empty() {
            continue;
        }
        // through the house: the front door's ground, or the back door's
        let back = h.back_door.and_then(|q| part_at(q));
        let reached = standing.iter().filter(|k| Some(parts[**k]) == door || (back.is_some() && Some(parts[**k]) == back)).count();
        yard_cells[0] += reached;
        yard_cells[1] += standing.len();
        yards.test(reached > 0, || format!("home {hi} (building {}): none of {} yard cells reached from the door", h.building, standing.len()));
    }

    // open ground: the person's largest piece, and what share of standing room it holds
    let person_main = part_size.values().copied().max().unwrap_or(0);
    let person_standable: usize = part_size.values().sum();
    let gardens: Vec<Vec<usize>> = layer
        .homes
        .iter()
        .filter(|h| h.unit == 0 && !h.garden.is_empty())
        .map(|h| {
            let mut v = vec![];
            for r in &h.garden {
                game::grid::raster::cells_in(&g.f, std::slice::from_ref(r), |k| v.push(k));
            }
            v
        })
        .collect();
    let mut garden_by_animal = vec![false; gardens.len()];

    // dens: each in its species' largest reach set
    let wd = game::wildlife::wd()?;
    let mut dens: BTreeMap<String, Count> = BTreeMap::new();
    let mut ground: BTreeMap<String, Value> = BTreeMap::new();
    for sp in layer.species.iter().filter(|s| s.present) {
        let Some(b) = bodies.get(&sp.species) else { continue };
        let sw = Walker::new(&g, b, map, &private);
        let mut reach = Reach::new(&sw, &layer.route, pd.snap);
        let (main, main_cells, standable) = main_set(&mut reach, g.f.len());
        ground.insert(sp.species.clone(), json!({"standable_cells": standable, "largest_set_cells": main_cells}));
        for (gi, cells) in gardens.iter().enumerate() {
            if !garden_by_animal[gi] && cells.iter().any(|k| main.is_some() && reach.of_cell(*k) == main) {
                garden_by_animal[gi] = true;
            }
        }
        let c = dens.entry(sp.species.clone()).or_insert_with(Count::new);
        for (di, dn) in layer.dens.iter().enumerate().filter(|(_, dn)| dn.species == sp.species) {
            let Some(kd) = wd.kind.get(&dn.kind) else {
                c.test(false, || format!("den {di}: kind {} not in defs/game/wildlife.toml", dn.kind));
                continue;
            };
            let set = match access_of(dn, map, &layer.route, kd, g.f.cell) {
                Access::Node(i) => Some(reach.of_node(i)),
                Access::Ground(q) => game::path::nearest(&sw, q, pd.snap).and_then(|k| reach.of_cell(k)),
            };
            c.test(set.is_some() && set == main, || format!("den {di} ({}, {})", dn.kind, dn.from));
        }
    }

    // cars and things
    let mut cars = Count::new();
    for (ci, car) in layer.cars.iter().enumerate() {
        let ok = g.f.at(car.p).is_some_and(|k| g.drive[k] || g.road[k] || g.bld[k] != 0 || car.spot == "stand");
        cars.test(ok, || format!("car {ci} ({}) at {:?}", car.spot, car.p));
    }
    let mut things = Count::new();
    for (ti, t) in layer.things.iter().enumerate() {
        let inside = g.f.at(t.p).is_some_and(|k| g.bld[k] != 0 && g.top[k] as f64 > person.step);
        things.test(!inside || t.from.starts_with("building:") || t.from.starts_with("interior:") || t.home.is_some(), || format!("thing {ti} ({}) from {}", t.kind, t.from));
    }

    // references and determinism
    let mut refs = Count::new();
    for (hi, h) in layer.homes.iter().enumerate() {
        refs.test(h.building < map.buildings.len() && h.lot.is_none_or(|l| l < map.lots.len()), || format!("home {hi}"));
    }
    for (ai, a) in layer.animals.iter().enumerate() {
        refs.test(a.core < layer.dens.len() && a.dens.iter().all(|x| *x < layer.dens.len()) && a.kingdom.is_none_or(|k| k < layer.kingdoms.len()), || format!("animal {ai}"));
    }
    for (ci, c) in layer.cars.iter().enumerate() {
        refs.test(c.home.is_none_or(|h| h < layer.homes.len()), || format!("car {ci}"));
    }
    let id = game::map_id(map)?;
    let again = game::build(map, &mut Ledger::default())?;
    // compared as written (the game crate reads floats back exactly: serde_json float_roundtrip)
    let (built, written) = (serde_json::to_vec(&again)?, std::fs::read(dir.join("game.json"))?);
    let same = built == written;
    let (a, b): (Value, Value) = (serde_json::from_slice(&built)?, serde_json::from_slice(&written)?);
    let differ: Vec<String> = a.as_object().into_iter().flatten().filter(|(k, v)| b.get(k.as_str()) != Some(v)).map(|(k, _)| k.clone()).collect();

    // what the households came to
    let mut sizes: BTreeMap<usize, usize> = BTreeMap::new();
    let mut people = 0;
    for h in &layer.homes {
        let s = h.residents.iter().filter(|r| r.role != "dog" && r.role != "cat").count();
        people += s;
        *sizes.entry(s).or_default() += 1;
    }
    let census = game::households::census(map)?;
    let all: Vec<&map::game::Resident> = layer.homes.iter().flat_map(|h| h.residents.iter()).collect();
    let share = |n: usize, of: usize| if of == 0 { 0.0 } else { n as f64 / of as f64 };
    let humans = all.iter().filter(|r| r.role != "dog" && r.role != "cat").count();
    let households = layer.homes.iter().filter(|h| !h.residents.is_empty()).count();
    let against = json!({
        "children": [share(all.iter().filter(|r| r.role == "child").count(), humans), census.as_ref().map(|k| k.children)],
        "seniors": [share(all.iter().filter(|r| r.role == "senior").count(), humans), census.as_ref().map(|k| k.seniors)],
        "dogs": [share(layer.homes.iter().filter(|h| h.residents.iter().any(|r| r.role == "dog")).count(), households), census.as_ref().map(|k| k.dogs)],
        "cats": [share(layer.homes.iter().filter(|h| h.residents.iter().any(|r| r.role == "cat")).count(), households), census.as_ref().map(|k| k.cats)],
        "no_car": [share(layer.homes.iter().filter(|h| !h.residents.is_empty() && h.cars == 0).count(), households), census.as_ref().map(|k| k.cars[0])],
    });
    let mut den_json = serde_json::Map::new();
    for (s, c) in &dens {
        den_json.insert(s.clone(), c.json(n));
    }
    // the routes: front paths (door to kerb) and cars' drives out (GAM112)
    let (mut walk, mut drive) = (Crossed::default(), Crossed::default());
    for h in layer.homes.iter().filter(|h| h.unit == 0) {
        measure(&g, &d.lawn_classes, &h.path, &mut walk);
    }
    for c in &layer.cars {
        measure(&g, &d.lawn_classes, &c.out, &mut drive);
    }
    // to the decimetre
    let dm = |x: f64| map::units::round_dp(x, 1);
    Ok(json!({
        "front_paths_m_on_lawn": dm(walk.lawn),
        "front_paths_m_through_buildings": dm(walk.building),
        "front_paths_barriers_crossed_not_at_a_gate": walk.barriers,
        "car_drives_out_m_off_drivable": dm(drive.off_drive),
        "car_drives_out_barriers_crossed_not_at_a_gate": drive.barriers,
        "front_doors": doors.json(n),
        "front_doors_failed_by": door_why,
        "front_doors_reached_through_a_building": through_building,
        "yards": yards.json(n),
        "yard_cells_reached": yard_cells[0],
        "yard_cells": yard_cells[1],
        "dens": den_json,
        "species_ground": ground,
        "cars_on_drivable": cars.json(n),
        "things_not_in_walls": things.json(n),
        "references": refs.json(n),
        "map_hash_matches": id == layer.map,
        "rebuilt_identical": same,
        "rebuilt_differs_in": differ,
        "homes": layer.homes.len(),
        "people": people,
        "household_sizes": sizes,
        "shares_drawn_and_census": against,
        "person_largest_ground_cells": person_main,
        "person_standable_cells": person_standable,
        "gardens_reached_by_an_animal": garden_by_animal.iter().filter(|x| **x).count(),
        "gardens": gardens.len(),
        "animals": layer.animals.len(),
        "kingdoms": layer.kingdoms.len(),
        "notes": layer.notes.len(),
    }))
}

pub fn run(dir: &Path) -> Result<()> {
    let map: Map = serde_json::from_slice(&std::fs::read(dir.join("map.json")).context("map.json")?)?;
    let layer: GameLayer = serde_json::from_slice(&std::fs::read(dir.join("game.json")).context("game.json")?)?;
    let v = check(&map, &layer, dir)?;
    std::fs::write(dir.join("game_check.json"), serde_json::to_vec_pretty(&v)?)?;
    let d: Def = map::defs::load("game_check")?;
    draw(&map, &layer, &d.draw, &dir.join("game_plan.png"))?;
    println!("{}", serde_json::to_string_pretty(&v)?);
    Ok(())
}
