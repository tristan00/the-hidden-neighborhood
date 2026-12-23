use crate::assets::{LoadedModel, LoadedSkinnedModel};
use bevy::prelude::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum HandProp {
    Phone,
    WateringCan,
    Rake,
    Apple,
    Tote,
    Cane,
}

impl HandProp {
    pub(super) const CANE_ANGLE: f32 = 0.38;

    pub(crate) fn select(clip: &str, pose: &str, prop: &str, person: bool) -> Option<Self> {
        Self::action(clip, pose, person).or_else(|| match (person, clip, prop) {
            (true, "idle" | "walk" | "look" | "run", "tote") => Some(Self::Tote),
            (true, "idle" | "walk" | "look", "cane") => Some(Self::Cane),
            _ => None,
        })
    }

    pub(crate) fn action(clip: &str, pose: &str, person: bool) -> Option<Self> {
        if !person || clip != pose {
            return None;
        }
        match clip {
            "phone" => Some(Self::Phone),
            "water" => Some(Self::WateringCan),
            "rake" => Some(Self::Rake),
            "eat" => Some(Self::Apple),
            _ => None,
        }
    }

    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::Phone => "props/handset",
            Self::WateringCan => "props/watering_can",
            Self::Rake => "props/garden_rake",
            Self::Apple => "props/apple",
            Self::Tote => "props/canvas_tote",
            Self::Cane => "props/walking_cane",
        }
    }

    pub(super) fn grip(self) -> Vec3 {
        match self {
            Self::Apple => Vec3::new(0.043, 0.711, 0.186),
            Self::Phone => Vec3::new(0.043, 0.721, 0.207),
            _ => Vec3::new(0.042, 0.725, 0.205),
        }
    }

    pub(crate) fn attach(
        self,
        commands: &mut Commands,
        model: &LoadedSkinnedModel,
        joints: &[Entity],
        prop: &LoadedModel,
    ) -> Option<Held> {
        let i = model.joints.iter().position(|j| j.name == "hand_r")?;
        let local = model.joints[i].inverse_bind * Mat4::from_translation(self.grip());
        let local = if self == Self::Cane {
            local * Mat4::from_rotation_z(-Self::CANE_ANGLE)
        } else {
            local
        };
        let id = commands
            .spawn((
                ChildOf(*joints.get(i)?),
                Transform::from_matrix(local),
                Visibility::default(),
            ))
            .id();
        let mut spray = None;
        for part in &prop.parts {
            if self == Self::WateringCan && part.mat_name == "spray" {
                let Some(mut stream) = Stream::new(model, i, local) else {
                    continue;
                };
                for _ in 0..72 {
                    stream.drops.push(
                        commands
                            .spawn((
                                ChildOf(id),
                                Mesh3d(part.mesh.clone()),
                                MeshMaterial3d(part.mat.clone()),
                                Transform::from_scale(Vec3::splat(0.0001)),
                                bevy::light::NotShadowCaster,
                            ))
                            .id(),
                    );
                }
                spray = Some(stream);
            } else {
                commands.spawn((
                    ChildOf(id),
                    Mesh3d(part.mesh.clone()),
                    MeshMaterial3d(part.mat.clone()),
                    Transform::IDENTITY,
                ));
            }
        }
        Some(Held {
            item: self,
            root: id,
            spray,
        })
    }
}

pub(crate) struct Held {
    pub item: HandProp,
    pub root: Entity,
    spray: Option<Stream>,
}

impl Held {
    pub fn advance(&self, time: f32, transforms: &mut Query<&mut Transform>) {
        let Some(stream) = &self.spray else { return };
        let inverse = stream.sample(time).inverse();
        for (i, &id) in stream.drops.iter().enumerate() {
            if let Ok(mut transform) = transforms.get_mut(id) {
                *transform = stream.drop_at(i, time, inverse);
            }
        }
    }
}

struct Stream {
    drops: Vec<Entity>,
    samples: Vec<Mat4>,
    duration: f32,
}

impl Stream {
    fn new(model: &LoadedSkinnedModel, hand: usize, grip: Mat4) -> Option<Self> {
        let clip = model.clip("water")?;
        let duration = model.clips[clip].duration;
        let n = (duration * 30.0).round().max(2.0) as usize;
        let mut pose = Vec::new();
        let samples = (0..n)
            .map(|frame| {
                model.sample_pose(clip, duration * frame as f32 / n as f32, &mut pose);
                let mut parent = Some(hand);
                let mut transform = grip;
                while let Some(i) = parent {
                    transform = pose[i].to_matrix() * transform;
                    parent = model.joints[i].parent;
                }
                transform
            })
            .collect();
        Some(Self {
            drops: vec![],
            samples,
            duration,
        })
    }

    fn sample(&self, time: f32) -> Mat4 {
        let n = self.samples.len();
        let pos = time.rem_euclid(self.duration) / self.duration * n as f32;
        let i = pos as usize % n;
        let a = self.samples[i];
        let b = self.samples[(i + 1) % n];
        a + (b - a) * pos.fract()
    }

