use crate::assets::{LoadedModel, ModelPart};
use crate::camera::to_bevy;
use bevy::prelude::*;

#[derive(Clone, Copy)]
pub(crate) struct Chassis {
    pub scale: Vec3,
    pub half_length: f64,
    half_track: f64,
    front: f64,
    rear: f64,
    bottom: f64,
}

#[derive(Clone, Copy)]
pub(crate) struct Axle {
    pivot: Vec3,
    radius: f64,
}

impl Axle {
    pub fn of(part: &ModelPart, scale: Vec3) -> Option<Self> {
        if !matches!(part.mat_name.as_str(), "rim" | "tyre") {
            return None;
        }
        let size = part.bounds_max - part.bounds_min;
        if size.y < 0.1 || (size.z - size.y).abs() > size.y * 0.04 {
            return None;
        }
        let pivot = (part.bounds_min + part.bounds_max) * 0.5;
        let radius = (pivot.y * scale.y) as f64;
        (radius > 0.05).then_some(Self { pivot, radius })
    }

    pub fn roll(self, distance: f64) -> Transform {
        let angle = (-distance / self.radius).rem_euclid(std::f64::consts::TAU);
        let rotation = Quat::from_rotation_x(angle as f32);
        Transform::from_rotation(rotation).with_translation(self.pivot - rotation * self.pivot)
    }
}

impl Chassis {
    pub fn fit(model: &LoadedModel, length: f64, width: f64, height: f64) -> Self {
        let size = model.bounds_max - model.bounds_min;
        let ratio = |target: f64, actual: f32| {
            if target > 0.3 && actual > 0.1 { (target as f32 / actual).clamp(0.8, 1.25) } else { 1.0 }
        };
        let mut scale = Vec3::new(ratio(width, size.x), ratio(height, size.y), ratio(length, size.z));
        let mut front = f32::NEG_INFINITY;
        let mut rear = f32::INFINITY;
        let mut half_track = 0.0f32;
        for part in &model.parts {
            if part.mat_name != "tyre" {
                continue;
            }
            let Some(axle) = Axle::of(part, scale) else { continue };
            front = front.max(-axle.pivot.z);
            rear = rear.min(-axle.pivot.z);
            if let Some(g) = &part.geom {
                let inner = g.positions.iter().map(|p| p[0].abs()).fold(f32::INFINITY, f32::min);
                half_track = (inner + part.bounds_max.x) * 0.5;
            }
        }
        if front - rear > 0.5 && half_track.is_finite() && half_track > 0.1 {
            scale.y = scale.y.clamp(scale.z * 0.95, scale.z * 1.05);
        } else {
            front = size.z * 0.34;
            rear = -front;
            half_track = size.x * 0.44;
        }
        Self {
            scale,
            half_length: (size.z * scale.z * 0.5) as f64,
            half_track: ((half_track * scale.x) as f64).max(0.1),
            front: (front * scale.z) as f64,
            rear: (rear * scale.z) as f64,
            bottom: (model.bounds_min.y * scale.y) as f64,
        }
    }

    pub fn place(self, p: [f64; 2], heading: f64, height: impl Fn([f64; 2]) -> f64) -> Transform {
        let (s, c) = heading.sin_cos();
        let sample = |f: f64, r: f64| height([p[0] + s*f + c*r, p[1] + c*f - s*r]);
        let fl = sample(self.front, -self.half_track);
        let fr = sample(self.front, self.half_track);
        let bl = sample(self.rear, -self.half_track);
        let br = sample(self.rear, self.half_track);
        let slope = ((fl + fr) - (bl + br)) * 0.5 / (self.front - self.rear).max(0.1);
        let cross = ((fr + br) - (fl + bl)) * 0.25 / self.half_track;
        let pitch = slope.atan().clamp(-0.28, 0.28);
        let roll = (cross * pitch.cos()).atan().clamp(-0.20, 0.20);
        let z = (fl + fr + bl + br) * 0.25 - slope * (self.front + self.rear) * 0.5;
        let rotation = Quat::from_rotation_y(-heading as f32)
            * Quat::from_rotation_x(pitch as f32)
            * Quat::from_rotation_z(roll as f32);
        Transform::from_translation(to_bevy([p[0], p[1], z - self.bottom]))
            .with_rotation(rotation)
            .with_scale(self.scale)
    }
}

