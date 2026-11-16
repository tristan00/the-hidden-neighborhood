//! Survival UI: needs bars, ailments, den status, the season counter, glowing food and water, the
//! "F: eat" prompt, and the cards for resting, capture and the end of the run. Reads the sim only.
//!
//! * Top right: Fed / Watered / Rested / Warm / Health bars (full = good), the ailments you carry with a
//!   hand-written note each, whether you are standing in a den, and the day of the season.
//! * Green glints float over food you can eat, blue over water, within a short walk; the panel names the
//!   nearest of each and which way it lies, so a new player can find both.
//! * Bottom centre: `F  eat from the bin` when a source is in reach (or why not).
//! * Cards: the den summary after sleeping, the capture card, and the final summary when the run ends.

use bevy::prelude::*;
use sim::map::{MapData, Vec2 as MapVec2};
use sim::survival::{Ailment, CaptureCause, RunOutcome, SurvivalState, UseTarget};
use sim::{EventKind, Rules, World as SimWorld};

use super::style::*;
use crate::geom::to_bevy;
use crate::session::Session;

pub struct SurvivalUiPlugin;

impl Plugin for SurvivalUiPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Cards>()
            .add_systems(Startup, (spawn_panels, spawn_markers))
            .add_systems(Update, (update_panels, update_markers, update_cards).chain());
    }
}

/// How far (metres) a glint is shown.
const GLINT_RANGE: f32 = 38.0;
/// At most this many glints are drawn at once.
const MAX_GLINTS: usize = 24;

// ---------------------------------------------------------------------------------------------
// View model (pure functions of the sim world: unit-tested below)
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bar {
    Fed,
    Watered,
    Rested,
    Warm,
    Health,
}

impl Bar {
    const ALL: [Bar; 5] = [Bar::Fed, Bar::Watered, Bar::Rested, Bar::Warm, Bar::Health];
    pub fn label(self) -> &'static str {
        match self {
            Bar::Fed => "Fed",
            Bar::Watered => "Watered",
            Bar::Rested => "Rested",
            Bar::Warm => "Warm",
            Bar::Health => "Health",
        }
    }
}

/// How full a bar is, `0..=1`, full = good for every bar.
pub fn bar_level(s: &SurvivalState, bar: Bar) -> f32 {
    match bar {
        Bar::Fed => 1.0 - s.hunger,
        Bar::Watered => 1.0 - s.thirst,
        Bar::Rested => 1.0 - s.fatigue,
        Bar::Warm => s.warmth,
        Bar::Health => s.health,
    }
}

/// A word for how bad a bar is, empty when it is fine.
pub fn bar_word(level: f32, bar: Bar) -> &'static str {
    match (level, bar) {
        (l, Bar::Fed) if l < 0.1 => "starving",
        (l, Bar::Watered) if l < 0.1 => "parched",
        (l, Bar::Rested) if l < 0.15 => "exhausted",
        (l, Bar::Warm) if l < 0.15 => "freezing",
        (l, Bar::Health) if l < 0.4 => "badly hurt",
        (l, Bar::Fed) if l < 0.4 => "hungry",
        (l, Bar::Watered) if l < 0.4 => "thirsty",
        (l, Bar::Rested) if l < 0.4 => "tired",
        (l, Bar::Warm) if l < 0.4 => "cold",
        _ => "",
    }
}

pub fn bar_colour(level: f32) -> Color {
    if level < 0.25 {
        Color::srgb(0.9, 0.3, 0.25)
    } else if level < 0.5 {
        Color::srgb(0.95, 0.7, 0.3)
    } else {
        Color::srgb(0.55, 0.78, 0.4)
    }
}

/// Eight-way compass word for the direction from `from` to `to` (sim y is north).
pub fn compass(from: MapVec2, to: MapVec2) -> &'static str {
    let (dx, dy) = (to.x - from.x, to.y - from.y);
    let a = dy.atan2(dx).to_degrees().rem_euclid(360.0);
    const NAMES: [&str; 8] = ["east", "north-east", "north", "north-west", "west", "south-west", "south", "south-east"];
    NAMES[(((a + 22.5) / 45.0) as usize) % 8]
}

