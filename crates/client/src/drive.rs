
use sim::map::{nearest_on_boundary, outset, pitched_roof, MapData, Vec2};

use crate::world_mesh::{roof_boxes, PARAPET_OUT, PARAPET_RISE};
pub use sim::motion::drive::{Input, Member, Place, TICK, VERDICT_SHOWN_S};
use sim::motion::{Mode, World3D};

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

    pub fn climb_surface(&self) -> Option<(Vec2, crate::engine::gait::Surface)> {
        use crate::engine::gait::Surface;
        let p = self.body.pos.xy();
        let r = sim::motion::body::CLIMB_REACH_M + 0.15;
        let mut best: Option<(f32, Vec2, Surface)> = None;
        let mut offer = |c: Vec2, radius: f32, pipe: bool, thick: f32| {
            let (dx, dy) = (c.x - p.x, c.y - p.y);
            let d = dx.hypot(dy);
            if d < 1e-4 {
                return;
            }
            let dist = (d - radius - thick).max(0.02);
            let s = if pipe { Surface::Pipe { dist, radius } } else { Surface::Wall { dist } };
            if best.as_ref().is_none_or(|b| dist < b.0) {
                best = Some((dist, Vec2::new(dx / d, dy / d), s));
            }
        };
        for d in self.world.pipes_near(p, r) {
            offer(d.pos, d.diameter_cm * 0.005, true, 0.0);
        }
        for t in self.world.trees_near(p, r) {
            offer(t.pos, t.trunk_radius_m, true, 0.0);
        }
        for (_, q) in self.world.walls_near(p, r) {
            offer(q, 0.0, false, 0.0);
        }
        for (fi, q) in self.world.fences_near(p, r) {
            offer(q, 0.0, false, self.world.fence(fi).top_width_cm * 0.005);
        }
        best.map(|b| (b.1, b.2))
    }
}


pub const CAM_MARGIN: f32 = 0.1;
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
        let in_walls = sim::motion::world::point_in_polygon(xy, &b.footprint);
        let open_inside = open == Some(bi) && in_walls && sim::map::dist_to_boundary(&b.footprint, xy) >= sim::map::OUTER_WALL_M;
        let levels: Vec<(f32, f32)> = match w.interior(bi) {
            Some(it) if open_inside => it.levels.iter().map(|l| (l.floor_z, it.ceiling(b, l, xy))).filter(|(f, c)| c - f > 0.3).collect(),
            _ => Vec::new(),
        };
        if !levels.is_empty() {
            let it = w.interior(bi).expect("it has levels");
            for (li, l) in it.levels.iter().enumerate() {
                let doorway = it.passages.iter().any(|p| p.kind == sim::map::PassageKind::Doorway && (p.bottom_z - l.floor_z).abs() < 0.3 && sim::map::dist_seg(xy, p.a, p.b) < p.half_width_m);
                if !doorway && it.walls.iter().any(|x| x.level as usize == li && sim::map::dist_seg(xy, x.a, x.b) < PARTITION_M) {
                    out.push((l.floor_z, it.ceiling(b, l, xy)));
                }
            }
            let top = sim::map::roof_height(b, xy);
            let mut lo = f32::NEG_INFINITY;
            for (f, c) in &levels {
                out.push((lo, *f));
                lo = *c;
            }
            out.push((lo, top));
            for (c, size) in roof_boxes(b, bi as usize) {
                let (dx, dz) = ((xy.x - c.x).abs(), (-xy.y - c.z).abs());
                if dx <= size.x * 0.5 && dz <= size.z * 0.5 {
                    out.push((c.y - size.y * 0.5, c.y + size.y * 0.5));
                }
            }
            continue;
        }
        match pitched_roof(b) {
            Some(r) => {
                if in_walls {
                    out.push((f32::NEG_INFINITY, r.height_at(xy)));
                } else if sim::motion::world::point_in_polygon(xy, &r.corners) {
                    out.push((r.eave - 0.12, r.height_at(xy).max(r.eave) + 0.08));
                }
            }
            None => {
                if in_walls {
                    out.push((f32::NEG_INFINITY, b.height));
                }
                let near_edge = nearest_on_boundary(&b.footprint, xy).1 <= PARAPET_OUT + 0.02;
                if near_edge && (in_walls || sim::motion::world::point_in_polygon(xy, &outset(&b.footprint, PARAPET_OUT))) {
                    out.push((b.height, b.height + PARAPET_RISE));
                }
            }
        }
        for (c, size) in roof_boxes(b, bi as usize) {
            let (dx, dz) = ((xy.x - c.x).abs(), (-xy.y - c.z).abs());
            if dx <= size.x * 0.5 && dz <= size.z * 0.5 {
                out.push((c.y - size.y * 0.5, c.y + size.y * 0.5));
            }
        }
    }
    out
}

pub fn inside_building(w: &World3D, p: bevy::prelude::Vec3) -> bool {
    solids_over(w, Vec2::new(p.x, -p.z)).iter().any(|&(lo, hi)| p.y >= lo && p.y < hi)
}

