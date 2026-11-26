//! A person's week, act by act, from their role, age, tendencies, the household's duties, the day of the week, the
//! season and the daylight: when they get up, go to work, school or class (out to the car, the garage door, the
//! drive off the map; or on foot along the sidewalk off the map, or to the school bus at the kerb) and come home,
//! take the children to school, cook, watch television, work in the garden, sit out in it, walk the dog, take the bins
//! out and in, and go to bed. Every walk gets its path here and every drive its route, so the town only plays it back.
//!
//! Tendencies shape the week: the **chronotype** moves the day earlier or later (work and school times by half as
//! much); the **gardener** share decides how often and how long they are out in the garden; **tidy** people take the
//! bins in the morning they are emptied, others leave them out till the evening or the next day.
//!
//! Pets (`pet_week`): dogs are let out into the back garden first thing and last thing, and walked on the street by
//! their walker (the same path, at the same time); cats go out in the morning, roam their own yard and the
//! neighbours' and are shut in at night. An animal shut indoors is `Away`.

use sim::map::RoomKind;
use sim::map::Vec2;
use sim::humans::{Act, ActKind, Daylight, DriveEnd, Glance, Parking, PetKind, Role, RoutePoint, Season, Tendencies, WalkGrid, DAY_S};

use super::homes::{dist, norm, Home};
use super::people::HomeKind;
use super::roads::{DRIVEWAY_V, GARAGE_V};

/// A deterministic stream for the small variations (jitter of a few minutes, which way a glance goes).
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

/// A car's drives, planned once per car.
#[derive(Clone, Debug)]
pub struct CarPlan {
    pub car: u32,
    pub parking: Parking,
    /// Where the driver stands to get in.
    pub door_side: Vec2,
    /// Parking to the road (reversing out of a garage or a driveway along its centre line), then the road to the edge
    /// of the map.
    pub out_local: Vec<RoutePoint>,
    pub road_out: Vec<RoutePoint>,
    /// The edge of the map back to the road by the house, then along the drive into the parking spot.
    pub road_in: Vec<RoutePoint>,
    pub in_local: Vec<RoutePoint>,
    /// The garage door and where to stand in front of it.
    pub garage: Option<(u32, Vec2)>,
}

/// The household's duties this person has.
#[derive(Clone, Debug, Default)]
pub struct Duties {
    /// Takes the household's children who do not go alone to school (on foot, along the sidewalk off the map) and
    /// fetches them in the afternoon.
    pub school_run: bool,
    /// Walks the dog: the hours of the day it starts the walks.
    pub dog_walks: Vec<f32>,
    /// Takes the bins out the evening before collection and in again.
    pub bins: bool,
}

/// What a person's plan is built from.
pub struct Ctx<'a> {
    pub grid: &'a WalkGrid,
    pub home: &'a Home,
    pub home_index: u32,
    pub car: Option<&'a CarPlan>,
    /// The garden chair (a thing) and the beds and pots they look after.
    pub chair: Option<(u32, Vec2, Vec2)>,
    pub tend: Vec<Vec2>,
    pub front_pots: Vec<Vec2>,
    pub bins: Vec<Vec2>,
    /// Where children play outside (the play set, the lawn).
    pub play: Vec<Vec2>,
    pub season: Season,
    pub daylight: Vec<Daylight>,
    /// Weekday of the start day (1 = Monday).
    pub weekday: u8,
    /// How many days to plan.
    pub days: u32,
    /// The dev level wants this person in the garden chair over this window (absolute seconds), whatever their
    /// routine says: everything else in the window is dropped.
    pub force_sit: Option<(u32, u32)>,
    pub age: u8,
    pub tend_of: Tendencies,
    pub duties: Duties,
    /// On foot off the map: from the kerb along the sidewalk to the edge of the map (empty: no street to walk).
    pub walk_off: Vec<Vec2>,
    /// The dog's stroll from the kerb and back to it.
    pub stroll: Vec<Vec2>,
    /// Children wait at the kerb for the school bus (North America) instead of walking to school.
    pub school_bus: bool,
    /// Children this young or younger are taken to school (or nursery) by the school-run adult.
    pub taken_until: u8,
    /// A household member stays home with this child (under 4) all day: no nursery.
    pub cared_for: bool,
    /// Collection day (1 = Monday): the bins go out the evening before.
    pub bin_day: u8,
    /// In a block of flats: the room of their flat (all their indoor time is there).
    pub flat_room: Option<Vec2>,
}

