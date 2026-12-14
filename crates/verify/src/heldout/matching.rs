//! One-to-one matching of withheld areas with map areas (footprints, lots, yard objects), and the
//! boundary agreement of two partitions. Every count is reported as itself: matched pairs, found
//! and right objects, split and merged ones (the earlier evaluation's definitions,
//! `tools/lots/metrics.py`, `tools/yard/check.py`), never a mean of them.

use super::stats::{f1, median, opt, share};
use super::Def;
use geo::{Area, BooleanOps, BoundingRect, Contains, MultiPolygon, Rect};
use map::gx::{self, P};
use serde_json::{json, Value};

pub(crate) fn overlap(a: &Rect, b: &Rect) -> bool {
    a.min().x <= b.max().x && b.min().x <= a.max().x && a.min().y <= b.max().y && b.min().y <= a.max().y
}

/// what matching withheld areas (`truth`) with map areas (`pred`) gives
#[derive(Default, Debug)]
pub(crate) struct Matched {
    pub(crate) truth: usize,
    pub(crate) pred: usize,
    /// the IoU of each one-to-one pair (IoU above `match_iou`: at most one partner each)
    pub(crate) ious: Vec<f64>,
    /// the map area each withheld one is matched with
    pub(crate) partner: Vec<Option<usize>>,
    /// withheld areas covered by map areas over `cover_share` of theirs (found), and map areas
    /// covered by withheld ones over that share (right)
    pub(crate) found: usize,
    pub(crate) right: usize,
    /// withheld areas no map area holds half of, that two or more each hold `split_share` of
    pub(crate) split: usize,
    /// withheld areas whose main map area holds more than half of two or more withheld ones
    pub(crate) merged: usize,
    /// |map area - withheld area| / withheld area of each pair
    pub(crate) area_error: Vec<f64>,
}

/// matches `truth` with `pred`: every overlapping pair's intersection is measured once
pub(crate) fn areas(truth: &[MultiPolygon], pred: &[MultiPolygon], d: &Def) -> Matched {
    let tb: Vec<Option<Rect>> = truth.iter().map(|m| m.bounding_rect()).collect();
    let pb: Vec<Option<Rect>> = pred.iter().map(|m| m.bounding_rect()).collect();
    let ta: Vec<f64> = truth.iter().map(|m| m.unsigned_area()).collect();
    let pa: Vec<f64> = pred.iter().map(|m| m.unsigned_area()).collect();
    // (truth, pred, intersection area)
    let mut pairs: Vec<(usize, usize, f64)> = vec![];
    for (i, t) in truth.iter().enumerate() {
        let Some(r) = tb[i] else { continue };
        for (j, p) in pred.iter().enumerate() {
            if pb[j].is_some_and(|q| overlap(&r, &q)) {
                let a = t.intersection(p).unsigned_area();
                if a > 0.0 {
                    pairs.push((i, j, a));
                }
            }
        }
    }
    let mut m = Matched { truth: truth.len(), pred: pred.len(), partner: vec![None; truth.len()], ..Default::default() };
    let (mut tc, mut pc) = (vec![0.0; truth.len()], vec![0.0; pred.len()]);
    // per withheld area: its largest share in one map area, and that map area
    let mut best: Vec<(f64, Option<usize>)> = vec![(0.0, None); truth.len()];
    let mut quarter = vec![0usize; truth.len()];
    // per map area: how many withheld areas it holds more than half of
    let mut holds = vec![0usize; pred.len()];
    for &(i, j, a) in &pairs {
        tc[i] += a;
        pc[j] += a;
        let s = a / ta[i].max(f64::MIN_POSITIVE);
        if s > best[i].0 {
            best[i] = (s, Some(j));
        }
        quarter[i] += (s >= d.split_share) as usize;
        holds[j] += (s > 0.5) as usize;
        let iou = a / (ta[i] + pa[j] - a).max(f64::MIN_POSITIVE);
        if iou > d.match_iou {
            m.partner[i] = Some(j);
            m.ious.push(iou);
            m.area_error.push((pa[j] - ta[i]).abs() / ta[i].max(f64::MIN_POSITIVE));
        }
    }
    m.found = (0..truth.len()).filter(|&i| tc[i] >= d.cover_share * ta[i] && ta[i] > 0.0).count();
    m.right = (0..pred.len()).filter(|&j| pc[j] >= d.cover_share * pa[j] && pa[j] > 0.0).count();
    m.split = (0..truth.len()).filter(|&i| best[i].0 < 0.5 && quarter[i] >= 2).count();
    m.merged = (0..truth.len()).filter(|&i| best[i].1.is_some_and(|j| holds[j] >= 2)).count();
    m
}

