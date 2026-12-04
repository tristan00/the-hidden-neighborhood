
use sim::map::{MapData, Vec2};

pub use sim::motion::drive::{Input, Member, Place, TICK, VERDICT_SHOWN_S};
use sim::humans::{ActKind, Car, Parking, Resident, StartPosture, TownPlan};
use sim::motion::{Around, Layer, Mode, Other, Shape, World3D};

#[derive(bevy::prelude::Resource, Clone)]
pub struct Driver(pub sim::motion::Driver);

impl std::ops::Deref for Driver {
    type Target = sim::motion::Driver;
    fn deref(&self) -> &sim::motion::Driver {
        &self.0
    }
}

impl std::ops::DerefMut for Driver {
    fn deref_mut(&mut self) -> &mut sim::motion::Driver {
        &mut self.0
    }
}

impl Driver {
    pub fn new(map: &MapData, start: Vec2, name: Option<&str>, species: &str) -> Result<Driver, String> {
        sim::motion::Driver::new(map, start, name, species).map(Driver)
    }
}

pub fn town_cars<'a>(map: &'a MapData, plan: &'a TownPlan) -> impl Iterator<Item = (usize, &'a Car)> {
    plan.cars.iter().enumerate().filter(move |(_, c)| match c.parking {
        Parking::Garage { .. } => false,
        Parking::Driveway { .. } => true,
        Parking::Street { pos, .. } => map.roads.iter().any(|w| (sim::map::dist_to_way(pos, w) - (w.width - c.width_m) * 0.5).abs() < 0.9),
    })
}

pub fn town_people<'a>(map: &MapData, plan: &'a TownPlan) -> Vec<(usize, &'a Resident)> {
    let mut out: Vec<(usize, &Resident)> = Vec::new();
    for (i, r) in plan.residents.iter().enumerate().filter(|(_, r)| r.start_inside.is_none() && r.start_posture != StartPosture::Away) {
        let on_road = map.roads.iter().any(|w| sim::map::dist_to_way(r.start_pos, w) < w.width * 0.5);
        if !on_road && !map.is_blocked(r.start_pos) && out.iter().all(|(_, t)| (t.start_pos.x - r.start_pos.x).hypot(t.start_pos.y - r.start_pos.y) > 0.7) {
            out.push((i, r));
        }
    }
    out
}

pub fn line_length(line: &[Vec2]) -> f32 {
    line.windows(2).map(|w| (w[1].x - w[0].x).hypot(w[1].y - w[0].y)).sum()
}

const WALKERS: usize = 140;

pub fn town_walkers(plan: &TownPlan) -> impl Iterator<Item = (usize, &Resident, &Vec<Vec2>)> {
    let step = 1 + plan.residents.len() / WALKERS;
    plan.residents.iter().enumerate().step_by(step).filter(|(_, r)| r.start_posture == StartPosture::Away).filter_map(|(i, r)| {
        let path = r.plan.iter().filter_map(|a| if let ActKind::Walk { path, inside: None } = &a.kind { Some(path) } else { None }).max_by_key(|p| p.len())?;
        (line_length(path) > 25.0).then_some((i, r, path))
    })
}

pub fn standing(map: &MapData, i: usize, r: &Resident) -> Other {
    Other {
        id: 1 + i as u32,
        at: sim::motion::Vec3::at(r.start_pos, map.walking_height(r.start_pos)),
        heading: r.start_facing.y.atan2(r.start_facing.x),
        fit: Shape::of("human", &sim::humans::person_traits(r)).stretched(1.0),
    }
}

pub fn standing_town(map: &MapData, plan: &TownPlan, things: bool) -> Around {
    let mut solids = Vec::new();
    for (i, c) in town_cars(map, plan) {
        sim::map::car_solids(map, sim::map::Owner::Car(i as u32), c.parking.pos(), c.parking.heading(), (c.length_m, c.width_m), c.look, &mut solids);
    }
    let people = town_people(map, plan);
    let seat = |i: usize| people.iter().any(|(_, r)| matches!(r.start_posture, StartPosture::Sitting { seat } if seat as usize == i));
    for (i, t) in plan.things.iter().enumerate().filter(|(i, _)| things || seat(*i)) {
        sim::map::thing_solids(i as u32, t, map.thing_base(t), false, &mut solids);
    }
    Around::new(people.into_iter().map(|(i, r)| standing(map, i, r)).collect(), [std::sync::Arc::new(Layer::new(solids)), Default::default()])
}

