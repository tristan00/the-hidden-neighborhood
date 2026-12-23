use crate::look;
use map::gx;
use map::layers::{Interior, Level, Stair};
use map::schema::Building;
use render_kit::plane::{dir, polygons};
use render_kit::{Builder, Paint, Pt, Rgb};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    floor: BTreeMap<String, Rgb>,
    pub trim: crate::inside::Trim,
    pub wall: Rgb,
    pub paint: BTreeMap<String, Vec<Rgb>>,
    stair: Rgb,
    finish: f64,
    handrail: Rgb,
    handrail_height: f64,
    handrail_size: f64,
}

pub fn draw(b: &mut Builder, bl: &Building, it: &Interior, defs: &crate::Defs, under: Option<&crate::inside::Under>) {
    let d = &defs.interior;
    for (li, lvl) in it.levels.iter().enumerate() {
        let z = bl.base + lvl.z;
        let wells: Vec<gx::Rings> = it.levels.iter().flat_map(|l| &l.stairs).filter(|s| s.to_level == li && s.kind != "hatch").map(stair_plan).collect();
        floors(b, bl, lvl, z, &wells, under, d);
        walls(b, lvl, z, under, d);
        for s in lvl.stairs.iter().filter(|s| s.kind != "hatch") {
            stair(b, s, z, under, &bl.rings, d);
        }
        crate::inside::rooms(b, bl, lvl, z, under, d.wall, &d.paint, &d.trim);
        crate::inside::doors(b, lvl, z, under, &d.trim);
        crate::inside::stairs(b, bl, it, li, z, d.handrail_height, under, &d.trim);
        if let (Some(u), "attic") = (under, lvl.kind.as_str()) {
            crate::inside::attic(b, bl, lvl, z, u, &d.trim);
        }
    }
    let roof_depth = d.trim.roof_depth.max(0.25);
    let ceil_paint = Paint::new("inner_wall", d.wall);
    for (li, lvl) in it.levels.iter().enumerate().filter(|(_, l)| l.kind != "attic" && l.kind != "basement" && l.kind != "crawlspace") {
        let z_ceil = bl.base + lvl.z + lvl.height - 0.03;
        let base_rings = if lvl.outline.is_empty() { bl.rings.clone() } else { lvl.outline.clone() };
        let mut union_parts = vec![gx::poly_of(&base_rings)];
        for r in &lvl.rooms {
            union_parts.push(gx::poly_of(&r.rings));
        }
        let mut cap_poly = gx::union_all(&union_parts);
        let upper_stairs: Vec<_> = it.levels.iter().flat_map(|l| &l.stairs).filter(|s| s.to_level > li && s.kind != "hatch").map(|s| gx::poly_of(&stair_plan(s))).collect();
        if !upper_stairs.is_empty() {
            cap_poly = gx::minus(&cap_poly, &gx::union_all(&upper_stairs));
        }
        if let Some(above) = it.levels.iter().skip(li + 1).find(|l| l.kind == "storey" || l.kind == "attic") {
            let above_rings = if above.outline.is_empty() { &bl.rings } else { &above.outline };
            cap_poly = gx::minus(&cap_poly, &gx::poly_of(above_rings));
        }
        let cap_rings = gx::rings_of(&cap_poly);
        if cap_rings.is_empty() {
            continue;
        }
        if let Some(u) = under.filter(|u| z_ceil > u.eave() - roof_depth) {
            for ([p0, p1, p2], [z0, z1, z2]) in u.clip_rings(&cap_rings, bl.base + lvl.z, roof_depth) {
                b.tri([p0[0], p0[1], z_ceil.min(z0)], [p2[0], p2[1], z_ceil.min(z2)], [p1[0], p1[1], z_ceil.min(z1)], &ceil_paint);
            }
            for poly in polygons(&u.uncovered_rings(&cap_rings)) {
                b.cap_down(&poly, &|_| z_ceil, &ceil_paint);
            }
        } else {
            for poly in polygons(&cap_rings) {
                b.cap_down(&poly, &|_| z_ceil, &ceil_paint);
            }
        }
    }
    if let Some(ground) = it.levels.iter().find(|l| l.kind != "basement" && l.kind != "crawlspace") {
        crate::inside::mats(b, bl, bl.base + ground.z, &d.trim);
    }
    let back_paint = Paint::new("inner_wall", render_kit::scale(d.wall, 0.78));
    for o in bl.openings.iter().filter(|o| {
        matches!(o.kind.as_str(), "shopfront" | "door" | "window" | "open_window" | "ajar_window" | "broken_window")
            && o.attrs.get("state").map(String::as_str) != Some("open")
            && o.attrs.get("state").map(String::as_str) != Some("ajar")
            && !o.attrs.contains_key("ajar")
    }) {
        let (rings, pbase) = match o.part {
            Some(k) => match bl.parts.get(k) {
                Some(p) => (&p.rings, p.base),
                None => continue,
            },
            None => (&bl.rings, bl.base),
        };
        let Some(ring) = rings.get(o.ring).filter(|r| r.len() >= 3) else { continue };
        let area: f64 = ring.windows(2).map(|w| w[0][0] * w[1][1] - w[1][0] * w[0][1]).sum();
        let ccw = area >= 0.0;
        let mid_z = (pbase - bl.base) + o.sill + o.height * 0.5;
        let lvl = it.levels.iter().find(|l| (l.kind == "storey" || l.kind == "attic") && mid_z >= l.z - 0.2 && mid_z <= l.z + l.height + 0.2);
        if matches!(o.kind.as_str(), "shopfront" | "door") && lvl.is_some_and(|l| !l.rooms.is_empty()) {
            continue;
        }
        let (Some(&p0), Some(&p1)) = (ring.get(o.edge), ring.get((o.edge + 1) % ring.len())) else { continue };
        let elen = ((p1[0] - p0[0]).powi(2) + (p1[1] - p0[1]).powi(2)).sqrt();
        if elen <= 1e-4 {
            continue;
        }
        let ax = [(p1[0] - p0[0]) / elen, (p1[1] - p0[1]) / elen];
        let inward = if ccw { [-ax[1], ax[0]] } else { [ax[1], -ax[0]] };
        let c = [p0[0] + ax[0] * o.along, p0[1] + ax[1] * o.along];
        let probe = [c[0] + inward[0] * 0.45, c[1] + inward[1] * 0.45];
        if lvl.is_some_and(|l| l.rooms.iter().flat_map(|r| &r.rings).any(|rr| render_kit::plane::inside(&[rr.clone()], probe))) {
            continue;
        }
        let hw = o.width * 0.5 + 0.12;
        let back_c = [c[0] + inward[0] * 0.52, c[1] + inward[1] * 0.52];
        let a = [back_c[0] - ax[0] * hw, back_c[1] - ax[1] * hw];
        let q = [back_c[0] + ax[0] * hw, back_c[1] + ax[1] * hw];
        let (l0, l1) = lvl.map_or((pbase + o.sill, pbase + o.sill + o.height + 0.12), |l| (bl.base + l.z, bl.base + l.z + l.height));
        let z0 = (pbase + o.sill).max(l0);
        let z1 = (pbase + o.sill + o.height + 0.12).min(l1);
        if z1 > z0 + 0.1 {
            b.bar(a, q, 0.08, z0, z1, &back_paint);
            let f_a = [c[0] - ax[0] * hw + inward[0] * 0.08, c[1] - ax[1] * hw + inward[1] * 0.08];
            let f_q = [c[0] + ax[0] * hw + inward[0] * 0.08, c[1] + ax[1] * hw + inward[1] * 0.08];
            b.bar(f_a, a, 0.06, z0, z1, &back_paint);
            b.bar(f_q, q, 0.06, z0, z1, &back_paint);
        }
    }
    crate::inside::linings(b, bl, under, &d.trim);
}

