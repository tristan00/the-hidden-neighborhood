use std::sync::OnceLock;

use crate::calls::{CallKind, CallsState, DropReason, Errand};
use crate::core::{Event, EventKind, SimError};
use crate::crew::{self, dist, CrewState};
use crate::dens::DensState;
use crate::profile::{named, Cargo, Domain, Skill, PRACTICE};
use crate::sabotage::{SabotageKind, SabotageState};
use crate::squad::{Loc, SquadEvent, SquadsState};
use crate::world::Shared;
use sim::core::hash::{Hasher, StateHash};
use sim::core::ids::EntityId;
use sim::humans::defence::Place;
use sim::humans::{Alert, HumansState, NoiseSource, PetKind, Presence, ThingKind};
use sim::humans::nav::centroid;
use sim::map::{MapData, PropKind, Vec2, YardKind};
use sim::ron::{self, Value};
use sim::species::{Ability, Kind, SpeciesDef};

pub const POST_M: f32 = 2.5;
pub const GATHER_TICKS: u64 = 1200;
pub const READY_WAIT: u64 = 600;
pub const READY_PER_M: f32 = 30.0;
pub const APPROACH_SLACK: u64 = 2400;
pub const HAUL_TIMEOUT: u64 = 6000;
pub const SIGHT_M: f32 = 30.0;
pub const NOISE_EVERY: u64 = 30;
pub const NOISE_RADIUS: f32 = 5.0;
pub const STINGERS: [f32; 3] = [0.35, 0.65, 0.9];
pub const OP_CRED: f32 = 4.0;
pub const LEAD_BONUS: f32 = 4.0;
pub const BLOWN_CRED: f32 = 1.0;
const ALARM_EVERY: u64 = 100;
const TOGETHER_BOND: f32 = 0.05;
const PROVOKE_RELATION: f32 = -0.2;

named!(Role { Raider => "raider", Lookout => "lookout", Carrier => "carrier", Distraction => "distraction" });

#[derive(Clone, Debug, PartialEq)]
pub struct Template {
    pub id: String,
    pub name: String,
    pub domain: Domain,
    pub target: Target,
    pub loot_kg: f32,
    pub steps: Vec<(Role, u32)>,
    pub night_only: bool,
    pub heat_rate: f32,
    pub slots: Vec<(Role, u8)>,
    pub raider_needs: Vec<Ability>,
    pub blurb: String,
}

impl Template {
    pub fn work_ticks(&self) -> u32 {
        self.steps.iter().map(|s| s.1).sum()
    }

    pub fn slots_for(&self, role: Role) -> u8 {
        self.slots.iter().filter(|(r, _)| *r == role).map(|(_, n)| *n).sum()
    }

    pub fn fits(&self, role: Role, def: &SpeciesDef) -> bool {
        self.slots_for(role) > 0
            && (role != Role::Raider
                || if self.raider_needs.is_empty() { def.kind != Kind::Bird } else { self.raider_needs.iter().any(|n| def.has_ability(*n)) })
    }
}

