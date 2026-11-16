//! Loot: weight, caches, raids on unguarded caches, and splits that move trust.
//!
//! * Loot has **weight** (`Cache::kg`): what a scheme gets home is limited by what its haulers can carry
//!   (`SpeciesDef::carry_kg`), see `schemes`.
//! * A finished scheme leaves its haul in a **cache** at the escape route. A cache is *guarded* while the
//!   player is within `GUARD_M` of it; otherwise any awake crew animal nearby that eats the food and is not
//!   busy with a scheme may go for it, more readily the greedier and the less it trusts you. The raid is a
//!   real walk (an order through `calls`), so the player can come back and see it off.
//! * `Command::SplitLoot` hands a cache out among those who helped (`crew::split_loot`): a generous split
//!   builds trust, a fair one is neutral, a greedy one costs trust and cred.
//!
//! Randomness comes from this module's own `Rng`.

use crate::calls::{CallKind, CallsState, Errand};
use crate::core::hash::{Hasher, StateHash};
use crate::core::ids::EntityId;
use crate::core::rng::Rng;
use crate::core::{Event, EventKind};
use crate::crew::{self, Activity, CrewState};
use crate::map::Vec2;
use crate::schemes::{SchemeEvent, SchemesState};
use crate::species::DietItem;
use crate::world::Shared;

/// The player within this many metres is minding a cache.
pub const GUARD_M: f32 = 10.0;
/// The player must be this close to split a cache.
pub const SPLIT_REACH_M: f32 = 10.0;
/// Animals this close to an unguarded cache may notice it.
pub const RAID_NOTICE_M: f32 = 40.0;
/// How often (ticks) unguarded caches are looked at.
pub const RAID_CHECK_TICKS: u64 = 40;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SplitMode {
    /// Everyone gets their whole fair share; you keep nothing.
    Generous,
    /// Everyone gets nine tenths of their fair share; you keep the rest.
    Fair,
    /// Everyone gets two fifths of their fair share; you keep the rest.
    Greedy,
}

