//! Humans, pets and their alert tells. Reads `HumansState` from the sim; never writes it.
//!
//! * Every human, dog and cat is a chunky low-poly figure that follows its sim body (hidden while
//!   indoors or away at work).
//! * A marker chip hangs over anyone who has noticed something: yellow = curious, orange = searching,
//!   red = chasing, bobbing faster the more alarmed they are. It is drawn in screen space, on top of
//!   the scene, so it can never sit inside a tree or behind a wall; chips are nudged apart and kept on screen.
//! * A hand-written note beside it says it in that person's own words (`tells.rs`: every person reacts
//!   the same way every time, in words and in body language).

use bevy::prelude::*;
use sim::humans::{Alert, PetKind, Presence, Tell};
use sim::map::Vec2 as MapVec2;
use sim::{EntityId, World as SimWorld};

use super::style::*;
use super::tells;
use crate::camera::FollowCamera;
use crate::geom::{rgb, to_bevy, Geo};
use crate::session::Session;

/// People and pets farther than this from the camera are not drawn (the night fog hides them anyway).
const DRAW_RANGE: f32 = 90.0;
/// Tell chips sit above the 3D scene but under the overhead view and the HUD panels.
const TELL_Z: i32 = 1;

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
pub struct TellLabel(EntityId);

/// The coloured alert chip ("?", "??", "!") and the paper note of a label.
#[derive(Component)]
struct GlyphPart;
#[derive(Component)]
struct NotePart;

/// Chip colour for an alert level: yellow curious, orange searching, red chasing.
fn alert_colour(a: Alert) -> Color {
    match a {
        Alert::Curious => Color::srgb(0.98, 0.84, 0.30),
        Alert::Searching => Color::srgb(0.98, 0.58, 0.22),
        _ => Color::srgb(0.92, 0.22, 0.16),
    }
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

        // The label is screen-space UI: always above the scene, never inside scenery.
        commands
            .spawn((
                Node { position_type: PositionType::Absolute, align_items: AlignItems::Center, column_gap: Val::Px(4.0), ..default() },
                GlobalZIndex(TELL_Z),
                Visibility::Hidden,
                TellLabel(f.id),
            ))
            .with_children(|p| {
                p.spawn((
                    Text::new(""),
                    text(TEXT_SIZE, Color::srgb(0.1, 0.06, 0.04)),
                    Node { padding: UiRect::axes(Val::Px(7.0), Val::Px(1.0)), min_width: Val::Px(26.0), justify_content: JustifyContent::Center, ..default() },
                    BackgroundColor(alert_colour(Alert::Curious)),
                    GlyphPart,
                ));
                p.spawn((
                    Text::new(""),
                    text(SMALL_SIZE, INK),
                    Node { padding: UiRect::axes(Val::Px(8.0), Val::Px(3.0)), border: UiRect::left(Val::Px(3.0)), ..default() },
                    BackgroundColor(Color::srgba(0.10, 0.07, 0.05, 0.88)),
                    panel_border(),
                    NotePart,
                ));
            });
    }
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
        let secs = time.elapsed_secs();
        // Body language: pets bounce while barking; people move in their own habitual way (tells.rs).
        let (hop, roll, wobble) = match v.kind {
            FigureKind::Human => tells::body_motion(v.id, v.tell, secs),
            _ => match v.tell {
                Tell::Barking | Tell::Shouting => ((secs * 18.0).sin().abs() * 0.06, 0.0, 0.0),
                _ => (0.0, 0.0, 0.0),
            },
        };
        t.rotation = t.rotation.slerp(want, 1.0 - (-10.0 * dt).exp());
        t.rotation = Quat::from_rotation_y(wobble) * t.rotation * Quat::from_rotation_z(roll);
        t.translation.y = hop;
        // Beyond the fog nobody can be seen anyway: skip the draw (keeps big, crowded maps cheap).
        let in_range = cam.is_none_or(|c| c.distance_squared(t.translation) < DRAW_RANGE * DRAW_RANGE);
        *vis = if v.visible && in_range { Visibility::Inherited } else { Visibility::Hidden };
        let _ = fig.kind;
    }
}

