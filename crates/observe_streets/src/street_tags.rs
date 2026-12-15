//! What the street concept reads from tags beyond the cross-section: register lines lending their
//! facts to the ways they run along, the stated attributes kept on the record, sidewalk tags carried
//! along a named street, bends rounded between unshared vertices, and the side traffic keeps to.

use map::claims::{matches, Claim, Geom};
use map::gx::{self, P};
use serde::Deserialize;
use std::collections::BTreeMap;

/// a register's road lines (a national road database) lend the facts they state to the mapped way
/// they run along, where the way states none
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Register {
    /// evidence claim kind of register lines (claims of mapped ways themselves are skipped)
    pub kind: String,
    /// attributes lent
    pub attrs: Vec<String>,
    /// a register line runs along a way when this share of the way's samples lie within `reach` m
    pub share: f64,
    pub reach: f64,
    pub sample: f64,
}

/// round the bends of a line between its unshared vertices: each corner becomes a quadratic curve
/// whose middle is at most `max_offset` from the vertex, sampled every `step_deg` of turn
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bends {
    pub max_offset: f64,
    pub step_deg: f64,
    /// corners turning less than this (degrees) are left
    pub min_turn: f64,
}

/// the side traffic keeps to, from mapped roundabouts (they turn left under right-hand traffic) and
/// divided roads (the other carriageway lies on the left under right-hand traffic)
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Side {
    /// junction tag value of a roundabout
    pub roundabout: String,
    /// a side is taken when this many ways vote and this share of them agree
    pub min_votes: usize,
    pub share: f64,
}

/// lend register facts to the roads: the count of ways lent something
pub fn register(roads: &mut [Claim], evidence: &[Claim], r: &Register) -> usize {
    let own: std::collections::BTreeSet<String> = roads.iter().map(|c| c.fid.clone()).collect();
    let mut by_source: BTreeMap<&str, Vec<&Claim>> = BTreeMap::new();
    for c in evidence.iter().filter(|c| c.line().is_some() && !own.contains(&c.fid)) {
        by_source.entry(c.source.as_str()).or_default().push(c);
    }
    if by_source.is_empty() {
        return 0;
    }
    let mut lent_roads = vec![false; roads.len()];
    for lines in by_source.values() {
        let mut idx = gx::SegIndex::new();
        for (i, c) in lines.iter().enumerate() {
            idx.add_line(c.line().unwrap(), i);
        }
        for (ri, c) in roads.iter_mut().enumerate() {
            let Some(l) = c.line().cloned() else { continue };
            if r.attrs.iter().all(|a| c.attrs.contains_key(a)) {
                continue;
            }
            let total = gx::length(&l);
            let n = (total / r.sample).ceil().max(1.0) as usize;
            let samples: Vec<usize> = (0..=n)
                .filter_map(|k| {
                    let p = gx::along(&l, total * k as f64 / n as f64).0;
                    idx.near(p, r.reach).map(|(_, _, i)| i)
                })
                .collect();
            let need = r.share * (n + 1) as f64;
            if (samples.len() as f64) < need {
                continue;
            }
            // Vote per attribute value across matched register segments so bidirectional overlapping
            // segments and multi-segment road registers agree when they carry the same value.
            for a in &r.attrs {
                if c.attrs.contains_key(a) {
                    continue;
                }
                let mut vals: BTreeMap<String, (usize, &serde_json::Value)> = BTreeMap::new();
                for &i in &samples {
                    if let Some(x) = lines[i].attrs.get(a).filter(|x| !x.is_null()) {
                        let key = match x {
                            serde_json::Value::String(s) => s.clone(),
                            v => v.to_string(),
                        };
                        vals.entry(key).and_modify(|e| e.0 += 1).or_insert((1, x));
                    }
                }
                if let Some((_, (v, x))) = vals.into_iter().max_by_key(|(_, (v, _))| *v) {
                    if (v as f64) >= need {
                        c.attrs.insert(a.clone(), x.clone());
                        lent_roads[ri] = true;
                    }
                }
            }
        }
    }
    lent_roads.into_iter().filter(|x| *x).count()
}

/// the attributes kept on the street record, as stated (preserving `maxspeed_unit` such as mph
/// from Overture segments when `maxspeed` carries only a bare number)
pub fn attrs_of(c: &Claim, keys: &[String]) -> BTreeMap<String, String> {
    keys.iter()
        .filter_map(|k| {
            let v = c.attrs.get(k)?;
            let mut s = match v {
                serde_json::Value::String(s) => s.clone(),
                serde_json::Value::Null => return None,
                v => v.to_string(),
            };
            if k == "maxspeed" && !s.is_empty() && s.chars().all(|ch| ch.is_ascii_digit() || ch == '.') {
                if let Some(u) = c.s("maxspeed_unit").filter(|u| u.eq_ignore_ascii_case("mph")) {
                    s = format!("{s} {}", u.to_lowercase());
                }
            }
            (!s.is_empty()).then(|| (k.clone(), s))
        })
        .collect()
}

