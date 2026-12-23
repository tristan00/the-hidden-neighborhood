use crate::faces::Faces;
use crate::roof::Planes;
use crate::Defs;
use map::gx;
use map::layers::{Interior, Level, Stair};
use map::schema::Building;
use render_kit::plane::{dir, inside, open_ring, polygons, seg_dist, triangulate};
use render_kit::{scale, Builder, Paint, Pt, Rgb};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Trim {
    skirting: [f64; 2],
    skirting_colour: Rgb,
    tile_rooms: Vec<String>,
    tile_height: f64,
    tile_colour: Rgb,
    crown: [f64; 2],
    ao_step: f64,
    ao_shades: Vec<f64>,
    ceiling: Rgb,
    pub roof_depth: f64,
    rafter: [f64; 3],
    rafter_colour: Rgb,
    knee: f64,
    frame: [f64; 2],
    leaf: f64,
    ajar_deg: f64,
    knob: [f64; 2],
    door_colour: Rgb,
    knob_colour: Rgb,
    mat: [f64; 2],
    mat_colour: Rgb,
    baluster: [f64; 2],
    guard_height: f64,
    lift: [f64; 2],
    lift_colour: Rgb,
    casing: f64,
    sill: [f64; 2],
    wall_depth: f64,
    casing_depth: f64,
    ao_depth: f64,
    tile_depth: f64,
    mat_thickness: f64,
    rafter_samples: f64,
}

enum RoofPatch {
    Planes { rings: Vec<Vec<Pt>>, planes: Planes, eave: f64, rise: f64, top: f64 },
    Flat { rings: Vec<Vec<Pt>>, plane: [f64; 3] },
}

impl RoofPatch {
    fn rings(&self) -> &gx::Rings {
        match self {
            RoofPatch::Planes { rings, .. } | RoofPatch::Flat { rings, .. } => rings,
        }
    }

    fn eval(&self, p: Pt) -> f64 {
        match self {
            RoofPatch::Planes { planes, eave, rise, top, .. } => eave + rise * planes.share(p) / top,
            RoofPatch::Flat { plane, .. } => plane[0] + plane[1] * p[0] + plane[2] * p[1],
        }
    }

    fn slope(&self, p: Pt) -> [f64; 2] {
        match self {
            RoofPatch::Planes { planes, rise, top, .. } => {
                let s = planes.slope(p);
                let k = rise / top;
                [s[0] * k, s[1] * k]
            }
            RoofPatch::Flat { plane, .. } => [plane[1], plane[2]],
        }
    }

