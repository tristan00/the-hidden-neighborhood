//! Tests of the crate (the module is compiled for tests only; the attribute below marks where the
//! rules scanner stops reading).
#[cfg(test)]
use super::*;
use map::schema::{Curb, Marking, Meta, Rail, Surface};

fn square(x0: f64, y0: f64, s: f64) -> Vec<[f64; 2]> {
    vec![[x0, y0], [x0 + s, y0], [x0 + s, y0 + s], [x0, y0 + s], [x0, y0]]
}

fn map() -> Map {
    map::defs::init(&map::defs::test_root());
    let mut m = Map { meta: Meta { half_size: 50.0, curb_height: 0.15, ..Default::default() }, ..Default::default() };
    m.surfaces.push(Surface { kind: "asphalt".into(), rings: vec![square(0.0, 0.0, 10.0)], lot: None, inferred: false, source: String::new(), lift: 0.0, filled_by: String::new(), material: String::new() });
    m.surfaces.push(Surface { kind: "walk".into(), rings: vec![square(0.0, 10.0, 2.0)], lot: None, inferred: false, source: String::new(), lift: 0.15, filled_by: String::new(), material: String::new() });
    m.curbs.push(Curb { line: vec![[0.0, 10.0], [10.0, 10.0]], height: 0.0, lowered: false, inferred: false, filled_by: String::new() });
    m.curbs.push(Curb { line: vec![[0.0, 20.0], [10.0, 20.0]], height: 0.0, lowered: true, inferred: false, filled_by: String::new(), material: String::new() });
    m.markings.push(Marking { kind: "centre".into(), line: vec![[0.0, 5.0], [10.0, 5.0]], width: 0.1, dash: [3.0, 3.0], color: "white".into(), inferred: false, filled_by: String::new(), material: String::new() });
    m.rails.push(Rail { kind: "tram".into(), line: vec![[0.0, 2.0], [10.0, 2.0]], gauge: 1.435, in_street: true, inferred: false });
    m
}

#[test]
fn the_ground_has_every_layer() {
    let m = map();
    let p = pieces(&m, None).unwrap();
    let names: Vec<&str> = p.iter().map(|p| p.material.as_str()).collect();
    assert_eq!(names, ["curb", "ground", "marking", "rail"]);
    for piece in &p {
        assert!(MATERIALS.contains(&piece.material.as_str()));
    }
    // the map square and the land beyond: two quads; the asphalt square: two triangles; the
    // sidewalk: its top and four edges
    let ground = &p[1].mesh;
    assert_eq!(ground.triangles(), 2 + 2 + 2 + 2 + 4 * 2);
    // the raised curb as high as the map's curb height, the lowered one at lowered_height
    let curb = &p[0].mesh;
    let top = |y: f32| curb.positions.iter().filter(|v| v[1] > y - 1.0 && v[1] < y + 1.0).map(|v| v[2]).fold(0.0f32, f32::max);
    assert!((top(10.0) - 0.15).abs() < 1e-6);
    let lowered: f64 = map::defs::raw("render/curbs").unwrap()["lowered_height"].as_float().unwrap();
    assert!((top(20.0) as f64 - lowered).abs() < 1e-6);
    // a 10 m line dashed 3 on 3 off: dashes at 0-3 and 6-9, two triangles each
    assert_eq!(p[2].mesh.triangles(), 4);
    // two rail heads
    assert_eq!(p[3].mesh.triangles(), 4);
}

#[test]
fn draped_on_terrain() {
    let m = map();
    let g = Grid { cell: 25.0, x0: -50.0, y0: -50.0, nx: 5, ny: 5, z: (0..25).map(|k| (k % 5) as f32).collect() };
    let p = pieces(&m, Some(&g)).unwrap();
    let ground = &p[1].mesh;
    // the land beyond the square stays at the lowest ground (0) minus a layer step; the square
    // follows the slope up to 4 m
    let hi = ground.positions.iter().map(|v| v[2]).fold(f32::MIN, f32::max);
    assert!((hi - 4.0).abs() < 1e-3, "{hi}");
}
