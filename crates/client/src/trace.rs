use std::collections::HashMap;
use std::io::Write;

use bevy::mesh::{Indices, VertexAttributeValues};
use bevy::prelude::*;
use bevy::transform::TransformSystems;

use crate::camera::FollowCamera;
use crate::drive::Driver;
use crate::engine::gait::Gait;
use crate::creature::quad;
use crate::engine::{LocoIntent, LocoState, StyleRole};
use crate::models::Rig;
use crate::sandbox::SandboxPlayer;
use crate::scene::StaticMap;
use crate::Settings;

const CELL_M: f32 = 1.0;
const RANGE_M: f32 = 150.0;

pub struct TracePlugin;

impl Plugin for TracePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Ground>().add_systems(PostUpdate, record.after(TransformSystems::Propagate));
    }
}

#[derive(Resource, Default)]
struct Ground(HashMap<(i32, i32), Vec<[Vec3; 3]>>);

fn cell(v: f32) -> i32 {
    (v / CELL_M).floor() as i32
}

impl Ground {
    fn add(&mut self, mesh: &Mesh, at: Vec3) {
        let (Some(VertexAttributeValues::Float32x3(pos)), Some(Indices::U32(idx))) = (mesh.attribute(Mesh::ATTRIBUTE_POSITION), mesh.indices()) else { return };
        for t in idx.as_chunks::<3>().0 {
            let v = t.map(|i| Vec3::from(pos[i as usize]));
            let n = (v[1] - v[0]).cross(v[2] - v[0]).normalize_or_zero();
            let (lo, hi) = (v[0].min(v[1]).min(v[2]), v[0].max(v[1]).max(v[2]));
            if n.y < 0.35 || lo.xz().distance(at.xz()) > RANGE_M && hi.xz().distance(at.xz()) > RANGE_M {
                continue;
            }
            for x in cell(lo.x)..=cell(hi.x) {
                for z in cell(lo.z)..=cell(hi.z) {
                    self.0.entry((x, z)).or_default().push(v);
                }
            }
        }
    }

    fn height(&self, p: Vec3, reach: f32) -> f32 {
        let mut best = f32::NAN;
        for [a, b, c] in self.0.get(&(cell(p.x), cell(p.z))).into_iter().flatten() {
            let (ab, ac, ap) = (b.xz() - a.xz(), c.xz() - a.xz(), p.xz() - a.xz());
            let d = ab.perp_dot(ac);
            if d.abs() < 1e-9 {
                continue;
            }
            let (u, v) = (ap.perp_dot(ac) / d, ab.perp_dot(ap) / d);
            if u >= -1e-4 && v >= -1e-4 && u + v <= 1.0002 {
                let y = a.y + (b.y - a.y) * u + (c.y - a.y) * v;
                if y <= p.y + reach && (best.is_nan() || y > best) {
                    best = y;
                }
            }
        }
        best
    }
}

