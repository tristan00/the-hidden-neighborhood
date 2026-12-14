//! Tests of the facade fill (compiled for tests only; the attribute below marks where the rules
//! scanner stops reading).
#[cfg(test)]
use super::*;
use map::schema::{Business, Lot, Street};

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<Pt> {
    vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1], [x0, y0]]
}

fn house(x0: f64, y0: f64, x1: f64, y1: f64) -> Building {
    Building { rings: vec![rect(x0, y0, x1, y1)], base: 0.0, eave: 6.5, ridge: 9.0, levels: 2.0, roof: "gabled".into(), roof_dir: [1.0, 0.0], class: "house".into(), kind: "house".into(), wall_material: "brick".into(), ..Default::default() }
}

fn fill(bs: Vec<Building>) -> Map {
    map::defs::init(&map::defs::test_root());
    let mut m = Map { buildings: bs, ..Default::default() };
    run(&mut m, &mut Ledger::default()).unwrap();
    m
}

fn spec() -> Spec {
    map::defs::init(&map::defs::test_root());
    Spec::load().unwrap()
}

fn windows(b: &Building) -> Vec<&Opening> {
    b.openings.iter().filter(|o| o.kind == "window").collect()
}

/// the windows on the wall along x = at
fn on_x(m: &Map, k: usize, at: f64) -> usize {
    let b = &m.buildings[k];
    windows(b).iter().filter(|o| (b.rings[0][o.edge][0] - at).abs() < 1e-9 && (b.rings[0][o.edge + 1][0] - at).abs() < 1e-9).count()
}

#[test]
fn every_storey_of_every_wall_gets_its_bays() {
    let s = spec();
    let m = fill(vec![house(0.0, 0.0, 12.0, 8.0)]);
    let b = &m.buildings[0];
    let w = s.window(b, "brick", 2.0);
    let per = |l: f64| (l / w.bay).floor() as usize;
    assert_eq!(windows(b).len(), 2 * (2 * per(12.0) + 2 * per(8.0)));
    assert!(windows(b).iter().all(|o| o.filled_by == FILLED_BY && o.reveal == s.wall["brick"].reveal && o.attrs["head"] == "soldier"));
    // the ground floor stands on the house's plinth, every window over it and under the eave
    let floor = b.floor.unwrap();
    assert!(floor > 0.0 && b.filled.contains(&"floor".to_string()));
    assert!(windows(b).iter().all(|o| o.sill >= floor && o.sill + o.height <= b.eave));
    // a pitched roof: an overhang; gutters on the two eave walls, none on the gable ends
    assert_eq!(b.overhang, Some(s.roof.overhang));
    let gutters: Vec<&Element> = b.elements.iter().filter(|e| e.kind == "gutter").collect();
    assert_eq!(gutters.len(), 2);
    assert!(gutters.iter().all(|g| g.dir[0] == 0.0), "gutters hang on the walls along the ridge");
    assert_eq!(b.elements.iter().filter(|e| e.kind == "downpipe").count(), 2);
}

#[test]
fn no_windows_on_party_walls_or_within_the_fire_separation() {
    // two houses sharing the wall x = 12
    let m = fill(vec![house(0.0, 0.0, 12.0, 8.0), house(12.0, 0.0, 20.0, 8.0)]);
    assert_eq!(on_x(&m, 0, 12.0), 0);
    assert_eq!(on_x(&m, 1, 12.0), 0);
    assert!(on_x(&m, 0, 0.0) > 0 && on_x(&m, 1, 20.0) > 0);
    // one metre apart: half a metre each, closer than the fire separation allows; four metres: windows
    let m = fill(vec![house(0.0, 0.0, 12.0, 8.0), house(13.0, 0.0, 20.0, 8.0)]);
    assert_eq!(on_x(&m, 0, 12.0), 0);
    let m = fill(vec![house(0.0, 0.0, 12.0, 8.0), house(16.0, 0.0, 24.0, 8.0)]);
    assert!(on_x(&m, 0, 12.0) > 0);
    // a lower neighbour: the upper storey's windows over its roof stay
    let mut low = house(12.0, 0.0, 20.0, 8.0);
    (low.eave, low.ridge, low.levels, low.roof) = (3.0, 3.0, 1.0, "flat".into());
    let m = fill(vec![house(0.0, 0.0, 12.0, 8.0), low]);
    let up = windows(&m.buildings[0]).into_iter().filter(|o| o.sill > 3.0).count();
    assert!(on_x(&m, 0, 12.0) > 0 && on_x(&m, 0, 12.0) <= up);
}

