//! Species definitions: active hours, movement speeds. Per-species state stub.

use crate::clock::ActiveHours;
use crate::core::command::Gait;
use crate::core::hash::{Hasher, StateHash};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Species {
    Raccoon,
    Fox,
    Possum,
    Rat,
    Marten,
}

impl Species {
    pub const ALL: [Species; 5] =
        [Species::Raccoon, Species::Fox, Species::Possum, Species::Rat, Species::Marten];

    pub fn name(self) -> &'static str {
        match self {
            Species::Raccoon => "raccoon",
            Species::Fox => "fox",
            Species::Possum => "possum",
            Species::Rat => "rat",
            Species::Marten => "marten",
        }
    }

    pub fn parse(s: &str) -> Option<Species> {
        Species::ALL.into_iter().find(|sp| sp.name() == s)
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
        }
    }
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
