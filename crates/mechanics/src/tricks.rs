use std::collections::BTreeMap;
use std::fmt;
use std::sync::OnceLock;

use crate::crew::CrewState;
use crate::features::{prop_matches_practice, thing_matches_practice};
use crate::survival::FoodKind;
use crate::{emit, hash_fields, EventKind, Shared, TICKS_PER_SECOND};
use sim::core::hash::{Hasher, StateHash};
use sim::humans::{Alert, HumansState};
use sim::map::{MapData, PropKind};
use sim::ron::{self, RonError, Value};
use sim::species::{Ability, DietItem, Kind, SpeciesDb};

pub const NEAR_M: f32 = 2.5;
pub const WATCH_M: f32 = 8.0;
pub const SPOTTED_GAP_TICKS: u64 = 100;

const TRICK_DATA: &str = include_str!("../../../assets/data/tricks.ron");

pub fn trick_db() -> &'static TrickDb {
    static DB: OnceLock<TrickDb> = OnceLock::new();
    DB.get_or_init(|| TrickDb::load(TRICK_DATA, sim::species::species_db()).expect("assets/data/tricks.ron is valid"))
}

macro_rules! idents {
    ($name:ident { $($var:ident),+ $(,)? }) => {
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

idents!(Interaction {
    OpenLatch, LiftLid, UnhookStrap, TipBin, GnawThrough, WashFood, ReadBinDay, CacheFood, FakeCache,
    ListenForPrey, FollowScent, DigUnder, DigGrubs, ReuseBurrow, FreezeStill, PlayDead, CurlUp, WarnOff,
    ClimbPipe, WireRoute, RoofJump, SqueezeDoor, SwimRoute, GapRoute, ForageHigh, FeederBypass, FindBowl,
    CarryBedding, BuildNest, MarkTerritory, ReingestDroppings
});

idents!(Practice {
    AteBin, AteDumpster, AteTree, AteGarden, AtePetBowl, AteTakeaway, Drank, Slept, Spotted,
    NearBin, NearDumpster, NearTree, NearDrain, NearCompost, NearDeck, NearHedge, NearLamp
});

impl Practice {
    pub fn is_duration(self) -> bool { self.prop().is_some() }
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

#[derive(Clone, Debug, PartialEq)]
pub enum Learn {
    Doing { practice: Practice, amount: u32 },
    Watching { species: String, seconds: u32 },
}

impl Learn {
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

#[derive(Clone, Debug, PartialEq)]
pub struct TrickDb {
    pub tricks: Vec<TrickDef>,
}

impl TrickDb {
    pub fn get(&self, id: &str) -> Option<&TrickDef> {
        self.tricks.iter().find(|t| t.id == id)
    }

    pub fn for_species<'a>(&'a self, species_id: &'a str) -> impl Iterator<Item = &'a TrickDef> {
        self.tricks.iter().filter(move |t| t.species.iter().any(|s| s == species_id))
    }

    pub fn load(text: &str, species: &SpeciesDb) -> Result<TrickDb, TrickError> {
        let root = ron::parse(text).map_err(TrickError::Parse)?;
        let tricks = root
            .read_map("Tricks", |r| r.req_list("tricks")?.iter().map(parse_trick).collect::<Result<Vec<_>, _>>())
            .map_err(TrickError::Invalid)?;
        let db = TrickDb { tricks };
        db.validate(species).map_err(TrickError::Invalid)?;
        Ok(db)
    }

    fn validate(&self, species: &SpeciesDb) -> Result<(), String> {
        for (i, t) in self.tricks.iter().enumerate() {
            let id = &t.id;
            if id.is_empty() || !id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_') || id.starts_with('_') || id.ends_with('_') {
                return Err(format!("{id}: id is not snake_case"));
            }
            if self.tricks[..i].iter().any(|o| o.id == t.id) {
                return Err(format!("{id}: defined twice"));
            }
            if t.name.trim().is_empty() || t.note.trim().is_empty() || t.species.is_empty() {
                return Err(format!("{id}: name, note, and species must not be empty"));
            }
            for sid in &t.species {
                let Some(def) = species.get(sid) else { return Err(format!("{id}: unknown species '{sid}'")) };
                if def.kind != Kind::Mammal {
                    return Err(format!("{id}: '{sid}' is not a playable mammal"));
                }
                if let Some(a) = t.abilities.iter().find(|a| !def.has_ability(**a)) {
                    return Err(format!("{id}: implausible for '{sid}', which cannot {a:?}"));
                }
                if let Some(d) = t.diet.iter().find(|d| !def.diet.contains(d)) {
                    return Err(format!("{id}: implausible for '{sid}', which does not eat {d:?}"));
                }
                if !def.tricks.contains(id) {
                    return Err(format!("{id}: species.ron does not list it under '{sid}'"));
                }
            }
            if t.species.iter().enumerate().any(|(j, s)| t.species[..j].contains(s)) {
                return Err(format!("{id}: a species is listed twice"));
            }
            if !t.learn.iter().any(|l| matches!(l, Learn::Doing { .. })) {
                return Err(format!("{id}: needs at least one Doing way to learn it"));
            }
            for l in &t.learn {
                match l {
                    Learn::Doing { practice, amount } => {
                        let max = if practice.is_duration() { 600 } else { 20 };
                        if *amount == 0 || *amount > max {
                            return Err(format!("{id}: {practice:?} amount must be 1..={max}, got {amount}"));
                        }
                    }
                    Learn::Watching { species: w, seconds } => {
                        if species.get(w).is_none() || t.species.contains(w) || *seconds == 0 || *seconds > 600 {
                            return Err(format!("{id}: invalid Watching({w}, {seconds})"));
                        }
                    }
                }
            }
        }
        for s in species.species.iter().filter(|s| s.kind == Kind::Mammal) {
            for t in &s.tricks {
                if !self.get(t).is_some_and(|d| d.species.contains(&s.id)) {
                    return Err(format!("{}: trick '{t}' missing or not for this species", s.id));
                }
            }
        }
        Ok(())
    }
}

fn parse_learn(v: &Value, ctx: &str) -> Result<Learn, String> {
    let Value::Struct(Some(kind), _) = v else { return Err(format!("{ctx}.learn: expected Doing(..) or Watching(..)")) };
    match kind.as_str() {
        "Doing" => v.read_map(format!("{ctx}.learn.Doing"), |r| Ok(Learn::Doing { practice: r.req_variant("practice", Practice::parse)?, amount: r.req_u32("amount")? })),
        "Watching" => v.read_map(format!("{ctx}.learn.Watching"), |r| Ok(Learn::Watching { species: r.req_str("species")?, seconds: r.req_u32("seconds")? })),
        other => Err(format!("{ctx}.learn: unknown way to learn '{other}'")),
    }
}

fn parse_trick(v: &Value) -> Result<TrickDef, String> {
    v.read_map("Trick", |r| {
        let id = r.req_str("id")?;
        r.set_ctx(id.clone());
        let (abilities, diet) = r.read_sub("requires", |req| Ok((req.req_variants("abilities", Ability::parse)?, req.req_variants("diet", DietItem::parse)?)))?;
        let learn = r.req_list("learn")?.iter().map(|l| parse_learn(l, &id)).collect::<Result<Vec<_>, _>>()?;
        Ok(TrickDef {
            name: r.req_str("name")?,
            species: r.req_strings("species")?,
            abilities,
            diet,
            learn,
            unlocks: r.req_variant("unlocks", Interaction::parse)?,
            note: r.req_str("note")?,
            id,
        })
    })
}

#[derive(Clone, Debug, PartialEq)]
pub struct KnownTrick {
    pub id: String,
    pub day: u32,
    pub tick: u64,
}

impl StateHash for KnownTrick {
    fn hash_into(&self, h: &mut Hasher) {
        hash_fields!(h, self.id, self.day, self.tick);
    }
}

#[derive(Clone, Debug, Default)]
pub struct TricksState {
    scanned: usize,
    pub known: Vec<KnownTrick>,
    progress: BTreeMap<(String, u8), u32>,
    last_spotted: Option<u64>,
}

impl StateHash for TricksState {
    fn hash_into(&self, h: &mut Hasher) {
        hash_fields!(h, self.scanned, self.known, self.progress, self.last_spotted);
    }
}

impl TricksState {
    pub fn knows(&self, trick: &str) -> bool {
        self.known.iter().any(|k| k.id == trick)
    }

    pub fn can(&self, interaction: Interaction) -> bool {
        self.known.iter().any(|k| trick_db().get(&k.id).is_some_and(|t| t.unlocks == interaction))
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

pub fn step_tricks(state: &mut TricksState, shared: &mut Shared, map: &MapData, crew: &CrewState, humans: &HumansState) {
    let species = shared.species.data_id();
    let mut learned: Vec<String> = Vec::new();
    let from = state.scanned.min(shared.journal.len());
    let seen: Vec<(u64, EventKind)> = shared.journal[from..].iter().map(|e| (e.tick, e.kind.clone())).collect();
    state.scanned = shared.journal.len();
    for (tick, kind) in seen {
        let practice = match kind {
            EventKind::Ate { kind } => Some(Practice::of_food(kind)),
            EventKind::Drank { .. } => Some(Practice::Drank),
            EventKind::Rested(_) => Some(Practice::Slept),
            EventKind::AlertChanged { to, .. } if to != Alert::Unaware => {
                let fresh = state.last_spotted.is_none_or(|t| tick >= t + SPOTTED_GAP_TICKS);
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

    if let Some(me) = shared.bodies.get(&shared.player).map(|b| b.pos) {
        for p in Practice::ALL.iter().copied().filter(|p| p.is_duration()) {
            let kind = p.prop().expect("duration practices name a prop");
            let near = map.props.iter().any(|q| prop_matches_practice(q.kind, kind) && q.pos.dist(me) <= NEAR_M)
                || humans.plan.things.iter().any(|t| thing_matches_practice(t.kind, kind) && t.pos.dist(me) <= NEAR_M);
            if near {
                state.add(species, p, 1, &mut learned);
            }
        }
        let hour = shared.clock.hour();
        let watched: Vec<&str> = crew
            .animals
            .iter()
            .filter(|a| a.is_awake(hour) && shared.bodies.get(&a.id).is_some_and(|b| b.pos.dist(me) <= WATCH_M))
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
        state.known.push(KnownTrick { id: id.clone(), day: shared.clock.day, tick: shared.tick });
        emit(shared, EventKind::TrickLearned { trick: id });
        state.scanned = shared.journal.len();
    }
}
