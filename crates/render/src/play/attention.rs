use super::figures::hash64;
use crate::assets::LoadedSkinnedModel;
use bevy::prelude::*;
use serde::Deserialize;

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Stalk {
    pub drop: f32,
    pub neck: f32,
    pub head: f32,
    pub ears: f32,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Bristle {
    pub wide: f32,
    pub tall: f32,
    pub head: f32,
    pub tail: f32,
    pub ramp_s: f32,
}

struct Leg {
    upper: usize,
    lower: usize,
    foot: usize,
}

pub(crate) struct AnimalMotion {
    seed: u64,
    root: usize,
    root_y: f32,
    neck: (usize, Vec3, Vec3),
    head: (usize, Vec3, Vec3),
    breath: Option<(usize, Vec3)>,
    ears: Vec<(usize, Vec3)>,
    nose: Option<(usize, Vec3)>,
    tail: Vec<usize>,
    legs: Vec<Leg>,
    frames: Vec<(Vec3, Vec3)>,
    world: Vec<Transform>,
}

fn tail_chain(model: &LoadedSkinnedModel) -> Vec<usize> {
    let mut chain = Vec::new();
    let mut at = model.joints.iter().position(|j| j.name == "tail_a");
    while let Some(j) = at {
        chain.push(j);
        at = model.joints.iter().position(|c| c.parent == Some(j) && c.name.starts_with("tail"));
    }
    chain
}

const TAIL_LAY_RISE: [f32; 3] = [-0.22, 0.02, 0.16];
const BREATH_RAD: f32 = 0.035;
const GLANCE_MIN_RAD: f32 = 0.42;
const GLANCE_MAX_RAD: f32 = 0.8;
const AIR_SWEEP_HZ: f64 = 0.55;
const AIR_SWEEP_RAD: f32 = 0.5;
const AIR_LIFT_RAD: f32 = 0.42;

fn unit(seed: u64, salt: u64) -> f64 {
    (hash64(seed ^ salt) >> 40) as f64 / 16_777_216.0
}

fn smooth(x: f64) -> f64 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

fn pulse(t: f64, len: f64) -> f64 {
    smooth(t / (len * 0.35)) * smooth((len - t) / (len * 0.65))
}

fn twitch(seed: u64, salt: u64, time: f64, gap: [f64; 2], len: f64) -> f64 {
    let period = gap[0] + (gap[1] - gap[0]) * unit(seed, salt);
    let cycle = time / period + unit(seed, salt ^ 0x9e37);
    let at = (cycle.rem_euclid(1.0)) * period - 0.2 * period * unit(seed ^ cycle.floor() as u64, salt ^ 0x51ab);
    if (0.0..len).contains(&at) { pulse(at, len) } else { 0.0 }
}

impl AnimalMotion {
    pub fn new(model: &LoadedSkinnedModel, seed: u64) -> Option<Self> {
        let index = |name: &str| model.joints.iter().position(|j| j.name == name);
        let axis = |joint: usize, dir: Vec3| model.joints[joint].inverse_bind.transform_vector3(dir).normalize();
        let root = index("root")?;
        let neck = index("neck")?;
        let head = index("head")?;
        let mut legs = Vec::new();
        for (foot, j) in model.joints.iter().enumerate() {
            if !j.name.contains("paw_") && !j.name.contains("foot_") {
                continue;
            }
            let Some(lower) = j.parent else { continue };
            let Some(upper) = model.joints[lower].parent else { continue };
            legs.push(Leg { upper, lower, foot });
        }
        if legs.len() != 4 {
            return None;
        }
        let root_y = model.joints[root].inverse_bind.inverse().w_axis.y;
        Some(Self {
            seed,
            root,
            root_y,
            neck: (neck, axis(neck, Vec3::Y), axis(neck, Vec3::Z)),
            head: (head, axis(head, Vec3::Y), axis(head, Vec3::Z)),
            breath: index("chest").or(index("spine")).map(|j| (j, axis(j, Vec3::Z))),
            ears: ["ear_l", "ear_r"].into_iter().filter_map(index).map(|j| (j, axis(j, Vec3::Z))).collect(),
            nose: index("nose").map(|j| (j, axis(j, Vec3::Z))),
            tail: tail_chain(model),
            legs,
            frames: (0..model.joints.len()).map(|j| (axis(j, Vec3::Z).abs(), axis(j, Vec3::Y).abs())).collect(),
            world: Vec::new(),
        })
    }

    fn stretch(&self, joint: usize, wide: f32, tall: f32) -> Vec3 {
        let (side, up) = self.frames[joint];
        Vec3::ONE + side * (wide - 1.0) + up * (tall - 1.0)
    }

    pub fn bristle(&self, pose: &mut [Transform], k: f32, b: &Bristle) {
        if k <= 1e-3 {
            return;
        }
        let k = k * k * (3.0 - 2.0 * k);
        let wide = 1.0 + (b.wide - 1.0) * k;
        let tall = 1.0 + (b.tall - 1.0) * k;
        pose[self.root].scale *= self.stretch(self.root, wide, tall);
        pose[self.root].translation.y += self.root_y * (tall - 1.0);
        pose[self.neck.0].scale *= self.stretch(self.neck.0, 1.0 / wide, 1.0 / tall);
        let tilt = b.head.to_radians() * k * 0.5;
        Self::rotate(pose, (self.neck.0, self.neck.2), tilt);
        Self::rotate(pose, (self.head.0, self.head.2), tilt);
        if let Some(&first) = self.tail.first() {
            pose[first].scale *= 1.0 + (b.tail - 1.0) * k;
        }
    }

    pub fn amount(clip: &str) -> f32 {
        match clip {
            "idle" => 1.0,
            "crouch" => 0.85,
            "sit" => 0.7,
            "walk" => 0.5,
            "eat" | "drink" => 0.35,
            "sniff" => 0.3,
            "dig" => 0.2,
            "run" => 0.15,
            _ => 0.0,
        }
    }

    pub fn idle_glance(&self, time: f64) -> Vec2 {
        let period = 3.2 + 2.4 * unit(self.seed, 0x71c3);
        let cycle = time / period + unit(self.seed, 0x22d1);
        let key = hash64(self.seed ^ (cycle.floor() as u64).wrapping_mul(0x5bd1));
        let t = cycle.rem_euclid(1.0) * period;
        let signed = |shift: u32| ((key >> shift) & 255) as f32 / 127.5 - 1.0;
        let hold = (smooth((t - 0.3) / 0.45) * smooth((period * 0.7 - t) / 0.5)) as f32;
        let side = signed(0);
        let yaw = side.signum() * (GLANCE_MIN_RAD + (GLANCE_MAX_RAD - GLANCE_MIN_RAD) * side.abs());
        Vec2::new(yaw * hold, 0.15 * signed(8) * hold)
    }

    fn rotate(pose: &mut [Transform], (joint, axis): (usize, Vec3), angle: f32) {
        if angle.abs() > 1e-5 {
            pose[joint].rotation *= Quat::from_axis_angle(axis, angle);
        }
    }

    fn solve_world(&mut self, model: &LoadedSkinnedModel, pose: &[Transform]) {
        self.world.clear();
        for (i, j) in model.joints.iter().enumerate() {
            let parent = j.parent.map_or(Transform::IDENTITY, |p| self.world[p]);
            self.world.push(parent.mul_transform(pose[i]));
        }
    }

    pub fn stalk(&mut self, model: &LoadedSkinnedModel, pose: &mut [Transform], k: f32, s: &Stalk) {
        if k <= 1e-3 {
            return;
        }
        self.solve_world(model, pose);
        let feet: Vec<(Vec3, Quat)> = self.legs.iter().map(|l| (self.world[l.foot].translation, self.world[l.foot].rotation)).collect();
        let low = self.root_y * (1.0 - s.drop);
        let sink = (pose[self.root].translation.y - low).max(0.0) * k;
        pose[self.root].translation.y -= sink;
        Self::rotate(pose, (self.neck.0, self.neck.2), s.neck.to_radians() * k);
        Self::rotate(pose, (self.head.0, self.head.2), s.head.to_radians() * k);
        for &ear in &self.ears {
            Self::rotate(pose, ear, s.ears.to_radians() * k);
        }
        self.solve_world(model, pose);
        for (leg, (goal, turn)) in self.legs.iter().zip(feet) {
            let hip = self.world[leg.upper];
            let knee = self.world[leg.lower];
            let ankle = self.world[leg.foot];
            let Some((first, second)) = super::footing::solve(hip.translation, knee.translation, ankle.translation, goal) else { continue };
            let parent = model.joints[leg.upper].parent.map_or(Quat::IDENTITY, |p| self.world[p].rotation);
            let upper = first * hip.rotation;
            let lower = second * knee.rotation;
            pose[leg.upper].rotation = (parent.inverse() * upper).normalize();
            pose[leg.lower].rotation = (upper.inverse() * lower).normalize();
            pose[leg.foot].rotation = (lower.inverse() * turn).normalize();
        }
        self.lay_tail(model, pose, k);
    }

    pub fn lay_tail(&mut self, model: &LoadedSkinnedModel, pose: &mut [Transform], k: f32) {
        if k <= 1e-3 || self.tail.len() < 2 {
            return;
        }
        self.solve_world(model, pose);
        let last = self.tail.len() - 1;
        let tip_local = {
            let (a, b) = (self.world[self.tail[last - 1]], self.world[self.tail[last]]);
            a.rotation.inverse() * (b.translation - a.translation).normalize_or(Vec3::NEG_X)
        };
        for n in 0..self.tail.len() {
            let joint = self.tail[n];
            let here = self.world[joint];
            let dir = match self.tail.get(n + 1) {
                Some(&next) => (self.world[next].translation - here.translation).normalize_or(Vec3::NEG_X),
                None => here.rotation * tip_local,
            };
            let goal = Vec3::new(-1.0, TAIL_LAY_RISE[n.min(TAIL_LAY_RISE.len() - 1)], 0.0).normalize();
            let turn = Quat::IDENTITY.slerp(Quat::from_rotation_arc(dir, goal), k.min(1.0));
            let parent = model.joints[joint].parent.map_or(Quat::IDENTITY, |q| self.world[q].rotation);
            let world_rot = turn * here.rotation;
            pose[joint].rotation = (parent.inverse() * world_rot).normalize();
            self.solve_world(model, pose);
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn apply(&self, pose: &mut [Transform], time: f64, strength: f32, look: Vec2, sniffing: bool, alert: f32, air: f32) {
        let k = strength.clamp(0.0, 1.0);
        if k > 0.0 {
            let breath = ((time / (1.1 + 0.4 * unit(self.seed, 0x1b)) + unit(self.seed, 0x2c)) * std::f64::consts::TAU).sin() as f32;
            if let Some(b) = self.breath {
                Self::rotate(pose, b, BREATH_RAD * breath * k);
            }
            Self::rotate(pose, (self.neck.0, self.neck.2), 0.4 * BREATH_RAD * breath * k);
            for (side, &ear) in self.ears.iter().enumerate() {
                let flick = twitch(self.seed, 0xea0 + side as u64, time, [2.0, 6.0], 0.2) as f32;
                let size = (15.0 + 10.0 * unit(self.seed, 0xe5 + side as u64) as f32).to_radians();
                Self::rotate(pose, ear, size * flick * k - 0.3 * alert);
            }
            if let Some(nose) = self.nose {
                let twitching = if sniffing {
                    0.5 + 0.5 * ((time * 7.5).sin() as f32)
                } else {
                    twitch(self.seed, 0x40e, time, [1.0, 3.0], 0.15) as f32
                };
                Self::rotate(pose, nose, 5.0f32.to_radians() * twitching * k.max(if sniffing { 1.0 } else { 0.0 }));
            }
        }
        let air = air.clamp(0.0, 1.0);
        let sweep = (time * AIR_SWEEP_HZ * std::f64::consts::TAU).sin() as f32;
        let bob = (time * AIR_SWEEP_HZ * 2.0 * std::f64::consts::TAU).sin() as f32;
        let yaw = look.x * (1.0 - 0.5 * air) + AIR_SWEEP_RAD * sweep * air;
        let pitch = look.y * (1.0 - air) + (AIR_LIFT_RAD + 0.08 * bob) * air;
        Self::rotate(pose, (self.neck.0, self.neck.1), yaw * 0.4);
        Self::rotate(pose, (self.head.0, self.head.1), yaw * 0.6);
        Self::rotate(pose, (self.neck.0, self.neck.2), pitch * 0.4);
        Self::rotate(pose, (self.head.0, self.head.2), pitch * 0.6);
    }
}

pub(crate) fn look_point(sim: &sim::Sim, i: usize, scenting: bool, sniffing: bool) -> Option<([f64; 3], bool)> {
    let a = &sim.agents[i];
    let eye_z = a.body.z + a.body.t.height * 0.8;
    let reacting = a.mind.react.as_ref().and_then(|r| sim.agents.get(r.at as usize)).filter(|o| o.present && !o.sheltered);
    if let Some(o) = reacting {
        return Some(([o.body.p[0], o.body.p[1], o.body.z + o.body.t.height * 0.8], false));
    }
    let watcher = sim
        .agents
        .iter()
        .filter(|o| o.present && !o.sheltered && o.id != a.id && o.vitals.health > 0.0 && o.body.indoor == a.body.indoor)
        .filter(|o| o.mind.react.as_ref().is_some_and(|r| r.at == a.id) || super::wary_of(a, o).is_some())
        .map(|o| ((o.body.p[0] - a.body.p[0]).hypot(o.body.p[1] - a.body.p[1]), o))
        .min_by(|x, y| x.0.total_cmp(&y.0));
    if let Some((_, o)) = watcher {
        return Some(([o.body.p[0], o.body.p[1], o.body.z + o.body.t.height * 0.85], false));
    }
    if scenting && !sniffing {
        if let Some(&(_, p, z)) = super::smelled_food(sim, i, super::FOOD_SCENT_M).first() {
            return Some(([p[0], p[1], z + 0.1], false));
        }
    }
    let walker = sim
        .agents
        .iter()
        .filter(|o| o.present && !o.sheltered && o.body.t.person && o.body.speed > 0.3 && o.body.indoor == a.body.indoor)
        .map(|o| ((o.body.p[0] - a.body.p[0]).hypot(o.body.p[1] - a.body.p[1]), o))
        .filter(|(d, o)| *d <= LOOK_HEARD_M || (*d <= LOOK_PERSON_M && sim.solids.clear(a.body.p, eye_z, o.body.p, o.body.z + o.body.t.height * 0.85, a.body.indoor) > 0.0))
        .min_by(|x, y| x.0.total_cmp(&y.0));
    if let Some((_, o)) = walker {
        return Some(([o.body.p[0], o.body.p[1], o.body.z + o.body.t.height * 0.85], false));
    }
    let now = sim.now();
    let noise = sim
        .noises
        .iter()
        .rev()
        .take_while(|n| now - n.t <= LOOK_NOISE_S)
        .filter(|n| n.by != a.id && n.db >= LOOK_NOISE_DB && n.indoor == a.body.indoor)
        .map(|n| ((n.p[0] - a.body.p[0]).hypot(n.p[1] - a.body.p[1]), n))
        .filter(|(d, _)| *d <= LOOK_NOISE_M && *d > 0.5)
        .min_by(|x, y| x.0.total_cmp(&y.0));
    noise.map(|(_, n)| ([n.p[0], n.p[1], eye_z], now - n.t < 0.6))
}

const LOOK_NOISE_S: f64 = 2.0;
const LOOK_NOISE_DB: f64 = 50.0;
const LOOK_NOISE_M: f64 = 25.0;
const LOOK_PERSON_M: f64 = 45.0;
const LOOK_HEARD_M: f64 = 25.0;

#[cfg(test)]
mod tests {
    use super::*;

    fn spawn(kind: &str, at: [f64; 2], name: &str) -> sim::world::Spawn {
        sim::world::Spawn { kind: kind.into(), at, age: if kind == "person" { 35.0 } else { 2.0 }, name: name.into(), goal: None, gait: None }
    }

    #[test]
    fn look_target_prefers_a_watcher_then_a_walker_then_nothing() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let spec = sim::Spec {
            start: "2026-06-15 21:00:00".into(),
            seed: 4,
            bare: true,
            player: Some(spawn("striped_skunk", [0.0, 0.0], "you")),
            spawns: vec![spawn("person", [14.0, 0.0], "Walker"), spawn("person", [0.0, 8.0], "Watcher")],
            ..sim::Spec::default()
        };
        let mut s = sim::Sim::new(map::schema::Map::default(), map::game::GameLayer::default(), spec).expect("sim");
        let pi = s.player.expect("player");
        let pid = s.agents[pi].id;
        s.noises.clear();
        s.agents[0].body.speed = 1.2;
        s.agents[1].body.speed = 0.0;
        s.agents[1].mind.aware.insert(pid, 0.6);
        let p = look_point(&s, pi, false, false).expect("watcher").0;
        assert!((p[1] - 8.0).abs() < 1e-6, "the watcher wins over the walker: {p:?}");
        s.agents[1].mind.aware.clear();
        let p = look_point(&s, pi, false, false).expect("walker").0;
        assert!((p[0] - 14.0).abs() < 1e-6, "a moving person draws the eye: {p:?}");
        s.agents[0].body.speed = 0.0;
        assert!(look_point(&s, pi, false, false).is_none(), "nothing to look at leaves idle glances");
    }
}
