//! Learnable species tricks (docs/pacing.md, docs/tasks/tricks.md; client `ui/tricks.rs`).
//!
//! A trick is something the player's species could plausibly learn. It is learned by *doing* (eating at
//! a bin, lingering by a drain, being spotted, sleeping) or by *watching* a crew animal, and it only ever
//! unlocks an [`Interaction`]: a new thing the animal may try. A trick never changes speed, needs, health or
//! any other stat, and the data format has no field that could.
//!
//! Data: `assets/data/tricks.ron`, validated against `species.ron` by [`TrickDb::load`]; every error names
//! the trick and field. Unlocking is exposed through [`TricksState::can`]; other modules ask, they are
//! never told. Learning is deterministic: it only reads the sim's own journal, positions and the crew.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::OnceLock;

use crate::core::hash::{Hasher, StateHash};
use crate::core::{Event, EventKind, TICKS_PER_SECOND};
use crate::crew::CrewState;
use crate::humans::Alert;
use crate::crew::dist;
use crate::map::{MapData, PropKind};
use crate::ron::{self, RonError, Value};
use crate::species::{Ability, DietItem, Kind, SpeciesDb};
use crate::survival::FoodKind;
use crate::world::Shared;

/// How close (metres) the player must be to a prop for `Near*` practice to count.
pub const NEAR_M: f32 = 2.5;
/// How close (metres) an awake crew animal must be to be watched.
pub const WATCH_M: f32 = 8.0;
/// Two "spotted" moments closer together than this many ticks count as one.
pub const SPOTTED_GAP_TICKS: u64 = 100;

const TRICK_DATA: &str = include_str!("../../../assets/data/tricks.ron");

/// The bundled trick data, checked against the bundled species data.
pub fn trick_db() -> &'static TrickDb {
    static DB: OnceLock<TrickDb> = OnceLock::new();
    DB.get_or_init(|| {
        TrickDb::load(TRICK_DATA, crate::crew::species_db()).expect("assets/data/tricks.ron is valid")
    })
}

