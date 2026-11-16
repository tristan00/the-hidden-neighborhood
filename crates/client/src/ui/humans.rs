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
use crate::geom::{rgb, to_bevy, Geo};
use crate::session::Session;

/// People and pets farther than this from the camera are not drawn (the night fog hides them anyway).
const DRAW_RANGE: f32 = 90.0;

pub struct HumansPlugin;

impl Plugin for HumansPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<StagedTells>().add_systems(Startup, spawn_figures).add_systems(Update, (sync_figures, update_tells).chain());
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

/// Documentation staging (`--screenshot` on a real map): puts the first human and dog in front of the
/// camera with an alert tell showing, so the tells can be photographed without waiting for a chase.
/// `None` in play; the sim is never touched.
#[derive(Resource, Default)]
pub struct StagedTells(pub Option<Vec<FigureView>>);

/// Ids of the two stand-in figures (a person and a dog) that only exist for staged pictures, so a
/// map with no human or no dog still shows both. They are never in the sim and never drawn in play.
pub const STAGE_HUMAN: EntityId = EntityId(u32::MAX);
pub const STAGE_DOG: EntityId = EntityId(u32::MAX - 1);

fn stage_stand_in(id: EntityId, kind: FigureKind) -> FigureView {
    FigureView {
        id,
        kind,
        pos: MapVec2::new(0.0, 0.0),
        heading: MapVec2::new(0.0, 1.0),
        tell: Tell::None,
        alert: Alert::Unaware,
        visible: false,
    }
}

