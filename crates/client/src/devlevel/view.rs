//! The dev level in a window: the sandbox (map, camera, the player's animal) plus everything else the sim runs,
//! drawn from the [`DevWorld`]: people (sitting, standing, walking, running, hidden indoors or away), their dogs and
//! cats, cars on their drives, garage doors opening, the things (pots with their seeds and seedlings, knocked over or
//! not, bins, the garden chair and table, what grows in the raised beds), the squad mate and the crew (animated by the
//! same trait-driven gait as the player, from their bodies), alert chips over people and pets, what people see (B),
//! and a panel with the clock, the people out of doors, the squad and the log.

use std::process::ExitCode;

use bevy::app::AppExit;
use bevy::prelude::*;
use sim::map::Vec2 as MapVec2;
use sim::calls::{CallKind, Errand};
use sim::humans::{Alert, Growing, PetKind, Posture, Presence, Reaction, ThingKind};
use sim::Command;

use super::{call, DevWorld};
use crate::camera::FollowCamera;
use crate::engine::{LocoIntent, ModelRegistry, SpawnCx};
use crate::geom::{rgb, to_bevy, Geo};
use crate::models::{Locomotion, PersonPose};
use crate::ui::style::{panel, panel_border, text, INK, PANEL_BG, SMALL_SIZE, TEXT_SIZE};
use crate::Settings;

/// Seconds the window stays up after a script ends.
const LINGER_S: f32 = 2.5;

#[derive(Component)]
struct PersonView(usize);
#[derive(Component)]
struct CarView(usize);
#[derive(Component)]
struct DoorView(usize);
#[derive(Component)]
struct ThingView {
    i: usize,
    /// What the mesh shows now: seeds, plant (quarters), knocked.
    shown: (u8, u8, bool),
}
/// A crew animal (the squad mate among them), by entity.
#[derive(Component)]
struct CrewView(sim::EntityId);
#[derive(Component)]
struct PetView(usize);
#[derive(Component)]
struct Chip(usize);
#[derive(Component)]
struct DevPanel;

#[derive(Resource, Default)]
struct Ending {
    at: Option<f32>,
}

/// Run the level in a window: the sandbox's plugins plus [`DevViewPlugin`].
pub fn run_window(built: super::Built, settings: Settings, resolution: bevy::window::WindowResolution) -> ExitCode {
    let mut app = App::new();
    app.add_plugins(DefaultPlugins.set(WindowPlugin {
        primary_window: Some(Window { title: "Urban Life - dev level".into(), resolution, ..default() }),
        ..default()
    }));
    let super::Built { map, world, player, .. } = built;
    crate::sandbox::configure(&mut app, map, settings);
    app.insert_resource(crate::sandbox::PresetDriver(Some(player))).insert_resource(world).add_plugins(DevViewPlugin);
    match app.run() {
        AppExit::Success => ExitCode::SUCCESS,
        AppExit::Error(c) => ExitCode::from(c.get()),
    }
}

pub struct DevViewPlugin;

impl Plugin for DevViewPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Ending>()
            .add_systems(Startup, spawn_town.after(crate::sandbox::spawn_world))
            .add_systems(
                Update,
                (
                    keys.before(crate::sandbox::drive_player),
                    (sync_people, sync_pets, sync_cars, sync_doors, sync_things, sync_crew, chips, panel_text, sight_cones, end_of_script).after(crate::sandbox::drive_player),
                    crate::models::apply_person_pose.after(crate::models::animate_creatures),
                ),
            );
    }
}

fn yaw_of(h: MapVec2) -> Quat {
    Quat::from_rotation_y((-h.x).atan2(h.y))
}

