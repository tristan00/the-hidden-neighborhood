//! Helpers for the crate's unit tests: claims over rectangles and a world holding them.

use geo::{Coord, LineString, MultiPolygon, Polygon};
use map::claims::{ByKind, Claim, Geom};
use map::ledger::Ledger;
use observe::world::{Place, World};
use serde_json::Value;

pub fn rect(kind: &str, fid: &str, x0: f64, y0: f64, x1: f64, y1: f64, attrs: &[(&str, Value)]) -> Claim {
    let r = vec![Coord { x: x0, y: y0 }, Coord { x: x1, y: y0 }, Coord { x: x1, y: y1 }, Coord { x: x0, y: y1 }, Coord { x: x0, y: y0 }];
    Claim { source: "test".into(), unit: format!("test-{kind}"), fid: fid.into(), kind: kind.into(), geom: Geom::Area(MultiPolygon::new(vec![Polygon::new(LineString::new(r), vec![])])), attrs: attrs.iter().map(|(k, v)| (k.to_string(), v.clone())).collect(), priority: 0, attrs_only: false }
}

pub fn point(kind: &str, fid: &str, x: f64, y: f64, attrs: &[(&str, Value)]) -> Claim {
    Claim { source: "test".into(), unit: format!("test-{kind}"), fid: fid.into(), kind: kind.into(), geom: Geom::Point(Coord { x, y }), attrs: attrs.iter().map(|(k, v)| (k.to_string(), v.clone())).collect(), priority: 0, attrs_only: false }
}

pub fn world(facts: Vec<Claim>) -> World {
    map::defs::init(&map::defs::test_root());
    World::new(Place { lat: 45.0, lon: 3.0, half: 200.0, label: "test".into() }, ByKind::new(facts), vec![], Ledger::default())
}
