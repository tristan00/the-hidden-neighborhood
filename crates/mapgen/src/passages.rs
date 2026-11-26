//! Reachability of the generated world, and the passages that keep it connected.
//!
//! Perimeter-block courtyards and canal islands are ringed by buildings and water, so everything inside
//! (bins, trees, gardens, doors) is decoration for an animal starting in the open. [`open_passages`] finds
//! every walled-off patch of ground that matters and cuts a believable way in: a gate or archway through
//! the building ring (a 2.6 m gap through the footprint, with a footpath laid through it) or a footbridge
//! over a canal. [`unreachable_food`] measures what is left; `tests/passages.rs` bounds it.
//!
//! Everything is deterministic: a fixed grid scan order, no random numbers, no hash maps.

use sim::map::{Area, AreaKind, Building, BuildingKind, MapData, PropKind, Vec2, Way};
use std::collections::VecDeque;

/// Half the width of a cut passage in metres (so 2.6 m gates and archways).
const HALF_WIDTH: f32 = 1.3;
/// A passage is never longer than this many metres of wall or water.
const MAX_CUT_M: i32 = 30;
/// Patches smaller than this many square metres with nothing useful in them are left alone.
const MIN_PATCH_M2: u32 = 20;
/// Rounds of cutting before giving up (each round joins every pocket that has a way out).
const MAX_ROUNDS: usize = 120;
/// Pieces of a cut building or canal smaller than this are dropped rather than left as slivers of wall that
/// walkers could not slide along.
const MIN_PIECE_M2: f32 = 4.0;
/// Reach in metres from which a food source can be used (0.8 of `sources.reach_m`).
const REACH_M: f32 = 2.0;
/// How far a corridor overruns each end, so it opens fully onto the ground at both ends.
const OVERRUN_M: f32 = 0.6;

/// Connected stretches of walkable ground on a 1 m grid (4-neighbour; a thin wall between two free cell
/// centres does not count as a way through). Label 0 is blocked ground.
pub struct Patches {
    w: i32,
    h: i32,
    label: Vec<u32>,
    sizes: Vec<u32>,
    /// Cells inside a small home (`small_home`): a corridor never goes through them.
    keep: Vec<bool>,
}

/// A home too small to cut a corridor through: it would leave only slivers, and the home (and its household) would
/// be gone.
pub fn small_home(b: &Building) -> bool {
    matches!(b.kind, BuildingKind::House | BuildingKind::Terrace) && area(&b.footprint.iter().map(|v| (v.x, v.y)).collect::<Vec<_>>()) < 60.0
}

fn edge_free(map: &MapData, a: Vec2, b: Vec2) -> bool {
    [0.25f32, 0.5, 0.75].iter().all(|t| !map.is_blocked(Vec2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t)))
}