fn pot_geo(g: &mut Geo, look: u32, seeds: u8, growing: Growing, plant: f32, h: f32, r: f32) {
    let terracotta = [rgb(186, 98, 64), rgb(170, 86, 58), rgb(120, 120, 126), rgb(64, 70, 66)][(look % 4) as usize];
    g.colour(terracotta);
    g.lathe(Vec3::ZERO, &[(r * 0.72, 0.0), (r * 0.98, h * 0.85), (r * 1.06, h * 0.86), (r * 1.06, h), (r * 0.95, h)], 10);
    g.colour(rgb(70, 48, 34));
    g.lathe(Vec3::new(0.0, h * 0.86, 0.0), &[(r * 0.95, 0.0), (r * 0.95, 0.012), (0.0, 0.013)], 10);
    // Seeds: pale and big enough to see from a squirrel's height.
    g.colour(rgb(236, 222, 180));
    for k in 0..seeds {
        let a = k as f32 * 2.399 + look as f32 * 0.37;
        let rr = r * (0.25 + 0.55 * ((k as f32 * 0.61) % 1.0));
        g.blob(Vec3::new(a.cos() * rr, h * 0.88, a.sin() * rr), Vec3::new(0.018, 0.01, 0.012), 5);
    }
    let green = rgb(84, 150, 70);
    match growing {
        Growing::Seedlings if plant > 0.0 => {
            g.colour(green);
            for k in 0..3 {
                let a = k as f32 * 2.1 + 0.4;
                g.taper(Vec3::new(a.cos() * r * 0.4, h * 0.87, a.sin() * r * 0.4), Vec3::Y, 0.06 * plant, 0.008, 0.004, 4);
                g.blob(Vec3::new(a.cos() * r * 0.4, h * 0.87 + 0.06 * plant, a.sin() * r * 0.4), Vec3::new(0.022, 0.006, 0.014), 5);
            }
        }
        Growing::Plant | Growing::Vegetables if plant > 0.0 => {
            g.colour(if growing == Growing::Plant { rgb(110, 160, 80) } else { green });
            g.blob(Vec3::new(0.0, h + 0.12 * plant, 0.0), Vec3::new(r * 1.1, 0.16 * plant, r * 1.1), 7);
            if growing == Growing::Plant {
                g.colour(rgb(220, 90, 120));
                for k in 0..4 {
                    let a = k as f32 * 1.57 + 0.3;
                    g.blob(Vec3::new(a.cos() * r * 0.6, h + 0.2 * plant, a.sin() * r * 0.6), Vec3::splat(0.03), 5);
                }
            }
        }
        _ => {}
    }
}

