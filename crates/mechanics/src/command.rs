use sim::core::SimError;
use sim::{Gait, Stride, AXIS_MAX};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Move { x: i16, y: i16, gait: Gait },
    Steer { strides: [Stride; 3] },
    Jump,
    Eat,
    Drink,
    Open { thing: u32 },
    Knock { thing: u32 },
    Grab,
    DropCargo,
    Chatter,
    Swipe { x: i16, y: i16 },
    Greet,
}

fn fmt_stride(s: Stride) -> String {
    format!("{} {} {} {} {}", s.x, s.y, s.gait.as_str(), u8::from(s.jump), u8::from(s.hold))
}

fn parse_stride(w: &[&str]) -> Option<Stride> {
    let [x, y, g, j, h] = w else { return None };
    Some(Stride {
        x: x.parse().ok()?,
        y: y.parse().ok()?,
        gait: Gait::parse(g)?,
        jump: *j == "1",
        hold: *h == "1",
    })
}

impl Command {
    pub fn validate(&self) -> Result<(), SimError> {
        let check = |x: i16, y: i16| {
            if x.abs() > AXIS_MAX || y.abs() > AXIS_MAX {
                Err(SimError::InvalidCommand(format!("move axes out of range: ({x}, {y})")))
            } else {
                Ok(())
            }
        };
        match *self {
            Command::Move { x, y, .. } | Command::Swipe { x, y } => check(x, y),
            Command::Steer { strides } => {
                for s in strides {
                    check(s.x, s.y)?;
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    pub fn words(self) -> String {
        match self {
            Command::Move { x, y, gait } => format!("move {x} {y} {}", gait.as_str()),
            Command::Steer { strides } => format!("steer {} {} {}", fmt_stride(strides[0]), fmt_stride(strides[1]), fmt_stride(strides[2])),
            Command::Jump => "jump".into(),
            Command::Eat => "eat".into(),
            Command::Drink => "drink".into(),
            Command::Open { thing } => format!("open {thing}"),
            Command::Knock { thing } => format!("knock {thing}"),
            Command::Grab => "grab".into(),
            Command::DropCargo => "drop".into(),
            Command::Chatter => "chatter".into(),
            Command::Swipe { x, y } => format!("swipe {x} {y}"),
            Command::Greet => "greet".into(),
        }
    }

    pub fn parse(w: &[&str]) -> Option<Command> {
        match w {
            ["move", x, y, g] => Some(Command::Move { x: x.parse().ok()?, y: y.parse().ok()?, gait: Gait::parse(g)? }),
            ["steer", rest @ ..] if rest.len() == 15 => Some(Command::Steer {
                strides: [parse_stride(&rest[0..5])?, parse_stride(&rest[5..10])?, parse_stride(&rest[10..15])?],
            }),
            ["jump"] => Some(Command::Jump),
            ["eat"] => Some(Command::Eat),
            ["drink"] => Some(Command::Drink),
            ["open", t] => Some(Command::Open { thing: t.parse().ok()? }),
            ["knock", t] => Some(Command::Knock { thing: t.parse().ok()? }),
            ["grab"] => Some(Command::Grab),
            ["drop"] => Some(Command::DropCargo),
            ["chatter"] => Some(Command::Chatter),
            ["swipe"] => Some(Command::Swipe { x: 0, y: 0 }),
            ["swipe", x, y] => Some(Command::Swipe { x: x.parse().ok()?, y: y.parse().ok()? }),
            ["greet"] => Some(Command::Greet),
            _ => None,
        }
    }
}