macro_rules! idents {
    ($(#[$m:meta])* $name:ident { $($var:ident),+ $(,)? }) => {
        $(#[$m])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
        pub enum $name { $($var),+ }
        impl $name {
            pub const ALL: &'static [$name] = &[$($name::$var),+];
            pub fn parse(s: &str) -> Option<$name> {
                match s { $(stringify!($var) => Some($name::$var),)+ _ => None }
            }
        }
    };
}

idents!(
    /// A new thing the animal may try. Unlocked by a trick; never a stat.
    Interaction {
        OpenLatch, LiftLid, UnhookStrap, TipBin, GnawThrough, WashFood, ReadBinDay, CacheFood, FakeCache,
        ListenForPrey, FollowScent, DigUnder, DigGrubs, ReuseBurrow, FreezeStill, PlayDead, CurlUp, WarnOff,
        ClimbPipe, WireRoute, RoofJump, SqueezeDoor, SwimRoute, GapRoute, ForageHigh, FeederBypass, FindBowl,
        CarryBedding, BuildNest, MarkTerritory, ReingestDroppings
    });

idents!(
    /// Something the player does that a trick can be learned from. `Ate*`, `Drank`, `Slept` and `Spotted`
    /// count events; `Near*` counts seconds within [`NEAR_M`] of that kind of prop.
    Practice {
        AteBin, AteDumpster, AteTree, AteGarden, AtePetBowl, AteTakeaway, Drank, Slept, Spotted,
        NearBin, NearDumpster, NearTree, NearDrain, NearCompost, NearDeck, NearHedge, NearLamp
    });

impl Practice {
    /// Counted in seconds near a prop rather than in events.
    pub fn is_duration(self) -> bool {
        self.prop().is_some()
    }
    fn prop(self) -> Option<PropKind> {
        Some(match self {
            Practice::NearBin => PropKind::Bin,
            Practice::NearDumpster => PropKind::Dumpster,
            Practice::NearTree => PropKind::Tree,
            Practice::NearDrain => PropKind::Drain,
            Practice::NearCompost => PropKind::Compost,
            Practice::NearDeck => PropKind::Deck,
            Practice::NearHedge => PropKind::Hedge,
            Practice::NearLamp => PropKind::Streetlamp,
            _ => return None,
        })
    }
    /// A short phrase for the notebook ("eating at bins", "lingering by drains").
    pub fn phrase(self) -> &'static str {
        match self {
            Practice::AteBin => "eating from bins",
            Practice::AteDumpster => "eating from dumpsters",
            Practice::AteTree => "eating from fruit trees",
            Practice::AteGarden => "foraging in gardens",
            Practice::AtePetBowl => "eating from pet bowls",
            Practice::AteTakeaway => "eating dropped takeaway",
            Practice::Drank => "drinking",
            Practice::Slept => "sleeping through the day",
            Practice::Spotted => "being spotted by a person",
            Practice::NearBin => "lingering by bins",
            Practice::NearDumpster => "lingering by dumpsters",
            Practice::NearTree => "lingering under trees",
            Practice::NearDrain => "lingering by drains",
            Practice::NearCompost => "lingering by compost",
            Practice::NearDeck => "lingering by decks",
            Practice::NearHedge => "lingering in hedges",
            Practice::NearLamp => "lingering by lamp posts",
        }
    }
    fn of_food(kind: FoodKind) -> Practice {
        match kind {
            FoodKind::Bin => Practice::AteBin,
            FoodKind::Dumpster => Practice::AteDumpster,
            FoodKind::Tree => Practice::AteTree,
            FoodKind::Garden => Practice::AteGarden,
            FoodKind::PetBowl => Practice::AtePetBowl,
            FoodKind::Takeaway => Practice::AteTakeaway,
        }
    }
}

/// One way to learn a trick.
#[derive(Clone, Debug, PartialEq)]
pub enum Learn {
    /// Do `practice` `amount` times (events), or for `amount` seconds (`Near*`).
    Doing { practice: Practice, amount: u32 },
    /// Spend `seconds` within [`WATCH_M`] of an awake crew animal of `species`.
    Watching { species: String, seconds: u32 },
}

impl Learn {
    /// Progress units needed, in ticks for durations and events otherwise.
    fn needed(&self) -> u32 {
        match self {
            Learn::Doing { practice, amount } if practice.is_duration() => amount * TICKS_PER_SECOND,
            Learn::Doing { amount, .. } => *amount,
            Learn::Watching { seconds, .. } => seconds * TICKS_PER_SECOND,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TrickDef {
    pub id: String,
    pub name: String,
    pub species: Vec<String>,
    pub abilities: Vec<Ability>,
    pub diet: Vec<DietItem>,
    pub learn: Vec<Learn>,
    pub unlocks: Interaction,
    pub note: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum TrickError {
    Parse(RonError),
    Invalid(String),
}

impl fmt::Display for TrickError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TrickError::Parse(e) => write!(f, "trick data parse error: {e}"),
            TrickError::Invalid(m) => write!(f, "invalid trick data: {m}"),
        }
    }
}

impl std::error::Error for TrickError {}

fn bad<T>(msg: String) -> Result<T, TrickError> {
    Err(TrickError::Invalid(msg))
}

#[derive(Clone, Debug, PartialEq)]
pub struct TrickDb {
    pub tricks: Vec<TrickDef>,
}

impl TrickDb {
    pub fn get(&self, id: &str) -> Option<&TrickDef> {
        self.tricks.iter().find(|t| t.id == id)
    }

    /// Tricks this species can learn, in file order.
    pub fn for_species<'a>(&'a self, species_id: &'a str) -> impl Iterator<Item = &'a TrickDef> {
        self.tricks.iter().filter(move |t| t.species.iter().any(|s| s == species_id))
    }

    /// Parse `tricks.ron` text and validate it against the species data. Every trick must be learnable by
    /// playable mammals only, be listed in each species' `tricks`, need only abilities and diet the species
    /// has, and be learnable by doing. Every playable species' listed tricks must have a definition.
    pub fn load(text: &str, species: &SpeciesDb) -> Result<TrickDb, TrickError> {
        let root = ron::parse(text).map_err(TrickError::Parse)?;
        check_fields(&root, "Tricks", &["tricks"])?;
        let mut tricks = Vec::new();
        for v in list(&root, "Tricks", "tricks")? {
            tricks.push(parse_trick(v)?);
        }
        let db = TrickDb { tricks };
        db.validate(species)?;
        Ok(db)
    }

    fn validate(&self, species: &SpeciesDb) -> Result<(), TrickError> {
        for (i, t) in self.tricks.iter().enumerate() {
            let id = &t.id;
            if !is_snake(id) {
                return bad(format!("{id}: id is not snake_case"));
            }
            if self.tricks[..i].iter().any(|o| o.id == t.id) {
                return bad(format!("{id}: defined twice"));
            }
            if t.name.trim().is_empty() || t.note.trim().is_empty() {
                return bad(format!("{id}: name and plausibility note must not be empty"));
            }
            if t.species.is_empty() {
                return bad(format!("{id}: no species"));
            }
            for sid in &t.species {
                let Some(def) = species.get(sid) else { return bad(format!("{id}: unknown species '{sid}'")) };
                if def.kind != Kind::Mammal {
                    return bad(format!("{id}: '{sid}' is not a playable mammal"));
                }
                for a in &t.abilities {
                    if !def.has_ability(*a) {
                        return bad(format!("{id}: implausible for '{sid}', which cannot {a:?}"));
                    }
                }
                for d in &t.diet {
                    if !def.diet.contains(d) {
                        return bad(format!("{id}: implausible for '{sid}', which does not eat {d:?}"));
                    }
                }
                if !def.tricks.contains(id) {
                    return bad(format!("{id}: species.ron does not list it under '{sid}'"));
                }
            }
            if t.species.iter().enumerate().any(|(j, s)| t.species[..j].contains(s)) {
                return bad(format!("{id}: a species is listed twice"));
            }
            if t.learn.is_empty() || !t.learn.iter().any(|l| matches!(l, Learn::Doing { .. })) {
                return bad(format!("{id}: needs at least one Doing way to learn it"));
            }
            for l in &t.learn {
                match l {
                    Learn::Doing { practice, amount } => {
                        let max = if practice.is_duration() { 600 } else { 20 };
                        if *amount == 0 || *amount > max {
                            return bad(format!("{id}: {practice:?} amount must be 1..={max}, got {amount}"));
                        }
                    }
                    Learn::Watching { species: w, seconds } => {
                        if species.get(w).is_none() {
                            return bad(format!("{id}: watches unknown species '{w}'"));
                        }
                        if t.species.contains(w) {
                            return bad(format!("{id}: cannot learn by watching its own species '{w}'"));
                        }
                        if *seconds == 0 || *seconds > 600 {
                            return bad(format!("{id}: watching seconds must be 1..=600, got {seconds}"));
                        }
                    }
                }
            }
        }
        for s in species.species.iter().filter(|s| s.kind == Kind::Mammal) {
            for t in &s.tricks {
                match self.get(t) {
                    None => return bad(format!("{}: trick '{t}' has no definition in tricks.ron", s.id)),
                    Some(d) if !d.species.contains(&s.id) => {
                        return bad(format!("{}: trick '{t}' is defined but not for this species", s.id))
                    }
                    Some(_) => {}
                }
            }
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------------------------
// Parsing helpers
// ---------------------------------------------------------------------------------------------

fn is_snake(s: &str) -> bool {
    !s.is_empty()
        && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        && !s.starts_with('_')
        && !s.ends_with('_')
}

fn check_fields(v: &Value, ctx: &str, allowed: &[&str]) -> Result<(), TrickError> {
    let Some(fields) = v.fields() else { return bad(format!("{ctx}: expected a struct")) };
    for (k, _) in fields {
        if !allowed.contains(&k.as_str()) {
            return bad(format!("{ctx}: unknown field '{k}' (tricks may only unlock interactions)"));
        }
    }
    for a in allowed {
        if v.field(a).is_none() {
            return bad(format!("{ctx}: missing field '{a}'"));
        }
    }
    Ok(())
}

fn field<'a>(v: &'a Value, ctx: &str, name: &str) -> Result<&'a Value, TrickError> {
    v.field(name).ok_or_else(|| TrickError::Invalid(format!("{ctx}: missing field '{name}'")))
}

fn list<'a>(v: &'a Value, ctx: &str, name: &str) -> Result<&'a [Value], TrickError> {
    field(v, ctx, name)?.as_list().ok_or_else(|| TrickError::Invalid(format!("{ctx}.{name}: expected a list")))
}

fn string(v: &Value, ctx: &str, name: &str) -> Result<String, TrickError> {
    field(v, ctx, name)?
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| TrickError::Invalid(format!("{ctx}.{name}: expected a string")))
}

