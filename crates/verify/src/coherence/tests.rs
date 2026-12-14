//! Tests of the coherence checks on small synthetic maps (compiled for tests only; the attribute
//! below marks where the rules scanner stops reading).
#[cfg(test)]
use super::*;
use map::game::{GameLayer, Home};
use map::layers::{Interior, Level, Link, Network, Node, Room, Stair};
use map::schema::{Barrier, Building, Curb, Door, Gate, Lot, Marking, Meta, Prop, Street, Surface, Terrain, Tree};

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<Vec<[f64; 2]>> {
    vec![vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1], [x0, y0]]]
}
fn surface(kind: &str, r: Vec<Vec<[f64; 2]>>) -> Surface {
    Surface { kind: kind.into(), rings: r, lot: None, inferred: false, source: "test".into(), lift: 0.0, filled_by: String::new() }
}
fn door(kind: &str, p: [f64; 2], dir: [f64; 2]) -> Door {
    Door { p, dir, width: 1.0, height: 2.1, kind: kind.into(), inferred: true, filled_by: String::new() }
}
fn barrier(line: Vec<[f64; 2]>) -> Barrier {
    Barrier { kind: "fence".into(), material: "wood".into(), line, height: 1.5, gates: vec![], lot: None, inferred: true, source: "test".into(), form: String::new(), base: None, thickness: None, see_through: None, attr_src: Default::default(), filled_by: String::new() }
}
fn prop(kind: &str, p: [f64; 2]) -> Prop {
    Prop { kind: kind.into(), p, yaw: 0.0, height: 1.0, text: String::new(), source: "test".into(), inferred: true, attrs: Default::default(), filled_by: String::new() }
}
fn tree(p: [f64; 2]) -> Tree {
    Tree { p, height: 8.0, crown: 3.0, crown_base: 2.0, leaf: String::new(), species: String::new(), genus: String::new(), leaf_cycle: String::new(), trunk: 0.0, form: String::new(), form_from: String::new(), source: "test".into(), inferred: false, filled_by: String::new() }
}

/// a street along y = 0 with sidewalks, a lot north of it with a house whose front door opens onto
/// a walk to the sidewalk, and a garage with a drive to the carriageway: a coherent block
fn block() -> Map {
    let mut m = Map { meta: Meta { half_size: 60.0, ..Default::default() }, ..Default::default() };
    m.streets.push(Street { id: 0, name: "First Street".into(), class: "residential".into(), line: vec![[-70.0, 0.0], [70.0, 0.0]], half: [3.0, 3.0], lanes: 2, sidewalk: [2.0, 2.0], ..Default::default() });
    m.surfaces.push(surface("asphalt", rect(-70.0, -3.0, 70.0, 3.0)));
    m.surfaces.push(surface("concrete", rect(-70.0, 3.0, 70.0, 5.0)));
    m.surfaces.push(surface("concrete", rect(-70.0, -5.0, 70.0, -3.0)));
    m.surfaces.push(surface("walk", rect(-0.75, 5.0, 0.75, 15.0)));
    m.surfaces.push(surface("driveway", rect(10.0, 5.0, 13.0, 15.0)));
    m.curbs.push(Curb { line: vec![[-70.0, 3.0], [9.5, 3.0]], height: 0.15, lowered: false, inferred: true, filled_by: String::new() });
    m.curbs.push(Curb { line: vec![[9.5, 3.0], [13.5, 3.0]], height: 0.013, lowered: true, inferred: true, filled_by: String::new() });
    m.curbs.push(Curb { line: vec![[13.5, 3.0], [70.0, 3.0]], height: 0.15, lowered: false, inferred: true, filled_by: String::new() });
    let mut house = Building { id: 0, class: "house".into(), kind: "house".into(), rings: rect(-8.0, 15.0, 8.0, 25.0), eave: 6.0, ridge: 9.0, levels: 2.0, roof: "gabled".into(), roof_dir: [1.0, 0.0], roof_material: "tile".into(), ..Default::default() };
    house.doors.push(door("front", [0.0, 15.0], [0.0, -1.0]));
    let mut garage = Building { id: 1, class: "outbuilding".into(), rings: rect(9.5, 15.0, 13.5, 21.0), eave: 2.5, ridge: 2.5, levels: 1.0, roof: "flat".into(), roof_material: "asphalt".into(), ..Default::default() };
    garage.doors.push(door("garage", [11.5, 15.0], [0.0, -1.0]));
    m.buildings = vec![house, garage];
    m.lots.push(Lot { id: 0, rings: rect(-20.0, 5.0, 20.0, 40.0), house: Some(0), buildings: vec![0, 1], street: Some(0), source: "parcel".into(), ..Default::default() });
    m
}

