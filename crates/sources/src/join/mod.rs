pub(crate) mod delimited;
mod tables;

use anyhow::{bail, Context, Result};
use map::claims::Claim;
use map::proj::Proj;
use serde::Deserialize;
use serde_json::Value;
use sources_core::manifest::{load_all, Manifest};
use sources_core::Got;
use std::collections::{BTreeMap, BTreeSet};

pub use tables::Table;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    joins: String,
    key_attr: String,
    key: Key,
    table: Table,
    #[serde(default)]
    pick: Vec<(String, String)>,
    combine: String,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Key {
    pub form: String,
    #[serde(default)]
    pub first: Option<usize>,
}

impl Key {
    pub fn norm(&self, v: &Value) -> Option<String> {
        let t = tables::text(v)?;
        let k = match self.form.as_str() {
            "digits" => {
                let d: String = t.chars().filter(|c| c.is_ascii_digit()).collect();
                match self.first {
                    Some(n) if d.len() >= n => d[..n].to_string(),
                    Some(_) => return None,
                    None => d,
                }
            }
            _ => t.to_uppercase(),
        };
        (!k.is_empty()).then_some(k)
    }
}

pub type Row = BTreeMap<String, Value>;

fn as_num(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

fn order(rows: &mut [Row], pick: &[(String, String)]) {
    rows.sort_by(|a, b| {
        for (f, how) in pick {
            let (x, y) = (a.get(f).and_then(as_num), b.get(f).and_then(as_num));
            let o = match (x, y) {
                (Some(x), Some(y)) if how == "min" => x.total_cmp(&y),
                (Some(x), Some(y)) => y.total_cmp(&x),
                (Some(_), None) => std::cmp::Ordering::Less,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                _ => std::cmp::Ordering::Equal,
            };
            if o.is_ne() {
                return o;
            }
        }
        std::cmp::Ordering::Equal
    });
}

fn attrs_of(m: &Manifest, p: &Params, rows: &mut Vec<Row>) -> BTreeMap<String, Value> {
    order(rows, &p.pick);
    let mut out: BTreeMap<String, Value> = BTreeMap::new();
    let take = if p.combine == "sum" { rows.len() } else { rows.len().min(1) };
    for row in rows.iter().take(take) {
        for (_, a) in m.apply(row, "row") {
            for (k, v) in a {
                match (out.get(&k).and_then(as_num), as_num(&v), p.combine.as_str()) {
                    (Some(x), Some(y), "sum") => {
                        out.insert(k, Value::from(x + y));
                    }
                    _ => {
                        out.entry(k).or_insert(v);
                    }
                }
            }
        }
    }
    out
}

fn params(m: &Manifest) -> Result<Params> {
    let p: Params = serde_json::from_value(m.params.clone()).with_context(|| format!("{} params", m.id))?;
    if !["first", "sum"].contains(&p.combine.as_str()) {
        bail!("{}: combine must be first or sum, not {}", m.id, p.combine);
    }
    if !["text", "digits"].contains(&p.key.form.as_str()) {
        bail!("{}: key form must be text or digits, not {}", m.id, p.key.form);
    }
    if let Some((f, h)) = p.pick.iter().find(|(_, h)| h != "max" && h != "min") {
        bail!("{}: pick {f}: {h} is not max or min", m.id);
    }
    Ok(p)
}

pub fn joined_id(m: &Manifest) -> Result<String> {
    Ok(params(m)?.joins)
}

fn match_spatial(parents: &[Claim], matched: &BTreeMap<usize, BTreeMap<String, Value>>, spatial_rows: Vec<(geo::Coord, Row)>) -> BTreeMap<usize, Vec<Row>> {
    use geo::{Area, BoundingRect, Contains, Distance, Euclidean};
    let areas: Vec<(usize, geo::Rect, f64)> = parents
        .iter()
        .enumerate()
        .filter(|(i, _)| !matched.contains_key(i))
        .filter_map(|(i, c)| {
            let a = c.area()?;
            Some((i, a.bounding_rect()?, a.unsigned_area()))
        })
        .collect();
    let mut by_parent: BTreeMap<usize, Vec<Row>> = BTreeMap::new();
    for (pt, r) in spatial_rows {
        let gp = geo::Point(pt);
        let inside = areas
            .iter()
            .filter(|(_, bb, _)| pt.x >= bb.min().x && pt.x <= bb.max().x && pt.y >= bb.min().y && pt.y <= bb.max().y)
            .filter(|(i, _, _)| parents[*i].area().is_some_and(|a| a.contains(&gp)))
            .min_by(|a, b| a.2.total_cmp(&b.2))
            .map(|(i, _, _)| *i);
        let target = inside.or_else(|| {
            let pad = 3.0;
            areas
                .iter()
                .filter(|(_, bb, _)| pt.x >= bb.min().x - pad && pt.x <= bb.max().x + pad && pt.y >= bb.min().y - pad && pt.y <= bb.max().y + pad)
                .filter_map(|(i, _, _)| {
                    let d = Euclidean.distance(parents[*i].area()?, &gp);
                    (d <= pad).then_some((*i, d))
                })
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(i, _)| i)
        });
        if let Some(i) = target {
            by_parent.entry(i).or_default().push(r);
        }
    }
    by_parent
}