const PARTITION_M: f32 = 0.16;

thread_local! {
    static OPEN: std::cell::Cell<Option<u32>> = const { std::cell::Cell::new(None) };
}

pub fn home_of(w: &World3D, target: bevy::prelude::Vec3) -> Option<u32> {
    let xy = Vec2::new(target.x, -target.z);
    let bi = w.building_at(xy)?;
    (w.interior(bi).is_some() && w.below_roof(bi, xy, target.y)).then_some(bi)
}

pub fn with_open<R>(w: &World3D, target: bevy::prelude::Vec3, f: impl FnOnce() -> R) -> R {
    let prev = OPEN.with(|o| o.replace(home_of(w, target)));
    let r = f();
    OPEN.with(|o| o.set(prev));
    r
}

pub fn solids_over(w: &World3D, xy: Vec2) -> Vec<(f32, f32)> {
    let mut out = Vec::new();
    let open = OPEN.with(|o| o.get());
    for bi in w.buildings_near(xy) {
        let b = &w.map().buildings[bi as usize];
        if !sim::motion::world::point_in_polygon(xy, &b.footprint) {
            continue;
        }
        let open_inside = open == Some(bi) && sim::map::dist_to_boundary(&b.footprint, xy) >= sim::map::OUTER_WALL_M;
        let mut lo = f32::NEG_INFINITY;
        for (li, l) in w.interior(bi).into_iter().filter(|_| open_inside).flat_map(|it| it.levels.iter().enumerate()) {
            let it = w.interior(bi).expect("it has levels");
            let ceiling = it.ceiling(b, l, xy);
            let doorway = it.passages.iter().any(|p| p.kind == sim::map::PassageKind::Doorway && (p.bottom_z - l.floor_z).abs() < 0.3 && sim::map::dist_seg(xy, p.a, p.b) < p.half_width_m);
            if !doorway && it.walls.iter().any(|x| x.level as usize == li && sim::map::dist_seg(xy, x.a, x.b) < PARTITION_M) {
                out.push((l.floor_z, ceiling));
            }
            if ceiling - l.floor_z > 0.3 {
                out.push((lo, l.floor_z));
                lo = ceiling;
            }
        }
        out.push((lo, sim::map::roof_height(b, xy)));
    }
    out
}

pub fn inside_building(w: &World3D, p: bevy::prelude::Vec3) -> bool {
    solids_over(w, Vec2::new(p.x, -p.z)).iter().any(|&(lo, hi)| p.y >= lo && p.y < hi)
}

pub const CAM_CLEARANCE: f32 = 0.2;
const CAM_SKIN: f32 = 0.07;
const SIGHT_STEP_M: f32 = 0.12;
const MIN_ROOM_M: f32 = 0.1;
const MAX_LIFT: f32 = 0.8;

pub fn near_wall(w: &World3D, p: bevy::prelude::Vec3, margin: f32) -> bool {
    use bevy::prelude::Vec3;
    inside_building(w, p)
        || (0..8).any(|k| {
            let a = k as f32 * std::f32::consts::FRAC_PI_4;
            inside_building(w, p + Vec3::new(a.cos(), 0.0, a.sin()) * margin)
        })
}

fn is_car(map: &MapData, s: &sim::map::Solid) -> bool {
    match s.owner {
        sim::map::Owner::Car(_) => true,
        sim::map::Owner::Yard(i) => map.yard_objects[i as usize].kind == sim::map::YardKind::Car,
        _ => false,
    }
}

fn in_solid(d: &sim::motion::Driver, p: bevy::prelude::Vec3, of: impl Fn(&sim::map::Solid) -> bool) -> bool {
    let (w, xy, mut hit) = (&d.world, Vec2::new(p.x, -p.z), false);
    let mut test = |s: &sim::map::Solid| {
        if !hit && s.form.gap(xy, xy).d < CAM_SKIN && of(s) {
            let (lo, hi) = s.span(w.map(), xy);
            hit = p.y > lo - CAM_SKIN && p.y < hi + CAM_SKIN;
        }
    };
    w.map().solids_near(xy, &mut |_, s| test(s));
    d.around.solids(xy).for_each(test);
    hit
}

