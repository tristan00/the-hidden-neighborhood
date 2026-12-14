//! The vegetation's kind from the builder's street photos (VEG146; sources/street_photos.json, apart
//! from the verification photos by area and date, decision D4): each photo's zero-shot vegetation
//! class (palm, conifer, broadleaf, arid) averaged over the photos that show enough vegetation
//! gives the place's shares. A tree whose leaf type, leaf cycle and genus nothing told draws its
//! class from those shares (a stable draw by its position), and takes that class's leaf, cycle and
//! form where they are untold, marked filled by the photos. The shares go to the ledger output.

use anyhow::Result;
use observe::world::World;
use serde::Deserialize;
use serde_json::json;
use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Class {
    leaf: String,
    cycle: String,
    form: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    kind: String,
    /// the photos' attribute holding the class probabilities, and the fewest photos read
    attr: String,
    min_photos: usize,
    classes: BTreeMap<String, Class>,
    source: String,
}

/// a stable draw in [0, 1) from a position
fn draw(p: [f64; 2]) -> f64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    p[0].to_bits().hash(&mut h);
    p[1].to_bits().hash(&mut h);
    (h.finish() >> u64::BITS / 2) as f64 / (1u64 << (u64::BITS / 2)) as f64
}

/// the class whose cumulative share first passes `u`
fn pick<'a>(shares: &'a BTreeMap<String, f64>, u: f64) -> Option<&'a String> {
    let total: f64 = shares.values().sum();
    let mut acc = 0.0;
    shares.iter().find(|(_, s)| {
        acc += *s / total;
        u < acc
    }).map(|(k, _)| k).or(shares.keys().last())
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("tree_photos")?;
    let read: Vec<BTreeMap<String, f64>> = w.evidence.get(&d.kind).iter().filter_map(|c| serde_json::from_value(c.attrs.get(&d.attr)?.clone()).ok()).collect();
    if read.len() < d.min_photos {
        w.ledger.gap("vegetation kind from street photos", format!("{} builder street photos show vegetation (fewer than {})", read.len(), d.min_photos));
        return Ok(());
    }
    let mut shares: BTreeMap<String, f64> = BTreeMap::new();
    for r in &read {
        for (k, p) in r.iter().filter(|(k, _)| d.classes.contains_key(*k)) {
            *shares.entry(k.clone()).or_default() += p / read.len() as f64;
        }
    }
    let mut n = 0;
    for t in w.map.trees.iter_mut().filter(|t| t.leaf.is_empty() && t.leaf_cycle.is_empty() && t.genus.is_empty()) {
        let Some(c) = pick(&shares, draw(t.p)).and_then(|k| d.classes.get(k)) else { continue };
        t.leaf = c.leaf.clone();
        t.leaf_cycle = c.cycle.clone();
        if t.form.is_empty() {
            t.form = c.form.clone();
            t.form_from = d.source.clone();
        }
        t.filled_by = d.source.clone();
        n += 1;
    }
    w.ledger.infer("tree leaf type, cycle and form drawn from the street photos' vegetation shares", n);
    w.ledger.output.insert("tree_photos".into(), json!({"photos": read.len(), "shares": shares}));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draws_follow_the_shares() {
        let s: BTreeMap<String, f64> = [("a".to_string(), 1.0), ("b".to_string(), 3.0)].into_iter().collect();
        assert_eq!(pick(&s, 0.2).map(String::as_str), Some("a"));
        assert_eq!(pick(&s, 0.3).map(String::as_str), Some("b"));
    }
}
