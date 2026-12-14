//! Tests of the crate (the module is compiled for tests only; the attribute below marks where the
//! rules scanner stops reading).
#[cfg(test)]
use super::*;
use map::layers::Opening;
use map::schema::Part;
use render_kit::{Mesh, Pt};

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<Pt> {
    vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1], [x0, y0]]
}

fn house(roof: &str) -> Building {
    Building { rings: vec![rect(0.0, 0.0, 12.0, 8.0)], base: 0.0, eave: 6.0, ridge: 9.0, levels: 2.0, roof: roof.into(), roof_dir: [1.0, 0.0], roof_material: "tile".into(), wall_material: "brick".into(), overhang: Some(0.4), ..Default::default() }
}

fn draw(bs: Vec<Building>) -> BTreeMap<String, Mesh> {
    map::defs::init(&map::defs::test_root());
    let m = Map { buildings: bs, ..Default::default() };
    // by role: "wall/brick" is a wall
    let mut out: BTreeMap<String, Mesh> = BTreeMap::new();
    for p in pieces(&m, None).unwrap() {
        let role = p.material.split('/').next().unwrap_or_default().to_string();
        let e = out.entry(role).or_default();
        e.positions.extend(p.mesh.positions);
        e.normals.extend(p.mesh.normals);
        e.uvs.extend(p.mesh.uvs);
        e.colours.extend(p.mesh.colours);
    }
    out
}

#[test]
fn walls_and_roofs_name_their_material() {
    map::defs::init(&map::defs::test_root());
    let m = Map { buildings: vec![house("gabled")], ..Default::default() };
    let keys: Vec<String> = pieces(&m, None).unwrap().into_iter().map(|p| p.material).collect();
    assert!(keys.contains(&"wall/brick".to_string()) && keys.contains(&"roof/tile".to_string()), "{keys:?}");
    assert_eq!(crate::body::key("wall", ""), "wall/unknown");
}

fn top(m: &Mesh) -> f32 {
    m.positions.iter().map(|v| v[2]).fold(f32::MIN, f32::max)
}

