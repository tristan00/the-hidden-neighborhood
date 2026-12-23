use super::Def;
use map::ground::Ground;
use render_kit::plane::dir;
use render_kit::{Builder, Paint, Pt, Rgb, P3};
use serde::Deserialize;

#[derive(Deserialize, Default, Clone)]
#[serde(deny_unknown_fields, default)]
pub struct Form {
    pub plant: bool,
    pub slab: f64,
    pub post: f64,
    pub spacing: f64,
    pub post_cap: f64,
    pub pier: f64,
    pub pier_spacing: f64,
    pub pier_rise: f64,
    pub rails: Vec<f64>,
    pub rail: f64,
    pub rail_depth: f64,
    pub rail_offset: f64,
    pub bar: f64,
    pub gap: f64,
    pub point: f64,
    pub bar_depth: f64,
    pub board: f64,
    pub board_depth: f64,
    pub board_gap: f64,
    pub mesh: f64,
    pub wire: f64,
    pub coping: [f64; 2],
    pub profile: Vec<[f64; 2]>,
}

fn hash_u32(p: Pt, salt: u32) -> f64 {
    let mut x = (p[0].to_bits() as u32)
        ^ ((p[0].to_bits() >> 32) as u32).wrapping_mul(0x9E37_79B9)
        ^ (p[1].to_bits() as u32).wrapping_mul(0x85EB_CA6B)
        ^ salt.wrapping_mul(0xC2B2_AE35);
    x ^= x >> 16;
    x = x.wrapping_mul(0x7FEB_352D);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846C_A68B);
    x ^= x >> 16;
    (x as f64) / (u32::MAX as f64)
}

fn tint(c: Rgb, k: f64) -> Rgb {
    c.map(|v| (v as f64 * k).clamp(0.0, 255.0).round() as u8)
}

fn every(run: &[Pt], pitch: f64, ends: bool, end_share: f64) -> Vec<(Pt, Pt)> {
    let mut out = vec![];
    let mut next = if ends { 0.0 } else { pitch / 2.0 };
    let mut along = 0.0;
    let mut last = None;
    for s in run.windows(2) {
        let Some((u, len)) = dir(s[0], s[1]) else { continue };
        while next <= along + len {
            let t = next - along;
            out.push(([s[0][0] + u[0] * t, s[0][1] + u[1] * t], u));
            next += pitch;
        }
        along += len;
        last = Some((s[1], u));
    }
    if let Some(l) = last.filter(|_| ends) {
        if out.last().is_none_or(|(p, _)| (p[0] - l.0[0]).hypot(p[1] - l.0[1]) > pitch * end_share) {
            out.push(l);
        }
    }
    out
}

fn shift(run: &[Pt], off: f64) -> Vec<Pt> {
    if off == 0.0 {
        return run.to_vec();
    }
    run.iter()
        .enumerate()
        .map(|(i, p)| {
            let (a, e) = (run[i.saturating_sub(1)], run[(i + 1).min(run.len() - 1)]);
            let u = dir(a, e).map_or([0.0, 0.0], |x| x.0);
            [p[0] - u[1] * off, p[1] + u[0] * off]
        })
        .collect()
}

fn lowest_local_ground(g: &Ground, p: Pt, radius: f64) -> f64 {
    let mut z = g.at(p);
    let t = &g.terrain;
    if t.nx == 0 || t.ny == 0 || t.cell <= 0.0 {
        return z;
    }
    let i0 = ((p[0] - radius - t.x0) / t.cell).floor().max(0.0) as usize;
    let j0 = ((p[1] - radius - t.y0) / t.cell).floor().max(0.0) as usize;
    let i1 = (((p[0] + radius - t.x0) / t.cell).ceil().max(0.0) as usize).min(t.nx.saturating_sub(1));
    let j1 = (((p[1] + radius - t.y0) / t.cell).ceil().max(0.0) as usize).min(t.ny.saturating_sub(1));
    for j in j0..=j1 {
        for i in i0..=i1 {
            let vx = t.x0 + i as f64 * t.cell;
            let vy = t.y0 + j as f64 * t.cell;
            if (vx - p[0]).hypot(vy - p[1]) <= radius + t.cell * 1.05 {
                z = z.min(t.z[j * t.nx + i] as f64);
            }
        }
    }
    z
}

