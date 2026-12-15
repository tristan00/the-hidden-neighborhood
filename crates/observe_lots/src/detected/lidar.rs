//! Raised objects in the lidar's heights on lots: pieces of the aerial cover grid whose height above
//! ground lies in a band, off buildings, off vegetation (by the cover's class) and off parked cars
//! (by the segmentation's car class, LOT121), whose area, fill, roundness, height spread and distance
//! to a house fit the table's entry. Decks are low flat slabs near the house (LOT113), sheds are
//! small roofed boxes no footprint source maps that the segmentation sees as roof (a van or a
//! trailer of a shed's height is not), trampolines are round mats at their frame's height
//! (LOT114). Each must stand on the ground: the ring around it, off footprints, is mostly at
//! ground height, and not mostly footprint (a box on a terrace roof or a building's unmapped part
//! is neither a shed nor a deck), and the imagery must show it apart from its ring (the lidar and
//! the photo were taken on different days: a van in the one is not in the other).

use super::{rect, shape, Found};
use map::gx::P;
use map::grid::Mask;
use observe::world::World;
use geo::Contains;
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Raised {
    pub kind: String,
    /// the cover layer of height above ground and the band (m)
    layer: String,
    height: [f64; 2],
    /// most spread of the heights in the piece (s.d., m)
    max_spread: f64,
    area: [f64; 2],
    min_fill: f64,
    /// least ratio of width to length
    #[serde(default)]
    min_aspect: f64,
    /// cover classes the piece may not be
    not_classes: Vec<String>,
    /// the segmentation layer, its classes and the car class; the most of a piece that may be car
    seg_layer: String,
    seg_classes: Vec<String>,
    car_class: String,
    max_car: f64,
    /// segmentation classes that must make up `need_share` of the piece (none: not checked)
    #[serde(default)]
    need: Vec<String>,
    #[serde(default)]
    need_share: f64,
    /// footprints grown by this (m) are left out
    building_gap: f64,
    /// a house within this distance (m) is needed (0: not checked)
    #[serde(default)]
    near_house: f64,
    house_class: String,
    /// it stands on the ground: of the cells in a ring this wide (m) around it and off footprints,
    /// this share is at most this high above the ground (m); at most this share of the ring lies
    /// in footprints (more, and it is part of a building or on its roof)
    ring: f64,
    ground_height: f64,
    ground_share: f64,
    max_ring_in_building: f64,
    /// the imagery shows it: the median colour inside differs from the ring's by at least this
    /// (8-bit RGB distance) in this raster (not checked where the raster is missing)
    imagery: String,
    min_colour_diff: f64,
}

/// the distance between the median colours of the imagery inside a piece and in its ring
fn colour_diff(w: &World, cv: &observe::cover::Cover, outline: &geo::MultiPolygon, d: &Raised) -> Option<f64> {
    let r = w.raster(&d.imagery)?;
    let bands: Vec<usize> = ["red", "green", "blue"].iter().map(|b| r.band(b)).collect::<Option<_>>()?;
    let ring = map::gx::minus(&geo::Buffer::buffer(outline, d.ring), outline);
    let median = |m: &geo::MultiPolygon| -> Option<Vec<f64>> {
        let rb = geo::BoundingRect::bounding_rect(m)?;
        let mut per: Vec<Vec<f64>> = vec![vec![]; bands.len()];
        let (nx, ny) = ((rb.width() / cv.cell).ceil() as usize, (rb.height() / cv.cell).ceil() as usize);
        for k in 0..nx * ny {
            let q = P { x: rb.min().x + ((k % nx) as f64 + 0.5) * cv.cell, y: rb.min().y + ((k / nx) as f64 + 0.5) * cv.cell };
            if !m.contains(&geo::Point(q)) {
                continue;
            }
            for (c, &b) in bands.iter().enumerate() {
                if let Some(v) = r.at(b, q) {
                    per[c].push(v as f64);
                }
            }
        }
        per.into_iter().map(|mut v| {
            v.sort_by(f64::total_cmp);
            v.get(v.len() / 2).copied()
        }).collect()
    };
    let (a, b) = (median(outline)?, median(&ring)?);
    Some(a.iter().zip(&b).map(|(x, y)| (x - y) * (x - y)).sum::<f64>().sqrt())
}

