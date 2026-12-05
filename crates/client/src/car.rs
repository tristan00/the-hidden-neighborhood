mod build;
mod forms;
mod hull;
mod parts;

use std::collections::{BTreeMap, BTreeSet};

use bevy::camera::visibility::VisibilityRange;
use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use sim::map::{car_pick, car_pose, car_stir as stir, DrivingSide, MapData, Vec2 as MapVec2};

use crate::geom::{to_bevy, Geo};
use crate::kit::Kit;
use crate::paint::candy;
use crate::surface::SurfaceMaterial;
use build::{Finish, Livery};
use forms::FORMS;
use hull::Detail;

const NEAR: f32 = 14.0;
const MIDDLE: f32 = 45.0;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct Key {
    form: u8,
    paint: u8,
    look: u16,
    livery: u8,
    left_hand: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct Parked {
    pub key: Key,
    pub pose: Transform,
    seed: u32,
}

const PAINTS: [((u8, u8, u8), f32); 20] = [
    ((206, 207, 206), 0.0), ((194, 194, 190), 0.5), ((20, 20, 22), 0.3), ((34, 36, 40), 0.7), ((86, 89, 93), 0.7), ((58, 61, 66), 0.7), ((168, 171, 174), 0.8), ((140, 144, 148), 0.8),
    ((26, 48, 92), 0.6), ((40, 78, 134), 0.6), ((20, 30, 54), 0.5), ((132, 16, 22), 0.3), ((94, 14, 22), 0.6), ((36, 56, 46), 0.5), ((108, 116, 96), 0.3), ((92, 78, 64), 0.6),
    ((188, 178, 158), 0.6), ((198, 84, 24), 0.4), ((120, 168, 190), 0.4), ((216, 168, 22), 0.0),
];

const PAINT_WEIGHTS: &[u8] = &[0, 0, 0, 1, 2, 3, 3, 3, 4, 4, 5, 5, 6, 6, 7, 8, 8, 9, 10, 11, 11, 12, 13, 15, 16, 18];

fn key(left_hand: bool, form: usize, seed: u32) -> Key {
    let name = FORMS[form].name;
    let livery = match name {
        "van" | "smallvan" if stir(seed, 4) % 3 == 0 => Livery::Delivery,
        "saloon" | "estate" | "mpv" if stir(seed, 4) % 12 == 0 => Livery::Taxi,
        _ => Livery::Private,
    };
    let paint = match livery {
        Livery::Taxi => 19,
        Livery::Delivery => 0,
        _ if matches!(name, "van" | "smallvan") && stir(seed, 5) % 3 < 2 => [0, 0, 0, 6, 4, 3][stir(seed, 6) as usize % 6],
        _ => PAINT_WEIGHTS[stir(seed, 1) as usize % PAINT_WEIGHTS.len()],
    };
    Key { form: form as u8, paint, look: stir(seed, 2) as u16 & 0x3ff, livery: livery as u8, left_hand }
}

impl Key {
    fn finish(self) -> Finish {
        let ((r, g, b), flake) = PAINTS[self.paint as usize];
        let own = FORMS[self.form as usize].wheel;
        let wheel = match own { 3 => [3, 3, 1, 2], 5 => [5, 2, 5, 1], _ => [own, 0, own, 1] }[self.look as usize & 3];
        Finish { paint: candy(r, g, b), flake, look: self.look as u32 * 0x0101, wheel, left_hand: self.left_hand, livery: [Livery::Private, Livery::Taxi, Livery::Delivery][self.livery as usize] }
    }

    fn build(self, detail: Detail) -> (Geo, Geo) {
        build::build(self.form as usize, self.finish(), detail, Vec3::ZERO, 0.0)
    }
}

fn plate_text(seed: u32) -> String {
    let a = |n: u32| b"ABCDEFGHJKLMNPRSTUVWXYZ"[stir(seed, 40 + n) as usize % 23] as char;
    let d = |n: u32| (b'0' + (stir(seed, 60 + n) % 10) as u8) as char;
    format!("{}{} {}{}{}{}", a(0), a(1), d(0), d(1), d(2), a(2))
}

fn plates(k: &mut Kit, key: Key, seed: u32) {
    let text = plate_text(seed);
    let size = Vec2::new(0.46, 0.12);
    let ground = candy(240, 240, 236);
    let ink = candy(18, 18, 20);
    for (p, n) in build::plate_spots(key.form as usize) {
        parts::plate(k, p, n, size, ground, [None, None], &text, ink);
    }
}

impl Parked {
    pub fn new(map: &MapData, at: MapVec2, heading: MapVec2, len: f32, wid: f32, seed: u32) -> Parked {
        let left_hand = map.driving_side != DrivingSide::Left;
        let (form, look) = car_pick(len, wid, seed);
        Parked { key: key(left_hand, form, look), pose: pose(map, form, at, heading), seed }
    }

    pub fn form(&self) -> usize {
        self.key.form as usize
    }

    pub fn tris(&self) -> Vec<[Vec3; 3]> {
        let (solid, glass) = self.key.build(Detail::Full);
        solid.tris_since(0).into_iter().chain(glass.tris_since(0)).map(|(t, _)| t.map(|v| self.pose.transform_point(v))).collect()
    }
}

pub fn pose(map: &MapData, form: usize, at: MapVec2, heading: MapVec2) -> Transform {
    let p = car_pose(map, form, at, heading);
    let rotation = Quat::from_rotation_y(heading.y.atan2(heading.x)) * Quat::from_rotation_z(p.pitch.atan()) * Quat::from_rotation_x(p.roll.atan());
    Transform::from_translation(to_bevy(at, p.height)).with_rotation(rotation)
}

pub fn parked(g: &mut Geo, panes: &mut Geo, at: Vec3, heading: MapVec2, len: f32, wid: f32, seed: u32) {
    let (form, look) = car_pick(len, wid, seed);
    let key = key(true, form, look);
    let turn = Transform::from_translation(at).with_rotation(Quat::from_rotation_y(heading.y.atan2(heading.x)));
    let (mut solid, glass) = key.build(Detail::Full);
    plates(&mut Kit::new(&mut solid, Vec3::ZERO, 0.0), key, seed);
    g.append_transformed(&solid, &turn);
    panes.append_transformed(&glass, &turn);
}

struct Model {
    near: Handle<Mesh>,
    glass: Handle<Mesh>,
    mid: Handle<Mesh>,
    far: Handle<Mesh>,
}

pub type Built = BTreeMap<Key, [Geo; 4]>;

#[derive(Resource)]
pub struct Fleet {
    models: BTreeMap<Key, Model>,
    solid: Handle<SurfaceMaterial>,
    glass: Handle<SurfaceMaterial>,
    shade: Handle<StandardMaterial>,
    pool: Handle<Mesh>,
}

pub fn ready(cars: &[Parked]) -> Built {
    let keys: Vec<Key> = cars.iter().map(|c| c.key).collect::<BTreeSet<_>>().into_iter().collect();
    let began = std::time::Instant::now();
    let workers = std::thread::available_parallelism().map_or(8, |v| v.get()).min(keys.len().max(1));
    let next = std::sync::atomic::AtomicUsize::new(0);
    let built: Built = std::thread::scope(|s| {
        let runs: Vec<_> = (0..workers).map(|_| s.spawn(|| {
            let mut mine = Vec::new();
            while let Some(k) = keys.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
                mine.push((*k, model(*k)));
            }
            mine
        })).collect();
        runs.into_iter().flat_map(|r| r.join().expect("car models")).collect()
    });
    if let Some(m) = built.values().max_by_key(|m| m[0].triangles() + m[1].triangles()) {
        println!("cars: {} of {} models; at most {} + {} near, {} middle, {} far triangles; {:.1} s", cars.len(), built.len(), m[0].triangles(), m[1].triangles(), m[2].triangles(), m[3].triangles(), began.elapsed().as_secs_f32());
    }
    built
}

