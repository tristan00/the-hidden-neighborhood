
use sim::core::rng::Rng;
use sim::map::{
    bbox, derive_roof_links, dist_to_way, pitched_roof, signed_area, AreaKind, BuildingKind, Drainpipe, Fence, FenceMaterial, MapData, Opening,
    OpeningKind, PipeMaterial, PropKind, Tree, Vec2, WallKind,
};

pub const MIN_ENTRANCES: usize = 1;
pub const GATE_WIDTH_M: f32 = 0.9;
const GATE_OPEN: f64 = 0.45;
const HOLE_MIN_RUN_M: f32 = 4.0;
const HOLE_CHANCE: f64 = 0.12;
const GATE_CHANCE: f64 = 0.25;
const HEDGEHOG_CHANCE: f64 = 0.10;
const SAMPLE_M: f32 = 0.5;
const OPEN_ENTRANCE_M: f32 = 6.0;
const PIPE_EVERY_M: f32 = 9.0;
const PIPE_MIN_EAVE_M: f32 = 3.0;
const STREET_TREE_BRANCH_M: f32 = 2.8;
const GARDEN_TREE_BRANCH_M: f32 = 2.0;
const SALT: u64 = 0xFE47_0000_5EED;

pub fn retain_props(map: &mut MapData, mut keep: impl FnMut(&sim::map::Prop) -> bool) {
    let mut remap = Vec::with_capacity(map.props.len());
    let mut next = 0;
    map.props.retain(|p| {
        let retained = keep(p);
        remap.push(retained.then_some(next));
        next += retained as u32;
        retained
    });
    map.trees.retain_mut(|t| {
        if let Some(i) = remap[t.prop as usize] { t.prop = i; true } else { false }
    });
    map.fixture_details.retain_mut(|f| {
        if let Some(i) = remap[f.prop as usize] { f.prop = i; true } else { false }
    });
}

fn seg_len(a: Vec2, b: Vec2) -> f32 {
    (b.x - a.x).hypot(b.y - a.y)
}

fn dist_point_seg(p: Vec2, a: Vec2, b: Vec2) -> f32 {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let l2 = dx * dx + dy * dy;
    let t = if l2 < 1e-9 { 0.0 } else { (((p.x - a.x) * dx + (p.y - a.y) * dy) / l2).clamp(0.0, 1.0) };
    (p.x - a.x - dx * t).hypot(p.y - a.y - dy * t)
}

fn inside(p: Vec2, poly: &[Vec2]) -> bool {
    let mut inside = false;
    let mut j = poly.len() - 1;
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[j]);
        if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
            inside = !inside;
        }
        j = i;
    }
    inside
}

pub fn gate_runs(map: &MapData, poly: &[Vec2]) -> Vec<(f32, usize, f32, f32)> {
    let ok = |p: Vec2, along: Vec2| {
        if !near_boundary(p, poly, 1.0) {
            return false;
        }
        let side = Vec2::new(-along.y, along.x);
        let (a, b) = (Vec2::new(p.x + side.x * 0.6, p.y + side.y * 0.6), Vec2::new(p.x - side.x * 0.6, p.y - side.y * 0.6));
        map.in_bounds(a) && map.in_bounds(b) && !map.is_blocked(a) && !map.is_blocked(b)
    };
    let mut runs = Vec::new();
    for (fi, f) in map.fences.iter().enumerate() {
        let mut s_a = 0.0;
        let mut start: Option<f32> = None;
        let mut last = 0.0;
        for w in f.points.windows(2) {
            let len = seg_len(w[0], w[1]);
            let k = (len / 0.5).ceil().max(1.0) as usize;
            for j in 0..=k {
                let t = j as f32 / k as f32;
                let sp = Vec2::new(w[0].x + (w[1].x - w[0].x) * t, w[0].y + (w[1].y - w[0].y) * t);
                let s_here = s_a + len * t;
                let along = Vec2::new((w[1].x - w[0].x) / len.max(1e-4), (w[1].y - w[0].y) / len.max(1e-4));
                if ok(sp, along) {
                    start.get_or_insert(s_here);
                    last = s_here;
                } else if let Some(s0) = start.take() {
                    if last - s0 >= GATE_WIDTH_M + 0.6 {
                        runs.push((last - s0, fi, s0, last));
                    }
                }
            }
            s_a += len;
        }
        if let Some(s0) = start {
            if last - s0 >= GATE_WIDTH_M + 0.6 {
                runs.push((last - s0, fi, s0, last));
            }
        }
    }
    runs
}

