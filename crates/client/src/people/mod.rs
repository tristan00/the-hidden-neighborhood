mod body;
mod garb;
mod head;
mod look;
mod motion;
mod shape;

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use bevy::asset::{embedded_asset, embedded_path, AssetPath};
use bevy::camera::primitives::Aabb;
use bevy::math::Vec3A;
use bevy::camera::visibility::{NoAutoAabb, VisibilityRange};
use bevy::mesh::skinning::{SkinnedMesh, SkinnedMeshInverseBindposes};
use bevy::pbr::{ExtendedMaterial, MaterialExtension};
use bevy::prelude::*;
use bevy::render::render_resource::AsBindGroup;
use bevy::shader::ShaderRef;

use crate::camera::FollowCamera;
use crate::geom::{rgb, to_bevy, Geo, Ring};
use body::*;
use look::{Bag, Look};
pub use motion::{Act, Doing};
use motion::{Frame, Motion, PROPS};
use shape::{ramp, Sheet};
use sim::map::{centroid, dist_seg, dist_to_boundary, dist_to_way, point_in_polygon, vary, BuildingKind, MapData, StreetClass, Vec2 as MapVec2, YardKind};

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[require(Doing)]
pub struct Figure {
    pub look: u32,
    pub age: u8,
    pub cm: u16,
}

impl Figure {
    pub fn parse(id: &str) -> Option<Figure> {
        let mut it = id.strip_prefix("person:")?.split(':').map(|v| v.parse::<u32>().ok());
        let (look, age, cm) = (it.next()??, it.next()??, it.next()??);
        Some(Figure { look, age: age.min(110) as u8, cm: cm.clamp(70, 215) as u16 })
    }
    pub fn height(&self) -> f32 {
        self.cm as f32 / 100.0
    }
}

pub fn model_id(look: u32, age: u8, height_m: f32) -> String {
    format!("person:{look}:{age}:{}", (height_m * 100.0).round() as u32)
}

#[derive(Asset, AsBindGroup, Reflect, Debug, Clone, Default)]
pub struct PersonExt {}

impl MaterialExtension for PersonExt {
    fn fragment_shader() -> ShaderRef {
        ShaderRef::Path(AssetPath::from_path_buf(embedded_path!("person.wesl")).with_source("embedded"))
    }

    fn prepass_fragment_shader() -> ShaderRef {
        Self::fragment_shader()
    }
}

type PersonMaterial = ExtendedMaterial<StandardMaterial, PersonExt>;

const REACH: [f32; 4] = [0.0, 10.0, 26.0, 120.0];
const DETAIL: [f32; 3] = [0.86, 0.5, 0.25];
const BUILD_M: f32 = 110.0;
const AT_ONCE: usize = 6;

struct Cut {
    sheets: [Sheet; 3],
    frame: Frame,
}

fn cut(fig: Figure) -> Cut {
    let l = Look::of(fig.look, fig.age, fig.height());
    let b = Body::new(&l.build);
    let sheets = DETAIL.map(|fine| garb::Tailor { b: &b, l: &l, fine, s: Sheet::default() }.make());
    let h = b.h;
    let ease = l.jacket.map_or(l.top.ease, |j| j.ease);
    let frame = Frame {
        h,
        at: b.at,
        side: b.f.tubes[TORSO].reach(b.y(0.53), std::f32::consts::FRAC_PI_2) / h + ease / h * 0.8,
        waist: b.f.tubes[TORSO].reach(b.y(0.61), std::f32::consts::FRAC_PI_2) / h + ease / h * 0.8,
        leg: b.at[joint(0, THIGH)].distance(b.at[joint(0, FOOT)]),
        elder: ramp(62.0, 88.0, l.age),
        heavy: l.build.fat.max(0.0),
        child: b.child,
        female: b.female,
        habit: l.habit,
        seed: l.seed,
        laden: l.bag.0 == Bag::Tote,
    };
    Cut { sheets, frame }
}

struct Fitted {
    meshes: [Handle<Mesh>; 3],
    bind: Handle<SkinnedMeshInverseBindposes>,
    frame: Frame,
}

#[derive(Resource)]
struct Wardrobe {
    cloth: Handle<PersonMaterial>,
    kit: Handle<StandardMaterial>,
    props: [Handle<Mesh>; PROPS],
    fitted: HashMap<Figure, Arc<Fitted>>,
    cutting: Vec<(Figure, Arc<OnceLock<Cut>>)>,
}

