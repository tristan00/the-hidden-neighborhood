use std::process::ExitCode;

use bevy::app::AppExit;
use bevy::prelude::*;
use mechanics::crew::Activity;
use mechanics::survival::Cargo;
use mechanics::Command;
use sim::humans::{PetKind, Posture, Presence, Reaction, StrikeStage};
use sim::map::Vec2 as MapVec2;

use super::DevWorld;
use crate::engine::gait::IndividualTraits;
use crate::engine::track::{Behind, Track};
use crate::engine::{LocoIntent, ModelRegistry};
use crate::geom::{rgb, to_bevy, Geo};
use crate::people::{self, Act, Doing};
use crate::ui::style::{panel, panel_border, text, INK, PANEL_BG, SMALL_SIZE};
use crate::Settings;

const LINGER_S: f32 = 2.5;
const PERSON_WALK_MS: f32 = 1.4;

#[derive(Component)]
struct PersonView(sim::EntityId);
#[derive(Component)]
struct CarView(usize, usize);
#[derive(Component)]
struct TrafficView(usize, Option<usize>);
#[derive(Component)]
struct DoorView(usize);
#[derive(Component)]
pub(crate) struct CrewView(pub(crate) sim::EntityId);
#[derive(Component)]
pub(crate) struct PetView(pub(crate) sim::EntityId);
#[derive(Component)]
struct DroppedFoodView(usize);
#[derive(Component)]
struct DevPanel;

#[derive(Resource, Default)]
struct Ending {
    at: Option<f32>,
}

#[derive(Component)]
struct CargoView(bool);

fn sync_cargo(
    mut commands: Commands,
    w: Res<DevWorld>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
    player: Query<&Transform, (With<crate::sandbox::SandboxPlayer>, Without<CargoView>)>,
    mut bundles: Query<(Entity, &CargoView, &mut Transform, &mut Visibility)>,
) {
    let p = w.sim();
    let want = if let (Some((cargo, _)), Ok(tf)) = (p.modules.survival.cargo, player.single()) {
        let len = p.world().shared.movers.drivers.get(&p.world().shared.player).map_or(0.5, |d| d.traits().length_m());
        let fwd = tf.rotation * Vec3::NEG_Z;
        let at = tf.translation + fwd * (len * 0.56) + Vec3::Y * (len * 0.28);
        Some((cargo == Cargo::Bedding, Transform::from_translation(at).with_rotation(tf.rotation).with_scale(Vec3::splat((len * 0.32).clamp(0.08, 0.24)))))
    } else {
        None
    };
    for (e, cv, ..) in &bundles {
        if want.is_none_or(|(is_mat, _)| cv.0 != is_mat) {
            commands.entity(e).despawn();
        }
    }
    if let Some((is_mat, tf)) = want {
        if let Some((_, _, mut cur, mut vis)) = bundles.iter_mut().find(|(_, cv, ..)| cv.0 == is_mat) {
            *cur = tf;
            vis.set_if_neq(Visibility::Inherited);
        } else {
            let mut g = Geo::default();
            g.colour(if is_mat { rgb(118, 138, 70) } else { rgb(208, 152, 78) });
            g.cuboid(Vec3::ZERO, Vec3::new(0.9, 0.55, 0.65), 0.0);
            let mat = mats.add(StandardMaterial { perceptual_roughness: 0.85, ..default() });
            commands.spawn((CargoView(is_mat), Mesh3d(meshes.add(g.into_mesh())), MeshMaterial3d(mat), tf));
        }
    }
}

pub struct LiveViewPlugin;

impl Plugin for LiveViewPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(OnEnter(crate::screen::AppPhase::World), spawn_town.in_set(crate::sandbox::WorldEnter::After).run_if(resource_exists::<DevWorld>))
            .add_systems(
                Update,
                (
                    sync_dropped_food,
                    (sync_people, sync_pets, sync_cars, sync_doors, crate::furnishings::sync, roster, sync_crew, sync_cargo)
                        .chain()
                        .after(crate::sandbox::drive_player)
                        .before(crate::engine::gait::drive_gait),
                )
                    .run_if(in_state(crate::screen::AppPhase::World))
                    .run_if(resource_exists::<DevWorld>),
            );
    }
}

