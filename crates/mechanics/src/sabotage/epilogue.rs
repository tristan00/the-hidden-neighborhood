
use super::{Status, Takeover};
use crate::dens::{TerritoryCell, CELL_M};
use sim::map::{MapData, Vec2};
use crate::survival::RunOutcome;
use crate::Play;

pub const FLYOVER_SECONDS: f32 = 24.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Rewilded {
    pub homes: Vec<Vec2>,
    pub cells: Vec<TerritoryCell>,
}

pub fn rewilded(sim: &Play) -> Option<Rewilded> {
    let w = sim.world();
    match &sim.modules.survival.ended {
        Some(s) if s.outcome == RunOutcome::Takeover => {}
        _ => return None,
    }
    let homes = sim
        .modules
        .sabotage
        .homes
        .iter()
        .zip(&w.modules.humans.households)
        .filter(|(h, _)| matches!(h.status, Status::Left { .. }))
        .map(|(_, hh)| hh.center)
        .collect();
    Some(Rewilded { homes, cells: sim.modules.dens.territory(sim.map()) })
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub eye: (f32, f32, f32),
    pub look: (f32, f32, f32),
}

pub fn flyover(map: &MapData, t: f32) -> Pose {
    let f = if t.is_finite() { (t / FLYOVER_SECONDS).clamp(0.0, 1.0) } else { 0.0 };
    let (cx, cy) = (map.width * 0.5, map.height * 0.5);
    let radius = 0.3 * map.width.max(map.height).max(CELL_M);
    let angle = f * std::f32::consts::TAU * 0.75;
    let height = 25.0 + 90.0 * f;
    Pose { eye: (cx + radius * angle.cos(), cy + radius * angle.sin(), height), look: (cx, cy, 0.0) }
}

pub fn ending_note(sim: &Play) -> Option<String> {
    let end = sim.modules.survival.ended.as_ref()?;
    let sab = &sim.modules.sabotage;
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