/// "bin, 14 m north-east" for the nearest usable source, if any.
pub fn nearest_hint(world: &SimWorld, map: &MapData, rules: &Rules) -> (Option<String>, Option<String>) {
    let me = world.shared.bodies[&world.shared.player].pos;
    let s = &world.modules.survival;
    let food = s
        .food
        .iter()
        .filter(|f| f.stock > 0 && rules.can_eat(f.kind))
        .map(|f| (f.reach_distance(me), f.kind.name(), f.pos))
        .min_by(|a, b| a.0.total_cmp(&b.0));
    let water = s
        .water
        .iter()
        .filter(|w| w.stock > 0)
        .map(|w| (w.reach_distance(map, me), w.kind.name(), w.pos))
        .min_by(|a, b| a.0.total_cmp(&b.0));
    let fmt = |x: Option<(f32, &str, MapVec2)>| {
        x.map(|(d, name, pos)| {
            if d < 2.5 {
                format!("{name}, right here")
            } else {
                format!("{name}, {:.0} m {}", d, compass(me, pos))
            }
        })
    };
    (fmt(food), fmt(water))
}

/// The line on the prompt: what `F` would do, or why it would do nothing.
pub fn use_prompt(world: &SimWorld, map: &MapData, rules: &Rules) -> Option<String> {
    let me = world.shared.bodies[&world.shared.player].pos;
    match world.modules.survival.preview_use(map, rules, me) {
        Ok(UseTarget::Food(k)) => Some(format!("F  eat from the {}", k.name())),
        Ok(UseTarget::Water(k)) => Some(format!("F  drink from the {}", k.name())),
        Err(sim::survival::UseFailure::NothingNearby) => None,
        Err(why) => Some(why.note()),
    }
}

/// Lines for the ailments panel: `"limp: a sore leg ..."`.
pub fn ailment_lines(s: &SurvivalState) -> Vec<String> {
    s.ailments.iter().map(|a| format!("{}: {}", a.kind.name(), a.kind.note())).collect()
}

pub fn den_line(s: &SurvivalState) -> String {
    match s.den {
        Some(d) => format!("In a den ({d:?}): safe to rest. Enter sleeps until dusk."),
        None => "No den here. Sleeping in the open is not safe.".to_string(),
    }
}

pub fn season_line(world: &SimWorld, rules: &Rules) -> String {
    format!("Night {} of {}", world.shared.clock.day.min(rules.tuning.season_days), rules.tuning.season_days)
}

pub fn rest_card(r: &sim::survival::RestSummary) -> String {
    let pct = |x: f32| (x * 100.0).round() as i32;
    let place = match (r.safe, r.den) {
        (true, Some(d)) => format!("safe in your {d:?} den"),
        _ => "in the open, uneasy".to_string(),
    };
    let mut s = format!("Slept {:.0} hours {place} (night {} to night {}).\n", r.hours, r.from_day, r.to_day);
    s += &format!(
        "Health {}% -> {}%   Fed {}%   Watered {}%   Rested {}%   Warm {}%\n",
        pct(r.health_before),
        pct(r.health_after),
        pct(1.0 - r.hunger),
        pct(1.0 - r.thirst),
        pct(1.0 - r.fatigue),
        pct(r.warmth)
    );
    if !r.cleared.is_empty() {
        s += &format!("Shook off: {}.\n", r.cleared.iter().map(|a| a.name()).collect::<Vec<_>>().join(", "));
    }
    if r.ailments.is_empty() {
        s += "No ailments.";
    } else {
        s += &format!("Still ailing: {}.", r.ailments.iter().map(|a| a.name()).collect::<Vec<_>>().join(", "));
    }
    if !r.safe {
        s += "\nNo healing out here. Find a den (a drain, a shed, a hollow tree).";
    }
    s
}

