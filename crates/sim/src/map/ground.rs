use super::surface::{Feature, Frame};
use super::{dist_to_boundary, point_in_polygon, AreaKind, Edge, MapData, Vec2, Way, WayKind, YardKind, RAIL_MIN_WIDTH};
use std::collections::BTreeMap;

pub const GRASS_TOP: f32 = 0.016;
pub const KERB_M: f32 = 0.12;
pub const BANK_M: f32 = 0.9;
const CAMBER: f32 = 0.025;
const CROWN_M: f32 = 3.5;
const HUMP_M: f32 = 0.08;
const HUMP_RAMP_M: f32 = 0.9;
const RAMP_M: f32 = 1.1;
const FLARE_M: f32 = 0.5;
const CORNER_RAMP_M: f32 = 0.75;
const RAMP_SLACK_M: f32 = 0.2;
const NODE_M: f32 = 0.6;
const STEEP: f32 = 0.22;
const FLIGHT_M: (f32, f32) = (1.2, 3.5);
const RISER_M: f32 = 0.17;
const LANDING_M: f32 = 0.4;
const NOSING_M: f32 = 0.06;
const STRAIGHT: f32 = 0.985;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cover {
    Open,
    Park,
    Field,
    Wood,
    Grass,
    Planting,
    Bare,
    Yard,
    Pitch,
    Playground,
    Paved,
    Bank,
    Bed,
    Patio,
    Path,
    Drive,
    Stair,
    Rail,
    Footway,
    Sidewalk,
    Alley,
    Cycleway,
    Bay,
    Hump,
    Carriageway,
    Street,
    Wetland,
}

