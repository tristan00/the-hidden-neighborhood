
mod furniture;

use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use sim::map::{
    dist_seg, outset, point_in_polygon, roof_height, Building, Furniture, FurnitureKind, Interior, Level, LevelKind, MapData, Passage, PassageKind, Room, RoomKind, StashKind, Vec2 as MapVec2, Window, INNER_WALL_HALF_M, ROOF_THICK_M,
};

use crate::engine::look;
use crate::geom::{lerp2 as lerp, to_bevy, triangulate, wall_spans, Geo};
use crate::paint::{candy, ink, shade, sw, tone};
use crate::surface::{along, Surface, SurfaceMaterial, LAMPS};

#[derive(Resource, Default)]
pub struct IndoorShown {
    pub building: Option<usize>,
    pub asleep: Vec<usize>,
    lit: Option<(usize, u8, Vec<usize>, Option<usize>)>,
    entity: Option<Entity>,
    lights: Vec<Entity>,
    lamps: Vec<Lamp>,
    doors: Vec<Door>,
}

struct Lamp {
    level: usize,
    room: usize,
    at: Vec3,
    colour: Color,
    lumens: f32,
    range: f32,
    fixture: Option<bool>,
}

struct Door {
    rooms: [usize; 2],
    ends: Vec4,
    top: f32,
}

#[derive(Default)]
struct Build {
    g: Geo,
    glass: Geo,
    tags: Vec<(usize, [f32; 2])>,
    lamps: Vec<Lamp>,
    doors: Vec<Door>,
}

impl Build {
    fn within(&mut self, a: Option<usize>, b: Option<usize>) -> &mut Geo {
        let id = |r: Option<usize>| r.map_or(0.0, |r| r as f32 + 1.0);
        self.tags.push((self.g.mark(), [id(a), id(b.or(a))]));
        &mut self.g
    }

    fn mesh(self) -> Mesh {
        let mut rooms = vec![[0.0; 2]; self.g.mark()];
        for (k, &(from, ids)) in self.tags.iter().enumerate() {
            rooms[from..self.tags.get(k + 1).map_or(self.g.mark(), |t| t.0)].fill(ids);
        }
        self.g.into_mesh().with_inserted_attribute(Mesh::ATTRIBUTE_UV_1, rooms)
    }
}

type Rgb = (u8, u8, u8);
type Band = (f32, Color, Surface);

const PAINTS: [Rgb; 8] = [(238, 232, 220), (232, 222, 196), (208, 216, 198), (202, 214, 224), (216, 208, 198), (236, 224, 184), (230, 210, 202), (222, 222, 218)];
const FLOOR_WOODS: [Rgb; 3] = [(176, 132, 84), (146, 104, 68), (202, 170, 124)];
const CARPETS: [Rgb; 4] = [(196, 180, 156), (168, 166, 160), (150, 164, 180), (160, 172, 150)];
const FLOOR_TILES: [Rgb; 4] = [(190, 184, 172), (176, 112, 84), (110, 116, 122), (222, 214, 196)];
const BATH_TILES: [Rgb; 4] = [(232, 236, 236), (176, 204, 214), (188, 210, 190), (222, 206, 180)];
const CURTAINS: [Rgb; 5] = [(214, 200, 170), (150, 84, 70), (92, 116, 140), (120, 140, 108), (232, 228, 218)];
const DOORS: [Rgb; 4] = [(244, 242, 236), (244, 242, 236), (150, 108, 70), (112, 78, 52)];
const DAYLIGHT_LM: f32 = 120_000.0;
const LAMP_LM: f32 = 110_000.0;
const DOOR_TOP_M: f32 = 2.0;
const WELL: f32 = 0.85;

fn c3(c: Rgb) -> Color {
    candy(c.0, c.1, c.2)
}

pub fn inside_of(map: &MapData, p: MapVec2, z: f32) -> Option<(usize, usize)> {
    for it in &map.interiors {
        let b = &map.buildings[it.building as usize];
        if !point_in_polygon(p, &b.footprint) || z >= roof_height(b, p) - 0.02 {
            continue;
        }
        let li = it.level_at(b, p, z + 0.05).or_else(|| it.levels.iter().rposition(|l| l.floor_z <= z + 0.05)).unwrap_or(0);
        return Some((it.building as usize, li));
    }
    None
}

fn len(a: MapVec2, b: MapVec2) -> f32 {
    a.dist(b)
}

fn step(p: MapVec2, u: MapVec2, s: f32) -> MapVec2 {
    MapVec2::new(p.x + u.x * s, p.y + u.y * s)
}

fn unit(a: MapVec2, b: MapVec2) -> MapVec2 {
    let l = len(a, b).max(1e-6);
    MapVec2::new((b.x - a.x) / l, (b.y - a.y) / l)
}

fn left(u: MapVec2) -> MapVec2 {
    MapVec2::new(-u.y, u.x)
}

fn along_from(a: MapVec2, p: MapVec2, u: MapVec2) -> f32 {
    (p.x - a.x) * u.x + (p.y - a.y) * u.y
}

fn yaw(u: MapVec2) -> f32 {
    u.y.atan2(u.x)
}

fn cut(poly: &[MapVec2], a: MapVec2, b: MapVec2, s: f32) -> Vec<MapVec2> {
    let side = |p: MapVec2| s * ((b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x));
    let mut out = Vec::new();
    for j in 0..poly.len() {
        let (p, q) = (poly[j], poly[(j + 1) % poly.len()]);
        let (dp, dq) = (side(p), side(q));
        if (dp >= -1e-6) != (dq >= -1e-6) {
            out.push(lerp(p, q, dp / (dp - dq)));
        }
        if dq >= -1e-6 {
            out.push(q);
        }
    }
    out
}

fn turn(poly: &[MapVec2]) -> f32 {
    if sim::map::signed_area(poly) >= 0.0 { 1.0 } else { -1.0 }
}

pub fn clip_convex(subject: &[MapVec2], clip: &[MapVec2]) -> Vec<MapVec2> {
    (0..clip.len()).fold(subject.to_vec(), |out, i| cut(&out, clip[i], clip[(i + 1) % clip.len()], turn(clip)))
}

fn holed(poly: &[MapVec2], holes: &[Vec<MapVec2>]) -> Vec<Vec<MapVec2>> {
    holes.iter().fold(vec![poly.to_vec()], |parts, hole| {
        let mut out = Vec::new();
        for mut rest in parts {
            for i in 0..hole.len() {
                let (a, b) = (hole[i], hole[(i + 1) % hole.len()]);
                out.push(cut(&rest, a, b, -turn(hole)));
                rest = cut(&rest, a, b, turn(hole));
            }
        }
        out
    })
}

fn flat(g: &mut Geo, poly: &[MapVec2], y: f32, facing: Vec3) {
    for [a, b, c] in triangulate(poly) {
        g.tri(to_bevy(a, y), to_bevy(b, y), to_bevy(c, y), facing);
    }
}

fn centroid(p: &[MapVec2]) -> MapVec2 {
    let (mut area, mut x, mut y) = (0.0, 0.0, 0.0);
    for i in 0..p.len() {
        let (q, r) = (p[i], p[(i + 1) % p.len()]);
        let c = q.x * r.y - r.x * q.y;
        area += c;
        x += (q.x + r.x) * c;
        y += (q.y + r.y) * c;
    }
    MapVec2::new(x / (3.0 * area), y / (3.0 * area))
}

fn well(st: &Passage) -> Vec<MapVec2> {
    let (u, w, l) = (unit(st.a, st.b), st.half_width_m + 0.02, st.length() * WELL);
    [(-0.02, w), (l, w), (l, -w), (-0.02, -w)].map(|(s, t)| step(step(st.a, u, s), left(u), t)).to_vec()
}

