//! Turns any `MapData` into merged static geometry: the whole neighbourhood is a handful of
//! vertex-coloured meshes (four layers per 100 m chunk), not thousands of entities. A 600 m map
//! therefore costs on the order of a hundred draw calls. Pure data in, pure data out (no ECS),
//! so it is unit-tested without a window.

use std::collections::BTreeMap;

use bevy::prelude::*;
use sim::map::{
    door_of, kerb_runs, outset, pitched_roof, prop_yaw, AreaKind, Building, BuildingKind, MapData, PropKind, SurfaceKind,
    Vec2 as MapVec2, Way, WayKind,
};
pub use sim::map::vary;
use sim::map::{dist_to_way, ASPHALT_TOP, DECK_SIZE, DECK_TOP, FENCE_TOP_HALF_WIDTH, KERB_HALF_WIDTH, KERB_TOP, PATH_EDGE_EXTRA, PATH_EDGE_TOP, PATH_TOP, PAVEMENT_EXTRA, PAVEMENT_TOP, RAIL_MIN_WIDTH, RAIL_TOP, STEP_HALF_ALONG, STEP_HALF_OUT, STEP_OUT, STEP_TOP};

use crate::geom::{rgb, signed_area, to_bevy, Geo};

/// Drawn heights of the grass layers, back to front: bare ground, park, yard, lawn patch, foreground
/// patch. Millimetre steps keep them from z-fighting (the depth buffer is reversed-Z float) and all lie
/// at or below `sim::map::GRASS_TOP`, the height feet rest at.
const GROUND_Y: f32 = 0.0;
const PARK_Y: f32 = 0.004;
const YARD_Y: f32 = 0.008;
const PATCH_Y: f32 = 0.012;
const FOREGROUND_PATCH_Y: f32 = 0.016;
/// Stone rim round a pond.
const POND_RIM_Y: f32 = 0.015;
const POND_Y: f32 = 0.03;
/// Water decals sit this far above the surface they are on.
const DECAL_LIFT: f32 = 0.004;

/// Side of a culling chunk in metres.
pub const CHUNK: f32 = 100.0;

/// What a layer is drawn with (see `scene.rs`).
#[derive(Default)]
pub struct Layers {
    /// Opaque, lit, vertex-coloured: walls, roofs, kerbs, fences, props. Casts shadows.
    pub solid: Geo,
    /// Flat ground cover (lawns, roads, paths, road markings): receives shadows, casts none.
    pub flat: Geo,
    /// Lit windows, porch lights, shop signs: bright at night, plain glass by day.
    pub lit: Geo,
    /// Lamp bulbs.
    pub glow: Geo,
    /// Ponds: glossy.
    pub water: Geo,
}

pub struct StaticWorld {
    pub ground: Geo,
    pub chunks: BTreeMap<(i32, i32), Layers>,
    /// Streetlamp bulb positions (Bevy coordinates), for the pool of real point lights.
    pub lamps: Vec<Vec3>,
    /// Soft pools of warm light on the ground under lamps, porch lights and windows. One additive
    /// mesh for the whole map (one draw call); faded to nothing by day.
    pub pools: Geo,
}

impl StaticWorld {
    /// Number of mesh entities `scene.rs` will spawn for this world (one draw call each).
    pub fn mesh_count(&self) -> usize {
        1 + usize::from(!self.pools.is_empty())
            + self
            .chunks
            .values()
            .map(|l| [&l.solid, &l.flat, &l.lit, &l.glow, &l.water].iter().filter(|g| !g.is_empty()).count())
            .sum::<usize>()
    }

    pub fn triangles(&self) -> usize {
        self.ground.triangles()
            + self.pools.triangles()
            + self
                .chunks
                .values()
                .map(|l| l.solid.triangles() + l.flat.triangles() + l.lit.triangles() + l.glow.triangles() + l.water.triangles())
                .sum::<usize>()
    }
}

/// Cheap deterministic hash for visual variety only (never touches the sim).
/// A round pool of light on the ground: `alpha` at the centre, nothing at the rim.
fn pool_disc(g: &mut Geo, c: Vec3, r: f32, col: (u8, u8, u8), alpha: f32) {
    let (rr, gg, bb) = (col.0 as f32 / 255.0, col.1 as f32 / 255.0, col.2 as f32 / 255.0);
    let mid = Color::srgba(rr, gg, bb, alpha);
    let soft = Color::srgba(rr, gg, bb, alpha * 0.35);
    let rim = Color::srgba(rr, gg, bb, 0.0);
    const N: usize = 14;
    let at = |k: usize, rad: f32| c + Vec3::new((k as f32 / N as f32 * std::f32::consts::TAU).cos(), 0.0, (k as f32 / N as f32 * std::f32::consts::TAU).sin()) * rad;
    for k in 0..N {
        g.tri_graded([(c, mid), (at(k, r * 0.45), soft), (at(k + 1, r * 0.45), soft)]);
        g.quad_graded(at(k, r * 0.45), soft, at(k + 1, r * 0.45), soft, at(k + 1, r), rim, at(k, r), rim);
    }
}

/// A warm wedge of light spilling from a lit window onto the ground outside it.
fn window_spill(g: &mut Geo, base: Vec3, out: Vec3, along: Vec3, col: (u8, u8, u8), reach: f32, half: f32) {
    let (rr, gg, bb) = (col.0 as f32 / 255.0, col.1 as f32 / 255.0, col.2 as f32 / 255.0);
    let near = Color::srgba(rr, gg, bb, 0.30);
    let far = Color::srgba(rr, gg, bb, 0.0);
    let (a, b) = (base - along * half * 0.6, base + along * half * 0.6);
    let (c, d) = (base + out * reach + along * half, base + out * reach - along * half);
    g.quad_graded(a, near, b, near, c, far, d, far);
}

fn pick<T: Copy>(items: &[T], h: u32) -> T {
    items[(h as usize) % items.len()]
}

fn unit(h: u32) -> f32 {
    (h % 1000) as f32 / 1000.0
}

struct Chunks(BTreeMap<(i32, i32), Layers>);

impl Chunks {
    fn at(&mut self, p: MapVec2) -> &mut Layers {
        let key = ((p.x / CHUNK).floor() as i32, (p.y / CHUNK).floor() as i32);
        self.0.entry(key).or_default()
    }
}

fn centroid(poly: &[MapVec2]) -> MapVec2 {
    let n = poly.len() as f32;
    MapVec2::new(poly.iter().map(|p| p.x).sum::<f32>() / n, poly.iter().map(|p| p.y).sum::<f32>() / n)
}

/// Whether a decal (puddle, patch) drawn over `pts` lies wholly on one kind of surface at one height,
/// so it neither floats over a lower surface nor sinks into a higher one.
fn decal_height(map: &MapData, pts: &[MapVec2]) -> Option<f32> {
    let h = map.surface_height(pts[0]);
    pts.iter().all(|p| (map.surface_height(*p) - h).abs() < 1e-4).then_some(h)
}

fn lerp2(a: MapVec2, b: MapVec2, t: f32) -> MapVec2 {
    MapVec2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t)
}

fn wall_palette(kind: BuildingKind) -> &'static [(u8, u8, u8)] {
    match kind {
        BuildingKind::House => &[(168, 96, 80), (206, 184, 150), (140, 160, 138), (150, 160, 178), (214, 170, 96), (178, 128, 104)],
        BuildingKind::Terrace => &[(160, 92, 76), (176, 120, 96), (140, 110, 100), (190, 160, 130)],
        BuildingKind::School => &[(176, 140, 110), (150, 120, 100), (190, 170, 130)],
        BuildingKind::Apartments => &[(150, 118, 106), (176, 168, 156), (120, 130, 150), (160, 134, 108)],
        BuildingKind::Shop => &[(200, 150, 94), (170, 100, 92), (120, 148, 156), (204, 190, 150)],
        BuildingKind::Restaurant => &[(176, 90, 80), (126, 108, 148), (198, 152, 90)],
        BuildingKind::Shed => &[(122, 96, 70), (96, 108, 100), (140, 120, 90)],
        BuildingKind::Garage => &[(150, 148, 142), (130, 120, 112), (170, 160, 140)],
        BuildingKind::Other => &[(150, 144, 138), (126, 128, 140), (170, 150, 130)],
    }
}

/// Height of the parapet drawn round a flat roof, above the roof, and how far outside the wall it stands.
pub const PARAPET_RISE: f32 = 0.35;
pub const PARAPET_OUT: f32 = 0.03;

