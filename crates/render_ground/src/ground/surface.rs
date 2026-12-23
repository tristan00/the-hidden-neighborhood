use super::layers::Layers;
use super::palette::Palette;
use anyhow::Result;
use map::schema::Map;
use render_kit::plane::{bbox, grow, inside, open_ring, polygons, seg_dist};
use render_kit::{Builder, Grid, Paint, Pt, Rgb};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::sync::OnceLock;

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
struct Kind {
    material: String,
    sunk: f64,
    rim: [f64; 2],
    rim_colour: Rgb,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    unstated: Rgb,
    kind: BTreeMap<String, Kind>,
    wear: Wear,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Wear {
    kinds: Vec<String>,
    reach: f64,
    worn: Rgb,
    share: BTreeMap<String, f64>,
}

struct SurfaceContract {
    layers: Layers,
    sunk: BTreeMap<String, f64>,
}

fn contract() -> &'static SurfaceContract {
    static C: OnceLock<SurfaceContract> = OnceLock::new();
    C.get_or_init(|| {
        let pal = super::palette::load().expect("render/palette");
        let layers = Layers::new(&pal).expect("render/layers");
        let d: Def = map::defs::load("render/surfaces").expect("render/surfaces");
        let sunk = d.kind.into_iter().map(|(k, v)| (k, v.sunk)).collect();
        SurfaceContract { layers, sunk }
    })
}

use map::ground::effective_lift;

pub fn cap_z_with(layers: &Layers, sunk: f64, kind: &str, lift: f64) -> f64 {
    let z = layers.of(kind);
    let eff_lift = effective_lift(kind, lift);
    if eff_lift > 0.0 {
        let road_z = layers.of("asphalt");
        let bias = (z - road_z) * 0.15;
        (road_z + eff_lift + bias).max(layers.step)
    } else {
        (z - sunk).max(layers.step)
    }
}

pub fn surface_cap_z(kind: &str, lift: f64) -> f64 {
    let c = contract();
    let sunk = c.sunk.get(kind).copied().unwrap_or(0.0);
    cap_z_with(&c.layers, sunk, kind, lift)
}

pub fn road_base_z() -> f64 {
    surface_cap_z("asphalt", 0.0)
}

pub fn curb_top_z(height: f64) -> f64 {
    road_base_z() + height
}