fn face(g: &mut Geo, a: MapVec2, b: MapVec2, (lo, hi): (f32, f32), holes: &[[f32; 4]], bands: &[Band], n: MapVec2) {
    let (u, l) = (unit(a, b), len(a, b));
    let into = Vec3::new(n.x, 0.0, -n.y);
    wall_spans(0.0, l, lo, hi, holes, |s0, s1, y0, y1| {
        let mut from = lo;
        for &(top, c, surface) in bands {
            let (b0, b1) = (from.max(y0), (lo + top).min(y1));
            if s1 - s0 > 0.005 && b1 - b0 > 0.005 {
                g.paint(c, surface, 0.0);
                g.quad(to_bevy(step(a, u, s0), b0), to_bevy(step(a, u, s1), b0), to_bevy(step(a, u, s1), b1), to_bevy(step(a, u, s0), b1), into);
            }
            from = lo + top;
        }
    });
}

struct House<'a> {
    it: &'a Interior,
    bi: usize,
    inner: Vec<MapVec2>,
    grain: f32,
}

impl<'a> House<'a> {
    fn new(map: &MapData, it: &'a Interior, bi: usize) -> Self {
        let foot = &map.buildings[bi].footprint;
        let n = foot.len();
        let longest = (0..n).map(|i| (foot[i], foot[(i + 1) % n])).max_by(|p, q| len(p.0, p.1).total_cmp(&len(q.0, q.1))).unwrap_or((foot[0], foot[0]));
        House { it, bi, inner: outset(foot, -sim::map::OUTER_WALL_M), grain: along(longest.1.x - longest.0.x, longest.1.y - longest.0.y) }
    }

    fn near(&self, li: usize, p: MapVec2) -> Option<usize> {
        let far = |r: &Room| if point_in_polygon(p, &r.outline) { 0.0 } else { sim::map::dist_to_boundary(&r.outline, p) };
        let rooms = (0..self.it.rooms.len()).filter(|&i| self.it.rooms[i].level as usize == li);
        rooms.min_by(|&i, &j| far(&self.it.rooms[i]).total_cmp(&far(&self.it.rooms[j])))
    }

    fn flight(&self, st: &Passage) -> (Option<usize>, Option<usize>) {
        let level = |z: f32| self.it.levels.iter().position(|l| (l.floor_z - z).abs() < 0.05);
        (level(st.bottom_z).and_then(|li| self.near(li, st.a)), level(st.floor_at(1.0)).and_then(|li| self.near(li, st.b)))
    }

    fn roof(&self, g: &mut Geo, b: &Building, fz: f32) {
        let n = self.inner.len();
        let s = turn(&self.inner);
        let under = |p: MapVec2| to_bevy(p, (roof_height(b, p) - ROOF_THICK_M).max(fz));
        for i in 0..n {
            let (a, c) = (self.inner[i], self.inner[(i + 1) % n]);
            let u = unit(a, c);
            let inward = Vec3::new(-u.y * s, 0.0, -u.x * s);
            let pieces = len(a, c).ceil().max(1.0) as usize;
            for k in 0..pieces {
                let (p, q) = (lerp(a, c, k as f32 / pieces as f32), lerp(a, c, (k + 1) as f32 / pieces as f32));
                g.quad(to_bevy(p, fz), to_bevy(q, fz), under(q), under(p), inward);
            }
        }
        if let Some(r) = sim::map::pitched_roof(b) {
            for f in r.faces() {
                let clipped = clip_convex(&self.inner, &f);
                for [a, bq, c] in crate::geom::triangulate(&clipped) {
                    g.tri(under(a), under(bq), under(c), Vec3::NEG_Y);
                }
            }
        } else {
            for [a, bq, c] in crate::geom::triangulate(&self.inner) {
                g.tri(under(a), under(bq), under(c), Vec3::NEG_Y);
            }
        }
        let (lo, hi) = sim::map::bbox(&b.footprint);
        let along = (0..n).map(|i| (self.inner[i], self.inner[(i + 1) % n])).max_by(|p, q| len(p.0, p.1).total_cmp(&len(q.0, q.1))).map_or(MapVec2::new(1.0, 0.0), |e| unit(e.0, e.1));
        let reach = (hi.x - lo.x).hypot(hi.y - lo.y) * 0.5;
        let mid = lerp(lo, hi, 0.5);
        g.colour(tone(&look::FENCE_WOOD, 0.5));
        for (i, j) in (0..(reach * 2.0 / 0.8) as usize).flat_map(|i| (0..(reach * 2.0 / 0.5) as usize).map(move |j| (i, j))) {
            let at = |dj: usize| step(step(mid, along, i as f32 * 0.8 - reach), left(along), (j + dj) as f32 * 0.5 - reach);
            let (p, q) = (under(at(0)) - Vec3::Y * 0.07, under(at(1)) - Vec3::Y * 0.07);
            if point_in_polygon(at(0), &self.inner) && point_in_polygon(at(1), &self.inner) && p.y.min(q.y) > fz + 0.1 {
                g.taper(p, q - p, p.distance(q), 0.045, 0.045, 4);
            }
        }
    }

    fn pick(&self, salt: u32, n: usize) -> usize {
        sim::map::vary(self.bi as f32 * 1.7, salt as f32 * 2.3, 911 + salt) as usize % n
    }

    fn trim(&self) -> Color {
        c3(DOORS[0])
    }

    fn wood(&self) -> Color {
        c3(FLOOR_WOODS[self.pick(2, 3)])
    }

    fn gap(&self, li: usize, p: MapVec2) -> f32 {
        let d = sim::map::dist_to_boundary(&self.inner, p);
        let outer = if point_in_polygon(p, &self.inner) { d } else { -d };
        self.it.walls.iter().filter(|w| w.level as usize == li).map(|w| dist_seg(p, w.a, w.b) - INNER_WALL_HALF_M).fold(outer, f32::min)
    }

    fn edge(&self, p: MapVec2) -> (usize, MapVec2, MapVec2, MapVec2) {
        let n = self.inner.len();
        let d = |i: usize| dist_seg(p, self.inner[i], self.inner[(i + 1) % n]);
        let i = (0..n).min_by(|&i, &j| d(i).total_cmp(&d(j))).unwrap_or(0);
        let (a, c) = (self.inner[i], self.inner[(i + 1) % n]);
        let (u, s) = (unit(a, c), turn(&self.inner));
        (i, step(a, u, along_from(a, p, u).clamp(0.0, len(a, c))), u, MapVec2::new(-u.y * s, u.x * s))
    }

    fn room(&self, li: usize, p: MapVec2) -> Option<(usize, &Room)> {
        self.it.rooms.iter().enumerate().find(|(_, r)| r.level as usize == li && point_in_polygon(p, &r.outline))
    }

    fn breaks(&self, li: usize, a: MapVec2, b: MapVec2, reach: f32) -> Vec<f32> {
        let (u, l) = (unit(a, b), len(a, b));
        let ends = self.it.walls.iter().filter(|w| w.level as usize == li).flat_map(|w| [w.a, w.b]);
        let mut v: Vec<f32> = ends.filter(|&p| dist_seg(p, a, b) < reach).map(|p| along_from(a, p, u)).filter(|s| *s > 0.1 && *s < l - 0.1).chain([0.0, l]).collect();
        v.sort_by(f32::total_cmp);
        v
    }

    fn floor(&self, kind: RoomKind, ri: usize) -> (Color, Surface, f32) {
        match kind {
            RoomKind::Bedroom if self.pick(3, 3) > 0 => (c3(CARPETS[(self.pick(4, 4) + ri) % 4]), Surface::Carpet, 0.0),
            RoomKind::Living | RoomKind::Dining | RoomKind::Hall | RoomKind::Office | RoomKind::Storage | RoomKind::Bedroom => (self.wood(), Surface::Floorboards, self.grain),
            RoomKind::Kitchen | RoomKind::Utility => (c3(FLOOR_TILES[self.pick(5, 4)]), Surface::Tiles, self.grain),
            RoomKind::Bathroom => (c3(BATH_TILES[self.pick(6, 4)]), Surface::Ceramic, self.grain),
            RoomKind::Public => (candy(196, 190, 178), Surface::Tiles, self.grain),
            RoomKind::GarageBay | RoomKind::Basement | RoomKind::Back => (candy(150, 148, 144), Surface::Concrete, 0.0),
            RoomKind::Crawlspace => (candy(120, 96, 76), Surface::Soil, 0.0),
            RoomKind::Attic => (tone(&look::FENCE_WOOD, 0.75), Surface::Boards, 0.5),
        }
    }