    fn closest(&self, p: Pt) -> (f64, Pt) {
        let rings = self.rings();
        if inside(rings, p) {
            return (0.0, p);
        }
        let mut best_d2 = f64::INFINITY;
        let mut best_q = p;
        for r in rings {
            let pts = open_ring(r);
            for i in 0..pts.len() {
                let (a, c) = (pts[i], pts[(i + 1) % pts.len()]);
                let (dx, dy) = (c[0] - a[0], c[1] - a[1]);
                let l2 = dx * dx + dy * dy;
                let t = if l2 > 0.0 { (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
                let q = [a[0] + dx * t, a[1] + dy * t];
                let d2 = (p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2);
                if d2 < best_d2 {
                    best_d2 = d2;
                    best_q = q;
                }
            }
        }
        (best_d2.sqrt(), best_q)
    }
}

pub struct Under {
    patches: Vec<RoofPatch>,
    min_eave: f64,
}

#[allow(clippy::too_many_arguments)]
fn push_parametric(
    patches: &mut Vec<RoofPatch>,
    base_rings: &[Vec<Pt>],
    exposed_rings: &gx::Rings,
    eave: f64,
    ridge: f64,
    roof: &str,
    roof_dir: Pt,
    d: &Defs,
) {
    let exposed = gx::poly_of(exposed_rings);
    let rise = ridge - eave;
    let form = d.roofs.form(roof).filter(|f| f.kind != "flat" && rise > 0.0);
    for poly in polygons(base_rings) {
        let owned: Vec<Vec<Pt>> = poly.iter().map(|r| r.to_vec()).collect();
        let clipped_rings = gx::rings_of(&gx::clean(gx::inter(&gx::poly_of(&owned), &exposed)));
        if clipped_rings.is_empty() {
            continue;
        }
        if let Some(form) = form {
            let slopes: Vec<bool> = poly[1..].iter().map(|_| true).collect();
            let planes = Planes::of(roof_dir, form, &poly, &slopes, d.roofs.plane_tolerance);
            let (pts, tris) = triangulate(&poly);
            let mut pieces = vec![];
            for t in tris.chunks(3) {
                planes.pieces([pts[t[0] as usize], pts[t[1] as usize], pts[t[2] as usize]], &mut pieces);
            }
            let top = pieces.iter().flatten().map(|p| planes.share(*p)).fold(f64::NEG_INFINITY, f64::max);
            let top = if top > 0.0 { top } else { 1.0 };
            for cpoly in polygons(&clipped_rings) {
                let cowned: Vec<Vec<Pt>> = cpoly.iter().map(|r| r.to_vec()).collect();
                patches.push(RoofPatch::Planes { rings: cowned, planes: planes.clone(), eave, rise, top });
            }
        } else {
            for cpoly in polygons(&clipped_rings) {
                let cowned: Vec<Vec<Pt>> = cpoly.iter().map(|r| r.to_vec()).collect();
                patches.push(RoofPatch::Flat { rings: cowned, plane: [eave, 0.0, 0.0] });
            }
        }
    }
}

impl Under {
    pub fn of(bl: &Building, d: &Defs) -> Option<Under> {
        let mut bodies = crate::resolved_bodies(bl);
        if bl.parts.is_empty() {
            let rise = bl.ridge - bl.eave;
            let has_faces = bl.roof != "flat"
                && rise > 0.0
                && Faces::of(&bl.roof_faces, bl.base, bl.eave, bl.ridge, &bl.rings).is_some();
            if !has_faces && d.roofs.form(&bl.roof).filter(|f| f.kind != "flat" && rise > 0.0).is_none() {
                return None;
            }
        }
        bodies.sort_by(|a, b| b.ridge.max(b.eave).total_cmp(&a.ridge.max(a.eave)));
        let mut patches = vec![];
        let mut min_eave = f64::INFINITY;
        let mut max_top = f64::NEG_INFINITY;
        let mut covered = gx::poly_of(&Vec::new());
        for spec in bodies {
            let spec_poly = gx::poly_of(&spec.rings);
            let exposed = gx::clean(gx::minus(&spec_poly, &covered));
            covered = gx::union_all(&[covered, spec_poly]);
            let exposed_rings = gx::rings_of(&exposed);
            if exposed_rings.is_empty() {
                continue;
            }
            let spec_faces = crate::body_roof_faces(bl, &spec);
            let has_sloped_form = d.roofs.form(spec.roof).is_some_and(|f| f.kind != "flat" && spec.ridge > spec.eave);
            if let Some(faces) = has_sloped_form
                .then(|| Faces::of(&spec_faces, spec.base, spec.eave, spec.ridge, &spec.rings))
                .flatten()
            {
                for (ring, plane) in faces.planes() {
                    let face_rings = vec![ring.to_vec()];
                    let clipped = gx::rings_of(&gx::clean(gx::inter(&gx::poly_of(&face_rings), &exposed)));
                    for cpoly in polygons(&clipped) {
                        for r in &cpoly {
                            for &pt in open_ring(r) {
                                let z = plane[0] + plane[1] * pt[0] + plane[2] * pt[1];
                                min_eave = min_eave.min(z);
                                max_top = max_top.max(z);
                            }
                        }
                        let cowned: Vec<Vec<Pt>> = cpoly.iter().map(|r| r.to_vec()).collect();
                        patches.push(RoofPatch::Flat { rings: cowned, plane });
                    }
                }
            } else {
                push_parametric(&mut patches, &spec.rings, &exposed_rings, spec.eave, spec.ridge, spec.roof, spec.roof_dir, d);
                min_eave = min_eave.min(spec.eave);
                max_top = max_top.max(spec.ridge.max(spec.eave));
            }
        }
        if patches.is_empty() || !min_eave.is_finite() || (max_top - min_eave) < 0.05 && bl.parts.is_empty() && bl.roof_faces.is_empty() {
            return None;
        }
        Some(Under { patches, min_eave })
    }

    pub fn z(&self, p: Pt) -> Option<f64> {
        let mut best: Option<f64> = None;
        for patch in &self.patches {
            let (d, q) = patch.closest(p);
            if d <= 1e-4 {
                let z = patch.eval(q);
                best = Some(best.map_or(z, |b| b.max(z)));
            }
        }
        if best.is_some() {
            return best;
        }
        self.patches
            .iter()
            .map(|patch| (patch.closest(p), patch))
            .filter(|((dist, _), _)| *dist <= 0.15)
            .min_by(|a, b| a.0 .0.total_cmp(&b.0 .0))
            .map(|((_, q), patch)| patch.eval(q))
    }

    pub fn slope_at(&self, p: Pt) -> Option<[f64; 2]> {
        let mut best_inside: Option<(f64, &RoofPatch, Pt)> = None;
        for patch in &self.patches {
            let (d, q) = patch.closest(p);
            if d <= 1e-4 {
                let z = patch.eval(q);
                if best_inside.is_none_or(|(bz, _, _)| z > bz) {
                    best_inside = Some((z, patch, q));
                }
            }
        }
        if let Some((_, patch, q)) = best_inside {
            return Some(patch.slope(q));
        }
        self.patches
            .iter()
            .map(|patch| (patch.closest(p), patch))
            .filter(|((dist, _), _)| *dist <= 0.15)
            .min_by(|a, b| a.0 .0.total_cmp(&b.0 .0))
            .map(|((_, q), patch)| patch.slope(q))
    }

    pub fn eave_at(&self, p: Pt) -> Option<f64> {
        self.patches
            .iter()
            .map(|patch| (patch.closest(p).0, patch))
            .filter(|(dist, _)| *dist <= 2.0)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, patch)| patch.eval(p))
    }

    pub fn eave(&self) -> f64 {
        self.min_eave
    }

    pub fn cap(&self, p: Pt, roof_depth: f64) -> Option<f64> {
        self.z(p).map(|r| r - roof_depth)
    }

    pub fn fits(&self, p: Pt, hx: f64, hy: f64, top_z: f64, roof_depth: f64) -> bool {
        let samples = [
            p,
            [p[0] - hx, p[1] - hy],
            [p[0] + hx, p[1] - hy],
            [p[0] + hx, p[1] + hy],
            [p[0] - hx, p[1] + hy],
        ];
        samples.iter().all(|&q| self.cap(q, roof_depth).is_some_and(|c| c >= top_z))
    }

    pub fn clip_rings(&self, rings: &gx::Rings, min_z: f64, roof_depth: f64) -> Vec<([Pt; 3], [f64; 3])> {
        self.clip_band(rings, roof_depth, min_z, None)
    }

    fn clip_band(&self, rings: &gx::Rings, roof_depth: f64, min_z: f64, clamp_floor: Option<f64>) -> Vec<([Pt; 3], [f64; 3])> {
        let mut rem = gx::poly_of(rings);
        let mut out = vec![];
        for patch in &self.patches {
            let patch_poly = gx::poly_of(patch.rings());
            let overlap = gx::rings_of(&gx::inter(&rem, &patch_poly));
            if overlap.is_empty() {
                continue;
            }
            rem = gx::minus(&rem, &patch_poly);
            for poly in polygons(&overlap) {
                let (pts, tris) = triangulate(&poly);
                for tri in tris.chunks(3) {
                    let raw = [pts[tri[0] as usize], pts[tri[1] as usize], pts[tri[2] as usize]];
                    let mut pieces = vec![];
                    match patch {
                        RoofPatch::Planes { planes, .. } => planes.pieces(raw, &mut pieces),
                        RoofPatch::Flat { .. } => pieces.push(raw),
                    }
                    for piece in pieces {
                        let kept = match clamp_floor {
                            Some(floor_z) => render_kit::plane::clip(&piece, &|p| patch.eval(p) - floor_z),
                            None => render_kit::plane::clip(&piece, &|p| patch.eval(p) - roof_depth - min_z),
                        };
                        for k in 1..kept.len().saturating_sub(1) {
                            let t = [kept[0], kept[k], kept[k + 1]];
                            let val = |p: Pt| match clamp_floor {
                                Some(floor_z) => (patch.eval(p) - roof_depth).max(floor_z),
                                None => patch.eval(p) - roof_depth,
                            };
                            out.push((t, [val(t[0]), val(t[1]), val(t[2])]));
                        }
                    }
                }
            }
        }
        out
    }

