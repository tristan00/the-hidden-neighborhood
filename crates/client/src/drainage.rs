use std::f32::consts::TAU;

use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use sim::map::{DrainNode, DrainNodeKind, DrainPipe, MapData, Underpass, Vec2 as MapVec2, KERB_INSET_M, THROAT_DROP_M};

use crate::flora::grass::{GrassMaterial, Meadow};
use crate::geom::{to_bevy, Geo};
use crate::paint::{candy, shade};
use crate::surface::{Surface, SurfaceMaterial, DRAIN_WELLS};
use crate::world_mesh::Chunks;

const CUT_RADIUS_M: f32 = 8.5;
const PIPE_SIDES: usize = 20;
const CHAMBER_SIDES: usize = 28;

#[derive(Resource, Default)]
pub struct DrainShown {
    pub active: bool,
    entity: Option<Entity>,
    lights: Vec<Entity>,
    last_cut: Vec4,
    last_light_pos: MapVec2,
    last_wells_pos: Option<MapVec2>,
}

fn quad_box(g: &mut Geo, pt: &impl Fn(f32, f32, f32) -> Vec3, (s0, s1): (f32, f32), (t0, t1): (f32, f32), (y0, y1): (f32, f32)) {
    let c = [(s0, t0, y0), (s1, t0, y0), (s1, t1, y0), (s0, t1, y0), (s0, t0, y1), (s1, t0, y1), (s1, t1, y1), (s0, t1, y1)].map(|(s, t, y)| pt(s, t, y));
    let mid = c.iter().copied().sum::<Vec3>() * 0.125;
    for [a, b, d, e] in [[4, 5, 6, 7], [0, 3, 2, 1], [1, 2, 6, 5], [0, 4, 7, 3], [2, 3, 7, 6], [0, 1, 5, 4]] {
        g.quad(c[a], c[b], c[d], c[e], (c[a] + c[b] + c[d] + c[e]) * 0.25 - mid);
    }
}

fn node_pt(n: &DrainNode, z0: f32, su: f32, sr: f32) -> impl Fn(f32, f32, f32) -> Vec3 {
    let u = n.facing_unit();
    let r = u.perp();
    let pos = n.pos;
    move |s: f32, t: f32, dy: f32| to_bevy(pos + u * s + r * t, z0 + s * su + t * sr + dy)
}

fn curb_inlet(c: &mut Chunks, map: &MapData, n: &DrainNode) {
    let u = n.facing_unit();
    let r = u.perp();
    let half_w = (n.aperture_w_cm / 200.0).max(0.28);
    let throat_h = n.aperture_h_cm / 100.0;
    let back = n.curb_back_m();
    let s_kerb = -KERB_INSET_M;
    let hood_lo = -THROAT_DROP_M + throat_h;
    let top_y = map.kerb_m.max(0.10).max(hood_lo + 0.022);
    let slope_r = (map.ground_height(n.pos + r * 0.45) - map.ground_height(n.pos - r * 0.45)) / 0.9;
    let pt = node_pt(n, n.surface_z, 0.0, slope_r);
    let g = &mut c.at(n.pos).solid;
    let concrete = candy(182, 178, 170);
    let concrete_dark = shade(concrete, 0.78);
    let iron = candy(58, 60, 62);
    let dark = candy(22, 24, 26);

    g.paint(concrete, Surface::Concrete, 0.2);
    quad_box(g, &pt, (-back, s_kerb), (-(half_w + 0.16), half_w + 0.16), (hood_lo, top_y));
    g.paint(concrete_dark, Surface::Concrete, 0.4);
    for side in [-1.0f32, 1.0] {
        let (t0, t1) = if side < 0.0 { (-(half_w + 0.16), -half_w) } else { (half_w, half_w + 0.16) };
        quad_box(g, &pt, (-back, s_kerb + 0.02), (t0, t1), (-THROAT_DROP_M - 0.04, top_y));
    }
    g.paint(iron, Surface::Galvanised, 0.1);
    quad_box(g, &pt, (s_kerb - 0.04, s_kerb + 0.008), (-(half_w + 0.01), half_w + 0.01), (hood_lo - 0.008, hood_lo + 0.015));
    let lid_c = n.pos + u * ((s_kerb - back) * 0.5);
    let lid_z = n.surface_z + top_y + 0.002;
    g.paint(candy(72, 70, 68), Surface::Galvanised, 0.0);
    g.lathe(to_bevy(lid_c, lid_z), &[(0.23, 0.0), (0.23, 0.008), (0.0, 0.01)], 18);

    g.paint(shade(concrete, 0.88), Surface::Concrete, 0.3);
    g.quad(
        pt(0.26, -half_w - 0.14, 0.004),
        pt(0.26, half_w + 0.14, 0.004),
        pt(s_kerb + 0.02, half_w, -THROAT_DROP_M),
        pt(s_kerb + 0.02, -half_w, -THROAT_DROP_M),
        Vec3::Y,
    );

    let drop = (n.invert_z - n.surface_z).min(-0.35);
    g.paint(dark, Surface::Concrete, 0.8);
    g.quad(
        pt(s_kerb + 0.02, -half_w, -THROAT_DROP_M),
        pt(s_kerb + 0.02, half_w, -THROAT_DROP_M),
        pt(-back, half_w, drop),
        pt(-back, -half_w, drop),
        Vec3::Y,
    );
    g.quad(pt(-back, -half_w, drop), pt(-back, half_w, drop), pt(-back, half_w, hood_lo), pt(-back, -half_w, hood_lo), Vec3::new(u.x, 0.0, -u.y));
    for side in [-1.0f32, 1.0] {
        let t = side * half_w;
        let inward = Vec3::new(-r.x * side, 0.0, r.y * side);
        g.quad(pt(s_kerb + 0.02, t, -THROAT_DROP_M), pt(-back, t, drop), pt(-back, t, hood_lo), pt(s_kerb + 0.02, t, hood_lo), inward);
    }
}

