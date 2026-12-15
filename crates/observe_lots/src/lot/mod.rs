//! Lots: parcels first. A parcel becomes a lot (clipped to its block); condominium unit parcels on
//! one building become one lot; parcels stacked on a larger parcel belong to it; a parcel holding a
//! row of homes that share party walls is split per unit (`split`). Land no parcel covers stays open
//! land, except around homes: there the nearest-building partition of the free land. Whether a lot is a dwelling comes from
//! the parcel's land use, else from its main building's stated use, else from its main building's
//! class. What the parcel states (storeys, year, units, garage, wall and roof cover) is kept on the
//! lot and handed to the main building where nothing else states it (`facts`). Yards are the `yard`
//! concept's.

use observe_buildings::building::{self, Def as BDef};
use map::claims::{matches, Claim};
use map::gx::{self, P};
use observe::world::{LotW, World};
use anyhow::Result;
use geo::{Area, BooleanOps, BoundingRect, Contains, Distance, Euclidean, InteriorPoint, Intersects, MultiPolygon};
use serde::Deserialize;

mod facts;
mod split;
mod waste;
pub mod yard;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Parcel {
    min_area: f64,
    /// a parcel this share inside a larger one is stacked on it
    stacked_share: f64,
    /// unit parcels: smaller than this and mostly on one building
    unit_max_area: f64,
    unit_on_building: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Derived {
    cell: f64,
    /// land farther than this from every house is not part of a derived lot
    max_dist: f64,
    min_area: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Terrace {
    /// footprints this close share a party wall
    touch: f64,
    cell: f64,
    /// a unit's piece of the parcel must be at least this large, else the parcel stays whole
    min_area: f64,
    /// smallest-to-largest footprint ratio below this is a house + attached wing/garage, not a row
    min_size_ratio: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    residential_use: String,
    non_house_use: String,
    house_class: String,
    dwelling_classes: String,
    accessory_class: String,
    /// a building whose source states only that it is a building (OSM building=yes)
    untyped_types: String,
    parcel: Parcel,
    derived: Derived,
    terrace: Terrace,
    facts: facts::Facts,
    /// public land (parks, schools) gets no derived lots
    public_use: String,
    edge_tol: f64,
}

/// Some(true) dwelling, Some(false) not, None unknown (no use, or a value that is not a land use)
fn dwelling(d: &Def, land_use: &str) -> Option<bool> {
    let u = land_use.to_uppercase();
    let any = |words: &str| words.split('|').any(|w| !w.is_empty() && u.contains(&w.to_uppercase()));
    if any(&d.non_house_use) {
        Some(false)
    } else if any(&d.residential_use) {
        Some(true)
    } else {
        None
    }
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("lot")?;
    let bd: BDef = w.def("building")?;
    let claims: Vec<Claim> = w.facts.get("parcel").to_vec();
    let parcels: Vec<(usize, MultiPolygon, String)> = claims.iter().enumerate().filter_map(|(k, c)| Some((k, c.area()?.clone(), c.s("use").unwrap_or("").to_string()))).filter(|(_, a, _)| a.intersects(&w.bounds)).collect();
    let parcel_bbs: Vec<Option<geo::Rect>> = parcels.iter().map(|(_, a, _)| a.bounding_rect()).collect();
    let parcel_areas: Vec<f64> = parcels.iter().map(|(_, a, _)| a.unsigned_area()).collect();
    let bld_bbs: Vec<Option<geo::Rect>> = w.bld.iter().map(|b| b.poly.bounding_rect()).collect();
    let bb_hit = |a: Option<geo::Rect>, b: Option<geo::Rect>| a.zip(b).is_some_and(|(x, y)| x.intersects(&y));
    // stacked parcels belong to the larger one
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
    // unit parcels on one building merge
    let mut groups: Vec<(Vec<usize>, Option<usize>)> = vec![];
    for &i in &kept {
        let a = &parcels[i].1;
        let ai = parcel_areas[i];
        let bi = parcel_bbs[i];
        let on = if ai < d.parcel.unit_max_area {
            w.bld.iter().enumerate().position(|(j, b)| bb_hit(bld_bbs[j], bi) && b.poly.intersection(a).unsigned_area() > d.parcel.unit_on_building * ai)
        } else {
            None
        };
        match on.and_then(|b| groups.iter().position(|g| g.1 == Some(b))) {
            Some(g) => groups[g].0.push(i),
            None => groups.push((vec![i], on)),
        }
    }
    let group_polys: Vec<MultiPolygon> = {
        use rayon::prelude::*;
        groups
            .par_iter()
            .map(|(members, _)| {
                let u = if members.len() == 1 {
                    parcels[members[0]].1.clone()
                } else {
                    let polys: Vec<MultiPolygon> = members.iter().map(|&i| parcels[i].1.clone()).collect();
                    gx::union_all(&polys)
                };
                gx::inter(&u, &gx::parts_near(&w.blocks, &u))
            })
            .collect()
    };
    let mut lots: Vec<LotW> = vec![];
    let mut merged_units = 0;
    for ((members, _), a) in groups.iter().zip(group_polys) {
        if a.unsigned_area() < d.parcel.min_area {
            continue;
        }
        if members.len() > 1 {
            merged_units += members.len();
        }
        let use_ = members.iter().map(|&i| parcels[i].2.clone()).find(|u| !u.is_empty()).unwrap_or_default();
        let id = lots.len();
        let mut l = LotW::new(id, a, "parcel", &use_);
        let mine: Vec<&Claim> = members.iter().map(|&i| &claims[parcels[i].0]).collect();
        l.rec.facts = facts::of_claims(&d.facts, &mine);
        lots.push(l);
    }
    w.ledger.observe("lots from a parcel source", lots.len());
    w.ledger.observe("parcels stacked on a larger parcel", stacked);
    w.ledger.observe("unit parcels merged into one lot", merged_units);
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
    // a row of homes sharing party walls on one parcel: one lot per unit
    let mut owner = owner_of(&lots, w);
    let addrs = w.addresses(false);
    let mut units = 0;
    let n0 = lots.len();
    let mut replaced = vec![false; n0];
    for li in 0..n0 {
        let homes: Vec<usize> = (0..w.bld.len()).filter(|&b| owner[b] == Some(li) && w.bld[b].b.class == d.house_class).collect();
        if homes.len() < 2 {
            continue;
        }
        let fps: Vec<MultiPolygon> = homes.iter().map(|&b| w.bld[b].poly.clone()).collect();
        let (min_a, max_a) = fps.iter().map(|f| f.unsigned_area()).fold((f64::INFINITY, 0.0_f64), |(lo, hi), a| (lo.min(a), hi.max(a)));
        if max_a <= 0.0 || min_a / max_a < d.terrace.min_size_ratio {
            continue;
        }
        // when mapped addresses cover the parcel's houses, a single house number means one home
        // (e.g. a house and its separately-polygonised attached wing), not a multi-unit terrace
        let distinct_addrs: std::collections::BTreeSet<&str> = addrs
            .iter()
            .filter(|(p, _)| fps.iter().any(|f| f.contains(&geo::Point(*p))))
            .map(|(_, k)| k.as_str())
            .collect();
        if distinct_addrs.len() == 1 {
            continue;
        }
        let rows = split::rows(&fps, d.terrace.touch);
        // only a parcel that is one row of units
        if rows.len() != 1 || rows[0].len() != homes.len() {
            continue;
        }
        let Some(parts) = split::by_footprint(&lots[li].poly, &fps, d.terrace.cell, d.terrace.min_area) else { continue };
        // do not split a parcel if doing so pushes any unit away from the street (landlocks it)
        let parent_d = Euclidean.distance(&lots[li].poly, &w.net.outer);
        if parts.iter().any(|p| Euclidean.distance(p, &w.net.outer) > parent_d.max(2.0) + 1.0) {
            continue;
        }
        replaced[li] = true;
        for part in parts {
            let id = lots.len();
            let mut l = LotW::new(id, part, "parcel", &lots[li].rec.land_use);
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
    // dwelling decisions and main buildings
    let rd: observe_buildings::roof::Def = w.def("roof")?;
    let (learnt, _) = observe_buildings::roof::learnt_shapes(&w.bld, &rd);
    // land-use areas ordered by source priority so parcels without a stated use take the land use
    // covering their interior point (cadastre landuse > OSM > coarse land cover)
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
            Some((c.priority, u.to_string(), a.bounding_rect()?, a.clone()))
        })
        .collect();
    landuses.sort_by(|a, b| b.0.cmp(&a.0));
    let (mut reclassed, mut from_landuse, mut from_building, mut handed) = (0, 0, 0, std::collections::BTreeMap::<&str, usize>::new());
    for (li, lot) in lots.iter_mut().enumerate() {
        let mut mine: Vec<usize> = (0..w.bld.len()).filter(|&b| owner[b] == Some(li)).collect();
        mine.sort_by(|a, b| w.bld[*b].poly.unsigned_area().total_cmp(&w.bld[*a].poly.unsigned_area()).then(a.cmp(b)));
        lot.rec.buildings = mine.clone();
        let main = mine.iter().copied().find(|&b| bd.class.get(&w.bld[b].b.class).is_some_and(|k| k.main));
        let mut dw = dwelling(&d, &lot.rec.land_use);
        // a lot with no parcel use takes the mapped land-use zone covering it, else its main
        // building's stated use (no reclass from building use: that would be circular)
        let stated = dw.is_some();
        if lot.rec.land_use.is_empty() {
            if let Some(pt) = lot.poly.interior_point() {
                if let Some((_, u, _, _)) = landuses.iter().find(|(_, _, r, a)| r.contains(&pt) && a.contains(&pt)) {
                    dw = dwelling(&d, u);
                    lot.rec.land_use = u.clone();
                    lot.flag("use_from_landuse");
                    from_landuse += 1;
                }
            }
        }
        if lot.rec.land_use.is_empty() {
            if let Some(u) = main.map(|m| w.bld[m].b.use_.clone()).filter(|u| !u.is_empty()) {
                dw = dwelling(&d, &u);
                lot.rec.land_use = u;
                lot.flag("use_from_building");
                from_building += 1;
            }
        }
        if let Some(m) = main {
            if stated && dw == Some(true) && w.bld[m].b.class != d.house_class && w.bld[m].claim.s("type").is_none_or(|t| matches(Some(t), &d.untyped_types)) {
                building::reclass(&mut w.bld[m], &bd, &rd, &learnt, &d.house_class, "parcel land use is a dwelling");
                reclassed += 1;
            }
            lot.house = (w.bld[m].b.class == d.house_class).then_some(m);
            // other house-class buildings on a dwelling's lot are its outbuildings
            if lot.house.is_some() {
                for &b in mine.iter().filter(|&&b| b != m) {
                    if w.bld[b].b.class == d.house_class {
                        building::reclass(&mut w.bld[b], &bd, &rd, &learnt, &d.accessory_class, "smaller house-class building on a dwelling's lot");
                        reclassed += 1;
                    }
                }
            }
            if !lot.rec.facts.is_empty() {
                let k = bd.class.get(&w.bld[m].b.class).cloned().unwrap_or_else(|| bd.class["other"].clone());
                for a in facts::hand(&d.facts, &lot.rec.facts, &mut w.bld[m], k.plinth, k.floor_height) {
                    *handed.entry(a).or_default() += 1;
                }
            }
        }
        lot.rec.dwelling = dw.or(lot.house.map(|_| true));
    }
    w.ledger.infer("building classes changed by their lot", reclassed);
    w.ledger.observe("lots whose use comes from a mapped land-use zone (no parcel use)", from_landuse);
    w.ledger.observe("lots whose use is their main building's stated use (no parcel use)", from_building);
    for (a, n) in handed {
        w.ledger.observe(&format!("main buildings given the {a} their parcel states"), n);
    }
    // homes with no parcel: lots derived from the free land around them
    let covered = gx::union_all(&lots.iter().map(|l| l.poly.clone()).collect::<Vec<_>>());
    let public = gx::union_all(&w.facts.get("landuse").iter().filter(|c| matches(c.s("use"), &d.public_use)).filter_map(|c| c.area().cloned()).collect::<Vec<_>>());
    let free = gx::minus(&gx::minus(&w.blocks, &covered), &public);
    let houses: Vec<usize> = (0..w.bld.len()).filter(|&b| owner[b].is_none() && matches(Some(&w.bld[b].b.class), &d.dwelling_classes) && w.bld[b].poly.intersects(&free)).collect();
    let n = derived(w, &d, &mut lots, &free, &houses, &mut owner);
    w.ledger.infer("lots derived from building outlines (no parcel source)", n);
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

/// lots around homes no parcel covers: the free land split by nearest building; the count
fn derived(w: &World, d: &Def, lots: &mut Vec<LotW>, free: &MultiPolygon, houses: &[usize], owner: &mut [Option<usize>]) -> usize {
    if houses.is_empty() || free.0.is_empty() {
        return 0;
    }
    let mut idx = gx::SegIndex::new();
    let house_boxes: Vec<(usize, geo::Rect)> = houses.iter().enumerate().filter_map(|(k, &b)| w.bld[b].poly.bounding_rect().map(|r| (k, r))).collect();
    for (k, &b) in houses.iter().enumerate() {
        idx.add_mp(&w.bld[b].poly, k);
    }
    // every other non-accessory building is a wall in the partition too, so lots never take it;
    // accessory outbuildings (sheds, garages) belong to their nearest dwelling's derived lot
    let other_blds: Vec<(usize, geo::Rect)> = (0..w.bld.len())
        .filter(|b| !houses.contains(b) && w.bld[*b].b.class != d.accessory_class)
        .filter_map(|b| w.bld[b].poly.bounding_rect().map(|r| (b, r)))
        .collect();
    for &(b, _) in &other_blds {
        idx.add_mp(&w.bld[b].poly, usize::MAX);
    }
    use rayon::prelude::*;
    let r = free.bounding_rect().unwrap();
    let c = d.derived.cell;
    let (nx, ny) = (((r.max().x - r.min().x) / c).ceil() as usize, ((r.max().y - r.min().y) / c).ceil() as usize);
    let (x0, y0) = (r.min().x, r.min().y);
    // index house and non-accessory building bboxes into coarse spatial cells to avoid O(N_bld) scans per grid pixel
    let b_cell = 16.0;
    let inv_b = 1.0 / b_cell;
    let mut house_grid: gx::GridMap<(i64, i64), Vec<usize>> = gx::GridMap::default();
    for (hi, &(_, bb)) in house_boxes.iter().enumerate() {
        for gy in (bb.min().y * inv_b).floor() as i64..=(bb.max().y * inv_b).floor() as i64 {
            for gx_i in (bb.min().x * inv_b).floor() as i64..=(bb.max().x * inv_b).floor() as i64 {
                house_grid.entry((gx_i, gy)).or_default().push(hi);
            }
        }
    }
    let mut other_grid: gx::GridMap<(i64, i64), Vec<usize>> = gx::GridMap::default();
    for (oi, &(_, bb)) in other_blds.iter().enumerate() {
        for gy in (bb.min().y * inv_b).floor() as i64..=(bb.max().y * inv_b).floor() as i64 {
            for gx_i in (bb.min().x * inv_b).floor() as i64..=(bb.max().x * inv_b).floor() as i64 {
                other_grid.entry((gx_i, gy)).or_default().push(oi);
            }
        }
    }
    let mut label = vec![usize::MAX; nx * ny];
    label.par_chunks_mut(nx).enumerate().for_each(|(j, row)| {
        let y = y0 + (j as f64 + 0.5) * c;
        let gy = (y * inv_b).floor() as i64;
        for (i, slot) in row.iter_mut().enumerate() {
            let p = P { x: x0 + (i as f64 + 0.5) * c, y };
            let pt = geo::Point(p);
            let gx_i = (p.x * inv_b).floor() as i64;
            // inside a footprint: strictly that footprint's (never assigned to a touching neighbour)
            if let Some(cands) = house_grid.get(&(gx_i, gy)) {
                if let Some((k, _)) = cands.iter().map(|&hi| house_boxes[hi]).find(|(k, bb)| bb.intersects(&pt) && w.bld[houses[*k]].poly.contains(&pt)) {
                    *slot = k;
                    continue;
                }
            }
            if let Some(cands) = other_grid.get(&(gx_i, gy)) {
                if cands.iter().map(|&oi| other_blds[oi]).any(|(b, bb)| bb.intersects(&pt) && w.bld[b].poly.contains(&pt)) {
                    continue;
                }
            }
            if let Some((_, _, t)) = idx.near(p, d.derived.max_dist) {
                *slot = t;
            }
        }
    });
    // compute per-house cell bounding boxes once in O(nx * ny) so each house only scans its own cells
    let mut h_bb: Vec<[usize; 4]> = vec![[usize::MAX, usize::MAX, 0, 0]; houses.len()];
    for j in 0..ny {
        let row = &label[j * nx..(j + 1) * nx];
        for (i, &k) in row.iter().enumerate() {
            if k < houses.len() {
                let bb = &mut h_bb[k];
                bb[0] = bb[0].min(i);
                bb[1] = bb[1].min(j);
                bb[2] = bb[2].max(i);
                bb[3] = bb[3].max(j);
            }
        }
    }
    // subtract neighbouring dwelling footprints from each lot's grid cells before unioning its own
    // footprint, so cells straddling a party wall never make adjacent derived lots overlap
    let shapes: Vec<Option<MultiPolygon>> = houses
        .par_iter()
        .enumerate()
        .map(|(k, &b)| {
            let bb = h_bb[k];
            let cell = if bb[0] <= bb[2] {
                let (snx, sny) = (bb[2] - bb[0] + 1, bb[3] - bb[1] + 1);
                gx::grid_region(snx, sny, x0 + bb[0] as f64 * c, y0 + bb[1] as f64 * c, c, |di, dj| label[(bb[1] + dj) * nx + (bb[0] + di)] == k)
            } else {
                gx::empty()
            };
            let mut yard = gx::inter(&cell, free);
            if let Some(yb) = yard.bounding_rect() {
                let others: Vec<MultiPolygon> = house_boxes.iter().filter(|(ok, ob)| *ok != k && ob.intersects(&yb)).map(|(ok, _)| w.bld[houses[*ok]].poly.clone()).collect();
                if !others.is_empty() {
                    yard = gx::minus(&yard, &gx::union_all(&others));
                }
            }
            let mut a = gx::clean(gx::union_all(&[yard, gx::inter(&w.bld[b].poly, free)]));
            // keep the piece that holds the building
            a.0.retain(|p| p.intersects(&w.bld[b].poly));
            (a.unsigned_area() >= d.derived.min_area).then_some(a)
        })
        .collect();
    let start = lots.len();
    for (&b, shape) in houses.iter().zip(shapes) {
        let Some(a) = shape else { continue };
        let id = lots.len();
        let mut l = LotW::new(id, a, "derived", "");
        l.flag("derived_lot");
        l.house = (w.bld[b].b.class == d.house_class).then_some(b);
        l.rec.buildings = vec![b];
        l.rec.dwelling = Some(true);
        owner[b] = Some(id);
        for (ob, own) in owner.iter_mut().enumerate() {
            if own.is_none() && w.bld[ob].b.class == d.accessory_class && w.bld[ob].poly.interior_point().is_some_and(|p| l.poly.contains(&p)) {
                *own = Some(id);
                l.rec.buildings.push(ob);
            }
        }
        lots.push(l);
    }
    // Landlocked derived Voronoi lots (e.g. interior buildings of a multi-building housing estate
    // surrounded by sibling derived lots with no parcel registry) share common estate grounds with
    // the adjacent derived lot in the same block so every lot and entrance reaches a street.
    merge_landlocked_derived(w, d, lots, start, owner);
    lots.len() - start
}

/// merge derived lots that do not reach a street (and are not cut by the map edge) into the
/// adjacent derived lot in the same block that reaches or lies closer to a street
fn merge_landlocked_derived(w: &World, d: &Def, lots: &mut Vec<LotW>, start: usize, owner: &mut [Option<usize>]) {
    use geo::{Distance, Euclidean};
    const LOT_REACH: f64 = 2.0;
    let m = lots.len().saturating_sub(start);
    if m < 2 || w.net.outer.0.is_empty() {
        return;
    }
    let cut_edge = |poly: &MultiPolygon| {
        poly.bounding_rect().is_some_and(|r| {
            r.min().x <= -w.half + d.edge_tol || r.min().y <= -w.half + d.edge_tol || r.max().x >= w.half - d.edge_tol || r.max().y >= w.half - d.edge_tol
        })
    };
    use rayon::prelude::*;
    let mut active = vec![true; m];
    let mut bbs: Vec<Option<geo::Rect>> = (0..m).map(|i| lots[start + i].poly.bounding_rect()).collect();
    let mut dist_street: Vec<f64> = (0..m).into_par_iter().map(|i| Euclidean.distance(&lots[start + i].poly, &w.net.outer)).collect();
    let mut at_edge: Vec<bool> = (0..m).map(|i| cut_edge(&lots[start + i].poly)).collect();
    let max_gap = d.derived.cell * 1.5;
    loop {
        let mut merged_any = false;
        // merge the landlocked lot closest to a street first so chains of inner lots coalesce outward
        let mut order: Vec<usize> = (0..m).filter(|&i| active[i] && dist_street[i] > LOT_REACH && !at_edge[i]).collect();
        order.sort_by(|a, b| dist_street[*a].total_cmp(&dist_street[*b]));
        for i in order {
            if !active[i] || dist_street[i] <= LOT_REACH || at_edge[i] {
                continue;
            }
            let Some(bi) = bbs[i] else { continue };
            let best = (0..m)
                .filter(|&j| j != i && active[j])
                .filter(|&j| {
                    bbs[j].is_some_and(|bj| {
                        let dx = (bi.min().x - bj.max().x).max(0.0).max(bj.min().x - bi.max().x);
                        let dy = (bi.min().y - bj.max().y).max(0.0).max(bj.min().y - bi.max().y);
                        dx * dx + dy * dy <= max_gap * max_gap
                    })
                })
                .filter_map(|j| {
                    let gap = Euclidean.distance(&lots[start + i].poly, &lots[start + j].poly);
                    (gap <= max_gap).then_some((j, dist_street[j] <= LOT_REACH, dist_street[j], gap))
                })
                .min_by(|a, b| b.1.cmp(&a.1).then(a.2.total_cmp(&b.2)).then(a.3.total_cmp(&b.3)))
                .map(|x| x.0);
            let Some(j) = best else { continue };
            let poly_i = std::mem::replace(&mut lots[start + i].poly, gx::empty());
            let blds_i = std::mem::take(&mut lots[start + i].rec.buildings);
            let target = &mut lots[start + j];
            target.poly = gx::clean(gx::union_all(&[target.poly.clone(), poly_i]));
            bbs[j] = target.poly.bounding_rect();
            bbs[i] = None;
            target.rec.buildings.extend(blds_i);
            target.rec.buildings.sort_unstable();
            target.rec.buildings.dedup();
            // a shared multi-building estate lot has multiple dwellings, not one detached house
            let n_dwellings = target.rec.buildings.iter().filter(|&&bi| matches(Some(&w.bld[bi].b.class), &d.dwelling_classes)).count();
            if n_dwellings > 1 {
                target.house = None;
                if target.rec.land_use.is_empty() {
                    target.rec.land_use = "residential".into();
                }
            }
            dist_street[j] = dist_street[j].min(dist_street[i]);
            at_edge[j] = at_edge[j] || at_edge[i];
            active[i] = false;
            merged_any = true;
        }
        if !merged_any {
            break;
        }
    }
    if active.iter().all(|&a| a) {
        return;
    }
    let mut keep = std::iter::repeat(true).take(start).chain(active.into_iter());
    lots.retain(|_| keep.next().unwrap_or(true));
    for (idx, l) in lots.iter_mut().enumerate() {
        l.rec.id = idx;
        for &bi in &l.rec.buildings {
            if let Some(slot) = owner.get_mut(bi) {
                *slot = Some(idx);
            }
        }
    }
}
