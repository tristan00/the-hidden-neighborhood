use crate::calls::{CallKind, Errand};
use crate::combat::Strike;
use crate::diplomacy::Deal;
use crate::ops::{templates, Role};
use crate::profile::Domain;
use crate::sabotage::SabotageKind;
use sim::humans::JobKind;
use sim::{EntityId, SimError};
pub use sim::{Gait, Stride, AXIS_MAX};

pub const MAX_PLACE_DM: i32 = 100_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Move { x: i16, y: i16, gait: Gait },
    Steer { strides: [Stride; 3] },
    Jump,
    Eat { thing: u32 },
    StopEating,
    Job { thing: u32, kind: JobKind },
    Knock { thing: u32 },
    Chatter,
    SkipToActive,
    Interact,
    Call { kind: CallKind, who: Option<EntityId>, x_dm: i32, y_dm: i32 },
    Collect,
    Deposit,
    Join,
    Leave,
    TakeTask { id: u32 },
    DropTask,
    JoinOp { id: u32 },
    LeadOp { id: u32 },
    AssignRole { who: EntityId, role: Option<Role> },
    StartOp,
    Sabotage { kind: SabotageKind, household: u32 },
    LeadInitiative { domain: Domain },
    Relinquish,
    LeadSquad,
    PostTask { domain: Domain, x_dm: i32, y_dm: i32 },
    AssignTask { id: u32, who: EntityId },
    CancelTask { id: u32 },
    PostOp { template: u8, x_dm: i32, y_dm: i32 },
    Delegate { who: EntityId },
    Invite { squad: u32 },
    CancelOp { id: u32 },
    Allocate { who: EntityId, domain: Domain },
    Appoint { domain: Domain, who: EntityId },
    Quota { domain: Domain, n: u8 },
    Feed { who: EntityId },
    Recruit { who: EntityId },
    Attack { strike: Strike, who: EntityId },
    Gift,
    Propose { deal: Deal, squad: u32 },
}