fn whole(v: &Value, ctx: &str, name: &str) -> Result<u32, TrickError> {
    let n = field(v, ctx, name)?
        .as_f64()
        .ok_or_else(|| TrickError::Invalid(format!("{ctx}.{name}: expected a number")))?;
    if n.fract() != 0.0 || !(0.0..=1.0e6).contains(&n) {
        return bad(format!("{ctx}.{name}: expected a whole number, got {n}"));
    }
    Ok(n as u32)
}

fn idents<T>(v: &Value, ctx: &str, name: &str, parse: fn(&str) -> Option<T>) -> Result<Vec<T>, TrickError> {
    list(v, ctx, name)?
        .iter()
        .map(|x| {
            let i = x.as_ident().ok_or_else(|| TrickError::Invalid(format!("{ctx}.{name}: expected identifiers")))?;
            parse(i).ok_or_else(|| TrickError::Invalid(format!("{ctx}.{name}: unknown variant '{i}'")))
        })
        .collect()
}

fn parse_learn(v: &Value, ctx: &str) -> Result<Learn, TrickError> {
    let Value::Struct(Some(kind), _) = v else { return bad(format!("{ctx}.learn: expected Doing(..) or Watching(..)")) };
    match kind.as_str() {
        "Doing" => {
            check_fields(v, &format!("{ctx}.learn.Doing"), &["practice", "amount"])?;
            let p = field(v, ctx, "practice")?.as_ident().and_then(Practice::parse);
            let Some(practice) = p else { return bad(format!("{ctx}.learn: unknown practice")) };
            Ok(Learn::Doing { practice, amount: whole(v, ctx, "amount")? })
        }
        "Watching" => {
            check_fields(v, &format!("{ctx}.learn.Watching"), &["species", "seconds"])?;
            Ok(Learn::Watching { species: string(v, ctx, "species")?, seconds: whole(v, ctx, "seconds")? })
        }
        other => bad(format!("{ctx}.learn: unknown way to learn '{other}'")),
    }
}

