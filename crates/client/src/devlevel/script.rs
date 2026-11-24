//! The scripted runs of the `garden` dev level, one per requirement, built from the stage phase 2 set (where the
//! chair is, which way the gardener faces, which pots are in front, beside and behind) so they work on any map.
//! A script plays the animal the way a careful player would: it reads the gardener's body (where they look, whether
//! they are getting suspicious, whether they are coming back) and keeps still while watched.
//!
//! * `sneak-behind`: creep up from behind and eat the seeds in the pots behind the gardener; pass when every seed
//!   there is eaten, nobody spotted the squirrel and it got back to where it started.
//! * `eat-front`: creep round and eat from a pot in front of the gardener; pass when the gardener spots the squirrel,
//!   chases it and catches it.
//! * `decoy`: wait behind, order the squad mate to draw the gardener off, eat the front pots while they chase it and
//!   get away before they are back; pass when the front seeds are eaten, the player was never spotted, nobody was
//!   caught and the player got away.

use sim::map::{FenceMaterial, MapData, Vec2};
use sim::town::{Order, Reaction, Town, TownCommand, TownEvent, NOTICE};

use super::{DevWorld, Stage, MATE};
use crate::drive::{Driver, Input, TICK};

pub const NAMES: [&str; 3] = ["sneak-behind", "eat-front", "decoy"];

