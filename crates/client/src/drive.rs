//! The sandbox animal's controller: [`Driver`] holds the traversal world, the roster and the one [`Body`] being
//! driven, steps it with `traverse::step_body` at a fixed tick, mounts climbs for the player, and writes every
//! transition (ground to fence, fence to roof, an alley jump, a refused squeeze, a roster switch) to a log.
//! The scripted course run ([`Script`]) feeds the same [`Input`] a keyboard would, so a scripted run and a
//! played one go through the same code. No Bevy in here: it is tested without a window.

use sim::map::{nearest_on_boundary, outset, pitched_roof, roof_height, MapData, Vec2};

use crate::world_mesh::{roof_boxes, PARAPET_OUT, PARAPET_RISE};
use traverse::{explain, step_body, Body, Individual, Intent, LinkKind, Mode, Traits, Verdict, World3D};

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

#[derive(bevy::prelude::Resource)]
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
    pub gait: sim::Gait,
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
}

fn len(v: Vec2) -> f32 {
    v.x.hypot(v.y)
}

/// `v` turned by `a` radians, anticlockwise.
fn rotate(v: Vec2, a: f32) -> Vec2 {
    let (s, c) = a.sin_cos();
    Vec2::new(v.x * c - v.y * s, v.x * s + v.y * c)
}

fn gait_of(i: &Input) -> sim::Gait {
    if i.sneak {
        sim::Gait::Sneak
    } else if i.run {
        sim::Gait::Run
    } else {
        sim::Gait::Walk
    }
}