pub struct DevViewPlugin;

impl Plugin for DevViewPlugin {
    fn build(&self, app: &mut App) {
        let is_dev = |s: Res<Settings>| s.dev_level.is_some();
        app.init_resource::<Ending>()
            .add_plugins(LiveViewPlugin)
            .add_systems(OnEnter(crate::screen::AppPhase::World), spawn_panel.in_set(crate::sandbox::WorldEnter::After).run_if(is_dev))
            .add_systems(
                Update,
                (keys.before(crate::sandbox::drive_player), (panel_text, sight_cones, end_of_script).after(crate::sandbox::drive_player))
                    .run_if(in_state(crate::screen::AppPhase::World))
                    .run_if(is_dev)
                    .run_if(resource_exists::<DevWorld>),
            );
    }
}

fn yaw_of(h: MapVec2) -> Quat {
    Quat::from_rotation_y((-h.x).atan2(h.y))
}

fn box_vehicle_mesh(kind: sim::humans::VehicleKind, length_m: f32, width_m: f32, look: u32) -> Geo {
    use sim::humans::VehicleKind;
    let mut g = Geo::default();
    let wheels = |g: &mut Geo, xs: [f32; 2], y: f32, d: f32, w: f32| {
        g.colour(rgb(24, 24, 28));
        for sx in xs {
            for sz in [-0.46f32, 0.46] {
                g.cuboid(Vec3::new(length_m * sx, y, width_m * sz), Vec3::new(d, d, w), 0.0);
            }
        }
    };
    if kind == VehicleKind::DeliveryVan {
        let body_c = [rgb(236, 236, 232), rgb(224, 228, 234), rgb(232, 226, 210), rgb(52, 74, 118)][(look as usize) % 4];
        let stripe = [rgb(192, 48, 42), rgb(38, 102, 168), rgb(44, 134, 78), rgb(218, 152, 34)][((look >> 2) as usize) % 4];
        let (box_len, cab_len) = (length_m * 0.64, length_m * 0.34);
        g.colour(body_c);
        g.cuboid(Vec3::new(-length_m * 0.18, 1.45, 0.0), Vec3::new(box_len, 1.95, width_m), 0.0);
        g.cuboid(Vec3::new(length_m * 0.31, 1.12, 0.0), Vec3::new(cab_len, 1.32, width_m * 0.94), 0.0);
        g.colour(stripe);
        g.cuboid(Vec3::new(-length_m * 0.18, 1.15, 0.0), Vec3::new(box_len + 0.02, 0.22, width_m + 0.02), 0.0);
        g.colour(rgb(28, 36, 46));
        g.cuboid(Vec3::new(length_m * 0.45, 1.35, 0.0), Vec3::new(0.14, 0.62, width_m * 0.84), 0.0);
        g.cuboid(Vec3::new(length_m * 0.32, 1.35, 0.0), Vec3::new(cab_len * 0.52, 0.56, width_m * 0.96), 0.0);
        wheels(&mut g, [-0.30, 0.32], 0.36, 0.72, 0.24);
        return g;
    }
    let tram = kind == VehicleKind::Tram;
    let (body_h, floor_y) = if tram { (2.85, 0.35) } else { (2.55, 0.42) };
    let palette = if tram {
        [rgb(186, 48, 42), rgb(44, 118, 168), rgb(214, 164, 38), rgb(52, 134, 88)]
    } else {
        [rgb(38, 92, 168), rgb(184, 42, 42), rgb(46, 128, 76), rgb(218, 148, 32)]
    };
    g.colour(palette[(look as usize) % palette.len()]);
    g.cuboid(Vec3::new(0.0, floor_y + body_h * 0.5, 0.0), Vec3::new(length_m, body_h, width_m), 0.0);
    g.colour(rgb(232, 234, 236));
    g.cuboid(Vec3::new(0.0, floor_y + body_h + 0.07, 0.0), Vec3::new(length_m * 0.96, 0.14, width_m * 0.92), 0.0);
    g.colour(rgb(220, 222, 226));
    g.cuboid(Vec3::new(0.0, floor_y + 0.55, 0.0), Vec3::new(length_m + 0.02, 0.22, width_m + 0.02), 0.0);
    g.colour(rgb(26, 34, 44));
    let (win_y, win_h) = (floor_y + body_h * 0.62, body_h * 0.44);
    g.cuboid(Vec3::new(0.0, win_y, 0.0), Vec3::new(length_m * 0.90, win_h, width_m + 0.03), 0.0);
    g.cuboid(Vec3::new(length_m * 0.5, win_y, 0.0), Vec3::new(0.04, win_h * 1.05, width_m * 0.86), 0.0);
    g.cuboid(Vec3::new(-length_m * 0.5, win_y, 0.0), Vec3::new(0.04, win_h * 0.9, width_m * 0.82), 0.0);
    g.colour(rgb(184, 188, 194));
    g.cuboid(Vec3::new(0.0, floor_y + body_h + 0.24, 0.0), Vec3::new(length_m * 0.32, 0.20, width_m * 0.62), 0.0);
    if tram {
        g.colour(rgb(64, 68, 74));
        g.cuboid(Vec3::new(0.0, floor_y + body_h + 0.52, 0.0), Vec3::new(1.1, 0.36, 0.14), 0.0);
        g.cuboid(Vec3::new(0.0, floor_y + body_h + 0.72, 0.0), Vec3::new(0.16, 0.06, width_m * 0.72), 0.0);
    } else {
        wheels(&mut g, [-0.30, 0.30], 0.44, 0.90, 0.28);
    }
    g
}

