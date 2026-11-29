use crate::core::SimError;
use crate::crew::{self, dist, CrewState};
use crate::profile::{Cargo, Domain, Profile, SQUAD_CRED};
use crate::squad::{profile_of, Squad, SquadEvent, SquadsState, TaskKind, HQ_REACH_M, PORTION_KG, TASKS_PER_DOMAIN};
use crate::world::Shared;
use crate::{Event, EventKind};
use sim::core::ids::EntityId;
use sim::map::{MapData, Vec2};
use sim::species::species_db;

pub const NEAR_M: f32 = 3.0;
pub const POST_SNAP_M: f32 = 30.0;
pub const MAX_QUOTA: u8 = 4;
pub const RECRUIT_AT: f32 = 0.5;
const FEED_BOND: f32 = 0.2;
const TRY_BOND: f32 = 0.15;
const TAKEOVER_MARGIN: f32 = 10.0;
const LONERS: usize = 4;

fn push(shared: &mut Shared, e: SquadEvent) {
    let tick = shared.tick;
    shared.journal.push(Event { tick, kind: EventKind::Squad(e) });
}

fn bad<T>(m: impl Into<String>) -> Result<T, SimError> {
    Err(SimError::InvalidCommand(m.into()))
}

fn pair(a: EntityId, b: EntityId) -> (EntityId, EntityId) {
    (a.min(b), a.max(b))
}

impl SquadsState {
    pub fn bond(&self, a: EntityId, b: EntityId) -> f32 {
        self.bonds.get(&pair(a, b)).copied().unwrap_or(0.0)
    }

    pub fn befriend(&mut self, a: EntityId, b: EntityId, by: f32) {
        if a != b {
            let v = self.bonds.entry(pair(a, b)).or_insert(0.0);
            *v = (*v + by).clamp(-1.0, 1.0);
        }
    }

    fn cred_of(&self, shared: &sim::Shared, crew: &CrewState, who: EntityId) -> f32 {
        if who == shared.player {
            self.me.cred
        } else {
            crew.animal(who).map_or(0.0, |a| a.profile.cred)
        }
    }

    fn mate(&self, shared: &sim::Shared, crew: &CrewState, who: EntityId) -> Result<(), SimError> {
        if who == shared.player || (self.mine.is_some() && crew.animal(who).is_some_and(|a| a.squad == self.mine)) {
            Ok(())
        } else {
            bad(format!("animal {} is not in your squad", who.0))
        }
    }

    fn at_home(&self, shared: &sim::Shared) -> Result<&Squad, SimError> {
        match self.my_squad() {
            Some(s) if self.at_own_hq(shared) => Ok(s),
            Some(_) => bad("that is done at your squad's headquarters"),
            None => bad("you are not in a squad"),
        }
    }

    pub fn running(&self, shared: &sim::Shared, domain: Domain) -> Result<&Squad, SimError> {
        match self.my_squad() {
            Some(s) if s.runs(shared.player, domain) => Ok(s),
            Some(_) => bad(format!("you do not lead the {} initiative", domain.word())),
            None => bad("you are not in a squad"),
        }
    }

    fn commanding(&self, shared: &sim::Shared) -> Result<&Squad, SimError> {
        match self.my_squad() {
            Some(s) if s.leader == shared.player => Ok(s),
            Some(_) => bad("only the squad leader can do that"),
            None => bad("you are not in a squad"),
        }
    }

    pub fn check_lead_initiative(&self, shared: &sim::Shared, crew: &CrewState, domain: Domain) -> Result<(), SimError> {
        let s = self.at_home(shared)?;
        if s.leads_domain(shared.player).is_some() {
            return bad("you already lead an initiative; relinquish it first");
        }
        let Some((_, lead)) = s.leads.iter().find(|(d, _)| *d == domain) else { return bad(format!("your squad runs no {} initiative", domain.word())) };
        if !self.me.can_run(domain) {
            return bad(format!("leading an initiative needs {:.0} cred and {:.0} finished {} jobs", crate::profile::INITIATIVE_CRED, crate::profile::INITIATIVE_XP, domain.word()));
        }
        if *lead != s.leader && self.cred_of(shared, crew, *lead) >= self.me.cred {
            return bad("its current leader has more standing than you");
        }
        Ok(())
    }