impl Driver {
    /// A driver for `map` with the roster, the individual `name` (or the first one of `species` when that is not a
    /// roster name, or a plain adult of that species) standing at `start`.
    pub fn new(map: &MapData, start: Vec2, name: Option<&str>, species: &str) -> Result<Driver, String> {
        let db = crate::models::species_db();
        let mut who_list = traverse::roster();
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
                    age: traverse::AgeStage::Adult,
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
        let db = crate::models::species_db();
        let mut roster = other.roster.clone();
        let who = match name.and_then(|n| roster.iter().position(|m| m.who.name.eq_ignore_ascii_case(n))) {
            Some(i) => i,
            None => {
                let def = db.get(species).ok_or_else(|| format!("unknown species '{species}'"))?;
                let w = Individual { name: format!("{} (squad)", def.name), species: species.to_string(), age: traverse::AgeStage::Adult, bcs: 5, seed: 7, size: Some(1.0) };
                let traits = Traits::derive(def, &w).map_err(|e| e.to_string())?;
                roster.push(Member { who: w, traits });
                roster.len() - 1
            }
        };
        Driver::with_world(other.world.clone(), roster, who, start)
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
            gait: sim::Gait::Walk,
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
        };
        d.place = d.place_of();
        d.resting = d.place;
        Ok(d)
    }

    /// What the animal climbing is on: the surface kind and distance (to its front), and the unit direction from the
    /// animal to it, map coordinates. The nearest wall, pipe, trunk or fence side within climbing reach.
    pub fn climb_surface(&self) -> Option<(Vec2, crate::engine::gait::Surface)> {
        use crate::engine::gait::Surface;
        let p = self.body.pos.xy();
        let r = traverse::body::CLIMB_REACH_M + 0.15;
        let mut best: Option<(f32, Vec2, Surface)> = None;
        let mut offer = |c: Vec2, radius: f32, pipe: bool, thick: f32| {
            let (dx, dy) = (c.x - p.x, c.y - p.y);
            let d = dx.hypot(dy);
            if d < 1e-4 {
                return;
            }
            let dist = (d - radius - thick).max(0.02);
            let s = if pipe { Surface::Pipe { dist, radius } } else { Surface::Wall { dist } };
            if best.as_ref().map_or(true, |b| dist < b.0) {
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

    /// Seconds of crouch before this individual's jump (from its legs and its weight).
    pub fn windup_len(&self) -> f32 {
        let (sk, gp) = self.gait_params();
        let _ = sk;
        gp.jump_windup_s()
    }

    /// The skeleton and gait numbers of the individual being driven.
    pub fn gait_params(&self) -> (crate::engine::gait::Skeleton, crate::engine::gait::GaitParams) {
        let m = self.me();
        crate::engine::gait::individual_gait(&m.who, &m.traits)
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

    fn say(&mut self, line: String) {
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
                traverse::can_step_to(&self.world, t, &self.body, Vec2::new(p.x + d.x * r, p.y + d.y * r))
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
            let base = if input.run { t.run_ms } else { t.walk_ms } * if input.sneak { traverse::body::SNEAK_FACTOR } else { 1.0 };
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
            Verdict::No(traverse::judge::Reason::TopTooNarrow) => "the top is too narrow to stand on".to_string(),
            Verdict::No(traverse::judge::Reason::TooSmooth) => "too smooth to grip".to_string(),
            Verdict::No(traverse::judge::Reason::NothingToClimb) => "nothing to climb here".to_string(),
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

// ---------------------------------------------------------------------------------------------------------------
// The camera must never end up inside a building.

/// A camera that ends up over a roof stays at least this far above it, metres (the near plane is 5 cm).
pub const CAM_MARGIN: f32 = 0.1;

thread_local! {
    /// The building whose rooms the camera may be in: the one the animal is inside (set by [`with_open`]).
    static OPEN: std::cell::Cell<Option<u32>> = const { std::cell::Cell::new(None) };
}

/// The building the animal (its head at `target`) is inside, below the roof, if any.
pub fn home_of(w: &World3D, target: bevy::prelude::Vec3) -> Option<u32> {
    let xy = Vec2::new(target.x, -target.z);
    let bi = w.building_at(xy)?;
    (w.interior(bi).is_some() && w.below_roof(bi, xy, target.y)).then_some(bi)
}

/// Run `f` with the rooms of the animal's building open to the camera.
pub fn with_open<R>(w: &World3D, target: bevy::prelude::Vec3, f: impl FnOnce() -> R) -> R {
    let prev = OPEN.with(|o| o.replace(home_of(w, target)));
    let r = f();
    OPEN.with(|o| o.set(prev));
    r
}

/// The solid parts of buildings drawn over the column at map point `xy`, as `(bottom, top)` heights: the walls
/// and roof over the footprint (from the ground to the roof surface), a pitched roof's overhang (from the eave
/// to the roof surface: the drawn roof is closed underneath at the eave), a flat roof's parapet, and the
/// chimneys and rooftop units on top. These are what is drawn, so the camera test and the push-out see every
/// piece of roof, not just the wall footprint.
pub fn solids_over(w: &World3D, xy: Vec2) -> Vec<(f32, f32)> {
    let mut out = Vec::new();
    let open = OPEN.with(|o| o.get());
    for bi in w.buildings_near(xy) {
        let b = &w.map().buildings[bi as usize];
        let in_walls = traverse::world::point_in_polygon(xy, &b.footprint);
        // Inside a building with an interior, its levels' rooms are open: the solid parts of the column are under the
        // lowest floor, the slabs between levels and the roof above the top one. The outer wall stays solid.
        let open_inside = open == Some(bi) && in_walls && sim::map::dist_to_boundary(&b.footprint, xy) >= sim::map::OUTER_WALL_M;
        let levels: Vec<(f32, f32)> = match w.interior(bi) {
            Some(it) if open_inside => it.levels.iter().map(|l| (l.floor_z, it.ceiling(b, l, xy))).filter(|(f, c)| c - f > 0.3).collect(),
            _ => Vec::new(),
        };
        if !levels.is_empty() {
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
                } else if traverse::world::point_in_polygon(xy, &r.corners) {
                    // The overhang, given the thickness of rafters and gutter: at its edge the roof plane alone is no
                    // thicker than paper, and a line of sight sampled through it would pass.
                    out.push((r.eave - 0.12, r.height_at(xy).max(r.eave) + 0.08));
                }
            }
            None => {
                if in_walls {
                    out.push((f32::NEG_INFINITY, b.height));
                }
                let near_edge = nearest_on_boundary(&b.footprint, xy).1 <= PARAPET_OUT + 0.02;
                if near_edge && (in_walls || traverse::world::point_in_polygon(xy, &outset(&b.footprint, PARAPET_OUT))) {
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

/// Whether the point (Bevy coordinates: x east, y up, -z north) is inside any drawn building part: its walls, its
/// roof (overhang included), a parapet, a chimney or a rooftop unit.
pub fn inside_building(w: &World3D, p: bevy::prelude::Vec3) -> bool {
    solids_over(w, Vec2::new(p.x, -p.z)).iter().any(|&(lo, hi)| p.y >= lo && p.y < hi)
}

/// The height the camera must be lifted to when it is inside, or within `margin` of, a drawn building part over
/// its column (just under an eave counts too: the near plane would cut it). Repeats until clear, since the lift
/// may bring it to a chimney above.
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

/// One frame's easing of the camera's offset from the animal's head towards `want`, share `k` of the way: the
/// direction turns round the animal and the length eases, so the camera never swings through the animal.
pub fn ease_offset(prev: bevy::prelude::Vec3, want: bevy::prelude::Vec3, k: f32) -> bevy::prelude::Vec3 {
    use bevy::prelude::Quat;
    let (lp, lw) = (prev.length(), want.length());
    if lp < 1e-4 || lw < 1e-4 {
        return prev.lerp(want, k);
    }
    let turn = Quat::IDENTITY.slerp(Quat::from_rotation_arc(prev / lp, want / lw), k);
    turn * (prev / lp) * (lp + (lw - lp) * k)
}

/// The camera keeps this far from any wall, metres: the near plane is 5 cm, and a camera closer than this to a wall
/// fills the screen with the wall's flat colour.
pub const CAM_CLEARANCE: f32 = 0.2;
/// Samples along the line of sight, and the share of the wanted distance a view must keep to count as open.
const SIGHT_STEPS: u32 = 24;
const OPEN_SHARE: f32 = 0.8;
/// Turns tried about the animal when the way back is walled in, radians, nearest to the wanted view first.
const TURN_STEP: f32 = std::f32::consts::PI / 12.0;

/// How close under an eave a climbing animal is mantling onto the roof (the camera goes over the roof, not under).
pub const MANTLE_BAND_M: f32 = 0.6;
/// The camera tilts toward overhead before it comes closer than this to the animal.
const MIN_VIEW_M: f32 = 0.9;

/// Whether `p` is within `margin` of a drawn building part, sideways (a roof above or below is [`roof_top`]'s).
pub fn near_wall(w: &World3D, p: bevy::prelude::Vec3, margin: f32) -> bool {
    use bevy::prelude::Vec3;
    inside_building(w, p)
        || (0..8).any(|k| {
            let a = k as f32 * std::f32::consts::FRAC_PI_4;
            inside_building(w, p + Vec3::new(a.cos(), 0.0, a.sin()) * margin)
        })
}

/// [`inside_scenery`] at `p` or anywhere within `margin` of it round about: the camera keeps that far off a fence or
/// hedge face, as it does off a wall.
pub fn near_scenery(w: &World3D, p: bevy::prelude::Vec3, target: bevy::prelude::Vec3, margin: f32) -> bool {
    use bevy::prelude::Vec3;
    inside_scenery(w, p, target)
        || (0..8).any(|k| {
            let a = k as f32 * std::f32::consts::FRAC_PI_4;
            inside_scenery(w, p + Vec3::new(a.cos(), 0.0, a.sin()) * margin, target)
        })
}

/// Whether `p` is inside a solid thing other than a building, for the camera: a fence, wall or hedge's body (a hedge
/// its full 0.9 m), a shrub, car, shed or other yard object, a bin, post or other solid prop, a tree's trunk or the
/// leafy mass under its canopy. One that holds `target` (the animal's head: in a hedge, climbing through a crown) does
/// not count, or the camera would be pulled onto the animal.
pub fn inside_scenery(w: &World3D, p: bevy::prelude::Vec3, target: bevy::prelude::Vec3) -> bool {
    let (xy, txy) = (Vec2::new(p.x, -p.z), Vec2::new(target.x, -target.z));
    let d2 = |a: Vec2, b: Vec2| (a.x - b.x).hypot(a.y - b.y);
    for (fi, on) in w.fences_near(xy, 0.5) {
        let f = w.fence(fi);
        let half = match f.material {
            sim::map::FenceMaterial::Hedge => 0.45,
            sim::map::FenceMaterial::Brick | sim::map::FenceMaterial::Stone => 0.15,
            _ => 0.07,
        };
        let holds_target = w.fences_near(txy, half).any(|(fj, _)| fj == fi) && target.y < f.height + 0.05;
        // An animal inside a hedge is seen from inside it, close by (the leaves are one-sided, so the camera looks
        // through them at the animal), never from outside, where the hedge would fill the frame.
        if d2(xy, on) <= half && p.y < f.height + 0.05 && (!holds_target || d2(xy, txy) > 0.7) {
            return true;
        }
    }
    let s = w.map().surface_at(xy);
    if matches!(s.kind, sim::map::SurfaceKind::Object | sim::map::SurfaceKind::Deck) && p.y < s.height + 0.05 {
        // A car's body is solid to the camera (only the gap under it is open: an animal under a car is seen from low
        // down); another object holding the animal (a shrub it is in) is not.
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
        if d < t.trunk_radius_m + 0.08 && p.y < t.height_m * 0.85 {
            return true;
        }
        let lower = (canopy - (canopy - t.lowest_branch_m) * 0.75).max(t.lowest_branch_m);
        let in_crown = |q: Vec2, y: f32| d2(q, t.pos) < t.crown_radius_m * 0.85 && y > lower && y < canopy - 0.05;
        if in_crown(xy, p.y) && !in_crown(txy, target.y) {
            return true;
        }
    }
    false
}

/// How far (0..=1) along `target -> target + offset` the line of sight runs before it enters a building.
fn open_fraction(w: &World3D, target: bevy::prelude::Vec3, offset: bevy::prelude::Vec3) -> f32 {
    for i in 1..=SIGHT_STEPS {
        let p = target + offset * (i as f32 / SIGHT_STEPS as f32);
        if inside_building(w, p) || inside_scenery(w, p, target) {
            return (i - 1) as f32 / SIGHT_STEPS as f32;
        }
    }
    1.0
}

/// Where the camera goes for the wanted spot `desired` (the orbit point round `target`, the animal's head): the
/// wanted spot when the way is open; else the spot turned round the animal to the nearest side that is open, so a
/// wall at the animal's back shows the animal rather than the wall; else (walled in all round) the nearest open
/// point along the best line. Never inside a building, and never within [`CAM_CLEARANCE`] of a wall; a camera
/// that would graze a roof is lifted to [`CAM_MARGIN`] over it. The animal itself may be on that roof.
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
    // Walled in on every side (a slot between a wall and a fence, a corner): rather than shrink onto the animal's head,
    // tilt the line up toward overhead, where the way out of a slot is.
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
    // Nowhere to stand off (a wedge where a fence meets a wall, a slot): look down from over the animal, a little to
    // the open side, under anything overhead. The walls beside a camera looking down do not fill the frame.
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
    // Indoors the camera stays in the animal's level: between its floor and its ceiling, under the attic's roof.
    if let Some(bi) = OPEN.with(|o| o.get()) {
        let xy = Vec2::new(cam.x, -cam.z);
        let b = &w.map().buildings[bi as usize];
        if let Some(it) = w.interior(bi) {
            if traverse::world::point_in_polygon(xy, &b.footprint) {
                let txy = Vec2::new(target.x, -target.z);
                if let Some(l) = it.level_at(b, txy, target.y - 0.05).map(|li| it.levels[li]) {
                    let ceil = it.ceiling(b, &l, xy);
                    cam.y = cam.y.clamp(l.floor_z + 0.12, (ceil - 0.12).max(l.floor_z + 0.12));
                    return cam;
                }
            }
        }
    }
    // A camera grazing a roof part is lifted over it, unless the animal is well below that part (climbing a pipe under
    // the eave): then the roof would hide it, so the camera drops under the eave instead. An animal within
    // [`MANTLE_BAND_M`] of the eave is about to mantle onto the roof: under the eave the camera would sit on its head
    // looking at the gutter, so it goes over the roof and looks down at the edge the animal comes up over.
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

// ---------------------------------------------------------------------------------------------------------------
// The scripted run.

/// One leg of the script: go to `to` (map metres), then the next.
#[derive(Clone, Copy, Debug)]
pub struct Leg {
    pub stage: &'static str,
    pub to: Vec2,
    pub run: bool,
    pub sneak: bool,
    /// Press the jump key once when this close to `to`; the leg ends when the animal is down again.
    pub jump_within: Option<f32>,
    pub timeout_s: f32,
}

/// Seconds without progress after which a leg is given up.
const GIVE_UP_S: f32 = 1.6;
const ARRIVE_M: f32 = 0.04;

/// One waypoint of `--script route`: map metres, and whether the leg to it is run.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RoutePoint {
    pub at: Vec2,
    pub run: bool,
}

impl RoutePoint {
    /// `"X,Y X,Yr ..."` (space- or `;`-separated; a trailing `r` runs that leg).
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
    /// `--script explore`: legs are drawn as the run goes (see `explore.rs`).
    pub explore: Option<crate::explore::Explorer>,
    /// Explore only: the closest the body has come to the leg's target, and the seconds since it last got closer.
    best_d: f32,
    since_best: f32,
}

impl Script {
    /// The sandbox course run: garden, hole, fence, tree, roof, alley jump, roof, sneak. Points are metres from the
    /// course's south-west corner. Every individual gets the same legs; what each one manages differs.
    pub fn course(course: &traverse::course::Course) -> Script {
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

    /// The short scripted scenes for the animation frame strips (`--script NAME`): one move each, over the course.
    /// `walk`, `run`, `sneak`, `jump` on the garden lawn; `climb` up the fence side; `balance` the climb and then along
    /// the fence top. Every individual gets the same legs.
    pub fn scenario(name: &str, course: &traverse::course::Course) -> Option<Script> {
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

    /// `--script route`: walk (or run) to each waypoint in turn over the real map. The animal starts on the first
    /// point; a leg it cannot finish (a wall it cannot climb, a closed yard) is given up after a generous timeout or
    /// [`GIVE_UP_S`] without progress, and the next one starts from wherever it is.
    pub fn route(points: &[RoutePoint]) -> Script {
        let mut legs = Vec::new();
        for (i, w) in points.iter().enumerate().skip(1) {
            let prev = points[i - 1].at;
            let d = (w.at.x - prev.x).hypot(w.at.y - prev.y);
            // About twice a walking raccoon's time, plus a little for a climb: a wall it keeps trying to climb (refused
            // climbs do not count as a stall) must not hold the whole route up.
            legs.push(Leg { stage: "route", to: w.at, run: w.run, sneak: false, jump_within: None, timeout_s: d / 0.9 + 6.0 });
        }
        Script { legs, idx: 0, leg_time: 0.0, jumped_at: None, announced: None, finished: false, explore: None, best_d: f32::MAX, since_best: 0.0 }
    }

    /// `--script explore`: an endless random exploration of the map for `duration_s` seconds of script time.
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

    /// Where the course starts: a few metres into the garden, facing east.
    pub fn start(course: &traverse::course::Course) -> Vec2 {
        course.at(2.0, 7.0)
    }

    /// This tick's input, or `None` once the script is over. Writes a line to the driver's log at each new stage.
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
            if self.announced != Some(self.idx) && self.legs.get(self.idx.wrapping_sub(1)).map_or(true, |p| p.stage != leg.stage) {
                d.say(format!("script: {}", leg.stage));
            }
            self.announced = Some(self.idx);
            let here = d.pos();
            let (dx, dy) = (leg.to.x - here.x, leg.to.y - here.y);
            let dist = dx.hypot(dy);
            self.leg_time += dt;
            let landed = self.jumped_at.map_or(false, |t| self.leg_time - t > 0.25 && d.body.mode == Mode::Ground);
            let arrived = leg.jump_within.is_none() && dist <= ARRIVE_M;
            let mut gave_up = self.leg_time >= leg.timeout_s || d.stalled >= GIVE_UP_S;
            if self.explore.is_some() {
                // Sliding along a wall is not a stall to the driver: give up a leg that has not got 0.5 m closer in 3 s
                // on the ground, or 10 s while climbing (a pipe or trunk is climbed straight up, making no ground).
                if dist < self.best_d - 0.5 {
                    self.best_d = dist;
                    self.since_best = 0.0;
                } else {
                    let climbing = matches!(d.body.mode, Mode::Climbing { .. } | Mode::Airborne { .. });
                    self.since_best += if climbing { dt * 0.3 } else { dt };
                }
                gave_up |= self.since_best >= 3.0;
                // And never more than 15 s on one leg on the ground (sliding along a wall can keep making half-metre
                // gains for ever).
                gave_up |= self.leg_time >= 15.0 && matches!(d.body.mode, Mode::Ground);
            }
            if landed || arrived || gave_up {
                if let Some(e) = self.explore.as_mut() {
                    e.leg_ended(landed || arrived);
                }
                self.idx += 1;
                // An explorer's queue is one act (the route there, then the climb, the walk, the jump): every leg after
                // one it gave up on starts from where that one should have ended, so drop them and pick afresh.
                if gave_up && !(landed || arrived) && self.explore.is_some() {
                    d.say(format!("explore: gave up {} at {:.1},{:.1} ({:?}) {:.1} m short of {:.1},{:.1} after {:.1} s", leg.stage, here.x, here.y, d.body.mode, dist, leg.to.x, leg.to.y, self.leg_time));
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
            let base = if leg.run { t.run_ms } else { t.walk_ms } * if leg.sneak { traverse::body::SNEAK_FACTOR } else { 1.0 };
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

    /// The end-of-run summary, one line.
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

#[cfg(test)]
mod tests {
    use super::*;
    use traverse::course::{course_map, Course};

    fn run_script(name: &str) -> (Driver, Script, Course) {
        let (map, course) = course_map();
        let mut d = Driver::new(&map, Script::start(&course), Some(name), "raccoon").unwrap();
        let mut s = Script::course(&course);
        let mut n = 0;
        while let Some(i) = s.input(&mut d, TICK) {
            d.tick(i, TICK);
            n += 1;
            assert!(n < 60 * 85, "the script takes more than 85 s");
        }
        (d, s, course)
    }

    #[test]
    fn squirrel_takes_the_whole_course() {
        let (d, _, _) = run_script("Pip");
        for l in &d.log {
            println!("{l}");
        }
        let all = d.log.join("\n");
        assert!(all.contains("transition ground -> fence"), "{all}");
        assert!(all.contains("-> tree"), "{all}");
        assert!(all.contains("alley jump"), "{all}");
        assert!(all.contains("gait run -> sneak") || all.contains("gait walk -> sneak"), "{all}");
        assert!(matches!(d.place, Place::Roof(_)), "ends on a roof: {:?}", d.place);
        assert_eq!(d.counts.jumps_refused, 0);
        assert_eq!(d.counts.squeezes_refused, 0);
    }

    #[test]
    fn fat_raccoon_is_refused_the_jump_and_the_squeeze() {
        let (d, _, _) = run_script("Biscuit");
        for l in &d.log {
            println!("{l}");
        }
        assert!(d.counts.jumps_refused >= 1, "{:?}", d.counts);
        assert!(d.counts.squeezes_refused >= 1, "{:?}", d.counts);
    }

    #[test]
    fn roster_switch_is_logged() {
        let (map, course) = course_map();
        let mut d = Driver::new(&map, Script::start(&course), Some("Biscuit"), "raccoon").unwrap();
        d.switch_to(d.next_member());
        assert_eq!(d.me().who.name, "Pip");
        assert!(d.log.iter().any(|l| l.contains("roster switch: Biscuit -> Pip")), "{:?}", d.log);
    }
}

#[cfg(test)]
mod debug_tests {
    use super::*;
    use traverse::course::course_map;
    #[test]
    #[ignore]
    fn trace() {
        let (map, course) = course_map();
        let mut d = Driver::new(&map, Script::start(&course), Some("Pip"), "raccoon").unwrap();
        let mut s = Script::course(&course);
        let mut n = 0;
        while let Some(i) = s.input(&mut d, TICK) {
            d.tick(i, TICK);
            n += 1;
            if d.clock > 22.5 && d.clock < 25.5 && n % 6 == 0 {
                let p = d.body.pos;
                println!("{:.2} ({:.2},{:.2},{:.2}) rel ({:.2},{:.2}) {:?}", d.clock, p.x, p.y, p.z, p.x - course.origin.x, p.y - course.origin.y, d.body.mode);
            }
        }
    }
}

/// The two Guelph spots where a fox used to stand pinned against a glass wall, and the offline map around them.
#[cfg(test)]
pub(crate) mod guelph {
    use super::*;

    /// The 800 m box the menu offers for Guelph, centred on the city (`<data_dir>/fixtures/city` holds its data).
    pub const BBOX: (f64, f64, f64, f64) = (43.542460, -80.254290, 43.549650, -80.244365);
    pub const SPOTS: [(f32, f32); 2] = [(364.0, 430.0), (343.0, 461.0)];
    /// The `--spot` arguments `tools/check_probe.ps1` passes (keep the two in step): west, then the pushes nearest
    /// the right angle of the wall at each spot, which pinned the fox until it turned along walls.
    pub const PROBE_SPOTS: [&str; 2] = ["364,430@180/205/212/220", "343,461@180/215/225/230"];

    pub fn map() -> MapData {
        let dir = mapgen::data_dir().join("fixtures").join("city");
        let mut map = mapgen::load_area(BBOX, mapgen::fill::DEFAULT_SEED, &dir).expect("the Guelph fixture loads offline");
        map.validate().unwrap();
        map.build_index();
        map
    }

    /// Hold `heading` (radians, map frame) for `secs` from `spot`; the metres between start and end.
    pub fn push(map: &MapData, spot: (f32, f32), heading: f32, secs: f32) -> f32 {
        let mut d = Driver::new(map, Vec2::new(spot.0, spot.1), Some("Ember"), "red_fox").unwrap();
        for _ in 0..(secs / TICK) as usize {
            d.tick(Input { dir: Vec2::new(heading.cos(), heading.sin()), ..Default::default() }, TICK);
        }
        let p = d.pos();
        (p.x - spot.0).hypot(p.y - spot.1)
    }

    /// Turning along walls does not take the place of climbing: pushed at right angles at a rough wall it can climb
    /// (the first such Guelph building, its longest side), the fox goes up it, not along it.
    #[test]
    fn fox_pushed_at_a_rough_wall_climbs_it() {
        let map = map();
        let mut tried = 0;
        for b in map.buildings.iter().filter(|b| b.wall.is_rough()) {
            let n = b.footprint.len();
            let (i, _) = (0..n)
                .map(|i| (i, (b.footprint[(i + 1) % n].x - b.footprint[i].x).hypot(b.footprint[(i + 1) % n].y - b.footprint[i].y)))
                .fold((0, 0.0), |m, (i, l)| if l > m.1 { (i, l) } else { m });
            let (p0, p1) = (b.footprint[i], b.footprint[(i + 1) % n]);
            let mid = Vec2::new((p0.x + p1.x) / 2.0, (p0.y + p1.y) / 2.0);
            let l = (p1.x - p0.x).hypot(p1.y - p0.y);
            let mut normal = Vec2::new(-(p1.y - p0.y) / l, (p1.x - p0.x) / l);
            if traverse::world::point_in_polygon(Vec2::new(mid.x + normal.x * 0.3, mid.y + normal.y * 0.3), &b.footprint) {
                normal = Vec2::new(-normal.x, -normal.y);
            }
            let start = Vec2::new(mid.x + normal.x * 0.3, mid.y + normal.y * 0.3);
            let Ok(mut d) = Driver::new(&map, start, Some("Ember"), "red_fox") else { continue };
            let at_wall = d.world.walls_near(start, 0.4).next().is_some();
            if !at_wall {
                continue;
            }
            tried += 1;
            let mut climbed = false;
            for _ in 0..(3.0 / TICK) as usize {
                d.tick(Input { dir: Vec2::new(-normal.x, -normal.y), ..Default::default() }, TICK);
                climbed |= matches!(d.body.mode, Mode::Climbing { .. }) || d.counts.climbs > 0;
            }
            if d.counts.climbs_refused > 0 {
                continue; // a wall this fox may not climb (too high, too steep a roof): not the case under test
            }
            assert!(climbed, "the fox at {start:?} pushed at the rough wall of a building did not climb it:
{}", d.log.join("
"));
            return;
        }
        panic!("no climbable rough wall found among {tried} tried");
    }

    /// Pushing straight west or south (exact axis headings, whose other component is a few millionths) at the
    /// diagonal glass walls used to leave the fox standing still; it now runs along the wall.
    #[test]
    fn fox_pushed_at_a_diagonal_wall_slides_along_it() {
        let map = map();
        for spot in SPOTS {
            for deg in [180.0_f32, 270.0, 250.0] {
                let moved = push(&map, spot, deg.to_radians(), 4.0);
                assert!(moved >= 2.0, "pinned at {spot:?}: heading {deg} moved only {moved:.2} m in 4 s");
            }
        }
    }
}

