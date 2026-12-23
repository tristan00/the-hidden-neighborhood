use super::layers::Layers;
use anyhow::Result;
use map::schema::{Bridge, Map};
use render_kit::plane::{dir, open_ring, polygons};
use render_kit::{Builder, Paint, Pt, Rgb};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    unstated: Rgb,
    edge: f64,
    edge_colour: Rgb,
    thickness: f64,
    parapet_thickness: f64,
    rail: f64,
    post_spacing: f64,
    side_angle: f64,
}

fn station_z(br: &Bridge, base: &dyn Fn(Pt) -> f64) -> Vec<f64> {
    let n = br.line.len().min(br.deck.len());
    let mut zs = Vec::with_capacity(n);
    let (mut b_min, mut b_max) = (f64::INFINITY, f64::NEG_INFINITY);
    let (mut d_min, mut d_max) = (f64::INFINITY, f64::NEG_INFINITY);
    let mut i_min = 0usize;
    for i in 0..n {
        let bv = base(br.line[i]);
        let dv = br.deck[i];
        if bv < b_min {
            b_min = bv;
            i_min = i;
        }
        b_max = b_max.max(bv);
        d_min = d_min.min(dv);
        d_max = d_max.max(dv);
        zs.push(bv + dv);
    }
    if n >= 2 && (d_max - d_min) < 0.8 && (b_max - b_min) > 1.2 {
        let z_ref = zs[i_min];
        for i in 0..n {
            zs[i] = zs[i].min(z_ref + (br.deck[i] - br.deck[i_min]).abs() + 0.35);
        }
    }
    zs
}

