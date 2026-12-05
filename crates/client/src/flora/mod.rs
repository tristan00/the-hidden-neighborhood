pub mod grass;
pub mod leaves;
pub mod plant;
pub mod sprig;
pub mod tree;

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use bevy::tasks::{block_on, poll_once, AsyncComputeTaskPool, Task};

use crate::camera::FollowCamera;
use leaves::{LeafGeo, LeafMaterial, Lod};
use tree::Key;

#[derive(Clone, Copy)]
pub struct Stand {
    pub key: Key,
    pub at: Vec3,
    pub yaw: f32,
    pub scale: Vec3,
    pub foot: Vec2,
    pub far: bool,
}

impl Stand {
    pub fn pose(&self, origin: Vec3) -> Transform {
        Transform { translation: self.at - origin, rotation: Quat::from_rotation_y(self.yaw), scale: self.scale }
    }
}

const CELL: f32 = 30.0;
const FAR_CELL: [f32; 2] = [150.0, 420.0];
const NEAR_END: f32 = 48.0;
const MID_END: f32 = 135.0;
const HALF: f32 = CELL * 0.71;
const BUILDS: usize = 6;
const STEP: f32 = 18.0;

type Distant = Arc<BTreeMap<Key, (LeafGeo, LeafGeo)>>;

enum Grown {
    Bare,
    Busy(Task<Option<Mesh>>),
    Ready(Option<Handle<Mesh>>),
}

impl Grown {
    fn poll(&mut self, meshes: &mut Assets<Mesh>, room: &mut usize) -> bool {
        let Grown::Busy(t) = self else { return false };
        if *room == 0 {
            return false;
        }
        let Some(m) = block_on(poll_once(t)) else { return false };
        *self = Grown::Ready(m.map(|m| meshes.add(m)));
        *room -= 1;
        true
    }

    fn busy(&self) -> bool {
        matches!(self, Grown::Busy(_))
    }
}

struct Plot {
    stands: Arc<Vec<Stand>>,
    grown: [Grown; 2],
    shown: [Option<Entity>; 2],
}

struct Tree {
    stand: Stand,
    shown: Option<Entity>,
}

#[derive(Resource)]
pub struct Grove {
    distant: Distant,
    models: BTreeMap<Key, Grown>,
    plots: BTreeMap<(i32, i32), Plot>,
    trees: Vec<Tree>,
    leaf: Handle<LeafMaterial>,
}

impl Grove {
    pub fn settled(&self, mats: &Assets<LeafMaterial>) -> bool {
        let busy = self.models.values().any(Grown::busy) || self.plots.values().flat_map(|c| &c.grown).any(Grown::busy);
        !busy && mats.get(&self.leaf).is_none_or(|m| m.extension.reach.x >= NEAR_END - 1.0 && m.extension.reach.y >= MID_END - 1.0)
    }
}

#[derive(Resource, Default)]
pub struct TendState {
    was: Vec3,
    clear: f32,
    held: f32,
}

fn cell_of(p: Vec3, size: f32) -> (i32, i32) {
    ((p.x / size).floor() as i32, (p.z / size).floor() as i32)
}

fn middle((x, z): (i32, i32), size: f32) -> Vec3 {
    Vec3::new((x as f32 + 0.5) * size, 0.0, (z as f32 + 0.5) * size)
}

fn small(key: &Key) -> bool {
    key.dims().0 < 4.0
}

fn hash3(p: Vec3) -> f32 {
    let q = (p * 4.0).floor().as_ivec3() + IVec3::splat(65536);
    let mut h = (q.x as u32).wrapping_mul(1597334677) ^ (q.y as u32).wrapping_mul(3812015801) ^ (q.z as u32).wrapping_mul(2798796415);
    h = (h ^ (h >> 15)).wrapping_mul(2246822519);
    h ^= h >> 13;
    h as f32 / u32::MAX as f32
}

fn tone(s: &Stand) -> Vec3 {
    let at = s.at;
    if s.key.look.hedge() {
        return Vec3::ONE;
    }
    Vec3::new(0.88, 0.9, 0.86).lerp(Vec3::new(1.16, 1.06, 0.96), hash3(at)) * (0.9 + 0.2 * hash3(at.zyx() + 3.7))
}

pub struct Planted {
    distant: Distant,
    plots: BTreeMap<(i32, i32), Plot>,
    trees: Vec<Tree>,
    far: Vec<(Vec3, Mesh)>,
}