pub(crate) fn spawn_rig(
    commands: &mut Commands,
    lib: &mut crate::assets::ModelLibrary,
    materials: &mut Assets<crate::material::World>,
    key: &str,
    model: &LoadedModel,
    xform: Transform,
    colour: [u8; 3],
    distance: f64,
    veh_range: bevy::camera::visibility::VisibilityRange,
) -> (Entity, Vec<(Entity, Axle)>) {
    let mut axles = Vec::new();
    let root = commands.spawn((xform, Visibility::default(), DespawnOnExit(crate::AppState::Playing))).id();
    if let Some(lamps) = Headlamps::of(model) {
        commands.entity(root).insert(lamps);
    }
    for (pi, part) in model.parts.iter().enumerate() {
        let mat = if part.is_paint {
            lib.tinted_material(key, pi, colour, &part.mat, materials)
        } else {
            part.mat.clone()
        };
        let axle = Axle::of(part, xform.scale);
        let entity = commands.spawn((
            ChildOf(root),
            Mesh3d(part.mesh.clone()),
            MeshMaterial3d(mat),
            axle.map_or(Transform::IDENTITY, |a| a.roll(distance)),
            veh_range.clone(),
        )).id();
        if let Some(axle) = axle {
            axles.push((entity, axle));
        }
    }
    (root, axles)
}

#[derive(Component, Clone, Copy)]
pub(crate) struct Headlamps(Vec3);

impl Headlamps {
    pub fn of(model: &LoadedModel) -> Option<Self> {
        let lens = model.parts.iter().find(|part| part.mat_name == "emissive_headlight")?;
        let lo = lens.bounds_min;
        let hi = lens.bounds_max;
        Some(Self(Vec3::new(hi.x.abs() * 0.82, lo.y + ((hi.y - lo.y) * 0.5).min(0.11), lo.z - 0.08)))
    }

    fn beam(self, pose: Transform, side: f32) -> Transform {
        let origin = pose.transform_point(self.0.with_x(self.0.x * side));
        let tilt = Quat::from_rotation_x(-0.065) * Quat::from_rotation_y(-side * 0.035);
        Transform::from_translation(origin).with_rotation(pose.rotation * tilt)
    }
}

#[derive(Component)]
pub(crate) struct LowBeam(usize);

pub(crate) fn spawn_beams(mut commands: Commands) {
    for i in 0..8 {
        commands.spawn((
            LowBeam(i),
            SpotLight {
                color: Color::linear_rgb(1.0, 0.93, 0.81),
                range: 25.0,
                intensity: 0.0,
                radius: 0.075,
                inner_angle: 0.056,
                outer_angle: 0.38,
                shadow_maps_enabled: false,
                ..default()
            },
            Transform::default(),
            Visibility::Hidden,
            DespawnOnExit(crate::AppState::Playing),
        ));
    }
}

