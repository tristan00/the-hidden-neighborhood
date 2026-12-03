use mechanics::{Command, Play};
use sim::humans::{PeopleEvent, Presence, WalkGrid, NOTICE};
use sim::map::Vec2;
use sim::EntityId;

use super::{DevWorld, Stage};
use crate::drive::Input;

pub const NAMES: [&str; 2] = ["sneak-behind", "eat-front"];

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
enum Step {
    Go { to: Vec2, run: bool, sneak: bool, careful: bool, label: &'static str, timeout: f32 },
    Eat { thing: u32, careful: bool, max_s: f32 },
    Home,
}

pub struct DevScript {
    pub name: &'static str,
    steps: Vec<Step>,
    idx: usize,
    t: f32,
    stalled_t: f32,
    pub home: bool,
    pub max_awareness: f32,
    pub ate_in_view: bool,
    lines: Vec<String>,
    over: bool,
}

pub struct Verdict {
    pub pass: bool,
    pub lines: Vec<String>,
}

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

fn stand_at(sim: &Play, chair: Vec2, thing: u32) -> Vec2 {
    let t = &sim.world().modules.humans.plan.things[thing as usize];
    let out = norm(Vec2::new(t.pos.x - chair.x, t.pos.y - chair.y));
    add(t.pos, out, t.radius_m + 0.2)
}

fn player_of(sim: &Play) -> EntityId {
    sim.world().shared.player
}

impl DevScript {
    pub fn build(name: &str, sim: &Play, stage: &Stage) -> Result<DevScript, String> {
        let plan = &sim.world().modules.humans.plan;
        let chair_i = stage.chair.ok_or("no garden chair")?;
        let chair = &plan.things[chair_i as usize];
        let (c, f) = (chair.pos, norm(chair.facing));
        let left = Vec2::new(-f.y, f.x);
        let s0 = stage.start;
        let pots_where = |w: &str| -> Vec<u32> { stage.pots.iter().filter(|p| p.1 == w).map(|p| p.0).collect() };
        let go = |to, run, sneak, careful, label, timeout| Step::Go { to, run, sneak, careful, label, timeout };
        let mut steps = Vec::new();
        let name: &'static str = NAMES.iter().copied().find(|n| *n == name).ok_or(format!("no dev script '{name}'"))?;
        match name {
            "sneak-behind" => {
                let mut behind = pots_where("behind");
                if behind.is_empty() {
                    return Err("no pots behind the chair".into());
                }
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
                    steps.push(Step::Eat { thing: t, careful: true, max_s: 40.0 });
                }
                steps.push(go(add(c, f, -3.6), false, true, true, "creep away", 40.0));
                steps.push(go(s0, false, true, true, "back where it came from", 60.0));
                steps.push(Step::Home);
            }
            _ => {
                let front = pots_where("front");
                let Some(&t) = front.first() else { return Err("no pots in front of the chair".into()) };
                let side = add(c, left, 2.6);
                steps.push(go(add(add(c, f, -3.0), left, 1.5), false, true, true, "creep in from behind", 60.0));
                steps.push(go(side, false, true, true, "round the side", 60.0));
                steps.push(go(stand_at(sim, c, t), true, false, false, "dash to a pot in front", 10.0));
                steps.push(Step::Eat { thing: t, careful: false, max_s: 30.0 });
                for &t2 in front.iter().skip(1) {
                    steps.push(go(stand_at(sim, c, t2), false, false, false, "the next pot in front", 10.0));
                    steps.push(Step::Eat { thing: t2, careful: false, max_s: 30.0 });
                }
                steps.push(Step::Home);
            }
        }
        Ok(DevScript { name, steps, idx: 0, t: 0.0, stalled_t: 0.0, home: false, max_awareness: 0.0, ate_in_view: false, lines: Vec::new(), over: false })
    }

    pub fn finished(&self) -> bool {
        self.over
    }

    fn watched(sim: &Play) -> bool {
        let w = sim.world();
        let h = &w.modules.humans;
        let me = player_of(sim);
        let d = &w.shared.movers.drivers[&me];
        let len = d.traits().length_m();
        let p = d.pos();
        let z = (d.body.pos.z - sim.map().ground_height(p)).max(0.0);
        let seen = sim::humans::senses::Seen { pos: p, mid_z: z + len * 0.3, top_z: z + len * 0.6, length_m: len, motion: sim::humans::Motion::Sneak };
        let clock_s = w.shared.clock.seconds_of_day();
        (0..h.humans.len()).any(|r| {
            let person = &h.humans[r];
            if person.presence != Presence::Outside {
                return false;
            }
            let (eye, ez, look) = h.eye(&w.shared, r);
            let senses = h.plan.residents[person.resident as usize].senses;
            let wide = sim::humans::Senses { side_deg: senses.side_deg + 15.0, vision_m: senses.vision_m * 1.2, ..senses };
            sim::humans::senses::sighting(&h.plan.grid, &wide, eye, ez, look, &seen, h.light(sim.map(), clock_s, p)).strength > 0.0 || person.mind.awareness_of(me) >= NOTICE * 0.6
        })
    }

