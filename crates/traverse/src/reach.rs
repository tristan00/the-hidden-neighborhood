//! Reachability: which parts of a map each individual can get to, using the same [`judge`] rules as movement.
//!
//! Ground is flooded on a [`CELL_M`] grid from a start point. A step between two free cells is stopped by a
//! fence between them unless the body fits through an opening there (a gate gap, or a hole it squeezes
//! through) or can climb over the fence (a walkable top it can mount and drop from). Roofs are then reached
//! from the ground by a wall it can climb, a drainpipe it can climb, a tree whose canopy it can leap from, or
//! a jump from a roof already reached.
//!
//! This is a planning-grade approximation, not the movement itself: an opening counts for a crossing within
//! half a cell of it. [`coverage`] answers the mapgen question "can some individual of this roster get to every
//! garden and every house?".

use crate::judge::{judge, Grip, LinkKind};
use crate::traits::Traits;
use crate::world::{point_in_polygon, World3D};
use sim::map::{pitched_roof, AreaKind, BuildingKind, FenceMaterial, MapData, OpeningKind, Vec2};
use std::collections::VecDeque;

/// Grid cell of the ground flood, metres.
pub const CELL_M: f32 = 0.5;
/// A crossing this close to an opening (along the fence) counts as through it: half a cell.
const OPENING_SLACK_M: f32 = CELL_M / 2.0;
/// How far from a pipe's foot a reached ground cell may be.
const PIPE_FOOT_M: f32 = 0.8;
/// A ground cell this close to a building's wall counts as reaching it.
const WALL_REACH_M: f32 = 1.0;

fn cross(a: Vec2, b: Vec2) -> f32 {
    a.x * b.y - a.y * b.x
}

/// Where segment p->p2 crosses segment a->b: metres from `a` along it.
fn hit(p: Vec2, p2: Vec2, a: Vec2, b: Vec2) -> Option<f32> {
    let (d1, d2) = (Vec2::new(p2.x - p.x, p2.y - p.y), Vec2::new(b.x - a.x, b.y - a.y));
    let denom = cross(d1, d2);
    if denom.abs() < 1e-9 {
        return None;
    }
    let ap = Vec2::new(a.x - p.x, a.y - p.y);
    let (t, u) = (cross(ap, d2) / denom, cross(ap, d1) / denom);
    ((0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u)).then(|| u * d2.x.hypot(d2.y))
}

/// The map as the flood sees it: free cells and the fence crossings on each cell edge. Built once per map,
/// shared by every individual.
pub struct Grid<'a> {
    world: &'a World3D,
    w: usize,
    h: usize,
    free: Vec<bool>,
    /// (edge key, fence, metres along that fence), sorted by key. Edge `2*(y*w+x)` joins cell (x,y) to (x+1,y);
    /// `2*(y*w+x)+1` joins it to (x,y+1).
    cuts: Vec<(u32, u32, f32)>,
}

impl<'a> Grid<'a> {
    pub fn build(world: &'a World3D) -> Grid<'a> {
        let map = world.map();
        let (w, h) = ((map.width / CELL_M).floor() as usize, (map.height / CELL_M).floor() as usize);
        let mut g = Grid { world, w, h, free: vec![false; w * h], cuts: Vec::new() };
        for y in 0..h {
            for x in 0..w {
                g.free[y * w + x] = !map.is_blocked(g.centre(x, y));
            }
        }
        for (fi, f) in map.fences.iter().enumerate() {
            let mut s_start = 0.0;
            for pair in f.points.windows(2) {
                let (a, b) = (pair[0], pair[1]);
                let len = (b.x - a.x).hypot(b.y - a.y);
                if len > 1e-3 {
                    let cell = |v: f32, n: usize, d: i64| (((v / CELL_M).floor() as i64 + d).clamp(0, n as i64 - 1)) as usize;
                    for y in cell(a.y.min(b.y), h, -1)..=cell(a.y.max(b.y), h, 1) {
                        for x in cell(a.x.min(b.x), w, -1)..=cell(a.x.max(b.x), w, 1) {
                            let c = g.centre(x, y);
                            for (dir, dx, dy) in [(0usize, 1usize, 0usize), (1, 0, 1)] {
                                if x + dx < w && y + dy < h {
                                    if let Some(s) = hit(c, g.centre(x + dx, y + dy), a, b) {
                                        g.cuts.push((((y * w + x) * 2 + dir) as u32, fi as u32, s_start + s));
                                    }
                                }
                            }
                        }
                    }
                }
                s_start += len;
            }
        }
        g.cuts.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.total_cmp(&b.2)));
        g
    }

    fn centre(&self, x: usize, y: usize) -> Vec2 {
        Vec2::new((x as f32 + 0.5) * CELL_M, (y as f32 + 0.5) * CELL_M)
    }

    fn cell_of(&self, p: Vec2) -> Option<(usize, usize)> {
        let (x, y) = ((p.x / CELL_M).floor(), (p.y / CELL_M).floor());
        (x >= 0.0 && y >= 0.0 && (x as usize) < self.w && (y as usize) < self.h).then(|| (x as usize, y as usize))
    }

    fn cuts_on(&self, key: u32) -> &[(u32, u32, f32)] {
        let lo = self.cuts.partition_point(|c| c.0 < key);
        let hi = self.cuts.partition_point(|c| c.0 <= key);
        &self.cuts[lo..hi]
    }

    /// The edge between two neighbouring cells.
    fn edge(&self, (x0, y0): (usize, usize), (x1, y1): (usize, usize)) -> u32 {
        let (x, y) = (x0.min(x1), y0.min(y1));
        ((y * self.w + x) * 2 + usize::from(y0 != y1)) as u32
    }
}

