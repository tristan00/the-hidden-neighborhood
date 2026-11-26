//! Crowd batching with level of detail. Anything numerous (the animals and people of a neighbourhood, a
//! stress test) is added to the [`Crowd`] by model id and place; the batcher decides how each is drawn:
//!
//! * **Near** (the `near_max` nearest within `near_range` of the camera): the full rigged model from the
//!   [`ModelRegistry`], animated by the animation interface. About sixteen draw calls each (a four-legged one has a thigh, shin and foot mesh per leg).
//! * **Merged** (everyone else): the model's baked rest-pose mesh, merged with its neighbours into one mesh per
//!   map cell. One draw call per cell in view, whatever the headcount. Meshes are rebuilt only for cells whose
//!   membership changed, and only when somebody crosses the near/merged line (with hysteresis).
//!
//! The cost of a crowd is therefore bounded by `near_max * 8 + cells in view`, not by its size.

use std::collections::{HashMap, HashSet};

use bevy::prelude::*;

use super::anim::LocoIntent;
use super::source::{ModelRegistry, SpawnCx};
use super::style::{MatRole, StyleRole};
use crate::camera::FollowCamera;

#[derive(Clone, Debug)]
pub struct CrowdMember {
    pub id: String,
    pub at: Transform,
    /// Length in metres (people: ignored, they keep their own height).
    pub size_m: f32,
}

#[derive(Resource)]
pub struct Crowd {
    pub members: Vec<CrowdMember>,
    pub near_range: f32,
    pub near_max: usize,
    /// Side of a merge cell, metres.
    pub cell_m: f32,
    near: HashMap<usize, Entity>,
    cells: HashMap<IVec2, (Entity, Vec<usize>)>,
    /// Set when members were added or changed.
    dirty: bool,
}

impl Default for Crowd {
    fn default() -> Self {
        Crowd { members: Vec::new(), near_range: 12.0, near_max: 3, cell_m: 64.0, near: HashMap::new(), cells: HashMap::new(), dirty: false }
    }
}

impl Crowd {
    /// Register a member. Returns its index.
    pub fn add(&mut self, id: &str, at: Transform, size_m: f32) -> usize {
        self.members.push(CrowdMember { id: id.to_string(), at, size_m });
        self.dirty = true;
        self.members.len() - 1
    }
    /// How many members are drawn as full rigs / as merged cells right now.
    pub fn counts(&self) -> (usize, usize) {
        (self.near.len(), self.cells.len())
    }
    fn cell_of(&self, p: Vec3) -> IVec2 {
        IVec2::new((p.x / self.cell_m).floor() as i32, (p.z / self.cell_m).floor() as i32)
    }
}

#[derive(Component)]
pub struct CrowdNear(pub usize);
#[derive(Component)]
pub struct CrowdCell(pub IVec2);

#[derive(Resource, Default)]
pub struct CrowdMat(Option<Handle<StandardMaterial>>);

/// Hysteresis: a near member stays near until it is this much farther than the range.
const KEEP: f32 = 1.25;

#[allow(clippy::too_many_arguments)]
pub fn update_crowd(
    mut commands: Commands,
    mut crowd: ResMut<Crowd>,
    mut reg: ResMut<ModelRegistry>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
    mut shared: Local<CrowdMat>,
    cam: Query<&Transform, With<FollowCamera>>,
    mut last_cam: Local<Option<Vec3>>,
) {
    if crowd.members.is_empty() {
        return;
    }
    let Ok(cam) = cam.single() else { return };
    let p = cam.translation;
    // Nothing to redo when neither the crowd nor the camera moved.
    if !crowd.dirty && last_cam.is_some_and(|l| l.distance_squared(p) < 0.01) {
        return;
    }
    *last_cam = Some(p);

    // Who is near now: nearest first, within range (kept a little longer once near).
    let mut by_dist: Vec<(f32, usize)> = crowd
        .members
        .iter()
        .enumerate()
        .map(|(i, m)| (m.at.translation.distance(p), i))
        .filter(|(d, i)| *d <= crowd.near_range * if crowd.near.contains_key(i) { KEEP } else { 1.0 })
        .collect();
    by_dist.sort_by(|a, b| a.0.total_cmp(&b.0));
    by_dist.truncate(crowd.near_max);
    let want_near: HashSet<usize> = by_dist.iter().map(|(_, i)| *i).collect();

    // Demote and promote.
    let gone: Vec<usize> = crowd.near.keys().copied().filter(|i| !want_near.contains(i)).collect();
    for i in gone {
        if let Some(e) = crowd.near.remove(&i) {
            commands.entity(e).despawn();
        }
    }
    for &i in &want_near {
        if crowd.near.contains_key(&i) {
            continue;
        }
        let m = crowd.members[i].clone();
        let mut cx = SpawnCx { commands: &mut commands, meshes: &mut meshes, mats: &mut mats };
        if let Some(e) = reg.spawn(&mut cx, &m.id, m.size_m, m.at, &format!("crowd {i}")) {
            commands.entity(e).insert((CrowdNear(i), LocoIntent::default()));
            crowd.near.insert(i, e);
        }
    }

    // Everyone else is merged, per cell. A near member that failed to spawn stays merged.
    let mut desired: HashMap<IVec2, Vec<usize>> = HashMap::new();
    for i in 0..crowd.members.len() {
        if !crowd.near.contains_key(&i) {
            desired.entry(crowd.cell_of(crowd.members[i].at.translation)).or_default().push(i);
        }
    }
    let stale: Vec<IVec2> = crowd.cells.keys().copied().filter(|c| !desired.contains_key(c)).collect();
    for c in stale {
        if let Some((e, _)) = crowd.cells.remove(&c) {
            commands.entity(e).despawn();
        }
    }
    let mat = shared
        .0
        .get_or_insert_with(|| mats.add(StandardMaterial { base_color: Color::WHITE, perceptual_roughness: 0.95, ..default() }))
        .clone();
    for (c, members) in desired {
        if crowd.cells.get(&c).is_some_and(|(_, old)| *old == members) {
            continue;
        }
        let mut merged: Option<Mesh> = None;
        for &i in &members {
            let m = &crowd.members[i];
            let (Some(base), Some(natural)) = (reg.baked(&m.id), reg.natural_size_m(&m.id)) else { continue };
            let scale = if m.id.starts_with("human:") || m.id.starts_with("person:") { 1.0 } else { m.size_m / natural };
            let placed = (*base).clone().transformed_by(m.at.with_scale(Vec3::splat(scale)));
            match merged.as_mut() {
                None => merged = Some(placed),
                Some(acc) => {
                    let _ = acc.merge(&placed);
                }
            }
        }
        if let Some((e, _)) = crowd.cells.remove(&c) {
            commands.entity(e).despawn();
        }
        if let Some(mesh) = merged {
            let e = commands
                .spawn((
                    CrowdCell(c),
                    StyleRole(MatRole::Creature),
                    Name::new(format!("crowd cell {},{}", c.x, c.y)),
                    Mesh3d(meshes.add(mesh)),
                    MeshMaterial3d(mat.clone()),
                    Transform::default(),
                ))
                .id();
            crowd.cells.insert(c, (e, members));
        }
    }
    crowd.dirty = false;
}