/// The boxes drawn on top of building `idx` (its index in the map), as Bevy `(centre, size)`, axis aligned: a
/// house's chimney, or a tall flat roof's rooftop unit and vent. The camera keeps out of them too.
pub fn roof_boxes(bd: &Building, idx: usize) -> Vec<(Vec3, Vec3)> {
    let cen = centroid(&bd.footprint);
    let seed = vary(cen.x, cen.y, 17 + idx as u32);
    let h = bd.height;
    match pitched_roof(bd) {
        Some(roof) if bd.kind == BuildingKind::House => {
            let (r0, r1) = roof.ridge_ends();
            let q = lerp2(r0, r1, 0.25 + 0.5 * unit(seed >> 8));
            vec![(to_bevy(q, roof.ridge + 0.3), Vec3::new(0.6, 1.5, 0.6))]
        }
        None if h > 3.5 => vec![
            (to_bevy(cen, h + 0.55), Vec3::new(1.6, 1.1, 1.2)),
            (to_bevy(MapVec2::new(cen.x + 1.4, cen.y - 1.0), h + 0.5), Vec3::new(0.5, 1.0, 0.5)),
        ],
        _ => Vec::new(),
    }
}

fn building(c: &mut Chunks, pools: &mut Geo, bd: &Building, idx: usize, roads: &[Way]) {
    let cen = centroid(&bd.footprint);
    let seed = vary(cen.x, cen.y, 17 + idx as u32);
    let wall = pick(wall_palette(bd.kind), seed);
    let wall_c = rgb(wall.0, wall.1, wall.2);
    let dark = rgb(wall.0 / 2, wall.1 / 2, wall.2 / 2 + 6);
    let poly = &bd.footprint;
    let s = if signed_area(poly) > 0.0 { 1.0 } else { -1.0 };
    let h = bd.height;
    let cb = to_bevy(cen, 0.0);
    let l = c.at(cen);

    // Walls, with a darker plinth.
    l.solid.colour(wall_c);
    l.solid.walls(poly, 0.0, h);
    l.solid.colour(dark);
    l.solid.walls(&outset(poly, 0.04), 0.0, 0.5);

    // Roof.
    let roof_col = pick(&[(86, 70, 72), (110, 62, 54), (70, 76, 88), (96, 92, 84)], seed >> 4);
    let roof_c = rgb(roof_col.0, roof_col.1, roof_col.2);
    if let Some(roof) = pitched_roof(bd) {
        let p = roof.corners;
        let (r0, r1) = roof.ridge_ends();
        let top = |q: MapVec2| to_bevy(q, roof.ridge);
        let eave = |q: MapVec2| to_bevy(q, roof.eave);
        let out = |a: Vec3, b: Vec3, c2: Vec3, d: Vec3| ((a + b + c2 + d) * 0.25 - cb) * Vec3::new(1.0, 0.0, 1.0) + Vec3::Y * 0.6;
        l.solid.colour(roof_c);
        let (a, bq, cq, d) = (eave(p[0]), eave(p[1]), top(r1), top(r0));
        l.solid.quad(a, bq, cq, d, out(a, bq, cq, d));
        let (a, bq, cq, d) = (eave(p[3]), eave(p[2]), top(r1), top(r0));
        l.solid.quad(a, bq, cq, d, out(a, bq, cq, d));
        // Underside of the overhang, so the eaves are not see-through from below.
        l.solid.colour(dark);
        l.solid.quad(eave(p[0]), eave(p[1]), eave(p[2]), eave(p[3]), Vec3::NEG_Y);
        l.solid.colour(wall_c);
        for (e0, e1, r) in [(p[0], p[3], r0), (p[1], p[2], r1)] {
            let (a, bq, cq) = (eave(e0), eave(e1), top(r));
            l.solid.tri(a, bq, cq, (a + bq + cq) / 3.0 - cb);
        }
        // Chimney near one end of the ridge.
        l.solid.colour(rgb(120, 82, 72));
        for (centre, size) in roof_boxes(bd, idx) {
            l.solid.cuboid(centre, size, 0.0);
        }
    } else {
        l.solid.colour(rgb(58, 60, 68));
        l.solid.polygon(poly, h);
        l.solid.colour(dark);
        l.solid.walls(&outset(poly, PARAPET_OUT), h, h + PARAPET_RISE);
        // A rooftop unit and a vent on tall roofs: silhouettes against the night sky.
        l.solid.colour(rgb(120, 124, 130));
        for (centre, size) in roof_boxes(bd, idx) {
            l.solid.cuboid(centre, size, 0.0);
        }
    }

    // The door faces the nearest road (or the longest wall when there is none).
    let n = poly.len();
    let door_edge = door_of(bd, roads).map(|d| d.edge);

    // Windows and doors on every wall.
    let storeys = ((h - 0.6) / 2.9).floor().max(1.0) as i32;
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + 1) % n]);
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let len = (dx * dx + dy * dy).sqrt();
        if len < 2.4 {
            continue;
        }
        let (ux, uy) = (dx / len, dy / len);
        let (ox, oy) = (uy * s, -ux * s);
        let yaw = uy.atan2(ux);
        let at = |d: f32, out: f32| MapVec2::new(a.x + ux * d + ox * out, a.y + uy * d + oy * out);
        let cols = (len / 3.0).floor().max(1.0) as i32;
        let is_door = Some(i) == door_edge;
        for k in 0..cols {
            let d = len * (k as f32 + 0.5) / cols as f32;
            for row in 0..storeys {
                let y = 1.7 + row as f32 * 2.9;
                if y + 0.7 > h - 0.2 {
                    continue;
                }
                if is_door && row == 0 && (d - len * 0.5).abs() < 1.5 {
                    continue;
                }
                let sh = vary(a.x + d, a.y + y, 31 + idx as u32);
                let lit = sh % 100 < 52;
                let p = to_bevy(at(d, 0.03), y);
                let (ww, wh) = (1.1_f32.min(len * 0.6), 1.2);
                let l = c.at(cen);
                if lit {
                    let col = match sh >> 8 & 7 {
                        0 => rgb(150, 190, 255),
                        1 | 2 => rgb(255, 170, 80),
                        _ => rgb(255, 205, 120),
                    };
                    l.lit.colour(col);
                    l.lit.cuboid(p, Vec3::new(ww, wh, 0.08), yaw);
                    if row == 0 {
                        let spill = match sh >> 8 & 7 {
                            0 => (150, 190, 255),
                            _ => (255, 190, 100),
                        };
                        let (out, along) = (Vec3::new(ox, 0.0, -oy), Vec3::new(ux, 0.0, -uy));
                        window_spill(pools, to_bevy(at(d, 0.05), 0.075), out, along, spill, 3.6, ww);
                    }
                    l.solid.colour(rgb(46, 40, 40));
                    let out_p = to_bevy(at(d, 0.075), y);
                    l.solid.cuboid(out_p, Vec3::new(0.06, wh, 0.05), yaw);
                    l.solid.cuboid(out_p, Vec3::new(ww, 0.06, 0.05), yaw);
                } else {
                    l.solid.colour(rgb(52, 64, 90));
                    l.solid.cuboid(p, Vec3::new(ww, wh, 0.08), yaw);
                }
                l.solid.colour(rgb(214, 206, 190));
                l.solid.cuboid(to_bevy(at(d, 0.1), y - wh * 0.5 - 0.04), Vec3::new(ww + 0.3, 0.08, 0.2), yaw);
            }
        }
        if is_door {
            let d = len * 0.5;
            let l = c.at(cen);
            let door = pick(&[(120, 54, 48), (46, 78, 110), (60, 100, 70), (210, 180, 90), (50, 48, 56)], seed >> 6);
            l.solid.colour(rgb(door.0, door.1, door.2));
            l.solid.cuboid(to_bevy(at(d, 0.05), 1.0), Vec3::new(1.0, 2.0, 0.12), yaw);
            l.solid.colour(rgb(176, 170, 160));
            l.solid.cuboid(
                to_bevy(at(d, STEP_OUT), STEP_TOP * 0.5),
                Vec3::new(STEP_HALF_ALONG * 2.0, STEP_TOP, STEP_HALF_OUT * 2.0),
                yaw,
            );
            // Porch light: warm, always on at night.
            l.lit.colour(rgb(255, 196, 110));
            l.lit.cuboid(to_bevy(at(d + 0.95, 0.12), 2.35), Vec3::new(0.2, 0.3, 0.16), yaw);
            pool_disc(pools, to_bevy(at(d + 0.95, 1.2), 0.072), 2.6, (255, 190, 100), 0.5);
            if matches!(bd.kind, BuildingKind::Shop | BuildingKind::Restaurant) {
                let sign = pick(&[(255, 90, 120), (90, 230, 200), (255, 190, 70), (140, 160, 255)], seed >> 3);
                l.lit.colour(rgb(sign.0, sign.1, sign.2));
                l.lit.cuboid(to_bevy(at(d, 0.1), (h - 0.6).min(3.3)), Vec3::new((len * 0.5).min(4.0), 0.55, 0.12), yaw);
            }
            // Shrubs either side of the step.
            for sgn in [-1.0_f32, 1.0] {
                let q = at(d + sgn * 1.5, 0.8);
                l.solid.colour(rgb(48 + (seed % 20) as u8, 98, 58));
                l.solid.blob(to_bevy(q, 0.35), Vec3::new(0.55, 0.42, 0.55), 6);
            }
        }
    }
}

