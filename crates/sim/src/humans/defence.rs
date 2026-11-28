
use std::collections::BTreeMap;

use super::HumansState;
use crate::core::hash::Hasher;
use crate::core::{Event, EventKind, SimError};
use crate::map::Vec2;
use crate::species::Species;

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

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Memory {
    counts: BTreeMap<(usize, Place, u8), u32>,
}

impl Memory {
    pub fn count(&self, household: usize, place: Place, species: Species) -> u32 {
        self.counts.get(&(household, place, species.code())).copied().unwrap_or(0)
    }
    pub fn total(&self, household: usize, place: Place) -> u32 {
        self.counts.range((household, place, 0)..=(household, place, u8::MAX)).map(|(_, n)| *n).sum()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Defences {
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
        let _ = hh;
        *self.memory.counts.entry((household, place, species.code())).or_insert(0) += 1;
        let total = self.memory.total(household, place);
        let steps = self.plan.households.get(household).map(|h| h.defences.clone()).unwrap_or_default();
        for s in steps.iter().filter(|s| s.place == place) {
            if total >= s.after && !self.defences.has(household, s.defence) {
                self.defences.add(household, s.defence);
                journal.push(Event { tick, kind: EventKind::DefenceAdded { household, place, defence: s.defence } });
            }
        }
        Ok(())
    }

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