#[allow(clippy::type_complexity)]
fn update_tells(
    session: Res<Session>,
    stage: Res<StagedTells>,
    time: Res<Time>,
    figs: Query<(&Transform, &Figure)>,
    mut labels: Query<(Entity, &mut Node, &mut Visibility, &Children, &TellLabel), (Without<GlyphPart>, Without<NotePart>)>,
    mut glyphs: Query<(&mut Text, &mut BackgroundColor, &mut TextFont), (With<GlyphPart>, Without<NotePart>)>,
    mut notes: Query<(&mut Text, &mut TextColor), (With<NotePart>, Without<GlyphPart>)>,
    camera: Query<(&Camera, &GlobalTransform), With<FollowCamera>>,
) {
    let views = drawn(&session, &stage);
    let t = time.elapsed_secs();
    let Ok((cam, cam_tf)) = camera.single() else { return };
    let cam_pos = cam_tf.translation();
    let screen = cam.logical_viewport_size().unwrap_or(Vec2::new(1280.0, 720.0));

    // Pass 1: who shows a tell, and where on screen their chip wants to be.
    let mut want: Vec<(Entity, Vec2, f32)> = Vec::new();
    for (entity, _, mut vis, children, l) in &mut labels {
        *vis = Visibility::Hidden;
        let Some(v) = views.iter().find(|v| v.id == l.0) else { continue };
        let Some((ft, fig)) = figs.iter().find(|(_, f)| f.id == l.0) else { continue };
        if !v.visible || v.tell == Tell::None || cam_pos.distance(ft.translation) > DRAW_RANGE {
            continue;
        }
        let bob = (t * match v.alert { Alert::Curious => 4.0, Alert::Searching => 7.0, _ => 14.0 }).sin() * 3.0;
        let Ok(p) = cam.world_to_viewport(cam_tf, ft.translation + Vec3::Y * (fig.head + 0.35)) else { continue };
        let mut width = 40.0;
        for child in children.iter() {
            if let Ok((mut tx, mut bg, mut font)) = glyphs.get_mut(child) {
                **tx = v.tell.glyph().to_string();
                bg.0 = alert_colour(v.alert);
                font.font_size = FontSize::Px(if v.alert == Alert::Chasing { 24.0 } else { TEXT_SIZE });
            }
            if let Ok((mut tx, mut col)) = notes.get_mut(child) {
                **tx = tells::note(v.id, v.kind, v.tell);
                width += 24.0 + tx.chars().count() as f32 * 7.6;
                col.0 = if v.alert == Alert::Chasing { WARN } else { INK };
            }
        }
        want.push((entity, Vec2::new(p.x - 16.0, p.y - 30.0 + bob), width));
    }
    let scenery = scenery_discs(&session, cam, cam_tf);
    // Pass 2: keep chips on screen, off trees, hedges and bins, and clear of each other. A chip that
    // would land on scenery slides to the nearest free spot (up first, then sideways).
    want.sort_by(|a, b| a.1.y.total_cmp(&b.1.y));
    let mut placed: Vec<(Vec2, f32)> = Vec::new();
    for (entity, home, w) in want {
        let fits = |pos: Vec2| {
            pos.x >= 6.0
                && pos.y >= 6.0
                && pos.x + w <= screen.x - 6.0
                && pos.y + NOTE_H <= screen.y - 40.0
                && !scenery.iter().any(|(c, r)| rect_hits_disc(pos, Vec2::new(w, NOTE_H), *c, *r))
                && !placed.iter().any(|(q, qw)| (q.y - pos.y).abs() < NOTE_H && pos.x < q.x + qw && q.x < pos.x + w)
        };
        let clamp = |p: Vec2| Vec2::new(p.x.clamp(6.0, (screen.x - w - 6.0).max(6.0)), p.y.clamp(6.0, (screen.y - 40.0 - NOTE_H).max(6.0)));
        let home = clamp(home);
        let mut pos = home;
        'search: for ring in 0..14 {
            let d = ring as f32 * NOTE_H;
            for (dx, dy) in [(0.0, -1.0), (0.0, 1.0), (-1.0, -1.0), (1.0, -1.0), (-1.0, 0.0), (1.0, 0.0), (-1.0, 1.0), (1.0, 1.0)] {
                let cand = clamp(home + Vec2::new(dx * d * 3.0, dy * d));
                if fits(cand) {
                    pos = cand;
                    break 'search;
                }
                if ring == 0 {
                    break;
                }
            }
        }
        placed.push((pos, w));
        if let Ok((_, mut node, mut vis, _, _)) = labels.get_mut(entity) {
            node.left = Val::Px(pos.x);
            node.top = Val::Px(pos.y);
            *vis = Visibility::Inherited;
        }
    }
}

/// Screen-space discs `(centre, radius px)` covering the solid scenery near the camera: tree canopies and
/// trunks, hedges, bins and the like. Tell chips are kept out of these.
fn scenery_discs(session: &Session, cam: &Camera, cam_tf: &GlobalTransform) -> Vec<(Vec2, f32)> {
    use sim::map::PropKind;
    let eye = cam_tf.translation();
    let right = cam_tf.right().as_vec3();
    let mut out = Vec::new();
    for pr in &session.sim().map().props {
        // (height of centre m, radius m)
        let parts: &[(f32, f32)] = match pr.kind {
            PropKind::Tree => &[(4.6, 2.9), (1.3, 0.6)],
            PropKind::Hedge => &[(0.7, 1.3)],
            PropKind::Bin | PropKind::Compost => &[(0.6, 0.6)],
            PropKind::Dumpster => &[(0.9, 1.6)],
            _ => continue,
        };
        if to_bevy(pr.pos, 0.0).distance(eye) > 60.0 {
            continue;
        }
        for &(h, r) in parts {
            let c = to_bevy(pr.pos, h);
            let (Ok(a), Ok(b)) = (cam.world_to_viewport(cam_tf, c), cam.world_to_viewport(cam_tf, c + right * r)) else { continue };
            out.push((a, a.distance(b)));
        }
    }
    out
}

fn rect_hits_disc(pos: Vec2, size: Vec2, c: Vec2, r: f32) -> bool {
    let nearest = c.clamp(pos, pos + size);
    nearest.distance_squared(c) < r * r
}

/// Room one chip needs on screen (glyph + the longest note), used to keep them apart.
const NOTE_H: f32 = 28.0;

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

#[cfg(test)]
mod placement_tests {
    use super::*;

    #[test]
    fn chips_are_kept_out_of_scenery_discs() {
        let (size, c) = (Vec2::new(300.0, 26.0), Vec2::new(100.0, 100.0));
        assert!(rect_hits_disc(Vec2::new(50.0, 90.0), size, c, 40.0));
        assert!(!rect_hits_disc(Vec2::new(50.0, 160.0), size, c, 40.0));
    }
}
