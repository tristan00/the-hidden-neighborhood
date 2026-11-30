use bevy::prelude::*;
use sim::map::Vec2 as MapVec2;
use sim::motion::{Driver, Mode, Place, TICK};

use super::anim::{LocoIntent, LocoState};
use super::chain::Spring;
use super::gait::{Surface, Vault};
use crate::geom::to_bevy;

const CUT_M: f32 = 2.5;
const CLEAR_RATE: f32 = 9.0;
const LEAP_RATE: f32 = 12.0;
const BUMP_RATE: f32 = 16.0;
const BUMP_MS: f32 = 0.3;
const YAW_LEAP: f32 = 6.5;
const YAW_MAX: f32 = 6.0;
const HOP_M: f32 = 0.015;
const RISE_MS2: f32 = 25.0;
const EASE_RATE: f32 = 12.0;

#[derive(Resource, Default)]
pub struct Behind {
    pub me: f32,
    pub rest: f32,
}

impl Behind {
    pub fn pass(&mut self, dt: f32, (mine, theirs): (u32, u32)) {
        let left = |now: f32, ticks: u32| (now - dt / TICK).max(0.0) + ticks as f32;
        (self.me, self.rest) = (left(self.me, mine), left(self.rest, theirs));
    }
}

#[derive(Component, Default)]
pub struct Track {
    raw: Option<Vec3>,
    raw_vel: Vec3,
    off: Vec3,
    off_vel: Vec3,
    stiff: f32,
    yaw: f32,
    off_yaw: f32,
    clear: [Spring; 2],
    vel: Vec3,
    rise: f32,
    hung: bool,
    turn: f32,
}

