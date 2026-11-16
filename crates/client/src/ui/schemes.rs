//! Scheme UI: gather animals, pitch a scheme from a template, watch the heist run live, split the loot.
//!
//! * `H` opens the **planner**. `T` cycles the scheme template, `X` the target (only props you have seen),
//!   `V` the escape route, `Y` the signal. `1`-`9` cycle the role of the numbered animal gathered around
//!   you (none, then each role the scheme has). `Space` pitches. The plan is drawn on the overhead view
//!   (`Tab`/`M`): target, escape route and planned posts. The panel previews who would say yes.
//! * Each animal accepts or refuses on its own cred, trust, species and the loot (`sim::schemes::consider`).
//!   Execution is live: the accepted ones go to their posts through calls (late, unreliable), the heat bar
//!   climbs with the alertness of people and dogs nearby, stingers sound, a lookout may fire the signal.
//! * `J` / `K` / `L` split cached loot beside you generously / fairly / greedily.
//!
//! Everything here only *reads* the sim and sends `Command`s (`PlayerIntent::scheme`); no unit is ever
//! controlled. The pure functions (`plan_pitch`, `role_command`, `panel_lines`, `event_note`) are unit-tested.

#![allow(clippy::type_complexity)]

use bevy::prelude::*;

use sim::loot::SplitMode;
use sim::map::{MapData, Vec2 as MapVec2};
use sim::schemes::{consider, post_for, templates, Phase, SchemeEvent, SchemeRole, SchemeRun, Signal, GATHER_M};
use sim::{Command, EntityId, EventKind, Sim, World as SimWorld};

use super::overhead::HUD_Z;
use super::style::*;
use crate::blueprint::Overlay;
use crate::knowledge::{Knowledge, PlaceKind};
use crate::session::{PlayerIntent, Session};

pub struct SchemesUiPlugin;

impl Plugin for SchemesUiPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<SchemePlan>()
            .init_resource::<SchemeOverlay>()
            .init_resource::<SchemeToast>()
            .add_systems(Startup, spawn_panels)
            .add_systems(Update, (read_keys, update_overlay, update_panel, update_heat, update_toast, learn_caches).chain());
    }
}

/// What the player has set up in the planner.
#[derive(Resource, Clone, Debug, Default)]
pub struct SchemePlan {
    pub open: bool,
    /// Index into the bundled templates.
    pub template: usize,
    pub target: usize,
    pub escape: usize,
    pub regroup: bool,
}

impl SchemePlan {
    pub fn signal(&self) -> Signal {
        if self.regroup {
            Signal::Regroup
        } else {
            Signal::Scatter
        }
    }
}

/// The overlay for the blueprint plus a revision that changes whenever it does.
#[derive(Resource, Default, Clone, Debug)]
pub struct SchemeOverlay {
    pub overlay: Overlay,
    pub revision: u64,
}

// ---------------------------------------------------------------------------------------------
// Pure planning
// ---------------------------------------------------------------------------------------------

fn crew_dist(a: MapVec2, b: MapVec2) -> f32 {
    ((a.x - b.x).powi(2) + (a.y - b.y).powi(2)).sqrt()
}

fn decimetres(p: MapVec2) -> (i32, i32) {
    ((p.x * 10.0).round() as i32, (p.y * 10.0).round() as i32)
}

fn player_pos(world: &SimWorld) -> MapVec2 {
    world.shared.bodies.get(&world.shared.player).map_or(MapVec2::new(0.0, 0.0), |b| b.pos)
}

/// Targets of the right kind for the template that the player has seen, nearest first (at most 6).
pub fn targets(sim: &Sim, know: &Knowledge, template: usize) -> Vec<MapVec2> {
    let Some(t) = templates().get(template) else { return Vec::new() };
    let me = player_pos(sim.world());
    let mut v: Vec<MapVec2> = sim.map().props.iter().filter(|p| p.kind == t.target && know.is_explored(p.pos)).map(|p| p.pos).collect();
    v.sort_by(|a, b| crew_dist(*a, me).total_cmp(&crew_dist(*b, me)).then(a.x.total_cmp(&b.x)).then(a.y.total_cmp(&b.y)));
    v.truncate(6);
    v
}

/// Escape routes: spots 14 m from the target in eight directions that an animal could stand on, nearest to
/// the player first.
pub fn escapes(map: &MapData, me: MapVec2, target: MapVec2) -> Vec<MapVec2> {
    let mut v: Vec<MapVec2> = (0..8)
        .map(|k| {
            let a = k as f32 / 8.0 * std::f32::consts::TAU;
            MapVec2::new(target.x + 14.0 * a.cos(), target.y + 14.0 * a.sin())
        })
        .filter(|p| map.in_bounds(*p) && !map.is_blocked(*p) && crew_dist(*p, target) >= sim::schemes::MIN_ESCAPE_M)
        .collect();
    v.sort_by(|a, b| crew_dist(*a, me).total_cmp(&crew_dist(*b, me)).then(a.x.total_cmp(&b.x)).then(a.y.total_cmp(&b.y)));
    v
}