/// The mesh of thing `i` as it is now (local to the thing's position, +Z = its facing's back).
fn thing_geo(w: &DevWorld, i: usize) -> Geo {
    let h = &w.sim.world().modules.humans;
    let t = &h.plan.things[i];
    let st = &h.things[i];
    let mut g = Geo::default();
    match t.kind {
        ThingKind::Pot => pot_geo(&mut g, t.look, st.seeds, t.growing, st.plant, t.height_m, t.radius_m),
        ThingKind::RaisedBed => {
            // The bed itself is map scenery: draw what grows in it and the seeds on the soil.
            let top = t.height_m;
            g.colour(rgb(236, 222, 180));
            for k in 0..st.seeds {
                let a = k as f32 * 2.399;
                let rr = t.radius_m * 0.6 * ((k as f32 * 0.37) % 1.0);
                g.blob(Vec3::new(a.cos() * rr, top + 0.01, a.sin() * rr), Vec3::new(0.02, 0.01, 0.014), 5);
            }
            if st.plant > 0.0 {
                g.colour(rgb(80, 150, 70));
                for k in 0..6 {
                    let a = k as f32 * 1.05;
                    let rr = t.radius_m * 0.5;
                    g.blob(Vec3::new(a.cos() * rr, top + 0.1 * st.plant, a.sin() * rr), Vec3::new(0.12, 0.1 * st.plant, 0.12), 6);
                }
            }
        }
        ThingKind::TrashCan => {
            g.colour([rgb(40, 70, 50), rgb(60, 60, 64), rgb(40, 60, 110), rgb(110, 80, 40)][(t.look % 4) as usize]);
            g.cuboid(Vec3::new(0.0, t.height_m * 0.47, 0.0), Vec3::new(0.56, t.height_m * 0.94, 0.6), 0.0);
            g.colour(rgb(30, 34, 32));
            g.cuboid(Vec3::new(0.0, t.height_m * 0.97, 0.02), Vec3::new(0.6, 0.06, 0.66), 0.0);
        }
        ThingKind::Compost | ThingKind::Dumpster => {
            g.colour(if t.kind == ThingKind::Compost { rgb(40, 50, 40) } else { rgb(50, 90, 60) });
            let s = t.radius_m * 1.6;
            g.cuboid(Vec3::new(0.0, t.height_m * 0.5, 0.0), Vec3::new(s, t.height_m, s), 0.0);
        }
        ThingKind::GardenChair => {
            let wood = rgb(150, 110, 70);
            g.colour(wood);
            g.cuboid(Vec3::new(0.0, 0.42, 0.0), Vec3::new(0.55, 0.05, 0.5), 0.0);
            g.cuboid(Vec3::new(0.0, 0.7, 0.26), Vec3::new(0.55, 0.55, 0.05), 0.0);
            for (x, z) in [(-0.24, -0.22), (0.24, -0.22), (-0.24, 0.22), (0.24, 0.22)] {
                g.cuboid(Vec3::new(x, 0.21, z), Vec3::new(0.05, 0.42, 0.05), 0.0);
            }
        }
        ThingKind::GardenTable => {
            g.colour(rgb(200, 200, 196));
            g.lathe(Vec3::ZERO, &[(0.03, 0.0), (0.03, 0.68), (t.radius_m, 0.69), (t.radius_m, 0.72), (0.0, 0.73)], 10);
        }
        ThingKind::Bbq => {
            // A kettle barbecue: three legs, the bowl, the domed lid (off while something is on the grill).
            let h = t.height_m.max(0.8);
            let r = t.radius_m.max(0.25);
            g.colour(rgb(40, 40, 44));
            for k in 0..3 {
                let a = k as f32 * std::f32::consts::TAU / 3.0;
                g.taper(Vec3::new(a.cos() * r * 0.7, 0.0, a.sin() * r * 0.7), Vec3::new(-a.cos() * 0.15, 1.0, -a.sin() * 0.15).normalize(), h * 0.6, 0.015, 0.015, 4);
            }
            g.colour(rgb(30, 30, 32));
            g.lathe(Vec3::new(0.0, h * 0.55, 0.0), &[(0.0, 0.0), (r * 0.7, 0.03), (r, h * 0.2), (r, h * 0.25)], 12);
            g.colour(rgb(48, 48, 52));
            g.lathe(Vec3::new(0.0, h * 0.8, 0.0), &[(r, 0.0), (r * 0.9, h * 0.1), (r * 0.5, h * 0.18), (0.0, h * 0.2)], 12);
        }
        ThingKind::PetBowl => {
            // Two steel bowls side by side: food and water.
            for (x, c) in [(-0.11_f32, rgb(196, 198, 204)), (0.11, rgb(176, 180, 190))] {
                g.colour(c);
                g.lathe(Vec3::new(x, 0.0, 0.0), &[(0.0, 0.0), (0.07, 0.0), (0.1, 0.07), (0.09, 0.07), (0.0, 0.02)], 10);
            }
        }
        ThingKind::Kennel => {
            // A timber box with a pitched roof and a door hole facing the house.
            let w = (t.radius_m * 1.6).max(0.7);
            let h = t.height_m.max(0.7);
            g.colour(rgb(150, 105, 64));
            g.cuboid(Vec3::new(0.0, h * 0.32, 0.0), Vec3::new(w, h * 0.64, w * 1.2), 0.0);
            g.colour(rgb(120, 52, 40));
            let (y0, y1, hw, hl) = (h * 0.64, h, w * 0.6, w * 0.65);
            g.quad(Vec3::new(-hw, y0, -hl), Vec3::new(0.0, y1, -hl), Vec3::new(0.0, y1, hl), Vec3::new(-hw, y0, hl), Vec3::new(-1.0, 1.0, 0.0));
            g.quad(Vec3::new(hw, y0, -hl), Vec3::new(hw, y0, hl), Vec3::new(0.0, y1, hl), Vec3::new(0.0, y1, -hl), Vec3::new(1.0, 1.0, 0.0));
            g.colour(rgb(25, 20, 18));
            g.cuboid(Vec3::new(0.0, h * 0.24, -w * 0.61), Vec3::new(w * 0.45, h * 0.42, 0.02), 0.0);
        }
        ThingKind::WashingLine => {
            // A rotary line: the pole, four arms and the lines between them.
            let h = t.height_m.max(1.8);
            let r = t.radius_m.max(1.0);
            g.colour(rgb(150, 154, 160));
            g.taper(Vec3::ZERO, Vec3::Y, h, 0.025, 0.02, 6);
            for k in 0..4 {
                let a = k as f32 * std::f32::consts::FRAC_PI_2 + 0.4;
                let tip = Vec3::new(a.cos() * r, h * 0.92, a.sin() * r);
                g.taper(Vec3::new(0.0, h * 0.97, 0.0), (tip - Vec3::new(0.0, h * 0.97, 0.0)).normalize(), r * 1.01, 0.012, 0.01, 4);
            }
            g.colour(rgb(230, 230, 226));
            for ring in [0.45_f32, 0.75, 1.0] {
                for k in 0..4 {
                    let (a0, a1) = (k as f32 * std::f32::consts::FRAC_PI_2 + 0.4, (k + 1) as f32 * std::f32::consts::FRAC_PI_2 + 0.4);
                    let p0 = Vec3::new(a0.cos() * r * ring, h * (0.97 - 0.05 * ring), a0.sin() * r * ring);
                    let p1 = Vec3::new(a1.cos() * r * ring, h * (0.97 - 0.05 * ring), a1.sin() * r * ring);
                    g.taper(p0, (p1 - p0).normalize(), (p1 - p0).length(), 0.004, 0.004, 3);
                }
            }
        }
    }
    g
}

