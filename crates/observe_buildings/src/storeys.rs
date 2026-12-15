//! Storeys: a building with no stated storey count and a measured (or stated) height gets the
//! count its walls hold: the wall height above the plinth over its class's storey height. The storey
//! height is learnt per class from this place's buildings that state a storey count and have a
//! measured wall height, when there are enough of them; otherwise the class's default holds. Where
//! enough of them also state the year they were built, the storey height is learnt per class and
//! construction period too (storeys were taller before the wars than after), and a building of a known
//! year takes its period's.
//!
//! A roof storey: where no source states the storeys in the roof, the roof holds a habitable storey
//! when the lidar shows it lit (dormers measured on it, roof_lidar) and its measured rise gives the
//! attic floor at the eave the building code's room height over the code's share of its area: under
//! a ridge rising `rise` over the half width, the share with at least `head` of height is
//! 1 - head / rise. A tall roof without dormers may be a loft void: no storey is taken from it.

use crate::building::Def as BDef;
use observe::world::World;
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
    /// construction periods: a period starts at each of these years
    era_starts: Vec<i32>,
    /// a habitable roof storey: room height `head` (m) over `head_share` of its floor
    head: f64,
    head_share: f64,
}

/// the construction period of a year: the index of the last period start at or before it
fn era(y: i32, starts: &[i32]) -> usize {
    starts.iter().take_while(|s| **s <= y).count()
}

fn era_name(e: usize, starts: &[i32]) -> String {
    match (e.checked_sub(1).map(|i| starts[i]), starts.get(e)) {
        (None, Some(hi)) => format!("before_{hi}"),
        (Some(lo), Some(hi)) => format!("{lo}_{}", hi - 1),
        (Some(lo), None) => format!("from_{lo}"),
        (None, None) => "all".into(),
    }
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("storeys")?;
    let bd: BDef = w.def("building")?;
    // storey heights of this place's buildings with a stated count and a measured wall height
    let mut seen: std::collections::BTreeMap<String, Vec<f64>> = Default::default();
    let mut seen_era: std::collections::BTreeMap<(String, usize), Vec<f64>> = Default::default();
    for b in &w.bld {
        let guessed = |n: &str| b.b.inferred.iter().any(|x| x == n);
        if guessed("levels") || guessed("height") || b.b.levels < 1.0 {
            continue;
        }
        let k = bd.class.get(&b.b.class).unwrap_or(&bd.class["other"]);
        let fh = (b.b.eave - b.b.base - k.plinth) / b.b.levels;
        if fh >= d.floor_valid[0] && fh <= d.floor_valid[1] {
            seen.entry(b.b.class.clone()).or_default().push(fh);
            if let Some(y) = b.b.year {
                seen_era.entry((b.b.class.clone(), era(y, &d.era_starts))).or_default().push(fh);
            }
        }
    }
    let mut learnt: std::collections::BTreeMap<String, f64> = Default::default();
    for (class, v) in seen.iter_mut().filter(|(_, v)| v.len() >= d.learn_min) {
        v.sort_by(|a, b| a.total_cmp(b));
        let m = v[v.len() / 2];
        w.ledger.param(&format!("storeys.class.{class}.floor_height"), serde_json::json!(m), true, v.len());
        learnt.insert(class.clone(), m);
    }
    let mut learnt_era: std::collections::BTreeMap<(String, usize), f64> = Default::default();
    for ((class, e), v) in seen_era.iter_mut().filter(|(_, v)| v.len() >= d.learn_min) {
        v.sort_by(|a, b| a.total_cmp(b));
        let m = v[v.len() / 2];
        w.ledger.param(&format!("storeys.class.{class}.era.{}.floor_height", era_name(*e, &d.era_starts)), serde_json::json!(m), true, v.len());
        learnt_era.insert((class.clone(), *e), m);
    }
    let (mut counted, mut by_era) = (0, 0);
    for b in w.bld.iter_mut() {
        let guessed = |n: &str| b.b.inferred.iter().any(|x| x == n);
        // compute storeys from wall height (after roof rise has been subtracted) for every building
        // with a measured or neighbour-derived total height
        if !guessed("levels") || (guessed("height") && b.claim.f("height").is_none() && b.claim.f("eave_height").is_none()) {
            continue;
        }
        let k = bd.class.get(&b.b.class).unwrap_or(&bd.class["other"]);
        let walls = b.b.eave - b.b.base - k.plinth;
        let of_era = b.b.year.and_then(|y| learnt_era.get(&(b.b.class.clone(), era(y, &d.era_starts)))).copied();
        by_era += of_era.is_some() as usize;
        let fh = of_era.or_else(|| learnt.get(&b.b.class).copied()).unwrap_or(k.floor_height);
        b.b.levels = (walls / fh).round().clamp(d.min_storeys.max(bd.levels_valid[0]), bd.levels_valid[1]);
        if !guessed("height") {
            b.b.inferred.retain(|x| x != "levels");
        }
        counted += 1;
    }
    // roof storeys from the measured rise
    let mut roofed = 0;
    for b in w.bld.iter_mut() {
        let guessed = |n: &str| b.b.inferred.iter().any(|x| x == n);
        let rise = b.b.ridge - b.b.eave;
        let lit = b.b.elements.iter().any(|e| e.kind == "dormer" && e.source == "lidar");
        if b.b.roof_levels.is_some() || guessed("roof_height") || !lit || rise <= d.head {
            continue;
        }
        if 1.0 - d.head / rise >= d.head_share {
            b.b.roof_levels = Some(1.0);
            b.b.inferred.push("roof_levels".into());
            roofed += 1;
        }
    }
    w.ledger.infer("roof storeys from the measured roof rise and dormers seen in the lidar", roofed);
    w.ledger.infer("storeys counted from the measured wall height", counted);
    w.ledger.infer("storeys counted with the storey height of the building's construction period", by_era);
    Ok(())
}