fn sub_segments(a: MapVec2, b: MapVec2, max: f32) -> Vec<(MapVec2, MapVec2)> {
    let len = ((b.x - a.x).powi(2) + (b.y - a.y).powi(2)).sqrt();
    let n = (len / max).ceil().max(1.0) as usize;
    (0..n).map(|i| (lerp2(a, b, i as f32 / n as f32), lerp2(a, b, (i + 1) as f32 / n as f32))).collect()
}

fn road(c: &mut Chunks, map: &MapData, kind: WayKind, way: usize) {
    let w = &map.ways(kind)[way];
    for (si, seg) in w.points.windows(2).enumerate() {
        let (a, b) = (seg[0], seg[1]);
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let len = (dx * dx + dy * dy).sqrt();
        if len < 1e-3 {
            continue;
        }
        let (ux, uy) = (dx / len, dy / len);
        let yaw = dy.atan2(dx);
        for (p, q) in sub_segments(a, b, 40.0) {
            let l = c.at(lerp2(p, q, 0.5));
            l.flat.colour(rgb(150, 148, 144));
            l.flat.strip(&[p, q], w.width + PAVEMENT_EXTRA, PAVEMENT_TOP);
            l.flat.colour(rgb(52, 54, 62));
            l.flat.strip(&[p, q], w.width, ASPHALT_TOP);
            let plen = ((q.x - p.x).powi(2) + (q.y - p.y).powi(2)).sqrt();
            if w.width >= 5.0 {
                l.flat.colour(rgb(206, 192, 120));
                let mut d = 0.0;
                let (pdx, pdy) = ((q.x - p.x) / plen, (q.y - p.y) / plen);
                while d + 1.6 < plen {
                    let m = MapVec2::new(p.x + pdx * (d + 0.8), p.y + pdy * (d + 0.8));
                    // 5 mm of paint: its top is 5 mm above the tarmac.
                    l.flat.cuboid(to_bevy(m, ASPHALT_TOP + 0.0025), Vec3::new(1.6, 0.005, 0.14), yaw);
                    d += 4.0;
                }
            }
        }
        // Kerb stones, left out where another carriageway crosses or joins (sim::map decides where, so the
        // animal's feet agree). Runs are cut into pieces of at most 40 m for culling.
        for (side, s0, s1) in kerb_runs(map, kind, way, si) {
            let pieces = ((s1 - s0) / 40.0).ceil().max(1.0) as usize;
            for k in 0..pieces {
                let (t0, t1) = (s0 + (s1 - s0) * k as f32 / pieces as f32, s0 + (s1 - s0) * (k + 1) as f32 / pieces as f32);
                let mid_s = (t0 + t1) * 0.5;
                let off = side * (w.width * 0.5 + KERB_HALF_WIDTH);
                let m = MapVec2::new(a.x + ux * mid_s - uy * off, a.y + uy * mid_s + ux * off);
                let l = c.at(m);
                l.solid.colour(rgb(176, 172, 164));
                l.solid.cuboid(to_bevy(m, KERB_TOP * 0.5), Vec3::new(t1 - t0, KERB_TOP, KERB_HALF_WIDTH * 2.0), yaw);
            }
        }
    }
    for q in w.points.iter().skip(1).take(w.points.len().saturating_sub(2)) {
        let l = c.at(*q);
        l.flat.colour(rgb(150, 148, 144));
        l.flat.joint(*q, w.width + PAVEMENT_EXTRA, PAVEMENT_TOP);
        l.flat.colour(rgb(52, 54, 62));
        l.flat.joint(*q, w.width, ASPHALT_TOP);
    }
}

fn fence(c: &mut Chunks, pts: &[MapVec2], height: f32) {
    let wood = rgb(142, 108, 76);
    let post = rgb(104, 78, 56);
    for seg in pts.windows(2) {
        let (a, b) = (seg[0], seg[1]);
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let len = (dx * dx + dy * dy).sqrt();
        if len < 1e-3 {
            continue;
        }
        let yaw = dy.atan2(dx);
        for (p, q) in sub_segments(a, b, 25.0) {
            let l = c.at(lerp2(p, q, 0.5));
            let plen = ((q.x - p.x).powi(2) + (q.y - p.y).powi(2)).sqrt();
            let mid = lerp2(p, q, 0.5);
            // Every fence has a continuous cap rail whose top is exactly `height` (what sim::map reports as
            // the fence top); panels and pickets stop a cap's thickness below it.
            const CAP: f32 = 0.04;
            let body = height - CAP;
            if height >= 1.5 {
                l.solid.colour(wood);
                l.solid.cuboid(to_bevy(mid, body * 0.5), Vec3::new(plen, body, 0.06), yaw);
            } else {
                l.solid.colour(post);
                for ry in [0.3, height * 0.8] {
                    l.solid.cuboid(to_bevy(mid, ry), Vec3::new(plen, 0.06, 0.05), yaw);
                }
                l.solid.colour(wood);
                let n = (plen / 0.22).floor().max(1.0) as i32;
                let (ux, uy) = ((q.x - p.x) / plen, (q.y - p.y) / plen);
                for k in 0..n {
                    let m = lerp2(p, MapVec2::new(p.x + ux * plen, p.y + uy * plen), (k as f32 + 0.5) / n as f32);
                    l.solid.cuboid(to_bevy(m, body * 0.5), Vec3::new(0.09, body, 0.04), yaw);
                }
            }
            l.solid.colour(post);
            l.solid.cuboid(to_bevy(mid, height - CAP * 0.5), Vec3::new(plen, CAP, FENCE_TOP_HALF_WIDTH * 2.0), yaw);
            let (ux, uy) = ((q.x - p.x) / plen, (q.y - p.y) / plen);
            let posts = (plen / 2.0).ceil().max(1.0) as i32;
            for k in 0..=posts {
                let m = MapVec2::new(p.x + ux * plen * k as f32 / posts as f32, p.y + uy * plen * k as f32 / posts as f32);
                // Posts end at the underside of the cap, never poking through its top.
                l.solid.cuboid(to_bevy(m, (height - CAP) * 0.5), Vec3::new(0.1, height - CAP, 0.1), 0.0);
            }
        }
    }
}

