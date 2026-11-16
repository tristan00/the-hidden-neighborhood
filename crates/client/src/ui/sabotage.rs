//! Sabotage UI (spec: `docs/tasks/sabotage.md`). Z picks the scheme, B does it at the nearest home in reach, U launches the
//! final takeover once only the holdouts are left. A small panel shows the chosen scheme and the nearest household's
//! patience; the street's replies (sweeps, the meeting) and the households leaving appear as notes; when the takeover
//! is won an epilogue card describes the rewilded street. Reads the sim and sends `Command`s through
//! `PlayerIntent::scheme`; nothing here ever hurts anyone.

use bevy::prelude::*;
use sim::sabotage::{SabotageEvent, SabotageKind, Status, Takeover, HOLDOUTS, REACH};
use sim::survival::RunOutcome;
use sim::{Command, EventKind, Sim};

use sim::sabotage::epilogue::{self, FLYOVER_SECONDS};

use super::style::*;
use crate::camera::CameraOverride;
use crate::session::{PlayerIntent, Session};

pub struct SabotageUiPlugin;

impl Plugin for SabotageUiPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Choice>()
            .init_resource::<Seen>()
            .add_systems(Startup, spawn_panel)
            .add_systems(Update, (keys, update_panel, flyover).chain());
    }
}

#[derive(Resource, Default)]
struct Choice(usize);

#[derive(Resource, Default)]
struct Seen {
    events: usize,
    note: Option<(String, f32)>,
}

#[derive(Component)]
struct PanelText;

/// The household whose home is nearest to the player and within reach, if any.
pub fn home_in_reach(sim: &Sim) -> Option<usize> {
    let w = sim.world();
    let p = w.shared.bodies[&w.shared.player].pos;
    w.modules
        .humans
        .households
        .iter()
        .enumerate()
        .filter(|(i, _)| w.modules.sabotage.homes.get(*i).is_some_and(|h| h.is_resident()))
        .map(|(i, h)| (i, ((h.center.x - p.x).powi(2) + (h.center.y - p.y).powi(2)).sqrt()))
        .filter(|(_, d)| *d <= REACH)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i)
}

/// The command for doing `kind` at the nearest home, or why not (shown to the player).
pub fn plan_sabotage(sim: &Sim, kind: SabotageKind) -> Result<Command, String> {
    let i = home_in_reach(sim).ok_or_else(|| format!("No home within {REACH:.0} m to get at."))?;
    let w = sim.world();
    w.modules
        .sabotage
        .check(&w.shared, &w.modules.humans, kind, i as u32)
        .map_err(|e| e.to_string())?;
    Ok(Command::Sabotage { kind, household: i as u32 })
}

/// A hand-written note for a sabotage event.
pub fn describe(e: &SabotageEvent) -> String {
    match e {
        SabotageEvent::Done { kind, tolerance, .. } => format!("{} Their patience: {tolerance}.", kind.blurb()),
        SabotageEvent::MovedOut { people, pets, .. } => {
            format!("A for-sale sign goes up. {people} people and {pets} pets drive away, all of them well.")
        }
        SabotageEvent::Overgrown { .. } => "The empty house is already filling up with green.".to_string(),
        SabotageEvent::Sweep { .. } => "Pest control came round with clipboards: nests cleared, repairs made.".to_string(),
        SabotageEvent::Meeting { attendees } => {
            format!("The street held a meeting in the church hall ({attendees} homes). Everyone is watching now.")
        }
        SabotageEvent::TakeoverStarted => "Everyone is here. The last holdouts will not sleep tonight.".to_string(),
        SabotageEvent::TakeoverWon => "The last holdouts have gone. The street is yours.".to_string(),
    }
}

/// Text of the epilogue shown after the takeover: what became of the street.
pub fn epilogue(sim: &Sim) -> Option<String> {
    let w = sim.world();
    match &w.modules.survival.ended {
        Some(s) if s.outcome == RunOutcome::Takeover => {}
        _ => return None,
    }
    let homes = &w.modules.sabotage.homes;
    let left = homes.iter().filter(|h| matches!(h.status, Status::Left { .. })).count();
    let cells = w.modules.dens.territory(sim.map()).len();
    Some(format!(
        "EPILOGUE\n{left} homes stand empty and green. {cells} squares of the neighbourhood are now yours.\nThe street lamps flicker over ivy, burrows and bird song. Everyone got out safe."
    ))
}

/// The epilogue flyover: once the takeover is won, green patches cover the territory and the empty homes, and the
/// camera circles the rewilded neighbourhood from rising height; afterwards it holds the last pose.
#[derive(Default)]
struct FlyoverState {
    started: Option<f32>,
}

fn flyover(
    mut commands: Commands,
    session: Res<Session>,
    time: Res<Time>,
    mut state: Local<FlyoverState>,
    mut forced: ResMut<CameraOverride>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let sim = session.sim();
    let Some(r) = epilogue::rewilded(sim) else { return };
    let now = time.elapsed_secs();
    let t0 = *state.started.get_or_insert_with(|| {
        let green = materials.add(StandardMaterial {
            base_color: Color::srgba(0.18, 0.5, 0.2, 0.55),
            alpha_mode: AlphaMode::Blend,
            unlit: true,
            ..default()
        });
        let cell = meshes.add(Cuboid::new(sim::dens::CELL_M, 0.2, sim::dens::CELL_M));
        for c in &r.cells {
            let (x, y) = ((c.cx as f32 + 0.5) * sim::dens::CELL_M, (c.cy as f32 + 0.5) * sim::dens::CELL_M);
            commands.spawn((Mesh3d(cell.clone()), MeshMaterial3d(green.clone()), Transform::from_xyz(x, 0.4, -y)));
        }
        let ivy = materials.add(StandardMaterial { base_color: Color::srgb(0.1, 0.38, 0.12), ..default() });
        let bush = meshes.add(Sphere::new(5.0));
        for h in &r.homes {
            commands.spawn((Mesh3d(bush.clone()), MeshMaterial3d(ivy.clone()), Transform::from_xyz(h.x, 3.0, -h.y)));
        }
        now
    });
    let p = epilogue::flyover(sim.map(), (now - t0).min(FLYOVER_SECONDS));
    let (e, l) = (p.eye, p.look);
    forced.0 = Some(Transform::from_xyz(e.0, e.2, -e.1).looking_at(Vec3::new(l.0, l.2, -l.1), Vec3::Y));
}

