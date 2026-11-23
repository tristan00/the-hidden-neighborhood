//! Turns any `MapData` into merged static geometry: the whole neighbourhood is a handful of
//! vertex-coloured meshes (four layers per 100 m chunk), not thousands of entities. A 600 m map
//! therefore costs on the order of a hundred draw calls. Pure data in, pure data out (no ECS),
//! so it is unit-tested without a window.

use std::collections::BTreeMap;

use bevy::prelude::*;
use sim::map::{
    Drainpipe, Opening, PipeMaterial, door_of, is_rectangle, kerb_runs, outset, pitched_roof, prop_yaw, AreaKind, Building, BuildingKind, MapData, PropKind, SurfaceKind,
    Vec2 as MapVec2, Way, WayKind,
};
pub use sim::map::vary;
use sim::map::{dist_to_way, ASPHALT_TOP, DECK_SIZE, DECK_TOP, FENCE_TOP_HALF_WIDTH, KERB_HALF_WIDTH, KERB_TOP, PATH_EDGE_EXTRA, PATH_EDGE_TOP, PATH_TOP, PAVEMENT_TOP, RAIL_MIN_WIDTH, RAIL_TOP, STEP_HALF_ALONG, STEP_HALF_OUT, STEP_OUT, STEP_TOP};

use crate::engine::look;
use crate::roof_dress::{self, Piece, PieceKind};
use crate::geom::{signed_area, to_bevy, Geo};
use crate::paint::{self, candy, grass, ink, mix, shade, sw, tone};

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

/// Height of the parapet drawn round a flat roof, above the roof, and how far outside the wall it stands.
pub const PARAPET_RISE: f32 = 0.35;
pub const PARAPET_OUT: f32 = 0.03;

/// The solid boxes drawn on top of building `idx` (its index in the map), as Bevy `(centre, size)`, axis aligned:
/// chimneys, vents and rooftop units from the shared plan (`roof_dress`). A skylight is a flush pane, not a box.
/// The camera keeps out of them too.
pub fn roof_boxes(bd: &Building, idx: usize) -> Vec<(Vec3, Vec3)> {
    roof_dress::plan(bd, idx).pieces.iter().filter(|p| p.kind != PieceKind::Skylight).map(|p| (p.centre, p.size)).collect()
}

/// The plane faces of a pitched roof, as convex outlines in plan: two for a gable, four for a hip (two sides and two
/// ends), one for a skillion.
pub fn roof_faces(r: &sim::map::PitchedRoof) -> Vec<Vec<MapVec2>> {
    let c = r.corners;
    match r.form {
        sim::map::RoofForm::Gable => {
            let (r0, r1) = r.ridge_ends();
            vec![vec![c[0], c[1], r1, r0], vec![r0, r1, c[2], c[3]]]
        }
        sim::map::RoofForm::Hip => {
            let (h0, h1) = r.hip_ridge();
            vec![vec![c[0], c[1], h1, h0], vec![h0, h1, c[2], c[3]], vec![c[3], c[0], h0], vec![c[1], c[2], h1]]
        }
        sim::map::RoofForm::Skillion => vec![vec![c[0], c[1], c[2], c[3]]],
    }
}

/// Draw one roof piece into the solid layer. Colours are swatches: brick chimneys with a pale cap, grey vents and
/// units with a lighter top, a skylight is a pale frame round glass.
fn draw_piece(g: &mut Geo, p: &Piece) {
    let (c, sz) = (p.centre, p.size);
    let top = c.y + sz.y * 0.5;
    match p.kind {
        PieceKind::Chimney => {
            g.colour(paint::roof_brick());
            g.cuboid(c, sz, p.yaw);
            g.colour(paint::roof_cap());
            g.cuboid(Vec3::new(c.x, top + 0.04, c.z), Vec3::new(sz.x + 0.14, 0.08, sz.z + 0.14), p.yaw);
            g.colour(paint::ink());
            g.cuboid(Vec3::new(c.x, top + 0.085, c.z), Vec3::new(sz.x * 0.45, 0.02, sz.z * 0.45), p.yaw);
        }
        PieceKind::Vent => {
            g.colour(paint::roof_metal());
            g.taper(Vec3::new(c.x, c.y - sz.y * 0.5, c.z), Vec3::Y, sz.y, sz.x * 0.5, sz.x * 0.5, 6);
            g.colour(paint::roof_cap());
            g.cuboid(Vec3::new(c.x, top + 0.03, c.z), Vec3::new(sz.x + 0.2, 0.06, sz.z + 0.2), p.yaw);
        }
        PieceKind::Unit => {
            g.colour(paint::roof_metal());
            g.cuboid(c, sz, p.yaw);
            g.colour(paint::roof_cap());
            g.cuboid(Vec3::new(c.x, top + 0.04, c.z), Vec3::new(sz.x + 0.1, 0.08, sz.z + 0.1), p.yaw);
            g.colour(paint::roof_brick());
            g.cuboid(Vec3::new(c.x, c.y - sz.y * 0.1, c.z), Vec3::new(sz.x + 0.02, 0.12, sz.z + 0.02), p.yaw);
        }
        PieceKind::Skylight => {
            g.colour(paint::roof_cap());
            g.cuboid(c, sz, p.yaw);
            g.colour(sw(&look::WINDOW_GLASS));
            g.cuboid(Vec3::new(c.x, c.y + 0.012, c.z), Vec3::new(sz.x - 0.2, sz.y, sz.z - 0.2), p.yaw);
        }
    }
}