impl Patches {
    /// Label the ground of `map`; `map.build_index()` should have been called.
    pub fn build(map: &MapData) -> Patches {
        let (w, h) = (map.width.ceil() as i32, map.height.ceil() as i32);
        let mut label = vec![0u32; (w.max(0) * h.max(0)) as usize];
        let mut sizes = vec![0u32];
        let c = |x: i32, y: i32| Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
        let mut stack = Vec::new();
        for sy in 0..h {
            for sx in 0..w {
                if label[(sy * w + sx) as usize] != 0 || map.is_blocked(c(sx, sy)) {
                    continue;
                }
                let id = sizes.len() as u32;
                let mut n = 0;
                label[(sy * w + sx) as usize] = id;
                stack.push((sx, sy));
                while let Some((x, y)) = stack.pop() {
                    n += 1;
                    for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                        let (nx, ny) = (x + dx, y + dy);
                        if nx < 0
                            || ny < 0
                            || nx >= w
                            || ny >= h
                            || label[(ny * w + nx) as usize] != 0
                            || map.is_blocked(c(nx, ny))
                            || !edge_free(map, c(x, y), c(nx, ny))
                        {
                            continue;
                        }
                        label[(ny * w + nx) as usize] = id;
                        stack.push((nx, ny));
                    }
                }
                sizes.push(n);
            }
        }
        {
            let mut keep = vec![false; label.len()];
            for b in map.buildings.iter().filter(|b| small_home(b)) {
                let (lo, hi) = sim::map::bbox(&b.footprint);
                for y in (lo.y.floor() as i32).max(0)..=(hi.y.floor() as i32).min(h - 1) {
                    for x in (lo.x.floor() as i32).max(0)..=(hi.x.floor() as i32).min(w - 1) {
                        if sim::map::point_in_polygon(c(x, y), &b.footprint) {
                            keep[(y * w + x) as usize] = true;
                        }
                    }
                }
            }
            Patches { w, h, label, sizes, keep }
        }
    }

    /// Patch label at a cell (0 = blocked or off the map).
    pub fn cell(&self, x: i32, y: i32) -> u32 {
        if x < 0 || y < 0 || x >= self.w || y >= self.h {
            0
        } else {
            self.label[(y * self.w + x) as usize]
        }
    }

    /// Label of the largest patch (ties: the first found); 0 when the map has no free ground.
    pub fn largest(&self) -> u32 {
        (1..self.sizes.len()).max_by_key(|&i| (self.sizes[i], std::cmp::Reverse(i))).unwrap_or(0) as u32
    }

    /// Whether some cell of patch `label` has its centre within `r` metres of `p`.
    pub fn touches(&self, p: Vec2, r: f32, label: u32) -> bool {
        for y in (p.y - r).floor() as i32..=(p.y + r).ceil() as i32 {
            for x in (p.x - r).floor() as i32..=(p.x + r).ceil() as i32 {
                let (dx, dy) = (x as f32 + 0.5 - p.x, y as f32 + 0.5 - p.y);
                if dx * dx + dy * dy <= r * r && self.cell(x, y) == label {
                    return true;
                }
            }
        }
        false
    }
}

/// Position and size of everything an animal can eat from in the map itself (props and yard gardens).
/// Pet bowls come from households at run time and are not counted here.
pub fn food_sources(map: &MapData) -> Vec<(Vec2, f32)> {
    let mut v: Vec<(Vec2, f32)> = map
        .props
        .iter()
        .filter_map(|p| match p.kind {
            PropKind::Bin | PropKind::Bench => Some((p.pos, 0.5)),
            PropKind::Dumpster | PropKind::Tree => Some((p.pos, 1.0)),
            _ => None,
        })
        .collect();
    for a in map.areas.iter().filter(|a| a.kind == AreaKind::Yard && !a.polygon.is_empty()) {
        let n = a.polygon.len() as f32;
        let c = Vec2::new(a.polygon.iter().map(|q| q.x).sum::<f32>() / n, a.polygon.iter().map(|q| q.y).sum::<f32>() / n);
        let half = a.polygon.iter().map(|q| ((q.x - c.x).powi(2) + (q.y - c.y).powi(2)).sqrt()).fold(0.0_f32, f32::max);
        v.push((c, (half * 0.6).clamp(3.0, 8.0)));
    }
    v
}

type P = (f32, f32);

/// Keep the part of `poly` where `f(p) >= 0` (Sutherland-Hodgman against one half-plane).
fn clip(poly: &[P], f: &dyn Fn(P) -> f32) -> Vec<P> {
    let mut out = Vec::new();
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
        let (fa, fb) = (f(a), f(b));
        if fa >= 0.0 {
            out.push(a);
        }
        if (fa >= 0.0) != (fb >= 0.0) {
            let t = fa / (fa - fb);
            out.push((a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t));
        }
    }
    out
}

fn area(p: &[P]) -> f32 {
    if p.len() < 3 {
        return 0.0;
    }
    (0..p.len()).map(|i| p[i].0 * p[(i + 1) % p.len()].1 - p[(i + 1) % p.len()].0 * p[i].1).sum::<f32>().abs() / 2.0
}

