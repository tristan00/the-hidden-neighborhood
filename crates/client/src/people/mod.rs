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
use crate::geom::{rgb, Geo, Ring};
use body::*;
use look::{Bag, Look};
pub use motion::{Act, Doing};
use motion::{Frame, Motion, PROPS};
use shape::{ramp, Sheet};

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
const AT_ONCE: usize = 3;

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
            .add_systems(Update, (fit, animate).chain().after(crate::engine::gait::drive_gait).run_if(in_state(crate::screen::AppPhase::World)));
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

fn fit(mut commands: Commands, mut w: ResMut<Wardrobe>, mut meshes: ResMut<Assets<Mesh>>, mut binds: ResMut<Assets<SkinnedMeshInverseBindposes>>, cam: Query<&Transform, With<FollowCamera>>, bare: Query<(Entity, &Figure, &Transform, &Visibility), Without<Bones>>) {
    if bare.is_empty() {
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
    for (_, e, fig) in queue {
        if let Some(f) = w.fitted.get(&fig) {
            wear(&mut commands, e, f, &w.cloth, &w.kit, &w.props);
        } else if w.cutting.len() < AT_ONCE && w.cutting.iter().all(|c| c.0 != fig) {
            let slot = Arc::new(OnceLock::new());
            w.cutting.push((fig, slot.clone()));
            std::thread::spawn(move || slot.set(cut(fig)));
        }
    }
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
    fn people_are_finite_bound_and_within_budget() {
        for (i, age) in [(2, 34), (3, 71), (4, 5), (9, 10), (6, 28), (13, 45)] {
            let c = cut(Figure { look: i * 31 + 5, age, cm: if age < 12 { 75 + age as u16 * 6 } else { 172 } });
            for (s, budget) in c.sheets.iter().zip([18_000, 7_800, 4_400]) {
                assert!(s.triangles() < budget, "{i} {age}: {}", s.triangles());
                assert!(s.pos.iter().flatten().all(|v| v.is_finite() && v.abs() < 3.0));
            }
        }
    }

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
}
