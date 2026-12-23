mod roots;
pub(crate) use roots::RootHeights;

use crate::camera::controls::View;
use crate::defs::Defs;
use crate::material::Table;
use crate::TheMap;
use bevy::camera::visibility::VisibilityRange;
use bevy::prelude::*;
use map::gx::GridMap;
use map::schema::{Map, Terrain};
use render_kit::plane::{inside, seg_dist};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct GrassDef {
    pub material: String,
    pub patch: f64,
    pub rings: Vec<[f64; 3]>,
    pub blade: [f64; 2],
    pub colour: [u8; 3],
    pub tint: f64,
    pub foot_sky: f64,
    pub clear: f64,
    pub edge: f64,
    pub edge_gain: f64,
    pub trample: f64,
    pub push: f64,
    pub trample_step: f64,
}

fn lawns(map: &Map) -> Vec<usize> {
    let kinds = map::defs::raw("render/surfaces").ok();
    let is_grass = |k: &str| kinds.as_ref().and_then(|v| v.get("kind")).and_then(|t| t.get(k)).and_then(|r| r.get("material")).and_then(|m| m.as_str()) == Some("grass");
    map.surfaces.iter().enumerate().filter(|(_, s)| is_grass(&s.kind) || matches!(s.kind.as_str(), "forest_floor" | "mulch" | "bed")).map(|(i, _)| i).collect()
}

pub(crate) fn is_excluded_surface(kind: &str) -> bool {
    matches!(
        kind,
        "patio"
            | "deck"
            | "pool_deck"
            | "walk"
            | "driveway"
            | "paving"
            | "paved"
            | "paving_stones"
            | "fine_gravel"
            | "concrete"
            | "concrete_road"
            | "asphalt"
            | "turning_head"
            | "parking_lane"
            | "parking_bay"
            | "cycle_track"
            | "island"
            | "pool"
            | "hot_tub"
            | "tree_pit"
            | "apron"
            | "sett"
            | "sidewalk"
            | "plaza"
            | "rubber"
            | "acrylic"
            | "track"
            | "water"
    )
}

type Box2 = [f64; 4];

fn bounds<'a>(pts: impl Iterator<Item = &'a [f64; 2]>) -> Box2 {
    pts.fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |b, p| [b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])])
}

fn meets(a: Box2, b: Box2) -> bool {
    a[0] <= b[2] && b[0] <= a[2] && a[1] <= b[3] && b[1] <= a[3]
}

const RAISED_M: f64 = 0.05;

struct Near {
    excluded: Vec<PatchLawn>,
    flat: Vec<PatchLawn>,
    flat_lines: Vec<([f64; 2], [f64; 2])>,
    raised: Vec<PatchLawn>,
    lines: Vec<([f64; 2], [f64; 2])>,
    points: Vec<([f64; 2], f64)>,
}

impl Near {
    fn blocks_all(&self) -> bool {
        self.excluded.iter().any(|x| matches!(x, PatchLawn::All)) || (self.raised.is_empty() && self.flat.iter().any(|x| matches!(x, PatchLawn::All)))
    }

    fn clear(&self, p: [f64; 2], c: f64) -> bool {
        let above = !self.flat.is_empty() && self.raised.iter().any(|r| r.contains(p));
        !self.excluded.iter().any(|r| r.contains(p))
            && (above || (!self.flat.iter().any(|r| r.contains(p)) && !self.flat_lines.iter().any(|(a, b)| seg_dist(p, *a, *b) < c)))
            && !self.lines.iter().any(|(a, b)| seg_dist(p, *a, *b) < c)
            && !self.points.iter().any(|(q, r)| {
                let (dx, dy, lim) = (q[0] - p[0], q[1] - p[1], c + r);
                dx * dx + dy * dy < lim * lim
            })
    }
}

pub struct Index {
    banks: Option<map::ground::Ground>,
    inv_cell: f64,
    lawns: Vec<(Box2, usize)>,
    lawn_cells: GridMap<(i64, i64), Vec<usize>>,
    buildings: GridMap<(i64, i64), Vec<usize>>,
    building_bb: Vec<Box2>,
    paved: Vec<(Box2, usize)>,
    paved_cells: GridMap<(i64, i64), Vec<usize>>,
    waters: Vec<(Box2, usize)>,
    water_cells: GridMap<(i64, i64), Vec<usize>>,
    lines: Vec<(Box2, [f64; 2], [f64; 2])>,
    line_cells: GridMap<(i64, i64), Vec<usize>>,
    crowns: GridMap<(i64, i64), Vec<usize>>,
    points: GridMap<(i64, i64), Vec<([f64; 2], f64)>>,
}

impl Index {
    pub(crate) fn new(map: &Map, cell: f64, bare: &[([f64; 2], f64)]) -> Index {
        let inv_cell = 1.0 / cell.max(1.0);
        let at = |v: f64| (v * inv_cell).floor() as i64;
        let insert_box = |cells: &mut GridMap<(i64, i64), Vec<usize>>, b: Box2, idx: usize| {
            for j in at(b[1])..=at(b[3]) {
                for i in at(b[0])..=at(b[2]) {
                    cells.entry((i, j)).or_default().push(idx);
                }
            }
        };
        let lawns: Vec<(Box2, usize)> = lawns(map).into_iter().map(|i| (bounds(map.surfaces[i].rings.iter().flatten()), i)).collect();
        let mut lawn_cells = GridMap::default();
        for (li, &(b, _)) in lawns.iter().enumerate() {
            if b[0] <= b[2] {
                insert_box(&mut lawn_cells, b, li);
            }
        }
        let mut buildings = GridMap::default();
        let mut building_bb = Vec::with_capacity(map.buildings.len());
        for (i, x) in map.buildings.iter().enumerate() {
            let b = bounds(x.rings.iter().flatten());
            building_bb.push(b);
            if b[0] <= b[2] {
                insert_box(&mut buildings, b, i);
            }
        }
        let mut paved = Vec::new();
        let mut paved_cells = GridMap::default();
        for (i, s) in map.surfaces.iter().enumerate() {
            if !is_excluded_surface(&s.kind) || s.rings.is_empty() {
                continue;
            }
            let b = bounds(s.rings.iter().flatten());
            if b[0] <= b[2] {
                let pi = paved.len();
                paved.push((b, i));
                insert_box(&mut paved_cells, b, pi);
            }
        }
        let mut waters = Vec::new();
        let mut water_cells = GridMap::default();
        for (i, w) in map.water.iter().enumerate() {
            if w.rings.is_empty() {
                continue;
            }
            let b = bounds(w.rings.iter().flatten());
            if b[0] <= b[2] {
                let wi = waters.len();
                waters.push((b, i));
                insert_box(&mut water_cells, b, wi);
            }
        }
        let mut lines = vec![];
        let mut line_cells = GridMap::default();
        for br in &map.barriers {
            for w in br.line.windows(2) {
                let b = bounds([&w[0], &w[1]].into_iter());
                let idx = lines.len();
                lines.push((b, w[0], w[1]));
                insert_box(&mut line_cells, b, idx);
            }
        }
        let mut points: GridMap<(i64, i64), Vec<([f64; 2], f64)>> = GridMap::default();
        let mut add_pt = |p: [f64; 2], r: f64| {
            let b = [p[0] - r, p[1] - r, p[0] + r, p[1] + r];
            for j in at(b[1])..=at(b[3]) {
                for i in at(b[0])..=at(b[2]) {
                    points.entry((i, j)).or_default().push((p, r));
                }
            }
        };
        for q in &map.props {
            if matches!(q.kind.as_str(), "daisy" | "clover" | "leaf_litter" | "puddle") {
                continue;
            }
            add_pt(q.p, 0.0);
        }
        for &(q, r) in bare {
            add_pt(q, r);
        }
        let mut crowns = GridMap::default();
        for (ti, t) in map.trees.iter().enumerate() {
            if t.leaf == "broadleaved" {
                let r = litter_radius(t);
                insert_box(&mut crowns, [t.p[0] - r, t.p[1] - r, t.p[0] + r, t.p[1] + r], ti);
            }
            add_pt(t.p, t.trunk / 2.0);
        }
        for t in &map.tunnels {
            for (_, p) in t.portal.iter().zip([t.line.first(), t.line.last()]).filter(|(open, _)| **open) {
                if let Some(p) = p {
                    add_pt(*p, t.width / 2.0);
                }
            }
        }
        Index {
            banks: map.barriers.iter().any(|br| br.kind == map::ground::RETAINING).then(|| map::ground::Ground::new(map)).flatten(),
            inv_cell,
            lawns,
            lawn_cells,
            buildings,
            building_bb,
            paved,
            paved_cells,
            waters,
            water_cells,
            lines,
            line_cells,
            crowns,
            points,
        }
    }

