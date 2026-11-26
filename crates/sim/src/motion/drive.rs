//! The controller every moving agent uses: [`Driver`] holds the traversal world, the roster and the one [`Body`]
//! being driven, steps it with [`step_body`] at a fixed tick, mounts climbs, steers along walls, gathers for jumps,
//! and writes every transition (ground to fence, fence to roof, an alley jump, a refused squeeze, a roster switch) to
//! a log. The player's keys, a script and the sim's own agents (crew, squad, people, pets) all feed it the same
//! [`Input`], so they all move by the same rules.

use crate::map::{roof_height, MapData, Vec2};
use crate::crew::species_db;

use super::{explain, step_body, Body, Individual, Intent, LinkKind, Mode, Traits, Verdict, World3D};

/// The fixed step of the controller, seconds. Frames run as many ticks as they are long.
pub const TICK: f32 = 1.0 / 60.0;
/// Seconds of pushing without moving before the animal tries to mount what is in front of it.
const MOUNT_AFTER_S: f32 = 0.12;
/// A tree or pipe this close ahead is mounted without having to bump into it, metres.
const MOUNT_AHEAD_M: f32 = 0.3;
/// Steering along a wall: the turns tried away from the push (this many steps of [`STEER_STEP`], one side), how far
/// ahead each is tested, metres, and the turn below which the wall is behind the animal and steering ends.
const STEER_TURNS: u32 = 34;
const STEER_STEP: f32 = 5.0 * std::f32::consts::PI / 180.0;
const STEER_PROBE_M: f32 = 0.15;
const STEER_DONE: f32 = 12.0 * std::f32::consts::PI / 180.0;
/// A wall that holds the animal under this share of its speed for [`DRAG_AFTER_S`] turns it along the wall too.
/// Longer than [`MOUNT_AFTER_S`], so a push that stalls tries the climb first: a wall it can climb is climbed.
const DRAG_SHARE: f32 = 0.5;
const DRAG_AFTER_S: f32 = 0.3;
/// Steering lasts while the push stays within this angle of the push it began with (cosine).
const STEER_KEEP_COS: f32 = 0.94;
/// The same refusal is logged at most once per this many seconds.
const REFUSAL_REPEAT_S: f32 = 1.5;
/// The longest a jump's crouch may take, seconds, and the share of its speed an animal keeps while it gathers.
pub const WINDUP_MAX_S: f32 = 0.2;
const WINDUP_SPEED: f32 = 0.3;
/// How long the last verdict stays on the screen, seconds.
pub const VERDICT_SHOWN_S: f32 = 4.0;

/// What the player (or the script) asks for this tick. `dir` is in map coordinates, length 0..=1.
#[derive(Clone, Copy, Debug, Default)]
pub struct Input {
    pub dir: Vec2,
    pub run: bool,
    pub sneak: bool,
    pub jump: bool,
}

/// Where the animal is, as far as the log and the HUD care.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Ground,
    Fence,
    Roof(u32),
    Tree,
    Climbing,
    Air,
}

impl Place {
    pub fn name(self) -> String {
        match self {
            Place::Ground => "ground".into(),
            Place::Fence => "fence".into(),
            Place::Roof(b) => format!("roof {b}"),
            Place::Tree => "tree".into(),
            Place::Climbing => "climbing".into(),
            Place::Air => "air".into(),
        }
    }
    /// The places an animal rests in, as opposed to passing through.
    fn rests(self) -> bool {
        !matches!(self, Place::Climbing | Place::Air)
    }
}

/// One individual of the roster with its derived body numbers.
#[derive(Clone, Debug)]
pub struct Member {
    pub who: Individual,
    pub traits: Traits,
}

/// Counts of what happened, printed at the end of a run.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Counts {
    pub transitions: u32,
    pub jumps: u32,
    pub jumps_refused: u32,
    pub squeezes: u32,
    pub squeezes_refused: u32,
    pub climbs: u32,
    pub climbs_refused: u32,
    pub switches: u32,
}

/// The last move's verdict as the HUD shows it.
#[derive(Clone, Debug)]
pub struct Shown {
    pub text: String,
    pub allowed: bool,
    pub at: f32,
}

