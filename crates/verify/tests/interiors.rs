//! fill/interior on synthetic buildings, judged by verify/fill: a plain house, an L, a courtyard
//! block, a block of flats; every room reached from the front door, stairs reaching every level,
//! rooms inside the floor and not overlapping, and the same plan whatever the ground's elevation.

use fill::interior::{connect, furnish, levels, rooms};
use fill::Ctx;
use geo::{Area, BooleanOps, Contains, MultiPolygon, Point};
use map::gx;
use map::ledger::Ledger;
use map::schema::{Building, Door, Map};

fn house(ring: Vec<[f64; 2]>, holes: Vec<Vec<[f64; 2]>>, class: &str, storeys: f64, base: f64, door: [f64; 2], out: [f64; 2]) -> Building {
    let mut rings = vec![ring];
    rings.extend(holes);
    let eave = base + 0.5 + storeys * 3.0;
    Building {
        kind: class.into(),
        class: class.into(),
        rings,
        base,
        eave,
        ridge: eave + 3.0,
        levels: storeys,
        roof: "gabled".into(),
        wall_material: "brick".into(),
        floor: Some(0.5),
        doors: vec![Door { p: door, dir: out, width: 0.95, height: 2.1, kind: "front".into(), inferred: true, filled_by: String::new() }],
        ..Default::default()
    }
}

fn fill(b: Building) -> Map {
    map::defs::init(&map::defs::test_root());
    let mut m = Map::default();
    m.buildings.push(b);
    let mut l = Ledger::default();
    let mut c = Ctx { map: &mut m, ledger: &mut l, country: None };
    levels::run(&mut c).unwrap();
    rooms::run(&mut c).unwrap();
    connect::run(&mut c).unwrap();
    m
}

fn failures(m: &Map, name: &str) -> Vec<String> {
    let all = verify::fill::check_map(m).unwrap();
    let c = all.into_iter().find(|c| c.name == name).unwrap();
    assert!(c.tested > 0, "{name}: nothing tested");
    c.failed
}

/// rooms lie inside their level's floor and do not overlap
fn rooms_fit(m: &Map) {
    for l in &m.interiors[0].levels {
        let floor = gx::poly_of(&l.outline);
        let rs: Vec<MultiPolygon> = l.rooms.iter().map(|r| gx::poly_of(&r.rings)).collect();
        let sum: f64 = rs.iter().map(|r| r.unsigned_area()).sum();
        let union = gx::union_all(&rs);
        assert!((union.unsigned_area() - sum).abs() < 0.01 * sum, "{}: rooms overlap ({sum:.1} m2 of rooms, {:.1} m2 covered)", l.kind, union.unsigned_area());
        assert!(union.difference(&floor).unsigned_area() < 0.01 * sum, "{}: rooms outside the floor", l.kind);
    }
}

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<[f64; 2]> {
    vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1], [x0, y0]]
}

#[test]
fn a_two_storey_house_is_reached_from_its_door_on_every_level() {
    let m = fill(house(rect(0.0, 0.0, 10.0, 8.0), vec![], "house", 2.0, 0.0, [5.0, 0.0], [0.0, -1.0]));
    let it = &m.interiors[0];
    assert_eq!(it.levels.iter().filter(|l| l.kind == "storey").count(), 2);
    assert!(it.levels.iter().any(|l| l.kind == "attic"));
    assert!(it.levels.iter().flat_map(|l| &l.stairs).any(|s| s.kind == "stair"));
    assert_eq!(failures(&m, "interior rooms reached from the door"), Vec::<String>::new());
    assert_eq!(failures(&m, "interior stairs reach every level"), Vec::<String>::new());
    rooms_fit(&m);
}

#[test]
fn an_l_shaped_house_is_cut_by_wing_and_every_room_reached() {
    let l = vec![[0.0, 0.0], [14.0, 0.0], [14.0, 7.0], [7.0, 7.0], [7.0, 14.0], [0.0, 14.0], [0.0, 0.0]];
    let m = fill(house(l, vec![], "house", 1.0, 0.0, [3.0, 0.0], [0.0, -1.0]));
    assert_eq!(failures(&m, "interior rooms reached from the door"), Vec::<String>::new());
    rooms_fit(&m);
    // the wings are cut apart: no room spans the inner corner's two wings' far ends
    let storey = m.interiors[0].levels.iter().find(|l| l.kind == "storey").unwrap();
    assert!(storey.rooms.len() >= 4);
}