fn to_vec(p: Vec<P>) -> Vec<Vec2> {
    p.into_iter().map(|(x, y)| Vec2::new(x, y)).collect()
}

/// The pieces of `poly` left after removing the corridor from `a` to `b` (`HALF_WIDTH` either side,
/// `OVERRUN_M` of overrun at both ends), biggest first; `None` when the corridor does not touch it.
/// Every piece is convex: a concave outline is cut up as triangles first, so no piece is a self-touching
/// sliver. `Some(vec![])` when the outline could not be cut up at all (the caller removes the building).
fn carve(poly: &[Vec2], a: Vec2, b: Vec2) -> Option<Vec<Vec<Vec2>>> {
    let len = ((b.x - a.x).powi(2) + (b.y - a.y).powi(2)).sqrt().max(1e-3);
    let (dx, dy) = ((b.x - a.x) / len, (b.y - a.y) / len);
    // Along-corridor coordinate t and sideways coordinate s of a point.
    let t = move |p: P| (p.0 - a.x) * dx + (p.1 - a.y) * dy;
    let s = move |p: P| -(p.0 - a.x) * dy + (p.1 - a.y) * dx;
    let pts: Vec<P> = poly.iter().map(|v| (v.x, v.y)).collect();
    let (lo, hi) = (-OVERRUN_M, len + OVERRUN_M);
    let touches = |q: &[P]| {
        let band = clip(&clip(q, &|p| s(p) + HALF_WIDTH), &|p| HALF_WIDTH - s(p));
        area(&clip(&clip(&band, &|p| t(p) - lo), &|p| hi - t(p))) >= 0.05
    };
    // Cheap rejection on the whole outline: a polygon the corridor misses at all is left alone.
    // Clipping against a half-plane is exact for a concave outline too, so the outline is cut whole: cutting each
    // triangle of it separately turned one block into dozens of triangle-shaped buildings, each with its own roof.
    if !touches(&pts) {
        return None;
    }
    let whole = Some(vec![pts.clone()]);
    let mut pieces: Vec<Vec<P>> = Vec::new();
    for q in whole.unwrap() {
        let band = clip(&clip(&q, &|p| s(p) + HALF_WIDTH), &|p| HALF_WIDTH - s(p));
        pieces.push(clip(&q, &|p| -HALF_WIDTH - s(p)));
        pieces.push(clip(&q, &|p| s(p) - HALF_WIDTH));
        pieces.push(clip(&band, &|p| lo - t(p)));
        pieces.push(clip(&band, &|p| t(p) - hi));
    }
    pieces.retain(|p| area(p) >= MIN_PIECE_M2);
    pieces.sort_by(|p, q| area(q).total_cmp(&area(p)));
    Some(pieces.into_iter().map(to_vec).collect())
}