/// Met, awake animals within the pitch's earshot, nearest first: the numbered list in the planner.
pub fn gathered(world: &SimWorld) -> Vec<EntityId> {
    let me = player_pos(world);
    let hour = world.shared.clock.hour();
    let mut v: Vec<(EntityId, f32)> = world
        .modules
        .crew
        .animals
        .iter()
        .filter(|a| a.met && a.is_awake(hour))
        .filter_map(|a| world.shared.bodies.get(&a.id).map(|b| (a.id, crew_dist(b.pos, me))))
        .filter(|(_, d)| *d <= GATHER_M)
        .collect();
    v.sort_by(|x, y| x.1.total_cmp(&y.1).then(x.0 .0.cmp(&y.0 .0)));
    v.into_iter().map(|(id, _)| id).take(9).collect()
}

/// The pitch command for the plan, or why it cannot be made.
pub fn plan_pitch(sim: &Sim, know: &Knowledge, plan: &SchemePlan) -> Result<Command, String> {
    let t = templates().get(plan.template).ok_or("there is no such scheme")?;
    let ts = targets(sim, know, plan.template);
    if ts.is_empty() {
        return Err(format!("you have not seen a {:?} to aim {} at", t.target, t.name.to_lowercase()));
    }
    let target = ts[plan.target % ts.len()];
    let es = escapes(sim.map(), player_pos(sim.world()), target);
    if es.is_empty() {
        return Err("there is no way out from there to draw an escape route".to_string());
    }
    let escape = es[plan.escape % es.len()];
    let (tx, ty) = decimetres(target);
    let (ex, ey) = decimetres(escape);
    Ok(Command::Pitch { template: plan.template as u8, target_x_dm: tx, target_y_dm: ty, escape_x_dm: ex, escape_y_dm: ey, signal: plan.signal() })
}

/// The role currently staged (in the sim's draft) for an animal.
pub fn draft_role(world: &SimWorld, who: EntityId) -> Option<SchemeRole> {
    world.modules.schemes.draft.iter().find(|(w, _)| *w == who).map(|(_, r)| *r)
}

/// Cycle the role of the `n`th (1-based) gathered animal: none -> each role the scheme has -> none.
pub fn role_command(sim: &Sim, plan: &SchemePlan, n: usize) -> Result<Command, String> {
    let world = sim.world();
    let list = gathered(world);
    let who = *list.get(n.wrapping_sub(1)).ok_or_else(|| format!("nobody is number {n} in the gathering"))?;
    let t = templates().get(plan.template).ok_or("there is no such scheme")?;
    let roles: Vec<SchemeRole> = SchemeRole::ALL.into_iter().filter(|r| t.slots_for(*r) > 0).collect();
    let next = match draft_role(world, who) {
        None => roles.first().copied(),
        Some(r) => roles.iter().position(|x| *x == r).and_then(|i| roles.get(i + 1)).copied(),
    };
    Ok(Command::AssignRole { who, role: next })
}

/// Every planned post to draw: the draft's roles around the chosen target, or the running scheme's.
fn overlay_for(sim: &Sim, know: &Knowledge, plan: &SchemePlan) -> Overlay {
    let world = sim.world();
    let map = sim.map();
    if let Some(run) = world.modules.schemes.active() {
        return run_overlay(map, run);
    }
    if !plan.open {
        return Overlay::default();
    }
    let ts = targets(sim, know, plan.template);
    let Some(&target) = ts.get(plan.target % ts.len().max(1)) else { return Overlay::default() };
    let es = escapes(map, player_pos(world), target);
    let escape = es.get(plan.escape % es.len().max(1)).copied();
    let posts = match escape {
        Some(e) => world
            .modules
            .schemes
            .draft
            .iter()
            .enumerate()
            .map(|(k, (_, r))| (post_for(map, *r, target, e, k), role_char(*r)))
            .collect(),
        None => Vec::new(),
    };
    Overlay { target: Some(target), escape, posts, heat: None }
}

fn role_char(r: SchemeRole) -> char {
    match r {
        SchemeRole::Raider => 'R',
        SchemeRole::Lookout => 'L',
        SchemeRole::Carrier => 'C',
        SchemeRole::Distraction => 'D',
    }
}