    fn bands(&self, l: &Level, room: Option<(usize, &Room)>) -> Vec<Band> {
        let main = PAINTS[self.pick(1, 8)];
        let paint = |c: Rgb| vec![(0.09, self.trim(), Surface::Plain), (f32::INFINITY, c3(c), Surface::Plain)];
        match (l.kind, room.map(|(ri, r)| (ri, r.kind))) {
            (LevelKind::Storey, Some((_, RoomKind::Bathroom))) => {
                let tile = c3(BATH_TILES[(self.pick(6, 4) + 1) % 4]);
                vec![(0.15, shade(tile, 0.8), Surface::Ceramic), (1.2, tile, Surface::Ceramic), (f32::INFINITY, c3(PAINTS[0]), Surface::Plain)]
            }
            (LevelKind::Storey, Some((ri, RoomKind::Bedroom))) => paint(PAINTS[(self.pick(1, 8) + 1 + ri) % 8]),
            (LevelKind::Storey, Some((_, RoomKind::Kitchen | RoomKind::Utility))) => paint(PAINTS[self.pick(7, 3) * 5 % 8]),
            (LevelKind::Storey, Some((_, RoomKind::GarageBay | RoomKind::Back))) => vec![(f32::INFINITY, candy(206, 204, 198), Surface::Plain)],
            (LevelKind::Storey, _) => paint(main),
            _ => vec![(f32::INFINITY, candy(170, 168, 162), Surface::Concrete)],
        }
    }

    fn rug(&self, g: &mut Geo, li: usize, rect: &[MapVec2], y: f32, colours: (Color, Color)) {
        let Some((_, room)) = self.room(li, lerp(rect[0], rect[2], 0.5)) else { return };
        let part = clip_convex(&outset(&room.outline, -0.1), rect);
        g.paint(colours.0, Surface::Carpet, 0.0);
        flat(g, &part, y + 0.012, Vec3::Y);
        g.paint(colours.1, Surface::Carpet, 0.0);
        flat(g, &outset(&part, -0.1), y + 0.016, Vec3::Y);
    }

    #[allow(clippy::too_many_arguments)]
    fn window(&self, out: &mut Build, (q, u, n): (MapVec2, MapVec2, MapVec2), (half, depth, y0, y1): (f32, f32, f32, f32), ri: Option<usize>, floor: f32, open: Option<f32>) {
        let at = |s: f32, t: f32, y: f32| to_bevy(step(step(q, u, s), n, t), y);
        let (mid, tall, wide, yaw) = ((y0 + y1) * 0.5, y1 - y0, half * 2.0, yaw(u));
        let raised = open.map_or(0.0, |gap| gap.clamp(0.15, tall * 0.5 - 0.06));
        let g = &mut out.g;
        g.colour(self.trim());
        for s in [-1.0, 1.0] {
            g.cuboid(at(s * (half + 0.01), -depth * 0.5, mid), Vec3::new(0.02, tall, depth), yaw);
            g.cuboid(at(s * (half + 0.035), 0.01, mid), Vec3::new(0.07, tall + 0.14, 0.02), yaw);
        }
        g.cuboid(at(0.0, -depth * 0.5, y1 + 0.01), Vec3::new(wide + 0.04, 0.02, depth), yaw);
        g.cuboid(at(0.0, 0.01, y1 + 0.035), Vec3::new(wide + 0.14, 0.07, 0.02), yaw);
        g.cuboid(at(0.0, 0.03 - depth * 0.5, y0 - 0.02), Vec3::new(wide + 0.14, 0.04, depth + 0.06), yaw);
        g.cuboid(at(0.0, 0.03 - depth, (y0 + raised + y1) * 0.5), Vec3::new(0.035, tall - raised, 0.03), yaw);
        g.cuboid(at(0.0, 0.03 - depth, mid), Vec3::new(wide, 0.035, 0.03), yaw);
        if raised > 0.0 {
            g.cuboid(at(0.0, 0.07 - depth, mid + raised), Vec3::new(wide, 0.045, 0.035), yaw);
            g.cuboid(at(0.0, 0.07 - depth, y0 + raised), Vec3::new(wide, 0.06, 0.035), yaw);
            for s in [-1.0, 1.0] {
                g.cuboid(at(s * (half - 0.02), 0.07 - depth, y0 + raised + tall * 0.25), Vec3::new(0.04, tall * 0.5, 0.035), yaw);
            }
        }
        out.glass.colour(Color::srgba(0.78, 0.9, 0.97, 0.3));
        for (t, low, high) in [(0.03, mid, y1), (0.07, y0 + raised, mid + raised)] {
            out.glass.quad(at(-half, t - depth, low), at(half, t - depth, low), at(half, t - depth, high), at(-half, t - depth, high), Vec3::new(n.x, 0.0, -n.y));
        }
        match ri.map(|ri| (ri, self.it.rooms[ri].kind)) {
            Some((ri, RoomKind::Living | RoomKind::Dining | RoomKind::Bedroom | RoomKind::Office)) => {
                let (cloth, low) = (c3(CURTAINS[(self.pick(8, 5) + ri) % 5]), (y0 - 0.3).max(floor + 0.03));
                g.colour(candy(60, 54, 50));
                g.cuboid(at(0.0, 0.07, y1 + 0.16), Vec3::new(wide + 0.7, 0.025, 0.025), yaw);
                for (s, k) in [-1.0, 1.0].into_iter().flat_map(|s| (0..4).map(move |k| (s, k))) {
                    g.colour(shade(cloth, 1.0 - 0.1 * (k % 2) as f32));
                    g.cuboid(at(s * (half + 0.26 - k as f32 * 0.09), 0.055 + (k % 2) as f32 * 0.03, (low + y1 + 0.16) * 0.5), Vec3::new(0.1, y1 + 0.16 - low, 0.03), yaw);
                }
            }
            Some((_, RoomKind::Kitchen | RoomKind::Bathroom | RoomKind::Utility)) => {
                g.colour(c3(CURTAINS[4]));
                g.cuboid(at(0.0, -0.04, y1 - 0.14), Vec3::new(wide - 0.01, 0.28, 0.012), yaw);
            }
            _ => {}
        }
    }

    fn door(&self, g: &mut Geo, m: MapVec2, u: MapVec2, (half, thick): (f32, f32), (fz, top): (f32, f32), leaf: Option<(f32, MapVec2, MapVec2, Color)>) {
        let at = |s: f32, t: f32, y: f32| to_bevy(step(step(m, u, s), left(u), t), y);
        let yaw = yaw(u);
        g.colour(self.trim());
        for s in [-1.0, 1.0] {
            g.cuboid(at(s * (half + 0.03), 0.0, (fz + top + 0.06) * 0.5), Vec3::new(0.06, top + 0.06 - fz, thick + 0.04), yaw);
        }
        g.cuboid(at(0.0, 0.0, top + 0.03), Vec3::new(half * 2.0 + 0.12, 0.06, thick + 0.04), yaw);
        let Some((gap, m, u, colour)) = leaf else { return };
        let at = |s: f32, t: f32, y: f32| to_bevy(step(step(m, u, s), left(u), t), y);
        let (low, yaw) = (fz + gap, self::yaw(u));
        g.colour(colour);
        g.cuboid(at(0.0, 0.0, (low + top) * 0.5), Vec3::new(half * 2.0 - 0.01, top - low, 0.04), yaw);
        g.colour(shade(colour, 0.9));
        for (y, tall) in [(0.52, 0.72), (1.42, 0.88)] {
            g.cuboid(at(0.0, 0.0, fz + y), Vec3::new(half * 2.0 - 0.26, tall, 0.05), yaw);
        }
        g.colour(candy(196, 168, 96));
        for t in [-0.045, 0.045] {
            g.blob(at(half - 0.09, t, fz + 1.0), Vec3::splat(0.028), 6);
        }
    }