/// Builds the acts with absolute times (seconds after midnight of the start day) and keeps track of where the
/// person is.
struct Builder<'a> {
    cx: &'a Ctx<'a>,
    acts: Vec<(u32, Act)>,
    pos: Vec2,
    inside: bool,
    /// Path failures (no walkable way found: walked straight).
    pub straight: u32,
    /// The forced sit: 0 not yet, 1 sitting, 2 done.
    forced: u8,
    seed_glances: Vec<Glance>,
    /// The dog walks made: (start time, the path from the front door round and back).
    pub dog_walks: Vec<(u32, Vec<Vec2>)>,
}

impl<'a> Builder<'a> {
    fn push(&mut self, t: u32, kind: ActKind, why: &str) {
        self.acts.push((t, Act { at_s: t, kind, why: why.to_string() }));
    }

    /// Whether a routine step at `t` goes ahead; inserts the forced sit (and the walk back in after it) when its
    /// window comes.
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
        let g = self.cx.grid;
        let kerb = self.cx.home.prop.kerb;
        // The way there; failing that, a wider search; failing that, by way of the home's kerb (its path to the street
        // is known to exist).
        let found = g
            .find_path(self.pos, to, 40.0, 250_000)
            .or_else(|| g.find_path(self.pos, to, 90.0, 1_200_000))
            .or_else(|| {
                let mut a = g.find_path(self.pos, kerb, 60.0, 600_000)?;
                a.extend(g.find_path(kerb, to, 60.0, 600_000)?);
                Some(a)
            });
        // Or through the house: out of one door, in at the other.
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

    /// Leave the house by the front (or back) door.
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

    /// Go inside (by the nearer door) to a room and stay there.
    fn stay_in(&mut self, t: u32, rooms: &[RoomKind], why: &str) {
        if self.gate(t) {
            self.stay_in_raw(t, rooms, why);
        }
    }

    fn stay_in_raw(&mut self, t: u32, rooms: &[RoomKind], why: &str) {
        let h = self.cx.home;
        if !self.inside {
            let back = match h.prop.back_door {
                Some(b) => dist(self.pos, b) < dist(self.pos, h.prop.front_door),
                None => false,
            };
            let (dout, din) = if back { (h.prop.back_door.unwrap_or(h.prop.front_door), h.back_in.unwrap_or(h.front_in)) } else { (h.prop.front_door, h.front_in) };
            if dist(self.pos, dout) > 0.3 {
                self.walk_out(t, dout);
            }
            self.push(t, ActKind::Walk { path: vec![din], inside: Some(h.prop.home) }, "");
            self.pos = din;
            self.inside = true;
        }
        let to = self.room(rooms);
        if dist(self.pos, to) > 0.2 {
            self.push(t, ActKind::Walk { path: vec![to], inside: Some(h.prop.home) }, "");
            self.pos = to;
        }
        let facing = norm(Vec2::new(h.centre.x - to.x + 0.01, h.centre.y - to.y));
        let name = rooms.first().map(|r| r.name().to_string());
        self.push(t, ActKind::Stay { pos: to, facing, inside: Some(h.prop.home), room: name }, why);
    }