/// Fences a body can go over: a top it can stand on, a way up the side (or a hop), and a drop it can take.
fn climbable_fences(world: &World3D, t: &Traits) -> Vec<bool> {
    world
        .map()
        .fences
        .iter()
        .map(|f| {
            let grip = match f.material {
                FenceMaterial::Wood | FenceMaterial::Metal => Grip::Rails,
                FenceMaterial::ChainLink | FenceMaterial::Hedge => Grip::Mesh,
                FenceMaterial::Brick | FenceMaterial::Stone => Grip::Rough,
            };
            let up = judge(t, &LinkKind::Climb { grip }).allowed() || t.hop_up_m() >= f.height - 0.25;
            up && world.top_ok(t, f) && judge(t, &LinkKind::Drop { dz: f.height }).allowed()
        })
        .collect()
}

/// The ground one body reaches.
pub struct GroundReach<'a> {
    grid: &'a Grid<'a>,
    seen: Vec<bool>,
}

impl GroundReach<'_> {
    /// Flood from `start`. Empty if `start` is not on free ground.
    pub fn flood<'g>(grid: &'g Grid<'g>, t: &Traits, start: Vec2) -> GroundReach<'g> {
        let mut seen = vec![false; grid.w * grid.h];
        let over = climbable_fences(grid.world, t);
        let map = grid.world.map();
        let through: Vec<bool> = map.fences.iter().map(|f| grid.world.see_through_fits(t, f)).collect();
        let passes = |key: u32| {
            grid.cuts_on(key).iter().all(|&(_, fi, s)| {
                over[fi as usize]
                    || through[fi as usize]
                    || map.openings.iter().any(|o| {
                        o.fence == fi
                            && o.s0 - OPENING_SLACK_M <= s
                            && s <= o.s1 + OPENING_SLACK_M
                            && (o.kind == OpeningKind::Gap || grid.world.opening_passable(t, o))
                    })
            })
        };
        // The start's own cell, or the nearest free one within a cell of it (the point is free; its cell centre may not be).
        let near_start = grid.cell_of(start).and_then(|(cx, cy)| {
            let mut cells: Vec<(usize, usize)> = Vec::new();
            for y in cy.saturating_sub(1)..=(cy + 1).min(grid.h - 1) {
                for x in cx.saturating_sub(1)..=(cx + 1).min(grid.w - 1) {
                    if grid.free[y * grid.w + x] {
                        cells.push((x, y));
                    }
                }
            }
            let d = |c: &(usize, usize)| {
                let p = grid.centre(c.0, c.1);
                (p.x - start.x).hypot(p.y - start.y)
            };
            cells.into_iter().min_by(|a, b| d(a).total_cmp(&d(b)))
        });
        let Some(s) = near_start else {
            return GroundReach { grid, seen };
        };
        let mut queue = VecDeque::from([s]);
        seen[s.1 * grid.w + s.0] = true;
        while let Some((x, y)) = queue.pop_front() {
            for (dx, dy) in [(1i64, 0i64), (-1, 0), (0, 1), (0, -1)] {
                let (nx, ny) = (x as i64 + dx, y as i64 + dy);
                if nx < 0 || ny < 0 || nx >= grid.w as i64 || ny >= grid.h as i64 {
                    continue;
                }
                let (nx, ny) = (nx as usize, ny as usize);
                let i = ny * grid.w + nx;
                if seen[i] || !grid.free[i] {
                    continue;
                }
                let key = grid.edge((x, y), (nx, ny));
                if grid.cuts_on(key).is_empty() || passes(key) {
                    seen[i] = true;
                    queue.push_back((nx, ny));
                }
            }
        }
        GroundReach { grid, seen }
    }

    /// Whether a reached cell lies within `r` of `p`.
    pub fn near(&self, p: Vec2, r: f32) -> bool {
        let g = self.grid;
        let (x0, x1) = ((((p.x - r) / CELL_M).floor().max(0.0)) as usize, (((p.x + r) / CELL_M).floor().max(0.0)) as usize);
        let (y0, y1) = ((((p.y - r) / CELL_M).floor().max(0.0)) as usize, (((p.y + r) / CELL_M).floor().max(0.0)) as usize);
        (y0..=y1.min(g.h.saturating_sub(1))).any(|y| {
            (x0..=x1.min(g.w.saturating_sub(1))).any(|x| {
                let c = g.centre(x, y);
                self.seen[y * g.w + x] && (c.x - p.x).hypot(c.y - p.y) <= r
            })
        })
    }

    /// Whether any reached cell centre lies inside the polygon.
    pub fn touches_polygon(&self, poly: &[Vec2]) -> bool {
        let g = self.grid;
        let (lo, hi) = sim::map::bbox(poly);
        let (x0, y0) = ((lo.x / CELL_M).floor().max(0.0) as usize, (lo.y / CELL_M).floor().max(0.0) as usize);
        let (x1, y1) = (((hi.x / CELL_M).floor().max(0.0) as usize).min(g.w.saturating_sub(1)), ((hi.y / CELL_M).floor().max(0.0) as usize).min(g.h.saturating_sub(1)));
        (y0..=y1).any(|y| (x0..=x1).any(|x| self.seen[y * g.w + x] && point_in_polygon(g.centre(x, y), poly)))
    }

    pub fn count(&self) -> usize {
        self.seen.iter().filter(|&&s| s).count()
    }

    /// The flood as a picture: `(columns, rows, cells)`, cell `y * columns + x` covering the [`CELL_M`] square whose
    /// south-west corner is `(x, y) * CELL_M`. `Some(true)` = reached, `Some(false)` = free ground not reached,
    /// `None` = not ground (building, lake).
    pub fn cells(&self) -> (usize, usize, Vec<Option<bool>>) {
        let g = self.grid;
        (g.w, g.h, (0..g.w * g.h).map(|i| g.free[i].then_some(self.seen[i])).collect())
    }
}