fn grate_inlet(c: &mut Chunks, map: &MapData, n: &DrainNode) {
    let u = n.facing_unit();
    let r = u.perp();
    let half = 0.27;
    let slope_u = (map.ground_height(n.pos + u * 0.3) - map.ground_height(n.pos - u * 0.3)) / 0.6;
    let slope_r = (map.ground_height(n.pos + r * 0.3) - map.ground_height(n.pos - r * 0.3)) / 0.6;
    let pt = node_pt(n, n.surface_z, slope_u, slope_r);
    let g = &mut c.at(n.pos).solid;

    g.paint(candy(54, 56, 58), Surface::Galvanised, 0.0);
    quad_box(g, &pt, (-half, half), (-half, -half + 0.045), (-0.02, 0.016));
    quad_box(g, &pt, (-half, half), (half - 0.045, half), (-0.02, 0.016));
    quad_box(g, &pt, (-half, -half + 0.045), (-half, half), (-0.02, 0.016));
    quad_box(g, &pt, (half - 0.045, half), (-half, half), (-0.02, 0.016));

    g.paint(candy(16, 18, 20), Surface::Plain, 0.0);
    let inner = half - 0.042;
    g.quad(pt(-inner, -inner, -0.012), pt(inner, -inner, -0.012), pt(inner, inner, -0.012), pt(-inner, inner, -0.012), Vec3::Y);

    let slot_m = (n.aperture_w_cm / 100.0).clamp(0.045, 0.09);
    let bar_w = 0.022;
    let pitch = slot_m + bar_w;
    let count = ((2.0 * inner / pitch).floor() as i32).max(3);
    g.paint(candy(74, 72, 70), Surface::Galvanised, 0.0);
    for i in 0..count {
        let t = -inner + (i as f32 + 0.5) * (2.0 * inner / count as f32);
        quad_box(g, &pt, (-inner, inner), (t - bar_w * 0.5, t + bar_w * 0.5), (-0.004, 0.015));
    }
    quad_box(g, &pt, (-0.016, 0.016), (-inner, inner), (-0.004, 0.015));
}

