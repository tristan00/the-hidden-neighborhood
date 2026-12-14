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
    let mut door_why: BTreeMap<&str, usize> = BTreeMap::new();

    // homes: the door's part is the kerb's; a yard cell is in it too
    let (mut doors, mut yards) = (Count::new(), Count::new());
    let mut yard_cells = [0usize; 2];
    for (hi, h) in layer.homes.iter().enumerate() {
        if h.unit > 0 {
            continue;
        }
        let door = part_at(h.door);
        let kerb = part_at(h.kerb);
        let why = match (door, kerb) {
            _ if g.f.at(h.door).is_none() => "door beyond the map's edge",
            (None, _) => "no standing room at the door",
            (_, None) => "no standing room at the kerb",
            (Some(a), Some(b)) if a != b => "door and kerb on separate ground",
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
        things.test(!inside || t.from.starts_with("building:") || t.home.is_some(), || format!("thing {ti} ({}) from {}", t.kind, t.from));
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
    let mut den_json = serde_json::Map::new();
    for (s, c) in &dens {
        den_json.insert(s.clone(), c.json(n));
    }
    Ok(json!({
        "front_doors": doors.json(n),
        "front_doors_failed_by": door_why,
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
    println!("{}", serde_json::to_string_pretty(&v)?);
    Ok(())
}
