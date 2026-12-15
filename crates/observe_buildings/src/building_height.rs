//! Building heights measured in a height raster: the top of a footprint is a high quantile of the
//! heights inside it, pulled in from the walls and, where the raster has a vegetation band (lidar),
//! with crown cells left out (a branch over a roof is not the roof). The raster is the first of an
//! ordered list the place has (lidar, then a published surface-minus-terrain model); the ledger
//! names it. A measured top replaces a stated or guessed one; a stated one that differs by more than
//! `conflict_m` is logged. A small building whose top quantile stands well above its median (a
//! branch or a chimney over a shed's flat top) takes the median. The roof concept then takes its own height off the top.

use map::gx::P;
use map::raster::Raster;
use observe::world::World;
use anyhow::Result;
use serde::Deserialize;
use serde_json::json;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct From {
    pub raster: String,
    /// height above ground
    pub band: String,
    /// share of returns from multi-return pulses: crowns have many, a roof few (lidar only)
    #[serde(default)]
    pub veg_band: Option<String>,
    #[serde(default)]
    pub veg_min: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    /// height rasters, first present used
    pub from: Vec<From>,
    /// samples this far (m) inside the walls
    inset: f64,
    sample: f64,
    /// the top is this quantile of the samples (chimneys and antennas above it)
    quantile: f64,
    /// a footprint is measured with at least this many roof samples ...
    min_samples: usize,
    /// ... most of them standing at least this high (m): a crown-hidden or gone one is not measured
    min_height: f64,
    standing_share: f64,
    /// a stated height this far (m) from the measured one is logged
    pub conflict_m: f64,
    /// footprints under this area (m2) whose top quantile stands more than `small_drop` (m) over
    /// their median take the median
    small_area: f64,
    small_drop: f64,
    /// standalone unstated footprints under `tiny_area` (m2) cannot plausibly measure taller than
    /// `tiny_max_height` (m) — a canopy-buried shed keeps its class default instead of a tree height
    #[serde(default = "default_tiny_area")]
    tiny_area: f64,
    #[serde(default = "default_tiny_max_height")]
    tiny_max_height: f64,
    /// when the height raster lacks a vegetation band (e.g. DEM), exclude cells where aerial cover
    /// shows these classes, where `canopy_raster.canopy_band` is at least `canopy_min` (m), or
    /// where the 3x3 local plane-fit RMS exceeds `dem_max_rough` (m)
    #[serde(default)]
    cover_veg_classes: Vec<String>,
    #[serde(default)]
    canopy_raster: String,
    #[serde(default)]
    canopy_band: String,
    #[serde(default)]
    canopy_min: f64,
    #[serde(default)]
    dem_max_rough: f64,
    #[serde(default)]
    dem_min_planar_share: f64,
}

fn default_tiny_area() -> f64 {
    25.0
}
fn default_tiny_max_height() -> f64 {
    5.0
}

/// the height raster measured in, with its bands
pub struct Height {
    pub r: Raster,
    /// height band
    pub hb: usize,
    /// vegetation band and the share marking crowns (lidar only)
    pub vb: Option<(usize, f64)>,
    /// aerial cover used to mask overhanging crowns when `vb` is absent (DEM)
    pub cover: Option<observe::cover::Cover>,
    /// canopy height raster (covers the full fetch margin too) when `vb` is absent
    pub canopy: Option<(Raster, usize)>,
    /// the raster's name
    pub name: String,
    /// raster.band, and whether crowns are left out, for the ledger
    pub src: String,
}

