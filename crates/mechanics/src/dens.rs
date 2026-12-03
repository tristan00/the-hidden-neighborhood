use crate::features::{for_each_shelter_site, shelter_site};
use crate::survival::Rules;
use crate::tuning::tuning;
use crate::{bad, hash_fields, Event, EventKind, Shared, SimError};
use sim::core::hash::{Hasher, StateHash};
use sim::humans::defence::Place;
use sim::humans::{HumansState, Presence};
use sim::map::{MapData, Vec2};
use sim::species::Shelter;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct SiteKey {
    pub kind: SiteKind,
    pub index: u32,
}

impl StateHash for SiteKey {
    fn hash_into(&self, h: &mut Hasher) {
        hash_fields!(h, self.kind as u8, self.index);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum SiteKind {
    Building,
    Prop,
    Area,
    Yard,
    Way,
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
    pub const ALL: [Improvement; 4] = [Improvement::Bedding, Improvement::HiddenEntrance, Improvement::SecondExit, Improvement::FoodStash];
    fn bit(self) -> u8 { 1 << (self as u8) }
    fn nights_needed(self) -> u32 { [1, 2, 4, 6][self as usize] }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DenState {
    Owned,
    Discovered,
    Cleared,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClearMethod {
    Blocked,
    OneWayDoor,
    PestControl,
}

impl ClearMethod {
    pub fn for_shelter(s: Shelter) -> ClearMethod {
        match s {
            Shelter::Burrow | Shelter::Hedge | Shelter::Compost | Shelter::Drain | Shelter::Culvert | Shelter::UnderDeck | Shelter::UnderShed => ClearMethod::Blocked,
            Shelter::HollowTree | Shelter::Drey | Shelter::Treetop => ClearMethod::PestControl,
            _ => ClearMethod::OneWayDoor,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Den {
    pub id: u32,
    pub site: SiteKey,
    pub shelter: Shelter,
    pub pos: Vec2,
    pub mouth: Vec2,
    pub household: Option<usize>,
    pub state: DenState,
    pub claimed_day: u32,
    pub nights: u32,
    pub improvements: u8,
    pub evidence: u32,
    pub rest_ticks: u32,
    pub discovered_day: u32,
    pub cleared: Option<ClearMethod>,
    pub used_today: bool,
}

impl Den {
    fn fresh(id: u32, site: SiteKey, shelter: Shelter, pos: Vec2, mouth: Vec2, household: Option<usize>, claimed_day: u32) -> Den {
        Den { id, site, shelter, pos, mouth, household, state: DenState::Owned, claimed_day, nights: 0, improvements: 0, evidence: 0, rest_ticks: 0, discovered_day: 0, cleared: None, used_today: false }
    }
    pub fn has(&self, i: Improvement) -> bool { self.improvements & i.bit() != 0 }
    pub fn is_usable(&self) -> bool { self.state != DenState::Cleared }
    pub fn rest_quality(&self) -> f32 {
        1.0 + if self.has(Improvement::Bedding) { 0.2 } else { 0.0 }
            + if self.has(Improvement::FoodStash) { 0.1 } else { 0.0 }
            + if self.has(Improvement::SecondExit) { 0.1 } else { 0.0 }
    }
}

impl StateHash for Den {
    fn hash_into(&self, h: &mut Hasher) {
        hash_fields!(
            h, self.id, self.site, self.shelter as u8, self.pos, self.mouth, self.household, self.state as u8,
            self.claimed_day, self.nights, self.improvements, self.evidence, self.rest_ticks, self.discovered_day,
            self.cleared.map(|c| c as u8), self.used_today
        );
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum DenEvent {
    Claimed { den: u32, shelter: Shelter },
    Improved { den: u32, improvement: Improvement },
    Discovered { den: u32, household: usize },
    Cleared { den: u32, method: ClearMethod },
}

#[derive(Clone, Debug, Default)]
pub struct DensState {
    pub dens: Vec<Den>,
    next_id: u32,
    prev_pos: Option<Vec2>,
    claim_progress: Option<(SiteKey, u32)>,
    last_day: Option<u32>,
}

impl StateHash for DensState {
    fn hash_into(&self, h: &mut Hasher) {
        hash_fields!(h, self.dens, self.next_id, self.prev_pos, self.claim_progress, self.last_day);
    }
}

pub fn site_at(map: &MapData, pos: Vec2, rules: &Rules) -> Option<Site> {
    let reach = rules.tuning.capture.den_reach_m;
    let mut found = None;
    for_each_shelter_site(map, |key, cands, geom| {
        if let Some(shelter) = cands.iter().copied().find(|s| rules.shelters.contains(s)) {
            if geom.within(pos, reach) {
                found = Some(Site { key, shelter });
                return false;
            }
        }
        true
    });
    found
}

pub fn usable_site_at(state: &DensState, map: &MapData, pos: Vec2, rules: &Rules) -> Option<Site> {
    let s = site_at(map, pos, rules)?;
    state.den_at_site(s.key).is_none_or(Den::is_usable).then_some(s)
}

impl DensState {
    pub fn den_at_site(&self, key: SiteKey) -> Option<&Den> {
        self.dens.iter().find(|d| d.site == key)
    }

    pub fn rest_quality_at(&self, site: SiteKey) -> f32 {
        self.den_at_site(site).filter(|d| d.is_usable()).map_or(1.0, Den::rest_quality)
    }

    pub fn nearest_shelter(&self, map: &MapData, pos: Vec2, rules: &Rules) -> Option<Vec2> {
        let mut best: Option<(f32, Vec2)> = None;
        for_each_shelter_site(map, |key, cands, geom| {
            if cands.iter().any(|s| rules.shelters.contains(s)) && self.den_at_site(key).is_none_or(Den::is_usable) {
                let q = geom.mouth(pos);
                let d = pos.dist(q);
                if best.is_none_or(|b| d < b.0) {
                    best = Some((d, q));
                }
            }
            true
        });
        best.map(|b| b.1)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn claim(&mut self, journal: &mut Vec<Event>, tick: u64, day: u32, map: &MapData, humans: &HumansState, rules: &Rules, site: Site, mouth: Vec2) -> Result<u32, SimError> {
        if !rules.shelters.contains(&site.shelter) {
            return bad(format!("{} does not use {:?} shelters", rules.species.name(), site.shelter));
        }
        let Some((cands, geom)) = shelter_site(map, site.key) else { return bad(format!("no {:?} {}", site.key.kind, site.key.index)) };
        if !cands.contains(&site.shelter) {
            return bad(format!("{:?} is not offered by that feature", site.shelter));
        }
        if self.den_at_site(site.key).is_some() {
            return bad("that site already has a den or was cleared");
        }
        let (pos, mouth) = (geom.center(), geom.mouth(mouth));
        let household = household_for(humans, site, pos);
        let id = self.next_id;
        self.next_id += 1;
        self.dens.push(Den::fresh(id, site.key, site.shelter, pos, mouth, household, day));
        journal.push(Event { tick, kind: EventKind::Den(DenEvent::Claimed { den: id, shelter: site.shelter }) });
        Ok(id)
    }

    pub fn adopt_vacant(&mut self, journal: &mut Vec<Event>, tick: u64, day: u32, building: usize, pos: Vec2, mouth: Vec2) -> u32 {
        let key = SiteKey { kind: SiteKind::Building, index: building as u32 };
        let (id, shelter) = if let Some(d) = self.dens.iter_mut().find(|d| d.site == key) {
            d.state = DenState::Owned;
            d.household = None;
            d.cleared = None;
            d.evidence = 0;
            d.claimed_day = day;
            (d.id, d.shelter)
        } else {
            let id = self.next_id;
            self.next_id += 1;
            self.dens.push(Den::fresh(id, key, Shelter::Attic, pos, mouth, None, day));
            (id, Shelter::Attic)
        };
        journal.push(Event { tick, kind: EventKind::Den(DenEvent::Claimed { den: id, shelter }) });
        id
    }
}

fn household_for(humans: &HumansState, site: Site, pos: Vec2) -> Option<usize> {
    if site.key.kind == SiteKind::Building {
        if let Some(i) = humans.households.iter().position(|h| h.building == site.key.index as usize) {
            return Some(i);
        }
    }
    let reach = tuning().dens.household_reach_m;
    humans.households.iter().enumerate().map(|(i, h)| (i, h.center.dist(pos))).filter(|(_, d)| *d <= reach).min_by(|a, b| a.1.total_cmp(&b.1)).map(|(i, _)| i)
}

pub fn step_dens(state: &mut DensState, shared: &mut Shared, map: &MapData, rules: &Rules, humans: &mut HumansState) {
    let t = &tuning().dens;
    let tick = shared.tick;
    let player_pos = shared.bodies[&shared.player].pos;
    let still = state.prev_pos == Some(player_pos);
    state.prev_pos = Some(player_pos);
    let slept = shared.journal.iter().rev().take_while(|e| e.tick == tick).any(|e| matches!(e.kind, EventKind::DaySkipped { .. }));

    match site_at(map, player_pos, rules) {
        Some(s) => match state.dens.iter().position(|d| d.site == s.key) {
            None => {
                let progress = match state.claim_progress {
                    Some((k, n)) if k == s.key && still => n + 1,
                    _ if still => 1,
                    _ => 0,
                };
                state.claim_progress = (progress > 0).then_some((s.key, progress));
                if slept || progress >= t.claim_ticks {
                    state.claim_progress = None;
                    let day = shared.clock.day;
                    state.claim(shared.journal, tick, day, map, humans, rules, s, player_pos).expect("a candidate site can be claimed");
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
                    d.used_today |= slept;
                    if tick.is_multiple_of(20) && d.state == DenState::Owned {
                        if let Some(h) = d.household {
                            let heard = humans.humans.iter().any(|p| p.household == h && p.presence == Presence::Outside && shared.bodies.get(&p.id).is_some_and(|b| b.pos.dist(d.pos) <= t.noise_range_m));
                            d.evidence += heard as u32;
                        }
                    }
                }
            }
        },
        None => state.claim_progress = None,
    }

    let day = shared.clock.day;
    let last = *state.last_day.get_or_insert(day);
    if day > last {
        for d in last + 1..=day {
            nightly(state, shared, humans, d);
        }
        state.last_day = Some(day);
    }
}

fn nightly(state: &mut DensState, shared: &mut Shared, humans: &mut HumansState, day: u32) {
    let t = &tuning().dens;
    let (tick, species) = (shared.tick, shared.species);
    for d in &mut state.dens {
        if !d.is_usable() {
            continue;
        }
        let used = d.used_today || d.rest_ticks >= t.rest_night_ticks;
        (d.used_today, d.rest_ticks) = (false, 0);
        if d.state == DenState::Owned {
            if used {
                d.nights += 1;
                d.evidence += if d.has(Improvement::HiddenEntrance) { t.droppings_hidden } else { t.droppings_per_night };
                for imp in Improvement::ALL {
                    if !d.has(imp) && d.nights >= imp.nights_needed() {
                        d.improvements |= imp.bit();
                        shared.journal.push(Event { tick, kind: EventKind::Den(DenEvent::Improved { den: d.id, improvement: imp }) });
                    }
                }
            } else {
                d.evidence = d.evidence.saturating_sub(t.decay_per_idle_day);
            }
        }
        match d.state {
            DenState::Owned if d.evidence >= t.discover_at => {
                if let Some(h) = d.household {
                    d.state = DenState::Discovered;
                    d.discovered_day = day;
                    shared.journal.push(Event { tick, kind: EventKind::Den(DenEvent::Discovered { den: d.id, household: h }) });
                    humans.report_incident(&mut shared.sim.journal, tick, h, Place::Den, species).expect("den household exists");
                }
            }
            DenState::Discovered if day >= d.discovered_day + t.clear_delay_days + d.has(Improvement::SecondExit) as u32 => {
                d.state = DenState::Cleared;
                let method = ClearMethod::for_shelter(d.shelter);
                d.cleared = Some(method);
                let h = d.household.expect("only dens with a household are discovered");
                humans.report_incident(&mut shared.sim.journal, tick, h, Place::Den, species).expect("den household exists");
                shared.journal.push(Event { tick, kind: EventKind::Den(DenEvent::Cleared { den: d.id, method }) });
            }
            _ => {}
        }
    }
}