fn smoothness(map: &Map, p: [f64; 2], reach: f64) -> Option<&str> {
    let seg = |a: [f64; 2], b: [f64; 2]| {
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let l2 = dx * dx + dy * dy;
        let t = if l2 > 0.0 { (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
        ((a[0] + dx * t - p[0]).powi(2) + (a[1] + dy * t - p[1]).powi(2)).sqrt()
    };
    map.streets
        .iter()
        .filter_map(|st| Some((st.attrs.get("smoothness")?, st.line.windows(2).map(|w| seg(w[0], w[1])).fold(f64::INFINITY, f64::min))))
        .filter(|(_, d)| *d <= reach)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(s, _)| s.as_str())
}

fn mix(a: Rgb, b: Rgb, t: f64) -> Rgb {
    let c = |x: u8, y: u8| (x as f64 + (y as f64 - x as f64) * t.clamp(0.0, 1.0)).round() as u8;
    [c(a[0], b[0]), c(a[1], b[1]), c(a[2], b[2])]
}

pub(super) fn soil_earth_colour(base: Rgb, map: &Map, strength: f64) -> Rgb {
    let rate = |k: &str| map.meta.rates.get(k).map(|(v, _)| *v).filter(|v| v.is_finite());
    let clay = rate("soil_clay");
    let sand = rate("soil_sand");
    let cfvo = rate("soil_cfvo");
    let soc = rate("soil_soc");
    if clay.is_none() && sand.is_none() && cfvo.is_none() && soc.is_none() {
        return base;
    }
    let w_clay = clay.map_or(0.0, |v| (v / 550.0).clamp(0.0, 1.0));
    let w_sand = sand.map_or(0.0, |v| (v / 750.0).clamp(0.0, 1.0));
    let w_cfvo = cfvo.map_or(0.0, |v| (v / 350.0).clamp(0.0, 1.0));
    let w_sum = w_clay + w_sand + w_cfvo;
    let mut out = if w_sum > 0.05 {
        let target = [
            ((158.0 * w_clay + 182.0 * w_sand + 138.0 * w_cfvo) / w_sum).clamp(0.0, 255.0).round() as u8,
            ((102.0 * w_clay + 168.0 * w_sand + 134.0 * w_cfvo) / w_sum).clamp(0.0, 255.0).round() as u8,
            ((74.0 * w_clay + 138.0 * w_sand + 128.0 * w_cfvo) / w_sum).clamp(0.0, 255.0).round() as u8,
        ];
        mix(base, target, strength.clamp(0.0, 1.0))
    } else {
        base
    };
    if let Some(s) = soc {
        let soc_k = (s / 280.0).clamp(0.0, 1.0) * strength.clamp(0.0, 1.0);
        let dark = 1.0 - 0.34 * soc_k;
        out = out.map(|v| (v as f64 * dark).clamp(0.0, 255.0).round() as u8);
    }
    out
}

fn is_soil_kind(kind: &str) -> bool {
    matches!(kind, "bare" | "soil" | "sand" | "clay" | "gravel" | "rock" | "allotment" | "allotment_bed" | "bed" | "tree_pit" | "mulch" | "forest_floor")
}

fn is_stream_kind(kind: &str) -> bool {
    matches!(kind, "stream" | "brook" | "creek" | "ditch" | "drain" | "burn" | "waterway")
}

pub(super) fn measured_level(w: &map::land::Water) -> Option<f64> {
    if is_stream_kind(&w.kind) || w.level_from.is_empty() || w.level_from == "datum" || !w.level.is_finite() {
        return None;
    }
    let ring = open_ring(w.rings.first()?);
    let area = render_kit::plane::signed_area(ring).abs();
    (area > 5.0 * ring_perim(ring).max(1.0)).then_some(w.level)
}

fn water_plane(map: &Map, rings: &[Vec<Pt>]) -> Option<f64> {
    map.water.iter().find(|w| w.rings.first() == rings.first()).and_then(measured_level)
}

fn stream_like_rings(rings: &[Vec<Pt>], map: &Map, ground: Option<&Grid>) -> bool {
    let Some(outer) = rings.first() else { return false };
    let open = open_ring(outer);
    if open.len() < 3 {
        return false;
    }
    let c = open.iter().fold([0.0, 0.0], |a, p| [a[0] + p[0] / open.len() as f64, a[1] + p[1] / open.len() as f64]);
    if map.water.iter().any(|w| is_stream_kind(&w.kind) && inside(&w.rings, c)) {
        return true;
    }
    if water_plane(map, rings).is_some() {
        return false;
    }
    let area = render_kit::plane::signed_area(open).abs();
    let perim = ring_perim(open).max(1.0);
    if area / perim <= 5.0 {
        return true;
    }
    if let Some(g) = ground {
        let (mut zlo, mut zhi) = (f64::INFINITY, f64::NEG_INFINITY);
        for &p in open {
            let z = g.at(p);
            zlo = zlo.min(z);
            zhi = zhi.max(z);
        }
        if zhi - zlo > 0.30 {
            return true;
        }
    }
    false
}

fn collect_stream_polys(map: &Map, ground: Option<&Grid>) -> Vec<Vec<Vec<Pt>>> {
    let mut polys: Vec<Vec<Vec<Pt>>> = Vec::new();
    for s in &map.surfaces {
        if s.kind == "water" && stream_like_rings(&s.rings, map, ground) {
            polys.push(s.rings.clone());
        }
    }
    for w in &map.water {
        if !is_stream_kind(&w.kind) && !stream_like_rings(&w.rings, map, ground) {
            continue;
        }
        let Some(outer) = w.rings.first() else { continue };
        let open = open_ring(outer);
        if open.len() < 3 {
            continue;
        }
        let c = open.iter().fold([0.0, 0.0], |a, p| [a[0] + p[0] / open.len() as f64, a[1] + p[1] / open.len() as f64]);
        let covered = polys.iter().any(|p| inside(p, c));
        if !covered {
            polys.push(w.rings.clone());
        }
    }
    polys
}

pub(super) fn carve_streams(ground: &Grid, map: &Map) -> Grid {
    let polys = collect_stream_polys(map, Some(ground));
    let lakes: Vec<_> = map.water.iter().filter_map(|w| Some((&w.rings, measured_level(w)?))).collect();
    if (polys.is_empty() && lakes.is_empty()) || ground.nx < 2 || ground.ny < 2 {
        return ground.clone();
    }
    let no_carve: Vec<(&[Vec<Pt>], [f64; 4])> = map
        .surfaces
        .iter()
        .filter(|s| {
            !s.rings.is_empty()
                && (s.lift > 0.02
                    || matches!(
                        s.kind.as_str(),
                        "asphalt" | "paved" | "concrete" | "concrete_road" | "sidewalk" | "walk" | "paving" | "sett" | "driveway" | "parking_lane" | "parking_bay" | "cycle_track" | "turning_head"
                    ))
        })
        .map(|s| (s.rings.as_slice(), bbox(&s.rings)))
        .chain(map.buildings.iter().filter(|b| !b.rings.is_empty()).map(|b| (b.rings.as_slice(), bbox(&b.rings))))
        .collect();
    let bridges: Vec<(&[Vec<Pt>], [f64; 4])> = map
        .bridges
        .iter()
        .filter(|br| !br.rings.is_empty())
        .map(|br| (br.rings.as_slice(), bbox(&br.rings)))
        .collect();
    let blocked_cell = |p: Pt| -> bool {
        let on_bridge = bridges.iter().any(|(r, bb)| p[0] >= bb[0] && p[0] <= bb[2] && p[1] >= bb[1] && p[1] <= bb[3] && inside(r, p));
        if on_bridge {
            return false;
        }
        no_carve.iter().any(|(r, bb)| p[0] >= bb[0] && p[0] <= bb[2] && p[1] >= bb[1] && p[1] <= bb[3] && inside(r, p))
    };
    let mut carve = vec![0.0f32; ground.nx * ground.ny];
    let bank_pad = 1.6_f64.max(ground.cell * 0.9);
    for rings in &polys {
        let bb = bbox(rings);
        if !bb[0].is_finite() {
            continue;
        }
        let i0 = ((bb[0] - bank_pad - ground.x0) / ground.cell).floor().max(0.0) as usize;
        let j0 = ((bb[1] - bank_pad - ground.y0) / ground.cell).floor().max(0.0) as usize;
        let i1 = (((bb[2] + bank_pad - ground.x0) / ground.cell).ceil().max(0.0) as usize).min(ground.nx - 1);
        let j1 = (((bb[3] + bank_pad - ground.y0) / ground.cell).ceil().max(0.0) as usize).min(ground.ny - 1);
        for j in j0..=j1 {
            let y = ground.y0 + j as f64 * ground.cell;
            for i in i0..=i1 {
                let x = ground.x0 + i as f64 * ground.cell;
                let p = [x, y];
                if blocked_cell(p) {
                    continue;
                }
                let d_edge = rings
                    .iter()
                    .flat_map(|r| {
                        let op = open_ring(r);
                        (0..op.len()).map(move |k| seg_dist(p, op[k], op[(k + 1) % op.len()]))
                    })
                    .fold(f64::INFINITY, f64::min);
                let depth = if inside(rings, p) {
                    let t = (d_edge / 1.0).clamp(0.0, 1.0);
                    0.24 + 0.14 * t
                } else if d_edge < bank_pad {
                    let u = 1.0 - d_edge / bank_pad;
                    let s = u * u * (3.0 - 2.0 * u);
                    0.24 * s
                } else {
                    0.0
                };
                if depth > 0.0 {
                    let idx = j * ground.nx + i;
                    carve[idx] = carve[idx].max(depth as f32);
                }
            }
        }
    }
    for (rings, level) in lakes {
        let bb = bbox(rings);
        let i0 = ((bb[0] - ground.x0) / ground.cell).floor().max(0.0) as usize;
        let j0 = ((bb[1] - ground.y0) / ground.cell).floor().max(0.0) as usize;
        let i1 = (((bb[2] - ground.x0) / ground.cell).ceil().max(0.0) as usize).min(ground.nx - 1);
        let j1 = (((bb[3] - ground.y0) / ground.cell).ceil().max(0.0) as usize).min(ground.ny - 1);
        for j in j0..=j1 {
            for i in i0..=i1 {
                let p = [ground.x0 + i as f64 * ground.cell, ground.y0 + j as f64 * ground.cell];
                let k = j * ground.nx + i;
                if ground.z[k] > level as f32 - 0.12 && inside(rings, p) && !blocked_cell(p) {
                    carve[k] = carve[k].max(ground.z[k] - level as f32 + 0.12);
                }
            }
        }
    }
    let z: Vec<f32> = ground.z.iter().zip(carve).map(|(&zv, c)| zv - c).collect();
    Grid {
        cell: ground.cell,
        x0: ground.x0,
        y0: ground.y0,
        nx: ground.nx,
        ny: ground.ny,
        z: z.into(),
    }
}

fn draw_stream_bank_collar(b: &mut Builder, outer: &[Pt], dz_in: f64, dz_out: f64, bank_w: f64, paint: &Paint) {
    let open = open_ring(outer);
    if open.len() < 3 {
        return;
    }
    let area: f64 = (0..open.len()).map(|i| open[i][0] * open[(i + 1) % open.len()][1] - open[(i + 1) % open.len()][0] * open[i][1]).sum();
    let sg = if area >= 0.0 { 1.0 } else { -1.0 };
    let edge_n = |a: Pt, c: Pt| -> Pt {
        let l = (c[0] - a[0]).hypot(c[1] - a[1]).max(f64::MIN_POSITIVE);
        [(c[1] - a[1]) / l * sg, -(c[0] - a[0]) / l * sg]
    };
    let n = open.len();
    let mut out_pts = Vec::with_capacity(n);
    for i in 0..n {
        let (p, a, c) = (open[(i + n - 1) % n], open[i], open[(i + 1) % n]);
        let (n1, n2) = (edge_n(p, a), edge_n(a, c));
        let k = (1.0 + n1[0] * n2[0] + n1[1] * n2[1]).max(1.0);
        let nx = (n1[0] + n2[0]) / k;
        let ny = (n1[1] + n2[1]) / k;
        let lim = bank_w.min(bank_w * 1.35);
        out_pts.push([a[0] + (nx * bank_w).clamp(-lim, lim), a[1] + (ny * bank_w).clamp(-lim, lim)]);
    }
    let max_step = b.ground().map_or(2.0, |g| (g.cell * 0.9).clamp(0.8, 1.5));
    for i in 0..n {
        let j = (i + 1) % n;
        let (a0, a1) = (open[i], open[j]);
        let (b0, b1) = (out_pts[i], out_pts[j]);
        let len = (a1[0] - a0[0]).hypot(a1[1] - a0[1]);
        let subs = (len / max_step).ceil().max(1.0) as usize;
        for s in 0..subs {
            let t0 = s as f64 / subs as f64;
            let t1 = (s + 1) as f64 / subs as f64;
            let lerp = |p: Pt, q: Pt, t: f64| [p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t];
            let p0 = lerp(a0, a1, t0);
            let p1 = lerp(a0, a1, t1);
            let q0 = lerp(b0, b1, t0);
            let q1 = lerp(b0, b1, t1);
            if sg >= 0.0 {
                b.quad([p0[0], p0[1], dz_in], [q0[0], q0[1], dz_out], [q1[0], q1[1], dz_out], [p1[0], p1[1], dz_in], paint);
            } else {
                b.quad([p0[0], p0[1], dz_in], [p1[0], p1[1], dz_in], [q1[0], q1[1], dz_out], [q0[0], q0[1], dz_out], paint);
            }
        }
    }
}

fn draw_stream_poly(b: &mut Builder, poly: &[&Vec<Pt>], lay: &Layers, orig_ground: Option<&Grid>, soil_map: &Map) {
    let bed_col = soil_earth_colour([112, 102, 88], soil_map, 0.40);
    let bank_col = soil_earth_colour([80, 78, 74], soil_map, 0.30);
    let bed_paint = Paint::new("gravel", bed_col);
    let bank_paint = Paint::new("gravel", bank_col);
    let water_paint = Paint::new("water/stream", [86, 138, 148]);
    let bed_dz = if orig_ground.is_some() { lay.step } else { -0.22 };
    let bank_dz = if orig_ground.is_some() { lay.step * 1.5 } else { -0.02 };
    b.smooth(true);
    cap_on_ground(b, poly, bed_dz, &bed_paint);
    draw_stream_bank_collar(b, poly[0], bed_dz, bank_dz, 0.85, &bank_paint);
    if let Some(og) = orig_ground {
        let mut wb = Builder::new(Some(og.clone()));
        wb.smooth(true);
        cap_on_ground(&mut wb, poly, -0.07, &water_paint);
        for piece in wb.finish() {
            b.add(piece);
        }
    } else {
        cap_on_ground(b, poly, lay.step, &water_paint);
    }
    b.smooth(false);
}

fn pt_in_tri(p: Pt, a: Pt, c: Pt, e: Pt) -> bool {
    let cross = |o: Pt, u: Pt, v: Pt| (u[0] - o[0]) * (v[1] - o[1]) - (u[1] - o[1]) * (v[0] - o[0]);
    let s1 = cross(p, a, c);
    let s2 = cross(p, c, e);
    let s3 = cross(p, e, a);
    !((s1 < 0.0 || s2 < 0.0 || s3 < 0.0) && (s1 > 0.0 || s2 > 0.0 || s3 > 0.0))
}

fn segs_cross(a: Pt, c: Pt, p: Pt, q: Pt) -> bool {
    let cross = |o: Pt, u: Pt, v: Pt| (u[0] - o[0]) * (v[1] - o[1]) - (u[1] - o[1]) * (v[0] - o[0]);
    cross(a, c, p) * cross(a, c, q) <= 0.0 && cross(p, q, a) * cross(p, q, c) <= 0.0
}

fn seg_near_tri(p: Pt, q: Pt, a: Pt, c: Pt, e: Pt, tx0: f64, tx1: f64, ty0: f64, ty1: f64, r: f64) -> bool {
    if tx1 < p[0].min(q[0]) - r || tx0 > p[0].max(q[0]) + r || ty1 < p[1].min(q[1]) - r || ty0 > p[1].max(q[1]) + r {
        return false;
    }
    seg_dist(a, p, q) <= r
        || seg_dist(c, p, q) <= r
        || seg_dist(e, p, q) <= r
        || pt_in_tri(p, a, c, e)
        || pt_in_tri(q, a, c, e)
        || segs_cross(a, c, p, q)
        || segs_cross(c, e, p, q)
        || segs_cross(e, a, p, q)
}

fn tri_near_curb(a: Pt, c: Pt, e: Pt, spans: &[&super::kerb::CurbSpan]) -> bool {
    let r = 4.0;
    let tx0 = a[0].min(c[0]).min(e[0]);
    let tx1 = a[0].max(c[0]).max(e[0]);
    let ty0 = a[1].min(c[1]).min(e[1]);
    let ty1 = a[1].max(c[1]).max(e[1]);
    spans.iter().any(|sp| {
        tx1 >= sp.bb[0] - r
            && tx0 <= sp.bb[2] + r
            && ty1 >= sp.bb[1] - r
            && ty0 <= sp.bb[3] + r
            && sp.pts.windows(2).any(|w| {
                (w[0].1 > 0.02 || w[1].1 > 0.02) && seg_near_tri(w[0].0, w[1].0, a, c, e, tx0, tx1, ty0, ty1, r)
            })
    })
}

#[allow(clippy::too_many_arguments)]
fn emit_curb_subdivided_tri(
    b: &mut Builder,
    a: (Pt, f64),
    c: (Pt, f64),
    e: (Pt, f64),
    spans: &[&super::kerb::CurbSpan],
    max_edge: f64,
    depth: u8,
    z: &dyn Fn(Pt) -> f64,
    paint: &Paint,
) {
    let lab = (c.0[0] - a.0[0]).hypot(c.0[1] - a.0[1]);
    let lbc = (e.0[0] - c.0[0]).hypot(e.0[1] - c.0[1]);
    let lca = (a.0[0] - e.0[0]).hypot(a.0[1] - e.0[1]);
    let lmax = lab.max(lbc).max(lca);
    if depth < 14 && lmax > max_edge && tri_near_curb(a.0, c.0, e.0, spans) {
        if lmax == lab {
            let m = [0.5 * (a.0[0] + c.0[0]), 0.5 * (a.0[1] + c.0[1])];
            let mv = (m, z(m));
            emit_curb_subdivided_tri(b, a, mv, e, spans, max_edge, depth + 1, z, paint);
            emit_curb_subdivided_tri(b, mv, c, e, spans, max_edge, depth + 1, z, paint);
        } else if lmax == lbc {
            let m = [0.5 * (c.0[0] + e.0[0]), 0.5 * (c.0[1] + e.0[1])];
            let mv = (m, z(m));
            emit_curb_subdivided_tri(b, a, c, mv, spans, max_edge, depth + 1, z, paint);
            emit_curb_subdivided_tri(b, a, mv, e, spans, max_edge, depth + 1, z, paint);
        } else {
            let m = [0.5 * (e.0[0] + a.0[0]), 0.5 * (e.0[1] + a.0[1])];
            let mv = (m, z(m));
            emit_curb_subdivided_tri(b, a, c, mv, spans, max_edge, depth + 1, z, paint);
            emit_curb_subdivided_tri(b, mv, c, e, spans, max_edge, depth + 1, z, paint);
        }
        return;
    }
    b.tri([a.0[0], a.0[1], a.1], [c.0[0], c.0[1], c.1], [e.0[0], e.0[1], e.1], paint);
}

fn cap_poly_with_curbs(
    b: &mut Builder,
    poly: &[&Vec<Pt>],
    z: &dyn Fn(Pt) -> f64,
    base_z: f64,
    paint: &Paint,
    max_edge: f64,
    spans: &[&super::kerb::CurbSpan],
) {
    let g_cell = b.ground().map(|g| (g.cell * 1.5).max(1.0));
    let step = match (g_cell, max_edge.is_finite()) {
        (Some(gc), _) => gc,
        (None, true) => max_edge,
        (None, false) => f64::INFINITY,
    };
    let dense_rings: Vec<Vec<Pt>>;
    let poly_refs: Vec<&Vec<Pt>>;
    let use_poly = if step.is_finite() {
        dense_rings = poly
            .iter()
            .map(|r| {
                let mut d = densify_ring(open_ring(r), step);
                if let Some(&first) = d.first() {
                    d.push(first);
                }
                d
            })
            .collect();
        poly_refs = dense_rings.iter().collect();
        &poly_refs[..]
    } else {
        poly
    };
    if spans.is_empty() || !max_edge.is_finite() {
        b.cap(use_poly, z, paint);
        return;
    }
    let (pts, tris) = render_kit::plane::triangulate(use_poly);
    let near_pt = |p: Pt| -> bool {
        spans.iter().any(|sp| {
            p[0] >= sp.bb[0] - 4.0 && p[0] <= sp.bb[2] + 4.0 && p[1] >= sp.bb[1] - 4.0 && p[1] <= sp.bb[3] + 4.0
        })
    };
    let zs: Vec<f64> = pts.iter().map(|&p| if near_pt(p) { z(p) } else { base_z }).collect();
    for t in tris.chunks_exact(3) {
        let (ia, ic, ie) = (t[0] as usize, t[1] as usize, t[2] as usize);
        emit_curb_subdivided_tri(
            b,
            (pts[ia], zs[ia]),
            (pts[ic], zs[ic]),
            (pts[ie], zs[ie]),
            spans,
            max_edge,
            0,
            z,
            paint,
        );
    }
}

fn cap_on_ground_fn(b: &mut Builder, poly: &[&Vec<Pt>], z: &dyn Fn(Pt) -> f64, paint: &Paint, max_edge: f64) {
    cap_poly_with_curbs(b, poly, z, 0.0, paint, max_edge, &[]);
}

fn cap_on_ground(b: &mut Builder, poly: &[&Vec<Pt>], dz: f64, paint: &Paint) {
    cap_on_ground_fn(b, poly, &|_| dz, paint, f64::INFINITY);
}

fn sidewalk_cap_fn(b: &mut Builder, poly: &[&Vec<Pt>], z: &dyn Fn(Pt) -> f64, base_z: f64, paint: &Paint, max_edge: f64, spans: &[&super::kerb::CurbSpan]) {
    let ring = open_ring(poly[0]);
    let Some((origin, axis, _)) = ring.iter().zip(ring.iter().cycle().skip(1))
        .filter_map(|(&a, &e)| render_kit::plane::dir(a, e).map(|(dir, length)| (a, dir, length)))
        .max_by(|a, b| a.2.total_cmp(&b.2)) else { return };
    let across = |p: Pt| (p[1] - origin[1]) * axis[0] - (p[0] - origin[0]) * axis[1];
    let (lo, hi) = ring.iter().map(|&p| across(p)).fold((0.0_f64, 0.0_f64), |(lo, hi), v| (lo.min(v), hi.max(v)));
    let width = (hi - lo).max(0.1);
    let scale = 1.6 * (width / 1.6).round().max(1.0) / width;
    b.project_uv(&paint.material, |b| cap_poly_with_curbs(b, poly, z, base_z, paint, max_edge, spans), |p, _| {
        let q = [p[0] as f64, p[1] as f64];
        let along = (q[0] - origin[0]) * axis[0] + (q[1] - origin[1]) * axis[1];
        [along as f32, ((across(q) - lo) * scale) as f32]
    });
}

const SAMPLED_KEEP: f64 = 0.35;

fn settle_colour(sampled: [u8; 3], palette: Option<[u8; 3]>) -> [u8; 3] {
    let Some(base) = palette else { return sampled };
    std::array::from_fn(|i| (base[i] as f64 + (sampled[i] as f64 - base[i] as f64) * SAMPLED_KEEP).round() as u8)
}

#[cfg(test)]
fn sidewalk_cap(b: &mut Builder, poly: &[&Vec<Pt>], dz: f64, paint: &Paint) {
    sidewalk_cap_fn(b, poly, &|_| dz, dz, paint, f64::INFINITY, &[]);
}

fn densify_ring(ring: &[Pt], max_step: f64) -> Vec<Pt> {
    let n = ring.len();
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let (a, c) = (ring[i], ring[(i + 1) % n]);
        out.push(a);
        let len = (c[0] - a[0]).hypot(c[1] - a[1]);
        if len > max_step {
            let steps = (len / max_step).ceil() as usize;
            for k in 1..steps {
                let t = k as f64 / steps as f64;
                out.push([a[0] + (c[0] - a[0]) * t, a[1] + (c[1] - a[1]) * t]);
            }
        }
    }
    out
}