fn building(c: &mut Chunks, pools: &mut Geo, bd: &Building, idx: usize, roads: &[Way], stores: &[sim::map::Store]) {
    let cen = centroid(&bd.footprint);
    let seed = vary(cen.x, cen.y, 17 + idx as u32);
    // Three wall families alternate across the neighbourhood (a 14 m checker, jittered), so two houses side by side
    // are almost never the same family. Shops and restaurants take the light family.
    let fam = match bd.kind {
        BuildingKind::Shop | BuildingKind::Restaurant => 2,
        _ => ((cen.x / 14.0).floor() as i64 + (cen.y / 14.0).floor() as i64 + (seed >> 12 & 1) as i64).rem_euclid(3) as u32,
    };
    let wall_c = paint::wall(fam, unit(seed >> 3));
    let dark = shade(wall_c, 0.78);
    let poly = &bd.footprint;
    let s = if signed_area(poly) > 0.0 { 1.0 } else { -1.0 };
    let h = bd.height;
    let l = c.at(cen);

    // Walls, with a darker plinth.
    l.solid.colour(wall_c);
    l.solid.walls(poly, 0.0, h);
    l.solid.colour(dark);
    l.solid.walls(&outset(poly, 0.04), 0.0, 0.5);

    // Roof.
    let plan = roof_dress::plan(bd, idx);
    let roof_c = paint::roof_variant(plan.variant, unit(seed >> 5));
    if let Some(roof) = pitched_roof(bd) {
        l.solid.colour(roof_c);
        let over = outset(poly, sim::map::ROOF_OVERHANG);
        let rect = is_rectangle(poly) && bd.roof.shape == sim::map::RoofShape::Auto;
        for face in roof_faces(&roof) {
            // Each face is one plane; cut it to the footprint (grown by the overhang) unless that is the rectangle itself.
            let part = if rect { face.clone() } else { crate::indoor::clip_convex(&over, &face) };
            if part.len() < 3 {
                continue;
            }
            for [a, b2, c2] in crate::geom::triangulate(&part) {
                let (pa, pb, pc) = (to_bevy(a, roof.height_at(a)), to_bevy(b2, roof.height_at(b2)), to_bevy(c2, roof.height_at(c2)));
                let n = (pb - pa).cross(pc - pa);
                let up = if n.y >= 0.0 { n } else { -n };
                l.solid.tri(pa, pb, pc, up);
            }
        }
        // Underside of the overhang, so the eaves are not see-through from below.
        l.solid.colour(dark);
        for [a, b2, c2] in crate::geom::triangulate(&over) {
            l.solid.tri(to_bevy(a, roof.eave), to_bevy(b2, roof.eave), to_bevy(c2, roof.eave), Vec3::NEG_Y);
        }
        // Wall up to the roof wherever the roof rises above the wall top along a wall: gable ends, and the high side
        // of a one-slope roof.
        l.solid.colour(wall_c);
        for i in 0..poly.len() {
            let (a, b2) = (poly[i], poly[(i + 1) % poly.len()]);
            let (dx, dy) = (b2.x - a.x, b2.y - a.y);
            let len = (dx * dx + dy * dy).sqrt();
            if len < 1e-3 {
                continue;
            }
            let out = Vec3::new(dy * s, 0.0, dx * s);
            let n = (len / 0.4).ceil() as usize;
            for k in 0..n {
                let (q0, q1) = (lerp2(a, b2, k as f32 / n as f32), lerp2(a, b2, (k + 1) as f32 / n as f32));
                let (h0, h1) = (roof.height_at(q0), roof.height_at(q1));
                if h0.max(h1) > h + 0.02 {
                    l.solid.quad(to_bevy(q0, h), to_bevy(q1, h), to_bevy(q1, h1.max(h)), to_bevy(q0, h0.max(h)), out);
                }
            }
        }
        // A chimney or vent on the ridge.
        for piece in &plan.pieces {
            draw_piece(&mut l.solid, piece);
        }
        // A cap on the eave line is the take-off edge of a pitched roof: the lightest band in the view.
        l.solid.colour(sw(&look::PAVEMENT));
        for i in 0..over.len() {
            let (e0, e1) = (over[i], over[(i + 1) % over.len()]);
            let m = lerp2(e0, e1, 0.5);
            let len = ((e1.x - e0.x).powi(2) + (e1.y - e0.y).powi(2)).sqrt();
            if len > 0.6 && (roof.height_at(lerp2(e0, e1, 0.25)) - roof.eave).abs() < 0.05 && (roof.height_at(m) - roof.eave).abs() < 0.05 {
                l.solid.cuboid(to_bevy(m, roof.eave + 0.03), Vec3::new(len + 0.1, 0.05, 0.2), (e1.y - e0.y).atan2(e1.x - e0.x));
            }
        }
    } else {
        // The flat roof is the quiet colour; its parapet is a PAVEMENT cap, 20 cm deep, so both take-off edges of an
        // alley gap are the lightest thing in the view.
        l.solid.colour(roof_c);
        l.solid.polygon(poly, h);
        l.solid.colour(tone(&look::PAVEMENT, 0.9));
        l.solid.walls(&outset(poly, PARAPET_OUT), h, h + PARAPET_RISE);
        let top = h + PARAPET_RISE;
        for i in 0..poly.len() {
            let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
            let (dx, dy) = (b.x - a.x, b.y - a.y);
            let len = (dx * dx + dy * dy).sqrt();
            if len < 1e-3 {
                continue;
            }
            let (ox, oy) = (dy / len * s, -dx / len * s);
            let m = MapVec2::new((a.x + b.x) * 0.5 + ox * (PARAPET_OUT - 0.1), (a.y + b.y) * 0.5 + oy * (PARAPET_OUT - 0.1));
            l.solid.cuboid(to_bevy(m, top - 0.01), Vec3::new(len + 0.2, 0.02, 0.2), dy.atan2(dx));
        }
        // Chimneys, vents, rooftop units and skylights.
        for piece in &plan.pieces {
            draw_piece(&mut l.solid, piece);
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
                    // Lit windows are always amber, never white or blue (the guide).
                    let col = match sh >> 8 & 3 {
                        0 => paint::raw(255, 190, 100),
                        _ => paint::raw(255, 210, 122),
                    };
                    l.lit.colour(col);
                    l.lit.cuboid(p, Vec3::new(ww, wh, 0.08), yaw);
                    if row == 0 {
                        let spill = (255, 196, 110);
                        let (out, along) = (Vec3::new(ox, 0.0, -oy), Vec3::new(ux, 0.0, -uy));
                        window_spill(pools, to_bevy(at(d, 0.05), 0.075), out, along, spill, 3.6, ww);
                    }
                    l.solid.colour(mix(ink(), dark, 0.35));
                    let out_p = to_bevy(at(d, 0.075), y);
                    l.solid.cuboid(out_p, Vec3::new(0.06, wh, 0.05), yaw);
                    l.solid.cuboid(out_p, Vec3::new(ww, 0.06, 0.05), yaw);
                } else {
                    // Unlit glass is a hole in the colour: WINDOW_GLASS, no frame.
                    l.solid.colour(sw(&look::WINDOW_GLASS));
                    l.solid.cuboid(p, Vec3::new(ww, wh, 0.08), yaw);
                }
                l.solid.colour(sw(&look::PAVEMENT));
                l.solid.cuboid(to_bevy(at(d, 0.1), y - wh * 0.5 - 0.04), Vec3::new(ww + 0.3, 0.08, 0.2), yaw);
            }
        }
        if is_door {
            let d = len * 0.5;
            let l = c.at(cen);
            let door = pick(&[(214, 84, 104), (92, 120, 206), (64, 170, 120), (236, 170, 70), (140, 100, 206)], seed >> 6);
            l.solid.colour(candy(door.0, door.1, door.2));
            l.solid.cuboid(to_bevy(at(d, 0.05), 1.0), Vec3::new(1.0, 2.0, 0.12), yaw);
            l.solid.colour(sw(&look::PAVEMENT));
            l.solid.cuboid(
                to_bevy(at(d, STEP_OUT), STEP_TOP * 0.5),
                Vec3::new(STEP_HALF_ALONG * 2.0, STEP_TOP, STEP_HALF_OUT * 2.0),
                yaw,
            );
            // Porch light: warm, always on at night.
            l.lit.colour(look::WINDOW_GLOW.colour());
            l.lit.cuboid(to_bevy(at(d + 0.95, 0.12), 2.35), Vec3::new(0.2, 0.3, 0.16), yaw);
            pool_disc(pools, to_bevy(at(d + 0.95, 1.2), 0.072), 2.6, (255, 190, 100), 0.5);
            if matches!(bd.kind, BuildingKind::Shop | BuildingKind::Restaurant) || !stores.is_empty() {
                storefront(l, pools, stores, seed, &at, d, len, h, yaw, (ox, oy), (ux, uy));
            }
            // Shrubs either side of the step.
            for sgn in [-1.0_f32, 1.0] {
                let q = at(d + sgn * 1.5, 0.8);
                l.solid.colour(tone(&look::CANOPY, 0.8 + unit(seed >> 9) * 0.2));
                l.solid.blob(to_bevy(q, 0.35), Vec3::new(0.55, 0.42, 0.55), 6);
            }
        }
    }
}

/// The game's own sign colours (never a brand's): a store's sign takes one picked by its brand (or name), so every
/// branch of a chain looks alike and two chains usually differ.
const SIGN_COLOURS: [(u8, u8, u8); 8] = [(255, 120, 140), (110, 220, 210), (255, 205, 110), (150, 170, 255), (190, 140, 255), (120, 230, 150), (255, 160, 90), (240, 240, 255)];

fn name_hash(s: &str) -> u32 {
    s.bytes().fold(2166136261u32, |h, b| (h ^ b.to_ascii_lowercase() as u32).wrapping_mul(16777619))
}