fn spawn_town(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
    registry: Res<ModelRegistry>,
    w: Res<DevWorld>,
) {
    let lit = mats.add(StandardMaterial { base_color: Color::WHITE, perceptual_roughness: 0.9, ..default() });
    let world = w.sim.world();
    let h = &world.modules.humans;
    for (i, p) in h.humans.iter().enumerate() {
        let r = &h.plan.residents[p.resident as usize];
        let _ = i;
        let at = Transform::from_translation(to_bevy(w.pos_of(p.id), 0.0)).with_rotation(yaw_of(p.life.facing));
        // Each person their own figure: built from their look, age and height.
        let id = crate::models::person_model_id(r.look, r.age, r.height_m);
        let mut cx = SpawnCx { commands: &mut commands, meshes: &mut meshes, mats: &mut mats };
        if let Some(e) = registry.spawn(&mut cx, &id, r.height_m, at, &r.name) {
            commands.entity(e).insert((PersonView(i), PersonPose::default()));
        }
    }
    for (i, p) in h.pets.iter().enumerate() {
        let pp = &h.plan.pets[p.pet as usize];
        let id = match (pp.kind, pp.look % 2) {
            (PetKind::Dog, 0) => "pet:labrador",
            (PetKind::Dog, _) => "pet:terrier",
            (PetKind::Cat, 0) => "pet:tabby-cat",
            (PetKind::Cat, _) => "pet:black-cat",
        };
        let at = Transform::from_translation(to_bevy(w.pos_of(p.id), 0.0));
        let mut cx = SpawnCx { commands: &mut commands, meshes: &mut meshes, mats: &mut mats };
        if let Some(e) = registry.spawn(&mut cx, id, pp.length_m, at, &pp.name) {
            // The same trait-driven gait as the player's animal and the crew: the pet's body traits from the sim.
            commands.entity(e).insert((PetView(i), LocoIntent::default(), crate::engine::gait::IndividualTraits(sim::humans::pet_traits(pp))));
        }
    }
    for (i, c) in h.plan.cars.iter().enumerate() {
        let mut g = Geo::default();
        crate::world_mesh::car(&mut g, MapVec2::new(0.0, 0.0), MapVec2::new(1.0, 0.0), c.length_m, c.width_m, c.look);
        commands.spawn((Mesh3d(meshes.add(g.into_mesh())), MeshMaterial3d(lit.clone()), Transform::default(), Visibility::Hidden, CarView(i), Name::new(format!("car {i}"))));
    }
    for i in 0..h.plan.garage_doors.len() {
        let mut g = Geo::default();
        g.colour(rgb(220, 218, 210));
        g.cuboid(Vec3::ZERO, Vec3::ONE, 0.0);
        commands.spawn((Mesh3d(meshes.add(g.into_mesh())), MeshMaterial3d(lit.clone()), Transform::default(), DoorView(i), Name::new(format!("garage door {i}"))));
    }
    for i in 0..h.plan.things.len() {
        let t = &h.plan.things[i];
        let g = thing_geo(&w, i);
        let st = &h.things[i];
        commands.spawn((
            Mesh3d(meshes.add(g.into_mesh())),
            MeshMaterial3d(lit.clone()),
            Transform::from_translation(to_bevy(t.pos, 0.0)).with_rotation(yaw_of(t.facing)),
            ThingView { i, shown: (st.seeds, (st.plant * 4.0).ceil() as u8, st.knocked) },
            Name::new(format!("{} {i}", t.kind.name())),
        ));
    }
    // Every ground animal of the crew (the squad mate among them) with its own body: the same individual model and
    // trait-driven gait as the player's animal.
    for a in &world.modules.crew.animals {
        let Some(d) = world.shared.movers.drivers.get(&a.id) else { continue };
        let m = d.me();
        let id = crate::engine::source::individual_model_id(&m.who);
        let at = Transform::from_translation(to_bevy(d.pos(), d.body.pos.z));
        let label = if a.id == w.mate { "squad mate".to_string() } else { a.name.clone() };
        let mut cx = SpawnCx { commands: &mut commands, meshes: &mut meshes, mats: &mut mats };
        if let Some(e) = registry.spawn(&mut cx, &id, m.traits.length_m(), at, &label) {
            commands.entity(e).insert((CrewView(a.id), LocoIntent::default(), crate::engine::gait::IndividualTraits(m.traits.clone())));
        }
    }
    for i in 0..h.humans.len() + h.pets.len() {
        commands.spawn((
            Chip(i),
            Node { position_type: PositionType::Absolute, padding: UiRect::axes(Val::Px(7.0), Val::Px(2.0)), ..default() },
            BackgroundColor(Color::srgb(0.95, 0.8, 0.2)),
            Visibility::Hidden,
            children![(Text::new(""), text(TEXT_SIZE, Color::srgb(0.1, 0.06, 0.04)))],
        ));
    }
    let mut n = panel();
    n.right = Val::Px(8.0);
    n.top = Val::Px(8.0);
    n.max_width = Val::Px(430.0);
    commands.spawn((DevPanel, n, BackgroundColor(PANEL_BG), panel_border(), children![(Text::new(""), text(SMALL_SIZE - 2.0, INK))]));
    println!("dev: drawn: {} people, {} pets, {} crew, {} cars, {} garage doors, {} things", h.humans.len(), h.pets.len(), world.modules.crew.animals.len(), h.plan.cars.len(), h.plan.garage_doors.len(), h.plan.things.len());
}

