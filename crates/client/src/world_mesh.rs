
use std::collections::{BTreeMap, BTreeSet};

use bevy::prelude::*;
use sim::map::{
    car_front, centroid, point_in_polygon, sign_plates, yard_axes, Drainpipe, Opening, PipeMaterial, POOL_APRON, POOL_RIM, outset, pitched_roof, prop_yaw, Building, BuildingKind, MapData, PropKind,
    Vec2 as MapVec2, WallKind, YardKind,
};
pub use sim::map::vary;
use sim::map::{dist_to_way, GRASS_TOP};

use crate::engine::look;
use crate::surface::Surface;
use crate::buildings;
use crate::fences::{Run, Span};
use crate::kit::Kit;
use crate::{props, yard};
use crate::flora::{self, leaves::LeafGeo, tree::{Key, TreeLook}, Stand};
use crate::geom::{lerp2, pick, signed_area, to_bevy, unit, Geo};
use crate::paint::{self, candy, ink, mix, shade, sw, tone};

const PATCH_Y: f32 = 0.022;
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
    pub pools: Geo,
    pub leaf: LeafGeo,
    pub signs: Vec<crate::signs::SignFace>,
    pub stands: Vec<Stand>,
    pub cars: Vec<crate::car::Parked>,
}

impl Layers {
    fn append(&mut self, other: Layers) {
        self.solid.append(&other.solid);
        self.flat.append(&other.flat);
        self.lit.append(&other.lit);
        self.glow.append(&other.glow);
        self.water.append(&other.water);
        self.glass.append(&other.glass);
        self.pools.append(&other.pools);
        if !other.leaf.is_empty() {
            self.leaf.append(&other.leaf, &Transform::IDENTITY);
        }
        self.signs.extend(other.signs);
        self.stands.extend(other.stands);
        self.cars.extend(other.cars);
    }

    fn mark(&self) -> LayerMark {
        LayerMark(
            [self.solid.mark(), self.flat.mark(), self.lit.mark(), self.glow.mark(), self.water.mark(), self.glass.mark()],
            self.signs.len(),
            self.leaf.mark(),
            self.stands.len(),
        )
    }

    fn finish(&mut self, m: LayerMark, map: &MapData, height: Option<f32>) {
        if map.terrain.is_none() {
            return;
        }
        let LayerMark(starts, signs, leaf, stands) = m;
        for (i, g) in [&mut self.solid, &mut self.flat, &mut self.lit, &mut self.glow, &mut self.water, &mut self.glass].into_iter().enumerate() {
            if let Some(h) = height {
                g.translate_from(starts[i], h);
            } else if i < 4 {
                g.drape_from(starts[i], map);
            }
        }
        self.leaf.shift_from(leaf, |p| height.unwrap_or_else(|| map.ground_height(MapVec2::new(p.x, -p.z))));
        for s in &mut self.stands[stands..] {
            s.at.y += height.unwrap_or_else(|| map.ground_height(MapVec2::new(s.at.x, -s.at.z)));
        }
        for sign in &mut self.signs[signs..] {
            let h = height.unwrap_or_else(|| map.ground_height(MapVec2::new(sign.corners[0].x, -sign.corners[0].z)));
            for p in &mut sign.corners {
                p.y += h;
            }
        }
    }

    fn translate(&mut self, height: f32) {
        for g in [&mut self.solid, &mut self.flat, &mut self.lit, &mut self.glow, &mut self.water, &mut self.glass] {
            g.translate_from(0, height);
        }
        self.leaf.shift_from(0, |_| height);
        for s in &mut self.stands {
            s.at.y += height;
        }
        for sign in &mut self.signs {
            for p in &mut sign.corners {
                p.y += height;
            }
        }
    }
}

pub struct StaticWorld {
    pub ground: Geo,
    pub chunks: BTreeMap<(i32, i32), Layers>,
    pub lamps: Vec<Vec3>,
    pub pools: Geo,
    pub signs: Vec<crate::signs::SignFace>,
    pub glazed: BTreeSet<(usize, usize)>,
    pub stands: Vec<Stand>,
    pub cars: Vec<crate::car::Parked>,
}

impl Layers {
    fn geos(&self) -> [&Geo; 7] {
        [&self.solid, &self.flat, &self.lit, &self.glow, &self.water, &self.glass, &self.pools]
    }

    pub fn meshes(&self) -> usize {
        self.geos().iter().filter(|g| !g.is_empty()).count() + usize::from(!self.leaf.is_empty())
    }

    pub fn triangles(&self) -> usize {
        self.geos().iter().map(|g| g.triangles()).sum::<usize>() + self.leaf.triangles()
    }

    pub fn bounds(&self) -> (Vec3, Vec3) {
        self.geos().iter().map(|g| g.bounds()).fold((Vec3::MAX, Vec3::MIN), |(lo, hi), (a, b)| (lo.min(a), hi.max(b)))
    }

    pub fn coarse(&self, cell: f32) -> Layers {
        Layers {
            solid: self.solid.coarse(cell, false),
            flat: self.flat.coarse(cell, true),
            lit: self.lit.coarse(cell, false),
            glow: self.glow.coarse(cell, false),
            water: self.water.coarse(cell, true),
            glass: self.glass.coarse(cell, false),
            pools: self.pools.coarse(cell, true),
            leaf: self.leaf.clone(),
            ..default()
        }
    }
}

fn radial_disc(g: &mut Geo, c: Vec3, r: f32, col: (u8, u8, u8), alpha: f32, n: usize, inner: bool) {
    let (rr, gg, bb) = (col.0 as f32 / 255.0, col.1 as f32 / 255.0, col.2 as f32 / 255.0);
    let (mid, soft, rim) = (Color::srgba(rr, gg, bb, alpha), Color::srgba(rr, gg, bb, alpha * 0.35), Color::srgba(rr, gg, bb, 0.0));
    let at = |k: usize, rad: f32| c + Vec3::new((k as f32 / n as f32 * std::f32::consts::TAU).cos(), 0.0, (k as f32 / n as f32 * std::f32::consts::TAU).sin()) * rad;
    for k in 0..n {
        if inner {
            g.tri_graded([(c, mid), (at(k, r * 0.45), soft), (at(k + 1, r * 0.45), soft)]);
            g.quad_graded(at(k, r * 0.45), soft, at(k + 1, r * 0.45), soft, at(k + 1, r), rim, at(k, r), rim);
        } else {
            g.tri_graded([(c, mid), (at(k, r), rim), (at(k + 1, r), rim)]);
        }
    }
}

pub(crate) fn pool_disc(g: &mut Geo, c: Vec3, r: f32, col: (u8, u8, u8), alpha: f32) {
    radial_disc(g, c, r, col, alpha, 14, true);
}

pub(crate) fn window_spill(g: &mut Geo, base: Vec3, out: Vec3, along: Vec3, col: (u8, u8, u8), reach: f32, half: f32) {
    let (rr, gg, bb) = (col.0 as f32 / 255.0, col.1 as f32 / 255.0, col.2 as f32 / 255.0);
    let near = Color::srgba(rr, gg, bb, 0.30);
    let far = Color::srgba(rr, gg, bb, 0.0);
    let (a, b) = (base - along * half * 0.6, base + along * half * 0.6);
    let (c, d) = (base + out * reach + along * half, base + out * reach - along * half);
    g.quad_graded(a, near, b, near, c, far, d, far);
}

fn chunk_key(p: MapVec2) -> (i32, i32) {
    ((p.x / CHUNK).floor() as i32, (p.y / CHUNK).floor() as i32)
}

pub fn chunk_of(p: Vec3) -> (i32, i32) {
    chunk_key(MapVec2::new(p.x, -p.z))
}

#[derive(Clone, Copy, Default)]
pub(crate) struct LayerMark([usize; 6], usize, usize, usize);

pub(crate) struct Chunks(pub(crate) BTreeMap<(i32, i32), Layers>);

