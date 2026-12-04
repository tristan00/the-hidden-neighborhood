
use sim::map::RoomKind;
use sim::map::Vec2;
use sim::humans::{Act, ActKind, Daylight, DriveEnd, Glance, Parking, PetKind, Role, RoutePoint, Season, Tendencies, WalkGrid, DAY_S};

use super::homes::{norm, Home};
use super::people::HomeKind;
use super::roads::{DRIVEWAY_V, GARAGE_V};

#[derive(Clone)]
pub struct Stream(u64);

impl Stream {
    pub fn new(seed: u64) -> Stream {
        Stream(seed ^ 0x9E37_79B9_7F4A_7C15)
    }
    pub fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) >> 40) as f32 / (1u64 << 24) as f32
    }
    pub fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.next()
    }
    pub fn pick(&mut self, n: usize) -> usize {
        ((self.next() * n as f32) as usize).min(n.saturating_sub(1))
    }
}

#[derive(Clone, Debug)]
pub struct CarPlan {
    pub car: u32,
    pub parking: Parking,
    pub door_side: Vec2,
    pub out_local: Vec<RoutePoint>,
    pub road_out: Vec<RoutePoint>,
    pub road_in: Vec<RoutePoint>,
    pub in_local: Vec<RoutePoint>,
    pub garage: Option<(u32, Vec2)>,
}

#[derive(Clone, Debug, Default)]
pub struct Duties {
    pub school_run: bool,
    pub dog_walks: Vec<f32>,
    pub bins: bool,
}

pub struct Ctx<'a> {
    pub grid: &'a WalkGrid,
    pub paths: &'a Paths,
    pub home: &'a Home,
    pub home_index: u32,
    pub car: Option<&'a CarPlan>,
    pub chair: Option<(u32, Vec2, Vec2)>,
    pub tend: Vec<Vec2>,
    pub front_pots: Vec<Vec2>,
    pub bins: Vec<Vec2>,
    pub play: Vec<Vec2>,
    pub season: Season,
    pub daylight: Vec<Daylight>,
    pub weekday: u8,
    pub days: u32,
    pub force_sit: Option<(u32, u32)>,
    pub age: u8,
    pub tend_of: Tendencies,
    pub duties: Duties,
    pub walk_off: Vec<Vec2>,
    pub stroll: Vec<Vec2>,
    pub school_bus: bool,
    pub taken_until: u8,
    pub cared_for: bool,
    pub bin_day: u8,
    pub flat_room: Option<Vec2>,
}

#[derive(Default)]
pub struct Paths(std::cell::RefCell<std::collections::HashMap<(u32, u32, u32, u32, u32, usize), Option<Vec<Vec2>>>>);

impl Ctx<'_> {
    fn find_path(&self, a: Vec2, b: Vec2, margin: f32, nodes: usize) -> Option<Vec<Vec2>> {
        let key = (a.x.to_bits(), a.y.to_bits(), b.x.to_bits(), b.y.to_bits(), margin.to_bits(), nodes);
        if let Some(path) = self.paths.0.borrow().get(&key) { return path.clone(); }
        let path = self.grid.find_path(a, b, margin, nodes);
        self.paths.0.borrow_mut().insert(key, path.clone());
        path
    }
}

struct Builder<'a> {
    cx: &'a Ctx<'a>,
    acts: Vec<(u32, Act)>,
    pos: Vec2,
    inside: bool,
    pub straight: u32,
    forced: u8,
    seed_glances: Vec<Glance>,
    pub dog_walks: Vec<(u32, Vec<Vec2>)>,
}

impl<'a> Builder<'a> {
    fn push(&mut self, t: u32, kind: ActKind, why: &str) {
        self.acts.push((t, Act { at_s: t, kind, why: why.to_string(), asleep: why == "asleep" }));
    }

    fn gate(&mut self, t: u32) -> bool {
        let Some((from, to)) = self.cx.force_sit else { return true };
        if self.forced == 0 && t >= from {
            self.forced = 1;
            let g = self.seed_glances.clone();
            self.sit_raw(from, g, "sitting in the garden");
        }
        if self.forced == 1 {
            if t < to {
                return false;
            }
            self.forced = 2;
            self.stay_in_raw(to, &[RoomKind::Kitchen], "making tea");
        }
        true
    }

    fn finish(&mut self) {
        if let Some((from, to)) = self.cx.force_sit {
            if self.forced == 0 {
                self.gate(from);
            }
            if self.forced == 1 {
                self.gate(to);
            }
        }
    }

    fn room(&self, want: &[RoomKind]) -> Vec2 {
        let h = self.cx.home;
        if let Some(r) = self.cx.flat_room {
            return r;
        }
        want.iter().find_map(|k| h.rooms.iter().find(|r| r.0 == *k).map(|r| r.1)).unwrap_or(h.front_in)
    }