pub fn plant(stands: &[Stand]) -> Planted {
    let keys: Vec<Key> = stands.iter().map(|s| s.key).collect::<BTreeSet<_>>().into_iter().collect();
    let workers = std::thread::available_parallelism().map_or(8, |v| v.get()).min(keys.len().max(1));
    let next = std::sync::atomic::AtomicUsize::new(0);
    let distant: BTreeMap<Key, (LeafGeo, LeafGeo)> = std::thread::scope(|s| {
        let runs: Vec<_> = (0..workers).map(|_| {
            s.spawn(|| {
                let mut out = Vec::new();
                while let Some(k) = keys.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
                    let m = tree::model(*k);
                    out.push((*k, (m.mid, m.far)));
                }
                out
            })
        }).collect();
        runs.into_iter().flat_map(|r| r.join().expect("tree models")).collect()
    });
    let mut cells: BTreeMap<(i32, i32), Vec<Stand>> = BTreeMap::new();
    let mut far_groups: BTreeMap<((i32, i32), bool), Vec<Stand>> = BTreeMap::new();
    for &s in stands {
        let at = cell_of(s.at, FAR_CELL[s.far as usize]);
        far_groups.entry((at, s.far)).or_default().push(s);
        if !s.far {
            cells.entry(cell_of(s.at, CELL)).or_default().push(s);
        }
    }
    let far_items: Vec<_> = far_groups.into_iter().collect();
    let built_far = sim::par::map(&far_items, |&((at, always), ref group)| {
        let origin = middle(at, FAR_CELL[always as usize]);
        let mut l = LeafGeo::default();
        for s in group {
            l.plant(&distant[&s.key].1, &s.pose(origin), tone(s));
            plant::trunk(&mut l, s, origin, 4);
        }
        let tris = l.triangles();
        (origin, l.into_lod(if always { Lod::Always } else { Lod::Far }), tris)
    });
    let far_tris: usize = built_far.iter().map(|(_, _, t)| *t).sum();
    let trees: Vec<Tree> = stands.iter().filter(|s| !s.far && !small(&s.key)).map(|s| Tree { stand: *s, shown: None }).collect();
    println!("flora: {} plants ({} trees) from {} models, {far_tris} distant triangles", stands.len(), trees.len(), keys.len());
    let plots = cells.into_iter().map(|(at, stands)| (at, Plot { stands: Arc::new(stands), grown: [Grown::Bare, Grown::Bare], shown: [None; 2] })).collect();
    let far = built_far.into_iter().map(|(at, m, _)| (at, m)).collect();
    Planted { distant: Arc::new(distant), plots, trees, far }
}

pub fn spawn(commands: &mut Commands, meshes: &mut Assets<Mesh>, leaf: &Handle<LeafMaterial>, planted: Planted) {
    let Planted { distant, plots, trees, far } = planted;
    for (at, mesh) in far {
        commands.spawn((Mesh3d(meshes.add(mesh)), MeshMaterial3d(leaf.clone()), Transform::from_translation(at), NotShadowCaster));
    }
    commands.insert_resource(Grove { distant, models: BTreeMap::new(), plots, trees, leaf: leaf.clone() });
    commands.insert_resource(TendState::default());
}

fn raise<'a>(stands: &[Stand], at: Vec3, lod: Lod, model: impl Fn(Key) -> Option<Cow<'a, LeafGeo>>) -> Option<Mesh> {
    let mut l = LeafGeo::default();
    let mut seen: BTreeMap<Key, Option<Cow<LeafGeo>>> = BTreeMap::new();
    for s in stands {
        if let Some(m) = seen.entry(s.key).or_insert_with(|| model(s.key)) {
            l.plant(m, &s.pose(at), tone(s));
        }
        plant::trunk(&mut l, s, at, if lod == Lod::Mid { 6 } else { ((s.foot.x * 90.0) as usize).clamp(16, 28) });
    }
    (!l.is_empty()).then(|| l.into_lod(lod))
}

