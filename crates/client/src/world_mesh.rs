//! Turns any `MapData` into merged static geometry: the whole neighbourhood is a handful of
//! vertex-coloured meshes (four layers per 100 m chunk), not thousands of entities. A 600 m map
//! therefore costs on the order of a hundred draw calls. Pure data in, pure data out (no ECS),
//! so it is unit-tested without a window.

use std::collections::BTreeMap;

use bevy::prelude::*;
use sim::map::{
    Drainpipe, Opening, PipeMaterial, door_of, is_rectangle, kerb_runs, outset, pitched_roof, prop_yaw, AreaKind, Building, BuildingKind, MapData, PropKind, SurfaceKind,
    FenceMaterial, Vec2 as MapVec2, WallKind, Way, WayKind, YardKind,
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

fn building(c: &mut Chunks, pools: &mut Geo, bd: &Building, idx: usize, map: &MapData) {
    let (roads, stores) = (&map.roads[..], map.stores_in(idx));
    let cen = centroid(&bd.footprint);
    let seed = vary(cen.x, cen.y, 17 + idx as u32);
    // Homes take the colour of what their walls are made of (brick reds and buffs, painted siding, render); other
    // buildings keep the three families in a 14 m checker. Shops and restaurants take the light family.
    // A home, or a building that is part of one (an extension keeps its house's walls), or any other building with
    // masonry, timber or rendered walls (a brick block of flats is brick).
    let home = !matches!(bd.kind, BuildingKind::Shop | BuildingKind::Restaurant | BuildingKind::Shed) && matches!(bd.wall, WallKind::Brick | WallKind::Wood | WallKind::Plaster | WallKind::Stone);
    let fam = match bd.kind {
        BuildingKind::Shop | BuildingKind::Restaurant => 2,
        _ => ((cen.x / 14.0).floor() as i64 + (cen.y / 14.0).floor() as i64 + (seed >> 12 & 1) as i64).rem_euclid(3) as u32,
    };
    let wall_c = if home { paint::facade(bd.wall, seed >> 14, unit(seed >> 3)) } else { paint::wall(fam, unit(seed >> 3)) };
    let dark = shade(wall_c, 0.78);
    let trim = tone(&look::PAVEMENT, 0.96);
    let poly = &bd.footprint;
    let s = if signed_area(poly) > 0.0 { 1.0 } else { -1.0 };
    let h = bd.height;
    let l = c.at(cen);

    // Walls, with a darker plinth.
    l.solid.colour(wall_c);
    l.solid.walls(poly, 0.0, h);
    l.solid.colour(dark);
    l.solid.walls(&outset(poly, 0.04), 0.0, 0.5);
    if home {
        facade_detail(&mut l.solid, poly, h, bd.wall, wall_c, trim, seed);
    }

    // Roof.
    let plan = roof_dress::plan(bd, idx);
    // A pitched roof takes the local roofing (any building); a flat one keeps the quiet variants.
    let roof_c = if pitched_roof(bd).is_some() { paint::roof_for(&map.region, bd.roof.clay_tile, bd.roof.metal, seed >> 20, unit(seed >> 5)) } else { paint::roof_variant(plan.variant, unit(seed >> 5)) };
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
            if home {
                // Courses of shingle or tile: a darker line along every contour of the face, so a roof reads as
                // shingles or tiles and its slope reads from the lines closing up.
                l.solid.colour(shade(roof_c, 0.78));
                roof_courses(&mut l.solid, &part, &roof, 0.3);
                l.solid.colour(roof_c);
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

    // Outbuildings are not little houses: a shed is boarded, with a plank door and a small window; a garage has its
    // garage door on the side that faces the road. Neither gets a house's windows or front door.
    if matches!(bd.kind, BuildingKind::Shed | BuildingKind::Garage) {
        outbuilding(c, bd, idx, roads, wall_c, trim, seed);
        return;
    }
    // The door faces the nearest road (or the longest wall when there is none).
    let n = poly.len();
    let door_at = door_of(bd, roads);
    let door_edge = door_at.map(|d| d.edge);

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
        // Where along this wall the door is (as `door_of` puts it, so the step and the people use the same spot).
        let door_s = door_at.filter(|_| is_door).map_or(len * 0.5, |dd| (dd.at.x - a.x) * ux + (dd.at.y - a.y) * uy);
        // A garage door where a driveway meets this wall (and not over the front door).
        let garage = if home && h >= 2.5 { garage_span(map, a, b, (ox, oy)) } else { None }
            .filter(|&(g0, g1)| !(is_door && g0 < len * 0.5 + 0.9 && g1 > len * 0.5 - 0.9));
        if let Some((g0, g1)) = garage {
            garage_door(&mut c.at(cen).solid, &at, g0, g1, yaw, trim, seed);
        }
        for k in 0..cols {
            let mut d = len * (k as f32 + 0.5) / cols as f32;
            // Beside an off-centre door, the ground-floor window moves into the wall's larger free part.
            if is_door && (door_s - len * 0.5).abs() > 0.5 && (d - door_s).abs() < 1.6 {
                let far = if door_s < len * 0.5 { (door_s + 0.6 + len - 0.3) * 0.5 } else { (0.3 + door_s - 0.6) * 0.5 };
                d = far;
            }
            for row in 0..storeys {
                let y = 1.7 + row as f32 * 2.9;
                if y + 0.7 > h - 0.2 {
                    continue;
                }
                if is_door && row == 0 && (d - door_s).abs() < 1.1 {
                    continue;
                }
                if row == 0 && garage.is_some_and(|(g0, g1)| d > g0 - 0.7 && d < g1 + 0.7) {
                    continue;
                }
                let sh = vary(a.x + d, a.y + y, 31 + idx as u32);
                let lit = sh % 100 < 52;
                let p = to_bevy(at(d, 0.03), y);
                let (ww, wh) = (1.1_f32.min(len * 0.6), 1.2);
                let l = c.at(cen);
                if home {
                    window_dress(&mut l.solid, &at, d, y, ww, wh, yaw, bd.wall, &map.region, trim, seed);
                }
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
            let d = door_s;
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
        }
    }
}

/// A shed's boards, door and window, or a garage's door, on the walls of `bd` (whose walls and roof are drawn).
fn outbuilding(c: &mut Chunks, bd: &Building, idx: usize, roads: &[Way], wall_c: Color, trim: Color, seed: u32) {
    let poly = &bd.footprint;
    let cen = centroid(poly);
    let l = c.at(cen);
    let g = &mut l.solid;
    let s = if signed_area(poly) > 0.0 { 1.0 } else { -1.0 };
    let n = poly.len();
    // The front: the wall nearest a road for a garage; for a shed, the longest wall.
    let front = if bd.kind == BuildingKind::Garage {
        door_of(bd, roads).map(|d| d.edge)
    } else {
        (0..n).max_by(|&i, &j| {
            let li = (poly[(i + 1) % n].x - poly[i].x).hypot(poly[(i + 1) % n].y - poly[i].y);
            let lj = (poly[(j + 1) % n].x - poly[j].x).hypot(poly[(j + 1) % n].y - poly[j].y);
            li.total_cmp(&lj)
        })
    };
    let h = bd.height;
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + 1) % n]);
        let len = (b.x - a.x).hypot(b.y - a.y);
        if len < 0.8 {
            continue;
        }
        let (ux, uy) = ((b.x - a.x) / len, (b.y - a.y) / len);
        let (ox, oy) = (uy * s, -ux * s);
        let yaw = uy.atan2(ux);
        let at = |d: f32, out: f32| MapVec2::new(a.x + ux * d + ox * out, a.y + uy * d + oy * out);
        if bd.kind == BuildingKind::Shed {
            // Vertical boards.
            g.colour(shade(wall_c, 0.82));
            let k = (len / 0.15) as i32;
            for j in 1..k {
                g.cuboid(to_bevy(at(len * j as f32 / k as f32, 0.012), h * 0.5), Vec3::new(0.02, h, 0.02), yaw);
            }
        }
        if Some(i) != front {
            continue;
        }
        if bd.kind == BuildingKind::Garage && len >= 2.6 && h >= 2.2 {
            let w = if len >= 5.6 { 4.9 } else { (len - 0.4).min(2.7) };
            garage_door(g, &at, len * 0.5 - w * 0.5, len * 0.5 + w * 0.5, yaw, trim, seed);
        } else if bd.kind == BuildingKind::Shed {
            // A plank door off-centre and a small four-pane window.
            let dd = len * 0.3;
            g.colour(shade(wall_c, 0.7));
            g.cuboid(to_bevy(at(dd, 0.03), 0.95), Vec3::new(0.8, 1.9_f32.min(h - 0.1), 0.04), yaw);
            g.colour(trim);
            g.cuboid(to_bevy(at(dd, 0.05), 0.95), Vec3::new(0.84, 0.05, 0.03), yaw + 0.6);
            if len >= 2.0 {
                g.colour(trim);
                g.cuboid(to_bevy(at(len * 0.72, 0.03), (h * 0.62).min(1.5)), Vec3::new(0.62, 0.48, 0.04), yaw);
                g.colour(sw(&look::WINDOW_GLASS));
                g.cuboid(to_bevy(at(len * 0.72, 0.045), (h * 0.62).min(1.5)), Vec3::new(0.5, 0.38, 0.03), yaw);
            }
        }
    }
    let _ = idx;
}

/// Thin strips along the contours of one planar roof face (`part`, in plan) every `step` metres of height.
fn roof_courses(g: &mut Geo, part: &[MapVec2], roof: &sim::map::PitchedRoof, step: f32) {
    let hs: Vec<f32> = part.iter().map(|p| roof.height_at(*p)).collect();
    let (lo, hi) = hs.iter().fold((f32::MAX, f32::MIN), |(a, b), &h| (a.min(h), b.max(h)));
    if hi - lo < 0.3 {
        return;
    }
    let n = part.len();
    let mut z = lo + step * 0.6;
    while z < hi - 0.08 {
        let mut pts = Vec::new();
        for i in 0..n {
            let (h0, h1) = (hs[i], hs[(i + 1) % n]);
            if (h0 - z) * (h1 - z) < 0.0 {
                let t = (z - h0) / (h1 - h0);
                pts.push(lerp2(part[i], part[(i + 1) % n], t));
            }
        }
        if pts.len() >= 2 {
            let (a, b) = (pts[0], pts[1]);
            let len = (b.x - a.x).hypot(b.y - a.y);
            if len > 0.3 {
                g.cuboid(to_bevy(lerp2(a, b, 0.5), z + 0.02), Vec3::new(len - 0.1, 0.035, 0.06), (b.y - a.y).atan2(b.x - a.x));
            }
        }
        z += step;
    }
}

