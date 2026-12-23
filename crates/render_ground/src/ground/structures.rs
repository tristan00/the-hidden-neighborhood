use map::schema::{Map, Steps, Tunnel, Underpass};
use render_kit::plane::dir;
use render_kit::{Builder, Paint, Pt, P3};

pub fn draw(b: &mut Builder, map: &Map) {
    let ground = b.ground().cloned();
    b.stand(Some(0.0));
    for u in &map.underpasses {
        draw_underpass(b, u);
    }
    for t in &map.tunnels {
        draw_tunnel(b, t, ground.as_ref());
    }
    for s in &map.steps {
        draw_steps(b, s, ground.as_ref());
    }
    b.stand(None);
}

fn sloped_box_faces(
    b: &mut Builder,
    a: Pt,
    e: Pt,
    width: f64,
    za0: f64,
    za1: f64,
    zb0: f64,
    zb1: f64,
    body_paint: &Paint,
    bottom_paint: &Paint,
) {
    let Some((u, _)) = dir(a, e) else { return };
    let n = [-u[1] * width * 0.5, u[0] * width * 0.5];
    let p = |q: Pt, s: f64, z: f64| -> P3 { [q[0] + n[0] * s, q[1] + n[1] * s, z] };
    let (a_l0, a_r0, a_l1, a_r1) = (p(a, 1.0, za0), p(a, -1.0, za0), p(a, 1.0, za1), p(a, -1.0, za1));
    let (e_l0, e_r0, e_l1, e_r1) = (p(e, 1.0, zb0), p(e, -1.0, zb0), p(e, 1.0, zb1), p(e, -1.0, zb1));
    b.quad(a_l1, e_l1, e_r1, a_r1, body_paint);
    b.quad(a_r0, e_r0, e_l0, a_l0, bottom_paint);
    b.quad(a_l0, e_l0, e_l1, a_l1, body_paint);
    b.quad(e_r0, a_r0, a_r1, e_r1, body_paint);
    b.quad(a_r0, a_l0, a_l1, a_r1, body_paint);
    b.quad(e_l0, e_r0, e_r1, e_l1, body_paint);
}

fn sloped_box(b: &mut Builder, a: Pt, e: Pt, width: f64, za0: f64, za1: f64, zb0: f64, zb1: f64, paint: &Paint) {
    sloped_box_faces(b, a, e, width, za0, za1, zb0, zb1, paint, paint);
}

fn draw_underpass(b: &mut Builder, u: &Underpass) {
    let Some((ax, len)) = dir(u.a, u.b) else { return };
    if len < 0.5 || u.half_width <= 0.1 || u.clear_h <= 0.5 {
        return;
    }
    let perp = [-ax[1], ax[0]];
    let hw = u.half_width;
    let wall_t = 0.48;
    let slab_t = 0.52;
    let floor_paint = Paint::new("concrete", [134, 134, 130]);
    let wall_paint = Paint::new("wall/concrete", [148, 146, 140]);
    let soffit_paint = Paint::new("bridge", [112, 112, 110]);
    let header_paint = Paint::new("wall/concrete", [162, 160, 152]);

    sloped_box(b, u.a, u.b, hw * 2.0 + wall_t * 2.0, u.floor_a_z - 0.18, u.floor_a_z, u.floor_b_z - 0.18, u.floor_b_z, &floor_paint);
    sloped_box_faces(
        b,
        u.a,
        u.b,
        hw * 2.0 + wall_t * 2.0,
        u.floor_a_z + u.clear_h,
        u.floor_a_z + u.clear_h + slab_t,
        u.floor_b_z + u.clear_h,
        u.floor_b_z + u.clear_h + slab_t,
        &wall_paint,
        &soffit_paint,
    );

    for side in [-1.0_f64, 1.0] {
        let off = side * (hw + wall_t * 0.5);
        let wa = [u.a[0] + perp[0] * off, u.a[1] + perp[1] * off];
        let wb = [u.b[0] + perp[0] * off, u.b[1] + perp[1] * off];
        sloped_box(b, wa, wb, wall_t, u.floor_a_z - 0.15, u.floor_a_z + u.clear_h + slab_t, u.floor_b_z - 0.15, u.floor_b_z + u.clear_h + slab_t, &wall_paint);
    }

    for (end_pt, end_z, out_dir) in [(u.a, u.floor_a_z, [-ax[0], -ax[1]]), (u.b, u.floor_b_z, ax)] {
        let head_c = [end_pt[0] + out_dir[0] * 0.18, end_pt[1] + out_dir[1] * 0.18];
        b.boxy(head_c, out_dir, 0.36, hw * 2.0 + wall_t * 2.4, end_z + u.clear_h - 0.06, end_z + u.clear_h + slab_t + 0.16, &header_paint);
        let wing_len = (u.clear_h * 0.72).clamp(1.6, 3.6);
        let wing_t = 0.38;
        for side in [-1.0_f64, 1.0] {
            let root = [end_pt[0] + perp[0] * side * (hw + wall_t * 0.5), end_pt[1] + perp[1] * side * (hw + wall_t * 0.5)];
            let splay = [out_dir[0] * 0.866 + perp[0] * side * 0.5, out_dir[1] * 0.866 + perp[1] * side * 0.5];
            let tip = [root[0] + splay[0] * wing_len, root[1] + splay[1] * wing_len];
            sloped_box(b, root, tip, wing_t, end_z - 0.20, end_z + u.clear_h + slab_t * 0.8, end_z - 0.20, end_z + 0.65, &wall_paint);
        }
    }
}

