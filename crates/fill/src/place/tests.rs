//! Tests (the module is compiled for tests only; the attribute below marks where the rules
//! scanner stops reading).
#[cfg(test)]
use super::*;
use map::ledger::Ledger;
use map::schema::{Map, Prop, Street};

fn street(y: f64) -> Street {
    Street { class: "pedestrian".into(), line: vec![[0.0, y], [200.0, y]], half: [3.0, 3.0], sidewalk: [2.0, 2.0], ..Default::default() }
}

fn bench(x: f64, y: f64) -> Prop {
    Prop { kind: "bench".into(), p: [x, y], yaw: 0.0, height: 0.5, text: String::new(), source: "osm".into(), inferred: false, attrs: Default::default(), filled_by: String::new() }
}

fn row() -> Row {
    toml::from_str(
        r#"
        name = "bench"
        emit = "prop"
        anchor = "street_edge"
        at = { line = "kit" }
        observed = ["bench"]
        reach = 5.0
        probe = 5.0
        min_samples = 10
        why = "test"
        "#,
    )
    .unwrap()
}

#[test]
fn place_fills_at_the_measured_spacing_and_never_duplicates() {
    map::defs::init(&map::defs::test_root());
    let mut m = Map::default();
    m.meta.half_size = 1000.0;
    m.streets.push(street(0.0));
    m.streets.push(street(100.0));
    // ten observed benches on the first street's left kit line, every 20 m
    let kit = 3.0 + crate::anchor::street::def().kit_into_walk;
    for k in 0..10 {
        m.props.push(bench(10.0 + 20.0 * k as f64, kit));
    }
    let mut l = Ledger::default();
    let mut c = Ctx { map: &mut m, ledger: &mut l, country: None };
    let mut check = Check::new(c.map);
    let got = place_row(&mut c, &row(), &mut check, &BTreeMap::new()).unwrap();
    assert!(!got.is_empty());
    // measured: the first street's 400 m of kit line (both sides) over 10 benches
    assert_eq!(l.params["fill/place bench/spacing"].how, "measured");
    let filled: Vec<&Prop> = m.props.iter().filter(|p| p.filled_by == "place").collect();
    assert_eq!(filled.len(), got.len());
    for f in &filled {
        for o in m.props.iter().filter(|p| p.filled_by.is_empty()) {
            assert!(gx::dist(common::p(f.p), common::p(o.p)) > 5.0, "a filled bench next to an observed one");
        }
    }
    // the observed side of the first street gets none; its other side and the second street do
    assert!(filled.iter().all(|f| (f.p[1] - kit).abs() > 1.0));
    assert!(filled.iter().any(|f| f.p[1] > 50.0));
}

#[test]
fn place_uses_a_default_only_where_its_source_covers_the_place() {
    map::defs::init(&map::defs::test_root());
    let mut r = row();
    r.default = vec![toml::from_str(r#"value = 50.0
source = "test"
coverage = ["USA"]"#).unwrap()];
    for (country, expect) in [(None, false), (Some("USA".to_string()), true)] {
        let mut m = Map::default();
        m.meta.half_size = 1000.0;
        m.streets.push(street(0.0));
        let mut l = Ledger::default();
        let mut c = Ctx { map: &mut m, ledger: &mut l, country };
        let mut check = Check::new(c.map);
        let got = place_row(&mut c, &r, &mut check, &BTreeMap::new()).unwrap();
        assert_eq!(!got.is_empty(), expect);
    }
}