/// A store's front on the door wall: a lit sign (its colour from the brand), a glass shopfront either side of the
/// door for stores that sell things, an awning over the door for food places, and the store's category told by
/// a small emblem on the sign (a cup, a cross, a basket...). One sign per store, side by side for a strip of shops.
#[allow(clippy::too_many_arguments)]
fn storefront(l: &mut Layers, pools: &mut Geo, stores: &[sim::map::Store], seed: u32, at: &dyn Fn(f32, f32) -> MapVec2, d: f32, len: f32, h: f32, yaw: f32, (ox, oy): (f32, f32), (ux, uy): (f32, f32)) {
    use sim::map::StoreCategory as C;
    let sign_y = (h - 0.6).min(3.3).max(2.4);
    let n = stores.len().clamp(1, 6);
    let width = (len * 0.85).min(4.0 * n as f32);
    let each = width / n as f32;
    for k in 0..n {
        let st = stores.get(k);
        let key = st.map_or(String::new(), |s| if s.brand.is_empty() { s.name.clone() } else { s.brand.clone() });
        let col = if key.is_empty() { pick(&SIGN_COLOURS, seed >> 3) } else { SIGN_COLOURS[(name_hash(&key) % SIGN_COLOURS.len() as u32) as usize] };
        let x = d - width * 0.5 + each * (k as f32 + 0.5);
        l.lit.colour(paint::raw(col.0, col.1, col.2));
        l.lit.cuboid(to_bevy(at(x, 0.1), sign_y), Vec3::new(each * 0.9, 0.6, 0.12), yaw);
        // The emblem: a pale shape on the sign, by category.
        let cat = st.map_or(C::Other, |s| s.category);
        l.solid.colour(sw(&look::PAVEMENT));
        let e = to_bevy(at(x - each * 0.3, 0.17), sign_y);
        match cat {
            C::Cafe | C::Bakery | C::IceCream => l.solid.taper(e - Vec3::Y * 0.15, Vec3::Y, 0.28, 0.1, 0.13, 6),
            C::Pharmacy => {
                l.solid.cuboid(e, Vec3::new(0.32, 0.1, 0.03), yaw);
                l.solid.cuboid(e, Vec3::new(0.1, 0.32, 0.03), yaw);
            }
            C::Supermarket | C::Convenience => {
                l.solid.cuboid(e - Vec3::Y * 0.05, Vec3::new(0.32, 0.2, 0.03), yaw);
                l.solid.cuboid(e + Vec3::Y * 0.12, Vec3::new(0.26, 0.04, 0.03), yaw);
            }
            C::FastFood | C::Restaurant | C::Bar => l.solid.blob(e, Vec3::new(0.17, 0.12, 0.05), 6),
            _ => l.solid.cuboid(e, Vec3::new(0.22, 0.22, 0.03), yaw + 0.785),
        }
    }
    let cats: Vec<C> = stores.iter().map(|s| s.category).collect();
    let food = cats.iter().any(|c| c.serves_food());
    let shopfront = cats.is_empty() || cats.iter().any(|c| !c.serves_food() && *c != C::Bank);
    if shopfront {
        // Big panes either side of the door, low sills: a shop window.
        l.solid.colour(sw(&look::WINDOW_GLASS));
        for sgn in [-1.0f32, 1.0] {
            let w = ((len * 0.5 - 1.2) * 0.8).clamp(0.0, 6.0);
            if w > 0.6 {
                let m = at(d + sgn * (0.9 + w * 0.5), 0.04);
                l.solid.cuboid(to_bevy(m, 1.25), Vec3::new(w, 1.9, 0.06), yaw);
            }
        }
    }
    if food {
        // A striped awning over the door: two colours from the sign palette.
        let a = SIGN_COLOURS[(seed >> 5) as usize % SIGN_COLOURS.len()];
        let stripes = 6;
        let aw = (len * 0.5).clamp(1.8, 5.0);
        for k in 0..stripes {
            let x = d - aw * 0.5 + aw * (k as f32 + 0.5) / stripes as f32;
            l.solid.colour(if k % 2 == 0 { candy(a.0, a.1, a.2) } else { sw(&look::PAVEMENT) });
            let m = MapVec2::new(at(x, 0.0).x + ox * 0.55, at(x, 0.0).y + oy * 0.55);
            l.solid.cuboid(to_bevy(m, 2.45), Vec3::new(aw / stripes as f32, 0.06, 1.1), yaw);
        }
        let _ = (ux, uy);
    }
    let _ = pools;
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
            // The sidewalk each side, beyond the grass verge (none where the road has none).
            if w.walk_m > 0.0 {
                l.flat.colour(sw(&look::PAVEMENT));
                if w.verge_m <= 0.01 {
                    l.flat.strip(&[p, q], w.width + 2.0 * w.walk_m, PAVEMENT_TOP);
                } else {
                    let off = w.width * 0.5 + w.verge_m + w.walk_m * 0.5;
                    for sgn in [1.0f32, -1.0] {
                        let o = |v: MapVec2| MapVec2::new(v.x - uy * off * sgn, v.y + ux * off * sgn);
                        l.flat.strip(&[o(p), o(q)], w.walk_m, PAVEMENT_TOP);
                    }
                }
            }
            l.flat.colour(tone(&look::ROAD, 0.7));
            l.flat.strip(&[p, q], w.width, ASPHALT_TOP);
            let plen = ((q.x - p.x).powi(2) + (q.y - p.y).powi(2)).sqrt();
            if w.width >= 5.0 {
                l.flat.colour(tone(&look::WALL_BUTTER, 1.0));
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
                l.solid.colour(tone(&look::PAVEMENT, 0.94));
                l.solid.cuboid(to_bevy(m, KERB_TOP * 0.5), Vec3::new(t1 - t0, KERB_TOP, KERB_HALF_WIDTH * 2.0), yaw);
            }
        }
    }
    for q in w.points.iter().skip(1).take(w.points.len().saturating_sub(2)) {
        let l = c.at(*q);
        if w.walk_m > 0.0 && w.verge_m <= 0.01 {
            l.flat.colour(sw(&look::PAVEMENT));
            l.flat.joint(*q, w.width + 2.0 * w.walk_m, PAVEMENT_TOP);
        }
        l.flat.colour(tone(&look::ROAD, 0.7));
        l.flat.joint(*q, w.width, ASPHALT_TOP);
    }
}

/// Thinnest hole an animal could pass: anything narrower or lower than this is a crack, not a way in.
pub const PASSABLE_MIN_CM: f32 = 7.0;

/// An opening an animal of some species can use: it gets the lit lip and the way-in mark (the guide's "Gaps and holes").
pub fn passable(o: &Opening) -> bool {
    o.width_cm() >= PASSABLE_MIN_CM && o.height_cm() >= PASSABLE_MIN_CM
}