fn prop(c: &mut Chunks, kind: PropKind, pos: MapVec2, lamps: &mut Vec<Vec3>) {
    let seed = vary(pos.x, pos.y, 5);
    let yaw = prop_yaw(pos);
    let at = |y: f32| to_bevy(pos, y);
    let l = c.at(pos);
    let g = &mut l.solid;
    match kind {
        PropKind::Bin => {
            let col = pick(&[(46, 100, 64), (44, 64, 120), (40, 40, 46), (110, 112, 118)], seed >> 5);
            g.colour(rgb(col.0, col.1, col.2));
            g.cuboid(at(0.48), Vec3::new(0.62, 0.96, 0.7), yaw);
            g.colour(rgb(col.0 / 2, col.1 / 2, col.2 / 2));
            g.cuboid(at(1.0), Vec3::new(0.72, 0.09, 0.8), yaw);
            g.colour(rgb(30, 30, 34));
            g.cuboid(at(0.1), Vec3::new(0.7, 0.2, 0.12), yaw + std::f32::consts::FRAC_PI_2);
        }
        PropKind::Dumpster => {
            let col = pick(&[(40, 84, 66), (52, 70, 120), (90, 54, 50)], seed >> 5);
            g.colour(rgb(col.0, col.1, col.2));
            g.cuboid(at(0.7), Vec3::new(3.0, 1.2, 1.4), yaw);
            g.colour(rgb(col.0 / 2, col.1 / 2, col.2 / 2));
            g.cuboid(at(1.35), Vec3::new(3.1, 0.12, 1.5), yaw);
            g.colour(rgb(24, 24, 28));
            g.cuboid(at(0.12), Vec3::new(2.6, 0.25, 1.2), yaw);
        }
        PropKind::Bench => {
            g.colour(rgb(138, 100, 62));
            g.cuboid(at(0.46), Vec3::new(1.6, 0.08, 0.5), yaw);
            g.cuboid(at(0.78) + Quat::from_rotation_y(yaw) * Vec3::Z * -0.22, Vec3::new(1.6, 0.4, 0.06), yaw);
            g.colour(rgb(40, 42, 48));
            for sx in [-0.7, 0.7] {
                g.cuboid(at(0.23) + Quat::from_rotation_y(yaw) * Vec3::X * sx, Vec3::new(0.06, 0.46, 0.46), yaw);
            }
        }
        PropKind::Tree => {
            let k = 0.85 + unit(seed >> 3) * 0.5;
            g.colour(rgb(96, 68, 50));
            g.lathe(at(0.0), &[(0.3 * k, 0.0), (0.2 * k, 2.6 * k)], 6);
            if seed % 3 == 0 {
                // Conifer.
                let col = rgb(34, 84, 62 + (seed % 20) as u8);
                g.colour(col);
                for (i, r) in [1.9_f32, 1.45, 0.95].into_iter().enumerate() {
                    g.lathe(at((1.3 + i as f32 * 1.35) * k), &[(0.0, 0.0), (r * k, -0.01)], 7);
                    g.lathe(at((1.3 + i as f32 * 1.35) * k), &[(r * k, 0.0), (0.0, 1.9 * k)], 7);
                }
            } else {
                let tint = (seed % 24) as u8;
                g.colour(rgb(48 + tint, 104 + tint / 2, 60));
                g.blob(at(4.0 * k) + Vec3::new(0.0, 0.0, 0.0), Vec3::new(2.1 * k, 1.8 * k, 2.1 * k), 8);
                g.colour(rgb(56 + tint, 118 + tint / 2, 66));
                g.blob(at(5.2 * k) + Vec3::new(0.7, 0.0, 0.3), Vec3::new(1.3 * k, 1.2 * k, 1.3 * k), 7);
            }
        }
        PropKind::Streetlamp => {
            g.colour(rgb(58, 62, 72));
            g.lathe(at(0.0), &[(0.14, 0.0), (0.12, 0.35), (0.07, 0.4), (0.06, 4.5)], 6);
            let q = Quat::from_rotation_y(yaw);
            g.cuboid(at(4.55) + q * Vec3::X * 0.35, Vec3::new(0.85, 0.08, 0.08), yaw);
            g.cuboid(at(4.62) + q * Vec3::X * 0.8, Vec3::new(0.5, 0.1, 0.3), yaw);
            let bulb = at(4.52) + q * Vec3::X * 0.8;
            l.glow.colour(rgb(255, 190, 100));
            l.glow.blob(bulb, Vec3::new(0.2, 0.12, 0.2), 6);
            lamps.push(bulb);
        }
        PropKind::Drain => {
            g.colour(rgb(18, 20, 26));
            g.cuboid(at(0.03), Vec3::new(0.8, 0.02, 0.5), yaw);
            g.colour(rgb(80, 82, 92));
            for k in 0..5 {
                g.cuboid(at(0.042) + Quat::from_rotation_y(yaw) * Vec3::X * (-0.3 + k as f32 * 0.15), Vec3::new(0.03, 0.01, 0.46), yaw);
            }
        }
        PropKind::Compost => {
            g.colour(rgb(70, 50, 34));
            g.cuboid(at(0.4), Vec3::new(1.0, 0.8, 1.0), yaw);
        }
        PropKind::Deck => {
            g.colour(rgb(134, 100, 66));
            g.cuboid(at(0.15), Vec3::new(DECK_SIZE.0, 0.3, DECK_SIZE.1), yaw);
            // Board seams (5 mm proud: the deck top is DECK_TOP), a rail on two sides and a pot plant: a place
            // to sit, and to hide under.
            g.colour(rgb(96, 70, 46));
            let q = Quat::from_rotation_y(yaw);
            for k in -3..=3 {
                g.cuboid(at(DECK_TOP - 0.005) + q * Vec3::X * (k as f32 * 0.5), Vec3::new(0.03, 0.01, DECK_SIZE.1), yaw);
            }
            g.colour(rgb(150, 118, 82));
            g.cuboid(at(0.75) + q * Vec3::Z * 1.45, Vec3::new(3.5, 0.06, 0.06), yaw);
            g.cuboid(at(0.75) + q * Vec3::X * 1.72, Vec3::new(0.06, 0.06, 3.0), yaw);
            for k in 0..4 {
                g.cuboid(at(0.5) + q * (Vec3::Z * 1.45 + Vec3::X * (-1.7 + k as f32 * 1.13)), Vec3::new(0.07, 0.6, 0.07), 0.0);
            }
            g.colour(rgb(168, 84, 60));
            g.lathe(at(0.3) + q * Vec3::new(-1.2, 0.0, -0.8), &[(0.16, 0.0), (0.22, 0.4)], 6);
            g.colour(rgb(50, 110, 56));
            g.blob(at(0.62) + q * Vec3::new(-1.2, 0.0, -0.8), Vec3::new(0.26, 0.22, 0.26), 6);
        }
        PropKind::Hedge => {
            let t = (seed >> 7) as u8 % 24;
            g.colour(rgb(34 + t / 2, 80 + t, 46));
            g.cuboid(at(0.62), Vec3::new(2.0, 1.2, 0.8), yaw);
            // A bumpy leafy top, so it reads as a clipped hedge and not a crate.
            g.colour(rgb(44 + t / 2, 98 + t, 52));
            let q = Quat::from_rotation_y(yaw);
            for k in -2..=2 {
                g.blob(at(1.28) + q * Vec3::X * (k as f32 * 0.42), Vec3::new(0.3, 0.2, 0.42), 5);
            }
        }
    }
}

fn bbox(poly: &[MapVec2]) -> (MapVec2, MapVec2) {
    poly.iter().fold((MapVec2::new(f32::MAX, f32::MAX), MapVec2::new(f32::MIN, f32::MIN)), |(lo, hi), p| {
        (MapVec2::new(lo.x.min(p.x), lo.y.min(p.y)), MapVec2::new(hi.x.max(p.x), hi.y.max(p.y)))
    })
}

fn inside_poly(p: MapVec2, poly: &[MapVec2]) -> bool {
    let mut in_ = false;
    let mut j = poly.len() - 1;
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[j]);
        if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
            in_ = !in_;
        }
        j = i;
    }
    in_
}

/// Soft mottling of the open ground: patches of lusher and drier grass and bare earth, so a lawn
/// is not one flat colour. Skips roads, paths and buildings. Flat layer (no shadows, no cost).
fn lawn_patches(c: &mut Chunks, map: &MapData) {
    let cell = 2.0;
    let (nx, ny) = ((map.width / cell) as i32, (map.height / cell) as i32);
    let ways: Vec<&Way> = map.roads.iter().chain(&map.alleys).chain(&map.paths).collect();
    for gx in 0..nx {
        for gy in 0..ny {
            let h = vary(gx as f32 * 2.0, gy as f32 * 2.0, 601);
            let p = MapVec2::new((gx as f32 + unit(h) * 0.8 + 0.1) * cell, (gy as f32 + unit(h >> 8) * 0.8 + 0.1) * cell);
            if ways.iter().any(|w| dist_to_way(p, w) < w.width * 0.5 + 3.0) || map.buildings.iter().any(|b| inside_poly(p, &b.footprint)) {
                continue;
            }
            let r = 0.8 + unit(h >> 4) * 1.3;
            let col = match h >> 3 & 7 {
                0 => rgb(88, 84, 54),
                1 | 2 => rgb(80, 120, 54),
                3 | 4 => rgb(40, 64, 42),
                _ => rgb(52, 84, 46),
            };
            let pts: Vec<MapVec2> = (0..7)
                .map(|k| {
                    let a = k as f32 / 7.0 * std::f32::consts::TAU + unit(h >> 6) * 6.0;
                    let rr = r * (0.75 + unit(vary(p.x, p.y, 700 + k)) * 0.5);
                    MapVec2::new(p.x + a.cos() * rr, p.y + a.sin() * rr)
                })
                .collect();
            // A patch of lawn lies on lawn only: not over a kerb, fence line, deck or step.
            if !pts.iter().chain([&p]).all(|q| on_ground(map, *q)) {
                continue;
            }
            let g = &mut c.at(p).flat;
            g.colour(col);
            g.polygon(&pts, PATCH_Y);
        }
    }
}

/// Whether `p` is open ground (not paved, kerbed, decked, a step, a fence top or a roof).
fn on_ground(map: &MapData, p: MapVec2) -> bool {
    map.surface_at(p).kind == SurfaceKind::Ground
}