fn draw_tunnel(b: &mut Builder, t: &Tunnel, ground: Option<&render_kit::Grid>) {
    if t.line.len() < 2 || t.width <= 0.3 || t.height <= 0.5 {
        return;
    }
    let stone_like = matches!(t.kind.as_str(), "rail" | "railway" | "canal" | "pedestrian" | "footway");
    let wall_paint = if stone_like { Paint::new("wall/concrete", [132, 126, 118]) } else { Paint::new("wall/concrete", [150, 148, 144]) };
    let cap_paint = Paint::new("curb", [168, 165, 158]);
    let bore_paint = Paint::new("asphalt", [22, 24, 28]);
    let floor_paint = Paint::new("concrete", [84, 84, 82]);

    let ends = [
        (t.portal[0], t.line[0], t.line[1]),
        (t.portal[1], t.line[t.line.len() - 1], t.line[t.line.len() - 2]),
    ];
    for (enabled, p_end, p_in) in ends {
        if !enabled {
            continue;
        }
        let Some((in_dir, seg_len)) = dir(p_end, p_in) else { continue };
        let out_dir = [-in_dir[0], -in_dir[1]];
        let perp = [-in_dir[1], in_dir[0]];
        let z0 = ground.map_or(0.0, |g| g.at(p_end));
        let hw = t.width * 0.5;
        let h = t.height;
        let spring_h = (h * 0.58).max(h - hw.min(h * 0.45));
        let arch_r = (h - spring_h).max(0.25);
        let head_t = 0.65;
        let butt_w = 0.72;
        let total_w = t.width + butt_w * 2.0;
        let top_z = z0 + h + 0.85;

        for side in [-1.0_f64, 1.0] {
            let bc = [p_end[0] + perp[0] * side * (hw + butt_w * 0.5), p_end[1] + perp[1] * side * (hw + butt_w * 0.5)];
            b.boxy(bc, in_dir, head_t, butt_w, z0 - 0.35, top_z, &wall_paint);
            let wing_tip = [bc[0] + out_dir[0] * 1.8 + perp[0] * side * 0.65, bc[1] + out_dir[1] * 1.8 + perp[1] * side * 0.65];
            sloped_box(b, bc, wing_tip, 0.42, z0 - 0.35, top_z - 0.25, z0 - 0.35, z0 + 0.7, &wall_paint);
        }

        let lintel_z0 = z0 + h - 0.05;
        b.boxy(p_end, in_dir, head_t, total_w, lintel_z0, top_z, &wall_paint);
        b.boxy(p_end, in_dir, head_t + 0.14, total_w + 0.16, top_z, top_z + 0.18, &cap_paint);

        let arch_segs = 8usize;
        for i in 0..arch_segs {
            let a0 = std::f64::consts::PI * (i as f64 / arch_segs as f64);
            let a1 = std::f64::consts::PI * ((i + 1) as f64 / arch_segs as f64);
            let (x0, y0) = (hw * a0.cos(), spring_h + arch_r * a0.sin());
            let (x1, y1) = (hw * a1.cos(), spring_h + arch_r * a1.sin());
            let c0 = [p_end[0] + perp[0] * x0, p_end[1] + perp[1] * x0];
            let c1 = [p_end[0] + perp[0] * x1, p_end[1] + perp[1] * x1];
            let spandrel_top = z0 + h;
            let p_front = |q: Pt, z: f64| [q[0] + out_dir[0] * (head_t * 0.5), q[1] + out_dir[1] * (head_t * 0.5), z];
            let p_back = |q: Pt, z: f64| [q[0] + in_dir[0] * (head_t * 0.5), q[1] + in_dir[1] * (head_t * 0.5), z];
            b.quad(p_front(c0, z0 + y0), p_front(c1, z0 + y1), p_front(c1, spandrel_top), p_front(c0, spandrel_top), &wall_paint);
            b.quad(p_back(c1, z0 + y1), p_back(c0, z0 + y0), p_back(c0, spandrel_top), p_back(c1, spandrel_top), &wall_paint);
            b.quad(p_front(c0, z0 + y0), p_back(c0, z0 + y0), p_back(c1, z0 + y1), p_front(c1, z0 + y1), &cap_paint);
        }

        let bore_len = seg_len.min(7.5).max(2.5);
        let bore_a = [p_end[0] + in_dir[0] * (head_t * 0.4), p_end[1] + in_dir[1] * (head_t * 0.4)];
        let bore_b = [p_end[0] + in_dir[0] * bore_len, p_end[1] + in_dir[1] * bore_len];
        sloped_box(b, bore_a, bore_b, t.width, z0 - 0.12, z0 + 0.02, z0 - 0.12, z0 + 0.02, &floor_paint);
        sloped_box(b, bore_a, bore_b, t.width + 0.3, z0 + h, z0 + h + 0.25, z0 + h, z0 + h + 0.25, &bore_paint);
        for side in [-1.0_f64, 1.0] {
            let sa = [bore_a[0] + perp[0] * side * (hw + 0.12), bore_a[1] + perp[1] * side * (hw + 0.12)];
            let sb = [bore_b[0] + perp[0] * side * (hw + 0.12), bore_b[1] + perp[1] * side * (hw + 0.12)];
            sloped_box(b, sa, sb, 0.24, z0 - 0.1, z0 + h + 0.1, z0 - 0.1, z0 + h + 0.1, &bore_paint);
        }
        b.boxy(bore_b, in_dir, 0.24, t.width + 0.3, z0 - 0.1, z0 + h + 0.2, &bore_paint);
    }
}