fn headwall_portal(c: &mut Chunks, map: &MapData, n: &DrainNode) {
    let u = n.facing_unit();
    let r = u.perp();
    let rad = n.radius_m.max(0.32);
    let base_z = n.invert_z;
    let top_y = (2.0 * rad + 0.30).max(n.surface_z - base_z + 0.14);
    let hw = rad + 0.36;
    let pt = node_pt(n, base_z, 0.0, 0.0);
    let g = &mut c.at(n.pos).solid;
    let concrete = candy(174, 170, 162);
    let concrete_dark = shade(concrete, 0.78);

    let fwd = Vec3::new(u.x, 0.0, -u.y);
    g.paint(concrete, Surface::Concrete, 0.3);
    quad_box(g, &pt, (-0.28, 0.04), (-hw, hw), (2.0 * rad, top_y));
    quad_box(g, &pt, (-0.28, 0.04), (-rad, rad), (-0.24, 0.0));
    for side in [-1.0f32, 1.0] {
        let (t0, t1) = if side < 0.0 { (-hw, -rad) } else { (rad, hw) };
        quad_box(g, &pt, (-0.28, 0.04), (t0, t1), (-0.24, 2.0 * rad));
    }

    let collar_r = rad + 0.07;
    let ring_pt = |s: f32, rad_k: f32, i: usize| {
        let a = i as f32 / PIPE_SIDES as f32 * TAU;
        pt(s, a.cos() * rad_k, rad + a.sin() * rad_k)
    };
    for i in 0..PIPE_SIDES {
        let am = (i as f32 + 0.5) / PIPE_SIDES as f32 * TAU;
        let ct = if am.cos() >= 0.0 { rad } else { -rad };
        let cy = if am.sin() >= 0.0 { 2.0 * rad } else { 0.0 };
        g.tri(pt(0.04, ct, cy), ring_pt(0.04, rad, i), ring_pt(0.04, rad, i + 1), fwd);
        g.tri(pt(-0.28, ct, cy), ring_pt(-0.28, rad, i + 1), ring_pt(-0.28, rad, i), -fwd);
    }
    g.paint(shade(concrete, 0.92), Surface::Concrete, 0.1);
    for i in 0..PIPE_SIDES {
        let (a0, a1) = (ring_pt(0.02, collar_r, i), ring_pt(0.02, collar_r, i + 1));
        let (b0, b1) = (ring_pt(0.14, collar_r, i), ring_pt(0.14, collar_r, i + 1));
        let (c0, c1) = (ring_pt(0.14, rad, i), ring_pt(0.14, rad, i + 1));
        let out = (a0 + a1) * 0.5 - pt(0.02, 0.0, rad);
        g.quad(a0, a1, b1, b0, out);
        g.quad(b0, b1, c1, c0, fwd);
    }

    g.paint(candy(24, 26, 28), Surface::Concrete, 0.7);
    let back_c = pt(-1.4, 0.0, rad);
    for i in 0..PIPE_SIDES {
        let (p0, p1) = (ring_pt(0.14, rad, i), ring_pt(0.14, rad, i + 1));
        let (q0, q1) = (ring_pt(-1.4, rad, i), ring_pt(-1.4, rad, i + 1));
        let inward = pt(-0.6, 0.0, rad) - (p0 + p1 + q0 + q1) * 0.25;
        g.quad(p0, p1, q1, q0, inward);
        g.tri(back_c, q0, q1, Vec3::new(u.x, 0.0, -u.y));
    }

    if let Some((outer, inner, half_w, outer_z, inner_z)) = n.chute_span(map) {
        let cut_hw = half_w + 0.24;
        let apron_len = outer.dist(inner).max(0.5);
        let p_end = outer + u * 0.1;
        let z_end = map.ground_height(p_end);

        g.paint(shade(concrete, 0.84), Surface::Concrete, 0.4);
        g.quad(
            to_bevy(p_end - r * cut_hw, z_end + 0.01),
            to_bevy(p_end + r * cut_hw, z_end + 0.01),
            to_bevy(inner + r * cut_hw, inner_z + 0.01),
            to_bevy(inner - r * cut_hw, inner_z + 0.01),
            Vec3::Y,
        );

        let steps = 5usize;
        for side in [-1.0f32, 1.0] {
            let inward = Vec3::new(-r.x * side, 0.0, r.y * side);
            let t_in = side * cut_hw;
            let t_out = side * (cut_hw + 0.18);
            for k in 0..steps {
                let (f0, f1) = (k as f32 / steps as f32, (k + 1) as f32 / steps as f32);
                let (a0, a1) = (inner.lerp(p_end, f0), inner.lerp(p_end, f1));
                let (za0, za1) = (inner_z + (z_end - inner_z) * f0, inner_z + (z_end - inner_z) * f1);
                let (g0, g1) = (
                    (map.ground_height(a0 + r * t_in) + 0.06).max(za0 + 0.12),
                    (map.ground_height(a1 + r * t_in) + 0.06).max(za1 + 0.12),
                );
                let (c0, c1) = if k == 0 {
                    ((base_z + top_y).max(g0), g1)
                } else {
                    (g0, g1)
                };
                g.paint(concrete_dark, Surface::Concrete, 0.45);
                g.quad(
                    to_bevy(a0 + r * t_in, za0 - 0.04),
                    to_bevy(a1 + r * t_in, za1 - 0.04),
                    to_bevy(a1 + r * t_in, c1),
                    to_bevy(a0 + r * t_in, c0),
                    inward,
                );
                g.paint(shade(concrete, 0.9), Surface::Concrete, 0.35);
                g.quad(
                    to_bevy(a0 + r * t_in, c0),
                    to_bevy(a1 + r * t_in, c1),
                    to_bevy(a1 + r * t_out, c1),
                    to_bevy(a0 + r * t_out, c0),
                    Vec3::Y,
                );
                g.paint(concrete_dark, Surface::Concrete, 0.5);
                g.quad(
                    to_bevy(a0 + r * t_out, za0 - 0.1),
                    to_bevy(a1 + r * t_out, za1 - 0.1),
                    to_bevy(a1 + r * t_out, c1),
                    to_bevy(a0 + r * t_out, c0),
                    -inward,
                );
            }
        }

        if n.kind == DrainNodeKind::Outfall {
            g.paint(candy(108, 104, 96), Surface::Stone, 0.4);
            for k in 0..7 {
                let frac = (k as f32 - 3.0) / 3.0;
                let s_rock = (0.35 + (k % 3) as f32 * 0.25).min(apron_len - 0.2);
                let t = s_rock / apron_len;
                let rz = inner_z + (outer_z - inner_z) * t;
                let rock_p = inner + u * s_rock + r * (frac * half_w * 0.85);
                g.blob(to_bevy(rock_p, rz + 0.045), Vec3::new(0.13, 0.07, 0.11), 5);
            }
        }
    }
}

