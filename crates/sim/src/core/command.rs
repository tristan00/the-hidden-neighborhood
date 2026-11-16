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

/// Everything a player can ask of the sim. Commands are logged with their tick.
/// Integers only, so logs are exact and portable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    /// Move the player this tick. `x`,`y` are permille (-1000..=1000), +x east,
    /// +y north. Vectors longer than 1000 are normalised. Omit the command to stand still.
    Move { x: i16, y: i16, gait: Gait },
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
            Command::SkipToActive | Command::Interact | Command::Share | Command::Promise => Ok(()),
        }
    }
}
