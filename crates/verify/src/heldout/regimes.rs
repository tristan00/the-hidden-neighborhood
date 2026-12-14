//! Data regimes (EVL-083): the same holdouts run with whole source families withheld or imagery
//! coarsened, to show how a place without fine imagery or lidar degrades (most development sites
//! lack them). A regime changes what every build of the run receives, the map with every source
//! included; its numbers are reported under its name and never choose a builder value.

use map::claims::matches;
use map::raster::{Band, Raster};
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Regime {
    pub(crate) name: String,
    /// what the regime stands for, and where its values come from
    why: String,
    /// rasters withheld (their names, a pattern)
    #[serde(default)]
    withhold_rasters: String,
    /// claim sources withheld (facts and evidence)
    #[serde(default)]
    withhold_sources: String,
    /// when given, only claims from these sources are kept
    #[serde(default)]
    keep_sources: String,
    /// rasters coarsened to `pixel_m` (their names, a pattern)
    #[serde(default)]
    coarsen: String,
    pixel_m: Option<f64>,
}

impl Regime {
    pub(crate) fn apply(&self, f: &mut sources::Fetched) -> Value {
        let gone = |s: &str| (!self.withhold_sources.is_empty() && matches(Some(s), &self.withhold_sources)) || (!self.keep_sources.is_empty() && !matches(Some(s), &self.keep_sources));
        let mut withheld: Vec<String> = f.facts.iter().chain(&f.evidence).filter(|c| gone(&c.source)).map(|c| c.source.clone()).collect();
        withheld.sort();
        withheld.dedup();
        f.facts.retain(|c| !gone(&c.source));
        f.evidence.retain(|c| !gone(&c.source));
        let mut rasters = vec![];
        f.rasters.retain(|r| {
            let out = !self.withhold_rasters.is_empty() && matches(Some(&r.source), &self.withhold_rasters);
            if out {
                rasters.push(r.source.clone());
            }
            !out
        });
        let mut coarse = vec![];
        if let (false, Some(px)) = (self.coarsen.is_empty(), self.pixel_m) {
            for r in f.rasters.iter_mut().filter(|r| matches(Some(&r.source), &self.coarsen)) {
                let before = r.pixel_m();
                if let Some(c) = coarsen(r, px) {
                    coarse.push(format!("{}: {:.2} -> {:.2} m/px", r.source, before, c.pixel_m()));
                    *r = c;
                }
            }
        }
        json!({"name": self.name, "why": self.why, "sources_withheld": withheld, "rasters_withheld": rasters, "coarsened": coarse})
    }
}

/// the raster block-averaged to about `px` m per pixel (None when it is already that coarse); the
/// extent shrinks to whole blocks
pub(crate) fn coarsen(r: &Raster, px: f64) -> Option<Raster> {
    let k = (px / r.pixel_m()).round() as usize;
    if k <= 1 {
        return None;
    }
    let (w, h) = (r.w / k, r.h / k);
    if w == 0 || h == 0 {
        return None;
    }
    let mean = |b: &Band, x: usize, y: usize| -> f32 {
        let (mut s, mut n) = (0.0f64, 0usize);
        for j in y * k..(y + 1) * k {
            for i in x * k..(x + 1) * k {
                let v = b.get(j * r.w + i);
                if !v.is_nan() {
                    s += v as f64;
                    n += 1;
                }
            }
        }
        if n == 0 {
            f32::NAN
        } else {
            (s / n as f64) as f32
        }
    };
    let data = r
        .data
        .iter()
        .map(|b| {
            let v = (0..w * h).map(|i| mean(b, i % w, i / w));
            match b {
                Band::U8(_) => Band::U8(v.map(|x| x.round() as u8).collect()),
                Band::F32(_) => Band::F32(v.collect()),
            }
        })
        .collect();
    let [x0, y0, x1, y1] = r.merc;
    let east = x0 + (x1 - x0) * (w * k) as f64 / r.w as f64;
    let south = y1 - (y1 - y0) * (h * k) as f64 / r.h as f64;
    Some(Raster { w, h, data, merc: [x0, south, east, y1], ..r.clone() })
}

#[cfg(test)]
mod t {
    use super::*;

    #[test]
    fn coarsening_averages_whole_blocks() {
        map::defs::init(&map::defs::test_root());
        let proj = map::proj::Proj::new(0.0, 0.0);
        let r = Raster { source: "ortho".into(), bands: vec!["v".into()], w: 4, h: 4, data: vec![Band::F32((0..16).map(|i| i as f32).collect())], merc: [0.0, 0.0, 4.0, 4.0], proj, shift: map::gx::P { x: 0.0, y: 0.0 } };
        let c = coarsen(&r, r.pixel_m() * 2.0).expect("coarser");
        assert_eq!((c.w, c.h), (2, 2));
        // the top-left block holds 0, 1, 4, 5
        assert_eq!(c.data[0].get(0), 2.5);
        assert_eq!(c.data[0].get(3), 12.5);
        assert!(coarsen(&r, r.pixel_m()).is_none());
    }
}