/// Surface detail that says what a home's walls are made of, in colour and thin strips (no texture): brick gets pale
/// mortar courses, lap siding a shadow line under every board and pale corner boards, stone a few odd-toned blocks.
/// Render stays smooth.
fn facade_detail(g: &mut Geo, poly: &[MapVec2], h: f32, wall: WallKind, wall_c: Color, trim: Color, seed: u32) {
    let s = if signed_area(poly) > 0.0 { 1.0 } else { -1.0 };
    let n = poly.len();
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + 1) % n]);
        let len = (b.x - a.x).hypot(b.y - a.y);
        if len < 0.5 {
            continue;
        }
        let (ux, uy) = ((b.x - a.x) / len, (b.y - a.y) / len);
        let (ox, oy) = (uy * s, -ux * s);
        let yaw = uy.atan2(ux);
        let mid = |out: f32| MapVec2::new((a.x + b.x) * 0.5 + ox * out, (a.y + b.y) * 0.5 + oy * out);
        match wall {
            WallKind::Wood => {
                g.colour(shade(wall_c, 0.8));
                let mut y = 0.62;
                while y < h - 0.1 {
                    g.cuboid(to_bevy(mid(0.012), y), Vec3::new(len, 0.025, 0.024), yaw);
                    y += 0.24;
                }
                // Corner board at the start of every wall.
                g.colour(trim);
                g.cuboid(to_bevy(MapVec2::new(a.x + ox * 0.03 + ux * 0.07, a.y + oy * 0.03 + uy * 0.07), h * 0.5), Vec3::new(0.14, h, 0.06), yaw);
            }
            WallKind::Brick => {
                // Close, faint mortar courses (flat strips just off the face: two triangles each), so the wall reads as
                // brick and not as boards, over a darker plinth of engineering brick at the foot.
                let out = Vec3::new(ox, 0.0, -oy);
                let at = |t: f32, y: f32, off: f32| to_bevy(MapVec2::new(a.x + ux * t + ox * off, a.y + uy * t + oy * off), y);
                g.colour(shade(wall_c, 0.78));
                g.quad(at(0.0, 0.0, 0.012), at(len, 0.0, 0.012), at(len, 0.42, 0.012), at(0.0, 0.42, 0.012), out);
                g.colour(mix(wall_c, trim, 0.2));
                let mut y = 0.5;
                while y < h - 0.12 {
                    g.quad(at(0.0, y, 0.008), at(len, y, 0.008), at(len, y + 0.022, 0.008), at(0.0, y + 0.022, 0.008), out);
                    y += 0.2;
                }
            }
            WallKind::Stone => {
                for k in 0..((len * h / 3.0) as u32).min(14) {
                    let hv = vary(a.x + k as f32, a.y + i as f32, seed);
                    let (d, y) = (unit(hv) * len, 0.6 + unit(hv >> 8) * (h - 1.0).max(0.1));
                    g.colour(mix(wall_c, if hv >> 16 & 1 == 0 { trim } else { shade(wall_c, 0.8) }, 0.3));
                    let p = MapVec2::new(a.x + ux * d + ox * 0.01, a.y + uy * d + oy * 0.01);
                    g.cuboid(to_bevy(p, y), Vec3::new(0.5 + unit(hv >> 4) * 0.4, 0.28, 0.02), yaw);
                }
            }
            _ => {}
        }
    }
}

/// A home's window surround: a pale frame (brick gets a darker header course above it) and, on some houses, a pair of
/// shutters in a strong colour (dark greens and blues in North America, pastels on the Continent).
#[allow(clippy::too_many_arguments)]
fn window_dress(g: &mut Geo, at: &dyn Fn(f32, f32) -> MapVec2, d: f32, y: f32, ww: f32, wh: f32, yaw: f32, wall: WallKind, region: &str, trim: Color, seed: u32) {
    g.colour(trim);
    g.cuboid(to_bevy(at(d, 0.025), y), Vec3::new(ww + 0.18, wh + 0.18, 0.05), yaw);
    if wall == WallKind::Brick {
        g.colour(mix(trim, tone(&look::WALL_CORAL, 0.55), 0.7));
        g.cuboid(to_bevy(at(d, 0.03), y + wh * 0.5 + 0.17), Vec3::new(ww + 0.3, 0.16, 0.06), yaw);
    }
    let shutters = match region {
        "na_east" => seed >> 22 & 3 == 0,
        "na_west" => seed >> 22 & 7 == 0,
        "europe_central" => wall == WallKind::Plaster && seed >> 22 & 1 == 0,
        _ => false,
    };
    if shutters && ww >= 0.9 {
        let col = if region == "europe_central" {
            pick(&[candy(120, 160, 200), candy(130, 180, 150), candy(190, 170, 220), candy(230, 220, 200)], seed >> 24)
        } else {
            pick(
                &[mix(ink(), tone(&look::GRASS_SHADE, 0.5), 0.5), mix(ink(), tone(&look::WALL_PERIWINKLE, 0.5), 0.45), shade(tone(&look::WALL_CORAL, 0.45), 1.0), mix(ink(), tone(&look::ROAD, 0.5), 0.4)],
                seed >> 24,
            )
        };
        g.colour(col);
        for sgn in [-1.0f32, 1.0] {
            g.cuboid(to_bevy(at(d + sgn * (ww * 0.5 + 0.3), 0.04), y), Vec3::new(0.42, wh + 0.1, 0.04), yaw);
        }
    }
}

/// Where along wall `a`-`b` (outward normal `out`) a driveway meets it wide enough for a garage door: the run of the
/// wall with driveway paving just outside it, as (start, end) metres from `a`, at least 2.4 m and at most 5.4 m.
fn garage_span(map: &MapData, a: MapVec2, b: MapVec2, out: (f32, f32)) -> Option<(f32, f32)> {
    let len = (b.x - a.x).hypot(b.y - a.y);
    if len < 3.0 {
        return None;
    }
    let (ux, uy) = ((b.x - a.x) / len, (b.y - a.y) / len);
    let (lo, hi) = (MapVec2::new(a.x.min(b.x) - 2.0, a.y.min(b.y) - 2.0), MapVec2::new(a.x.max(b.x) + 2.0, a.y.max(b.y) + 2.0));
    let drives: Vec<&sim::map::YardObject> = map
        .yard_objects
        .iter()
        .filter(|y| y.kind == YardKind::Driveway)
        .filter(|y| {
            let (p, q) = sim::map::bbox(&y.outline);
            p.x <= hi.x && q.x >= lo.x && p.y <= hi.y && q.y >= lo.y
        })
        .collect();
    if drives.is_empty() {
        return None;
    }
    let step = 0.3;
    let (mut best, mut cur): ((f32, f32), Option<f32>) = ((0.0, 0.0), None);
    let mut d = 0.3;
    while d <= len - 0.3 + 1e-3 {
        let p = MapVec2::new(a.x + ux * d + out.0 * 0.9, a.y + uy * d + out.1 * 0.9);
        let on = drives.iter().any(|y| inside_poly(p, &y.outline));
        match (on, cur) {
            (true, None) => cur = Some(d),
            (false, Some(s0)) => {
                if d - step - s0 > best.1 - best.0 {
                    best = (s0, d - step);
                }
                cur = None;
            }
            _ => {}
        }
        d += step;
    }
    if let Some(s0) = cur {
        if len - 0.3 - s0 > best.1 - best.0 {
            best = (s0, len - 0.3);
        }
    }
    let w = best.1 - best.0;
    if w < 2.4 {
        return None;
    }
    // One door for one car (2.7 m) or two (4.9 m), centred on the paving.
    let door = if w >= 4.6 { 4.9f32.min(w + 0.3) } else { 2.7f32.min(w + 0.3) };
    let m = (best.0 + best.1) * 0.5;
    Some(((m - door * 0.5).max(0.25), (m + door * 0.5).min(len - 0.25)))
}

/// A sectional garage door from `g0` to `g1` along the wall: a pale panelled door under a trim surround, with the
/// panel seams as darker lines and a row of small windows along the top.
fn garage_door(g: &mut Geo, at: &dyn Fn(f32, f32) -> MapVec2, g0: f32, g1: f32, yaw: f32, trim: Color, seed: u32) {
    let (w, hh) = (g1 - g0, 2.15);
    let m = (g0 + g1) * 0.5;
    let col = pick(&[tone(&look::PAVEMENT, 0.93), tone(&look::PAVEMENT, 0.93), mix(tone(&look::FENCE_WOOD, 0.75), tone(&look::PAVEMENT, 0.8), 0.3), tone(&look::ROAD, 0.85)], seed >> 26);
    g.colour(trim);
    g.cuboid(to_bevy(at(m, 0.03), hh * 0.5 + 0.06), Vec3::new(w + 0.24, hh + 0.12, 0.06), yaw);
    g.colour(col);
    g.cuboid(to_bevy(at(m, 0.06), hh * 0.5), Vec3::new(w, hh, 0.06), yaw);
    g.colour(shade(col, 0.78));
    for k in 1..4 {
        g.cuboid(to_bevy(at(m, 0.095), hh * k as f32 / 4.0), Vec3::new(w - 0.04, 0.03, 0.02), yaw);
    }
    g.colour(sw(&look::WINDOW_GLASS));
    let panes = ((w / 0.7) as i32).max(2);
    for k in 0..panes {
        let d = g0 + w * (k as f32 + 0.5) / panes as f32;
        g.cuboid(to_bevy(at(d, 0.095), hh * 0.87), Vec3::new(w / panes as f32 * 0.6, 0.18, 0.02), yaw);
    }
}