    pub fn uncovered_rings(&self, rings: &gx::Rings) -> gx::Rings {
        let mut rem = gx::poly_of(rings);
        for patch in &self.patches {
            rem = gx::minus(&rem, &gx::poly_of(patch.rings()));
        }
        gx::rings_of(&rem)
    }

    pub fn wall_spans(&self, a: Pt, c: Pt, z0: f64, z1: f64, roof_depth: f64) -> Vec<(Pt, Pt, f64, f64)> {
        let Some((u, len)) = dir(a, c) else { return vec![] };
        let mut us = vec![0.0, len];
        let mut bends = vec![];
        for patch in &self.patches {
            if let RoofPatch::Planes { planes, .. } = patch {
                planes.edge(a, c, &mut bends);
            }
            for ring in patch.rings() {
                let pts = open_ring(ring);
                for i in 0..pts.len() {
                    if let Some(s) = seg_cross_s(a, u, len, pts[i], pts[(i + 1) % pts.len()]) {
                        us.push(s);
                    }
                }
            }
        }
        for p in bends {
            let s = (p[0] - a[0]) * u[0] + (p[1] - a[1]) * u[1];
            if s > 0.0 && s < len {
                us.push(s);
            }
        }
        us.sort_by(f64::total_cmp);
        us.dedup_by(|x, y| (*x - *y).abs() <= 1e-4);
        let pt = |s: f64| -> Pt { [a[0] + u[0] * s, a[1] + u[1] * s] };
        let cap_at = |p: Pt| self.z(p).map_or(self.min_eave - roof_depth, |r| r - roof_depth);
        let mut out = vec![];
        for w in us.windows(2) {
            let (s0, s1) = (w[0], w[1]);
            let (r0, r1) = (cap_at(pt(s0)), cap_at(pt(s1)));
            let mut cuts = vec![s0, s1];
            if (r1 - r0).abs() > 1e-6 {
                for target in [z0, z1] {
                    let t = (target - r0) / (r1 - r0);
                    if t > 1e-4 && t < 1.0 - 1e-4 {
                        cuts.push(s0 + (s1 - s0) * t);
                    }
                }
            }
            cuts.sort_by(f64::total_cmp);
            for k in cuts.windows(2) {
                let (pa, pb) = (pt(k[0]), pt(k[1]));
                let (ta, tb) = (cap_at(pa).min(z1), cap_at(pb).min(z1));
                if ta > z0 + 1e-4 || tb > z0 + 1e-4 {
                    out.push((pa, pb, ta.max(z0), tb.max(z0)));
                }
            }
        }
        out
    }
}

fn seg_cross_s(a: Pt, u: Pt, len: f64, p: Pt, q: Pt) -> Option<f64> {
    let v = [q[0] - p[0], q[1] - p[1]];
    let denom = u[0] * v[1] - u[1] * v[0];
    if denom.abs() <= 1e-9 {
        return None;
    }
    let d = [p[0] - a[0], p[1] - a[1]];
    let s = (d[0] * v[1] - d[1] * v[0]) / denom;
    let t = (d[0] * u[1] - d[1] * u[0]) / denom;
    (s > 1e-4 && s < len - 1e-4 && (-1e-6..=1.0 + 1e-6).contains(&t)).then_some(s)
}

pub(crate) fn inward(ring: &[Vec<Pt>], a: Pt, u: Pt) -> Pt {
    let n = [-u[1], u[0]];
    let e = map::units::decimal_scale(-map::gx::gd().decimals);
    let probe = [a[0] + u[0] * e + n[0] * e, a[1] + u[1] * e + n[1] * e];
    if inside(ring, probe) {
        n
    } else {
        [-n[0], -n[1]]
    }
}

fn door_spans(lvl: &Level, a: Pt, c: Pt, u: Pt, reach: f64) -> Vec<(f64, f64)> {
    lvl.doors
        .iter()
        .filter(|dr| seg_dist(dr.p, a, c) <= reach)
        .map(|dr| {
            let s = (dr.p[0] - a[0]) * u[0] + (dr.p[1] - a[1]) * u[1];
            (s - dr.width / 2.0, s + dr.width / 2.0)
        })
        .collect()
}

fn free(len: f64, mut spans: Vec<(f64, f64)>) -> Vec<(f64, f64)> {
    spans.sort_by(|x, y| x.0.total_cmp(&y.0));
    let (mut out, mut from) = (vec![], 0.0);
    for (lo, hi) in spans {
        if lo.max(0.0) > from {
            out.push((from, lo.min(len)));
        }
        from = from.max(hi);
    }
    if len > from {
        out.push((from, len));
    }
    out
}

const LINING_START_M: f64 = 0.02;
const LINING_M: f64 = 0.09;

fn room_paint(paint: &BTreeMap<String, Vec<Rgb>>, room: &map::layers::Room, shell: Rgb) -> Rgb {
    let Some(tones) = paint.get(&room.kind).or_else(|| paint.get("room")).filter(|t| !t.is_empty()) else { return shell };
    let at = room.rings.first().and_then(|r| r.first()).copied().unwrap_or_default();
    let k = ((at[0] * 12.9898 + at[1] * 78.233).sin() * 43758.5453).rem_euclid(1.0);
    tones[((k * tones.len() as f64) as usize).min(tones.len() - 1)]
}

