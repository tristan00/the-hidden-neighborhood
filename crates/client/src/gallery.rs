//! The gallery: every species in the data plus people and pets, lined up on a stage beside the
//! map, each with a name card. It is how the models are checked (`--gallery`, and the
//! `--screenshot` run photographs every row) and a reference for artists.

use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use sim::species::Kind;

use crate::camera::{CameraOverride, FollowCamera};
use crate::models::{self, Human, Locomotion, ModelKind, Pet};
use crate::ui::style::*;
use crate::Settings;

/// Stage origin, west of the map in Bevy coordinates; rows run along +x and stack towards +z.
const STAGE_X: f32 = -80.0;
const STAGE_Z: f32 = 30.0;
const ROW_GAP: f32 = 16.0;
const FOV: f32 = 1.0;
/// Height of the stage floor, a little above the ground so the two never fight.
const FLOOR: f32 = 0.03;

const ROW_COUNT: usize = 5;

pub struct Row {
    pub items: Vec<(ModelKind<'static>, String)>,
}

/// Rows of at most eight, so each creature is big enough in a screenshot to recognise.
pub fn rows() -> Vec<Row> {
    let db = models::species_db();
    let label = |s: &'static sim::species::SpeciesDef| (ModelKind::Species(s.id.as_str()), s.name.clone());
    let mammals: Vec<_> = db.species.iter().filter(|s| s.kind == Kind::Mammal).map(label).collect();
    let birds: Vec<_> = db.species.iter().filter(|s| s.kind == Kind::Bird).map(label).collect();
    let (m1, m2) = mammals.split_at(mammals.len().div_ceil(2));
    let (b1, b2) = birds.split_at(birds.len().div_ceil(2));
    // A street's worth of different people (each one's look number, age and height), then the pets.
    let folk: Vec<(ModelKind<'static>, String)> = [(11u32, 34u8, 178u16), (202, 71, 164), (37, 8, 128), (4411, 26, 169), (918, 52, 183), (73, 15, 160), (5150, 82, 158), (640, 41, 171)]
        .iter()
        .map(|&(look, age, cm)| (ModelKind::Person { look, age, height_cm: cm }, format!("age {age}")))
        .collect();
    let people: Vec<(ModelKind<'static>, String)> = folk;
    let pets: Vec<(ModelKind<'static>, String)> = Pet::ALL.iter().map(|&p| (ModelKind::Pet(p), p.label().to_string())).collect();
    let _ = Human::ALL;
    vec![
        Row { items: m1.to_vec() },
        Row { items: m2.to_vec() },
        Row { items: b1.to_vec() },
        Row { items: b2.to_vec() },
        Row { items: people[..4].to_vec() },
        Row { items: people[4..].to_vec() },
        Row { items: pets },
    ]
}

/// Animals are shown larger than life (a rat would be a speck) with the true size on the card.
fn display_size(kind: ModelKind, true_m: f32) -> f32 {
    match kind {
        ModelKind::Species(_) => 0.55 * (true_m / 0.55).sqrt(),
        _ => true_m,
    }
}

fn slot(kind: ModelKind, true_m: f32) -> f32 {
    let s = display_size(kind, true_m);
    match kind {
        ModelKind::Human(_) => 0.9,
        _ => s * 1.2 + 0.4,
    }
}

fn true_size(kind: ModelKind) -> f32 {
    match kind {
        ModelKind::Species(id) => models::species_length_m(id),
        _ => models::model_size_m(kind, None),
    }
}

fn row_width(r: &Row) -> f32 {
    r.items.iter().map(|(k, _)| slot(*k, true_size(*k))).sum()
}

fn row_centre(i: usize, r: &Row) -> Vec3 {
    Vec3::new(STAGE_X + row_width(r) * 0.5, 0.0, STAGE_Z + ROW_GAP * i as f32)
}

/// Where the camera stands to photograph row `i`.
pub fn row_pose(i: usize) -> Transform {
    let rows = rows();
    let r = &rows[i];
    let c = row_centre(i, r);
    let tall = r.items.iter().any(|(k, _)| matches!(k, ModelKind::Human(_)));
    let aspect = 16.0 / 9.0;
    let d = (row_width(r) / (2.0 * (FOV / 2.0).tan() * aspect) * 1.0).max(2.4);
    let look = c + Vec3::Y * if tall { 0.85 } else { 0.28 };
    Transform::from_translation(c + Vec3::new(0.0, if tall { 1.1 } else { 0.55 }, d)).looking_at(look, Vec3::Y)
}

#[derive(Component)]
struct Treadmill;

#[derive(Component)]
struct Card {
    anchor: Vec3,
}

impl Card {
    /// Rows stack along +z; the camera photographs the nearest row in front of it.
    fn shown_to(&self, cam_z: f32, rows: usize) -> bool {
        (0..rows).map(|i| STAGE_Z + ROW_GAP * i as f32).filter(|z| *z <= cam_z).fold(f32::MIN, f32::max) == self.anchor.z
    }
}

pub struct GalleryPlugin;

impl Plugin for GalleryPlugin {
    fn build(&self, app: &mut App) {
        let s = app.world().resource::<Settings>();
        if s.gallery || s.screenshot_dir().is_some() {
            app.add_systems(Startup, spawn_gallery).add_systems(Update, (treadmill, place_cards, gallery_keys));
        }
    }
}

fn spawn_gallery(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
    settings: Res<Settings>,
    mut forced: ResMut<CameraOverride>,
) {
    let floor = mats.add(StandardMaterial {
        base_color: Color::srgb(0.46, 0.40, 0.34),
        perceptual_roughness: 0.95,
        ..default()
    });
    for (i, r) in rows().iter().enumerate() {
        let c = row_centre(i, r);
        let w = row_width(r);
        commands.spawn((
            NotShadowCaster,
            Mesh3d(meshes.add(Cuboid::new(w + 1.0, 0.1, 3.4))),
            MeshMaterial3d(floor.clone()),
            Transform::from_translation(c + Vec3::new(0.0, FLOOR - 0.05, 0.0)),
        ));
        let mut x = STAGE_X;
        for (kind, name) in &r.items {
            let t = true_size(*kind);
            let size = display_size(*kind, t);
            let sl = slot(*kind, t);
            let at = Transform::from_xyz(x + sl * 0.5, FLOOR, c.z).with_rotation(Quat::from_rotation_y(2.2));
            if let Some(e) = models::spawn_model(&mut commands, &mut meshes, &mut mats, *kind, size, at, name) {
                commands.entity(e).insert(Treadmill);
            }
            let true_label = if t < 1.0 { format!("{:.0} cm", t * 100.0) } else { format!("{t:.2} m") };
            commands
                .spawn((
                    Card { anchor: Vec3::new(x + sl * 0.5, 0.0, c.z) },
                    Node {
                        position_type: PositionType::Absolute,
                        width: Val::Px(150.0),
                        flex_direction: FlexDirection::Column,
                        align_items: AlignItems::Center,
                        ..default()
                    },
                    Visibility::Hidden,
                ))
                .with_children(|p| {
                    p.spawn((Text::new(name.clone()), text(SMALL_SIZE, INK), TextLayout::justify(Justify::Center)));
                    p.spawn((Text::new(true_label), text(SMALL_SIZE - 2.0, INK_DIM)));
                });
            x += sl;
        }
    }
    if settings.gallery && settings.screenshot_dir().is_none() {
        forced.0 = Some(row_pose(0));
    }
}

/// Keeps the models walking on the spot.
fn treadmill(time: Res<Time>, mut q: Query<&mut Locomotion, With<Treadmill>>) {
    for mut l in &mut q {
        l.pace = 0.75;
        l.phase += time.delta_secs() * 5.0;
    }
}

/// Name cards float under their creature, only while the camera is looking at the stage.
fn place_cards(
    cam: Query<(&Camera, &GlobalTransform), With<FollowCamera>>,
    forced: Res<CameraOverride>,
    mut cards: Query<(&Card, &mut Node, &mut Visibility)>,
) {
    let Ok((cam, gt)) = cam.single() else { return };
    let rows = ROW_COUNT;
    for (card, mut node, mut vis) in &mut cards {
        let at_stage = forced.0.is_some_and(|p| p.translation.x < -20.0) && card.shown_to(gt.translation().z, rows);
        match (at_stage, cam.world_to_viewport(gt, card.anchor)) {
            (true, Ok(p)) => {
                node.left = Val::Px(p.x - 75.0);
                node.top = Val::Px(p.y + 14.0);
                *vis = Visibility::Inherited;
            }
            _ => *vis = Visibility::Hidden,
        }
    }
}

/// `--gallery` without a screenshot run: 1-5 pick a row, N toggles day and night.
fn gallery_keys(
    keys: Res<ButtonInput<KeyCode>>,
    settings: Res<Settings>,
    mut forced: ResMut<CameraOverride>,
    mut hour: ResMut<crate::lighting::PinnedHour>,
) {
    if settings.screenshot_dir().is_some() {
        return;
    }
    for (i, k) in [KeyCode::Digit1, KeyCode::Digit2, KeyCode::Digit3, KeyCode::Digit4, KeyCode::Digit5]
        .into_iter()
        .enumerate()
    {
        if keys.just_pressed(k) {
            forced.0 = Some(row_pose(i));
        }
    }
    if keys.just_pressed(KeyCode::KeyN) {
        hour.0 = Some(if hour.0.is_some_and(|h| (7.0..19.0).contains(&h)) { 22.0 } else { 13.0 });
    }
}
