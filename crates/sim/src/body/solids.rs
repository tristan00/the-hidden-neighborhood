//! What bodies collide with and stand on, from the map and the game layer: buildings (walls to the
//! eave, a roof to walk on), barriers by form (with gates and gaps a small body slips through),
//! tree trunks (a perch at the crown base), props, drainpipes, the game layer's things, and the
//! vehicles moving now. One solid serves collision, standing, climbing (its grip) and sight.

use super::Def;
use crate::geom::{self, Pt};
use map::game::GameLayer;
use map::schema::Map;

#[derive(Clone, Debug)]
pub enum Form {
    /// a closed outline; `inner` is the distance from the outline to its farthest inside point
    Ring { ring: Vec<Pt>, inner: f64 },
    /// a wall of half-thickness `half` along a-b
    Line { a: Pt, b: Pt, half: f64 },
    Disc { c: Pt, r: f64 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    Building(usize),
    Barrier(usize),
    /// a gate in barrier i: people open it and pass
    Gate(usize),
    Tree(usize),
    Prop(usize),
    /// a drainpipe or other climbable element on building i
    Element(usize),
    Thing(usize),
    Vehicle(usize),
    /// furniture on a building's ground storey: (interior, piece)
    Furniture(usize, usize),
    /// a parked car or bicycle of the game layer (GAM215)
    Parked(usize),
    /// an overhead wire's span (STR198: a climber on a pole top reaches it where the span starts)
    Wire(usize),
}

#[derive(Clone, Debug)]
pub struct Solid {
    pub form: Form,
    /// precomputed 2D AABB `[min_x, min_y, max_x, max_y]` for O(1) rejection in hit/floor/clear
    pub bb: [f64; 4],
    /// absolute heights (m, the terrain's datum) of the bottom and top; for a building the top is
    /// the eave and `ridge` the roof's highest line
    pub base: f64,
    pub top: f64,
    pub ridge: f64,
    pub grip: &'static str,
    /// a round body narrower than this passes through (railings, mesh, hedge runs)
    pub gap: f64,
    /// width of the top a body can walk along
    pub width: f64,
    /// a perch radius on the top (a tree's crown)
    pub perch: f64,
    /// door points and widths in a building's outline
    pub doors: Vec<(Pt, f64)>,
    pub owner: Owner,
    /// lets light and sight through (railings, mesh, open fences): the lidar's share of returns
    pub see_through: f64,
}

/// a contact: which solid, the unit normal from the solid toward the body, the top there
#[derive(Clone, Copy, Debug)]
pub struct Hit {
    pub solid: usize,
    pub normal: Pt,
    pub top: f64,
}

/// how a body meets solids
#[derive(Clone, Copy, Debug)]
pub struct Probe {
    pub r: f64,
    /// the vertical span the body takes (absolute)
    pub z0: f64,
    pub z1: f64,
    pub squeeze: f64,
    /// opens gates (people)
    pub opens: bool,
    /// passes through building doors (entering/exiting intentionally)
    pub enter: bool,
    /// the building it is inside
    pub indoor: Option<usize>,
}

pub struct Solids {
    pub list: Vec<Solid>,
    pub dynamic: Vec<Solid>,
    /// water outlines (map surfaces of the water kinds)
    pub water: Vec<Vec<Pt>>,
    water_bb: Vec<[f64; 4]>,
    terrain: Option<map::ground::Ground>,
    cell: f64,
    inv_cell: f64,
    origin: Pt,
    n: [usize; 2],
    /// compact CSR of all static solids per cell
    cell_offsets: Vec<u32>,
    cell_items: Vec<u32>,
    /// compact CSR of sight-blocking (`see_through < 1.0`) static solids per cell
    sight_offsets: Vec<u32>,
    sight_items: Vec<u32>,
    /// indices into `list` of linear barriers and gates (for fast fence-crossing checks)
    pub barriers: Vec<usize>,
    building_solid: Vec<Option<usize>>,
}

fn bounds(f: &Form) -> (Pt, Pt) {
    match f {
        Form::Ring { ring, .. } => geom::bbox(ring.iter()),
        Form::Line { a, b, half } => {
            let (lo, hi) = geom::bbox([*a, *b].iter());
            ([lo[0] - half, lo[1] - half], [hi[0] + half, hi[1] + half])
        }
        Form::Disc { c, r } => ([c[0] - r, c[1] - r], [c[0] + r, c[1] + r]),
    }
}

/// the distance from a ring's outline to its farthest inside point, sampled on a grid
fn inner_reach(ring: &[Pt], step: f64) -> f64 {
    let (lo, hi) = geom::bbox(ring.iter());
    let mut best: f64 = 0.0;
    let mut y = lo[1] + step * 0.5;
    while y < hi[1] {
        let mut x = lo[0] + step * 0.5;
        while x < hi[0] {
            if geom::inside([x, y], ring) {
                best = best.max(geom::ring_closest([x, y], ring).1);
            }
            x += step;
        }
        y += step;
    }
    best.max(step * 0.5)
}

fn table<'a>(t: &'a std::collections::BTreeMap<String, String>, k: &str) -> &'a str {
    t.get(k).or_else(|| t.get("unknown")).map(String::as_str).unwrap_or("none")
}