    fn has_lawn(&self, b: Box2) -> bool {
        let at = |v: f64| (v * self.inv_cell).floor() as i64;
        for j in at(b[1])..=at(b[3]) {
            for i in at(b[0])..=at(b[2]) {
                if let Some(ls) = self.lawn_cells.get(&(i, j)) {
                    if ls.iter().any(|&li| meets(self.lawns[li].0, b)) {
                        return true;
                    }
                }
            }
        }
        false
    }

    fn lawns_near(&self, b: Box2) -> Vec<usize> {
        let at = |v: f64| (v * self.inv_cell).floor() as i64;
        let (i0, i1, j0, j1) = (at(b[0]), at(b[2]), at(b[1]), at(b[3]));
        let mut out = Vec::new();
        for j in j0..=j1 {
            for i in i0..=i1 {
                if let Some(ls) = self.lawn_cells.get(&(i, j)) {
                    for &li in ls {
                        if meets(self.lawns[li].0, b) && !out.contains(&li) {
                            out.push(li);
                        }
                    }
                }
            }
        }
        out.sort_unstable();
        out
    }

    fn near(&self, map: &Map, area: Box2, grown: Box2) -> Near {
        let at = |v: f64| (v * self.inv_cell).floor() as i64;
        let (i0, i1, j0, j1) = (at(grown[0]), at(grown[2]), at(grown[1]), at(grown[3]));
        let mut seen_b: GridMap<usize, ()> = GridMap::default();
        let mut seen_p: GridMap<usize, ()> = GridMap::default();
        let mut seen_w: GridMap<usize, ()> = GridMap::default();
        let mut excluded = vec![];
        let (mut flat, mut flat_lines, mut raised) = (vec![], vec![], vec![]);
        for li in self.lawns_near(area) {
            let s = &map.surfaces[self.lawns[li].1];
            if s.lift > RAISED_M && matches!(s.kind.as_str(), "grass" | "lawn" | "verge") {
                raised.extend(PatchLawn::from_rings(&s.rings, area));
            }
        }
        let mut seen_l: GridMap<usize, ()> = GridMap::default();
        let mut lines = vec![];
        let mut pts = vec![];
        for j in j0..=j1 {
            for i in i0..=i1 {
                if let Some(bs) = self.buildings.get(&(i, j)) {
                    for &bi in bs {
                        if seen_b.insert(bi, ()).is_none() && meets(self.building_bb[bi], area) {
                            if let Some(mask) = PatchLawn::from_rings(&map.buildings[bi].rings, area) {
                                excluded.push(mask);
                            }
                        }
                    }
                }
                if let Some(ps) = self.paved_cells.get(&(i, j)) {
                    for &pi in ps {
                        if seen_p.insert(pi, ()).is_none() && meets(self.paved[pi].0, grown) {
                            let si = self.paved[pi].1;
                            let rings = &map.surfaces[si].rings;
                            let low = map.surfaces[si].lift <= RAISED_M;
                            if meets(self.paved[pi].0, area) {
                                if let Some(mask) = PatchLawn::from_rings(rings, area) {
                                    if low { flat.push(mask) } else { excluded.push(mask) }
                                }
                            }
                            for ring in rings {
                                for w in ring.windows(2) {
                                    let sb = [w[0][0].min(w[1][0]), w[0][1].min(w[1][1]), w[0][0].max(w[1][0]), w[0][1].max(w[1][1])];
                                    if meets(sb, grown) {
                                        if low { flat_lines.push((w[0], w[1])) } else { lines.push((w[0], w[1])) }
                                    }
                                }
                            }
                        }
                    }
                }
                if let Some(ws) = self.water_cells.get(&(i, j)) {
                    for &wi in ws {
                        if seen_w.insert(wi, ()).is_none() && meets(self.waters[wi].0, area) {
                            let idx = self.waters[wi].1;
                            if let Some(mask) = PatchLawn::from_rings(&map.water[idx].rings, area) {
                                excluded.push(mask);
                            }
                        }
                    }
                }
                if let Some(ls) = self.line_cells.get(&(i, j)) {
                    for &li in ls {
                        if seen_l.insert(li, ()).is_none() && meets(self.lines[li].0, grown) {
                            lines.push((self.lines[li].1, self.lines[li].2));
                        }
                    }
                }
                if let Some(ps) = self.points.get(&(i, j)) {
                    for &(q, r) in ps {
                        if meets([q[0] - r, q[1] - r, q[0] + r, q[1] + r], grown) {
                            pts.push((q, r));
                        }
                    }
                }
            }
        }
        Near { excluded, flat, flat_lines, raised, lines, points: pts }
    }
}

#[inline]
fn terrain_height_and_grad(t: &Terrain, p: [f64; 2]) -> (f64, f64, f64) {
    let inv_cell = 1.0 / t.cell;
    let fx = ((p[0] - t.x0) * inv_cell).clamp(0.0, (t.nx - 1) as f64);
    let fy = ((p[1] - t.y0) * inv_cell).clamp(0.0, (t.ny - 1) as f64);
    let (i, j) = ((fx as usize).min(t.nx - 2), (fy as usize).min(t.ny - 2));
    let (u, v) = (fx - i as f64, fy - j as f64);
    let row0 = j * t.nx + i;
    let row1 = row0 + t.nx;
    let z00 = t.z[row0] as f64;
    let z10 = t.z[row0 + 1] as f64;
    let z01 = t.z[row1] as f64;
    let z11 = t.z[row1 + 1] as f64;
    if u >= v {
        let z = z00 + u * (z10 - z00) + v * (z11 - z10);
        (z, (z10 - z00) * inv_cell, (z11 - z10) * inv_cell)
    } else {
        let z = z00 + v * (z01 - z00) + u * (z11 - z01);
        (z, (z11 - z01) * inv_cell, (z01 - z00) * inv_cell)
    }
}

enum PatchLawn {
    All,
    Edges(Vec<(f64, f64, f64, f64)>),
}

impl PatchLawn {
    fn from_rings(rings: &[Vec<[f64; 2]>], area: Box2) -> Option<PatchLawn> {
        let mut touches = false;
        for ring in rings {
            let n = ring.len();
            for i in 0..n {
                let (a, b) = (ring[i], ring[(i + 1) % n]);
                let sb = [a[0].min(b[0]), a[1].min(b[1]), a[0].max(b[0]), a[1].max(b[1])];
                if meets(sb, area) {
                    touches = true;
                    break;
                }
            }
            if touches {
                break;
            }
        }
        if !touches {
            let mid = [(area[0] + area[2]) * 0.5, (area[1] + area[3]) * 0.5];
            return inside(rings, mid).then_some(PatchLawn::All);
        }
        let mut edges = Vec::new();
        for ring in rings {
            let n = ring.len();
            for i in 0..n {
                let (a, b) = (ring[i], ring[(i + 1) % n]);
                if a[1] == b[1] {
                    continue;
                }
                let y_lo = a[1].min(b[1]);
                let y_hi = a[1].max(b[1]);
                if y_hi > area[1] && y_lo <= area[3] && a[0].max(b[0]) > area[0] {
                    edges.push((a[0], a[1], b[1], (b[0] - a[0]) / (b[1] - a[1])));
                }
            }
        }
        Some(PatchLawn::Edges(edges))
    }

