//! A figure's pose for a moment: the activity's or the mode's pose from the pose table (bone turns,
//! a lowering, rocking cycles), the gait over it (feet planted on the ground under them, arms
//! swinging against the legs, the body rising and falling), and what moves on its own (tail and
//! ears, breathing, a look around, an old person's stoop). The animator carries the stride's phase
//! and blends from one pose to the next over time; `pose_at` is the same without memory.

use crate::body::Figure;
use crate::defs::{motion, people, plans, poses, PoseDef};
use crate::gait::{self, frac, Stride};
use crate::math::{add, interp, len, sub, unit, Frame, Quat, V3};
use crate::mesh::{self, carry};
use crate::random::Rng;
use crate::skeleton::twin;
use crate::Motion;
use anyhow::{Context, Result};
use render_kit::Piece;
use std::f64::consts::PI;

/// modes whose pose replaces the activity's
const OWN_POSE: &[&str] = &["climb", "air", "swim"];

#[derive(Clone, Debug)]
pub struct Pose {
    /// each bone's turn from rest
    pub local: Vec<Quat>,
    /// the root bones' move in the figure's frame (m)
    pub shift: V3,
    /// where the figure stands and which way it faces
    pub body: Frame,
    /// the prop held (empty: none)
    pub prop: String,
    pub stride: Option<Stride>,
}

/// what the pose is made from at a moment
#[derive(Clone, Debug, Default)]
pub struct State {
    /// the share of the current stride (or the mode's own cycle)
    pub phase: f64,
    /// seconds
    pub clock: f64,
    /// shown speed (m/s)
    pub speed: f64,
    /// 0-1
    pub sneak: f64,
    /// pose keys and their weights
    pub mix: Vec<(String, f64)>,
}

/// the pose key a motion shows: the mode's own (climb, air, swim), else the activity's, else the
/// mode's (squeeze), else none
pub fn key(m: &Motion) -> String {
    let own = || motion().mode.get(&m.mode).map(|x| x.pose.clone()).unwrap_or_default();
    if OWN_POSE.contains(&m.mode.as_str()) {
        own()
    } else if !m.pose.is_empty() {
        m.pose.clone()
    } else {
        own()
    }
}

/// cycles a second of the stride or of the mode's own motion
fn rate(fig: &Figure, m: &Motion, speed: f64, sneak: f64) -> Result<f64> {
    if OWN_POSE.contains(&m.mode.as_str()) {
        let md = motion().mode.get(&m.mode).with_context(|| format!("no mode {} in defs/render/figures_motion.toml", m.mode))?;
        return Ok(speed / (md.stride * fig.leg_height));
    }
    Ok(gait::stride(fig, speed, sneak)?.map_or(0.0, |s| s.freq))
}

fn sneak_of(m: &Motion) -> f64 {
    if m.gait == "sneak" || m.mode == "squeeze" {
        1.0
    } else {
        0.0
    }
}

pub fn pose_at(fig: &Figure, m: &Motion, ground: &dyn Fn([f64; 2]) -> f64) -> Result<Pose> {
    let sneak = sneak_of(m);
    let st = State { phase: frac(m.time * rate(fig, m, m.speed, sneak)?), clock: m.time, speed: m.speed, sneak, mix: vec![(key(m), 1.0)] };
    compose(fig, m, &st, ground)
}

/// keeps the stride's phase, eases the shown speed and blends between poses
#[derive(Clone, Debug, Default)]
pub struct Animator {
    pub state: State,
    last: Option<f64>,
}