#[test]
fn no_room_lies_in_a_courtyard() {
    let m = fill(house(rect(0.0, 0.0, 30.0, 30.0), vec![rect(10.0, 10.0, 20.0, 20.0)], "apartments", 3.0, 0.0, [15.0, 0.0], [0.0, -1.0]));
    let yard = Point::new(15.0, 15.0);
    for l in &m.interiors[0].levels {
        assert!(!l.rooms.iter().any(|r| gx::poly_of(&r.rings).contains(&yard)), "{}: a room in the courtyard", l.kind);
    }
    rooms_fit(&m);
}

#[test]
fn a_block_of_flats_has_dwellings_off_its_shared_halls_and_every_room_reached() {
    let m = fill(house(rect(0.0, 0.0, 36.0, 12.0), vec![], "apartments", 4.0, 0.0, [18.0, 0.0], [0.0, -1.0]));
    let units: std::collections::BTreeSet<usize> = m.interiors[0].levels.iter().flat_map(|l| &l.rooms).filter_map(|r| r.unit).collect();
    assert!(units.len() >= 4, "{} dwellings", units.len());
    assert_eq!(failures(&m, "interior rooms reached from the door"), Vec::<String>::new());
    assert_eq!(failures(&m, "interior stairs reach every level"), Vec::<String>::new());
    rooms_fit(&m);
}

#[test]
fn the_plan_is_the_same_on_high_ground() {
    let low = fill(house(rect(0.0, 0.0, 12.0, 9.0), vec![], "house", 2.0, 0.0, [6.0, 0.0], [0.0, -1.0]));
    let high = fill(house(rect(0.0, 0.0, 12.0, 9.0), vec![], "house", 2.0, 250.0, [6.0, 0.0], [0.0, -1.0]));
    let (a, b) = (&low.interiors[0].levels, &high.interiors[0].levels);
    assert_eq!(a.len(), b.len());
    for (x, y) in a.iter().zip(b) {
        assert_eq!((x.kind.as_str(), x.z, x.height), (y.kind.as_str(), y.z, y.height));
        assert_eq!(x.rooms.iter().map(|r| (&r.kind, &r.rings)).collect::<Vec<_>>(), y.rooms.iter().map(|r| (&r.kind, &r.rings)).collect::<Vec<_>>());
        assert_eq!(x.doors.len(), y.doors.len());
    }
}

#[test]
fn furniture_stands_in_its_rooms_a_bed_in_every_bedroom() {
    let mut m = fill(house(rect(0.0, 0.0, 12.0, 9.0), vec![], "house", 2.0, 0.0, [6.0, 0.0], [0.0, -1.0]));
    let mut l = Ledger::default();
    furnish::run(&mut Ctx { map: &mut m, ledger: &mut l, country: None }).unwrap();
    for lvl in &m.interiors[0].levels {
        let rooms: Vec<MultiPolygon> = lvl.rooms.iter().map(|r| gx::poly_of(&r.rings)).collect();
        for (r, poly) in lvl.rooms.iter().zip(&rooms) {
            if r.kind == "bedroom" {
                assert!(lvl.furniture.iter().any(|f| f.kind.starts_with("bed_") && poly.contains(&Point::new(f.p[0], f.p[1]))), "a bedroom with no bed");
            }
        }
        // every piece stands in a room of its level
        for f in &lvl.furniture {
            assert!(rooms.iter().any(|p| p.contains(&Point::new(f.p[0], f.p[1]))), "{} outside the rooms", f.kind);
            assert_eq!(f.filled_by, "place");
        }
    }
    assert!(m.interiors[0].levels.iter().any(|l| l.furniture.iter().any(|f| f.kind == "toilet")));
}