/// Cut a corridor from `a` to `b` through the buildings and water it meets. Returns (gates, bridges).
fn cut(map: &mut MapData, a: Vec2, b: Vec2) -> (usize, usize) {
    let (mut gates, mut bridges) = (0, 0);
    let mut extra: Vec<Building> = Vec::new();
    let mut gone: Vec<usize> = Vec::new();
    for (i, bd) in map.buildings.iter_mut().enumerate() {
        // A small home is never cut up (the search routes round it; this keeps a straight corridor from clipping it).
        if small_home(bd) {
            continue;
        }
        if let Some(pieces) = carve(&bd.footprint, a, b) {
            gates += 1;
            let mut it = pieces.into_iter();
            // The biggest piece keeps the building (and any household in it); the rest are outbuildings.
            match it.next() {
                Some(first) => bd.footprint = first,
                None => gone.push(i),
            }
            // The other pieces stay part of the same block: houses become terraces (no household of their own),
            // so a cut never adds people.
            let kind = if bd.kind == BuildingKind::House { BuildingKind::Terrace } else { bd.kind };
            let home = matches!(bd.kind, BuildingKind::House | BuildingKind::Terrace);
            for rest in it {
                // A sliver of a house left on the far side of a gate is not a home (Bordeaux: 4-23 m2 "terraces"):
                // the gate takes it.
                if home && area(&rest.iter().map(|v| (v.x, v.y)).collect::<Vec<_>>()) < 25.0 {
                    continue;
                }
                extra.push(Building { kind, footprint: rest, height: bd.height, wall: bd.wall, roof: bd.roof, storeys: bd.storeys });
            }
        }
    }
    for i in gone.into_iter().rev() {
        map.buildings.remove(i);
    }
    map.buildings.extend(extra);
    let mut extra_water: Vec<Area> = Vec::new();
    let mut gone: Vec<usize> = Vec::new();
    for (i, ar) in map.areas.iter_mut().enumerate().filter(|(_, a)| a.kind == AreaKind::Water) {
        if let Some(pieces) = carve(&ar.polygon, a, b) {
            bridges += 1;
            let mut it = pieces.into_iter();
            match it.next() {
                Some(first) => ar.polygon = first,
                None => gone.push(i),
            }
            for rest in it {
                extra_water.push(Area { kind: AreaKind::Water, polygon: rest });
            }
        }
    }
    for i in gone.into_iter().rev() {
        map.areas.remove(i);
    }
    map.areas.extend(extra_water);
    map.paths.push(Way::new(vec![a, b], HALF_WIDTH * 2.0));
    (gates, bridges)
}

/// Whether patch `label` is worth connecting: big enough to walk in, or food within reach.
/// Whether patch `label` joins patch `main` through free ground on a 0.25 m grid over the pocket's box (+ 4 m): a
/// gap narrower than the 1 m patch grid can see, but wide enough for an animal.
fn joins_fine(map: &MapData, patches: &Patches, label: u32, main: u32) -> bool {
    let (mut x0, mut y0, mut x1, mut y1) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
    for y in 0..patches.h {
        for x in 0..patches.w {
            if patches.cell(x, y) == label {
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x);
                y1 = y1.max(y);
            }
        }
    }
    if x0 > x1 || (x1 - x0) > 80 || (y1 - y0) > 80 {
        return false;
    }
    const STEP: f32 = 0.25;
    let (bx0, by0) = ((x0 - 4).max(0) as f32, (y0 - 4).max(0) as f32);
    let (bx1, by1) = (((x1 + 5).min(patches.w)) as f32, ((y1 + 5).min(patches.h)) as f32);
    let (w, h) = (((bx1 - bx0) / STEP) as i32, ((by1 - by0) / STEP) as i32);
    let at = |i: i32, j: i32| Vec2::new(bx0 + (i as f32 + 0.5) * STEP, by0 + (j as f32 + 0.5) * STEP);
    let mut seen = vec![false; (w * h).max(0) as usize];
    let mut stack: Vec<(i32, i32)> = Vec::new();
    for j in 0..h {
        for i in 0..w {
            let p = at(i, j);
            if patches.cell(p.x.floor() as i32, p.y.floor() as i32) == label && !map.is_blocked(p) {
                seen[(j * w + i) as usize] = true;
                stack.push((i, j));
            }
        }
    }
    while let Some((i, j)) = stack.pop() {
        for (di, dj) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let (ni, nj) = (i + di, j + dj);
            if ni < 0 || nj < 0 || ni >= w || nj >= h || seen[(nj * w + ni) as usize] {
                continue;
            }
            let p = at(ni, nj);
            if map.is_blocked(p) {
                continue;
            }
            if patches.cell(p.x.floor() as i32, p.y.floor() as i32) == main {
                return true;
            }
            seen[(nj * w + ni) as usize] = true;
            stack.push((ni, nj));
        }
    }
    false
}

fn matters(patches: &Patches, food: &[(Vec2, f32)], label: u32) -> bool {
    patches.sizes[label as usize] >= MIN_PATCH_M2 || food.iter().any(|(p, r)| patches.touches(*p, r + REACH_M, label))
}

