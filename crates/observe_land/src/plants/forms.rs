//! Forms of trees no name and no profile gave: the commonest form (and leaf type) of the named
//! trees around that share what is observed of them, else of the GBIF occurrence records of tree
//! genera around the place (never a regional list).

use map::schema::Tree;
use observe::world::World;
use super::tree_name::Flora;
use std::collections::BTreeMap;

/// Trees with no name take the commonest form (and, when theirs is not known, leaf type: the form and
/// leaf type of one kind of tree, taken together) of the named trees around that share what is
/// observed of them (leaf cycle, leaf type): the place's own named trees and those of the evidence
/// square (OSM trees with a species or genus, city inventories); where those are too few, the GBIF
/// occurrence records of tree genera around (each genus with its form and leaf from defs/flora.toml).
/// Marked: form_from "local" or "gbif", counted as inferred.
pub fn fill(w: &mut World, flora: &Flora, form_min_named: usize, trees: &mut [Tree]) {
    // (leaf, cycle, form, weight)
    type Pool = Vec<(String, String, String, f64)>;
    let mut seen = std::collections::BTreeSet::new();
    let mut named: Pool = vec![];
    for c in w.facts.get("tree").iter().chain(w.evidence.get("tree").iter()) {
        if !seen.insert(c.fid.clone()) {
            continue;
        }
        let n = flora.name(c.s("species").unwrap_or(""), c.s("genus").unwrap_or(""), c.s("common").unwrap_or(""), c.s("cultivar").unwrap_or(""));
        if n.form.is_empty() {
            continue;
        }
        let stated = |k: &str, v: &str| c.s(k).map(String::from).unwrap_or_else(|| v.to_string());
        named.push((stated("leaf_type", &n.leaf), stated("leaf_cycle", &n.cycle), n.form, 1.0));
    }
    let mut records: Pool = vec![];
    for c in w.evidence.get("plant_records") {
        let n = flora.name("", c.s("genus").unwrap_or(""), "", "");
        if let (false, Some(r)) = (n.form.is_empty(), c.f("records")) {
            records.push((n.leaf, n.cycle, n.form, r));
        }
    }
    let total = |p: &Pool| p.iter().map(|x| x.3).sum::<f64>();
    // the forms each pool holds (weighted), for the ledger
    let shares = |p: &Pool| {
        let mut c: BTreeMap<String, f64> = BTreeMap::new();
        for x in p {
            let q = |s: &str| if s.is_empty() { "?".to_string() } else { s.to_string() };
            *c.entry(format!("{} {} {}", x.2, q(&x.0), q(&x.1))).or_default() += x.3;
        }
        serde_json::json!(c)
    };
    w.ledger.param("tree.named_forms_around", shares(&named), !named.is_empty(), named.len());
    w.ledger.param("tree.gbif_forms_around", shares(&records), !records.is_empty(), records.len());
    w.ledger.param("tree.named_trees_for_forms", serde_json::json!(named.len()), named.len() >= form_min_named, named.len());
    w.ledger.param("tree.gbif_records_for_forms", serde_json::json!(total(&records)), total(&records) >= form_min_named as f64, records.len());
    // the weighted commonest (form, leaf) of a pool's trees like (leaf, cycle); None when too few
    let pick = |pool: &Pool, leaf: &str, cycle: &str| -> Option<(String, String)> {
        let like: Vec<&(String, String, String, f64)> = pool.iter().filter(|x| (leaf.is_empty() || x.0 == leaf) && (cycle.is_empty() || x.1 == cycle)).collect();
        if like.iter().map(|x| x.3).sum::<f64>() < form_min_named as f64 {
            return None;
        }
        let mut c: BTreeMap<(&str, &str), f64> = BTreeMap::new();
        for x in like {
            *c.entry((x.2.as_str(), if leaf.is_empty() { x.0.as_str() } else { leaf })).or_default() += x.3;
        }
        c.into_iter().max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.cmp(&a.0))).map(|((f, l), _)| (f.to_string(), l.to_string()))
    };
    let mut memo: BTreeMap<(String, String), Option<(String, String, &str)>> = BTreeMap::new();
    let (mut forms, mut leaves, mut short) = (0, 0, 0);
    let mut by_kind: BTreeMap<String, usize> = BTreeMap::new();
    for t in trees.iter_mut().filter(|t| t.form.is_empty()) {
        let key = (t.leaf.clone(), t.leaf_cycle.clone());
        let got = memo.entry(key.clone()).or_insert_with(|| {
            pick(&named, &key.0, &key.1).map(|(f, l)| (f, l, "local")).or_else(|| pick(&records, &key.0, &key.1).map(|(f, l)| (f, l, "gbif")))
        }).clone();
        let Some((form, leaf, from)) = got else {
            short += 1;
            continue;
        };
        let q = |s: &str| if s.is_empty() { "?".to_string() } else { s.to_string() };
        *by_kind.entry(format!("{}/{} -> {form} {leaf} ({from})", q(&key.0), q(&key.1))).or_default() += 1;
        t.form = form;
        t.form_from = from.into();
        forms += 1;
        if t.leaf.is_empty() && !leaf.is_empty() {
            t.leaf = leaf;
            leaves += 1;
        }
    }
    w.ledger.infer("tree forms: the commonest of the named trees (else GBIF records) around with the same observed leaf cycle and type", forms);
    w.ledger.infer("tree leaf types: with the form, the commonest of the named trees (else GBIF records) around", leaves);
    if !by_kind.is_empty() {
        w.ledger.param("tree.local_forms", serde_json::json!(by_kind), true, named.len());
    }
    if short > 0 {
        w.ledger.gap("tree forms of unnamed trees", format!("{short} trees: fewer than {} named trees or GBIF records around share their observed leaf cycle and type", form_min_named));
    }
}