fn parse_trick(v: &Value) -> Result<TrickDef, TrickError> {
    check_fields(v, "Trick", &["id", "name", "species", "requires", "learn", "unlocks", "note"])?;
    let id = string(v, "Trick", "id")?;
    let req = field(v, &id, "requires")?;
    check_fields(req, &format!("{id}.requires"), &["abilities", "diet"])?;
    let species = list(v, &id, "species")?
        .iter()
        .map(|x| x.as_str().map(str::to_string).ok_or_else(|| TrickError::Invalid(format!("{id}.species: expected strings"))))
        .collect::<Result<Vec<_>, _>>()?;
    let learn = list(v, &id, "learn")?.iter().map(|l| parse_learn(l, &id)).collect::<Result<Vec<_>, _>>()?;
    let unlocks = field(v, &id, "unlocks")?
        .as_ident()
        .and_then(Interaction::parse)
        .ok_or_else(|| TrickError::Invalid(format!("{id}.unlocks: not a known interaction")))?;
    Ok(TrickDef {
        name: string(v, &id, "name")?,
        species,
        abilities: idents(req, &id, "abilities", Ability::parse)?,
        diet: idents(req, &id, "diet", DietItem::parse)?,
        learn,
        unlocks,
        note: string(v, &id, "note")?,
        id,
    })
}

// ---------------------------------------------------------------------------------------------
// State and step
// ---------------------------------------------------------------------------------------------

/// A trick the player has learned.
#[derive(Clone, Debug, PartialEq)]
pub struct KnownTrick {
    pub id: String,
    pub day: u32,
    pub tick: u64,
}

#[derive(Clone, Debug, Default)]
pub struct TricksState {
    /// Journal entries already looked at.
    scanned: usize,
    /// Learned tricks in the order they were learned.
    pub known: Vec<KnownTrick>,
    /// Progress per (trick id, index into its `learn` list), in events or ticks.
    progress: BTreeMap<(String, u8), u32>,
    last_spotted: Option<u64>,
}

impl StateHash for TricksState {
    fn hash_into(&self, h: &mut Hasher) {
        h.write_u64(self.scanned as u64);
        h.write_u64(self.known.len() as u64);
        for k in &self.known {
            h.write_u64(k.id.len() as u64);
            h.write_bytes(k.id.as_bytes());
            h.write_u32(k.day);
            h.write_u64(k.tick);
        }
        h.write_u64(self.progress.len() as u64);
        for ((id, alt), n) in &self.progress {
            h.write_u64(id.len() as u64);
            h.write_bytes(id.as_bytes());
            h.write_u8(*alt);
            h.write_u32(*n);
        }
        h.write_u64(self.last_spotted.map_or(0, |t| t + 1));
    }
}

impl TricksState {
    pub fn knows(&self, trick: &str) -> bool {
        self.known.iter().any(|k| k.id == trick)
    }

    /// Whether any learned trick has unlocked `interaction`.
    pub fn can(&self, interaction: Interaction) -> bool {
        self.known.iter().any(|k| trick_db().get(&k.id).is_some_and(|t| t.unlocks == interaction))
    }

