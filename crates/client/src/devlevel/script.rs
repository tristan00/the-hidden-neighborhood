//! The scripted runs of the `garden` dev level, one per requirement, built from the stage phase 2 set (where the
//! chair is, which way the gardener faces, which pots are in front, beside and behind) so they work on any map.
//! A script plays the animal the way a careful player would: it reads the gardener's body (where they look, whether
//! they are getting suspicious, whether they are coming back) and keeps still while watched. It plays through the
//! sim's commands only (move, eat, stop eating, a squad order), exactly as the keys do.
//!
//! * `sneak-behind`: creep up from behind and eat the seeds in the pots behind the gardener; pass when every seed
//!   there is eaten, nobody spotted the squirrel and it got back to where it started.
//! * `eat-front`: creep round and eat from a pot in front of the gardener; pass when the gardener spots the squirrel,
//!   chases it and catches it.
//! * `decoy`: wait behind, order the squad mate to draw the gardener off, eat the front pots while they chase it and
//!   get away before they are back; pass when the front seeds are eaten, the player was never spotted, nobody was
//!   caught and the player got away.

use sim::calls::{CallKind, CallOutcome, Errand};
use sim::humans::{PeopleEvent, Posture, Presence, Reaction, WalkGrid, NOTICE};
use sim::map::{MapData, Vec2};
use sim::{Command, EntityId, EventKind, Sim};

use super::{call, DevWorld, Stage};
use crate::drive::Input;

pub const NAMES: [&str; 3] = ["sneak-behind", "eat-front", "decoy"];

/// Arrived within this distance.
const ARRIVE_M: f32 = 0.2;

fn dist(a: Vec2, b: Vec2) -> f32 {
    (a.x - b.x).hypot(a.y - b.y)
}

fn norm(v: Vec2) -> Vec2 {
    let l = v.x.hypot(v.y);
    if l < 1e-6 {
        Vec2::new(1.0, 0.0)
    } else {
        Vec2::new(v.x / l, v.y / l)
    }
}

fn add(a: Vec2, v: Vec2, k: f32) -> Vec2 {
    Vec2::new(a.x + v.x * k, a.y + v.y * k)
}

fn rot(v: Vec2, deg: f32) -> Vec2 {
    let (s, c) = deg.to_radians().sin_cos();
    Vec2::new(v.x * c - v.y * s, v.x * s + v.y * c)
}

#[derive(Clone, Copy, Debug)]
enum Cond {
    /// The squad mate is being chased and the chaser is this far from where they sat.
    MateChasedAway { min_m: f32 },
}

/// Seeds from the front pots the decoy run wants (a pot's worth).
const DECOY_SEEDS: u32 = 6;

