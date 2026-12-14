//! Barriers from every source fused into one set (LOT41). Sources come in tiers (`fusion.tiers`:
//! mapped lines first, then what the imagery shows, then what the lidar shows). A line is kept
//! where nothing of its own or a higher tier already runs along it (sampled, by direction and
//! distance); the parts of it that run along one are the same barrier seen again, and give that
//! barrier what it lacks: a height, a form, a material, a colour, a kind. No line is moved.

use super::def::Fusion;
use super::Draft;
use map::gx::{self, P};
use std::collections::BTreeMap;

fn pts(b: &map::schema::Barrier) -> Vec<P> {
    b.line.iter().map(|q| P { x: q[0], y: q[1] }).collect()
}

/// p lies along the line, heading its way
fn along(p: P, dir: P, line: &[P], tol: f64, cos: f64) -> bool {
    line.windows(2).any(|w| {
        let l = gx::dist(w[0], w[1]);
        if l <= 0.0 {
            return false;
        }
        let u = gx::mul(gx::sub(w[1], w[0]), 1.0 / l);
        let t = gx::dot(gx::sub(p, w[0]), u);
        gx::dot(dir, u).abs() >= cos && t >= -tol && t <= l + tol && gx::seg_dist(p, w[0], w[1]) < tol
    })
}

/// the runs of a line not covered (sampled every `step`), each at least `least` long
pub(super) fn uncovered(line: &[P], step: f64, least: f64, covered: impl Fn(P, P) -> bool) -> Vec<Vec<P>> {
    let (mut runs, mut cur): (Vec<Vec<P>>, Vec<P>) = (vec![], vec![]);
    for w in line.windows(2) {
        let l = gx::dist(w[0], w[1]);
        if l <= 0.0 {
            continue;
        }
        let dir = gx::mul(gx::sub(w[1], w[0]), 1.0 / l);
        let n = (l / step).ceil().max(1.0) as usize;
        for k in 0..n {
            let at = |t: f64| gx::lerp(w[0], w[1], t);
            if covered(at((k as f64 + 0.5) / n as f64), dir) {
                if cur.len() > 1 {
                    runs.push(std::mem::take(&mut cur));
                }
                cur.clear();
                continue;
            }
            if cur.is_empty() {
                cur.push(at(k as f64 / n as f64));
            }
            let end = at((k + 1) as f64 / n as f64);
            // straight within a segment: only its corners stay
            if k > 0 && cur.len() > 1 {
                *cur.last_mut().unwrap() = end;
            } else {
                cur.push(end);
            }
        }
    }
    if cur.len() > 1 {
        runs.push(cur);
    }
    runs.retain(|r| gx::length(r) >= least);
    runs
}

fn bbox(l: &[P]) -> (P, P) {
    let lo = l.iter().fold(P { x: f64::MAX, y: f64::MAX }, |a, p| P { x: a.x.min(p.x), y: a.y.min(p.y) });
    let hi = l.iter().fold(P { x: f64::MIN, y: f64::MIN }, |a, p| P { x: a.x.max(p.x), y: a.y.max(p.y) });
    (lo, hi)
}

/// lines bucketed by the cells their boxes touch
struct Grid {
    cell: f64,
    m: BTreeMap<(i64, i64), Vec<usize>>,
}

impl Grid {
    fn keys(&self, l: &[P], pad: f64) -> Vec<(i64, i64)> {
        let (lo, hi) = bbox(l);
        let c = |v: f64| (v / self.cell).floor() as i64;
        (c(lo.x - pad)..=c(hi.x + pad)).flat_map(|i| (c(lo.y - pad)..=c(hi.y + pad)).map(move |j| (i, j))).collect()
    }
    fn insert(&mut self, l: &[P], id: usize) {
        for k in self.keys(l, 0.0) {
            self.m.entry(k).or_default().push(id);
        }
    }
    fn near(&self, l: &[P], pad: f64) -> Vec<usize> {
        let mut v: Vec<usize> = self.keys(l, pad).iter().filter_map(|k| self.m.get(k)).flatten().copied().collect();
        v.sort_unstable();
        v.dedup();
        v
    }
}

/// what one barrier can give another that lacks it; the counts by attribute
fn donate(to: &mut Draft, from: &Draft, unknown: &str, untyped: &str, n: &mut BTreeMap<String, usize>) {
    let src = |a: &str| from.b.attr_src.get(a).cloned().unwrap_or_else(|| from.b.source.clone());
    let mut got = |to: &mut Draft, a: &str| {
        to.b.attr_src.insert(a.into(), src(a));
        *n.entry(a.into()).or_default() += 1;
    };
    if to.height.is_none() && from.height.is_some() {
        to.height = from.height;
        got(to, "height");
    }
    if to.b.form == unknown && from.b.form != unknown {
        to.b.form = from.b.form.clone();
        got(to, "form");
    }
    if to.b.material == unknown && from.b.material != unknown {
        to.b.material = from.b.material.clone();
        got(to, "material");
    }
    if to.b.colour.is_empty() && !from.b.colour.is_empty() {
        to.b.colour = from.b.colour.clone();
        got(to, "colour");
    }
    if to.b.kind == untyped && from.b.kind != untyped {
        to.b.kind = from.b.kind.clone();
        got(to, "kind");
    }
    for (k, v) in &from.b.attrs {
        to.b.attrs.entry(k.clone()).or_insert_with(|| v.clone());
    }
}

