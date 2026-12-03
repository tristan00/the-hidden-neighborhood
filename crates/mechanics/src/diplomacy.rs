use crate::crew::CrewState;
use crate::ops::OpsState;
use crate::profile::{Cargo, Domain};
use crate::squad::{push, SquadEvent, SquadsState, TaskKind};
use crate::tuning::tuning;
use crate::{bad, named, Shared, SimError};

named!(Deal { Alliance => "alliance", Merge => "merge" });

fn key(a: u32, b: u32) -> (u32, u32) {
    (a.min(b), a.max(b))
}

impl SquadsState {
    pub fn relation(&self, a: u32, b: u32) -> f32 {
        self.relations.get(&key(a, b)).copied().unwrap_or(0.0)
    }

    pub fn relate(&mut self, shared: &mut Shared, a: u32, b: u32, by: f32) {
        if a == b {
            return;
        }
        let d = &tuning().diplomacy;
        let v = self.relations.entry(key(a, b)).or_insert(0.0);
        let before = *v;
        *v = (*v + by).clamp(-1.0, 1.0);
        let now = *v;
        if [d.hostile_at, d.ally_at, d.merge_at].iter().any(|t| (before < *t) != (now < *t)) {
            push(shared, SquadEvent::Relation { a, b, now });
        }
        if now < d.hostile_at {
            self.allies.retain(|p| *p != key(a, b));
        }
    }

    pub fn allied(&self, a: u32, b: u32) -> bool {
        a == b || self.allies.contains(&key(a, b))
    }

    pub fn hostile(&self, a: Option<u32>, b: Option<u32>) -> bool {
        matches!((a, b), (Some(a), Some(b)) if a != b && self.relation(a, b) <= tuning().diplomacy.hostile_at)
    }

    pub fn strength(&self, shared: &sim::Shared, crew: &CrewState, squad: u32) -> f32 {
        let s = &self.squads[squad as usize];
        let cred: f32 = s.members.iter().map(|m| if *m == shared.player { self.me.cred } else { crew.animal(*m).map_or(0.0, |a| a.profile.cred) }).sum();
        s.members.len() as f32 + s.food_kg / 5.0 + cred / 100.0
    }

    pub fn gift(&mut self, shared: &mut Shared, from: u32, to: u32, kg: f32) {
        let kg = kg.min(self.squads[from as usize].food_kg);
        self.squads[from as usize].food_kg -= kg;
        self.deliver(shared, from, to, kg);
    }

    fn deliver(&mut self, shared: &mut Shared, from: u32, to: u32, kg: f32) {
        let t = tuning();
        self.squads[to as usize].food_kg += kg;
        self.relate(shared, from, to, t.diplomacy.gift_gain * kg / t.squad.portion_kg);
        push(shared, SquadEvent::Gifted { from, to, kg });
    }

    pub fn check_gift(&self, shared: &sim::Shared) -> Result<u32, SimError> {
        let Some(mine) = self.mine else { return bad("only a squad member can bring a gift") };
        if !matches!(self.me.cargo, Some((Cargo::Food, _))) {
            return bad("you are carrying no food to give");
        }
        self.squad_at(shared.bodies[&shared.player].pos)
            .filter(|s| s.id != mine)
            .map(|s| s.id)
            .ok_or_else(|| SimError::InvalidCommand("gifts are handed over at another squad's headquarters".into()))
    }

    pub fn give(&mut self, shared: &mut Shared, crew: &mut CrewState) -> Result<(), SimError> {
        let to = self.check_gift(shared)?;
        let (mine, kg) = (self.mine.expect("checked"), self.me.cargo_kg());
        self.me.cargo = None;
        self.deliver(shared, mine, to, kg);
        if let Some(t) = self.my_task().filter(|t| t.kind == (TaskKind::Envoy { squad: to })) {
            self.complete_task(shared, crew, t.id);
        }
        Ok(())
    }

