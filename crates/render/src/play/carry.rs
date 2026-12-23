use super::held::HandProp;
use crate::assets::LoadedSkinnedModel;
use bevy::prelude::*;

pub(crate) struct Carry {
    upper: usize,
    elbow: usize,
    hand: usize,
    grip: usize,
    finger: usize,
    planted: Option<Vec3>,
    stride: f32,
}

impl Carry {
    pub fn new(model: &LoadedSkinnedModel, stride: f64) -> Option<Self> {
        let joint = |name| model.joints.iter().position(|j| j.name == name);
        Some(Self {
            upper: joint("upperarm_r")?,
            elbow: joint("forearm_r")?,
            hand: joint("hand_r")?,
            grip: joint("grip_r")?,
            finger: joint("finger_r")?,
            planted: None,
            stride: stride as f32,
        })
    }

    pub fn release(&mut self) {
        self.planted = None;
    }

    #[allow(clippy::too_many_arguments)]
    pub fn fit(
        &mut self,
        model: &LoadedSkinnedModel,
        pose: &mut [Transform],
        root: Transform,
        item: Option<HandProp>,
        clip: usize,
        time: f32,
        ground: impl Fn([f64; 2]) -> f64,
    ) {
        let Some(item @ (HandProp::Cane | HandProp::Tote)) = item else {
            self.release();
            return;
        };
        let anim = &model.clips[clip];
        let phase = (time / anim.duration.max(0.001)).rem_euclid(1.);
        let moving = model.clip("walk") == Some(clip) || model.clip("run") == Some(clip);
        let cycle = phase * std::f32::consts::TAU;
        let mut chest = Transform::IDENTITY;
        let mut node = model.joints[self.upper].parent;
        while let Some(i) = node {
            chest = pose[i].mul_transform(chest);
            node = model.joints[i].parent;
        }
        let shoulder = chest.transform_point(pose[self.upper].translation);
        let (point, palm) = if item == HandProp::Cane {
            let swing = ((phase - 0.56) / 0.44).clamp(0., 1.);
            let recover = swing * swing * (3. - 2. * swing);
            let x = if moving {
                0.43 + self.stride * anim.duration * (recover - phase)
            } else {
                0.19
            };
            let z = 0.326;
            let mut tip = root.transform_point(Vec3::new(x, 0., z));
            if moving && swing == 0. {
                let fixed = *self.planted.get_or_insert(tip);
                let drift = (fixed - tip).with_y(0.);
                tip += drift.clamp_length_max(root.scale.x * 0.085);
                self.planted = Some(tip);
            } else {
                self.release();
            }
            let h = ground([tip.x as f64, -tip.z as f64]) as f32;
            let rise = (h - root.translation.y).clamp(-0.18 * root.scale.x, 0.18 * root.scale.x);
            let lift = if moving {
                0.092 * (swing * std::f32::consts::PI).sin().powi(2)
            } else {
                0.0
            };
            tip.y = root.translation.y + rise + lift * root.scale.x;
            let tip = root.rotation.inverse() * (tip - root.translation) / root.scale.x;
            let palm_x = if moving {
                0.161 + 0.133 * (cycle - 0.18).cos()
            } else {
                0.146
            };
            let lateral = Vec3::new(tip.x - palm_x, 0., tip.z - 0.296).clamp_length_max(0.38);
            let down = lateral - Vec3::Y * (0.84_f32.powi(2) - lateral.length_squared()).sqrt();
            let axis = Quat::from_rotation_arc(Vec3::NEG_Y, down.normalize());
            (
                tip - down,
                axis * Quat::from_rotation_z(HandProp::CANE_ANGLE),
            )
        } else {
            self.release();
            let swing = if moving {
                (cycle - 0.5).cos()
            } else {
                0.07 * cycle.sin()
            };
            let angle = if moving {
                0.19 * (cycle - 1.05).cos()
            } else {
                0.012 * cycle.sin()
            };
            let hand = Vec3::new(
                0.078 + 0.128 * swing,
                shoulder.y - 0.593 + 0.025 * swing * swing,
                0.337 + 0.011 * cycle.sin(),
            );
            (
                hand,
                Quat::from_rotation_z(angle) * Quat::from_rotation_x(-0.04),
            )
        };
        let hand_bind = model.joints[self.hand].inverse_bind.inverse();
        let wrist = point - palm * (item.grip() - hand_bind.w_axis.truncate());
        let elbow_bind = model.joints[self.elbow]
            .inverse_bind
            .inverse()
            .w_axis
            .truncate();
        let upper_bind = model.joints[self.upper]
            .inverse_bind
            .inverse()
            .w_axis
            .truncate();
        let first = elbow_bind - upper_bind;
        let second = hand_bind.w_axis.truncate() - elbow_bind;
        let (l, m) = (first.length(), second.length());
        let axis = (wrist - shoulder).normalize_or(Vec3::NEG_Y);
        let d = (wrist - shoulder)
            .length()
            .clamp((l - m).abs() + 0.0001, l + m - 0.0001);
        let along = (l * l + d * d - m * m) / (2. * d);
        let pole = Vec3::new(-1., -0.25, 0.43);
        let bend = (pole - axis * pole.dot(axis)).normalize_or(Vec3::Z);
        let upper = axis * along + bend * (l * l - along * along).max(0.).sqrt();
        let lower = axis * d - upper;
        let orient = |i: usize, from: Vec3, to: Vec3| {
            let bind = model.joints[i]
                .inverse_bind
                .inverse()
                .to_scale_rotation_translation()
                .1;
            Quat::from_rotation_arc(from.normalize(), to.normalize()) * bind
        };
        let u = orient(self.upper, first, upper);
        let f = orient(self.elbow, second, lower);
        pose[self.upper].rotation = (chest.rotation.inverse() * u).normalize();
        pose[self.elbow].rotation = (u.inverse() * f).normalize();
        pose[self.hand].rotation =
            (f.inverse() * palm * hand_bind.to_scale_rotation_translation().1).normalize();
        for (id, angle) in [(self.grip, 0.38), (self.finger, 1.20)] {
            pose[id].rotation = model.joints[id].rest.rotation * Quat::from_rotation_x(angle);
        }
    }
}
