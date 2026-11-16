//! Crew UI: the neighbourhood's own animals, meeting them, and seeing how much they trust you.
//! Reads the sim only; the keys (G share food, P promise) are in `input.rs`.
//!
//! * Every crew animal (mammals and birds of the local species) is drawn with its species' model at its
//!   real size, following its sim body; sleepers lie low at home, birds crossing open ground fly.
//! * A name tag floats over each animal within a short distance: `?` until you meet it, then its name,
//!   species and a trust bar.
//! * Top right (under the survival bars): your neighbourhood cred and tier, and the animals near you with
//!   trust, mood and what they are doing. Bottom centre: the `G share / P promise` prompt when someone is
//!   in reach, and a toast for each change of trust or cred with its cause.

#![allow(clippy::type_complexity)]

use bevy::prelude::*;
use sim::crew::{Activity, CredTier, SHARE_REACH_M};
use sim::map::Vec2 as MapVec2;
use sim::{EntityId, EventKind, World as SimWorld};

use super::style::*;
use crate::camera::FollowCamera;
use crate::geom::to_bevy;
use crate::models::{self, Locomotion, ModelKind};
use crate::session::Session;

pub struct CrewUiPlugin;

impl Plugin for CrewUiPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<CrewToast>()
            .add_systems(Startup, (spawn_figures, spawn_panels))
            .add_systems(Update, (sync_figures, update_tags, update_panels, update_toast).chain());
    }
}

/// Animals listed in the panel, and tags shown, within this many metres of the player.
const TAG_RANGE: f32 = 30.0;
const LIST_RANGE: f32 = 25.0;
const LIST_MAX: usize = 4;
/// Height birds fly at when crossing open ground.
const FLIGHT_HEIGHT: f32 = 2.5;

// ---------------------------------------------------------------------------------------------
// View model (pure functions of the sim world: unit-tested below)
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub struct CrewView {
    pub id: EntityId,
    pub name: String,
    pub species: String,
    pub species_id: String,
    pub length_m: f32,
    pub pos: MapVec2,
    pub heading: MapVec2,
    pub met: bool,
    pub trust: f32,
    pub activity: Activity,
    pub airborne: bool,
    pub awake: bool,
    pub trait_word: &'static str,
    /// Metres from the player.
    pub distance: f32,
}

/// Every crew animal, in id order.
pub fn crew_views(world: &SimWorld) -> Vec<CrewView> {
    let hour = world.shared.clock.hour();
    let me = world.shared.bodies.get(&world.shared.player).map(|b| b.pos).unwrap_or_default();
    world
        .modules
        .crew
        .animals
        .iter()
        .filter_map(|a| {
            let b = world.shared.bodies.get(&a.id)?;
            let def = a.def();
            Some(CrewView {
                id: a.id,
                name: a.name.clone(),
                species: def.name.clone(),
                species_id: def.id.clone(),
                length_m: def.length_cm / 100.0,
                pos: b.pos,
                heading: b.heading,
                met: a.met,
                trust: a.trust,
                activity: a.activity,
                airborne: a.airborne,
                awake: a.is_awake(hour),
                trait_word: a.personality.describe(),
                distance: ((b.pos.x - me.x).powi(2) + (b.pos.y - me.y).powi(2)).sqrt(),
            })
        })
        .collect()
}

/// Views within `range` of the player, nearest first, at most `max`.
pub fn nearby(views: &[CrewView], range: f32, max: usize) -> Vec<&CrewView> {
    let mut v: Vec<&CrewView> = views.iter().filter(|c| c.distance <= range).collect();
    v.sort_by(|a, b| a.distance.total_cmp(&b.distance).then(a.id.0.cmp(&b.id.0)));
    v.truncate(max);
    v
}

/// A word for how much an animal trusts you.
pub fn trust_word(trust: f32) -> &'static str {
    match trust {
        t if t < 0.15 => "wary",
        t if t < 0.35 => "warming up",
        t if t < 0.60 => "friendly",
        t if t < 0.80 => "trusting",
        _ => "devoted",
    }
}

