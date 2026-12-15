//! The sim's bodies and traffic as drawn each frame. A body's figure is built once at the detail
//! its distance from the camera calls for and rebuilt when that detail changes; its shown place
//! follows the sim's (render_figures Track), its pose is stepped (Animator) as often as its detail
//! says, and the posed figure is skinned into meshes kept on its entities. Vehicles of the traffic
//! are drawn where the sim has them on their routes.

use super::Play;
use crate::camera::controls::View;
use crate::material::Table;
use crate::stream;
use bevy::prelude::*;
use render_figures::{lod, Animator, Figure, Motion, Track};
use std::collections::{BTreeMap, HashSet};

/// one body as shown
struct Body {
    fig: Figure,
    /// the reach of the detail it was built at (m)
    reach: f64,
    anim: Animator,
    track: Track,
    posed: f64,
    /// when it went into the water, while it swims
    swam: Option<f64>,
    /// an entity and its mesh per piece
    parts: Vec<(Entity, Handle<Mesh>)>,
}

#[derive(Resource, Default)]
pub struct Shown {
    bodies: BTreeMap<u32, Body>,
    traffic: Vec<(Entity, Handle<Mesh>)>,
    /// each game thing drawn (by its index): the state it was drawn in, its entities
    things: BTreeMap<usize, (Option<(bool, bool)>, Vec<(Entity, Handle<Mesh>)>)>,
}

/// the pieces handed to entities: an entity per piece kept from frame to frame, its mesh replaced;
/// spare entities removed
fn show(commands: &mut Commands, meshes: &mut Assets<Mesh>, table: &Table, defs: &crate::defs::Defs, parts: &mut Vec<(Entity, Handle<Mesh>)>, pieces: &[render_kit::Piece]) {
    let mut k = 0;
    for p in pieces {
        let Ok((row, _)) = defs.materials.row(&p.material) else { continue };
        let Some(material) = table.handles.get(row) else { continue };
        let mesh = stream::mesh(&p.mesh, &vec![1.0; p.mesh.positions.len()]);
        if let Some((e, h)) = parts.get(k) {
            let _ = meshes.insert(h.id(), mesh);
            commands.entity(*e).insert(MeshMaterial3d(material.clone()));
        } else {
            let h = meshes.add(mesh);
            let e = commands.spawn((Mesh3d(h.clone()), MeshMaterial3d(material.clone()), Transform::default())).id();
            parts.push((e, h));
        }
        k += 1;
    }
    for (e, _) in parts.drain(k..) {
        commands.entity(e).despawn();
    }
}

/// the water rings round a swimming body (render_figures splash), flat on the water at its place
fn rings(at: [f64; 3], entered: f64, now: f64, d: &super::PlayDef) -> Vec<render_kit::Piece> {
    let mut b = render_kit::Builder::new(None);
    let sides = d.splash_sides;
    for r in render_figures::splash::rings(entered, now) {
        let paint = render_kit::Paint::new("water", render_kit::scale(d.splash_colour, r.strength));
        let ring = |rad: f64, k: usize| {
            let a = std::f64::consts::TAU * k as f64 / sides as f64;
            [at[0] + rad * a.cos(), at[1] + rad * a.sin(), at[2] + d.splash_lift]
        };
        for k in 0..sides {
            let (i0, i1) = (r.radius, r.radius + d.splash_width);
            b.quad(ring(i0, k), ring(i0, k + 1), ring(i1, k + 1), ring(i1, k), &paint);
        }
    }
    b.finish()
}

#[allow(clippy::too_many_arguments)]
pub fn draw(mut commands: Commands, play: Res<Play>, view: Res<View>, time: Res<Time<Real>>, defs: Res<crate::defs::Defs>, table: Res<Table>, mut meshes: ResMut<Assets<Mesh>>, mut shown: ResMut<Shown>) {
    let dt = time.delta_secs_f64();
    let now = play.rec.sim.now();
    let ground = |p: [f64; 2]| play.rec.sim.map.terrain.as_ref().map_or(0.0, |t| t.at(p));
    let views = play.rec.sim.views();
    let live_ids: HashSet<u32> = views.iter().map(|v| v.id).collect();
    let shown = &mut *shown;
    shown.bodies.retain(|id, b| {
        let keep = live_ids.contains(id);
        if !keep {
            for (e, _) in b.parts.drain(..) {
                commands.entity(e).despawn();
            }
        }
        keep
    });
    for v in &views {
        let dist = (v.p[0] - view.cam.x).hypot(v.p[1] - view.cam.y);
        let level = lod::level(dist);
        let mut m = Motion { kind: v.kind.clone(), seed: v.seed, age_years: v.age_years, height_m: v.height_m, mass_kg: v.mass_kg, position: v.p, yaw: v.yaw, speed: v.speed, gait: v.gait.clone(), mode: v.mode.clone(), pose: v.pose.clone(), prop: v.prop.clone(), time: now };
        let rebuild = shown.bodies.get(&v.id).is_none_or(|b| b.reach != level.distance);
        if rebuild {
            let Ok(fig) = Figure::new(&m.spec(), &play.weather, level) else { continue };
            let old = shown.bodies.remove(&v.id);
            let (anim, track, parts) = old.map_or_else(|| (Animator::default(), Track::default(), vec![]), |b| (b.anim, b.track, b.parts));
            shown.bodies.insert(v.id, Body { fig, reach: level.distance, anim, track, posed: f64::MIN, swam: None, parts });
        }
        let Some(b) = shown.bodies.get_mut(&v.id) else { continue };
        let (at, yaw) = b.track.follow(v.p, v.yaw, dt);
        (m.position, m.yaw) = (at, yaw);
        if !rebuild && !lod::due(level, b.posed, now) {
            continue;
        }
        b.posed = now;
        let Ok(pose) = b.anim.step(&b.fig, &m, &ground) else { continue };
        let Ok(mut pieces) = b.fig.draw(&pose) else { continue };
        b.swam = if v.mode == "swim" { Some(b.swam.unwrap_or(now)) } else { None };
        if let Some(entered) = b.swam {
            pieces.extend(rings(at, entered, now, &defs.play));
        }
        show(&mut commands, &mut meshes, &table, &defs, &mut b.parts, &pieces);
    }
}