    pub fn lead_initiative(&mut self, shared: &mut Shared, crew: &CrewState, domain: Domain) -> Result<(), SimError> {
        self.check_lead_initiative(shared, crew, domain)?;
        let who = shared.player;
        self.set_lead(shared, self.mine.expect("checked"), domain, who);
        Ok(())
    }

    fn set_lead(&mut self, shared: &mut Shared, squad: u32, domain: Domain, who: EntityId) {
        let s = &mut self.squads[squad as usize];
        s.leads.retain(|(d, _)| *d != domain);
        s.leads.push((domain, who));
        s.duty.insert(who, domain);
        if s.quota[domain as usize] == 0 {
            s.quota[domain as usize] = TASKS_PER_DOMAIN as u8;
        }
        push(shared, SquadEvent::InitiativeLed { squad, domain, who });
    }

    pub fn check_relinquish(&self, shared: &sim::Shared) -> Result<Domain, SimError> {
        self.my_squad().and_then(|s| s.leads_domain(shared.player)).map_or_else(|| bad("you lead no initiative"), Ok)
    }

    pub fn relinquish(&mut self, shared: &mut Shared, crew: &CrewState) -> Result<(), SimError> {
        let domain = self.check_relinquish(shared)?;
        let squad = self.mine.expect("checked");
        let heir = self.heir(shared, crew, squad, domain);
        self.set_lead(shared, squad, domain, heir);
        Ok(())
    }

    fn heir(&self, shared: &sim::Shared, crew: &CrewState, squad: u32, domain: Domain) -> EntityId {
        let s = &self.squads[squad as usize];
        let free = |w: &&EntityId| **w != shared.player && **w != s.leader && s.leads_domain(**w).is_none_or(|d| d == domain) && s.leads_domain(**w) != Some(domain);
        let score = |w: &EntityId| crew.animal(*w).map_or(0.0, |a| a.profile.cred + a.profile.xp[domain as usize]);
        s.members.iter().filter(free).max_by(|a, b| score(a).total_cmp(&score(b))).copied().unwrap_or(s.leader)
    }

    pub fn check_lead_squad(&self, shared: &sim::Shared, crew: &CrewState) -> Result<(), SimError> {
        let s = self.at_home(shared)?;
        if s.leader == shared.player {
            return bad("you already lead the squad");
        }
        if self.me.cred < SQUAD_CRED || self.me.cred < self.cred_of(shared, crew, s.leader) {
            return bad(format!("leading the squad needs {SQUAD_CRED:.0} cred and at least its leader's standing"));
        }
        Ok(())
    }

    pub fn lead_squad(&mut self, shared: &mut Shared, crew: &CrewState) -> Result<(), SimError> {
        self.check_lead_squad(shared, crew)?;
        let (squad, who) = (self.mine.expect("checked"), shared.player);
        self.squads[squad as usize].leader = who;
        push(shared, SquadEvent::SquadLed { squad, who });
        Ok(())
    }

    pub fn check_post(&self, shared: &sim::Shared, domain: Domain, at: Vec2, options: &[(TaskKind, Vec2)]) -> Result<(TaskKind, Vec2), SimError> {
        let s = self.running(shared, domain)?;
        self.at_home(shared)?;
        let fresh = options.iter().filter(|(k, p)| dist(*p, at) <= POST_SNAP_M && !self.tasks.iter().any(|t| t.squad == s.id && t.kind == *k));
        fresh.min_by(|a, b| dist(a.1, at).total_cmp(&dist(b.1, at))).copied().map_or_else(|| bad(format!("no new {} task can be set near there", domain.word())), Ok)
    }