/// One clump of grass blades at `p`.
fn tuft(g: &mut Geo, p: MapVec2, h: u32, tall: f32) {
    let t = (h >> 10) as u8 % 40;
    g.colour(rgb(66 + t, 124 + t, 54));
    let height = (0.16 + unit(h >> 3) * 0.22) * tall;
    for (dx, dz, lean) in [(0.0, 0.0, 0.0), (0.06, 0.03, 0.12), (-0.05, 0.05, -0.12), (0.02, -0.06, 0.08), (-0.04, -0.03, -0.06)] {
        g.taper(to_bevy(p, 0.0) + Vec3::new(dx, 0.0, dz), Vec3::Y + Vec3::new(lean, 0.0, -lean * 0.5), height * (0.8 + dx.abs() * 3.0), 0.024, 0.0, 3);
    }
}

/// Where things stand the grass is longer and weeds, litter and leaves gather: fence lines, tree
/// feet, hedges, bins and decks get a fringe of tufts so nothing sits on bare ground.
fn edge_growth(c: &mut Chunks, map: &MapData) {
    for f in &map.fences {
        for seg in f.points.windows(2) {
            let (a, b) = (seg[0], seg[1]);
            let len = ((b.x - a.x).powi(2) + (b.y - a.y).powi(2)).sqrt();
            if len < 0.5 {
                continue;
            }
            let (ux, uy) = ((b.x - a.x) / len, (b.y - a.y) / len);
            let n = (len / 1.4).ceil() as i32;
            for k in 0..n {
                let h = vary(a.x + k as f32, a.y, 401 + k as u32);
                let d = (k as f32 + unit(h) * 0.8) * len / n as f32;
                let side = if h & 1 == 0 { 0.28 } else { -0.28 };
                let p = MapVec2::new(a.x + ux * d - uy * side, a.y + uy * d + ux * side);
                if on_ground(map, p) {
                    tuft(&mut c.at(p).solid, p, h, 1.5);
                }
            }
        }
    }
    for pr in &map.props {
        let (count, reach, tall) = match pr.kind {
            PropKind::Tree => (7, 1.3, 1.0),
            PropKind::Hedge => (4, 1.1, 1.4),
            PropKind::Bin | PropKind::Compost => (4, 0.7, 1.3),
            PropKind::Dumpster => (5, 1.9, 1.0),
            PropKind::Deck => (6, 2.2, 1.4),
            PropKind::Bench | PropKind::Streetlamp => (3, 0.5, 1.0),
            PropKind::Drain => (0, 0.0, 0.0),
        };
        for k in 0..count {
            let h = vary(pr.pos.x + k as f32, pr.pos.y, 503 + k as u32);
            let a = unit(h) * std::f32::consts::TAU;
            let r = reach * (0.5 + unit(h >> 6) * 0.7);
            let p = MapVec2::new(pr.pos.x + a.cos() * r, pr.pos.y + a.sin() * r);
            // Nothing grows through tarmac and paving.
            let paved = |w: &Way| dist_to_way(p, w) < w.width * 0.5 + if w.width > 3.0 { 2.0 } else { 0.3 };
            if map.is_blocked(p) || !on_ground(map, p) || map.roads.iter().chain(&map.alleys).chain(&map.paths).any(paved) {
                continue;
            }
            let g = &mut c.at(p).solid;
            if pr.kind == PropKind::Tree && k % 3 == 0 {
                g.colour(rgb(150 + (h >> 9) as u8 % 40, 100, 48));
                g.cuboid(to_bevy(p, 0.02), Vec3::new(0.24, 0.03, 0.17), unit(h >> 2) * 6.0);
            } else {
                tuft(g, p, h, tall);
            }
        }
    }
}

/// Grass tufts, wild flowers and leaf litter scattered over yards and parks: what an animal's eye
/// sees at ankle height. Deterministic from position only; purely visual.
fn ground_cover(c: &mut Chunks, map: &MapData) {
    for (ai, a) in map.areas.iter().enumerate() {
        if a.kind == AreaKind::Water || a.polygon.len() < 3 {
            continue;
        }
        let (lo, hi) = bbox(&a.polygon);
        let area = ((hi.x - lo.x) * (hi.y - lo.y)).max(1.0);
        let (per_m2, cap) = if a.kind == AreaKind::Park { (0.45, 900) } else { (1.1, 420) };
        let n = ((area * per_m2) as usize).min(cap);
        for k in 0..n {
            let h1 = vary(lo.x + k as f32 * 3.7, lo.y + ai as f32, 101 + k as u32);
            let h2 = vary(hi.x - k as f32 * 1.3, hi.y + ai as f32 * 0.7, 211 + k as u32);
            let p = MapVec2::new(lo.x + unit(h1) * (hi.x - lo.x), lo.y + unit(h2) * (hi.y - lo.y));
            if !inside_poly(p, &a.polygon) || map.buildings.iter().any(|b| inside_poly(p, &b.footprint)) || !on_ground(map, p) {
                continue;
            }
            let l = c.at(p);
            let t = (h1 >> 10) as u8 % 40;
            let kind = h2 >> 9 & 15;
            let g = &mut l.solid;
            if kind == 0 {
                let col = pick(&[(240, 214, 90), (236, 236, 226), (206, 120, 200), (240, 140, 90)], h1 >> 4);
                g.colour(rgb(60, 110, 50));
                g.taper(to_bevy(p, 0.0), Vec3::Y, 0.28, 0.012, 0.008, 3);
                g.colour(rgb(col.0, col.1, col.2));
                g.blob(to_bevy(p, 0.3), Vec3::splat(0.05), 4);
            } else if kind == 1 {
                g.colour(rgb(150 + t, 104, 50));
                g.cuboid(to_bevy(p, 0.02), Vec3::new(0.22, 0.03, 0.16), unit(h1) * 6.0);
            } else if kind < 7 {
                // Tall clumps: the grass an animal pushes through, well above ankle height.
                tuft(g, p, h2, 2.2);
            } else {
                g.colour(rgb(54 + t, 108 + t, 46));
                let h = 0.14 + unit(h2) * 0.2;
                for (dx, dz, lean) in [(0.0, 0.0, 0.0), (0.07, 0.03, 0.05), (-0.06, 0.05, -0.05)] {
                    g.taper(to_bevy(p, 0.0) + Vec3::new(dx, 0.0, dz), Vec3::Y + Vec3::new(lean, 0.0, 0.0), h, 0.035, 0.0, 3);
                }
            }
        }
    }
}

/// Grass over all the open ground, not only the mapped yards: a jittered grid of tufts and the
/// odd clover or leaf, kept off roads, paths, buildings and water. Purely visual.
fn open_ground_cover(c: &mut Chunks, map: &MapData) {
    let cell = 1.3;
    let (nx, ny) = ((map.width / cell) as i32, (map.height / cell) as i32);
    let ways: Vec<&Way> = map.roads.iter().chain(&map.alleys).chain(&map.paths).collect();
    for gx in 0..nx {
        for gy in 0..ny {
            let h = vary(gx as f32 * 2.0, gy as f32 * 2.0, 911);
            if h & 3 == 0 {
                continue;
            }
            let p = MapVec2::new((gx as f32 + unit(h >> 4)) * cell, (gy as f32 + unit(h >> 12)) * cell);
            if map.is_blocked(p) || !on_ground(map, p) || ways.iter().any(|w| dist_to_way(p, w) < w.width * 0.5 + 1.2) {
                continue;
            }
            let g = &mut c.at(p).solid;
            if h >> 20 & 15 == 0 {
                g.colour(rgb(140 + (h >> 9) as u8 % 50, 98, 46));
                g.cuboid(to_bevy(p, 0.02), Vec3::new(0.22, 0.03, 0.16), unit(h >> 2) * 6.0);
            } else {
                // A three-blade clump, cheaper than `tuft`, a little taller than ankle height.
                let t = (h >> 10) as u8 % 36;
                g.colour(rgb(50 + t, 100 + t, 46));
                let height = 0.2 + unit(h >> 14) * 0.4;
                for (dx, dz, lean) in [(0.0, 0.0, 0.0), (0.07, 0.03, 0.14), (-0.06, 0.04, -0.14)] {
                    g.taper(to_bevy(p, 0.0) + Vec3::new(dx, 0.0, dz), Vec3::Y + Vec3::new(lean, 0.0, -lean * 0.5), height * (0.8 + dx.abs() * 2.0), 0.03, 0.0, 3);
                }
            }
        }
    }
}

