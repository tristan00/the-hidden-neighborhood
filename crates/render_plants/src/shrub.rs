//! Shrubs and hedges as plants (defs/render/shrubs.toml). A body of low woody vegetation is a
//! cluster of rounded puffs over its outline (a grid of them `pitch` apart, coarser where the body
//! is large), each as high as the map's measured height, the heights varying a little round it so
//! the top reads as foliage, not a slab. A hedge (a barrier whose form is a plant's) is a rounded
//! body along its line as high and thick as the map says, lumped by puffs along it and reaching a
//! little past its ends; where the map states no thickness it is drawn at the unstated thickness, a
//! marker width. A beech or hornbeam hedge browns in winter, a hawthorn one goes bare (by the
//! genus its source states); bed surfaces carry flower clumps.

use anyhow::Result;
use map::schema::Map;
use render_kit::plane::{bbox, dir, inside, polygons};
use render_kit::{scale, Builder, Paint, Pt, Rgb, P3};
use serde::Deserialize;
use std::f64::consts::{PI, TAU};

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
    /// hedge genera that keep their dead leaves through winter (marcescent), drawn turning to
    /// `marcescent_colour` as the season's leaf share falls; deciduous hedge genera turning to
    /// `bare_colour` (twigs); any other genus, or none stated, keeps the shrub colour
    marcescent: Vec<String>,
    marcescent_colour: Rgb,
    deciduous: Vec<String>,
    bare_colour: Rgb,
    /// flower clumps on the bed surfaces the map holds: kinds, clumps `flower_pitch` apart,
    /// `flower_height` tall and `flower_width` across, in `bloom_colour` while the season is in
    /// full leaf, their leaves' `flower_leaf` colour as it falls
    flower_beds: Vec<String>,
    flower_pitch: f64,
    flower_height: f64,
    flower_width: f64,
    bloom_colour: Rgb,
    flower_leaf: Rgb,
}

fn mix(a: Rgb, b: Rgb, t: f64) -> Rgb {
    let t = t.clamp(0.0, 1.0);
    let c = |x: u8, y: u8| (x as f64 + (y as f64 - x as f64) * t).round() as u8;
    [c(a[0], b[0]), c(a[1], b[1]), c(a[2], b[2])]
}

/// the colours plants share with the plan (defs/render/palette.toml)
#[derive(Deserialize)]
struct Palette {
    shrub: Rgb,
}

fn frac(x: f64) -> f64 {
    x - x.floor()
}

fn norm3(v: P3) -> P3 {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(f64::EPSILON);
    [v[0] / l, v[1] / l, v[2] / l]
}

/// subtle natural hue and brightness variation per shrub/puff so undergrowth reads organically
fn vary_leaf(base: Rgb, q0: f64, q1: f64) -> Rgb {
    let dr = 1.0 + 0.16 * (q0 - 0.5) + 0.12 * (q1 - 0.5);
    let dg = 1.0 + 0.14 * (q1 - 0.5);
    let db = 1.0 - 0.10 * (q0 - 0.5) + 0.12 * (q1 - 0.5);
    [
        (base[0] as f64 * dr).clamp(0.0, 255.0).round() as u8,
        (base[1] as f64 * dg).clamp(0.0, 255.0).round() as u8,
        (base[2] as f64 * db).clamp(0.0, 255.0).round() as u8,
    ]
}

/// a cut-out leaf card centred at `c`, tangent along `u`/`v`, carrying smooth radial normals from
/// `centre` so overlapping foliage clusters shade volumetrically without harsh X-seams
#[allow(clippy::too_many_arguments)]
fn leaf_card(b: &mut Builder, c: P3, centre: P3, u: P3, v: P3, hu: f64, hv: f64, paint: &Paint) {
    let p = |su: f64, sv: f64| [c[0] + u[0] * su * hu + v[0] * sv * hv, c[1] + u[1] * su * hu + v[1] * sv * hv, c[2] + u[2] * su * hu + v[2] * sv * hv];
    let n_at = |pt: P3| norm3([pt[0] - centre[0], pt[1] - centre[1], (pt[2] - centre[2]) + hv * 0.35]);
    let (p0, p1, p2, p3) = (p(-1.0, -1.0), p(1.0, -1.0), p(1.0, 1.0), p(-1.0, 1.0));
    const CARD_UV: [[f32; 2]; 4] = [[0.0, 0.0], [0.5, 0.0], [0.5, 0.5], [0.0, 0.5]];
    b.quad_n_uv(p0, p1, p2, p3, [n_at(p0), n_at(p1), n_at(p2), n_at(p3)], CARD_UV, paint);
}