pub(crate) type ChunkMarks = BTreeMap<(i32, i32), LayerMark>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Owner {
    Ways,
    Bridges,
    Drains,
    Yard(usize),
    Thing(usize),
    Building(usize),
    Fence(usize),
    Pipe(usize),
    Prop(usize),
    Car(usize),
    Person(usize),
}

enum DrawnRef<'a> {
    Chunks(&'a Chunks, &'a ChunkMarks),
    Layer(&'a Layers, LayerMark),
}

pub struct Drawn<'a>(DrawnRef<'a>);

fn layer_tris(l: &Layers, m: LayerMark) -> impl Iterator<Item = ([Vec3; 3], u8)> + '_ {
    [(&l.solid, 0), (&l.flat, 1), (&l.lit, 2), (&l.glass, 5)]
        .into_iter()
        .flat_map(move |(g, i)| g.tris_since(m.0[i]))
        .chain(l.leaf.tris_since(m.2, true).map(|t| (t, Surface::Metal as u8)))
}

impl Drawn<'_> {
    pub fn tris(&self) -> Vec<([Vec3; 3], u8)> {
        match self.0 {
            DrawnRef::Chunks(chunks, marks) => chunks.0.iter().flat_map(|(key, l)| layer_tris(l, marks.get(key).copied().unwrap_or_default())).collect(),
            DrawnRef::Layer(l, m) => layer_tris(l, m).collect(),
        }
    }

    pub fn stands(&self) -> impl Iterator<Item = &Stand> {
        let iter: Box<dyn Iterator<Item = &Stand> + '_> = match self.0 {
            DrawnRef::Chunks(chunks, marks) => Box::new(chunks.0.iter().flat_map(|(key, l)| &l.stands[marks.get(key).map_or(0, |m| m.3)..])),
            DrawnRef::Layer(l, m) => Box::new(l.stands[m.3..].iter()),
        };
        iter
    }
}


impl Chunks {
    pub(crate) fn at(&mut self, p: MapVec2) -> &mut Layers {
        self.0.entry(chunk_key(p)).or_default()
    }

    pub(crate) fn mark(&self) -> ChunkMarks {
        self.0.iter().map(|(key, l)| (*key, l.mark())).collect()
    }

    pub(crate) fn finish(&mut self, marks: &ChunkMarks, map: &MapData, height: Option<f32>) {
        if map.terrain.is_none() {
            return;
        }
        for (key, l) in &mut self.0 {
            l.finish(marks.get(key).copied().unwrap_or_default(), map, height);
        }
    }

    fn merge_grouped(&mut self, grouped: BTreeMap<(i32, i32), Vec<Layers>>) {
        let work: Vec<_> = grouped.into_iter().map(|(k, parts)| (k, self.0.remove(&k).unwrap_or_default(), parts)).collect();
        if work.is_empty() {
            return;
        }
        let threads = std::thread::available_parallelism().map_or(1, |v| v.get()).min(work.len());
        let queue = std::sync::Mutex::new(work.into_iter());
        let merged: Vec<((i32, i32), Layers)> = std::thread::scope(|s| {
            let jobs: Vec<_> = (0..threads)
                .map(|_| {
                    s.spawn(|| {
                        let mut out = Vec::new();
                        while let Some((k, mut dst, parts)) = queue.lock().unwrap().next() {
                            for p in parts {
                                dst.append(p);
                            }
                            out.push((k, dst));
                        }
                        out
                    })
                })
                .collect();
            jobs.into_iter().flat_map(|j| j.join().unwrap()).collect()
        });
        for (k, dst) in merged {
            self.0.insert(k, dst);
        }
    }
}

pub(crate) fn home(bd: &Building) -> bool {
    !matches!(bd.kind, BuildingKind::Shop | BuildingKind::Restaurant | BuildingKind::Shed) && matches!(bd.wall, WallKind::Brick | WallKind::Wood | WallKind::Plaster | WallKind::Stone)
}

pub(crate) fn building_paint(bd: &Building, idx: usize) -> (Color, Color, bool) {
    let seed = building_seed(centroid(&bd.footprint), idx);
    let wall_c = bd.wall_colour.map(|rgb| paint::wall_rgb(rgb, bd.wall)).unwrap_or_else(|| {
        if home(bd) { paint::facade(bd.wall, seed >> 14, unit(seed >> 3)) } else { paint::commercial(bd.wall, seed >> 14, unit(seed >> 3)) }
    });
    let sloped = pitched_roof(bd).is_some() || !bd.roof_faces.is_empty() && bd.roof.shape != sim::map::RoofShape::Flat;
    let roof_c = match bd.roof.colour {
        Some(rgb) => paint::photo_roof(rgb),
        None if sloped => paint::roof_for(bd.roof.material, seed >> 20, unit(seed >> 5)),
        None => paint::flat_roof((seed >> 6) as usize, unit(seed >> 5)),
    };
    (wall_c, roof_c, sloped)
}

fn overhead_wires(c: &mut Chunks, map: &MapData) {
    let wire = mix(ink(), tone(&look::ROAD, 0.5), 0.3);
    for w in &map.wires {
        let offsets: &[f32] = if w.service_drop || w.kind != sim::map::WireKind::Power { &[0.0] } else { &[-0.95, 0.0, 0.95] };
        let rad = if w.service_drop { 0.007 } else { 0.010 };
        for i in 0..w.points.len().saturating_sub(1) {
            let (a, b) = (w.points[i], w.points[i + 1]);
            let len = (b.x - a.x).hypot(b.y - a.y);
            if len < 0.5 { continue }
            let l = c.at(lerp2(a, b, 0.5));
            l.solid.paint(wire, Surface::Rubber, 0.0);
            let side = MapVec2::new(-(b.y - a.y) / len, (b.x - a.x) / len);
            let (za, zb) = (map.ground_height(a) + w.point_height(i), map.ground_height(b) + w.point_height(i + 1));
            if !w.service_drop {
                for (pt, zh) in [(a, w.point_height(i)), (b, w.point_height(i + 1))] {
                    let has_pole = map.props.iter().any(|p| matches!(p.kind, PropKind::UtilityPole | PropKind::Fixture(area::FixtureKind::UtilityPole)) && p.pos.dist(pt) < 3.0);
                    if !has_pole {
                        let base = map.ground_height(pt);
                        l.solid.paint(candy(116, 96, 78), Surface::Timber, 0.1).taper(to_bevy(pt, base - 0.5), Vec3::Y, zh + 0.6, 0.14, 0.1, 8);
                        l.solid.paint(wire, Surface::Rubber, 0.0);
                    }
                }
            }
            let sag = w.sag(len);
            for &k in offsets {
                let off = |p: MapVec2| MapVec2::new(p.x + side.x * k, p.y + side.y * k);
                let n = 6;
                let pt = |t: f32| {
                    let q = lerp2(off(a), off(b), t);
                    to_bevy(q, za * (1.0 - t) + zb * t - 4.0 * t * (1.0 - t) * sag)
                };
                for s in 0..n {
                    let (p0, p1) = (pt(s as f32 / n as f32), pt((s + 1) as f32 / n as f32));
                    let d = p1 - p0;
                    l.solid.taper(p0, d.normalize_or_zero(), d.length(), rad, rad, 5);
                }
            }
        }
    }
}