/// Shrubs and flower beds along the house fronts and sides, so a wall meets the lawn through
/// planting, not a hard line.
fn foundation_planting(c: &mut Chunks, map: &MapData) {
    for (bi, b) in map.buildings.iter().enumerate() {
        if !matches!(b.kind, BuildingKind::House | BuildingKind::Terrace | BuildingKind::Other | BuildingKind::School) {
            continue;
        }
        let poly = &b.footprint;
        let s = if signed_area(poly) > 0.0 { 1.0 } else { -1.0 };
        let n = poly.len();
        for i in 0..n {
            let (a, e) = (poly[i], poly[(i + 1) % n]);
            let len = ((e.x - a.x).powi(2) + (e.y - a.y).powi(2)).sqrt();
            if len < 5.0 {
                continue;
            }
            let (ux, uy) = ((e.x - a.x) / len, (e.y - a.y) / len);
            let (ox, oy) = (uy * s, -ux * s);
            let count = (len / 2.6) as i32;
            for k in 0..count {
                let d = (k as f32 + 0.5) * len / count as f32;
                let h = vary(a.x + d, a.y, 303 + bi as u32);
                if h % 5 == 0 {
                    continue; // gaps, so it looks planted and not stamped
                }
                let p = MapVec2::new(a.x + ux * d + ox * 0.75, a.y + uy * d + oy * 0.75);
                if !on_ground(map, p) {
                    continue; // not on the door step, the pavement or a deck
                }
                let l = c.at(p);
                let kind = h >> 6 & 7;
                let t = (h >> 12) as u8 % 30;
                if kind < 5 {
                    l.solid.colour(rgb(40 + t, 92 + t, 52));
                    let r = 0.4 + unit(h >> 3) * 0.35;
                    l.solid.blob(to_bevy(p, r * 0.75), Vec3::new(r, r * 0.8, r), 6);
                    if kind == 0 {
                        l.solid.colour(rgb(226, 120, 150));
                        for q in 0..3 {
                            let a2 = q as f32 * 2.1;
                            l.solid.blob(to_bevy(p, r * 1.3) + Vec3::new(a2.cos() * r * 0.5, -0.1, a2.sin() * r * 0.5), Vec3::splat(0.09), 4);
                        }
                    }
                } else {
                    l.solid.colour(rgb(70, 52, 38));
                    l.solid.cuboid(to_bevy(p, 0.12), Vec3::new(1.4, 0.24, 0.6), uy.atan2(ux));
                    l.solid.colour(pick(&[rgb(236, 190, 70), rgb(220, 90, 90), rgb(190, 130, 220)], h >> 9));
                    for q in 0..4 {
                        let o = (q as f32 - 1.5) * 0.3;
                        l.solid.blob(to_bevy(MapVec2::new(p.x + ux * o, p.y + uy * o), 0.3), Vec3::splat(0.1), 4);
                    }
                }
            }
        }
    }
}

/// Build every static thing in the map into merged geometry.
/// A small additive disc (cheaper than `pool_disc`): a patch of light on the ground.
fn glow_disc(g: &mut Geo, c: Vec3, r: f32, col: (u8, u8, u8), alpha: f32) {
    let (rr, gg, bb) = (col.0 as f32 / 255.0, col.1 as f32 / 255.0, col.2 as f32 / 255.0);
    let mid = Color::srgba(rr, gg, bb, alpha);
    let rim = Color::srgba(rr, gg, bb, 0.0);
    const N: usize = 8;
    let at = |k: usize| c + Vec3::new((k as f32 / N as f32 * std::f32::consts::TAU).cos(), 0.0, (k as f32 / N as f32 * std::f32::consts::TAU).sin()) * r;
    for k in 0..N {
        g.tri_graded([(c, mid), (at(k), rim), (at(k + 1), rim)]);
    }
}

