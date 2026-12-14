//! Tests of the crate (the module is compiled for tests only; the attribute below marks where the
//! rules scanner stops reading).
#[cfg(test)]
use super::*;
use map::schema::{Barrier, BarrierBase, Gate, Prop, Wire};
use std::collections::BTreeMap;

fn barrier(form: &str, kind: &str) -> Barrier {
    Barrier { kind: kind.into(), material: "wood".into(), line: vec![[0.0, 0.0], [10.0, 0.0]], height: 1.2, gates: vec![], lot: None, inferred: false, source: String::new(), form: form.into(), base: None, thickness: None, see_through: None, attr_src: BTreeMap::new(), filled_by: String::new() }
}

fn draw(m: Map) -> BTreeMap<String, render_kit::Mesh> {
    map::defs::init(&map::defs::test_root());
    pieces(&m, None).unwrap().into_iter().map(|p| (p.material, p.mesh)).collect()
}

#[test]
fn every_form_is_drawn_to_its_height() {
    map::defs::init(&map::defs::test_root());
    let forms: Vec<String> = map::defs::raw("render/barriers").unwrap()["form"].as_table().unwrap().keys().cloned().collect();
    assert!(forms.len() > 1);
    for f in forms.into_iter().chain(["unknown".to_string()]) {
        let p = draw(Map { barriers: vec![barrier(&f, "fence")], ..Default::default() });
        let (lo, hi) = p["barrier"].bounds().unwrap();
        assert_eq!(lo[2], 0.0, "{f}");
        assert!(hi[2] >= 1.2 - 1e-5 && hi[2] < 1.4, "{f}: top {}", hi[2]);
        assert!(lo[0] >= -0.5 && hi[0] <= 10.5, "{f}: along its line");
    }
}

#[test]
fn gates_plinths_props_and_wires() {
    let mut b = barrier("railing", "fence");
    b.gates.push(Gate { from: 4.0, to: 6.0, vehicle: false, inferred: false, filled_by: String::new() });
    b.base = Some(BarrierBase { height: 0.4, material: "brick".into() });
    let props = vec![
        Prop { kind: "street_lamp".into(), p: [0.0, 5.0], yaw: 0.0, height: 6.0, text: String::new(), source: String::new(), inferred: false, attrs: Default::default(), filled_by: String::new() },
        Prop { kind: "no_such_kind".into(), p: [3.0, 5.0], yaw: 0.0, height: 1.0, text: String::new(), source: String::new(), inferred: false, attrs: Default::default(), filled_by: String::new() },
    ];
    let wires = vec![Wire { kind: "power".into(), line: vec![[0.0, 8.0], [10.0, 8.0]], height: 7.0, source: String::new(), filled_by: String::new() }];
    let p = draw(Map { barriers: vec![b], props, wires, ..Default::default() });
    let (lo, hi) = p["gate"].bounds().unwrap();
    assert!((lo[0] - 4.0).abs() < 0.1 && (hi[0] - 6.0).abs() < 0.1, "the gate spans 4-6 m");
    // the plinth is brick-coloured, the railing over it wood
    assert_eq!(p["barrier"].colours.iter().collect::<std::collections::BTreeSet<_>>().len(), 2);
    // the lamp's arm reaches north (yaw 0) over the way it faces
    let (_, hi) = p["prop"].bounds().unwrap();
    assert!(hi[1] > 6.5 && (hi[2] - 6.0).abs() < 1e-5);
    let (lo, hi) = p["wire"].bounds().unwrap();
    assert!(lo[2] < 7.0 && hi[2] > 7.0);
}
