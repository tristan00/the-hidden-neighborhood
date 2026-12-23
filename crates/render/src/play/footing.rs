use crate::assets::LoadedSkinnedModel;
use bevy::prelude::*;

struct Leg {
    upper: usize,
    lower: usize,
    foot: usize,
    ankle_height: f32,
    lock: Option<Vec3>,
}

#[derive(Default)]
pub(crate) struct Footing {
    legs: Vec<Leg>,
    torso: Option<(usize, usize)>,
    hand: Option<usize>,
    joints: Vec<Transform>,
}

impl Footing {
    pub fn new(model: &LoadedSkinnedModel) -> Self {
        let mut legs = Vec::new();
        for (foot, j) in model.joints.iter().enumerate() {
            if !j.name.contains("foot_") && !j.name.contains("paw_") {
                continue;
            }
            let Some(lower) = j.parent else { continue };
            let Some(upper) = model.joints[lower].parent else { continue };
            let ankle_height = j.inverse_bind.inverse().w_axis.y;
            legs.push(Leg { upper, lower, foot, ankle_height, lock: None });
        }
        let joint = |name: &str| model.joints.iter().position(|j| j.name == name);
        let torso = joint("spine").zip(joint("neck")).filter(|_| legs.len() == 2);
        Self { legs, torso, hand: joint("hand_r"), joints: Vec::new() }
    }

    pub fn release(&mut self) {
        for leg in &mut self.legs {
            leg.lock = None;
        }
    }

    pub fn fit(
        &mut self,
        model: &LoadedSkinnedModel,
        pose: &mut [Transform],
        root: Transform,
        clip: &str,
        ground: impl Fn([f64; 2]) -> f64,
    ) {
        let standing = matches!(clip, "idle" | "chat" | "greet" | "look" | "phone" | "water" | "rake");
        let standing = standing || (self.legs.len() == 4 && matches!(clip, "sniff" | "dig" | "eat" | "drink" | "warn"));
        if (!standing && !matches!(clip, "walk" | "run" | "crouch")) || self.legs.is_empty() {
            self.release();
            return;
        }
        let scale = root.scale.x;
        let height = |v: Vec3| ground([v.x as f64, -v.z as f64]) as f32;
        let base = height(root.translation);
        if (base - root.translation.y).abs() > (0.07 * scale).max(0.03) {
            self.release();
            return;
        }
        let incline = if self.torso.is_some() && !standing {
            let span = scale * 0.45;
            let offset = root.rotation * Vec3::X * span;
            let slope = (height(root.translation + offset) - height(root.translation - offset)) / (span * 2.0);
            (slope.atan() * 0.54).clamp(-0.065, 0.20)
        } else {
            0.0
        };
        self.joints.clear();
        for (i, j) in model.joints.iter().enumerate() {
            let parent = j.parent.map_or(root, |p| self.joints[p]);
            if let Some((spine, neck)) = self.torso {
                if incline != 0.0 && (i == spine || i == neck) {
                    let angle = if i == spine { -incline } else { incline * 0.70 };
                    let bend = Quat::from_axis_angle(root.rotation * Vec3::Z, angle);
                    pose[i].rotation = (parent.rotation.inverse() * bend * parent.rotation * pose[i].rotation).normalize();
                }
            }
            self.joints.push(parent.mul_transform(pose[i]));
        }
        let mut targets = [(Vec3::ZERO, Quat::IDENTITY); 4];
        let mut drop = 0.0_f32;
        for (leg, target) in self.legs.iter_mut().zip(&mut targets) {
            let a = self.joints[leg.upper].translation;
            let b = self.joints[leg.lower].translation;
            let c = self.joints[leg.foot].translation;
            let reach = a.distance(b) + b.distance(c);
            let ankle = (root.rotation.inverse() * (c - root.translation)).y;
            let lift = ankle - leg.ankle_height * scale;
            let mut dst = c;
            let contact = (1.0 - (lift / reach.max(1e-5) - 0.05) / 0.08).clamp(0.0, 1.0);
            if contact > 0.0 && !standing {
                let anchor = leg.lock.get_or_insert(c);
                let drift = (*anchor - c).with_y(0.0);
                let correction = drift.clamp_length_max(reach * 0.14);
                dst += correction * contact * contact * (3.0 - 2.0 * contact);
                *anchor = c + correction;
            } else {
                leg.lock = None;
            }
            let up_y = (root.rotation * Vec3::Y).y.max(0.5);
            let plane = c.y - root.translation.y - ankle / up_y;
            let residual = (height(dst) - base - plane).clamp(-reach * 0.34, reach * 0.34);
            dst.y = c.y + residual;
            let radius = (reach * 0.15).clamp(0.01, 0.13);
            let slope = |axis: Vec3| {
                ((height(dst + axis * radius) - height(dst - axis * radius)) / (2.0 * radius)).clamp(-0.5, 0.5)
            };
            let normal = Vec3::new(-slope(Vec3::X), 1.0, -slope(Vec3::Z)).normalize();
            let align = Quat::IDENTITY.slerp(Quat::from_rotation_arc(root.rotation * Vec3::Y, normal), contact);
            let horizontal = (dst - a).with_y(0.0).length_squared();
            let extension = (reach * reach - horizontal).max(0.0).sqrt();
            drop = drop.max((a.y - dst.y - extension).clamp(0.0, reach * 0.14));
            *target = (dst, align);
        }
        if let ("rake", Some((spine, _)), Some(hand)) = (clip, self.torso, self.hand) {
            let pivot = self.joints[spine].translation;
            let tips = [-0.175, 0.175].map(|z| {
                let p = super::held::HandProp::Rake.grip() + Vec3::new(-1.044, 0.074, z);
                self.joints[hand].transform_point(model.joints[hand].inverse_bind.transform_point3(p))
            });
            let mut bend = Quat::IDENTITY;
            for _ in 0..5 {
                let offsets = tips.map(|tip| bend * (tip - pivot));
                let error = |i: usize| {
                    let q = pivot + offsets[i];
                    height(q) - base + drop + tips[i].y - q.y
                };
                let a = root.rotation.inverse() * offsets[0];
                let b = root.rotation.inverse() * offsets[1];
                let det = a.x * b.z - a.z * b.x;
                if det.abs() < 0.02 * scale * scale {
                    break;
                }
                let (e, f) = (error(0), error(1));
                let pitch = ((e * b.z - f * a.z) / det).clamp(-0.09, 0.09);
                let roll = ((e * b.x - f * a.x) / det).clamp(-0.07, 0.07);
                let delta = root.rotation * Quat::from_rotation_z(pitch) * Quat::from_rotation_x(roll) * root.rotation.inverse();
                bend = (delta * bend).normalize();
                if bend.angle_between(Quat::IDENTITY) > 0.26 {
                    bend = Quat::IDENTITY.rotate_towards(bend, 0.26);
                    break;
                }
            }
            let parent = model.joints[spine].parent.map_or(root.rotation, |p| self.joints[p].rotation);
            pose[spine].rotation = (parent.inverse() * bend * self.joints[spine].rotation).normalize();
        }
        if let Some(root_joint) = pose.first_mut() {
            root_joint.translation -= root.rotation.inverse() * Vec3::Y * (drop / scale);
        }
        for (leg, (goal, align)) in self.legs.iter().zip(targets) {
            let hip = self.joints[leg.upper];
            let knee = self.joints[leg.lower];
            let ankle = self.joints[leg.foot];
            let a = hip.translation - Vec3::Y * drop;
            let b = knee.translation - Vec3::Y * drop;
            let c = ankle.translation - Vec3::Y * drop;
            if c.distance_squared(goal) < 1e-12 && align.w.abs() > 0.999999 {
                continue;
            }
            let Some((first, second)) = solve(a, b, c, goal) else { continue };
            let parent = model.joints[leg.upper].parent.map_or(root.rotation, |p| self.joints[p].rotation);
            let upper = first * hip.rotation;
            let lower = second * knee.rotation;
            pose[leg.upper].rotation = (parent.inverse() * upper).normalize();
            pose[leg.lower].rotation = (upper.inverse() * lower).normalize();
            pose[leg.foot].rotation = (lower.inverse() * align * ankle.rotation).normalize();
        }
    }
}