#[test]
fn doors_shop_fronts_and_signs() {
    let s = spec();
    let mut shop = house(0.0, 0.0, 12.0, 8.0);
    (shop.class, shop.kind, shop.roof, shop.ridge, shop.eave, shop.levels) = ("commercial".into(), "commercial".into(), "flat".into(), 8.0, 8.0, 2.0);
    shop.doors.push(Door { p: [6.0, 0.0], dir: [0.0, -1.0], width: 1.0, height: 2.2, kind: "shop".into(), inferred: false, filled_by: String::new() });
    shop.business.push(Business { name: "Boulangerie".into(), category: "bakery".into(), source: "osm".into(), ..Default::default() });
    let m = fill(vec![shop]);
    let b = &m.buildings[0];
    let door: Vec<&Opening> = b.openings.iter().filter(|o| o.kind == "door").collect();
    assert_eq!(door.len(), 1);
    assert_eq!((door[0].source.as_str(), door[0].attrs["leaf"].as_str()), ("door", "glazed"), "the observed door's place, a filled leaf");
    assert!((door[0].along - 6.0).abs() < 1e-9 && b.doors.len() == 1, "the observed door stays where it is");
    let fronts: Vec<&Opening> = b.openings.iter().filter(|o| o.kind == "shopfront").collect();
    assert!(!fronts.is_empty() && fronts.iter().all(|o| o.edge == 0 && (o.along - 6.0).abs() > 0.5 + o.width / 2.0));
    // no ordinary window in the glazed ground storey; the sign over it carries the business's name
    assert!(windows(b).iter().all(|o| o.edge != 0 || o.sill > 1.0));
    let sign = b.elements.iter().find(|e| e.kind == "sign").unwrap();
    assert_eq!(sign.text, "Boulangerie");
    assert!(sign.z > fronts[0].sill + fronts[0].height && sign.size[2] == s.shopfront.fascia);
}

#[test]
fn a_door_where_none_is_mapped_and_steps_up_to_it() {
    let s = spec();
    let mut m = Map { buildings: vec![house(0.0, 0.0, 12.0, 8.0)], ..Default::default() };
    m.streets.push(Street { line: vec![[-50.0, -10.0], [50.0, -10.0]], ..Default::default() });
    map::defs::init(&map::defs::test_root());
    run(&mut m, &mut Ledger::default()).unwrap();
    let b = &m.buildings[0];
    assert_eq!(b.doors.len(), 1);
    assert_eq!((b.doors[0].filled_by.as_str(), b.doors[0].dir), (FILLED_BY, [0.0, -1.0]), "on the wall facing the street");
    let steps = b.elements.iter().find(|e| e.kind == "steps").unwrap();
    let floor = b.floor.unwrap();
    assert_eq!(steps.attrs["risers"], format!("{}", (floor / s.steps.riser).ceil()));
    assert!((steps.size[2] - floor).abs() < 1e-9);
    // an outbuilding's door faces its lot's house
    let mut shed = house(0.0, 20.0, 3.0, 23.0);
    (shed.class, shed.levels, shed.eave, shed.ridge, shed.roof) = ("outbuilding".into(), 1.0, 2.5, 2.5, "flat".into());
    let mut m = Map { buildings: vec![house(0.0, 0.0, 12.0, 8.0), shed], ..Default::default() };
    m.lots.push(Lot { buildings: vec![0, 1], house: Some(0), ..Default::default() });
    run(&mut m, &mut Ledger::default()).unwrap();
    assert_eq!(m.buildings[1].doors[0].dir, [0.0, -1.0]);
}

