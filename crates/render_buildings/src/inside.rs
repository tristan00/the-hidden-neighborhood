//! What finishes an interior beyond its floors, walls and flights (interior.rs): the wall bands of
//! each room (a skirting at the floor, a tile band in wet rooms, a crown under the ceiling, a
//! darkening into the floor's corner), its ceiling, sloped under a pitched roof; an attic's rafters
//! and knee walls; interior doors' frames, leaves (standing ajar), knobs, and a mat inside each
//! outer door; stairs' balusters, the guards round their wells, and a stair lift where the building
//! states one; the linings and sill boards of windows seen from inside. Values in
//! defs/render/interior.toml [trim].

use crate::faces::Faces;
use crate::roof::Planes;
use crate::Defs;
use map::gx;
use map::layers::{Interior, Level, Stair};
use map::schema::Building;
use render_kit::plane::{dir, inside, open_ring, polygons, seg_dist, triangulate};
use render_kit::{scale, Builder, Paint, Pt, Rgb};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Trim {
    /// a skirting board: height, depth (m), colour
    skirting: [f64; 2],
    skirting_colour: Rgb,
    /// rooms tiled to `tile_height` (m), in this colour
    tile_rooms: Vec<String>,
    tile_height: f64,
    tile_colour: Rgb,
    /// a crown moulding under the ceiling: height, depth (m)
    crown: [f64; 2],
    /// the darkening into the floor's corner: steps of this height (m), each this share darker
    ao_step: f64,
    ao_shades: Vec<f64>,
    ceiling: Rgb,
    /// the ceiling stands this far (m) under the roof's surface (the roof's build-up)
    pub roof_depth: f64,
    /// rafters: width, depth, spacing (m); a knee wall is this high (m)
    rafter: [f64; 3],
    rafter_colour: Rgb,
    knee: f64,
    /// interior doors: a frame's width and depth past the wall, a leaf's thickness (m), the angle
    /// (degrees) a leaf stands open, the knob's size and height (m), the colours
    frame: [f64; 2],
    leaf: f64,
    ajar_deg: f64,
    knob: [f64; 2],
    door_colour: Rgb,
    knob_colour: Rgb,
    /// a mat inside each outer door: width, depth (m), colour
    mat: [f64; 2],
    mat_colour: Rgb,
    /// balusters: side and greatest gap (m); a guard's height (m)
    baluster: [f64; 2],
    guard_height: f64,
    /// a stair lift's rail: height over the nosings and size (m), colour
    lift: [f64; 2],
    lift_colour: Rgb,
    /// window linings: the casing's width (m), the sill board's depth past the wall and thickness
    /// (m), the outer walls' depth (m) to their inner face
    casing: f64,
    sill: [f64; 2],
    wall_depth: f64,
    /// the casing's depth proud of the wall (m)
    casing_depth: f64,
    /// how far (m) the corner darkening and the tiles stand off the wall (each over the one under)
    ao_depth: f64,
    tile_depth: f64,
    /// a door mat's thickness (m)
    mat_thickness: f64,
    /// samples down a rafter between two rafters' spacing
    rafter_samples: f64,
}

/// one roof patch covering a region in plan: either parametric planes (gable/hip/etc.) or a single
/// planar surface (an LoD2.2 / lidar roof face, or a flat part roof)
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

    /// distance from `p` to this patch and the closest point on/in the patch (so boundary fallback
    /// never extrapolates a sloped roof plane outside its polygon)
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

/// the roof's underside over a point (absolute height), unified across single-volume parametric
/// roofs, multi-part buildings (`bl.parts`), and planar lidar/LoD2.2 roof faces (`bl.roof_faces`)
pub struct Under {
    patches: Vec<RoofPatch>,
    min_eave: f64,
}

