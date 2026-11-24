//! Dens, shelter types, den improvement and spreading territory. See `docs/tasks/dens.md`.
//!
//! * **Sites** come from map features matched to shelter types (`site_at`): sheds, garages, house decks /
//!   attics / roof voids, drains, hollow trees, hedges, burrows at park edges. A species only ever gets the
//!   shelter types listed for it in `species.ron` (`site_at`, `DensState::claim`).
//! * **Claiming:** standing still at a usable site for `CLAIM_TICKS`, or sleeping there, claims it as a den.
//!   Each night rested in a den improves it in a fixed order (bedding, hidden entrance, second exit, food
//!   stash); improvements raise rest quality and cut the evidence humans find.
//! * **Discovery:** a household near the den gathers evidence from noise (a person outside within
//!   `NOISE_RANGE` while the den is occupied), droppings (per night) and smell (per settled crew animal).
//!   At `DISCOVER_AT` the den is *discovered* (an incident at `Place::Den` is reported to the household, which
//!   escalates its defences) and after a grace period of days the humans clear it (blocked, one-way door or
//!   pest control, by shelter type). A cleared site can never be claimed again and the player must move.
//! * **Territory:** every held den claims a patch of map cells that grows with settled crew, improvements and
//!   time (`Den::reach`); `DensState::territory` lists the cells for the overhead map.
//!
//! Everything is integer or fixed-order and uses no randomness, so den state is deterministic and hashed.

use std::collections::BTreeMap;

use crate::core::hash::{Hasher, StateHash};
use crate::core::{Event, EventKind, SimError};
use crate::humans::defence::Place;
use crate::humans::{HumansState, Presence};
use crate::map::{AreaKind, BuildingKind, MapData, PropKind, Vec2};
use crate::species::Shelter;
use crate::survival::Rules;
use crate::world::Shared;

/// Ticks standing still at a usable site before the animal claims it (5 s).
pub const CLAIM_TICKS: u32 = 100;
/// Ticks of resting at a den that count as a night's use when the animal does not sleep through the day.
pub const REST_NIGHT_TICKS: u32 = 1200;
/// A person this close (m) to an occupied den may hear it.
pub const NOISE_RANGE: f32 = 10.0;
/// Households this close (m) to a den may find it.
pub const HOUSEHOLD_REACH: f32 = 25.0;
/// Evidence at which humans discover a den.
pub const DISCOVER_AT: u32 = 30;
pub const DROPPINGS_PER_NIGHT: u32 = 8;
pub const DROPPINGS_HIDDEN: u32 = 3;
pub const SMELL_PER_CREW_NIGHT: u32 = 2;
/// Evidence fades by this much on a day the den is not used.
pub const DECAY_PER_IDLE_DAY: u32 = 2;
/// Days between discovery and clearing (one more with a second exit).
pub const CLEAR_DELAY_DAYS: u32 = 1;
/// Crew animals that can settle in one den.
pub const CREW_CAP: u32 = 4;
/// Crew settle in a den this near (m) to where they stand.
pub const SETTLE_RANGE: f32 = 30.0;
/// Territory grid cell, metres.
pub const CELL_M: f32 = 16.0;
/// Territory spreads one cell every this many days of ownership, up to `MAX_SPREAD`.
pub const SPREAD_DAYS: u32 = 3;
pub const MAX_SPREAD: u32 = 3;

