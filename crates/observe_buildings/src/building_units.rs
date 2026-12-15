//! Rows split into their units. A house footprint that at least a row's number of parcels share (or
//! two, for a footprint stated to be a row) is one building per parcel (a row mapped as one outline
//! over its plots): cut at the parcel lines, slivers going to the unit they touch; a detached house
//! over two plots stays whole. A footprint stated to be a whole terrace (OSM building=terrace) that no parcel
//! splits is cut along its length into units as wide as the place's own terraced houses (measured from
//! the rows mapped house by house, at least `min_samples` of them; no width is assumed where too few
//! are mapped). Each unit is a building of its own, classed like a mapped one (its businesses with
//! it), marked inferred; it is split before heights are measured, so each unit's top is its own.

use crate::building::{self, Def as BDef};
use crate::building_attach;
use crate::touch;
use map::claims::{matches, Claim, Geom};
use map::gx;
use observe::world::{Bld, World};
use anyhow::Result;
use geo::{Area, BooleanOps, Contains, Intersects};
use serde::Deserialize;
use std::collections::BTreeSet;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    /// classes split at parcel lines, and the parcel claims' kind
    classes: String,
    parcel_kind: String,
    /// a unit is at least this big (m2) and this wide (m, its minimum rectangle's short side)
    min_unit_area: f64,
    min_unit_width: f64,
    /// and fills at least this share of its minimum rectangle
    min_fill: f64,
    /// stated types that are a whole row, split by the measured unit width
    row_types: String,
    min_samples: usize,
}