/// the first raster of the definition's list that the place has with the bands named; Err says
/// why there is none (none of them here, or each one present lacks a band)
pub fn height_raster(w: &World, d: &Def) -> std::result::Result<Height, String> {
    let mut lacking = vec![];
    for f in &d.from {
        let Some(r) = w.raster(&f.raster) else { continue };
        let vb = match &f.veg_band {
            Some(v) => match r.band(v) {
                Some(b) => Some((b, f.veg_min)),
                None => {
                    lacking.push(format!("{} has no {v} band", f.raster));
                    continue;
                }
            },
            None => None,
        };
        let Some(hb) = r.band(&f.band) else {
            lacking.push(format!("{} has no {} band", f.raster, f.band));
            continue;
        };
        let cover = w.cover.clone();
        let canopy = if !d.canopy_raster.is_empty() {
            w.raster(&d.canopy_raster).and_then(|cr| cr.band(&d.canopy_band).map(|cb| (cr.clone(), cb)))
        } else {
            None
        };
        let src = format!(
            "{}.{}{}",
            f.raster,
            f.band,
            if vb.is_some() {
                ""
            } else if cover.is_some() || canopy.is_some() || d.dem_max_rough > 0.0 {
                " (crowns excluded by cover/canopy/planarity)"
            } else {
                " (no vegetation band: crowns over roofs count as roof)"
            }
        );
        return Ok(Height { r: r.clone(), hb, vb, cover, canopy, name: f.raster.clone(), src });
    }
    let names: Vec<&str> = d.from.iter().map(|f| f.raster.as_str()).collect();
    Err(if lacking.is_empty() { format!("none of the rasters {names:?} here") } else { lacking.join("; ") })
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("building_height")?;
    let h = match height_raster(w, &d) {
        Ok(h) => h,
        Err(why) => {
            w.ledger.gap("building heights measured", why);
            return Ok(());
        }
    };
    use rayon::prelude::*;
    w.ledger.param("building_height.raster", json!(h.src), true, 1);
    let tops: Vec<Option<(f64, bool)>> = w.bld.par_iter().map(|b| top_of(&h, &b.poly, &d)).collect();
    let (mut measured, mut conflicts, mut small) = (0, 0, 0);
    for (b, got) in w.bld.iter_mut().zip(tops) {
        let Some((top, median)) = got else { continue };
        let area = geo::Area::unsigned_area(&b.poly);
        let unstated = b.claim.f("height").is_none() && b.claim.f("levels").is_none();
        let tall_kind = matches!(b.b.kind.as_str(), "tower" | "chimney" | "silo" | "water_tower" | "bunker" | "lighthouse" | "minaret" | "bell_tower" | "spire");
        if unstated && !tall_kind && area < d.tiny_area && top > d.tiny_max_height {
            continue;
        }
        small += usize::from(median);
        if let Some(stated) = b.claim.f("height") {
            if (stated - top).abs() > d.conflict_m {
                w.ledger.conflicts.push(format!("building {}: height {:.1} m stated, {:.1} m measured in {} (measured kept)", b.claim.key(), stated, top, h.name));
                conflicts += 1;
            }
        }
        b.claim.attrs.insert("height".into(), json!(top));
        b.b.eave = b.b.base + top;
        b.b.ridge = b.b.eave;
        b.b.inferred.retain(|x| x != "height");
        measured += 1;
    }
    w.ledger.observe(&format!("building heights measured in {}", h.src), measured);
    w.ledger.observe(&format!("stated building heights {} disagrees with", h.name), conflicts);
    w.ledger.observe("small buildings topped at their median (a crown or chimney over the top)", small);
    Ok(())
}

/// the top of an outline in the height raster: a high quantile of the roof samples inside it, crown
/// cells left out where the raster tells them; none when too few samples stand
pub fn top_in(h: &Height, poly: &geo::MultiPolygon, d: &Def) -> Option<f64> {
    top_of(h, poly, d).map(|(t, _)| t)
}

/// RMS residual (m) of the least-squares plane fitted to the 3x3 raster cells around `p`
fn plane_roughness(r: &Raster, b: usize, p: P) -> Option<f64> {
    let (fx, fy) = r.px(p);
    let (cx, cy) = (fx.floor() as isize, fy.floor() as isize);
    if cx < 1 || cy < 1 || (cx + 1) as usize >= r.w || (cy + 1) as usize >= r.h {
        return None;
    }
    let mut g = [[0.0f64; 3]; 3];
    let mut sum = 0.0;
    for dy in 0..3 {
        for dx in 0..3 {
            let v = r.get(b, (cx + dx as isize - 1) as usize, (cy + dy as isize - 1) as usize) as f64;
            if !v.is_finite() {
                return None;
            }
            g[dy][dx] = v;
            sum += v;
        }
    }
    let mean = sum / 9.0;
    let ax = (g[0][2] + g[1][2] + g[2][2] - g[0][0] - g[1][0] - g[2][0]) / 6.0;
    let ay = (g[2][0] + g[2][1] + g[2][2] - g[0][0] - g[0][1] - g[0][2]) / 6.0;
    let mut err2 = 0.0;
    for dy in 0..3 {
        for dx in 0..3 {
            let pred = mean + ax * (dx as f64 - 1.0) + ay * (dy as f64 - 1.0);
            let e = g[dy][dx] - pred;
            err2 += e * e;
        }
    }
    Some((err2 / 9.0).sqrt())
}

