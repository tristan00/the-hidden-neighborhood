
use std::fmt;

use crate::clock::ActiveHours;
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

    pub fn active_hours(self) -> ActiveHours {
        species_db().get(self.data_id()).expect("playable species in species.ron").active
    }
}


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
    Stance { Bold, Habituated, Wary, Skittish });
data_enum!(
    Reaction { Flee, Avoid, Bluff, Ignore, PlayDead, Curl, Mob });
data_enum!(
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
    pub jump_ms: f32,
    pub abilities: Vec<Ability>,
    pub shelters: Vec<Shelter>,
    pub human_stance: Stance,
    pub flight_m: f32,
    pub dogs: Reaction,
    pub cats: Reaction,
    pub tricks: Vec<String>,
    pub opinion: Opinion,
    pub regard_note: String,
}

impl SpeciesDef {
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
    pub fn load(text: &str) -> Result<SpeciesDb, SpeciesError> {
        let root = ron::parse(text).map_err(SpeciesError::Parse)?;
        let (regions, species) = root
            .read_map("Data", |r| {
                let regions = r
                    .req_list("regions")?
                    .iter()
                    .map(|x| x.read_map("Region", |rr| Ok(Region { code: rr.req_str("code")?, name: rr.req_str("name")? })))
                    .collect::<Result<Vec<_>, _>>()?;
                let species = r.req_list("species")?.iter().map(parse_species).collect::<Result<Vec<_>, _>>()?;
                Ok((regions, species))
            })
            .map_err(SpeciesError::Invalid)?;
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

fn parse_species(v: &Value) -> Result<SpeciesDef, String> {
    v.read_map("Species", |r| {
        let id = r.req_str("id")?;
        r.set_ctx(id.clone());
        let active = r.read_sub("active", |a| {
            ActiveHours::new(a.req_u8("start")? as u32, a.req_u8("end")? as u32).map_err(|e| format!("{id}: {e:?}"))
        })?;
        let senses = r.read_sub("senses", |s| {
            Ok(Senses { sight: s.req_u8("sight")?, smell: s.req_u8("smell")?, hearing: s.req_u8("hearing")?, night_vision: s.req_u8("night_vision")? })
        })?;
        let (length_cm, mass_kg) = r.read_sub("size", |s| Ok((s.req_f32("length_cm")?, s.req_f32("mass_kg")?)))?;
        let speed = r.read_sub("speed", |s| Ok(Speed { walk: s.req_f32("walk")?, run: s.req_f32("run")?, fly: s.req_f32("fly")? }))?;
        let (human_stance, flight_m) = r.read_sub("humans", |s| Ok((s.req_variant("stance", Stance::parse)?, s.req_f32("flight_m")?)))?;
        let (dogs, cats) = r.read_sub("pets", |s| Ok((s.req_variant("dogs", Reaction::parse)?, s.req_variant("cats", Reaction::parse)?)))?;
        let (opinion, regard_note) = r.read_sub("regard", |s| Ok((s.req_variant("opinion", Opinion::parse)?, s.req_str("note")?)))?;
        Ok(SpeciesDef {
            name: r.req_str("name")?,
            kind: r.req_variant("kind", Kind::parse)?,
            regions: r.req_strings("regions")?,
            active,
            diet: r.req_variants("diet", DietItem::parse)?,
            senses,
            length_cm,
            mass_kg,
            speed,
            carry_kg: r.req_f32("carry_kg")?,
            squeeze_cm: r.req_f32("squeeze_cm")?,
            jump_ms: r.req_f32("jump_ms")?,
            abilities: r.req_variants("abilities", Ability::parse)?,
            shelters: r.req_variants("shelters", Shelter::parse)?,
            human_stance,
            flight_m,
            dogs,
            cats,
            tricks: r.req_strings("tricks")?,
            opinion,
            regard_note,
            id,
        })
    })
}

#[derive(Clone, Debug)]
pub struct SpeciesState {
    pub player_species: Species,
}

impl StateHash for SpeciesState {
    fn hash_into(&self, h: &mut Hasher) {
        h.write_u8(self.player_species.code());
    }
}

pub fn species_db() -> &'static SpeciesDb {
    static DB: std::sync::OnceLock<SpeciesDb> = std::sync::OnceLock::new();
    DB.get_or_init(|| SpeciesDb::load(include_str!("../../../assets/data/species.ron")).expect("assets/data/species.ron is valid"))
}