    fn stairs(&self, g: &mut Geo, li: usize, st: &Passage) {
        let steps = ((st.rise_m / 0.18).round() as usize).max(2);
        let (u, run, wide) = (unit(st.a, st.b), st.length() * WELL / steps as f32, st.half_width_m * 2.0);
        for k in 0..steps {
            let (top, m) = (st.floor_at((k + 1) as f32 / steps as f32), step(st.a, u, (k as f32 + 0.5) * run));
            g.colour(self.trim());
            g.cuboid(to_bevy(m, (st.bottom_z + top - 0.03) * 0.5), Vec3::new(run, top - 0.03 - st.bottom_z, wide), yaw(u));
            g.colour(shade(self.wood(), 0.85));
            g.cuboid(to_bevy(step(m, u, -0.015), top - 0.015), Vec3::new(run + 0.03, 0.03, wide), yaw(u));
        }
        for side in [-1.0, 1.0] {
            let on = |s: f32, y: f32| to_bevy(step(step(st.a, u, s), left(u), side * (st.half_width_m - 0.04)), y);
            if self.gap(li, step(lerp(st.a, st.b, 0.3), left(u), side * (st.half_width_m + 0.12))) < 0.1 {
                continue;
            }
            let (end, high) = (st.length() * WELL, st.floor_at(1.0) + 0.95);
            g.colour(shade(self.wood(), 0.7));
            g.taper(on(0.05, st.bottom_z + 0.95), on(end, high) - on(0.05, st.bottom_z + 0.95), on(end, high).distance(on(0.05, st.bottom_z + 0.95)), 0.03, 0.03, 6);
            g.cuboid(on(0.05, st.bottom_z + 0.5), Vec3::new(0.08, 1.0, 0.08), yaw(u));
            g.colour(self.trim());
            for k in 1..steps {
                let t = (k as f32 + 0.5) / steps as f32;
                let (low, top) = (st.floor_at((k + 1) as f32 / steps as f32), st.bottom_z + 0.95 + (high - st.bottom_z - 0.95) * (t * end - 0.05) / (end - 0.05));
                g.cuboid(on(t * end, (low + top) * 0.5), Vec3::new(0.025, top - low, 0.025), yaw(u));
            }
        }
    }

    fn fixture(&self, out: &mut Build, li: usize, ri: usize, top: f32, windowless: bool) {
        let (room, g) = (&self.it.rooms[ri], &mut out.g);
        let (lo, hi) = sim::map::bbox(&room.outline);
        let c = centroid(&room.outline);
        let wells: Vec<Vec<MapVec2>> = self.it.passages.iter().filter(|p| p.kind == PassageKind::Stair && (p.bottom_z - self.it.levels[li].floor_z).abs() < 0.05).map(well).collect();
        let free = |p: &MapVec2| point_in_polygon(*p, &room.outline) && self.gap(li, *p) > 0.3 && !wells.iter().any(|w| point_in_polygon(*p, w));
        let Some(p) = [(0.0, 0.0), (1.3, 0.0), (-1.3, 0.0), (0.0, 1.3), (0.0, -1.3)].map(|(x, y)| MapVec2::new(c.x + x, c.y + y)).into_iter().find(free) else { return };
        let area = sim::map::signed_area(&room.outline).abs();
        let warm = Color::srgb(1.0, 0.86, 0.66);
        g.paint(warm, Surface::Glow, 0.5);
        let (drop, cord) = match room.kind {
            RoomKind::Living | RoomKind::Dining | RoomKind::Bedroom | RoomKind::Hall | RoomKind::Office | RoomKind::Public => {
                g.lathe(to_bevy(p, top - 0.52), &[(0.2, 0.0), (0.17, 0.1), (0.08, 0.18)], 10);
                (0.52, 0.34)
            }
            RoomKind::Kitchen | RoomKind::Bathroom | RoomKind::Utility => {
                g.lathe(to_bevy(p, top - 0.09), &[(0.0, 0.0), (0.12, 0.03), (0.17, 0.09)], 10);
                (0.09, 0.01)
            }
            _ => {
                g.blob(to_bevy(p, top - 0.3), Vec3::new(0.045, 0.06, 0.045), 6);
                (0.3, 0.25)
            }
        };
        g.colour(candy(60, 54, 50));
        g.cuboid(to_bevy(p, top - cord * 0.5), Vec3::new(0.015, cord, 0.015), 0.0);
        out.lamps.push(Lamp { level: li, room: ri, at: to_bevy(p, top - drop - 0.12), colour: warm, lumens: LAMP_LM * (area / 14.0).clamp(1.0, 3.0), range: (hi.x - lo.x).hypot(hi.y - lo.y) + 2.0, fixture: Some(windowless) });
    }

    fn plant(&self, g: &mut Geo, li: usize, room: &Room, fz: f32) {
        let clear = |p: &MapVec2| {
            let ways = self.it.passages.iter().filter(|w| !w.kind.is_hidden() && (w.bottom_z - fz).abs() < 1.0);
            point_in_polygon(*p, &room.outline) && self.gap(li, *p) > 0.25 && !self.it.furniture.iter().any(|f| f.level as usize == li && len(f.centre, *p) < f.half.x.max(f.half.y) + 0.45) && !ways.into_iter().any(|w| dist_seg(*p, w.a, w.b) < 1.1)
        };
        let c = centroid(&room.outline);
        let Some(p) = room.outline.iter().map(|&q| step(q, unit(q, c), 0.75)).find(clear) else { return };
        g.colour(c3([(186, 98, 64), (236, 232, 222), (70, 76, 84)][self.pick(12, 3)]));
        g.lathe(to_bevy(p, fz), &[(0.13, 0.0), (0.18, 0.3), (0.19, 0.34)], 8);
        g.colour(candy(96, 70, 48));
        g.taper(to_bevy(p, fz + 0.3), Vec3::Y, 0.5, 0.025, 0.015, 5);
        g.paint(candy(62, 110, 60), Surface::Foliage, 0.0);
        for (x, y, z, r) in [(0.0, 0.95, 0.0, 0.3), (0.16, 0.72, 0.08, 0.22), (-0.14, 0.78, -0.1, 0.24), (0.02, 1.25, 0.04, 0.2)] {
            g.blob(to_bevy(p, fz + y) + Vec3::new(x, 0.0, z), Vec3::new(r, r * 0.8, r), 6);
        }
    }
}

