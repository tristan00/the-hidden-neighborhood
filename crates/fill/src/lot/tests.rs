//! Tests (the module is compiled for tests only; the attribute below marks where the rules
//! scanner stops reading).
#[cfg(test)]
use super::*;
use map::ledger::Ledger;
use map::schema::{Building, Lot, Tree};

/// a row of lots 20 m wide and 40 m deep facing a street at y = 0, each with a house
fn lots(n: usize) -> Map {
    let mut m = Map::default();
    for i in 0..n {
        let x = i as f64 * 20.0;
        let ring = vec![[x, 0.0], [x + 20.0, 0.0], [x + 20.0, 40.0], [x, 40.0], [x, 0.0]];
        let house = vec![[x + 5.0, 8.0], [x + 15.0, 8.0], [x + 15.0, 18.0], [x + 5.0, 18.0], [x + 5.0, 8.0]];
        m.buildings.push(Building { id: i, rings: vec![house], class: "house".into(), ..Default::default() });
        m.lots.push(Lot { id: i, rings: vec![ring], house: Some(i), frontage: vec![vec![[x, 0.0], [x + 20.0, 0.0]]], ..Default::default() });
    }
    m
}

fn fence(a: [f64; 2], b: [f64; 2]) -> Barrier {
    Barrier { kind: "fence".into(), material: "wood".into(), line: vec![a, b], height: 1.8, gates: vec![], lot: None, inferred: false, source: "lidar".into(), form: "panel".into(), base: None, thickness: None, see_through: None, attr_src: Default::default(), filled_by: String::new(), ..Default::default() }
}

#[test]
fn lot_fences_hidden_edges_at_the_seen_share_and_style() {
    map::defs::init(&map::defs::test_root());
    let mut m = lots(16);
    // the first twelve back edges are seen; eight of them fenced
    for i in 0..8 {
        let x = i as f64 * 20.0;
        m.barriers.push(fence([x, 40.0], [x + 20.0, 40.0]));
    }
    // the last four back edges lie under crowns
    for i in 12..16 {
        m.trees.push(Tree { p: [i as f64 * 20.0 + 10.0, 40.0], height: 12.0, crown: 12.0, crown_base: 3.0, leaf: String::new(), species: String::new(), genus: String::new(), leaf_cycle: String::new(), trunk: 0.0, form: String::new(), form_from: String::new(), profile: vec![], source: String::new(), inferred: false, filled_by: String::new() });
    }
    let d: Def = defs::load("fill/lot").unwrap();
    let mut l = Ledger::default();
    let mut c = Ctx { map: &mut m, ledger: &mut l, country: None };
    fences(&mut c, &d).unwrap();
    let filled: Vec<&Barrier> = m.barriers.iter().filter(|b| b.filled_by == "lot").collect();
    // two thirds of the seen back edges are fenced: about two thirds of the four hidden ones
    let back: Vec<&&Barrier> = filled.iter().filter(|b| b.line[0][1] == 40.0 && b.line[1][1] == 40.0).collect();
    assert!(!back.is_empty() && back.len() <= 4, "{} back fences", back.len());
    assert!(back.iter().all(|b| b.form == "panel" && b.height == 1.8 && b.lot.is_some()));
    assert!(back.iter().all(|b| b.line[0][0] >= 240.0), "only hidden edges are filled");
}
