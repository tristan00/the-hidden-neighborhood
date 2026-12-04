
use std::collections::{BTreeMap, BTreeSet};

use bevy::prelude::*;
use sim::map::{
    car_front, centroid, low_signs, point_in_polygon, sign_plates, yard_axes, Drainpipe, Opening, PipeMaterial, POOL_APRON, POOL_RIM, outset, pitched_roof, prop_yaw, Building, BuildingKind, MapData, PropKind,
    Vec2 as MapVec2, WallKind, YardKind,
};
pub use sim::map::vary;
use sim::map::{dist_to_way, GRASS_TOP};

use crate::engine::look;
use crate::surface::Surface;
use crate::vernacular;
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
    pub leaf: LeafGeo,
    pub signs: Vec<crate::signs::SignFace>,
    pub stands: Vec<Stand>,
    pub cars: Vec<crate::car::Parked>,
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

impl StaticWorld {
    pub fn mesh_count(&self) -> usize {
        1 + usize::from(!self.pools.is_empty())
            + self
            .chunks
            .values()
            .map(|l| [&l.solid, &l.flat, &l.lit, &l.glow, &l.water, &l.glass].iter().filter(|g| !g.is_empty()).count() + usize::from(!l.leaf.is_empty()))
            .sum::<usize>()
    }

    pub fn triangles(&self) -> usize {
        self.ground.triangles()
            + self.pools.triangles()
            + self
                .chunks
                .values()
                .map(|l| l.solid.triangles() + l.flat.triangles() + l.lit.triangles() + l.glow.triangles() + l.water.triangles() + l.glass.triangles() + l.leaf.triangles())
                .sum::<usize>()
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

pub(crate) struct Chunks(pub(crate) BTreeMap<(i32, i32), Layers>);

pub(crate) type ChunkMarks = BTreeMap<(i32, i32), ([usize; 6], usize, usize, usize)>;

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

pub struct Drawn<'a> {
    chunks: &'a Chunks,
    marks: &'a ChunkMarks,
}

impl Drawn<'_> {
    pub fn tris(&self) -> Vec<([Vec3; 3], u8)> {
        self.chunks.0.iter().flat_map(|(key, l)| {
            let (starts, _, leaf, _) = self.marks.get(key).copied().unwrap_or_default();
            [(&l.solid, 0), (&l.flat, 1), (&l.lit, 2), (&l.glass, 5)].into_iter().flat_map(move |(g, i)| g.tris_since(starts[i])).chain(l.leaf.tris_since(leaf, true).map(|t| (t, Surface::Metal as u8)))
        }).collect()
    }

    pub fn stands(&self) -> impl Iterator<Item = &Stand> {
        self.chunks.0.iter().flat_map(|(key, l)| &l.stands[self.marks.get(key).map_or(0, |m| m.3)..])
    }
}


impl Chunks {
    pub(crate) fn at(&mut self, p: MapVec2) -> &mut Layers {
        let key = ((p.x / CHUNK).floor() as i32, (p.y / CHUNK).floor() as i32);
        self.0.entry(key).or_default()
    }

    pub(crate) fn mark(&self) -> ChunkMarks {
        self.0.iter().map(|(key, l)| (*key, ([l.solid.mark(), l.flat.mark(), l.lit.mark(), l.glow.mark(), l.water.mark(), l.glass.mark()], l.signs.len(), l.leaf.mark(), l.stands.len()))).collect()
    }

    pub(crate) fn finish(&mut self, marks: &ChunkMarks, map: &MapData, height: Option<f32>) {
        if map.terrain.is_none() { return; }
        for (key, l) in &mut self.0 {
            let (starts, signs, leaf, stands) = marks.get(key).copied().unwrap_or_default();
            for (i, g) in [&mut l.solid, &mut l.flat, &mut l.lit, &mut l.glow, &mut l.water, &mut l.glass].into_iter().enumerate() {
                if let Some(h) = height { g.translate_from(starts[i], h); }
                else if i < 4 { g.drape_from(starts[i], map); }
            }
            l.leaf.shift_from(leaf, |p| height.unwrap_or_else(|| map.ground_height(MapVec2::new(p.x, -p.z))));
            for s in &mut l.stands[stands..] {
                s.at.y += height.unwrap_or_else(|| map.ground_height(MapVec2::new(s.at.x, -s.at.z)));
            }
            for sign in &mut l.signs[signs..] {
                let h = height.unwrap_or_else(|| map.ground_height(MapVec2::new(sign.corners[0].x, -sign.corners[0].z)));
                for p in &mut sign.corners { p.y += h; }
            }
        }
    }
}

pub(crate) fn home(bd: &Building) -> bool {
    !matches!(bd.kind, BuildingKind::Shop | BuildingKind::Restaurant | BuildingKind::Shed) && matches!(bd.wall, WallKind::Brick | WallKind::Wood | WallKind::Plaster | WallKind::Stone)
}

