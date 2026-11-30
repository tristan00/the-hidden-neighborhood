
use std::process::ExitCode;

use bevy::app::AppExit;
use bevy::prelude::*;
use sim::map::Vec2 as MapVec2;
use mechanics::calls::{CallKind, Errand};
use sim::humans::{Alert, PetKind, Posture, Presence, Reaction};
use mechanics::Command;

use super::{call, DevWorld};
use crate::camera::FollowCamera;
use crate::engine::gait::IndividualTraits;
use crate::engine::track::{Behind, Track};
use crate::engine::{LocoIntent, LocoState, ModelRegistry, SpawnCx};
use crate::geom::{rgb, to_bevy, Geo};
use crate::people::{self, Act, Doing};
use crate::ui::style::{panel, panel_border, text, INK, PANEL_BG, SMALL_SIZE, TEXT_SIZE};
use crate::Settings;

const LINGER_S: f32 = 2.5;
const FLIGHT_M: f32 = 6.0;
const SIGHT_STEPS: u32 = 40;
const DEN_SIDES: usize = 18;
const DEN_BACK_M: f32 = 1.0;
const DEN_SCALE: f32 = 0.75;

#[derive(Component)]
struct PersonView(sim::EntityId);
#[derive(Component)]
struct CarView(usize, usize);
#[derive(Component)]
struct DoorView(usize);
#[derive(Component)]
struct CrewView(sim::EntityId);
#[derive(Component)]
struct PetView(sim::EntityId);
#[derive(Component)]
struct Chip(sim::EntityId);
#[derive(Component)]
struct DevPanel;

#[derive(Resource, Default)]
struct Ending {
    at: Option<f32>,
}

pub fn run_window(built: super::Built, settings: Settings) -> ExitCode {
    let mut app = App::new();
    app.add_plugins(crate::screen::plugins("Urban Life - dev level", &settings));
    let super::Built { map, world, player, .. } = built;
    crate::sandbox::configure(&mut app, map, settings);
    app.insert_resource(crate::sandbox::PresetDriver(Some(player))).insert_resource(world).add_plugins(DevViewPlugin);
    match app.run() {
        AppExit::Success => ExitCode::SUCCESS,
        AppExit::Error(c) => ExitCode::from(c.get()),
    }
}

#[derive(Component)]
struct DenView(MapVec2);