fn surface_material<'a>(stated: &str, fallback: &'a str) -> &'a str {
    match stated.trim().to_ascii_lowercase().as_str() {
        "asphalt" | "tarmac" | "bitumen" => "asphalt",
        "paving" | "paving_stones" | "pavers" | "brick" | "bricks" | "flagstone" | "interlock" => "paving",
        "concrete" => "concrete",
        "sidewalk" => "sidewalk",
        "sett" | "cobblestone" | "stone" => "sett",
        "gravel" | "pebblestone" | "compacted" | "rock" => "gravel",
        "soil" | "dirt" | "earth" | "sand" | "clay" | "bare" => "soil",
        "mulch" | "woodchips" | "bark" => "mulch",
        "litter" => "litter",
        "grass" | "turf" | "lawn" => "grass",
        "water" => "water",
        "water/pool" => "water/pool",
        "deck" | "wood" | "timber" => "deck",
        "track" | "tartan" => "track",
        _ => fallback,
    }
}

fn ring_perim(r: &[Pt]) -> f64 {
    (0..r.len()).map(|i| (r[(i + 1) % r.len()][0] - r[i][0]).hypot(r[(i + 1) % r.len()][1] - r[i][1])).sum()
}

fn is_raster_stair(r: &[Pt]) -> bool {
    if r.len() < 10 {
        return false;
    }
    let mut stairs = 0usize;
    let n = r.len();
    for i in 0..n {
        let p = r[(i + n - 1) % n];
        let c = r[i];
        let q = r[(i + 1) % n];
        let (dx0, dy0) = (c[0] - p[0], c[1] - p[1]);
        let (dx1, dy1) = (q[0] - c[0], q[1] - c[1]);
        let l0 = dx0.hypot(dy0);
        let l1 = dx1.hypot(dy1);
        if l0 > 0.02 && l0 <= 2.6 && l1 > 0.02 && l1 <= 2.6 {
            let dot = (dx0 * dx1 + dy0 * dy1) / (l0 * l1);
            if dot.abs() <= 0.35 {
                stairs += 1;
            }
        }
    }
    stairs >= 4 && stairs * 3 >= n
}

