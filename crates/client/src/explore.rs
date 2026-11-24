//! `--script explore`: an automatic, randomized map explorer for the sandbox (and a future test script).
//!
//! Whenever its queue of legs runs dry it picks the next thing to do at random, weighted toward ground it has not
//! been on yet:
//! * **gap / hole**: walk to a fence opening and through it to the far side;
//! * **fence**: climb a fence (walk into it) and balance along its top for a few metres, then hop down;
//! * **pipe**: climb a drainpipe onto its roof, cross the roof, and sometimes jump to the next roof;
//! * **tree**: climb a tree;
//! * **wander**: walk or run to a fresh spot nearby, or now and then to unexplored ground further away.
//!
//! Legs are ordinary script legs ([`crate::drive::Leg`]), so a move this body cannot make is given up by the usual
//! timeout and stall rules and the explorer just picks again. Everything is drawn from one seeded generator: the same
//! map, seed and individual give the same run. [`Explorer::summary`] reports coverage and what was taken.

use crate::drive::{Driver, Leg, Place};
use sim::map::{MapData, OpeningKind, Vec2};

/// Coverage cells, metres.
const CELL_M: f32 = 2.0;
/// Features further than this are not picked (the explorer would spend the run walking).
const NEAR_M: f32 = 40.0;
/// After this many legs in a row that did not arrive, the next pick is an escape (see [`Explorer::next_legs`]).
const STUCK_LEGS: u32 = 3;
/// How far an escape looks for something to climb, metres.
const ESCAPE_M: f32 = 15.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Act {
    Gap,
    Fence,
    Pipe,
    Tree,
    Wander,
}

/// What the explorer did, for the summary.
#[derive(Clone, Copy, Debug, Default)]
pub struct Tally {
    pub legs: u32,
    pub legs_done: u32,
    pub gaps_tried: u32,
    pub fences_tried: u32,
    pub pipes_tried: u32,
    pub trees_tried: u32,
    pub roof_jumps_tried: u32,
    pub wanders: u32,
    pub far_wanders: u32,
    /// Times the explorer was stuck and tried to climb out.
    pub escapes: u32,
    /// Seconds on each kind of place.
    pub on_fence_s: f32,
    pub on_roof_s: f32,
    pub in_tree_s: f32,
    pub climbing_s: f32,
}

struct Gap {
    at: Vec2,
    normal: Vec2,
    hole: bool,
}

pub struct Explorer {
    rng: u64,
    cols: usize,
    rows: usize,
    seen: Vec<bool>,
    seen_count: usize,
    /// 10 m blocks visited (how widely the run spread).
    blocks: std::collections::BTreeSet<(i32, i32)>,
    walkable_cells: usize,
    gaps: Vec<Gap>,
    /// Fence polylines (not hedges) as point lists.
    fences: Vec<Vec<Vec2>>,
    /// Drainpipes: (foot, roof point of its building).
    pipes: Vec<(Vec2, Vec2, u32)>,
    trees: Vec<Vec2>,
    /// Roof jumps: (building it starts from, from, to).
    links: Vec<(u32, Vec2, Vec2)>,
    used: Vec<(Act, usize)>,
    pub duration_s: f32,
    pub tally: Tally,
    last_report: f32,
    distance_m: f32,
    last_pos: Option<Vec2>,
    map_w: f32,
    map_h: f32,
    /// Legs in a row that ended without arriving.
    fails: u32,
    /// The search radius for features (smaller while escaping).
    reach_m: f32,
}

fn centroid(p: &[Vec2]) -> Vec2 {
    let k = p.len().max(1) as f32;
    Vec2::new(p.iter().map(|q| q.x).sum::<f32>() / k, p.iter().map(|q| q.y).sum::<f32>() / k)
}

/// The point at distance `s` along a polyline and the direction of its segment there.
fn along(points: &[Vec2], s: f32) -> Option<(Vec2, Vec2)> {
    let mut left = s.max(0.0);
    for w in points.windows(2) {
        let (a, b) = (w[0], w[1]);
        let l = (b.x - a.x).hypot(b.y - a.y);
        if l < 1e-4 {
            continue;
        }
        let d = Vec2::new((b.x - a.x) / l, (b.y - a.y) / l);
        if left <= l {
            return Some((Vec2::new(a.x + d.x * left, a.y + d.y * left), d));
        }
        left -= l;
    }
    let n = points.len();
    (n >= 2).then(|| {
        let (a, b) = (points[n - 2], points[n - 1]);
        let l = (b.x - a.x).hypot(b.y - a.y).max(1e-4);
        (b, Vec2::new((b.x - a.x) / l, (b.y - a.y) / l))
    })
}

