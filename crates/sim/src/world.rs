
use std::collections::BTreeMap;
use std::sync::Arc;

use crate::clock::Clock;
use crate::core::hash::Hasher;
use crate::core::ids::{EntityId, IdGen};
use crate::core::rng::Rng;
use crate::core::Event;
use crate::humans::HumansState;
use crate::map::{MapData, Solid, Vec2};
use crate::motion::{Around, Driver, Input, Layer, Mode, Other, World3D, TICK};
use crate::species::{Species, SpeciesState};

#[derive(Clone, Debug, PartialEq)]
pub struct Body {
    pub pos: Vec2,
    pub heading: Vec2,
    pub z: f32,
}

impl Body {
    pub fn at(pos: Vec2, heading: Vec2) -> Body {
        Body { pos, heading, z: 0.0 }
    }
}

pub const MOTION_SUBSTEPS: u32 = 3;

#[derive(Clone)]
pub struct Movers {
    pub world: Arc<World3D>,
    pub drivers: BTreeMap<EntityId, Driver>,
    inputs: BTreeMap<EntityId, [Input; MOTION_SUBSTEPS as usize]>,
    parked: BTreeMap<EntityId, bool>,
    pub seated: Vec<Other>,
    pub fixed: Arc<Layer>,
    fixed_key: u64,
    moving: Arc<Layer>,
}

impl std::fmt::Debug for Movers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Movers({} drivers)", self.drivers.len())
    }
}

impl Movers {
    pub fn new(map: &MapData) -> Movers {
        Movers { world: Arc::new(World3D::build(map)), drivers: BTreeMap::new(), inputs: BTreeMap::new(), parked: BTreeMap::new(), seated: Vec::new(), fixed: Default::default(), fixed_key: 0, moving: Default::default() }
    }

    pub fn steer(&mut self, id: EntityId, input: Input) {
        let held = Input { jump: false, ..input };
        self.drive(id, [input, held, held]);
    }

    pub fn drive(&mut self, id: EntityId, inputs: [Input; MOTION_SUBSTEPS as usize]) {
        self.inputs.insert(id, inputs);
    }

    pub fn input(&self, id: EntityId) -> Option<Input> {
        self.inputs.get(&id).map(|i| i[0])
    }

    pub fn park(&mut self, id: EntityId) {
        self.parked.insert(id, true);
    }

    pub fn is_parked(&self, id: EntityId) -> bool {
        self.parked.get(&id).copied().unwrap_or(false)
    }

    pub fn place(&mut self, id: EntityId, at: Vec2) -> Result<Vec2, String> {
        self.parked.remove(&id);
        let around = self.around();
        let d = self.drivers.get_mut(&id).ok_or_else(|| format!("no body for entity {}", id.0))?;
        d.around = around;
        if d.teleport(at).is_err() {
            self.parked.insert(id, true);
            return Err(format!("entity {}: nowhere to stand near ({:.1}, {:.1})", id.0, at.x, at.y));
        }
        Ok(d.pos())
    }

    pub fn set_fixed(&mut self, key: u64, solids: impl FnOnce() -> Vec<Solid>) {
        if key != self.fixed_key {
            self.fixed_key = key;
            self.fixed = Arc::new(Layer::new(solids()));
        }
    }

    pub fn set_moving(&mut self, solids: Vec<Solid>) {
        self.moving = Arc::new(Layer::new(solids));
    }

    fn around(&self) -> Arc<Around> {
        let moving = self.drivers.iter().filter(|(id, _)| !self.is_parked(**id)).map(|(id, d)| {
            let o = d.other();
            Other { id: id.0, at: crate::motion::Vec3::new(o.at.x + d.vel.x * TICK, o.at.y + d.vel.y * TICK, o.at.z), ..o }
        });
        Arc::new(Around::new(moving.chain(self.seated.iter().copied()).collect(), [self.fixed.clone(), self.moving.clone()]))
    }

    pub fn step(&mut self, bodies: &mut BTreeMap<EntityId, Body>) {
        let inputs = std::mem::take(&mut self.inputs);
        for k in 0..MOTION_SUBSTEPS as usize {
            let around = self.around();
            for (id, d) in self.drivers.iter_mut().filter(|(id, _)| !self.parked.get(id).copied().unwrap_or(false)) {
                d.me = id.0;
                d.around = around.clone();
                d.tick(inputs.get(id).copied().unwrap_or_default()[k], TICK);
            }
        }
        for (id, d) in &mut self.drivers {
            d.take_new_lines();
            d.look_dir = None;
            if let Some(b) = bodies.get_mut(id).filter(|_| !self.parked.get(id).copied().unwrap_or(false)) {
                b.pos = d.pos();
                b.z = d.body.pos.z;
                b.heading = Vec2::new(d.body.heading.cos(), d.body.heading.sin());
            }
        }
    }

