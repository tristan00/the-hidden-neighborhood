pub mod bird;
mod birds;
mod eye;
mod fur;
pub mod limb;
mod mammals;
mod orb;
mod pelt;
pub mod quad;
mod sdf;

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use bevy::camera::visibility::{DynamicSkinnedMeshBounds, VisibilityRange};
use bevy::light::{NotShadowCaster, NotShadowReceiver};
use bevy::mesh::skinning::{SkinnedMesh, SkinnedMeshInverseBindposes};
use bevy::mesh::MeshCompressionArgs;
use bevy::prelude::*;

use crate::engine::gait::Skeleton;
use crate::engine::{MatRole, StyleRole};
use crate::models::{Build, Rig};

pub struct Joint {
    parent: i16,
    at: Vec3,
    rot: Quat,
}

pub struct Model {
    near: pelt::Sheet,
    coat: pelt::Sheet,
    air: Option<pelt::Sheet>,
    far: pelt::Sheet,
    wet: pelt::Sheet,
    joints: Vec<Joint>,
}

struct Cut {
    near: Mesh,
    coat: Mesh,
    air: Option<Mesh>,
    far: Mesh,
    wet: Mesh,
    joints: Vec<Joint>,
}

struct Worn {
    near: Handle<Mesh>,
    coat: Handle<Mesh>,
    air: Option<Handle<Mesh>>,
    far: Handle<Mesh>,
    wet: Handle<Mesh>,
    bind: Handle<SkinnedMeshInverseBindposes>,
    joints: Vec<Joint>,
}

#[derive(Resource)]
struct Wardrobe {
    fur: Handle<StandardMaterial>,
    eye: Handle<StandardMaterial>,
    worn: HashMap<String, Arc<Worn>>,
}

impl FromWorld for Wardrobe {
    fn from_world(world: &mut World) -> Wardrobe {
        world.init_resource::<Assets<SkinnedMeshInverseBindposes>>();
        let mut mats = world.resource_mut::<Assets<StandardMaterial>>();
        Wardrobe {
            fur: mats.add(StandardMaterial { perceptual_roughness: 0.95, reflectance: 0.18, cull_mode: None, ..default() }),
            eye: mats.add(StandardMaterial { perceptual_roughness: 0.15, reflectance: 0.12, ..default() }),
            worn: HashMap::new(),
        }
    }
}

#[derive(Clone, PartialEq)]
struct Order {
    id: String,
    build: Build,
    root: Entity,
    size: f32,
}

#[derive(Resource, Default)]
pub struct Nursery {
    waiting: Vec<Order>,
    growing: Vec<(String, Arc<OnceLock<Cut>>)>,
}

const GROWING_AT_ONCE: usize = 2;

pub fn skeleton(id: &str, b: Build) -> Option<Skeleton> {
    mammals::spec(id).map(|q| q.built(b).skeleton())
}

pub fn known(id: &str) -> bool {
    mammals::spec(id).is_some() || birds::spec(id).is_some()
}

fn key(id: &str, b: Build) -> String {
    format!("{id}:{b:?}")
}

fn cut(id: &str, b: Build) -> Cut {
    let m = match mammals::spec(id) {
        Some(q) => q.built(b).model(),
        None => birds::spec(id).expect("a known animal").built(b).model(),
    };
    let sew = |s: pelt::Sheet, small: bool| {
        let mut mesh = s.mesh();
        mesh.generate_skinned_mesh_bounds().expect("a skinned animal");
        if small {
            mesh.remove_attribute(Mesh::ATTRIBUTE_UV_0);
            mesh = mesh.compressed_mesh(&MeshCompressionArgs { compress_attributes: bevy::mesh::MeshAttributeCompressionFlags::empty(), ..MeshCompressionArgs::regular() }).unwrap_or_else(|e| e.0);
        }
        mesh
    };
    Cut { near: sew(m.near, true), coat: sew(m.coat, true), air: m.air.map(|s| sew(s, false)), far: sew(m.far, false), wet: sew(m.wet, false), joints: m.joints }
}