fn model(k: Key) -> [Geo; 4] {
    let (near, glass) = k.build(Detail::Full);
    [near, glass, k.build(Detail::Mid).0, k.build(Detail::Low).0]
}

fn pool() -> Geo {
    let mut g = Geo::default();
    let ring = |k: f32, a: f32| {
        let (s, c) = a.sin_cos();
        let pow = |v: f32| v.signum() * v.abs().powf(0.4);
        Vec3::new(pow(c) * k, 0.0, pow(s) * k)
    };
    let tone = |a: f32| Color::srgba(0.0, 0.0, 0.0, a);
    for i in 0..32 {
        let (a, b) = (i as f32 / 32.0 * std::f32::consts::TAU, (i + 1) as f32 / 32.0 * std::f32::consts::TAU);
        g.tri_graded([(Vec3::ZERO, tone(0.72)), (ring(0.7, a), tone(0.66)), (ring(0.7, b), tone(0.66))]);
        g.quad_graded(ring(0.7, a), tone(0.66), ring(0.7, b), tone(0.66), ring(1.0, b), tone(0.0), ring(1.0, a), tone(0.0));
    }
    g
}

impl Fleet {
    pub fn new(built: Built, meshes: &mut Assets<Mesh>, mats: &mut Assets<StandardMaterial>, surf: &mut Assets<SurfaceMaterial>, textures: &crate::tex::Textures) -> Fleet {
        let mut solid = crate::surface::world_material(textures);
        (solid.base.clearcoat, solid.base.clearcoat_perceptual_roughness) = (1.0, 0.08);
        let mut glass = crate::surface::world_material(textures);
        glass.base.alpha_mode = AlphaMode::Blend;
        let mut fleet = Fleet {
            models: BTreeMap::new(),
            solid: surf.add(solid),
            glass: surf.add(glass),
            shade: mats.add(StandardMaterial { unlit: true, alpha_mode: AlphaMode::Blend, depth_bias: 8.0, ..default() }),
            pool: meshes.add(pool().into_mesh()),
        };
        for (k, m) in built {
            fleet.keep(meshes, k, m);
        }
        fleet
    }