#[derive(Clone, Copy, Debug)]
enum Step {
    Go { to: Vec2, run: bool, sneak: bool, careful: bool, label: &'static str, timeout: f32 },
    Eat { thing: u32, careful: bool, max_s: f32, bail: bool },
    /// Give the decoy order now (from where the squad mate is); `wait` is where the player waits.
    Decoy { wait: Vec2 },
    Until { cond: Cond, timeout: f32, label: &'static str },
    /// The decoy run again from step `to` (the order) if the front pots still hold most of what the run wants and
    /// tries are left: once the gardener is back in the chair and the squad mate is back beside the player.
    Again { to: usize },
    /// The end: the animal is home free.
    Home,
}

pub struct DevScript {
    pub name: &'static str,
    steps: Vec<Step>,
    idx: usize,
    t: f32,
    /// Index of the escape steps a bail jumps to.
    escape: Option<usize>,
    eating: bool,
    stalled_t: f32,
    pub home: bool,
    /// Highest awareness any person had of the player.
    pub max_awareness: f32,
    /// The eat command was given at a pot in front of the gardener (eat-front).
    pub ate_in_view: bool,
    lines: Vec<String>,
    over: bool,
    tries_left: u8,
    /// Seeds in the front pots at the start.
    front_seeds: u32,
}

/// Verdict on a run.
pub struct Verdict {
    pub pass: bool,
    pub lines: Vec<String>,
}

/// Where the player starts: behind the chair, as far back (up to 8 m) as the garden goes in a straight line.
pub fn approach_start(g: &WalkGrid, chair: Vec2, face: Vec2) -> Vec2 {
    for ang in [0.0, 20.0, -20.0, 40.0, -40.0] {
        let back = rot(Vec2::new(-face.x, -face.y), ang);
        for d in [8.0, 7.0, 6.0, 5.0, 4.0, 3.5] {
            let p = add(chair, back, d);
            if g.walkable(p) && g.clear_walk(add(chair, back, 2.3), p) {
                return p;
            }
        }
    }
    add(chair, Vec2::new(-face.x, -face.y), 3.0)
}

/// Whether the segment `a`-`b` passes through the polygon.
pub fn segment_hits(a: Vec2, b: Vec2, poly: &[Vec2]) -> bool {
    let n = (dist(a, b) / 0.4).ceil().max(1.0) as u32;
    (0..=n).any(|i| {
        let t = i as f32 / n as f32;
        sim::map::point_in_polygon(Vec2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t), poly)
    })
}

/// For a decoy against the person at `eye` looking along `look`: a spot where they will see it (in front, on the side
/// away from `player`) that the squad mate at `mate` can run to. Where it then runs to is the sim's choice
/// (`sim::calls::decoy_refuge`).
pub fn lure_point(map: &MapData, sim: &Sim, eye: Vec2, look: Vec2, player: Vec2, mate: Vec2) -> Option<Vec2> {
    let g = &sim.world().modules.humans.plan.grid;
    let left = Vec2::new(-look.y, look.x);
    let rel = Vec2::new(player.x - eye.x, player.y - eye.y);
    let sgn = if rel.x * left.x + rel.y * left.y >= 0.0 { -1.0 } else { 1.0 };
    let spots: Vec<Vec2> = [(65.0, 5.0), (50.0, 5.0), (80.0, 4.5), (65.0, 4.0), (40.0, 4.5), (90.0, 4.0), (65.0, 3.2)].iter().map(|&(a, r)| add(eye, rot(look, sgn * a), r)).collect();
    let open_round = |p: &Vec2| [0.0_f32, 90.0, 180.0, 270.0].iter().all(|a| g.walkable(add(*p, rot(look, *a), 1.2)));
    spots
        .iter()
        .copied()
        .find(|p| g.walkable(*p) && open_round(p) && sim::calls::clear_run(map, mate, *p, None))
        .or_else(|| spots.iter().copied().find(|p| g.walkable(*p) && !map.buildings.iter().any(|b| segment_hits(mate, *p, &b.footprint))))
}

/// A spot 4-18 m from the chair, behind it, that the cover hides from someone standing at the chair; with none, the
/// farthest open spot behind it.
fn hiding_spot(map: &MapData, g: &WalkGrid, chair: Vec2, face: Vec2, near: Vec2) -> Option<Vec2> {
    let mut best: Option<(f32, Vec2)> = None;
    for k in 0..48 {
        let a = k as f32 * 7.5;
        for r in [4.0_f32, 5.5, 7.0, 9.0, 11.0, 14.0, 18.0] {
            let p = add(chair, rot(face, a), r);
            // Hidden from the chair, and a straight run from where the player waits (nothing to climb on the way back).
            if !g.walkable(p) || g.sight_clear(chair, 1.6, p, 0.3, 0.4) || !sim::calls::clear_run(map, near, p, None) {
                continue;
            }
            let behind = -((p.x - chair.x) * face.x + (p.y - chair.y) * face.y) / r;
            if behind < 0.3 {
                continue;
            }
            let score = dist(p, near) - 3.0 * behind;
            if best.map_or(true, |b| score < b.0) {
                best = Some((score, p));
            }
        }
    }
    best.map(|b| b.1).or_else(|| {
        // Nothing hides it: as far back as the garden goes.
        (0..9).flat_map(|k| [18.0_f32, 15.0, 12.0, 10.0].map(move |r| (k, r))).map(|(k, r)| add(chair, rot(Vec2::new(-face.x, -face.y), (k as f32 - 4.0) * 12.0), r)).find(|p| g.walkable(*p) && sim::calls::clear_run(map, near, *p, None))
    })
}

/// Where to stand to eat from pot `thing` (on its far side from the chair).
fn stand_at(sim: &Sim, chair: Vec2, thing: u32) -> Vec2 {
    let t = &sim.world().modules.humans.plan.things[thing as usize];
    let out = norm(Vec2::new(t.pos.x - chair.x, t.pos.y - chair.y));
    add(t.pos, out, t.radius_m + 0.2)
}

fn player_of(sim: &Sim) -> EntityId {
    sim.world().shared.player
}

impl DevScript {
    pub fn build(name: &str, map: &MapData, sim: &Sim, stage: &Stage) -> Result<DevScript, String> {
        let plan = &sim.world().modules.humans.plan;
        let chair_i = stage.chair.ok_or("no garden chair")?;
        let chair = &plan.things[chair_i as usize];
        let (c, f) = (chair.pos, norm(chair.facing));
        let left = Vec2::new(-f.y, f.x);
        let s0 = stage.start;
        let pots_where = |w: &str| -> Vec<u32> { stage.pots.iter().filter(|p| p.1 == w).map(|p| p.0).collect() };
        let go = |to, run, sneak, careful, label, timeout| Step::Go { to, run, sneak, careful, label, timeout };
        let mut steps = Vec::new();
        let mut escape = None;
        let name: &'static str = NAMES.iter().copied().find(|n| *n == name).ok_or(format!("no dev script '{name}'"))?;
        match name {
            "sneak-behind" => {
                let mut behind = pots_where("behind");
                if behind.is_empty() {
                    return Err("no pots behind the chair".into());
                }
                // The middle one first, then the sides.
                behind.sort_by(|a, b| {
                    let off = |t: &u32| {
                        let p = plan.things[*t as usize].pos;
                        let v = norm(Vec2::new(p.x - c.x, p.y - c.y));
                        v.x * f.x + v.y * f.y
                    };
                    off(a).total_cmp(&off(b))
                });
                steps.push(go(add(c, f, -3.6), false, true, true, "creep in from behind", 60.0));
                for t in behind {
                    steps.push(go(stand_at(sim, c, t), false, true, true, "to a pot behind", 40.0));
                    steps.push(Step::Eat { thing: t, careful: true, max_s: 40.0, bail: false });
                }
                steps.push(go(add(c, f, -3.6), false, true, true, "creep away", 40.0));
                steps.push(go(s0, false, true, true, "back where it came from", 60.0));
                steps.push(Step::Home);
            }
            "eat-front" => {
                let front = pots_where("front");
                let Some(&t) = front.first() else { return Err("no pots in front of the chair".into()) };
                let side = add(c, left, 2.6);
                steps.push(go(add(add(c, f, -3.0), left, 1.5), false, true, true, "creep in from behind", 60.0));
                steps.push(go(side, false, true, true, "round the side", 60.0));
                steps.push(go(stand_at(sim, c, t), true, false, false, "dash to a pot in front", 10.0));
                steps.push(Step::Eat { thing: t, careful: false, max_s: 30.0, bail: false });
                for &t2 in front.iter().skip(1) {
                    steps.push(go(stand_at(sim, c, t2), false, false, false, "the next pot in front", 10.0));
                    steps.push(Step::Eat { thing: t2, careful: false, max_s: 30.0, bail: false });
                }
                steps.push(Step::Home);
            }
            _ => {
                // The decoy run. The player waits behind on the right; the mate lures from the front left.
                let right = Vec2::new(-left.x, -left.y);
                let wait = [add(add(c, f, -4.0), right, 2.0), add(c, f, -4.0), add(add(c, f, -3.0), right, 1.5)].into_iter().find(|p| plan.grid.walkable(*p)).unwrap_or(s0);
                let (eye, look) = match stage.gardener {
                    Some(g) => {
                        let (e, _, l) = sim.world().modules.humans.eye(&sim.world().shared, g as usize);
                        (e, l)
                    }
                    None => (c, f),
                };
                // The decoy goes in on the side away from the player's waiting spot; the player goes round the other.
                let lure_left = {
                    let lf = Vec2::new(-look.y, look.x);
                    (wait.x - eye.x) * lf.x + (wait.y - eye.y) * lf.y < 0.0
                };
                let mine = if lure_left { right } else { left };
                let round = add(c, mine, 2.4);
                let mut front = pots_where("front");
                // The pot on the player's side first.
                front.sort_by(|a, b| {
                    let s = |t: &u32| {
                        let p = plan.things[*t as usize].pos;
                        -((p.x - c.x) * mine.x + (p.y - c.y) * mine.y)
                    };
                    s(a).total_cmp(&s(b))
                });
                if front.is_empty() {
                    return Err("no pots in front of the chair".into());
                }
                let hide = hiding_spot(map, &plan.grid, c, f, wait).unwrap_or(wait);
                let order_at = steps.len();
                steps.push(go(wait, false, true, true, "creep to the waiting spot", 60.0));
                steps.push(Step::Decoy { wait });
                steps.push(Step::Until { cond: Cond::MateChasedAway { min_m: 3.0 }, timeout: 45.0, label: "wait for the chase" });
                steps.push(go(round, true, false, false, "round the side", 8.0));
                for t in front {
                    steps.push(go(stand_at(sim, c, t), true, false, false, "to a pot in front", 6.0));
                    steps.push(Step::Eat { thing: t, careful: false, max_s: 10.0, bail: true });
                }
                escape = Some(steps.len());
                steps.push(go(round, true, false, false, "away round the side", 8.0));
                steps.push(go(wait, true, false, false, "away behind", 10.0));
                steps.push(go(hide, true, false, false, "into hiding", 15.0));
                steps.push(Step::Again { to: order_at });
                steps.push(Step::Home);
            }
        }
        let front_seeds = stage.pots.iter().filter(|p| p.1 == "front").map(|p| plan.things[p.0 as usize].seeds as u32).sum();
        Ok(DevScript { name, steps, idx: 0, t: 0.0, escape, eating: false, stalled_t: 0.0, home: false, max_awareness: 0.0, ate_in_view: false, lines: Vec::new(), over: false, tries_left: 2, front_seeds })
    }