    fn my_task_in(&self, shared: &sim::Shared, id: u32) -> Result<&crate::squad::Task, SimError> {
        let t = self.tasks.iter().find(|t| t.id == id && Some(t.squad) == self.mine);
        let t = t.map_or_else(|| bad(format!("your squad has no task {id}")), Ok)?;
        self.running(shared, t.kind.domain())?;
        Ok(t)
    }

    pub fn check_assign_task(&self, shared: &sim::Shared, crew: &CrewState, id: u32, who: EntityId) -> Result<(), SimError> {
        let t = self.my_task_in(shared, id)?;
        let s = self.my_squad().expect("checked");
        if t.who.is_some() {
            return bad("that task is already taken");
        }
        match crew.animal(who).filter(|a| a.squad == self.mine) {
            None => bad(format!("animal {} is not one of your squad mates", who.0)),
            Some(a) if !a.is_awake(shared.clock.hour()) => bad(format!("{} is asleep", a.name)),
            Some(a) if self.has_job(who) => bad(format!("{} is already on a task", a.name)),
            Some(a) if s.leader != shared.player && s.duty.get(&who) != Some(&t.kind.domain()) => bad(format!("{} is not allocated to your initiative", a.name)),
            Some(_) => Ok(()),
        }
    }

    pub fn check_cancel(&self, shared: &sim::Shared, id: u32) -> Result<(), SimError> {
        self.my_task_in(shared, id).map(|_| ())
    }

    pub fn cancel(&mut self, shared: &mut Shared, id: u32) -> Result<(), SimError> {
        self.check_cancel(shared, id)?;
        if let Some(who) = self.tasks.iter().find(|t| t.id == id).and_then(|t| t.who) {
            self.drop_jobs(who);
        }
        self.tasks.retain(|t| t.id != id);
        if self.task == Some(id) {
            self.task = None;
        }
        push(shared, SquadEvent::TaskCancelled { task: id });
        Ok(())
    }

    pub fn check_allocate(&self, shared: &sim::Shared, crew: &CrewState, who: EntityId, domain: Domain) -> Result<(), SimError> {
        let s = self.commanding(shared)?;
        self.mate(shared, crew, who)?;
        if s.quota[domain as usize] == 0 {
            return bad(format!("the squad runs no {} initiative; give it a quota first", domain.word()));
        }
        Ok(())
    }

    pub fn allocate(&mut self, shared: &mut Shared, crew: &CrewState, who: EntityId, domain: Domain) -> Result<(), SimError> {
        self.check_allocate(shared, crew, who, domain)?;
        self.squads[self.mine.expect("checked") as usize].duty.insert(who, domain);
        push(shared, SquadEvent::Allocated { who, domain });
        Ok(())
    }

    pub fn check_appoint(&self, shared: &sim::Shared, crew: &CrewState, domain: Domain, who: EntityId) -> Result<(), SimError> {
        let s = self.commanding(shared)?;
        self.mate(shared, crew, who)?;
        if s.leads_domain(who).is_some_and(|d| d != domain) {
            return bad("an animal leads at most one initiative");
        }
        Ok(())
    }

    pub fn appoint(&mut self, shared: &mut Shared, crew: &CrewState, domain: Domain, who: EntityId) -> Result<(), SimError> {
        self.check_appoint(shared, crew, domain, who)?;
        self.set_lead(shared, self.mine.expect("checked"), domain, who);
        Ok(())
    }

    pub fn check_quota(&self, shared: &sim::Shared, n: u8) -> Result<(), SimError> {
        self.commanding(shared)?;
        if n > MAX_QUOTA {
            return bad(format!("an initiative keeps at most {MAX_QUOTA} tasks open"));
        }
        Ok(())
    }

