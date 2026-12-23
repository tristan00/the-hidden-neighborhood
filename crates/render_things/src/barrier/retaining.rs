use super::form::Form;
use super::Def;
use map::ground::Ground;
use map::schema::Barrier;
use render_kit::{Builder, Paint, Pt};

fn infer_high_left(line: &[Pt], g: &Ground, sample_d: f64) -> Option<bool> {
    let mut diff_sum = 0.0f64;
    let mut len_sum = 0.0f64;
    for s in line.windows(2) {
        let Some((u, len)) = render_kit::plane::dir(s[0], s[1]) else { continue };
        let mid = [(s[0][0] + s[1][0]) * 0.5, (s[0][1] + s[1][1]) * 0.5];
        let nl = [-u[1], u[0]];
        let zl = g.at([mid[0] + nl[0] * sample_d, mid[1] + nl[1] * sample_d]);
        let zr = g.at([mid[0] - nl[0] * sample_d, mid[1] - nl[1] * sample_d]);
        diff_sum += (zl - zr) * len;
        len_sum += len;
    }
    (len_sum > 0.0).then(|| diff_sum >= 0.0)
}

fn lowest_local_dem(g: &Ground, p: Pt, radius: f64) -> f64 {
    let mut z = g.at(p);
    let t = &g.terrain;
    let i0 = ((p[0] - radius - t.x0) / t.cell).floor().max(0.0) as usize;
    let j0 = ((p[1] - radius - t.y0) / t.cell).floor().max(0.0) as usize;
    let i1 = (((p[0] + radius - t.x0) / t.cell).ceil().max(0.0) as usize).min(t.nx.saturating_sub(1));
    let j1 = (((p[1] + radius - t.y0) / t.cell).ceil().max(0.0) as usize).min(t.ny.saturating_sub(1));
    for j in j0..=j1 {
        for i in i0..=i1 {
            let vx = t.x0 + i as f64 * t.cell;
            let vy = t.y0 + j as f64 * t.cell;
            if (vx - p[0]).hypot(vy - p[1]) <= radius + t.cell * 0.75 {
                z = z.min(t.z[j * t.nx + i] as f64);
            }
        }
    }
    z
}

#[allow(clippy::too_many_arguments)]
fn uv_quad(b: &mut Builder, a: [f64; 3], e: [f64; 3], f: [f64; 3], g: [f64; 3], n: [f64; 3], u0: f32, u1: f32, v0a: f32, v0e: f32, v1e: f32, v1a: f32, paint: &Paint) {
    b.quad_n_uv(a, e, f, g, [n; 4], [[u0, v0a], [u1, v0e], [u1, v1e], [u0, v1a]], paint);
}