fn run(m: &Map, game: Option<&GameLayer>) -> Vec<Check> {
    defs::init(&defs::test_root());
    let d: Def = defs::load("coherence").unwrap();
    run_checks(m, game, &d)
}

fn get<'a>(cs: &'a [Check], name: &str) -> &'a Check {
    cs.iter().find(|c| c.name == name).unwrap_or_else(|| panic!("no check named {name}"))
}

/// the check fails (hard) and only once its fault is there
fn fails(m: &Map, name: &str) -> Vec<String> {
    let cs = run(m, None);
    let c = get(&cs, name);
    assert!(c.tested > 0, "{name}: nothing tested");
    assert!(!c.failed.is_empty(), "{name}: no failure; flags {:?}", c.flagged);
    c.failed.clone()
}

fn flags(m: &Map, name: &str) -> Vec<String> {
    let cs = run(m, None);
    let c = get(&cs, name);
    assert!(c.failed.is_empty(), "{name}: hard failures {:?}", c.failed);
    assert!(!c.flagged.is_empty(), "{name}: no flag");
    c.flagged.clone()
}

#[test]
fn the_block_is_coherent() {
    let cs = run(&block(), None);
    for c in &cs {
        assert!(c.failed.is_empty(), "{}: {:?}", c.name, c.failed);
    }
    for name in ["doors lead on foot to a street", "garage doors open onto a drive that joins a road", "crossings land on a walk", "roof heights in order", "lots are simple and do not overlap", "homes stand in one lot", "open ground is reached from the streets"] {
        let c = get(&cs, name);
        assert!(c.tested > 0 || name == "crossings land on a walk" || name == "open ground is reached from the streets", "{name}: nothing tested");
    }
}

#[test]
fn roofs_hold_together() {
    let mut m = block();
    m.buildings[0].ridge = m.buildings[0].eave;
    assert!(fails(&m, "roof heights in order")[0].contains("sloped roof with ridge at eave"));
    let mut m = block();
    m.buildings[1].ridge = 3.5;
    assert!(fails(&m, "roof heights in order")[0].contains("flat roof with ridge above eave"));
    let mut m = block();
    m.buildings[0].eave = 10.0;
    assert!(fails(&m, "roof heights in order")[0].contains("eave above ridge"));
    let mut m = block();
    m.buildings[0].eave = 0.05;
    flags(&m, "home storeys at least a room high");
    m.buildings[0].inferred.push("height".into());
    fails(&m, "home storeys at least a room high");
    let mut m = block();
    m.buildings[1].roof_material = "tile".into();
    fails(&m, "roof materials fit the roof form");
    let mut m = block();
    m.buildings[0].roof_dir = [0.0, 0.0];
    fails(&m, "ridged roofs have a ridge direction");
}

