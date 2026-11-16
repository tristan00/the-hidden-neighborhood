//! Humans, pets and their alert tells. Reads `HumansState` from the sim; never writes it.
//!
//! * Every human, dog and cat is a chunky low-poly figure that follows its sim body (hidden while
//!   indoors or away at work).
//! * A glowing marker floats over anyone who has noticed something: yellow = curious,
//!   orange = searching, red = chasing, bobbing faster the more alarmed they are.
//! * A hand-written note ("what was that?", "barking") appears beside them.

use bevy::prelude::*;
use sim::humans::{Alert, PetKind, Presence, Tell};
use sim::map::Vec2 as MapVec2;
use sim::{EntityId, World as SimWorld};

use super::style::*;
use crate::camera::FollowCamera;
use crate::geom::to_bevy;
use crate::session::Session;

pub struct HumansPlugin;

impl Plugin for HumansPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, spawn_figures).add_systems(Update, (sync_figures, update_tells).chain());
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FigureKind {
    Human,
    Dog,
    Cat,
}

/// Everything the client needs to draw one human or pet, copied out of the sim.
#[derive(Clone, Debug, PartialEq)]
pub struct FigureView {
    pub id: EntityId,
    pub kind: FigureKind,
    pub pos: MapVec2,
    pub heading: MapVec2,
    pub tell: Tell,
    pub alert: Alert,
    /// False while indoors or away.
    pub visible: bool,
}

/// All humans and pets in id order (humans first).
pub fn figures(world: &SimWorld) -> Vec<FigureView> {
    let st = &world.modules.humans;
    let body = |id: &EntityId| world.shared.bodies.get(id).map(|b| (b.pos, b.heading));
    let mut out = Vec::new();
    for h in &st.humans {
        if let Some((pos, heading)) = body(&h.id) {
            out.push(FigureView {
                id: h.id,
                kind: FigureKind::Human,
                pos,
                heading,
                tell: h.tell(),
                alert: h.mind.alert,
                visible: h.presence == Presence::Outside,
            });
        }
    }
    for p in &st.pets {
        if let Some((pos, heading)) = body(&p.id) {
            out.push(FigureView {
                id: p.id,
                kind: if p.kind == PetKind::Dog { FigureKind::Dog } else { FigureKind::Cat },
                pos,
                heading,
                tell: p.tell(),
                alert: p.mind.alert,
                visible: p.presence == Presence::Outside,
            });
        }
    }
    out
}

#[derive(Component)]
struct Figure {
    id: EntityId,
    kind: FigureKind,
    /// Height of the head, where the marker floats.
    head: f32,
    placed: bool,
}

#[derive(Component)]
struct TellMarker(EntityId);

#[derive(Component)]
struct TellLabel(EntityId);

#[derive(Resource)]
struct TellMaterials {
    curious: Handle<StandardMaterial>,
    searching: Handle<StandardMaterial>,
    chasing: Handle<StandardMaterial>,
}

fn glow(mats: &mut Assets<StandardMaterial>, c: Color, e: LinearRgba) -> Handle<StandardMaterial> {
    mats.add(StandardMaterial { base_color: c, emissive: e, unlit: true, ..default() })
}

/// Cheap stable variety for clothes and coats, from the entity id only.
fn pick(id: EntityId, salt: u32, n: usize) -> usize {
    let h = id.0.wrapping_mul(0x9E37_79B9).rotate_left(7) ^ salt.wrapping_mul(0x85EB_CA6B);
    (h.wrapping_mul(0xC2B2_AE35) >> 8) as usize % n
}