pub fn draw(b: &mut Builder, br: &Barrier, f: &Form, ground: Option<&Ground>, d: &Def, paint: &Paint) -> bool {
    let Some(g) = ground else { return false };
    let t = br.thickness.filter(|x| *x > 0.0).unwrap_or(f.slab.max(0.24));
    let sample_d = t.max(1.0);
    let high_left = match br.attrs.get("high_side").map(String::as_str) {
        Some("left") => true,
        Some("right") => false,
        _ => match infer_high_left(&br.line, g, sample_d) {
            Some(hl) => hl,
            None => return false,
        },
    };
    let [cop_out, cop_h] = if f.coping[0] > 0.0 { f.coping } else { [0.04, 0.07] };
    let coping_paint = Paint::new("trim", render_kit::scale(paint.colour, 1.14));
    let plinth_paint = Paint::new("plinth", render_kit::scale(paint.colour, 0.82));
    let pilaster_paint = Paint::new(&paint.material, render_kit::scale(paint.colour, 0.90));
    b.stand(Some(0.0));
    let n_runs = br.line.len().saturating_sub(1);
    let mut along = 0.0f64;
    let mut next_pier = 2.0f64;
    let pier_pitch = 4.0f64;
    for (k, s) in br.line.windows(2).enumerate() {
        let Some((u, seg_len)) = render_kit::plane::dir(s[0], s[1]) else { continue };
        let n = if high_left { [-u[1], u[0]] } else { [u[1], -u[0]] };
        let off = |p: Pt, dist: f64| [p[0] + n[0] * dist, p[1] + n[1] * dist];
        let hi = |p: Pt| g.bank_height(p, n);
        let lo = |p: Pt| g.bank_height(p, [-n[0], -n[1]]);
        let half = t * 0.5;
        let skirt_r = sample_d.max(g.terrain.cell * 0.75);
        let top = |p: Pt| hi(p).max(lo(p)) + 0.09;
        let bottom = |p: Pt| lowest_local_dem(g, p, skirt_r).min(lo(p)).min(hi(p)) - d.footing.max(0.65);
        let sub_step = g.terrain.cell.clamp(0.5, 1.0);
        let subs = (seg_len / sub_step).ceil().max(1.0) as usize;
        for si in 0..subs {
            let f0 = si as f64 / subs as f64;
            let f1 = (si + 1) as f64 / subs as f64;
            let a = [s[0][0] + (s[1][0] - s[0][0]) * f0, s[0][1] + (s[1][1] - s[0][1]) * f0];
            let e = [s[0][0] + (s[1][0] - s[0][0]) * f1, s[0][1] + (s[1][1] - s[0][1]) * f1];
            let u0 = (along + seg_len * f0) as f32;
            let u1 = (along + seg_len * f1) as f32;
            let (ta, te) = (top(a), top(e));
            let (ba_z, be_z) = (bottom(a), bottom(e));
            let (la, le, ba, be) = (off(a, -half), off(e, -half), off(a, half), off(e, half));
            let fn_out = [-n[0], -n[1], 0.0];
            let bn_out = [n[0], n[1], 0.0];
            uv_quad(b, [la[0], la[1], ba_z], [le[0], le[1], be_z], [le[0], le[1], te], [la[0], la[1], ta], fn_out, u0, u1, ba_z as f32, be_z as f32, te as f32, ta as f32, paint);
            uv_quad(b, [be[0], be[1], be_z], [ba[0], ba[1], ba_z], [ba[0], ba[1], ta], [be[0], be[1], te], bn_out, u1, u0, be_z as f32, ba_z as f32, ta as f32, te as f32, paint);
            let pl_top_a = (lo(a) + 0.22).min(ta - 0.04);
            let pl_top_e = (lo(e) + 0.22).min(te - 0.04);
            if pl_top_a > ba_z + 0.05 && pl_top_e > be_z + 0.05 {
                let (pa, pe) = (off(a, -half - 0.05), off(e, -half - 0.05));
                uv_quad(b, [pa[0], pa[1], ba_z], [pe[0], pe[1], be_z], [pe[0], pe[1], pl_top_e], [pa[0], pa[1], pl_top_a], fn_out, u0, u1, ba_z as f32, be_z as f32, pl_top_e as f32, pl_top_a as f32, &plinth_paint);
                b.quad([la[0], la[1], pl_top_a], [pa[0], pa[1], pl_top_a], [pe[0], pe[1], pl_top_e], [le[0], le[1], pl_top_e], &plinth_paint);
            }
            let (ca, ce, da, de) = (off(a, -half - cop_out), off(e, -half - cop_out), off(a, half + cop_out), off(e, half + cop_out));
            b.quad([ca[0], ca[1], ta + cop_h], [ce[0], ce[1], te + cop_h], [de[0], de[1], te + cop_h], [da[0], da[1], ta + cop_h], &coping_paint);
            uv_quad(b, [ca[0], ca[1], ta], [ce[0], ce[1], te], [ce[0], ce[1], te + cop_h], [ca[0], ca[1], ta + cop_h], fn_out, u0, u1, 0.0, 0.0, cop_h as f32, cop_h as f32, &coping_paint);
            uv_quad(b, [de[0], de[1], te], [da[0], da[1], ta], [da[0], da[1], ta + cop_h], [de[0], de[1], te + cop_h], bn_out, u1, u0, 0.0, 0.0, cop_h as f32, cop_h as f32, &coping_paint);
            b.quad([ca[0], ca[1], ta], [la[0], la[1], ta], [le[0], le[1], te], [ce[0], ce[1], te], &coping_paint);
            b.quad([ba[0], ba[1], ta], [da[0], da[1], ta], [de[0], de[1], te], [be[0], be[1], te], &coping_paint);
            if k == 0 && si == 0 {
                b.quad([ba[0], ba[1], ba_z], [la[0], la[1], ba_z], [la[0], la[1], ta], [ba[0], ba[1], ta], paint);
                b.quad([da[0], da[1], ta], [ca[0], ca[1], ta], [ca[0], ca[1], ta + cop_h], [da[0], da[1], ta + cop_h], &coping_paint);
            }
            if k + 1 == n_runs && si + 1 == subs {
                b.quad([le[0], le[1], be_z], [be[0], be[1], be_z], [be[0], be[1], te], [le[0], le[1], te], paint);
                b.quad([ce[0], ce[1], te], [de[0], de[1], te], [de[0], de[1], te + cop_h], [ce[0], ce[1], te + cop_h], &coping_paint);
            }
        }
        while next_pier <= along + seg_len - 0.4 {
            let t_seg = (next_pier - along) / seg_len;
            let c = [s[0][0] + (s[1][0] - s[0][0]) * t_seg, s[0][1] + (s[1][1] - s[0][1]) * t_seg];
            let pc = off(c, -half * 0.6);
            b.boxy(pc, u, 0.32, t * 1.45, bottom(c), top(c) + cop_h * 0.4, &pilaster_paint);
            next_pier += pier_pitch;
        }
        along += seg_len;
    }
    b.stand(None);
    true
}