/// The figures as drawn: the sim's, unless a stage overrides some of them or adds its own.
fn drawn(session: &Session, stage: &StagedTells) -> Vec<FigureView> {
    let mut views = figures(session.sim().world());
    if let Some(staged) = &stage.0 {
        for s in staged {
            if let Some(v) = views.iter_mut().find(|v| v.id == s.id) {
                *v = s.clone();
            } else {
                views.push(s.clone());
            }
        }
    }
    views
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
pub struct TellLabel(EntityId);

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

type Col = (u8, u8, u8);

fn dim(c: Col, k: f32) -> Col {
    ((c.0 as f32 * k) as u8, (c.1 as f32 * k) as u8, (c.2 as f32 * k) as u8)
}

/// A person, chunky and readable at a distance. -Z is forward.
fn human_geo(g: &mut Geo, skin: Col, shirt: Col, long_hair: bool) {
    let c = |g: &mut Geo, k: Col| {
        g.colour(rgb(k.0, k.1, k.2));
    };
    c(g, (54, 58, 78));
    for x in [-0.1, 0.1] {
        g.cuboid(Vec3::new(x, 0.4, 0.0), Vec3::new(0.17, 0.8, 0.2), 0.0);
    }
    c(g, (30, 28, 30));
    for x in [-0.1, 0.1] {
        g.cuboid(Vec3::new(x, 0.05, -0.04), Vec3::new(0.18, 0.1, 0.32), 0.0);
    }
    c(g, shirt);
    g.cuboid(Vec3::new(0.0, 1.1, 0.0), Vec3::new(0.46, 0.62, 0.28), 0.0);
    for x in [-0.3, 0.3] {
        g.cuboid(Vec3::new(x, 1.08, 0.0), Vec3::new(0.12, 0.6, 0.14), 0.0);
    }
    c(g, skin);
    for x in [-0.3, 0.3] {
        g.cuboid(Vec3::new(x, 0.74, 0.0), Vec3::new(0.11, 0.12, 0.12), 0.0);
    }
    g.blob(Vec3::new(0.0, 1.56, 0.0), Vec3::splat(0.14), 7);
    g.cuboid(Vec3::new(0.0, 1.53, -0.15), Vec3::new(0.06, 0.06, 0.08), 0.0);
    c(g, if long_hair { (70, 44, 30) } else { (40, 34, 30) });
    g.blob(Vec3::new(0.0, 1.62, 0.02), Vec3::new(0.15, 0.1, 0.15), 7);
    if long_hair {
        g.cuboid(Vec3::new(0.0, 1.45, 0.1), Vec3::new(0.27, 0.3, 0.1), 0.0);
    }
}

/// A medium dog: ears and tail make the silhouette, so the tell reads even in the dark.
fn dog_geo(g: &mut Geo, coat: Col) {
    g.colour(rgb(coat.0, coat.1, coat.2));
    g.cuboid(Vec3::new(0.0, 0.5, 0.0), Vec3::new(0.28, 0.3, 0.7), 0.0);
    g.cuboid(Vec3::new(0.0, 0.7, -0.45), Vec3::new(0.22, 0.22, 0.26), 0.0);
    g.cuboid(Vec3::new(0.0, 0.68, 0.5), Vec3::new(0.07, 0.07, 0.34), 0.0);
    for x in [-0.08, 0.08] {
        g.cuboid(Vec3::new(x, 0.86, -0.42), Vec3::new(0.07, 0.16, 0.07), 0.0);
    }
    for (x, z) in [(-0.1, -0.25), (0.1, -0.25), (-0.1, 0.25), (0.1, 0.25)] {
        g.cuboid(Vec3::new(x, 0.18, z), Vec3::new(0.07, 0.35, 0.07), 0.0);
    }
    g.colour(rgb(dim(coat, 0.4).0, dim(coat, 0.4).1, dim(coat, 0.4).2));
    g.cuboid(Vec3::new(0.0, 0.64, -0.62), Vec3::new(0.12, 0.1, 0.14), 0.0);
    g.colour(rgb(190, 50, 50));
    g.cuboid(Vec3::new(0.0, 0.62, -0.33), Vec3::new(0.24, 0.05, 0.06), 0.0);
}

fn cat_geo(g: &mut Geo, coat: Col) {
    g.colour(rgb(coat.0, coat.1, coat.2));
    g.cuboid(Vec3::new(0.0, 0.3, 0.0), Vec3::new(0.18, 0.2, 0.46), 0.0);
    g.cuboid(Vec3::new(0.0, 0.42, -0.3), Vec3::new(0.16, 0.16, 0.16), 0.0);
    for x in [-0.05, 0.05] {
        g.cuboid(Vec3::new(x, 0.54, -0.3), Vec3::new(0.05, 0.1, 0.05), 0.0);
    }
    g.cuboid(Vec3::new(0.0, 0.42, 0.4), Vec3::new(0.05, 0.05, 0.4), 0.0);
    for (x, z) in [(-0.06, -0.15), (0.06, -0.15), (-0.06, 0.15), (0.06, 0.15)] {
        g.cuboid(Vec3::new(x, 0.1, z), Vec3::new(0.05, 0.2, 0.05), 0.0);
    }
    g.colour(rgb(240, 220, 120));
    for x in [-0.04, 0.04] {
        g.cuboid(Vec3::new(x, 0.44, -0.385), Vec3::new(0.03, 0.03, 0.01), 0.0);
    }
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
    // One shared lit material; each figure is a single vertex-coloured mesh (one draw call).
    let body_mat = mats.add(StandardMaterial { base_color: Color::WHITE, perceptual_roughness: 0.95, ..default() });
    let skins = [(224, 180, 140), (196, 140, 104), (141, 98, 72), (238, 200, 168)];
    let shirts = [(190, 70, 60), (70, 110, 170), (90, 150, 90), (200, 170, 70), (150, 90, 160)];
    let coats = [(150, 100, 60), (60, 56, 54), (200, 190, 170), (170, 90, 40)];

    let mut all = figures(session.sim().world());
    all.push(stage_stand_in(STAGE_HUMAN, FigureKind::Human));
    all.push(stage_stand_in(STAGE_DOG, FigureKind::Dog));
    for f in all {
        let start = to_bevy(f.pos, 0.0);
        let mut g = Geo::default();
        let head = match f.kind {
            FigureKind::Human => {
                let (sk, sh) = (skins[pick(f.id, 4, skins.len())], shirts[pick(f.id, 1, shirts.len())]);
                human_geo(&mut g, sk, sh, pick(f.id, 5, 2) == 0);
                1.75
            }
            FigureKind::Dog => {
                dog_geo(&mut g, coats[pick(f.id, 2, coats.len())]);
                0.95
            }
            FigureKind::Cat => {
                cat_geo(&mut g, coats[pick(f.id, 3, coats.len())]);
                0.65
            }
        };
        let root = commands
            .spawn((
                Mesh3d(meshes.add(g.into_mesh())),
                MeshMaterial3d(body_mat.clone()),
                Transform::from_translation(start),
                Visibility::Hidden,
                Name::new(format!("{:?} {}", f.kind, f.id.0)),
            ))
            .id();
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
    stage: Res<StagedTells>,
    time: Res<Time>,
    mut q: Query<(&mut Transform, &mut Visibility, &mut Figure)>,
    camera: Query<&Transform, (With<FollowCamera>, Without<Figure>)>,
) {
    let views = drawn(&session, &stage);
    let cam = camera.single().ok().map(|c| c.translation);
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
        // Beyond the fog nobody can be seen anyway: skip the draw (keeps big, crowded maps cheap).
        let in_range = cam.is_none_or(|c| c.distance_squared(t.translation) < DRAW_RANGE * DRAW_RANGE);
        *vis = if v.visible && in_range { Visibility::Inherited } else { Visibility::Hidden };
        let _ = fig.kind;
    }
}

fn update_tells(
    session: Res<Session>,
    stage: Res<StagedTells>,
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
    let views = drawn(&session, &stage);
    let t = time.elapsed_secs();
    let cam_pos = camera.single().ok().map(|(_, g)| g.translation());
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
        // Grows with distance so a tell across the yard still reads.
        let far = cam_pos.map_or(1.0, |c| (c.distance(ft.translation) / 6.0).clamp(1.0, 4.0));
        let s = if v.alert == Alert::Chasing { 1.5 } else { 1.0 };
        tf.scale = Vec3::splat(s * far);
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
