use std::path::PathBuf;
use std::process::ExitCode;

use bevy::prelude::*;
use bevy::render::view::screenshot::{save_to_disk, Screenshot};

use crate::camera::FollowCamera;
use crate::engine::gait::{IndividualTraits, Surface};
use crate::engine::{LocoIntent, LocoState, ModelRegistry, SpawnCx};
use crate::models::{self, Pet};
use crate::people::{self, Act, Doing, Figure};
use crate::Settings;

struct Shot {
    name: &'static str,
    yaw: f32,
    pitch: f32,
    lens: Lens,
    pose: Option<(LocoState, f32)>,
}

enum Lens {
    Whole,
    Face,
    Play,
    Air,
}

const fn look(name: &'static str, yaw: f32, pitch: f32, lens: Lens) -> Shot {
    Shot { name, yaw, pitch, lens, pose: None }
}

const fn act(name: &'static str, state: LocoState, speed: f32) -> Shot {
    Shot { name, yaw: 65.0, pitch: 8.0, lens: Lens::Whole, pose: Some((state, speed)) }
}

const fn wing(name: &'static str, yaw: f32, pitch: f32, speed: f32) -> Shot {
    Shot { name, yaw, pitch, lens: Lens::Air, pose: Some((LocoState::Airborne, speed)) }
}

const SHOTS: [Shot; 19] = [
    look("side", 90.0, 4.0, Lens::Whole),
    look("threequarter", 145.0, 14.0, Lens::Whole),
    look("front", 180.0, 4.0, Lens::Whole),
    look("rear", 25.0, 14.0, Lens::Whole),
    look("face", 152.0, 6.0, Lens::Face),
    look("profile", 92.0, 4.0, Lens::Face),
    look("play", 0.0, 12.6, Lens::Play),
    look("play34", 120.0, 12.6, Lens::Play),
    act("walk", LocoState::Walk, 1.0),
    act("walk2", LocoState::Walk, 1.0),
    act("run", LocoState::Run, 1.0),
    act("run2", LocoState::Run, 1.0),
    act("crouch", LocoState::Sneak, 0.6),
    act("jump", LocoState::Airborne, 1.0),
    act("climb", LocoState::Climb, 0.5),
    wing("wingtop", 20.0, 62.0, 0.0),
    wing("wingside", 100.0, 8.0, 0.0),
    wing("wingbelow", 165.0, -24.0, 0.0),
    wing("jump", 130.0, 12.0, 1.0),
];

#[derive(Component)]
struct Wall;

#[derive(Resource)]
struct Studio {
    out: PathBuf,
    ids: Vec<String>,
    at: usize,
    shot: usize,
    frame: u32,
    held: f32,
    pace: [f32; 2],
    floor: f32,
    subject: Option<(Entity, Vec3, Vec3, f32)>,
}

pub fn run(settings: Settings) -> ExitCode {
    let mut ids: Vec<String> = models::species_db().species.iter().map(|s| s.id.clone()).collect();
    ids.extend(Pet::ALL.map(|p| format!("pet:{}", p.label().replace(' ', "-"))));
    if let Some(only) = &settings.animal {
        ids.retain(|id| only.split(',').any(|o| id.ends_with(o)));
        ids.extend(only.split(',').filter(|o| o.starts_with("animal:")).map(String::from));
    }
    let scale = settings.animal.as_deref() == Some("scale");
    let parade_day = settings.animal.as_deref() == Some("people");
    if scale || parade_day {
        ids.clear();
    }
    let out = settings.studio.clone().expect("--studio");
    std::fs::create_dir_all(&out).expect("the studio folder");
    let mut map = sim::map::test_map();
    map.build_index();
    let driver = crate::drive::Driver::new(&map, map.spawn, None, "raccoon").expect("a driver");
    let floor_y = driver.world.stand_height(driver.traits(), sim::map::Vec2::new(0.0, 0.0), 0.0);
    App::new()
        .add_plugins(crate::screen::plugins("Urban Life - studio", &settings))
        .insert_resource(settings)
        .insert_resource(driver)
        .add_plugins((crate::engine::EnginePlugin, crate::lighting::LightingPlugin))
        .add_systems(Startup, move |mut clock: ResMut<Time<Virtual>>| if !parade_day { clock.pause() })
        .insert_resource(Studio { out, ids, at: 0, shot: 0, frame: 0, held: 0.0, pace: [1.0; 2], floor: floor_y, subject: None })
        .add_systems(Startup, (crate::camera::spawn_camera, floor))
        .add_systems(Update, (lineup.run_if(move || scale), parade.run_if(move || parade_day)))
        .add_systems(Update, (sitting.run_if(move || !scale && !parade_day).before(crate::engine::gait::drive_gait), models::animate_creatures.after(crate::engine::anim::drive_animation)))
        .run();
    ExitCode::SUCCESS
}