fn step_handrails(c: &mut Chunks, map: &MapData) {
    for w in map.paths.iter().filter(|w| w.steps && w.handrail && !w.is_bridge()) {
        let half = w.width * 0.5;
        for seg in w.points.windows(2) {
            let (a, b) = (seg[0], seg[1]);
            let len = (b.x - a.x).hypot(b.y - a.y);
            if len < 0.2 { continue }
            let (ux, uy) = ((b.x - a.x) / len, (b.y - a.y) / len);
            let (nx, ny) = (-uy * half, ux * half);
            let l = c.at(lerp2(a, b, 0.5));
            l.solid.paint(candy(72, 76, 80), Surface::Metal, 0.2);
            for side in [-1.0f32, 1.0] {
                let (p, q) = (MapVec2::new(a.x + nx * side, a.y + ny * side), MapVec2::new(b.x + nx * side, b.y + ny * side));
                let (za, zb) = (map.ground_height(p), map.ground_height(q));
                let (p0, p1) = (to_bevy(p, za + 0.9), to_bevy(q, zb + 0.9));
                let d = p1 - p0;
                l.solid.taper(p0, d.normalize_or_zero(), d.length(), 0.025, 0.025, 6);
                let posts = (len / 1.5).ceil().max(1.0) as usize;
                for k in 0..=posts {
                    let t = k as f32 / posts as f32;
                    let r = lerp2(p, q, t);
                    let z = za * (1.0 - t) + zb * t;
                    l.solid.taper(to_bevy(r, z), Vec3::Y, 0.9, 0.02, 0.02, 6);
                }
            }
        }
    }
}



pub(crate) fn building_seed(cen: MapVec2, idx: usize) -> u32 {
    vary(cen.x, cen.y, 17 + idx as u32)
}

pub(crate) fn rgb3(c: [u8; 3]) -> Color {
    candy(c[0], c[1], c[2])
}

pub const PASSABLE_MIN_CM: f32 = 7.0;

pub fn passable(o: &Opening) -> bool {
    o.width_cm() >= PASSABLE_MIN_CM && o.height_cm() >= PASSABLE_MIN_CM
}

fn fence(c: &mut Chunks, pools: &mut Geo, map: &MapData, fi: usize, opens: &[&Opening]) {
    let f = &map.fences[fi];
    let run = Run::new(f, fi);
    let body = f.height - sim::map::FENCE_CAP;
    let mut s_base = 0.0_f32;
    for seg in f.points.windows(2) {
        let (a, b) = (seg[0], seg[1]);
        let len = (b.x - a.x).hypot(b.y - a.y);
        if len < 1e-3 {
            continue;
        }
        let yaw = (b.y - a.y).atan2(b.x - a.x);
        let at = |s: f32| lerp2(a, b, ((s - s_base) / len).clamp(0.0, 1.0));
        let span = |s0: f32, s1: f32, y0: f32, y1: f32| Span { p: at(s0), q: at(s1), y0, y1 };
        let n = (len / 25.0).ceil().max(1.0) as usize;
        for k in 0..n {
            let (sa, sb) = (s_base + len * k as f32 / n as f32, s_base + len * (k + 1) as f32 / n as f32);
            let l = c.at(at((sa + sb) * 0.5));
            let mut cuts: Vec<(f32, f32, &Opening)> = opens.iter().filter(|o| o.s1 > sa && o.s0 < sb).map(|o| (o.s0.max(sa), o.s1.min(sb), *o)).collect();
            cuts.sort_by(|x, y| x.0.total_cmp(&y.0));
            let (mut cursor, mut top) = (sa, sa);
            let (mut solid, mut caps) = (Vec::new(), Vec::new());
            for &(c0, c1, o) in &cuts {
                if c0 > cursor {
                    run.panel(l, span(cursor, c0, 0.0, body));
                    solid.push((cursor, c0));
                }
                let (lo, hi, gate) = (o.bottom_cm / 100.0, (o.top_cm / 100.0).min(body), run.is_gate(o));
                if gate {
                    run.gate(l, o, at(c0), at(c1), yaw, hi);
                } else if hi < body {
                    run.panel(l, span(c0, c1, hi, body));
                }
                if lo > 0.0 {
                    run.panel(l, span(c0, c1, 0.0, lo));
                }
                if gate || hi >= body - 0.01 {
                    if c0 > top {
                        caps.push((top, c0));
                    }
                    top = c1.max(top);
                }
                cursor = c1.max(cursor);
            }
            if sb > cursor {
                run.panel(l, span(cursor, sb, 0.0, body));
                solid.push((cursor, sb));
            }
            if sb > top {
                caps.push((top, sb));
            }
            for (s0, s1) in caps {
                run.cap(l, &span(s0, s1, 0.0, 0.0));
            }
            for (s0, s1) in solid {
                let m = ((s1 - s0) / f.post_spacing()).ceil().max(1.0) as i32;
                for j in 0..=m {
                    run.post(l, at(s0 + (s1 - s0) * j as f32 / m as f32), yaw);
                }
            }
            for &(c0, c1, o) in &cuts {
                run.post(l, at(c0), yaw);
                run.post(l, at(c1), yaw);
                let mid = (o.s0 + o.s1) * 0.5;
                if o.kind != sim::map::OpeningKind::Hole || !passable(o) || mid < sa || mid >= sb {
                    continue;
                }
                let mid = to_bevy(at(mid), 0.0);
                let out = Vec3::new(-yaw.sin(), 0.0, -yaw.cos());
                for side in [-1.0_f32, 1.0] {
                    run.worn(&mut l.flat, mid + out * side * 0.45, fi as u32);
                    radial_disc(pools, mid + out * side * 0.55 + Vec3::Y * 0.025, 0.6, (255, 200, 87), 0.5, 8, false);
                }
                radial_disc(pools, mid + Vec3::Y * (o.bottom_cm / 100.0 + 0.04), (o.s1 - o.s0).max(0.3) * 0.7, (255, 241, 216), 0.3, 8, false);
            }
        }
        s_base += len;
    }
}

fn drainpipe(c: &mut Chunks, map: &MapData, d: &Drainpipe, height: f32) -> ((i32, i32), LayerMark) {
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
    let (col, surf) = match d.material {
        PipeMaterial::Pvc => (mix(ink(), tone(&look::ROAD, 0.5), 0.55), Surface::Paint),
        PipeMaterial::CastIron => (mix(ink(), tone(&look::ROAD, 0.5), 0.25), Surface::Metal),
    };
    let key = chunk_key(p);
    let l = c.0.entry(key).or_default();
    let mark = l.mark();
    let g = &mut l.solid;
    g.paint(col, surf, 0.45).lathe(to_bevy(p, 0.0), &[(r, 0.0), (r, d.top_m)], 8);
    g.paint(sw(&look::PAVEMENT), Surface::Metal, 0.35);
    let mut y = 0.6;
    while y < d.top_m - 0.2 {
        g.lathe(to_bevy(p, y), &[(r + 0.02, 0.0), (r + 0.02, 0.06)], 8);
        y += 1.2;
    }
    g.cuboid(to_bevy(p, d.top_m - 0.15), Vec3::new(0.26, 0.3, 0.26), best.2);
    l.finish(mark, map, Some(height));
    (key, mark)
}

