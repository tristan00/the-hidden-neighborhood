use map::gx::{self, P};
use map::raster::Raster;
use observe::world::World;
use serde::Deserialize;

fn default_max_pixel_m() -> f64 {
    0.35
}

fn default_min_diff() -> f64 {
    5.0
}

#[derive(Deserialize)]
pub struct Def {
    image: String,
    inset: f64,
    min_ratio: f64,
    min_pixels: usize,
    #[serde(default = "default_min_diff")]
    min_diff: f64,
    #[serde(default = "default_max_pixel_m")]
    max_pixel_m: f64,
    ridged: String,
}

pub struct Rule {
    img: Raster,
    bands: [usize; 3],
    inset: f64,
    min_ratio: f64,
    min_pixels: usize,
    min_diff: f64,
}

impl Rule {
    fn split(&self, poly: &geo::MultiPolygon, c: P, u: P) -> Option<f64> {
        let inner = geo::Buffer::buffer(poly, -self.inset);
        let n = gx::perp(u);
        let (mut a, mut b) = (vec![], vec![]);
        for p in crate::roof_lidar::sample::grid(&inner, self.img.pixel_m()) {
            let v: Option<Vec<f32>> = self.bands.iter().map(|&k| self.img.at(k, p)).collect();
            let Some(v) = v else { continue };
            let l = v.iter().map(|x| *x as f64).sum::<f64>() / v.len() as f64;
            if gx::dot(gx::sub(p, c), n) >= 0.0 { a.push(l) } else { b.push(l) }
        }
        if a.len() < self.min_pixels || b.len() < self.min_pixels {
            return None;
        }
        Some((map::median(&mut a)? - map::median(&mut b)?).abs())
    }
    pub fn axis(&self, poly: &geo::MultiPolygon) -> Option<P> {
        let (c, long, _, _) = gx::obb(poly)?;
        let short = gx::perp(long);
        let (dl, ds) = (self.split(poly, c, long)?, self.split(poly, c, short)?);
        if dl >= self.min_diff && dl >= self.min_ratio * ds {
            Some(long)
        } else if ds >= self.min_diff && ds >= self.min_ratio * dl {
            Some(short)
        } else {
            None
        }
    }
    pub fn learn(w: &mut World, d: &super::roof::Def) -> Option<Rule> {
        let a = &d.aerial;
        let Some(img) = w.raster(&a.image).cloned() else {
            w.ledger.gap("ridges from the orthophoto", format!("no {} image here", a.image));
            return None;
        };
        let (Some(r), Some(g), Some(b)) = (img.band("red"), img.band("green"), img.band("blue")) else { return None };
        if map::raster::validate_rgb_ortho(&img).is_err() {
            w.ledger.gap("ridges from the orthophoto", "the orthophoto is monochrome, low-variance, or mostly nodata");
            return None;
        }
        if img.pixel_m() > a.max_pixel_m {
            w.ledger.gap("ridges from the orthophoto", format!("{} resolution {:.2} m/px exceeds {:.2} m/px", a.image, img.pixel_m(), a.max_pixel_m));
            return None;
        }
        let rule = Rule { img, bands: [r, g, b], inset: a.inset, min_ratio: a.min_ratio, min_pixels: a.min_pixels, min_diff: a.min_diff };
        let (mut n, mut by_rule, mut by_long) = (0usize, 0usize, 0usize);
        for bl in &w.bld {
            let c = &bl.claim;
            if !map::claims::matches(c.s("roof_shape").map(str::to_lowercase).as_deref(), &a.ridged) {
                continue;
            }
            let Some(deg) = c.attrs.get("roof_direction").and_then(|v| super::roof::bearing(v, &d.compass)) else { continue };
            let Some((_, long, _, _)) = gx::obb(&bl.poly) else { continue };
            let t = deg.to_radians();
            let truth = P { x: t.sin(), y: t.cos() };
            let along = |u: P| gx::dot(u, truth).abs() >= std::f64::consts::FRAC_1_SQRT_2;
            n += 1;
            by_long += along(long) as usize;
            by_rule += along(rule.axis(&bl.poly).unwrap_or(long)) as usize;
        }
        if n > 0 {
            let rate = |k: usize| k as f64 / n as f64;
            w.ledger.param("roof.aerial.ridges_checked", serde_json::json!(n), true, n);
            w.ledger.param("roof.aerial.rule_agrees", serde_json::json!(rate(by_rule)), true, n);
            w.ledger.param("roof.aerial.long_axis_agrees", serde_json::json!(rate(by_long)), true, n);
        }
        Some(rule)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::claims::ByKind;
    use map::ledger::Ledger;
    use map::proj::Proj;
    use map::raster::Band;
    use observe::world::Place;

    fn roof_def() -> crate::roof::Def {
        serde_json::from_value(serde_json::json!({
            "sloped": "gabled|hipped",
            "level_height": 2.5,
            "min_storey_eave": 2.134,
            "min_rise": 0.25,
            "width_step": 0.5,
            "width_cells": 4000,
            "generic": "sloped",
            "compass": [],
            "across": "across",
            "aerial": {
                "image": "ortho",
                "inset": 0.5,
                "min_ratio": 2.0,
                "min_pixels": 20,
                "min_diff": 5.0,
                "max_pixel_m": 0.35,
                "ridged": "gabled|hipped"
            }
        }))
        .unwrap()
    }

    fn make_ortho(w_px: usize, h_px: usize, half_m: f64, px: impl Fn(f64, f64, usize, usize) -> [u8; 3]) -> Raster {
        let proj = Proj::new(0.0, 0.0);
        let (slat, wlon) = proj.inv(P { x: -half_m, y: -half_m });
        let (nlat, elon) = proj.inv(P { x: half_m, y: half_m });
        let (wm, sm) = map::proj::merc(slat, wlon);
        let (em, nm) = map::proj::merc(nlat, elon);
        let mut r = Vec::with_capacity(w_px * h_px);
        let mut g = Vec::with_capacity(w_px * h_px);
        let mut b = Vec::with_capacity(w_px * h_px);
        let step = 2.0 * half_m / w_px as f64;
        for iy in 0..h_px {
            let y = half_m - (iy as f64 + 0.5) * step;
            for ix in 0..w_px {
                let x = -half_m + (ix as f64 + 0.5) * step;
                let [rv, gv, bv] = px(x, y, ix, iy);
                r.push(rv);
                g.push(gv);
                b.push(bv);
            }
        }
        Raster {
            source: "ortho".into(),
            bands: vec!["red".into(), "green".into(), "blue".into()],
            w: w_px,
            h: h_px,
            data: vec![Band::U8(r), Band::U8(g), Band::U8(b)],
            merc: [wm, sm, em, nm],
            proj,
            shift: P { x: 0.0, y: 0.0 },
        }
    }

    #[test]
    fn unblocked_without_osm_truth_on_sharp_reliable_ortho() {
        let half = 20.0;
        let img = make_ortho(200, 200, half, |x, y, ix, iy| {
            if x.abs() <= 4.0 && y.abs() <= 8.0 {
                if y >= 0.0 { [210, 180, 160] } else { [90, 75, 65] }
            } else {
                [((ix * 13) % 180 + 20) as u8, ((iy * 19) % 170 + 30) as u8, (((ix ^ iy) * 11) % 150 + 20) as u8]
            }
        });
        let mut w = World::new(Place { lat: 0.0, lon: 0.0, half, label: "t".into() }, ByKind::new(vec![]), vec![], Ledger::default());
        w.rasters.push(img);
        let d = roof_def();
        let rule = Rule::learn(&mut w, &d).expect("rule enabled without OSM roof_direction truth");
        let poly = gx::mp(gx::rect_poly(-4.0, -8.0, 4.0, 8.0));
        let axis = rule.axis(&poly).expect("clear luminance split yields axis");
        assert!(axis.x.abs() > 0.99 && axis.y.abs() < 0.05, "expected East-West ridge axis, got {axis:?}");
    }

    #[test]
    fn skips_coarse_or_unreliable_ortho() {
        let half = 20.0;
        let d = roof_def();

        let coarse = make_ortho(80, 80, half, |_, _, ix, iy| [((ix * 13) % 180 + 20) as u8, ((iy * 19) % 170 + 30) as u8, (((ix ^ iy) * 11) % 150 + 20) as u8]);
        let mut w_coarse = World::new(Place { lat: 0.0, lon: 0.0, half, label: "t".into() }, ByKind::new(vec![]), vec![], Ledger::default());
        w_coarse.rasters.push(coarse);
        assert!(Rule::learn(&mut w_coarse, &d).is_none());

        let mono = make_ortho(200, 200, half, |_, _, ix, iy| {
            let v = (((ix * 7 + iy * 13) % 190) + 25) as u8;
            [v, v, v]
        });
        let mut w_mono = World::new(Place { lat: 0.0, lon: 0.0, half, label: "t".into() }, ByKind::new(vec![]), vec![], Ledger::default());
        w_mono.rasters.push(mono);
        assert!(Rule::learn(&mut w_mono, &d).is_none());
    }

    #[test]
    fn rejects_flat_low_contrast_noise() {
        let half = 20.0;
        let img = make_ortho(200, 200, half, |x, y, ix, iy| {
            if x.abs() <= 4.0 && y.abs() <= 8.0 {
                if y >= 0.0 { [122, 110, 100] } else { [120, 108, 98] }
            } else {
                [((ix * 13) % 180 + 20) as u8, ((iy * 19) % 170 + 30) as u8, (((ix ^ iy) * 11) % 150 + 20) as u8]
            }
        });
        let mut w = World::new(Place { lat: 0.0, lon: 0.0, half, label: "t".into() }, ByKind::new(vec![]), vec![], Ledger::default());
        w.rasters.push(img);
        let rule = Rule::learn(&mut w, &roof_def()).expect("rule enabled");
        let poly = gx::mp(gx::rect_poly(-4.0, -8.0, 4.0, 8.0));
        assert!(rule.axis(&poly).is_none());
    }
}
