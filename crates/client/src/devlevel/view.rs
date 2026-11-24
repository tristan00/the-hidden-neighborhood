//! The dev level in a window: the sandbox (map, camera, the player's animal) plus the town drawn from the
//! [`DevWorld`]: people (sitting, standing, walking, running, hidden indoors or away), cars on their drives, garage
//! doors opening, the things (pots with their seeds and seedlings, knocked over or not, bins, the garden chair and
//! table, what grows in the raised beds), the squad mate, alert chips over people, what they see (B), and a panel
//! with the clock, the people, the squad and the log.

use std::process::ExitCode;

use bevy::app::AppExit;
use bevy::prelude::*;
use sim::map::Vec2 as MapVec2;
use sim::town::{Alert, Growing, Order, Posture, Reaction, ThingKind, TownCommand};

use super::{DevWorld, MATE};
use crate::camera::FollowCamera;
use crate::drive::Driver;
use crate::engine::{ModelRegistry, SpawnCx};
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
#[derive(Component)]
struct MateView(usize);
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
                    (sync_people, sync_cars, sync_doors, sync_things, sync_mates, chips, panel_text, sight_cones, end_of_script).after(crate::sandbox::drive_player),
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
    let t = &w.town.plan.things[i];
    let st = &w.town.things[i];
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
    for (i, r) in w.town.plan.residents.iter().enumerate() {
        let s = &w.town.residents[i];
        let at = Transform::from_translation(to_bevy(s.pos, 0.0)).with_rotation(yaw_of(s.facing));
        let id = if i % 2 == 0 { "human:resident" } else { "human:neighbour" };
        let mut cx = SpawnCx { commands: &mut commands, meshes: &mut meshes, mats: &mut mats };
        if let Some(e) = registry.spawn(&mut cx, id, r.height_m, at, &r.name) {
            commands.entity(e).insert((PersonView(i), PersonPose::default()));
        }
    }
    for (i, c) in w.town.plan.cars.iter().enumerate() {
        let mut g = Geo::default();
        crate::world_mesh::car(&mut g, MapVec2::new(0.0, 0.0), MapVec2::new(1.0, 0.0), c.length_m, c.width_m, c.look);
        commands.spawn((Mesh3d(meshes.add(g.into_mesh())), MeshMaterial3d(lit.clone()), Transform::default(), Visibility::Hidden, CarView(i), Name::new(format!("car {i}"))));
    }
    for (i, d) in w.town.plan.garage_doors.iter().enumerate() {
        let mut g = Geo::default();
        g.colour(rgb(220, 218, 210));
        g.cuboid(Vec3::ZERO, Vec3::ONE, 0.0);
        let _ = d;
        commands.spawn((Mesh3d(meshes.add(g.into_mesh())), MeshMaterial3d(lit.clone()), Transform::default(), DoorView(i), Name::new(format!("garage door {i}"))));
    }
    for i in 0..w.town.plan.things.len() {
        let t = &w.town.plan.things[i];
        let g = thing_geo(&w, i);
        let st = &w.town.things[i];
        commands.spawn((
            Mesh3d(meshes.add(g.into_mesh())),
            MeshMaterial3d(lit.clone()),
            Transform::from_translation(to_bevy(t.pos, 0.0)).with_rotation(yaw_of(t.facing)),
            ThingView { i, shown: (st.seeds, (st.plant * 4.0).ceil() as u8, st.knocked) },
            Name::new(format!("{} {i}", t.kind.name())),
        ));
    }
    for (i, m) in w.mates.iter().enumerate() {
        let id = crate::engine::source::individual_model_id(&m.me().who);
        let at = Transform::from_translation(to_bevy(m.pos(), m.body.pos.z));
        let mut cx = SpawnCx { commands: &mut commands, meshes: &mut meshes, mats: &mut mats };
        if let Some(e) = registry.spawn(&mut cx, &id, m.traits().length_m(), at, "squad mate") {
            commands.entity(e).insert(MateView(i));
        }
    }
    for i in 0..w.town.plan.residents.len() {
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
    println!("dev: town drawn: {} people, {} cars, {} garage doors, {} things", w.town.plan.residents.len(), w.town.plan.cars.len(), w.town.plan.garage_doors.len(), w.town.plan.things.len());
}