pub fn rooms(b: &mut Builder, bl: &Building, lvl: &Level, z: f64, under: Option<&Under>, shell: Rgb, paint: &BTreeMap<String, Vec<Rgb>>, t: &Trim) {
    let top = z + lvl.height;
    let roof_depth = t.roof_depth.max(0.25);
    let ceiling = |p: Pt| under.map_or(top, |u| u.z(p).map_or(u.eave() - roof_depth, |r| r - roof_depth).min(top));
    let ceil_paint = Paint::new("inner_wall", t.ceiling);
    for r in &lvl.rooms {
        let tiled = t.tile_rooms.contains(&r.kind);
        let wall = room_paint(paint, r, shell);
        if let Some(u) = under.filter(|u| top > u.eave() - roof_depth) {
            for ([p0, p1, p2], [z0, z1, z2]) in u.clip_band(&r.rings, roof_depth, z, Some(z + 0.06)) {
                b.tri([p0[0], p0[1], z0.min(top)], [p2[0], p2[1], z2.min(top)], [p1[0], p1[1], z1.min(top)], &ceil_paint);
            }
            let rem = u.uncovered_rings(&r.rings);
            for poly in polygons(&rem) {
                let (pts, tris) = triangulate(&poly);
                for tri in tris.chunks(3) {
                    let (p0, p1, p2) = (pts[tri[0] as usize], pts[tri[1] as usize], pts[tri[2] as usize]);
                    b.tri([p0[0], p0[1], top], [p2[0], p2[1], top], [p1[0], p1[1], top], &ceil_paint);
                }
            }
        } else {
            for poly in polygons(&r.rings) {
                let (pts, tris) = triangulate(&poly);
                for tri in tris.chunks(3) {
                    let (p0, p1, p2) = (pts[tri[0] as usize], pts[tri[1] as usize], pts[tri[2] as usize]);
                    b.tri([p0[0], p0[1], ceiling(p0)], [p2[0], p2[1], ceiling(p2)], [p1[0], p1[1], ceiling(p1)], &ceil_paint);
                }
            }
        }
        for poly in polygons(&r.rings) {
            for ring in &poly {
                let pts = open_ring(ring);
                for i in 0..pts.len() {
                    let (a, c) = (pts[i], pts[(i + 1) % pts.len()]);
                    let Some((u, len)) = dir(a, c) else { continue };
                    let n = inward(&r.rings, a, u);
                    let off = |s: f64, k: f64| -> Pt { [a[0] + u[0] * s + n[0] * k, a[1] + u[1] * s + n[1] * k] };
                    for (s0, s1) in free(len, door_spans(lvl, a, c, u, t.frame[0] + t.wall_depth)) {
                        let p0 = off(s0, 0.0);
                        let p1 = off(s1, 0.0);
                        let spans: Vec<(Pt, Pt, f64, f64)> = if let Some(u_roof) = under.filter(|u| top > u.eave() - t.roof_depth) {
                            u_roof.wall_spans(p0, p1, z, top, t.roof_depth)
                        } else {
                            vec![(p0, p1, top, top)]
                        };
                        let ext_holes: Vec<(f64, f64, f64, f64)> = if lvl.kind != "attic" {
                            let seg_d = ((p1[0] - p0[0]).powi(2) + (p1[1] - p0[1]).powi(2)).sqrt();
                            let mut holes = vec![];
                            if seg_d > 0.05 {
                                let su = [(p1[0] - p0[0]) / seg_d, (p1[1] - p0[1]) / seg_d];
                                let mut push_open = |cp: Pt, w: f64, oz0: f64, oz1: f64| {
                                    let rel = [cp[0] - p0[0], cp[1] - p0[1]];
                                    let along = rel[0] * su[0] + rel[1] * su[1];
                                    let perp = (rel[0] * -su[1] + rel[1] * su[0]).abs();
                                    let hw = w * 0.5 + 0.08;
                                    if perp <= 0.55 && along + hw > 0.0 && along - hw < seg_d && oz1 > z && oz0 < top {
                                        holes.push(((along - hw).max(0.0), (along + hw).min(seg_d), oz0.max(z), oz1.min(top)));
                                    }
                                };
                                for dr in &bl.doors {
                                    push_open(dr.p, dr.width, bl.base, bl.base + dr.height);
                                }
                                if let Some(oring) = bl.rings.first().filter(|r| r.len() >= 3) {
                                    for o in bl.openings.iter().filter(|o| o.part.is_none() && o.ring == 0) {
                                        if let (Some(&oa), Some(&ob)) = (oring.get(o.edge), oring.get((o.edge + 1) % oring.len())) {
                                            let ol = ((ob[0] - oa[0]).powi(2) + (ob[1] - oa[1]).powi(2)).sqrt();
                                            if ol > 1e-4 {
                                                let op = [oa[0] + (ob[0] - oa[0]) * o.along / ol, oa[1] + (ob[1] - oa[1]) * o.along / ol];
                                                push_open(op, o.width, bl.base + o.sill, bl.base + o.sill + o.height);
                                            }
                                        }
                                    }
                                }
                            }
                            holes
                        } else {
                            vec![]
                        };
                        for (qa, qb, ta, tb) in spans {
                            let cz = ta.min(tb);
                            if cz <= z {
                                continue;
                            }
                            let left_in = u[0] * n[1] - u[1] * n[0] >= 0.0;
                            let band_at = |b: &mut Builder, pa: Pt, pb: Pt, depth: f64, z0: f64, z1: f64, cap: i8, colour: Rgb, material: &str| {
                                let hi = z1.min(cz);
                                if hi <= z0 {
                                    return;
                                }
                                let fa = [pa[0] + n[0] * depth, pa[1] + n[1] * depth];
                                let fb = [pb[0] + n[0] * depth, pb[1] + n[1] * depth];
                                let paint = Paint::new(material, colour);
                                if left_in {
                                    b.quad([fb[0], fb[1], z0], [fa[0], fa[1], z0], [fa[0], fa[1], hi], [fb[0], fb[1], hi], &paint);
                                    if cap > 0 {
                                        b.quad([pa[0], pa[1], hi], [pb[0], pb[1], hi], [fb[0], fb[1], hi], [fa[0], fa[1], hi], &paint);
                                    } else if cap < 0 {
                                        b.quad([pa[0], pa[1], z0], [fa[0], fa[1], z0], [fb[0], fb[1], z0], [pb[0], pb[1], z0], &paint);
                                    }
                                } else {
                                    b.quad([fa[0], fa[1], z0], [fb[0], fb[1], z0], [fb[0], fb[1], hi], [fa[0], fa[1], hi], &paint);
                                    if cap > 0 {
                                        b.quad([pb[0], pb[1], hi], [pa[0], pa[1], hi], [fa[0], fa[1], hi], [fb[0], fb[1], hi], &paint);
                                    } else if cap < 0 {
                                        b.quad([pb[0], pb[1], z0], [fb[0], fb[1], z0], [fa[0], fa[1], z0], [pa[0], pa[1], z0], &paint);
                                    }
                                }
                            };
                            let band_face = |b: &mut Builder, depth: f64, z0: f64, z1: f64, cap: i8, colour: Rgb, material: &str| {
                                band_at(b, qa, qb, depth, z0, z1, cap, colour, material);
                            };
                            if lvl.kind != "attic" {
                                let qlen = ((qb[0] - qa[0]).powi(2) + (qb[1] - qa[1]).powi(2)).sqrt();
                                if qlen > 0.02 {
                                    let qsu = [(qb[0] - qa[0]) / qlen, (qb[1] - qa[1]) / qlen];
                                    let base_s = (qa[0] - p0[0]) * qsu[0] + (qa[1] - p0[1]) * qsu[1];
                                    let mut cuts = vec![0.0, qlen];
                                    for &(h0, h1, _, _) in &ext_holes {
                                        let (lh0, lh1) = (h0 - base_s, h1 - base_s);
                                        if lh0 > 0.0 && lh0 < qlen {
                                            cuts.push(lh0);
                                        }
                                        if lh1 > 0.0 && lh1 < qlen {
                                            cuts.push(lh1);
                                        }
                                    }
                                    cuts.sort_by(|x, y| x.total_cmp(y));
                                    cuts.dedup();
                                    let wd = t.ao_depth * 0.4;
                                    for w in cuts.windows(2) {
                                        if w[1] - w[0] <= 0.01 {
                                            continue;
                                        }
                                        let sa = [qa[0] + qsu[0] * w[0], qa[1] + qsu[1] * w[0]];
                                        let sb = [qa[0] + qsu[0] * w[1], qa[1] + qsu[1] * w[1]];
                                        let mid = (w[0] + w[1]) * 0.5 + base_s;
                                        let mut blocked: Vec<(f64, f64)> = ext_holes.iter().filter(|h| h.0 <= mid && h.1 >= mid).map(|h| (h.2, h.3)).collect();
                                        blocked.sort_by(|x, y| x.0.total_cmp(&y.0));
                                        let mut cur_z = z;
                                        let shop_dado = lvl.z < 0.5 && cz > z + 1.4 && matches!(r.kind.as_str(), "shop" | "hall" | "office");
                                        let mut emit_wall_span = |z_lo: f64, z_hi: f64| {
                                            if !shop_dado {
                                                band_at(b, sa, sb, wd, z_lo, z_hi, 0, wall, "inner_wall");
                                                return;
                                            }
                                            let w_hi = (z + 0.96).min(z_hi);
                                            if w_hi > z_lo + 0.01 {
                                                band_at(b, sa, sb, wd, z_lo, w_hi, 0, [176, 144, 106], "inner_wall");
                                            }
                                            let r_lo = z_lo.max(z + 0.96);
                                            let r_hi = z_hi.min(z + 1.03);
                                            if r_hi > r_lo + 0.005 {
                                                band_at(b, sa, sb, wd + 0.015, r_lo, r_hi, 1, [224, 216, 200], "trim");
                                            }
                                            let u_lo = z_lo.max(z + 1.03);
                                            if z_hi > u_lo + 0.01 {
                                                band_at(b, sa, sb, wd, u_lo, z_hi, 0, wall, "inner_wall");
                                            }
                                        };
                                        for (oz0, oz1) in blocked {
                                            if oz0 > cur_z + 0.01 {
                                                emit_wall_span(cur_z, oz0);
                                            }
                                            cur_z = cur_z.max(oz1);
                                        }
                                        if cz > cur_z + 0.01 {
                                            emit_wall_span(cur_z, cz);
                                        }
                                    }
                                }
                            }
                            for (k, shade) in t.ao_shades.iter().enumerate() {
                                let z0 = z + k as f64 * t.ao_step;
                                band_face(b, t.ao_depth, z0, z0 + t.ao_step, 0, scale(wall, *shade), "inner_wall");
                            }
                            if tiled {
                                band_face(b, t.tile_depth, z - 0.008, z + t.tile_height, 1, t.tile_colour, "inner_wall/tile");
                            }
                            band_face(b, t.skirting[1], z - 0.008, z + t.skirting[0], 1, t.skirting_colour, "trim");
                            if cz >= top - f64::EPSILON {
                                band_face(b, t.crown[1], top - t.crown[0], top + 0.008, -1, t.skirting_colour, "trim");
                            }
                        }
                    }
                }
            }
        }
    }
}