impl Animator {
    pub fn step(&mut self, fig: &Figure, m: &Motion, ground: &dyn Fn([f64; 2]) -> f64) -> Result<Pose> {
        let d = motion();
        let st = &mut self.state;
        let target = key(m);
        match self.last {
            None => {
                st.speed = m.speed;
                st.sneak = sneak_of(m);
                st.mix = vec![(target, 1.0)];
            }
            Some(t0) => {
                let dt = (m.time - t0).max(0.0);
                let k = 1.0 - (0.5f64).powf(dt / d.ease);
                st.speed += (m.speed - st.speed) * k;
                st.sneak += (sneak_of(m) - st.sneak) * k;
                st.phase = frac(st.phase + rate(fig, m, st.speed, st.sneak)? * dt);
                let step = dt / d.blend;
                for (k, w) in st.mix.iter_mut() {
                    *w = if *k == target { (*w + step).min(1.0) } else { (*w - step).max(0.0) };
                }
                st.mix.retain(|(k, w)| *w > 0.0 || *k == target);
                if !st.mix.iter().any(|(k, _)| *k == target) {
                    st.mix.push((target, step.min(1.0)));
                }
            }
        }
        st.clock = m.time;
        self.last = Some(m.time);
        compose(fig, m, &self.state, ground)
    }
}

/// add `w` times a pose's bone turns (degrees), mirrored onto `_r` twins when it says so
fn apply(fig: &Figure, e: &mut [V3], pd: &PoseDef, w: f64, clock: f64, phase: f64) {
    let sk = &fig.skeleton;
    for (bone, v) in &pd.bones {
        if let Some(i) = sk.index(bone) {
            for a in 0..3 {
                e[i][a] += w * v[a];
            }
        }
        if let (true, Some(j)) = (pd.sym, twin(bone).and_then(|n| sk.index(&n))) {
            e[j][0] -= w * v[0];
            e[j][1] += w * v[1];
            e[j][2] -= w * v[2];
        }
    }
    cycles(fig, e, &pd.cycle, w, clock, phase, 0.0);
}

fn cycles(fig: &Figure, e: &mut [V3], list: &[crate::defs::Cycle], w: f64, clock: f64, phase: f64, extra: f64) {
    for c in list {
        if let Some(i) = fig.skeleton.index(&c.bone) {
            let x = if c.rate > 0.0 { c.rate * clock } else { phase };
            e[i][c.axis] += w * c.amp * (2.0 * PI * (x + c.phase + extra)).sin();
        }
    }
}

