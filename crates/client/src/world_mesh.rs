
use std::collections::{BTreeMap, BTreeSet};

use bevy::prelude::*;
use sim::map::{
    Drainpipe, Opening, PipeMaterial, door_of, is_rectangle, kerb_runs, outset, pitched_roof, prop_yaw, AreaKind, Building, BuildingKind, MapData, PropKind, SurfaceKind,
    FenceMaterial, Vec2 as MapVec2, WallKind, Way, WayKind, YardKind,
};
pub use sim::map::vary;
use sim::map::{dist_to_way, ASPHALT_TOP, DECK_SIZE, DECK_TOP, FENCE_TOP_HALF_WIDTH, KERB_HALF_WIDTH, KERB_TOP, PATH_EDGE_EXTRA, PATH_EDGE_TOP, PATH_TOP, PAVEMENT_TOP, RAIL_MIN_WIDTH, RAIL_TOP, STEP_HALF_ALONG, STEP_HALF_OUT, STEP_OUT, STEP_TOP};

use crate::engine::look;
use crate::surface::{self, Surface};
use crate::vernacular;
use crate::roof_dress::{self, Piece, PieceKind};
use crate::geom::{signed_area, to_bevy, Geo};
use crate::paint::{self, candy, grass, ink, mix, shade, sw, tone};

const GROUND_Y: f32 = 0.0;
const PARK_Y: f32 = 0.004;
const YARD_Y: f32 = 0.008;
const PATCH_Y: f32 = 0.012;
const FOREGROUND_PATCH_Y: f32 = 0.016;
const POND_RIM_Y: f32 = 0.015;
const POND_Y: f32 = 0.03;

pub const CHUNK: f32 = 100.0;

#[derive(Default)]
pub struct Layers {
    pub solid: Geo,
    pub flat: Geo,
    pub lit: Geo,
    pub glow: Geo,
    pub water: Geo,
    pub glass: Geo,
    pub haze: Geo,
    pub signs: Vec<crate::signs::SignFace>,
}

pub struct StaticWorld {
    pub ground: Geo,
    pub chunks: BTreeMap<(i32, i32), Layers>,
    pub lamps: Vec<Vec3>,
    pub pools: Geo,
    pub signs: Vec<crate::signs::SignFace>,
    pub glazed: BTreeSet<(usize, usize)>,
}

impl StaticWorld {
    pub fn mesh_count(&self) -> usize {
        1 + usize::from(!self.pools.is_empty())
            + self
            .chunks
            .values()
            .map(|l| [&l.solid, &l.flat, &l.lit, &l.glow, &l.water, &l.glass, &l.haze].iter().filter(|g| !g.is_empty()).count())
            .sum::<usize>()
    }

    pub fn triangles(&self) -> usize {
        self.ground.triangles()
            + self.pools.triangles()
            + self
                .chunks
                .values()
                .map(|l| l.solid.triangles() + l.flat.triangles() + l.lit.triangles() + l.glow.triangles() + l.water.triangles() + l.glass.triangles() + l.haze.triangles())
                .sum::<usize>()
    }
}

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

type ChunkMarks = BTreeMap<(i32, i32), ([usize; 7], usize)>;

impl Chunks {
    fn at(&mut self, p: MapVec2) -> &mut Layers {
        let key = ((p.x / CHUNK).floor() as i32, (p.y / CHUNK).floor() as i32);
        self.0.entry(key).or_default()
    }

    fn mark(&self) -> ChunkMarks {
        self.0.iter().map(|(key, l)| (*key, ([l.solid.mark(), l.flat.mark(), l.lit.mark(), l.glow.mark(), l.water.mark(), l.glass.mark(), l.haze.mark()], l.signs.len()))).collect()
    }

    fn finish(&mut self, marks: &ChunkMarks, map: &MapData, height: Option<f32>) {
        if map.terrain.is_none() { return; }
        for (key, l) in &mut self.0 {
            let (starts, signs) = marks.get(key).copied().unwrap_or_default();
            for (i, g) in [&mut l.solid, &mut l.flat, &mut l.lit, &mut l.glow, &mut l.water, &mut l.glass, &mut l.haze].into_iter().enumerate() {
                if let Some(h) = height { g.translate_from(starts[i], h); }
                else if i < 4 { g.drape_from(starts[i], map); }
            }
            for sign in &mut l.signs[signs..] {
                let h = height.unwrap_or_else(|| map.ground_height(MapVec2::new(sign.corners[0].x, -sign.corners[0].z)));
                for p in &mut sign.corners { p.y += h; }
            }
        }
    }
}

pub(crate) fn centroid(poly: &[MapVec2]) -> MapVec2 {
    let n = poly.len() as f32;
    MapVec2::new(poly.iter().map(|p| p.x).sum::<f32>() / n, poly.iter().map(|p| p.y).sum::<f32>() / n)
}

fn lerp2(a: MapVec2, b: MapVec2, t: f32) -> MapVec2 {
    MapVec2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t)
}

pub const PARAPET_RISE: f32 = 0.35;
pub const PARAPET_OUT: f32 = 0.03;
pub const DOORWAY_HALF: f32 = 0.46;

pub fn roof_boxes(bd: &Building, idx: usize) -> Vec<(Vec3, Vec3)> {
    roof_dress::plan(bd, idx).pieces.iter().filter(|p| p.kind != PieceKind::Skylight).map(|p| (p.centre, p.size)).collect()
}

pub fn roof_faces(r: &sim::map::PitchedRoof) -> Vec<Vec<MapVec2>> {
    r.faces()
}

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

fn upper_walls(g: &mut Geo, b: &Building) {
    let poly = &b.footprint;
    let s = if signed_area(poly) > 0.0 { 1.0 } else { -1.0 };
    for i in 0..poly.len() {
        let (a, e) = (poly[i], poly[(i + 1) % poly.len()]);
        let (dx, dy) = (e.x - a.x, e.y - a.y);
        let n = (dx.hypot(dy) / 0.4).ceil() as usize;
        for k in 0..n {
            let (p, q) = (lerp2(a, e, k as f32 / n as f32), lerp2(a, e, (k + 1) as f32 / n as f32));
            let (hp, hq) = (sim::map::roof_height(b, p), sim::map::roof_height(b, q));
            if hp.max(hq) > b.height + 0.02 {
                g.quad(to_bevy(p, b.height), to_bevy(q, b.height), to_bevy(q, hq.max(b.height)), to_bevy(p, hp.max(b.height)), Vec3::new(dy * s, 0.0, dx * s));
            }
        }
    }
}

fn home(bd: &Building) -> bool {
    !matches!(bd.kind, BuildingKind::Shop | BuildingKind::Restaurant | BuildingKind::Shed) && matches!(bd.wall, WallKind::Brick | WallKind::Wood | WallKind::Plaster | WallKind::Stone)
}

pub(crate) fn building_paint(bd: &Building, idx: usize, map: &MapData) -> (Color, Color, bool) {
    let seed = building_seed(centroid(&bd.footprint), idx);
    let wall_c = bd.wall_colour.map(rgb3).or_else(|| vernacular::wall_colour(bd, map, seed >> 14)).unwrap_or_else(|| {
        if home(bd) { paint::facade(bd.wall, &map.region, seed >> 14, unit(seed >> 3)) } else { paint::commercial(bd.wall, &map.region, seed >> 14, unit(seed >> 3)) }
    });
    let sloped = pitched_roof(bd).is_some() || !bd.roof_faces.is_empty() && bd.roof.shape != sim::map::RoofShape::Flat;
    let roof_c = match bd.roof.colour {
        Some(rgb) => paint::photo_roof(rgb),
        None if sloped => paint::roof_for(&map.region, bd.roof.clay_tile, bd.roof.metal, seed >> 20, unit(seed >> 5)),
        None => paint::flat_roof(roof_dress::plan(bd, idx).variant, unit(seed >> 5)),
    };
    (wall_c, roof_c, sloped)
}

fn building(c: &mut Chunks, pools: &mut Geo, glazed: &mut BTreeSet<(usize, usize)>, bd: &Building, idx: usize, map: &MapData) {
    let (roads, stores) = (&map.roads[..], map.stores_in(idx));
    let cen = centroid(&bd.footprint);
    let seed = building_seed(cen, idx);
    if bd.kind == BuildingKind::Greenhouse && bd.roof_faces.is_empty() {
        greenhouse(c.at(cen), &bd.footprint, bd.height + bd.roof.rise_m);
        return;
    }
    let (wall_c, roof_c, sloped) = building_paint(bd, idx, map);
    let home = home(bd);
    let dark = shade(wall_c, 0.78);
    let trim = tone(&look::PAVEMENT, 0.96);
    let poly = &bd.footprint;
    let s = if signed_area(poly) > 0.0 { 1.0 } else { -1.0 };
    let h = bd.height;
    let l = c.at(cen);

    let (wall_s, bond) = vernacular::wall(bd.wall, map);
    let upper = vernacular::upper_wall(bd, map).map(|(kind, colour)| (vernacular::wall(kind, map), colour));
    let split = if upper.is_some() { (h / bd.storey_count().max(1) as f32).max(2.6).min(h) } else { h };
    let door_at = door_of(bd, roads);
    let base = map.buildings[idx].base_m;
    let edge = |i: usize| (poly[i], poly[(i + 1) % poly.len()]);
    let open = |p: &&sim::map::Passage| p.kind == sim::map::PassageKind::OpenDoor && !matches!(bd.kind, BuildingKind::Shed | BuildingKind::Garage);
    let ajar: Vec<(usize, f32, f32, f32, MapVec2)> = map.interior_of(idx).map_or(Vec::new(), |it| it.passages.iter().filter(open).collect()).iter().map(|p| {
        let i = (0..poly.len()).min_by(|&i, &j| sim::map::dist_seg(p.a, edge(i).0, edge(i).1).total_cmp(&sim::map::dist_seg(p.a, edge(j).0, edge(j).1))).unwrap_or(0);
        let (a, b) = edge(i);
        let along = ((p.a.x - a.x) * (b.x - a.x) + (p.a.y - a.y) * (b.y - a.y)) / (b.x - a.x).hypot(b.y - a.y);
        (i, along, p.bottom_z - base, (p.bottom_z - base + 2.0).min(split - 0.05), p.a)
    }).collect();
    let opens: Vec<MapVec2> = ajar.iter().map(|o| o.4).collect();
    let holed = |g: &mut Geo, poly: &[MapVec2], top: f32| {
        for i in 0..poly.len() {
            let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
            let len = (b.x - a.x).hypot(b.y - a.y);
            let at = |d: f32, y: f32| to_bevy(lerp2(a, b, d / len.max(1e-6)), y);
            let mut gaps: Vec<(f32, f32, f32, f32)> = ajar.iter().filter(|o| o.0 == i).map(|o| (o.1 - DOORWAY_HALF, o.1 + DOORWAY_HALF, o.2.min(top), o.3.min(top))).collect();
            gaps.sort_by(|p, q| p.0.total_cmp(&q.0));
            let ends = gaps.iter().map(|o| o.0).chain([len]);
            let solid = [0.0].into_iter().chain(gaps.iter().map(|o| o.1)).zip(ends).map(|(d0, d1)| (d0, d1, 0.0, top));
            for (d0, d1, y0, y1) in solid.chain(gaps.iter().flat_map(|o| [(o.0, o.1, 0.0, o.2), (o.0, o.1, o.3, top)])) {
                if d1 - d0 > 1e-3 && y1 - y0 > 1e-3 {
                    g.quad(at(d0, y0), at(d1, y0), at(d1, y1), at(d0, y1), Vec3::new((b.y - a.y) * s, 0.0, (b.x - a.x) * s));
                }
            }
        }
    };
    l.solid.paint(wall_c, wall_s, bond);
    holed(&mut l.solid, poly, split);
    if let Some(((surface, variant), colour)) = upper {
        l.solid.paint(colour, surface, variant);
        l.solid.walls(poly, split, h);
    }
    l.solid.paint(dark, if bd.wall == WallKind::Wood { Surface::Concrete } else { wall_s }, bond);
    holed(&mut l.solid, &outset(poly, 0.04), 0.5);

    let plan = roof_dress::plan(bd, idx);
    let roof_s = if sloped { vernacular::pitched_roof(bd, map) } else { Surface::Membrane };
    if !bd.roof_faces.is_empty() {
        l.solid.paint(roof_c, roof_s, 0.0);
        for face in bd.roof_faces.iter().chain(&bd.roof_completion) {
            let points: Vec<_> = face.vertices.iter().map(|v| MapVec2::new(v[0], v[1])).collect();
            let at = |p: MapVec2| to_bevy(p, face.vertices.iter().find(|v| (v[0] - p.x).abs() + (v[1] - p.y).abs() < 0.001).map_or(bd.height, |v| v[2]));
            for [a, b, c] in crate::geom::triangulate(&points) {
                let (a, b, c) = (at(a), at(b), at(c));
                let n = (b - a).cross(c - a);
                l.solid.tri(a, b, c, if n.y >= 0.0 { n } else { -n });
            }
        }
        let ((surface, variant), colour) = upper.unwrap_or(((wall_s, bond), wall_c));
        l.solid.paint(colour, surface, variant);
        upper_walls(&mut l.solid, bd);
    } else if let Some(roof) = pitched_roof(bd) {
        l.solid.paint(roof_c, roof_s, 0.0);
        let over = outset(poly, sim::map::ROOF_OVERHANG);
        let rect = is_rectangle(poly) && bd.roof.shape == sim::map::RoofShape::Auto;
        for face in roof_faces(&roof) {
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
            l.solid.paint(roof_c, roof_s, 0.0);
        }
        l.solid.colour(dark);
        for [a, b2, c2] in crate::geom::triangulate(&over) {
            l.solid.tri(to_bevy(a, roof.eave), to_bevy(b2, roof.eave), to_bevy(c2, roof.eave), Vec3::NEG_Y);
        }
        let ((surface, variant), colour) = upper.unwrap_or(((wall_s, bond), wall_c));
        l.solid.paint(colour, surface, variant);
        upper_walls(&mut l.solid, bd);
        for piece in &plan.pieces {
            draw_piece(&mut l.solid, piece);
        }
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
        l.solid.paint(roof_c, Surface::Membrane, 0.0);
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
        for piece in &plan.pieces {
            draw_piece(&mut l.solid, piece);
        }
    }

    if matches!(bd.kind, BuildingKind::Shed | BuildingKind::Garage) {
        outbuilding(c, bd, idx, roads, wall_c, trim, seed);
        return;
    }
    let n = poly.len();
    let door_edge = door_at.map(|d| d.edge);
    let units = if stores.is_empty() { Vec::new() } else { shop_units(map, idx) };

    let fa = vernacular::facade(bd, map, wall_c, seed >> 2);
    let (wall_s, bond) = vernacular::wall(bd.wall, map);
    let flat_top = pitched_roof(bd).is_none();
    let storeys = bd.storey_count() as i32;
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
        let cols = (len / fa.bay_w).floor().max(1.0) as i32;
        let is_door = Some(i) == door_edge;
        let door_s = door_at.filter(|_| is_door).map_or(len * 0.5, |dd| (dd.at.x - a.x) * ux + (dd.at.y - a.y) * uy);
        let garage = if home && h >= 2.5 { garage_span(map, a, b, (ox, oy)) } else { None }
            .filter(|&(g0, g1)| !(is_door && g0 < len * 0.5 + 0.9 && g1 > len * 0.5 - 0.9));
        if let Some((g0, g1)) = garage {
            garage_door(&mut c.at(cen).solid, &at, g0, g1, yaw, trim, seed);
        }
        let mid = MapVec2::new((a.x + b.x) * 0.5, (a.y + b.y) * 0.5);
        if let Some(band) = fa.string_course {
            let l = c.at(cen);
            l.solid.colour(band);
            for row in 1..storeys {
                let y = row as f32 * fa.storey_h;
                if y < h - 0.5 {
                    l.solid.cuboid(to_bevy(MapVec2::new(mid.x + ox * 0.04, mid.y + oy * 0.04), y), Vec3::new(len + 0.08, 0.16, 0.08), yaw);
                }
            }
        }
        if let (Some(cornice), true) = (fa.cornice, flat_top) {
            let l = c.at(cen);
            l.solid.colour(cornice);
            l.solid.cuboid(to_bevy(MapVec2::new(mid.x + ox * 0.14, mid.y + oy * 0.14), h - 0.12), Vec3::new(len + 0.3, 0.24, 0.28), yaw);
            l.solid.cuboid(to_bevy(MapVec2::new(mid.x + ox * 0.06, mid.y + oy * 0.06), h - 0.4), Vec3::new(len + 0.12, 0.3, 0.12), yaw);
        }
        for &(_, d, low, high, _) in ajar.iter().filter(|o| o.0 == i) {
            let l = c.at(cen);
            let (deep, mid, tall) = (sim::map::OUTER_WALL_M, (low + high) * 0.5, high - low);
            let swing = (ux * 0.26 - ox * 0.966, uy * 0.26 - oy * 0.966);
            let hinge = at(d - DOORWAY_HALF, 0.0);
            l.solid.colour(front_door(bd, idx));
            l.solid.cuboid(to_bevy(MapVec2::new(hinge.x + swing.0 * deep * 0.5, hinge.y + swing.1 * deep * 0.5), mid), Vec3::new(deep / 0.966, tall, 0.04), swing.1.atan2(swing.0));
            l.solid.colour(trim);
            for side in [-1.0, 1.0] {
                l.solid.cuboid(to_bevy(at(d + side * (DOORWAY_HALF + 0.03), -deep * 0.5), mid), Vec3::new(0.04, tall, deep), yaw);
            }
            l.solid.cuboid(to_bevy(at(d, -deep * 0.5), high + 0.03), Vec3::new(DOORWAY_HALF * 2.0 + 0.1, 0.04, deep), yaw);
            l.solid.colour(candy(20, 20, 24));
            let corner = |sd: f32, y: f32| to_bevy(at(d + sd * (DOORWAY_HALF + 0.05), -deep), y);
            l.solid.quad(corner(-1.0, low), corner(1.0, low), corner(1.0, high + 0.05), corner(-1.0, high + 0.05), Vec3::new(ox, 0.0, -oy));
        }
        let mut openings = Vec::new();
        if let Some(it) = map.interior_of(idx) {
            for (wi, w) in it.windows.iter().enumerate() {
                if sim::map::dist_seg(w.a, a, b) > 0.05 || sim::map::dist_seg(w.b, a, b) > 0.05 { continue; }
                let mid = lerp2(w.a, w.b, 0.5);
                let d = (mid.x - a.x) * ux + (mid.y - a.y) * uy;
                let row = it.levels.iter().take(w.level as usize + 1).filter(|l| l.kind == sim::map::LevelKind::Storey).count().saturating_sub(1) as i32;
                openings.push((row, d, (w.b.x - w.a.x).hypot(w.b.y - w.a.y), w.top_z - w.sill_z, (w.top_z + w.sill_z) * 0.5 - base, Some(wi), crate::indoor::ajar(it, w).map_or(0.0, |p| p.headroom_m)));
            }
        } else {
            for k in 0..cols { for row in 0..storeys {
                openings.push((row, len * (k as f32 + 0.5) / cols as f32, fa.win_w.min(len * 0.6), fa.win_h, row as f32 * fa.storey_h + fa.sill0 + fa.win_h * 0.5, None, 0.0));
            } }
        }
        if home { for k in 0..cols {
            if (2 * k + 1 - cols).abs() <= 1 { openings.push((storeys, len * (k as f32 + 0.5) / cols as f32, fa.win_w.min(0.95), fa.win_h.min(1.1), h + 0.9, None, 0.0)); }
        } }
        for (row, d, ww, wh, y, wi, raised) in openings {
                let limit = if row == storeys { [-0.5, 0.0, 0.5].into_iter().map(|s| sim::map::roof_height(bd, at(d + ww * s, -0.02))).fold(f32::INFINITY, f32::min) } else { h };
                if y + wh * 0.5 > limit - 0.25 {
                    continue;
                }
                if is_door && row == 0 && (d - door_s).abs() < ww * 0.5 + 0.7 {
                    continue;
                }
                if row == 0 && garage.is_some_and(|(g0, g1)| d > g0 - 0.7 && d < g1 + 0.7) {
                    continue;
                }
                if y < 4.2 && units.iter().any(|u| u.edge == i && (d - u.t).abs() < u.width * 0.5 + 0.6) {
                    continue;
                }
                if map.buildings.iter().enumerate().any(|(bi, other)| bi != idx && other.base_m + other.height > map.buildings[idx].base_m + y && sim::map::point_in_polygon(at(d, 0.3), &other.footprint)) { continue; }
                glazed.extend(wi.map(|wi| (idx, wi)));
                let sh = vary(a.x + d, a.y + y, 31 + idx as u32);
                let lit = sh % 100 < 52;
                let l = c.at(cen);
                let rv = fa.reveal;
                let ((surface, variant), colour) = upper.filter(|_| y >= split).unwrap_or(((wall_s, bond), wall_c));
                l.solid.paint(shade(colour, 0.9), surface, variant);
                for sgn in [-1.0f32, 1.0] {
                    l.solid.cuboid(to_bevy(at(d + sgn * (ww * 0.5 + 0.06), rv * 0.5), y), Vec3::new(0.12, wh + 0.24, rv), yaw);
                }
                l.solid.cuboid(to_bevy(at(d, rv * 0.5), y + wh * 0.5 + 0.06), Vec3::new(ww + 0.24, 0.12, rv), yaw);
                l.solid.cuboid(to_bevy(at(d, rv * 0.5), y - wh * 0.5 - 0.04), Vec3::new(ww + 0.24, 0.08, rv), yaw);
                let pane = |g: &mut Geo| {
                    let corner = |sx: f32, sy: f32| to_bevy(at(d + sx * ww * 0.5, 0.04), y + sy * wh * 0.5);
                    g.quad(corner(-1.0, -1.0), corner(1.0, -1.0), corner(1.0, 1.0), corner(-1.0, 1.0), Vec3::new(ox, 0.0, -oy));
                };
                if lit {
                    let col = match sh >> 8 & 3 {
                        0 => paint::raw(255, 190, 100),
                        _ => paint::raw(255, 210, 122),
                    };
                    l.lit.colour(col);
                    pane(&mut l.lit);
                    if row == 0 {
                        let spill = (255, 196, 110);
                        let (out, along) = (Vec3::new(ox, 0.0, -oy), Vec3::new(ux, 0.0, -uy));
                        window_spill(pools, to_bevy(at(d, 0.05), 0.075), out, along, spill, 3.6, ww);
                    }
                } else {
                    l.solid.colour(sw(&look::WINDOW_GLASS));
                    pane(&mut l.solid);
                }
                let fw = 0.06;
                l.solid.colour(fa.frame);
                for sgn in [-1.0f32, 1.0] {
                    l.solid.cuboid(to_bevy(at(d + sgn * (ww * 0.5 - fw * 0.5), 0.05), y), Vec3::new(fw, wh, 0.06), yaw);
                    l.solid.cuboid(to_bevy(at(d, 0.05), y + sgn * (wh * 0.5 - fw * 0.5)), Vec3::new(ww, fw, 0.06), yaw);
                }
                let (pc, pr) = if wh < 0.9 { (1, 1) } else { fa.panes };
                for q in 1..pc {
                    let x = d - ww * 0.5 + ww * q as f32 / pc as f32;
                    l.solid.cuboid(to_bevy(at(x, 0.05), y), Vec3::new(0.03, wh, 0.04), yaw);
                }
                for q in 1..pr {
                    let yy = y - wh * 0.5 + wh * q as f32 / pr as f32;
                    let thick = if pr == 2 { 0.07 } else { 0.03 };
                    l.solid.cuboid(to_bevy(at(d, 0.05), yy), Vec3::new(ww, thick, 0.04), yaw);
                }
                if raised > 0.0 {
                    let up = raised.clamp(0.15, wh * 0.5 - 0.06);
                    l.solid.colour(candy(8, 8, 10));
                    let corner = |sx: f32, sy: f32| to_bevy(at(d + sx * (ww * 0.5 - fw), 0.075), y - wh * 0.5 + sy * up);
                    l.solid.quad(corner(-1.0, 0.0), corner(1.0, 0.0), corner(1.0, 1.0), corner(-1.0, 1.0), Vec3::new(ox, 0.0, -oy));
                    l.solid.colour(fa.frame);
                    for rail in [up, up + wh * 0.5] {
                        l.solid.cuboid(to_bevy(at(d, 0.07), y - wh * 0.5 + rail), Vec3::new(ww - fw, 0.06, 0.05), yaw);
                    }
                }
                if let Some(lc) = fa.lintel {
                    l.solid.colour(lc);
                    l.solid.cuboid(to_bevy(at(d, rv + 0.015), y + wh * 0.5 + 0.13), Vec3::new(ww + 0.34, 0.2, 0.05), yaw);
                }
                if let Some(sc) = fa.sill {
                    l.solid.colour(sc);
                    l.solid.cuboid(to_bevy(at(d, rv + 0.05), y - wh * 0.5 - 0.05), Vec3::new(ww + 0.22, 0.07, 0.14), yaw);
                }
                if fa.shutters && ww <= 1.4 {
                    let shutter = pick(&[candy(60, 87, 67), candy(54, 64, 78), candy(112, 55, 43), candy(80, 91, 81)], seed >> 24);
                    l.solid.paint(shutter, Surface::Boards, 0.0);
                    for sgn in [-1.0f32, 1.0] {
                        let center = d + sgn * (ww * 0.5 + 0.34);
                        l.solid.cuboid(to_bevy(at(center, rv + 0.02), y), Vec3::new(0.44, wh + 0.1, 0.04), yaw);
                        l.solid.colour(shade(shutter, 0.72));
                        for rail in [-0.38, 0.38] {
                            l.solid.cuboid(to_bevy(at(center, rv + 0.05), y + wh * rail), Vec3::new(0.4, 0.055, 0.025), yaw);
                        }
                        l.solid.paint(shutter, Surface::Boards, 0.0);
                    }
                }
        }
        if is_door {
            let d = door_s;
            let l = c.at(cen);
            let shop_here = !units.is_empty() || matches!(bd.kind, BuildingKind::Shop | BuildingKind::Restaurant) || !stores.is_empty();
            if !shop_here && !ajar.iter().any(|o| o.0 == i && (o.1 - d).abs() < 1.0) {
                l.solid.colour(front_door(bd, idx));
                l.solid.cuboid(to_bevy(at(d, 0.05), 1.0), Vec3::new(1.0, 2.0, 0.12), yaw);
            }
            l.solid.colour(sw(&look::PAVEMENT));
            l.solid.cuboid(
                to_bevy(at(d, STEP_OUT), STEP_TOP * 0.5),
                Vec3::new(STEP_HALF_ALONG * 2.0, STEP_TOP, STEP_HALF_OUT * 2.0),
                yaw,
            );
            l.lit.colour(look::WINDOW_GLOW.colour());
            l.lit.cuboid(to_bevy(at(d + 0.95, 0.12), 2.35), Vec3::new(0.2, 0.3, 0.16), yaw);
            pool_disc(pools, to_bevy(at(d + 0.95, 1.2), 0.072), 2.6, (255, 190, 100), 0.5);
            let look = shop_look(map, bd);
            if !units.is_empty() {
                shopfronts(l, &units, seed, look, &opens);
            } else if matches!(bd.kind, BuildingKind::Shop | BuildingKind::Restaurant) || !stores.is_empty() {
                storefront(l, stores, seed, &at, d, len, h, (ux, uy), (ox, oy), look, &opens);
            }
        }
        let shop = !units.is_empty() || matches!(bd.kind, BuildingKind::Shop | BuildingKind::Restaurant) || !stores.is_empty();
        let street = map.roads.iter().chain(&map.alleys).chain(&map.paths).any(|w| w.width > 2.5 && dist_to_way(at(len * 0.5, 9.0), w) < w.width * 0.5 + 4.0);
        if is_door || street {
            front_extras(&mut c.at(cen).solid, &Front { bd, map, fa: &fa, at: &at, len, door: (is_door && !shop).then_some(door_s), garage, wall: wall_c, roof: roof_c, trim, cols, seed });
        }
    }
}

