use crate::building::{self, Def as BDef};
use map::claims::{matches, Claim, Geom};
use map::grid::Mask;
use map::gx;
use observe::world::{Bld, World};
use anyhow::Result;
use geo::{Area, BooleanOps, Contains, Intersects};
use serde::Deserialize;
use std::collections::BTreeSet;

#[derive(Deserialize)]
struct Def {
    classes: String,
    parcel_kind: String,
    min_unit_area: f64,
    min_unit_width: f64,
    min_fill: f64,
    row_types: String,
}

fn units(foot: &geo::MultiPolygon, cuts: &[geo::MultiPolygon], d: &Def) -> Option<Vec<geo::MultiPolygon>> {
    let mut pieces: Vec<geo::MultiPolygon> = vec![];
    let mut taken = gx::empty();
    for c in cuts {
        let p = gx::clean(gx::minus(&gx::inter(foot, c), &taken));
        if p.unsigned_area() > gx::gd().sliver_area {
            taken = gx::union_all(&[taken, p.clone()]);
            pieces.push(p);
        }
    }
    let covered = gx::union_all(&pieces);
    let rest = gx::clean(gx::minus(foot, &covered));
    pieces.extend(rest.0.into_iter().map(gx::mp));
    let big = |p: &geo::MultiPolygon| p.0.len() == 1 && p.unsigned_area() >= d.min_unit_area && gx::obb(p).is_some_and(|(_, _, hl, hs)| 2.0 * hs >= d.min_unit_width && p.unsigned_area() >= d.min_fill * (2.0 * hl) * (2.0 * hs));
    let (mut kept, small): (Vec<_>, Vec<_>) = pieces.into_iter().partition(big);
    if kept.len() < 2 {
        return None;
    }
    for s in small {
        let grown = geo::Buffer::buffer(&s, gx::gd().sliver_area.sqrt());
        let to = (0..kept.len()).max_by(|&a, &b| gx::inter(&kept[a], &grown).unsigned_area().total_cmp(&gx::inter(&kept[b], &grown).unsigned_area())).unwrap_or(0);
        kept[to] = gx::clean(kept[to].union(&s));
    }
    Some(kept)
}

fn strips_at(foot: &geo::MultiPolygon, cuts: &[f64]) -> Vec<geo::MultiPolygon> {
    let Some((c, u, hl, hs)) = gx::obb(foot) else { return vec![] };
    let v = gx::perp(u);
    let at = |s: f64, t: f64| gx::add(c, gx::add(gx::mul(u, s), gx::mul(v, t)));
    let pad = hs + 1.0;
    let mut ends = Vec::with_capacity(cuts.len() + 2);
    ends.push(-hl - pad);
    ends.extend_from_slice(cuts);
    ends.push(hl + pad);
    ends.windows(2)
        .map(|w| gx::mp(gx::poly(vec![at(w[0], -pad), at(w[1], -pad), at(w[1], pad), at(w[0], pad), at(w[0], -pad)])))
        .collect()
}

