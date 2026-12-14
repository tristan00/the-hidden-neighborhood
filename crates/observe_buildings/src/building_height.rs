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
}

/// the height raster measured in, with its bands
pub struct Height {
    pub r: Raster,
    /// height band
    pub hb: usize,
    /// vegetation band and the share marking crowns (lidar only)
    pub vb: Option<(usize, f64)>,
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
        let src = format!("{}.{}{}", f.raster, f.band, if vb.is_some() { "" } else { " (no vegetation band: crowns over roofs count as roof)" });
        return Ok(Height { r: r.clone(), hb, vb, name: f.raster.clone(), src });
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
    w.ledger.param("building_height.raster", json!(h.src), true, 1);
    let (mut measured, mut conflicts, mut small) = (0, 0, 0);
    for b in w.bld.iter_mut() {
        let Some((top, median)) = top_of(&h, &b.poly, &d) else { continue };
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

/// the top, and whether it is a small building's median (see the module note)
fn top_of(h: &Height, poly: &geo::MultiPolygon, d: &Def) -> Option<(f64, bool)> {
    let inner = geo::Buffer::buffer(poly, -d.inset);
    let bb = geo::BoundingRect::bounding_rect(&inner)?;
    let mut hs: Vec<f64> = vec![];
    let mut y = bb.min().y + d.sample / 2.0;
    while y < bb.max().y {
        let mut x = bb.min().x + d.sample / 2.0;
        while x < bb.max().x {
            let p = P { x, y };
            if geo::Contains::contains(&inner, &geo::Point(p)) {
                if let Some(z) = h.r.at(h.hb, p).filter(|z| z.is_finite()) {
                    let crown = h.vb.map(|(vb, min)| h.r.at(vb, p).is_none_or(|v| v as f64 >= min));
                    if crown != Some(true) {
                        hs.push(z as f64);
                    }
                }
            }
            x += d.sample;
        }
        y += d.sample;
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