    pub fn quota(&mut self, shared: &mut Shared, domain: Domain, n: u8) -> Result<(), SimError> {
        self.check_quota(shared, n)?;
        let (squad, who) = (self.mine.expect("checked"), shared.player);
        let s = &mut self.squads[squad as usize];
        s.quota[domain as usize] = n;
        if n == 0 {
            s.leads.retain(|(d, _)| *d != domain);
            s.duty.retain(|_, d| *d != domain);
            self.tasks.retain(|t| t.squad != squad || t.kind.domain() != domain || t.who.is_some());
        } else if !s.leads.iter().any(|(d, _)| *d == domain) {
            self.set_lead(shared, squad, domain, who);
        }
        Ok(())
    }

    fn beside(&self, shared: &sim::Shared, crew: &CrewState, who: EntityId) -> Result<usize, SimError> {
        let me = shared.bodies[&shared.player].pos;
        let near = |a: &crew::CrewAnimal| shared.bodies.get(&a.id).is_some_and(|b| dist(b.pos, me) <= NEAR_M);
        match crew.animals.iter().position(|a| a.id == who) {
            Some(i) if near(&crew.animals[i]) => Ok(i),
            Some(i) => bad(format!("{} is too far away", crew.animals[i].name)),
            None => bad(format!("there is no animal {}", who.0)),
        }
    }

    pub fn check_feed(&self, shared: &sim::Shared, crew: &CrewState, who: EntityId) -> Result<(), SimError> {
        if !matches!(self.me.cargo, Some((Cargo::Food, _))) {
            return bad("you are carrying no food to share");
        }
        self.beside(shared, crew, who).map(|_| ())
    }

    pub fn feed(&mut self, shared: &mut Shared, crew: &mut CrewState, who: EntityId) -> Result<(), SimError> {
        self.check_feed(shared, crew, who)?;
        let kg = self.me.cargo_kg();
        self.me.cargo = (kg - PORTION_KG > 1e-3).then_some((Cargo::Food, kg - PORTION_KG));
        let a = crew.animal_mut(who).expect("checked");
        let hungry = a.hunger >= 0.4;
        a.hunger = (a.hunger - 0.4).max(0.0);
        self.befriend(shared.player, who, if hungry { FEED_BOND * 1.5 } else { FEED_BOND });
        push(shared, SquadEvent::Fed { who });
        Ok(())
    }

    pub fn check_recruit(&self, shared: &sim::Shared, crew: &CrewState, who: EntityId) -> Result<(), SimError> {
        if self.mine.is_none() {
            return bad("you have no squad to recruit for");
        }
        let a = &crew.animals[self.beside(shared, crew, who)?];
        if a.squad.is_some() {
            return bad(format!("{} already belongs to a squad", a.name));
        }
        if !a.is_awake(shared.clock.hour()) {
            return bad(format!("{} is asleep", a.name));
        }
        Ok(())
    }

    pub fn recruit(&mut self, shared: &mut Shared, crew: &mut CrewState, who: EntityId) -> Result<(), SimError> {
        self.check_recruit(shared, crew, who)?;
        let (squad, by) = (self.mine.expect("checked"), shared.player);
        if self.recruit_into(shared, crew, squad, by, who) {
            if let Some(t) = self.my_task().filter(|t| t.kind == (TaskKind::Recruit { who })) {
                self.complete_task(shared, crew, t.id);
            }
        }
        Ok(())
    }

    pub(crate) fn recruit_into(&mut self, shared: &mut Shared, crew: &mut CrewState, squad: u32, by: EntityId, who: EntityId) -> bool {
        let s = &self.squads[squad as usize];
        let regard = self.bond(by, who) + s.food_kg.min(5.0) / 10.0 + self.cred_of(shared, crew, by) / 200.0;
        let hq = s.hq;
        let Some(a) = crew.animal_mut(who).filter(|a| a.squad.is_none()) else { return false };
        if regard < RECRUIT_AT {
            self.befriend(by, who, TRY_BOND);
            push(shared, SquadEvent::RecruitRefused { who });
            return false;
        }
        a.squad = Some(squad);
        a.home = hq;
        a.profile = Profile { cred: 0.0, given_kg: 0.0, taken_kg: 0.0, ..a.profile.clone() };
        self.squads[squad as usize].members.push(who);
        push(shared, SquadEvent::Recruited { who, squad });
        true
    }