/// The distance along a polyline of its point nearest to `q`, and that point.
fn nearest_along(points: &[Vec2], q: Vec2) -> (f32, Vec2) {
    let (mut best, mut at, mut s) = ((f32::MAX, 0.0f32), points.first().copied().unwrap_or(q), 0.0f32);
    for w in points.windows(2) {
        let (a, b) = (w[0], w[1]);
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let l2 = (dx * dx + dy * dy).max(1e-8);
        let t = (((q.x - a.x) * dx + (q.y - a.y) * dy) / l2).clamp(0.0, 1.0);
        let p = Vec2::new(a.x + dx * t, a.y + dy * t);
        let d = dist(p, q);
        if d < best.0 {
            best = (d, s + t * l2.sqrt());
            at = p;
        }
        s += l2.sqrt();
    }
    (best.1, at)
}

fn polyline_len(points: &[Vec2]) -> f32 {
    points.windows(2).map(|w| (w[1].x - w[0].x).hypot(w[1].y - w[0].y)).sum()
}

fn dist(a: Vec2, b: Vec2) -> f32 {
    (b.x - a.x).hypot(b.y - a.y)
}

fn leg(stage: &'static str, to: Vec2, run: bool, sneak: bool, jump_within: Option<f32>, from: Vec2) -> Leg {
    Leg { stage, to, run, sneak, jump_within, timeout_s: dist(from, to) / 0.9 + 6.0 }
}

/// Legs from `from` to `to` round buildings and water (the humans' path finder), a straight leg when it finds no
/// path. Fences are left in the way: the body climbs or squeezes them, or the leg is given up.
/// Legs along the ground path from `from` to `to`, or `None` when there is none (a courtyard closed by buildings, a
/// spot across water): walking straight at it would only push into the wall between. A hop under 3 m goes straight.
fn route(map: &MapData, stage: &'static str, from: Vec2, to: Vec2, run: bool) -> Option<Vec<Leg>> {
    // Up on a roof (or anywhere the ground search cannot start) the body goes straight: the driver walks the roof and
    // drops off its edge, which no ground route describes.
    let off_ground = map.is_blocked(from);
    let path = match animal_path(map, from, to) {
        Some(p) => p,
        None if off_ground || dist(from, to) < 3.0 => vec![from, to],
        None => return None,
    };
    let mut out = Vec::new();
    let mut prev = from;
    for &p in path.iter().skip(1) {
        out.push(leg(stage, p, run, false, None, prev));
        prev = p;
    }
    if out.is_empty() {
        out.push(leg(stage, to, run, false, None, from));
    }
    Some(out)
}

/// Margin round the two ends that [`animal_path`] searches, metres.
const PATH_MARGIN_M: f32 = 90.0;