fn clean_ring(raw: &[Pt], half: f64, raster_src: bool) -> Vec<Pt> {
    let open = open_ring(raw);
    let mut pts: Vec<Pt> = Vec::with_capacity(open.len());
    for &p in open {
        if pts.last().is_none_or(|q| (p[0] - q[0]).hypot(p[1] - q[1]) > 0.02) {
            pts.push(p);
        }
    }
    if pts.len() >= 2 && (pts[0][0] - pts[pts.len() - 1][0]).hypot(pts[0][1] - pts[pts.len() - 1][1]) <= 0.02 {
        pts.pop();
    }
    if pts.len() < 3 || (!raster_src && !is_raster_stair(&pts)) {
        return pts;
    }
    let n = pts.len();
    for _ in 0..3 {
        let prev_pts = pts.clone();
        for i in 0..n {
            let p = prev_pts[(i + n - 1) % n];
            let c = prev_pts[i];
            let q = prev_pts[(i + 1) % n];
            if half > 0.0 && (c[0].abs() >= half - 0.25 || c[1].abs() >= half - 0.25) {
                continue;
            }
            let dp = (c[0] - p[0]).hypot(c[1] - p[1]);
            let dq = (q[0] - c[0]).hypot(q[1] - c[1]);
            if dp > 0.02 && dp <= 2.6 && dq > 0.02 && dq <= 2.6 {
                let dot = ((c[0] - p[0]) * (q[0] - c[0]) + (c[1] - p[1]) * (q[1] - c[1])) / (dp * dq);
                if dot < 0.85 {
                    pts[i] = [0.5 * c[0] + 0.25 * p[0] + 0.25 * q[0], 0.5 * c[1] + 0.25 * p[1] + 0.25 * q[1]];
                }
            }
        }
    }
    pts
}

#[cfg(test)]
pub fn draw(b: &mut Builder, map: &Map, pal: &Palette, lay: &Layers) -> Result<()> {
    let orig = b.ground().cloned();
    draw_with_orig(b, map, pal, lay, orig.as_ref())
}

