//! Observation survival (EVL-055): per kind, the observed claims that came in over the map square,
//! the observed objects the map draws of it, and those dropped, each drop to be explained by a
//! ledger line naming the kind (a conflict, a gap or a count of what was left out). A kind that
//! lost more than it explains is listed as unexplained. This compares the map with its own input:
//! it is integrity, never accuracy. Written to the ledger's output (`survival`) and read by verify.
//! Rows in defs/survival.toml.

use crate::world::World;
use geo::Centroid;
use map::claims::Claim;
use map::ledger::Ledger;
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    row: Vec<Row>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    /// the map's list (a key of map.json) and the claim kinds that feed it
    map: String,
    claims: Vec<String>,
    /// words a ledger line naming a drop of this kind holds (any one)
    words: Vec<String>,
}

/// a claim's place: its point, its area's centroid or its line's first point
fn place(c: &Claim) -> Option<map::gx::P> {
    let q = c.point().or_else(|| c.area().and_then(|a| a.centroid()).map(|p| p.0)).or_else(|| c.line().and_then(|l| l.first().copied()))?;
    Some(map::gx::P { x: q.x, y: q.y })
}

/// the ledger lines that name one of the words
fn reasons(ledger: &Ledger, words: &[String]) -> Vec<String> {
    let has = |s: &str| words.iter().any(|w| s.to_lowercase().contains(&w.to_lowercase()));
    let mut out: Vec<String> = ledger.conflicts.iter().filter(|c| has(c)).cloned().collect();
    out.extend(ledger.gaps.iter().filter(|(k, v)| has(k) || has(v)).map(|(k, v)| format!("gap {k}: {v}")));
    out.extend(ledger.observed.iter().filter(|(k, _)| has(k) && (k.contains("drop") || k.contains("left out") || k.contains("removed"))).map(|(k, n)| format!("{k}: {n}")));
    out
}

/// one kind's survival: claims in, drawn (observed, not filled), dropped, the reasons found
pub fn row(map_json: &Value, list: &str, claims_in: usize, reasons: Vec<String>) -> Value {
    let drawn = map_json[list].as_array().map_or(0, |a| a.iter().filter(|o| o["filled_by"].as_str().unwrap_or("").is_empty()).count());
    let dropped = claims_in.saturating_sub(drawn);
    json!({"claims_in": claims_in, "drawn_observed": drawn, "dropped": dropped, "unexplained": dropped > 0 && reasons.is_empty(), "reasons": reasons})
}

pub fn run(w: &mut World) -> anyhow::Result<()> {
    let d: Def = map::defs::load("survival")?;
    let m = serde_json::to_value(&w.map)?;
    let mut out = serde_json::Map::new();
    for r in &d.row {
        let n = r.claims.iter().flat_map(|k| w.facts.get(k)).filter(|c| place(c).is_some_and(|p| w.in_bounds(p))).count();
        out.insert(r.map.clone(), row(&m, &r.map, n, reasons(&w.ledger, &r.words)));
    }
    let unexplained: Vec<String> = out.iter().filter(|(_, v)| v["unexplained"].as_bool() == Some(true)).map(|(k, _)| k.clone()).collect();
    for k in &unexplained {
        w.ledger.gap(&format!("observation survival {k}"), "observed claims dropped with no ledger line naming why");
    }
    w.ledger.output.insert("survival".into(), Value::Object(out));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drop_with_no_reason_is_unexplained() {
        let m = json!({"buildings": [{"filled_by": ""}, {"filled_by": "fill"}]});
        let r = row(&m, "buildings", 3, vec![]);
        assert_eq!(r["drawn_observed"], 1);
        assert_eq!(r["dropped"], 2);
        assert_eq!(r["unexplained"], true);
        let r = row(&m, "buildings", 3, vec!["gap buildings: slivers left out".into()]);
        assert_eq!(r["unexplained"], false);
        // nothing dropped: nothing to explain
        assert_eq!(row(&m, "buildings", 1, vec![])["unexplained"], false);
    }
}