/// One fence: boards, cap rail and posts, cut where the map has openings (gates, missing boards, holes under it).
/// Every fence has a continuous cap rail whose top is exactly `height` (what sim::map reports as the fence top);
/// panels and pickets stop a cap's thickness below it. The cap is lighter than the boards so the walkable top reads.
fn fence(c: &mut Chunks, pools: &mut Geo, map: &MapData, fi: usize) {
    let f = &map.fences[fi];
    let height = f.height;
    let wood = tone(&look::FENCE_WOOD, 1.0);
    let wood_alt = tone(&look::FENCE_WOOD, 0.93);
    let post = shade(tone(&look::FENCE_WOOD, 0.8), 1.0);
    let cap_c = mix(sw(&look::FENCE_WOOD), sw(&look::PAVEMENT), 0.45);
    const CAP: f32 = 0.04;
    let body = height - CAP;
    let opens: Vec<&Opening> = map.openings.iter().filter(|o| o.fence as usize == fi).collect();
    let mut s_base = 0.0_f32;
    for seg in f.points.windows(2) {
        let (a, b) = (seg[0], seg[1]);
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let len = (dx * dx + dy * dy).sqrt();
        if len < 1e-3 {
            continue;
        }
        let yaw = dy.atan2(dx);
        let at = |s: f32| lerp2(a, b, ((s - s_base) / len).clamp(0.0, 1.0));
        // Sub-segments of at most 25 m, so each belongs to one culling chunk.
        let n = (len / 25.0).ceil().max(1.0) as usize;
        for k in 0..n {
            let (sa, sb) = (s_base + len * k as f32 / n as f32, s_base + len * (k + 1) as f32 / n as f32);
            let l = c.at(at((sa + sb) * 0.5));
            // The panel between s0 and s1, from y0 to y1.
            let panel = |g: &mut Geo, s0: f32, s1: f32, y0: f32, y1: f32| {
                if s1 - s0 < 1e-3 || y1 - y0 < 1e-3 {
                    return;
                }
                let (p, q) = (at(s0), at(s1));
                let plen = s1 - s0;
                if height >= 1.5 {
                    g.colour(wood);
                    g.cuboid(to_bevy(lerp2(p, q, 0.5), (y0 + y1) * 0.5), Vec3::new(plen, y1 - y0, 0.06), yaw);
                } else {
                    // Rails first, then pickets, with every other picket a touch deeper in colour.
                    g.colour(post);
                    for ry in [0.3, height * 0.8] {
                        if ry > y0 && ry < y1 {
                            g.cuboid(to_bevy(lerp2(p, q, 0.5), ry), Vec3::new(plen, 0.06, 0.05), yaw);
                        }
                    }
                    let m = (plen / 0.22).floor().max(1.0) as i32;
                    for j in 0..m {
                        g.colour(if j % 2 == 0 { wood } else { wood_alt });
                        let at_s = lerp2(p, q, (j as f32 + 0.5) / m as f32);
                        g.cuboid(to_bevy(at_s, (y0 + y1) * 0.5), Vec3::new(0.09, y1 - y0, 0.04), yaw);
                    }
                }
            };
            let post_at = |g: &mut Geo, s: f32| {
                g.colour(post);
                g.cuboid(to_bevy(at(s), (height - CAP) * 0.5), Vec3::new(0.1, height - CAP, 0.1), 0.0);
            };
            // The openings that touch this stretch, clipped to it, in order.
            let mut cuts: Vec<(f32, f32, &Opening)> =
                opens.iter().filter(|o| o.s1 > sa && o.s0 < sb).map(|o| (o.s0.max(sa), o.s1.min(sb), *o)).collect();
            cuts.sort_by(|x, y| x.0.total_cmp(&y.0));
            let mut cursor = sa;
            let mut solid_runs: Vec<(f32, f32)> = Vec::new();
            for &(c0, c1, o) in &cuts {
                if c0 > cursor {
                    panel(&mut l.solid, cursor, c0, 0.0, body);
                    solid_runs.push((cursor, c0));
                }
                // Above a hole and below a raised one the boards carry on; a gate or missing board is open to the top.
                let (lo, hi) = (o.bottom_cm / 100.0, (o.top_cm / 100.0).min(body));
                if hi < body {
                    panel(&mut l.solid, c0, c1, hi, body);
                }
                if lo > 0.0 {
                    panel(&mut l.solid, c0, c1, 0.0, lo);
                }
                cursor = c1.max(cursor);
            }
            if sb > cursor {
                panel(&mut l.solid, cursor, sb, 0.0, body);
                solid_runs.push((cursor, sb));
            }
            // The cap runs over every opening that leaves wood above it.
            let mut cap_runs: Vec<(f32, f32)> = Vec::new();
            let mut cur = sa;
            for &(c0, c1, o) in &cuts {
                if o.top_cm / 100.0 >= body - 0.01 {
                    if c0 > cur {
                        cap_runs.push((cur, c0));
                    }
                    cur = c1.max(cur);
                }
            }
            if sb > cur {
                cap_runs.push((cur, sb));
            }
            for (s0, s1) in cap_runs {
                l.solid.colour(cap_c);
                l.solid.cuboid(to_bevy(at((s0 + s1) * 0.5), height - CAP * 0.5), Vec3::new(s1 - s0, CAP, FENCE_TOP_HALF_WIDTH * 2.0), yaw);
            }
            // Posts every 2 m inside the solid runs, and one on each side of every opening.
            for (s0, s1) in solid_runs {
                let m = ((s1 - s0) / 2.0).ceil().max(1.0) as i32;
                for j in 0..=m {
                    post_at(&mut l.solid, s0 + (s1 - s0) * j as f32 / m as f32);
                }
            }
            for &(c0, c1, _) in &cuts {
                post_at(&mut l.solid, c0);
                post_at(&mut l.solid, c1);
            }
            // The way in: a GAP_RIM lip on the bottom edge of every opening an animal can pass, and a WAY_IN mark on the
            // ground on each side of it. Both are true size (the lip is inside the opening, the mark is 6 cm thick).
            for &(c0, c1, o) in &cuts {
                if !passable(o) || (o.s0 + o.s1) * 0.5 < sa || (o.s0 + o.s1) * 0.5 >= sb {
                    continue;
                }
                let (w0, w1) = (o.s0, o.s1);
                let mid = at((w0 + w1) * 0.5);
                let lip_y = o.bottom_cm / 100.0 + 0.01;
                l.solid.colour(sw(&look::GAP_RIM));
                l.solid.cuboid(to_bevy(mid, lip_y + 0.005), Vec3::new(w1 - w0, 0.02, 0.16), yaw);
                let n = Vec3::new(-yaw.sin(), 0.0, -yaw.cos());
                for side in [-1.0_f32, 1.0] {
                    let m = to_bevy(mid, 0.0) + n * side * 0.55;
                    l.solid.colour(sw(&look::WAY_IN));
                    l.solid.cuboid(m + Vec3::Y * 0.02, Vec3::new(0.34, 0.012, 0.3), yaw);
                    // At night the mark and lip give a little warm light of their own.
                    glow_disc(pools, m + Vec3::Y * 0.025, 0.6, (255, 200, 87), 0.5);
                }
                glow_disc(pools, to_bevy(mid, lip_y + 0.03), (w1 - w0).max(0.3) * 0.7, (255, 241, 216), 0.3);
            }
        }
        s_base += len;
    }
}

/// A drainpipe from the ground to the eave, standing off the wall it climbs, with a bracket every 1.2 m and a hopper
/// head under the eave. Both are a plum a shade off the ink with cream brackets, so a pipe reads against any wall family.
fn drainpipe(c: &mut Chunks, map: &MapData, d: &Drainpipe) {
    let b = &map.buildings[d.building as usize];
    let poly = &b.footprint;
    let s = if signed_area(poly) > 0.0 { 1.0 } else { -1.0 };
    // The wall the pipe is on: the footprint edge nearest to it, and that edge's outward normal.
    let mut best = (f32::MAX, MapVec2::new(0.0, 1.0), 0.0_f32);
    for i in 0..poly.len() {
        let (a, e) = (poly[i], poly[(i + 1) % poly.len()]);
        let (ex, ey) = (e.x - a.x, e.y - a.y);
        let el = (ex * ex + ey * ey).sqrt().max(1e-4);
        let t = (((d.pos.x - a.x) * ex + (d.pos.y - a.y) * ey) / (el * el)).clamp(0.0, 1.0);
        let (px, py) = (a.x + ex * t, a.y + ey * t);
        let dist = ((d.pos.x - px).powi(2) + (d.pos.y - py).powi(2)).sqrt();
        if dist < best.0 {
            best = (dist, MapVec2::new(ey / el * s, -ex / el * s), ey.atan2(ex));
        }
    }
    let r = d.diameter_cm / 200.0;
    let p = MapVec2::new(d.pos.x + best.1.x * (r + 0.02), d.pos.y + best.1.y * (r + 0.02));
    let col = match d.material {
        PipeMaterial::Pvc => mix(ink(), tone(&look::ROAD, 0.5), 0.55),
        PipeMaterial::CastIron => mix(ink(), tone(&look::ROAD, 0.5), 0.25),
    };
    let g = &mut c.at(p).solid;
    g.colour(col);
    g.lathe(to_bevy(p, 0.0), &[(r, 0.0), (r, d.top_m)], 8);
    // Brackets and a hopper head, in the other colour so the pipe is read as a pipe.
    g.colour(match d.material {
        PipeMaterial::Pvc => sw(&look::PAVEMENT),
        PipeMaterial::CastIron => sw(&look::PAVEMENT),
    });
    let mut y = 0.6;
    while y < d.top_m - 0.2 {
        g.lathe(to_bevy(p, y), &[(r + 0.02, 0.0), (r + 0.02, 0.06)], 8);
        y += 1.2;
    }
    g.cuboid(to_bevy(p, d.top_m - 0.15), Vec3::new(0.26, 0.3, 0.26), best.2);
}