fn hang(world: &mut World, key: String, c: Cut) {
    let bind: Vec<Mat4> = c.joints.iter().map(|j| Mat4::from_rotation_translation(j.rot, j.at).inverse()).collect();
    let bind = world.resource_mut::<Assets<SkinnedMeshInverseBindposes>>().add(bind);
    let mut meshes = world.resource_mut::<Assets<Mesh>>();
    let mut add = |m: Mesh| meshes.add(m);
    let w = Worn { near: add(c.near), coat: add(c.coat), air: c.air.map(&mut add), far: add(c.far), wet: add(c.wet), bind, joints: c.joints };
    world.resource_mut::<Wardrobe>().worn.insert(key, Arc::new(w));
}

pub fn dress(world: &mut World, root: Entity, id: &str, build: Build, size: f32) {
    world.init_resource::<Wardrobe>();
    let key = key(id, build);
    let order = Order { id: id.to_string(), build, root, size };
    if !world.resource::<Wardrobe>().worn.contains_key(&key) {
        if let Some(mut nursery) = world.get_resource_mut::<Nursery>() {
            nursery.waiting.push(order);
            return;
        }
        let c = cut(id, build);
        hang(world, key, c);
    }
    wear(world, &order);
}

pub fn grow(world: &mut World) {
    let mut nursery = world.remove_resource::<Nursery>().expect("the nursery");
    nursery.growing.retain_mut(|(key, slot)| match Arc::get_mut(slot).and_then(|s| s.take()) {
        Some(c) => {
            hang(world, key.clone(), c);
            false
        }
        None => true,
    });
    nursery.waiting.retain(|o| {
        let key = key(&o.id, o.build);
        if world.resource::<Wardrobe>().worn.contains_key(&key) {
            wear(world, o);
            return false;
        }
        if nursery.growing.len() < GROWING_AT_ONCE && nursery.growing.iter().all(|g| g.0 != key) {
            let slot = Arc::new(OnceLock::new());
            nursery.growing.push((key, slot.clone()));
            let o = o.clone();
            std::thread::spawn(move || slot.set(cut(&o.id, o.build)));
        }
        true
    });
    world.insert_resource(nursery);
}

pub fn expecting(nursery: Res<Nursery>) -> bool {
    !nursery.waiting.is_empty() || !nursery.growing.is_empty()
}

const NEAR_LENGTHS: f32 = 11.0;

