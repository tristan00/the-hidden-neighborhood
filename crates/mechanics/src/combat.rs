use crate::calls::{CallKind, CallsState, Errand};
use crate::core::SimError;
use crate::crew::{self, dist, Activity, CrewState};
use crate::ops::OpsState;
use crate::profile::{named, Attr, Profile, Skill, PRACTICE};
use crate::squad::{def_of, SquadsState};
use crate::survival::{Ailment, Rules, SurvivalState};
use crate::world::Shared;
use crate::{Event, EventKind};
use sim::core::hash::{Hasher, StateHash};
use sim::core::ids::EntityId;
use sim::core::rng::Rng;
use sim::humans::{HumansState, NoiseSource};
use sim::map::{MapData, Vec2};

pub const REACH_M: f32 = 1.8;
pub const NOTICE_M: f32 = 12.0;
pub const RALLY_M: f32 = 15.0;
pub const BREAK_OFF_M: f32 = 25.0;
pub const MERCY_AT: f32 = 0.2;
pub const NOISE_M: f32 = 8.0;
const HEAL_EVERY: u64 = 200;
const HEAL: f32 = 0.002;
const WATCH_EVERY: u64 = 20;
const ATTACK_RELATION: f32 = -0.15;
const KILL_RELATION: f32 = -0.3;
const ATTACK_BOND: f32 = -0.3;
const TRAITOR_CRED: f32 = -5.0;

named!(Strike { Bite => "bite", Claw => "claw" });