fn run_overlay(map: &MapData, run: &SchemeRun) -> Overlay {
    let posts = run.parts.iter().enumerate().filter(|(_, p)| !p.bailed()).map(|(k, p)| (post_for(map, p.role, run.target, run.escape, k), role_char(p.role))).collect();
    Overlay { target: Some(run.target), escape: Some(run.escape), posts, heat: Some(run.heat) }
}

fn name_of(world: &SimWorld, id: EntityId) -> String {
    world.modules.crew.animal(id).map_or("someone".to_string(), |a| a.name.clone())
}

/// A text bar of `width` cells for `v` in `0..=1`.
pub fn bar(v: f32, width: usize) -> String {
    let n = (v.clamp(0.0, 1.0) * width as f32).round() as usize;
    format!("[{}{}]", "#".repeat(n), "-".repeat(width - n))
}

/// Heat word for the indicator.
pub fn tension_word(heat: f32) -> &'static str {
    match heat {
        h if h < 0.2 => "quiet",
        h if h < 0.35 => "a little warm",
        h if h < 0.65 => "tense",
        h if h < 0.9 => "dangerous",
        _ => "about to blow",
    }
}

/// The planner panel: the scheme, target, escape, signal and the gathered animals with who would accept.
pub fn planner_lines(sim: &Sim, know: &Knowledge, plan: &SchemePlan) -> Vec<String> {
    let world = sim.world();
    let Some(t) = templates().get(plan.template) else { return vec!["no schemes".to_string()] };
    let mut v = vec![format!("PITCH A SCHEME   [T] {} ({})", t.name, if t.loot.is_some() { "food" } else { "mischief" })];
    v.push(format!("  \"{}\"", t.blurb));
    let cred = world.modules.crew.cred;
    if cred < t.min_cred {
        v.push(format!("  you are not known well enough yet: need {} ({:.0} cred), have {:.0}", sim::crew::CredTier::of(t.min_cred).name(), t.min_cred, cred));
    }
    let ts = targets(sim, know, plan.template);
    v.push(match ts.get(plan.target % ts.len().max(1)) {
        Some(p) => format!("  [X] target: {:?} at ({:.0}, {:.0})  ({} seen)", t.target, p.x, p.y, ts.len()),
        None => format!("  [X] target: no {:?} seen yet", t.target),
    });
    v.push(format!("  [V] escape route    [Y] signal: {}", plan.signal().name()));
    let slots: Vec<String> = SchemeRole::ALL.into_iter().filter(|r| t.slots_for(*r) > 0).map(|r| format!("{}x {}", t.slots_for(r), r.name())).collect();
    v.push(format!("  roles: {}", slots.join(", ")));
    let list = gathered(world);
    if list.is_empty() {
        v.push("  nobody you know is gathered around you".to_string());
    }
    let hour = world.shared.clock.hour();
    for (i, id) in list.iter().enumerate() {
        let Some(a) = world.modules.crew.animal(*id) else { continue };
        let role = draft_role(world, *id);
        let verdict = match role {
            None => "no role".to_string(),
            Some(r) => match consider(t, r, a, cred, hour) {
                Ok(()) => format!("{}: would accept", r.name()),
                Err(why) => format!("{}: would refuse ({})", r.name(), why.note()),
            },
        };
        v.push(format!("  [{}] {} the {} (trust {:.0}%) - {}", i + 1, a.name, a.def().name.to_lowercase(), a.trust * 100.0, verdict));
    }
    v.push("  [Space] pitch it    [H] close".to_string());
    v
}

/// The live status of the latest scheme and what is cached: shown whether or not the planner is open.
pub fn run_lines(world: &SimWorld) -> Vec<String> {
    let mut v = Vec::new();
    if let Some(run) = world.modules.schemes.latest() {
        let t = run.template();
        v.push(format!("{}: {}", t.name.to_uppercase(), run.phase.name()));
        if matches!(run.phase, Phase::Approach | Phase::Working | Phase::Hauling) {
            v.push(format!("heat {} {}", bar(run.heat, 14), tension_word(run.heat)));
            if run.phase == Phase::Working {
                v.push(format!("work {}", bar(run.progress as f32 / t.work_ticks as f32, 14)));
            }
        }
        if let Phase::Aborted(why) = run.phase {
            v.push(why.note().to_string());
        }
        for p in &run.parts {
            let state = match p.stage {
                sim::schemes::Stage::Heading => "on the way".to_string(),
                sim::schemes::Stage::InPlace => "in place".to_string(),
                sim::schemes::Stage::Working => "working".to_string(),
                sim::schemes::Stage::Hauling => format!("hauling {:.1} kg", p.haul_kg),
                sim::schemes::Stage::Delivered => "delivered".to_string(),
                sim::schemes::Stage::Bailed(b) => b.note(),
            };
            v.push(format!("  {} ({}): {}", name_of(world, p.who), p.role.name(), state));
        }
    }
    for c in &world.modules.loot.caches {
        let near = crew_dist(c.pos, player_pos(world)) <= sim::loot::SPLIT_REACH_M;
        let guarded = crew_dist(c.pos, player_pos(world)) <= sim::loot::GUARD_M;
        v.push(format!(
            "cache: {:.1} kg at ({:.0}, {:.0}){}",
            c.kg,
            c.pos.x,
            c.pos.y,
            if near { "  [J] generous  [K] fair  [L] greedy split" } else if guarded { "" } else { "  - unguarded!" }
        ));
    }
    v
}