    fn walk_out(&mut self, t: u32, to: Vec2) {
        let g = self.cx;
        let kerb = self.cx.home.prop.kerb;
        let found = g
            .find_path(self.pos, to, 40.0, 250_000)
            .or_else(|| g.find_path(self.pos, to, 90.0, 1_200_000))
            .or_else(|| {
                let mut a = g.find_path(self.pos, kerb, 60.0, 600_000)?;
                a.extend(g.find_path(kerb, to, 60.0, 600_000)?);
                Some(a)
            });
        let found = found.or_else(|| {
            let h = self.cx.home;
            let (bd, bi) = (h.prop.back_door?, h.back_in?);
            for (d0, i0, i1, d1) in [(bd, bi, h.front_in, h.prop.front_door), (h.prop.front_door, h.front_in, bi, bd)] {
                if let (Some(mut a), Some(b)) = (g.find_path(self.pos, d0, 40.0, 300_000), g.find_path(d1, to, 60.0, 600_000)) {
                    a.extend([i0, i1, d1]);
                    a.extend(b);
                    return Some(a);
                }
            }
            None
        });
        let p = match found {
            Some(p) => p,
            None => {
                self.straight += 1;
                vec![to]
            }
        };
        self.push(t, ActKind::Walk { path: p, inside: None }, "");
        self.pos = to;
    }

    fn out_door(&mut self, t: u32, back: bool) {
        if !self.inside {
            return;
        }
        let h = self.cx.home;
        let (din, dout) = match (back, h.back_in, h.prop.back_door) {
            (true, Some(i), Some(o)) => (i, o),
            _ => (h.front_in, h.prop.front_door),
        };
        self.push(t, ActKind::Walk { path: vec![din, dout], inside: Some(h.prop.home) }, "");
        self.pos = dout;
        self.inside = false;
    }

    fn stay_in(&mut self, t: u32, rooms: &[RoomKind], why: &str) {
        if self.gate(t) {
            self.stay_in_raw(t, rooms, why);
        }
    }

    fn stay_in_raw(&mut self, t: u32, rooms: &[RoomKind], why: &str) {
        let h = self.cx.home;
        if !self.inside {
            let back = h.prop.back_door.is_some_and(|b| self.pos.dist(b) < self.pos.dist(h.prop.front_door));
            let (dout, din) = if back { (h.prop.back_door.unwrap_or(h.prop.front_door), h.back_in.unwrap_or(h.front_in)) } else { (h.prop.front_door, h.front_in) };
            if self.pos.dist(dout) > 0.3 {
                self.walk_out(t, dout);
            }
            self.push(t, ActKind::Walk { path: vec![din], inside: Some(h.prop.home) }, "");
            self.pos = din;
            self.inside = true;
        }
        let to = self.room(rooms);
        if self.pos.dist(to) > 0.2 {
            self.push(t, ActKind::Walk { path: vec![to], inside: Some(h.prop.home) }, "");
            self.pos = to;
        }
        let facing = norm(h.centre - to + Vec2::new(0.01, 0.0));
        let name = rooms.first().map(|r| r.name().to_string());
        self.push(t, ActKind::Stay { pos: to, facing, inside: Some(h.prop.home), room: name }, why);
    }

    fn stay_out(&mut self, t: u32, at: Vec2, facing: Vec2, back: bool, why: &str) {
        if !self.gate(t) { return; }
        self.out_door(t, back);
        if self.pos.dist(at) > 0.3 {
            self.walk_out(t, at);
        }
        self.push(t, ActKind::Stay { pos: at, facing, inside: None, room: None }, why);
    }

    fn sit(&mut self, t: u32, glances: Vec<Glance>, why: &str) -> bool {
        self.gate(t) && self.sit_raw(t, glances, why)
    }

    fn sit_raw(&mut self, t: u32, glances: Vec<Glance>, why: &str) -> bool {
        let Some((seat, pos, _)) = self.cx.chair else { return false };
        self.out_door(t, true);
        self.walk_out(t, pos);
        self.push(t, ActKind::Sit { seat, glances }, why);
        true
    }

    fn drive_away(&mut self, t: u32, why: &str) -> bool {
        let Some(c) = self.cx.car else { return false };
        self.out_door(t, false);
        match c.garage {
            Some((door, front)) => {
                self.walk_out(t, front);
                self.push(t, ActKind::OpenGarage { door }, "opening the garage");
                self.push(t, ActKind::Walk { path: vec![c.door_side], inside: None }, "");
            }
            None => self.walk_out(t, c.door_side),
        }
        self.push(t, ActKind::EnterCar { car: c.car }, "");
        self.push(t, ActKind::Drive { car: c.car, route: c.out_local.clone(), end: DriveEnd::Wait }, "backing out");
        if let Some((door, _)) = c.garage {
            self.push(t, ActKind::CloseGarage { door }, "");
        }
        self.push(t, ActKind::Drive { car: c.car, route: c.road_out.clone(), end: DriveEnd::Away }, why);
        self.push(t, ActKind::Away, why);
        self.pos = c.door_side;
        true
    }

