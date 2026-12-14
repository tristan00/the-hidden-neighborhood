//! Tests of the crate (the module is compiled for tests only; the attribute below marks where the
//! rules scanner stops reading).
#[cfg(test)]
use super::*;
use map::schema::{Bridge, Curb, Map, Marking, Meta, Rail, Surface};
use render_kit::{Grid, Mesh};
use std::collections::BTreeMap;

fn square(x0: f64, y0: f64, s: f64) -> Vec<[f64; 2]> {
    vec![[x0, y0], [x0 + s, y0], [x0 + s, y0 + s], [x0, y0 + s], [x0, y0]]
}

fn surface(kind: &str, ring: Vec<[f64; 2]>, lift: f64) -> Surface {
    Surface { kind: kind.into(), rings: vec![ring], lot: None, inferred: false, source: String::new(), lift, area_use: String::new(), filled_by: String::new(), material: String::new(), colour: Vec::new() }
}

fn curb(line: Vec<[f64; 2]>, height: f64, lowered: bool) -> Curb {
    Curb { line, height, lowered, inferred: false, filled_by: String::new() }
}

fn map() -> Map {
    map::defs::init(&map::defs::test_root());
    let mut m = Map { meta: Meta { half_size: 50.0, ..Default::default() }, ..Default::default() };
    m.surfaces.push(surface("asphalt", square(0.0, 0.0, 10.0), 0.0));
    m.surfaces.push(surface("walk", square(0.0, 10.0, 2.0), 0.15));
    m.surfaces.push(surface("no_such_kind", square(20.0, 0.0, 2.0), 0.0));
    m.curbs.push(curb(vec![[0.0, 10.0], [10.0, 10.0]], 0.15, false));
    m.curbs.push(curb(vec![[10.0, 10.0], [12.0, 10.0]], 0.013, true));
    m.markings.push(Marking { kind: "centre".into(), line: vec![[0.0, 5.0], [10.0, 5.0]], width: 0.1, dash: [3.0, 3.0], color: "white".into(), inferred: false, filled_by: String::new(), attrs: Default::default() });
    m.rails.push(Rail { kind: "tram".into(), line: vec![[0.0, 2.0], [10.0, 2.0]], gauge: 1.435, in_street: true, inferred: false });
    m
}

fn by_material(m: &Map, g: Option<&Grid>) -> BTreeMap<String, Mesh> {
    pieces(m, g).unwrap().into_iter().map(|p| (p.material, p.mesh)).collect()
}

fn top_near(m: &Mesh, x: f32) -> f32 {
    m.positions.iter().filter(|v| (v[0] - x).abs() < 0.05).map(|v| v[2]).fold(f32::MIN, f32::max)
}

#[test]
fn surfaces_take_their_materials_and_unknown_kinds_are_neutral() {
    let p = by_material(&map(), None);
    for k in p.keys() {
        assert!(MATERIALS.contains(&k.as_str()), "{k}");
    }
    assert!(p.contains_key("asphalt") && p.contains_key("paving"));
    // the unknown kind lies in the ground material, in the unstated grey like the bare square
    let grey: [u8; 3] = [150, 150, 146];
    assert!(p["ground"].colours.contains(&grey));
    // a 10 m line dashed 3 on 3 off: dashes at 0-3 and 6-9, two triangles each
    assert_eq!(p["marking"].triangles(), 4);
    // two rail heads and their grooves
    assert_eq!(p["rail"].triangles(), 8);
}

#[test]
fn kerbs_are_as_high_as_stated_and_slope_to_a_dropped_kerb() {
    let p = by_material(&map(), None);
    let c = &p["curb"];
    assert!((top_near(c, 0.0) - 0.15).abs() < 1e-5, "raised");
    assert!((top_near(c, 12.0) - 0.013).abs() < 1e-5, "lowered");
    // the flare: full height until 1.5 m from the end, then down to the lowered kerb's height
    assert!((top_near(c, 8.5) - 0.15).abs() < 1e-5);
    assert!((top_near(c, 10.0) - 0.013).abs() < 1e-5);
}

#[test]
fn bridges_and_tracks_on_their_bed() {
    let mut m = map();
    m.rails[0].in_street = false;
    m.bridges.push(Bridge { kind: "bridge".into(), rings: vec![square(30.0, 0.0, 5.0)], ..Default::default() });
    let p = by_material(&m, None);
    assert!(p["sleeper"].triangles() > 0 && p["ballast"].triangles() > 0);
    assert!(p["rail"].bounds().unwrap().1[2] > 0.5, "rails on sleepers on ballast");
    assert!(p["bridge"].triangles() >= 2 + 4 * 2);
}

#[test]
fn draped_on_terrain() {
    let m = map();
    let g = Grid { cell: 25.0, x0: -50.0, y0: -50.0, nx: 5, ny: 5, z: (0..25).map(|k| (k % 5) as f32).collect() };
    let p = by_material(&m, Some(&g));
    // the square follows the slope up to 4 m, the land beyond stays under the lowest ground
    let hi = p["ground"].positions.iter().map(|v| v[2]).fold(f32::MIN, f32::max);
    let lo = p["ground"].positions.iter().map(|v| v[2]).fold(f32::MAX, f32::min);
    assert!((hi - 4.0).abs() < 1e-3 && lo < 0.0, "{hi} {lo}");
    // the asphalt lies on the slope, its normals the ground's (smooth), so they differ across it
    let n = &p["asphalt"].normals;
    assert!(n.iter().any(|v| (v[0] - n[0][0]).abs() > 1e-3) || n.iter().all(|v| v[2] < 1.0));
}

#[test]
fn a_deck_with_heights_stands_at_them_with_its_parapets() {
    let mut m = map();
    // a 20 m bridge 4 m wide along x, its deck 6 m over flat ground, a solid parapet 1 m high
    let ring = vec![[40.0, -2.0], [60.0, -2.0], [60.0, 2.0], [40.0, 2.0], [40.0, -2.0]];
    let line = vec![[40.0, 0.0], [60.0, 0.0]];
    m.bridges.push(Bridge { kind: "bridge".into(), rings: vec![ring], line: line.clone(), deck: vec![6.0, 6.0], parapet: "parapet".into(), parapet_height: 1.0, ..Default::default() });
    m.rails.push(Rail { kind: "rail".into(), line, gauge: 1.435, in_street: false, inferred: false });
    let g = Grid { cell: 50.0, x0: -100.0, y0: -100.0, nx: 5, ny: 5, z: vec![0.0; 25] };
    let p = by_material(&m, Some(&g));
    let (lo, hi) = p["bridge"].bounds().unwrap();
    assert!((hi[2] - 7.0).abs() < 1e-3, "parapet top 1 m over the 6 m deck: {hi:?}");
    assert!(lo[2] < 6.0 && lo[2] > 4.0, "the deck's underside: {lo:?}");
    // the parapets run along the sides only: nothing stands over the deck's ends' middle
    let over_end = p["bridge"].positions.iter().any(|v| (v[0] - 40.0).abs() < 1e-3 && v[1].abs() < 1.0 && v[2] > 6.5);
    assert!(!over_end);
}
