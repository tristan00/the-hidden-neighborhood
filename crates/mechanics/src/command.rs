use crate::calls::CallKind;
use sim::{EntityId, SimError};
pub use sim::{Gait, AXIS_MAX};

pub const MAX_PLACE_DM: i32 = 100_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Move { x: i16, y: i16, gait: Gait },
    Jump,
    Eat { thing: u32 },
    StopEating,
    Job { thing: u32, kind: sim::humans::JobKind },
    Knock { thing: u32 },
    Chatter,
    SkipToActive,
    Interact,
    Share,
    Promise,
    Call { kind: CallKind, who: Option<EntityId>, x_dm: i32, y_dm: i32, relay: bool },
    AssignRole { who: EntityId, role: Option<crate::schemes::SchemeRole> },
    Pitch { template: u8, target_x_dm: i32, target_y_dm: i32, escape_x_dm: i32, escape_y_dm: i32, signal: crate::schemes::Signal },
    SplitLoot { mode: crate::loot::SplitMode },
    Sabotage { kind: crate::sabotage::SabotageKind, household: u32 },
    Takeover,
}

impl Command {
    pub fn to_sim(self) -> Option<sim::Command> {
        Some(match self {
            Command::Move { x, y, gait } => sim::Command::Move { x, y, gait },
            Command::Jump => sim::Command::Jump,
            Command::Eat { thing } => sim::Command::Eat { thing },
            Command::StopEating => sim::Command::StopEating,
            Command::Job { thing, kind } => sim::Command::Job { thing, kind },
            Command::Knock { thing } => sim::Command::Knock { thing },
            Command::Chatter => sim::Command::Chatter,
            Command::SkipToActive => sim::Command::SkipToActive,
            _ => return None,
        })
    }

    pub fn validate(&self) -> Result<(), SimError> {
        match *self {
            Command::Move { x, y, .. } => {
                if x.abs() > AXIS_MAX || y.abs() > AXIS_MAX {
                    Err(SimError::InvalidCommand(format!(
                        "move axes must be within +-{AXIS_MAX}, got ({x}, {y})"
                    )))
                } else {
                    Ok(())
                }
            }
            Command::Call { kind, who, x_dm, y_dm, relay } => {
                let bad = |m: &str| Err(SimError::InvalidCommand(format!("call {}: {m}", kind.word())));
                if kind == CallKind::Send(crate::calls::Errand::Scheme) {
                    return bad("scheme errands are issued by schemes, not by hand");
                }
                if kind.is_directed() != who.is_some() {
                    return bad(if who.is_some() { "only directed requests name an animal" } else { "a directed request needs an animal" });
                }
                if relay && !kind.is_directed() {
                    return bad("only directed requests can be relayed");
                }
                if !kind.has_place() && (x_dm != 0 || y_dm != 0) {
                    return bad("this call names no place; x and y must be 0");
                }
                if x_dm.abs() > MAX_PLACE_DM || y_dm.abs() > MAX_PLACE_DM {
                    return bad("place is out of range");
                }
                Ok(())
            }
            Command::Pitch { target_x_dm, target_y_dm, escape_x_dm, escape_y_dm, .. } => {
                if [target_x_dm, target_y_dm, escape_x_dm, escape_y_dm].iter().any(|v| !(0..=MAX_PLACE_DM).contains(v)) {
                    return Err(SimError::InvalidCommand("pitch: target and escape route must be inside the map".into()));
                }
                Ok(())
            }
            Command::Jump | Command::Eat { .. } | Command::StopEating | Command::Knock { .. } | Command::Chatter | Command::Job { .. } => Ok(()),
            Command::SkipToActive | Command::Interact | Command::Share | Command::Promise | Command::AssignRole { .. } | Command::SplitLoot { .. } | Command::Sabotage { .. } | Command::Takeover => Ok(()),
        }
    }
}