pub fn compose(fig: &Figure, m: &Motion, st: &State, ground: &dyn Fn([f64; 2]) -> f64) -> Result<Pose> {
    let d = motion();
    let t = plans().template.get(&fig.template).context("figure template gone")?;
    let table = poses().pose.get(&fig.template);
    let sk = &fig.skeleton;
    let n = sk.bones.len();
    let frozen = fig.level.gait == "frozen";
    let mut e = vec![[0.0; 3]; n];
    let mut drop = 0.0;
    let mut ik: Option<Vec<String>> = None;
    for (k, w) in &st.mix {
        if let Some(pd) = table.and_then(|tb| tb.get(k)) {
            apply(fig, &mut e, pd, *w, if frozen { 0.0 } else { st.clock }, st.phase);
            drop += w * pd.drop;
            if *w >= 0.5 {
                ik = pd.ik.clone();
            }
        }
    }
    let ground_mode = !OWN_POSE.contains(&m.mode.as_str());
    let stride = if ground_mode && !frozen { gait::stride(fig, st.speed, st.sneak)? } else { None };
    let h = fig.leg_height;
    let mut shift = [0.0; 3];
    drop += d.sneak.drop * st.sneak;
    let seed_phase = Rng::new(fig.seed, "idle").unit();
    if !frozen {
        if let Some(s) = &stride {
            let g = gait::gait_def(&s.gait)?;
            if let Some(pd) = table.and_then(|tb| tb.get(&g.pose)) {
                apply(fig, &mut e, pd, 1.0, st.clock, st.phase);
            }
            shift[2] -= d.stride_drop * h + 0.5 * d.bob * h * (2.0 * PI * 2.0 * st.phase).cos();
            for sw in &t.swing {
                if let Some(i) = sk.index(&sw.bone) {
                    e[i][sw.axis] += sw.amp * (s.length / h) * (2.0 * PI * frac(st.phase + gait::offset(g, &sw.leg))).cos();
                }
            }
        }
        cycles(fig, &mut e, &t.idle, 1.0, st.clock, st.phase, seed_phase);
        let breaths = d.breath.k * fig.mass.max(f64::EPSILON).powf(d.breath.e) / map::units::MIN_PER_HOUR;
        for b in &t.breathe {
            if let Some(i) = sk.index(&b.bone) {
                e[i][1] += b.share * d.breath.amp * (2.0 * PI * breaths * st.clock).sin();
            }
        }
        let first = fig.gaits.first().map(|g| gait::gait_def(g)).transpose()?.map_or(1.0, |g| g.froude);
        let calm = (1.0 - gait::froude(st.speed, h.max(f64::EPSILON)) / first).max(0.0);
        let gaze = calm * d.look.amp * (2.0 * PI * (st.clock / d.look.period + seed_phase)).sin();
        for l in &t.look {
            if let Some(i) = sk.index(&l.bone) {
                e[i][2] += l.share * gaze;
            }
        }
    }
    let prop = if !m.prop.is_empty() { m.prop.clone() } else { fig.carry.clone() };
    if let Some(pd) = poses().prop.get(&prop) {
        let posed = |bone: &str| st.mix.iter().filter(|(_, w)| *w > 0.0).filter_map(|(k, _)| table.and_then(|tb| tb.get(k))).any(|p| p.bones.contains_key(bone) || (p.sym && twin(bone).is_some_and(|b| p.bones.contains_key(&b))));
        for (bone, v) in &pd.hold {
            if let (Some(i), false) = (sk.index(bone), posed(bone)) {
                e[i] = *v;
            }
        }
    }
    if !t.stoop.is_empty() {
        let k = &people().kyphosis;
        let extra = interp(k, fig.age) - k.first().map_or(0.0, |r| r[1]);
        for s in &t.stoop {
            if let Some(i) = sk.index(&s.bone) {
                e[i][1] += s.share * extra;
            }
        }
    }
    let mut local: Vec<Quat> = e.iter().map(|v| Quat::euler([v[0].to_radians(), v[1].to_radians(), v[2].to_radians()])).collect();
    let yaw = Quat::euler([0.0, 0.0, m.yaw]);
    let planar = fig.level.gait != "full";
    let base_z = m.position[2];
    let ground_at = |p: [f64; 2]| if planar { base_z } else { ground(p) };
    // on a slope a body with front and hind legs leans with the ground under them
    let mut rot = yaw;
    let (front, hind) = fig.legs.iter().fold((f64::MIN, f64::MAX), |(f, b), l| (f.max(sk.bones[l.upper].head[0]), b.min(sk.bones[l.upper].head[0])));
    if ground_mode && front > hind {
        let at = |x: f64| {
            let p = yaw.rotate([x, 0.0, 0.0]);
            ground_at([m.position[0] + p[0], m.position[1] + p[1]])
        };
        rot = yaw.mul(Quat::euler([0.0, (at(hind) - at(front)).atan2(front - hind), 0.0]));
    }
    let body = Frame { at: m.position, rot };
    shift[2] -= drop * sk.bones.first().map_or(0.0, |b| b.head[2]);
    if ground_mode && !frozen {
        let world = sk.world(&local, shift, &body);
        let g = stride.as_ref().map(|s| gait::gait_def(&s.gait)).transpose()?;
        let straight = d.straight.to_radians();
        let level = Frame { at: m.position, rot: yaw };
        for leg in &fig.legs {
            if ik.as_ref().is_some_and(|keys| !keys.contains(&leg.key)) {
                continue;
            }
            let (bu, bl, bf) = (&sk.bones[leg.upper], &sk.bones[leg.lower], &sk.bones[leg.foot]);
            let toe = add(bf.head, bf.tail);
            let (dx, lift) = match (&stride, g) {
                (Some(s), Some(g)) => gait::foot(frac(st.phase + gait::offset(g, &leg.key)), s.duty, s.length, g.lift.unwrap_or(d.lift) * h),
                _ => (0.0, 0.0),
            };
            // the foot flat, its heel under the ankle, its middle passing under the ankle's rest
            // place at mid-stance; ahead of the hip it pivots on the heel (toe up), behind on the
            // toe (heel up), when the leg cannot reach it flat
            let heel = [bf.head[0], bf.head[1], toe[2]];
            let mut target = level.apply([toe[0] - 0.5 * (toe[0] - heel[0]) + dx, toe[1], toe[2]]);
            target[2] = ground_at([target[0], target[1]]) + toe[2] + lift;
            let (pivot, pivot_rest) = if dx > 0.0 { (sub(target, rot.rotate(sub(toe, heel))), heel) } else { (target, toe) };
            let hip = world[leg.upper].at;
            let (du, dl) = (sub(bl.head, bu.head), sub(bf.head, bl.head));
            let longest = gait::longest(len(du), len(dl), straight);
            let flat = add(pivot, rot.rotate(sub(bf.head, pivot_rest)));
            let ankle = gait::roll(hip, pivot, flat, longest);
            let lateral = rot.rotate([0.0, 1.0, 0.0]);
            let (knee, end) = gait::reach(hip, ankle, len(du), len(dl), lateral, leg.bend, straight);
            let wu = Quat::between(rot.rotate(unit(du)), sub(knee, hip)).mul(rot);
            let parent = bu.parent.map_or(body.rot, |p| world[p].rot);
            local[leg.upper] = parent.conj().mul(wu);
            let wl = Quat::between(rot.rotate(unit(dl)), sub(end, knee)).mul(rot);
            local[leg.lower] = wu.conj().mul(wl);
            let wf = Quat::between(rot.rotate(sub(pivot_rest, bf.head)), sub(pivot, end)).mul(rot);
            local[leg.foot] = wl.conj().mul(wf);
        }
    }
    Ok(Pose { local, shift, body, prop, stride })
}