fn spawn_figures(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
    session: Res<Session>,
) {
    let tm = TellMaterials {
        curious: glow(&mut mats, Color::srgb(1.0, 0.86, 0.3), LinearRgba::rgb(4.0, 3.2, 0.6)),
        searching: glow(&mut mats, Color::srgb(1.0, 0.55, 0.2), LinearRgba::rgb(4.0, 1.8, 0.4)),
        chasing: glow(&mut mats, Color::srgb(1.0, 0.2, 0.15), LinearRgba::rgb(5.0, 0.5, 0.3)),
    };
    let marker_mesh = meshes.add(Cuboid::new(0.16, 0.16, 0.16));
    let skin = mats.add(StandardMaterial { base_color: Color::srgb_u8(224, 180, 140), perceptual_roughness: 0.9, ..default() });
    let shirts: Vec<_> = [(190, 70, 60), (70, 110, 170), (90, 150, 90), (200, 170, 70), (150, 90, 160)]
        .into_iter()
        .map(|(r, g, b)| mats.add(StandardMaterial { base_color: Color::srgb_u8(r, g, b), perceptual_roughness: 0.95, ..default() }))
        .collect();
    let trousers = mats.add(StandardMaterial { base_color: Color::srgb_u8(54, 58, 78), perceptual_roughness: 0.95, ..default() });
    let coats: Vec<_> = [(150, 100, 60), (60, 56, 54), (200, 190, 170), (170, 90, 40)]
        .into_iter()
        .map(|(r, g, b)| mats.add(StandardMaterial { base_color: Color::srgb_u8(r, g, b), perceptual_roughness: 0.95, ..default() }))
        .collect();

    for f in figures(session.sim().world()) {
        let start = to_bevy(f.pos, 0.0);
        let head;
        let root = commands
            .spawn((
                Transform::from_translation(start),
                Visibility::Hidden,
                Name::new(format!("{:?} {}", f.kind, f.id.0)),
            ))
            .id();
        let part = |commands: &mut Commands, mesh: Handle<Mesh>, mat: &Handle<StandardMaterial>, at: Vec3| {
            let e = commands.spawn((Mesh3d(mesh), MeshMaterial3d(mat.clone()), Transform::from_translation(at))).id();
            commands.entity(root).add_child(e);
        };
        match f.kind {
            FigureKind::Human => {
                head = 1.75;
                let shirt = shirts[pick(f.id, 1, shirts.len())].clone();
                part(&mut commands, meshes.add(Cuboid::new(0.2, 0.8, 0.2)), &trousers, Vec3::new(0.0, 0.4, 0.0));
                part(&mut commands, meshes.add(Cuboid::new(0.46, 0.62, 0.28)), &shirt, Vec3::new(0.0, 1.1, 0.0));
                part(&mut commands, meshes.add(Sphere::new(0.14)), &skin, Vec3::new(0.0, 1.55, 0.0));
                // Nose block so the facing direction reads (-Z is forward).
                part(&mut commands, meshes.add(Cuboid::new(0.06, 0.06, 0.08)), &skin, Vec3::new(0.0, 1.53, -0.15));
            }
            FigureKind::Dog => {
                head = 0.95;
                let coat = coats[pick(f.id, 2, coats.len())].clone();
                part(&mut commands, meshes.add(Cuboid::new(0.28, 0.3, 0.7)), &coat, Vec3::new(0.0, 0.5, 0.0));
                part(&mut commands, meshes.add(Cuboid::new(0.22, 0.22, 0.26)), &coat, Vec3::new(0.0, 0.7, -0.45));
                part(&mut commands, meshes.add(Cuboid::new(0.12, 0.1, 0.14)), &trousers, Vec3::new(0.0, 0.64, -0.62));
                part(&mut commands, meshes.add(Cuboid::new(0.07, 0.07, 0.34)), &coat, Vec3::new(0.0, 0.68, 0.45));
                for (x, z) in [(-0.1, -0.25), (0.1, -0.25), (-0.1, 0.25), (0.1, 0.25)] {
                    part(&mut commands, meshes.add(Cuboid::new(0.07, 0.35, 0.07)), &coat, Vec3::new(x, 0.18, z));
                }
            }
            FigureKind::Cat => {
                head = 0.65;
                let coat = coats[pick(f.id, 3, coats.len())].clone();
                part(&mut commands, meshes.add(Cuboid::new(0.18, 0.2, 0.46)), &coat, Vec3::new(0.0, 0.3, 0.0));
                part(&mut commands, meshes.add(Cuboid::new(0.16, 0.16, 0.16)), &coat, Vec3::new(0.0, 0.42, -0.3));
                part(&mut commands, meshes.add(Cuboid::new(0.05, 0.1, 0.05)), &coat, Vec3::new(-0.05, 0.54, -0.3));
                part(&mut commands, meshes.add(Cuboid::new(0.05, 0.1, 0.05)), &coat, Vec3::new(0.05, 0.54, -0.3));
                part(&mut commands, meshes.add(Cuboid::new(0.05, 0.05, 0.4)), &coat, Vec3::new(0.0, 0.42, 0.4));
                for (x, z) in [(-0.06, -0.15), (0.06, -0.15), (-0.06, 0.15), (0.06, 0.15)] {
                    part(&mut commands, meshes.add(Cuboid::new(0.05, 0.2, 0.05)), &coat, Vec3::new(x, 0.1, z));
                }
            }
        }
        commands.entity(root).insert(Figure { id: f.id, kind: f.kind, head, placed: false });

        // The floating marker lives in world space, above the figure, so it never inherits its yaw.
        commands.spawn((
            Mesh3d(marker_mesh.clone()),
            MeshMaterial3d(tm.curious.clone()),
            Transform::from_translation(start + Vec3::Y * (head + 0.5)),
            Visibility::Hidden,
            TellMarker(f.id),
        ));
        commands
            .spawn((
                Node { position_type: PositionType::Absolute, ..default() },
                Visibility::Hidden,
                TellLabel(f.id),
            ))
            .with_children(|p| {
                p.spawn((Text::new(""), text(SMALL_SIZE, INK)));
            });
    }
    commands.insert_resource(tm);
}

