use super::layers::Layers;
use anyhow::Result;
use map::schema::Map;
use render_kit::plane::dir;
use render_kit::{Builder, Grid, Paint, Pt, Rgb};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    width: f64,
    colour: Rgb,
    groove: f64,
    groove_colour: Rgb,
    rail_height: f64,
    sleeper: [f64; 4],
    sleeper_colour: Rgb,
    ballast: [f64; 2],
    ballast_colour: Rgb,
}

fn track_z(map: &Map, ground: Option<&Grid>, p: Pt, u: Pt, in_street: bool) -> (Option<f64>, bool) {
    let kind = if in_street { None } else { Some("rail") };
    if let Some(dz) = super::bridge::deck_under_along(map, ground, p, Some(u), kind) {
        return (Some(dz), true);
    }
    (ground.map(|g| g.at(p)), false)
}

#[allow(clippy::too_many_arguments)]
fn sloped_box(b: &mut Builder, a: Pt, e: Pt, u: Pt, wid: f64, za0: f64, za1: f64, ze0: f64, ze1: f64, paint: &Paint) {
    let n = [-u[1] * wid * 0.5, u[0] * wid * 0.5];
    let p = |q: Pt, s: f64, z: f64| [q[0] + n[0] * s, q[1] + n[1] * s, z];
    let (a0, a1, a2, a3) = (p(a, -1.0, za0), p(a, 1.0, za0), p(a, 1.0, za1), p(a, -1.0, za1));
    let (e0, e1, e2, e3) = (p(e, -1.0, ze0), p(e, 1.0, ze0), p(e, 1.0, ze1), p(e, -1.0, ze1));
    b.quad(a0, e0, e3, a3, paint);
    b.quad(e1, a1, a2, e2, paint);
    b.quad(a3, e3, e2, a2, paint);
    b.quad(a1, e1, e0, a0, paint);
    b.quad(a0, a3, a2, a1, paint);
    b.quad(e0, e1, e2, e3, paint);
}

#[allow(clippy::too_many_arguments)]
fn ballast_span(
    b: &mut Builder,
    a: Pt,
    e: Pt,
    u: Pt,
    w: f64,
    bed: f64,
    za: f64,
    ze: f64,
    ground: Option<&Grid>,
    on_bridge: bool,
    paint: &Paint,
) {
    let n = [-u[1], u[0]];
    let toe_w = w + bed;
    let toe_z = |q: Pt, side: f64, zc: f64| -> f64 {
        let pt = [q[0] + n[0] * side * toe_w, q[1] + n[1] * side * toe_w];
        if on_bridge {
            zc
        } else {
            ground.map_or(zc, |g| g.at(pt).min(zc) - 0.12)
        }
    };
    let (al, ar) = ([a[0] - n[0] * w, a[1] - n[1] * w, za + bed], [a[0] + n[0] * w, a[1] + n[1] * w, za + bed]);
    let (el, er) = ([e[0] - n[0] * w, e[1] - n[1] * w, ze + bed], [e[0] + n[0] * w, e[1] + n[1] * w, ze + bed]);
    let (atl, atr) = ([a[0] - n[0] * toe_w, a[1] - n[1] * toe_w, toe_z(a, -1.0, za)], [a[0] + n[0] * toe_w, a[1] + n[1] * toe_w, toe_z(a, 1.0, za)]);
    let (etl, etr) = ([e[0] - n[0] * toe_w, e[1] - n[1] * toe_w, toe_z(e, -1.0, ze)], [e[0] + n[0] * toe_w, e[1] + n[1] * toe_w, toe_z(e, 1.0, ze)]);
    b.quad(al, el, er, ar, paint);
    b.quad(atl, etl, el, al, paint);
    b.quad(ar, er, etr, atr, paint);
    b.quad(atl, al, ar, atr, paint);
    b.quad(etr, er, el, etl, paint);
}

fn sloped_ribbon(b: &mut Builder, a: Pt, e: Pt, u: Pt, wid: f64, za: f64, ze: f64, paint: &Paint) {
    let n = [-u[1] * wid * 0.5, u[0] * wid * 0.5];
    b.quad(
        [a[0] - n[0], a[1] - n[1], za],
        [e[0] - n[0], e[1] - n[1], ze],
        [e[0] + n[0], e[1] + n[1], ze],
        [a[0] + n[0], a[1] + n[1], za],
        paint,
    );
}