fn keys(input: Res<ButtonInput<KeyCode>>, mut w: ResMut<DevWorld>, driver: Option<Res<Driver>>, map: Res<crate::sandbox::SandboxMap>) {
    let Some(d) = driver else { return };
    let p = d.pos();
    if input.just_pressed(KeyCode::KeyT) {
        if w.town.eating(0).is_some() {
            w.pending.push(TownCommand::StopEating { critter: 0 });
        } else if let Some(t) = w.reachable_thing(p) {
            w.pending.push(TownCommand::Eat { critter: 0, thing: t });
        } else {
            w.log.push("nothing to eat in reach".into());
        }
    }
    if input.just_pressed(KeyCode::KeyK) {
        match w.reachable_thing(p) {
            Some(t) => w.pending.push(TownCommand::Knock { critter: 0, thing: t }),
            None => w.log.push("nothing to knock over in reach".into()),
        }
    }
    if input.just_pressed(KeyCode::KeyZ) {
        match w.decoy_order(&map.0, p) {
            Some(o) => w.pending.push(TownCommand::Order { mate: MATE, order: o }),
            None => w.log.push("nobody outside to draw off".into()),
        }
    }
    if input.just_pressed(KeyCode::KeyX) {
        w.pending.push(TownCommand::Order { mate: MATE, order: Order::Follow });
    }
    if input.just_pressed(KeyCode::KeyB) {
        w.show_sight = !w.show_sight;
    }
}

fn sync_people(time: Res<Time>, w: Res<DevWorld>, mut q: Query<(&PersonView, &mut Transform, &mut Visibility, &mut Locomotion, &mut PersonPose)>) {
    let dt = time.delta_secs();
    for (pv, mut tf, mut vis, mut loco, mut pose) in &mut q {
        let s = &w.town.residents[pv.0];
        let shown = s.inside.is_none() && matches!(s.posture, Posture::Standing | Posture::Sitting { .. });
        *vis = if shown { Visibility::Inherited } else { Visibility::Hidden };
        let target = to_bevy(s.pos, 0.0);
        tf.translation = tf.translation.lerp(target, (dt * 15.0).min(1.0));
        if tf.translation.distance(target) > 2.0 {
            tf.translation = target;
        }
        tf.rotation = tf.rotation.slerp(yaw_of(s.facing), (dt * 10.0).min(1.0));
        loco.phase += s.speed * dt * 4.0;
        loco.pace = (s.speed / 1.4).min(1.3);
        loco.sneak = 0.0;
        pose.sitting = matches!(s.posture, Posture::Sitting { .. });
        pose.head_yaw = s.head_deg.to_radians();
        pose.arms_up = matches!(s.reaction, Reaction::Shoo { .. });
    }
}