    #[inline]
    fn contains(&self, p: [f64; 2]) -> bool {
        match self {
            PatchLawn::All => true,
            PatchLawn::Edges(edges) => {
                let mut c = false;
                for &(ax, ay, by, slope) in edges {
                    if (ay > p[1]) != (by > p[1]) && p[0] < ax + (p[1] - ay) * slope {
                        c = !c;
                    }
                }
                c
            }
        }
    }
}

fn litter_radius(t: &map::schema::Tree) -> f64 {
    (if t.crown > 0.5 { t.crown } else { t.height * 0.65 } * 0.68).clamp(0.8, 11.0)
}

fn fallen_leaf(mesh: &mut render_kit::Mesh, sky: &mut Vec<f32>, p: [f64; 3], slope: [f64; 2], r: &mut sim::replay::rng::Rng) {
    let (sin, cos) = (r.f() * std::f64::consts::TAU).sin_cos();
    let length = 0.048 + 0.071 * r.f();
    let width = length * (0.19 + 0.18 * r.f());
    let curl = length * (0.06 + 0.15 * r.f());
    let point = |u: f64, v: f64, h: f64| {
        let dx = length * u * cos - width * v * sin;
        let dy = length * u * sin + width * v * cos;
        [p[0] + dx, p[1] + dy, p[2] + slope[0] * dx + slope[1] * dy + 0.003 + curl * h]
    };
    let tones = [[133, 92, 49], [159, 117, 57], [96, 71, 44], [145, 131, 63], [111, 92, 59], [105, 104, 53]];
    let tone = tones[(r.f() * tones.len() as f64) as usize % tones.len()];
    let tint = |k: f64| tone.map(|v| (v as f64 * k) as u8);
    let start = mesh.positions.len();
    let lobes = r.f() < 0.44;
    let rib = |u: f64| point(u, 0.0, 0.08 + 1.7 * (u + 0.08).powi(2));
    let sine = r.f() * std::f64::consts::TAU;
    for side in [-1.0, 1.0] {
        let mut edge = rib(-0.5);
        let mut vein = edge;
        for i in 1..=10 {
            let f = i as f64 * 0.1;
            let u = f - 0.5;
            let span = (std::f64::consts::PI * f).sin().max(0.0).powf(0.67) * (1.19 - f * 0.46);
            let notch = if i % 2 == 0 { if lobes { 0.61 } else { 0.91 } } else { 1.0 };
            let v = side * notch * span * (0.93 + 0.14 * r.f());
            let fold = 0.08 + 1.7 * (u + 0.08).powi(2) + v.abs() * (0.32 + 0.25 * (sine + 7.0 * f + side).cos());
            let next_edge = if i == 10 { rib(0.5) } else { point(u + 0.055 * v.abs(), v, fold) };
            let next_vein = rib(u);
            let outer = tint((0.68 + 0.29 * r.f() + 0.09 * side) * notch.sqrt());
            let center = tint(1.12 + 0.13 * f);
            let mut triangle = |a, b, c, x, y, z| {
                if side > 0.0 {
                    mesh.push_nc(a, b, c, None, [x, y, z]);
                } else {
                    mesh.push_nc(a, c, b, None, [x, z, y]);
                }
            };
            if i > 1 {
                triangle(vein, next_vein, edge, center, center, outer);
            }
            if i < 10 {
                triangle(next_vein, next_edge, edge, center, outer, tint(0.86));
            }
            vein = next_vein;
            edge = next_edge;
        }
    }
    mesh.push(point(-0.69, 0.0, 0.03), point(-0.47, -0.044, 0.4), point(-0.47, 0.044, 0.4), tint(0.72));
    sky.extend(std::iter::repeat_n(0.67, mesh.positions.len() - start));
}

fn duff(mesh: &mut render_kit::Mesh, sky: &mut Vec<f32>, p: [f64; 3], slope: [f64; 2], r: &mut sim::replay::rng::Rng) {
    let start = mesh.positions.len();
    let point = |x: f64, y: f64, h: f64| [p[0] + x, p[1] + y, p[2] + slope[0] * x + slope[1] * y + h];
    for _ in 0..3 + r.below(7) {
        let (x, y) = (r.range(-0.068, 0.068), r.range(-0.068, 0.068));
        let (s, c) = (r.f() * std::f64::consts::TAU).sin_cos();
        let len = r.range(0.011, 0.037);
        let spread = len * r.range(0.19, 0.54);
        let high = r.range(0.004, 0.012);
        let warm = r.range(0.5, 1.27);
        let tone = |k: f64| [128.0, 89.0, 45.0].map(|v| (k * v * warm) as u8);
        let a = point(x - c * len, y - s * len, 0.002);
        let b = point(x + c * len, y + s * len, high * 0.67);
        let v = point(x, y, high);
        for side in [-1.0, 1.0] {
            let edge = point(x - side * s * spread, y + side * c * spread, 0.002);
            let (first, last) = if side > 0.0 { (a, b) } else { (b, a) };
            mesh.push_nc(first, v, edge, None, [tone(0.54), tone(1.18), tone(0.84)]);
            mesh.push_nc(v, last, edge, None, [tone(1.18), tone(0.72), tone(0.84)]);
        }
    }
    if r.chance(0.44) {
        let (s, c) = (r.f() * std::f64::consts::TAU).sin_cos();
        let len = r.range(0.065, 0.13);
        let mut previous = None;
        for i in 0..=5 {
            let t = i as f64 / 5.0;
            let reach = (t - 0.5) * len;
            let drift = r.range(-0.004, 0.004);
            let radius = 0.0045 - 0.003 * t;
            let ring: [[f64; 3]; 6] = std::array::from_fn(|j| {
                let (sn, cs) = (j as f64 * std::f64::consts::TAU / 6.0).sin_cos();
                let offset = drift + cs * radius;
                point(reach * c - offset * s, reach * s + offset * c, radius * (0.85 + sn))
            });
            if let Some(old) = previous {
                let old: [[f64; 3]; 6] = old;
                for j in 0..6 {
                    let k = (j + 1) % 6;
                    mesh.push(old[j], old[k], ring[j], [75, 57, 42]);
                    mesh.push(ring[j], old[k], ring[k], [82, 63, 48]);
                }
            }
            previous = Some(ring);
        }
    }
    sky.extend(std::iter::repeat_n(0.58, mesh.positions.len() - start));
}

fn ground_rosette(mesh: &mut render_kit::Mesh, sky: &mut Vec<f32>, p: [f64; 3], slope: [f64; 2], r: &mut sim::replay::rng::Rng) {
    let angle = r.f() * std::f64::consts::TAU;
    let size = 0.06 + r.f() * 0.098;
    let warmth = r.f();
    let start = mesh.positions.len();
    for i in 0..7 {
        let (s, c) = (angle + i as f64 * 2.39996 + 0.4 * r.f()).sin_cos();
        let span = size * (0.46 + 0.54 * r.f());
        let width = (0.10 + 0.13 * r.f()) * span;
        let lift = (0.24 + 0.65 * r.f()) * span;
        let tint = |k: f64| [(k * (55.0 + 38.0 * warmth)) as u8, (k * (88.0 + 23.0 * warmth)) as u8, (k * 41.0) as u8];
        let at = |u: f64, v: f64, h: f64| {
            let dx = u * span * c - v * width * s;
            let dy = u * span * s + v * width * c;
            [p[0] + dx, p[1] + dy, p[2] + dx * slope[0] + dy * slope[1] + h * lift]
        };
        let tip = at(1.0, 0.0, 0.62 + 0.31 * r.f());
        let vein = at(0.58, 0.0, 0.92);
        let left = at(0.51, 1.0, 0.71);
        let right = at(0.51, -1.0, 0.77);
        let root = at(0.0, 0.0, -0.02);
        for (side, mid, color) in [(left, true, tint(0.78)), (right, false, tint(0.94))] {
            if mid {
                mesh.push_nc(root, vein, side, None, [tint(0.38), tint(1.18), color]);
                mesh.push_nc(vein, tip, side, None, [tint(1.18), tint(1.08), color]);
            } else {
                mesh.push_nc(root, side, vein, None, [tint(0.38), color, tint(1.18)]);
                mesh.push_nc(vein, side, tip, None, [tint(1.18), color, tint(1.08)]);
            }
        }
    }
    sky.extend(std::iter::repeat_n(0.72, mesh.positions.len() - start));
}

