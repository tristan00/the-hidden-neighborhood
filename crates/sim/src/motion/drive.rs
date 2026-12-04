
use crate::map::{roof_height, MapData, Vec2};
use crate::species::species_db;

use super::world::AFLOAT;
use super::body::{can_step_to, step_among};
use super::world::{Around, Other, Scene};
use super::{explain, Body, Individual, Intent, LinkKind, Mode, Shape, Traits, Verdict, World3D};

pub const TICK: f32 = 1.0 / 60.0;
const MOUNT_AFTER_S: f32 = 0.25;
const MOUNT_PUSH_S: f32 = 0.45;
const GRAB_AHEAD_M: [f32; 3] = [0.12, 0.24, 0.36];
const LET_GO_S: f32 = 0.15;
const JUMP_BUFFER_S: f32 = 0.15;
const COYOTE_S: f32 = 0.1;
const TURN_SLOW: (f32, f32) = (1.3, 6.28);
const TURN_FAST: (f32, f32) = (3.0, 3.6);
const TURN_GAIN: f32 = 14.0;
const TURN_ACCEL: f32 = 55.0;
const GRIP_MS2: f32 = 12.5;
const CORNER_MS2: f32 = 16.0;
const SWIM_MS2: f32 = 2.2;
const SPLASH_MS2: f32 = 9.0;
const WADE_DRAG: f32 = 0.45;
const CRAB: f32 = 0.4;
const CRAB_RATE: f32 = 4.0;
const PIVOT: f32 = 0.12;
const BRAKE_OVER_MS: f32 = 1.0;
const CREEP_MS: f32 = 0.5;
const HEMMED_SHARE: f32 = 0.6;
const MOUNT_RETRY_S: f32 = 0.3;
const HEMMED_S: f32 = 0.35;
const HUNCH_AFTER_S: f32 = 0.1;
const AIR_MS2: f32 = 4.0;
const AIR_MS: f32 = 1.6;
const SLIDE_MS2: f32 = 8.0;
const CUT_G: f32 = 2.0;
const HOP_OFF: (f32, f32) = (1.6, 1.4);
const RECENT: usize = 6;
const STEER_TURNS: u32 = 15;
const ASSIST_TURNS: u32 = 3;
const STEER_STEP: f32 = 5.0 * std::f32::consts::PI / 180.0;
const STEER_PROBE_M: f32 = 0.15;
const STEER_DONE: f32 = 12.0 * std::f32::consts::PI / 180.0;
const DRAG_SHARE: f32 = 0.5;
const DRAG_AFTER_S: f32 = 0.2;
const STEER_KEEP_COS: f32 = 0.94;
const REFUSAL_REPEAT_S: f32 = 1.5;
const WINDUP_MAX_S: f32 = 0.07;
const WINDUP_MOVING_S: f32 = 0.05;
pub const VERDICT_SHOWN_S: f32 = 4.0;

