mod furniture;

use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use sim::map::{
    dist_seg, era, outset, point_in_polygon, roof_height, Building, BuildingKind, Era, Furniture, FurnitureKind, Interior, Level, LevelKind, MapData, Passage, PassageKind, Room, RoomKind, StashKind, StoreCategory, Vec2 as MapVec2, WallKind, Window, INNER_WALL_HALF_M, ROOF_THICK_M,
};

use crate::engine::look;
use crate::geom::{lerp2 as lerp, to_bevy, triangulate, wall_spans, Geo};
use crate::paint::{candy, ink, mix, shade, sw, tone};
use crate::surface::{along, Surface, SurfaceMaterial, LAMPS};
use crate::vernacular::{self, Facade};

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
type Band = (f32, Color, Surface, f32);

const DAYLIGHT_LM: f32 = 120_000.0;
const LAMP_LM: f32 = 110_000.0;
const DOOR_TOP_M: f32 = 2.0;
const WELL: f32 = 0.85;

pub(super) fn c3(c: Rgb) -> Color {
    candy(c.0, c.1, c.2)
}

#[derive(Clone, Copy)]
pub(super) struct Palette {
    pub wall_main: Color,
    pub wall_bedroom: Color,
    pub wall_kitchen: Color,
    pub wall_public: Color,
    pub ceiling: Color,
    pub trim: Color,
    pub door: Color,
    pub door_wood: bool,
    pub floor_wood: Color,
    pub floor_tile: Color,
    pub floor_public: Color,
    pub bath_tile: Color,
    pub carpet: Color,
    pub wood: Color,
    pub cabinet: Color,
    pub worktop: Color,
    pub worktop_surface: Surface,
    pub fabric: Color,
    pub leather: bool,
    pub accent: Color,
    pub duvet: Color,
    pub curtain: Color,
    pub rug: Color,
    pub metal: Color,
    pub store_frame: Color,
}

impl Palette {
    fn pick_rgb(list: &[Rgb], h: u32) -> Color {
        c3(list[h as usize % list.len()])
    }

    fn for_building(b: &Building, e: Era, store: Option<StoreCategory>, seed: u32) -> Self {
        let s1 = seed;
        let s2 = seed.rotate_right(5);
        let s3 = seed.rotate_right(11);
        let s4 = seed.rotate_right(17);
        let s5 = seed.rotate_right(23);
        let historic = e == Era::Historic
            || matches!(b.style, Some(area::HouseStyle::Colonial | area::HouseStyle::Cape | area::HouseStyle::Bungalow | area::HouseStyle::Townhouse))
            || (matches!(b.kind, BuildingKind::House | BuildingKind::Terrace) && matches!(b.wall, WallKind::Brick | WallKind::Stone | WallKind::Wood) && e != Era::Recent);
        let modern = e == Era::Recent
            || b.style == Some(area::HouseStyle::Contemporary)
            || matches!(b.wall, WallKind::Concrete | WallKind::Glass | WallKind::Metal);
        let (wall_public, floor_public, store_accent, store_wood) = match store.or_else(|| match b.kind {
            BuildingKind::Restaurant => Some(StoreCategory::Restaurant),
            BuildingKind::Shop => Some(StoreCategory::Other),
            _ => None,
        }) {
            Some(StoreCategory::Cafe | StoreCategory::Bakery | StoreCategory::Restaurant | StoreCategory::Bar) => (
                Self::pick_rgb(&[(234, 224, 206), (226, 214, 196), (218, 212, 198)], s1),
                Self::pick_rgb(&[(168, 134, 98), (156, 122, 92), (178, 152, 124)], s2),
                Self::pick_rgb(&[(138, 72, 54), (78, 98, 78), (156, 112, 56)], s3),
                Self::pick_rgb(&[(114, 78, 50), (138, 96, 62), (96, 68, 46)], s4),
            ),
            Some(StoreCategory::Pharmacy | StoreCategory::Electronics | StoreCategory::Bank) => (
                Self::pick_rgb(&[(238, 240, 242), (232, 236, 238)], s1),
                Self::pick_rgb(&[(196, 198, 200), (182, 188, 192)], s2),
                Self::pick_rgb(&[(62, 98, 128), (68, 116, 102), (82, 92, 108)], s3),
                Self::pick_rgb(&[(168, 146, 118), (124, 118, 112)], s4),
            ),
            Some(StoreCategory::Supermarket | StoreCategory::Convenience | StoreCategory::Hardware | StoreCategory::Department) => (
                Self::pick_rgb(&[(236, 234, 228), (230, 230, 226)], s1),
                Self::pick_rgb(&[(188, 186, 180), (174, 172, 168)], s2),
                Self::pick_rgb(&[(162, 82, 58), (68, 108, 84), (72, 94, 124)], s3),
                Self::pick_rgb(&[(154, 124, 88), (132, 106, 76)], s4),
            ),
            Some(_) => (
                Self::pick_rgb(&[(236, 231, 222), (228, 226, 220)], s1),
                Self::pick_rgb(&[(182, 166, 142), (176, 174, 168)], s2),
                Self::pick_rgb(&[(142, 90, 68), (82, 106, 118), (108, 118, 94)], s3),
                Self::pick_rgb(&[(144, 108, 72), (122, 92, 64)], s4),
            ),
            None => (
                candy(230, 226, 218),
                candy(184, 178, 168),
                candy(92, 110, 122),
                candy(146, 108, 72),
            ),
        };
        let is_retail = matches!(b.kind, BuildingKind::Shop | BuildingKind::Restaurant);
        if is_retail {
            return Self {
                wall_main: wall_public,
                wall_bedroom: mix(wall_public, candy(232, 226, 214), 0.4),
                wall_kitchen: candy(234, 232, 226),
                wall_public,
                ceiling: candy(242, 240, 235),
                trim: candy(236, 234, 228),
                door: store_wood,
                door_wood: true,
                floor_wood: store_wood,
                floor_tile: floor_public,
                floor_public,
                bath_tile: candy(228, 230, 228),
                carpet: candy(164, 158, 148),
                wood: store_wood,
                cabinet: mix(store_wood, candy(234, 230, 222), 0.35),
                worktop: candy(72, 74, 78),
                worktop_surface: Surface::Kerb,
                fabric: shade(store_accent, 0.85),
                leather: s5 & 1 == 0,
                accent: store_accent,
                duvet: candy(218, 214, 206),
                curtain: candy(210, 202, 188),
                rug: shade(store_accent, 0.78),
                metal: if matches!(store, Some(StoreCategory::Cafe | StoreCategory::Restaurant | StoreCategory::Bar | StoreCategory::Bakery)) { candy(182, 150, 92) } else { candy(184, 188, 192) },
                store_frame: candy(44, 46, 50),
            };
        }
        if modern && !historic {
            let wall_main = Self::pick_rgb(&[(240, 239, 235), (234, 235, 236), (226, 224, 218), (236, 233, 226)], s1);
            let wall_bedroom = Self::pick_rgb(&[(232, 233, 232), (224, 228, 232), (230, 226, 220)], s2);
            let wall_kitchen = Self::pick_rgb(&[(242, 241, 238), (234, 236, 236)], s3);
            let wood = Self::pick_rgb(&[(178, 148, 112), (148, 122, 92), (112, 94, 76), (192, 166, 130)], s2);
            let cabinet = Self::pick_rgb(&[(238, 238, 235), (212, 214, 212), (76, 84, 92), (186, 166, 138)], s4);
            let worktop = Self::pick_rgb(&[(58, 60, 64), (218, 216, 210), (146, 144, 140)], s5);
            let fabric = Self::pick_rgb(&[(88, 92, 98), (138, 132, 122), (82, 96, 108), (114, 118, 112), (102, 84, 70)], s3);
            let accent = Self::pick_rgb(&[(168, 96, 68), (82, 112, 116), (178, 146, 78), (110, 122, 98)], s4);
            Self {
                wall_main,
                wall_bedroom,
                wall_kitchen,
                wall_public,
                ceiling: candy(246, 246, 244),
                trim: candy(242, 242, 238),
                door: if s5 % 3 == 0 { wood } else { candy(240, 240, 236) },
                door_wood: s5 % 3 == 0,
                floor_wood: mix(wood, candy(184, 158, 124), 0.35),
                floor_tile: Self::pick_rgb(&[(194, 192, 188), (132, 134, 138), (214, 210, 202)], s1),
                floor_public,
                bath_tile: Self::pick_rgb(&[(234, 236, 236), (216, 220, 222), (222, 218, 210)], s2),
                carpet: Self::pick_rgb(&[(186, 182, 174), (162, 166, 170), (176, 170, 160)], s3),
                wood,
                cabinet,
                worktop,
                worktop_surface: if s5 & 1 == 0 { Surface::Kerb } else { Surface::Flags },
                fabric,
                leather: s5 % 4 == 0,
                accent,
                duvet: Self::pick_rgb(&[(222, 224, 226), (206, 212, 218), (218, 212, 202), (182, 190, 186)], s1),
                curtain: Self::pick_rgb(&[(222, 220, 214), (194, 192, 186), (168, 174, 178)], s2),
                rug: Self::pick_rgb(&[(174, 168, 156), (118, 126, 134), (154, 142, 128), (134, 140, 128)], s4),
                metal: candy(188, 192, 196),
                store_frame: candy(42, 44, 48),
            }
        } else if historic {
            let wall_main = Self::pick_rgb(&[(235, 227, 210), (228, 220, 200), (214, 216, 204), (226, 216, 202)], s1);
            let wall_bedroom = Self::pick_rgb(&[(222, 218, 206), (208, 216, 206), (224, 214, 204), (210, 216, 220)], s2);
            let wall_kitchen = Self::pick_rgb(&[(236, 230, 214), (224, 226, 216)], s3);
            let wood = Self::pick_rgb(&[(138, 96, 60), (114, 78, 50), (158, 114, 72), (98, 68, 46)], s2);
            let cabinet = Self::pick_rgb(&[(232, 226, 212), (186, 196, 182), (96, 112, 124), (152, 114, 76)], s4);
            let worktop_wood = s5 % 3 == 0;
            let worktop = if worktop_wood { mix(wood, candy(166, 124, 80), 0.5) } else { Self::pick_rgb(&[(66, 64, 62), (208, 200, 184), (124, 118, 110)], s5) };
            let fabric = Self::pick_rgb(&[(104, 116, 102), (140, 88, 72), (84, 100, 118), (146, 130, 108), (118, 78, 52)], s3);
            let accent = Self::pick_rgb(&[(168, 86, 62), (182, 144, 72), (76, 108, 112), (132, 82, 92)], s4);
            Self {
                wall_main,
                wall_bedroom,
                wall_kitchen,
                wall_public,
                ceiling: candy(242, 238, 228),
                trim: candy(238, 234, 222),
                door: if s5 & 1 == 0 { wood } else { candy(238, 234, 224) },
                door_wood: s5 & 1 == 0,
                floor_wood: mix(wood, candy(154, 112, 70), 0.4),
                floor_tile: Self::pick_rgb(&[(180, 168, 148), (168, 114, 86), (134, 132, 124), (202, 190, 168)], s1),
                floor_public,
                bath_tile: Self::pick_rgb(&[(230, 230, 222), (196, 212, 206), (218, 208, 190), (196, 210, 218)], s2),
                carpet: Self::pick_rgb(&[(186, 172, 148), (164, 160, 148), (156, 168, 152)], s3),
                wood,
                cabinet,
                worktop,
                worktop_surface: if worktop_wood { Surface::Timber } else { Surface::Kerb },
                fabric,
                leather: s5 % 4 == 1,
                accent,
                duvet: Self::pick_rgb(&[(222, 214, 198), (196, 180, 166), (176, 190, 174), (186, 198, 208)], s1),
                curtain: Self::pick_rgb(&[(208, 194, 168), (144, 88, 74), (96, 114, 128), (124, 138, 114)], s2),
                rug: Self::pick_rgb(&[(138, 76, 62), (86, 102, 116), (164, 144, 114), (104, 118, 96)], s4),
                metal: candy(188, 158, 94),
                store_frame: candy(52, 46, 42),
            }
        } else {
            let wall_main = Self::pick_rgb(&[(236, 231, 220), (228, 224, 212), (218, 222, 212), (224, 220, 214)], s1);
            let wall_bedroom = Self::pick_rgb(&[(224, 226, 222), (216, 222, 226), (228, 220, 210)], s2);
            let wall_kitchen = Self::pick_rgb(&[(238, 235, 226), (226, 230, 224)], s3);
            let wood = Self::pick_rgb(&[(156, 114, 72), (132, 94, 60), (176, 138, 94)], s2);
            let cabinet = Self::pick_rgb(&[(236, 232, 222), (194, 202, 192), (104, 116, 126), (166, 130, 92)], s4);
            let worktop = Self::pick_rgb(&[(68, 70, 74), (212, 206, 194), (162, 126, 86)], s5);
            let fabric = Self::pick_rgb(&[(96, 110, 122), (142, 130, 114), (112, 124, 104), (146, 94, 74)], s3);
            let accent = Self::pick_rgb(&[(186, 100, 64), (196, 160, 76), (76, 116, 122), (124, 132, 104)], s4);
            Self {
                wall_main,
                wall_bedroom,
                wall_kitchen,
                wall_public,
                ceiling: candy(244, 242, 236),
                trim: candy(242, 240, 234),
                door: if s5 % 3 == 0 { wood } else { candy(242, 240, 234) },
                door_wood: s5 % 3 == 0,
                floor_wood: mix(wood, candy(168, 128, 86), 0.35),
                floor_tile: Self::pick_rgb(&[(188, 182, 170), (166, 122, 96), (126, 130, 134), (212, 204, 188)], s1),
                floor_public,
                bath_tile: Self::pick_rgb(&[(232, 234, 232), (196, 214, 218), (206, 218, 204), (222, 212, 194)], s2),
                carpet: Self::pick_rgb(&[(190, 178, 158), (168, 168, 164), (158, 170, 178)], s3),
                wood,
                cabinet,
                worktop,
                worktop_surface: if s5 % 3 == 2 { Surface::Timber } else { Surface::Kerb },
                fabric,
                leather: s5 % 5 == 0,
                accent,
                duvet: Self::pick_rgb(&[(214, 220, 224), (204, 184, 174), (174, 188, 174), (226, 218, 202)], s1),
                curtain: Self::pick_rgb(&[(214, 204, 182), (150, 96, 82), (98, 118, 134), (124, 140, 116)], s2),
                rug: Self::pick_rgb(&[(144, 84, 68), (84, 102, 118), (172, 156, 128), (108, 120, 100)], s4),
                metal: candy(182, 186, 190),
                store_frame: candy(48, 50, 54),
            }
        }
    }
}