fn grass_roots(at: [f64; 2], patch: f64, density: f64) -> impl Iterator<Item = ([f64; 2], f64, sim::replay::rng::Rng)> {
    let n = (patch * 2.0).ceil() as i64;
    let cell = patch / n as f64;
    let origin = at.map(|v| (v / patch).round() as i64 * n);
    (0..n * n).flat_map(move |k| {
        let (i, j) = (k % n, k / n);
        let seed = ((origin[0] + i) as u32 as u64) << 32 | (origin[1] + j) as u32 as u64;
        let mut r = sim::replay::rng::Rng::new(seed ^ 0x3472_d8f5_01cb_46ab);
        let offset = r.f();
        let count = (cell * cell * density + offset) as u64;
        let (x, y) = (r.f(), r.f());
        let flip = r.chance(0.5);
        (0..count).map(move |sample| {
            let mut blade = r.fork(sample);
            let u = (x + sample as f64 * 0.754877666 + blade.f() * 0.041).fract();
            let v = (y + sample as f64 * 0.569840291 + blade.f() * 0.041).fract();
            let (u, v) = if flip { (v, u) } else { (u, v) };
            ([at[0] + (i as f64 + u) * cell, at[1] + (j as f64 + v) * cell], (sample as f64 + 1.0 - offset) / (cell * cell), blade)
        })
    })
}

