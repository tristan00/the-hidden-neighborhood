//! Tests of the crate (the module is compiled for tests only; the attribute below marks where the
//! rules scanner stops reading).
#[cfg(test)]
use super::*;
use map::schema::{Barrier, Shrub, Tree};

fn tree(form: &str, leaf: &str, genus: &str) -> Tree {
    Tree { p: [0.0, 0.0], height: 10.0, crown: 6.0, crown_base: 3.0, leaf: leaf.into(), species: String::new(), genus: genus.into(), leaf_cycle: "deciduous".into(), trunk: 0.0, form: form.into(), form_from: String::new(), profile: vec![], source: String::new(), inferred: false, filled_by: String::new() }
}

/// a foliage material: the crown's own ("foliage") or its tufts' cards by leaf shape ("foliage/oval")
fn is_foliage(material: &str) -> bool {
    material == "foliage" || material.starts_with("foliage/")
}

/// the drawn pieces by material, every foliage material under "foliage"
fn draw(trees: Vec<Tree>, shrubs: Vec<Shrub>, ground: Option<&Grid>, leaf: f64) -> std::collections::BTreeMap<String, render_kit::Mesh> {
    map::defs::init(&map::defs::test_root());
    let mut by: std::collections::BTreeMap<String, render_kit::Mesh> = Default::default();
    for mut p in pieces_in_season(&Map { trees, shrubs, ..Default::default() }, ground, Season { leaf, ..Season::SUMMER }).unwrap() {
        let key = if is_foliage(&p.material) { "foliage".to_string() } else { p.material };
        by.entry(key).or_default().append(&mut p.mesh);
    }
    by
}

#[test]
fn every_habit_fills_the_trees_own_size() {
    map::defs::init(&map::defs::test_root());
    let habits: Vec<String> = map::defs::raw("render/trees").unwrap()["habit"].as_table().unwrap().keys().cloned().collect();
    for h in habits.iter().map(String::as_str).chain(["", "no_such_form"]) {
        let p = draw(vec![tree(h, "broadleaved", "")], vec![], None, 1.0);
        let (lo, hi) = p.get("foliage").unwrap_or_else(|| panic!("{h}: no foliage")).bounds().unwrap();
        let reach = hi[0].max(-lo[0]).max(hi[1]).max(-lo[1]);
        assert!(hi[2] <= 10.0 + 1.0 && hi[2] > 8.0, "{h}: top {}", hi[2]);
        assert!(reach <= 3.0 * 1.3 + 0.8 && reach > 1.5, "{h}: spread {reach}");
        assert!(lo[2] >= -1e-6 && p.get("bark").is_none_or(|m| m.bounds().unwrap().0[2] >= -1e-6), "{h}: on the ground");
    }
}

#[test]
fn leaf_off_keeps_fewer_cards_and_shows_twigs() {
    let full = draw(vec![tree("round", "broadleaved", "")], vec![], None, 1.0);
    let bare = draw(vec![tree("round", "broadleaved", "")], vec![], None, 0.2);
    assert!(bare["foliage"].triangles() * 3 < full["foliage"].triangles(), "fewer leaves");
    assert!(bare["bark"].triangles() > full["bark"].triangles(), "twigs out of leaf");
    let mut evergreen = tree("conical", "needleleaved", "");
    evergreen.leaf_cycle = "evergreen".into();
    let a = draw(vec![evergreen.clone()], vec![], None, 1.0);
    let b = draw(vec![evergreen], vec![], None, 0.0);
    assert_eq!(a["foliage"].triangles(), b["foliage"].triangles(), "evergreens keep theirs");
}

#[test]
fn genus_habits_and_stated_trunks() {
    // a fan palm by its genus: a trunk up to its crown, its fans reaching the tree's height
    let p = draw(vec![tree("round", "broadleaved", "Washingtonia")], vec![], None, 1.0);
    assert!((p["foliage"].bounds().unwrap().1[2] - 10.0).abs() < 1e-4 && p["bark"].bounds().unwrap().1[2] > 8.0);
    let mut t = tree("round", "broadleaved", "");
    t.trunk = 0.8;
    let p = draw(vec![t], vec![], None, 1.0);
    let (lo, _) = p["bark"].bounds().unwrap();
    assert!(lo[0] < -0.4 * 1.3, "the stated 0.8 m trunk, flared at its foot");
}

#[test]
fn shrubs_and_hedges_stand_on_the_ground() {
    let g = Grid { cell: 10.0, x0: -10.0, y0: -10.0, nx: 3, ny: 3, z: vec![7.0; 9] };
    let sq = vec![[5.0, 5.0], [9.0, 5.0], [9.0, 9.0], [5.0, 9.0], [5.0, 5.0]];
    let p = draw(vec![], vec![Shrub { rings: vec![sq], height: 1.5, source: String::new(), inferred: false, ..Default::default() }], Some(&g), 1.0);
    let (lo, hi) = p["foliage"].bounds().unwrap();
    assert!((lo[2] - 7.0).abs() < 1e-4 && hi[2] <= 8.5 + 1e-4 && hi[2] > 8.0);
    let hedge = Barrier { kind: "hedge".into(), material: "plant".into(), line: vec![[0.0, 0.0], [10.0, 0.0]], height: 1.8, gates: vec![], lot: None, inferred: false, source: String::new(), form: "hedge".into(), base: None, thickness: Some(0.8), see_through: None, attr_src: Default::default(), filled_by: String::new(), ..Default::default() };
    map::defs::init(&map::defs::test_root());
    let p = pieces(&Map { barriers: vec![hedge], ..Default::default() }, None).unwrap();
    let (lo, hi) = p[0].mesh.bounds().unwrap();
    assert!(hi[1] - lo[1] >= 0.8 - 1e-4 && lo[0] < 0.0 && hi[0] > 10.0, "as thick as measured, past its ends");
}

#[test]
fn autumn_and_blossom_by_genus() {
    map::defs::init(&map::defs::test_root());
    let colours = |genus: &str, s: Season| -> std::collections::BTreeSet<[u8; 3]> {
        let m = Map { trees: vec![tree("round", "broadleaved", genus)], ..Default::default() };
        pieces_in_season(&m, None, s).unwrap().into_iter().filter(|p| is_foliage(&p.material)).flat_map(|p| p.mesh.colours).collect()
    };
    let summer = colours("Acer", Season::SUMMER);
    let autumn = colours("Acer", Season { turn: 0.5, ..Season::SUMMER });
    assert!(autumn.len() > summer.len(), "half the tufts turned");
    let spring = colours("Prunus", Season { bloom: 1.0, ..Season::SUMMER });
    assert!(spring.is_disjoint(&colours("Prunus", Season::SUMMER)) || spring.len() > 1);
}