#[test]
fn rows_by_era_and_material() {
    let s = spec();
    let mut old = house(0.0, 0.0, 12.0, 8.0);
    old.year = Some(1890);
    let mut glass = house(30.0, 0.0, 42.0, 8.0);
    glass.wall_material = "glass".into();
    let m = fill(vec![old, glass]);
    assert_eq!(s.era(Some(1890)), "pre1919");
    assert!(windows(&m.buildings[0]).iter().all(|o| o.attrs["panes"] == "2x3" && o.attrs["frame"] == "timber"));
    // a glass wall: panels filling their bays (the glass row's)
    let glass_row = s.window.iter().find(|w| w.when.material.as_deref() == Some("glass")).unwrap();
    let g = windows(&m.buildings[1]);
    assert!(!g.is_empty() && g.iter().all(|o| o.reveal == 0.0 && o.width >= glass_row.bay));
}

#[test]
fn roof_storeys_get_gable_windows_and_dormers() {
    let mut b = house(0.0, 0.0, 12.0, 8.0);
    b.roof_levels = Some(1.0);
    b.ridge = 11.0;
    let m = fill(vec![b]);
    let b = &m.buildings[0];
    let gable = windows(b).into_iter().filter(|o| o.sill >= b.eave).count();
    assert_eq!(gable, 2, "one in each gable end");
    let dormers: Vec<&Element> = b.elements.iter().filter(|e| e.kind == "dormer").collect();
    assert!(dormers.len() >= 2);
    // each stands on the slope: its back inside the outline, its face on the wall line
    for d in &dormers {
        let face = add(d.p, mul(d.dir, d.size[1]));
        assert!(walls::inside(&b.rings, d.p) && (face[1].abs() < 1e-9 || (face[1] - 8.0).abs() < 1e-9), "{d:?}");
        assert!(d.size[2] <= b.ridge - b.eave);
    }
    // a hipped roof: none where the hips cut the slope, within its depth of the run's ends
    let mut h = house(0.0, 0.0, 16.0, 8.0);
    (h.roof_levels, h.ridge, h.roof) = (Some(1.0), 11.0, "hipped".into());
    let m = fill(vec![h]);
    let ds: Vec<&Element> = m.buildings[0].elements.iter().filter(|e| e.kind == "dormer" && e.dir[0] == 0.0).collect();
    assert!(!ds.is_empty() && ds.iter().all(|d| d.p[0] - d.size[0] / 2.0 >= d.size[1] - 1e-9 && d.p[0] + d.size[0] / 2.0 <= 16.0 - d.size[1] + 1e-9));
}

#[test]
fn kinds_at_the_share_observed() {
    let mut bs: Vec<Building> = (0..4).map(|k| house(k as f64 * 30.0, 0.0, k as f64 * 30.0 + 12.0, 8.0)).collect();
    let balcony = |b: &mut Building| b.elements.push(Element { kind: "balcony".into(), p: [0.0, 0.0], dir: [0.0, -1.0], source: "osm".into(), ..Default::default() });
    // one in four observed: under half, none filled
    balcony(&mut bs[0]);
    let m = fill(bs.clone());
    assert_eq!(m.buildings.iter().flat_map(|b| &b.elements).filter(|e| e.kind == "balcony").count(), 1);
    // two in four: the other two get one at each upper window
    balcony(&mut bs[1]);
    let m = fill(bs);
    let b = &m.buildings[2];
    let filled = b.elements.iter().filter(|e| e.kind == "balcony" && e.filled_by == FILLED_BY).count();
    let french = b.openings.iter().filter(|o| o.kind == "door" && o.attrs["leaf"] == "glazed").count();
    assert!(filled > 0 && french == filled, "each upper window opening onto a balcony is a French door");
    assert!(windows(b).iter().all(|o| o.sill < 3.0), "no upper windows left");
}