pub fn capture_card(cause: CaptureCause, days: u32) -> String {
    format!(
        "Caught by {}. You wake {days} days later in a bin, sore and hungry.\n\
         The crew has drifted and the neighbourhood is watching more closely.\n\
         One more capture while badly hurt would be the end.",
        cause.name()
    )
}

pub fn end_card(s: &sim::survival::RunSummary, rules: &Rules) -> String {
    let head = match s.outcome {
        RunOutcome::Takeover => "The street is yours. The last holdouts have gone and the neighbourhood is going back to nature.".to_string(),
        RunOutcome::SeasonComplete => format!("The season is over. You lived through all {} nights.", rules.tuning.season_days),
        RunOutcome::Died(c) => format!("The run is over. You {} on night {}.", c.note(), s.day),
    };
    let ails = if s.ailments.is_empty() {
        "none".to_string()
    } else {
        s.ailments.iter().map(|a: &Ailment| a.name()).collect::<Vec<_>>().join(", ")
    };
    format!("{head}\nCaptures: {}   Ailments at the end: {ails}\nEsc to quit (the action log is saved).", s.captures)
}

// ---------------------------------------------------------------------------------------------
// Bevy systems
// ---------------------------------------------------------------------------------------------

#[derive(Component)]
struct BarFill(Bar);
#[derive(Component)]
struct BarWord(Bar);
#[derive(Component)]
struct AilmentText;
#[derive(Component)]
struct DenText;
#[derive(Component)]
struct SeasonText;
#[derive(Component)]
struct FoodHint;
#[derive(Component)]
struct WaterHint;
#[derive(Component)]
struct PromptText;
#[derive(Component)]
struct PromptPanel;
#[derive(Component)]
struct CardText;
#[derive(Component)]
struct CardPanel;
#[derive(Component)]
struct ToastText;
#[derive(Component)]
struct ToastPanel;

/// Cards and toasts raised by journal events.
#[derive(Resource, Default)]
struct Cards {
    seen: usize,
    /// Journal index just after the last den card: what the humans changed is listed from here.
    since: usize,
    card: Option<(String, f32)>,
    /// The final card never expires.
    final_card: Option<String>,
    toast: Option<(String, f32)>,
}

