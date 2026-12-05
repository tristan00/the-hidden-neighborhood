use area::geom::{bbox, nearest_on_polyline, ring_offsets, seg_intersect};
use area::grid::SpatialGrid;
use area::FixtureKind;
use crate::{plots, streets};
use sim::map::{dist_seg, dist_to_boundary, dist_to_way, point_in_polygon, prop_yaw, FootAccess, MapData, PropKind, Source, Vec2, YardKind};

const DEEP_M: f32 = 0.06;
const DOOR_HALF_M: f32 = 0.55;
const DOOR_AHEAD_M: f32 = 1.3;
const BIN_M: f32 = 8.0;
const SLOPE_M: f32 = 0.35;
const RINGS: usize = 12;
const RING_M: f32 = 0.35;
const BUILD_OUT_M: f32 = 2.0;
const MIN_CROWN_M: f32 = 3.0;
const MAX_CROWN_M: f32 = 6.0;
const TREE_STEP_M: f32 = 0.4;
const LANE_M: f32 = 1.6;
const MEDIAN_M: f32 = 2.0;
const PIT_HALF_M: f32 = 0.65;
const PASS_M: f32 = 2.5;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Fault {
    Building,
    Carriageway,
    WalkingLine,
    Door,
    Fence,
    Object,
    Slope,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Of {
    Prop(usize),
    Yard(usize),
}

#[derive(Clone)]
pub struct Solid {
    pub at: Vec2,
    pub outline: Vec<Vec2>,
    pub what: String,
    pub of: Of,
    pub made: bool,
    pub car: bool,
    pub gate: bool,
    pub tree: bool,
    in_road: bool,
}

struct Stood {
    at: Vec2,
    core: Vec<Vec2>,
    lo: Vec2,
    hi: Vec2,
    of: Of,
    tree: bool,
}

pub struct Site<'a> {
    m: &'a MapData,
    stood: Vec<Stood>,
    solids: SpatialGrid<usize>,
    doors: SpatialGrid<(Vec2, Vec2, Vec2)>,
    fences: SpatialGrid<(Vec2, Vec2)>,
    buildings: SpatialGrid<usize>,
    roads: SpatialGrid<usize>,
    paths: SpatialGrid<usize>,
    lots: SpatialGrid<usize>,
}

fn inset(o: &[Vec2], c: Vec2) -> Vec<Vec2> {
    o.iter().map(|&p| {
        let l = p.dist(c).max(1e-3);
        let k = ((l - DEEP_M.min(l * 0.35)) / l).max(0.5);
        c + (p - c) * k
    }).collect()
}

pub fn solids(m: &MapData) -> Vec<Solid> {
    let mut out = Vec::new();
    for (i, p) in m.props.iter().enumerate() {
        let tree = p.kind == PropKind::Tree;
        let (l, w) = match p.kind {
            PropKind::Tree => (0.4, 0.4),
            PropKind::Hedge | PropKind::Fixture(FixtureKind::Manhole) | PropKind::ExhaustVent | PropKind::FallenLog | PropKind::RockPile | PropKind::Burrow => continue,
            _ => match m.prop_size(i) { Some((l, w, _)) => (l, w), None => continue },
        };
        let yaw = m.facing_of(p.pos).map_or_else(|| prop_yaw(p.pos), |f| f.x.atan2(-f.y));
        let (c, s) = (yaw.cos(), yaw.sin());
        let outline = [(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)].map(|(a, b)| Vec2::new(p.pos.x + c * l * a + s * w * b, p.pos.y + s * l * a - c * w * b)).to_vec();
        let recorded = m.detail_of(i).is_some_and(|d| d.text.is_some() || d.height_m.is_some() || d.recorded) || tree && m.trees.iter().any(|t| t.prop as usize == i && t.source != Source::Generated);
        let gate = matches!(p.kind, PropKind::Fixture(FixtureKind::Gate | FixtureKind::LiftGate | FixtureKind::CycleBarrier | FixtureKind::Bollard));
        out.push(Solid { at: p.pos, outline, what: format!("{:?}", p.kind), of: Of::Prop(i), made: !recorded, car: false, gate, tree, in_road: gate });
    }
    for (i, y) in m.yard_objects.iter().enumerate().filter(|(_, y)| y.kind.is_ground_obstacle()) {
        let car = y.kind == YardKind::Car;
        out.push(Solid { at: plots::centroid(&y.outline), outline: y.outline.clone(), what: format!("{:?}", y.kind), of: Of::Yard(i), made: y.source == Source::Generated, car, gate: false, tree: false, in_road: car });
    }
    out
}