fn spawn_town(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
    registry: Res<ModelRegistry>,
    w: Res<DevWorld>,
    made: Res<crate::scene::IndoorMat>,
    mut fleet: ResMut<crate::car::Fleet>,
    leaf: Res<crate::flora::leaves::LeafMat>,
) {
    let lit = mats.add(StandardMaterial { base_color: Color::WHITE, perceptual_roughness: 0.9, ..default() });
    let world = w.sim().world();
    let h = &world.modules.humans;
    for p in &h.humans {
        let r = &h.plan.residents[p.resident as usize];
        let at = Transform::from_translation(to_bevy(w.pos_of(p.id), w.sim().map().walking_height(w.pos_of(p.id)))).with_rotation(yaw_of(p.life.facing));
        let id = people::model_id(r.look, r.age, r.height_m);
        if let Some(e) = registry.spawn(&mut commands, &id, r.height_m, at, &r.name) {
            commands.entity(e).insert((PersonView(p.id), Track::default()));
        }
    }
    for p in &h.pets {
        let pp = &h.plan.pets[p.pet as usize];
        let id = match (pp.kind, pp.look % 2) {
            (PetKind::Dog, 0) => "pet:labrador",
            (PetKind::Dog, _) => "pet:terrier",
            (PetKind::Cat, 0) => "pet:tabby-cat",
            (PetKind::Cat, _) => "pet:black-cat",
        };
        let at = Transform::from_translation(to_bevy(w.pos_of(p.id), w.sim().map().walking_height(w.pos_of(p.id))));
        if let Some(e) = registry.spawn(&mut commands, id, pp.length_m, at, &pp.name) {
            commands.entity(e).insert((PetView(p.id), LocoIntent::default(), Track::default(), IndividualTraits(sim::humans::pet_traits(pp))));
        }
    }
    for (i, c) in h.plan.cars.iter().enumerate() {
        let parked = crate::car::Parked::new(w.sim().map(), MapVec2::new(0.0, 0.0), MapVec2::new(1.0, 0.0), c.length_m, c.width_m, c.look);
        let e = fleet.spawn(&mut commands, &mut meshes, &parked);
        commands.entity(e).insert((Transform::default(), Visibility::Hidden, CarView(i, parked.form()), Name::new(format!("car {i}"))));
    }
    for (i, f) in h.plan.traffic.iter().enumerate() {
        match f.vehicle {
            sim::humans::VehicleKind::Car => {
                let parked = crate::car::Parked::new(w.sim().map(), MapVec2::new(0.0, 0.0), MapVec2::new(1.0, 0.0), f.length_m, f.width_m, f.look);
                let e = fleet.spawn(&mut commands, &mut meshes, &parked);
                commands.entity(e).insert((Transform::default(), Visibility::Hidden, TrafficView(i, Some(parked.form())), Name::new(format!("traffic {i}"))));
            }
            kind => {
                let mesh = meshes.add(box_vehicle_mesh(kind, f.length_m, f.width_m, f.look).into_mesh());
                let mat = mats.add(StandardMaterial { base_color: Color::WHITE, perceptual_roughness: 0.46, ..default() });
                commands.spawn((Mesh3d(mesh), MeshMaterial3d(mat), Transform::default(), Visibility::Hidden, TrafficView(i, None), Name::new(format!("{kind:?} {i}"))));
            }
        }
    }
    for i in 0..h.plan.garage_doors.len() {
        let mut g = Geo::default();
        g.colour(rgb(220, 218, 210));
        g.cuboid(Vec3::ZERO, Vec3::ONE, 0.0);
        commands.spawn((Mesh3d(meshes.add(g.into_mesh())), MeshMaterial3d(lit.clone()), Transform::default(), DoorView(i), Name::new(format!("garage door {i}"))));
    }
    crate::furnishings::spawn(&mut commands, &mut meshes, &made, &leaf, w.sim());
}