    fn drive_home(&mut self, t: u32) {
        let Some(c) = self.cx.car else { return };
        self.push(t, ActKind::Drive { car: c.car, route: c.road_in.clone(), end: DriveEnd::Wait }, "driving home");
        if let Some((door, _)) = c.garage {
            self.push(t, ActKind::OpenGarage { door }, "");
        }
        self.push(t, ActKind::Drive { car: c.car, route: c.in_local.clone(), end: DriveEnd::Park(c.parking) }, "parking");
        self.push(t, ActKind::ExitCar { car: c.car }, "");
        self.pos = c.door_side;
        if let Some((door, front)) = c.garage {
            self.push(t, ActKind::Walk { path: vec![front], inside: None }, "");
            self.pos = front;
            self.push(t, ActKind::CloseGarage { door }, "");
        }
    }

    fn walk_away(&mut self, t: u32, why: &str) -> bool {
        if self.cx.walk_off.len() < 2 {
            return false;
        }
        self.out_door(t, false);
        let kerb = self.cx.walk_off[0];
        if self.pos.dist(kerb) > 0.3 {
            self.walk_out(t, kerb);
        }
        self.push(t, ActKind::Walk { path: self.cx.walk_off[1..].to_vec(), inside: None }, why);
        self.push(t, ActKind::Away, why);
        self.pos = *self.cx.walk_off.last().unwrap_or(&kerb);
        true
    }

    fn walk_back(&mut self, t: u32, why: &str) {
        let mut back: Vec<Vec2> = self.cx.walk_off.clone();
        back.reverse();
        if back.len() >= 2 {
            self.push(t, ActKind::Walk { path: back[1..].to_vec(), inside: None }, why);
            self.pos = self.cx.walk_off[0];
        }
    }

    fn away_and_back(&mut self, t0: u32, t1: u32, why: &str) {
        if let Some((from, to)) = self.cx.force_sit {
            if t0 < to && t1 > from {
                return;
            }
        }
        if !self.gate(t0) {
            return;
        }
        if self.drive_away(t0, why) {
            self.drive_home(t1);
        } else if self.walk_away(t0, why) {
            self.walk_back(t1, "coming home");
        }
    }

    fn bus_away(&mut self, t_out: u32, t_bus: u32) {
        if !self.gate(t_out) {
            return;
        }
        self.out_door(t_out, false);
        let kerb = self.cx.home.prop.kerb;
        self.walk_out(t_out, kerb);
        let face = norm(kerb - self.cx.home.centre);
        self.push(t_out, ActKind::Stay { pos: kerb, facing: face, inside: None, room: None }, "waiting for the school bus");
        self.push(t_bus, ActKind::Away, "on the school bus");
    }

    fn dog_walk(&mut self, t: u32) {
        if self.cx.stroll.len() < 2 || !self.gate(t) {
            return;
        }
        self.out_door(t, false);
        let start = self.pos;
        let kerb = self.cx.stroll[0];
        let mut path: Vec<Vec2> = self.cx.find_path(start, kerb, 30.0, 120_000).unwrap_or_else(|| vec![kerb]);
        path.extend(self.cx.stroll[1..].iter().copied());
        let mut back = self.cx.find_path(kerb, self.cx.home.prop.front_door, 30.0, 120_000).unwrap_or_else(|| vec![self.cx.home.prop.front_door]);
        path.append(&mut back);
        let mut whole = vec![start];
        whole.extend(path.iter().copied());
        self.dog_walks.push((t, whole));
        self.push(t, ActKind::Walk { path, inside: None }, "walking the dog");
        self.pos = self.cx.home.prop.front_door;
    }
}

fn hm(day: u32, h: f32) -> u32 {
    day * DAY_S + (h * 3600.0).max(0.0) as u32
}

pub fn glances(s: &mut Stream) -> Vec<Glance> {
    let mut out = Vec::new();
    let mut t = s.range(4.0, 8.0);
    for _ in 0..4 {
        let side = if s.next() < 0.5 { 1.0 } else { -1.0 };
        let hold = s.range(1.5, 3.0);
        out.push(Glance { after_s: t, yaw_deg: side * s.range(35.0, 60.0), hold_s: hold });
        t += hold + s.range(6.0, 14.0);
    }
    out
}

fn garden_weather(season: Season) -> bool {
    !matches!(season, Season::Winter)
}

pub const SCHOOL_OUT_H: f32 = 7.65;
pub const SCHOOL_BACK_H: f32 = 15.3;