    pub(crate) fn remove(&mut self, who: EntityId) {
        self.drop_jobs(who);
        for s in &mut self.squads {
            s.members.retain(|m| *m != who);
            s.duty.remove(&who);
        }
        self.bonds.retain(|(a, b), _| *a != who && *b != who);
    }

    pub fn review(&mut self, shared: &mut Shared, crew: &mut CrewState, map: &MapData) {
        let player = shared.player;
        for si in 0..self.squads.len() {
            let squad = si as u32;
            if !self.squads[si].is_live() {
                continue;
            }
            let npcs: Vec<EntityId> = self.squads[si].members.iter().copied().filter(|m| *m != player).collect();
            let leader = self.squads[si].leader;
            let gone = leader != player && !npcs.contains(&leader);
            let top = npcs.iter().copied().max_by(|a, b| self.cred_of(shared, crew, *a).total_cmp(&self.cred_of(shared, crew, *b)));
            if let Some(top) = top.filter(|t| *t != leader) {
                let c = self.cred_of(shared, crew, top);
                if gone || (c >= SQUAD_CRED && c > self.cred_of(shared, crew, leader) + TAKEOVER_MARGIN) {
                    self.squads[si].leader = top;
                    self.squads[si].leads.retain(|(_, w)| *w != top);
                    push(shared, SquadEvent::SquadLed { squad, who: top });
                }
            } else if gone && npcs.is_empty() {
                self.squads[si].leader = player;
            }
            for (domain, lead) in self.squads[si].leads.clone() {
                let heir = self.heir(shared, crew, squad, domain);
                let (mine, theirs) = (self.cred_of(shared, crew, lead), self.cred_of(shared, crew, heir));
                let missing = lead != player && !npcs.contains(&lead);
                let better = crew.animal(heir).is_some_and(|a| a.profile.can_run(domain)) && theirs > mine + TAKEOVER_MARGIN;
                if heir != lead && (missing || better) {
                    self.set_lead(shared, squad, domain, heir);
                }
            }
            let s = &self.squads[si];
            let quitter = npcs.iter().copied().filter(|m| *m != s.leader && s.leads_domain(*m).is_none()).find(|m| crew.animal(*m).is_some_and(|a| a.hunger > 0.8));
            if let Some(who) = quitter.filter(|_| s.food_kg < crate::squad::MEAL_KG) {
                self.remove(who);
                if let Some(a) = crew.animal_mut(who) {
                    a.squad = None;
                }
                push(shared, SquadEvent::Deserted { who, squad });
            }
        }
        let kinds: Vec<usize> = species_db().species.iter().enumerate().filter(|(_, d)| d.lives_in(&crew.region)).map(|(i, _)| i).collect();
        if crew.animals.iter().filter(|a| a.squad.is_none()).count() < LONERS && !kinds.is_empty() {
            let species = kinds[self.rng.below(kinds.len() as u32) as usize];
            let edge = Vec2::new(self.rng.unit_f32() * map.width, if self.rng.below(2) == 0 { 2.0 } else { map.height - 2.0 });
            crew.spawn(shared, map, species, crew::walkable_near(map, edge), None);
        }
    }

    pub fn standing(&mut self, crew: &mut CrewState, player: EntityId, who: EntityId, by: f32) {
        if let Some(p) = profile_of(&mut self.me, crew, player, who) {
            p.cred = (p.cred + by).clamp(0.0, crate::profile::MAX_CRED);
        }
    }

    pub fn near_hq_of(&self, shared: &sim::Shared, squad: u32) -> bool {
        self.squad(squad).is_some_and(|s| s.is_live() && dist(s.hq, shared.bodies[&shared.player].pos) <= HQ_REACH_M)
    }
}