fn floor(studio: Res<Studio>, mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>, mut mats: ResMut<Assets<StandardMaterial>>) {
    let ground = mats.add(StandardMaterial { base_color: Color::srgb(0.42, 0.42, 0.40), perceptual_roughness: 0.95, ..default() });
    commands.spawn((Mesh3d(meshes.add(Plane3d::new(Vec3::Y, Vec2::splat(120.0)))), MeshMaterial3d(ground.clone()), Transform::from_xyz(0.0, studio.floor, 0.0)));
    commands.spawn((Wall, Mesh3d(meshes.add(Plane3d::new(Vec3::Z, Vec2::splat(40.0)))), MeshMaterial3d(ground), Transform::from_xyz(0.0, -90.0, 0.0)));
}

#[allow(clippy::too_many_arguments)]
fn sitting(
    real: Res<Time<Real>>,
    mut clock: ResMut<Time<Virtual>>,
    rigs: Query<&models::Rig>,
    places: Query<&GlobalTransform>,
    mut s: ResMut<Studio>,
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
    mut registry: ResMut<ModelRegistry>,
    mut cam: Query<(&mut Transform, &mut Projection), With<FollowCamera>>,
    mut subjects: Query<&mut Transform, (With<models::Rig>, Without<FollowCamera>)>,
    mut intents: Query<&mut LocoIntent>,
    wall: Query<Entity, With<Wall>>,
    mut exit: MessageWriter<AppExit>,
) {
    let Some(id) = s.ids.get(s.at).cloned() else {
        s.frame += 1;
        if s.frame > 30 {
            exit.write(AppExit::Success);
        }
        return;
    };
    if let (Some(subject), Ok(wall)) = (s.subject, wall.single()) {
        let near = SHOTS.get(s.shot).is_some_and(|k| k.name == "climb");
        commands.entity(wall).insert(if near { Transform::from_xyz(0.0, 0.0, -0.1 * subject.3) } else { Transform::from_xyz(0.0, -90.0, 0.0) });
    }
    let Some((e, lo, hi, size)) = s.subject else {
        let size = registry.natural_size_m(&id).expect("a model");
        let began = std::time::Instant::now();
        let baked = registry.baked(&id).expect("a mesh");
        let p = baked.attribute(Mesh::ATTRIBUTE_POSITION).unwrap().as_float3().unwrap();
        let (lo, hi) = p.iter().fold((Vec3::MAX, Vec3::MIN), |(a, b), p| (a.min(Vec3::from(*p)), b.max(Vec3::from(*p))));
        println!("studio: {id}: far mesh {} vertices, built in {:.0} ms", p.len(), began.elapsed().as_secs_f32() * 1000.0);
        let mut cx = SpawnCx { commands: &mut commands, meshes: &mut meshes, mats: &mut mats };
        let e = registry.spawn(&mut cx, &id, size, Transform::default(), &id).expect("a model");
        let def = models::species_db().species.iter().find(|d| id.contains(d.id.as_str()));
        let traits = def.map_or_else(|| pet_traits(&id, size), |d| {
            let who = sim::motion::Individual { name: id.clone(), species: d.id.clone(), age: sim::motion::AgeStage::Adult, bcs: 5, seed: 1, size: None };
            sim::motion::Traits::derive(d, &who).expect("traits")
        });
        s.pace = [traits.walk_ms, traits.run_ms];
        commands.entity(e).insert((LocoIntent::default(), IndividualTraits(traits)));
        s.subject = Some((e, lo, hi, size));
        s.frame = 0;
        s.shot = 0;
        return;
    };
    while SHOTS.get(s.shot).is_some_and(|k| s.shot >= 8 && matches!(k.lens, Lens::Air) != (flies(&id) && k.name != "walk")) {
        s.shot += 1;
    }
    let Some(shot) = SHOTS.get(s.shot) else {
        commands.entity(e).despawn();
        *clock = Time::default();
        clock.pause();
        s.subject = None;
        s.at += 1;
        s.frame = 0;
        return;
    };
    let mut went = 0.0;
    let mut shift = Vec3::ZERO;
    if rigs.get(e).is_err() {
        s.held = 0.0;
        return;
    }
    if let Ok(mut i) = intents.get_mut(e) {
        let (state, speed) = shot.pose.unwrap_or((LocoState::Idle, 0.0));
        let [walk, run] = s.pace;
        let pace = speed * if state == LocoState::Run { run } else { walk };
        let vel = match state {
            LocoState::Airborne => Vec3::new(0.0, 0.6, -run * 0.6),
            LocoState::Climb => Vec3::Y * pace,
            _ => Vec3::NEG_Z * pace,
        };
        let surface = if state == LocoState::Climb { Surface::Wall { dist: 0.1 * size } } else { Surface::Ground };
        *i = LocoIntent { state, speed: pace, vel, surface, ..default() };
        went = if matches!(state, LocoState::Walk | LocoState::Run | LocoState::Sneak) { pace * clock.delta_secs() } else { 0.0 };
    }
    if let Ok(mut at) = subjects.get_mut(e) {
        at.translation.z -= went;
        if went == 0.0 {
            at.translation.z = 0.0;
        }
        shift.z = at.translation.z;
        at.translation.y = s.floor + match shot.pose {
            Some((LocoState::Climb, _)) => 0.8 * size,
            Some((LocoState::Airborne, _)) if !flies(&id) => 0.4 * size,
            Some((LocoState::Airborne, _)) => 2.0 * size,
            _ => 0.0,
        };
    }
    let (mut t, mut lens) = cam.single_mut().expect("the camera");
    let ext = hi - lo;
    let mid = (lo + hi) * 0.5;
    let (yaw, pitch) = (shot.yaw.to_radians(), shot.pitch.to_radians());
    let back = Vec3::new(yaw.sin() * pitch.cos(), pitch.sin(), yaw.cos() * pitch.cos());
    let span = (ext.x * yaw.cos().abs() + ext.z * yaw.sin().abs()).max((ext.y + ext.z * yaw.cos().abs() * pitch.sin()) * 1.4) + 0.06 * size;
    let (target, distance, fov) = match shot.lens {
        Lens::Whole if matches!(shot.pose, Some((LocoState::Climb, _))) => (Vec3::new(0.0, 1.35 * size, -0.1 * size), ext.z.max(1.5 * size) * 3.0, 0.45),
        Lens::Whole => (mid + Vec3::Y * if matches!(shot.pose, Some((LocoState::Airborne, _))) && !flies(&id) { 0.4 * size } else { 0.0 }, span / (2.0 * 0.225_f32.tan() * 1.333) + (ext.x * yaw.sin().abs() + ext.z * yaw.cos().abs()) * 0.28, 0.45),
        Lens::Face => {
            let bone = if flies(&id) { crate::creature::bird::HEAD } else { crate::creature::quad::HEAD };
            let head = rigs.get(e).ok().and_then(|r| places.get(r.bones[bone as usize]).ok()).map_or(mid, |g| g.translation());
            (head + Vec3::NEG_Z * 0.07 * size, if flies(&id) { 0.72 } else { 0.95 } * size, 0.45)
        }
        Lens::Air => (Vec3::Y * 2.35 * size, 3.8 * size, 0.45),
        Lens::Play => (Vec3::Y * crate::sandbox::follow_eye(size), crate::sandbox::follow_distance(size), 1.0),
    };
    let target = target + if matches!(shot.lens, Lens::Face) { Vec3::ZERO } else { shift };
    *t = Transform::from_translation(target + back * distance).looking_at(target, Vec3::Y);
    if let Projection::Perspective(p) = &mut *lens {
        p.fov = fov;
        p.near = 0.01;
    }
    s.frame += 1;
    s.held += real.delta_secs();
    if shot.pose.is_some() && clock.is_paused() {
        clock.unpause();
    }
    let settle = if s.at + s.shot == 0 { 2.5 } else if shot.name.ends_with('2') { 0.12 } else if shot.pose.is_some() { 1.4 } else { 0.0 };
    if s.held < settle {
        s.frame = 0;
    }
    if s.frame == 5 {
        let path = s.out.join(format!("{}-{}.png", id.trim_start_matches("pet:").replace(':', "_"), shot.name));
        commands.spawn(Screenshot::primary_window()).observe(save_to_disk(path));
    }
    if s.frame == 8 {
        s.frame = 0;
        s.held = 0.0;
        s.shot += 1;
    }
}