impl FromWorld for Wardrobe {
    fn from_world(world: &mut World) -> Wardrobe {
        let base = StandardMaterial { perceptual_roughness: 0.9, diffuse_transmission: 0.1, alpha_mode: AlphaMode::Mask(0.5), cull_mode: None, double_sided: true, ..default() };
        let cloth = world.resource_mut::<Assets<PersonMaterial>>().add(ExtendedMaterial { base, extension: PersonExt {} });
        let kit = world.resource_mut::<Assets<StandardMaterial>>().add(StandardMaterial { perceptual_roughness: 0.4, ..default() });
        let mut phone = Geo::default();
        phone.colour(rgb(20, 21, 24)).cuboid(Vec3::ZERO, Vec3::new(0.072, 0.15, 0.008), 0.0);
        phone.colour(rgb(40, 58, 84)).cuboid(Vec3::Z * 0.001, Vec3::new(0.066, 0.143, 0.008), 0.0);
        let mut can = Geo::default();
        can.colour(rgb(58, 108, 78)).lathe(Vec3::new(0.0, -0.34, -0.02), &[(0.0, 0.0), (0.1, 0.0), (0.105, 0.02), (0.105, 0.19), (0.1, 0.205), (0.04, 0.225), (0.0, 0.225)], 22);
        can.tube(&[(Vec3::new(0.0, -0.3, -0.11), 0.016), (Vec3::new(0.0, -0.22, -0.24), 0.014), (Vec3::new(0.0, -0.1, -0.34), 0.013), (Vec3::new(0.0, -0.085, -0.365), 0.035), (Vec3::new(0.0, -0.08, -0.375), 0.0)], 10);
        can.tube(&[(Vec3::new(0.0, -0.14, -0.1), 0.009), (Vec3::new(0.0, -0.03, -0.06), 0.011), (Vec3::new(0.0, 0.0, 0.0), 0.012), (Vec3::new(0.0, -0.06, 0.09), 0.011), (Vec3::new(0.0, -0.2, 0.085), 0.009)], 8);
        let mut cane = Geo::default();
        cane.colour(rgb(74, 48, 30)).tube(&[(Vec3::new(0.0, 0.0, 0.075), 0.011), (Vec3::new(0.0, 0.004, 0.0), 0.013), (Vec3::new(0.0, -0.01, -0.03), 0.012), (Vec3::new(0.0, -0.06, -0.035), 0.0105), (Vec3::new(0.0, -0.82, -0.035), 0.009)], 8);
        cane.colour(rgb(24, 24, 26)).tube(&[(Vec3::new(0.0, -0.8, -0.035), 0.013), (Vec3::new(0.0, -0.84, -0.035), 0.015)], 8);
        let mut rake = Geo::default();
        rake.colour(rgb(142, 108, 68)).tube(&[(Vec3::new(0.0, 0.32, 0.0), 0.013), (Vec3::new(0.0, -1.34, 0.0), 0.013)], 8);
        rake.colour(rgb(60, 92, 66)).cuboid(Vec3::new(0.0, -1.35, 0.0), Vec3::new(0.4, 0.03, 0.025), 0.0);
        for k in 0..9 {
            rake.cuboid(Vec3::new((k as f32 - 4.0) * 0.048, -1.4, 0.015), Vec3::new(0.01, 0.1, 0.008), 0.0);
        }
        let mut mower = Geo::default();
        mower.colour(rgb(168, 42, 36)).blob_smooth(Vec3::new(0.0, 0.2, -1.02), Vec3::new(0.26, 0.11, 0.3), 8, 16);
        mower.colour(rgb(34, 35, 38)).lathe(Vec3::new(0.0, 0.26, -1.02), &[(0.12, 0.0), (0.12, 0.1), (0.08, 0.14), (0.0, 0.14)], 14);
        for x in [-0.25, 0.25] {
            for z in [-1.24, -0.78] {
                mower.tube(&[(Vec3::new(x - 0.025, 0.085, z), 0.0), (Vec3::new(x - 0.025, 0.085, z), 0.085), (Vec3::new(x + 0.025, 0.085, z), 0.085), (Vec3::new(x + 0.025, 0.085, z), 0.0)], 14);
            }
            let x = x * 0.75;
            mower.tube(&[(Vec3::new(x, 0.22, -0.8), 0.012), (Vec3::new(x, 0.92, -0.36), 0.012), (Vec3::new(x * 0.9, 0.97, -0.34), 0.013)], 8);
        }
        mower.tube(&[(Vec3::new(-0.19, 0.95, -0.345), 0.016), (Vec3::new(0.19, 0.95, -0.345), 0.016)], 8);
        let mut tote = Geo::default();
        let sack = [(-0.56, 0.015, 0.12), (-0.55, 0.045, 0.15), (-0.45, 0.055, 0.165), (-0.3, 0.045, 0.165), (-0.2, 0.022, 0.17), (-0.19, 0.016, 0.168)];
        tote.colour(rgb(196, 186, 160)).loft(&sack.map(|(y, x, z)| Ring::boxy(Vec3::new(0.0, y, 0.0), z, x, 4.0)), 20, Vec3::X, &|t, _| if t > 0.95 { rgb(120, 112, 92) } else { rgb(196, 186, 160) });
        for x in [-0.014, 0.014] {
            tote.tube(&[(Vec3::new(x, -0.2, -0.085), 0.007), (Vec3::new(x * 0.7, -0.06, -0.045), 0.007), (Vec3::new(0.0, 0.0, -0.015), 0.007), (Vec3::new(0.0, 0.0, 0.015), 0.007), (Vec3::new(x * 0.7, -0.06, 0.045), 0.007), (Vec3::new(x, -0.2, 0.085), 0.007)], 6);
        }
        let mut meshes = world.resource_mut::<Assets<Mesh>>();
        let props = [phone, can, cane, rake, mower, tote].map(|g| meshes.add(g.into_mesh()));
        Wardrobe { cloth, kit, props, fitted: HashMap::new(), cutting: Vec::new() }
    }
}