fn push_parametric(patches: &mut Vec<RoofPatch>, rings: &[Vec<Pt>], base: f64, eave: f64, ridge: f64, roof: &str, roof_dir: Pt, d: &Defs) {
    let rise = ridge - eave;
    let form = d.roofs.form(roof).filter(|f| f.kind != "flat" && rise > 0.0);
    for poly in polygons(rings) {
        let owned: Vec<Vec<Pt>> = poly.iter().map(|r| r.to_vec()).collect();
        if let Some(form) = form {
            let slopes: Vec<bool> = poly[1..].iter().map(|_| true).collect();
            let planes = Planes::of(roof_dir, form, &poly, &slopes, d.roofs.plane_tolerance);
            let (pts, tris) = triangulate(&poly);
            let mut pieces = vec![];
            for t in tris.chunks(3) {
                planes.pieces([pts[t[0] as usize], pts[t[1] as usize], pts[t[2] as usize]], &mut pieces);
            }
            let top = pieces.iter().flatten().map(|p| planes.share(*p)).fold(f64::NEG_INFINITY, f64::max);
            patches.push(RoofPatch::Planes { rings: owned, planes, eave: base + eave, rise, top: if top > 0.0 { top } else { 1.0 } });
        } else {
            patches.push(RoofPatch::Flat { rings: owned, plane: [base + eave, 0.0, 0.0] });
        }
    }
}

impl Under {
    pub fn of(bl: &Building, d: &Defs) -> Option<Under> {
        let mut patches = vec![];
        let mut min_eave = f64::INFINITY;
        let mut max_top = f64::NEG_INFINITY;
        if !bl.parts.is_empty() {
            for p in &bl.parts {
                push_parametric(&mut patches, &p.rings, p.base, p.eave, p.ridge, &p.roof, p.roof_dir, d);
                min_eave = min_eave.min(p.base + p.eave);
                max_top = max_top.max(p.base + p.ridge.max(p.eave));
            }
        } else if let Some(faces) = Faces::of(&bl.roof_faces, bl.base) {
            for (ring, plane) in faces.planes() {
                for &pt in ring {
                    let z = plane[0] + plane[1] * pt[0] + plane[2] * pt[1];
                    min_eave = min_eave.min(z);
                    max_top = max_top.max(z);
                }
                patches.push(RoofPatch::Flat { rings: vec![ring.to_vec()], plane });
            }
        } else {
            let rise = bl.ridge - bl.eave;
            let _form = d.roofs.form(&bl.roof).filter(|f| f.kind != "flat" && rise > 0.0)?;
            push_parametric(&mut patches, &bl.rings, bl.base, bl.eave, bl.ridge, &bl.roof, bl.roof_dir, d);
            min_eave = bl.base + bl.eave;
            max_top = bl.base + bl.ridge;
        }
        if patches.is_empty() || !min_eave.is_finite() || (max_top - min_eave) < 0.05 && bl.parts.is_empty() && bl.roof_faces.is_empty() {
            return None;
        }
        Some(Under { patches, min_eave })
    }

    /// the roof's surface over p (maximum across overlapping patches; falls back to the closest
    /// boundary point within 0.15 m without extrapolating sloped planes outside their polygon)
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

    /// roof surface height extrapolated to an eave/overhang point `p` (up to 2 m outside the wall
    /// footprint) so gutters and downpipes hug the actual sloped overhang fascia without floating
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

    /// roof underside height (`roof - roof_depth`) over `p`, if `p` lies beneath a roof patch
    pub fn cap(&self, p: Pt, roof_depth: f64) -> Option<f64> {
        self.z(p).map(|r| r - roof_depth)
    }

    /// whether a box centred at `p` with half-extents `(hx, hy)` and top `top_z` fits cleanly
    /// beneath the roof underside at its centre and corners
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

    /// clips a room's 2D rings against every roof patch, returning planar triangles whose roof
    /// underside (`roof - roof_depth`) is at or above `min_z`, each paired with its corner roof
    /// heights (no straddling across part steps or LoD2.2 face seams)
    pub fn clip_rings(&self, rings: &gx::Rings, min_z: f64, roof_depth: f64) -> Vec<([Pt; 3], [f64; 3])> {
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
                        let kept = render_kit::plane::clip(&piece, &|p| patch.eval(p) - roof_depth - min_z);
                        for k in 1..kept.len().saturating_sub(1) {
                            let t = [kept[0], kept[k], kept[k + 1]];
                            let zs = [patch.eval(t[0]) - roof_depth, patch.eval(t[1]) - roof_depth, patch.eval(t[2]) - roof_depth];
                            out.push((t, zs));
                        }
                    }
                }
            }
        }
        out
    }

    /// splits wall segment `a..c` (height `z0..z1`) at roof bends, patch boundaries, and height
    /// crossings so no part rises above the roof underside (`roof - roof_depth`)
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

/// distance `s` in `(0, len)` where ray `a + u*s` crosses segment `p..q`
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

