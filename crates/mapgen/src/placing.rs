use crate::{plots, streets};
use area::FixtureKind;
use sim::map::{dist_seg, dist_to_boundary, dist_to_way, point_in_polygon, prop_yaw, FootAccess, MapData, PropKind, Source, Vec2, YardKind};
use std::collections::BTreeMap;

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

type Bins<T> = BTreeMap<(i32, i32), Vec<T>>;

pub struct Site<'a> {
    m: &'a MapData,
    solids: Bins<Solid>,
    doors: Bins<(Vec2, Vec2, Vec2)>,
    fences: Bins<(Vec2, Vec2)>,
    buildings: Bins<usize>,
}

fn key(p: Vec2) -> (i32, i32) {
    ((p.x / BIN_M).floor() as i32, (p.y / BIN_M).floor() as i32)
}

fn around<T>(bins: &Bins<T>, p: Vec2) -> impl Iterator<Item = &T> {
    let (x, y) = key(p);
    (-1..=1).flat_map(move |dx| (-1..=1).map(move |dy| (x + dx, y + dy))).filter_map(move |k| bins.get(&k)).flatten()
}

fn spread<T: Clone>(bins: &mut Bins<T>, pts: &[Vec2], v: T) {
    let (lo, hi) = sim::map::bbox(pts);
    let ((x0, y0), (x1, y1)) = (key(lo), key(hi));
    for x in x0..=x1 { for y in y0..=y1 { bins.entry((x, y)).or_default().push(v.clone()); } }
}

fn inset(o: &[Vec2], c: Vec2) -> Vec<Vec2> {
    o.iter().map(|p| { let l = (p.x - c.x).hypot(p.y - c.y).max(1e-3); let k = ((l - DEEP_M) / l).max(0.0); Vec2::new(c.x + (p.x - c.x) * k, c.y + (p.y - c.y) * k) }).collect()
}

pub fn solids(m: &MapData) -> Vec<Solid> {
    let mut out = Vec::new();
    for (i, p) in m.props.iter().enumerate() {
        let tree = p.kind == PropKind::Tree;
        let (l, w) = match p.kind {
            PropKind::Tree => (0.4, 0.4),
            PropKind::Hedge | PropKind::Deck | PropKind::Drain | PropKind::Fixture(FixtureKind::Manhole) => continue,
            _ => match m.prop_size(i) { Some((l, w, _)) => (l, w), None => continue },
        };
        let yaw = m.facing_of(p.pos).map_or_else(|| prop_yaw(p.pos), |f| f.x.atan2(-f.y));
        let (c, s) = (yaw.cos(), yaw.sin());
        let outline = [(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)].map(|(a, b)| Vec2::new(p.pos.x + c * l * a + s * w * b, p.pos.y + s * l * a - c * w * b)).to_vec();
        let recorded = m.detail_of(i).is_some_and(|d| d.text.is_some() || d.height_m.is_some() || d.recorded) || tree && m.trees.iter().any(|t| t.prop as usize == i && t.source != Source::Generated);
        let gate = matches!(p.kind, PropKind::Fixture(FixtureKind::Gate | FixtureKind::LiftGate | FixtureKind::CycleBarrier | FixtureKind::Bollard));
        out.push(Solid { at: p.pos, outline, what: format!("{:?}", p.kind), of: Of::Prop(i), made: !recorded, car: false, gate, tree, in_road: gate });
    }
    for (i, y) in m.yard_objects.iter().enumerate().filter(|(_, y)| !matches!(y.kind, YardKind::Driveway | YardKind::Patio | YardKind::Deck | YardKind::Porch | YardKind::Steps | YardKind::Bay | YardKind::GardenBed | YardKind::Pool)) {
        let car = y.kind == YardKind::Car;
        out.push(Solid { at: plots::centroid(&y.outline), outline: y.outline.clone(), what: format!("{:?}", y.kind), of: Of::Yard(i), made: y.source == Source::Generated, car, gate: false, tree: false, in_road: car });
    }
    out
}