impl Command {
    pub fn to_sim(self) -> Option<sim::Command> {
        Some(match self {
            Command::Move { x, y, gait } => sim::Command::Steer { strides: [Stride::going(x, y, gait); 3], manual: false },
            Command::Steer { strides } => sim::Command::Steer { strides, manual: true },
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

    pub fn steers(self) -> bool {
        matches!(self, Command::Move { .. } | Command::Steer { .. })
    }

    pub fn is_action(self) -> bool {
        self.to_sim().is_none() && !matches!(self, Command::Interact | Command::Call { .. })
    }

    pub fn validate(&self) -> Result<(), SimError> {
        match *self {
            Command::Move { .. } | Command::Steer { .. } => self.to_sim().map_or(Ok(()), |c| c.validate()),
            Command::Call { kind, who, x_dm, y_dm } => {
                let bad = |m: &str| Err(SimError::InvalidCommand(format!("call {}: {m}", kind.word())));
                if kind == CallKind::Send(Errand::Scheme) {
                    return bad("operation posts are given by the operation, not by hand");
                }
                if kind.is_directed() != who.is_some() {
                    return bad(if who.is_some() { "only directed requests name an animal" } else { "a directed request needs an animal" });
                }
                if !kind.has_place() && (x_dm != 0 || y_dm != 0) {
                    return bad("this call names no place; x and y must be 0");
                }
                if x_dm.abs() > MAX_PLACE_DM || y_dm.abs() > MAX_PLACE_DM {
                    return bad("place is out of range");
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    pub fn words(&self) -> String {
        match *self {
            Command::Move { x, y, gait } => format!("move {x} {y} {}", gait.as_str()),
            Command::Steer { strides } => strides.iter().fold("steer".into(), |w, s| format!("{w} {} {} {} {}", s.x, s.y, s.gait.as_str(), ["-", "j", "h", "jh"][s.jump as usize + 2 * s.hold as usize])),
            Command::Jump => "jump".into(),
            Command::Eat { thing } => format!("eat {thing}"),
            Command::StopEating => "stop_eating".into(),
            Command::Job { thing, kind } => format!("job {} {thing}", kind.word()),
            Command::Knock { thing } => format!("knock {thing}"),
            Command::Chatter => "chatter".into(),
            Command::SkipToActive => "skip".into(),
            Command::Interact => "use".into(),
            Command::Call { kind, who, x_dm, y_dm } => format!("call {} {} {x_dm} {y_dm}", kind.word(), who.map_or("-".to_string(), |w| w.0.to_string())),
            Command::Collect => "collect".into(),
            Command::Deposit => "deposit".into(),
            Command::Join => "join".into(),
            Command::Leave => "leave".into(),
            Command::TakeTask { id } => format!("task {id}"),
            Command::DropTask => "drop".into(),
            Command::JoinOp { id } => format!("join_op {id}"),
            Command::LeadOp { id } => format!("lead_op {id}"),
            Command::AssignRole { who, role } => format!("role {} {}", who.0, role.map_or("-", Role::word)),
            Command::StartOp => "start_op".into(),
            Command::Sabotage { kind, household } => format!("sabotage {} {household}", kind.word()),
            Command::LeadInitiative { domain } => format!("lead_initiative {}", domain.word()),
            Command::Relinquish => "relinquish".into(),
            Command::LeadSquad => "lead_squad".into(),
            Command::PostTask { domain, x_dm, y_dm } => format!("post {} {x_dm} {y_dm}", domain.word()),
            Command::AssignTask { id, who } => format!("assign {id} {}", who.0),
            Command::CancelTask { id } => format!("cancel {id}"),
            Command::PostOp { template, x_dm, y_dm } => format!("post_op {} {x_dm} {y_dm}", templates().get(template as usize).map_or("?", |t| t.id.as_str())),
            Command::Delegate { who } => format!("delegate {}", who.0),
            Command::Invite { squad } => format!("invite {squad}"),
            Command::CancelOp { id } => format!("cancel_op {id}"),
            Command::Allocate { who, domain } => format!("allocate {} {}", who.0, domain.word()),
            Command::Appoint { domain, who } => format!("appoint {} {}", domain.word(), who.0),
            Command::Quota { domain, n } => format!("quota {} {n}", domain.word()),
            Command::Feed { who } => format!("feed {}", who.0),
            Command::Recruit { who } => format!("recruit {}", who.0),
            Command::Attack { strike, who } => format!("{} {}", strike.word(), who.0),
            Command::Gift => "gift".into(),
            Command::Propose { deal, squad } => format!("propose {} {squad}", deal.word()),
        }
    }

    pub fn parse(words: &[&str]) -> Option<Command> {
        fn n<T: std::str::FromStr>(s: &str) -> Option<T> {
            s.parse().ok()
        }
        Some(match *words {
            ["move", x, y, g] => Command::Move { x: n(x)?, y: n(y)?, gait: Gait::parse(g)? },
            ["steer", ref rest @ ..] => {
                let one = |w: &[&str]| match *w {
                    [x, y, g, flags] => Some(Stride { x: n(x)?, y: n(y)?, gait: Gait::parse(g)?, jump: flags.contains('j'), hold: flags.contains('h') }),
                    _ => None,
                };
                let strides: Option<Vec<Stride>> = rest.chunks(4).map(one).collect();
                Command::Steer { strides: strides?.try_into().ok()? }
            }
            ["jump"] => Command::Jump,
            ["eat", t] => Command::Eat { thing: n(t)? },
            ["stop_eating"] => Command::StopEating,
            ["job", k, t] => Command::Job { thing: n(t)?, kind: JobKind::parse(k)? },
            ["knock", t] => Command::Knock { thing: n(t)? },
            ["chatter"] => Command::Chatter,
            ["skip"] => Command::SkipToActive,
            ["use"] => Command::Interact,
            ["call", k, who, x, y] => Command::Call {
                kind: CallKind::parse(k)?,
                who: if who == "-" { None } else { Some(EntityId(n(who)?)) },
                x_dm: n(x)?,
                y_dm: n(y)?,
            },
            ["collect"] => Command::Collect,
            ["deposit"] => Command::Deposit,
            ["join"] => Command::Join,
            ["leave"] => Command::Leave,
            ["task", id] => Command::TakeTask { id: n(id)? },
            ["drop"] => Command::DropTask,
            ["join_op", id] => Command::JoinOp { id: n(id)? },
            ["lead_op", id] => Command::LeadOp { id: n(id)? },
            ["role", who, role] => Command::AssignRole { who: EntityId(n(who)?), role: if role == "-" { None } else { Some(Role::parse(role)?) } },
            ["start_op"] => Command::StartOp,
            ["sabotage", k, h] => Command::Sabotage { kind: SabotageKind::parse(k)?, household: n(h)? },
            ["lead_initiative", d] => Command::LeadInitiative { domain: Domain::parse(d)? },
            ["relinquish"] => Command::Relinquish,
            ["lead_squad"] => Command::LeadSquad,
            ["post", d, x, y] => Command::PostTask { domain: Domain::parse(d)?, x_dm: n(x)?, y_dm: n(y)? },
            ["assign", id, who] => Command::AssignTask { id: n(id)?, who: EntityId(n(who)?) },
            ["cancel", id] => Command::CancelTask { id: n(id)? },
            ["post_op", t, x, y] => Command::PostOp { template: templates().iter().position(|x| x.id == t)? as u8, x_dm: n(x)?, y_dm: n(y)? },
            ["delegate", who] => Command::Delegate { who: EntityId(n(who)?) },
            ["invite", squad] => Command::Invite { squad: n(squad)? },
            ["cancel_op", id] => Command::CancelOp { id: n(id)? },
            ["allocate", who, d] => Command::Allocate { who: EntityId(n(who)?), domain: Domain::parse(d)? },
            ["appoint", d, who] => Command::Appoint { domain: Domain::parse(d)?, who: EntityId(n(who)?) },
            ["quota", d, k] => Command::Quota { domain: Domain::parse(d)?, n: n(k)? },
            ["feed", who] => Command::Feed { who: EntityId(n(who)?) },
            ["recruit", who] => Command::Recruit { who: EntityId(n(who)?) },
            [strike @ ("bite" | "claw"), who] => Command::Attack { strike: Strike::parse(strike)?, who: EntityId(n(who)?) },
            ["gift"] => Command::Gift,
            ["propose", deal, squad] => Command::Propose { deal: Deal::parse(deal)?, squad: n(squad)? },
            _ => return None,
        })
    }
}