fn draw_steps(b: &mut Builder, s: &Steps, ground: Option<&render_kit::Grid>) {
    if s.line.len() < 2 || s.width <= 0.2 {
        return;
    }
    let mut segs: Vec<(Pt, Pt, Pt, f64)> = Vec::new();
    let mut total_len = 0.0;
    for w in s.line.windows(2) {
        if let Some((u, l)) = dir(w[0], w[1]) {
            segs.push((w[0], w[1], u, l));
            total_len += l;
        }
    }
    if total_len < 0.2 {
        return;
    }
    let za = ground.map_or(0.0, |g| g.at(s.line[0]));
    let zb_ground = ground.map_or(0.0, |g| g.at(*s.line.last().unwrap()));
    let riser = if s.riser > 0.05 { s.riser } else { 0.16 };
    let count = if s.count > 0 { s.count as usize } else { ((zb_ground - za).abs() / riser).round().max(2.0) as usize };
    let count = count.clamp(2, 160);
    let dz_total = if (zb_ground - za).abs() > 0.15 { zb_ground - za } else { count as f64 * riser };
    let step_rise = dz_total / count as f64;
    let going = total_len / count as f64;
    let tread_paint = Paint::new("concrete", [164, 162, 156]);
    let riser_paint = Paint::new("wall/concrete", [134, 132, 126]);
    let rail_paint = Paint::new("rail", [72, 76, 82]);

    let sample = |dist: f64| -> (Pt, Pt) {
        let mut rem = dist.clamp(0.0, total_len);
        for &(a, _, u, l) in &segs {
            if rem <= l || l <= 0.0 {
                return ([a[0] + u[0] * rem, a[1] + u[1] * rem], u);
            }
            rem -= l;
        }
        let last = segs.last().unwrap();
        (last.1, last.2)
    };

    for i in 0..count {
        let d_mid = (i as f64 + 0.5) * going;
        let (p, u) = sample(d_mid);
        let z_base = za + step_rise * (i as f64);
        let z_top = za + step_rise * ((i + 1) as f64);
        let z_lo = z_base.min(z_top) - 0.14;
        let z_hi = z_base.max(z_top);
        b.boxy(p, u, going * 1.02, s.width, z_lo, z_hi - 0.035, &riser_paint);
        b.boxy(p, u, going * 1.06, s.width + 0.04, z_hi - 0.035, z_hi, &tread_paint);
    }

    let side_w = 0.12;
    for (idx, side) in [(-1.0_f64), 1.0].into_iter().enumerate() {
        let has_rail = s.handrail[idx];
        let mut dist = 0.0;
        for &(a, e, u, l) in &segs {
            let perp = [-u[1], u[0]];
            let z0 = za + dz_total * (dist / total_len);
            let z1 = za + dz_total * ((dist + l) / total_len);
            let off = side * (s.width * 0.5 + side_w * 0.5);
            let sa = [a[0] + perp[0] * off, a[1] + perp[1] * off];
            let se = [e[0] + perp[0] * off, e[1] + perp[1] * off];
            sloped_box(b, sa, se, side_w, z0.min(z1) - 0.15, z0 + 0.10, z0.min(z1) - 0.15, z1 + 0.10, &riser_paint);
            if has_rail {
                let rh = 0.92;
                sloped_box(b, sa, se, 0.045, z0 + rh - 0.04, z0 + rh, z1 + rh - 0.04, z1 + rh, &rail_paint);
                let posts = (l / 1.5).ceil().max(1.0) as usize;
                for k in 0..=posts {
                    let t = k as f64 / posts as f64;
                    let pc = [sa[0] + (se[0] - sa[0]) * t, sa[1] + (se[1] - sa[1]) * t];
                    let pz = z0 + (z1 - z0) * t;
                    b.boxy(pc, u, 0.04, 0.04, pz, pz + rh, &rail_paint);
                }
            }
            dist += l;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_underpass_tunnel_and_steps() {
        let mut m = Map::default();
        m.underpasses.push(Underpass {
            a: [0.0, 0.0],
            b: [12.0, 0.0],
            half_width: 2.2,
            floor_a_z: 0.0,
            floor_b_z: 0.2,
            clear_h: 3.0,
        });
        m.tunnels.push(Tunnel {
            kind: "rail".into(),
            line: vec![[20.0, 0.0], [45.0, 0.0]],
            width: 5.0,
            height: 5.5,
            portal: [true, true],
            ..Default::default()
        });
        m.steps.push(Steps {
            line: vec![[0.0, 15.0], [6.0, 15.0]],
            width: 2.0,
            count: 10,
            riser: 0.16,
            handrail: [true, true],
            ..Default::default()
        });
        let mut b = Builder::new(None);
        draw(&mut b, &m);
        let pieces = b.finish();
        let tris: usize = pieces.iter().map(|p| p.mesh.triangles()).sum();
        assert!(tris > 120, "expected substantial underpass/tunnel/steps geometry, got {tris}");
        assert!(pieces.iter().any(|p| p.material == "bridge"));
        assert!(pieces.iter().any(|p| p.material == "wall/concrete"));
        assert!(pieces.iter().any(|p| p.material == "rail"));
    }
}