fn interior_geo(map: &MapData, bi: usize, glazed: &dyn Fn(usize) -> bool) -> Build {
    let mut out = Build::default();
    let Some(it) = map.interior_of(bi) else { return out };
    let b = &map.buildings[bi];
    let h = House::new(map, it, bi);
    let n = b.footprint.len();
    let white = [(f32::INFINITY, candy(246, 244, 238), Surface::Plain)];
    let stairs = || it.passages.iter().filter(|p| p.kind == PassageKind::Stair);
    for (li, l) in it.levels.iter().enumerate() {
        let (fz, ceil) = (l.floor_z, l.ceiling_z);
        let top = (fz + DOOR_TOP_M).min(ceil);
        let rising: Vec<&Passage> = stairs().filter(|p| (p.bottom_z - fz).abs() < 0.05).collect();
        let arriving: Vec<Vec<MapVec2>> = stairs().filter(|p| (p.floor_at(1.0) - fz).abs() < 0.05).map(well).collect();
        out.within(None, None).colour(shade(h.wood(), 0.6));
        for part in holed(&b.footprint, &arriving) {
            flat(&mut out.g, &part, fz + 0.002, Vec3::Y);
        }
        let rooms = || it.rooms.iter().enumerate().filter(|(_, r)| r.level as usize == li);
        for (ri, rm) in rooms() {
            let (c, surface, variant) = h.floor(rm.kind, ri);
            out.within(Some(ri), None).paint(c, surface, variant);
            for part in holed(&outset(&rm.outline, -0.04), &arriving) {
                flat(&mut out.g, &part, fz + 0.006, Vec3::Y);
            }
        }
        let outer: Vec<(&Passage, usize, MapVec2, MapVec2, MapVec2, f32)> = it
            .passages
            .iter()
            .filter(|p| matches!(p.kind, PassageKind::DoorGap | PassageKind::OpenDoor | PassageKind::CatFlap) && l.kind == LevelKind::Storey && (p.bottom_z - fz).abs() < 0.3)
            .filter(|p| !it.passages.iter().any(|g| g.kind == PassageKind::GarageDoorGap && len(g.a, p.a) < 0.1))
            .map(|p| {
                let (i, at, u, inward) = h.edge(p.b);
                (p, i, at, u, inward, crate::buildings::DOORWAY_HALF.min(len(h.inner[i], h.inner[(i + 1) % n]) * 0.5))
            })
            .collect();
        let mut holes = vec![Vec::new(); n];
        for &(_, i, at, u, _, half) in outer.iter().filter(|d| d.0.kind == PassageKind::OpenDoor) {
            let s = along_from(h.inner[i], at, u);
            holes[i].push([s - half, s + half, fz, top]);
        }
        let mut daylit = Vec::new();
        for (_, w) in it.windows.iter().enumerate().filter(|(wi, w)| w.level as usize == li && glazed(*wi)) {
            let mid = lerp(w.a, w.b, 0.5);
            let (i, q, u, inward) = h.edge(mid);
            let (half, y0, y1) = (len(w.a, w.b) * 0.5, w.sill_z.max(fz + 0.05), w.top_z.min(ceil - 0.05));
            let ri = h.near(li, step(q, inward, 0.4));
            if l.kind != LevelKind::Storey || y1 - y0 < 0.2 {
                out.within(ri, None).paint(sw(&look::SKY_HORIZON), Surface::Sky, 0.0);
                out.g.cuboid(to_bevy(q, (y0 + y1) * 0.5), Vec3::new(half * 2.0, y1 - y0, 0.03), yaw(u));
                continue;
            }
            let s = along_from(h.inner[i], q, u);
            holes[i].push([s - half, s + half, y0, y1]);
            out.within(ri, None);
            h.window(&mut out, (q, u, inward), (half, len(q, mid), y0, y1), ri, fz, ajar(it, w).map(|p| p.headroom_m));
            daylit.extend(ri);
            out.lamps.extend(ri.map(|room| Lamp { level: li, room, at: to_bevy(step(q, inward, 0.7), (y0 + y1) * 0.5), colour: Color::srgb(1.0, 0.97, 0.92), lumens: DAYLIGHT_LM * (half * 2.0 * (y1 - y0)).min(1.6), range: 9.0, fixture: None }));
        }
        if l.kind == LevelKind::Attic {
            out.within(h.near(li, centroid(&h.inner)), None).paint(tone(&look::FENCE_WOOD, 0.7), Surface::Boards, 0.5);
            h.roof(&mut out.g, b, fz);
        } else {
            let wells: Vec<Vec<MapVec2>> = rising.iter().map(|s| well(s)).collect();
            out.within(None, None).colour(if l.kind == LevelKind::Storey { white[0].1 } else { tone(&look::FENCE_WOOD, 0.8) });
            for part in holed(&h.inner, &wells) {
                flat(&mut out.g, &part, ceil - 0.002, Vec3::NEG_Y);
            }
            for (ri, rm) in rooms() {
                if rm.kind == RoomKind::GarageBay {
                    out.g.paint(tone(&look::FENCE_WOOD, 0.8), Surface::Boards, 0.5);
                } else {
                    out.g.paint(if l.kind == LevelKind::Storey { white[0].1 } else { tone(&look::FENCE_WOOD, 0.8) }, Surface::Plain, 0.0);
                }
                out.within(Some(ri), None);
                for part in holed(&rm.outline, &wells) {
                    flat(&mut out.g, &part, ceil - 0.006, Vec3::NEG_Y);
                }
            }
            for (st, w) in rising.iter().zip(&wells) {
                let (lower, upper) = h.flight(st);
                out.within(lower, upper);
                for i in 0..4 {
                    let (a, c) = (w[i], w[(i + 1) % 4]);
                    face(&mut out.g, a, c, (ceil - 0.002, st.floor_at(1.0) + 0.006), &[], &white, unit(lerp(a, c, 0.5), lerp(w[0], w[2], 0.5)));
                }
            }
            for i in 0..n {
                let (a, c) = (h.inner[i], h.inner[(i + 1) % n]);
                let (u, s) = (unit(a, c), turn(&h.inner));
                let inward = MapVec2::new(-u.y * s, u.x * s);
                holes[i].sort_by(|p, q| p[0].total_cmp(&q[0]));
                for w in h.breaks(li, a, c, 0.5).windows(2) {
                    let shifted: Vec<[f32; 4]> = holes[i].iter().map(|o| [o[0] - w[0], o[1] - w[0], o[2], o[3]]).collect();
                    let within = step(step(a, u, (w[0] + w[1]) * 0.5), inward, 0.4);
                    out.within(h.near(li, within), None);
                    face(&mut out.g, step(a, u, w[0]), step(a, u, w[1]), (fz, ceil), &shifted, &h.bands(l, h.room(li, within)), inward);
                }
            }
            for hole in b.holes.iter().filter(|ho| ho.len() >= 3) {
                let ring = outset(hole, sim::map::OUTER_WALL_M);
                let hs = turn(&ring);
                for i in 0..ring.len() {
                    let (a, c) = (ring[i], ring[(i + 1) % ring.len()]);
                    let u = unit(a, c);
                    let outward = MapVec2::new(u.y * hs, -u.x * hs);
                    let within = step(lerp(a, c, 0.5), outward, 0.4);
                    out.within(h.near(li, within), None);
                    face(&mut out.g, a, c, (fz, ceil), &[], &h.bands(l, h.room(li, within)), outward);
                }
            }
        }
        for w in it.walls.iter().filter(|w| w.level as usize == li && len(w.a, w.b) >= 0.05) {
            let u = unit(w.a, w.b);
            let mut doors: Vec<(f32, f32, Option<f32>)> = it
                .passages
                .iter()
                .filter(|p| matches!(p.kind, PassageKind::Doorway | PassageKind::InnerDoorGap) && (p.bottom_z - fz).abs() < 0.05 && dist_seg(p.centre(), w.a, w.b) <= INNER_WALL_HALF_M + 0.05)
                .map(|p| (along_from(w.a, p.centre(), u), p.half_width_m, (p.kind == PassageKind::InnerDoorGap).then_some(p.gap_h_cm / 100.0)))
                .collect();
            doors.sort_by(|a, b| a.0.total_cmp(&b.0));
            let cuts = h.breaks(li, w.a, w.b, 0.2);
            for side in [1.0, -1.0] {
                let away = MapVec2::new(-u.y * side, u.x * side);
                for c in cuts.windows(2) {
                    let openings: Vec<[f32; 4]> = doors.iter().map(|d| [d.0 - d.1 - c[0], d.0 + d.1 - c[0], fz, top]).collect();
                    let within = step(step(w.a, u, (c[0] + c[1]) * 0.5), away, 0.4);
                    out.within(h.near(li, within), None);
                    face(&mut out.g, step(step(w.a, u, c[0]), away, INNER_WALL_HALF_M), step(step(w.a, u, c[1]), away, INNER_WALL_HALF_M), (fz, ceil), &openings, &h.bands(l, h.room(li, within)), away);
                }
                let end = if side > 0.0 { w.b } else { w.a };
                out.within(h.near(li, step(end, u, side * 0.3)), None);
                face(&mut out.g, step(end, left(u), -INNER_WALL_HALF_M), step(end, left(u), INNER_WALL_HALF_M), (fz, ceil), &[], &white, MapVec2::new(u.x * side, u.y * side));
            }
            for (s, half, leaf) in doors {
                let m = step(w.a, u, s);
                let sides = [1.0, -1.0].map(|k| h.near(li, step(m, left(u), k * 0.3)));
                out.within(sides[0], sides[1]).colour(shade(h.wood(), 0.8));
                out.g.cuboid(to_bevy(m, fz + 0.004), Vec3::new(half * 2.0, 0.008, INNER_WALL_HALF_M * 2.0 + 0.1), yaw(u));
                h.door(&mut out.g, m, u, (half, INNER_WALL_HALF_M * 2.0), (fz, top), leaf.map(|gap| (gap, m, u, c3(DOORS[h.pick(9, 4)]))));
                if let ([Some(a), Some(c)], None) = (sides, leaf) {
                    let (p, q) = (to_bevy(step(m, u, -half), 0.0), to_bevy(step(m, u, half), 0.0));
                    out.doors.push(Door { rooms: [a, c], ends: Vec4::new(p.x, p.z, q.x, q.z), top });
                }
            }
        }
        for st in &rising {
            let (lower, upper) = h.flight(st);
            h.stairs(out.within(lower, upper), li, st);
        }
        for (w, i) in arriving.iter().flat_map(|w| [0, 2, 3].map(|i| (w, i))) {
            let (a, c) = (w[i], w[(i + 1) % 4]);
            if h.gap(li, step(lerp(a, c, 0.5), unit(lerp(w[0], w[2], 0.5), lerp(a, c, 0.5)), 0.12)) > 0.1 {
                let g = out.within(h.near(li, a), None);
                g.colour(shade(h.wood(), 0.7));
                g.taper(to_bevy(a, fz + 0.95), to_bevy(c, fz + 0.95) - to_bevy(a, fz + 0.95), len(a, c), 0.03, 0.03, 6);
                g.colour(h.trim());
                let posts = (len(a, c) / 0.18).ceil() as usize;
                for k in 0..=posts {
                    g.cuboid(to_bevy(lerp(a, c, k as f32 / posts as f32), fz + 0.47), Vec3::new(0.03, 0.94, 0.03), yaw(unit(a, c)));
                }
            }
        }
        for (fi, f) in it.furniture.iter().enumerate().filter(|(_, f)| f.level as usize == li) {
            let mut panes = std::mem::take(&mut out.glass);
            let g = out.within(h.near(li, f.centre), None);
            let start = g.mark();
            furniture::furniture(g, &mut panes, &h, f, fi, l);
            g.tint_from(start, |q| 0.72 + 0.28 * ((q.y - fz) / 0.24).clamp(0.0, 1.0));
            out.glass = panes;
        }
        for s in it.stashes.iter().filter(|s| s.level as usize == li) {
            let at = |dy: f32| to_bevy(s.pos, s.z + dy);
            let g = out.within(h.near(li, s.pos), None);
            match s.kind {
                StashKind::Worktop => {
                    g.colour(candy(255, 196, 70));
                    g.blob(at(0.06), Vec3::splat(0.06), 6);
                    g.colour(candy(232, 72, 90));
                    g.blob(at(0.06) + Vec3::new(0.09, 0.0, 0.03), Vec3::splat(0.05), 6);
                }
                StashKind::PetFood => {
                    g.colour(candy(92, 120, 206));
                    g.taper(at(0.0), Vec3::Y, 0.06, 0.12, 0.1, 8);
                    g.colour(candy(170, 110, 70));
                    g.cuboid(at(0.06), Vec3::new(0.16, 0.01, 0.16), 0.0);
                }
                StashKind::KitchenBin | StashKind::Fridge => {}
                StashKind::Pantry | StashKind::StoredFeed | StashKind::ShopStock | StashKind::Restaurant => {
                    g.colour(candy(236, 170, 70));
                    g.cuboid(at(0.15), Vec3::new(0.3, 0.3, 0.22), 0.3);
                    g.colour(candy(255, 225, 150));
                    g.cuboid(at(0.36), Vec3::new(0.24, 0.12, 0.2), 0.9);
                }
            }
        }
        for &(ps, _, at, u, inward, half) in &outer {
            let (room, front) = (h.near(li, ps.b), crate::buildings::front_door(b, bi));
            let g = out.within(room, None);
            if ps.kind == PassageKind::OpenDoor {
                let (hinge, swing) = (step(at, u, -half), MapVec2::new(u.x * 0.26 + inward.x * 0.966, u.y * 0.26 + inward.y * 0.966));
                h.door(g, step(at, inward, -sim::map::OUTER_WALL_M * 0.5), u, (half, sim::map::OUTER_WALL_M), (fz, top), Some((0.0, step(hinge, swing, half), swing, front)));
                out.lamps.extend(room.map(|room| Lamp { level: li, room, at: to_bevy(step(at, inward, 0.7), fz + 1.2), colour: Color::srgb(1.0, 0.97, 0.92), lumens: DAYLIGHT_LM * 1.6, range: 9.0, fixture: None }));
            } else {
                let m = step(at, inward, 0.03);
                h.door(g, m, u, (half, 0.02), (fz, top), Some((0.0, m, u, front)));
            }
            let mat = [(-half, 0.1), (half, 0.1), (half, 0.65), (-half, 0.65)].map(|(s, t)| step(step(at, u, s), inward, t));
            h.rug(&mut out.g, li, &mat, fz, (candy(84, 66, 48), candy(120, 96, 66)));
        }
        for ps in it.passages.iter().filter(|p| p.bottom_z <= ceil + 0.3 && p.bottom_z + p.headroom_m >= fz - 0.3) {
            let (_, at, u, inward) = h.edge(ps.b);
            if ps.kind == PassageKind::GarageDoorGap {
                let (wide, high, low) = (ps.gap_w_cm / 100.0, (ceil - fz - 0.3).min(2.2), ps.gap_h_cm / 100.0);
                let on = |s: f32, t: f32, y: f32| to_bevy(step(step(at, u, s), inward, t), fz + y);
                let g = out.within(h.near(li, ps.b), None);
                g.colour(candy(222, 220, 212));
                g.cuboid(on(0.0, 0.03, (high + low) * 0.5), Vec3::new(wide, high - low, 0.04), yaw(u));
                g.colour(candy(150, 154, 158));
                for k in 1..4 {
                    g.cuboid(on(0.0, 0.055, high * k as f32 / 4.0), Vec3::new(wide, 0.03, 0.02), yaw(u));
                }
                for side in [-1.0, 1.0] {
                    g.cuboid(on(side * (wide * 0.5 + 0.05), 0.07, high * 0.5), Vec3::new(0.05, high, 0.05), yaw(u));
                    g.cuboid(on(side * (wide * 0.5 + 0.05), 1.1, high + 0.05), Vec3::new(0.05, 0.05, 2.1), yaw(u));
                }
            }
            let (w, tall) = ((ps.gap_w_cm / 100.0).clamp(0.04, 1.0), (ps.gap_h_cm / 100.0).clamp(0.02, 1.0));
            let (yaw, low) = (yaw(u), ps.bottom_z.max(fz));
            let open = ps.kind == PassageKind::OpenDoor || ps.kind == PassageKind::OpenWindow && it.windows.iter().enumerate().any(|(wi, w)| glazed(wi) && ajar(it, w).is_some_and(|p| std::ptr::eq(p, ps)));
            if open || matches!(ps.kind, PassageKind::Doorway | PassageKind::InnerDoorGap | PassageKind::Stair | PassageKind::WallCavity | PassageKind::Duct | PassageKind::JoistGap) {
                continue;
            }
            let g = out.within(h.near(li, ps.b), None);
            if ps.kind.is_shaft() || ps.kind == PassageKind::Register {
                let y = if (ps.bottom_z - fz).abs() < 0.3 { fz + 0.008 } else { ceil - 0.01 };
                g.colour(sw(&look::GAP_RIM));
                g.cuboid(to_bevy(ps.centre(), y), Vec3::new(w + 0.06, 0.012, w + 0.06), yaw_of(ps));
                g.colour(ink());
                g.cuboid(to_bevy(ps.centre(), y + 0.004), Vec3::new(w, 0.012, w), yaw_of(ps));
            } else if len(at, ps.b) < 0.5 {
                g.colour(sw(&look::GAP_RIM));
                g.cuboid(to_bevy(at, low + tall * 0.5), Vec3::new(w + 0.05, tall + 0.05, 0.14), yaw);
                g.colour(ink());
                g.cuboid(to_bevy(at, low + tall * 0.5), Vec3::new(w, tall, 0.15), yaw);
                g.colour(sw(&look::WAY_IN));
                g.cuboid(to_bevy(at, low + 0.005), Vec3::new(w * 0.6, 0.01, 0.155), yaw);
            }
        }
        if l.kind == LevelKind::Basement {
            for ps in it.passages.iter().filter(|p| p.kind == PassageKind::Duct && (p.bottom_z - l.ceiling_z).abs() < 0.3) {
                let g = out.within(h.near(li, ps.centre()), None);
                g.colour(candy(176, 180, 184));
                g.cuboid(to_bevy(ps.centre(), l.ceiling_z - 0.12), Vec3::new(ps.length(), 0.24, ps.half_width_m * 2.0 + 0.04), yaw_of(ps));
            }
        }
        for (ri, rm) in rooms() {
            let top = if l.kind == LevelKind::Attic { roof_height(b, centroid(&rm.outline)) - ROOF_THICK_M } else { ceil };
            out.within(Some(ri), None);
            if top - fz > 1.2 {
                h.fixture(&mut out, li, ri, top, !daylit.contains(&ri));
            }
            if matches!(rm.kind, RoomKind::Living | RoomKind::Dining | RoomKind::Office | RoomKind::Hall) {
                h.plant(&mut out.g, li, rm, fz);
            }
        }
    }
    out
}