    fn terms(&self, shared: &sim::Shared, crew: &CrewState, deal: Deal, from: u32, to: u32) -> Result<(), SimError> {
        if from == to || !self.squad(to).is_some_and(crate::squad::Squad::is_live) {
            return bad(format!("there is no other squad {to}"));
        }
        let d = &tuning().diplomacy;
        let (rel, ratio) = (self.relation(from, to), self.strength(shared, crew, from) / self.strength(shared, crew, to).max(0.1));
        let (need_rel, need_ratio) = match deal {
            Deal::Alliance if self.allied(from, to) => return bad("you are already allies"),
            Deal::Alliance => (d.ally_at, d.ally_strength),
            Deal::Merge if !self.allied(from, to) => return bad("only an ally can be absorbed"),
            Deal::Merge => (d.merge_at, d.merge_strength),
        };
        if rel < need_rel {
            return bad(format!("relations are {rel:.2}; a {} needs {need_rel:.2}", deal.word()));
        }
        if ratio < need_ratio {
            return bad(format!("your squad is {ratio:.1} times their strength; a {} needs {need_ratio:.1}", deal.word()));
        }
        Ok(())
    }

    pub fn check_propose(&self, shared: &sim::Shared, crew: &CrewState, deal: Deal, squad: u32) -> Result<(), SimError> {
        let Some(mine) = self.my_squad().filter(|s| s.leader == shared.player) else { return bad("only a squad leader can propose that") };
        if !self.near_hq_of(shared, squad) {
            return bad("proposals are made at the other squad's headquarters");
        }
        self.terms(shared, crew, deal, mine.id, squad)
    }

    pub fn propose(&mut self, shared: &mut Shared, crew: &mut CrewState, ops: &mut OpsState, deal: Deal, squad: u32) -> Result<(), SimError> {
        self.check_propose(shared, crew, deal, squad)?;
        self.settle(shared, crew, ops, deal, self.mine.expect("checked"), squad);
        Ok(())
    }

    fn settle(&mut self, shared: &mut Shared, crew: &mut CrewState, ops: &mut OpsState, deal: Deal, a: u32, b: u32) {
        match deal {
            Deal::Alliance => {
                self.allies.push(key(a, b));
                push(shared, SquadEvent::Allied { a, b });
            }
            Deal::Merge => {
                let gone = std::mem::take(&mut self.squads[b as usize].members);
                let (food, materials, old_hq, hq) = (self.squads[b as usize].food_kg, self.squads[b as usize].materials_kg, self.squads[b as usize].hq, self.squads[a as usize].hq);
                let sb = &mut self.squads[b as usize];
                (sb.food_kg, sb.materials_kg) = (0.0, 0.0);
                sb.leads.clear();
                sb.duty.clear();
                let into = &mut self.squads[a as usize];
                into.food_kg += food;
                into.materials_kg += materials;
                into.outposts.push(old_hq);
                into.members.extend(&gone);
                for m in gone {
                    if let Some(x) = crew.animal_mut(m) {
                        x.squad = Some(a);
                        x.home = hq;
                    }
                    self.drop_jobs(m);
                }
                if self.mine == Some(b) {
                    self.mine = Some(a);
                    self.task = None;
                }
                self.tasks.retain(|t| t.squad != b);
                ops.expire(shared, b);
                self.holds.values_mut().filter(|h| h.0 == b).for_each(|h| h.0 = a);
                self.allies.retain(|p| p.0 != b && p.1 != b);
                push(shared, SquadEvent::Absorbed { into: a, from: b });
            }
        }
    }
}

pub fn daily(state: &mut SquadsState, shared: &mut Shared, crew: &mut CrewState, ops: &mut OpsState) {
    let d = &tuning().diplomacy;
    let live: Vec<u32> = state.squads.iter().filter(|s| s.is_live()).map(|s| s.id).collect();
    for (i, &a) in live.iter().enumerate() {
        for &b in &live[i + 1..] {
            let near = state.squads[a as usize].hq.dist(state.squads[b as usize].hq) <= d.neighbour_m;
            let drift = if near && !state.allied(a, b) { d.neighbour_drift } else { 0.0 };
            let v = state.relation(a, b);
            state.relate(shared, a, b, v * d.daily_keep - v + drift);
        }
    }
    let player = shared.player;
    for &a in &live {
        let s = &state.squads[a as usize];
        if s.leader == player || !s.is_live() || !s.leads.iter().any(|(dom, _)| *dom == Domain::Diplomacy) {
            continue;
        }
        let deal = live.iter().copied().filter(|&b| b != a && state.squads[b as usize].is_live()).find_map(|b| {
            let theirs = state.squads[b as usize].leader == player;
            [Deal::Merge, Deal::Alliance].into_iter().find(|dl| !(theirs && *dl == Deal::Merge) && state.terms(shared, crew, *dl, a, b).is_ok()).map(|dl| (dl, b))
        });
        if let Some((deal, b)) = deal {
            state.settle(shared, crew, ops, deal, a, b);
        }
    }
}