const THINGS: [ThingKind; 11] = [
    ThingKind::Pot,
    ThingKind::RaisedBed,
    ThingKind::TrashCan,
    ThingKind::Dumpster,
    ThingKind::Compost,
    ThingKind::GardenChair,
    ThingKind::GardenTable,
    ThingKind::Bbq,
    ThingKind::PetBowl,
    ThingKind::Kennel,
    ThingKind::WashingLine,
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Target {
    Thing(ThingKind),
    Bench,
    Deck,
}

impl Target {
    fn parse(name: &str) -> Option<Target> {
        match name {
            "Bench" => Some(Target::Bench),
            "Deck" => Some(Target::Deck),
            _ => THINGS.into_iter().find(|k| format!("{k:?}") == name).map(Target::Thing),
        }
    }

    pub fn name(self) -> String {
        match self {
            Target::Thing(k) => format!("{k:?}"),
            t => format!("{t:?}"),
        }
    }

    pub fn spots(self, map: &MapData, humans: &HumansState) -> Vec<Vec2> {
        let prop = match self {
            Target::Bench => Some(PropKind::Bench),
            Target::Thing(ThingKind::TrashCan) => Some(PropKind::Bin),
            Target::Thing(ThingKind::Compost) => Some(PropKind::Compost),
            Target::Thing(ThingKind::Dumpster) => Some(PropKind::Dumpster),
            _ => None,
        };
        let things = humans.plan.things.iter().filter(|t| self == Target::Thing(t.kind)).map(|t| t.pos);
        let props = map.props.iter().filter(|p| Some(p.kind) == prop).map(|p| p.pos);
        let decks = map.yard_objects.iter().filter(|y| self == Target::Deck && y.kind == YardKind::Deck).map(|y| centroid(&y.outline));
        things.chain(props).chain(decks).collect()
    }

    pub fn nearest(self, map: &MapData, humans: &HumansState, at: Vec2, within_m: f32) -> Option<Vec2> {
        self.spots(map, humans).into_iter().filter(|p| dist(*p, at) <= within_m).min_by(|a, b| dist(*a, at).total_cmp(&dist(*b, at)))
    }
}

pub fn load_templates(text: &str) -> Result<Vec<Template>, SimError> {
    let bad = |m: String| SimError::InvalidData(format!("operations: {m}"));
    let root = ron::parse(text).map_err(|e| bad(e.to_string()))?;
    let list = root.field("operations").and_then(Value::as_list).ok_or_else(|| bad("missing 'operations' list".into()))?;
    let mut out: Vec<Template> = Vec::new();
    for v in list {
        let id = v.field("id").and_then(Value::as_str).ok_or_else(|| bad("operation without an id".into()))?.to_string();
        let num = |f: &str| v.field(f).and_then(Value::as_f64).ok_or_else(|| bad(format!("{id}.{f}: expected a number")));
        let ident = |f: &str| v.field(f).and_then(Value::as_ident).ok_or_else(|| bad(format!("{id}.{f}: expected a name")));
        let text_of = |f: &str| v.field(f).and_then(Value::as_str).map(str::to_string).ok_or_else(|| bad(format!("{id}.{f}: expected a string")));
        let list_of = |f: &str| v.field(f).and_then(Value::as_list).ok_or_else(|| bad(format!("{id}.{f}: expected a list")));
        let domain = match ident("domain")? {
            "Food" => Domain::Food,
            "Sabotage" => Domain::Sabotage,
            "Territory" => Domain::Territory,
            k => return Err(bad(format!("{id}.domain: unknown domain {k}"))),
        };
        let pairs = |f: &str, max: f64| -> Result<Vec<(Role, u32)>, SimError> {
            list_of(f)?
                .iter()
                .map(|s| match s {
                    Value::Tuple(t) if t.len() == 2 => t[0].as_ident().and_then(|r| Role::parse(&r.to_lowercase())).zip(t[1].as_f64().filter(|n| *n >= 1.0 && n.fract() == 0.0 && *n <= max)).map(|(r, n)| (r, n as u32)),
                    _ => None,
                })
                .map(|x| x.ok_or_else(|| bad(format!("{id}.{f}: expected (Role, 1..{max})"))))
                .collect()
        };
        let slots: Vec<(Role, u8)> = pairs("slots", 8.0)?.into_iter().map(|(r, n)| (r, n as u8)).collect();
        let mut raider_needs = Vec::new();
        for a in list_of("raider_needs")? {
            raider_needs.push(a.as_ident().and_then(Ability::parse).ok_or_else(|| bad(format!("{id}.raider_needs: unknown ability")))?);
        }
        let t = Template {
            name: text_of("name")?,
            domain,
            target: Target::parse(ident("target")?).ok_or_else(|| bad(format!("{id}.target: unknown target")))?,
            loot_kg: num("loot_kg")? as f32,
            steps: pairs("steps", 10_000.0)?,
            night_only: ident("night_only")? == "true",
            heat_rate: num("heat_rate")? as f32,
            slots,
            raider_needs,
            blurb: text_of("blurb")?,
            id: id.clone(),
        };
        if out.iter().any(|o| o.id == t.id) {
            return Err(bad(format!("{id}: duplicate id")));
        }
        if t.slots_for(Role::Raider) == 0 || t.steps.iter().any(|(r, _)| t.slots_for(*r) == 0) || t.steps.is_empty() || !(t.heat_rate > 0.0) {
            return Err(bad(format!("{id}: needs a raider slot, steps for roles it has, and heat_rate")));
        }
        if (t.domain == Domain::Food) != (t.loot_kg > 0.0) {
            return Err(bad(format!("{id}: food operations need loot_kg; sabotage has none")));
        }
        out.push(t);
    }
    if out.is_empty() {
        return Err(bad("no operations".into()));
    }
    Ok(out)
}

pub fn templates() -> &'static [Template] {
    static T: OnceLock<Vec<Template>> = OnceLock::new();
    T.get_or_init(|| load_templates(include_str!("../../../assets/data/operations.ron")).expect("assets/data/operations.ron is valid"))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Bail {
    Dropped(DropReason),
    TooHot,
    Late,
}

impl Bail {
    pub fn note(self) -> &'static str {
        match self {
            Bail::Dropped(r) => r.name(),
            Bail::TooHot => "lost its nerve and bailed",
            Bail::Late => "never turned up",
        }
    }
    fn code(self) -> u8 {
        match self {
            Bail::TooHot => 0,
            Bail::Late => 1,
            Bail::Dropped(r) => 2 + r.code(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stage {
    Waiting,
    Heading,
    InPlace,
    Working,
    Hauling,
    Delivered,
    Bailed(Bail),
}

impl Stage {
    fn code(self) -> u8 {
        match self {
            Stage::Waiting => 0,
            Stage::Heading => 1,
            Stage::InPlace => 2,
            Stage::Working => 3,
            Stage::Hauling => 4,
            Stage::Delivered => 5,
            Stage::Bailed(b) => 10 + b.code(),
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Stage::Waiting => "waiting for the start",
            Stage::Heading => "heading to its post",
            Stage::InPlace => "in place",
            Stage::Working => "working",
            Stage::Hauling => "hauling home",
            Stage::Delivered => "delivered",
            Stage::Bailed(b) => b.note(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub who: EntityId,
    pub role: Role,
    pub stage: Stage,
    pub haul_kg: f32,
}

impl Part {
    pub fn bailed(&self) -> bool {
        matches!(self.stage, Stage::Bailed(_))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AbortReason {
    NoRaider,
    TooSlow,
    NothingCarried,
    Expired,
    Cancelled,
}

impl AbortReason {
    pub fn note(self) -> &'static str {
        match self {
            AbortReason::NoRaider => "nobody was left to do the deed",
            AbortReason::TooSlow => "the squad never got into place",
            AbortReason::NothingCarried => "nothing made it home",
            AbortReason::Expired => "nobody took it up",
            AbortReason::Cancelled => "called off by the leadership",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Planned,
    Approach,
    Working,
    Hauling,
    Succeeded,
    Blown,
    Aborted(AbortReason),
}

impl Phase {
    pub fn is_over(self) -> bool {
        matches!(self, Phase::Succeeded | Phase::Blown | Phase::Aborted(_))
    }
    pub fn name(self) -> &'static str {
        match self {
            Phase::Planned => "gathering at headquarters",
            Phase::Approach => "getting into place",
            Phase::Working => "at the target",
            Phase::Hauling => "hauling home",
            Phase::Succeeded => "pulled off",
            Phase::Blown => "blown",
            Phase::Aborted(_) => "called off",
        }
    }
    fn code(self) -> u8 {
        match self {
            Phase::Planned => 0,
            Phase::Approach => 1,
            Phase::Working => 2,
            Phase::Hauling => 3,
            Phase::Succeeded => 4,
            Phase::Blown => 5,
            Phase::Aborted(r) => 10 + r as u8,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Op {
    pub id: u32,
    pub squad: u32,
    pub template: usize,
    pub target: Vec2,
    pub home: Vec2,
    pub leader: EntityId,
    pub parts: Vec<Part>,
    pub phase: Phase,
    pub posted: u64,
    pub started: u64,
    pub progress: u32,
    pub heat: f32,
    pub stinger: u8,
    pub hauled_kg: f32,
    pub household: Option<usize>,
    pub loc: Option<Loc>,
    pub partner: Option<u32>,
    pub step: u8,
    alarm_at: u64,
}

impl Op {
    pub fn template(&self) -> &'static Template {
        &templates()[self.template]
    }
    pub fn part(&self, who: EntityId) -> Option<&Part> {
        self.parts.iter().find(|p| p.who == who && !p.bailed())
    }
    pub fn open_slots(&self, role: Role) -> u8 {
        self.template().slots_for(role).saturating_sub(self.parts.iter().filter(|p| p.role == role).count() as u8)
    }
    pub fn post_of(&self, map: &MapData, who: EntityId) -> Option<Vec2> {
        let k = self.parts.iter().position(|p| p.who == who)?;
        Some(if self.phase == Phase::Planned { self.home } else { post_for(map, self.parts[k].role, self.target, self.home, k) })
    }
    fn in_place(&self, role: Role) -> bool {
        self.parts.iter().any(|p| p.role == role && matches!(p.stage, Stage::InPlace | Stage::Working))
    }
    fn done(&self) -> f32 {
        let t = self.template();
        let before: u32 = t.steps[..self.step as usize].iter().map(|s| s.1).sum();
        ((before + self.progress) as f32 / t.work_ticks() as f32).clamp(0.0, 1.0)
    }
    fn has_raider(&self) -> bool {
        self.parts.iter().any(|p| p.role == Role::Raider && !p.bailed())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum OpEvent {
    Posted { id: u32, squad: u32 },
    Led { id: u32, who: EntityId },
    Assigned { id: u32, who: EntityId, role: Role },
    Started { id: u32 },
    InPlace { id: u32, who: EntityId, role: Role },
    Bailed { id: u32, who: EntityId, role: Role, why: Bail },
    WorkStarted { id: u32 },
    StepDone { id: u32, step: u8 },
    Delegated { id: u32, to: EntityId },
    Invited { id: u32, squad: u32 },
    Stinger { id: u32, level: u8 },
    Alarm { id: u32, by: EntityId },
    Hauling { id: u32, kg: f32, left_behind: f32 },
    Succeeded { id: u32, kg: f32 },
    Blown { id: u32 },
    Aborted { id: u32, why: AbortReason },
    Incident { id: u32, household: Option<usize> },
}

#[derive(Clone, Debug, Default)]
pub struct OpsState {
    pub ops: Vec<Op>,
    next_id: u32,
    scanned: usize,
}

impl StateHash for OpsState {
    fn hash_into(&self, h: &mut Hasher) {
        h.write_u32(self.next_id);
        h.write_u64(self.scanned as u64);
        h.write_u64(self.ops.len() as u64);
        for r in &self.ops {
            h.write_u32(r.id);
            h.write_u32(r.squad);
            h.write_u64(r.template as u64);
            for v in [r.target, r.home] {
                h.write_f32(v.x);
                h.write_f32(v.y);
            }
            r.leader.hash_into(h);
            h.write_u8(r.phase.code());
            h.write_u64(r.posted);
            h.write_u64(r.started);
            h.write_u32(r.progress);
            h.write_f32(r.heat);
            h.write_u8(r.stinger);
            h.write_f32(r.hauled_kg);
            h.write_u64(r.household.map_or(u64::MAX, |x| x as u64));
            h.write_u64(r.alarm_at);
            h.write_u8(r.step);
            h.write_u32(r.partner.unwrap_or(u32::MAX));
            h.write_u8(r.loc.is_some() as u8);
            h.write_u64(r.parts.len() as u64);
            for p in &r.parts {
                p.who.hash_into(h);
                h.write_u8(p.role as u8);
                h.write_u8(p.stage.code());
                h.write_f32(p.haul_kg);
            }
        }
    }
}

fn push(shared: &mut Shared, e: OpEvent) {
    let tick = shared.tick;
    shared.journal.push(Event { tick, kind: EventKind::Op(e) });
}

fn bad<T>(m: impl Into<String>) -> Result<T, SimError> {
    Err(SimError::InvalidCommand(m.into()))
}

pub struct Ctx<'a, 'b> {
    pub shared: &'a mut Shared<'b>,
    pub map: &'a MapData,
    pub crew: &'a mut CrewState,
    pub calls: &'a mut CallsState,
    pub humans: &'a mut HumansState,
    pub squads: &'a mut SquadsState,
    pub sabotage: &'a mut SabotageState,
    pub dens: &'a mut DensState,
}

impl OpsState {
    pub fn op(&self, id: u32) -> Option<&Op> {
        self.ops.iter().find(|r| r.id == id)
    }

    pub fn of(&self, who: EntityId) -> Option<&Op> {
        self.ops.iter().find(|r| !r.phase.is_over() && (r.leader == who || r.part(who).is_some()))
    }

    pub fn is_busy(&self, who: EntityId) -> bool {
        self.of(who).is_some()
    }

    pub fn at_post(&self, who: EntityId) -> bool {
        self.ops.iter().any(|r| matches!(r.phase, Phase::Approach | Phase::Working) && r.part(who).is_some())
    }

    pub fn leads(&self, leader: EntityId, who: EntityId) -> bool {
        self.ops.iter().any(|r| !r.phase.is_over() && r.leader == leader && r.part(who).is_some())
    }

    pub fn planned(&self, squad: u32) -> Option<&Op> {
        self.ops.iter().find(|r| r.squad == squad && r.phase == Phase::Planned)
    }

    pub fn post(&mut self, shared: &mut Shared, squad: u32, template: usize, target: Vec2, home: Vec2, leader: EntityId, household: Option<usize>) -> u32 {
        let id = self.next_id;
        self.next_id += 1;
        self.ops.retain(|r| !r.phase.is_over());
        self.ops.push(Op {
            id,
            squad,
            template,
            target,
            home,
            leader,
            parts: Vec::new(),
            phase: Phase::Planned,
            posted: shared.tick,
            started: 0,
            progress: 0,
            heat: 0.0,
            stinger: 0,
            hauled_kg: 0.0,
            household,
            loc: None,
            partner: None,
            step: 0,
            alarm_at: 0,
        });
        push(shared, OpEvent::Posted { id, squad });
        id
    }

    pub fn set(&mut self, id: u32, loc: Option<Loc>, partner: Option<u32>) {
        if let Some(r) = self.ops.iter_mut().find(|r| r.id == id) {
            r.loc = loc;
            r.partner = partner;
        }
    }

    pub fn drop_part(&mut self, who: EntityId) {
        for r in self.ops.iter_mut().filter(|r| !r.phase.is_over()) {
            for p in r.parts.iter_mut().filter(|p| p.who == who) {
                p.stage = Stage::Bailed(Bail::Late);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn check_post(&self, shared: &sim::Shared, squads: &SquadsState, map: &MapData, humans: &HumansState, survival: &crate::survival::SurvivalState, template: usize, at: Vec2) -> Result<(Vec2, Option<Loc>), SimError> {
        let Some(t) = templates().get(template) else { return bad(format!("there is no operation template {template}")) };
        let s = squads.running(shared, t.domain)?;
        if !squads.at_own_hq(shared) {
            return bad("operations are set up at headquarters");
        }
        if self.ops.iter().any(|r| r.leader == shared.player && !r.phase.is_over()) {
            return bad("you already lead an operation");
        }
        if t.night_only && !shared.clock.is_night() {
            return bad(format!("{} only works after dark", t.name));
        }
        let found = if t.domain == Domain::Territory {
            let rival = squads.holds.iter().filter(|(_, h)| h.0 != s.id && !squads.allied(h.0, s.id)).filter_map(|(loc, _)| squads.loc_pos(survival, *loc).map(|p| (p, Some(*loc))));
            rival.filter(|(p, _)| dist(*p, at) <= crate::lead::POST_SNAP_M).min_by(|a, b| dist(a.0, at).total_cmp(&dist(b.0, at)))
        } else {
            t.target.nearest(map, humans, at, crate::lead::POST_SNAP_M).map(|p| (p, None))
        };
        found.map_or_else(|| bad(format!("there is no target for {} near there", t.name)), Ok)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn post_led(&mut self, shared: &mut Shared, squads: &SquadsState, map: &MapData, humans: &HumansState, survival: &crate::survival::SurvivalState, template: usize, at: Vec2) -> Result<(), SimError> {
        let (target, loc) = self.check_post(shared, squads, map, humans, survival, template, at)?;
        let s = squads.my_squad().expect("checked");
        let leader = shared.player;
        let id = self.post(shared, s.id, template, target, s.hq, leader, None);
        self.set(id, loc, None);
        Ok(())
    }

    pub fn check_delegate(&self, shared: &sim::Shared, crew: &CrewState, who: EntityId) -> Result<(), SimError> {
        let r = self.led(shared, true)?;
        match crew.animal(who).filter(|a| a.squad == Some(r.squad)) {
            Some(a) if a.is_awake(shared.clock.hour()) => Ok(()),
            Some(a) => bad(format!("{} is asleep", a.name)),
            None => bad(format!("animal {} is not in your squad", who.0)),
        }
    }

    pub fn delegate(&mut self, shared: &mut Shared, crew: &CrewState, who: EntityId) -> Result<(), SimError> {
        self.check_delegate(shared, crew, who)?;
        let (id, tick) = (self.led(shared, true)?.id, shared.tick);
        let r = self.ops.iter_mut().find(|r| r.id == id).expect("checked");
        r.leader = who;
        r.posted = tick.saturating_sub(GATHER_TICKS);
        push(shared, OpEvent::Delegated { id, to: who });
        Ok(())
    }

    pub fn check_invite(&self, shared: &sim::Shared, squads: &SquadsState, squad: u32) -> Result<(), SimError> {
        let r = self.led(shared, true)?;
        if squad == r.squad || !squads.allied(r.squad, squad) || !squads.squad(squad).is_some_and(|s| s.is_live()) {
            return bad("only an allied squad can be invited to a joint operation");
        }
        Ok(())
    }

    pub fn invite(&mut self, shared: &mut Shared, squads: &SquadsState, squad: u32) -> Result<(), SimError> {
        self.check_invite(shared, squads, squad)?;
        let id = self.led(shared, true)?.id;
        self.ops.iter_mut().find(|r| r.id == id).expect("checked").partner = Some(squad);
        push(shared, OpEvent::Invited { id, squad });
        Ok(())
    }

    pub fn check_cancel(&self, shared: &sim::Shared, squads: &SquadsState, id: u32) -> Result<(), SimError> {
        let Some(r) = self.op(id).filter(|r| !r.phase.is_over() && Some(r.squad) == squads.mine) else { return bad(format!("your squad has no operation {id} under way")) };
        if r.leader != shared.player {
            squads.running(shared, r.template().domain)?;
        }
        Ok(())
    }

    pub fn cancel(&mut self, cx: &mut Ctx, id: u32) -> Result<(), SimError> {
        self.check_cancel(cx.shared, cx.squads, id)?;
        finish(self.ops.iter_mut().find(|r| r.id == id).expect("checked"), Phase::Aborted(AbortReason::Cancelled), cx);
        Ok(())
    }

    pub fn expire(&mut self, shared: &mut Shared, squad: u32) {
        for r in self.ops.iter_mut().filter(|r| r.squad == squad && r.phase == Phase::Planned) {
            r.phase = Phase::Aborted(AbortReason::Expired);
            push(shared, OpEvent::Aborted { id: r.id, why: AbortReason::Expired });
        }
    }

    fn planned_at_hq(&self, shared: &sim::Shared, squads: &SquadsState, id: u32) -> Result<&Op, SimError> {
        let Some(r) = self.op(id).filter(|r| r.phase == Phase::Planned && Some(r.squad) == squads.mine) else {
            return bad(format!("operation {id} is not being planned by your squad"));
        };
        if !squads.at_own_hq(shared) {
            return bad("operations are set up at headquarters");
        }
        Ok(r)
    }

    fn led(&self, shared: &sim::Shared, phase_planned: bool) -> Result<&Op, SimError> {
        match self.ops.iter().find(|r| r.leader == shared.player && !r.phase.is_over()) {
            Some(r) if !phase_planned || r.phase == Phase::Planned => Ok(r),
            Some(_) => bad("the operation is already under way"),
            None => bad("you are not leading an operation"),
        }
    }

    pub fn check_join(&self, shared: &sim::Shared, squads: &SquadsState, id: u32) -> Result<Role, SimError> {
        let r = self.planned_at_hq(shared, squads, id)?;
        if self.is_busy(shared.player) {
            return bad("you are already in an operation");
        }
        let def = crate::squad::def_of(shared.species);
        match Role::ALL.iter().rev().copied().find(|role| r.open_slots(*role) > 0 && r.template().fits(*role, def)) {
            Some(role) => Ok(role),
            None => bad("there is no open role you can fill"),
        }
    }

    pub fn join(&mut self, shared: &mut Shared, squads: &SquadsState, id: u32) -> Result<(), SimError> {
        let role = self.check_join(shared, squads, id)?;
        self.add_part(shared, id, shared.player, role);
        Ok(())
    }

    fn add_part(&mut self, shared: &mut Shared, id: u32, who: EntityId, role: Role) {
        let r = self.ops.iter_mut().find(|r| r.id == id).expect("checked");
        r.parts.retain(|p| p.who != who);
        r.parts.push(Part { who, role, stage: Stage::Waiting, haul_kg: 0.0 });
        push(shared, OpEvent::Assigned { id, who, role });
    }

    pub fn check_lead(&self, shared: &sim::Shared, squads: &SquadsState, id: u32) -> Result<(), SimError> {
        let r = self.planned_at_hq(shared, squads, id)?;
        if r.leader == shared.player {
            return bad("you already lead it");
        }
        if !squads.me.can_lead(r.template().domain) {
            return bad(format!(
                "leading needs {:.0} cred and {:.0} finished {} tasks",
                crate::profile::LEAD_CRED,
                crate::profile::LEAD_XP,
                r.template().domain.word()
            ));
        }
        Ok(())
    }

    pub fn lead(&mut self, shared: &mut Shared, squads: &SquadsState, id: u32) -> Result<(), SimError> {
        self.check_lead(shared, squads, id)?;
        let who = shared.player;
        self.ops.iter_mut().find(|r| r.id == id).expect("checked").leader = who;
        push(shared, OpEvent::Led { id, who });
        Ok(())
    }

    pub fn check_assign(&self, shared: &sim::Shared, crew: &CrewState, who: EntityId, role: Option<Role>) -> Result<(), SimError> {
        let r = self.led(shared, true)?;
        let def = if who == shared.player {
            crate::squad::def_of(shared.species)
        } else {
            match crew.animal(who).filter(|a| a.squad == Some(r.squad) || (a.squad.is_some() && a.squad == r.partner)) {
                Some(a) if !a.is_awake(shared.clock.hour()) => return bad(format!("{} is asleep", a.name)),
                Some(_) if self.ops.iter().any(|o| o.id != r.id && !o.phase.is_over() && o.part(who).is_some()) => return bad("it is busy in another operation"),
                Some(a) => a.def(),
                None => return bad(format!("animal {} is not in your squad", who.0)),
            }
        };
        let Some(role) = role else { return Ok(()) };
        let held = r.parts.iter().any(|p| p.who == who && p.role == role);
        if r.open_slots(role) == 0 && !held {
            return bad(format!("no {} slot is open", role.word()));
        }
        if !r.template().fits(role, def) {
            return bad(format!("a {} cannot be the {}", def.name, role.word()));
        }
        Ok(())
    }

    pub fn assign(&mut self, shared: &mut Shared, crew: &CrewState, who: EntityId, role: Option<Role>) -> Result<(), SimError> {
        self.check_assign(shared, crew, who, role)?;
        let id = self.led(shared, true)?.id;
        match role {
            Some(role) => self.add_part(shared, id, who, role),
            None => self.ops.iter_mut().find(|r| r.id == id).expect("checked").parts.retain(|p| p.who != who),
        }
        Ok(())
    }

    pub fn check_start(&self, shared: &sim::Shared) -> Result<(), SimError> {
        if !self.led(shared, true)?.has_raider() {
            return bad("the operation needs a raider");
        }
        Ok(())
    }

    pub fn start(&mut self, cx: &mut Ctx) -> Result<(), SimError> {
        self.check_start(cx.shared)?;
        let id = self.led(cx.shared, true)?.id;
        launch(self.ops.iter_mut().find(|r| r.id == id).expect("checked"), cx);
        Ok(())
    }

    pub fn call_off(&mut self, cx: &mut Ctx) {
        let player = cx.shared.player;
        if let Some(r) = self.ops.iter_mut().find(|r| r.leader == player && r.phase == Phase::Working) {
            start_hauling(r, cx, r.done());
        }
    }
}

pub fn post_for(map: &MapData, role: Role, target: Vec2, home: Vec2, k: usize) -> Vec2 {
    let d = dist(target, home).max(1e-3);
    let away = Vec2::new((home.x - target.x) / d, (home.y - target.y) / d);
    let side = Vec2::new(-away.y, away.x);
    let spread = (k as f32 % 3.0 - 1.0) * 1.5;
    let (along, off) = match role {
        Role::Raider => (0.0, 0.0),
        Role::Carrier => (3.0, spread),
        Role::Lookout => (8.0, 3.0 + spread),
        Role::Distraction => (10.0, -4.0 + spread),
    };
    crew::walkable_near(map, Vec2::new(target.x + away.x * along + side.x * off, target.y + away.y * along + side.y * off))
}

fn fill_roles(r: &mut Op, cx: &mut Ctx, ops_busy: &dyn Fn(EntityId) -> bool) {
    let hour = cx.shared.clock.hour();
    let t = r.template();
    for role in Role::ALL.iter().copied() {
        while r.open_slots(role) > 0 {
            let best = cx
                .crew
                .animals
                .iter()
                .filter(|a| (a.squad == Some(r.squad) || (a.squad.is_some() && a.squad == r.partner)) && a.is_awake(hour) && t.fits(role, a.def()))
                .filter(|a| !r.parts.iter().any(|p| p.who == a.id) && !ops_busy(a.id) && !cx.calls.has_order(a.id) && !cx.squads.has_job(a.id))
                .map(|a| {
                    let fit = match role {
                        Role::Raider => a.profile.attr(crate::profile::Attr::Nerve),
                        Role::Lookout => a.profile.attr(crate::profile::Attr::Senses) + if a.is_bird() { 0.5 } else { 0.0 },
                        Role::Carrier => a.profile.capacity_kg(a.def().carry_kg),
                        Role::Distraction => a.profile.attr(crate::profile::Attr::Agility),
                    };
                    (a.id, fit)
                })
                .fold(None::<(EntityId, f32)>, |best, c| if best.is_some_and(|b| b.1 >= c.1) { best } else { Some(c) });
            let Some((who, _)) = best else { break };
            r.parts.push(Part { who, role, stage: Stage::Waiting, haul_kg: 0.0 });
            push(cx.shared, OpEvent::Assigned { id: r.id, who, role });
        }
    }
}

fn launch(r: &mut Op, cx: &mut Ctx) {
    r.phase = Phase::Approach;
    r.started = cx.shared.tick;
    push(cx.shared, OpEvent::Started { id: r.id });
    let player = cx.shared.player;
    for k in 0..r.parts.len() {
        r.parts[k].stage = Stage::Heading;
        let who = r.parts[k].who;
        if who != player {
            cx.calls.assign(cx.crew, cx.shared, who, post_for(cx.map, r.parts[k].role, r.target, r.home, k), true);
        }
    }
}

pub fn pressure(humans: &HumansState, shared: &sim::Shared, at: Vec2) -> f32 {
    let weigh = |id: EntityId, w: f32| shared.bodies.get(&id).map(|b| dist(b.pos, at)).filter(|d| *d <= SIGHT_M).map_or(0.0, |d| w * (1.0 - 0.5 * d / SIGHT_M));
    let people = humans.humans.iter().filter(|h| h.presence == Presence::Outside).map(|h| {
        let w = match h.mind.alert {
            Alert::Unaware => 0.4,
            Alert::Curious => 1.5,
            Alert::Searching => 2.5,
            Alert::Chasing => 4.0,
        };
        weigh(h.id, w)
    });
    let dogs = humans.pets.iter().filter(|p| p.presence == Presence::Outside && p.kind == PetKind::Dog).map(|p| {
        let w = match p.mind.alert {
            Alert::Unaware => 0.3,
            Alert::Curious => 1.0,
            _ => 2.0,
        };
        weigh(p.id, w)
    });
    1.0 + people.chain(dogs).sum::<f32>()
}

fn suspicious(humans: &HumansState, shared: &sim::Shared, at: Vec2) -> bool {
    let near = |id: &EntityId| shared.bodies.get(id).is_some_and(|b| dist(b.pos, at) <= SIGHT_M);
    humans.humans.iter().any(|h| h.presence == Presence::Outside && h.mind.alert != Alert::Unaware && near(&h.id))
        || humans.pets.iter().any(|p| p.presence == Presence::Outside && p.mind.alert != Alert::Unaware && near(&p.id))
}

enum Heard {
    Done(EntityId),
    Dropped(EntityId, DropReason),
}

pub fn step_ops(state: &mut OpsState, cx: &mut Ctx) {
    let mut heard = Vec::new();
    for e in &cx.shared.journal[state.scanned.min(cx.shared.journal.len())..] {
        match &e.kind {
            EventKind::CallDone { who, kind: CallKind::Send(Errand::Scheme), .. } => heard.push(Heard::Done(*who)),
            EventKind::CallDropped { who, kind: CallKind::Send(Errand::Scheme), why } => heard.push(Heard::Dropped(*who, *why)),
            EventKind::Squad(SquadEvent::Deposited { who, .. }) => heard.push(Heard::Done(*who)),
            _ => {}
        }
    }
    state.scanned = cx.shared.journal.len();
    let mut ops = std::mem::take(&mut state.ops);
    for i in 0..ops.len() {
        if ops[i].phase == Phase::Planned {
            let taken: Vec<EntityId> = ops.iter().filter(|o| o.id != ops[i].id && !o.phase.is_over()).flat_map(|o| o.parts.iter().filter(|p| !p.bailed()).map(|p| p.who)).collect();
            let r = &mut ops[i];
            let npc_led = r.leader != cx.shared.player;
            if npc_led && cx.shared.tick >= r.posted + GATHER_TICKS && cx.crew.animal(r.leader).is_some_and(|a| a.is_awake(cx.shared.clock.hour())) {
                let busy = |who: EntityId| taken.contains(&who);
                fill_roles(r, cx, &busy);
                if r.has_raider() {
                    launch(r, cx);
                } else if r.part(cx.shared.player).is_some() {
                    finish(r, Phase::Aborted(AbortReason::Expired), cx);
                } else {
                    r.posted = cx.shared.tick;
                }
            }
        } else if !ops[i].phase.is_over() {
            step_op(&mut ops[i], &heard, cx);
        }
    }
    state.ops = ops;
}

fn bail(r: &mut Op, k: usize, why: Bail, cx: &mut Ctx) {
    let p = &mut r.parts[k];
    p.stage = Stage::Bailed(why);
    let (who, role) = (p.who, p.role);
    cx.calls.scatter(cx.crew, who);
    push(cx.shared, OpEvent::Bailed { id: r.id, who, role, why });
}

fn send_home(r: &Op, cx: &mut Ctx) {
    for p in r.parts.iter().filter(|p| !p.bailed() && p.who != cx.shared.player) {
        cx.calls.scatter(cx.crew, p.who);
    }
}

fn report_incident(r: &Op, cx: &mut Ctx) {
    let species = cx.shared.species;
    let tick = cx.shared.tick;
    let result = match (r.template().target, r.household) {
        (Target::Thing(ThingKind::TrashCan), _) => cx.humans.report_bin_raid(&mut cx.shared.sim.journal, tick, r.target, species).map(Some),
        (_, Some(hi)) => cx.humans.report_incident(&mut cx.shared.sim.journal, tick, hi, Place::Garden, species).map(|_| Some(hi)),
        (_, None) => Ok(None),
    };
    push(cx.shared, OpEvent::Incident { id: r.id, household: result.unwrap_or(None) });
}

fn reward(r: &Op, success: bool, cx: &mut Ctx) {
    let domain = r.template().domain;
    let player = cx.shared.player;
    let cred = if success { OP_CRED } else { -BLOWN_CRED };
    for who in r.parts.iter().filter(|p| !p.bailed()).map(|p| p.who).chain(std::iter::once(r.leader).filter(|l| r.part(*l).is_none())) {
        let Some(p) = crate::squad::profile_of(&mut cx.squads.me, cx.crew, player, who) else { continue };
        p.credit(domain, cred);
        if who == r.leader && success {
            p.cred = (p.cred + LEAD_BONUS).min(crate::profile::MAX_CRED);
            p.practise(Skill::Leadership, PRACTICE * 2.0);
        }
    }
}

fn finish(r: &mut Op, phase: Phase, cx: &mut Ctx) {
    r.phase = phase;
    let id = r.id;
    match phase {
        Phase::Succeeded => {
            reward(r, true, cx);
            let crew: Vec<EntityId> = r.parts.iter().filter(|p| !p.bailed()).map(|p| p.who).chain(std::iter::once(r.leader)).collect();
            for (i, a) in crew.iter().enumerate() {
                for b in &crew[i + 1..] {
                    cx.squads.befriend(*a, *b, TOGETHER_BOND);
                }
            }
            if let Some(partner) = r.partner {
                cx.squads.relate(cx.shared, r.squad, partner, crate::diplomacy::JOINT_OP_GAIN);
            }
            push(cx.shared, OpEvent::Succeeded { id, kg: r.hauled_kg })
        }
        Phase::Blown => {
            reward(r, false, cx);
            push(cx.shared, OpEvent::Blown { id })
        }
        Phase::Aborted(why) => push(cx.shared, OpEvent::Aborted { id, why }),
        _ => {}
    }
    send_home(r, cx);
}

fn step_op(r: &mut Op, heard: &[Heard], cx: &mut Ctx) {
    let t = r.template();
    let tick = cx.shared.tick;
    let id = r.id;
    let player = cx.shared.player;
    let me = cx.shared.bodies[&player].pos;

    for h in heard {
        let who = match h {
            Heard::Done(w) | Heard::Dropped(w, _) => *w,
        };
        let Some(k) = r.parts.iter().position(|p| p.who == who) else { continue };
        match (h, r.parts[k].stage) {
            (Heard::Done(_), Stage::Heading) if who != player => {
                r.parts[k].stage = Stage::InPlace;
                push(cx.shared, OpEvent::InPlace { id, who, role: r.parts[k].role });
            }
            (Heard::Done(_), Stage::Hauling) => {
                r.parts[k].stage = Stage::Delivered;
                r.hauled_kg += r.parts[k].haul_kg;
            }
            (Heard::Dropped(_, why), Stage::Heading | Stage::Hauling) => {
                r.parts[k].stage = Stage::Bailed(Bail::Dropped(*why));
                push(cx.shared, OpEvent::Bailed { id, who, role: r.parts[k].role, why: Bail::Dropped(*why) });
            }
            _ => {}
        }
    }
    if let Some(k) = r.parts.iter().position(|p| p.who == player && p.stage == Stage::Heading) {
        if dist(me, post_for(cx.map, r.parts[k].role, r.target, r.home, k)) <= POST_M {
            r.parts[k].stage = Stage::InPlace;
            push(cx.shared, OpEvent::InPlace { id, who: player, role: r.parts[k].role });
        }
    }

    if matches!(r.phase, Phase::Approach | Phase::Working) && !r.has_raider() {
        return finish(r, Phase::Aborted(AbortReason::NoRaider), cx);
    }
    let waited = tick.saturating_sub(r.started);
    match r.phase {
        Phase::Approach => {
            let ready_wait = READY_WAIT + (dist(r.home, r.target) * READY_PER_M) as u64;
            if waited > ready_wait + APPROACH_SLACK {
                return finish(r, Phase::Aborted(AbortReason::TooSlow), cx);
            }
            let ready = |raiders: bool| r.parts.iter().filter(|p| (p.role == Role::Raider) == raiders && !p.bailed()).all(|p| p.stage == Stage::InPlace);
            if ready(true) && (ready(false) || waited > ready_wait) {
                for k in 0..r.parts.len() {
                    match r.parts[k].stage {
                        Stage::InPlace if r.parts[k].role == Role::Raider => r.parts[k].stage = Stage::Working,
                        Stage::Heading => bail(r, k, Bail::Late, cx),
                        _ => {}
                    }
                }
                r.phase = Phase::Working;
                push(cx.shared, OpEvent::WorkStarted { id });
                if let Some((holder, _)) = r.loc.and_then(|loc| cx.squads.holds.get(&loc).copied()) {
                    cx.squads.relate(cx.shared, r.squad, holder, PROVOKE_RELATION);
                }
            } else {
                bail_checks(r, cx);
            }
        }
        Phase::Working => {
            if tick.is_multiple_of(NOISE_EVERY) {
                let _ = cx.humans.emit_noise(r.target, NOISE_RADIUS, NoiseSource::Other);
            }
            if tick >= r.alarm_at && suspicious(cx.humans, cx.shared, r.target) {
                if let Some(by) = r.parts.iter().find(|p| p.role == Role::Lookout && p.stage == Stage::InPlace).map(|p| p.who) {
                    r.alarm_at = tick + ALARM_EVERY;
                    push(cx.shared, OpEvent::Alarm { id, by });
                    if r.leader != player {
                        return start_hauling(r, cx, r.done());
                    }
                }
            }
            let leadership = crate::squad::profile_of(&mut cx.squads.me, cx.crew, player, r.leader).map_or(0.0, |p| p.skill(Skill::Leadership));
            let mut rate = t.heat_rate * pressure(cx.humans, cx.shared, r.target) * (1.0 - 0.3 * leadership);
            if !r.in_place(Role::Lookout) {
                rate *= 1.5;
            }
            if r.in_place(Role::Distraction) {
                rate *= 0.7;
            }
            r.heat = (r.heat + rate).min(1.0);
            let (role, ticks) = t.steps[r.step as usize];
            let manned = r.parts.iter().filter(|p| p.role == role && matches!(p.stage, Stage::InPlace | Stage::Working));
            if manned.clone().count() > 0 && manned.clone().all(|p| p.who != player || p.role != Role::Raider || dist(me, r.target) <= POST_M + 1.0) {
                r.progress += 1;
            }
            if r.progress >= ticks && (r.step as usize) + 1 < t.steps.len() {
                push(cx.shared, OpEvent::StepDone { id, step: r.step });
                r.step += 1;
                r.progress = 0;
            }
            sound_stingers(r, cx);
            if r.heat >= 1.0 {
                report_incident(r, cx);
                return finish(r, Phase::Blown, cx);
            }
            bail_checks(r, cx);
            if r.has_raider() && r.done() >= 1.0 {
                start_hauling(r, cx, 1.0);
            }
        }
        Phase::Hauling => {
            if waited > HAUL_TIMEOUT || r.parts.iter().all(|p| p.stage != Stage::Hauling) {
                report_incident(r, cx);
                if r.hauled_kg <= 0.0 {
                    return finish(r, Phase::Aborted(AbortReason::NothingCarried), cx);
                }
                let theirs = r.parts.iter().filter(|p| !p.bailed() && p.who != player && cx.crew.animal(p.who).is_some_and(|a| a.squad != Some(r.squad))).count() as f32;
                let share = r.hauled_kg * theirs / r.parts.iter().filter(|p| !p.bailed()).count().max(1) as f32;
                cx.squads.stash(r.squad, Cargo::Food, r.hauled_kg - share);
                if let Some(partner) = r.partner {
                    cx.squads.stash(partner, Cargo::Food, share);
                }
                finish(r, Phase::Succeeded, cx);
            }
        }
        Phase::Planned | Phase::Succeeded | Phase::Blown | Phase::Aborted(_) => {}
    }
}

fn sound_stingers(r: &mut Op, cx: &mut Ctx) {
    while (r.stinger as usize) < STINGERS.len() && r.heat >= STINGERS[r.stinger as usize] {
        r.stinger += 1;
        push(cx.shared, OpEvent::Stinger { id: r.id, level: r.stinger });
    }
}

fn bail_checks(r: &mut Op, cx: &mut Ctx) {
    for k in 0..r.parts.len() {
        if !matches!(r.parts[k].stage, Stage::InPlace | Stage::Working | Stage::Heading) {
            continue;
        }
        if cx.crew.animal(r.parts[k].who).is_some_and(|a| r.heat > a.profile.bail_heat() + 0.2 * cx.squads.bond(a.id, r.leader)) {
            bail(r, k, Bail::TooHot, cx);
        }
    }
}

fn start_hauling(r: &mut Op, cx: &mut Ctx, frac: f32) {
    let t = r.template();
    let player = cx.shared.player;
    for p in r.parts.iter_mut().filter(|p| p.stage == Stage::Working) {
        p.stage = Stage::InPlace;
    }
    if t.loot_kg <= 0.0 {
        report_incident(r, cx);
        if frac < 1.0 {
            return finish(r, Phase::Aborted(AbortReason::NothingCarried), cx);
        }
        match (r.loc, r.household) {
            (Some(loc), _) => cx.squads.hold(cx.shared, r.squad, loc),
            (_, Some(h)) => cx.sabotage.apply(cx.shared, cx.humans, cx.dens, if t.night_only { SabotageKind::NightNoise } else { SabotageKind::DigLawn }, h),
            _ => {}
        }
        return finish(r, Phase::Succeeded, cx);
    }
    let has_carrier = r.in_place(Role::Carrier);
    let mut left = t.loot_kg * frac;
    for k in 0..r.parts.len() {
        let p = &r.parts[k];
        if p.stage != Stage::InPlace || p.role != if has_carrier { Role::Carrier } else { Role::Raider } {
            continue;
        }
        let who = p.who;
        let room = if who == player {
            let me = &cx.squads.me;
            (me.capacity_kg(crate::squad::def_of(cx.shared.species).carry_kg) - me.cargo_kg()).max(0.0)
        } else {
            cx.crew.animal(who).map_or(0.0, |a| a.profile.capacity_kg(a.def().carry_kg))
        };
        let share = room.min(left);
        if share <= 0.0 {
            continue;
        }
        left -= share;
        r.parts[k].haul_kg = share;
        r.parts[k].stage = Stage::Hauling;
        if who == player {
            cx.squads.me.cargo = Some((Cargo::Food, cx.squads.me.cargo_kg() + share));
        } else {
            cx.calls.assign(cx.crew, cx.shared, who, r.home, true);
        }
    }
    push(cx.shared, OpEvent::Hauling { id: r.id, kg: t.loot_kg * frac - left, left_behind: left });
    r.phase = Phase::Hauling;
    r.started = cx.shared.tick;
}
