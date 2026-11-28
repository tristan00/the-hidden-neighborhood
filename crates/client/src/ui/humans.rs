
use bevy::prelude::*;
use sim::humans::{Alert, PetKind, Presence, Tell};
use sim::map::Vec2 as MapVec2;
use sim::{EntityId, World as SimWorld};

use super::style::*;
use super::tells;
use crate::camera::FollowCamera;
use crate::geom::to_bevy;
use crate::session::Session;

const DRAW_RANGE: f32 = 90.0;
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

#[derive(Clone, Debug, PartialEq)]
pub struct FigureView {
    pub id: EntityId,
    pub kind: FigureKind,
    pub pos: MapVec2,
    pub heading: MapVec2,
    pub tell: Tell,
    pub alert: Alert,
    pub visible: bool,
}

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

#[derive(Resource, Default)]
pub struct StagedTells(pub Option<Vec<FigureView>>);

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
    head: f32,
    placed: bool,
}

#[derive(Component)]
pub struct TellLabel(EntityId);

#[derive(Component)]
struct GlyphPart;
#[derive(Component)]
struct NotePart;

fn alert_colour(a: Alert) -> Color {
    match a {
        Alert::Curious => Color::srgb(0.98, 0.84, 0.30),
        Alert::Searching => Color::srgb(0.98, 0.58, 0.22),
        _ => Color::srgb(0.92, 0.22, 0.16),
    }
}

fn pick(id: EntityId, salt: u32, n: usize) -> usize {
    let h = id.0.wrapping_mul(0x9E37_79B9).rotate_left(7) ^ salt.wrapping_mul(0x85EB_CA6B);
    (h.wrapping_mul(0xC2B2_AE35) >> 8) as usize % n
}






fn spawn_figures(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
    registry: Res<crate::engine::ModelRegistry>,
    session: Res<Session>,
) {
    let world = session.sim().world();
    let people = &world.modules.humans;
    let mut all = figures(world);
    all.push(stage_stand_in(STAGE_HUMAN, FigureKind::Human));
    all.push(stage_stand_in(STAGE_DOG, FigureKind::Dog));
    for f in all {
        let start = Transform::from_translation(to_bevy(f.pos, session.sim().map().walking_height(f.pos)));
        let (id, size, head) = match f.kind {
            FigureKind::Human => {
                match people.humans.iter().find(|p| p.id == f.id).map(|p| &people.plan.residents[p.resident as usize]) {
                    Some(r) => (crate::models::person_model_id(r.look, r.age, r.height_m), r.height_m, r.height_m + 0.05),
                    None => ("human:resident".to_string(), 1.72, 1.77),
                }
            }
            FigureKind::Dog => {
                let l = people.pets.iter().find(|p| p.id == f.id).map_or(0.8, |p| people.plan.pets[p.pet as usize].length_m);
                ((if pick(f.id, 2, 2) == 0 { "pet:labrador" } else { "pet:terrier" }).to_string(), l, 0.95)
            }
            FigureKind::Cat => {
                let l = people.pets.iter().find(|p| p.id == f.id).map_or(0.46, |p| people.plan.pets[p.pet as usize].length_m);
                ((if pick(f.id, 3, 2) == 0 { "pet:tabby-cat" } else { "pet:black-cat" }).to_string(), l, 0.65)
            }
        };
        let mut cx = crate::engine::SpawnCx { commands: &mut commands, meshes: &mut meshes, mats: &mut mats };
        let Some(root) = registry.spawn(&mut cx, &id, size, start, &format!("{:?} {}", f.kind, f.id.0)) else {
            eprintln!("urban_life: no model '{id}'; {:?} {} will not be drawn", f.kind, f.id.0);
            continue;
        };
        commands.entity(root).insert((Visibility::Hidden, Figure { id: f.id, kind: f.kind, head, placed: false }));
        if f.kind == FigureKind::Human {
            commands.entity(root).insert(crate::models::PersonPose::default());
        }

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
    mut q: Query<(&mut Transform, &mut Visibility, &mut Figure, Option<&mut crate::models::Locomotion>, Option<&mut crate::models::PersonPose>)>,
    camera: Query<&Transform, (With<FollowCamera>, Without<Figure>)>,
) {
    let views = drawn(&session, &stage);
    let world = session.sim().world();
    let people = &world.modules.humans;
    let cam = camera.single().ok().map(|c| c.translation);
    let dt = time.delta_secs();
    for (mut t, mut vis, mut fig, loco, pose) in &mut q {
        let Some(v) = views.iter().find(|v| v.id == fig.id) else { continue };
        let life = people.humans.iter().find(|p| p.id == fig.id).map(|p| &p.life).or_else(|| people.pets.iter().find(|p| p.id == fig.id).map(|p| &p.life));
        if let (Some(l), Some(mut loco)) = (life, loco) {
            let k = if fig.kind == FigureKind::Human { 1.4 } else { 1.6 };
            loco.phase += l.speed * dt * 4.0;
            loco.pace = (l.speed / k).min(1.6);
            loco.sneak = 0.0;
        }
        if let (Some(l), Some(mut pose)) = (life, pose) {
            pose.sitting = matches!(l.posture, sim::humans::Posture::Sitting { .. });
            pose.head_yaw = l.head_deg.to_radians();
            pose.arms_up = matches!(l.reaction, sim::humans::Reaction::Shoo { .. });
        }
        let z = world.shared.bodies.get(&fig.id).map_or_else(|| session.sim().map().walking_height(v.pos), |b| b.z);
        let target = to_bevy(v.pos, z);
        if !fig.placed || target.distance(t.translation) > 6.0 {
            t.translation = target;
            fig.placed = true;
        } else {
            t.translation = t.translation.lerp(target, 1.0 - (-18.0 * dt).exp());
        }
        let want = Quat::from_rotation_y((-v.heading.x).atan2(v.heading.y));
        let secs = time.elapsed_secs();
        let (hop, roll, wobble) = match v.kind {
            FigureKind::Human => tells::body_motion(v.id, v.tell, secs),
            _ => match v.tell {
                Tell::Barking | Tell::Shouting => ((secs * 18.0).sin().abs() * 0.06, 0.0, 0.0),
                _ => (0.0, 0.0, 0.0),
            },
        };
        t.rotation = t.rotation.slerp(want, 1.0 - (-10.0 * dt).exp());
        t.rotation = Quat::from_rotation_y(wobble) * t.rotation * Quat::from_rotation_z(roll);
        t.translation.y = z + hop;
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

fn scenery_discs(session: &Session, cam: &Camera, cam_tf: &GlobalTransform) -> Vec<(Vec2, f32)> {
    use sim::map::PropKind;
    let eye = cam_tf.translation();
    let right = cam_tf.right().as_vec3();
    let mut out = Vec::new();
    for pr in &session.sim().map().props {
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

const NOTE_H: f32 = 28.0;