pub(crate) fn greenhouse(l: &mut Layers, o: &[MapVec2], height: f32) {
    let (cen, u, len, wid) = yard_axes(o);
    let s = sim::map::greenhouse_spec(len, wid, height);
    let (ridge, eave, door_hw, door_h) = (s.ridge, s.eave, s.door_hw, s.door_h);
    let yaw = u.y.atan2(u.x);
    let p2 = |s: f32, t: f32| MapVec2::new(cen.x + u.x * s - u.y * t, cen.y + u.y * s + u.x * t);
    let at = |s: f32, t: f32, y: f32| to_bevy(p2(s, t), y);
    let beam = |g: &mut Geo, a: Vec3, b: Vec3, r: f32| {
        let d = b - a;
        g.taper(a, d.normalize_or_zero(), d.length(), r, r, 4);
    };
    l.flat.paint(candy(98, 78, 58), Surface::Soil, 0.0);
    l.flat.polygon(o, 0.02);
    l.solid.paint(candy(128, 121, 106), Surface::Brick, 0.0);
    for side in [-1.0f32, 1.0] {
        l.solid.cuboid(at(0.0, side * wid * 0.5, 0.09), Vec3::new(len, 0.18, 0.08), yaw);
    }
    l.solid.cuboid(at(-len * 0.5, 0.0, 0.09), Vec3::new(0.08, 0.18, wid), yaw);
    let jamb_w = (wid * 0.5 - door_hw).max(0.08);
    for side in [-1.0f32, 1.0] {
        l.solid.cuboid(at(len * 0.5, side * (door_hw + jamb_w * 0.5), 0.09), Vec3::new(0.08, 0.18, jamb_w), yaw);
    }
    let g = &mut l.glass;
    g.colour(Color::srgba(0.66, 0.81, 0.77, 0.26));
    for side in [-1.0f32, 1.0] {
        let n = Vec3::new(-u.y * side, 0.0, -u.x * side);
        g.quad(at(-len * 0.5, side * wid * 0.5, 0.18), at(len * 0.5, side * wid * 0.5, 0.18), at(len * 0.5, side * wid * 0.5, eave), at(-len * 0.5, side * wid * 0.5, eave), n);
        let rn = Vec3::new(-u.y * side, 0.6, -u.x * side);
        g.quad(at(-len * 0.5, side * wid * 0.5, eave), at(len * 0.5, side * wid * 0.5, eave), at(len * 0.5, 0.0, ridge), at(-len * 0.5, 0.0, ridge), rn);
        g.tri(at(side * len * 0.5, -wid * 0.5, eave), at(side * len * 0.5, wid * 0.5, eave), at(side * len * 0.5, 0.0, ridge), Vec3::new(u.x * side, 0.0, -u.y * side));
        let jn = Vec3::new(u.x, 0.0, -u.y);
        g.quad(at(len * 0.5, side * door_hw, 0.18), at(len * 0.5, side * wid * 0.5, 0.18), at(len * 0.5, side * wid * 0.5, eave), at(len * 0.5, side * door_hw, eave), jn);
    }
    g.quad(at(-len * 0.5, -wid * 0.5, 0.18), at(-len * 0.5, wid * 0.5, 0.18), at(-len * 0.5, wid * 0.5, eave), at(-len * 0.5, -wid * 0.5, eave), Vec3::new(-u.x, 0.0, u.y));
    let g = &mut l.solid;
    g.paint(candy(188, 194, 187), Surface::Metal, 0.25);
    let bays = (len / 0.65).ceil().max(1.0) as i32;
    for k in 0..=bays {
        let s = len * (k as f32 / bays as f32 - 0.5);
        for side in [-1.0f32, 1.0] {
            beam(g, at(s, side * wid * 0.5, 0.18), at(s, side * wid * 0.5, eave), 0.022);
            beam(g, at(s, side * wid * 0.5, eave), at(s, 0.0, ridge), 0.022);
        }
    }
    beam(g, at(-len * 0.5, 0.0, ridge), at(len * 0.5, 0.0, ridge), 0.03);
    for side in [-1.0f32, 1.0] {
        for h in [0.2, eave * 0.5, eave] {
            beam(g, at(-len * 0.5, side * wid * 0.5, h), at(len * 0.5, side * wid * 0.5, h), 0.024);
        }
        beam(g, at(len * 0.5, side * door_hw, 0.02), at(len * 0.5, side * door_hw, eave), 0.028);
        beam(g, at(side * len * 0.5, -wid * 0.5, eave), at(side * len * 0.5, wid * 0.5, eave), 0.025);
    }
    beam(g, at(len * 0.5, -door_hw, door_h), at(len * 0.5, door_hw, door_h), 0.028);
    if s.has_bench {
        let leg_h = s.bench_top - s.bench_thick;
        g.paint(candy(162, 118, 76), Surface::Timber, 0.9);
        g.cuboid(at(0.0, s.bench_t, s.bench_top - s.bench_thick * 0.5), Vec3::new(s.bench_len, s.bench_thick, s.bench_wid), yaw);
        for sx in [-0.38f32, 0.38] {
            g.cuboid(at(sx * s.bench_len, s.bench_t, leg_h * 0.5), Vec3::new(0.06, leg_h, 0.06), yaw);
        }
        for k in 0..3 {
            let x = (k as f32 - 1.0) * (s.bench_len * 0.28);
            flora::plant::clump(&mut l.leaf, flora::plant::Plant::Herb, at(x, s.bench_t, s.bench_top + 0.02), 0.26, 2, k as u32 + 11);
        }
    }
}