fn spawn_panel(mut commands: Commands, mut ending: ResMut<Ending>) {
    ending.at = None;
    let mut n = panel();
    n.right = Val::Px(8.0);
    n.top = Val::Px(8.0);
    n.max_width = Val::Px(430.0);
    commands.spawn((DevPanel, n, BackgroundColor(PANEL_BG), panel_border(), children![(Text::new(""), text(SMALL_SIZE - 2.0, INK))]));
}

fn roster(mut commands: Commands, registry: Res<ModelRegistry>, w: Res<DevWorld>, views: Query<(Entity, &CrewView)>) {
    let world = w.sim().world();
    let animals = &w.sim().modules.crew.animals;
    for (e, v) in &views {
        if !animals.iter().any(|a| a.id == v.0) {
            commands.entity(e).despawn();
        }
    }
    for a in animals.iter().filter(|a| !views.iter().any(|(_, v)| v.0 == a.id)) {
        let Some(body) = world.shared.bodies.get(&a.id) else { continue };
        let driver = world.shared.movers.drivers.get(&a.id);
        let (id, length) = match driver {
            Some(d) => (crate::engine::source::individual_model_id(&d.me().who), d.me().traits.length_m()),
            None => (a.species.data_id().to_string(), crate::models::species_length_m(a.species.data_id())),
        };
        let label = a.name.clone();
        if let Some(e) = registry.spawn(&mut commands, &id, length, Transform::from_translation(to_bevy(body.pos, body.z)), &label) {
            commands.entity(e).insert((CrewView(a.id), LocoIntent::default(), Track::default()));
            if let Some(d) = driver {
                commands.entity(e).insert(IndividualTraits(d.me().traits.clone()));
            }
        }
    }
}

fn keys(input: Res<ButtonInput<KeyCode>>, mut w: ResMut<DevWorld>) {
    let me = w.player();
    let p = w.pos_of(me);
    if input.just_pressed(KeyCode::KeyT) {
        w.pending.push(Command::Eat);
    }
    if input.just_pressed(KeyCode::KeyK) {
        if let Some(t) = w.reachable_thing(p) {
            w.pending.push(Command::Knock { thing: t });
        }
    }
    if input.just_pressed(KeyCode::KeyB) {
        w.show_sight = !w.show_sight;
    }
}

fn walk_of(t: Option<&IndividualTraits>) -> f32 {
    t.map_or(1.0, |t| t.0.walk_ms)
}