fn keys(input: Res<ButtonInput<KeyCode>>, mut w: ResMut<DevWorld>, map: Res<crate::sandbox::SandboxMap>) {
    let me = w.player();
    let p = w.pos_of(me);
    if input.just_pressed(KeyCode::KeyT) {
        if w.sim.world().modules.humans.eating(me).is_some() {
            w.pending.push(Command::StopEating);
        } else if let Some(t) = w.reachable_thing(p) {
            w.pending.push(Command::Eat { thing: t });
        } else {
            w.log.push("nothing to eat in reach".into());
        }
    }
    if input.just_pressed(KeyCode::KeyK) {
        match w.reachable_thing(p) {
            Some(t) => w.pending.push(Command::Knock { thing: t }),
            None => w.log.push("nothing to knock over in reach".into()),
        }
    }
    if input.just_pressed(KeyCode::KeyZ) {
        match w.decoy_call(&map.0, p) {
            Some(c) => w.pending.push(c),
            None => w.log.push("nobody outside to draw off".into()),
        }
    }
    if input.just_pressed(KeyCode::KeyX) {
        let mate = w.mate;
        w.pending.push(call(CallKind::Send(Errand::Follow), mate, p));
    }
    if input.just_pressed(KeyCode::KeyB) {
        w.show_sight = !w.show_sight;
    }
}

/// Bodies that move by the sim's controller are drawn where their bodies are; a teleport (out of a door, out of a
/// car) snaps.
fn ease_to(tf: &mut Transform, target: Vec3, dt: f32) {
    tf.translation = tf.translation.lerp(target, (dt * 15.0).min(1.0));
    if tf.translation.distance(target) > 2.0 {
        tf.translation = target;
    }
}