pub fn front_door(bd: &Building, idx: usize) -> Color {
    let door = pick(&[(236, 234, 228), (120, 82, 56), (34, 34, 38), (40, 56, 92), (120, 36, 40), (96, 112, 92), (150, 112, 76), (236, 234, 228)], building_seed(centroid(&bd.footprint), idx) >> 6);
    candy(door.0, door.1, door.2)
}

struct Front<'a> {
    bd: &'a Building,
    map: &'a MapData,
    fa: &'a vernacular::Facade,
    at: &'a dyn Fn(f32, f32) -> MapVec2,
    len: f32,
    door: Option<f32>,
    garage: Option<(f32, f32)>,
    wall: Color,
    roof: Color,
    trim: Color,
    cols: i32,
    seed: u32,
}

fn front_extras(g: &mut Geo, f: &Front) {
    let p = |d: f32, out: f32, y: f32| to_bevy((f.at)(d, out), y);
    let (a, b) = ((f.at)(0.0, 0.0), (f.at)(1.0, 0.0));
    let yaw = (b.y - a.y).atan2(b.x - a.x);
    let (h, fa, storeys) = (f.bd.height, f.fa, f.bd.storey_count() as i32);
    let col = |k: i32| f.len * (k as f32 + 0.5) / f.cols as f32;
    let clear = |d: f32, out: f32| {
        let q = (f.at)(d, out);
        !f.map.is_blocked(q) && !f.map.roads.iter().any(|w| dist_to_way(q, w) < w.width * 0.5 + 0.5)
    };
    let free = |d0: f32, d1: f32| f.garage.is_none_or(|(g0, g1)| d1 < g0 - 0.3 || d0 > g1 + 0.3);
    if let (true, Some(door)) = (fa.porch && f.len >= 4.0, f.door) {
        let pw = (f.len * 0.55).clamp(2.4, 6.5).min(f.len - 0.4);
        let c0 = door.clamp(pw * 0.5 + 0.2, f.len - pw * 0.5 - 0.2);
        let (deep, floor, top) = (2.1, 0.45, (fa.storey_h - 0.2).min(h - 0.3));
        if free(c0 - pw * 0.5, c0 + pw * 0.5) && clear(c0, deep + 1.2) && clear(c0 - pw * 0.5, deep) && clear(c0 + pw * 0.5, deep) {
            g.paint(shade(f.trim, 0.72), Surface::Boards, 0.5);
            g.cuboid(p(c0, deep * 0.5, floor * 0.5), Vec3::new(pw, floor, deep), yaw);
            g.cuboid(p(door, deep + 0.3, floor * 0.33), Vec3::new(1.4, floor * 0.66, 0.6), yaw);
            g.colour(f.trim);
            let n = (pw / 2.2).ceil() as i32 + 1;
            for j in 0..n {
                let x = c0 - pw * 0.5 + 0.1 + (pw - 0.2) * j as f32 / (n - 1) as f32;
                g.cuboid(p(x, deep - 0.12, (floor + top) * 0.5), Vec3::new(0.14, top - floor, 0.14), yaw);
            }
            for (x0, x1) in [(c0 - pw * 0.5, door - 0.75), (door + 0.75, c0 + pw * 0.5)] {
                if x1 - x0 > 0.2 {
                    g.cuboid(p((x0 + x1) * 0.5, deep - 0.12, floor + 0.85), Vec3::new(x1 - x0, 0.07, 0.07), yaw);
                }
            }
            g.cuboid(p(c0, deep - 0.12, top - 0.12), Vec3::new(pw, 0.24, 0.16), yaw);
            g.colour(f.roof);
            let (x0, x1, rise) = (c0 - pw * 0.5 - 0.15, c0 + pw * 0.5 + 0.15, 0.5);
            g.quad(p(x0, 0.0, top + rise), p(x1, 0.0, top + rise), p(x1, deep + 0.3, top), p(x0, deep + 0.3, top), Vec3::Y);
            g.quad(p(x0, 0.0, top + rise - 0.1), p(x1, 0.0, top + rise - 0.1), p(x1, deep + 0.3, top - 0.1), p(x0, deep + 0.3, top - 0.1), -Vec3::Y);
        }
    }
    if let (true, Some(door)) = (fa.bay_storeys > 0 && f.len >= 4.5, f.door) {
        let d = (0..f.cols).map(col).filter(|d| (d - door).abs() > 1.9 && *d > 1.2 && *d < f.len - 1.2).max_by(|x, y| (x - door).abs().total_cmp(&(y - door).abs()));
        if let Some(d) = d.filter(|&d| free(d - 1.2, d + 1.2) && clear(d, 1.2)) {
            let top = (fa.bay_storeys as f32 * fa.storey_h - 0.1).min(h - 0.3);
            let shape = [(-1.1, 0.0), (-0.75, 0.65), (0.75, 0.65), (1.1, 0.0)];
            let poly: Vec<MapVec2> = shape.iter().map(|&(x, o)| (f.at)(d + x, o)).collect();
            g.colour(f.wall);
            g.walls(&poly, -0.2, top);
            g.colour(f.trim);
            g.walls(&poly, top, top + 0.22);
            g.colour(f.roof);
            g.polygon(&poly, top + 0.22);
            for row in 0..fa.bay_storeys as i32 {
                let y = row as f32 * fa.storey_h + fa.sill0 + fa.win_h * 0.5;
                if y + fa.win_h * 0.5 > top {
                    continue;
                }
                for w in shape.windows(2) {
                    let (x, o) = ((w[0].0 + w[1].0) * 0.5, (w[0].1 + w[1].1) * 0.5);
                    let (q0, q1) = ((f.at)(d + w[0].0, w[0].1), (f.at)(d + w[1].0, w[1].1));
                    let (l, face) = ((q1.x - q0.x).hypot(q1.y - q0.y), (q1.y - q0.y).atan2(q1.x - q0.x));
                    let out = |k: f32| { let (cx, cz) = (-(w[1].1 - w[0].1), w[1].0 - w[0].0); let n = cx.hypot(cz); (f.at)(d + x + cx / n * k, o + cz / n * k) };
                    g.colour(fa.frame);
                    g.cuboid(to_bevy(out(0.02), y), Vec3::new(l - 0.16, fa.win_h + 0.08, 0.05), face);
                    g.colour(sw(&look::WINDOW_GLASS));
                    g.cuboid(to_bevy(out(0.04), y), Vec3::new(l - 0.3, fa.win_h - 0.08, 0.04), face);
                }
            }
        }
    }
    if let Some((rail, iron)) = fa.balcony {
        for row in 1..storeys {
            if iron && row != 1 && row != storeys - 1 {
                continue;
            }
            let y = row as f32 * fa.storey_h;
            for k in 0..f.cols {
                if !iron && (k + (f.seed & 1) as i32) % 2 == 1 {
                    continue;
                }
                let (d, wide, deep) = (col(k), (fa.win_w + if iron { 0.5 } else { 1.0 }).min(f.len / f.cols as f32), if iron { 0.45 } else { 1.2 });
                if !iron && !clear(d, deep + 0.2) {
                    continue;
                }
                g.colour(if iron { tone(&look::PAVEMENT, 0.85) } else { tone(&look::CONCRETE, 1.1) });
                g.cuboid(p(d, deep * 0.5, y + 0.08), Vec3::new(wide, 0.16, deep), yaw);
                g.colour(rail);
                if iron || f.seed >> 3 & 1 == 0 {
                    g.cuboid(p(d, deep - 0.03, y + 1.05), Vec3::new(wide, 0.05, 0.05), yaw);
                    let bars = (wide / 0.14) as i32;
                    for j in 0..=bars {
                        g.cuboid(p(d - wide * 0.5 + wide * j as f32 / bars as f32, deep - 0.03, y + 0.6), Vec3::new(0.025, 0.9, 0.025), yaw);
                    }
                } else {
                    g.cuboid(p(d, deep - 0.03, y + 0.6), Vec3::new(wide, 0.9, 0.05), yaw);
                }
            }
        }
    }
    if fa.dormers && f.cols >= 2 {
        let ks: Vec<i32> = if f.cols >= 4 { vec![1, f.cols - 2] } else { vec![f.cols / 2] };
        for d in ks.into_iter().map(col) {
            let rh = |t: f32| sim::map::roof_height(f.bd, (f.at)(d, -t));
            let (t0, y0) = (0.7, rh(0.7));
            if y0 < h + 0.2 || [-0.8f32, 0.8].iter().any(|s| (sim::map::roof_height(f.bd, (f.at)(d + s, -t0)) - y0).abs() > 0.15) {
                continue;
            }
            let Some(t1) = (1..40).map(|i| t0 + i as f32 * 0.15).find(|&t| rh(t) >= y0 + 1.45) else { continue };
            let ty = y0 + 1.45;
            g.paint(f.wall, Surface::Render, 0.0);
            g.cuboid(p(d, -t0, (y0 + ty) * 0.5), Vec3::new(1.7, ty - y0 + 0.1, 0.1), yaw);
            for s in [-0.85f32, 0.85] {
                g.tri(p(d + s, -t0, y0 - 0.05), p(d + s, -t0, ty), p(d + s, -t1, ty), p(d + s, 0.0, 0.0) - p(d, 0.0, 0.0));
            }
            g.colour(f.roof);
            g.cuboid(p(d, -(t0 + t1) * 0.5 + 0.1, ty + 0.06), Vec3::new(2.0, 0.12, t1 - t0 + 0.35), yaw);
            g.colour(fa.frame);
            g.cuboid(p(d, -t0 + 0.06, y0 + 0.75), Vec3::new(1.1, 1.0, 0.04), yaw);
            g.colour(sw(&look::WINDOW_GLASS));
            g.cuboid(p(d, -t0 + 0.08, y0 + 0.75), Vec3::new(0.95, 0.86, 0.04), yaw);
        }
    }
}

fn outbuilding(c: &mut Chunks, bd: &Building, idx: usize, roads: &[Way], wall_c: Color, trim: Color, seed: u32) {
    let poly = &bd.footprint;
    let cen = centroid(poly);
    let l = c.at(cen);
    let g = &mut l.solid;
    let s = if signed_area(poly) > 0.0 { 1.0 } else { -1.0 };
    let n = poly.len();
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
    let door = if w >= 4.6 { 4.9f32.min(w + 0.3) } else { 2.7f32.min(w + 0.3) };
    let m = (best.0 + best.1) * 0.5;
    Some(((m - door * 0.5).max(0.25), (m + door * 0.5).min(len - 0.25)))
}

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

fn road_axis(map: &MapData, p: MapVec2) -> Option<(usize, MapVec2, MapVec2)> {
    map.roads.iter().enumerate().flat_map(|(i, road)| road.points.windows(2).filter_map(move |s| {
        let (dx, dy) = (s[1].x - s[0].x, s[1].y - s[0].y);
        let len = dx.hypot(dy);
        if len < 0.01 { return None; }
        let dir = MapVec2::new(dx / len, dy / len);
        let t = ((p.x - s[0].x) * dir.x + (p.y - s[0].y) * dir.y).clamp(0.0, len);
        let on = MapVec2::new(s[0].x + dir.x * t, s[0].y + dir.y * t);
        Some((i, on, dir))
    })).min_by(|a, b| (p.x - a.1.x).hypot(p.y - a.1.y).total_cmp(&(p.x - b.1.x).hypot(p.y - b.1.y)))
}

