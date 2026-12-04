use sim::humans::Presence;

use crate::survival::Cargo;
use crate::tuning::REACH_M;
use crate::{Command, Play};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActionSlot {
    Primary,
    Disrupt,
    Carry,
    Vocal,
    Swipe,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorldAction {
    pub slot: ActionSlot,
    pub command: Command,
    pub key_hint: &'static str,
}

pub fn resolve(play: &Play, slot: ActionSlot) -> Option<WorldAction> {
    if play.is_over() {
        return None;
    }
    let sh = &play.world().shared;
    let humans = &play.world().modules.humans;
    let m = &play.modules;
    let body = sh.bodies.get(&sh.player)?;
    let me = body.pos;
    let map = play.map();
    let near_pet = |max_d: f32, want_friendly: Option<bool>| {
        humans.pets.iter().any(|pet| {
            pet.presence != Presence::Away
                && want_friendly.is_none_or(|f| pet.friendly() == f)
                && sh.bodies.get(&pet.id).is_some_and(|b| b.pos.dist(me) <= max_d && humans.clear_between(map, me, body.z, b.pos, b.z, 1.2))
        })
    };
    let near_dropped = humans.dropped_food.iter().any(|f| f.pos.dist(me) <= REACH_M && (f.z - body.z).abs() <= 0.85);

    let (command, key_hint) = match slot {
        ActionSlot::Primary => {
            if matches!(m.survival.cargo, Some((Cargo::Food, _))) && near_pet(5.0, None) {
                (Command::DropCargo, "Toss")
            } else if near_pet(2.2, Some(true)) {
                (Command::Greet, "Sniff")
            } else if let Some(bin) = crate::survival::SurvivalState::nearest_closed_bin(humans, me, REACH_M + 0.4) {
                (Command::Open { thing: bin }, "Open")
            } else if m.indoors.nearest_stash(map, me, body.z).is_some() {
                if m.survival.hunger > 0.4 || m.survival.cargo.is_some() {
                    (Command::Eat, "Eat")
                } else {
                    (Command::Grab, "Grab")
                }
            } else if m.survival.nearest_water(me, REACH_M).is_some()
                && (m.survival.thirst >= 0.35 || (!near_dropped && m.survival.nearest_food(sh.species, humans, me, REACH_M).is_none()))
            {
                (Command::Drink, "Drink")
            } else if near_dropped || m.survival.nearest_food(sh.species, humans, me, REACH_M).is_some() {
                (Command::Eat, "Eat")
            } else {
                return None;
            }
        }
        ActionSlot::Carry => {
            if m.survival.cargo.is_some() {
                (Command::DropCargo, "Drop")
            } else if near_dropped
                || m.indoors.nearest_stash(map, me, body.z).is_some()
                || m.survival.nearest_food(sh.species, humans, me, REACH_M).is_some()
                || humans.plan.things.iter().any(|t| {
                    (t.kind.is_diggable() || t.kind == sim::humans::ThingKind::CompostTumbler)
                        && t.pos.dist(me) - t.radius_m <= REACH_M
                })
            {
                (Command::Grab, "Grab")
            } else {
                return None;
            }
        }
        ActionSlot::Disrupt => {
            let thing = humans
                .plan
                .things
                .iter()
                .enumerate()
                .filter(|(i, t)| t.kind.knockable() && !humans.things[*i].knocked && t.pos.dist(me) - t.radius_m <= REACH_M + 0.4)
                .min_by(|a, b| a.1.pos.dist(me).total_cmp(&b.1.pos.dist(me)))
                .map(|(i, _)| i as u32)?;
            (Command::Knock { thing }, "Knock")
        }
        ActionSlot::Vocal => {
            let label = match sh.species {
                sim::species::Species::Hedgehog => "Curl",
                sim::species::Species::Opossum => "Feign",
                sim::species::Species::Skunk => {
                    let tick = sh.tick;
                    let primed = m.survival.spray_cd <= 0.0
                        && humans.pets.iter().any(|pet| {
                            pet.presence != Presence::Away
                                && !pet.friendly()
                                && sh.bodies.get(&pet.id).is_some_and(|b| {
                                    let d = b.pos.dist(me);
                                    d <= 4.5
                                        && humans.clear_between(map, me, body.z, b.pos, b.z, 1.6)
                                        && (d <= 2.8 || (pet.last_threat > 0 && tick < pet.last_threat + 6 * sim::TICKS_PER_SECOND as u64))
                                })
                        });
                    if primed { "Spray" } else { "Stomp" }
                }
                sim::species::Species::Badger | sim::species::Species::Fox => "Growl",
                _ => "Hiss",
            };
            (Command::Chatter, label)
        }
        ActionSlot::Swipe => (Command::Swipe { x: 0, y: 0 }, "Swipe"),
    };
    Some(WorldAction { slot, command, key_hint })
}

pub fn hostile_pet_near(play: &Play) -> bool {
    pet_within(play, 1.85, 0.9)
}

pub fn pet_standoff_near(play: &Play) -> bool {
    pet_within(play, 5.0, 1.6)
}

fn pet_within(play: &Play, max_d: f32, max_dz: f32) -> bool {
    if play.is_over() {
        return false;
    }
    let sh = &play.world().shared;
    let humans = &play.world().modules.humans;
    let Some(body) = sh.bodies.get(&sh.player) else { return false };
    humans.pets.iter().any(|pet| {
        pet.presence != Presence::Away
            && !pet.friendly()
            && sh.bodies.get(&pet.id).is_some_and(|b| b.pos.dist(body.pos) <= max_d && humans.clear_between(play.map(), body.pos, body.z, b.pos, b.z, max_dz))
    })
}