fn underpass_mesh(c: &mut Chunks, map: &MapData, u: &Underpass) {
    let (dir, _) = u.frame();
    let perp = dir.perp();
    let mid = u.a.lerp(u.b, 0.5);
    let g = &mut c.at(mid).solid;
    let concrete = candy(166, 162, 154);
    let concrete_dark = shade(concrete, 0.78);
    let floor_col = candy(132, 130, 124);
    let at = |t: f32, lat: f32, dy: f32| to_bevy(u.a.lerp(u.b, t) + perp * lat, u.floor_at(t) + dy);

    g.paint(floor_col, Surface::Concrete, 0.4);
    g.quad(at(0.0, -u.half_width_m, 0.045), at(1.0, -u.half_width_m, 0.045), at(1.0, u.half_width_m, 0.045), at(0.0, u.half_width_m, 0.045), Vec3::Y);

    let thick = 0.7;
    for side in [-1.0f32, 1.0] {
        let (l0, l1) = if side < 0.0 { (-u.half_width_m - thick, -u.half_width_m) } else { (u.half_width_m, u.half_width_m + thick) };
        g.paint(concrete, Surface::Concrete, 0.25);
        quad_box(g, &at, (0.0, 1.0), (l0, l1), (-0.35, u.clear_h_m + 0.24));
        for (end_t, out_s) in [(0.0f32, -1.0f32), (1.0, 1.0)] {
            let p_in = u.a.lerp(u.b, end_t) + perp * (side * (u.half_width_m + 0.08));
            let p_out = p_in + dir * (out_s * 1.1) + perp * (side * 0.75);
            let w_n = ((p_out - p_in).norm().perp() * side * out_s).norm();
            let base = u.floor_at(end_t) - 0.25;
            let top_in = u.floor_at(end_t) + u.clear_h_m + 0.18;
            let top_out = map.ground_height(p_out) + 0.35;
            let wing = |o: f32| [to_bevy(p_in + w_n * o, base), to_bevy(p_out + w_n * o, base), to_bevy(p_out + w_n * o, top_out), to_bevy(p_in + w_n * o, top_in)];
            let (q0, q1) = (wing(0.0), wing(0.24));
            let n3 = Vec3::new(w_n.x, 0.0, -w_n.y);
            g.paint(concrete_dark, Surface::Concrete, 0.45);
            g.quad(q0[0], q0[1], q0[2], q0[3], -n3);
            g.quad(q1[0], q1[1], q1[2], q1[3], n3);
            g.quad(q0[3], q0[2], q1[2], q1[3], Vec3::Y);
        }
    }

    g.paint(concrete_dark, Surface::Concrete, 0.35);
    quad_box(g, &at, (0.0, 1.0), (-u.half_width_m - thick, u.half_width_m + thick), (u.clear_h_m, u.clear_h_m + 0.26));
}

pub fn build(c: &mut Chunks, map: &MapData) {
    for n in &map.drain_nodes {
        match n.kind {
            DrainNodeKind::CurbInlet => curb_inlet(c, map, n),
            DrainNodeKind::GrateInlet => grate_inlet(c, map, n),
            DrainNodeKind::CulvertPortal | DrainNodeKind::Outfall => headwall_portal(c, map, n),
            DrainNodeKind::Junction => {}
        }
    }
    for u in &map.underpasses {
        underpass_mesh(c, map, u);
    }
}

fn excavation_wells(map: &MapData, near: MapVec2) -> [[Vec4; 2]; DRAIN_WELLS] {
    let mut list: Vec<(u8, f32, [Vec4; 2])> = Vec::new();
    for n in &map.drain_nodes {
        let Some((c, u, hl, hw, cut_z)) = n.excavation_box(map) else { continue };
        let prio = if matches!(n.kind, DrainNodeKind::Outfall | DrainNodeKind::CulvertPortal) { 0 } else { 1 };
        let d = c.dist(near);
        list.push((prio, d, [Vec4::new(c.x, -c.y, u.x, -u.y), Vec4::new(hl, hw, cut_z, 0.0)]));
    }
    list.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
    let mut out = [[Vec4::ZERO; 2]; DRAIN_WELLS];
    for (slot, (_, _, w)) in out.iter_mut().zip(list.into_iter().take(DRAIN_WELLS)) {
        *slot = w;
    }
    out
}