    fn next(&mut self, at: Vec2, why: &str) {
        let label = match self.steps.get(self.idx) {
            Some(Step::Go { label, .. }) => label.to_string(),
            Some(Step::Eat { thing, .. }) => format!("eat pot {thing}"),
            _ => String::new(),
        };
        self.lines.push(format!("script: {label}: {why} at {:.1},{:.1} after {:.1} s", at.x, at.y, self.t));
        self.idx += 1;
        self.t = 0.0;
        self.stalled_t = 0.0;
    }

    pub fn take_lines(&mut self) -> Vec<String> {
        std::mem::take(&mut self.lines)
    }

    pub fn step(&mut self, sim: &Play, stage: &Stage, dt: f32) -> (Input, Vec<Command>) {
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
                    let aim = if !h.plan.grid.clear_walk(here, to) || d.stalled > 0.2 {
                        h.plan.grid.find_path(here, to, 12.0, 8000).and_then(|p| p.into_iter().find(|q| dist(here, *q) > 0.35)).unwrap_or(to)
                    } else {
                        to
                    };
                    return (sim::Movers::toward(d, aim, run, sneak), cmds);
                }
                Step::Eat { thing, careful, max_s } => {
                    let st = &h.things[thing as usize];
                    let empty = st.seeds == 0;
                    if empty || self.t > max_s {
                        self.next(here, if empty { "every seed eaten" } else { "ran out of time" });
                        return (Input::default(), cmds);
                    }
                    if !(careful && Self::watched(sim)) {
                        cmds.push(Command::Eat);
                        if stage.pots.iter().any(|p| p.0 == thing && p.1 == "front") && !h.events.iter().any(|(_, e)| matches!(e, PeopleEvent::Spotted { animal, .. } if *animal == me)) {
                            self.ate_in_view = true;
                        }
                    }
                    return (Input::default(), cmds);
                }
            }
        }
    }

    pub fn verdict(&self, w: &DevWorld) -> Verdict {
        let world = w.sim().world();
        let h = &world.modules.humans;
        let me = w.player();
        let has = |f: &dyn Fn(&PeopleEvent) -> bool| h.events.iter().any(|(_, e)| f(e));
        let spotted = has(&|e| matches!(e, PeopleEvent::Spotted { animal, .. } if *animal == me));
        let chased = has(&|e| matches!(e, PeopleEvent::ChaseStarted { animal, .. } if *animal == me));
        let caught = has(&|e| matches!(e, PeopleEvent::Caught { animal, .. } if *animal == me));
        let seeds = |where_: &str| -> (u32, u32) {
            let ids: Vec<u32> = w.stage.iter().flat_map(|s| &s.pots).filter(|p| p.1 == where_).map(|p| p.0).collect();
            let total: u32 = ids.iter().map(|&t| h.plan.things[t as usize].seeds as u32).sum();
            let left: u32 = ids.iter().map(|&t| h.things[t as usize].seeds as u32).sum();
            (total - left, total)
        };
        let (eb, tb) = seeds("behind");
        let (ef, tf) = seeds("front");
        let mut lines = vec![
            format!("player spotted: {spotted}, chased: {chased}, caught: {caught}; most anyone noticed the player: {:.2} (notice at {NOTICE}, spot at {})", self.max_awareness, sim::humans::SPOT),
            format!("seeds eaten: behind {eb}/{tb}, front {ef}/{tf}; got home: {}", self.home),
            format!("route replans after blocked movement: {}", h.route_replans),
        ];
        let pass = match self.name {
            "sneak-behind" => !spotted && !caught && tb > 0 && eb == tb && self.home,
            _ => {
                lines.push(format!("ate in the gardener's view before being spotted: {}", self.ate_in_view));
                self.ate_in_view && spotted && chased && caught
            }
        };
        Verdict { pass, lines }
    }
}

pub fn drain(w: &mut DevWorld) {
    if let Some(s) = w.script.as_mut() {
        let lines = s.take_lines();
        let label = w.clock_label();
        for l in lines {
            w.log.push(format!("[{:7.2}s {label}] {l}", w.clock));
        }
    }
}