impl SplitMode {
    pub const ALL: [SplitMode; 3] = [SplitMode::Generous, SplitMode::Fair, SplitMode::Greedy];
    pub fn word(self) -> &'static str {
        match self {
            SplitMode::Generous => "generous",
            SplitMode::Fair => "fair",
            SplitMode::Greedy => "greedy",
        }
    }
    pub fn parse(s: &str) -> Option<SplitMode> {
        SplitMode::ALL.into_iter().find(|m| m.word() == s)
    }
    /// Fraction of its fair share each animal receives.
    pub fn fraction(self) -> f32 {
        match self {
            SplitMode::Generous => 1.0,
            SplitMode::Fair => 0.9,
            SplitMode::Greedy => 0.4,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SplitFailure {
    /// No cache within reach of the player.
    NoCache,
    /// Nobody who helped is known to the crew any more.
    NobodyToPay,
    /// The crew rejected the numbers (a bug if it ever happens).
    Rejected,
}

impl SplitFailure {
    pub fn note(self) -> &'static str {
        match self {
            SplitFailure::NoCache => "there is no cache within reach",
            SplitFailure::NobodyToPay => "nobody who helped is around to be paid",
            SplitFailure::Rejected => "the split did not add up",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Cache {
    pub id: u32,
    pub pos: Vec2,
    pub kg: f32,
    pub item: Option<DietItem>,
    /// The scheme run it came from.
    pub scheme: u32,
    /// Who helped and how much their part weighs in the split.
    pub shares: Vec<(EntityId, f32)>,
}

#[derive(Clone, Debug)]
pub struct LootState {
    pub caches: Vec<Cache>,
    /// Animals walking to raid a cache: (animal, cache id).
    pub raiders: Vec<(EntityId, u32)>,
    /// Kilograms the player has kept from splits.
    pub kept_kg: f32,
    next_id: u32,
    scanned: usize,
    rng: Rng,
}

impl Default for LootState {
    fn default() -> Self {
        LootState { caches: Vec::new(), raiders: Vec::new(), kept_kg: 0.0, next_id: 0, scanned: 0, rng: Rng::new(0x1007_0000_0000_0005) }
    }
}

impl LootState {
    pub fn new(seed: u64) -> LootState {
        LootState { rng: Rng::new(seed ^ 0x1007_0000_0000_0005), ..Default::default() }
    }

    /// Put a haul down at `pos`. Returns the cache id.
    pub fn add_cache(&mut self, pos: Vec2, kg: f32, item: Option<DietItem>, scheme: u32, shares: Vec<(EntityId, f32)>) -> u32 {
        let id = self.next_id;
        self.next_id += 1;
        self.caches.push(Cache { id, pos, kg, item, scheme, shares });
        id
    }

    pub fn cache(&self, id: u32) -> Option<&Cache> {
        self.caches.iter().find(|c| c.id == id)
    }

    /// Whether the player is minding the cache.
    pub fn guarded(&self, shared: &Shared, c: &Cache) -> bool {
        shared.bodies.get(&shared.player).is_some_and(|b| crew::dist(b.pos, c.pos) <= GUARD_M)
    }

    /// The cache nearest the player within `SPLIT_REACH_M`.
    pub fn nearest_cache(&self, shared: &Shared) -> Option<&Cache> {
        let me = shared.bodies.get(&shared.player)?.pos;
        self.caches
            .iter()
            .map(|c| (c, crew::dist(c.pos, me)))
            .filter(|(_, d)| *d <= SPLIT_REACH_M)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(c, _)| c)
    }

    /// `Command::SplitLoot`: share out the nearest cache. Failures are journaled and change nothing.
    pub fn split(&mut self, shared: &mut Shared, crew: &mut CrewState, mode: SplitMode) {
        let fail = |shared: &mut Shared, why| {
            let tick = shared.tick;
            shared.journal.push(Event { tick, kind: EventKind::Scheme(SchemeEvent::SplitFailed { why }) });
        };
        let Some(ci) = self.nearest_cache(shared).map(|c| c.id) else { return fail(shared, SplitFailure::NoCache) };
        let i = self.caches.iter().position(|c| c.id == ci).expect("found above");
        let c = self.caches[i].clone();
        let payees: Vec<(EntityId, f32)> = c.shares.iter().copied().filter(|(w, _)| crew.animal(*w).is_some_and(|a| a.met)).collect();
        if payees.is_empty() {
            return fail(shared, SplitFailure::NobodyToPay);
        }
        let total: f32 = payees.iter().map(|(_, w)| w).sum();
        let parts: Vec<(EntityId, f32, f32)> =
            payees.iter().map(|(w, weight)| (*w, *weight, c.kg * weight / total * mode.fraction())).collect();
        if crew.split_loot(shared, c.kg, &parts).is_err() {
            return fail(shared, SplitFailure::Rejected);
        }
        let paid: f32 = parts.iter().map(|p| p.2).sum();
        if c.item.is_some() {
            for (w, _, r) in &parts {
                if let Some(a) = crew.animals.iter_mut().find(|a| a.id == *w) {
                    a.hunger = (a.hunger - 0.25 * r).max(0.0);
                }
            }
        }
        let kept = (c.kg - paid).max(0.0);
        self.kept_kg += kept;
        self.caches.remove(i);
        self.raiders.retain(|(_, cid)| *cid != ci);
        let tick = shared.tick;
        shared.journal.push(Event { tick, kind: EventKind::Scheme(SchemeEvent::Split { kg: c.kg, kept, mode }) });
    }
}

impl StateHash for LootState {
    fn hash_into(&self, h: &mut Hasher) {
        h.write_u32(self.next_id);
        h.write_u64(self.scanned as u64);
        h.write_f32(self.kept_kg);
        h.write_u64(self.caches.len() as u64);
        for c in &self.caches {
            h.write_u32(c.id);
            h.write_f32(c.pos.x);
            h.write_f32(c.pos.y);
            h.write_f32(c.kg);
            h.write_u8(c.item.map_or(255, |d| d as u8));
            h.write_u32(c.scheme);
            h.write_u64(c.shares.len() as u64);
            for (w, weight) in &c.shares {
                w.hash_into(h);
                h.write_f32(*weight);
            }
        }
        h.write_u64(self.raiders.len() as u64);
        for (w, c) in &self.raiders {
            w.hash_into(h);
            h.write_u32(*c);
        }
        self.rng.hash_into(h);
    }
}

fn push(shared: &mut Shared, e: SchemeEvent) {
    let tick = shared.tick;
    shared.journal.push(Event { tick, kind: EventKind::Scheme(e) });
}

/// Called once per tick from `Sim::step`, after `schemes`.
pub fn step_loot(state: &mut LootState, shared: &mut Shared, crew: &mut CrewState, calls: &mut CallsState, schemes: &SchemesState) {
    // Raiders arriving or giving up.
    let mut arrived = Vec::new();
    let mut gave_up = Vec::new();
    for e in &shared.journal[state.scanned.min(shared.journal.len())..] {
        match &e.kind {
            EventKind::CallDone { who, kind: CallKind::Send(Errand::Scheme), .. } => arrived.push(*who),
            EventKind::CallDropped { who, kind: CallKind::Send(Errand::Scheme), .. } => gave_up.push(*who),
            _ => {}
        }
    }
    state.scanned = shared.journal.len();
    state.raiders.retain(|(w, _)| !gave_up.contains(w));
    for who in arrived {
        let Some(ri) = state.raiders.iter().position(|(w, _)| *w == who) else { continue };
        let (_, cid) = state.raiders.remove(ri);
        let Some(ci) = state.caches.iter().position(|c| c.id == cid) else {
            push(shared, SchemeEvent::RaidFoiled { who });
            continue;
        };
        if state.guarded(shared, &state.caches[ci]) {
            push(shared, SchemeEvent::RaidFoiled { who });
            continue;
        }
        let Some(a) = crew.animals.iter_mut().find(|a| a.id == who) else { continue };
        let take = a.def().carry_kg.min(state.caches[ci].kg);
        state.caches[ci].kg -= take;
        let left = state.caches[ci].kg;
        a.hunger = (a.hunger - 0.25 * take).max(0.0);
        push(shared, SchemeEvent::CacheRaided { who, kg: take, left });
        if left <= 1e-3 {
            state.caches.remove(ci);
        }
    }

    // Unguarded caches draw the neighbourhood.
    if shared.tick % RAID_CHECK_TICKS != 0 {
        return;
    }
    let hour = shared.clock.hour();
    for ci in 0..state.caches.len() {
        let c = state.caches[ci].clone();
        let Some(item) = c.item else { continue };
        if state.guarded(shared, &c) || state.raiders.iter().any(|(_, cid)| *cid == c.id) {
            continue;
        }
        for ai in 0..crew.animals.len() {
            let a = &crew.animals[ai];
            let Some(pos) = shared.bodies.get(&a.id).map(|b| b.pos) else { continue };
            let free = a.is_awake(hour)
                && !calls.has_order(a.id)
                && !schemes.is_busy(a.id)
                && !state.raiders.iter().any(|(w, _)| *w == a.id)
                && !matches!(a.activity, Activity::Fleeing | Activity::Eating | Activity::Resting)
                && a.def().diet.contains(&item);
            if !free || crew::dist(pos, c.pos) > RAID_NOTICE_M {
                continue;
            }
            let p = (0.2 + 0.6 * a.personality.greed) * (1.0 - 0.5 * a.trust);
            if state.rng.unit_f32() < p {
                let (who, place) = (a.id, c.pos);
                calls.assign(crew, shared, who, place, false);
                state.raiders.push((who, c.id));
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests;