/// A ground route for an animal from `a` to `b`: round buildings and water only, since fences, walls and hedges are
/// climbed or squeezed through on the way (the driver mounts what it walks into). A* over 1 m cells (8 neighbours, no
/// corner cutting) in the box round both ends, then straightened wherever the straight line stays clear. The points
/// start with `a` and end with `b`; `None` when buildings and water close `b` off (a courtyard with no way in).
fn animal_path(map: &MapData, a: Vec2, b: Vec2) -> Option<Vec<Vec2>> {
    use std::cmp::Reverse;
    use std::collections::BinaryHeap;
    // Hedges have no top to climb over: they are walls to the route, except at their holes and gaps.
    let (blo, bhi) = (Vec2::new(a.x.min(b.x) - PATH_MARGIN_M, a.y.min(b.y) - PATH_MARGIN_M), Vec2::new(a.x.max(b.x) + PATH_MARGIN_M, a.y.max(b.y) + PATH_MARGIN_M));
    let hedges: Vec<(Vec2, Vec2)> = map
        .fences
        .iter()
        .filter(|f| f.material == sim::map::FenceMaterial::Hedge)
        .flat_map(|f| f.points.windows(2).map(|w| (w[0], w[1])).collect::<Vec<_>>())
        .filter(|(p, q)| p.x.max(q.x) >= blo.x && p.x.min(q.x) <= bhi.x && p.y.max(q.y) >= blo.y && p.y.min(q.y) <= bhi.y)
        .collect();
    let holes: Vec<Vec2> = map
        .openings
        .iter()
        .filter(|o| map.fences.get(o.fence as usize).is_some_and(|f| f.material == sim::map::FenceMaterial::Hedge))
        .filter_map(|o| along(&map.fences[o.fence as usize].points, (o.s0 + o.s1) * 0.5).map(|(p, _)| p))
        .collect();
    // A walking leg does not line the body up with a hedge's hole (the gap/hole act does that), so a route treats
    // every hedge as solid.
    let _ = &holes;
    let in_hedge = |p: Vec2| hedges.iter().any(|(s, e)| sim::map::dist_seg(p, *s, *e) < 0.6);
    let blocked = |p: Vec2| map.is_blocked(p) || in_hedge(p);
    let clear = |p: Vec2, q: Vec2| {
        let n = (dist(p, q) / 0.4).ceil().max(1.0) as usize;
        (1..n).all(|k| {
            let t = k as f32 / n as f32;
            !blocked(Vec2::new(p.x + (q.x - p.x) * t, p.y + (q.y - p.y) * t))
        })
    };
    if clear(a, b) {
        return Some(vec![a, b]);
    }
    let x0 = ((a.x.min(b.x) - PATH_MARGIN_M).floor() as i32).max(0);
    let y0 = ((a.y.min(b.y) - PATH_MARGIN_M).floor() as i32).max(0);
    let x1 = ((a.x.max(b.x) + PATH_MARGIN_M).ceil() as i32).min(map.width.ceil() as i32 - 1);
    let y1 = ((a.y.max(b.y) + PATH_MARGIN_M).ceil() as i32).min(map.height.ceil() as i32 - 1);
    let (w, h) = (x1 - x0 + 1, y1 - y0 + 1);
    if w <= 0 || h <= 0 {
        return None;
    }
    let centre = |c: (i32, i32)| Vec2::new(c.0 as f32 + 0.5, c.1 as f32 + 0.5);
    let idx = |c: (i32, i32)| ((c.1 - y0) * w + (c.0 - x0)) as usize;
    let free: Vec<bool> = (0..w * h).map(|k| !blocked(centre((x0 + k % w, y0 + k / w)))).collect();
    // Start and goal: the nearest free cell (a body pressed to a wall stands on a cell whose centre is inside it).
    let near_free = |p: Vec2| -> Option<(i32, i32)> {
        let c = ((p.x.floor() as i32).clamp(x0, x1), (p.y.floor() as i32).clamp(y0, y1));
        let mut best: Option<(f32, (i32, i32))> = None;
        for dy in -2..=2 {
            for dx in -2..=2 {
                let n = (c.0 + dx, c.1 + dy);
                if n.0 >= x0 && n.0 <= x1 && n.1 >= y0 && n.1 <= y1 && free[idx(n)] {
                    let d = dist(p, centre(n));
                    if best.map_or(true, |(bd, _)| d < bd) {
                        best = Some((d, n));
                    }
                }
            }
        }
        best.map(|(_, n)| n)
    };
    if blocked(b) {
        return None; // the goal itself is in a hedge (or a wall): no way to stand there
    }
    let (s, g) = (near_free(a)?, near_free(b)?);
    let heur = |c: (i32, i32)| {
        let (dx, dy) = ((c.0 - g.0).abs(), (c.1 - g.1).abs());
        10 * dx.max(dy) + 4 * dx.min(dy)
    };
    let mut cost = vec![i32::MAX; (w * h) as usize];
    let mut from = vec![u32::MAX; (w * h) as usize];
    let mut open = BinaryHeap::new();
    cost[idx(s)] = 0;
    open.push(Reverse((heur(s), idx(s) as u32)));
    while let Some(Reverse((_, k))) = open.pop() {
        let c = (x0 + k as i32 % w, y0 + k as i32 / w);
        if c == g {
            break;
        }
        let ck = cost[k as usize];
        for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1), (1, 1), (1, -1), (-1, 1), (-1, -1)] {
            let n = (c.0 + dx, c.1 + dy);
            if n.0 < x0 || n.0 > x1 || n.1 < y0 || n.1 > y1 || !free[idx(n)] {
                continue;
            }
            if dx != 0 && dy != 0 && (!free[idx((c.0 + dx, c.1))] || !free[idx((c.0, c.1 + dy))]) {
                continue;
            }
            let nc = ck + if dx != 0 && dy != 0 { 14 } else { 10 };
            if nc < cost[idx(n)] {
                cost[idx(n)] = nc;
                from[idx(n)] = k;
                open.push(Reverse((nc + heur(n), idx(n) as u32)));
            }
        }
    }
    if cost[idx(g)] == i32::MAX {
        return None;
    }
    let mut cells = vec![centre(g)];
    let mut k = idx(g) as u32;
    while from[k as usize] != u32::MAX {
        k = from[k as usize];
        cells.push(centre((x0 + k as i32 % w, y0 + k as i32 / w)));
    }
    cells.reverse();
    cells[0] = a;
    *cells.last_mut().unwrap() = b;
    // Straighten: from each kept point, jump to the furthest point still in clear sight.
    let mut out = vec![a];
    let mut i = 0;
    while i < cells.len() - 1 {
        let mut j = cells.len() - 1;
        while j > i + 1 && !clear(cells[i], cells[j]) {
            j -= 1;
        }
        out.push(cells[j]);
        i = j;
    }
    Some(out)
}

