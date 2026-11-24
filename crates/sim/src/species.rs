//! Species definitions: active hours, movement speeds. Per-species state stub.

use std::fmt;

use crate::clock::ActiveHours;
use crate::core::command::Gait;
use crate::core::hash::{Hasher, StateHash};
use crate::ron::{self, RonError, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Species {
    Raccoon,
    Fox,
    Possum,
    Rat,
    Marten,
    Opossum,
    Squirrel,
    Skunk,
    Hedgehog,
    Badger,
    Ringtail,
}

impl Species {
    pub const ALL: [Species; 11] = [
        Species::Raccoon,
        Species::Fox,
        Species::Possum,
        Species::Rat,
        Species::Marten,
        Species::Opossum,
        Species::Squirrel,
        Species::Skunk,
        Species::Hedgehog,
        Species::Badger,
        Species::Ringtail,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Species::Raccoon => "raccoon",
            Species::Fox => "fox",
            Species::Possum => "possum",
            Species::Rat => "rat",
            Species::Marten => "marten",
            Species::Opossum => "opossum",
            Species::Squirrel => "squirrel",
            Species::Skunk => "skunk",
            Species::Hedgehog => "hedgehog",
            Species::Badger => "badger",
            Species::Ringtail => "ringtail",
        }
    }

    pub fn parse(s: &str) -> Option<Species> {
        Species::ALL.into_iter().find(|sp| sp.name() == s)
    }

    /// Id of this species in `assets/data/species.ron`.
    pub fn data_id(self) -> &'static str {
        match self {
            Species::Raccoon => "raccoon",
            Species::Fox => "red_fox",
            Species::Possum => "brushtail_possum",
            Species::Rat => "brown_rat",
            Species::Marten => "stone_marten",
            Species::Opossum => "virginia_opossum",
            Species::Squirrel => "grey_squirrel",
            Species::Skunk => "striped_skunk",
            Species::Hedgehog => "european_hedgehog",
            Species::Badger => "eurasian_badger",
            Species::Ringtail => "common_ringtail_possum",
        }
    }

    pub fn code(self) -> u8 {
        self as u8
    }

    /// Real activity window (game hours, wraps midnight), roughly dusk to dawn.
    pub fn active_hours(self) -> ActiveHours {
        let (s, e) = match self {
            Species::Raccoon => (19, 5),
            Species::Fox => (20, 6),
            Species::Possum => (20, 5),
            Species::Rat => (21, 6),
            Species::Marten => (21, 5),
            Species::Opossum => (20, 5),
            Species::Squirrel => (7, 18),
            Species::Skunk => (20, 5),
            Species::Hedgehog => (21, 5),
            Species::Badger => (20, 5),
            Species::Ringtail => (20, 5),
        };
        ActiveHours::new(s, e).expect("static active hours are valid")
    }

    /// Metres per second for a gait.
    pub fn speed(self, gait: Gait) -> f32 {
        let base = match gait {
            Gait::Sneak => 1.0,
            Gait::Walk => 2.5,
            Gait::Run => 5.0,
        };
        base * match self {
            Species::Raccoon => 1.0,
            Species::Fox => 1.2,
            Species::Possum => 0.8,
            Species::Rat => 0.7,
            Species::Marten => 1.1,
            Species::Opossum => 0.5,
            Species::Squirrel => 1.1,
            Species::Skunk => 0.7,
            Species::Hedgehog => 0.5,
            Species::Badger => 1.0,
            Species::Ringtail => 0.8,
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Species data: loaded from `assets/data/species.ron` text and validated.
// ---------------------------------------------------------------------------------------------

macro_rules! data_enum {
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

data_enum!(
    /// Mammals are playable; birds are crew-only.
    Kind { Mammal, Bird });
data_enum!(DietItem {
    Scraps, Fruit, Seeds, Grain, Vegetation, Invertebrates, SmallVertebrates, Eggs, Fish, Carrion, PetFood
});
data_enum!(Ability { Climb, Dig, Squeeze, Swim, OpenLids, Fly });
data_enum!(Shelter {
    Burrow, HollowTree, Drey, Treetop, Hedge, Compost, Drain, Culvert, UnderDeck, UnderShed, Attic, RoofVoid,
    Chimney, Garage, Vehicle, WallCavity, BuildingLedge, Rooftop, Bridge
});
data_enum!(
    /// How the species behaves when a human is near.
    Stance { Bold, Habituated, Wary, Skittish });
data_enum!(
    /// How the species reacts to a dog or cat.
    Reaction { Flee, Avoid, Bluff, Ignore, PlayDead, Curl, Mob });
data_enum!(
    /// How people regard the species.
    Opinion { Beloved, Tolerated, Mixed, Nuisance, Pest });

#[derive(Clone, Debug, PartialEq)]
pub struct Region {
    pub code: String,
    pub name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Senses {
    pub sight: u8,
    pub smell: u8,
    pub hearing: u8,
    pub night_vision: u8,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Speed {
    pub walk: f32,
    pub run: f32,
    pub fly: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SpeciesDef {
    pub id: String,
    pub name: String,
    pub kind: Kind,
    pub regions: Vec<String>,
    pub active: ActiveHours,
    pub diet: Vec<DietItem>,
    pub senses: Senses,
    pub length_cm: f32,
    pub mass_kg: f32,
    pub speed: Speed,
    pub carry_kg: f32,
    pub squeeze_cm: f32,
    /// Take-off speed of an adult in good condition, m/s (see docs/sandbox/traversal.md).
    pub jump_ms: f32,
    pub abilities: Vec<Ability>,
    pub shelters: Vec<Shelter>,
    pub human_stance: Stance,
    /// Distance at which it bolts or hides from a person.
    pub flight_m: f32,
    pub dogs: Reaction,
    pub cats: Reaction,
    pub tricks: Vec<String>,
    pub opinion: Opinion,
    pub regard_note: String,
}

impl SpeciesDef {
    /// Only ground mammals can be played; birds are crew-only.
    pub fn is_playable(&self) -> bool {
        self.kind == Kind::Mammal
    }
    pub fn has_ability(&self, a: Ability) -> bool {
        self.abilities.contains(&a)
    }
    pub fn lives_in(&self, region: &str) -> bool {
        self.regions.iter().any(|r| r == region)
    }
}

/// Result of an eligibility query, in file order.
#[derive(Clone, Debug, PartialEq)]
pub struct Eligible<'a> {
    pub playable: Vec<&'a SpeciesDef>,
    pub crew: Vec<&'a SpeciesDef>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SpeciesError {
    Parse(RonError),
    Invalid(String),
    UnknownRegion(String),
}

impl fmt::Display for SpeciesError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SpeciesError::Parse(e) => write!(f, "species data parse error: {e}"),
            SpeciesError::Invalid(m) => write!(f, "invalid species data: {m}"),
            SpeciesError::UnknownRegion(r) => write!(f, "unknown region code '{r}'"),
        }
    }
}

impl std::error::Error for SpeciesError {}

fn bad<T>(msg: String) -> Result<T, SpeciesError> {
    Err(SpeciesError::Invalid(msg))
}

#[derive(Clone, Debug, PartialEq)]
pub struct SpeciesDb {
    pub regions: Vec<Region>,
    pub species: Vec<SpeciesDef>,
}

impl SpeciesDb {
    /// Parse and validate `species.ron` text. Every error names the offending species and field.
    pub fn load(text: &str) -> Result<SpeciesDb, SpeciesError> {
        let root = ron::parse(text).map_err(SpeciesError::Parse)?;
        check_fields(&root, "Data", &["regions", "species"])?;
        let mut regions = Vec::new();
        for r in list(&root, "Data", "regions")? {
            check_fields(r, "Region", &["code", "name"])?;
            regions.push(Region { code: string(r, "Region", "code")?, name: string(r, "Region", "name")? });
        }
        let mut species = Vec::new();
        for s in list(&root, "Data", "species")? {
            species.push(parse_species(s)?);
        }
        let db = SpeciesDb { regions, species };
        db.validate()?;
        Ok(db)
    }

    pub fn get(&self, id: &str) -> Option<&SpeciesDef> {
        self.species.iter().find(|s| s.id == id)
    }

    pub fn has_region(&self, code: &str) -> bool {
        self.regions.iter().any(|r| r.code == code)
    }

    /// Playable mammals and crew-only birds living in `region`, in data-file order.
    pub fn eligible(&self, region: &str) -> Result<Eligible<'_>, SpeciesError> {
        if !self.has_region(region) {
            return Err(SpeciesError::UnknownRegion(region.to_string()));
        }
        let mut out = Eligible { playable: Vec::new(), crew: Vec::new() };
        for s in self.species.iter().filter(|s| s.lives_in(region)) {
            if s.is_playable() {
                out.playable.push(s);
            } else {
                out.crew.push(s);
            }
        }
        Ok(out)
    }

    fn validate(&self) -> Result<(), SpeciesError> {
        for (i, r) in self.regions.iter().enumerate() {
            if !is_snake(&r.code) || r.name.trim().is_empty() {
                return bad(format!("region '{}' needs a snake_case code and a name", r.code));
            }
            if self.regions[..i].iter().any(|o| o.code == r.code) {
                return bad(format!("duplicate region code '{}'", r.code));
            }
        }
        for (i, s) in self.species.iter().enumerate() {
            let id = &s.id;
            if !is_snake(id) || s.name.trim().is_empty() {
                return bad(format!("species '{id}' needs a snake_case id and a name"));
            }
            if self.species[..i].iter().any(|o| o.id == s.id) {
                return bad(format!("duplicate species id '{id}'"));
            }
            if s.regions.is_empty() {
                return bad(format!("{id}: no regions"));
            }
            for (j, r) in s.regions.iter().enumerate() {
                if !self.has_region(r) {
                    return bad(format!("{id}: unknown region '{r}'"));
                }
                if s.regions[..j].contains(r) {
                    return bad(format!("{id}: region '{r}' listed twice"));
                }
            }
            let se = s.senses;
            if [se.sight, se.smell, se.hearing, se.night_vision].iter().any(|&v| v > 5) {
                return bad(format!("{id}: senses must be 0..=5"));
            }
            if !(s.length_cm > 0.0 && s.mass_kg > 0.0) {
                return bad(format!("{id}: size must be positive"));
            }
            let sp = s.speed;
            if !(sp.walk > 0.0 && sp.run >= sp.walk && sp.fly >= 0.0) {
                return bad(format!("{id}: need 0 < walk <= run and fly >= 0"));
            }
            if !(s.carry_kg >= 0.0 && s.carry_kg <= s.mass_kg * 0.5) {
                return bad(format!("{id}: carry_kg must be between 0 and half its body mass"));
            }
            if !(s.squeeze_cm > 0.0 && s.squeeze_cm <= s.length_cm) {
                return bad(format!("{id}: squeeze_cm must be positive and no larger than the body"));
            }
            if !(s.flight_m >= 0.0) {
                return bad(format!("{id}: flight_m must be >= 0"));
            }
            if !(s.jump_ms > 0.5 && s.jump_ms < 6.0) {
                return bad(format!("{id}: jump_ms must be between 0.5 and 6"));
            }
            if s.diet.is_empty() {
                return bad(format!("{id}: no diet"));
            }
            if s.shelters.is_empty() {
                return bad(format!("{id}: no shelter types"));
            }
            if s.tricks.is_empty() {
                return bad(format!("{id}: no tricks"));
            }
            for (j, t) in s.tricks.iter().enumerate() {
                if !is_snake(t) {
                    return bad(format!("{id}: trick '{t}' is not snake_case"));
                }
                if s.tricks[..j].contains(t) {
                    return bad(format!("{id}: trick '{t}' listed twice"));
                }
            }
            if s.regard_note.trim().is_empty() {
                return bad(format!("{id}: empty regard note"));
            }
            let flies = s.has_ability(Ability::Fly);
            match s.kind {
                Kind::Bird if !flies || sp.fly <= 0.0 => {
                    return bad(format!("{id}: a bird needs the Fly ability and a fly speed"))
                }
                Kind::Mammal if flies || sp.fly != 0.0 => {
                    return bad(format!("{id}: a ground mammal cannot fly"))
                }
                _ => {}
            }
            if s.has_ability(Ability::Squeeze) && s.squeeze_cm > 15.0 {
                return bad(format!("{id}: Squeeze ability needs squeeze_cm <= 15"));
            }
            for (j, a) in s.abilities.iter().enumerate() {
                if s.abilities[..j].contains(a) {
                    return bad(format!("{id}: ability {a:?} listed twice"));
                }
            }
        }
        for r in &self.regions {
            let e = self.eligible(&r.code)?;
            if e.playable.len() < 2 {
                return bad(format!("region '{}' has {} playable species, needs at least 2", r.code, e.playable.len()));
            }
        }
        Ok(())
    }
}

fn is_snake(s: &str) -> bool {
    !s.is_empty()
        && s.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
        && !s.starts_with('_')
        && !s.ends_with('_')
}

fn check_fields(v: &Value, ctx: &str, allowed: &[&str]) -> Result<(), SpeciesError> {
    let Some(fields) = v.fields() else { return bad(format!("{ctx}: expected a struct")) };
    for (k, _) in fields {
        if !allowed.contains(&k.as_str()) {
            return bad(format!("{ctx}: unknown field '{k}'"));
        }
    }
    for a in allowed {
        if v.field(a).is_none() {
            return bad(format!("{ctx}: missing field '{a}'"));
        }
    }
    Ok(())
}

fn field<'a>(v: &'a Value, ctx: &str, name: &str) -> Result<&'a Value, SpeciesError> {
    v.field(name).ok_or_else(|| SpeciesError::Invalid(format!("{ctx}: missing field '{name}'")))
}

