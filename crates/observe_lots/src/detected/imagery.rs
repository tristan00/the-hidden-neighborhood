//! Detectors on the imagery. `colour`: pools and hot tubs (LOT108, LOT112), the orthophoto's cells
//! whose colour is pool water (blue over red, cyan, not green in the near infrared), in pieces whose
//! area, fill and width a pool or a tub has; each piece measures the features the table checks
//! (LOT109, LOT111): the lidar's return density inside against the ring around it (water returns
//! little to the lidar), the height above ground inside, the distance to the nearest house, the
//! share on a carriageway, and whether its lot is a dwelling. `class`: objects a segmentation model
//! classes (the parked cars of LOT121), in pieces whose length and width that object has, drawn at
//! their outline and heading.

use super::{rect, shape, Found, Shape};
use map::gx::{self, P};
use map::grid::Mask;
use observe::world::World;
use geo::{Contains, Intersects};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Colour {
    pub kind: String,
    /// the kind of a piece small enough to be a tub
    small_kind: String,
    pub raster: String,
    /// blue over red, blue against green (8-bit)
    blue_over_red: f64,
    green_slack: f64,
    /// cyan: green over red at a brightness and saturation, or brighter with less green
    cyan: [f64; 3],
    cyan_bright: [f64; 2],
    /// deep cyan: blue over red, green over red, saturation
    deep_cyan: [f64; 3],
    /// the vegetation index below which water is (deep cyan up to the second)
    ndvi: [f64; 2],
    /// pieces under this (m2) are noise
    min_piece: f64,
    /// pool: area range (m2), least width (m)
    area: [f64; 2],
    min_width: f64,
    min_fill: f64,
    /// tub: area range (m2), most length (m), coarsest imagery that shows one (m/px)
    small_area: [f64; 2],
    small_length: f64,
    small_pixel: f64,
    /// the lidar: raster, return density band, the ring around (m), the ratio of density inside to
    /// the ring above which the surface is not water
    lidar: String,
    density_band: String,
    ring: f64,
    max_density_ratio: f64,
    /// height above ground inside (m): above this an above-ground pool, above the second not a pool
    above_ground: [f64; 2],
    /// context: the farthest from a house a pool lies (m), the most of it on a carriageway
    max_house_dist: f64,
    max_on_street: f64,
    house_class: String,
}

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Class {
    pub kind: String,
    /// the aerial cover's layer and the class in it
    pub layer: String,
    pub class: String,
    /// the classes of the layer, in their order (defs/concepts/aerial_cover.toml); empty when reading fused aerial_cover
    #[serde(default)]
    classes: Vec<String>,
    length: [f64; 2],
    width: [f64; 2],
    min_fill: f64,
    /// pieces on a carriageway are left out (moving or stopped traffic at the photo's moment),
    /// except inside the areas of this claim kind (car parks, whose aisles are carriageway)
    off_carriageway: bool,
    /// when true, only pieces standing on a dwelling lot are kept (e.g. garden raised beds)
    #[serde(default)]
    dwelling_only: bool,
    parking_facts: String,
    height: f64,
}

/// the cells of the cover grid where `f` holds, in 4-connected pieces, as cell centres
fn pieces(w: &World, f: &dyn Fn(usize, P) -> bool) -> Option<(Vec<Vec<P>>, f64)> {
    let cv = w.cover.as_ref()?;
    let mut m = Mask::empty(cv.nx, cv.ny, cv.x0, cv.y0, cv.cell);
    for j in 0..cv.ny {
        for i in 0..cv.nx {
            let k = j * cv.nx + i;
            m.v[k] = f(k, cv.centre(i, j));
        }
    }
    Some((m.parts().into_iter().map(|p| p.into_iter().map(|k| cv.centre(k % cv.nx, k / cv.nx)).collect()).collect(), cv.cell))
}

fn median(mut v: Vec<f64>) -> Option<f64> {
    v.retain(|x| x.is_finite());
    if v.is_empty() {
        return None;
    }
    v.sort_by(f64::total_cmp);
    Some(v[v.len() / 2])
}

