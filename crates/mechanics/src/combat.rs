use crate::calls::{CallKind, CallsState, Errand};
use crate::crew::{self, Activity, CrewState};
use crate::ops::OpsState;
use crate::profile::{Attr, Profile, Skill};
use crate::squad::{def_of, SquadsState};
use crate::survival::{Ailment, Rules, SurvivalState};
use crate::tuning::tuning;
use crate::{bad, emit, hash_fields, named, EventKind, Shared, SimError};
use sim::core::hash::{Hasher, StateHash};
use sim::core::ids::EntityId;
use sim::core::rng::Rng;
use sim::humans::{HumansState, NoiseSource};
use sim::map::{MapData, Vec2};

named!(Strike { Bite => "bite", Claw => "claw" });

impl Strike {
    fn damage(self) -> f32 { match self { Strike::Bite => 0.18, Strike::Claw => 0.09 } }
    fn cooldown(self) -> u64 { match self { Strike::Bite => 30, Strike::Claw => 15 } }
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

impl StateHash for Fight {
    fn hash_into(&self, h: &mut Hasher) {
        hash_fields!(h, self.who, self.foe, self.next);
    }
}

#[derive(Clone, Debug)]
pub struct CombatState {
    pub fights: Vec<Fight>,
    ready: u64,
    scanned: usize,
    rng: Rng,
}

impl Default for CombatState {
    fn default() -> Self { CombatState::new(0) }
}

impl StateHash for CombatState {
    fn hash_into(&self, h: &mut Hasher) {
        hash_fields!(h, self.fights, self.ready, self.scanned, self.rng);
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
    emit(shared, EventKind::Combat(e));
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

    pub fn fighting(&self, who: EntityId) -> bool { self.fights.iter().any(|f| f.who == who) }

    pub fn check_attack(&self, shared: &sim::Shared, crew: &CrewState, who: EntityId) -> Result<(), SimError> {
        let Some(a) = crew.animal(who) else { return bad(format!("there is no animal {}", who.0)) };
        if !shared.bodies.get(&who).is_some_and(|b| b.pos.dist(shared.bodies[&shared.player].pos) <= tuning().combat.reach_m) {
            return bad(format!("{} is out of reach", a.name));
        }
        if shared.tick < self.ready {
            return bad("you are still recovering from your last strike");
        }
        Ok(())
    }

    pub fn attack(&mut self, cx: &mut Cx, strike: Strike, who: EntityId) -> Result<(), SimError> {
        self.check_attack(cx.shared, cx.crew, who)?;
        let t = &tuning().combat;
        let player = cx.shared.player;
        self.ready = cx.shared.tick + strike.cooldown();
        let theirs = cx.crew.animal(who).and_then(|a| a.squad);
        if theirs.is_some() && theirs == cx.squads.mine {
            cx.squads.standing(cx.crew, player, player, t.traitor_cred);
        } else if let (Some(a), Some(b)) = (cx.squads.mine, theirs) {
            cx.squads.relate(cx.shared, a, b, t.attack_relation);
        }
        cx.squads.befriend(player, who, t.attack_bond);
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
        let (hour, rally) = (cx.shared.clock.hour(), tuning().combat.rally_m);
        let mates: Vec<EntityId> = cx
            .crew
            .animals
            .iter()
            .filter(|a| a.id != on && a.id != by && victim.squad.is_some() && a.squad == victim.squad && a.is_awake(hour) && a.profile.attr(Attr::Nerve) > 0.4)
            .filter(|a| cx.shared.bodies.get(&a.id).is_some_and(|b| b.pos.dist(victim.pos) <= rally))
            .map(|a| a.id)
            .collect();
        for m in mates {
            self.engage(cx, m, by);
        }
    }

    fn strike(&mut self, cx: &mut Cx, by: EntityId, on: EntityId, strike: Strike) {
        let (Some(a), Some(d)) = (side(cx, by), side(cx, on)) else { return };
        let t = tuning();
        let player = cx.shared.player;
        let _ = cx.humans.emit_noise_by(d.pos, t.combat.noise_m, if by == player { NoiseSource::Player } else { NoiseSource::Crew }, Some(by));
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
            p.practise(Skill::Fighting, t.profile.practice * 0.5);
        }
        push(cx.shared, CombatEvent::Hit { by, on, strike, damage, left });
        if left > 0.0 {
            return self.provoke(cx, on, by);
        }
        if on != player {
            push(cx.shared, CombatEvent::Died { who: on, by });
            if let (Some(x), Some(y)) = (a.squad, d.squad) {
                cx.squads.relate(cx.shared, x, y, t.combat.kill_relation);
            }
            crate::remove_animal(cx.shared, cx.crew, cx.squads, cx.calls, cx.ops, self, on);
        }
    }
}

fn watch(state: &mut CombatState, cx: &mut Cx) {
    let t = &tuning().combat;
    let (hour, player) = (cx.shared.clock.hour(), cx.shared.player);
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
    let support = cx.crew.animals.iter().filter(|a| cx.squads.mine.is_some() && a.squad == cx.squads.mine && body(a.id).is_some_and(|p| p.dist(me) <= t.rally_m)).count() as f32;
    let hidden = if cx.sneaking { 0.5 } else { 1.0 } * (1.0 - 0.5 * cx.squads.me.skill(Skill::Stealth)) * (1.0 - 0.25 * support).max(0.25);
    intruders.push((player, cx.squads.mine, me, hidden));
    let mut found = Vec::new();
    for (guard, squad, at) in guards {
        if let Some((who, ..)) = intruders.iter().find(|(_, theirs, p, hidden)| {
            cx.squads.hostile(Some(squad), *theirs) && cx.squads.dominant(*p).is_some_and(|(s, margin)| s == squad && p.dist(at) <= t.notice_m * (1.0 + margin / 6.0).min(2.0) * hidden)
        }) {
            found.push((guard, *who));
        }
    }
    for (guard, who) in found {
        push(cx.shared, CombatEvent::Confronted { who, by: guard });
        state.engage(cx, guard, who);
    }
}

pub fn step_combat(state: &mut CombatState, cx: &mut Cx) {
    let t = &tuning().combat;
    let (tick, player) = (cx.shared.tick, cx.shared.player);
    if tick.is_multiple_of(t.heal_every) {
        for a in cx.crew.animals.iter_mut().filter(|a| a.activity != Activity::Fighting) {
            a.health = (a.health + t.heal).min(1.0);
        }
    }
    let ordered: Vec<EntityId> = cx.shared.journal[state.scanned.min(cx.shared.journal.len())..]
        .iter()
        .filter_map(|e| match e.kind { EventKind::CallDone { who, kind: CallKind::Send(Errand::Attack), .. } => Some(who), _ => None })
        .collect();
    state.scanned = cx.shared.journal.len();
    for who in ordered {
        let Some(me) = side(cx, who) else { continue };
        if let Some(foe) = cx.crew.nearest(cx.shared, me.pos, t.rally_m, |a| a.squad != me.squad).map(|a| a.id) {
            state.engage(cx, who, foe);
        }
    }
    if tick.is_multiple_of(t.watch_every) {
        watch(state, cx);
    }
    for f in state.fights.clone() {
        let (Some(me), Some(foe)) = (side(cx, f.who), side(cx, f.foe)) else {
            state.fights.retain(|x| x != &f);
            continue;
        };
        let gap = me.pos.dist(foe.pos);
        let facing = cx.shared.bodies[&f.foe].heading;
        let turned = f.foe == player && gap > t.reach_m && (me.pos - foe.pos).dot(facing) < 0.0;
        if me.health < nerve_floor(&me.profile) {
            state.rout(cx, f.who);
        } else if gap > t.break_off_m || foe.fleeing || turned || (f.foe != player && foe.health < t.mercy_at) {
            state.fights.retain(|x| x != &f);
            if let Some(a) = cx.crew.animal_mut(f.who) {
                a.activity = Activity::Idle;
            }
        } else if gap > t.reach_m * 0.8 {
            if let Some(a) = cx.crew.animal_mut(f.who) {
                let near = Vec2::new((foe.pos.x / 2.0).round() * 2.0, (foe.pos.y / 2.0).round() * 2.0);
                let _ = crew::step_walk(a, cx.shared, cx.map, &cx.humans.plan.grid, if gap > 4.0 { near } else { foe.pos }, true);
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
