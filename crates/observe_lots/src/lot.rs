//! Lots: parcels first. A parcel becomes a lot (clipped to its block); condominium unit parcels on
//! one building become one lot; parcels stacked on a larger parcel belong to it. Land no parcel
//! covers stays open land, except around houses with no parcel, which get lots derived from the
//! nearest-building partition of the free land. Whether a lot is a dwelling comes from the parcel's
//! land use, else from its main building's class.

use observe_buildings::building::{self, Def as BDef};
use map::claims::matches;
use map::gx::{self, P};
use observe::world::{LotW, World};
use anyhow::Result;
use geo::{Area, BooleanOps, BoundingRect, Contains, InteriorPoint, Intersects};
use serde::Deserialize;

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
struct Def {
    residential_use: String,
    non_house_use: String,
    house_class: String,
    accessory_class: String,
    parcel: Parcel,
    derived: Derived,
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
    let parcels: Vec<(String, geo::MultiPolygon, String)> = w
        .facts
        .get("parcel")
        .iter()
        .filter_map(|c| Some((c.key(), c.area()?.clone(), c.s("use").unwrap_or("").to_string())))
        .filter(|(_, a, _)| a.intersects(&w.bounds))
        .collect();
    // stacked parcels belong to the larger one
    let mut order: Vec<usize> = (0..parcels.len()).collect();
    order.sort_by(|a, b| parcels[*b].1.unsigned_area().total_cmp(&parcels[*a].1.unsigned_area()).then(parcels[*a].0.cmp(&parcels[*b].0)));
    let mut kept: Vec<usize> = vec![];
    let mut stacked = 0;
    for &i in &order {
        let a = &parcels[i].1;
        let ai = a.unsigned_area();
        if kept.iter().any(|&k| parcels[k].1.intersection(a).unsigned_area() > d.parcel.stacked_share * ai) {
            stacked += 1;
            continue;
        }
        kept.push(i);
    }
    // unit parcels on one building merge
    let mut groups: Vec<(Vec<usize>, Option<usize>)> = vec![];
    for &i in &kept {
        let a = &parcels[i].1;
        let ai = a.unsigned_area();
        let on = if ai < d.parcel.unit_max_area {
            w.bld.iter().position(|b| b.poly.intersection(a).unsigned_area() > d.parcel.unit_on_building * ai)
        } else {
            None
        };
        match on.and_then(|b| groups.iter().position(|g| g.1 == Some(b))) {
            Some(g) => groups[g].0.push(i),
            None => groups.push((vec![i], on)),
        }
    }
    let mut lots: Vec<LotW> = vec![];
    let mut merged_units = 0;
    for (members, _) in &groups {
        let polys: Vec<geo::MultiPolygon> = members.iter().map(|&i| parcels[i].1.clone()).collect();
        let a = gx::inter(&gx::union_all(&polys), &w.blocks);
        if a.unsigned_area() < d.parcel.min_area {
            continue;
        }
        if members.len() > 1 {
            merged_units += members.len();
        }
        let use_ = members.iter().map(|&i| parcels[i].2.clone()).find(|u| !u.is_empty()).unwrap_or_default();
        let id = lots.len();
        lots.push(LotW::new(id, a, "parcel", &use_));
    }
    w.ledger.observe("lots from a parcel source", lots.len());
    w.ledger.observe("parcels stacked on a larger parcel", stacked);
    w.ledger.observe("unit parcels merged into one lot", merged_units);
    // buildings to lots
    let mut owner: Vec<Option<usize>> = vec![None; w.bld.len()];
    for (bi, b) in w.bld.iter().enumerate() {
        let Some(p) = b.poly.interior_point() else { continue };
        owner[bi] = lots.iter().position(|l| l.poly.contains(&p));
    }
    // dwelling decisions and main buildings
    let rd: observe_buildings::roof::Def = w.def("roof")?;
    let (learnt, _) = observe_buildings::roof::learnt_shapes(&w.bld, &rd);
    let mut reclassed = 0;
    for (li, lot) in lots.iter_mut().enumerate() {
        let mut mine: Vec<usize> = (0..w.bld.len()).filter(|&b| owner[b] == Some(li)).collect();
        mine.sort_by(|a, b| w.bld[*b].poly.unsigned_area().total_cmp(&w.bld[*a].poly.unsigned_area()).then(a.cmp(b)));
        lot.rec.buildings = mine.clone();
        let dw = dwelling(&d, &lot.rec.land_use);
        let main = mine.iter().copied().find(|&b| bd.class.get(&w.bld[b].b.class).is_some_and(|k| k.main));
        if let Some(m) = main {
            if dw == Some(true) && w.bld[m].b.class != d.house_class && w.bld[m].claim.s("type").is_none_or(|t| t == "yes") {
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
        }
    }
    w.ledger.infer("building classes changed by their lot", reclassed);
    // houses with no parcel get derived lots from the free land around them
    let covered = gx::union_all(&lots.iter().map(|l| l.poly.clone()).collect::<Vec<_>>());
    let public = gx::union_all(&w.facts.get("landuse").iter().filter(|c| matches(c.s("use"), &d.public_use)).filter_map(|c| c.area().cloned()).collect::<Vec<_>>());
    let free = gx::minus(&gx::minus(&w.blocks, &covered), &public);
    let houses: Vec<usize> = (0..w.bld.len()).filter(|&b| owner[b].is_none() && w.bld[b].b.class == d.house_class && w.bld[b].poly.intersects(&free)).collect();
    let mut n_derived = 0;
    if !houses.is_empty() && !free.0.is_empty() {
        let mut idx = gx::SegIndex::new();
        for (k, &b) in houses.iter().enumerate() {
            idx.add_mp(&w.bld[b].poly, k);
        }
        // every other building is a wall in the partition too, so lots never take it
        let others: Vec<usize> = (0..w.bld.len()).filter(|b| !houses.contains(b)).collect();
        for &b in &others {
            idx.add_mp(&w.bld[b].poly, usize::MAX);
        }
        let r = free.bounding_rect().unwrap();
        let c = d.derived.cell;
        let (nx, ny) = (((r.max().x - r.min().x) / c).ceil() as usize, ((r.max().y - r.min().y) / c).ceil() as usize);
        let (x0, y0) = (r.min().x, r.min().y);
        let mut label = vec![usize::MAX; nx * ny];
        for j in 0..ny {
            for i in 0..nx {
                let p = P { x: x0 + (i as f64 + 0.5) * c, y: y0 + (j as f64 + 0.5) * c };
                if let Some((_, _, t)) = idx.near(p, d.derived.max_dist) {
                    label[j * nx + i] = t;
                }
            }
        }
        for (k, &b) in houses.iter().enumerate() {
            let cell = gx::grid_region(nx, ny, x0, y0, c, |i, j| label[j * nx + i] == k);
            let mut a = gx::inter(&cell, &free);
            // keep the piece that holds the house
            a.0.retain(|p| p.intersects(&w.bld[b].poly));
            let a = gx::union_all(&[a, gx::inter(&w.bld[b].poly, &free)]);
            if a.unsigned_area() < d.derived.min_area {
                continue;
            }
            let id = lots.len();
            let mut l = LotW::new(id, a, "derived", "");
            l.flag("derived_lot");
            l.house = Some(b);
            l.rec.buildings = vec![b];
            owner[b] = Some(id);
            for (ob, own) in owner.iter_mut().enumerate() {
                if own.is_none() && w.bld[ob].b.class == d.accessory_class && w.bld[ob].poly.interior_point().is_some_and(|p| l.poly.contains(&p)) {
                    *own = Some(id);
                    l.rec.buildings.push(ob);
                }
            }
            lots.push(l);
            n_derived += 1;
        }
    }
    w.ledger.infer("lots derived from building outlines (no parcel source)", n_derived);
    for l in lots.iter_mut() {
        let r = l.poly.bounding_rect().unwrap();
        if r.min().x <= -w.half + d.edge_tol || r.min().y <= -w.half + d.edge_tol || r.max().x >= w.half - d.edge_tol || r.max().y >= w.half - d.edge_tol {
            l.flag("cut_by_map_edge");
        }
        l.rec.rings = gx::rings_of(&l.poly);
    }
    w.lots = lots;
    Ok(())
}
