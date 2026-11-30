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
pub struct Stride {
    pub x: i16,
    pub y: i16,
    pub gait: Gait,
    pub jump: bool,
    pub hold: bool,
}

impl Stride {
    pub fn going(x: i16, y: i16, gait: Gait) -> Stride {
        Stride { x, y, gait, jump: false, hold: true }
    }

    pub fn moves(&self) -> bool {
        (self.x, self.y) != (0, 0)
    }

    pub fn scaled(self, k: f32) -> Stride {
        let len = (self.x as f32).hypot(self.y as f32).max(1.0);
        let k = k * (AXIS_MAX as f32 / len).min(1.0);
        Stride { x: (self.x as f32 * k).round() as i16, y: (self.y as f32 * k).round() as i16, ..self }
    }

    pub fn input(self, manual: bool) -> crate::motion::Input {
        let at = |v: i16| v as f32 / AXIS_MAX as f32;
        crate::motion::Input { dir: crate::map::Vec2::new(at(self.x), at(self.y)), run: self.gait == Gait::Run, sneak: self.gait == Gait::Sneak, jump: self.jump, cut: !self.hold, manual }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Steer { strides: [Stride; 3], manual: bool },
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
            Command::Steer { strides, .. } => match strides.iter().find(|s| s.x.abs() > AXIS_MAX || s.y.abs() > AXIS_MAX) {
                Some(s) => Err(SimError::InvalidCommand(format!("move axes must be within +-{AXIS_MAX}, got ({}, {})", s.x, s.y))),
                None => Ok(()),
            },
            _ => Ok(()),
        }
    }
}
