//! Tricks UI: a hand-written note when the animal learns a trick, saying what it can now try. Tricks only
//! ever unlock interactions, so the note names the interaction and never a bonus. Reads sim state only.
//!
//! `learned_note` and `progress_lines` are pure so tests (and the notebook page) can use them.

use bevy::prelude::*;
use sim::tricks::{trick_db, Interaction, TricksState};
use sim::EventKind;

use super::style::*;
use crate::session::Session;

pub struct TricksUiPlugin;

impl Plugin for TricksUiPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Notes>().add_systems(Startup, spawn_note).add_systems(Update, show_notes);
    }
}

#[derive(Resource, Default)]
struct Notes {
    seen: usize,
    text: Option<(String, f32)>,
}

#[derive(Component)]
struct TrickNote;

/// What the animal can now try, in the notebook's voice.
pub fn interaction_phrase(i: Interaction) -> &'static str {
    match i {
        Interaction::OpenLatch => "open a latch",
        Interaction::LiftLid => "lift a loose bin lid",
        Interaction::UnhookStrap => "unhook a bungee cord from a bin",
        Interaction::TipBin => "tip a bin over",
        Interaction::GnawThrough => "gnaw through bags and cables",
        Interaction::WashFood => "wash food in water",
        Interaction::ReadBinDay => "tell which night is bin night",
        Interaction::CacheFood => "bury food for later",
        Interaction::FakeCache => "fake a cache when watched",
        Interaction::ListenForPrey => "pinpoint small prey by ear",
        Interaction::FollowScent => "follow a scent trail",
        Interaction::DigUnder => "dig under a fence",
        Interaction::DigGrubs => "dig grubs out of a lawn",
        Interaction::ReuseBurrow => "move into an abandoned burrow",
        Interaction::FreezeStill => "freeze when someone looks",
        Interaction::PlayDead => "play dead",
        Interaction::CurlUp => "curl into a ball",
        Interaction::WarnOff => "warn something off",
        Interaction::ClimbPipe => "climb a pipe",
        Interaction::WireRoute => "cross by wires",
        Interaction::RoofJump => "jump between roofs",
        Interaction::SqueezeDoor => "squeeze through a pet door",
        Interaction::SwimRoute => "swim a drain",
        Interaction::GapRoute => "use the gaps in fences and hedges",
        Interaction::ForageHigh => "feed high in a fruit tree",
        Interaction::FeederBypass => "get past a feeder baffle",
        Interaction::FindBowl => "find a pet's food bowl",
        Interaction::CarryBedding => "carry bedding home",
        Interaction::BuildNest => "build a nest in a hedge",
        Interaction::MarkTerritory => "mark your patch",
        Interaction::ReingestDroppings => "re-eat soft droppings to digest leaves",
    }
}

/// The note for a freshly learned trick, or `None` for an id that is not in the data.
pub fn learned_note(trick_id: &str) -> Option<String> {
    let t = trick_db().get(trick_id)?;
    Some(format!("You've picked up a trick: {}. Now you can {}.", t.name.to_lowercase(), interaction_phrase(t.unlocks)))
}

/// One line per trick still being learned, with how far along it is ("about half way"), and one per known
/// trick. Empty when there is nothing to say.
pub fn progress_lines(state: &TricksState, species_id: &str) -> Vec<String> {
    let mut out = Vec::new();
    for t in trick_db().for_species(species_id) {
        let p = state.progress_of(&t.id).unwrap_or(0.0);
        if state.knows(&t.id) {
            out.push(format!("{}: can {}", t.name, interaction_phrase(t.unlocks)));
        } else if p > 0.0 {
            let how = if p < 0.34 { "just started" } else if p < 0.67 { "about half way" } else { "nearly there" };
            out.push(format!("{}: {how}", t.name));
        }
    }
    out
}

fn spawn_note(mut commands: Commands) {
    commands
        .spawn((
            Node { right: Val::Px(16.0), bottom: Val::Px(16.0), ..panel() },
            BackgroundColor(PANEL_BG),
            panel_border(),
            GlobalZIndex(super::overhead::HUD_Z),
            Visibility::Hidden,
        ))
        .with_children(|p| {
            p.spawn((Text::new(""), text(SMALL_SIZE, INK), TrickNote));
        });
}

fn show_notes(
    session: Res<Session>,
    time: Res<Time>,
    mut notes: ResMut<Notes>,
    mut label: Query<(&mut Text, &ChildOf), With<TrickNote>>,
    mut panel_vis: Query<&mut Visibility>,
) {
    let journal = &session.sim().world().shared.journal;
    let start = notes.seen.min(journal.len());
    let now = time.elapsed_secs();
    for e in &journal[start..] {
        if let EventKind::TrickLearned { trick } = &e.kind {
            // A trick id the data does not know would be a sim bug: say so rather than show nothing.
            let line = learned_note(trick).unwrap_or_else(|| format!("You learned something ({trick}), but nobody wrote it down."));
            notes.text = Some((line, now + 8.0));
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_interaction_has_a_phrase_and_every_trick_a_note() {
        for i in Interaction::ALL {
            assert!(!interaction_phrase(*i).is_empty());
        }
        for t in &trick_db().tricks {
            let n = learned_note(&t.id).unwrap();
            assert!(n.contains(&t.name.to_lowercase()) && n.contains(interaction_phrase(t.unlocks)), "{n}");
        }
        assert_eq!(learned_note("no_such_trick"), None);
    }

    #[test]
    fn progress_lines_name_started_and_known_tricks_only() {
        let mut s = TricksState::default();
        assert!(progress_lines(&s, "raccoon").is_empty());
        let mut sim = sim::Sim::new(
            sim::SimConfig { seed: 1, species: sim::species::Species::Raccoon },
            sim::map::test_map(),
        )
        .unwrap();
        let tick = sim.tick();
        for _ in 0..2 {
            sim.world_mut_unlogged().shared.journal.push(sim::Event { tick, kind: EventKind::Ate { kind: sim::survival::FoodKind::Bin } });
            sim.step(&[]).unwrap();
        }
        s = sim.world().modules.tricks.clone();
        let lines = progress_lines(&s, "raccoon");
        assert!(lines.iter().any(|l| l.contains("can open a latch")), "{lines:?}");
        assert!(lines.iter().any(|l| l.contains("half way") || l.contains("just started") || l.contains("nearly")), "{lines:?}");
    }
}