fn sync_dens(mut commands: Commands, w: Res<DevWorld>, mut meshes: ResMut<Assets<Mesh>>, mut mats: ResMut<Assets<StandardMaterial>>, q: Query<(Entity, &DenView)>) {
    let live: Vec<MapVec2> = w.sim().modules.squads.squads.iter().filter(|s| s.is_live()).map(|s| s.hq).collect();
    for (e, _) in q.iter().filter(|(_, d)| !live.contains(&d.0)) {
        commands.entity(e).despawn();
    }
    for at in live.into_iter().filter(|at| !q.iter().any(|(_, d)| d.0 == *at)) {
        let mut earth = Geo::default();
        earth.colour(rgb(92, 70, 48));
        let ring = |r: f32, h: f32, k: usize| {
            let a = k as f32 / DEN_SIDES as f32 * std::f32::consts::TAU;
            let lump = 1.0 + (0.12 * (a * 3.0 + at.x).sin() + 0.08 * (a * 5.0 + at.y).cos()) * (1.0 - a.sin().max(0.0)) * (r / 0.95);
            Vec3::new(a.cos() * r * lump, h * lump, a.sin() * r * lump)
        };
        let rings = [(1.0, -0.6), (0.95, -0.1), (0.8, 0.16), (0.55, 0.36), (0.25, 0.46), (0.0, 0.48)];
        for pair in rings.windows(2) {
            for k in 0..DEN_SIDES {
                let (a, b, c, d) = (ring(pair[0].0, pair[0].1, k), ring(pair[0].0, pair[0].1, k + 1), ring(pair[1].0, pair[1].1, k + 1), ring(pair[1].0, pair[1].1, k));
                earth.quad(a, b, c, d, (a + c) * 0.5 + Vec3::Y * 0.4);
            }
        }
        earth.colour(rgb(12, 10, 9));
        let face = |x: f32, y: f32| ((if y > 0.16 { 0.8 - 1.25 * (y - 0.16) } else { 0.8 + 0.577 * (0.16 - y) }).powi(2) - x * x).sqrt() + 0.015;
        for k in 0..DEN_SIDES {
            let p = |k: usize| {
                let a = k as f32 / DEN_SIDES as f32 * std::f32::consts::TAU;
                let (x, y) = (a.cos() * 0.2, 0.18 + a.sin() * 0.14);
                Vec3::new(x, y, face(x, y))
            };
            earth.tri(Vec3::new(0.0, 0.18, face(0.0, 0.18)), p(k), p(k + 1), Vec3::new(0.0, 0.6, 0.8));
        }
        let map = w.sim().map();
        let spot = |k: u32| {
            let a = k as f32 * std::f32::consts::FRAC_PI_4;
            (a, MapVec2::new(at.x + a.cos() * DEN_BACK_M, at.y + a.sin() * DEN_BACK_M))
        };
        let worth = |p: MapVec2| {
            let crowd = map.props.iter().filter(|q| (q.pos.x - p.x).hypot(q.pos.y - p.y) < 1.0).count() + map.fences.iter().filter(|f| sim::map::dist_to_boundary(&f.points, p) < 0.9).count();
            (map.is_blocked(p) as u32 * 10 + crowd as u32 * 3) as f32 + (map.walking_height(p) - map.walking_height(at)).abs()
        };
        let (a, back) = (0..8).map(spot).min_by(|x, y| worth(x.1).total_cmp(&worth(y.1))).expect("eight ways");
        let placed = Transform::from_translation(to_bevy(back, map.walking_height(back))).with_rotation(Quat::from_rotation_y(a - std::f32::consts::FRAC_PI_2)).with_scale(Vec3::splat(DEN_SCALE));
        let mat = mats.add(StandardMaterial { perceptual_roughness: 1.0, ..default() });
        commands.spawn((DenView(at), Mesh3d(meshes.add(earth.into_mesh())), MeshMaterial3d(mat), placed));
    }
}

pub struct LiveViewPlugin;

impl Plugin for LiveViewPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, spawn_town.after(crate::sandbox::spawn_world)).add_systems(
            Update,
            (
                sync_dens,
                (sync_people, sync_pets, sync_cars, sync_doors, crate::furnishings::sync, roster, sync_crew, chips).chain().after(crate::sandbox::drive_player).before(crate::engine::gait::drive_gait),
            ),
        );
    }
}

pub struct DevViewPlugin;

impl Plugin for DevViewPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Ending>()
            .add_plugins(LiveViewPlugin)
            .add_systems(Startup, spawn_panel)
            .add_systems(Update, (keys.before(crate::sandbox::drive_player), (panel_text, sight_cones, end_of_script).after(crate::sandbox::drive_player)));
    }
}

fn yaw_of(h: MapVec2) -> Quat {
    Quat::from_rotation_y((-h.x).atan2(h.y))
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
        let mut cx = SpawnCx { commands: &mut commands, meshes: &mut meshes, mats: &mut mats };
        if let Some(e) = registry.spawn(&mut cx, &id, r.height_m, at, &r.name) {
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
        let mut cx = SpawnCx { commands: &mut commands, meshes: &mut meshes, mats: &mut mats };
        if let Some(e) = registry.spawn(&mut cx, id, pp.length_m, at, &pp.name) {
            commands.entity(e).insert((PetView(p.id), LocoIntent::default(), Track::default(), IndividualTraits(sim::humans::pet_traits(pp))));
        }
    }
    for (i, c) in h.plan.cars.iter().enumerate() {
        let parked = crate::car::Parked::new(w.sim().map(), MapVec2::new(0.0, 0.0), MapVec2::new(1.0, 0.0), c.length_m, c.width_m, c.look);
        let e = fleet.spawn(&mut commands, &mut meshes, &parked);
        commands.entity(e).insert((Transform::default(), Visibility::Hidden, CarView(i, parked.form()), Name::new(format!("car {i}"))));
    }
    for i in 0..h.plan.garage_doors.len() {
        let mut g = Geo::default();
        g.colour(rgb(220, 218, 210));
        g.cuboid(Vec3::ZERO, Vec3::ONE, 0.0);
        commands.spawn((Mesh3d(meshes.add(g.into_mesh())), MeshMaterial3d(lit.clone()), Transform::default(), DoorView(i), Name::new(format!("garage door {i}"))));
    }
    crate::furnishings::spawn(&mut commands, &mut meshes, &made, &leaf, w.sim());
    for id in h.humans.iter().map(|p| p.id).chain(h.pets.iter().map(|p| p.id)) {
        commands.spawn((
            Chip(id),
            Node { position_type: PositionType::Absolute, padding: UiRect::axes(Val::Px(7.0), Val::Px(2.0)), ..default() },
            BackgroundColor(Color::srgb(0.95, 0.8, 0.2)),
            Visibility::Hidden,
            children![(Text::new(""), text(TEXT_SIZE, Color::srgb(0.1, 0.06, 0.04)))],
        ));
    }
    println!("dev: drawn: {} people, {} pets, {} cars, {} garage doors, {} things", h.humans.len(), h.pets.len(), h.plan.cars.len(), h.plan.garage_doors.len(), h.plan.things.len());
}