fn string(v: &Value, ctx: &str, name: &str) -> Result<String, SpeciesError> {
    match field(v, ctx, name)?.as_str() {
        Some(s) => Ok(s.to_string()),
        None => bad(format!("{ctx}.{name}: expected a string")),
    }
}

fn num(v: &Value, ctx: &str, name: &str) -> Result<f64, SpeciesError> {
    match field(v, ctx, name)?.as_f64() {
        Some(n) => Ok(n),
        None => bad(format!("{ctx}.{name}: expected a number")),
    }
}

fn small(v: &Value, ctx: &str, name: &str) -> Result<u8, SpeciesError> {
    let n = num(v, ctx, name)?;
    if n.fract() != 0.0 || !(0.0..=255.0).contains(&n) {
        return bad(format!("{ctx}.{name}: expected a small whole number, got {n}"));
    }
    Ok(n as u8)
}

fn list<'a>(v: &'a Value, ctx: &str, name: &str) -> Result<&'a [Value], SpeciesError> {
    match field(v, ctx, name)?.as_list() {
        Some(l) => Ok(l),
        None => bad(format!("{ctx}.{name}: expected a list")),
    }
}

fn variant<T: Copy>(v: &Value, ctx: &str, name: &str, parse: fn(&str) -> Option<T>) -> Result<T, SpeciesError> {
    ident_to(field(v, ctx, name)?, &format!("{ctx}.{name}"), parse)
}

