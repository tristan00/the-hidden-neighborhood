//! Traversal fixtures (EVL-099): a synthetic sloped map in a local frame (defs/game/fixtures.toml)
//! with a drain under a wall, a hedge, garages, a tall tree, a bridge and an underpass, and what
//! each body gets past: the drain connects its inlet to its outfall, a small animal goes through
//! its pipe and a larger one is blocked, a hedge's base passes the one and not the other, a person
//! walks between garages 2.3 m apart, a squirrel climbs the tree and a badger does not, the bridge
//! deck is walkable, the underpass's portals are dry.

use game::body;
use game::grid::pass::{walk_clear, Walker};
use game::grid::Grid;
use game::route::{self, reach::{usable, Reach}};
use map::layers::{Link, Network, Node};
use map::schema::{Barrier, Building, Map, Street, Terrain, Tree, Tunnel};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Fx {
    half: f64,
    slope: f64,
    cell: f64,
    wall_x: f64,
    wall_height: f64,
    inlet: [f64; 2],
    outfall: [f64; 2],
    drain_depth: f64,
    narrow_bore: f64,
    wide_bore: f64,
    hedge_x: f64,
    hedge_height: f64,
    garage: [f64; 2],
    garage_gap: f64,
    garage_depth: f64,
    garage_height: f64,
    tree: [f64; 2],
    tree_height: f64,
    tree_crown: f64,
    tree_crown_base: f64,
    bridge_y: f64,
    underpass_y: f64,
    span: [f64; 2],
    underpass_width: f64,
    probe: f64,
}

fn fx() -> Fx {
    map::defs::init(&map::defs::test_root());
    map::defs::load("game/fixtures").unwrap()
}

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<Vec<[f64; 2]>> {
    vec![vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1], [x0, y0]]]
}

/// the fixture map, its drain of the given bore
fn course(f: &Fx, bore: f64) -> Map {
    let mut m = Map::default();
    m.meta.half_size = f.half;
    let n = (2.0 * f.half / f.cell).ceil() as usize + 1;
    // falling from west to east
    let z = (0..n * n).map(|i| ((-f.half + (i % n) as f64 * f.cell) * -f.slope) as f32).collect();
    m.terrain = Some(Terrain { cell: f.cell, x0: -f.half, y0: -f.half, nx: n, ny: n, z, ..Default::default() });
    let across = |x: f64| vec![[x, -f.half - f.cell], [x, f.half + f.cell]];
    m.barriers.push(Barrier { kind: "wall".into(), form: "wall".into(), line: across(f.wall_x), height: f.wall_height, ..Default::default() });
    m.barriers.push(Barrier { kind: "hedge".into(), form: "hedge".into(), line: across(f.hedge_x), height: f.hedge_height, ..Default::default() });
    m.networks.push(Network {
        kind: "storm_drain".into(),
        nodes: vec![Node { kind: "inlet".into(), p: f.inlet, z: f.drain_depth }, Node { kind: "outfall".into(), p: f.outfall, z: f.drain_depth }],
        links: vec![Link { a: 0, b: 1, size: bore }],
        ..Default::default()
    });
    let [g0, g1] = f.garage;
    let h = f.garage_gap / 2.0;
    for (y0, y1) in [(h, h + f.garage_depth), (-h - f.garage_depth, -h)] {
        m.buildings.push(Building { kind: "garage".into(), rings: rect(g0, y0, g1, y1), eave: f.garage_height, ridge: f.garage_height, ..Default::default() });
    }
    m.trees.push(Tree {
        p: f.tree,
        height: f.tree_height,
        crown: f.tree_crown,
        crown_base: f.tree_crown_base,
        leaf: String::new(),
        species: String::new(),
        genus: String::new(),
        leaf_cycle: String::new(),
        trunk: 0.0,
        form: String::new(),
        form_from: String::new(),
        profile: vec![],
        source: String::new(),
        inferred: false,
        filled_by: String::new(),
    });
    let [s0, s1] = f.span;
    m.streets.push(Street { class: "residential".into(), line: vec![[s0, f.bridge_y], [s1, f.bridge_y]], bridge: true, ..Default::default() });
    m.tunnels.push(Tunnel { kind: "road".into(), line: vec![[s0, f.underpass_y], [s1, f.underpass_y]], width: f.underpass_width, portal: [true, true], ..Default::default() });
    m
}

