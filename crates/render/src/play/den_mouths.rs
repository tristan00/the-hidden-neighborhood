use super::Play;
use crate::assets::ModelLibrary;
use crate::camera::controls::View;
use crate::camera::to_bevy;
use crate::defs::Defs;
use crate::light::{self, Conditions};
use crate::material::{Table, World};
use bevy::prelude::*;
use render_kit::{Builder, Paint};
use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};

#[derive(Default)]
pub struct Shown {
    key: Option<u64>,
    ents: Vec<Entity>,
}

const MOUTH_VIEW_M: f64 = 60.0;
const MOUTH_CELL_M: f64 = 12.0;
const HOLE_SCALE: f32 = 0.84;
const RIM_LUMPS: usize = 12;
const MOUND_LUMPS: usize = 9;
const RIM_ARC: f64 = 1.65;

#[allow(clippy::too_many_arguments)]
pub(crate) fn heap(b: &mut Builder, c: [f64; 3], rx: f64, ry: f64, h: f64, yaw: f64, seed: usize, paint: &Paint) {
    let (around, up) = (14usize, 4usize);
    let (cy, sy) = (yaw.cos(), yaw.sin());
    let lump = |j: usize| {
        let a = super::below::hash01(seed, j % around, 3);
        let b2 = super::below::hash01(seed, (j + 1) % around, 5);
        0.78 + 0.3 * a + 0.12 * b2
    };
    let at = |j: usize, k: usize| -> ([f64; 3], [f64; 3]) {
        let lat = std::f64::consts::FRAC_PI_2 * k as f64 / up as f64;
        let lon = std::f64::consts::TAU * j as f64 / around as f64;
        let r = lat.cos() * if k == up { 1.0 } else { lump(j) };
        let (lx, ly) = (lon.cos() * rx * r, lon.sin() * ry * r);
        let top = 1.0 + 0.25 * (super::below::hash01(seed, j % around, k) - 0.5) * if k == up { 0.0 } else { 1.0 };
        let p = [c[0] + lx * cy - ly * sy, c[1] + lx * sy + ly * cy, c[2] + lat.sin() * h * top];
        let n = [lat.cos() * lon.cos() * cy - lat.cos() * lon.sin() * sy, lat.cos() * lon.cos() * sy + lat.cos() * lon.sin() * cy, lat.sin() * (rx.max(ry) / h.max(1e-3)).min(3.0)];
        let nl = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt().max(1e-6);
        (p, [n[0] / nl, n[1] / nl, n[2] / nl])
    };
    for k in 0..up {
        for j in 0..around {
            let (p0, n0) = at(j, k);
            let (p1, n1) = at(j + 1, k);
            let (p2, n2) = at(j + 1, k + 1);
            let (p3, n3) = at(j, k + 1);
            b.quad_n(p0, p1, p2, p3, [n0, n1, n2, n3], paint);
        }
    }
}

fn blade(b: &mut Builder, c: [f64; 3], len: f64, wid: f64, yaw: f64, paint: &Paint) {
    let (dx, dy) = (yaw.cos() * len * 0.5, yaw.sin() * len * 0.5);
    let (sx, sy) = (-yaw.sin() * wid * 0.5, yaw.cos() * wid * 0.5);
    let p = |u: f64, v: f64, z: f64| [c[0] + dx * u + sx * v, c[1] + dy * u + sy * v, c[2] + z];
    b.quad(p(-1.0, -1.0, 0.0), p(1.0, -0.6, 0.012), p(1.0, 0.6, 0.012), p(-1.0, 1.0, 0.0), paint);
}

fn downhill(ground: &impl Fn([f64; 2]) -> f64, p: [f64; 2], away: [f64; 2]) -> [f64; 2] {
    let mut best = (f64::INFINITY, away);
    for k in 0..8 {
        let a = std::f64::consts::TAU * k as f64 / 8.0;
        let d = [a.cos(), a.sin()];
        let z = ground([p[0] + d[0] * 0.6, p[1] + d[1] * 0.6]) - 0.02 * (d[0] * away[0] + d[1] * away[1]);
        if z < best.0 {
            best = (z, d);
        }
    }
    best.1
}