    pub fn finished(&self) -> bool {
        self.over
    }

    /// Is somebody watching (or growing suspicious of) the animal? Watching means they would see it move: in their
    /// field of view, in range and with nothing in between, as the sim's own senses judge it.
    fn watched(sim: &Sim) -> bool {
        let w = sim.world();
        let h = &w.modules.humans;
        let me = player_of(sim);
        let d = &w.shared.movers.drivers[&me];
        let len = d.traits().length_m();
        let p = d.pos();
        let z = d.body.pos.z.max(0.0);
        let seen = sim::humans::senses::Seen { pos: p, mid_z: z + len * 0.3, top_z: z + len * 0.6, length_m: len, motion: sim::humans::Motion::Sneak };
        let clock_s = w.shared.clock.seconds_of_day();
        (0..h.humans.len()).any(|r| {
            let person = &h.humans[r];
            if person.presence != Presence::Outside {
                return false;
            }
            let (eye, ez, look) = h.eye(&w.shared, r);
            let senses = h.plan.residents[person.resident as usize].senses;
            // A little wider than they really see: a careful player keeps a margin.
            let wide = sim::humans::Senses { side_deg: senses.side_deg + 15.0, vision_m: senses.vision_m * 1.2, ..senses };
            sim::humans::senses::sighting(&h.plan.grid, &wide, eye, ez, look, &seen, h.light(sim.map(), clock_s, p)).strength > 0.0 || person.mind.awareness_of(me) >= NOTICE * 0.6
        })
    }