#[allow(clippy::type_complexity, clippy::too_many_arguments)]
fn record(
    settings: Res<Settings>,
    time: Res<Time>,
    driver: Option<Res<Driver>>,
    meshes: Res<Assets<Mesh>>,
    fixed: Query<&Mesh3d, (With<StaticMap>, Without<StyleRole>)>,
    animals: Query<(Entity, &Rig, &Gait, &LocoIntent, &GlobalTransform, Has<SandboxPlayer>)>,
    parts: Query<&GlobalTransform>,
    cam: Query<(&GlobalTransform, &Projection), With<FollowCamera>>,
    mut ground: ResMut<Ground>,
    mut out: Local<Option<std::io::BufWriter<std::fs::File>>>,
) {
    let (Some(path), Some(driver), Ok((cam, Projection::Perspective(lens)))) = (&settings.trace, driver, cam.single()) else { return };
    if out.is_none() {
        let Some((.., at, _)) = animals.iter().find(|a| a.5) else { return };
        for m in &fixed {
            if let Some(m) = meshes.get(&m.0) {
                ground.add(m, at.translation());
            }
        }
        let mut f = std::io::BufWriter::new(std::fs::File::create(path).expect("--trace file"));
        let feet: Vec<String> = ["lf", "rf", "lh", "rh"].iter().flat_map(|l| ["x", "y", "z", "plant", "ground"].map(|c| format!("{l}_{c}"))).collect();
        writeln!(f, "t,who,x,y,z,yaw,scale,bx,by,bz,bpitch,broll,byaw,simx,simy,simz,simh,speed,mode,state,{},ground,npitch,nroll,cx,cy,cz,cyaw,cpitch,kind,duty,freq,belly,inside,ext_lf,ext_rf,ext_lh,ext_rh,nose,chest,headpitch,tail,tailyaw,water,vault,fill", feet.join(",")).expect("trace");
        *out = Some(f);
    }
    let f = out.as_mut().expect("opened above");
    let euler = |q: Quat| q.to_euler(EulerRot::YXZ);
    let (_, cr, ct) = cam.to_scale_rotation_translation();
    let (cyaw, cpitch, _) = euler(cr);
    let here = animals.iter().find(|a| a.5).map_or(Vec3::ZERO, |a| a.4.translation());
    for (e, rig, gait, li, at, me) in &animals {
        let (scale, r, t) = at.to_scale_rotation_translation();
        if t.distance(here) > 30.0 {
            continue;
        }
        let Some(body) = rig.body.and_then(|b| parts.get(b).ok()) else { continue };
        let (_, br, bt) = body.to_scale_rotation_translation();
        let (byaw, bpitch, broll) = euler(br);
        let mode = match li.state {
            _ if li.vault.is_some() => 4,
            LocoState::Climb => 1,
            LocoState::Airborne => 2,
            LocoState::Recovering => 3,
            _ => 0,
        };
        let (at_sim, heading) = if me { (driver.body.pos, driver.body.heading) } else { (sim::motion::Vec3::new(t.x, -t.z, t.y), euler(r).0 + std::f32::consts::FRAC_PI_2) };
        let who = if me { 0 } else { e.index_u32() };
        write!(f, "{:.5},{who},{:.5},{:.5},{:.5},{:.5},{:.4},{:.5},{:.5},{:.5},{bpitch:.5},{broll:.5},{byaw:.5},", time.elapsed_secs(), t.x, t.y, t.z, euler(r).0, scale.x, bt.x, bt.y, bt.z).expect("trace");
        write!(f, "{:.5},{:.5},{:.5},{:.5},{:.4},{mode},{:?},", at_sim.x, at_sim.z, -at_sim.y, heading, li.speed, li.state).expect("trace");
        for (i, (joint, tip)) in rig.paws().into_iter().enumerate() {
            let p = parts.get(joint).map_or(Vec3::NAN, |g| g.translation() + tip * scale.x);
            let planted = gait.pose.as_ref().is_some_and(|p| p.legs[i].planted) as u8;
            write!(f, "{:.5},{:.5},{:.5},{planted},{:.5},", p.x, p.y, p.z, ground.height(p, 0.12)).expect("trace");
        }
        let g = |o: Vec3| ground.height(t + o, 0.3);
        let (fw, rt, len) = (r * Vec3::NEG_Z, r * Vec3::X, scale.x * 0.25);
        let npitch = ((g(fw * len) - g(-fw * len)) / (2.0 * len)).atan();
        let nroll = ((g(rt * len * 0.5) - g(-rt * len * 0.5)) / len).atan();
        write!(f, "{:.5},{npitch:.5},{nroll:.5},{:.5},{:.5},{:.5},{cyaw:.5},{cpitch:.5},", g(Vec3::ZERO), ct.x, ct.y, ct.z).expect("trace");
        let (Some(sk), Some(pose)) = (rig.skeleton, &gait.pose) else {
            writeln!(f, "{}", "nan,".repeat(17).trim_end_matches(',')).expect("trace");
            continue;
        };
        let bone = |b: u16| parts.get(rig.bones[b as usize]).copied().unwrap_or_default();
        let head = bone(quad::HEAD);
        let nose = head.transform_point(sk.nose - sk.head).y;
        let chest = body.transform_point(Vec3::new(0.0, sk.trunk[1][1], sk.trunk[1][0])).y;
        let tail = bone(quad::TAIL + quad::TAILS - 1).translation() - bone(quad::TAIL).translation();
        let audit = &gait.motion.audit;
        let tall = sk.trunk.iter().map(|t| t[1] + t[3]).fold(sk.head.y, f32::max);
        let fill = tall * scale.x / (2.0 * (ct - t).length() * (0.5 * lens.fov).tan());
        let ext: Vec<String> = audit.reach.iter().map(|e| format!("{e:.3}")).collect();
        writeln!(
            f,
            "{:?},{:.4},{:.4},{:.5},{},{},{nose:.5},{chest:.5},{:.5},{:.5},{:.5},{:.5},{:.4},{fill:.4}",
            pose.kind,
            pose.cycle.duty,
            pose.cycle.freq,
            audit.belly,
            audit.inside,
            ext.join(","),
            euler(head.to_scale_rotation_translation().1).1,
            tail.y.atan2(tail.xz().length()),
            tail.x.atan2(tail.z),
            li.water.unwrap_or(f32::NAN),
            li.vault.map_or(-1.0, |v| v.t),
        )
        .expect("trace");
    }
}
