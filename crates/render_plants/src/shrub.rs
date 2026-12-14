//! Shrubs and hedges as plants (defs/render/shrubs.toml). A body of low woody vegetation is a
//! cluster of rounded puffs over its outline (a grid of them `pitch` apart, coarser where the body
//! is large), each as high as the map's measured height, the heights varying a little round it so
//! the top reads as foliage, not a slab. A hedge (a barrier whose form is a plant's) is a rounded
//! body along its line as high and thick as the map says, lumped by puffs along it and reaching a
//! little past its ends; where the map states no thickness it is drawn at the unstated thickness, a
//! marker width.

use anyhow::Result;
use map::schema::Map;
use render_kit::plane::{bbox, dir, inside, polygons};
use render_kit::{Builder, Paint, Pt, Rgb};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    /// puffs this far apart (m), at most this many a shrub body (wider apart beyond)
    pitch: f64,
    most: usize,
    /// a puff's radius as a share of the pitch (over a half they overlap)
    overlap: f64,
    /// puff heights vary by this share of the shrub's height round it
    vary: f64,
    sides: usize,
    /// the R2 sequence's steps (as trees.toml)
    r2: [f64; 2],
    /// a hedge: corners rounded this far, puffs this far apart along it, reaching this far past its
    /// ends; thickness when the map states none (a marker width, not a measurement)
    round: f64,
    hedge_pitch: f64,
    reach: f64,
    unstated_thickness: f64,
}

/// the colours plants share with the plan (defs/render/palette.toml)
#[derive(Deserialize)]
struct Palette {
    shrub: Rgb,
}

fn frac(x: f64) -> f64 {
    x - x.floor()
}

/// an ellipsoid puff standing on z0, r across, rising to z1
fn puff(b: &mut Builder, p: Pt, r: f64, z0: f64, z1: f64, sides: usize, paint: &Paint) {
    let n = (sides / 2).max(2);
    let outline: Vec<[f64; 2]> = (0..=n)
        .map(|k| {
            let a = std::f64::consts::PI * k as f64 / n as f64;
            [(1.0 - a.cos()) / 2.0, a.sin()]
        })
        .collect();
    b.revolve(p, r, z0, z1, &outline, sides, paint);
}

pub fn draw(b: &mut Builder, map: &Map, plant: &dyn Fn(&str) -> bool) -> Result<()> {
    let d: Def = map::defs::load("render/shrubs")?;
    let pal: Palette = map::defs::load("render/palette")?;
    let paint = Paint::new("foliage", pal.shrub);
    b.stand(None);
    for s in &map.shrubs {
        if s.height <= 0.0 {
            continue;
        }
        for poly in polygons(&s.rings) {
            let rings: Vec<Vec<Pt>> = poly.iter().map(|r| r.to_vec()).collect();
            let bb = bbox(&rings);
            let area: f64 = (bb[2] - bb[0]) * (bb[3] - bb[1]);
            let pitch = d.pitch.max((area / d.most as f64).sqrt());
            let mut k = 0usize;
            let mut y = bb[1] + pitch / 2.0;
            let mut row = 0;
            while y < bb[3] {
                // rows offset by half a pitch (a hexagonal packing)
                let mut x = bb[0] + pitch / 2.0 * (1.0 + (row % 2) as f64);
                while x < bb[2] {
                    let jitter = [(frac(k as f64 * d.r2[0]) - 0.5) * pitch / 2.0, (frac(k as f64 * d.r2[1]) - 0.5) * pitch / 2.0];
                    let p = [x + jitter[0], y + jitter[1]];
                    if inside(&rings, p) {
                        let h = s.height * (1.0 - d.vary * frac(k as f64 * d.r2[0] + d.r2[1]));
                        puff(b, p, pitch * d.overlap, 0.0, h, d.sides, &paint);
                    }
                    k += 1;
                    x += pitch;
                }
                row += 1;
                // rows an equilateral triangle's height apart: pitch times sqrt(1 - 1/4)
                y += pitch * (1.0f64 - 0.5 * 0.5).sqrt();
            }
        }
    }
    for br in map.barriers.iter().filter(|br| plant(&br.form)) {
        hedge(b, &br.line, br.height, br.thickness.filter(|t| *t > 0.0).unwrap_or(d.unstated_thickness), &d, &paint);
    }
    Ok(())
}

/// a hedge along its line: a body with rounded top corners, and puffs along it
fn hedge(b: &mut Builder, line: &[Pt], h: f64, t: f64, d: &Def, paint: &Paint) {
    if h <= 0.0 || line.len() < 2 {
        return;
    }
    let mut run = line.to_vec();
    // reach a little past the ends (a hedge's growth past its last plant)
    let n = run.len();
    if let (Some((u0, _)), Some((u1, _))) = (dir(run[1], run[0]), dir(run[n - 2], run[n - 1])) {
        run[0] = [run[0][0] + u0[0] * d.reach, run[0][1] + u0[1] * d.reach];
        run[n - 1] = [run[n - 1][0] + u1[0] * d.reach, run[n - 1][1] + u1[1] * d.reach];
    }
    let w = t / 2.0;
    let r = d.round.min(w).min(h / 2.0);
    for s in run.windows(2) {
        b.extrude(s[0], s[1], &[[-w, 0.0], [w, 0.0], [w, h - r], [w - r, h], [r - w, h], [-w, h - r]], paint);
        let Some((u, len)) = dir(s[0], s[1]) else { continue };
        let mut a = 0.0;
        let mut k = 0usize;
        while a < len {
            let p = [s[0][0] + u[0] * a, s[0][1] + u[1] * a];
            let top = h * (1.0 + d.vary * (frac(k as f64 * d.r2[0]) - 0.5));
            puff(b, p, w.max(d.hedge_pitch / 2.0), top - 2.0 * w.min(top / 2.0), top, d.sides, paint);
            a += d.hedge_pitch;
            k += 1;
        }
    }
}