#[test]
fn light_wells_and_courtyards() {
    let mut b = house(0.0, 0.0, 30.0, 30.0);
    let hole = |x0: f64, y0: f64, x1: f64, y1: f64| {
        let mut r = rect(x0, y0, x1, y1);
        r.reverse();
        r
    };
    b.rings.push(hole(2.0, 2.0, 4.0, 4.0));
    b.rings.push(hole(10.0, 10.0, 20.0, 20.0));
    let m = fill(vec![b]);
    assert_eq!(m.buildings[0].wells, vec![1]);
    // the courtyard's walls get windows facing into it
    assert!(windows(&m.buildings[0]).iter().any(|o| o.ring == 2));
}

#[test]
fn side_and_back_walls_near_a_lot_line_get_the_share_the_code_allows() {
    let s = spec();
    // a hall 1.2 m from its lot's side line (x = 13.2), its street frontage along y = -6
    let lot = |side: f64| Lot { rings: vec![rect(-6.0, -6.0, 12.0 + side, 26.0)], buildings: vec![0], frontage: vec![vec![[-6.0, -6.0], [12.0 + side, -6.0]]], ..Default::default() };
    let with = |side: f64| {
        let mut hall = house(0.0, 0.0, 12.0, 20.0);
        (hall.class, hall.kind) = ("civic".into(), "civic".into());
        // across the street, 4 m off, a building on its own lot: the street leaves the front open
        let across = house(0.0, -12.0, 12.0, -4.0);
        let other = Lot { rings: vec![rect(-6.0, -14.0, 14.0, -7.0)], buildings: vec![1], ..Default::default() };
        let mut m = Map { buildings: vec![hall, across], lots: vec![lot(side), other], ..Default::default() };
        map::defs::init(&map::defs::test_root());
        run(&mut m, &mut Ledger::default()).unwrap();
        m
    };
    let m = with(1.2);
    let b = &m.buildings[0];
    let w = s.window(b, "brick", 2.0);
    let (share, _) = s.opening_share(b, 1.2);
    let st = (b.eave - b.floor.unwrap()) / 2.0;
    let side = on_x(&m, 0, 12.0);
    let (glass, wall) = (side as f64 * w.width * w.height.min(st - s.storey.head_room - w.sill), 2.0 * 20.0 * st);
    assert!(side > 0 && glass <= share * wall + 1e-9, "{side} windows within {share} of the wall");
    assert!(side < 2 * (20.0 / w.bay).floor() as usize, "fewer than a free wall's");
    // the front, 6 m from the street line, keeps every bay; under 3 ft from the side line, none
    assert_eq!(windows(b).iter().filter(|o| o.edge == 0).count(), 2 * (12.0 / w.bay).floor() as usize);
    assert_eq!(on_x(&with(0.5), 0, 12.0), 0);
}

#[test]
fn a_shop_has_no_ground_floor_windows_off_its_front() {
    let mut shop = house(0.0, 0.0, 12.0, 8.0);
    (shop.class, shop.kind, shop.roof, shop.ridge, shop.eave, shop.levels) = ("commercial".into(), "commercial".into(), "flat".into(), 8.0, 8.0, 2.0);
    shop.doors.push(Door { p: [6.0, 0.0], dir: [0.0, -1.0], width: 1.0, height: 2.2, kind: "shop".into(), inferred: false, filled_by: String::new() });
    let m = fill(vec![shop]);
    let b = &m.buildings[0];
    let st = (b.eave - b.floor.unwrap()) / 2.0;
    assert!(windows(b).iter().filter(|o| o.edge != 0).all(|o| o.sill > st), "side and back: upper storey only");
    assert!(windows(b).iter().any(|o| o.edge != 0));
}