fn overhead_wires(c: &mut Chunks, map: &MapData) {
    let poles: Vec<_> = map.props.iter().enumerate().filter(|(_, p)| p.kind == PropKind::UtilityPole).map(|(i, p)| (i, p.pos)).collect();
    let axes: Vec<_> = poles.iter().map(|(_, p)| road_axis(map, *p)).collect();
    let height = |i: usize| map.fixture_details.iter().find(|d| d.prop == poles[i].0 as u32).and_then(|d| d.height_m).unwrap_or(9.0).clamp(3.0, 25.0) - 0.4;
    let mut pairs = std::collections::BTreeSet::new();
    for (i, (_, a)) in poles.iter().enumerate() {
        let Some((road, on, dir)) = axes[i] else { continue; };
        let side_a = (a.x - on.x) * -dir.y + (a.y - on.y) * dir.x;
        for sign in [-1.0, 1.0] {
            let next = poles.iter().enumerate().filter_map(|(j, (_, b))| {
                let (other, near, _) = axes[j]?;
                let len = (b.x - a.x).hypot(b.y - a.y);
                let along = (b.x - a.x) * dir.x + (b.y - a.y) * dir.y;
                let side_b = (b.x - near.x) * -dir.y + (b.y - near.y) * dir.x;
                let same = road == other || map.roads[road].name.is_some() && map.roads[road].name == map.roads[other].name;
                if i == j || !same || !(5.0..48.0).contains(&len) || along * sign < len * 0.75 || side_a * side_b < -0.5 { return None; }
                let clear = (1..6).all(|k| {
                    let t = k as f32 / 6.0;
                    let p = lerp2(*a, *b, t);
                    let z = map.ground_height(*a) * (1.0 - t) + map.ground_height(*b) * t + height(i) * (1.0 - t) + height(j) * t - 0.6;
                    dist_to_way(p, &map.roads[road]) <= map.roads[road].outer_half() + 4.0 && !map.buildings.iter().any(|b| inside_poly(p, &b.footprint) && sim::map::roof_height(b, p) > z - 0.2)
                });
                clear.then_some((len, j))
            }).min_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((_, j)) = next { pairs.insert((i.min(j), i.max(j))); }
        }
    }
    let wire = mix(ink(), tone(&look::ROAD, 0.5), 0.3);
    for (i, j) in pairs {
        let (a, b) = (poles[i].1, poles[j].1);
        let l = c.at(lerp2(a, b, 0.5));
        l.solid.colour(wire);
        let len = (b.x - a.x).hypot(b.y - a.y).max(0.1);
        let side = MapVec2::new(-(b.y - a.y) / len, (b.x - a.x) / len);
        for k in [-0.95f32, 0.0, 0.95] {
            let off = |p: MapVec2| MapVec2::new(p.x + side.x * k, p.y + side.y * k);
            let n = 6;
            let pt = |t: f32| {
                let q = lerp2(off(a), off(b), t);
                to_bevy(q, (map.ground_height(a) + height(i)) * (1.0 - t) + (map.ground_height(b) + height(j)) * t - 4.0 * t * (1.0 - t) * (0.25 + len * 0.006))
            };
            for s in 0..n {
                let (p0, p1) = (pt(s as f32 / n as f32), pt((s + 1) as f32 / n as f32));
                let d = p1 - p0;
                l.solid.taper(p0, d.normalize_or_zero(), d.length(), 0.008, 0.008, 5);
            }
        }
    }
}



#[allow(clippy::too_many_arguments)]
pub(crate) fn big_store(stores: &[sim::map::Store], len: f32) -> bool {
    use sim::map::StoreCategory as C;
    len >= 24.0 && stores.iter().any(|s| matches!(s.category, C::Supermarket | C::Department | C::Hardware | C::Furniture | C::Electronics | C::Sports))
}

pub(crate) fn sign_slots(stores: &[sim::map::Store], len: f32, h: f32) -> (f32, f32, f32, f32) {
    let n = stores.len().clamp(1, 6);
    if big_store(stores, len) {
        let width = (len * 0.55).min(18.0 * n as f32);
        (width, width / n as f32, (h - 1.0).max(3.2), 1.5)
    } else {
        let width = (len * 0.85).min(4.0 * n as f32);
        (width, width / n as f32, (h - 0.6).min(3.3).max(2.4), 0.6)
    }
}

const SHOP_UNIT_M: f32 = 8.0;

#[derive(Clone, Debug)]
pub(crate) struct ShopUnit {
    pub store: sim::map::Store,
    pub edge: usize,
    pub t: f32,
    pub centre: MapVec2,
    pub along: MapVec2,
    pub out: MapVec2,
    pub width: f32,
    pub sign_y: f32,
    pub anchor: bool,
}

pub(crate) fn building_seed(cen: MapVec2, idx: usize) -> u32 {
    vary(cen.x, cen.y, 17 + idx as u32)
}

pub(crate) fn shop_units(map: &MapData, bi: usize) -> Vec<ShopUnit> {
    let b = &map.buildings[bi];
    let stores = anchor_first(map.stores_in(bi));
    if stores.is_empty() {
        return Vec::new();
    }
    let Some(door) = door_of(b, &map.roads) else { return Vec::new() };
    let poly = &b.footprint;
    let n = poly.len();
    let s = if signed_area(poly) > 0.0 { 1.0 } else { -1.0 };
    let wall = |e: usize| {
        let (a, c) = (poly[e], poly[(e + 1) % n]);
        let len = (c.x - a.x).hypot(c.y - a.y).max(1e-3);
        let u = MapVec2::new((c.x - a.x) / len, (c.y - a.y) / len);
        (a, u, MapVec2::new(u.y * s, -u.x * s), len)
    };
    let open = |e: usize| {
        let (a, u, o, len) = wall(e);
        let m = MapVec2::new(a.x + u.x * len * 0.5 + o.x * 3.0, a.y + u.y * len * 0.5 + o.y * 3.0);
        !map.buildings.iter().enumerate().any(|(j, ob)| j != bi && sim::map::point_in_polygon(m, &ob.footprint))
    };
    let small_y = (b.height - 0.6).min(3.3).max(2.4);
    let mut slots: Vec<(usize, f32, f32, bool)> = Vec::new();
    let (_, du, _, dlen) = wall(door.edge);
    let t0 = ((door.at.x - poly[door.edge].x) * du.x + (door.at.y - poly[door.edge].y) * du.y).clamp(0.0, dlen);
    let big = big_store(&stores, dlen);
    let mut spans: Vec<(usize, f32, f32, f32)> = Vec::new();
    if big {
        let aw = (dlen * 0.45).clamp(16.0, 40.0).min(dlen - 1.0);
        let c = t0.clamp(aw * 0.5 + 0.5, dlen - aw * 0.5 - 0.5);
        slots.push((door.edge, c, aw, true));
        spans.push((door.edge, 0.5, c - aw * 0.5 - 0.5, c));
        spans.push((door.edge, c + aw * 0.5 + 0.5, dlen - 0.5, c));
    } else {
        spans.push((door.edge, 0.5, dlen - 0.5, t0));
    }
    let mut others: Vec<usize> = (0..n).filter(|&e| e != door.edge && wall(e).3 >= 7.0 && open(e)).collect();
    others.sort_by(|&x, &y| wall(y).3.total_cmp(&wall(x).3));
    for e in others {
        let len = wall(e).3;
        spans.push((e, 0.5, len - 0.5, len * 0.5));
    }
    for (e, lo, hi, centre) in spans {
        let span = hi - lo;
        let k = (span / SHOP_UNIT_M).floor() as usize;
        if k == 0 {
            continue;
        }
        let w = span / k as f32;
        let mut here: Vec<(usize, f32, f32, bool)> = (0..k).map(|i| (e, lo + w * (i as f32 + 0.5), w, false)).collect();
        here.sort_by(|x, y| (x.1 - centre).abs().total_cmp(&(y.1 - centre).abs()));
        slots.extend(here);
    }
    stores
        .into_iter()
        .zip(slots)
        .map(|(store, (e, t, width, anchor))| {
            let (a, u, o, _) = wall(e);
            ShopUnit {
                store,
                edge: e,
                t,
                centre: MapVec2::new(a.x + u.x * t, a.y + u.y * t),
                along: u,
                out: o,
                width,
                sign_y: if anchor { (b.height - 1.0).max(3.2) } else { small_y },
                anchor,
            }
        })
        .collect()
}

#[derive(Clone, Copy)]
pub(crate) struct ShopLook {
    blade_signs: bool,
    traditional: bool,
}

pub(crate) fn shop_look(map: &MapData, b: &Building) -> ShopLook {
    let c = vernacular::country(map);
    let old = vernacular::era(b, map) == vernacular::Era::Historic;
    ShopLook { blade_signs: matches!(c, "GB" | "IE" | "NL" | "BE" | "DE" | "AT" | "FR" | "CH"), traditional: old }
}

fn fascia_paint(st: Option<&sim::map::Store>) -> ([u8; 3], [u8; 3]) {
    match st {
        Some(s) if s.brand_colour.is_some() => {
            let bg = s.brand_colour.expect("checked");
            (bg, crate::signs::ink_for(bg))
        }
        Some(s) => crate::signs::traditional(if s.brand.is_empty() { &s.name } else { &s.brand }),
        None => ([40, 40, 42], [240, 236, 226]),
    }
}

fn sign_text(st: Option<&sim::map::Store>) -> String {
    st.map_or(String::new(), |s| if s.brand.trim().is_empty() { s.name.trim().to_string() } else { s.brand.trim().to_string() })
}

#[allow(clippy::too_many_arguments)]
fn sign_face(c: MapVec2, n: MapVec2, y: f32, w: f32, h: f32, text: &str, bg: [u8; 3], fg: [u8; 3], serif: bool, caps: bool) -> crate::signs::SignFace {
    let right = MapVec2::new(-n.y, n.x);
    let p = |k: f32, dy: f32| to_bevy(MapVec2::new(c.x + right.x * k * w * 0.5, c.y + right.y * k * w * 0.5), y + dy * h * 0.5);
    crate::signs::SignFace {
        corners: [p(-1.0, -1.0), p(1.0, -1.0), p(1.0, 1.0), p(-1.0, 1.0)],
        normal: Vec3::new(n.x, 0.0, -n.y),
        text: text.to_string(),
        bg,
        fg,
        serif,
        caps,
    }
}

fn rgb3(c: [u8; 3]) -> Color {
    candy(c[0], c[1], c[2])
}

#[allow(clippy::too_many_arguments)]
#[allow(clippy::too_many_arguments)]
fn shop_unit(l: &mut Layers, st: Option<&sim::map::Store>, centre: MapVec2, along: MapVec2, out: MapVec2, width: f32, sign_y: f32, anchor: bool, look: ShopLook, seed: u32, opens: &[MapVec2]) {
    use sim::map::StoreCategory as C;
    let yaw = along.y.atan2(along.x);
    let at = |d: f32, o: f32| MapVec2::new(centre.x + along.x * d + out.x * o, centre.y + along.y * d + out.y * o);
    let p3 = |d: f32, o: f32, y: f32| to_bevy(at(d, o), y);
    let (bg, fg) = fascia_paint(st);
    let text = sign_text(st);
    let cat = st.map_or(C::Other, |s| s.category);
    let serif = look.traditional && !matches!(cat, C::Supermarket | C::Pharmacy | C::FastFood | C::Fuel | C::Electronics | C::Department | C::Bank)
        && st.is_none_or(|s| s.brand_colour.is_none());
    let caps = st.is_some_and(|s| s.brand_colour.is_some()) || !serif;
    let face = |l: &mut Layers, d: f32, o: f32, y: f32, w: f32, h: f32| {
        if !text.is_empty() {
            l.signs.push(sign_face(at(d, o), out, y, w, h, &text, bg, fg, serif, caps));
        }
    };
    if anchor {
        let (pw, pd) = (10.0f32.min(width * 0.5), 3.0f32);
        l.solid.paint(tone(&look::CONCRETE, 1.08), Surface::Concrete, 0.0);
        l.solid.cuboid(p3(0.0, pd * 0.5, (sign_y + 0.6) * 0.5), Vec3::new(pw, sign_y + 0.6, pd), yaw);
        l.solid.colour(rgb3(bg));
        l.solid.cuboid(p3(0.0, pd * 0.5, sign_y + 0.6), Vec3::new(pw + 0.1, 1.4, pd + 0.1), yaw);
        face(l, 0.0, pd + 0.16, sign_y + 0.6, pw * 0.92, 1.15);
        let wide = (width * 0.8).min(26.0);
        if wide > pw + 4.0 {
            l.solid.colour(rgb3(bg));
            l.solid.cuboid(p3(0.0, 0.12, sign_y + 2.0), Vec3::new(wide, 1.3, 0.2), yaw);
            face(l, 0.0, 0.23, sign_y + 2.0, wide * 0.6, 1.05);
        }
        l.lit.colour(paint::raw(255, 216, 146));
        l.lit.cuboid(p3(0.0, pd + 0.02, 1.5), Vec3::new(pw * 0.7, 3.0, 0.08), yaw);
        l.solid.colour(tone(&look::ROAD, 0.9));
        for c in 0..4 {
            l.solid.cuboid(p3(pw * 0.5 + 2.0 + c as f32 * 0.8, 2.2, 0.5), Vec3::new(0.05, 1.0, 2.4), yaw);
        }
        l.lit.colour(paint::raw(255, 216, 146));
        for sgn in [-1.0f32, 1.0] {
            let w = ((width - pw) * 0.5 - 1.0).clamp(0.0, 14.0);
            if w > 1.0 {
                l.lit.cuboid(p3(sgn * (pw * 0.5 + 0.5 + w * 0.5), 0.04, 1.6), Vec3::new(w, 2.6, 0.06), yaw);
                l.solid.colour(sw(&look::INK));
                let m = (w / 1.5).floor() as i32;
                for j in 1..m {
                    l.solid.cuboid(p3(sgn * (pw * 0.5 + 0.5) + sgn * w * j as f32 / m as f32, 0.07, 1.6), Vec3::new(0.06, 2.6, 0.05), yaw);
                }
            }
        }
        return;
    }

    let w = width.max(2.0);
    let fascia_h = if look.traditional { 0.72 } else { 0.9 };
    let fascia_y = sign_y;
    let top_of_window = fascia_y - fascia_h * 0.5 - 0.08;
    let frame = if look.traditional { rgb3(bg) } else { candy(52, 54, 56) };
    let frame_dark = shade(frame, 0.8);
    l.solid.colour(frame);
    for sgn in [-1.0f32, 1.0] {
        l.solid.cuboid(p3(sgn * (w * 0.5 - 0.16), 0.07, (fascia_y + fascia_h * 0.5) * 0.5), Vec3::new(0.32, fascia_y + fascia_h * 0.5, 0.14), yaw);
    }
    l.solid.colour(rgb3(bg));
    l.solid.cuboid(p3(0.0, 0.12, fascia_y), Vec3::new(w - 0.04, fascia_h, 0.2), yaw);
    face(l, 0.0, 0.225, fascia_y, w - 0.5, fascia_h - 0.12);
    l.solid.colour(frame_dark);
    l.solid.cuboid(p3(0.0, 0.16, fascia_y + fascia_h * 0.5 + 0.06), Vec3::new(w + 0.12, 0.12, 0.34), yaw);
    if look.traditional {
        for sgn in [-1.0f32, 1.0] {
            l.solid.cuboid(p3(sgn * (w * 0.5 - 0.16), 0.2, fascia_y), Vec3::new(0.36, fascia_h + 0.1, 0.24), yaw);
        }
    }
    let door_w = 1.05;
    let door_side = if seed >> 7 & 1 == 0 { -1.0f32 } else { 1.0 };
    let riser = if look.traditional { 0.55 } else { 0.3 };
    let glass_h = (top_of_window - riser).max(0.5);
    for (win_lo, win_hi) in [(-w * 0.5 + 0.32, -door_w * 0.5 - 0.1), (door_w * 0.5 + 0.1, w * 0.5 - 0.32)] {
        let (win_w, win_c) = (win_hi - win_lo, (win_lo + win_hi) * 0.5);
        if win_w < 0.3 {
            continue;
        }
        l.solid.colour(frame_dark);
        l.solid.cuboid(p3(win_c, 0.08, riser * 0.5), Vec3::new(win_w, riser, 0.16), yaw);
        l.lit.colour(paint::raw(255, 214, 140));
        l.lit.cuboid(p3(win_c, 0.03, riser + glass_h * 0.5), Vec3::new(win_w, glass_h, 0.04), yaw);
        l.solid.colour(frame);
        let bars = if look.traditional { (win_w / 1.1).round().max(1.0) as i32 } else { (win_w / 2.4).round().max(1.0) as i32 };
        for j in 0..=bars {
            let x = win_lo + win_w * j as f32 / bars as f32;
            l.solid.cuboid(p3(x, 0.07, riser + glass_h * 0.5), Vec3::new(0.07, glass_h, 0.07), yaw);
        }
        if look.traditional {
            l.solid.cuboid(p3(win_c, 0.07, top_of_window - 0.45), Vec3::new(win_w, 0.07, 0.07), yaw);
        }
        l.solid.cuboid(p3(win_c, 0.1, riser + 0.02), Vec3::new(win_w + 0.06, 0.05, 0.14), yaw);
    }
    l.lit.colour(paint::raw(255, 210, 130));
    l.lit.cuboid(p3(0.0, 0.095, top_of_window - 0.14), Vec3::new(door_w - 0.16, 0.2, 0.03), yaw);
    if !opens.iter().any(|p| (p.x - centre.x).hypot(p.y - centre.y) < 1.0) {
        l.lit.cuboid(p3(0.0, 0.095, 1.25), Vec3::new(door_w - 0.28, 1.4, 0.03), yaw);
        l.solid.colour(frame);
        l.solid.cuboid(p3(0.0, 0.06, top_of_window * 0.5), Vec3::new(door_w + 0.12, top_of_window, 0.06), yaw);
    }
    if cat.serves_food() || matches!(cat, C::Bakery | C::Bar | C::IceCream) {
        let aw = w - 0.3;
        let (y0, y1, reach) = (top_of_window + 0.05, top_of_window - 0.55, 1.5);
        let canvas = rgb3(bg);
        let (a0, a1) = (p3(-aw * 0.5, 0.3, y0), p3(aw * 0.5, 0.3, y0));
        let (b1, b0) = (p3(aw * 0.5, reach, y1), p3(-aw * 0.5, reach, y1));
        let stripes = (aw / 0.45).round().max(2.0) as i32;
        for j in 0..stripes {
            let (f0, f1) = (j as f32 / stripes as f32, (j + 1) as f32 / stripes as f32);
            let c = if j % 2 == 0 { canvas } else { candy(236, 232, 220) };
            l.solid.colour(c);
            let (q0, q1, q2, q3) = (a0.lerp(a1, f0), a0.lerp(a1, f1), b0.lerp(b1, f1), b0.lerp(b1, f0));
            l.solid.quad(q0, q1, q2, q3, Vec3::Y);
            l.solid.quad(q0, q1, q2, q3, -Vec3::Y);
            l.solid.cuboid((q2 + q3) * 0.5 - Vec3::Y * 0.12, Vec3::new(aw / stripes as f32, 0.24, 0.02), yaw);
        }
        if look.blade_signs && !text.is_empty() {
            let bx = door_side * (w * 0.5 - 0.1);
            let y = (fascia_y + fascia_h * 0.5 + 1.0).min(fascia_y + 1.6);
            l.solid.colour(candy(30, 30, 32));
            l.solid.cuboid(p3(bx, 0.45, y + 0.42), Vec3::new(0.04, 0.04, 0.9), yaw);
            l.solid.colour(rgb3(bg));
            l.solid.cuboid(p3(bx, 0.55, y), Vec3::new(0.06, 0.62, 0.78), yaw);
            for sgn in [-1.0f32, 1.0] {
                let n = MapVec2::new(along.x * sgn, along.y * sgn);
                l.signs.push(sign_face(at(bx + sgn * 0.035, 0.55), n, y, 0.74, 0.54, &text, bg, fg, serif, caps));
            }
        }
    }
}