fn simplify_loft(pts: &[([f64; 3], [f64; 3])], tol: f64) -> Vec<([f64; 3], [f64; 3])> {
    if pts.len() <= 2 {
        return pts.to_vec();
    }
    let mut keep = vec![false; pts.len()];
    keep[0] = true;
    keep[pts.len() - 1] = true;
    let mut stack = vec![(0usize, pts.len() - 1)];
    while let Some((lo, hi)) = stack.pop() {
        if hi <= lo + 1 {
            continue;
        }
        let (a, b) = (pts[lo].1, pts[hi].1);
        let (dx, dy, dz) = (b[0] - a[0], b[1] - a[1], b[2] - a[2]);
        let l2 = dx * dx + dy * dy;
        let mut best_i = lo;
        let mut best_err = 0.0f64;
        for (i, item) in pts.iter().enumerate().take(hi).skip(lo + 1) {
            let p = item.1;
            let t = if l2 > 1e-12 { ((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l2 } else { 0.0 };
            let ez = (p[2] - (a[2] + dz * t)).abs();
            if ez > best_err {
                best_err = ez;
                best_i = i;
            }
        }
        if best_err > tol {
            keep[best_i] = true;
            stack.push((lo, best_i));
            stack.push((best_i, hi));
        }
    }
    pts.iter().zip(keep).filter_map(|(&p, k)| k.then_some(p)).collect()
}

pub fn attic(b: &mut Builder, bl: &Building, lvl: &Level, z: f64, under: &Under, t: &Trim) {
    let [rw, rd, spacing] = t.rafter;
    let paint = Paint::new("stair", t.rafter_colour);
    let l = (bl.roof_dir[0].hypot(bl.roof_dir[1])).max(f64::EPSILON);
    let along = [bl.roof_dir[0] / l, bl.roof_dir[1] / l];
    let across = [-along[1], along[0]];
    let pts: Vec<Pt> = lvl.outline.iter().flatten().copied().collect();
    if pts.is_empty() {
        return;
    }
    let proj = |p: Pt, v: Pt| p[0] * v[0] + p[1] * v[1];
    let (a0, a1) = pts.iter().map(|p| proj(*p, along)).fold((f64::INFINITY, f64::NEG_INFINITY), |m, v| (m.0.min(v), m.1.max(v)));
    let (c0, c1) = pts.iter().map(|p| proj(*p, across)).fold((f64::INFINITY, f64::NEG_INFINITY), |m, v| (m.0.min(v), m.1.max(v)));
    let step = rw.max(spacing / t.rafter_samples);
    let mut s = a0 + spacing / 2.0;
    while s < a1 {
        let mut run: Vec<([f64; 3], [f64; 3])> = vec![];
        let mut c = c0;
        while c <= c1 {
            let p = [along[0] * s + across[0] * c, along[1] * s + across[1] * c];
            match under.z(p).filter(|r| *r - t.roof_depth > z) {
                Some(r) => run.push(([p[0], p[1], r - t.roof_depth - rd], [p[0], p[1], r - t.roof_depth])),
                None => {
                    if run.len() > 1 {
                        b.loft(&simplify_loft(&run, 1e-3), true, &paint);
                    }
                    run.clear();
                }
            }
            c += step;
        }
        if run.len() > 1 {
            b.loft(&simplify_loft(&run, 1e-3), true, &paint);
        }
        s += spacing;
    }
    let wall = Paint::new("inner_wall", t.ceiling);
    for ring in &lvl.outline {
        let r = open_ring(ring);
        for i in 0..r.len() {
            let (a, c) = (r[i], r[(i + 1) % r.len()]);
            let Some((u, len)) = dir(a, c) else { continue };
            let n = inward(&lvl.outline, a, u);
            let mid = [(a[0] + c[0]) / 2.0, (a[1] + c[1]) / 2.0];
            if under.z(mid).is_some_and(|h| h - t.roof_depth - z >= t.knee) {
                continue;
            }
            let mut k = 0.0;
            let found = loop {
                k += rw;
                let q = [mid[0] + n[0] * k, mid[1] + n[1] * k];
                match under.z(q) {
                    Some(h) if h - t.roof_depth - z >= t.knee => break Some(k),
                    Some(_) if k < len => continue,
                    _ => break None,
                }
            };
            if let Some(k) = found.filter(|k| 2.0 * k < len) {
                let p = |s: f64| -> Pt { [a[0] + u[0] * s + n[0] * k, a[1] + u[1] * s + n[1] * k] };
                for (qa, qb, ta, tb) in under.wall_spans(p(k), p(len - k), z, z + t.knee, t.roof_depth) {
                    let hi = ta.min(tb);
                    if hi > z + 0.05 {
                        b.bar(qa, qb, rw, z, hi, &wall);
                    }
                }
            }
        }
    }
}

pub fn doors(b: &mut Builder, lvl: &Level, z: f64, under: Option<&Under>, t: &Trim) {
    let frame = Paint::new("trim", t.skirting_colour);
    let leaf = Paint::new("door", t.door_colour);
    let knob = Paint::new("frame", t.knob_colour);
    let [fw, fd] = t.frame;
    for dr in lvl.doors.iter().filter(|d| d.kind == "door") {
        let across = dr.dir;
        let along = [-across[1], across[0]];
        let thick = lvl.walls.iter().map(|w| w.thickness).fold(0.0, f64::max) + 2.0 * fd;
        let max_h = under.and_then(|u| u.z(dr.p)).map_or(lvl.height, |r| (r - t.roof_depth - z - fw).max(0.0));
        let h = (if dr.height > 0.0 { dr.height } else { lvl.height }).min(max_h);
        if h <= dr.gap + 0.1 {
            continue;
        }
        let at = |s: f64| -> Pt { [dr.p[0] + along[0] * s, dr.p[1] + along[1] * s] };
        b.boxy(at(-dr.width / 2.0 - fw / 2.0), across, thick, fw, z, z + h + fw, &frame);
        b.boxy(at(dr.width / 2.0 + fw / 2.0), across, thick, fw, z, z + h + fw, &frame);
        b.boxy(dr.p, along, dr.width + 2.0 * fw, thick.min(fw * 2.0).max(fw), z + h, z + h + fw, &frame);
        let hinge = at(-dr.width / 2.0);
        let a = t.ajar_deg.max(65.0).to_radians();
        let v = [along[0] * a.cos() + across[0] * a.sin(), along[1] * a.cos() + across[1] * a.sin()];
        let end = [hinge[0] + v[0] * dr.width, hinge[1] + v[1] * dr.width];
        b.bar(hinge, end, t.leaf, z + dr.gap, z + h, &leaf);
        let k = [hinge[0] + v[0] * (dr.width - 2.0 * t.knob[0]), hinge[1] + v[1] * (dr.width - 2.0 * t.knob[0])];
        b.boxy(k, v, t.knob[0], t.leaf + 2.0 * t.knob[0], z + t.knob[1] - t.knob[0] / 2.0, z + t.knob[1] + t.knob[0] / 2.0, &knob);
    }
}

pub fn mats(b: &mut Builder, bl: &Building, z: f64, t: &Trim) {
    let paint = Paint::new("fabric", t.mat_colour);
    for o in bl.openings.iter().filter(|o| o.kind == "door" && o.part.is_none() && o.sill < t.knob[1]) {
        let Some(ring) = bl.rings.get(o.ring) else { continue };
        let r = open_ring(ring);
        let Some(&a) = r.get(o.edge) else { continue };
        let c = r[(o.edge + 1) % r.len()];
        let Some((u, _)) = dir(a, c) else { continue };
        let n = inward(&bl.rings, a, u);
        let k = t.wall_depth + t.mat[1] / 2.0;
        let p = [a[0] + u[0] * o.along + n[0] * k, a[1] + u[1] * o.along + n[1] * k];
        b.boxy(p, u, t.mat[0].min(o.width), t.mat[1], z + o.sill, z + o.sill + t.mat_thickness, &paint);
    }
}

#[allow(clippy::too_many_arguments)]
pub fn stairs(b: &mut Builder, bl: &Building, it: &Interior, li: usize, z: f64, rail_h: f64, under: Option<&Under>, t: &Trim) {
    let paint = Paint::new("stair", t.skirting_colour);
    let lift = bl.attrs.get("stair_lift").is_some_and(|v| v == "yes");
    let cap = |p: Pt| under.and_then(|u| u.cap(p, t.roof_depth));
    for s in it.levels[li].stairs.iter().filter(|s| s.kind != "hatch") {
        for (a, c, z0, z1) in flights(s, z) {
            let Some((u, len)) = dir(a, c) else { continue };
            let side = [-u[1] * s.width / 2.0, u[0] * s.width / 2.0];
            let n = (len / t.baluster[1]).ceil() as usize;
            for k in 0..=n {
                let f = k as f64 / n.max(1) as f64;
                let p = [a[0] + u[0] * len * f + side[0], a[1] + u[1] * len * f + side[1]];
                let zt = z0 + (z1 - z0) * f;
                let hi = cap(p).map_or(zt + rail_h, |c| (zt + rail_h).min(c));
                if hi > zt + 0.05 {
                    b.boxy(p, u, t.baluster[0], t.baluster[0], zt, hi, &paint);
                }
            }
            if lift {
                let p = |f: f64, zz: f64| -> [f64; 3] { [a[0] + u[0] * len * f - side[0], a[1] + u[1] * len * f - side[1], zz] };
                let (p0, p1) = (p(0.0, z0 + t.lift[0]), p(1.0, z1 + t.lift[0]));
                if cap([p0[0], p0[1]]).is_none_or(|c| p0[2] + t.lift[1] <= c) && cap([p1[0], p1[1]]).is_none_or(|c| p1[2] + t.lift[1] <= c) {
                    let up = |q: [f64; 3]| [q[0], q[1], q[2] + t.lift[1]];
                    b.loft(&[(p0, up(p0)), (p1, up(p1))], true, &Paint::new("frame", t.lift_colour));
                }
            }
        }
    }
    let level_z = z;
    for s in it.levels.iter().flat_map(|l| &l.stairs).filter(|s| s.to_level == li && s.kind != "hatch") {
        let ring = crate::interior::stair_plan(s);
        for r in &ring {
            let pts = open_ring(r);
            for i in 0..pts.len() {
                let (a, c) = (pts[i], pts[(i + 1) % pts.len()]);
                if dir(a, c).is_none() || seg_dist(s.to, a, c) < s.width / 2.0 {
                    continue;
                }
                let spans = match under {
                    Some(u_roof) if level_z + t.guard_height > u_roof.eave() - t.roof_depth => u_roof.wall_spans(a, c, level_z, level_z + t.guard_height, t.roof_depth),
                    _ => vec![(a, c, level_z + t.guard_height, level_z + t.guard_height)],
                };
                for (qa, qb, ta, tb) in spans {
                    let gh = ta.min(tb);
                    if gh < level_z + 0.15 {
                        continue;
                    }
                    b.bar(qa, qb, t.baluster[0] * 2.0, gh - t.baluster[0], gh, &paint);
                    if let Some((qu, qlen)) = dir(qa, qb) {
                        let n = (qlen / t.baluster[1]).ceil() as usize;
                        for k in 0..n {
                            let f = (k as f64 + 0.5) / n as f64;
                            b.boxy([qa[0] + qu[0] * qlen * f, qa[1] + qu[1] * qlen * f], qu, t.baluster[0], t.baluster[0], level_z, gh, &paint);
                        }
                    }
                }
            }
        }
    }
}

fn flights(s: &Stair, z: f64) -> Vec<(Pt, Pt, f64, f64)> {
    let mut path = vec![s.from];
    path.extend(s.via.iter().copied());
    path.push(s.to);
    let total: f64 = path.windows(2).filter_map(|w| dir(w[0], w[1]).map(|x| x.1)).sum();
    let climb = s.rise * s.risers as f64;
    let mut out = vec![];
    let mut done = 0.0;
    for w in path.windows(2) {
        let Some((_, l)) = dir(w[0], w[1]) else { continue };
        let (z0, z1) = (z + climb * done / total, z + climb * (done + l) / total);
        out.push((w[0], w[1], z0, z1));
        done += l;
    }
    out
}

pub fn linings(b: &mut Builder, bl: &Building, under: Option<&Under>, t: &Trim) {
    let paint = Paint::new("trim", t.skirting_colour);
    for o in bl.openings.iter().filter(|o| matches!(o.kind.as_str(), "window" | "shopfront") && o.part.is_none()) {
        let Some(ring) = bl.rings.get(o.ring) else { continue };
        let r = open_ring(ring);
        let Some(&a) = r.get(o.edge) else { continue };
        let c = r[(o.edge + 1) % r.len()];
        let Some((u, _)) = dir(a, c) else { continue };
        let n = inward(&bl.rings, a, u);
        let k = t.wall_depth + t.casing_depth;
        let at = |s: f64, k: f64| -> Pt { [a[0] + u[0] * (o.along + s) + n[0] * k, a[1] + u[1] * (o.along + s) + n[1] * k] };
        let (z0, z1, w) = (bl.base + o.sill, bl.base + o.sill + o.height, o.width);
        if let Some(u_roof) = under {
            if u_roof.cap(at(0.0, k), t.roof_depth).is_some_and(|cap| z1 + t.casing > cap) {
                continue;
            }
        }
        let depth = t.casing_depth;
        b.boxy(at(-w / 2.0 - t.casing / 2.0, k), u, t.casing, depth, z0, z1 + t.casing, &paint);
        b.boxy(at(w / 2.0 + t.casing / 2.0, k), u, t.casing, depth, z0, z1 + t.casing, &paint);
        b.boxy(at(0.0, k), u, w + 2.0 * t.casing, depth, z1, z1 + t.casing, &paint);
        let mid = (t.wall_depth + LINING_START_M) / 2.0;
        let deep = t.wall_depth - LINING_START_M;
        b.boxy(at(-w / 2.0 - LINING_M / 2.0, mid), u, LINING_M, deep, z0, z1, &paint);
        b.boxy(at(w / 2.0 + LINING_M / 2.0, mid), u, LINING_M, deep, z0, z1, &paint);
        b.boxy(at(0.0, mid), u, w + 2.0 * LINING_M, deep, z1, z1 + LINING_M, &paint);
        b.boxy(at(0.0, mid), u, w + 2.0 * LINING_M, deep, z0 - LINING_M, z0, &paint);
        if o.kind == "window" {
            b.boxy(at(0.0, t.wall_depth + t.sill[0] / 2.0 - depth), u, w + 2.0 * t.casing, t.sill[0], z0 - t.sill[1], z0, &paint);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn init_defs() {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| map::defs::init(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")));
    }

    #[test]
    fn under_clips_attic_floor_and_walls_inside_gabled_roof() {
        init_defs();
        let form = crate::forms::RoofForm { kind: "ridge".into(), profile: vec![[0.0, 0.0], [1.0, 1.0]], curve: None, segments: 1, ridge: 0.5, hip_from: 1.0, apex: false };
        let ring = vec![[0.0, 0.0], [10.0, 0.0], [10.0, 8.0], [0.0, 8.0], [0.0, 0.0]];
        let poly = vec![&ring];
        let planes = Planes::of([1.0, 0.0], &form, &poly, &[], 1e-7);
        let under = Under { patches: vec![RoofPatch::Planes { rings: vec![ring.clone()], planes, eave: 2.0, rise: 3.0, top: 1.0 }], min_eave: 2.0 };
        let roof_depth = 0.25;
        let clipped = under.clip_rings(&vec![ring], 3.0, roof_depth);
        assert!(!clipped.is_empty());
        for (tri, zs) in &clipped {
            for (p, &cap) in tri.iter().zip(zs) {
                assert!(cap >= 3.0 - 1e-5, "clipped floor vertex at {p:?} exceeds roof cap {cap}");
                assert!((cap - (under.z(*p).unwrap() - roof_depth)).abs() < 1e-4);
            }
        }
        let spans = under.wall_spans([5.0, 0.0], [5.0, 8.0], 0.5, 3.5, roof_depth);
        assert!(!spans.is_empty());
        for (a, b, ta, tb) in spans {
            assert!(ta <= under.z(a).unwrap() - roof_depth + 1e-5);
            assert!(tb <= under.z(b).unwrap() - roof_depth + 1e-5);
        }
    }

    #[test]
    fn under_eave_at_extrapolates_sloped_overhang_below_wall_eave() {
        init_defs();
        let defs = crate::Defs::load().unwrap();
        let ring = vec![[0.0, 0.0], [10.0, 0.0], [10.0, 6.0], [0.0, 6.0], [0.0, 0.0]];
        let bl = Building { base: 0.0, eave: 6.0, ridge: 9.0, roof: "gabled".into(), roof_dir: [1.0, 0.0], rings: vec![ring], ..Default::default() };
        let under = Under::of(&bl, &defs).expect("gabled roof under");
        let overhang_z = under.eave_at([5.0, -0.45]).expect("overhang point within 2 m");
        assert!((overhang_z - 5.55).abs() < 1e-3, "expected sloped overhang at 5.55 m, got {overhang_z}");
    }

    #[test]
    fn under_clips_multipart_and_roof_face_ceilings() {
        init_defs();
        let r0 = vec![[0.0, 0.0], [6.0, 0.0], [6.0, 6.0], [0.0, 6.0], [0.0, 0.0]];
        let r1 = vec![[6.0, 0.0], [10.0, 0.0], [10.0, 6.0], [6.0, 6.0], [6.0, 0.0]];
        let under = Under {
            patches: vec![
                RoofPatch::Flat { rings: vec![r0], plane: [5.0, 0.0, 0.0] },
                RoofPatch::Flat { rings: vec![r1], plane: [3.0, 0.0, 0.0] },
            ],
            min_eave: 3.0,
        };
        let room = vec![[0.0, 0.0], [10.0, 0.0], [10.0, 6.0], [0.0, 6.0], [0.0, 0.0]];
        let clipped = under.clip_rings(&vec![room], 3.5, 0.25);
        assert!(!clipped.is_empty());
        for (tri, zs) in &clipped {
            for (p, &z) in tri.iter().zip(zs) {
                assert!(p[0] <= 6.0 + 1e-4, "clipped triangle leaked into lower part at {p:?}");
                assert!((z - 4.75).abs() < 1e-4);
            }
        }
    }

    #[test]
    fn rooms_trim_bands_face_inward_without_backfaces() {
        init_defs();
        let defs = crate::Defs::load().unwrap();
        let ring = vec![[0.0, 0.0], [4.0, 0.0], [4.0, 4.0], [0.0, 4.0], [0.0, 0.0]];
        let lvl = Level {
            kind: "storey".into(),
            z: 0.0,
            height: 2.8,
            outline: vec![ring.clone()],
            rooms: vec![map::layers::Room { kind: "living".into(), rings: vec![ring], floor: "wood".into(), unit: Some(0), filled_by: String::new() }],
            walls: vec![],
            doors: vec![],
            stairs: vec![],
            furniture: vec![],
            cavities: vec![],
            filled_by: String::new(),
        };
        let mut b = Builder::new(None);
        let bl = Building::default();
        rooms(&mut b, &bl, &lvl, 0.0, None, [200, 200, 200], &defs.interior.paint, &defs.interior.trim);
        let pieces = b.finish();
        let total_tris: usize = pieces.iter().map(|p| p.mesh.triangles()).sum();
        assert_eq!(total_tris, 42);
        let center = [2.0_f32, 2.0_f32];
        for p in &pieces {
            for i in 0..p.mesh.positions.len() {
                let n = p.mesh.normals[i];
                if n[2].abs() < 0.5 {
                    let to_c = [center[0] - p.mesh.positions[i][0], center[1] - p.mesh.positions[i][1]];
                    assert!(n[0] * to_c[0] + n[1] * to_c[1] > 0.0, "band normal {n:?} at {:?} does not face room center", p.mesh.positions[i]);
                }
            }
        }
    }
}
