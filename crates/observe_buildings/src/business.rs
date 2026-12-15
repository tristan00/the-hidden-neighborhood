//! Businesses: every mapped shop, office, craft, restaurant (OSM, Overture, ...) belongs to the
//! building holding its point, else to the nearest building it may stand in (not a house or an
//! outbuilding) within `match_m` (a point mapped on the forecourt or the pavement in front). One
//! business mapped by two sources is kept once: the same normalised name, or the same brand, within
//! `dedupe_m`; the record kept is the higher-priority source's, its unstated attributes filled from
//! the other. Each business keeps its point and what its source states (brand, brand Wikidata id,
//! hours, cuisine, drive-through, seating, takeaway, colour). A brand's colour is the one the
//! business states, else the one a brand claim (a brand register: the Name Suggestion Index, a
//! brand-colour table) gives for its brand's Wikidata id; a business that states no brand takes the
//! brand whose name a brand register lists for it.

use map::claims::{matches, Claim};
use map::gx::{self, P};
use map::schema::Business;
use observe::world::World;
use anyhow::Result;
use geo::{BoundingRect, Contains, Distance, Euclidean, Intersects};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    /// claim kinds that are businesses
    kinds: String,
    /// attributes a business keeps, as its manifest names them
    attrs: Vec<String>,
    /// a business point outside every building belongs to the nearest one within this distance (m)
    match_m: f64,
    /// ... unless that building is of these classes (a business there is run from home, inside)
    home_classes: String,
    /// two sources' businesses with one name or brand closer than this (m) are one
    dedupe_m: f64,
    /// the claim kind of brand registers (name, wikidata, colour)
    brand_kind: String,
}

/// a name reduced to its letters and digits, lower case, dropping a trailing corporate legal suffix
/// so records like "Smart Group ApS" and "SmartGroup" deduplicate cleanly
fn norm(s: &str) -> String {
    const SUFFIXES: &[&str] = &["aps", "as", "gmbh", "llc", "ltd", "inc", "sarl", "sas", "bv", "ab", "oy", "sl", "sa", "plc", "corp", "co"];
    let mut words: Vec<String> = s
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| w.chars().flat_map(char::to_lowercase).collect())
        .collect();
    if words.len() > 1 && words.last().is_some_and(|w| SUFFIXES.contains(&w.as_str())) {
        words.pop();
    }
    words.concat()
}

struct Biz {
    p: P,
    name: String,
    category: String,
    source: String,
    priority: i64,
    attrs: BTreeMap<String, String>,
}

fn of(c: &Claim, d: &Def) -> Option<Biz> {
    let p = c.point()?;
    let attrs: BTreeMap<String, String> = d
        .attrs
        .iter()
        .filter_map(|k| {
            let v = match c.attrs.get(k)? {
                serde_json::Value::String(s) if !s.is_empty() => s.clone(),
                serde_json::Value::Number(n) => n.to_string(),
                serde_json::Value::Bool(b) => b.to_string(),
                _ => return None,
            };
            Some((k.clone(), v))
        })
        .collect();
    let name = c.s("name").map(String::from).or_else(|| attrs.get("brand").cloned())?;
    Some(Biz { p, name, category: c.s("type").unwrap_or("").to_string(), source: c.source.clone(), priority: c.priority, attrs })
}