    /// Fraction (0..=1) of the closest way to learning `trick`; 1.0 once known, `None` for an unknown id.
    pub fn progress_of(&self, trick: &str) -> Option<f32> {
        let def = trick_db().get(trick)?;
        if self.knows(trick) {
            return Some(1.0);
        }
        let best = def
            .learn
            .iter()
            .enumerate()
            .map(|(i, l)| self.progress.get(&(def.id.clone(), i as u8)).copied().unwrap_or(0) as f32 / l.needed() as f32)
            .fold(0.0f32, f32::max);
        Some(best.min(1.0))
    }

    fn add(&mut self, species: &str, practice: Practice, n: u32, learned: &mut Vec<String>) {
        for t in trick_db().for_species(species) {
            if self.knows(&t.id) || learned.contains(&t.id) {
                continue;
            }
            for (i, l) in t.learn.iter().enumerate() {
                if matches!(l, Learn::Doing { practice: p, .. } if *p == practice) {
                    self.bump(t, i, l, n, learned);
                }
            }
        }
    }

    fn bump(&mut self, t: &TrickDef, alt: usize, l: &Learn, n: u32, learned: &mut Vec<String>) {
        let p = self.progress.entry((t.id.clone(), alt as u8)).or_insert(0);
        *p = (*p + n).min(l.needed());
        if *p >= l.needed() && !learned.contains(&t.id) {
            learned.push(t.id.clone());
        }
    }
}

/// Called once per tick from `Sim::step` after the crew have moved. Reads what the player did this tick
/// (journal, position) and what the crew are doing; learns tricks and journals `TrickLearned`.
pub fn step_tricks(state: &mut TricksState, shared: &mut Shared, map: &MapData, crew: &CrewState) {
    let species = shared.species.data_id();
    let mut learned: Vec<String> = Vec::new();

    // Events since last tick.
    let from = state.scanned.min(shared.journal.len());
    let seen: Vec<(u64, EventKind)> = shared.journal[from..].iter().map(|e| (e.tick, e.kind.clone())).collect();
    state.scanned = shared.journal.len();
    for (tick, kind) in seen {
        let practice = match kind {
            EventKind::Ate { kind } => Some(Practice::of_food(kind)),
            EventKind::Drank { .. } => Some(Practice::Drank),
            EventKind::Rested(_) => Some(Practice::Slept),
            EventKind::AlertChanged { to, .. } if to != Alert::Unaware => {
                let fresh = state.last_spotted.map_or(true, |t| tick >= t + SPOTTED_GAP_TICKS);
                if fresh {
                    state.last_spotted = Some(tick);
                }
                fresh.then_some(Practice::Spotted)
            }
            _ => None,
        };
        if let Some(p) = practice {
            state.add(species, p, 1, &mut learned);
        }
    }

    // Lingering near props, and watching the crew.
    if let Some(me) = shared.bodies.get(&shared.player).map(|b| b.pos) {
        for p in Practice::ALL.iter().copied().filter(|p| p.is_duration()) {
            let kind = p.prop().expect("duration practices name a prop");
            if map.props.iter().any(|q| q.kind == kind && dist(q.pos, me) <= NEAR_M) {
                state.add(species, p, 1, &mut learned);
            }
        }
        let hour = shared.clock.hour();
        let watched: Vec<&str> = crew
            .animals
            .iter()
            .filter(|a| a.is_awake(hour))
            .filter(|a| shared.bodies.get(&a.id).is_some_and(|b| dist(b.pos, me) <= WATCH_M))
            .map(|a| a.def().id.as_str())
            .collect();
        if !watched.is_empty() {
            for t in trick_db().for_species(species) {
                if state.knows(&t.id) {
                    continue;
                }
                for (i, l) in t.learn.iter().enumerate() {
                    if matches!(l, Learn::Watching { species: w, .. } if watched.contains(&w.as_str())) {
                        state.bump(t, i, l, 1, &mut learned);
                    }
                }
            }
        }
    }

    for id in learned {
        let (day, tick) = (shared.clock.day, shared.tick);
        state.known.push(KnownTrick { id: id.clone(), day, tick });
        shared.journal.push(Event { tick, kind: EventKind::TrickLearned { trick: id } });
        // Our own event is already accounted for: do not rescan it (it matches no practice anyway).
        state.scanned = shared.journal.len();
    }
}

#[cfg(test)]
mod tests;