impl<'a> Site<'a> {
    pub fn new(m: &'a MapData) -> Site<'a> {
        let mut s = Site { m, solids: Bins::new(), doors: Bins::new(), fences: Bins::new(), buildings: Bins::new() };
        for f in m.buildings.iter().filter(|b| plots::is_home(b)).filter_map(|b| plots::Frame::of(m, b)) { s.doors.entry(key(f.at)).or_default().push((f.at, f.along, f.out)); }
        for w in m.fences.iter().flat_map(|f| f.points.windows(2)) { spread(&mut s.fences, w, (w[0], w[1])); }
        for (i, b) in m.buildings.iter().enumerate() { spread(&mut s.buildings, &b.footprint, i); }
        s
    }

    pub fn stand(&mut self, s: &Solid) {
        spread(&mut self.solids, &s.outline.iter().copied().chain([s.at]).collect::<Vec<_>>(), s.clone());
    }

    pub fn fault(&self, s: &Solid) -> Option<Fault> {
        let m = self.m;
        let core = inset(&s.outline, s.at);
        let spots = || core.iter().copied().chain([s.at]);
        if spots().any(|p| !m.in_bounds(p) || around(&self.buildings, p).any(|&b| point_in_polygon(p, &m.buildings[b].footprint) && dist_to_boundary(&m.buildings[b].footprint, p) > 0.02)) { return Some(Fault::Building) }
        if !s.in_road && spots().any(|p| m.footing(p).cover.carriageway()) { return Some(Fault::Carriageway) }
        if !s.gate && (m.roads.iter().any(|w| w.drawn && streets::in_walk(w, s.at)) || m.paths.iter().any(|w| w.foot_access != Some(FootAccess::Private) && dist_to_way(s.at, w) < w.width * 0.5 - 0.1)) { return Some(Fault::WalkingLine) }
        if around(&self.doors, s.at).any(|(at, u, o)| spots().any(|p| { let (dx, dy) = (p.x - at.x, p.y - at.y); (dx * u.x + dy * u.y).abs() < DOOR_HALF_M && (0.1..DOOR_AHEAD_M).contains(&(dx * o.x + dy * o.y)) })) { return Some(Fault::Door) }
        let n = core.len();
        if !s.gate && around(&self.fences, s.at).any(|(a, b)| (0..n).any(|k| crate::gamify::drivable::seg_cross(*a, *b, core[k], core[(k + 1) % n]).is_some()) || dist_seg(s.at, *a, *b) < 0.05) { return Some(Fault::Fence) }
        let hit = |o: &Solid| o.of != s.of && !(o.tree && s.what == "Shrub") && { let other = inset(&o.outline, o.at); spots().any(|p| point_in_polygon(p, &other)) || other.iter().chain([&o.at]).any(|p| point_in_polygon(*p, &core)) };
        if !s.tree && around(&self.solids, s.at).any(hit) { return Some(Fault::Object) }
        if let (Of::Yard(_), false) = (s.of, s.car || s.what == "Shrub") {
            let (lo, hi) = s.outline.iter().map(|p| m.terrain_height(*p)).fold((f32::MAX, f32::MIN), |(a, b), z| (a.min(z), b.max(z)));
            if hi - lo > SLOPE_M { return Some(Fault::Slope) }
        }
        None
    }
}

fn shifted(s: &Solid, dx: f32, dy: f32) -> Solid {
    let mv = |p: Vec2| Vec2::new(p.x + dx, p.y + dy);
    Solid { at: mv(s.at), outline: s.outline.iter().map(|p| mv(*p)).collect(), ..s.clone() }
}

pub fn crown(t: &area::Tree) -> Option<f32> {
    t.crown_radius_m.filter(|_| t.species.is_none() && t.trunk_diameter_m.is_none()).map(|r| r.clamp(MIN_CROWN_M, MAX_CROWN_M))
}

pub fn trees(m: &mut MapData, a: &area::Area) {
    m.build_index();
    let seen: Vec<&area::Tree> = a.trees.iter().chain(a.properties.iter().flat_map(|p| &p.yard.trees)).collect();
    let lot = |p: Vec2| m.lots.iter().position(|l| l.residential && point_in_polygon(p, &l.outline));
    let hard = |p: Vec2| { let c = m.footing(p).cover; !c.soft() };
    let rooted = |p: Vec2| m.in_bounds(p) && !hard(p) && [(0.35, 0.0), (-0.35, 0.0), (0.0, 0.35), (0.0, -0.35)].iter().all(|(x, y)| !hard(Vec2::new(p.x + x, p.y + y))) && !m.is_blocked(p)
        && !m.fences.iter().any(|f| f.points.windows(2).any(|s| dist_seg(p, s[0], s[1]) < 0.4)) && !m.buildings.iter().any(|b| dist_to_boundary(&b.footprint, p) < 0.8);
    let mut pits = Vec::new();
    let mut moved = Vec::new();
    let mut gone = Vec::new();
    for t in m.trees.iter().filter(|t| t.source != Source::Generated) {
        let p = m.props[t.prop as usize].pos;
        if !hard(p) { continue }
        let reach = seen.iter().find(|s| (s.position.x - p.x).hypot(s.position.y - p.y) < 0.05).and_then(|s| crown(s)).unwrap_or(0.0);
        let rings = (reach / TREE_STEP_M) as usize;
        let spots: Vec<Vec2> = (1..=rings).flat_map(|r| (0..16).map(move |k| { let a = k as f32 * std::f32::consts::TAU / 16.0; Vec2::new(p.x + a.cos() * r as f32 * TREE_STEP_M, p.y + a.sin() * r as f32 * TREE_STEP_M) })).filter(|q| rooted(*q)).collect();
        if let Some(q) = spots.iter().find(|q| lot(**q) == lot(p)).or(spots.first()) { moved.push((t.prop as usize, *q)); continue }
        let cover = m.footing(p).cover;
        let (off, u) = m.roads.iter().chain(&m.alleys).flat_map(|w| w.points.windows(2)).map(|s| { let l = (s[1].x - s[0].x).hypot(s[1].y - s[0].y).max(1e-3); (dist_seg(p, s[0], s[1]), Vec2::new((s[1].x - s[0].x) / l, (s[1].y - s[0].y) / l)) }).fold((f32::MAX, Vec2::new(1.0, 0.0)), |a, b| if b.0 < a.0 { b } else { a });
        if cover.carriageway() && off < LANE_M && reach > 0.0 && m.kerb_edge(p) < -MEDIAN_M || cover == sim::map::Cover::Rail { gone.push(p); continue }
        if matches!(cover, sim::map::Cover::Path | sim::map::Cover::Stair | sim::map::Cover::Drive) { continue }
        let c = |a: f32, b: f32| Vec2::new((p.x + (u.x * a - u.y * b) * PIT_HALF_M).clamp(0.0, m.width), (p.y + (u.y * a + u.x * b) * PIT_HALF_M).clamp(0.0, m.height));
        let kerb = -m.kerb_edge(p);
        let out = if cover.carriageway() && (0.0..BUILD_OUT_M).contains(&kerb) { (kerb + 0.3).max(PIT_HALF_M) / PIT_HALF_M } else { 1.0 };
        let left = m.kerb_edge(Vec2::new(p.x - u.y * 0.3, p.y + u.x * 0.3)) > m.kerb_edge(p);
        let (lo, hi) = if left { (-1.0, out) } else { (-out, 1.0) };
        pits.push(sim::map::Area::new(sim::map::AreaKind::Pit, vec![c(-1.0, lo), c(1.0, lo), c(1.0, hi), c(-1.0, hi)]));
    }
    for (i, q) in moved { m.props[i].pos = q; }
    crate::features::retain_props(m, |p| p.kind != PropKind::Tree || !gone.contains(&p.pos));
    m.areas.extend(pits);
    m.build_index();
    let stray: Vec<Vec2> = m.props.iter().enumerate().filter(|(i, p)| p.kind == PropKind::Drain && m.detail_of(*i).is_none()).map(|(_, p)| p.pos).filter(|p| !m.footing(*p).cover.carriageway() || m.kerb_edge(*p) < -0.6).collect();
    crate::features::retain_props(m, |p| p.kind != PropKind::Drain || !stray.contains(&p.pos));
}

pub fn settle(m: &mut MapData) {
    let pits: Vec<Vec2> = m.areas.iter().filter(|a| a.kind == sim::map::AreaKind::Pit).map(|a| plots::centroid(&a.polygon)).collect();
    let squeezed = crate::audit::tight(m);
    m.yard_objects.retain(|y| y.kind != YardKind::Car || y.source != Source::Generated || { let c = plots::centroid(&y.outline); !squeezed.iter().any(|q| (q.x - c.x).hypot(q.y - c.y) < 6.0) && !pits.iter().any(|q| point_in_polygon(*q, &y.outline) || dist_to_boundary(&y.outline, *q) < 0.9) });
    m.build_index();
    let over = |o: &[Vec2]| o.iter().filter(|p| matches!(m.footing(**p).cover, sim::map::Cover::Sidewalk | sim::map::Cover::Footway)).count();
    let drawn_in: Vec<Option<Vec<Vec2>>> = m.yard_objects.iter().map(|y| {
        if y.kind != YardKind::Car || over(&y.outline) == 0 || m.footing(plots::centroid(&y.outline)).cover.carriageway() { return Some(y.outline.clone()) }
        let c = plots::centroid(&y.outline);
        let u = sim::map::longest_edge_dir(&y.outline);
        let lim = if y.source == Source::Generated { 16 } else { 5 };
        let slid = (0..=lim).flat_map(|k| [1.0, -1.0].map(|s| k as f32 * 0.25 * s)).map(|d| y.outline.iter().map(|p| Vec2::new(p.x + u.x * d, p.y + u.y * d)).collect::<Vec<_>>())
            .find(|o| over(o) == 0 && !m.footing(Vec2::new(c.x + o[0].x - y.outline[0].x, c.y + o[0].y - y.outline[0].y)).cover.soft() && !o.iter().any(|p| m.buildings.iter().any(|b| point_in_polygon(*p, &b.footprint))));
        if y.source == Source::Generated { slid } else { slid.or_else(|| Some(y.outline.clone())) }
    }).collect();
    let mut drawn_in = drawn_in.into_iter();
    m.yard_objects.retain_mut(|y| drawn_in.next().unwrap().map(|o| y.outline = o).is_some());
    let all = solids(m);
    let lot = |p: Vec2| m.lots.iter().position(|l| l.residential && point_in_polygon(p, &l.outline));
    let rank = |s: &Solid| match s.of { Of::Prop(i) => match m.props[i].kind { PropKind::Bin | PropKind::Compost | PropKind::Dumpster => 2, _ => 0 }, Of::Yard(_) if s.car => 1, Of::Yard(_) => if s.what == "Shrub" { 4 } else { 3 } };
    let mut made: Vec<&Solid> = all.iter().filter(|s| s.made).collect();
    made.sort_by_key(|s| rank(s));
    let mut site = Site::new(m);
    for s in all.iter().filter(|s| !s.made) { site.stand(s); }
    made.extend(all.iter().filter(|s| !s.made && !s.tree && site.fault(s) == Some(Fault::Carriageway)));
    let mut moved: Vec<(Of, Option<(f32, f32)>)> = Vec::new();
    for s in made {
        if site.fault(s).is_none() { site.stand(s); continue }
        let home = lot(s.at);
        let spot = (1..=RINGS).flat_map(|r| (0..12).map(move |k| { let a = k as f32 * std::f32::consts::TAU / 12.0; (a.cos() * r as f32 * RING_M, a.sin() * r as f32 * RING_M) })).filter(|_| !s.car && s.what != "Shrub")
            .find(|&(dx, dy)| lot(Vec2::new(s.at.x + dx, s.at.y + dy)) == home && site.fault(&shifted(s, dx, dy)).is_none());
        if let Some((dx, dy)) = spot { site.stand(&shifted(s, dx, dy)); }
        if s.made || spot.is_some() { moved.push((s.of, spot)); }
    }
    let mut dropped = Vec::new();
    let mut gone = Vec::new();
    for (of, to) in moved {
        match (of, to) {
            (Of::Prop(i), Some((dx, dy))) => {
                let from = m.props[i].pos;
                let pos = Vec2::new(from.x + dx, from.y + dy);
                m.props[i].pos = pos;
                if m.facing_of(from).is_none() { let yaw = prop_yaw(from); m.prop_facing.push((from, Vec2::new(yaw.sin(), -yaw.cos()))); }
                for (p, _) in m.prop_facing.iter_mut().filter(|(p, _)| *p == from) { *p = pos; }
                for (p, _, _) in m.sign_names.iter_mut().filter(|(p, _, _)| *p == from) { *p = pos; }
            }
            (Of::Prop(i), None) => dropped.push(m.props[i].pos),
            (Of::Yard(i), Some((dx, dy))) => for p in &mut m.yard_objects[i].outline { *p = Vec2::new((p.x + dx).clamp(0.0, m.width), (p.y + dy).clamp(0.0, m.height)); },
            (Of::Yard(i), None) => gone.push(i),
        }
    }
    m.sign_names.retain(|(p, _, _)| !dropped.contains(p));
    crate::features::retain_props(m, |p| p.kind == PropKind::Tree || !dropped.contains(&p.pos));
    let mut i = 0;
    m.yard_objects.retain(|_| { i += 1; !gone.contains(&(i - 1)) });
    m.build_index();
}