fn sync_people(time: Res<Time>, w: Res<DevWorld>, mut shown: ResMut<crate::indoor::IndoorShown>, mut q: Query<(&PersonView, &mut Transform, &mut Visibility, &mut Track, &mut Doing)>) {
    let dt = time.delta_secs();
    let world = w.sim().world();
    let h = &world.modules.humans;
    let home: Vec<&sim::humans::Human> = h.humans.iter().filter(|p| p.presence == Presence::Indoors && p.life.inside.is_some() && p.life.inside == shown.building.map(|b| b as u32)).collect();
    let who: Vec<(MapVec2, Option<&str>, bool, f32)> = home
        .iter()
        .map(|p| {
            let r = &h.plan.residents[p.resident as usize];
            let act = r.plan.get(p.life.act).filter(|_| matches!(p.life.reaction, Reaction::Routine));
            let room = act.and_then(|a| match &a.kind {
                sim::humans::ActKind::Stay { room, .. } => room.as_deref(),
                _ => None,
            });
            (w.pos_of(p.id), room, act.is_some_and(|a| a.asleep), r.height_m)
        })
        .collect();
    let spots = shown.building.map_or(Vec::new(), |bi| crate::indoor::spots(w.sim().map(), bi, &who));
    let rooms = shown.building.and_then(|bi| w.sim().map().interior_of(bi)).map_or(&[][..], |it| &it.rooms[..]);
    let abed = |ri: &usize| spots.iter().any(|s| s.1.is_some() && (s.2 == Some(*ri) || rooms[*ri].kind == sim::map::RoomKind::Bedroom));
    let asleep: Vec<usize> = (0..rooms.len()).filter(abed).collect();
    if shown.asleep != asleep {
        shown.asleep = asleep;
    }
    for (pv, mut tf, mut vis, mut track, mut doing) in &mut q {
        let Some(p) = h.humans.iter().find(|p| p.id == pv.0) else {
            vis.set_if_neq(Visibility::Hidden);
            continue;
        };
        let s = &p.life;
        let spot = home.iter().position(|q| q.id == p.id).map(|k| spots[k]);
        vis.set_if_neq(if p.presence == Presence::Outside || spot.is_some() { Visibility::Inherited } else { Visibility::Hidden });
        let b = world.shared.bodies.get(&p.id);
        let reacting = !matches!(s.reaction, Reaction::Routine);
        let target = match spot {
            Some((pos, _, _)) if !reacting => pos,
            _ => to_bevy(b.map_or(MapVec2::new(0.0, 0.0), |b| b.pos), b.map_or(0.0, |b| b.z)),
        };
        let bed = if reacting { None } else { spot.and_then(|s| s.1) };
        match bed {
            Some(feet) => *tf = Transform::from_translation(target).with_rotation(yaw_of(feet) * Quat::from_rotation_x(std::f32::consts::FRAC_PI_2)),
            None => {
                track.ease(&mut tf, target, yaw_of(s.facing), PERSON_WALK_MS, dt);
            }
        }
        let r = &h.plan.residents[p.resident as usize];
        let act = match &s.reaction {
            _ if bed.is_some() => Act::Lie,
            _ if matches!(s.posture, Posture::Sitting { .. }) => Act::Sit,
            Reaction::Shoo { .. } => Act::Shoo,
            Reaction::Look { .. } | Reaction::Investigate { .. } => Act::Watch,
            Reaction::Routine => r.plan.get(s.act).map_or(Act::Stand, |a| people::act_for(a, r.age)),
            _ => Act::Stand,
        };
        *doing = Doing { act, gaze: s.head_deg.to_radians() };
    }
}

