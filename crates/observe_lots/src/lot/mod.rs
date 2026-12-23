use observe_buildings::building::Def as BDef;
use map::area::ObservedLanduse;
use map::claims::Claim;
use map::gx::{self};
use observe::world::{LotW, World};
use map::street::StreetWidths;
use anyhow::Result;
use geo::{Area, BooleanOps, BoundingRect, Contains, Distance, Euclidean, InteriorPoint, Intersects, MultiPolygon};
use serde::Deserialize;

mod facts;
mod split;
mod waste;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Parcel {
    min_area: f64,
    stacked_share: f64,
}

#[derive(Deserialize)]
struct Terrace {
    touch: f64,
    cell: f64,
    min_area: f64,
    min_size_ratio: f64,
}

#[derive(Deserialize)]
struct Def {
    residential_use: String,
    non_house_use: String,
    house_class: String,
    parcel: Parcel,
    terrace: Terrace,
    facts: facts::Facts,
    edge_tol: f64,
}

fn dwelling(d: &Def, land_use: &str) -> Option<bool> {
    let u = land_use.to_uppercase();
    let any = |words: &str| words.split('|').any(|w| !w.is_empty() && u.contains(&w.to_uppercase()));
    let rural_or_infra = [
        "FARMLAND", "MEADOW", "PASTURE", "GRASS", "ORCHARD", "VINEYARD", "FOREST", "WOOD",
        "SCRUB", "HEATH", "ALLOTMENT", "HIGHWAY", "MOTORWAY", "ROAD", "WATER", "RESERVOIR",
        "BASIN", "DRAIN", "VERGE", "MEDIAN", "FARM", "CROP", "FIELD",
    ];
    if any(&d.non_house_use) || rural_or_infra.iter().any(|w| u.contains(w)) {
        Some(false)
    } else if any(&d.residential_use) {
        Some(true)
    } else {
        None
    }
}

fn street_edge_index(w: &World, sw: &StreetWidths) -> (gx::SegIndex, Vec<(f64, bool)>, f64) {
    let mut idx = gx::SegIndex::new();
    let mut meta = Vec::new();
    let mut max_r = 0.0f64;
    for e in &w.net.edges {
        let st = &w.area.streets[e.street];
        if e.bridge || st.context || st.class == "tunnel" || matches!(st.class.as_str(), "service" | "parking_aisle" | "driveway") {
            continue;
        }
        let (def_hw, _) = sw.half_and_verge(&st.class, None, st.lanes.map(|l| l as f64));
        let outer = e.hw[0].into_iter().chain(e.hw[1]).reduce(f64::max).unwrap_or(def_hw);
        let major = matches!(st.class.as_str(), "motorway" | "trunk" | "primary" | "link");
        let id = meta.len();
        idx.add_line(&e.pts, id);
        meta.push((outer, major));
        max_r = max_r.max(outer + 10.0);
    }
    (idx, meta, max_r)
}