pub fn tend(mut commands: Commands, time: Res<Time<Real>>, (mut meshes, mut mats): (ResMut<Assets<Mesh>>, ResMut<Assets<LeafMaterial>>), mut grove: ResMut<Grove>, cam: Query<&GlobalTransform, With<FollowCamera>>, mut state: ResMut<TendState>) {
    let Ok(cam) = cam.single() else { return };
    let p = cam.translation();
    let Grove { distant, models, plots, trees, leaf } = &mut *grove;
    let pool = AsyncComputeTaskPool::get();
    let mut busy = models.values().chain(plots.values().flat_map(|c| &c.grown)).filter(|g| g.busy()).count();
    let Some(shown) = mats.get(&*leaf).map(|m| m.extension.reach) else { return };
    let (mut done, mut room) = (false, if shown.y < 70.0 { 4 } else { 1 });
    for m in models.values_mut() {
        done |= m.poll(&mut meshes, &mut room);
    }
    let mut round: Vec<(f32, Vec3, &mut Plot)> = plots.iter_mut().map(|(at, c)| (middle(*at, CELL).xz().distance(p.xz()), middle(*at, CELL), c)).filter(|(d, _, c)| *d < MID_END + HALF + 12.0 || c.grown.iter().any(|g| !matches!(g, Grown::Bare))).collect();
    round.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut edge = Vec2::new(NEAR_END, MID_END);
    for (d, here, c) in round {
        for (k, reach) in [NEAR_END + HALF, MID_END + HALF].into_iter().enumerate() {
            let grown = &mut c.grown[k];
            done |= grown.poll(&mut meshes, &mut room);
            if matches!(grown, Grown::Bare) && d < reach + 12.0 && busy < if shown.y < 70.0 { BUILDS * 2 } else { BUILDS } {
                busy += 1;
                let (stands, distant) = (c.stands.clone(), distant.clone());
                *grown = Grown::Busy(pool.spawn(async move {
                    if k == 0 { raise(&stands, here, Lod::Plot, |key| small(&key).then(|| Cow::Owned(tree::model(key).near))) } else { raise(&stands, here, Lod::Mid, |key| Some(Cow::Borrowed(&distant[&key].0))) }
                }));
            }
            if d > reach + 24.0 && matches!(grown, Grown::Ready(_)) {
                *grown = Grown::Bare;
            }
            if !matches!(grown, Grown::Ready(_)) {
                edge[k] = edge[k].min(d - HALF);
            }
            let wanted = match grown {
                Grown::Ready(Some(m)) if d < reach => Some(m.clone()),
                _ => None,
            };
            match (wanted, c.shown[k]) {
                (Some(m), None) => {
                    c.shown[k] = Some(commands.spawn((Mesh3d(m), MeshMaterial3d(leaf.clone()), Transform::from_translation(here))).id());
                }
                (None, Some(e)) => {
                    commands.entity(e).despawn();
                    c.shown[k] = None;
                }
                _ => {}
            }
        }
    }
    if done || state.was.distance(p) > 1.0 {
        state.was = p;
        state.clear = tend_trees(&mut commands, models, trees, leaf, p);
    }
    let next = Vec2::new(edge.x.min(state.clear), edge.y).clamp(Vec2::ZERO, shown.xy() + STEP);
    state.held += time.delta_secs();
    if next.cmplt(shown.xy()).any() || next != shown.xy() && state.held > 0.1 {
        state.held = 0.0;
        if let Some(mut m) = mats.get_mut(&*leaf) {
            m.extension.reach = next.extend(0.0).extend(0.0);
        }
    }
}

fn tend_trees(commands: &mut Commands, models: &mut BTreeMap<Key, Grown>, trees: &mut [Tree], leaf: &Handle<LeafMaterial>, p: Vec3) -> f32 {
    let mut clear = NEAR_END;
    for t in trees {
        let (key, scale) = (t.stand.key, t.stand.scale);
        let d = t.stand.at.xz().distance(p.xz()) - key.dims().1 * scale.x.max(scale.z);
        if d < NEAR_END + 12.0 && t.shown.is_none() {
            let m = models.entry(key).or_insert_with(|| Grown::Busy(AsyncComputeTaskPool::get().spawn(async move { Some(tree::model(key).near.into_lod(Lod::Near)) })));
            match m {
                Grown::Ready(Some(m)) if d < NEAR_END => t.shown = Some(commands.spawn((Mesh3d(m.clone()), MeshMaterial3d(leaf.clone()), t.stand.pose(Vec3::ZERO))).id()),
                Grown::Busy(_) => clear = clear.min(d),
                _ => {}
            }
        }
        if d > NEAR_END + 5.0 {
            if let Some(e) = t.shown.take() {
                commands.entity(e).despawn();
            }
        }
    }
    clear
}
