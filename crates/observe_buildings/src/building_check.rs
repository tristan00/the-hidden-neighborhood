//! Footprints the current imagery contradicts: a footprint whose ground the newest imagery shows as
//! open (paved, vegetation, bare) and almost never as roof is a stale record (a demolished
//! building, or one never built) and is left out; each one is logged. Footprints under tree crowns
//! are kept: a crown hides a roof, it does not contradict it. Where a height raster (lidar) covers
//! the place, a footprint it shows standing is kept whatever the cover says: a height is measured,
//! a roof colour is classified.

use observe::world::World;
use anyhow::Result;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    roof: String,
    open: Vec<String>,
    /// contradicted: roof share below this ...
    max_roof: f64,
    /// ... and open share above this
    min_open: f64,
    /// footprints with fewer cover cells than this are not judged
    min_cells: usize,
    #[serde(default)]
    height: Option<Height>,
}

/// a footprint stands when this share of it is at least `min` high in the raster
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Height {
    raster: String,
    band: String,
    min: f64,
    share: f64,
    /// sample spacing over the footprint (m)
    sample: f64,
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("building_check")?;
    let Some(cov) = w.cover.clone() else {
        w.ledger.gap("footprint check against imagery", "no aerial cover here");
        return Ok(());
    };
    let height = d.height.as_ref().and_then(|h| w.raster(&h.raster).and_then(|r| r.band(&h.band).map(|b| (h, r.clone(), b))));
    // share of the footprint the height raster shows standing
    let standing = |poly: &geo::MultiPolygon| -> Option<f64> {
        let (h, r, b) = height.as_ref()?;
        let bb = geo::BoundingRect::bounding_rect(poly)?;
        let (mut n, mut up) = (0usize, 0usize);
        let mut y = bb.min().y + h.sample / 2.0;
        while y < bb.max().y {
            let mut x = bb.min().x + h.sample / 2.0;
            while x < bb.max().x {
                let p = map::gx::P { x, y };
                if geo::Contains::contains(poly, &geo::Point(p)) {
                    if let Some(v) = r.at(*b, p) {
                        n += 1;
                        up += (v as f64 >= h.min) as usize;
                    }
                }
                x += h.sample;
            }
            y += h.sample;
        }
        (n > 0).then(|| up as f64 / n as f64)
    };
    let mut keep = vec![];
    let (mut dropped, mut upheld) = (0, 0);
    for b in std::mem::take(&mut w.bld) {
        let (sh, n) = cov.shares(&b.poly);
        let roof = sh.get(&d.roof).copied().unwrap_or(0.0);
        let open: f64 = d.open.iter().map(|k| sh.get(k).copied().unwrap_or(0.0)).sum();
        if n >= d.min_cells && roof < d.max_roof && open > d.min_open {
            if let (Some(sh), Some((h, _, _))) = (standing(&b.poly), height.as_ref()) {
                if sh >= h.share {
                    upheld += 1;
                    keep.push(b);
                    continue;
                }
            }
            w.ledger.conflicts.push(format!("building {} left out: the imagery shows {:.0}% open ground and {:.0}% roof on its footprint", b.claim.key(), open * 100.0, roof * 100.0));
            dropped += 1;
            continue;
        }
        keep.push(b);
    }
    w.ledger.observe("footprints left out because the current imagery shows open ground", dropped);
    w.ledger.observe("footprints the cover reads as open ground, kept because the lidar shows them standing", upheld);
    w.bld = keep;
    Ok(())
}
