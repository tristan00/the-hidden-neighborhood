//! Regression: street trees mapped on sidewalks survive a build (a build once dropped every street
//! tree of a downtown by taking the sidewalk for the carriageway); a trunk deep in the carriageway
//! is left out; a trunk on a walk gets a pit.

use map::claims::{ByKind, Claim, Geom};
use map::gx;
use map::ledger::Ledger;
use observe::world::{Place, World};

fn tree(x: f64, y: f64) -> Claim {
    Claim { source: "test".into(), unit: "test".into(), fid: format!("{x},{y}"), kind: "tree".into(), geom: Geom::Point(geo::coord! {x: x, y: y}), attrs: Default::default(), priority: 0, attrs_only: false }
}

#[test]
fn street_trees_on_sidewalks_survive() {
    map::defs::init(&map::defs::test_root());
    // a carriageway 8 m wide along x, sidewalks 3 m wide either side; trees on both sidewalks, one
    // just inside the kerb (within the trunk slack) and one in the middle of the road
    let mut claims = vec![];
    for i in 0..4 {
        let x = -15.0 + 10.0 * i as f64;
        claims.push(tree(x, 5.5));
        claims.push(tree(x, -5.5));
    }
    claims.push(tree(0.0, 3.9));
    claims.push(tree(5.0, 0.0));
    let mut w = World::new(Place { lat: 0.0, lon: 0.0, half: 20.0, label: String::new() }, ByKind::new(claims), vec![], Ledger::default());
    w.net.carriage = gx::mp(gx::rect_poly(-20.0, -4.0, 20.0, 4.0));
    for y0 in [4.0, -7.0] {
        let walk = gx::mp(gx::rect_poly(-20.0, y0, 20.0, y0 + 3.0));
        w.surface("walk", &walk, None, false, "test");
    }
    observe_land::run("tree", &mut w).unwrap().unwrap();
    let on_walk = w.map.trees.iter().filter(|t| t.p[1].abs() > 4.0).count();
    assert_eq!(on_walk, 8, "every sidewalk tree survives");
    assert!(w.map.trees.iter().any(|t| (t.p[1] - 3.9).abs() < 1e-6), "a trunk at the kerb is within the slack");
    assert!(!w.map.trees.iter().any(|t| t.p[1].abs() < 1e-6), "a trunk mid-road is left out");
    assert_eq!(w.map.surfaces.iter().filter(|s| s.kind == "tree_pit").count(), 8, "a pit under each trunk on a walk");
}
