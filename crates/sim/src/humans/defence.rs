//! Memory of incidents per household, place and species, and the escalating defences built in
//! response.
//!
//! Every place has a fixed ladder of defences. A household climbs that ladder as incidents at the
//! place pile up (counted over all species; the per-species counts are kept as memory too). How
//! many incidents it takes per step is the household's `resolve`: 1 for a territorial household, 2 for a
//! patient one (from its people's tendencies, `Household::resolve`). Nothing here uses randomness.

use std::collections::BTreeMap;

use super::HumansState;
use crate::core::hash::Hasher;
use crate::core::{Event, EventKind, SimError};
use crate::map::Vec2;
use crate::species::Species;

/// Where an incident happened.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Place {
    Bin,
    Garden,
    PetDoor,
    Den,
}

impl Place {
    pub fn label(self) -> &'static str {
        match self {
            Place::Bin => "bin",
            Place::Garden => "garden",
            Place::PetDoor => "pet door",
            Place::Den => "den",
        }
    }
    /// Defences in the order they are built.
    pub fn ladder(self) -> &'static [Defence] {
        match self {
            Place::Bin => &[Defence::BinBungee, Defence::BinBrick],
            Place::Garden => &[Defence::MotionLight, Defence::FenceMesh, Defence::Trap],
            Place::PetDoor => &[Defence::PetDoorClosed],
            Place::Den => &[Defence::PestControl, Defence::DenCleared],
        }
    }
    fn code(self) -> u8 {
        self as u8
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Defence {
    BinBungee,
    BinBrick,
    MotionLight,
    FenceMesh,
    PetDoorClosed,
    Trap,
    PestControl,
    DenCleared,
}

impl Defence {
    pub fn label(self) -> &'static str {
        match self {
            Defence::BinBungee => "a bungee cord on the bin",
            Defence::BinBrick => "a brick on the bin lid",
            Defence::MotionLight => "a motion-sensor light",
            Defence::FenceMesh => "mesh along the fence",
            Defence::PetDoorClosed => "the pet door locked shut",
            Defence::Trap => "a trap",
            Defence::PestControl => "pest control",
            Defence::DenCleared => "the den cleared out",
        }
    }
    fn code(self) -> u8 {
        self as u8
    }
}

/// Incidents the households remember at a place, per species.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Memory {
    counts: BTreeMap<(usize, Place, u8), u32>,
}

impl Memory {
    pub fn count(&self, household: usize, place: Place, species: Species) -> u32 {
        self.counts.get(&(household, place, species.code())).copied().unwrap_or(0)
    }
    /// Incidents at a place from any species.
    pub fn total(&self, household: usize, place: Place) -> u32 {
        self.counts.range((household, place, 0)..=(household, place, u8::MAX)).map(|(_, n)| *n).sum()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Defences {
    /// Built defences as (household, defence); kept sorted and unique.
    built: Vec<(usize, Defence)>,
}

impl Defences {
    pub fn has(&self, household: usize, d: Defence) -> bool {
        self.built.binary_search(&(household, d)).is_ok()
    }
    pub fn of(&self, household: usize) -> impl Iterator<Item = Defence> + '_ {
        self.built.iter().filter(move |(h, _)| *h == household).map(|(_, d)| *d)
    }
    pub fn len(&self) -> usize {
        self.built.len()
    }
    pub fn is_empty(&self) -> bool {
        self.built.is_empty()
    }
    fn add(&mut self, household: usize, d: Defence) {
        if let Err(i) = self.built.binary_search(&(household, d)) {
            self.built.insert(i, (household, d));
        }
    }
}

/// Incidents needed per ladder step for the household in building `building`: 1 (jumpy) or 2
/// (patient). A pure function of the home, so a person never changes their mind.
pub fn resolve_for(building: usize) -> u32 {
    1 + (building as u32 % 2)
}

/// Total incidents at which ladder step `step` (0-based) is built.
pub fn threshold(resolve: u32, step: usize) -> u32 {
    1 + step as u32 * resolve
}

/// A bin counts as raided when the incident is within this distance of it.
pub const BIN_RAID_RADIUS: f32 = 2.5;

pub(super) fn hash_into(st: &HumansState, h: &mut Hasher) {
    h.write_u64(st.memory.counts.len() as u64);
    for ((hi, place, sp), n) in &st.memory.counts {
        h.write_u64(*hi as u64);
        h.write_u8(place.code());
        h.write_u8(*sp);
        h.write_u32(*n);
    }
    h.write_u64(st.defences.built.len() as u64);
    for (hi, d) in &st.defences.built {
        h.write_u64(*hi as u64);
        h.write_u8(d.code());
    }
}

impl HumansState {
    /// Record an incident at `place` of household `household` by `species`, and build the next
    /// defence(s) on that place's ladder if the household's resolve says it is time. Each newly
    /// built defence is reported as an `EventKind::DefenceAdded` on `journal`.
    pub fn report_incident(
        &mut self,
        journal: &mut Vec<Event>,
        tick: u64,
        household: usize,
        place: Place,
        species: Species,
    ) -> Result<(), SimError> {
        let hh = self
            .households
            .get(household)
            .ok_or_else(|| SimError::InvalidCommand(format!("no household {household}")))?;
        if place == Place::Bin && hh.bin_home.is_none() {
            return Err(SimError::InvalidCommand(format!("household {household} has no bin")));
        }
        let resolve = hh.resolve;
        *self.memory.counts.entry((household, place, species.code())).or_insert(0) += 1;
        let total = self.memory.total(household, place);
        for (step, d) in place.ladder().iter().enumerate() {
            if total >= threshold(resolve, step) && !self.defences.has(household, *d) {
                self.defences.add(household, *d);
                journal.push(Event { tick, kind: EventKind::DefenceAdded { household, place, defence: *d } });
            }
        }
        Ok(())
    }

    /// A bin was raided at `pos`: finds the household whose bin is within `BIN_RAID_RADIUS` (the
    /// nearest wins) and records the incident. Errors if no bin is near `pos`.
    pub fn report_bin_raid(
        &mut self,
        journal: &mut Vec<Event>,
        tick: u64,
        pos: Vec2,
        species: Species,
    ) -> Result<usize, SimError> {
        if !(pos.x.is_finite() && pos.y.is_finite()) {
            return Err(SimError::InvalidCommand(format!("bad raid position {pos:?}")));
        }
        let hi = self
            .households
            .iter()
            .enumerate()
            .filter_map(|(i, h)| h.bin_pos().map(|b| (i, super::dist(b, pos))))
            .filter(|(_, d)| *d <= BIN_RAID_RADIUS)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
            .ok_or_else(|| SimError::InvalidCommand(format!("no bin near {pos:?}")))?;
        self.report_incident(journal, tick, hi, Place::Bin, species)?;
        Ok(hi)
    }
}