pub(crate) fn building_paint(bd: &Building, idx: usize, map: &MapData) -> (Color, Color, bool) {
    let seed = building_seed(centroid(&bd.footprint), idx);
    let wall_c = bd.wall_colour.map(|rgb| paint::wall_rgb(rgb, bd.wall)).or_else(|| vernacular::wall_colour(bd, map, seed >> 14)).unwrap_or_else(|| {
        if home(bd) { paint::facade(bd.wall, &map.region, seed >> 14, unit(seed >> 3)) } else { paint::commercial(bd.wall, &map.region, seed >> 14, unit(seed >> 3)) }
    });
    let sloped = pitched_roof(bd).is_some() || !bd.roof_faces.is_empty() && bd.roof.shape != sim::map::RoofShape::Flat;
    let roof_c = match bd.roof.colour {
        Some(rgb) => paint::photo_roof(rgb),
        None if sloped => paint::roof_for(&map.region, bd.roof.material, seed >> 20, unit(seed >> 5)),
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
            l.solid.colour(wire);
            let side = MapVec2::new(-(b.y - a.y) / len, (b.x - a.x) / len);
            let (za, zb) = (map.ground_height(a) + w.point_height(i), map.ground_height(b) + w.point_height(i + 1));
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

#[derive(Clone, Copy)]
pub(crate) struct ShopLook {
    blade_signs: bool,
    traditional: bool,
    wall_h: f32,
    country: &'static str,
    restaurant: bool,
}

pub(crate) fn shop_look(map: &MapData, b: &Building) -> ShopLook {
    let c = sim::map::country(map);
    let country = ["GB", "IE", "FR", "DE", "AT", "CH", "NL", "BE", "US", "CA", "AU", "NZ"].into_iter().find(|&x| x == c).unwrap_or("US");
    ShopLook {
        blade_signs: matches!(c, "GB" | "IE" | "NL" | "BE" | "DE" | "AT" | "FR" | "CH"),
        traditional: sim::map::era(b, map) == sim::map::Era::Historic,
        wall_h: b.height,
        country,
        restaurant: b.kind == BuildingKind::Restaurant,
    }
}

fn luma(c: [u8; 3]) -> f32 {
    0.2126 * c[0] as f32 + 0.7152 * c[1] as f32 + 0.0722 * c[2] as f32
}

fn muted_brand(c: [u8; 3]) -> [u8; 3] {
    let avg = (c[0] as f32 + c[1] as f32 + c[2] as f32) / 3.0;
    c.map(|v| (v as f32 * 0.78 + avg * 0.22).round().clamp(0.0, 235.0) as u8)
}

fn fascia_paint(st: Option<&sim::map::Store>, look: ShopLook, fallback_key: &str) -> ([u8; 3], [u8; 3], [u8; 3]) {
    match st {
        Some(s) if s.brand_colour.is_some() => {
            let bg = muted_brand(s.brand_colour.expect("checked"));
            let sec = s.secondary_colour.map(muted_brand);
            let fg = sec
                .filter(|&c| {
                    let (a, b) = (luma(bg) + 12.0, luma(c) + 12.0);
                    a.max(b) / a.min(b) >= 2.8
                })
                .unwrap_or_else(|| crate::signs::ink_for(bg));
            (bg, fg, sec.unwrap_or(fg))
        }
        Some(s) => {
            let key = if s.brand.is_empty() { &s.name } else { &s.brand };
            let (bg, fg, acc) = crate::signs::store_palette(s.category, key, look.country);
            (bg, fg, s.secondary_colour.map(muted_brand).unwrap_or(acc))
        }
        None => {
            let cat = if look.restaurant { sim::map::StoreCategory::Restaurant } else { sim::map::StoreCategory::Other };
            crate::signs::store_palette(cat, fallback_key, look.country)
        }
    }
}

fn sign_text(st: Option<&sim::map::Store>, look: ShopLook, seed: u32) -> String {
    let raw = st.map_or(String::new(), |s| {
        if !s.brand.trim().is_empty() {
            s.brand.trim().to_string()
        } else if !s.name.trim().is_empty() {
            s.name.trim().to_string()
        } else {
            s.cuisine.clone().unwrap_or_default()
        }
    });
    if !raw.is_empty() {
        raw
    } else {
        crate::signs::local_shop_name(look.country, look.restaurant, seed).to_string()
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn sign_face(c: MapVec2, n: MapVec2, y: f32, w: f32, h: f32, text: &str, bg: [u8; 3], fg: [u8; 3], serif: bool, caps: bool) -> crate::signs::SignFace {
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

pub(crate) fn rgb3(c: [u8; 3]) -> Color {
    candy(c[0], c[1], c[2])
}

pub(crate) fn shop_unit(l: &mut Layers, slot: &sim::map::ShopSlot, look: ShopLook, seed: u32, opens: &[MapVec2]) {
    let (st, &sim::map::ShopSlot { centre, along, out, width, sign_y, anchor, .. }) = (slot.store.as_ref(), slot);
    use sim::map::StoreCategory as C;
    let yaw = along.y.atan2(along.x);
    let at = |d: f32, o: f32| MapVec2::new(centre.x + along.x * d + out.x * o, centre.y + along.y * d + out.y * o);
    let p3 = |d: f32, o: f32, y: f32| to_bevy(at(d, o), y);
    let box_at = |g: &mut Geo, col: Color, d: f32, o: f32, y: f32, sz: [f32; 3]| { g.colour(col).cuboid(p3(d, o, y), Vec3::from(sz), yaw); };
    let text = sign_text(st, look, seed);
    let (bg, fg, acc_rgb) = fascia_paint(st, look, &text);
    let accent = rgb3(acc_rgb);
    let cat = st.map_or(if look.restaurant { C::Restaurant } else { C::Other }, |s| s.category);
    let serif = look.traditional && !matches!(cat, C::Supermarket | C::Pharmacy | C::FastFood | C::Fuel | C::Electronics | C::Department | C::Bank) && st.is_none_or(|s| s.brand_colour.is_none());
    let caps = st.is_some_and(|s| s.brand_colour.is_some()) || !serif;
    let face = |l: &mut Layers, d: f32, o: f32, y: f32, w: f32, h: f32| {
        if !text.is_empty() { l.signs.push(sign_face(at(d, o), out, y, w, h, &text, bg, fg, serif, caps)); }
    };
    if cat == C::Fuel {
        let (cw, cd, cy) = (width.clamp(6.0, 12.0), 5.6f32, (sign_y + 1.1).max(4.2));
        let off = 2.0 + cd * 0.5;
        box_at(&mut l.solid, rgb3(bg), 0.0, off, cy, [cw, 0.72, cd]);
        box_at(&mut l.solid, accent, 0.0, off, cy - 0.24, [cw + 0.08, 0.16, cd + 0.08]);
        face(l, 0.0, off + cd * 0.5 + 0.06, cy + 0.04, cw * 0.75, 0.48);
        box_at(&mut l.lit, paint::raw(252, 248, 235), 0.0, off, cy - 0.38, [cw - 1.2, 0.04, cd - 1.4]);
        for sx in [-1.0f32, 1.0] {
            for sz in [-1.0f32, 1.0] {
                box_at(&mut l.solid, candy(218, 220, 224), sx * (cw * 0.36), off + sz * (cd * 0.32), (cy - 0.36) * 0.5, [0.28, cy - 0.36, 0.28]);
            }
            box_at(&mut l.solid, candy(60, 62, 66), sx * (cw * 0.22), off, 0.75, [0.75, 1.5, 0.5]);
            box_at(&mut l.solid, rgb3(bg), sx * (cw * 0.22), off, 1.55, [0.8, 0.25, 0.55]);
        }
    }
    if anchor {
        let (pw, pd) = (10.0f32.min(width * 0.5), 3.0f32);
        l.solid.paint(tone(&look::CONCRETE, 1.08), Surface::Concrete, 0.0).cuboid(p3(0.0, pd * 0.5, (sign_y + 0.6) * 0.5), Vec3::new(pw, sign_y + 0.6, pd), yaw);
        box_at(&mut l.solid, rgb3(bg), 0.0, pd * 0.5, sign_y + 0.6, [pw + 0.1, 1.4, pd + 0.1]);
        if st.is_some_and(|s| s.secondary_colour.is_some()) {
            box_at(&mut l.solid, accent, 0.0, pd * 0.5, sign_y - 0.14, [pw + 0.16, 0.14, pd + 0.16]);
        }
        face(l, 0.0, pd + 0.16, sign_y + 0.6, pw * 0.92, 1.15);
        let wide = (width * 0.8).min(26.0);
        if wide > pw + 4.0 {
            box_at(&mut l.solid, rgb3(bg), 0.0, 0.12, sign_y + 2.0, [wide, 1.3, 0.2]);
            face(l, 0.0, 0.23, sign_y + 2.0, wide * 0.6, 1.05);
        }
        box_at(&mut l.lit, paint::raw(255, 216, 146), 0.0, pd + 0.02, 1.5, [pw * 0.7, 3.0, 0.08]);
        for c in 0..4 {
            box_at(&mut l.solid, tone(&look::ROAD, 0.9), pw * 0.5 + 2.0 + c as f32 * 0.8, 2.2, 0.5, [0.05, 1.0, 2.4]);
        }
        for sgn in [-1.0f32, 1.0] {
            let w = ((width - pw) * 0.5 - 1.0).clamp(0.0, 14.0);
            if w > 1.0 {
                box_at(&mut l.lit, paint::raw(255, 216, 146), sgn * (pw * 0.5 + 0.5 + w * 0.5), 0.04, 1.6, [w, 2.6, 0.06]);
                let m = (w / 1.5).floor() as i32;
                for j in 1..m {
                    box_at(&mut l.solid, sw(&look::INK), sgn * (pw * 0.5 + 0.5) + sgn * w * j as f32 / m as f32, 0.07, 1.6, [0.06, 2.6, 0.05]);
                }
            }
        }
        return;
    }

    let w = width.max(2.0);
    let max_fascia_top = (look.wall_h - 0.14).max(2.4);
    let fascia_h = (if look.traditional { 0.68f32 } else { 0.78f32 }).min((max_fascia_top - 2.0).max(0.45));
    let fascia_y = sign_y.min(max_fascia_top - fascia_h * 0.5);
    let top_of_window = fascia_y - fascia_h * 0.5 - 0.08;
    let frame = if look.traditional && luma(bg) < 120.0 {
        rgb3(bg)
    } else if look.traditional {
        pick(&[candy(44, 48, 52), candy(58, 50, 44), candy(38, 52, 46), candy(64, 58, 52)], seed >> 4)
    } else {
        pick(&[candy(48, 50, 54), candy(62, 64, 68), candy(54, 50, 48), candy(74, 72, 68)], seed >> 4)
    };
    let frame_dark = shade(frame, 0.78);
    for sgn in [-1.0f32, 1.0] {
        box_at(&mut l.solid, frame, sgn * (w * 0.5 - 0.16), 0.07, (fascia_y + fascia_h * 0.5) * 0.5, [0.32, fascia_y + fascia_h * 0.5, 0.14]);
        if look.traditional {
            box_at(&mut l.solid, frame_dark, sgn * (w * 0.5 - 0.16), 0.2, fascia_y, [0.36, fascia_h + 0.1, 0.24]);
        }
    }
    box_at(&mut l.solid, rgb3(bg), 0.0, 0.12, fascia_y, [w - 0.04, fascia_h, 0.2]);
    face(l, 0.0, 0.225, fascia_y, w - 0.5, fascia_h - 0.12);
    box_at(&mut l.solid, frame_dark, 0.0, 0.16, fascia_y + fascia_h * 0.5 + 0.06, [w + 0.12, 0.12, 0.34]);
    let (door_w, door_side, riser) = (1.05, if seed >> 7 & 1 == 0 { -1.0f32 } else { 1.0 }, if look.traditional { 0.55 } else { 0.34 });
    let glass_h = (top_of_window - riser).max(0.5);
    let glass_tint = pick(&[candy(42, 48, 54), candy(48, 46, 44), candy(38, 46, 52)], seed >> 9);
    for (win_lo, win_hi) in [(-w * 0.5 + 0.32, -door_w * 0.5 - 0.1), (door_w * 0.5 + 0.1, w * 0.5 - 0.32)] {
        let (win_w, win_c) = (win_hi - win_lo, (win_lo + win_hi) * 0.5);
        if win_w < 0.3 { continue; }
        box_at(&mut l.solid, frame_dark, win_c, 0.08, riser * 0.5, [win_w, riser, 0.16]);
        l.solid.paint(glass_tint, Surface::Glass, 0.05).cuboid(p3(win_c, 0.025, riser + glass_h * 0.5), Vec3::new(win_w, glass_h, 0.03), yaw);
        box_at(&mut l.lit, paint::raw(235, 198, 138), win_c, 0.008, riser + glass_h * 0.5, [win_w - 0.06, glass_h - 0.06, 0.012]);
        let bars = (win_w / if look.traditional { 1.1 } else { 2.2 }).round().max(1.0) as i32;
        for j in 0..=bars {
            box_at(&mut l.solid, frame, win_lo + win_w * j as f32 / bars as f32, 0.07, riser + glass_h * 0.5, [0.07, glass_h, 0.07]);
        }
        if look.traditional {
            box_at(&mut l.solid, frame, win_c, 0.07, top_of_window - 0.45, [win_w, 0.07, 0.07]);
        }
        box_at(&mut l.solid, frame, win_c, 0.1, riser + 0.02, [win_w + 0.06, 0.05, 0.14]);
    }
    box_at(&mut l.lit, paint::raw(235, 196, 134), 0.0, 0.095, top_of_window - 0.14, [door_w - 0.16, 0.2, 0.03]);
    if !opens.iter().any(|p| p.dist(centre) < 1.0) {
        box_at(&mut l.lit, paint::raw(235, 196, 134), 0.0, 0.095, 1.25, [door_w - 0.28, 1.4, 0.03]);
        box_at(&mut l.solid, frame, 0.0, 0.06, top_of_window * 0.5, [door_w + 0.12, top_of_window, 0.06]);
    }
    if cat.serves_food() || st.is_some_and(|s| s.outdoor_seating) {
        let (aw, y0, y1, reach) = (w - 0.3, top_of_window + 0.05, top_of_window - 0.55, 1.5);
        let canvas = if luma(bg) > 170.0 { frame } else { shade(rgb3(bg), 0.88) };
        let stripe_alt = if matches!(cat, C::Bakery | C::Cafe | C::IceCream) && seed >> 11 & 3 == 0 { mix(canvas, candy(238, 232, 218), 0.72) } else { shade(canvas, 0.94) };
        let (a0, a1, b1, b0) = (p3(-aw * 0.5, 0.3, y0), p3(aw * 0.5, 0.3, y0), p3(aw * 0.5, reach, y1), p3(-aw * 0.5, reach, y1));
        let stripes = (aw / 0.45).round().max(2.0) as i32;
        for j in 0..stripes {
            let (f0, f1) = (j as f32 / stripes as f32, (j + 1) as f32 / stripes as f32);
            let (q0, q1, q2, q3) = (a0.lerp(a1, f0), a0.lerp(a1, f1), b0.lerp(b1, f1), b0.lerp(b1, f0));
            l.solid.colour(if j % 2 == 0 { canvas } else { stripe_alt });
            l.solid.quad(q0, q1, q2, q3, Vec3::Y);
            l.solid.quad(q0, q1, q2, q3, -Vec3::Y);
            l.solid.cuboid((q2 + q3) * 0.5 - Vec3::Y * 0.12, Vec3::new(aw / stripes as f32, 0.24, 0.02), yaw);
        }
        if look.blade_signs && !text.is_empty() && look.wall_h >= fascia_y + fascia_h * 0.5 + 1.15 {
            let (bx, y) = (door_side * (w * 0.5 - 0.1), (fascia_y + fascia_h * 0.5 + 0.85).min(look.wall_h - 0.55));
            box_at(&mut l.solid, candy(30, 30, 32), bx, 0.45, y + 0.42, [0.04, 0.04, 0.9]);
            box_at(&mut l.solid, rgb3(bg), bx, 0.55, y, [0.06, 0.62, 0.78]);
            for sgn in [-1.0f32, 1.0] {
                l.signs.push(sign_face(at(bx + sgn * 0.035, 0.55), MapVec2::new(along.x * sgn, along.y * sgn), y, 0.74, 0.54, &text, bg, fg, serif, caps));
            }
        }
    }
    if st.is_some_and(|s| s.outdoor_seating) && w >= 4.0 {
        let count = ((w - 2.0) / 2.2).floor().clamp(1.0, 3.0) as i32;
        for k in 0..count {
            let dx = if count == 1 { 1.6 * door_side } else { -w * 0.35 + w * 0.7 * k as f32 / (count - 1) as f32 };
            if dx.abs() < 1.1 { continue; }
            box_at(&mut l.solid, candy(54, 52, 50), dx, 2.05, 0.38, [0.08, 0.76, 0.08]);
            box_at(&mut l.solid, candy(214, 198, 174), dx, 2.05, 0.78, [0.85, 0.06, 0.85]);
            for cs in [-0.62f32, 0.62] { box_at(&mut l.solid, candy(68, 62, 58), dx + cs, 2.05, 0.24, [0.38, 0.48, 0.38]); }
            box_at(&mut l.solid, candy(80, 78, 76), dx, 2.05, 1.55, [0.05, 1.5, 0.05]);
            box_at(&mut l.solid, rgb3(bg), dx, 2.05, 2.28, [1.5, 0.14, 1.5]);
        }
    }
    if st.is_some_and(|s| s.drive_through) {
        let dx = door_side * (w * 0.5 - 1.2).max(1.4);
        box_at(&mut l.solid, rgb3(bg), dx, 1.45, top_of_window + 0.18, [2.6, 0.22, 2.7]);
        box_at(&mut l.solid, accent, dx, 1.45, top_of_window + 0.05, [2.64, 0.08, 2.74]);
        box_at(&mut l.solid, candy(44, 46, 50), dx + door_side * 1.6, 2.2, 1.15, [0.18, 1.7, 1.3]);
        box_at(&mut l.lit, paint::raw(245, 240, 215), dx + door_side * 1.5, 2.2, 1.25, [0.04, 1.2, 1.05]);
    }
}

pub const PASSABLE_MIN_CM: f32 = 7.0;

pub fn passable(o: &Opening) -> bool {
    o.width_cm() >= PASSABLE_MIN_CM && o.height_cm() >= PASSABLE_MIN_CM
}

fn fence(c: &mut Chunks, pools: &mut Geo, map: &MapData, fi: usize) {
    let f = &map.fences[fi];
    let run = Run::new(f, map, fi);
    let body = f.height - sim::map::FENCE_CAP;
    let opens: Vec<&Opening> = map.openings.iter().filter(|o| o.fence as usize == fi).collect();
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
    g.colour(col).lathe(to_bevy(p, 0.0), &[(r, 0.0), (r, d.top_m)], 8);
    g.colour(sw(&look::PAVEMENT));
    let mut y = 0.6;
    while y < d.top_m - 0.2 {
        g.lathe(to_bevy(p, y), &[(r + 0.02, 0.0), (r + 0.02, 0.06)], 8);
        y += 1.2;
    }
    g.cuboid(to_bevy(p, d.top_m - 0.15), Vec3::new(0.26, 0.3, 0.26), best.2);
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

fn yard_object(c: &mut Chunks, pools: &mut Geo, y: &sim::map::YardObject, i: u32, map: &MapData) {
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
            let paint = host.filter(|(_, b)| b.wall == WallKind::Brick).map_or(paint, |(bi, b)| building_paint(b, bi, map).0);
            buildings::bay_window(l, pools, &shape, y.height_m, if y.height_m > 4.5 { 2 } else { 1 }, paint, candy(98, 102, 114), candy(240, 240, 236), seed);
        }
        YardKind::Woodpile => {
            let (cen, u, len, wid) = yard_axes(o);
            yard::woodpile(&mut Kit::new(&mut l.solid, to_bevy(cen, 0.0), u.y.atan2(u.x)), len, wid, y.height_m, seed);
        }
        YardKind::Greenhouse => greenhouse(l, o, y.height_m),
        YardKind::Canopy => {
            let (_, u, len, wid) = yard_axes(o);
            let top = y.height_m.max(2.2);
            let (hx, hz) = ((0.5 * len - 0.12).max(0.1), (0.5 * wid - 0.12).max(0.1));
            l.solid.paint(candy(76, 80, 84), Surface::Metal, 0.2);
            for x in [-hx, hx] {
                for z in [-hz, hz] {
                    let p = MapVec2::new(cen.x + u.x * x - u.y * z, cen.y + u.y * x + u.x * z);
                    l.solid.taper(to_bevy(p, -0.3), Vec3::Y, top + 0.3, 0.07, 0.07, 8);
                }
            }
            let roof_col = y.colour.map(rgb3).unwrap_or_else(|| candy(144, 148, 152));
            l.solid.paint(roof_col, Surface::Metal, 0.3);
            l.solid.prism(o, top - 0.14, top);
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
        YardKind::Balcony => {
            let (_, u, len, wid) = yard_axes(o);
            let pu = sim::map::outward_u(map, cen, u);
            yard::balcony(&mut Kit::new(&mut l.solid, to_bevy(cen, 0.0), pu.y.atan2(pu.x)), len, wid, y.height_m);
        }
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
fn tree(c: &mut Chunks, pos: MapVec2, h: f32, trunk: f32, crown: f32, low: f32, look: TreeLook, leaves: (f32, f32)) {
    let seed = vary(pos.x, pos.y, 5);
    let at = |y: f32| to_bevy(pos, y);
    let canopy = sim::motion::world::CANOPY_FRACTION * h;
    let spire = look.spire();
    let crown = if spire { crown } else { crown.max(h * 0.2) }.clamp(0.15, 30.0);
    let low = low.min(canopy - h * 0.03).max(h * 0.08);
    let tr = sim::map::tree_stem(h, trunk);
    let l = c.at(pos);
    if look.palm() {
        let key = Key::new(look, crown * 1.6, crown, (1.0, 0.0), seed);
        l.stands.push(Stand { key, at: at(canopy), yaw: unit(seed >> 4) * 6.28, scale: Vec3::splat(crown / key.dims().1), foot: Vec2::new(tr, canopy), far: false });
        return;
    }
    let bottom = match look {
        TreeLook::Willow | TreeLook::Birch => low.max(h * 0.2),
        TreeLook::Fir | TreeLook::Redwood if h > 6.0 => low.max(1.5 + crown * 0.3),
        _ if spire => low,
        _ => {
            let floor = low.min((h - crown * 0.95).max(2.35)).max(h * 0.2);
            let depth = (crown * 2.0).clamp(h * 0.38, h * 0.75).max((crown * 1.15).min((h - floor) * 0.95));
            floor.max(h - depth).min(h - 0.5)
        }
    };
    let fork = if spire { bottom } else { (bottom - (h - bottom) * 0.13).max(h * 0.1) };
    let key = Key::new(look, h - fork, crown, leaves, seed);
    let (tall, rad) = key.dims();
    l.stands.push(Stand { key, at: at(fork), yaw: unit(seed >> 4) * 6.28, scale: Vec3::new(crown / rad, (h - fork) / tall, crown / rad), foot: Vec2::new(tr, fork), far: false });
}

fn street_sign(c: &mut Chunks, map: &MapData, pos: MapVec2) {
    let (plates, plate) = (sign_plates(map, pos), low_signs(map));
    let (bg, fg) = match sim::map::country(map) {
        "US" | "CA" => ([18, 104, 66], [250, 250, 246]),
        "GB" | "IE" | "AU" | "NZ" | "DE" => ([246, 246, 242], [22, 22, 24]),
        "NL" => ([246, 246, 242], [26, 46, 120]),
        _ => ([30, 58, 138], [250, 250, 246]),
    };
    let l = c.at(pos);
    let base_z = map.ground_height(pos);
    if !plate {
        l.solid.paint(candy(162, 166, 170), Surface::Galvanised, 0.0).lathe(to_bevy(pos, 0.0), &[(0.042, 0.0), (0.042, 3.05)], 8);
    }
    let mut lamps = Vec::new();
    let mut marks = props::Marks { glow: &mut l.glow, water: &mut l.water, glass: &mut l.glass, leaf: &mut l.leaf, lamps: &mut lamps, signs: &mut l.signs };
    for (i, sim::map::SignPlate { at, along: d, text, w }) in plates.into_iter().enumerate() {
        let (y, h) = if plate { (0.82 + map.ground_height(at) - base_z, 0.28) } else { (2.92 - 0.24 * i as f32, 0.23) };
        crate::fixtures::street_plate(&mut Kit::new(&mut l.solid, to_bevy(at, 0.0), d.y.atan2(d.x)), &mut marks, Vec3::Y * y, w, h, bg, fg, &text, plate, true, plate);
    }
}

fn prop(c: &mut Chunks, kind: PropKind, pos: MapVec2, facing: Option<MapVec2>, lamps: &mut Vec<Vec3>, map: &MapData, detail: Option<&sim::map::FixtureDetail>) {
    use area::FixtureKind as F;
    let axial = matches!(kind, PropKind::UtilityPole | PropKind::Fixture(F::UtilityPole | F::TrafficCalming));
    let facing = facing.or_else(|| axial.then(|| map.nearest_road_segment(pos).map(|(_, _, _, dir)| dir)).flatten());
    let yaw = facing.map_or_else(|| prop_yaw(pos), |f| f.x.atan2(-f.y));
    let median = map.roads.iter().filter(|w| { let d = dist_to_way(pos, w); d > w.width * 0.5 && d < w.width * 0.5 + 3.0 }).count() >= 2;
    let l = c.at(pos);
    let mut marks = props::Marks { glow: &mut l.glow, water: &mut l.water, glass: &mut l.glass, leaf: &mut l.leaf, lamps, signs: &mut l.signs };
    props::prop(&mut Kit::new(&mut l.solid, to_bevy(pos, 0.0), yaw), &mut marks, kind, &props::Street { map, country: sim::map::country(map), detail, pos, median, seed: vary(pos.x, pos.y, 5) });
}

pub fn build(map: &MapData) -> StaticWorld {
    build_observed(map, &mut |_, _| {})
}

pub fn build_observed(map: &MapData, seen: &mut dyn FnMut(Owner, Drawn)) -> StaticWorld {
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

    let mut stands = Vec::new();
    crate::ground::build(&mut chunks, &mut ground, &mut stands, map);
    seen(Owner::Ways, Drawn { chunks: &chunks, marks: &BTreeMap::new() });
    let marks = chunks.mark();
    crate::ground::bridges(&mut chunks, map);
    seen(Owner::Bridges, Drawn { chunks: &chunks, marks: &marks });
    let marks = chunks.mark();
    crate::drainage::build(&mut chunks, map);
    seen(Owner::Drains, Drawn { chunks: &chunks, marks: &marks });
    for (i, y) in map.yard_objects.iter().enumerate() {
        let marks = chunks.mark();
        yard_object(&mut chunks, &mut pools, y, i as u32, map);
        if y.kind != YardKind::Steps {
            let height = (!matches!(y.kind, YardKind::Patio | YardKind::Driveway | YardKind::GardenBed)).then(|| map.yard_base(&y.outline));
            chunks.finish(&marks, map, height);
        }
        seen(Owner::Yard(i), Drawn { chunks: &chunks, marks: &marks });
    }
    for (i, t) in map.things.iter().enumerate() {
        let marks = chunks.mark();
        let plant = if t.growing == sim::humans::Growing::Nothing { 0.0 } else { 1.0 };
        let (mesh, leaf) = crate::furnishings::mesh(t, t.seeds, plant, false);
        let pose = crate::furnishings::transform(t, map, false);
        let l = chunks.at(t.pos);
        l.solid.append_transformed(&mesh, &pose);
        l.leaf.append(&leaf, &pose);
        seen(Owner::Thing(i), Drawn { chunks: &chunks, marks: &marks });
    }
    for (i, b) in map.buildings.iter().enumerate() {
        let marks = chunks.mark();
        let pool_start = pools.mark();
        let mut relative = b.clone();
        relative.base_m = 0.0;
        buildings::building(chunks.at(centroid(&b.footprint)), &mut pools, &mut glazed, &relative, i, map);
        chunks.finish(&marks, map, Some(b.base_m));
        seen(Owner::Building(i), Drawn { chunks: &chunks, marks: &marks });
        pools.translate_from(pool_start, b.base_m);
    }
    for fi in 0..map.fences.len() {
        let marks = chunks.mark();
        let pool_start = pools.mark();
        fence(&mut chunks, &mut pools, map, fi);
        chunks.finish(&marks, map, None);
        seen(Owner::Fence(fi), Drawn { chunks: &chunks, marks: &marks });
        pools.drape_from(pool_start, map);
    }
    for (i, d) in map.drainpipes.iter().enumerate() {
        let marks = chunks.mark();
        drainpipe(&mut chunks, map, d);
        chunks.finish(&marks, map, Some(map.buildings.get(d.building as usize).map_or_else(|| map.ground_height(d.pos), |b| b.base_m)));
        seen(Owner::Pipe(i), Drawn { chunks: &chunks, marks: &marks });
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
            let look = flora::tree::tree_look(record[pi], flora::tree::home(map), vary(p.pos.x, p.pos.y, 5) >> 3);
            let leaves = if flora::tree::evergreen(record[pi], look) { (1.0, 0.0) } else { foliage() };
            tree(&mut chunks, p.pos, h, trunk, crown, low, look, leaves);
            if let Some(tr) = record[pi] {
                if !tr.palm && (tr.hollow_m.is_some() || tr.nest || tr.height_m >= 5.0) {
                    let l = chunks.at(p.pos);
                    let mut k = Kit::new(&mut l.solid, to_bevy(p.pos, 0.0), 0.0);
                    let stem = sim::map::tree_stem(h, trunk);
                    let top = sim::motion::world::CANOPY_FRACTION * h;
                    let bough_y = (low + 0.55).min(top - 0.6).max(2.0);
                    let reach = (crown * 0.48).clamp(stem + 0.55, 2.0);
                    if tr.height_m >= 5.0 {
                        let seed = vary(p.pos.x, p.pos.y, 13);
                        let br = (stem * 0.4).clamp(0.055, 0.11);
                        k.paint(candy(90, 70, 52), Surface::Bark, 0.2);
                        for j in 0..3 {
                            let ang = (seed % 360) as f32 * 0.01745 + j as f32 * (std::f32::consts::TAU / 3.0);
                            let (s, c) = ang.sin_cos();
                            k.taper(Vec3::new(c * stem * 0.5, bough_y, -s * stem * 0.5), Vec3::new(c * reach, bough_y + reach * 0.52, -s * reach), br, br * 0.45, 7);
                        }
                    }
                    if let Some(hm) = tr.hollow_m {
                        let ang = (vary(p.pos.x, p.pos.y, 29) % 360) as f32 * 0.01745;
                        let dir = Vec3::new(ang.cos(), 0.0, -ang.sin());
                        k.paint(candy(18, 13, 10), Surface::Plain, 0.0)
                            .ball(dir * (stem * 0.80) + Vec3::Y * hm, Vec3::new(0.065, 0.12, 0.065));
                    }
                    if tr.nest {
                        let ny = (bough_y + 0.32).min(h * 0.68);
                        k.paint(candy(118, 92, 62), Surface::Bark, 0.3)
                            .turn(Vec3::new(stem + 0.36, ny, 0.12), Vec3::Y, &[(0.06, 0.0), (0.19, 0.05), (0.21, 0.11), (0.16, 0.12), (0.13, 0.06)], 12);
                    }
                }
            }
            if sim::map::is_fruit_tree(map, pi) {
                let l = chunks.at(p.pos);
                let mut k = Kit::new(&mut l.solid, to_bevy(p.pos, 0.0), 0.0);
                let seed = vary(p.pos.x, p.pos.y, 19);
                let mast = record[pi].and_then(|t| t.genus).is_some_and(|g| matches!(g, area::TreeGenus::Quercus | area::TreeGenus::Fagus | area::TreeGenus::Juglans | area::TreeGenus::Corylus | area::TreeGenus::Aesculus));
                let col = if mast {
                    candy(114, 78, 42)
                } else {
                    match record[pi].and_then(|t| t.genus) {
                        Some(area::TreeGenus::Pyrus | area::TreeGenus::Olea) => candy(142, 162, 54),
                        Some(area::TreeGenus::Prunus | area::TreeGenus::Crataegus | area::TreeGenus::Sorbus | area::TreeGenus::Ilex) => candy(174, 34, 38),
                        Some(area::TreeGenus::Ficus) => candy(112, 48, 92),
                        _ => [candy(196, 48, 38), candy(210, 152, 42)][(seed % 2) as usize],
                    }
                };
                k.paint(col, Surface::Plain, 0.25);
                let r_base = (trunk + 0.45).min(crown * 0.65);
                let ground_r = if mast { 0.026 } else { 0.038 };
                for j in 0..7u32 {
                    let a = j as f32 * 2.399 + (seed & 15) as f32;
                    let d = r_base + (j as f32 * 0.16);
                    k.ball(Vec3::new(a.cos() * d, ground_r, a.sin() * d), Vec3::splat(ground_r));
                }
                if !mast {
                    for j in 0..8u32 {
                        let a = j as f32 * 1.97 + ((seed >> 4) & 15) as f32;
                        let d = (crown * (0.28 + 0.24 * ((j % 3) as f32 / 2.0))).max(0.45);
                        let y = (low + 1.1 + (j % 4) as f32 * 0.35).min(h * 0.78);
                        k.ball(Vec3::new(a.cos() * d, y, a.sin() * d), Vec3::splat(0.042));
                    }
                }
            }
        } else if p.kind == PropKind::StreetSign {
            street_sign(&mut chunks, map, p.pos);
        } else if p.kind != PropKind::Hedge {
            prop(&mut chunks, p.kind, p.pos, map.facing_of(p.pos), &mut lamps, map, map.fixture_details.iter().find(|d| d.prop == pi as u32));
        }
        let base = map.ground_height(p.pos);
        chunks.finish(&marks, map, Some(base));
        seen(Owner::Prop(pi), Drawn { chunks: &chunks, marks: &marks });
        for lamp in &mut lamps[lamp_start..] { lamp.y += base; }
    }
    overhead_wires(&mut chunks, map);
    step_handrails(&mut chunks, map);
    for &bulb in &lamps {
        pool_disc(&mut pools, Vec3::new(bulb.x, 0.07 + map.ground_height(MapVec2::new(bulb.x, -bulb.z)), bulb.z), 7.5, (255, 168, 80), 0.55);
    }
    stands.extend(chunks.0.values_mut().flat_map(|l| std::mem::take(&mut l.stands)));
    let signs = chunks.0.values_mut().flat_map(|l| std::mem::take(&mut l.signs)).collect();
    let cars = chunks.0.values_mut().flat_map(|l| std::mem::take(&mut l.cars)).collect();
    StaticWorld { ground, chunks: chunks.0, lamps, pools, signs, glazed, stands, cars }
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
            let mut f = sim::map::Fence::of(vec![MapVec2::new(0.0, 0.0), MapVec2::new(4.0, 0.0)], 1.8, sim::map::FenceMaterial::Wood);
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
                if uv[tri[0] as usize] != [Surface::Timber as u8 as f32, 0.9] { continue; }
                let y = tri.iter().map(|&i| points[i as usize][1]).sum::<f32>() / 3.0;
                assert!(f.horizontal_members().iter().any(|&(lo, hi)| y >= lo - 0.0001 && y <= hi + 0.0001));
            }
        }
    }

    #[test]
    fn crowns_fill_their_measured_extent_and_bare_out_in_winter() {
        for look in [TreeLook::Oak, TreeLook::Birch, TreeLook::Cypress, TreeLook::Willow, TreeLook::Fir] {
            let mut seen = Vec::new();
            for leaves in [(0.0, 0.0), (1.0, 0.0)] {
                let mut chunks = Chunks(BTreeMap::new());
                tree(&mut chunks, MapVec2::new(0.0, 0.0), 10.0, 0.2, 3.0, 2.0, look, leaves);
                let l = chunks.0.into_values().next().unwrap();
                let s = l.stands[0];
                let model = flora::tree::model(s.key);
                let reach = model.near.pos.iter().map(|p| Vec3::from(*p) * s.scale).fold((0.0f32, 0.0f32), |(r, y), p| (r.max(p.xz().length()), y.max(p.y)));
                assert!((2.6..=3.02).contains(&reach.0) && (9.6..=10.05).contains(&(reach.1 + s.at.y)), "{look:?} {leaves:?} {reach:?}");
                seen.push(s.key.bare());
            }
            assert_eq!(seen, [true, false]);
        }
    }

    #[test]
    fn rendered_step_treads_match_shared_physical_profile() {
        let map = sim::map::test_map();
        let steps = sim::map::YardObject { kind: YardKind::Steps, outline: vec![MapVec2::new(0.0, 0.0), MapVec2::new(1.0, 0.0), MapVec2::new(1.0, 1.5), MapVec2::new(0.0, 1.5)], height_m: 0.9, colour: None, surface: None, source: sim::map::Source::Generated };
        let mut chunks = Chunks(BTreeMap::new());
        yard_object(&mut chunks, &mut Geo::default(), &steps, 0, &map);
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
