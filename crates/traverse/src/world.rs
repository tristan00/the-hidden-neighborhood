//! The traversal world: `MapData` plus the indexes the movement rules need. Every height an animal stands
//! on comes from `sim::map::surface_height` (ground, pavement, kerb, step, deck, fence top, roof). This module
//! adds only what that function does not cover: tree canopies, and the cuts that holes and gaps make in a fence.

use crate::judge::{judge, LinkKind, FENCE_TOP_RATIO, ROOF_SLIDE_DEG};
use crate::traits::Traits;
use sim::map::{self, Drainpipe, Fence, Interior, MapData, Opening, OpeningKind, Passage, PropKind, RoofLink, Spot, Vec2, FENCE_TOP_HALF_WIDTH, ROOF_THICK_M};
pub use sim::map::{bbox, derive_roof_links, nearest_on_boundary, MAX_ROOF_DZ_M, MAX_ROOF_GAP_M};

pub const CELL_M: f32 = 8.0;
/// Half-width of the strip a fence top occupies: the same number `surface_height` uses.
pub const BAND: f32 = FENCE_TOP_HALF_WIDTH;
/// Geometry tolerance: a point this close to a surface is on it.
pub const EPS: f32 = 1e-3;
/// Water stops a body below this height.
pub const WATER_TOP: f32 = 0.5;
/// Canopy: a walkable disc at this fraction of the tree's height.
pub const CANOPY_FRACTION: f32 = 0.6;
/// Used for a `Prop::Tree` that has no `Tree` record.
pub const DEFAULT_TREE: (f32, f32, f32, f32) = (9.0, 0.15, 3.15, 2.0);

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl Vec3 {
    pub fn new(x: f32, y: f32, z: f32) -> Vec3 {
        Vec3 { x, y, z }
    }
    pub fn xy(self) -> Vec2 {
        Vec2::new(self.x, self.y)
    }
    pub fn at(p: Vec2, z: f32) -> Vec3 {
        Vec3 { x: p.x, y: p.y, z }
    }
    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite() && self.z.is_finite()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TreeInfo {
    pub pos: Vec2,
    pub height_m: f32,
    pub trunk_radius_m: f32,
    pub crown_radius_m: f32,
    pub lowest_branch_m: f32,
}

impl TreeInfo {
    pub fn canopy_z(&self) -> f32 {
        CANOPY_FRACTION * self.height_m
    }
}

/// One straight piece of a fence, with its arc-length start.
#[derive(Clone, Copy, Debug)]
pub struct FenceSeg {
    pub fence: u32,
    pub a: Vec2,
    ux: f32,
    uy: f32,
    pub len: f32,
    pub s_start: f32,
}

impl FenceSeg {
    /// (distance along, signed distance to the left).
    pub fn local(&self, p: Vec2) -> (f32, f32) {
        let (dx, dy) = (p.x - self.a.x, p.y - self.a.y);
        (dx * self.ux + dy * self.uy, -dx * self.uy + dy * self.ux)
    }
    /// Unit vector pointing left of the direction of travel.
    pub fn normal(&self) -> Vec2 {
        Vec2::new(-self.uy, self.ux)
    }
    pub fn point_at(&self, s: f32) -> Vec2 {
        Vec2::new(self.a.x + self.ux * s, self.a.y + self.uy * s)
    }
}

#[derive(Clone, Copy, Debug)]
enum Item {
    Seg(u32),
    /// A parked car: index into `World3D::cars`.
    Car(u32),
    Tree(u32),
    Pipe(u32),
    Building(u32),
}

/// A fence top under a point: which fence and how far along it.
#[derive(Clone, Copy, Debug)]
pub struct BandHit {
    pub seg: FenceSeg,
    pub s: f32,
}

pub struct World3D {
    map: MapData,
    w: usize,
    h: usize,
    cells: Vec<Vec<Item>>,
    segs: Vec<FenceSeg>,
    trees: Vec<TreeInfo>,
    links: Vec<RoofLink>,
    openings_of: Vec<Vec<u32>>,
    /// Parked cars: (yard object index, height of the ground under the car).
    cars: Vec<(u32, f32)>,
}

pub fn point_in_polygon(p: Vec2, poly: &[Vec2]) -> bool {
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

fn dist(a: Vec2, b: Vec2) -> f32 {
    ((a.x - b.x).powi(2) + (a.y - b.y).powi(2)).sqrt()
}

fn grid_dim(extent: f32) -> usize {
    (extent / CELL_M).ceil().max(1.0) as usize + 1
}

fn cell_of(v: f32, n: usize) -> usize {
    ((v / CELL_M).floor().max(0.0) as usize).min(n - 1)
}

impl World3D {
    /// Build the world for a valid map. Takes a copy of the map (so it can index it) and does no I/O.
    pub fn build(map: &MapData) -> World3D {
        let mut map = map.clone();
        map.build_index();
        let (w, h) = (grid_dim(map.width), grid_dim(map.height));
        let mut cells: Vec<Vec<Item>> = vec![Vec::new(); w * h];
        let mut add = |item: Item, lo: Vec2, hi: Vec2, r: f32| {
            for cy in cell_of(lo.y - r, h)..=cell_of(hi.y + r, h) {
                for cx in cell_of(lo.x - r, w)..=cell_of(hi.x + r, w) {
                    cells[cy * w + cx].push(item);
                }
            }
        };
        let mut segs = Vec::new();
        for (fi, f) in map.fences.iter().enumerate() {
            let mut s_start = 0.0;
            for pair in f.points.windows(2) {
                let len = dist(pair[0], pair[1]);
                if len >= 1e-3 {
                    let seg = FenceSeg {
                        fence: fi as u32,
                        a: pair[0],
                        ux: (pair[1].x - pair[0].x) / len,
                        uy: (pair[1].y - pair[0].y) / len,
                        len,
                        s_start,
                    };
                    let (lo, hi) = bbox(pair);
                    add(Item::Seg(segs.len() as u32), lo, hi, 0.6);
                    segs.push(seg);
                }
                s_start += len;
            }
        }
        let mut trees = Vec::new();
        let mut has_record = vec![false; map.props.len()];
        for t in &map.trees {
            has_record[t.prop as usize] = true;
            trees.push(TreeInfo {
                pos: map.props[t.prop as usize].pos,
                height_m: t.height_m,
                trunk_radius_m: t.trunk_radius_m,
                crown_radius_m: t.crown_radius_m,
                lowest_branch_m: t.lowest_branch_m,
            });
        }
        for (i, p) in map.props.iter().enumerate() {
            if p.kind == PropKind::Tree && !has_record[i] {
                let (height_m, trunk_radius_m, crown_radius_m, lowest_branch_m) = DEFAULT_TREE;
                trees.push(TreeInfo { pos: p.pos, height_m, trunk_radius_m, crown_radius_m, lowest_branch_m });
            }
        }
        for (i, t) in trees.iter().enumerate() {
            add(Item::Tree(i as u32), t.pos, t.pos, t.crown_radius_m + 0.6);
        }
        for (i, d) in map.drainpipes.iter().enumerate() {
            add(Item::Pipe(i as u32), d.pos, d.pos, 0.6);
        }
        for (i, b) in map.buildings.iter().enumerate() {
            let (lo, hi) = bbox(&b.footprint);
            add(Item::Building(i as u32), lo, hi, 0.6);
        }
        // Cars: the ground under each is the lowest surface just outside its outline (road, drive or kerb side).
        let mut cars = Vec::new();
        for (i, y) in map.yard_objects.iter().enumerate().filter(|(_, y)| y.kind == sim::map::YardKind::Car) {
            let (lo, hi) = bbox(&y.outline);
            let c = Vec2::new((lo.x + hi.x) * 0.5, (lo.y + hi.y) * 0.5);
            let under = y
                .outline
                .iter()
                .map(|q| {
                    let (dx, dy) = (q.x - c.x, q.y - c.y);
                    let l = dx.hypot(dy).max(1e-3);
                    map::surface_height(&map, Vec2::new(q.x + dx / l * 0.4, q.y + dy / l * 0.4))
                })
                .fold(f32::INFINITY, f32::min);
            add(Item::Car(cars.len() as u32), lo, hi, 0.1);
            cars.push((i as u32, if under.is_finite() { under } else { 0.0 }));
        }
        let mut openings_of = vec![Vec::new(); map.fences.len()];
        for (i, o) in map.openings.iter().enumerate() {
            openings_of[o.fence as usize].push(i as u32);
        }
        let links = if map.roof_links.is_empty() { derive_roof_links(&map) } else { map.roof_links.clone() };
        World3D { map, w, h, cells, segs, trees, links, openings_of, cars }
    }

    pub fn map(&self) -> &MapData {
        &self.map
    }

    /// The ground under the parked car whose outline holds `p`, if one does.
    pub fn under_car_floor(&self, p: Vec2) -> Option<f32> {
        let (cx, cy) = (cell_of(p.x, self.w), cell_of(p.y, self.h));
        self.cells[cy * self.w + cx].iter().find_map(|it| match it {
            Item::Car(k) => {
                let (yi, under) = self.cars[*k as usize];
                point_in_polygon(p, &self.map.yard_objects[yi as usize].outline).then_some(under)
            }
            _ => None,
        })
    }

    /// Whether a body fits the gap under a parked car (a squeeze [`map::CAR_CLEARANCE_M`] high and a car wide).
    pub fn fits_under_car(&self, t: &Traits) -> bool {
        judge(t, &LinkKind::Squeeze { w_cm: 150.0, h_cm: map::CAR_CLEARANCE_M * 100.0 }).allowed()
    }
    pub fn links(&self) -> &[RoofLink] {
        &self.links
    }
    pub fn trees(&self) -> &[TreeInfo] {
        &self.trees
    }

    fn cell(&self, p: Vec2) -> &[Item] {
        &self.cells[cell_of(p.y, self.h) * self.w + cell_of(p.x, self.w)]
    }

    /// The shared surface-height function.
    pub fn surface_height(&self, p: Vec2) -> f32 {
        map::surface_height(&self.map, p)
    }

    /// Index of the building whose footprint holds `p`.
    pub fn building_at(&self, p: Vec2) -> Option<u32> {
        self.cell(p).iter().find_map(|it| match it {
            Item::Building(i) if point_in_polygon(p, &self.map.buildings[*i as usize].footprint) => Some(*i),
            _ => None,
        })
    }

    /// Buildings whose footprint, grown by 0.6 m (more than a roof's overhang reaches), may hold `p`: the
    /// candidates for anything drawn over or round a building, such as a roof's eaves.
    pub fn buildings_near(&self, p: Vec2) -> impl Iterator<Item = u32> + '_ {
        self.cell(p).iter().filter_map(|it| match it {
            Item::Building(i) => Some(*i),
            _ => None,
        })
    }

    /// Off the map, or in a lake.
    pub fn is_water_or_oob(&self, p: Vec2) -> bool {
        !self.map.in_bounds(p) || (self.map.is_blocked(p) && self.building_at(p).is_none())
    }

    /// Every fence top the point is on.
    pub fn bands_at(&self, p: Vec2) -> impl Iterator<Item = BandHit> + '_ {
        self.cell(p).iter().filter_map(move |it| {
            let Item::Seg(i) = it else { return None };
            let seg = self.segs[*i as usize];
            let (s, lat) = seg.local(p);
            (s >= 0.0 && s <= seg.len && lat.abs() <= BAND).then_some(BandHit { seg, s: seg.s_start + s })
        })
    }

    pub fn fence(&self, i: u32) -> &Fence {
        &self.map.fences[i as usize]
    }

    fn opening_in(&self, hit: &BandHit) -> Option<&Opening> {
        self.openings_of[hit.seg.fence as usize]
            .iter()
            .map(|&i| &self.map.openings[i as usize])
            .find(|o| o.s0 <= hit.s && hit.s <= o.s1)
    }

    /// The hole or gap in a fence at `p`, if the point is in one.
    pub fn opening_at(&self, p: Vec2) -> Option<&Opening> {
        self.bands_at(p).find_map(|h| self.opening_in(&h).map(|o| &*o))
    }

    pub fn pipes_near(&self, p: Vec2, r: f32) -> impl Iterator<Item = &Drainpipe> + '_ {
        self.cell(p).iter().filter_map(move |it| match it {
            Item::Pipe(i) if dist(self.map.drainpipes[*i as usize].pos, p) <= r => Some(&self.map.drainpipes[*i as usize]),
            _ => None,
        })
    }

    pub fn trees_near(&self, p: Vec2, r: f32) -> impl Iterator<Item = &TreeInfo> + '_ {
        self.cell(p).iter().filter_map(move |it| match it {
            Item::Tree(i) if dist(self.trees[*i as usize].pos, p) <= r + self.trees[*i as usize].trunk_radius_m => Some(&self.trees[*i as usize]),
            _ => None,
        })
    }

    /// Trees whose crown (the canopy disc) covers `p`.
    pub fn canopies_at(&self, p: Vec2) -> impl Iterator<Item = &TreeInfo> + '_ {
        self.cell(p).iter().filter_map(move |it| match it {
            Item::Tree(i) if dist(self.trees[*i as usize].pos, p) <= self.trees[*i as usize].crown_radius_m => Some(&self.trees[*i as usize]),
            _ => None,
        })
    }

    /// Buildings whose wall is within `r` of `p`: (index, nearest wall point).
    pub fn walls_near(&self, p: Vec2, r: f32) -> impl Iterator<Item = (u32, Vec2)> + '_ {
        self.cell(p).iter().filter_map(move |it| {
            let Item::Building(i) = it else { return None };
            let (q, d) = nearest_on_boundary(&self.map.buildings[*i as usize].footprint, p);
            (d <= r).then_some((*i, q))
        })
    }

    /// Fence sides within `r` of `p`: (fence, nearest point on its centreline).
    pub fn fences_near(&self, p: Vec2, r: f32) -> impl Iterator<Item = (u32, Vec2)> + '_ {
        self.cell(p).iter().filter_map(move |it| {
            let Item::Seg(i) = it else { return None };
            let seg = self.segs[*i as usize];
            let (s, lat) = seg.local(p);
            (lat.abs() <= r && s >= -r && s <= seg.len + r).then(|| (seg.fence, seg.point_at(s.clamp(0.0, seg.len))))
        })
    }

    /// Pitch of the building's roof in degrees (0 for a flat one).
    pub fn roof_pitch_deg(&self, b: u32) -> f32 {
        match map::pitched_roof(&self.map.buildings[b as usize]) {
            None => 0.0,
            Some(r) => {
                let half = dist(r.corners[0], r.corners[3]) * 0.5;
                ((r.ridge - r.eave) / half.max(1e-3)).atan().to_degrees()
            }
        }
    }

    /// The interior of building `bi`, if it has one.
    pub fn interior(&self, bi: u32) -> Option<&Interior> {
        self.map.interior_of(bi as usize)
    }

    /// Whether a body at height `z` over `p` in building `bi` is inside it (below the roof's underside, or in a
    /// passage through the roof) rather than on the roof.
    pub fn below_roof(&self, bi: u32, p: Vec2, z: f32) -> bool {
        z < map::roof_height(&self.map.buildings[bi as usize], p) - EPS
    }

    /// Whether the body fits passage `ps`.
    pub fn passage_fits(&self, t: &Traits, ps: &Passage) -> bool {
        judge(t, &LinkKind::Squeeze { w_cm: ps.gap_w_cm, h_cm: ps.gap_h_cm }).allowed()
    }

    /// Where a body of traits `t` at height `z` is inside building `bi` at `p`: in a level's room space, in a
    /// passage it fits, or nowhere (solid).
    pub fn spot_in(&self, t: &Traits, bi: u32, p: Vec2, z: f32) -> Spot {
        let Some(it) = self.interior(bi) else { return Spot::Solid };
        let b = &self.map.buildings[bi as usize];
        let reach = t.step_up_m().max(0.05);
        let mut floors = Vec::new();
        it.floors_at(b, p, z, reach, &|i| self.passage_fits(t, &it.passages[i]), &mut floors);
        floors.iter().filter(|(f, _)| *f <= z + reach).max_by(|a, b| a.0.total_cmp(&b.0)).map_or(Spot::Solid, |(_, s)| *s)
    }

    /// Whether `p` with a surface at `h` is solid for a body at height `z`: a wall, or a lake. Independent of
    /// any body's traits: inside a building, every level's room space and every passage counts as free.
    pub fn inside_wall(&self, p: Vec3) -> bool {
        let xy = p.xy();
        if !self.map.in_bounds(xy) {
            return true;
        }
        if let Some(bi) = self.building_at(xy) {
            if self.below_roof(bi, xy, p.z) {
                let b = &self.map.buildings[bi as usize];
                return match self.interior(bi) {
                    Some(it) => !it.is_free(b, xy, p.z),
                    None => true,
                };
            }
        } else if self.map.is_blocked(xy) && p.z < WATER_TOP {
            return true;
        }
        for hit in self.bands_at(xy) {
            let f = self.fence(hit.seg.fence);
            if p.z >= f.height - EPS {
                continue;
            }
            let free = match self.opening_in(&hit) {
                Some(o) => o.kind == OpeningKind::Gap || (p.z >= o.bottom_cm / 100.0 - EPS && p.z <= o.top_cm / 100.0 + EPS),
                None => f.see_through_cm > 0.0,
            };
            if !free {
                return true;
            }
        }
        false
    }

    /// Whether the body fits through the fence itself (its mesh, or between its railings).
    pub fn see_through_fits(&self, t: &Traits, f: &Fence) -> bool {
        f.see_through_cm > 0.0 && judge(t, &LinkKind::Squeeze { w_cm: f.see_through_cm, h_cm: f.see_through_cm * 1.3 }).allowed()
    }

    /// Whether the body fits through an opening (and can step up onto its sill).
    pub fn opening_passable(&self, t: &Traits, o: &Opening) -> bool {
        let sill = o.bottom_cm / 100.0;
        judge(t, &LinkKind::Squeeze { w_cm: o.width_cm(), h_cm: o.height_cm() }).allowed() && sill <= t.step_up_m()
    }

    /// The ground under a fence at `hit`: the lower of the surfaces just either side.
    fn ground_under(&self, hit: &BandHit) -> f32 {
        let n = hit.seg.normal();
        let c = hit.seg.point_at(hit.s - hit.seg.s_start);
        let side = |k: f32| self.surface_height(Vec2::new(c.x + n.x * k, c.y + n.y * k));
        side(0.12).min(side(-0.12))
    }

    /// The height a body of traits `t`, standing at `z`, would rest on at `p`: `surface_height`, except that a
    /// hole or gap the body fits through is a floor at its sill instead of a wall, and a tree canopy at the
    /// body's level is a floor.
    pub fn stand_height(&self, t: &Traits, p: Vec2, z: f32) -> f32 {
        if let Some(bi) = self.building_at(p) {
            let b = &self.map.buildings[bi as usize];
            let roof = map::roof_height(b, p);
            if let Some(it) = self.interior(bi) {
                // Below the roof's underside the body is inside: it rests on the highest free floor it can step to,
                // or, if every floor here is above that, the lowest of them (a step up or a ledge to mantle). With no
                // free floor at all the point is wall, and its "floor" is the roof (too high to step to).
                if z < roof - ROOF_THICK_M + 0.02 || it.passages.iter().any(|ps| ps.contains(p, z) && ps.top_z() >= roof - EPS) && z < roof - EPS {
                    let reach = t.step_up_m().max(0.05);
                    let mut floors = Vec::new();
                    it.floors_at(b, p, z, reach, &|i| self.passage_fits(t, &it.passages[i]), &mut floors);
                    if let Some((f, _)) = floors.iter().filter(|(f, _)| *f <= z + reach).max_by(|a, b| a.0.total_cmp(&b.0)) {
                        return *f;
                    }
                    if let Some((f, _)) = floors.iter().min_by(|a, b| a.0.total_cmp(&b.0)) {
                        return *f;
                    }
                    return roof;
                }
            }
        }
        let mut h = self.surface_height(p);
        // Under a parked car: a body that fits the gap under it walks on the ground beneath.
        if z < self.under_car_floor(p).map_or(f32::NEG_INFINITY, |g| g + map::CAR_CLEARANCE_M * 0.5) && self.fits_under_car(t) {
            if let Some(g) = self.under_car_floor(p) {
                h = g;
            }
        }
        for hit in self.bands_at(p) {
            let f = self.fence(hit.seg.fence);
            if h > f.height + EPS {
                continue;
            }
            if let Some(o) = self.opening_in(&hit) {
                let in_cut = o.kind == OpeningKind::Gap || z < o.top_cm / 100.0;
                if in_cut && self.opening_passable(t, o) {
                    h = self.ground_under(&hit).max(o.bottom_cm / 100.0);
                    continue;
                }
            }
            if z < f.height - 0.05 && self.see_through_fits(t, f) {
                h = self.ground_under(&hit);
            }
        }
        for tr in self.canopies_at(p) {
            if tr.canopy_z() <= z + 0.05 {
                h = h.max(tr.canopy_z());
            }
        }
        h
    }

    /// Whether a body may stand on the surface at height `h` at `p`: not in a lake, not on a fence top too
    /// narrow for it, not on a roof it would slide off.
    pub fn standable(&self, t: &Traits, p: Vec2, h: f32) -> bool {
        if self.is_water_or_oob(p) {
            return false;
        }
        for hit in self.bands_at(p) {
            let f = self.fence(hit.seg.fence);
            if (h - f.height).abs() <= EPS && !self.top_ok(t, f) {
                return false;
            }
        }
        if let Some(bi) = self.building_at(p) {
            if (h - map::roof_height(&self.map.buildings[bi as usize], p)).abs() <= EPS && self.roof_pitch_deg(bi) > ROOF_SLIDE_DEG {
                return false;
            }
        }
        true
    }

    pub fn top_ok(&self, t: &Traits, f: &Fence) -> bool {
        judge(t, &LinkKind::FenceTop { width_cm: f.top_width_cm }).allowed() && f.top_width_cm >= FENCE_TOP_RATIO * t.length_cm
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::course;
    use sim::map::{test_map, Fence};

    /// A body that fits the 20 cm gap (a rat, a squirrel; a raccoon flattens enough) walks under a parked car on the
    /// road beneath; one that does not meets the car as something to climb. Some of the roster are too big.
    #[test]
    fn small_bodies_go_under_a_parked_car_and_big_ones_do_not() {
        use crate::traits::tests::traits_of;
        use sim::map::{Source, YardKind, YardObject};
        let mut m = test_map();
        m.yard_objects.clear();
        let c = Vec2::new(40.0, 40.0);
        let outline = vec![Vec2::new(c.x - 2.3, c.y - 0.9), Vec2::new(c.x + 2.3, c.y - 0.9), Vec2::new(c.x + 2.3, c.y + 0.9), Vec2::new(c.x - 2.3, c.y + 0.9)];
        m.yard_objects.push(YardObject { kind: YardKind::Car, outline, height_m: 1.5, source: Source::Aerial });
        let w = World3D::build(&m);
        let ground = w.surface_height(Vec2::new(c.x, c.y - 3.0));
        assert!(w.surface_height(c) > 1.0, "the car's top is a surface");
        let mut too_big = 0;
        for who in crate::traits::roster() {
            let t = traits_of(&who.name);
            let floor = w.stand_height(&t, c, ground);
            if w.fits_under_car(&t) {
                assert!((floor - ground).abs() < 0.05, "{} stands on the ground under the car", who.name);
            } else {
                too_big += 1;
                assert!(floor > 1.0, "{} meets the car's body", who.name);
            }
        }
        for small in ["Tuck", "Pip"] {
            assert!(w.fits_under_car(&traits_of(small)), "{small}");
        }
        assert!(too_big > 0, "some animals are too big to go under");
    }

    #[test]
    fn ground_comes_from_the_shared_function() {
        let w = World3D::build(&test_map());
        for p in [Vec2::new(70.0, 100.0), Vec2::new(60.0, 60.0), Vec2::new(27.0, 77.0), Vec2::new(30.0, 40.0)] {
            assert_eq!(w.surface_height(p), map::surface_height(w.map(), p));
        }
        assert!(w.inside_wall(Vec3::new(27.0, 77.0, 1.0)), "inside a house");
        assert!(!w.inside_wall(Vec3::new(27.0, 77.0, 12.0)), "above its roof");
        assert!(w.inside_wall(Vec3::new(100.0, 22.0, 0.0)), "in the pond");
        assert!(w.inside_wall(Vec3::new(-1.0, 5.0, 0.0)), "off the map");
        assert!(!w.inside_wall(Vec3::new(30.0, 40.0, 1.8)), "on the fence top");
        assert!(w.inside_wall(Vec3::new(30.0, 40.0, 1.0)), "in the fence");
    }

    #[test]
    fn roof_links_are_derived_from_footprints() {
        let mut m = test_map();
        let o = Vec2::new(10.0, 150.0);
        course::add_course(&mut m, o);
        m.validate().unwrap();
        let w = World3D::build(&m);
        let l = w.links().iter().find(|l| (l.gap_m - course::ROOF_GAP_M).abs() < 0.01).expect("the 2.3 m gap is found");
        assert!(l.dz.abs() < 0.01, "level roofs: {}", l.dz);
        assert!(w.links().iter().all(|l| l.gap_m <= MAX_ROOF_GAP_M && l.dz.abs() <= MAX_ROOF_DZ_M && l.dz.is_finite()));
        // Deterministic.
        assert_eq!(derive_roof_links(w.map()), derive_roof_links(w.map()));
    }

    #[test]
    fn fence_bands_and_openings() {
        let mut m = test_map();
        m.fences.push(Fence::new(vec![Vec2::new(150.0, 160.0), Vec2::new(160.0, 160.0), Vec2::new(160.0, 170.0)], 1.8));
        let fi = (m.fences.len() - 1) as u32;
        m.openings.push(Opening { fence: fi, s0: 12.0, s1: 12.2, bottom_cm: 0.0, top_cm: 20.0, kind: OpeningKind::Hole });
        m.validate().unwrap();
        let w = World3D::build(&m);
        // s = 12.1 is 2.1 m up the second segment.
        let o = w.opening_at(Vec2::new(160.0, 162.1)).expect("in the hole");
        assert!((o.width_cm() - 20.0).abs() < 1e-3);
        assert!(w.opening_at(Vec2::new(160.0, 165.0)).is_none());
        assert!(w.inside_wall(Vec3::new(160.0, 165.0, 0.1)));
        assert!(!w.inside_wall(Vec3::new(160.0, 162.1, 0.1)));
        assert!(w.inside_wall(Vec3::new(160.0, 162.1, 0.5)), "above the hole, still fence");
    }

    #[test]
    fn invalid_features_are_rejected_by_validate() {
        let mut m = test_map();
        m.openings.push(Opening { fence: 9, s0: 0.0, s1: 1.0, bottom_cm: 0.0, top_cm: 10.0, kind: OpeningKind::Hole });
        assert!(m.validate().is_err(), "missing fence");
        m.openings[0] = Opening { fence: 0, s0: 1.0, s1: 2.0, bottom_cm: 10.0, top_cm: 10.0, kind: OpeningKind::Hole };
        assert!(m.validate().is_err(), "empty opening");
        m.openings.clear();
        m.drainpipes.push(Drainpipe { pos: Vec2::new(50.0, 50.0), building: 99, top_m: 3.0, diameter_cm: 7.0, material: map::PipeMaterial::Pvc });
        assert!(m.validate().is_err(), "pipe on a missing building");
    }
}