pub fn inside_scenery(d: &sim::motion::Driver, p: bevy::prelude::Vec3, target: bevy::prelude::Vec3) -> bool {
    let w = &d.world;
    if w.in_drain(d.pos(), d.body.pos.z) {
        return false;
    }
    let (xy, txy) = (Vec2::new(p.x, -p.z), Vec2::new(target.x, -target.z));
    let d2 = |a: Vec2, b: Vec2| (a.x - b.x).hypot(a.y - b.y);
    if p.y < w.map().ground_height(xy) + 0.1 || in_solid(d, p, |_| true) {
        return true;
    }
    for t in w.trees_near(xy, 14.0) {
        let canopy = t.canopy_z();
        let low = t.base_m + t.lowest_branch_m;
        let lower = (canopy - (canopy - low) * 0.75).max(low);
        let in_crown = |q: Vec2, y: f32| d2(q, t.pos) < t.crown_radius_m * 0.85 && y > lower && y < canopy - 0.05;
        if in_crown(xy, p.y) && !in_crown(txy, target.y) {
            return true;
        }
    }
    false
}

fn clear_until(far: f32, blocked: impl Fn(f32) -> bool) -> f32 {
    let n = (far / SIGHT_STEP_M).ceil().max(1.0);
    let Some(i) = (1..=n as u32).find(|i| blocked(*i as f32 / n * far)) else { return far };
    let (mut open, mut shut) = ((i - 1) as f32 / n * far, i as f32 / n * far);
    for _ in 0..6 {
        let mid = 0.5 * (open + shut);
        if blocked(mid) { shut = mid } else { open = mid }
    }
    open
}

pub fn pitch_over_ground(w: &World3D, target: bevy::prelude::Vec3, away: bevy::prelude::Vec3, far: f32) -> f32 {
    let n = (far / 0.2).ceil().max(1.0) as u32;
    let rise = |i: u32| {
        let d = i as f32 / n as f32 * far;
        let p = target + away * d;
        ((w.map().ground_height(Vec2::new(p.x, -p.z)) + 0.12 - target.y) / d).atan()
    };
    (3.min(n)..=n).map(rise).fold(-1.0, f32::max).min(MAX_LIFT)
}

pub fn camera_room(d: &sim::motion::Driver, target: bevy::prelude::Vec3, dir: bevy::prelude::Vec3, far: f32) -> (f32, f32) {
    let w = &d.world;
    if w.in_drain(d.pos(), d.body.pos.z) {
        return (far, far);
    }
    let wall = |r: f32| {
        let p = target + dir * r;
        inside_building(w, p) || p.y < w.map().ground_height(Vec2::new(p.x, -p.z)) + 0.05 || in_solid(d, p, |s| is_car(w.map(), s))
    };
    let least = MIN_ROOM_M.min(far);
    let pull = |free: f32| if free < far { (free - CAM_CLEARANCE).max(least) } else { far };
    let walls = pull(clear_until(far, wall));
    let mut view = walls;
    while view > least && (near_wall(w, target + dir * view, 0.08) || inside_scenery(d, target + dir * view, target)) {
        view = (view - SIGHT_STEP_M).max(least);
    }
    (walls, view)
}

pub fn veiled(d: &sim::motion::Driver, target: bevy::prelude::Vec3, dir: bevy::prelude::Vec3, far: f32) -> bool {
    (1..=(far / SIGHT_STEP_M) as u32).any(|i| inside_scenery(d, target + dir * (i as f32 * SIGHT_STEP_M), target))
}

#[derive(Clone, Copy, Debug)]
pub struct Leg {
    pub stage: &'static str,
    pub to: Vec2,
    pub run: bool,
    pub sneak: bool,
    pub jump_within: Option<f32>,
    pub timeout_s: f32,
}

const GIVE_UP_S: f32 = 1.6;
const ARRIVE_M: f32 = 0.04;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RoutePoint {
    pub at: Vec2,
    pub run: bool,
}

