use crate::assets::ModelLibrary;
use crate::camera::controls::View;
use crate::camera::to_bevy;
use crate::defs::Defs;
use crate::light::{self, Conditions};
use crate::material::{Table, World};
use crate::TheMap;
use bevy::camera::visibility::VisibilityRange;
use bevy::light::NotShadowCaster;
use bevy::prelude::*;
use map::schema::Map;
use rayon::prelude::*;
use render_kit::Grid;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex, OnceLock};

const IMMEDIATE_M: f64 = 16.0;
const UPLOADS_PER_FRAME: usize = 2;

struct Entry {
    idx: usize,
    bb: [f64; 4],
    rad: f32,
    centre: [f64; 3],
}

struct Built {
    idx: usize,
    rad: f32,
    centre: [f64; 3],
    meshes: Vec<(String, Mesh)>,
}

struct Builder {
    ready: Mutex<Receiver<Built>>,
}

#[derive(Resource)]
pub struct Interiors {
    entries: Vec<Entry>,
    ground: Option<Grid>,
    live: BTreeMap<usize, Vec<Entity>>,
    asked: BTreeSet<usize>,
    waiting: VecDeque<Built>,
    builders: Vec<Builder>,
}

struct Shared {
    defs: render_buildings::Defs,
}

static SHARED: OnceLock<Option<Shared>> = OnceLock::new();

fn shared() -> Option<&'static Shared> {
    SHARED
        .get_or_init(|| {
            let defs = render_buildings::Defs::load().ok()?;
            Some(Shared { defs })
        })
        .as_ref()
}

#[inline]
fn dist2_bb(bb: [f64; 4], p: [f64; 2]) -> f64 {
    let dx = (bb[0] - p[0]).max(0.0).max(p[0] - bb[2]);
    let dy = (bb[1] - p[1]).max(0.0).max(p[1] - bb[3]);
    dx * dx + dy * dy
}

fn build_one(map: &Map, ground: Option<&Grid>, defs: &Defs, idx: usize, rad: f32, centre: [f64; 3]) -> Option<Built> {
    let sh = shared()?;
    let it = map.interiors.get(idx)?;
    let bl = map.buildings.get(it.building)?;
    let pieces = render_buildings::interior_pieces_for(bl, it, ground, &sh.defs).ok()?;
    let mut by_row: BTreeMap<String, render_kit::Mesh> = BTreeMap::new();
    for p in pieces {
        if p.mesh.is_empty() {
            continue;
        }
        let Ok((row, _)) = defs.materials.row(&p.material) else { continue };
        let dst = by_row.entry(row.to_string()).or_default();
        let (cx, cy) = (centre[0], centre[1]);
        dst.positions.reserve(p.mesh.positions.len());
        for q in &p.mesh.positions {
            dst.positions.push([(q[0] as f64 - cx) as f32, (q[1] as f64 - cy) as f32, q[2]]);
        }
        dst.normals.extend_from_slice(&p.mesh.normals);
        dst.uvs.extend_from_slice(&p.mesh.uvs);
        dst.colours.extend_from_slice(&p.mesh.colours);
        dst.wear.extend_from_slice(&p.mesh.wear);
    }
    let mut openings_local: Vec<[f64; 3]> = Vec::new();
    for o in bl.openings.iter().filter(|o| o.part.is_none() && matches!(o.kind.as_str(), "window" | "shopfront" | "door" | "open")) {
        let Some(ring) = bl.rings.get(o.ring) else { continue };
        let open_r = render_kit::plane::open_ring(ring);
        let (Some(a), Some(c)) = (open_r.get(o.edge), open_r.get((o.edge + 1) % open_r.len().max(1))) else { continue };
        let Some((u, _)) = render_kit::plane::dir(*a, *c) else { continue };
        let p = [a[0] + u[0] * o.along - centre[0], a[1] + u[1] * o.along - centre[1], bl.base + o.sill + o.height * 0.5];
        openings_local.push(p);
    }
    let meshes = by_row
        .into_iter()
        .filter(|(_, m)| !m.is_empty())
        .map(|(row, m)| {
            let sky: Vec<f32> = if openings_local.is_empty() {
                vec![0.35; m.positions.len()]
            } else {
                m.positions
                    .iter()
                    .map(|q| {
                        let d2 = openings_local
                            .iter()
                            .map(|o| {
                                let dx = q[0] as f64 - o[0];
                                let dy = q[1] as f64 - o[1];
                                let dz = q[2] as f64 - o[2];
                                dx * dx + dy * dy + dz * dz
                            })
                            .fold(f64::INFINITY, f64::min);
                        let t = (1.0 - d2.sqrt() / 8.0).clamp(0.0, 1.0);
                        (0.25 + 0.40 * t) as f32
                    })
                    .collect()
            };
            (row, crate::stream::mesh(m, Some(&sky)))
        })
        .collect();
    Some(Built { idx, rad, centre, meshes })
}