/// the drafts of every tier fused; the attributes given across, counted by attribute
pub(super) fn fuse(drafts: Vec<Draft>, d: &Fusion, unknown: &str, untyped: &str) -> (Vec<Draft>, BTreeMap<String, usize>, usize) {
    let mut by_tier: Vec<Vec<Draft>> = (0..d.tiers.len()).map(|_| vec![]).collect();
    for dr in drafts {
        let t = dr.tier.min(d.tiers.len() - 1);
        by_tier[t].push(dr);
    }
    let last = d.tiers.len() - 1;
    let mut out: Vec<Draft> = vec![];
    let mut grid = Grid { cell: d.cell, m: BTreeMap::new() };
    let mut given: BTreeMap<String, usize> = BTreeMap::new();
    let mut dropped = 0;
    for (tier, mut list) in by_tier.into_iter().enumerate() {
        list.sort_by(|a, b| gx::length(&pts(&b.b)).total_cmp(&gx::length(&pts(&a.b))));
        for b in list {
            let line = pts(&b.b);
            let total = gx::length(&line);
            if total <= 0.0 {
                continue;
            }
            let hedge = b.b.kind == "hedge";
            let near = grid.near(&line, d.tol_donate);
            let covers = |i: usize, p: P, dir: P| {
                let o = &out[i];
                let same_tier = o.tier == tier;
                let tol = if same_tier { d.tol_same } else { d.tol_lower };
                // the last tier's lines (the lidar's) are covered by any barrier; others by one of their kind
                (((o.b.kind == "hedge") == hedge) || (tier == last && !same_tier)) && along(p, dir, &pts(&o.b), tol, d.cos)
            };
            let least = if total < d.short { d.least_short } else { d.least };
            let runs = uncovered(&line, d.sample, least, |p, dir| near.iter().any(|&i| covers(i, p, dir)));
            let kept: f64 = runs.iter().map(|r| gx::length(r)).sum();
            if kept < total - d.sample {
                // the parts seen again give the barriers they run along what those lack
                for &i in &near {
                    let ol = pts(&out[i].b);
                    let free: f64 = uncovered(&ol, d.sample, 0.0, |p, dir| along(p, dir, &line, d.tol_donate, d.cos)).iter().map(|r| gx::length(r)).sum();
                    if free < d.donor_share * gx::length(&ol) {
                        donate(&mut out[i], &b, unknown, untyped, &mut given);
                    }
                }
            }
            if runs.is_empty() {
                dropped += 1;
            }
            for r in runs {
                let id = out.len();
                grid.insert(&r, id);
                let mut nb = Draft { b: b.b.clone(), height: b.height, tier: b.tier, prof: b.prof };
                nb.b.line = gx::line_of(&r);
                out.push(nb);
            }
        }
    }
    (out, given, dropped)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::barrier::def::Def;
    use map::schema::Barrier;

    fn draft(kind: &str, l: &[[f64; 2]], tier: usize, height: Option<f64>, src: &str) -> Draft {
        Draft { b: Barrier { kind: kind.into(), material: "unknown".into(), form: "unknown".into(), line: l.to_vec(), source: src.into(), ..Default::default() }, height, tier, prof: None }
    }

    #[test]
    fn an_untagged_mapped_fence_gets_its_lidar_height_and_keeps_its_line() {
        let d: Def = crate::test_def("barrier");
        let mapped = draft("barrier", &[[0.0, 0.0], [20.0, 0.0]], 0, None, "osm");
        let mut lid = draft("fence", &[[1.0, 0.3], [19.0, 0.2]], 2, Some(1.7), "lidar");
        lid.b.form = "open".into();
        // a lidar line elsewhere stays
        let other = draft("fence", &[[0.0, 10.0], [15.0, 10.0]], 2, Some(1.2), "lidar");
        let (out, given, dropped) = fuse(vec![lid, mapped, other], &d.fusion, "unknown", "barrier");
        assert_eq!(out.len(), 2, "{:?}", out.iter().map(|x| &x.b.line).collect::<Vec<_>>());
        assert_eq!(dropped, 1);
        let m = out.iter().find(|x| x.b.source == "osm").unwrap();
        assert_eq!(m.height, Some(1.7));
        assert_eq!(m.b.form, "open");
        assert_eq!(m.b.kind, "fence");
        assert_eq!(m.b.line, vec![[0.0, 0.0], [20.0, 0.0]]);
        assert_eq!(m.b.attr_src.get("height").map(String::as_str), Some("lidar"));
        assert_eq!(given.get("height"), Some(&1));
    }

    #[test]
    fn a_longer_lower_tier_line_keeps_its_uncovered_part() {
        let d: Def = crate::test_def("barrier");
        let mapped = draft("fence", &[[0.0, 0.0], [10.0, 0.0]], 0, Some(1.5), "osm");
        let lid = draft("fence", &[[0.0, 0.2], [30.0, 0.2]], 2, Some(1.7), "lidar");
        let (out, _, _) = fuse(vec![mapped, lid], &d.fusion, "unknown", "barrier");
        assert_eq!(out.len(), 2);
        let l = out.iter().find(|x| x.b.source == "lidar").unwrap();
        assert!(l.b.line[0][0] > 9.0 && (l.b.line[l.b.line.len() - 1][0] - 30.0).abs() < 1e-6, "{:?}", l.b.line);
        // the mapped fence states its own height: the lidar's does not replace it
        assert_eq!(out.iter().find(|x| x.b.source == "osm").unwrap().height, Some(1.5));
    }
}
