use map::claims::matches;
use map::raster::{Band, Raster};
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Regime {
    pub(crate) name: String,
    why: String,
    #[serde(default)]
    withhold_rasters: String,
    #[serde(default)]
    withhold_sources: String,
    #[serde(default)]
    keep_sources: String,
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
mod tests {
    use super::*;
    use map::claims::{Claim, Geom};
    use map::gx::P;
    use map::proj::Proj;
    use std::collections::BTreeMap;

    #[test]
    fn no_ml_and_no_street_photos_regimes_withhold_expected_inputs() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let d: crate::heldout::Def = map::defs::load("verify").unwrap();
        let no_ml = d.regime.iter().find(|r| r.name == "no_ml").expect("no_ml regime");
        let no_photos = d.regime.iter().find(|r| r.name == "no_street_photos").expect("no_street_photos regime");

        let proj = Proj::new(0.0, 0.0);
        let mk_raster = |src: &str| Raster {
            source: src.into(),
            bands: vec!["class".into()],
            w: 1,
            h: 1,
            data: vec![Band::U8(vec![0])],
            merc: [-1.0, -1.0, 1.0, 1.0],
            proj,
            shift: P { x: 0.0, y: 0.0 },
        };
        let mk_claim = |src: &str, kind: &str| Claim {
            source: src.into(),
            unit: src.into(),
            fid: "1".into(),
            kind: kind.into(),
            geom: Geom::Point(P { x: 0.0, y: 0.0 }),
            attrs: BTreeMap::new(),
            priority: 0,
            attrs_only: false,
        };
        let base = sources::Fetched {
            facts: vec![mk_claim("osm", "building"), mk_claim("street_read", "facade")],
            evidence: vec![mk_claim("street_photos", "street_photo_raw"), mk_claim("street_read", "street_photo")],
            rasters: vec![mk_raster("ortho"), mk_raster("seg_ortho"), mk_raster("land_cover_flair"), mk_raster("owl_ortho")],
            attribution: vec![],
            complete: BTreeMap::new(),
            authority: BTreeMap::new(),
            ml_stats: BTreeMap::new(),
        };

        let mut f_ml = base.clone();
        no_ml.apply(&mut f_ml);
        assert_eq!(f_ml.rasters.iter().map(|r| r.source.as_str()).collect::<Vec<_>>(), vec!["ortho"]);
        assert!(f_ml.facts.iter().all(|c| c.source != "street_read"));
        assert!(f_ml.evidence.iter().all(|c| c.source != "street_read"));

        let mut f_ph = base;
        no_photos.apply(&mut f_ph);
        assert_eq!(f_ph.rasters.len(), 4);
        assert_eq!(f_ph.facts.iter().map(|c| c.source.as_str()).collect::<Vec<_>>(), vec!["osm"]);
        assert!(f_ph.evidence.is_empty());
    }
}
