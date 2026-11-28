use sim::map::{bbox, dist_to_way, point_in_polygon, AreaKind, FenceMaterial, FootAccess, MapData, Opening, OpeningKind, Source, Vec2};
use sim::humans::WalkGrid;

const CELL: f32 = 0.5;

pub struct Access {
    w: usize,
    h: usize,
    labels: Vec<usize>,
    sizes: Vec<usize>,
    public: Vec<bool>,
    owners: Vec<usize>,
    grid: WalkGrid,
}

impl Access {
    fn cell(&self, p: Vec2) -> Option<usize> {
        let (x, y) = ((p.x / CELL).floor() as i32, (p.y / CELL).floor() as i32);
        (x >= 0 && y >= 0 && (x as usize) < self.w && (y as usize) < self.h).then(|| y as usize * self.w + x as usize)
    }

    fn component(&self, p: Vec2) -> Option<usize> {
        self.cell(p).map(|i| self.labels[i]).filter(|i| *i < self.sizes.len())
    }

    pub fn reachable(&self, p: Vec2) -> bool {
        self.component(p).is_some_and(|i| self.public[i])
    }

    pub fn walkable(&self, p: Vec2) -> bool { self.component(p).is_some() }

    pub fn build(m: &MapData) -> Self {
        let mut grid = crate::gamify::grids::base_grid(m);
        crate::gamify::grids::add_things(&mut grid, &m.things);
        let (w, h) = (grid.w as usize, grid.h as usize);
        let domain = grid.domains.clone();
        let seed = grid.public.clone();
        let mut out = Self { w, h, labels: vec![usize::MAX; w * h], sizes: Vec::new(), public: Vec::new(), owners: Vec::new(), grid };
        let mut stack = Vec::new();
        for start in 0..w * h {
            if out.grid.is_blocked_cell((start as u32 % out.grid.w, start as u32 / out.grid.w)) || out.labels[start] != usize::MAX { continue; }
            let id = out.sizes.len();
            out.sizes.push(0);
            out.public.push(false);
            out.owners.push(domain[start]);
            out.labels[start] = id;
            stack.push(start);
            while let Some(i) = stack.pop() {
                out.sizes[id] += 1;
                out.public[id] |= seed[i];
                for (x, y) in [(i % w + 1, i / w), ((i % w).wrapping_sub(1), i / w), (i % w, i / w + 1), (i % w, (i / w).wrapping_sub(1)), (i % w + 1, i / w + 1), ((i % w).wrapping_sub(1), i / w + 1), (i % w + 1, (i / w).wrapping_sub(1)), ((i % w).wrapping_sub(1), (i / w).wrapping_sub(1))] {
                    if x >= w || y >= h { continue; }
                    let j = y * w + x;
                    if domain[j] != domain[i] || out.labels[j] != usize::MAX || !out.grid.can_step(((i % w) as u32, (i / w) as u32), (x as u32, y as u32)) { continue; }
                    out.labels[j] = id;
                    stack.push(j);
                }
            }
        }
        for i in 0..w * h {
            let id = out.labels[i];
            if id == usize::MAX || out.owners[id] == 0 { continue; }
            for (x, y) in [(i % w + 1, i / w), ((i % w).wrapping_sub(1), i / w), (i % w, i / w + 1), (i % w, (i / w).wrapping_sub(1)), (i % w + 1, i / w + 1), ((i % w).wrapping_sub(1), i / w + 1), (i % w + 1, (i / w).wrapping_sub(1)), ((i % w).wrapping_sub(1), (i / w).wrapping_sub(1))] {
                if x >= w || y >= h { continue; }
                let other = out.labels[y * w + x];
                if other != usize::MAX && out.owners[other] == 0 && out.public[other] && out.grid.can_step(((i % w) as u32, (i / w) as u32), (x as u32, y as u32)) { out.public[id] = true; }
            }
        }
        out
    }
}