#[derive(Resource, Default)]
pub struct PeopleReady(pub bool);

#[derive(Resource)]
struct AmbientSpawned;

#[derive(Component)]
struct AmbientWalker {
    a: MapVec2,
    b: MapVec2,
    t: f32,
    dir: f32,
    pace: f32,
}

#[derive(Component)]
struct Bones {
    joints: [Entity; JOINTS],
    props: [Entity; PROPS],
    skipped: f32,
}

#[derive(Component)]
struct Bone;

pub struct PeoplePlugin;

impl Plugin for PeoplePlugin {
    fn build(&self, app: &mut App) {
        embedded_asset!(app, "person.wesl");
        app.add_plugins(MaterialPlugin::<PersonMaterial>::default())
            .init_resource::<Wardrobe>()
            .init_resource::<PeopleReady>()
            .add_systems(OnExit(crate::screen::AppPhase::World), clear_ambient)
            .add_systems(Update, (spawn_ambient, walk_ambient, fit, animate).chain().after(crate::engine::gait::drive_gait).run_if(in_state(crate::screen::AppPhase::World)));
    }
}

fn clear_ambient(mut commands: Commands) {
    commands.remove_resource::<AmbientSpawned>();
}

fn clear_walk(map: &MapData, p: MapVec2) -> bool {
    p.x > 2.0
        && p.y > 2.0
        && p.x < map.width - 2.0
        && p.y < map.height - 2.0
        && !map.is_blocked(p)
        && !map.footing(p).cover.carriageway()
        && !map.buildings.iter().any(|b| b.contains(p) || dist_to_boundary(&b.footprint, p) < 0.45)
        && !map.roads.iter().chain(&map.alleys).any(|r| r.class != Some(StreetClass::Pedestrian) && dist_to_way(p, r) < r.width * 0.5 + 0.35)
        && !map.yard_objects.iter().any(|y| y.kind == YardKind::Car && (point_in_polygon(p, &y.outline) || dist_to_boundary(&y.outline, p) < 0.7))
        && !map.props.iter().any(|pr| pr.pos.dist(p) < 0.75)
        && !map.fences.iter().any(|f| f.points.windows(2).any(|s| dist_seg(p, s[0], s[1]) < 0.45))
}