fn roof_top(w: &World3D, p: bevy::prelude::Vec3, margin: f32) -> Option<f32> {
    let solids = solids_over(w, Vec2::new(p.x, -p.z));
    let mut y = p.y;
    for _ in 0..8 {
        match solids.iter().filter(|&&(lo, hi)| y >= lo - margin && y < hi + margin).map(|&(_, hi)| hi + margin).reduce(f32::max) {
            Some(top) => y = top,
            None => break,
        }
    }
    (y > p.y).then_some(y)
}

pub fn ease_offset(prev: bevy::prelude::Vec3, want: bevy::prelude::Vec3, k: f32) -> bevy::prelude::Vec3 {
    use bevy::prelude::Quat;
    let (lp, lw) = (prev.length(), want.length());
    if lp < 1e-4 || lw < 1e-4 {
        return prev.lerp(want, k);
    }
    let turn = Quat::IDENTITY.slerp(Quat::from_rotation_arc(prev / lp, want / lw), k);
    turn * (prev / lp) * (lp + (lw - lp) * k)
}

pub const CAM_CLEARANCE: f32 = 0.2;
const SIGHT_STEPS: u32 = 24;
const OPEN_SHARE: f32 = 0.8;
const TURN_STEP: f32 = std::f32::consts::PI / 12.0;

pub const MANTLE_BAND_M: f32 = 0.6;
const MIN_VIEW_M: f32 = 0.9;

pub fn near_wall(w: &World3D, p: bevy::prelude::Vec3, margin: f32) -> bool {
    use bevy::prelude::Vec3;
    inside_building(w, p)
        || (0..8).any(|k| {
            let a = k as f32 * std::f32::consts::FRAC_PI_4;
            inside_building(w, p + Vec3::new(a.cos(), 0.0, a.sin()) * margin)
        })
}

pub fn near_scenery(w: &World3D, p: bevy::prelude::Vec3, target: bevy::prelude::Vec3, margin: f32) -> bool {
    use bevy::prelude::Vec3;
    inside_scenery(w, p, target)
        || (0..8).any(|k| {
            let a = k as f32 * std::f32::consts::FRAC_PI_4;
            inside_scenery(w, p + Vec3::new(a.cos(), 0.0, a.sin()) * margin, target)
        })
}

pub fn inside_scenery(w: &World3D, p: bevy::prelude::Vec3, target: bevy::prelude::Vec3) -> bool {
    let (xy, txy) = (Vec2::new(p.x, -p.z), Vec2::new(target.x, -target.z));
    if p.y < w.map().ground_height(xy) + 0.1 { return true; }
    let d2 = |a: Vec2, b: Vec2| (a.x - b.x).hypot(a.y - b.y);
    for (fi, on) in w.fences_near(xy, 0.5) {
        let f = w.fence(fi);
        let half = match f.material {
            sim::map::FenceMaterial::Hedge => 0.45,
            sim::map::FenceMaterial::Brick | sim::map::FenceMaterial::Stone => 0.15,
            _ => 0.07,
        };
        let top = f.height + w.map().ground_height(on);
        let holds_target = w.fences_near(txy, half).any(|(fj, _)| fj == fi) && target.y < top + 0.05;
        if d2(xy, on) <= half && p.y < top + 0.05 && (!holds_target || d2(xy, txy) > 0.7) {
            return true;
        }
    }
    let s = w.map().surface_at(xy);
    if matches!(s.kind, sim::map::SurfaceKind::Object | sim::map::SurfaceKind::Deck) && p.y < s.height + 0.05 {
        let car = w.under_car_floor(xy);
        let open_under_car = car.is_some_and(|g| p.y < g + sim::map::CAR_CLEARANCE_M);
        let same = car.is_none() && d2(xy, txy) < 0.6 && target.y < s.height + 0.05;
        if !open_under_car && !same {
            return true;
        }
    }
    for t in w.trees_near(xy, 14.0) {
        let d = d2(xy, t.pos);
        let canopy = t.canopy_z();
        if d < t.trunk_radius_m + 0.08 && p.y < t.base_m + t.height_m * 0.85 {
            return true;
        }
        let low = t.base_m + t.lowest_branch_m;
        let lower = (canopy - (canopy - low) * 0.75).max(low);
        let in_crown = |q: Vec2, y: f32| d2(q, t.pos) < t.crown_radius_m * 0.85 && y > lower && y < canopy - 0.05;
        if in_crown(xy, p.y) && !in_crown(txy, target.y) {
            return true;
        }
    }
    false
}

fn open_fraction(w: &World3D, target: bevy::prelude::Vec3, offset: bevy::prelude::Vec3) -> f32 {
    for i in 1..=SIGHT_STEPS {
        let p = target + offset * (i as f32 / SIGHT_STEPS as f32);
        if inside_building(w, p) || inside_scenery(w, p, target) {
            return (i - 1) as f32 / SIGHT_STEPS as f32;
        }
    }
    1.0
}