fn yard_object(l: &mut Layers, pools: &mut Geo, y: &sim::map::YardObject, i: u32, map: &MapData, cen: MapVec2) {
    use sim::map::YardKind;
    let o = &y.outline;
    let seed = vary(cen.x, cen.y, i);
    let soil = mix(tone(&look::FENCE_WOOD, 0.55), ink(), 0.25);
    match y.kind {
        YardKind::Pool if y.height_m > 0.5 => {
            l.solid.paint(candy(96, 132, 158), Surface::Metal, 0.0);
            l.solid.walls(o, 0.0, y.height_m);
            l.solid.paint(candy(222, 224, 222), Surface::Plastic, 0.4);
            for i in 0..o.len() {
                let (a, b) = (o[i], o[(i + 1) % o.len()]);
                let (n, yaw) = (((b.x - a.x).hypot(b.y - a.y) / 1.0).ceil() as i32, (b.y - a.y).atan2(b.x - a.x));
                l.solid.cuboid(to_bevy(lerp2(a, b, 0.5), y.height_m), Vec3::new((b.x - a.x).hypot(b.y - a.y) + 0.16, 0.04, 0.16), yaw);
                for j in 0..n { l.solid.cuboid(to_bevy(lerp2(a, b, j as f32 / n as f32), y.height_m * 0.5), Vec3::new(0.09, y.height_m, 0.09), yaw); }
            }
            let (a, b) = (o[0], o[1]);
            yard::over_ladder(&mut Kit::new(&mut l.solid, to_bevy(lerp2(a, b, 0.5), 0.0), (b.y - a.y).atan2(b.x - a.x) + if signed_area(o) < 0.0 { std::f32::consts::PI } else { 0.0 }), y.height_m);
            l.water.colour(y.colour.map(rgb3).unwrap_or(candy(70, 150, 170)));
            l.water.polygon(&outset(o, -0.04), y.height_m - 0.1);
        }
        YardKind::Pool => {
            let top = y.height_m.max(0.08);
            let outer = outset(o, POOL_RIM);
            l.solid.paint(sw(&look::PAVEMENT), Surface::Tiles, 0.0);
            l.solid.walls(&outer, 0.0, top);
            l.solid.walls(o, 0.0, top);
            for i in 0..o.len() {
                let j = (i + 1) % o.len();
                l.solid.quad(to_bevy(outer[i], top), to_bevy(outer[j], top), to_bevy(o[j], top), to_bevy(o[i], top), Vec3::Y);
            }
            l.flat.paint(sw(&look::PAVEMENT), Surface::Flags, 0.0);
            l.flat.polygon(&outset(o, POOL_APRON), PATCH_Y);
            l.water.colour(y.colour.map(rgb3).unwrap_or_else(paint::water));
            l.water.polygon(o, POND_Y);
            let (center, u, len, wid) = yard_axes(o);
            if len > 3.0 && wid > 2.0 {
                let edge = MapVec2::new(center.x - u.y * wid * 0.5, center.y + u.x * wid * 0.5);
                yard::ladder(&mut Kit::new(&mut l.solid, to_bevy(edge, top), u.y.atan2(u.x)), Vec3::ZERO, std::f32::consts::PI);
            }
        }
        YardKind::HotTub => {
            let r = (signed_area(o).abs() / std::f32::consts::PI).sqrt();
            yard::tub(&mut Kit::new(&mut l.solid, to_bevy(cen, 0.0), 0.0), r, y.height_m);
            l.water.colour(y.colour.map(rgb3).unwrap_or_else(paint::water));
            l.water.polygon(&(0..28).map(|k| { let a = k as f32 / 28.0 * std::f32::consts::TAU; MapVec2::new(cen.x + a.cos() * r * 0.83, cen.y + a.sin() * r * 0.83) }).collect::<Vec<_>>(), y.height_m - 0.12);
        }
        YardKind::Patio | YardKind::Driveway => {}
        YardKind::Deck => {
            let (center, u, len, wid) = yard_axes(o);
            let tone = y.colour.map(rgb3).unwrap_or(tone(&look::FENCE_WOOD, 0.95));
            let yaw = u.y.atan2(u.x);
            if sim::map::is_rectangle(o) {
                props::deck_frame(&mut Kit::new(&mut l.solid, to_bevy(center, 0.0), yaw), len, wid, y.height_m, tone);
            } else {
                l.solid.paint(shade(tone, 0.6), Surface::Boards, 0.6).polygon(o, y.height_m - 0.036);
                l.solid.paint(shade(tone, 0.8), Surface::Timber, 0.9).walls(o, (y.height_m - 0.2).max(0.0), y.height_m - 0.04);
                let (planks, v) = ((len / 0.15).round().max(1.0) as i32, MapVec2::new(-u.y, u.x));
                for k in 0..planks {
                    let p = MapVec2::new(center.x + u.x * len * ((k as f32 + 0.5) / planks as f32 - 0.5), center.y + u.y * len * ((k as f32 + 0.5) / planks as f32 - 0.5));
                    let mut ts: Vec<f32> = (0..o.len()).filter_map(|i| {
                        let (a, b) = (o[i], o[(i + 1) % o.len()]);
                        let (sa, sb) = ((a.x - p.x) * u.x + (a.y - p.y) * u.y, (b.x - p.x) * u.x + (b.y - p.y) * u.y);
                        ((sa <= 0.0) != (sb <= 0.0)).then(|| { let q = lerp2(a, b, sa / (sa - sb)); (q.x - p.x) * v.x + (q.y - p.y) * v.y })
                    }).collect();
                    ts.sort_by(f32::total_cmp);
                    for seg in ts.chunks_exact(2).filter(|s| s[1] - s[0] >= 0.05) {
                        let mid = MapVec2::new(p.x + v.x * (seg[0] + seg[1]) * 0.5, p.y + v.y * (seg[0] + seg[1]) * 0.5);
                        l.solid.paint(shade(tone, 0.85 + 0.2 * unit(vary(mid.x, mid.y, seed))), Surface::Timber, 0.1)
                            .cuboid(to_bevy(mid, y.height_m - 0.017), Vec3::new(len / planks as f32 - 0.008, 0.034, seg[1] - seg[0]), yaw);
                    }
                }
                for (s, t) in [-0.48f32, 0.0, 0.48].into_iter().flat_map(|s| [-0.47f32, 0.47].into_iter().map(move |t| (s, t))) {
                    let p = MapVec2::new(center.x + u.x * s * len - u.y * t * wid, center.y + u.y * s * len + u.x * t * wid);
                    if point_in_polygon(p, o) { l.solid.cuboid(to_bevy(p, (y.height_m - 0.14).max(0.06) * 0.5), Vec3::new(0.1, (y.height_m - 0.14).max(0.06), 0.1), yaw); }
                }
            }
            let far = MapVec2::new(center.x - u.y * (wid * 0.5 + 0.16), center.y + u.x * (wid * 0.5 + 0.16));
            if y.height_m > 0.25 && !map.is_blocked(far) {
                l.solid.paint(shade(tone, 0.8), Surface::Timber, 0.9).cuboid(to_bevy(far, y.height_m * 0.25), Vec3::new(1.4, y.height_m * 0.5, 0.32), yaw);
            }
        }
        YardKind::Steps => {
            if o.len() != 4 { return; }
            let n = y.step_count();
            let base = map.step_base(y);
            l.solid.paint(y.colour.map(rgb3).unwrap_or(tone(&look::CONCRETE, 1.1)), Surface::Concrete, 0.0);
            for k in 0..n {
                let (a, b) = (k as f32 / n as f32, (k + 1) as f32 / n as f32);
                let tread = [lerp2(o[0], o[3], a), lerp2(o[1], o[2], a), lerp2(o[1], o[2], b), lerp2(o[0], o[3], b)];
                l.solid.prism(&tread, base, base + y.height_m * (k + 1) as f32 / n as f32);
            }
        }
        YardKind::RaisedBed | YardKind::GardenBed => {
            let top = if y.kind == YardKind::RaisedBed { y.height_m } else { GRASS_TOP };
            if y.kind == YardKind::RaisedBed {
                l.solid.paint(tone(&look::FENCE_WOOD, 0.85), Surface::Timber, 0.9);
                let inner = outset(o, -0.06);
                l.solid.walls(&outset(o, -0.012), 0.0, top);
                let rows = (top / 0.13).round().max(1.0);
                for i in 0..o.len() {
                    let (a, b) = (o[i], o[(i + 1) % o.len()]);
                    for r in 0..rows as i32 {
                        l.solid.paint(tone(&look::FENCE_WOOD, 0.78 + 0.1 * (vary(a.x + r as f32, a.y, seed) % 10) as f32 / 10.0), Surface::Timber, 0.9);
                        l.solid.cuboid(to_bevy(lerp2(a, b, 0.5), top * (r as f32 + 0.5) / rows), Vec3::new((b.x - a.x).hypot(b.y - a.y) + 0.03, top / rows - 0.01, 0.035), (b.y - a.y).atan2(b.x - a.x));
                    }
                }
                for i in 0..o.len() {
                    let j = (i + 1) % o.len();
                    l.solid.quad(to_bevy(o[i], top), to_bevy(o[j], top), to_bevy(inner[j], top), to_bevy(inner[i], top), Vec3::Y);
                    let face = Vec3::new(inner[j].y - inner[i].y, 0.0, inner[j].x - inner[i].x) * -signed_area(o).signum();
                    l.solid.quad(to_bevy(inner[i], top), to_bevy(inner[j], top), to_bevy(inner[j], top - 0.1), to_bevy(inner[i], top - 0.1), face);
                }
            }
            if y.kind == YardKind::RaisedBed {
                l.flat.paint(soil, Surface::Soil, 0.0);
                l.flat.polygon(o, top - 0.03);
            }
            let (center, u, len, wid) = yard_axes(o);
            let (cols, rows) = ((len / 0.34).floor().clamp(1.0, 24.0) as u32, (wid / 0.34).floor().clamp(1.0, 24.0) as u32);
            let growth = 0.4 + foliage().0 * 0.6;
            for x in 0..cols {
                for z in 0..rows {
                    let h = vary(center.x + x as f32, center.y + z as f32, seed);
                    let (s, t) = (len * ((x as f32 + 0.3 + 0.4 * unit(h)) / cols as f32 - 0.5), wid * ((z as f32 + 0.3 + 0.4 * unit(h >> 5)) / rows as f32 - 0.5));
                    let p = MapVec2::new(center.x + u.x * s - u.y * t, center.y + u.y * s + u.x * t);
                    if !point_in_polygon(p, o) {
                        continue;
                    }
                    let patch = vary((x / 3) as f32, (z / 3) as f32, seed);
                    flora::plant::bed(&mut l.leaf, to_bevy(p, top), z.min(rows - 1 - z).min(x).min(cols - 1 - x) as f32 / rows.min(cols).max(2) as f32, patch, h, growth, y.kind == YardKind::RaisedBed);
                }
            }
        }
        YardKind::Shrub => {
            let front_squeezed = map.buildings.iter().any(|b| {
                !matches!(b.kind, BuildingKind::Shed | BuildingKind::Garage | BuildingKind::Greenhouse)
                    && sim::map::dist_to_boundary(&b.footprint, cen) < 2.5
                    && map.roads.iter().any(|w| {
                        let setback = b.footprint.iter().map(|p| dist_to_way(*p, w)).fold(f32::MAX, f32::min) - w.outer_half();
                        setback < 2.5 && dist_to_way(cen, w) - w.outer_half() < 2.8
                    })
            });
            if front_squeezed {
                return;
            }
            let r = (signed_area(o).abs() / std::f32::consts::PI).sqrt().max(0.2);
            let h = y.height_m.max(0.3);
            let slim = h > r * 2.6;
            use TreeLook as T;
            let arid = flora::tree::home(map).arid();
            let look = match (slim, arid) {
                (true, true) if h > 1.8 => T::Saguaro,
                (true, _) => T::Juniper,
                (_, true) => [T::Agave, T::Bush, T::Agave, T::Rosebush][(seed >> 5) as usize % 4],
                _ => [T::Bush, T::Boxwood, T::Laurel, T::Flowering, T::Rosebush, T::Hydrangea, T::Boxwood, T::Bush][(seed >> 5) as usize % 8],
            };
            let bare = matches!(look, T::Bush | T::Rosebush | T::Hydrangea);
            let key = Key::new(look, h, r, if bare { (foliage().0.max(0.5), foliage().1 * 0.5) } else { (1.0, 0.0) }, seed >> 8);
            let (tall, rad) = key.dims();
            l.stands.push(Stand { key, at: to_bevy(cen, 0.0), yaw: unit(seed >> 3) * 6.28, scale: Vec3::new(r / rad, h / tall, r / rad), foot: Vec2::ZERO, far: false });
        }
        YardKind::Trampoline => yard::trampoline(&mut Kit::new(&mut l.solid, to_bevy(cen, 0.0), 0.0), (signed_area(o).abs() / std::f32::consts::PI).sqrt(), 0.9),
        YardKind::Bay => {
            let near = |p: MapVec2| map.buildings.iter().map(|b| sim::map::dist_to_boundary(&b.footprint, p)).fold(f32::MAX, f32::min);
            let wall = (0..o.len()).min_by(|&i, &j| near(lerp2(o[i], o[(i + 1) % o.len()], 0.5)).total_cmp(&near(lerp2(o[j], o[(j + 1) % o.len()], 0.5)))).unwrap_or(0);
            let shape: Vec<MapVec2> = (1..=o.len()).map(|k| o[(wall + k) % o.len()]).collect();
            let paint = pick(&[candy(244, 238, 226), candy(236, 230, 214), candy(250, 248, 242)], seed);
            let host = map.buildings.iter().enumerate().min_by(|(_, a), (_, b)| sim::map::dist_to_boundary(&a.footprint, o[0]).total_cmp(&sim::map::dist_to_boundary(&b.footprint, o[0])));
            let paint = host.filter(|(_, b)| b.wall == WallKind::Brick).map_or(paint, |(bi, b)| building_paint(b, bi).0);
            buildings::bay_window(l, pools, &shape, y.height_m, if y.height_m > 4.5 { 2 } else { 1 }, paint, candy(98, 102, 114), candy(240, 240, 236), seed);
        }
        YardKind::Woodpile => {
            let (cen, u, len, wid) = yard_axes(o);
            yard::woodpile(&mut Kit::new(&mut l.solid, to_bevy(cen, 0.0), u.y.atan2(u.x)), len, wid, y.height_m, seed);
        }
        YardKind::Greenhouse => greenhouse(l, o, y.height_m),
        YardKind::Canopy => {
            let (_, u, len, wid) = yard_axes(o);
            let yaw = u.y.atan2(u.x);
            let top = y.height_m.max(2.4);
            let timber = y.surface == Some(sim::map::StreetSurface::Wood);
            let (col_c, col_s, col_v) = if timber { (candy(126, 94, 62), Surface::Timber, 0.1) } else { (candy(132, 138, 142), Surface::Galvanised, 0.0) };
            let (hx, hz) = ((0.5 * len - 0.25).max(0.1), (0.5 * wid - 0.25).max(0.1));
            let nx = ((len / 5.5).ceil() as usize).clamp(1, 5);
            let nz = ((wid / 5.5).ceil() as usize).clamp(1, 3);
            for ix in 0..=nx {
                for iz in 0..=nz {
                    if ix > 0 && ix < nx && iz > 0 && iz < nz {
                        continue;
                    }
                    let x = -hx + 2.0 * hx * ix as f32 / nx as f32;
                    let z = -hz + 2.0 * hz * iz as f32 / nz as f32;
                    let p = MapVec2::new(cen.x + u.x * x - u.y * z, cen.y + u.y * x + u.x * z);
                    l.solid.paint(col_c, col_s, col_v);
                    l.solid.taper(to_bevy(p, -0.6), Vec3::Y, top + 0.44, 0.075, 0.075, 8);
                    l.solid.paint(candy(96, 100, 104), Surface::Concrete, 0.0);
                    l.solid.cuboid(to_bevy(p, 0.04), Vec3::new(0.24, 0.08, 0.24), yaw);
                }
            }
            let roof_col = y.colour.map(rgb3).unwrap_or_else(|| candy(144, 148, 152));
            l.solid.paint(shade(roof_col, 0.72), Surface::Metal, 0.2);
            l.solid.prism(&outset(o, 0.04), top - 0.22, top - 0.1);
            l.solid.paint(roof_col, Surface::Metal, 0.3);
            l.solid.prism(o, top - 0.12, top);
        }
        YardKind::Pond => {
            let rim = outset(o, 0.24);
            let mut k = Kit::new(&mut l.solid, Vec3::ZERO, 0.0);
            k.paint(candy(122, 118, 110), Surface::Concrete, 0.0);
            for j in 0..rim.len() {
                let p = rim[j];
                let q = rim[(j + 1) % rim.len()];
                k.ball(to_bevy(lerp2(p, q, 0.5), 0.07), Vec3::new(0.24, 0.12, 0.22));
            }
            l.water.colour(candy(44, 102, 112));
            l.water.polygon(o, 0.04);
        }
        YardKind::Puddle => {
            l.water.colour(candy(68, 112, 134));
            l.water.polygon(o, 0.015);
        }
        YardKind::Pergola => {
            let (_, u, len, wid) = yard_axes(o);
            yard::pergola(&mut Kit::new(&mut l.solid, to_bevy(cen, 0.0), u.y.atan2(u.x)), len, wid, y.height_m);
        }
        YardKind::Trellis => {
            let (_, u, len, wid) = yard_axes(o);
            yard::trellis(&mut Kit::new(&mut l.solid, to_bevy(cen, 0.0), u.y.atan2(u.x)), len, wid, y.height_m);
        }
        YardKind::Balcony => {}
        YardKind::FireEscape => {
            let (_, u, len, wid) = yard_axes(o);
            let pu = sim::map::outward_u(map, cen, u);
            yard::fire_escape(&mut Kit::new(&mut l.solid, to_bevy(cen, 0.0), pu.y.atan2(pu.x)), len, wid, y.height_m);
        }
        YardKind::ExteriorStairs => {
            let (_, u, len, wid) = yard_axes(o);
            yard::exterior_stairs(&mut Kit::new(&mut l.solid, to_bevy(cen, 0.0), u.y.atan2(u.x)), len, wid, y.height_m);
        }
        YardKind::LoadingDock => {
            let (_, u, len, wid) = yard_axes(o);
            let pu = sim::map::outward_u(map, cen, u);
            yard::loading_dock(&mut Kit::new(&mut l.solid, to_bevy(cen, 0.0), pu.y.atan2(pu.x)), len, wid, y.height_m);
        }
        YardKind::Bramble => {
            let r = (signed_area(o).abs() / std::f32::consts::PI).sqrt().max(0.45);
            let h = y.height_m.max(0.65);
            let key = Key::new(TreeLook::Bush, h, r, (0.85, 0.15), seed >> 7);
            let (tall, rad) = key.dims();
            l.stands.push(Stand { key, at: to_bevy(cen, 0.0), yaw: unit(seed >> 2) * 6.28, scale: Vec3::new(r / rad, h / tall, r / rad), foot: Vec2::ZERO, far: false });
        }
        YardKind::PlaySet | YardKind::Car | YardKind::Porch => {
            let (_, u, len, wid) = yard_axes(o);
            let yaw = u.y.atan2(u.x);
            match y.kind {
                YardKind::Car => {
                    let f = car_front(map, cen, u);
                    l.cars.push(crate::car::Parked::new(map, cen, f, len, wid, seed));
                }
                YardKind::PlaySet => yard::swings(&mut Kit::new(&mut l.solid, to_bevy(cen, 0.0), yaw), len, wid, y.height_m),
                _ => {
                    let pu = sim::map::outward_u(map, cen, u);
                    let door = sim::map::porch_door(map, cen, pu, len);
                    yard::porch(&mut Kit::new(&mut l.solid, to_bevy(cen, 0.0), pu.y.atan2(pu.x)), &yard::Porch { len, wid, deck: y.height_m, top: y.height_m + sim::map::PORCH_HEAD, door, trim: candy(232, 230, 222), roof: (candy(122, 120, 116), Surface::Shingle, 0.0) });
                }
            }
        }
    }
}