fn plan_ambient_pedestrians(map: &MapData) -> Vec<(MapVec2, MapVec2, Figure, f32, f32, f32)> {
    let store_pts: Vec<MapVec2> = map
        .stores
        .iter()
        .filter_map(|st| st.entrance.or_else(|| map.buildings.get(st.building as usize).map(|b| centroid(&b.footprint))))
        .collect();
    let comm_pts: Vec<(MapVec2, f32)> = map
        .buildings
        .iter()
        .filter_map(|b| match b.kind {
            BuildingKind::Shop | BuildingKind::Restaurant => Some((centroid(&b.footprint), 0.75)),
            BuildingKind::Apartments => Some((centroid(&b.footprint), 0.2)),
            _ => None,
        })
        .collect();
    let shops = map.buildings.iter().filter(|b| matches!(b.kind, BuildingKind::Shop | BuildingKind::Restaurant)).count();
    if store_pts.is_empty() && shops < 2 {
        return Vec::new();
    }
    let target = ((store_pts.len() as f32 * 0.65 + shops as f32 * 0.5).round() as usize).clamp(2, 24);
    let mut cands: Vec<(f32, MapVec2, MapVec2, MapVec2)> = Vec::new();
    for w in map.roads.iter().filter(|w| w.drawn && !w.service && !w.is_bridge() && w.points.len() >= 2) {
        let total = w.along_to(w.points.len() - 1);
        if total < 12.0 {
            continue;
        }
        let mut tracks: Vec<(f32, f32)> = Vec::new();
        if w.class == Some(StreetClass::Pedestrian) && w.width >= 2.2 {
            tracks.push((-w.width * 0.24, w.width * 0.5));
            tracks.push((w.width * 0.24, w.width * 0.5));
        } else {
            for (sgn, edge) in [(1.0f32, w.edge(true)), (-1.0f32, w.edge(false))] {
                if edge.walk_m >= 1.1 {
                    tracks.push((sgn * (w.width * 0.5 + edge.verge_m + edge.walk_m * 0.5), edge.walk_m));
                }
            }
        }
        for (off, walk_m) in tracks {
            let mut s = 6.0;
            while s <= total - 6.0 {
                let (base, u) = w.at(s);
                let p = base + u.perp() * off;
                let near_stores = store_pts.iter().filter(|q| q.dist(p) < 48.0).count() as f32;
                let near_comm: f32 = comm_pts.iter().filter(|(q, _)| q.dist(p) < 38.0).map(|(_, wt)| *wt).sum();
                let activity = near_stores + near_comm;
                if activity >= 1.0 {
                    let (a_base, a_u) = w.at((s - 4.5).max(2.0));
                    let (b_base, b_u) = w.at((s + 4.5).min(total - 2.0));
                    let (a, b) = (a_base + a_u.perp() * off, b_base + b_u.perp() * off);
                    if a.dist(b) >= 4.0 && [0.0f32, 0.25, 0.5, 0.75, 1.0].into_iter().all(|f| clear_walk(map, a.lerp(b, f))) {
                        cands.push((activity * (walk_m.clamp(1.1, 3.5) / 1.8), p, a, b));
                    }
                }
                s += 8.0;
            }
        }
    }
    cands.sort_by(|x, y| y.0.total_cmp(&x.0).then_with(|| x.1.x.total_cmp(&y.1.x)).then_with(|| x.1.y.total_cmp(&y.1.y)));
    let min_gap = if store_pts.len() >= 12 { 7.5 } else { 11.0 };
    let mut chosen: Vec<MapVec2> = Vec::new();
    let mut out = Vec::new();
    for (_, p, a, b) in cands {
        if out.len() >= target {
            break;
        }
        if chosen.iter().any(|q| q.dist(p) < min_gap) {
            continue;
        }
        chosen.push(p);
        let h = vary(p.x, p.y, 811 + out.len() as u32);
        let fig = Figure { look: h, age: (20 + (h >> 8) % 48) as u8, cm: (158 + (h >> 16) % 30) as u16 };
        let t = 0.2 + 0.6 * ((h >> 4) & 0xFF) as f32 / 255.0;
        let dir = if h & 1 == 0 { 1.0 } else { -1.0 };
        let pace = 1.15 + ((h >> 22) & 0x1F) as f32 / 31.0 * 0.35;
        out.push((a, b, fig, t, dir, pace));
    }
    out
}