fn sync_people(time: Res<Time>, w: Res<DevWorld>, mut q: Query<(&PersonView, &mut Transform, &mut Visibility, &mut Locomotion, &mut PersonPose)>) {
    let dt = time.delta_secs();
    let world = w.sim.world();
    let h = &world.modules.humans;
    for (pv, mut tf, mut vis, mut loco, mut pose) in &mut q {
        let p = &h.humans[pv.0];
        let s = &p.life;
        let shown = p.presence == Presence::Outside;
        *vis = if shown { Visibility::Inherited } else { Visibility::Hidden };
        let b = world.shared.bodies.get(&p.id);
        let target = to_bevy(b.map_or(MapVec2::new(0.0, 0.0), |b| b.pos), b.map_or(0.0, |b| b.z));
        ease_to(&mut tf, target, dt);
        tf.rotation = tf.rotation.slerp(yaw_of(s.facing), (dt * 10.0).min(1.0));
        loco.phase += s.speed * dt * 4.0;
        loco.pace = (s.speed / 1.4).min(1.3);
        loco.sneak = 0.0;
        pose.sitting = matches!(s.posture, Posture::Sitting { .. });
        pose.head_yaw = s.head_deg.to_radians();
        pose.arms_up = matches!(s.reaction, Reaction::Shoo { .. });
    }
}

fn sync_pets(time: Res<Time>, w: Res<DevWorld>, mut q: Query<(&PetView, &mut Transform, &mut Visibility, &mut LocoIntent)>) {
    let dt = time.delta_secs();
    let world = w.sim.world();
    let h = &world.modules.humans;
    for (pv, mut tf, mut vis, mut li) in &mut q {
        let p = &h.pets[pv.0];
        *vis = if p.presence == Presence::Outside { Visibility::Inherited } else { Visibility::Hidden };
        let b = world.shared.bodies.get(&p.id);
        let target = to_bevy(b.map_or(MapVec2::new(0.0, 0.0), |b| b.pos), b.map_or(0.0, |b| b.z));
        ease_to(&mut tf, target, dt);
        tf.rotation = tf.rotation.slerp(yaw_of(p.life.facing), (dt * 10.0).min(1.0));
        // The gait from the pet's body, as the player's and the crew's: walk, run, climb, leap.
        if let Some(d) = world.shared.movers.drivers.get(&p.id) {
            *li = crate::engine::intent_of_body(d);
        }
    }
}

/// The crew's bodies, and what their animation should be doing: the same [`LocoIntent`] the player's animal gets,
/// from the same body state.
fn sync_crew(w: Res<DevWorld>, mut q: Query<(&CrewView, &mut Transform, &mut Visibility, &mut LocoIntent)>) {
    let world = w.sim.world();
    for (cv, mut tf, mut vis, mut li) in &mut q {
        let Some(d) = world.shared.movers.drivers.get(&cv.0) else { continue };
        *vis = if world.shared.movers.is_parked(cv.0) { Visibility::Hidden } else { Visibility::Inherited };
        tf.translation = to_bevy(d.pos(), d.body.pos.z);
        tf.rotation = yaw_of(MapVec2::new(d.body.heading.cos(), d.body.heading.sin()));
        let intent = crate::engine::intent_of_body(d);
        *li = intent;
    }
}

fn sync_cars(w: Res<DevWorld>, mut q: Query<(&CarView, &mut Transform, &mut Visibility)>) {
    let cars = &w.sim.world().modules.humans.cars;
    for (cv, mut tf, mut vis) in &mut q {
        let c = &cars[cv.0];
        match (!c.away).then_some((c.pos, c.heading)) {
            Some((p, h)) => {
                *vis = Visibility::Inherited;
                tf.translation = to_bevy(p, 0.0);
                tf.rotation = Quat::from_rotation_y(h.y.atan2(h.x));
            }
            None => *vis = Visibility::Hidden,
        }
    }
}

fn sync_doors(w: Res<DevWorld>, mut q: Query<(&DoorView, &mut Transform)>) {
    for (dv, mut tf) in &mut q {
        let hh = &w.sim.world().modules.humans;
        let d = &hh.plan.garage_doors[dv.0];
        let open = hh.doors[dv.0].0;
        let len = (d.b.x - d.a.x).hypot(d.b.y - d.a.y);
        let h = d.height_m * (1.0 - open * 0.9);
        let mid = MapVec2::new((d.a.x + d.b.x) * 0.5, (d.a.y + d.b.y) * 0.5);
        tf.translation = to_bevy(mid, d.height_m - h * 0.5);
        tf.rotation = Quat::from_rotation_y((d.b.y - d.a.y).atan2(d.b.x - d.a.x));
        tf.scale = Vec3::new(len, h.max(0.05), 0.08);
    }
}