fn deck_at(br: &Bridge, zs: &[f64], p: Pt) -> f64 {
    let mut best = (f64::MAX, 0.0);
    for (i, s) in br.line.windows(2).enumerate() {
        let (a, b) = (s[0], s[1]);
        let d = [b[0] - a[0], b[1] - a[1]];
        let l2 = d[0] * d[0] + d[1] * d[1];
        let t = if l2 > 0.0 { (((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / l2).clamp(0.0, 1.0) } else { 0.0 };
        let q = [a[0] + d[0] * t, a[1] + d[1] * t];
        let dist = (p[0] - q[0]).hypot(p[1] - q[1]);
        if dist < best.0 {
            let (za, zb) = (zs[i], zs[i + 1]);
            best = (dist, za + t * (zb - za));
        }
    }
    best.1
}

pub fn bridge_deck_z(br: &Bridge, ground: Option<&render_kit::Grid>, p: Pt) -> f64 {
    let base = |q: Pt| ground.map_or(0.0, |g| g.at(q));
    let zs = station_z(br, &base);
    deck_at(br, &zs, p)
}

fn is_raised(br: &Bridge) -> bool {
    br.line.len() >= 2 && br.deck.len() == br.line.len()
}

pub fn deck_under_along(map: &Map, ground: Option<&render_kit::Grid>, p: Pt, tangent: Option<Pt>, kind: Option<&str>) -> Option<f64> {
    let base = |q: Pt| ground.map_or(0.0, |g| g.at(q));
    map.bridges
        .iter()
        .find(|br| {
            is_raised(br)
                && kind.is_none_or(|k| br.kind == k)
                && (render_kit::plane::inside(&br.rings, p)
                    || br.rings.iter().any(|r| r.windows(2).any(|w| render_kit::plane::seg_dist(p, w[0], w[1]) <= 0.05)))
                && tangent.is_none_or(|u| along(&br.line, p).is_some_and(|bu| {
                    if br.kind == "rail" { Bridge::follows_track(u, bu) } else { (u[0] * bu[0] + u[1] * bu[1]).abs() >= 0.55 }
                }))
        })
        .map(|br| {
            let zs = station_z(br, &base);
            deck_at(br, &zs, p)
        })
}

fn along(line: &[Pt], p: Pt) -> Option<Pt> {
    render_kit::plane::line_near(line, p).map(|(_, _, u)| u)
}

pub fn draw(b: &mut Builder, map: &Map, lay: &Layers) -> Result<()> {
    let d: Def = map::defs::load("render/bridges")?;
    let (deck, edge) = (Paint::new("bridge", d.unstated), Paint::new("bridge", d.edge_colour));
    let top = lay.top();
    for br in &map.bridges {
        if is_raised(br) {
            raised(b, br, &d, &deck);
            continue;
        }
        for poly in polygons(&br.rings) {
            b.cap(&poly, &|_| top, &deck);
            for ring in &poly {
                for s in ring.windows(2) {
                    b.ribbon(s[0], s[1], d.edge, top + lay.step, &edge);
                }
            }
        }
    }
    b.stand(None);
    Ok(())
}

fn subdivide_ring(ring: &[Pt], max_step: f64) -> Vec<Pt> {
    let pts = open_ring(ring);
    if pts.len() < 3 {
        return ring.to_vec();
    }
    let mut out = Vec::with_capacity(pts.len() * 2);
    for i in 0..pts.len() {
        let a = pts[i];
        let b = pts[(i + 1) % pts.len()];
        let len = (b[0] - a[0]).hypot(b[1] - a[1]);
        if len < 1e-6 {
            continue;
        }
        let segs = (len / max_step).ceil().max(1.0) as usize;
        for s in 0..segs {
            let t = s as f64 / segs as f64;
            out.push([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
        }
    }
    if let Some(&first) = out.first() {
        out.push(first);
    }
    out
}

fn bridge_caps(b: &mut Builder, poly: &[&Vec<Pt>], z: &dyn Fn(Pt) -> f64, thickness: f64, paint: &Paint) {
    let (pts, tris) = render_kit::plane::triangulate(poly);
    for t in tris.chunks_exact(3) {
        let [a, c, e] = [pts[t[0] as usize], pts[t[1] as usize], pts[t[2] as usize]];
        let area2 = ((c[0] - a[0]) * (e[1] - a[1]) - (c[1] - a[1]) * (e[0] - a[0])).abs();
        if area2 <= 1e-4 {
            continue;
        }
        let (za, zc, ze) = (z(a), z(c), z(e));
        b.tri([a[0], a[1], za], [c[0], c[1], zc], [e[0], e[1], ze], paint);
        b.tri([a[0], a[1], za - thickness], [e[0], e[1], ze - thickness], [c[0], c[1], zc - thickness], paint);
    }
}

fn raised(b: &mut Builder, br: &Bridge, d: &Def, paint: &Paint) {
    let ground = b.ground().cloned();
    let base = |p: Pt| ground.as_ref().map_or(0.0, |g| g.at(p));
    let zs = station_z(br, &base);
    let z = |p: Pt| deck_at(br, &zs, p);
    b.stand(Some(0.0));
    let cos_side = d.side_angle.to_radians().cos();
    for raw_poly in polygons(&br.rings) {
        let poly: Vec<Vec<Pt>> = raw_poly.into_iter().map(|r| subdivide_ring(&r, 2.0)).collect();
        let poly_refs: Vec<&Vec<Pt>> = poly.iter().collect();
        bridge_caps(b, &poly_refs, &z, d.thickness, paint);
        for ring in &poly {
            let ring = open_ring(ring);
            for i in 0..ring.len() {
                let (p, q) = (ring[i], ring[(i + 1) % ring.len()]);
                let (zp, zq) = (z(p), z(q));
                b.quad([p[0], p[1], zp - d.thickness], [q[0], q[1], zq - d.thickness], [q[0], q[1], zq], [p[0], p[1], zp], paint);
                let Some((u, len)) = dir(p, q) else { continue };
                let mid = [(p[0] + q[0]) / 2.0, (p[1] + q[1]) / 2.0];
                let side = along(&br.line, mid).is_some_and(|c| (u[0] * c[0] + u[1] * c[1]).abs() >= cos_side);
                if side && br.parapet_height > 0.0 {
                    guard(b, br, d, (p, zp), zq, u, len, paint);
                }
            }
        }
    }
    supports(b, br, d, &base, &z, paint);
}

fn supports(b: &mut Builder, br: &Bridge, d: &Def, base: &dyn Fn(Pt) -> f64, z: &dyn Fn(Pt) -> f64, paint: &Paint) {
    if br.line.len() < 2 {
        return;
    }
    let concrete = Paint::new("concrete", render_kit::scale(paint.colour, 0.86));
    let cap_paint = Paint::new("concrete", render_kit::scale(paint.colour, 0.94));
    let mut cum = vec![0.0f64; br.line.len()];
    for i in 1..br.line.len() {
        cum[i] = cum[i - 1] + (br.line[i][0] - br.line[i - 1][0]).hypot(br.line[i][1] - br.line[i - 1][1]);
    }
    let total = *cum.last().unwrap_or(&0.0);
    if total < 2.0 {
        return;
    }
    let sample_at = |s: f64| -> (Pt, Pt) {
        let mut idx = 0usize;
        while idx + 2 < cum.len() && cum[idx + 1] < s {
            idx += 1;
        }
        let seg_len = (cum[idx + 1] - cum[idx]).max(1e-6);
        let t = ((s - cum[idx]) / seg_len).clamp(0.0, 1.0);
        let a = br.line[idx];
        let c = br.line[idx + 1];
        let p = [a[0] + (c[0] - a[0]) * t, a[1] + (c[1] - a[1]) * t];
        let u = dir(a, c).map_or([1.0, 0.0], |x| x.0);
        (p, u)
    };
    let span_hw = |p: Pt, u: Pt| -> f64 {
        let n = [-u[1], u[0]];
        let mut best = 0.0f64;
        for ring in &br.rings {
            for &v in open_ring(ring) {
                let rel = [v[0] - p[0], v[1] - p[1]];
                if (rel[0] * u[0] + rel[1] * u[1]).abs() <= 6.0 {
                    best = best.max((rel[0] * n[0] + rel[1] * n[1]).abs());
                }
            }
        }
        best.clamp(2.0, 14.0)
    };
    for s in [0.6f64, (total - 0.6).max(0.6)] {
        let (p, u) = sample_at(s);
        let top = z(p) - d.thickness;
        let bot = base(p) - 0.8;
        if top - (bot + 0.8) > 0.45 {
            let hw = span_hw(p, u);
            b.boxy(p, u, 1.4, hw * 1.85, bot, top + 0.05, &concrete);
        }
    }
    if total >= 22.0 {
        let n_spans = (total / 24.0).round().max(2.0) as usize;
        for k in 1..n_spans {
            let s = total * k as f64 / n_spans as f64;
            let (p, u) = sample_at(s);
            let top = z(p) - d.thickness;
            let bot = base(p) - 0.8;
            if top - (bot + 0.8) <= 0.6 {
                continue;
            }
            let hw = span_hw(p, u);
            let beam_bot = (top - 0.85).max(bot + 0.5);
            b.boxy(p, u, 1.15, hw * 1.65, beam_bot, top + 0.04, &cap_paint);
            let n = [-u[1], u[0]];
            if hw >= 4.2 {
                let off = hw * 0.52;
                for side in [-1.0, 1.0] {
                    let cp = [p[0] + n[0] * side * off, p[1] + n[1] * side * off];
                    b.boxy(cp, u, 0.95, 0.95, bot, beam_bot + 0.04, &concrete);
                }
            } else {
                b.boxy(p, u, 1.05, 1.25, bot, beam_bot + 0.04, &concrete);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn guard(b: &mut Builder, br: &Bridge, d: &Def, (p, zp): (Pt, f64), zq: f64, u: Pt, len: f64, paint: &Paint) {
    let h = br.parapet_height;
    let at = |t: f64| [p[0] + u[0] * t, p[1] + u[1] * t, zp + (zq - zp) * t / len];
    let solid = br.parapet == "parapet";
    let rail_paint = Paint::new("rail", render_kit::scale(paint.colour, 0.78));
    let g_paint = if solid { paint } else { &rail_paint };
    let (w, top) = if solid { (d.parapet_thickness, h) } else { (d.rail, d.rail) };
    let n = [-u[1] * w / 2.0, u[0] * w / 2.0];
    let (a, e) = (at(0.0), at(len));
    let pt = |c: [f64; 3], s: f64, dz: f64| [c[0] + n[0] * s, c[1] + n[1] * s, c[2] + dz];
    let z0 = h - top;
    b.quad(pt(a, 1.0, z0), pt(e, 1.0, z0), pt(e, 1.0, h), pt(a, 1.0, h), g_paint);
    b.quad(pt(e, -1.0, z0), pt(a, -1.0, z0), pt(a, -1.0, h), pt(e, -1.0, h), g_paint);
    b.quad(pt(a, -1.0, h), pt(a, 1.0, h), pt(e, 1.0, h), pt(e, -1.0, h), g_paint);
    b.quad(pt(a, -1.0, z0), pt(a, 1.0, z0), pt(a, 1.0, h), pt(a, -1.0, h), g_paint);
    b.quad(pt(e, 1.0, z0), pt(e, -1.0, z0), pt(e, -1.0, h), pt(e, 1.0, h), g_paint);
    if solid {
        let cap = Paint::new("trim", render_kit::scale(paint.colour, 1.24));
        let plinth = Paint::new("plinth", render_kit::scale(paint.colour, 0.84));
        let cn = [-u[1] * (w * 0.64), u[0] * (w * 0.64)];
        let cpt = |c: [f64; 3], s: f64, dz: f64| [c[0] + cn[0] * s, c[1] + cn[1] * s, c[2] + dz];
        let ch = 0.085;
        b.quad(cpt(a, 1.0, h), cpt(e, 1.0, h), cpt(e, 1.0, h + ch), cpt(a, 1.0, h + ch), &cap);
        b.quad(cpt(e, -1.0, h), cpt(a, -1.0, h), cpt(a, -1.0, h + ch), cpt(e, -1.0, h + ch), &cap);
        b.quad(cpt(a, -1.0, h + ch), cpt(a, 1.0, h + ch), cpt(e, 1.0, h + ch), cpt(e, -1.0, h + ch), &cap);
        b.quad(cpt(a, -1.0, h), cpt(a, 1.0, h), cpt(a, 1.0, h + ch), cpt(a, -1.0, h + ch), &cap);
        b.quad(cpt(e, 1.0, h), cpt(e, -1.0, h), cpt(e, -1.0, h + ch), cpt(e, 1.0, h + ch), &cap);
        let pn = [-u[1] * (w * 0.57), u[0] * (w * 0.57)];
        let ppt = |c: [f64; 3], s: f64, dz: f64| [c[0] + pn[0] * s, c[1] + pn[1] * s, c[2] + dz];
        b.quad(ppt(a, 1.0, 0.0), ppt(e, 1.0, 0.0), ppt(e, 1.0, 0.12), ppt(a, 1.0, 0.12), &plinth);
        b.quad(ppt(e, -1.0, 0.0), ppt(a, -1.0, 0.0), ppt(a, -1.0, 0.12), ppt(e, -1.0, 0.12), &plinth);
        let spans = (len / 4.5).round().max(1.0) as usize;
        for i in 0..=spans {
            let t = if i == 0 { 0.18_f64.min(len * 0.5) } else if i == spans { (len - 0.18).max(len * 0.5) } else { len * i as f64 / spans as f64 };
            let c = at(t);
            b.boxy([c[0], c[1]], u, 0.34, w * 1.24, c[2], c[2] + h + ch * 0.6, &plinth);
            b.boxy([c[0], c[1]], u, 0.40, w * 1.38, c[2] + h + ch * 0.6, c[2] + h + ch * 1.4, &cap);
        }
    } else {
        let mid_z = h * 0.52;
        b.quad(pt(a, 1.0, mid_z - d.rail * 0.4), pt(e, 1.0, mid_z - d.rail * 0.4), pt(e, 1.0, mid_z + d.rail * 0.4), pt(a, 1.0, mid_z + d.rail * 0.4), g_paint);
        b.quad(pt(e, -1.0, mid_z - d.rail * 0.4), pt(a, -1.0, mid_z - d.rail * 0.4), pt(a, -1.0, mid_z + d.rail * 0.4), pt(e, -1.0, mid_z + d.rail * 0.4), g_paint);
        let posts = (len / d.post_spacing).ceil().max(1.0) as usize;
        for i in 0..=posts {
            let c = at(len * i as f64 / posts as f64);
            b.boxy([c[0], c[1]], u, d.rail, d.rail, c[2], c[2] + h, g_paint);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crossing_tracks_stay_below_an_oblique_viaduct() {
        let map = Map {
            bridges: vec![Bridge {
                kind: "rail".into(),
                rings: vec![vec![[0., -3.], [20., -3.], [20., 3.], [0., 3.], [0., -3.]]],
                line: vec![[0., 0.], [20., 0.]],
                deck: vec![6., 6.],
                ..Default::default()
            }],
            ..Default::default()
        };
        let height = |axis| deck_under_along(&map, None, [10., 0.], Some(axis), Some("rail"));
        assert_eq!(height([0.8, 0.6]), None);
        assert_eq!(height([-1.0, 0.0]), Some(6.0));
    }

    #[test]
    fn bridge_underside_normals_face_downward() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap();
        map::defs::init(root);
        let pal = super::super::palette::load().unwrap();
        let lay = Layers::new(&pal).unwrap();
        let map = Map {
            bridges: vec![Bridge {
                kind: "rail".into(),
                rings: vec![vec![[0.0, -3.0], [20.0, -3.0], [20.0, 3.0], [0.0, 3.0], [0.0, -3.0]]],
                line: vec![[0.0, 0.0], [20.0, 0.0]],
                deck: vec![5.0, 5.0],
                deck_from: "lidar".into(),
                parapet: "railing".into(),
                parapet_height: 1.1,
                inferred: vec![],
            }],
            ..Default::default()
        };
        let mut b = Builder::new(None);
        draw(&mut b, &map, &lay).unwrap();
        let pieces = b.finish();
        let bridge_piece = pieces.iter().find(|p| p.material == "bridge").expect("bridge mesh");
        let down_tris = bridge_piece
            .mesh
            .positions
            .chunks_exact(3)
            .zip(bridge_piece.mesh.normals.chunks_exact(3))
            .filter(|(ps, _)| ps.iter().all(|p| (p[2] - 4.2).abs() < 0.05))
            .count();
        let down_ok = bridge_piece
            .mesh
            .positions
            .chunks_exact(3)
            .zip(bridge_piece.mesh.normals.chunks_exact(3))
            .filter(|(ps, _)| ps.iter().all(|p| (p[2] - 4.2).abs() < 0.05))
            .all(|(_, ns)| ns.iter().all(|n| n[2] < -0.5));
        assert!(down_tris > 0 && down_ok, "bridge underside must have downward normals (-Z)");
    }

    #[test]
    fn constant_smeared_deck_over_trench_does_not_spike_at_rim() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap();
        map::defs::init(root);
        let pal = super::super::palette::load().unwrap();
        let lay = Layers::new(&pal).unwrap();
        let (nx, ny, cell) = (21, 11, 2.0);
        let mut g_z = vec![-5.0f32; nx * ny];
        for j in 0..ny {
            for i in 0..nx {
                let x = -20.0 + i as f64 * cell;
                if x >= 8.0 {
                    g_z[j * nx + i] = 0.6;
                }
            }
        }
        let grid = render_kit::Grid { x0: -20.0, y0: -10.0, cell, nx, ny, z: g_z.into() };
        let map = Map {
            bridges: vec![Bridge {
                kind: "rail".into(),
                rings: vec![vec![[0.0, -3.0], [10.0, -3.0], [10.0, 3.0], [0.0, 3.0], [0.0, -3.0]]],
                line: vec![[0.0, 0.0], [5.0, 0.0], [10.0, 0.0]],
                deck: vec![5.6, 5.6, 5.6],
                deck_from: "lidar".into(),
                parapet: "railing".into(),
                parapet_height: 1.1,
                inferred: vec![],
            }],
            ..Default::default()
        };
        let mut b = Builder::new(Some(grid));
        draw(&mut b, &map, &lay).unwrap();
        let pieces = b.finish();
        let bridge_piece = pieces.iter().find(|p| p.material == "bridge").expect("bridge mesh");
        let max_z = bridge_piece.mesh.positions.iter().map(|p| p[2]).fold(f32::NEG_INFINITY, f32::max);
        assert!(max_z < 2.5, "bridge deck must not spike above trench rim (max_z={max_z})");
    }

    #[test]
    fn sparse_arched_bridge_undersides_have_zero_upward_tris() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap();
        map::defs::init(root);
        let pal = super::super::palette::load().unwrap();
        let lay = Layers::new(&pal).unwrap();
        let r0 = vec![vec![[149.21, -102.41], [144.35, -103.57], [145.41, -108.02], [145.44, -108.15], [148.01, -116.92], [148.04, -117.04], [148.15, -117.35], [148.2, -117.47], [151.89, -126.53], [151.94, -126.65], [175.84, -177.8], [184.78, -199.25], [188.73, -211.49], [190.17, -217.67], [190.9, -222.51], [191.87, -232.4], [191.9, -242.41], [191.58, -249.89], [194.08, -250.0], [196.58, -250.0], [196.89, -242.57], [196.9, -242.45], [196.87, -232.28], [196.87, -232.17], [196.87, -232.14], [196.86, -232.01], [195.87, -221.96], [195.85, -221.83], [195.1, -216.83], [195.07, -216.63], [193.57, -210.25], [193.52, -210.05], [189.5, -197.62], [189.43, -197.43], [180.44, -175.83], [180.4, -175.73], [156.49, -124.59], [152.85, -115.64], [152.79, -115.45], [150.26, -106.8], [149.21, -102.41]]];
        let l0 = vec![[194.08, -250.0], [194.16, -248.02], [194.24, -246.05], [194.33, -244.07], [194.4, -242.09], [194.39, -240.12], [194.39, -238.14], [194.38, -236.16], [194.38, -234.18], [194.36, -232.2], [194.17, -230.24], [193.98, -228.27], [193.78, -226.3], [193.59, -224.33], [193.4, -222.36], [193.11, -220.4], [192.82, -218.45], [192.47, -216.5], [192.02, -214.58], [191.57, -212.65], [191.11, -210.73], [190.5, -208.84], [189.89, -206.96], [189.28, -205.08], [188.68, -203.2], [188.07, -201.31], [187.46, -199.43], [186.79, -197.57], [186.03, -195.75], [185.27, -193.92], [184.51, -192.1], [183.74, -190.27], [182.98, -188.44], [182.22, -186.62], [181.46, -184.79], [180.7, -182.97], [179.94, -181.14], [179.18, -179.31], [178.42, -177.49], [177.61, -175.68], [176.78, -173.89], [175.94, -172.1], [175.1, -170.31], [174.26, -168.51], [173.43, -166.72], [172.59, -164.93], [171.75, -163.14], [170.91, -161.35], [170.08, -159.55], [169.24, -157.76], [168.4, -155.97], [167.56, -154.18], [166.73, -152.39], [165.89, -150.59], [165.05, -148.8], [164.21, -147.01], [163.38, -145.22], [162.54, -143.43], [161.7, -141.63], [160.86, -139.84], [160.03, -138.05], [159.19, -136.26], [158.35, -134.47], [157.51, -132.67], [156.67, -130.88], [155.84, -129.09], [155.0, -127.3], [154.17, -125.5], [153.42, -123.67], [152.68, -121.84], [151.93, -120.01], [151.19, -118.18], [150.45, -116.34], [149.89, -114.44], [149.33, -112.54], [148.78, -110.65], [148.22, -108.75], [147.7, -106.84], [147.24, -104.92], [146.78, -102.99]];
        let d0 = vec![0.02, 0.02, 0.02, 0.02, 0.02, 0.02, 0.02, 0.02, 0.02, 0.02, 0.02, 0.02, 0.02, 0.02, 0.03, 0.03, 0.02, 0.02, 0.02, 0.02, 0.02, 0.02, 0.02, 0.02, 0.02, 0.02, 0.02, 0.02, 0.02, 0.02, 0.02, 0.02, 0.02, 0.02, 0.02, 0.02, 0.02, 0.02, 0.02, 0.02, 0.02, 0.02, 0.02, 0.02, 0.02, 0.02, 0.02, 0.02, 0.02, 0.02, 0.02, 0.02, 0.02, 0.02, 0.03, 0.03, 0.03, 0.03, 0.03, 0.03, 0.03, 0.03, 0.03, 0.03, 0.03, 0.03, 0.03, 0.03, 0.03, 0.03, 0.03, 0.03, 0.03, 0.03, 0.03, 0.03, 0.03, 0.03, 0.03, 0.03];
        let r1 = vec![vec![[138.37, -42.72], [138.37, -42.95], [138.95, -64.4], [138.96, -64.53], [139.77, -77.0], [139.77, -77.06], [140.54, -86.52], [140.56, -86.68], [141.76, -96.01], [141.8, -96.28], [143.35, -103.71], [150.21, -102.28], [148.68, -94.98], [147.51, -85.87], [146.75, -76.52], [145.95, -64.14], [145.37, -42.87], [145.9, -29.22], [138.91, -28.95], [138.37, -42.72]]];
        let l1 = vec![[146.78, -102.99], [146.38, -101.08], [145.98, -99.17], [145.58, -97.26], [145.2, -95.34], [144.95, -93.4], [144.7, -91.47], [144.46, -89.53], [144.21, -87.59], [143.98, -85.65], [143.83, -83.71], [143.67, -81.76], [143.51, -79.81], [143.35, -77.87], [143.2, -75.92], [143.08, -73.97], [142.95, -72.02], [142.83, -70.07], [142.7, -68.12], [142.57, -66.17], [142.45, -64.22], [142.4, -62.27], [142.35, -60.32], [142.29, -58.37], [142.24, -56.41], [142.19, -54.46], [142.13, -52.51], [142.08, -50.56], [142.03, -48.61], [141.98, -46.65], [141.92, -44.7], [141.88, -42.75], [141.95, -40.8], [142.03, -38.84], [142.1, -36.89], [142.18, -34.94], [142.25, -32.99], [142.33, -31.04], [142.41, -29.09]];
        let d1 = vec![0.03, 0.03, 0.03, 0.03, 0.04, 0.04, 0.04, 0.05, 0.05, 0.05, 0.04, 0.04, 0.04, 0.09, 9.74, 11.22, 11.22, 11.22, 11.22, 0.05, 0.05, 0.05, 0.05, 8.97, 10.44, 12.77, 16.36, 16.55, 16.81, 16.81, 16.81, 16.55, 12.450000000000001, 12.11, 11.67, 11.57, 11.57, 8.67, 0.06];
        let map = Map {
            bridges: vec![
                Bridge { kind: "road".into(), rings: r0, line: l0, deck: d0, parapet: "steel".into(), parapet_height: 1.1, ..Default::default() },
                Bridge { kind: "road".into(), rings: r1, line: l1, deck: d1, parapet: "steel".into(), parapet_height: 1.1, ..Default::default() },
            ],
            ..Default::default()
        };
        let mut b = Builder::new(None);
        draw(&mut b, &map, &lay).unwrap();
        let pieces = b.finish();
        let mesh = &pieces.iter().find(|p| p.material == "bridge").unwrap().mesh;
        let br = &map.bridges[1];
        let mut bot_tris = 0usize;
        for (ps, ns) in mesh.positions.chunks_exact(3).zip(mesh.normals.chunks_exact(3)) {
            let cx = (ps[0][0] + ps[1][0] + ps[2][0]) as f64 / 3.0;
            let cy = (ps[0][1] + ps[1][1] + ps[2][1]) as f64 / 3.0;
            if !render_kit::plane::inside(&br.rings, [cx, cy]) && !ps.iter().any(|q| render_kit::plane::inside(&br.rings, [q[0] as f64, q[1] as f64])) { continue; }
            let is_bot = ps.iter().all(|q| {
                let top = bridge_deck_z(br, None, [q[0] as f64, q[1] as f64]);
                (q[2] as f64 - (top - 0.8)).abs() < 0.20
            });
            if is_bot {
                let ab = [ps[1][0]-ps[0][0], ps[1][1]-ps[0][1], ps[1][2]-ps[0][2]];
                let ac = [ps[2][0]-ps[0][0], ps[2][1]-ps[0][1], ps[2][2]-ps[0][2]];
                let cx = ab[1] * ac[2] - ab[2] * ac[1];
                let cy = ab[2] * ac[0] - ab[0] * ac[2];
                let cz = ab[0] * ac[1] - ab[1] * ac[0];
                let len = (cx * cx + cy * cy + cz * cz).sqrt();
                let gnz = if len > 1e-8 { cz / len } else { 0.0 };
                let vnz = (ns[0][2] + ns[1][2] + ns[2][2]) / 3.0;
                assert!(gnz <= 0.0 && vnz <= 0.0, "expected non-upward bridge underside tri, got gnz={gnz:.4} vnz={vnz:.4}");
                if gnz < -0.5 && vnz < -0.5 {
                    bot_tris += 1;
                }
            }
        }
        assert!(bot_tris > 0);
    }

    #[test]
    fn clamped_flat_bridge_over_slope_has_zero_upward_underside_slivers() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap();
        map::defs::init(root);
        let pal = super::super::palette::load().unwrap();
        let lay = Layers::new(&pal).unwrap();
        let r0 = vec![vec![[149.21, -102.41], [144.35, -103.57], [145.41, -108.02], [145.44, -108.15], [148.01, -116.92], [148.04, -117.04], [148.15, -117.35], [148.2, -117.47], [151.89, -126.53], [151.94, -126.65], [175.84, -177.8], [184.78, -199.25], [188.73, -211.49], [190.17, -217.67], [190.9, -222.51], [191.87, -232.4], [191.9, -242.41], [191.58, -249.89], [194.08, -250.0], [196.58, -250.0], [196.89, -242.57], [196.9, -242.45], [196.87, -232.28], [196.87, -232.17], [196.87, -232.14], [196.86, -232.01], [195.87, -221.96], [195.85, -221.83], [195.1, -216.83], [195.07, -216.63], [193.57, -210.25], [193.52, -210.05], [189.5, -197.62], [189.43, -197.43], [180.44, -175.83], [180.4, -175.73], [156.49, -124.59], [152.85, -115.64], [152.79, -115.45], [150.26, -106.8], [149.21, -102.41]]];
        let l0 = vec![[194.08, -250.0], [194.16, -248.02], [194.24, -246.05], [194.33, -244.07], [194.4, -242.09], [194.39, -240.12], [194.39, -238.14], [194.38, -236.16], [194.38, -234.18], [194.36, -232.2], [194.17, -230.24], [193.98, -228.27], [193.78, -226.3], [193.59, -224.33], [193.4, -222.36], [193.11, -220.4], [192.82, -218.45], [192.47, -216.5], [192.02, -214.58], [191.57, -212.65], [191.11, -210.73], [190.5, -208.84], [189.89, -206.96], [189.28, -205.08], [188.68, -203.2], [188.07, -201.31], [187.46, -199.43], [186.79, -197.57], [186.03, -195.75], [185.27, -193.92], [184.51, -192.1], [183.74, -190.27], [182.98, -188.44], [182.22, -186.62], [181.46, -184.79], [180.7, -182.97], [179.94, -181.14], [179.18, -179.31], [178.42, -177.49], [177.61, -175.68], [176.78, -173.89], [175.94, -172.1], [175.1, -170.31], [174.26, -168.51], [173.43, -166.72], [172.59, -164.93], [171.75, -163.14], [170.91, -161.35], [170.08, -159.55], [169.24, -157.76], [168.4, -155.97], [167.56, -154.18], [166.73, -152.39], [165.89, -150.59], [165.05, -148.8], [164.21, -147.01], [163.38, -145.22], [162.54, -143.43], [161.7, -141.63], [160.86, -139.84], [160.03, -138.05], [159.19, -136.26], [158.35, -134.47], [157.51, -132.67], [156.67, -130.88], [155.84, -129.09], [155.0, -127.3], [154.17, -125.5], [153.42, -123.67], [152.68, -121.84], [151.93, -120.01], [151.19, -118.18], [150.45, -116.34], [149.89, -114.44], [149.33, -112.54], [148.78, -110.65], [148.22, -108.75], [147.7, -106.84], [147.24, -104.92], [146.78, -102.99]];
        let d0 = vec![0.02; l0.len()];
        let (nx, ny, cell) = (256, 256, 2.0);
        let mut z = vec![1.08f32; nx * ny];
        for j in 0..ny {
            let y = -255.0 + j as f64 * cell;
            if y < -200.0 {
                for i in 0..nx {
                    z[j * nx + i] = (1.08 + (-200.0 - y) * 0.1) as f32;
                }
            }
        }
        let grid = render_kit::Grid { x0: -255.0, y0: -255.0, cell, nx, ny, z: z.into() };
        let map = Map {
            bridges: vec![Bridge { kind: "road".into(), rings: r0, line: l0, deck: d0, parapet: "steel".into(), parapet_height: 1.1, ..Default::default() }],
            ..Default::default()
        };
        let mut b = Builder::new(Some(grid.clone()));
        draw(&mut b, &map, &lay).unwrap();
        let pieces = b.finish();
        let mesh = &pieces.iter().find(|p| p.material == "bridge").unwrap().mesh;
        let br = &map.bridges[0];
        let mut downward = 0usize;
        for (ps, ns) in mesh.positions.chunks_exact(3).zip(mesh.normals.chunks_exact(3)) {
            let is_bot = ps.iter().all(|q| {
                let top = bridge_deck_z(br, Some(&grid), [q[0] as f64, q[1] as f64]);
                (q[2] as f64 - (top - 0.8)).abs() < 0.20
            });
            if is_bot {
                let ab = [ps[1][0]-ps[0][0], ps[1][1]-ps[0][1], ps[1][2]-ps[0][2]];
                let ac = [ps[2][0]-ps[0][0], ps[2][1]-ps[0][1], ps[2][2]-ps[0][2]];
                let cx = ab[1]*ac[2] - ab[2]*ac[1];
                let cy = ab[2]*ac[0] - ab[0]*ac[2];
                let cz = ab[0]*ac[1] - ab[1]*ac[0];
                let len = (cx*cx + cy*cy + cz*cz).sqrt();
                let gnz = if len > 1e-8 { cz / len } else { 0.0 };
                let vnz = (ns[0][2] + ns[1][2] + ns[2][2]) / 3.0;
                assert!(gnz <= 0.0 && vnz <= 0.0, "unexpected upward underside tri gnz={gnz:.4} vnz={vnz:.4}");
                if gnz < -0.5 && vnz < -0.5 {
                    downward += 1;
                }
            }
        }
        assert!(downward > 0);
    }
}