/// `[#####-----]` for a `0..=1` value.
pub fn trust_bar(trust: f32) -> String {
    let n = (trust.clamp(0.0, 1.0) * 10.0).round() as usize;
    format!("[{}{}]", "#".repeat(n), "-".repeat(10 - n))
}

/// The name tag text over an animal.
pub fn tag_text(v: &CrewView) -> String {
    if v.met {
        format!("{} the {}  {}", v.name, v.species.to_lowercase(), trust_bar(v.trust))
    } else {
        format!("? {}", v.species.to_lowercase())
    }
}

/// One panel line for a nearby animal.
pub fn list_line(v: &CrewView) -> String {
    let doing = if v.awake || v.activity != Activity::Resting { v.activity.name() } else { "asleep" };
    if v.met {
        format!("{} the {} ({}): {} {} {:.0}%, {}", v.name, v.species.to_lowercase(), v.trait_word, trust_bar(v.trust), trust_word(v.trust), v.trust * 100.0, doing)
    } else {
        format!("a {}, {} ({:.0} m)", v.species.to_lowercase(), doing, v.distance)
    }
}

/// The cred line.
pub fn cred_line(world: &SimWorld) -> String {
    let c = &world.modules.crew;
    format!("Neighbourhood cred {:.0}  ({})", c.cred, CredTier::of(c.cred).name())
}

/// The prompt when someone is in reach.
pub fn prompt(world: &SimWorld) -> Option<String> {
    let me = world.shared.bodies.get(&world.shared.player)?.pos;
    let a = world.modules.crew.nearest(&world.shared, me, SHARE_REACH_M)?;
    let carried = match world.modules.crew.carried {
        Some((k, n)) if n > 0 => format!("carrying {} x {}", n, k.name()),
        _ => "no food to share".to_string(),
    };
    Some(format!("G share food    P promise    with {} ({})", a.name, carried))
}

/// A toast for journal events about crew, cred and trust.
pub fn event_note(world: &SimWorld, kind: &EventKind) -> Option<String> {
    let name = |id: &EntityId| world.modules.crew.animal(*id).map_or("someone".to_string(), |a| a.name.clone());
    match kind {
        EventKind::CrewMet { who } => {
            let a = world.modules.crew.animal(*who)?;
            Some(format!("You met {} the {}.", a.name, a.def().name.to_lowercase()))
        }
        EventKind::TrustChanged { who, delta, cause, .. } => Some(format!(
            "{} {} you {}: {}.",
            name(who),
            "trusts",
            if *delta >= 0.0 { "more" } else { "less" },
            cause.name()
        )),
        EventKind::CredChanged { delta, cause, .. } => {
            Some(format!("Neighbourhood cred {}{:.1}: {}.", if *delta >= 0.0 { "+" } else { "" }, delta, cause.name()))
        }
        EventKind::ShareFailed { why } => Some(why.note().to_string()),
        EventKind::PromiseMade { who, due_day } => {
            Some(format!("You promised {} food by day {}. Keep it: bring something and press G.", name(who), due_day))
        }
        _ => None,
    }
}

// ---------------------------------------------------------------------------------------------
// Figures
// ---------------------------------------------------------------------------------------------

#[derive(Component)]
struct CrewFigure {
    id: EntityId,
    last: Vec3,
    stride: f32,
    placed: bool,
    head: f32,
}

#[derive(Component)]
struct CrewTag(EntityId);

fn spawn_figures(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
    session: Res<Session>,
) {
    for v in crew_views(session.sim().world()) {
        let at = Transform::from_translation(to_bevy(v.pos, 0.0));
        let Some(root) =
            models::spawn_model(&mut commands, &mut meshes, &mut mats, ModelKind::Species(&v.species_id), v.length_m, at, &format!("crew {}", v.name))
        else {
            eprintln!("pest_heist: no model for crew species '{}'; {} will not be drawn", v.species_id, v.name);
            continue;
        };
        commands.entity(root).insert(CrewFigure {
            id: v.id,
            last: at.translation,
            stride: 3.0 / v.length_m.max(0.15),
            placed: false,
            head: v.length_m.max(0.3) * 0.6 + 0.3,
        });
        commands
            .spawn((Node { position_type: PositionType::Absolute, ..default() }, Visibility::Hidden, CrewTag(v.id)))
            .with_children(|p| {
                p.spawn((Text::new(""), text(SMALL_SIZE, INK)));
            });
    }
}