pub fn ajar<'a>(it: &'a Interior, w: &Window) -> Option<&'a Passage> {
    it.passages.iter().find(|p| p.kind == PassageKind::OpenWindow && p.bottom_z > w.sill_z - 0.1 && p.bottom_z < w.top_z && dist_seg(p.centre(), w.a, w.b) < 0.4)
}

fn yaw_of(ps: &Passage) -> f32 {
    yaw(unit(ps.a, ps.b))
}

pub fn stair_lift(map: &MapData, p: MapVec2, z: f32) -> f32 {
    let on = |ps: &&Passage| ps.kind == PassageKind::Stair && ps.contains(p, z);
    let inside = map.interiors.iter().filter(|it| point_in_polygon(p, &map.buildings[it.building as usize].footprint));
    inside.flat_map(|it| it.passages.iter().filter(on)).find_map(|ps| ps.along(p).map(|t| ps.rise_m * ((t / WELL).min(1.0) - t))).unwrap_or(0.0)
}

pub fn spots(map: &MapData, bi: usize, who: &[(MapVec2, Option<&str>, bool, f32)]) -> Vec<(Vec3, Option<MapVec2>, Option<usize>)> {
    let Some(it) = map.interior_of(bi) else { return Vec::new() };
    let (b, h) = (&map.buildings[bi], House::new(map, it, bi));
    let ground = it.levels.iter().position(|l| l.kind == LevelKind::Storey).unwrap_or(0);
    let (mut slept, mut stood): (Vec<usize>, Vec<(usize, MapVec2)>) = (Vec::new(), Vec::new());
    let mut spot = |&(p, room, asleep, tall): &(MapVec2, Option<&str>, bool, f32)| {
        let storey = |r: &&Room| it.levels[r.level as usize].kind == LevelKind::Storey && Some(r.kind.name()) == room && point_in_polygon(p, &r.outline);
        let li = it.rooms.iter().find(storey).map_or(ground, |r| r.level as usize);
        let fz = it.levels[li].floor_z;
        let double = |f: &Furniture| furniture::facing(&h, f).1 >= 0.65;
        let free = |(fi, f): &(usize, &Furniture)| f.level as usize == li && f.kind == FurnitureKind::Bed && slept.iter().filter(|s| *s == fi).count() < 1 + double(f) as usize;
        let bed = it.furniture.iter().enumerate().filter(free).min_by(|x, y| len(x.1.centre, p).total_cmp(&len(y.1.centre, p))).filter(|_| asleep);
        if let Some((fi, f)) = bed {
            let (v, hx, hy) = furniture::facing(&h, f);
            let across = if double(f) { (slept.iter().filter(|s| **s == fi).count() as f32 - 0.5) * hx } else { 0.0 };
            slept.push(fi);
            return (to_bevy(step(step(f.centre, left(v), across), v, tall + 0.2 - hy), fz + f.kind.top_m() + 0.09), Some(v), h.near(li, f.centre));
        }
        let clear = |q: &MapVec2| {
            let roomy = !it.furniture.iter().any(|f| f.level as usize == li && len(f.centre, *q) < f.half.x.max(f.half.y) + 0.3);
            it.on_floor(b, li, *q) && h.near(li, *q) == h.near(li, p) && h.gap(li, *q) > 0.3 && roomy && !stood.iter().any(|s| s.0 == li && len(s.1, *q) < 0.6)
        };
        let ring = (0..25).map(|k| step(p, MapVec2::new((k as f32 * 2.4).cos(), (k as f32 * 2.4).sin()), (k as f32 / 8.0).ceil() * 0.6));
        let q = ring.into_iter().find(clear).unwrap_or(p);
        stood.push((li, q));
        (to_bevy(q, fz + if asleep { 0.1 } else { 0.0 }), asleep.then_some(MapVec2::new(1.0, 0.0)), h.near(li, q))
    };
    who.iter().map(&mut spot).collect()
}

