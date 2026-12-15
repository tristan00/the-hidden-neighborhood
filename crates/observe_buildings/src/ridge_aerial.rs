use map::gx::{self, P};
use map::raster::Raster;
use observe::world::World;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    image: String,
    inset: f64,
    min_ratio: f64,
    min_pixels: usize,
    min_checked: usize,
    ridged: String,
}

pub struct Rule {
    img: Raster,
    bands: [usize; 3],
    inset: f64,
    min_ratio: f64,
    min_pixels: usize,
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
        let m = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
        Some((m(&a) - m(&b)).abs())
    }
    pub fn axis(&self, poly: &geo::MultiPolygon) -> Option<P> {
        let (c, long, _, _) = gx::obb(poly)?;
        let short = gx::perp(long);
        let (dl, ds) = (self.split(poly, c, long)?, self.split(poly, c, short)?);
        if dl >= self.min_ratio * ds {
            Some(long)
        } else if ds >= self.min_ratio * dl {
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
        let rule = Rule { img, bands: [r, g, b], inset: a.inset, min_ratio: a.min_ratio, min_pixels: a.min_pixels };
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
        let rate = |k: usize| k as f64 / n.max(1) as f64;
        w.ledger.param("roof.aerial.ridges_checked", serde_json::json!(n), true, n);
        w.ledger.param("roof.aerial.rule_agrees", serde_json::json!(rate(by_rule)), true, n);
        w.ledger.param("roof.aerial.long_axis_agrees", serde_json::json!(rate(by_long)), true, n);
        (n >= a.min_checked && by_rule > by_long).then_some(rule)
    }
}
