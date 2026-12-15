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
use std::collections::BTreeMap;

/// streaming radii (m) with hysteresis for live bodies and interactive props
const BODY_OUTDOOR_SPAWN_M: f64 = 220.0;
const BODY_OUTDOOR_KEEP_M: f64 = 250.0;
const BODY_INDOOR_SPAWN_M: f64 = 55.0;
const BODY_INDOOR_KEEP_M: f64 = 70.0;
const THING_SPAWN_M: f64 = 140.0;
const THING_KEEP_M: f64 = 175.0;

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
    /// frame stamp for zero-alloc eviction of gone or distant bodies
    seen_frame: u64,
    /// last static state skinned so stationary bodies skip redundant re-skinning and GPU uploads
    last_static: Option<([f64; 3], f64, String, String)>,
    /// an entity, its mesh, and its active material handle per piece
    parts: Vec<(Entity, Handle<Mesh>, Handle<crate::material::World>)>,
}

#[derive(Resource, Default)]
pub struct Shown {
    frame: u64,
    /// shared terrain height grid (built once, reused by traffic and things without duplicating DEM RAM)
    grid: Option<render_kit::Grid>,
    bodies: BTreeMap<u32, Body>,
    /// cached compressed GPU meshes per `(vehicle kind, palette slot)` for zero-rebuild instanced traffic
    traffic_models: BTreeMap<(String, usize), Vec<(Handle<Mesh>, Handle<crate::material::World>)>>,
    /// active moving traffic vehicle part entities keyed by vehicle id with last-seen stamp
    traffic_ents: BTreeMap<u32, (u64, Vec<Entity>)>,
    traffic_frame: u64,
    /// cached compressed GPU meshes per `(row_name, open, tipped)` for instanced game things (e.g. home bins)
    thing_models: BTreeMap<(String, bool, bool), Vec<(Handle<Mesh>, Handle<crate::material::World>)>>,
    /// each live game thing drawn (by its index): `(state, entities)`
    things: BTreeMap<usize, ((bool, bool), Vec<Entity>)>,
}

impl Shown {
    fn terrain_grid(&mut self, map: &map::schema::Map) -> Option<&render_kit::Grid> {
        if self.grid.is_none() {
            self.grid = map.terrain.as_ref().map(|t| render_kit::Grid { cell: t.cell, x0: t.x0, y0: t.y0, nx: t.nx, ny: t.ny, z: std::sync::Arc::from(t.z.as_slice()) });
        }
        self.grid.as_ref()
    }
}

