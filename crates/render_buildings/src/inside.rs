//! What finishes an interior beyond its floors, walls and flights (interior.rs): the wall bands of
//! each room (a skirting at the floor, a tile band in wet rooms, a crown under the ceiling, a
//! darkening into the floor's corner), its ceiling, sloped under a pitched roof; an attic's rafters
//! and knee walls; interior doors' frames, leaves (standing ajar), knobs, and a mat inside each
//! outer door; stairs' balusters, the guards round their wells, and a stair lift where the building
//! states one; the linings and sill boards of windows seen from inside. Values in
//! defs/render/interior.toml [trim].

use crate::roof::Planes;
use crate::Defs;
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
    roof_depth: f64,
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

/// the roof's underside over a point (absolute height), where the building has a pitched roof of
/// its own outline (no mapped parts)
pub struct Under {
    parts: Vec<(Vec<Vec<Pt>>, Planes, f64)>,
    eave: f64,
    rise: f64,
}

impl Under {
    pub fn of(bl: &Building, d: &Defs) -> Option<Under> {
        let rise = bl.ridge - bl.eave;
        let form = d.roofs.form(&bl.roof).filter(|f| f.kind != "flat" && rise > 0.0)?;
        if !bl.parts.is_empty() {
            return None;
        }
        let mut parts = vec![];
        for poly in polygons(&bl.rings) {
            let slopes: Vec<bool> = poly[1..].iter().map(|_| true).collect();
            let planes = Planes::of(bl.roof_dir, form, &poly, &slopes, d.roofs.plane_tolerance);
            // the highest of the roof's corners over the walls and the ridges within: share 1
            let (pts, tris) = triangulate(&poly);
            let mut pieces = vec![];
            for t in tris.chunks(3) {
                planes.pieces([pts[t[0] as usize], pts[t[1] as usize], pts[t[2] as usize]], &mut pieces);
            }
            let top = pieces.iter().flatten().map(|p| planes.share(*p)).fold(f64::NEG_INFINITY, f64::max);
            parts.push((poly.iter().map(|r| r.to_vec()).collect(), planes, if top > 0.0 { top } else { 1.0 }));
        }
        Some(Under { parts, eave: bl.base + bl.eave, rise })
    }

    /// the roof's surface over p, if p is under it
    pub fn z(&self, p: Pt) -> Option<f64> {
        self.parts.iter().find(|(rings, _, _)| inside(rings, p)).map(|(_, pl, top)| self.eave + self.rise * pl.share(p) / top)
    }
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
    let ceiling = |p: Pt| under.and_then(|u| u.z(p)).map_or(top, |r| (r - t.roof_depth).min(top));
    for r in &lvl.rooms {
        let tiled = t.tile_rooms.contains(&r.kind);
        for poly in polygons(&r.rings) {
            b.cap(&poly, &|p| ceiling(p), &Paint::new("inner_wall", t.ceiling));
            for ring in &poly {
                let pts = open_ring(ring);
                for i in 0..pts.len() {
                    let (a, c) = (pts[i], pts[(i + 1) % pts.len()]);
                    let Some((u, len)) = dir(a, c) else { continue };
                    let n = inward(&r.rings, a, u);
                    let off = |s: f64, k: f64| -> Pt { [a[0] + u[0] * s + n[0] * k, a[1] + u[1] * s + n[1] * k] };
                    for (s0, s1) in free(len, door_spans(lvl, a, c, u, t.frame[0] + t.wall_depth)) {
                        let band = |b: &mut Builder, depth: f64, z0: f64, z1: f64, colour: Rgb, material: &str| {
                            b.bar(off(s0, depth / 2.0), off(s1, depth / 2.0), depth, z0, z1, &Paint::new(material, colour));
                        };
                        // the corner's darkening, step by step up from the floor, under the bands
                        for (k, shade) in t.ao_shades.iter().enumerate() {
                            let z0 = z + k as f64 * t.ao_step;
                            band(b, t.ao_depth, z0, z0 + t.ao_step, scale(wall, *shade), "inner_wall");
                        }
                        if tiled {
                            band(b, t.tile_depth, z, z + t.tile_height, t.tile_colour, "inner_wall/tile");
                        }
                        band(b, t.skirting[1], z, z + t.skirting[0], t.skirting_colour, "trim");
                        let cz = ceiling(off((s0 + s1) / 2.0, 0.0));
                        if cz >= top - f64::EPSILON {
                            band(b, t.crown[1], top - t.crown[0], top, t.skirting_colour, "trim");
                        }
                    }
                }
            }
        }
    }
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
                        b.loft(&run, true, &paint);
                    }
                    run.clear();
                }
            }
            c += step;
        }
        if run.len() > 1 {
            b.loft(&run, true, &paint);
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
                b.bar(p(k), p(len - k), rw, z, z + t.knee, &wall);
            }
        }
    }
}

