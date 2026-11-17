//! Engine tests. The dummy source and the dummy animator live here, in this one file: they register through
//! the public API only, which is the point of the test (nothing else is edited to add a model or an animation).

use std::sync::{Arc, Mutex};

use bevy::prelude::*;

use super::anim::{AnimInput, Animation, Animator, LocoIntent, LocoState};
use super::crowd::{Crowd, CrowdCell, CrowdNear};
use super::source::{ModelRegistry, ModelSource, SpawnCx};
use super::style::{ActiveStyle, MatRole, Style, StyleRegistry, StyleRole};
use super::EnginePlugin;
use crate::camera::FollowCamera;
use crate::models::Locomotion;

fn app() -> App {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, AssetPlugin::default(), bevy::input::InputPlugin))
        .init_asset::<Mesh>()
        .init_asset::<StandardMaterial>()
        .add_plugins(EnginePlugin)
        // A fixed 60 Hz frame, so animation smoothing does what it does in the game.
        .insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(std::time::Duration::from_millis(16)));
    app
}

/// Press the style key from inside the frame (the input plugin clears presses made outside it).
#[derive(Resource, Default)]
struct PressStyleKey(bool);

fn press_style_key(mut want: ResMut<PressStyleKey>, mut keys: ResMut<ButtonInput<KeyCode>>) {
    if std::mem::take(&mut want.0) {
        keys.press(super::style::STYLE_KEY);
    } else {
        keys.release(super::style::STYLE_KEY);
    }
}

/// A model from a source nobody else knows about: a box on a pivot.
struct DummySource;

impl ModelSource for DummySource {
    fn name(&self) -> &str {
        "dummy"
    }
    fn has(&self, id: &str) -> bool {
        id == "dummy:box"
    }
    fn natural_size_m(&self, _id: &str) -> Option<f32> {
        Some(1.0)
    }
    fn spawn(&self, cx: &mut SpawnCx, id: &str, size_m: f32, at: Transform, name: &str) -> Option<Entity> {
        if !self.has(id) {
            return None;
        }
        let root = cx.commands.spawn((Name::new(name.to_string()), at.with_scale(Vec3::splat(size_m)), Visibility::default())).id();
        let mesh = cx.meshes.add(Mesh::from(Cuboid::new(1.0, 0.5, 1.0)).with_inserted_attribute(
            Mesh::ATTRIBUTE_COLOR,
            vec![[1.0_f32, 1.0, 1.0, 1.0]; 24],
        ));
        let mat = cx.mats.add(StandardMaterial::default());
        let part = cx.commands.spawn((Mesh3d(mesh), MeshMaterial3d(mat), StyleRole(MatRole::Creature), Transform::from_xyz(0.0, 0.25, 0.0))).id();
        cx.commands.entity(root).add_child(part);
        Some(root)
    }
}

#[test]
fn a_dummy_model_source_registers_and_renders_without_editing_other_modules() {
    let mut app = app();
    app.world_mut().resource_mut::<ModelRegistry>().register(Box::new(DummySource));
    {
        let reg = app.world().resource::<ModelRegistry>();
        assert!(reg.has("dummy:box"));
        assert_eq!(reg.source_name("dummy:box"), Some("dummy"));
        // The built-in source is still there.
        assert_eq!(reg.source_name("raccoon"), Some("procedural"));
        assert!(!reg.has("no such model"));
    }
    app.world_mut().resource_mut::<ActiveStyle>().0 = Style::pastel_stub();
    // Spawn one directly...
    app.add_systems(Startup, |mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>, mut mats: ResMut<Assets<StandardMaterial>>, reg: Res<ModelRegistry>| {
        let mut cx = SpawnCx { commands: &mut commands, meshes: &mut meshes, mats: &mut mats };
        reg.spawn(&mut cx, "dummy:box", 2.0, Transform::from_xyz(1.0, 0.0, 0.0), "direct").unwrap();
    });
    // ...and put five in the crowd, with a camera among them.
    app.world_mut().spawn((FollowCamera, Transform::from_xyz(0.0, 1.0, 0.0)));
    for i in 0..5 {
        app.world_mut().resource_mut::<Crowd>().add("dummy:box", Transform::from_xyz(2.0 + i as f32, 0.0, 0.0), 1.0);
    }
    app.update();
    app.update();
    let w = app.world_mut();
    let named: Vec<String> = w.query::<&Name>().iter(w).map(|n| n.as_str().to_string()).collect();
    assert!(named.iter().any(|n| n == "direct"), "{named:?}");
    // The crowd drew them: some near as full models, the rest merged, all through the dummy source.
    let near = w.query::<&CrowdNear>().iter(w).count();
    let cells = w.query::<&CrowdCell>().iter(w).count();
    assert_eq!(near, 3, "near_max full models");
    assert_eq!(cells, 1, "the other two merge into one mesh");
    // Every mesh got the active style's tint (it rendered under the style, not unstyled).
    let handles: Vec<Handle<StandardMaterial>> = w.query::<&MeshMaterial3d<StandardMaterial>>().iter(w).map(|m| m.0.clone()).collect();
    assert!(!handles.is_empty());
    let want = Style::pastel_stub().palette.creature_tint.to_linear();
    let mats = w.resource::<Assets<StandardMaterial>>();
    for h in handles {
        let c = mats.get(&h).unwrap().base_color.to_linear();
        assert!((c.red - want.red).abs() < 1e-5, "material not skinned: {c:?}");
    }
}

/// Records every state it is given.
struct Recorder(Arc<Mutex<Vec<LocoState>>>);

impl Animator for Recorder {
    fn name(&self) -> &str {
        "recorder"
    }
    fn apply(&mut self, input: &AnimInput, pose: &mut Locomotion) {
        self.0.lock().unwrap().push(input.state);
        pose.pace = 0.25;
    }
}

