use crate::core::ids::EntityId;
use crate::core::DT;
use crate::map::Vec2;
use crate::world::Shared;

use super::super::defence::{Defence, Place};
use super::super::plan::ThingKind;
use super::super::senses::Motion;
use super::super::{dist, EatJob, HumansState, JobKind, Knack};
use super::ai::species_of;
use super::{kind_of, pos_of, say, secs, Animal, PeopleEvent, Who, EAT_NOISE_M, KNOCK_NOISE_M, NIBBLE_NOISE_M, REACH_M, SEED_S, TIP_NOISE_M, TRAP_S};

impl HumansState {
    pub fn name_of(&self, id: EntityId) -> String {
        if let Some(h) = self.humans.iter().find(|h| h.id == id) {
            return self.plan.residents[h.resident as usize].name.clone();
        }
        if let Some(p) = self.pets.iter().find(|p| p.id == id) {
            let pp = &self.plan.pets[p.pet as usize];
            return format!("{} the {}", pp.name, pp.kind.name());
        }
        format!("#{}", id.0)
    }

    pub fn eat(&mut self, shared: &Shared, animal: EntityId, thing: u32) -> bool {
        self.start_job(shared, animal, thing, JobKind::Eat)
    }

    pub fn household_of_thing(&self, thing: u32) -> Option<usize> {
        let prop = self.plan.things.get(thing as usize)?.property? as usize;
        self.households.iter().position(|h| h.property == prop)
    }

    pub fn knows(&self, animal: EntityId, k: Knack) -> bool {
        self.knacks.get(&animal).is_some_and(|s| s.contains(&k))
    }

    pub fn check_job(&self, shared: &Shared, animal: EntityId, thing: u32, kind: JobKind) -> Result<(), String> {
        let Some(b) = shared.bodies.get(&animal) else { return Err("no body".into()) };
        let Some(t) = self.plan.things.get(thing as usize) else {
            return Err(format!("no thing {thing}"));
        };
        let knows = |k: Knack| self.knows(animal, k);
        let traits = shared.movers.drivers.get(&animal).map(|d| d.traits());
        let can = |a: crate::species::Ability| traits.is_some_and(|t| t.can(a));
        let hh = self.household_of_thing(thing);
        let has = |d: Defence| hh.is_some_and(|h| self.defences.has(h, d));
        let st = &self.things[thing as usize];
        let d = dist(b.pos, t.pos);
        let base = shared.movers.world.map().thing_base(t);
        if d > t.radius_m + REACH_M {
            return Err(format!("{} is {:.1} m away", t.kind.name(), d));
        }
        if b.z > base + t.height_m + 0.5 {
            return Err(format!("{} is {:.1} m below you", t.kind.name(), b.z - base - t.height_m));
        }
        match (kind, t.kind) {
            (JobKind::Eat, ThingKind::Pot | ThingKind::RaisedBed) if st.seeds == 0 && st.plant <= 0.0 => Err(format!("nothing left to eat in the {}", t.kind.name())),
            (JobKind::Eat, ThingKind::RaisedBed) if has(Defence::FenceMesh) && !knows(Knack::DigUnder) => Err("mesh over the bed".into()),
            (JobKind::Eat, ThingKind::Pot | ThingKind::RaisedBed) => Ok(()),
            (JobKind::Eat, ThingKind::PetBowl) if st.food <= 0.0 => Err("the bowl is empty".into()),
            (JobKind::Eat, ThingKind::PetBowl) => Ok(()),
            (JobKind::Dig, ThingKind::RaisedBed | ThingKind::Pot | ThingKind::Compost) if !can(crate::species::Ability::Dig) => Err("you are not a digger".into()),
            (JobKind::Dig, ThingKind::RaisedBed | ThingKind::Pot) if has(Defence::FenceMesh) && !knows(Knack::DigUnder) => Err("mesh over the bed".into()),
            (JobKind::Dig, ThingKind::RaisedBed | ThingKind::Pot | ThingKind::Compost) if st.food <= 0.0 => Err("already dug over".into()),
            (JobKind::Dig, ThingKind::RaisedBed | ThingKind::Pot | ThingKind::Compost) => Ok(()),
            (JobKind::Lift, ThingKind::TrashCan) if !can(crate::species::Ability::OpenLids) && !knows(Knack::LiftLid) => Err("you cannot open lids".into()),
            (JobKind::Lift, ThingKind::TrashCan) if has(Defence::BinBrick) => Err("a brick holds the lid down".into()),
            (JobKind::Lift, ThingKind::TrashCan) if has(Defence::BinBungee) && !knows(Knack::UnhookStrap) => Err("a bungee cord holds the lid down".into()),
            (JobKind::Lift, ThingKind::TrashCan) if st.open => Err("it is open already".into()),
            (JobKind::Lift, ThingKind::TrashCan) => Ok(()),
            (JobKind::Rummage, ThingKind::TrashCan) if !st.open => Err("the bin is shut: lift the lid or tip it over".into()),
            (JobKind::Rummage, ThingKind::TrashCan | ThingKind::Compost | ThingKind::Dumpster) if st.food <= 0.0 => Err("nothing left in it".into()),
            (JobKind::Rummage, ThingKind::Dumpster) if b.z < base + 0.8 => Err("climb up into the dumpster first".into()),
            (JobKind::Rummage, ThingKind::TrashCan | ThingKind::Compost | ThingKind::Dumpster) => Ok(()),
            (JobKind::Rummage, ThingKind::Bbq) if st.food <= 0.0 => Err("the grill is clean".into()),
            (JobKind::Rummage, ThingKind::Bbq) => Ok(()),
            _ => Err(format!("you cannot {} the {}", kind.name(), t.kind.name())),
        }
    }