    pub fn gap(&self, a: EntityId, b: EntityId) -> Option<f32> {
        let (x, y) = (self.drivers.get(&a)?.other(), self.drivers.get(&b)?.other());
        let (nose, tail) = x.ends();
        Some(y.gap(nose, tail).d - x.fit.r)
    }

    pub fn in_road(&self, from: Vec2, dir: Vec2, half: f32, reach: f32) -> Option<f32> {
        let ahead = |o: &Other| {
            let d = Vec2::new(o.at.x, o.at.y) - from;
            let (s, l) = (d.dot(dir), dir.cross(d));
            (s > 0.0 && l.abs() < half + o.fit.r + 0.1).then_some(s - o.fit.r - o.fit.ahead)
        };
        self.drivers.iter().filter(|(id, _)| !self.is_parked(**id)).filter_map(|(_, d)| ahead(&d.other())).filter(|s| *s < reach).min_by(f32::total_cmp)
    }

    pub fn toward(d: &Driver, to: Vec2, run: bool, sneak: bool) -> Input {
        d.toward(to, run, sneak, TICK * MOTION_SUBSTEPS as f32)
    }

    pub fn impulse(&mut self, id: EntityId, dir: Vec2, speed: f32, lift: f32) {
        if !self.is_parked(id) {
            if let Some(d) = self.drivers.get_mut(&id) {
                d.impulse(dir, speed, lift);
            }
        }
    }

    pub fn face(&mut self, id: EntityId, dir: Vec2, dt: f32) {
        if let Some(d) = self.drivers.get_mut(&id) {
            d.face_dir(dir, dt);
        }
    }
}

#[derive(Clone, Debug)]
pub struct Shared {
    pub tick: u64,
    pub rng: Rng,
    pub ids: IdGen,
    pub clock: Clock,
    pub species: Species,
    pub player: EntityId,
    pub bodies: BTreeMap<EntityId, Body>,
    pub movers: Movers,
    pub journal: Vec<Event>,
}

#[derive(Clone, Debug)]
pub struct Modules {
    pub species: SpeciesState,
    pub humans: HumansState,
}

#[derive(Clone, Debug)]
pub struct World {
    pub shared: Shared,
    pub modules: Modules,
}

impl World {
    pub fn new(seed: u64, species: Species, map: &MapData, clock: Clock) -> Result<World, String> {
        let mut ids = IdGen::new();
        let player = ids.alloc();
        let mut bodies = BTreeMap::new();
        let mut movers = Movers::new(map);
        let mut driver = Driver::one(movers.world.clone(), species.data_id(), "you", 1, map.spawn)?;
        driver.quiet = true;
        bodies.insert(player, Body { z: driver.body.pos.z, ..Body::at(driver.pos(), Vec2::new(0.0, 1.0)) });
        movers.drivers.insert(player, driver);
        Ok(World {
            shared: Shared { tick: 0, rng: Rng::new(seed), ids, clock, species, player, bodies, movers, journal: Vec::new() },
            modules: Modules { species: SpeciesState { player_species: species }, humans: Default::default() },
        })
    }

    pub fn state_hash(&self) -> u64 {
        let mut h = Hasher::new();
        let s = &self.shared;
        h.write_u64(s.tick);
        h.write_hash(&s.rng);
        h.write_hash(&s.ids);
        h.write_hash(&s.clock);
        h.write_u8(s.species.code());
        h.write_hash(&s.player);
        h.write_map(&s.bodies, |h, id, b| {
            h.write_hash(id);
            h.write_vec2(b.pos);
            h.write_vec2(b.heading);
            h.write_f32(b.z);
        });
        h.write_map(&s.movers.drivers, |h, id, d| {
            h.write_hash(id);
            h.write_hash(&[d.body.pos.x, d.body.pos.y, d.body.pos.z, d.body.heading, d.vel.x, d.vel.y]);
            h.write_u8(match d.body.mode { Mode::Ground => 0, Mode::Climbing { .. } => 1, Mode::Airborne { .. } => 2, _ => 3 });
            h.write_bool(s.movers.is_parked(*id));
        });
        h.write_usize(s.journal.len());
        h.write_hash(&self.modules.species);
        h.write_hash(&self.modules.humans);
        h.finish()
    }
}