    fn drop_at(&self, i: usize, time: f32, inverse: Mat4) -> Transform {
        let age = (time + (i as f32 * 0.618034).fract() * 0.48).rem_euclid(0.48);
        let release = self.sample(time - age);
        let outward = release.transform_vector3(Vec3::new(0.8, 0.6, 0.0));
        let flow = (-outward.y * 4.0).clamp(0.0, 1.0);
        let angle = i as f32 * 1.71828;
        let radial = Vec3::new(-0.6 * angle.cos(), 0.8 * angle.cos(), angle.sin());
        let nozzle = Vec3::new(0.392, -0.062, 0.0) + radial * 0.024;
        let origin = release.transform_point3(nozzle);
        let motion = (self.sample(time - age + 0.01).transform_point3(nozzle) - origin) * 100.0;
        let velocity =
            motion + outward * (0.44 + 0.49 * flow) + release.transform_vector3(radial) * 0.14;
        let point = origin + velocity * age - Vec3::Y * (4.905 * age * age);
        let tangent = inverse.transform_vector3(velocity - Vec3::Y * (9.81 * age));
        let size = (flow * (point.y * 35.0).clamp(0.0, 1.0)).max(0.0001);
        Transform {
            translation: inverse.transform_point3(point),
            rotation: Quat::from_rotation_arc(Vec3::Y, tangent.normalize_or(Vec3::NEG_Y)),
            scale: Vec3::new(1.0, 0.65 + tangent.length() * 0.29, 1.0) * size,
        }
    }
}

#[cfg(test)]
pub(super) fn check_grips(model: &LoadedSkinnedModel) {
    let joint = |name| model.joints.iter().position(|j| j.name == name).unwrap();
    let right = joint("hand_r");
    let left = joint("hand_l");
    let mut pose = Vec::new();
    let mut lift = 0.0_f32;
    let rake = model.clip("rake").unwrap();
    let grip = HandProp::Rake.grip();
    for i in 0..120 {
        model.sample_pose(
            rake,
            model.clips[rake].duration * i as f32 / 120.0,
            &mut pose,
        );
        let world = |index: usize, point| {
            let mut p = model.joints[index].inverse_bind.transform_point3(point);
            let mut node = Some(index);
            while let Some(id) = node {
                p = pose[id].transform_point(p);
                node = model.joints[id].parent;
            }
            p
        };
        let upper = world(left, grip * Vec3::new(1., 1., -1.));
        assert!(upper.distance(world(right, grip + Vec3::X * 0.328)) < 0.002);
        for z in [-0.175, 0.175] {
            let tip = world(right, grip + Vec3::new(-1.044, 0.074, z));
            assert!(tip.y > -0.002 && tip.y < 0.13);
            if i < 60 {
                assert!(tip.y < 0.012);
            }
            lift = lift.max(tip.y);
        }
    }
    for slope in [-0.12_f32, 0.12] {
        let mut footing = super::footing::Footing::new(model);
        for frame in 0..30 {
            model.sample_pose(
                rake,
                model.clips[rake].duration * frame as f32 / 60.0,
                &mut pose,
            );
            let ground = |p: [f64; 2]| p[0] * slope as f64 - p[1] * 0.06;
            footing.fit(model, &mut pose, Transform::IDENTITY, "rake", ground);
            for z in [-0.175, 0.175] {
                let mut tip = model.joints[right]
                    .inverse_bind
                    .transform_point3(grip + Vec3::new(-1.044, 0.074, z));
                let mut node = Some(right);
                while let Some(i) = node {
                    tip = pose[i].transform_point(tip);
                    node = model.joints[i].parent;
                }
                let gap = tip.y - ground([tip.x as f64, -tip.z as f64]) as f32;
                assert!(
                    (-0.002..0.014).contains(&gap),
                    "rake gap {gap} on slope {slope} at frame {frame}"
                );
            }
        }
    }
    assert!(lift > 0.10);
    let local =
        model.joints[right].inverse_bind * Mat4::from_translation(HandProp::WateringCan.grip());
    let stream = Stream::new(model, right, local).unwrap();
    let active = |t| {
        (0..72)
            .filter(|&i| stream.drop_at(i, t, stream.sample(t).inverse()).scale.x > 0.1)
            .count()
    };
    assert_eq!(active(0.0), 0);
    assert!(active(stream.duration / 2.) > 30);
}

#[test]
fn tools_only_appear_for_the_matching_human_action() {
    for pose in ["water", "phone", "rake", "eat"] {
        assert!(HandProp::action(pose, pose, true).is_some());
        assert_eq!(HandProp::action(pose, pose, false), None);
        assert_eq!(HandProp::action("walk", pose, true), None);
    }
    assert_eq!(HandProp::action("eat", "drink", true), None);
}