pub fn week(cx: &Ctx, role: Role, s: &mut Stream) -> (Vec<(u32, Act)>, u32, Vec<(u32, Vec<Vec2>)>) {
    let seed_glances = glances(s);
    let mut b = Builder { cx, acts: Vec::new(), pos: cx.flat_room.unwrap_or(cx.home.front_in), inside: true, straight: 0, forced: 0, seed_glances, dog_walks: Vec::new() };
    let t = cx.tend_of;
    let ch = t.chronotype_min as f32 / 60.0;
    let j = |s: &mut Stream| s.range(-0.15, 0.15);
    let g = t.gardener;
    for day in 0..cx.days {
        let wd = ((cx.weekday as u32 - 1 + day) % 7 + 1) as u8;
        let weekend = wd >= 6;
        let dl = cx.daylight.get(day as usize).or(cx.daylight.last()).copied().unwrap_or(Daylight { sunrise_s: 6 * 3600, sunset_s: 20 * 3600 });
        let light_until = dl.sunset_s as f32 / 3600.0 - 0.3;
        let garden = garden_weather(cx.season) && cx.home.back_garden_m2 > 6.0;
        let warm = matches!(cx.season, Season::Spring | Season::Summer);
        let tend = |s: &mut Stream| -> Option<Vec2> { (!cx.tend.is_empty()).then(|| cx.tend[s.pick(cx.tend.len())]) };
        let tend_facing = |at: Vec2| norm(cx.home.centre - at);
        let garden_today = |s: &mut Stream, p: f32| garden && s.next() < (g * p).min(0.95);
        if day == 0 {
            b.stay_in(0, &[RoomKind::Bedroom], "asleep");
        }
        let walks: Vec<f32> = cx.duties.dog_walks.clone();
        let early_walk = walks.iter().copied().find(|&h| h < 9.0);
        let late_walks: Vec<f32> = walks.iter().copied().filter(|&h| h >= 9.0).collect();
        let school_day = !weekend;
        match role {
            Role::Commuter => {
                if !weekend {
                    if let Some(h) = early_walk {
                        b.dog_walk(hm(day, h + ch * 0.5 + j(s) * 0.3));
                    }
                    b.stay_in(hm(day, 6.6 + ch * 0.5 + j(s)), &[RoomKind::Kitchen], "breakfast");
                    let mut leave = 7.4 + ch * 0.5 + j(s);
                    if cx.duties.school_run {
                        if b.walk_away(hm(day, SCHOOL_OUT_H), "taking the children to school") {
                            b.walk_back(hm(day, SCHOOL_OUT_H + 0.35), "back from the school run");
                        }
                        leave = SCHOOL_OUT_H + 0.45;
                    }
                    b.away_and_back(hm(day, leave), hm(day, 17.6 + ch * 0.5 + j(s)), "off to work");
                    b.stay_in(hm(day, 17.9), &[RoomKind::Kitchen], "cooking dinner");
                    for &h in &late_walks {
                        b.dog_walk(hm(day, h.max(18.2) + j(s) * 0.3));
                    }
                    if warm && light_until > 19.5 && garden_today(s, 1.6) {
                        if let Some(at) = tend(s) {
                            b.stay_out(hm(day, 19.0 + j(s)), at, tend_facing(at), true, "watering the garden");
                        }
                    }
                    let (tv, bed) = (20.6 + ch + j(s), 22.8 + ch + j(s));
                    b.evening_bins(day, wd, tv, &[RoomKind::Living], "watching television", bed, s);
                } else {
                    b.weekend_day(s, day, wd, ch, light_until, garden, early_walk, &late_walks);
                }
            }
            Role::Retiree => {
                if let Some(h) = early_walk {
                    b.dog_walk(hm(day, h + ch * 0.6 + j(s) * 0.3));
                }
                b.stay_in(hm(day, 7.4 + ch + j(s)), &[RoomKind::Kitchen], "breakfast");
                if garden && dl.sunrise_s < 9 * 3600 && garden_today(s, 2.0) {
                    if let Some(at) = tend(s) {
                        b.stay_out(hm(day, 9.0 + ch * 0.5 + j(s)), at, tend_facing(at), true, "watering the beds");
                    }
                    if let Some(&p) = cx.front_pots.first() {
                        b.stay_out(hm(day, 9.6 + ch * 0.5), p, tend_facing(p), false, "watering the front pots");
                    }
                }
                b.stay_in(hm(day, 10.0 + j(s)), &[RoomKind::Living], "the crossword");
                if wd == 2 || wd == 5 {
                    b.away_and_back(hm(day, 10.5 + j(s)), hm(day, 12.0 + j(s)), "shopping");
                }
                b.stay_in(hm(day, 12.4 + j(s)), &[RoomKind::Kitchen], "lunch");
                let sit_until = if warm { 16.6_f32.min(light_until) } else { 15.0_f32.min(light_until) };
                if garden && sit_until > 14.0 && cx.chair.is_some() && (cx.force_sit.is_some() || s.next() < (0.4 + g).min(0.95)) {
                    let gl = glances(s);
                    b.sit(hm(day, 13.4 + j(s) * 0.5), gl, "sitting in the garden");
                    b.stay_in(hm(day, sit_until), &[RoomKind::Kitchen], "making tea");
                } else if garden && light_until > 15.0 && garden_today(s, 1.2) {
                    if let Some(at) = tend(s) {
                        b.stay_out(hm(day, 14.0 + j(s)), at, tend_facing(at), true, "pottering in the garden");
                        b.stay_in(hm(day, 14.0 + 0.5 + 1.5 * g), &[RoomKind::Living], "a rest");
                    }
                }
                for &h in &late_walks {
                    b.dog_walk(hm(day, h.min(17.0) + j(s) * 0.3));
                }
                let (tv, bed) = (17.5 + j(s), 22.0 + ch + j(s));
                b.evening_bins(day, wd, tv, &[RoomKind::Living], "the news", bed, s);
            }
            Role::HomeWorker | Role::Carer => {
                if let Some(h) = early_walk {
                    b.dog_walk(hm(day, h + ch * 0.5 + j(s) * 0.3));
                }
                b.stay_in(hm(day, 7.0 + ch * 0.5 + j(s)), &[RoomKind::Kitchen], if role == Role::Carer { "breakfast for everyone" } else { "coffee" });
                if !weekend {
                    if cx.duties.school_run && b.walk_away(hm(day, SCHOOL_OUT_H), "taking the children to school") {
                        b.walk_back(hm(day, SCHOOL_OUT_H + 0.4), "back from the school run");
                    }
                    let work = if role == Role::Carer { &[RoomKind::Kitchen, RoomKind::Living][..] } else { &[RoomKind::Office, RoomKind::Dining, RoomKind::Living][..] };
                    b.stay_in(hm(day, 8.5 + j(s)), work, if role == Role::Carer { "housework" } else { "working" });
                    if garden && light_until > 11.5 && garden_today(s, 1.4) {
                        if let Some(at) = tend(s) {
                            let t0 = if role == Role::Carer { 10.5 } else { 12.6 };
                            b.stay_out(hm(day, t0 + j(s)), at, tend_facing(at), true, if role == Role::Carer { "in the garden with the little one" } else { "lunch outside" });
                        }
                    }
                    b.stay_in(hm(day, 13.2 + j(s)), work, if role == Role::Carer { "lunch and a nap for the little one" } else { "working" });
                    if role == Role::Carer && (wd == 2 || wd == 5) {
                        b.away_and_back(hm(day, 13.5 + j(s)), hm(day, 14.8 + j(s)), "shopping");
                    }
                    if cx.duties.school_run && b.walk_away(hm(day, SCHOOL_BACK_H - 0.4), "fetching the children from school") {
                        b.walk_back(hm(day, SCHOOL_BACK_H), "home with the children");
                    }
                    if role == Role::HomeWorker && wd == 4 {
                        b.away_and_back(hm(day, 17.8 + j(s)), hm(day, 19.4 + j(s)), "the gym");
                    }
                    for &h in &late_walks {
                        b.dog_walk(hm(day, h + j(s) * 0.3));
                    }
                    b.stay_in(hm(day, 18.0 + j(s)), &[RoomKind::Kitchen], "cooking dinner");
                    let (tv, bed) = (20.3 + ch + j(s), 23.0 + ch + j(s));
                    b.evening_bins(day, wd, tv, &[RoomKind::Living], "watching television", bed, s);
                } else {
                    b.weekend_day(s, day, wd, ch, light_until, garden, None, &late_walks);
                }
            }
            Role::ShiftWorker => {
                if (2..=6).contains(&wd) {
                    if day == 0 {
                    } else if b.gate(hm(day, 1.8)) {
                        if cx.car.is_some() {
                            b.drive_home(hm(day, 1.8 + j(s) * 0.5));
                        } else {
                            b.walk_back(hm(day, 1.8 + j(s) * 0.5), "home from the late shift");
                        }
                    }
                    b.stay_in(hm(day, 2.0), &[RoomKind::Bedroom], "asleep");
                }
                b.stay_in(hm(day, 12.5 + ch * 0.5 + j(s)), &[RoomKind::Kitchen], "breakfast at lunchtime");
                for &h in walks.iter() {
                    b.dog_walk(hm(day, h.clamp(13.0, 16.5) + j(s) * 0.3));
                }
                if garden && light_until > 16.0 && garden_today(s, 1.0) {
                    if let Some(at) = tend(s) {
                        b.stay_out(hm(day, 15.5 + j(s)), at, tend_facing(at), true, "out in the garden");
                    }
                }
                b.stay_in(hm(day, 15.8), &[RoomKind::Living], "gaming");
                if wd <= 5 {
                    if let Some((_, why, dt)) = b.bin_event(wd, s) {
                        b.do_bins(day, 16.5 + j(s) * 0.2, why, dt, true);
                    }
                    let t = hm(day, 17.2 + j(s));
                    if b.gate(t) && !b.drive_away(t, "the late shift") {
                        b.walk_away(t, "the late shift");
                    }
                } else {
                    if let Some((at, why, dt)) = b.bin_event(wd, s) {
                        b.do_bins(day, at.clamp(16.5, 23.5), why, dt, true);
                    }
                    b.stay_in(hm(day, 23.9), &[RoomKind::Bedroom], "asleep");
                }
            }
            Role::Student => {
                let wake = 8.8 + ch + j(s);
                b.stay_in(hm(day, wake), &[RoomKind::Kitchen], "a late breakfast");
                if let Some(h) = early_walk {
                    let walk_h = if !weekend { wake + 0.25 } else { h.max(wake + 0.3) + j(s) * 0.3 };
                    b.dog_walk(hm(day, walk_h));
                }
                if !weekend {
                    b.away_and_back(hm(day, (wake + 0.8).max(9.5)), hm(day, 16.0 + ch * 0.5 + j(s)), "off to classes");
                    b.stay_in(hm(day, 16.4 + j(s)), &[RoomKind::Bedroom, RoomKind::Living], "studying");
                    for &h in &late_walks {
                        b.dog_walk(hm(day, h.max(17.2) + j(s) * 0.3));
                    }
                } else {
                    if garden && light_until > 15.0 && garden_today(s, 1.0) {
                        if let Some(at) = tend(s) {
                            b.stay_out(hm(day, 13.0 + j(s)), at, tend_facing(at), true, "out in the garden");
                        }
                        b.stay_in(hm(day, 14.0 + j(s)), &[RoomKind::Living], "on the phone");
                    }
                    for &h in &late_walks {
                        b.dog_walk(hm(day, h.max(14.5) + j(s) * 0.3));
                    }
                }
                b.stay_in(hm(day, 19.0 + j(s)), &[RoomKind::Kitchen], "dinner");
                if wd == 5 || wd == 6 {
                    if let Some((at, why, dt)) = b.bin_event(wd, s) {
                        b.do_bins(day, at.clamp(19.5, 20.5), why, dt, true);
                    }
                    b.away_and_back(hm(day, 21.0 + j(s)), hm(day, 24.6 + ch * 0.5 + j(s)), "out with friends");
                    b.stay_in(hm(day, 24.8 + ch * 0.5), &[RoomKind::Bedroom], "asleep");
                } else {
                    let (tv, bed) = (20.0 + j(s), 24.0 + ch * 0.6 + j(s));
                    b.evening_bins(day, wd, tv, &[RoomKind::Bedroom, RoomKind::Living], "gaming", bed, s);
                }
            }
            Role::Child => {
                let age = cx.age;
                let bed = if age < 6 { 19.3 } else if age < 10 { 20.0 } else if age < 14 { 21.0 } else { 22.3 };
                let play = |s: &mut Stream| -> Option<Vec2> {
                    if !cx.play.is_empty() {
                        Some(cx.play[s.pick(cx.play.len())])
                    } else {
                        (!cx.tend.is_empty()).then(|| cx.tend[s.pick(cx.tend.len())])
                    }
                };
                let outdoors = garden && light_until > 16.5;
                if school_day && (age >= 4 || !cx.cared_for) {
                    b.stay_in(hm(day, 7.0 + ch * 0.3 + j(s) * 0.3), &[RoomKind::Kitchen], "breakfast");
                    let to_school = if age >= 4 { "off to school" } else { "off to nursery" };
                    if cx.school_bus && age >= 5 {
                        b.bus_away(hm(day, SCHOOL_OUT_H - 0.25), hm(day, SCHOOL_OUT_H - 0.1));
                        if b.gate(hm(day, SCHOOL_BACK_H)) {
                            let kerb = cx.home.prop.kerb;
                            b.push(hm(day, SCHOOL_BACK_H), ActKind::Stay { pos: kerb, facing: cx.home.front_dir, inside: None, room: None }, "off the school bus");
                            b.pos = kerb;
                        }
                    } else if b.walk_away(hm(day, SCHOOL_OUT_H), to_school) {
                        b.walk_back(hm(day, SCHOOL_BACK_H), "home from school");
                    }
                    b.stay_in(hm(day, SCHOOL_BACK_H + 0.4), &[RoomKind::Kitchen], "a snack");
                    if outdoors && warm || outdoors && age < 12 && s.next() < 0.5 {
                        if let Some(at) = play(s) {
                            b.stay_out(hm(day, 16.0 + j(s)), at, tend_facing(at), true, "playing in the garden");
                        }
                    }
                    b.stay_in(hm(day, 17.3 + j(s)), &[RoomKind::Bedroom], if age >= 8 { "homework" } else { "playing" });
                } else {
                    b.stay_in(hm(day, 7.6 + ch * 0.3 + j(s)), &[RoomKind::Kitchen], "breakfast");
                    b.stay_in(hm(day, 8.5 + j(s)), &[RoomKind::Living], "cartoons");
                    if garden && light_until > 12.0 && (warm || s.next() < 0.4) {
                        if let Some(at) = play(s) {
                            b.stay_out(hm(day, 10.5 + j(s)), at, tend_facing(at), true, "playing in the garden");
                        }
                        b.stay_in(hm(day, 12.0 + j(s)), &[RoomKind::Kitchen], "lunch");
                        if outdoors {
                            if let Some(at) = play(s) {
                                b.stay_out(hm(day, 15.0 + j(s)), at, tend_facing(at), true, "playing outside");
                            }
                        }
                    } else {
                        b.stay_in(hm(day, 12.0 + j(s)), &[RoomKind::Kitchen], "lunch");
                    }
                    if weekend && wd == 6 && age >= 6 {
                        b.away_and_back(hm(day, 13.5 + j(s)), hm(day, 14.8 + j(s)), "at a friend's");
                    }
                    b.stay_in(hm(day, 16.8 + j(s)), &[RoomKind::Living], "playing");
                }
                b.stay_in(hm(day, 18.2 + j(s) * 0.5), &[RoomKind::Kitchen], "dinner");
                let tv = 18.8 + j(s) * 0.5;
                b.evening_bins(day, wd, tv, &[RoomKind::Living], "television", bed + ch * 0.3, s);
            }
            Role::Staff | Role::Shopper | Role::Pedestrian => {}
        }
    }
    b.finish();
    clamp_monotonic(&mut b.acts);
    (b.acts, b.straight, b.dog_walks)
}

