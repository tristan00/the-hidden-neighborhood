//! Humans and pets: households with daily routines, pets with territories, and perception
//! (vision cones affected by light, hearing of noise events, pets' smell) driving the suspicion
//! states unaware -> curious -> searching -> chasing, each with a readable tell.
//!
//! Layout: this file holds the state, population and hashing; `nav` is geometry and path
//! finding; `perception` is light and senses; `behave` is the per-tick step.
//!
//! Time scale: a game hour is 18 real seconds, so walkers move at `ROUTINE_SPEED` (faster than a
//! real stroll) to finish errands inside their slots. Everything is deterministic: perception has
//! no randomness, so the same human always reacts the same way; the RNG is only used when
//! households are created and when pets pick wander targets.
//!
//! Memory of incidents and escalating defences live in `defence`; they persist across days and
//! are part of the state hash.

use crate::clock::Clock;
use crate::core::hash::{Hasher, StateHash};
use crate::core::ids::EntityId;
use crate::map::{AreaKind, BuildingKind, MapData, PropKind, Vec2};
use crate::world::{Body, Shared};

mod behave;
pub mod defence;
pub mod nav;
pub mod perception;
#[cfg(test)]
mod tests;

pub use behave::step_humans;
use nav::{centroid, dist, find_path, nearest_on_polyline};
use perception::Senses;

/// Walking speed (m/s) of someone following their routine.
pub const ROUTINE_SPEED: f32 = 3.0;

/// Minutes in a day.
pub const MINUTES_PER_DAY: u32 = 1440;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Presence {
    /// Walking about on the map.
    Outside,
    /// In their home (not visible, hears muffled noise).
    Indoors,
    /// Off the map (work, school); perceives nothing here.
    Away,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Alert {
    Unaware,
    Curious,
    Searching,
    Chasing,
}

/// Readable signal of what a human or pet is doing; the client draws these.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tell {
    None,
    /// Human stopped and turned toward something.
    Startled,
    /// Human sweeping the area with a torch.
    Looking,
    /// Human shouting and running.
    Shouting,
    /// Pet's ears pricked.
    EarsUp,
    /// Pet nose down, sniffing.
    Sniffing,
    Barking,
    Hissing,
}

impl Tell {
    /// Short glyph for a floating marker.
    pub fn glyph(self) -> &'static str {
        match self {
            Tell::None => "",
            Tell::Startled | Tell::EarsUp => "?",
            Tell::Looking | Tell::Sniffing => "??",
            Tell::Shouting | Tell::Barking | Tell::Hissing => "!",
        }
    }
    /// Hand-written style note for the UI.
    pub fn note(self) -> &'static str {
        match self {
            Tell::None => "",
            Tell::Startled => "what was that?",
            Tell::Looking => "torch out, looking around",
            Tell::Shouting => "HEY! You there!",
            Tell::EarsUp => "ears up",
            Tell::Sniffing => "nose down, sniffing",
            Tell::Barking => "barking",
            Tell::Hissing => "hissing",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Commuter,
    NightShift,
    Student,
    Smoker,
    Homebody,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Activity {
    /// At home, awake (lights on after dark).
    Home,
    Sleep,
    /// Work or school, off the map.
    Away,
    /// Take the bin to the kerb (collection night).
    BinOut,
    /// Bring the bin back in.
    BinIn,
    DogWalk,
    /// Late cigarette by the door.
    Smoke,
    Bbq,
}

impl Activity {
    pub fn label(self) -> &'static str {
        match self {
            Activity::Home => "at home",
            Activity::Sleep => "asleep",
            Activity::Away => "away",
            Activity::BinOut => "putting the bin out",
            Activity::BinIn => "bringing the bin in",
            Activity::DogWalk => "walking the dog",
            Activity::Smoke => "having a smoke",
            Activity::Bbq => "barbecue",
        }
    }
    fn code(self) -> u8 {
        self as u8
    }
}

/// Which days of the week (day 1 is Monday) a slot applies to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DayRule {
    Daily,
    Weekdays,
    Weekend,
    /// 0 = Monday .. 6 = Sunday.
    On(u8),
}