pub fn pet_traits(id: &str, size: f32) -> sim::motion::Traits {
    let cat = id.contains("cat");
    sim::motion::Traits {
        length_cm: size * 100.0,
        mass_kg: if cat { 4.5 } else { 20.0 * (size / 0.8).powi(3) },
        girth_mult: 1.0,
        lean: 1.0,
        vigor: 1.0,
        squeeze_cm: 10.0,
        take_off_ms: if cat { 4.5 } else { 3.5 },
        run_up_ms: 1.0,
        walk_ms: if cat { 0.6 } else { 0.85 },
        run_ms: if cat { 8.5 } else { 7.0 },
        abilities: Vec::new(),
    }
}

#[derive(Default)]
struct Lineup {
    roots: Vec<Entity>,
    width: f32,
    wait: u32,
}

#[allow(clippy::too_many_arguments)]
fn lineup(
    studio: Res<Studio>,
    mut l: Local<Lineup>,
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
    registry: Res<ModelRegistry>,
    rigs: Query<&models::Rig>,
    mut cam: Query<(&mut Transform, &mut Projection), With<FollowCamera>>,
    mut exit: MessageWriter<AppExit>,
) {
    if l.roots.is_empty() {
        let mut ids: Vec<String> = models::species_db().species.iter().map(|s| s.id.clone()).collect();
        ids.extend(Pet::ALL.map(|p| format!("pet:{}", p.label().replace(' ', "-"))));
        let mut cx = SpawnCx { commands: &mut commands, meshes: &mut meshes, mats: &mut mats };
        for birds in [false, true] {
            let mut row: Vec<(f32, &String)> = ids.iter().filter(|id| flies(id) == birds).map(|id| (registry.natural_size_m(id).unwrap_or(0.5), id)).collect();
            row.sort_by(|a, b| b.0.total_cmp(&a.0));
            let mut x = if birds { 1.2 } else { 1.1 };
            for (size, id) in row {
                let at = Transform::from_xyz(x + size * 0.95, studio.floor, if birds { 2.2 } else { 0.0 }).with_rotation(Quat::from_rotation_y(std::f32::consts::FRAC_PI_2));
                x += size * if birds { 1.25 } else { 1.75 } + 0.12;
                l.roots.extend(registry.spawn(&mut cx, id, size, at, id));
            }
            l.width = l.width.max(x);
        }
        registry.spawn(&mut cx, "person:7:35:180", 1.8, Transform::from_xyz(0.4, studio.floor, 0.0), "person");
        return;
    }
    let (mut t, mut lens) = cam.single_mut().expect("the camera");
    let target = Vec3::new(l.width * 0.5, 0.35, 0.8);
    *t = Transform::from_translation(target + Vec3::new(0.0, l.width * 0.3, l.width * 1.5)).looking_at(target, Vec3::Y);
    if let Projection::Perspective(p) = &mut *lens {
        p.fov = 0.2;
    }
    if l.roots.iter().all(|e| rigs.get(*e).is_ok()) {
        l.wait += 1;
    }
    if l.wait == 60 {
        commands.spawn(Screenshot::primary_window()).observe(save_to_disk(studio.out.join("_scale.png")));
    }
    if l.wait > 120 {
        exit.write(AppExit::Success);
    }
}

