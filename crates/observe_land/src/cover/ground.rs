//! Ground: everything not yet surfaced inside the map, from the aerial cover (vegetation -> grass,
//! bare -> bare, pavement -> paving), split by lot and by mapped area of a use (the surfaces carry
//! the use). Ground no class claims (under tree crowns, under roofs the footprints miss, specks)
//! takes the surface most of the ground around it shows, marked inferred; with nothing classed
//! around it, the definition's hidden surface. Where there is no imagery at all, the ground of a
//! lot or of a use area is the surface most of the mapped surfaces on that lot or area are, else
//! the one most of the mapped surfaces on the lots of its land use are, else the definition's
//! default, marked inferred. Hidden ground on a shop's lot reaching from its wall
//! to the street frontage is its forecourt: paved (the forecourt surface), marked inferred; ground
//! the imagery shows there keeps what it shows.

use super::{surface_of_use, use_areas, UseRule};
use map::grid::Mask;
use map::gx::{self, P};
use observe::world::World;
use anyhow::Result;
use geo::{Area, MultiPolygon};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    /// cover class -> surface
    surface: BTreeMap<String, String>,
    /// ground no class claims and nothing classed around
    hidden_surface: String,
    /// specks of one class smaller than this merge into what surrounds them
    min_area: f64,
    smooth: f64,
    /// surface for ground with no cover (no imagery here) and no mapped surface on its lot
    default: String,
    /// mapped areas whose use the ground inside carries
    uses: Vec<UseRule>,
    /// hidden ground between a shop's wall and its lot's street frontage
    forecourt: String,
    /// cover classes laid out as rectangles (car parks, courts): a piece filling at least `fill`
    /// of its oriented box is drawn as the box, within the region (LOT100)
    boxy: Boxy,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Boxy {
    classes: Vec<String>,
    fill: f64,
}

/// each piece of `m` that fills `fill` of its oriented box, as the box
fn boxed(m: &MultiPolygon, fill: f64) -> MultiPolygon {
    let pieces = m.0.iter().map(|p| {
        let one = gx::mp(p.clone());
        match gx::obb(&one) {
            Some((c, u, hl, hw)) if hl * hw > 0.0 && p.unsigned_area() >= fill * (2.0 * hl) * (2.0 * hw) => {
                let v = P { x: -u.y, y: u.x };
                let at = |a: f64, b: f64| P { x: c.x + u.x * a + v.x * b, y: c.y + u.y * a + v.y * b };
                gx::mp(gx::poly(vec![at(-hl, -hw), at(hl, -hw), at(hl, hw), at(-hl, hw), at(-hl, -hw)]))
            }
            _ => one,
        }
    });
    gx::union_all(&pieces.collect::<Vec<_>>())
}

/// a shop lot's wall and street frontage, for its forecourt
fn forecourt_of(w: &World, lot: Option<usize>) -> Option<(MultiPolygon, geo::MultiLineString)> {
    let l = lot.map(|i| &w.lots[i])?;
    let b = l.house.and_then(|h| w.bld.get(h)).filter(|b| b.b.shop)?;
    (!l.front.is_empty()).then(|| (b.poly.clone(), geo::MultiLineString(l.front.iter().map(|(a, c)| geo::LineString(vec![*a, *c])).collect())))
}

/// a point within reach of a geometry
fn near<G>(p: P, g: &G, reach: f64) -> bool
where
    for<'b> geo::Euclidean: geo::Distance<f64, &'b G, &'b geo::Point<f64>>,
{
    geo::Distance::distance(&geo::Euclidean, g, &geo::Point(p)) <= reach
}