    pub fn start_job(&mut self, shared: &Shared, animal: EntityId, thing: u32, kind: JobKind) -> bool {
        let Some(b) = shared.bodies.get(&animal) else { return false };
        if let Err(why) = self.check_job(shared, animal, thing, kind) {
            say(self, shared.tick, PeopleEvent::Refused { animal, why });
            return false;
        }
        self.eating.insert(animal, EatJob { thing, kind, at: b.pos, t: 0.0, noise_t: 0.0 });
        true
    }

    pub fn stop_eating(&mut self, animal: EntityId) {
        self.eating.remove(&animal);
    }

    pub fn check_knock(&self, shared: &Shared, animal: EntityId, thing: u32) -> Result<(), String> {
        let Some(b) = shared.bodies.get(&animal) else { return Err("no body".into()) };
        let Some(t) = self.plan.things.get(thing as usize) else { return Err(format!("no thing {thing}")) };
        if !t.kind.knockable() || self.things[thing as usize].knocked || dist(b.pos, t.pos) > t.radius_m + REACH_M {
            return Err(format!("cannot knock the {} over from here", t.kind.name()));
        }
        if t.kind == ThingKind::TrashCan && self.household_of_thing(thing).is_some_and(|h| self.defences.has(h, Defence::BinBrick)) && !self.knows(animal, Knack::TipBin) {
            return Err("a brick holds the bin down".into());
        }
        Ok(())
    }

    pub fn knock(&mut self, shared: &Shared, animal: EntityId, thing: u32) -> bool {
        if !shared.bodies.contains_key(&animal) {
            return false;
        }
        let Some(t) = self.plan.things.get(thing as usize).cloned() else { return false };
        if let Err(why) = self.check_knock(shared, animal, thing) {
            say(self, shared.tick, PeopleEvent::Refused { animal, why });
            return false;
        }
        let species = species_of(shared, animal);
        let ts = &mut self.things[thing as usize];
        ts.knocked = true;
        if t.kind == ThingKind::TrashCan {
            ts.open = true;
            ts.mess = true;
            ts.mess_by = species.or(ts.mess_by);
        }
        let r = if t.kind == ThingKind::TrashCan { TIP_NOISE_M } else { KNOCK_NOISE_M };
        self.noises.push(super::super::Noise { pos: t.pos, radius: r, source: super::super::NoiseSource::Other, by: Some(animal) });
        say(self, shared.tick, PeopleEvent::Knocked { animal, thing });
        true
    }
}