fn pipe_profile_y(p: &DrainPipe, ang: f32, rad_k: f32) -> (f32, f32) {
    let lat = ang.cos() * rad_k;
    let raw_y = p.radius_m + ang.sin() * rad_k;
    let y = if ang.sin() < 0.0 {
        p.invert_rise(lat).min(raw_y)
    } else {
        raw_y
    };
    (lat, y)
}

fn pipe_tunnel(g: &mut Geo, nodes: &[DrainNode], p: &DrainPipe) {
    let (a0, b0) = p.ends(nodes);
    let d0 = b0 - a0;
    let total = d0.len();
    if total < 0.25 {
        return;
    }
    let u = d0 / total;
    let r = u.perp();
    let rad = p.radius_m;
    let ra = nodes[p.from as usize].radius_m;
    let rb = nodes[p.to as usize].radius_m;
    let segs = (total / 2.4).ceil().max(2.0) as usize;
    let wall_col = candy(136, 134, 128);
    let joint_col = shade(wall_col, 0.72);
    let s_bounds = |lat: f32| -> (f32, f32) {
        let sa = (ra * ra - lat * lat).max(0.0).sqrt().min(total * 0.35);
        let sb = total - (rb * rb - lat * lat).max(0.0).sqrt().min(total * 0.35);
        (sa, sb.max(sa + 0.05))
    };
    let ring = |seg_t: f32, rad_k: f32, i: usize| {
        let ang = i as f32 / PIPE_SIDES as f32 * TAU;
        let (lat, dy) = pipe_profile_y(p, ang, rad_k);
        let (sa, sb) = s_bounds(lat);
        let s = sa + (sb - sa) * seg_t;
        let frac = (s / total).clamp(0.0, 1.0);
        let xy = a0 + u * s + r * lat;
        let z = p.from_z + (p.to_z - p.from_z) * frac + dy;
        to_bevy(xy, z)
    };
    for s in 0..segs {
        let (t0, t1) = (s as f32 / segs as f32, (s + 1) as f32 / segs as f32);
        let tm = (t0 + t1) * 0.5;
        let center_mid = to_bevy(a0.lerp(b0, tm), p.from_z + (p.to_z - p.from_z) * tm + rad);
        g.paint(if s % 2 == 0 { wall_col } else { shade(wall_col, 0.94) }, Surface::Concrete, 0.35);
        for i in 0..PIPE_SIDES {
            let (p0, p1) = (ring(t0, rad, i), ring(t0, rad, i + 1));
            let (q0, q1) = (ring(t1, rad, i), ring(t1, rad, i + 1));
            let inward = center_mid - (p0 + p1 + q0 + q1) * 0.25;
            g.quad(p0, p1, q1, q0, inward);
        }
        if s > 0 {
            let dt = (0.035 / total).min(0.04);
            let tj0 = (t0 - dt).max(0.01);
            let tj1 = (t0 + dt).min(0.99);
            let jm = to_bevy(a0.lerp(b0, t0), p.from_z + (p.to_z - p.from_z) * t0 + rad);
            g.paint(joint_col, Surface::Concrete, 0.6);
            for i in 0..PIPE_SIDES {
                let (p0, p1) = (ring(tj0, rad - 0.006, i), ring(tj0, rad - 0.006, i + 1));
                let (q0, q1) = (ring(tj1, rad - 0.006, i), ring(tj1, rad - 0.006, i + 1));
                let inward = jm - (p0 + p1 + q0 + q1) * 0.25;
                g.quad(p0, p1, q1, q0, inward);
            }
        }
    }
    let ch_w = rad * 0.42;
    g.paint(candy(54, 72, 82), Surface::Asphalt, 0.1);
    g.quad(
        to_bevy(a0 - r * ch_w, p.from_z + 0.014),
        to_bevy(a0 + r * ch_w, p.from_z + 0.014),
        to_bevy(b0 + r * ch_w, p.to_z + 0.014),
        to_bevy(b0 - r * ch_w, p.to_z + 0.014),
        Vec3::Y,
    );
}