fn spawn_panel(mut commands: Commands) {
    commands
        .spawn((
            Node { right: Val::Px(16.0), bottom: Val::Px(16.0), max_width: Val::Px(380.0), ..panel() },
            BackgroundColor(PANEL_BG),
            panel_border(),
            GlobalZIndex(super::overhead::HUD_Z),
        ))
        .with_children(|p| {
            p.spawn((Text::new(""), text(SMALL_SIZE, INK), PanelText));
        });
}

fn keys(
    keys: Res<ButtonInput<KeyCode>>,
    mut choice: ResMut<Choice>,
    mut session: ResMut<Session>,
    mut intent: ResMut<PlayerIntent>,
) {
    if keys.just_pressed(KeyCode::KeyZ) {
        choice.0 = (choice.0 + 1) % SabotageKind::ALL.len();
    }
    let cmd = if keys.just_pressed(KeyCode::KeyB) {
        Some(plan_sabotage(session.sim(), SabotageKind::ALL[choice.0]))
    } else if keys.just_pressed(KeyCode::KeyU) {
        Some(session.sim().world().modules.sabotage.check_takeover().map(|_| Command::Takeover).map_err(|e| e.to_string()))
    } else {
        None
    };
    match cmd {
        Some(Ok(c)) => intent.scheme = Some(c),
        Some(Err(why)) => session.last_error = Some(why),
        None => {}
    }
}

fn update_panel(
    session: Res<Session>,
    choice: Res<Choice>,
    time: Res<Time>,
    mut seen: ResMut<Seen>,
    mut label: Query<&mut Text, With<PanelText>>,
) {
    let sim = session.sim();
    let journal = &sim.world().shared.journal;
    let start = seen.events.min(journal.len());
    let now = time.elapsed_secs();
    for e in &journal[start..] {
        if let EventKind::Sabotage(s) = &e.kind {
            seen.note = Some((describe(s), now + 8.0));
        }
    }
    seen.events = journal.len();
    let st = &sim.world().modules.sabotage;
    let kind = SabotageKind::ALL[choice.0];
    let mut s = format!("Sabotage [Z] {}  [B] do it", kind.label());
    match home_in_reach(sim) {
        Some(i) => {
            let h = &st.homes[i];
            s += &format!("\nHome {i}: patience {}/{}", h.tolerance, h.max_tolerance);
        }
        None => s += "\n(no home in reach)",
    }
    let left = st.residents();
    s += &format!("\nHouseholds left: {left}");
    match st.takeover {
        Takeover::NotStarted if left > 0 && left <= HOLDOUTS => s += "\n[U] Takeover: the last holdouts",
        Takeover::Underway { progress } => s += &format!("\nTakeover underway ({progress})"),
        _ => {}
    }
    if let Some((n, until)) = &seen.note {
        if now < *until {
            s += &format!("\n{n}");
        }
    }
    if let Some(e) = epilogue(sim) {
        s += &format!("\n\n{e}");
    }
    for mut t in &mut label {
        if **t != s {
            **t = s.clone();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim::map::test_map;
    use sim::species::Species;
    use sim::SimConfig;

    fn sim() -> Sim {
        Sim::new(SimConfig { seed: 3, species: Species::Raccoon }, test_map()).unwrap()
    }

    #[test]
    fn every_sabotage_event_reads_as_a_note() {
        let evs = [
            SabotageEvent::Done { household: 0, kind: SabotageKind::DigLawn, damage: 10, tolerance: 90 },
            SabotageEvent::MovedOut { household: 0, people: 2, pets: 1 },
            SabotageEvent::Overgrown { household: 0, den: 1 },
            SabotageEvent::Sweep { household: 0 },
            SabotageEvent::Meeting { attendees: 4 },
            SabotageEvent::TakeoverStarted,
            SabotageEvent::TakeoverWon,
        ];
        for e in evs {
            assert!(!describe(&e).is_empty());
        }
    }

    #[test]
    fn planning_explains_why_not_and_never_panics() {
        let mut s = sim();
        let id = s.world().shared.player;
        s.world_mut_unlogged().shared.bodies.get_mut(&id).unwrap().pos = sim::map::Vec2::new(0.5, 0.5);
        assert!(home_in_reach(&s).is_none());
        assert!(plan_sabotage(&s, SabotageKind::DigLawn).unwrap_err().contains("No home"));
        let c = s.world().modules.humans.households[0].center;
        s.world_mut_unlogged().shared.bodies.get_mut(&id).unwrap().pos = c;
        let i = home_in_reach(&s).expect("a home in reach");
        assert_eq!(plan_sabotage(&s, SabotageKind::DigLawn), Ok(Command::Sabotage { kind: SabotageKind::DigLawn, household: i as u32 }));
        assert!(epilogue(&s).is_none());
    }
}