impl Figure {
    /// each bone's placement in the world
    pub fn world(&self, pose: &Pose) -> Vec<Frame> {
        self.skeleton.world(&pose.local, pose.shift, &pose.body)
    }

    /// the skinning matrices (column-major), one per bone, for skinning on the GPU against the
    /// rest mesh in `pieces`
    pub fn bone_matrices(&self, pose: &Pose) -> Vec<[[f32; 4]; 4]> {
        self.skeleton.skinning(&self.world(pose)).iter().map(Frame::matrix).collect()
    }

    /// the skinning matrix of the held prop (the rest mesh `prop` gives): the hand's, or for an
    /// upright prop the body's turn carried to the hand; None with no prop
    pub fn prop_frame(&self, pose: &Pose) -> Result<Option<Frame>> {
        let Some(d) = poses().prop.get(&pose.prop) else { return Ok(None) };
        let bone = self.skeleton.index(&d.bone).with_context(|| format!("prop {} is held by {}, which a {} does not have", pose.prop, d.bone, self.kind))?;
        let world = self.world(pose);
        let skin = self.skeleton.skinning(&world);
        if !d.upright {
            return Ok(Some(skin[bone]));
        }
        let rot = pose.body.rot;
        Ok(Some(Frame { at: sub(world[bone].at, rot.rotate(self.skeleton.bones[bone].head)), rot }))
    }

    /// the posed figure and its prop, skinned on the CPU, as pieces in the world
    pub fn draw(&self, pose: &Pose) -> Result<Vec<Piece>> {
        let mut frames = self.skeleton.skinning(&self.world(pose));
        let mut out = mesh::skin(&self.pieces, &frames);
        if let Some(f) = self.prop_frame(pose)? {
            let prop = self.prop(&pose.prop)?;
            for p in &prop {
                for j in p.joints.iter().flatten() {
                    frames[*j as usize] = f;
                }
            }
            out.extend(mesh::skin(&prop, &frames));
        }
        Ok(out)
    }

    /// where a rest point of the figure is carried by a pose, weighted to one bone
    pub fn carried(&self, pose: &Pose, bone: usize, p: V3) -> V3 {
        let frames = self.skeleton.skinning(&self.world(pose));
        carry(&frames, p, [bone as u16, 0, 0, 0], [1.0, 0.0, 0.0, 0.0])
    }
}