pub fn stair_plan(s: &Stair) -> gx::Rings {
    let mut path = vec![s.from];
    path.extend(s.via.iter().copied());
    path.push(s.to);
    let legs: Vec<_> = path.windows(2).map(|w| gx::strip(&[gx::P { x: w[0][0], y: w[0][1] }, gx::P { x: w[1][0], y: w[1][1] }], s.width / 2.0, s.width / 2.0)).collect();
    gx::rings_of(&gx::union_all(&legs))
}

fn floors(b: &mut Builder, bl: &Building, lvl: &Level, z: f64, wells: &[gx::Rings], under: Option<&crate::inside::Under>, d: &Def) {
    let holes = gx::union_all(&wells.iter().map(gx::poly_of).collect::<Vec<_>>());
    let ceil_paint = Paint::new("inner_wall", d.wall);
    let foot = if lvl.outline.is_empty() { &bl.rings } else { &lvl.outline };
    if !foot.is_empty() {
        let sub_paint = Paint::new("floor/wood", look(&[], &d.floor, "wood"));
        let sub_rings = if wells.is_empty() { foot.clone() } else { gx::rings_of(&gx::minus(&gx::poly_of(foot), &holes)) };
        let z_sub = z - 0.004;
        let z_ceil = z_sub - 0.04;
        if let Some(u) = under.filter(|u| z_sub > u.eave() - d.trim.roof_depth) {
            for ([p0, p1, p2], _) in u.clip_rings(&sub_rings, z_sub, d.trim.roof_depth) {
                b.tri([p0[0], p0[1], z_sub], [p1[0], p1[1], z_sub], [p2[0], p2[1], z_sub], &sub_paint);
                b.tri([p0[0], p0[1], z_ceil], [p2[0], p2[1], z_ceil], [p1[0], p1[1], z_ceil], &ceil_paint);
            }
            for poly in polygons(&u.uncovered_rings(&sub_rings)) {
                b.cap(&poly, &|_| z_sub, &sub_paint);
                b.cap_down(&poly, &|_| z_ceil, &ceil_paint);
            }
        } else {
            for poly in polygons(&sub_rings) {
                b.cap(&poly, &|_| z_sub, &sub_paint);
                b.cap_down(&poly, &|_| z_ceil, &ceil_paint);
            }
        }
    }
    for r in &lvl.rooms {
        let finish = if r.floor.is_empty() || !d.floor.contains_key(&r.floor) { "unknown" } else { r.floor.as_str() };
        let long = r.rings.first().and_then(|ring| ring.windows(2).filter_map(|w| dir(w[0], w[1])).max_by(|a, b| a.1.total_cmp(&b.1))).map_or([1.0, 0.0], |x| x.0);
        let paint = Paint::new(&format!("floor/{finish}"), look(&[], &d.floor, finish)).along(long);
        let rings = if wells.is_empty() { r.rings.clone() } else { gx::rings_of(&gx::minus(&gx::poly_of(&r.rings), &holes)) };
        if let Some(u) = under.filter(|u| z > u.eave() - d.trim.roof_depth) {
            for ([p0, p1, p2], _) in u.clip_rings(&rings, z, d.trim.roof_depth) {
                b.tri([p0[0], p0[1], z], [p1[0], p1[1], z], [p2[0], p2[1], z], &paint);
                b.tri([p0[0], p0[1], z - d.finish], [p2[0], p2[1], z - d.finish], [p1[0], p1[1], z - d.finish], &ceil_paint);
            }
            for poly in polygons(&u.uncovered_rings(&rings)) {
                b.cap(&poly, &|_| z, &paint);
                b.cap_down(&poly, &|_| z - d.finish, &ceil_paint);
            }
        } else {
            for poly in polygons(&rings) {
                b.cap(&poly, &|_| z, &paint);
                b.cap_down(&poly, &|_| z - d.finish, &ceil_paint);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn wall_block(b: &mut Builder, a: Pt, c: Pt, thick: f64, z0: f64, ta: f64, tb: f64, paint: &Paint) {
    if (ta - tb).abs() <= 1e-4 {
        if ta > z0 {
            b.bar(a, c, thick, z0, ta, paint);
        }
        return;
    }
    let Some((u, _)) = dir(a, c) else { return };
    let v = [-u[1] * thick / 2.0, u[0] * thick / 2.0];
    let (a0, a1) = ([a[0] - v[0], a[1] - v[1]], [a[0] + v[0], a[1] + v[1]]);
    let (c0, c1) = ([c[0] - v[0], c[1] - v[1]], [c[0] + v[0], c[1] + v[1]]);
    b.quad([a0[0], a0[1], z0], [c0[0], c0[1], z0], [c0[0], c0[1], tb], [a0[0], a0[1], ta], paint);
    b.quad([c1[0], c1[1], z0], [a1[0], a1[1], z0], [a1[0], a1[1], ta], [c1[0], c1[1], tb], paint);
    b.quad([a0[0], a0[1], ta], [c0[0], c0[1], tb], [c1[0], c1[1], tb], [a1[0], a1[1], ta], paint);
    if ta > z0 {
        b.quad([a1[0], a1[1], z0], [a0[0], a0[1], z0], [a0[0], a0[1], ta], [a1[0], a1[1], ta], paint);
    }
    if tb > z0 {
        b.quad([c0[0], c0[1], z0], [c1[0], c1[1], z0], [c1[0], c1[1], tb], [c0[0], c0[1], tb], paint);
    }
}

fn walls(b: &mut Builder, lvl: &Level, z: f64, under: Option<&crate::inside::Under>, d: &Def) {
    let paint = Paint::new("inner_wall", d.wall);
    let wall_z0 = z - 0.03;
    let top = z + lvl.height + 0.02;
    let draw_span = |b: &mut Builder, a: Pt, c: Pt, thick: f64, z0: f64, z1: f64| {
        if let Some(u) = under.filter(|u| z1 > u.eave() - d.trim.roof_depth) {
            for (pa, pb, ta, tb) in u.wall_spans(a, c, z0, z1, d.trim.roof_depth) {
                wall_block(b, pa, pb, thick, z0, ta, tb, &paint);
            }
        } else {
            b.bar(a, c, thick, z0, z1, &paint);
        }
    };
    for w in &lvl.walls {
        for seg in w.line.windows(2) {
            let (a, c) = (seg[0], seg[1]);
            let Some((u, len)) = dir(a, c) else { continue };
            let at = |s: f64| -> Pt { [a[0] + u[0] * s, a[1] + u[1] * s] };
            let (x0, x1) = (a[0].min(c[0]) - w.thickness, a[0].max(c[0]) + w.thickness);
            let (y0, y1) = (a[1].min(c[1]) - w.thickness, a[1].max(c[1]) + w.thickness);
            let mut cuts: Vec<(f64, f64, f64)> = lvl
                .doors
                .iter()
                .filter(|dr| dr.p[0] >= x0 && dr.p[0] <= x1 && dr.p[1] >= y0 && dr.p[1] <= y1 && render_kit::plane::seg_dist(dr.p, a, c) <= w.thickness)
                .map(|dr| {
                    let s = (dr.p[0] - a[0]) * u[0] + (dr.p[1] - a[1]) * u[1];
                    (s - dr.width / 2.0, s + dr.width / 2.0, if dr.height > 0.0 { z + dr.height } else { top })
                })
                .collect();
            cuts.sort_by(|x, y| x.0.total_cmp(&y.0));
            let mut from = 0.0;
            for (lo, hi, head) in cuts {
                let (lo, hi) = (lo.max(0.0), hi.min(len));
                if lo > from {
                    draw_span(b, at(from), at(lo), w.thickness, wall_z0, top);
                }
                if hi > lo && head < top {
                    draw_span(b, at(lo), at(hi), w.thickness, head, top);
                }
                from = from.max(hi);
            }
            if len > from {
                draw_span(b, at(from), at(len), w.thickness, wall_z0, top);
            }
        }
    }
}

fn stair(b: &mut Builder, s: &Stair, z: f64, under: Option<&crate::inside::Under>, shell_rings: &[Vec<Pt>], d: &Def) {
    let paint = Paint::new("stair", d.stair);
    let mut path = vec![s.from];
    path.extend(s.via.iter().copied());
    path.push(s.to);
    let legs: Vec<(Pt, Pt, f64)> = path.windows(2).filter_map(|w| dir(w[0], w[1]).map(|(_, l)| (w[0], w[1], l))).collect();
    let total: f64 = legs.iter().map(|l| l.2).sum();
    if s.risers == 0 || total <= 0.0 {
        return;
    }
    let going = total / s.risers as f64;
    let mut k = 0;
    let cap = |p: Pt| under.and_then(|u| u.cap(p, d.trim.roof_depth));
    for (a, c, len) in legs {
        let Some((u, _)) = dir(a, c) else { continue };
        let n = ((len / going).round() as usize).max(1);
        let g = len / n as f64;
        let k0 = k;
        for j in 0..n {
            let m = (j as f64 + 0.5) * g;
            k += 1;
            let p = [a[0] + u[0] * m, a[1] + u[1] * m];
            let tread_top = z + s.rise * k.min(s.risers) as f64;
            if cap(p).is_some_and(|c| tread_top > c) {
                continue;
            }
            let (hu, hv) = (g * 0.5, s.width * 0.5);
            let perp = [-u[1], u[0]];
            let inside_shell = [-1.0, 1.0].into_iter().all(|sx| {
                [-1.0, 1.0].into_iter().all(|sy| {
                    let corner = [p[0] + u[0] * hu * sx + perp[0] * hv * sy, p[1] + u[1] * hu * sx + perp[1] * hv * sy];
                    render_kit::plane::inside(shell_rings, corner)
                })
            });
            if !inside_shell {
                continue;
            }
            b.boxy(p, u, g, s.width, z, tread_top, &paint);
        }
        if n > 1 {
            let side = [-u[1] * s.width / 2.0, u[0] * s.width / 2.0];
            let at = |m: f64, step: usize| -> [f64; 3] { [a[0] + u[0] * m + side[0], a[1] + u[1] * m + side[1], z + s.rise * step.min(s.risers) as f64 + d.handrail_height] };
            let (p0, p1) = (at(g / 2.0, k0 + 1), at(len - g / 2.0, k));
            if cap([p0[0], p0[1]]).is_none_or(|c| p0[2] + d.handrail_size <= c) && cap([p1[0], p1[1]]).is_none_or(|c| p1[2] + d.handrail_size <= c) {
                let up = |p: [f64; 3]| [p[0], p[1], p[2] + d.handrail_size];
                b.loft(&[(p0, up(p0)), (p1, up(p1))], true, &Paint::new("stair", d.handrail));
            }
        }
    }
}