#[derive(Clone)]
pub struct Driver {
    /// The traversal world, shared with the squad's drivers (`Driver::sharing`).
    pub world: std::sync::Arc<World3D>,
    pub roster: Vec<Member>,
    pub who: usize,
    pub body: Body,
    pub place: Place,
    /// Seconds of simulated time.
    pub clock: f32,
    /// Every log line, oldest first.
    pub log: Vec<String>,
    pub shown: Option<Shown>,
    pub counts: Counts,
    /// Metres per second along the ground over the last tick.
    pub speed: f32,
    pub squeezing: bool,
    pub gait: crate::Gait,
    /// Seconds into the crouch before a jump, and how long it lasts (the jump leaves when it ends).
    pub windup: Option<(f32, f32)>,
    /// The run-up earned before the crouch began; the crouch does not spend it.
    windup_run_up: f32,
    /// Metres per second the body went up (negative: down) over the last tick.
    pub vz: f32,
    start: Vec2,
    resting: Place,
    /// Seconds the animal has pushed without getting anywhere.
    pub stalled: f32,
    no_mount_until: f32,
    /// Steering along a wall it could not climb: the push that stalled there and the side (+1 left, -1 right) it
    /// turns to. See [`Driver::tick`].
    steer: Option<(Vec2, f32)>,
    /// Seconds a wall has held the animal under [`DRAG_SHARE`] of its speed.
    dragged: f32,
    last_refusal: [f32; 3],
    cause: Option<&'static str>,
    was_squeezing: bool,
    failed: bool,
    pending: Vec<String>,
    /// Keep no log (the sim's own agents: hundreds of them, for hours).
    pub quiet: bool,
}

fn len(v: Vec2) -> f32 {
    v.x.hypot(v.y)
}

/// `v` turned by `a` radians, anticlockwise.
fn rotate(v: Vec2, a: f32) -> Vec2 {
    let (s, c) = a.sin_cos();
    Vec2::new(v.x * c - v.y * s, v.x * s + v.y * c)
}

fn gait_of(i: &Input) -> crate::Gait {
    if i.sneak {
        crate::Gait::Sneak
    } else if i.run {
        crate::Gait::Run
    } else {
        crate::Gait::Walk
    }
}

impl Driver {
    /// A driver for `map` with the roster, the individual `name` (or the first one of `species` when that is not a
    /// roster name, or a plain adult of that species) standing at `start`.
    pub fn new(map: &MapData, start: Vec2, name: Option<&str>, species: &str) -> Result<Driver, String> {
        let db = species_db();
        let mut who_list = super::roster();
        let pick = match name {
            Some(n) => Some(who_list.iter().position(|i| i.name.eq_ignore_ascii_case(n)).ok_or_else(|| {
                let names: Vec<&str> = who_list.iter().map(|i| i.name.as_str()).collect();
                format!("--animal: no individual named '{n}' (the roster has {})", names.join(", "))
            })?),
            None => who_list.iter().position(|i| i.species == species),
        };
        let who = match pick {
            Some(i) => i,
            None => {
                let def = db.get(species).ok_or_else(|| format!("unknown species '{species}'"))?;
                who_list.push(Individual {
                    name: def.name.clone(),
                    species: species.to_string(),
                    age: super::AgeStage::Adult,
                    bcs: 5,
                    seed: 1,
                    size: Some(1.0),
                });
                who_list.len() - 1
            }
        };
        let mut roster = Vec::new();
        for w in who_list {
            let def = db.get(&w.species).ok_or_else(|| format!("{}: unknown species '{}'", w.name, w.species))?;
            let traits = Traits::derive(def, &w).map_err(|e| e.to_string())?;
            roster.push(Member { who: w, traits });
        }
        let world = std::sync::Arc::new(World3D::build(map));
        Driver::with_world(world, roster, who, start)
    }

    /// A driver for another animal on the same map as `other` (a squad member): the traversal world is shared, not
    /// rebuilt.
    pub fn sharing(other: &Driver, start: Vec2, name: Option<&str>, species: &str) -> Result<Driver, String> {
        let db = species_db();
        let mut roster = other.roster.clone();
        let who = match name.and_then(|n| roster.iter().position(|m| m.who.name.eq_ignore_ascii_case(n))) {
            Some(i) => i,
            None => {
                let def = db.get(species).ok_or_else(|| format!("unknown species '{species}'"))?;
                let w = Individual { name: format!("{} (squad)", def.name), species: species.to_string(), age: super::AgeStage::Adult, bcs: 5, seed: 7, size: Some(1.0) };
                let traits = Traits::derive(def, &w).map_err(|e| e.to_string())?;
                roster.push(Member { who: w, traits });
                roster.len() - 1
            }
        };
        Driver::with_world(other.world.clone(), roster, who, start)
    }

