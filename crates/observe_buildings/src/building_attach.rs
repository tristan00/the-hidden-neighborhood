//! Attached buildings (after heights are measured): which buildings share walls, and what that says.
//!
//! - An extension: a building sharing a wall with a main building much larger than itself (a lean-to,
//!   an attached garage, a rear wing mapped apart), and not itself of a main class by a stated type,
//!   is attached to it (`attached_to`), and takes its
//!   wall material where its own is only guessed and the main building's is stated.
//! - A terrace: houses in a row of at least `min_row` touching houses are terraced (their record's
//!   `form`, marked inferred).
//! - Heights nothing states or measures, of main buildings: the median top of the measured buildings
//!   of the same class in the building's attached group, else within `radius` m; marked inferred (more local than the
//!   class's place-wide storey count).

use crate::building::Def as BDef;
use crate::touch::{self, Touch};
use observe::world::World;
use anyhow::Result;
use geo::{Area, Centroid};
use serde::Deserialize;
use serde_json::json;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    pub touch: Touch,
    /// an extension is at most this share of the area of the main building it touches
    extension_ratio: f64,
    /// classes a row of touching houses is made of, and the fewest houses a terrace has
    pub house_class: String,
    pub min_row: usize,
    terrace_form: String,
    /// guessed heights: from measured buildings of the class within this distance (m, centre to
    /// centre) when the attached group has none, at least `min_samples` of them
    radius: f64,
    min_samples: usize,
}

fn median(mut v: Vec<f64>) -> Option<f64> {
    v.sort_by(|a, b| a.total_cmp(b));
    (!v.is_empty()).then(|| v[v.len() / 2])
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("building_attach")?;
    let bd: BDef = w.def("building")?;
    let t = touch::touching(&w.bld, &d.touch);
    let g = touch::groups(&t);
    let area: Vec<f64> = w.bld.iter().map(|b| b.poly.unsigned_area()).collect();
    let main = |i: usize, w: &World| bd.class.get(&w.bld[i].b.class).is_some_and(|k| k.main);
    // extensions
    let (mut ext, mut walls) = (0, 0);
    for i in 0..w.bld.len() {
        // a building of a main class with a stated type is a building of its own (two blocks of
        // flats touching in a street are not one's extension)
        if main(i, w) && !crate::building::untyped(&w.bld[i].claim) {
            continue;
        }
        let host = t[i].keys().copied().filter(|&o| main(o, w) && area[i] <= d.extension_ratio * area[o]).max_by(|a, b| area[*a].total_cmp(&area[*b]));
        let Some(h) = host else { continue };
        w.bld[i].b.attached_to = Some(h);
        ext += 1;
        let guessed = |k: usize, w: &World| w.bld[k].b.inferred.iter().any(|x| x == "wall_material");
        if guessed(i, w) && !guessed(h, w) {
            w.bld[i].b.wall_material = w.bld[h].b.wall_material.clone();
            w.bld[i].b.inferred.push("wall_material: the building it is built onto".into());
            walls += 1;
        }
    }
    // terraces: groups holding a row of touching houses
    let is_house = |i: usize, w: &World| map::claims::matches(Some(&w.bld[i].b.class), &d.house_class);
    let mut houses_in: std::collections::BTreeMap<usize, Vec<usize>> = Default::default();
    for i in 0..w.bld.len() {
        if is_house(i, w) && t[i].keys().any(|&o| is_house(o, w)) {
            houses_in.entry(g[i]).or_default().push(i);
        }
    }
    let mut terraced = 0;
    for v in houses_in.values().filter(|v| v.len() >= d.min_row) {
        for &i in v {
            if !w.bld[i].b.record.contains_key("form") {
                w.bld[i].b.record.insert("form".into(), d.terrace_form.clone());
                w.bld[i].b.inferred.push("record.form".into());
                terraced += 1;
            }
        }
    }
    // guessed heights from the attached group, else from the measured buildings around
    let measured: Vec<bool> = w.bld.iter().map(|b| !b.b.inferred.iter().any(|x| x == "height")).collect();
    let tops: Vec<f64> = w.bld.iter().map(|b| b.b.eave - b.b.base).collect();
    let centre: Vec<Option<map::gx::P>> = w.bld.iter().map(|b| b.poly.centroid().map(|p| p.0)).collect();
    let (mut by_group, mut by_near) = (0, 0);
    for i in 0..w.bld.len() {
        // outbuildings keep their class's guess: their few lidar cells mix in the walls and crowns
        // beside them, so their measured tops are no guide to each other's
        if measured[i] || !main(i, w) {
            continue;
        }
        let class = w.bld[i].b.class.clone();
        let same = |o: usize| o != i && measured[o] && w.bld[o].b.class == class;
        let in_group: Vec<f64> = (0..w.bld.len()).filter(|&o| g[o] == g[i] && same(o)).map(|o| tops[o]).collect();
        let (top, how) = match median(in_group) {
            Some(m) => (m, "attached group"),
            None => {
                let Some(c) = centre[i] else { continue };
                let near: Vec<f64> = (0..w.bld.len()).filter(|&o| same(o) && centre[o].is_some_and(|p| map::gx::dist(p, c) <= d.radius)).map(|o| tops[o]).collect();
                if near.len() < d.min_samples {
                    continue;
                }
                (median(near).unwrap_or_default(), "measured neighbours")
            }
        };
        let k = bd.class.get(&class).unwrap_or(&bd.class["other"]);
        let b = &mut w.bld[i];
        b.claim.attrs.insert("height".into(), json!(top));
        b.b.eave = b.b.base + top;
        b.b.ridge = b.b.eave;
        if b.b.inferred.iter().any(|x| x == "levels") {
            b.b.levels = ((top - k.plinth) / k.floor_height).round().clamp(bd.levels_valid[0], bd.levels_valid[1]);
        }
        b.b.inferred.push(format!("height: median of the {how} of its class"));
        if how == "attached group" {
            by_group += 1;
        } else {
            by_near += 1;
        }
    }
    w.ledger.infer("buildings attached to the main building they are built onto", ext);
    w.ledger.infer("attached buildings taking the wall material of the building they are built onto", walls);
    w.ledger.infer("houses in a row of touching houses (terraced)", terraced);
    w.ledger.infer("building heights from the measured buildings of their attached group", by_group);
    w.ledger.infer("building heights from the measured buildings of their class nearby", by_near);
    Ok(())
}
