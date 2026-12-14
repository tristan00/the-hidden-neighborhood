//! Held-out street cross-sections (EVL-078): stated carriageway widths against the map street
//! along each withheld road (beside always the median stated width, and each road its class's
//! median), and stated sidewalks per side (present or not, and their width) against the map
//! street's sides. Ported from `tools/lots/streets.py` and `tools/eval_describer.py` street scores;
//! the earlier truth raster drawn from the evaluation set is not: stated widths only.

use super::matching::along;
use super::stats::{commonest, median, quantile, share, Cat, Num};
use super::{def_range, need, Def, Holdout};
use anyhow::Result;
use map::claims::{matches, Claim};
use map::gx::{self, P};
use observe::world::World;
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// the map street lying along each sample of a withheld road: (street, same direction) per sample,
/// None where no parallel map street is within reach
fn along_streets(w: &World, l: &[P], step: f64, reach: f64, parallel: f64) -> Vec<Option<(usize, bool)>> {
    let half = w.half;
    let lines: Vec<Vec<P>> = w.map.streets.iter().map(|s| s.line.iter().map(|q| P { x: q[0], y: q[1] }).collect()).collect();
    let mut idx = gx::SegIndex::new();
    for (i, l) in lines.iter().enumerate() {
        idx.add_line(l, i);
    }
    along(l, step)
        .into_iter()
        .filter(|(p, _)| p.x.abs() <= half && p.y.abs() <= half)
        .map(|(p, t)| {
            idx.tags_near(p, reach)
                .into_iter()
                .filter_map(|i| {
                    let seg = lines[i].windows(2).min_by(|a, b| gx::seg_dist(p, a[0], a[1]).total_cmp(&gx::seg_dist(p, b[0], b[1])))?;
                    let c = gx::dot(gx::norm(gx::sub(seg[1], seg[0])), t);
                    (c.abs() >= parallel).then(|| (gx::seg_dist(p, seg[0], seg[1]), i, c > 0.0))
                })
                .min_by(|a, b| a.0.total_cmp(&b.0))
                .map(|(_, i, same)| (i, same))
        })
        .collect()
}

/// stated carriageway widths against the map street along each withheld road
pub(crate) fn widths(d: &Def, h: &Holdout, withheld: &[Claim], w: &World) -> Result<Value> {
    let (parallel, min_len) = (need(h.parallel, h, "parallel")?, need(h.min_length, h, "min_length")?);
    let [v0, v1] = def_range("street", "width_valid")?;
    let streets = &w.map.streets;
    let how = |i: usize| -> String {
        let s = &streets[i];
        let has = |n: &str| s.inferred.iter().any(|x| x == n);
        if has("width") {
            match w.ledger.params.get(&format!("street.class.{}.width", s.class)).map(|p| p.how) {
                Some("measured") => "inferred: its class's width measured around the place".into(),
                _ => "inferred: its class's width in defs".into(),
            }
        } else if has("width_from_continuing_street") {
            "inferred: copied from a continuing street".into()
        } else if !has("lanes") {
            "stated lanes times the lane width".into()
        } else {
            "measured in the imagery".into()
        }
    };
    let (mut num, mut by_class) = (Num::default(), BTreeMap::<String, Vec<(f64, f64)>>::new());
    let (mut short, mut unmatched) = (0, 0);
    for c in withheld {
        let (Some(l), Some(stated)) = (c.line(), c.f("width").filter(|x| *x >= v0 && *x <= v1)) else { continue };
        let ss = along_streets(w, l, d.sample, h.reach, parallel);
        if (ss.len() as f64) * d.sample < min_len {
            short += 1;
            continue;
        }
        let got: Vec<(f64, usize)> = ss.iter().flatten().map(|(i, _)| (streets[*i].half[0] + streets[*i].half[1], *i)).collect();
        // most of the road must lie along map streets
        if got.len() * 2 < ss.len() {
            unmatched += 1;
            continue;
        }
        let width = median(&got.iter().map(|g| g.0).collect::<Vec<_>>()).unwrap_or(f64::NAN);
        let mut hows: BTreeMap<String, usize> = BTreeMap::new();
        for g in &got {
            *hows.entry(how(g.1)).or_default() += 1;
        }
        let hw = commonest(&hows).map(|x| x.0.clone()).unwrap_or_default();
        num.add(stated, width, &hw);
        by_class.entry(c.s("class").unwrap_or("").to_string()).or_default().push((stated, width));
    }
    let mut r = num.out();
    // a second baseline: each road the median stated width of its class
    let mut cls_err: Vec<f64> = vec![];
    for v in by_class.values() {
        if let Some(m) = median(&v.iter().map(|x| x.0).collect::<Vec<_>>()) {
            cls_err.extend(v.iter().map(|x| (m - x.0).abs()));
        }
    }
    r["baseline_by_class"] = json!({"what": "each road the median stated width of its class here", "median_abs_error": quantile(&cls_err, 0.5), "p90_abs_error": quantile(&cls_err, crate::P90)});
    Ok(json!({
        "compare": format!("stated road width against the carriageway width of the parallel map street within {} m, sampled every {} m (median along the road)", h.reach, d.sample),
        "too_short_here": short,
        "not_along_a_map_street": unmatched,
        "width": r,
    }))
}