impl RoutePoint {
    pub fn parse_list(s: &str) -> Result<Vec<RoutePoint>, String> {
        s.split(|c: char| c == ';' || c.is_whitespace())
            .filter(|p| !p.is_empty())
            .map(|p| {
                let (body, run) = match p.strip_suffix(['r', 'R']) {
                    Some(b) => (b, true),
                    None => (p, false),
                };
                let (x, y) = body.split_once(',').ok_or_else(|| format!("--route: '{p}' is not X,Y"))?;
                let (x, y): (f32, f32) = (x.trim().parse().map_err(|_| format!("--route: bad x in '{p}'"))?, y.trim().parse().map_err(|_| format!("--route: bad y in '{p}'"))?);
                Ok(RoutePoint { at: Vec2::new(x, y), run })
            })
            .collect()
    }
}

pub struct Script {
    pub legs: Vec<Leg>,
    idx: usize,
    leg_time: f32,
    jumped_at: Option<f32>,
    announced: Option<usize>,
    pub finished: bool,
    pub explore: Option<crate::explore::Explorer>,
    best_d: f32,
    since_best: f32,
}

impl Script {
    pub fn course(course: &sim::motion::course::Course) -> Script {
        let c = |x: f32, y: f32| course.at(x, y);
        let leg = |stage, to, run, sneak, jump_within, timeout_s| Leg { stage, to, run, sneak, jump_within, timeout_s };
        let legs = vec![
            leg("garden", c(6.0, 8.0), false, false, None, 8.0),
            leg("hole", c(10.06, 8.6), true, false, None, 6.0),
            leg("hole", c(10.06, 11.6), false, false, None, 5.0),
            leg("fence", c(7.0, 10.0), true, false, None, 6.0),
            leg("fence", c(13.5, 10.0), false, false, None, 8.0),
            leg("tree", c(14.0, 8.9), false, false, None, 5.0),
            leg("tree", c(14.0, 7.4), false, false, None, 8.0),
            leg("roof", c(14.0, 3.0), false, false, None, 8.0),
            leg("roof", c(17.5, 2.5), true, false, None, 6.0),
            leg("alley jump", c(9.0, 2.5), true, false, Some(1.5), 6.0),
            leg("roof", c(4.0, 2.5), true, false, None, 6.0),
            leg("sneak", c(1.5, 2.5), false, true, None, 8.0),
        ];
        Script { legs, idx: 0, leg_time: 0.0, jumped_at: None, announced: None, finished: false, explore: None, best_d: f32::MAX, since_best: 0.0 }
    }

    pub fn scenario(name: &str, course: &sim::motion::course::Course) -> Option<Script> {
        let c = |x: f32, y: f32| course.at(x, y);
        let leg = |stage, to, run, sneak, jump_within, timeout_s| Leg { stage, to, run, sneak, jump_within, timeout_s };
        let legs = match name {
            "course" => return Some(Script::course(course)),
            "walk" => vec![leg("walk", c(13.0, 7.0), false, false, None, 16.0)],
            "run" => vec![leg("run", c(13.0, 7.0), true, false, None, 6.0), leg("run", c(2.5, 7.0), true, false, None, 6.0)],
            "sneak" => vec![leg("sneak", c(9.0, 7.0), false, true, None, 20.0)],
            "jump" => vec![leg("run", c(6.0, 7.0), true, false, None, 6.0), leg("jump", c(12.0, 7.0), true, false, Some(2.5), 6.0)],
            "climb" => vec![leg("approach", c(7.0, 8.2), false, false, None, 8.0), leg("climb", c(7.0, 10.0), false, false, None, 8.0)],
            "balance" => vec![
                leg("approach", c(7.0, 8.2), false, false, None, 8.0),
                leg("climb", c(7.0, 10.0), false, false, None, 8.0),
                leg("balance", c(13.5, 10.0), false, false, None, 14.0),
            ],
            _ => return None,
        };
        Some(Script { legs, idx: 0, leg_time: 0.0, jumped_at: None, announced: None, finished: false, explore: None, best_d: f32::MAX, since_best: 0.0 })
    }

    pub fn route(points: &[RoutePoint]) -> Script {
        let mut legs = Vec::new();
        for (i, w) in points.iter().enumerate().skip(1) {
            let prev = points[i - 1].at;
            let d = (w.at.x - prev.x).hypot(w.at.y - prev.y);
            legs.push(Leg { stage: "route", to: w.at, run: w.run, sneak: false, jump_within: None, timeout_s: d / 0.9 + 6.0 });
        }
        Script { legs, idx: 0, leg_time: 0.0, jumped_at: None, announced: None, finished: false, explore: None, best_d: f32::MAX, since_best: 0.0 }
    }