/// Roofs a body reaches from the ground it reaches. One flag per building.
pub fn reachable_roofs(world: &World3D, t: &Traits, ground: &GroundReach) -> Vec<bool> {
    let map = world.map();
    let n = map.buildings.len();
    let walkable = |bi: usize| judge(t, &LinkKind::Roof { pitch_deg: world.roof_pitch_deg(bi as u32) }).allowed();
    let mut on = vec![false; n];
    for (bi, b) in map.buildings.iter().enumerate() {
        let grip = if b.wall.is_rough() { Grip::Rough } else { Grip::Smooth };
        let wall = judge(t, &LinkKind::Climb { grip }).allowed() && ground.near_polygon_edge(&b.footprint, WALL_REACH_M);
        on[bi] = walkable(bi) && wall;
    }
    for d in &map.drainpipes {
        let bi = d.building as usize;
        let link = LinkKind::Climb { grip: Grip::Pipe { diameter_cm: d.diameter_cm, load_kg: d.load_kg() } };
        if walkable(bi) && judge(t, &link).allowed() && ground.near(d.pos, PIPE_FOOT_M) {
            on[bi] = true;
        }
    }
    let trunk = judge(t, &LinkKind::Climb { grip: Grip::Trunk }).allowed();
    for tree in world.trees().iter().filter(|tr| trunk && ground.near(tr.pos, tr.trunk_radius_m + PIPE_FOOT_M)) {
        for (bi, b) in map.buildings.iter().enumerate() {
            let (_, d) = sim::map::nearest_on_boundary(&b.footprint, tree.pos);
            let eave = pitched_roof(b).map_or(b.height, |r| r.eave);
            let link = LinkKind::Jump { gap_m: (d - tree.crown_radius_m).max(0.0), dz: eave - tree.canopy_z(), run_up: false };
            if walkable(bi) && judge(t, &link).allowed() {
                on[bi] = true;
            }
        }
    }
    // Roof runs: jump on from a roof already reached, to a fixpoint.
    let mut changed = true;
    while changed {
        changed = false;
        for l in &map.roof_links {
            for (from, to, dz) in [(l.a, l.b, l.dz), (l.b, l.a, -l.dz)] {
                if on[from as usize] && !on[to as usize] && walkable(to as usize) && judge(t, &LinkKind::Jump { gap_m: l.gap_m, dz, run_up: true }).allowed() {
                    on[to as usize] = true;
                    changed = true;
                }
            }
        }
    }
    on
}