/// A map feature that can hold a den: (kind, index into the matching map list).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct SiteKey {
    pub kind: SiteKind,
    pub index: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum SiteKind {
    Building,
    Prop,
    Area,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Site {
    pub key: SiteKey,
    pub shelter: Shelter,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Improvement {
    Bedding,
    HiddenEntrance,
    SecondExit,
    FoodStash,
}

impl Improvement {
    pub const ALL: [Improvement; 4] =
        [Improvement::Bedding, Improvement::HiddenEntrance, Improvement::SecondExit, Improvement::FoodStash];
    pub fn label(self) -> &'static str {
        match self {
            Improvement::Bedding => "bedding",
            Improvement::HiddenEntrance => "a hidden entrance",
            Improvement::SecondExit => "a second exit",
            Improvement::FoodStash => "a food stash",
        }
    }
    fn bit(self) -> u8 {
        1 << (self as u8)
    }
    /// Nights of use at which it is finished.
    fn nights_needed(self) -> u32 {
        match self {
            Improvement::Bedding => 1,
            Improvement::HiddenEntrance => 2,
            Improvement::SecondExit => 4,
            Improvement::FoodStash => 6,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DenState {
    Owned,
    /// Humans know about it and are about to act.
    Discovered,
    /// Lost to the humans; the site can never be claimed again.
    Cleared,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClearMethod {
    Blocked,
    OneWayDoor,
    PestControl,
}

impl ClearMethod {
    pub fn label(self) -> &'static str {
        match self {
            ClearMethod::Blocked => "blocked up",
            ClearMethod::OneWayDoor => "fitted with a one-way door",
            ClearMethod::PestControl => "cleared by pest control",
        }
    }
    /// How people deal with a den of this shelter type.
    pub fn for_shelter(s: Shelter) -> ClearMethod {
        match s {
            Shelter::Burrow
            | Shelter::Hedge
            | Shelter::Compost
            | Shelter::Drain
            | Shelter::Culvert
            | Shelter::UnderDeck
            | Shelter::UnderShed => ClearMethod::Blocked,
            Shelter::Attic
            | Shelter::RoofVoid
            | Shelter::Chimney
            | Shelter::WallCavity
            | Shelter::Garage
            | Shelter::Vehicle
            | Shelter::BuildingLedge
            | Shelter::Rooftop
            | Shelter::Bridge => ClearMethod::OneWayDoor,
            Shelter::HollowTree | Shelter::Drey | Shelter::Treetop => ClearMethod::PestControl,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Den {
    pub id: u32,
    pub site: SiteKey,
    pub shelter: Shelter,
    pub pos: Vec2,
    /// The household that can find it, if one lives near.
    pub household: Option<usize>,
    pub state: DenState,
    pub claimed_day: u32,
    /// Nights rested here.
    pub nights: u32,
    /// Bit set of `Improvement`s.
    pub improvements: u8,
    /// What humans have noticed so far.
    pub evidence: u32,
    /// Crew animals settled here.
    pub crew: u32,
    /// Ticks rested here since the last day change.
    pub rest_ticks: u32,
    pub discovered_day: u32,
    pub cleared: Option<ClearMethod>,
    /// Territory spread in cells (grows with time held).
    pub reach: u32,
    /// Whether the player slept here since the last day change.
    pub used_today: bool,
}

impl Den {
    pub fn has(&self, i: Improvement) -> bool {
        self.improvements & i.bit() != 0
    }
    pub fn improvement_count(&self) -> u32 {
        self.improvements.count_ones()
    }
    /// Whether the animal can rest here.
    pub fn is_usable(&self) -> bool {
        self.state != DenState::Cleared
    }
    /// Multiplier on rest recovery and healing: bare 1.0, bedding +20%, food stash +10%, second exit +10%.
    pub fn rest_quality(&self) -> f32 {
        1.0 + if self.has(Improvement::Bedding) { 0.2 } else { 0.0 }
            + if self.has(Improvement::FoodStash) { 0.1 } else { 0.0 }
            + if self.has(Improvement::SecondExit) { 0.1 } else { 0.0 }
    }
    /// 0..=1000: how safe it feels (hidden entrance and second exit help, evidence hurts).
    pub fn safety_permille(&self) -> u32 {
        if !self.is_usable() {
            return 0;
        }
        let base: u32 = 400
            + if self.has(Improvement::HiddenEntrance) { 250 } else { 0 }
            + if self.has(Improvement::SecondExit) { 200 } else { 0 }
            + if self.has(Improvement::Bedding) { 50 } else { 0 };
        base.saturating_sub(self.evidence.min(DISCOVER_AT) * 400 / DISCOVER_AT)
    }
    /// Territory radius in cells (None once lost).
    pub fn territory_radius(&self) -> Option<u32> {
        (self.state != DenState::Cleared).then(|| 1 + self.crew + self.improvement_count() / 2 + self.reach)
    }
}

/// One cell of claimed territory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TerritoryCell {
    pub cx: i32,
    pub cy: i32,
    /// 1..=255, strongest at a den.
    pub strength: u8,
}

/// What happened to dens, journaled as `EventKind::Den`.
#[derive(Clone, Debug, PartialEq)]
pub enum DenEvent {
    Claimed { den: u32, shelter: Shelter },
    Improved { den: u32, improvement: Improvement },
    CrewSettled { den: u32, crew: u32 },
    /// Humans found the den.
    Discovered { den: u32, household: usize },
    /// Humans cleared it; the animal must find somewhere else.
    Cleared { den: u32, method: ClearMethod },
    /// Territory spread by a cell.
    TerritoryGrew { den: u32, reach: u32 },
}

#[derive(Clone, Debug, Default)]
pub struct DensState {
    pub dens: Vec<Den>,
    next_id: u32,
    /// Where the player stood last tick (to tell still from moving).
    prev_pos: Option<Vec2>,
    /// Ticks stood still at an unclaimed site.
    claim_progress: Option<(SiteKey, u32)>,
    last_day: Option<u32>,
}

// ---------------------------------------------------------------------------------------------
// Sites
// ---------------------------------------------------------------------------------------------

fn dist(a: Vec2, b: Vec2) -> f32 {
    ((a.x - b.x).powi(2) + (a.y - b.y).powi(2)).sqrt()
}

fn seg_dist(p: Vec2, a: Vec2, b: Vec2) -> f32 {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let len2 = dx * dx + dy * dy;
    let t = if len2 <= f32::EPSILON { 0.0 } else { (((p.x - a.x) * dx + (p.y - a.y) * dy) / len2).clamp(0.0, 1.0) };
    dist(p, Vec2::new(a.x + dx * t, a.y + dy * t))
}

fn edge_distance(p: Vec2, poly: &[Vec2]) -> f32 {
    (0..poly.len()).map(|i| seg_dist(p, poly[i], poly[(i + 1) % poly.len()])).fold(f32::MAX, f32::min)
}

/// Shelter types a building can offer, best first.
pub fn candidates_building(kind: BuildingKind) -> &'static [Shelter] {
    match kind {
        BuildingKind::Shed => &[Shelter::UnderShed],
        BuildingKind::Garage => &[Shelter::Garage, Shelter::Vehicle],
        BuildingKind::House => &[Shelter::UnderDeck, Shelter::Attic, Shelter::RoofVoid, Shelter::Chimney],
        _ => &[],
    }
}
/// Shelter types a prop can offer, best first.
pub fn candidates_prop(kind: PropKind) -> &'static [Shelter] {
    match kind {
        PropKind::Drain => &[Shelter::Drain, Shelter::Culvert],
        PropKind::Tree => &[Shelter::HollowTree, Shelter::Drey, Shelter::Treetop],
        _ => &[],
    }
}
/// Shelter types an area can offer, best first.
pub fn candidates_area(kind: AreaKind) -> &'static [Shelter] {
    match kind {
        AreaKind::Yard => &[Shelter::Hedge, Shelter::Compost],
        AreaKind::Park | AreaKind::Field | AreaKind::Wood => &[Shelter::Burrow, Shelter::Hedge],
        AreaKind::Paved => &[],
        AreaKind::Water => &[],
    }
}

/// The site at `pos` whose shelter type the player's species really uses (`rules.shelters`), if any.
/// Only the species' own shelter types are ever returned.
pub fn site_at(map: &MapData, pos: Vec2, rules: &Rules) -> Option<Site> {
    let reach = rules.tuning.capture.den_reach_m;
    let pick = |c: &[Shelter]| c.iter().copied().find(|s| rules.shelters.contains(s));
    for (i, b) in map.buildings.iter().enumerate() {
        if let Some(s) = pick(candidates_building(b.kind)) {
            if edge_distance(pos, &b.footprint) <= reach {
                return Some(Site { key: SiteKey { kind: SiteKind::Building, index: i as u32 }, shelter: s });
            }
        }
    }
    for (i, p) in map.props.iter().enumerate() {
        if let Some(s) = pick(candidates_prop(p.kind)) {
            if dist(p.pos, pos) <= reach + 0.5 {
                return Some(Site { key: SiteKey { kind: SiteKind::Prop, index: i as u32 }, shelter: s });
            }
        }
    }
    for (i, a) in map.areas.iter().enumerate() {
        if let Some(s) = pick(candidates_area(a.kind)) {
            if edge_distance(pos, &a.polygon) <= reach {
                return Some(Site { key: SiteKey { kind: SiteKind::Area, index: i as u32 }, shelter: s });
            }
        }
    }
    None
}

/// Like `site_at`, but a site the humans have cleared is no longer a den.
pub fn usable_site_at(state: &DensState, map: &MapData, pos: Vec2, rules: &Rules) -> Option<Site> {
    let s = site_at(map, pos, rules)?;
    match state.den_at_site(s.key) {
        Some(d) if !d.is_usable() => None,
        _ => Some(s),
    }
}

// ---------------------------------------------------------------------------------------------
// State
// ---------------------------------------------------------------------------------------------

impl DensState {
    pub fn den_at_site(&self, key: SiteKey) -> Option<&Den> {
        self.dens.iter().find(|d| d.site == key)
    }
    pub fn den(&self, id: u32) -> Option<&Den> {
        self.dens.iter().find(|d| d.id == id)
    }
    /// Dens the animal still holds (owned or discovered).
    pub fn active(&self) -> impl Iterator<Item = &Den> {
        self.dens.iter().filter(|d| d.is_usable())
    }

    /// Rest quality of the den at `site` (1.0 for a spot not claimed yet).
    pub fn rest_quality_at(&self, site: SiteKey) -> f32 {
        self.den_at_site(site).filter(|d| d.is_usable()).map_or(1.0, Den::rest_quality)
    }

    /// Claim the den at `site` for the player's species. Errors if the shelter type is not one the species
    /// uses, the feature does not offer that shelter, or the site is already claimed or lost.
    #[allow(clippy::too_many_arguments)]
    pub fn claim(
        &mut self,
        journal: &mut Vec<Event>,
        tick: u64,
        day: u32,
        map: &MapData,
        humans: &HumansState,
        rules: &Rules,
        site: Site,
    ) -> Result<u32, SimError> {
        if !rules.shelters.contains(&site.shelter) {
            return Err(SimError::InvalidCommand(format!(
                "{} does not use {:?} shelters",
                rules.species.name(),
                site.shelter
            )));
        }
        let idx = site.key.index as usize;
        let missing = |what: &str| SimError::InvalidCommand(format!("no {what} {idx}"));
        let (pos, cands): (Vec2, &[Shelter]) = match site.key.kind {
            SiteKind::Building => {
                let b = map.buildings.get(idx).ok_or_else(|| missing("building"))?;
                (centroid(&b.footprint), candidates_building(b.kind))
            }
            SiteKind::Prop => {
                let p = map.props.get(idx).ok_or_else(|| missing("prop"))?;
                (p.pos, candidates_prop(p.kind))
            }
            SiteKind::Area => {
                let a = map.areas.get(idx).ok_or_else(|| missing("area"))?;
                (centroid(&a.polygon), candidates_area(a.kind))
            }
        };
        if !cands.contains(&site.shelter) {
            return Err(SimError::InvalidCommand(format!("{:?} is not offered by that feature", site.shelter)));
        }
        if self.den_at_site(site.key).is_some() {
            return Err(SimError::InvalidCommand("that site already has a den or was cleared".into()));
        }
        let household = household_for(humans, site, pos);
        let id = self.next_id;
        self.next_id += 1;
        self.dens.push(Den {
            id,
            site: site.key,
            shelter: site.shelter,
            pos,
            household,
            state: DenState::Owned,
            claimed_day: day,
            nights: 0,
            improvements: 0,
            evidence: 0,
            crew: 0,
            rest_ticks: 0,
            discovered_day: 0,
            cleared: None,
            reach: 0,
            used_today: false,
        });
        journal.push(Event { tick, kind: EventKind::Den(DenEvent::Claimed { den: id, shelter: site.shelter }) });
        Ok(id)
    }

    /// A household left `building` for good (sabotage, see `sabotage`): the empty home becomes a den nobody
    /// can discover or clear, whose territory spreads like any owned den. An earlier den on the same site
    /// (even a cleared one) is reclaimed. Returns the den id.
    pub fn adopt_vacant(&mut self, journal: &mut Vec<Event>, tick: u64, day: u32, building: usize, pos: Vec2) -> u32 {
        let key = SiteKey { kind: SiteKind::Building, index: building as u32 };
        if let Some(d) = self.dens.iter_mut().find(|d| d.site == key) {
            d.state = DenState::Owned;
            d.household = None;
            d.cleared = None;
            d.evidence = 0;
            d.claimed_day = day;
            d.reach = 0;
            let id = d.id;
            journal.push(Event { tick, kind: EventKind::Den(DenEvent::Claimed { den: id, shelter: d.shelter }) });
            return id;
        }
        let id = self.next_id;
        self.next_id += 1;
        self.dens.push(Den {
            id,
            site: key,
            shelter: Shelter::Attic,
            pos,
            household: None,
            state: DenState::Owned,
            claimed_day: day,
            nights: 0,
            improvements: 0,
            evidence: 0,
            crew: 0,
            rest_ticks: 0,
            discovered_day: 0,
            cleared: None,
            reach: 0,
            used_today: false,
        });
        journal.push(Event { tick, kind: EventKind::Den(DenEvent::Claimed { den: id, shelter: Shelter::Attic }) });
        id
    }

    /// A crew animal standing at `pos` settles in the nearest owned den within `SETTLE_RANGE` that has room.
    /// Errors (never silently) if there is no such den. Returns the den id.
    pub fn settle_crew(&mut self, journal: &mut Vec<Event>, tick: u64, pos: Vec2) -> Result<u32, SimError> {
        if !(pos.x.is_finite() && pos.y.is_finite()) {
            return Err(SimError::InvalidCommand(format!("bad settle position {pos:?}")));
        }
        let best = self
            .dens
            .iter()
            .enumerate()
            .filter(|(_, d)| d.state == DenState::Owned && d.crew < CREW_CAP)
            .map(|(i, d)| (i, dist(d.pos, pos)))
            .filter(|(_, r)| *r <= SETTLE_RANGE)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
            .ok_or_else(|| SimError::InvalidCommand(format!("no owned den with room near {pos:?}")))?;
        let d = &mut self.dens[best];
        d.crew += 1;
        let (id, crew) = (d.id, d.crew);
        journal.push(Event { tick, kind: EventKind::Den(DenEvent::CrewSettled { den: id, crew }) });
        Ok(id)
    }

    /// Territory cells claimed by all held dens, in cell order, clipped to the map.
    pub fn territory(&self, map: &MapData) -> Vec<TerritoryCell> {
        let mut cells: BTreeMap<(i32, i32), u8> = BTreeMap::new();
        let (max_x, max_y) = ((map.width / CELL_M).ceil() as i32 - 1, (map.height / CELL_M).ceil() as i32 - 1);
        for d in &self.dens {
            let Some(r) = d.territory_radius() else { continue };
            let r = r as i32;
            let (c0x, c0y) = ((d.pos.x / CELL_M).floor() as i32, (d.pos.y / CELL_M).floor() as i32);
            for cy in (c0y - r).max(0)..=(c0y + r).min(max_y) {
                for cx in (c0x - r).max(0)..=(c0x + r).min(max_x) {
                    let d2 = (cx - c0x).pow(2) + (cy - c0y).pow(2);
                    if d2 > r * r {
                        continue;
                    }
                    let s = (255 - 255 * d2 / ((r + 1) * (r + 1))).clamp(1, 255) as u8;
                    let e = cells.entry((cx, cy)).or_insert(0);
                    *e = (*e).max(s);
                }
            }
        }
        cells.into_iter().map(|((cx, cy), strength)| TerritoryCell { cx, cy, strength }).collect()
    }
}

fn centroid(poly: &[Vec2]) -> Vec2 {
    let n = poly.len().max(1) as f32;
    Vec2::new(poly.iter().map(|p| p.x).sum::<f32>() / n, poly.iter().map(|p| p.y).sum::<f32>() / n)
}

/// The household that can find a den at `pos`: the home itself for a house, else the nearest within reach.
fn household_for(humans: &HumansState, site: Site, pos: Vec2) -> Option<usize> {
    if site.key.kind == SiteKind::Building {
        if let Some(i) = humans.households.iter().position(|h| h.building == site.key.index as usize) {
            return Some(i);
        }
    }
    humans
        .households
        .iter()
        .enumerate()
        .map(|(i, h)| (i, dist(h.center, pos)))
        .filter(|(_, d)| *d <= HOUSEHOLD_REACH)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i)
}

impl StateHash for DensState {
    fn hash_into(&self, h: &mut Hasher) {
        h.write_u64(self.dens.len() as u64);
        for d in &self.dens {
            h.write_u32(d.id);
            h.write_u8(d.site.kind as u8);
            h.write_u32(d.site.index);
            h.write_u8(d.shelter as u8);
            h.write_f32(d.pos.x);
            h.write_f32(d.pos.y);
            h.write_u64(d.household.map_or(u64::MAX, |x| x as u64));
            h.write_u8(d.state as u8);
            h.write_u32(d.claimed_day);
            h.write_u32(d.nights);
            h.write_u8(d.improvements);
            h.write_u32(d.evidence);
            h.write_u32(d.crew);
            h.write_u32(d.rest_ticks);
            h.write_u32(d.discovered_day);
            h.write_u8(d.cleared.map_or(255, |c| c as u8));
            h.write_u32(d.reach);
            h.write_u8(d.used_today as u8);
        }
        h.write_u32(self.next_id);
        match self.prev_pos {
            Some(p) => {
                h.write_u8(1);
                h.write_f32(p.x);
                h.write_f32(p.y);
            }
            None => h.write_u8(0),
        }
        match self.claim_progress {
            Some((k, n)) => {
                h.write_u8(1);
                h.write_u8(k.kind as u8);
                h.write_u32(k.index);
                h.write_u32(n);
            }
            None => h.write_u8(0),
        }
        h.write_u64(self.last_day.map_or(u64::MAX, |d| d as u64));
    }
}

// ---------------------------------------------------------------------------------------------
// Step
// ---------------------------------------------------------------------------------------------

/// Called once per tick from `Sim::step`, after humans and survival (see `step.rs`).
pub fn step_dens(
    state: &mut DensState,
    shared: &mut Shared,
    map: &MapData,
    rules: &Rules,
    humans: &mut HumansState,
) {
    let tick = shared.tick;
    let player_pos = shared.bodies[&shared.player].pos;
    let still = state.prev_pos == Some(player_pos);
    state.prev_pos = Some(player_pos);
    let slept = shared
        .journal
        .iter()
        .rev()
        .take_while(|e| e.tick == tick)
        .any(|e| matches!(e.kind, EventKind::DaySkipped { .. }));
    let site = site_at(map, player_pos, rules);

    // Claiming and resting at the player's own spot.
    match site {
        Some(s) => match state.dens.iter().position(|d| d.site == s.key) {
            None => {
                let progress = match state.claim_progress {
                    Some((k, n)) if k == s.key && still => n + 1,
                    _ if still => 1,
                    _ => 0,
                };
                state.claim_progress = (progress > 0).then_some((s.key, progress));
                if slept || progress >= CLAIM_TICKS {
                    state.claim_progress = None;
                    // The site came from `site_at`, so a claim error here is a bug worth surfacing.
                    let day = shared.clock.day;
                    state
                        .claim(&mut shared.journal, tick, day, map, humans, rules, s)
                        .expect("a candidate site can be claimed");
                    if slept {
                        state.dens.last_mut().expect("just claimed").used_today = true;
                    }
                }
            }
            Some(i) => {
                state.claim_progress = None;
                let d = &mut state.dens[i];
                if d.is_usable() && (still || slept) {
                    d.rest_ticks += 1;
                    if slept {
                        d.used_today = true;
                    }
                    // Noise: a person of the household outside nearby while we are in here.
                    if tick % 20 == 0 && d.state == DenState::Owned {
                        if let Some(h) = d.household {
                            let heard = humans.humans.iter().any(|p| {
                                p.household == h
                                    && p.presence == Presence::Outside
                                    && shared.bodies.get(&p.id).is_some_and(|b| dist(b.pos, d.pos) <= NOISE_RANGE)
                            });
                            if heard {
                                d.evidence += 1;
                            }
                        }
                    }
                }
            }
        },
        None => state.claim_progress = None,
    }

    // Day changes (one per tick normally; several after a capture).
    let day = shared.clock.day;
    let last = *state.last_day.get_or_insert(day);
    if day > last {
        for d in last + 1..=day {
            nightly(state, shared, humans, d);
        }
        state.last_day = Some(day);
    }
}

/// Work done once per day change: use improves dens, evidence builds, humans act.
fn nightly(state: &mut DensState, shared: &mut Shared, humans: &mut HumansState, day: u32) {
    let tick = shared.tick;
    let species = shared.species;
    for i in 0..state.dens.len() {
        let d = &mut state.dens[i];
        if !d.is_usable() {
            continue;
        }
        let used = d.used_today || d.rest_ticks >= REST_NIGHT_TICKS;
        d.used_today = false;
        d.rest_ticks = 0;
        if d.state == DenState::Owned {
            if used {
                d.nights += 1;
                let hidden = d.has(Improvement::HiddenEntrance);
                let droppings = if hidden { DROPPINGS_HIDDEN } else { DROPPINGS_PER_NIGHT };
                let smell = d.crew * SMELL_PER_CREW_NIGHT / if hidden { 2 } else { 1 };
                d.evidence += droppings + smell;
                for imp in Improvement::ALL {
                    if !d.has(imp) && d.nights >= imp.nights_needed() {
                        d.improvements |= imp.bit();
                        shared.journal.push(Event {
                            tick,
                            kind: EventKind::Den(DenEvent::Improved { den: d.id, improvement: imp }),
                        });
                    }
                }
            } else {
                d.evidence = d.evidence.saturating_sub(DECAY_PER_IDLE_DAY);
            }
            // Territory spreads as the den stays ours.
            let spread = (day.saturating_sub(d.claimed_day) / SPREAD_DAYS).min(MAX_SPREAD);
            if spread > d.reach {
                d.reach = spread;
                shared.journal.push(Event {
                    tick,
                    kind: EventKind::Den(DenEvent::TerritoryGrew { den: d.id, reach: d.reach }),
                });
            }
        }
        // Humans discover and clear.
        let id = d.id;
        match d.state {
            DenState::Owned if d.evidence >= DISCOVER_AT => {
                if let Some(h) = d.household {
                    d.state = DenState::Discovered;
                    d.discovered_day = day;
                    shared.journal.push(Event {
                        tick,
                        kind: EventKind::Den(DenEvent::Discovered { den: id, household: h }),
                    });
                    // A household that exists always accepts the incident.
                    humans
                        .report_incident(&mut shared.journal, tick, h, Place::Den, species)
                        .expect("den household exists");
                }
            }
            DenState::Discovered => {
                let delay = CLEAR_DELAY_DAYS + d.has(Improvement::SecondExit) as u32;
                if day >= d.discovered_day + delay {
                    d.state = DenState::Cleared;
                    let method = ClearMethod::for_shelter(d.shelter);
                    d.cleared = Some(method);
                    d.crew = 0;
                    let h = d.household.expect("only dens with a household are discovered");
                    // A second visit: the household's memory escalates.
                    humans
                        .report_incident(&mut shared.journal, tick, h, Place::Den, species)
                        .expect("den household exists");
                    shared.journal.push(Event { tick, kind: EventKind::Den(DenEvent::Cleared { den: id, method }) });
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests;