/// the footprint cut into the given pieces' shapes, pieces below the unit size merged into the kept
/// piece they touch most (else the largest); None when fewer than two units are left
fn units(foot: &geo::MultiPolygon, cuts: &[geo::MultiPolygon], d: &Def) -> Option<Vec<geo::MultiPolygon>> {
    // cuts made disjoint (parcels overlap where one is stacked on another or misdrawn)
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
    // a unit is one piece, big, wide, and near enough a rectangle (a row's plots are cut square to
    // it; a parcel line running diagonally through a house is a misdrawn line, not a party wall)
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

/// strips across the footprint's long axis, split at the given OBB-axis coordinates
fn strips_at(foot: &geo::MultiPolygon, cuts: &[f64]) -> Vec<geo::MultiPolygon> {
    let Some((c, u, hl, hs)) = gx::obb(foot) else { return vec![] };
    let v = gx::perp(u);
    let at = |s: f64, t: f64| gx::add(c, gx::add(gx::mul(u, s), gx::mul(v, t)));
    // reach past the rectangle so its edges fall inside the first and last strips
    let pad = hs + 1.0;
    let mut ends = Vec::with_capacity(cuts.len() + 2);
    ends.push(-hl - pad);
    ends.extend_from_slice(cuts);
    ends.push(hl + pad);
    ends.windows(2)
        .map(|w| gx::mp(gx::poly(vec![at(w[0], -pad), at(w[1], -pad), at(w[1], pad), at(w[0], pad), at(w[0], -pad)])))
        .collect()
}

/// strips across the footprint's long axis, n equal strips
fn strips(foot: &geo::MultiPolygon, n: usize) -> Vec<geo::MultiPolygon> {
    let Some((_, _, hl, _)) = gx::obb(foot) else { return vec![] };
    let w = 2.0 * hl / n as f64;
    let cuts: Vec<f64> = (1..n).map(|k| -hl + k as f64 * w).collect();
    strips_at(foot, &cuts)
}

/// strips across the footprint's long axis at midpoints between distinct house-number address
/// points arranged along the building, when each consecutive pair is at least `min_w` apart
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
    let ad: building_attach::Def = w.def("building_attach")?;
    let parcels: Vec<geo::MultiPolygon> = w.facts.get(&d.parcel_kind).iter().filter_map(|c| c.area().cloned()).collect();
    let addresses = w.addresses(false);
    // the place's terraced house widths: houses mapped one by one in rows of at least min_row
    let t = touch::touching(&w.bld, &ad.touch);
    let g = touch::groups(&t);
    let is_house = |b: &Bld| matches(Some(&b.b.class), &ad.house_class) && !matches(b.claim.s("type"), &d.row_types);
    let mut rows: std::collections::BTreeMap<usize, Vec<usize>> = Default::default();
    for (i, b) in w.bld.iter().enumerate() {
        if is_house(b) && t[i].keys().any(|&o| is_house(&w.bld[o])) {
            rows.entry(g[i]).or_default().push(i);
        }
    }
    let mut widths: Vec<f64> = rows.values().filter(|v| v.len() >= ad.min_row).flatten().filter_map(|&i| gx::obb(&w.bld[i].poly).map(|(.., hs)| 2.0 * hs)).collect();
    widths.sort_by(|a, b| a.total_cmp(b));
    let unit_w = (widths.len() >= d.min_samples).then(|| widths[widths.len() / 2]);
    match unit_w {
        Some(u) => w.ledger.param("building_units.terrace_width", serde_json::json!(u), true, widths.len()),
        None => w.ledger.gap("terraced house width", format!("{} houses mapped one by one in rows here, fewer than {}: rows stated whole are not split by width", widths.len(), d.min_samples)),
    }
    let (mut by_parcel, mut by_addr, mut by_width, mut made) = (0, 0, 0, 0);
    let mut out: Vec<Bld> = vec![];
    for b in std::mem::take(&mut w.bld) {
        let row = matches(b.claim.s("type"), &d.row_types);
        let mut split: Option<(Vec<geo::MultiPolygon>, &str)> = None;
        if matches(Some(&b.b.class), &d.classes) || row {
            let near: Vec<geo::MultiPolygon> = parcels.iter().filter(|p| p.intersects(&b.poly)).cloned().collect();
            // a detached house built over two plots is one house: a row has at least min_row units,
            // unless its type says it is a row
            let fewest = if row { 2 } else { ad.min_row };
            if near.len() >= fewest {
                split = units(&b.poly, &near, &d).filter(|u| u.len() >= fewest).map(|u| (u, "split at the parcel lines"));
            }
            if split.is_none() && !addresses.is_empty() {
                if let Some(cuts) = address_strips(&b.poly, &addresses, d.min_unit_width) {
                    let want = cuts.len();
                    split = units(&b.poly, &cuts, &d).filter(|u| u.len() == want).map(|u| (u, "split between mapped addresses"));
                }
            }
        }
        if split.is_none() && row {
            if let (Some(u), Some((.., hl, _))) = (unit_w, gx::obb(&b.poly)) {
                let n = (2.0 * hl / u).round() as usize;
                if n >= 2 {
                    split = units(&b.poly, &strips(&b.poly, n), &d).map(|v| (v, "split at the place's terraced house width"));
                }
            }
        }
        let Some((pieces, how)) = split else {
            out.push(b);
            continue;
        };
        if how.contains("parcel") {
            by_parcel += 1;
        } else if how.contains("address") {
            by_addr += 1;
        } else {
            by_width += 1;
        }
        for (k, p) in pieces.into_iter().enumerate() {
            let c = Claim { fid: format!("{}#{}", b.claim.fid, k), geom: Geom::Area(p), ..b.claim.clone() };
            if let Some(mut u) = building::make(w, &bd, c) {
                u.b.inferred.push(format!("footprint: a unit of a row, {how}"));
                out.push(u);
                made += 1;
            }
        }
    }
    w.bld = out;
    w.ledger.infer("row footprints split into units at parcel lines", by_parcel);
    w.ledger.infer("row footprints split into units between mapped addresses", by_addr);
    w.ledger.infer("whole-terrace footprints split into units by the measured house width", by_width);
    w.ledger.infer("units made from split rows", made);
    Ok(())
}