/// The ground close to the eye: what an animal actually stands on. Open lawn gets moonlit patches
/// (a paler, bluer grass and a faint cool sheen), road verges and pavements get litter, stones,
/// leaf drifts and kerb drains, wet patches catch the moon as puddles, and every streetlamp
/// gets a bright inner pool on the kerb as well as its wide one. All of it goes into layers that
/// already exist (solid, flat, water, pools), so it costs at most one extra mesh per chunk that
/// had no puddle yet. Deterministic from positions only; never blocks movement.
fn foreground(c: &mut Chunks, pools: &mut Geo, map: &MapData, lamps: &[Vec3]) {
    let ways: Vec<&Way> = map.roads.iter().chain(&map.alleys).chain(&map.paths).collect();
    let open = |p: MapVec2| {
        p.x > 0.5
            && p.y > 0.5
            && p.x < map.width - 0.5
            && p.y < map.height - 0.5
            && !map.is_blocked(p)
            && !map.areas.iter().any(|a| a.kind == AreaKind::Water && inside_poly(p, &a.polygon))
    };

    // Moonlit lawn: pale patches and a cool sheen on open grass, away from roads and paving.
    let cell = 3.0;
    let (nx, ny) = ((map.width / cell) as i32, (map.height / cell) as i32);
    for gx in 0..nx {
        for gy in 0..ny {
            let h = vary(gx as f32 * 3.0, gy as f32 * 3.0, 1301);
            let p = MapVec2::new((gx as f32 + unit(h) * 0.8 + 0.1) * cell, (gy as f32 + unit(h >> 8) * 0.8 + 0.1) * cell);
            if !open(p) || !on_ground(map, p) || ways.iter().any(|w| dist_to_way(p, w) < w.width * 0.5 + 1.0) {
                continue;
            }
            let r = 1.2 + unit(h >> 4) * 1.6;
            if h >> 3 & 3 != 0 {
                let col = match h >> 12 & 3 {
                    0 => rgb(104, 150, 104),
                    1 => rgb(92, 140, 120),
                    _ => rgb(112, 156, 92),
                };
                let pts: Vec<MapVec2> = (0..6)
                    .map(|k| {
                        let a = k as f32 / 6.0 * std::f32::consts::TAU + unit(h >> 6) * 6.0;
                        let rr = r * (0.7 + unit(vary(p.x, p.y, 1400 + k)) * 0.6);
                        MapVec2::new(p.x + a.cos() * rr, p.y + a.sin() * rr)
                    })
                    .collect();
                if pts.iter().all(|q| on_ground(map, *q)) {
                    let g = &mut c.at(p).flat;
                    g.colour(col);
                    g.polygon(&pts, FOREGROUND_PATCH_Y);
                }
            }
            // Clutter on the grass: a fallen branch, stones, a dropped glove or a wet patch.
            let yaw = unit(h >> 2) * 6.28;
            match h >> 24 & 15 {
                0 | 1 => {
                    let l = &mut c.at(p).solid;
                    l.colour(rgb(88, 66, 46));
                    l.taper(to_bevy(p, 0.05), Vec3::new(yaw.cos(), 0.08, yaw.sin()), 0.9 + unit(h >> 9) * 0.8, 0.045, 0.02, 4);
                }
                2 | 3 => {
                    let l = &mut c.at(p).solid;
                    l.colour(rgb(124, 120, 112));
                    for j in 0..3 {
                        let (dx, dz) = (unit(vary(p.x, p.y, 1800 + j)) * 0.5 - 0.25, unit(vary(p.x, p.y, 1810 + j)) * 0.5 - 0.25);
                        l.blob(to_bevy(p, 0.0) + Vec3::new(dx, 0.06, dz), Vec3::new(0.14, 0.09, 0.11), 5);
                    }
                }
                4 => {
                    let col = pick(&[(180, 40, 48), (220, 220, 230), (60, 110, 170), (230, 180, 50)], h >> 14);
                    let l = &mut c.at(p).solid;
                    l.colour(rgb(col.0, col.1, col.2));
                    l.cuboid(to_bevy(p, 0.04), Vec3::new(0.2, 0.05, 0.12), yaw);
                }
                5 => {
                    let pr = 0.6 + unit(h >> 9) * 0.9;
                    let pts: Vec<MapVec2> = (0..8)
                        .map(|j| {
                            let t = j as f32 / 8.0 * std::f32::consts::TAU;
                            let rr = pr * (0.7 + unit(vary(p.x, p.y, 1900 + j)) * 0.5);
                            MapVec2::new(p.x + t.cos() * rr * 1.4, p.y + t.sin() * rr)
                        })
                        .collect();
                    if let Some(y) = decal_height(map, &pts) {
                        let lw = &mut c.at(p).water;
                        lw.colour(rgb(70, 96, 140));
                        lw.polygon(&pts, y + DECAL_LIFT);
                    }
                }
                _ => {}
            }
            if h >> 16 & 1 == 0 {
                glow_disc(pools, to_bevy(p, 0.06), r * 1.0, (120, 160, 200), 0.10 + unit(h >> 20) * 0.12);
            }
        }
    }

    // Verges, kerbs and pavements along every road.
    for (wi, w) in map.roads.iter().chain(&map.alleys).enumerate() {
        let edge = w.width * 0.5;
        for seg in w.points.windows(2) {
            let (a, b) = (seg[0], seg[1]);
            let len = ((b.x - a.x).powi(2) + (b.y - a.y).powi(2)).sqrt();
            if len < 1.0 {
                continue;
            }
            let (ux, uy) = ((b.x - a.x) / len, (b.y - a.y) / len);
            let n = (len / 2.5).floor() as i32;
            for k in 0..n {
                let h = vary(a.x + k as f32 * 2.5, a.y + wi as f32, 1501 + k as u32);
                let along = (k as f32 + unit(h)) * len / n.max(1) as f32;
                let side = if h >> 5 & 1 == 0 { 1.0 } else { -1.0 };
                // Pavement band, then verge beyond it.
                let off = edge + 0.4 + unit(h >> 8) * 3.4;
                let at = |o: f32| MapVec2::new(a.x + ux * along - uy * o * side, a.y + uy * along + ux * o * side);
                let p = at(off);
                if !open(p) {
                    continue;
                }
                let on_pavement = off < edge + 3.4;
                let pb = to_bevy(p, 0.0);
                let yaw = unit(h >> 2) * 6.28;
                match h >> 12 & 15 {
                    0 | 1 => {
                        // Puddle on the tarmac edge or paving: glossy, catches the moon.
                        let pr = 0.7 + unit(h >> 16) * 1.3;
                        let q = if h >> 21 & 1 == 0 { at(edge - 0.9) } else { p };
                        let pts: Vec<MapVec2> = (0..8)
                            .map(|j| {
                                let t = j as f32 / 8.0 * std::f32::consts::TAU;
                                let rr = pr * (0.7 + unit(vary(q.x, q.y, 1600 + j)) * 0.5);
                                MapVec2::new(q.x + t.cos() * rr * 1.4, q.y + t.sin() * rr * 0.8)
                            })
                            .collect();
                        if let Some(y) = decal_height(map, &pts) {
                            let lw = &mut c.at(q).water;
                            lw.colour(rgb(70, 96, 140));
                            lw.polygon(&pts, y + DECAL_LIFT);
                        }
                    }
                    2 | 3 if on_pavement => {
                        // Drink can or crisp packet.
                        let col = pick(&[(180, 40, 48), (200, 200, 210), (60, 110, 170), (210, 170, 50)], h >> 14);
                        let l = c.at(p);
                        l.solid.colour(rgb(col.0, col.1, col.2));
                        if h >> 18 & 1 == 0 {
                            l.solid.cuboid(to_bevy(p, 0.06), Vec3::new(0.07, 0.12, 0.07), yaw);
                        } else {
                            l.solid.cuboid(to_bevy(p, 0.015), Vec3::new(0.16, 0.02, 0.1), yaw);
                        }
                    }
                    4 | 5 => {
                        // Stones and a leaf drift against the kerb.
                        let l = c.at(p);
                        l.solid.colour(rgb(118, 114, 106));
                        for j in 0..3 {
                            let (dx, dz) = (unit(vary(p.x, p.y, 1700 + j)) * 0.4 - 0.2, unit(vary(p.x, p.y, 1710 + j)) * 0.4 - 0.2);
                            l.solid.blob(pb + Vec3::new(dx, 0.05, dz), Vec3::new(0.1, 0.06, 0.08), 5);
                        }
                        l.solid.colour(rgb(150 + (h >> 9) as u8 % 50, 104, 50));
                        for j in 0..4 {
                            let (dx, dz) = (unit(vary(p.x, p.y, 1720 + j)) * 0.7 - 0.35, unit(vary(p.x, p.y, 1730 + j)) * 0.7 - 0.35);
                            l.solid.cuboid(pb + Vec3::new(dx, 0.02, dz), Vec3::new(0.2, 0.03, 0.14), yaw + j as f32);
                        }
                    }
                    6 if on_pavement => {
                        // Kerb drain grating.
                        let l = c.at(p);
                        l.solid.colour(rgb(40, 40, 46));
                        l.solid.cuboid(to_bevy(p, PAVEMENT_TOP + 0.006), Vec3::new(0.5, 0.012, 0.3), uy.atan2(ux));
                    }
                    7..=9 => {
                        // Weeds pushing up through the pavement edge.
                        tuft(&mut c.at(p).solid, p, h, 1.6);
                    }
                    _ => {}
                }
            }
        }
    }

    // The carriageway itself: wet patches, a cool sheen where the moon hits the tarmac, manhole
    // covers and the odd bit of litter, so a road is never one flat dark ribbon.
    for (wi, w) in map.roads.iter().chain(&map.alleys).enumerate() {
        for seg in w.points.windows(2) {
            let (a, b) = (seg[0], seg[1]);
            let len = ((b.x - a.x).powi(2) + (b.y - a.y).powi(2)).sqrt();
            if len < 1.0 {
                continue;
            }
            let (ux, uy) = ((b.x - a.x) / len, (b.y - a.y) / len);
            let n = (len / 3.0).floor() as i32;
            for k in 0..n {
                let h = vary(a.x + k as f32 * 3.0, a.y + wi as f32, 2001 + k as u32);
                let along = (k as f32 + unit(h)) * len / n.max(1) as f32;
                let across = (unit(h >> 8) - 0.5) * (w.width - 0.8);
                let p = MapVec2::new(a.x + ux * along - uy * across, a.y + uy * along + ux * across);
                if map.areas.iter().any(|ar| ar.kind == AreaKind::Water && inside_poly(p, &ar.polygon)) {
                    continue;
                }
                match h >> 16 & 7 {
                    0 | 1 => {
                        let pr = 0.8 + unit(h >> 4) * 1.4;
                        let yaw = uy.atan2(ux);
                        let pts: Vec<MapVec2> = (0..8)
                            .map(|j| {
                                let t = j as f32 / 8.0 * std::f32::consts::TAU;
                                let rr = pr * (0.7 + unit(vary(p.x, p.y, 2100 + j)) * 0.5);
                                let (lx, ly) = (t.cos() * rr * 1.6, t.sin() * rr);
                                MapVec2::new(p.x + lx * yaw.cos() - ly * yaw.sin(), p.y + lx * yaw.sin() + ly * yaw.cos())
                            })
                            .collect();
                        if let Some(y) = decal_height(map, &pts) {
                            let lw = &mut c.at(p).water;
                            lw.colour(rgb(70, 96, 140));
                            lw.polygon(&pts, y + DECAL_LIFT);
                        }
                    }
                    2 => glow_disc(pools, to_bevy(p, 0.07), 1.8 + unit(h >> 4) * 1.6, (120, 150, 215), 0.07),
                    3 => {
                        let l = &mut c.at(p).solid;
                        l.colour(rgb(60, 60, 66));
                        l.cuboid(to_bevy(p, ASPHALT_TOP + 0.005), Vec3::new(0.7, 0.01, 0.7), unit(h >> 2) * 6.28);
                    }
                    _ => {}
                }
            }
        }
    }

    // Each lamp: a hot inner pool over the pavement under it, on top of its wide soft one.
    for &bulb in lamps {
        glow_disc(pools, Vec3::new(bulb.x, 0.075, bulb.z), 3.2, (255, 190, 110), 0.35);
    }
}

pub fn build(map: &MapData) -> StaticWorld {
    build_with(map, true)
}