fn sync_figures(
    session: Res<Session>,
    time: Res<Time>,
    mut q: Query<(&mut Transform, &mut CrewFigure, &mut Locomotion, &mut Visibility)>,
    camera: Query<&Transform, (With<FollowCamera>, Without<CrewFigure>)>,
) {
    let views = crew_views(session.sim().world());
    let cam = camera.single().ok().map(|c| c.translation);
    let dt = time.delta_secs().max(1e-4);
    for (mut t, mut f, mut loco, mut vis) in &mut q {
        let Some(v) = views.iter().find(|v| v.id == f.id) else { continue };
        let lift = if v.airborne { FLIGHT_HEIGHT } else { 0.0 };
        let target = to_bevy(v.pos, lift);
        if !f.placed || target.distance(t.translation) > 8.0 {
            t.translation = target;
            f.placed = true;
        } else {
            t.translation = t.translation.lerp(target, 1.0 - (-14.0 * dt).exp());
        }
        let speed = Vec3::new(t.translation.x - f.last.x, 0.0, t.translation.z - f.last.z).length() / dt;
        f.last = t.translation;
        let want = Quat::from_rotation_y((-v.heading.x).atan2(v.heading.y));
        t.rotation = t.rotation.slerp(want, 1.0 - (-10.0 * dt).exp());
        let moving = (speed / 2.5).clamp(0.0, 2.0);
        loco.pace += (moving - loco.pace) * (1.0 - (-10.0 * dt).exp());
        let low = if v.activity == Activity::Resting { 1.0 } else { 0.0 };
        loco.sneak += (low - loco.sneak) * (1.0 - (-6.0 * dt).exp());
        loco.phase += speed * f.stride * dt;
        loco.flying = v.airborne;
        // Beyond the fog nobody can be seen anyway: skip the draw.
        let near = cam.is_none_or(|c| c.distance_squared(t.translation) < 90.0 * 90.0);
        *vis = if near { Visibility::Inherited } else { Visibility::Hidden };
    }
}