pub(crate) fn solve(a: Vec3, b: Vec3, c: Vec3, goal: Vec3) -> Option<(Quat, Quat)> {
    let u = b - a;
    let v = c - b;
    let (l1, l2) = (u.length(), v.length());
    if l1.min(l2) < 1e-5 {
        return None;
    }
    let axis = (goal - a).try_normalize()?;
    let d = a.distance(goal).clamp((l1 - l2).abs() + 1e-6, l1 + l2 - 1e-6);
    let along = (l1 * l1 - l2 * l2 + d * d) / (2.0 * d);
    let side = (l1 * l1 - along * along).max(0.0).sqrt();
    let old = (c - a).try_normalize()?;
    let pole = Quat::from_rotation_arc(old, axis) * (u - old * u.dot(old));
    let bend = pole.normalize_or(axis.any_orthonormal_vector());
    let upper = axis * along + bend * side;
    let lower = axis * d - upper;
    Some((
        Quat::from_rotation_arc(u / l1, upper.try_normalize()?),
        Quat::from_rotation_arc(v / l2, lower.try_normalize()?),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leg_lengths_and_bend_direction_survive_slopes_and_overextension() {
        for sign in [-1.0, 1.0] {
            let a = Vec3::new(0.0, 0.84, 0.0);
            let b = Vec3::new(sign * 0.18, 0.46, 0.0);
            let c = Vec3::new(0.0, 0.08, 0.0);
            for goal in [Vec3::new(0.1, 0.22, 0.05), Vec3::new(-0.20, 0.14, -0.08), Vec3::new(0.0, -0.7, 0.0)] {
                let (upper, lower) = solve(a, b, c, goal).unwrap();
                let knee = a + upper * (b - a);
                let foot = knee + lower * (c - b);
                assert!((a.distance(knee) - a.distance(b)).abs() < 1e-5);
                assert!((foot.distance(knee) - c.distance(b)).abs() < 1e-5);
                assert!((knee.x - foot.x * 0.5) * sign > 0.0);
                if goal.y >= 0.0 {
                    assert!(foot.distance(goal) < 1e-5);
                } else {
                    assert!(foot.y > goal.y && foot.y < 0.01);
                }
            }
        }
    }
}