const CAST: [(u8, u16); 24] = [(34, 178), (29, 165), (46, 182), (38, 160), (70, 172), (72, 158), (24, 175), (52, 168), (5, 108), (7, 120), (10, 138), (14, 162), (3, 96), (12, 148), (16, 174), (8, 126), (31, 186), (27, 170), (58, 176), (63, 163), (41, 171), (36, 167), (80, 168), (78, 155)];
const ACTS: [Act; 8] = [Act::Sit, Act::Weed, Act::Water, Act::Rake, Act::Mow, Act::Watch, Act::Shoo, Act::Play];

#[derive(Default)]
struct Parade {
    cast: Vec<(Entity, f32)>,
    shot: usize,
    since: f32,
}

fn parade(time: Res<Time>, studio: Res<Studio>, mut p: Local<Parade>, mut commands: Commands, mut cam: Query<(&mut Transform, &mut Projection), With<FollowCamera>>, mut people: Query<&mut Transform, Without<FollowCamera>>, mut exit: MessageWriter<AppExit>, mut meshes: ResMut<Assets<Mesh>>, mut mats: ResMut<Assets<StandardMaterial>>) {
    let floor = studio.floor;
    if p.cast.is_empty() {
        let seat = (Mesh3d(meshes.add(Cuboid::new(0.44, 0.46, 0.44))), MeshMaterial3d(mats.add(Color::srgb(0.45, 0.33, 0.22))));
        commands.spawn((seat, Transform::from_xyz(-0.05, floor + 0.23, 13.93).with_rotation(Quat::from_rotation_y(-0.5))));
        for (i, (age, cm)) in CAST.into_iter().enumerate() {
            let fig = |k: u32| Figure { look: (i as u32 + k) * 7 + 2, age, cm };
            let stand = Transform::from_xyz(i as f32 * 1.1, floor, 0.0).with_rotation(Quat::from_rotation_y(std::f32::consts::PI + (i as f32 * 1.7).sin() * 0.5));
            people::spawn(&mut commands, fig(0), stand, "stands");
            let walk = Transform::from_xyz(i as f32 * 1.6, floor, -12.0 - (i % 3) as f32 * 1.1).with_rotation(Quat::from_rotation_y(-std::f32::consts::FRAC_PI_2));
            let speed = match i { 6 | 14 | 16 => 3.1, _ if age < 8 => 1.0, _ if age > 65 => 0.95, _ => 1.35 };
            let e = people::spawn(&mut commands, fig(100), walk, "walks");
            p.cast.push((e, speed));
            if i < 8 {
                let at = Transform::from_xyz(i as f32 * 1.5, floor, 14.0).with_rotation(Quat::from_rotation_y(std::f32::consts::PI - 0.5));
                let (age, cm) = if i == 7 { (6, 114) } else { (age, cm) };
                let e = people::spawn(&mut commands, Figure { age, cm, ..fig(200) }, at, "acts");
                commands.entity(e).insert(Doing { act: ACTS[i], gaze: 0.0 });
            }
        }
        return;
    }
    for (e, speed) in &p.cast {
        if let Ok(mut t) = people.get_mut(*e) {
            t.translation.x += speed * time.delta_secs();
        }
    }
    let (mut t, mut lens) = cam.single_mut().expect("the camera");
    let shot = p.shot;
    let (eye, at, fov) = match shot {
        0..=5 => (Vec3::new(shot as f32 * 4.4 + 1.65, 0.35, 4.6), Vec3::new(shot as f32 * 4.4 + 1.65, 0.86, 0.0), 0.62f32),
        6..=11 => {
            let x = [0.0, 1.1, 4.4, 5.5, 8.8, 13.2][shot - 6];
            let tall = [1.66, 1.54, 1.6, 1.47, 0.99, 1.37][shot - 6];
            (Vec3::new(x + 0.35, 0.55, 1.5), Vec3::new(x, tall - 0.04, 0.0), 0.3)
        }
        12..=17 => {
            let x = people.get(p.cast[[2, 9, 16, 22, 7, 18][shot - 12]].0).map_or(0.0, |t| t.translation.x);
            (Vec3::new(x + 0.4, 0.4, -8.2), Vec3::new(x + 0.4, 0.85, -12.0), 0.7)
        }
        18..=21 => {
            let x = people.get(p.cast[3].0).map_or(0.0, |t| t.translation.x);
            (Vec3::new(x + 3.6, 0.3, -11.4), Vec3::new(x, 0.85, -12.0), 0.75)
        }
        22 | 23 => (Vec3::new((shot - 22) as f32 * 6.0 + 2.25, 0.5, 18.6), Vec3::new((shot - 22) as f32 * 6.0 + 2.25, 0.8, 14.0), 0.75),
        _ => (Vec3::new(12.0, 0.4, 17.0), Vec3::new(12.0, 0.9, 0.0), 0.8),
    };
    let up = Vec3::Y * floor;
    *t = Transform::from_translation(eye + up).looking_at(at + up, Vec3::Y);
    if let Projection::Perspective(q) = &mut *lens {
        q.fov = fov;
    }
    p.since += time.delta_secs();
    let wait = match shot { 0 => 9.0, 13..=17 | 19..=21 => 0.22, _ => 0.6 };
    if p.since > wait {
        p.since = 0.0;
        commands.spawn(Screenshot::primary_window()).observe(save_to_disk(studio.out.join(format!("{shot:02}.png"))));
        p.shot += 1;
        if p.shot == 26 {
            exit.write(AppExit::Success);
        }
    }
}

fn flies(id: &str) -> bool {
    models::species_db().species.iter().any(|d| d.id == id && d.speed.fly > 0.0)
}