/// a line with its interior corners rounded
pub fn round_bends(l: &[P], b: &Bends) -> Vec<P> {
    if l.len() < 3 {
        return l.to_vec();
    }
    let mut out = vec![l[0]];
    for i in 1..l.len() - 1 {
        let (a, v, c) = (l[i - 1], l[i], l[i + 1]);
        let (u1, u2) = (gx::norm(gx::sub(v, a)), gx::norm(gx::sub(c, v)));
        let turn = gx::cross(u1, u2).atan2(gx::dot(u1, u2)).abs();
        if turn.to_degrees() < b.min_turn {
            out.push(v);
            continue;
        }
        // the curve's middle lies a quarter of |u2 - u1| times the tangent length from the vertex
        let k = gx::len(gx::sub(u2, u1));
        let t = (b.max_offset / (0.5 * 0.5 * k)).min(gx::dist(a, v) / 2.0).min(gx::dist(v, c) / 2.0);
        let (p0, p2) = (gx::sub(v, gx::mul(u1, t)), gx::add(v, gx::mul(u2, t)));
        let n = (turn.to_degrees() / b.step_deg).ceil().max(1.0) as usize;
        for j in 0..=n {
            let s = j as f64 / n as f64;
            let q = gx::add(gx::add(gx::mul(p0, (1.0 - s) * (1.0 - s)), gx::mul(v, 2.0 * s * (1.0 - s))), gx::mul(p2, s * s));
            out.push(q);
        }
    }
    out.push(l[l.len() - 1]);
    out
}

/// signed turn (radians, left positive) along a line
fn turning(l: &[P]) -> f64 {
    l.windows(3)
        .map(|w| {
            let (u, v) = (gx::sub(w[1], w[0]), gx::sub(w[2], w[1]));
            gx::cross(u, v).atan2(gx::dot(u, v))
        })
        .sum()
}

/// votes for right-hand traffic from roundabout ways: (right, left)
pub fn roundabout_votes(roads: &[Claim], s: &Side) -> (usize, usize) {
    let (mut r, mut l) = (0, 0);
    for c in roads.iter().filter(|c| matches(c.s("junction"), &s.roundabout)) {
        if let Geom::Line(pts) = &c.geom {
            let t = turning(pts);
            if t > 0.0 {
                r += 1;
            } else if t < 0.0 {
                l += 1;
            }
        }
    }
    (r, l)
}

/// the side from votes: Some("right" | "left") when enough agree
pub fn side_of(right: usize, left: usize, s: &Side) -> Option<&'static str> {
    let n = right + left;
    if n < s.min_votes {
        return None;
    }
    if right as f64 >= s.share * n as f64 {
        Some("right")
    } else if left as f64 >= s.share * n as f64 {
        Some("left")
    } else {
        None
    }
}

/// sidewalk tags of a named street carried to its pieces that state none, when every piece of the
/// same name and class that states them agrees (both sides alike); index -> (has, inferred)
pub fn carried_sidewalks(names: &[(String, String)], tags: &[[Option<bool>; 2]]) -> Vec<Option<bool>> {
    let mut seen: BTreeMap<(String, String), Option<Option<bool>>> = BTreeMap::new();
    for (k, t) in names.iter().zip(tags) {
        if k.0.is_empty() {
            continue;
        }
        let both = match t {
            [Some(a), Some(b)] if a == b => Some(*a),
            [None, None] => continue,
            _ => None,
        };
        let e = seen.entry(k.clone()).or_insert(Some(both));
        if *e != Some(both) {
            *e = Some(None);
        }
    }
    names.iter().zip(tags).map(|(k, t)| if *t == [None, None] { seen.get(k).copied().flatten().flatten() } else { None }).collect()
}

/// Sidewalk presence on street sides no source describes, from how built up each side is: the
/// building footprint (m^2) standing within `reach` of the side, per metre of street. The relation
/// is fitted on this place's sides that state their sidewalks: the density above which a side has
/// one is the threshold that classifies most of them right (fitted only with `min_samples` sides
/// stating each answer).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fronting {
    pub reach: f64,
    pub min_samples: usize,
}

/// footprint per metre on each side (left, right) of each line
pub fn fronting(lines: &[&[P]], blds: &[(P, f64)], reach: f64) -> Vec<[f64; 2]> {
    lines.iter().map(|l| {
        let len = gx::length(l).max(reach);
        let mut a = [0.0; 2];
        for (c, area) in blds {
            let (q, _, i) = gx::line_closest(*c, l);
            if gx::dist(q, *c) > reach {
                continue;
            }
            let i = i.min(l.len() - 2);
            let t = gx::sub(l[i + 1], l[i]);
            // left of travel is the positive cross product
            a[if gx::cross(t, gx::sub(*c, q)) > 0.0 { 0 } else { 1 }] += area;
        }
        [a[0] / len, a[1] / len]
    }).collect()
}