fn spawn_ambient(
    mut commands: Commands,
    spawned: Option<Res<AmbientSpawned>>,
    town: Option<Res<crate::sandbox::SandboxTown>>,
    map: Option<Res<crate::sandbox::SandboxMap>>,
    existing: Query<(), With<Figure>>,
) {
    if spawned.is_some() || town.is_some() || !existing.is_empty() {
        return;
    }
    let Some(map) = map else { return };
    commands.insert_resource(AmbientSpawned);
    for (i, (a, b, fig, t, dir, pace)) in plan_ambient_pedestrians(&map.0).into_iter().enumerate() {
        let p = a.lerp(b, t);
        let d = if dir >= 0.0 { b - a } else { a - b };
        let at = Transform::from_translation(to_bevy(p, map.0.walking_height(p))).with_rotation(Quat::from_rotation_y((-d.x).atan2(d.y)));
        let e = spawn(&mut commands, fig, at, &format!("ambient_ped_{i}"));
        commands.entity(e).insert(AmbientWalker { a, b, t, dir, pace });
    }
}

fn walk_ambient(
    time: Res<Time>,
    map: Option<Res<crate::sandbox::SandboxMap>>,
    settings: Option<Res<crate::Settings>>,
    mut q: Query<(&mut AmbientWalker, &mut Transform, &mut Visibility)>,
) {
    let Some(map) = map else { return };
    let dt = time.delta_secs().min(0.05);
    let fixed = settings.as_ref().and_then(|s| s.fixed_camera.map(|(x, y, _)| (MapVec2::new(x, y), s.fixed_abs_z)));
    for (mut w, mut tf, mut vis) in &mut q {
        let len = w.a.dist(w.b).max(1e-3);
        w.t += w.dir * w.pace * dt / len;
        if w.t >= 1.0 {
            w.t = 1.0 - (w.t - 1.0).min(1.0);
            w.dir = -1.0;
        } else if w.t <= 0.0 {
            w.t = (-w.t).min(1.0);
            w.dir = 1.0;
        }
        let p = w.a.lerp(w.b, w.t);
        let d = if w.dir >= 0.0 { w.b - w.a } else { w.a - w.b };
        tf.translation = to_bevy(p, map.0.walking_height(p));
        tf.rotation = Quat::from_rotation_y((-d.x).atan2(d.y));
        let hidden = fixed.is_some_and(|(cam, abs_z)| abs_z || p.dist(cam) < 5.0);
        vis.set_if_neq(if hidden { Visibility::Hidden } else { Visibility::Inherited });
    }
}

pub fn spawn(commands: &mut Commands, fig: Figure, at: Transform, name: &str) -> Entity {
    commands.spawn((Name::new(name.to_string()), at.with_scale(Vec3::ONE), Visibility::default(), fig)).id()
}

pub fn act_for(a: &sim::humans::Act, age: u8) -> Act {
    let does = |words: &[&str]| words.iter().any(|w| a.why.contains(w));
    match () {
        _ if matches!(a.kind, sim::humans::ActKind::Sit { .. }) => Act::Sit,
        _ if does(&["watering"]) => Act::Water,
        _ if does(&["weeding", "pottering"]) => Act::Weed,
        _ if does(&["raking"]) => Act::Rake,
        _ if does(&["mowing"]) => Act::Mow,
        _ if age < 11 && does(&["playing", "outside", "garden"]) => Act::Play,
        _ if does(&["phone"]) => Act::Phone,
        _ if does(&["little one", "chat", "lunch outside"]) => Act::Chat,
        _ => Act::Stand,
    }
}

pub fn baked(fig: Figure) -> Mesh {
    let Cut { sheets: [.., far], frame } = cut(fig);
    let mut m = Motion::new(frame);
    m.update(&Transform::IDENTITY, &Doing::default(), 0.016, &|p| p.y);
    far.posed(&m.frame.at, &m.pose)
}

