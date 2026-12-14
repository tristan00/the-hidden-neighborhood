//! Top-down plan of a map as a PNG (for looking at a build next to imagery). Colours and widths are
//! in `defs/render/palette.toml`.

use map::defs;
use map::schema::{Map, Pt};
use anyhow::{Context, Result};
use image::{Rgb, RgbImage};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    px_per_m: f64,
    background: [u8; 3],
    surface: BTreeMap<String, [u8; 3]>,
    /// surface kinds drawn first to last
    surface_order: Vec<String>,
    /// surface colours in a dry month (the 3D view's; the plan draws the map's own surfaces)
    #[serde(default, rename = "dry")]
    _dry: BTreeMap<String, [u8; 3]>,
    building: BTreeMap<String, [u8; 3]>,
    building_default: [u8; 3],
    lot_outline: [u8; 3],
    curb: [u8; 3],
    barrier: BTreeMap<String, [u8; 3]>,
    barrier_default: [u8; 3],
    barrier_px: f64,
    shrub: [u8; 3],
    tree: [u8; 3],
    tree_outline: [u8; 3],
    prop: [u8; 3],
    prop_px: f64,
    marking: BTreeMap<String, [u8; 3]>,
    marking_default: [u8; 3],
    gate: [u8; 3],
    inferred_dim: f64,
}

struct Canvas {
    img: RgbImage,
    k: f64,
    /// west and north edges of the window, map metres
    x0: f64,
    y1: f64,
}

impl Canvas {
    fn px(&self, p: Pt) -> (f64, f64) {
        ((p[0] - self.x0) * self.k, (self.y1 - p[1]) * self.k)
    }
    /// even-odd scanline fill of rings
    fn fill(&mut self, rings: &[Vec<Pt>], c: [u8; 3]) {
        let rs: Vec<Vec<(f64, f64)>> = rings.iter().map(|r| r.iter().map(|p| self.px(*p)).collect()).collect();
        let (w, h) = (self.img.width() as i64, self.img.height() as i64);
        let img = &mut self.img;
        map::scan::scan_fill(&rs, w, h, |x, y| img.put_pixel(x as u32, y as u32, Rgb(c)));
    }
    fn dot(&mut self, p: (f64, f64), r: f64, c: [u8; 3]) {
        let (w, h) = (self.img.width() as i64, self.img.height() as i64);
        for y in (p.1 - r).floor() as i64..=(p.1 + r).ceil() as i64 {
            for x in (p.0 - r).floor() as i64..=(p.0 + r).ceil() as i64 {
                if x >= 0 && y >= 0 && x < w && y < h && ((x as f64 + 0.5 - p.0).powi(2) + (y as f64 + 0.5 - p.1).powi(2)) <= r * r {
                    self.img.put_pixel(x as u32, y as u32, Rgb(c));
                }
            }
        }
    }
    fn line(&mut self, l: &[Pt], wpx: f64, c: [u8; 3]) {
        for s in l.windows(2) {
            let (a, b) = (self.px(s[0]), self.px(s[1]));
            let n = ((b.0 - a.0).hypot(b.1 - a.1) * 2.0).ceil().max(1.0) as usize;
            for i in 0..=n {
                let t = i as f64 / n as f64;
                self.dot((a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t), wpx / 2.0, c);
            }
        }
    }
    fn ring_outline(&mut self, rings: &[Vec<Pt>], c: [u8; 3]) {
        for r in rings {
            self.line(r, 1.0, c);
        }
    }
}

fn dim(c: [u8; 3], k: f64) -> [u8; 3] {
    [(c[0] as f64 * k) as u8, (c[1] as f64 * k) as u8, (c[2] as f64 * k) as u8]
}

/// render the map, or the window [x0, y0, x1, y1] of it at `px_per_m` (defaults from render/palette.toml)
pub fn render(map: &Map, out: &std::path::Path, window: Option<[f64; 4]>, px_per_m: Option<f64>) -> Result<()> {
    let mut d: Def = defs::load("render/palette")?;
    if let Some(k) = px_per_m {
        d.px_per_m = k;
    }
    let half = map.meta.half_size;
    let [x0, y0, x1, y1] = window.unwrap_or([-half, -half, half, half]);
    let (nx, ny) = (((x1 - x0) * d.px_per_m).round() as u32, ((y1 - y0) * d.px_per_m).round() as u32);
    let mut cv = Canvas { img: RgbImage::from_pixel(nx, ny, Rgb(d.background)), k: d.px_per_m, x0, y1 };
    for kind in &d.surface_order {
        for s in map.surfaces.iter().filter(|s| &s.kind == kind) {
            let c = *d.surface.get(kind).with_context(|| format!("render/palette.toml has no colour for surface {kind}"))?;
            cv.fill(&s.rings, if s.inferred { dim(c, d.inferred_dim) } else { c });
        }
    }
    for s in &map.surfaces {
        if !d.surface_order.contains(&s.kind) {
            anyhow::bail!("render/palette.toml surface_order lacks {}", s.kind);
        }
    }
    for l in &map.lots {
        cv.ring_outline(&l.rings, d.lot_outline);
    }
    for c in &map.curbs {
        cv.line(&c.line, 1.0, d.curb);
    }
    for m in &map.markings {
        cv.line(&m.line, (m.width * d.px_per_m).max(1.0), *d.marking.get(&m.color).unwrap_or(&d.marking_default));
    }
    for b in &map.buildings {
        let c = *d.building.get(&b.class).unwrap_or(&d.building_default);
        cv.fill(&b.rings, c);
    }
    for s in &map.shrubs {
        cv.fill(&s.rings, d.shrub);
    }
    for b in &map.barriers {
        let c = *d.barrier.get(&b.kind).unwrap_or(&d.barrier_default);
        cv.line(&b.line, d.barrier_px, if b.inferred { dim(c, d.inferred_dim) } else { c });
    }
    for t in &map.trees {
        let p = cv.px(t.p);
        cv.dot(p, t.crown / 2.0 * d.px_per_m, d.tree_outline);
        cv.dot(p, (t.crown / 2.0 * d.px_per_m - 1.0).max(1.0), if t.inferred { dim(d.tree, d.inferred_dim) } else { d.tree });
    }
    for p in &map.props {
        let q = cv.px(p.p);
        cv.dot(q, d.prop_px, d.prop);
    }
    let _ = d.gate;
    cv.img.save(out)?;
    Ok(())
}