fn lit(shown: &IndoorShown, li: usize, dark: bool) -> Vec<&Lamp> {
    let on = |l: &&Lamp| l.fixture.map_or(!dark, |windowless| (dark || windowless) && !shown.asleep.contains(&l.room));
    let mut lamps: Vec<&Lamp> = shown.lamps.iter().filter(on).collect();
    lamps.sort_by(|a, b| a.level.abs_diff(li).cmp(&b.level.abs_diff(li)).then(b.lumens.total_cmp(&a.lumens)));
    lamps.truncate(LAMPS);
    lamps
}

fn uniform(shown: &IndoorShown, l: &Lamp) -> crate::surface::Lamp {
    let far = |d: &Door| (d.ends.xy() + d.ends.zw()).distance(l.at.xz() * 2.0);
    let mut ways: Vec<&Door> = shown.doors.iter().filter(|d| d.rooms.contains(&l.room)).collect();
    ways.sort_by(|a, b| far(a).total_cmp(&far(b)));
    let way = |k: usize| ways.get(k).map_or((Vec4::ZERO, 0.0), |d| (d.ends, (d.rooms[0] + d.rooms[1] - l.room) as f32 + 1.0));
    let c = l.colour.to_linear() * (l.lumens / (4.0 * std::f32::consts::PI));
    crate::surface::Lamp {
        at: l.at.extend(l.range),
        colour: Vec4::new(c.red, c.green, c.blue, 0.0),
        room: Vec4::new(l.room as f32 + 1.0, l.fixture.is_some() as u8 as f32, ways.first().map_or(0.0, |d| d.top), 0.0),
        doors: [0, 1, 2].map(|k| way(k).0),
        beyond: Vec4::new(way(0).1, way(1).1, way(2).1, 0.0),
    }
}

pub struct Mats<'a> {
    pub surfaces: &'a mut Assets<SurfaceMaterial>,
    pub indoor: &'a Handle<SurfaceMaterial>,
    pub world: &'a Handle<SurfaceMaterial>,
    pub glass: &'a Handle<StandardMaterial>,
    pub glazed: &'a std::collections::BTreeSet<(usize, usize)>,
}

pub fn near_or_inside(map: &MapData, p: MapVec2, z: f32) -> Option<(usize, usize)> {
    if let Some(hit) = inside_of(map, p, z) {
        return Some(hit);
    }
    let mut best: Option<(f32, usize, usize)> = None;
    for it in &map.interiors {
        let bi = it.building as usize;
        let b = &map.buildings[bi];
        let d = sim::map::dist_to_boundary(&b.footprint, p);
        if d <= 14.0 && best.is_none_or(|cur| d < cur.0) {
            let li = it.levels.iter().position(|l| l.kind == LevelKind::Storey).unwrap_or(0);
            best = Some((d, bi, li));
        }
    }
    best.map(|(_, bi, li)| (bi, li))
}