/// the inward unit normal of a ring's edge a->c (the side its points' interior lies on)
pub(crate) fn inward(ring: &[Vec<Pt>], a: Pt, u: Pt) -> Pt {
    let n = [-u[1], u[0]];
    // one unit of the map's last kept decimal along the edge and off it
    let e = map::units::decimal_scale(-map::gx::gd().decimals);
    let probe = [a[0] + u[0] * e + n[0] * e, a[1] + u[1] * e + n[1] * e];
    if inside(ring, probe) {
        n
    } else {
        [-n[0], -n[1]]
    }
}

/// spans along an edge a->c left free for the level's doors on it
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

/// the stretches of [0, len] outside the spans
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

/// every room's bands and ceiling (GAM67)
pub fn rooms(b: &mut Builder, lvl: &Level, z: f64, under: Option<&Under>, wall: Rgb, t: &Trim) {
    let top = z + lvl.height;
    let ceiling = |p: Pt| under.map_or(top, |u| u.z(p).map_or(u.eave() - t.roof_depth, |r| r - t.roof_depth).min(top));
    let ceil_paint = Paint::new("inner_wall", t.ceiling);
    for r in &lvl.rooms {
        let tiled = t.tile_rooms.contains(&r.kind);
        if let Some(u) = under.filter(|u| top > u.eave() - t.roof_depth) {
            for ([p0, p1, p2], [z0, z1, z2]) in u.clip_rings(&r.rings, z, t.roof_depth) {
                b.tri([p0[0], p0[1], z0.min(top)], [p1[0], p1[1], z1.min(top)], [p2[0], p2[1], z2.min(top)], &ceil_paint);
            }
        } else {
            for poly in polygons(&r.rings) {
                b.cap(&poly, &|p| ceiling(p), &ceil_paint);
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
                        for (qa, qb, ta, tb) in spans {
                            let cz = ta.min(tb);
                            if cz <= z {
                                continue;
                            }
                            let left_in = u[0] * n[1] - u[1] * n[0] >= 0.0;
                            // visible-face-only wall band: skips buried back/wall-flush/floor/ceiling faces
                            // (6x fewer tris for 2 mm AO strips, 3x fewer for skirting, tiles, and crown)
                            let band_face = |b: &mut Builder, depth: f64, z0: f64, z1: f64, cap: i8, colour: Rgb, material: &str| {
                                let hi = z1.min(cz);
                                if hi <= z0 {
                                    return;
                                }
                                let fa = [qa[0] + n[0] * depth, qa[1] + n[1] * depth];
                                let fb = [qb[0] + n[0] * depth, qb[1] + n[1] * depth];
                                let paint = Paint::new(material, colour);
                                if left_in {
                                    b.quad([fb[0], fb[1], z0], [fa[0], fa[1], z0], [fa[0], fa[1], hi], [fb[0], fb[1], hi], &paint);
                                    if cap > 0 {
                                        b.quad([qa[0], qa[1], hi], [qb[0], qb[1], hi], [fb[0], fb[1], hi], [fa[0], fa[1], hi], &paint);
                                    } else if cap < 0 {
                                        b.quad([qa[0], qa[1], z0], [fa[0], fa[1], z0], [fb[0], fb[1], z0], [qb[0], qb[1], z0], &paint);
                                    }
                                } else {
                                    b.quad([fa[0], fa[1], z0], [fb[0], fb[1], z0], [fb[0], fb[1], hi], [fa[0], fa[1], hi], &paint);
                                    if cap > 0 {
                                        b.quad([qb[0], qb[1], hi], [qa[0], qa[1], hi], [fa[0], fa[1], hi], [fb[0], fb[1], hi], &paint);
                                    } else if cap < 0 {
                                        b.quad([qb[0], qb[1], z0], [fb[0], fb[1], z0], [fa[0], fa[1], z0], [qa[0], qa[1], z0], &paint);
                                    }
                                }
                            };
                            // the corner's darkening, step by step up from the floor, under the bands
                            for (k, shade) in t.ao_shades.iter().enumerate() {
                                let z0 = z + k as f64 * t.ao_step;
                                band_face(b, t.ao_depth, z0, z0 + t.ao_step, 0, scale(wall, *shade), "inner_wall");
                            }
                            if tiled {
                                band_face(b, t.tile_depth, z, z + t.tile_height, 1, t.tile_colour, "inner_wall/tile");
                            }
                            band_face(b, t.skirting[1], z, z + t.skirting[0], 1, t.skirting_colour, "trim");
                            if cz >= top - f64::EPSILON {
                                band_face(b, t.crown[1], top - t.crown[0], top, -1, t.skirting_colour, "trim");
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Douglas-Peucker simplification of a vertical loft ribbon along a straight horizontal run,
/// collapsing collinear samples along planar roof slopes while preserving every ridge/bend within `tol`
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

/// an attic's rafters under the roof and its knee walls (GAM68)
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
    // rafters run down the slopes, across the ridge's direction, one each `spacing` along it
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
    // knee walls: along each outline edge, inside it where the roof stands `knee` over the floor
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

/// interior doors: frames, leaves standing ajar, knobs (GAM70)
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
        // jambs and head
        b.boxy(at(-dr.width / 2.0 - fw / 2.0), across, thick, fw, z, z + h + fw, &frame);
        b.boxy(at(dr.width / 2.0 + fw / 2.0), across, thick, fw, z, z + h + fw, &frame);
        b.boxy(dr.p, along, dr.width + 2.0 * fw, thick.min(fw * 2.0).max(fw), z + h, z + h + fw, &frame);
        // the leaf, hinged at one jamb, turned open by the ajar angle
        let hinge = at(-dr.width / 2.0);
        let a = t.ajar_deg.to_radians();
        let v = [along[0] * a.cos() + across[0] * a.sin(), along[1] * a.cos() + across[1] * a.sin()];
        let end = [hinge[0] + v[0] * dr.width, hinge[1] + v[1] * dr.width];
        b.bar(hinge, end, t.leaf, z + dr.gap, z + h, &leaf);
        let k = [hinge[0] + v[0] * (dr.width - 2.0 * t.knob[0]), hinge[1] + v[1] * (dr.width - 2.0 * t.knob[0])];
        b.boxy(k, v, t.knob[0], t.leaf + 2.0 * t.knob[0], z + t.knob[1] - t.knob[0] / 2.0, z + t.knob[1] + t.knob[0] / 2.0, &knob);
    }
}

/// a mat inside each outer door of the building's ground storey (GAM70)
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

/// balusters under a flight's handrail, guards round the wells at the level a stair reaches, and a
/// stair lift's rail where the building states one (GAM71)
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
    // guards round the wells opening onto this level, but the side the stair arrives at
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

/// a stair's flights: foot, head, and the heights over them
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

/// window linings and sill boards on the inner face of the outer walls (GAM69)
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
        // attic floor at z = 3.0 only fits near the ridge (y in ~[1.67, 6.33]), not at the eaves y=0 or y=8
        let clipped = under.clip_rings(&vec![ring], 3.0, roof_depth);
        assert!(!clipped.is_empty());
        for (tri, zs) in &clipped {
            for (p, &cap) in tri.iter().zip(zs) {
                assert!(cap >= 3.0 - 1e-5, "clipped floor vertex at {p:?} exceeds roof cap {cap}");
                assert!((cap - (under.z(*p).unwrap() - roof_depth)).abs() < 1e-4);
            }
        }
        // wall across the gable from eave y=0 to eave y=8 (z0=0.5..z1=3.5) stays under roof cap everywhere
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
        // wall eave at y = 0 is 6.0 m; 0.45 m overhang outward at y = -0.45 drops 0.45 m (1:1 slope)
        let overhang_z = under.eave_at([5.0, -0.45]).expect("overhang point within 2 m");
        assert!((overhang_z - 5.55).abs() < 1e-3, "expected sloped overhang at 5.55 m, got {overhang_z}");
    }

    #[test]
    fn under_clips_multipart_and_roof_face_ceilings() {
        init_defs();
        // two-part gabled building with different ridge heights + LoD2.2 sloped face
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
        // level at z = 3.5 should keep only the x in [0, 6] portion (roof 5.0 - 0.25 = 4.75 >= 3.5)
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
        rooms(&mut b, &lvl, 0.0, None, [200, 200, 200], &defs.interior.trim);
        let pieces = b.finish();
        // 2 ceiling tris + 4 walls * (3 AO quads * 2 tris + skirting 4 tris + crown 4 tris) = 58 tris (vs 242 with 6-face boxes)
        let total_tris: usize = pieces.iter().map(|p| p.mesh.triangles()).sum();
        assert_eq!(total_tris, 58);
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
