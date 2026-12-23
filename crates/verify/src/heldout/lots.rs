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

#[allow(clippy::too_many_arguments)]
pub(crate) fn partition(d: &Def, all: &[MultiPolygon], truth: &[MultiPolygon], pred: &[MultiPolygon], compared: &dyn Fn(&MultiPolygon) -> bool, tol: f64, win: f64, houses: &[P]) -> Value {
    let ab: Vec<Option<Rect>> = all.iter().map(|m| m.bounding_rect()).collect();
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

pub(crate) fn compare(d: &Def, h: &Holdout, withheld: &[Claim], w: &World, filled: Option<&map::schema::Map>) -> Result<Value> {
    let (tol, edge, [amin, amax]) = (need(h.tolerance, h, "tolerance")?, need(h.edge, h, "edge")?, need(h.area, h, "area")?);
    let win = w.half - edge;
    let ok = |m: &MultiPolygon| {
        let a = m.unsigned_area();
        a >= amin && a <= amax && m.interior_point().is_some_and(|p| p.x().abs() <= win && p.y().abs() <= win)
    };
    let mut all: Vec<MultiPolygon> = withheld.iter().filter_map(|c| c.area().cloned()).collect();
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
    let (lots, houses, by_source) = match filled {
        Some(m) => {
            let lots: Vec<MultiPolygon> = m.lots.iter().map(|l| gx::poly_of(&l.rings)).collect();
            let houses: Vec<P> = m
                .lots
                .iter()
                .filter(|l| !l.buildings.is_empty())
                .filter_map(|l| l.buildings.first().and_then(|&b| m.buildings.get(b)).and_then(|b| gx::poly_of(&b.rings).interior_point().map(|p| p.0)))
                .collect();
            let mut by_source: BTreeMap<String, usize> = BTreeMap::new();
            for (l, poly) in m.lots.iter().zip(&lots) {
                if ok(poly) {
                    *by_source.entry(l.source.clone()).or_default() += 1;
                }
            }
            (lots, houses, by_source)
        }
        None => {
            let lots: Vec<MultiPolygon> = w.lots.iter().map(|l| l.poly.clone()).collect();
            let houses: Vec<P> = w.lots.iter().filter(|l| !l.rec.buildings.is_empty()).filter_map(|l| l.rec.buildings.first().and_then(|&b| w.bld.get(b)?.poly.interior_point().map(|p| p.0))).collect();
            let mut by_source: BTreeMap<String, usize> = BTreeMap::new();
            for l in w.lots.iter().filter(|l| ok(&l.poly)) {
                *by_source.entry(l.rec.source.clone()).or_default() += 1;
            }
            (lots, houses, by_source)
        }
    };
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

#[cfg(test)]
mod tests {
    use super::*;
    use map::area::{ObservedArea, ObservedBuilding};
    use map::claims::{ByKind, Geom};
    use map::ledger::Ledger;
    use observe::world::Place;

    #[test]
    fn parcels_holdout_evaluates_fill_voronoi_lots() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let d: Def = map::defs::load("verify").unwrap();
        let h = d.holdout.iter().find(|h| h.name == "parcels").unwrap();
        assert_eq!(h.stage, "fill");
        assert_eq!(h.also_withhold, "cama_*");

        let mut area = ObservedArea::default();
        area.meta.lat = 52.0;
        area.meta.lon = 5.0;
        area.meta.half_size = 60.0;
        area.blocks = gx::rings_of(&gx::mp(gx::rect_poly(-50.0, -50.0, 50.0, 50.0)));
        let b0 = gx::mp(gx::rect_poly(-30.0, -10.0, -15.0, 10.0));
        let b1 = gx::mp(gx::rect_poly(15.0, -10.0, 30.0, 10.0));
        area.buildings.push(ObservedBuilding { id: 0, class: Some("house".into()), rings: gx::rings_of(&b0), ..Default::default() });
        area.buildings.push(ObservedBuilding { id: 1, class: Some("house".into()), rings: gx::rings_of(&b1), ..Default::default() });

        let mut filled = area.to_unfilled_map();
        let mut ledger = Ledger::default();
        let mut ctx = fill::Ctx { map: &mut filled, area: Some(&area), ledger: &mut ledger, country: Some("NLD".into()) };
        fill::complete::run(&mut ctx).unwrap();
        assert_eq!(filled.lots.len(), 2);

        let w = World::new(Place { lat: 52.0, lon: 5.0, half: 60.0, label: "t".into() }, ByKind::default(), vec![], Ledger::default());
        let p0 = Claim { kind: "parcel".into(), source: "parcels_nl_brk".into(), unit: String::new(), fid: "0".into(), priority: 1, attrs_only: false, geom: Geom::Area(gx::mp(gx::rect_poly(-50.0, -50.0, 0.0, 50.0))), attrs: Default::default() };
        let p1 = Claim { kind: "parcel".into(), source: "parcels_nl_brk".into(), unit: String::new(), fid: "1".into(), priority: 1, attrs_only: false, geom: Geom::Area(gx::mp(gx::rect_poly(0.0, -50.0, 50.0, 50.0))), attrs: Default::default() };

        let res_stage1 = compare(&d, h, &[p0.clone(), p1.clone()], &w, None).unwrap();
        assert_eq!(res_stage1["map"]["panoptic_quality"], json!(0.0));

        let res_fill = compare(&d, h, &[p0, p1], &w, Some(&filled)).unwrap();
        let pq = res_fill["map"]["panoptic_quality"].as_f64().unwrap();
        assert!(pq > 0.9, "expected Voronoi fill PQ > 0.9, got {pq}");
        assert_eq!(res_fill["map"]["lots_by_source"]["derived"], json!(2));
    }
}