fn address_strips(foot: &geo::MultiPolygon, addrs: &[(gx::P, String)], min_w: f64) -> Option<Vec<geo::MultiPolygon>> {
    let (c, u, _, _) = gx::obb(foot)?;
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    let mut proj: Vec<f64> = vec![];
    for (p, key) in addrs {
        if foot.contains(&geo::Point(*p)) && seen.insert(key.as_str()) {
            proj.push(gx::dot(gx::sub(*p, c), u));
        }
    }
    if proj.len() < 2 {
        return None;
    }
    proj.sort_by(|a, b| a.total_cmp(b));
    if proj.windows(2).any(|w| w[1] - w[0] < min_w) {
        return None;
    }
    let cuts: Vec<f64> = proj.windows(2).map(|w| 0.5 * (w[0] + w[1])).collect();
    Some(strips_at(foot, &cuts))
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("building_units")?;
    let bd: BDef = w.def("building")?;
    let parcels: Vec<geo::MultiPolygon> = w.facts.get(&d.parcel_kind).iter().filter_map(|c| c.area().cloned()).collect();
    let addresses = w.addresses(false);
    let corridors: Vec<geo::MultiPolygon> = [("road", 2.0), ("path", 1.1), ("rail", 3.5)]
        .into_iter()
        .flat_map(|(kind, half_w)| {
            w.facts.get(kind).iter().filter_map(move |c| {
                if ["bridge", "tunnel", "indoor"].iter().any(|k| c.s(k).is_some_and(|v| !v.eq_ignore_ascii_case("no"))) {
                    return None;
                }
                c.line().map(|l| gx::strip(l, half_w, half_w))
            })
        })
        .collect();
    let has_giant = w.bld.iter().any(|b| {
        b.poly.unsigned_area() > 1000.0
            && building::untyped(&b.claim)
            && !matches(b.b.class.as_deref(), "commercial|industrial|civic|outbuilding")
    });
    let open_ground: Vec<geo::MultiPolygon> = if has_giant {
        if let Some(cov) = &w.cover {
            let m = cov.mask(&["grass", "lawn", "bare", "soil", "asphalt", "concrete", "paving", "sand"], &w.bounds, 0.0).shrink(0.5);
            m.parts().into_iter().filter(|p| p.len() as f64 * m.cell * m.cell >= 12.0).map(|p| Mask::cells_polys(&m, &p, 0.5)).collect()
        } else {
            vec![]
        }
    } else {
        vec![]
    };
    let (mut by_parcel, mut by_addr, mut made) = (0, 0, 0);
    let mut out: Vec<Bld> = vec![];
    for b in std::mem::take(&mut w.bld) {
        let row = matches(b.claim.s("type"), &d.row_types);
        let non_split = matches(b.b.class.as_deref(), "commercial|industrial|civic|outbuilding") || b.claim.s("amenity").is_some() || b.claim.s("shop").is_some();
        let area0 = b.poly.unsigned_area();
        let can_carve = !non_split && (building::untyped(&b.claim) || row || matches(b.b.class.as_deref(), &d.classes));
        let mut seed_polys = vec![b.poly.clone()];
        if can_carve && area0 > 350.0 {
            let mut carved = b.poly.clone();
            let mut changed = false;
            for cor in &corridors {
                if carved.intersects(cor) {
                    carved = gx::clean(gx::minus(&carved, cor));
                    changed = true;
                }
            }
            if area0 > 1000.0 && building::untyped(&b.claim) {
                for op in &open_ground {
                    if carved.intersects(op) {
                        carved = gx::clean(gx::minus(&carved, op));
                        changed = true;
                    }
                }
            }
            if changed {
                let comps: Vec<geo::MultiPolygon> = carved.0.into_iter().map(gx::mp).filter(|p| p.unsigned_area() >= d.min_unit_area).collect();
                if !comps.is_empty() {
                    seed_polys = comps;
                }
            }
        }
        let carved_multi = seed_polys.len() > 1;
        for (ci, poly) in seed_polys.into_iter().enumerate() {
            let pa = poly.unsigned_area();
            let untyped_res = !non_split && building::untyped(&b.claim) && pa > 300.0;
            let mut split: Option<(Vec<geo::MultiPolygon>, &str)> = None;
            if matches(b.b.class.as_deref(), &d.classes) || row || untyped_res {
                let near: Vec<geo::MultiPolygon> = parcels.iter().filter(|p| p.intersects(&poly)).cloned().collect();
                let fewest = if row || pa > 600.0 { 2 } else { 3 };
                if near.len() >= fewest {
                    split = units(&poly, &near, &d).filter(|u| u.len() >= fewest).map(|u| (u, "parcel"));
                }
                if split.is_none() && !addresses.is_empty() {
                    if let Some(cuts) = address_strips(&poly, &addresses, d.min_unit_width) {
                        let want = cuts.len();
                        split = units(&poly, &cuts, &d).filter(|u| u.len() == want).map(|u| (u, "address"));
                    }
                }
            }
            let Some((pieces, how)) = split else {
                if carved_multi {
                    let c = Claim { fid: format!("{}#c{}", b.claim.fid, ci), geom: Geom::Area(poly), ..b.claim.clone() };
                    if let Some(mut u) = building::make(w, &bd, c) {
                        u.b.attr_sources.insert("footprint".into(), "carve".into());
                        out.push(u);
                        made += 1;
                    }
                } else {
                    out.push(b.clone());
                }
                continue;
            };
            if how == "parcel" {
                by_parcel += 1;
            } else {
                by_addr += 1;
            }
            for (k, p) in pieces.into_iter().enumerate() {
                let c = Claim { fid: format!("{}#{}_{}", b.claim.fid, ci, k), geom: Geom::Area(p), ..b.claim.clone() };
                if let Some(mut u) = building::make(w, &bd, c) {
                    u.b.attr_sources.insert("footprint".into(), format!("unit_{how}"));
                    out.push(u);
                    made += 1;
                }
            }
        }
    }
    w.bld = out;
    w.ledger.observe("row footprints split into units at parcel lines", by_parcel);
    w.ledger.observe("row footprints split into units between mapped addresses", by_addr);
    w.ledger.observe("units made from split rows", made);
    Ok(())
}