/// Arrived within this distance.
const ARRIVE_M: f32 = 0.15;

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
    /// Work out the decoy spots now (from where the squad mate is) and give the order; `wait` is where the player
    /// waits.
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
pub fn approach_start(town: &Town, chair: Vec2, face: Vec2) -> Vec2 {
    let g = &town.plan.grid;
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

/// Whether a squirrel can run straight from `a` to `b` without meeting something it would climb instead: a building,
/// a tree trunk, a drainpipe, or a fence other than `allow` (the one it is meant to climb).
fn clear_run(map: &MapData, a: Vec2, b: Vec2, allow: Option<usize>) -> bool {
    let n = (dist(a, b) / 0.4).ceil().max(1.0) as u32;
    let trunks: Vec<(Vec2, f32)> = map.trees.iter().filter_map(|t| map.props.get(t.prop as usize).map(|p| (p.pos, t.trunk_radius_m))).collect();
    for i in 0..=n {
        let t = i as f32 / n as f32;
        let q = Vec2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t);
        if !map.in_bounds(q) || map.buildings.iter().any(|bd| sim::map::point_in_polygon(q, &bd.footprint)) {
            return false;
        }
        if trunks.iter().any(|(c, r)| dist(*c, q) < r + 1.0) || map.drainpipes.iter().any(|d| dist(d.pos, q) < 0.7) {
            return false;
        }
    }
    let cross = |p: Vec2, q: Vec2, c: Vec2, d: Vec2| {
        let o = |a: Vec2, b: Vec2, c: Vec2| (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
        (o(p, q, c) > 0.0) != (o(p, q, d) > 0.0) && (o(c, d, p) > 0.0) != (o(c, d, q) > 0.0)
    };
    !map.fences.iter().enumerate().any(|(fi, f)| Some(fi) != allow && f.points.windows(2).any(|w| cross(a, b, w[0], w[1])))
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
/// away from `player`) and somewhere to run to out of reach: the top of a solid fence 9-24 m off on that side that
/// they cannot walk round (else open ground 20 m off).
pub fn decoy_points(map: &MapData, town: &Town, eye: Vec2, look: Vec2, player: Vec2, mate: Vec2) -> Option<(Vec2, Vec2)> {
    let g = &town.plan.grid;
    let left = Vec2::new(-look.y, look.x);
    let rel = Vec2::new(player.x - eye.x, player.y - eye.y);
    let sgn = if rel.x * left.x + rel.y * left.y >= 0.0 { -1.0 } else { 1.0 };
    let spots: Vec<Vec2> = [(65.0, 5.0), (50.0, 5.0), (80.0, 4.5), (65.0, 4.0), (40.0, 4.5), (90.0, 4.0), (65.0, 3.2)].iter().map(|&(a, r)| add(eye, rot(look, sgn * a), r)).collect();
    let open_round = |p: &Vec2| [0.0_f32, 90.0, 180.0, 270.0].iter().all(|a| g.walkable(add(*p, rot(look, *a), 1.2)));
    // A clear run in from where the mate is; failing that, any open spot it can reach without going through a house.
    let lure = spots
        .iter()
        .copied()
        .find(|p| g.walkable(*p) && open_round(p) && clear_run(map, mate, *p, None))
        .or_else(|| spots.iter().copied().find(|p| g.walkable(*p) && !map.buildings.iter().any(|b| crate::devlevel::script::segment_hits(mate, *p, &b.footprint))))?;
    let dir = norm(Vec2::new(lure.x - eye.x, lure.y - eye.y));
    // Over a fence 9-24 m off on the lure's side: the point 2 m past it (the squad mate climbs it and drops down the
    // far side, where the person cannot follow).
    let mut best: Option<(f32, Vec2)> = None;
    for (fi, f) in map.fences.iter().enumerate() {
        // A solid fence with a top to stand on (railings and mesh are squeezed through, hedges have no top).
        if !(1.0..=2.2).contains(&f.height) || f.top_width_cm < 5.0 || f.see_through_cm > 0.0 || matches!(f.material, FenceMaterial::Hedge | FenceMaterial::ChainLink) {
            continue;
        }
        // Not through a gate, a missing panel or a hole: over the fence itself.
        let open: Vec<(f32, f32)> = map.openings.iter().filter(|o| o.fence == fi as u32).map(|o| (o.s0 - 1.0, o.s1 + 1.0)).collect();
        let mut s_at = 0.0;
        for w in f.points.windows(2) {
            let len = dist(w[0], w[1]);
            let s_seg = s_at;
            s_at += len;
            if len < 0.5 {
                continue;
            }
            let along = Vec2::new((w[1].x - w[0].x) / len, (w[1].y - w[0].y) / len);
            let n = (len / 0.5).ceil().max(1.0) as u32;
            for i in 1..n {
                let t = i as f32 / n as f32;
                if open.iter().any(|&(a, b)| (a..=b).contains(&(s_seg + len * t))) {
                    continue;
                }
                let p = Vec2::new(w[0].x + (w[1].x - w[0].x) * t, w[0].y + (w[1].y - w[0].y) * t);
                let v = Vec2::new(p.x - eye.x, p.y - eye.y);
                let d = v.x.hypot(v.y);
                if !(9.0..=24.0).contains(&d) || (v.x * dir.x + v.y * dir.y) < 0.55 * d || dist(p, player) < 8.0 {
                    continue;
                }
                let mut nrm = Vec2::new(-along.y, along.x);
                if nrm.x * v.x + nrm.y * v.y < 0.0 {
                    nrm = Vec2::new(-nrm.x, -nrm.y);
                }
                // The goal is just past the line: the squad mate climbs onto the top and stays there, out of reach.
                let top = add(p, nrm, 0.6);
                let beyond = add(p, nrm, 2.0);
                let near = add(p, nrm, -1.0);
                if !map.in_bounds(beyond) || map.is_blocked(beyond) || map.is_blocked(near) || !g.walkable(near) || !clear_run(map, lure, top, Some(fi)) {
                    continue;
                }
                let score = (d - 14.0).abs();
                if best.is_some_and(|b| score >= b.0) {
                    continue;
                }
                // The person must not be able to walk round: no way to the far side within 12 m.
                let walk_round = g.find_path(near, beyond, 8.0, 20_000).is_some_and(|p| {
                    let mut at = near;
                    let mut l = 0.0;
                    for q in &p {
                        l += dist(at, *q);
                        at = *q;
                    }
                    l <= 12.0
                });
                if !walk_round {
                    best = Some((score, top));
                }
            }
        }
    }
    let flee = best.map(|b| b.1).unwrap_or_else(|| add(eye, dir, 20.0));
    Some((lure, flee))
}

/// A spot 4-14 m from the chair, behind it, that the cover hides from someone standing at the chair.
fn hiding_spot(town: &Town, chair: Vec2, face: Vec2, near: Vec2) -> Option<Vec2> {
    let g = &town.plan.grid;
    let mut best: Option<(f32, Vec2)> = None;
    for k in 0..48 {
        let a = k as f32 * 7.5;
        for r in [4.0_f32, 5.5, 7.0, 9.0, 11.0, 14.0] {
            let p = add(chair, rot(face, a), r);
            if !g.walkable(p) || g.sight_clear(chair, 1.6, p, 0.3, 0.4) {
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
    best.map(|b| b.1)
}

/// Where to stand to eat from pot `p` (on its far side from the chair).
fn stand_at(town: &Town, chair: Vec2, thing: u32) -> Vec2 {
    let t = &town.plan.things[thing as usize];
    let out = norm(Vec2::new(t.pos.x - chair.x, t.pos.y - chair.y));
    add(t.pos, out, t.radius_m + 0.2)
}

impl DevScript {
    pub fn build(name: &str, map: &MapData, town: &Town, stage: &Stage) -> Result<DevScript, String> {
        let chair_i = stage.chair.ok_or("no garden chair")?;
        let chair = &town.plan.things[chair_i as usize];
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
                        let p = town.plan.things[*t as usize].pos;
                        let v = norm(Vec2::new(p.x - c.x, p.y - c.y));
                        v.x * f.x + v.y * f.y
                    };
                    off(a).total_cmp(&off(b))
                });
                steps.push(go(add(c, f, -3.6), false, true, true, "creep in from behind", 60.0));
                for t in behind {
                    steps.push(go(stand_at(town, c, t), false, true, true, "to a pot behind", 40.0));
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
                steps.push(go(stand_at(town, c, t), true, false, false, "dash to a pot in front", 10.0));
                steps.push(Step::Eat { thing: t, careful: false, max_s: 30.0, bail: false });
                for &t2 in front.iter().skip(1) {
                    steps.push(go(stand_at(town, c, t2), false, false, false, "the next pot in front", 10.0));
                    steps.push(Step::Eat { thing: t2, careful: false, max_s: 30.0, bail: false });
                }
                steps.push(Step::Home);
            }
            _ => {
                // The decoy run. The player waits behind on the right; the mate lures from the front left.
                let right = Vec2::new(-left.x, -left.y);
                let wait = [add(add(c, f, -4.0), right, 2.0), add(c, f, -4.0), add(add(c, f, -3.0), right, 1.5)].into_iter().find(|p| town.plan.grid.walkable(*p)).unwrap_or(s0);
                let (eye, _, look) = stage.gardener.map(|g| town.eye(g as usize)).unwrap_or((c, 1.0, f));
                // The decoy goes in on the side away from the player's waiting spot (the order itself is worked out when it
                // is given, from where the mate is then).
                let lure_left = {
                    let lf = Vec2::new(-look.y, look.x);
                    (wait.x - eye.x) * lf.x + (wait.y - eye.y) * lf.y < 0.0
                };
                let _ = map;
                // The player goes round the other side.
                let mine = if lure_left { right } else { left };
                let round = add(c, mine, 2.4);
                let mut front = pots_where("front");
                // The pot on the player's side first.
                front.sort_by(|a, b| {
                    let s = |t: &u32| {
                        let p = town.plan.things[*t as usize].pos;
                        -((p.x - c.x) * mine.x + (p.y - c.y) * mine.y)
                    };
                    s(a).total_cmp(&s(b))
                });
                if front.is_empty() {
                    return Err("no pots in front of the chair".into());
                }
                let hide = hiding_spot(town, c, f, wait).unwrap_or(s0);
                let order_at = steps.len();
                steps.push(go(wait, false, true, true, "creep to the waiting spot", 60.0));
                steps.push(Step::Decoy { wait });
                steps.push(Step::Until { cond: Cond::MateChasedAway { min_m: 3.0 }, timeout: 45.0, label: "wait for the chase" });
                steps.push(go(round, true, false, false, "round the side", 8.0));
                for t in front {
                    steps.push(go(stand_at(town, c, t), true, false, false, "to a pot in front", 6.0));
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
        let front_seeds = stage.pots.iter().filter(|p| p.1 == "front").map(|p| town.plan.things[p.0 as usize].seeds as u32).sum();
        Ok(DevScript { name, steps, idx: 0, t: 0.0, escape, eating: false, stalled_t: 0.0, home: false, max_awareness: 0.0, ate_in_view: false, lines: Vec::new(), over: false, tries_left: 2, front_seeds })
    }

    pub fn finished(&self) -> bool {
        self.over
    }

    /// Is somebody watching (or growing suspicious of) the animal? Watching means they would see it move: in their
    /// field of view, in range and with nothing in between, as the town's own senses judge it.
    fn watched(town: &Town, d: &Driver) -> bool {
        let c = super::critter_of(0, d);
        let seen = sim::town::senses::Seen { pos: c.pos, mid_z: c.z_ground + c.height_m * 0.5, top_z: c.z_ground + c.height_m, length_m: c.length_m, motion: sim::town::Motion::Sneak };
        (0..town.residents.len()).any(|r| {
            if !town.outdoors(r) {
                return false;
            }
            let (eye, z, look) = town.eye(r);
            let senses = town.plan.residents[r].senses;
            // A little wider than they really see: a careful player keeps a margin.
            let wide = sim::town::Senses { side_deg: senses.side_deg + 15.0, vision_m: senses.vision_m * 1.2, ..senses };
            sim::town::senses::sighting(&town.plan.grid, &wide, eye, z, look, &seen, town.light(c.pos)).strength > 0.0 || town.residents[r].awareness[0] >= NOTICE * 0.6
        })
    }

    /// The gardener is done with the decoy and turning back: time to go.
    fn coming_back(town: &Town, stage: &Stage) -> bool {
        let Some(g) = stage.gardener else { return false };
        match &town.residents[g as usize].reaction {
            Reaction::Return { .. } | Reaction::Routine | Reaction::Look { .. } | Reaction::Investigate { .. } => true,
            Reaction::Shoo { until, .. } => (*until as f32 - town.tick as f32) / 20.0 < 1.2,
            Reaction::Chase { critter, .. } => *critter == 0,
        }
    }

    fn next(&mut self, d: &Driver, why: &str) {
        let label = match self.steps.get(self.idx) {
            Some(Step::Go { label, .. }) | Some(Step::Until { label, .. }) => label.to_string(),
            Some(Step::Eat { thing, .. }) => format!("eat pot {thing}"),
            Some(Step::Decoy { .. }) => "decoy".to_string(),
            _ => String::new(),
        };
        self.lines.push(format!("script: {label}: {why} at {:.1},{:.1} after {:.1} s", d.pos().x, d.pos().y, self.t));
        self.idx += 1;
        self.t = 0.0;
        self.eating = false;
        self.stalled_t = 0.0;
    }

    pub fn take_lines(&mut self) -> Vec<String> {
        std::mem::take(&mut self.lines)
    }

    /// This tick's input and town commands.
    pub fn step(&mut self, town: &Town, stage: &Stage, d: &mut Driver, _mates: &[Driver], dt: f32) -> (Input, Vec<TownCommand>) {
        let mut cmds = Vec::new();
        for s in &town.residents {
            self.max_awareness = self.max_awareness.max(s.awareness[0]);
        }
        let caught = town.journal.iter().any(|(_, e)| matches!(e, TownEvent::Caught { critter: 0, .. }));
        if caught {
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
                    self.lines.push(format!("script: home free at {:.1},{:.1}", d.pos().x, d.pos().y));
                    self.over = true;
                    return (Input::default(), cmds);
                }
                Step::Again { to } => {
                    let left: u32 = stage.pots.iter().filter(|p| p.1 == "front").map(|p| town.things[p.0 as usize].seeds as u32).sum();
                    let eaten = self.front_seeds - left;
                    if eaten >= DECOY_SEEDS.min(self.front_seeds) || self.tries_left == 0 {
                        self.next(d, if eaten >= DECOY_SEEDS { "enough eaten" } else { "no tries left" });
                        continue;
                    }
                    // Wait (keeping still) until the gardener sits again and the squad mate is back.
                    let sitting = stage.gardener.is_some_and(|g| matches!(town.residents[g as usize].posture, sim::town::Posture::Sitting { .. }) && matches!(town.residents[g as usize].reaction, Reaction::Routine));
                    let mate_back = town.mates.iter().find(|m| m.critter == MATE).is_some_and(|m| m.phase == sim::town::Phase::Idle) && town.critters.iter().any(|c| c.id == MATE && dist(c.pos, d.pos()) < 5.0);
                    if sitting && mate_back {
                        self.tries_left -= 1;
                        self.lines.push(format!("script: only {eaten} seeds: the squad mate goes in again"));
                        self.idx = to;
                        self.t = 0.0;
                        continue;
                    }
                    if self.t > 90.0 {
                        self.next(d, "the gardener never settled again");
                        continue;
                    }
                    return (Input::default(), cmds);
                }
                Step::Decoy { wait } => {
                    let mate = town.critters.iter().find(|c| c.id == MATE).map_or(wait, |c| c.pos);
                    let g = stage.gardener.unwrap_or(0) as usize;
                    let (eye, _, look) = town.eye(g);
                    match decoy_points(d.world.map(), town, eye, look, wait, mate) {
                        Some((lure_at, flee_to)) => {
                            cmds.push(TownCommand::Order { mate: MATE, order: Order::Decoy { lure_at, flee_to } });
                            self.next(d, "decoy ordered");
                        }
                        None => {
                            self.lines.push("script: no clear spot for the decoy from where the squad mate is".into());
                            self.over = true;
                            return (Input::default(), cmds);
                        }
                    }
                    continue;
                }
                Step::Until { cond, timeout, .. } => {
                    let met = match cond {
                        Cond::MateChasedAway { min_m } => match town.chased_by(MATE) {
                            Some(r) => {
                                let chair = stage.chair.map_or(d.pos(), |c| town.plan.things[c as usize].pos);
                                dist(town.residents[r as usize].pos, chair) >= min_m
                            }
                            None => false,
                        },
                    };
                    if met {
                        self.next(d, "met");
                        continue;
                    }
                    if self.t > timeout {
                        self.lines.push("script: gave up waiting".into());
                        self.over = true;
                    }
                    return (Input::default(), cmds);
                }
                Step::Go { to, run, sneak, careful, timeout, .. } => {
                    let here = d.pos();
                    let l = dist(here, to);
                    if l <= ARRIVE_M {
                        self.next(d, "arrived");
                        continue;
                    }
                    if self.t > timeout {
                        self.next(d, "timed out");
                        continue;
                    }
                    if careful && Self::watched(town, d) {
                        return (Input::default(), cmds);
                    }
                    if d.stalled > 0.0 {
                        self.stalled_t += dt;
                    } else {
                        self.stalled_t = 0.0;
                    }
                    if self.stalled_t > 2.5 {
                        self.next(d, "stuck");
                        continue;
                    }
                    let t = d.traits();
                    let v = if run { t.run_ms } else { t.walk_ms } * if sneak { traverse::body::SNEAK_FACTOR } else { 1.0 };
                    let k = (l / (v * TICK).max(1e-4)).min(1.0);
                    let dir = Vec2::new((to.x - here.x) / l * k, (to.y - here.y) / l * k);
                    return (Input { dir, run, sneak, jump: false }, cmds);
                }
                Step::Eat { thing, careful, max_s, bail } => {
                    let st = &town.things[thing as usize];
                    let empty = st.seeds == 0;
                    if bail && Self::coming_back(town, stage) {
                        self.lines.push("script: the gardener is coming back: away".into());
                        cmds.push(TownCommand::StopEating { critter: 0 });
                        self.idx = self.escape.unwrap_or(self.steps.len());
                        self.t = 0.0;
                        self.eating = false;
                        continue;
                    }
                    if empty || self.t > max_s {
                        if self.eating {
                            cmds.push(TownCommand::StopEating { critter: 0 });
                        }
                        self.next(d, if empty { "every seed eaten" } else { "ran out of time" });
                        continue;
                    }
                    // Face the pot while eating from it.
                    let tp = town.plan.things[thing as usize].pos;
                    let here = d.pos();
                    d.body.heading = (tp.y - here.y).atan2(tp.x - here.x);
                    let watched = careful && Self::watched(town, d);
                    if watched {
                        if self.eating {
                            cmds.push(TownCommand::StopEating { critter: 0 });
                            self.eating = false;
                        }
                    } else if town.eating(0) != Some(thing) {
                        if self.eating && self.t > 1.0 && town.eating(0).is_none() {
                            // Started and stopped by itself: refused (out of reach) or done.
                            if town.journal.iter().rev().take(5).any(|(_, e)| matches!(e, TownEvent::Refused { critter: 0, .. })) {
                                self.next(d, "could not reach it");
                                continue;
                            }
                        }
                        cmds.push(TownCommand::Eat { critter: 0, thing });
                        self.eating = true;
                        if stage.pots.iter().any(|p| p.0 == thing && p.1 == "front") && !town.journal.iter().any(|(_, e)| matches!(e, TownEvent::Spotted { critter: 0, .. })) {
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
        let j = &w.town.journal;
        let has = |f: &dyn Fn(&TownEvent) -> bool| j.iter().any(|(_, e)| f(e));
        let spotted = has(&|e| matches!(e, TownEvent::Spotted { critter: 0, .. }));
        let chased = has(&|e| matches!(e, TownEvent::ChaseStarted { critter: 0, .. }));
        let caught = has(&|e| matches!(e, TownEvent::Caught { critter: 0, .. }));
        let mate_chased = has(&|e| matches!(e, TownEvent::ChaseStarted { critter: c, .. } if *c == MATE));
        let mate_caught = has(&|e| matches!(e, TownEvent::Caught { critter: c, .. } if *c == MATE));
        let order = has(&|e| matches!(e, TownEvent::OrderTaken { .. }));
        let seeds = |where_: &str| -> (u32, u32) {
            let ids: Vec<u32> = w.stage.pots.iter().filter(|p| p.1 == where_).map(|p| p.0).collect();
            let total: u32 = ids.iter().map(|&t| w.town.plan.things[t as usize].seeds as u32).sum();
            let left: u32 = ids.iter().map(|&t| w.town.things[t as usize].seeds as u32).sum();
            (total - left, total)
        };
        let (eb, tb) = seeds("behind");
        let (ef, tf) = seeds("front");
        let mut lines = vec![
            format!("player spotted: {spotted}, chased: {chased}, caught: {caught}; most anyone noticed the player: {:.2} (notice at {NOTICE}, spot at {})", self.max_awareness, sim::town::SPOT),
            format!("seeds eaten: behind {eb}/{tb}, front {ef}/{tf}; got home: {}", self.home),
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
        let label = w.town.clock_label();
        for l in lines {
            w.log.push(format!("[{:7.2}s {label}] {l}", w.clock));
        }
    }
}