fn is_road_median(poly: &geo::Polygon, idx: &gx::SegIndex, meta: &[(f64, bool)], max_r: f64) -> bool {
    if meta.is_empty() {
        return false;
    }
    let ring = &poly.exterior().0;
    let perim = gx::length(ring);
    if perim <= 0.0 {
        return false;
    }
    let width_est = 2.0 * poly.unsigned_area() / perim.max(1.0);
    if width_est > 15.0 {
        return false;
    }
    let mut samples = Vec::new();
    for s in ring.windows(2) {
        let d = gx::dist(s[0], s[1]);
        let n = (d / 4.0).ceil().max(1.0) as usize;
        for k in 0..n {
            samples.push(gx::lerp(s[0], s[1], (k as f64 + 0.5) / n as f64));
        }
    }
    if samples.is_empty() {
        return false;
    }
    let mut on_road = 0usize;
    let mut on_hw = 0usize;
    for &q in &samples {
        if let Some((_, dist, id)) = idx.near(q, max_r) {
            let (outer, major) = meta[id];
            if dist <= outer + 2.0 {
                on_road += 1;
            }
            if major && dist <= outer + 8.0 {
                on_hw += 1;
            }
        }
    }
    let road_share = on_road as f64 / samples.len() as f64;
    let hw_share = on_hw as f64 / samples.len() as f64;
    road_share >= 0.65 || hw_share >= 0.45
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("lot")?;
    let bd: BDef = w.def("building")?;
    let claims: Vec<Claim> = w.facts.get("parcel").to_vec();
    let parcels: Vec<(usize, MultiPolygon, String)> = claims.iter().enumerate().filter_map(|(k, c)| Some((k, c.area()?.clone(), c.s("use").unwrap_or("").to_string()))).filter(|(_, a, _)| a.intersects(&w.bounds)).collect();
    let parcel_bbs: Vec<Option<geo::Rect>> = parcels.iter().map(|(_, a, _)| a.bounding_rect()).collect();
    let parcel_areas: Vec<f64> = parcels.iter().map(|(_, a, _)| a.unsigned_area()).collect();
    let bb_hit = |a: Option<geo::Rect>, b: Option<geo::Rect>| a.zip(b).is_some_and(|(x, y)| x.intersects(&y));
    let mut order: Vec<usize> = (0..parcels.len()).collect();
    order.sort_by(|a, b| parcel_areas[*b].total_cmp(&parcel_areas[*a]).then(claims[parcels[*a].0].key().cmp(&claims[parcels[*b].0].key())));
    let mut kept: Vec<usize> = vec![];
    let mut stacked = 0;
    for &i in &order {
        let a = &parcels[i].1;
        let ai = parcel_areas[i];
        let bi = parcel_bbs[i];
        if kept.iter().any(|&k| bb_hit(parcel_bbs[k], bi) && parcels[k].1.intersection(a).unsigned_area() > d.parcel.stacked_share * ai) {
            stacked += 1;
            continue;
        }
        kept.push(i);
    }
    let pblocks = crate::block::parcel_blocks(w)?;
    let bld_pts: Vec<geo::Point> = w.bld.iter().filter_map(|b| b.poly.interior_point()).collect();
    let group_polys: Vec<(MultiPolygon, bool)> = {
        use rayon::prelude::*;
        kept
            .par_iter()
            .map(|&i| {
                let u = &parcels[i].1;
                let raw_area = gx::inter(u, &w.bounds).unsigned_area();
                let mut clipped = gx::inter(u, &gx::parts_near(&pblocks, u));
                clipped.0.retain(|p| p.unsigned_area() >= d.parcel.min_area);
                let has_bld = u.bounding_rect().is_some_and(|ub| bld_pts.iter().any(|p| ub.contains(p) && u.contains(p)));
                let is_row = !has_bld && raw_area > 0.0 && clipped.unsigned_area() < 0.5 * raw_area;
                (clipped, is_row)
            })
            .collect()
    };
    let sw = StreetWidths::load()?;
    let (road_idx, road_meta, max_road_r) = street_edge_index(w, &sw);
    let mut lots: Vec<LotW> = vec![];
    let mut dropped_row = 0;
    let mut dropped_median = 0;
    for (&i, (a, is_row)) in kept.iter().zip(group_polys) {
        if is_row {
            dropped_row += 1;
            continue;
        }
        if a.unsigned_area() < d.parcel.min_area {
            continue;
        }
        let use_ = (!parcels[i].2.is_empty()).then(|| parcels[i].2.clone());
        let mine: Vec<&Claim> = vec![&claims[parcels[i].0]];
        let lot_facts = facts::of_claims(&d.facts, &mine);
        for poly in a.0 {
            if poly.unsigned_area() < d.parcel.min_area {
                continue;
            }
            let has_bld = poly
                .bounding_rect()
                .is_some_and(|pb| bld_pts.iter().any(|p| pb.contains(p) && poly.contains(p)));
            if !has_bld && is_road_median(&poly, &road_idx, &road_meta, max_road_r) {
                dropped_median += 1;
                continue;
            }
            let id = lots.len();
            let mut l = LotW::new(id, MultiPolygon(vec![poly]), "parcel", use_.clone());
            l.rec.facts = lot_facts.clone();
            lots.push(l);
        }
    }
    w.ledger.observe("lots from a parcel source", lots.len());
    w.ledger.observe("parcels dropped as road right-of-way corridors", dropped_row);
    w.ledger.observe("parcel pieces dropped as road or highway medians", dropped_median);
    w.ledger.observe("parcels stacked on a larger parcel", stacked);
    w.ledger.observe("lots with facts their parcel states (storeys, year, units, garage, materials)", lots.iter().filter(|l| !l.rec.facts.is_empty()).count());
    let owner_of = |lots: &[LotW], w: &World| -> Vec<Option<usize>> {
        let lot_bbs: Vec<Option<geo::Rect>> = lots.iter().map(|l| l.poly.bounding_rect()).collect();
        w.bld
            .iter()
            .map(|b| {
                b.poly.interior_point().and_then(|p| {
                    let c = p.0;
                    lots.iter().zip(&lot_bbs).position(|(l, bb)| {
                        bb.is_some_and(|r| c.x >= r.min().x && c.x <= r.max().x && c.y >= r.min().y && c.y <= r.max().y) && l.poly.contains(&p)
                    })
                })
            })
            .collect()
    };
    let mut owner = owner_of(&lots, w);
    let addrs = w.addresses(false);
    let mut units = 0;
    let n0 = lots.len();
    let mut replaced = vec![false; n0];
    for li in 0..n0 {
        let homes: Vec<usize> = (0..w.bld.len()).filter(|&b| owner[b] == Some(li) && w.bld[b].b.class.as_deref() == Some(d.house_class.as_str())).collect();
        if homes.len() < 2 {
            continue;
        }
        let fps: Vec<MultiPolygon> = homes.iter().map(|&b| w.bld[b].poly.clone()).collect();
        let (min_a, max_a) = fps.iter().map(|f| f.unsigned_area()).fold((f64::INFINITY, 0.0_f64), |(lo, hi), a| (lo.min(a), hi.max(a)));
        if max_a <= 0.0 || min_a / max_a < d.terrace.min_size_ratio {
            continue;
        }
        let distinct_addrs: std::collections::BTreeSet<&str> = addrs
            .iter()
            .filter(|(p, _)| fps.iter().any(|f| f.contains(&geo::Point(*p))))
            .map(|(_, k)| k.as_str())
            .collect();
        if distinct_addrs.len() == 1 {
            continue;
        }
        let rows = split::rows(&fps, d.terrace.touch);
        if rows.len() != 1 || rows[0].len() != homes.len() {
            continue;
        }
        let Some(parts) = split::by_footprint(&lots[li].poly, &fps, d.terrace.cell, d.terrace.min_area) else { continue };
        let parent_d = Euclidean.distance(&lots[li].poly, &w.net.outer);
        if parts.iter().any(|p| Euclidean.distance(p, &w.net.outer) > parent_d.max(2.0) + 1.0) {
            continue;
        }
        replaced[li] = true;
        for part in parts {
            let id = lots.len();
            let mut l = LotW::new(id, part, "parcel", lots[li].rec.land_use.clone());
            l.rec.facts = lots[li].rec.facts.clone();
            l.flag("terrace_unit");
            lots.push(l);
            units += 1;
        }
    }
    if replaced.iter().any(|r| *r) {
        let mut keep = replaced.iter().map(|r| !r).chain(std::iter::repeat(true));
        lots.retain(|_| keep.next().unwrap_or(true));
        for (i, l) in lots.iter_mut().enumerate() {
            l.rec.id = i;
        }
        owner = owner_of(&lots, w);
    }
    w.ledger.observe("terrace unit lots: parcels holding a row of homes split along their party walls", units);
    let mut landuses: Vec<(i64, String, geo::Rect, MultiPolygon)> = w
        .facts
        .get("landuse")
        .iter()
        .filter_map(|c| {
            let a = c.area()?;
            let u = c.s("use")?.trim();
            if u.is_empty() {
                return None;
            }
            w.area.landuse.push(ObservedLanduse {
                use_: u.to_string(),
                rings: gx::rings_of(a),
                source: c.source.clone(),
                priority: c.priority,
                far_pct: c.f("far_pct").filter(|x| *x >= 0.0),
                bcr_pct: c.f("bcr_pct").filter(|x| *x >= 0.0),
                zoning_code: c.s("zoning_code").map(str::trim).filter(|s| !s.is_empty()).map(str::to_string),
            });
            Some((c.priority, u.to_string(), a.bounding_rect()?, a.clone()))
        })
        .collect();
    landuses.sort_by(|a, b| b.0.cmp(&a.0));
    let (mut from_landuse, mut from_building, mut handed) = (0, 0, std::collections::BTreeMap::<&str, usize>::new());
    for (li, lot) in lots.iter_mut().enumerate() {
        let mut mine: Vec<usize> = (0..w.bld.len()).filter(|&b| owner[b] == Some(li)).collect();
        mine.sort_by(|a, b| w.bld[*b].poly.unsigned_area().total_cmp(&w.bld[*a].poly.unsigned_area()).then(a.cmp(b)));
        lot.rec.buildings = mine.clone();
        let main = mine.iter().copied().find(|&b| w.bld[b].b.class.as_ref().and_then(|cl| bd.class.get(cl)).is_some_and(|k| k.main));
        let mut dw = lot.rec.land_use.as_deref().and_then(|u| dwelling(&d, u));
        if lot.rec.land_use.is_none() {
            if let Some(pt) = lot.poly.interior_point() {
                if let Some((_, u, _, _)) = landuses.iter().find(|(_, _, r, a)| r.contains(&pt) && a.contains(&pt)) {
                    dw = dwelling(&d, u);
                    lot.rec.land_use = Some(u.clone());
                    lot.flag("use_from_landuse");
                    from_landuse += 1;
                }
            }
        }
        if lot.rec.land_use.is_none() {
            if let Some(u) = main.and_then(|m| w.bld[m].b.use_.clone()).filter(|u| !u.is_empty()) {
                dw = dwelling(&d, &u);
                lot.rec.land_use = Some(u);
                lot.flag("use_from_building");
                from_building += 1;
            }
        }
        if let Some(m) = main {
            if !lot.rec.facts.is_empty() {
                for a in facts::hand(&d.facts, &lot.rec.facts, &mut w.bld[m], "parcel") {
                    *handed.entry(a).or_default() += 1;
                }
            }
        }
        lot.rec.dwelling = dw.or_else(|| main.is_some_and(|m| w.bld[m].b.class.as_deref() == Some(d.house_class.as_str())).then_some(true));
    }
    w.ledger.observe("lots whose use comes from a mapped land-use zone (no parcel use)", from_landuse);
    w.ledger.observe("lots whose use is their main building's stated use (no parcel use)", from_building);
    for (a, n) in handed {
        w.ledger.observe(&format!("main buildings given the {a} their parcel states"), n);
    }
    let mut bbs: Vec<Option<geo::Rect>> = lots.iter().map(|l| l.poly.bounding_rect()).collect();
    let mut keep = vec![true; lots.len()];
    for i in 1..lots.len() {
        let Some(bi) = bbs[i] else { continue };
        let over: Vec<MultiPolygon> = (0..i)
            .filter(|&j| keep[j] && bbs[j].is_some_and(|bj| bi.intersects(&bj)))
            .map(|j| lots[j].poly.clone())
            .collect();
        if !over.is_empty() {
            let trimmed = gx::clean(gx::minus(&lots[i].poly, &gx::union_all(&over)));
            if trimmed.0.is_empty() || trimmed.unsigned_area() < d.parcel.min_area {
                keep[i] = false;
                bbs[i] = None;
            } else {
                lots[i].poly = trimmed;
                bbs[i] = lots[i].poly.bounding_rect();
            }
        }
    }
    if keep.iter().any(|&k| !k) {
        let mut idx = 0usize;
        lots.retain(|_| {
            let k = keep[idx];
            idx += 1;
            k
        });
        for (id, l) in lots.iter_mut().enumerate() {
            l.rec.id = id;
        }
    }
    for l in lots.iter_mut() {
        let r = l.poly.bounding_rect().unwrap();
        if r.min().x <= -w.half + d.edge_tol || r.min().y <= -w.half + d.edge_tol || r.max().x >= w.half - d.edge_tol || r.max().y >= w.half - d.edge_tol {
            l.flag("cut_by_map_edge");
        }
        l.rec.rings = gx::rings_of(&l.poly);
    }
    w.lots = lots;
    waste::attach(w);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::gx::P;
    use map::area::{ObservedBuilding, ObservedStreet};
    use map::claims::{ByKind, Geom};
    use map::ledger::Ledger;
    use observe::world::{Bld, Edge, Place};

    #[test]
    fn drops_highway_median_and_marks_observed_farmland_non_dwelling() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let parcel = Claim {
            kind: "parcel".into(),
            source: "parcels_nl_brk".into(),
            unit: String::new(),
            fid: "p0".into(),
            priority: 1,
            attrs_only: false,
            geom: Geom::Area(gx::mp(gx::rect_poly(-140.0, -140.0, 30.0, 140.0))),
            attrs: Default::default(),
        };
        let farm_parcel = Claim {
            kind: "parcel".into(),
            source: "parcels_nl_brk".into(),
            unit: String::new(),
            fid: "p1".into(),
            priority: 1,
            attrs_only: false,
            geom: Geom::Area(gx::mp(gx::rect_poly(40.0, 40.0, 120.0, 120.0))),
            attrs: serde_json::from_value(serde_json::json!({ "use": "farmland" })).unwrap(),
        };
        let bld_poly = gx::mp(gx::rect_poly(-120.0, -120.0, -110.0, -110.0));
        let bld_claim = Claim {
            kind: "building".into(),
            source: "osm".into(),
            unit: String::new(),
            fid: "b0".into(),
            priority: 1,
            attrs_only: false,
            geom: Geom::Area(bld_poly.clone()),
            attrs: serde_json::from_value(serde_json::json!({ "class": "house" })).unwrap(),
        };
        let mut w = World::new(Place { lat: 52.21, lon: 5.39, half: 150.0, label: "nl_0013".into() }, ByKind::new(vec![parcel, farm_parcel]), vec![], Ledger::default());
        let l1 = vec![P { x: -150.0, y: 10.0 }, P { x: 150.0, y: 10.0 }];
        let l2 = vec![P { x: -150.0, y: -10.0 }, P { x: 150.0, y: -10.0 }];
        w.area.streets.push(ObservedStreet { id: 0, class: "motorway".into(), line: gx::line_of(&l1), ..Default::default() });
        w.area.streets.push(ObservedStreet { id: 1, class: "motorway".into(), line: gx::line_of(&l2), ..Default::default() });
        w.net.edges.push(Edge { street: 0, pts: l1.clone(), hw: [Some(6.0), Some(6.0)], verge: [Some(1.0), Some(1.0)], walk: [None, None], bridge: false, kerb_seen: [false, false], curbed: None, shared: false, walk_line: [None, None] });
        w.net.edges.push(Edge { street: 1, pts: l2.clone(), hw: [Some(6.0), Some(6.0)], verge: [Some(1.0), Some(1.0)], walk: [None, None], bridge: false, kerb_seen: [false, false], curbed: None, shared: false, walk_line: [None, None] });
        w.net.outer = gx::union_all(&[gx::strip(&l1, 7.0, 7.0), gx::strip(&l2, 7.0, 7.0)]);
        w.bld.push(Bld {
            b: ObservedBuilding { id: 0, class: Some("house".into()), rings: gx::rings_of(&bld_poly), ..Default::default() },
            poly: bld_poly,
            claim: bld_claim,
        });
        crate::block::run(&mut w).unwrap();
        run(&mut w).unwrap();
        let median_pt = geo::Point(P { x: 0.0, y: 0.0 });
        assert!(!w.lots.iter().any(|l| l.poly.contains(&median_pt)));
        let house_lot = w.lots.iter().find(|l| !l.rec.buildings.is_empty()).unwrap();
        assert_eq!(house_lot.rec.dwelling, Some(true));
        assert!(w.lots.iter().all(|l| l.poly.0.len() == 1));
        let farm_lot = w.lots.iter().find(|l| l.rec.land_use.as_deref() == Some("farmland")).unwrap();
        assert_eq!(farm_lot.rec.dwelling, Some(false));
    }
}
