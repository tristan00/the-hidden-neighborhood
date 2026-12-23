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
    surface: BTreeMap<String, String>,
    hidden_surface: String,
    min_area: f64,
    hole_area: f64,
    smooth: f64,
    default: String,
    uses: Vec<UseRule>,
    forecourt: String,
    boxy: Boxy,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Boxy {
    classes: Vec<String>,
    fill: f64,
}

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

fn majority(label: &[u8], inside: &[bool], nx: usize, ny: usize) -> Vec<u8> {
    use rayon::prelude::*;
    let mut out = label.to_vec();
    out.par_chunks_mut(nx.max(1)).enumerate().for_each(|(j, row)| {
        for (i, o) in row.iter_mut().enumerate() {
            if !inside[j * nx + i] {
                continue;
            }
            let mut votes: [(u8, u8); 9] = [(0, 0); 9];
            let mut n = 0;
            for jj in j.saturating_sub(1)..(j + 2).min(ny) {
                for ii in i.saturating_sub(1)..(i + 2).min(nx) {
                    let k = jj * nx + ii;
                    if !inside[k] {
                        continue;
                    }
                    match votes[..n].iter_mut().find(|v| v.0 == label[k]) {
                        Some(v) => v.1 += 1,
                        None => {
                            votes[n] = (label[k], 1);
                            n += 1;
                        }
                    }
                }
            }
            let votes = &votes[..n];
            let best = votes.iter().map(|v| v.1).max().unwrap_or(0);
            let own = votes.iter().find(|v| v.0 == *o).map_or(0, |v| v.1);
            let mut top = votes.iter().filter(|v| v.1 == best);
            if own < best {
                if let (Some(t), None) = (top.next(), top.next()) {
                    *o = t.0;
                }
            }
        }
    });
    out
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("ground")?;
    let _ = (&d.hidden_surface, &d.default, &d.forecourt);
    use rayon::prelude::*;
    let (free, lots_all) = rayon::join(
        || {
            let taken = gx::union_all(&w.area.surfaces.iter().map(|s| gx::poly_of(&s.rings)).chain(w.bld.iter().map(|b| b.poly.clone())).collect::<Vec<_>>());
            gx::minus(&w.bounds, &taken)
        },
        || gx::union_all(&w.lots.iter().map(|l| l.poly.clone()).collect::<Vec<_>>()),
    );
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
    let surf_keys: Vec<&str> = d.surface.keys().map(String::as_str).collect();
    let leaf_off = w.area.season.as_ref().is_some_and(|s| s.imagery_leaf == "off");
    let cover = w.cover.clone().filter(|c| c.has_any(&surf_keys)).map(|mut c| {
        if leaf_off {
            c.class = c.under.clone();
        }
        c
    });
    if leaf_off && cover.is_some() {
        w.ledger.observe("ground under bare crowns read from the leaf-off orthophoto", 1);
    }
    let Some(cov) = cover else {
        w.ledger.gap("ground cover from imagery", "no aerial cover here; open ground left unobserved");
        return Ok(());
    };
    let surf_list: Vec<(&String, &String)> = d.surface.iter().collect();
    let mut class_slot = [u8::MAX; 256];
    for (si, (class, _)) in surf_list.iter().enumerate() {
        if let Some(id) = cov.id(class) {
            class_slot[id as usize] = si as u8;
        }
    }
    type Out = (String, MultiPolygon, Option<usize>, String);
    let per_part: Vec<(Vec<Out>, usize)> = parts
        .into_par_iter()
        .map(|(lot, u, region)| {
            let mut outs = vec![];
            if region.0.is_empty() {
                return (outs, 0);
            }
            let win = cov.mask(&[], &region, cov.cell);
            let inside = Mask::of(&win, &region);
            let i0 = ((win.x0 - cov.x0) / cov.cell).round() as usize;
            let j0 = ((win.y0 - cov.y0) / cov.cell).round() as usize;
            let mut label = vec![u8::MAX; win.v.len()];
            for j in 0..win.ny {
                let c_row = (j0 + j) * cov.nx + i0;
                let w_row = j * win.nx;
                for i in 0..win.nx {
                    let k = w_row + i;
                    if inside.v[k] {
                        label[k] = class_slot[cov.class[c_row + i] as usize];
                    }
                }
            }
            let label = majority(&label, &inside.v, win.nx, win.ny);
            let cell_area = win.cell * win.cell;
            let hole_cells = (d.hole_area / cell_area).floor() as usize;
            let masks: Vec<Option<(Mask, Vec<usize>)>> = (0..surf_list.len())
                .into_par_iter()
                .map(|si| {
                    let mut raw = Mask::like(&win);
                    let mut any = false;
                    for (o, &l) in raw.v.iter_mut().zip(&label) {
                        if l as usize == si {
                            *o = true;
                            any = true;
                        }
                    }
                    if !any {
                        return None;
                    }
                    let filled = raw.fill_holes(hole_cells);
                    let kept: Vec<usize> = filled.parts().into_iter().filter(|p| (p.len() as f64) * cell_area >= d.min_area).flatten().collect();
                    (!kept.is_empty()).then_some((filled, kept))
                })
                .collect();
            let mut claimed = vec![false; win.v.len()];
            for (_, kept) in masks.iter().flatten() {
                for &k in kept {
                    claimed[k] = true;
                }
            }
            let done = claimed.iter().zip(&inside.v).filter(|(c, i)| **c && **i).count();
            let (nx, ny) = (win.nx, win.ny);
            let mut shapes: Vec<(usize, usize, MultiPolygon)> = masks
                .into_par_iter()
                .enumerate()
                .filter_map(|(si, m)| {
                    let (filled, kept) = m?;
                    let (class, _) = surf_list[si];
                    let mut cells = kept.clone();
                    for &k in &kept {
                        let (i, j) = (k % nx, k / nx);
                        let nb = [(i > 0).then(|| k - 1), (i + 1 < nx).then(|| k + 1), (j > 0).then(|| k - nx), (j + 1 < ny).then(|| k + nx)];
                        cells.extend(nb.into_iter().flatten().filter(|&n| claimed[n] && !filled.v[n]));
                    }
                    let p = Mask::cells_polys(&filled, &cells, d.smooth);
                    let p = if d.boxy.classes.contains(class) { boxed(&p, d.boxy.fill) } else { p };
                    Some((si, kept.len(), p))
                })
                .collect();
            shapes.sort_by_key(|&(si, n, _)| (std::cmp::Reverse(n), si));
            let mut taken = gx::empty();
            let mut accepted: Vec<(usize, MultiPolygon)> = vec![];
            for (si, _, p) in shapes {
                let p = gx::minus(&p, &taken);
                let p = gx::drop_small(gx::inter(&p, &gx::parts_near(&region, &p)), d.min_area);
                if p.0.is_empty() {
                    continue;
                }
                taken = gx::union_all(&[taken, p.clone()]);
                accepted.push((si, p));
            }
            accepted.sort_by_key(|&(si, _)| si);
            for (si, p) in accepted {
                let (_, surf) = surf_list[si];
                outs.push((surf.clone(), p, lot, u.clone()));
            }
            let occluded = inside.count().saturating_sub(done);
            (outs, occluded)
        })
        .collect();
    let mut occluded = 0usize;
    let mut observed = 0usize;
    for (outs, occ) in per_part {
        occluded += occ;
        for (surf, p, lot, u) in outs {
            observed += 1;
            surface_of_use(w, &surf, &p, lot, "aerial_cover", &u);
        }
    }
    w.ledger.observe("ground surfaces read directly from aerial cover", observed);
    if occluded > 0 {
        w.ledger.gap("occluded ground under crowns", format!("{occluded} cells unclassified under canopy or shadows (left unobserved)"));
    }
    Ok(())
}