/// Toast text for scheme journal events.
pub fn event_note(world: &SimWorld, e: &SchemeEvent) -> Option<String> {
    let n = |id: &EntityId| name_of(world, *id);
    let tname = |id: u32| world.modules.schemes.runs.iter().find(|r| r.id == id).map_or("the scheme".to_string(), |r| r.template().name.to_lowercase());
    Some(match e {
        SchemeEvent::PitchFailed { why } => why.note(),
        SchemeEvent::Pitched { template, .. } => format!("You pitch the {}.", templates()[*template].name.to_lowercase()),
        SchemeEvent::Accepted { who, role } => format!("{} is in as {}.", n(who), role.name()),
        SchemeEvent::Refused { who, role, why } => format!("{} turns down {}: {}.", n(who), role.name(), why.note()),
        SchemeEvent::Posted { who, role, .. } => format!("{} is in place as {}.", n(who), role.name()),
        SchemeEvent::Bailed { who, why, .. } => format!("{} {}.", n(who), why.note()),
        SchemeEvent::WorkStarted { id } => format!("The {} is under way.", tname(*id)),
        SchemeEvent::Stinger { level, .. } => match level {
            1 => "A porch light flickers on.".to_string(),
            2 => "Someone is at the window.".to_string(),
            _ => "They are coming out!".to_string(),
        },
        SchemeEvent::Signalled { by, signal, .. } => format!("{} gives the signal: {}.", n(by), signal.name()),
        SchemeEvent::Hauling { kg, left_behind, .. } => {
            if *left_behind > 0.0 {
                format!("{kg:.1} kg on the move; {left_behind:.1} kg too heavy to carry.")
            } else {
                format!("{kg:.1} kg on the move.")
            }
        }
        SchemeEvent::Cached { kg, .. } => format!("{kg:.1} kg safely cached. Split it before someone else finds it."),
        SchemeEvent::Succeeded { id } => format!("The {} came off.", tname(*id)),
        SchemeEvent::Blown { id } => format!("The {} is blown! Everyone runs.", tname(*id)),
        SchemeEvent::Aborted { why, .. } => format!("Called off: {}.", why.note()),
        SchemeEvent::Incident { household: Some(_), .. } => "A household noticed the mess, and will remember.".to_string(),
        SchemeEvent::Incident { household: None, .. } => return None,
        SchemeEvent::SplitFailed { why } => why.note().to_string(),
        SchemeEvent::Split { kg, kept, mode } => format!("You split {kg:.1} kg {} and keep {kept:.1} kg.", mode.word()),
        SchemeEvent::CacheRaided { who, kg, left } => format!("{} raided your cache: {kg:.1} kg gone, {left:.1} kg left.", n(who)),
        SchemeEvent::RaidFoiled { who } => format!("{} went for your cache but you were minding it.", n(who)),
    })
}

// ---------------------------------------------------------------------------------------------
// Bevy systems
// ---------------------------------------------------------------------------------------------

#[derive(Component)]
struct PlannerText;
#[derive(Component)]
struct PlannerPanel;
#[derive(Component)]
struct RunText;
#[derive(Component)]
struct RunPanel;
#[derive(Component)]
struct HeatFill;
#[derive(Component)]
struct HeatBarBox;
#[derive(Component)]
struct Vignette;
#[derive(Component)]
struct ToastPanel;
#[derive(Component)]
struct ToastText;

#[derive(Resource, Default)]
struct SchemeToast {
    seen: usize,
    note: Option<(String, f32)>,
    stinger_until: f32,
}

