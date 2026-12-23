use map::claims::Claim;
use observe::world::Bld;
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Garage {
    pub words: Vec<(String, Vec<String>)>,
    pub car_words: Vec<String>,
    pub area_per_car: f64,
    pub cars_valid: [f64; 2],
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Facts {
    pub attrs: BTreeMap<String, String>,
    pub year_valid: [f64; 2],
    pub storeys_valid: [f64; 2],
    pub units_valid: [f64; 2],
    pub garage: Garage,
    pub material_words: Vec<(String, Vec<String>)>,
}

fn words_of(s: &str) -> String {
    let mut out = String::new();
    for ch in s.to_lowercase().chars() {
        if ch.is_alphanumeric() {
            out.push(ch);
        } else if !out.ends_with('_') {
            out.push('_');
        }
    }
    out
}

fn word_match<'a>(text: &str, table: &'a [(String, Vec<String>)]) -> Option<&'a str> {
    let t = words_of(text);
    table.iter().find(|(_, ws)| ws.iter().any(|w| t.contains(&words_of(w)))).map(|(v, _)| v.as_str())
}

pub(super) fn garage(g: &Garage, text: &str, area: Option<f64>) -> (Option<String>, Option<f64>) {
    let kind = word_match(text, &g.words).map(str::to_string);
    let w = words_of(text);
    let parts: Vec<&str> = w.split('_').collect();
    let mut cars = parts.windows(2).find(|p| g.car_words.iter().any(|c| p[1].starts_with(&c.to_lowercase()))).and_then(|p| p[0].parse::<f64>().ok());
    if cars.is_none() {
        cars = area.filter(|a| *a > 0.0).map(|a| (a / g.area_per_car).round());
    }
    (kind, cars.filter(|c| *c >= g.cars_valid[0] && *c <= g.cars_valid[1]))
}

pub(super) fn of_claims(f: &Facts, claims: &[&Claim]) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for c in claims {
        for (attr, fact) in &f.attrs {
            if out.contains_key(fact) {
                continue;
            }
            let v = c.attrs.get(attr).filter(|v| !v.is_null()).map(|v| match v {
                serde_json::Value::String(s) => s.trim().to_string(),
                v => v.to_string(),
            });
            if let Some(v) = v.filter(|v| !v.is_empty()) {
                out.insert(fact.clone(), v);
            }
        }
    }
    let num = |k: &str, r: [f64; 2]| out.get(k).and_then(|v| map::claims::parse_num(&serde_json::Value::String(v.clone()))).filter(|x| *x >= r[0] && *x <= r[1]);
    let (year, storeys, units) = (num("year", f.year_valid), num("storeys", f.storeys_valid), num("units", f.units_valid));
    let text = out.get("garage").cloned().unwrap_or_default();
    let area = out.get("garage_area").and_then(|v| v.parse::<f64>().ok());
    let (gk, cars) = garage(&f.garage, &text, area);
    let counts: Vec<(&'static str, Option<f64>)> = [
        ("garages_detached", num("garages_detached", [0.0, 20.0])),
        ("carports", num("carports", [0.0, 20.0])),
        ("sheds", num("sheds", [0.0, 20.0])),
        ("pools", num("pools", [0.0, 20.0])),
        ("decks", num("decks", [0.0, 20.0])),
        ("porches", num("porches", [0.0, 20.0])),
    ]
    .into_iter()
    .filter(|(_, v)| v.is_some_and(|n| n > 0.0))
    .collect();
    out.retain(|k, _| !["year", "storeys", "units", "garage", "garage_area", "garages_detached", "carports", "sheds", "pools", "decks", "porches"].contains(&k.as_str()));
    for (k, v) in [("year", year), ("storeys", storeys), ("units", units), ("garage_cars", cars)] {
        if let Some(v) = v {
            out.insert(k.into(), v.to_string());
        }
    }
    for (k, v) in counts {
        if let Some(v) = v {
            out.insert(k.into(), (v.round() as i64).to_string());
        }
    }
    if let Some(g) = gk {
        out.insert("garage".into(), g);
    }
    out
}

pub(super) fn hand(f: &Facts, facts: &BTreeMap<String, String>, b: &mut Bld, source: &str) -> Vec<&'static str> {
    let mut got = vec![];
    let num = |k: &str| facts.get(k).and_then(|v| v.parse::<f64>().ok());
    if let (None, Some(y)) = (b.b.year, num("year")) {
        b.b.year = Some(y as i32);
        b.b.attr_sources.insert("year".into(), source.into());
        got.push("year");
    }
    if let (None, Some(u)) = (b.b.units, num("units")) {
        b.b.units = Some(u as u32);
        b.b.attr_sources.insert("units".into(), source.into());
        got.push("units");
    }
    if let (None, Some(s)) = (b.b.levels, num("storeys")) {
        b.b.levels = Some(s);
        b.b.attr_sources.insert("levels".into(), source.into());
        got.push("levels");
    }
    for (fact, attr) in [("wall", "wall_material"), ("roof_cover", "roof_material")] {
        let Some(m) = facts.get(fact).and_then(|t| word_match(t, &f.material_words)) else { continue };
        let slot = if attr == "wall_material" { &mut b.b.wall_material } else { &mut b.b.roof_material };
        if slot.is_none() {
            *slot = Some(m.to_string());
            b.b.attr_sources.insert(attr.into(), source.into());
            got.push(attr);
        }
    }
    got
}