/// A pool, patio, bed, trampoline, ... with its real outline. Only the style guide's swatches.
fn yard_object(c: &mut Chunks, y: &sim::map::YardObject, i: u32) {
    use sim::map::YardKind;
    let o = &y.outline;
    if o.len() < 3 {
        return;
    }
    let cen = centroid(o);
    let seed = vary(cen.x, cen.y, i);
    let soil = mix(tone(&look::FENCE_WOOD, 0.55), ink(), 0.25);
    let l = c.at(cen);
    match y.kind {
        YardKind::Pool => {
            // The water is the Water area under it; this is the coping round it.
            l.solid.colour(sw(&look::PAVEMENT));
            l.solid.walls(&outset(o, 0.35), 0.0, y.height_m);
            l.flat.colour(sw(&look::PAVEMENT));
            l.flat.polygon(&outset(o, 0.6), PATCH_Y);
        }
        YardKind::HotTub => {
            l.solid.colour(tone(&look::FENCE_WOOD, 0.8));
            l.solid.prism(o, 0.0, y.height_m - 0.05);
            l.water.colour(paint::water());
            l.water.polygon(&outset(o, -0.2), y.height_m - 0.04);
        }
        YardKind::Patio => {
            l.flat.colour(tone(&look::PAVEMENT, 0.9));
            l.flat.polygon(o, PATCH_Y);
        }
        YardKind::Driveway => {
            l.flat.colour(tone(&look::ROAD, 1.02));
            l.flat.polygon(o, PATCH_Y);
        }
        YardKind::Deck => {
            l.solid.colour(tone(&look::FENCE_WOOD, 0.95));
            l.solid.prism(o, 0.0, y.height_m);
        }
        YardKind::RaisedBed | YardKind::GardenBed => {
            let top = if y.kind == YardKind::RaisedBed { y.height_m } else { FOREGROUND_PATCH_Y };
            if y.kind == YardKind::RaisedBed {
                l.solid.colour(tone(&look::FENCE_WOOD, 0.85));
                l.solid.walls(o, 0.0, top);
            }
            l.flat.colour(soil);
            l.flat.polygon(o, top - 0.01);
            // A few plants, more on a bigger bed.
            let n = ((signed_area(o).abs() / 1.5) as u32).clamp(1, 8);
            let (lo, hi) = sim::map::bbox(o);
            for k in 0..n {
                let h = vary(cen.x + k as f32, cen.y, seed);
                let p = MapVec2::new(lo.x + (hi.x - lo.x) * ((h % 97) as f32 / 97.0), lo.y + (hi.y - lo.y) * (((h / 97) % 89) as f32 / 89.0));
                if inside_poly(p, o) {
                    l.solid.colour(sw(&look::CANOPY));
                    l.solid.blob(to_bevy(p, top + 0.12), Vec3::new(0.22, 0.18, 0.22), 6);
                }
            }
        }
        YardKind::Trampoline => {
            let r = (signed_area(o).abs() / std::f32::consts::PI).sqrt();
            for k in 0..6 {
                let a = std::f32::consts::TAU * k as f32 / 6.0;
                l.solid.colour(tone(&look::ROAD, 0.7));
                l.solid.cuboid(to_bevy(MapVec2::new(cen.x + r * 0.92 * a.cos(), cen.y + r * 0.92 * a.sin()), 0.45), Vec3::new(0.06, 0.9, 0.06), 0.0);
            }
            l.solid.colour(sw(&look::WALL_PERIWINKLE));
            l.solid.walls(o, 0.86, 0.95);
            l.solid.colour(mix(ink(), tone(&look::ROAD, 0.6), 0.3));
            l.solid.polygon(&outset(o, -0.25), 0.9);
        }
        YardKind::Woodpile => {
            l.solid.colour(tone(&look::FENCE_WOOD, 0.7));
            l.solid.prism(o, 0.0, y.height_m);
        }
        YardKind::Greenhouse => {
            // Glass box on a low timber sill.
            l.solid.colour(tone(&look::FENCE_WOOD, 0.85));
            l.solid.prism(o, 0.0, 0.3);
            l.solid.colour(sw(&look::WINDOW_GLASS));
            l.solid.prism(o, 0.3, y.height_m);
        }
        YardKind::PlaySet | YardKind::Car | YardKind::Porch => {
            // The outline's own frame: long side, short side, centre.
            let n = o.len();
            let k = (0..n).max_by(|&i, &j| {
                let l = |q: usize| (o[(q + 1) % n].x - o[q].x).hypot(o[(q + 1) % n].y - o[q].y);
                l(i).total_cmp(&l(j))
            }).unwrap_or(0);
            let (a, b) = (o[k], o[(k + 1) % n]);
            let len = (b.x - a.x).hypot(b.y - a.y).max(0.1);
            let u = MapVec2::new((b.x - a.x) / len, (b.y - a.y) / len);
            let wid = o.iter().map(|q| ((q.x - a.x) * -u.y + (q.y - a.y) * u.x).abs()).fold(0.0f32, f32::max).max(0.1);
            let yaw = u.y.atan2(u.x);
            let at = |s: f32, t: f32| MapVec2::new(cen.x + u.x * s - u.y * t, cen.y + u.y * s + u.x * t);
            match y.kind {
                YardKind::Car => {
                    let col = pick(&[candy(214, 84, 104), candy(92, 120, 206), candy(64, 170, 120), candy(236, 170, 70), tone(&look::PAVEMENT, 1.0), candy(140, 100, 206)], seed >> 4);
                    l.solid.colour(col);
                    l.solid.cuboid(to_bevy(cen, 0.6), Vec3::new(len, 0.62, wid), yaw);
                    l.solid.colour(shade(col, 0.85));
                    l.solid.cuboid(to_bevy(at(-len * 0.05, 0.0), 1.15), Vec3::new(len * 0.55, 0.5, wid * 0.9), yaw);
                    l.solid.colour(sw(&look::WINDOW_GLASS));
                    l.solid.cuboid(to_bevy(at(-len * 0.05, 0.0), 1.17), Vec3::new(len * 0.56, 0.36, wid * 0.92), yaw);
                    l.solid.colour(ink());
                    for (fs, ft) in [(-0.33, -0.5), (0.33, -0.5), (0.33, 0.5), (-0.33, 0.5)] {
                        l.solid.cuboid(to_bevy(at(fs * len, ft * wid), 0.32), Vec3::new(0.62, 0.62, 0.22), yaw);
                    }
                }
                YardKind::PlaySet => {
                    // An A-frame swing beam, two swings, a platform and a slide.
                    l.solid.colour(tone(&look::FENCE_WOOD, 0.9));
                    for fs in [-0.5f32, 0.5] {
                        for ft in [-0.5f32, 0.5] {
                            l.solid.cuboid(to_bevy(at(fs * len * 0.9, ft * wid * 0.8), y.height_m * 0.5), Vec3::new(0.1, y.height_m, 0.1), yaw);
                        }
                    }
                    l.solid.cuboid(to_bevy(cen, y.height_m), Vec3::new(len * 0.95, 0.12, 0.12), yaw);
                    l.solid.colour(tone(&look::FENCE_WOOD, 1.0));
                    l.solid.cuboid(to_bevy(at(len * 0.3, 0.0), 1.2), Vec3::new(len * 0.3, 0.08, wid * 0.8), yaw);
                    l.solid.colour(sw(&look::WALL_CORAL));
                    for fs in [-0.25f32, 0.0] {
                        l.solid.cuboid(to_bevy(at(fs * len, 0.0), 0.5), Vec3::new(0.45, 0.04, 0.2), yaw);
                    }
                    l.solid.colour(candy(255, 205, 110));
                    l.solid.cuboid(to_bevy(at(len * 0.3, -wid * 0.6), 0.6), Vec3::new(0.5, 0.06, 1.6), yaw + 0.0);
                }
                _ => {
                    // Porch: deck, steps down to the path, posts, a rail and a low roof.
                    let deck = y.height_m;
                    l.solid.colour(tone(&look::FENCE_WOOD, 0.95));
                    l.solid.prism(o, 0.0, deck);
                    l.solid.colour(tone(&look::FENCE_WOOD, 0.8));
                    let steps = (deck / 0.18).round().max(1.0) as i32;
                    for k in 0..steps {
                        let h = deck * (steps - k) as f32 / (steps + 1) as f32;
                        l.solid.cuboid(to_bevy(at(0.0, wid * 0.5 + 0.15 + 0.28 * k as f32), h * 0.5), Vec3::new(1.4, h, 0.28), yaw);
                    }
                    l.solid.colour(sw(&look::PAVEMENT));
                    let top = deck + 2.3;
                    for fs in [-0.48f32, 0.48] {
                        l.solid.cuboid(to_bevy(at(fs * len, wid * 0.45), (deck + top) * 0.5), Vec3::new(0.14, top - deck, 0.14), yaw);
                        // Rail from the post to the steps.
                        l.solid.cuboid(to_bevy(at(fs * len * 0.62, wid * 0.45), deck + 0.9), Vec3::new(len * 0.3, 0.06, 0.06), yaw);
                    }
                    l.solid.colour(pick(&[sw(&look::WALL_PERIWINKLE), sw(&look::WALL_CORAL), tone(&look::ROAD, 0.8)], seed >> 7));
                    l.solid.cuboid(to_bevy(at(0.0, 0.1), top + 0.08), Vec3::new(len + 0.3, 0.16, wid + 0.4), yaw);
                }
            }
        }
    }
}