#[test]
fn lot_topology() {
    let mut m = block();
    m.lots.push(Lot { id: 1, rings: rect(10.0, 5.0, 40.0, 40.0), source: "parcel".into(), ..Default::default() });
    assert!(fails(&m, "lots are simple and do not overlap")[0].contains("share"));
    let mut m = block();
    m.lots.push(Lot { id: 1, rings: vec![vec![[30.0, 10.0], [40.0, 20.0], [40.0, 10.0], [30.0, 20.0], [30.0, 10.0]]], source: "parcel".into(), ..Default::default() });
    assert!(fails(&m, "lots are simple and do not overlap").iter().any(|f| f.contains("crosses itself")));
    let mut m = block();
    m.lots[0].rings = rect(-20.0, 30.0, 20.0, 40.0);
    fails(&m, "homes stand in one lot");
    let mut m = block();
    m.lots.push(Lot { id: 1, rings: rect(25.0, -2.0, 40.0, 30.0), source: "derived".into(), ..Default::default() });
    fails(&m, "lots clear of carriageways");
    m.lots[1].source = "parcel".into();
    flags(&m, "lots clear of carriageways");
}

#[test]
fn crossings_and_sidewalks() {
    // a crossing that lands on the sidewalks passes; one past a side street with no sidewalk fails
    let mut m = block();
    m.markings.push(Marking { kind: "crosswalk".into(), line: vec![[-30.0, -3.0], [-30.0, 3.0]], width: 3.0, dash: [0.5, 0.5], color: "white".into(), inferred: true, filled_by: String::new() });
    let cs = run(&m, None);
    assert!(get(&cs, "crossings land on a walk").failed.is_empty());
    m.surfaces[1] = surface("concrete", rect(-70.0, 3.0, -40.0, 5.0));
    m.streets[0].sidewalk = [0.0, 2.0];
    assert!(fails(&m, "crossings land on a walk")[0].contains("ground no one walks on"));
    m.markings[0].inferred = false;
    flags(&m, "crossings land on a walk");
    // a motorway has no sidewalk
    let mut m = block();
    m.streets[0].class = "motorway".into();
    fails(&m, "sidewalks only where people walk");
    let mut m = block();
    m.streets[0].class = "service".into();
    m.streets[0].inferred = vec!["sidewalk_left".into()];
    flags(&m, "sidewalks only where people walk");
    // a driveway drawn over the sidewalk
    let mut m = block();
    m.surfaces[4] = surface("driveway", rect(10.0, 0.0, 13.0, 15.0));
    fails(&m, "driveways leave the sidewalk whole");
    // a sidewalk run over a parallel street's carriageway
    let mut m = block();
    m.streets.push(Street { id: 1, name: "Frontage Road".into(), class: "residential".into(), line: vec![[-70.0, 6.0], [70.0, 6.0]], half: [2.5, 2.5], lanes: 1, inferred: vec!["sidewalk_left".into()], sidewalk: [2.0, 0.0], ..Default::default() });
    m.streets[0].inferred = vec!["sidewalk_left".into()];
    assert!(fails(&m, "sidewalks clear of carriageways and buildings").iter().any(|f| f.contains("over street 1")));
    // a fronted side with no sidewalk is flagged
    let mut m = block();
    m.streets[0].sidewalk = [0.0, 2.0];
    flags(&m, "street sides fronted by homes have a sidewalk");
}

#[test]
fn signs() {
    let mut m = block();
    let mut s = prop("street_name_sign", [20.0, 4.0]);
    s.text = "street_name".into();
    m.props.push(s);
    fails(&m, "street-name signs name a street there");
    m.props[0].text = "first street".into();
    let cs = run(&m, None);
    assert!(get(&cs, "street-name signs name a street there").failed.is_empty());
    // a stop sign mid-block, and one at a junction
    let mut m = block();
    m.props.push(prop("stop_sign", [-40.0, 4.0]));
    fails(&m, "stop and give-way signs stand at a junction");
    m.streets.push(Street { id: 1, name: "Cross Street".into(), class: "residential".into(), line: vec![[-45.0, 0.0], [-45.0, -60.0]], half: [3.0, 3.0], lanes: 2, ..Default::default() });
    let cs = run(&m, None);
    assert!(get(&cs, "stop and give-way signs stand at a junction").failed.is_empty());
    // a sign facing across the road (yaw towards the kerb) and one facing along it
    let mut m = block();
    let mut s = prop("stop_sign", [20.0, 4.0]);
    s.yaw = std::f64::consts::PI;
    m.props.push(s);
    fails(&m, "regulatory signs face along the road");
    m.props[0].yaw = std::f64::consts::FRAC_PI_2;
    let cs = run(&m, None);
    assert!(get(&cs, "regulatory signs face along the road").failed.is_empty());
}