    /// Go outside to `at` and potter there, facing `facing`.
    fn stay_out(&mut self, t: u32, at: Vec2, facing: Vec2, back: bool, why: &str) {
        if !self.gate(t) {
            return;
        }
        self.out_door(t, back);
        if dist(self.pos, at) > 0.3 {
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
        // To the chair's side, then onto it.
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

    /// Off on foot: out of the front door to the kerb, along the sidewalk off the map. Returns false where there is
    /// no street to walk along.
    fn walk_away(&mut self, t: u32, why: &str) -> bool {
        if self.cx.walk_off.len() < 2 {
            return false;
        }
        self.out_door(t, false);
        let kerb = self.cx.walk_off[0];
        if dist(self.pos, kerb) > 0.3 {
            self.walk_out(t, kerb);
        }
        self.push(t, ActKind::Walk { path: self.cx.walk_off[1..].to_vec(), inside: None }, why);
        self.push(t, ActKind::Away, why);
        self.pos = *self.cx.walk_off.last().unwrap_or(&kerb);
        true
    }

    /// Back on foot from the edge of the map to the kerb (then in through the next act's door).
    fn walk_back(&mut self, t: u32, why: &str) {
        let mut back: Vec<Vec2> = self.cx.walk_off.clone();
        back.reverse();
        if back.len() >= 2 {
            self.push(t, ActKind::Walk { path: back[1..].to_vec(), inside: None }, why);
            self.pos = self.cx.walk_off[0];
        }
    }

    /// Out and back: by car where they have one, else on foot.
    fn away_and_back(&mut self, t0: u32, t1: u32, why: &str) {
        // A trip that would overlap the forced sit is not made.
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

    /// Out of the front door to the school bus at the kerb; away on it.
    fn bus_away(&mut self, t_out: u32, t_bus: u32) {
        if !self.gate(t_out) {
            return;
        }
        self.out_door(t_out, false);
        let kerb = self.cx.home.prop.kerb;
        self.walk_out(t_out, kerb);
        let face = norm(Vec2::new(kerb.x - self.cx.home.centre.x, kerb.y - self.cx.home.centre.y));
        self.push(t_out, ActKind::Stay { pos: kerb, facing: face, inside: None, room: None }, "waiting for the school bus");
        self.push(t_bus, ActKind::Away, "on the school bus");
    }

    /// The dog's walk: out of the front door to the kerb, the stroll and back, in again.
    fn dog_walk(&mut self, t: u32) {
        if self.cx.stroll.len() < 2 || !self.gate(t) {
            return;
        }
        self.out_door(t, false);
        let start = self.pos;
        let kerb = self.cx.stroll[0];
        let mut path: Vec<Vec2> = self.cx.grid.find_path(start, kerb, 30.0, 120_000).unwrap_or_else(|| vec![kerb]);
        path.extend(self.cx.stroll[1..].iter().copied());
        let mut back = self.cx.grid.find_path(kerb, self.cx.home.prop.front_door, 30.0, 120_000).unwrap_or_else(|| vec![self.cx.home.prop.front_door]);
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

/// The glances of someone sitting in the garden: every so often a look to one side or the other, never round
/// behind them.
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

/// A garden is used when it is light out and not winter.
fn garden_weather(season: Season) -> bool {
    !matches!(season, Season::Winter)
}

/// The hour at which a school-age child leaves and comes home, and how long the walk out takes (hours).
pub const SCHOOL_OUT_H: f32 = 7.65;
pub const SCHOOL_BACK_H: f32 = 15.3;

/// The whole plan: acts sorted by time (absolute seconds after midnight of the start day), the number of walks that
/// had no path, and the dog walks made (start, path).
pub fn week(cx: &Ctx, role: Role, s: &mut Stream) -> (Vec<(u32, Act)>, u32, Vec<(u32, Vec<Vec2>)>) {
    let seed_glances = glances(s);
    let mut b = Builder { cx, acts: Vec::new(), pos: cx.flat_room.unwrap_or(cx.home.front_in), inside: true, straight: 0, forced: 0, seed_glances, dog_walks: Vec::new() };
    let t = cx.tend_of;
    // The day's habits run early or late by the chronotype; fixed times (work, school) by half as much.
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
        let tend_facing = |at: Vec2| norm(Vec2::new(cx.home.centre.x - at.x, cx.home.centre.y - at.y));
        // Whether today has a garden session for them (the gardener share of free time).
        let mut garden_today = |s: &mut Stream, p: f32| garden && s.next() < (g * p).min(0.95);
        if day == 0 {
            b.stay_in(0, &[RoomKind::Bedroom], "asleep");
        }
        // The dog's first walk of the day comes before anything else they do.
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
                        // Walk the children to school, then off to work.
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
                    b.stay_in(hm(day, 20.6 + ch + j(s)), &[RoomKind::Living], "watching television");
                    b.stay_in(hm(day, 22.8 + ch + j(s)), &[RoomKind::Bedroom], "asleep");
                } else {
                    weekend_day(&mut b, cx, s, day, wd, ch, light_until, early_walk, &late_walks, &mut garden_today);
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
                // The afternoon in the garden chair, while it is warm and light.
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
                b.stay_in(hm(day, 17.5 + j(s)), &[RoomKind::Living], "the news");
                b.stay_in(hm(day, 22.0 + ch + j(s)), &[RoomKind::Bedroom], "asleep");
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
                    b.stay_in(hm(day, 20.3 + ch + j(s)), &[RoomKind::Living], "watching television");
                    b.stay_in(hm(day, 23.0 + ch + j(s)), &[RoomKind::Bedroom], "asleep");
                } else {
                    weekend_day(&mut b, cx, s, day, wd, ch, light_until, None, &late_walks, &mut garden_today);
                }
            }
            Role::ShiftWorker => {
                // Works 17:30-01:30 on weekdays: home in the small hours, asleep till noon.
                if (2..=6).contains(&wd) {
                    if day == 0 {
                        // Started the plan at home already.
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
                    let t = hm(day, 17.2 + j(s));
                    if b.gate(t) && !b.drive_away(t, "the late shift") {
                        b.walk_away(t, "the late shift");
                    }
                } else {
                    b.stay_in(hm(day, 23.9), &[RoomKind::Bedroom], "asleep");
                }
            }
            Role::Student => {
                let wake = 8.8 + ch + j(s);
                b.stay_in(hm(day, wake), &[RoomKind::Kitchen], "a late breakfast");
                if !weekend {
                    b.away_and_back(hm(day, (wake + 0.8).max(9.3)), hm(day, 16.0 + ch * 0.5 + j(s)), "off to classes");
                    b.stay_in(hm(day, 16.4 + j(s)), &[RoomKind::Bedroom, RoomKind::Living], "studying");
                } else if garden && light_until > 15.0 && garden_today(s, 1.0) {
                    if let Some(at) = tend(s) {
                        b.stay_out(hm(day, 13.0 + j(s)), at, tend_facing(at), true, "out in the garden");
                    }
                    b.stay_in(hm(day, 14.0 + j(s)), &[RoomKind::Living], "on the phone");
                }
                for &h in walks.iter() {
                    b.dog_walk(hm(day, h.max(wake + 0.3) + j(s) * 0.3));
                }
                b.stay_in(hm(day, 19.0 + j(s)), &[RoomKind::Kitchen], "dinner");
                if wd == 5 || wd == 6 {
                    // Out with friends; home after midnight.
                    b.away_and_back(hm(day, 21.0 + j(s)), hm(day, 24.6 + ch * 0.5 + j(s)), "out with friends");
                    b.stay_in(hm(day, 24.8 + ch * 0.5), &[RoomKind::Bedroom], "asleep");
                } else {
                    b.stay_in(hm(day, 20.0 + j(s)), &[RoomKind::Bedroom, RoomKind::Living], "gaming");
                    b.stay_in(hm(day, 24.0 + ch * 0.6 + j(s)), &[RoomKind::Bedroom], "asleep");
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
                        // Off the bus at the kerb in the afternoon.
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
                    // A weekend, or a little one at home with the carer.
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
                b.stay_in(hm(day, 18.8 + j(s) * 0.5), &[RoomKind::Living], "television");
                b.stay_in(hm(day, bed + ch * 0.3), &[RoomKind::Bedroom], "asleep");
            }
        }
        // Bins: out the evening before collection, in again when emptied (tidy people promptly).
        if cx.duties.bins && !cx.bins.is_empty() {
            let bin = cx.bins[0];
            let face = norm(Vec2::new(cx.home.prop.kerb.x - bin.x, cx.home.prop.kerb.y - bin.y));
            let next_wd = wd % 7 + 1;
            if next_wd == cx.bin_day {
                let at = if t.tidy > 0.6 { 19.6 } else { 21.2 };
                b.stay_out(hm(day, at + j(s) * 0.5), bin, face, false, "bins out");
                b.stay_in(hm(day, at + 0.15), &[RoomKind::Living], "back in");
            }
            if wd == cx.bin_day {
                let at = if t.tidy > 0.6 { 17.95 } else if t.tidy > 0.3 { 20.9 } else { 21.4 };
                b.stay_out(hm(day, at), bin, face, false, "bins in");
                b.stay_in(hm(day, at + 0.1), &[RoomKind::Living], "back in");
            }
        }
    }
    b.finish();
    let straight = b.straight;
    let dog = b.dog_walks;
    let mut acts = b.acts;
    // Times only ever go forward: an act listed after a later one waits for it.
    let mut t = 0;
    for a in acts.iter_mut() {
        a.0 = a.0.max(t);
        a.1.at_s = a.0;
        t = a.0;
    }
    (acts, straight, dog)
}

/// A weekend day of an adult: a late breakfast, the Saturday shop, the garden by their share of it, dinner and a film.
#[allow(clippy::too_many_arguments)]
fn weekend_day(b: &mut Builder, cx: &Ctx, s: &mut Stream, day: u32, wd: u8, ch: f32, light_until: f32, early_walk: Option<f32>, late_walks: &[f32], garden_today: &mut dyn FnMut(&mut Stream, f32) -> bool) {
    let j = |s: &mut Stream| s.range(-0.15, 0.15);
    let g = cx.tend_of.gardener;
    let tend_facing = |at: Vec2| norm(Vec2::new(cx.home.centre.x - at.x, cx.home.centre.y - at.y));
    if let Some(h) = early_walk {
        b.dog_walk(hm(day, h + 1.0 + ch + j(s) * 0.3));
    }
    b.stay_in(hm(day, 8.5 + ch + j(s)), &[RoomKind::Kitchen], "a late breakfast");
    if wd == 6 {
        b.away_and_back(hm(day, 10.0 + j(s)), hm(day, 11.6 + j(s)), "shopping");
        b.stay_in(hm(day, 11.9), &[RoomKind::Kitchen], "putting the shopping away");
    }
    if light_until > 15.0 && garden_today(s, 1.8) && !cx.tend.is_empty() {
        let at = cx.tend[s.pick(cx.tend.len())];
        let why = if cx.season == Season::Autumn { "raking leaves" } else if s.next() < 0.5 { "weeding" } else { "mowing" };
        b.stay_out(hm(day, 13.0 + j(s)), at, tend_facing(at), true, why);
        b.stay_in(hm(day, 13.0 + 0.6 + 2.0 * g), &[RoomKind::Living], "reading");
    }
    for &h in late_walks {
        b.dog_walk(hm(day, h + j(s) * 0.3));
    }
    b.stay_in(hm(day, 18.0 + j(s)), &[RoomKind::Kitchen], "cooking dinner");
    b.stay_in(hm(day, 19.5 + ch + j(s)), &[RoomKind::Living], "watching a film");
    b.stay_in(hm(day, 23.3 + ch + j(s)), &[RoomKind::Bedroom], "asleep");
}

/// What a pet's week is built from.
pub struct PetCtx<'a> {
    pub kind: PetKind,
    pub home: &'a Home,
    /// Spots in the back garden it is let out to (dogs) or lies in (cats).
    pub garden: Vec<Vec2>,
    /// Spots in the neighbours' yards a cat roams to.
    pub roam: Vec<Vec2>,
    /// The walks its walker makes with it: (start, path from the front door and back).
    pub walks: Vec<(u32, Vec<Vec2>)>,
    pub daylight: Vec<Daylight>,
    pub days: u32,
}

/// A pet's week: dogs let out into the back garden first and last thing and walked on the street with their
/// walker; cats out from the morning, roaming their yard and the neighbours', shut in at night. Indoors is `Away`.
pub fn pet_week(cx: &PetCtx, s: &mut Stream) -> Vec<(u32, Act)> {
    let mut acts: Vec<(u32, Act)> = Vec::new();
    let push = |acts: &mut Vec<(u32, Act)>, t: u32, kind: ActKind, why: &str| acts.push((t, Act { at_s: t, kind, why: why.to_string() }));
    let door = cx.home.prop.back_door.unwrap_or(cx.home.prop.front_door);
    push(&mut acts, 0, ActKind::Away, "indoors");
    let mut walks = cx.walks.clone();
    walks.sort_by_key(|w| w.0);
    // A pet in a flat has no garden of its own: a dog goes out only on its walks, a cat is an indoor cat (a block's
    // shared courtyard is nobody's to let a dozen cats out into).
    let flat = cx.home.kind == HomeKind::Flat;
    for day in 0..if flat { 0 } else { cx.days } {
        let dl = cx.daylight.get(day as usize).or(cx.daylight.last()).copied().unwrap_or(Daylight { sunrise_s: 6 * 3600, sunset_s: 20 * 3600 });
        match cx.kind {
            PetKind::Dog => {
                // Let out into the back garden first thing and last thing.
                for (h, mins) in [(6.7 + s.range(-0.2, 0.3), 12.0), (21.8 + s.range(-0.2, 0.4), 8.0)] {
                    if let Some(&spot) = cx.garden.get(s.pick(cx.garden.len().max(1))) {
                        let t = hm(day, h);
                        push(&mut acts, t, ActKind::Walk { path: vec![door, spot], inside: None }, "let out into the garden");
                        push(&mut acts, t, ActKind::Stay { pos: spot, facing: norm(Vec2::new(door.x - spot.x, door.y - spot.y)), inside: None, room: None }, "sniffing round the garden");
                        let back = t + (mins * 60.0) as u32;
                        push(&mut acts, back, ActKind::Walk { path: vec![door], inside: None }, "called in");
                        push(&mut acts, back, ActKind::Away, "indoors");
                    }
                }
                // Out in the garden in the warm middle of the day at weekends.
                let _ = dl;
            }
            PetKind::Cat => {
                // Out in the morning, a round of its own yard and the neighbours', in at dusk.
                let out = hm(day, 7.3 + s.range(-0.3, 0.6));
                let home_by = (dl.sunset_s + (s.range(0.2, 1.2) * 3600.0) as u32).min(22 * 3600) + day * DAY_S;
                let mut t = out;
                let mut at = door;
                push(&mut acts, t, ActKind::Walk { path: vec![door], inside: None }, "let out");
                while t + 1800 < home_by {
                    let own = cx.roam.is_empty() || s.next() < 0.55;
                    let pool = if own { &cx.garden } else { &cx.roam };
                    let Some(&spot) = pool.get(s.pick(pool.len().max(1))) else { break };
                    // Cats go over fences: straight there.
                    push(&mut acts, t, ActKind::Walk { path: vec![spot], inside: None }, if own { "prowling its yard" } else { "visiting the neighbours' yard" });
                    let stay = s.range(0.5, 2.5);
                    push(&mut acts, t, ActKind::Stay { pos: spot, facing: norm(Vec2::new(at.x - spot.x + 0.01, at.y - spot.y)), inside: None, room: None }, if s.next() < 0.5 { "lying in the sun" } else { "watching" });
                    at = spot;
                    t += (stay * 3600.0) as u32;
                }
                push(&mut acts, home_by, ActKind::Walk { path: vec![door], inside: None }, "home for the night");
                push(&mut acts, home_by, ActKind::Away, "shut in for the night");
            }
        }
    }
    // The dog's walks with its walker: from the front door, the walker's path, back in.
    for (t, path) in walks {
        if path.len() < 2 {
            continue;
        }
        push(&mut acts, t, ActKind::Walk { path: path[1..].to_vec(), inside: None }, "out for a walk");
        push(&mut acts, t, ActKind::Away, "indoors");
    }
    acts.sort_by_key(|a| a.0);
    // Drop acts that start inside another's walk window: the walk comes first.
    let mut t = 0;
    for a in acts.iter_mut() {
        a.0 = a.0.max(t);
        a.1.at_s = a.0;
        t = a.0;
    }
    acts
}

/// Car routes out of and into the parking spot: reversing out of a garage onto its drive, along the drive's centre
/// line to the street (or alley); in again the same way, nose first. `drive` is the drive's centre line from the
/// parking end to the street end.
pub fn local_routes(parking: &Parking, join_out: Vec2, join_in: Vec2, garage_front: Option<Vec2>, drive: &[Vec2]) -> (Vec<RoutePoint>, Vec<RoutePoint>) {
    let rp = |p: Vec2, v: f32| RoutePoint { p, v_max: v };
    match *parking {
        Parking::Garage { pos, .. } => {
            let front = garage_front.unwrap_or(pos);
            let mut out = vec![rp(front, GARAGE_V)];
            out.extend(drive.iter().map(|&p| rp(p, DRIVEWAY_V)));
            out.push(rp(join_out, DRIVEWAY_V));
            let mut inn = vec![rp(join_in, DRIVEWAY_V)];
            inn.extend(drive.iter().rev().map(|&p| rp(p, DRIVEWAY_V)));
            inn.push(rp(front, GARAGE_V));
            inn.push(rp(pos, GARAGE_V));
            (out, inn)
        }
        Parking::Driveway { pos, .. } => {
            let mut out: Vec<RoutePoint> = drive.iter().map(|&p| rp(p, DRIVEWAY_V)).collect();
            out.push(rp(join_out, DRIVEWAY_V));
            let mut inn = vec![rp(join_in, DRIVEWAY_V)];
            inn.extend(drive.iter().rev().map(|&p| rp(p, DRIVEWAY_V)));
            inn.push(rp(pos, DRIVEWAY_V));
            (out, inn)
        }
        Parking::Street { pos, heading } => {
            let ahead = Vec2::new(pos.x + heading.x * 6.0, pos.y + heading.y * 6.0);
            (vec![rp(ahead, DRIVEWAY_V), rp(join_out, DRIVEWAY_V)], vec![rp(join_in, DRIVEWAY_V), rp(pos, DRIVEWAY_V)])
        }
    }
}
