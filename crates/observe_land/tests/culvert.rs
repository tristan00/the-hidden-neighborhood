//! A culverted stream comes out of its culvert into open water: one portal where the culvert ends
//! inside the map, facing out along the stream, as wide as the water beyond it.

use map::claims::{ByKind, Claim, Geom};
use map::gx;
use map::land::Water;
use map::ledger::Ledger;
use observe::world::{Place, World};

#[test]
fn a_culvert_ends_in_a_portal_as_wide_as_its_stream() {
    map::defs::init(&map::defs::test_root());
    // a culvert from outside the map (x = -30) to x = 0, the stream open beyond it, 4 m wide
    let mut attrs = std::collections::BTreeMap::new();
    attrs.insert("tunnel".to_string(), serde_json::json!("culvert"));
    let culvert = Claim { source: "test".into(), unit: "test".into(), fid: "c".into(), kind: "waterway".into(), geom: Geom::Line(vec![geo::coord! {x: -30.0, y: 0.0}, geo::coord! {x: 0.0, y: 0.0}]), attrs, priority: 0, attrs_only: false };
    let mut w = World::new(Place { lat: 0.0, lon: 0.0, half: 20.0, label: String::new() }, ByKind::new(vec![culvert]), vec![], Ledger::default());
    let stream = gx::mp(gx::rect_poly(0.0, -2.0, 20.0, 2.0));
    w.map.water.push(Water { rings: gx::rings_of(&stream), kind: "stream".into(), level: 0.0, level_from: "datum".into(), source: "test".into(), inferred: false });
    observe_land::run("culvert", &mut w).unwrap().unwrap();
    let ends: Vec<_> = w.map.props.iter().filter(|p| p.kind == "culvert_end").collect();
    assert_eq!(ends.len(), 1, "the end outside the map has no portal");
    assert!(gx::dist(gx::P { x: ends[0].p[0], y: ends[0].p[1] }, gx::P { x: 0.0, y: 0.0 }) < 1e-6);
    assert!((ends[0].yaw - std::f64::consts::FRAC_PI_2).abs() < 1e-6, "facing out along the stream (east)");
    assert_eq!(ends[0].attrs.get("width").map(String::as_str), Some("4"));
    assert!(ends[0].inferred, "the headwall's form is not observed");
}
