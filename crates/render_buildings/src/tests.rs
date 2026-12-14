//! Tests of the crate (the module is compiled for tests only; the attribute below marks where the
//! rules scanner stops reading).
#[cfg(test)]
use super::*;
use map::schema::{Door, Part};

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<Pt> {
    vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1], [x0, y0]]
}

fn house(roof: &str) -> Building {
    Building { rings: vec![rect(0.0, 0.0, 12.0, 8.0)], base: 0.0, eave: 6.0, ridge: 9.0, levels: 2.0, roof: roof.into(), roof_dir: [1.0, 0.0], roof_material: "tile".into(), wall_material: "brick".into(), ..Default::default() }
}

fn draw(bs: Vec<Building>) -> BTreeMap<String, render_kit::Mesh> {
    map::defs::init(&map::defs::test_root());
    let m = Map { buildings: bs, ..Default::default() };
    pieces(&m, None).unwrap().into_iter().map(|p| (p.material, p.mesh)).collect()
}

fn top(m: &render_kit::Mesh) -> f32 {
    m.positions.iter().map(|v| v[2]).fold(f32::MIN, f32::max)
}

#[test]
fn every_roof_form_reaches_the_ridge() {
    map::defs::init(&map::defs::test_root());
    let roofs = forms::Roofs::load().unwrap();
    for name in roofs.form.keys() {
        let p = draw(vec![house(name)]);
        let want = if roofs.form(name).kind == "flat" { 6.0 } else { 9.0 };
        // over the footprint, or at the walls' top (past the walls a shed's eaves keep rising)
        let over = p["roof"].positions.iter().filter(|v| v[0] >= 0.0 && v[0] <= 12.0 && v[1] >= 0.0 && v[1] <= 8.0).map(|v| v[2]).fold(top(&p["wall"]), f32::max);
        assert!((over - want).abs() < 1e-4, "{name}: roof top {over} not {want}");
        assert!(top(&p["wall"]) <= want + 1e-4, "{name}: walls stop under the roof");
        // walls start at the base
        assert!(p["wall"].positions.iter().any(|v| v[2] == 0.0));
    }
}

#[test]
fn gable_walls_rise_and_eaves_overhang() {
    let p = draw(vec![house("gabled")]);
    let roofs = forms::Roofs::load().unwrap();
    // gable walls reach the ridge, at the ends of the ridge (x = 0 and x = 12, y = 4)
    let gable = p["wall"].positions.iter().filter(|v| (v[2] - 9.0).abs() < 1e-4).count();
    assert!(gable > 0, "the gable ends rise to the ridge");
    // the roof reaches out past the walls by the overhang
    let lo = p["roof"].positions.iter().map(|v| v[1]).fold(f32::MAX, f32::min);
    assert!((lo as f64 + roofs.overhang).abs() < 1e-4, "eaves at y = -{}: {lo}", roofs.overhang);
}

#[test]
fn windows_per_storey_and_none_by_doors_or_party_walls() {
    let d = {
        map::defs::init(&map::defs::test_root());
        Defs::load().unwrap()
    };
    let p = draw(vec![house("flat")]);
    // 12 m walls: four bays of 3 m; 8 m walls: two bays of 4 m; two storeys
    let boxes = p["window"].triangles() / 12;
    assert_eq!(boxes, (4 + 2 + 4 + 2) * 2);
    // a neighbour against the east wall: no windows there
    let mut next = house("flat");
    next.rings = vec![rect(12.0, 0.0, 20.0, 8.0)];
    let p = draw(vec![house("flat"), next]);
    let boxes = p["window"].triangles() / 12;
    assert_eq!(boxes, (4 + 2 + 4 + 2) * 2 + (2 + 2 + 2 + 2) * 2 - 2 * 2 * 2, "no windows on the shared wall, from either side");
    // a shop door on the south wall: the ground storey there is shop windows, the door has its
    // windows either side and a sign above
    let mut shop = house("flat");
    shop.doors.push(Door { p: [6.0, 0.0], dir: [0.0, -1.0], width: 1.0, height: 2.2, kind: "shop".into(), inferred: false, filled_by: String::new() });
    let p = draw(vec![shop]);
    assert_eq!(p["door"].triangles(), 12);
    assert_eq!(p["sign"].triangles(), 12);
    let shop_bays = (12.0 / (d.shop.window_width + d.shop.pier)).floor() as usize;
    let near_door = (0..shop_bays).filter(|q| {
        let c = (*q as f64 + 0.5) * 12.0 / shop_bays as f64;
        let w = 12.0 / shop_bays as f64 - d.shop.pier;
        (c - 6.0).abs() < 0.5 + d.shop.window_width + w / 2.0 + d.windows.door_clear
    });
    let want = (4 + 2 + 4 + 2) * 2 - 4 + (shop_bays - near_door.count()) + 2;
    assert_eq!(p["window"].triangles() / 12, want);
}

#[test]
fn parts_are_drawn_instead_of_the_outline() {
    let mut b = house("flat");
    let part = |x0: f64, x1: f64, eave: f64| Part { rings: vec![rect(x0, 0.0, x1, 8.0)], base: 0.0, eave, ridge: eave, levels: 1.0, roof: "flat".into(), roof_dir: [1.0, 0.0], roof_material: String::new(), roof_colour: vec![], wall_material: String::new(), wall_colour: vec![], source: String::new(), inferred: vec![] };
    b.parts = vec![part(0.0, 6.0, 4.0), part(6.0, 12.0, 20.0)];
    let p = draw(vec![b]);
    assert!((top(&p["roof"]) - 20.0).abs() < 1e-4, "the tower's roof");
    let roofs: Vec<f32> = p["roof"].positions.iter().map(|v| v[2]).collect();
    assert!(roofs.contains(&4.0) && !roofs.contains(&6.0), "the parts' roofs, not the outline's");
}