#[allow(clippy::too_many_arguments)]
fn spawn_built(
    commands: &mut Commands,
    b: Built,
    map: &Map,
    defs: &Defs,
    conditions: &Conditions,
    spawn_m: f64,
    table: &mut Table,
    lib: &mut ModelLibrary,
    images: &mut Assets<Image>,
    materials: &mut Assets<World>,
    meshes: &mut Assets<Mesh>,
) -> Vec<Entity> {
    table.ensure(b.meshes.iter().map(|(r, _)| r.as_str()), &defs.materials, &defs.weather, images, materials);
    let place = Transform::from_translation(to_bevy(b.centre));
    let end_lo = (spawn_m as f32 + 12.0 + b.rad).max(24.0);
    let end_hi = end_lo + 8.0;
    let range = VisibilityRange { start_margin: 0.0..0.0, end_margin: end_lo..end_hi, use_aabb: true };
    let mut ents = Vec::with_capacity(b.meshes.len() + 16);
    for (row, m) in b.meshes {
        let Some(mat) = table.handles.get(&row) else { continue };
        let e = commands.spawn((
            Mesh3d(meshes.add(m)),
            MeshMaterial3d(mat.clone()),
            place,
            range.clone(),
            NotShadowCaster,
            DespawnOnExit(crate::AppState::Playing),
        ));
        ents.push(e.id());
    }
    if let Some(it) = map.interiors.get(b.idx) {
        if let Some(bl) = map.buildings.get(it.building) {
            let lighting = light::lighting(conditions, &map.meta, &defs.light);
            let pl = light::place(map, &lighting, &defs.light);
            super::spawn_furniture_for(
                commands,
                lib,
                table,
                defs,
                &conditions.weather,
                pl,
                bl,
                it,
                images,
                meshes,
                materials,
                &mut ents,
            );
        }
    }
    ents
}

fn dispatch(map: Arc<Map>, ground: Option<Grid>, defs: Defs, jobs: Vec<(usize, f32, [f64; 3])>) -> Builder {
    let (tx, rx) = channel();
    rayon::spawn(move || {
        jobs.into_par_iter().for_each_with(tx, |tx, (idx, rad, centre)| {
            if let Some(built) = build_one(&map, ground.as_ref(), &defs, idx, rad, centre) {
                let _ = tx.send(built);
            }
        });
    });
    Builder { ready: Mutex::new(rx) }
}

#[allow(clippy::too_many_arguments)]
pub fn start_system(
    mut commands: Commands,
    map: Res<TheMap>,
    view: Res<View>,
    defs: Res<Defs>,
    conditions: Res<Conditions>,
    quality: Option<Res<crate::quality::Graphics>>,
    mut table: ResMut<Table>,
    mut lib: ResMut<ModelLibrary>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<World>>,
    mut meshes: ResMut<Assets<Mesh>>,
) {
    if map.0.interiors.is_empty() {
        return;
    }
    let spawn_m = quality.as_deref().copied().unwrap_or_default().spec().interior_spawn_m.max(28.0);
    let ground = map.0.terrain.as_ref().map(|t| Grid {
        cell: t.cell,
        x0: t.x0,
        y0: t.y0,
        nx: t.nx,
        ny: t.ny,
        z: Arc::from(t.z.as_slice()),
    });
    let mut entries = Vec::with_capacity(map.0.interiors.len());
    for (idx, it) in map.0.interiors.iter().enumerate() {
        let Some(bl) = map.0.buildings.get(it.building) else { continue };
        let mut bb = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
        for r in &bl.rings {
            for p in r {
                bb[0] = bb[0].min(p[0]);
                bb[1] = bb[1].min(p[1]);
                bb[2] = bb[2].max(p[0]);
                bb[3] = bb[3].max(p[1]);
            }
        }
        if bb[0].is_finite() {
            let centre = [(bb[0] + bb[2]) * 0.5, (bb[1] + bb[3]) * 0.5, 0.0];
            let rad = 0.5 * (bb[2] - bb[0]).hypot(bb[3] - bb[1]) as f32;
            entries.push(Entry { idx, bb, rad, centre });
        }
    }
    let cam = [view.cam.x, view.cam.y];
    let imm = spawn_m.min(IMMEDIATE_M);
    let imm2 = imm * imm;
    let spawn2 = spawn_m * spawn_m;
    let mut immediate = Vec::new();
    let mut bg = Vec::new();
    let mut asked = BTreeSet::new();
    for e in &entries {
        let d2 = dist2_bb(e.bb, cam);
        if d2 <= imm2 {
            immediate.push((e.idx, e.rad, e.centre));
            asked.insert(e.idx);
        } else if d2 <= spawn2 {
            bg.push((e.idx, e.rad, e.centre));
            asked.insert(e.idx);
        }
    }
    let built_now: Vec<Built> = immediate
        .into_par_iter()
        .filter_map(|(idx, rad, centre)| build_one(&map.0, ground.as_ref(), &defs, idx, rad, centre))
        .collect();
    let mut live = BTreeMap::new();
    for b in built_now {
        let idx = b.idx;
        live.insert(
            idx,
            spawn_built(&mut commands, b, &map.0, &defs, &conditions, spawn_m, &mut table, &mut lib, &mut images, &mut materials, &mut meshes),
        );
    }
    let mut builders = Vec::new();
    if !bg.is_empty() {
        builders.push(dispatch(Arc::clone(&map.0), ground.clone(), defs.clone(), bg));
    }
    commands.insert_resource(Interiors { entries, ground, live, asked, waiting: VecDeque::new(), builders });
}