fn ident_to<T: Copy>(v: &Value, ctx: &str, parse: fn(&str) -> Option<T>) -> Result<T, SpeciesError> {
    match v.as_ident() {
        Some(i) => parse(i).ok_or_else(|| SpeciesError::Invalid(format!("{ctx}: unknown variant '{i}'"))),
        None => bad(format!("{ctx}: expected an identifier")),
    }
}

fn variants<T: Copy>(v: &Value, ctx: &str, name: &str, parse: fn(&str) -> Option<T>) -> Result<Vec<T>, SpeciesError> {
    list(v, ctx, name)?.iter().map(|x| ident_to(x, &format!("{ctx}.{name}"), parse)).collect()
}

fn strings(v: &Value, ctx: &str, name: &str) -> Result<Vec<String>, SpeciesError> {
    list(v, ctx, name)?
        .iter()
        .map(|x| match x.as_str() {
            Some(s) => Ok(s.to_string()),
            None => bad(format!("{ctx}.{name}: expected strings")),
        })
        .collect()
}

fn parse_species(v: &Value) -> Result<SpeciesDef, SpeciesError> {
    check_fields(
        v,
        "Species",
        &[
            "id", "name", "kind", "regions", "active", "diet", "senses", "size", "speed", "carry_kg",
            "squeeze_cm", "jump_ms", "abilities", "shelters", "humans", "pets", "tricks", "regard",
        ],
    )?;
    let id = string(v, "Species", "id")?;
    let c = id.as_str();
    let sub = |name: &str, allowed: &[&str]| -> Result<(), SpeciesError> {
        check_fields(field(v, c, name)?, &format!("{c}.{name}"), allowed)
    };
    sub("active", &["start", "end"])?;
    sub("senses", &["sight", "smell", "hearing", "night_vision"])?;
    sub("size", &["length_cm", "mass_kg"])?;
    sub("speed", &["walk", "run", "fly"])?;
    sub("humans", &["stance", "flight_m"])?;
    sub("pets", &["dogs", "cats"])?;
    sub("regard", &["opinion", "note"])?;
    let (active, senses, size, speed, humans, pets, regard) = (
        field(v, c, "active")?,
        field(v, c, "senses")?,
        field(v, c, "size")?,
        field(v, c, "speed")?,
        field(v, c, "humans")?,
        field(v, c, "pets")?,
        field(v, c, "regard")?,
    );
    let hours = |n: &str| -> Result<u32, SpeciesError> { Ok(small(active, &format!("{c}.active"), n)? as u32) };
    let active = ActiveHours::new(hours("start")?, hours("end")?)
        .map_err(|e| SpeciesError::Invalid(format!("{c}: {e:?}")))?;
    let sc = format!("{c}.senses");
    let zc = format!("{c}.size");
    let pc = format!("{c}.speed");
    let hc = format!("{c}.humans");
    let ec = format!("{c}.pets");
    let rc = format!("{c}.regard");
    Ok(SpeciesDef {
        name: string(v, c, "name")?,
        kind: variant(v, c, "kind", Kind::parse)?,
        regions: strings(v, c, "regions")?,
        active,
        diet: variants(v, c, "diet", DietItem::parse)?,
        senses: Senses {
            sight: small(senses, &sc, "sight")?,
            smell: small(senses, &sc, "smell")?,
            hearing: small(senses, &sc, "hearing")?,
            night_vision: small(senses, &sc, "night_vision")?,
        },
        length_cm: num(size, &zc, "length_cm")? as f32,
        mass_kg: num(size, &zc, "mass_kg")? as f32,
        speed: Speed {
            walk: num(speed, &pc, "walk")? as f32,
            run: num(speed, &pc, "run")? as f32,
            fly: num(speed, &pc, "fly")? as f32,
        },
        carry_kg: num(v, c, "carry_kg")? as f32,
        squeeze_cm: num(v, c, "squeeze_cm")? as f32,
        jump_ms: num(v, c, "jump_ms")? as f32,
        abilities: variants(v, c, "abilities", Ability::parse)?,
        shelters: variants(v, c, "shelters", Shelter::parse)?,
        human_stance: variant(humans, &hc, "stance", Stance::parse)?,
        flight_m: num(humans, &hc, "flight_m")? as f32,
        dogs: variant(pets, &ec, "dogs", Reaction::parse)?,
        cats: variant(pets, &ec, "cats", Reaction::parse)?,
        tricks: strings(v, c, "tricks")?,
        opinion: variant(regard, &rc, "opinion", Opinion::parse)?,
        regard_note: string(regard, &rc, "note")?,
        id,
    })
}

/// Per-module state for `species`. Stub: records which species the player is.
#[derive(Clone, Debug)]
pub struct SpeciesState {
    pub player_species: Species,
}

impl StateHash for SpeciesState {
    fn hash_into(&self, h: &mut Hasher) {
        h.write_u8(self.player_species.code());
    }
}