fn spawn_panel(mut commands: Commands) {
    let mut n = panel();
    n.right = Val::Px(8.0);
    n.top = Val::Px(8.0);
    n.max_width = Val::Px(430.0);
    commands.spawn((DevPanel, n, BackgroundColor(PANEL_BG), panel_border(), children![(Text::new(""), text(SMALL_SIZE - 2.0, INK))]));
}

fn roster(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>, mut mats: ResMut<Assets<StandardMaterial>>, registry: Res<ModelRegistry>, w: Res<DevWorld>, views: Query<(Entity, &CrewView)>) {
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
            None => (a.def().id.clone(), crate::models::species_length_m(&a.def().id)),
        };
        let label = if Some(a.id) == w.mate { "squad mate".to_string() } else { a.name.clone() };
        let mut cx = SpawnCx { commands: &mut commands, meshes: &mut meshes, mats: &mut mats };
        if let Some(e) = registry.spawn(&mut cx, &id, length, Transform::from_translation(to_bevy(body.pos, body.z)), &label) {
            commands.entity(e).insert((CrewView(a.id), LocoIntent::default(), Track::default()));
            if let Some(d) = driver {
                commands.entity(e).insert(IndividualTraits(d.me().traits.clone()));
            }
        }
    }
}

fn keys(input: Res<ButtonInput<KeyCode>>, mut w: ResMut<DevWorld>, map: Res<crate::sandbox::SandboxMap>) {
    let me = w.player();
    let p = w.pos_of(me);
    if input.just_pressed(KeyCode::KeyT) {
        if w.sim().world().modules.humans.eating(me).is_some() {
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
    if let (true, Some(mate)) = (input.just_pressed(KeyCode::KeyX), w.mate) {
        w.pending.push(call(CallKind::Send(Errand::Follow), mate, p));
    }
    if input.just_pressed(KeyCode::KeyB) {
        w.show_sight = !w.show_sight;
    }
}

const PERSON_WALK_MS: f32 = 1.4;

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
            *vis = Visibility::Hidden;
            continue;
        };
        let s = &p.life;
        let spot = home.iter().position(|q| q.id == p.id).map(|k| spots[k]);
        *vis = if p.presence == Presence::Outside || spot.is_some() { Visibility::Inherited } else { Visibility::Hidden };
        let b = world.shared.bodies.get(&p.id);
        let target = spot.map_or_else(|| to_bevy(b.map_or(MapVec2::new(0.0, 0.0), |b| b.pos), b.map_or(0.0, |b| b.z)), |s| s.0);
        let bed = spot.and_then(|s| s.1);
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

fn sync_pets(time: Res<Time>, w: Res<DevWorld>, behind: Res<Behind>, shown: Res<crate::indoor::IndoorShown>, mut q: Query<(&PetView, &mut Transform, &mut Visibility, &mut LocoIntent, &mut Track, Option<&IndividualTraits>)>) {
    let dt = time.delta_secs();
    let world = w.sim().world();
    let h = &world.modules.humans;
    let home: Vec<&sim::humans::Pet> = h.pets.iter().filter(|p| p.presence == Presence::Indoors && p.life.inside.is_some() && p.life.inside == shown.building.map(|b| b as u32)).collect();
    let who: Vec<(MapVec2, Option<&str>, bool, f32)> = home.iter().map(|p| (w.pos_of(p.id), None, false, 0.0)).collect();
    let spots = shown.building.map_or(Vec::new(), |bi| crate::indoor::spots(w.sim().map(), bi, &who));
    for (pv, mut tf, mut vis, mut li, mut track, traits) in &mut q {
        let Some(p) = h.pets.iter().find(|p| p.id == pv.0) else {
            *vis = Visibility::Hidden;
            continue;
        };
        let spot = home.iter().position(|q| q.id == p.id).map(|k| spots[k].0);
        *vis = if p.presence == Presence::Outside || spot.is_some() { Visibility::Inherited } else { Visibility::Hidden };
        match world.shared.movers.drivers.get(&p.id).filter(|_| spot.is_none() && !world.shared.movers.is_parked(p.id)) {
            Some(d) => *li = track.follow(d, behind.rest, dt, &mut tf),
            None => {
                let at = spot.or_else(|| world.shared.bodies.get(&p.id).map(|b| to_bevy(b.pos, b.z))).unwrap_or(tf.translation);
                *li = track.ease(&mut tf, at, yaw_of(p.life.facing), walk_of(traits), dt);
            }
        }
    }
}

fn sync_crew(time: Res<Time>, w: Res<DevWorld>, behind: Res<Behind>, mut q: Query<(&CrewView, &mut Transform, &mut Visibility, &mut LocoIntent, &mut Track, Option<&IndividualTraits>)>) {
    let world = w.sim().world();
    let dt = time.delta_secs();
    for (cv, mut tf, mut vis, mut li, mut track, traits) in &mut q {
        if let Some(d) = world.shared.movers.drivers.get(&cv.0) {
            *vis = if world.shared.movers.is_parked(cv.0) { Visibility::Hidden } else { Visibility::Inherited };
            *li = track.follow(d, behind.rest, dt, &mut tf);
        } else if let (Some(b), Some(a)) = (world.shared.bodies.get(&cv.0), w.sim().modules.crew.animal(cv.0)) {
            let height = if a.airborne { FLIGHT_M } else { w.sim().map().walking_height(b.pos) };
            *li = track.ease(&mut tf, to_bevy(b.pos, height), yaw_of(b.heading), walk_of(traits), dt);
            if a.airborne {
                li.state = LocoState::Airborne;
            }
        }
    }
}

fn sync_cars(w: Res<DevWorld>, mut q: Query<(&CarView, &mut Transform, &mut Visibility)>) {
    let cars = &w.sim().world().modules.humans.cars;
    for (cv, mut tf, mut vis) in &mut q {
        let c = &cars[cv.0];
        match (!c.away).then_some((c.pos, c.heading)) {
            Some((p, h)) => {
                *vis = Visibility::Inherited;
                *tf = crate::car::pose(w.sim().map(), cv.1, p, h);
            }
            None => *vis = Visibility::Hidden,
        }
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

fn chips(
    w: Res<DevWorld>,
    people: Query<(&PersonView, &Transform, &Visibility), Without<Chip>>,
    pets: Query<(&PetView, &Transform, &Visibility), Without<Chip>>,
    camera: Query<(&Camera, &GlobalTransform), With<FollowCamera>>,
    mut q: Query<(&Chip, &mut Node, &mut Visibility, &mut BackgroundColor, &Children)>,
    mut texts: Query<&mut Text>,
    scale: Res<UiScale>,
    driver: Res<crate::drive::Driver>,
    covered: Option<Res<crate::prefs::Covered>>,
    mm: Res<crate::minimap::Minimap>,
) {
    let Ok((cam, cam_tf)) = camera.single() else { return };
    let h = &w.sim().world().modules.humans;
    for (chip, mut node, mut vis, mut bg, children) in &mut q {
        *vis = Visibility::Hidden;
        let person = h.humans.iter().find(|p| p.id == chip.0).map(|p| (p.mind.alert, 2.1));
        let Some((alert, up)) = person.or_else(|| h.pets.iter().find(|p| p.id == chip.0).map(|p| (p.mind.alert, 0.9))) else { continue };
        let seen = people.iter().find(|(p, ..)| p.0 == chip.0).map(|(_, tf, v)| (tf.translation, *v)).or_else(|| pets.iter().find(|(p, ..)| p.0 == chip.0).map(|(_, tf, v)| (tf.translation, *v)));
        let Some((at, Visibility::Inherited)) = seen else { continue };
        let (glyph, col) = match alert {
            Alert::Unaware => continue,
            Alert::Curious => ("?", Color::srgb(0.98, 0.85, 0.25)),
            Alert::Searching => ("??", Color::srgb(0.98, 0.6, 0.2)),
            Alert::Chasing => ("!", Color::srgb(0.95, 0.25, 0.2)),
        };
        let (eye, head) = (cam_tf.translation(), at + Vec3::Y * up);
        let walled = (1..SIGHT_STEPS).any(|k| crate::drive::near_wall(&driver.world, eye.lerp(head, k as f32 / SIGHT_STEPS as f32), 0.0));
        if walled || covered.as_ref().is_some_and(|c| c.0) || mm.big {
            continue;
        }
        let Ok(p) = cam.world_to_viewport(cam_tf, head) else { continue };
        node.left = Val::Px(p.x / scale.0 - 10.0);
        node.top = Val::Px(p.y / scale.0 - 20.0);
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
    let world = w.sim().world();
    let h = &world.modules.humans;
    let me = w.player();
    let here = w.pos_of(me);
    let mut s = format!("{}   (real time: {:.0} s)\n", w.clock_label(), w.clock);
    let indoors = h.humans.iter().filter(|p| p.presence == Presence::Indoors).count();
    let away = h.humans.iter().filter(|p| p.presence == Presence::Away).count();
    s.push_str(&format!("{} people in {} homes: {} indoors, {} away, out of doors:\n", h.humans.len(), h.households.len(), indoors, away));
    let mut out: Vec<usize> = (0..h.humans.len()).filter(|&i| h.humans[i].presence == Presence::Outside || !matches!(h.humans[i].life.reaction, Reaction::Routine)).collect();
    out.sort_by(|a, b| dist(w.pos_of(h.humans[*a].id), here).total_cmp(&dist(w.pos_of(h.humans[*b].id), here)));
    for &i in out.iter().take(6) {
        let p = &h.humans[i];
        let r = &h.plan.residents[p.resident as usize];
        let doing = match &p.life.reaction {
            Reaction::Routine => r.plan.get(p.life.act).map_or("-".to_string(), |a| if a.why.is_empty() { a.kind.label().to_string() } else { a.why.clone() }),
            Reaction::Look { .. } => "looking round".into(),
            Reaction::Investigate { .. } => "going to look".into(),
            Reaction::Chase { target, .. } => format!("CHASING {}", if *target == me { "YOU" } else if Some(*target) == w.mate { "the squad mate" } else { "an animal" }),
            Reaction::Shoo { .. } => "shooing".into(),
            Reaction::Return { .. } => "going back".into(),
        };
        s.push_str(&format!("  {} ({}, {:.0} m): {doing}  [noticed you {:.0}%]\n", r.name, r.role.name(), dist(w.pos_of(p.id), here), (p.mind.awareness_of(me) * 100.0).min(150.0)));
    }
    let pets_out = h.pets.iter().filter(|p| p.presence == Presence::Outside).count();
    s.push_str(&format!("{} pets, {} out\n", h.pets.len(), pets_out));
    let order = w.mate.and_then(|mate| w.sim().modules.calls.order_of(mate));
    s.push_str(&format!("squad mate: {}\n", order.map_or("its own business".to_string(), |o| if o.kind == CallKind::Send(Errand::Decoy) { o.phase.name().to_string() } else { o.kind.name().to_string() })));
    if let Some(t) = h.eating(me) {
        s.push_str(&format!("eating from the {} ({} seeds left)\n", h.plan.things[t as usize].kind.name(), h.things[t as usize].seeds));
    } else if let Some(t) = w.reachable_thing(here) {
        let st = &h.things[t as usize];
        s.push_str(&format!("in reach: {} ({} seeds)  T eat  K knock over\n", h.plan.things[t as usize].kind.name(), st.seeds));
    }
    s.push_str("Z decoy   X recall   B what they see\n");
    for l in w.log.iter().rev().take(6).rev() {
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