pub fn near_boundary(p: Vec2, poly: &[Vec2], r: f32) -> bool {
    (0..poly.len()).any(|i| dist_point_seg(p, poly[i], poly[(i + 1) % poly.len()]) <= r)
}

fn outward(a: Vec2, b: Vec2, sign: f32) -> Vec2 {
    let l = seg_len(a, b).max(1e-6);
    Vec2::new((b.y - a.y) / l * sign, -(b.x - a.x) / l * sign)
}

fn point_along(f: &Fence, s: f32) -> Option<(Vec2, Vec2)> {
    let mut left = s;
    for w in f.points.windows(2) {
        let l = seg_len(w[0], w[1]);
        if l > 1e-6 && left <= l + 1e-6 {
            let t = (left / l).clamp(0.0, 1.0);
            let p = Vec2::new(w[0].x + (w[1].x - w[0].x) * t, w[0].y + (w[1].y - w[0].y) * t);
            return Some((p, Vec2::new((w[1].x - w[0].x) / l, (w[1].y - w[0].y) / l)));
        }
        left -= l;
    }
    None
}

pub fn yard_entrances(map: &MapData, yard: usize) -> usize {
    let poly = &map.areas[yard].polygon;
    let (lo, hi) = bbox(poly);
    let near: Vec<&Fence> = map
        .fences
        .iter()
        .enumerate()
        .filter(|(_, f)| {
            let (flo, fhi) = bbox(&f.points);
            flo.x <= hi.x + 1.0 && fhi.x >= lo.x - 1.0 && flo.y <= hi.y + 1.0 && fhi.y >= lo.y - 1.0
        })
        .map(|(_, f)| f)
        .collect();
    let sign = if signed_area(poly) >= 0.0 { 1.0 } else { -1.0 };
    let free = |p: Vec2| !map.is_blocked(p);

    let mut open = Vec::new();
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
        let (n, len) = (outward(a, b, sign), seg_len(a, b));
        let k = (len / SAMPLE_M).ceil().max(1.0) as usize;
        for j in 0..k {
            let t = (j as f32 + 0.5) / k as f32;
            let p = Vec2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t);
            let (inner, outer) = (Vec2::new(p.x - n.x * 0.4, p.y - n.y * 0.4), Vec2::new(p.x + n.x * 0.4, p.y + n.y * 0.4));
            let fenced = near.iter().any(|f| f.points.windows(2).any(|w| dist_point_seg(p, w[0], w[1]) <= 0.2));
            open.push(!fenced && free(inner) && free(outer));
        }
    }
    let n = open.len();
    let start = (0..n).find(|&i| !open[i]);
    let mut runs = 0;
    match start {
        None if n > 0 => runs = ((n as f32 * SAMPLE_M / OPEN_ENTRANCE_M).floor() as usize).max(1),
        None => {}
        Some(s0) => {
            let mut len = 0;
            for k in 1..=n {
                if open[(s0 + k) % n] {
                    len += 1;
                } else if len > 0 {
                    runs += ((len as f32 * SAMPLE_M / OPEN_ENTRANCE_M).floor() as usize).max(1);
                    len = 0;
                }
            }
        }
    }
    let mut doors = 0;
    for o in &map.openings {
        let f = &map.fences[o.fence as usize];
        if !o.human_passable(f.height) { continue; }
        let Some((c, dir)) = point_along(f, (o.s0 + o.s1) / 2.0) else { continue };
        if !near_boundary(c, poly, 1.0) {
            continue;
        }
        let side = Vec2::new(-dir.y, dir.x);
        if free(Vec2::new(c.x + side.x * 0.6, c.y + side.y * 0.6)) && free(Vec2::new(c.x - side.x * 0.6, c.y - side.y * 0.6)) {
            doors += 1;
        }
    }
    runs + doors
}

struct Maker<'a> {
    m: &'a mut MapData,
    rng: Rng,
    cut: Vec<Vec<(f32, f32)>>,
}