pub fn assign_domains(m: &MapData, grid: &mut WalkGrid) {
    let (w, h) = (grid.w as usize, grid.h as usize);
    let at = |i: usize| Vec2::new((i % w) as f32 * CELL + CELL * 0.5, (i / w) as f32 * CELL + CELL * 0.5);
    let mut domain = vec![0; w * h];
    let mut seed = vec![false; w * h];
    let mut denied = vec![false; w * h];
    let mut owner = 0;
    let mut stamp = |polygon: &[Vec2], overwrite: bool| {
        owner += 1;
        let (lo, hi) = bbox(polygon);
        let x0 = (lo.x.max(0.0) / CELL).floor() as usize;
        let y0 = (lo.y.max(0.0) / CELL).floor() as usize;
        let x1 = ((hi.x / CELL).ceil() as usize).min(w);
        let y1 = ((hi.y / CELL).ceil() as usize).min(h);
        for y in y0..y1 { for x in x0..x1 {
            let i = y * w + x;
            if (overwrite || domain[i] == 0) && point_in_polygon(at(i), polygon) { domain[i] = owner; }
        } }
    };
    for lot in m.lots.iter().filter(|l| l.residential) { stamp(&lot.outline, true); }
    for yard in m.areas.iter().filter(|a| a.kind == AreaKind::Yard) { stamp(&yard.polygon, false); }
    for (road, way) in m.paths.iter().chain(&m.alleys).map(|w| (false, w)).chain(m.roads.iter().map(|w| (true, w))) {
        let public = matches!(way.foot_access, Some(FootAccess::Public | FootAccess::Permissive)) || road && way.foot_access.is_none();
        let restricted = matches!(way.foot_access, Some(FootAccess::Private | FootAccess::Destination | FootAccess::No));
        if !public && !restricted { continue; }
        owner += 1;
        let (lo, hi) = bbox(&way.points);
        let half = way.outer_half();
        let x0 = ((lo.x - half).max(0.0) / CELL).floor() as usize;
        let y0 = ((lo.y - half).max(0.0) / CELL).floor() as usize;
        let x1 = (((hi.x + half) / CELL).ceil() as usize).min(w);
        let y1 = (((hi.y + half) / CELL).ceil() as usize).min(h);
        for y in y0..y1 { for x in x0..x1 {
            let i = y * w + x;
        if dist_to_way(at(i), way) > half { continue; }
        if public { domain[i] = 0; seed[i] = true; }
        else if !seed[i] {
            if way.foot_access == Some(FootAccess::No) { denied[i] = true; }
            if domain[i] == 0 { domain[i] = owner; }
        }
        } }
    }
    for i in 0..w * h { if denied[i] && !seed[i] { grid.set_blocked(((i % w) as u32, (i / w) as u32), true); } }
    grid.domains = domain;
    grid.public = seed;
}