/// Cut passages until every walled-off patch that matters joins the largest patch of open ground (or no
/// passage can be found). Run after the procedural fill and before the spawn is chosen.
pub fn open_passages(map: &mut MapData) {
    // A free cell of every pocket we could not join (cells stay valid: failed pockets are never cut).
    let mut failed: Vec<(i32, i32)> = Vec::new();
    // Pockets that join the open ground through a gap finer than the grid (see `joins_fine`).
    let mut open_fine: Vec<(i32, i32)> = Vec::new();
    for _ in 0..MAX_ROUNDS {
        map.build_index();
        let patches = Patches::build(map);
        let main = patches.largest();
        let food = food_sources(map);
        let mut first_cell = vec![None; patches.sizes.len()];
        for y in 0..patches.h {
            for x in 0..patches.w {
                let l = patches.cell(x, y) as usize;
                if l != 0 && first_cell[l].is_none() {
                    first_cell[l] = Some((x, y));
                }
            }
        }
        let mut cuts: Vec<(Vec2, Vec2)> = Vec::new();
        for l in 1..patches.sizes.len() as u32 {
            let Some(first) = first_cell[l as usize] else { continue };
            if l == main || !matters(&patches, &food, l) {
                continue;
            }
            if failed.contains(&first) {
                continue;
            }
            if open_fine.contains(&first) {
                continue;
            }
            // The 1 m grid closes gaps under about 1.5 m (a recessed entrance, a courtyard reached between a house
            // and its garage: Bern). An animal gets through: no gate is cut where the ground joins at 0.25 m.
            if joins_fine(map, &patches, l, main) {
                open_fine.push(first);
                continue;
            }
            match shortest_cut(&patches, l, main) {
                Some(c) => cuts.push(c),
                None => {
                    failed.push(first);
                }
            }
        }
        if cuts.is_empty() {
            break;
        }
        for (a, b) in cuts {
            cut(map, a, b);
        }
    }
    map.build_index();
}

/// Shortest run of blocked cells from patch `from` to any other patch, preferring `main`: returns the free
/// cell centre on each side. `None` when there is none within `MAX_CUT_M`.
fn shortest_cut(patches: &Patches, from: u32, main: u32) -> Option<(Vec2, Vec2)> {
    let starts: Vec<(i32, i32)> =
        (0..patches.h).flat_map(|y| (0..patches.w).map(move |x| (x, y))).filter(|&(x, y)| patches.cell(x, y) == from).collect();
    shortest_cut_from(patches, &starts, from, main)
}

/// As [`shortest_cut`] from any set of start cells; cells labelled `from` are not crossed again (pass
/// `u32::MAX` when the starts are blocked cells, e.g. of a building).
fn shortest_cut_from(patches: &Patches, starts: &[(i32, i32)], from: u32, main: u32) -> Option<(Vec2, Vec2)> {
    let (w, h) = (patches.w, patches.h);
    let idx = |x: i32, y: i32| (y * w + x) as usize;
    let centre = |c: (i32, i32)| Vec2::new(c.0 as f32 + 0.5, c.1 as f32 + 0.5);
    let mut seen = vec![false; (w * h) as usize];
    // (cell, blocked cells crossed so far, last free cell in `from`)
    let mut queue: VecDeque<((i32, i32), i32, (i32, i32))> = VecDeque::new();
    for &(x, y) in starts {
        seen[idx(x, y)] = true;
        queue.push_back(((x, y), 0, (x, y)));
    }
    let mut other: Option<((i32, i32), i32, (i32, i32))> = None;
    while let Some(((x, y), d, entry)) = queue.pop_front() {
        if d > MAX_CUT_M || other.is_some_and(|(_, od, _)| d > od) {
            break;
        }
        for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let (nx, ny) = (x + dx, y + dy);
            if nx < 0 || ny < 0 || nx >= w || ny >= h || seen[idx(nx, ny)] {
                continue;
            }
            let l = patches.cell(nx, ny);
            if l == from || patches.keep[idx(nx, ny)] {
                continue;
            }
            seen[idx(nx, ny)] = true;
            if l != 0 {
                // Free ground across `d` blocked cells (d == 0 is a thin wall sliver: also worth a gap).
                if l == main {
                    return Some((centre(entry), centre((nx, ny))));
                }
                if other.is_none() {
                    other = Some(((nx, ny), d, entry));
                }
                continue;
            }
            queue.push_back(((nx, ny), d + 1, if d == 0 { (x, y) } else { entry }));
        }
    }
    other.map(|(c, _, e)| (centre(e), centre(c)))
}