fn sync_pets(time: Res<Time>, w: Res<DevWorld>, behind: Res<Behind>, shown: Res<crate::indoor::IndoorShown>, mut q: Query<(&PetView, &mut Transform, &mut Visibility, &mut LocoIntent, &mut Track, Option<&IndividualTraits>, Option<&mut crate::models::ActionAnim>)>) {
    let dt = time.delta_secs();
    let world = w.sim().world();
    let h = &world.modules.humans;
    let home: Vec<&sim::humans::Pet> = h.pets.iter().filter(|p| p.presence == Presence::Indoors && p.life.inside.is_some() && p.life.inside == shown.building.map(|b| b as u32)).collect();
    let who: Vec<(MapVec2, Option<&str>, bool, f32)> = home.iter().map(|p| (w.pos_of(p.id), None, false, 0.0)).collect();
    let spots = shown.building.map_or(Vec::new(), |bi| crate::indoor::spots(w.sim().map(), bi, &who));
    for (pv, mut tf, mut vis, mut li, mut track, traits, mut anim) in &mut q {
        let Some(p) = h.pets.iter().find(|p| p.id == pv.0) else {
            vis.set_if_neq(Visibility::Hidden);
            continue;
        };
        let spot = home.iter().position(|q| q.id == p.id).map(|k| spots[k].0);
        vis.set_if_neq(if p.presence == Presence::Outside || spot.is_some() { Visibility::Inherited } else { Visibility::Hidden });
        let reacting = !matches!(p.life.reaction, Reaction::Routine);
        match world.shared.movers.drivers.get(&p.id).filter(|_| (spot.is_none() || reacting) && !world.shared.movers.is_parked(p.id)) {
            Some(d) => *li = track.follow(d, behind.rest, dt, &mut tf),
            None => {
                let at = if reacting {
                    world.shared.bodies.get(&p.id).map(|b| to_bevy(b.pos, b.z))
                } else {
                    spot.or_else(|| world.shared.bodies.get(&p.id).map(|b| to_bevy(b.pos, b.z)))
                }
                .unwrap_or(tf.translation);
                *li = track.ease(&mut tf, at, yaw_of(p.life.facing), walk_of(traits), dt);
            }
        }
        if let Some(ref mut an) = anim {
            let tick = world.shared.tick;
            if tick < p.stun_until {
                an.hold(crate::models::Gesture::Flinch);
            } else {
                match &p.life.reaction {
                    Reaction::Stalk { .. } => an.hold(crate::models::Gesture::Crouch),
                    Reaction::Posture { .. } | Reaction::Shoo { .. } => {
                        an.hold(if p.kind == PetKind::Cat { crate::models::Gesture::Hiss } else { crate::models::Gesture::Growl });
                    }
                    Reaction::Strike { stage: StrikeStage::Windup, .. } => an.hold(crate::models::Gesture::Coil),
                    Reaction::Strike { stage: StrikeStage::Lunge, .. } => {
                        an.hold(if p.kind == PetKind::Cat { crate::models::Gesture::Swipe } else { crate::models::Gesture::Bite });
                    }
                    Reaction::Strike { stage: StrikeStage::Recover, .. } => an.hold(crate::models::Gesture::Recover),
                    Reaction::Flee { .. } => an.hold(crate::models::Gesture::Flee),
                    Reaction::Feed { eating: true, .. } => an.hold(crate::models::Gesture::Eat),
                    Reaction::Greet { .. } => an.hold(crate::models::Gesture::Friendly),
                    _ => {}
                }
            }
        }
    }
}

fn sync_dropped_food(
    mut commands: Commands,
    w: Res<DevWorld>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<StandardMaterial>>,
    mut q: Query<(Entity, &DroppedFoodView, &mut Transform)>,
) {
    let list = &w.sim().world().modules.humans.dropped_food;
    for (e, v, _) in &q {
        if v.0 >= list.len() {
            commands.entity(e).despawn();
        }
    }
    for (i, f) in list.iter().enumerate() {
        let tf = Transform::from_translation(to_bevy(f.pos, f.z + 0.06));
        if let Some((_, _, mut cur)) = q.iter_mut().find(|(_, v, _)| v.0 == i) {
            *cur = tf;
        } else {
            let mut g = Geo::default();
            g.colour(rgb(218, 162, 74));
            g.cuboid(Vec3::ZERO, Vec3::new(0.22, 0.11, 0.18), 0.0);
            let mat = mats.add(StandardMaterial { perceptual_roughness: 0.85, ..default() });
            commands.spawn((DroppedFoodView(i), Mesh3d(meshes.add(g.into_mesh())), MeshMaterial3d(mat), tf));
        }
    }
}

fn sync_crew(time: Res<Time>, w: Res<DevWorld>, behind: Res<Behind>, mut q: Query<(&CrewView, &mut Transform, &mut Visibility, &mut LocoIntent, &mut Track, Option<&IndividualTraits>, Option<&mut crate::models::ActionAnim>)>) {
    let world = w.sim().world();
    let dt = time.delta_secs();
    for (cv, mut tf, mut vis, mut li, mut track, traits, anim) in &mut q {
        if let Some(d) = world.shared.movers.drivers.get(&cv.0) {
            vis.set_if_neq(if world.shared.movers.is_parked(cv.0) { Visibility::Hidden } else { Visibility::Inherited });
            *li = track.follow(d, behind.rest, dt, &mut tf);
        } else if let Some(b) = world.shared.bodies.get(&cv.0) {
            let height = w.sim().map().walking_height(b.pos);
            *li = track.ease(&mut tf, to_bevy(b.pos, height), yaw_of(b.heading), walk_of(traits), dt);
        }
        if let (Some(mut an), Some(a)) = (anim, w.sim().modules.crew.animal(cv.0)) {
            if matches!(a.activity, Activity::Foraging) {
                an.hold(crate::models::Gesture::Eat);
            }
        }
    }
}

