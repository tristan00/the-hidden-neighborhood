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
fn no_windows_on_party_walls_or_facing_a_close_neighbour() {
    // two houses sharing the wall x = 12
    let m = fill(vec![house(0.0, 0.0, 12.0, 8.0), house(12.0, 0.0, 20.0, 8.0)]);
    assert_eq!(on_x(&m, 0, 12.0), 0);
    assert_eq!(on_x(&m, 1, 12.0), 0);
    assert!(on_x(&m, 0, 0.0) > 0 && on_x(&m, 1, 20.0) > 0);
    // one metre apart: closer than the fire separation allows; four metres: windows
    let s = spec();
    let m = fill(vec![house(0.0, 0.0, 12.0, 8.0), house(12.0 + s.neighbour.close / 2.0, 0.0, 20.0, 8.0)]);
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
    shop.business.push(Business { name: "Boulangerie".into(), category: "bakery".into(), source: "osm".into() });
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
    // a glass wall: panels filling their bays
    let g = windows(&m.buildings[1]);
    assert!(!g.is_empty() && g.iter().all(|o| o.reveal == 0.0 && o.width >= s.window[0].bay));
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
    assert!(b.elements.iter().filter(|e| e.kind == "dormer").count() >= 2);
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