fn subdivide_run(run: &[Pt], max_step: f64) -> Vec<Pt> {
    if run.len() < 2 || max_step <= 0.0 {
        return run.to_vec();
    }
    let mut out = Vec::with_capacity(run.len());
    out.push(run[0]);
    for w in run.windows(2) {
        let len = (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]);
        let subs = (len / max_step).ceil().max(1.0) as usize;
        for k in 1..=subs {
            let t = k as f64 / subs as f64;
            out.push([w[0][0] + (w[1][0] - w[0][0]) * t, w[0][1] + (w[1][1] - w[0][1]) * t]);
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn uv_box(b: &mut Builder, c: Pt, ax: Pt, len: f64, wid: f64, z0: f64, z1: f64, vertical_grain: bool, v_shift: f32, paint: &Paint) {
    let u = [ax[0] * len * 0.5, ax[1] * len * 0.5];
    let n = [-ax[1], ax[0]];
    let v = [n[0] * wid * 0.5, n[1] * wid * 0.5];
    let p0 = [c[0] - u[0] - v[0], c[1] - u[1] - v[1]];
    let p1 = [c[0] + u[0] - v[0], c[1] + u[1] - v[1]];
    let p2 = [c[0] + u[0] + v[0], c[1] + u[1] + v[1]];
    let p3 = [c[0] - u[0] + v[0], c[1] - u[1] + v[1]];
    let h = (z1 - z0) as f32;
    let l = len as f32;
    let w = wid as f32;
    let side_uv = |span: f32| -> [[f32; 2]; 4] {
        if vertical_grain {
            [[0.0, v_shift], [0.0, v_shift + span], [h, v_shift + span], [h, v_shift]]
        } else {
            [[0.0, v_shift], [span, v_shift], [span, v_shift + h], [0.0, v_shift + h]]
        }
    };
    let face = |b: &mut Builder, a: Pt, e: Pt, norm: P3, span: f32| {
        b.quad_n_uv([a[0], a[1], z0], [e[0], e[1], z0], [e[0], e[1], z1], [a[0], a[1], z1], [norm; 4], side_uv(span), paint);
    };
    face(b, p0, p1, [-n[0], -n[1], 0.0], l);
    face(b, p1, p2, [ax[0], ax[1], 0.0], w);
    face(b, p2, p3, [n[0], n[1], 0.0], l);
    face(b, p3, p0, [-ax[0], -ax[1], 0.0], w);
    let top_n = [0.0, 0.0, 1.0];
    b.quad_n_uv([p0[0], p0[1], z1], [p1[0], p1[1], z1], [p2[0], p2[1], z1], [p3[0], p3[1], z1], [top_n; 4], [[0.0, v_shift], [l, v_shift], [l, v_shift + w], [0.0, v_shift + w]], paint);
    let bot_n = [0.0, 0.0, -1.0];
    b.quad_n_uv([p0[0], p0[1], z0], [p3[0], p3[1], z0], [p2[0], p2[1], z0], [p1[0], p1[1], z0], [bot_n; 4], [[0.0, v_shift], [0.0, v_shift + w], [l, v_shift + w], [l, v_shift]], paint);
}

fn beveled_post_cap(b: &mut Builder, c: Pt, ax: Pt, size: f64, z1: f64, cap_h: f64, paint: &Paint) {
    let over = size + 0.024;
    let lip = cap_h * 0.45;
    let peak = z1 + cap_h;
    uv_box(b, c, ax, over, over, z1, z1 + lip, false, 0.0, paint);
    let u = [ax[0] * over * 0.5, ax[1] * over * 0.5];
    let n = [-ax[1], ax[0]];
    let v = [n[0] * over * 0.5, n[1] * over * 0.5];
    let z = z1 + lip;
    let corners = [
        [c[0] - u[0] - v[0], c[1] - u[1] - v[1], z],
        [c[0] + u[0] - v[0], c[1] + u[1] - v[1], z],
        [c[0] + u[0] + v[0], c[1] + u[1] + v[1], z],
        [c[0] - u[0] + v[0], c[1] - u[1] + v[1], z],
    ];
    let apex = [c[0], c[1], peak];
    for i in 0..4 {
        b.tri(corners[i], corners[(i + 1) % 4], apex, paint);
    }
}

fn pointed_tip(b: &mut Builder, c: Pt, ax: Pt, bar: f64, depth: f64, z1: f64, point: f64, paint: &Paint) {
    let u = [ax[0] * bar * 0.5, ax[1] * bar * 0.5];
    let n = [-ax[1], ax[0]];
    let v = [n[0] * depth * 0.5, n[1] * depth * 0.5];
    let p0 = [c[0] - u[0] - v[0], c[1] - u[1] - v[1], z1];
    let p1 = [c[0] + u[0] - v[0], c[1] + u[1] - v[1], z1];
    let p2 = [c[0] + u[0] + v[0], c[1] + u[1] + v[1], z1];
    let p3 = [c[0] - u[0] + v[0], c[1] - u[1] + v[1], z1];
    let t_f = [c[0] - v[0], c[1] - v[1], z1 + point];
    let t_b = [c[0] + v[0], c[1] + v[1], z1 + point];
    b.tri(p0, p1, t_f, paint);
    b.tri(p2, p3, t_b, paint);
    b.quad(p1, p2, t_b, t_f, paint);
    b.quad(p3, p0, t_f, t_b, paint);
}

#[allow(clippy::too_many_arguments)]
fn sloped_rail_box(b: &mut Builder, a: Pt, e: Pt, ax: Pt, wid: f64, za0: f64, za1: f64, ze0: f64, ze1: f64, v_shift: f32, paint: &Paint) {
    let n = [-ax[1] * wid * 0.5, ax[0] * wid * 0.5];
    let len = (e[0] - a[0]).hypot(e[1] - a[1]) as f32;
    let ha = (za1 - za0) as f32;
    let he = (ze1 - ze0) as f32;
    let (a0, a1) = ([a[0] - n[0], a[1] - n[1]], [a[0] + n[0], a[1] + n[1]]);
    let (e0, e1) = ([e[0] - n[0], e[1] - n[1]], [e[0] + n[0], e[1] + n[1]]);
    b.quad_n_uv([a0[0], a0[1], za0], [e0[0], e0[1], ze0], [e0[0], e0[1], ze1], [a0[0], a0[1], za1], [[-n[0], -n[1], 0.0]; 4], [[0.0, v_shift], [len, v_shift], [len, v_shift + he], [0.0, v_shift + ha]], paint);
    b.quad_n_uv([e1[0], e1[1], ze0], [a1[0], a1[1], za0], [a1[0], a1[1], za1], [e1[0], e1[1], ze1], [[n[0], n[1], 0.0]; 4], [[0.0, v_shift], [len, v_shift], [len, v_shift + ha], [0.0, v_shift + he]], paint);
    b.quad_n_uv([a0[0], a0[1], za1], [e0[0], e0[1], ze1], [e1[0], e1[1], ze1], [a1[0], a1[1], za1], [[0.0, 0.0, 1.0]; 4], [[0.0, v_shift], [len, v_shift], [len, v_shift + wid as f32], [0.0, v_shift + wid as f32]], paint);
    b.quad_n_uv([a1[0], a1[1], za0], [e1[0], e1[1], ze0], [e0[0], e0[1], ze0], [a0[0], a0[1], za0], [[0.0, 0.0, -1.0]; 4], [[0.0, v_shift], [len, v_shift], [len, v_shift + wid as f32], [0.0, v_shift + wid as f32]], paint);
}

#[allow(clippy::too_many_arguments)]
pub fn parts(b: &mut Builder, run: &[Pt], f: &Form, z0: f64, z1: f64, measured: Option<f64>, d: &Def, paint: &Paint, ground: Option<&Ground>) {
    if z1 <= z0 {
        return;
    }
    let h = z1 - z0;
    let sub_step = ground.map_or(0.0, |g| g.terrain.cell.clamp(0.5, 1.0));
    let sub_run = subdivide_run(run, sub_step);
    let run = sub_run.as_slice();
    if f.board > 0.0 {
        let b_ground = if ground.is_none() { b.ground().cloned() } else { None };
        let gz = |p: Pt| ground.map(|g| g.at(p)).or_else(|| b_ground.as_ref().map(|g| g.at(p))).unwrap_or(0.0);
        let g_lo = |p: Pt, r: f64| ground.map(|g| lowest_local_ground(g, p, r)).unwrap_or_else(|| gz(p));
        let post_paint = Paint::new(&paint.material, tint(paint.colour, 0.84));
        let cap_paint = Paint::new(&paint.material, tint(paint.colour, 0.76));
        let rail_paint = Paint::new(&paint.material, tint(paint.colour, 0.88));
        b.stand(Some(0.0));
        if f.post > 0.0 && f.spacing > 0.0 {
            for (i, (p, u)) in every(run, f.spacing, true, d.end_post_share).into_iter().enumerate() {
                let g = gz(p);
                let lo = g_lo(p, f.post.max(0.35));
                let top = g + z1 + 0.02;
                let bot = if z0 > 0.02 { lo.min(g) + z0 } else { lo.min(g) - d.footing.max(0.28) };
                let vs = (hash_u32(p, i as u32 + 7) * 0.7) as f32;
                uv_box(b, p, u, f.post, f.post, bot, top, true, vs, &post_paint);
                if f.post_cap > 0.0 {
                    beveled_post_cap(b, p, u, f.post, top, f.post_cap, &cap_paint);
                }
            }
        }
        let rail_line = shift(run, f.rail_offset);
        for (ri, share) in f.rails.iter().enumerate() {
            let zc = z0 + h * share;
            let (r0, r1) = ((zc - f.rail * 0.5).max(z0), (zc + f.rail * 0.5).min(z1));
            if r1 > r0 {
                for s in rail_line.windows(2) {
                    let Some((u, _)) = dir(s[0], s[1]) else { continue };
                    let (ga, ge) = (gz(s[0]), gz(s[1]));
                    sloped_rail_box(b, s[0], s[1], u, f.rail_depth, ga + r0, ga + r1, ge + r0, ge + r1, ri as f32 * 0.37, &rail_paint);
                }
            }
        }
        let b_depth = if f.board_depth > 0.0 { f.board_depth } else { 0.02 };
        let pitch = f.board + f.board_gap;
        for (bi, (p, u)) in every(run, pitch, false, d.end_post_share).into_iter().enumerate() {
            let g = gz(p);
            let lo = g_lo(p, f.board.max(0.35));
            let h1 = hash_u32(p, bi as u32 + 101);
            let h2 = hash_u32(p, bi as u32 + 211);
            let h3 = hash_u32(p, bi as u32 + 307);
            let dz_top = (h1 - 0.5) * 0.024;
            let d_off = -f.rail_offset * 0.35 + (h2 - 0.5) * 0.008;
            let tone = 0.86 + h3 * 0.26;
            let bp = [p[0] - u[1] * d_off, p[1] + u[0] * d_off];
            let b_paint = Paint::new(&paint.material, tint(paint.colour, tone));
            let bz0 = if z0 > 0.02 { lo.min(g) + z0 } else { lo.min(g) - d.footing.max(0.18) };
            let bz1 = (g + z1 + dz_top).max(bz0 + 0.05);
            uv_box(b, bp, u, f.board, b_depth, bz0, bz1, true, (h2 * 1.2) as f32, &b_paint);
        }
        b.stand(None);
        return;
    }
    let z0_skirt = if z0 <= 0.0 {
        let max_drop = ground.map_or(0.0, |g| {
            let w = measured.unwrap_or(f.slab.max(f.post).max(0.4)).max(0.4);
            run.iter().map(|&p| (g.at(p) - lowest_local_ground(g, p, w)).max(0.0)).fold(0.0f64, f64::max)
        });
        z0.min(-d.footing.max(0.25) - max_drop)
    } else {
        z0
    };
    if f.profile.len() >= 3 {
        let prof: Vec<[f64; 2]> = f.profile.iter().map(|q| [q[0], z0_skirt + q[1] * (z1 - z0_skirt)]).collect();
        for s in run.windows(2) {
            b.extrude(s[0], s[1], &prof, paint);
        }
    }
    let b_ground = b.ground().cloned();
    if f.slab > 0.0 && f.profile.is_empty() && (ground.is_some() || b_ground.is_some()) {
        let t = measured.filter(|m| *m > 0.0).map(|m| m.clamp(0.05, 0.50)).unwrap_or(f.slab);
        let gz = |p: Pt| ground.map(|g| g.at(p)).or_else(|| b_ground.as_ref().map(|g| g.at(p))).unwrap_or(0.0);
        level_wall(b, run, f, t, z0, z1, d, paint, &gz, &|p| ground.map_or_else(|| gz(p), |g| lowest_local_ground(g, p, t.max(0.4))));
    } else if f.slab > 0.0 {
        let t = measured.filter(|m| *m > 0.0).map(|m| m.clamp(0.05, 0.50)).unwrap_or(f.slab);
        for s in run.windows(2) {
            if f.coping[1] > 0.0 && h > f.coping[1] {
                b.bar(s[0], s[1], t, z0_skirt, z1 - f.coping[1], paint);
                b.bar(s[0], s[1], t + 2.0 * f.coping[0], z1 - f.coping[1], z1, paint);
            } else {
                b.bar(s[0], s[1], t, z0_skirt, z1, paint);
            }
        }
        if f.pier > 0.0 && f.pier_spacing > 0.0 {
            for (p, u) in every(run, f.pier_spacing, true, d.end_post_share) {
                b.boxy(p, u, f.pier, f.pier.max(t + 2.0 * f.coping[0]), z0_skirt, z1 + f.pier_rise, paint);
            }
        }
    }
    if f.post > 0.0 && f.spacing > 0.0 {
        for (p, u) in every(run, f.spacing, true, d.end_post_share) {
            b.boxy(p, u, f.post, f.post, z0_skirt, z1, paint);
            if f.post_cap > 0.0 {
                if f.bar > 0.0 && f.bar_depth > 0.0 {
                    beveled_post_cap(b, p, u, f.post, z1, f.post_cap, paint);
                } else {
                    b.revolve(p, f.post_cap, z1, z1 + 2.0 * f.post_cap, &[[0.0, 0.0], [0.5, 1.0], [1.0, 0.0]], d.sides, paint);
                }
            }
            if f.rail_offset > 0.0 && f.bar_depth == 0.0 {
                for share in &f.rails {
                    let zc = z0 + h * share;
                    let o = [p[0] - u[1] * f.rail_offset / 2.0, p[1] + u[0] * f.rail_offset / 2.0];
                    b.boxy(o, [-u[1], u[0]], f.rail_offset, f.post, zc - f.rail / 2.0, zc + f.rail / 2.0, paint);
                }
            }
        }
    }
    let rail_line = shift(run, f.rail_offset);
    for share in &f.rails {
        let zc = z0 + h * share;
        let (r0, r1) = ((zc - f.rail / 2.0).max(z0), (zc + f.rail / 2.0).min(z1));
        if r1 > r0 {
            for s in rail_line.windows(2) {
                b.bar(s[0], s[1], f.rail_depth, r0, r1, paint);
            }
        }
    }
    if f.bar > 0.0 {
        let depth = if f.bar_depth > 0.0 { f.bar_depth } else { f.bar };
        for (p, u) in every(run, f.bar + f.gap, false, d.end_post_share) {
            b.boxy(p, u, f.bar, depth, z0, z1, paint);
            if f.point > 0.0 {
                pointed_tip(b, p, u, f.bar, depth, z1, f.point, paint);
            }
        }
    }
    if f.mesh > 0.0 && f.wire > 0.0 {
        for s in run.windows(2) {
            mesh(b, s[0], s[1], z0.max(0.0), z1, f.mesh, f.wire, paint);
        }
    }
}

const WALL_STEP_M: f64 = 0.15;
const WALL_PANEL_M: f64 = 3.0;

#[allow(clippy::too_many_arguments)]
fn level_wall(b: &mut Builder, run: &[Pt], f: &Form, t: f64, z0: f64, z1: f64, d: &Def, paint: &Paint, gz: &dyn Fn(Pt) -> f64, low: &dyn Fn(Pt) -> f64) {
    let mut panels: Vec<(Vec<Pt>, f64)> = Vec::new();
    let mut held: Vec<Pt> = Vec::new();
    let mut length = 0.0;
    let settle = |pts: Vec<Pt>, panels: &mut Vec<(Vec<Pt>, f64)>| {
        let mean = pts.iter().map(|p| gz(*p)).sum::<f64>() / pts.len() as f64;
        let level = match panels.last() {
            Some((_, was)) if (mean - was).abs() < WALL_STEP_M * 0.8 => *was,
            _ => (mean / WALL_STEP_M).round() * WALL_STEP_M,
        };
        panels.push((pts, level));
    };
    for &p in run {
        if let Some(&q) = held.last() {
            length += (p[0] - q[0]).hypot(p[1] - q[1]);
        }
        held.push(p);
        let rise = (gz(p) - gz(held[0])).abs();
        if length >= WALL_PANEL_M || (rise > WALL_STEP_M && length >= 0.9) {
            settle(std::mem::replace(&mut held, vec![p]), &mut panels);
            length = 0.0;
        }
    }
    if held.len() > 1 {
        settle(held, &mut panels);
    }
    b.stand(Some(0.0));
    let h = z1 - z0;
    let coped = f.coping[1] > 0.0 && h > f.coping[1];
    for (pts, level) in &panels {
        let top = level + z1;
        let bot = if z0 > 0.02 { level + z0 } else { pts.iter().map(|p| low(*p)).fold(*level, f64::min) - d.footing.max(0.25) };
        for s in pts.windows(2) {
            if coped {
                b.bar(s[0], s[1], t, bot, top - f.coping[1], paint);
                b.bar(s[0], s[1], t + 2.0 * f.coping[0], top - f.coping[1], top, paint);
            } else {
                b.bar(s[0], s[1], t, bot, top, paint);
            }
        }
    }
    let at = |p: Pt| {
        panels
            .iter()
            .filter(|(pts, _)| pts.iter().any(|q| (q[0] - p[0]).hypot(q[1] - p[1]) <= 1.05))
            .map(|(_, l)| *l)
            .fold(f64::NEG_INFINITY, f64::max)
    };
    let whole = z0 <= 0.02 && z1 >= 0.7;
    if whole && f.pier > 0.0 && f.pier_spacing > 0.0 {
        for (p, u) in every(run, f.pier_spacing, true, d.end_post_share) {
            let l = at(p);
            if l.is_finite() {
                b.boxy(p, u, f.pier, f.pier.max(t + 2.0 * f.coping[0]), low(p).min(l) - d.footing.max(0.25), l + z1 + f.pier_rise, paint);
            }
        }
    } else if whole && run.len() >= 2 {
        let n = run.len();
        for (p, q, l) in [(run[0], run[1], panels.first()), (run[n - 1], run[n - 2], panels.last())] {
            let (Some((u, _)), Some((_, l))) = (dir(p, q), l) else { continue };
            let side = t + 2.0 * f.coping[0] + 0.07;
            let c = [p[0] + u[0] * side * 0.4, p[1] + u[1] * side * 0.4];
            let foot = low(p).min(*l) - d.footing.max(0.25);
            b.boxy(c, u, side, side, foot, l + z1 + 0.05, paint);
            b.boxy(c, u, side + 0.05, side + 0.05, l + z1 + 0.05, l + z1 + 0.10, paint);
        }
    }
    b.stand(None);
}

#[allow(clippy::too_many_arguments)]
fn mesh(b: &mut Builder, a: Pt, e: Pt, z0: f64, z1: f64, cell: f64, wire: f64, paint: &Paint) {
    let Some((u, len)) = dir(a, e) else { return };
    let n = [-u[1], u[0]];
    let h = z1 - z0;
    let at = |s: f64, z: f64, side: f64| [a[0] + u[0] * s + n[0] * side, a[1] + u[1] * s + n[1] * side, z0 + z];
    let half = wire / std::f64::consts::SQRT_2;
    let off = wire * 0.35;
    let mut c = -h;
    while c < len {
        for up in [true, false] {
            let (za, zb) = if up { ((-c).max(0.0), (len - c).min(h)) } else { ((c + h - len).max(0.0), (c + h).min(h)) };
            if zb - za <= 0.0 {
                continue;
            }
            let s = |z: f64| if up { c + z } else { c + h - z };
            let side = if up { off } else { -off };
            let p0 = at(s(za) - half, za, side);
            let p1 = at(s(za) + half, za, side);
            let p2 = at(s(zb) + half, zb, side);
            let p3 = at(s(zb) - half, zb, side);
            b.quad(p0, p1, p2, p3, paint);
            b.quad(p0, p3, p2, p1, paint);
        }
        c += cell;
    }
}