#[allow(clippy::too_many_arguments)]
pub fn draw(
    mut commands: Commands,
    play: Res<Play>,
    view: Res<View>,
    defs: Res<Defs>,
    conditions: Res<Conditions>,
    mut table: ResMut<Table>,
    mut lib: ResMut<ModelLibrary>,
    mut images: ResMut<Assets<Image>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<World>>,
    mut shown: Local<Shown>,
) {
    let sim = &play.rec.sim;
    let cam = [view.cam.x, view.cam.y];
    let near = |p: [f64; 2]| (p[0] - cam[0]).hypot(p[1] - cam[1]) <= MOUTH_VIEW_M;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    ((cam[0] / MOUTH_CELL_M).round() as i64, (cam[1] / MOUTH_CELL_M).round() as i64).hash(&mut h);
    for db in sim.solids.den_burrows.iter().filter(|db| near(db.mouth)) {
        db.den.hash(&mut h);
        for (hp, _) in &db.holes {
            hp[0].to_bits().hash(&mut h);
            hp[1].to_bits().hash(&mut h);
        }
    }
    for (di, b) in sim.den_build.iter().enumerate() {
        if b.spill > 0 || b.entrance_repaired {
            (di, b.spill, b.entrance_repaired).hash(&mut h);
        }
    }
    let key = h.finish();
    if shown.key == Some(key) {
        return;
    }
    shown.key = Some(key);
    for e in shown.ents.drain(..) {
        commands.entity(e).despawn();
    }
    let ground = |p: [f64; 2]| sim.solids.ground(p);
    let lighting = light::lighting(&conditions, &sim.map.meta, &defs.light);
    let place = light::place(&sim.map, &lighting, &defs.light);
    let mut b = Builder::new(None);
    let spoil = Paint::new("floor/earth", [74, 56, 40]);
    let loose = Paint::new("floor/earth", [104, 80, 56]);
    let fresh = Paint::new("floor/earth", [116, 88, 58]);
    let packed = Paint::new("floor/earth", [80, 61, 43]);
    let tamped = Paint::new("floor/earth", [118, 92, 64]);
    let litter = Paint::new("moss", [128, 92, 48]);
    let mut holes: Vec<([f64; 2], f64, &str)> = Vec::new();
    for db in sim.solids.den_burrows.iter().filter(|db| near(db.mouth)) {
        let Some(den) = sim.layer.dens.get(db.den) else { continue };
        let built = sim.den_build.get(db.den).map_or(&[][..], |x| x.holes.as_slice());
        let hole_key = if den.kind == "under" { "props/den_under" } else { "props/den_burrow" };
        for (hp, _) in &db.holes {
            if sim.solids.in_water(*hp) {
                continue;
            }
            let (dx, dy) = (hp[0] - den.p[0], hp[1] - den.p[1]);
            let hl = dx.hypot(dy);
            let fl = den.facing[0].hypot(den.facing[1]).max(1e-6);
            let hyaw = if hl > 1e-4 { (dx / hl).atan2(dy / hl) } else { (den.facing[0] / fl).atan2(den.facing[1] / fl) };
            holes.push((*hp, hyaw, hole_key));
            if built.iter().any(|bh| (bh.p[0] - hp[0]).hypot(bh.p[1] - hp[1]) < 0.05) {
                let away = if hl > 1e-4 { [dx / hl, dy / hl] } else { [1.0, 0.0] };
                let dir = downhill(&ground, *hp, away);
                let c = [hp[0] + dir[0] * 0.78, hp[1] + dir[1] * 0.78];
                heap(&mut b, [c[0], c[1], ground(c) - 0.02], 0.52, 0.38, 0.24, dir[1].atan2(dir[0]), db.den * 31 + 7, &fresh);
                for j in 0..MOUND_LUMPS {
                    let a = std::f64::consts::TAU * j as f64 / MOUND_LUMPS as f64;
                    let q = [hp[0] + a.cos() * 0.36, hp[1] + a.sin() * 0.36];
                    heap(&mut b, [q[0], q[1], ground(q) - 0.015], 0.14, 0.08, 0.09, a + std::f64::consts::FRAC_PI_2, db.den * 29 + j, &spoil);
                }
                for k in 0..7 {
                    let a = std::f64::consts::TAU * super::below::hash01(db.den, k, 9);
                    let r = 0.55 + 0.35 * super::below::hash01(db.den, k, 11);
                    let q = [c[0] + a.cos() * r, c[1] + a.sin() * r];
                    heap(&mut b, [q[0], q[1], ground(q) - 0.01], 0.09, 0.07, 0.06, a, db.den * 37 + k, &fresh);
                }
            }
        }
    }
    for (di, st) in sim.den_build.iter().enumerate() {
        if st.spill == 0 && !st.entrance_repaired {
            continue;
        }
        let Some(den) = sim.layer.dens.get(di).filter(|d| near(d.p)) else { continue };
        let fl = den.facing[0].hypot(den.facing[1]);
        let f = if fl > 1e-4 { [den.facing[0] / fl, den.facing[1] / fl] } else { [1.0, 0.0] };
        let yaw = f[1].atan2(f[0]);
        if st.spill > 0 {
            let k = st.spill as f64 / sim::kingdom::def().repair.steps.max(1) as f64;
            let c = [den.p[0] + f[0] * 0.22, den.p[1] + f[1] * 0.22];
            let wide = k.powf(0.8);
            heap(&mut b, [c[0], c[1], ground(c) - 0.02], 0.52 * wide, 0.42 * wide, 0.22 * k, yaw + std::f64::consts::FRAC_PI_2, di * 13 + 1, &loose);
            for j in 0..(5.0 * k).ceil() as usize {
                let a = yaw + (super::below::hash01(di, j, 2) - 0.5) * 2.4;
                let r = 0.3 + 0.45 * super::below::hash01(di, j, 4) * k;
                let q = [c[0] + a.cos() * r, c[1] + a.sin() * r];
                heap(&mut b, [q[0], q[1], ground(q) - 0.01], 0.14 * k.sqrt(), 0.11 * k.sqrt(), 0.08 * k, a, di * 17 + j, &loose);
            }
            for j in 0..(6.0 * k).ceil() as usize {
                let a = std::f64::consts::TAU * super::below::hash01(di, j, 6);
                let r = 0.3 * super::below::hash01(di, j, 8) * k.sqrt();
                let q = [c[0] + a.cos() * r, c[1] + a.sin() * r];
                blade(&mut b, [q[0], q[1], ground(q) + 0.11 * k * (1.0 - r / 0.34)], 0.11, 0.045, a, &litter);
            }
        } else {
            let apron = [den.p[0] + f[0] * 0.42, den.p[1] + f[1] * 0.42];
            heap(&mut b, [apron[0], apron[1], ground(apron) - 0.025], 0.3, 0.42, 0.035, yaw, di * 23, &tamped);
            for j in 0..RIM_LUMPS {
                let a = yaw - RIM_ARC + 2.0 * RIM_ARC * j as f64 / (RIM_LUMPS - 1) as f64;
                let q = [den.p[0] + f[0] * 0.06 + a.cos() * 0.32, den.p[1] + f[1] * 0.06 + a.sin() * 0.32];
                heap(&mut b, [q[0], q[1], ground(q) - 0.015], 0.13, 0.075, 0.075, a + std::f64::consts::FRAC_PI_2, di * 19 + j, &packed);
            }
        }
    }
    if !holes.is_empty() {
        let mut loaded: BTreeMap<&str, Option<crate::assets::LoadedModel>> = BTreeMap::new();
        for (hp, hyaw, k) in holes {
            let model = loaded.entry(k).or_insert_with(|| lib.get_or_load(k, &table, &defs, &conditions.weather, place, &mut images, &mut meshes, &mut materials));
            let Some(model) = model.as_ref() else { continue };
            let half = ((model.bounds_max.x - model.bounds_min.x) * 0.38).max(0.22) as f64;
            let zs = [ground(hp), ground([hp[0] + half, hp[1]]), ground([hp[0] - half, hp[1]]), ground([hp[0], hp[1] + half]), ground([hp[0], hp[1] - half])];
            let z_min = zs.iter().copied().fold(f64::INFINITY, f64::min);
            let z = (zs[0] - (zs[0] - z_min).min(0.10)) - (model.bounds_min.y * HOLE_SCALE) as f64 - 0.02;
            let pitch = ((zs[3] - zs[4]) / (2.0 * half)).atan() as f32;
            let roll = ((zs[1] - zs[2]) / (2.0 * half)).atan() as f32;
            let xform = Transform::from_translation(to_bevy([hp[0], hp[1], z]))
                .with_rotation(Quat::from_rotation_y(-hyaw as f32) * Quat::from_rotation_x(pitch * 0.5) * Quat::from_rotation_z(-roll * 0.5))
                .with_scale(Vec3::splat(HOLE_SCALE));
            let root = commands.spawn((xform, Visibility::Visible, DespawnOnExit(crate::AppState::Playing))).id();
            for part in &model.parts {
                commands.spawn((ChildOf(root), Mesh3d(part.mesh.clone()), MeshMaterial3d(part.mat.clone()), Transform::IDENTITY));
            }
            shown.ents.push(root);
        }
    }
    let pieces = b.finish();
    table.ensure(pieces.iter().filter_map(|p| defs.materials.row(&p.material).ok().map(|(r, _)| r)), &defs.materials, &defs.weather, &mut images, &mut materials);
    for piece in pieces {
        let Some((row, _)) = defs.materials.row(&piece.material).ok() else { continue };
        let Some(mat) = table.handles.get(row).cloned() else { continue };
        shown.ents.push(commands.spawn((Mesh3d(meshes.add(crate::stream::dynamic_mesh(piece.mesh, None))), MeshMaterial3d(mat), Transform::default(), DespawnOnExit(crate::AppState::Playing))).id());
    }
}