pub(super) fn colour(w: &World, d: &Colour) -> Result<Vec<Found>, String> {
    let r = w.raster(&d.raster).ok_or_else(|| format!("no {} raster here", d.raster))?;
    let (Some(rb), Some(gb), Some(bb)) = (r.band("red"), r.band("green"), r.band("blue")) else { return Err(format!("the {} raster has no red, green and blue bands", d.raster)) };
    let cv = w.cover.as_ref().ok_or("no aerial cover here")?;
    let ndvi = cv.layers.get("ndvi");
    use rayon::prelude::*;
    let xs: Vec<Option<usize>> = (0..cv.nx).map(|i| r.col_x(cv.x0 + (i as f64 + 0.5) * cv.cell)).collect();
    let mut m = Mask::empty(cv.nx, cv.ny, cv.x0, cv.y0, cv.cell);
    m.v.par_chunks_mut(cv.nx).enumerate().for_each(|(j, row)| {
        let Some(iy) = r.row_y(cv.y0 + (j as f64 + 0.5) * cv.cell) else { return };
        let base = j * cv.nx;
        for (i, dst) in row.iter_mut().enumerate() {
            let Some(ix) = xs[i] else { continue };
            let rr = r.get(rb, ix, iy) as f64;
            let g = r.get(gb, ix, iy) as f64;
            let b = r.get(bb, ix, iy) as f64;
            let bright = (rr + g + b) / 3.0;
            let sat = rr.max(g).max(b) - rr.min(g).min(b);
            let cyan = (g > rr + d.cyan[0] && bright > d.cyan[1] && sat > d.cyan[2]) || (g > rr + d.cyan_bright[0] && bright > d.cyan_bright[1]);
            let deep = b > rr + d.deep_cyan[0] && g > rr + d.deep_cyan[1] && sat > d.deep_cyan[2];
            let v = ndvi.map(|l| l[base + i] as f64).filter(|v| v.is_finite());
            let wet = v.is_none_or(|v| v < d.ndvi[0] || (deep && v < d.ndvi[1]));
            *dst = b > rr + d.blue_over_red && b + d.green_slack >= g && cyan && wet;
        }
    });
    let parts: Vec<Vec<P>> = m.parts().into_iter().map(|p| p.into_iter().map(|k| cv.centre(k % cv.nx, k / cv.nx)).collect()).collect();
    let cell = cv.cell;
    let lid = w.raster(&d.lidar);
    let dens = lid.and_then(|l| l.band(&d.density_band));
    let height = cv.layers.get("height");
    let houses: Vec<&geo::MultiPolygon> = w.bld.iter().filter(|b| b.b.class == d.house_class).map(|b| &b.poly).collect();
    let mut out = vec![];
    for p in parts {
        let Some(s) = shape(&p, cell) else { continue };
        if s.area < d.min_piece || s.fill < d.min_fill {
            continue;
        }
        let small = s.area >= d.small_area[0] && s.area < d.small_area[1] && 2.0 * s.hl < d.small_length && r.pixel_m() <= d.small_pixel;
        let pool = s.area >= d.area[0] && s.area <= d.area[1] && 2.0 * s.hw >= d.min_width;
        if !small && !pool {
            continue;
        }
        let outline = rect(&s);
        let mut attrs = BTreeMap::new();
        // the lidar's return density inside against the ring around
        if let (Some(l), Some(db)) = (lid, dens) {
            let ring = gx::minus(&geo::Buffer::buffer(&outline, d.ring), &outline);
            let inside = median(p.iter().filter_map(|q| l.at(db, *q)).map(|v| v as f64).collect());
            let around = median(sample(&ring, l.pixel_m()).into_iter().filter_map(|q| l.at(db, q)).map(|v| v as f64).collect());
            if let (Some(a), Some(b)) = (inside, around) {
                if b > 0.0 {
                    let ratio = a / b;
                    attrs.insert("lidar_density_ratio".into(), format!("{ratio:.2}"));
                    if ratio > d.max_density_ratio {
                        continue;
                    }
                }
            }
        }
        if let Some(h) = height.and_then(|hl| median(p.iter().filter_map(|q| cv_index(cv, *q).map(|k| hl[k] as f64)).collect())) {
            if h > d.above_ground[1] {
                continue;
            }
            if h > d.above_ground[0] {
                attrs.insert("above_ground".into(), "yes".into());
            }
        }
        // context
        let near_house = houses.iter().any(|h| geo::Distance::distance(&geo::Euclidean, *h, &geo::Point(s.c)) <= d.max_house_dist);
        let on_street = super::share_in(&outline, &w.net.carriage);
        let lot = w.lots.iter().find(|l| l.poly.contains(&geo::Point(s.c)));
        if !near_house || on_street > d.max_on_street || lot.is_some_and(|l| l.rec.dwelling == Some(false)) {
            continue;
        }
        let kind = if small && !pool { &d.small_kind } else { &d.kind };
        out.push(Found { kind: kind.clone(), outline, c: s.c, u: s.u, height: 0.0, attrs, source: d.raster.clone() });
    }
    Ok(out)
}