pub(super) fn step_eating(st: &mut HumansState, shared: &Shared, noises: &mut Vec<super::super::Noise>, trapped: &mut Vec<EntityId>) {
    let tick = shared.tick;
    let jobs: Vec<(EntityId, EatJob)> = st.eating.iter().map(|(k, v)| (*k, *v)).collect();
    for (id, mut job) in jobs {
        let Some(b) = shared.bodies.get(&id) else {
            st.eating.remove(&id);
            continue;
        };
        let ti = job.thing as usize;
        let pos = st.plan.things[ti].pos;
        if dist(b.pos, pos) > st.plan.things[ti].radius_m + 1.0 {
            st.eating.remove(&id);
            continue;
        }
        job.t += DT;
        job.noise_t += DT;
        if let Some(hh) = st.household_of_thing(job.thing) {
            if st.defences.has(hh, Defence::Trap) && job.t >= TRAP_S {
                st.eating.remove(&id);
                say(st, tick, PeopleEvent::TrapSprung { household: hh, animal: id });
                if id == shared.player {
                    let by = st.humans.iter().find(|p| p.household == hh).map_or(id, |p| p.id);
                    trapped.push(by);
                }
                continue;
            }
        }
        let bowl = st.plan.things[ti].kind == ThingKind::PetBowl;
        if job.kind != JobKind::Eat || bowl {
            let (secs, radius, every, food) = if bowl { (4.0, 1.5, 1.0, 0.25) } else { job.kind.profile() };
            let quiet = if job.kind == JobKind::Rummage && st.things[ti].open && !st.things[ti].knocked { 0.4 } else { 1.0 };
            if job.noise_t >= every {
                job.noise_t = 0.0;
                noises.push(super::super::Noise { pos, radius: radius * quiet, source: super::super::NoiseSource::Other, by: Some(id) });
            }
            if job.t >= secs {
                st.eating.remove(&id);
                let species = species_of(shared, id);
                let ts = &mut st.things[ti];
                let got = match job.kind {
                    JobKind::Lift => {
                        ts.open = true;
                        0.0
                    }
                    _ => {
                        let g = food.min(ts.food);
                        ts.food = (ts.food - food).max(0.0);
                        let tidy = job.kind == JobKind::Rummage && ts.open && !ts.knocked && st.plan.things[ti].kind == ThingKind::TrashCan;
                        if tidy {
                            say(st, tick, PeopleEvent::JobDone { animal: id, thing: job.thing, kind: job.kind, food: g });
                            continue;
                        }
                        ts.mess = true;
                        ts.mess_by = species.or(ts.mess_by);
                        ts.found = false;
                        if job.kind == JobKind::Dig {
                            ts.plant = 0.0;
                            ts.seeds = 0;
                        }
                        g
                    }
                };
                say(st, tick, PeopleEvent::JobDone { animal: id, thing: job.thing, kind: job.kind, food: got });
            } else {
                st.eating.insert(id, job);
            }
            continue;
        }
        if job.noise_t >= 0.5 {
            job.noise_t = 0.0;
            let r = if st.things[ti].seeds > 0 { EAT_NOISE_M } else { NIBBLE_NOISE_M };
            noises.push(super::super::Noise { pos, radius: r, source: super::super::NoiseSource::Other, by: Some(id) });
        }
        let mut done = false;
        if st.things[ti].seeds > 0 {
            if job.t >= SEED_S {
                job.t = 0.0;
                st.things[ti].seeds -= 1;
                let left = st.things[ti].seeds;
                say(st, tick, PeopleEvent::AteSeed { animal: id, thing: job.thing, left });
                if left == 0 {
                    say(st, tick, PeopleEvent::Emptied { animal: id, thing: job.thing });
                    done = true;
                }
            }
        } else if st.things[ti].plant > 0.0 {
            let before = st.things[ti].plant;
            st.things[ti].plant = (before - DT / 4.0).max(0.0);
            if (before * 4.0).ceil() != (st.things[ti].plant * 4.0).ceil() {
                say(st, tick, PeopleEvent::Nibbled { animal: id, thing: job.thing });
            }
            done = st.things[ti].plant <= 0.0;
        } else {
            done = true;
        }
        if done {
            st.eating.remove(&id);
        } else {
            st.eating.insert(id, job);
        }
    }
}