fn chamber_and_chute(g: &mut Geo, map: &MapData, idx: usize, n: &DrainNode) {
    let cen = n.chamber_pos();
    let rad = n.radius_m;
    let lo = n.invert_z;
    let concrete = candy(132, 128, 120);

    let mut openings: Vec<(MapVec2, f32, f32, f32, Option<DrainPipe>)> = Vec::new();
    let mut max_pr = 0.26f32;
    for dp in &map.drain_pipes {
        let (other, pz) = if dp.from as usize == idx {
            (Some(map.drain_nodes[dp.to as usize].chamber_pos()), dp.from_z)
        } else if dp.to as usize == idx {
            (Some(map.drain_nodes[dp.from as usize].chamber_pos()), dp.to_z)
        } else {
            (None, 0.0)
        };
        if let Some(op) = other {
            let d = op - cen;
            let l = d.len();
            if l > 1e-3 {
                max_pr = max_pr.max(dp.radius_m);
                openings.push((d / l, dp.radius_m.min(rad * 0.98), pz, dp.radius_m, Some(*dp)));
            }
        }
    }
    let hi = (lo + max_pr).min(n.surface_z - 0.16).max(lo + 0.24);
    let chute = n.chute_span(map);
    if let Some((outer, inner, half_w, _, inner_z)) = chute {
        let d = outer - inner;
        let l = d.len();
        if l > 1e-3 {
            let end_hw = half_w.min(rad * 0.96);
            openings.push((d / l, end_hw, inner_z, hi - inner_z + 0.1, None));
        }
    }

    let mut angles: Vec<f32> = (0..CHAMBER_SIDES).map(|i| i as f32 / CHAMBER_SIDES as f32 * TAU).collect();
    for &(dir, hw, _, _, _) in &openings {
        let ca = dir.y.atan2(dir.x);
        let delta = (hw / rad).clamp(0.0, 0.999).asin();
        angles.push((ca - delta).rem_euclid(TAU));
        angles.push((ca + delta).rem_euclid(TAU));
    }
    angles.sort_by(f32::total_cmp);
    angles.dedup_by(|a, b| (*a - *b).abs() < 1e-4);
    if angles.len() > 2 && TAU - angles[angles.len() - 1] + angles[0] < 1e-4 {
        angles.pop();
    }

    let portal_span = |radial: MapVec2| -> Option<(f32, f32)> {
        let mut hit = false;
        let mut bot = f32::INFINITY;
        let mut top = f32::NEG_INFINITY;
        for &(dir, hw, pz, pr, pipe) in &openings {
            if radial.dot(dir) <= 0.0 {
                continue;
            }
            let lat = dir.cross(radial).abs() * rad;
            if lat < hw {
                hit = true;
                let a_top = pz + pr + (pr * pr - lat * lat).max(0.0).sqrt();
                let a_bot = match pipe {
                    Some(dp) => {
                        let edge = pr * 0.951;
                        let rise = if lat <= edge {
                            dp.invert_rise(lat)
                        } else {
                            let f = ((lat - edge) / (pr - edge).max(1e-4)).clamp(0.0, 1.0);
                            let base_r = dp.invert_rise(edge);
                            base_r + (pr - base_r) * f
                        };
                        pz + rise
                    }
                    None => pz,
                };
                bot = bot.min(a_bot);
                top = top.max(a_top);
            }
        }
        hit.then_some((bot, top))
    };

    g.paint(concrete, Surface::Concrete, 0.45);
    let mid_c = to_bevy(cen, (lo + hi) * 0.5);
    let rpt = |a: f32, y: f32| to_bevy(cen + MapVec2::new(a.cos() * rad, a.sin() * rad), y);
    let n_ang = angles.len();
    for i in 0..n_ang {
        let a0 = angles[i];
        let a1 = if i + 1 < n_ang { angles[i + 1] } else { angles[0] + TAU };
        let da = a1 - a0;
        if da < 1e-4 {
            continue;
        }
        let eps = (da * 0.02).min(1e-3);
        let (ea0, ea1) = (a0 + eps, a1 - eps);
        let s0 = portal_span(MapVec2::new(ea0.cos(), ea0.sin()));
        let s1 = portal_span(MapVec2::new(ea1.cos(), ea1.sin()));
        match (s0, s1) {
            (Some((b0, t0)), Some((b1, t1))) => {
                if t0 < hi - 0.01 || t1 < hi - 0.01 {
                    let (p0, p1) = (rpt(a0, t0.clamp(lo, hi)), rpt(a1, t1.clamp(lo, hi)));
                    let (q0, q1) = (rpt(a0, hi), rpt(a1, hi));
                    let inward = mid_c - (p0 + p1 + q0 + q1) * 0.25;
                    g.quad(p0, p1, q1, q0, inward);
                }
                if b0 > lo + 0.01 || b1 > lo + 0.01 {
                    let (p0, p1) = (rpt(a0, lo), rpt(a1, lo));
                    let (q0, q1) = (rpt(a0, b0.clamp(lo, hi)), rpt(a1, b1.clamp(lo, hi)));
                    let inward = mid_c - (p0 + p1 + q0 + q1) * 0.25;
                    g.quad(p0, p1, q1, q0, inward);
                }
            }
            _ => {
                let (p0, p1) = (rpt(a0, lo), rpt(a1, lo));
                let (q0, q1) = (rpt(a0, hi), rpt(a1, hi));
                let inward = mid_c - (p0 + p1 + q0 + q1) * 0.25;
                g.quad(p0, p1, q1, q0, inward);
            }
        }
        g.tri(to_bevy(cen, lo + 0.006), rpt(a0, lo + 0.006), rpt(a1, lo + 0.006), Vec3::Y);
    }

    let wr = (rad * 0.42).min(0.24);
    g.paint(candy(54, 72, 82), Surface::Asphalt, 0.1);
    for i in 0..PIPE_SIDES {
        let a0 = i as f32 / PIPE_SIDES as f32 * TAU;
        let a1 = (i + 1) as f32 / PIPE_SIDES as f32 * TAU;
        g.tri(
            to_bevy(cen, lo + 0.014),
            to_bevy(cen + MapVec2::new(a0.cos() * wr, a0.sin() * wr), lo + 0.014),
            to_bevy(cen + MapVec2::new(a1.cos() * wr, a1.sin() * wr), lo + 0.014),
            Vec3::Y,
        );
    }

    if let Some((outer, inner, half_w, outer_z, inner_z)) = chute {
        let d = inner - outer;
        let len = d.len().max(1e-4);
        let u = d / len;
        let r = u.perp();
        let end_hw = half_w.min(rad * 0.96);
        let chord = (rad * rad - end_hw * end_hw).max(0.0).sqrt().min(len * 0.65);
        let rim = inner - u * chord;
        g.paint(shade(concrete, 0.9), Surface::Concrete, 0.3);
        g.quad(
            to_bevy(outer - r * half_w, outer_z + 0.008),
            to_bevy(outer + r * half_w, outer_z + 0.008),
            to_bevy(rim + r * end_hw, inner_z + 0.008),
            to_bevy(rim - r * end_hw, inner_z + 0.008),
            Vec3::Y,
        );
        let top_out = outer_z + if n.kind == DrainNodeKind::CurbInlet { (n.aperture_h_cm / 100.0).clamp(0.06, 0.14) } else { 0.12 };
        let top_in = hi.max(inner_z + 0.08);
        for side in [-1.0f32, 1.0] {
            let p_out = outer + r * (side * half_w);
            let p_in = rim + r * (side * end_hw);
            let edge = p_in - p_out;
            let inward_2d = (edge.perp() * (-side)).norm();
            let inward = Vec3::new(inward_2d.x, 0.0, -inward_2d.y);
            g.quad(
                to_bevy(p_out, outer_z),
                to_bevy(p_in, inner_z),
                to_bevy(p_in, top_in),
                to_bevy(p_out, top_out),
                inward,
            );
        }
    }
}

