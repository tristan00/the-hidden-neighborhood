//! Held-out lot partition (EVL-077): every parcel source withheld, the map's lots against the
//! parcels. Panoptic quality (lots matched one to one above the match IoU, Kirillov et al. 2019),
//! boundary precision, recall and F1 within a tolerance, the same for shared boundaries only (lines
//! between two lots, not block edges), merged and split rates, the share of parcels fitted well,
//! the area error of matched lots, and parcels holding a map house that are matched; beside each,
//! the same for the trivial partition (each block one lot). Ported from `tools/lots/score.py` and
//! `tools/lots/metrics.py`; their composite `lot_score` is not: each number stands alone.

use super::matching::{self, boundary, boundary_f1};
use super::stats::{opt, share};
use super::{need, Def, Holdout};
use anyhow::Result;
use geo::{Area, BoundingRect, Contains, InteriorPoint, Intersects, MultiPolygon, Rect};
use map::claims::Claim;
use map::gx::{self, P};
use observe::world::World;
use serde_json::{json, Value};
use std::collections::BTreeMap;

fn in_box(r: &Option<Rect>, p: P) -> bool {
    r.is_some_and(|r| r.min().x <= p.x && p.x <= r.max().x && r.min().y <= p.y && p.y <= r.max().y)
}

/// what a partition `pred` (all its parts; `compared` says which count as lots here) gives against
/// the parcels `all` (`truth`: the compared ones)
#[allow(clippy::too_many_arguments)]
pub(crate) fn partition(d: &Def, all: &[MultiPolygon], truth: &[MultiPolygon], pred: &[MultiPolygon], compared: &dyn Fn(&MultiPolygon) -> bool, tol: f64, win: f64, houses: &[P]) -> Value {
    let ab: Vec<Option<Rect>> = all.iter().map(|m| m.bounding_rect()).collect();
    // a predicted lot counts (as a false one when unmatched) where it stands on withheld parcels:
    // elsewhere the withheld source says nothing
    let on_parcels = |p: P| all.iter().zip(&ab).any(|(a, r)| in_box(r, p) && a.intersects(&geo::Point(p)));
    let m = matching::areas(truth, pred, d);
    let mut used = vec![false; pred.len()];
    for j in m.partner.iter().flatten() {
        used[*j] = true;
    }
    let fp = pred.iter().enumerate().filter(|(j, p)| !used[*j] && compared(p) && p.interior_point().is_some_and(|q| on_parcels(q.0))).count();
    let tp = m.ious.len();
    let fneg = truth.len() - tp;
    let sq = (tp > 0).then(|| m.ious.iter().sum::<f64>() / tp as f64);
    let rq_den = tp as f64 + 0.5 * fp as f64 + 0.5 * fneg as f64;
    let rq = (rq_den > 0.0).then(|| tp as f64 / rq_den);
    let keep = |p: P| p.x.abs() <= win && p.y.abs() <= win;
    let step = tol / 2.0;
    let b = boundary_f1(&boundary(all, step, tol, &keep), &boundary(pred, step, tol, &keep), tol, &on_parcels);
    // parcels holding a map house: does a map lot match them
    let (mut hn, mut hk) = (0, 0);
    for (k, t) in truth.iter().enumerate() {
        if houses.iter().any(|q| t.contains(&geo::Point(*q))) {
            hn += 1;
            hk += m.partner[k].is_some() as usize;
        }
    }
    let mut r = b.out();
    r["lots_compared"] = json!(pred.iter().filter(|p| compared(p)).count());
    r["panoptic_quality"] = opt(sq.zip(rq).map(|(s, r)| s * r).or(rq));
    r["segmentation_quality"] = opt(sq);
    r["recognition_quality"] = opt(rq);
    r["objects"] = m.out(d);
    r["parcels_with_a_map_house"] = json!(hn);
    r["of_them_matched"] = share(hk, hn);
    r
}

/// withheld parcels against the map's lots, beside each block as one lot
pub(crate) fn compare(d: &Def, h: &Holdout, withheld: &[Claim], w: &World) -> Result<Value> {
    let (tol, edge, [amin, amax]) = (need(h.tolerance, h, "tolerance")?, need(h.edge, h, "edge")?, need(h.area, h, "area")?);
    let win = w.half - edge;
    let ok = |m: &MultiPolygon| {
        let a = m.unsigned_area();
        a >= amin && a <= amax && m.interior_point().is_some_and(|p| p.x().abs() <= win && p.y().abs() <= win)
    };
    let mut all: Vec<MultiPolygon> = withheld.iter().filter_map(|c| c.area().cloned()).collect();
    // a parcel stacked on a larger one (a condominium unit) is part of it
    all.sort_by(|a, b| b.unsigned_area().total_cmp(&a.unsigned_area()));
    let boxes: Vec<Option<Rect>> = all.iter().map(|m| m.bounding_rect()).collect();
    let stacked: Vec<bool> = (0..all.len())
        .map(|i| {
            let Some(p) = all[i].interior_point() else { return true };
            (0..i).any(|j| in_box(&boxes[j], p.0) && all[j].contains(&p))
        })
        .collect();
    let all: Vec<MultiPolygon> = all.into_iter().zip(stacked).filter(|(_, s)| !s).map(|(m, _)| m).collect();
    let truth: Vec<MultiPolygon> = all.iter().filter(|m| ok(m)).cloned().collect();
    let lots: Vec<MultiPolygon> = w.lots.iter().map(|l| l.poly.clone()).collect();
    let houses: Vec<P> = w.lots.iter().filter_map(|l| l.house).filter_map(|b| w.bld.get(b)?.poly.interior_point().map(|p| p.0)).collect();
    let mut by_source: BTreeMap<String, usize> = BTreeMap::new();
    for l in w.lots.iter().filter(|l| ok(&l.poly)) {
        *by_source.entry(l.rec.source.clone()).or_default() += 1;
    }
    let mut m = partition(d, &all, &truth, &lots, &ok, tol, win, &houses);
    m["lots_by_source"] = json!(by_source);
    let blocks: Vec<MultiPolygon> = w.blocks.0.iter().map(|p| gx::mp(p.clone())).collect();
    let base = partition(d, &all, &truth, &blocks, &ok, tol, win, &houses);
    Ok(json!({
        "compare": format!("withheld parcels ({amin}-{amax} m2, inside the square less {edge} m) against the map's lots: panoptic quality (one-to-one matches above IoU {}), boundary F1 within {tol} m, of all boundaries and of those between two lots, merged and split parcels", d.match_iou),
        "parcels_compared": truth.len(),
        "map": m,
        "baseline": {"what": "each block one lot", "scores": base},
    }))
}
