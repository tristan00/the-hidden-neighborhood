//! Streaming trees by plot cells (VIS-192): the cells within the mid distance of the camera (and a
//! cell's diagonal) have their trees' near and mid models asked of the worker threads; ready models
//! are placed in the engine a few a frame; a cell whose every tree has both levels gets them,
//! each with its distance range, and its far level then stands only beyond the mid distance; a cell
//! well beyond is given back to its far level alone. Tiny cards are thereby drawn near only (the
//! near level within the near distance), the mid level's merged cards out to the mid distance.

use super::{place, upload, Flora};
use crate::camera::controls::View;
use crate::defs::Defs;
use crate::material::Table;
use crate::TheMap;
use bevy::camera::visibility::VisibilityRange;
use bevy::prelude::*;
use render_plants::Detail;

fn range(from: f64, to: f64, fade: f64) -> VisibilityRange {
    let (a, b, f) = (from as f32, to as f32, fade as f32);
    VisibilityRange { start_margin: a..a + f, end_margin: b..b + f, use_aabb: false }
}

#[allow(clippy::too_many_arguments)]
pub fn stream(mut commands: Commands, view: Res<View>, defs: Res<Defs>, table: Res<Table>, map: Res<TheMap>, mut meshes: ResMut<Assets<Mesh>>, flora: Option<ResMut<Flora>>) {
    let Some(mut flora) = flora else { return };
    let f = &mut *flora;
    let d = &defs.flora;
    let cam = [view.cam.x, view.cam.y];
    let centre = |c: &(i64, i64)| [(c.0 as f64 + 0.5) * d.cell, (c.1 as f64 + 0.5) * d.cell];
    let dist = |c: &(i64, i64)| {
        let p = centre(c);
        (p[0] - cam[0]).hypot(p[1] - cam[1])
    };
    let reach = d.mid + d.cell * std::f64::consts::SQRT_2;
    let want: Vec<(i64, i64)> = f.cells.keys().filter(|c| dist(c) <= reach).copied().collect();
    // ask for the models the wanted cells lack
    let mut jobs = vec![];
    for c in &want {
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
    for b in &f.builders {
        if let Ok(r) = b.ready.lock() {
            f.waiting.extend(r.try_iter());
        }
    }
    for _ in 0..d.builds_per_frame {
        let Some(m) = f.waiting.pop_front() else { break };
        let (k, parts) = upload(m, &table, &mut meshes);
        f.models.insert(k, parts);
    }
    // cells whose models are all ready take their near and mid levels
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
            for e in &f.far[n] {
                commands.entity(*e).insert(range(d.mid, f64::from(f32::MAX), d.fade));
            }
        }
        f.live.insert(*c, ents);
    }
    // cells well beyond go back to their far level alone
    let gone: Vec<(i64, i64)> = f.live.keys().filter(|c| dist(c) > reach * d.keep).copied().collect();
    for c in gone {
        for e in f.live.remove(&c).unwrap_or_default() {
            commands.entity(e).despawn();
        }
        for &n in &f.cells[&c] {
            for e in &f.far[n] {
                commands.entity(*e).remove::<VisibilityRange>();
            }
        }
    }
}