fn underground_mesh(map: &MapData) -> Mesh {
    let mut g = Geo::default();
    if !map.drain_nodes.is_empty() {
        let mut lo_x = f32::INFINITY;
        let mut lo_y = f32::INFINITY;
        let mut hi_x = f32::NEG_INFINITY;
        let mut hi_y = f32::NEG_INFINITY;
        let mut max_depth = 0.8f32;
        for n in &map.drain_nodes {
            let c = n.chamber_pos();
            lo_x = lo_x.min(c.x);
            lo_y = lo_y.min(c.y);
            hi_x = hi_x.max(c.x);
            hi_y = hi_y.max(c.y);
            max_depth = max_depth.max(map.terrain_height(c) - n.invert_z + 0.08);
        }
        let pad = CUT_RADIUS_M + 4.0;
        let (x0, y0, x1, y1) = (lo_x - pad, lo_y - pad, hi_x + pad, hi_y + pad);
        let step = 6.0f32;
        let nx = ((x1 - x0) / step).ceil().max(1.0) as usize;
        let ny = ((y1 - y0) / step).ceil().max(1.0) as usize;
        let soil_pt = |ix: usize, iy: usize| {
            let p = MapVec2::new(x0 + (x1 - x0) * ix as f32 / nx as f32, y0 + (y1 - y0) * iy as f32 / ny as f32);
            to_bevy(p, map.terrain_height(p) - max_depth)
        };
        g.paint(candy(40, 34, 28), Surface::Soil, 0.0);
        for iy in 0..ny {
            for ix in 0..nx {
                g.quad(soil_pt(ix, iy), soil_pt(ix + 1, iy), soil_pt(ix + 1, iy + 1), soil_pt(ix, iy + 1), Vec3::Y);
            }
        }
    }
    for p in &map.drain_pipes {
        pipe_tunnel(&mut g, &map.drain_nodes, p);
    }
    for (idx, n) in map.drain_nodes.iter().enumerate() {
        chamber_and_chute(&mut g, map, idx, n);
    }
    g.into_mesh()
}