#[derive(Clone, Copy, Debug, Default)]
pub struct Input {
    pub dir: Vec2,
    pub run: bool,
    pub sneak: bool,
    pub jump: bool,
    pub cut: bool,
    pub manual: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Ground,
    Drain,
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
            Place::Drain => "drain".into(),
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

impl Member {
    fn derive(who: Individual) -> Result<Member, String> {
        let def = species_db().get(&who.species).ok_or_else(|| format!("{}: unknown species '{}'", who.name, who.species))?;
        let traits = Traits::derive(def, &who).map_err(|e| e.to_string())?;
        Ok(Member { who, traits })
    }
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

#[derive(Clone, Copy, Debug)]
pub struct Snap {
    pub body: Body,
    pub vel: Vec2,
    pub wish: Vec2,
    pub speed: f32,
    pub gait: crate::Gait,
    pub place: Place,
    pub squeezing: bool,
    pub windup: Option<(f32, f32)>,
}

#[derive(Clone)]
pub struct Driver {
    pub world: std::sync::Arc<World3D>,
    pub around: std::sync::Arc<Around>,
    pub me: u32,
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
    pub vel: Vec2,
    wish: Vec2,
    turn: f32,
    crab: f32,
    sliding: bool,
    hemmed: f32,
    jump_buffer: f32,
    coyote: f32,
    grip: Vec2,
    letting_go: f32,
    recent: [Snap; RECENT],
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
    pub climb_allowed: bool,
    pub look_dir: Option<Vec2>,
    pub last_drop: Option<(f32, Verdict)>,
}

fn cos_between(a: Vec2, b: Vec2) -> f32 {
    a.dot(b) / (a.len() * b.len()).max(1e-6)
}

fn wrap(a: f32) -> f32 {
    (a + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI
}

fn heading_of(a: f32) -> Vec2 {
    Vec2::new(a.cos(), a.sin())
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

pub fn spots(at: Vec2) -> impl Iterator<Item = Vec2> {
    std::iter::once(at).chain([0.3, 0.6, 1.0, 1.5, 2.0, 3.0, 4.0, 6.0, 8.0].into_iter().flat_map(move |r| crate::map::ring_poly(at, r, 12)))
}

impl Driver {
    pub fn new(map: &MapData, start: Vec2, name: Option<&str>, species: &str) -> Result<Driver, String> {
        let db = species_db();
        let mut who_list = super::roster();
        let built = name.and_then(|n| n.split_once(':')).and_then(|(s, b)| Some((s.to_string(), b.parse().ok()?)));
        let (species, bcs) = built.as_ref().map_or((species, 5), |(s, b)| (s.as_str(), *b));
        let pick = match name.filter(|_| built.is_none()) {
            Some(n) => Some(who_list.iter().position(|i| i.name.eq_ignore_ascii_case(n)).ok_or_else(|| {
                let names: Vec<&str> = who_list.iter().map(|i| i.name.as_str()).collect();
                format!("--animal: no individual named '{n}' (the roster has {})", names.join(", "))
            })?),
            None if built.is_some() => None,
            None => who_list.iter().position(|i| i.species == species),
        };
        let who = match pick {
            Some(i) => i,
            None => {
                let def = db.get(species).ok_or_else(|| format!("unknown species '{species}'"))?;
                who_list.push(Individual { name: def.name.clone(), species: species.to_string(), age: super::AgeStage::Adult, bcs, seed: 1, size: Some(1.0) });
                who_list.len() - 1
            }
        };
        let roster = who_list.into_iter().map(Member::derive).collect::<Result<Vec<_>, _>>()?;
        Driver::with_world(std::sync::Arc::new(World3D::build(map)), roster, who, start)
    }

    pub fn one(world: std::sync::Arc<World3D>, species: &str, name: &str, seed: u64, start: Vec2) -> Result<Driver, String> {
        let member = Member::derive(Individual { name: name.to_string(), species: species.to_string(), age: super::AgeStage::Adult, bcs: 5, seed, size: None })?;
        Driver::with_world(world, vec![member], 0, start)
    }

    pub fn with_traits(world: std::sync::Arc<World3D>, who: Individual, traits: Traits, start: Vec2) -> Result<Driver, String> {
        Driver::with_world(world, vec![Member { who, traits }], 0, start)
    }

    fn with_world(world: std::sync::Arc<World3D>, roster: Vec<Member>, who: usize, start: Vec2) -> Result<Driver, String> {
        let body = spots(start).find_map(|p| Driver::body_at(&world, &roster[who], p).ok()).ok_or_else(|| format!("cannot stand near ({}, {})", start.x, start.y))?;
        let mut d = Driver {
            world,
            around: Default::default(),
            me: 0,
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
            vel: Vec2::default(),
            wish: Vec2::default(),
            turn: 0.0,
            crab: 0.0,
            sliding: false,
            hemmed: 0.0,
            jump_buffer: 0.0,
            coyote: 0.0,
            grip: Vec2::default(),
            letting_go: 0.0,
            recent: [Snap { body, vel: Vec2::default(), wish: Vec2::default(), speed: 0.0, gait: crate::Gait::Walk, place: Place::Ground, squeezing: false, windup: None }; RECENT],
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
            climb_allowed: true,
            look_dir: None,
            last_drop: None,
        };
        d.settle();
        Ok(d)
    }

    fn body_at(world: &World3D, m: &Member, at: Vec2) -> Result<Body, String> {
        Body::shaped(world, &m.traits, Shape::of(&m.who.species, &m.traits), at).map_err(|e| e.to_string())
    }

    pub fn other(&self) -> Other {
        Other { id: self.me, at: self.body.pos, heading: self.body.heading, fit: self.body.fit() }
    }

    pub fn scene<'a>(&'a self, t: &'a Traits) -> Scene<'a> {
        Scene { me: self.me, ..self.world.scene(t, &self.body.shape, &self.around) }
    }

    fn open(&self, t: &Traits, q: Vec2) -> bool {
        can_step_to(&self.scene(t), &self.body, q)
    }

    pub fn face_to(&mut self, heading: f32) {
        self.body.heading = heading;
        let mut body = self.body;
        body.refit(&self.scene(self.traits()));
        self.body = body;
        self.settle();
    }

    fn settle(&mut self) {
        self.stalled = 0.0;
        self.steer = None;
        self.speed = 0.0;
        self.vel = Vec2::default();
        self.turn = 0.0;
        self.windup = None;
        self.place = self.place_of();
        self.resting = self.place;
        self.cause = None;
        self.recent = [self.snap(); RECENT];
    }

    fn snap(&self) -> Snap {
        Snap { body: self.body, vel: self.vel, wish: self.wish, speed: self.speed, gait: self.gait, place: self.place, squeezing: self.squeezing, windup: self.windup }
    }

    pub fn past(&self, ticks: f32) -> (Snap, Snap, f32) {
        let last = (RECENT - 1) as f32;
        let at = last - ticks.clamp(0.0, last);
        let i = (at as usize).min(RECENT - 2);
        (self.recent[i], self.recent[i + 1], at - i as f32)
    }

    pub fn toward(&self, to: Vec2, run: bool, sneak: bool, span_s: f32) -> Input {
        let d = to - self.pos();
        let l = d.len();
        if l < 1e-3 {
            return Input::default();
        }
        let v = self.traits().gait_ms(run, sneak).max(1e-3);
        let k = (l / (v * span_s)).min((GRIP_MS2 * l).sqrt() / v).min(1.0);
        Input { dir: d * (k / l), run, sneak, ..Input::default() }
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
        let m = &self.roster[self.who];
        let clear = |b: &Body| Scene { me: self.me, ..self.world.scene(&m.traits, &b.shape, &self.around) }.excess(b.pos, b.heading, b.fit()) <= 0.0;
        self.body = spots(to).filter_map(|p| Driver::body_at(&self.world, m, p).ok()).find(clear).ok_or_else(|| format!("cannot stand near ({}, {})", to.x, to.y))?;
        self.face_to(heading);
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
            Mode::Climbing { .. } | Mode::Vault { .. } => return Place::Climbing,
            Mode::Airborne { .. } => return Place::Air,
            _ => {}
        }
        let (p, z) = (self.body.pos.xy(), self.body.pos.z);
        if self.world.in_drain(p, z) {
            return Place::Drain;
        }
        if let Some(hit) = self.world.bands_at(p).next() {
            if z >= self.world.map().ground_height(p) + self.world.fence(hit.seg.fence).height - 0.05 {
                return Place::Fence;
            }
        }
        if self.world.trees().iter().any(|tr| {
            let d = tr.pos.dist(p);
            (d <= tr.crown_radius_m && z >= tr.canopy_z() - 0.05) || (d <= tr.bough_radius() && (z - tr.bough_z()).abs() <= 0.25)
        }) {
            return Place::Tree;
        }
        if let Some(bi) = self.world.building_at(p) {
            if (z - roof_height(&self.world.map().buildings[bi as usize], p)).abs() <= 0.3 {
                return Place::Roof(bi);
            }
        }
        Place::Ground
    }

    fn grabbable_ahead(&self, t: &Traits, dir: Vec2) -> bool {
        let unit = if dir.len() > 0.01 { dir.norm() } else { heading_of(self.body.heading) };
        let p = self.body.pos;
        let w = &self.world;
        if w.in_drain(p.xy(), p.z) {
            return false;
        }
        let outside = w.building_at(p.xy()).is_none();
        GRAB_AHEAD_M.iter().map(|k| k + self.body.shape.front).map(|k| p.xy() + unit * k).any(|q| {
            w.trees_near(q, 0.1).any(|t| p.z < t.canopy_z() - 0.05)
                || w.pipes_near(q, 0.12).next().is_some()
                || outside && w.building_at(q).is_some()
                || w.fences_near(q, 0.1).any(|(f, on)| w.map().ground_height(on) + w.fence(f).height > p.z + t.step_up_m())
        })
    }

    fn face(&mut self, t: &Traits, dt: f32) {
        let air = match self.body.mode {
            Mode::Airborne { vel, .. } => vel.xy(),
            Mode::Vault { from, to, .. } => (to.xy() - from.xy()) * 50.0,
            _ => Vec2::default(),
        };
        let to = if let Some(look) = self.look_dir {
            look
        } else {
            match () {
                _ if air.len() > 0.3 => air,
                _ if matches!(self.body.mode, Mode::Climbing { .. }) => self.grip,
                _ if self.sliding && self.vel.len() > 0.2 && cos_between(self.vel, self.wish) > 0.5 => self.vel,
                _ => self.wish,
            }
        };
        let fast = ((self.vel.len() - TURN_SLOW.0) / (TURN_FAST.0 - TURN_SLOW.0)).clamp(0.0, 1.0);
        let most = TURN_SLOW.1 + (TURN_FAST.1 - TURN_SLOW.1) * fast;
        let off = if to.len() > 0.01 { wrap(to.y.atan2(to.x) - self.body.heading) } else { 0.0 };
        let want = (off * TURN_GAIN).clamp(-most, most);
        let want = want.clamp(-(1.4 * TURN_ACCEL * off.abs()).sqrt(), (1.4 * TURN_ACCEL * off.abs()).sqrt());
        self.turn += (want - self.turn).clamp(-TURN_ACCEL * dt, TURN_ACCEL * dt);
        let (mut body, to) = (self.body, wrap(self.body.heading + self.turn * dt));
        let turned = body.turn(&self.scene(t), to);
        if !turned && self.stalled > HUNCH_AFTER_S {
            body.hunch(&self.scene(t), to, dt);
        }
        self.body = body;
        self.hemmed = (self.hemmed - dt).max(0.0);
        if !turned {
            self.hemmed = HEMMED_S;
            self.turn = 0.0;
        }
    }

    fn accelerate(&mut self, t: &Traits, input: &Input, dt: f32) {
        let (m, p, speed) = (input.dir.len(), self.body.pos, self.vel.len());
        let wet = if self.world.in_drain(p.xy(), p.z) || self.world.map().in_underpass(p.xy(), p.z).is_some() { 0.0 } else { self.world.wet(t, p.xy()) };
        let swim_ms = (0.35 + 1.15 * t.length_m()).clamp(0.45, 1.55);
        let drag = if self.vel.len() > swim_ms { SPLASH_MS2 } else { SWIM_MS2 };
        let grip = GRIP_MS2 + (drag - GRIP_MS2) * wet;
        let pace = t.gait_ms(input.run, input.sneak) * (1.0 - WADE_DRAG * wet);
        let top = if wet > AFLOAT { pace.min(swim_ms) } else { pace };
        let off = if m > 0.01 { wrap(input.dir.y.atan2(input.dir.x) - self.body.heading) } else { 0.0 };
        let turned = ((off.abs() - 0.5) / 1.4).clamp(0.0, 1.0);
        let mut want = top * m.min(1.0) * (1.0 + (PIVOT - 1.0) * turned);
        if self.place == Place::Fence && off.abs() > CRAB {
            want = 0.0;
        }
        if want > CREEP_MS && !self.sliding {
            let along = if speed > 0.2 { self.vel.norm() } else { input.dir.norm() };
            let far = speed * speed / (2.0 * grip) + 0.15;
            let shut = |a: f32, d: f32| {
                let at = along.rot(a);
                !self.open(t, p.xy() + at * d)
            };
            if let Some(d) = (1..=5).map(|k| far * k as f32 / 5.0).find(|d| shut(0.0, *d)) {
                let floor = if shut(0.5, d) && shut(-0.5, d) { CREEP_MS } else { BRAKE_OVER_MS };
                want = want.min((2.0 * grip * (d - far / 5.0).max(0.0)).sqrt().max(floor));
            }
        }
        let spare = grip * (1.0 - (speed * self.turn / CORNER_MS2).powi(2)).max(0.15).sqrt();
        let next = speed + (want - speed).clamp(-spare * dt, spare * dt);
        let loose = CRAB * (1.0 - ((next - TURN_SLOW.0) / (TURN_FAST.0 - TURN_SLOW.0)).clamp(0.0, 1.0));
        if self.look_dir.is_some() && m > 0.01 && self.place != Place::Fence {
            let guard_want = top * 0.72 * m.min(1.0);
            let guard_next = speed + (guard_want - speed).clamp(-spare * dt, spare * dt);
            self.vel = input.dir.norm() * guard_next;
            return;
        }
        if self.hemmed > 0.0 && off.abs() > CRAB && m > 0.01 {
            let way = if off.abs() > std::f32::consts::FRAC_PI_2 { -heading_of(self.body.heading) } else { input.dir.norm() };
            self.vel = way * (HEMMED_SHARE * t.walk_ms.min(pace));
            return;
        }
        let aim = if m > 0.01 { off.clamp(-loose, loose) } else { 0.0 };
        self.crab += (aim - self.crab).clamp(-CRAB_RATE * dt, CRAB_RATE * dt);
        self.vel = heading_of(self.body.heading + self.crab) * next;
    }

    fn free_turn(&self, t: &Traits, dir: Vec2, side: f32, most: u32) -> Option<f32> {
        let m = dir.len();
        if m < 1e-4 {
            return None;
        }
        let unit = dir / m;
        let p = self.body.pos.xy();
        (0..=most).map(|k| k as f32 * STEER_STEP).find(|&turn| {
            let d = unit.rot(side * turn);
            [1.0_f32, 2.0, 3.0].iter().all(|k| self.open(t, p + d * (STEER_PROBE_M * k / 3.0)))
        })
    }

    pub fn tick(&mut self, mut input: Input, dt: f32) {
        if self.failed {
            return;
        }
        self.clock += dt;
        let t = self.roster[self.who].traits.clone();
        self.wish = input.dir;
        let grounded = self.body.mode == Mode::Ground;
        self.jump_buffer = if input.jump { JUMP_BUFFER_S } else { (self.jump_buffer - dt).max(0.0) };
        self.coyote = if grounded { COYOTE_S } else { (self.coyote - dt).max(0.0) };
        input.jump = false;
        let mut grab = false;
        if !grounded {
            self.windup = None;
            if matches!(self.body.mode, Mode::Airborne { .. }) && self.jump_buffer > 0.0 && self.coyote > 0.0 {
                self.body.mode = Mode::Ground;
                input.jump = true;
            }
        } else if self.jump_buffer > 0.0 && self.windup.is_none() {
            self.jump_buffer = 0.0;
            grab = self.grabbable_ahead(&t, input.dir);
            let long = if self.vel.len() > 0.3 { WINDUP_MOVING_S } else { t.jump_windup_s().min(WINDUP_MAX_S) };
            self.windup = Some((0.0, long));
            self.windup_run_up = self.body.run_up_m;
            self.say(format!("crouch: gathering for a jump, {long:.2} s"));
        }
        if let Some((el, long)) = self.windup {
            let (p, z) = (self.body.pos, self.body.pos.z);
            let ahead = p.xy() + self.vel * (2.0 * dt);
            let edge = self.scene(&t).floor(ahead, z, t.step_up_m()) < z - t.step_up_m();
            input.jump = el + dt >= long || edge;
            self.windup = (!input.jump).then_some((el + dt, long));
        }
        if input.jump {
            self.jump_buffer = 0.0;
            self.coyote = 0.0;
        }
        let pushing = input.dir.len() > 0.01;
        let asked = input.dir;
        let assist = if input.manual { ASSIST_TURNS } else { STEER_TURNS };
        if let Some((push, side)) = self.steer {
            let same = pushing && push.dot(asked) >= STEER_KEEP_COS * push.len() * asked.len();
            let keep = same && self.body.mode == Mode::Ground && self.windup.is_none() && !input.jump;
            match keep.then(|| self.free_turn(&t, asked, side, assist)).flatten() {
                Some(turn) if turn >= STEER_DONE => input.dir = asked.rot(side * turn),
                _ => self.steer = None,
            }
        }
        let climb = self.climb_allowed && grounded && self.clock >= self.no_mount_until && (grab || pushing && self.stalled >= if input.manual { MOUNT_PUSH_S } else { MOUNT_AFTER_S });
        let mut slack = 0.0;
        match self.body.mode {
            Mode::Ground => {
                self.accelerate(&t, &input, dt);
                self.grip = if pushing { asked } else { heading_of(self.body.heading) };
            }
            Mode::Airborne { ref mut vel, .. } => {
                let most = vel.x.hypot(vel.y).max(AIR_MS);
                let now = vel.xy() + asked * (AIR_MS2 * dt);
                let now = now * (most / now.len().max(1e-6)).min(1.0);
                (vel.x, vel.y) = (now.x, now.y);
                if input.cut && vel.z > 0.0 {
                    vel.z -= CUT_G * super::judge::G * dt;
                }
                self.vel = now;
            }
            Mode::Climbing { to, speed, winded, hold } => {
                self.vel = Vec2::default();
                let toward = if pushing { cos_between(asked, self.grip) } else { 0.0 };
                self.letting_go = if toward < -0.5 { self.letting_go + dt } else { 0.0 };
                if !self.climb_allowed {
                    let away = self.grip.norm() * -0.6;
                    let vel = super::Vec3::new(away.x, away.y, 0.2);
                    self.body.mode = Mode::Airborne { vel, origin: self.body.pos, peak_z: self.body.pos.z, winded: true };
                    self.no_mount_until = self.clock + 0.6;
                } else if input.manual {
                    slack = if toward > 0.3 { 0.0 } else if toward < -0.3 { 2.0 } else { 1.0 };
                    if self.jump_buffer > 0.0 {
                        let away = self.grip.norm() * -HOP_OFF.0;
                        let vel = super::Vec3::new(away.x, away.y, HOP_OFF.1);
                        self.jump_buffer = 0.0;
                        self.body.mode = Mode::Airborne { vel, origin: self.body.pos, peak_z: self.body.pos.z, winded };
                    }
                } else if self.letting_go >= LET_GO_S && to.z > self.body.pos.z {
                    let floor = self.scene(&t).floor(self.body.pos.xy(), self.body.pos.z, 0.05);
                    self.body.mode = Mode::Climbing { to: super::Vec3::at(self.body.pos.xy(), floor), speed, winded, hold };
                }
            }
            Mode::Recovering { .. } => self.vel = self.vel * (1.0 - SLIDE_MS2 * dt / self.vel.len().max(1e-3)).max(0.0),
            Mode::Vault { from, to, dur, .. } => self.vel = (to.xy() - from.xy()) / dur,
        }
        let intent = Intent { vel: self.vel, dir: input.dir, run: input.run, jump: input.jump, climb, sneak: input.sneak, slack };
        let before = self.body.pos;
        let mut body = self.body;
        let stepped = step_among(&self.scene(&t), &mut body, &intent, dt);
        self.body = body;
        let rep = match stepped {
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
        let moved = self.body.pos.xy().dist(before.xy());
        self.speed = moved / dt.max(1e-4);
        self.squeezing = rep.squeezing;
        self.sliding = rep.blocked && grounded;
        if self.sliding {
            let real = (self.body.pos.xy() - before.xy()) / dt;
            self.vel = real * (self.vel.len() / real.len().max(1e-6)).min(1.0);
        }
        self.face(&t, dt);
        if self.body.mode == Mode::Ground && pushing {
            let wanted = t.gait_ms(input.run, input.sneak) * input.dir.len() * dt;
            if rep.blocked && moved < 0.2 * wanted {
                self.stalled += dt;
            } else {
                self.stalled = (self.stalled - dt).max(0.0);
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
            let left = self.free_turn(&t, asked, 1.0, assist);
            let right = self.free_turn(&t, asked, -1.0, assist);
            let side = match (left, right) {
                (Some(l), Some(r)) => Some(if r < l { -1.0 } else { 1.0 }),
                (Some(_), None) => Some(1.0),
                (None, Some(_)) => Some(-1.0),
                (None, None) => None,
            };
            self.steer = side.map(|s| (asked, s));
            self.dragged = 0.0;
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
        if rep.blocked_by.is_some() {
            self.no_mount_until = self.clock + MOUNT_RETRY_S;
        }
        let p = self.place_of();
        self.place = p;
        self.recent.rotate_left(1);
        self.recent[RECENT - 1] = self.snap();
        if p.rests() && p != self.resting {
            let cause = self.cause.take().map(|c| format!(" ({c})")).unwrap_or_default();
            self.say(format!("transition {} -> {}{cause}", self.resting.name(), p.name()));
            self.counts.transitions += 1;
            self.resting = p;
        }
    }

    fn note(&mut self, t: &Traits, link: LinkKind, v: Verdict) {
        if let LinkKind::Drop { dz } = link {
            self.last_drop = Some((dz, v));
        }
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
        let (body, note) = match Driver::body_at(&self.world, &self.roster[idx], here) {
            Ok(b) => (b, ""),
            Err(_) => match Driver::body_at(&self.world, &self.roster[idx], self.start) {
                Ok(b) => (b, " (could not stand there: back at the start)"),
                Err(e) => {
                    self.say(format!("roster switch to {} refused: {e}", self.roster[idx].who.name));
                    return;
                }
            },
        };
        self.who = idx;
        self.body = body;
        self.counts.switches += 1;
        self.face_to(heading);
        let to = &self.roster[idx];
        let line = format!("roster switch: {from} -> {} ({}){note}", to.who.name, to.who.species);
        self.say(line);
        let to_name = self.roster[idx].who.name.clone();
        self.show(format!("now playing {to_name}"), true);
    }

    pub fn next_member(&self) -> usize {
        (self.who + 1) % self.roster.len()
    }

    pub fn take_drop(&mut self) -> Option<(f32, Verdict)> {
        self.last_drop.take()
    }

    pub fn face_dir(&mut self, dir: Vec2, dt: f32) {
        if dir.len() < 1e-4 {
            return;
        }
        let unit = dir.norm();
        self.look_dir = Some(unit);
        let aim = unit.y.atan2(unit.x);
        let off = wrap(aim - self.body.heading);
        let step = (TURN_SLOW.1 * 1.6) * dt.max(TICK);
        self.body.heading = wrap(self.body.heading + off.clamp(-step, step));
    }

    pub fn impulse(&mut self, dir: Vec2, speed: f32, lift: f32) {
        let m = dir.len();
        if m < 1e-4 || !speed.is_finite() || !lift.is_finite() {
            return;
        }
        let v = (dir / m) * speed;
        self.vel = v;
        match &mut self.body.mode {
            Mode::Airborne { vel, .. } => {
                vel.x = v.x;
                vel.y = v.y;
                vel.z = vel.z.min(0.3).max(lift);
            }
            Mode::Ground | Mode::Recovering { .. } | Mode::Climbing { .. } => {
                if lift > 0.05 {
                    self.body.mode = Mode::Airborne { vel: super::Vec3::new(v.x, v.y, lift), origin: self.body.pos, peak_z: self.body.pos.z, winded: false };
                } else {
                    self.body.mode = Mode::Recovering { left_s: 0.18 };
                }
            }
            Mode::Vault { .. } => {}
        }
    }
}