fn spawn_panels(mut commands: Commands) {
    commands
        .spawn((Node { right: Val::Px(16.0), top: Val::Px(16.0), width: Val::Px(300.0), ..panel() }, BackgroundColor(PANEL_BG), panel_border()))
        .with_children(|p| {
            p.spawn((Text::new(""), text(TEXT_SIZE, INK), SeasonText));
            for bar in Bar::ALL {
                p.spawn(Node { flex_direction: FlexDirection::Row, align_items: AlignItems::Center, column_gap: Val::Px(8.0), ..default() })
                    .with_children(|row| {
                        row.spawn((Node { width: Val::Px(66.0), ..default() },)).with_children(|c| {
                            c.spawn((Text::new(bar.label()), text(SMALL_SIZE, INK_DIM)));
                        });
                        row.spawn((Node { width: Val::Px(110.0), height: Val::Px(10.0), ..default() }, BackgroundColor(Color::srgba(1.0, 1.0, 1.0, 0.12))))
                            .with_children(|track| {
                                track.spawn((
                                    Node { width: Val::Percent(100.0), height: Val::Percent(100.0), ..default() },
                                    BackgroundColor(bar_colour(1.0)),
                                    BarFill(bar),
                                ));
                            });
                        row.spawn((Text::new(""), text(SMALL_SIZE, WARN), BarWord(bar)));
                    });
            }
            p.spawn((Text::new(""), text(SMALL_SIZE, WARN), AilmentText));
            p.spawn((Text::new(""), text(SMALL_SIZE, INK_DIM), DenText));
            p.spawn((Text::new(""), text(SMALL_SIZE, INK_DIM), FoodHint));
            p.spawn((Text::new(""), text(SMALL_SIZE, INK_DIM), WaterHint));
        });
    // The "F  eat" prompt, bottom centre.
    commands
        .spawn((
            Node { left: Val::Percent(50.0), bottom: Val::Px(70.0), margin: UiRect::left(Val::Px(-190.0)), width: Val::Px(380.0), ..panel() },
            BackgroundColor(PANEL_BG),
            panel_border(),
            Visibility::Hidden,
            PromptPanel,
        ))
        .with_children(|p| {
            p.spawn((Text::new(""), text(TEXT_SIZE, INK), PromptText));
        });
    // A one-line toast above it for what just happened.
    commands
        .spawn((
            Node { left: Val::Percent(50.0), bottom: Val::Px(130.0), margin: UiRect::left(Val::Px(-230.0)), width: Val::Px(460.0), ..panel() },
            BackgroundColor(PANEL_BG),
            panel_border(),
            Visibility::Hidden,
            ToastPanel,
        ))
        .with_children(|p| {
            p.spawn((Text::new(""), text(SMALL_SIZE + 2.0, INK), ToastText));
        });
    // The big card: den summary, capture, end of run.
    commands
        .spawn((
            Node { left: Val::Percent(50.0), top: Val::Px(190.0), margin: UiRect::left(Val::Px(-270.0)), width: Val::Px(540.0), ..panel() },
            BackgroundColor(Color::srgba(0.10, 0.07, 0.05, 0.92)),
            panel_border(),
            Visibility::Hidden,
            CardPanel,
        ))
        .with_children(|p| {
            p.spawn((Text::new(""), text(TEXT_SIZE, INK), CardText));
        });
}

#[allow(clippy::type_complexity)]
fn update_panels(
    session: Res<Session>,
    mut fills: Query<(&mut Node, &mut BackgroundColor, &BarFill)>,
    mut words: Query<(&mut Text, &BarWord), (Without<AilmentText>, Without<DenText>, Without<SeasonText>, Without<FoodHint>, Without<WaterHint>, Without<PromptText>)>,
    mut texts: ParamSet<(
        Query<&mut Text, With<AilmentText>>,
        Query<&mut Text, With<DenText>>,
        Query<&mut Text, With<SeasonText>>,
        Query<&mut Text, With<FoodHint>>,
        Query<&mut Text, With<WaterHint>>,
        Query<&mut Text, With<PromptText>>,
    )>,
    mut prompt: Query<&mut Visibility, With<PromptPanel>>,
) {
    let sim = session.sim();
    let (w, map, rules) = (sim.world(), sim.map(), sim.rules());
    let s = &w.modules.survival;
    for (mut node, mut bg, f) in &mut fills {
        let l = bar_level(s, f.0).clamp(0.0, 1.0);
        node.width = Val::Percent(l * 100.0);
        bg.0 = bar_colour(l);
    }
    for (mut t, b) in &mut words {
        **t = bar_word(bar_level(s, b.0), b.0).to_string();
    }
    let ails = ailment_lines(s);
    set_text(&mut texts.p0(), if ails.is_empty() { String::new() } else { ails.join("\n") });
    set_text(&mut texts.p1(), den_line(s));
    set_text(&mut texts.p2(), season_line(w, rules));
    let (food, water) = nearest_hint(w, map, rules);
    set_text(&mut texts.p3(), format!("Food: {}", food.unwrap_or_else(|| "none left tonight".into())));
    set_text(&mut texts.p4(), format!("Water: {}", water.unwrap_or_else(|| "none nearby".into())));
    let p = if session.is_over() { None } else { use_prompt(w, map, rules) };
    if let Ok(mut vis) = prompt.single_mut() {
        *vis = if p.is_some() { Visibility::Inherited } else { Visibility::Hidden };
    }
    set_text(&mut texts.p5(), p.unwrap_or_default());
}