/// How close to a house's wall main-patch ground must be for the house to count as reachable, metres.
const WALL_REACH_M: f32 = 1.0;

fn is_house(b: &Building) -> bool {
    matches!(b.kind, BuildingKind::House | BuildingKind::Terrace | BuildingKind::Apartments)
}

/// Whether ground of patch `label` lies within [`WALL_REACH_M`] of the footprint's wall.
fn wall_touches(patches: &Patches, foot: &[Vec2], label: u32) -> bool {
    (0..foot.len()).any(|i| {
        let (a, b) = (foot[i], foot[(i + 1) % foot.len()]);
        let n = (((b.x - a.x).powi(2) + (b.y - a.y).powi(2)).sqrt() / 0.5).ceil().max(1.0) as usize;
        (0..=n).any(|k| {
            let t = k as f32 / n as f32;
            patches.touches(Vec2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t), WALL_REACH_M, label)
        })
    })
}

/// Cut a way in to every house (House, Terrace, Apartments) whose walls the open ground of the map does not
/// touch: buildings ringed by other buildings. Same corridor as a gate or archway. Returns how many houses
/// are still sealed (no corridor within `MAX_CUT_M`). Run after [`open_passages`].
pub fn open_houses(map: &mut MapData) -> usize {
    let mut sealed = 0;
    for _ in 0..MAX_ROUNDS {
        map.build_index();
        let patches = Patches::build(map);
        let main = patches.largest();
        let mut cuts: Vec<(Vec2, Vec2)> = Vec::new();
        sealed = 0;
        for b in map.buildings.iter().filter(|b| is_house(b)) {
            if wall_touches(&patches, &b.footprint, main) {
                continue;
            }
            // The building's own cells (by centre, plus the cells its corners and edges fall in).
            let mut starts: Vec<(i32, i32)> = Vec::new();
            let (lo, hi) = sim::map::bbox(&b.footprint);
            for y in lo.y.floor() as i32..=hi.y.floor() as i32 {
                for x in lo.x.floor() as i32..=hi.x.floor() as i32 {
                    let c = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                    if x >= 0 && y >= 0 && x < patches.w && y < patches.h && patches.cell(x, y) == 0 && sim::map::nearest_on_boundary(&b.footprint, c).1 <= 0.8 {
                        starts.push((x, y));
                    }
                }
            }
            match shortest_cut_from(&patches, &starts, u32::MAX, main) {
                Some(c) if !starts.is_empty() => {
                    // The way out reaches a pocket of ground that is not the open ground (too small for
                    // `open_passages` to have joined): join the pocket too, or the house stays sealed. A small home is
                    // never cut, so the pocket beside it is its way out.
                    let (bx, by) = (c.1.x.floor() as i32, c.1.y.floor() as i32);
                    let pocket = patches.cell(bx, by);
                    if pocket != 0 && pocket != main {
                        if let Some(c2) = shortest_cut(&patches, pocket, main) {
                            cuts.push(c2);
                        }
                    }
                    if !small_home(b) || pocket == main {
                        cuts.push(c);
                    }
                }
                _ => sealed += 1,
            }
        }
        if cuts.is_empty() {
            break;
        }
        for (a, b) in cuts {
            cut(map, a, b);
        }
    }
    map.build_index();
    sealed
}