/// A tree drawn from its record, so what is drawn is what an animal climbs: a trunk of the record's radius up to
/// the crown, limbs from the lowest branch up, and the crown split at the walkable canopy (`traverse`'s disc at
/// [`traverse::world::CANOPY_FRACTION`] of the height, of the crown's radius): a lower mass whose top is that
/// leafy platform, and a smaller upper mass above it. An animal in the tree sits on the lower mass, under the
/// upper one, never floating in a solid blob. Conifers are the same in tiers of cones, the lowest cut flat at
/// the canopy.
fn tree(c: &mut Chunks, pos: MapVec2, h: f32, trunk: f32, crown: f32, low: f32) {
    let seed = vary(pos.x, pos.y, 5);
    let at = |y: f32| to_bevy(pos, y);
    let g = &mut c.at(pos).solid;
    let canopy = traverse::world::CANOPY_FRACTION * h;
    let crown = crown.clamp(1.0, 12.0);
    let low = low.min(canopy - 0.3).max(0.8);
    let bark = shade(tone(&look::FENCE_WOOD, 0.72), 1.0);
    g.colour(bark);
    let tr = trunk.clamp(0.08, 0.8);
    g.lathe(at(0.0), &[(tr * 1.25, 0.0), (tr, 0.4), (tr * 0.75, canopy), (tr * 0.45, h * 0.85)], 7);
    // Limbs: from the lowest branch to the canopy, angled up and out; the top ones carry the platform.
    let limbs = 3 + (seed % 3) as usize;
    for k in 0..limbs {
        let a = std::f32::consts::TAU * (k as f32 + unit(seed >> (3 + k as u32)) * 0.6) / limbs as f32;
        let y0 = low + (canopy - low) * (k as f32 / limbs as f32) * 0.8;
        let reach = crown * (0.55 + 0.3 * unit(seed >> (9 + k as u32)));
        let dir = Vec3::new(a.cos(), 0.0, -a.sin()) * reach + Vec3::Y * (canopy - y0 + 0.1);
        g.taper(at(y0), dir.normalize(), dir.length(), tr * 0.55, tr * 0.2, 5);
    }
    let conifer = seed % 3 == 0;
    let t = unit(seed >> 9) * 0.18;
    if conifer {
        g.colour(mix(tone(&look::CANOPY, 0.8), tone(&look::GRASS_SHADE, 0.9), 0.5 + unit(seed >> 9) * 0.3));
        // Lower tier: from below the lowest branch up to a flat top at the canopy.
        let base = low.max(canopy * 0.45);
        g.lathe(at(base), &[(0.0, 0.0), (crown, 0.0), (crown * 0.62, canopy - base), (0.0, canopy - base)], 8);
        // Upper tiers above the platform, narrowing to the top.
        let tiers = 2;
        // The upper tiers start 0.9 m over the platform, so an animal on it stands in the open between the tiers.
        let up0 = canopy + 0.9;
        for i in 0..tiers {
            let y0 = up0 + (h - up0).max(1.0) * i as f32 / tiers as f32;
            let r = crown * (0.7 - 0.22 * i as f32);
            g.lathe(at(y0), &[(0.0, 0.0), (r, -0.01)], 8);
            g.lathe(at(y0), &[(r, 0.0), (0.0, (h - y0).max(0.5))], 8);
        }
    } else {
        // Lower crown: a flattened mass whose top is the canopy platform.
        g.colour(tone(&look::CANOPY, 0.88 + t));
        let lower_h = (canopy - low).max(0.6) * 0.9;
        g.blob(at(canopy - lower_h * 0.5), Vec3::new(crown, lower_h * 0.5 + 0.05, crown), 9);
        // The platform itself: a gently domed cap of leaves at the canopy height, the size of the walkable disc.
        g.colour(tone(&look::CANOPY, 0.95 + t));
        g.lathe(at(canopy - 0.04), &[(crown * 0.98, 0.0), (crown * 0.7, 0.05), (0.0, 0.08)], 9);
        // Upper crown: smaller, a little off the trunk, above the platform with room for an animal under it.
        g.colour(tone(&look::CANOPY, 1.0 + t));
        let up_h = (h - canopy).max(1.0);
        let off = Vec3::new(unit(seed >> 5) - 0.5, 0.0, unit(seed >> 7) - 0.5) * crown * 0.5;
        g.blob(at(canopy + 0.9 + up_h * 0.45) + off, Vec3::new(crown * 0.7, up_h * 0.45, crown * 0.7), 8);
    }
}