impl GroundReach<'_> {
    /// Whether a reached cell lies within `r` of the polygon's boundary.
    pub fn near_polygon_edge(&self, poly: &[Vec2], r: f32) -> bool {
        let g = self.grid;
        let (lo, hi) = sim::map::bbox(poly);
        let (x0, y0) = (((lo.x - r) / CELL_M).floor().max(0.0) as usize, ((lo.y - r) / CELL_M).floor().max(0.0) as usize);
        let (x1, y1) = ((((hi.x + r) / CELL_M).floor().max(0.0) as usize).min(g.w.saturating_sub(1)), (((hi.y + r) / CELL_M).floor().max(0.0) as usize).min(g.h.saturating_sub(1)));
        (y0..=y1).any(|y| {
            (x0..=x1).any(|x| self.seen[y * g.w + x] && sim::map::nearest_on_boundary(poly, g.centre(x, y)).1 <= r)
        })
    }
}

/// How the fences of a map treat one body: of the fence runs (straight pieces at least 2 m long), how many it can
/// get through (an opening it fits, or the mesh or railings themselves) and how many more it can only climb over.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FenceUse {
    pub runs: usize,
    pub through: usize,
    /// Through a full-height gap (gate) only.
    pub gates: usize,
    pub over_only: usize,
}

impl FenceUse {
    pub fn through_share(&self) -> f32 {
        self.through as f32 / self.runs.max(1) as f32
    }
}

pub fn fence_use(world: &World3D, t: &Traits) -> FenceUse {
    let map = world.map();
    let over = climbable_fences(world, t);
    let mut u = FenceUse::default();
    for (fi, f) in map.fences.iter().enumerate() {
        let mut s = 0.0;
        for w in f.points.windows(2) {
            let len = (w[1].x - w[0].x).hypot(w[1].y - w[0].y);
            if len >= 2.0 {
                u.runs += 1;
                let mut gate = false;
                let fits = world.see_through_fits(t, f)
                    || map.openings.iter().any(|o| {
                        let on = o.fence as usize == fi && o.s1 > s && o.s0 < s + len;
                        let ok = on && (o.kind == OpeningKind::Gap || world.opening_passable(t, o));
                        gate |= ok && o.kind == OpeningKind::Gap;
                        ok
                    });
                if fits {
                    u.through += 1;
                    u.gates += gate as usize;
                } else if over[fi] {
                    u.over_only += 1;
                }
            }
            s += len;
        }
    }
    u
}

/// Who gets to what, over a roster.
#[derive(Clone, Debug, PartialEq)]
pub struct Coverage {
    /// For each yard (`map.areas` index, in order): the first roster index that reaches it.
    pub gardens: Vec<(usize, Option<usize>)>,
    /// For each house (`map.buildings` index of a House, Terrace or Apartments building): the first roster index that reaches its wall or roof.
    pub houses: Vec<(usize, Option<usize>)>,
    /// Per roster index: ground cells, gardens, houses reached.
    pub per_individual: Vec<(usize, usize, usize)>,
}

impl Coverage {
    pub fn unreached_gardens(&self) -> Vec<usize> {
        self.gardens.iter().filter(|g| g.1.is_none()).map(|g| g.0).collect()
    }
    pub fn unreached_houses(&self) -> Vec<usize> {
        self.houses.iter().filter(|h| h.1.is_none()).map(|h| h.0).collect()
    }
}

