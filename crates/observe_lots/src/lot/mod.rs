//! Lots: parcels first. A parcel becomes a lot (clipped to its block); condominium unit parcels on
//! one building become one lot; parcels stacked on a larger parcel belong to it; a parcel holding a
//! row of homes that share party walls is split per unit (`split`). Land no parcel covers stays open
//! land, except around homes: there the lot model's partition (`partition`) where the model is set
//! up, else the nearest-building partition of the free land. Whether a lot is a dwelling comes from
//! the parcel's land use, else from its main building's stated use, else from its main building's
//! class. What the parcel states (storeys, year, units, garage, wall and roof cover) is kept on the
//! lot and handed to the main building where nothing else states it (`facts`). Yards are the `yard`
//! concept's.

use observe_buildings::building::{self, Def as BDef};
use map::claims::{matches, Claim};
use map::gx::{self, P};
use observe::world::{LotW, World};
use anyhow::Result;
use geo::{Area, BooleanOps, BoundingRect, Contains, InteriorPoint, Intersects, MultiPolygon};
use serde::Deserialize;

mod facts;
mod partition;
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
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    residential_use: String,
    non_house_use: String,
    house_class: String,
    accessory_class: String,
    /// a building whose source states only that it is a building (OSM building=yes)
    untyped_types: String,
    parcel: Parcel,
    derived: Derived,
    terrace: Terrace,
    facts: facts::Facts,
    model: partition::Model,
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
    // stacked parcels belong to the larger one
    let mut order: Vec<usize> = (0..parcels.len()).collect();
    order.sort_by(|a, b| parcels[*b].1.unsigned_area().total_cmp(&parcels[*a].1.unsigned_area()).then(claims[parcels[*a].0].key().cmp(&claims[parcels[*b].0].key())));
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
        let on = if ai < d.parcel.unit_max_area { w.bld.iter().position(|b| b.poly.intersection(a).unsigned_area() > d.parcel.unit_on_building * ai) } else { None };
        match on.and_then(|b| groups.iter().position(|g| g.1 == Some(b))) {
            Some(g) => groups[g].0.push(i),
            None => groups.push((vec![i], on)),
        }
    }
    let mut lots: Vec<LotW> = vec![];
    let mut merged_units = 0;
    for (members, _) in &groups {
        let polys: Vec<MultiPolygon> = members.iter().map(|&i| parcels[i].1.clone()).collect();
        let a = gx::inter(&gx::union_all(&polys), &w.blocks);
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
    let owner_of = |lots: &[LotW], w: &World| -> Vec<Option<usize>> { w.bld.iter().map(|b| b.poly.interior_point().and_then(|p| lots.iter().position(|l| l.poly.contains(&p)))).collect() };
    // a row of homes sharing party walls on one parcel: one lot per unit
    let mut owner = owner_of(&lots, w);
    let mut units = 0;
    let n0 = lots.len();
    let mut replaced = vec![false; n0];
    for li in 0..n0 {
        let homes: Vec<usize> = (0..w.bld.len()).filter(|&b| owner[b] == Some(li) && w.bld[b].b.class == d.house_class).collect();
        if homes.len() < 2 {
            continue;
        }
        let fps: Vec<MultiPolygon> = homes.iter().map(|&b| w.bld[b].poly.clone()).collect();
        let rows = split::rows(&fps, d.terrace.touch);
        // only a parcel that is one row of units
        if rows.len() != 1 || rows[0].len() != homes.len() {
            continue;
        }
        let Some(parts) = split::by_footprint(&lots[li].poly, &fps, d.terrace.cell, d.terrace.min_area) else { continue };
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
    let (mut reclassed, mut from_building, mut handed) = (0, 0, std::collections::BTreeMap::<&str, usize>::new());
    for (li, lot) in lots.iter_mut().enumerate() {
        let mut mine: Vec<usize> = (0..w.bld.len()).filter(|&b| owner[b] == Some(li)).collect();
        mine.sort_by(|a, b| w.bld[*b].poly.unsigned_area().total_cmp(&w.bld[*a].poly.unsigned_area()).then(a.cmp(b)));
        lot.rec.buildings = mine.clone();
        let main = mine.iter().copied().find(|&b| bd.class.get(&w.bld[b].b.class).is_some_and(|k| k.main));
        let mut dw = dwelling(&d, &lot.rec.land_use);
        // a lot with no stated use takes the use its main building's source states (no reclass from it:
        // that would be the building deciding its own class)
        let stated = dw.is_some();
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
    w.ledger.observe("lots whose use is their main building's stated use (no parcel use)", from_building);
    for (a, n) in handed {
        w.ledger.observe(&format!("main buildings given the {a} their parcel states"), n);
    }
    // homes with no parcel: the lot model's partition, else lots derived from the free land around them
    let covered = gx::union_all(&lots.iter().map(|l| l.poly.clone()).collect::<Vec<_>>());
    let public = gx::union_all(&w.facts.get("landuse").iter().filter(|c| matches(c.s("use"), &d.public_use)).filter_map(|c| c.area().cloned()).collect::<Vec<_>>());
    let free = gx::minus(&gx::minus(&w.blocks, &covered), &public);
    let houses: Vec<usize> = (0..w.bld.len()).filter(|&b| owner[b].is_none() && w.bld[b].b.class == d.house_class && w.bld[b].poly.intersects(&free)).collect();
    match model_lots(w, &d, &mut lots, &free, &mut owner) {
        Ok((n, split)) => {
            w.ledger.observe("lots from the lot model where no parcel covers", n);
            w.ledger.observe("parcels holding several homes split by the lot model", split);
        }
        Err(e) => {
            w.ledger.gap("lots from the lot model", e);
            let n = derived(w, &d, &mut lots, &free, &houses, &mut owner);
            w.ledger.infer("lots derived from building outlines (no parcel source)", n);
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

/// lots around houses no parcel covers: the free land split by nearest building; the count
fn derived(w: &World, d: &Def, lots: &mut Vec<LotW>, free: &MultiPolygon, houses: &[usize], owner: &mut [Option<usize>]) -> usize {
    if houses.is_empty() || free.0.is_empty() {
        return 0;
    }
    let mut idx = gx::SegIndex::new();
    for (k, &b) in houses.iter().enumerate() {
        idx.add_mp(&w.bld[b].poly, k);
    }
    // every other building is a wall in the partition too, so lots never take it
    for b in (0..w.bld.len()).filter(|b| !houses.contains(b)) {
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
    let mut n = 0;
    for (k, &b) in houses.iter().enumerate() {
        let cell = gx::grid_region(nx, ny, x0, y0, c, |i, j| label[j * nx + i] == k);
        let mut a = gx::inter(&cell, free);
        // keep the piece that holds the house
        a.0.retain(|p| p.intersects(&w.bld[b].poly));
        let a = gx::union_all(&[a, gx::inter(&w.bld[b].poly, free)]);
        if a.unsigned_area() < d.derived.min_area {
            continue;
        }
        let id = lots.len();
        let mut l = LotW::new(id, a, "derived", "");
        l.flag("derived_lot");
        l.house = Some(b);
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
        n += 1;
    }
    n
}

/// lots from the lot model: on free land, and replacing parcels that hold several homes and no
/// flats when the model finds two or more lots in them. (lots added, parcels split); Err(why) when
/// the model's raster is not here
fn model_lots(w: &World, d: &Def, lots: &mut Vec<LotW>, free: &MultiPolygon, owner: &mut [Option<usize>]) -> Result<(usize, usize), String> {
    let m = &d.model;
    let r = w.raster(&m.raster).ok_or_else(|| format!("no {} raster here: the lot model is trained by tools/setup.py (not set up yet); lots around homes with no parcel come from the nearest-building rule", m.raster))?;
    let bands: Vec<usize> = m.bands.iter().map(|b| r.band(b).ok_or_else(|| format!("the {} raster has no band {b}", m.raster))).collect::<Result<_, _>>()?;
    let cell = r.pixel_m();
    let n = (2.0 * w.half / cell).ceil() as usize;
    let g = partition::Grid { nx: n, ny: n, x0: -w.half, y0: -w.half, cell };
    let centre = |k: usize| P { x: g.x0 + ((k % n) as f64 + 0.5) * cell, y: g.y0 + ((k / n) as f64 + 0.5) * cell };
    let ch: Vec<Vec<f64>> = bands.iter().map(|&b| (0..n * n).map(|k| r.at(b, centre(k)).map_or(0.0, |v| v as f64)).collect()).collect();
    let is_home = |b: usize| w.bld[b].b.class == d.house_class;
    // parcels the model may split: several homes, no flats (no other main building)
    let bd_main = |b: usize| !is_home(b) && w.bld[b].b.class != d.accessory_class;
    let split: Vec<bool> = (0..lots.len()).map(|li| {
        let mine: Vec<usize> = (0..w.bld.len()).filter(|&b| owner[b] == Some(li)).collect();
        lots[li].rec.dwelling == Some(true) && mine.iter().filter(|&&b| is_home(b)).count() >= m.split_homes && !mine.iter().any(|&b| bd_main(b))
    }).collect();
    let mut zone = vec![0u32; n * n];
    let fm = map::grid::Mask::empty(n, n, g.x0, g.y0, cell);
    let mut fr = fm.clone();
    fr.fill(free, true);
    for k in 0..n * n {
        if fr.v[k] {
            zone[k] = 1;
        }
    }
    for (li, l) in lots.iter().enumerate().filter(|(li, _)| split[*li]) {
        let mut lm = fm.clone();
        lm.fill(&l.poly, true);
        for k in 0..n * n {
            if lm.v[k] {
                zone[k] = li as u32 + 2;
            }
        }
    }
    let fps: Vec<Vec<usize>> = (0..w.bld.len()).filter(|&b| is_home(b)).map(|b| {
        let mut bm = fm.clone();
        bm.fill(&w.bld[b].poly, true);
        (0..n * n).filter(|&k| bm.v[k]).collect()
    }).collect();
    let found = partition::lots(&g, m, [&ch[0], &ch[1], &ch[2]], &zone, &fps);
    let in_lot = |o: &[P], li: usize| lots[li].poly.contains(&geo::Point(gx::lerp(o[0], o[o.len() / 2], 0.5)));
    let mut counts = vec![0usize; lots.len()];
    let owners: Vec<Option<usize>> = found.iter().map(|o| (0..lots.len()).find(|&li| split[li] && in_lot(o, li))).collect();
    for o in owners.iter().flatten() {
        counts[*o] += 1;
    }
    let replaced: Vec<bool> = (0..lots.len()).map(|l| split[l] && counts[l] >= 2).collect();
    let (mut added, nsplit) = (0, replaced.iter().filter(|x| **x).count());
    let olds: Vec<LotW> = lots.clone();
    let mut keep = replaced.iter().map(|r| !r);
    lots.retain(|_| keep.next().unwrap_or(true));
    for (o, own) in found.into_iter().zip(owners) {
        if own.is_some_and(|l| !replaced[l]) {
            continue;
        }
        let poly = gx::mp(gx::poly(o));
        let (use_, facts) = own.map_or((String::new(), Default::default()), |l| (olds[l].rec.land_use.clone(), olds[l].rec.facts.clone()));
        let mut l = LotW::new(lots.len(), poly, "lot_model", &use_);
        l.rec.facts = facts;
        l.flag("lot_model");
        lots.push(l);
        added += 1;
    }
    for (i, l) in lots.iter_mut().enumerate() {
        l.rec.id = i;
    }
    // buildings to the lots as they now are
    for (b, o) in owner.iter_mut().enumerate() {
        *o = w.bld[b].poly.interior_point().and_then(|p| lots.iter().position(|l| l.poly.contains(&p)));
    }
    for (li, l) in lots.iter_mut().enumerate().filter(|(_, l)| l.rec.source == "lot_model") {
        l.rec.buildings = (0..w.bld.len()).filter(|&b| owner[b] == Some(li)).collect();
        l.house = l.rec.buildings.iter().copied().find(|&b| is_home(b));
        l.rec.dwelling = l.house.map(|_| true);
    }
    Ok((added, nsplit))
}