fn smooth_rail_profile(cum_s: &[f64], on_br: &[bool], raw_z: &[f64]) -> Vec<f64> {
    let mut zs = raw_z.to_vec();
    let n = zs.len();
    if n < 2 || !on_br.iter().any(|&b| b) {
        return zs;
    }
    let apply_side = |zs: &mut [f64], k: usize, step: isize| {
        let z_br = raw_z[k];
        let mut anchor: Option<(usize, f64)> = None;
        let mut best_score = f64::NEG_INFINITY;
        let mut fallback: Option<(usize, f64)> = None;
        let mut j = k as isize + step;
        while j >= 0 && (j as usize) < n {
            let ju = j as usize;
            if on_br[ju] {
                break;
            }
            let d = (cum_s[ju] - cum_s[k]).abs();
            if d > 36.0 {
                break;
            }
            fallback = Some((ju, d));
            if d >= 5.0 {
                let sc = raw_z[ju] - 0.04 * d;
                if sc > best_score {
                    best_score = sc;
                    anchor = Some((ju, d));
                }
            }
            j += step;
        }
        let Some((au, d_best)) = anchor.or(fallback) else { return };
        let z_anchor = raw_z[au];
        let dz = (z_br - z_anchor).abs();
        if d_best < 8.0 && dz > d_best * 0.25 {
            let mut m = k as isize + step;
            while m >= 0 && (m as usize) < n {
                let mu = m as usize;
                if on_br[mu] {
                    break;
                }
                let d = (cum_s[mu] - cum_s[k]).abs();
                if d > d_best {
                    break;
                }
                zs[mu] = z_br;
                m += step;
            }
            return;
        }
        let ramp_len = if dz > 0.25 { (dz / 0.08).clamp(d_best, 50.0) } else { d_best };
        let mut far_z = z_anchor;
        let mut m = k as isize + step;
        while m >= 0 && (m as usize) < n {
            let mu = m as usize;
            if on_br[mu] {
                break;
            }
            let d = (cum_s[mu] - cum_s[k]).abs();
            if d >= ramp_len {
                far_z = raw_z[mu];
                break;
            }
            far_z = raw_z[mu];
            m += step;
        }
        let mut m = k as isize + step;
        while m >= 0 && (m as usize) < n {
            let mu = m as usize;
            if on_br[mu] {
                break;
            }
            let d = (cum_s[mu] - cum_s[k]).abs();
            if d > ramp_len {
                break;
            }
            if d <= d_best && raw_z[mu] < z_br.min(z_anchor) - 0.35 {
                let t = d / d_best.max(1e-3);
                let z_chord = z_br + (z_anchor - z_br) * t;
                zs[mu] = zs[mu].max(z_chord);
            } else if z_br > far_z + 0.25 && ramp_len > 1e-3 {
                let t = (1.0 - d / ramp_len).clamp(0.0, 1.0);
                let w = t * t * (3.0 - 2.0 * t);
                let z_ramp = far_z + (z_br - far_z) * w;
                zs[mu] = zs[mu].max(z_ramp);
            }
            m += step;
        }
    };
    for k in 0..n {
        if !on_br[k] {
            continue;
        }
        if k > 0 && !on_br[k - 1] {
            apply_side(&mut zs, k, -1);
        }
        if k + 1 < n && !on_br[k + 1] {
            apply_side(&mut zs, k, 1);
        }
    }
    zs
}