fn sync_figures(
    session: Res<Session>,
    time: Res<Time>,
    mut q: Query<(&mut Transform, &mut Visibility, &mut Figure)>,
) {
    let views = figures(session.sim().world());
    let dt = time.delta_secs();
    for (mut t, mut vis, mut fig) in &mut q {
        let Some(v) = views.iter().find(|v| v.id == fig.id) else { continue };
        let target = to_bevy(v.pos, 0.0);
        if !fig.placed || target.distance(t.translation) > 6.0 {
            t.translation = target; // first frame, or a teleport such as stepping out of a door
            fig.placed = true;
        } else {
            t.translation = t.translation.lerp(target, 1.0 - (-18.0 * dt).exp());
        }
        let want = Quat::from_rotation_y((-v.heading.x).atan2(v.heading.y));
        t.rotation = t.rotation.slerp(want, 1.0 - (-10.0 * dt).exp());
        // Small bounce while barking or shouting.
        let bounce = match v.tell {
            Tell::Barking | Tell::Shouting => (time.elapsed_secs() * 18.0).sin().abs() * 0.06,
            _ => 0.0,
        };
        t.translation.y = bounce;
        *vis = if v.visible { Visibility::Inherited } else { Visibility::Hidden };
        let _ = fig.kind;
    }
}

fn update_tells(
    session: Res<Session>,
    time: Res<Time>,
    mats: Option<Res<TellMaterials>>,
    figs: Query<(&Transform, &Figure), (Without<TellMarker>, Without<TellLabel>)>,
    mut markers: Query<
        (&mut Transform, &mut Visibility, &mut MeshMaterial3d<StandardMaterial>, &TellMarker),
        (Without<Figure>, Without<TellLabel>),
    >,
    mut labels: Query<(&mut Node, &mut Visibility, &Children, &TellLabel), (Without<Figure>, Without<TellMarker>)>,
    mut texts: Query<(&mut Text, &mut TextColor)>,
    camera: Query<(&Camera, &GlobalTransform), With<FollowCamera>>,
) {
    let Some(mats) = mats else { return };
    let views = figures(session.sim().world());
    let t = time.elapsed_secs();
    for (mut tf, mut vis, mut mat, m) in &mut markers {
        let Some(v) = views.iter().find(|v| v.id == m.0) else { continue };
        let Some((ft, fig)) = figs.iter().find(|(_, f)| f.id == m.0) else { continue };
        let shown = v.visible && v.tell != Tell::None;
        *vis = if shown { Visibility::Inherited } else { Visibility::Hidden };
        if !shown {
            continue;
        }
        let (handle, speed) = match v.alert {
            Alert::Curious => (&mats.curious, 4.0),
            Alert::Searching => (&mats.searching, 7.0),
            _ => (&mats.chasing, 14.0),
        };
        mat.0 = handle.clone();
        tf.translation = ft.translation + Vec3::Y * (fig.head + 0.45 + (t * speed).sin() * 0.06);
        tf.rotation = Quat::from_rotation_y(t * speed * 0.5) * Quat::from_rotation_z(std::f32::consts::FRAC_PI_4);
        let s = if v.alert == Alert::Chasing { 1.5 } else { 1.0 };
        tf.scale = Vec3::splat(s);
    }
    let cam = camera.single().ok();
    for (mut node, mut vis, children, l) in &mut labels {
        let Some(v) = views.iter().find(|v| v.id == l.0) else { continue };
        let Some((ft, fig)) = figs.iter().find(|(_, f)| f.id == l.0) else { continue };
        let screen = cam.and_then(|(c, g)| c.world_to_viewport(g, ft.translation + Vec3::Y * (fig.head + 0.9)).ok());
        match (v.visible && v.tell != Tell::None, screen) {
            (true, Some(p)) => {
                *vis = Visibility::Inherited;
                node.left = Val::Px(p.x + 10.0);
                node.top = Val::Px(p.y - 12.0);
                for child in children.iter() {
                    if let Ok((mut tx, mut col)) = texts.get_mut(child) {
                        **tx = format!("{} {}", v.tell.glyph(), v.tell.note());
                        col.0 = match v.alert {
                            Alert::Chasing => WARN,
                            _ => INK,
                        };
                    }
                }
            }
            _ => *vis = Visibility::Hidden,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim::{Sim, SimConfig};

    #[test]
    fn figures_list_every_human_and_pet_with_their_tells() {
        let sim = Sim::new(SimConfig { seed: 3, species: sim::species::Species::Raccoon }, sim::map::test_map()).unwrap();
        let st = &sim.world().modules.humans;
        let views = figures(sim.world());
        assert_eq!(views.len(), st.humans.len() + st.pets.len());
        assert!(views.iter().filter(|v| v.kind == FigureKind::Human).count() == st.humans.len());
        // Nobody has noticed anything yet, so nobody shows a tell.
        assert!(views.iter().all(|v| v.tell == Tell::None));
    }

    #[test]
    fn tells_follow_the_alert_state() {
        let mut sim = Sim::new(SimConfig { seed: 3, species: sim::species::Species::Raccoon }, sim::map::test_map()).unwrap();
        // Run until somebody is out, then check the view agrees with the sim for each figure.
        for _ in 0..2000 {
            sim.step(&[]).unwrap();
        }
        let w = sim.world();
        for v in figures(w) {
            assert_eq!(v.tell == Tell::None, !v.visible || v.alert == Alert::Unaware);
        }
    }
}
