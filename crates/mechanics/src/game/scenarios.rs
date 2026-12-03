use place::PlaceSpec;
use sim::humans::{PetKind, Presence, ThingKind};
use sim::map::Vec2;
use sim::motion::judge::{judge, LinkKind};
use sim::species::Species;

use crate::crew::walkable_near;
use crate::indoors::holds;

use super::{Game, GameSpec};

#[derive(Clone, Copy, Debug)]
pub struct ScenarioInfo {
    pub id: &'static str,
    pub name: &'static str,
    pub summary: &'static str,
    pub species: Species,
    pub seed: u64,
}

pub const SCENARIOS: &[ScenarioInfo] = &[
    ScenarioInfo {
        id: "house",
        name: "House",
        summary: "Test seamless lit house interiors, physical residents, and indoor stashes.",
        species: Species::Raccoon,
        seed: 101,
    },
    ScenarioInfo {
        id: "yard",
        name: "Backyard & Pets",
        summary: "Test cat encroachment, pet bowls, openable wheelie bins, flowerpots, and fruit trees.",
        species: Species::Raccoon,
        seed: 102,
    },
];

fn place_player(game: &mut Game, target: Vec2) {
    let p = game.play_mut();
    let at = walkable_near(p.map(), target);
    let pid = p.world().shared.player;
    let sh = &mut p.world_mut_unlogged().shared;
    if let Ok(placed) = sh.movers.place(pid, at) {
        if let Some(b) = sh.bodies.get_mut(&pid) {
            b.pos = placed;
            b.z = sh.movers.drivers[&pid].body.pos.z;
        }
    }
}

impl Game {
    pub fn start_scenario(id: &str) -> Result<Game, String> {
        let sc = SCENARIOS.iter().find(|s| s.id == id).ok_or_else(|| format!("unknown scenario '{id}'"))?;
        let spec = GameSpec {
            place: PlaceSpec::Preset(place::TEST_MAP_NAME.into()),
            size_m: 260.0,
            seed: sc.seed,
            species: sc.species,
            residents: Some(8),
        };
        let mut game = Game::start(spec)?;
        match sc.id {
            "house" => {
                let found = {
                    let p = game.play();
                    let tr = p.world().shared.movers.drivers[&p.world().shared.player].traits();
                    p.map().interiors.iter().find_map(|it| {
                        let has_food = it.stashes.iter().any(|s| holds(s.kind) > 0.0);
                        if !has_food {
                            return None;
                        }
                        it.entries()
                            .find(|(_, ps)| ps.bottom_z <= 1.2 && judge(tr, &LinkKind::Squeeze { w_cm: ps.gap_w_cm, h_cm: ps.gap_h_cm }).allowed())
                            .map(|(_, ps)| (ps.centre(), ps.a, ps.b))
                    })
                };
                if let Some((centre, a, b)) = found {
                    let out = (a - b).norm();
                    let outside = centre + out * 2.2;
                    place_player(&mut game, outside);
                    game.play_mut().modules.survival.hunger = 0.4;
                }
            }
            "yard" => {
                let target = {
                    let p = game.play();
                    let h = &p.world().modules.humans;
                    let bowl = h.plan.things.iter().find(|t| t.kind == ThingKind::PetBowl).map(|t| t.pos);
                    let bin = h.plan.things.iter().find(|t| t.kind == ThingKind::TrashCan).map(|t| t.pos);
                    let pot = h.plan.things.iter().find(|t| t.kind == ThingKind::Pot).map(|t| t.pos);
                    bowl.or(bin).or(pot).unwrap_or_else(|| game.me())
                };
                place_player(&mut game, target + Vec2::new(4.2, 0.0));
                let p = game.play_mut();
                p.modules.survival.hunger = 0.5;
                let cat_id = p.world().modules.humans.pets.iter().find(|pet| pet.kind == PetKind::Cat).map(|pet| pet.id);
                let dog_id = p.world().modules.humans.pets.iter().find(|pet| pet.kind == PetKind::Dog).map(|pet| pet.id);
                let player_pos = p.world().shared.bodies[&p.world().shared.player].pos;
                for (id, offset) in [(cat_id, Vec2::new(-0.8, 0.6)), (dog_id, Vec2::new(-4.5, 6.5))] {
                    let Some(pid) = id else { continue };
                    let at = walkable_near(p.map(), target + offset);
                    let w = p.world_mut_unlogged();
                    let placed = w.shared.movers.place(pid, at).unwrap_or(at);
                    let facing = (player_pos - placed).norm();
                    if let Some(d) = w.shared.movers.drivers.get_mut(&pid) {
                        d.face_to(facing.y.atan2(facing.x));
                    }
                    if let Some(b) = w.shared.bodies.get_mut(&pid) {
                        b.pos = placed;
                        b.z = w.shared.movers.drivers[&pid].body.pos.z;
                        b.heading = facing;
                    }
                    if let Some(pet) = w.modules.humans.pets.iter_mut().find(|pet| pet.id == pid) {
                        pet.presence = Presence::Outside;
                        pet.life.inside = None;
                        pet.life.anchor = placed;
                        pet.life.facing = facing;
                        pet.life.act = 0;
                        let p_idx = pet.pet as usize;
                        if let Some(plan) = w.modules.humans.plan.pets.get_mut(p_idx) {
                            plan.plan = vec![sim::humans::Act {
                                at_s: 0,
                                kind: sim::humans::ActKind::Stay { pos: placed, facing, inside: None, room: None },
                                why: "out in the yard".into(),
                                asleep: false,
                            }];
                        }
                    }
                }
            }
            _ => {}
        }
        Ok(game)
    }
}