fn sync_cars(w: Res<DevWorld>, mut q: Query<(&CarView, &mut Transform, &mut Visibility)>) {
    for (cv, mut tf, mut vis) in &mut q {
        match w.town.car_shown(cv.0) {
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
        let d = &w.town.plan.garage_doors[dv.0];
        let open = w.town.doors[dv.0].0;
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
        let st = &w.town.things[tv.i];
        let now = (st.seeds, (st.plant * 4.0).ceil() as u8, st.knocked);
        if now == tv.shown {
            continue;
        }
        if now.0 != tv.shown.0 || now.1 != tv.shown.1 {
            let _ = meshes.insert(mesh.0.id(), thing_geo(&w, tv.i).into_mesh());
        }
        if now.2 && !tv.shown.2 {
            // Over on its side.
            let t = &w.town.plan.things[tv.i];
            tf.rotation *= Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
            tf.translation.y += t.radius_m * 0.9;
        }
        tv.shown = now;
    }
}

fn sync_mates(w: Res<DevWorld>, mut q: Query<(&MateView, &mut Transform)>) {
    for (mv, mut tf) in &mut q {
        let m = &w.mates[mv.0];
        tf.translation = to_bevy(m.pos(), m.body.pos.z);
        let h = MapVec2::new(m.body.heading.cos(), m.body.heading.sin());
        tf.rotation = yaw_of(h);
    }
}

fn chips(
    w: Res<DevWorld>,
    people: Query<(&PersonView, &Transform)>,
    camera: Query<(&Camera, &GlobalTransform), With<FollowCamera>>,
    mut q: Query<(&Chip, &mut Node, &mut Visibility, &mut BackgroundColor, &Children)>,
    mut texts: Query<&mut Text>,
) {
    let Ok((cam, cam_tf)) = camera.single() else { return };
    for (chip, mut node, mut vis, mut bg, children) in &mut q {
        *vis = Visibility::Hidden;
        let Some((_, tf)) = people.iter().find(|(p, _)| p.0 == chip.0) else { continue };
        let s = &w.town.residents[chip.0];
        if s.inside.is_some() || !matches!(s.posture, Posture::Standing | Posture::Sitting { .. }) {
            continue;
        }
        let (glyph, col) = match w.town.alert(chip.0) {
            Alert::Calm => continue,
            Alert::Curious => ("?", Color::srgb(0.98, 0.85, 0.25)),
            Alert::Searching => ("??", Color::srgb(0.98, 0.6, 0.2)),
            Alert::Chasing => ("!", Color::srgb(0.95, 0.25, 0.2)),
        };
        let Ok(p) = cam.world_to_viewport(cam_tf, tf.translation + Vec3::Y * 2.1) else { continue };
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

fn panel_text(w: Res<DevWorld>, driver: Option<Res<Driver>>, q: Query<&Children, With<DevPanel>>, mut texts: Query<&mut Text>) {
    let mut s = format!("{}   (real time: {:.0} s)\n", w.town.clock_label(), w.clock);
    for (i, r) in w.town.plan.residents.iter().enumerate() {
        let st = &w.town.residents[i];
        let doing = match &st.reaction {
            Reaction::Routine => r.plan.get(st.act).map_or("-".to_string(), |a| if a.why.is_empty() { a.kind.label().to_string() } else { a.why.clone() }),
            Reaction::Look { .. } => "looking round".into(),
            Reaction::Investigate { .. } => "going to look".into(),
            Reaction::Chase { critter, .. } => format!("CHASING {}", if *critter == 0 { "YOU" } else { "the squad mate" }),
            Reaction::Shoo { .. } => "shooing".into(),
            Reaction::Return { .. } => "going back".into(),
        };
        let aw = st.awareness[0];
        if w.town.outdoors(i) || !matches!(st.reaction, Reaction::Routine) {
            s.push_str(&format!("{} ({}): {doing}  [noticed you {:.0}%]\n", r.name, r.role.name(), (aw * 100.0).min(150.0)));
        } else {
            s.push_str(&format!("{}: {doing}\n", r.name));
        }
    }
    for (i, _) in w.mates.iter().enumerate() {
        let g = w.town.mate_goal(MATE + i as u8);
        s.push_str(&format!("squad mate: {}\n", g.map_or("-", |g| g.doing)));
    }
    if let Some(d) = driver {
        if let Some(t) = w.town.eating(0) {
            s.push_str(&format!("eating from the {} ({} seeds left)\n", w.town.plan.things[t as usize].kind.name(), w.town.things[t as usize].seeds));
        } else if let Some(t) = w.reachable_thing(d.pos()) {
            let st = &w.town.things[t as usize];
            s.push_str(&format!("in reach: {} ({} seeds)  T eat  K knock over\n", w.town.plan.things[t as usize].kind.name(), st.seeds));
        }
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

fn sight_cones(w: Res<DevWorld>, mut gizmos: Gizmos) {
    if !w.show_sight {
        return;
    }
    for r in 0..w.town.residents.len() {
        if !w.town.outdoors(r) {
            continue;
        }
        let (eye, z, look) = w.town.eye(r);
        let s = w.town.plan.residents[r].senses;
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