/// whether a piece stands on the ground: the ring around it is mostly ground, not roof
fn on_ground(cv: &observe::cover::Cover, h: &[f32], bm: &Mask, outline: &geo::MultiPolygon, d: &Raised) -> bool {
    let ring = map::gx::minus(&geo::Buffer::buffer(outline, d.ring), outline);
    let Some(r) = geo::BoundingRect::bounding_rect(&ring) else { return false };
    let (i0, i1) = (((r.min().x - cv.x0) / cv.cell).floor().max(0.0) as usize, (((r.max().x - cv.x0) / cv.cell).ceil().max(0.0) as usize).min(cv.nx));
    let (j0, j1) = (((r.min().y - cv.y0) / cv.cell).floor().max(0.0) as usize, (((r.max().y - cv.y0) / cv.cell).ceil().max(0.0) as usize).min(cv.ny));
    let (mut all, mut in_bld, mut free, mut ground) = (0usize, 0usize, 0usize, 0usize);
    for j in j0..j1 {
        for i in i0..i1 {
            if !ring.contains(&geo::Point(cv.centre(i, j))) {
                continue;
            }
            let k = j * cv.nx + i;
            all += 1;
            if bm.v[k] {
                in_bld += 1;
                continue;
            }
            free += 1;
            let v = h[k] as f64;
            ground += usize::from(v.is_finite() && v <= d.ground_height);
        }
    }
    all > 0 && free > 0 && (in_bld as f64) <= d.max_ring_in_building * all as f64 && (ground as f64) >= d.ground_share * free as f64
}

pub(super) fn raised(w: &World, d: &Raised) -> Result<Vec<Found>, String> {
    let cv = w.cover.as_ref().ok_or("no aerial cover here")?;
    let h = cv.layers.get(&d.layer).ok_or_else(|| format!("no {} layer in the aerial cover here (no lidar)", d.layer))?;
    let seg = cv.layers.get(&d.seg_layer);
    let car = d.seg_classes.iter().position(|c| *c == d.car_class).map(|k| k as f32);
    let not: Vec<u8> = d.not_classes.iter().filter_map(|c| cv.id(c)).collect();
    let mut lots = Mask::empty(cv.nx, cv.ny, cv.x0, cv.y0, cv.cell);
    for l in &w.lots {
        lots.fill(&l.poly, true);
    }
    let mut bm = Mask::like(&lots);
    let bld_bbs: Vec<Option<geo::Rect>> = w
        .bld
        .iter()
        .map(|b| {
            bm.fill(&b.poly, true);
            lots.fill(&geo::Buffer::buffer(&b.poly, d.building_gap), false);
            geo::BoundingRect::bounding_rect(&b.poly)
        })
        .collect();
    let mut m = Mask::like(&lots);
    for k in 0..m.v.len() {
        let v = h[k] as f64;
        m.v[k] = lots.v[k] && v.is_finite() && v >= d.height[0] && v <= d.height[1] && !not.contains(&cv.class[k]);
    }
    let houses: Vec<&geo::MultiPolygon> = w.bld.iter().filter(|b| b.b.class == d.house_class).map(|b| &b.poly).collect();
    let mut out = vec![];
    for part in m.parts() {
        let pts: Vec<P> = part.iter().map(|&k| cv.centre(k % cv.nx, k / cv.nx)).collect();
        let Some(s) = shape(&pts, cv.cell) else { continue };
        if s.area < d.area[0] || s.area > d.area[1] || s.fill < d.min_fill || s.hw < d.min_aspect * s.hl {
            continue;
        }
        let hs: Vec<f64> = part.iter().map(|&k| h[k] as f64).collect();
        let n = hs.len() as f64;
        let mean = hs.iter().sum::<f64>() / n;
        let sd = (hs.iter().map(|x| (x - mean) * (x - mean)).sum::<f64>() / n).sqrt();
        if sd > d.max_spread {
            continue;
        }
        if let (Some(sg), Some(c)) = (seg, car) {
            if part.iter().filter(|&&k| sg[k] == c).count() as f64 / n > d.max_car {
                continue;
            }
        }
        if !d.need.is_empty() {
            let ids: Vec<f32> = d.need.iter().filter_map(|c| d.seg_classes.iter().position(|x| x == c)).map(|k| k as f32).collect();
            let Some(sg) = seg else { continue };
            if (part.iter().filter(|&&k| ids.contains(&sg[k])).count() as f64 / n) < d.need_share {
                continue;
            }
        }
        if d.near_house > 0.0 && !houses.iter().any(|hp| geo::Distance::distance(&geo::Euclidean, *hp, &geo::Point(s.c)) <= d.near_house) {
            continue;
        }
        let outline = rect(&s);
        let pt = geo::Point(s.c);
        if w.bld.iter().zip(&bld_bbs).any(|(b, bb)| bb.is_some_and(|r| s.c.x >= r.min().x && s.c.x <= r.max().x && s.c.y >= r.min().y && s.c.y <= r.max().y) && b.poly.contains(&pt)) {
            continue;
        }
        if !on_ground(cv, h, &bm, &outline, d) {
            continue;
        }
        // the lidar alone is not enough: a van parked when the lidar flew, or a shadowed corner,
        // looks like a box there; the imagery must show something apart from its surroundings
        if colour_diff(w, cv, &outline, d).is_some_and(|c| c < d.min_colour_diff) {
            continue;
        }
        let mut attrs = BTreeMap::new();
        attrs.insert("height_spread".into(), format!("{sd:.2}"));
        out.push(Found { kind: d.kind.clone(), outline, c: s.c, u: s.u, height: mean, attrs, source: "lidar".into() });
    }
    Ok(out)
}