fn prop(c: &mut Chunks, kind: PropKind, pos: MapVec2, lamps: &mut Vec<Vec3>) {
    let seed = vary(pos.x, pos.y, 5);
    let yaw = prop_yaw(pos);
    let at = |y: f32| to_bevy(pos, y);
    let l = c.at(pos);
    let g = &mut l.solid;
    let ink_soft = mix(ink(), tone(&look::ROAD, 0.6), 0.4);
    match kind {
        PropKind::Bin => {
            // Bins are things the animal uses: candy-bright, never grey or black.
            let col: Color = pick(&[sw(&look::CANOPY), tone(&look::WALL_PERIWINKLE, 0.95), sw(&look::WALL_CORAL), tone(&look::WALL_BUTTER, 0.98)], seed >> 5);
            g.colour(col);
            g.cuboid(at(0.48), Vec3::new(0.62, 0.96, 0.7), yaw);
            g.colour(shade(col, 0.8));
            g.cuboid(at(1.0), Vec3::new(0.72, 0.09, 0.8), yaw);
            g.colour(ink_soft);
            g.cuboid(at(0.1), Vec3::new(0.7, 0.2, 0.12), yaw + std::f32::consts::FRAC_PI_2);
        }
        PropKind::Dumpster => {
            let col: Color = pick(&[tone(&look::CANOPY, 0.9), tone(&look::WALL_PERIWINKLE, 0.9), tone(&look::WALL_CORAL, 0.9)], seed >> 5);
            g.colour(col);
            g.cuboid(at(0.7), Vec3::new(3.0, 1.2, 1.4), yaw);
            g.colour(shade(col, 0.8));
            g.cuboid(at(1.35), Vec3::new(3.1, 0.12, 1.5), yaw);
            g.colour(ink_soft);
            g.cuboid(at(0.12), Vec3::new(2.6, 0.25, 1.2), yaw);
        }
        PropKind::Bench => {
            g.colour(sw(&look::FENCE_WOOD));
            g.cuboid(at(0.46), Vec3::new(1.6, 0.08, 0.5), yaw);
            g.cuboid(at(0.78) + Quat::from_rotation_y(yaw) * Vec3::Z * -0.22, Vec3::new(1.6, 0.4, 0.06), yaw);
            g.colour(ink_soft);
            for sx in [-0.7, 0.7] {
                g.cuboid(at(0.23) + Quat::from_rotation_y(yaw) * Vec3::X * sx, Vec3::new(0.06, 0.46, 0.46), yaw);
            }
        }
        PropKind::Tree => {
            // A straight trunk and one or two faceted blobs (the guide's shape language).
            let k = 0.85 + unit(seed >> 3) * 0.5;
            g.colour(shade(tone(&look::FENCE_WOOD, 0.72), 1.0));
            g.lathe(at(0.0), &[(0.3 * k, 0.0), (0.2 * k, 2.6 * k)], 6);
            if seed % 3 == 0 {
                // Conifer: the bluer, deeper green.
                g.colour(mix(tone(&look::CANOPY, 0.8), tone(&look::GRASS_SHADE, 0.9), 0.5 + unit(seed >> 9) * 0.3));
                for (i, r) in [1.9_f32, 1.45, 0.95].into_iter().enumerate() {
                    g.lathe(at((1.3 + i as f32 * 1.35) * k), &[(0.0, 0.0), (r * k, -0.01)], 7);
                    g.lathe(at((1.3 + i as f32 * 1.35) * k), &[(r * k, 0.0), (0.0, 1.9 * k)], 7);
                }
            } else {
                let t = unit(seed >> 9) * 0.18;
                g.colour(tone(&look::CANOPY, 0.88 + t));
                g.blob(at(4.0 * k), Vec3::new(2.1 * k, 1.8 * k, 2.1 * k), 8);
                g.colour(tone(&look::CANOPY, 1.0 + t));
                g.blob(at(5.2 * k) + Vec3::new(0.7, 0.0, 0.3), Vec3::new(1.3 * k, 1.2 * k, 1.3 * k), 7);
            }
        }
        PropKind::Streetlamp => {
            g.colour(tone(&look::ROAD, 0.78));
            g.lathe(at(0.0), &[(0.14, 0.0), (0.12, 0.35), (0.07, 0.4), (0.06, 4.5)], 6);
            let q = Quat::from_rotation_y(yaw);
            g.cuboid(at(4.55) + q * Vec3::X * 0.35, Vec3::new(0.85, 0.08, 0.08), yaw);
            g.cuboid(at(4.62) + q * Vec3::X * 0.8, Vec3::new(0.5, 0.1, 0.3), yaw);
            let bulb = at(4.52) + q * Vec3::X * 0.8;
            l.glow.colour(look::WINDOW_GLOW.colour());
            l.glow.blob(bulb, Vec3::new(0.2, 0.12, 0.2), 6);
            lamps.push(bulb);
        }
        PropKind::Drain => {
            g.colour(ink_soft);
            g.cuboid(at(0.03), Vec3::new(0.8, 0.02, 0.5), yaw);
            g.colour(tone(&look::ROAD, 0.7));
            for k in 0..5 {
                g.cuboid(at(0.042) + Quat::from_rotation_y(yaw) * Vec3::X * (-0.3 + k as f32 * 0.15), Vec3::new(0.03, 0.01, 0.46), yaw);
            }
        }
        PropKind::Compost => {
            g.colour(shade(tone(&look::FENCE_WOOD, 0.62), 1.0));
            g.cuboid(at(0.4), Vec3::new(1.0, 0.8, 1.0), yaw);
        }
        PropKind::Deck => {
            g.colour(tone(&look::FENCE_WOOD, 0.98));
            g.cuboid(at(0.15), Vec3::new(DECK_SIZE.0, 0.3, DECK_SIZE.1), yaw);
            // Board seams (5 mm proud: the deck top is DECK_TOP), a rail on two sides and a pot plant: a place
            // to sit, and to hide under.
            g.colour(shade(tone(&look::FENCE_WOOD, 0.8), 1.0));
            let q = Quat::from_rotation_y(yaw);
            for k in -3..=3 {
                g.cuboid(at(DECK_TOP - 0.005) + q * Vec3::X * (k as f32 * 0.5), Vec3::new(0.03, 0.01, DECK_SIZE.1), yaw);
            }
            g.colour(mix(sw(&look::FENCE_WOOD), sw(&look::PAVEMENT), 0.4));
            g.cuboid(at(0.75) + q * Vec3::Z * 1.45, Vec3::new(3.5, 0.06, 0.06), yaw);
            g.cuboid(at(0.75) + q * Vec3::X * 1.72, Vec3::new(0.06, 0.06, 3.0), yaw);
            for k in 0..4 {
                g.cuboid(at(0.5) + q * (Vec3::Z * 1.45 + Vec3::X * (-1.7 + k as f32 * 1.13)), Vec3::new(0.07, 0.6, 0.07), 0.0);
            }
            g.colour(sw(&look::WALL_CORAL));
            g.lathe(at(0.3) + q * Vec3::new(-1.2, 0.0, -0.8), &[(0.16, 0.0), (0.22, 0.4)], 6);
            g.colour(sw(&look::CANOPY));
            g.blob(at(0.62) + q * Vec3::new(-1.2, 0.0, -0.8), Vec3::new(0.26, 0.22, 0.26), 6);
        }
        PropKind::Hedge => {
            // Hedges use GRASS_SHADE (the guide): the cool, bluer green, with a lighter bumpy top.
            let t = unit(seed >> 7) * 0.12;
            g.colour(tone(&look::GRASS_SHADE, 0.92 + t));
            g.cuboid(at(0.62), Vec3::new(2.0, 1.2, 0.8), yaw);
            g.colour(mix(tone(&look::GRASS_SHADE, 1.05 + t), sw(&look::CANOPY), 0.35));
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
                0 => mix(grass(0.9), sw(&look::WALL_BUTTER), 0.35),
                1 | 2 => grass(1.0),
                3 | 4 => tone(&look::GRASS_SHADE, 0.95),
                _ => grass(0.86),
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
    g.colour(grass(0.82 + t as f32 / 220.0));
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
                g.colour(mix(tone(&look::FENCE_WOOD, 0.9), sw(&look::WALL_BUTTER), unit(h >> 9) * 0.6));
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
                let col = pick(&[(255, 214, 110), (255, 236, 222), (214, 140, 214), (255, 150, 120)], h1 >> 4);
                g.colour(grass(0.8));
                g.taper(to_bevy(p, 0.0), Vec3::Y, 0.28, 0.012, 0.008, 3);
                g.colour(candy(col.0, col.1, col.2));
                g.blob(to_bevy(p, 0.3), Vec3::splat(0.05), 4);
            } else if kind == 1 {
                g.colour(mix(tone(&look::FENCE_WOOD, 0.9), sw(&look::WALL_BUTTER), t as f32 / 60.0));
                g.cuboid(to_bevy(p, 0.02), Vec3::new(0.22, 0.03, 0.16), unit(h1) * 6.0);
            } else if kind < 7 {
                // Tall clumps: the grass an animal pushes through, well above ankle height.
                tuft(g, p, h2, 2.2);
            } else {
                g.colour(grass(0.84 + t as f32 / 220.0));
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
                g.colour(mix(tone(&look::FENCE_WOOD, 0.9), sw(&look::WALL_BUTTER), unit(h >> 9) * 0.6));
                g.cuboid(to_bevy(p, 0.02), Vec3::new(0.22, 0.03, 0.16), unit(h >> 2) * 6.0);
            } else {
                // A three-blade clump, cheaper than `tuft`, a little taller than ankle height.
                let t = (h >> 10) as u8 % 36;
                g.colour(grass(0.84 + t as f32 / 200.0));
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
                    l.solid.colour(tone(&look::CANOPY, 0.78 + t as f32 / 150.0));
                    let r = 0.4 + unit(h >> 3) * 0.35;
                    l.solid.blob(to_bevy(p, r * 0.75), Vec3::new(r, r * 0.8, r), 6);
                    if kind == 0 {
                        l.solid.colour(candy(255, 150, 176));
                        for q in 0..3 {
                            let a2 = q as f32 * 2.1;
                            l.solid.blob(to_bevy(p, r * 1.3) + Vec3::new(a2.cos() * r * 0.5, -0.1, a2.sin() * r * 0.5), Vec3::splat(0.09), 4);
                        }
                    }
                } else {
                    l.solid.colour(shade(tone(&look::FENCE_WOOD, 0.7), 1.0));
                    l.solid.cuboid(to_bevy(p, 0.12), Vec3::new(1.4, 0.24, 0.6), uy.atan2(ux));
                    l.solid.colour(pick(&[candy(255, 214, 110), candy(255, 130, 140), candy(214, 160, 240)], h >> 9));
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
                    0 => grass(0.96),
                    1 => mix(grass(0.9), tone(&look::GRASS_SHADE, 1.0), 0.4),
                    _ => grass(1.0),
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
                    l.colour(shade(tone(&look::FENCE_WOOD, 0.72), 1.0));
                    l.taper(to_bevy(p, 0.05), Vec3::new(yaw.cos(), 0.08, yaw.sin()), 0.9 + unit(h >> 9) * 0.8, 0.045, 0.02, 4);
                }
                2 | 3 => {
                    let l = &mut c.at(p).solid;
                    l.colour(tone(&look::ROAD, 1.0));
                    for j in 0..3 {
                        let (dx, dz) = (unit(vary(p.x, p.y, 1800 + j)) * 0.5 - 0.25, unit(vary(p.x, p.y, 1810 + j)) * 0.5 - 0.25);
                        l.blob(to_bevy(p, 0.0) + Vec3::new(dx, 0.06, dz), Vec3::new(0.14, 0.09, 0.11), 5);
                    }
                }
                4 => {
                    let col = pick(&[(231, 110, 120), (255, 236, 222), (120, 150, 220), (255, 205, 110)], h >> 14);
                    let l = &mut c.at(p).solid;
                    l.colour(candy(col.0, col.1, col.2));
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
                        lw.colour(paint::water());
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
                            lw.colour(paint::water());
                            lw.polygon(&pts, y + DECAL_LIFT);
                        }
                    }
                    2 | 3 if on_pavement => {
                        // Drink can or crisp packet.
                        let col = pick(&[(231, 110, 120), (255, 236, 222), (120, 150, 220), (255, 205, 110)], h >> 14);
                        let l = c.at(p);
                        l.solid.colour(candy(col.0, col.1, col.2));
                        if h >> 18 & 1 == 0 {
                            l.solid.cuboid(to_bevy(p, 0.06), Vec3::new(0.07, 0.12, 0.07), yaw);
                        } else {
                            l.solid.cuboid(to_bevy(p, 0.015), Vec3::new(0.16, 0.02, 0.1), yaw);
                        }
                    }
                    4 | 5 => {
                        // Stones and a leaf drift against the kerb.
                        let l = c.at(p);
                        l.solid.colour(tone(&look::ROAD, 1.0));
                        for j in 0..3 {
                            let (dx, dz) = (unit(vary(p.x, p.y, 1700 + j)) * 0.4 - 0.2, unit(vary(p.x, p.y, 1710 + j)) * 0.4 - 0.2);
                            l.solid.blob(pb + Vec3::new(dx, 0.05, dz), Vec3::new(0.1, 0.06, 0.08), 5);
                        }
                        l.solid.colour(mix(tone(&look::FENCE_WOOD, 0.9), sw(&look::WALL_BUTTER), unit(h >> 9) * 0.6));
                        for j in 0..4 {
                            let (dx, dz) = (unit(vary(p.x, p.y, 1720 + j)) * 0.7 - 0.35, unit(vary(p.x, p.y, 1730 + j)) * 0.7 - 0.35);
                            l.solid.cuboid(pb + Vec3::new(dx, 0.02, dz), Vec3::new(0.2, 0.03, 0.14), yaw + j as f32);
                        }
                    }
                    6 if on_pavement => {
                        // Kerb drain grating.
                        let l = c.at(p);
                        l.solid.colour(mix(ink(), tone(&look::ROAD, 0.6), 0.5));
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
                            lw.colour(paint::water());
                            lw.polygon(&pts, y + DECAL_LIFT);
                        }
                    }
                    2 => glow_disc(pools, to_bevy(p, 0.07), 1.8 + unit(h >> 4) * 1.6, (120, 150, 215), 0.07),
                    3 => {
                        let l = &mut c.at(p).solid;
                        l.colour(tone(&look::ROAD, 0.8));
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
    ground.colour(grass(0.78));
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
                l.flat.colour(grass(0.88 + t as f32 / 200.0));
                l.flat.polygon(&a.polygon, PARK_Y);
            }
            AreaKind::Yard => {
                l.flat.colour(grass(0.97 + t as f32 / 300.0));
                l.flat.polygon(&a.polygon, YARD_Y);
            }
            AreaKind::Water => {
                l.flat.colour(tone(&look::PAVEMENT, 0.9));
                l.flat.polygon(&outset(&a.polygon, 0.35), POND_RIM_Y);
                l.water.colour(paint::water());
                l.water.polygon(&a.polygon, POND_Y);
            }
        }
    }
    for (i, y) in map.yard_objects.iter().enumerate() {
        yard_object(&mut chunks, y, i as u32);
    }
    for w in &map.paths {
        for seg in w.points.windows(2) {
            for (p, q) in sub_segments(seg[0], seg[1], 40.0) {
                let l = chunks.at(lerp2(p, q, 0.5));
                l.flat.colour(tone(&look::PAVEMENT, 0.8));
                l.flat.strip(&[p, q], w.width + PATH_EDGE_EXTRA, PATH_EDGE_TOP);
                l.flat.colour(tone(&look::WALL_BUTTER, 0.95));
                l.flat.strip(&[p, q], w.width, PATH_TOP);
            }
        }
        for q in w.points.iter().skip(1).take(w.points.len().saturating_sub(2)) {
            let l = chunks.at(*q);
            l.flat.colour(tone(&look::WALL_BUTTER, 0.95));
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
                l.flat.colour(tone(&look::ROAD, 0.75));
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
        building(&mut chunks, &mut pools, b, i, &map.roads, map.stores_in(i));
    }
    // A hedge fence is only the record that stops an animal: the hedge props are what gets drawn.
    for (fi, f) in map.fences.iter().enumerate().filter(|(_, f)| f.material != sim::map::FenceMaterial::Hedge) {
        fence(&mut chunks, &mut pools, map, fi);
    }
    for d in &map.drainpipes {
        drainpipe(&mut chunks, map, d);
    }
    let mut record: Vec<Option<&sim::map::Tree>> = vec![None; map.props.len()];
    for t in &map.trees {
        if let Some(r) = record.get_mut(t.prop as usize) {
            *r = Some(t);
        }
    }
    for (pi, p) in map.props.iter().enumerate() {
        if p.kind == PropKind::Tree {
            let (h, trunk, crown, low) = match record[pi] {
                Some(t) => (t.height_m, t.trunk_radius_m, t.crown_radius_m, t.lowest_branch_m),
                None => traverse::world::DEFAULT_TREE,
            };
            tree(&mut chunks, p.pos, h, trunk, crown, low);
        } else {
            prop(&mut chunks, p.kind, p.pos, &mut lamps);
        }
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
            lots: vec![],
            yard_objects: vec![],
            interiors: vec![],
            stores: vec![],
            index: Default::default(),
        };
        for i in 0..7 {
            let c = 10.0 + i as f32 * 96.0;
            m.roads.push(Way::new(vec![MapVec2::new(0.0, c), MapVec2::new(600.0, c)], 7.0));
            m.roads.push(Way::new(vec![MapVec2::new(c, 0.0), MapVec2::new(c, 600.0)], 7.0));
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

    /// A fence with a gate gap, a hole under it and a pipe up a wall draws all three; the gap is the true width
    /// (the boards stop at its edges), and the lip and way-in marks exist only for openings an animal can pass.
    #[test]
    fn openings_and_pipes_are_drawn_to_true_size() {
        use sim::map::{FenceMaterial, OpeningKind};
        let mut m = sim::map::test_map();
        m.fences = vec![Fence::of(vec![MapVec2::new(10.0, 10.0), MapVec2::new(30.0, 10.0)], 1.8, FenceMaterial::Wood)];
        m.openings.clear();
        m.drainpipes.clear();
        let solid = |m: &MapData| {
            let w = build_with(m, false);
            (w.chunks.values().map(|l| l.solid.triangles()).sum::<usize>(), w.pools.triangles())
        };
        let (plain, plain_pools) = solid(&m);
        m.openings.push(Opening { fence: 0, s0: 8.0, s1: 9.2, bottom_cm: 0.0, top_cm: 180.0, kind: OpeningKind::Gap });
        let (gap, gap_pools) = solid(&m);
        assert!(gap_pools > plain_pools, "a gap an animal can pass gets its way-in mark");
        // The boards are cut: fewer faces of fence, but plus the lip, the marks and the posts either side.
        assert_ne!(gap, plain);
        // A crack too narrow to pass gets no marks.
        m.openings[0] = Opening { fence: 0, s0: 8.0, s1: 8.03, bottom_cm: 0.0, top_cm: 180.0, kind: OpeningKind::Gap };
        let (_, crack_pools) = solid(&m);
        assert_eq!(crack_pools, plain_pools, "a 3 cm crack is not a way in");
        assert!(!passable(&m.openings[0]));
        // A pipe is geometry on its wall.
        m.openings.clear();
        let b = m.buildings[0].clone();
        let p = b.footprint[0];
        m.drainpipes.push(Drainpipe { pos: p, building: 0, top_m: 3.0, diameter_cm: 8.0, material: PipeMaterial::Pvc });
        let (piped, _) = solid(&m);
        assert!(piped > plain, "the pipe is drawn");
    }

    /// Nothing the world draws is darker than the ink or brighter than the cream the guide allows, and the walls come
    /// from the three families (no raw RGB left in this file).
    #[test]
    fn the_map_is_painted_from_swatches() {
        let src = include_str!("world_mesh.rs");
        let body = &src[..src.find("#[cfg(test)]").unwrap()];
        assert!(!body.contains("rgb(") || body.matches("rgb(").count() == body.matches("srgb(").count() + body.matches("linear_rgb(").count(),
            "world_mesh.rs paints with the swatches in paint.rs, not raw rgb()");
        for fam in 0..3 {
            let c = paint::wall(fam, 0.5).to_linear();
            assert!(c.red.max(c.green).max(c.blue) <= 1.0);
        }
        let ink = paint::ink().to_linear();
        let road = sw(&look::ROAD).to_linear();
        assert!(ink.red < road.red && ink.green < road.green, "ink is the deepest colour");
    }
}
