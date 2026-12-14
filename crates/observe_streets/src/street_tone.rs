//! What street surfaces are made of where no tag says, and the colour they show. A carriageway or
//! sidewalk stating nothing takes the material its visible cells in the aerial cover show (bright
//! pavement: concrete; dark: asphalt) when enough of it is seen, else the material this place's
//! streets (sidewalks) most often state. Each street surface's colour is the median of the
//! orthophoto over its cells that no crown or roof hides: a measured colour, never the photo.

use map::claims::matches;
use map::gx::P;
use observe::world::World;
use geo::{BoundingRect, Contains, MultiPolygon};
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
    let Some(img) = w.raster(&t.image) else { return vec![] };
    let (Some(ri), Some(gi), Some(bi)) = (img.band("red"), img.band("green"), img.band("blue")) else { return vec![] };
    let Some(r) = m.bounding_rect() else { return vec![] };
    let (nx, ny) = (((r.max().x - r.min().x) / t.step).ceil() as usize, ((r.max().y - r.min().y) / t.step).ceil() as usize);
    let mut ch: [Vec<f32>; 3] = [vec![], vec![], vec![]];
    for j in 0..ny {
        for i in 0..nx {
            let p = P { x: r.min().x + (i as f64 + 0.5) * t.step, y: r.min().y + (j as f64 + 0.5) * t.step };
            if !w.in_bounds(p) || !m.contains(&geo::Point(p)) || w.cover.as_ref().and_then(|c| c.at(p)).is_some_and(|k| matches(Some(k), &t.hidden)) {
                continue;
            }
            if let (Some(a), Some(b), Some(c)) = (img.at(ri, p), img.at(gi, p), img.at(bi, p)) {
                ch[0].push(a);
                ch[1].push(b);
                ch[2].push(c);
            }
        }
    }
    if ch[0].len() < t.min_cells {
        return vec![];
    }
    ch.iter_mut().map(|v| {
        v.sort_by(|a, b| a.total_cmp(b));
        v[v.len() / 2].round().clamp(0.0, u8::MAX as f32) as u8
    }).collect()
}