/// A point `m` metres out from `p`, away from the centre `c` (off a wall or a trunk).
fn out_from(p: Vec2, c: Vec2, m: f32) -> Vec2 {
    let (dx, dy) = (p.x - c.x, p.y - c.y);
    let l = dx.hypot(dy).max(1e-3);
    Vec2::new(p.x + dx / l * m, p.y + dy / l * m)
}

impl Explorer {
    pub fn new(map: &MapData, seed: u64, duration_s: f32) -> Explorer {
        let cols = (map.width / CELL_M).ceil().max(1.0) as usize;
        let rows = (map.height / CELL_M).ceil().max(1.0) as usize;
        let mut walkable_cells = 0;
        for r in 0..rows {
            for c in 0..cols {
                let p = Vec2::new((c as f32 + 0.5) * CELL_M, (r as f32 + 0.5) * CELL_M);
                walkable_cells += (!map.is_blocked(p)) as usize;
            }
        }
        let gaps = map
            .openings
            .iter()
            .filter_map(|o| {
                let f = map.fences.get(o.fence as usize)?;
                let (at, d) = along(&f.points, (o.s0 + o.s1) * 0.5)?;
                Some(Gap { at, normal: Vec2::new(-d.y, d.x), hole: matches!(o.kind, OpeningKind::Hole) })
            })
            .collect();
        let fences = map
            .fences
            .iter()
            // Only fences with a top to walk along (boards, walls), not hedges, chain link or bare railings.
            .filter(|f| f.material != sim::map::FenceMaterial::Hedge && f.top_width_cm >= 5.0 && polyline_len(&f.points) >= 4.0)
            .map(|f| f.points.clone())
            .collect();
        let pipes = map
            .drainpipes
            .iter()
            .filter_map(|p| map.buildings.get(p.building as usize).map(|b| (p.pos, centroid(&b.footprint), p.building)))
            .collect();
        // Every tree prop (a tree record only adds its size; the traversal world gives the others a default one).
        let trees = map.props.iter().filter(|p| p.kind == sim::map::PropKind::Tree).map(|p| p.pos).collect();
        let links = map.roof_links.iter().map(|l| (l.a, l.from, l.to)).collect();
        Explorer {
            rng: seed ^ 0x9E37_79B9_7F4A_7C15,
            cols,
            rows,
            seen: vec![false; cols * rows],
            seen_count: 0,
            blocks: std::collections::BTreeSet::new(),
            walkable_cells: walkable_cells.max(1),
            gaps,
            fences,
            pipes,
            trees,
            links,
            used: Vec::new(),
            duration_s,
            tally: Tally::default(),
            last_report: 0.0,
            distance_m: 0.0,
            last_pos: None,
            map_w: map.width,
            map_h: map.height,
            fails: 0,
            reach_m: NEAR_M,
        }
    }