fn wear(world: &mut World, o: &Order) {
    if world.get_entity(o.root).is_err() {
        return;
    }
    let (w, fur, eye) = {
        let r = world.resource::<Wardrobe>();
        (r.worn[&key(&o.id, o.build)].clone(), r.fur.clone(), r.eye.clone())
    };
    let body = world.spawn((Transform::default(), Visibility::default(), ChildOf(o.root))).id();
    let mut bones: Vec<Entity> = Vec::new();
    for j in &w.joints {
        let (parent, base) = match j.parent {
            -1 => (body, Transform::IDENTITY),
            p => (bones[p as usize], Transform::from_translation(w.joints[p as usize].at).with_rotation(w.joints[p as usize].rot)),
        };
        let back = base.rotation.inverse();
        bones.push(world.spawn((Transform::from_translation(back * (j.at - base.translation)).with_rotation(back * j.rot), Visibility::default(), ChildOf(parent))).id());
    }
    let near = VisibilityRange::abrupt(0.0, NEAR_LENGTHS * o.size);
    let far = VisibilityRange::abrupt(NEAR_LENGTHS * o.size, f32::INFINITY);
    let skin = SkinnedMesh { inverse_bindposes: w.bind.clone(), joints: bones.clone() };
    let worn = |mesh: &Handle<Mesh>, mat: &Handle<StandardMaterial>, role| (Mesh3d(mesh.clone()), MeshMaterial3d(mat.clone()), StyleRole(role), skin.clone(), DynamicSkinnedMeshBounds, Transform::default(), ChildOf(body));
    world.spawn((worn(&w.near, &fur, MatRole::Creature), near.clone()));
    world.spawn((worn(&w.coat, &fur, MatRole::Creature), near.clone(), NotShadowCaster));
    world.spawn((worn(&w.far, &fur, MatRole::Creature), far));
    world.spawn((worn(&w.wet, &eye, MatRole::Eye), near, NotShadowCaster, NotShadowReceiver));
    let air = w.air.as_ref().map(|m| world.spawn((worn(m, &fur, MatRole::Creature), Visibility::Hidden)).id());
    let quad = mammals::spec(&o.id).map(|q| q.built(o.build));
    let tail = quad.as_ref().map(|q| q.links()).unwrap_or_default();
    let skeleton = quad.map(|q| q.skeleton());
    world.entity_mut(o.root).insert(Rig { body: Some(body), bones, air, tail, skeleton, ..default() });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::source::{bake_by_spawning, spawn_in_scratch, IndividualSource, ModelSource, ProceduralSource, CREATURE_DRAW_CALLS};
    use bevy::mesh::VertexAttributeValues;

    #[test]
    fn animal_meshes_are_finite_bound_and_within_budget() {
        for (source, id) in [(&ProceduralSource as &dyn ModelSource, "pet:labrador"), (&ProceduralSource, "rock_pigeon"), (&IndividualSource, "animal:raccoon:9:juvenile")] {
            let (mut world, root) = spawn_in_scratch(source, id, 1.0).unwrap();
            assert!(!world.get::<Rig>(root).unwrap().bones.is_empty());
            let global = |world: &World, mut e: Entity| {
                let mut m = world.get::<Transform>(e).unwrap().to_matrix();
                while let Some(p) = world.get::<ChildOf>(e) {
                    e = p.parent();
                    m = world.get::<Transform>(e).unwrap().to_matrix() * m;
                }
                m
            };
            let mut worn = world.query::<(Entity, &Mesh3d, &SkinnedMesh, Option<&VisibilityRange>, Option<&Visibility>)>();
            let drawn = worn.iter(&world).filter(|w| w.4 != Some(&Visibility::Hidden) && w.3.is_some_and(|r| r.start_margin.start == 0.0)).count();
            assert!(drawn <= CREATURE_DRAW_CALLS);
            for (e, mesh, skin, range, _) in worn.iter(&world) {
                let mesh = world.resource::<Assets<Mesh>>().get(&mesh.0).unwrap();
                let positions = mesh.attribute(Mesh::ATTRIBUTE_POSITION).unwrap().as_float3().unwrap();
                let budget = if range.is_some_and(|r| r.start_margin.start > 0.0) { 28_000 } else { 420_000 };
                assert!(!positions.is_empty() && positions.len() < budget, "{id}: {}", positions.len());
                assert!(positions.iter().flatten().all(|v| v.is_finite() && v.abs() < 5.0));
                assert!(mesh.attribute(Mesh::ATTRIBUTE_NORMAL).unwrap().as_float3().unwrap().iter().all(|n| (Vec3::from(*n).length() - 1.0).abs() < 0.01));
                assert!(mesh.indices().unwrap().iter().all(|i| i < positions.len()));
                let weights = match mesh.attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT).expect("weights") {
                    VertexAttributeValues::Float32x4(w) => w.clone(),
                    VertexAttributeValues::Unorm16x4(w) => w.iter().map(|w| w.map(|v| v as f32 / 65535.0)).collect(),
                    _ => panic!("{id}: odd weights"),
                };
                assert!(weights.len() == positions.len() && weights.iter().all(|w| (w.iter().sum::<f32>() - 1.0).abs() < 1e-3));
                let poses = world.resource::<Assets<SkinnedMeshInverseBindposes>>().get(&skin.inverse_bindposes).unwrap();
                for (joint, inverse) in skin.joints.iter().zip(poses.iter()) {
                    assert!((global(&world, *joint) * *inverse).abs_diff_eq(global(&world, e), 1e-4), "{id}");
                }
            }
        }
        let baked = bake_by_spawning(&ProceduralSource, "house_sparrow").unwrap();
        assert!(baked.attribute(Mesh::ATTRIBUTE_JOINT_INDEX).is_none() && baked.count_vertices() < 24_000);
    }
}