fn area(m: &Mesh) -> f64 {
    m.positions
        .chunks(3)
        .map(|t| {
            let (a, b, c) = (t[0].map(f64::from), t[1].map(f64::from), t[2].map(f64::from));
            let (u, v) = ([b[0] - a[0], b[1] - a[1], b[2] - a[2]], [c[0] - a[0], c[1] - a[1], c[2] - a[2]]);
            let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
            (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt() / 2.0
        })
        .sum()
}

#[test]
fn every_roof_form_reaches_the_ridge() {
    map::defs::init(&map::defs::test_root());
    let roofs = forms::Roofs::load().unwrap();
    for (name, form) in &roofs.form {
        let p = draw(vec![house(name)]);
        let want = if form.kind == "flat" { 6.0 } else { 9.0 };
        // over the footprint, or at the walls' top (past the walls a shed's eaves keep rising)
        let over = p["roof"].positions.iter().filter(|v| v[0] >= 0.0 && v[0] <= 12.0 && v[1] >= 0.0 && v[1] <= 8.0).map(|v| v[2]).fold(top(&p["wall"]), f32::max);
        assert!((over - want).abs() < 1e-4, "{name}: roof top {over} not {want}");
        assert!(top(&p["wall"]) <= want + 1e-4, "{name}: walls stop under the roof");
        assert!(p["wall"].positions.iter().any(|v| v[2] == 0.0), "{name}: walls start at the base");
    }
}

#[test]
fn gable_walls_rise_and_eaves_reach_as_far_as_the_map_says() {
    let p = draw(vec![house("gabled")]);
    let gable = p["wall"].positions.iter().filter(|v| (v[2] - 9.0).abs() < 1e-4).count();
    assert!(gable > 0, "the gable ends rise to the ridge");
    let lo = p["roof"].positions.iter().map(|v| v[1]).fold(f32::MAX, f32::min);
    assert!((lo + 0.4).abs() < 1e-4, "eaves at y = -0.4: {lo}");
    // a fascia: the roof's edge is `thickness` deep where it reaches past the walls
    let t = forms::Roofs::load().unwrap().thickness as f32;
    let eave_low = p["roof"].positions.iter().filter(|v| (v[1] + 0.4).abs() < 1e-4).map(|v| v[2]).fold(f32::MAX, f32::min);
    let eave_high = p["roof"].positions.iter().filter(|v| (v[1] + 0.4).abs() < 1e-4).map(|v| v[2]).fold(f32::MIN, f32::max);
    assert!(eave_high - eave_low >= t - 1e-4);
    // none where the map gives none
    let mut b = house("gabled");
    b.overhang = None;
    let p = draw(vec![b]);
    assert!(p["roof"].positions.iter().all(|v| v[1] >= -1e-6));
}

#[test]
fn openings_are_cut_through_the_wall_with_their_reveal() {
    let mut b = house("flat");
    let plain = area(&draw(vec![b.clone()])["wall"]);
    assert!((plain - 40.0 * 6.0).abs() < 1e-3);
    let mut attrs = BTreeMap::new();
    attrs.insert("panes".to_string(), "2x2".to_string());
    attrs.insert("frame_colour".to_string(), "#ffffff".to_string());
    attrs.insert("sill".to_string(), "ledge".to_string());
    b.openings.push(Opening { kind: "window".into(), edge: 0, along: 6.0, sill: 1.0, width: 1.0, height: 1.5, reveal: 0.1, attrs, ..Default::default() });
    let p = draw(vec![b]);
    // the hole is gone from the wall face, the reveal's four faces added
    let want = 40.0 * 6.0 - 1.5 + 2.0 * (1.5 + 1.0) * 0.1;
    assert!((area(&p["wall"]) - want).abs() < 1e-3, "wall {} not {want}", area(&p["wall"]));
    // glass set back in the reveal, a frame and bars, a sill
    let glass_y: Vec<f32> = p["glass"].positions.iter().map(|v| v[1]).collect();
    assert!(glass_y.iter().all(|y| *y > 0.1 - 1e-4), "glass behind the reveal (the wall's face is y = 0, the wall runs in to +y)");
    assert!(p["frame"].triangles() >= 12 * 6, "four frame members and two bars");
    assert!(p.contains_key("trim"));
}

#[test]
fn doors_are_drawn_as_the_map_states_their_leaf() {
    let mut b = house("flat");
    let door = |leaf: &str, along: f64| {
        let mut a = BTreeMap::new();
        a.insert("leaf".to_string(), leaf.to_string());
        a.insert("panels".to_string(), "2x3".to_string());
        a.insert("colour".to_string(), "#5c3c2c".to_string());
        Opening { kind: "door".into(), edge: 0, along, sill: 0.5, width: 0.9, height: 2.0, reveal: 0.1, attrs: a, ..Default::default() }
    };
    b.openings.push(door("panelled", 3.0));
    let p = draw(vec![b.clone()]);
    assert_eq!(p["door"].triangles(), 12 * (1 + 6), "a leaf and six raised panels");
    b.openings = vec![door("plank", 3.0)];
    assert!(draw(vec![b])["door"].triangles() > 12);
}

#[test]
fn the_plinth_stands_under_the_ground_floor() {
    let mut b = house("flat");
    b.floor = Some(0.5);
    let p = draw(vec![b]);
    assert!((top(&p["plinth"]) - 0.5).abs() < 1e-6);
    assert!((area(&p["plinth"]) - 40.0 * 0.5).abs() < 1e-3);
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

#[test]
fn a_dome_rises_from_the_outline_and_light_wells_stay_open() {
    // a round outline: the dome's foot is the outline itself
    let ring: Vec<Pt> = (0..=24).map(|k| {
        let a = std::f64::consts::TAU * (k % 24) as f64 / 24.0;
        [5.0 * a.cos(), 5.0 * a.sin()]
    }).collect();
    let mut b = Building { rings: vec![ring], eave: 6.0, ridge: 10.0, roof: "dome".into(), roof_dir: [1.0, 0.0], ..Default::default() };
    b.roof_material = "metal".into();
    let p = draw(vec![b]);
    assert!((top(&p["roof"]) - 10.0).abs() < 1e-4);
    assert!(p["wall"].positions.iter().all(|v| v[2] <= 6.0 + 1e-4), "the dome starts at the eave all round");
    // a hipped roof over a courtyard and a light well: the roof slopes down to the courtyard only
    let hole = |x0: f64, y0: f64, x1: f64, y1: f64| {
        let mut r = rect(x0, y0, x1, y1);
        r.reverse();
        r
    };
    let mut b = house("hipped");
    b.rings = vec![rect(0.0, 0.0, 40.0, 40.0), hole(2.0, 2.0, 4.0, 4.0), hole(15.0, 15.0, 25.0, 25.0)];
    b.wells = vec![1];
    let p = draw(vec![b]);
    let at_eave = |x0: f32, x1: f32| p["wall"].positions.iter().filter(|v| v[0] >= x0 && v[0] <= x1 && v[1] >= x0 && v[1] <= x1).map(|v| v[2]).fold(f32::MIN, f32::max);
    assert!((at_eave(15.0, 25.0) - 6.0).abs() < 1e-4, "the courtyard's walls stop at the eave");
    assert!(at_eave(2.0, 4.0) > 6.0, "the light well is cut through the sloping roof");
}

#[test]
fn a_map_with_terrain_says_what_ground_each_building_stands_on() {
    map::defs::init(&map::defs::test_root());
    let g = Grid { cell: 10.0, x0: -10.0, y0: -10.0, nx: 4, ny: 4, z: vec![5.0; 16] };
    let m = Map { buildings: vec![house("flat")], ..Default::default() };
    assert!(pieces(&m, Some(&g)).is_err());
    let mut b = house("flat");
    b.ground = Some(5.0);
    let m = Map { buildings: vec![b], ..Default::default() };
    let p = pieces(&m, Some(&g)).unwrap();
    let wall = &p.iter().find(|x| x.material == "wall/brick").unwrap().mesh;
    assert!((top(wall) - 11.0).abs() < 1e-4);
}

#[test]
fn the_facade_dress_has_a_row_to_be_drawn_by() {
    use map::layers::Element;
    map::defs::init(&map::defs::test_root());
    let kit = element::load().unwrap();
    let kinds = ["cornice", "parapet", "string_course", "rustication", "quoins", "corner_board", "dado", "pilaster", "bracket", "rafter_tail", "viga", "vestibule", "dock_bumper", "bollard"];
    let elements = kinds.iter().map(|k| Element { kind: k.to_string(), p: [5.0, 0.0], dir: [0.0, -1.0], z: 1.0, size: [2.0, 0.3, 0.5], ..Default::default() }).collect();
    let bl = Building { elements, ..Default::default() };
    let mut b = Builder::new(None);
    let mut unknown = BTreeMap::new();
    element::draw(&mut b, &bl, &kit, &mut unknown).unwrap();
    assert!(unknown.is_empty(), "{unknown:?}");
    assert!(!b.finish().is_empty());
}

/// a roof the map gives as faces is drawn at the faces' own heights, and the walls reach them
#[test]
fn roof_faces_are_drawn_at_their_heights() {
    let mut b = house("gabled");
    b.overhang = None;
    // two faces of a gable along x, eaves at 6 m, ridge at 9 m over y = 4
    b.roof_faces = vec![
        map::schema::RoofFace { ring: vec![[0.0, 0.0, 6.0], [12.0, 0.0, 6.0], [12.0, 4.0, 9.0], [0.0, 4.0, 9.0]], source: "lidar".into(), inferred: false },
        map::schema::RoofFace { ring: vec![[0.0, 4.0, 9.0], [12.0, 4.0, 9.0], [12.0, 8.0, 6.0], [0.0, 8.0, 6.0]], source: "lidar".into(), inferred: false },
    ];
    let p = draw(vec![b]);
    assert!((top(&p["roof"]) - 9.0).abs() < 1e-4, "ridge at 9: {}", top(&p["roof"]));
    let low = p["roof"].positions.iter().map(|v| v[2]).fold(f32::MAX, f32::min);
    assert!((low - 6.0).abs() < 1e-4, "eaves at 6: {low}");
    assert!((top(&p["wall"]) - 9.0).abs() < 1e-4, "the gable walls rise to the faces");
}