/// an organic shrub puff standing on z0, r across, rising to z1: a compact shaded inner leafy core
/// surrounded by angled cut-out leaf cards with smooth outward radial normals
#[allow(clippy::too_many_arguments)]
fn puff(b: &mut Builder, p: Pt, r: f64, z0: f64, z1: f64, sides: usize, phase: f64, colour: Rgb) {
    let h = z1 - z0;
    if r <= 0.0 || h <= 0.0 {
        return;
    }
    // shaded inner core keeps the bush dense without exposing a smooth faceted silhouette
    let core_sides = sides.clamp(6, 8);
    let n = 3usize;
    let outline: Vec<[f64; 2]> = (0..=n)
        .map(|k| {
            let a = PI * k as f64 / n as f64;
            [(1.0 - a.cos()) / 2.0, a.sin()]
        })
        .collect();
    let core = Paint::new("foliage", scale(colour, 0.76));
    b.revolve(p, r * 0.66, z0, z0 + h * 0.78, &outline, core_sides, &core);

    // dense outer layer of cut-out leaf cards hugging the dome cleanly without a detached halo
    let centre: P3 = [p[0], p[1], z0 + h * 0.38];
    let card_r = (r * 0.44).max(0.18);
    let card_h = (h * 0.36).clamp(0.16, card_r * 1.1);
    let golden = 2.399963229728653;
    let count = 12usize;
    for k in 0..count {
        let s = (k as f64 + 0.5) / count as f64;
        let a = phase + k as f64 * golden;
        let elev = 0.14 + 0.80 * s;
        let ring_r = r * (0.46 + 0.24 * (PI * elev).sin());
        let cz = z0 + h * (0.18 + 0.66 * elev);
        let c: P3 = [p[0] + ring_r * a.cos(), p[1] + ring_r * a.sin(), cz];
        let yaw = a + PI * 0.5 + 0.35 * ((k % 3) as f64 - 1.0);
        let tilt = 0.48 + 0.65 * (1.0 - s);
        let u: P3 = [yaw.cos(), yaw.sin(), 0.0];
        let v: P3 = [-yaw.sin() * tilt.cos(), yaw.cos() * tilt.cos(), tilt.sin()];
        let tone = 0.84 + 0.28 * s;
        let card_paint = Paint::new("foliage/oval", scale(colour, tone));
        leaf_card(b, c, centre, u, v, card_r, card_h, &card_paint);
    }
}