fn update_tags(
    session: Res<Session>,
    figs: Query<(&Transform, &CrewFigure), Without<CrewTag>>,
    mut tags: Query<(&mut Node, &mut Visibility, &Children, &CrewTag)>,
    mut texts: Query<&mut Text>,
    camera: Query<(&Camera, &GlobalTransform), With<FollowCamera>>,
) {
    let views = crew_views(session.sim().world());
    let cam = camera.single().ok();
    for (mut node, mut vis, children, tag) in &mut tags {
        let (Some(v), Some((ft, fig))) = (views.iter().find(|v| v.id == tag.0), figs.iter().find(|(_, f)| f.id == tag.0)) else { continue };
        let screen = cam.and_then(|(c, g)| c.world_to_viewport(g, ft.translation + Vec3::Y * (fig.head + 0.4)).ok());
        match (v.distance <= TAG_RANGE, screen) {
            (true, Some(p)) => {
                *vis = Visibility::Inherited;
                node.left = Val::Px(p.x - 40.0);
                node.top = Val::Px(p.y - 12.0);
                for child in children.iter() {
                    if let Ok(mut tx) = texts.get_mut(child) {
                        **tx = tag_text(v);
                    }
                }
            }
            _ => *vis = Visibility::Hidden,
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Panels
// ---------------------------------------------------------------------------------------------

#[derive(Component)]
struct CredText;
#[derive(Component)]
struct ListText;
#[derive(Component)]
struct PromptPanel;
#[derive(Component)]
struct PromptText;
#[derive(Component)]
struct ToastPanel;
#[derive(Component)]
struct ToastText;

#[derive(Resource, Default)]
struct CrewToast {
    seen: usize,
    note: Option<(String, f32)>,
}

fn spawn_panels(mut commands: Commands) {
    commands
        .spawn((Node { right: Val::Px(16.0), top: Val::Px(330.0), width: Val::Px(420.0), ..panel() }, BackgroundColor(PANEL_BG), panel_border()))
        .with_children(|p| {
            p.spawn((Text::new(""), text(TEXT_SIZE, INK), CredText));
            p.spawn((Text::new(""), text(SMALL_SIZE, INK_DIM), ListText));
        });
    commands
        .spawn((
            Node { left: Val::Percent(50.0), bottom: Val::Px(110.0), margin: UiRect::left(Val::Px(-260.0)), width: Val::Px(520.0), ..panel() },
            BackgroundColor(PANEL_BG),
            panel_border(),
            Visibility::Hidden,
            PromptPanel,
        ))
        .with_children(|p| {
            p.spawn((Text::new(""), text(SMALL_SIZE + 2.0, INK), PromptText));
        });
    commands
        .spawn((
            Node { left: Val::Percent(50.0), bottom: Val::Px(180.0), margin: UiRect::left(Val::Px(-260.0)), width: Val::Px(520.0), ..panel() },
            BackgroundColor(PANEL_BG),
            panel_border(),
            Visibility::Hidden,
            ToastPanel,
        ))
        .with_children(|p| {
            p.spawn((Text::new(""), text(SMALL_SIZE + 2.0, INK), ToastText));
        });
}

fn update_panels(
    session: Res<Session>,
    mut cred: Query<&mut Text, (With<CredText>, Without<ListText>, Without<PromptText>)>,
    mut list: Query<&mut Text, (With<ListText>, Without<CredText>, Without<PromptText>)>,
    mut prompt_text: Query<&mut Text, (With<PromptText>, Without<CredText>, Without<ListText>)>,
    mut prompt_vis: Query<&mut Visibility, With<PromptPanel>>,
) {
    let w = session.sim().world();
    if let Ok(mut t) = cred.single_mut() {
        **t = cred_line(w);
    }
    let views = crew_views(w);
    let near = nearby(&views, LIST_RANGE, LIST_MAX);
    if let Ok(mut t) = list.single_mut() {
        **t = if near.is_empty() {
            "No animals nearby. Look for them at dusk and dawn.".to_string()
        } else {
            near.iter().map(|v| list_line(v)).collect::<Vec<_>>().join("\n")
        };
    }
    let p = if session.is_over() { None } else { prompt(w) };
    if let Ok(mut v) = prompt_vis.single_mut() {
        *v = if p.is_some() { Visibility::Inherited } else { Visibility::Hidden };
    }
    if let Ok(mut t) = prompt_text.single_mut() {
        **t = p.unwrap_or_default();
    }
}

fn update_toast(
    session: Res<Session>,
    time: Res<Time>,
    mut toast: ResMut<CrewToast>,
    mut text_q: Query<&mut Text, With<ToastText>>,
    mut vis: Query<&mut Visibility, With<ToastPanel>>,
) {
    let w = session.sim().world();
    let now = time.elapsed_secs();
    let start = toast.seen.min(w.shared.journal.len());
    for e in &w.shared.journal[start..] {
        if let Some(n) = event_note(w, &e.kind) {
            toast.note = Some((n, now + 5.0));
        }
    }
    toast.seen = w.shared.journal.len();
    let shown = toast.note.as_ref().filter(|(_, until)| now < *until).map(|(n, _)| n.clone());
    if let Ok(mut v) = vis.single_mut() {
        *v = if shown.is_some() { Visibility::Inherited } else { Visibility::Hidden };
    }
    if let Ok(mut t) = text_q.single_mut() {
        **t = shown.unwrap_or_default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim::species::Species;
    use sim::{Command, Sim, SimConfig};

    fn sim() -> Sim {
        Sim::new(SimConfig { seed: 4, species: Species::Raccoon }, sim::map::test_map()).unwrap()
    }

    #[test]
    fn every_crew_animal_has_a_view_and_a_model() {
        let s = sim();
        let views = crew_views(s.world());
        assert_eq!(views.len(), s.world().modules.crew.animals.len());
        assert!(!views.is_empty());
        for v in &views {
            assert!(models::species_has_model(&v.species_id), "{} has no model", v.species_id);
            assert!(!v.met, "nobody is met at the start");
            assert!(tag_text(v).starts_with("? "));
        }
    }

    #[test]
    fn bars_and_words_follow_trust() {
        assert_eq!(trust_bar(0.0), "[----------]");
        assert_eq!(trust_bar(1.0), "[##########]");
        assert_eq!(trust_bar(0.5), "[#####-----]");
        assert_eq!(trust_word(0.05), "wary");
        assert_eq!(trust_word(0.9), "devoted");
        assert_eq!(trust_bar(7.0), trust_bar(1.0), "out-of-range trust is clamped");
    }

    /// Walk the player straight at the nearest awake animal until they meet (or give up).
    fn walk_to_meet(s: &mut Sim) -> bool {
        for _ in 0..4000 {
            let w = s.world();
            if w.shared.journal.iter().any(|e| matches!(e.kind, EventKind::CrewMet { .. })) {
                return true;
            }
            let me = w.shared.bodies[&w.shared.player].pos;
            let Some(v) = crew_views(w).into_iter().filter(|v| v.awake).min_by(|a, b| a.distance.total_cmp(&b.distance)) else {
                return false;
            };
            let (dx, dy) = (v.pos.x - me.x, v.pos.y - me.y);
            let l = (dx * dx + dy * dy).sqrt().max(1e-3);
            let cmd = Command::Move { x: (dx / l * 1000.0) as i16, y: (dy / l * 1000.0) as i16, gait: sim::Gait::Run };
            if s.step(&[cmd]).is_err() {
                return false;
            }
        }
        false
    }

    #[test]
    fn the_player_can_meet_animals_and_see_them_in_the_views() {
        // Deterministic: the first seed in which a straight walk reaches an animal.
        let mut met = None;
        for seed in 1..40 {
            let mut s = Sim::new(SimConfig { seed, species: Species::Raccoon }, sim::map::test_map()).unwrap();
            if walk_to_meet(&mut s) {
                met = Some(s);
                break;
            }
        }
        let s = met.expect("some seed lets the player walk up to an animal");
        let w = s.world();
        let views = crew_views(w);
        let v = views.iter().find(|v| v.met).expect("a met animal");
        assert!(tag_text(v).contains(&v.name) && tag_text(v).contains('['), "tag shows name and trust bar");
        assert!(list_line(v).contains('%'));
        let note = w.shared.journal.iter().find_map(|e| event_note(w, &e.kind)).expect("a meeting toast");
        assert!(note.starts_with("You met "), "{note}");
        assert!(cred_line(w).contains("cred"));
        assert!(nearby(&views, LIST_RANGE, LIST_MAX).iter().any(|n| n.id == v.id));
    }

    #[test]
    fn trust_changes_become_readable_toasts() {
        let s = sim();
        let w = s.world();
        let id = w.modules.crew.animals[0].id;
        let up = EventKind::TrustChanged { who: id, delta: 0.1, now: 0.3, cause: sim::crew::CrewCause::Helped };
        let down = EventKind::TrustChanged { who: id, delta: -0.1, now: 0.2, cause: sim::crew::CrewCause::Abandoned };
        assert!(event_note(w, &up).unwrap().contains("more"));
        assert!(event_note(w, &down).unwrap().contains("less"));
        assert!(event_note(w, &EventKind::CredChanged { delta: -3.0, now: 5.0, cause: sim::crew::CrewCause::Caught }).unwrap().contains("-3.0"));
        assert!(event_note(w, &EventKind::ShareFailed { why: sim::crew::ShareFailure::NobodyNear }).is_some());
    }
}
