//! Roof shapes measured in the lidar. Where no source states a footprint's roof shape, each roof
//! cell inside it (pulled in from the walls, crown cells left out) gets a slope and a facing from the
//! heights around it. A roof mostly of level cells is flat. A roof mostly of pitched cells is
//! gabled when nearly all of them face across one axis of the footprint (the ridge runs along the
//! other), and hipped when a real share also faces the ends. The pitch is the median slope of the
//! pitched cells. The shape, ridge bearing and roof height go on the footprint's claim as measured
//! values; the roof concept reads them as it reads stated ones.

use crate::core::gx::{self, P};
use crate::core::world::World;
use anyhow::Result;
use serde::Deserialize;
use serde_json::json;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    raster: String,
    height_band: String,
    /// share of returns from multi-return pulses: crowns have many, a roof few
    veg_band: String,
    veg_min: f64,
    /// samples this far (m) inside the walls, this far apart; the slope is read over this distance
    /// each side of a sample
    inset: f64,
    sample: f64,
    slope_reach: f64,
    min_samples: usize,
    /// pitched cells slope within this range (degrees); below it a cell is level, above it a wall,
    /// an edge or a crown
    pitch: [f64; 2],
    /// a roof is flat, or pitched, when that share of its cells (level and pitched together) is so
    decide_share: f64,
    /// a pitched roof is gabled when at most this share of its pitched cells faces the ends
    gable_share: f64,
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("roof_lidar")?;
    let Some(r) = w.raster(&d.raster).cloned() else {
        w.ledger.gap("roof shapes from lidar", format!("no {} raster here", d.raster));
        return Ok(());
    };
    let (Some(hb), Some(vb)) = (r.band(&d.height_band), r.band(&d.veg_band)) else {
        w.ledger.gap("roof shapes from lidar", format!("{} has no {} and {} bands", d.raster, d.height_band, d.veg_band));
        return Ok(());
    };
    let (lo, hi) = (d.pitch[0].to_radians().tan(), d.pitch[1].to_radians().tan());
    let roof_at = |p: P| match (r.at(hb, p), r.at(vb, p)) {
        (Some(h), Some(v)) if (v as f64) < d.veg_min => Some(h as f64),
        _ => None,
    };
    let mut counts: std::collections::BTreeMap<&str, usize> = Default::default();
    for b in w.bld.iter_mut() {
        if b.claim.s("roof_shape").is_some() {
            continue;
        }
        let Some((_, axis, hl, hs)) = gx::obb(&b.poly) else { continue };
        let inner = geo::Buffer::buffer(&b.poly, -d.inset);
        let Some(bb) = geo::BoundingRect::bounding_rect(&inner) else { continue };
        // per cell: (slope as rise over run, facing the ends)
        let (mut level, mut pitched) = (0usize, vec![]);
        let mut y = bb.min().y + d.sample / 2.0;
        while y < bb.max().y {
            let mut x = bb.min().x + d.sample / 2.0;
            while x < bb.max().x {
                let p = P { x, y };
                x += d.sample;
                if !geo::Contains::contains(&inner, &geo::Point(p)) || roof_at(p).is_none() {
                    continue;
                }
                let k = d.slope_reach;
                let (Some(e), Some(wv), Some(n), Some(s)) = (roof_at(P { x: p.x + k, y: p.y }), roof_at(P { x: p.x - k, y: p.y }), roof_at(P { x: p.x, y: p.y + k }), roof_at(P { x: p.x, y: p.y - k })) else { continue };
                let g = P { x: (e - wv) / (2.0 * k), y: (n - s) / (2.0 * k) };
                let slope = gx::len(g);
                if slope < lo {
                    level += 1;
                } else if slope <= hi {
                    pitched.push((slope, gx::dot(gx::mul(g, 1.0 / slope), axis).abs() > std::f64::consts::FRAC_1_SQRT_2));
                }
            }
            y += d.sample;
        }
        let told = level + pitched.len();
        if told < d.min_samples {
            continue;
        }
        let (s, rise, dir) = if level as f64 >= d.decide_share * told as f64 {
            ("flat", 0.0, axis)
        } else if pitched.len() as f64 >= d.decide_share * told as f64 {
            let mut sl: Vec<f64> = pitched.iter().map(|x| x.0).collect();
            sl.sort_by(|a, b| a.total_cmp(b));
            let rate = sl[sl.len() / 2];
            let ends = pitched.iter().filter(|x| x.1).count() as f64 / pitched.len() as f64;
            if ends <= d.gable_share {
                ("gabled", rate * hs, axis)
            } else if ends >= 1.0 - d.gable_share {
                ("gabled", rate * hl, gx::perp(axis))
            } else {
                ("hipped", rate * hs, axis)
            }
        } else {
            *counts.entry("not told (level and pitched cells mixed)").or_default() += 1;
            continue;
        };
        *counts.entry(s).or_default() += 1;
        b.claim.attrs.insert("roof_shape".into(), json!(s));
        b.claim.attrs.insert("roof_height".into(), json!(rise));
        b.claim.attrs.insert("roof_direction".into(), json!(dir.x.atan2(dir.y).to_degrees().rem_euclid(360.0)));
    }
    for (k, v) in counts {
        w.ledger.observe(&format!("roof shapes measured in the lidar: {k}"), v);
    }
    Ok(())
}