#[allow(clippy::too_many_arguments)]
pub fn update_indoor(commands: &mut Commands, meshes: &mut Assets<Mesh>, mats: Mats, shown: &mut IndoorShown, map: &MapData, p: MapVec2, z: f32, daylight: f32) {
    let here = near_or_inside(map, p, z);
    if here.map(|h| h.0) != shown.building {
        if let Some(e) = shown.entity.take() {
            commands.entity(e).despawn();
        }
        *shown = IndoorShown { building: here.map(|h| h.0), ..default() };
        let mut pit = [Vec4::ZERO; 2];
        if let Some((bi, _)) = here {
            let began = std::time::Instant::now();
            let mut build = interior_geo(map, bi, &|wi| mats.glazed.contains(&(bi, wi)));
            (shown.lamps, shown.doors) = (std::mem::take(&mut build.lamps), std::mem::take(&mut build.doors));
            let (triangles, glass) = (build.g.triangles(), std::mem::take(&mut build.glass).into_mesh());
            let panes = (NotShadowCaster, Mesh3d(meshes.add(glass)), MeshMaterial3d(mats.glass.clone()));
            shown.entity = Some(commands.spawn((NotShadowCaster, Mesh3d(meshes.add(build.mesh())), MeshMaterial3d(mats.indoor.clone()), children![panes])).id());
            println!("indoor: built building {bi} ({:?}) in {:.2} ms: {triangles} triangles, {} lamps", map.buildings[bi].kind, began.elapsed().as_secs_f32() * 1000.0, shown.lamps.len());
            let inner = outset(&map.buildings[bi].footprint, -sim::map::OUTER_WALL_M - 0.06);
            let dug = |st: &&Passage| st.kind == PassageKind::Stair && well(st).iter().any(|c| map.ground_height(*c) > st.bottom_z);
            if let Some(st) = map.interior_of(bi).and_then(|it| it.passages.iter().find(dug)) {
                let u = unit(st.a, st.b);
                let at = |s: f32, t: f32| step(step(st.a, u, s), left(u), t);
                let (mut lo, mut hi) = ([-0.02, -st.half_width_m - 0.02], [st.length() * WELL, st.half_width_m + 0.02]);
                for (k, want) in [(0, 2.0), (1, 0.7)] {
                    let roomy = |lo: [f32; 2], hi: [f32; 2]| [(lo[0], lo[1]), (hi[0], lo[1]), (hi[0], hi[1]), (lo[0], hi[1])].iter().all(|c| point_in_polygon(at(c.0, c.1), &inner));
                    let reach = |low: bool| (0..=(want * 10.0) as usize).rev().map(|e| e as f32 * 0.1).find(|e| {
                        let (mut l, mut h) = (lo, hi);
                        if low { l[k] -= e } else { h[k] += e }
                        roomy(l, h)
                    });
                    let (down, up) = (reach(true).unwrap_or(0.0), reach(false).unwrap_or(0.0));
                    lo[k] -= down;
                    hi[k] += up;
                }
                let mid = at((lo[0] + hi[0]) * 0.5, (lo[1] + hi[1]) * 0.5);
                pit = [Vec4::new(mid.x, -mid.y, u.x, -u.y), Vec4::new((hi[0] - lo[0]) * 0.5, (hi[1] - lo[1]) * 0.5, st.floor_at(1.0), 0.0)];
            } else if let Some(top_z) = map.interior_of(bi).and_then(|it| it.levels.iter().find(|l| l.kind == LevelKind::Storey).map(|l| l.floor_z + 1.0)) {
                let (c, u, _, long, deep) = area::geom::obb_axes(&inner);
                let (mut hx, mut hy) = (long * 0.5, deep * 0.5);
                let ok = |x: f32, y: f32| [(-x, -y), (x, -y), (x, y), (-x, y)].iter().all(|&(dx, dy)| point_in_polygon(step(step(c, u, dx), left(u), dy), &inner));
                while (hx > 0.4 || hy > 0.4) && !ok(hx, hy) {
                    hx *= 0.85;
                    hy *= 0.85;
                }
                if ok(hx, hy) {
                    pit = [Vec4::new(c.x, -c.y, u.x, -u.y), Vec4::new(hx, hy, top_z, 0.0)];
                }
            }
        }
        if let Some(mut m) = mats.surfaces.get_mut(mats.world) {
            m.extension.well = pit;
        }
    }
    let (Some((bi, li)), Some(root)) = (here, shown.entity) else { return };
    let it = map.interior_of(bi).expect("interior");
    let room = it.rooms.iter().position(|r| r.level as usize == li && point_in_polygon(p, &r.outline));
    let state = (li, (daylight * 16.0) as u8, shown.asleep.clone(), room.or(shown.lit.as_ref().and_then(|s| s.3)));
    if shown.lit.as_ref() == Some(&state) {
        return;
    }
    let began = std::time::Instant::now();
    let lamps = lit(shown, li, daylight < 0.5);
    if let Some(mut m) = mats.surfaces.get_mut(mats.indoor) {
        m.extension.weather = m.extension.weather.xy().extend(lamps.len() as f32).extend(daylight);
        m.extension.lamps = std::array::from_fn(|k| lamps.get(k).map_or_else(default, |l| uniform(shown, l)));
    }
    let glow = |l: &&Lamp| (ChildOf(root), PointLight { color: l.colour, intensity: l.lumens, range: l.range, shadow_maps_enabled: false, ..default() }, Transform::from_translation(l.at));
    let near = |l: &&&Lamp| l.level == li && state.3.is_none_or(|me| l.room == me || shown.doors.iter().any(|d| d.rooms.contains(&me) && d.rooms.contains(&l.room)));
    let lights: Vec<Entity> = lamps.iter().filter(near).take(4).map(|l| commands.spawn(glow(l)).id()).collect();
    let room = state.3.map_or("no room", |r| it.rooms[r].kind.name());
    println!("sandbox: inside building {bi} ({:?}), level {li} ({:?}), {room}; lit by {} of {} lamps in {:.2} ms", map.buildings[bi].kind, it.levels[li].kind, lights.len(), lamps.len(), began.elapsed().as_secs_f32() * 1000.0);
    for e in std::mem::replace(&mut shown.lights, lights) {
        commands.entity(e).despawn();
    }
    shown.lit = Some(state);
}

pub fn store_line(map: &MapData, p: MapVec2, z: f32, hour: f32) -> Option<String> {
    let _ = z;
    let minute = (hour.rem_euclid(24.0) * 60.0) as u16;
    let (bi, _) = (0..map.buildings.len())
        .filter(|&bi| !map.stores_in(bi).is_empty())
        .map(|bi| (bi, if sim::map::point_in_polygon(p, &map.buildings[bi].footprint) { 0.0 } else { sim::map::dist_to_boundary(&map.buildings[bi].footprint, p) }))
        .filter(|(_, d)| *d <= 12.0)
        .min_by(|a, b| a.1.total_cmp(&b.1))?;
    let st = map.stores_in(bi);
    let s = st.iter().find(|s| matches!(s.category, sim::map::StoreCategory::Supermarket | sim::map::StoreCategory::Department)).unwrap_or(&st[0]);
    let name = if s.name.is_empty() { s.category.name().to_string() } else { s.name.clone() };
    let chain = if s.brand.is_empty() || s.brand == s.name { String::new() } else { format!(" ({})", s.brand) };
    let open = s.hours.open_at(2, minute);
    let (o, c) = s.hours.days[2];
    let when = if open { format!("open until {:02}:{:02}", (c / 60) % 24, c % 60) } else if c > o { format!("closed, opens {:02}:{:02}", o / 60, o % 60) } else { "closed today".to_string() };
    let more = if st.len() > 1 { format!(", +{} more in the building", st.len() - 1) } else { String::new() };
    Some(format!("{name}{chain}: {}, {when}{more}", s.category.name()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_interior_builds_a_finite_mesh_with_a_lamp_in_each_main_room() {
        let map = mapgen::test_map(1);
        assert!(!map.interiors.is_empty());
        for it in &map.interiors {
            let build = interior_geo(&map, it.building as usize, &|_| true);
            assert!(build.g.triangles() > 100, "building {}", it.building);
            assert!(build.lamps.iter().all(|l| l.at.is_finite() && l.lumens > 0.0 && l.range > 0.0));
            let lit = |ri: usize| build.lamps.iter().any(|l| l.room == ri && l.fixture.is_some());
            assert!(it.rooms.iter().enumerate().filter(|(_, r)| matches!(r.kind, RoomKind::Living | RoomKind::Kitchen | RoomKind::Bedroom)).all(|(ri, _)| lit(ri)), "building {}", it.building);
            let mesh = build.mesh();
            let points = mesh.attribute(Mesh::ATTRIBUTE_POSITION).unwrap().as_float3().unwrap();
            assert!(points.iter().flatten().all(|v| v.is_finite()), "building {}", it.building);
            assert_eq!(mesh.attribute(Mesh::ATTRIBUTE_UV_1).unwrap().len(), points.len());
        }
    }
}