    /// The gardener is done with the decoy and nearly back (within 9 m of the chair), or would see the player now:
    /// time to go.
    fn coming_back(sim: &Sim, stage: &Stage, mate: EntityId) -> bool {
        let Some(g) = stage.gardener else { return false };
        let w = sim.world();
        let h = &w.modules.humans;
        let Some(p) = h.humans.iter().find(|p| p.resident == g) else { return false };
        let chair = stage.chair.map_or(Vec2::new(0.0, 0.0), |c| h.plan.things[c as usize].pos);
        let near = w.shared.bodies.get(&p.id).is_some_and(|b| dist(b.pos, chair) < 9.0);
        let done = match &p.life.reaction {
            Reaction::Return { .. } | Reaction::Routine | Reaction::Look { .. } | Reaction::Investigate { .. } => true,
            Reaction::Shoo { until, .. } => (*until as f32 - sim.tick() as f32) / 20.0 < 1.2,
            Reaction::Chase { target, .. } => *target != mate,
        };
        (done && near) || Self::watched(sim)
    }

    fn next(&mut self, at: Vec2, why: &str) {
        let label = match self.steps.get(self.idx) {
            Some(Step::Go { label, .. }) | Some(Step::Until { label, .. }) => label.to_string(),
            Some(Step::Eat { thing, .. }) => format!("eat pot {thing}"),
            Some(Step::Decoy { .. }) => "decoy".to_string(),
            _ => String::new(),
        };
        self.lines.push(format!("script: {label}: {why} at {:.1},{:.1} after {:.1} s", at.x, at.y, self.t));
        self.idx += 1;
        self.t = 0.0;
        self.eating = false;
        self.stalled_t = 0.0;
    }