fn fit(mut commands: Commands, mut w: ResMut<Wardrobe>, mut people_ready: ResMut<PeopleReady>, mut meshes: ResMut<Assets<Mesh>>, mut binds: ResMut<Assets<SkinnedMeshInverseBindposes>>, cam: Query<&Transform, With<FollowCamera>>, bare: Query<(Entity, &Figure, &Transform, &Visibility), Without<Bones>>) {
    if bare.is_empty() {
        people_ready.0 = w.cutting.is_empty();
        return;
    }
    let w = &mut *w;
    let mut ready = Vec::new();
    w.cutting.retain_mut(|(fig, slot)| match Arc::get_mut(slot).and_then(|s| s.take()) {
        Some(c) => {
            ready.push((*fig, c));
            false
        }
        None => true,
    });
    for (fig, Cut { sheets, frame }) in ready {
        let bind = binds.add(frame.at.map(|p| Mat4::from_translation(-p)).to_vec());
        w.fitted.insert(fig, Arc::new(Fitted { meshes: sheets.map(|s| meshes.add(s.mesh())), bind, frame }));
    }
    let eye = cam.single().map_or(Vec3::ZERO, |t| t.translation);
    let mut queue: Vec<(f32, Entity, Figure)> = bare.iter().filter(|b| *b.3 != Visibility::Hidden).map(|(e, f, t, _)| (t.translation.distance(eye), e, *f)).filter(|q| q.0 < BUILD_M).collect();
    queue.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut waiting = false;
    for (_, e, fig) in queue {
        if let Some(f) = w.fitted.get(&fig) {
            wear(&mut commands, e, f, &w.cloth, &w.kit, &w.props);
        } else {
            waiting = true;
            if w.cutting.len() < AT_ONCE && w.cutting.iter().all(|c| c.0 != fig) {
                let slot = Arc::new(OnceLock::new());
                w.cutting.push((fig, slot.clone()));
                std::thread::spawn(move || slot.set(cut(fig)));
            }
        }
    }
    people_ready.0 = !waiting && w.cutting.is_empty();
}

fn wear(commands: &mut Commands, root: Entity, f: &Fitted, cloth: &Handle<PersonMaterial>, kit: &Handle<StandardMaterial>, props: &[Handle<Mesh>; PROPS]) {
    let at = &f.frame.at;
    let mut joints = [root; JOINTS];
    for j in 0..JOINTS {
        let (up, base) = parent(j).map_or((root, Vec3::ZERO), |p| (joints[p], at[p]));
        joints[j] = commands.spawn((Bone, Transform::from_translation(at[j] - base), Visibility::default(), ChildOf(up))).id();
    }
    let h = f.frame.h;
    let skin = SkinnedMesh { inverse_bindposes: f.bind.clone(), joints: joints.to_vec() };
    for (i, mesh) in f.meshes.iter().enumerate() {
        commands.spawn((
            Mesh3d(mesh.clone()),
            MeshMaterial3d(cloth.clone()),
            skin.clone(),
            VisibilityRange::abrupt(REACH[i], REACH[i + 1]),
            Aabb { center: Vec3A::new(0.0, h * 0.5, 0.0), half_extents: Vec3A::new(0.5, 0.62, 0.5) * h },
            NoAutoAabb,
            Transform::default(),
            ChildOf(root),
        ));
    }
    let holds = motion::holds();
    let d = Vec3::new(ARM_SPREAD.sin(), -ARM_SPREAD.cos(), 0.0);
    let palm = Vec3::new(-d.y, d.x, 0.0) * -1.0;
    let props = std::array::from_fn(|k| {
        let (hold, at) = match k {
            4 => (root, Transform::from_scale(Vec3::splat(h / 1.75))),
            _ => (joints[joint(1, HAND)], Transform::from_translation((d * [0.085, 0.052, 0.05, 0.05, 0.0, 0.06][k] + palm * [0.02, 0.014, 0.014, 0.014, 0.0, 0.016][k]) * h).with_rotation(holds[k]).with_scale(Vec3::splat(if k == 2 { h * 0.5 / 0.84 } else { 1.0 }))),
        };
        commands.spawn((Mesh3d(props[k].clone()), MeshMaterial3d(kit.clone()), at, Visibility::Hidden, VisibilityRange::abrupt(0.0, 60.0), ChildOf(hold))).id()
    });
    commands.entity(root).insert((Bones { joints, props, skipped: 0.0 }, Motion::new(f.frame.clone())));
}