impl Cover {
    pub fn soft(self) -> bool {
        matches!(self, Cover::Open | Cover::Yard | Cover::Park | Cover::Field | Cover::Wetland | Cover::Wood | Cover::Grass | Cover::Planting | Cover::Bare | Cover::Bank | Cover::Bed)
    }
    pub fn carriageway(self) -> bool {
        matches!(self, Cover::Street | Cover::Alley | Cover::Cycleway | Cover::Bay | Cover::Hump | Cover::Carriageway)
    }
    pub fn walkway(self) -> bool {
        matches!(self, Cover::Sidewalk | Cover::Footway | Cover::Path | Cover::Stair)
    }
    fn of(kind: AreaKind) -> Cover {
        match kind {
            AreaKind::Yard => Cover::Yard,
            AreaKind::Park => Cover::Park,
            AreaKind::Wetland => Cover::Wetland,
            AreaKind::Field => Cover::Field,
            AreaKind::Wood => Cover::Wood,
            AreaKind::Paved | AreaKind::CarPark | AreaKind::Apron => Cover::Paved,
            AreaKind::Water => Cover::Bank,
            AreaKind::Carriageway => Cover::Carriageway,
            AreaKind::Bay => Cover::Bay,
            AreaKind::Cycleway => Cover::Cycleway,
            AreaKind::Footway | AreaKind::Forecourt => Cover::Footway,
            AreaKind::Hump => Cover::Hump,
            AreaKind::Grass => Cover::Grass,
            AreaKind::Planting | AreaKind::Pit => Cover::Planting,
            AreaKind::Bare => Cover::Bare,
            AreaKind::Pitch => Cover::Pitch,
            AreaKind::Playground => Cover::Playground,
        }
    }
    fn tier(self) -> u8 {
        match self {
            Cover::Open => 0,
            Cover::Park | Cover::Field | Cover::Wetland | Cover::Wood | Cover::Grass | Cover::Planting | Cover::Bare | Cover::Yard | Cover::Pitch | Cover::Playground => 1,
            c => c as u8,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ground {
    pub cover: Cover,
    pub of: u32,
    pub lift: f32,
}

type WayId = (WayKind, u32);

#[derive(Clone, Copy, Debug)]
pub(super) struct Corner {
    centre: Vec2,
    radius: f32,
    from: Vec2,
    to: Vec2,
    way: WayId,
    edge: Edge,
    ramp: bool,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Head {
    pub at: Vec2,
    pub radius: f32,
    way: WayId,
    edge: Edge,
}

impl Head {
    pub fn reach(&self) -> f32 {
        self.radius + self.edge.reach()
    }
}

#[derive(Debug, Default)]
pub(super) struct Streets {
    pub corners: Vec<Corner>,
    pub heads: Vec<Head>,
}

struct Arm {
    dir: Vec2,
    len: f32,
    way: WayId,
    half: f32,
}

impl Arm {
    fn along(way: WayId, w: &Way, from: Vec2, ahead: impl Iterator<Item = Vec2>) -> Option<Arm> {
        let mut arm: Option<Arm> = None;
        let mut at = from;
        for f in ahead.filter_map(|q| { let f = Frame::new(at, q); at = q; f }) {
            let a = arm.get_or_insert(Arm { dir: Vec2::new(f.ux, f.uy), len: 0.0, way, half: w.width * 0.5 });
            if a.dir.x * f.ux + a.dir.y * f.uy < STRAIGHT { break }
            a.len += f.len;
        }
        arm
    }
}

impl Streets {
    pub fn build(map: &MapData) -> Streets {
        let mut out = Streets::default();
        let key = |p: Vec2| ((p.x / NODE_M).round() as i32, (p.y / NODE_M).round() as i32);
        let mut nodes: BTreeMap<(i32, i32), (Vec2, Vec<Arm>)> = BTreeMap::new();
        let ways: Vec<(WayId, &Way)> = [WayKind::Road, WayKind::Alley].into_iter().flat_map(|k| map.ways(k).iter().enumerate().map(move |(i, w)| ((k, i as u32), w))).filter(|(_, w)| w.drawn && !w.is_bridge()).collect();
        for &(way, w) in &ways {
            for (j, &p) in w.points.iter().enumerate() {
                let arms = &mut nodes.entry(key(p)).or_insert((p, Vec::new())).1;
                arms.extend(Arm::along(way, w, p, w.points[j + 1..].iter().copied()));
                arms.extend(Arm::along(way, w, p, w.points[..j].iter().rev().copied()));
            }
            for (at, radius) in [(w.points[0], w.turn_start_m), (w.points[w.points.len() - 1], w.turn_end_m)] {
                if radius > 0.0 { out.heads.push(Head { at, radius, way, edge: w.edges[0].max(w.edges[1]) }); }
            }
        }
        for &(way, w) in &ways {
            for end in [w.points[0], w.points[w.points.len() - 1]] {
                let Some((_, arms)) = nodes.get_mut(&key(end)).filter(|n| n.1.len() == 1) else { continue };
                for &(other, o) in ways.iter().filter(|o| o.0 != way) {
                    for (i, f) in o.points.windows(2).enumerate().filter_map(|(i, s)| Some((i, Frame::new(s[0], s[1])?))) {
                        let (t, lat) = f.local(end);
                        if t <= NODE_M || t >= f.len - NODE_M || lat.abs() > o.width * 0.5 + 0.5 { continue }
                        arms.extend(Arm::along(other, o, end, o.points[i + 1..].iter().copied()));
                        arms.extend(Arm::along(other, o, end, o.points[..=i].iter().rev().copied()));
                    }
                }
            }
        }
        for (at, mut arms) in nodes.into_values().filter(|n| n.1.len() > 1) {
            arms.sort_by(|a, b| b.half.total_cmp(&a.half));
            let w = &map.ways(arms[1].way.0)[arms[1].way.1 as usize];
            out.heads.push(Head { at, radius: arms[1].half, way: arms[1].way, edge: Edge { kerb_m: w.edges[0].kerb_m.max(w.edges[1].kerb_m), ..Edge::default() } });
            if arms.len() < 3 { continue }
            arms.sort_by(|a, b| a.dir.y.atan2(a.dir.x).total_cmp(&b.dir.y.atan2(b.dir.x)));
            for i in 0..arms.len() {
                out.corners.extend(Corner::between(map, at, &arms[i], &arms[(i + 1) % arms.len()]));
            }
        }
        out
    }
}

impl Corner {
    fn between(map: &MapData, at: Vec2, a: &Arm, b: &Arm) -> Option<Corner> {
        let gap = (b.dir.y.atan2(b.dir.x) - a.dir.y.atan2(a.dir.x)).rem_euclid(std::f32::consts::TAU);
        if !(0.45..2.9).contains(&gap) { return None }
        let (wa, wb) = (&map.ways(a.way.0)[a.way.1 as usize], &map.ways(b.way.0)[b.way.1 as usize]);
        let minor = |w: &Way, k: WayKind| w.service || w.unpaved || k == WayKind::Alley;
        let (sin, cos) = gap.sin_cos();
        let (reach_a, reach_b) = ((b.half + a.half * cos) / sin, (a.half + b.half * cos) / sin);
        let spare = (a.len - reach_a).min(b.len - reach_b) * 0.8;
        let tan = (gap * 0.5).tan();
        let small = minor(wa, a.way.0) || minor(wb, b.way.0);
        let radius = (if small { 2.5_f32 } else { 5.0 }).min(spare * tan);
        if radius < 0.4 { return None }
        let on = |arm: &Arm, reach: f32, side: f32| Vec2::new(at.x + arm.dir.x * reach - arm.dir.y * arm.half * side, at.y + arm.dir.y * reach + arm.dir.x * arm.half * side);
        let (from, to) = (on(a, reach_a + radius / tan, 1.0), on(b, reach_b + radius / tan, -1.0));
        let walk = |w: &Way, arm: &Arm, left: bool| {
            let forward = w.points.windows(2).filter_map(|s| Frame::new(s[0], s[1])).any(|f| f.ux * arm.dir.x + f.uy * arm.dir.y > 0.99 && { let (s, lat) = f.local(at); lat.abs() < NODE_M * 1.5 && s > -NODE_M * 1.5 && s < f.len - NODE_M * 0.5 });
            let e = w.edge(forward == left);
            Edge { verge_m: 0.0, walk_m: if e.walk_m > 0.0 { e.reach() } else { 0.0 }, ..e }
        };
        let (la, lb) = (walk(wa, a, true), walk(wb, b, false));
        if small && (minor(wa, a.way.0) && lb.walk_m > 0.0 || minor(wb, b.way.0) && la.walk_m > 0.0) { return None }
        Some(Corner {
            centre: Vec2::new(from.x - a.dir.y * radius, from.y + a.dir.x * radius),
            radius,
            from,
            to,
            way: if minor(wa, a.way.0) { b.way } else { a.way },
            edge: Edge { kerb_m: if la.kerb_m.min(lb.kerb_m) > 0.0 { la.kerb_m.max(lb.kerb_m) } else { 0.0 }, ..la.max(lb) },
            ramp: la.walk_m.min(lb.walk_m) > 0.0 && !small,
        })
    }

    pub fn bounds(&self) -> [Vec2; 3] {
        [self.from, self.to, Vec2::new(self.from.x + self.to.x - self.centre.x, self.from.y + self.to.y - self.centre.y)]
    }

    fn rel(&self, p: Vec2) -> Vec2 {
        Vec2::new(p.x - self.centre.x, p.y - self.centre.y)
    }

    fn depth(&self, p: Vec2) -> Option<f32> {
        let (u, v, q) = (self.rel(self.from), self.rel(self.to), self.rel(p));
        let cross = |a: Vec2, b: Vec2| a.x * b.y - a.y * b.x;
        let dot = |a: Vec2, b: Vec2| a.x * b.x + a.y * b.y;
        let turn = cross(u, v).signum();
        let r2 = self.radius * self.radius + 1e-3;
        (cross(u, q) * turn >= 0.0 && cross(q, v) * turn >= 0.0 && dot(q, u) <= r2 && dot(q, v) <= r2).then(|| self.radius - q.x.hypot(q.y))
    }

    fn ramp(&self, p: Vec2) -> f32 {
        if !self.ramp { return 0.0 }
        let (m, q) = (self.rel(Vec2::new((self.from.x + self.to.x) * 0.5, (self.from.y + self.to.y) * 0.5)), self.rel(p));
        let arc = (m.x * q.y - m.y * q.x).atan2(m.x * q.x + m.y * q.y).abs() * self.radius;
        1.0 - ((arc - CORNER_RAMP_M) / FLARE_M).clamp(0.0, 1.0)
    }
}

#[derive(Clone, Copy)]
struct Beside {
    way: WayId,
    d: f32,
    edge: Edge,
    along: Vec2,
}

struct Carriage {
    inside: Option<(u32, f32, Cover, u32)>,
    walk: Option<(u32, u32)>,
    pit: Option<u32>,
    fall: f32,
    along: Option<(f32, Vec2)>,
    edge: f32,
    depth: f32,
    ramp: f32,
    hump: f32,
}

impl Carriage {
    fn meet(&mut self, rank: u32, d: f32, kerb: f32, cover: Cover, of: u32) {
        if d <= 0.0 && self.inside.is_none_or(|(r, best, ..)| rank < r || rank == r && d < best) { self.inside = Some((rank, d, cover, of)); }
        self.edge = self.edge.min(d);
        self.fall = self.fall.max(kerb * (1.0 - (d / RAMP_M).clamp(0.0, 1.0)));
    }

    fn pave(&mut self, rank: u32, way: u32) {
        if self.walk.is_none_or(|w| rank < w.0) { self.walk = Some((rank, way)); }
    }

    fn bed(&self) -> f32 {
        self.hump - self.fall + CAMBER * self.depth.clamp(0.0, CROWN_M)
    }
}

impl MapData {
    fn rank(&self, way: WayId) -> u32 {
        u32::from(self.ways(way.0)[way.1 as usize].service) + 2 * u32::from(way.0 == WayKind::Alley)
    }

    fn carriage(&self, p: Vec2) -> Carriage {
        let mut c = Carriage { inside: None, walk: None, pit: None, fall: 0.0, along: None, edge: f32::MAX, depth: 0.0, ramp: 0.0, hump: 0.0 };
        if !self.near_street(p) { return c }
        let streets = self.streets();
        let mut near: Vec<(f32, Beside)> = Vec::new();
        let cover = |way: WayId| if way.0 == WayKind::Alley { Cover::Alley } else { Cover::Street };
        self.each_feature(p, &mut |ft| match ft {
            Feature::Seg { kind: kind @ (WayKind::Road | WayKind::Alley), way, seg } => {
                let w = &self.ways(kind)[way as usize];
                if w.is_bridge() || !w.drawn { return }
                let Some(f) = Frame::new(w.points[seg as usize], w.points[seg as usize + 1]) else { return };
                let (s, lat) = f.local(p);
                let over = (-s).max(s - f.len).max(0.0);
                if s < 0.0 && seg == 0 || s > f.len && seg as usize + 2 == w.points.len() { return }
                let off = lat.hypot(over);
                let here = Beside { way: (kind, way), d: off - w.width * 0.5, edge: w.edge(lat >= 0.0), along: Vec2::new(f.ux, f.uy) };
                match near.iter_mut().find(|n| n.1.way == here.way) {
                    Some(n) if off < n.0 => *n = (off, here),
                    Some(_) => {}
                    None => near.push((off, here)),
                }
            }
            Feature::Corner(i) => {
                let k = &streets.corners[i as usize];
                let Some(d) = k.depth(p) else { return };
                c.meet(self.rank(k.way), d, k.edge.kerb_m, cover(k.way), k.way.1);
                if d > 0.0 && k.edge.holds(d) && k.way.0 == WayKind::Road { c.pave(0, k.way.1); }
                if d > -RAMP_SLACK_M { c.ramp = c.ramp.max(k.ramp(p)); }
            }
            Feature::Head(i) => {
                let k = &streets.heads[i as usize];
                let d = (p.x - k.at.x).hypot(p.y - k.at.y) - k.radius;
                c.meet(self.rank(k.way), d, k.edge.kerb_m, cover(k.way), k.way.1);
                if k.edge.kerb_m > 0.0 { c.depth = c.depth.max(-d); }
                if d > 0.0 && k.edge.holds(d) && k.way.0 == WayKind::Road { c.pave(0, k.way.1); }
            }
            Feature::Area(i) => {
                let a = &self.areas[i as usize];
                if a.kind == AreaKind::Pit && a.contains(p) { c.pit = Some(i); }
                if !a.kind.carriage() { return }
                let edge = a.edge_distance(p);
                let d = if a.contains(p) { -edge } else { edge };
                c.meet(u32::from(a.kind == AreaKind::Carriageway), d, self.kerb_m, Cover::of(a.kind), i);
                c.depth = c.depth.max(-d);
                if a.kind == AreaKind::Hump { c.hump = c.hump.max(HUMP_M * (-d / HUMP_RAMP_M).clamp(0.0, 1.0)); }
            }
            _ => {}
        });
        for (_, b) in &near {
            let rank = self.rank(b.way);
            c.meet(rank, b.d, b.edge.kerb_m, cover(b.way), b.way.1);
            if b.edge.kerb_m > 0.0 { c.depth = c.depth.max(-b.d); }
            if c.along.is_none_or(|(best, _)| b.d < best) { c.along = Some((b.d, b.along)); }
            if b.d > 0.0 && b.edge.holds(b.d) { c.pave(rank, b.way.1); }
        }
        if let Some(i) = c.pit {
            c.edge = self.areas[i as usize].edge_distance(p);
            (c.inside, c.walk) = (None, None);
        }
        if c.walk.is_some_and(|w| c.inside.is_some_and(|i| w.0 < i.0)) && c.inside.is_some_and(|i| matches!(i.2, Cover::Street | Cover::Alley)) { c.inside = None; }
        c
    }

    fn dropped(&self, p: Vec2, along: Option<Vec2>) -> f32 {
        let near = |d: f32| 1.0 - (d / FLARE_M).clamp(0.0, 1.0);
        let mut t = 0.0_f32;
        self.each_feature(p, &mut |ft| match ft {
            Feature::Yard(i) if self.yard_objects[i as usize].kind == YardKind::Driveway => {
                let o = &self.yard_objects[i as usize].outline;
                t = t.max(if point_in_polygon(p, o) { 1.0 } else { near(dist_to_boundary(o, p)) });
            }
            Feature::Seg { kind: WayKind::Path, way, seg } => {
                let w = &self.paths[way as usize];
                let Some(f) = Frame::new(w.points[seg as usize], w.points[seg as usize + 1]).filter(|_| !w.is_bridge()) else { return };
                let (s, lat) = f.local(p);
                if s > -RAMP_M && s < f.len + RAMP_M && along.is_none_or(|u| (u.x * f.ux + u.y * f.uy).abs() < 0.75) { t = t.max(near(lat.abs() - w.width * 0.5)); }
            }
            Feature::Seg { kind: kind @ (WayKind::Road | WayKind::Alley), way, seg } => {
                let w = &self.ways(kind)[way as usize];
                if !(w.service || kind == WayKind::Alley) || w.is_bridge() || !w.drawn { return }
                let Some(f) = Frame::new(w.points[seg as usize], w.points[seg as usize + 1]) else { return };
                let (s, lat) = f.local(p);
                if s > -RAMP_M && s < f.len + RAMP_M && along.is_none_or(|u| (u.x * f.ux + u.y * f.uy).abs() < 0.75) { t = t.max(near(lat.abs() - w.width * 0.5)); }
            }
            Feature::Crossing(i) => {
                let x = &self.crossings[i as usize];
                let (dx, dy) = (p.x - x.at.x, p.y - x.at.y);
                if (dy * x.along.x - dx * x.along.y).abs() < x.width * 0.5 + RAMP_M * 2.0 { t = t.max(near((dx * x.along.x + dy * x.along.y).abs() - 1.5)); }
            }
            _ => {}
        });
        t
    }

    fn settle(&self, p: Vec2, c: &Carriage) -> f32 {
        match c.inside {
            Some(_) => c.bed(),
            None if c.fall == 0.0 => 0.0,
            None => -c.fall * c.ramp.max(self.dropped(p, c.along.map(|a| a.1))),
        }
    }

    pub fn street_lift(&self, p: Vec2) -> f32 {
        self.settle(p, &self.carriage(p))
    }

    pub fn bed_lift(&self, p: Vec2) -> f32 {
        self.carriage(p).bed()
    }

    pub fn kerb_edge(&self, p: Vec2) -> f32 {
        self.carriage(p).edge
    }

    pub fn kerb_lift(&self, p: Vec2) -> f32 {
        self.settle(p, &Carriage { inside: None, ..self.carriage(p) })
    }

    pub fn stair_lift(&self, way: u32, p: Vec2) -> f32 {
        let w = &self.paths[way as usize];
        let frames = w.points.windows(2).filter_map(|s| Frame::new(s[0], s[1])).map(|f| { let (s, lat) = f.local(p); (lat.abs().max(-s).max(s - f.len), f.at(s.clamp(0.0, f.len))) });
        let axis = frames.min_by(|a, b| a.0.total_cmp(&b.0)).map_or(p, |f| f.1);
        if [w.points[0], w.points[w.points.len() - 1]].iter().any(|e| (e.x - axis.x).hypot(e.y - axis.y) < LANDING_M) { return 0.0 }
        let z = self.terrain_height(axis) / RISER_M;
        let run = (z - z.floor()) / (NOSING_M / RISER_M * STEEP);
        (z.floor() + run.min(1.0)) * RISER_M - self.terrain_height(p)
    }

    fn stepped(&self, way: u32, p: Vec2) -> bool {
        let w = &self.paths[way as usize];
        w.points.windows(2).filter_map(|s| Frame::new(s[0], s[1])).any(|f| {
            let (s, lat) = f.local(p);
            let reach = (f.len * 0.25).clamp(FLIGHT_M.0, FLIGHT_M.1);
            let end = |s: f32| self.terrain_height(f.at(s));
            lat.abs() <= w.width * 0.5 && (0.0..=f.len).contains(&s) && (end((s + reach).min(f.len)) - end((s - reach).max(0.0))).abs() > STEEP * reach * 2.0
        })
    }

    pub fn footing(&self, p: Vec2) -> Ground {
        let c = self.carriage(p);
        let lift = self.settle(p, &c);
        let ground = |cover: Cover, of: u32| Ground { cover, of, lift: lift + if cover.soft() { GRASS_TOP } else { 0.0 } };
        if let Some((_, _, cover, of)) = c.inside { return ground(cover, of) }
        if let Some((_, way)) = c.walk { return ground(Cover::Sidewalk, way) }
        let mut best = (Cover::Open, 0);
        let (mut pit, mut apron) = (None, None);
        self.each_feature(p, &mut |ft| {
            let found = match ft {
                Feature::Yard(i) => match self.yard_objects[i as usize].kind { YardKind::Driveway => (Cover::Drive, i), YardKind::Patio => (Cover::Patio, i), YardKind::GardenBed => (Cover::Bed, i), _ => return },
                Feature::Seg { kind: WayKind::Path, way, .. } => (Cover::Path, way),
                Feature::Seg { kind: WayKind::Rail, way, .. } => (Cover::Rail, way),
                Feature::Area(i) if !self.areas[i as usize].kind.carriage() => (Cover::of(self.areas[i as usize].kind), i),
                _ => return,
            };
            if found.0.tier() < best.0.tier() && found.0 != Cover::Path && found.0 != Cover::Planting { return }
            let hit = match ft {
                Feature::Yard(i) => point_in_polygon(p, &self.yard_objects[i as usize].outline),
                Feature::Seg { kind, way, seg } => {
                    let w = &self.ways(kind)[way as usize];
                    let half = if kind == WayKind::Rail { w.width.max(RAIL_MIN_WIDTH) } else { w.width } * 0.5;
                    let (a, b) = (w.points[seg as usize], w.points[seg as usize + 1]);
                    let cut = Frame::new(a, b).is_some_and(|f| { let s = f.local(p).0; seg == 0 && s < -0.02 || seg as usize + 2 == w.points.len() && s > f.len + 0.02 });
                    w.drawn && !w.is_bridge() && !cut && super::dist_seg(p, a, b) <= half
                }
                Feature::Area(i) => {
                    let a = &self.areas[i as usize];
                    a.contains(p) || found.0 == Cover::Bank && a.edge_distance(p) < BANK_M
                }
                _ => false,
            };
            if !hit { return }
            if let Feature::Area(i) = ft { match self.areas[i as usize].kind { AreaKind::Pit => pit = Some(i), AreaKind::Apron => { apron = Some(i); return } _ => {} } }
            let found = if found.0 == Cover::Path && self.stepped(found.1, p) { (Cover::Stair, found.1) } else { found };
            if found.0.tier() >= best.0.tier() { best = found; }
        });
        if let Some(i) = pit { return ground(Cover::Planting, i) }
        if let (Cover::Open, Some(i)) = (best.0, apron) { return ground(Cover::Paved, i) }
        if best.0 == Cover::Stair { return Ground { cover: Cover::Stair, of: best.1, lift: self.stair_lift(best.1, p) } }
        ground(best.0, best.1)
    }
}
