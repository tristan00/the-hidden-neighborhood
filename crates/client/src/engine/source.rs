
use std::collections::HashMap;
use std::sync::Arc;

use bevy::prelude::*;

use super::style::{MatRole, StyleRole};
use crate::models::{self, Build, Human, ModelKind, Pet};

pub struct SpawnCx<'a, 'w, 's> {
    pub commands: &'a mut Commands<'w, 's>,
    pub meshes: &'a mut Assets<Mesh>,
    pub mats: &'a mut Assets<StandardMaterial>,
}

pub trait ModelSource: Send + Sync + 'static {
    fn name(&self) -> &str;
    fn has(&self, id: &str) -> bool;
    fn natural_size_m(&self, id: &str) -> Option<f32>;
    fn spawn(&self, cx: &mut SpawnCx, id: &str, size_m: f32, at: Transform, name: &str) -> Option<Entity>;
    fn baked(&self, _id: &str) -> Option<Mesh> {
        None
    }
}

#[derive(Resource)]
pub struct ModelRegistry {
    sources: Vec<Box<dyn ModelSource>>,
    baked: HashMap<String, Option<Arc<Mesh>>>,
}

impl Default for ModelRegistry {
    fn default() -> Self {
        let mut r = ModelRegistry { sources: Vec::new(), baked: HashMap::new() };
        r.register(Box::new(ProceduralSource));
        r.register(Box::new(IndividualSource));
        r
    }
}

impl ModelRegistry {
    pub fn register(&mut self, source: Box<dyn ModelSource>) {
        self.sources.push(source);
        self.baked.clear();
    }
    fn source_for(&self, id: &str) -> Option<&dyn ModelSource> {
        self.sources.iter().rev().find(|s| s.has(id)).map(|s| s.as_ref())
    }

    pub fn has(&self, id: &str) -> bool {
        self.source_for(id).is_some()
    }
    pub fn source_name(&self, id: &str) -> Option<&str> {
        self.source_for(id).map(|s| s.name())
    }
    pub fn natural_size_m(&self, id: &str) -> Option<f32> {
        self.source_for(id)?.natural_size_m(id)
    }
    pub fn spawn(&self, cx: &mut SpawnCx, id: &str, size_m: f32, at: Transform, name: &str) -> Option<Entity> {
        self.source_for(id)?.spawn(cx, id, size_m, at, name)
    }
    pub fn baked(&mut self, id: &str) -> Option<Arc<Mesh>> {
        if let Some(b) = self.baked.get(id) {
            return b.clone();
        }
        let made = self.source_for(id).and_then(|s| s.baked(id).or_else(|| bake_by_spawning(s, id))).map(Arc::new);
        self.baked.insert(id.to_string(), made.clone());
        made
    }
}

pub(crate) fn spawn_in_scratch(source: &dyn ModelSource, id: &str, size: f32) -> Option<(World, Entity)> {
    let mut world = World::new();
    world.insert_resource(Assets::<Mesh>::default());
    world.insert_resource(Assets::<StandardMaterial>::default());
    let root = {
        let mut meshes = world.remove_resource::<Assets<Mesh>>()?;
        let mut mats = world.remove_resource::<Assets<StandardMaterial>>()?;
        let mut queue = bevy::ecs::world::CommandQueue::default();
        let root = {
            let mut commands = Commands::new(&mut queue, &world);
            let mut cx = SpawnCx { commands: &mut commands, meshes: &mut meshes, mats: &mut mats };
            source.spawn(&mut cx, id, size, Transform::IDENTITY, "bake")?
        };
        queue.apply(&mut world);
        world.insert_resource(meshes);
        world.insert_resource(mats);
        root
    };
    Some((world, root))
}

pub fn bake_by_spawning(source: &dyn ModelSource, id: &str) -> Option<Mesh> {
    bake_sized(source, id, source.natural_size_m(id)?)
}

pub fn bake_sized(source: &dyn ModelSource, id: &str, size: f32) -> Option<Mesh> {
    let (mut world, root) = spawn_in_scratch(source, id, size)?;
    let mut out: Option<Mesh> = None;
    let mut q = world.query::<(Entity, &Mesh3d, &MeshMaterial3d<StandardMaterial>)>();
    let found: Vec<(Entity, Handle<Mesh>, Handle<StandardMaterial>)> =
        q.iter(&world).map(|(e, m, mat)| (e, m.0.clone(), mat.0.clone())).collect();
    for (e, mesh, mat) in found {
        let emissive = world.resource::<Assets<StandardMaterial>>().get(&mat).is_some_and(|m| m.emissive != LinearRgba::BLACK);
        if emissive {
            continue;
        }
        let Some(mut m) = world.resource::<Assets<Mesh>>().get(&mesh).cloned() else { continue };
        m.remove_attribute(Mesh::ATTRIBUTE_JOINT_INDEX);
        m.remove_attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT);
        let placed = m.transformed_by(global_transform(&world, e, root));
        match out.as_mut() {
            None => out = Some(placed),
            Some(acc) => {
                let _ = acc.merge(&placed);
            }
        }
    }
    out
}