#[test]
fn barriers() {
    let mut m = block();
    m.barriers.push(barrier(vec![[-30.0, 4.0], [-20.0, 4.0]]));
    flags(&m, "barriers off sidewalks and water");
    m.barriers[0].filled_by = "lot".into();
    fails(&m, "barriers off sidewalks and water");
    // across the garage's apron, then with a vehicle gate there
    let mut m = block();
    m.barriers.push(barrier(vec![[-20.0, 12.0], [20.0, 12.0]]));
    fails(&m, "barriers clear of garage aprons");
    m.barriers[0].gates.push(Gate { from: 29.5, to: 33.5, vehicle: true, inferred: false, filled_by: String::new() });
    let cs = run(&m, None);
    assert!(get(&cs, "barriers clear of garage aprons").failed.is_empty());
    // the same fence cuts the front walk and the drive; a gate on each mends it
    assert!(get(&cs, "barriers across walks and drives have a gate").failed.iter().any(|f| f.starts_with("walk")));
    m.barriers[0].gates.push(Gate { from: 19.0, to: 21.0, vehicle: false, inferred: false, filled_by: String::new() });
    let cs = run(&m, None);
    assert!(get(&cs, "barriers across walks and drives have a gate").failed.is_empty(), "{:?}", get(&cs, "barriers across walks and drives have a gate").failed);
    // a stub with a free end; a fence free at both ends
    let mut m = block();
    m.barriers.push(barrier(vec![[-15.0, 30.0], [-14.5, 30.0]]));
    fails(&m, "barrier ends hold on something");
    let mut m = block();
    m.barriers.push(barrier(vec![[-15.0, 30.0], [-12.0, 30.0]]));
    flags(&m, "barrier ends hold on something");
    // a lot fenced at its sides and back, open on one side with nothing explaining it
    let mut m = block();
    m.barriers.push(barrier(vec![[20.0, 5.0], [20.0, 15.0]]));
    m.barriers.push(barrier(vec![[20.0, 25.0], [20.0, 40.0], [-20.0, 40.0], [-20.0, 5.0]]));
    flags(&m, "fenced lots have no unexplained gap");
}

#[test]
fn doors() {
    // a door facing a wall
    let mut m = block();
    m.buildings.push(Building { id: 2, class: "outbuilding".into(), rings: rect(-2.0, 12.0, 2.0, 14.5), eave: 2.5, ridge: 2.5, levels: 1.0, roof: "flat".into(), ..Default::default() });
    assert!(fails(&m, "doors open onto open ground")[0].contains("opens onto a building"));
    // a door fenced in with no gate leads to no street; the explorer finds the pocket
    let mut m = block();
    m.barriers.push(barrier(vec![[-6.0, 15.0], [-6.0, 12.0], [6.0, 12.0], [6.0, 15.0]]));
    assert!(fails(&m, "doors lead on foot to a street")[0].contains("leads to no street"));
    let cs = run(&m, None);
    assert!(!get(&cs, "open ground is reached from the streets").flagged.is_empty(), "the fenced porch is entered only through the house");
    // a garage door onto lawn
    let mut m = block();
    m.surfaces.remove(4);
    assert!(fails(&m, "garage doors open onto a drive that joins a road")[0].contains("opens onto no drive"));
}