/// Which roster individual first gets to each garden and house of `map`, starting from its spawn.
pub fn coverage(map: &MapData, roster: &[Traits]) -> Coverage {
    let world = World3D::build(map);
    let grid = Grid::build(&world);
    let yards: Vec<usize> = (0..map.areas.len()).filter(|&i| map.areas[i].kind == AreaKind::Yard).collect();
    let houses: Vec<usize> = (0..map.buildings.len())
        .filter(|&i| matches!(map.buildings[i].kind, BuildingKind::House | BuildingKind::Terrace | BuildingKind::Apartments))
        .collect();
    let mut cov = Coverage {
        gardens: yards.iter().map(|&y| (y, None)).collect(),
        houses: houses.iter().map(|&b| (b, None)).collect(),
        per_individual: Vec::new(),
    };
    for (ri, t) in roster.iter().enumerate() {
        let ground = GroundReach::flood(&grid, t, map.spawn);
        let roofs = reachable_roofs(&world, t, &ground);
        let (mut gs, mut hs) = (0, 0);
        for g in cov.gardens.iter_mut() {
            if ground.touches_polygon(&map.areas[g.0].polygon) {
                gs += 1;
                g.1.get_or_insert(ri);
            }
        }
        for h in cov.houses.iter_mut() {
            if roofs[h.0] || ground.near_polygon_edge(&map.buildings[h.0].footprint, WALL_REACH_M) {
                hs += 1;
                h.1.get_or_insert(ri);
            }
        }
        cov.per_individual.push((ground.count(), gs, hs));
    }
    cov
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::traits::tests::traits_of;
    use crate::traits::roster;
    use sim::map::{Area, Fence, Opening};

    /// An empty 40 m map with a 10 m square garden (a yard area) fenced all round.
    fn walled_garden(material: FenceMaterial) -> MapData {
        let mut m = sim::map::test_map();
        m.buildings.clear();
        m.roads.clear();
        m.paths.clear();
        m.alleys.clear();
        m.areas.clear();
        m.fences.clear();
        m.props.clear();
        (m.width, m.height, m.spawn) = (40.0, 40.0, Vec2::new(5.0, 5.0));
        let sq: Vec<Vec2> = [(15.0, 15.0), (25.0, 15.0), (25.0, 25.0), (15.0, 25.0), (15.0, 15.0)].iter().map(|&(x, y)| Vec2::new(x, y)).collect();
        m.areas.push(Area { kind: AreaKind::Yard, polygon: sq[..4].to_vec() });
        m.fences.push(Fence::of(sq, 1.8, material));
        m
    }

    fn who_gets_in(m: &MapData) -> Vec<&'static str> {
        let names = ["Biscuit", "Pip", "Ember", "Moss", "Tuck"];
        assert!(roster().len() >= names.len());
        let traits: Vec<Traits> = roster().iter().map(|i| traits_of(&i.name)).collect();
        let cov = coverage(m, &traits);
        names.iter().enumerate().filter(|&(i, _)| cov.per_individual[i].1 == 1).map(|(_, n)| *n).collect()
    }

    #[test]
    fn a_closed_garden_lets_in_only_what_can_climb_over() {
        // Board fence, 9 cm cap: all five can climb the boards and stand on the cap (the fox's 68 cm needs 5.4 cm).
        let m = walled_garden(FenceMaterial::Wood);
        assert_eq!(who_gets_in(&m).len(), 5);
        // A 3 cm cap is too narrow for the raccoon, fox and opossum; the squirrel and the rat still stand on it.
        let mut thin = walled_garden(FenceMaterial::Wood);
        thin.fences[0].top_width_cm = 3.0;
        assert_eq!(who_gets_in(&thin), ["Pip", "Tuck"]);
        // Chain-link has no top to stand on: nobody goes over it. Its 5 cm mesh lets the squirrel and the rat through it.
        assert_eq!(who_gets_in(&walled_garden(FenceMaterial::ChainLink)), ["Pip", "Tuck"]);
        let mut solid = walled_garden(FenceMaterial::ChainLink);
        solid.fences[0].see_through_cm = 0.0;
        assert!(who_gets_in(&solid).is_empty());
    }

    #[test]
    fn openings_let_in_exactly_the_bodies_that_fit() {
        let mut m = walled_garden(FenceMaterial::ChainLink);
        // A 12 x 20 cm hole at ground level, 3 m along the first side: the course's hole.
        m.openings.push(Opening { fence: 0, s0: 3.0, s1: 3.12, bottom_cm: 0.0, top_cm: 20.0, kind: OpeningKind::Hole });
        assert_eq!(who_gets_in(&m), ["Pip", "Moss", "Tuck"], "Biscuit (13.3 cm) and Ember (13.8 cm) do not fit");
        // A gate gap lets everyone in.
        m.openings[0] = Opening { fence: 0, s0: 3.0, s1: 3.9, bottom_cm: 0.0, top_cm: 180.0, kind: OpeningKind::Gap };
        assert_eq!(who_gets_in(&m).len(), 5);
    }
}
