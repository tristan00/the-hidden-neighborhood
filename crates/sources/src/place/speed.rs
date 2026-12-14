//! The place's speed unit, measured from its own mapped speed limits: each road claim's limit
//! ("50", "30 mph", "50;30") is read as a number and a unit word, the manifest's table turns the
//! word into a unit (OSM writes km/h without a word), and the unit most limits use is the place's.

use map::claims::Claim;
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpeedParams {
    /// claim kind and attribute holding a speed limit
    pub kind: String,
    pub attr: String,
    /// the word after the number -> unit; a word not listed is not counted ("" is the bare number)
    pub units: BTreeMap<String, String>,
    /// how the claim names this measurement
    pub name: String,
}

/// the unit word of one limit value, when it starts with a number
fn word(v: &str) -> Option<String> {
    let v = v.trim();
    let n = v.find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(v.len());
    if n == 0 {
        return None;
    }
    Some(v[n..].trim().to_lowercase())
}

/// (the unit most limits use, a note of the counts), or None with the note when no limit reads
pub fn measure(p: &SpeedParams, claims: &[Claim]) -> (Option<String>, String) {
    let mut n: BTreeMap<String, usize> = BTreeMap::new();
    let mut unread = 0;
    for c in claims.iter().filter(|c| c.kind == p.kind) {
        let Some(v) = c.attrs.get(&p.attr).and_then(|v| v.as_str()) else { continue };
        for part in v.split(';') {
            match word(part).and_then(|w| p.units.get(&w)) {
                Some(u) => *n.entry(u.clone()).or_default() += 1,
                None => unread += 1,
            }
        }
    }
    let counts: Vec<String> = n.iter().map(|(u, k)| format!("{k} {u}")).collect();
    let note = format!("{}: speed limits on {} roads ({}; {unread} without a number and unit)", p.name, n.values().sum::<usize>(), counts.join(", "));
    let best = n.iter().max_by_key(|(_, k)| **k).map(|(u, k)| (u.clone(), *k));
    // a tie between units says nothing
    match best {
        Some((u, k)) if n.values().filter(|x| **x == k).count() == 1 => (Some(u), note),
        _ => (None, note),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn unit_from_the_limits_mapped() {
        let p: SpeedParams = serde_json::from_value(json!({"kind": "road", "attr": "maxspeed", "units": {"": "km/h", "km/h": "km/h", "mph": "mph"}, "name": "osm"})).unwrap();
        let road = |v: &str| Claim { source: "osm".into(), unit: "osm".into(), fid: v.into(), kind: "road".into(), geom: map::claims::Geom::Line(vec![]), attrs: [("maxspeed".to_string(), json!(v))].into(), priority: 0, attrs_only: false };
        let gb = vec![road("30 mph"), road("20 mph"), road("national"), road("GB:nsl_single"), road("20 mph;30 mph")];
        assert_eq!(measure(&p, &gb).0.as_deref(), Some("mph"));
        let jp = vec![road("40"), road("30"), road("60;50")];
        assert_eq!(measure(&p, &jp).0.as_deref(), Some("km/h"));
        assert_eq!(measure(&p, &[road("walk")]).0, None);
        assert_eq!(measure(&p, &[road("30"), road("30 mph")]).0, None);
    }
}