/// a road's stated sidewalk on each side of its line (left, right): present, absent, or not said.
/// `sidewalk` names the sides (`both`, `left`, `right`, or a word for all or none), the per-side
/// keys override it; `present` and `absent` are the words for yes and no
pub(crate) fn stated_sides(c: &Claim, present: &str, absent: &str) -> [Option<bool>; 2] {
    let word = |v: Option<&str>| -> Option<bool> {
        let v = v?;
        if matches(Some(v), present) {
            Some(true)
        } else if matches(Some(v), absent) {
            Some(false)
        } else {
            None
        }
    };
    let mut s = match c.s("sidewalk") {
        Some("left") => [Some(true), Some(false)],
        Some("right") => [Some(false), Some(true)],
        v => [word(v); 2],
    };
    if let Some(b) = word(c.s("sidewalk_both")) {
        s = [Some(b); 2];
    }
    for (k, side) in ["sidewalk_left", "sidewalk_right"].iter().enumerate() {
        if let Some(b) = word(c.s(side)) {
            s[k] = Some(b);
        }
    }
    s
}

/// stated sidewalks per side against the map street along the road: present or not (beside always
/// the commonest stated answer), stated widths (beside always the median), both sides right
pub(crate) fn cross_section(d: &Def, h: &Holdout, withheld: &[Claim], w: &World) -> Result<Value> {
    let (parallel, min_len) = (need(h.parallel, h, "parallel")?, need(h.min_length, h, "min_length")?);
    let streets = &w.map.streets;
    let (mut presence, mut width) = (Cat::default(), Num::default());
    let (mut both_right, mut both_n, mut short, mut unmatched) = (0, 0, 0, 0);
    let names = ["left", "right"];
    for c in withheld {
        let Some(l) = c.line() else { continue };
        let sides = stated_sides(c, &h.present, &h.absent);
        let widths = [c.f("sidewalk_left_width").or(c.f("sidewalk_width")), c.f("sidewalk_right_width").or(c.f("sidewalk_width"))];
        if sides.iter().all(|s| s.is_none()) && widths.iter().all(|x| x.is_none()) {
            continue;
        }
        let ss = along_streets(w, l, d.sample, h.reach, parallel);
        if (ss.len() as f64) * d.sample < min_len {
            short += 1;
            continue;
        }
        let got: Vec<(usize, bool)> = ss.iter().flatten().copied().collect();
        if got.len() * 2 < ss.len() {
            unmatched += 1;
            continue;
        }
        // per side of the withheld road: the map's sidewalk width along it (median), and how
        let mut agree = 0;
        let mut told = 0;
        for k in 0..2 {
            let on: Vec<(f64, bool)> = got.iter().map(|(i, same)| {
                let side = if *same { k } else { 1 - k };
                (streets[*i].sidewalk[side], streets[*i].inferred.iter().any(|x| *x == format!("sidewalk_{}", names[side])))
            }).collect();
            let mw = median(&on.iter().map(|x| x.0).collect::<Vec<_>>()).unwrap_or(0.0);
            let guessed = on.iter().filter(|x| x.1).count() * 2 > on.len();
            let how = if guessed { "inferred: its class's share of streets with sidewalks" } else { "stated by another source or measured" };
            let yes_no = |b: bool| if b { "present" } else { "absent" };
            if let Some(s) = sides[k] {
                presence.add(yes_no(s), yes_no(mw > 0.0), how);
                told += 1;
                agree += (s == (mw > 0.0)) as usize;
            }
            if let Some(sw) = widths[k].filter(|_| mw > 0.0) {
                width.add(sw, mw, how);
            }
        }
        if told == 2 {
            both_n += 1;
            both_right += (agree == 2) as usize;
        }
    }
    Ok(json!({
        "compare": format!("stated sidewalks per side of each road against the parallel map street within {} m (the side read along the road's own direction)", h.reach),
        "too_short_here": short,
        "not_along_a_map_street": unmatched,
        "sidewalk_present": presence.out(),
        "sidewalk_width_m": width.out(),
        "both_sides_right": share(both_right, both_n),
        "verge": {"result": "no truth here", "needs": "stated verge widths per side (a city kerb and sidewalk layer)"},
    }))
}

#[cfg(test)]
mod t {
    use super::*;
    use serde_json::json;

    fn road(attrs: &[(&str, &str)]) -> Claim {
        Claim {
            source: "t".into(),
            unit: String::new(),
            fid: String::new(),
            kind: "road".into(),
            geom: map::claims::Geom::Line(vec![P { x: 0.0, y: 0.0 }, P { x: 1.0, y: 0.0 }]),
            attrs: attrs.iter().map(|(k, v)| (k.to_string(), json!(v))).collect(),
            priority: 0,
            attrs_only: false,
        }
    }

    #[test]
    fn stated_sides_read_the_tag_forms() {
        let (p, a) = ("yes|both|separate", "no|none");
        assert_eq!(stated_sides(&road(&[("sidewalk", "both")]), p, a), [Some(true), Some(true)]);
        assert_eq!(stated_sides(&road(&[("sidewalk", "right")]), p, a), [Some(false), Some(true)]);
        assert_eq!(stated_sides(&road(&[("sidewalk", "no")]), p, a), [Some(false), Some(false)]);
        assert_eq!(stated_sides(&road(&[("sidewalk_left", "separate"), ("sidewalk_right", "no")]), p, a), [Some(true), Some(false)]);
        assert_eq!(stated_sides(&road(&[("sidewalk_both", "no")]), p, a), [Some(false), Some(false)]);
        assert_eq!(stated_sides(&road(&[]), p, a), [None, None]);
    }
}