    /// A driver for one individual (no roster to switch through): `species` is its id in `species.ron`, `seed` rolls
    /// its size and vigour. How the sim gives the player, the crew and the squad their bodies.
    pub fn one(world: std::sync::Arc<World3D>, species: &str, name: &str, seed: u64, start: Vec2) -> Result<Driver, String> {
        let def = species_db().get(species).ok_or_else(|| format!("unknown species '{species}'"))?;
        let who = Individual { name: name.to_string(), species: species.to_string(), age: super::AgeStage::Adult, bcs: 5, seed, size: None };
        let traits = Traits::derive(def, &who).map_err(|e| e.to_string())?;
        Driver::with_world(world, vec![Member { who, traits }], 0, start)
    }

    /// A driver for a body whose traits are given outright (a person, a pet: not in the species data).
    pub fn with_traits(world: std::sync::Arc<World3D>, who: Individual, traits: Traits, start: Vec2) -> Result<Driver, String> {
        Driver::with_world(world, vec![Member { who, traits }], 0, start)
    }

    fn with_world(world: std::sync::Arc<World3D>, roster: Vec<Member>, who: usize, start: Vec2) -> Result<Driver, String> {
        let body = Body::new(&world, &roster[who].traits, start).map_err(|e| e.to_string())?;
        let mut d = Driver {
            world,
            roster,
            who,
            body,
            place: Place::Ground,
            clock: 0.0,
            log: Vec::new(),
            shown: None,
            counts: Counts::default(),
            speed: 0.0,
            squeezing: false,
            gait: crate::Gait::Walk,
            windup: None,
            windup_run_up: 0.0,
            vz: 0.0,
            start,
            resting: Place::Ground,
            stalled: 0.0,
            no_mount_until: 0.0,
            steer: None,
            dragged: 0.0,
            last_refusal: [-100.0; 3],
            cause: None,
            was_squeezing: false,
            failed: false,
            pending: Vec::new(),
            quiet: false,
        };
        d.place = d.place_of();
        d.resting = d.place;
        Ok(d)
    }

    /// Seconds of crouch before this individual's jump (from its legs and its weight): a heavy one is slower to load,
    /// a young lean one snaps.
    pub fn windup_len(&self) -> f32 {
        self.traits().jump_windup_s()
    }

    pub fn me(&self) -> &Member {
        &self.roster[self.who]
    }

    pub fn traits(&self) -> &Traits {
        &self.roster[self.who].traits
    }

    pub fn pos(&self) -> Vec2 {
        self.body.pos.xy()
    }

    /// Stand the animal at `to` (map metres), standing still and keeping its heading: the probe's way of visiting a
    /// place. Refused, with the reason, where this body cannot stand (inside a wall, in water, off the map).
    pub fn teleport(&mut self, to: Vec2) -> Result<(), String> {
        let heading = self.body.heading;
        self.body = Body::new(&self.world, &self.roster[self.who].traits, to).map_err(|e| e.to_string())?;
        self.body.heading = heading;
        self.stalled = 0.0;
        self.steer = None;
        self.speed = 0.0;
        self.windup = None;
        self.place = self.place_of();
        self.resting = self.place;
        self.cause = None;
        Ok(())
    }

    /// Write a line to the log (and, for the sandbox, the console) as the driver's own.
    pub fn log_line(&mut self, line: String) {
        self.say(line);
    }

    /// Log lines written since the last call (for printing).
    pub fn take_new_lines(&mut self) -> Vec<String> {
        std::mem::take(&mut self.pending)
    }

    pub fn say(&mut self, line: String) {
        if self.quiet {
            return;
        }
        let line = format!("[t={:6.2}] {line}", self.clock);
        self.pending.push(line.clone());
        self.log.push(line);
    }

    fn show(&mut self, text: String, allowed: bool) {
        self.shown = Some(Shown { text, allowed, at: self.clock });
    }

