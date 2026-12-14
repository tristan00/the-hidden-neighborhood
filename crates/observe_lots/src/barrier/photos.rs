//! Garden barriers from the builder's street photos (LOT81; sources/street_photos.json, apart from
//! the verification photos by area and date, decision D4). The photos' wall, fence and hedge
//! column shares around the place give the place's commonest barrier form; a barrier whose form
//! nothing told takes it where it holds `share` of the barrier columns (a fence says only "a
//! fence": it leaves the form untold), and a barrier with no colour takes the photos' median wall
//! or fence colour by its form. What the photos add is marked as theirs (`attr_src`) and inferred;
//! the shares, and the share of columns with no garden barrier, go to the ledger output.

use anyhow::Result;
use observe::world::World;
use serde::Deserialize;
use serde_json::json;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    /// the evidence kind, the photo classes read (attribute names) and the form each stands for
    /// (empty: says no form)
    kind: String,
    classes: BTreeMap<String, String>,
    /// the column share with no barrier, and a form's least share of the barrier columns
    open: String,
    share: f64,
    /// the untold form and the forms whose colour is a wall's (the rest take the fence colour)
    unknown: String,
    wall_forms: Vec<String>,
    wall_colour: String,
    fence_colour: String,
    source: String,
}

fn median(mut v: Vec<f64>) -> Option<f64> {
    v.sort_by(|a, b| a.total_cmp(b));
    v.get(v.len() / 2).copied()
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("barrier_photos")?;
    let photos = w.evidence.get(&d.kind).to_vec();
    if photos.is_empty() {
        w.ledger.gap("garden barriers from street photos", "no builder street photo around the place");
        return Ok(());
    }
    let mean = |k: &str| photos.iter().filter_map(|c| c.f(k)).sum::<f64>() / photos.len() as f64;
    let shares: BTreeMap<&String, f64> = d.classes.keys().map(|k| (k, mean(k))).collect();
    let total: f64 = shares.values().sum();
    let top = shares.iter().max_by(|a, b| a.1.total_cmp(b.1)).map(|(k, v)| ((*k).clone(), *v));
    let form = top.filter(|(_, v)| total > 0.0 && *v >= d.share * total).and_then(|(k, _)| d.classes.get(&k).cloned()).filter(|f| !f.is_empty());
    let colour = |k: &str| -> Option<Vec<u8>> {
        let ch = |i: usize| median(photos.iter().filter_map(|c| c.attrs.get(k)?.get(i)?.as_f64()).collect());
        Some(vec![ch(0)? as u8, ch(1)? as u8, ch(2)? as u8])
    };
    let (wall_c, fence_c) = (colour(&d.wall_colour), colour(&d.fence_colour));
    let (mut forms, mut colours) = (0, 0);
    for b in w.map.barriers.iter_mut() {
        if b.form == d.unknown {
            if let Some(f) = &form {
                b.form = f.clone();
                b.attr_src.insert("form".into(), d.source.clone());
                b.inferred = true;
                forms += 1;
            }
        }
        if b.colour.is_empty() {
            let c = if d.wall_forms.contains(&b.form) { &wall_c } else { &fence_c };
            if let Some(c) = c {
                b.colour = c.clone();
                b.attr_src.insert("colour".into(), d.source.clone());
                colours += 1;
            }
        }
    }
    w.ledger.infer("barrier forms from the street photos' commonest garden barrier", forms);
    w.ledger.infer("barrier colours from the street photos' median wall or fence colour", colours);
    w.ledger.output.insert("barrier_photos".into(), json!({"photos": photos.len(), "column_shares": shares, "no_barrier_share": mean(&d.open), "form": form, "days": photos.iter().filter_map(|c| c.s("day")).collect::<std::collections::BTreeSet<_>>()}));
    Ok(())
}