pub fn clear_camera(w: &World3D, target: bevy::prelude::Vec3, desired: bevy::prelude::Vec3) -> bevy::prelude::Vec3 {
    with_open(w, target, || clear_camera_in(w, target, desired))
}

fn clear_camera_in(w: &World3D, target: bevy::prelude::Vec3, desired: bevy::prelude::Vec3) -> bevy::prelude::Vec3 {
    use bevy::prelude::Quat;
    let offset = desired - target;
    let mut best = (open_fraction(w, target, offset), offset);
    if best.0 < OPEN_SHARE {
        for k in 1..=(std::f32::consts::PI / TURN_STEP) as u32 {
            for sign in [1.0_f32, -1.0] {
                let turned = Quat::from_rotation_y(sign * k as f32 * TURN_STEP) * offset;
                let f = open_fraction(w, target, turned);
                if f >= OPEN_SHARE {
                    best = (f, turned);
                    break;
                }
                if f > best.0 {
                    best = (f, turned);
                }
            }
            if best.0 >= OPEN_SHARE {
                break;
            }
        }
    }
    let len = offset.length();
    if best.0 * len < MIN_VIEW_M && len > 0.01 {
        let dir = best.1.normalize();
        for lift in [0.35_f32, 0.55, 0.75, 0.9] {
            let up = (dir * (1.0 - lift) + bevy::prelude::Vec3::Y * lift).normalize() * len;
            let f = open_fraction(w, target, up);
            if f * len > best.0 * len + 0.2 {
                best = (f, up);
            }
            if best.0 * len >= MIN_VIEW_M {
                break;
            }
        }
    }
    let (mut f, offset) = best;
    while f > 0.0 && (near_wall(w, target + offset * f, CAM_CLEARANCE) || near_scenery(w, target + offset * f, target, CAM_CLEARANCE)) {
        f = (f - 1.0 / SIGHT_STEPS as f32).max(0.0);
    }
    let mut cam = target + offset * f;
    if (cam - target).length() < 0.35 && OPEN.with(|o| o.get()).is_none() {
        let away = bevy::prelude::Vec3::new(offset.x, 0.0, offset.z).normalize_or_zero();
        for (h, s) in [(1.6_f32, 0.45_f32), (1.6, 0.25), (1.25, 0.35), (0.95, 0.3), (0.7, 0.25)] {
            let p = target + bevy::prelude::Vec3::Y * h + away * s;
            if near_wall(w, p, CAM_CLEARANCE * 0.5) {
                continue;
            }
            let over = solids_over(w, Vec2::new(p.x, -p.z)).iter().any(|&(lo, hi)| p.y > lo - CAM_MARGIN && p.y < hi + CAM_MARGIN);
            let clear_line = (1..=8).all(|i| {
                let q = target + (p - target) * (i as f32 / 8.0);
                !inside_building(w, q) && !inside_scenery(w, q, target)
            });
            if !over && clear_line {
                return p;
            }
        }
    }
    if let Some(bi) = OPEN.with(|o| o.get()) {
        let xy = Vec2::new(cam.x, -cam.z);
        let b = &w.map().buildings[bi as usize];
        if let Some(it) = w.interior(bi) {
            if sim::motion::world::point_in_polygon(xy, &b.footprint) {
                let txy = Vec2::new(target.x, -target.z);
                if let Some(l) = it.level_at(b, txy, target.y - 0.05).map(|li| it.levels[li]) {
                    let ceil = it.ceiling(b, &l, xy);
                    cam.y = cam.y.clamp(l.floor_z + 0.12, (ceil - 0.12).max(l.floor_z + 0.12));
                    return cam;
                }
            }
        }
    }
    let solids = solids_over(w, Vec2::new(cam.x, -cam.z));
    if let Some(&(lo, _)) = solids.iter().filter(|&&(lo, hi)| cam.y >= lo - CAM_MARGIN && cam.y < hi + CAM_MARGIN).min_by(|a, b| a.0.total_cmp(&b.0)) {
        if lo.is_finite() && target.y < lo - MANTLE_BAND_M && lo - CAM_MARGIN > 0.3 {
            cam.y = lo - CAM_MARGIN;
            return cam;
        }
    }
    if let Some(top) = roof_top(w, cam, CAM_MARGIN) {
        cam.y = top;
    }
    cam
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
            let t = d.traits();
            let base = if leg.run { t.run_ms } else { t.walk_ms } * if leg.sneak { sim::motion::body::SNEAK_FACTOR } else { 1.0 };
            let mag = (dist / (base * TICK).max(1e-4)).min(1.0);
            let dir = if dist > 1e-5 { Vec2::new(dx / dist * mag, dy / dist * mag) } else { Vec2::default() };
            let mut jump = false;
            if let Some(w) = leg.jump_within {
                if self.jumped_at.is_none() && dist <= w && d.body.mode == Mode::Ground {
                    jump = true;
                    self.jumped_at = Some(self.leg_time);
                }
            }
            return Some(Input { dir, run: leg.run, sneak: leg.sneak, jump });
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