fn animate(time: Res<Time>, map: Option<Res<crate::sandbox::SandboxMap>>, cam: Query<&Transform, (With<FollowCamera>, Without<Motion>)>, mut people: Query<(&Transform, &Visibility, &Doing, &mut Motion, &mut Bones), Without<Bone>>, mut bones: Query<&mut Transform, (With<Bone>, Without<Motion>, Without<FollowCamera>)>, mut shown: Query<&mut Visibility, Without<Motion>>, mut frame: Local<u32>) {
    let eye = cam.single().map_or(Vec3::ZERO, |t| t.translation);
    *frame = frame.wrapping_add(1);
    for (n, (place, vis, doing, mut m, mut b)) in people.iter_mut().enumerate() {
        let away = place.translation.distance(eye);
        if *vis == Visibility::Hidden || away > REACH[3] {
            continue;
        }
        b.skipped += time.delta_secs();
        let every = if away > 45.0 { 3 } else if away > 25.0 { 2 } else { 1 };
        if !(*frame + n as u32).is_multiple_of(every) {
            continue;
        }
        let dt = std::mem::take(&mut b.skipped).min(0.4);
        let level = |p: Vec3| map.as_ref().map_or(place.translation.y, |m| m.0.walking_height(sim::map::Vec2::new(p.x, -p.z)).clamp(place.translation.y - 0.35, place.translation.y + 0.35));
        m.update(place, doing, dt, &level);
        for (j, e) in b.joints.iter().enumerate() {
            if let Ok(mut t) = bones.get_mut(*e) {
                *t = m.local(j);
            }
        }
        for (e, on) in b.props.iter().zip(m.props(doing)) {
            if let Ok(mut v) = shown.get_mut(*e) {
                v.set_if_neq(if on { Visibility::Inherited } else { Visibility::Hidden });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feet_stay_planted_and_knees_keep_their_shape() {
        for (age, cm, speed) in [(35, 176, 1.35), (5, 108, 1.0), (80, 168, 0.9), (25, 170, 3.2)] {
            let f = cut(Figure { look: 12, age, cm }).frame;
            let mut m = Motion::new(f.clone());
            let mut place = Transform::IDENTITY;
            let mut planted: [Option<Vec3>; 2] = [None; 2];
            for n in 0..240 {
                if (20..180).contains(&n) {
                    place.translation.z -= speed / 60.0;
                }
                m.update(&place, &Doing::default(), 1.0 / 60.0, &|_| 0.0);
                for (i, was) in planted.iter_mut().enumerate() {
                    let ankle = m.pose[joint(i, FOOT)].0;
                    assert!(ankle.y > 0.5 * f.at[joint(i, FOOT)].y, "{age} {n} {}", ankle.y);
                    let hip = m.pose[joint(i, THIGH)].0.distance(ankle);
                    assert!(hip < f.leg * 1.001, "{age} {n}");
                    let now = m.planted(i);
                    if let (Some(a), Some(b)) = (*was, now) {
                        assert!(a.distance(b) < 0.02 || n < 24, "{age} {n}: {}", a.distance(b));
                    }
                    *was = now;
                }
            }
        }
    }

    #[test]
    fn ambient_pedestrians_scale_by_commercial_density_and_stay_on_sidewalks() {
        let mut quiet = MapData { name: "quiet".into(), width: 120.0, height: 120.0, ..Default::default() };
        quiet.roads.push(sim::map::Way::new(vec![MapVec2::new(10.0, 60.0), MapVec2::new(110.0, 60.0)], 7.0));
        quiet.build_index();
        assert!(plan_ambient_pedestrians(&quiet).is_empty());

        let mut busy = quiet.clone();
        for x in [25.0, 45.0, 65.0, 85.0] {
            let bi = busy.buildings.len() as u32;
            busy.buildings.push(sim::map::Building::new(
                BuildingKind::Shop,
                vec![MapVec2::new(x - 4.0, 70.0), MapVec2::new(x + 4.0, 70.0), MapVec2::new(x + 4.0, 78.0), MapVec2::new(x - 4.0, 78.0)],
                6.0,
            ));
            busy.stores.push(sim::map::Store {
                building: bi,
                name: format!("Shop {bi}"),
                brand: String::new(),
                brand_wikidata: String::new(),
                category: sim::map::StoreCategory::Cafe,
                hours: sim::map::Hours::ALWAYS,
                hours_known: false,
                source: sim::map::Source::Generated,
                brand_colour: None,
                secondary_colour: None,
                cuisine: None,
                entrance: Some(MapVec2::new(x, 70.0)),
                drive_through: false,
                outdoor_seating: false,
                takeaway: false,
            });
        }
        busy.build_index();
        let peds = plan_ambient_pedestrians(&busy);
        assert!(peds.len() >= 2 && peds.len() <= 8, "got {}", peds.len());
        for (a, b, _, t, _, _) in peds {
            let p = a.lerp(b, t);
            assert!(clear_walk(&busy, p));
            assert!(!busy.footing(p).cover.carriageway());
        }
    }
}
