use map::claims::Claim;
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpeedParams {
    pub kind: String,
    pub attr: String,
    pub units: BTreeMap<String, String>,
    pub name: String,
}

fn word(v: &str) -> Option<String> {
    let v = v.trim();
    let n = v.find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(v.len());
    if n == 0 {
        return None;
    }
    Some(v[n..].trim().to_lowercase())
}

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
    match best {
        Some((u, k)) if n.values().filter(|x| **x == k).count() == 1 => (Some(u), note),
        _ => (None, note),
    }
}
