
use std::sync::OnceLock;

use crate::calls::{CallKind, CallOutcome, CallsState, DropReason, Errand};
use sim::core::hash::{Hasher, StateHash};
use sim::core::ids::EntityId;
use crate::core::{Event, EventKind, SimError};
use crate::crew::{self, CrewAnimal, CrewCause, CrewState, CredTier};
use sim::humans::defence::Place;
use sim::humans::{Alert, HumansState, NoiseSource, PetKind, Presence};
use crate::loot::LootState;
use sim::map::{MapData, PropKind, Vec2};
use sim::ron::{self, Value};
use sim::species::{Ability, DietItem, Kind};
use crate::world::Shared;

pub const GATHER_M: f32 = crate::calls::VOICE_M;
pub const TARGET_SNAP_M: f32 = 6.0;
pub const MIN_ESCAPE_M: f32 = 6.0;
pub const APPROACH_TIMEOUT: u64 = 1200;
pub const READY_WAIT: u64 = 400;
pub const SIGHT_M: f32 = 30.0;
pub const NOISE_EVERY: u64 = 30;
pub const NOISE_RADIUS: f32 = 5.0;
pub const STINGERS: [f32; 3] = [0.35, 0.65, 0.9];
pub const MAX_RUNS: usize = 16;
pub const SUCCESS_TRUST: f32 = 0.04;
pub const SUCCESS_CRED: f32 = 1.5;
pub const BLOWN_TRUST: f32 = 0.03;
pub const BLOWN_CRED: f32 = 1.0;


#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SchemeRole {
    Lookout,
    Raider,
    Carrier,
    Distraction,
}