    /// Where the body is now.
    pub fn place_of(&self) -> Place {
        match self.body.mode {
            Mode::Climbing { .. } => return Place::Climbing,
            Mode::Airborne { .. } => return Place::Air,
            _ => {}
        }
        let (p, z) = (self.body.pos.xy(), self.body.pos.z);
        if let Some(hit) = self.world.bands_at(p).next() {
            if z >= self.world.fence(hit.seg.fence).height - 0.05 {
                return Place::Fence;
            }
        }
        for tr in self.world.trees() {
            if (tr.pos.x - p.x).hypot(tr.pos.y - p.y) <= tr.crown_radius_m && z >= tr.canopy_z() - 0.05 {
                return Place::Tree;
            }
        }
        if let Some(bi) = self.world.building_at(p) {
            // On the roof, not on something high above it.
            if (z - roof_height(&self.world.map().buildings[bi as usize], p)).abs() <= 0.3 {
                return Place::Roof(bi);
            }
        }
        Place::Ground
    }

    /// Whether a tree or pipe stands right ahead of the animal in direction `dir`, with something above to climb.
    fn mountable_ahead(&self, dir: Vec2) -> bool {
        let m = len(dir);
        if m < 0.01 {
            return false;
        }
        let q = Vec2::new(self.body.pos.x + dir.x / m * MOUNT_AHEAD_M, self.body.pos.y + dir.y / m * MOUNT_AHEAD_M);
        let z = self.body.pos.z;
        self.world.trees_near(q, 0.0).any(|t| z < t.canopy_z() - 0.05) || self.world.pipes_near(q, 0.1).next().is_some()
    }

    /// The smallest turn (radians, a multiple of [`STEER_STEP`], 0 included) of `dir` to `side` (+1 anticlockwise)
    /// that the animal could step [`STEER_PROBE_M`] along; `None` if every turn up to 170 degrees is blocked.
    fn free_turn(&self, t: &Traits, dir: Vec2, side: f32) -> Option<f32> {
        let m = len(dir);
        if m < 1e-4 {
            return None;
        }
        let unit = Vec2::new(dir.x / m, dir.y / m);
        let p = self.body.pos.xy();
        (0..=STEER_TURNS).map(|k| k as f32 * STEER_STEP).find(|&turn| {
            let d = rotate(unit, side * turn);
            // Three points out to STEER_PROBE_M, so a thin fence between two of them still blocks.
            [1.0_f32, 2.0, 3.0].iter().all(|k| {
                let r = STEER_PROBE_M * k / 3.0;
                super::can_step_to(&self.world, t, &self.body, Vec2::new(p.x + d.x * r, p.y + d.y * r))
            })
        })
    }