#[test]
fn kerbs_and_drives() {
    let mut m = block();
    m.curbs[0].height = 0.3;
    fails(&m, "kerbs within height bounds");
    let mut m = block();
    m.curbs[1].lowered = false;
    fails(&m, "drives meet the carriageway at a lowered kerb");
    let mut m = block();
    m.curbs.push(Curb { line: vec![[30.0, -2.0], [30.0, 2.0]], height: 0.15, lowered: false, inferred: true, filled_by: String::new() });
    fails(&m, "kerbs stay off carriageways");
    // a dead end with no turning head is flagged
    let mut m = block();
    m.streets.push(Street { id: 1, name: "Close".into(), class: "residential".into(), line: vec![[-40.0, 0.0], [-40.0, -55.0]], half: [3.0, 3.0], lanes: 2, ..Default::default() });
    m.streets[1].line = vec![[-40.0, -3.0], [-40.0, -52.0]];
    flags(&m, "long dead ends have a turning head");
}

/// a terrain over the block: z = f(x, y) at 2 m nodes
fn terrain(f: impl Fn(f64, f64) -> f64) -> Terrain {
    let (cell, n) = (2.0, 61);
    let x0 = -60.0;
    let z = (0..n).flat_map(|j| (0..n).map(move |i| (i, j))).map(|(i, j)| f(x0 + i as f64 * cell, x0 + j as f64 * cell) as f32).collect();
    Terrain { cell, x0, y0: x0, nx: n, ny: n, datum: 0.0, z }
}

#[test]
fn ground_in_3d() {
    // a street climbing 50 % fails; 20 % is flagged
    let mut m = block();
    m.terrain = Some(terrain(|x, _| x.abs() * 0.5));
    fails(&m, "streets within grade bounds");
    m.terrain = Some(terrain(|x, _| x * 0.2));
    flags(&m, "streets within grade bounds");
    // a street tilted 20 % across
    let mut m = block();
    m.terrain = Some(terrain(|_, y| y * 0.2));
    fails(&m, "streets within cross-fall bounds");
    // a house on a step of 8 m: a wall buried by more than a storey
    let mut m = block();
    m.terrain = Some(terrain(|_, y| if y > 20.0 { 8.0 } else { 0.0 }));
    assert!(fails(&m, "buildings sit on their ground").iter().any(|f| f.contains("building 0")));
    // a garden bank of 100 % with no wall; a retaining wall along it holds it
    let mut m = block();
    m.terrain = Some(terrain(|_, y| if y > 30.0 { ((y - 30.0) * 1.0).min(3.0) } else { 0.0 }));
    flags(&m, "garden slopes are held by a wall");
    m.terrain = Some(terrain(|_, y| if y > 30.0 { ((y - 30.0) * 2.0).min(6.0) } else { 0.0 }));
    fails(&m, "garden slopes are held by a wall");
    let mut w = barrier(vec![[-20.0, 31.0], [20.0, 31.0]]);
    w.kind = "retaining_wall".into();
    m.barriers.push(w);
    m.barriers.push(barrier(vec![[-20.0, 33.0], [20.0, 33.0]]));
    m.barriers.last_mut().unwrap().kind = "retaining_wall".into();
    let cs = run(&m, None);
    assert!(get(&cs, "garden slopes are held by a wall").failed.is_empty(), "{:?}", get(&cs, "garden slopes are held by a wall").failed);
}

#[test]
fn objects() {
    let mut m = block();
    let mut b = prop("bench", [0.0, 14.0]);
    b.filled_by = "place".into();
    m.props.push(b);
    fails(&m, "nothing stands before a door");
    m.props[0].filled_by.clear();
    flags(&m, "nothing stands before a door");
    let mut m = block();
    let mut t = tree([-30.0, 4.0]);
    t.filled_by = "place".into();
    m.trees.push(t);
    fails(&m, "filled trees on paving stand in a pit");
    m.props.push(prop("tree_grate", [-30.0, 4.2]));
    let cs = run(&m, None);
    assert!(get(&cs, "filled trees on paving stand in a pit").failed.is_empty());
    let mut m = block();
    let mut p = surface("patio", rect(-30.0, 2.0, -25.0, 8.0));
    p.filled_by = "lot".into();
    m.surfaces.push(p);
    fails(&m, "yard surfaces off streets");
}