#[allow(clippy::too_many_arguments)]
pub fn stream(
    mut commands: Commands,
    view: Res<View>,
    defs: Res<Defs>,
    conditions: Res<Conditions>,
    quality: Option<Res<crate::quality::Graphics>>,
    mut table: ResMut<Table>,
    mut lib: ResMut<ModelLibrary>,
    map: Res<TheMap>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<World>>,
    mut meshes: ResMut<Assets<Mesh>>,
    interiors: Option<ResMut<Interiors>>,
    world_gen: Res<crate::WorldGen>,
    mut seen_gen: Local<u64>,
    mut last_cam: Local<Option<[f64; 2]>>,
) {
    if *seen_gen != world_gen.0 {
        *seen_gen = world_gen.0;
        *last_cam = None;
    }
    let Some(mut interiors) = interiors else { return };
    let st = &mut *interiors;
    let cam = [view.cam.x, view.cam.y];

    let mut got_new = false;
    st.builders.retain(|b| {
        let Ok(r) = b.ready.lock() else { return false };
        loop {
            match r.try_recv() {
                Ok(m) => {
                    st.waiting.push_back(m);
                    got_new = true;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => return true,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => return false,
            }
        }
    });

    let spawn_m = quality.as_deref().copied().unwrap_or_default().spec().interior_spawn_m.max(28.0);
    let keep_m = spawn_m + 10.0;
    let mut uploaded = 0usize;
    while uploaded < UPLOADS_PER_FRAME {
        let Some(b) = st.waiting.pop_front() else { break };
        if !st.asked.contains(&b.idx) || st.live.contains_key(&b.idx) {
            continue;
        }
        let idx = b.idx;
        st.live.insert(
            idx,
            spawn_built(&mut commands, b, &map.0, &defs, &conditions, spawn_m, &mut table, &mut lib, &mut images, &mut materials, &mut meshes),
        );
        uploaded += 1;
    }

    let moved = last_cam.is_none_or(|p| {
        let dx = p[0] - cam[0];
        let dy = p[1] - cam[1];
        dx * dx + dy * dy >= 4.0
    });
    if !moved && uploaded == 0 && !got_new {
        return;
    }
    *last_cam = Some(cam);

    let spawn2 = spawn_m * spawn_m;
    let keep2 = keep_m * keep_m;
    let mut jobs = Vec::new();
    let mut keep_set = BTreeSet::new();
    for e in &st.entries {
        let d2 = dist2_bb(e.bb, cam);
        if d2 <= keep2 {
            keep_set.insert(e.idx);
            if d2 <= spawn2 && !st.live.contains_key(&e.idx) && st.asked.insert(e.idx) {
                jobs.push((e.idx, e.rad, e.centre));
            }
        }
    }
    if !jobs.is_empty() {
        st.builders.push(dispatch(Arc::clone(&map.0), st.ground.clone(), defs.clone(), jobs));
    }
    let gone: Vec<usize> = st.live.keys().filter(|idx| !keep_set.contains(idx)).copied().collect();
    for idx in gone {
        if let Some(ents) = st.live.remove(&idx) {
            for e in ents {
                commands.entity(e).despawn();
            }
        }
    }
    st.asked.retain(|idx| keep_set.contains(idx));
    st.waiting.retain(|b| keep_set.contains(&b.idx));
}