pub fn connect_yards(m: &mut MapData) -> usize {
    let access = Access::build(m);
    let mut candidates = Vec::new();
    for (fi, fence) in m.fences.iter().enumerate() {
        if m.openings.iter().any(|o| o.fence as usize == fi && o.source != Source::Generated && !o.human_passable(fence.height)) { continue; }
        let mut along = 0.0;
        for segment in fence.points.windows(2) {
            let len = (segment[1].x - segment[0].x).hypot(segment[1].y - segment[0].y);
            let normal = Vec2::new(-(segment[1].y - segment[0].y) / len.max(0.01), (segment[1].x - segment[0].x) / len.max(0.01));
            for k in 2..(len / CELL).floor() as usize {
                let d = k as f32 * CELL;
                if len - d < 0.75 { continue; }
                let p = Vec2::new(segment[0].x + (segment[1].x - segment[0].x) * d / len, segment[0].y + (segment[1].y - segment[0].y) * d / len);
                let sides = [Vec2::new(p.x + normal.x * 0.75, p.y + normal.y * 0.75), Vec2::new(p.x - normal.x * 0.75, p.y - normal.y * 0.75)];
                let (Some(a), Some(b)) = (access.component(sides[0]), access.component(sides[1])) else { continue; };
                if a == b || access.public[a] && access.public[b] { continue; }
                let same_yard = access.owners[a] == access.owners[b] && access.owners[a] != 0;
                let public_side = access.owners[a] == 0 && access.public[a] || access.owners[b] == 0 && access.public[b];
                if !same_yard && !public_side || !access.grid.height_clear(sides[0], sides[1]) { continue; }
                if [a, b].iter().any(|i| !access.public[*i] && access.sizes[*i] as f32 * CELL * CELL < 9.0) { continue; }
                if !sides.iter().any(|p| m.areas.iter().any(|a| a.kind == AreaKind::Yard && point_in_polygon(*p, &a.polygon))) { continue; }
                if m.openings.iter().any(|o| o.fence as usize == fi && o.s0 < along + d + 0.75 && o.s1 > along + d - 0.75 && o.source != Source::Generated) { continue; }
                let existing = m.openings.iter().any(|o| o.fence as usize == fi && o.s0 < along + d + 0.6 && o.s1 > along + d - 0.6);
                candidates.push(((fence.source != Source::Generated, !same_yard, !existing, fi, k), a, b, fi, along + d, p));
            }
            along += len;
        }
    }
    candidates.sort_by_key(|v| v.0);
    let mut connected = access.public.clone();
    let mut added = 0;
    while let Some((_, a, b, fi, s, p)) = candidates.iter().copied().find(|(_, a, b, ..)| connected[*a] != connected[*b]) {
        let fence = &m.fences[fi];
        if let Some(o) = m.openings.iter_mut().find(|o| o.fence as usize == fi && o.s0 < s + 0.6 && o.s1 > s - 0.6) {
            o.s0 = o.s0.min(s - 0.6); o.s1 = o.s1.max(s + 0.6); o.bottom_cm = 0.0; o.top_cm = fence.height * 100.0;
            o.kind = if fence.material == FenceMaterial::Hedge { OpeningKind::Gap } else { OpeningKind::Gate };
        } else { m.openings.push(Opening { source: Source::Generated, fence: fi as u32, s0: s - 0.6, s1: s + 0.6, bottom_cm: 0.0, top_cm: fence.height * 100.0, kind: if fence.material == FenceMaterial::Hedge { OpeningKind::Gap } else { OpeningKind::Gate } }); }
        crate::features::retain_props(m, |q| !(q.kind == sim::map::PropKind::Hedge && (q.pos.x - p.x).hypot(q.pos.y - p.y) < 1.0));
        connected[a] = true; connected[b] = true;
        added += 1;
    }
    added
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gates_reconnect_yard_sections_without_crossing_neighbours() {
        let mut m = sim::map::test_map();
        m.width = 90.0;
        m.height = 90.0;
        m.buildings.clear();
        m.props.clear();
        m.trees.clear();
        m.yard_objects.clear();
        m.openings.clear();
        m.alleys.clear();
        m.paths.clear();
        m.roads = vec![sim::map::Way::new(vec![Vec2::new(0.0, 10.0), Vec2::new(90.0, 10.0)], 10.0)];
        let polygon = vec![Vec2::new(20.0, 15.0), Vec2::new(60.0, 15.0), Vec2::new(60.0, 70.0), Vec2::new(20.0, 70.0)];
        m.areas = vec![sim::map::Area { kind: AreaKind::Yard, polygon: polygon.clone() }];
        let mut ring = polygon;
        ring.push(ring[0]);
        m.fences = vec![sim::map::Fence::new(ring, 1.8), sim::map::Fence::new(vec![Vec2::new(20.0, 40.0), Vec2::new(60.0, 40.0)], 1.8)];
        m.openings.push(Opening { source: sim::map::Source::Generated, fence: 0, s0: 19.4, s1: 20.6, bottom_cm: 0.0, top_cm: 180.0, kind: OpeningKind::Gate });
        m.build_index();
        assert!(!Access::build(&m).reachable(Vec2::new(40.0, 60.0)));
        assert_eq!(connect_yards(&mut m), 1);
        assert_eq!(m.openings.last().unwrap().fence, 1);
        assert!(Access::build(&m).reachable(Vec2::new(40.0, 60.0)));
        m.openings.clear();
        m.fences.truncate(1);
        m.roads[0] = sim::map::Way::new(vec![Vec2::new(0.0, 0.0), Vec2::new(90.0, 0.0)], 2.0);
        m.lots = [(0.0, 15.0, 20.0, 70.0), (60.0, 15.0, 90.0, 70.0), (20.0, 0.0, 60.0, 15.0), (20.0, 70.0, 60.0, 90.0)].into_iter().map(|(x0, y0, x1, y1)| sim::map::Lot {
            outline: vec![Vec2::new(x0, y0), Vec2::new(x1, y0), Vec2::new(x1, y1), Vec2::new(x0, y1)], residential: true, storeys: 0.0, year_built: 0,
        }).collect();
        m.build_index();
        assert_eq!(connect_yards(&mut m), 0);
    }
}