fn apply_car_pose(
    tf: &mut Transform,
    mut vis: Mut<Visibility>,
    map: &sim::map::MapData,
    away: bool,
    p: MapVec2,
    h: MapVec2,
    form: Option<usize>,
    length_m: f32,
) {
    if away {
        vis.set_if_neq(Visibility::Hidden);
        return;
    }
    vis.set_if_neq(Visibility::Inherited);
    *tf = match form {
        Some(form) => crate::car::pose(map, form, p, h),
        None => {
            let span = length_m * 0.4;
            let z0 = map.ground_height(MapVec2::new(p.x - h.x * span, p.y - h.y * span));
            let z1 = map.ground_height(MapVec2::new(p.x + h.x * span, p.y + h.y * span));
            let pitch = ((z1 - z0) / (2.0 * span)).atan();
            Transform::from_translation(to_bevy(p, (z0 + z1) * 0.5))
                .with_rotation(Quat::from_rotation_y(h.y.atan2(h.x)) * Quat::from_rotation_z(pitch))
        }
    };
}

fn sync_cars(
    w: Res<DevWorld>,
    mut q: Query<(&CarView, &mut Transform, &mut Visibility), Without<TrafficView>>,
    mut tq: Query<(&TrafficView, &mut Transform, &mut Visibility), Without<CarView>>,
) {
    let humans = &w.sim().world().modules.humans;
    let map = w.sim().map();
    for (cv, mut tf, vis) in &mut q {
        let c = &humans.cars[cv.0];
        apply_car_pose(&mut tf, vis, map, c.away, c.pos, c.heading, Some(cv.1), 0.0);
    }
    for (tv, mut tf, vis) in &mut tq {
        let Some(c) = humans.traffic.get(tv.0) else { continue };
        apply_car_pose(&mut tf, vis, map, c.away, c.pos, c.heading, tv.1, humans.plan.traffic[tv.0].length_m);
    }
}

fn sync_doors(w: Res<DevWorld>, mut q: Query<(&DoorView, &mut Transform)>) {
    for (dv, mut tf) in &mut q {
        let hh = &w.sim().world().modules.humans;
        let d = &hh.plan.garage_doors[dv.0];
        let open = hh.doors[dv.0].0;
        let len = (d.b.x - d.a.x).hypot(d.b.y - d.a.y);
        let h = d.height_m * (1.0 - open * 0.9);
        let mid = MapVec2::new((d.a.x + d.b.x) * 0.5, (d.a.y + d.b.y) * 0.5);
        tf.translation = to_bevy(mid, w.sim().map().ground_height(mid) + d.height_m - h * 0.5);
        tf.rotation = Quat::from_rotation_y((d.b.y - d.a.y).atan2(d.b.x - d.a.x));
        tf.scale = Vec3::new(len, h.max(0.05), 0.08);
    }
}

fn panel_text(w: Res<DevWorld>, q: Query<&Children, With<DevPanel>>, mut texts: Query<&mut Text>) {
    let world = w.sim().world();
    let h = &world.modules.humans;
    let me = w.player();
    let here = w.pos_of(me);
    let mut s = format!("{}   ({:.0} s)\n", w.clock_label(), w.clock);
    let mut out: Vec<usize> = (0..h.humans.len()).filter(|&i| h.humans[i].presence == Presence::Outside || !matches!(h.humans[i].life.reaction, Reaction::Routine)).collect();
    out.sort_by(|a, b| dist(w.pos_of(h.humans[*a].id), here).total_cmp(&dist(w.pos_of(h.humans[*b].id), here)));
    for &i in out.iter().take(6) {
        let p = &h.humans[i];
        let r = &h.plan.residents[p.resident as usize];
        s.push_str(&format!("  {} ({:.0} m): {:?} [{:.0}%]\n", r.name, dist(w.pos_of(p.id), here), p.life.reaction, (p.mind.awareness_of(me) * 100.0).min(150.0)));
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
    let world = w.sim().world();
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
