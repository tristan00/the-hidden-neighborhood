use crate::calls::CallKind;
use crate::core::ids::EntityId;
use crate::core::SimError;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gait {
    Sneak,
    Walk,
    Run,
}

impl Gait {
    pub fn as_str(self) -> &'static str {
        match self {
            Gait::Sneak => "sneak",
            Gait::Walk => "walk",
            Gait::Run => "run",
        }
    }
    pub fn parse(s: &str) -> Option<Gait> {
        match s {
            "sneak" => Some(Gait::Sneak),
            "walk" => Some(Gait::Walk),
            "run" => Some(Gait::Run),
            _ => None,
        }
    }
}

/// Maximum magnitude of a move axis (permille of full deflection).
pub const AXIS_MAX: i16 = 1000;

/// Largest coordinate of a call's place, in decimetres (10 km).
pub const MAX_PLACE_DM: i32 = 100_000;

/// Everything a player can ask of the sim. Commands are logged with their tick.
/// Integers only, so logs are exact and portable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    /// Move the player this tick. `x`,`y` are permille (-1000..=1000), +x east,
    /// +y north. Vectors longer than 1000 are normalised. Omit the command to stand still.
    Move { x: i16, y: i16, gait: Gait },
    /// Jump (with the move's direction): the body crouches, then leaves; what it can reach is the body's to judge.
    Jump,
    /// Start eating from thing `thing` (a pot's seeds, a bed's plants): goes on until it is empty, you move off or
    /// `StopEating`.
    Eat { thing: u32 },
    StopEating,
    /// Start a job on thing `thing`: dig it up, lift its lid, rummage in it (see `humans::JobKind`). Goes on until
    /// done, you move off or `StopEating`.
    Job { thing: u32, kind: crate::humans::JobKind },
    /// Push thing `thing` over (a pot, a bin, a chair): loud.
    Knock { thing: u32 },
    /// Your alarm call: loud, carries far.
    Chatter,
    /// Skip the inactive hours straight to the species' next active-hours start.
    /// Errors with `NotInactive` during active hours.
    SkipToActive,
    /// Eat or drink at the best source within reach (the sim journals `Ate`, `Drank` or `UseFailed`).
    Interact,
    /// Share a portion of the food you last ate with the nearest crew animal in reach (journals trust changes
    /// or `ShareFailed`).
    Share,
    /// Promise the nearest crew animal in reach to come back with food within a couple of days.
    Promise,
    /// Make a call (see calls): a signal, a directed request to one animal (who, with a place and an errand
    /// in kind), optionally relayed through the crew. The place is in decimetres. Calls only ask; animals
    /// answer late, may mishear or forget, and the player never controls them.
    Call { kind: CallKind, who: Option<EntityId>, x_dm: i32, y_dm: i32, relay: bool },
    /// Stage a role for a crew animal in the scheme about to be pitched (`None` takes it off the draft).
    AssignRole { who: EntityId, role: Option<crate::schemes::SchemeRole> },
    /// Pitch the scheme `template` (index into the bundled templates) to the animals gathered around you:
    /// the target and the escape route are places in decimetres, `signal` is the agreed alarm. Each
    /// animal accepts or refuses (journaled); the accepted ones then carry it out live.
    Pitch { template: u8, target_x_dm: i32, target_y_dm: i32, escape_x_dm: i32, escape_y_dm: i32, signal: crate::schemes::Signal },
    /// Split the cached loot beside you among those who helped.
    SplitLoot { mode: crate::loot::SplitMode },
    /// Do a sabotage scheme at household `household` (index into the humans' households). Harmless to people and pets.
    Sabotage { kind: crate::sabotage::SabotageKind, household: u32 },
    /// Launch the final takeover of the last holdouts (see `sabotage`).
    Takeover,
}

impl Command {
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
