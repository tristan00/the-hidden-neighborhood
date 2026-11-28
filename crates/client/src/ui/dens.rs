
use bevy::prelude::*;
use mechanics::dens::{ClearMethod, DenEvent, DenState, TerritoryCell};
use mechanics::EventKind;

use super::style::*;
use crate::knowledge::{Knowledge, PlaceKind};
use crate::session::Session;

#[derive(Resource, Default, Clone, Debug)]
pub struct DenOverlay {
    pub cells: Vec<TerritoryCell>,
    pub revision: u64,
}

#[derive(Resource, Default)]
struct Notes {
    seen: usize,
    text: Option<(String, f32)>,
}

#[derive(Component)]
struct DenNote;

pub struct DensUiPlugin;

impl Plugin for DensUiPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<DenOverlay>()
            .init_resource::<Notes>()
            .add_systems(Startup, spawn_note)
            .add_systems(Update, (refresh_overlay, show_notes));
    }
}

pub fn describe(e: &DenEvent) -> String {
    match e {
        DenEvent::Claimed { shelter, .. } => format!("You've made a den ({shelter:?})."),
        DenEvent::Improved { improvement, .. } => format!("You made your den better: {}.", improvement.label()),
        DenEvent::CrewSettled { crew, .. } => format!("A friend settles in nearby ({crew} in the den)."),
        DenEvent::Discovered { .. } => "Someone found your den. Time to think about moving.".to_string(),
        DenEvent::Cleared { method, .. } => match method {
            ClearMethod::Blocked | ClearMethod::OneWayDoor | ClearMethod::PestControl => {
                format!("Your den has been {}. You'll have to move.", method.label())
            }
        },
        DenEvent::TerritoryGrew { .. } => "Your territory is spreading.".to_string(),
    }
}

fn refresh_overlay(session: Res<Session>, mut overlay: ResMut<DenOverlay>, mut knowledge: ResMut<Knowledge>, mut last: Local<u64>) {
    let sim = session.sim();
    let tick = sim.world().shared.tick;
    if *last == tick / 20 + 1 {
        return;
    }
    *last = tick / 20 + 1;
    let dens = &sim.modules.dens;
    let cells = dens.territory(sim.map());
    if cells != overlay.cells {
        overlay.cells = cells;
        overlay.revision += 1;
    }
    for d in dens.dens.iter().filter(|d| d.state != DenState::Cleared) {
        let label = format!("den ({:?}){}", d.shelter, if d.crew > 0 { format!(", {} friends", d.crew) } else { String::new() });
        if !knowledge.places.iter().any(|p| p.kind == PlaceKind::Den && p.label == label && (p.pos.x - d.pos.x).abs() < 1.0 && (p.pos.y - d.pos.y).abs() < 1.0) {
            knowledge.learn_place(PlaceKind::Den, d.pos, label);
        }
    }
    let gone: Vec<_> = dens.dens.iter().filter(|d| d.state == DenState::Cleared).map(|d| d.pos).collect();
    let before = knowledge.places.len();
    knowledge.places.retain(|p| p.kind != PlaceKind::Den || !gone.iter().any(|g| (p.pos.x - g.x).abs() < 1.0 && (p.pos.y - g.y).abs() < 1.0));
    if knowledge.places.len() != before {
        knowledge.revision += 1;
    }
}

fn spawn_note(mut commands: Commands) {
    commands
        .spawn((
            Node { left: Val::Px(16.0), bottom: Val::Px(16.0), ..panel() },
            BackgroundColor(PANEL_BG),
            panel_border(),
            GlobalZIndex(super::overhead::HUD_Z),
            Visibility::Hidden,
        ))
        .with_children(|p| {
            p.spawn((Text::new(""), text(SMALL_SIZE, INK), DenNote));
        });
}

fn show_notes(
    session: Res<Session>,
    time: Res<Time>,
    mut notes: ResMut<Notes>,
    mut label: Query<(&mut Text, &ChildOf), With<DenNote>>,
    mut panel_vis: Query<&mut Visibility>,
) {
    let journal = &session.sim().journal();
    let start = notes.seen.min(journal.len());
    let now = time.elapsed_secs();
    for e in &journal[start..] {
        if let EventKind::Den(d) = &e.kind {
            notes.text = Some((describe(d), now + 6.0));
        }
    }
    notes.seen = journal.len();
    let live = notes.text.as_ref().filter(|(_, until)| now < *until).map(|(t, _)| t.clone());
    for (mut t, parent) in &mut label {
        if let Ok(mut v) = panel_vis.get_mut(parent.parent()) {
            *v = if live.is_some() { Visibility::Inherited } else { Visibility::Hidden };
        }
        if let Some(s) = &live {
            if **t != *s {
                **t = s.clone();
            }
        }
    }
}