fn blended_patch(map: &Map, index: &Index, d: &GrassDef, at: [f64; 2], corners: [[f64; 3]; 4], hole: Option<([f64; 2], f64)>) -> (render_kit::Mesh, Vec<f32>, Vec<u32>) {
    let mut m = render_kit::Mesh::default();
    let mut sky = vec![];
    let mut indices = Vec::new();
    let area: Box2 = [at[0], at[1], at[0] + d.patch, at[1] + d.patch];
    let mut masks: Vec<PatchLawn> = Vec::new();
    let mut wooded = Vec::new();
    let mut kinds = Vec::new();
    let mut lawn_lifts: Vec<f64> = Vec::new();
    let mut lawn_edges: Vec<Vec<([f64; 2], [f64; 2])>> = Vec::new();
    let edge_box: Box2 = [area[0] - d.edge, area[1] - d.edge, area[2] + d.edge, area[3] + d.edge];
    let mut layers = index.lawns_near(area);
    layers.sort_by_cached_key(|&li| {
        let surf = &map.surfaces[index.lawns[li].1];
        std::cmp::Reverse(render_ground::surface_cap_z(&surf.kind, surf.lift).to_bits())
    });
    for li in layers {
        let (_, idx) = index.lawns[li];
        let surf = &map.surfaces[idx];
        let rings = &surf.rings;
        let Some(mask) = PatchLawn::from_rings(rings, area) else { continue };
        let edges: Vec<([f64; 2], [f64; 2])> = rings
            .iter()
            .flat_map(|r| r.windows(2))
            .filter_map(|w| {
                let sb = [w[0][0].min(w[1][0]), w[0][1].min(w[1][1]), w[0][0].max(w[1][0]), w[0][1].max(w[1][1])];
                meets(sb, edge_box).then_some((w[0], w[1]))
            })
            .collect();
        masks.push(mask);
        kinds.push(surf.kind.as_str());
        wooded.push(matches!(surf.kind.as_str(), "forest_floor" | "mulch" | "bed"));
        lawn_lifts.push(render_ground::surface_cap_z(&surf.kind, surf.lift));
        lawn_edges.push(edges);
    }
    if masks.is_empty() {
        return (m, sky, indices);
    }
    let hole_r2 = hole.map(|(q, r)| (q, r * r));
    let grown = [area[0] - d.clear, area[1] - d.clear, area[2] + d.clear, area[3] + d.clear];
    let keep_off = index.near(map, area, grown);
    if keep_off.blocks_all() {
        return (m, sky, indices);
    }
    let density = corners.iter().map(|c| c[1]).fold(0.0, f64::max);
    let wide = corners.iter().map(|c| c[2]).fold(f64::MAX, f64::min);
    let roots = (density * d.patch * d.patch).ceil() as usize;
    let fine = wide < 0.6;
    let simple_only = wide > 1.5;
    let est_verts = roots * if simple_only { 9 } else if fine { 40 } else { 14 };
    m.positions.reserve(est_verts);
    m.normals.reserve(est_verts);
    m.uvs.reserve(est_verts);
    m.colours.reserve(est_verts);
    m.wear.reserve(est_verts);
    sky.reserve(est_verts);
    let terrain = index.banks.as_ref().map(|g| &g.terrain).or(map.terrain.as_ref()).filter(|t| t.nx >= 2 && t.ny >= 2);
    let elevation = |p| {
        if let Some(g) = &index.banks {
            if g.retaining_segment(p).is_some() {
                return (g.at(p), 0.0, 0.0);
            }
        }
        terrain.map_or((0.0, 0.0, 0.0), |t| terrain_height_and_grad(t, p))
    };
    if !simple_only {
        let count = (d.patch * 5.0).ceil() as i64;
        let cell = d.patch / count as f64;
        for row in 0..count {
            for col in 0..count {
                let a = (at[0] / d.patch).round() as i64 * count + col;
                let b = (at[1] / d.patch).round() as i64 * count + row;
                let mut rng = sim::replay::rng::Rng::new((a as u64).rotate_left(32) ^ b as u64 ^ 0xaf31_c82d_183c_7b61);
                let p = [at[0] + (col as f64 + rng.f()) * cell, at[1] + (row as f64 + rng.f()) * cell];
                let Some(li) = masks.iter().position(|mask| mask.contains(p)) else { continue };
                let key = p.map(|v| (v * index.inv_cell).floor() as i64);
                let mut shade: f64 = if wooded[li] { 0.68 } else { 0.0 };
                if let Some(trees) = index.crowns.get(&(key[0], key[1])) {
                    for &ti in trees {
                        let tree = &map.trees[ti];
                        let d2 = (tree.p[0] - p[0]).powi(2) + (tree.p[1] - p[1]).powi(2);
                        shade = shade.max(1.0 - d2 / litter_radius(tree).powi(2));
                    }
                }
                let drift = 0.48 + 0.38 * (p[0] * 3.4 + 1.6 * (p[1] * 4.1).cos()).sin();
                let thicket = matches!(kinds[li], "forest_floor" | "scrub" | "long_grass");
                let leaf = rng.f() < shade * drift;
                let plant = thicket && rng.f() < 0.38 * drift.powi(2);
                if (!leaf && !plant) || !keep_off.clear(p, if plant { 0.17 } else { 0.084 }) || hole_r2.is_some_and(|(q, rr)| {
                    (q[0] - p[0]).powi(2) + (q[1] - p[1]).powi(2) < rr
                }) {
                    continue;
                }
                let (z, gx, gy) = elevation(p);
                let root = [p[0], p[1], z + lawn_lifts[li]];
                if leaf {
                    fallen_leaf(&mut m, &mut sky, root, [gx, gy], &mut rng);
                }
                if leaf && (wooded[li] || shade > 0.76) && keep_off.clear(p, 0.125) {
                    duff(&mut m, &mut sky, root, [gx, gy], &mut rng.fork(0x17b9));
                }
                if plant {
                    ground_rosette(&mut m, &mut sky, root, [gx, gy], &mut rng);
                }
            }
        }
    }
    m.uvs.fill([0.0, 0.0]);
    if wooded.iter().all(|&v| v) {
        return (m, sky, indices);
    }
    if !simple_only {
        indices.reserve(m.positions.len() + roots * if fine { 60 } else { 18 });
        indices.extend(0..m.positions.len() as u32);
    }
    for (p, rank, mut r) in grass_roots(at, d.patch, density) {
        let mut choice = r.fork(0x9cab_651a);
        let east = choice.chance((p[0] - at[0]) / d.patch) as usize;
        let north = choice.chance((p[1] - at[1]) / d.patch) as usize;
        let [_, limit, wide] = corners[east + 2 * north];
        if rank > limit {
            continue;
        }
        let fine = wide < 0.6;
        let simple = wide > 1.5;
        let (tall, turn, tone) = (r.f(), r.f(), r.f());
        let Some(li) = masks.iter().position(|x| x.contains(p)) else { continue };
        if wooded[li] || !keep_off.clear(p, d.clear) || hole_r2.is_some_and(|(q, r2)| {
            let (dx, dy) = (q[0] - p[0], q[1] - p[1]);
            dx * dx + dy * dy < r2
        }) {
            continue;
        }
        let clump = 0.5 + 0.5 * ((p[0] * 0.85).sin() * (p[1] * 0.72).cos() + 0.5 * ((p[0] * 1.9 + p[1] * 1.4).sin()));
        let edge = lawn_edges[li].iter().map(|&(a, b)| seg_dist(p, a, b)).fold(f64::MAX, f64::min);
        let tuft = (p[0] * 11.3 + 2.5 * (p[1] * 4.9).sin()).cos() * (p[1] * 9.2 + p[0]).sin();
        let cut = match kinds[li] {
            "pitch" | "turf" => 0.46,
            "scrub" | "long_grass" => 1.47,
            _ => 1.0,
        };
        let h = cut * d.blade[1] * (0.66 + 0.52 * clump + 0.26 * tuft) * (1.0 + if edge < d.edge { d.edge_gain * (1.0 - edge / d.edge) } else { 0.0 }) * (1.0 + d.tint * (tall - 0.5));
        let (tz, gx, gy) = elevation(p);
        let z = tz + lawn_lifts[li];
        let l = (gx * gx + gy * gy + 1.0).sqrt();
        let up = [-gx / l, -gy / l, 1.0 / l];
        let dry = (0.19 * tuft + (clump - 0.52).max(0.0) * 0.6 + (tone - 0.65).max(0.0) * 0.55).clamp(0.0, 0.45);
        let k = 1.0 + d.tint * (tone - 0.5) + 0.14 * (clump - 0.5);
        let warm_tip = 0.10 * clump + 0.08 * tall + dry * 0.35;
        let base_col = [
            (d.colour[0] as f64 * k * (0.78 + dry * 0.28)).clamp(0.0, 255.0) as u8,
            (d.colour[1] as f64 * k * (0.82 + dry * 0.08)).clamp(0.0, 255.0) as u8,
            (d.colour[2] as f64 * k * (0.74 - dry * 0.18)).clamp(0.0, 255.0) as u8,
        ];
        let tip_col = [
            (d.colour[0] as f64 * k * (1.12 + warm_tip)).clamp(0.0, 255.0) as u8,
            (d.colour[1] as f64 * k * (1.14 + warm_tip * 0.45)).clamp(0.0, 255.0) as u8,
            (d.colour[2] as f64 * k * (0.88 - warm_tip * 0.28)).clamp(0.0, 255.0) as u8,
        ];
        let mid_col = [
            ((base_col[0] as u16 * 4 + tip_col[0] as u16 * 6) / 10) as u8,
            ((base_col[1] as u16 * 4 + tip_col[1] as u16 * 6) / 10) as u8,
            ((base_col[2] as u16 * 4 + tip_col[2] as u16 * 6) / 10) as u8,
        ];
        let mid_sky = (d.foot_sky + (1.0 - d.foot_sky) * 0.62) as f32;
        let blades = if fine { 4 + (3.0 * tall) as usize } else if simple { 3 } else { 4 };
        let short = if fine { 5 } else { 0 };
        let norm3 = |v: [f64; 3]| -> [f64; 3] {
            let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-6);
            [v[0] / len, v[1] / len, v[2] / len]
        };
        for bi in 0..blades + short {
            let filler = bi >= blades;
            let a = turn * std::f64::consts::TAU + bi as f64 * 2.39996 + r.range(-0.44, 0.44);
            let spread = (bi % blades) as f64 / blades as f64;
            let bh = h * if filler { r.range(0.24, 0.66) } else { (1.0 - 0.39 * spread) * r.range(0.78, 1.16) };
            let w = d.blade[0] * wide * if simple { r.range(0.13, 0.26) } else { r.range(0.19, 0.36) };
            let (sin, cos) = a.sin_cos();
            let side = [cos * w, sin * w];
            let bend_dir = [-sin, cos];
            let arch = (0.09 + 0.16 * tall + spread * 0.94) * bh;
            let radius = if filler { r.range(0.021, 0.061) } else { spread * r.range(0.012, 0.039) };
            let ox = bend_dir[0] * radius;
            let oy = bend_dir[1] * radius;
            let root_z = z + gx * ox + gy * oy;
            let dz = gx * side[0] + gy * side[1];
            let f1 = [p[0] + ox - side[0], p[1] + oy - side[1], root_z - dz];
            let f2 = [p[0] + ox + side[0], p[1] + oy + side[1], root_z + dz];
            let tip = [p[0] + ox + up[0] * bh + bend_dir[0] * arch, p[1] + oy + up[1] * bh + bend_dir[1] * arch, root_z + up[2] * bh * 0.94];
            let uv = [[-1.0, 0.0], [1.0, 0.0], [-1.0, bh as f32 * 0.52], [1.0, bh as f32 * 0.52], [0.0, bh as f32]];
            let tint = r.range(0.79, 1.15);
            let straw = if cut > 0.5 && r.chance(0.045 + dry * 0.27) { r.range(0.32, 0.86) } else { 0.0 };
            let dye = |c: [u8; 3]| {
                [c[0] as f64 * (1.0 + straw * 0.90), c[1] as f64 * (1.0 + straw * 0.13), c[2] as f64 * (1.0 + straw * 0.35)].map(|v| (v * tint) as u8)
            };
            let mid_col = dye(mid_col);
            let tip_col = if filler { mid_col } else { dye(tip_col) };
            let n_base = norm3([up[0] * 0.92 - bend_dir[0] * 0.34, up[1] * 0.92 - bend_dir[1] * 0.34, up[2] * 0.92]);
            let n_mid = norm3([up[0] * 0.94 + bend_dir[0] * 0.26, up[1] * 0.94 + bend_dir[1] * 0.26, up[2] * 0.94]);
            let n_tip = norm3([up[0] * 0.72 + bend_dir[0] * 0.66, up[1] * 0.72 + bend_dir[1] * 0.66, up[2] * 0.72]);
            let twist = r.range(-0.38, 0.38) * w;
            if simple || filler || (!fine && bi > 0) {
                let b0 = m.positions.len();
                m.push_nc_uv(f1, f2, tip, Some([n_base, n_base, n_tip]), [base_col, base_col, tip_col], Some([uv[0], uv[1], uv[4]]));
                if m.positions.len() > b0 {
                    sky.extend([d.foot_sky as f32, d.foot_sky as f32, 1.0]);
                    if !simple_only {
                        indices.extend(b0 as u32..m.positions.len() as u32);
                    }
                }
                continue;
            }
            let mid_x = p[0] + ox + up[0] * bh * 0.56 + bend_dir[0] * arch * 0.28;
            let mid_y = p[1] + oy + up[1] * bh * 0.56 + bend_dir[1] * arch * 0.28;
            let mid_z = root_z + up[2] * bh * 0.58;
            let sx = side[0] * 0.74 + bend_dir[0] * twist;
            let sy = side[1] * 0.74 + bend_dir[1] * twist;
            let m1 = [mid_x - sx, mid_y - sy, mid_z];
            let m2 = [mid_x + sx, mid_y + sy, mid_z];
            let i = m.positions.len() as u32;
            let vertex = |p: [f64; 3]| p.map(|v| v as f32);
            m.positions.extend([f1, f2, m1, m2, tip].map(vertex));
            m.normals.extend([n_base, n_base, n_mid, n_mid, n_tip].map(vertex));
            m.colours.extend([base_col, base_col, mid_col, mid_col, tip_col]);
            m.uvs.extend(uv);
            m.wear.extend([[0.0; 2]; 5]);
            sky.extend([d.foot_sky as f32, d.foot_sky as f32, mid_sky, mid_sky, 1.0]);
            indices.extend([i, i + 1, i + 3, i, i + 3, i + 2, i + 2, i + 3, i + 4]);
        }
    }
    (m, sky, indices)
}