fn clamp_monotonic(acts: &mut [(u32, Act)]) {
    let mut t = 0;
    for a in acts.iter_mut() {
        a.0 = a.0.max(t);
        a.1.at_s = a.0;
        t = a.0;
    }
}

impl Builder<'_> {
    fn bin_event(&self, wd: u8, s: &mut Stream) -> Option<(f32, &'static str, f32)> {
        if !self.cx.duties.bins || self.cx.bins.is_empty() { return None }
        let t = self.cx.tend_of;
        let j = s.range(-0.15, 0.15);
        if wd % 7 + 1 == self.cx.bin_day {
            let at = if t.tidy > 0.6 { 19.6 } else { 21.2 };
            Some((at + j * 0.5, "bins out", 0.15))
        } else if wd == self.cx.bin_day {
            let at = if t.tidy > 0.6 { 17.95 } else if t.tidy > 0.3 { 20.9 } else { 21.4 };
            Some((at, "bins in", 0.1))
        } else {
            None
        }
    }

    fn do_bins(&mut self, day: u32, at: f32, why: &str, back_dt: f32, return_inside: bool) {
        let bin = self.cx.bins[0];
        let face = norm(self.cx.home.prop.kerb - bin);
        self.stay_out(hm(day, at), bin, face, false, why);
        if return_inside {
            self.stay_in(hm(day, at + back_dt), &[RoomKind::Living], "back in");
        }
    }

    fn evening_bins(&mut self, day: u32, wd: u8, tv_h: f32, tv_rooms: &[RoomKind], tv_why: &str, bed_h: f32, s: &mut Stream) {
        if let Some((at, why, dt)) = self.bin_event(wd, s) {
            let min_h = self.acts.last().map_or(0.0, |a| a.0.saturating_sub(day * DAY_S) as f32 / 3600.0);
            let at = at.max(min_h + 0.1).min(bed_h - 0.3);
            if at < tv_h {
                self.do_bins(day, at, why, dt, false);
                self.stay_in(hm(day, tv_h), tv_rooms, tv_why);
            } else {
                self.stay_in(hm(day, tv_h), tv_rooms, tv_why);
                self.do_bins(day, at, why, dt, true);
            }
        } else {
            self.stay_in(hm(day, tv_h), tv_rooms, tv_why);
        }
        self.stay_in(hm(day, bed_h), &[RoomKind::Bedroom], "asleep");
    }

    fn weekend_day(&mut self, s: &mut Stream, day: u32, wd: u8, ch: f32, light_until: f32, garden: bool, early_walk: Option<f32>, late_walks: &[f32]) {
        let j = |s: &mut Stream| s.range(-0.15, 0.15);
        let g = self.cx.tend_of.gardener;
        if let Some(h) = early_walk {
            self.dog_walk(hm(day, h + 1.0 + ch + j(s) * 0.3));
        }
        self.stay_in(hm(day, 8.5 + ch + j(s)), &[RoomKind::Kitchen], "a late breakfast");
        if wd == 6 {
            self.away_and_back(hm(day, 10.0 + j(s)), hm(day, 11.6 + j(s)), "shopping");
            self.stay_in(hm(day, 11.9), &[RoomKind::Kitchen], "putting the shopping away");
        }
        if light_until > 15.0 && garden && s.next() < (g * 1.8).min(0.95) && !self.cx.tend.is_empty() {
            let at = self.cx.tend[s.pick(self.cx.tend.len())];
            let why = if self.cx.season == Season::Autumn { "raking leaves" } else if s.next() < 0.5 { "weeding" } else { "mowing" };
            self.stay_out(hm(day, 13.0 + j(s)), at, norm(self.cx.home.centre - at), true, why);
            self.stay_in(hm(day, 13.0 + 0.6 + 2.0 * g), &[RoomKind::Living], "reading");
        }
        for &h in late_walks {
            self.dog_walk(hm(day, h + j(s) * 0.3));
        }
        self.stay_in(hm(day, 18.0 + j(s)), &[RoomKind::Kitchen], "cooking dinner");
        let (tv, bed) = (19.5 + ch + j(s), 23.3 + ch + j(s));
        self.evening_bins(day, wd, tv, &[RoomKind::Living], "watching a film", bed, s);
    }
}