impl Maker<'_> {
    fn chance(&mut self, p: f64) -> bool {
        (self.rng.unit_f32() as f64) < p
    }
    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.rng.unit_f32()
    }

    fn free_of_cuts(&self, fence: usize, s0: f32, s1: f32) -> bool {
        self.cut[fence].iter().all(|&(a, b)| s1 + 0.3 < a || s0 - 0.3 > b)
    }

    fn open(&mut self, fence: usize, s0: f32, s1: f32, bottom_cm: f32, top_cm: f32, kind: OpeningKind) {
        self.cut[fence].push((s0, s1));
        self.m.openings.push(Opening { source: sim::map::Source::Generated, fence: fence as u32, s0, s1, bottom_cm, top_cm, kind });
    }

    fn gate(&mut self, fence: usize, s_a: f32, s_b: f32, frac: f32) -> bool {
        let span = s_b - s_a - GATE_WIDTH_M - 0.4;
        if span < 0.0 {
            return false;
        }
        let s0 = s_a + 0.2 + span * frac;
        if !self.free_of_cuts(fence, s0, s0 + GATE_WIDTH_M) {
            return false;
        }
        let full = self.m.fences[fence].height * 100.0;
        if self.m.fences[fence].material == FenceMaterial::Hedge {
            self.open(fence, s0, s0 + GATE_WIDTH_M, 0.0, full, OpeningKind::Gap);
        } else {
            let top = if self.chance(GATE_OPEN) { full } else { crate::lots::GATE_GAP_CM.min(full - 1.0) };
            self.open(fence, s0, s0 + GATE_WIDTH_M, 0.0, top, OpeningKind::Gate);
        }
        true
    }

    fn clear_hedge(&mut self) {
        let Some(o) = self.m.openings.last().copied() else { return };
        let f = &self.m.fences[o.fence as usize];
        if f.material != FenceMaterial::Hedge {
            return;
        }
        if let Some((c, _)) = point_along(f, (o.s0 + o.s1) / 2.0) {
            self.m.props.retain(|p| !(p.kind == PropKind::Hedge && seg_len(p.pos, c) < 1.0));
        }
    }

    fn small_gaps(&mut self, fi: usize, s_a: f32, s_b: f32) -> bool {
        let len = s_b - s_a;
        if len < 1.2 {
            return false;
        }
        let height_cm = self.m.fences[fi].height * 100.0;
        let mut made = false;
        let mut cut = |mk: &mut Self, w_m: f32, h_cm: f32| {
            let w_m = w_m.min(len - 0.6);
            if w_m <= 0.02 {
                return;
            }
            let s0 = mk.range(s_a + 0.3, s_b - 0.3 - w_m);
            let top = h_cm.min(height_cm - 1.0);
            if top > 1.0 && mk.free_of_cuts(fi, s0, s0 + w_m) {
                mk.open(fi, s0, s0 + w_m, 0.0, top, OpeningKind::Hole);
                made = true;
            }
        };
        match self.m.fences[fi].material {
            FenceMaterial::Wood | FenceMaterial::Metal => {
                if self.chance(0.75) {
                    let (w, h) = (self.range(0.3, 1.4), self.range(3.5, 8.0));
                    cut(self, w, h);
                }
                if self.chance(0.03) {
                    let (w, h) = (self.range(0.12, 0.22), height_cm);
                    cut(self, w, h);
                }
            }
            FenceMaterial::ChainLink => {
                if self.chance(0.08) {
                    let (w, h) = (self.range(0.3, 0.8), self.range(10.0, 25.0));
                    cut(self, w, h);
                }
            }
            FenceMaterial::Hedge => {
                if self.chance(0.35) {
                    let (w, h) = (self.range(0.1, 0.4), self.range(10.0, 30.0));
                    cut(self, w, h);
                }
            }
            FenceMaterial::Brick | FenceMaterial::Stone => {
                if self.chance(0.05) {
                    let (w, h) = (self.range(0.06, 0.12), self.range(6.0, 10.0));
                    cut(self, w, h);
                }
            }
        }
        made
    }

    fn openings(&mut self) {
        let hedgehogs = matches!(self.m.region.as_str(), "uk_ireland" | "europe_central");
        let yards: Vec<usize> = (0..self.m.areas.len()).filter(|&i| self.m.areas[i].kind == AreaKind::Yard).collect();
        for fi in 0..self.m.fences.len() {
            let pts = self.m.fences[fi].points.clone();
            let mut s_a = 0.0;
            for w in pts.windows(2) {
                let len = seg_len(w[0], w[1]);
                let (s_b, mid) = (s_a + len, Vec2::new((w[0].x + w[1].x) / 2.0, (w[0].y + w[1].y) / 2.0));
                let by_way = len >= 2.0 && self.m.alleys.iter().chain(self.m.paths.iter()).any(|a| dist_to_way(mid, a) <= a.width * 0.5 + 4.0);
                if by_way && self.chance(GATE_CHANCE) && {
                    let frac = 0.3 + 0.4 * self.rng.unit_f32();
                    self.gate(fi, s_a, s_b, frac)
                } {
                    self.clear_hedge();
                } else if len >= HOLE_MIN_RUN_M && self.chance(HOLE_CHANCE) {
                    let s0 = self.range(s_a + 0.6, s_b - 0.76);
                    let w_cm = self.range(8.0, 16.0);
                    let bottom = if self.chance(0.5) { 0.0 } else { self.range(5.0, 40.0) };
                    let top = (bottom + self.range(12.0, 30.0)).min(self.m.fences[fi].height * 100.0 - 1.0);
                    if self.free_of_cuts(fi, s0, s0 + w_cm / 100.0) && top > bottom {
                        self.open(fi, s0, s0 + w_cm / 100.0, bottom, top, OpeningKind::Hole);
                    }
                    self.small_gaps(fi, s_a, s_b);
                } else if len >= 2.0 && self.small_gaps(fi, s_a, s_b) {
                } else if hedgehogs && len >= 2.0 && self.chance(HEDGEHOG_CHANCE) {
                    let n = Vec2::new(-(w[1].y - w[0].y) / len, (w[1].x - w[0].x) / len);
                    let both = [1.5f32, -1.5].iter().all(|&k| {
                        let p = Vec2::new(mid.x + n.x * k, mid.y + n.y * k);
                        yards.iter().any(|&y| inside(p, &self.m.areas[y].polygon))
                    });
                    let s0 = (s_a + s_b) / 2.0 - 0.065;
                    if both && self.free_of_cuts(fi, s0, s0 + 0.13) {
                        self.open(fi, s0, s0 + 0.13, 0.0, 13.0, OpeningKind::Hole);
                    }
                }
                s_a = s_b;
            }
        }
    }

    fn pipes(&mut self) {
        let cast_iron = if matches!(self.m.region.as_str(), "uk_ireland" | "europe_central") { 0.6 } else { 0.3 };
        let yards: Vec<usize> = (0..self.m.areas.len()).filter(|&i| self.m.areas[i].kind == AreaKind::Yard).collect();
        for bi in 0..self.m.buildings.len() {
            let b = self.m.buildings[bi].clone();
            let housing = matches!(
                b.kind,
                BuildingKind::House | BuildingKind::Terrace | BuildingKind::Apartments | BuildingKind::Shop | BuildingKind::School | BuildingKind::Restaurant | BuildingKind::Other
            );
            let eave = pitched_roof(&b).map_or(b.height, |r| r.eave);
            if !housing || eave < PIPE_MIN_EAVE_M || matches!(b.wall, WallKind::Glass | WallKind::Metal) {
                continue;
            }
            let sign = if signed_area(&b.footprint) >= 0.0 { 1.0 } else { -1.0 };
            let mut faces: Vec<(f32, usize)> = Vec::new();
            for i in 0..b.footprint.len() {
                let (p, q) = (b.footprint[i], b.footprint[(i + 1) % b.footprint.len()]);
                let len = seg_len(p, q);
                if len < 2.0 {
                    continue;
                }
                let n = outward(p, q, sign);
                let out = Vec2::new((p.x + q.x) / 2.0 + n.x, (p.y + q.y) / 2.0 + n.y);
                if self.m.is_blocked(out) || self.m.roads.iter().any(|r| dist_to_way(out, r) <= r.width * 0.5 + 1.5) {
                    continue;
                }
                let onto_yard = yards.iter().any(|&y| inside(out, &self.m.areas[y].polygon));
                let onto_alley = self.m.alleys.iter().any(|a| dist_to_way(out, a) <= a.width * 0.5 + 3.0);
                if onto_yard || onto_alley {
                    faces.push((len, i));
                }
            }
            if faces.is_empty() {
                continue;
            }
            let total: f32 = faces.iter().map(|f| f.0).sum();
            let want = ((total / PIPE_EVERY_M).round() as usize).max(1);
            faces.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
            for k in 0..want {
                let (len, i) = faces[k % faces.len()];
                let (p, q) = (b.footprint[i], b.footprint[(i + 1) % b.footprint.len()]);
                let n = outward(p, q, sign);
                let first_end = self.range(0.15, 0.85) < 0.5;
                let end = first_end ^ ((k / faces.len()) % 2 == 1);
                let near = (0.3 / len).min(0.45);
                let at_t = |t: f32| Vec2::new(p.x + (q.x - p.x) * t + n.x * 0.05, p.y + (q.y - p.y) * t + n.y * 0.05);
                let reachable = |m: &MapData, pos: Vec2| {
                    let out = Vec2::new(pos.x + n.x * 0.8, pos.y + n.y * 0.8);
                    !m.is_blocked(out)
                        && m.buildings.iter().enumerate().all(|(j, o)| j == bi || sim::map::dist_to_boundary(&o.footprint, pos) > 0.7)
                        && !m.fences.iter().any(|f| f.points.windows(2).any(|w| sim::map::dist_seg(pos, w[0], w[1]) < 0.5))
                };
                let (ta, tb) = if end { (near, 1.0 - near) } else { (1.0 - near, near) };
                let Some(pos) = [ta, tb].into_iter().map(at_t).find(|&pp| reachable(self.m, pp)) else { continue };
                let (material, diameter_cm) =
                    if self.chance(cast_iron) { (PipeMaterial::CastIron, self.range(8.0, 11.0)) } else { (PipeMaterial::Pvc, self.range(6.5, 8.0)) };
                self.m.drainpipes.push(Drainpipe { pos, building: bi as u32, top_m: eave, diameter_cm, material });
            }
        }
    }

    fn trees(&mut self, crowns: &[(Vec2, f32, f32)], origins: &[(Vec2, sim::map::Source)]) {
        for pi in 0..self.m.props.len() {
            if self.m.props[pi].kind != PropKind::Tree {
                continue;
            }
            let pos = self.m.props[pi].pos;
            let street = self.m.roads.iter().any(|r| dist_to_way(pos, r) <= r.width * 0.5 + 5.0);
            let mut height_m = self.range(6.0, 14.0);
            let mut crown_radius_m = self.range(2.0, 4.0);
            let mut height_measured = false;
            let source = origins.iter().find(|(p, _)| (p.x - pos.x).abs() < 0.01 && (p.y - pos.y).abs() < 0.01).map_or(sim::map::Source::Generated, |o| o.1);
            if let Some(&(_, r, h)) = crowns.iter().find(|(p, _, _)| (p.x - pos.x).abs() < 0.01 && (p.y - pos.y).abs() < 0.01) {
                height_measured = h > 0.0;
                if r > 0.0 {
                    crown_radius_m = r;
                }
                height_m = if h > 0.0 {
                    h.clamp(2.5, 45.0)
                } else if h < 0.0 {
                    (-h).clamp(2.5, 45.0)
                } else {
                    (crown_radius_m * 2.2 + 3.0 + (height_m - 10.0) * 0.25).clamp(4.0, 25.0)
                };
            }
            let lowest_branch_m = (if street { STREET_TREE_BRANCH_M } else { GARDEN_TREE_BRANCH_M }).min(height_m * 0.4);
            self.m.trees.push(Tree { prop: pi as u32, height_m, trunk_radius_m: 0.05 + 0.01 * height_m, crown_radius_m, lowest_branch_m, palm: false, source, height_measured, leaf_type: None, leaf_cycle: None, genus: None, species: None });
        }
    }
}

pub fn ensure_entrances(map: &mut MapData) {
    map.build_index();
    crate::boundaries::clear_doors(map);
    crate::access::open_doors(map);
    crate::enclosure::path_gates(map);
    map.build_index();
    crate::access::connect_yards(map);
    map.build_index();
}

pub fn add_features_with(map: &mut MapData, seed: u64, crowns: &[(Vec2, f32, f32)], origins: &[(Vec2, sim::map::Source)]) {
    map.build_index();
    let cut = vec![Vec::new(); map.fences.len()];
    let mut mk = Maker { m: map, rng: Rng::new(seed ^ SALT), cut };
    mk.openings();
    mk.pipes();
    mk.trees(crowns, origins);
    map.roof_links = derive_roof_links(map);
    map.build_index();
}
