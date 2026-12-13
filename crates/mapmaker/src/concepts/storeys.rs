//! Storeys: a building with no stated storey count and a measured (or stated) height gets the
//! count its walls hold: the wall height above the plinth over its class's storey height. The storey
//! height is learnt per class from this place's buildings that state a storey count and have a
//! measured wall height, when there are enough of them; otherwise the class's default holds.

use crate::concepts::building::Def as BDef;
use crate::core::world::World;
use anyhow::Result;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    /// the fewest storeys a building has
    min_storeys: f64,
    /// a class's storey height is learnt from at least this many buildings, within this range (m)
    learn_min: usize,
    floor_valid: [f64; 2],
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("storeys")?;
    let bd: BDef = w.def("building")?;
    // storey heights of this place's buildings with a stated count and a measured wall height
    let mut seen: std::collections::BTreeMap<String, Vec<f64>> = Default::default();
    for b in &w.bld {
        let guessed = |n: &str| b.b.inferred.iter().any(|x| x == n);
        if guessed("levels") || guessed("height") || b.b.levels < 1.0 {
            continue;
        }
        let k = bd.class.get(&b.b.class).unwrap_or(&bd.class["other"]);
        let fh = (b.b.eave - b.b.base - k.plinth) / b.b.levels;
        if fh >= d.floor_valid[0] && fh <= d.floor_valid[1] {
            seen.entry(b.b.class.clone()).or_default().push(fh);
        }
    }
    let mut learnt: std::collections::BTreeMap<String, f64> = Default::default();
    for (class, v) in seen.iter_mut().filter(|(_, v)| v.len() >= d.learn_min) {
        v.sort_by(|a, b| a.total_cmp(b));
        let m = v[v.len() / 2];
        w.ledger.param(&format!("storeys.class.{class}.floor_height"), serde_json::json!(m), true, v.len());
        learnt.insert(class.clone(), m);
    }
    let mut counted = 0;
    for b in w.bld.iter_mut() {
        let guessed = |n: &str| b.b.inferred.iter().any(|x| x == n);
        if !guessed("levels") || guessed("height") {
            continue;
        }
        let k = bd.class.get(&b.b.class).unwrap_or(&bd.class["other"]);
        let walls = b.b.eave - b.b.base - k.plinth;
        b.b.levels = (walls / learnt.get(&b.b.class).copied().unwrap_or(k.floor_height)).round().clamp(d.min_storeys.max(bd.levels_valid[0]), bd.levels_valid[1]);
        b.b.inferred.retain(|x| x != "levels");
        counted += 1;
    }
    w.ledger.infer("storeys counted from the measured wall height", counted);
    Ok(())
}