fn global_transform(world: &World, mut e: Entity, root: Entity) -> Transform {
    let mut t = Transform::IDENTITY;
    loop {
        let local = world.get::<Transform>(e).copied().unwrap_or_default();
        t = Transform::from_matrix(local.to_matrix() * t.to_matrix());
        if e == root {
            return t;
        }
        match world.get::<ChildOf>(e) {
            Some(p) => e = p.parent(),
            None => return t,
        }
    }
}

pub struct ProceduralSource;

fn kind_of(id: &str) -> Option<ModelKind<'_>> {
    if let Some(rest) = id.strip_prefix("person:") {
        let mut it = rest.split(':').map(|v| v.parse::<u32>().ok());
        let (Some(Some(look)), Some(Some(age)), Some(Some(cm))) = (it.next(), it.next(), it.next()) else { return None };
        return Some(ModelKind::Person { look, age: age.min(120) as u8, height_cm: cm.clamp(80, 220) as u16 });
    }
    if let Some(l) = id.strip_prefix("human:") {
        return Human::ALL.into_iter().find(|h| h.label().replace(' ', "-") == l).map(ModelKind::Human);
    }
    if let Some(l) = id.strip_prefix("pet:") {
        return Pet::ALL.into_iter().find(|p| p.label().replace(' ', "-") == l).map(ModelKind::Pet);
    }
    models::species_has_model(id).then_some(ModelKind::Species(id))
}

impl ModelSource for ProceduralSource {
    fn name(&self) -> &str {
        "procedural"
    }
    fn has(&self, id: &str) -> bool {
        kind_of(id).is_some()
    }
    fn natural_size_m(&self, id: &str) -> Option<f32> {
        let kind = kind_of(id)?;
        let len = match kind {
            ModelKind::Species(s) => Some(models::species_length_m(s) * 100.0),
            _ => None,
        };
        Some(models::model_size_m(kind, len))
    }
    fn spawn(&self, cx: &mut SpawnCx, id: &str, size_m: f32, at: Transform, name: &str) -> Option<Entity> {
        models::spawn_model(cx.commands, cx.meshes, cx.mats, kind_of(id)?, size_m, at, name)
    }
}

pub const CREATURE_DRAW_CALLS: usize = 16;

pub struct IndividualSource;

fn parse_individual(id: &str) -> Option<(&str, Build)> {
    let rest = id.strip_prefix("animal:")?;
    let mut it = rest.split(':');
    let (species, bcs, age) = (it.next()?, it.next()?, it.next()?);
    if it.next().is_some() || !models::species_has_model(species) {
        return None;
    }
    let bcs: u8 = bcs.parse().ok().filter(|b| (1..=9).contains(b))?;
    let youth = match age {
        "juvenile" => 1.0,
        "subadult" => 0.4,
        "adult" | "old" => 0.0,
        _ => return None,
    };
    Some((species, Build::of(bcs, youth)))
}

pub fn parse_individual_id(id: &str) -> Option<(&str, Build)> {
    parse_individual(id)
}

pub fn individual_model_id(who: &sim::motion::Individual) -> String {
    let age = match who.age {
        sim::motion::AgeStage::Juvenile => "juvenile",
        sim::motion::AgeStage::Subadult => "subadult",
        sim::motion::AgeStage::Adult => "adult",
        sim::motion::AgeStage::Old => "old",
    };
    format!("animal:{}:{}:{}", who.species, who.bcs, age)
}

impl ModelSource for IndividualSource {
    fn name(&self) -> &str {
        "individual"
    }
    fn has(&self, id: &str) -> bool {
        parse_individual(id).is_some()
    }
    fn natural_size_m(&self, id: &str) -> Option<f32> {
        parse_individual(id).map(|(s, _)| models::species_length_m(s))
    }
    fn spawn(&self, cx: &mut SpawnCx, id: &str, size_m: f32, at: Transform, name: &str) -> Option<Entity> {
        let (species, build) = parse_individual(id)?;
        models::spawn_model(cx.commands, cx.meshes, cx.mats, ModelKind::Built(species, build), size_m, at, name)
    }
}

pub fn role(r: MatRole) -> StyleRole {
    StyleRole(r)
}