fn curb_height_near(
    p: Pt,
    spans: &[&super::kerb::CurbSpan],
    carriageways: &[(&[Vec<Pt>], [f64; 4])],
    check_carriageways: bool,
) -> Option<f64> {
    const FULL_REACH: f64 = 2.2;
    const RAMP_REACH: f64 = 3.6;
    let mut best_d = RAMP_REACH;
    let mut best_h = 0.0;
    for span in spans {
        let bb = span.bb;
        if p[0] < bb[0] - RAMP_REACH || p[0] > bb[2] + RAMP_REACH || p[1] < bb[1] - RAMP_REACH || p[1] > bb[3] + RAMP_REACH {
            continue;
        }
        for w in span.pts.windows(2) {
            let (a, ha) = w[0];
            let (c, hc) = w[1];
            if ha <= 0.02 && hc <= 0.02 {
                continue;
            }
            let (dx, dy) = (c[0] - a[0], c[1] - a[1]);
            let l2 = dx * dx + dy * dy;
            let t = if l2 > 0.0 { (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
            let dist = (p[0] - a[0] - dx * t).hypot(p[1] - a[1] - dy * t);
            if dist < best_d {
                let h = ha + (hc - ha) * t;
                if h > 0.02 {
                    best_d = dist;
                    best_h = h;
                }
            }
        }
    }
    if best_h <= 0.02 {
        return None;
    }
    if check_carriageways && best_d > 0.65 {
        let in_road = carriageways.iter().any(|(rings, bb)| {
            p[0] >= bb[0] && p[0] <= bb[2] && p[1] >= bb[1] && p[1] <= bb[3] && inside(rings, p)
        });
        if in_road {
            return None;
        }
    }
    let w = if best_d <= FULL_REACH {
        1.0
    } else {
        1.0 - (best_d - FULL_REACH) / (RAMP_REACH - FULL_REACH)
    };
    Some(best_h * w)
}

fn is_loose_paving(kind: &str) -> bool {
    matches!(kind, "walk" | "paving" | "paving_stones" | "patio" | "sett")
}

const PAVING_TRIM_M: f64 = 0.32;

fn trim_paving(map: &Map, own: &map::schema::Surface, rings: &[Vec<Pt>], over: &[(usize, [f64; 4])]) -> Option<Vec<Vec<Pt>>> {
    use map::gx;
    let bb = bbox(rings);
    let cuts: Vec<_> = over
        .iter()
        .filter(|(i, o)| !std::ptr::eq(&map.surfaces[*i], own) && o[0] < bb[2] && o[2] > bb[0] && o[1] < bb[3] && o[3] > bb[1])
        .map(|(i, _)| gx::poly_of(&map.surfaces[*i].rings))
        .collect();
    if cuts.is_empty() {
        return None;
    }
    let whole = gx::poly_of(&rings.to_vec());
    let left = gx::minus(&whole, &gx::union_all(&cuts));
    Some(gx::rings_of(&gx::drop_small(gx::open(&left, PAVING_TRIM_M), 1.2)))
}

fn steady_ring(ring: &[Pt]) -> Vec<Pt> {
    let mut pts = ring.to_vec();
    let mut i = 0;
    while pts.len() > 4 && i < pts.len() {
        let n = pts.len();
        let (a, c, e) = (pts[(i + n - 1) % n], pts[i], pts[(i + 1) % n]);
        if (c[0] - a[0]).hypot(c[1] - a[1]) < 0.35 || seg_dist(c, a, e) < 0.09 {
            pts.remove(i);
        } else {
            i += 1;
        }
    }
    pts
}

const VERGE_KERB_M: f64 = 0.14;
const VERGE_KERB: Rgb = [168, 166, 160];

pub fn draw_with_orig(b: &mut Builder, map: &Map, pal: &Palette, lay: &Layers, orig_ground: Option<&Grid>) -> Result<()> {
    let d: Def = map::defs::load("render/surfaces")?;
    let none = Kind { material: "ground".into(), ..Default::default() };
    let wall_step = b.ground().map(|g| g.cell.max(0.5));
    let half = map.meta.half_size;
    let cfvo_high = map.meta.rates.get("soil_cfvo").is_some_and(|(v, _)| *v >= 180.0);
    let curb_spans = super::kerb::curb_spans(map)?;
    let carriageways: Vec<(&[Vec<Pt>], [f64; 4])> = map
        .surfaces
        .iter()
        .filter(|s| matches!(s.kind.as_str(), "asphalt" | "paved" | "concrete_road" | "turning_head" | "parking_lane" | "parking_bay") && !s.rings.is_empty())
        .map(|s| (s.rings.as_slice(), bbox(&s.rings)))
        .collect();
    let over_paving: Vec<(usize, [f64; 4])> = map
        .surfaces
        .iter()
        .enumerate()
        .filter(|(_, s)| {
            !s.rings.is_empty()
                && (matches!(s.kind.as_str(), "asphalt" | "paved" | "concrete_road" | "turning_head" | "parking_lane" | "parking_bay") || effective_lift(&s.kind, s.lift) > 0.05)
        })
        .map(|(i, s)| (i, bbox(&s.rings)))
        .collect();
    let mut rendered_streams: Vec<Vec<Vec<Pt>>> = Vec::new();
    let mut placed_caps: Vec<([f64; 4], f64, u8, bool)> = Vec::new();
    const Z_BIAS_STEP: f64 = 0.0012;
    const Z_BIAS_MAX_SLOT: u8 = 12;
    for s in &map.surfaces {
        let k = d.kind.get(&s.kind).unwrap_or(&none);
        let mut colour = if s.colour.len() == 3 {
            settle_colour([s.colour[0], s.colour[1], s.colour[2]], pal.surface.get(&s.kind).copied())
        } else {
            let base = pal.surface.get(&s.kind).copied().unwrap_or(d.unstated);
            if is_soil_kind(&s.kind) {
                soil_earth_colour(base, map, 0.45)
            } else {
                base
            }
        };
        if d.wear.kinds.contains(&s.kind) {
            let ring = s.rings.first().map(|r| r.as_slice()).unwrap_or(&[]);
            if !ring.is_empty() {
                let n = ring.len() as f64;
                let c = ring.iter().fold([0.0, 0.0], |a, q| [a[0] + q[0] / n, a[1] + q[1] / n]);
                if let Some(share) = smoothness(map, c, d.wear.reach).and_then(|x| d.wear.share.get(x)) {
                    colour = mix(colour, d.wear.worn, *share);
                }
            }
        }
        let mat = if s.material.is_empty() {
            if cfvo_high && matches!(s.kind.as_str(), "bare" | "soil") {
                "gravel"
            } else {
                k.material.as_str()
            }
        } else {
            surface_material(&s.material, &k.material)
        };
        let paint = Paint::new(mat, colour);
        let eff_lift = effective_lift(&s.kind, s.lift);
        let cap_z = cap_z_with(lay, k.sunk, &s.kind, s.lift);
        let need_skirt = eff_lift > 0.02;
        let can_curb_lift = eff_lift == 0.0
            && !curb_spans.is_empty()
            && !matches!(s.kind.as_str(), "asphalt" | "paved" | "concrete_road" | "turning_head" | "parking_lane" | "parking_bay" | "cycle_track" | "water" | "pool" | "hot_tub")
            && matches!(mat, "sidewalk" | "concrete" | "paving" | "sett" | "grass" | "asphalt");
        let raster_src = s.source == "imagery" || s.source.starts_with("hidden:") || s.source == "fill/complete" || s.source == "aerial_cover";
        let keep_micro = matches!(s.kind.as_str(), "pool" | "hot_tub" | "tree_pit" | "bed" | "allotment_bed" | "deck" | "patio" | "island" | "water");
        let filter_shards = !keep_micro && (s.kind == "asphalt" || raster_src);
        let level = if s.kind == "water" { water_plane(map, &s.rings) } else { None };
        let is_stream = s.kind == "water" && level.is_none() && stream_like_rings(&s.rings, map, orig_ground);
        let mut cleaned_rings: Vec<Vec<Pt>> = Vec::with_capacity(s.rings.len());
        for r in &s.rings {
            let pts = clean_ring(r, half, raster_src);
            if pts.len() < 3 {
                continue;
            }
            if filter_shards && render_kit::plane::signed_area(&pts).abs() < 0.5 {
                continue;
            }
            let mut closed = pts;
            closed.push(closed[0]);
            cleaned_rings.push(closed);
        }
        if is_loose_paving(&s.kind) && eff_lift == 0.0 {
            if let Some(trimmed) = trim_paving(map, s, &cleaned_rings, &over_paving) {
                cleaned_rings = trimmed;
            }
        }
        if cleaned_rings.is_empty() {
            continue;
        }
        if is_stream {
            rendered_streams.push(cleaned_rings.clone());
        }
        for poly in polygons(&cleaned_rings) {
            if filter_shards {
                let outer = open_ring(poly[0]);
                let area = render_kit::plane::signed_area(outer).abs();
                let perim = ring_perim(outer).max(1.0);
                if area < 2.0 || area / perim < 0.08 {
                    continue;
                }
                if s.source == "aerial_cover" && mat == "gravel" && (area < 4.0 || area / perim < 0.45) {
                    continue;
                }
            }
            if let Some(z) = level {
                b.stand(Some(0.0));
                b.cap(&poly, &|_| z, &paint);
                b.stand(None);
                continue;
            }
            if is_stream {
                draw_stream_poly(b, &poly, lay, orig_ground, map);
                continue;
            }
            let pb = bbox(&[poly[0].clone()]);
            let (near_spans, near_roads) = if can_curb_lift {
                let ns: Vec<&super::kerb::CurbSpan> = curb_spans
                    .iter()
                    .filter(|sp| pb[2] >= sp.bb[0] - 3.6 && pb[0] <= sp.bb[2] + 3.6 && pb[3] >= sp.bb[1] - 3.6 && pb[1] <= sp.bb[3] + 3.6)
                    .collect();
                let nr: Vec<(&[Vec<Pt>], [f64; 4])> = if !ns.is_empty() && mat != "sidewalk" {
                    carriageways
                        .iter()
                        .copied()
                        .filter(|(_, bb)| pb[2] >= bb[0] && pb[0] <= bb[2] && pb[3] >= bb[1] && pb[1] <= bb[3])
                        .collect()
                } else {
                    vec![]
                };
                (ns, nr)
            } else {
                (vec![], vec![])
            };
            let has_curb_lift = !near_spans.is_empty();
            let mut used_slots = 0u32;
            for &(obb, oz, oslot, o_curb) in &placed_caps {
                if pb[2] <= obb[0] || pb[0] >= obb[2] || pb[3] <= obb[1] || pb[1] >= obb[3] {
                    continue;
                }
                let close_z = (oz - cap_z).abs() < 0.003;
                let curb_clash = (has_curb_lift && oz > cap_z + 0.04 && oz < cap_z + 0.25 && !o_curb)
                    || (o_curb && cap_z > oz + 0.04 && cap_z < oz + 0.25 && !has_curb_lift);
                if close_z || curb_clash {
                    used_slots |= 1u32 << oslot;
                }
            }
            let mut slot = 0u8;
            while slot < Z_BIAS_MAX_SLOT && (used_slots & (1u32 << slot)) != 0 {
                slot += 1;
            }
            let z_bias = slot as f64 * Z_BIAS_STEP;
            placed_caps.push((pb, cap_z, slot, has_curb_lift));
            let poly_cap_z = cap_z + z_bias;
            let check_carriageways = mat != "sidewalk";
            let z_fn = |p: Pt| -> f64 {
                if has_curb_lift {
                    if let Some(h) = curb_height_near(p, &near_spans, &near_roads, check_carriageways) {
                        return (cap_z_with(lay, k.sunk, &s.kind, h).max(cap_z)) + z_bias;
                    }
                }
                poly_cap_z
            };
            let max_edge = if has_curb_lift { 1.5 } else { f64::INFINITY };
            let mut sb = if (need_skirt || has_curb_lift) && orig_ground.is_some() {
                Some(Builder::new(orig_ground.cloned()))
            } else {
                None
            };
            let dst = sb.as_mut().unwrap_or(b);
            dst.smooth(true);
            if mat == "sidewalk" && (need_skirt || has_curb_lift) {
                sidewalk_cap_fn(dst, &poly, &z_fn, poly_cap_z, &paint, max_edge, &near_spans);
            } else {
                cap_poly_with_curbs(dst, &poly, &z_fn, poly_cap_z, &paint, max_edge, &near_spans);
            }
            if k.rim[0] > 0.0 {
                let rim_paint = Paint::new("concrete", k.rim_colour);
                let rim_top = poly_cap_z + k.rim[1];
                let outer = grow(open_ring(poly[0]), k.rim[0]);
                let inner: Vec<_> = poly[0].iter().rev().copied().collect();
                cap_on_ground(dst, &[&outer, &inner], rim_top, &rim_paint);
                dst.smooth(false);
                if k.rim[1] > 0.0 {
                    let outer_open = open_ring(&outer);
                    let inner_open = open_ring(&inner);
                    dst.walls(outer_open, 0.0, &|_| rim_top, &rim_paint);
                    dst.walls(inner_open, poly_cap_z, &|_| rim_top, &rim_paint);
                }
            } else {
                dst.smooth(false);
            }
            if need_skirt || has_curb_lift {
                let bot = -0.04;
                let kerbed = need_skirt && mat == "grass";
                let paint = if kerbed { Paint::new("concrete", VERGE_KERB) } else { paint.clone() };
                if kerbed {
                    let ring = densify_ring(&steady_ring(open_ring(poly[0])), 1.0);
                    let inner = grow(&ring, -VERGE_KERB_M);
                    let n = ring.len();
                    for i in 0..n {
                        let (a, c, ia, ic) = (ring[i], ring[(i + 1) % n], inner[i], inner[(i + 1) % n]);
                        let up = |p: Pt| [p[0], p[1], z_fn(p) + 0.012];
                        if render_kit::plane::signed_area(&[a, c, ic, ia]) >= 0.0 {
                            dst.quad(up(a), up(c), up(ic), up(ia), &paint);
                        } else {
                            dst.quad(up(ia), up(ic), up(c), up(a), &paint);
                        }
                    }
                }
                for ring in &poly {
                    let steady = if kerbed { steady_ring(open_ring(ring)) } else { vec![] };
                    let open = if kerbed { steady.as_slice() } else { open_ring(ring) };
                    let step = wall_step.unwrap_or(1.5).min(max_edge);
                    let dense = if wall_step.is_some() || has_curb_lift {
                        densify_ring(open, step)
                    } else {
                        open.to_vec()
                    };
                    if need_skirt {
                        dst.walls(&dense, bot, &z_fn, &paint);
                    } else {
                        for w in dense.windows(2) {
                            if z_fn(w[0]) > poly_cap_z + 0.02 || z_fn(w[1]) > poly_cap_z + 0.02 {
                                dst.quad([w[0][0], w[0][1], bot], [w[1][0], w[1][1], bot], [w[1][0], w[1][1], z_fn(w[1])], [w[0][0], w[0][1], z_fn(w[0])], &paint);
                            }
                        }
                        if dense.len() >= 2 {
                            let (a, c) = (dense[dense.len() - 1], dense[0]);
                            if a != c && (z_fn(a) > poly_cap_z + 0.02 || z_fn(c) > poly_cap_z + 0.02) {
                                dst.quad([a[0], a[1], bot], [c[0], c[1], bot], [c[0], c[1], z_fn(c)], [a[0], a[1], z_fn(a)], &paint);
                            }
                        }
                    }
                }
            }
            if let Some(sb) = sb {
                for piece in sb.finish() {
                    b.add(piece);
                }
            }
        }
    }
    for w in &map.water {
        if !is_stream_kind(&w.kind) && !stream_like_rings(&w.rings, map, orig_ground) {
            continue;
        }
        let Some(outer) = w.rings.first() else { continue };
        let open = open_ring(outer);
        if open.len() < 3 {
            continue;
        }
        let c = open.iter().fold([0.0, 0.0], |a, p| [a[0] + p[0] / open.len() as f64, a[1] + p[1] / open.len() as f64]);
        if rendered_streams.iter().any(|rs| inside(rs, c)) {
            continue;
        }
        for poly in polygons(&w.rings) {
            draw_stream_poly(b, &poly, lay, orig_ground, map);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use render_kit::Grid;

    #[test]
    fn road_cap_subdivides_over_convex_terrain_hump() {
        let (nx, ny, cell) = (25, 11, 2.0);
        let mut z = vec![0.0f32; nx * ny];
        for j in 0..ny {
            for i in 0..nx {
                let x = -24.0 + i as f64 * cell;
                let hump = (1.0 - (x / 20.0).powi(2)).max(0.0) * 0.15;
                z[j * nx + i] = hump as f32;
            }
        }
        let grid = Grid { x0: -24.0, y0: -10.0, cell, nx, ny, z: z.into() };
        let mut b = Builder::new(Some(grid.clone()));
        let road = vec![[-20.0, -4.0], [20.0, -4.0], [20.0, 4.0], [-20.0, 4.0], [-20.0, -4.0]];
        cap_on_ground(&mut b, &[&road], 0.015, &Paint::new("asphalt", [97, 97, 97]));
        let pieces = b.finish();
        let mesh = &pieces[0].mesh;
        assert!(mesh.positions.len() > 20, "expected subdivided road triangles, got {} verts", mesh.positions.len());
        let mid_max_z = mesh.positions.iter().filter(|p| p[0].abs() < 2.5).map(|p| p[2]).fold(f32::NEG_INFINITY, f32::max);
        assert!(mid_max_z > 0.15, "expected road mesh to rise over terrain crown (>0.15 m), got {mid_max_z}");
    }

    #[test]
    fn pool_renders_above_terrain_and_all_surface_kinds_keep_styles() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap();
        map::defs::init(root);
        let pal = super::super::palette::load().unwrap();
        let lay = Layers::new(&pal).unwrap();
        assert!((lay.step - 0.004).abs() < 1e-6);
        let sq = |x: f64| vec![[x, 0.0], [x + 4.0, 0.0], [x + 4.0, 4.0], [x, 4.0], [x, 0.0]];
        let map = Map {
            surfaces: vec![
                map::schema::Surface { kind: "pool".into(), rings: vec![sq(0.0)], ..Default::default() },
                map::schema::Surface { kind: "wetland".into(), rings: vec![sq(10.0)], ..Default::default() },
                map::schema::Surface { kind: "tree_pit".into(), rings: vec![sq(20.0)], ..Default::default() },
                map::schema::Surface { kind: "concrete".into(), rings: vec![sq(30.0)], colour: vec![190, 175, 160], material: "paving".into(), ..Default::default() },
            ],
            ..Default::default()
        };
        let mut b = Builder::new(None);
        draw(&mut b, &map, &pal, &lay).unwrap();
        let pieces = b.finish();
        let pool_piece = pieces.iter().find(|p| p.material == "water/pool").expect("pool mesh rendered");
        let min_z = pool_piece.mesh.positions.iter().map(|p| p[2]).fold(f32::INFINITY, f32::min);
        assert!(min_z > 0.0, "pool water must sit above terrain z=0, got {min_z}");
        let mulch_piece = pieces.iter().find(|p| p.material == "mulch").expect("tree_pit uses mulch");
        assert_eq!(mulch_piece.mesh.colours[0], pal.surface["tree_pit"]);
        let paving_piece = pieces.iter().find(|p| p.material == "paving").expect("observed material honored");
        let base = pal.surface["concrete"];
        let shown = paving_piece.mesh.colours[0];
        assert_eq!(shown, settle_colour([190, 175, 160], Some(base)));
        for i in 0..3 {
            let (observed, seen, base) = ([190.0, 175.0, 160.0][i], shown[i] as f64, base[i] as f64);
            assert!((seen - base).abs() < (observed - base as f64).abs(), "observed colour settles toward the palette");
        }
        assert_eq!(settle_colour([190, 175, 160], None), [190, 175, 160]);
    }

    #[test]
    fn driveways_stay_flush_and_micro_asphalt_shards_drop() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap();
        map::defs::init(root);
        let pal = super::super::palette::load().unwrap();
        let lay = Layers::new(&pal).unwrap();
        let drv = vec![[0.0, 0.0], [6.0, 0.0], [6.0, 4.0], [0.0, 4.0], [0.0, 0.0]];
        let shard = vec![[10.0, 0.0], [10.5, 0.0], [10.5, 0.5], [10.0, 0.5], [10.0, 0.0]];
        let shard2 = vec![[-20.0, -20.0], [-19.7, -20.0], [-19.7, -19.5], [-20.0, -19.5], [-20.0, -20.0]];
        let road = vec![[-10.0, -10.0], [10.0, -10.0], [10.0, -4.0], [-10.0, -4.0], [-10.0, -10.0]];
        let map = Map {
            surfaces: vec![
                map::schema::Surface { kind: "driveway".into(), lift: 0.15, rings: vec![drv], ..Default::default() },
                map::schema::Surface { kind: "asphalt".into(), rings: vec![shard], source: "hidden: nothing classed around it".into(), ..Default::default() },
                map::schema::Surface { kind: "asphalt".into(), rings: vec![shard2, road], source: "street".into(), ..Default::default() },
            ],
            ..Default::default()
        };
        let mut b = Builder::new(None);
        draw(&mut b, &map, &pal, &lay).unwrap();
        let pieces = b.finish();
        let walk_piece = pieces.iter().find(|p| p.material == "sidewalk").expect("driveway rendered");
        let max_z = walk_piece.mesh.positions.iter().map(|p| p[2]).fold(f32::NEG_INFINITY, f32::max);
        assert!(max_z < 0.14, "driveway should ignore 0.15m lift and stay flush (<0.14 m), got {max_z}");
        let asphalt_pieces: Vec<_> = pieces.iter().filter(|p| p.material == "asphalt").collect();
        assert_eq!(asphalt_pieces.len(), 1, "large road ring must survive even when ring[0] is a shard");
        assert!(asphalt_pieces[0].mesh.positions.iter().all(|p| p[0] > -11.0), "micro shard should be filtered");
    }

    #[test]
    fn sidewalk_joints_follow_a_diagonal_street() {
        let mut b = Builder::new(None);
        let sw = vec![[1.0, 1.0], [4.0, 5.0], [2.4, 6.2], [-0.6, 2.2]];
        sidewalk_cap(&mut b, &[&sw], 0.15, &Paint::new("sidewalk", [150; 3]));
        let pieces = b.finish();
        let mesh = &pieces[0].mesh;
        assert!(!mesh.uvs.is_empty());
        for uv in &mesh.uvs {
            assert!(uv[0].abs() < 1e-5 || (uv[0] - 5.0).abs() < 1e-5);
            assert!(uv[1].abs() < 1e-5 || (uv[1] - 1.6).abs() < 1e-5);
        }
    }

    #[test]
    fn sidewalk_lift_shares_canonical_height_with_contract_and_skirt() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap();
        map::defs::init(root);
        let pal = super::super::palette::load().unwrap();
        let lay = Layers::new(&pal).unwrap();
        let sw = vec![[0.0, 0.0], [6.0, 0.0], [6.0, 2.0], [0.0, 2.0], [0.0, 0.0]];
        let map = Map {
            surfaces: vec![map::schema::Surface { kind: "concrete".into(), lift: 0.15, rings: vec![sw], ..Default::default() }],
            ..Default::default()
        };
        let mut b = Builder::new(None);
        draw(&mut b, &map, &pal, &lay).unwrap();
        let pieces = b.finish();
        let sw_piece = pieces.iter().find(|p| p.material == "sidewalk").expect("sidewalk rendered");
        let max_z = sw_piece.mesh.positions.iter().map(|p| p[2]).fold(f32::NEG_INFINITY, f32::max);
        let min_z = sw_piece.mesh.positions.iter().map(|p| p[2]).fold(f32::INFINITY, f32::min);
        let expected = surface_cap_z("concrete", 0.15) as f32;
        assert!((max_z - expected).abs() < 1e-4, "expected sidewalk top {expected}, got {max_z}");
        assert!(max_z > 0.20, "sidewalk with 0.15m lift must not flatten beneath curbs, got {max_z}");
        assert!(min_z < 0.0, "raised sidewalk must emit grounded vertical skirt, got min_z {min_z}");
    }

    #[test]
    fn broad_water_holds_measured_level_over_uneven_terrain() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let rings = vec![vec![[-18.,-18.],[18.,-18.],[18.,18.],[-18.,18.],[-18.,-18.]]];
        let grid = Grid { x0: -20., y0: -20., cell: 20., nx: 3, ny: 3, z: vec![1.,2.,1.,1.,2.4,1.,0.,1.,0.].into() };
        let map = Map {
            meta: map::schema::Meta { half_size: 20., ..Default::default() },
            surfaces: vec![map::schema::Surface { kind: "water".into(), rings: rings.clone(), ..Default::default() }],
            water: vec![map::land::Water { kind: "water".into(), level: 1.5, level_from: "shore".into(), rings, ..Default::default() }],
            ..Default::default()
        };
        let pieces = super::super::pieces(&map, Some(&grid)).unwrap();
        let surface = pieces.iter().find(|p| p.material == "water").unwrap();
        assert!(surface.mesh.positions.iter().all(|p| p[2] == 1.5));
        assert!(!pieces.iter().any(|p| p.material == "water/stream"));
        assert!(carve_streams(&grid, &map).at([0.,0.]) < 1.5);
    }

    #[test]
    fn steep_hillside_stream_carves_gravel_bed_and_translucent_stream_water() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap();
        map::defs::init(root);
        let (nx, ny, cell) = (21, 21, 2.0);
        let mut z = vec![0.0f32; nx * ny];
        for j in 0..ny {
            let y = -20.0 + j as f64 * cell;
            for i in 0..nx {
                z[j * nx + i] = (0.45 * y) as f32;
            }
        }
        let grid = Grid { x0: -20.0, y0: -20.0, cell, nx, ny, z: z.into() };
        let stream_ring = vec![[-1.2, -16.0], [1.2, -16.0], [1.2, 16.0], [-1.2, 16.0], [-1.2, -16.0]];
        let map = Map {
            meta: map::schema::Meta { half_size: 20.0, ..Default::default() },
            surfaces: vec![map::schema::Surface { kind: "water".into(), rings: vec![stream_ring.clone()], ..Default::default() }],
            water: vec![map::land::Water { kind: "stream".into(), rings: vec![stream_ring], ..Default::default() }],
            ..Default::default()
        };
        let pieces = super::super::pieces(&map, Some(&grid)).unwrap();
        let water = pieces.iter().find(|p| p.material == "water/stream").expect("stream water emitted");
        let bed = pieces.iter().find(|p| p.material == "gravel").expect("gravel streambed emitted");
        let center_w = water.mesh.positions.iter().filter(|p| p[0].abs() < 0.8 && p[1].abs() < 1.0).map(|p| p[2]).fold(f32::NEG_INFINITY, f32::max);
        let center_b = bed.mesh.positions.iter().filter(|p| p[0].abs() < 0.8 && p[1].abs() < 1.0).map(|p| p[2]).fold(f32::INFINITY, f32::min);
        assert!(center_w > center_b + 0.12, "water surface ({center_w}) must sit above recessed streambed ({center_b})");
        assert!(center_b < -0.18, "streambed ({center_b}) must be carved below original DEM z=0");
        assert!(water.mesh.normals.iter().all(|n| n[2] > 0.5), "stream normals must face skyward along slope");
    }

    #[test]
    fn soil_rates_condition_ground_and_bare_earth_albedo() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap();
        map::defs::init(root);
        let pal = super::super::palette::load().unwrap();
        let lay = Layers::new(&pal).unwrap();
        let sq = vec![[-3.0, -3.0], [3.0, -3.0], [3.0, 3.0], [-3.0, 3.0], [-3.0, -3.0]];
        let mut rich_map = Map {
            surfaces: vec![map::schema::Surface { kind: "bare".into(), rings: vec![sq.clone()], ..Default::default() }],
            ..Default::default()
        };
        rich_map.meta.rates.insert("soil_soc".into(), (260.0, "soilgrids".into()));
        rich_map.meta.rates.insert("soil_clay".into(), (420.0, "soilgrids".into()));
        let mut sandy_map = Map {
            surfaces: vec![map::schema::Surface { kind: "bare".into(), rings: vec![sq], ..Default::default() }],
            ..Default::default()
        };
        sandy_map.meta.rates.insert("soil_sand".into(), (720.0, "soilgrids".into()));
        let mut b_rich = Builder::new(None);
        draw(&mut b_rich, &rich_map, &pal, &lay).unwrap();
        let mut b_sandy = Builder::new(None);
        draw(&mut b_sandy, &sandy_map, &pal, &lay).unwrap();
        let c_rich = b_rich.finish().into_iter().find(|p| p.material == "soil").unwrap().mesh.colours[0];
        let c_sandy = b_sandy.finish().into_iter().find(|p| p.material == "soil").unwrap().mesh.colours[0];
        assert!(c_rich[0] < c_sandy[0] && c_rich[2] < c_sandy[2], "high-SOC clay soil ({c_rich:?}) should be darker than sandy soil ({c_sandy:?})");
    }

    #[test]
    fn curbed_lifted_and_unlifted_sidewalks_share_curb_top_datum() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap();
        map::defs::init(root);
        let pal = super::super::palette::load().unwrap();
        let lay = Layers::new(&pal).unwrap();
        let map = Map {
            curbs: vec![map::schema::Curb {
                line: vec![[-10.0, 0.0], [10.0, 0.0]],
                height: 0.14,
                lowered: false,
                inferred: false,
                filled_by: String::new(),
            }],
            surfaces: vec![
                map::schema::Surface {
                    kind: "asphalt".into(),
                    rings: vec![vec![[-10.0, -4.0], [10.0, -4.0], [10.0, 0.0], [-10.0, 0.0]]],
                    ..Default::default()
                },
                map::schema::Surface {
                    kind: "concrete".into(),
                    rings: vec![vec![[-10.0, 0.0], [10.0, 0.0], [10.0, 1.8], [-10.0, 1.8]]],
                    lift: 0.14,
                    ..Default::default()
                },
                map::schema::Surface {
                    kind: "paving".into(),
                    rings: vec![vec![[-4.0, 1.8], [4.0, 1.8], [4.0, 3.0], [-4.0, 3.0]]],
                    lift: 0.0,
                    ..Default::default()
                },
                map::schema::Surface {
                    kind: "grass".into(),
                    rings: vec![vec![[4.0, 1.8], [9.0, 1.8], [9.0, 3.0], [4.0, 3.0]]],
                    lift: 0.14,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let mut b = Builder::new(None);
        draw(&mut b, &map, &pal, &lay).unwrap();
        super::super::kerb::draw(&mut b, &map).unwrap();
        let pieces = b.finish();
        let top_curb = pieces
            .iter()
            .find(|p| p.material == "curb")
            .unwrap()
            .mesh
            .positions
            .iter()
            .map(|p| p[2] as f64)
            .fold(f64::NEG_INFINITY, f64::max);
        assert!((top_curb - curb_top_z(0.14)).abs() < 1e-4);
        for mat in ["sidewalk", "paving", "grass"] {
            let max_z = pieces
                .iter()
                .filter(|p| p.material == mat)
                .flat_map(|p| p.mesh.positions.iter().map(|q| q[2] as f64))
                .fold(f64::NEG_INFINITY, f64::max);
            assert!(
                (max_z - top_curb).abs() <= 0.015,
                "{mat} top ({max_z:.4}) must align with curb top ({top_curb:.4})"
            );
        }
        let road_z = pieces
            .iter()
            .find(|p| p.material == "asphalt")
            .unwrap()
            .mesh
            .positions
            .iter()
            .map(|p| p[2] as f64)
            .fold(f64::NEG_INFINITY, f64::max);
        assert!(road_z < top_curb - 0.10, "carriageway asphalt ({road_z:.4}) must stay below curb ({top_curb:.4})");
    }

    #[test]
    fn aerial_cover_gravel_sliver_along_footpath_is_dropped() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let mut map = Map::default();
        map.meta.half_size = 100.0;
        map.surfaces.push(map::schema::Surface {
            kind: "gravel".into(),
            source: "aerial_cover".into(),
            rings: vec![vec![
                [-70.5, 26.0], [-70.5, 25.5], [-70.0, 25.5], [-70.0, 26.5],
                [-69.25, 27.0], [-69.25, 30.0], [-68.0, 33.5], [-67.5, 41.0],
                [-68.0, 40.75], [-68.5, 34.5], [-69.5, 33.25], [-70.5, 26.0],
            ]],
            ..Default::default()
        });
        let pal = super::super::palette::load().unwrap();
        let lay = super::super::layers::Layers::new(&pal).unwrap();
        let mut b = Builder::new(None);
        draw_with_orig(&mut b, &map, &pal, &lay, None).unwrap();
        let pieces = b.finish();
        assert!(pieces.iter().all(|p| p.material != "gravel"), "narrow aerial_cover gravel sliver must be skipped: {:?}", pieces.iter().map(|p| &p.material).collect::<Vec<_>>());
    }
}