fn wrap(a: f32) -> f32 {
    (a + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI
}

impl Track {
    pub fn show(&mut self, tf: &mut Transform, raw: Vec3, yaw: f32, pace: f32, aloft: bool, hung: bool, dt: f32) {
        let dt = dt.max(1e-4);
        let step = self.raw.map_or(Vec3::INFINITY, |p| raw - p);
        self.raw = Some(raw);
        let turn = wrap(yaw - self.yaw);
        self.yaw = yaw;
        let flat = Vec3::new(1.0, 0.0, 1.0);
        if step.length() > CUT_M {
            (self.raw_vel, self.off, self.off_vel, self.off_yaw, self.vel, self.rise) = default();
        } else {
            let hop = step.y - self.rise * dt;
            if !aloft && hop.abs() > HOP_M {
                self.off.y -= hop;
                self.stiff = LEAP_RATE;
            }
            let most = if aloft { f32::MAX } else { RISE_MS2 * dt };
            self.rise += (step.y / dt - self.rise).clamp(-most, most);
            if step.xz().length() > 2.5 * pace * dt + 0.04 {
                self.off -= step;
                self.off_vel += self.raw_vel;
                self.raw_vel = Vec3::ZERO;
                self.stiff = LEAP_RATE;
            } else {
                let vel = step / dt * flat;
                if (self.raw_vel - vel).length() > BUMP_MS {
                    self.off_vel += self.raw_vel - vel;
                    self.stiff = BUMP_RATE;
                }
                self.raw_vel = vel;
            }
            if turn.abs() > YAW_LEAP * dt || std::mem::replace(&mut self.hung, hung) != hung {
                self.off_yaw = wrap(self.off_yaw - turn);
            }
            let (c, e) = (self.off_vel + self.off * self.stiff, (-self.stiff * dt).exp());
            let before = self.off;
            self.off = (self.off + c * dt) * e;
            self.off_vel = (self.off_vel - c * self.stiff * dt) * e;
            self.vel += ((self.off - before) / dt + self.raw_vel + Vec3::Y * step.y / dt - self.vel) * (1.0 - (-45.0 * dt).exp());
        }
        self.off_yaw -= (self.off_yaw * (1.0 - (-9.0 * dt).exp())).clamp(-YAW_MAX * dt, YAW_MAX * dt);
        tf.translation = raw + self.off;
        tf.rotation = Quat::from_rotation_y(yaw + self.off_yaw);
    }

    pub fn ease(&mut self, tf: &mut Transform, at: Vec3, facing: Quat, walk_ms: f32, dt: f32) -> LocoIntent {
        let k = 1.0 - (-EASE_RATE * dt).exp();
        let shown = tf.translation.lerp(at, k);
        let turned = tf.rotation.slerp(facing, 1.0 - (-9.0 * dt).exp());
        let far = tf.translation.distance(at) > CUT_M;
        self.show(tf, if far { at } else { shown }, turned.to_euler(EulerRot::YXZ).0, f32::MAX, false, false, dt);
        let vel = self.vel * Vec3::new(1.0, 0.0, 1.0);
        let gait = if vel.length() > 1.5 * walk_ms { sim::Gait::Run } else { sim::Gait::Walk };
        let (ahead, now) = (facing * Vec3::NEG_Z, tf.rotation * Vec3::NEG_Z);
        self.turn += (now.cross(ahead).y.atan2(now.dot(ahead)) - self.turn) * k;
        LocoIntent { state: LocoState::ground(gait, vel.length()), speed: vel.length(), vel, look: self.turn.clamp(-1.2, 1.2), ..default() }
    }

    pub fn follow(&mut self, d: &Driver, behind: f32, dt: f32, tf: &mut Transform) -> LocoIntent {
        let (a, b, k) = d.past(behind);
        let (p, q) = (a.body.pos, b.body.pos);
        let pace = b.speed.min(d.traits().run_ms + d.traits().run_up_ms).max(1.0);
        let leap = (q.x - p.x).hypot(q.y - p.y) > 2.5 * pace * TICK + 0.04;
        let k = if leap { 1.0 } else { k };
        let pos = MapVec2::new(p.x + (q.x - p.x) * k, p.y + (q.y - p.y) * k);
        let z = p.z + (q.z - p.z) * k;
        let now = if k < 0.5 { a } else { b };
        let mut li = LocoIntent { speed: (a.speed + (b.speed - a.speed) * k).min(pace), ..default() };
        let mut heading = a.body.heading + wrap(b.body.heading - a.body.heading) * k;
        let mut clear = MapVec2::default();
        let face = MapVec2::new(heading.cos(), heading.sin());
        let water = d.world.afloat(d.traits(), pos);
        li.water = water;
        li.state = match now.body.mode {
            Mode::Climbing { .. } => {
                let (look, surface) = climb_surface(d, pos).unwrap_or((face, Surface::Wall { dist: 0.2 }));
                li.surface = surface;
                heading = look.y.atan2(look.x);
                if let Some((off, dir)) = climb_clearance(d, pos, z) {
                    clear = off;
                    heading = dir.y.atan2(dir.x);
                }
                LocoState::Climb
            }
            Mode::Vault { from, to, t, wall, .. } => {
                let t = match (a.body.mode, b.body.mode) {
                    (Mode::Vault { t: s, .. }, Mode::Vault { .. }) => s + (t - s) * k,
                    _ => t,
                };
                let grab = if wall { climb_surface(d, from.xy()).map(|g| g.1) } else { None };
                li.surface = grab.unwrap_or(Surface::Ground);
                li.vault = Some(Vault { from: to_bevy(from.xy(), from.z), to: to_bevy(to.xy(), to.z), t, wall: grab.is_some() });
                if grab.is_some() { LocoState::Climb } else { LocoState::ground(now.gait, li.speed) }
            }
            Mode::Airborne { .. } => LocoState::Airborne,
            Mode::Recovering { left_s } => {
                li.progress = (left_s / sim::motion::judge::STRETCH_RECOVER_S).clamp(0.0, 1.0);
                LocoState::Recovering
            }
            Mode::Ground if now.squeezing => LocoState::Squeeze,
            Mode::Ground if water.is_some() => LocoState::Swim,
            Mode::Ground => {
                if now.place == Place::Fence {
                    let across = d.world.bands_at(pos).next().map_or(Vec3::ZERO, |hit| to_bevy(hit.seg.normal(), 0.0));
                    li.surface = Surface::Plank { half_width: sim::map::FENCE_TOP_HALF_WIDTH, across };
                }
                match now.windup {
                    Some((el, len)) => {
                        li.progress = (el / len.max(1e-3)).clamp(0.0, 1.0);
                        LocoState::Anticipate
                    }
                    None if now.place == Place::Fence && li.speed > 0.05 => LocoState::Balance,
                    None => LocoState::ground(now.gait, li.speed),
                }
            }
        };
        if now.wish.x.hypot(now.wish.y) > 0.05 && li.state != LocoState::Climb {
            li.look = wrap(now.wish.y.atan2(now.wish.x) - heading).clamp(-1.6, 1.6);
        }
        let clear = Vec3::new(self.clear[0].to(clear.x, CLEAR_RATE, dt), 0.0, self.clear[1].to(-clear.y, CLEAR_RATE, dt));
        let raw = to_bevy(pos, z + crate::indoor::stair_lift(d.world.map(), pos, z));
        self.show(tf, raw, heading - std::f32::consts::FRAC_PI_2, pace, !now.body.on_ground(), li.state == LocoState::Climb, dt);
        tf.translation += clear;
        li.vel = match now.body.mode {
            Mode::Airborne { vel, .. } => to_bevy(vel.xy(), vel.z),
            Mode::Climbing { .. } => Vec3::Y * self.vel.y,
            _ => self.vel * Vec3::new(1.0, 0.0, 1.0),
        };
        li
    }
}

pub fn climb_surface(d: &Driver, p: MapVec2) -> Option<(MapVec2, Surface)> {
    let r = sim::motion::body::CLIMB_REACH_M + 0.15;
    let mut best: Option<(f32, MapVec2, Surface)> = None;
    let mut offer = |c: MapVec2, radius: f32, pipe: bool, thick: f32| {
        let (dx, dy) = (c.x - p.x, c.y - p.y);
        let d = dx.hypot(dy);
        if d < 1e-4 {
            return;
        }
        let dist = (d - radius - thick).max(0.02);
        let s = if pipe { Surface::Pipe { dist, radius } } else { Surface::Wall { dist } };
        if best.as_ref().is_none_or(|b| dist < b.0) {
            best = Some((dist, MapVec2::new(dx / d, dy / d), s));
        }
    };
    for d in d.world.pipes_near(p, r) {
        offer(d.pos, d.diameter_cm * 0.005, true, 0.0);
    }
    for t in d.world.trees_near(p, r) {
        offer(t.pos, t.trunk_radius_m, true, 0.0);
    }
    for (_, q) in d.world.walls_near(p, r) {
        offer(q, 0.0, false, 0.0);
    }
    for (fi, q) in d.world.fences_near(p, r) {
        offer(q, 0.0, false, d.world.fence(fi).top_width_cm * 0.005);
    }
    best.map(|b| (b.1, b.2))
}

fn climb_clearance(d: &Driver, pos: MapVec2, feet: f32) -> Option<(MapVec2, MapVec2)> {
    let w = &d.world;
    if d.world.pipes_near(pos, 0.3).next().is_some() || d.world.trees_near(pos, 0.6).next().is_some() {
        return None;
    }
    let depth = (d.traits().length_m() * 0.16).max(0.04) + 0.02;
    let (bi, q) = w.walls_near(pos, 0.6).min_by(|a, b| ((a.1.x - pos.x).hypot(a.1.y - pos.y)).total_cmp(&(b.1.x - pos.x).hypot(b.1.y - pos.y)))?;
    let b = &w.map().buildings[bi as usize];
    if feet >= sim::map::roof_height(b, q) - 0.05 {
        return None;
    }
    let inside = sim::motion::world::point_in_polygon(pos, &b.footprint);
    let (dx, dy) = (q.x - pos.x, q.y - pos.y);
    let l = dx.hypot(dy);
    let n = if l > 1e-3 {
        if inside { MapVec2::new(dx / l, dy / l) } else { MapVec2::new(-dx / l, -dy / l) }
    } else {
        let fp = &b.footprint;
        let k = (0..fp.len()).min_by(|&i, &j| {
            let di = sim::map::dist_seg(q, fp[i], fp[(i + 1) % fp.len()]);
            let dj = sim::map::dist_seg(q, fp[j], fp[(j + 1) % fp.len()]);
            di.total_cmp(&dj)
        })?;
        let (a, c) = (fp[k], fp[(k + 1) % fp.len()]);
        let l = (c.x - a.x).hypot(c.y - a.y).max(1e-4);
        let s = if sim::map::signed_area(fp) > 0.0 { 1.0 } else { -1.0 };
        MapVec2::new((c.y - a.y) / l * s, -(c.x - a.x) / l * s)
    };
    let target = MapVec2::new(q.x + n.x * depth, q.y + n.y * depth);
    Some((MapVec2::new(target.x - pos.x, target.y - pos.y), MapVec2::new(-n.x, -n.y)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_of_no_length_leaves_a_shown_animal_finite() {
        let (mut track, mut tf) = (Track::default(), Transform::default());
        for dt in [0.016, 0.0, 0.016] {
            let li = track.ease(&mut tf, Vec3::X * 0.01, Quat::IDENTITY, 1.0, dt);
            assert!(li.vel.is_finite() && tf.is_finite() && track.rise.is_finite(), "{dt}: {}", li.vel);
        }
    }
}