fn set_text<F: bevy::ecs::query::QueryFilter>(q: &mut Query<&mut Text, F>, v: String) {
    if let Ok(mut t) = q.single_mut() {
        **t = v;
    }
}

#[derive(Component)]
struct Glint {
    food: bool,
    index: usize,
}

#[derive(Resource)]
struct GlintMaterials {
    food: Handle<StandardMaterial>,
    water: Handle<StandardMaterial>,
}

fn spawn_markers(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>, mut mats: ResMut<Assets<StandardMaterial>>, session: Res<Session>) {
    let glow = |mats: &mut Assets<StandardMaterial>, c: Color, e: LinearRgba| {
        mats.add(StandardMaterial { base_color: c, emissive: e, unlit: true, ..default() })
    };
    let gm = GlintMaterials {
        food: glow(&mut mats, Color::srgb(0.6, 1.0, 0.45), LinearRgba::rgb(1.5, 4.0, 0.8)),
        water: glow(&mut mats, Color::srgb(0.45, 0.75, 1.0), LinearRgba::rgb(0.6, 2.2, 4.5)),
    };
    let mesh = meshes.add(Cuboid::new(0.2, 0.2, 0.2));
    let s = &session.sim().world().modules.survival;
    for (i, f) in s.food.iter().enumerate() {
        commands.spawn((
            Mesh3d(mesh.clone()),
            MeshMaterial3d(gm.food.clone()),
            Transform::from_translation(to_bevy(f.pos, 1.4)),
            Visibility::Hidden,
            Glint { food: true, index: i },
        ));
    }
    for (i, wtr) in s.water.iter().enumerate() {
        commands.spawn((
            Mesh3d(mesh.clone()),
            MeshMaterial3d(gm.water.clone()),
            Transform::from_translation(to_bevy(wtr.pos, 1.4)),
            Visibility::Hidden,
            Glint { food: false, index: i },
        ));
    }
    commands.insert_resource(gm);
}

fn update_markers(session: Res<Session>, time: Res<Time>, mut q: Query<(&mut Transform, &mut Visibility, &Glint)>) {
    let sim = session.sim();
    let (w, map, rules) = (sim.world(), sim.map(), sim.rules());
    let s = &w.modules.survival;
    let me = w.shared.bodies[&w.shared.player].pos;
    let t = time.elapsed_secs();
    let probe = |g: &Glint| {
        if g.food {
            let f = &s.food[g.index];
            (f.stock > 0 && rules.can_eat(f.kind), f.pos, f.reach_distance(me))
        } else {
            let wt = &s.water[g.index];
            (wt.stock > 0, wt.pos, wt.reach_distance(map, me))
        }
    };
    // A bin-lined street has hundreds of sources in range; only the nearest few glint, which keeps
    // the draw calls down and the glow meaningful ("what can I reach next").
    let mut near: Vec<f32> = q.iter().map(|(_, _, g)| probe(g)).filter(|(shown, _, d)| *shown && *d <= GLINT_RANGE).map(|(_, _, d)| d).collect();
    near.sort_by(f32::total_cmp);
    let cutoff = near.get(MAX_GLINTS - 1).copied().unwrap_or(GLINT_RANGE);
    for (mut tf, mut vis, g) in &mut q {
        let (shown, pos, dist) = probe(g);
        *vis = if shown && dist <= GLINT_RANGE && dist <= cutoff { Visibility::Inherited } else { Visibility::Hidden };
        if shown {
            let base = to_bevy(pos, 1.4);
            tf.translation = base + Vec3::Y * ((t * 2.0 + g.index as f32).sin() * 0.1);
            tf.rotation = Quat::from_rotation_y(t * 1.5) * Quat::from_rotation_z(std::f32::consts::FRAC_PI_4);
        }
    }
}