pub struct PetCtx<'a> {
    pub kind: PetKind,
    pub home: &'a Home,
    pub garden: Vec<Vec2>,
    pub roam: Vec<Vec2>,
    pub walks: Vec<(u32, Vec<Vec2>)>,
    pub daylight: Vec<Daylight>,
    pub days: u32,
}

pub fn pet_week(cx: &PetCtx, s: &mut Stream) -> Vec<(u32, Act)> {
    let mut acts: Vec<(u32, Act)> = Vec::new();
    let push = |acts: &mut Vec<(u32, Act)>, t: u32, kind: ActKind, why: &str| acts.push((t, Act { at_s: t, kind, why: why.to_string(), asleep: why == "asleep" }));
    let door = cx.home.prop.back_door.unwrap_or(cx.home.prop.front_door);
    push(&mut acts, 0, ActKind::Away, "indoors");
    let mut walks = cx.walks.clone();
    walks.sort_by_key(|w| w.0);
    for day in 0..if cx.home.kind == HomeKind::Flat { 0 } else { cx.days } {
        let dl = cx.daylight.get(day as usize).or(cx.daylight.last()).copied().unwrap_or(Daylight { sunrise_s: 6 * 3600, sunset_s: 20 * 3600 });
        match cx.kind {
            PetKind::Dog => {
                for (h, mins) in [(6.7 + s.range(-0.2, 0.3), 12.0), (21.8 + s.range(-0.2, 0.4), 8.0)] {
                    if let Some(&spot) = cx.garden.get(s.pick(cx.garden.len().max(1))) {
                        let t = hm(day, h);
                        push(&mut acts, t, ActKind::Walk { path: vec![door, spot], inside: None }, "let out into the garden");
                        push(&mut acts, t, ActKind::Stay { pos: spot, facing: norm(door - spot), inside: None, room: None }, "sniffing round the garden");
                        let back = t + (mins * 60.0) as u32;
                        push(&mut acts, back, ActKind::Walk { path: vec![door], inside: None }, "called in");
                        push(&mut acts, back, ActKind::Away, "indoors");
                    }
                }
            }
            PetKind::Cat => {
                let mut t = hm(day, 7.3 + s.range(-0.3, 0.6));
                let home_by = (dl.sunset_s + (s.range(0.2, 1.2) * 3600.0) as u32).min(22 * 3600) + day * DAY_S;
                let mut at = door;
                push(&mut acts, t, ActKind::Walk { path: vec![door], inside: None }, "let out");
                while t + 1800 < home_by {
                    let own = cx.roam.is_empty() || s.next() < 0.55;
                    let pool = if own { &cx.garden } else { &cx.roam };
                    let Some(&spot) = pool.get(s.pick(pool.len().max(1))) else { break };
                    push(&mut acts, t, ActKind::Walk { path: vec![spot], inside: None }, if own { "prowling its yard" } else { "visiting the neighbours' yard" });
                    let stay = s.range(0.5, 2.5);
                    push(&mut acts, t, ActKind::Stay { pos: spot, facing: norm(at - spot + Vec2::new(0.01, 0.0)), inside: None, room: None }, if s.next() < 0.5 { "lying in the sun" } else { "watching" });
                    at = spot;
                    t += (stay * 3600.0) as u32;
                }
                push(&mut acts, home_by, ActKind::Walk { path: vec![door], inside: None }, "home for the night");
                push(&mut acts, home_by, ActKind::Away, "shut in for the night");
            }
        }
    }
    for (t, path) in walks.into_iter().filter(|(_, p)| p.len() >= 2) {
        push(&mut acts, t, ActKind::Walk { path: path[1..].to_vec(), inside: None }, "out for a walk");
        push(&mut acts, t, ActKind::Away, "indoors");
    }
    acts.sort_by_key(|a| a.0);
    clamp_monotonic(&mut acts);
    acts
}