pub(crate) fn update_beams(
    light: Res<crate::light::Lighting>,
    cameras: Query<&Transform, (With<Camera3d>, Without<crate::ui::minimap::PlanCamera>, Without<LowBeam>)>,
    vehicles: Query<(Entity, &Transform, &Headlamps), Without<LowBeam>>,
    mut beams: Query<(&LowBeam, &mut Transform, &mut SpotLight, &mut Visibility)>,
) {
    let mut closest = Vec::new();
    if let Some(camera) = cameras.iter().next().filter(|_| light.lamps_on) {
        for (id, pose, lamps) in &vehicles {
            let d = pose.translation.distance(camera.translation);
            if d < 55.0 {
                closest.push((d, id, *pose, *lamps));
            }
        }
        closest.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    }
    for (beam, mut pose, mut spot, mut visibility) in &mut beams {
        let Some(&(d, _, car, lamps)) = closest.get(beam.0 / 2) else {
            if *visibility != Visibility::Hidden {
                *visibility = Visibility::Hidden;
                spot.intensity = 0.0;
            }
            continue;
        };
        let side = if beam.0 % 2 == 0 { -1.0 } else { 1.0 };
        *pose = lamps.beam(car, side);
        spot.intensity = 1750.0 * ((55.0 - d) / 15.0).clamp(0.0, 1.0);
        *visibility = Visibility::Inherited;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dipped_beams_follow_a_turn_and_hide_in_daylight() {
        let mut app = App::new();
        app.init_resource::<crate::light::Lighting>();
        app.add_systems(Startup, spawn_beams);
        app.add_systems(Update, update_beams);
        app.world_mut().spawn((Camera3d::default(), Transform::default()));
        let car = app.world_mut().spawn((Headlamps(Vec3::new(0.72, 0.64, -2.2)), Transform::default())).id();
        app.world_mut().resource_mut::<crate::light::Lighting>().lamps_on = true;
        for yaw in [0.0, 1.52, -0.64] {
            let pose = Transform::from_rotation(Quat::from_rotation_y(yaw) * Quat::from_rotation_x(0.15));
            *app.world_mut().get_mut::<Transform>(car).unwrap() = pose;
            app.update();
            let world = app.world_mut();
            let mut q = world.query::<(&SpotLight, &Transform, &Visibility)>();
            let active: Vec<_> = q.iter(world).filter(|(_, _, v)| **v != Visibility::Hidden).collect();
            assert_eq!(active.len(), 2);
            for (beam, tr, _) in active {
                let direction = pose.rotation.inverse() * tr.forward().as_vec3();
                assert!(direction.y < -0.04 && direction.z < -0.99);
                assert!(beam.intensity > 0.0);
                let local = pose.rotation.inverse() * tr.translation;
                assert!((local.x.abs() - 0.72).abs() < 1e-5 && (local.z + 2.2).abs() < 1e-5);
            }
        }
        app.world_mut().resource_mut::<crate::light::Lighting>().lamps_on = false;
        app.update();
        let world = app.world_mut();
        let mut q = world.query::<(&SpotLight, &Visibility)>();
        assert!(q.iter(world).all(|(lamp, v)| *v == Visibility::Hidden && lamp.intensity == 0.0));
    }

    #[test]
    fn contact_plane_matches_asymmetric_axles_at_any_heading() {
        let chassis = Chassis { scale: Vec3::ONE, half_length: 2.6, half_track: 0.87, front: 1.7, rear: -1.1, bottom: 0.0 };
        let grade = |p: [f64; 2]| 4.2 + 0.11*p[0] - 0.08*p[1];
        for heading in [0.0, 0.63, 1.57, 3.14, -1.17] {
            let pose = chassis.place([1.0, 2.0], heading, grade);
            for x in [-0.87, 0.87] {
                for z in [-1.7, 1.1] {
                    let contact = pose.transform_point(Vec3::new(x, 0.0, z));
                    assert!((contact.y as f64 - grade([contact.x as f64, -contact.z as f64])).abs() < 1e-5);
                }
            }
        }
    }

    #[test]
    fn wheel_turns_about_its_hub_in_the_forward_direction() {
        let axle = Axle { pivot: Vec3::new(0.0, 0.36, -1.43), radius: 0.36 };
        let pose = axle.roll(0.36 * std::f64::consts::FRAC_PI_2);
        assert!(pose.transform_point(axle.pivot).distance(axle.pivot) < 1e-5);
        assert!(pose.transform_point(axle.pivot + Vec3::Y).distance(axle.pivot - Vec3::Z) < 1e-5);
    }
}