/// the density threshold that best separates sides with a sidewalk from sides without
pub fn fit_threshold(samples: &[(f64, bool)], min_samples: usize) -> Option<f64> {
    let yes = samples.iter().filter(|s| s.1).count();
    if yes < min_samples || samples.len() - yes < min_samples {
        return None;
    }
    let mut v = samples.to_vec();
    v.sort_by(|a, b| a.0.total_cmp(&b.0));
    // right answers with the threshold just below v[i]: the "no"s before it and the "yes"s from it
    let mut best = (0, v[0].0);
    let mut no_before = 0;
    let mut yes_before = 0;
    for i in 0..v.len() {
        let right = no_before + (yes - yes_before);
        if right > best.0 {
            best = (right, if i == 0 { v[0].0 } else { (v[i - 1].0 + v[i].0) / 2.0 });
        }
        if v[i].1 { yes_before += 1 } else { no_before += 1 }
    }
    Some(best.1)
}

/// whether each class is curbed, from mapped kerbs beside its ways: a class with at least
/// `min_samples` kerbs stating curb or none takes the majority
pub fn curbed_by_class(ways: &[(&[P], &str)], kerbs: &[(Vec<P>, bool)], reach: f64, min_samples: usize) -> BTreeMap<String, bool> {
    let mut idx = gx::SegIndex::new();
    for (i, (l, _)) in ways.iter().enumerate() {
        idx.add_line(l, i);
    }
    let mut votes: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for (pts, curbed) in kerbs {
        let Some(p) = pts.get(pts.len() / 2) else { continue };
        let Some((_, _, i)) = idx.near(*p, reach) else { continue };
        let v = votes.entry(ways[i].1.to_string()).or_default();
        if *curbed { v.0 += 1 } else { v.1 += 1 }
    }
    votes.into_iter().filter(|(_, (y, n))| y + n >= min_samples).map(|(k, (y, n))| (k, y >= n)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn attrs_of_appends_mph_unit_when_bare_number() {
        let mut attrs = BTreeMap::new();
        attrs.insert("maxspeed".into(), json!(30));
        attrs.insert("maxspeed_unit".into(), json!("mph"));
        let c = Claim { source: "overture_transportation".into(), unit: String::new(), fid: "1".into(), kind: "road".into(), geom: Geom::Line(vec![]), attrs, priority: 40, attrs_only: false };
        let got = attrs_of(&c, &["maxspeed".into()]);
        assert_eq!(got.get("maxspeed").map(String::as_str), Some("30 mph"));
    }

    #[test]
    fn register_lends_distinct_attrs_from_multiple_evidence_sources() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let line = vec![P { x: 0.0, y: 0.0 }, P { x: 20.0, y: 0.0 }];
        let mut roads = vec![Claim { source: "osm".into(), unit: String::new(), fid: "r1".into(), kind: "road".into(), geom: Geom::Line(line.clone()), attrs: BTreeMap::new(), priority: 50, attrs_only: false }];
        let ev = vec![
            Claim { source: "speed_reg".into(), unit: String::new(), fid: "s1".into(), kind: "road".into(), geom: Geom::Line(line.clone()), attrs: [("maxspeed".into(), json!(50))].into(), priority: 0, attrs_only: false },
            Claim { source: "aadt_reg".into(), unit: String::new(), fid: "a1".into(), kind: "road".into(), geom: Geom::Line(line), attrs: [("aadt".into(), json!(12000))].into(), priority: 0, attrs_only: false },
        ];
        let reg = Register { kind: "road".into(), attrs: vec!["maxspeed".into(), "aadt".into()], share: 0.5, reach: 1.5, sample: 4.0 };
        assert_eq!(register(&mut roads, &ev, &reg), 1);
        assert_eq!(roads[0].attrs["maxspeed"], json!(50));
        assert_eq!(roads[0].attrs["aadt"], json!(12000));
    }

    #[test]
    fn register_agrees_across_fragmented_segments_with_same_value() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let mut roads = vec![Claim {
            source: "osm".into(),
            unit: String::new(),
            fid: "r1".into(),
            kind: "road".into(),
            geom: Geom::Line(vec![P { x: 0.0, y: 0.0 }, P { x: 30.0, y: 0.0 }]),
            attrs: BTreeMap::new(),
            priority: 50,
            attrs_only: false,
        }];
        let seg = |fid: &str, x0: f64, x1: f64| Claim {
            source: "speed_reg".into(),
            unit: String::new(),
            fid: fid.into(),
            kind: "road".into(),
            geom: Geom::Line(vec![P { x: x0, y: 0.0 }, P { x: x1, y: 0.0 }]),
            attrs: [("maxspeed".into(), json!(30))].into(),
            priority: 0,
            attrs_only: false,
        };
        let ev = vec![seg("s1", 0.0, 10.0), seg("s2", 10.0, 20.0), seg("s3", 20.0, 30.0)];
        let reg = Register { kind: "road".into(), attrs: vec!["maxspeed".into()], share: 0.5, reach: 1.5, sample: 2.0 };
        assert_eq!(register(&mut roads, &ev, &reg), 1);
        assert_eq!(roads[0].attrs["maxspeed"], json!(30));
    }
}