/// the commonest surface kind by area among surfaces lying on a region
fn commonest(w: &World, region: &MultiPolygon) -> Option<String> {
    let mut by: BTreeMap<&str, f64> = BTreeMap::new();
    for s in &w.map.surfaces {
        let a = gx::inter(&gx::poly_of(&s.rings), region).unsigned_area();
        if a > 0.0 {
            *by.entry(&s.kind).or_default() += a;
        }
    }
    by.into_iter().max_by(|a, b| a.1.total_cmp(&b.1)).map(|x| x.0.to_string())
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("ground")?;
    use rayon::prelude::*;
    let (free, lots_all) = rayon::join(
        || {
            let taken = gx::union_all(&w.map.surfaces.iter().map(|s| gx::poly_of(&s.rings)).chain(w.bld.iter().map(|b| b.poly.clone())).collect::<Vec<_>>());
            gx::minus(&w.bounds, &taken)
        },
        || gx::union_all(&w.lots.iter().map(|l| l.poly.clone()).collect::<Vec<_>>()),
    );
    // ground by lot, then the land outside lots; each split by use areas
    let free_idx = gx::PolyBoxes::of(&free);
    let mut regions: Vec<(Option<usize>, MultiPolygon)> = w
        .lots
        .par_iter()
        .enumerate()
        .map(|(i, l)| (Some(i), gx::inter(&l.poly, &free_idx.near(&l.poly))))
        .collect();
    regions.push((None, gx::minus(&free, &lots_all)));
    let uses = use_areas(w, &d.uses);
    let parts: Vec<(Option<usize>, String, MultiPolygon)> = regions
        .into_par_iter()
        .flat_map_iter(|(lot, mut region)| {
            let mut local = Vec::new();
            for (u, a) in &uses {
                let inside = gx::clean(gx::inter(&region, a));
                if !inside.0.is_empty() {
                    region = gx::minus(&region, a);
                    local.push((lot, u.clone(), inside));
                }
            }
            local.push((lot, String::new(), gx::clean(region)));
            local
        })
        .collect();
    // a leaf-off orthophoto sees the ground under bare crowns: read it there (VEG80)
    let leaf_off = w.map.season.as_ref().is_some_and(|s| s.imagery_leaf == "off");
    let cover = w.cover.clone().map(|mut c| {
        if leaf_off {
            c.class = c.under.clone();
        }
        c
    });
    if leaf_off {
        w.ledger.observe("ground under bare crowns read from the leaf-off orthophoto", 1);
    }
    let Some(cov) = cover else {
        w.ledger.gap("ground cover from imagery", "no aerial cover here; open ground takes its lot's commonest mapped surface");
        let (mut from_lot, mut from_use, mut default) = (0, 0, 0);
        for (lot, u, region) in parts {
            if region.0.is_empty() {
                continue;
            }
            let around = lot.map(|i| w.lots[i].poly.clone()).unwrap_or_else(|| region.clone());
            // lots of the same land use, for a lot with nothing mapped on it
            let alike = lot.map(|i| gx::union_all(&w.lots.iter().filter(|l| l.rec.land_use == w.lots[i].rec.land_use).map(|l| l.poly.clone()).collect::<Vec<_>>()));
            let s = match (commonest(w, &around), alike.and_then(|a| commonest(w, &a))) {
                (Some(s), _) => {
                    from_lot += 1;
                    s
                }
                (None, Some(s)) => {
                    from_use += 1;
                    s
                }
                (None, None) => {
                    default += 1;
                    d.default.clone()
                }
            };
            surface_of_use(w, &s, &region, lot, true, "no imagery: its lot's commonest surface", &u);
        }
        w.ledger.infer("ground with no imagery: its lot's commonest mapped surface", from_lot);
        w.ledger.infer("ground with no imagery and nothing mapped on its lot: the commonest mapped surface of lots of its land use", from_use);
        w.ledger.infer("ground with no imagery and no mapped surface on its lot or lots of its use: the default", default);
        return Ok(());
    };
    let surf_list: Vec<(&String, &String)> = d.surface.iter().collect();
    let mut class_slot = [u8::MAX; 256];
    for (si, (class, _)) in surf_list.iter().enumerate() {
        if let Some(id) = cov.id(class) {
            class_slot[id as usize] = si as u8;
        }
    }
    type Out = (String, MultiPolygon, Option<usize>, bool, &'static str, String);
    let per_part: Vec<(Vec<Out>, usize, usize, usize)> = parts
        .into_par_iter()
        .map(|(lot, u, region)| {
            let (mut outs, mut around_n, mut hidden_n, mut fore_n) = (vec![], 0, 0, 0);
            if region.0.is_empty() {
                return (outs, around_n, hidden_n, fore_n);
            }
            let win = cov.mask(&[], &region, cov.cell);
            let inside = Mask::of(&win, &region);
            // single pass over the cover window to partition inside cells by target surface class
            let i0 = ((win.x0 - cov.x0) / cov.cell).round() as usize;
            let j0 = ((win.y0 - cov.y0) / cov.cell).round() as usize;
            let mut raw_masks: Vec<Mask> = (0..surf_list.len()).map(|_| Mask::like(&win)).collect();
            let mut has_any = vec![false; surf_list.len()];
            for j in 0..win.ny {
                let c_row = (j0 + j) * cov.nx + i0;
                let w_row = j * win.nx;
                for i in 0..win.nx {
                    let k = w_row + i;
                    if !inside.v[k] {
                        continue;
                    }
                    let slot = class_slot[cov.class[c_row + i] as usize];
                    if slot != u8::MAX {
                        let s = slot as usize;
                        raw_masks[s].v[k] = true;
                        has_any[s] = true;
                    }
                }
            }
            let min_cells_area = win.cell * win.cell;
            let class_results: Vec<(usize, Option<(Mask, MultiPolygon)>)> = raw_masks
                .into_par_iter()
                .enumerate()
                .map(|(si, raw)| {
                    if !has_any[si] {
                        return (si, None);
                    }
                    let kept: Vec<usize> = raw.parts().into_iter().filter(|p| (p.len() as f64) * min_cells_area >= d.min_area).flatten().collect();
                    if kept.is_empty() {
                        return (si, None);
                    }
                    let m = Mask::from_cells(&raw, &kept);
                    let (class, _) = surf_list[si];
                    let p = m.polys(d.smooth);
                    let p = if d.boxy.classes.contains(class) { boxed(&p, d.boxy.fill) } else { p };
                    let p = gx::inter(&p, &gx::parts_near(&region, &p));
                    (si, Some((m, p)))
                })
                .collect();
            let mut done = Mask::like(&win);
            let mut owner = vec![u8::MAX; win.v.len()];
            for (si, res) in class_results {
                let (_, surf) = surf_list[si];
                if let Some((m, p)) = res {
                    for (k, &on) in m.v.iter().enumerate() {
                        if on {
                            done.v[k] = true;
                            if owner[k] == u8::MAX {
                                owner[k] = si as u8;
                            }
                        }
                    }
                    outs.push((surf.clone(), p, lot, false, "imagery", u.clone()));
                } else {
                    outs.push((surf.clone(), gx::empty(), lot, false, "imagery", u.clone()));
                }
            }
            // hidden ground and specks: each part (of cells no class kept) takes the commonest surface
            // on the cells around it; the parts are drawn per surface, cut from the region's rest
            let done_polys = done.polys(d.smooth);
            let rest = if done_polys.0.is_empty() { gx::clean(region.clone()) } else { gx::clean(gx::minus(&region, &done_polys)) };
            if rest.0.is_empty() {
                return (outs, around_n, hidden_n, fore_n);
            }
            let hidden = Mask { nx: inside.nx, ny: inside.ny, x0: inside.x0, y0: inside.y0, cell: inside.cell, v: inside.v.iter().zip(&done.v).map(|(a, b)| *a && !*b).collect() };
            let shop = forecourt_of(w, lot);
            let mut chosen: BTreeMap<(String, &'static str), Vec<usize>> = BTreeMap::new();
            for part in hidden.parts() {
                let (nx, ny) = (win.nx, win.ny);
                let mut count: BTreeMap<&str, usize> = BTreeMap::new();
                for &k in &part {
                    let (i, j) = (k % nx, k / nx);
                    let nb = [(i > 0).then(|| k - 1), (i + 1 < nx).then(|| k + 1), (j > 0).then(|| k - nx), (j + 1 < ny).then(|| k + nx)];
                    for n in nb.into_iter().flatten() {
                        let o = owner[n];
                        if o != u8::MAX {
                            *count.entry(surf_list[o as usize].1.as_str()).or_default() += 1;
                        }
                    }
                }
                let at = |k: usize| P { x: win.x0 + ((k % win.nx) as f64 + 0.5) * win.cell, y: win.y0 + ((k / win.nx) as f64 + 0.5) * win.cell };
                let key = if shop.as_ref().is_some_and(|(b, f)| part.iter().any(|&k| near(at(k), b, win.cell)) && part.iter().any(|&k| near(at(k), f, win.cell))) {
                    fore_n += 1;
                    (d.forecourt.clone(), "hidden: a shop's forecourt")
                } else if let Some((s, _)) = count.into_iter().max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(a.0))) {
                    around_n += 1;
                    (s.to_string(), "hidden: the surface around it")
                } else {
                    hidden_n += 1;
                    (d.hidden_surface.clone(), "hidden: nothing classed around it")
                };
                chosen.entry(key).or_default().extend(part);
            }
            let mut left = rest;
            for ((surf, why), cells) in chosen {
                // grown by a cell: the region's rest is cut along the smoothed outlines, not the cells
                let m = Mask::from_cells(&win, &cells).grow(win.cell);
                let mp = m.polys(d.smooth);
                let p = gx::inter(&gx::parts_near(&left, &mp), &mp);
                left = gx::minus(&left, &p);
                outs.push((surf, p, lot, true, why, u.clone()));
            }
            let left = gx::clean(left);
            if !left.0.is_empty() {
                outs.push((d.hidden_surface.clone(), left, lot, true, "hidden: nothing classed around it", u.clone()));
            }
            (outs, around_n, hidden_n, fore_n)
        })
        .collect();
    let (mut around_n, mut hidden_n, mut fore_n) = (0, 0, 0);
    for (outs, an, hn, fn_) in per_part {
        around_n += an;
        hidden_n += hn;
        fore_n += fn_;
        for (surf, p, lot, inferred, why, u) in outs {
            surface_of_use(w, &surf, &p, lot, inferred, why, &u);
        }
    }
    w.ledger.infer("hidden ground (under crowns, unclassified) given the surface around it", around_n);
    w.ledger.infer("hidden ground with nothing classed around it: the hidden surface", hidden_n);
    w.ledger.infer("hidden ground of shop forecourts (wall to street frontage), paved", fore_n);
    Ok(())
}