#[allow(clippy::type_complexity)]
fn update_cards(
    session: Res<Session>,
    time: Res<Time>,
    mut cards: ResMut<Cards>,
    mut card_text: Query<&mut Text, (With<CardText>, Without<ToastText>)>,
    mut toast_text: Query<&mut Text, (With<ToastText>, Without<CardText>)>,
    mut vis: ParamSet<(Query<&mut Visibility, With<CardPanel>>, Query<&mut Visibility, With<ToastPanel>>)>,
) {
    let sim = session.sim();
    let w = sim.world();
    let rules = sim.rules();
    let now = time.elapsed_secs();
    let start = cards.seen.min(w.shared.journal.len());
    for (i, e) in w.shared.journal.iter().enumerate().skip(start) {
        match &e.kind {
            EventKind::Ate { kind } => cards.toast = Some((format!("You ate at the {}.", kind.name()), now + 4.0)),
            EventKind::Drank { kind } => cards.toast = Some((format!("You drank from the {}.", kind.name()), now + 4.0)),
            EventKind::UseFailed { why } => cards.toast = Some((why.note(), now + 4.0)),
            EventKind::ExposureWarning { stage } => cards.toast = Some((stage.note().to_string(), now + 7.0)),
            EventKind::AilmentGained { ailment } => {
                cards.toast = Some((format!("You have {}: {}.", ailment.name(), ailment.note()), now + 6.0))
            }
            EventKind::AilmentCleared { ailment } => cards.toast = Some((format!("The {} has passed.", ailment.name()), now + 5.0)),
            EventKind::Rested(r) => {
                let mut card = rest_card(r);
                card += &format!("

{}", super::changes::changes_text(&w.shared.journal[cards.since.min(i)..i]));
                cards.card = Some((card, now + 20.0));
                cards.since = i + 1;
            }
            EventKind::Captured { cause, days, .. } => cards.card = Some((capture_card(*cause, *days), now + 20.0)),
            EventKind::RunEnded(summary) => {
                let mut card = end_card(summary, rules);
                if let Some(note) = sim::sabotage::epilogue::ending_note(sim) {
                    card += &format!("
{note}");
                }
                cards.final_card = Some(card)
            }
            _ => {}
        }
    }
    cards.seen = w.shared.journal.len();

    let card = match (&cards.final_card, &cards.card) {
        (Some(f), _) => Some(f.clone()),
        (None, Some((c, until))) if now < *until => Some(c.clone()),
        _ => None,
    };
    if let Ok(mut v) = vis.p0().single_mut() {
        *v = if card.is_some() { Visibility::Inherited } else { Visibility::Hidden };
    }
    if let Ok(mut t) = card_text.single_mut() {
        **t = card.unwrap_or_default();
    }
    let toast = cards.toast.as_ref().filter(|(_, until)| now < *until).map(|(m, _)| m.clone());
    if let Ok(mut v) = vis.p1().single_mut() {
        *v = if toast.is_some() { Visibility::Inherited } else { Visibility::Hidden };
    }
    if let Ok(mut t) = toast_text.single_mut() {
        **t = toast.unwrap_or_default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim::species::Species;
    use sim::{Command, Sim, SimConfig};

    fn new_sim() -> Sim {
        Sim::new(SimConfig { seed: 3, species: Species::Raccoon }, sim::map::test_map()).unwrap()
    }

    #[test]
    fn a_new_player_starts_a_little_hungry_and_sees_a_way_to_food_and_water() {
        let sim = new_sim();
        let w = sim.world();
        for b in Bar::ALL {
            let l = bar_level(&w.modules.survival, b);
            // Hungry and thirsty from the first tick (docs/pacing.md), but nothing is yet bad enough to warn about.
            let (floor, ceiling) = if matches!(b, Bar::Fed | Bar::Watered) { (0.7, 0.95) } else { (0.99, 1.01) };
            assert!(l > floor && l < ceiling, "{b:?} starts at {l}");
            assert_eq!(bar_word(l, b), "");
        }
        assert!(ailment_lines(&w.modules.survival).is_empty());
        let (food, water) = nearest_hint(w, sim.map(), sim.rules());
        let (food, water) = (food.expect("food is signposted"), water.expect("water is signposted"));
        assert!(food.contains(" m "), "{food}");
        assert!(water.contains(" m "), "{water}");
        assert_eq!(season_line(w, sim.rules()), "Night 1 of 60");
        assert!(den_line(&w.modules.survival).contains("No den"));
    }

    #[test]
    fn the_prompt_names_what_f_will_do() {
        let mut sim = new_sim();
        let me = sim.world().shared.bodies[&sim.world().shared.player].pos;
        assert_eq!(use_prompt(sim.world(), sim.map(), sim.rules()), None, "nothing in reach at spawn {me:?}");
        // Walk to the pond shore and the prompt appears once thirsty. Drive the sim through real commands.
        let target = MapVec2::new(95.0, 31.2);
        let mut guard = 0;
        loop {
            let me = sim.world().shared.bodies[&sim.world().shared.player].pos;
            let (dx, dy) = (target.x - me.x, target.y - me.y);
            if dx.hypot(dy) < 0.8 || guard > 4000 {
                break;
            }
            let n = dx.hypot(dy);
            sim.step(&[Command::Move { x: (dx / n * 1000.0) as i16, y: (dy / n * 1000.0) as i16, gait: sim::Gait::Run }]).unwrap();
            guard += 1;
        }
        for _ in 0..3000 {
            sim.step(&[]).unwrap(); // get thirsty
            if sim.world().modules.survival.thirst > 0.3 {
                break;
            }
        }
        let dbg = (sim.world().shared.bodies[&sim.world().shared.player].pos, sim.world().modules.survival.captures, sim.world().modules.survival.thirst, guard);
        let p = use_prompt(sim.world(), sim.map(), sim.rules()).unwrap_or_else(|| panic!("no prompt at the pond: {dbg:?}"));
        assert!(p.contains("drink from the pond"), "{p}");
    }

    #[test]
    fn words_and_colours_track_trouble() {
        assert_eq!(bar_word(0.05, Bar::Fed), "starving");
        assert_eq!(bar_word(0.3, Bar::Watered), "thirsty");
        assert_eq!(bar_word(0.3, Bar::Health), "badly hurt");
        assert_ne!(bar_colour(0.1), bar_colour(0.9));
    }

    #[test]
    fn compass_points_the_right_way() {
        let o = MapVec2::new(0.0, 0.0);
        assert_eq!(compass(o, MapVec2::new(10.0, 0.0)), "east");
        assert_eq!(compass(o, MapVec2::new(0.0, 10.0)), "north");
        assert_eq!(compass(o, MapVec2::new(-10.0, -10.0)), "south-west");
    }

    #[test]
    fn cards_describe_rest_capture_and_the_end() {
        let rules = Rules::new(sim::tuning::Tuning::bundled(), Species::Raccoon).unwrap();
        let r = sim::survival::RestSummary {
            from_day: 2,
            to_day: 3,
            hours: 11.0,
            safe: false,
            den: None,
            health_before: 0.5,
            health_after: 0.5,
            hunger: 0.4,
            thirst: 0.4,
            fatigue: 0.3,
            warmth: 0.2,
            ailments: vec![Ailment::Limp],
            cleared: vec![],
        };
        let c = rest_card(&r);
        assert!(c.contains("in the open") && c.contains("limp") && c.contains("No healing"), "{c}");
        assert!(capture_card(CaptureCause::Human, 3).contains("3 days"));
        let end = sim::survival::RunSummary {
            outcome: RunOutcome::Died(sim::survival::DeathCause::Captured),
            day: 9,
            captures: 2,
            ticks: 10,
            health: 0.0,
            ailments: vec![],
        };
        assert!(end_card(&end, &rules).contains("night 9"));
        let won = sim::survival::RunSummary { outcome: RunOutcome::SeasonComplete, day: 60, ..end };
        assert!(end_card(&won, &rules).contains("all 60 nights"));
    }
}