fn spawn_panels(mut commands: Commands) {
    commands
        .spawn((
            Node { left: Val::Px(16.0), top: Val::Px(110.0), max_width: Val::Px(620.0), ..panel() },
            BackgroundColor(PANEL_BG),
            panel_border(),
            GlobalZIndex(HUD_Z + 1),
            Visibility::Hidden,
            PlannerPanel,
        ))
        .with_children(|p| {
            p.spawn((Text::new(""), text(SMALL_SIZE, INK), PlannerText));
        });
    commands
        .spawn((
            Node { left: Val::Percent(50.0), top: Val::Px(16.0), margin: UiRect::left(Val::Px(-190.0)), width: Val::Px(380.0), ..panel() },
            BackgroundColor(PANEL_BG),
            panel_border(),
            GlobalZIndex(HUD_Z),
            Visibility::Hidden,
            RunPanel,
        ))
        .with_children(|p| {
            p.spawn((Text::new(""), text(SMALL_SIZE, INK), RunText));
            p.spawn((Node { width: Val::Percent(100.0), height: Val::Px(10.0), border: UiRect::all(Val::Px(1.0)), ..default() }, BorderColor::all(INK_DIM), HeatBarBox))
                .with_children(|track| {
                    track.spawn((Node { width: Val::Percent(0.0), height: Val::Percent(100.0), ..default() }, BackgroundColor(WARN), HeatFill));
                });
        });
    // The edge of the screen warms as the heat climbs.
    commands.spawn((
        Node { position_type: PositionType::Absolute, width: Val::Percent(100.0), height: Val::Percent(100.0), border: UiRect::all(Val::Px(18.0)), ..default() },
        BorderColor::all(Color::srgba(1.0, 0.4, 0.3, 0.0)),
        GlobalZIndex(HUD_Z - 1),
        Visibility::Hidden,
        Vignette,
    ));
    commands
        .spawn((
            Node { left: Val::Percent(50.0), top: Val::Px(250.0), margin: UiRect::left(Val::Px(-260.0)), width: Val::Px(520.0), ..panel() },
            BackgroundColor(PANEL_BG),
            panel_border(),
            GlobalZIndex(HUD_Z),
            Visibility::Hidden,
            ToastPanel,
        ))
        .with_children(|p| {
            p.spawn((Text::new(""), text(SMALL_SIZE + 2.0, INK), ToastText));
        });
}

fn read_keys(
    keys: Res<ButtonInput<KeyCode>>,
    session: Res<Session>,
    knowledge: Res<Knowledge>,
    mut plan: ResMut<SchemePlan>,
    mut intent: ResMut<PlayerIntent>,
    mut toast: ResMut<SchemeToast>,
    time: Res<Time>,
) {
    let say = |toast: &mut SchemeToast, s: String| toast.note = Some((s, time.elapsed_secs() + 4.0));
    let sim = session.sim();
    if keys.just_pressed(KeyCode::KeyH) {
        plan.open = !plan.open;
    }
    // Splitting is always available: the sim journals why if there is no cache in reach.
    for (key, mode) in [(KeyCode::KeyJ, SplitMode::Generous), (KeyCode::KeyK, SplitMode::Fair), (KeyCode::KeyL, SplitMode::Greedy)] {
        if keys.just_pressed(key) {
            intent.scheme = Some(Command::SplitLoot { mode });
        }
    }
    if !plan.open {
        return;
    }
    let n_templates = templates().len();
    if keys.just_pressed(KeyCode::KeyT) {
        plan.template = (plan.template + 1) % n_templates;
        plan.target = 0;
        plan.escape = 0;
    }
    if keys.just_pressed(KeyCode::KeyX) {
        plan.target += 1;
        plan.escape = 0;
    }
    if keys.just_pressed(KeyCode::KeyV) {
        plan.escape += 1;
    }
    if keys.just_pressed(KeyCode::KeyY) {
        plan.regroup = !plan.regroup;
    }
    let digits = [
        KeyCode::Digit1,
        KeyCode::Digit2,
        KeyCode::Digit3,
        KeyCode::Digit4,
        KeyCode::Digit5,
        KeyCode::Digit6,
        KeyCode::Digit7,
        KeyCode::Digit8,
        KeyCode::Digit9,
    ];
    for (i, key) in digits.iter().enumerate() {
        if keys.just_pressed(*key) {
            match role_command(sim, &plan, i + 1) {
                Ok(c) => intent.scheme = Some(c),
                Err(e) => say(&mut toast, e),
            }
        }
    }
    if keys.just_pressed(KeyCode::Space) {
        match plan_pitch(sim, &knowledge, &plan) {
            Ok(c) => intent.scheme = Some(c),
            Err(e) => say(&mut toast, e),
        }
    }
}