    pub fn take_lines(&mut self) -> Vec<String> {
        std::mem::take(&mut self.lines)
    }

    /// This tick's input and commands (`dt`: seconds per sim tick).
    pub fn step(&mut self, sim: &Sim, stage: &Stage, mate: EntityId, dt: f32) -> (Input, Vec<Command>) {
        let mut cmds = Vec::new();
        let w = sim.world();
        let h = &w.modules.humans;
        let me = player_of(sim);
        let d = &w.shared.movers.drivers[&me];
        let here = d.pos();
        for p in &h.humans {
            self.max_awareness = self.max_awareness.max(p.mind.awareness_of(me));
        }
        if h.events.iter().any(|(_, e)| matches!(e, PeopleEvent::Caught { animal, .. } if *animal == me)) {
            self.lines.push("script: the player was caught".into());
            self.over = true;
            return (Input::default(), cmds);
        }
        loop {
            let Some(step) = self.steps.get(self.idx).copied() else {
                self.over = true;
                return (Input::default(), cmds);
            };
            self.t += dt;
            match step {
                Step::Home => {
                    self.home = true;
                    self.lines.push(format!("script: home free at {:.1},{:.1}", here.x, here.y));
                    self.over = true;
                    return (Input::default(), cmds);
                }
                Step::Again { to } => {
                    let left: u32 = stage.pots.iter().filter(|p| p.1 == "front").map(|p| h.things[p.0 as usize].seeds as u32).sum();
                    let eaten = self.front_seeds - left;
                    if eaten >= DECOY_SEEDS.min(self.front_seeds) || self.tries_left == 0 {
                        self.next(here, if eaten >= DECOY_SEEDS { "enough eaten" } else { "no tries left" });
                        continue;
                    }
                    // Wait (keeping still) until the gardener sits again and the squad mate is back.
                    let sitting = stage.gardener.and_then(|g| h.humans.iter().find(|p| p.resident == g)).is_some_and(|p| matches!(p.life.posture, Posture::Sitting { .. }) && matches!(p.life.reaction, Reaction::Routine));
                    let following = w.modules.calls.order_of(mate).is_some_and(|o| o.kind == CallKind::Send(Errand::Follow));
                    let mate_back = following && w.shared.bodies.get(&mate).is_some_and(|b| dist(b.pos, here) < 5.0);
                    if sitting && mate_back {
                        self.tries_left -= 1;
                        self.lines.push(format!("script: only {eaten} seeds: the squad mate goes in again"));
                        self.idx = to;
                        self.t = 0.0;
                        continue;
                    }
                    if self.t > 90.0 {
                        self.next(here, "the gardener never settled again");
                        continue;
                    }
                    return (Input::default(), cmds);
                }
                Step::Decoy { wait } => {
                    let mate_at = w.shared.bodies.get(&mate).map_or(wait, |b| b.pos);
                    let g = stage.gardener.and_then(|g| h.humans.iter().position(|p| p.resident == g)).unwrap_or(0);
                    let (eye, _, look) = h.eye(&w.shared, g);
                    match lure_point(sim.map(), sim, eye, look, wait, mate_at) {
                        Some(lure) => {
                            cmds.push(call(CallKind::Send(Errand::Decoy), mate, lure));
                            self.next(here, "decoy ordered");
                        }
                        None => {
                            self.lines.push("script: no clear spot for the decoy from where the squad mate is".into());
                            self.over = true;
                            return (Input::default(), cmds);
                        }
                    }
                    return (Input::default(), cmds);
                }
                Step::Until { cond, timeout, .. } => {
                    let met = match cond {
                        Cond::MateChasedAway { min_m } => {
                            let chair = stage.chair.map_or(here, |c| h.plan.things[c as usize].pos);
                            h.humans.iter().any(|p| matches!(p.life.reaction, Reaction::Chase { target, .. } if target == mate) && w.shared.bodies.get(&p.id).is_some_and(|b| dist(b.pos, chair) >= min_m))
                        }
                    };
                    if met {
                        self.next(here, "met");
                        continue;
                    }
                    if self.t > timeout {
                        self.lines.push("script: gave up waiting".into());
                        self.over = true;
                    }
                    return (Input::default(), cmds);
                }
                Step::Go { to, run, sneak, careful, timeout, .. } => {
                    let l = dist(here, to);
                    if l <= ARRIVE_M {
                        self.next(here, "arrived");
                        continue;
                    }
                    if self.t > timeout {
                        self.next(here, "timed out");
                        continue;
                    }
                    if careful && Self::watched(sim) {
                        return (Input::default(), cmds);
                    }
                    if d.stalled > 0.0 {
                        self.stalled_t += dt;
                    } else {
                        self.stalled_t = 0.0;
                    }
                    if self.stalled_t > 2.5 {
                        self.next(here, "stuck");
                        continue;
                    }
                    return (sim::Movers::toward(d, to, run, sneak), cmds);
                }
                Step::Eat { thing, careful, max_s, bail } => {
                    let st = &h.things[thing as usize];
                    let empty = st.seeds == 0;
                    if bail && Self::coming_back(sim, stage, mate) {
                        self.lines.push("script: the gardener is coming back: away".into());
                        cmds.push(Command::StopEating);
                        self.idx = self.escape.unwrap_or(self.steps.len());
                        self.t = 0.0;
                        self.eating = false;
                        return (Input::default(), cmds);
                    }
                    if empty || self.t > max_s {
                        if self.eating {
                            cmds.push(Command::StopEating);
                        }
                        self.next(here, if empty { "every seed eaten" } else { "ran out of time" });
                        return (Input::default(), cmds);
                    }
                    let watched = careful && Self::watched(sim);
                    if watched {
                        if self.eating {
                            cmds.push(Command::StopEating);
                            self.eating = false;
                        }
                    } else if h.eating(me) != Some(thing) {
                        if self.eating && self.t > 1.0 && h.eating(me).is_none() {
                            // Started and stopped by itself: refused (out of reach) or done.
                            if h.events.iter().rev().take(5).any(|(_, e)| matches!(e, PeopleEvent::Refused { animal, .. } if *animal == me)) {
                                self.next(here, "could not reach it");
                                continue;
                            }
                        }
                        cmds.push(Command::Eat { thing });
                        self.eating = true;
                        if stage.pots.iter().any(|p| p.0 == thing && p.1 == "front") && !h.events.iter().any(|(_, e)| matches!(e, PeopleEvent::Spotted { animal, .. } if *animal == me)) {
                            self.ate_in_view = true;
                        }
                    }
                    return (Input::default(), cmds);
                }
            }
        }
    }