    pub fn explore(map: &MapData, seed: u64, duration_s: f32) -> Script {
        Script {
            legs: Vec::new(),
            idx: 0,
            leg_time: 0.0,
            jumped_at: None,
            announced: None,
            finished: false,
            explore: Some(crate::explore::Explorer::new(map, seed, duration_s)),
            best_d: f32::MAX,
            since_best: 0.0,
        }
    }

    pub fn leg(&self) -> Option<&Leg> {
        self.legs.get(self.idx)
    }

    pub fn start(course: &sim::motion::course::Course) -> Vec2 {
        course.at(2.0, 7.0)
    }

    pub fn input(&mut self, d: &mut Driver, dt: f32) -> Option<Input> {
        if let Some(e) = self.explore.as_mut() {
            e.observe(d, dt);
            if let Some(line) = e.report_due(d.clock) {
                d.say(format!("explore: {line}"));
            }
            if d.clock >= e.duration_s {
                self.finished = true;
                return None;
            }
        }
        loop {
            if self.idx >= self.legs.len() {
                if let Some(e) = self.explore.as_mut() {
                    let more = e.next_legs(d);
                    if more.is_empty() {
                        return Some(Input::default());
                    }
                    self.legs.extend(more);
                }
            }
            let leg = *self.legs.get(self.idx)?;
            if self.announced != Some(self.idx) && self.legs.get(self.idx.wrapping_sub(1)).is_none_or(|p| p.stage != leg.stage) {
                d.say(format!("script: {}", leg.stage));
            }
            self.announced = Some(self.idx);
            let here = d.pos();
            let (dx, dy) = (leg.to.x - here.x, leg.to.y - here.y);
            let dist = dx.hypot(dy);
            self.leg_time += dt;
            let landed = self.jumped_at.is_some_and(|t| self.leg_time - t > 0.25 && d.body.mode == Mode::Ground);
            let arrived = leg.jump_within.is_none() && dist <= ARRIVE_M;
            let mut gave_up = self.leg_time >= leg.timeout_s || d.stalled >= GIVE_UP_S;
            if self.explore.is_some() {
                if dist < self.best_d - 0.5 {
                    self.best_d = dist;
                    self.since_best = 0.0;
                } else {
                    let climbing = matches!(d.body.mode, Mode::Climbing { .. } | Mode::Airborne { .. });
                    self.since_best += if climbing { dt * 0.3 } else { dt };
                }
                gave_up |= self.since_best >= 3.0;
                gave_up |= self.leg_time >= 15.0 && matches!(d.body.mode, Mode::Ground);
            }
            if landed || arrived || gave_up {
                if let Some(e) = self.explore.as_mut() {
                    e.leg_ended(landed || arrived);
                }
                self.idx += 1;
                if gave_up && !(landed || arrived) && self.explore.is_some() {
                    let line = format!("explore: gave up {} at {:.1},{:.1} ({:?}) {:.1} m short of {:.1},{:.1} after {:.1} s", leg.stage, here.x, here.y, d.body.mode, dist, leg.to.x, leg.to.y, self.leg_time);
                    d.say(line);
                    self.idx = self.legs.len();
                }
                self.leg_time = 0.0;
                self.best_d = f32::MAX;
                self.since_best = 0.0;
                self.jumped_at = None;
                d.stalled = 0.0;
                if self.idx >= self.legs.len() && self.explore.is_none() {
                    self.finished = true;
                    return None;
                }
                continue;
            }
            let mut jump = false;
            if let Some(w) = leg.jump_within {
                if self.jumped_at.is_none() && dist <= w && d.body.mode == Mode::Ground {
                    jump = true;
                    self.jumped_at = Some(self.leg_time);
                }
            }
            return Some(Input { jump, ..d.toward(leg.to, leg.run, leg.sneak, TICK) });
        }
    }

    pub fn summary(d: &Driver) -> String {
        let c = d.counts;
        format!(
            "{}: {} transitions, jumps {} made / {} refused, squeezes {} made / {} refused, climbs {} made / {} refused, roster switches {}",
            d.me().who.name,
            c.transitions,
            c.jumps,
            c.jumps_refused,
            c.squeezes,
            c.squeezes_refused,
            c.climbs,
            c.climbs_refused,
            c.switches
        )
    }
}