pub fn inside_of(map: &MapData, p: MapVec2, z: f32) -> Option<(usize, usize)> {
    for it in &map.interiors {
        let b = &map.buildings[it.building as usize];
        let in_b = point_in_polygon(p, &b.footprint)
            || b.parts.iter().any(|pt| pt.outline.len() >= 3 && point_in_polygon(p, &pt.outline));
        if !in_b {
            continue;
        }
        let ceiling_max = b.parts.iter()
            .filter(|pt| pt.outline.len() >= 3 && point_in_polygon(p, &pt.outline))
            .map(|pt| b.base_m + pt.top_m)
            .fold(roof_height(b, p), f32::max);
        if z >= ceiling_max - 0.02 {
            continue;
        }
        let li = it.level_at(b, p, z + 0.05).or_else(|| it.levels.iter().rposition(|l| l.floor_z <= z + 0.05)).unwrap_or(0);
        return Some((it.building as usize, li));
    }
    None
}

pub(super) fn len(a: MapVec2, b: MapVec2) -> f32 {
    a.dist(b)
}

pub(super) fn step(p: MapVec2, u: MapVec2, s: f32) -> MapVec2 {
    MapVec2::new(p.x + u.x * s, p.y + u.y * s)
}

fn unit(a: MapVec2, b: MapVec2) -> MapVec2 {
    let l = len(a, b).max(1e-6);
    MapVec2::new((b.x - a.x) / l, (b.y - a.y) / l)
}

pub(super) fn left(u: MapVec2) -> MapVec2 {
    MapVec2::new(-u.y, u.x)
}

pub(super) fn along_from(a: MapVec2, p: MapVec2, u: MapVec2) -> f32 {
    (p.x - a.x) * u.x + (p.y - a.y) * u.y
}