    fn keep(&mut self, meshes: &mut Assets<Mesh>, k: Key, m: [Geo; 4]) {
        let [near, glass, mid, far] = m.map(|g| meshes.add(g.into_mesh()));
        self.models.insert(k, Model { near, glass, mid, far });
    }

    pub fn spawn(&mut self, commands: &mut Commands, meshes: &mut Assets<Mesh>, p: &Parked) -> Entity {
        if !self.models.contains_key(&p.key) {
            self.keep(meshes, p.key, model(p.key));
        }
        let m = &self.models[&p.key];
        let f = &FORMS[p.key.form as usize];
        let span = |a: f32, b: f32| VisibilityRange::abrupt(a, b);
        let mut tag = Geo::default();
        plates(&mut Kit::new(&mut tag, Vec3::ZERO, 0.0), p.key, p.seed);
        commands.spawn((p.pose, Visibility::default())).with_children(|c| {
            c.spawn((Mesh3d(m.near.clone()), MeshMaterial3d(self.solid.clone()), span(0.0, NEAR)));
            c.spawn((Mesh3d(m.glass.clone()), MeshMaterial3d(self.glass.clone()), span(0.0, NEAR)));
            c.spawn((Mesh3d(m.mid.clone()), MeshMaterial3d(self.solid.clone()), span(NEAR, MIDDLE)));
            c.spawn((Mesh3d(m.far.clone()), MeshMaterial3d(self.solid.clone()), span(MIDDLE, 9000.0)));
            if !tag.is_empty() {
                c.spawn((Mesh3d(meshes.add(tag.into_mesh())), MeshMaterial3d(self.solid.clone()), span(0.0, 26.0), NotShadowCaster));
            }
            c.spawn((Mesh3d(self.pool.clone()), MeshMaterial3d(self.shade.clone()), Transform::from_xyz(0.0, 0.012, 0.0).with_scale(Vec3::new(f.len * 0.46, 1.0, f.wide * 0.50)), span(0.0, 60.0), NotShadowCaster));
        }).id()
    }
}
