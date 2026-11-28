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

pub const AXIS_MAX: i16 = 1000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Move { x: i16, y: i16, gait: Gait },
    Jump,
    Eat { thing: u32 },
    StopEating,
    Job { thing: u32, kind: crate::humans::JobKind },
    Knock { thing: u32 },
    Chatter,
    SkipToActive,
}

impl Command {
    pub fn validate(&self) -> Result<(), SimError> {
        match *self {
            Command::Move { x, y, .. } => {
                if x.abs() > AXIS_MAX || y.abs() > AXIS_MAX {
                    Err(SimError::InvalidCommand(format!("move axes must be within +-{AXIS_MAX}, got ({x}, {y})")))
                } else {
                    Ok(())
                }
            }
            _ => Ok(()),
        }
    }
}