pub(crate) fn foliage() -> (f32, f32) {
    let s = crate::season::now();
    (s.leaves, s.autumn)
}

#[allow(clippy::too_many_arguments)]
fn tree(l: &mut Layers, pos: MapVec2, h: f32, trunk: f32, crown: f32, low: f32, look: TreeLook, leaves: (f32, f32)) {
    let seed = vary(pos.x, pos.y, 5);
    let at = |y: f32| to_bevy(pos, y);
    let canopy = sim::motion::world::CANOPY_FRACTION * h;
    let spire = look.spire();
    let crown = if spire { crown } else { crown.max(h * 0.28) }.clamp(0.15, 30.0);
    let low = low.min(canopy - h * 0.03).max(h * 0.08);
    let tr = sim::map::tree_stem(h, trunk);
    if look.palm() {
        let key = Key::new(look, crown * 1.6, crown, (1.0, 0.0), seed);
        l.stands.push(Stand { key, at: at(canopy), yaw: unit(seed >> 4) * 6.28, scale: Vec3::splat(crown / key.dims().1), foot: Vec2::new(tr, canopy), far: false });
        return;
    }
    let bottom = match look {
        TreeLook::Willow | TreeLook::Birch => low.max(h * 0.18),
        TreeLook::Fir | TreeLook::Redwood if h > 6.0 => low.max(1.2 + crown * 0.25),
        _ if spire => low,
        _ => {
            let floor = low.min((h - crown * 1.05).max(1.4)).max(h * 0.16);
            let depth = (crown * 2.1).clamp(h * 0.48, h * 0.8).max((crown * 1.2).min((h - floor) * 0.95));
            floor.max(h - depth).min(h - 0.5)
        }
    };
    let fork = if spire { bottom } else { (bottom - (h - bottom) * 0.16).max(h * 0.08) };
    let key = Key::new(look, h - fork, crown, leaves, seed);
    let (tall, rad) = key.dims();
    l.stands.push(Stand { key, at: at(fork), yaw: unit(seed >> 4) * 6.28, scale: Vec3::new(crown / rad, (h - fork) / tall, crown / rad), foot: Vec2::new(tr, fork), far: false });
}