/// `build`, optionally without the eye-level foreground pass (to measure what it costs).
pub fn build_with(map: &MapData, with_foreground: bool) -> StaticWorld {
    // Surface queries (what the animal stands on, and so what scenery may sit where) need the feature grid.
    let indexed;
    let map = if map.index_ready() {
        map
    } else {
        let mut m = map.clone();
        m.build_index();
        indexed = m;
        &indexed
    };
    let mut chunks = Chunks(BTreeMap::new());
    let mut ground = Geo::default();
    let mut lamps = Vec::new();
    let mut pools = Geo::default();

    let big = 800.0;
    ground.colour(rgb(48, 74, 48));
    ground.polygon(
        &[
            MapVec2::new(-big, -big),
            MapVec2::new(map.width + big, -big),
            MapVec2::new(map.width + big, map.height + big),
            MapVec2::new(-big, map.height + big),
        ],
        GROUND_Y,
    );

    for (i, a) in map.areas.iter().enumerate() {
        let cen = centroid(&a.polygon);
        let l = chunks.at(cen);
        let t = (vary(cen.x, cen.y, i as u32) % 18) as u8;
        match a.kind {
            AreaKind::Park => {
                l.flat.colour(rgb(50 + t / 2, 98 + t, 46));
                l.flat.polygon(&a.polygon, PARK_Y);
            }
            AreaKind::Yard => {
                l.flat.colour(rgb(66 + t, 106 + t, 48));
                l.flat.polygon(&a.polygon, YARD_Y);
            }
            AreaKind::Water => {
                l.flat.colour(rgb(120, 116, 104));
                l.flat.polygon(&outset(&a.polygon, 0.35), POND_RIM_Y);
                l.water.colour(rgb(44, 86, 140));
                l.water.polygon(&a.polygon, POND_Y);
            }
        }
    }
    for w in &map.paths {
        for seg in w.points.windows(2) {
            for (p, q) in sub_segments(seg[0], seg[1], 40.0) {
                let l = chunks.at(lerp2(p, q, 0.5));
                l.flat.colour(rgb(110, 96, 78));
                l.flat.strip(&[p, q], w.width + PATH_EDGE_EXTRA, PATH_EDGE_TOP);
                l.flat.colour(rgb(168, 150, 118));
                l.flat.strip(&[p, q], w.width, PATH_TOP);
            }
        }
        for q in w.points.iter().skip(1).take(w.points.len().saturating_sub(2)) {
            let l = chunks.at(*q);
            l.flat.colour(rgb(168, 150, 118));
            l.flat.joint(*q, w.width, PATH_TOP);
        }
    }
    for (kind, n) in [(WayKind::Road, map.roads.len()), (WayKind::Alley, map.alleys.len())] {
        for way in 0..n {
            road(&mut chunks, map, kind, way);
        }
    }
    for w in &map.railways {
        for seg in w.points.windows(2) {
            for (p, q) in sub_segments(seg[0], seg[1], 40.0) {
                let l = chunks.at(lerp2(p, q, 0.5));
                l.flat.colour(rgb(70, 66, 62));
                l.flat.strip(&[p, q], w.width.max(RAIL_MIN_WIDTH), RAIL_TOP);
            }
        }
    }
    lawn_patches(&mut chunks, map);
    ground_cover(&mut chunks, map);
    open_ground_cover(&mut chunks, map);
    edge_growth(&mut chunks, map);
    foundation_planting(&mut chunks, map);
    for (i, b) in map.buildings.iter().enumerate() {
        building(&mut chunks, &mut pools, b, i, &map.roads);
    }
    // A hedge fence is only the record that stops an animal: the hedge props are what gets drawn.
    for f in map.fences.iter().filter(|f| f.material != sim::map::FenceMaterial::Hedge) {
        fence(&mut chunks, &f.points, f.height);
    }
    for p in &map.props {
        prop(&mut chunks, p.kind, p.pos, &mut lamps);
    }
    for &bulb in &lamps {
        pool_disc(&mut pools, Vec3::new(bulb.x, 0.07, bulb.z), 7.5, (255, 168, 80), 0.55);
    }
    if with_foreground {
        foreground(&mut chunks, &mut pools, map, &lamps);
    }
    StaticWorld { ground, chunks: chunks.0, lamps, pools }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim::map::{Area, Fence, Prop};

    /// A dense 600 m x 600 m neighbourhood: a street grid with a house, yard, fence, bin and tree
    /// on every plot and a streetlamp every 30 m.
    pub fn big_map() -> MapData {
        let rect = |x0: f32, y0: f32, x1: f32, y1: f32| {
            vec![MapVec2::new(x0, y0), MapVec2::new(x1, y0), MapVec2::new(x1, y1), MapVec2::new(x0, y1)]
        };
        let mut m = MapData {
            name: "big".into(),
            width: 600.0,
            height: 600.0,
            spawn: MapVec2::new(5.0, 5.0),
            buildings: vec![],
            roads: vec![],
            paths: vec![],
            alleys: vec![],
            railways: vec![],
            region: String::new(),
            attribution: String::new(),
            areas: vec![],
            fences: vec![],
            props: vec![],
            openings: vec![],
            drainpipes: vec![],
            trees: vec![],
            roof_links: vec![],
            index: Default::default(),
        };
        for i in 0..7 {
            let c = 10.0 + i as f32 * 96.0;
            m.roads.push(Way { points: vec![MapVec2::new(0.0, c), MapVec2::new(600.0, c)], width: 7.0 });
            m.roads.push(Way { points: vec![MapVec2::new(c, 0.0), MapVec2::new(c, 600.0)], width: 7.0 });
        }
        for bx in 0..6 {
            for by in 0..6 {
                let (x0, y0) = (10.0 + bx as f32 * 96.0 + 8.0, 10.0 + by as f32 * 96.0 + 8.0);
                for px in 0..4 {
                    for py in 0..4 {
                        let (hx, hy) = (x0 + px as f32 * 20.0, y0 + py as f32 * 20.0);
                        m.buildings.push(Building::new(
                            if (px + py) % 5 == 0 { BuildingKind::Shop } else { BuildingKind::House },
                            rect(hx + 2.0, hy + 2.0, hx + 12.0, hy + 11.0),
                            6.0,
                        ));
                        m.areas.push(Area { kind: AreaKind::Yard, polygon: rect(hx, hy, hx + 18.0, hy + 18.0) });
                        m.fences.push(Fence::new(vec![MapVec2::new(hx, hy), MapVec2::new(hx + 18.0, hy)], 1.8));
                        m.props.push(Prop { kind: PropKind::Bin, pos: MapVec2::new(hx + 14.0, hy + 3.0) });
                        m.props.push(Prop { kind: PropKind::Tree, pos: MapVec2::new(hx + 15.0, hy + 14.0) });
                    }
                }
                for k in 0..3 {
                    m.props.push(Prop { kind: PropKind::Streetlamp, pos: MapVec2::new(x0 + k as f32 * 30.0, y0 - 4.0) });
                }
            }
        }
        m.validate().unwrap();
        m
    }

    #[test]
    fn six_hundred_metre_map_is_under_500_draw_calls() {
        let m = big_map();
        let w = build(&m);
        println!(
            "{} buildings, {} props -> {} draw calls (static meshes), {} triangles, {} lamps",
            m.buildings.len(),
            m.props.len(),
            w.mesh_count(),
            w.triangles(),
            w.lamps.len()
        );
        assert!(m.buildings.len() > 400);
        assert!(w.mesh_count() < 500, "{} meshes", w.mesh_count());
    }

    /// Every bundled preset, at the real fill density, stays inside the draw-call budget with room for
    /// the player, crew, people and pets (about 150 dynamic meshes in the worst case).
    #[test]
    fn every_preset_is_within_the_draw_call_budget() {
        let mut worst = 0;
        for p in mapgen::presets::PRESETS {
            let map = mapgen::load_bundled(p.name).unwrap();
            let w = build(&map);
            println!("{}: {} static draw calls, {} triangles", p.name, w.mesh_count(), w.triangles());
            worst = worst.max(w.mesh_count());
            assert!(w.mesh_count() + 150 <= crate::scene::DRAW_CALL_BUDGET, "{}: {} static meshes", p.name, w.mesh_count());
        }
        assert!(worst > 50, "presets should be real maps");
    }

    /// The foreground pass is placed from positions only (same map, same geometry), and adds at most 40
    /// draw calls on any preset; the largest preset stays at 500 or fewer in total.
    #[test]
    fn foreground_is_deterministic_and_cheap() {
        let mut worst = 0;
        for p in mapgen::presets::PRESETS {
            let map = mapgen::load_bundled(p.name).unwrap();
            let (a, b, base) = (build(&map), build(&map), build_with(&map, false));
            assert_eq!(a.triangles(), b.triangles(), "{}", p.name);
            assert_eq!(a.mesh_count(), b.mesh_count());
            assert!(a.pools.triangles() > base.pools.triangles() && a.triangles() > base.triangles(), "{}: nothing placed", p.name);
            let extra = a.mesh_count() - base.mesh_count();
            println!("{}: foreground adds {extra} draw calls", p.name);
            assert!(extra <= 40, "{}: +{extra} draw calls", p.name);
            worst = worst.max(a.mesh_count());
        }
        assert!(worst <= 500, "{worst}");
    }

    #[test]
    fn static_geometry_stays_inside_the_map() {
        let m = sim::map::test_map();
        let w = build(&m);
        for (key, l) in &w.chunks {
            for (name, g) in [("solid", &l.solid), ("flat", &l.flat), ("lit", &l.lit), ("glow", &l.glow), ("water", &l.water)] {
                if let Some((lo, hi)) = g.bounds() {
                    println!("chunk {key:?} {name}: {lo:?} .. {hi:?}");
                    assert!(lo.x > -5.0 && hi.x < m.width + 5.0 && lo.z > -m.height - 5.0 && hi.z < 5.0, "{key:?} {name} escapes the map");
                    assert!(lo.y > -0.1 && hi.y < 40.0, "{key:?} {name} has a bad height");
                }
            }
        }
    }

    #[test]
    fn test_map_builds_with_every_layer() {
        let w = build(&sim::map::test_map());
        let any = |f: fn(&Layers) -> &Geo| w.chunks.values().any(|l| !f(l).is_empty());
        assert!(any(|l| &l.solid) && any(|l| &l.lit) && any(|l| &l.glow) && any(|l| &l.water));
        assert!(!w.lamps.is_empty());
    }
}