impl SchemeRole {
    pub const ALL: [SchemeRole; 4] = [SchemeRole::Raider, SchemeRole::Lookout, SchemeRole::Carrier, SchemeRole::Distraction];
    pub fn code(self) -> u8 {
        self as u8
    }
    pub fn word(self) -> &'static str {
        match self {
            SchemeRole::Lookout => "lookout",
            SchemeRole::Raider => "raider",
            SchemeRole::Carrier => "carrier",
            SchemeRole::Distraction => "distraction",
        }
    }
    pub fn parse(s: &str) -> Option<SchemeRole> {
        SchemeRole::ALL.into_iter().find(|r| r.word() == s)
    }
    pub fn name(self) -> &'static str {
        match self {
            SchemeRole::Lookout => "lookout",
            SchemeRole::Raider => "raider",
            SchemeRole::Carrier => "carrier",
            SchemeRole::Distraction => "distraction",
        }
    }
    fn risk(self) -> f32 {
        match self {
            SchemeRole::Raider => 0.10,
            SchemeRole::Distraction => 0.05,
            SchemeRole::Lookout => 0.0,
            SchemeRole::Carrier => -0.05,
        }
    }
    pub fn share_weight(self) -> f32 {
        match self {
            SchemeRole::Raider => 3.0,
            SchemeRole::Carrier => 2.0,
            SchemeRole::Lookout => 2.0,
            SchemeRole::Distraction => 1.5,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Signal {
    Scatter,
    Regroup,
}

impl Signal {
    pub fn word(self) -> &'static str {
        match self {
            Signal::Scatter => "scatter",
            Signal::Regroup => "regroup",
        }
    }
    pub fn parse(s: &str) -> Option<Signal> {
        match s {
            "scatter" => Some(Signal::Scatter),
            "regroup" => Some(Signal::Regroup),
            _ => None,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Signal::Scatter => "scatter: run for home",
            Signal::Regroup => "regroup at the escape route",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SchemeKind {
    Food,
    Mischief,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SchemeTemplate {
    pub id: String,
    pub name: String,
    pub kind: SchemeKind,
    pub target: PropKind,
    pub loot: Option<DietItem>,
    pub loot_kg: f32,
    pub work_ticks: u32,
    pub heat_rate: f32,
    pub min_cred: f32,
    pub min_trust: f32,
    pub appeal: f32,
    pub slots: Vec<(SchemeRole, u8)>,
    pub raider_needs: Vec<Ability>,
    pub blurb: String,
}

impl SchemeTemplate {
    pub fn slots_for(&self, role: SchemeRole) -> u8 {
        self.slots.iter().filter(|(r, _)| *r == role).map(|(_, n)| *n).sum()
    }
}

fn prop_kind(s: &str) -> Option<PropKind> {
    Some(match s {
        "Bin" => PropKind::Bin,
        "Dumpster" => PropKind::Dumpster,
        "Bench" => PropKind::Bench,
        "Tree" => PropKind::Tree,
        "Streetlamp" => PropKind::Streetlamp,
        "Drain" => PropKind::Drain,
        "Compost" => PropKind::Compost,
        "Deck" => PropKind::Deck,
        "Hedge" => PropKind::Hedge,
        _ => return None,
    })
}

pub fn load_templates(text: &str) -> Result<Vec<SchemeTemplate>, SimError> {
    let bad = |m: String| SimError::InvalidData(format!("schemes: {m}"));
    let root = ron::parse(text).map_err(|e| bad(e.to_string()))?;
    let list = root.field("schemes").and_then(Value::as_list).ok_or_else(|| bad("missing 'schemes' list".into()))?;
    let mut out: Vec<SchemeTemplate> = Vec::new();
    for v in list {
        let id = v.field("id").and_then(Value::as_str).ok_or_else(|| bad("scheme without an id".into()))?.to_string();
        let num = |f: &str| -> Result<f64, SimError> {
            v.field(f).and_then(Value::as_f64).ok_or_else(|| bad(format!("{id}.{f}: expected a number")))
        };
        let ident = |f: &str| -> Result<&str, SimError> {
            v.field(f).and_then(Value::as_ident).ok_or_else(|| bad(format!("{id}.{f}: expected a name")))
        };
        let text_of = |f: &str| -> Result<String, SimError> {
            v.field(f).and_then(Value::as_str).map(str::to_string).ok_or_else(|| bad(format!("{id}.{f}: expected a string")))
        };
        let kind = match ident("kind")? {
            "Food" => SchemeKind::Food,
            "Mischief" => SchemeKind::Mischief,
            k => return Err(bad(format!("{id}.kind: unknown kind {k}"))),
        };
        let target = prop_kind(ident("target")?).ok_or_else(|| bad(format!("{id}.target: unknown prop kind")))?;
        let loot = match ident("loot")? {
            "None" => None,
            n => Some(DietItem::parse(n).ok_or_else(|| bad(format!("{id}.loot: unknown diet item {n}")))?),
        };
        let mut slots = Vec::new();
        for s in v.field("slots").and_then(Value::as_list).ok_or_else(|| bad(format!("{id}.slots: expected a list")))? {
            match s {
                Value::Tuple(t) if t.len() == 2 => {
                    let role = t[0].as_ident().and_then(SchemeRole::parse_ident).ok_or_else(|| bad(format!("{id}.slots: unknown role")))?;
                    let n = t[1].as_f64().filter(|n| *n >= 1.0 && n.fract() == 0.0 && *n <= 8.0);
                    slots.push((role, n.ok_or_else(|| bad(format!("{id}.slots: count must be 1..8")))? as u8));
                }
                _ => return Err(bad(format!("{id}.slots: expected (Role, count)"))),
            }
        }
        let mut raider_needs = Vec::new();
        for a in v.field("raider_needs").and_then(Value::as_list).ok_or_else(|| bad(format!("{id}.raider_needs: expected a list")))? {
            raider_needs.push(a.as_ident().and_then(Ability::parse).ok_or_else(|| bad(format!("{id}.raider_needs: unknown ability")))?);
        }
        let t = SchemeTemplate {
            id: id.clone(),
            name: text_of("name")?,
            kind,
            target,
            loot,
            loot_kg: num("loot_kg")? as f32,
            work_ticks: num("work_ticks")? as u32,
            heat_rate: num("heat_rate")? as f32,
            min_cred: num("min_cred")? as f32,
            min_trust: num("min_trust")? as f32,
            appeal: num("appeal")? as f32,
            slots,
            raider_needs,
            blurb: text_of("blurb")?,
        };
        if out.iter().any(|o| o.id == t.id) {
            return Err(bad(format!("{id}: duplicate id")));
        }
        if t.slots_for(SchemeRole::Raider) == 0 {
            return Err(bad(format!("{id}: needs a raider slot")));
        }
        if t.work_ticks == 0 || !(t.heat_rate > 0.0) || !(0.0..=1.0).contains(&t.appeal) || !(0.0..=1.0).contains(&t.min_trust) {
            return Err(bad(format!("{id}: work_ticks, heat_rate, appeal or min_trust out of range")));
        }
        if !(0.0..=100.0).contains(&t.min_cred) || !(t.loot_kg >= 0.0) {
            return Err(bad(format!("{id}: min_cred or loot_kg out of range")));
        }
        if (t.kind == SchemeKind::Food) != (t.loot.is_some() && t.loot_kg > 0.0) {
            return Err(bad(format!("{id}: food schemes need loot and loot_kg; mischief has none")));
        }
        if t.kind == SchemeKind::Food && t.slots_for(SchemeRole::Carrier) == 0 && t.slots_for(SchemeRole::Raider) == 0 {
            return Err(bad(format!("{id}: nobody to carry the loot")));
        }
        out.push(t);
    }
    if out.is_empty() {
        return Err(bad("no schemes".into()));
    }
    Ok(out)
}

impl SchemeRole {
    fn parse_ident(s: &str) -> Option<SchemeRole> {
        match s {
            "Lookout" => Some(SchemeRole::Lookout),
            "Raider" => Some(SchemeRole::Raider),
            "Carrier" => Some(SchemeRole::Carrier),
            "Distraction" => Some(SchemeRole::Distraction),
            _ => None,
        }
    }
}

pub fn templates() -> &'static [SchemeTemplate] {
    static T: OnceLock<Vec<SchemeTemplate>> = OnceLock::new();
    T.get_or_init(|| load_templates(include_str!("../../../assets/data/schemes.ron")).expect("assets/data/schemes.ron is valid"))
}


#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Refusal {
    NotMet,
    Asleep,
    NotGathered,
    NoSlot,
    CantDoIt,
    NotInterested,
    TooLittleTrust { needed: f32 },
}

impl Refusal {
    pub fn note(self) -> String {
        match self {
            Refusal::NotMet => "you have not met it".to_string(),
            Refusal::Asleep => "it is asleep".to_string(),
            Refusal::NotGathered => "it was not at the gathering".to_string(),
            Refusal::NoSlot => "the scheme has no place for that role".to_string(),
            Refusal::CantDoIt => "it cannot do that job".to_string(),
            Refusal::NotInterested => "there is nothing in it for its kind".to_string(),
            Refusal::TooLittleTrust { .. } => "it does not trust you enough for this".to_string(),
        }
    }
}

pub fn appeal(t: &SchemeTemplate, a: &CrewAnimal) -> f32 {
    match t.loot {
        Some(item) if a.def().diet.contains(&item) => t.appeal * (0.5 + 0.5 * a.personality.greed),
        Some(_) => 0.0,
        None => t.appeal * (0.3 + 0.7 * a.personality.sociability),
    }
}

pub fn trust_needed(t: &SchemeTemplate, role: SchemeRole, a: &CrewAnimal, cred: f32) -> f32 {
    let timid = if matches!(role, SchemeRole::Raider | SchemeRole::Distraction) { (1.0 - a.personality.boldness) * 0.1 } else { 0.0 };
    (t.min_trust + role.risk() + timid - 0.2 * (cred / 100.0).clamp(0.0, 1.0) - 0.15 * appeal(t, a)).max(0.05)
}

pub fn consider(t: &SchemeTemplate, role: SchemeRole, a: &CrewAnimal, cred: f32, hour: u32) -> Result<(), Refusal> {
    if !a.met {
        return Err(Refusal::NotMet);
    }
    if !a.is_awake(hour) {
        return Err(Refusal::Asleep);
    }
    if t.slots_for(role) == 0 {
        return Err(Refusal::NoSlot);
    }
    if role == SchemeRole::Raider && !t.raider_needs.is_empty() && !t.raider_needs.iter().any(|n| a.def().has_ability(*n)) {
        return Err(Refusal::CantDoIt);
    }
    if a.def().kind == Kind::Bird && role == SchemeRole::Raider && t.raider_needs.is_empty() {
        return Err(Refusal::CantDoIt);
    }
    if t.kind == SchemeKind::Food && appeal(t, a) <= 0.0 && a.trust < 0.8 {
        return Err(Refusal::NotInterested);
    }
    let needed = trust_needed(t, role, a, cred);
    if a.trust < needed {
        return Err(Refusal::TooLittleTrust { needed });
    }
    Ok(())
}

pub fn bail_heat(a: &CrewAnimal) -> f32 {
    0.15 + 0.7 * a.trust.clamp(0.0, 1.0) * (0.6 + 0.4 * a.personality.boldness)
}


#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Bail {
    Forgot,
    Dropped(DropReason),
    TooHot,
}

impl Bail {
    pub fn note(self) -> String {
        match self {
            Bail::Forgot => "forgot what it was meant to do".to_string(),
            Bail::Dropped(r) => r.name().to_string(),
            Bail::TooHot => "lost its nerve and bailed".to_string(),
        }
    }
    fn code(self) -> u8 {
        match self {
            Bail::Forgot => 0,
            Bail::TooHot => 1,
            Bail::Dropped(r) => 2 + r.code(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stage {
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
            Stage::Heading => 0,
            Stage::InPlace => 1,
            Stage::Working => 2,
            Stage::Hauling => 3,
            Stage::Delivered => 4,
            Stage::Bailed(b) => 10 + b.code(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Participant {
    pub who: EntityId,
    pub role: SchemeRole,
    pub stage: Stage,
    pub haul_kg: f32,
}

impl Participant {
    pub fn bailed(&self) -> bool {
        matches!(self.stage, Stage::Bailed(_))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AbortReason {
    NoRaider,
    Signalled,
    TooSlow,
    NothingCarried,
    Internal,
}

impl AbortReason {
    pub fn note(self) -> &'static str {
        match self {
            AbortReason::NoRaider => "nobody was left to do the deed",
            AbortReason::Signalled => "called off on the signal",
            AbortReason::TooSlow => "the crew never got into place",
            AbortReason::NothingCarried => "nothing made it to the escape route",
            AbortReason::Internal => "the plan fell apart",
        }
    }
    fn code(self) -> u8 {
        self as u8
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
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
            Phase::Approach => "getting into place",
            Phase::Working => "at the target",
            Phase::Hauling => "hauling the loot",
            Phase::Succeeded => "pulled off",
            Phase::Blown => "blown",
            Phase::Aborted(_) => "called off",
        }
    }
    fn code(self) -> u8 {
        match self {
            Phase::Approach => 0,
            Phase::Working => 1,
            Phase::Hauling => 2,
            Phase::Succeeded => 3,
            Phase::Blown => 4,
            Phase::Aborted(r) => 10 + r.code(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SchemeRun {
    pub id: u32,
    pub template: usize,
    pub target: Vec2,
    pub escape: Vec2,
    pub signal: Signal,
    pub parts: Vec<Participant>,
    pub phase: Phase,
    pub started: u64,
    pub progress: u32,
    pub heat: f32,
    pub stinger: u8,
    pub hauled_kg: f32,
    pub household: Option<usize>,
}

impl SchemeRun {
    pub fn template(&self) -> &'static SchemeTemplate {
        &templates()[self.template]
    }
    pub fn part(&self, who: EntityId) -> Option<&Participant> {
        self.parts.iter().find(|p| p.who == who)
    }
    fn in_place(&self, role: SchemeRole) -> bool {
        self.parts.iter().any(|p| p.role == role && matches!(p.stage, Stage::InPlace | Stage::Working))
    }
    pub fn tension(&self) -> f32 {
        self.heat.clamp(0.0, 1.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PitchFailure {
    NotKnownEnough { needed: CredTier },
    NoTarget,
    BadEscape,
    Busy,
    NobodyHere,
    NoRaider,
}

impl PitchFailure {
    pub fn note(self) -> String {
        match self {
            PitchFailure::NotKnownEnough { needed } => format!("you are not known well enough to pitch that yet (need: {})", needed.name()),
            PitchFailure::NoTarget => "there is nothing there to aim a scheme at".to_string(),
            PitchFailure::BadEscape => "the escape route is blocked or right on top of the target".to_string(),
            PitchFailure::Busy => "a scheme is already under way".to_string(),
            PitchFailure::NobodyHere => "nobody is gathered around you".to_string(),
            PitchFailure::NoRaider => "nobody is willing to do the deed".to_string(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum SchemeEvent {
    PitchFailed { why: PitchFailure },
    Pitched { id: u32, template: usize },
    Accepted { who: EntityId, role: SchemeRole },
    Refused { who: EntityId, role: SchemeRole, why: Refusal },
    Posted { id: u32, who: EntityId, role: SchemeRole },
    Bailed { id: u32, who: EntityId, role: SchemeRole, why: Bail },
    WorkStarted { id: u32 },
    Stinger { id: u32, level: u8 },
    Signalled { id: u32, by: EntityId, signal: Signal },
    Hauling { id: u32, kg: f32, left_behind: f32 },
    Cached { id: u32, kg: f32 },
    Succeeded { id: u32 },
    Blown { id: u32 },
    Aborted { id: u32, why: AbortReason },
    Incident { id: u32, household: Option<usize> },
    SplitFailed { why: crate::loot::SplitFailure },
    Split { kg: f32, kept: f32, mode: crate::loot::SplitMode },
    CacheRaided { who: EntityId, kg: f32, left: f32 },
    RaidFoiled { who: EntityId },
}

#[derive(Clone, Debug, Default)]
pub struct SchemesState {
    pub runs: Vec<SchemeRun>,
    pub draft: Vec<(EntityId, SchemeRole)>,
    next_id: u32,
    scanned: usize,
}

impl StateHash for SchemesState {
    fn hash_into(&self, h: &mut Hasher) {
        h.write_u32(self.next_id);
        h.write_u64(self.scanned as u64);
        h.write_u64(self.draft.len() as u64);
        for (w, r) in &self.draft {
            w.hash_into(h);
            h.write_u8(r.code());
        }
        h.write_u64(self.runs.len() as u64);
        for r in &self.runs {
            h.write_u32(r.id);
            h.write_u64(r.template as u64);
            for v in [r.target, r.escape] {
                h.write_f32(v.x);
                h.write_f32(v.y);
            }
            h.write_u8(r.signal as u8);
            h.write_u8(r.phase.code());
            h.write_u64(r.started);
            h.write_u32(r.progress);
            h.write_f32(r.heat);
            h.write_u8(r.stinger);
            h.write_f32(r.hauled_kg);
            h.write_u64(r.household.map_or(u64::MAX, |x| x as u64));
            h.write_u64(r.parts.len() as u64);
            for p in &r.parts {
                p.who.hash_into(h);
                h.write_u8(p.role.code());
                h.write_u8(p.stage.code());
                h.write_f32(p.haul_kg);
            }
        }
    }
}

fn push(shared: &mut Shared, e: SchemeEvent) {
    let tick = shared.tick;
    shared.journal.push(Event { tick, kind: EventKind::Scheme(e) });
}

fn dist(a: Vec2, b: Vec2) -> f32 {
    crew::dist(a, b)
}

pub struct Ctx<'a, 'b> {
    pub shared: &'a mut Shared<'b>,
    pub map: &'a MapData,
    pub crew: &'a mut CrewState,
    pub calls: &'a mut CallsState,
    pub humans: &'a mut HumansState,
    pub loot: &'a mut LootState,
}

impl SchemesState {
    pub fn active(&self) -> Option<&SchemeRun> {
        self.runs.iter().find(|r| !r.phase.is_over())
    }

    pub fn latest(&self) -> Option<&SchemeRun> {
        self.runs.last()
    }

    pub fn is_busy(&self, who: EntityId) -> bool {
        self.runs.iter().any(|r| !r.phase.is_over() && r.parts.iter().any(|p| p.who == who && !p.bailed()))
    }

    pub fn assign_role(&mut self, crew: &CrewState, who: EntityId, role: Option<SchemeRole>) -> Result<(), SimError> {
        let a = crew.animal(who).ok_or_else(|| SimError::InvalidCommand(format!("role: no crew animal {}", who.0)))?;
        if !a.met {
            return Err(SimError::InvalidCommand(format!("role: {} has not been met", a.name)));
        }
        self.draft.retain(|(w, _)| *w != who);
        if let Some(r) = role {
            self.draft.push((who, r));
        }
        Ok(())
    }

    pub fn pitch(&mut self, cx: &mut Ctx, template: u8, target_dm: (i32, i32), escape_dm: (i32, i32), signal: Signal) -> Result<(), SimError> {
        let tpls = templates();
        let ti = template as usize;
        let t = tpls.get(ti).ok_or_else(|| SimError::InvalidCommand(format!("pitch: no scheme template {template}")))?;
        let fail = |cx: &mut Ctx, why| push(cx.shared, SchemeEvent::PitchFailed { why });
        if cx.crew.cred < t.min_cred {
            fail(cx, PitchFailure::NotKnownEnough { needed: CredTier::of(t.min_cred) });
            return Ok(());
        }
        if self.active().is_some() {
            fail(cx, PitchFailure::Busy);
            return Ok(());
        }
        let drawn = Vec2::new(target_dm.0 as f32 / 10.0, target_dm.1 as f32 / 10.0);
        let Some(target) = cx
            .map
            .props
            .iter()
            .filter(|p| p.kind == t.target && dist(p.pos, drawn) <= TARGET_SNAP_M)
            .min_by(|a, b| dist(a.pos, drawn).total_cmp(&dist(b.pos, drawn)))
            .map(|p| p.pos)
        else {
            fail(cx, PitchFailure::NoTarget);
            return Ok(());
        };
        let escape_pt = Vec2::new(escape_dm.0 as f32 / 10.0, escape_dm.1 as f32 / 10.0);
        let escape = crew::walkable_near(cx.map, escape_pt);
        if dist(escape, escape_pt) > 3.0 || dist(escape, target) < MIN_ESCAPE_M {
            fail(cx, PitchFailure::BadEscape);
            return Ok(());
        }
        let Some(me) = cx.shared.bodies.get(&cx.shared.player).map(|b| b.pos) else {
            return Err(SimError::InvalidCommand("pitch: the player has no body".into()));
        };
        let hour = cx.shared.clock.hour();
        let gathered: Vec<EntityId> = cx
            .crew
            .animals
            .iter()
            .filter(|a| cx.shared.bodies.get(&a.id).is_some_and(|b| dist(b.pos, me) <= GATHER_M))
            .map(|a| a.id)
            .collect();
        let draft: Vec<(EntityId, SchemeRole)> = if self.draft.is_empty() {
            auto_assign(t, cx.crew, &gathered, hour)
        } else {
            self.draft.clone()
        };
        if draft.is_empty() {
            fail(cx, if gathered.is_empty() { PitchFailure::NobodyHere } else { PitchFailure::NoRaider });
            return Ok(());
        }
        let id = self.next_id;
        let mut taken: Vec<(SchemeRole, u8)> = Vec::new();
        let mut parts: Vec<Participant> = Vec::new();
        let mut verdicts: Vec<SchemeEvent> = Vec::new();
        for (who, role) in &draft {
            let Some(a) = cx.crew.animal(*who) else { continue };
            let used = taken.iter().find(|(r, _)| r == role).map_or(0, |(_, n)| *n);
            let verdict = if !gathered.contains(who) {
                Err(Refusal::NotGathered)
            } else if used >= t.slots_for(*role) {
                Err(Refusal::NoSlot)
            } else {
                consider(t, *role, a, cx.crew.cred, hour)
            };
            match verdict {
                Ok(()) => {
                    match taken.iter_mut().find(|(r, _)| r == role) {
                        Some((_, n)) => *n += 1,
                        None => taken.push((*role, 1)),
                    }
                    verdicts.push(SchemeEvent::Accepted { who: *who, role: *role });
                    parts.push(Participant { who: *who, role: *role, stage: Stage::Heading, haul_kg: 0.0 });
                }
                Err(why) => verdicts.push(SchemeEvent::Refused { who: *who, role: *role, why }),
            }
        }
        let has_raider = parts.iter().any(|p| p.role == SchemeRole::Raider);
        if !has_raider {
            for v in verdicts {
                push(cx.shared, v);
            }
            fail(cx, PitchFailure::NoRaider);
            return Ok(());
        }
        self.draft.clear();
        self.next_id += 1;
        for v in verdicts {
            push(cx.shared, v);
        }
        push(cx.shared, SchemeEvent::Pitched { id, template: ti });
        let household = nearest_household(cx.humans, target);
        let mut run = SchemeRun {
            id,
            template: ti,
            target,
            escape,
            signal,
            parts,
            phase: Phase::Approach,
            started: cx.shared.tick,
            progress: 0,
            heat: 0.0,
            stinger: 0,
            hauled_kg: 0.0,
            household,
        };
        for k in 0..run.parts.len() {
            let (who, role) = (run.parts[k].who, run.parts[k].role);
            let post = post_for(cx.map, role, target, escape, k);
            if let Err(why) = cx.calls.dispatch(cx.shared, cx.crew, who, post) {
                run.parts[k].stage = Stage::Bailed(match why {
                    crate::calls::CallFailure::TargetAsleep => Bail::Dropped(DropReason::Night),
                    _ => Bail::Forgot,
                });
                push(cx.shared, SchemeEvent::Bailed { id, who, role, why: run.parts[k].stage_bail() });
            }
        }
        self.runs.push(run);
        if self.runs.len() > MAX_RUNS {
            if let Some(i) = self.runs.iter().position(|r| r.phase.is_over()) {
                self.runs.remove(i);
            }
        }
        Ok(())
    }
}

impl Participant {
    fn stage_bail(&self) -> Bail {
        match self.stage {
            Stage::Bailed(b) => b,
            _ => Bail::Forgot,
        }
    }
}

fn nearest_household(humans: &HumansState, at: Vec2) -> Option<usize> {
    humans
        .households
        .iter()
        .enumerate()
        .map(|(i, h)| (i, dist(h.center, at)))
        .filter(|(_, d)| *d <= 45.0)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i)
}

pub fn post_for(map: &MapData, role: SchemeRole, target: Vec2, escape: Vec2, k: usize) -> Vec2 {
    let away = {
        let d = dist(target, escape).max(1e-3);
        Vec2::new((escape.x - target.x) / d, (escape.y - target.y) / d)
    };
    let side = Vec2::new(-away.y, away.x);
    let spread = (k as f32 % 3.0 - 1.0) * 1.5;
    let (along, off) = match role {
        SchemeRole::Raider => (0.0, 0.0),
        SchemeRole::Carrier => (3.0, spread),
        SchemeRole::Lookout => (8.0, 3.0 + spread),
        SchemeRole::Distraction => (10.0, -4.0 + spread),
    };
    crew::walkable_near(map, Vec2::new(target.x + away.x * along + side.x * off, target.y + away.y * along + side.y * off))
}

fn auto_assign(t: &SchemeTemplate, crew: &CrewState, gathered: &[EntityId], hour: u32) -> Vec<(EntityId, SchemeRole)> {
    let mut out: Vec<(EntityId, SchemeRole)> = Vec::new();
    let order = [SchemeRole::Raider, SchemeRole::Lookout, SchemeRole::Carrier, SchemeRole::Distraction];
    for role in order {
        for _ in 0..t.slots_for(role) {
            let best = gathered
                .iter()
                .filter(|id| !out.iter().any(|(o, _)| o == *id))
                .filter_map(|id| crew.animal(*id))
                .filter(|a| consider(t, role, a, crew.cred, hour).is_ok())
                .map(|a| {
                    let fit = match role {
                        SchemeRole::Raider => a.personality.boldness + a.trust,
                        SchemeRole::Lookout => a.personality.patience + if a.is_bird() { 0.5 } else { 0.0 } + a.trust,
                        SchemeRole::Carrier => a.def().carry_kg + a.trust,
                        SchemeRole::Distraction => a.personality.sociability + a.personality.boldness,
                    };
                    (a.id, fit)
                })
                .fold(None::<(EntityId, f32)>, |best, c| match best {
                    Some(b) if b.1 >= c.1 => Some(b),
                    _ => Some(c),
                });
            if let Some((id, _)) = best {
                out.push((id, role));
            }
        }
    }
    out
}


pub fn pressure(humans: &HumansState, shared: &sim::Shared, at: Vec2) -> f32 {
    let mut p = 1.0;
    for h in humans.humans.iter().filter(|h| h.presence == Presence::Outside) {
        let Some(b) = shared.bodies.get(&h.id) else { continue };
        let d = dist(b.pos, at);
        if d > SIGHT_M {
            continue;
        }
        let near = 1.0 - 0.5 * d / SIGHT_M;
        p += near
            * match h.mind.alert {
                Alert::Unaware => 0.4,
                Alert::Curious => 1.5,
                Alert::Searching => 2.5,
                Alert::Chasing => 4.0,
            };
    }
    for pet in humans.pets.iter().filter(|p| p.presence == Presence::Outside && p.kind == PetKind::Dog) {
        let Some(b) = shared.bodies.get(&pet.id) else { continue };
        let d = dist(b.pos, at);
        if d > SIGHT_M {
            continue;
        }
        let near = 1.0 - 0.5 * d / SIGHT_M;
        p += near
            * match pet.mind.alert {
                Alert::Unaware => 0.3,
                Alert::Curious => 1.0,
                _ => 2.0,
            };
    }
    p
}

fn suspicious(humans: &HumansState, shared: &sim::Shared, at: Vec2) -> bool {
    let near = |id: &EntityId| shared.bodies.get(id).is_some_and(|b| dist(b.pos, at) <= SIGHT_M);
    humans.humans.iter().any(|h| h.presence == Presence::Outside && h.mind.alert != Alert::Unaware && near(&h.id))
        || humans.pets.iter().any(|p| p.presence == Presence::Outside && p.mind.alert != Alert::Unaware && near(&p.id))
}

enum Heard {
    Done(EntityId),
    Dropped(EntityId, DropReason),
    Lost(EntityId),
}

pub fn step_schemes(state: &mut SchemesState, cx: &mut Ctx) {
    let mut heard = Vec::new();
    for e in &cx.shared.journal[state.scanned.min(cx.shared.journal.len())..] {
        match &e.kind {
            EventKind::CallDone { who, kind: CallKind::Send(Errand::Scheme), .. } => heard.push(Heard::Done(*who)),
            EventKind::CallDropped { who, kind: CallKind::Send(Errand::Scheme), why } => heard.push(Heard::Dropped(*who, *why)),
            EventKind::CallReceived { who, kind: CallKind::Send(Errand::Scheme), outcome, .. }
                if matches!(outcome, CallOutcome::Forgot | CallOutcome::Asleep) =>
            {
                heard.push(Heard::Lost(*who))
            }
            _ => {}
        }
    }
    state.scanned = cx.shared.journal.len();

    let mut runs = std::mem::take(&mut state.runs);
    for run in runs.iter_mut().filter(|r| !r.phase.is_over()) {
        step_run(run, &heard, cx);
    }
    state.runs = runs;
}

fn bail(run: &mut SchemeRun, k: usize, why: Bail, cx: &mut Ctx) {
    let p = &mut run.parts[k];
    p.stage = Stage::Bailed(why);
    let (who, role) = (p.who, p.role);
    cx.calls.scatter(cx.crew, who);
    push(cx.shared, SchemeEvent::Bailed { id: run.id, who, role, why });
}

fn scatter_all(run: &SchemeRun, cx: &mut Ctx) {
    for p in run.parts.iter().filter(|p| !p.bailed()) {
        cx.calls.scatter(cx.crew, p.who);
    }
}

fn finish(run: &mut SchemeRun, phase: Phase, cx: &mut Ctx) {
    run.phase = phase;
    let id = run.id;
    match phase {
        Phase::Succeeded => push(cx.shared, SchemeEvent::Succeeded { id }),
        Phase::Blown => push(cx.shared, SchemeEvent::Blown { id }),
        Phase::Aborted(why) => push(cx.shared, SchemeEvent::Aborted { id, why }),
        _ => {}
    }
}

fn report_incident(run: &SchemeRun, cx: &mut Ctx) {
    let t = run.template();
    let species = cx.shared.species;
    let tick = cx.shared.tick;
    let result = match (t.target, run.household) {
        (PropKind::Bin, _) => cx.humans.report_bin_raid(&mut cx.shared.sim.journal, tick, run.target, species).map(Some),
        (_, Some(hi)) => cx.humans.report_incident(&mut cx.shared.sim.journal, tick, hi, Place::Garden, species).map(|_| Some(hi)),
        (_, None) => Ok(None),
    };
    push(cx.shared, SchemeEvent::Incident { id: run.id, household: result.unwrap_or(None) });
}

fn reward(run: &SchemeRun, success: bool, cx: &mut Ctx) {
    let (trust, cred, cause) = if success {
        (SUCCESS_TRUST, SUCCESS_CRED, CrewCause::SchemeDone)
    } else {
        (-BLOWN_TRUST, -BLOWN_CRED, CrewCause::SchemeBlown)
    };
    let mut first = true;
    for p in run.parts.iter().filter(|p| !p.bailed()) {
        let boldness = cx.crew.animal(p.who).map_or(0.5, |a| a.personality.boldness);
        let t = if success { trust } else { trust * (1.5 - boldness) };
        let _ = cx.crew.scheme_result(cx.shared, p.who, t, if first { cred } else { 0.0 }, cause);
        first = false;
    }
}

fn step_run(run: &mut SchemeRun, heard: &[Heard], cx: &mut Ctx) {
    let t = run.template();
    let tick = cx.shared.tick;
    let id = run.id;

    for h in heard {
        let who = match h {
            Heard::Done(w) | Heard::Dropped(w, _) | Heard::Lost(w) => *w,
        };
        let Some(k) = run.parts.iter().position(|p| p.who == who) else { continue };
        let stage = run.parts[k].stage;
        if !matches!(stage, Stage::Heading | Stage::Hauling) {
            continue;
        }
        match h {
            Heard::Done(_) if stage == Stage::Heading => {
                run.parts[k].stage = Stage::InPlace;
                push(cx.shared, SchemeEvent::Posted { id, who, role: run.parts[k].role });
            }
            Heard::Done(_) => {
                run.parts[k].stage = Stage::Delivered;
                run.hauled_kg += run.parts[k].haul_kg;
            }
            Heard::Dropped(_, why) => {
                run.parts[k].stage = Stage::Bailed(Bail::Dropped(*why));
                push(cx.shared, SchemeEvent::Bailed { id, who, role: run.parts[k].role, why: Bail::Dropped(*why) });
            }
            Heard::Lost(_) => {
                run.parts[k].stage = Stage::Bailed(Bail::Forgot);
                push(cx.shared, SchemeEvent::Bailed { id, who, role: run.parts[k].role, why: Bail::Forgot });
            }
        }
    }

    if matches!(run.phase, Phase::Approach | Phase::Working) && !run.parts.iter().any(|p| p.role == SchemeRole::Raider && !p.bailed()) {
        scatter_all(run, cx);
        return finish(run, Phase::Aborted(AbortReason::NoRaider), cx);
    }

    match run.phase {
        Phase::Approach => {
            if tick.saturating_sub(run.started) > APPROACH_TIMEOUT {
                scatter_all(run, cx);
                return finish(run, Phase::Aborted(AbortReason::TooSlow), cx);
            }
            let raiders_in = run.parts.iter().filter(|p| p.role == SchemeRole::Raider && !p.bailed()).all(|p| p.stage == Stage::InPlace);
            let others_in = run.parts.iter().filter(|p| p.role != SchemeRole::Raider && !p.bailed()).all(|p| p.stage == Stage::InPlace)
                || tick.saturating_sub(run.started) > READY_WAIT;
            if raiders_in && others_in {
                for p in run.parts.iter_mut().filter(|p| p.role == SchemeRole::Raider && !p.bailed()) {
                    p.stage = Stage::Working;
                }
                run.phase = Phase::Working;
                push(cx.shared, SchemeEvent::WorkStarted { id });
            } else {
                bail_checks(run, cx);
            }
        }
        Phase::Working => {
            if tick % NOISE_EVERY == 0 && cx.humans.emit_noise(run.target, NOISE_RADIUS, NoiseSource::Other).is_err() {
                scatter_all(run, cx);
                return finish(run, Phase::Aborted(AbortReason::Internal), cx);
            }
            if let Some(k) = run.parts.iter().position(|p| p.role == SchemeRole::Lookout && p.stage == Stage::InPlace) {
                if suspicious(cx.humans, cx.shared, run.target) {
                    return signal(run, k, cx);
                }
            }
            let mut rate = t.heat_rate * pressure(cx.humans, cx.shared, run.target);
            if !run.in_place(SchemeRole::Lookout) {
                rate *= 1.5;
            }
            if run.in_place(SchemeRole::Distraction) {
                rate *= 0.7;
            }
            run.heat = (run.heat + rate).min(1.0);
            run.progress += 1;
            sound_stingers(run, cx);
            if run.heat >= 1.0 {
                return blow(run, cx);
            }
            bail_checks(run, cx);
            if !run.parts.iter().any(|p| p.role == SchemeRole::Raider && !p.bailed()) {
                return;
            }
            if run.progress >= t.work_ticks {
                start_hauling(run, cx);
            }
        }
        Phase::Hauling => {
            let rate = t.heat_rate * 0.5 * (pressure(cx.humans, cx.shared, run.target) - 1.0);
            run.heat = (run.heat + rate - 0.001).clamp(0.0, 1.0);
            sound_stingers(run, cx);
            if run.heat >= 1.0 {
                return blow(run, cx);
            }
            if run.parts.iter().all(|p| !matches!(p.stage, Stage::Hauling)) {
                arrive(run, cx);
            }
        }
        Phase::Succeeded | Phase::Blown | Phase::Aborted(_) => {}
    }
}

fn sound_stingers(run: &mut SchemeRun, cx: &mut Ctx) {
    while (run.stinger as usize) < STINGERS.len() && run.heat >= STINGERS[run.stinger as usize] {
        run.stinger += 1;
        push(cx.shared, SchemeEvent::Stinger { id: run.id, level: run.stinger });
    }
}

fn bail_checks(run: &mut SchemeRun, cx: &mut Ctx) {
    for k in 0..run.parts.len() {
        if !matches!(run.parts[k].stage, Stage::InPlace | Stage::Working | Stage::Heading) {
            continue;
        }
        let Some(a) = cx.crew.animal(run.parts[k].who) else { continue };
        if run.heat > bail_heat(a) {
            bail(run, k, Bail::TooHot, cx);
        }
    }
}

fn signal(run: &mut SchemeRun, lookout: usize, cx: &mut Ctx) {
    let by = run.parts[lookout].who;
    push(cx.shared, SchemeEvent::Signalled { id: run.id, by, signal: run.signal });
    let t = run.template();
    match run.signal {
        Signal::Scatter => scatter_all(run, cx),
        Signal::Regroup => {
            let frac = (run.progress as f32 / t.work_ticks as f32).clamp(0.0, 1.0);
            let kg = distribute(run, cx, t.loot_kg * frac, false);
            for p in run.parts.iter().filter(|p| !p.bailed()) {
                cx.calls.assign(cx.crew, cx.shared, p.who, run.escape, true);
            }
            run.hauled_kg = kg;
            for p in run.parts.iter_mut().filter(|p| !p.bailed()) {
                p.stage = Stage::Delivered;
            }
            if kg > 0.0 {
                make_cache(run, kg, cx);
            }
        }
    }
    finish(run, Phase::Aborted(AbortReason::Signalled), cx);
}

fn distribute(run: &mut SchemeRun, cx: &mut Ctx, kg: f32, send: bool) -> f32 {
    let has_carrier = run.parts.iter().any(|p| p.role == SchemeRole::Carrier && p.stage == Stage::InPlace);
    let escape = run.escape;
    let mut left = kg;
    let mut handed = 0.0;
    for k in 0..run.parts.len() {
        let p = &run.parts[k];
        let hauls = if has_carrier { p.role == SchemeRole::Carrier && p.stage == Stage::InPlace } else { p.role == SchemeRole::Raider && !p.bailed() };
        if !hauls || left <= 0.0 {
            continue;
        }
        let cap = cx.crew.animal(p.who).map_or(0.0, |a| a.def().carry_kg);
        let share = cap.min(left);
        if share <= 0.0 {
            continue;
        }
        left -= share;
        handed += share;
        run.parts[k].haul_kg = share;
        if send {
            run.parts[k].stage = Stage::Hauling;
            let who = run.parts[k].who;
            if let Err(why) = cx.calls.dispatch(cx.shared, cx.crew, who, escape) {
                let b = match why {
                    crate::calls::CallFailure::TargetAsleep => Bail::Dropped(DropReason::Night),
                    _ => Bail::Forgot,
                };
                run.parts[k].stage = Stage::Bailed(b);
                run.parts[k].haul_kg = 0.0;
                handed -= share;
                push(cx.shared, SchemeEvent::Bailed { id: run.id, who, role: run.parts[k].role, why: b });
            }
        }
    }
    handed
}

fn start_hauling(run: &mut SchemeRun, cx: &mut Ctx) {
    let t = run.template();
    for p in run.parts.iter_mut().filter(|p| p.stage == Stage::Working) {
        p.stage = Stage::InPlace;
    }
    if t.loot_kg <= 0.0 {
        report_incident(run, cx);
        reward(run, true, cx);
        for p in run.parts.iter().filter(|p| !p.bailed()) {
            cx.calls.assign(cx.crew, cx.shared, p.who, run.escape, true);
        }
        return finish(run, Phase::Succeeded, cx);
    }
    let handed = distribute(run, cx, t.loot_kg, true);
    push(cx.shared, SchemeEvent::Hauling { id: run.id, kg: handed, left_behind: (t.loot_kg - handed).max(0.0) });
    if handed <= 0.0 {
        scatter_all(run, cx);
        report_incident(run, cx);
        return finish(run, Phase::Aborted(AbortReason::NothingCarried), cx);
    }
    run.phase = Phase::Hauling;
}

fn arrive(run: &mut SchemeRun, cx: &mut Ctx) {
    report_incident(run, cx);
    let kg = run.hauled_kg;
    if kg <= 0.0 {
        scatter_all(run, cx);
        return finish(run, Phase::Aborted(AbortReason::NothingCarried), cx);
    }
    make_cache(run, kg, cx);
    reward(run, true, cx);
    finish(run, Phase::Succeeded, cx);
}

fn make_cache(run: &SchemeRun, kg: f32, cx: &mut Ctx) {
    let t = run.template();
    let shares: Vec<(EntityId, f32)> = run.parts.iter().filter(|p| !p.bailed()).map(|p| (p.who, p.role.share_weight())).collect();
    let id = cx.loot.add_cache(run.escape, kg, t.loot, run.id, shares);
    let _ = id;
    push(cx.shared, SchemeEvent::Cached { id: run.id, kg });
}

fn blow(run: &mut SchemeRun, cx: &mut Ctx) {
    scatter_all(run, cx);
    report_incident(run, cx);
    reward(run, false, cx);
    finish(run, Phase::Blown, cx);
}
