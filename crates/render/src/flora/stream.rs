//! Streaming trees by plot cells (VIS-192): the cells within the mid distance of the camera (and a
//! cell's diagonal) have their trees' near and mid models asked of the worker threads; ready models
//! are placed in the engine a few a frame; a cell whose every tree has both levels gets them,
//! each with its distance range, and its far level then stands only beyond the mid distance; a cell
//! well beyond is given back to its far level alone. Tiny cards are thereby drawn near only (the
//! near level within the near distance), the mid level's merged cards out to the mid distance.

use super::{place, upload, Flora};
use crate::camera::controls::View;
use crate::defs::Defs;
use crate::material::{Table, World};
use crate::TheMap;
use bevy::camera::visibility::VisibilityRange;
use bevy::prelude::*;
use render_plants::Detail;

fn range(from: f64, to: f64, fade: f64) -> VisibilityRange {
    let (a, b, f) = (from as f32, to as f32, fade as f32);
    VisibilityRange { start_margin: a..a + f, end_margin: b..b + f, use_aabb: false }
}

#[allow(clippy::too_many_arguments)]
pub fn stream(
    mut commands: Commands,
    view: Res<View>,
    defs: Res<Defs>,
    mut table: ResMut<Table>,
    map: Res<TheMap>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<World>>,
    mut meshes: ResMut<Assets<Mesh>>,
    flora: Option<ResMut<Flora>>,
    mut last_cam: Local<Option<[f64; 2]>>,
) {
    let Some(mut flora) = flora else { return };
    let f = &mut *flora;
    let d = &defs.flora;
    let cam = [view.cam.x, view.cam.y];
    // drain completed models and reap finished worker channels so builders never accumulate
    let mut got_new = false;
    f.builders.retain(|b| {
        let Ok(r) = b.ready.lock() else { return false };
        loop {
            match r.try_recv() {
                Ok(m) => {
                    f.waiting.push_back(m);
                    got_new = true;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => return true,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => return false,
            }
        }
    });
    let mut uploaded = false;
    let mut built_this_frame = 0usize;
    while built_this_frame < d.builds_per_frame {
        let Some(m) = f.waiting.pop_front() else { break };
        // drop stale models whose cells were evicted while background workers were building them
        if !f.asked.contains(&(m.key.clone(), m.detail)) {
            continue;
        }
        let (k, parts) = upload(m, &defs, &mut table, &mut images, &mut materials, &mut meshes);
        f.models.insert(k, parts);
        built_this_frame += 1;
        uploaded = true;
    }
    // skip cell scans and allocations on steady frames when nothing changed and camera barely moved
    let moved = last_cam.is_none_or(|p| {
        let dx = p[0] - cam[0];
        let dy = p[1] - cam[1];
        dx * dx + dy * dy >= 1.0
    });
    if !moved && !uploaded && !got_new {
        return;
    }
    *last_cam = Some(cam);
    let dist2 = |c: &(i64, i64)| {
        let dx = (c.0 as f64 + 0.5) * d.cell - cam[0];
        let dy = (c.1 as f64 + 0.5) * d.cell - cam[1];
        dx * dx + dy * dy
    };
    let reach = d.mid + d.cell * std::f64::consts::SQRT_2;
    let reach2 = reach * reach;
    let want: Vec<(i64, i64)> = f.cells.keys().filter(|c| dist2(c) <= reach2).copied().collect();
    // ask for the models the wanted cells lack
    let mut jobs = vec![];
    for c in &want {
        if f.live.contains_key(c) {
            continue;
        }
        for &n in &f.cells[c] {
            let i = &f.insts[n];
            for det in [Detail::Near, Detail::Mid] {
                let k = (i.key.clone(), det);
                if !f.models.contains_key(&k) && f.asked.insert(k) {
                    jobs.push((map.0.trees[i.tree].clone(), i.key.clone(), det));
                }
            }
        }
    }
    if !jobs.is_empty() {
        f.builders.push(super::models::spawn(defs.clone(), d.clone(), f.season, jobs));
    }
    // cells whose models are all ready take their near and mid levels
    let far_start = (d.mid - d.cell * std::f64::consts::FRAC_1_SQRT_2).max(d.near);
    for c in &want {
        if f.live.contains_key(c) {
            continue;
        }
        let ready = f.cells[c].iter().all(|n| [Detail::Near, Detail::Mid].iter().all(|det| f.models.contains_key(&(f.insts[*n].key.clone(), *det))));
        if !ready {
            continue;
        }
        let mut ents = vec![];
        for &n in &f.cells[c] {
            let i = &f.insts[n];
            ents.extend(place(&mut commands, &f.models[&(i.key.clone(), Detail::Near)], i.place, Some(range(0.0, d.near, d.fade))));
            ents.extend(place(&mut commands, &f.models[&(i.key.clone(), Detail::Mid)], i.place, Some(range(d.near, d.mid, d.fade))));
        }
        if let Some(far_ents) = f.far.get(c) {
            for &e in far_ents {
                commands.entity(e).insert(range(far_start, f64::from(f32::MAX), d.fade));
            }
        }
        f.live.insert(*c, ents);
    }
    // cells well beyond go back to their far level alone
    let keep_reach = reach * d.keep;
    let keep_reach2 = keep_reach * keep_reach;
    let gone: Vec<(i64, i64)> = f.live.keys().filter(|c| dist2(c) > keep_reach2).copied().collect();
    if !gone.is_empty() {
        for c in gone {
            for e in f.live.remove(&c).unwrap_or_default() {
                commands.entity(e).despawn();
            }
            if let Some(far_ents) = f.far.get(&c) {
                for &e in far_ents {
                    commands.entity(e).remove::<VisibilityRange>();
                }
            }
        }
        // evict near/mid GPU meshes no active or wanted cell still references (far stays cell-batched)
        let mut used: std::collections::BTreeSet<super::models::Key> = std::collections::BTreeSet::new();
        for c in f.live.keys().chain(&want) {
            if let Some(list) = f.cells.get(c) {
                for &n in list {
                    used.insert(f.insts[n].key.clone());
                }
            }
        }
        f.models.retain(|(k, _), _| used.contains(k));
        f.asked.retain(|(k, _)| used.contains(k));
        f.waiting.retain(|m| used.contains(&m.key));
    }
}