#[test]
fn apartments_past_the_single_exit_limit_get_a_second_entrance_far_from_the_first() {
    let s = spec();
    let mut a = house(0.0, 0.0, 30.0, 12.0);
    (a.class, a.kind, a.levels, a.eave, a.ridge, a.roof, a.year) = ("apartments".into(), "apartments".into(), 5.0, 15.0, 15.0, "flat".into(), Some(2005));
    a.doors.push(Door { p: [3.0, 0.0], dir: [0.0, -1.0], width: 1.0, height: 2.2, kind: "front".into(), inferred: false, filled_by: String::new() });
    let mut low = a.clone();
    (low.levels, low.eave, low.ridge, low.units) = (2.0, 6.0, 6.0, Some(10));
    low.rings = vec![rect(0.0, 40.0, 30.0, 52.0)];
    low.doors[0].p = [3.0, 40.0];
    let m = fill(vec![a, low]);
    for b in &m.buildings {
        assert_eq!(b.doors.len(), 2, "five storeys, or more than four dwellings a storey");
        let d = len(sub(b.doors[0].p, b.doors[1].p));
        assert!(b.doors[1].filled_by == FILLED_BY && d >= s.exits.apart * len([30.0, 12.0]));
    }
    // two storeys of four flats each: one exit serves them
    let mut ok = m.buildings[1].clone();
    (ok.units, ok.doors, ok.openings, ok.elements, ok.filled, ok.floor) = (Some(8), vec![ok.doors[0].clone()], vec![], vec![], vec![], None);
    assert_eq!(fill(vec![ok]).buildings[0].doors.len(), 1);
    // built before the limits: as built
    let mut old = m.buildings[0].clone();
    (old.year, old.doors, old.openings, old.elements, old.filled, old.floor) = (Some(1890), vec![old.doors[0].clone()], vec![], vec![], vec![], None);
    assert_eq!(fill(vec![old]).buildings[0].doors.len(), 1);
}

#[test]
fn a_back_door_where_most_mapped_houses_have_one() {
    let door = |p: Pt, dir: Pt| Door { p, dir, width: 0.9, height: 2.0, kind: "front".into(), inferred: false, filled_by: String::new() };
    let mut bs: Vec<Building> = (0..3).map(|k| house(k as f64 * 30.0, 0.0, k as f64 * 30.0 + 12.0, 8.0)).collect();
    for b in bs.iter_mut() {
        let x = b.rings[0][0][0] + 6.0;
        b.doors.push(door([x, 0.0], [0.0, -1.0]));
    }
    bs[0].doors.push(door([6.0, 8.0], [0.0, 1.0]));
    let street = Street { line: vec![[-50.0, -10.0], [150.0, -10.0]], ..Default::default() };
    let with = |bs: Vec<Building>| {
        let mut m = Map { buildings: bs, streets: vec![street.clone()], ..Default::default() };
        map::defs::init(&map::defs::test_root());
        run(&mut m, &mut Ledger::default()).unwrap();
        m
    };
    // one in three: none filled
    assert_eq!(with(bs.clone()).buildings[2].doors.len(), 1);
    bs[1].doors.push(door([36.0, 8.0], [0.0, 1.0]));
    let m = with(bs);
    let b = &m.buildings[2];
    assert_eq!(b.doors.len(), 2);
    assert_eq!((b.doors[1].kind.as_str(), b.doors[1].dir, b.doors[1].filled_by.as_str()), ("back", [0.0, 1.0], FILLED_BY));
}

#[test]
fn industrial_dock_doors_with_bumpers_and_bollards_and_its_dress() {
    let s = spec();
    let mut shed = house(0.0, 0.0, 60.0, 40.0);
    (shed.class, shed.kind, shed.levels, shed.eave, shed.ridge, shed.roof, shed.wall_material) = ("industrial".into(), "industrial".into(), 1.0, 8.0, 8.0, "flat".into(), "metal".into());
    let m = fill(vec![shed]);
    let b = &m.buildings[0];
    let docks: Vec<&Door> = b.doors.iter().filter(|d| d.kind == "loading").collect();
    assert_eq!(docks.len(), (2400.0 / s.industrial.dock_area).floor() as usize);
    let ops: Vec<&Opening> = b.openings.iter().filter(|o| o.attrs.get("door").is_some_and(|k| k == "loading")).collect();
    assert!(ops.len() == docks.len() && ops.iter().all(|o| o.sill == s.door("loading").sill.unwrap()));
    let count = |k: &str| b.elements.iter().filter(|e| e.kind == k).count();
    assert_eq!((count("dock_bumper"), count("bollard")), (2 * docks.len(), 2 * docks.len()));
    assert!(count("dado") > 4, "the dado stops at each dock door");
    assert!(count("pilaster") >= 4 * ((40.0 / 6.0) as usize - 1));
    assert_eq!(count("parapet"), 4);
}