fn is_crown(h: &Height, p: P, d: &Def, small: bool) -> bool {
    if let Some((vb, min)) = h.vb {
        if h.r.at(vb, p).is_none_or(|v| v as f64 >= min) {
            return true;
        }
        if !small {
            return false;
        }
    }
    if h.cover.as_ref().is_some_and(|cov| cov.at(p).is_some_and(|c| d.cover_veg_classes.iter().any(|v| v == c))) {
        return true;
    }
    if h.canopy.as_ref().is_some_and(|(cr, cb)| cr.at(*cb, p).is_some_and(|v| v as f64 >= d.canopy_min)) {
        return true;
    }
    false
}

/// the top, and whether it is a small building's median (see the module note)
fn top_of(h: &Height, poly: &geo::MultiPolygon, d: &Def) -> Option<(f64, bool)> {
    let area = geo::Area::unsigned_area(poly);
    let small = area < d.small_area;
    let inner = geo::Buffer::buffer(poly, -d.inset);
    let bb = geo::BoundingRect::bounding_rect(&inner)?;
    let check_planar = (h.vb.is_none() || small) && d.dem_max_rough > 0.0;
    let mut hs: Vec<f64> = vec![];
    let (mut non_crown_standing, mut planar_standing) = (0usize, 0usize);
    let mut y = bb.min().y + d.sample / 2.0;
    while y < bb.max().y {
        let iy = h.r.row_y(y);
        let mut x = bb.min().x + d.sample / 2.0;
        while x < bb.max().x {
            let p = P { x, y };
            if geo::Contains::contains(&inner, &geo::Point(p)) {
                if let (Some(iy), Some(ix)) = (iy, h.r.col_x(x)) {
                    let z = h.r.get(h.hb, ix, iy);
                    if z.is_finite() {
                        let crown = match h.vb {
                            Some((vb, min)) if !small => h.r.get(vb, ix, iy) as f64 >= min,
                            _ => is_crown(h, p, d, small),
                        };
                        if !crown {
                            let z = z as f64;
                            if check_planar {
                                let standing = z >= d.min_height;
                                non_crown_standing += usize::from(standing);
                                if plane_roughness(&h.r, h.hb, p).is_some_and(|r| r > d.dem_max_rough) {
                                    x += d.sample;
                                    continue;
                                }
                                planar_standing += usize::from(standing);
                            }
                            hs.push(z);
                        }
                    }
                }
            }
            x += d.sample;
        }
        y += d.sample;
    }
    if check_planar && non_crown_standing > 0 && (planar_standing as f64) < d.dem_min_planar_share * non_crown_standing as f64 {
        return None;
    }
    if hs.len() < d.min_samples || (hs.iter().filter(|z| **z >= d.min_height).count() as f64) < d.standing_share * hs.len() as f64 {
        return None;
    }
    hs.sort_by(|a, b| a.total_cmp(b));
    let top = hs[((hs.len() - 1) as f64 * d.quantile).round() as usize];
    let median = hs[hs.len() / 2];
    // a small building's high quantile well above its median is a crown or a chimney over a flat
    // top: the median is the top
    if geo::Area::unsigned_area(poly) < d.small_area && top - median > d.small_drop {
        return Some((median, true));
    }
    Some((top, false))
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::gx;
    use map::raster::Band;

    fn test_def() -> Def {
        serde_json::from_value(json!({
            "from": [{"raster": "dem", "band": "height"}],
            "inset": 0.5,
            "sample": 0.5,
            "quantile": 0.9,
            "min_samples": 8,
            "min_height": 2.0,
            "standing_share": 0.5,
            "conflict_m": 2.0,
            "small_area": 40.0,
            "small_drop": 1.5,
            "cover_veg_classes": ["tree", "vegetation"],
            "canopy_raster": "canopy",
            "canopy_band": "height",
            "canopy_min": 2.5,
            "dem_max_rough": 0.35,
            "dem_min_planar_share": 0.5
        }))
        .unwrap()
    }

    fn make_dem(w: usize, h: usize, cell: f64, vals: Vec<f32>) -> Height {
        let proj = map::proj::Proj::new(0.0, 0.0);
        let half_w = w as f64 * cell * 0.5;
        let half_h = h as f64 * cell * 0.5;
        let (slat, wlon) = proj.inv(P { x: -half_w, y: -half_h });
        let (nlat, elon) = proj.inv(P { x: half_w, y: half_h });
        let (wm, sm) = map::proj::merc(slat, wlon);
        let (em, nm) = map::proj::merc(nlat, elon);
        let r = Raster {
            source: "dem".into(),
            bands: vec!["height".into()],
            w,
            h,
            data: vec![Band::F32(vals)],
            merc: [wm, sm, em, nm],
            proj,
            shift: P { x: 0.0, y: 0.0 },
        };
        Height { r, hb: 0, vb: None, cover: None, canopy: None, name: "dem".into(), src: "dem.height".into() }
    }

    fn box_poly(half: f64) -> geo::MultiPolygon {
        gx::mp(gx::poly(vec![
            P { x: -half, y: -half },
            P { x: half, y: -half },
            P { x: half, y: half },
            P { x: -half, y: half },
            P { x: -half, y: -half },
        ]))
    }

    #[test]
    fn dem_pitched_roof_measures_ridge_and_rejects_rough_tree_overhang() {
        map::defs::init(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let d = test_def();
        let (w, h, cell) = (40, 40, 0.5);
        // 10m x 10m gabled roof: eave 5.0 m at |x|=5, ridge 8.0 m at x=0
        let mut vals = vec![0.0f32; w * h];
        for j in 0..h {
            for i in 0..w {
                let x = -10.0 + (i as f64 + 0.5) * cell;
                let y = -10.0 + (j as f64 + 0.5) * cell;
                if x.abs() <= 5.0 && y.abs() <= 5.0 {
                    vals[j * w + i] = (8.0 - 0.6 * x.abs()) as f32;
                }
            }
        }
        let poly = box_poly(5.0);
        let (top_clean, _) = top_of(&make_dem(w, h, cell, vals.clone()), &poly, &d).unwrap();
        assert!((top_clean - 8.0).abs() < 0.5, "clean gabled roof should measure near 8.0 m, got {top_clean}");

        // Add a rough 20 m tree crown overhanging one corner (x > 2.5, y > 2.5)
        for j in 0..h {
            for i in 0..w {
                let x = -10.0 + (i as f64 + 0.5) * cell;
                let y = -10.0 + (j as f64 + 0.5) * cell;
                if x > 2.5 && x <= 5.0 && y > 2.5 && y <= 5.0 {
                    vals[j * w + i] = if (i + j) % 2 == 0 { 22.0 } else { 14.0 };
                }
            }
        }
        let (top_overhung, _) = top_of(&make_dem(w, h, cell, vals.clone()), &poly, &d).unwrap();
        assert!(top_overhung < 9.0 && top_overhung > 6.5, "rough tree overhang should be excluded, got {top_overhung}");

        // Bury most of the footprint under a rough 20 m tree canopy: must leave footprint unmeasured
        for j in 0..h {
            for i in 0..w {
                let x = -10.0 + (i as f64 + 0.5) * cell;
                let y = -10.0 + (j as f64 + 0.5) * cell;
                if x.abs() <= 5.0 && y.abs() <= 5.0 && y > -2.0 {
                    vals[j * w + i] = if (i + j) % 2 == 0 { 21.0 } else { 12.0 };
                }
            }
        }
        assert!(top_of(&make_dem(w, h, cell, vals), &poly, &d).is_none(), "crown-buried roof should not be measured from canopy");
    }
}
