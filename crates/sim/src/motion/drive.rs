
use crate::map::{roof_height, MapData, Vec2};
use crate::species::species_db;

use super::{explain, step_body, Body, Individual, Intent, LinkKind, Mode, Traits, Verdict, World3D};

pub const TICK: f32 = 1.0 / 60.0;
const MOUNT_AFTER_S: f32 = 0.12;
const MOUNT_AHEAD_M: f32 = 0.3;
const STEER_TURNS: u32 = 34;
const STEER_STEP: f32 = 5.0 * std::f32::consts::PI / 180.0;
const STEER_PROBE_M: f32 = 0.15;
const STEER_DONE: f32 = 12.0 * std::f32::consts::PI / 180.0;
const DRAG_SHARE: f32 = 0.5;
const DRAG_AFTER_S: f32 = 0.3;
const STEER_KEEP_COS: f32 = 0.94;
const REFUSAL_REPEAT_S: f32 = 1.5;
pub const WINDUP_MAX_S: f32 = 0.2;
const WINDUP_SPEED: f32 = 0.3;
pub const VERDICT_SHOWN_S: f32 = 4.0;

#[derive(Clone, Copy, Debug, Default)]
pub struct Input {
    pub dir: Vec2,
    pub run: bool,
    pub sneak: bool,
    pub jump: bool,
}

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
    fn rests(self) -> bool {
        !matches!(self, Place::Climbing | Place::Air)
    }
}

#[derive(Clone, Debug)]
pub struct Member {
    pub who: Individual,
    pub traits: Traits,
}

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

#[derive(Clone, Debug)]
pub struct Shown {
    pub text: String,
    pub allowed: bool,
    pub at: f32,
}

#[derive(Clone)]
pub struct Driver {
    pub world: std::sync::Arc<World3D>,
    pub roster: Vec<Member>,
    pub who: usize,
    pub body: Body,
    pub place: Place,
    pub clock: f32,
    pub log: Vec<String>,
    pub shown: Option<Shown>,
    pub counts: Counts,
    pub speed: f32,
    pub squeezing: bool,
    pub gait: crate::Gait,
    pub windup: Option<(f32, f32)>,
    windup_run_up: f32,
    pub vz: f32,
    start: Vec2,
    resting: Place,
    pub stalled: f32,
    no_mount_until: f32,
    steer: Option<(Vec2, f32)>,
    dragged: f32,
    last_refusal: [f32; 3],
    cause: Option<&'static str>,
    was_squeezing: bool,
    failed: bool,
    pending: Vec<String>,
    pub quiet: bool,
}

fn len(v: Vec2) -> f32 {
    v.x.hypot(v.y)
}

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

    pub fn one(world: std::sync::Arc<World3D>, species: &str, name: &str, seed: u64, start: Vec2) -> Result<Driver, String> {
        let def = species_db().get(species).ok_or_else(|| format!("unknown species '{species}'"))?;
        let who = Individual { name: name.to_string(), species: species.to_string(), age: super::AgeStage::Adult, bcs: 5, seed, size: None };
        let traits = Traits::derive(def, &who).map_err(|e| e.to_string())?;
        Driver::with_world(world, vec![Member { who, traits }], 0, start)
    }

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

    pub fn log_line(&mut self, line: String) {
        self.say(line);
    }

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

    pub fn place_of(&self) -> Place {
        match self.body.mode {
            Mode::Climbing { .. } => return Place::Climbing,
            Mode::Airborne { .. } => return Place::Air,
            _ => {}
        }
        let (p, z) = (self.body.pos.xy(), self.body.pos.z);
        if let Some(hit) = self.world.bands_at(p).next() {
            if z >= self.world.map().ground_height(p) + self.world.fence(hit.seg.fence).height - 0.05 {
                return Place::Fence;
            }
        }
        for tr in self.world.trees() {
            if (tr.pos.x - p.x).hypot(tr.pos.y - p.y) <= tr.crown_radius_m && z >= tr.canopy_z() - 0.05 {
                return Place::Tree;
            }
        }
        if let Some(bi) = self.world.building_at(p) {
            if (z - roof_height(&self.world.map().buildings[bi as usize], p)).abs() <= 0.3 {
                return Place::Roof(bi);
            }
        }
        Place::Ground
    }

    fn mountable_ahead(&self, dir: Vec2) -> bool {
        let m = len(dir);
        if m < 0.01 {
            return false;
        }
        let q = Vec2::new(self.body.pos.x + dir.x / m * MOUNT_AHEAD_M, self.body.pos.y + dir.y / m * MOUNT_AHEAD_M);
        let z = self.body.pos.z;
        self.world.trees_near(q, 0.0).any(|t| z < t.canopy_z() - 0.05) || self.world.pipes_near(q, 0.1).next().is_some()
    }

    fn free_turn(&self, t: &Traits, dir: Vec2, side: f32) -> Option<f32> {
        let m = len(dir);
        if m < 1e-4 {
            return None;
        }
        let unit = Vec2::new(dir.x / m, dir.y / m);
        let p = self.body.pos.xy();
        (0..=STEER_TURNS).map(|k| k as f32 * STEER_STEP).find(|&turn| {
            let d = rotate(unit, side * turn);
            [1.0_f32, 2.0, 3.0].iter().all(|k| {
                let r = STEER_PROBE_M * k / 3.0;
                super::can_step_to(&self.world, t, &self.body, Vec2::new(p.x + d.x * r, p.y + d.y * r))
            })
        })
    }

    pub fn tick(&mut self, mut input: Input, dt: f32) {
        if self.failed {
            return;
        }
        self.clock += dt;
        let t = self.roster[self.who].traits.clone();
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
        self.squeezing = rep.squeezing;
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
        if pushing && self.body.mode == Mode::Ground && self.speed > 0.05 {
            let g = gait_of(&input);
            if g != self.gait {
                self.say(format!("gait {:?} -> {:?}", self.gait, g).to_lowercase());
                self.gait = g;
            }
        }
        if self.squeezing && !self.was_squeezing {
            self.counts.squeezes += 1;
            self.say("squeeze: through the hole".into());
            self.show("squeezing through the hole".into(), true);
        }
        self.was_squeezing = self.squeezing;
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

    fn note(&mut self, t: &Traits, link: LinkKind, v: Verdict) {
        let allowed = v.allowed();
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