impl DayRule {
    pub fn matches(self, dow: u32) -> bool {
        match self {
            DayRule::Daily => true,
            DayRule::Weekdays => dow < 5,
            DayRule::Weekend => dow >= 5,
            DayRule::On(d) => dow == d as u32,
        }
    }
    fn code(self) -> u32 {
        match self {
            DayRule::Daily => 100,
            DayRule::Weekdays => 101,
            DayRule::Weekend => 102,
            DayRule::On(d) => d as u32,
        }
    }
}

/// One entry of a routine: `[from, to)` minutes of the day on matching days. First match wins.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slot {
    pub from: u32,
    pub to: u32,
    pub activity: Activity,
    pub days: DayRule,
}

const fn slot(from_h: u32, from_m: u32, to_h: u32, to_m: u32, activity: Activity, days: DayRule) -> Slot {
    Slot { from: from_h * 60 + from_m, to: to_h * 60 + to_m, activity, days }
}

/// Day of week (0 = Monday) for a clock day.
pub fn day_of_week(day: u32) -> u32 {
    day.saturating_sub(1) % 7
}

/// Collection night: the bin goes out on Wednesday evening and comes back Thursday morning.
pub const COLLECTION_DOW: u32 = 2;

/// Walking state shared by humans and pets: current route and whether it is unreachable.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Walker {
    pub path: Vec<Vec2>,
    pub goal: Option<Vec2>,
    pub failed: bool,
    /// Ticks left before a failed walker may search again for a goal that has moved.
    pub retry: u32,
}

/// Cell size (metres) of the fallback key for ends that stand on walled-off slivers.
const UNREACH_CELL: f32 = 2.0;

/// Cache of route searches known to fail. The map never changes while a world runs, so a failure is
/// permanent. Ground is labelled once into connected regions (1 m cells); when a search fails between two
/// different regions, that (region, region) pair is remembered and every later walker between them skips the
/// (slowest, exhaustive) search and the `RouteFailed` event. Ends with no region (a sliver of ground) fall
/// back to 2 m cells. A search that *succeeds* across two labels is never cached, so the cache can only
/// replace a search that would have failed. Derived data: not hashed.
#[derive(Clone, Default)]
pub struct Unreachable {
    regions: Option<Regions>,
    pairs: std::collections::BTreeSet<(i64, i64, i64, i64)>,
}

#[derive(Clone)]
struct Regions {
    w: i32,
    h: i32,
    label: Vec<u32>,
}

impl Regions {
    fn build(map: &MapData) -> Regions {
        let (w, h) = (map.width.ceil().max(1.0) as i32, map.height.ceil().max(1.0) as i32);
        let mut label = vec![0u32; (w * h) as usize];
        let c = |x: i32, y: i32| Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
        let free = |a: Vec2, b: Vec2| [0.25f32, 0.5, 0.75].iter().all(|t| !map.is_blocked(Vec2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t)));
        let mut next = 1u32;
        let mut stack = Vec::new();
        for sy in 0..h {
            for sx in 0..w {
                if label[(sy * w + sx) as usize] != 0 || map.is_blocked(c(sx, sy)) {
                    continue;
                }
                label[(sy * w + sx) as usize] = next;
                stack.push((sx, sy));
                while let Some((x, y)) = stack.pop() {
                    for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                        let (nx, ny) = (x + dx, y + dy);
                        if nx < 0 || ny < 0 || nx >= w || ny >= h || label[(ny * w + nx) as usize] != 0 {
                            continue;
                        }
                        if map.is_blocked(c(nx, ny)) || !free(c(x, y), c(nx, ny)) {
                            continue;
                        }
                        label[(ny * w + nx) as usize] = next;
                        stack.push((nx, ny));
                    }
                }
                next += 1;
            }
        }
        Regions { w, h, label }
    }

    /// Region of the ground at `p` (the nearest labelled cell within a metre); 0 when walled in.
    fn at(&self, p: Vec2) -> u32 {
        let (cx, cy) = (p.x.floor() as i32, p.y.floor() as i32);
        let mut best = (i32::MAX, 0u32);
        for dy in -1..=1 {
            for dx in -1..=1 {
                let (x, y) = (cx + dx, cy + dy);
                if x < 0 || y < 0 || x >= self.w || y >= self.h {
                    continue;
                }
                let l = self.label[(y * self.w + x) as usize];
                let d = dx * dx + dy * dy;
                if l != 0 && d < best.0 {
                    best = (d, l);
                }
            }
        }
        best.1
    }
}