fn shopfronts(l: &mut Layers, units: &[ShopUnit], seed: u32, look: ShopLook, opens: &[MapVec2]) {
    for (k, u) in units.iter().enumerate() {
        shop_unit(l, Some(&u.store), u.centre, u.along, u.out, u.width, u.sign_y, u.anchor, look, seed.wrapping_add(k as u32 * 7919), opens);
    }
}


pub(crate) fn anchor_first(stores: &[sim::map::Store]) -> Vec<sim::map::Store> {
    use sim::map::StoreCategory as C;
    let rank = |c: C| match c {
        C::Supermarket | C::Department | C::Hardware | C::Furniture | C::Electronics | C::Sports => 0,
        C::Pharmacy | C::Clothing | C::PetStore | C::Books => 1,
        C::Other | C::Bank => 3,
        _ => 2,
    };
    let mut v = stores.to_vec();
    v.sort_by_key(|s| (rank(s.category), s.brand_colour.is_none()));
    v
}

#[allow(clippy::too_many_arguments)]
fn storefront(l: &mut Layers, stores: &[sim::map::Store], seed: u32, at: &dyn Fn(f32, f32) -> MapVec2, d: f32, len: f32, h: f32, (ux, uy): (f32, f32), (ox, oy): (f32, f32), look: ShopLook, opens: &[MapVec2]) {
    let ordered = anchor_first(stores);
    let stores = &ordered[..];
    let (width, each, sign_y, _) = sign_slots(stores, len, h);
    let n = stores.len().clamp(1, 6);
    let big = big_store(stores, len);
    for k in 0..n {
        let x = d - width * 0.5 + each * (k as f32 + 0.5);
        let anchor = big && k == 0;
        let y = if anchor { (h - 1.0).max(3.2) } else { sign_y };
        shop_unit(l, stores.get(k), at(x, 0.0), MapVec2::new(ux, uy), MapVec2::new(ox, oy), if anchor { len * 0.8 } else { each }, y, anchor, look, seed.wrapping_add(k as u32 * 7919), opens);
    }
}

fn sub_segments(a: MapVec2, b: MapVec2, max: f32) -> Vec<(MapVec2, MapVec2)> {
    let len = ((b.x - a.x).powi(2) + (b.y - a.y).powi(2)).sqrt();
    let n = (len / max).ceil().max(1.0) as usize;
    (0..n).map(|i| (lerp2(a, b, i as f32 / n as f32), lerp2(a, b, (i + 1) as f32 / n as f32))).collect()
}

fn cycle_symbol(g: &mut Geo, pos: MapVec2, dir: MapVec2) {
    let at = |s: f32, t: f32| MapVec2::new(pos.x + dir.x * s - dir.y * t, pos.y + dir.y * s + dir.x * t);
    for s in [-0.55, 0.55] {
        let ring: Vec<_> = (0..=12).map(|i| {
            let a = i as f32 * std::f32::consts::TAU / 12.0;
            at(s + a.cos() * 0.3, a.sin() * 0.3)
        }).collect();
        g.strip(&ring, 0.07, ASPHALT_TOP + 0.008);
    }
    for points in [vec![at(-0.55, 0.0), at(-0.2, 0.35), at(0.2, 0.35), at(-0.1, 0.0), at(-0.55, 0.0)], vec![at(-0.2, 0.35), at(-0.1, 0.0)], vec![at(0.55, 0.0), at(0.2, 0.5), at(0.4, 0.5)]] {
        g.strip(&points, 0.07, ASPHALT_TOP + 0.008);
    }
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
        let st = vernacular::streets(map);
        let dir = surface::along(ux, uy);
        let (road_s, road_c) = vernacular::road(w, map);
        for (p, q) in sub_segments(a, b, 40.0) {
            let l = c.at(lerp2(p, q, 0.5));
            if w.walk_m > 0.0 {
                l.flat.paint(st.pavement.1, st.pavement.0, dir);
                if w.verge_m <= 0.01 && w.walk_sides == sim::map::WalkSides::Both {
                    l.flat.strip(&[p, q], w.width + 2.0 * w.walk_m, PAVEMENT_TOP);
                } else {
                    let off = w.width * 0.5 + w.verge_m + w.walk_m * 0.5;
                    for sgn in [1.0f32, -1.0] {
                        if w.walk_on(sgn > 0.0) <= 0.0 {
                            continue;
                        }
                        let o = |v: MapVec2| MapVec2::new(v.x - uy * off * sgn, v.y + ux * off * sgn);
                        l.flat.strip(&[o(p), o(q)], w.walk_m, PAVEMENT_TOP);
                    }
                }
            }
            l.flat.paint(road_c, road_s, dir);
            l.flat.strip(&[p, q], w.width, ASPHALT_TOP);
            let plen = ((q.x - p.x).powi(2) + (q.y - p.y).powi(2)).sqrt();
            let (pdx, pdy) = ((q.x - p.x) / plen, (q.y - p.y) / plen);
            let paint_at = |l: &mut Layers, s: f32, off: f32, len: f32, wid: f32| {
                let m = MapVec2::new(p.x + pdx * s - pdy * off, p.y + pdy * s + pdx * off);
                l.flat.cuboid(to_bevy(m, ASPHALT_TOP + 0.0025), Vec3::new(len, 0.005, wid), yaw);
            };
            let white = tone(&look::PAVEMENT, 1.0);
            let yellow = candy(250, 206, 70);
            let paved = matches!(road_s, Surface::Asphalt | Surface::Concrete);
            let (right, left) = w.travel_bounds();
            let travel_center = (left + right) * 0.5;
            let centered = w.center_marking.unwrap_or(w.oneway != Some(true) && (w.lanes.unwrap_or(0) >= 2 || w.width >= 11.0));
            if paved && centered && kind == WayKind::Road {
                let na = matches!(vernacular::country(map), "US" | "CA");
                l.flat.colour(if na { yellow } else { white });
                if na {
                    for off in [-0.1, 0.1] { paint_at(l, plen * 0.5, travel_center + off, plen, 0.1); }
                } else {
                    let mut d = 0.0;
                    while d + 2.0 < plen {
                        paint_at(l, d + 1.0, travel_center, 2.0, 0.1);
                        d += 6.0;
                    }
                }
            }
            if paved && kind == WayKind::Road {
                l.flat.colour(white);
                let lanes = w.lanes.unwrap_or(1).clamp(1, 8);
                if w.oneway == Some(true) && lanes > 1 {
                    for lane in 1..lanes {
                        let off = right + (left - right) * lane as f32 / lanes as f32;
                        let mut d = 0.0;
                        while d + 3.0 < plen { paint_at(l, d + 1.5, off, 3.0, 0.1); d += 8.0; }
                    }
                }
                for (side, parking) in [(1.0, w.parking_left), (-1.0, w.parking_right)] {
                    let cycle = w.cycle_width(side > 0.0);
                    let depth = parking.map_or(0.0, sim::map::parking_depth);
                    let edge = w.width * 0.5 - depth;
                    if cycle > 0.0 {
                        paint_at(l, plen * 0.5, side * (edge - cycle), plen, 0.12);
                        for k in 0..(plen / 20.0).ceil() as usize {
                            let d = (k as f32 + 0.5) * plen / (plen / 20.0).ceil();
                            cycle_symbol(&mut l.flat, MapVec2::new(p.x + pdx * d - pdy * side * (edge - cycle * 0.5), p.y + pdy * d + pdx * side * (edge - cycle * 0.5)), MapVec2::new(pdx, pdy));
                        }
                    }
                    if depth > 0.0 { paint_at(l, plen * 0.5, side * edge, plen, 0.08); }
                }
            }
        }
        for (side, s0, s1) in kerb_runs(map, kind, way, si) {
            let pieces = ((s1 - s0) / 40.0).ceil().max(1.0) as usize;
            for k in 0..pieces {
                let (t0, t1) = (s0 + (s1 - s0) * k as f32 / pieces as f32, s0 + (s1 - s0) * (k + 1) as f32 / pieces as f32);
                let mid_s = (t0 + t1) * 0.5;
                let off = side * (w.width * 0.5 + KERB_HALF_WIDTH);
                let m = MapVec2::new(a.x + ux * mid_s - uy * off, a.y + uy * mid_s + ux * off);
                let l = c.at(m);
                l.solid.paint(vernacular::streets(map).kerb, Surface::Kerb, surface::along(ux, uy));
                l.solid.cuboid(to_bevy(m, KERB_TOP * 0.5), Vec3::new(t1 - t0, KERB_TOP, KERB_HALF_WIDTH * 2.0), yaw);
            }
        }
    }
    for (i, q) in w.points.iter().enumerate().skip(1).take(w.points.len().saturating_sub(2)) {
        let l = c.at(*q);
        let st = vernacular::streets(map);
        let (road_s, road_c) = vernacular::road(w, map);
        if w.walk_m > 0.0 {
            l.flat.paint(st.pavement.1, st.pavement.0, 0.0);
            if w.verge_m <= 0.01 && w.walk_sides == sim::map::WalkSides::Both {
                l.flat.joint(*q, w.width + 2.0 * w.walk_m, PAVEMENT_TOP);
            } else {
                let (a, b) = (w.points[i - 1], w.points[i + 1]);
                let (dx, dy) = (b.x - a.x, b.y - a.y);
                let len = dx.hypot(dy).max(1e-3);
                let off = w.width * 0.5 + w.verge_m + w.walk_m * 0.5;
                for sgn in [1.0f32, -1.0] {
                    if w.walk_on(sgn > 0.0) > 0.0 {
                        l.flat.joint(MapVec2::new(q.x - dy / len * off * sgn, q.y + dx / len * off * sgn), w.walk_m, PAVEMENT_TOP);
                    }
                }
            }
        }
        l.flat.paint(road_c, road_s, 0.0);
        l.flat.joint(*q, w.width, ASPHALT_TOP);
    }
}

pub const PASSABLE_MIN_CM: f32 = 7.0;

pub fn passable(o: &Opening) -> bool {
    o.width_cm() >= PASSABLE_MIN_CM && o.height_cm() >= PASSABLE_MIN_CM
}