    /// Advance one tick (`dt` at most a few ticks long).
    pub fn tick(&mut self, mut input: Input, dt: f32) {
        if self.failed {
            return;
        }
        self.clock += dt;
        let t = self.roster[self.who].traits.clone();
        // A jump starts with a crouch: the animal gathers, slowly moving on, and leaves when the crouch is done.
        // How long and how deep come from its body (`GaitParams`): a heavy one is slower to load.
        if self.body.mode != Mode::Ground {
            self.windup = None;
        }
        if input.jump && self.windup.is_none() && self.body.mode == Mode::Ground {
            let len = self.windup_len().min(WINDUP_MAX_S);
            self.windup = Some((0.0, len));
            self.windup_run_up = self.body.run_up_m;
            self.say(format!("crouch: gathering for a jump, {:.2} s", len));
        }
        let jump_dir = input.dir;
        input.jump = false;
        if let Some((el, len)) = self.windup {
            let el = el + dt;
            if el >= len {
                input.jump = true;
                self.windup = None;
            } else {
                self.windup = Some((el, len));
                // Gathering, the animal creeps on, unless the next step is off an edge: it crouches at the edge.
                let m = input.dir.x.hypot(input.dir.y);
                let ahead = if m > 1e-4 {
                    Vec2::new(self.body.pos.x + input.dir.x / m * 0.25, self.body.pos.y + input.dir.y / m * 0.25)
                } else {
                    self.body.pos.xy()
                };
                let z = self.body.pos.z;
                let floor = self.world.stand_height(&t, ahead, z);
                let edge = floor < z - t.step_up_m() || !self.world.standable(&t, ahead, floor);
                let k = if edge { 0.0 } else { WINDUP_SPEED };
                input.dir = Vec2::new(input.dir.x * k, input.dir.y * k);
            }
        }
        if input.jump {
            input.dir = jump_dir;
        }
        let pushing = len(input.dir) > 0.01;
        let asked = input.dir;
        // Along the wall: a push stalled at a wall (or fence, or water) the animal could not climb, or held by one
        // under half its speed, turns along it, to the side picked then, by the smallest turn that is free, at the
        // speed asked. Without this a push at or near right angles to a wall crawls along it at the share of the push
        // that points along the wall, a few per cent, which counts as stalled, so it tries the climb again and again:
        // pinned on "too smooth to grip". Steering ends when the push changes, the animal leaves the ground or the
        // wall is no longer ahead.
        if let Some((push, side)) = self.steer {
            let same = pushing && (push.x * asked.x + push.y * asked.y) >= STEER_KEEP_COS * len(push) * len(asked);
            let keep = same && self.body.mode == Mode::Ground && self.windup.is_none() && !input.jump;
            match keep.then(|| self.free_turn(&t, asked, side)).flatten() {
                Some(turn) if turn >= STEER_DONE => input.dir = rotate(asked, side * turn),
                _ => self.steer = None,
            }
        }
        let mut climb = false;
        if self.body.mode == Mode::Ground && pushing && self.clock >= self.no_mount_until {
            // Auto-mount: stopped against a wall, fence or trunk, or heading straight at a tree or pipe.
            climb = self.stalled >= MOUNT_AFTER_S || self.mountable_ahead(input.dir);
        }
        let intent = Intent { dir: input.dir, run: input.run, jump: input.jump, climb, sneak: input.sneak };
        let before = self.body.pos;
        let z_before = self.body.pos.z;
        let rep = match step_body(&self.world, &t, &mut self.body, &intent, dt) {
            Ok(r) => r,
            Err(e) => {
                self.say(format!("controller stopped: {e}"));
                self.failed = true;
                return;
            }
        };
        if self.windup.is_some() || input.jump {
            self.body.run_up_m = self.body.run_up_m.max(self.windup_run_up);
        }
        let moved = ((self.body.pos.x - before.x).powi(2) + (self.body.pos.y - before.y).powi(2)).sqrt();
        self.speed = moved / dt.max(1e-4);
        self.vz = (self.body.pos.z - z_before) / dt.max(1e-4);
        // Squeezing means through a hole at ground level, not walking over the top of it.
        let squeezing = rep.squeezing && self.body.pos.z < 0.5;
        self.squeezing = squeezing;
        if self.body.mode == Mode::Ground && pushing {
            let base = if input.run { t.run_ms } else { t.walk_ms } * if input.sneak { super::body::SNEAK_FACTOR } else { 1.0 };
            let wanted = base * len(input.dir) * dt;
            if moved < 0.2 * wanted {
                self.stalled += dt;
            } else {
                self.stalled = 0.0;
            }
            if rep.blocked && moved < DRAG_SHARE * wanted {
                self.dragged += dt;
            } else {
                self.dragged = 0.0;
            }
        } else {
            self.stalled = 0.0;
            self.dragged = 0.0;
        }
        let dragged = self.body.mode == Mode::Ground && pushing && self.dragged >= DRAG_AFTER_S;
        if (dragged || climb && self.body.mode == Mode::Ground) && self.steer.is_none() {
            // The climb was refused (or there was nothing to climb), or the wall holds the animal back: turn along the
            // wall from the next tick, to the side with the smaller free turn (left on a tie). Boxed in on both
            // sides, it stays where it is.
            let left = self.free_turn(&t, asked, 1.0);
            let right = self.free_turn(&t, asked, -1.0);
            let side = match (left, right) {
                (Some(l), Some(r)) => Some(if r < l { -1.0 } else { 1.0 }),
                (Some(_), None) => Some(1.0),
                (None, Some(_)) => Some(-1.0),
                (None, None) => None,
            };
            self.steer = side.map(|s| (asked, s));
        }
        // The gait the animal is in, logged when it changes while moving.
        if pushing && self.body.mode == Mode::Ground && self.speed > 0.05 {
            let g = gait_of(&input);
            if g != self.gait {
                self.say(format!("gait {:?} -> {:?}", self.gait, g).to_lowercase());
                self.gait = g;
            }
        }
        if squeezing && !self.was_squeezing {
            self.counts.squeezes += 1;
            self.say("squeeze: through the hole".into());
            self.show("squeezing through the hole".into(), true);
        }
        self.was_squeezing = squeezing;
        if let Some((link, v)) = rep.verdict {
            self.note(&t, link, v);
        }
        let p = self.place_of();
        self.place = p;
        if p.rests() && p != self.resting {
            let cause = self.cause.take().map(|c| format!(" ({c})")).unwrap_or_default();
            self.say(format!("transition {} -> {}{cause}", self.resting.name(), p.name()));
            self.counts.transitions += 1;
            self.resting = p;
        }
    }