/// whether a body gets from one point to another, through the grid and the route links it can use
fn joined(m: &Map, who: &str, a: [f64; 2], b: [f64; 2]) -> bool {
    let bodies = body::all().unwrap();
    let g = Grid::build(m).unwrap();
    let r = route::build(m, &route::rd().unwrap());
    let private = vec![false; m.lots.len()];
    let w = Walker::new(&g, &bodies[who], m, &private);
    let snap = game::path::pd().unwrap().snap;
    let mut reach = Reach::new(&w, &r, snap);
    let (Some(ka), Some(kb)) = (game::path::nearest(&w, a, snap), game::path::nearest(&w, b, snap)) else { return false };
    reach.of_cell(ka).is_some() && reach.of_cell(ka) == reach.of_cell(kb)
}

#[test]
fn the_drain_passes_a_small_animal_and_blocks_a_larger_one() {
    let f = fx();
    let (w, e) = ([f.wall_x - f.probe, 0.0], [f.wall_x + f.probe, 0.0]);
    let narrow = course(&f, f.narrow_bore);
    assert!(joined(&narrow, "hedgehog", w, e), "a hedgehog goes through the narrow drain under the wall");
    assert!(!joined(&narrow, "badger", w, e), "a badger does not fit the narrow drain");
    assert!(!joined(&narrow, "person", w, e), "people do not use drains");
    let wide = course(&f, f.wide_bore);
    assert!(joined(&wide, "badger", w, e), "a badger goes through the wide drain");
}

#[test]
fn the_drain_connects_its_inlet_to_its_outfall() {
    let f = fx();
    let m = course(&f, f.wide_bore);
    let r = route::build(&m, &route::rd().unwrap());
    let drains: Vec<usize> = r.nodes.iter().enumerate().filter(|(_, n)| n.kind == "drain").map(|(i, _)| i).collect();
    assert_eq!(drains.len(), 2);
    assert!(r.links.iter().any(|l| l.kind == "pipe" && drains.contains(&l.a) && drains.contains(&l.b)));
    assert_eq!(r.links.iter().filter(|l| l.kind == "portal").count(), 2, "both ends surface");
}

#[test]
fn a_hedge_base_passes_a_hedgehog_not_a_badger() {
    let f = fx();
    let m = course(&f, f.narrow_bore);
    let (w, e) = ([f.hedge_x - f.probe, f.bridge_y / 2.0], [f.hedge_x + f.probe, f.bridge_y / 2.0]);
    assert!(joined(&m, "hedgehog", w, e));
    assert!(!joined(&m, "badger", w, e));
}

#[test]
fn a_person_walks_between_the_garages() {
    let f = fx();
    let m = course(&f, f.narrow_bore);
    let bodies = body::all().unwrap();
    let g = Grid::build(&m).unwrap();
    let w = Walker::new(&g, &bodies["person"], &m, &[]);
    let [g0, g1] = f.garage;
    assert!(walk_clear(&w, [g0 - f.probe, 0.0], [g1 + f.probe, 0.0]), "2.3 m between garages is walked");
    assert!(!walk_clear(&w, [g0 - f.probe, f.garage_gap], [g1 + f.probe, f.garage_gap]), "a garage is not walked through");
}

#[test]
fn a_squirrel_climbs_the_tall_tree_and_a_badger_does_not() {
    let f = fx();
    let m = course(&f, f.narrow_bore);
    let r = route::build(&m, &route::rd().unwrap());
    let bodies = body::all().unwrap();
    let climb = r.links.iter().find(|l| l.kind == "climb_tree").expect("the tree has a climb");
    assert!(usable(climb, &r, &bodies["grey_squirrel"]));
    assert!(!usable(climb, &r, &bodies["badger"]));
}

#[test]
fn the_bridge_deck_is_walked_and_the_underpass_portals_are_dry() {
    let f = fx();
    let m = course(&f, f.narrow_bore);
    let r = route::build(&m, &route::rd().unwrap());
    let bodies = body::all().unwrap();
    let deck = r.links.iter().find(|l| l.kind == "deck").expect("the bridge has a deck");
    assert!(usable(deck, &r, &bodies["person"]));
    let g = Grid::build(&m).unwrap();
    for p in [[f.span[0], f.underpass_y], [f.span[1], f.underpass_y]] {
        let k = g.f.at(p).expect("the portal is on the map");
        assert_eq!(g.water[k], 0.0, "no water stands at a portal of the sloped map");
    }
}