    fn next_u(&mut self) -> f32 {
        // splitmix64
        self.rng = self.rng.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.rng;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) >> 40) as f32 / (1u64 << 24) as f32
    }

    fn cell(&self, p: Vec2) -> Option<usize> {
        let (c, r) = ((p.x / CELL_M).floor(), (p.y / CELL_M).floor());
        (c >= 0.0 && r >= 0.0 && (c as usize) < self.cols && (r as usize) < self.rows).then(|| r as usize * self.cols + c as usize)
    }

    fn seen_at(&self, p: Vec2) -> bool {
        self.cell(p).is_some_and(|i| self.seen[i])
    }

    /// Record where the body is this tick (and the time on fences, roofs and trees).
    pub fn observe(&mut self, d: &Driver, dt: f32) {
        let p = d.pos();
        self.blocks.insert(((p.x / 10.0).floor() as i32, (p.y / 10.0).floor() as i32));
        if let Some(i) = self.cell(p) {
            if !self.seen[i] {
                self.seen[i] = true;
                self.seen_count += 1;
            }
        }
        if let Some(q) = self.last_pos {
            let step = dist(q, p);
            if step < 5.0 {
                self.distance_m += step;
            }
        }
        self.last_pos = Some(p);
        match d.place {
            Place::Fence => self.tally.on_fence_s += dt,
            Place::Roof(_) => self.tally.on_roof_s += dt,
            Place::Tree => self.tally.in_tree_s += dt,
            Place::Climbing => self.tally.climbing_s += dt,
            _ => {}
        }
    }

    /// A line for the log every minute of script time, if one is due.
    pub fn report_due(&mut self, clock: f32) -> Option<String> {
        if clock - self.last_report >= 60.0 {
            self.last_report = clock;
            Some(self.short())
        } else {
            None
        }
    }

    fn short(&self) -> String {
        format!(
            "explored {} m2 of 2 m cells over {} blocks of 10 m ({:.1} % of the open ground), walked {:.0} m, {} legs ({} reached)",
            self.seen_count as f32 * CELL_M * CELL_M,
            self.blocks.len(),
            100.0 * self.seen_count as f32 / self.walkable_cells as f32,
            self.distance_m,
            self.tally.legs,
            self.tally.legs_done
        )
    }

    pub fn leg_ended(&mut self, reached: bool) {
        self.tally.legs_done += reached as u32;
        self.fails = if reached { 0 } else { self.fails + 1 };
    }

    /// The end-of-run summary.
    pub fn summary(&self, d: &Driver) -> String {
        let t = &self.tally;
        let c = d.counts;
        format!(
            "{}; tried {} gaps/holes, {} fence walks, {} pipes, {} trees, {} roof jumps, {} wanders ({} far), {} escapes; on fences {:.0} s, roofs {:.0} s, trees {:.0} s, climbing {:.0} s; squeezes {} made / {} refused, climbs {} made / {} refused, jumps {} made / {} refused, {} transitions",
            self.short(),
            t.gaps_tried,
            t.fences_tried,
            t.pipes_tried,
            t.trees_tried,
            t.roof_jumps_tried,
            t.wanders,
            t.far_wanders,
            t.escapes,
            t.on_fence_s,
            t.on_roof_s,
            t.in_tree_s,
            t.climbing_s,
            c.squeezes,
            c.squeezes_refused,
            c.climbs,
            c.climbs_refused,
            c.jumps,
            c.jumps_refused,
            c.transitions
        )
    }

    /// Pick one of `cands` (index, position) within reach, favouring unseen ground and ones not used yet.
    fn pick(&mut self, act: Act, here: Vec2, cands: &[(usize, Vec2)]) -> Option<usize> {
        let near: Vec<(usize, f32)> = cands
            .iter()
            .filter(|(_, p)| dist(here, *p) <= self.reach_m && dist(here, *p) >= 1.0)
            .map(|&(i, p)| {
                let fresh = if self.seen_at(p) { 1.0 } else { 3.0 };
                let unused = if self.used.contains(&(act, i)) { 0.15 } else { 1.0 };
                (i, fresh * unused)
            })
            .collect();
        let total: f32 = near.iter().map(|n| n.1).sum();
        if total <= 0.0 {
            return None;
        }
        let mut r = self.next_u() * total;
        for (i, w) in near {
            if r < w {
                self.used.push((act, i));
                return Some(i);
            }
            r -= w;
        }
        None
    }

    /// A walkable spot at distance `lo..hi` from `here`, unseen if possible.
    fn spot(&mut self, map: &MapData, here: Vec2, lo: f32, hi: f32) -> Option<Vec2> {
        let mut fallback = None;
        for _ in 0..24 {
            let (a, r) = (self.next_u() * std::f32::consts::TAU, lo + self.next_u() * (hi - lo));
            let p = Vec2::new(here.x + a.cos() * r, here.y + a.sin() * r);
            let in_hedge = map.fences.iter().any(|f| f.material == sim::map::FenceMaterial::Hedge && f.points.windows(2).any(|w| sim::map::dist_seg(p, w[0], w[1]) < 0.7));
            if p.x < 1.0 || p.y < 1.0 || p.x > self.map_w - 1.0 || p.y > self.map_h - 1.0 || map.is_blocked(p) || in_hedge {
                continue;
            }
            if !self.seen_at(p) {
                return Some(p);
            }
            fallback.get_or_insert(p);
        }
        fallback
    }

    /// The next few legs from where the body is now.
    pub fn next_legs(&mut self, d: &Driver) -> Vec<Leg> {
        let map = d.world.map();
        let here = d.pos();
        // Approaches run (most of the time); only the careful parts walk: a fence top, a squeeze through a hole.
        let run = self.next_u() < 0.85;
        let roll = self.next_u();
        // Stuck (legs keep failing: a walled yard, a roof with no way down the path finder knows): climb out over the
        // nearest fence, tree or pipe.
        let escaping = self.fails >= STUCK_LEGS;
        self.reach_m = if escaping { ESCAPE_M } else { NEAR_M };
        let act = match roll {
            _ if escaping && roll < 0.6 => Act::Fence,
            _ if escaping && roll < 0.8 => Act::Tree,
            _ if escaping => Act::Pipe,
            r if r < 0.24 => Act::Gap,
            r if r < 0.44 => Act::Fence,
            r if r < 0.56 => Act::Pipe,
            r if r < 0.66 => Act::Tree,
            _ => Act::Wander,
        };
        if escaping {
            self.tally.escapes += 1;
            self.fails = 0;
        }
        let mut legs = match act {
            Act::Gap => {
                let cands: Vec<(usize, Vec2)> = self.gaps.iter().enumerate().map(|(i, g)| (i, g.at)).collect();
                self.pick(act, here, &cands).and_then(|i| {
                    let g = &self.gaps[i];
                    // Approach from the side the body is on, then through to the other.
                    let side = if (here.x - g.at.x) * g.normal.x + (here.y - g.at.y) * g.normal.y >= 0.0 { 1.0 } else { -1.0 };
                    let before = Vec2::new(g.at.x + g.normal.x * side * 1.5, g.at.y + g.normal.y * side * 1.5);
                    let after = Vec2::new(g.at.x - g.normal.x * side * 2.5, g.at.y - g.normal.y * side * 2.5);
                    let stage = if g.hole { "hole" } else { "gap" };
                    self.tally.gaps_tried += 1;
                    let mut v = route(map, stage, here, before, run)?;
                    v.push(leg(stage, after, !g.hole, g.hole, None, before));
                    Some(v)
                })
            }
            Act::Fence => {
                // A fence is as near as its nearest point; the climb starts there.
                let cands: Vec<(usize, Vec2)> = self.fences.iter().enumerate().map(|(i, f)| (i, nearest_along(f, here).1)).collect();
                let picked = self.pick(act, here, &cands);
                picked.and_then(|i| {
                    let f = self.fences[i].clone();
                    let len = polyline_len(&f);
                    let s0 = nearest_along(&f, here).0;
                    let walk = 3.0 + self.next_u() * 6.0;
                    let s1 = if self.next_u() < 0.5 { (s0 + walk).min(len) } else { (s0 - walk).max(0.0) };
                    let (a, _) = along(&f, s0)?;
                    let (b, db) = along(&f, s1)?;
                    let off = Vec2::new(b.x - db.y * 1.5, b.y + db.x * 1.5);
                    let beside = out_from(a, Vec2::new(a.x - (here.x - a.x), a.y - (here.y - a.y)), 1.2);
                    self.tally.fences_tried += 1;
                    let mut v = route(map, "fence climb", here, beside, run)?;
                    v.extend([leg("fence climb", a, false, false, None, beside), leg("fence walk", b, false, false, None, a), leg("fence down", off, true, false, None, b)]);
                    Some(v)
                })
            }
            Act::Pipe => {
                let cands: Vec<(usize, Vec2)> = self.pipes.iter().enumerate().map(|(i, p)| (i, p.0)).collect();
                let picked = self.pick(act, here, &cands);
                picked.and_then(|i| {
                    let (foot, roof, b) = self.pipes[i];
                    self.tally.pipes_tried += 1;
                    let off_wall = out_from(foot, roof, 1.0);
                    let mut v = route(map, "pipe", here, off_wall, run)?;
                    v.extend([leg("pipe", foot, false, false, None, off_wall), leg("roof", roof, true, false, None, foot)]);
                    // Sometimes on to the next roof across the gap.
                    let jumps: Vec<(Vec2, Vec2)> = self.links.iter().filter(|l| l.0 == b).map(|l| (l.1, l.2)).collect();
                    if !jumps.is_empty() && self.next_u() < 0.5 {
                        let (from, to) = jumps[(self.next_u() * jumps.len() as f32) as usize % jumps.len()];
                        self.tally.roof_jumps_tried += 1;
                        v.push(leg("roof", from, true, false, None, roof));
                        v.push(leg("roof jump", to, true, false, Some(1.5), from));
                    }
                    Some(v)
                })
            }
            Act::Tree => {
                let cands: Vec<(usize, Vec2)> = self.trees.iter().copied().enumerate().collect();
                self.pick(act, here, &cands).and_then(|i| {
                    let t = self.trees[i];
                    // Through the trunk: walking into it climbs it.
                    let dx = t.x - here.x;
                    let dy = t.y - here.y;
                    let l = dx.hypot(dy).max(1e-3);
                    let beyond = Vec2::new(t.x + dx / l * 1.0, t.y + dy / l * 1.0);
                    let beside = Vec2::new(t.x - dx / l * 1.5, t.y - dy / l * 1.5);
                    self.tally.trees_tried += 1;
                    let mut v = route(map, "tree", here, beside, run)?;
                    v.extend([leg("tree", t, false, false, None, beside), leg("tree", beyond, false, false, None, t)]);
                    Some(v)
                })
            }
            Act::Wander => None,
        };
        if legs.is_none() && escaping {
            // Nothing to climb near: short straight dashes in random directions (no path finder to lead it back in).
            if let Some(to) = self.spot(map, here, 4.0, 12.0) {
                return vec![leg("escape", to, true, false, None, here)];
            }
        }
        // Wander: nearby fresh ground, or now and then far to unexplored ground; a few tries for a spot with a path.
        for _ in 0..4 {
            if legs.is_some() {
                break;
            }
            let far = self.next_u() < 0.3;
            let to = if far { self.spot(map, here, 50.0, 110.0) } else { self.spot(map, here, 8.0, 35.0) };
            if let Some(to) = to {
                legs = route(map, "wander", here, to, true);
                if legs.is_some() {
                    self.tally.wanders += 1;
                    self.tally.far_wanders += far as u32;
                }
            }
        }
        let legs = legs.unwrap_or_default();
        self.tally.legs += legs.len() as u32;
        legs
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// On the hand-made test map the explorer finds every kind of feature and always has somewhere to go.
    #[test]
    fn explorer_finds_features_and_keeps_moving() {
        let mut map = sim::map::test_map();
        mapgen::interior::add_interiors(&mut map, 1);
        map.build_index();
        let mut e = Explorer::new(&map, 7, 300.0);
        assert!(!e.fences.is_empty() && !e.trees.is_empty(), "fences {} trees {}", e.fences.len(), e.trees.len());
        let d = Driver::new(&map, map.spawn, None, "raccoon").unwrap();
        let mut kinds = std::collections::BTreeSet::new();
        for _ in 0..200 {
            let legs = e.next_legs(&d);
            assert!(!legs.is_empty(), "the explorer always finds a next leg");
            assert!(legs.iter().all(|l| l.to.x.is_finite() && l.to.y.is_finite() && l.timeout_s > 0.0));
            kinds.insert(legs[0].stage);
        }
        assert!(kinds.contains("wander") && kinds.contains("fence climb") && kinds.contains("tree"), "{kinds:?}");
        // Same seed, same choices.
        let mut a = Explorer::new(&map, 7, 300.0);
        let mut b = Explorer::new(&map, 7, 300.0);
        let (la, lb) = (a.next_legs(&d), b.next_legs(&d));
        assert_eq!(la.len(), lb.len());
        assert!(la.iter().zip(&lb).all(|(x, y)| x.stage == y.stage && x.to == y.to));
    }
}