    /// Log and show one move's verdict, repeated refusals at most every [`REFUSAL_REPEAT_S`].
    fn note(&mut self, t: &Traits, link: LinkKind, v: Verdict) {
        let allowed = v.allowed();
        // The verdict can be refused for a reason the link's own explanation does not cover (a fence that can be
        // climbed but has no top to stand on): say that reason, not "you can climb it".
        let line = match v {
            Verdict::No(super::judge::Reason::TopTooNarrow) => "the top is too narrow to stand on".to_string(),
            Verdict::No(super::judge::Reason::TooSmooth) => "too smooth to grip".to_string(),
            Verdict::No(super::judge::Reason::NothingToClimb) => "nothing to climb here".to_string(),
            _ => explain(t, &link),
        };
        let (slot, what) = match link {
            LinkKind::Jump { gap_m, .. } if gap_m >= 0.5 => (0, "alley jump"),
            LinkKind::Jump { .. } => (0, "jump"),
            LinkKind::Squeeze { .. } => (1, "squeeze"),
            LinkKind::Drop { .. } => (2, "landing"),
            _ => (2, "climb"),
        };
        if !allowed {
            if self.clock - self.last_refusal[slot] < REFUSAL_REPEAT_S {
                return;
            }
            self.last_refusal[slot] = self.clock;
            match what {
                "squeeze" => {
                    self.counts.squeezes_refused += 1;
                    self.no_mount_until = self.clock + 0.5;
                }
                "alley jump" | "jump" => self.counts.jumps_refused += 1,
                "climb" => self.counts.climbs_refused += 1,
                _ => {}
            }
            self.say(format!("refused {what}: {line}"));
            self.show(line, false);
            return;
        }
        match what {
            "alley jump" | "jump" => {
                self.counts.jumps += 1;
                self.cause = Some("alley jump");
                self.say(format!("{what}: {line}"));
            }
            "climb" => {
                self.counts.climbs += 1;
                self.cause = Some("climb");
                self.say(format!("climb: {line}"));
            }
            _ => {
                if matches!(link, LinkKind::Drop { dz } if dz > 0.5) {
                    self.say(format!("drop: {line}"));
                } else {
                    return;
                }
            }
        }
        self.show(line, true);
    }

    /// Become roster member `idx`, where the current one stands (or at the start when the new body cannot stand
    /// there: a fence top too narrow for it, say).
    pub fn switch_to(&mut self, idx: usize) {
        if idx >= self.roster.len() || idx == self.who {
            return;
        }
        let from = self.roster[self.who].who.name.clone();
        let here = self.pos();
        let heading = self.body.heading;
        let (body, note) = match Body::new(&self.world, &self.roster[idx].traits, here) {
            Ok(b) => (b, ""),
            Err(_) => match Body::new(&self.world, &self.roster[idx].traits, self.start) {
                Ok(b) => (b, " (could not stand there: back at the start)"),
                Err(e) => {
                    self.say(format!("roster switch to {} refused: {e}", self.roster[idx].who.name));
                    return;
                }
            },
        };
        self.who = idx;
        self.body = body;
        self.body.heading = heading;
        self.counts.switches += 1;
        self.stalled = 0.0;
        self.steer = None;
        self.speed = 0.0;
        self.place = self.place_of();
        self.resting = self.place;
        self.cause = None;
        let to = &self.roster[idx];
        let line = format!("roster switch: {from} -> {} ({}){note}", to.who.name, to.who.species);
        self.say(line);
        let to_name = self.roster[idx].who.name.clone();
        self.show(format!("now playing {to_name}"), true);
    }

    pub fn next_member(&self) -> usize {
        (self.who + 1) % self.roster.len()
    }
}

