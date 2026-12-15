//! What street surfaces are made of where no tag says, and the colour they show. A carriageway or
//! sidewalk stating nothing takes the material its visible cells in the aerial cover show (bright
//! pavement: concrete; dark: asphalt) when enough of it is seen, else the material this place's
//! streets (sidewalks) most often state. Each street surface's colour is the median of the
//! orthophoto over its cells that no crown or roof hides: a measured colour, never the photo.

use map::claims::matches;
use map::gx::P;
use observe::world::World;
use geo::{BoundingRect, MultiPolygon};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tone {
    /// cover classes -> material; a piece needs `min_paved` share of its cells in these classes, and
    /// the material `min_seen` share of those
    pub by_cover: Vec<(String, String)>,
    pub min_paved: f64,
    pub min_seen: f64,
    /// the place's most common stated surface of carriageways, and of sidewalks
    pub usual_carriage: String,
    pub usual_sidewalk: String,
    /// orthophoto read every `step` m; cells of the `hidden` cover classes are skipped; at least
    /// `min_cells` cells make a colour
    pub image: String,
    pub step: f64,
    pub hidden: String,
    pub min_cells: usize,
}

/// the material the imagery shows over `m`, if enough of it is seen
pub fn seen_material(w: &World, t: &Tone, m: &MultiPolygon) -> Option<String> {
    let (shares, n) = w.cover.as_ref()?.shares(m);
    if n == 0 {
        return None;
    }
    // shares of the pavement classes; the piece must be mostly pavement where seen
    let of: Vec<(&String, f64)> = t.by_cover.iter().map(|(pat, mat)| (mat, shares.iter().filter(|(k, _)| matches(Some(k), pat)).map(|(_, v)| v).sum::<f64>())).collect();
    let paved: f64 = of.iter().map(|x| x.1).sum();
    let best = of.into_iter().max_by(|a, b| a.1.total_cmp(&b.1))?;
    (paved >= t.min_paved && best.1 >= t.min_seen * paved).then(|| best.0.clone())
}

/// the median orthophoto colour over the visible cells of `m`
pub fn colour(w: &World, t: &Tone, m: &MultiPolygon) -> Vec<u8> {
    use rayon::prelude::*;
    let Some(img) = w.raster(&t.image) else { return vec![] };
    let (Some(ri), Some(gi), Some(bi)) = (img.band("red"), img.band("green"), img.band("blue")) else { return vec![] };
    let Some(r) = m.bounding_rect() else { return vec![] };
    let (x0, y0) = (r.min().x, r.min().y);
    let hidden_ids: Vec<bool> = w.cover.as_ref().map(|c| c.names.iter().map(|k| matches(Some(k), &t.hidden)).collect()).unwrap_or_default();
    let per_poly: Vec<[Vec<f32>; 3]> = m
        .0
        .par_iter()
        .map(|poly| {
            let mut ch: [Vec<f32>; 3] = [vec![], vec![], vec![]];
            let Some(pr) = poly.bounding_rect() else { return ch };
            let i0 = ((pr.min().x - x0) / t.step).floor().max(0.0) as usize;
            let j0 = ((pr.min().y - y0) / t.step).floor().max(0.0) as usize;
            let i1 = ((pr.max().x - x0) / t.step).ceil().max(0.0) as usize;
            let j1 = ((pr.max().y - y0) / t.step).ceil().max(0.0) as usize;
            if i1 <= i0 || j1 <= j0 {
                return ch;
            }
            let ox = x0 + i0 as f64 * t.step;
            let oy = y0 + j0 as f64 * t.step;
            let mut last_j = usize::MAX;
            let mut cached_iy: Option<usize> = None;
            let mp = MultiPolygon::new(vec![poly.clone()]);
            map::scan::scan_mp(&mp, ox, oy, t.step, i1 - i0, j1 - j0, |i, j| {
                let p = P { x: ox + (i as f64 + 0.5) * t.step, y: oy + (j as f64 + 0.5) * t.step };
                if !w.in_bounds(p) {
                    return;
                }
                if let Some(c) = w.cover.as_ref() {
                    let ci = ((p.x - c.x0) / c.cell).floor();
                    let cj = ((p.y - c.y0) / c.cell).floor();
                    if ci >= 0.0 && cj >= 0.0 && (ci as usize) < c.nx && (cj as usize) < c.ny && hidden_ids[c.class[cj as usize * c.nx + ci as usize] as usize] {
                        return;
                    }
                }
                if j != last_j {
                    last_j = j;
                    cached_iy = img.row_y(p.y);
                }
                let Some(iy) = cached_iy else { return };
                let Some(ix) = img.col_x(p.x) else { return };
                ch[0].push(img.get(ri, ix, iy));
                ch[1].push(img.get(gi, ix, iy));
                ch[2].push(img.get(bi, ix, iy));
            });
            ch
        })
        .collect();
    let total: usize = per_poly.iter().map(|c| c[0].len()).sum();
    if total < t.min_cells {
        return vec![];
    }
    let mut ch: [Vec<f32>; 3] = [Vec::with_capacity(total), Vec::with_capacity(total), Vec::with_capacity(total)];
    for mut p in per_poly {
        ch[0].append(&mut p[0]);
        ch[1].append(&mut p[1]);
        ch[2].append(&mut p[2]);
    }
    ch.iter_mut().map(|v| {
        let mid = v.len() / 2;
        let (_, med, _) = v.select_nth_unstable_by(mid, |a, b| a.total_cmp(b));
        med.round().clamp(0.0, u8::MAX as f32) as u8
    }).collect()
}
