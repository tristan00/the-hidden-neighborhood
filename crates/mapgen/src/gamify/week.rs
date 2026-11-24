//! A person's week, act by act, from their role, the day of the week, the season and the daylight: when they get
//! up, go to work (out to the car, the garage door, the drive off the map) and come home, cook, watch television,
//! work in the garden, sit out in it, take the bins out and go to bed. Every walk gets its path here and every drive
//! its route, so the town only plays it back.

use sim::map::RoomKind;
use sim::map::Vec2;
use sim::town::{Act, ActKind, Daylight, DriveEnd, Glance, Parking, Role, RoutePoint, Season, WalkGrid, DAY_S};

use super::homes::{dist, norm, Home};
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

/// A car's drives, planned once per home.
#[derive(Clone, Debug)]
pub struct CarPlan {
    pub car: u32,
    pub parking: Parking,
    /// Where the driver stands to get in.
    pub door_side: Vec2,
    /// Parking to the road (reversing out of a garage or a driveway), then the road to the edge of the map.
    pub out_local: Vec<RoutePoint>,
    pub road_out: Vec<RoutePoint>,
    /// The edge of the map back to the road by the house, then into the parking spot.
    pub road_in: Vec<RoutePoint>,
    pub in_local: Vec<RoutePoint>,
    /// The garage door and where to stand in front of it.
    pub garage: Option<(u32, Vec2)>,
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
    pub season: Season,
    pub daylight: Vec<Daylight>,
    /// Weekday of the start day (1 = Monday).
    pub weekday: u8,
    /// How many days to plan.
    pub days: u32,
    /// The dev level wants this person in the garden chair over this window (absolute seconds), whatever their
    /// routine says: everything else in the window is dropped.
    pub force_sit: Option<(u32, u32)>,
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
        want.iter().find_map(|k| h.rooms.iter().find(|r| r.0 == *k).map(|r| r.1)).unwrap_or(h.front_in)
    }

    fn walk_out(&mut self, t: u32, to: Vec2) {
        let p = match self.cx.grid.find_path(self.pos, to, 40.0, 250_000) {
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
        }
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

/// The whole plan: acts sorted by time (absolute seconds after midnight of the start day) and the number of walks
/// that had no path.
pub fn week(cx: &Ctx, role: Role, s: &mut Stream) -> (Vec<(u32, Act)>, u32) {
    let seed_glances = glances(s);
    let mut b = Builder { cx, acts: Vec::new(), pos: cx.home.front_in, inside: true, straight: 0, forced: 0, seed_glances };
    let j = |s: &mut Stream| s.range(-0.15, 0.15);
    for day in 0..cx.days {
        let wd = ((cx.weekday as u32 - 1 + day) % 7 + 1) as u8;
        let weekend = wd >= 6;
        let dl = cx.daylight.get(day as usize).or(cx.daylight.last()).copied().unwrap_or(Daylight { sunrise_s: 6 * 3600, sunset_s: 20 * 3600 });
        let light_until = dl.sunset_s as f32 / 3600.0 - 0.3;
        let garden = garden_weather(cx.season);
        let warm = matches!(cx.season, Season::Spring | Season::Summer);
        let tend = |s: &mut Stream| -> Option<Vec2> { (!cx.tend.is_empty()).then(|| cx.tend[s.pick(cx.tend.len())]) };
        let tend_facing = |at: Vec2| norm(Vec2::new(cx.home.centre.x - at.x, cx.home.centre.y - at.y));
        if day == 0 {
            b.stay_in(0, &[RoomKind::Bedroom], "asleep");
        }
        match role {
            Role::Commuter => {
                if !weekend {
                    b.stay_in(hm(day, 6.6 + j(s)), &[RoomKind::Kitchen], "breakfast");
                    b.away_and_back(hm(day, 7.4 + j(s)), hm(day, 17.6 + j(s)), "off to work");
                    b.stay_in(hm(day, 17.9), &[RoomKind::Kitchen], "cooking dinner");
                    if garden && warm && light_until > 19.5 {
                        if let Some(at) = tend(s) {
                            b.stay_out(hm(day, 19.0 + j(s)), at, tend_facing(at), true, "watering the garden");
                        }
                    }
                    if wd == 3 {
                        if let Some(&bin) = cx.bins.first() {
                            b.stay_out(hm(day, 20.3), bin, norm(Vec2::new(cx.home.prop.kerb.x - bin.x, cx.home.prop.kerb.y - bin.y)), false, "bins out");
                        }
                    }
                    b.stay_in(hm(day, 20.6 + j(s)), &[RoomKind::Living], "watching television");
                    b.stay_in(hm(day, 22.8 + j(s)), &[RoomKind::Bedroom], "asleep");
                } else {
                    b.stay_in(hm(day, 8.5 + j(s)), &[RoomKind::Kitchen], "a late breakfast");
                    if wd == 6 {
                        b.away_and_back(hm(day, 10.0 + j(s)), hm(day, 11.6 + j(s)), "shopping");
                        b.stay_in(hm(day, 11.9), &[RoomKind::Kitchen], "putting the shopping away");
                    }
                    if garden && light_until > 15.0 {
                        if let Some(at) = tend(s) {
                            b.stay_out(hm(day, 13.0 + j(s)), at, tend_facing(at), true, "weeding");
                        }
                        b.stay_in(hm(day, 15.0 + j(s)), &[RoomKind::Living], "reading");
                    }
                    b.stay_in(hm(day, 18.0 + j(s)), &[RoomKind::Kitchen], "cooking dinner");
                    b.stay_in(hm(day, 19.5 + j(s)), &[RoomKind::Living], "watching a film");
                    b.stay_in(hm(day, 23.3 + j(s)), &[RoomKind::Bedroom], "asleep");
                }
            }
            Role::Retiree => {
                b.stay_in(hm(day, 7.4 + j(s)), &[RoomKind::Kitchen], "breakfast");
                if garden && dl.sunrise_s < 9 * 3600 {
                    if let Some(at) = tend(s) {
                        b.stay_out(hm(day, 9.0 + j(s)), at, tend_facing(at), true, "watering the beds");
                    }
                    if let Some(&p) = cx.front_pots.first() {
                        b.stay_out(hm(day, 9.6), p, tend_facing(p), false, "watering the front pots");
                    }
                }
                b.stay_in(hm(day, 10.0 + j(s)), &[RoomKind::Living], "the crossword");
                if wd == 2 || wd == 5 {
                    b.away_and_back(hm(day, 10.5 + j(s)), hm(day, 12.0 + j(s)), "shopping");
                }
                b.stay_in(hm(day, 12.4 + j(s)), &[RoomKind::Kitchen], "lunch");
                // The afternoon in the garden chair, while it is warm and light.
                let sit_until = if warm { 16.6_f32.min(light_until) } else { 15.0_f32.min(light_until) };
                if garden && sit_until > 14.0 && cx.chair.is_some() {
                    let g = glances(s);
                    b.sit(hm(day, 13.4 + j(s) * 0.5), g, "sitting in the garden");
                    b.stay_in(hm(day, sit_until), &[RoomKind::Kitchen], "making tea");
                }
                b.stay_in(hm(day, 17.5 + j(s)), &[RoomKind::Living], "the news");
                b.stay_in(hm(day, 22.0 + j(s)), &[RoomKind::Bedroom], "asleep");
            }
            Role::HomeWorker => {
                b.stay_in(hm(day, 7.7 + j(s)), &[RoomKind::Kitchen], "coffee");
                if !weekend {
                    b.stay_in(hm(day, 8.5 + j(s)), &[RoomKind::Office, RoomKind::Dining, RoomKind::Living], "working");
                    if garden && warm {
                        if let Some(at) = tend(s) {
                            b.stay_out(hm(day, 12.6 + j(s)), at, tend_facing(at), true, "lunch outside");
                        }
                    }
                    b.stay_in(hm(day, 13.2 + j(s)), &[RoomKind::Office, RoomKind::Dining, RoomKind::Living], "working");
                    if wd == 4 {
                        b.away_and_back(hm(day, 17.8 + j(s)), hm(day, 19.4 + j(s)), "the gym");
                    }
                } else if wd == 6 {
                    b.away_and_back(hm(day, 9.5 + j(s)), hm(day, 11.0 + j(s)), "the farmers' market");
                    b.stay_in(hm(day, 11.3), &[RoomKind::Kitchen], "cooking");
                    if garden && light_until > 16.0 {
                        if let Some(at) = tend(s) {
                            b.stay_out(hm(day, 14.5 + j(s)), at, tend_facing(at), true, "in the garden");
                        }
                    }
                    b.stay_in(hm(day, 16.0 + j(s)), &[RoomKind::Living], "reading");
                } else {
                    if garden {
                        if let Some(at) = tend(s) {
                            b.stay_out(hm(day, 11.0 + j(s)), at, tend_facing(at), true, "mowing");
                        }
                    }
                    b.stay_in(hm(day, 12.0 + j(s)), &[RoomKind::Living], "a lazy Sunday");
                }
                b.stay_in(hm(day, 19.6 + j(s)), &[RoomKind::Kitchen], "dinner");
                b.stay_in(hm(day, 20.5 + j(s)), &[RoomKind::Living], "watching television");
                b.stay_in(hm(day, 23.5 + j(s)), &[RoomKind::Bedroom], "asleep");
            }
            Role::ShiftWorker => {
                // Works 17:30-01:30 on weekdays: home in the small hours, asleep till noon.
                if (2..=6).contains(&wd) {
                    if day == 0 {
                        // Started the plan at home already.
                    } else if b.gate(hm(day, 1.8)) {
                        b.drive_home(hm(day, 1.8 + j(s) * 0.5));
                    }
                    b.stay_in(hm(day, 2.0), &[RoomKind::Bedroom], "asleep");
                }
                b.stay_in(hm(day, 12.5 + j(s)), &[RoomKind::Kitchen], "breakfast at lunchtime");
                if garden && light_until > 16.0 {
                    let at = cx.home.prop.back_door.unwrap_or(cx.home.prop.front_door);
                    b.stay_out(hm(day, 15.5 + j(s)), at, tend_facing(at), true, "a cigarette outside");
                }
                b.stay_in(hm(day, 15.8), &[RoomKind::Living], "gaming");
                if wd <= 5 {
                    let t = hm(day, 17.2 + j(s));
                    if b.gate(t) {
                        b.drive_away(t, "the late shift");
                    }
                } else {
                    b.stay_in(hm(day, 23.9), &[RoomKind::Bedroom], "asleep");
                }
            }
        }
    }
    b.finish();
    let straight = b.straight;
    let mut acts = b.acts;
    // Times only ever go forward: an act listed after a later one waits for it.
    let mut t = 0;
    for a in acts.iter_mut() {
        a.0 = a.0.max(t);
        a.1.at_s = a.0;
        t = a.0;
    }
    (acts, straight)
}

/// Car routes out of and into the parking spot (reversing out of garages and driveways, driving in nose first).
pub fn local_routes(parking: &Parking, join_out: Vec2, join_in: Vec2, garage_front: Option<Vec2>, drive_end: Option<Vec2>) -> (Vec<RoutePoint>, Vec<RoutePoint>) {
    let rp = |p: Vec2, v: f32| RoutePoint { p, v_max: v };
    match *parking {
        Parking::Garage { pos, .. } => {
            let front = garage_front.unwrap_or(pos);
            let mut out = vec![rp(front, GARAGE_V)];
            let mut inn = vec![];
            if let Some(e) = drive_end {
                out.push(rp(e, DRIVEWAY_V));
                inn.push(rp(e, DRIVEWAY_V));
            }
            out.push(rp(join_out, DRIVEWAY_V));
            inn.insert(0, rp(join_in, DRIVEWAY_V));
            inn.push(rp(front, GARAGE_V));
            inn.push(rp(pos, GARAGE_V));
            (out, inn)
        }
        Parking::Driveway { pos, .. } => {
            let mut out = vec![];
            if let Some(e) = drive_end {
                out.push(rp(e, DRIVEWAY_V));
            }
            out.push(rp(join_out, DRIVEWAY_V));
            let mut inn = vec![rp(join_in, DRIVEWAY_V)];
            if let Some(e) = drive_end {
                inn.push(rp(e, DRIVEWAY_V));
            }
            inn.push(rp(pos, DRIVEWAY_V));
            (out, inn)
        }
        Parking::Street { pos, heading } => {
            let ahead = Vec2::new(pos.x + heading.x * 6.0, pos.y + heading.y * 6.0);
            (vec![rp(ahead, DRIVEWAY_V), rp(join_out, DRIVEWAY_V)], vec![rp(join_in, DRIVEWAY_V), rp(pos, DRIVEWAY_V)])
        }
    }
}