fn fence(c: &mut Chunks, pools: &mut Geo, map: &MapData, fi: usize) {
    let f = &map.fences[fi];
    let height = f.height;
    let wood = f.colour.map(rgb3).unwrap_or(tone(&look::FENCE_WOOD, 1.0));
    let wood_alt = shade(wood, 0.93);
    let post = shade(wood, 0.8);
    let cap_c = mix(sw(&look::FENCE_WOOD), sw(&look::PAVEMENT), 0.45);
    let galv = mix(tone(&look::ROAD, 1.0), tone(&look::PAVEMENT, 0.9), 0.3);
    let iron = f.colour.map(rgb3).unwrap_or(mix(ink(), tone(&look::GRASS_SHADE, 0.5), 0.25));
    let brick = f.colour.map(rgb3).unwrap_or(candy(184, 102, 84));
    let stone = f.colour.map(rgb3).unwrap_or(mix(tone(&look::ROAD, 0.95), tone(&look::WALL_BUTTER, 0.9), 0.4));
    let hedge_c = mix(tone(&look::GRASS_SHADE, 0.9 + unit(vary(f.points[0].x, f.points[0].y, 7)) * 0.12), tone(&look::CANOPY, 0.78), 0.5);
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
        let n = (len / 25.0).ceil().max(1.0) as usize;
        for k in 0..n {
            let (sa, sb) = (s_base + len * k as f32 / n as f32, s_base + len * (k + 1) as f32 / n as f32);
            let l = c.at(at((sa + sb) * 0.5));
            let panel = |g: &mut Geo, s0: f32, s1: f32, y0: f32, y1: f32| {
                if s1 - s0 < 1e-3 || y1 - y0 < 1e-3 {
                    return;
                }
                let (p, q) = (at(s0), at(s1));
                let plen = s1 - s0;
                let mut y0 = y0;
                if let Some(base) = f.base {
                    let top = y1.min(base.height_m);
                    if top > y0 {
                        let (material, colour) = match base.material {
                            area::BarrierMaterial::Brick => (Surface::Brick, brick),
                            area::BarrierMaterial::Stone => (Surface::Stone, stone),
                            area::BarrierMaterial::Wood => (Surface::Boards, wood),
                            _ => (Surface::Metal, iron),
                        };
                        let colour = base.colour.map(rgb3).unwrap_or(colour);
                        g.paint(colour, material, 0.0);
                        g.cuboid(to_bevy(lerp2(p, q, 0.5), (y0 + top) * 0.5), Vec3::new(plen, top - y0, 0.24), yaw);
                        if top == base.height_m {
                            g.paint(shade(colour, 0.86), Surface::Concrete, 0.0);
                            g.cuboid(to_bevy(lerp2(p, q, 0.5), top - 0.025), Vec3::new(plen, 0.05, 0.29), yaw);
                        }
                    }
                    y0 = y0.max(base.height_m);
                    if y1 <= y0 { return; }
                }
                let rails = |g: &mut Geo, depth| {
                    for (lo, hi) in f.horizontal_members() {
                        let (lo, hi) = (lo.max(y0), hi.min(y1));
                        if hi > lo { g.cuboid(to_bevy(lerp2(p, q, 0.5), (lo + hi) * 0.5), Vec3::new(plen, hi - lo, depth), yaw); }
                    }
                };
                if matches!(f.resolved_form(), sim::map::BarrierForm::Rail | sim::map::BarrierForm::Slat) {
                    g.paint(if f.material == FenceMaterial::Metal { iron } else { wood }, if f.material == FenceMaterial::Metal { Surface::Metal } else { Surface::Boards }, 0.0);
                    rails(g, 0.07);
                    return;
                }
                if f.resolved_form() == sim::map::BarrierForm::Panel && matches!(f.material, FenceMaterial::Metal | FenceMaterial::Wood) {
                    g.paint(if f.material == FenceMaterial::Metal { iron } else { wood }, if f.material == FenceMaterial::Metal { Surface::Metal } else { Surface::Boards }, 0.0);
                    g.cuboid(to_bevy(lerp2(p, q, 0.5), (y0 + y1) * 0.5), Vec3::new(plen, y1 - y0, 0.06), yaw);
                    return;
                }
                match if f.resolved_form() == sim::map::BarrierForm::ChainLink { FenceMaterial::ChainLink } else { f.material } {
                    FenceMaterial::ChainLink => {
                        let pt = |s: f32, y: f32| to_bevy(lerp2(p, q, ((s - s0) / plen).clamp(0.0, 1.0)), y);
                        let nrm = Vec3::new(-yaw.sin(), 0.0, -yaw.cos());
                        g.colour(galv);
                        let hgt = y1 - y0;
                        let mut c = -hgt;
                        while c < plen {
                            for dir in [1.0f32, -1.0] {
                                let (ys, ye) = ((-c).max(0.0), (plen - c).min(hgt));
                                if ye - ys > 0.02 {
                                    let sa = |yy: f32| if dir > 0.0 { s0 + c + yy } else { s1 - c - yy };
                                    let (a0, a1) = (pt(sa(ys), y0 + ys), pt(sa(ye), y0 + ye));
                                    let up = Vec3::Y * 0.007;
                                    g.quad(a0, a1, a1 + up, a0 + up, nrm);
                                    g.quad(a0, a1, a1 + up, a0 + up, -nrm);
                                }
                            }
                            c += (f.upper_gap_cm() / 100.0 + 0.007) * std::f32::consts::SQRT_2;
                        }
                        g.cuboid(to_bevy(lerp2(p, q, 0.5), y0 + 0.03), Vec3::new(plen, 0.015, 0.015), yaw);
                    }
                    FenceMaterial::Metal => {
                        g.colour(iron);
                        rails(g, 0.03);
                        let m = (plen / (f.upper_gap_cm() / 100.0 + 0.022)).floor().max(1.0) as i32;
                        for j in 0..m {
                            let at_s = lerp2(p, q, (j as f32 + 0.5) / m as f32);
                            g.cuboid(to_bevy(at_s, (y0 + y1) * 0.5), Vec3::new(0.022, y1 - y0, 0.022), yaw);
                        }
                    }
                    FenceMaterial::Brick | FenceMaterial::Stone => {
                        let solid_c = if f.material == FenceMaterial::Brick { brick } else { stone };
                        let (ws, bond) = vernacular::wall(if f.material == FenceMaterial::Brick { WallKind::Brick } else { WallKind::Stone }, map);
                        g.paint(solid_c, ws, bond);
                        g.cuboid(to_bevy(lerp2(p, q, 0.5), (y0 + y1) * 0.5), Vec3::new(plen, y1 - y0, 0.22), yaw);
                    if f.material == FenceMaterial::Stone {
                            for j in 0..((plen * (y1 - y0) * 2.0) as i32).min(12) {
                                let hv = vary(p.x + j as f32, p.y, fi as u32);
                                g.colour(mix(solid_c, if hv & 1 == 0 { cap_c } else { shade(solid_c, 0.8) }, 0.35));
                                let at_s = lerp2(p, q, unit(hv >> 3));
                                g.cuboid(to_bevy(at_s, y0 + unit(hv >> 9) * (y1 - y0)), Vec3::new(0.4, 0.22, 0.23), yaw);
                            }
                        }
                    }
                    FenceMaterial::Hedge => {
                        let (top, half) = (y1.max(y0 + 0.3), 0.4);
                        let (p, q) = (at(s0 - half * 0.8), at(s1 + half * 0.8));
                        let (along, across) = (to_bevy(q, 0.0) - to_bevy(p, 0.0), Vec3::new(-yaw.sin(), 0.0, -yaw.cos()));
                        let (mid, hh) = ((y0 - 0.05 + top) * 0.5, (top - y0 + 0.05) * 0.5);
                        let rings = ((plen + half * 1.6) / 0.3).ceil().max(3.0) as usize;
                        g.paint(hedge_c, Surface::Foliage, 0.0);
                        g.patch(rings, 14, false, &|t, a| {
                            let end = (1.0 - (2.0 * t - 1.0).abs().powi(6)).max(0.0).sqrt();
                            let (c, sn) = (a.cos(), a.sin());
                            let (x, y) = (c.signum() * c.abs().powf(0.45), sn.signum() * sn.abs().powf(0.6));
                            let base = to_bevy(p, 0.0) + along * t;
                            let bump = 1.0 + 0.16 * (lumps(base.x * 1.7 + c, base.z * 1.7 + y * 2.0 + sn, fi as u32) - 0.5);
                            let pt = base + across * x * half * end * bump + Vec3::Y * (mid + y * hh * bump.min(1.06) * end.sqrt());
                            (pt, mix(hedge_c, hedge_top, ((y + 1.0) * 0.5).powi(2) * 0.8 + (bump - 1.0) * 1.5))
                        });
                    }
                    _ => {
                        g.colour(post);
                        rails(g, 0.05);
                        let m = (plen / (f.upper_gap_cm() / 100.0 + 0.09)).floor().max(1.0) as i32;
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
                FenceMaterial::Brick | FenceMaterial::Stone => {
                    g.colour(if f.material == FenceMaterial::Brick { shade(brick, 0.92) } else { stone });
                    g.cuboid(to_bevy(at(s), height * 0.5), Vec3::new(0.34, height + 0.05, 0.3), yaw);
                }
                _ => {
                    g.colour(post);
                    g.cuboid(to_bevy(at(s), (height - CAP) * 0.5), Vec3::new(0.1, height - CAP, 0.1), 0.0);
                }
            };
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
                let (lo, hi) = (o.bottom_cm / 100.0, (o.top_cm / 100.0).min(body));
                let gate = o.kind == sim::map::OpeningKind::Gate || o.kind == sim::map::OpeningKind::Hole && o.width_cm() >= 90.0 && o.bottom_cm < 1.0 && matches!(f.material, FenceMaterial::Brick | FenceMaterial::Stone | FenceMaterial::Metal);
                if gate {
                    let timber = f.material == FenceMaterial::Wood;
                    let gc = if timber { wood } else if f.material == FenceMaterial::ChainLink { galv } else { iron };
                    let (p, mut q) = (at(c0), at(c1));
                    let hi = if o.kind == sim::map::OpeningKind::Gate {
                        if hi >= body - 0.05 {
                            let (dx, dy) = (q.x - p.x, q.y - p.y);
                            let (sn, cs) = 80.0_f32.to_radians().sin_cos();
                            q = sim::map::Vec2::new(p.x + dx * cs - dy * sn, p.y + dx * sn + dy * cs);
                            0.05
                        } else {
                            hi
                        }
                    } else {
                        hi
                    };
                    let yaw = if o.kind == sim::map::OpeningKind::Gate { (q.y - p.y).atan2(q.x - p.x) } else { yaw };
                    l.solid.colour(gc);
                    let top = (height - 0.05).max(hi + 0.3);
                    for ry in [hi + 0.05, top - 0.04] {
                        l.solid.cuboid(to_bevy(lerp2(p, q, 0.5), ry), Vec3::new((q.x - p.x).hypot(q.y - p.y) - 0.04, 0.05, 0.04), yaw);
                    }
                    let bars = ((c1 - c0) / if timber { 0.14 } else { 0.12 }) as i32;
                    for j in 0..bars {
                        let at_s = lerp2(p, q, (j as f32 + 0.5) / bars as f32);
                        l.solid.cuboid(to_bevy(at_s, (hi + top) * 0.5), Vec3::new(if timber { 0.1 } else { 0.025 }, top - hi, 0.03), yaw);
                    }
                    if timber {
                        let (a, b) = (to_bevy(p, hi + 0.1), to_bevy(q, top - 0.1));
                        let d = b - a;
                        l.solid.taper(a, d.normalize_or_zero(), d.length(), 0.035, 0.035, 4);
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
            let mut cap_runs: Vec<(f32, f32)> = Vec::new();
            let mut cur = sa;
            for &(c0, c1, o) in &cuts {
                let gate = o.kind == sim::map::OpeningKind::Gate || o.kind == sim::map::OpeningKind::Hole && o.width_cm() >= 90.0 && o.bottom_cm < 1.0 && matches!(f.material, FenceMaterial::Brick | FenceMaterial::Stone | FenceMaterial::Metal);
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
                    glow_disc(pools, m + Vec3::Y * 0.025, 0.6, (255, 200, 87), 0.5);
                }
                glow_disc(pools, to_bevy(mid, lip_y + 0.03), (w1 - w0).max(0.3) * 0.7, (255, 241, 216), 0.3);
            }
        }
        s_base += len;
    }
}

fn drainpipe(c: &mut Chunks, map: &MapData, d: &Drainpipe) {
    let b = &map.buildings[d.building as usize];
    let poly = &b.footprint;
    let s = if signed_area(poly) > 0.0 { 1.0 } else { -1.0 };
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

fn yard_axes(o: &[MapVec2]) -> (MapVec2, MapVec2, f32, f32) {
    let n = o.len();
    let (a, b) = (0..n).map(|i| (o[i], o[(i + 1) % n])).max_by(|(a, b), (c, d)| (b.x - a.x).hypot(b.y - a.y).total_cmp(&(d.x - c.x).hypot(d.y - c.y))).unwrap();
    let len = (b.x - a.x).hypot(b.y - a.y).max(0.1);
    let u = MapVec2::new((b.x - a.x) / len, (b.y - a.y) / len);
    let mut bounds = [f32::MAX, f32::MIN, f32::MAX, f32::MIN];
    for p in o {
        let (s, t) = (p.x * u.x + p.y * u.y, -p.x * u.y + p.y * u.x);
        bounds = [bounds[0].min(s), bounds[1].max(s), bounds[2].min(t), bounds[3].max(t)];
    }
    let (s, t) = ((bounds[0] + bounds[1]) * 0.5, (bounds[2] + bounds[3]) * 0.5);
    (MapVec2::new(u.x * s - u.y * t, u.y * s + u.x * t), u, bounds[1] - bounds[0], bounds[3] - bounds[2])
}

fn greenhouse(l: &mut Layers, o: &[MapVec2], height: f32) {
    let (cen, u, len, wid) = yard_axes(o);
    let ridge = height.max(1.6);
    let eave = (ridge - wid * 0.3).max(ridge * 0.6);
    let at = |s: f32, t: f32, y: f32| to_bevy(MapVec2::new(cen.x + u.x * s - u.y * t, cen.y + u.y * s + u.x * t), y);
    let beam = |g: &mut Geo, a: Vec3, b: Vec3, r: f32| {
        let d = b - a;
        g.taper(a, d.normalize_or_zero(), d.length(), r, r, 4);
    };
    l.solid.paint(candy(128, 121, 106), Surface::Brick, 0.0);
    l.solid.prism(o, 0.0, 0.18);
    let g = &mut l.glass;
    g.colour(Color::srgba(0.66, 0.81, 0.77, 0.26));
    g.walls(o, 0.18, eave);
    for side in [-1.0, 1.0] {
        let normal = Vec3::new(-u.y * side, 0.6, -u.x * side);
        g.quad(at(-len * 0.5, side * wid * 0.5, eave), at(len * 0.5, side * wid * 0.5, eave), at(len * 0.5, 0.0, ridge), at(-len * 0.5, 0.0, ridge), normal);
        g.tri(at(side * len * 0.5, -wid * 0.5, eave), at(side * len * 0.5, wid * 0.5, eave), at(side * len * 0.5, 0.0, ridge), Vec3::new(u.x * side, 0.0, -u.y * side));
    }
    let g = &mut l.solid;
    g.colour(candy(188, 194, 187));
    let bays = (len / 0.65).ceil().max(1.0) as i32;
    for k in 0..=bays {
        let s = len * (k as f32 / bays as f32 - 0.5);
        for side in [-1.0, 1.0] {
            beam(g, at(s, side * wid * 0.5, 0.18), at(s, side * wid * 0.5, eave), 0.022);
            beam(g, at(s, side * wid * 0.5, eave), at(s, 0.0, ridge), 0.022);
        }
    }
    beam(g, at(-len * 0.5, 0.0, ridge), at(len * 0.5, 0.0, ridge), 0.03);
    for side in [-1.0, 1.0] {
        for h in [0.2, eave * 0.5, eave] {
            beam(g, at(-len * 0.5, side * wid * 0.5, h), at(len * 0.5, side * wid * 0.5, h), 0.024);
        }
        for t in [-0.38, 0.38] {
            beam(g, at(side * len * 0.5, t, 0.18), at(side * len * 0.5, t, eave), 0.025);
        }
        beam(g, at(side * len * 0.5, -wid * 0.5, eave), at(side * len * 0.5, wid * 0.5, eave), 0.025);
    }
}

fn woodpile(g: &mut Geo, o: &[MapVec2], height: f32, seed: u32) {
    let (cen, u, len, wid) = yard_axes(o);
    let dir = Vec3::new(u.x, 0.0, -u.y);
    let rows = (height / 0.2).ceil().clamp(1.0, 8.0) as i32;
    let cols = (wid / 0.22).floor().max(1.0) as i32;
    for row in 0..rows {
        for col in 0..cols {
            let t = (col as f32 + 0.5 + (row % 2) as f32 * 0.2) * wid / cols as f32 - wid * 0.5;
            let p = MapVec2::new(cen.x - u.x * len * 0.5 - u.y * t, cen.y - u.y * len * 0.5 + u.x * t);
            let start = to_bevy(p, row as f32 * 0.19 + 0.1);
            g.paint(tone(&look::FENCE_WOOD, 0.65 + unit(seed >> ((row + col) % 20)) * 0.3), Surface::Bark, 0.0);
            g.taper(start, dir, len, 0.1, 0.09, 7);
            g.colour(candy(184, 148, 101));
            g.taper(start - dir * 0.005, -dir, 0.005, 0.085, 0.085, 7);
            g.taper(start + dir * (len + 0.005), dir, 0.005, 0.075, 0.075, 7);
        }
    }
}

fn yard_object(c: &mut Chunks, y: &sim::map::YardObject, i: u32, map: &MapData) {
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
            l.solid.colour(tone(&look::PAVEMENT, 0.8));
            l.solid.walls(o, 0.0, y.height_m);
            l.water.colour(y.colour.map(rgb3).unwrap_or_else(paint::water));
            l.water.polygon(&outset(o, -0.08), y.height_m - 0.12);
        }
        YardKind::Pool => {
            let top = y.height_m.max(0.08);
            let outer = outset(o, 0.28);
            l.solid.paint(sw(&look::PAVEMENT), Surface::Tiles, 0.0);
            l.solid.walls(&outer, 0.0, top);
            l.solid.walls(o, 0.0, top);
            for i in 0..o.len() {
                let j = (i + 1) % o.len();
                l.solid.quad(to_bevy(outer[i], top), to_bevy(outer[j], top), to_bevy(o[j], top), to_bevy(o[i], top), Vec3::Y);
            }
            l.flat.paint(sw(&look::PAVEMENT), Surface::Flags, 0.0);
            l.flat.polygon(&outset(o, 0.6), PATCH_Y);
            l.water.colour(y.colour.map(rgb3).unwrap_or_else(paint::water));
            l.water.polygon(o, POND_Y);
            let (center, u, len, wid) = yard_axes(o);
            if len > 3.0 && wid > 2.0 {
                let at = |s: f32, t: f32, h: f32| to_bevy(MapVec2::new(center.x + u.x * s - u.y * t, center.y + u.y * s + u.x * t), h);
                l.solid.paint(candy(186, 193, 192), Surface::Metal, 0.0);
                for s in [-0.24, 0.24] {
                    let rail = [at(s, wid * 0.5 + 0.15, top), at(s, wid * 0.5 + 0.15, top + 0.65), at(s, wid * 0.5 - 0.18, top + 0.7), at(s, wid * 0.5 - 0.38, top + 0.45), at(s, wid * 0.5 - 0.38, 0.025)];
                    for pair in rail.windows(2) {
                        let d = pair[1] - pair[0];
                        l.solid.taper(pair[0], d.normalize_or_zero(), d.length(), 0.022, 0.022, 6);
                    }
                }
                let a = at(-0.24, wid * 0.5 - 0.38, top + 0.16);
                l.solid.taper(a, Vec3::new(u.x, 0.0, -u.y), 0.48, 0.025, 0.025, 6);
            }
        }
        YardKind::HotTub => {
            l.solid.colour(tone(&look::FENCE_WOOD, 0.8));
            l.solid.prism(o, 0.0, y.height_m - 0.05);
            l.water.colour(y.colour.map(rgb3).unwrap_or_else(paint::water));
            l.water.polygon(&outset(o, -0.2), y.height_m - 0.04);
        }
        YardKind::Patio => {
            l.flat.paint(y.colour.map(rgb3).unwrap_or(tone(&look::CONCRETE, 1.02)), Surface::Flags, 0.0);
            l.flat.polygon(o, PATCH_Y);
        }
        YardKind::Driveway => {
            l.flat.paint(y.colour.map(rgb3).unwrap_or(tone(&look::CONCRETE, 0.97)), Surface::Concrete, 0.0);
            l.flat.polygon(o, PATCH_Y);
        }
        YardKind::Deck => {
            l.solid.paint(y.colour.map(rgb3).unwrap_or(tone(&look::FENCE_WOOD, 0.95)), Surface::Boards, 0.0);
            l.solid.prism(o, 0.0, y.height_m);
        }
        YardKind::Steps => {
            if o.len() != 4 { return; }
            let n = y.step_count();
            let base = map.step_base(y);
            l.solid.paint(y.colour.map(rgb3).unwrap_or(tone(&look::FENCE_WOOD, 0.9)), Surface::Boards, 0.0);
            for k in 0..n {
                let (a, b) = (k as f32 / n as f32, (k + 1) as f32 / n as f32);
                let tread = [lerp2(o[0], o[3], a), lerp2(o[1], o[2], a), lerp2(o[1], o[2], b), lerp2(o[0], o[3], b)];
                l.solid.prism(&tread, base, base + y.height_m * (k + 1) as f32 / n as f32);
            }
        }
        YardKind::RaisedBed | YardKind::GardenBed => {
            let top = if y.kind == YardKind::RaisedBed { y.height_m } else { FOREGROUND_PATCH_Y };
            if y.kind == YardKind::RaisedBed {
                l.solid.paint(tone(&look::FENCE_WOOD, 0.85), Surface::Boards, 0.0);
                l.solid.walls(o, 0.0, top);
                l.solid.walls(&outset(o, -0.08), top - 0.12, top);
            }
            l.flat.colour(soil);
            l.flat.polygon(o, if y.kind == YardKind::RaisedBed { top - 0.02 } else { top });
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
            let (center, u, len, wid) = yard_axes(o);
            let (cols, rows) = ((len / 0.5).floor().clamp(1.0, 16.0) as u32, (wid / 0.5).floor().clamp(1.0, 16.0) as u32);
            let growth = 0.35 + foliage().0 * 0.65;
            for x in 0..cols { for z in 0..rows {
                let (s, t) = (len * ((x as f32 + 0.5) / cols as f32 - 0.5), wid * ((z as f32 + 0.5) / rows as f32 - 0.5));
                let p = MapVec2::new(center.x + u.x * s - u.y * t, center.y + u.y * s + u.x * t);
                if !inside_poly(p, o) { continue; }
                let h = vary(p.x, p.y, seed);
                for leaf in 0..5 {
                    let a = leaf as f32 * std::f32::consts::TAU / 5.0 + unit(h) * 0.8;
                    let offset = Vec3::new(a.cos() * 0.07, 0.07, a.sin() * 0.07) * growth;
                    l.solid.colour(tone(&look::CANOPY, 0.85 + unit(h >> leaf) * 0.25));
                    l.solid.blob(to_bevy(p, top) + offset, Vec3::new(0.12, 0.045, 0.12) * growth, 5);
                }
                if y.kind == YardKind::GardenBed && h.is_multiple_of(3) {
                    l.solid.colour(pick(&[candy(230, 149, 165), candy(221, 185, 104), candy(183, 167, 213)], h >> 3));
                    l.solid.blob(to_bevy(p, top + 0.18 * growth), Vec3::splat(0.045 * growth), 5);
                }
            } }
        }
        YardKind::Shrub => {
            let r = (signed_area(o).abs() / std::f32::consts::PI).sqrt().max(0.2);
            let h = y.height_m.max(0.3);
            let t = unit(seed >> 3) * 0.16;
            let conifer = seed.is_multiple_of(5);
            l.solid.colour(if conifer { mix(tone(&look::CANOPY, 0.78), tone(&look::GRASS_SHADE, 0.9), 0.55) } else { tone(&look::CANOPY, 0.8 + t) });
            if conifer {
                l.solid.lathe(to_bevy(cen, 0.0), &[(r * 0.8, 0.0), (r, h * 0.25), (r * 0.75, h * 0.75), (0.0, h * 1.25)], 7);
            } else {
                l.solid.blob(to_bevy(cen, h * 0.5), Vec3::new(r, h * 0.5, r), 7);
                let a = unit(seed >> 7) * std::f32::consts::TAU;
                l.solid.colour(tone(&look::CANOPY, 0.9 + t));
                let off = Vec3::new(a.cos(), 0.0, a.sin()) * r * 0.35;
                l.solid.blob(to_bevy(cen, h * 0.62) + off, Vec3::new(r * 0.7, h * 0.4, r * 0.7), 6);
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
        YardKind::Woodpile => woodpile(&mut l.solid, o, y.height_m, seed),
        YardKind::Greenhouse => greenhouse(l, o, y.height_m),
        YardKind::PlaySet | YardKind::Car | YardKind::Porch => {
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
                YardKind::Car => car(&mut l.solid, cen, car_front(map, cen, u), len, wid, seed),
                YardKind::PlaySet => {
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
                        l.solid.cuboid(to_bevy(at(fs * len * 0.62, wid * 0.45), deck + 0.9), Vec3::new(len * 0.3, 0.06, 0.06), yaw);
                    }
                    l.solid.colour(pick(&[sw(&look::WALL_PERIWINKLE), sw(&look::WALL_CORAL), tone(&look::ROAD, 0.8)], seed >> 7));
                    l.solid.cuboid(to_bevy(at(0.0, 0.1), top + 0.08), Vec3::new(len + 0.3, 0.16, wid + 0.4), yaw);
                }
            }
        }
    }
}


pub(crate) fn car(g: &mut Geo, cen: MapVec2, u: MapVec2, len: f32, wid: f32, seed: u32) {
    use crate::geom::Ring;
    let len = len.clamp(3.6, 6.2);
    let wid = wid.clamp(1.6, 2.1);
    let v = MapVec2::new(-u.y, u.x);
    let at = |s: f32, y: f32, t: f32| to_bevy(MapVec2::new(cen.x + u.x * s + v.x * t, cen.y + u.y * s + v.y * t), y);
    let side = to_bevy(MapVec2::new(cen.x + v.x, cen.y + v.y), 0.0) - to_bevy(cen, 0.0);
    let paints: [(u8, u8, u8); 20] = [
        (236, 236, 234), (236, 236, 234), (232, 230, 226), (236, 236, 234), (236, 236, 234),
        (34, 34, 38), (30, 30, 32), (40, 40, 44), (36, 36, 40),
        (118, 120, 124), (96, 98, 102), (132, 134, 138),
        (178, 182, 186), (190, 192, 196),
        (36, 64, 120), (52, 84, 140),
        (150, 28, 34), (176, 40, 40),
        (120, 104, 84), (60, 82, 64),
    ];
    let p = paints[(seed >> 4) as usize % paints.len()];
    let col = candy(p.0, p.1, p.2);
    let trim = candy(34, 34, 36);
    let glass = candy(34, 42, 50);
    let kind = if len > 5.3 { 1 + (seed >> 9 & 1) } else if seed >> 9 & 3 == 0 { 2 } else { 0 };
    let h = len * 0.5;
    let clear = sim::map::CAR_CLEARANCE_M;
    let belt = if kind == 0 { 0.92 } else { 1.08 };
    let roof = if kind == 0 { 1.42 } else { 1.78 };
    let r = if kind == 0 { 0.32 } else { 0.4 };
    let wheels = [h * 0.62, -h * 0.6];

    let stations: [(f32, f32, f32, f32); 7] = [
        (-h, clear + 0.18, belt - 0.12, 0.9),
        (-h + 0.18, clear + 0.06, belt, 0.98),
        (-h * 0.55, clear, belt, 1.0),
        (h * 0.25, clear, belt + 0.01, 1.0),
        (h * 0.7, clear + 0.01, belt - 0.06, 0.99),
        (h - 0.16, clear + 0.04, belt - 0.16, 0.95),
        (h, clear + 0.16, belt - 0.28, 0.86),
    ];
    let rings: Vec<Ring> = stations.iter().map(|&(s, lo, hi, w)| Ring::boxy(at(s, (lo + hi) * 0.5, 0.0), wid * 0.5 * w, (hi - lo) * 0.5, 5.0)).collect();
    let s_of = |t: f32| -h + t * 2.0 * h;
    let lo_hi = |s: f32| {
        let i = stations.iter().rposition(|st| st.0 <= s).unwrap_or(0).min(stations.len() - 2);
        let (a, b) = (stations[i], stations[i + 1]);
        let f = ((s - a.0) / (b.0 - a.0)).clamp(0.0, 1.0);
        (a.1 + (b.1 - a.1) * f, a.2 + (b.2 - a.2) * f)
    };
    g.loft(&rings, 20, Vec3::Y, &|t, a| {
        let (sn, cs) = (a.sin(), a.cos());
        let s = s_of(t);
        let (lo, hi) = lo_hi(s);
        let y = (lo + hi) * 0.5 + sn * (hi - lo) * 0.5;
        if wheels.iter().any(|&ws| (s - ws).powi(2) + (y - r).powi(2) < (r + 0.07).powi(2)) && cs.abs() > 0.5 {
            return candy(22, 22, 24);
        }
        if sn < -0.55 {
            return trim;
        }
        if t > 0.985 && sn > -0.2 && sn < 0.45 {
            return if cs.abs() > 0.45 { candy(236, 236, 228) } else { candy(28, 28, 30) };
        }
        if t < 0.02 && sn > 0.1 && sn < 0.6 && cs.abs() > 0.5 {
            return candy(200, 36, 40);
        }
        col
    });

    let (c_front, c_back) = match kind {
        0 => (h * 0.3, -h * 0.58),
        1 => (h * 0.3, -h * 0.12),
        _ => (h * 0.4, -h + 0.2),
    };
    let rake = if kind == 0 { 0.75 } else { 0.5 };
    let back_rake = if kind == 0 { 0.55 } else { 0.12 };
    let roof_at = |s: f32| {
        if s < c_back + back_rake {
            belt + (roof - belt) * ((s - c_back) / back_rake).clamp(0.0, 1.0)
        } else if s > c_front - rake {
            belt + (roof - belt) * ((c_front - s) / rake).clamp(0.0, 1.0)
        } else {
            roof
        }
    };
    let n = 12;
    let cabin: Vec<Ring> = (0..=n)
        .map(|i| {
            let s = c_back + (c_front - c_back) * i as f32 / n as f32;
            let top = roof_at(s).max(belt + 0.03);
            Ring::boxy(at(s, (belt + top) * 0.5, 0.0), wid * 0.5 - 0.1, (top - belt) * 0.5, 3.5)
        })
        .collect();
    let b_pillar = 0.52;
    g.loft(&cabin, 18, Vec3::Y, &|t, a| {
        let (sn, cs) = (a.sin(), a.cos());
        let sp = c_back + (c_front - c_back) * t;
        let screen = (sp > c_front - rake + 0.06 && sp < c_front - 0.05) || (sp < c_back + back_rake - 0.06 && sp > c_back + 0.05);
        if screen && sn > -0.6 && cs.abs() < 0.82 {
            return glass;
        }
        if sn > 0.8 || sn < -0.85 {
            return col;
        }
        if (t - b_pillar).abs() < 0.025 && a.cos().abs() > 0.6 {
            return trim;
        }
        glass
    });
    for t in [-1.0f32, 1.0] {
        g.colour(col);
        g.cuboid(at(c_front - 0.18, belt + 0.1, t * (wid * 0.5 + 0.06)), Vec3::new(0.1, 0.1, 0.14), u.y.atan2(u.x));
    }
    if kind == 1 {
        let (b0, b1) = (-h + 0.05, c_back - 0.08);
        g.colour(col);
        for t in [-1.0f32, 1.0] {
            g.cuboid(at((b0 + b1) * 0.5, belt + 0.18, t * (wid * 0.5 - 0.05)), Vec3::new(b1 - b0, 0.36, 0.08), u.y.atan2(u.x));
        }
        g.cuboid(at(b0 + 0.04, belt + 0.18, 0.0), Vec3::new(0.08, 0.36, wid - 0.1), u.y.atan2(u.x));
        g.colour(shade(col, 0.6));
        g.cuboid(at((b0 + b1) * 0.5, belt + 0.01, 0.0), Vec3::new(b1 - b0, 0.02, wid - 0.2), u.y.atan2(u.x));
    }

    let tyre = candy(26, 26, 28);
    for &s in &wheels {
        for t in [-1.0f32, 1.0] {
            let base = at(s, r, t * (wid * 0.5 - 0.12));
            let dir = side * t;
            g.colour(tyre);
            g.taper(base, dir, 0.2, r, r, 18);
            g.colour(candy(150, 152, 156));
            g.taper(base + dir * 0.2, dir, 0.012, r * 0.62, r * 0.6, 14);
            g.colour(candy(90, 92, 96));
            g.taper(base + dir * 0.212, dir, 0.01, r * 0.2, r * 0.16, 10);
        }
    }
}

fn palm(c: &mut Chunks, pos: MapVec2, h: f32, trunk: f32, crown: f32) {
    let seed = vary(pos.x, pos.y, 77);
    let g = &mut c.at(pos).solid;
    let top = sim::motion::world::CANOPY_FRACTION * h;
    let lean = Vec3::new(unit(seed) - 0.5, 0.0, unit(seed >> 4) - 0.5) * 0.12;
    let at = |y: f32| to_bevy(pos, y) + lean * y;
    let bark = candy(170, 150, 125);
    let rings = (top / 0.45).ceil() as i32;
    for k in 0..rings {
        let y0 = top * k as f32 / rings as f32;
        let y1 = top * (k + 1) as f32 / rings as f32;
        g.colour(if k % 2 == 0 { bark } else { shade(bark, 0.9) });
        let r = trunk * (1.15 - 0.3 * k as f32 / rings as f32);
        g.lathe(at(y0), &[(r * 1.06, 0.0), (r, y1 - y0)], 7);
    }
    g.colour(candy(140, 118, 80));
    g.blob(at(top + 0.1), Vec3::new(trunk * 2.2, 0.45, trunk * 2.2), 7);
    if seed.is_multiple_of(3) {
        g.colour(candy(186, 160, 110));
        g.lathe(at(top - 1.6), &[(trunk * 1.2, 0.0), (crown * 0.45, 0.6), (trunk * 1.6, 1.6)], 9);
    }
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TreeLook {
    Broadleaf,
    Birch,
    Plane,
    Conifer,
    Columnar,
    Willow,
    Blossom,
}

fn tree_look(t: Option<&sim::map::Tree>) -> TreeLook {
    use sim::map::{LeafType, TreeGenus};
    match t.and_then(|t| t.genus) {
        Some(TreeGenus::Betula) => TreeLook::Birch,
        Some(TreeGenus::Platanus) => TreeLook::Plane,
        Some(TreeGenus::Populus | TreeGenus::Cupressus | TreeGenus::Thuja) => TreeLook::Columnar,
        Some(TreeGenus::Salix) => TreeLook::Willow,
        Some(TreeGenus::Prunus) => TreeLook::Blossom,
        Some(TreeGenus::Pinus | TreeGenus::Picea | TreeGenus::Abies | TreeGenus::Cedrus | TreeGenus::Sequoia) => TreeLook::Conifer,
        _ if t.is_some_and(|t| t.leaf_type == Some(LeafType::Needleleaved)) => TreeLook::Conifer,
        _ => TreeLook::Broadleaf,
    }
}

fn foliage() -> (f32, f32) {
    let s = crate::season::now();
    (s.leaves, s.autumn)
}

struct Crown {
    centre: Vec3,
    rx: f32,
    ry: f32,
    top: f32,
}

impl Crown {
    fn reach(&self, p: Vec3) -> f32 {
        let d = p - self.centre;
        ((d.x * d.x + d.z * d.z) / (self.rx * self.rx) + d.y.max(0.0).powi(2) / (self.ry * self.ry)).sqrt()
    }

    fn fit(&self, from: Vec3, dir: Vec3, len: f32) -> f32 {
        let mut len = if dir.y > 1e-3 { len.min((self.top - from.y) / dir.y) } else { len };
        while len > 0.05 && self.reach(from + dir * len) > 0.94 {
            len *= 0.8;
        }
        if len > 0.05 { len } else { 0.0 }
    }
}

fn bend(dir: Vec3, angle: f32, turn: f32) -> Vec3 {
    let side = dir.cross(if dir.y.abs() > 0.95 { Vec3::X } else { Vec3::Y }).normalize();
    let side = Quat::from_axis_angle(dir, turn) * side;
    (dir * angle.cos() + side * angle.sin()).normalize()
}

#[allow(clippy::too_many_arguments)]
fn limb(g: &mut Geo, crown: &Crown, from: Vec3, dir: Vec3, len: f32, r: f32, depth: u32, seed: u32, lift: f32, tips: &mut Vec<(Vec3, f32)>) {
    let len = crown.fit(from, dir, len);
    if len == 0.0 {
        return;
    }
    let end = from + dir * len;
    g.taper(from, dir, len, r, if depth == 0 { 0.0 } else { r * 0.55 }, [3, 3, 4, 5, 6][depth.min(4) as usize]);
    if depth == 0 {
        return;
    }
    if depth == 1 {
        tips.push((end, len));
    }
    let n = if depth == 1 { 4 } else { 3 };
    for k in 0..n {
        let s = seed.wrapping_mul(31).wrapping_add(k * 7919 + depth);
        let start = if k == 0 { end } else { from + dir * len * (0.45 + 0.4 * unit(s >> 3)) };
        let turn = k as f32 * std::f32::consts::TAU / n as f32 + unit(s) * 2.0;
        let child = (bend(dir, 0.45 + 0.35 * unit(s >> 7), turn) + Vec3::Y * lift).normalize();
        limb(g, crown, start, child, len * (0.55 + 0.2 * unit(s >> 11)), r * 0.6, depth - 1, s, lift, tips);
    }
}

fn smooth01(x: f32) -> f32 {
    let t = x.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[allow(clippy::too_many_arguments)]
fn tree(c: &mut Chunks, pos: MapVec2, h: f32, trunk: f32, crown: f32, low: f32, kind: TreeLook, leaves: (f32, f32)) {
    let seed = vary(pos.x, pos.y, 5);
    let at = |y: f32| to_bevy(pos, y);
    let canopy = sim::motion::world::CANOPY_FRACTION * h;
    let crown = if matches!(kind, TreeLook::Conifer | TreeLook::Columnar) { crown } else { crown.max(h * 0.2) }.clamp(0.15, 30.0);
    let low = low.min(canopy - h * 0.03).max(h * 0.08);
    let tr = (trunk * 0.8).min(0.05 + 0.01 * h).clamp(0.02, 1.6);
    let bark = match kind {
        TreeLook::Birch => candy(236, 232, 224),
        TreeLook::Plane => candy(176, 168, 140),
        TreeLook::Conifer => candy(122, 88, 74),
        _ => candy(96, 88, 80),
    };
    let fall = pick(&[candy(196, 120, 50), candy(200, 160, 62), candy(160, 74, 44), candy(180, 136, 60)], seed);
    let leaf = |k: f32, s: u32| {
        let base = match kind {
            TreeLook::Conifer => mix(tone(&look::CANOPY, 0.72 * k), tone(&look::GRASS_SHADE, 0.82 * k), 0.6),
            TreeLook::Birch => mix(tone(&look::CANOPY, 1.0 * k), tone(&look::GRASS_LIT, 0.95 * k), 0.4),
            TreeLook::Plane => mix(tone(&look::CANOPY, 0.92 * k), tone(&look::GRASS_LIT, 0.85 * k), 0.25),
            TreeLook::Blossom if (80.0..125.0).contains(&crate::lighting::day_of_year()) => candy(231, 189, 200),
            _ => tone(&look::CANOPY, 0.86 * k),
        };
        let base = mix(base, shade(candy(150, 170, 70), k), (1.0 - smooth01((leaves.0 - 0.4) / 0.5)) * 0.6);
        mix(base, shade(fall, k), (leaves.1 * (0.5 + unit(s) * 0.8)).min(1.0) * 0.85)
    };
    let g = &mut c.at(pos).solid;
    if kind == TreeLook::Conifer {
        g.paint(bark, Surface::Bark, 0.0);
        g.lathe(at(0.0), &[(tr * 1.2, 0.0), (tr, 0.4), (tr * 0.5, canopy), (tr * 0.2, h * 0.85)], 7);
        for k in 0..6 {
            let a = std::f32::consts::TAU * (k as f32 + unit(seed >> k) * 0.5) / 6.0;
            let y0 = low + (canopy - low) * (k as f32 / 6.0);
            let dir = Vec3::new(a.cos(), 0.2, -a.sin());
            g.taper(at(y0), dir.normalize(), crown * 0.8, tr * 0.35, tr * 0.12, 4);
        }
        if leaves.0 <= 0.01 { return; }
        g.paint(leaf(0.85, seed), Surface::Foliage, 0.0);
        g.patch(28, 24, false, &|t, a| {
            let tier = 0.88 + 0.12 * (t * std::f32::consts::TAU * 7.0).cos();
            let ragged = 0.9 + 0.1 * (a * 9.0 + t * 31.0 + unit(seed) * 6.0).sin();
            let radius = crown * (1.0 - t).powf(0.85) * tier * ragged;
            (at(low + (h - low) * t) + Vec3::new(a.cos(), 0.0, a.sin()) * radius, leaf(0.72 + t * 0.23 + tier * 0.08, seed))
        });
        return;
    }
    let bottom = match kind {
        TreeLook::Columnar | TreeLook::Willow => low,
        TreeLook::Birch => low.max(h * 0.25),
        _ => {
            let floor = low.min((h - crown * 0.95).max(2.35)).max(h * 0.22);
            let depth = (crown * 2.0).clamp(h * 0.38, h * 0.72).max((crown * 1.15).min((h - floor) * 0.95));
            floor.max(h - depth).min(h - 0.5)
        }
    };
    let ry = (h - bottom) * 0.5;
    let env = Crown { centre: at(bottom + ry), rx: crown, ry, top: h };
    let fork = if matches!(kind, TreeLook::Columnar | TreeLook::Birch) { bottom + (h - bottom) * 0.15 } else { (h * 0.3).clamp(2.2_f32.min(bottom), bottom) };
    g.paint(bark, Surface::Bark, 0.0);
    g.lathe(at(0.0), &[(tr * 1.25, 0.0), (tr * 1.05, 0.3), (tr, 0.8), (tr * 0.85, fork)], 8);
    if matches!(kind, TreeLook::Birch | TreeLook::Plane) {
        g.colour(if kind == TreeLook::Birch { mix(ink(), bark, 0.35) } else { candy(204, 198, 168) });
        for k in 0..((fork / 0.5) as u32).min(14) {
            let hv = vary(pos.x + k as f32, pos.y, 41);
            let (a, y) = (unit(hv) * std::f32::consts::TAU, 0.5 + k as f32 * 0.45 + unit(hv >> 7) * 0.2);
            let r = tr * (1.0 - 0.15 * y / fork.max(1.0)) + 0.005;
            let size = if kind == TreeLook::Birch { Vec3::new(0.12 + tr * 0.4, 0.04, 0.03) } else { Vec3::new(0.14 + tr * 0.5, 0.16, 0.03) };
            g.cuboid(at(y) + Vec3::new(a.cos() * r, 0.0, -a.sin() * r), size, a + std::f32::consts::FRAC_PI_2);
        }
    }
    g.paint(bark, Surface::Bark, 0.0);
    let (spread, lift) = match kind {
        TreeLook::Columnar => (0.3, 0.6),
        TreeLook::Birch => (0.55, 0.25),
        TreeLook::Plane => (0.95, 0.1),
        TreeLook::Willow => (0.9, -0.05),
        _ => (0.8, 0.15),
    };
    let detail = if leaves.0 > 0.8 { 2 } else { 3 };
    let limbs = 4 + seed % 2;
    let mut tips = Vec::new();
    for k in 0..limbs {
        let s = seed.wrapping_add(k * 104_729);
        let a = std::f32::consts::TAU * (k as f32 + unit(s >> 3) * 0.6) / limbs as f32;
        let up = spread * (0.75 + 0.5 * unit(s >> 9));
        let dir = Vec3::new(a.cos() * up.sin(), up.cos(), -a.sin() * up.sin());
        let base = at(fork + (h - fork) * 0.06 * k as f32 * if kind == TreeLook::Columnar { 2.0 } else { 0.3 });
        limb(g, &env, base, dir, (h - fork) * 0.55 + crown * 0.4, tr * 0.5, detail, s, lift, &mut tips);
    }
    limb(g, &env, at(fork), Vec3::Y, h - fork, tr * 0.5, detail, seed ^ 0x5bd1, lift, &mut tips);
    let density = leaves.0.clamp(0.0, 1.0);
    let clamp_pt = |p: Vec3| {
        let (dx, dz) = (p.x - pos.x, p.z + pos.y);
        let r = dx.hypot(dz);
        let k = if r > crown { crown / r } else { 1.0 };
        Vec3::new(pos.x + dx * k, p.y.clamp(bottom, h), -pos.y + dz * k)
    };
    if density < 0.85 {
        let twig = mix(shade(mix(bark, candy(150, 132, 118), 0.4), 0.6), leaf(0.95, seed), density).with_alpha(0.25 + 0.45 * density);
        let phase = unit(seed) * std::f32::consts::TAU;
        let l = &mut c.at(pos).haze;
        l.paint(twig, Surface::Foliage, 0.0);
        l.patch(10, 16, false, &|t, a| {
            let phi = t * std::f32::consts::PI;
            let bump = 0.88 + 0.1 * (a * 3.0 + phase).cos() * phi.sin() + 0.05 * (a * 7.0 - phase + t * 9.0).sin();
            let p = env.centre + Vec3::new(a.cos() * crown * phi.sin() * bump, -ry * phi.cos() * 0.97, a.sin() * crown * phi.sin() * bump);
            (clamp_pt(p), twig)
        });
    }
    if density <= 0.01 {
        return;
    }
    let g = &mut c.at(pos).solid;
    g.paint(leaf(0.9, seed), Surface::Foliage, 0.0);
    let scale = 0.35 + 0.65 * density.sqrt();
    if density > 0.6 {
        let phase = unit(seed >> 5) * std::f32::consts::TAU;
        g.patch(10, 16, false, &|t, a| {
            let phi = t * std::f32::consts::PI;
            let wave = 0.94 + 0.06 * (a * 3.0 + phase).cos() * (phi * 2.0).sin() + 0.04 * (a * 5.0 - phase).sin() * phi.sin();
            let p = env.centre + Vec3::new(a.cos() * crown * 0.9 * phi.sin() * wave, -ry * 0.95 * phi.cos(), a.sin() * crown * 0.9 * phi.sin() * wave);
            (clamp_pt(p), leaf(0.66 + t * 0.26, seed))
        });
    }
    let droop = if kind == TreeLook::Willow { 1.8 } else { 1.0 };
    for (k, (tip, len)) in tips.iter().enumerate() {
        let s = vary(tip.x, tip.z, seed ^ k as u32);
        let rx = (len * 0.55 + crown * 0.16).min(crown * 0.5) * scale * (0.8 + 0.4 * unit(s));
        let ryy = rx * (0.7 + 0.25 * unit(s >> 4)) * droop;
        let mut centre = *tip - Vec3::Y * ryy * (droop - 1.0) * 0.6;
        let off = Vec2::new(centre.x - pos.x, centre.z + pos.y);
        let reach = (crown - rx).max(0.0);
        let off = if off.length() < 1e-3 { Vec2::from_angle(unit(s >> 12) * std::f32::consts::TAU) * reach * 0.8 } else { off * (off.length().max(reach * 0.8).min(reach) / off.length()) };
        centre = Vec3::new(pos.x + off.x, centre.y.clamp(bottom + ryy * 1.15, (h - ryy * 1.15).max(bottom + ryy * 1.15)), -pos.y + off.y);
        let p0 = unit(s >> 8) * std::f32::consts::TAU;
        g.patch(8, 12, false, &|t, a| {
            let phi = t * std::f32::consts::PI;
            let bump = 0.86 + 0.14 * (a * 3.0 + p0).cos() * phi.sin();
            let p = centre + Vec3::new(a.cos() * rx * phi.sin() * bump, -ryy * phi.cos() * bump, a.sin() * rx * phi.sin() * bump);
            (p, leaf((0.7 + t * 0.3 + (centre.y - env.centre.y) / ry.max(0.5) * 0.08).clamp(0.55, 1.05), s))
        });
    }
}

fn street_sign(c: &mut Chunks, map: &MapData, pos: MapVec2) {
    let a = prop_yaw(pos);
    let blank = [(pos, String::new(), MapVec2::new(a.cos(), a.sin()))];
    let named: Vec<_> = map.sign_names.iter().filter(|(q, ..)| (q.x - pos.x).hypot(q.y - pos.y) < 0.05).collect();
    let names = if named.is_empty() { blank.iter().collect() } else { named };
    let country = vernacular::country(map);
    let plate = matches!(country, "GB" | "IE");
    let (bg, fg) = match country {
        "US" | "CA" => ([18, 104, 66], [250, 250, 246]),
        "GB" | "IE" | "AU" | "NZ" | "DE" => ([246, 246, 242], [22, 22, 24]),
        "NL" => ([246, 246, 242], [26, 46, 120]),
        _ => ([30, 58, 138], [250, 250, 246]),
    };
    let l = c.at(pos);
    if !plate {
        l.solid.colour(tone(&look::ROAD, 0.7));
        l.solid.lathe(to_bevy(pos, 0.0), &[(0.035, 0.0), (0.035, 2.69 - 0.18 * names.len() as f32)], 6);
    }
    for (i, (_, text, d)) in names.into_iter().enumerate() {
        let w = (0.3 + 0.07 * text.chars().count() as f32).clamp(0.7, 1.6);
        let (y, h, shifts) = if plate { (0.78, 0.26, [w * 0.5 + 0.2, -w * 0.5 - 0.2, 0.0]) } else { (2.6 - 0.18 * i as f32, 0.18, [0.0, w * 0.5, -w * 0.5]) };
        let on = |s: f32| MapVec2::new(pos.x + d.x * s, pos.y + d.y * s);
        let s = shifts.into_iter().find(|s| !map.is_blocked(on(s - w * 0.5)) && !map.is_blocked(on(s + w * 0.5))).unwrap_or(shifts[0]);
        let at = on(s);
        let yaw = d.y.atan2(d.x);
        if plate {
            l.solid.colour(mix(ink(), tone(&look::ROAD, 0.6), 0.4));
            for k in [-1.0f32, 1.0] {
                l.solid.cuboid(to_bevy(on(s + k * (w * 0.5 + 0.025)), 0.45), Vec3::new(0.05, 0.9, 0.05), yaw);
            }
        }
        l.solid.colour(rgb3(bg));
        l.solid.cuboid(to_bevy(at, y), Vec3::new(w, h, 0.02), yaw);
        for s in [-1.0f32, 1.0] {
            let n = MapVec2::new(-d.y * s, d.x * s);
            l.signs.push(sign_face(MapVec2::new(at.x + n.x * 0.012, at.y + n.y * 0.012), n, y, w, h, text, bg, fg, false, plate));
        }
    }
}

fn prop(c: &mut Chunks, kind: PropKind, pos: MapVec2, facing: Option<MapVec2>, lamps: &mut Vec<Vec3>, map: &MapData, detail: Option<&sim::map::FixtureDetail>) {
    let region = map.region.as_str();
    let country = vernacular::country(map);
    let facing = facing.or_else(|| (kind == PropKind::UtilityPole).then(|| road_axis(map, pos).map(|(_, _, dir)| dir)).flatten());
    let seed = vary(pos.x, pos.y, 5);
    let yaw = facing.map_or_else(|| prop_yaw(pos), |f| f.x.atan2(-f.y));
    let at = |y: f32| to_bevy(pos, y);
    let l = c.at(pos);
    let g = &mut l.solid;
    let ink_soft = mix(ink(), tone(&look::ROAD, 0.6), 0.4);
    match kind {
        PropKind::Bin => {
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
        PropKind::Streetlamp => {
            let q = Quat::from_rotation_y(yaw);
            let na = matches!(country, "US" | "CA");
            let height = detail.and_then(|d| d.height_m).unwrap_or(if na { 7.0 } else { 6.0 }).clamp(2.0, 20.0);
            let median = map.roads.iter().filter(|w| { let d = dist_to_way(pos, w); d > w.width * 0.5 && d < w.width * 0.5 + 3.0 }).count() >= 2;
            g.paint(candy(118, 122, 121), Surface::Metal, 0.0);
            g.lathe(at(0.0), &[(0.14, 0.0), (0.12, 0.5), (0.08, 0.6), (0.055, height)], 8);
            for side in if median { &[-1.0, 1.0][..] } else { &[1.0][..] } {
                let reach = if na { 1.5 } else { 0.75 };
                let arm = q * Vec3::X * *side;
                g.taper(at(height - 0.1), (arm + Vec3::Y * 0.16).normalize(), reach, 0.045, 0.03, 6);
                let head = at(height + reach * 0.16) + arm * reach;
                g.cuboid(head, Vec3::new(0.65, 0.09, 0.25), yaw);
                let bulb = head - Vec3::Y * 0.06;
                l.glow.colour(look::WINDOW_GLOW.colour());
                l.glow.cuboid(bulb, Vec3::new(0.52, 0.025, 0.18), yaw);
                lamps.push(bulb);
            }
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
                "uk_ireland" => {
                    g.colour(ink_soft);
                    g.lathe(at(0.0), &[(0.3, 0.0), (0.3, 0.12)], 10);
                    g.colour(candy(214, 40, 48));
                    g.lathe(at(0.12), &[(0.27, 0.0), (0.27, 1.2), (0.3, 1.24), (0.26, 1.36), (0.14, 1.44), (0.0, 1.47)], 10);
                    g.colour(ink_soft);
                    g.cuboid(at(1.05) + Quat::from_rotation_y(yaw) * Vec3::Z * -0.27, Vec3::new(0.25, 0.04, 0.02), yaw);
                }
                "europe_central" => {
                    g.colour(tone(&look::ROAD, 0.6));
                    g.cuboid(at(0.5), Vec3::new(0.08, 1.0, 0.08), yaw);
                    g.colour(candy(250, 208, 60));
                    g.cuboid(at(1.25), Vec3::new(0.42, 0.55, 0.3), yaw);
                    g.colour(candy(40, 70, 140));
                    g.cuboid(at(1.32) + Quat::from_rotation_y(yaw) * Vec3::Z * -0.16, Vec3::new(0.3, 0.04, 0.01), yaw);
                }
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
            let q = Quat::from_rotation_y(yaw);
            let h = detail.and_then(|d| d.height_m).unwrap_or(9.0).clamp(3.0, 25.0);
            g.colour(candy(116, 92, 74));
            g.lathe(at(0.0), &[(0.15, 0.0), (0.12, h)], 7);
            g.cuboid(at(h - 0.6), Vec3::new(2.2, 0.12, 0.12), yaw);
            g.colour(tone(&look::PAVEMENT, 0.85));
            for k in [-1.0f32, 0.0, 1.0] {
                g.lathe(at(h - 0.54) + q * Vec3::X * k * 0.95, &[(0.05, 0.0), (0.04, 0.16)], 5);
            }
            if seed.is_multiple_of(4) {
                g.colour(tone(&look::ROAD, 0.8));
                g.lathe(at(h - 2.6) + q * Vec3::Z * 0.32, &[(0.22, 0.0), (0.22, 0.8), (0.18, 0.85)], 8);
            }
        }
        PropKind::StopSign => {
            g.colour(tone(&look::ROAD, 0.7));
            g.lathe(at(0.0), &[(0.035, 0.0), (0.035, 2.1)], 6);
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
            l.signs.push(sign_face(MapVec2::new(pos.x + face.x * 0.07, pos.y - face.z * 0.07), MapVec2::new(face.x, -face.z), 2.3, 0.5, 0.2, "STOP", [214, 40, 48], [250, 250, 246], false, true));
        }
        PropKind::SpeedLimitSign | PropKind::SpeedZoneSign => {
            let q = Quat::from_rotation_y(yaw);
            let face = q * Vec3::Z;
            let zone = kind == PropKind::SpeedZoneSign;
            let height = detail.and_then(|d| d.height_m).unwrap_or(2.3).clamp(1.2, 4.0);
            let american = matches!(country, "US" | "CA");
            g.paint(candy(140, 144, 140), Surface::Metal, 0.0);
            g.lathe(at(0.0), &[(0.035, 0.0), (0.035, height)], 6);
            if zone || american {
                g.colour(candy(245, 246, 238));
                g.cuboid(at(height), Vec3::new(0.7, 0.95, 0.045), yaw);
            }
            if !american {
                for (r, colour, offset) in [(0.32, candy(202, 37, 42), 0.03), (0.265, candy(248, 248, 242), 0.035)] {
                    g.colour(colour);
                    let centre = at(height - if zone { 0.07 } else { 0.0 }) + face * offset;
                    for k in 0..24 {
                        let a = k as f32 * std::f32::consts::TAU / 24.0;
                        let b = (k + 1) as f32 * std::f32::consts::TAU / 24.0;
                        g.tri(centre, centre + q * Vec3::new(a.cos() * r, a.sin() * r, 0.0), centre + q * Vec3::new(b.cos() * r, b.sin() * r, 0.0), face);
                    }
                }
            }
            let normal = MapVec2::new(face.x, -face.z);
            let p = MapVec2::new(pos.x + face.x * 0.065, pos.y - face.z * 0.065);
            if let Some(speed) = detail.and_then(|d| d.speed_limit_kph) {
                let number = if country == "US" { (speed as f32 / 1.609344).round() as u16 } else { speed };
                l.signs.push(sign_face(p, normal, height - if zone { 0.07 } else { 0.0 }, 0.38, 0.27, &number.to_string(), [248, 248, 242], [22, 24, 22], false, false));
            }
            if zone || american {
                l.signs.push(sign_face(p, normal, height + 0.29, 0.56, 0.13, if zone { "ZONE" } else { "SPEED LIMIT" }, [248, 248, 242], [22, 24, 22], false, true));
            }
        }
        PropKind::GiveWaySign => {
            g.colour(tone(&look::ROAD, 0.7));
            g.lathe(at(0.0), &[(0.035, 0.0), (0.035, 2.1)], 6);
            let q = Quat::from_rotation_y(yaw);
            let face = q * Vec3::Z;
            for (r, col, off) in [(0.5f32, candy(214, 40, 48), 0.0f32), (0.34, tone(&look::PAVEMENT, 1.0), 0.012)] {
                g.colour(col);
                let c0 = at(2.25) + face * (0.04 + off);
                let corner = |k: f32| {
                    let a = -std::f32::consts::FRAC_PI_2 + k * std::f32::consts::TAU / 3.0;
                    c0 + q * Vec3::new(a.cos() * r, a.sin() * r, 0.0)
                };
                g.tri(corner(0.0), corner(1.0), corner(2.0), face);
                g.tri(corner(0.0), corner(1.0), corner(2.0), -face);
            }
        }
        PropKind::TrafficLight => {
            g.colour(tone(&look::ROAD, 0.72));
            g.lathe(at(0.0), &[(0.06, 0.0), (0.05, 3.3)], 8);
            let q = Quat::from_rotation_y(yaw);
            let face = q * Vec3::Z;
            g.colour(mix(ink(), tone(&look::ROAD, 0.6), 0.3));
            g.cuboid(at(2.75) + face * 0.12, Vec3::new(0.3, 0.86, 0.22), yaw);
            for (k, col) in [(0.0f32, candy(220, 50, 50)), (1.0, candy(240, 170, 40)), (2.0, candy(60, 190, 90))] {
                g.colour(col);
                g.cuboid(at(3.0 - k * 0.25) + face * 0.235, Vec3::new(0.16, 0.16, 0.02), yaw);
            }
        }
        PropKind::Tree | PropKind::Hedge | PropKind::StreetSign => {}
    }
}

fn lumps(x: f32, y: f32, salt: u32) -> f32 {
    let (i, j) = (x.floor(), y.floor());
    let (fx, fy) = (smooth01(x - i), smooth01(y - j));
    let v = |a: f32, b: f32| unit(vary((i + a) / 7.3, (j + b) / 13.1, salt));
    let (top, bottom) = (v(0.0, 0.0) + (v(1.0, 0.0) - v(0.0, 0.0)) * fx, v(0.0, 1.0) + (v(1.0, 1.0) - v(0.0, 1.0)) * fx);
    top + (bottom - top) * fy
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

fn lawn_patches(c: &mut Chunks, map: &MapData) {
    let cell = 2.0;
    let (nx, ny) = ((map.width / cell) as i32, (map.height / cell) as i32);
    let ways: Vec<&Way> = map.roads.iter().chain(&map.alleys).chain(&map.paths).collect();
    for gx in 0..nx {
        for gy in 0..ny {
            let h = vary(gx as f32 * 2.0, gy as f32 * 2.0, 601);
            let p = MapVec2::new((gx as f32 + unit(h) * 0.8 + 0.1) * cell, (gy as f32 + unit(h >> 8) * 0.8 + 0.1) * cell);
            if !rough_ground(map, p) || ways.iter().any(|w| dist_to_way(p, w) < w.width * 0.5 + 3.0) || map.buildings.iter().any(|b| inside_poly(p, &b.footprint)) {
                continue;
            }
            let r = 0.8 + unit(h >> 4) * 1.3;
            let col = match h >> 3 & 7 {
                0 => mix(grass(0.9), sw(&look::WALL_BUTTER), 0.35),
                1 | 2 => grass(1.0),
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
            if !pts.iter().chain([&p]).all(|q| on_ground(map, *q)) {
                continue;
            }
            let g = &mut c.at(p).flat;
            g.colour(col);
            g.polygon(&pts, PATCH_Y);
        }
    }
}

fn on_ground(map: &MapData, p: MapVec2) -> bool {
    map.surface_at(p).kind == SurfaceKind::Ground && !paved(map, p) && (!DENSE.with(|d| d.get()) || green(map, p))
}

fn rough_ground(map: &MapData, p: MapVec2) -> bool {
    map.areas.iter().any(|a| matches!(a.kind, AreaKind::Field | AreaKind::Wood) && inside_poly(p, &a.polygon))
        && !map.areas.iter().any(|a| matches!(a.kind, AreaKind::Yard | AreaKind::Park) && inside_poly(p, &a.polygon))
}

thread_local! {
    static DENSE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn green(map: &MapData, p: MapVec2) -> bool {
    map.areas.iter().any(|a| matches!(a.kind, AreaKind::Park | AreaKind::Yard | AreaKind::Field | AreaKind::Wood) && inside_poly(p, &a.polygon))
}

fn paved(map: &MapData, p: MapVec2) -> bool {
    map.areas.iter().any(|a| {
        a.kind == AreaKind::Paved && {
            let (lo, hi) = (a.polygon.iter().fold((f32::MAX, f32::MAX), |m, q| (m.0.min(q.x), m.1.min(q.y))), a.polygon.iter().fold((f32::MIN, f32::MIN), |m, q| (m.0.max(q.x), m.1.max(q.y))));
            p.x >= lo.0 && p.x <= hi.0 && p.y >= lo.1 && p.y <= hi.1 && inside_poly(p, &a.polygon)
        }
    })
}

fn tuft(g: &mut Geo, p: MapVec2, h: u32, tall: f32) {
    let t = (h >> 10) as u8 % 40;
    g.colour(grass(0.82 + t as f32 / 220.0));
    let height = (0.12 + unit(h >> 3) * 0.14) * tall.min(1.8);
    for (dx, dz, lean) in [(0.0, 0.0, 0.0), (0.06, 0.03, 0.12), (-0.05, 0.05, -0.12), (0.02, -0.06, 0.08), (-0.04, -0.03, -0.06)] {
        g.taper(to_bevy(p, 0.0) + Vec3::new(dx, 0.0, dz), Vec3::Y + Vec3::new(lean, 0.0, -lean * 0.5), height * (0.8 + dx.abs() * 3.0), 0.024, 0.0, 3);
    }
}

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
                if on_ground(map, p) && rough_ground(map, p) {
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
            PropKind::StreetSign | PropKind::StopSign | PropKind::GiveWaySign | PropKind::SpeedLimitSign | PropKind::SpeedZoneSign | PropKind::TrafficLight => (2, 0.3, 1.0),
            PropKind::Drain => (0, 0.0, 0.0),
        };
        for k in 0..count {
            let h = vary(pr.pos.x + k as f32, pr.pos.y, 503 + k as u32);
            let a = unit(h) * std::f32::consts::TAU;
            let r = reach * (0.5 + unit(h >> 6) * 0.7);
            let p = MapVec2::new(pr.pos.x + a.cos() * r, pr.pos.y + a.sin() * r);
            let paved = |w: &Way| dist_to_way(p, w) < w.width * 0.5 + if w.width > 3.0 { 2.0 } else { 0.3 };
            if map.is_blocked(p) || !on_ground(map, p) || !rough_ground(map, p) || map.roads.iter().chain(&map.alleys).chain(&map.paths).any(paved) {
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

fn ground_cover(c: &mut Chunks, map: &MapData) {
    for (ai, a) in map.areas.iter().enumerate() {
        if !matches!(a.kind, AreaKind::Field | AreaKind::Wood) || a.polygon.len() < 3 {
            continue;
        }
        let (lo, hi) = bbox(&a.polygon);
        let area = ((hi.x - lo.x) * (hi.y - lo.y)).max(1.0);
        let n = ((area * 0.7) as usize).min(700);
        for k in 0..n {
            let h1 = vary(lo.x + k as f32 * 3.7, lo.y + ai as f32, 101 + k as u32);
            let h2 = vary(hi.x - k as f32 * 1.3, hi.y + ai as f32 * 0.7, 211 + k as u32);
            let p = MapVec2::new(lo.x + unit(h1) * (hi.x - lo.x), lo.y + unit(h2) * (hi.y - lo.y));
            if !inside_poly(p, &a.polygon) || map.buildings.iter().any(|b| inside_poly(p, &b.footprint)) || !on_ground(map, p) || !rough_ground(map, p) {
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

pub fn build(map: &MapData) -> StaticWorld {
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
    let mut glazed = BTreeSet::new();

    let st = vernacular::streets(map);
    DENSE.with(|d| d.set(vernacular::dense_core(map)));
    let (open_c, open_s) = if vernacular::dense_core(map) { (st.paved_core.1, st.paved_core.0) } else { (grass(0.78), Surface::Grass) };
    crate::backdrop::build(map, &mut ground, open_c, open_s);
    ground.paint(open_c, open_s, 0.0);
    let ground_start = ground.mark();
    ground.polygon(&[MapVec2::new(0.0, 0.0), MapVec2::new(map.width, 0.0), MapVec2::new(map.width, map.height), MapVec2::new(0.0, map.height)], GROUND_Y);
    ground.drape_from(ground_start, map);

    for (i, a) in map.areas.iter().enumerate() {
        let cen = centroid(&a.polygon);
        let l = chunks.at(cen);
        let t = (vary(cen.x, cen.y, i as u32) % 18) as u8;
        match a.kind {
            AreaKind::Park => {
                l.flat.paint(grass(0.88 + t as f32 / 200.0), Surface::Grass, 0.0);
                l.flat.polygon(&a.polygon, PARK_Y);
            }
            AreaKind::Yard => {
                l.flat.paint(grass(0.97 + t as f32 / 300.0), Surface::Grass, 0.0);
                l.flat.polygon(&a.polygon, YARD_Y);
            }
            AreaKind::Field => {
                l.flat.paint(grass(0.8 + t as f32 / 300.0), Surface::Grass, 0.0);
                l.flat.polygon(&a.polygon, PARK_Y);
            }
            AreaKind::Wood => {
                l.flat.paint(mix(grass(0.72), tone(&look::FENCE_WOOD, 0.55), 0.45), Surface::Soil, 0.0);
                l.flat.polygon(&a.polygon, PARK_Y);
            }
            AreaKind::Paved => {
                l.flat.paint(tone(&look::ASPHALT, 1.06), Surface::Asphalt, 0.0);
                l.flat.polygon(&a.polygon, YARD_Y + 0.003);
            }
            AreaKind::Water => {
                l.flat.paint(st.kerb, Surface::Kerb, 0.0);
                l.flat.polygon(&outset(&a.polygon, 0.35), POND_RIM_Y);
                if !map.yard_objects.iter().any(|y| y.kind == YardKind::Pool && y.outline == a.polygon) {
                    l.water.colour(paint::water());
                    l.water.polygon(&a.polygon, POND_Y + map.yard_base(&a.polygon));
                }
            }
        }
    }
    for w in map.paths.iter().filter(|w| !w.is_bridge()) {
        for seg in w.points.windows(2) {
            for (p, q) in sub_segments(seg[0], seg[1], 40.0) {
                let l = chunks.at(lerp2(p, q, 0.5));
                let dir = surface::along(q.x - p.x, q.y - p.y);
                l.flat.paint(st.kerb, Surface::Kerb, dir);
                l.flat.strip(&[p, q], w.width + PATH_EDGE_EXTRA, PATH_EDGE_TOP);
                l.flat.paint(st.pavement.1, st.pavement.0, dir);
                l.flat.strip(&[p, q], w.width, PATH_TOP);
            }
        }
        for q in w.points.iter().skip(1).take(w.points.len().saturating_sub(2)) {
            let l = chunks.at(*q);
            l.flat.paint(st.pavement.1, st.pavement.0, 0.0);
            l.flat.joint(*q, w.width, PATH_TOP);
        }
    }
    for (kind, n) in [(WayKind::Road, map.roads.len()), (WayKind::Alley, map.alleys.len())] {
        for way in 0..n {
            if !map.ways(kind)[way].is_bridge() { road(&mut chunks, map, kind, way); }
        }
    }
    for w in map.railways.iter().filter(|w| !w.is_bridge()) {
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
    edge_growth(&mut chunks, map);
    chunks.finish(&BTreeMap::new(), map, None);
    for w in map.paths.iter().chain(&map.roads).chain(&map.alleys).chain(&map.railways).filter(|w| w.is_bridge()) {
        bridge_deck(&mut chunks, w, map);
    }
    for (i, y) in map.yard_objects.iter().enumerate() {
        let marks = chunks.mark();
        yard_object(&mut chunks, y, i as u32, map);
        if y.kind == YardKind::Steps { continue; }
        let height = (!matches!(y.kind, YardKind::Patio | YardKind::Driveway | YardKind::GardenBed)).then(|| map.yard_base(&y.outline));
        chunks.finish(&marks, map, height);
    }
    for t in &map.things {
        let plant = if t.growing == sim::humans::Growing::Nothing { 0.0 } else { 1.0 };
        let mesh = crate::furnishings::mesh(t, t.seeds, plant);
        let transform = crate::furnishings::transform(t, map, false);
        chunks.at(t.pos).solid.append_transformed(&mesh, &transform);
    }
    for (i, b) in map.buildings.iter().enumerate() {
        let marks = chunks.mark();
        let pool_start = pools.mark();
        let mut relative = b.clone();
        relative.base_m = 0.0;
        building(&mut chunks, &mut pools, &mut glazed, &relative, i, map);
        chunks.finish(&marks, map, Some(b.base_m));
        pools.translate_from(pool_start, b.base_m);
    }
    for fi in 0..map.fences.len() {
        let marks = chunks.mark();
        let pool_start = pools.mark();
        fence(&mut chunks, &mut pools, map, fi);
        chunks.finish(&marks, map, None);
        pools.drape_from(pool_start, map);
    }
    for d in &map.drainpipes {
        let marks = chunks.mark();
        drainpipe(&mut chunks, map, d);
        chunks.finish(&marks, map, Some(map.buildings.get(d.building as usize).map_or_else(|| map.ground_height(d.pos), |b| b.base_m)));
    }
    let mut record: Vec<Option<&sim::map::Tree>> = vec![None; map.props.len()];
    for t in &map.trees {
        if let Some(r) = record.get_mut(t.prop as usize) {
            *r = Some(t);
        }
    }
    for (pi, p) in map.props.iter().enumerate() {
        let marks = chunks.mark();
        let lamp_start = lamps.len();
        if p.kind == PropKind::Tree {
            let (h, trunk, crown, low) = match record[pi] {
                Some(t) => (t.height_m, t.trunk_radius_m, t.crown_radius_m, t.lowest_branch_m),
                None => sim::motion::world::DEFAULT_TREE,
            };
            if record[pi].is_some_and(|t| t.palm) {
                palm(&mut chunks, p.pos, h, trunk, crown);
            } else {
            let kind = tree_look(record[pi]);
            let evergreen = record[pi].and_then(|t| t.leaf_cycle).map_or(kind == TreeLook::Conifer || record[pi].is_some_and(|t| t.leaf_type == Some(sim::map::LeafType::Needleleaved)), |cycle| cycle == sim::map::LeafCycle::Evergreen);
            let leaves = if evergreen { (1.0, 0.0) } else { foliage() };
            tree(&mut chunks, p.pos, h, trunk, crown, low, kind, leaves);
            }
        } else if p.kind == PropKind::StreetSign {
            street_sign(&mut chunks, map, p.pos);
        } else if p.kind != PropKind::Hedge {
            prop(&mut chunks, p.kind, p.pos, map.facing_of(p.pos), &mut lamps, map, map.fixture_details.iter().find(|d| d.prop == pi as u32));
        }
        let base = map.ground_height(p.pos);
        chunks.finish(&marks, map, Some(base));
        for lamp in &mut lamps[lamp_start..] { lamp.y += base; }
    }
    let marks = chunks.mark();
    crossings(&mut chunks, map);
    chunks.finish(&marks, map, None);
    overhead_wires(&mut chunks, map);
    for &bulb in &lamps {
        pool_disc(&mut pools, Vec3::new(bulb.x, 0.07 + map.ground_height(MapVec2::new(bulb.x, -bulb.z)), bulb.z), 7.5, (255, 168, 80), 0.55);
    }
    let signs = chunks.0.values_mut().flat_map(|l| std::mem::take(&mut l.signs)).collect();
    StaticWorld { ground, chunks: chunks.0, lamps, pools, signs, glazed }
}

fn bridge_deck(chunks: &mut Chunks, w: &Way, map: &MapData) {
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
            let (h0, h1) = (map.bridge_height(w, along + s0), map.bridge_height(w, along + s1));
            let l = chunks.at(lerp2(p0, p1, 0.5));
            let side = |p: sim::map::Vec2, sgn: f32| sim::map::Vec2::new(p.x + nx * sgn, p.y + ny * sgn);
            let (surface, colour) = vernacular::road(w, map);
            l.solid.paint(colour, surface, surface::along(ux, uy));
            l.solid.quad(to_bevy(side(p0, 1.0), h0), to_bevy(side(p1, 1.0), h1), to_bevy(side(p1, -1.0), h1), to_bevy(side(p0, -1.0), h0), Vec3::Y);
            l.solid.colour(tone(&look::PAVEMENT, 0.6));
            for sgn in [1.0f32, -1.0] {
                let out = Vec3::new(nx * sgn, 0.0, -ny * sgn);
                l.solid.quad(to_bevy(side(p0, sgn), h0 - 0.2), to_bevy(side(p1, sgn), h1 - 0.2), to_bevy(side(p1, sgn), h1), to_bevy(side(p0, sgn), h0), out);
                for y in [0.55, 1.1] {
                    let from = to_bevy(side(p0, sgn), h0 + y);
                    let delta = to_bevy(side(p1, sgn), h1 + y) - from;
                    l.solid.taper(from, delta.normalize(), delta.length(), 0.035, 0.035, 6);
                }
                l.solid.cuboid(to_bevy(side(p0, sgn), h0 + 0.55), Vec3::new(0.06, 1.1, 0.06), 0.0);
            }
            while along + s1 >= next_pier {
                let t = next_pier - along;
                let c = sim::map::Vec2::new(a.x + ux * t, a.y + uy * t);
                let h = map.bridge_height(w, next_pier);
                let base = map.ground_height(c);
                if h - base > 1.0 {
                    let sq = [sim::map::Vec2::new(c.x - 0.3, c.y - 0.3), sim::map::Vec2::new(c.x + 0.3, c.y - 0.3), sim::map::Vec2::new(c.x + 0.3, c.y + 0.3), sim::map::Vec2::new(c.x - 0.3, c.y + 0.3)];
                    l.solid.walls(&sq, base, h - 0.2);
                }
                next_pier += 12.0;
            }
        }
        along += len;
    }
}

fn crossings(c: &mut Chunks, map: &MapData) {
    let white = if vernacular::country(map) == "CH" { candy(250, 206, 70) } else { tone(&look::PAVEMENT, 1.0) };
    for x in &map.crossings {
        let yaw = x.along.y.atan2(x.along.x);
        let n = MapVec2::new(-x.along.y, x.along.x);
        let paint = |c: &mut Chunks, s: f32, off: f32, len: f32, wid: f32| {
            let m = MapVec2::new(x.at.x + x.along.x * s + n.x * off, x.at.y + x.along.y * s + n.y * off);
            let l = c.at(m);
            l.flat.colour(white);
            l.flat.cuboid(to_bevy(m, ASPHALT_TOP + 0.003), Vec3::new(len, 0.006, wid), yaw);
        };
        let half = x.width * 0.5 - 0.3;
        if x.zebra {
            let mut off = -half + 0.25;
            while off <= half - 0.25 {
                paint(c, 0.0, off, 2.5, 0.5);
                off += 1.0;
            }
        } else {
            for s in [-1.5f32, 1.5] {
                paint(c, s, 0.0, 0.25, half * 2.0);
            }
            let mut off = -half + 0.3;
            while off <= half - 0.3 {
                paint(c, 0.0, off, 2.6, 0.35);
                off += 0.9;
            }
        }
    }
}

fn car_front(map: &MapData, cen: MapVec2, u: MapVec2) -> MapVec2 {
    let flip = MapVec2::new(-u.x, -u.y);
    let left_hand = matches!(map.region.as_str(), "uk_ireland" | "au_east" | "au_south" | "nz");
    let kerbside = map
        .roads
        .iter()
        .chain(&map.alleys)
        .filter(|w| !w.service)
        .filter_map(|w| {
            let d = dist_to_way(cen, w);
            (d <= w.width * 0.5 + 0.8).then_some((w, d))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1));
    if let Some((w, _)) = kerbside {
        let mut best: Option<(f32, MapVec2, MapVec2)> = None;
        for seg in w.points.windows(2) {
            let (a, b) = (seg[0], seg[1]);
            let l = (b.x - a.x).hypot(b.y - a.y).max(1e-3);
            let d = MapVec2::new((b.x - a.x) / l, (b.y - a.y) / l);
            let t = ((cen.x - a.x) * d.x + (cen.y - a.y) * d.y).clamp(0.0, l);
            let q = MapVec2::new(a.x + d.x * t, a.y + d.y * t);
            let dd = (cen.x - q.x).hypot(cen.y - q.y);
            if best.is_none_or(|bb| dd < bb.0) {
                best = Some((dd, q, d));
            }
        }
        if let Some((_, q, d)) = best {
            let right = MapVec2::new(d.y, -d.x);
            let on_right = (cen.x - q.x) * right.x + (cen.y - q.y) * right.y >= 0.0;
            let travel = if on_right != left_hand { d } else { MapVec2::new(-d.x, -d.y) };
            return if u.x * travel.x + u.y * travel.y >= 0.0 { u } else { flip };
        }
    }
    let nearest = map
        .buildings
        .iter()
        .map(|b| (centroid(&b.footprint), sim::map::dist_to_boundary(&b.footprint, cen)))
        .filter(|(_, d)| *d <= 14.0)
        .min_by(|a, b| a.1.total_cmp(&b.1));
    match nearest {
        Some((bc, _)) if (bc.x - cen.x) * u.x + (bc.y - cen.y) * u.y < 0.0 => flip,
        _ => u,
    }
}

#[cfg(test)]
mod neighborhood_render_tests {
    use super::*;

    #[test]
    fn horizontal_fence_members_match_physical_aperture_bands() {
        let mut map = sim::map::test_map();
        map.terrain = None;
        map.openings.clear();
        for form in [sim::map::BarrierForm::Slat, sim::map::BarrierForm::Rail] {
            let mut f = sim::map::Fence::of(vec![MapVec2::new(0.0, 0.0), MapVec2::new(4.0, 0.0)], 1.8, FenceMaterial::Wood);
            f.form = Some(form);
            f.base = Some(area::BarrierBase { height_m: 0.6, material: area::BarrierMaterial::Stone, colour: None });
            map.fences = vec![f.clone()];
            let mut chunks = Chunks(BTreeMap::new());
            fence(&mut chunks, &mut Geo::default(), &map, 0);
            let mesh = chunks.0.into_values().next().unwrap().solid.into_mesh();
            let points = mesh.attribute(Mesh::ATTRIBUTE_POSITION).unwrap().as_float3().unwrap();
            let bevy::mesh::VertexAttributeValues::Float32x2(uv) = mesh.attribute(Mesh::ATTRIBUTE_UV_0).unwrap() else { panic!("mesh UV"); };
            let bevy::mesh::Indices::U32(indices) = mesh.indices().unwrap() else { panic!("mesh indices"); };
            for tri in indices.as_chunks::<3>().0 {
                if uv[tri[0] as usize][0] != Surface::Boards as u8 as f32 { continue; }
                let y = tri.iter().map(|&i| points[i as usize][1]).sum::<f32>() / 3.0;
                assert!(f.horizontal_members().iter().any(|&(lo, hi)| y >= lo - 0.0001 && y <= hi + 0.0001));
            }
        }
    }

    #[test]
    fn bridge_mesh_uses_bank_plane_above_river_bed() {
        let mut map = sim::map::test_map();
        map.terrain = Some(area::Terrain { origin: area::Vec2::new(0.0, 0.0), spacing_m: 10.0, width: 3, height: 2, elevations_m: vec![Some(0.0), Some(-5.0), Some(2.0), Some(0.0), Some(-5.0), Some(2.0)], reference_m: 0.0 });
        let mut way = Way::new(vec![MapVec2::new(2.0, 5.0), MapVec2::new(20.0, 5.0)], 2.0);
        way.bridge = true;
        way.surface = Some(sim::map::StreetSurface::Asphalt);
        let mut chunks = Chunks(BTreeMap::new());
        bridge_deck(&mut chunks, &way, &map);
        let mesh = chunks.0.into_values().next().unwrap().solid.into_mesh();
        let points = mesh.attribute(Mesh::ATTRIBUTE_POSITION).unwrap().as_float3().unwrap();
        let bevy::mesh::VertexAttributeValues::Float32x2(uv) = mesh.attribute(Mesh::ATTRIBUTE_UV_0).unwrap() else { panic!("mesh UV"); };
        let bevy::mesh::Indices::U32(indices) = mesh.indices().unwrap() else { panic!("mesh indices"); };
        let mut deck = 0;
        for tri in indices.as_chunks::<3>().0 {
            if uv[tri[0] as usize][0] != Surface::Asphalt as u8 as f32 { continue; }
            let p = tri.iter().map(|&i| Vec3::from(points[i as usize])).sum::<Vec3>() / 3.0;
            assert!((p.y - map.bridge_height(&way, p.x - 2.0)).abs() < 0.001);
            if (8.0..12.0).contains(&p.x) { assert!(p.y - map.ground_height(MapVec2::new(p.x, -p.z)) > 2.0); }
            deck += 1;
        }
        assert_eq!(deck, 36);
    }

    #[test]
    fn seasonal_crowns_preserve_measured_extent() {
        for kind in [TreeLook::Broadleaf, TreeLook::Birch, TreeLook::Plane, TreeLook::Columnar, TreeLook::Willow, TreeLook::Conifer] {
            for leaves in [(0.0, 0.0), (0.4, 0.8), (0.65, 0.0), (1.0, 0.0)] {
                let mut chunks = Chunks(BTreeMap::new());
                tree(&mut chunks, MapVec2::new(0.0, 0.0), 10.0, 0.2, 3.0, 2.0, kind, leaves);
                let mesh = chunks.0.into_values().next().unwrap().solid.into_mesh();
                let points = mesh.attribute(Mesh::ATTRIBUTE_POSITION).unwrap().as_float3().unwrap();
                let normals = mesh.attribute(Mesh::ATTRIBUTE_NORMAL).unwrap().as_float3().unwrap();
                let bevy::mesh::VertexAttributeValues::Float32x2(uv) = mesh.attribute(Mesh::ATTRIBUTE_UV_0).unwrap() else { panic!("mesh UV"); };
                let bevy::mesh::Indices::U32(indices) = mesh.indices().unwrap() else { panic!("mesh indices"); };
                assert!(points.iter().all(|p| p[0].hypot(p[2]) <= 3.01), "{kind:?} {leaves:?}");
                assert!(points.iter().all(|p| p[1] <= 10.05), "{kind:?} {leaves:?}");
                for tri in indices.as_chunks::<3>().0 {
                    if uv[tri[0] as usize][0] != Surface::Foliage as u8 as f32 { continue; }
                    let (a, b, c) = (Vec3::from(points[tri[0] as usize]), Vec3::from(points[tri[1] as usize]), Vec3::from(points[tri[2] as usize]));
                    let face = (b - a).cross(c - a);
                    if face.length_squared() < 1e-10 { continue; }
                    let nsum = Vec3::from(normals[tri[0] as usize]) + Vec3::from(normals[tri[1] as usize]) + Vec3::from(normals[tri[2] as usize]);
                    assert!(face.dot(nsum) >= -1e-4, "inverted foliage triangle for {kind:?} {leaves:?}");
                }
                if leaves.0 == 1.0 {
                    let foliage: Vec<_> = points.iter().zip(uv).filter(|(_, uv)| uv[0] == Surface::Foliage as u8 as f32).map(|(p, _)| p).collect();
                    let extent = |axis| foliage.iter().map(|p| p[axis]).fold(f32::NEG_INFINITY, f32::max) - foliage.iter().map(|p| p[axis]).fold(f32::INFINITY, f32::min);
                    let top = foliage.iter().map(|p| p[1]).fold(f32::NEG_INFINITY, f32::max);
                    assert!(extent(0) >= 5.2 && extent(2) >= 5.2 && top >= 9.7, "{kind:?}: {}, {}, {top}", extent(0), extent(2));
                }
            }
        }
    }

    #[test]
    fn explicit_date_changes_deciduous_geometry() {
        let mut winter = Chunks(BTreeMap::new());
        let mut summer = Chunks(BTreeMap::new());
        let p = MapVec2::new(0.0, 0.0);
        tree(&mut winter, p, 10.0, 0.2, 3.0, 2.0, TreeLook::Broadleaf, (0.0, 0.0));
        tree(&mut summer, p, 10.0, 0.2, 3.0, 2.0, TreeLook::Broadleaf, (1.0, 0.0));
        let winter = winter.0.values().next().unwrap().solid.triangles();
        let summer = summer.0.values().next().unwrap().solid.triangles();
        assert!(winter > 100 && summer > winter + 100, "winter={winter}, summer={summer}");
    }

    #[test]
    fn rendered_step_treads_match_shared_physical_profile() {
        let map = sim::map::test_map();
        let steps = sim::map::YardObject { kind: YardKind::Steps, outline: vec![MapVec2::new(0.0, 0.0), MapVec2::new(1.0, 0.0), MapVec2::new(1.0, 1.5), MapVec2::new(0.0, 1.5)], height_m: 0.9, colour: None, source: sim::map::Source::Generated };
        let mut chunks = Chunks(BTreeMap::new());
        yard_object(&mut chunks, &steps, 0, &map);
        let mesh = chunks.0.into_values().next().unwrap().solid.into_mesh();
        let points = mesh.attribute(Mesh::ATTRIBUTE_POSITION).unwrap().as_float3().unwrap();
        let normals = mesh.attribute(Mesh::ATTRIBUTE_NORMAL).unwrap().as_float3().unwrap();
        let bevy::mesh::Indices::U32(indices) = mesh.indices().unwrap() else { panic!("mesh indices"); };
        let mut treads = 0;
        for tri in indices.as_chunks::<3>().0 {
            if normals[tri[0] as usize][1] < 0.9 { continue; }
            let p = tri.iter().map(|&i| Vec3::from(points[i as usize])).sum::<Vec3>() / 3.0;
            assert!((p.y - map.step_height(&steps, MapVec2::new(p.x, -p.z))).abs() < 0.0001);
            treads += 1;
        }
        assert_eq!(treads, steps.step_count() * 2);
    }
}