impl Matched {
    pub(crate) fn out(&self, d: &Def) -> Value {
        json!({
            "withheld": self.truth,
            "map": self.pred,
            "matched": self.ious.len(),
            "matched_share": share(self.ious.len(), self.truth),
            "good_fit": share(self.ious.iter().filter(|x| **x >= d.good_iou).count(), self.truth),
            "found": share(self.found, self.truth),
            "right": share(self.right, self.pred),
            "split": share(self.split, self.truth),
            "merged": share(self.merged, self.truth),
            "median_iou": opt(median(&self.ious)),
            "median_area_error": opt(median(&self.area_error)),
        })
    }
}

/// samples every `step` m along a ring or line, with the direction there
pub(crate) fn along(l: &[P], step: f64) -> Vec<(P, P)> {
    let len = gx::length(l);
    if len <= 0.0 {
        return vec![];
    }
    let n = (len / step).ceil().max(1.0) as usize;
    (0..n).map(|k| gx::along(l, len * (k as f64 + 0.5) / n as f64)).collect()
}

pub(crate) fn rings(m: &MultiPolygon) -> Vec<Vec<P>> {
    m.0.iter().flat_map(|p| std::iter::once(p.exterior().0.clone()).chain(p.interiors().iter().map(|r| r.0.clone()))).collect()
}

/// boundary samples of a partition, each tagged with whether it is shared: `tol` across it, on one
/// side or the other, lies another part (a line between two lots, not the edge of the block)
pub(crate) fn boundary(parts: &[MultiPolygon], step: f64, tol: f64, keep: &dyn Fn(P) -> bool) -> (gx::SegIndex, Vec<(P, bool)>) {
    let mut idx = gx::SegIndex::new();
    for (k, a) in parts.iter().enumerate() {
        for r in rings(a) {
            idx.add_line(&r, k);
        }
    }
    let boxes: Vec<Option<Rect>> = parts.iter().map(|m| m.bounding_rect()).collect();
    let other = |k: usize, q: P| parts.iter().enumerate().any(|(j, m)| j != k && boxes[j].is_some_and(|b| b.min().x <= q.x && q.x <= b.max().x && b.min().y <= q.y && q.y <= b.max().y) && m.contains(&geo::Point(q)));
    let mut s = vec![];
    for (k, a) in parts.iter().enumerate() {
        for r in rings(a) {
            for (p, d) in along(&r, step).into_iter().filter(|(p, _)| keep(*p)) {
                let n = gx::mul(gx::perp(d), tol);
                s.push((p, other(k, gx::add(p, n)) || other(k, gx::sub(p, n))));
            }
        }
    }
    (idx, s)
}

/// boundary precision, recall and F1 within `tol`, of all boundaries and of shared ones only
pub(crate) struct Boundary {
    pub(crate) precision: Option<f64>,
    pub(crate) recall: Option<f64>,
    pub(crate) shared_precision: Option<f64>,
    pub(crate) shared_recall: Option<f64>,
}

/// `truth` / `pred` samples (from `boundary`) against the other side's index; `counts` says which
/// predicted samples are judged (where the withheld source says something)
pub(crate) fn boundary_f1(truth: &(gx::SegIndex, Vec<(P, bool)>), pred: &(gx::SegIndex, Vec<(P, bool)>), tol: f64, counts: &dyn Fn(P) -> bool) -> Boundary {
    let rate = |s: &[(P, bool)], other: &gx::SegIndex, only_shared: bool, judged: &dyn Fn(P) -> bool| {
        let (mut n, mut k) = (0usize, 0usize);
        for (p, _) in s.iter().filter(|(_, sh)| !only_shared || *sh) {
            let near = other.near(*p, tol).is_some();
            if near || judged(*p) {
                n += 1;
                k += near as usize;
            }
        }
        (n > 0).then(|| k as f64 / n as f64)
    };
    let always = |_: P| true;
    Boundary {
        precision: rate(&pred.1, &truth.0, false, counts),
        recall: rate(&truth.1, &pred.0, false, &always),
        shared_precision: rate(&pred.1, &truth.0, true, counts),
        shared_recall: rate(&truth.1, &pred.0, true, &always),
    }
}

impl Boundary {
    pub(crate) fn out(&self) -> Value {
        json!({
            "boundary_f1": opt(f1(self.precision, self.recall)),
            "boundary_precision": opt(self.precision),
            "boundary_recall": opt(self.recall),
            "shared_boundary_f1": opt(f1(self.shared_precision, self.shared_recall)),
            "shared_boundary_precision": opt(self.shared_precision),
            "shared_boundary_recall": opt(self.shared_recall),
        })
    }
}