fn street_sign(l: &mut Layers, map: &MapData, pos: MapVec2) {
    let plates = sign_plates(map, pos);
    let (bg, fg) = ([30, 58, 138], [250, 250, 246]);
    l.solid.paint(candy(162, 166, 170), Surface::Galvanised, 0.0).lathe(to_bevy(pos, 0.0), &[(0.042, 0.0), (0.042, 3.05)], 8);
    let mut lamps = Vec::new();
    let mut marks = props::Marks { glow: &mut l.glow, water: &mut l.water, glass: &mut l.glass, leaf: &mut l.leaf, lamps: &mut lamps, signs: &mut l.signs };
    for (i, sim::map::SignPlate { at, along: d, text, w }) in plates.into_iter().enumerate() {
        let (y, h) = (2.92 - 0.24 * i as f32, 0.23);
        crate::fixtures::street_plate(&mut Kit::new(&mut l.solid, to_bevy(at, 0.0), d.y.atan2(d.x)), &mut marks, Vec3::Y * y, w, h, bg, fg, &text, false, true, false);
    }
}

fn prop(l: &mut Layers, kind: PropKind, pos: MapVec2, facing: Option<MapVec2>, lamps: &mut Vec<Vec3>, map: &MapData, detail: Option<&sim::map::FixtureDetail>) {
    use area::FixtureKind as F;
    let axial = matches!(kind, PropKind::UtilityPole | PropKind::Fixture(F::UtilityPole | F::TrafficCalming));
    let facing = facing.or_else(|| axial.then(|| map.nearest_road_segment(pos).map(|(_, _, _, dir)| dir)).flatten());
    let yaw = facing.map_or_else(|| prop_yaw(pos), |f| f.x.atan2(-f.y));
    let median = map.roads.iter().filter(|w| { let d = dist_to_way(pos, w); d > w.width * 0.5 && d < w.width * 0.5 + 3.0 }).count() >= 2;
    let mut marks = props::Marks { glow: &mut l.glow, water: &mut l.water, glass: &mut l.glass, leaf: &mut l.leaf, lamps, signs: &mut l.signs };
    props::prop(&mut Kit::new(&mut l.solid, to_bevy(pos, 0.0), yaw), &mut marks, kind, &props::Street { map, detail, pos, median, seed: vary(pos.x, pos.y, 5) });
}

pub fn build(map: &MapData) -> StaticWorld {
    build_inner(map, None)
}

pub fn build_observed(map: &MapData, seen: &mut dyn FnMut(Owner, Drawn)) -> StaticWorld {
    build_inner(map, Some(seen))
}