/// interior doors: frames, leaves standing ajar, knobs (GAM70)
pub fn doors(b: &mut Builder, lvl: &Level, z: f64, t: &Trim) {
    let frame = Paint::new("trim", t.skirting_colour);
    let leaf = Paint::new("door", t.door_colour);
    let knob = Paint::new("frame", t.knob_colour);
    let [fw, fd] = t.frame;
    for dr in lvl.doors.iter().filter(|d| d.kind == "door") {
        let across = dr.dir;
        let along = [-across[1], across[0]];
        let thick = lvl.walls.iter().map(|w| w.thickness).fold(0.0, f64::max) + 2.0 * fd;
        let h = if dr.height > 0.0 { dr.height } else { lvl.height };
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
pub fn stairs(b: &mut Builder, bl: &Building, it: &Interior, li: usize, z: f64, rail_h: f64, t: &Trim) {
    let paint = Paint::new("stair", t.skirting_colour);
    let lift = bl.attrs.get("stair_lift").is_some_and(|v| v == "yes");
    for s in it.levels[li].stairs.iter().filter(|s| s.kind != "hatch") {
        for (a, c, z0, z1) in flights(s, z) {
            let Some((u, len)) = dir(a, c) else { continue };
            let side = [-u[1] * s.width / 2.0, u[0] * s.width / 2.0];
            let n = (len / t.baluster[1]).ceil() as usize;
            for k in 0..=n {
                let f = k as f64 / n.max(1) as f64;
                let p = [a[0] + u[0] * len * f + side[0], a[1] + u[1] * len * f + side[1]];
                let zt = z0 + (z1 - z0) * f;
                b.boxy(p, u, t.baluster[0], t.baluster[0], zt, zt + rail_h, &paint);
            }
            if lift {
                let p = |f: f64, zz: f64| -> [f64; 3] { [a[0] + u[0] * len * f - side[0], a[1] + u[1] * len * f - side[1], zz] };
                let (p0, p1) = (p(0.0, z0 + t.lift[0]), p(1.0, z1 + t.lift[0]));
                let up = |q: [f64; 3]| [q[0], q[1], q[2] + t.lift[1]];
                b.loft(&[(p0, up(p0)), (p1, up(p1))], true, &Paint::new("frame", t.lift_colour));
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
                let Some((u, len)) = dir(a, c) else { continue };
                if seg_dist(s.to, a, c) < s.width / 2.0 {
                    continue;
                }
                b.bar(a, c, t.baluster[0] * 2.0, level_z + t.guard_height - t.baluster[0], level_z + t.guard_height, &paint);
                let n = (len / t.baluster[1]).ceil() as usize;
                for k in 0..n {
                    let f = (k as f64 + 0.5) / n as f64;
                    b.boxy([a[0] + u[0] * len * f, a[1] + u[1] * len * f], u, t.baluster[0], t.baluster[0], level_z, level_z + t.guard_height, &paint);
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
pub fn linings(b: &mut Builder, bl: &Building, t: &Trim) {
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
        let depth = t.casing_depth;
        b.boxy(at(-w / 2.0 - t.casing / 2.0, k), u, t.casing, depth, z0, z1 + t.casing, &paint);
        b.boxy(at(w / 2.0 + t.casing / 2.0, k), u, t.casing, depth, z0, z1 + t.casing, &paint);
        b.boxy(at(0.0, k), u, w + 2.0 * t.casing, depth, z1, z1 + t.casing, &paint);
        if o.kind == "window" {
            b.boxy(at(0.0, t.wall_depth + t.sill[0] / 2.0 - depth), u, w + 2.0 * t.casing, t.sill[0], z0 - t.sill[1], z0, &paint);
        }
    }
}