/// Overhead wires between neighbouring utility poles: each pole is strung to its two nearest within 48 m, three
/// sagging lines from the cross-arm insulators. High overhead, so nothing on the ground meets them.
fn overhead_wires(c: &mut Chunks, map: &MapData) {
    let poles: Vec<MapVec2> = map.props.iter().filter(|p| p.kind == PropKind::UtilityPole).map(|p| p.pos).collect();
    let mut pairs: Vec<(usize, usize)> = Vec::new();
    for (i, a) in poles.iter().enumerate() {
        let mut near: Vec<(f32, usize)> = poles.iter().enumerate().filter(|(j, _)| *j != i).map(|(j, b)| ((b.x - a.x).hypot(b.y - a.y), j)).filter(|(d, _)| *d < 48.0).collect();
        near.sort_by(|x, y| x.0.total_cmp(&y.0));
        for &(_, j) in near.iter().take(2) {
            let pr = (i.min(j), i.max(j));
            if !pairs.contains(&pr) {
                pairs.push(pr);
            }
        }
    }
    let wire = mix(ink(), tone(&look::ROAD, 0.5), 0.3);
    for (i, j) in pairs {
        let (a, b) = (poles[i], poles[j]);
        let l = c.at(lerp2(a, b, 0.5));
        l.solid.colour(wire);
        let len = (b.x - a.x).hypot(b.y - a.y).max(0.1);
        let side = MapVec2::new(-(b.y - a.y) / len, (b.x - a.x) / len);
        for k in [-0.95f32, 0.0, 0.95] {
            let off = |p: MapVec2| MapVec2::new(p.x + side.x * k * 0.3, p.y + side.y * k * 0.3);
            let n = 6;
            let pt = |t: f32| {
                let q = lerp2(off(a), off(b), t);
                to_bevy(q, 8.6 - 4.0 * t * (1.0 - t) * (0.25 + len * 0.006))
            };
            for s in 0..n {
                let (p0, p1) = (pt(s as f32 / n as f32), pt((s + 1) as f32 / n as f32));
                let m = (p0 + p1) * 0.5;
                let d = p1 - p0;
                let yaw = (-d.z).atan2(d.x);
                let pitch = d.y.atan2(d.x.hypot(d.z));
                let rot = Quat::from_rotation_y(yaw) * Quat::from_rotation_z(pitch);
                let mut g = Geo::default();
                g.colour(wire);
                g.cuboid(Vec3::ZERO, Vec3::new(d.length(), 0.025, 0.025), 0.0);
                l.solid.append_transformed(&g, &Transform::from_translation(m).with_rotation(rot));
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
                if w.verge_m <= 0.01 && w.walk_sides == sim::map::WalkSides::Both {
                    l.flat.strip(&[p, q], w.width + 2.0 * w.walk_m, PAVEMENT_TOP);
                } else {
                    let off = w.width * 0.5 + w.verge_m + w.walk_m * 0.5;
                    // sgn 1 is the left of the way's direction.
                    for sgn in [1.0f32, -1.0] {
                        if w.walk_on(sgn > 0.0) <= 0.0 {
                            continue;
                        }
                        let o = |v: MapVec2| MapVec2::new(v.x - uy * off * sgn, v.y + ux * off * sgn);
                        l.flat.strip(&[o(p), o(q)], w.walk_m, PAVEMENT_TOP);
                    }
                }
            }
            l.flat.colour(tone(&look::ROAD, 0.7));
            l.flat.strip(&[p, q], w.width, ASPHALT_TOP);
            let plen = ((q.x - p.x).powi(2) + (q.y - p.y).powi(2)).sqrt();
            // The local road markings (5 mm of paint: its top is 5 mm above the tarmac). North America: no centre
            // line on a residential street, a double yellow on a wider one. Britain, the Continent, Australia: a dashed
            // white centre line. Britain also: double yellow lines along both kerbs near each end (junction no-parking).
            let (pdx, pdy) = ((q.x - p.x) / plen, (q.y - p.y) / plen);
            let paint_at = |l: &mut Layers, s: f32, off: f32, len: f32, wid: f32| {
                let m = MapVec2::new(p.x + pdx * s - pdy * off, p.y + pdy * s + pdx * off);
                l.flat.cuboid(to_bevy(m, ASPHALT_TOP + 0.0025), Vec3::new(len, 0.005, wid), yaw);
            };
            let white = tone(&look::PAVEMENT, 1.0);
            let yellow = candy(250, 206, 70);
            match map.region.as_str() {
                "na_east" | "na_west" => {
                    if w.width >= 10.0 && kind == WayKind::Road {
                        l.flat.colour(yellow);
                        for off in [-0.1f32, 0.1] {
                            paint_at(l, plen * 0.5, off, plen, 0.1);
                        }
                    }
                }
                "uk_ireland" | "europe_central" | "au_east" | "au_south" | "nz" => {
                    if w.width >= 6.0 && kind == WayKind::Road {
                        l.flat.colour(white);
                        let (dash, gap) = if map.region == "uk_ireland" { (2.0, 4.0) } else { (3.0, 6.0) };
                        let mut d = 0.0;
                        while d + dash < plen {
                            paint_at(l, d + dash * 0.5, 0.0, dash, 0.1);
                            d += dash + gap;
                        }
                    }
                    if map.region == "uk_ireland" && kind == WayKind::Road {
                        // Double yellows within 10 m of the way's ends (its junctions).
                        // Distance along the whole way to this piece's start: the earlier segments, then this one up to p.
                        let s_start: f32 = w.points.windows(2).take(si).map(|sg| (sg[1].x - sg[0].x).hypot(sg[1].y - sg[0].y)).sum::<f32>() + (p.x - a.x).hypot(p.y - a.y);
                        let total: f32 = w.points.windows(2).map(|sg| (sg[1].x - sg[0].x).hypot(sg[1].y - sg[0].y)).sum();
                        let near_end = |s: f32| s + s_start < 10.0 || total - (s + s_start) < 10.0;
                        l.flat.colour(yellow);
                        let mut s = 0.0;
                        while s < plen {
                            let e = (s + 1.0).min(plen);
                            if near_end((s + e) * 0.5) {
                                for side in [-1.0f32, 1.0] {
                                    for k in [0.25f32, 0.4] {
                                        paint_at(l, (s + e) * 0.5, side * (w.width * 0.5 - k), e - s, 0.08);
                                    }
                                }
                            }
                            s = e;
                        }
                    }
                }
                _ => {
                    if w.width >= 5.0 {
                        l.flat.colour(tone(&look::WALL_BUTTER, 1.0));
                        let mut d = 0.0;
                        while d + 1.6 < plen {
                            paint_at(l, d + 0.8, 0.0, 1.6, 0.14);
                            d += 4.0;
                        }
                    }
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
        if w.walk_m > 0.0 && w.verge_m <= 0.01 && w.walk_sides == sim::map::WalkSides::Both {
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
    let galv = mix(tone(&look::ROAD, 1.0), tone(&look::PAVEMENT, 0.9), 0.3);
    let iron = mix(ink(), tone(&look::GRASS_SHADE, 0.5), 0.25);
    let brick = candy(184, 102, 84);
    let stone = mix(tone(&look::ROAD, 0.95), tone(&look::WALL_BUTTER, 0.9), 0.4);
    // A clipped hedge is a deep leaf green (privet, laurel, box), not a teal wall: the shade swatch pulled toward the canopy.
    let hedge_c = mix(tone(&look::GRASS_SHADE, 0.9 + unit(vary(f.points[0].x, f.points[0].y, 7)) * 0.12), tone(&look::CANOPY, 0.78), 0.5);
    let fh = vary(f.points[0].x, f.points[0].y, 13 + fi as u32);
    // On the Continent and in Australia most masonry lot walls are rendered; elsewhere a stone wall is stone.
    // A North American "stone" lot wall is a painted concrete-block wall (the desert Southwest's back-yard walls).
    let rendered = (matches!(map.region.as_str(), "europe_central" | "au_east" | "au_south") && fh % 3 != 0) || matches!(map.region.as_str(), "na_west" | "na_east");
    let render_c = paint::facade(WallKind::Plaster, fh >> 5, unit(fh >> 9));
    let hedge_top = mix(tone(&look::GRASS_SHADE, 1.05), sw(&look::CANOPY), 0.65);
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
                match f.material {
                    FenceMaterial::ChainLink => {
                        // Diamond mesh: thin galvanised wires at 45 degrees both ways, 16 cm apart, and a bottom wire.
                        let pt = |s: f32, y: f32| to_bevy(lerp2(p, q, ((s - s0) / plen).clamp(0.0, 1.0)), y);
                        let nrm = Vec3::new(-yaw.sin(), 0.0, -yaw.cos());
                        g.colour(galv);
                        let hgt = y1 - y0;
                        let mut c = -hgt;
                        while c < plen {
                            for dir in [1.0f32, -1.0] {
                                // Along +45: s = c + (y - y0); along -45: s = plen - c - (y - y0) (mirrored).
                                let (ys, ye) = ((-c).max(0.0), (plen - c).min(hgt));
                                if ye - ys > 0.02 {
                                    let sa = |yy: f32| if dir > 0.0 { s0 + c + yy } else { s1 - c - yy };
                                    let (a0, a1) = (pt(sa(ys), y0 + ys), pt(sa(ye), y0 + ye));
                                    let up = Vec3::Y * 0.014;
                                    g.quad(a0, a1, a1 + up, a0 + up, nrm);
                                    g.quad(a0, a1, a1 + up, a0 + up, -nrm);
                                }
                            }
                            c += 0.16;
                        }
                        g.cuboid(to_bevy(lerp2(p, q, 0.5), y0 + 0.03), Vec3::new(plen, 0.015, 0.015), yaw);
                    }
                    FenceMaterial::Metal => {
                        // Railings: dark bars 11 cm apart between a bottom and a top rail.
                        g.colour(iron);
                        for ry in [y0 + 0.08, y1 - 0.06] {
                            g.cuboid(to_bevy(lerp2(p, q, 0.5), ry), Vec3::new(plen, 0.04, 0.03), yaw);
                        }
                        let m = (plen / 0.13).floor().max(1.0) as i32;
                        for j in 0..m {
                            let at_s = lerp2(p, q, (j as f32 + 0.5) / m as f32);
                            g.cuboid(to_bevy(at_s, (y0 + y1) * 0.5), Vec3::new(0.022, y1 - y0, 0.022), yaw);
                        }
                    }
                    FenceMaterial::Stone if rendered => {
                        // A rendered block wall (the French "mur enduit"): smooth render in the local cream or ochre.
                        g.colour(render_c);
                        g.cuboid(to_bevy(lerp2(p, q, 0.5), (y0 + y1) * 0.5), Vec3::new(plen, y1 - y0, 0.2), yaw);
                        g.colour(shade(render_c, 0.85));
                        g.cuboid(to_bevy(lerp2(p, q, 0.5), y0 + 0.12), Vec3::new(plen, 0.24, 0.215), yaw);
                    }
                    FenceMaterial::Brick | FenceMaterial::Stone => {
                        let solid_c = if f.material == FenceMaterial::Brick { brick } else { stone };
                        g.colour(solid_c);
                        g.cuboid(to_bevy(lerp2(p, q, 0.5), (y0 + y1) * 0.5), Vec3::new(plen, y1 - y0, 0.22), yaw);
                        if f.material == FenceMaterial::Brick {
                            g.colour(mix(solid_c, cap_c, 0.4));
                            let mut ry = y0 + 0.3;
                            while ry < y1 - 0.1 {
                                g.cuboid(to_bevy(lerp2(p, q, 0.5), ry), Vec3::new(plen, 0.015, 0.23), yaw);
                                ry += 0.3;
                            }
                        } else {
                            for j in 0..((plen * (y1 - y0) * 2.0) as i32).min(12) {
                                let hv = vary(p.x + j as f32, p.y, fi as u32);
                                g.colour(mix(solid_c, if hv & 1 == 0 { cap_c } else { shade(solid_c, 0.8) }, 0.35));
                                let at_s = lerp2(p, q, unit(hv >> 3));
                                g.cuboid(to_bevy(at_s, y0 + unit(hv >> 9) * (y1 - y0)), Vec3::new(0.4, 0.22, 0.23), yaw);
                            }
                        }
                    }
                    FenceMaterial::Hedge => {
                        // A clipped hedge: a leafy body the fence's full height and 0.8 m thick, with a lumpy top and
                        // sides so it reads as leaves, not a box.
                        let thick = 0.8;
                        let top = y1.max(y0 + 0.3);
                        g.colour(hedge_c);
                        g.cuboid(to_bevy(lerp2(p, q, 0.5), (y0 + top - 0.12) * 0.5), Vec3::new(plen, top - 0.12 - y0, thick), yaw);
                        let m = (plen / 0.55).ceil().max(1.0) as i32;
                        let nrm = Vec3::new(-yaw.sin(), 0.0, -yaw.cos());
                        for j in 0..m {
                            let at_s = lerp2(p, q, (j as f32 + 0.5) / m as f32);
                            let hv = vary(at_s.x, at_s.y, 71 + fi as u32);
                            g.colour(mix(hedge_c, hedge_top, 0.4 + unit(hv) * 0.6));
                            g.blob(to_bevy(at_s, top - 0.12), Vec3::new(0.36, 0.16 + unit(hv >> 4) * 0.08, thick * 0.5), 5);
                            // Both faces broken up by leaf masses at two or three heights, so the hedge reads as leaves
                            // from the side and not as a flat green slab.
                            let rows = ((top - y0) / 0.6).ceil().max(1.0) as i32;
                            for side in [-1.0f32, 1.0] {
                                for r in 0..rows {
                                    let hv2 = vary(at_s.x + r as f32, at_s.y + side, 91 + fi as u32);
                                    let y = y0 + 0.3 + (r as f32 + unit(hv2) * 0.5) * (top - y0 - 0.4).max(0.1) / rows as f32;
                                    g.colour(mix(hedge_c, hedge_top, 0.15 + unit(hv2 >> 5) * 0.45));
                                    let off = Vec3::new(-yaw.sin(), 0.0, -yaw.cos()) * 0.0;
                                    let _ = off;
                                    g.blob(to_bevy(at_s, y) + nrm * side * thick * 0.46, Vec3::new(0.34 + unit(hv2 >> 9) * 0.12, 0.3, 0.12), 5);
                                }
                            }
                        }
                    }
                    _ if height >= 1.5 => {
                        g.colour(wood);
                        g.cuboid(to_bevy(lerp2(p, q, 0.5), (y0 + y1) * 0.5), Vec3::new(plen, y1 - y0, 0.06), yaw);
                        // Board seams, so a privacy fence reads as boards and not a slab.
                        g.colour(wood_alt);
                        let m = (plen / 0.15).floor() as i32;
                        for j in 1..m {
                            let at_s = lerp2(p, q, j as f32 / m as f32);
                            g.cuboid(to_bevy(at_s, (y0 + y1) * 0.5), Vec3::new(0.02, y1 - y0, 0.065), yaw);
                        }
                    }
                    _ => {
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
                }
            };
            let post_at = |g: &mut Geo, s: f32| match f.material {
                FenceMaterial::Hedge => {}
                FenceMaterial::ChainLink => {
                    g.colour(galv);
                    g.lathe(to_bevy(at(s), 0.0), &[(0.03, 0.0), (0.03, height)], 6);
                }
                FenceMaterial::Metal => {
                    g.colour(iron);
                    g.cuboid(to_bevy(at(s), height * 0.5), Vec3::new(0.06, height, 0.06), 0.0);
                }
                FenceMaterial::Stone if rendered => {}
                FenceMaterial::Brick | FenceMaterial::Stone => {
                    // A pier a little proud of the wall.
                    g.colour(if f.material == FenceMaterial::Brick { shade(brick, 0.92) } else { stone });
                    g.cuboid(to_bevy(at(s), height * 0.5), Vec3::new(0.34, height + 0.05, 0.3), yaw);
                }
                _ => {
                    g.colour(post);
                    g.cuboid(to_bevy(at(s), (height - CAP) * 0.5), Vec3::new(0.1, height - CAP, 0.1), 0.0);
                }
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
                // A shut garden gate in a wall (a full-width hole low under it): a painted timber or iron gate, a little
                // lower than the wall, not more wall.
                let gate = o.kind == sim::map::OpeningKind::Hole && o.width_cm() >= 90.0 && o.bottom_cm < 1.0 && matches!(f.material, FenceMaterial::Brick | FenceMaterial::Stone | FenceMaterial::Metal);
                if gate {
                    let gc = pick(&[mix(ink(), tone(&look::GRASS_SHADE, 0.5), 0.45), mix(ink(), tone(&look::ROAD, 0.5), 0.4), tone(&look::PAVEMENT, 0.95), tone(&look::FENCE_WOOD, 0.85)], vary(c0, fi as f32, 9));
                    let (p, q) = (at(c0), at(c1));
                    l.solid.colour(gc);
                    let top = (height - 0.05).max(hi + 0.3);
                    for ry in [hi + 0.05, top - 0.04] {
                        l.solid.cuboid(to_bevy(lerp2(p, q, 0.5), ry), Vec3::new(c1 - c0 - 0.04, 0.05, 0.04), yaw);
                    }
                    let bars = ((c1 - c0) / 0.12) as i32;
                    for j in 0..bars {
                        let at_s = lerp2(p, q, (j as f32 + 0.5) / bars as f32);
                        l.solid.cuboid(to_bevy(at_s, (hi + top) * 0.5), Vec3::new(0.045, top - hi, 0.03), yaw);
                    }
                } else if hi < body {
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
                let gate = o.kind == sim::map::OpeningKind::Hole && o.width_cm() >= 90.0 && o.bottom_cm < 1.0 && matches!(f.material, FenceMaterial::Brick | FenceMaterial::Stone | FenceMaterial::Metal);
                if o.top_cm / 100.0 >= body - 0.01 || gate {
                    if c0 > cur {
                        cap_runs.push((cur, c0));
                    }
                    cur = c1.max(cur);
                }
            }
            if sb > cur {
                cap_runs.push((cur, sb));
            }
            for (s0, s1) in cap_runs.into_iter().filter(|_| f.material != FenceMaterial::Hedge) {
                let (col, wide) = match f.material {
                    FenceMaterial::ChainLink => (galv, 0.05),
                    FenceMaterial::Metal => (iron, 0.05),
                    FenceMaterial::Brick | FenceMaterial::Stone => (tone(&look::PAVEMENT, 0.85), 0.3),
                    _ => (cap_c, FENCE_TOP_HALF_WIDTH * 2.0),
                };
                l.solid.colour(col);
                l.solid.cuboid(to_bevy(at((s0 + s1) * 0.5), height - CAP * 0.5), Vec3::new(s1 - s0, CAP, wide), yaw);
            }
            // Posts inside the solid runs (2 m for boards and railings, 3 m for chain link and wall piers), and one on
            // each side of every opening.
            let spacing = if matches!(f.material, FenceMaterial::ChainLink | FenceMaterial::Brick | FenceMaterial::Stone) { 3.0 } else { 2.0 };
            for (s0, s1) in solid_runs {
                let m = ((s1 - s0) / spacing).ceil().max(1.0) as i32;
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
            for &(_, _, o) in &cuts {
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
        YardKind::Pool if y.height_m > 0.5 => {
            // An above-ground pool: a resin or steel wall with the water a hand below its rim.
            l.solid.colour(tone(&look::PAVEMENT, 0.8));
            l.solid.walls(o, 0.0, y.height_m);
            l.water.colour(paint::water());
            l.water.polygon(&outset(o, -0.08), y.height_m - 0.12);
        }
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
            // A small raised bed is a flower box: a row of blooms in one or two colours.
            if y.kind == YardKind::RaisedBed && signed_area(o).abs() < 1.2 {
                let blooms = [candy(255, 214, 110), candy(255, 130, 140), candy(214, 160, 240), candy(255, 245, 235), candy(255, 160, 90)];
                let (lo, hi) = sim::map::bbox(o);
                let long_x = hi.x - lo.x >= hi.y - lo.y;
                for q in 0..5 {
                    let t = (q as f32 + 0.5) / 5.0;
                    let p = if long_x { MapVec2::new(lo.x + (hi.x - lo.x) * t, cen.y) } else { MapVec2::new(cen.x, lo.y + (hi.y - lo.y) * t) };
                    l.solid.colour(sw(&look::CANOPY));
                    l.solid.blob(to_bevy(p, top + 0.08), Vec3::new(0.16, 0.12, 0.16), 5);
                    l.solid.colour(pick(&blooms, seed >> (q * 3) & 0xff));
                    l.solid.blob(to_bevy(p, top + 0.2), Vec3::splat(0.08), 4);
                }
                return;
            }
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
        YardKind::Shrub => {
            // Two or three overlapping leafy masses filling the outline to its height: the body an animal goes round.
            let r = (signed_area(o).abs() / std::f32::consts::PI).sqrt().max(0.2);
            let h = y.height_m.max(0.3);
            let t = unit(seed >> 3) * 0.16;
            let conifer = seed % 5 == 0;
            l.solid.colour(if conifer { mix(tone(&look::CANOPY, 0.78), tone(&look::GRASS_SHADE, 0.9), 0.55) } else { tone(&look::CANOPY, 0.8 + t) });
            if conifer {
                // A clipped column (arborvitae, juniper): a tall rounded cone.
                l.solid.lathe(to_bevy(cen, 0.0), &[(r * 0.8, 0.0), (r, h * 0.25), (r * 0.75, h * 0.75), (0.0, h * 1.25)], 7);
            } else {
                l.solid.blob(to_bevy(cen, h * 0.5), Vec3::new(r, h * 0.5, r), 7);
                let a = unit(seed >> 7) * std::f32::consts::TAU;
                l.solid.colour(tone(&look::CANOPY, 0.9 + t));
                let off = Vec3::new(a.cos(), 0.0, a.sin()) * r * 0.35;
                l.solid.blob(to_bevy(cen, h * 0.62) + off, Vec3::new(r * 0.7, h * 0.4, r * 0.7), 6);
                // One in four is in flower (azalea, hydrangea, rose).
                if seed >> 11 & 3 == 0 {
                    l.solid.colour(pick(&[candy(255, 150, 176), candy(250, 250, 255), candy(180, 160, 255), candy(255, 120, 120)], seed >> 13));
                    for q in 0..5 {
                        let b = a + q as f32 * 1.3;
                        let p = Vec3::new(b.cos() * r * 0.62, h * (0.55 + 0.08 * (q % 3) as f32), b.sin() * r * 0.62);
                        l.solid.blob(to_bevy(cen, 0.0) + p, Vec3::splat(0.08), 4);
                    }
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
        YardKind::Bay => {
            // Painted bay, storey by storey: a sill wall, a band of glass on its three faces with white mullions at
            // the corners and the middle of the front, a head band; a lead flat on top.
            let h = y.height_m;
            let storeys = if h > 4.5 { 2 } else { 1 };
            let fh = h / storeys as f32;
            let paint = pick(&[candy(244, 238, 226), candy(236, 230, 214), candy(250, 248, 242)], seed);
            for s in 0..storeys {
                let y0 = s as f32 * fh;
                l.solid.colour(paint);
                l.solid.prism(o, y0, y0 + 0.75);
                l.solid.colour(sw(&look::WINDOW_GLASS));
                l.solid.prism(&outset(o, -0.05), y0 + 0.75, y0 + fh - 0.4);
                l.solid.colour(paint);
                l.solid.prism(o, y0 + fh - 0.4, y0 + fh);
                l.solid.colour(candy(252, 252, 250));
                let mid = MapVec2::new((o[2].x + o[3].x) * 0.5, (o[2].y + o[3].y) * 0.5);
                let side = |a: MapVec2, b: MapVec2| MapVec2::new((a.x + b.x) * 0.5, (a.y + b.y) * 0.5);
                for p in [o[2], o[3], mid, side(o[1], o[2]), side(o[3], o[0])] {
                    let pp = MapVec2::new(p.x + (cen.x - p.x) * 0.04, p.y + (cen.y - p.y) * 0.04);
                    l.solid.cuboid(to_bevy(pp, y0 + 0.75 + (fh - 1.15) * 0.5), Vec3::new(0.08, fh - 1.15, 0.08), 0.0);
                }
            }
            l.solid.colour(candy(98, 102, 114));
            l.solid.prism(&outset(o, 0.07), h, h + 0.14);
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
                YardKind::Car => car(&mut l.solid, cen, u, len, wid, seed),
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

/// A side profile `(s, y)` (along the car, up), counter-clockwise, extruded across `-half..half`: both flat sides and
/// the band of faces round the outline.
fn extrude_profile(g: &mut Geo, prof: &[(f32, f32)], half: f32, at: &dyn Fn(f32, f32, f32) -> Vec3, along: Vec3, side: Vec3) {
    let flat: Vec<MapVec2> = prof.iter().map(|&(s, y)| MapVec2::new(s, y)).collect();
    for [a, b, c] in crate::geom::triangulate(&flat) {
        for t in [-half, half] {
            g.tri(at(a.x, a.y, t), at(b.x, b.y, t), at(c.x, c.y, t), side * t.signum());
        }
    }
    let ccw = signed_area(&flat) > 0.0;
    for i in 0..prof.len() {
        let (p, q) = (prof[i], prof[(i + 1) % prof.len()]);
        let (ds, dy) = (q.0 - p.0, q.1 - p.1);
        let (ns, ny) = if ccw { (dy, -ds) } else { (-dy, ds) };
        let facing = along * ns + Vec3::Y * ny;
        g.quad(at(p.0, p.1, -half), at(q.0, q.1, -half), at(q.0, q.1, half), at(p.0, p.1, half), facing);
    }
}

/// A parked car in the outline's frame (`u` along it, `len` x `wid`): a profiled body with a hood, a sloped
/// windscreen, a glass cabin under a roof, a boot (or a pickup's bed, or an SUV's tall square back), four round
/// wheels, lamps front and back. Kind and colour come from the seed and the size (long ones are pickups and SUVs).
pub(crate) fn car(g: &mut Geo, cen: MapVec2, u: MapVec2, len: f32, wid: f32, seed: u32) {
    let len = len.clamp(3.6, 6.2);
    let wid = wid.clamp(1.6, 2.1);
    let v = MapVec2::new(-u.y, u.x);
    let at = |s: f32, y: f32, t: f32| to_bevy(MapVec2::new(cen.x + u.x * s + v.x * t, cen.y + u.y * s + v.y * t), y);
    let along = to_bevy(MapVec2::new(cen.x + u.x, cen.y + u.y), 0.0) - to_bevy(cen, 0.0);
    let side = to_bevy(MapVec2::new(cen.x + v.x, cen.y + v.y), 0.0) - to_bevy(cen, 0.0);
    // Real car colours, kept inside the toon range: white, silver, grey, near-black, red, blue, the odd green or sand.
    let col = pick(
        &[tone(&look::PAVEMENT, 0.97), tone(&look::PAVEMENT, 0.97), mix(tone(&look::ROAD, 1.05), tone(&look::PAVEMENT, 0.9), 0.4), tone(&look::ROAD, 0.8), mix(ink(), tone(&look::WALL_PERIWINKLE, 0.6), 0.35), candy(206, 70, 84), candy(74, 108, 196), candy(96, 150, 120), candy(214, 190, 150)],
        seed >> 4,
    );
    let kind = if len > 5.3 { 1 + (seed >> 9 & 1) } else if seed >> 9 & 3 == 0 { 2 } else { 0 }; // 0 sedan, 1 pickup, 2 SUV
    let h = len * 0.5;
    // The body starts where the map's gap under a car ends, so what an animal sees it can crawl under is what it can.
    let clear = sim::map::CAR_CLEARANCE_M;
    let belt = if kind == 0 { 0.92 } else { 1.08 };
    let roof = if kind == 0 { 1.42 } else { 1.78 };
    // Lower body: bumper, hood, belt line, boot.
    let lower: Vec<(f32, f32)> = vec![
        (-h, clear + 0.1),
        (-h + 0.12, clear),
        (h - 0.12, clear),
        (h, clear + 0.1),
        (h, belt - 0.22),
        (h - 0.3, belt - 0.05),
        (h * 0.35, belt),
        (-h + 0.35, belt),
        (-h, belt - 0.12),
    ];
    g.colour(col);
    extrude_profile(g, &lower, wid * 0.5, &at, along, side);
    // Cabin: glass under a roof; a pickup's is the front half and its bed is open behind.
    let (c_front, c_back) = match kind {
        0 => (h * 0.32, -h * 0.55),
        1 => (h * 0.3, -h * 0.12),
        _ => (h * 0.4, -h + 0.25),
    };
    let rake = if kind == 0 { 0.7 } else { 0.45 };
    let back_rake = if kind == 0 { 0.55 } else { 0.12 };
    let cabin: Vec<(f32, f32)> = vec![(c_back, belt), (c_front, belt), (c_front - rake, roof - 0.04), (c_back + back_rake, roof - 0.04)];
    g.colour(sw(&look::WINDOW_GLASS));
    extrude_profile(g, &cabin, wid * 0.5 - 0.1, &at, along, side);
    // Roof panel and the pillars between the windows, in the body colour.
    g.colour(col);
    let roof_p: Vec<(f32, f32)> = vec![(c_back + back_rake - 0.05, roof - 0.06), (c_front - rake + 0.05, roof - 0.06), (c_front - rake - 0.02, roof), (c_back + back_rake + 0.02, roof)];
    extrude_profile(g, &roof_p, wid * 0.5 - 0.08, &at, along, side);
    let mid = (c_front - rake + c_back + back_rake) * 0.5;
    for t in [-1.0f32, 1.0] {
        g.cuboid(at(mid, (belt + roof) * 0.5, t * (wid * 0.5 - 0.09)), Vec3::new(0.12, roof - belt, 0.04), u.y.atan2(u.x));
    }
    if kind == 1 {
        // The bed: side walls and a tailgate above the belt.
        let (b0, b1) = (-h + 0.05, c_back - 0.08);
        for t in [-1.0f32, 1.0] {
            g.cuboid(at((b0 + b1) * 0.5, belt + 0.18, t * (wid * 0.5 - 0.05)), Vec3::new(b1 - b0, 0.36, 0.08), u.y.atan2(u.x));
        }
        g.cuboid(at(b0 + 0.04, belt + 0.18, 0.0), Vec3::new(0.08, 0.36, wid - 0.1), u.y.atan2(u.x));
        g.colour(shade(col, 0.6));
        g.cuboid(at((b0 + b1) * 0.5, belt + 0.01, 0.0), Vec3::new(b1 - b0, 0.02, wid - 0.2), u.y.atan2(u.x));
    }
    // Wheels: dark tyres with a pale hub, in darker arches.
    let r = if kind == 0 { 0.32 } else { 0.4 };
    let tyre = mix(ink(), tone(&look::ROAD, 0.5), 0.3);
    for (s, t) in [(h * 0.62, -1.0f32), (h * 0.62, 1.0), (-h * 0.6, -1.0), (-h * 0.6, 1.0)] {
        let base = at(s, r, t * (wid * 0.5 + 0.01));
        let dir = side * -t;
        g.colour(shade(col, 0.55));
        g.taper(base - side * t * 0.012, dir, 0.03, r + 0.07, r + 0.07, 10);
        g.colour(tyre);
        g.taper(base + side * t * 0.02, dir, 0.24, r, r, 10);
        g.colour(tone(&look::PAVEMENT, 0.8));
        g.taper(base + side * t * 0.03, dir * -1.0, 0.012, r * 0.55, r * 0.5, 8);
    }
    // Lamps: cream headlights, red tail lights, a dark grille.
    let yaw = u.y.atan2(u.x);
    for t in [-1.0f32, 1.0] {
        g.colour(tone(&look::PAVEMENT, 1.0));
        g.cuboid(at(h + 0.005, belt - 0.3, t * (wid * 0.5 - 0.3)), Vec3::new(0.04, 0.14, 0.34), yaw);
        g.colour(candy(220, 60, 70));
        g.cuboid(at(-h - 0.005, belt - 0.25, t * (wid * 0.5 - 0.25)), Vec3::new(0.04, 0.16, 0.3), yaw);
    }
    g.colour(mix(ink(), shade(col, 0.6), 0.5));
    g.cuboid(at(h + 0.005, belt - 0.42, 0.0), Vec3::new(0.04, 0.16, wid * 0.42), yaw);
    g.cuboid(at(h + 0.01, clear + 0.08, 0.0), Vec3::new(0.05, 0.12, wid * 0.96), yaw);
    g.cuboid(at(-h - 0.01, clear + 0.08, 0.0), Vec3::new(0.05, 0.12, wid * 0.96), yaw);
}

/// A palm: a ringed, slightly leaning trunk up to the walkable crown (the canopy fraction of the record's height), a
/// boss of old frond bases there, and long arching fronds radiating from it and drooping, with a dead-frond skirt
/// below on some. The fronds are the crown an animal reaches.
fn palm(c: &mut Chunks, pos: MapVec2, h: f32, trunk: f32, crown: f32) {
    let seed = vary(pos.x, pos.y, 77);
    let g = &mut c.at(pos).solid;
    let top = traverse::world::CANOPY_FRACTION * h;
    let lean = Vec3::new(unit(seed) - 0.5, 0.0, unit(seed >> 4) - 0.5) * 0.12;
    let at = |y: f32| to_bevy(pos, y) + lean * y;
    let bark = candy(170, 150, 125);
    // Trunk in rings (the leaf scars), each a touch wider at its base.
    let rings = (top / 0.45).ceil() as i32;
    for k in 0..rings {
        let y0 = top * k as f32 / rings as f32;
        let y1 = top * (k + 1) as f32 / rings as f32;
        g.colour(if k % 2 == 0 { bark } else { shade(bark, 0.9) });
        let r = trunk * (1.15 - 0.3 * k as f32 / rings as f32);
        g.lathe(at(y0), &[(r * 1.06, 0.0), (r, y1 - y0)], 7);
    }
    // The boss of frond bases.
    g.colour(candy(140, 118, 80));
    g.blob(at(top + 0.1), Vec3::new(trunk * 2.2, 0.45, trunk * 2.2), 7);
    // A skirt of dead fronds on some (unpruned fan palms).
    if seed % 3 == 0 {
        g.colour(candy(186, 160, 110));
        g.lathe(at(top - 1.6), &[(trunk * 1.2, 0.0), (crown * 0.45, 0.6), (trunk * 1.6, 1.6)], 9);
    }
    // Fronds: long arching leaves, each two flat segments falling away from the crown.
    let n = 11 + (seed % 4) as usize;
    for k in 0..n {
        let a = std::f32::consts::TAU * (k as f32 + unit(seed >> (k as u32 % 24)) * 0.4) / n as f32;
        let dir = Vec3::new(a.cos(), 0.0, -a.sin());
        let base = at(top + 0.25);
        let lift = 0.35 + unit(seed >> ((k as u32 + 3) % 24)) * 0.5;
        let mid = base + dir * crown * 0.55 + Vec3::Y * lift;
        let tip = base + dir * crown * 1.05 + Vec3::Y * (lift - 0.9);
        let side = dir.cross(Vec3::Y).normalize_or_zero() * 0.28;
        g.colour(mix(tone(&look::CANOPY, 0.85), tone(&look::GRASS_LIT, 0.8), unit(seed >> (k as u32 % 20)) * 0.5));
        for (p0, p1, w0, w1) in [(base, mid, 0.08, 1.0), (mid, tip, 1.0, 0.15)] {
            let (a0, b0, a1, b1) = (p0 - side * w0, p0 + side * w0, p1 - side * w1, p1 + side * w1);
            g.quad(a0, b0, b1, a1, Vec3::Y);
            g.quad(a0, b0, b1, a1, -Vec3::Y);
        }
    }
}

/// How a tree is drawn: picked from the place and the spot, so a Minneapolis boulevard has maples and birches, a Lyon
/// avenue plane trees, a Sacramento yard broad oaks and the odd pine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TreeLook {
    /// Maple, oak, elm: a forked trunk under a broad crown of leafy lobes.
    Broadleaf,
    /// White bark with dark marks, a narrower, lighter crown.
    Birch,
    /// London plane: mottled cream and olive bark, a tall round crown (European and British streets).
    Plane,
    /// Pine, spruce, fir: tiers of dark cones.
    Conifer,
}

fn tree_look(region: &str, street: bool, seed: u32) -> TreeLook {
    let r = seed % 100;
    match region {
        "europe_central" | "uk_ireland" if street && r < 55 => TreeLook::Plane,
        "europe_central" | "uk_ireland" => [TreeLook::Broadleaf, TreeLook::Broadleaf, TreeLook::Birch, TreeLook::Conifer, TreeLook::Broadleaf][(r % 5) as usize],
        "na_east" if r < 14 => TreeLook::Birch,
        "na_east" if r < 32 && !street => TreeLook::Conifer,
        "na_west" if r < 28 && !street => TreeLook::Conifer,
        "au_east" | "au_south" | "nz" if r < 20 => TreeLook::Birch,
        _ if r < 22 && !street => TreeLook::Conifer,
        _ => TreeLook::Broadleaf,
    }
}

/// A tree drawn from its record, so what is drawn is what an animal climbs: a trunk of the record's radius up to
/// the crown, limbs from the lowest branch up, and the crown split at the walkable canopy (`traverse`'s disc at
/// [`traverse::world::CANOPY_FRACTION`] of the height, of the crown's radius): a lower layer of leafy lobes whose top is
/// that platform, and smaller upper lobes above it with room for an animal between. Conifers are tiers of cones, the
/// lowest cut flat at the canopy.
#[allow(clippy::too_many_arguments)]
fn tree(c: &mut Chunks, pos: MapVec2, h: f32, trunk: f32, crown: f32, low: f32, kind: TreeLook) {
    let seed = vary(pos.x, pos.y, 5);
    let at = |y: f32| to_bevy(pos, y);
    let g = &mut c.at(pos).solid;
    let canopy = traverse::world::CANOPY_FRACTION * h;
    let crown = crown.clamp(1.0, 12.0);
    let low = low.min(canopy - 0.3).max(0.8);
    let tr = trunk.clamp(0.08, 0.8);
    let bark = match kind {
        TreeLook::Birch => candy(236, 232, 224),
        TreeLook::Plane => candy(196, 186, 150),
        TreeLook::Conifer => candy(122, 88, 74),
        TreeLook::Broadleaf => candy(132, 102, 86),
    };
    let leaf = |k: f32| match kind {
        TreeLook::Conifer => mix(tone(&look::CANOPY, 0.72 * k), tone(&look::GRASS_SHADE, 0.82 * k), 0.6),
        TreeLook::Birch => mix(tone(&look::CANOPY, 1.0 * k), tone(&look::GRASS_LIT, 0.95 * k), 0.4),
        TreeLook::Plane => mix(tone(&look::CANOPY, 0.92 * k), tone(&look::GRASS_LIT, 0.85 * k), 0.25),
        TreeLook::Broadleaf => tone(&look::CANOPY, 0.86 * k),
    };
    // Trunk with a root flare.
    g.colour(bark);
    g.lathe(at(0.0), &[(tr * 1.6, 0.0), (tr * 1.15, 0.25), (tr, 0.6), (tr * 0.8, canopy), (tr * 0.45, h * 0.85)], 8);
    // Bark marks: the birch's dark dashes, the plane's olive and cream patches.
    if matches!(kind, TreeLook::Birch | TreeLook::Plane) {
        g.colour(if kind == TreeLook::Birch { mix(ink(), bark, 0.35) } else { candy(150, 150, 110) });
        for k in 0..((canopy / 0.5) as u32).min(14) {
            let hv = vary(pos.x + k as f32, pos.y, 41);
            let (a, y) = (unit(hv) * std::f32::consts::TAU, 0.5 + k as f32 * 0.45 + unit(hv >> 7) * 0.2);
            let r = tr * (1.0 - 0.2 * y / canopy.max(1.0)) + 0.005;
            let size = if kind == TreeLook::Birch { Vec3::new(0.12 + tr * 0.4, 0.04, 0.03) } else { Vec3::new(0.14 + tr * 0.5, 0.16, 0.03) };
            g.cuboid(at(y) + Vec3::new(a.cos() * r, 0.0, -a.sin() * r), size, a + std::f32::consts::FRAC_PI_2);
        }
    }
    if kind == TreeLook::Conifer {
        // Short limbs from the lowest branch up, under four tiers of cones; the lowest tier is flat-topped at the
        // canopy, the others start 0.9 m above it so an animal on the platform stands in the open between tiers.
        g.colour(bark);
        for k in 0..6 {
            let a = std::f32::consts::TAU * (k as f32 + unit(seed >> k) * 0.5) / 6.0;
            let y0 = low + (canopy - low) * (k as f32 / 6.0);
            let dir = Vec3::new(a.cos(), 0.2, -a.sin());
            g.taper(at(y0), dir.normalize(), crown * 0.8, tr * 0.35, tr * 0.12, 4);
        }
        let base = low.max(canopy * 0.45);
        g.colour(leaf(0.95));
        g.lathe(at(base), &[(0.0, 0.0), (crown * 1.02, 0.0), (crown * 0.95, (canopy - base) * 0.35), (crown * 0.62, canopy - base), (0.0, canopy - base)], 9);
        let up0 = canopy + 0.9;
        let tiers = 3;
        for i in 0..tiers {
            let y0 = up0 + (h - up0).max(1.2) * i as f32 / tiers as f32;
            let r = crown * (0.82 - 0.2 * i as f32);
            let top = if i + 1 == tiers { (h - y0).max(0.8) } else { (h - up0).max(1.2) / tiers as f32 * 1.6 };
            g.colour(leaf(0.88 + 0.07 * i as f32));
            g.lathe(at(y0), &[(0.0, 0.0), (r, -0.01)], 9);
            g.lathe(at(y0), &[(r, 0.0), (r * 0.45, top * 0.55), (0.0, top)], 9);
        }
        return;
    }
    // Broadleaf: the trunk forks below the canopy into three or four limbs that run up and out into the lobes.
    let limbs = 3 + (seed % 2) as usize;
    let fork = (low + (canopy - low) * 0.35).min(canopy - 0.4);
    g.colour(bark);
    let mut tips = Vec::new();
    for k in 0..limbs {
        let a = std::f32::consts::TAU * (k as f32 + unit(seed >> (3 + k as u32)) * 0.5) / limbs as f32;
        let reach = crown * (0.45 + 0.2 * unit(seed >> (9 + k as u32)));
        let dir = Vec3::new(a.cos() * reach, canopy - fork + 0.2, -a.sin() * reach);
        g.taper(at(fork), dir.normalize(), dir.length(), tr * 0.62, tr * 0.25, 6);
        tips.push((a, reach));
        // A side branch off each limb, angled further out.
        let mid = at(fork) + dir * 0.55;
        let side = Vec3::new((a + 0.7).cos() * reach * 0.6, (canopy - fork) * 0.3, -(a + 0.7).sin() * reach * 0.6);
        g.taper(mid, side.normalize(), side.length(), tr * 0.3, tr * 0.1, 4);
    }
    // Lower crown: a ring of leafy lobes round the limb tips, their tops at the canopy platform, and the platform itself
    // (a gently domed disc of leaves the size of the walkable disc).
    let lower_h = ((canopy - low) * 0.75).clamp(0.8, 3.0);
    let lobes = 6 + (seed % 3) as usize;
    let slim = if kind == TreeLook::Birch { 0.75 } else { 1.0 };
    for k in 0..lobes {
        let a = std::f32::consts::TAU * (k as f32 + unit(seed >> (k as u32 % 20)) * 0.4) / lobes as f32;
        let rr = crown * 0.55 * slim;
        let lr = crown * (0.42 + 0.1 * unit(seed >> (k as u32 + 4))) * slim;
        let c3 = at(canopy - lower_h * 0.5) + Vec3::new(a.cos() * rr, 0.0, -a.sin() * rr);
        g.colour(leaf(0.84 + 0.14 * unit(seed >> (k as u32 + 11))));
        g.blob(c3, Vec3::new(lr, lower_h * 0.5 + 0.04, lr), 7);
    }
    g.colour(leaf(0.9));
    g.blob(at(canopy - lower_h * 0.5), Vec3::new(crown * 0.6 * slim, lower_h * 0.5 + 0.03, crown * 0.6 * slim), 8);
    g.colour(leaf(1.0));
    g.lathe(at(canopy - 0.04), &[(crown * 0.98 * slim, 0.0), (crown * 0.7 * slim, 0.05), (0.0, 0.08)], 10);
    // Upper crown: three to five lobes above the platform, with room for an animal under them; a plane tree's is tall.
    let up_h = (h - canopy - 0.9).max(1.0);
    let tall = if kind == TreeLook::Plane { 1.25 } else { 1.0 };
    let ups = 3 + (seed >> 5) as usize % 3;
    for k in 0..ups {
        let a = std::f32::consts::TAU * (k as f32 + 0.3) / ups as f32 + unit(seed >> 13);
        let rr = crown * 0.32 * slim;
        let lr = crown * (0.4 + 0.08 * unit(seed >> (k as u32 + 15))) * slim;
        let y = canopy + 0.9 + up_h * (0.4 + 0.15 * (k % 2) as f32) * tall;
        g.colour(leaf(0.95 + 0.12 * unit(seed >> (k as u32 + 7))));
        g.blob(at(y) + Vec3::new(a.cos() * rr, 0.0, -a.sin() * rr), Vec3::new(lr, up_h * 0.42 * tall, lr), 7);
    }
    g.colour(leaf(1.08));
    g.blob(at(canopy + 0.9 + up_h * 0.7 * tall), Vec3::new(crown * 0.38 * slim, up_h * 0.36 * tall, crown * 0.38 * slim), 7);
}

fn prop(c: &mut Chunks, kind: PropKind, pos: MapVec2, lamps: &mut Vec<Vec3>, region: &str) {
    let seed = vary(pos.x, pos.y, 5);
    let yaw = prop_yaw(pos);
    let at = |y: f32| to_bevy(pos, y);
    let l = c.at(pos);
    let g = &mut l.solid;
    let ink_soft = mix(ink(), tone(&look::ROAD, 0.6), 0.4);
    match kind {
        PropKind::Bin => {
            // The local carts: charcoal trash and blue recycling (and the odd green yard-waste) in North America; black,
            // grey, green and blue wheelie bins in Britain; grey bins with coloured lids on the Continent. Kept inside the
            // toon range (a charcoal, never black).
            let charcoal = mix(ink(), tone(&look::ROAD, 0.7), 0.45);
            let blue = candy(70, 110, 190);
            let green = candy(70, 140, 90);
            let col: Color = match region {
                "na_east" | "na_west" => pick(&[charcoal, charcoal, blue, green, tone(&look::ROAD, 0.75)], seed >> 5),
                "uk_ireland" => pick(&[charcoal, tone(&look::ROAD, 0.75), green, blue, candy(130, 90, 70)], seed >> 5),
                "europe_central" => pick(&[tone(&look::ROAD, 0.72), tone(&look::ROAD, 0.72), charcoal], seed >> 5),
                _ => pick(&[sw(&look::CANOPY), tone(&look::WALL_PERIWINKLE, 0.95), sw(&look::WALL_CORAL), tone(&look::WALL_BUTTER, 0.98)], seed >> 5),
            };
            g.colour(col);
            g.cuboid(at(0.48), Vec3::new(0.62, 0.96, 0.7), yaw);
            // The lid: the bin's own colour, or on the Continent the colour of what goes in (packaging, paper, compost).
            let lid = if region == "europe_central" { pick(&[candy(250, 208, 60), candy(70, 110, 190), candy(130, 90, 70), shade(col, 0.8)], seed >> 9) } else { shade(col, 0.8) };
            g.colour(lid);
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
        PropKind::Hydrant => {
            // A squat iron hydrant: base flange, barrel, bonnet, two side nozzles. Red in the US East, yellow in the West.
            let col = if region == "na_west" { candy(240, 200, 70) } else { candy(214, 64, 64) };
            g.colour(shade(col, 0.8));
            g.lathe(at(0.0), &[(0.17, 0.0), (0.17, 0.06), (0.12, 0.08)], 8);
            g.colour(col);
            g.lathe(at(0.08), &[(0.12, 0.0), (0.11, 0.5), (0.14, 0.52), (0.14, 0.58), (0.09, 0.66), (0.03, 0.74), (0.0, 0.76)], 8);
            let q = Quat::from_rotation_y(yaw);
            for side in [-1.0f32, 1.0] {
                g.cuboid(at(0.42) + q * Vec3::X * 0.13 * side, Vec3::new(0.1, 0.09, 0.09), yaw);
            }
            g.colour(tone(&look::PAVEMENT, 0.9));
            g.cuboid(at(0.42) + q * Vec3::Z * -0.13, Vec3::new(0.12, 0.12, 0.08), yaw);
        }
        PropKind::Mailbox => {
            // A rural-style kerbside mailbox: a round-topped box on a timber post, with its little red flag.
            let q = Quat::from_rotation_y(yaw);
            g.colour(tone(&look::FENCE_WOOD, 0.75));
            g.cuboid(at(0.5), Vec3::new(0.09, 1.0, 0.09), yaw);
            let col = pick(&[mix(ink(), tone(&look::ROAD, 0.6), 0.4), tone(&look::PAVEMENT, 0.92), candy(70, 90, 140)], seed >> 4);
            g.colour(col);
            g.cuboid(at(1.08), Vec3::new(0.5, 0.18, 0.2), yaw);
            g.taper(at(1.17) + q * Vec3::X * -0.25, q * Vec3::X, 0.5, 0.1, 0.1, 8);
            g.colour(candy(220, 60, 60));
            g.cuboid(at(1.25) + q * (Vec3::Z * 0.11 + Vec3::X * 0.05), Vec3::new(0.03, 0.18, 0.02), yaw);
        }
        PropKind::PostBox => {
            match region {
                // The red pillar box with its black base and domed cap.
                "uk_ireland" => {
                    g.colour(ink_soft);
                    g.lathe(at(0.0), &[(0.3, 0.0), (0.3, 0.12)], 10);
                    g.colour(candy(214, 40, 48));
                    g.lathe(at(0.12), &[(0.27, 0.0), (0.27, 1.2), (0.3, 1.24), (0.26, 1.36), (0.14, 1.44), (0.0, 1.47)], 10);
                    g.colour(ink_soft);
                    g.cuboid(at(1.05) + Quat::from_rotation_y(yaw) * Vec3::Z * -0.27, Vec3::new(0.25, 0.04, 0.02), yaw);
                }
                // The yellow box on a post (La Poste, Deutsche Post).
                "europe_central" => {
                    g.colour(tone(&look::ROAD, 0.6));
                    g.cuboid(at(0.5), Vec3::new(0.08, 1.0, 0.08), yaw);
                    g.colour(candy(250, 208, 60));
                    g.cuboid(at(1.25), Vec3::new(0.42, 0.55, 0.3), yaw);
                    g.colour(candy(40, 70, 140));
                    g.cuboid(at(1.32) + Quat::from_rotation_y(yaw) * Vec3::Z * -0.16, Vec3::new(0.3, 0.04, 0.01), yaw);
                }
                // The blue USPS collection box on legs, with its rounded top.
                _ => {
                    g.colour(candy(40, 70, 150));
                    for (sx, sz) in [(-0.2f32, -0.2f32), (0.2, -0.2), (0.2, 0.2), (-0.2, 0.2)] {
                        g.cuboid(at(0.1) + Quat::from_rotation_y(yaw) * Vec3::new(sx, 0.0, sz), Vec3::new(0.05, 0.2, 0.05), yaw);
                    }
                    g.cuboid(at(0.75), Vec3::new(0.5, 1.1, 0.5), yaw);
                    g.taper(at(1.3) + Quat::from_rotation_y(yaw) * Vec3::X * -0.25, Quat::from_rotation_y(yaw) * Vec3::X, 0.5, 0.25, 0.25, 10);
                }
            }
        }
        PropKind::UtilityPole => {
            // A creosoted pole with a cross-arm, insulators and a transformer can on some.
            let q = Quat::from_rotation_y(yaw);
            g.colour(candy(116, 92, 74));
            g.lathe(at(0.0), &[(0.15, 0.0), (0.12, 9.0)], 7);
            g.cuboid(at(8.4), Vec3::new(2.2, 0.12, 0.12), yaw);
            g.colour(tone(&look::PAVEMENT, 0.85));
            for k in [-1.0f32, 0.0, 1.0] {
                g.lathe(at(8.46) + q * Vec3::X * k * 0.95, &[(0.05, 0.0), (0.04, 0.16)], 5);
            }
            if seed % 4 == 0 {
                g.colour(tone(&look::ROAD, 0.8));
                g.lathe(at(6.4) + q * Vec3::Z * 0.32, &[(0.22, 0.0), (0.22, 0.8), (0.18, 0.85)], 8);
            }
        }
        PropKind::StreetSign => {
            let q = Quat::from_rotation_y(yaw);
            if region == "uk_ireland" {
                // A white name plate with a black border on two low posts.
                g.colour(ink_soft);
                for s in [-0.55f32, 0.55] {
                    g.cuboid(at(0.45) + q * Vec3::X * s, Vec3::new(0.05, 0.9, 0.05), yaw);
                }
                g.cuboid(at(0.78), Vec3::new(1.28, 0.32, 0.03), yaw);
                g.colour(tone(&look::PAVEMENT, 1.0));
                g.cuboid(at(0.78), Vec3::new(1.2, 0.25, 0.04), yaw);
                g.colour(ink());
                g.cuboid(at(0.78), Vec3::new(0.9, 0.06, 0.045), yaw);
            } else {
                // Two crossed name blades on a pole: green in North America, blue-on-white enamel on the Continent.
                g.colour(tone(&look::ROAD, 0.7));
                g.lathe(at(0.0), &[(0.035, 0.0), (0.035, 2.75)], 6);
                let blade = if region == "europe_central" { candy(40, 70, 150) } else { candy(40, 130, 80) };
                for (k, h) in [(0.0f32, 2.6f32), (std::f32::consts::FRAC_PI_2, 2.42)] {
                    g.colour(blade);
                    g.cuboid(at(h), Vec3::new(0.85, 0.16, 0.02), yaw + k);
                    g.colour(tone(&look::PAVEMENT, 1.0));
                    g.cuboid(at(h), Vec3::new(0.6, 0.04, 0.025), yaw + k);
                }
            }
        }
        PropKind::StopSign => {
            g.colour(tone(&look::ROAD, 0.7));
            g.lathe(at(0.0), &[(0.035, 0.0), (0.035, 2.1)], 6);
            // The red octagon with its white border, facing along the road.
            let q = Quat::from_rotation_y(yaw);
            let face = q * Vec3::Z;
            for (r, col, off) in [(0.4f32, tone(&look::PAVEMENT, 1.0), 0.0f32), (0.36, candy(214, 40, 48), 0.012)] {
                g.colour(col);
                let c0 = at(2.3) + face * (0.04 + off);
                for k in 0..8 {
                    let a0 = std::f32::consts::TAU * (k as f32 + 0.5) / 8.0;
                    let a1 = std::f32::consts::TAU * (k as f32 + 1.5) / 8.0;
                    let p0 = c0 + q * Vec3::new(a0.cos() * r, a0.sin() * r, 0.0);
                    let p1 = c0 + q * Vec3::new(a1.cos() * r, a1.sin() * r, 0.0);
                    g.tri(c0, p0, p1, face);
                    g.tri(c0, p0, p1, -face);
                }
            }
            g.colour(tone(&look::PAVEMENT, 1.0));
            g.cuboid(at(2.3) + face * 0.06, Vec3::new(0.4, 0.07, 0.01), yaw);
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
                // A deeper green, never the teal shade swatch: in sun a teal patch on a lawn reads as a puddle.
                3 | 4 => grass(0.8),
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
    map.surface_at(p).kind == SurfaceKind::Ground && !paved(map, p)
}

/// On a car park or paved lot (no grass, flowers or lawn mottling there).
fn paved(map: &MapData, p: MapVec2) -> bool {
    map.areas.iter().any(|a| {
        a.kind == AreaKind::Paved && {
            let (lo, hi) = (a.polygon.iter().fold((f32::MAX, f32::MAX), |m, q| (m.0.min(q.x), m.1.min(q.y))), a.polygon.iter().fold((f32::MIN, f32::MIN), |m, q| (m.0.max(q.x), m.1.max(q.y))));
            p.x >= lo.0 && p.x <= hi.0 && p.y >= lo.1 && p.y <= hi.1 && inside_poly(p, &a.polygon)
        }
    })
}

/// One clump of grass blades at `p`.
fn tuft(g: &mut Geo, p: MapVec2, h: u32, tall: f32) {
    let t = (h >> 10) as u8 % 40;
    g.colour(grass(0.82 + t as f32 / 220.0));
    // Long grass, not reeds: at a squirrel's eye a tuft taller than half a metre walls off the view.
    let height = (0.12 + unit(h >> 3) * 0.14) * tall.min(1.8);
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
            PropKind::Bench | PropKind::Streetlamp | PropKind::Hydrant | PropKind::Mailbox | PropKind::PostBox | PropKind::UtilityPole => (3, 0.5, 1.0),
            PropKind::StreetSign | PropKind::StopSign => (2, 0.3, 1.0),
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
        if matches!(a.kind, AreaKind::Water | AreaKind::Paved) || a.polygon.len() < 3 {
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
                let height = 0.16 + unit(h >> 14) * 0.24;
                for (dx, dz, lean) in [(0.0, 0.0, 0.0), (0.07, 0.03, 0.14), (-0.06, 0.04, -0.14)] {
                    g.taper(to_bevy(p, 0.0) + Vec3::new(dx, 0.0, dz), Vec3::Y + Vec3::new(lean, 0.0, -lean * 0.5), height * (0.8 + dx.abs() * 2.0), 0.03, 0.0, 3);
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
                    1 => grass(0.88),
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
                        // A damp, trodden patch of lawn: darker grass, not open water.
                        let lw = &mut c.at(p).flat;
                        lw.colour(mix(grass(0.8), paint::puddle(), 0.3));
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
                            lw.colour(paint::puddle());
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
                            lw.colour(paint::puddle());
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
            // Orchard, vineyard and field floor: drier and darker than a lawn.
            AreaKind::Field => {
                l.flat.colour(grass(0.8 + t as f32 / 300.0));
                l.flat.polygon(&a.polygon, PARK_Y);
            }
            // Woodland floor: leaf litter, brown under the green.
            AreaKind::Wood => {
                l.flat.colour(mix(grass(0.72), tone(&look::FENCE_WOOD, 0.55), 0.45));
                l.flat.polygon(&a.polygon, PARK_Y);
            }
            // A car park or paved yard: the road's asphalt, over any yard drawn on the same ground.
            AreaKind::Paved => {
                l.flat.colour(tone(&look::ROAD, 0.95));
                l.flat.polygon(&a.polygon, YARD_Y + 0.003);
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
    for w in map.paths.iter().filter(|w| w.deck_m > 0.0) {
        bridge_deck(&mut chunks, w);
    }
    for w in map.paths.iter().filter(|w| w.deck_m <= 0.0) {
        for seg in w.points.windows(2) {
            for (p, q) in sub_segments(seg[0], seg[1], 40.0) {
                let l = chunks.at(lerp2(p, q, 0.5));
                l.flat.colour(tone(&look::PAVEMENT, 0.8));
                l.flat.strip(&[p, q], w.width + PATH_EDGE_EXTRA, PATH_EDGE_TOP);
                // Footways are pale concrete or paving, like the sidewalks beside the roads.
                l.flat.colour(tone(&look::PAVEMENT, 0.9));
                l.flat.strip(&[p, q], w.width, PATH_TOP);
            }
        }
        for q in w.points.iter().skip(1).take(w.points.len().saturating_sub(2)) {
            let l = chunks.at(*q);
            l.flat.colour(tone(&look::PAVEMENT, 0.9));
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
    for (i, b) in map.buildings.iter().enumerate() {
        building(&mut chunks, &mut pools, b, i, map);
    }
    // Every fence is drawn from its record, hedges included: what is drawn is what stops an animal (its true height,
    // along its line, cut at its gaps).
    for fi in 0..map.fences.len() {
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
            if record[pi].is_some_and(|t| t.palm) {
                palm(&mut chunks, p.pos, h, trunk, crown);
                continue;
            }
            let street = map.roads.iter().any(|r| dist_to_way(p.pos, r) <= r.width * 0.5 + r.verge_m + r.walk_m + 1.5);
            tree(&mut chunks, p.pos, h, trunk, crown, low, tree_look(&map.region, street, vary(p.pos.x, p.pos.y, 23)));
        } else if p.kind != PropKind::Hedge {
            // Hedge sections are markers along a hedge fence, which `fence` draws.
            prop(&mut chunks, p.kind, p.pos, &mut lamps, &map.region);
        }
    }
    overhead_wires(&mut chunks, map);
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

/// A footbridge: a deck slab at the way's deck height (ramped at its ends, as `Way::deck_height` walks it), railings
/// along both edges and a pier every 12 m.
fn bridge_deck(chunks: &mut Chunks, w: &Way) {
    let half = w.width * 0.5;
    let mut along = 0.0;
    let mut next_pier = 6.0;
    for seg in w.points.windows(2) {
        let (a, b) = (seg[0], seg[1]);
        let len = (b.x - a.x).hypot(b.y - a.y);
        if len < 1e-3 {
            continue;
        }
        let (ux, uy) = ((b.x - a.x) / len, (b.y - a.y) / len);
        let (nx, ny) = (-uy * half, ux * half);
        let k = (len / 1.0).ceil().max(1.0) as usize;
        for i in 0..k {
            let (s0, s1) = (len * i as f32 / k as f32, len * (i + 1) as f32 / k as f32);
            let (p0, p1) = (sim::map::Vec2::new(a.x + ux * s0, a.y + uy * s0), sim::map::Vec2::new(a.x + ux * s1, a.y + uy * s1));
            let (h0, h1) = (w.deck_height(along + s0).max(PATH_TOP), w.deck_height(along + s1).max(PATH_TOP));
            let l = chunks.at(lerp2(p0, p1, 0.5));
            let side = |p: sim::map::Vec2, sgn: f32| sim::map::Vec2::new(p.x + nx * sgn, p.y + ny * sgn);
            // Deck top and its 0.4 m edge.
            l.solid.colour(tone(&look::PAVEMENT, 0.85));
            l.solid.quad(to_bevy(side(p0, 1.0), h0), to_bevy(side(p1, 1.0), h1), to_bevy(side(p1, -1.0), h1), to_bevy(side(p0, -1.0), h0), Vec3::Y);
            l.solid.colour(tone(&look::PAVEMENT, 0.6));
            for sgn in [1.0f32, -1.0] {
                let out = Vec3::new(nx * sgn, 0.0, -ny * sgn);
                l.solid.quad(to_bevy(side(p0, sgn), (h0 - 0.4).max(0.0)), to_bevy(side(p1, sgn), (h1 - 0.4).max(0.0)), to_bevy(side(p1, sgn), h1), to_bevy(side(p0, sgn), h0), out);
                // Railing: a 1.1 m panel.
                l.solid.quad(to_bevy(side(p0, sgn), h0), to_bevy(side(p1, sgn), h1), to_bevy(side(p1, sgn), h1 + 1.1), to_bevy(side(p0, sgn), h0 + 1.1), out);
            }
            while along + s1 >= next_pier {
                let t = next_pier - along;
                let c = sim::map::Vec2::new(a.x + ux * t, a.y + uy * t);
                let h = w.deck_height(next_pier);
                if h > 1.0 {
                    let sq = [sim::map::Vec2::new(c.x - 0.3, c.y - 0.3), sim::map::Vec2::new(c.x + 0.3, c.y - 0.3), sim::map::Vec2::new(c.x + 0.3, c.y + 0.3), sim::map::Vec2::new(c.x - 0.3, c.y + 0.3)];
                    l.solid.walls(&sq, 0.0, h - 0.4);
                }
                next_pier += 12.0;
            }
        }
        along += len;
    }
}
