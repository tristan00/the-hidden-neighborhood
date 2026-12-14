//! Tests of the crate (the module is compiled for tests only; the attribute below marks where the
//! rules scanner stops reading).
#[cfg(test)]
use super::*;
use map::game::Den;
use map::schema::{Barrier, BarrierBase, Gate, Prop, Wire};
use std::collections::BTreeMap;

fn barrier(form: &str, kind: &str) -> Barrier {
    Barrier { kind: kind.into(), material: "wood".into(), line: vec![[0.0, 0.0], [10.0, 0.0]], height: 1.2, gates: vec![], lot: None, inferred: false, source: String::new(), form: form.into(), base: None, thickness: None, see_through: None, attr_src: BTreeMap::new(), filled_by: String::new(), ..Default::default() }
}

fn prop(kind: &str, text: &str, p: [f64; 2], h: f64) -> Prop {
    Prop { kind: kind.into(), p, yaw: 0.0, height: h, text: text.into(), source: String::new(), inferred: false, attrs: Default::default(), filled_by: String::new() }
}

fn draw(m: Map) -> BTreeMap<String, render_kit::Mesh> {
    map::defs::init(&map::defs::test_root());
    let mut out: BTreeMap<String, render_kit::Mesh> = BTreeMap::new();
    for mut p in pieces(&m, None).unwrap() {
        out.entry(p.material).or_default().append(&mut p.mesh);
    }
    out
}

#[test]
fn every_form_is_drawn_to_its_height() {
    map::defs::init(&map::defs::test_root());
    let forms: Vec<String> = map::defs::raw("render/barriers").unwrap()["form"].as_table().unwrap().keys().cloned().collect();
    assert!(forms.len() > 1);
    for f in forms.into_iter().chain(["unknown".to_string()]) {
        let p = draw(Map { barriers: vec![barrier(&f, "fence")], ..Default::default() });
        if plant_form(&f).unwrap() {
            assert!(p.is_empty(), "{f}: a plant, drawn by render_plants");
            continue;
        }
        let (lo, hi) = p["barrier"].bounds().unwrap();
        let footing = map::defs::raw("render/barriers").unwrap()["footing"].as_float().unwrap() as f32;
        assert!((lo[2] + footing).abs() < 1e-5 || lo[2] == 0.0, "{f}: from its footing");
        assert!(hi[2] >= 1.2 - 1e-5 && hi[2] < 1.4, "{f}: top {}", hi[2]);
        assert!(lo[0] >= -0.5 && hi[0] <= 10.5, "{f}: along its line");
    }
}

#[test]
fn unknown_forms_are_neutral_and_as_thick_as_measured() {
    let mut b = barrier("unknown", "barrier");
    b.thickness = Some(0.4);
    b.material = "unknown".into();
    let p = draw(Map { barriers: vec![b], ..Default::default() });
    let (lo, hi) = p["barrier"].bounds().unwrap();
    assert!((hi[1] - lo[1] - 0.4).abs() < 1e-5, "the measured thickness");
    assert!(p["barrier"].colours.iter().all(|c| *c == [128, 128, 128]), "the unstated colour");
}

#[test]
fn gates_plinths_props_and_wires() {
    let mut b = barrier("railing", "fence");
    b.gates.push(Gate { from: 4.0, to: 6.0, vehicle: false, inferred: false, filled_by: String::new() });
    b.base = Some(BarrierBase { height: 0.4, material: "brick".into() });
    let props = vec![prop("street_lamp", "", [0.0, 5.0], 6.0), prop("no_such_kind", "", [3.0, 5.0], 1.0), prop("stop_sign", "stop", [6.0, 5.0], 2.2), prop("furniture", "picnic_table", [9.0, 5.0], 0.0)];
    let wires = vec![Wire { kind: "power".into(), line: vec![[0.0, 8.0], [10.0, 8.0]], height: 7.0, source: String::new(), filled_by: String::new() }];
    let p = draw(Map { barriers: vec![b], props, wires, ..Default::default() });
    // the plinth is brick-coloured, the railing and its gate leaf wood
    let cols: std::collections::BTreeSet<_> = p["barrier"].colours.iter().collect();
    assert_eq!(cols.len(), 2);
    // a gate leaf fills the opening at 4-6 m: barrier faces there, over the plinth's height
    assert!(p["barrier"].positions.iter().any(|v| v[0] > 4.5 && v[0] < 5.5 && v[2] > 1.0));
    // the lamp stands 6 m; the stop sign's octagon is red and lettered
    let (_, hi) = p["prop"].bounds().unwrap();
    assert!((hi[2] - 6.07).abs() < 0.1, "{hi:?}");
    assert!(p["sign"].colours.contains(&[187, 30, 16]) && p["sign"].colours.contains(&[241, 240, 234]));
    // the picnic table drawn by its typed row (wood), the unknown kind as the neutral marker
    assert!(p["prop"].colours.contains(&[140, 105, 70]) && p["prop"].colours.contains(&[128, 128, 128]));
    // the wire sags under its height between its ends
    let (lo, hi) = p["wire"].bounds().unwrap();
    assert!(lo[2] < 7.0 - 0.15 && hi[2] > 7.0 - 0.01 && hi[2] < 7.01);
}

#[test]
fn every_row_draws_and_dens_show() {
    map::defs::init(&map::defs::test_root());
    let kit = kit::load().unwrap();
    assert!(kit.table.kind.len() > 100);
    let game = GameLayer { dens: vec![Den { species: "squirrel".into(), kind: "drey".into(), p: [0.0, 0.0], z: 8.0, ..Default::default() }], ..Default::default() };
    let p = game_pieces(&game, None).unwrap();
    let (lo, _) = p[0].mesh.bounds().unwrap();
    assert!((lo[2] - 8.0).abs() < 1e-5, "a drey up in its tree");
}

#[test]
fn observed_cars_are_drawn_as_bodies_of_their_size() {
    let mut m = Map::default();
    let mut car = prop("car", "", [0.0, 0.0], 0.0);
    car.attrs.insert("length".into(), "4.5".into());
    car.attrs.insert("width".into(), "1.8".into());
    m.props.push(car);
    let p = draw(m);
    let (lo, hi) = p["vehicle"].bounds().unwrap();
    // facing north (yaw 0): 4.5 m along y, 1.8 m across x
    assert!((hi[1] - lo[1] - 4.5).abs() < 0.1 && hi[0] - lo[0] <= 1.85, "{lo:?} {hi:?}");
    assert!(!p.contains_key("prop"), "a car is not also drawn as an unknown prop");
}