pub fn join(m: &Manifest, parents: &[Claim], proj: &Proj, half: f64) -> Result<(BTreeMap<usize, BTreeMap<String, Value>>, bool, String)> {
    let p = params(m)?;
    let mut raw: BTreeSet<String> = BTreeSet::new();
    let mut by_norm: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (i, c) in parents.iter().enumerate() {
        let Some(v) = c.attrs.get(&p.key_attr) else { continue };
        let Some(k) = p.key.norm(v) else { continue };
        raw.insert(tables::text(v).unwrap_or_default());
        by_norm.entry(k).or_default().push(i);
    }
    if by_norm.is_empty() {
        return Ok((BTreeMap::new(), true, format!("no claim of {} carries {}", p.joins, p.key_attr)));
    }
    let wanted: BTreeSet<String> = by_norm.keys().cloned().collect();
    let reach = parents.iter().filter_map(|c| extent(&c.geom)).fold(half, f64::max);
    let (rows, hit) = tables::rows(&m.id, &p.table, &raw.into_iter().collect::<Vec<_>>(), &wanted, &p.key, &read(m, &p), proj, reach)?;
    let mut grouped: BTreeMap<String, Vec<Row>> = BTreeMap::new();
    let mut spatial_rows: Vec<(geo::Coord, Row)> = vec![];
    for (k, pt, r) in rows {
        if let Some(k) = k.filter(|k| wanted.contains(k)) {
            grouped.entry(k).or_default().push(r);
        } else if let Some(pt) = pt {
            spatial_rows.push((pt, r));
        }
    }
    let mut out = BTreeMap::new();
    let mut found = 0;
    for (k, mut rs) in grouped {
        let a = attrs_of(m, &p, &mut rs);
        if a.is_empty() {
            continue;
        }
        found += 1;
        for &i in &by_norm[&k] {
            out.insert(i, a.clone());
        }
    }
    let mut spatial = 0;
    if !spatial_rows.is_empty() {
        for (i, mut rs) in match_spatial(parents, &out, spatial_rows) {
            let a = attrs_of(m, &p, &mut rs);
            if !a.is_empty() {
                out.insert(i, a);
                spatial += 1;
            }
        }
    }
    let note = if spatial > 0 {
        format!("{found} of {} keys of {} found in the table and {spatial} matched spatially; {} claims enriched", by_norm.len(), p.joins, out.len())
    } else {
        format!("{found} of {} keys of {} found in the table with attributes; {} claims enriched", by_norm.len(), p.joins, out.len())
    };
    Ok((out, hit, note))
}