pub fn sections(m: &MapData) -> impl Iterator<Item = (&sim::map::Way, Vec2, Vec2)> {
    m.roads.iter().filter(|w| w.drawn && !w.service && !w.is_bridge()).flat_map(|w| {
        let total = w.along_to(w.points.len() - 1);
        (1..).map(|k| k as f32 * 3.0).take_while(move |s| *s < total).map(move |s| { let (q, u) = w.at(s); (w, q, u) })
    })
}

pub fn tight(m: &MapData) -> Vec<Vec2> {
    let all = solids(m);
    sections(m).filter(|(w, q, u)| {
        let near: Vec<&Solid> = all.iter().filter(|c| c.at.dist(*q) < 12.0).collect();
        let (mut free, mut best, mut d) = (0.0_f32, 0.0_f32, -w.width * 0.5);
        while d <= w.width * 0.5 {
            let p = *q + u.perp() * d;
            if near.iter().any(|c| point_in_polygon(p, &c.outline)) { free = 0.0 } else { free += 0.2; best = best.max(free) }
            d += 0.2;
        }
        best < PASS_M.min(w.width - 0.3)
    }).map(|s| s.1).collect()
}

fn any_in_rect<T: Copy>(grid: &SpatialGrid<T>, lo: Vec2, hi: Vec2, mut pred: impl FnMut(T) -> bool) -> bool {
    let mut hit = false;
    grid.query_rect(lo, hi, |item| if !hit && pred(item) { hit = true; });
    hit
}