pub(crate) fn form_bb(f: &Form) -> [f64; 4] {
    let (lo, hi) = bounds(f);
    [lo[0], lo[1], hi[0], hi[1]]
}

impl Solids {
    pub fn in_water(&self, p: Pt) -> bool {
        self.water
            .iter()
            .zip(&self.water_bb)
            .any(|(r, bb)| p[0] >= bb[0] && p[0] <= bb[2] && p[1] >= bb[1] && p[1] <= bb[3] && geom::inside(p, r))
    }

    pub fn ground(&self, p: Pt) -> f64 {
        self.terrain.as_ref().map_or(0.0, |t| t.at(p))
    }

    pub fn from_map(map: &Map, layer: &GameLayer, things: &[(Pt, f64, f64)], d: &'static Def) -> Solids {
        let terrain = map::ground::Ground::new(map);
        let g = |p: Pt| terrain.as_ref().map_or(0.0, |t| t.at(p));
        let mut list = Vec::with_capacity(map.buildings.len() + map.trees.len() + map.props.len() + layer.cars.len() + things.len() + 64);
        let solid = |form: Form, base: f64, top: f64, grip: &'static str, owner| {
            let bb = form_bb(&form);
            Solid { form, bb, base, top, ridge: top, grip, gap: 0.0, width: 0.0, perch: 0.0, doors: vec![], owner, see_through: 0.0 }
        };
        let mut building_solid = vec![None; map.buildings.len()];
        for (i, b) in map.buildings.iter().enumerate() {
            let Some(outer) = b.rings.first() else { continue };
            let ring = geom::open_ring(outer);
            if ring.len() < 3 {
                continue;
            }
            let z = g(ring[0]) + b.base;
            let flat = d.flat_roofs.iter().any(|f| *f == b.roof) || b.ridge <= b.eave;
            let inner = if flat { 0.0 } else { inner_reach(&ring, d.roof_step_m) };
            let mut s = solid(Form::Ring { ring, inner }, z, z + b.eave, table(&d.grip.wall_material, &b.wall_material), Owner::Building(i));
            s.ridge = if flat { s.top } else { z + b.ridge.max(b.eave) };
            s.doors = b.doors.iter().map(|dr| (dr.p, dr.width)).collect();
            building_solid[i] = Some(list.len());
            list.push(s);
            for e in b.elements.iter().filter(|e| d.climb_elements.iter().any(|k| *k == e.kind)) {
                let mut s = solid(Form::Disc { c: e.p, r: e.size[0] * 0.5 }, g(e.p), z + b.eave, "pipe", Owner::Element(i));
                s.width = e.size[0];
                list.push(s);
            }
        }
        for (i, br) in map.barriers.iter().enumerate() {
            if br.height <= 0.0 || br.line.len() < 2 {
                continue;
            }
            let form = if br.form.is_empty() { "unknown" } else { br.form.as_str() };
            let thick = br.thickness.unwrap_or_else(|| *d.thickness.get(form).unwrap_or(&d.thickness["default"]));
            let gap = *d.gap.get(form).unwrap_or(&0.0);
            let grip = table(&d.grip.barrier_form, form);
            let total = geom::line_length(&br.line);
            // the barrier's line cut into walls and gates by distance along it
            let mut cuts: Vec<(f64, f64, bool)> = vec![];
            let mut at = 0.0;
            let mut gates: Vec<_> = br.gates.iter().map(|gt| (gt.from.min(gt.to), gt.from.max(gt.to))).collect();
            gates.sort_by(|a, b| a.0.total_cmp(&b.0));
            for (f, t) in gates {
                if f > at {
                    cuts.push((at, f, false));
                }
                cuts.push((f, t, true));
                at = at.max(t);
            }
            if at < total {
                cuts.push((at, total, false));
            }
            for (f, t, gate) in cuts {
                // pieces of the line between f and t
                let mut walked = 0.0;
                for w in br.line.windows(2) {
                    let l = geom::dist(w[0], w[1]);
                    let (a, b) = ((f - walked).clamp(0.0, l), (t - walked).clamp(0.0, l));
                    walked += l;
                    if b - a <= 0.0 || l <= 0.0 {
                        continue;
                    }
                    let (pa, pb) = (geom::lerp(w[0], w[1], a / l), geom::lerp(w[0], w[1], b / l));
                    let mid = geom::lerp(pa, pb, 0.5);
                    let mut s = solid(Form::Line { a: pa, b: pb, half: thick * 0.5 }, g(mid), g(mid) + br.height, grip, if gate { Owner::Gate(i) } else { Owner::Barrier(i) });
                    s.gap = gap;
                    s.width = thick;
                    s.see_through = br.see_through.unwrap_or(gap.min(1.0));
                    list.push(s);
                }
            }
        }
        for (i, t) in map.trees.iter().enumerate() {
            let dbh = if t.trunk > 0.0 { t.trunk } else { (t.height / d.tree.buckling_coeff).powf(d.tree.buckling_exp) };
            let z = g(t.p);
            let mut s = solid(Form::Disc { c: t.p, r: dbh * 0.5 }, z, z + t.crown_base.max(t.height * 0.5).min(t.height), "trunk", Owner::Tree(i));
            s.perch = t.crown * 0.5 * d.tree.perch_share;
            s.see_through = 1.0;
            list.push(s);
        }
        let default_prop_r = d.prop_radius["default"];
        for (i, p) in map.props.iter().enumerate() {
            if p.height <= 0.0 {
                continue;
            }
            let r = d.prop_radius.get(&p.kind).copied().unwrap_or(default_prop_r);
            let grip = d.prop_grip.get(&p.kind).map(String::as_str).unwrap_or("none");
            let z = g(p.p);
            let mut s = solid(Form::Disc { c: p.p, r }, z, z + p.height, grip, Owner::Prop(i));
            s.width = r * 2.0;
            s.see_through = 1.0;
            list.push(s);
        }
        // parked cars and bicycles stand where the game layer put them, blocking the walk grid; a car
        // is as tall as the traffic table's car, a bicycle as body.toml bicycle_height
        for (i, c) in layer.cars.iter().enumerate() {
            let half = [c.dir[0] * c.length * 0.5, c.dir[1] * c.length * 0.5];
            let (back, front) = ([c.p[0] - half[0], c.p[1] - half[1]], [c.p[0] + half[0], c.p[1] + half[1]]);
            let h = if c.spot == "stand" { d.bicycle_height } else { crate::traffic::def().kind["car"].size[2] };
            let z = g(c.p);
            let mut s = solid(Form::Line { a: back, b: front, half: c.width * 0.5 }, z, z + h, "none", Owner::Parked(i));
            s.width = c.width;
            list.push(s);
        }
        // overhead wires, each span a thin line at its height a climber can run along
        for (i, wr) in map.wires.iter().enumerate() {
            for seg in wr.line.windows(2) {
                let mid = [(seg[0][0] + seg[1][0]) * 0.5, (seg[0][1] + seg[1][1]) * 0.5];
                let z = g(mid) + wr.height;
                let mut s = solid(Form::Line { a: seg[0], b: seg[1], half: d.wire_half }, z - d.wire_half, z + d.wire_half, &d.wire_grip, Owner::Wire(i));
                s.width = d.wire_half * 2.0;
                s.see_through = 1.0;
                list.push(s);
            }
        }
        // furniture on each building's lowest storey at or over the ground, its top a surface to stand
        // on (GAM62: the furnishing tables' heights, defs/fill/furnish.toml); its plan size the
        // furniture default radius
        let furn_prop_r = d.prop_radius["furniture"];
        for (ii, it) in map.interiors.iter().enumerate() {
            let Some(lv) = it.levels.iter().filter(|l| l.z >= 0.0).min_by(|a, b| a.z.total_cmp(&b.z)) else { continue };
            for (k, p) in lv.furniture.iter().enumerate().filter(|(_, p)| p.height > 0.0) {
                let r = d.prop_radius.get(&p.kind).copied().unwrap_or(furn_prop_r);
                let z = g(p.p) + lv.z;
                let mut s = solid(Form::Disc { c: p.p, r }, z, z + p.height, "none", Owner::Furniture(ii, k));
                s.width = r * 2.0;
                list.push(s);
            }
        }
        for (i, &(p, r, h)) in things.iter().enumerate() {
            if h <= 0.0 || r <= 0.0 {
                continue;
            }
            if let Some(t) = layer.things.get(i) {
                if matches!(t.kind.as_str(), "door" | "garage_door" | "gate" | "inner_door" | "water_edge" | "drain_inlet" | "shrub_forage" | "fruit_tree" | "tree_mast") {
                    continue;
                }
            }
            // layer.things[i].z is already absolute elevation from things.rs (do not double-add g(p))
            let z = layer.things.get(i).map_or_else(|| g(p), |t| t.z);
            let mut s = solid(Form::Disc { c: p, r }, z, z + h, "none", Owner::Thing(i));
            s.width = r * 2.0;
            list.push(s);
        }
        let (lo, hi) = list.iter().fold(([-map.meta.half_size; 2], [map.meta.half_size; 2]), |(lo, hi), s| {
            ([lo[0].min(s.bb[0]), lo[1].min(s.bb[1])], [hi[0].max(s.bb[2]), hi[1].max(s.bb[3])])
        });
        let cell = d.cell_m;
        let n = [((hi[0] - lo[0]) / cell).ceil() as usize + 1, ((hi[1] - lo[1]) / cell).ceil() as usize + 1];
        let water: Vec<Vec<Pt>> = map.surfaces.iter().filter(|s| d.water_kinds.iter().any(|k| *k == s.kind)).filter_map(|s| s.rings.first().map(|r| geom::open_ring(r))).collect();
        let water_bb: Vec<[f64; 4]> = water
            .iter()
            .map(|r| {
                let (wlo, whi) = geom::bbox(r.iter());
                [wlo[0], wlo[1], whi[0], whi[1]]
            })
            .collect();
        let inv_cell = 1.0 / cell;
        let num_cells = n[0] * n[1];
        let cell_of = |p: Pt| -> (usize, usize) {
            let i = (((p[0] - lo[0]) * inv_cell).floor().max(0.0) as usize).min(n[0] - 1);
            let j = (((p[1] - lo[1]) * inv_cell).floor().max(0.0) as usize).min(n[1] - 1);
            (i, j)
        };
        let mut counts = vec![0u32; num_cells];
        let mut sight_counts = vec![0u32; num_cells];
        for s in &list {
            let (i0, j0) = cell_of([s.bb[0], s.bb[1]]);
            let (i1, j1) = cell_of([s.bb[2], s.bb[3]]);
            let blocks_sight = s.see_through < 1.0;
            for j in j0..=j1 {
                let row = j * n[0];
                for k in i0..=i1 {
                    counts[row + k] += 1;
                    if blocks_sight {
                        sight_counts[row + k] += 1;
                    }
                }
            }
        }
        let mut cell_offsets = Vec::with_capacity(num_cells + 1);
        let mut sight_offsets = Vec::with_capacity(num_cells + 1);
        let (mut acc, mut sacc) = (0u32, 0u32);
        cell_offsets.push(0);
        sight_offsets.push(0);
        for c in 0..num_cells {
            acc += counts[c];
            sacc += sight_counts[c];
            cell_offsets.push(acc);
            sight_offsets.push(sacc);
        }
        let mut cell_items = vec![0u32; acc as usize];
        let mut sight_items = vec![0u32; sacc as usize];
        let mut cursor = cell_offsets[..num_cells].to_vec();
        let mut scursor = sight_offsets[..num_cells].to_vec();
        for (i, s) in list.iter().enumerate() {
            let (i0, j0) = cell_of([s.bb[0], s.bb[1]]);
            let (i1, j1) = cell_of([s.bb[2], s.bb[3]]);
            let blocks_sight = s.see_through < 1.0;
            for j in j0..=j1 {
                let row = j * n[0];
                for k in i0..=i1 {
                    let c = row + k;
                    let pos = cursor[c] as usize;
                    cell_items[pos] = i as u32;
                    cursor[c] = (pos + 1) as u32;
                    if blocks_sight {
                        let spos = scursor[c] as usize;
                        sight_items[spos] = i as u32;
                        scursor[c] = (spos + 1) as u32;
                    }
                }
            }
        }
        let barriers: Vec<usize> = list
            .iter()
            .enumerate()
            .filter_map(|(i, s)| (matches!(s.form, Form::Line { .. }) && matches!(s.owner, Owner::Barrier(_) | Owner::Gate(_))).then_some(i))
            .collect();
        Solids { list, dynamic: vec![], water, water_bb, terrain, cell, inv_cell, origin: lo, n, cell_offsets, cell_items, sight_offsets, sight_items, barriers, building_solid }
    }

    #[inline]
    fn cell_of(&self, p: Pt) -> (usize, usize) {
        let i = (((p[0] - self.origin[0]) * self.inv_cell).floor().max(0.0) as usize).min(self.n[0] - 1);
        let j = (((p[1] - self.origin[1]) * self.inv_cell).floor().max(0.0) as usize).min(self.n[1] - 1);
        (i, j)
    }

    #[inline]
    fn cell_slice(&self, c: usize) -> &[u32] {
        &self.cell_items[self.cell_offsets[c] as usize..self.cell_offsets[c + 1] as usize]
    }

    #[inline]
    fn sight_slice(&self, c: usize) -> &[u32] {
        &self.sight_items[self.sight_offsets[c] as usize..self.sight_offsets[c + 1] as usize]
    }

    /// solid index of building `b`, if present (O(1))
    pub fn building(&self, b: usize) -> Option<usize> {
        self.building_solid.get(b).copied().flatten()
    }

    /// call `f` for every solid in cells meeting the box around p of half-side r, plus dynamic
    /// solids (a static solid spanning multiple queried cells may be visited more than once; use
    /// for idempotent queries like `hit` and `floor`)
    #[inline]
    pub fn for_each_near(&self, p: Pt, r: f64, mut f: impl FnMut(usize)) {
        let (i0, j0) = self.cell_of([p[0] - r, p[1] - r]);
        let (i1, j1) = self.cell_of([p[0] + r, p[1] + r]);
        for j in j0..=j1 {
            let row = j * self.n[0];
            for i in i0..=i1 {
                for &idx in self.cell_slice(row + i) {
                    f(idx as usize);
                }
            }
        }
        let base = self.list.len();
        for k in 0..self.dynamic.len() {
            f(base + k);
        }
    }

    pub fn get(&self, i: usize) -> &Solid {
        if i < self.list.len() {
            &self.list[i]
        } else {
            &self.dynamic[i - self.list.len()]
        }
    }

    /// the roof's height at p inside building solid s
    pub fn roof_z(s: &Solid, p: Pt) -> f64 {
        match &s.form {
            Form::Ring { ring, inner } if s.ridge > s.top => s.top + (s.ridge - s.top) * (geom::ring_closest(p, ring).1 / inner).min(1.0),
            _ => s.top,
        }
    }

    /// where the solid's outline is closest to p: the point and the distance (negative inside)
    fn closest(s: &Solid, p: Pt) -> (Pt, f64) {
        match &s.form {
            Form::Ring { ring, .. } => {
                let (q, d, _) = geom::ring_closest(p, ring);
                (q, if geom::inside(p, ring) { -d } else { d })
            }
            Form::Line { a, b, half } => {
                // a wall with square ends: the closest point of the box along a-b, `half` either side
                let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
                let l = dx.hypot(dy);
                let along = if l > 0.0 { [dx / l, dy / l] } else { [0.0, 0.0] };
                let across = geom::perp(along);
                let rel = geom::sub(p, *a);
                let (u, v) = (geom::dot(rel, along), geom::dot(rel, across));
                let (cu, cv) = (u.clamp(0.0, l), v.clamp(-half, *half));
                let q = geom::add(*a, geom::add(geom::mul(along, cu), geom::mul(across, cv)));
                let d = geom::dist(p, q);
                let inside = (0.0..=l).contains(&u) && v.abs() <= *half;
                (q, if inside { -((half - v.abs()).min(u).min(l - u)) } else { d })
            }
            Form::Disc { c, r } => {
                let (dx, dy) = (p[0] - c[0], p[1] - c[1]);
                let d = dx.hypot(dy);
                let q = if d > 0.0 { [c[0] + dx / d * r, c[1] + dy / d * r] } else { *c };
                (q, d - r)
            }
        }
    }

    /// whether p is within a door's span of building solid s (a body squeezes through any door)
    fn at_door(s: &Solid, p: Pt) -> bool {
        s.doors.iter().any(|(d, w)| geom::dist(p, *d) <= w * 0.5)
    }

    /// the first solid a body at p meets, if any
    pub fn hit(&self, p: Pt, b: &Probe) -> Option<Hit> {
        let mut best: Option<(f64, Hit)> = None;
        self.for_each_near(p, b.r, |i| {
            let s = self.get(i);
            if s.base >= b.z1 || (s.gap > 0.0 && b.squeeze <= s.gap) {
                return;
            }
            if matches!(s.owner, Owner::Gate(_)) && b.opens {
                return;
            }
            let bb = s.bb;
            if p[0] + b.r < bb[0] || p[0] - b.r > bb[2] || p[1] + b.r < bb[1] || p[1] - b.r > bb[3] {
                return;
            }
            let is_home = matches!(s.owner, Owner::Building(k) if b.indoor == Some(k));
            // on the outline (boundary point q), roof_z(s, q) == s.top, so reject above-top solids before closest()
            let top = s.top;
            if top <= b.z0 && !is_home {
                return;
            }
            if let Form::Disc { c, r } = s.form {
                let lim = r + b.r;
                let (dx, dy) = (p[0] - c[0], p[1] - c[1]);
                if dx * dx + dy * dy >= lim * lim {
                    return;
                }
            }
            let (q, d) = Self::closest(s, p);
            let (pen, normal) = if is_home {
                // inside: the walls hold it in, except at a door
                (b.r + d, geom::norm(geom::sub(q, p)))
            } else {
                (b.r - d, if d > 0.0 { geom::norm(geom::sub(p, q)) } else { geom::norm(geom::sub(q, p)) })
            };
            if pen <= 0.0 {
                return;
            }
            if matches!(s.owner, Owner::Building(_)) && b.enter && Self::at_door(s, p) {
                return;
            }
            let normal = if is_home { geom::mul(normal, -1.0) } else { normal };
            let normal = if geom::len(normal) > 0.0 { normal } else { [1.0, 0.0] };
            if best.as_ref().is_none_or(|(bp, _)| pen > *bp) {
                best = Some((pen, Hit { solid: i, normal, top }));
            }
        });
        best.map(|(_, h)| h)
    }

    /// the highest top under p that is not above `limit` (what a body stands on), and its solid
    pub fn floor(&self, p: Pt, r: f64, limit: f64, indoor: Option<usize>) -> (f64, Option<usize>) {
        let mut best = (self.ground(p), None);
        if let Some(b) = indoor {
            // indoors: the ground floor of the building (its base)
            if let Some(i) = self.building(b) {
                return (self.list[i].base, Some(i));
            }
        }
        self.for_each_near(p, r, |i| {
            let s = self.get(i);
            let pad = s.perch;
            let bb = s.bb;
            if p[0] + pad < bb[0] || p[0] - pad > bb[2] || p[1] + pad < bb[1] || p[1] - pad > bb[3] {
                return;
            }
            if s.top > limit || s.top.max(s.ridge) <= best.0 {
                return;
            }
            let z = match &s.form {
                Form::Ring { ring, .. } if geom::inside(p, ring) => Self::roof_z(s, p),
                Form::Disc { c, r: dr } => {
                    let lim = if s.perch > 0.0 { s.perch.max(*dr) } else { *dr };
                    let (dx, dy) = (p[0] - c[0], p[1] - c[1]);
                    if dx * dx + dy * dy <= lim * lim {
                        s.top
                    } else {
                        return;
                    }
                }
                Form::Line { a, b, .. } if s.width > 0.0 && geom::dist(p, geom::seg_closest(p, *a, *b).0) <= s.width * 0.5 => s.top,
                _ => return,
            };
            if z <= limit && z > best.0 {
                best = (z, Some(i));
            }
        });
        best
    }

    /// whether the straight line from a to b at heights za..zb passes no solid that blocks sight
    /// (buildings always; barriers and things that light does not pass); returns the share of the
    /// view left (1 clear, 0 blocked). Uses DDA grid traversal with early exit on opaque hits.
    pub fn clear(&self, a: Pt, za: f64, b: Pt, zb: f64, ignore: Option<usize>) -> f64 {
        self.clear_pair(a, za, b, zb, zb, ignore).0
    }

    /// single-pass DDA visibility along the same XY segment to two target heights `zb1` and `zb2`
    /// (e.g. target top and mid-body). Shares all 2D cell traversal and segment-crossing work.
    pub fn clear_pair(&self, a: Pt, za: f64, b: Pt, zb1: f64, zb2: f64, ignore: Option<usize>) -> (f64, f64) {
        let two = zb1 != zb2;
        let mut left1 = 1.0;
        let mut left2 = if two { 1.0 } else { 0.0 };
        let mut seen1: Vec<usize> = Vec::new();
        let mut seen2: Vec<usize> = Vec::new();
        let (ax0, ax1) = (a[0].min(b[0]), a[0].max(b[0]));
        let (ay0, ay1) = (a[1].min(b[1]), a[1].max(b[1]));
        let (z_lo, z_hi) = (za.min(zb1).min(zb2), za.max(zb1).max(zb2));
        let test = |i: usize, left1: &mut f64, left2: &mut f64, seen1: &mut Vec<usize>, seen2: &mut Vec<usize>| -> bool {
            let s = self.get(i);
            if Some(i) == ignore || s.see_through >= 1.0 {
                return false;
            }
            let top = if matches!(s.owner, Owner::Building(_)) { s.ridge } else { s.top };
            if z_lo >= top || z_hi <= s.base {
                return false;
            }
            let bb = s.bb;
            if bb[2] < ax0 || bb[0] > ax1 || bb[3] < ay0 || bb[1] > ay1 {
                return false;
            }
            let cross = match &s.form {
                Form::Ring { ring, .. } => {
                    let n = ring.len();
                    (0..n).find_map(|k| geom::seg_cross(a, b, ring[k], ring[(k + 1) % n]).map(|x| x.0))
                }
                Form::Line { a: p, b: q, .. } => geom::seg_cross(a, b, *p, *q).map(|x| x.0),
                Form::Disc { c, r } => {
                    let (q, t) = geom::seg_closest(*c, a, b);
                    let dx = q[0] - c[0];
                    let dy = q[1] - c[1];
                    (dx * dx + dy * dy < r * r && t > 0.0 && t < 1.0).then_some(t)
                }
            };
            if let Some(t) = cross {
                if *left1 > 0.0 {
                    let z1 = za + (zb1 - za) * t;
                    if z1 < top && z1 > s.base {
                        if s.see_through <= 0.0 {
                            *left1 = 0.0;
                        } else if !seen1.contains(&i) {
                            seen1.push(i);
                            *left1 *= s.see_through;
                        }
                    }
                }
                if two && *left2 > 0.0 {
                    let z2 = za + (zb2 - za) * t;
                    if z2 < top && z2 > s.base {
                        if s.see_through <= 0.0 {
                            *left2 = 0.0;
                        } else if !seen2.contains(&i) {
                            seen2.push(i);
                            *left2 *= s.see_through;
                        }
                    }
                }
                return *left1 == 0.0 && *left2 == 0.0;
            }
            false
        };
        // check dynamic solids (usually 0..a few vehicles) first
        let base = self.list.len();
        for k in 0..self.dynamic.len() {
            if test(base + k, &mut left1, &mut left2, &mut seen1, &mut seen2) {
                return (0.0, 0.0);
            }
        }
        // 2D DDA across the static grid from a to b
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let (sx, sy) = self.cell_of(a);
        let (ex, ey) = self.cell_of(b);
        let (mut gx, mut gy) = (sx as i64, sy as i64);
        let (tex, tey) = (ex as i64, ey as i64);
        let step_x: i64 = if dx > 0.0 { 1 } else if dx < 0.0 { -1 } else { 0 };
        let step_y: i64 = if dy > 0.0 { 1 } else if dy < 0.0 { -1 } else { 0 };
        let mut t_max_x = if step_x > 0 {
            ((self.origin[0] + (gx + 1) as f64 * self.cell) - a[0]) / dx
        } else if step_x < 0 {
            ((self.origin[0] + gx as f64 * self.cell) - a[0]) / dx
        } else {
            f64::INFINITY
        };
        let mut t_max_y = if step_y > 0 {
            ((self.origin[1] + (gy + 1) as f64 * self.cell) - a[1]) / dy
        } else if step_y < 0 {
            ((self.origin[1] + gy as f64 * self.cell) - a[1]) / dy
        } else {
            f64::INFINITY
        };
        let t_delta_x = if step_x != 0 { (self.cell / dx).abs() } else { f64::INFINITY };
        let t_delta_y = if step_y != 0 { (self.cell / dy).abs() } else { f64::INFINITY };
        let max_steps = ((tex - gx).abs() + (tey - gy).abs()) as usize + 2;
        for _ in 0..max_steps {
            if gx >= 0 && gy >= 0 && (gx as usize) < self.n[0] && (gy as usize) < self.n[1] {
                for &idx in self.sight_slice(gy as usize * self.n[0] + gx as usize) {
                    if test(idx as usize, &mut left1, &mut left2, &mut seen1, &mut seen2) {
                        return (0.0, 0.0);
                    }
                }
            }
            if gx == tex && gy == tey {
                break;
            }
            if t_max_x < t_max_y {
                t_max_x += t_delta_x;
                gx += step_x;
            } else if t_max_y < t_max_x {
                t_max_y += t_delta_y;
                gy += step_y;
            } else {
                for &(cx, cy) in &[(gx + step_x, gy), (gx, gy + step_y)] {
                    if cx >= 0 && cy >= 0 && (cx as usize) < self.n[0] && (cy as usize) < self.n[1] {
                        for &idx in self.sight_slice(cy as usize * self.n[0] + cx as usize) {
                            if test(idx as usize, &mut left1, &mut left2, &mut seen1, &mut seen2) {
                                return (0.0, 0.0);
                            }
                        }
                    }
                }
                t_max_x += t_delta_x;
                t_max_y += t_delta_y;
                gx += step_x;
                gy += step_y;
            }
        }
        (left1, if two { left2 } else { left1 })
    }
}