#[test]
fn a_large_store_entrance_has_a_vestibule() {
    let mut store = house(0.0, 0.0, 30.0, 30.0);
    (store.class, store.kind, store.roof, store.ridge, store.eave, store.levels) = ("commercial".into(), "retail".into(), "flat".into(), 6.0, 6.0, 1.0);
    store.doors.push(Door { p: [15.0, 0.0], dir: [0.0, -1.0], width: 2.0, height: 2.2, kind: "shop".into(), inferred: false, filled_by: String::new() });
    let m = fill(vec![store]);
    let v: Vec<&Element> = m.buildings[0].elements.iter().filter(|e| e.kind == "vestibule").collect();
    assert_eq!(v.len(), 1);
    assert!(v[0].p[1].abs() < 1e-9 && v[0].dir == [0.0, -1.0], "at the front wall, facing out");
}

#[test]
fn ornament_by_era_material_and_roof() {
    // a stone apartment block of 1880, six storeys, flat roof
    let mut a = house(0.0, 0.0, 20.0, 12.0);
    (a.class, a.kind, a.levels, a.eave, a.ridge, a.roof, a.wall_material, a.year) = ("apartments".into(), "apartments".into(), 6.0, 19.0, 19.0, "flat".into(), "stone".into(), Some(1880));
    // a sided Craftsman house of 1920
    let mut h = house(40.0, 0.0, 52.0, 8.0);
    (h.wall_material, h.year) = ("siding".into(), Some(1920));
    let m = fill(vec![a, h]);
    let count = |b: &Building, k: &str| b.elements.iter().filter(|e| e.kind == k).count();
    let (a, h) = (&m.buildings[0], &m.buildings[1]);
    assert_eq!((count(a, "cornice"), count(a, "parapet")), (4, 4));
    // the rusticated ground storey stops at the sides of its windows and doors
    let rust: Vec<&Element> = a.elements.iter().filter(|e| e.kind == "rustication").collect();
    let ground: Vec<&Opening> = a.openings.iter().filter(|o| o.sill < a.floor.unwrap() + 1.0).collect();
    assert!(rust.len() > 4 && !ground.is_empty());
    let banded: f64 = rust.iter().map(|e| e.size[0]).sum();
    assert!((banded + ground.iter().map(|o| o.width).sum::<f64>() - 2.0 * (20.0 + 12.0)).abs() < 1e-6, "band and openings share the perimeter");
    assert_eq!(count(a, "string_course"), 4 * 5, "at each upper floor line of each wall");
    assert_eq!(count(a, "quoins"), 8, "a strip on each face at each corner");
    assert!(a.elements.iter().filter(|e| e.kind == "cornice").all(|e| (e.z + e.size[2] - a.eave).abs() < 1e-9));
    // rafter tails under the two eaves, not the gables; corner boards; no masonry ornament
    let tails: Vec<&Element> = h.elements.iter().filter(|e| e.kind == "rafter_tail").collect();
    assert!(tails.len() == 2 && tails.iter().all(|e| e.dir[0] == 0.0 && e.attrs.contains_key("spacing")));
    assert_eq!((count(h, "corner_board"), count(h, "cornice"), count(h, "quoins")), (8, 0, 0));
    assert!(h.elements.iter().all(|e| e.filled_by == FILLED_BY));
}