impl<'a> Site<'a> {
    pub fn new(m: &'a MapData) -> Site<'a> {
        let (w, h) = (m.width.max(1.0), m.height.max(1.0));
        let mut s = Site {
            m,
            stood: Vec::new(),
            solids: SpatialGrid::from_size(w, h, BIN_M),
            doors: SpatialGrid::from_size(w, h, BIN_M),
            fences: SpatialGrid::from_size(w, h, BIN_M),
            buildings: SpatialGrid::from_size(w, h, BIN_M),
            roads: SpatialGrid::from_size(w, h, BIN_M),
            paths: SpatialGrid::from_size(w, h, BIN_M),
            lots: SpatialGrid::from_size(w, h, BIN_M),
        };
        for f in m.buildings.iter().filter(|b| plots::is_home(b)).filter_map(|b| plots::Frame::of(m, b)) {
            s.doors.insert_point(f.at, (f.at, f.along, f.out));
        }
        for seg in m.fences.iter().flat_map(|f| f.points.windows(2)) {
            s.fences.insert_segment(seg[0], seg[1], 0.0, (seg[0], seg[1]));
        }
        for (i, b) in m.buildings.iter().enumerate() {
            let (lo, hi) = bbox(&b.footprint);
            s.buildings.insert_rect(lo, hi, i);
        }
        for (i, r) in m.roads.iter().enumerate().filter(|(_, r)| r.drawn) {
            let pad = r.outer_half() + 0.5;
            for seg in r.points.windows(2) {
                s.roads.insert_segment(seg[0], seg[1], pad, i);
            }
        }
        for (i, p) in m.paths.iter().enumerate().filter(|(_, p)| p.foot_access != Some(FootAccess::Private)) {
            let pad = p.width * 0.5;
            for seg in p.points.windows(2) {
                s.paths.insert_segment(seg[0], seg[1], pad, i);
            }
        }
        for (i, l) in m.lots.iter().enumerate().filter(|(_, l)| l.residential) {
            let (lo, hi) = bbox(&l.outline);
            s.lots.insert_rect(lo, hi, i);
        }
        s
    }

    pub fn lot(&self, p: Vec2) -> Option<usize> {
        self.lots.cells[self.lots.bounds.slot(p)].iter().copied().find(|&i| point_in_polygon(p, &self.m.lots[i].outline))
    }

    pub fn stand(&mut self, s: &Solid) {
        let idx = self.stood.len();
        let core = inset(&s.outline, s.at);
        let (lo, hi) = bbox(&core);
        let lo = Vec2::new(lo.x.min(s.at.x), lo.y.min(s.at.y));
        let hi = Vec2::new(hi.x.max(s.at.x), hi.y.max(s.at.y));
        self.stood.push(Stood { at: s.at, core, lo, hi, of: s.of, tree: s.tree });
        self.solids.insert_rect(lo, hi, idx);
    }

    pub fn fault(&self, s: &Solid) -> Option<Fault> {
        let m = self.m;
        if !m.in_bounds(s.at) || s.outline.iter().any(|p| !m.in_bounds(*p)) {
            return Some(Fault::Building);
        }
        let core = inset(&s.outline, s.at);
        let (mut clo, mut chi) = bbox(&core);
        clo = Vec2::new(clo.x.min(s.at.x), clo.y.min(s.at.y));
        chi = Vec2::new(chi.x.max(s.at.x), chi.y.max(s.at.y));
        let spots = || core.iter().copied().chain([s.at]);
        if spots().any(|p| {
            let cell = &self.buildings.cells[self.buildings.bounds.slot(p)];
            cell.iter().any(|&b| point_in_polygon(p, &m.buildings[b].footprint) && dist_to_boundary(&m.buildings[b].footprint, p) > 0.02)
        }) {
            return Some(Fault::Building);
        }
        if !s.in_road && spots().any(|p| m.footing(p).cover.carriageway()) { return Some(Fault::Carriageway) }
        if !s.gate {
            let rs = &self.roads.cells[self.roads.bounds.slot(s.at)];
            let ps = &self.paths.cells[self.paths.bounds.slot(s.at)];
            if rs.iter().any(|&ri| streets::in_walk(&m.roads[ri], s.at))
                || ps.iter().any(|&pi| dist_to_way(s.at, &m.paths[pi]) < m.paths[pi].width * 0.5 - 0.1)
            {
                return Some(Fault::WalkingLine);
            }
        }
        if any_in_rect(&self.doors, clo - Vec2::new(1.5, 1.5), chi + Vec2::new(1.5, 1.5), |(at, u, o)| spots().any(|p| { let d = p - at; d.dot(u).abs() < DOOR_HALF_M && (0.1..DOOR_AHEAD_M).contains(&d.dot(o)) })) {
            return Some(Fault::Door);
        }
        let n = core.len();
        if !s.gate && any_in_rect(&self.fences, clo - Vec2::new(0.1, 0.1), chi + Vec2::new(0.1, 0.1), |(a, b)| (0..n).any(|k| seg_intersect(a, b, core[k], core[(k + 1) % n]).is_some()) || dist_seg(s.at, a, b) < 0.05) {
            return Some(Fault::Fence);
        }
        if !s.tree && any_in_rect(&self.solids, clo, chi, |oi| {
            let o = &self.stood[oi];
            o.of != s.of && !(o.tree && s.what == "Shrub")
                && o.lo.x <= chi.x && o.hi.x >= clo.x && o.lo.y <= chi.y && o.hi.y >= clo.y
                && (spots().any(|p| point_in_polygon(p, &o.core)) || o.core.iter().chain([&o.at]).any(|p| point_in_polygon(*p, &core)))
        }) {
            return Some(Fault::Object);
        }
        if let (Of::Yard(_), false) = (s.of, s.car || s.what == "Shrub") {
            let (lo, hi) = s.outline.iter().map(|p| m.terrain_height(*p)).fold((f32::MAX, f32::MIN), |(a, b), z| (a.min(z), b.max(z)));
            let lim = if matches!(s.what.as_str(), "GardenBed" | "RaisedBed" | "Woodpile") { 0.55 } else { SLOPE_M };
            if hi - lo > lim { return Some(Fault::Slope) }
        }
        None
    }
}

fn shifted(s: &Solid, d: Vec2) -> Solid {
    Solid { at: s.at + d, outline: s.outline.iter().map(|&p| p + d).collect(), ..s.clone() }
}

pub fn crown(t: &area::Tree) -> Option<f32> {
    t.crown_radius_m.filter(|_| t.species.is_none() && t.trunk_diameter_m.is_none()).map(|r| r.clamp(MIN_CROWN_M, MAX_CROWN_M))
}

pub fn trees(m: &mut MapData, a: &area::Area) {
    m.build_index();
    let seen: Vec<&area::Tree> = a.trees.iter().chain(a.properties.iter().flat_map(|p| &p.yard.trees)).collect();
    let lot = |p: Vec2| m.lots.iter().position(|l| l.residential && point_in_polygon(p, &l.outline));
    let hard = |p: Vec2| {
        let c = m.footing(p).cover;
        matches!(c, sim::map::Cover::Sidewalk | sim::map::Cover::Footway | sim::map::Cover::Path | sim::map::Cover::Paved | sim::map::Cover::Bay | sim::map::Cover::Drive) || c.carriageway()
    };
    let rooted = |p: Vec2| m.in_bounds(p) && !hard(p) && [Vec2::new(0.35, 0.0), Vec2::new(-0.35, 0.0), Vec2::new(0.0, 0.35), Vec2::new(0.0, -0.35)].iter().all(|&o| !hard(p + o)) && !m.is_blocked(p)
        && !m.fences.iter().any(|f| f.points.windows(2).any(|s| dist_seg(p, s[0], s[1]) < 0.4)) && !m.buildings.iter().any(|b| dist_to_boundary(&b.footprint, p) < 0.8);
    let mut pits = Vec::new();
    let mut moved = Vec::new();
    let mut moved_from = Vec::new();
    let mut gone = Vec::new();
    for t in &m.trees {
        let mut p = m.props[t.prop as usize].pos;
        if !hard(p) { continue }
        let cover = m.footing(p).cover;
        let reach = seen.iter().find(|s| s.position.dist(p) < 0.05).and_then(|s| crown(s)).unwrap_or(if t.source == Source::Generated { 2.5 } else if cover == sim::map::Cover::Drive { 0.45 } else { 0.0 });
        if reach >= TREE_STEP_M {
            let spots: Vec<Vec2> = ring_offsets(reach, TREE_STEP_M, 16).map(|o| p + o).filter(|q| rooted(*q)).collect();
            if let Some(q) = spots.iter().find(|q| lot(**q) == lot(p)).or(spots.first()) { moved_from.push(p); moved.push((t.prop as usize, *q)); continue }
        }
        let (off, u) = m.roads.iter().chain(&m.alleys).filter(|w| w.points.len() >= 2)
            .map(|w| { let (_, d, _, t) = nearest_on_polyline(&w.points, p); (d, t) })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .unwrap_or((f32::MAX, Vec2::new(1.0, 0.0)));
        if cover.carriageway() && off < LANE_M && reach >= TREE_STEP_M && m.kerb_edge(p) < -MEDIAN_M {
            let verge = ring_offsets(reach, TREE_STEP_M, 16).map(|o| p + o)
                .find(|q| m.in_bounds(*q) && !m.footing(*q).cover.carriageway() && !m.buildings.iter().any(|b| point_in_polygon(*q, &b.footprint)));
            if let Some(q) = verge {
                moved_from.push(p);
                p = q;
                moved.push((t.prop as usize, p));
                if !hard(p) { continue }
            } else if t.source == Source::Generated {
                gone.push(p);
                continue;
            }
        }
        let cover = m.footing(p).cover;
        if cover == sim::map::Cover::Rail && t.source == Source::Generated { gone.push(p); continue }
        if matches!(cover, sim::map::Cover::Stair | sim::map::Cover::Drive) { continue }
        if cover == sim::map::Cover::Path {
            if let Some(w) = m.paths.iter().find(|w| w.foot_access != Some(FootAccess::Private) && dist_to_way(p, w) < w.width * 0.5) {
                if let Some((_, _, _, q, _)) = crate::signage::nearest(m, p) {
                    let d = q.dist(p);
                    if d > 0.2 && dist_to_way(p, w) < w.width * 0.35 {
                        let nudge = p + (q - p) / d * (w.width * 0.3).min(0.45);
                        if m.in_bounds(nudge) && !m.footing(nudge).cover.carriageway() && !m.is_blocked(nudge) {
                            moved_from.push(p);
                            p = nudge;
                            moved.push((t.prop as usize, p));
                            if !hard(p) { continue }
                        }
                    }
                }
            }
        }
        let c = |a: f32, b: f32| {
            let q = p + (u * a + u.perp() * b) * PIT_HALF_M;
            Vec2::new(q.x.clamp(0.0, m.width), q.y.clamp(0.0, m.height))
        };
        let kerb = -m.kerb_edge(p);
        let out = if cover.carriageway() && (0.0..BUILD_OUT_M).contains(&kerb) { (kerb + 0.3).max(PIT_HALF_M) / PIT_HALF_M } else { 1.0 };
        let left = m.kerb_edge(p + u.perp() * 0.3) > m.kerb_edge(p);
        let (lo, hi) = if left { (-1.0, out) } else { (-out, 1.0) };
        let poly = vec![c(-1.0, lo), c(1.0, lo), c(1.0, hi), c(-1.0, hi)];
        if !moved_from.iter().any(|q| point_in_polygon(*q, &poly)) {
            pits.push(sim::map::Area::new(sim::map::AreaKind::Pit, poly));
        }
    }
    for (i, q) in moved { m.props[i].pos = q; }
    m.retain_props(|_, p| p.kind != PropKind::Tree || !gone.contains(&p.pos));
    m.areas.extend(pits);
    m.build_index();
}

pub fn settle(m: &mut MapData) {
    m.build_index();
    let pits: Vec<Vec2> = m.areas.iter().filter(|a| a.kind == sim::map::AreaKind::Pit).map(|a| plots::centroid(&a.polygon)).collect();
    let squeezed = tight(m);
    let in_lane = |c: Vec2| {
        m.footing(c).cover.carriageway()
            && m.kerb_edge(c) < -2.6
            && !m.areas.iter().any(|a| matches!(a.kind, sim::map::AreaKind::Bay | sim::map::AreaKind::CarPark) && a.contains(c))
    };
    let drives: Vec<(Vec2, Vec2, Vec<Vec2>)> = m.yard_objects.iter().filter(|y| y.kind == YardKind::Driveway).map(|y| { let (lo, hi) = bbox(&y.outline); (lo, hi, y.outline.clone()) }).collect();
    let valid_spot = |m: &MapData, o: &[Vec2]| {
        let c = plots::centroid(o);
        let cov = m.footing(c).cover;
        drives.iter().any(|(lo, hi, d)| c.x >= lo.x && c.x <= hi.x && c.y >= lo.y && c.y <= hi.y && point_in_polygon(c, d))
            || matches!(cov, sim::map::Cover::Paved | sim::map::Cover::Bay | sim::map::Cover::Drive)
            || (cov.carriageway() && o.iter().all(|p| m.footing(*p).cover.carriageway()))
    };
    let keep: Vec<bool> = m.yard_objects.iter().map(|y| y.kind != YardKind::Car || {
        let c = plots::centroid(&y.outline);
        let valid_park = y.source != Source::Generated || valid_spot(m, &y.outline);
        !in_lane(c) && valid_park && (y.source != Source::Generated || !squeezed.iter().any(|q| q.dist(c) < 6.0) && !pits.iter().any(|q| point_in_polygon(*q, &y.outline) || dist_to_boundary(&y.outline, *q) < 0.9))
    }).collect();
    m.retain_yard_objects(|i, _| keep[i]);
    m.build_index();
    let bld_boxes: Vec<(Vec2, Vec2)> = m.buildings.iter().map(|b| bbox(&b.footprint)).collect();
    let over = |o: &[Vec2]| o.iter().filter(|p| matches!(m.footing(**p).cover, sim::map::Cover::Sidewalk | sim::map::Cover::Footway)).count();
    let drawn_in: Vec<Option<Vec<Vec2>>> = m.yard_objects.iter().map(|y| {
        if y.kind != YardKind::Car || over(&y.outline) == 0 || m.footing(plots::centroid(&y.outline)).cover.carriageway() { return Some(y.outline.clone()) }
        let c = plots::centroid(&y.outline);
        let u = sim::map::longest_edge_dir(&y.outline);
        let lim = if y.source == Source::Generated { 16 } else { 5 };
        let slid = (0..=lim).flat_map(|k| [1.0, -1.0].map(|s| k as f32 * 0.25 * s)).map(|d| y.outline.iter().map(|p| *p + u * d).collect::<Vec<_>>())
            .find(|o| {
                let nc = c + (o[0] - y.outline[0]);
                let ncov = m.footing(nc).cover;
                o.iter().all(|p| m.in_bounds(*p))
                    && over(o) == 0
                    && !ncov.soft()
                    && (y.source != Source::Generated || valid_spot(m, o))
                    && !o.iter().any(|p| bld_boxes.iter().zip(&m.buildings).any(|((lo, hi), b)| p.x >= lo.x && p.x <= hi.x && p.y >= lo.y && p.y <= hi.y && point_in_polygon(*p, &b.footprint)))
            });
        if y.source == Source::Generated { slid } else { slid.or_else(|| Some(y.outline.clone())) }
    }).collect();
    let mut drawn_in = drawn_in.into_iter();
    m.retain_yard_objects(|_, y| drawn_in.next().unwrap().map(|o| y.outline = o).is_some());
    let all = solids(m);
    let rank = |s: &Solid| match s.of { Of::Prop(i) => match m.props[i].kind { PropKind::Bin | PropKind::Compost | PropKind::Dumpster => 2, _ => 0 }, Of::Yard(_) if s.car => 1, Of::Yard(_) => if s.what == "Shrub" { 4 } else { 3 } };
    let mut made: Vec<&Solid> = all.iter().filter(|s| s.made).collect();
    made.sort_by_key(|s| rank(s));
    let mut site = Site::new(m);
    for s in all.iter().filter(|s| !s.made) { site.stand(s); }
    made.extend(all.iter().filter(|s| !s.made && !s.tree && site.fault(s) == Some(Fault::Carriageway)));
    let mut moved: Vec<(Of, Option<Vec2>)> = Vec::new();
    for s in made {
        if site.fault(s).is_none() { site.stand(s); continue }
        let spot = if !s.car && s.what != "Shrub" {
            let home = site.lot(s.at);
            let mut cand = s.clone();
            ring_offsets(RINGS as f32 * RING_M, RING_M, 12).find(|&d| {
                cand.at = s.at + d;
                if site.lot(cand.at) != home { return false }
                for (p, &q) in cand.outline.iter_mut().zip(&s.outline) { *p = q + d; }
                site.fault(&cand).is_none()
            })
        } else {
            None
        };
        if let Some(d) = spot { site.stand(&shifted(s, d)); }
        if s.made || spot.is_some() { moved.push((s.of, spot)); }
    }
    let mut dropped = Vec::new();
    let mut gone = Vec::new();
    let mut gone_water: Vec<Vec<Vec2>> = Vec::new();
    for (of, to) in moved {
        match (of, to) {
            (Of::Prop(i), Some(d)) => { let from = m.props[i].pos; m.move_prop(i, from + d); }
            (Of::Prop(i), None) => dropped.push(i),
            (Of::Yard(i), Some(d)) => {
                let old = m.yard_objects[i].outline.clone();
                for p in &mut m.yard_objects[i].outline { *p = Vec2::new((p.x + d.x).clamp(0.0, m.width), (p.y + d.y).clamp(0.0, m.height)); }
                if m.yard_objects[i].kind == YardKind::HotTub {
                    let new = m.yard_objects[i].outline.clone();
                    for a in m.areas.iter_mut().filter(|a| a.kind == sim::map::AreaKind::Water && a.polygon == old) {
                        a.polygon = new.clone();
                    }
                }
            }
            (Of::Yard(i), None) => {
                if m.yard_objects[i].kind == YardKind::HotTub {
                    gone_water.push(m.yard_objects[i].outline.clone());
                }
                gone.push(i);
            }
        }
    }
    m.retain_props(|i, p| p.kind == PropKind::Tree || !dropped.contains(&i));
    m.retain_yard_objects(|i, _| !gone.contains(&i));
    if !gone_water.is_empty() {
        m.areas.retain(|a| a.kind != sim::map::AreaKind::Water || !gone_water.contains(&a.polygon));
    }
    crate::stores::clear_shopfront_dumpsters(m);
    m.build_index();
}

pub fn sanitize_yard_objects(m: &mut MapData) {
    let (w, h) = (m.width, m.height);
    let in_b = |p: Vec2| p.x.is_finite() && p.y.is_finite() && p.x >= 0.0 && p.x <= w && p.y >= 0.0 && p.y <= h;
    m.retain_yard_objects(|_, y| {
        if !(y.height_m.is_finite() && y.height_m >= 0.0) || y.outline.len() < 3 { return false; }
        if y.outline.iter().all(|p| in_b(*p)) { return true; }
        if y.source == Source::Generated { return false; }
        for p in &mut y.outline { (p.x, p.y) = (p.x.clamp(0.0, w), p.y.clamp(0.0, h)); }
        sim::map::signed_area(&y.outline).abs() > 0.05
    });
}