impl std::fmt::Debug for Unreachable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Unreachable({} pairs)", self.pairs.len())
    }
}

impl Unreachable {
    /// Region pair when the ends are in different regions, else the 2 m cells of both (the search has already
    /// widened to its largest box before a failure is recorded).
    fn key(&mut self, map: &MapData, a: Vec2, b: Vec2) -> Option<(i64, i64, i64, i64)> {
        let r = self.regions.get_or_insert_with(|| Regions::build(map));
        let (la, lb) = (r.at(a), r.at(b));
        if la != 0 && lb != 0 && la != lb {
            return Some((-1, la as i64, lb as i64, 0));
        }
        let q = |v: f32| (v / UNREACH_CELL).floor() as i64;
        Some((q(a.x), q(a.y), q(b.x), q(b.y)))
    }
    /// Whether a search from `a` to `b` is known to fail.
    pub fn contains(&mut self, map: &MapData, a: Vec2, b: Vec2) -> bool {
        self.key(map, a, b).is_some_and(|k| self.pairs.contains(&k))
    }
    /// Remember that a search from `a` to `b` failed.
    pub fn insert(&mut self, map: &MapData, a: Vec2, b: Vec2) {
        if let Some(k) = self.key(map, a, b) {
            self.pairs.insert(k);
        }
    }
    pub fn len(&self) -> usize {
        self.pairs.len()
    }
    pub fn is_empty(&self) -> bool {
        self.pairs.is_empty()
    }
}

impl Walker {
    pub fn reset(&mut self) {
        self.path.clear();
        self.goal = None;
        self.failed = false;
        self.retry = 0;
    }
}

/// Suspicion state shared by humans and pets.
#[derive(Clone, Debug, PartialEq)]
pub struct Mind {
    pub alert: Alert,
    /// Accumulated awareness of the player: curious at 0.3, chasing at 1.0.
    pub awareness: f32,
    pub last_known: Option<Vec2>,
    /// Ticks since the player was last sensed.
    pub lost: u32,
    /// Countdown used by Searching.
    pub timer: u32,
    /// Ticks spent in the current chase (zero when not chasing).
    pub chase: u32,
    /// Ticks left in which a called-off chaser cannot be provoked into chasing again.
    pub calm: u32,
}

impl Mind {
    pub fn new() -> Mind {
        Mind { alert: Alert::Unaware, awareness: 0.0, last_known: None, lost: 0, timer: 0, chase: 0, calm: 0 }
    }
    /// Call off a chase that cannot succeed: search around, and stay calm for `CHASE_CALM` ticks.
    pub(crate) fn give_up(&mut self) {
        self.alert = Alert::Searching;
        self.timer = behave::SEARCH_TICKS;
        self.awareness = self.awareness.min(0.6);
        self.calm = behave::CHASE_CALM;
        self.chase = 0;
    }
    pub fn reset(&mut self) {
        *self = Mind::new();
    }
}

impl Default for Mind {
    fn default() -> Self {
        Mind::new()
    }
}

#[derive(Clone, Debug)]
pub struct Household {
    /// Index of the home in `MapData::buildings`.
    pub building: usize,
    pub center: Vec2,
    /// Just outside the front door.
    pub door: Vec2,
    /// Where commuters leave the map: on the pavement by the road.
    pub kerb: Vec2,
    /// Where the bin lives, if the household has one.
    pub bin_home: Option<Vec2>,
    pub bin_kerb: Option<Vec2>,
    pub bin_out: bool,
    pub yard: Vec2,
    /// Turn-around point of the dog walk.
    pub walk_far: Vec2,
    pub lights_on: bool,
}

impl Household {
    /// Current position of the household bin (kerb on collection night, else home).
    pub fn bin_pos(&self) -> Option<Vec2> {
        if self.bin_out {
            self.bin_kerb
        } else {
            self.bin_home
        }
    }
}