pub fn draw(b: &mut Builder, map: &Map, lay: &Layers, lift: f64) -> Result<()> {
    let d: Def = map::defs::load("render/rails")?;
    let rail = Paint::new("rail", d.colour);
    let groove = Paint::new("rail", d.groove_colour);
    let sleeper = Paint::new("sleeper", d.sleeper_colour);
    let ballast = Paint::new("ballast", d.ballast_colour);
    let street = lay.of("driveway") + lay.step + 2.0 * lift;
    let [over, sw, sd, spacing] = d.sleeper;
    let ground = b.ground().cloned();
    let max_step = ground.as_ref().map_or(2.0, |g| g.cell.clamp(0.5, 2.0));
    let has_bridge = !map.bridges.is_empty();
    for r in &map.rails {
        let off = r.gauge / 2.0 + d.width / 2.0;
        let half = r.gauge / 2.0 + d.width + over;
        let mut pts: Vec<Pt> = Vec::new();
        let mut cum_s: Vec<f64> = Vec::new();
        let mut segs: Vec<(Pt, f64, f64)> = Vec::new();
        let mut along = 0.0;
        for s in r.line.windows(2) {
            let Some((u, seg_len)) = dir(s[0], s[1]) else { continue };
            let steps = if ground.is_some() || has_bridge {
                (seg_len / max_step).ceil().max(1.0) as usize
            } else {
                1
            };
            let sub_len = seg_len / steps as f64;
            for step_i in 0..steps {
                let s0 = step_i as f64 * sub_len;
                let p0 = [s[0][0] + u[0] * s0, s[0][1] + u[1] * s0];
                if pts.is_empty() {
                    pts.push(p0);
                    cum_s.push(along + s0);
                }
                let s1 = (step_i + 1) as f64 * sub_len;
                let p1 = [s[0][0] + u[0] * s1, s[0][1] + u[1] * s1];
                pts.push(p1);
                cum_s.push(along + s1);
                segs.push((u, sub_len, along + s0));
            }
            along += seg_len;
        }
        if segs.is_empty() {
            continue;
        }
        let mut raw_z = Vec::with_capacity(pts.len());
        let mut on_br = Vec::with_capacity(pts.len());
        let mut use_abs = false;
        for k in 0..pts.len() {
            let u = if k < segs.len() { segs[k].0 } else { segs[k - 1].0 };
            let (z_opt, br) = track_z(map, ground.as_ref(), pts[k], u, r.in_street);
            use_abs |= z_opt.is_some();
            raw_z.push(z_opt.unwrap_or(0.0));
            on_br.push(br);
        }
        let zs = if r.in_street { raw_z } else { smooth_rail_profile(&cum_s, &on_br, &raw_z) };
        for (idx, &(u, sub_len, sub_along)) in segs.iter().enumerate() {
            let (p0, p1) = (pts[idx], pts[idx + 1]);
            let (z0, z1) = (zs[idx], zs[idx + 1]);
            let (br0, br1) = (on_br[idx], on_br[idx + 1]);
            let n = [-u[1], u[0]];
            b.stand(use_abs.then_some(0.0));
            let at_sub = |a: f64, o: f64| [p0[0] + u[0] * a + n[0] * o, p0[1] + u[1] * a + n[1] * o];
            if r.in_street {
                for k in [-1.0, 1.0] {
                    let a_rail = [p0[0] + n[0] * off * k, p0[1] + n[1] * off * k];
                    let e_rail = [p1[0] + n[0] * off * k, p1[1] + n[1] * off * k];
                    sloped_ribbon(b, a_rail, e_rail, u, d.width, z0 + street, z1 + street, &rail);
                    let g = off * k + (d.width + d.groove) / 2.0 * -k;
                    let a_grv = [p0[0] + n[0] * g, p0[1] + n[1] * g];
                    let e_grv = [p1[0] + n[0] * g, p1[1] + n[1] * g];
                    sloped_ribbon(b, a_grv, e_grv, u, d.groove, z0 + street, z1 + street, &groove);
                }
            } else {
                let w = half + d.ballast[0];
                let bed = d.ballast[1];
                ballast_span(b, p0, p1, u, w, bed, z0, z1, ground.as_ref(), br0 && br1, &ballast);
                if (z1 - z0).abs() <= sub_len * 0.30 {
                    let mut a = (spacing - sub_along % spacing) % spacing;
                    while a < sub_len {
                        let zc = z0 + (z1 - z0) * (a / sub_len);
                        b.bar(at_sub(a, -half), at_sub(a, half), sw, zc + bed, zc + bed + sd, &sleeper);
                        a += spacing;
                    }
                }
                for k in [-1.0, 1.0] {
                    let a_rail = [p0[0] + n[0] * off * k, p0[1] + n[1] * off * k];
                    let e_rail = [p1[0] + n[0] * off * k, p1[1] + n[1] * off * k];
                    sloped_box(b, a_rail, e_rail, u, d.width, z0 + bed + sd, z0 + bed + sd + d.rail_height, z1 + bed + sd, z1 + bed + sd + d.rail_height, &rail);
                }
            }
            b.stand(None);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::schema::{Bridge, Rail};
    use render_kit::Grid;

    #[test]
    fn ballast_top_and_both_shoulders_face_outward() {
        let mut b = Builder::new(None);
        let paint = Paint::new("ballast", [90, 86, 82]);
        ballast_span(&mut b, [0., 0.], [2., 0.], [1., 0.], 1.2, 0.2, 0., 0.1, None, true, &paint);
        let parts = b.finish();
        let normals = &parts[0].mesh.normals;
        assert!(normals[..18].iter().all(|n| n[2] > 0.0));
        assert!(normals[6..12].iter().all(|n| n[1] < 0.0));
        assert!(normals[12..18].iter().all(|n| n[1] > 0.0));
    }

    #[test]
    fn non_street_sleepers_stay_horizontal_on_steep_side_slope() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap();
        map::defs::init(root);
        let pal = super::super::palette::load().unwrap();
        let lay = Layers::new(&pal).unwrap();
        let (nx, ny, cell) = (21, 21, 2.0);
        let mut z = vec![0.0f32; nx * ny];
        for j in 0..ny {
            for i in 0..nx {
                let y = -20.0 + j as f64 * cell;
                z[j * nx + i] = (0.8 * y) as f32;
            }
        }
        let grid = Grid { x0: -20.0, y0: -20.0, cell, nx, ny, z: z.into() };
        let map = Map {
            rails: vec![Rail { kind: "rail".into(), line: vec![[-10.0, 0.0], [10.0, 0.0]], gauge: 1.435, in_street: false, inferred: false }],
            ..Default::default()
        };
        let mut b = Builder::new(Some(grid));
        draw(&mut b, &map, &lay, 0.001).unwrap();
        let pieces = b.finish();
        let slp = pieces.iter().find(|p| p.material == "sleeper").expect("sleepers rendered");
        for tri in slp.mesh.positions.chunks_exact(3) {
            let dz = tri.iter().map(|p| p[2]).fold(f32::NEG_INFINITY, f32::max) - tri.iter().map(|p| p[2]).fold(f32::INFINITY, f32::min);
            if tri.iter().all(|p| (p[2] - tri[0][2]).abs() < 0.05) {
                assert!(dz < 1e-4, "sleeper top/bottom face tilted vertically by {dz} m");
            }
        }
        let top_zs: Vec<f32> = slp.mesh.positions.iter().map(|p| p[2]).collect();
        let min_z = top_zs.iter().copied().fold(f32::INFINITY, f32::min);
        let max_z = top_zs.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        assert!(max_z - min_z < 0.30, "sleepers drifted vertically across side slope ({min_z}..{max_z})");
    }

    #[test]
    fn bridge_rails_follow_sloped_bridge_deck_instead_of_midpoint_height() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap();
        map::defs::init(root);
        let pal = super::super::palette::load().unwrap();
        let lay = Layers::new(&pal).unwrap();
        let map = Map {
            bridges: vec![Bridge {
                kind: "rail".into(),
                rings: vec![vec![[0.0, -3.0], [20.0, -3.0], [20.0, 3.0], [0.0, 3.0], [0.0, -3.0]]],
                line: vec![[0.0, 0.0], [20.0, 0.0]],
                deck: vec![2.0, 8.0],
                deck_from: "lidar".into(),
                parapet: "railing".into(),
                parapet_height: 1.1,
                inferred: vec![],
            }],
            rails: vec![Rail { kind: "rail".into(), line: vec![[0.0, 0.0], [20.0, 0.0]], gauge: 1.435, in_street: false, inferred: false }],
            ..Default::default()
        };
        let mut b = Builder::new(None);
        draw(&mut b, &map, &lay, 0.001).unwrap();
        let pieces = b.finish();
        let rail_piece = pieces.iter().find(|p| p.material == "rail").expect("bridge rails rendered");
        let lo_z = rail_piece.mesh.positions.iter().filter(|p| p[0] < 2.0).map(|p| p[2]).fold(f32::INFINITY, f32::min);
        let hi_z = rail_piece.mesh.positions.iter().filter(|p| p[0] > 18.0).map(|p| p[2]).fold(f32::NEG_INFINITY, f32::max);
        assert!(lo_z < 3.0 && hi_z > 8.0, "bridge rail must climb sloped deck (lo={lo_z}, hi={hi_z})");
    }

    #[test]
    fn rail_crossing_underpass_trench_to_bridge_avoids_vertical_ladder() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap();
        map::defs::init(root);
        let pal = super::super::palette::load().unwrap();
        let lay = Layers::new(&pal).unwrap();
        let (nx, ny, cell) = (31, 11, 2.0);
        let mut z = vec![0.6f32; nx * ny];
        for j in 0..ny {
            for i in 0..nx {
                let x = -30.0 + i as f64 * cell;
                if x < 4.0 && x > -8.0 {
                    z[j * nx + i] = -5.0;
                }
            }
        }
        let grid = Grid { x0: -30.0, y0: -10.0, cell, nx, ny, z: z.into() };
        let map = Map {
            bridges: vec![Bridge {
                kind: "rail".into(),
                rings: vec![vec![[0.0, -3.0], [10.0, -3.0], [10.0, 3.0], [0.0, 3.0], [0.0, -3.0]]],
                line: vec![[0.0, 0.0], [10.0, 0.0]],
                deck: vec![5.6, 5.6],
                deck_from: "lidar".into(),
                parapet: "railing".into(),
                parapet_height: 1.1,
                inferred: vec![],
            }],
            rails: vec![Rail { kind: "rail".into(), line: vec![[-26.0, 0.0], [0.0, 0.0]], gauge: 1.435, in_street: false, inferred: false }],
            ..Default::default()
        };
        let mut b = Builder::new(Some(grid));
        draw(&mut b, &map, &lay, 0.001).unwrap();
        let pieces = b.finish();
        let rail_piece = pieces.iter().find(|p| p.material == "rail").expect("approach rails rendered");
        let min_z = rail_piece.mesh.positions.iter().map(|p| p[2]).fold(f32::INFINITY, f32::min);
        assert!(min_z > 0.2, "approach rail must span trench smoothly without diving to -5 m, got min_z={min_z}");
    }
}