pub(super) fn yaw(u: MapVec2) -> f32 {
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

fn quad_ao(g: &mut Geo, pts: [Vec3; 4], aos: [f32; 4], facing: Vec3) {
    let mut n = (pts[1] - pts[0]).cross(pts[2] - pts[0]);
    if n.length_squared() < 1e-12 {
        n = (pts[2] - pts[0]).cross(pts[3] - pts[0]);
    }
    if n.length_squared() < 1e-12 {
        return;
    }
    if n.dot(facing) < 0.0 {
        n = -n;
    }
    let n = n.normalize();
    let saved = g.cur[3];
    let mut ids = [0u32; 4];
    for k in 0..4 {
        g.cur[3] = aos[k];
        ids[k] = g.point(pts[k], n);
    }
    g.cur[3] = saved;
    g.quad_ids(ids);
}

fn tri_ao(g: &mut Geo, pts: [Vec3; 3], aos: [f32; 3], facing: Vec3) {
    let mut n = (pts[1] - pts[0]).cross(pts[2] - pts[0]);
    if n.length_squared() < 1e-12 {
        return;
    }
    if n.dot(facing) < 0.0 {
        n = -n;
    }
    let n = n.normalize();
    let saved = g.cur[3];
    let mut ids = [0u32; 3];
    for k in 0..3 {
        g.cur[3] = aos[k];
        ids[k] = g.point(pts[k], n);
    }
    g.cur[3] = saved;
    g.tri_ids(ids);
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
    if area.abs() < 1e-6 {
        return p.first().copied().unwrap_or(MapVec2::new(0.0, 0.0));
    }
    MapVec2::new(x / (3.0 * area), y / (3.0 * area))
}

fn well(st: &Passage) -> Vec<MapVec2> {
    let (u, w, l) = (unit(st.a, st.b), st.half_width_m + 0.02, st.length() * WELL);
    [(-0.02, w), (l, w), (l, -w), (-0.02, -w)].map(|(s, t)| step(step(st.a, u, s), left(u), t)).to_vec()
}

fn wall_ao_at(y: f32, lo: f32, hi: f32) -> f32 {
    let bot = ((y - lo) / 0.26).clamp(0.0, 1.0);
    let top = ((hi - y) / 0.24).clamp(0.0, 1.0);
    (0.68 + 0.32 * bot) * (0.74 + 0.26 * top)
}

#[allow(clippy::too_many_arguments)]
fn face(g: &mut Geo, a: MapVec2, b: MapVec2, (lo, hi): (f32, f32), holes: &[[f32; 4]], bands: &[Band], n: MapVec2, trim_c: Option<Color>, crown: bool) {
    let (u, l) = (unit(a, b), len(a, b));
    let into = Vec3::new(n.x, 0.0, -n.y);
    wall_spans(0.0, l, lo, hi, holes, |s0, s1, y0, y1| {
        let mut from = lo;
        for &(top, c, surface, var) in bands {
            let (b0, b1) = (from.max(y0), (lo + top).min(y1));
            if s1 - s0 > 0.005 && b1 - b0 > 0.005 {
                g.paint(c, surface, var);
                let mut ys = vec![b0];
                for split in [lo + 0.26, hi - 0.24] {
                    if split > b0 + 0.02 && split < b1 - 0.02 {
                        ys.push(split);
                    }
                }
                ys.push(b1);
                let (p0, p1) = (step(a, u, s0), step(a, u, s1));
                for wy in ys.windows(2) {
                    let (a0, a1) = (wall_ao_at(wy[0], lo, hi), wall_ao_at(wy[1], lo, hi));
                    quad_ao(g, [to_bevy(p0, wy[0]), to_bevy(p1, wy[0]), to_bevy(p1, wy[1]), to_bevy(p0, wy[1])], [a0, a0, a1, a1], into);
                }
            }
            from = lo + top;
        }
        if let Some(tc) = trim_c {
            if s1 - s0 > 0.04 {
                let mid = step(a, u, (s0 + s1) * 0.5);
                if (y0 - lo).abs() < 0.02 && y1 - y0 >= 0.12 {
                    g.paint(tc, Surface::Paint, 0.42);
                    g.cuboid(to_bevy(step(mid, n, 0.008), lo + 0.048), Vec3::new(s1 - s0, 0.096, 0.016), yaw(u));
                }
                if crown && (hi - y1).abs() < 0.02 && y1 - y0 >= 0.16 {
                    g.paint(tc, Surface::Paint, 0.45);
                    g.cuboid(to_bevy(step(mid, n, 0.013), hi - 0.028), Vec3::new(s1 - s0, 0.056, 0.026), yaw(u));
                }
            }
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn face_sloped(g: &mut Geo, a: MapVec2, b: MapVec2, lo: f32, top_fn: &dyn Fn(MapVec2) -> f32, holes: &[[f32; 4]], bands: &[Band], n: MapVec2, trim_c: Option<Color>) {
    let (u, l) = (unit(a, b), len(a, b));
    let into = Vec3::new(n.x, 0.0, -n.y);
    let pieces = (l / 0.65).ceil().max(1.0) as usize;
    let mut xs: Vec<f32> = (0..=pieces).map(|k| l * k as f32 / pieces as f32).collect();
    for h in holes {
        for &e in &[h[0], h[1]] {
            if e > 0.01 && e < l - 0.01 {
                xs.push(e);
            }
        }
    }
    xs.sort_by(f32::total_cmp);
    for w in xs.windows(2) {
        if w[1] - w[0] < 0.005 {
            continue;
        }
        let (p0, p1) = (step(a, u, w[0]), step(a, u, w[1]));
        let (h0, h1) = (top_fn(p0).max(lo), top_fn(p1).max(lo));
        if h0.max(h1) <= lo + 0.01 {
            continue;
        }
        let mid = (w[0] + w[1]) * 0.5;
        let min_top = h0.min(h1);
        let mut cut_ys: Vec<(f32, f32)> = holes.iter().filter(|c| c[0] < mid && c[1] > mid).map(|c| (c[2].max(lo), c[3].min(min_top))).filter(|(a, b)| b > a).collect();
        cut_ys.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut y = lo;
        for &(c0, c1) in &cut_ys {
            if c0 - y > 0.005 {
                let mut from = lo;
                for &(bt, col, surf, var) in bands {
                    let (b0, b1) = (from.max(y), (lo + bt).min(c0));
                    if b1 - b0 > 0.005 {
                        g.paint(col, surf, var);
                        let (a0, a1) = (wall_ao_at(b0, lo, min_top), wall_ao_at(b1, lo, min_top));
                        quad_ao(g, [to_bevy(p0, b0), to_bevy(p1, b0), to_bevy(p1, b1), to_bevy(p0, b1)], [a0, a0, a1, a1], into);
                    }
                    from = lo + bt;
                }
            }
            y = y.max(c1);
        }
        if h0 > y + 0.005 || h1 > y + 0.005 {
            let (col, surf, var) = bands.last().map_or((candy(236, 232, 224), Surface::Render, 0.0), |b| (b.1, b.2, b.3));
            g.paint(col, surf, var);
            let (y0_hi, y1_hi) = (h0.max(y), h1.max(y));
            let a_bot = wall_ao_at(y, lo, h0.max(h1));
            quad_ao(g, [to_bevy(p0, y), to_bevy(p1, y), to_bevy(p1, y1_hi), to_bevy(p0, y0_hi)], [a_bot, a_bot, 0.74, 0.74], into);
        }
        if let Some(tc) = trim_c {
            if cut_ys.first().is_none_or(|c| c.0 > lo + 0.12) && min_top > lo + 0.14 {
                g.paint(tc, Surface::Paint, 0.42);
                g.cuboid(to_bevy(step(lerp(p0, p1, 0.5), n, 0.008), lo + 0.048), Vec3::new(w[1] - w[0], 0.096, 0.016), yaw(u));
            }
        }
    }
}

fn emit_capped_tri(g: &mut Geo, [a, b, c]: [MapVec2; 3], z_fn: &dyn Fn(MapVec2) -> f32, cap: f32, floor: f32) {
    let raw = [z_fn(a), z_fn(b), z_fn(c)];
    let pts = [a, b, c];
    let above: Vec<usize> = (0..3).filter(|&i| raw[i] > cap + 0.005).collect();
    let emit = |g: &mut Geo, p: [MapVec2; 3], z: [f32; 3]| {
        let v = [0, 1, 2].map(|i| to_bevy(p[i], z[i].min(cap).max(floor)));
        g.tri(v[0], v[1], v[2], Vec3::NEG_Y);
    };
    if above.is_empty() || above.len() == 3 {
        emit(g, pts, raw);
        return;
    }
    let solo = if above.len() == 1 { above[0] } else { (0..3).find(|i| !above.contains(i)).unwrap() };
    let (i1, i2) = ((solo + 1) % 3, (solo + 2) % 3);
    let t1 = ((cap - raw[solo]) / (raw[i1] - raw[solo])).clamp(0.0, 1.0);
    let t2 = ((cap - raw[solo]) / (raw[i2] - raw[solo])).clamp(0.0, 1.0);
    let (q1, q2) = (lerp(pts[solo], pts[i1], t1), lerp(pts[solo], pts[i2], t2));
    emit(g, [pts[solo], q1, q2], [raw[solo], cap, cap]);
    emit(g, [q1, pts[i1], pts[i2]], [cap, raw[i1], raw[i2]]);
    emit(g, [q1, pts[i2], q2], [cap, raw[i2], cap]);
}

pub(super) struct House<'a> {
    pub(super) it: &'a Interior,
    pub(super) b: &'a Building,
    pub(super) bi: usize,
    pub(super) inner: Vec<MapVec2>,
    pub(super) grain: f32,
    pub(super) fa: Facade,
    pub(super) palette: Palette,
}

impl<'a> House<'a> {
    fn new(map: &'a MapData, it: &'a Interior, bi: usize) -> Self {
        let b = &map.buildings[bi];
        let foot = &b.footprint;
        let n = foot.len();
        let longest = (0..n).map(|i| (foot[i], foot[(i + 1) % n])).max_by(|p, q| len(p.0, p.1).total_cmp(&len(q.0, q.1))).unwrap_or((foot[0], foot[0]));
        let seed = crate::world_mesh::building_seed(centroid(foot), bi);
        let (wall_c, _, _) = crate::world_mesh::building_paint(b, bi);
        let fa = vernacular::facade(b, map, wall_c, seed >> 2);
        let e = era(b, map);
        let store = map.stores_in(bi).first().map(|s| s.category);
        let palette = Palette::for_building(b, e, store, seed);
        House { it, b, bi, inner: outset(foot, -sim::map::OUTER_WALL_M), grain: along(longest.1.x - longest.0.x, longest.1.y - longest.0.y), fa, palette }
    }

    fn shells_for(&self, l: &Level) -> Vec<(Vec<MapVec2>, Vec<MapVec2>)> {
        let (rel_fz, rel_cz) = (l.floor_z - self.b.base_m, l.ceiling_z - self.b.base_m);
        let active_parts: Vec<&sim::map::BuildingPart> = self
            .b
            .parts
            .iter()
            .filter(|pt| pt.outline.len() >= 3 && sim::map::signed_area(&pt.outline).abs() >= 12.0 && self.b.part_covers_level(pt, rel_fz, rel_cz))
            .collect();
        let main_active = !(l.kind == LevelKind::Storey && rel_fz + 1.4 > self.b.height && !active_parts.is_empty());
        let mut shells = Vec::new();
        if main_active || active_parts.is_empty() {
            shells.push((self.b.footprint.clone(), self.inner.clone()));
        }
        for pt in active_parts {
            let extends = !main_active || pt.outline.iter().any(|&q| !point_in_polygon(q, &self.b.footprint));
            if extends {
                let pin = outset(&pt.outline, -sim::map::OUTER_WALL_M);
                if pin.len() >= 3 {
                    shells.push((pt.outline.clone(), pin));
                }
            }
        }
        shells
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

    fn roof_attic(&self, g: &mut Geo, fz: f32) {
        let b = self.b;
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
        g.paint(tone(&look::FENCE_WOOD, 0.5), Surface::Timber, 0.15);
        for (i, j) in (0..(reach * 2.0 / 0.8) as usize).flat_map(|i| (0..(reach * 2.0 / 0.5) as usize).map(move |j| (i, j))) {
            let at = |dj: usize| step(step(mid, along, i as f32 * 0.8 - reach), left(along), (j + dj) as f32 * 0.5 - reach);
            let (p, q) = (under(at(0)) - Vec3::Y * 0.07, under(at(1)) - Vec3::Y * 0.07);
            if point_in_polygon(at(0), &self.inner) && point_in_polygon(at(1), &self.inner) && p.y.min(q.y) > fz + 0.1 {
                g.taper(p, q - p, p.distance(q), 0.045, 0.045, 4);
            }
        }
    }

    pub(super) fn pick(&self, salt: u32, n: usize) -> usize {
        sim::map::vary(self.bi as f32 * 1.7, salt as f32 * 2.3, 911 + salt) as usize % n
    }

    pub(super) fn gap(&self, li: usize, p: MapVec2) -> f32 {
        let shells = self.shells_for(&self.it.levels[li]);
        let outer = shells
            .iter()
            .map(|(_, inner)| {
                let d = sim::map::dist_to_boundary(inner, p);
                if point_in_polygon(p, inner) { d } else { -d }
            })
            .fold(f32::NEG_INFINITY, f32::max);
        self.it.walls.iter().filter(|w| w.level as usize == li).map(|w| dist_seg(p, w.a, w.b) - INNER_WALL_HALF_M).fold(outer, f32::min)
    }

    fn edge_in(&self, shells: &[(Vec<MapVec2>, Vec<MapVec2>)], p: MapVec2) -> (usize, usize, MapVec2, MapVec2, MapVec2) {
        let mut best = (0usize, 0usize, f32::INFINITY);
        for (si, (_, inner)) in shells.iter().enumerate() {
            let n = inner.len();
            for i in 0..n {
                let d = dist_seg(p, inner[i], inner[(i + 1) % n]);
                if d < best.2 {
                    best = (si, i, d);
                }
            }
        }
        let inner = &shells[best.0].1;
        let (a, c) = (inner[best.1], inner[(best.1 + 1) % inner.len()]);
        let (u, s) = (unit(a, c), turn(inner));
        (best.0, best.1, step(a, u, along_from(a, p, u).clamp(0.0, len(a, c))), u, MapVec2::new(-u.y * s, u.x * s))
    }

    pub(super) fn room(&self, li: usize, p: MapVec2) -> Option<(usize, &Room)> {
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
            RoomKind::Bedroom if self.pick(3, 3) > 0 => (shade(self.palette.carpet, 0.94 + (ri % 3) as f32 * 0.04), Surface::Carpet, 0.0),
            RoomKind::Living | RoomKind::Dining | RoomKind::Hall | RoomKind::Office | RoomKind::Storage | RoomKind::Bedroom => (self.palette.floor_wood, Surface::Floorboards, self.grain),
            RoomKind::Kitchen | RoomKind::Utility => (self.palette.floor_tile, Surface::Tiles, self.grain),
            RoomKind::Bathroom => (self.palette.bath_tile, Surface::Ceramic, self.grain),
            RoomKind::Public => (self.palette.floor_public, Surface::Tiles, self.grain),
            RoomKind::GarageBay | RoomKind::Basement | RoomKind::Back => (candy(150, 148, 144), Surface::Concrete, 0.0),
            RoomKind::Crawlspace => (candy(120, 96, 76), Surface::Soil, 0.0),
            RoomKind::Attic => (tone(&look::FENCE_WOOD, 0.75), Surface::Boards, 0.5),
        }
    }

    fn bands(&self, l: &Level, room: Option<(usize, &Room)>) -> Vec<Band> {
        let plaster = |c: Color| vec![(0.10, self.palette.trim, Surface::Paint, 0.42), (f32::INFINITY, c, Surface::Render, 0.0)];
        match (l.kind, room.map(|(ri, r)| (ri, r.kind))) {
            (LevelKind::Storey, Some((_, RoomKind::Bathroom))) => {
                let tile = self.palette.bath_tile;
                vec![(0.12, shade(tile, 0.82), Surface::Ceramic, 0.0), (1.25, tile, Surface::Ceramic, 0.0), (f32::INFINITY, self.palette.wall_kitchen, Surface::Render, 0.0)]
            }
            (LevelKind::Storey, Some((ri, RoomKind::Bedroom))) => {
                let tint = if ri % 2 == 0 { self.palette.wall_bedroom } else { mix(self.palette.wall_bedroom, self.palette.wall_main, 0.45) };
                plaster(tint)
            }
            (LevelKind::Storey, Some((_, RoomKind::Kitchen | RoomKind::Utility))) => plaster(self.palette.wall_kitchen),
            (LevelKind::Storey, Some((_, RoomKind::Public))) => plaster(self.palette.wall_public),
            (LevelKind::Storey, Some((_, RoomKind::GarageBay | RoomKind::Back))) => vec![(f32::INFINITY, candy(204, 202, 196), Surface::Render, 0.0)],
            (LevelKind::Storey, _) => plaster(self.palette.wall_main),
            _ => vec![(f32::INFINITY, candy(170, 168, 162), Surface::Concrete, 0.0)],
        }
    }

    fn rug(&self, g: &mut Geo, li: usize, rect: &[MapVec2], y: f32, colours: (Color, Color)) -> Option<Vec<MapVec2>> {
        let (_, room) = self.room(li, lerp(rect[0], rect[2], 0.5))?;
        let part = clip_convex(&outset(&room.outline, -0.08), rect);
        if part.len() < 3 {
            return None;
        }
        g.paint(colours.0, Surface::Carpet, 0.0);
        flat(g, &part, y + 0.012, Vec3::Y);
        let inner = outset(&part, -0.10);
        if inner.len() >= 3 {
            g.paint(colours.1, Surface::Carpet, 0.0);
            flat(g, &inner, y + 0.016, Vec3::Y);
        }
        Some(part)
    }

    #[allow(clippy::too_many_arguments)]
    fn window(&self, out: &mut Build, (q, u, n): (MapVec2, MapVec2, MapVec2), (half, depth, y0, y1): (f32, f32, f32, f32), ri: Option<usize>, floor: f32, open: Option<f32>, storefront: bool) {
        let at = |s: f32, t: f32, y: f32| to_bevy(step(step(q, u, s), n, t), y);
        let (mid, tall, wide, yaw) = ((y0 + y1) * 0.5, y1 - y0, half * 2.0, yaw(u));
        let raised = if storefront { 0.0 } else { open.map_or(0.0, |gap| gap.clamp(0.15, tall * 0.5 - 0.06)) };
        let g = &mut out.g;
        if storefront {
            g.paint(self.palette.store_frame, Surface::Metal, 0.15);
            for s in [-1.0, 1.0] {
                g.cuboid(at(s * (half + 0.025), -depth * 0.5, mid), Vec3::new(0.05, tall + 0.06, depth + 0.02), yaw);
            }
            g.cuboid(at(0.0, -depth * 0.5, y1 + 0.025), Vec3::new(wide + 0.1, 0.05, depth + 0.02), yaw);
            g.cuboid(at(0.0, -depth * 0.5, y0 - 0.025), Vec3::new(wide + 0.1, 0.05, depth + 0.04), yaw);
            if wide > 2.6 {
                let cols = (wide / 1.5).round().max(2.0) as usize;
                for k in 1..cols {
                    let s = -half + wide * k as f32 / cols as f32;
                    g.cuboid(at(s, 0.03 - depth, mid), Vec3::new(0.04, tall, 0.04), yaw);
                }
            }
            if tall > 2.3 {
                g.cuboid(at(0.0, 0.03 - depth, y1 - 0.42), Vec3::new(wide, 0.04, 0.04), yaw);
            }
            out.glass.paint(Color::srgba(0.84, 0.92, 0.96, 0.22), Surface::Glass, 0.02);
            out.glass.quad(at(-half, 0.03 - depth, y0), at(half, 0.03 - depth, y0), at(half, 0.03 - depth, y1), at(-half, 0.03 - depth, y1), Vec3::new(n.x, 0.0, -n.y));
            return;
        }
        g.paint(self.palette.trim, Surface::Paint, 0.42);
        for s in [-1.0, 1.0] {
            g.cuboid(at(s * (half + 0.01), -depth * 0.5, mid), Vec3::new(0.02, tall, depth), yaw);
            g.cuboid(at(s * (half + 0.035), 0.01, mid), Vec3::new(0.07, tall + 0.14, 0.02), yaw);
        }
        g.cuboid(at(0.0, -depth * 0.5, y1 + 0.01), Vec3::new(wide + 0.04, 0.02, depth), yaw);
        g.cuboid(at(0.0, 0.01, y1 + 0.035), Vec3::new(wide + 0.14, 0.07, 0.02), yaw);
        g.cuboid(at(0.0, 0.03 - depth * 0.5, y0 - 0.02), Vec3::new(wide + 0.14, 0.04, depth + 0.06), yaw);
        g.paint(self.fa.frame, Surface::Paint, 0.45);
        let (pc, pr) = if tall < 0.9 { (1, 1) } else { self.fa.panes };
        for c in 1..pc {
            let s = -half + wide * c as f32 / pc as f32;
            g.cuboid(at(s, 0.03 - depth, (y0 + raised + y1) * 0.5), Vec3::new(0.024, tall - raised, 0.028), yaw);
        }
        for r in 1..pr {
            let y = y0 + tall * r as f32 / pr as f32;
            if y > y0 + raised + 0.05 {
                let bh = if pr == 2 { 0.048 } else { 0.024 };
                g.cuboid(at(0.0, 0.03 - depth, y), Vec3::new(wide, bh, 0.032), yaw);
            }
        }
        if raised > 0.0 {
            g.cuboid(at(0.0, 0.07 - depth, mid + raised), Vec3::new(wide, 0.045, 0.035), yaw);
            g.cuboid(at(0.0, 0.07 - depth, y0 + raised), Vec3::new(wide, 0.06, 0.035), yaw);
            for s in [-1.0, 1.0] {
                g.cuboid(at(s * (half - 0.02), 0.07 - depth, y0 + raised + tall * 0.25), Vec3::new(0.04, tall * 0.5, 0.035), yaw);
            }
        }
        out.glass.paint(Color::srgba(0.78, 0.9, 0.97, 0.26), Surface::Glass, 0.02);
        for (t, low, high) in [(0.03, mid, y1), (0.07, y0 + raised, mid + raised)] {
            out.glass.quad(at(-half, t - depth, low), at(half, t - depth, low), at(half, t - depth, high), at(-half, t - depth, high), Vec3::new(n.x, 0.0, -n.y));
        }
        match ri.map(|ri| (ri, self.it.rooms[ri].kind)) {
            Some((ri, RoomKind::Living | RoomKind::Dining | RoomKind::Bedroom | RoomKind::Office)) => {
                let cloth = shade(self.palette.curtain, 0.92 + (ri % 3) as f32 * 0.05);
                let low = floor + 0.03;
                let rod_y = y1 + 0.16;
                g.paint(candy(54, 50, 46), Surface::Metal, 0.2);
                g.cuboid(at(0.0, 0.075, rod_y), Vec3::new(wide + 0.78, 0.022, 0.022), yaw);
                for s in [-1.0, 1.0] {
                    g.blob(at(s * (half + 0.40), 0.075, rod_y), Vec3::splat(0.026), 8);
                    g.cuboid(at(s * (half + 0.28), 0.04, rod_y), Vec3::new(0.02, 0.02, 0.08), yaw);
                }
                let pleats = 6;
                for (s, k) in [-1.0, 1.0].into_iter().flat_map(|s| (0..pleats).map(move |k| (s, k))) {
                    let wave = (k as f32 * 1.15).sin();
                    g.paint(shade(cloth, 0.90 + 0.12 * wave), Surface::Fabric, 0.0);
                    let px = s * (half + 0.30 - k as f32 * 0.068);
                    let pt = 0.062 + 0.024 * wave;
                    g.cuboid(at(px, pt, (low + rod_y - 0.02) * 0.5), Vec3::new(0.082, rod_y - 0.02 - low, 0.036), yaw);
                }
            }
            Some((_, RoomKind::Kitchen | RoomKind::Bathroom | RoomKind::Utility)) => {
                g.paint(self.palette.trim, Surface::Paint, 0.45);
                g.cuboid(at(0.0, -0.03, y1 - 0.02), Vec3::new(wide - 0.01, 0.035, 0.04), yaw);
                g.paint(candy(232, 228, 220), Surface::Fabric, 0.0);
                for k in 0..4 {
                    g.cuboid(at(0.0, -0.035 + (k % 2) as f32 * 0.008, y1 - 0.06 - k as f32 * 0.055), Vec3::new(wide - 0.02, 0.052, 0.012), yaw);
                }
            }
            _ => {}
        }
    }

    fn door(&self, g: &mut Geo, m: MapVec2, u: MapVec2, (half, thick): (f32, f32), (fz, top): (f32, f32), leaf: Option<(f32, MapVec2, MapVec2, Color, bool)>) {
        let at = |s: f32, t: f32, y: f32| to_bevy(step(step(m, u, s), left(u), t), y);
        let yaw = yaw(u);
        g.paint(self.palette.trim, Surface::Paint, 0.42);
        for s in [-1.0, 1.0] {
            g.cuboid(at(s * (half + 0.03), 0.0, (fz + top + 0.06) * 0.5), Vec3::new(0.06, top + 0.06 - fz, thick + 0.04), yaw);
        }
        g.cuboid(at(0.0, 0.0, top + 0.03), Vec3::new(half * 2.0 + 0.12, 0.06, thick + 0.04), yaw);
        let Some((gap, m, u, colour, wood)) = leaf else { return };
        let at = |s: f32, t: f32, y: f32| to_bevy(step(step(m, u, s), left(u), t), y);
        let (low, yaw) = (fz + gap, self::yaw(u));
        let (surf, var) = if wood { (Surface::Timber, 0.15) } else { (Surface::Paint, 0.42) };
        g.paint(colour, surf, var);
        g.cuboid(at(0.0, 0.0, (low + top) * 0.5), Vec3::new(half * 2.0 - 0.01, top - low, 0.04), yaw);
        g.paint(shade(colour, 0.90), surf, var);
        for (y, tall) in [(0.52, 0.72), (1.42, 0.88)] {
            g.cuboid(at(0.0, 0.0, fz + y), Vec3::new(half * 2.0 - 0.26, tall, 0.048), yaw);
        }
        g.paint(self.palette.metal, Surface::Chrome, 0.18);
        for t in [-0.045, 0.045] {
            g.blob(at(half - 0.09, t, fz + 1.0), Vec3::splat(0.026), 8);
        }
    }

    fn stairs(&self, g: &mut Geo, li: usize, st: &Passage) {
        let steps = ((st.rise_m / 0.18).round() as usize).max(2);
        let (u, run, wide) = (unit(st.a, st.b), st.length() * WELL / steps as f32, st.half_width_m * 2.0);
        for k in 0..steps {
            let (top, m) = (st.floor_at((k + 1) as f32 / steps as f32), step(st.a, u, (k as f32 + 0.5) * run));
            g.paint(self.palette.trim, Surface::Paint, 0.44);
            g.cuboid(to_bevy(m, (st.bottom_z + top - 0.03) * 0.5), Vec3::new(run, top - 0.03 - st.bottom_z, wide), yaw(u));
            g.paint(shade(self.palette.floor_wood, 0.88), Surface::Timber, 0.75);
            g.cuboid(to_bevy(step(m, u, -0.015), top - 0.015), Vec3::new(run + 0.03, 0.03, wide), yaw(u));
        }
        for side in [-1.0, 1.0] {
            let on = |s: f32, y: f32| to_bevy(step(step(st.a, u, s), left(u), side * (st.half_width_m - 0.04)), y);
            if self.gap(li, step(lerp(st.a, st.b, 0.3), left(u), side * (st.half_width_m + 0.12))) < 0.1 {
                continue;
            }
            let (end, high) = (st.length() * WELL, st.floor_at(1.0) + 0.95);
            g.paint(shade(self.palette.wood, 0.78), Surface::Timber, 0.15);
            g.taper(on(0.05, st.bottom_z + 0.95), on(end, high) - on(0.05, st.bottom_z + 0.95), on(end, high).distance(on(0.05, st.bottom_z + 0.95)), 0.03, 0.03, 6);
            g.cuboid(on(0.05, st.bottom_z + 0.5), Vec3::new(0.08, 1.0, 0.08), yaw(u));
            g.paint(self.palette.trim, Surface::Paint, 0.42);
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
        let warm = Color::srgb(1.0, 0.87, 0.68);
        g.paint(warm, Surface::Glow, 0.5);
        let (drop, cord) = match room.kind {
            RoomKind::Living | RoomKind::Dining | RoomKind::Bedroom | RoomKind::Hall | RoomKind::Office | RoomKind::Public => {
                g.lathe(to_bevy(p, top - 0.50), &[(0.22, 0.0), (0.18, 0.11), (0.08, 0.19)], 12);
                (0.50, 0.32)
            }
            RoomKind::Kitchen | RoomKind::Bathroom | RoomKind::Utility => {
                g.lathe(to_bevy(p, top - 0.09), &[(0.0, 0.0), (0.12, 0.03), (0.17, 0.09)], 12);
                (0.09, 0.01)
            }
            _ => {
                g.blob(to_bevy(p, top - 0.3), Vec3::new(0.045, 0.06, 0.045), 6);
                (0.3, 0.25)
            }
        };
        g.paint(self.palette.metal, Surface::Chrome, 0.22);
        g.cuboid(to_bevy(p, top - cord * 0.5), Vec3::new(0.015, cord, 0.015), 0.0);
        g.lathe(to_bevy(p, top - 0.025), &[(0.06, 0.0), (0.06, 0.025)], 10);
        out.lamps.push(Lamp { level: li, room: ri, at: to_bevy(p, top - drop - 0.12), colour: warm, lumens: LAMP_LM * (area / 14.0).clamp(1.0, 3.0), range: (hi.x - lo.x).hypot(hi.y - lo.y) + 2.0, fixture: Some(windowless) });
    }

    fn plant(&self, g: &mut Geo, li: usize, room: &Room, fz: f32) {
        let clear = |p: &MapVec2| {
            let ways = self.it.passages.iter().filter(|w| !w.kind.is_hidden() && (w.bottom_z - fz).abs() < 1.0);
            point_in_polygon(*p, &room.outline) && self.gap(li, *p) > 0.28 && !self.it.furniture.iter().any(|f| f.level as usize == li && len(f.centre, *p) < f.half.x.max(f.half.y) + 0.45) && !ways.into_iter().any(|w| dist_seg(*p, w.a, w.b) < 1.1)
        };
        let c = centroid(&room.outline);
        let Some(p) = room.outline.iter().map(|&q| step(q, unit(q, c), 0.75)).find(clear) else { return };
        g.paint(c3([(182, 98, 66), (232, 228, 218), (74, 80, 86)][self.pick(12, 3)]), Surface::Ceramic, 0.0);
        g.lathe(to_bevy(p, fz + 0.008), &[(0.13, 0.0), (0.18, 0.30), (0.19, 0.34)], 10);
        g.paint(candy(96, 70, 48), Surface::Timber, 0.15);
        g.taper(to_bevy(p, fz + 0.31), Vec3::Y, 0.5, 0.025, 0.015, 6);
        g.paint(candy(62, 110, 60), Surface::Foliage, 0.0);
        for (x, y, z, r) in [(0.0, 0.96, 0.0, 0.3), (0.16, 0.73, 0.08, 0.22), (-0.14, 0.79, -0.1, 0.24), (0.02, 1.26, 0.04, 0.2)] {
            g.blob(to_bevy(p, fz + y) + Vec3::new(x, 0.0, z), Vec3::new(r, r * 0.8, r), 6);
        }
    }
}

fn contact_shadow(g: &mut Geo, room: &Room, f: &Furniture, y: f32, col: Color, surf: Surface, var: f32) {
    let (u, v) = (f.along, left(f.along));
    let (hx, hy) = (f.half.x, f.half.y);
    let pad = if f.kind.open_under() { 0.14 } else { 0.19 };
    let ao_in = if f.kind.open_under() { 0.62 } else { 0.42 };
    let inner = [(-hx, -hy), (hx, -hy), (hx, hy), (-hx, hy)].map(|(s, t)| step(step(f.centre, u, s), v, t));
    let outer = [(-hx - pad, -hy - pad), (hx + pad, -hy - pad), (hx + pad, hy + pad), (-hx - pad, hy + pad)].map(|(s, t)| step(step(f.centre, u, s), v, t));
    let clip = outset(&room.outline, -0.02);
    if clip.len() < 3 {
        return;
    }
    let ao_of = |p: MapVec2| {
        let d = MapVec2::new(p.x - f.centre.x, p.y - f.centre.y);
        let (dx, dy) = ((d.x * u.x + d.y * u.y).abs() - hx, (d.x * v.x + d.y * v.y).abs() - hy);
        let dist = dx.max(0.0).hypot(dy.max(0.0));
        let t = (dist / pad).clamp(0.0, 1.0);
        let s = t * t * (3.0 - 2.0 * t);
        ao_in + (1.0 - ao_in) * s
    };
    g.paint(col, surf, var);
    let core = clip_convex(&clip, &inner);
    for [a, b, c] in triangulate(&core) {
        tri_ao(g, [to_bevy(a, y), to_bevy(b, y), to_bevy(c, y)], [ao_in, ao_in, ao_in], Vec3::Y);
    }
    for i in 0..4 {
        let j = (i + 1) % 4;
        let trap = [inner[i], inner[j], outer[j], outer[i]];
        let clipped = clip_convex(&clip, &trap);
        for [a, b, c] in triangulate(&clipped) {
            tri_ao(g, [to_bevy(a, y), to_bevy(b, y), to_bevy(c, y)], [ao_of(a), ao_of(b), ao_of(c)], Vec3::Y);
        }
    }
}

fn interior_geo(map: &MapData, bi: usize, glazed: &dyn Fn(usize) -> bool) -> Build {
    let mut out = Build::default();
    let Some(it) = map.interior_of(bi) else { return out };
    let b = &map.buildings[bi];
    let h = House::new(map, it, bi);
    let plan = b.level_plan();
    let ceil_band = [(f32::INFINITY, h.palette.ceiling, Surface::Render, 0.0)];
    let stairs = || it.passages.iter().filter(|p| p.kind == PassageKind::Stair);
    let mut storey_idx = 0usize;
    for (li, l) in it.levels.iter().enumerate() {
        let (fz, ceil) = (l.floor_z, l.ceiling_z);
        let top = (fz + DOOR_TOP_M).min(ceil);
        let is_storey = l.kind == LevelKind::Storey;
        let band_in_roof = if is_storey {
            let v = plan.storeys.get(storey_idx).is_some_and(|s| s.in_roof);
            storey_idx += 1;
            v
        } else {
            false
        };
        let shells = h.shells_for(l);
        let (rel_fz, rel_cz) = (fz - b.base_m, ceil - b.base_m);
        let part_covers = |p: MapVec2| {
            b.parts.iter().any(|pt| pt.outline.len() >= 3 && b.part_covers_level(pt, rel_fz, rel_cz) && point_in_polygon(p, &pt.outline))
        };
        let sloped_storey = is_storey
            && (band_in_roof
                || (rel_cz > b.height - ROOF_THICK_M + 0.05 && !b.parts.iter().any(|pt| b.part_covers_level(pt, rel_fz, rel_cz))));
        let ceiling_at = |p: MapVec2| {
            if sloped_storey && !part_covers(p) {
                (roof_height(b, p) - ROOF_THICK_M).min(ceil).max(fz)
            } else {
                ceil
            }
        };
        let rising: Vec<&Passage> = stairs().filter(|p| (p.bottom_z - fz).abs() < 0.05).collect();
        let arriving: Vec<Vec<MapVec2>> = stairs().filter(|p| (p.floor_at(1.0) - fz).abs() < 0.05).map(well).collect();
        for (outer_poly, _) in &shells {
            for part in holed(outer_poly, &arriving) {
                for [a, bq, c] in triangulate(&part) {
                    let mid = MapVec2::new((a.x + bq.x + c.x) / 3.0, (a.y + bq.y + c.y) / 3.0);
                    out.within(h.near(li, mid), None).paint(shade(h.palette.floor_wood, 0.72), Surface::Floorboards, h.grain);
                    out.g.tri(to_bevy(a, fz + 0.002), to_bevy(bq, fz + 0.002), to_bevy(c, fz + 0.002), Vec3::Y);
                }
            }
        }
        let rooms = || it.rooms.iter().enumerate().filter(|(_, r)| r.level as usize == li);
        for (ri, rm) in rooms() {
            let (c, surface, variant) = h.floor(rm.kind, ri);
            out.within(Some(ri), None).paint(c, surface, variant);
            for part in holed(&outset(&rm.outline, -0.02), &arriving) {
                flat(&mut out.g, &part, fz + 0.006, Vec3::Y);
            }
        }
        let outer: Vec<(&Passage, usize, usize, MapVec2, MapVec2, MapVec2, f32)> = it
            .passages
            .iter()
            .filter(|p| matches!(p.kind, PassageKind::DoorGap | PassageKind::OpenDoor | PassageKind::CatFlap) && is_storey && (p.bottom_z - fz).abs() < 0.3)
            .filter(|p| !it.passages.iter().any(|g| g.kind == PassageKind::GarageDoorGap && len(g.a, p.a) < 0.1))
            .map(|p| {
                let (si, i, at, u, inward) = h.edge_in(&shells, p.b);
                let inner = &shells[si].1;
                (p, si, i, at, u, inward, crate::buildings::DOORWAY_HALF.min(len(inner[i], inner[(i + 1) % inner.len()]) * 0.5))
            })
            .collect();
        let mut holes: Vec<Vec<Vec<[f32; 4]>>> = shells.iter().map(|(_, inner)| vec![Vec::new(); inner.len()]).collect();
        for &(_, si, i, at, u, _, half) in outer.iter().filter(|d| d.0.kind == PassageKind::OpenDoor) {
            let s = along_from(shells[si].1[i], at, u);
            holes[si][i].push([s - half, s + half, fz, top]);
        }
        let mut daylit = Vec::new();
        for (_, w) in it.windows.iter().enumerate().filter(|(wi, w)| w.level as usize == li && glazed(*wi)) {
            let mid = lerp(w.a, w.b, 0.5);
            let (si, i, q, u, inward) = h.edge_in(&shells, mid);
            let local_ceil = ceiling_at(q);
            let (half, y0, y1) = (len(w.a, w.b) * 0.5, w.sill_z.max(fz + 0.05), w.top_z.min(local_ceil - 0.05));
            let ri = h.near(li, step(q, inward, 0.4));
            if !is_storey || y1 - y0 < 0.2 {
                out.within(ri, None).paint(sw(&look::SKY_HORIZON), Surface::Sky, 0.0);
                out.g.cuboid(to_bevy(q, (y0 + y1) * 0.5), Vec3::new(half * 2.0, (y1 - y0).max(0.15), 0.03), yaw(u));
                continue;
            }
            let s = along_from(shells[si].1[i], q, u);
            holes[si][i].push([s - half, s + half, y0, y1]);
            out.within(ri, None);
            h.window(&mut out, (q, u, inward), (half, len(q, mid), y0, y1), ri, fz, ajar(it, w).map(|p| p.headroom_m), w.is_storefront(fz));
            daylit.extend(ri);
            out.lamps.extend(ri.map(|room| Lamp { level: li, room, at: to_bevy(step(q, inward, 0.7), (y0 + y1) * 0.5), colour: Color::srgb(1.0, 0.97, 0.92), lumens: DAYLIGHT_LM * (half * 2.0 * (y1 - y0)).min(2.2), range: 10.0, fixture: None }));
        }
        if l.kind == LevelKind::Attic {
            out.within(h.near(li, centroid(&h.inner)), None).paint(tone(&look::FENCE_WOOD, 0.7), Surface::Boards, 0.5);
            h.roof_attic(&mut out.g, fz);
        } else {
            let wells: Vec<Vec<MapVec2>> = rising.iter().map(|s| well(s)).collect();
            if sloped_storey {
                let roof_polys: Vec<Vec<MapVec2>> = if !b.roof_faces.is_empty() {
                    b.roof_faces.iter().filter(|f| f.vertices.len() >= 3).map(|f| f.vertices.iter().map(|v| MapVec2::new(v[0], v[1])).collect()).collect()
                } else if let Some(r) = sim::map::pitched_roof(b) {
                    r.faces()
                } else {
                    vec![h.inner.clone()]
                };
                let z_raw = |p: MapVec2| roof_height(b, p) - ROOF_THICK_M;
                for (_, inner) in &shells {
                    for part in holed(inner, &wells) {
                        for rf in &roof_polys {
                            let clipped = clip_convex(&part, rf);
                            for tri in triangulate(&clipped) {
                                let mid = MapVec2::new((tri[0].x + tri[1].x + tri[2].x) / 3.0, (tri[0].y + tri[1].y + tri[2].y) / 3.0);
                                let ri = h.near(li, mid);
                                let g = out.within(ri, None);
                                g.paint(h.palette.ceiling, Surface::Render, 0.0);
                                emit_capped_tri(g, tri, &z_raw, ceil, fz);
                            }
                        }
                    }
                }
            } else {
                for (_, inner) in &shells {
                    for part in holed(inner, &wells) {
                        for [a, bq, c] in triangulate(&part) {
                            let mid = MapVec2::new((a.x + bq.x + c.x) / 3.0, (a.y + bq.y + c.y) / 3.0);
                            let ri = h.near(li, mid);
                            let g = out.within(ri, None);
                            if is_storey {
                                g.paint(h.palette.ceiling, Surface::Render, 0.0);
                            } else {
                                g.paint(tone(&look::FENCE_WOOD, 0.8), Surface::Boards, 0.5);
                            }
                            g.tri(to_bevy(a, ceil - 0.002), to_bevy(bq, ceil - 0.002), to_bevy(c, ceil - 0.002), Vec3::NEG_Y);
                        }
                    }
                }
                for (ri, rm) in rooms() {
                    let g = out.within(Some(ri), None);
                    if rm.kind == RoomKind::GarageBay || !is_storey {
                        g.paint(tone(&look::FENCE_WOOD, 0.8), Surface::Boards, 0.5);
                    } else {
                        g.paint(h.palette.ceiling, Surface::Render, 0.0);
                    }
                    for part in holed(&rm.outline, &wells) {
                        flat(g, &part, ceil - 0.006, Vec3::NEG_Y);
                    }
                }
            }
            for (st, w) in rising.iter().zip(&wells) {
                let (lower, upper) = h.flight(st);
                out.within(lower, upper);
                for i in 0..4 {
                    let (a, c) = (w[i], w[(i + 1) % 4]);
                    face(&mut out.g, a, c, (ceil - 0.002, st.floor_at(1.0) + 0.006), &[], &ceil_band, unit(lerp(a, c, 0.5), lerp(w[0], w[2], 0.5)), None, false);
                }
            }
            for (si, (_, inner)) in shells.iter().enumerate() {
                let sn = inner.len();
                let s = turn(inner);
                for i in 0..sn {
                    let (a, c) = (inner[i], inner[(i + 1) % sn]);
                    let u = unit(a, c);
                    let inward = MapVec2::new(-u.y * s, u.x * s);
                    if si > 0 && point_in_polygon(lerp(a, c, 0.5), &h.inner) && sim::map::dist_to_boundary(&h.inner, lerp(a, c, 0.5)) > 0.35 {
                        continue;
                    }
                    holes[si][i].sort_by(|p, q| p[0].total_cmp(&q[0]));
                    for w in h.breaks(li, a, c, 0.5).windows(2) {
                        let shifted: Vec<[f32; 4]> = holes[si][i].iter().map(|o| [o[0] - w[0], o[1] - w[0], o[2], o[3]]).collect();
                        let within = step(step(a, u, (w[0] + w[1]) * 0.5), inward, 0.4);
                        let rm = h.room(li, within);
                        let habitable = is_storey && !matches!(rm.map(|(_, r)| r.kind), Some(RoomKind::GarageBay | RoomKind::Back | RoomKind::Bathroom));
                        let trim_c = habitable.then_some(h.palette.trim);
                        out.within(h.near(li, within), None);
                        let (pa, pb) = (step(a, u, w[0]), step(a, u, w[1]));
                        if sloped_storey {
                            face_sloped(&mut out.g, pa, pb, fz, &ceiling_at, &shifted, &h.bands(l, rm), inward, trim_c);
                        } else {
                            face(&mut out.g, pa, pb, (fz, ceil), &shifted, &h.bands(l, rm), inward, trim_c, habitable);
                        }
                    }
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
                    let rm = h.room(li, within);
                    let habitable = is_storey && !matches!(rm.map(|(_, r)| r.kind), Some(RoomKind::GarageBay | RoomKind::Back | RoomKind::Bathroom));
                    let trim_c = habitable.then_some(h.palette.trim);
                    out.within(h.near(li, within), None);
                    if sloped_storey {
                        face_sloped(&mut out.g, a, c, fz, &ceiling_at, &[], &h.bands(l, rm), outward, trim_c);
                    } else {
                        face(&mut out.g, a, c, (fz, ceil), &[], &h.bands(l, rm), outward, trim_c, habitable);
                    }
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
                    let rm = h.room(li, within);
                    let habitable = is_storey && !matches!(rm.map(|(_, r)| r.kind), Some(RoomKind::GarageBay | RoomKind::Back | RoomKind::Bathroom));
                    let trim_c = habitable.then_some(h.palette.trim);
                    out.within(h.near(li, within), None);
                    let (pa, pb) = (step(step(w.a, u, c[0]), away, INNER_WALL_HALF_M), step(step(w.a, u, c[1]), away, INNER_WALL_HALF_M));
                    if sloped_storey {
                        face_sloped(&mut out.g, pa, pb, fz, &ceiling_at, &openings, &h.bands(l, rm), away, trim_c);
                    } else {
                        face(&mut out.g, pa, pb, (fz, ceil), &openings, &h.bands(l, rm), away, trim_c, habitable);
                    }
                }
                let end = if side > 0.0 { w.b } else { w.a };
                out.within(h.near(li, step(end, u, side * 0.3)), None);
                let end_hi = if sloped_storey { ceiling_at(end) } else { ceil };
                face(&mut out.g, step(end, left(u), -INNER_WALL_HALF_M), step(end, left(u), INNER_WALL_HALF_M), (fz, end_hi), &[], &ceil_band, MapVec2::new(u.x * side, u.y * side), None, false);
            }
            for (s, half, leaf) in doors {
                let m = step(w.a, u, s);
                let sides = [1.0, -1.0].map(|k| h.near(li, step(m, left(u), k * 0.3)));
                let door_top = top.min(ceiling_at(m) - 0.04);
                out.within(sides[0], sides[1]).paint(shade(h.palette.floor_wood, 0.85), Surface::Timber, 0.75);
                out.g.cuboid(to_bevy(m, fz + 0.004), Vec3::new(half * 2.0, 0.008, INNER_WALL_HALF_M * 2.0 + 0.1), yaw(u));
                h.door(&mut out.g, m, u, (half, INNER_WALL_HALF_M * 2.0), (fz, door_top), leaf.map(|gap| (gap, m, u, h.palette.door, h.palette.door_wood)));
                if let ([Some(a), Some(c)], None) = (sides, leaf) {
                    let (p, q) = (to_bevy(step(m, u, -half), 0.0), to_bevy(step(m, u, half), 0.0));
                    out.doors.push(Door { rooms: [a, c], ends: Vec4::new(p.x, p.z, q.x, q.z), top: door_top });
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
                g.paint(shade(h.palette.wood, 0.78), Surface::Timber, 0.15);
                g.taper(to_bevy(a, fz + 0.95), to_bevy(c, fz + 0.95) - to_bevy(a, fz + 0.95), len(a, c), 0.03, 0.03, 6);
                g.paint(h.palette.trim, Surface::Paint, 0.42);
                let posts = (len(a, c) / 0.18).ceil() as usize;
                for k in 0..=posts {
                    g.cuboid(to_bevy(lerp(a, c, k as f32 / posts as f32), fz + 0.47), Vec3::new(0.03, 0.94, 0.03), yaw(unit(a, c)));
                }
            }
        }
        let mut rugs: Vec<(Vec<MapVec2>, Color)> = Vec::new();
        for (fi, f) in it.furniture.iter().enumerate().filter(|(_, f)| f.level as usize == li) {
            if let Some((rect, cols)) = furniture::rug_spec(&h, f, fi) {
                let g = out.within(h.near(li, f.centre), None);
                if let Some(poly) = h.rug(g, li, &rect, fz, cols) {
                    rugs.push((poly, cols.1));
                }
            }
        }
        for (fi, f) in it.furniture.iter().enumerate().filter(|(_, f)| f.level as usize == li) {
            let mut panes = std::mem::take(&mut out.glass);
            let rm_hit = h.room(li, f.centre);
            let ri = rm_hit.map(|(ri, _)| ri).or_else(|| h.near(li, f.centre));
            let on_rug = rugs.iter().find(|(poly, _)| {
                point_in_polygon(f.centre, poly) || f.corners().iter().any(|&q| point_in_polygon(q, poly))
            });
            let g = out.within(ri, None);
            if f.kind != FurnitureKind::Car {
                if let Some((ri_id, rm)) = rm_hit {
                    if let Some((_, rug_c)) = on_rug {
                        contact_shadow(g, rm, f, fz + 0.0172, *rug_c, Surface::Carpet, 0.0);
                    } else {
                        let (fc, fs, fv) = h.floor(rm.kind, ri_id);
                        contact_shadow(g, rm, f, fz + 0.0074, fc, fs, fv);
                    }
                }
            }
            let seat_y = if f.kind == FurnitureKind::Car {
                fz
            } else if on_rug.is_some() {
                fz + 0.018
            } else {
                fz + 0.008
            };
            let start = g.mark();
            furniture::furniture(g, &mut panes, &h, f, fi, l, seat_y);
            g.tint_from(start, |q| 0.80 + 0.20 * ((q.y - seat_y) / 0.22).clamp(0.0, 1.0));
            out.glass = panes;
        }
        for s in it.stashes.iter().filter(|s| s.level as usize == li) {
            let at = |dy: f32| to_bevy(s.pos, s.z + dy);
            let g = out.within(h.near(li, s.pos), None);
            match s.kind {
                StashKind::Worktop => {
                    g.paint(candy(236, 232, 224), Surface::Ceramic, 0.0);
                    g.lathe(at(0.01), &[(0.07, 0.0), (0.12, 0.04), (0.13, 0.07)], 10);
                    g.paint(candy(226, 174, 56), Surface::Paint, 0.35);
                    g.blob(at(0.065), Vec3::splat(0.042), 8);
                    g.paint(candy(196, 62, 54), Surface::Paint, 0.30);
                    g.blob(at(0.065) + Vec3::new(0.055, 0.0, 0.025), Vec3::splat(0.038), 8);
                }
                StashKind::PetFood => {
                    g.paint(candy(86, 114, 152), Surface::Ceramic, 0.0);
                    g.taper(at(0.008), Vec3::Y, 0.06, 0.12, 0.10, 10);
                    g.paint(candy(150, 96, 58), Surface::Paint, 0.85);
                    g.cuboid(at(0.068), Vec3::new(0.15, 0.01, 0.15), 0.0);
                }
                StashKind::KitchenBin | StashKind::Fridge => {}
                StashKind::Pantry | StashKind::StoredFeed | StashKind::ShopStock | StashKind::Restaurant => {
                    g.paint(candy(196, 154, 96), Surface::Paint, 0.75);
                    g.cuboid(at(0.15), Vec3::new(0.3, 0.3, 0.22), 0.3);
                    g.paint(candy(224, 206, 168), Surface::Paint, 0.72);
                    g.cuboid(at(0.36), Vec3::new(0.24, 0.12, 0.2), 0.9);
                }
            }
        }
        for &(ps, _, _, at, u, inward, half) in &outer {
            let (room, front) = (h.near(li, ps.b), crate::buildings::front_door(b, bi));
            let g = out.within(room, None);
            let door_top = top.min(ceiling_at(at) - 0.04);
            if ps.kind == PassageKind::OpenDoor {
                let (hinge, swing) = (step(at, u, -half), MapVec2::new(u.x * 0.26 + inward.x * 0.966, u.y * 0.26 + inward.y * 0.966));
                h.door(g, step(at, inward, -sim::map::OUTER_WALL_M * 0.5), u, (half, sim::map::OUTER_WALL_M), (fz, door_top), Some((0.0, step(hinge, swing, half), swing, front, false)));
                out.lamps.extend(room.map(|room| Lamp { level: li, room, at: to_bevy(step(at, inward, 0.7), fz + 1.2), colour: Color::srgb(1.0, 0.97, 0.92), lumens: DAYLIGHT_LM * 1.6, range: 9.0, fixture: None }));
            } else {
                let m = step(at, inward, 0.03);
                h.door(g, m, u, (half, 0.02), (fz, door_top), Some((0.0, m, u, front, false)));
            }
            let mat = [(-half, 0.1), (half, 0.1), (half, 0.65), (-half, 0.65)].map(|(s, t)| step(step(at, u, s), inward, t));
            h.rug(&mut out.g, li, &mat, fz, (candy(84, 66, 48), candy(120, 96, 66)));
        }
        for ps in it.passages.iter().filter(|p| p.bottom_z <= ceil + 0.3 && p.bottom_z + p.headroom_m >= fz - 0.3) {
            let (_, _, at, u, inward) = h.edge_in(&shells, ps.b);
            if ps.kind == PassageKind::GarageDoorGap {
                let (wide, high, low) = (ps.gap_w_cm / 100.0, (ceil - fz - 0.3).min(2.2), ps.gap_h_cm / 100.0);
                let on = |s: f32, t: f32, y: f32| to_bevy(step(step(at, u, s), inward, t), fz + y);
                let g = out.within(h.near(li, ps.b), None);
                g.paint(candy(222, 220, 212), Surface::Paint, 0.55);
                g.cuboid(on(0.0, 0.03, (high + low) * 0.5), Vec3::new(wide, high - low, 0.04), yaw(u));
                g.paint(candy(150, 154, 158), Surface::Galvanised, 0.0);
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
                g.paint(sw(&look::GAP_RIM), Surface::Galvanised, 0.0);
                g.cuboid(to_bevy(ps.centre(), y), Vec3::new(w + 0.06, 0.012, w + 0.06), yaw_of(ps));
                g.paint(ink(), Surface::Rubber, 0.0);
                g.cuboid(to_bevy(ps.centre(), y + 0.004), Vec3::new(w, 0.012, w), yaw_of(ps));
            } else if len(at, ps.b) < 0.5 {
                g.paint(sw(&look::GAP_RIM), Surface::Galvanised, 0.0);
                g.cuboid(to_bevy(at, low + tall * 0.5), Vec3::new(w + 0.05, tall + 0.05, 0.14), yaw);
                g.paint(ink(), Surface::Rubber, 0.0);
                g.cuboid(to_bevy(at, low + tall * 0.5), Vec3::new(w, tall, 0.15), yaw);
                g.paint(sw(&look::WAY_IN), Surface::Paint, 0.6);
                g.cuboid(to_bevy(at, low + 0.005), Vec3::new(w * 0.6, 0.01, 0.155), yaw);
            }
        }
        if l.kind == LevelKind::Basement {
            for ps in it.passages.iter().filter(|p| p.kind == PassageKind::Duct && (p.bottom_z - l.ceiling_z).abs() < 0.3) {
                let g = out.within(h.near(li, ps.centre()), None);
                g.paint(candy(176, 180, 184), Surface::Galvanised, 0.0);
                g.cuboid(to_bevy(ps.centre(), l.ceiling_z - 0.12), Vec3::new(ps.length(), 0.24, ps.half_width_m * 2.0 + 0.04), yaw_of(ps));
            }
        }
        for (ri, rm) in rooms() {
            let c = centroid(&rm.outline);
            let top = if l.kind == LevelKind::Attic {
                roof_height(b, c) - ROOF_THICK_M
            } else if sloped_storey {
                ceiling_at(c)
            } else {
                ceil
            };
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
            } else if let Some(top_z) = map.interior_of(bi).and_then(|it| it.levels.iter().find(|l| l.kind == LevelKind::Storey).map(|l| l.floor_z + 0.02)) {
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