fn sync_things(w: Res<DevWorld>, mut meshes: ResMut<Assets<Mesh>>, mut q: Query<(&mut ThingView, &Mesh3d, &mut Transform)>) {
    for (mut tv, mesh, mut tf) in &mut q {
        let hh = &w.sim.world().modules.humans;
        let st = &hh.things[tv.i];
        let now = (st.seeds, (st.plant * 4.0).ceil() as u8, st.knocked);
        if now == tv.shown {
            continue;
        }
        if now.0 != tv.shown.0 || now.1 != tv.shown.1 {
            let _ = meshes.insert(mesh.0.id(), thing_geo(&w, tv.i).into_mesh());
        }
        if now.2 && !tv.shown.2 {
            // Over on its side.
            let t = &hh.plan.things[tv.i];
            tf.rotation *= Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
            tf.translation.y += t.radius_m * 0.9;
        }
        tv.shown = now;
    }
}

fn chips(
    w: Res<DevWorld>,
    people: Query<(&PersonView, &Transform)>,
    pets: Query<(&PetView, &Transform)>,
    camera: Query<(&Camera, &GlobalTransform), With<FollowCamera>>,
    mut q: Query<(&Chip, &mut Node, &mut Visibility, &mut BackgroundColor, &Children)>,
    mut texts: Query<&mut Text>,
) {
    let Ok((cam, cam_tf)) = camera.single() else { return };
    let h = &w.sim.world().modules.humans;
    let n = h.humans.len();
    for (chip, mut node, mut vis, mut bg, children) in &mut q {
        *vis = Visibility::Hidden;
        let (presence, alert, at, up) = if chip.0 < n {
            let Some((_, tf)) = people.iter().find(|(p, _)| p.0 == chip.0) else { continue };
            (h.humans[chip.0].presence, h.humans[chip.0].mind.alert, tf.translation, 2.1)
        } else {
            let Some((_, tf)) = pets.iter().find(|(p, _)| p.0 == chip.0 - n) else { continue };
            (h.pets[chip.0 - n].presence, h.pets[chip.0 - n].mind.alert, tf.translation, 0.9)
        };
        if presence != Presence::Outside {
            continue;
        }
        let (glyph, col) = match alert {
            Alert::Unaware => continue,
            Alert::Curious => ("?", Color::srgb(0.98, 0.85, 0.25)),
            Alert::Searching => ("??", Color::srgb(0.98, 0.6, 0.2)),
            Alert::Chasing => ("!", Color::srgb(0.95, 0.25, 0.2)),
        };
        let Ok(p) = cam.world_to_viewport(cam_tf, at + Vec3::Y * up) else { continue };
        node.left = Val::Px(p.x - 10.0);
        node.top = Val::Px(p.y - 20.0);
        bg.0 = col;
        *vis = Visibility::Inherited;
        for c in children.iter() {
            if let Ok(mut t) = texts.get_mut(c) {
                **t = glyph.to_string();
            }
        }
    }
}

