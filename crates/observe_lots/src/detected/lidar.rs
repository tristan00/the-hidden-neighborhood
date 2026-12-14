//! Raised objects in the lidar's heights on lots: pieces of the aerial cover grid whose height above
//! ground lies in a band, off buildings, off vegetation (by the cover's class) and off parked cars
//! (by the segmentation's car class, LOT121), whose area, fill, roundness, height spread and distance
//! to a house fit the table's entry. Decks are low flat slabs near the house (LOT113), sheds are
//! small roofed boxes no footprint source maps that the segmentation sees as roof (a van or a
//! trailer of a shed's height is not), trampolines are round mats at their frame's height
//! (LOT114).

use super::{rect, shape, Found};
use map::gx::P;
use map::grid::Mask;
use observe::world::World;
use geo::{Contains, Intersects};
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
    let blds = map::gx::union_all(&w.bld.iter().map(|b| b.poly.clone()).collect::<Vec<_>>());
    lots.fill(&geo::Buffer::buffer(&blds, d.building_gap), false);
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
        if blds.intersects(&outline) && blds.contains(&geo::Point(s.c)) {
            continue;
        }
        let mut attrs = BTreeMap::new();
        attrs.insert("height_spread".into(), format!("{sd:.2}"));
        out.push(Found { kind: d.kind.clone(), outline, c: s.c, u: s.u, height: mean, attrs, source: "lidar".into() });
    }
    Ok(out)
}