pub(super) fn step_lights(st: &mut HumansState, shared: &Shared, animals: &[Animal], clock_s: u32) {
    let tick = shared.tick;
    st.lit.retain(|(_, until)| *until > tick);
    let day = st.plan.daylight_on(0);
    if super::super::senses::light_at(day, clock_s, &[], Vec2::new(0.0, 0.0)) >= 0.5 {
        return;
    }
    for hi in 0..st.households.len() {
        if !st.defences.has(hi, Defence::MotionLight) {
            continue;
        }
        let at = st.households[hi].center;
        let moving = animals.iter().any(|a| !matches!(a.motion, Motion::Still | Motion::Eating) && dist(a.pos, at) <= super::super::senses::MOTION_LIGHT_M);
        if moving {
            let until = tick + secs(super::super::senses::MOTION_LIGHT_S);
            match st.lit.iter_mut().find(|(p, _)| dist(*p, at) < 0.1) {
                Some(l) => l.1 = until,
                None => {
                    st.lit.push((at, until));
                    say(st, tick, PeopleEvent::LightTripped { household: hi });
                }
            }
        }
    }
}

pub(super) fn report_mess(st: &mut HumansState, shared: &mut Shared, i: usize, ti: u32, set_vigilant: bool) {
    let tick = shared.tick;
    let hh = st.humans[i].household;
    let t = &st.plan.things[ti as usize];
    let place = if matches!(t.kind, ThingKind::TrashCan | ThingKind::Dumpster) { Place::Bin } else { Place::Garden };
    let species = st.things[ti as usize].mess_by.unwrap_or(crate::species::Species::Raccoon);
    st.things[ti as usize].found = true;
    tidy_bin(st, ti);
    let who = st.humans[i].id;
    say(st, tick, PeopleEvent::FoundMess { who, thing: ti });
    let _ = st.report_incident(&mut shared.journal, tick, hh, place, species);
    if set_vigilant {
        let vs = kind_of(st, Who::Person(i)).rx.vigilant_s;
        st.humans[i].life.vigilant_until = tick + secs(vs);
    }
    st.vigilance = (st.vigilance + 0.02).min(1.0);
}

pub(super) fn find_mess(st: &mut HumansState, shared: &mut Shared, i: usize) {
    let p = &st.humans[i];
    let hh = p.household;
    let me = pos_of(shared, p.id);
    let eye_z = st.plan.residents[p.resident as usize].height_m * 0.93;
    let prop = st.households.get(hh).map(|h| h.property);
    let found: Vec<u32> = st
        .plan
        .things
        .iter()
        .enumerate()
        .filter(|(ti, t)| t.property.map(|x| x as usize) == prop && st.things[*ti].mess && !st.things[*ti].found)
        .filter(|(_, t)| dist(t.pos, me) <= 20.0 && st.plan.grid.sight_clear(me, eye_z, t.pos, t.height_m.max(0.3), 0.4))
        .map(|(ti, _)| ti as u32)
        .collect();
    for ti in found {
        report_mess(st, shared, i, ti, true);
    }
}

fn tidy_bin(st: &mut HumansState, ti: u32) {
    if matches!(st.plan.things[ti as usize].kind, ThingKind::TrashCan) {
        let t = &mut st.things[ti as usize];
        t.knocked = false;
        t.open = false;
    }
}

pub(super) fn step_doors(st: &mut HumansState, tick: u64) {
    for i in 0..st.doors.len() {
        let (open, target) = st.doors[i];
        let rate = DT / st.plan.garage_doors[i].open_s.max(0.5);
        let next = if target > open { (open + rate).min(target) } else { (open - rate).max(target) };
        if next != open {
            st.doors[i].0 = next;
            if next >= 1.0 && open < 1.0 {
                say(st, tick, PeopleEvent::GarageOpened { door: i as u32 });
            } else if next <= 0.0 && open > 0.0 {
                say(st, tick, PeopleEvent::GarageClosed { door: i as u32 });
            }
        }
    }
}