/// the traffic's vehicles where the sim has them, redrawn when sim time advances
#[allow(clippy::too_many_arguments)]
pub fn traffic(mut commands: Commands, play: Res<Play>, defs: Res<crate::defs::Defs>, table: Res<Table>, mut meshes: ResMut<Assets<Mesh>>, mut shown: ResMut<Shown>, mut vd: Local<Option<render_things::vehicle::Def>>, mut grid: Local<Option<render_kit::Grid>>, mut last_t: Local<Option<f64>>) {
    let now = play.rec.sim.now();
    if *last_t == Some(now) {
        return;
    }
    let t = &play.rec.sim.traffic;
    if t.vehicles.is_empty() && shown.traffic.is_empty() {
        *last_t = Some(now);
        return;
    }
    if vd.is_none() {
        match render_things::vehicle::Def::load() {
            Ok(d) => *vd = Some(d),
            Err(e) => {
                eprintln!("{e:#}: the traffic is not drawn");
                return;
            }
        }
    }
    let Some(d) = vd.as_ref() else { return };
    let list: Vec<render_things::vehicle::Vehicle> = t
        .vehicles
        .iter()
        .filter_map(|v| {
            let kind = sim::traffic::def().kind.get(&t.routes[v.route].kind)?;
            let (front, dir) = t.place(v);
            let half = kind.size[0] / 2.0;
            Some(d.of([front[0] - dir[0] * half, front[1] - dir[1] * half], dir[0].atan2(dir[1]), kind.size))
        })
        .collect();
    if grid.is_none() {
        *grid = play.rec.sim.map.terrain.as_ref().map(|t| render_kit::Grid { cell: t.cell, x0: t.x0, y0: t.y0, nx: t.nx, ny: t.ny, z: std::sync::Arc::from(t.z.as_slice()) });
    }
    let mut b = render_kit::Builder::new(grid.clone());
    render_things::vehicle::draw(&mut b, &list, d);
    let pieces = b.finish();
    let shown = &mut *shown;
    show(&mut commands, &mut meshes, &table, &defs, &mut shown.traffic, &pieces);
    *last_t = Some(now);
}

/// the game's things that stand for map props, drawn in their state (lid open, knocked over) and
/// redrawn when it changes (the static pieces leave these props out: stream::pieces `live`)
#[allow(clippy::too_many_arguments)]
pub fn things(
    mut commands: Commands,
    play: Res<Play>,
    defs: Res<crate::defs::Defs>,
    table: Res<Table>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut shown: ResMut<Shown>,
    mut kit: Local<Option<render_things::Kit>>,
    mut grid: Local<Option<render_kit::Grid>>,
    mut watch: Local<Option<Vec<(usize, Option<usize>, Option<String>)>>>,
) {
    if kit.is_none() {
        match render_things::kit() {
            Ok(k) => *kit = Some(k),
            Err(e) => {
                eprintln!("{e:#}: the game's things are not drawn");
                return;
            }
        }
    }
    let Some(k) = kit.as_ref() else { return };
    let map = &play.rec.sim.map;
    if grid.is_none() {
        *grid = map.terrain.as_ref().map(|t| render_kit::Grid { cell: t.cell, x0: t.x0, y0: t.y0, nx: t.nx, ny: t.ny, z: std::sync::Arc::from(t.z.as_slice()) });
    }
    let watch = watch.get_or_insert_with(|| {
        play.rec
            .sim
            .layer
            .things
            .iter()
            .enumerate()
            .filter_map(|(n, t)| {
                let prop = render_things::prop_of(&t.from);
                let row = defs.play.rows.get(&t.kind).filter(|_| t.from.is_empty()).cloned();
                (prop.is_some() || row.is_some()).then_some((n, prop, row))
            })
            .collect()
    });
    let shown = &mut *shown;
    for (n, prop, row) in watch.iter() {
        let Some(t) = play.rec.sim.layer.things.get(*n) else { continue };
        let Some(state) = play.rec.sim.things.get(*n) else { continue };
        let now = (state.lid > 0, state.tipped);
        let entry = shown.things.entry(*n).or_insert((None, vec![]));
        if entry.0 == Some(now) {
            continue;
        }
        let drawn = match (*prop, row.as_deref()) {
            (Some(i), _) => render_things::prop_in_state(map, i, k, grid.as_ref(), now.0, now.1),
            (None, Some(r)) => render_things::thing_in_state(r, state.p, t.facing, k, grid.as_ref(), now.0, now.1),
            _ => continue,
        };
        let Ok(pieces) = drawn else { continue };
        entry.0 = Some(now);
        show(&mut commands, &mut meshes, &table, &defs, &mut entry.1, &pieces);
    }
}