fn update_overlay(session: Res<Session>, knowledge: Res<Knowledge>, plan: Res<SchemePlan>, mut out: ResMut<SchemeOverlay>, mut last: Local<u64>) {
    let sim = session.sim();
    let fresh = overlay_for(sim, &knowledge, &plan);
    // The heat shifts the colour: redraw when it moves by a visible step, or the plan changes.
    let quant = |o: &Overlay| Overlay { heat: o.heat.map(|h| (h * 10.0).round() / 10.0), ..o.clone() };
    let fresh = quant(&fresh);
    if fresh != out.overlay {
        out.overlay = fresh;
        *last += 1;
        out.revision = *last;
    }
}

fn update_panel(
    session: Res<Session>,
    knowledge: Res<Knowledge>,
    plan: Res<SchemePlan>,
    mut planner: Query<(&mut Text, ), (With<PlannerText>, Without<RunText>)>,
    mut planner_vis: Query<&mut Visibility, (With<PlannerPanel>, Without<RunPanel>)>,
    mut run: Query<&mut Text, (With<RunText>, Without<PlannerText>)>,
    mut run_vis: Query<&mut Visibility, (With<RunPanel>, Without<PlannerPanel>)>,
) {
    let sim = session.sim();
    if let (Ok((mut t,)), Ok(mut v)) = (planner.single_mut(), planner_vis.single_mut()) {
        *v = if plan.open { Visibility::Inherited } else { Visibility::Hidden };
        if plan.open {
            **t = planner_lines(sim, &knowledge, &plan).join("\n");
        }
    }
    let lines = run_lines(sim.world());
    if let (Ok(mut t), Ok(mut v)) = (run.single_mut(), run_vis.single_mut()) {
        *v = if lines.is_empty() { Visibility::Hidden } else { Visibility::Inherited };
        **t = lines.join("\n");
    }
}

fn update_heat(
    session: Res<Session>,
    time: Res<Time>,
    toast: Res<SchemeToast>,
    mut fill: Query<(&mut Node, &mut BackgroundColor), With<HeatFill>>,
    mut vignette: Query<(&mut BorderColor, &mut Visibility), With<Vignette>>,
) {
    let world = session.sim().world();
    let live = world.modules.schemes.active();
    let heat = live.map_or(0.0, |r| r.heat);
    if let Ok((mut n, mut bg)) = fill.single_mut() {
        n.width = Val::Percent(heat.clamp(0.0, 1.0) * 100.0);
        bg.0 = Color::srgb(0.85 + 0.15 * heat, 0.7 - 0.45 * heat, 0.35 - 0.1 * heat);
    }
    if let Ok((mut border, mut vis)) = vignette.single_mut() {
        // A stinger pulses the edge for a moment on top of the steady warmth.
        let pulse = if time.elapsed_secs() < toast.stinger_until { 0.35 + 0.2 * (time.elapsed_secs() * 14.0).sin().abs() } else { 0.0 };
        let a = if live.is_some() { (heat * 0.55 + pulse).clamp(0.0, 0.85) } else { 0.0 };
        *border = BorderColor::all(Color::srgba(1.0, 0.45 - 0.2 * heat, 0.3, a));
        *vis = if a > 0.01 { Visibility::Inherited } else { Visibility::Hidden };
    }
}