pub fn draw(b: &mut Builder, map: &Map, plant: &dyn Fn(&str) -> bool, season: crate::Season) -> Result<()> {
    use rayon::prelude::*;
    let d: Def = map::defs::load("render/shrubs")?;
    let pal: Palette = map::defs::load("render/palette")?;
    let ground = b.ground().cloned();
    let chunk_size = 32usize;
    let batches: Vec<Vec<render_kit::Piece>> = map
        .shrubs
        .par_chunks(chunk_size)
        .enumerate()
        .map(|(ci, slice)| {
            let mut lb = Builder::new(ground.clone());
            let base_idx = ci * chunk_size;
            for (offset, s) in slice.iter().enumerate() {
                if s.height <= 0.0 {
                    continue;
                }
                let si = base_idx + offset;
                let shrub_col = vary_leaf(pal.shrub, frac(si as f64 * d.r2[0]), frac(si as f64 * d.r2[1]));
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
                            let q0 = frac(k as f64 * d.r2[0]);
                            let q1 = frac(k as f64 * d.r2[1]);
                            let jitter = [(q0 - 0.5) * pitch / 2.0, (q1 - 0.5) * pitch / 2.0];
                            let p = [x + jitter[0], y + jitter[1]];
                            if inside(&rings, p) {
                                let h = s.height * (1.0 - d.vary * frac(k as f64 * d.r2[0] + d.r2[1]));
                                let col = vary_leaf(shrub_col, q1, frac((si + k) as f64 * d.r2[0]));
                                lb.stand(ground.as_ref().map(|g| g.at(p)));
                                puff(&mut lb, p, pitch * d.overlap, 0.0, h, d.sides, (q0 + q1) * TAU, col);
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
            lb.stand(None);
            lb.finish()
        })
        .collect();
    for pieces in batches {
        for p in pieces {
            b.add(p);
        }
    }
    for (bi, br) in map.barriers.iter().enumerate().filter(|(_, br)| plant(&br.form)) {
        // the hedge's genus as its source states it (genus, else a species' first word)
        let genus = br.attrs.get("genus").cloned().or_else(|| br.attrs.get("species").and_then(|x| x.split_whitespace().next()).map(String::from)).unwrap_or_default();
        let winter = if d.marcescent.contains(&genus) {
            Some(d.marcescent_colour)
        } else if d.deciduous.contains(&genus) {
            Some(d.bare_colour)
        } else {
            None
        };
        let base_col = vary_leaf(pal.shrub, frac(bi as f64 * d.r2[0]), frac(bi as f64 * d.r2[1]));
        let colour = winter.map_or(base_col, |w| mix(base_col, w, 1.0 - season.leaf));
        hedge(b, &br.line, br.height, br.thickness.filter(|t| *t > 0.0).unwrap_or(d.unstated_thickness), &d, colour);
    }
    b.stand(None);
    flowers(b, map, &d, season);
    Ok(())
}

/// flower clumps on the map's bed surfaces (VEG68): two crossed cards a clump, on a packed grid,
/// blooming while the season is in full leaf and their leaves only as it falls; no species is
/// guessed, so every clump is the one bloom colour
fn flowers(b: &mut Builder, map: &Map, d: &Def, season: crate::Season) {
    let colour = mix(d.flower_leaf, d.bloom_colour, season.leaf);
    let paint = Paint::new("foliage", colour);
    for s in map.surfaces.iter().filter(|s| d.flower_beds.contains(&s.kind)) {
        for poly in polygons(&s.rings) {
            let rings: Vec<Vec<Pt>> = poly.iter().map(|r| r.to_vec()).collect();
            let bb = bbox(&rings);
            let mut k = 0usize;
            let mut y = bb[1] + d.flower_pitch / 2.0;
            while y < bb[3] {
                let mut x = bb[0] + d.flower_pitch / 2.0;
                while x < bb[2] {
                    let p = [x + (frac(k as f64 * d.r2[0]) - 0.5) * d.flower_pitch / 2.0, y + (frac(k as f64 * d.r2[1]) - 0.5) * d.flower_pitch / 2.0];
                    if inside(&rings, p) {
                        let (w, h) = (d.flower_width / 2.0, d.flower_height);
                        for u in [[1.0, 0.0], [0.0, 1.0]] {
                            let (a, e) = ([p[0] - u[0] * w, p[1] - u[1] * w], [p[0] + u[0] * w, p[1] + u[1] * w]);
                            b.quad([a[0], a[1], 0.0], [e[0], e[1], 0.0], [e[0], e[1], h], [a[0], a[1], h], &paint);
                            b.quad([e[0], e[1], 0.0], [a[0], a[1], 0.0], [a[0], a[1], h], [e[0], e[1], h], &paint);
                        }
                    }
                    k += 1;
                    x += d.flower_pitch;
                }
                y += d.flower_pitch;
            }
        }
    }
}

/// a hedge along its line: an inset shaded inner body with rounded top corners dressed in outer
/// cut-out leaf cards so hedges read as living clipped foliage rather than flat green slabs
fn hedge(b: &mut Builder, line: &[Pt], h: f64, t: f64, d: &Def, colour: Rgb) {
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
    let cw = (w * 0.68).max(0.07);
    let ch = (h * 0.88).max(0.14);
    let r = d.round.min(cw).min(ch / 2.0);
    let core_paint = Paint::new("foliage", scale(colour, 0.72));
    let prof = [[-cw, 0.0], [cw, 0.0], [cw, ch - r], [cw - r, ch], [r - cw, ch], [-cw, ch - r]];
    for s in run.windows(2) {
        let Some((u, len)) = dir(s[0], s[1]) else { continue };
        let side = [-u[1], u[0]];
        b.stand(None);
        b.extrude(s[0], s[1], &prof, &core_paint);
        // dress both sides and the crown of the hedge with angled cut-out leaf cards placed
        // outside the recessed core so foliage reads lushly from ground to crown
        let step = d.hedge_pitch.min(0.58).max(0.32);
        let card_u = (step * 0.64).max(0.26).min(len * 0.48);
        let rows = (h / 0.58).ceil().clamp(2.0, 4.0) as usize;
        let card_v = (h / rows as f64 * 0.68).clamp(0.22, 0.46);
        let margin = (card_u * 0.45).min(len * 0.42);
        let mut a = margin;
        let mut k = 0usize;
        while a <= len - margin + 1e-6 {
            let p = [s[0][0] + u[0] * a, s[0][1] + u[1] * a];
            let q0 = frac(k as f64 * d.r2[0]);
            let q1 = frac(k as f64 * d.r2[1]);
            b.stand(b.ground().map(|g| g.at(p)));
            let centre: P3 = [p[0], p[1], h * 0.45];
            let c_leaf = vary_leaf(colour, q0, q1);
            // top foliage tuft breaking the flat roofline
            let top_z = h * (0.94 + d.vary * 0.35 * (q0 - 0.5));
            let top_paint = Paint::new("foliage/oval", scale(c_leaf, 1.04));
            let ta = (q0 + q1) * TAU;
            leaf_card(b, [p[0] + side[0] * w * 0.25 * (q1 - 0.5), p[1] + side[1] * w * 0.25 * (q1 - 0.5), top_z], centre, [ta.cos(), ta.sin(), 0.0], [-ta.sin() * 0.5, ta.cos() * 0.5, 0.86], (w * 0.72).max(card_u * 0.88), card_u * 0.82, &top_paint);
            // outer leaf cards along both faces of the hedge, standing proud of the recessed core
            for sg in [-1.0, 1.0] {
                for row in 0..rows {
                    let fz = (row as f64 + 0.5) / rows as f64;
                    let rq = frac((k * 7 + row * 13 + usize::from(sg > 0.0)) as f64 * d.r2[1]);
                    let cz = (h * (fz + 0.08 * (rq - 0.5))).clamp(card_v * 0.6, h * 0.94);
                    let off = w * (0.84 + 0.14 * rq);
                    let cp: P3 = [p[0] + side[0] * sg * off, p[1] + side[1] * sg * off, cz];
                    let yaw_jit = 0.28 * (rq - 0.5);
                    let cu: P3 = [u[0] * yaw_jit.cos() - side[0] * yaw_jit.sin(), u[1] * yaw_jit.cos() - side[1] * yaw_jit.sin(), 0.0];
                    let cv: P3 = [side[0] * sg * 0.22, side[1] * sg * 0.22, 0.975];
                    let face_paint = Paint::new("foliage/oval", scale(vary_leaf(c_leaf, rq, q1), 0.82 + 0.24 * fz));
                    leaf_card(b, cp, centre, cu, cv, card_u, card_v, &face_paint);
                }
            }
            a += step;
            k += 1;
        }
    }
    b.stand(None);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn puff_emits_shaded_core_and_radial_leaf_cards() {
        let mut b = Builder::new(None);
        puff(&mut b, [0.0, 0.0], 0.8, 0.0, 1.4, 8, 0.5, [70, 125, 45]);
        let pieces = b.finish();
        assert!(pieces.iter().any(|p| p.material == "foliage"));
        let cards = pieces.iter().find(|p| p.material == "foliage/oval").expect("shrub leaf cards");
        assert!(cards.mesh.triangles() >= 16);
        assert!(cards.mesh.normals.iter().all(|n| (n[0] * n[0] + n[1] * n[1] + n[2] * n[2] - 1.0).abs() < 1e-3));
    }
}