    /// Did the run meet its requirement?
    pub fn verdict(&self, w: &DevWorld) -> Verdict {
        let world = w.sim.world();
        let h = &world.modules.humans;
        let me = w.player();
        let mate = w.mate;
        let has = |f: &dyn Fn(&PeopleEvent) -> bool| h.events.iter().any(|(_, e)| f(e));
        let spotted = has(&|e| matches!(e, PeopleEvent::Spotted { animal, .. } if *animal == me));
        let chased = has(&|e| matches!(e, PeopleEvent::ChaseStarted { animal, .. } if *animal == me));
        let caught = has(&|e| matches!(e, PeopleEvent::Caught { animal, .. } if *animal == me));
        let mate_chased = has(&|e| matches!(e, PeopleEvent::ChaseStarted { animal, .. } if *animal == mate));
        let mate_caught = has(&|e| matches!(e, PeopleEvent::Caught { animal, .. } if *animal == mate));
        let order = world.shared.journal.iter().any(|e| matches!(e.kind, EventKind::CallReceived { who, kind: CallKind::Send(Errand::Decoy), outcome: CallOutcome::Heeded, .. } if who == mate));
        let seeds = |where_: &str| -> (u32, u32) {
            let ids: Vec<u32> = w.stage.pots.iter().filter(|p| p.1 == where_).map(|p| p.0).collect();
            let total: u32 = ids.iter().map(|&t| h.plan.things[t as usize].seeds as u32).sum();
            let left: u32 = ids.iter().map(|&t| h.things[t as usize].seeds as u32).sum();
            (total - left, total)
        };
        let (eb, tb) = seeds("behind");
        let (ef, tf) = seeds("front");
        let mut lines = vec![
            format!("player spotted: {spotted}, chased: {chased}, caught: {caught}; most anyone noticed the player: {:.2} (notice at {NOTICE}, spot at {})", self.max_awareness, sim::humans::SPOT),
            format!("seeds eaten: behind {eb}/{tb}, front {ef}/{tf}; got home: {}", self.home),
            format!("walkers set down after being stuck: {}", h.stuck_fallbacks),
        ];
        let pass = match self.name {
            "sneak-behind" => !spotted && !caught && tb > 0 && eb == tb && self.home,
            "eat-front" => {
                lines.push(format!("ate in the gardener's view before being spotted: {}", self.ate_in_view));
                self.ate_in_view && spotted && chased && caught
            }
            _ => {
                lines.push(format!("order taken: {order}, squad mate chased: {mate_chased}, squad mate caught: {mate_caught}"));
                order && mate_chased && !mate_caught && !spotted && !caught && tf > 0 && ef >= tf.min(DECOY_SEEDS) && self.home
            }
        };
        Verdict { pass, lines }
    }
}

/// The script's log lines, for the dev world (moved out each tick).
pub fn drain(w: &mut DevWorld) {
    if let Some(s) = w.script.as_mut() {
        let lines = s.take_lines();
        let label = w.clock_label();
        for l in lines {
            w.log.push(format!("[{:7.2}s {label}] {l}", w.clock));
        }
    }
}