fn build_inner(map: &MapData, mut seen: Option<&mut dyn FnMut(Owner, Drawn)>) -> StaticWorld {
    let indexed;
    let map = if map.index_ready() {
        map
    } else {
        let mut m = map.clone();
        m.build_index();
        indexed = m;
        &indexed
    };
    crate::surface::set_site(map);
    let site_w = crate::surface::site_weather();
    let has_terrain = map.terrain.is_some();
    let empty_marks = BTreeMap::new();
    let empty_layer = Layers::default();
    let mut chunks = Chunks(BTreeMap::new());
    let mut ground = Geo::default();
    let mut lamps = Vec::new();
    let mut pools = Geo::default();
    let mut glazed = BTreeSet::new();

    let mut stands = Vec::new();
    crate::ground::build(&mut chunks, &mut ground, &mut stands, map);
    ground.stamp_road_wear(map);
    for l in chunks.0.values_mut() {
        l.flat.stamp_road_wear(map);
    }
    if let Some(obs) = seen.as_deref_mut() {
        obs(Owner::Ways, Drawn(DrawnRef::Chunks(&chunks, &empty_marks)));
    }
    let marks = seen.is_some().then(|| chunks.mark());
    crate::ground::bridges(&mut chunks, map);
    if let (Some(obs), Some(marks)) = (seen.as_deref_mut(), marks.as_ref()) {
        obs(Owner::Bridges, Drawn(DrawnRef::Chunks(&chunks, marks)));
    }
    let marks = seen.is_some().then(|| chunks.mark());
    crate::drainage::build(&mut chunks, map);
    if let (Some(obs), Some(marks)) = (seen.as_deref_mut(), marks.as_ref()) {
        obs(Owner::Drains, Drawn(DrawnRef::Chunks(&chunks, marks)));
    }
    for (i, y) in map.yard_objects.iter().enumerate() {
        if y.outline.len() < 3 {
            if let Some(obs) = seen.as_deref_mut() {
                obs(Owner::Yard(i), Drawn(DrawnRef::Layer(&empty_layer, LayerMark::default())));
            }
            continue;
        }
        let cen = centroid(&y.outline);
        let l = chunks.at(cen);
        let mark = l.mark();
        yard_object(l, &mut pools, y, i as u32, map, cen);
        if !matches!(y.kind, YardKind::Steps | YardKind::Balcony) && has_terrain {
            let host_base = matches!(y.kind, YardKind::FireEscape | YardKind::ExteriorStairs | YardKind::LoadingDock | YardKind::Porch).then(|| {
                map.buildings.iter().filter(|b| sim::map::dist_to_boundary(&b.footprint, cen) < 4.5).min_by(|a, b| sim::map::dist_to_boundary(&a.footprint, cen).total_cmp(&sim::map::dist_to_boundary(&b.footprint, cen))).map(|b| b.base_m)
            }).flatten();
            let height = host_base.or_else(|| (!matches!(y.kind, YardKind::Patio | YardKind::Driveway | YardKind::GardenBed)).then(|| map.yard_base(&y.outline)));
            l.finish(mark, map, height);
        }
        if let Some(obs) = seen.as_deref_mut() {
            obs(Owner::Yard(i), Drawn(DrawnRef::Layer(l, mark)));
        }
    }
    for (i, t) in map.things.iter().enumerate() {
        let plant = if t.growing == sim::humans::Growing::Nothing { 0.0 } else { 1.0 };
        let (mesh, leaf) = crate::furnishings::mesh(t, t.seeds, plant, false);
        let pose = crate::furnishings::transform(t, map, false);
        let l = chunks.at(t.pos);
        let mark = seen.is_some().then(|| l.mark());
        l.solid.append_transformed(&mesh, &pose);
        l.leaf.append(&leaf, &pose);
        if let (Some(obs), Some(mark)) = (seen.as_deref_mut(), mark) {
            obs(Owner::Thing(i), Drawn(DrawnRef::Layer(l, mark)));
        }
    }
    let b_ids: Vec<usize> = (0..map.buildings.len()).collect();
    let built = sim::par::map(&b_ids, |&i| {
        let b = &map.buildings[i];
        let mut relative = b.clone();
        relative.base_m = 0.0;
        let cen = centroid(&b.footprint);
        let mut layers = Layers::default();
        let mut b_pools = Geo::default();
        let mut b_glazed = BTreeSet::new();
        buildings::building(&mut layers, &mut b_pools, &mut b_glazed, &relative, i, map);
        let age = b.year.map_or(site_w.z, |y| ((2020.0 - y as f32) / 90.0).clamp(0.0, 1.0));
        layers.solid.bake_eave_ao(0, b.height, site_w.x, site_w.w, age);
        if has_terrain {
            layers.translate(b.base_m);
        }
        b_pools.translate_from(0, b.base_m);
        (chunk_key(cen), layers, b_pools, b_glazed)
    });
    let mut bld_grouped: BTreeMap<(i32, i32), Vec<Layers>> = BTreeMap::new();
    for (i, (key, layers, b_pools, b_glazed)) in built.into_iter().enumerate() {
        if let Some(obs) = seen.as_deref_mut() {
            obs(Owner::Building(i), Drawn(DrawnRef::Layer(&layers, LayerMark::default())));
        }
        bld_grouped.entry(key).or_default().push(layers);
        glazed.extend(b_glazed);
        pools.append(&b_pools);
    }
    chunks.merge_grouped(bld_grouped);
    let mut fence_opens: Vec<Vec<&Opening>> = vec![Vec::new(); map.fences.len()];
    for o in &map.openings {
        if let Some(slot) = fence_opens.get_mut(o.fence as usize) {
            slot.push(o);
        }
    }
    let f_ids: Vec<usize> = (0..map.fences.len()).collect();
    let built_fences = sim::par::map(&f_ids, |&fi| {
        let mut fc = Chunks(BTreeMap::new());
        let mut fp = Geo::default();
        fence(&mut fc, &mut fp, map, fi, &fence_opens[fi]);
        fc.finish(&empty_marks, map, None);
        fp.drape_from(0, map);
        (fc, fp)
    });
    let mut fence_grouped: BTreeMap<(i32, i32), Vec<Layers>> = BTreeMap::new();
    for (fi, (fc, fp)) in built_fences.into_iter().enumerate() {
        if let Some(obs) = seen.as_deref_mut() {
            obs(Owner::Fence(fi), Drawn(DrawnRef::Chunks(&fc, &empty_marks)));
        }
        for (k, l) in fc.0 {
            fence_grouped.entry(k).or_default().push(l);
        }
        pools.append(&fp);
    }
    chunks.merge_grouped(fence_grouped);
    for (i, d) in map.drainpipes.iter().enumerate() {
        let height = map.buildings.get(d.building as usize).map_or_else(|| map.ground_height(d.pos), |b| b.base_m);
        let (key, mark) = drainpipe(&mut chunks, map, d, height);
        if let Some(obs) = seen.as_deref_mut() {
            obs(Owner::Pipe(i), Drawn(DrawnRef::Layer(&chunks.0[&key], mark)));
        }
    }
    let mut record: Vec<Option<&sim::map::Tree>> = vec![None; map.props.len()];
    for t in &map.trees {
        if let Some(r) = record.get_mut(t.prop as usize) {
            *r = Some(t);
        }
    }
    for (pi, p) in map.props.iter().enumerate() {
        if p.kind == PropKind::Hedge {
            if let Some(obs) = seen.as_deref_mut() {
                obs(Owner::Prop(pi), Drawn(DrawnRef::Layer(&empty_layer, LayerMark::default())));
            }
            continue;
        }
        let l = chunks.at(p.pos);
        let mark = l.mark();
        let lamp_start = lamps.len();
        if p.kind == PropKind::Tree {
            let (h, trunk, crown, low) = match record[pi] {
                Some(t) => (t.height_m, t.trunk_radius_m, t.crown_radius_m, t.lowest_branch_m),
                None => sim::motion::world::DEFAULT_TREE,
            };
            let look = flora::tree::tree_look(record[pi], flora::tree::home(map), vary(p.pos.x, p.pos.y, 5) >> 3);
            let leaves = if flora::tree::evergreen(record[pi], look) { (1.0, 0.0) } else { foliage() };
            tree(l, p.pos, h, trunk, crown, low, look, leaves);
        } else if p.kind == PropKind::StreetSign {
            street_sign(l, map, p.pos);
        } else {
            prop(l, p.kind, p.pos, map.facing_of(p.pos), &mut lamps, map, map.fixture_details.iter().find(|d| d.prop == pi as u32));
        }
        let base = map.ground_height(p.pos);
        l.finish(mark, map, Some(base));
        if let Some(obs) = seen.as_deref_mut() {
            obs(Owner::Prop(pi), Drawn(DrawnRef::Layer(l, mark)));
        }
        for lamp in &mut lamps[lamp_start..] { lamp.y += base; }
    }
    overhead_wires(&mut chunks, map);
    step_handrails(&mut chunks, map);
    let occ = crate::geom::SkyOccluders::new(map);
    ground.bake_sky_ao(&occ);
    for l in chunks.0.values_mut() {
        l.solid.bake_sky_ao(&occ);
        l.flat.bake_sky_ao(&occ);
    }
    for &bulb in &lamps {
        pool_disc(&mut pools, Vec3::new(bulb.x, 0.07 + map.ground_height(MapVec2::new(bulb.x, -bulb.z)), bulb.z), 7.5, (255, 168, 80), 0.55);
    }
    stands.extend(chunks.0.values_mut().flat_map(|l| std::mem::take(&mut l.stands)));
    let signs = chunks.0.values_mut().flat_map(|l| std::mem::take(&mut l.signs)).collect();
    let cars = chunks.0.values_mut().flat_map(|l| std::mem::take(&mut l.cars)).collect();
    StaticWorld { ground, chunks: chunks.0, lamps, pools, signs, glazed, stands, cars }
}
