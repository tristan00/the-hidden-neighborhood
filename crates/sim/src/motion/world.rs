
use super::judge::{judge, Grip, LinkKind, Verdict, FENCE_TOP_RATIO, ROOF_SLIDE_DEG};
use super::traits::Traits;
use crate::map::{self, Drainpipe, Fence, Interior, MapData, Opening, OpeningKind, Passage, PropKind, RoofLink, Spot, Vec2, FENCE_TOP_HALF_WIDTH, ROOF_THICK_M};
pub use crate::map::{bbox, derive_roof_links, nearest_on_boundary, MAX_ROOF_DZ_M, MAX_ROOF_GAP_M};

pub const CELL_M: f32 = 8.0;
pub const BAND: f32 = FENCE_TOP_HALF_WIDTH;
pub const EPS: f32 = 1e-3;
pub const WATER_TOP: f32 = 0.5;
pub const CANOPY_FRACTION: f32 = 0.6;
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
    pub base_m: f32,
    pub height_m: f32,
    pub trunk_radius_m: f32,
    pub crown_radius_m: f32,
    pub lowest_branch_m: f32,
}

impl TreeInfo {
    pub fn canopy_z(&self) -> f32 {
        self.base_m + CANOPY_FRACTION * self.height_m
    }
}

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
    pub fn local(&self, p: Vec2) -> (f32, f32) {
        let (dx, dy) = (p.x - self.a.x, p.y - self.a.y);
        (dx * self.ux + dy * self.uy, -dx * self.uy + dy * self.ux)
    }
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
    Car(u32),
    Tree(u32),
    Pipe(u32),
    Building(u32),
}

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
                base_m: map.ground_height(map.props[t.prop as usize].pos),
                height_m: t.height_m,
                trunk_radius_m: t.trunk_radius_m,
                crown_radius_m: t.crown_radius_m,
                lowest_branch_m: t.lowest_branch_m,
            });
        }
        for (i, p) in map.props.iter().enumerate() {
            if p.kind == PropKind::Tree && !has_record[i] {
                let (height_m, trunk_radius_m, crown_radius_m, lowest_branch_m) = DEFAULT_TREE;
                trees.push(TreeInfo { pos: p.pos, base_m: map.ground_height(p.pos), height_m, trunk_radius_m, crown_radius_m, lowest_branch_m });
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
        let mut cars = Vec::new();
        for (i, y) in map.yard_objects.iter().enumerate().filter(|(_, y)| y.kind == crate::map::YardKind::Car) {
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

    pub fn surface_height(&self, p: Vec2) -> f32 {
        map::surface_height(&self.map, p)
    }

    pub fn building_at(&self, p: Vec2) -> Option<u32> {
        self.cell(p).iter().find_map(|it| match it {
            Item::Building(i) if point_in_polygon(p, &self.map.buildings[*i as usize].footprint) => Some(*i),
            _ => None,
        })
    }

    pub fn buildings_near(&self, p: Vec2) -> impl Iterator<Item = u32> + '_ {
        self.cell(p).iter().filter_map(|it| match it {
            Item::Building(i) => Some(*i),
            _ => None,
        })
    }

    pub fn is_water_or_oob(&self, p: Vec2) -> bool {
        !self.map.in_bounds(p) || (self.map.is_blocked(p) && self.building_at(p).is_none())
    }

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

    pub fn canopies_at(&self, p: Vec2) -> impl Iterator<Item = &TreeInfo> + '_ {
        self.cell(p).iter().filter_map(move |it| match it {
            Item::Tree(i) if dist(self.trees[*i as usize].pos, p) <= self.trees[*i as usize].crown_radius_m => Some(&self.trees[*i as usize]),
            _ => None,
        })
    }

    pub fn walls_near(&self, p: Vec2, r: f32) -> impl Iterator<Item = (u32, Vec2)> + '_ {
        self.cell(p).iter().filter_map(move |it| {
            let Item::Building(i) = it else { return None };
            let (q, d) = nearest_on_boundary(&self.map.buildings[*i as usize].footprint, p);
            (d <= r).then_some((*i, q))
        })
    }

    pub fn fences_near(&self, p: Vec2, r: f32) -> impl Iterator<Item = (u32, Vec2)> + '_ {
        self.cell(p).iter().filter_map(move |it| {
            let Item::Seg(i) = it else { return None };
            let seg = self.segs[*i as usize];
            let (s, lat) = seg.local(p);
            (lat.abs() <= r && s >= -r && s <= seg.len + r).then(|| (seg.fence, seg.point_at(s.clamp(0.0, seg.len))))
        })
    }

    pub fn roof_pitch_deg(&self, b: u32) -> f32 {
        let b = &self.map.buildings[b as usize];
        b.roof_faces.iter().chain(&b.roof_completion).filter_map(|f| f.plane()).map(|p| p[0].hypot(p[1]).atan().to_degrees()).max_by(f32::total_cmp)
            .unwrap_or_else(|| map::pitched_roof(b).map_or(0.0, |r| r.pitch_deg()))
    }

    pub fn interior(&self, bi: u32) -> Option<&Interior> {
        self.map.interior_of(bi as usize)
    }

    pub fn below_roof(&self, bi: u32, p: Vec2, z: f32) -> bool {
        z < map::roof_height(&self.map.buildings[bi as usize], p) - EPS
    }

    pub fn passage_fits(&self, t: &Traits, ps: &Passage) -> bool {
        judge(t, &LinkKind::Squeeze { w_cm: ps.gap_w_cm, h_cm: ps.gap_h_cm }).allowed()
    }

    pub fn spot_in(&self, t: &Traits, bi: u32, p: Vec2, z: f32) -> Spot {
        let Some(it) = self.interior(bi) else { return Spot::Solid };
        let b = &self.map.buildings[bi as usize];
        let reach = t.step_up_m().max(0.05);
        let mut floors = Vec::new();
        it.floors_at(b, p, z, reach, &|i| self.passage_fits(t, &it.passages[i]), &mut floors);
        floors.iter().filter(|(f, _)| *f <= z + reach).max_by(|a, b| a.0.total_cmp(&b.0)).map_or(Spot::Solid, |(_, s)| *s)
    }

    pub fn inside_wall(&self, p: Vec3) -> bool {
        self.solid(p, &|_| true)
    }

    pub fn blocks(&self, t: &Traits, p: Vec3) -> bool {
        self.solid(p, &|ps| self.passage_fits(t, ps))
    }

    fn solid(&self, p: Vec3, fits: &dyn Fn(&Passage) -> bool) -> bool {
        let xy = p.xy();
        if !self.map.in_bounds(xy) {
            return true;
        }
        if p.z < self.map.ground_height(xy) - EPS && self.building_at(xy).is_none() { return true }
        if let Some(bi) = self.building_at(xy) {
            if self.below_roof(bi, xy, p.z) {
                let b = &self.map.buildings[bi as usize];
                return match self.interior(bi) {
                    Some(it) => !it.is_free(b, xy, p.z, fits),
                    None => true,
                };
            }
        } else if self.map.is_blocked(xy) && p.z < self.map.ground_height(xy) + WATER_TOP {
            return true;
        }
        for hit in self.bands_at(xy) {
            let f = self.fence(hit.seg.fence);
            let base = self.map.ground_height(hit.seg.point_at(hit.s - hit.seg.s_start));
            if p.z >= base + f.height - EPS {
                continue;
            }
            let free = match self.opening_in(&hit) {
                Some(o) => o.kind == OpeningKind::Gap || (p.z >= base + o.bottom_cm / 100.0 - EPS && p.z <= base + o.top_cm / 100.0 + EPS),
                None => f.gap_cm_at(p.z - base) > 0.0,
            };
            if !free {
                return true;
            }
        }
        false
    }

    pub fn see_through_fits(&self, t: &Traits, f: &Fence) -> bool {
        self.fence_aperture_floor(t, f, 0.0).is_some()
    }

    fn fence_aperture_floor(&self, t: &Traits, f: &Fence, z: f32) -> Option<f32> {
        f.aperture_bands().into_iter().find_map(|(floor, ceiling, width)| {
            (floor <= z + t.step_up_m() + EPS && z < ceiling && judge(t, &LinkKind::Squeeze { w_cm: width, h_cm: (ceiling - floor.max(z)) * 100.0 }).allowed()).then_some(floor)
        })
    }

    pub fn fence_climb(&self, t: &Traits, f: &Fence, z: f32) -> Verdict {
        let grip = |material| match material {
            map::FenceMaterial::Wood | map::FenceMaterial::Metal => Grip::Rails,
            map::FenceMaterial::ChainLink | map::FenceMaterial::Hedge => Grip::Mesh,
            map::FenceMaterial::Brick | map::FenceMaterial::Stone => Grip::Rough,
        };
        judge(t, &LinkKind::Climb { grip: grip(f.material_at(z)) }).worst(judge(t, &LinkKind::Climb { grip: grip(f.material_at(f.height)) }))
    }

    pub fn opening_passable(&self, t: &Traits, o: &Opening) -> bool {
        let sill = o.bottom_cm / 100.0;
        judge(t, &LinkKind::Squeeze { w_cm: o.width_cm(), h_cm: o.height_cm() }).allowed() && sill <= t.step_up_m()
    }

    fn ground_under(&self, hit: &BandHit) -> f32 {
        let n = hit.seg.normal();
        let c = hit.seg.point_at(hit.s - hit.seg.s_start);
        let side = |k: f32| self.surface_height(Vec2::new(c.x + n.x * k, c.y + n.y * k));
        side(0.12).min(side(-0.12))
    }

    pub fn stand_height(&self, t: &Traits, p: Vec2, z: f32) -> f32 {
        if let Some(bi) = self.building_at(p) {
            let b = &self.map.buildings[bi as usize];
            let roof = map::roof_height(b, p);
            if let Some(it) = self.interior(bi) {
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
        if z < self.under_car_floor(p).map_or(f32::NEG_INFINITY, |g| g + map::CAR_CLEARANCE_M * 0.5) && self.fits_under_car(t) {
            if let Some(g) = self.under_car_floor(p) {
                h = g;
            }
        }
        for hit in self.bands_at(p) {
            let f = self.fence(hit.seg.fence);
            let base = self.map.ground_height(hit.seg.point_at(hit.s - hit.seg.s_start));
            if h > base + f.height + EPS {
                continue;
            }
            if let Some(o) = self.opening_in(&hit) {
                let in_cut = o.kind == OpeningKind::Gap || z < base + o.top_cm / 100.0;
                if in_cut && self.opening_passable(t, o) {
                    h = self.ground_under(&hit).max(base + o.bottom_cm / 100.0);
                    continue;
                }
            }
            if z < base + f.height - 0.05 {
                if let Some(floor) = self.fence_aperture_floor(t, f, z - base) {
                    h = self.ground_under(&hit).max(base + floor);
                }
            }
        }
        for tr in self.canopies_at(p) {
            if tr.canopy_z() <= z + 0.05 {
                h = h.max(tr.canopy_z());
            }
        }
        h
    }

    pub fn standable(&self, t: &Traits, p: Vec2, h: f32) -> bool {
        if self.is_water_or_oob(p) {
            return false;
        }
        for hit in self.bands_at(p) {
            let f = self.fence(hit.seg.fence);
            if (h - self.map.ground_height(hit.seg.point_at(hit.s - hit.seg.s_start)) - f.height).abs() <= EPS && !self.top_ok(t, f) {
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
