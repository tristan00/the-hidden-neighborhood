//! Tests of the crate (the module is compiled for tests only; the attribute below marks where the
//! rules scanner stops reading).
#[cfg(test)]
use super::*;
use map::schema::{Shrub, Tree};

fn tree(form: &str, leaf: &str) -> Tree {
    Tree { p: [0.0, 0.0], height: 10.0, crown: 6.0, crown_base: 3.0, leaf: leaf.into(), species: String::new(), genus: String::new(), leaf_cycle: String::new(), trunk: 0.0, form: form.into(), form_from: String::new(), profile: vec![], source: String::new(), inferred: false, filled_by: String::new() }
}

fn draw(trees: Vec<Tree>, shrubs: Vec<Shrub>, ground: Option<&Grid>) -> Vec<Piece> {
    map::defs::init(&map::defs::test_root());
    pieces(&Map { trees, shrubs, ..Default::default() }, ground).unwrap()
}

fn extent(m: &render_kit::Mesh) -> ([f32; 3], [f32; 3]) {
    m.bounds().unwrap()
}

#[test]
fn crowns_take_their_size_and_form() {
    for form in ["round", "conical", "columnar", "vase", "spreading", "weeping", "", "unknown_form_name"] {
        let p = draw(vec![tree(form, "broadleaved")], vec![], None);
        assert_eq!(p[0].material, "bark");
        let (lo, hi) = extent(&p[1].mesh);
        assert!((hi[2] - 10.0).abs() < 1e-5 && (lo[2] - 3.0).abs() < 1e-5, "{form}: crown from its base to the top");
        assert!(hi[0] <= 3.0 + 1e-5 && hi[0] > 2.0, "{form}: crown radius at most half the crown");
        let (_, bark) = extent(&p[0].mesh);
        assert!((bark[2] - 6.5).abs() < 1e-5, "{form}: trunk to the crown's middle");
    }
}

#[test]
fn needles_are_darker_and_palms_have_fronds() {
    let p = draw(vec![tree("", "needleleaved"), tree("", "broadleaved")], vec![], None);
    let cols: std::collections::BTreeSet<_> = p[1].mesh.colours.iter().collect();
    assert_eq!(cols.len(), 2, "needle-leaved crowns darkened");
    let p = draw(vec![tree("palm", "broadleaved")], vec![], None);
    let (_, bark) = extent(&p[0].mesh);
    assert!((bark[2] - 10.0).abs() < 1e-5, "a palm's trunk reaches its top");
    let (lo, hi) = extent(&p[1].mesh);
    assert!(hi[0] <= 3.0 + 1e-5 && lo[2] < 10.0, "fronds out to the crown radius, tips hanging");
}

#[test]
fn trees_stand_on_the_ground_and_shrubs_are_prisms() {
    let g = Grid { cell: 10.0, x0: -10.0, y0: -10.0, nx: 3, ny: 3, z: vec![7.0; 9] };
    let sq = vec![[5.0, 5.0], [7.0, 5.0], [7.0, 7.0], [5.0, 7.0], [5.0, 5.0]];
    let p = draw(vec![tree("round", "broadleaved")], vec![Shrub { rings: vec![sq], height: 1.5, source: String::new(), inferred: false, filled_by: String::new() }], Some(&g));
    let (lo, _) = extent(&p[0].mesh);
    assert!((lo[2] - 7.0).abs() < 1e-5);
    let shrub_top = p[1].mesh.positions.iter().filter(|v| v[0] >= 5.0).map(|v| v[2]).fold(f32::MIN, f32::max);
    assert!((shrub_top - 8.5).abs() < 1e-5);
}