pub fn local_routes(parking: &Parking, join_out: Vec2, join_in: Vec2, garage_front: Option<Vec2>, drive: &[Vec2]) -> (Vec<RoutePoint>, Vec<RoutePoint>) {
    let rp = |p: Vec2, v: f32| RoutePoint { p, v_max: v };
    match *parking {
        Parking::Street { pos, heading } => (vec![rp(pos + heading * 6.0, DRIVEWAY_V), rp(join_out, DRIVEWAY_V)], vec![rp(join_in, DRIVEWAY_V), rp(pos, DRIVEWAY_V)]),
        Parking::Garage { pos, .. } | Parking::Driveway { pos, .. } => {
            let gar = matches!(parking, Parking::Garage { .. }).then(|| garage_front.unwrap_or(pos));
            let mut out: Vec<RoutePoint> = gar.into_iter().map(|f| rp(f, GARAGE_V)).chain(drive.iter().map(|&p| rp(p, DRIVEWAY_V))).collect();
            out.push(rp(join_out, DRIVEWAY_V));
            let mut inn: Vec<RoutePoint> = std::iter::once(rp(join_in, DRIVEWAY_V)).chain(drive.iter().rev().map(|&p| rp(p, DRIVEWAY_V))).collect();
            if let Some(f) = gar { inn.push(rp(f, GARAGE_V)); }
            inn.push(rp(pos, if gar.is_some() { GARAGE_V } else { DRIVEWAY_V }));
            (out, inn)
        }
    }
}