#[test]
fn drainage() {
    let mut m = block();
    // observed inlets 30 m apart in the gutter set the spacing; a filled one in a yard fails
    for x in [-60.0, -30.0] {
        m.props.push(prop("storm_inlet", [x, 2.8]));
    }
    let mut net = Network { kind: "storm_drain".into(), filled_by: "network".into(), ..Default::default() };
    net.nodes = vec![Node { kind: "inlet".into(), p: [30.0, 2.8], z: 0.0 }, Node { kind: "inlet".into(), p: [35.0, 30.0], z: 0.0 }, Node { kind: "manhole".into(), p: [30.0, 0.0], z: -2.0 }];
    net.links = vec![Link { a: 0, b: 2, size: 0.3 }];
    m.networks.push(net);
    let cs = run(&m, None);
    assert!(get(&cs, "storm inlets in the gutter").failed.iter().any(|f| f.contains("node 1")));
    assert!(get(&cs, "storm inlets join a drain").failed.iter().any(|f| f.contains("node 1")));
    // inlets -30 (observed) and 30 (filled) are 60 m apart: wider than the observed 30 m
    assert!(get(&cs, "storm inlets spaced as the place's observed ones").failed.iter().any(|f| f.contains("60 m apart")), "{:?}", get(&cs, "storm inlets spaced as the place's observed ones").failed);
}

#[test]
fn interiors() {
    let mut m = block();
    let room = |kind: &str, r| Room { kind: kind.into(), rings: r, floor: String::new() };
    let ground = Level { kind: "storey".into(), z: 0.0, height: 2.6, rooms: vec![room("living", rect(-8.0, 15.0, 8.0, 25.0))], ..Default::default() };
    let upper = Level { kind: "storey".into(), z: 3.0, height: 2.6, rooms: vec![room("bedroom", rect(-8.0, 15.0, 8.0, 25.0))], ..Default::default() };
    let mut ok = ground.clone();
    ok.stairs.push(Stair { from: [0.0, 20.0], to: [3.0, 20.0], width: 0.9, to_level: 1 });
    m.interiors.push(Interior { building: 0, levels: vec![ok, upper.clone()], filled_by: "interior".into() });
    let cs = run(&m, None);
    for name in ["interiors have the shell's storeys", "interiors have a garage where the shell does", "outside doors lead into a room", "rooms inside the walls and under the roof", "upper levels are reached by a stair"] {
        assert!(get(&cs, name).tested > 0 && get(&cs, name).failed.is_empty(), "{name}: {:?}", get(&cs, name).failed);
    }
    // one storey inside a two-storey shell, no stair, a room out through the wall, a garage room
    // with no garage door outside
    m.interiors[0].levels = vec![Level { rooms: vec![room("garage", rect(-8.0, 10.0, 8.0, 25.0))], ..ground }];
    fails(&m, "interiors have the shell's storeys");
    fails(&m, "interiors have a garage where the shell does");
    fails(&m, "rooms inside the walls and under the roof");
    m.interiors[0].levels.push(upper);
    fails(&m, "upper levels are reached by a stair");
    m.interiors[0].levels[0].rooms[0].rings = rect(-8.0, 20.0, 8.0, 25.0);
    fails(&m, "outside doors lead into a room");
}

#[test]
fn explorer_and_game_layer() {
    // a yard fenced all round, away from any building: a trap with no way in
    let mut m = block();
    m.barriers.push(barrier(vec![[-18.0, 28.0], [-12.0, 28.0], [-12.0, 34.0], [-18.0, 34.0], [-18.0, 28.0]]));
    let cs = run(&m, None);
    assert!(get(&cs, "open ground is reached from the streets").failed.iter().any(|f| f.contains("no way in")));
    // a game home whose door is in the trap and whose kerb is in the yard
    let game = GameLayer { homes: vec![Home { building: 0, door: [-15.0, 31.0], kerb: [0.0, 30.0], ..Default::default() }], ..Default::default() };
    let cs = run(&m, Some(&game));
    assert_eq!(get(&cs, "game homes open onto reached ground").failed.len(), 2);
}
