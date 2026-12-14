//! What a lot's source states of it (LOT10, BLD86, LOT12): storeys, year built, dwelling units, the
//! garage, the wall and roof cover. They are kept on the lot as stated and handed to its main
//! building where nothing else states them (the building's own sources outrank the parcel's), as
//! stated values: a year, a unit count, storeys (the height follows the class's storey height only
//! where the height itself was a guess), a wall or roof material by the def's word table.

use map::claims::Claim;
use observe::world::Bld;
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Garage {
    /// words of a garage field, first match wins: (value, [words])
    pub words: Vec<(String, Vec<String>)>,
    /// a car count stated in the text ("2 CAR") is the number before one of these words
    pub car_words: Vec<String>,
    /// a garage's floor area per car (m2), to read a stated area as cars
    pub area_per_car: f64,
    pub cars_valid: [f64; 2],
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Facts {
    /// claim attribute -> lot fact
    pub attrs: BTreeMap<String, String>,
    pub year_valid: [f64; 2],
    pub storeys_valid: [f64; 2],
    pub units_valid: [f64; 2],
    pub garage: Garage,
    /// wall and roof cover words -> material
    pub material_words: Vec<(String, Vec<String>)>,
}

/// lower-cased words joined by "_"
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

/// a garage field read: (kind, cars) as far as it says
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

/// the lot's facts from its parcel claims (the first that states each)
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
    // only values that read as what they are stay
    out.retain(|k, _| !["year", "storeys", "units", "garage", "garage_area"].contains(&k.as_str()));
    for (k, v) in [("year", year), ("storeys", storeys), ("units", units), ("garage_cars", cars)] {
        if let Some(v) = v {
            out.insert(k.into(), v.to_string());
        }
    }
    if let Some(g) = gk {
        out.insert("garage".into(), g);
    }
    out
}

/// hand the lot's facts to its main building where nothing else states them; the attributes given
pub(super) fn hand(f: &Facts, facts: &BTreeMap<String, String>, b: &mut Bld, plinth: f64, floor_height: f64) -> Vec<&'static str> {
    let mut got = vec![];
    let guessed = |b: &Bld, n: &str| b.b.inferred.iter().any(|x| x == n);
    let num = |k: &str| facts.get(k).and_then(|v| v.parse::<f64>().ok());
    if let (None, Some(y)) = (b.b.year, num("year")) {
        b.b.year = Some(y as i32);
        got.push("year");
    }
    if let (None, Some(u)) = (b.b.units, num("units")) {
        b.b.units = Some(u as u32);
        got.push("units");
    }
    if let Some(s) = num("storeys").filter(|_| guessed(b, "levels")) {
        b.b.levels = s;
        b.b.inferred.retain(|x| x != "levels");
        if guessed(b, "height") {
            let roof_h = b.b.ridge - b.b.eave;
            b.b.eave = b.b.base + plinth + s * floor_height;
            b.b.ridge = b.b.eave + roof_h;
        }
        got.push("levels");
    }
    for (fact, attr) in [("wall", "wall_material"), ("roof_cover", "roof_material")] {
        let Some(m) = facts.get(fact).and_then(|t| word_match(t, &f.material_words)) else { continue };
        if guessed(b, attr) {
            if attr == "wall_material" {
                b.b.wall_material = m.to_string();
                got.push("wall_material");
            } else {
                b.b.roof_material = m.to_string();
                got.push("roof_material");
            }
            b.b.inferred.retain(|x| x != attr);
        }
    }
    got
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn garage_words_and_cars() {
        let g = Garage {
            words: vec![("absent".into(), vec!["none".into(), "no_garage".into()]), ("carport".into(), vec!["carport".into()]), ("detached".into(), vec!["detached".into(), "det".into()]), ("attached".into(), vec!["attached".into(), "att".into(), "built_in".into()])],
            car_words: vec!["car".into()],
            area_per_car: 21.4,
            cars_valid: [1.0, 6.0],
        };
        assert_eq!(garage(&g, "ATTACHED 2 CAR", None), (Some("attached".into()), Some(2.0)));
        assert_eq!(garage(&g, "Detached", Some(42.0)), (Some("detached".into()), Some(2.0)));
        assert_eq!(garage(&g, "NONE", None), (Some("absent".into()), None));
        assert_eq!(garage(&g, "", Some(400.0)), (None, None));
    }
}