type ShownPatch = ([usize; 4], Option<[i64; 2]>, Option<(Entity, Handle<Mesh>)>);
type SwardState = ([i64; 2], Option<[i64; 2]>);
type DirtyPatch = (f64, i64, i64, [usize; 4], Option<[i64; 2]>, Option<([f64; 2], f64)>);

#[derive(Resource, Default)]
pub struct Sward {
    roots: BTreeMap<(i64, i64), (Option<[i64; 2]>, Option<Entity>)>,
    shown: BTreeMap<(i64, i64), ShownPatch>,
    last_state: Option<SwardState>,
    keep: GridMap<(i64, i64), ()>,
    dirty: Vec<DirtyPatch>,
    gone: Vec<(i64, i64)>,
}

const MAX_PATCHES_PER_FRAME: usize = 6;
const DEN_BARE_R: f64 = 0.95;
const DEN_BARE_AHEAD_M: f64 = 0.45;

fn den_clearings(dens: &[map::game::Den]) -> Vec<([f64; 2], f64)> {
    dens.iter()
        .filter(|den| matches!(den.kind.as_str(), "earth" | "sett" | "burrow" | "under"))
        .map(|den| {
            let fl = den.facing[0].hypot(den.facing[1]).max(1e-6);
            ([den.p[0] + den.facing[0] / fl * DEN_BARE_AHEAD_M, den.p[1] + den.facing[1] / fl * DEN_BARE_AHEAD_M], DEN_BARE_R)
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
pub fn grow(
    mut commands: Commands,
    view: Option<Res<View>>,
    defs: Res<Defs>,
    map: Res<TheMap>,
    conditions: Option<Res<crate::light::Conditions>>,
    mut table: ResMut<Table>,
    play: Option<Res<crate::play::Play>>,
    shots: Option<Res<crate::shots::Shots>>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<crate::material::World>>,
    mut meshes: ResMut<Assets<Mesh>>,
    world_gen: Option<Res<crate::WorldGen>>,
    mut seen_gen: Local<u64>,
    mut sward: Local<Sward>,
    mut heights: ResMut<RootHeights>,
    mut index: Local<Option<(usize, Index)>>,
) {
    let gen = world_gen.as_deref().map_or(0, |g| g.0);
    if *seen_gen != gen {
        *seen_gen = gen;
        *sward = Sward::default();
        *heights = RootHeights::default();
        *index = None;
    }
    let d = &defs.flora.grass;
    let map = &map.0;
    let snow = conditions.as_deref().map_or(0.0, |c| crate::light::effective_weather(c, map).snow);
    let bare = play.as_deref().map(|p| den_clearings(p.dens())).unwrap_or_default();
    let stale = index.as_ref().is_some_and(|(n, _)| *n != bare.len());
    if stale {
        *index = None;
    }
    if snow > 0.45 || stale {
        for (_, (_, e)) in std::mem::take(&mut sward.roots) {
            if let Some(e) = e {
                commands.entity(e).despawn();
            }
        }
        for (_, (_, _, slot)) in std::mem::take(&mut sward.shown) {
            if let Some((e, _)) = slot {
                commands.entity(e).despawn();
            }
        }
        *heights = RootHeights::default();
        sward.last_state = None;
        if snow > 0.45 {
            return;
        }
    }
    let index = &index.get_or_insert_with(|| (bare.len(), Index::new(map, d.patch * 4.0, &bare))).1;
    if index.lawns.is_empty() {
        return;
    }
    let Some(cam) = view.as_deref().map(|v| [v.cam.x, v.cam.y]).or_else(|| shots.as_deref().and_then(crate::shots::Shots::current_cam)) else { return };
    let row = defs.materials.row(&d.material).map(|(r, _)| r).unwrap_or_default();
    table.ensure([row, "bark"], &defs.materials, &defs.weather, &mut images, &mut materials);
    let Some(bark) = table.handles.get("bark").cloned() else { return };
    let Some(material) = table.handles.get(row).cloned() else { return };
    let hole = play
        .as_ref()
        .and_then(|p| crate::play::below::below(p, &defs.below).filter(|b| b.2 && !crate::play::below::in_burrow(p, b.0, b.1)))
        .map(|b| (b.0, defs.below.hole));
    let cam_step = (d.patch * 0.5).max(1.5);
    let cam_q = [(cam[0] / cam_step).round() as i64, (cam[1] / cam_step).round() as i64];
    let hole_q = hole.map(|(q, _)| [(q[0] / d.trample_step).round() as i64, (q[1] / d.trample_step).round() as i64]);
    let nearby_hole = |mid: [f64; 2]| hole.filter(|(q, r)| (q[0] - mid[0]).hypot(q[1] - mid[1]) <= d.patch * 0.71 + 3.5 + r).and(hole_q);
    let state = (cam_q, hole_q);
    if sward.last_state.as_ref() == Some(&state) {
        return;
    }
    let Some(&[outer, _, _]) = d.rings.last() else { return };
    let n = (outer / d.patch).ceil() as i64;
    let (ci, cj) = ((cam[0] / d.patch).floor() as i64, (cam[1] / d.patch).floor() as i64);
    let Sward { shown, roots, last_state, keep, dirty, gone } = &mut *sward;
    keep.clear();
    dirty.clear();
    gone.clear();
    for j in cj - n..=cj + n {
        for i in ci - n..=ci + n {
            let at = [i as f64 * d.patch, j as f64 * d.patch];
            let mid = [at[0] + d.patch / 2.0, at[1] + d.patch / 2.0];
            let r = (mid[0] - cam[0]).hypot(mid[1] - cam[1]);
            if r > outer {
                continue;
            }
            let ring = std::array::from_fn(|corner| {
                let x = at[0] + (corner % 2) as f64 * d.patch;
                let y = at[1] + (corner / 2) as f64 * d.patch;
                let distance = (x - cam[0]).hypot(y - cam[1]);
                d.rings.iter().position(|level| distance <= level[0].max(d.patch * 0.72)).unwrap_or(d.rings.len() - 1)
            });
            let dug = hole.filter(|(q, r)| (q[0] - mid[0]).abs() <= d.patch / 2.0 + r && (q[1] - mid[1]).abs() <= d.patch / 2.0 + r);
            let dig_key = dug.and(hole_q);
            keep.insert((i, j), ());
            let root_hole = nearby_hole(mid);
            let refresh_roots = roots.get(&(i, j)).is_some_and(|(prev, _)| *prev != root_hole);
            if let Some((was, t, _)) = shown.get(&(i, j)) {
                if *was == ring && *t == dig_key && !refresh_roots {
                    continue;
                }
            }
            let area: Box2 = [at[0], at[1], at[0] + d.patch, at[1] + d.patch];
            if !index.has_lawn(area) {
                if let Some((_, _, Some((e, _)))) = shown.remove(&(i, j)) {
                    commands.entity(e).despawn();
                }
                shown.insert((i, j), (ring, dig_key, None));
                continue;
            }
            dirty.push((r, i, j, ring, dig_key, dug));
        }
    }
    gone.extend(shown.keys().filter(|k| !keep.contains_key(k)).copied());
    for &k in gone.iter() {
        if let Some((_, Some(e))) = roots.remove(&k) {
            commands.entity(e).despawn();
            heights.remove(k);
        }
        if let Some((_, _, Some((e, _)))) = shown.remove(&k) {
            commands.entity(e).despawn();
        }
    }
    dirty.sort_by(|a, b| a.0.total_cmp(&b.0));
    let hole_dirty = dirty.iter().filter(|e| e.5.is_some()).count();
    let limit = if shots.is_some() { dirty.len() } else { MAX_PATCHES_PER_FRAME.max(hole_dirty) };
    let has_more = dirty.len() > limit;
    let batch = &dirty[..dirty.len().min(limit)];
    use rayon::prelude::*;
    let ready: Vec<_> = batch
        .par_iter()
        .map(|(_, i, j, ring, dig_key, dug)| {
            let (i, j, ring, dug) = (*i, *j, *ring, *dug);
            let at = [i as f64 * d.patch, j as f64 * d.patch];
            let (m, sky, indices) = blended_patch(map, index, d, at, ring.map(|k| d.rings[k]), dug);
            let mesh = (!m.positions.is_empty()).then(|| crate::stream::grass_mesh(m, &sky, indices));
            let mid = at.map(|x| x + d.patch * 0.5);
            let woody = roots.get(&(i, j)).is_none_or(|(prev, _)| *prev != nearby_hole(mid)).then(|| {
                roots::patch(map, index, at, d.patch, hole)
            });
            (i, j, ring, *dig_key, mesh, woody)
        })
        .collect();
    let outer_f = (outer + d.patch).max(12.0) as f32;
    let grass_range = VisibilityRange { start_margin: 0.0..0.0, end_margin: (outer_f - 8.0).max(4.0)..outer_f, use_aabb: true };
    for (i, j, ring, dig_key, mesh, woody) in ready {
        if let Some(woody) = woody {
            heights.insert((i, j), &woody);
            let entity = (!woody.positions.is_empty()).then(|| commands.spawn((
                Mesh3d(meshes.add(crate::stream::dynamic_mesh(woody, None))),
                MeshMaterial3d(bark.clone()),
                Transform::default(),
                grass_range.clone(),
                DespawnOnExit(crate::AppState::Playing),
            )).id());
            let mid = [(i as f64 + 0.5) * d.patch, (j as f64 + 0.5) * d.patch];
            let root_hole = nearby_hole(mid);
            if let Some((_, Some(old))) = roots.insert((i, j), (root_hole, entity)) {
                commands.entity(old).despawn();
            }
        }
        let existing = shown.remove(&(i, j)).and_then(|(_, _, eh)| eh);
        let slot = match (existing, mesh) {
            (Some((e, h)), Some(m)) => {
                let _ = meshes.insert(h.id(), m);
                Some((e, h))
            }
            (None, Some(m)) => {
                let h = meshes.add(m);
                let e = commands
                    .spawn((
                        Mesh3d(h.clone()),
                        MeshMaterial3d(material.clone()),
                        Transform::default(),
                        grass_range.clone(),
                        bevy::light::NotShadowCaster,
                        DespawnOnExit(crate::AppState::Playing),
                    ))
                    .id();
                Some((e, h))
            }
            (Some((e, _)), None) => {
                commands.entity(e).despawn();
                None
            }
            (None, None) => None,
        };
        shown.insert((i, j), (ring, dig_key, slot));
    }
    *last_state = (!has_more).then_some(state);
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::schema::Surface;

    fn patch(map: &Map, index: &Index, d: &GrassDef, at: [f64; 2], density: f64, wide: f64, player: &[[f64; 2]], hole: Option<([f64; 2], f64)>) -> (render_kit::Mesh, Vec<f32>) {
        let (mut mesh, sky, _) = blended_patch(map, index, d, at, [[0.0, density, wide]; 4], hole);
        let mut frame = crate::material::frame::Frame::default();
        frame.grass(player, d);
        let data = frame.texels();
        for (p, uv) in mesh.positions.iter_mut().zip(&mesh.uvs) {
            let at = Vec2::new(p[0], -p[1]);
            for actor in &data[4..10] {
                if actor.z <= 0.0 || uv[1] <= 0.0 || uv[1] >= 0.55 { break; }
                let delta = at - actor.xy();
                let r = delta.length();
                let offset = delta * (actor.w * uv[1] * (1.0 - r / actor.z).max(0.0) / r.max(0.06));
                p[0] += offset.x;
                p[1] -= offset.y;
            }
        }
        (mesh, sky)
    }

    #[test]
    fn grass_thins_without_reseeding_or_crossing_patch_edges() {
        let at = [-8.0, 4.0];
        let samples = |density| {
            grass_roots(at, 4.0, density).map(|(p, _, mut rng)| {
                assert!((-8.0..-4.0).contains(&p[0]) && (4.0..8.0).contains(&p[1]));
                (p.map(f64::to_bits), rng.next_u64())
            }).collect::<BTreeMap<_, _>>()
        };
        let near = samples(201.0);
        let far = samples(18.5);
        assert!(near.len().abs_diff(3216) < 64 && far.len().abs_diff(296) < 64);
        assert!(far.iter().all(|(p, seed)| near.get(p) == Some(seed)));
    }

    #[test]
    fn detail_falls_off_across_a_patch_without_a_hard_boundary() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let defs = crate::defs::Defs::load().unwrap();
        let mut map = Map::default();
        map.surfaces.push(Surface {
            kind: "lawn".into(),
            rings: vec![vec![[-1.0, -1.0], [5.0, -1.0], [5.0, 5.0], [-1.0, 5.0], [-1.0, -1.0]]],
            ..Default::default()
        });
        let near = [0.0, 170.0, 0.31];
        let far = [0.0, 24.0, 2.3];
        let levels = [near, far, near, far];
        let (mesh, light, indices) = blended_patch(&map, &Index::new(&map, 16.0, &[]), &defs.flora.grass, [0.0; 2], levels, None);
        assert_eq!(mesh.positions.len(), light.len());
        assert!(indices.len() > mesh.positions.len());
        assert_eq!(indices.len() % 3, 0);
        assert!(indices.iter().all(|&i| (i as usize) < mesh.positions.len()));
        let mut referenced = vec![false; mesh.positions.len()];
        for &i in &indices {
            referenced[i as usize] = true;
        }
        assert!(referenced.into_iter().all(|used| used));
        let mut counts = [0; 4];
        for p in mesh.positions {
            counts[p[0].clamp(0.0, 3.99) as usize] += 1;
        }
        assert!(counts.windows(2).all(|pair| pair[0] > pair[1]), "{counts:?}");
        assert!(counts[3] > 0);
    }

    #[test]
    fn earth_den_mouths_are_bare_and_nearby_animals_part_the_grass() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let defs = crate::defs::Defs::load().unwrap();
        let mut map = Map::default();
        map.surfaces.push(Surface {
            kind: "lawn".into(),
            rings: vec![vec![[-1.0, -1.0], [5.0, -1.0], [5.0, 5.0], [-1.0, 5.0], [-1.0, -1.0]]],
            ..Default::default()
        });
        let den = map::game::Den { kind: "earth".into(), p: [2.0, 1.55], facing: [0.0, 1.0], ..Default::default() };
        let bare = den_clearings(std::slice::from_ref(&den));
        assert_eq!(bare.len(), 1);
        let roots = |m: &render_kit::Mesh| m.positions.iter().zip(&m.uvs).filter(|(_, uv)| uv[1] == 0.0).map(|(p, _)| [p[0] as f64, p[1] as f64]).collect::<Vec<_>>();
        let open = patch(&map, &Index::new(&map, 16.0, &[]), &defs.flora.grass, [0.0; 2], 60.0, 0.31, &[], None).0;
        let dug = patch(&map, &Index::new(&map, 16.0, &bare), &defs.flora.grass, [0.0; 2], 60.0, 0.31, &[], None).0;
        let near_mouth = |q: &[f64; 2]| (q[0] - bare[0].0[0]).hypot(q[1] - bare[0].0[1]) < DEN_BARE_R * 0.9;
        assert!(roots(&open).iter().any(near_mouth));
        assert!(!roots(&dug).iter().any(near_mouth), "grass must not grow over an earth den mouth");
        let alone = patch(&map, &Index::new(&map, 16.0, &[]), &defs.flora.grass, [0.0; 2], 60.0, 0.31, &[[0.5, 0.5]], None).0;
        let shared = patch(&map, &Index::new(&map, 16.0, &[]), &defs.flora.grass, [0.0; 2], 60.0, 0.31, &[[0.5, 0.5], [3.0, 3.0]], None).0;
        assert_ne!(alone.positions, shared.positions, "a second animal must part the grass too");
    }

    #[test]
    fn blade_roots_stay_on_slopes_when_trampled() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let defs = crate::defs::Defs::load().unwrap();
        let mut map = Map::default();
        map.surfaces.push(Surface {
            kind: "lawn".into(),
            rings: vec![vec![[-1.0, -1.0], [5.0, -1.0], [5.0, 5.0], [-1.0, 5.0], [-1.0, -1.0]]],
            ..Default::default()
        });
        map.terrain = Some(Terrain { nx: 2, ny: 2, x0: -1.0, y0: -1.0, cell: 6.0, datum: 0.0, filled: vec![], z: vec![0.0, 1.2, 0.6, 1.8] });
        let index = Index::new(&map, 16.0, &[]);
        let grow = |player: &[[f64; 2]]| patch(&map, &index, &defs.flora.grass, [0.0; 2], 40.0, 0.31, player, None).0;
        let upright = grow(&[]);
        let pressed = grow(&[[2.0; 2]]);
        assert_ne!(upright.positions, pressed.positions);
        let cap = render_ground::surface_cap_z("lawn", 0.0) as f32;
        for (i, &[x, y, z]) in upright.positions.iter().enumerate() {
            if upright.uvs[i][1] == 0.0 {
                assert_eq!(pressed.positions[i], [x, y, z]);
                assert!((z - cap - 0.2 * (x + 1.0) - 0.1 * (y + 1.0)).abs() < 1e-5);
            }
        }
    }

    #[test]
    fn litter_stays_on_the_same_ground_across_detail_levels() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let defs = crate::defs::Defs::load().unwrap();
        let mut map = Map::default();
        map.surfaces.push(Surface {
            kind: "forest_floor".into(),
            rings: vec![vec![[0.0, 0.0], [4.0, 0.0], [4.0, 4.0], [0.0, 4.0], [0.0, 0.0]]],
            lift: 0.13,
            ..Default::default()
        });
        map.surfaces.push(Surface {
            kind: "walk".into(),
            rings: vec![vec![[2.0, 0.0], [4.0, 0.0], [4.0, 4.0], [2.0, 4.0], [2.0, 0.0]]],
            ..Default::default()
        });
        let idx = Index::new(&map, 16.0, &[]);
        let (near, light) = patch(&map, &idx, &defs.flora.grass, [0.0; 2], 180.0, 0.31, &[], None);
        let (mid, _) = patch(&map, &idx, &defs.flora.grass, [0.0; 2], 70.0, 1.12, &[], None);
        assert!(!near.positions.is_empty());
        assert_eq!(near.positions, mid.positions);
        assert_eq!(near.colours, mid.colours);
        assert_eq!(near.positions.len(), light.len());
        let cap = render_ground::surface_cap_z("forest_floor", 0.13) as f32;
        assert!(near.positions.iter().all(|p| p[0] < 2.0 && (cap - 0.004..cap + 0.16).contains(&p[2])));
        assert!(near.positions.iter().any(|p| p[2] > cap + 0.034));
    }

    #[test]
    fn blades_follow_the_highest_overlapping_surface() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let defs = crate::defs::Defs::load().unwrap();
        let mut map = Map::default();
        for kind in ["grass", "pitch"] {
            map.surfaces.push(Surface {
                kind: kind.into(),
                rings: vec![vec![[0.0, 0.0], [4.0, 0.0], [4.0, 4.0], [0.0, 4.0], [0.0, 0.0]]],
                ..Default::default()
            });
        }
        let blades = |m: &Map| patch(m, &Index::new(m, 16.0, &[]), &defs.flora.grass, [0.0; 2], 32.0, 0.31, &[], None).0.positions;
        let positions = blades(&map);
        let height = render_ground::surface_cap_z("pitch", 0.0) as f32;
        assert!(!positions.is_empty() && positions.iter().all(|p| p[2] >= height));
        map.surfaces.reverse();
        assert_eq!(positions, blades(&map));
    }

    #[test]
    fn paved_surfaces_exclude_grass_over_lawn() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let mut map = Map::default();
        map.surfaces.push(Surface {
            kind: "lawn".into(),
            rings: vec![vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0], [0.0, 0.0]]],
            ..Default::default()
        });
        map.surfaces.push(Surface {
            kind: "patio".into(),
            rings: vec![vec![[2.0, 2.0], [8.0, 2.0], [8.0, 8.0], [2.0, 8.0], [2.0, 2.0]]],
            ..Default::default()
        });
        let defs = crate::defs::Defs::load().expect("defs");
        let idx = Index::new(&map, 16.0, &[]);
        let (inside_patio, _) = patch(&map, &idx, &defs.flora.grass, [3.0, 3.0], 80.0, 1.2, &[], None);
        assert!(inside_patio.positions.is_empty(), "grass must not grow inside patio");
        let (close, light) = patch(&map, &idx, &defs.flora.grass, [0.0, 0.0], 80.0, 0.33, &[], None);
        assert_eq!(light.len(), close.positions.len());
        let (open_lawn, _) = patch(&map, &idx, &defs.flora.grass, [0.0, 0.0], 80.0, 1.2, &[], None);
        assert!(!open_lawn.positions.is_empty(), "grass should grow on open lawn");
        assert!(close.positions.len() > 2 * open_lawn.positions.len());
        for p in open_lawn.positions.iter().chain(&close.positions) {
            assert!(!(p[0] > 2.05 && p[0] < 7.95 && p[1] > 2.05 && p[1] < 7.95), "blade leaked onto patio: {p:?}");
        }
        assert!(is_excluded_surface("driveway"));
        assert!(is_excluded_surface("walk"));
        assert!(is_excluded_surface("deck"));
        assert!(is_excluded_surface("sidewalk"));
        assert!(is_excluded_surface("plaza"));
        assert!(is_excluded_surface("tree_pit"));
        assert!(is_excluded_surface("pool"));
        assert!(!is_excluded_surface("lawn"));
    }
}
