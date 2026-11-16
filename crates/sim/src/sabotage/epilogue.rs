//! Endings of a run as seen through sabotage: the rewilded map shown by the epilogue flyover after a won
//! takeover, and the notes for a season that ends (or a run that is lost) without one. Pure functions of the
//! sim state, so the client only draws what is computed here. Spec: `docs/tasks/sabotage.md`.

use super::{Status, Takeover};
use crate::dens::{TerritoryCell, CELL_M};
use crate::map::{MapData, Vec2};
use crate::survival::RunOutcome;
use crate::Sim;

/// Length of the epilogue flyover in seconds.
pub const FLYOVER_SECONDS: f32 = 24.0;

/// What the neighbourhood became.
#[derive(Clone, Debug, PartialEq)]
pub struct Rewilded {
    /// Centres of the homes that stand empty and overgrown.
    pub homes: Vec<Vec2>,
    /// Territory cells now green (`CELL_M` squares).
    pub cells: Vec<TerritoryCell>,
}

/// The rewilded map; `None` unless the run ended in a won takeover.
pub fn rewilded(sim: &Sim) -> Option<Rewilded> {
    let w = sim.world();
    match &w.modules.survival.ended {
        Some(s) if s.outcome == RunOutcome::Takeover => {}
        _ => return None,
    }
    let homes = w
        .modules
        .sabotage
        .homes
        .iter()
        .zip(&w.modules.humans.households)
        .filter(|(h, _)| matches!(h.status, Status::Left { .. }))
        .map(|(_, hh)| hh.center)
        .collect();
    Some(Rewilded { homes, cells: w.modules.dens.territory(sim.map()) })
}

/// Camera pose of the flyover: `eye` and `look` are (x, y) on the map plus a height in metres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub eye: (f32, f32, f32),
    pub look: (f32, f32, f32),
}

/// The flyover at `t` seconds: a slow rising orbit round the middle of the map. `t` is clamped to the flyover.
pub fn flyover(map: &MapData, t: f32) -> Pose {
    let f = if t.is_finite() { (t / FLYOVER_SECONDS).clamp(0.0, 1.0) } else { 0.0 };
    let (cx, cy) = (map.width * 0.5, map.height * 0.5);
    let radius = 0.3 * map.width.max(map.height).max(CELL_M);
    let angle = f * std::f32::consts::TAU * 0.75;
    let height = 25.0 + 90.0 * f;
    Pose { eye: (cx + radius * angle.cos(), cy + radius * angle.sin(), height), look: (cx, cy, 0.0) }
}

/// A closing note for the run's end card when it did not end in a won takeover; `None` for a won takeover
/// (the epilogue covers it) or a run still going.
pub fn ending_note(sim: &Sim) -> Option<String> {
    let w = sim.world();
    let end = w.modules.survival.ended.as_ref()?;
    let sab = &w.modules.sabotage;
    let (left, here) = (sab.homes.len() - sab.residents(), sab.residents());
    match end.outcome {
        RunOutcome::Takeover => None,
        RunOutcome::SeasonComplete => Some(if here == 0 {
            "The street was already empty when the season turned.".to_string()
        } else if left == 0 {
            format!("The season turns and all {here} households are still here, unmoved. Next year, perhaps.")
        } else {
            format!(
                "The season turns with {here} households still holding out and {left} homes given back to the green. The street is yours only in part."
            )
        }),
        RunOutcome::Died(_) => match sab.takeover {
            Takeover::Underway { .. } => {
                Some("The takeover fell apart without you, and the last holdouts stayed.".to_string())
            }
            _ => None,
        },
    }
}