fn update_toast(
    session: Res<Session>,
    time: Res<Time>,
    mut toast: ResMut<SchemeToast>,
    mut text_q: Query<&mut Text, With<ToastText>>,
    mut vis: Query<&mut Visibility, With<ToastPanel>>,
) {
    let w = session.sim().world();
    let now = time.elapsed_secs();
    let start = toast.seen.min(w.shared.journal.len());
    for e in &w.shared.journal[start..] {
        if let EventKind::Scheme(s) = &e.kind {
            if matches!(s, SchemeEvent::Stinger { .. }) {
                toast.stinger_until = now + 1.2;
            }
            if let Some(n) = event_note(w, s) {
                toast.note = Some((n, now + 5.0));
            }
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

/// A cached haul becomes a diamond on the blueprint.
fn learn_caches(session: Res<Session>, mut knowledge: ResMut<Knowledge>) {
    for c in &session.sim().world().modules.loot.caches {
        knowledge.learn_place(PlaceKind::Cache, c.pos, format!("cache {:.1} kg", c.kg));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim::clock::{Clock, TICKS_PER_HOUR};
    use sim::schemes::{Refusal, SchemeEvent};
    use sim::species::Species;
    use sim::SimConfig;

    const BIN: MapVec2 = MapVec2 { x: 146.0, y: 72.0 };

    /// Night, nobody about, the player beside the bin at (146, 72), cred high, and three crew animals
    /// gathered who would take the bin run's roles.
    fn staged() -> (Sim, Knowledge) {
        let mut s = Sim::new(SimConfig { seed: 7, species: Species::Raccoon }, sim::map::test_map()).unwrap();
        let tpl = &templates()[0];
        {
            let w = s.world_mut_unlogged();
            w.shared.clock = Clock { day: 1, tick_of_day: 23 * TICKS_PER_HOUR };
            w.modules.humans.humans.clear();
            w.modules.humans.pets.clear();
            w.modules.crew.cred = 30.0;
            let ids: Vec<_> = w.modules.crew.animals.iter().map(|a| a.id).collect();
            for (k, id) in ids.iter().enumerate() {
                w.shared.bodies.get_mut(id).unwrap().pos = MapVec2::new(3.0 + k as f32 * 0.5, 195.0);
            }
            let p = w.shared.player;
            w.shared.bodies.get_mut(&p).unwrap().pos = MapVec2::new(150.0, 64.0);
            let mut taken: Vec<usize> = Vec::new();
            for role in [SchemeRole::Raider, SchemeRole::Lookout, SchemeRole::Carrier] {
                let hour = w.shared.clock.hour();
                let k = (0..w.modules.crew.animals.len())
                    .find(|k| {
                        let mut a = w.modules.crew.animals[*k].clone();
                        a.met = true;
                        a.trust = 0.9;
                        !taken.contains(k) && consider(tpl, role, &a, 30.0, hour).is_ok()
                    })
                    .expect("someone takes the role");
                taken.push(k);
                let a = &mut w.modules.crew.animals[k];
                a.met = true;
                a.trust = 0.9;
                a.activity = sim::crew::Activity::Idle;
                let id = a.id;
                w.shared.bodies.get_mut(&id).unwrap().pos = MapVec2::new(151.0 + taken.len() as f32, 65.0);
            }
        }
        let mut k = Knowledge::new(s.map());
        k.observe(s.map(), MapVec2::new(150.0, 64.0), &[], 0);
        (s, k)
    }

    fn notes(s: &Sim) -> Vec<String> {
        let w = s.world();
        w.shared.journal.iter().filter_map(|e| if let EventKind::Scheme(x) = &e.kind { event_note(w, x) } else { None }).collect()
    }

    #[test]
    fn a_full_bin_raid_can_be_pitched_run_and_split_from_the_client() {
        let (mut s, know) = staged();
        let plan = SchemePlan::default();
        // Gather: three numbered animals; assign roles with the number keys (one press per role step).
        assert_eq!(gathered(s.world()).len(), 3);
        for (n, want) in [(1, SchemeRole::Raider), (2, SchemeRole::Raider), (3, SchemeRole::Raider)] {
            let c = role_command(&s, &plan, n).unwrap();
            assert!(matches!(c, Command::AssignRole { role: Some(r), .. } if r == want), "{c:?}");
            s.step(&[c]).unwrap();
        }
        // Press again: raider -> lookout for 2 and 3 -> carrier for 3.
        for n in [2, 3, 3] {
            s.step(&[role_command(&s, &plan, n).unwrap()]).unwrap();
        }
        let list = gathered(s.world());
        assert_eq!(draft_role(s.world(), list[0]), Some(SchemeRole::Raider));
        assert_eq!(draft_role(s.world(), list[1]), Some(SchemeRole::Lookout));
        assert_eq!(draft_role(s.world(), list[2]), Some(SchemeRole::Carrier));
        // The panel previews acceptance.
        let lines = planner_lines(&s, &know, &plan).join("\n");
        assert!(lines.contains("Bin run") && lines.contains("would accept") && lines.contains("[Space] pitch"), "{lines}");
        // The overhead overlay shows the target, the escape route and three planned posts.
        let open = SchemePlan { open: true, ..plan.clone() };
        let ov = overlay_for(&s, &know, &open);
        assert_eq!(ov.target, Some(BIN));
        assert!(ov.escape.is_some());
        assert_eq!(ov.posts.len(), 3);
        // Pitch it.
        let pitch = plan_pitch(&s, &know, &plan).unwrap();
        s.step(&[pitch]).unwrap();
        assert!(notes(&s).iter().any(|n| n.contains("You pitch the bin run")), "{:?}", notes(&s));
        // Run it live.
        let mut seen_heat = 0.0f32;
        for _ in 0..4000 {
            s.step(&[]).unwrap();
            let r = s.world().modules.schemes.latest().unwrap();
            seen_heat = seen_heat.max(r.heat);
            if r.phase.is_over() {
                break;
            }
        }
        assert_eq!(s.world().modules.schemes.latest().unwrap().phase, Phase::Succeeded, "{:?}", notes(&s));
        assert!(seen_heat > 0.0);
        let status = run_lines(s.world()).join("\n");
        assert!(status.contains("BIN RUN: pulled off") && status.contains("cache:"), "{status}");
        // Walk to the cache and split it.
        let cache = s.world().modules.loot.caches[0].pos;
        let p = s.world().shared.player;
        s.world_mut_unlogged().shared.bodies.get_mut(&p).unwrap().pos = cache;
        assert!(run_lines(s.world()).join("\n").contains("[J] generous"));
        let ids: Vec<_> = list.clone();
        let before: Vec<f32> = ids.iter().map(|id| s.world().modules.crew.animal(*id).unwrap().trust).collect();
        s.step(&[Command::SplitLoot { mode: SplitMode::Generous }]).unwrap();
        assert!(s.world().modules.loot.caches.is_empty());
        assert!(notes(&s).iter().any(|n| n.contains("You split")), "{:?}", notes(&s));
        let after: Vec<f32> = ids.iter().map(|id| s.world().modules.crew.animal(*id).unwrap().trust).collect();
        assert!(before.iter().zip(&after).any(|(b, a)| a > b), "{before:?} {after:?}");
    }

    #[test]
    fn unseen_targets_cannot_be_pitched_and_say_why() {
        let (s, _) = staged();
        let blind = Knowledge::new(s.map());
        let e = plan_pitch(&s, &blind, &SchemePlan::default()).unwrap_err();
        assert!(e.contains("have not seen"), "{e}");
        assert!(planner_lines(&s, &blind, &SchemePlan::default()).join("\n").contains("no Bin seen yet"));
    }

    #[test]
    fn roles_cycle_through_the_scheme_slots_and_back_to_none() {
        let (mut s, _) = staged();
        let plan = SchemePlan::default();
        let who = gathered(s.world())[0];
        let mut seen = Vec::new();
        for _ in 0..5 {
            let c = role_command(&s, &plan, 1).unwrap();
            if let Command::AssignRole { role, .. } = c {
                seen.push(role);
            }
            s.step(&[c]).unwrap();
        }
        assert_eq!(seen[..4], [Some(SchemeRole::Raider), Some(SchemeRole::Lookout), Some(SchemeRole::Carrier), None]);
        assert_eq!(draft_role(s.world(), who), Some(SchemeRole::Raider), "and round again");
        assert!(role_command(&s, &plan, 7).unwrap_err().contains("nobody is number 7"));
        assert!(role_command(&s, &plan, 0).is_err());
    }

    #[test]
    fn the_planner_names_who_would_refuse_and_why() {
        let (mut s, know) = staged();
        let who = gathered(s.world())[0];
        s.world_mut_unlogged().modules.crew.animals.iter_mut().find(|a| a.id == who).unwrap().trust = 0.02;
        s.step(&[Command::AssignRole { who, role: Some(SchemeRole::Raider) }]).unwrap();
        let lines = planner_lines(&s, &know, &SchemePlan::default()).join("\n");
        assert!(lines.contains("would refuse") && lines.contains("does not trust you enough"), "{lines}");
        // And the pitch itself reports the refusal as a note.
        let pitch = plan_pitch(&s, &know, &SchemePlan::default()).unwrap();
        s.step(&[pitch]).unwrap();
        let n = notes(&s).join("\n");
        assert!(n.contains("turns down raider"), "{n}");
        let _ = Refusal::NotMet;
    }

    #[test]
    fn every_event_has_a_note_and_the_heat_words_climb() {
        let (s, _) = staged();
        let w = s.world();
        let who = w.modules.crew.animals[0].id;
        for e in [
            SchemeEvent::Stinger { id: 0, level: 1 },
            SchemeEvent::Stinger { id: 0, level: 3 },
            SchemeEvent::Cached { id: 0, kg: 1.5 },
            SchemeEvent::CacheRaided { who, kg: 1.0, left: 0.5 },
            SchemeEvent::RaidFoiled { who },
            SchemeEvent::Blown { id: 0 },
            SchemeEvent::SplitFailed { why: sim::loot::SplitFailure::NoCache },
        ] {
            assert!(event_note(w, &e).is_some(), "{e:?}");
        }
        assert_eq!(tension_word(0.0), "quiet");
        assert_eq!(tension_word(0.95), "about to blow");
        assert_eq!(bar(0.5, 10), "[#####-----]");
        assert_eq!(bar(2.0, 4), "[####]");
    }

    #[test]
    fn escapes_are_walkable_and_away_from_the_target() {
        let (s, _) = staged();
        let es = escapes(s.map(), MapVec2::new(150.0, 64.0), BIN);
        assert!(!es.is_empty());
        for e in es {
            assert!(!s.map().is_blocked(e) && crew_dist(e, BIN) >= sim::schemes::MIN_ESCAPE_M);
        }
    }
}