fn cv_index(cv: &observe::cover::Cover, p: P) -> Option<usize> {
    let (i, j) = (((p.x - cv.x0) / cv.cell).floor(), ((p.y - cv.y0) / cv.cell).floor());
    (i >= 0.0 && j >= 0.0 && (i as usize) < cv.nx && (j as usize) < cv.ny).then(|| j as usize * cv.nx + i as usize)
}

/// points on a grid of step `step` inside an area
fn sample(m: &geo::MultiPolygon, step: f64) -> Vec<P> {
    let Some(r) = geo::BoundingRect::bounding_rect(m) else { return vec![] };
    let (nx, ny) = (((r.width()) / step).ceil() as usize, ((r.height()) / step).ceil() as usize);
    (0..nx * ny).map(|k| P { x: r.min().x + ((k % nx) as f64 + 0.5) * step, y: r.min().y + ((k / nx) as f64 + 0.5) * step }).filter(|p| m.contains(&geo::Point(*p))).collect()
}

pub(super) fn class(w: &World, d: &Class) -> Result<Vec<Found>, String> {
    let cv = w.cover.as_ref().ok_or("no aerial cover here")?;
    let (parts, cell) = if d.layer == "aerial_cover" {
        let id = cv.names.iter().position(|c| *c == d.class).ok_or_else(|| format!("class {} is not among the aerial_cover classes", d.class))? as u8;
        pieces(w, &|k, _| cv.class[k] == id).ok_or("no aerial cover here")?
    } else {
        let l = cv.layers.get(&d.layer).ok_or_else(|| format!("no {} layer in the aerial cover here (no {} raster)", d.layer, d.layer))?;
        let id = d.classes.iter().position(|c| *c == d.class).ok_or_else(|| format!("class {} is not among the layer's classes", d.class))? as f32;
        pieces(w, &|k, _| l[k] == id).ok_or("no aerial cover here")?
    };
    let parks: Vec<&geo::MultiPolygon> = w.facts.get(&d.parking_facts).iter().filter_map(|c| c.area()).collect();
    let mut out = vec![];
    for p in parts {
        let Some(s): Option<Shape> = shape(&p, cell) else { continue };
        let (len, wid) = (2.0 * s.hl, 2.0 * s.hw);
        if len < d.length[0] || len > d.length[1] || wid < d.width[0] || wid > d.width[1] || s.fill < d.min_fill {
            continue;
        }
        let pt = geo::Point(s.c);
        if d.off_carriageway && w.net.carriage.intersects(&pt) && !parks.iter().any(|a| a.contains(&pt)) {
            continue;
        }
        if d.dwelling_only && !w.lots.iter().any(|l| (l.rec.dwelling == Some(true) || l.house.is_some()) && l.poly.contains(&pt)) {
            continue;
        }
        let mut attrs = BTreeMap::new();
        attrs.insert("seen_in".into(), d.layer.clone());
        out.push(Found { kind: d.kind.clone(), outline: rect(&s), c: s.c, u: s.u, height: d.height, attrs, source: d.layer.clone() });
    }
    Ok(out)
}