fn read(m: &Manifest, p: &Params) -> Vec<String> {
    let mut f: BTreeSet<String> = p.pick.iter().map(|(x, _)| x.clone()).collect();
    for r in &m.rules {
        let made: BTreeSet<&String> = r.attrs.keys().chain(r.derive.keys()).collect();
        f.extend(r.attrs.values().flat_map(|v| v.split('|')).map(String::from));
        f.extend(r.when.keys().cloned());
        for (_, x, y) in r.derive.values() {
            f.extend([x, y].into_iter().filter_map(|o| o.as_str()).flat_map(|v| v.split('|')).filter(|v| !made.contains(&v.to_string())).map(String::from));
        }
    }
    f.into_iter().collect()
}

fn extent(g: &map::claims::Geom) -> Option<f64> {
    use geo::BoundingRect;
    let r = match g {
        map::claims::Geom::Point(p) => geo::Rect::new(*p, *p),
        map::claims::Geom::Line(l) => geo::LineString::new(l.clone()).bounding_rect()?,
        map::claims::Geom::Area(a) => a.bounding_rect()?,
    };
    Some([r.min().x, r.min().y, r.max().x, r.max().y].into_iter().map(f64::abs).fold(0.0, f64::max))
}

pub fn merge(c: &mut Claim, add: &BTreeMap<String, Value>) {
    for (k, v) in add {
        match (c.attrs.get_mut(k), v) {
            (Some(Value::Array(have)), Value::Array(more)) => {
                for x in more {
                    if !have.contains(x) {
                        have.push(x.clone());
                    }
                }
            }
            (Some(_), _) => {}
            (None, v) => {
                c.attrs.insert(k.clone(), v.clone());
            }
        }
    }
}

pub fn fetch(m: &Manifest, proj: &Proj, half: f64) -> Result<Got> {
    let parent_id = joined_id(m)?;
    let ms = load_all(&map::defs::root().join("sources"))?;
    let parent = ms.iter().find(|x| x.id == parent_id).with_context(|| format!("{}: joins {parent_id}, which is not a manifest", m.id))?;
    let mut claims = match crate::fetch_one(parent, proj, half, &[], &[])? {
        Got::Claims(c, ..) => c,
        Got::Nothing(why) => return Ok(Got::Nothing(format!("{parent_id} has nothing here: {why}"))),
        Got::Raster(..) => bail!("{}: joins {parent_id}, which gives a raster", m.id),
    };
    let (add, hit, note) = join(m, &claims, proj, half)?;
    let mut out = vec![];
    for (i, a) in add {
        merge(&mut claims[i], &a);
        out.push(claims[i].clone());
    }
    if out.is_empty() {
        return Ok(Got::Nothing(note));
    }
    Ok(Got::Claims(out, hit, note))
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::claims::Geom;

    fn rect_claim(x0: f64, y0: f64, x1: f64, y1: f64) -> Claim {
        let poly = geo::Polygon::new(geo::LineString::from(vec![(x0, y0), (x1, y0), (x1, y1), (x0, y1), (x0, y0)]), vec![]);
        Claim {
            source: "parent".into(),
            unit: "parent".into(),
            fid: "1".into(),
            kind: "building".into(),
            geom: Geom::Area(geo::MultiPolygon::new(vec![poly])),
            attrs: BTreeMap::new(),
            priority: 40,
            attrs_only: false,
        }
    }

    #[test]
    fn spatial_fallback_prefers_containing_then_nearest_within_pad() {
        let parents = vec![rect_claim(0.0, 0.0, 10.0, 10.0), rect_claim(20.0, 0.0, 30.0, 10.0)];
        let matched = BTreeMap::new();
        let row = |id: &str| BTreeMap::from([("id".into(), Value::from(id))]);
        let res = match_spatial(
            &parents,
            &matched,
            vec![
                (geo::Coord { x: 5.0, y: 5.0 }, row("inside")),
                (geo::Coord { x: 18.0, y: 5.0 }, row("near")),
                (geo::Coord { x: 50.0, y: 50.0 }, row("far")),
            ],
        );
        assert_eq!(res.len(), 2);
        assert_eq!(res[&0][0]["id"], "inside");
        assert_eq!(res[&1][0]["id"], "near");
    }
}