#[test]
fn a_dummy_animation_receives_each_locomotion_state() {
    let mut app = app();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let e = app
        .world_mut()
        .spawn((LocoIntent::default(), Locomotion::default(), Animation(Box::new(Recorder(seen.clone())))))
        .id();
    for state in LocoState::ALL {
        app.world_mut().entity_mut(e).insert(LocoIntent { state, speed: 1.0, stride: 3.0 });
        app.update();
    }
    assert_eq!(*seen.lock().unwrap(), LocoState::ALL.to_vec(), "one call per state, in order");
    assert_eq!(app.world().get::<Locomotion>(e).unwrap().pace, 0.25, "the animator's pose reached the rig input");
}

#[test]
fn the_builtin_gait_animator_gives_every_state_a_pose() {
    let mut app = app();
    let e = app.world_mut().spawn((LocoIntent::default(), Locomotion::default())).id();
    let mut poses = Vec::new();
    for state in LocoState::ALL {
        app.world_mut().entity_mut(e).insert(LocoIntent { state, speed: 2.0, stride: 3.0 });
        for _ in 0..30 {
            app.update();
        }
        let l = app.world().get::<Locomotion>(e).unwrap();
        poses.push((state, l.pace, l.sneak, l.flying));
    }
    let get = |s: LocoState| poses.iter().find(|p| p.0 == s).unwrap();
    assert!(get(LocoState::Idle).1 < 0.2, "idle stands: {:?}", get(LocoState::Idle));
    assert!(get(LocoState::Sneak).2 > 0.5, "sneak crouches");
    assert!(get(LocoState::Airborne).3, "airborne spreads");
    assert!(get(LocoState::Squeeze).2 > 0.5, "squeeze flattens");
}

#[test]
fn the_current_style_is_the_look_the_game_always_had() {
    let s = Style::current();
    assert_eq!((s.materials.map_roughness, s.materials.map_reflectance), (0.92, 0.1));
    assert_eq!((s.materials.water_roughness, s.materials.water_reflectance), (0.12, 0.6));
    assert_eq!(s.materials.creature_roughness, 0.95);
    assert_eq!((s.lighting.sun_scale, s.lighting.ambient_scale, s.lighting.fog_scale), (1.0, 1.0, 1.0));
    assert!(s.lighting.shadows && s.post.bloom == 0.12 && s.post.saturation == 1.0 && s.palette.sky_amount == 0.0);
}

#[test]
fn the_style_key_cycles_styles_and_reskins_materials() {
    let mut app = app();
    app.init_resource::<PressStyleKey>()
        .add_systems(Update, (press_style_key, super::style::cycle_style_on_key, super::style::apply_style).chain());
    let mat = app.world_mut().resource_mut::<Assets<StandardMaterial>>().add(StandardMaterial::default());
    app.world_mut().spawn((StyleRole(MatRole::Map), MeshMaterial3d(mat.clone())));
    app.update();
    assert_eq!(app.world().resource::<ActiveStyle>().0.id, "current");
    let roughness = |app: &App| app.world().resource::<Assets<StandardMaterial>>().get(&mat).unwrap().perceptual_roughness;
    assert_eq!(roughness(&app), 0.92);
    let ids = app.world().resource::<StyleRegistry>().ids();
    for round in 1..=ids.len() {
        app.world_mut().resource_mut::<PressStyleKey>().0 = true;
        app.update();
        app.update();
        assert_eq!(app.world().resource::<ActiveStyle>().0.id, ids[round % ids.len()], "round {round}");
    }
    // A style registered later is part of the cycle, with no other change.
    let mut mine = Style::current();
    mine.id = "mine";
    mine.materials.map_roughness = 0.5;
    app.world_mut().resource_mut::<StyleRegistry>().register(mine);
    app.world_mut().resource_mut::<PressStyleKey>().0 = true;
    app.update();
    app.update();
    assert_eq!(app.world().resource::<ActiveStyle>().0.id, "pastel-stub");
    app.world_mut().resource_mut::<PressStyleKey>().0 = true;
    app.update();
    app.update();
    assert_eq!(app.world().resource::<ActiveStyle>().0.id, "mine");
    assert_eq!(roughness(&app), 0.5);
}

/// 200 members cost a handful of meshes, not 200 models' worth: full rigs only for the nearest few.
#[test]
fn a_crowd_of_200_costs_a_bounded_number_of_meshes() {
    let mut app = app();
    app.world_mut().spawn((FollowCamera, Transform::from_xyz(0.0, 1.0, 0.0)));
    let ids = ["raccoon", "red_fox", "brown_rat", "rock_pigeon", "human:child", "pet:tabby-cat"];
    for i in 0..200 {
        let a = i as f32 * 2.399;
        let r = 4.0 + (i % 50) as f32 * 1.4;
        let id = ids[i % ids.len()];
        let size = app.world().resource::<ModelRegistry>().natural_size_m(id).unwrap();
        app.world_mut().resource_mut::<Crowd>().add(id, Transform::from_xyz(a.cos() * r, 0.0, a.sin() * r), size);
    }
    app.update();
    app.update();
    let w = app.world_mut();
    let meshes = w.query::<&Mesh3d>().iter(w).count();
    let (near, cells) = (w.query::<&CrowdNear>().iter(w).count(), w.query::<&CrowdCell>().iter(w).count());
    assert_eq!(near, 3);
    assert!((1..=16).contains(&cells), "{cells} cells");
    assert!(meshes < 60, "{meshes} meshes for 200 models");
    // Nothing is lost: every member is in a rig or a cell.
    assert_eq!(w.resource::<Crowd>().members.len(), 200);
}