/// one business per name or brand within `dedupe_m`, the higher-priority source's record kept and
/// filled from the others
fn dedupe(mut v: Vec<Biz>, d: &Def) -> (Vec<Biz>, usize) {
    v.sort_by(|a, b| b.priority.cmp(&a.priority).then(a.source.cmp(&b.source)).then(a.name.cmp(&b.name)));
    let mut out: Vec<Biz> = vec![];
    let mut merged = 0;
    for b in v {
        let same = out.iter().position(|o| {
            gx::dist(o.p, b.p) <= d.dedupe_m && (norm(&o.name) == norm(&b.name) || o.attrs.get("brand").zip(b.attrs.get("brand")).is_some_and(|(x, y)| norm(x) == norm(y)))
        });
        match same {
            Some(i) => {
                merged += 1;
                for (k, v) in b.attrs {
                    out[i].attrs.entry(k).or_insert(v);
                }
                if out[i].category.is_empty() {
                    out[i].category = b.category;
                }
            }
            None => out.push(b),
        }
    }
    (out, merged)
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("business")?;
    let claims: Vec<Biz> = w.facts.kinds().filter(|(k, _)| matches(Some(k), &d.kinds)).flat_map(|(_, v)| v.iter()).filter_map(|c| of(c, &d)).collect();
    let unnamed = w.facts.kinds().filter(|(k, _)| matches(Some(k), &d.kinds)).flat_map(|(_, v)| v.iter()).filter(|c| c.point().is_some() && of(c, &d).is_none()).count();
    let (biz, merged) = dedupe(claims, &d);
    // brand registers: wikidata id -> colour; normalised brand name -> (name, wikidata)
    let brands = w.facts.get(&d.brand_kind);
    let colour_of: BTreeMap<String, String> = brands.iter().filter_map(|c| Some((c.s("wikidata")?.to_string(), c.s("colour")?.to_string()))).collect();
    let brand_named: BTreeMap<String, (String, Option<String>)> = brands.iter().filter_map(|c| Some((norm(c.s("name")?), (c.s("name")?.to_string(), c.s("wikidata").map(String::from))))).collect();
    let boxes: Vec<Option<geo::Rect>> = w.bld.iter().map(|b| b.poly.bounding_rect()).collect();
    for b in w.bld.iter_mut() {
        b.b.business.clear();
    }
    let (mut inside, mut near, mut lost, mut named_brand, mut coloured) = (0, 0, 0, 0, 0);
    for mut z in biz {
        if !z.attrs.contains_key("brand") {
            if let Some((name, qid)) = brand_named.get(&norm(&z.name)) {
                z.attrs.insert("brand".into(), name.clone());
                if let Some(q) = qid {
                    z.attrs.insert("brand_wikidata".into(), q.clone());
                }
                z.attrs.insert("brand_from".into(), d.brand_kind.clone());
                named_brand += 1;
            }
        }
        if !z.attrs.contains_key("colour") {
            if let Some(c) = z.attrs.get("brand_wikidata").and_then(|q| colour_of.get(q)) {
                z.attrs.insert("colour".into(), c.clone());
                z.attrs.insert("colour_from".into(), d.brand_kind.clone());
                coloured += 1;
            }
        }
        let pt = geo::Point(z.p);
        let pr = geo::Rect::new(gx::sub(z.p, P { x: d.match_m, y: d.match_m }), gx::add(z.p, P { x: d.match_m, y: d.match_m }));
        let holder = (0..w.bld.len()).find(|&i| boxes[i].is_some_and(|r| r.contains(&pt)) && w.bld[i].poly.contains(&pt));
        let target = holder.or_else(|| {
            (0..w.bld.len())
                .filter(|&i| boxes[i].is_some_and(|r| r.intersects(&pr)) && !matches(Some(&w.bld[i].b.class), &d.home_classes))
                .map(|i| (i, Euclidean.distance(&pt, &w.bld[i].poly)))
                .filter(|(_, dd)| *dd <= d.match_m)
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(i, _)| i)
        });
        let Some(i) = target else {
            if w.in_bounds(z.p) {
                lost += 1;
            }
            continue;
        };
        if holder.is_some() {
            inside += 1;
        } else {
            near += 1;
        }
        let b = &mut w.bld[i].b;
        b.shop = true;
        b.business.push(Business { name: z.name, category: z.category, source: z.source, p: Some(gx::round_pt(z.p)), attrs: z.attrs });
    }
    for b in w.bld.iter_mut() {
        b.b.business.sort_by(|x, y| (&x.name, &x.category).cmp(&(&y.name, &y.category)));
    }
    w.ledger.observe("businesses in the building holding their point", inside);
    w.ledger.observe("businesses given to the nearest building they may stand in", near);
    w.ledger.observe("businesses mapped by two sources, kept once", merged);
    w.ledger.observe("businesses with a brand", w.bld.iter().flat_map(|b| &b.b.business).filter(|z| z.attrs.contains_key("brand")).count());
    w.ledger.observe("businesses with stated opening hours", w.bld.iter().flat_map(|b| &b.b.business).filter(|z| z.attrs.contains_key("opening_hours")).count());
    w.ledger.observe("businesses whose brand a brand register names", named_brand);
    w.ledger.observe("business colours from a brand register", coloured);
    if lost > 0 {
        w.ledger.gap("businesses with no building within reach (not attached)", format!("{lost} businesses"));
    }
    if unnamed > 0 {
        w.ledger.gap("businesses mapped with no name or brand (not kept as businesses)", format!("{unnamed} points"));
    }
    let branded = w.bld.iter().flat_map(|b| &b.b.business).filter(|z| z.attrs.contains_key("brand_wikidata") && !z.attrs.contains_key("colour")).count();
    if brands.is_empty() {
        w.ledger.gap(
            "brand colours and brand names from a brand register (Wikidata P154 logos, the Name Suggestion Index)",
            format!("no {} source in the tree; {branded} businesses with a brand Wikidata id and no stated colour", d.brand_kind),
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::norm;

    #[test]
    fn norm_strips_corporate_suffixes_for_dedupe() {
        assert_eq!(norm("Smart Group Aps"), norm("SmartGroup"));
        assert_eq!(norm("Acme Baking LLC"), norm("Acme Baking"));
        assert_eq!(norm("AS"), "as");
    }
}