fn panel_text(w: Res<DevWorld>, q: Query<&Children, With<DevPanel>>, mut texts: Query<&mut Text>) {
    let world = w.sim.world();
    let h = &world.modules.humans;
    let me = w.player();
    let here = w.pos_of(me);
    let mut s = format!("{}   (real time: {:.0} s)\n", w.clock_label(), w.clock);
    let indoors = h.humans.iter().filter(|p| p.presence == Presence::Indoors).count();
    let away = h.humans.iter().filter(|p| p.presence == Presence::Away).count();
    s.push_str(&format!("{} people in {} homes: {} indoors, {} away, out of doors:\n", h.humans.len(), h.households.len(), indoors, away));
    // The people out of doors nearest the player.
    let mut out: Vec<usize> = (0..h.humans.len()).filter(|&i| h.humans[i].presence == Presence::Outside || !matches!(h.humans[i].life.reaction, Reaction::Routine)).collect();
    out.sort_by(|a, b| dist(w.pos_of(h.humans[*a].id), here).total_cmp(&dist(w.pos_of(h.humans[*b].id), here)));
    for &i in out.iter().take(6) {
        let p = &h.humans[i];
        let r = &h.plan.residents[p.resident as usize];
        let doing = match &p.life.reaction {
            Reaction::Routine => r.plan.get(p.life.act).map_or("-".to_string(), |a| if a.why.is_empty() { a.kind.label().to_string() } else { a.why.clone() }),
            Reaction::Look { .. } => "looking round".into(),
            Reaction::Investigate { .. } => "going to look".into(),
            Reaction::Chase { target, .. } => format!("CHASING {}", if *target == me { "YOU" } else if *target == w.mate { "the squad mate" } else { "an animal" }),
            Reaction::Shoo { .. } => "shooing".into(),
            Reaction::Return { .. } => "going back".into(),
        };
        s.push_str(&format!("  {} ({}, {:.0} m): {doing}  [noticed you {:.0}%]\n", r.name, r.role.name(), dist(w.pos_of(p.id), here), (p.mind.awareness_of(me) * 100.0).min(150.0)));
    }
    let pets_out = h.pets.iter().filter(|p| p.presence == Presence::Outside).count();
    s.push_str(&format!("{} pets, {} out\n", h.pets.len(), pets_out));
    let order = world.modules.calls.order_of(w.mate);
    s.push_str(&format!("squad mate: {}\n", order.map_or("its own business".to_string(), |o| if o.kind == CallKind::Send(Errand::Decoy) { o.phase.name().to_string() } else { o.kind.name().to_string() })));
    if let Some(t) = h.eating(me) {
        s.push_str(&format!("eating from the {} ({} seeds left)\n", h.plan.things[t as usize].kind.name(), h.things[t as usize].seeds));
    } else if let Some(t) = w.reachable_thing(here) {
        let st = &h.things[t as usize];
        s.push_str(&format!("in reach: {} ({} seeds)  T eat  K knock over\n", h.plan.things[t as usize].kind.name(), st.seeds));
    }
    s.push_str("Z decoy   X recall   B what they see\n");
    for l in w.log.iter().rev().take(6).rev() {
        // "[  12.34s Sat 14:00:12, spring] text" -> "14:00:12 text"
        let text = l.split_once("] ").map_or(l.as_str(), |(_, t)| t);
        let time = l.split(", ").next().and_then(|a| a.rsplit(' ').next()).unwrap_or("");
        s.push_str(&format!("{time} {}\n", text.chars().take(64).collect::<String>()));
    }
    for children in &q {
        for c in children.iter() {
            if let Ok(mut t) = texts.get_mut(c) {
                **t = s.clone();
            }
        }
    }
}

fn dist(a: MapVec2, b: MapVec2) -> f32 {
    (a.x - b.x).hypot(a.y - b.y)
}

fn sight_cones(w: Res<DevWorld>, mut gizmos: Gizmos) {
    if !w.show_sight {
        return;
    }
    let world = w.sim.world();
    let h = &world.modules.humans;
    for r in 0..h.humans.len() {
        if h.humans[r].presence != Presence::Outside {
            continue;
        }
        let (eye, z, look) = h.eye(&world.shared, r);
        let s = h.plan.residents[h.humans[r].resident as usize].senses;
        let range = s.vision_m * 0.5;
        for (deg, col) in [(s.focus_deg, Color::srgb(1.0, 0.3, 0.2)), (s.near_deg, Color::srgb(1.0, 0.7, 0.2)), (s.side_deg, Color::srgb(1.0, 1.0, 0.4))] {
            for sgn in [-1.0_f32, 1.0] {
                let (sn, cs) = (sgn * deg).to_radians().sin_cos();
                let d = MapVec2::new(look.x * cs - look.y * sn, look.x * sn + look.y * cs);
                let end = MapVec2::new(eye.x + d.x * range, eye.y + d.y * range);
                gizmos.line(to_bevy(eye, z), to_bevy(end, 0.2), col);
            }
        }
    }
}

fn end_of_script(time: Res<Time>, w: Res<DevWorld>, mut ending: ResMut<Ending>, mut exit: MessageWriter<AppExit>) {
    if w.script.is_none() || !w.finished() {
        return;
    }
    let now = time.elapsed_secs();
    let at = *ending.at.get_or_insert(now);
    if now - at >= LINGER_S {
        let code = super::verdict(&w);
        exit.write(if code == ExitCode::SUCCESS { AppExit::Success } else { AppExit::Error(std::num::NonZeroU8::new(2).unwrap()) });
        ending.at = Some(f32::MAX);
    }
}