#[derive(Clone, Debug)]
pub struct Human {
    pub id: EntityId,
    /// Index into `HumansState::households`.
    pub household: usize,
    pub role: Role,
    pub schedule: Vec<Slot>,
    /// Personal timing offset in minutes (some people are always late).
    pub jitter: i32,
    pub presence: Presence,
    pub mind: Mind,
    pub activity: Activity,
    /// (day, slot index) of the slot being followed.
    pub slot_key: Option<(u32, u8)>,
    /// Slot whose errand is finished.
    pub done: Option<(u32, u8)>,
    pub seq_i: u8,
    pub walker: Walker,
    pub walking_dog: bool,
    pub catch_cooldown: u32,
    pub sweep: f32,
}

impl Human {
    pub fn tell(&self) -> Tell {
        if self.presence != Presence::Outside {
            return Tell::None;
        }
        match self.mind.alert {
            Alert::Unaware => Tell::None,
            Alert::Curious => Tell::Startled,
            Alert::Searching => Tell::Looking,
            Alert::Chasing => Tell::Shouting,
        }
    }

    /// Activity the routine asks for at this time, and its slot index (255 = default).
    pub fn pick(&self, dow: u32, minute: u32) -> (u8, Activity) {
        let m = (minute as i32 - self.jitter).rem_euclid(MINUTES_PER_DAY as i32) as u32;
        for (i, s) in self.schedule.iter().enumerate() {
            if s.days.matches(dow) && m >= s.from && m < s.to {
                return (i as u8, s.activity);
            }
        }
        (255, Activity::Home)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PetKind {
    Dog,
    Cat,
}

#[derive(Clone, Debug)]
pub struct Pet {
    pub id: EntityId,
    pub household: usize,
    pub kind: PetKind,
    pub presence: Presence,
    pub mind: Mind,
    pub territory_center: Vec2,
    pub territory_radius: f32,
    pub walker: Walker,
    pub roam_goal: Option<Vec2>,
    pub pause: u32,
    pub noise_cooldown: u32,
}

impl Pet {
    pub fn senses(&self) -> Senses {
        match self.kind {
            PetKind::Dog => Senses::DOG,
            PetKind::Cat => Senses::CAT,
        }
    }

    pub fn tell(&self) -> Tell {
        if self.presence != Presence::Outside {
            return Tell::None;
        }
        match (self.kind, self.mind.alert) {
            (_, Alert::Unaware) => Tell::None,
            (_, Alert::Curious) => Tell::EarsUp,
            (_, Alert::Searching) => Tell::Sniffing,
            (PetKind::Dog, Alert::Chasing) => Tell::Barking,
            (PetKind::Cat, Alert::Chasing) => Tell::Hissing,
        }
    }

    /// Dogs are out from 06:00 to 22:00; cats prowl from 17:00 to 07:00.
    pub fn wants_out(&self, minute: u32) -> bool {
        let h = minute / 60;
        match self.kind {
            PetKind::Dog => (6..22).contains(&h),
            PetKind::Cat => !(7..17).contains(&h),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoiseSource {
    Player,
    Pet,
    Other,
}

/// A sound at a place. Hearing compares `radius` (scaled by the listener) to distance.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Noise {
    pub pos: Vec2,
    pub radius: f32,
    pub source: NoiseSource,
    /// Entity that made it, so it does not react to itself.
    pub by: Option<EntityId>,
}

#[derive(Clone, Debug, Default)]
pub struct HumansState {
    pub households: Vec<Household>,
    pub humans: Vec<Human>,
    pub pets: Vec<Pet>,
    /// Noises made this tick, heard by the next step.
    pub noises: Vec<Noise>,
    /// Houses for which no usable door was found.
    pub skipped_homes: u32,
    /// Player position last tick, to tell how fast they move.
    pub prev_player: Option<Vec2>,
    /// How alert the neighbourhood is, `0.0` = normal. Raised by survival after each capture: humans gain
    /// awareness of the player faster and react more to noise by a factor of `1 + vigilance`.
    pub vigilance: f32,
    /// What each household remembers, per place and species.
    pub memory: defence::Memory,
    /// Defences households have built.
    pub defences: defence::Defences,
    /// Route searches known to fail (see [`Unreachable`]).
    pub unreachable: Unreachable,
}

fn hash_v(h: &mut Hasher, v: Vec2) {
    h.write_f32(v.x);
    h.write_f32(v.y);
}
fn hash_ov(h: &mut Hasher, v: Option<Vec2>) {
    match v {
        Some(v) => {
            h.write_u8(1);
            hash_v(h, v);
        }
        None => h.write_u8(0),
    }
}
fn hash_walker(h: &mut Hasher, w: &Walker) {
    h.write_u64(w.path.len() as u64);
    w.path.iter().for_each(|p| hash_v(h, *p));
    hash_ov(h, w.goal);
    h.write_u8(w.failed as u8);
    h.write_u32(w.retry);
}
fn hash_mind(h: &mut Hasher, m: &Mind) {
    h.write_u8(m.alert as u8);
    h.write_f32(m.awareness);
    hash_ov(h, m.last_known);
    h.write_u32(m.lost);
    h.write_u32(m.timer);
    h.write_u32(m.chase);
    h.write_u32(m.calm);
}
fn hash_key(h: &mut Hasher, k: Option<(u32, u8)>) {
    match k {
        Some((d, i)) => {
            h.write_u8(1);
            h.write_u32(d);
            h.write_u8(i);
        }
        None => h.write_u8(0),
    }
}

impl StateHash for HumansState {
    fn hash_into(&self, h: &mut Hasher) {
        h.write_f32(self.vigilance);
        h.write_u64(self.households.len() as u64);
        for hh in &self.households {
            h.write_u64(hh.building as u64);
            for v in [hh.center, hh.door, hh.kerb, hh.yard, hh.walk_far] {
                hash_v(h, v);
            }
            hash_ov(h, hh.bin_home);
            hash_ov(h, hh.bin_kerb);
            h.write_u8(hh.bin_out as u8);
            h.write_u8(hh.lights_on as u8);
        }
        h.write_u64(self.humans.len() as u64);
        for p in &self.humans {
            p.id.hash_into(h);
            h.write_u64(p.household as u64);
            h.write_u8(p.role as u8);
            h.write_u64(p.schedule.len() as u64);
            for s in &p.schedule {
                h.write_u32(s.from);
                h.write_u32(s.to);
                h.write_u8(s.activity.code());
                h.write_u32(s.days.code());
            }
            h.write_u32(p.jitter as u32);
            h.write_u8(p.presence as u8);
            hash_mind(h, &p.mind);
            h.write_u8(p.activity.code());
            hash_key(h, p.slot_key);
            hash_key(h, p.done);
            h.write_u8(p.seq_i);
            hash_walker(h, &p.walker);
            h.write_u8(p.walking_dog as u8);
            h.write_u32(p.catch_cooldown);
            h.write_f32(p.sweep);
        }
        h.write_u64(self.pets.len() as u64);
        for p in &self.pets {
            p.id.hash_into(h);
            h.write_u64(p.household as u64);
            h.write_u8(p.kind as u8);
            h.write_u8(p.presence as u8);
            hash_mind(h, &p.mind);
            hash_v(h, p.territory_center);
            h.write_f32(p.territory_radius);
            hash_walker(h, &p.walker);
            hash_ov(h, p.roam_goal);
            h.write_u32(p.pause);
            h.write_u32(p.noise_cooldown);
        }
        h.write_u64(self.noises.len() as u64);
        for n in &self.noises {
            hash_v(h, n.pos);
            h.write_f32(n.radius);
            h.write_u8(n.source as u8);
            h.write_u32(n.by.map_or(0, |e| e.0));
        }
        h.write_u32(self.skipped_homes);
        hash_ov(h, self.prev_player);
        defence::hash_into(self, h);
    }
}

fn norm(v: Vec2) -> Vec2 {
    let l = (v.x * v.x + v.y * v.y).sqrt();
    if l <= 1e-6 {
        Vec2::new(0.0, 1.0)
    } else {
        Vec2::new(v.x / l, v.y / l)
    }
}

/// Pavement point for a position: the nearest road edge, or `None` if the map has no roads.
fn kerb_point(map: &MapData, p: Vec2) -> Option<Vec2> {
    let mut best: Option<(f32, Vec2, f32)> = None;
    for road in &map.roads {
        if let Some(q) = nearest_on_polyline(p, &road.points, false) {
            let d = dist(p, q);
            if best.map_or(true, |(bd, _, _)| d < bd) {
                best = Some((d, q, road.width));
            }
        }
    }
    let (d, q, w) = best?;
    if d <= 1e-3 {
        return Some(q);
    }
    let dir = norm(Vec2::new(p.x - q.x, p.y - q.y));
    let k = (w * 0.5 + 0.8).min(d);
    Some(Vec2::new(q.x + dir.x * k, q.y + dir.y * k))
}

/// Front door position (just outside the wall, on the side facing the nearest road).
fn find_door(map: &MapData, poly: &[Vec2]) -> Option<Vec2> {
    let c = centroid(poly);
    let toward = kerb_point(map, c).unwrap_or(c);
    let mut cands: Vec<(f32, Vec2)> = Vec::new();
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
        let mid = Vec2::new((a.x + b.x) * 0.5, (a.y + b.y) * 0.5);
        let out = norm(Vec2::new(mid.x - c.x, mid.y - c.y));
        let p = Vec2::new(mid.x + out.x * 0.8, mid.y + out.y * 0.8);
        cands.push((dist(p, toward), p));
    }
    cands.sort_by(|a, b| a.0.total_cmp(&b.0));
    cands.into_iter().map(|(_, p)| p).find(|p| !map.is_blocked(*p))
}

fn first_free(map: &MapData, cands: &[Vec2], fallback: Vec2) -> Vec2 {
    cands.iter().copied().find(|p| !map.is_blocked(*p)).unwrap_or(fallback)
}

/// Build the schedule for a role. `adult` owns household chores (bin, dog).
fn schedule_for(role: Role, adult: bool, has_dog: bool, has_bin: bool) -> Vec<Slot> {
    use Activity::*;
    use DayRule::*;
    let mut s = Vec::new();
    if adult && has_bin {
        s.push(slot(19, 30, 21, 0, BinOut, On(COLLECTION_DOW as u8)));
        s.push(slot(7, 0, 7, 50, BinIn, On(COLLECTION_DOW as u8 + 1)));
    }
    if adult && has_dog {
        match role {
            Role::NightShift => {
                s.push(slot(6, 0, 7, 0, DogWalk, Daily));
                s.push(slot(17, 0, 18, 0, DogWalk, Daily));
            }
            _ => {
                s.push(slot(6, 45, 7, 45, DogWalk, Daily));
                s.push(slot(18, 30, 19, 30, DogWalk, Daily));
            }
        }
    }
    match role {
        Role::Commuter => {
            s.push(slot(8, 0, 17, 30, Away, Weekdays));
            s.push(slot(17, 30, 20, 30, Bbq, Weekend));
            s.push(slot(23, 30, 24, 0, Sleep, Daily));
            s.push(slot(0, 0, 6, 30, Sleep, Daily));
        }
        Role::NightShift => {
            s.push(slot(21, 30, 24, 0, Away, Daily));
            s.push(slot(0, 0, 5, 45, Away, Daily));
            s.push(slot(8, 30, 16, 30, Sleep, Daily));
        }
        Role::Student => {
            s.push(slot(8, 15, 15, 30, Away, Weekdays));
            s.push(slot(23, 0, 24, 0, Sleep, Daily));
            s.push(slot(0, 0, 7, 0, Sleep, Daily));
        }
        Role::Smoker => {
            s.push(slot(23, 0, 23, 25, Smoke, Daily));
            s.push(slot(23, 30, 24, 0, Sleep, Daily));
            s.push(slot(0, 0, 8, 0, Sleep, Daily));
            s.push(slot(9, 0, 17, 0, Away, Weekdays));
        }
        Role::Homebody => {
            s.push(slot(17, 30, 20, 30, Bbq, Weekend));
            s.push(slot(23, 30, 24, 0, Sleep, Daily));
            s.push(slot(0, 0, 6, 30, Sleep, Daily));
        }
    }
    s
}

impl HumansState {
    /// Create a household in every house of the map, deterministically from the sim RNG, and add
    /// their bodies. Houses with no usable door are counted in `skipped_homes`.
    pub fn populate(map: &MapData, shared: &mut Shared) -> HumansState {
        let mut st = HumansState::default();
        let mut claimed = vec![false; map.props.len()];
        for (bi, b) in map.buildings.iter().enumerate() {
            if b.kind != BuildingKind::House {
                continue;
            }
            let center = centroid(&b.footprint);
            let Some(door) = find_door(map, &b.footprint) else {
                st.skipped_homes += 1;
                continue;
            };
            let kerb = kerb_point(map, door).filter(|k| find_path(map, door, *k).is_some()).unwrap_or(door);

            // Nearest unclaimed bin within 20 m.
            let mut bin: Option<(f32, usize)> = None;
            for (pi, p) in map.props.iter().enumerate() {
                if p.kind == PropKind::Bin && !claimed[pi] {
                    let d = dist(p.pos, door);
                    if d <= 20.0 && bin.map_or(true, |(bd, _)| d < bd) {
                        bin = Some((d, pi));
                    }
                }
            }
            let (bin_home, bin_kerb) = match bin {
                Some((_, pi)) => {
                    claimed[pi] = true;
                    let bp = map.props[pi].pos;
                    (Some(bp), Some(kerb_point(map, bp).filter(|k| !map.is_blocked(*k)).unwrap_or(bp)))
                }
                None => (None, None),
            };

            // Yard: nearest yard area within 40 m, else a spot beside the door.
            let mut yard_area: Option<(f32, Vec2, f32)> = None;
            for a in map.areas.iter().filter(|a| a.kind == AreaKind::Yard) {
                let c = centroid(&a.polygon);
                let d = dist(c, door);
                if d <= 40.0 && !map.is_blocked(c) && yard_area.map_or(true, |(bd, _, _)| d < bd) {
                    let half = a
                        .polygon
                        .iter()
                        .map(|p| dist(*p, c))
                        .fold(0.0_f32, f32::max);
                    yard_area = Some((d, c, half));
                }
            }
            let (yard, yard_radius) = match yard_area {
                Some((_, c, half)) => (c, (half * 0.7).clamp(3.0, 15.0)),
                None => (door, 8.0),
            };

            // Dog walk turns around 10 m down the street.
            let along = map
                .roads
                .iter()
                .filter_map(|r| nearest_on_polyline(kerb, &r.points, false).map(|q| (dist(q, kerb), r, q)))
                .min_by(|a, b| a.0.total_cmp(&b.0))
                .and_then(|(_, r, q)| {
                    let i = r.points.windows(2).position(|w| {
                        dist(nav::nearest_on_segment(q, w[0], w[1]), q) < 1e-3
                    })?;
                    Some(norm(Vec2::new(r.points[i + 1].x - r.points[i].x, r.points[i + 1].y - r.points[i].y)))
                })
                .unwrap_or(Vec2::new(1.0, 0.0));
            let walk_far = first_free(
                map,
                &[
                    Vec2::new(kerb.x + along.x * 10.0, kerb.y + along.y * 10.0),
                    Vec2::new(kerb.x - along.x * 10.0, kerb.y - along.y * 10.0),
                ],
                kerb,
            );

            let hi = st.households.len();
            st.households.push(Household {
                building: bi,
                center,
                door,
                kerb,
                bin_home,
                bin_kerb,
                bin_out: false,
                yard,
                walk_far,
                lights_on: false,
            });

            let has_dog = shared.rng.below(100) < 55;
            let has_cat = shared.rng.below(100) < 45;
            let role1 = match shared.rng.below(4) {
                0 | 1 => Role::Commuter,
                2 => Role::NightShift,
                _ => Role::Homebody,
            };
            let second = if shared.rng.below(100) < 60 {
                Some(if shared.rng.below(2) == 0 { Role::Student } else { Role::Smoker })
            } else {
                None
            };
            let mut roles = vec![(role1, true)];
            if let Some(r) = second {
                roles.push((r, false));
            }
            for (role, adult) in roles {
                let jitter = shared.rng.below(31) as i32 - 15;
                let id = shared.ids.alloc();
                shared.bodies.insert(id, Body { pos: door, heading: norm(Vec2::new(door.x - center.x, door.y - center.y)) });
                st.humans.push(Human {
                    id,
                    household: hi,
                    role,
                    schedule: schedule_for(role, adult, has_dog, bin_home.is_some()),
                    jitter,
                    presence: Presence::Indoors,
                    mind: Mind::new(),
                    activity: Activity::Home,
                    slot_key: None,
                    done: None,
                    seq_i: 0,
                    walker: Walker::default(),
                    walking_dog: false,
                    catch_cooldown: 0,
                    sweep: 1.0,
                });
            }
            for (present, kind) in [(has_dog, PetKind::Dog), (has_cat, PetKind::Cat)] {
                if !present {
                    continue;
                }
                let (tc, tr) = match kind {
                    PetKind::Dog => (yard, yard_radius),
                    PetKind::Cat => (door, 25.0),
                };
                let id = shared.ids.alloc();
                shared.bodies.insert(id, Body { pos: door, heading: Vec2::new(0.0, 1.0) });
                st.pets.push(Pet {
                    id,
                    household: hi,
                    kind,
                    presence: Presence::Indoors,
                    mind: Mind::new(),
                    territory_center: tc,
                    territory_radius: tr,
                    walker: Walker::default(),
                    roam_goal: None,
                    pause: 0,
                    noise_cooldown: 0,
                });
            }
        }
        st.prev_player = shared.bodies.get(&shared.player).map(|b| b.pos);
        let clock = shared.clock.clone();
        st.settle(shared, &clock, None);
        st
    }

    /// Record a noise for listeners to hear on the next step. Errors on a non-positive or non-finite radius
    /// or position so callers cannot silently emit noise that does nothing.
    pub fn emit_noise(&mut self, pos: Vec2, radius: f32, source: NoiseSource) -> Result<(), crate::core::SimError> {
        if !(radius.is_finite() && radius > 0.0 && pos.x.is_finite() && pos.y.is_finite()) {
            return Err(crate::core::SimError::InvalidCommand(format!("bad noise at {pos:?} radius {radius}")));
        }
        self.noises.push(Noise { pos, radius, source, by: None });
        Ok(())
    }

    /// Put everyone where their routine says they are at `clock` (start of a run and after a day skip).
    /// With `skipped = Some((from_clock, ticks))`, bin chores whose slot fell inside the skipped span are applied.
    pub fn settle(&mut self, shared: &mut Shared, clock: &Clock, skipped: Option<(&Clock, u32)>) {
        if let Some((from, ticks)) = skipped {
            // Replay each skipped minute of chores so bins end up where they would be.
            let mut c = from.clone();
            let minutes = ticks / 6;
            for _ in 0..minutes {
                let (dow, minute) = (day_of_week(c.day), c.tick_of_day / 6);
                for h in &self.humans {
                    let (_, act) = h.pick(dow, minute);
                    let hh = &mut self.households[h.household];
                    match act {
                        Activity::BinOut if hh.bin_home.is_some() => hh.bin_out = true,
                        Activity::BinIn => hh.bin_out = false,
                        _ => {}
                    }
                }
                for _ in 0..6 {
                    c.advance();
                }
            }
        }
        let (dow, minute) = (day_of_week(clock.day), clock.tick_of_day / 6);
        for h in &mut self.humans {
            let hh = &self.households[h.household];
            let (idx, act) = h.pick(dow, minute);
            h.activity = act;
            h.slot_key = Some((clock.day, idx));
            h.done = None;
            h.seq_i = 0;
            h.walker.reset();
            h.mind.reset();
            h.walking_dog = false;
            h.catch_cooldown = 0;
            let (presence, pos) =
                if act == Activity::Away { (Presence::Away, hh.kerb) } else { (Presence::Indoors, hh.door) };
            h.presence = presence;
            if let Some(b) = shared.bodies.get_mut(&h.id) {
                b.pos = pos;
            }
        }
        for p in &mut self.pets {
            let hh = &self.households[p.household];
            p.mind.reset();
            p.walker.reset();
            p.roam_goal = None;
            p.pause = 0;
            let out = p.wants_out(minute);
            p.presence = if out { Presence::Outside } else { Presence::Indoors };
            if let Some(b) = shared.bodies.get_mut(&p.id) {
                b.pos = if out { p.territory_center } else { hh.door };
            }
        }
        self.noises.clear();
    }
}