/// the built GPU meshes handed to entities: an entity per piece kept from frame to frame, its mesh
/// replaced in place; material only re-inserted when it actually changes
#[allow(clippy::too_many_arguments)]
fn show(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    table: &mut Table,
    images: &mut Assets<Image>,
    materials: &mut Assets<crate::material::World>,
    defs: &crate::defs::Defs,
    parts: &mut Vec<(Entity, Handle<Mesh>, Handle<crate::material::World>)>,
    built: Vec<(String, Mesh)>,
) {
    table.ensure(
        built.iter().filter_map(|(mat, _)| defs.materials.row(mat).ok().map(|(r, _)| r)),
        &defs.materials,
        &defs.weather,
        images,
        materials,
    );
    let mut k = 0;
    for (mat_name, mesh) in built {
        let Ok((row, _)) = defs.materials.row(&mat_name) else { continue };
        let Some(material) = table.handles.get(row) else { continue };
        if let Some((e, h, cur_mat)) = parts.get_mut(k) {
            let _ = meshes.insert(h.id(), mesh);
            if *cur_mat != *material {
                *cur_mat = material.clone();
                commands.entity(*e).insert(MeshMaterial3d(material.clone()));
            }
        } else {
            let h = meshes.add(mesh);
            let e = commands.spawn((Mesh3d(h.clone()), MeshMaterial3d(material.clone()), Transform::default())).id();
            parts.push((e, h, material.clone()));
        }
        k += 1;
    }
    for (e, _, _) in parts.drain(k..) {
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
pub fn draw(
    mut commands: Commands,
    play: Res<Play>,
    view: Res<View>,
    time: Res<Time<Real>>,
    defs: Res<crate::defs::Defs>,
    mut table: ResMut<Table>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<crate::material::World>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut shown: ResMut<Shown>,
) {
    let dt = time.delta_secs_f64();
    let sim = &play.rec.sim;
    let now = sim.now();
    let ground = |p: [f64; 2]| sim.map.terrain.as_ref().map_or(0.0, |t| t.at(p));
    let player_id = sim.player.map(|i| sim.agents[i].id);
    // hide the tracked body in first-person walk view (and the detached observer body while flying)
    // so heads/snouts never clip into the camera
    let hide_id = if view.mode == crate::camera::Mode::Walk && view.cam.top.is_none() {
        play.follow.or(player_id)
    } else if play.is_observer() && view.mode == crate::camera::Mode::Fly {
        player_id
    } else {
        None
    };
    let cam = [view.cam.x, view.cam.y];
    let shown = &mut *shown;
    shown.frame = shown.frame.wrapping_add(1);
    let frame = shown.frame;
    struct Job {
        id: u32,
        body: Body,
        motion: Motion,
        swimming: bool,
        is_still: bool,
        followed: Option<([f64; 3], f64)>,
        pose_str: String,
        prop_str: String,
        rate: f64,
        first_pose: bool,
    }
    let mut jobs: Vec<Job> = Vec::new();
    for a in &sim.agents {
        if !a.present || a.sheltered || Some(a.id) == hide_id {
            continue;
        }
        let ab = &a.body;
        let dx = ab.p[0] - cam[0];
        let dy = ab.p[1] - cam[1];
        let d2 = dx * dx + dy * dy;
        let pinned = Some(a.id) == player_id || Some(a.id) == play.follow;
        let already = shown.bodies.contains_key(&a.id);
        if !pinned {
            let lim = match (ab.indoor.is_some(), already) {
                (true, false) => BODY_INDOOR_SPAWN_M,
                (true, true) => BODY_INDOOR_KEEP_M,
                (false, false) => BODY_OUTDOOR_SPAWN_M,
                (false, true) => BODY_OUTDOOR_KEEP_M,
            };
            if d2 > lim * lim {
                continue;
            }
        }
        let dist = d2.sqrt();
        let level = lod::level(dist);
        let pos = [ab.p[0], ab.p[1], ab.z];
        let rebuild = shown.bodies.get(&a.id).is_none_or(|b| b.reach != level.distance);
        let due = rebuild || shown.bodies.get(&a.id).is_some_and(|b| lod::due(level, b.posed, now));
        if !due {
            if let Some(b) = shown.bodies.get_mut(&a.id) {
                b.seen_frame = frame;
                let _ = b.track.follow(pos, ab.yaw, dt);
            }
            continue;
        }
        let (pose_str, prop_str) = a.pose(now);
        let swimming = ab.mode == sim::body::Mode::Swim;
        // keep nearby figures (<35 m) and figures mid-transition alive with breathing, idle look,
        // tail/ear cycles and smooth pose blending; skip redundant static re-skinning beyond 35 m
        let anim_settled = shown.bodies.get(&a.id).is_some_and(|b| b.anim.state.mix.len() <= 1 && b.anim.state.speed <= 0.02);
        let is_still = dist >= 35.0 && anim_settled && ab.speed == 0.0 && !swimming && !rebuild && ab.mode == sim::body::Mode::Ground;
        let followed = if is_still {
            shown.bodies.get_mut(&a.id).and_then(|b| {
                let f = b.track.follow(pos, ab.yaw, dt);
                if b.last_static.as_ref().is_some_and(|(lp, ly, lpose, lprop)| *lp == f.0 && *ly == f.1 && lpose == pose_str && lprop == prop_str) {
                    b.seen_frame = frame;
                    b.posed = now;
                    return None;
                }
                Some(f)
            })
        } else {
            None
        };
        if is_still && followed.is_none() {
            continue;
        }
        let m = Motion {
            kind: ab.t.kind.clone(),
            seed: a.seed,
            age_years: ab.t.age,
            height_m: ab.t.height,
            mass_kg: ab.t.mass,
            position: pos,
            yaw: ab.yaw,
            speed: ab.speed,
            gait: ab.gait.name().into(),
            mode: ab.mode.name().into(),
            pose: pose_str.into(),
            prop: prop_str.into(),
            time: now,
        };
        let body = if rebuild {
            let Ok(fig) = Figure::new(&m.spec(), &play.weather, level) else { continue };
            let old = shown.bodies.remove(&a.id);
            let (anim, track, parts) = old.map_or_else(|| (Animator::default(), Track::default(), vec![]), |b| (b.anim, b.track, b.parts));
            Body { fig, reach: level.distance, anim, track, posed: f64::MIN, swam: None, seen_frame: frame, last_static: None, parts }
        } else {
            let Some(b) = shown.bodies.remove(&a.id) else { continue };
            b
        };
        jobs.push(Job {
            id: a.id,
            body,
            motion: m,
            swimming,
            is_still,
            followed,
            pose_str: pose_str.to_string(),
            prop_str: prop_str.to_string(),
            rate: level.rate,
            first_pose: rebuild,
        });
    }
    let play_def = &defs.play;
    let run_job = |mut job: Job| -> (u32, Body, Option<Vec<(String, Mesh)>>) {
        job.body.seen_frame = frame;
        let (at, yaw) = job.followed.unwrap_or_else(|| job.body.track.follow(job.motion.position, job.motion.yaw, dt));
        (job.motion.position, job.motion.yaw) = (at, yaw);
        // stagger initial pose phase by agent id so bodies at the same LOD tier spread across frames
        // instead of thundering-herding on synchronized ticks
        let phase = if job.first_pose && job.rate > 0.0 {
            ((job.id as f64 * 0.618_033_988_749_895).fract()) / job.rate
        } else {
            0.0
        };
        job.body.posed = now - phase;
        job.body.last_static = job.is_still.then(|| (at, yaw, job.pose_str, job.prop_str));
        let built = match job.body.anim.step(&job.body.fig, &job.motion, &ground).and_then(|pose| job.body.fig.draw(&pose)) {
            Ok(mut pieces) => {
                job.body.swam = if job.swimming { Some(job.body.swam.unwrap_or(now)) } else { None };
                if let Some(entered) = job.body.swam {
                    pieces.extend(rings(at, entered, now, play_def));
                }
                Some(pieces.into_iter().map(|p| (p.material, stream::dynamic_mesh(p.mesh, None))).collect())
            }
            Err(_) => None,
        };
        (job.id, job.body, built)
    };
    let finished: Vec<(u32, Body, Option<Vec<(String, Mesh)>>)> = if jobs.len() >= 2 {
        use rayon::prelude::*;
        jobs.into_par_iter().map(run_job).collect()
    } else {
        jobs.into_iter().map(run_job).collect()
    };
    for (id, mut body, built) in finished {
        if let Some(built) = built {
            show(&mut commands, &mut meshes, &mut table, &mut images, &mut materials, &defs, &mut body.parts, built);
        }
        shown.bodies.insert(id, body);
    }
    shown.bodies.retain(|_, b| {
        let keep = b.seen_frame == frame;
        if !keep {
            for (e, _, _) in b.parts.drain(..) {
                commands.entity(e).despawn();
            }
        }
        keep
    });
}

/// the traffic's vehicles where the sim has them, instanced from cached compressed GPU meshes and
/// updated via entity Transforms when sim time advances
#[allow(clippy::too_many_arguments)]
pub fn traffic(
    mut commands: Commands,
    play: Res<Play>,
    defs: Res<crate::defs::Defs>,
    mut table: ResMut<Table>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<crate::material::World>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut shown: ResMut<Shown>,
    mut transforms: Query<&mut Transform>,
    mut vd: Local<Option<render_things::vehicle::Def>>,
    mut last_t: Local<Option<f64>>,
) {
    let now = play.rec.sim.now();
    if *last_t == Some(now) {
        return;
    }
    let t = &play.rec.sim.traffic;
    if t.vehicles.is_empty() && shown.traffic_ents.is_empty() {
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
    let shown = &mut *shown;
    shown.traffic_frame = shown.traffic_frame.wrapping_add(1);
    let tf = shown.traffic_frame;
    let pal_len = d.palette_len();
    let grid = shown.terrain_grid(&play.rec.sim.map).cloned();
    for v in &t.vehicles {
        let kind_name = &t.routes[v.route].kind;
        let Some(kind) = sim::traffic::def().kind.get(kind_name) else { continue };
        let (front, dir) = t.place(v);
        let half = kind.size[0] * 0.5;
        let mid = [front[0] - dir[0] * half, front[1] - dir[1] * half];
        let z = grid.as_ref().map_or(0.0, |g| g.at(mid));
        let heading = dir[0].atan2(dir[1]);
        let xform = Transform::from_translation(crate::camera::to_bevy([mid[0], mid[1], z])).with_rotation(Quat::from_rotation_y(-heading as f32));
        if let Some((seen, ents)) = shown.traffic_ents.get_mut(&v.id) {
            *seen = tf;
            for &e in ents.iter() {
                if let Ok(mut tr) = transforms.get_mut(e) {
                    *tr = xform;
                }
            }
            continue;
        }
        let slot = (v.id as usize) % pal_len;
        let model_key = (kind_name.clone(), slot);
        let parts = shown.traffic_models.entry(model_key).or_insert_with(|| {
            let mut b = render_kit::Builder::new(None);
            render_things::vehicle::draw(&mut b, None, &[d.of_slot(kind.size, slot)], d);
            let built = b.finish();
            table.ensure(
                built.iter().filter_map(|p| defs.materials.row(&p.material).ok().map(|(r, _)| r)),
                &defs.materials,
                &defs.weather,
                &mut images,
                &mut materials,
            );
            built
                .into_iter()
                .filter_map(|p| {
                    let (row, _) = defs.materials.row(&p.material).ok()?;
                    let mat = table.handles.get(row)?.clone();
                    Some((meshes.add(stream::mesh(p.mesh, None)), mat))
                })
                .collect()
        });
        let ents: Vec<Entity> = parts.iter().map(|(mh, mat)| commands.spawn((Mesh3d(mh.clone()), MeshMaterial3d(mat.clone()), xform)).id()).collect();
        shown.traffic_ents.insert(v.id, (tf, ents));
    }
    shown.traffic_ents.retain(|_, (seen, ents)| {
        let keep = *seen == tf;
        if !keep {
            for e in ents.drain(..) {
                commands.entity(e).despawn();
            }
        }
        keep
    });
    *last_t = Some(now);
}

/// spatial index of watched interactive things for O(nearby) streaming around the camera
pub struct ThingWatch {
    cell: f64,
    items: Vec<(usize, Option<usize>, Option<String>)>,
    grid: map::gx::GridMap<(i64, i64), Vec<usize>>,
}

impl ThingWatch {
    fn build(sim: &sim::world::Sim, defs: &crate::defs::Defs) -> ThingWatch {
        const CELL: f64 = 32.0;
        let inv = 1.0 / CELL;
        let mut items = Vec::new();
        let mut grid: map::gx::GridMap<(i64, i64), Vec<usize>> = map::gx::GridMap::default();
        for (n, st) in sim.things.iter().enumerate() {
            if !st.active {
                continue;
            }
            let layer_t = sim.layer.things.get(n);
            let prop = layer_t.and_then(|t| render_things::prop_of(&t.from));
            let row = defs
                .play
                .rows
                .get(&st.kind)
                .filter(|_| layer_t.is_none_or(|t| t.from.is_empty()))
                .cloned();
            if prop.is_some() || row.is_some() {
                let idx = items.len();
                let key = ((st.p[0] * inv).floor() as i64, (st.p[1] * inv).floor() as i64);
                grid.entry(key).or_default().push(idx);
                items.push((n, prop, row));
            }
        }
        ThingWatch { cell: CELL, items, grid }
    }
}

/// the game's things that stand for map props, streamed around the camera in their state (lid open,
/// knocked over) and redrawn when it changes (the static pieces leave these props out: stream::pieces `live`)
#[allow(clippy::too_many_arguments)]
pub fn things(
    mut commands: Commands,
    play: Res<Play>,
    view: Res<View>,
    defs: Res<crate::defs::Defs>,
    mut table: ResMut<Table>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<crate::material::World>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut shown: ResMut<Shown>,
    mut kit: Local<Option<&'static render_things::Kit>>,
    mut watch: Local<Option<ThingWatch>>,
    mut last: Local<Option<(u64, [i64; 2])>>,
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
    let Some(k) = *kit else { return };
    let cam = [view.cam.x, view.cam.y];
    let key = (play.rec.sim.clock.tick, [cam[0].floor() as i64, cam[1].floor() as i64]);
    if *last == Some(key) {
        return;
    }
    *last = Some(key);
    let sim = &play.rec.sim;
    let map = &sim.map;
    let watch = watch.get_or_insert_with(|| ThingWatch::build(sim, &defs));
    let spawn2 = THING_SPAWN_M * THING_SPAWN_M;
    let keep2 = THING_KEEP_M * THING_KEEP_M;
    let shown = &mut *shown;
    let grid = shown.terrain_grid(map).cloned();

    // evict live things that moved beyond keep radius or became inactive
    shown.things.retain(|n, (_, ents)| {
        let keep = sim.things.get(*n).is_some_and(|st| {
            st.active && {
                let (dx, dy) = (st.p[0] - cam[0], st.p[1] - cam[1]);
                dx * dx + dy * dy <= keep2
            }
        });
        if !keep {
            for e in ents.drain(..) {
                commands.entity(e).despawn();
            }
        }
        keep
    });

    // visit only cells overlapping the spawn radius around the camera
    let inv = 1.0 / watch.cell;
    let rad = (THING_SPAWN_M * inv).ceil() as i64;
    let cx = (cam[0] * inv).floor() as i64;
    let cy = (cam[1] * inv).floor() as i64;
    for gy in (cy - rad)..=(cy + rad) {
        for gx in (cx - rad)..=(cx + rad) {
            let Some(bucket) = watch.grid.get(&(gx, gy)) else { continue };
            for &wi in bucket {
                let (n, prop, ref row) = watch.items[wi];
                let Some(state) = sim.things.get(n) else { continue };
                let (dx, dy) = (state.p[0] - cam[0], state.p[1] - cam[1]);
                if dx * dx + dy * dy > spawn2 {
                    continue;
                }
                let now = (state.lid > 0, state.tipped);
                if shown.things.get(&n).is_some_and(|(st, _)| *st == now) {
                    continue;
                }
                if let Some((_, mut old)) = shown.things.remove(&n) {
                    for e in old.drain(..) {
                        commands.entity(e).despawn();
                    }
                }
                let ents: Vec<Entity> = if let Some(i) = prop {
                    let Ok(pieces) = render_things::prop_in_state(map, i, k, grid.as_ref(), now.0, now.1) else { continue };
                    table.ensure(
                        pieces.iter().filter_map(|p| defs.materials.row(&p.material).ok().map(|(r, _)| r)),
                        &defs.materials,
                        &defs.weather,
                        &mut images,
                        &mut materials,
                    );
                    pieces
                        .into_iter()
                        .filter_map(|p| {
                            let (mr, _) = defs.materials.row(&p.material).ok()?;
                            let mat = table.handles.get(mr)?.clone();
                            let mh = meshes.add(stream::mesh(p.mesh, None));
                            Some(commands.spawn((Mesh3d(mh), MeshMaterial3d(mat), Transform::default())).id())
                        })
                        .collect()
                } else if let Some(r) = row.as_deref() {
                    let model_key = (r.to_string(), now.0, now.1);
                    let parts = shown.thing_models.entry(model_key).or_insert_with(|| {
                        let Ok(pieces) = render_things::thing_in_state(r, [0.0, 0.0], Some([0.0, 1.0]), k, None, now.0, now.1) else { return vec![] };
                        table.ensure(
                            pieces.iter().filter_map(|p| defs.materials.row(&p.material).ok().map(|(r, _)| r)),
                            &defs.materials,
                            &defs.weather,
                            &mut images,
                            &mut materials,
                        );
                        pieces
                            .into_iter()
                            .filter_map(|p| {
                                let (mr, _) = defs.materials.row(&p.material).ok()?;
                                let mat = table.handles.get(mr)?.clone();
                                Some((meshes.add(stream::mesh(p.mesh, None)), mat))
                            })
                            .collect()
                    });
                    let facing = sim.layer.things.get(n).and_then(|t| t.facing).unwrap_or([0.0, 1.0]);
                    let yaw = facing[0].atan2(facing[1]);
                    let z = grid.as_ref().map_or(0.0, |g| g.at(state.p));
                    let xform = Transform::from_translation(crate::camera::to_bevy([state.p[0], state.p[1], z])).with_rotation(Quat::from_rotation_y(-yaw as f32));
                    parts.iter().map(|(mh, mat)| commands.spawn((Mesh3d(mh.clone()), MeshMaterial3d(mat.clone()), xform)).id()).collect()
                } else {
                    continue;
                };
                shown.things.insert(n, (now, ents));
            }
        }
    }
}
