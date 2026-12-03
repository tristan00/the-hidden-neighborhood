use sim::core::hash::{Hasher, StateHash};
use sim::map::{MapData, Vec2};
use sim::motion::{Driver, Input};
use sim::species::Species;
use sim::{Body, EntityId, Movers, Rng};

use crate::hash_fields;

const NAMES: &[&str] = &["Bramble", "Nettle", "Clover", "Rusty", "Ash", "Fern", "Pip", "Mink", "Soot", "Burr", "Thistle", "Moss"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Activity {
    Idle,
    Resting,
    Foraging,
}

#[derive(Clone, Debug)]
pub struct Animal {
    pub id: EntityId,
    pub name: String,
    pub species: Species,
    pub activity: Activity,
    pub home: Vec2,
    pub target: Option<Vec2>,
    pub wait: u32,
}

impl StateHash for Animal {
    fn hash_into(&self, h: &mut Hasher) {
        hash_fields!(h, self.id.0, self.species.code(), self.activity as u8, self.home, self.target);
    }
}

#[derive(Clone, Debug, Default)]
pub struct CrewState {
    pub animals: Vec<Animal>,
}

impl StateHash for CrewState {
    fn hash_into(&self, h: &mut Hasher) {
        hash_fields!(h, self.animals);
    }
}

impl CrewState {
    pub fn animal(&self, id: EntityId) -> Option<&Animal> {
        self.animals.iter().find(|a| a.id == id)
    }

    pub fn spawn(&mut self, shared: &mut sim::Shared, map: &MapData, species: Species, pos: Vec2) -> Option<EntityId> {
        let id = shared.ids.alloc();
        let name = NAMES[(shared.rng.next_u32() as usize) % NAMES.len()].to_string();
        let at = walkable_near(map, pos);
        let mut drv = Driver::one(shared.movers.world.clone(), species.data_id(), &name, id.0.into(), at).ok()?;
        drv.quiet = true;
        let z = drv.body.pos.z;
        let real = drv.pos();
        shared.bodies.insert(id, Body { z, ..Body::at(real, Vec2::new(1.0, 0.0)) });
        shared.movers.drivers.insert(id, drv);
        self.animals.push(Animal { id, name, species, activity: Activity::Idle, home: real, target: None, wait: 0 });
        Some(id)
    }
}

pub fn walkable_near(map: &MapData, p: Vec2) -> Vec2 {
    let clamped = Vec2::new(p.x.clamp(2.5, (map.width - 2.5).max(2.5)), p.y.clamp(2.5, (map.height - 2.5).max(2.5)));
    if !map.is_blocked(clamped) {
        return clamped;
    }
    for ring in 1..=14 {
        let r = ring as f32 * 0.75;
        for k in 0..12 {
            let a = k as f32 * std::f32::consts::TAU / 12.0;
            let q = Vec2::new(
                (clamped.x + a.cos() * r).clamp(2.5, (map.width - 2.5).max(2.5)),
                (clamped.y + a.sin() * r).clamp(2.5, (map.height - 2.5).max(2.5)),
            );
            if !map.is_blocked(q) {
                return q;
            }
        }
    }
    clamped
}

pub fn steer_toward(shared: &mut sim::Shared, id: EntityId, to: Vec2, run: bool) -> f32 {
    let Some(pos) = shared.bodies.get(&id).map(|b| b.pos) else { return 0.0 };
    let d = pos.dist(to);
    if d <= 0.55 {
        shared.movers.steer(id, Input::default());
        return d;
    }
    let input = shared.movers.drivers.get(&id).map(|dr| Movers::toward(dr, to, run, false)).unwrap_or_default();
    shared.movers.steer(id, input);
    d
}

pub fn step_wildlife(crew: &mut CrewState, shared: &mut sim::Shared, map: &MapData) {
    for i in 0..crew.animals.len() {
        let (id, home, target, wait) = {
            let a = &crew.animals[i];
            (a.id, a.home, a.target, a.wait)
        };
        if let Some(to) = target {
            let d = steer_toward(shared, id, to, false);
            if d <= 0.65 {
                let a = &mut crew.animals[i];
                a.target = None;
                a.wait = 60 + (shared.rng.next_u32() % 100);
                a.activity = if to.dist(home) <= 2.4 { Activity::Resting } else { Activity::Idle };
            }
        } else if wait > 0 {
            crew.animals[i].wait -= 1;
            shared.movers.steer(id, Input::default());
        } else {
            let ang = shared.rng.unit_f32() * std::f32::consts::TAU;
            let rad = 0.5 + shared.rng.unit_f32() * 7.5;
            let raw = Vec2::new(home.x + ang.cos() * rad, home.y + ang.sin() * rad);
            crew.animals[i].target = Some(walkable_near(map, raw));
            crew.animals[i].activity = Activity::Idle;
        }
    }
}

pub fn pick_species(rng: &mut Rng) -> Species {
    const POOL: [Species; 8] = [
        Species::Raccoon,
        Species::Squirrel,
        Species::Fox,
        Species::Possum,
        Species::Badger,
        Species::Opossum,
        Species::Marten,
        Species::Skunk,
    ];
    POOL[(rng.next_u32() as usize) % POOL.len()]
}