impl Strike {
    fn damage(self) -> f32 {
        match self {
            Strike::Bite => 0.18,
            Strike::Claw => 0.09,
        }
    }
    fn cooldown(self) -> u64 {
        match self {
            Strike::Bite => 30,
            Strike::Claw => 15,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum CombatEvent {
    Confronted { who: EntityId, by: EntityId },
    Hit { by: EntityId, on: EntityId, strike: Strike, damage: f32, left: f32 },
    Missed { by: EntityId, on: EntityId },
    Fled { who: EntityId },
    Died { who: EntityId, by: EntityId },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Fight {
    pub who: EntityId,
    pub foe: EntityId,
    next: u64,
}

#[derive(Clone, Debug)]
pub struct CombatState {
    pub fights: Vec<Fight>,
    ready: u64,
    scanned: usize,
    rng: Rng,
}

impl Default for CombatState {
    fn default() -> Self {
        CombatState::new(0)
    }
}

impl StateHash for CombatState {
    fn hash_into(&self, h: &mut Hasher) {
        h.write_u64(self.fights.len() as u64);
        for f in &self.fights {
            f.who.hash_into(h);
            f.foe.hash_into(h);
            h.write_u64(f.next);
        }
        h.write_u64(self.ready);
        h.write_u64(self.scanned as u64);
        self.rng.hash_into(h);
    }
}

pub struct Cx<'a, 'b> {
    pub shared: &'a mut Shared<'b>,
    pub map: &'a MapData,
    pub crew: &'a mut CrewState,
    pub calls: &'a mut CallsState,
    pub humans: &'a mut HumansState,
    pub squads: &'a mut SquadsState,
    pub survival: &'a mut SurvivalState,
    pub ops: &'a mut OpsState,
    pub rules: &'a Rules,
    pub sneaking: bool,
}

fn push(shared: &mut Shared, e: CombatEvent) {
    let tick = shared.tick;
    shared.journal.push(Event { tick, kind: EventKind::Combat(e) });
}

fn bad<T>(m: impl Into<String>) -> Result<T, SimError> {
    Err(SimError::InvalidCommand(m.into()))
}

struct Side {
    squad: Option<u32>,
    mass: f32,
    profile: Profile,
    health: f32,
    fleeing: bool,
    pos: Vec2,
}

fn side(cx: &Cx, who: EntityId) -> Option<Side> {
    let pos = cx.shared.bodies.get(&who)?.pos;
    if who == cx.shared.player {
        return Some(Side { squad: cx.squads.mine, mass: def_of(cx.shared.species).mass_kg, profile: cx.squads.me.clone(), health: cx.survival.health, fleeing: false, pos });
    }
    let a = cx.crew.animal(who)?;
    Some(Side { squad: a.squad, mass: a.def().mass_kg, profile: a.profile.clone(), health: a.health, fleeing: a.activity == Activity::Fleeing, pos })
}

fn nerve_floor(p: &Profile) -> f32 {
    0.25 + 0.35 * (1.0 - p.attr(Attr::Nerve))
}

impl CombatState {
    pub fn new(seed: u64) -> CombatState {
        CombatState { fights: Vec::new(), ready: 0, scanned: 0, rng: Rng::new(seed ^ 0xF167_0000_0000_0005) }
    }

    pub fn fighting(&self, who: EntityId) -> bool {
        self.fights.iter().any(|f| f.who == who)
    }

    pub fn check_attack(&self, shared: &sim::Shared, crew: &CrewState, who: EntityId) -> Result<(), SimError> {
        let Some(a) = crew.animal(who) else { return bad(format!("there is no animal {}", who.0)) };
        let near = shared.bodies.get(&who).is_some_and(|b| dist(b.pos, shared.bodies[&shared.player].pos) <= REACH_M);
        if !near {
            return bad(format!("{} is out of reach", a.name));
        }
        if shared.tick < self.ready {
            return bad("you are still recovering from your last strike");
        }
        Ok(())
    }

    pub fn attack(&mut self, cx: &mut Cx, strike: Strike, who: EntityId) -> Result<(), SimError> {
        self.check_attack(cx.shared, cx.crew, who)?;
        let player = cx.shared.player;
        self.ready = cx.shared.tick + strike.cooldown();
        let theirs = cx.crew.animal(who).and_then(|a| a.squad);
        if theirs.is_some() && theirs == cx.squads.mine {
            cx.squads.standing(cx.crew, player, player, TRAITOR_CRED);
        } else if let (Some(a), Some(b)) = (cx.squads.mine, theirs) {
            cx.squads.relate(cx.shared, a, b, ATTACK_RELATION);
        }
        cx.squads.befriend(player, who, ATTACK_BOND);
        self.strike(cx, player, who, strike);
        Ok(())
    }

    fn engage(&mut self, cx: &mut Cx, who: EntityId, foe: EntityId) {
        if who == cx.shared.player || self.fighting(who) {
            return;
        }
        cx.squads.drop_jobs(who);
        cx.calls.forget(who);
        if let Some(a) = cx.crew.animal_mut(who) {
            a.activity = Activity::Fighting;
            a.clear_path();
        }
        self.fights.push(Fight { who, foe, next: cx.shared.tick });
    }

    fn rout(&mut self, cx: &mut Cx, who: EntityId) {
        self.fights.retain(|f| f.who != who);
        if let Some(a) = cx.crew.animal_mut(who) {
            a.activity = Activity::Fleeing;
            a.target = Some(a.home);
            a.clear_path();
            push(cx.shared, CombatEvent::Fled { who });
        }
    }

    fn provoke(&mut self, cx: &mut Cx, on: EntityId, by: EntityId) {
        let Some(victim) = side(cx, on) else { return };
        if on != cx.shared.player {
            if victim.health < nerve_floor(&victim.profile) {
                return self.rout(cx, on);
            }
            self.engage(cx, on, by);
        }
        let hour = cx.shared.clock.hour();
        let mates: Vec<EntityId> = cx
            .crew
            .animals
            .iter()
            .filter(|a| a.id != on && a.id != by && victim.squad.is_some() && a.squad == victim.squad && a.is_awake(hour) && a.profile.attr(Attr::Nerve) > 0.4)
            .filter(|a| cx.shared.bodies.get(&a.id).is_some_and(|b| dist(b.pos, victim.pos) <= RALLY_M))
            .map(|a| a.id)
            .collect();
        for m in mates {
            self.engage(cx, m, by);
        }
    }

    fn strike(&mut self, cx: &mut Cx, by: EntityId, on: EntityId, strike: Strike) {
        let (Some(a), Some(d)) = (side(cx, by), side(cx, on)) else { return };
        let player = cx.shared.player;
        let _ = cx.humans.emit_noise_by(d.pos, NOISE_M, if by == player { NoiseSource::Player } else { NoiseSource::Crew }, Some(by));
        let dodge = 0.1 + 0.4 * d.profile.attr(Attr::Agility) + if d.fleeing { 0.2 } else { 0.0 };
        if self.rng.unit_f32() < dodge {
            push(cx.shared, CombatEvent::Missed { by, on });
            return self.provoke(cx, on, by);
        }
        let damage = strike.damage() * (a.mass / d.mass).sqrt().clamp(0.4, 2.0) * (0.6 + 0.8 * a.profile.attr(Attr::Strength)) * (1.0 + 0.5 * a.profile.skill(Skill::Fighting)) * (0.8 + 0.4 * self.rng.unit_f32());
        let left = (d.health - damage).max(0.0);
        if on == player {
            cx.survival.health = left;
            cx.survival.mauled = true;
            if strike == Strike::Bite && self.rng.below(4) == 0 {
                cx.survival.wound(cx.shared, cx.rules, if self.rng.below(3) == 0 { Ailment::Infection } else { Ailment::Limp });
            }
        } else if let Some(x) = cx.crew.animal_mut(on) {
            x.health = left;
        }
        if let Some(p) = crate::squad::profile_of(&mut cx.squads.me, cx.crew, player, by) {
            p.practise(Skill::Fighting, PRACTICE * 0.5);
        }
        push(cx.shared, CombatEvent::Hit { by, on, strike, damage, left });
        if left > 0.0 {
            return self.provoke(cx, on, by);
        }
        if on != player {
            push(cx.shared, CombatEvent::Died { who: on, by });
            if let (Some(x), Some(y)) = (a.squad, d.squad) {
                cx.squads.relate(cx.shared, x, y, KILL_RELATION);
            }
            cx.crew.animals.retain(|x| x.id != on);
            cx.shared.bodies.remove(&on);
            cx.shared.movers.drivers.remove(&on);
            cx.squads.remove(on);
            cx.calls.forget(on);
            cx.ops.drop_part(on);
            self.fights.retain(|f| f.who != on && f.foe != on);
        }
    }
}

fn watch(state: &mut CombatState, cx: &mut Cx) {
    let hour = cx.shared.clock.hour();
    let player = cx.shared.player;
    let me = cx.shared.bodies[&player].pos;
    let body = |id: EntityId| cx.shared.bodies.get(&id).map(|b| b.pos);
    let guards: Vec<(EntityId, u32, Vec2)> = cx
        .crew
        .animals
        .iter()
        .filter(|a| a.is_awake(hour) && matches!(a.activity, Activity::Idle | Activity::Wandering | Activity::Foraging | Activity::Eating) && !state.fighting(a.id))
        .filter_map(|a| a.squad.zip(body(a.id)).map(|(s, p)| (a.id, s, p)))
        .collect();
    let mut intruders: Vec<(EntityId, Option<u32>, Vec2, f32)> = cx.crew.animals.iter().filter(|a| a.is_awake(hour)).filter_map(|a| body(a.id).map(|p| (a.id, a.squad, p, 1.0))).collect();
    let support = cx.crew.animals.iter().filter(|a| cx.squads.mine.is_some() && a.squad == cx.squads.mine && body(a.id).is_some_and(|p| dist(p, me) <= RALLY_M)).count() as f32;
    let hidden = if cx.sneaking { 0.5 } else { 1.0 } * (1.0 - 0.5 * cx.squads.me.skill(Skill::Stealth)) * (1.0 - 0.25 * support).max(0.25);
    intruders.push((player, cx.squads.mine, me, hidden));
    let mut found = Vec::new();
    for (guard, squad, at) in guards {
        let seen = intruders.iter().find(|(_, theirs, p, hidden)| {
            cx.squads.hostile(Some(squad), *theirs) && cx.squads.dominant(*p).is_some_and(|(s, margin)| s == squad && dist(*p, at) <= NOTICE_M * (1.0 + margin / 6.0).min(2.0) * hidden)
        });
        if let Some((who, ..)) = seen {
            found.push((guard, *who));
        }
    }
    for (guard, who) in found {
        push(cx.shared, CombatEvent::Confronted { who, by: guard });
        state.engage(cx, guard, who);
    }
}

pub fn step_combat(state: &mut CombatState, cx: &mut Cx) {
    let tick = cx.shared.tick;
    let player = cx.shared.player;
    if tick.is_multiple_of(HEAL_EVERY) {
        for a in cx.crew.animals.iter_mut().filter(|a| a.activity != Activity::Fighting) {
            a.health = (a.health + HEAL).min(1.0);
        }
    }
    let ordered: Vec<EntityId> = cx.shared.journal[state.scanned.min(cx.shared.journal.len())..]
        .iter()
        .filter_map(|e| match e.kind {
            EventKind::CallDone { who, kind: CallKind::Send(Errand::Attack), .. } => Some(who),
            _ => None,
        })
        .collect();
    state.scanned = cx.shared.journal.len();
    for who in ordered {
        let Some(me) = side(cx, who) else { continue };
        let foe = cx.crew.animals.iter().filter(|a| a.squad != me.squad).filter_map(|a| cx.shared.bodies.get(&a.id).map(|b| (a.id, dist(b.pos, me.pos)))).filter(|(_, d)| *d <= RALLY_M).min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((foe, _)) = foe {
            state.engage(cx, who, foe);
        }
    }
    if tick.is_multiple_of(WATCH_EVERY) {
        watch(state, cx);
    }
    for f in state.fights.clone() {
        let (Some(me), Some(foe)) = (side(cx, f.who), side(cx, f.foe)) else {
            state.fights.retain(|x| x != &f);
            continue;
        };
        let gap = dist(me.pos, foe.pos);
        let facing = cx.shared.bodies[&f.foe].heading;
        let turned = f.foe == player && gap > REACH_M && (me.pos.x - foe.pos.x) * facing.x + (me.pos.y - foe.pos.y) * facing.y < 0.0;
        if me.health < nerve_floor(&me.profile) {
            state.rout(cx, f.who);
        } else if gap > BREAK_OFF_M || foe.fleeing || turned || (f.foe != player && foe.health < MERCY_AT) {
            state.fights.retain(|x| x != &f);
            if let Some(a) = cx.crew.animal_mut(f.who) {
                a.activity = Activity::Idle;
            }
        } else if gap > REACH_M * 0.8 {
            let Some(a) = cx.crew.animals.iter_mut().find(|a| a.id == f.who) else { continue };
            let (mut pos, mut heading) = (me.pos, cx.shared.bodies[&f.who].heading);
            let near = Vec2::new((foe.pos.x / 2.0).round() * 2.0, (foe.pos.y / 2.0).round() * 2.0);
            let _ = crew::walk(a, cx.map, &cx.humans.plan.grid, &mut cx.shared.movers, if gap > 4.0 { near } else { foe.pos }, true, &mut pos, &mut heading);
            if let Some(b) = cx.shared.bodies.get_mut(&f.who) {
                b.pos = pos;
                b.heading = heading;
            }
        } else if tick >= f.next {
            let strike = if state.rng.below(5) < 2 { Strike::Bite } else { Strike::Claw };
            if let Some(x) = state.fights.iter_mut().find(|x| x.who == f.who) {
                x.next = tick + strike.cooldown();
            }
            state.strike(cx, f.who, f.foe, strike);
        }
    }
}