pub fn reset_drain_visuals(world: &mut World) {
    if let Some((w_h, g_h)) = world.get_resource::<crate::scene::IndoorMat>().map(|m| (m.world.clone(), m.ground.clone())) {
        let mut mats = world.resource_mut::<Assets<SurfaceMaterial>>();
        if let Some(mut mat) = mats.get_mut(&w_h) {
            mat.extension.drain_cut = Vec4::ZERO;
        }
        if let Some(mut mat) = mats.get_mut(&g_h) {
            mat.extension.drain_cut = Vec4::ZERO;
            mat.extension.drain_wells = default();
        };
    }
    if let Some(gm_h) = world.get_resource::<Meadow>().map(|m| m.mat.clone()) {
        if let Some(mut g) = world.resource_mut::<Assets<GrassMaterial>>().get_mut(&gm_h) {
            g.extension.drain_cut = Vec4::ZERO;
        }
    }
    world.insert_resource(DrainShown::default());
}

pub struct DrainMats<'a> {
    pub surfaces: &'a mut Assets<SurfaceMaterial>,
    pub grass: &'a mut Assets<GrassMaterial>,
    pub meadow: Option<&'a Meadow>,
    pub world: &'a Handle<SurfaceMaterial>,
    pub ground: &'a Handle<SurfaceMaterial>,
    pub drain: &'a Handle<SurfaceMaterial>,
}

pub fn update_drainage(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    mats: DrainMats<'_>,
    shown: &mut DrainShown,
    map: &MapData,
    p: MapVec2,
    feet_z: f32,
) {
    if shown.last_wells_pos.is_none_or(|prev| prev.dist(p) > 8.0) {
        shown.last_wells_pos = Some(p);
        let wells = excavation_wells(map, p);
        if let Some(mut gm) = mats.surfaces.get_mut(mats.ground) {
            gm.extension.drain_wells = wells;
        }
    }

    let underground = map.in_drain_at(p, feet_z, 0.35);

    let apply_cut = |surfaces: &mut Assets<SurfaceMaterial>, grass_mats: &mut Assets<GrassMaterial>, cut: Vec4| {
        if let Some(mut m) = surfaces.get_mut(mats.world) {
            m.extension.drain_cut = cut;
        }
        if let Some(mut gm) = surfaces.get_mut(mats.ground) {
            gm.extension.drain_cut = cut;
        }
        if let Some(md) = mats.meadow {
            if let Some(mut g) = grass_mats.get_mut(&md.mat) {
                g.extension.drain_cut = cut;
            }
        }
    };

    if !underground {
        if shown.active {
            if let Some(e) = shown.entity.take() {
                commands.entity(e).despawn();
            }
            for l in shown.lights.drain(..) {
                commands.entity(l).despawn();
            }
            apply_cut(mats.surfaces, mats.grass, Vec4::ZERO);
            shown.active = false;
            shown.last_cut = Vec4::ZERO;
        }
        return;
    }

    if !shown.active {
        let mesh = meshes.add(underground_mesh(map));
        shown.entity = Some(commands.spawn((NotShadowCaster, Mesh3d(mesh), MeshMaterial3d(mats.drain.clone()))).id());
        shown.active = true;
        shown.last_light_pos = MapVec2::new(f32::INFINITY, f32::INFINITY);
    }

    let cut_y = feet_z - 6.0;
    let cut = Vec4::new(p.x, -p.y, cut_y, CUT_RADIUS_M);
    if shown.last_cut.distance(cut) > 0.02 {
        shown.last_cut = cut;
        apply_cut(mats.surfaces, mats.grass, cut);
    }

    if p.dist(shown.last_light_pos) > 1.5 {
        shown.last_light_pos = p;
        for l in shown.lights.drain(..) {
            commands.entity(l).despawn();
        }
        let mut spots: Vec<Vec3> = vec![to_bevy(p, feet_z + 0.45)];
        for n in &map.drain_nodes {
            let c = n.chamber_pos();
            if c.dist(p) < CUT_RADIUS_M && spots.len() < 4 {
                spots.push(to_bevy(c, n.invert_z + 0.55));
            }
        }
        for at in spots {
            let e = commands
                .spawn((
                    PointLight {
                        color: Color::srgb(0.95, 0.9, 0.8),
                        intensity: 18_000.0,
                        range: 14.0,
                        shadow_maps_enabled: false,
                        ..default()
                    },
                    Transform::from_translation(at),
                ))
                .id();
            shown.lights.push(e);
        }
    }
}
