//! Grass blades (VEG83, GAM298): on the map's grass surfaces, blades grow in square patches round
//! the camera, denser in the inner rings; each blade stands on the ground's height, leaning with its
//! slope, lit by the ground's normal, darker at its foot (the ground occlusion of a sward), tinted
//! blade by blade; none grows on or by a building, a barrier, a prop or a trunk; blades are longer
//! along a lawn's edge (unmown). The player pushes the blades round it away (trampling). A patch is
//! drawn again when it changes ring or the player walks through it. Values in defs/render/flora.toml
//! [grass].

use crate::camera::controls::View;
use crate::defs::Defs;
use crate::material::Table;
use crate::TheMap;
use bevy::prelude::*;
use map::schema::Map;
use render_kit::plane::{inside, seg_dist};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct GrassDef {
    /// the material row the blades are drawn with
    pub material: String,
    /// patches (m) and rings round the camera: [outer radius (m), blades per m2, width scale]
    pub patch: f64,
    pub rings: Vec<[f64; 3]>,
    /// a blade's width and height (m), the tint's spread (share), the foot's sky share (occlusion)
    pub blade: [f64; 2],
    pub colour: [u8; 3],
    pub tint: f64,
    pub foot_sky: f64,
    /// kept clear of buildings, barriers, props and trunks (m)
    pub clear: f64,
    /// within this of a lawn's edge (m) blades are longer by this share
    pub edge: f64,
    pub edge_gain: f64,
    /// trampling: blades within this radius of the player (m) lean away by this share of their
    /// height; a patch is drawn again when the player has moved this far (m)
    pub trample: f64,
    pub push: f64,
    pub trample_step: f64,
}

/// the indices of the grass surfaces (kinds drawn with the grass material, defs/render/surfaces.toml)
fn lawns(map: &Map) -> Vec<usize> {
    let kinds = map::defs::raw("render/surfaces").ok();
    let is_grass = |k: &str| kinds.as_ref().and_then(|v| v.get("kind")).and_then(|t| t.get(k)).and_then(|r| r.get("material")).and_then(|m| m.as_str()) == Some("grass");
    map.surfaces.iter().enumerate().filter(|(_, s)| is_grass(&s.kind)).map(|(i, _)| i).collect()
}

type Box2 = [f64; 4];

fn bounds<'a>(pts: impl Iterator<Item = &'a [f64; 2]>) -> Box2 {
    pts.fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |b, p| [b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])])
}

fn meets(a: Box2, b: Box2) -> bool {
    a[0] <= b[2] && b[0] <= a[2] && a[1] <= b[3] && b[1] <= a[3]
}

/// what blades keep clear of near a patch: footprints, barrier segments, points with their radius
struct Near<'a> {
    footprints: Vec<&'a Vec<Vec<[f64; 2]>>>,
    lines: Vec<([f64; 2], [f64; 2])>,
    points: Vec<([f64; 2], f64)>,
}

impl Near<'_> {
    fn clear(&self, p: [f64; 2], c: f64) -> bool {
        !self.footprints.iter().any(|r| inside(r, p)) && !self.lines.iter().any(|(a, b)| seg_dist(p, *a, *b) < c) && !self.points.iter().any(|(q, r)| (q[0] - p[0]).hypot(q[1] - p[1]) < c + r)
    }
}

fn near(map: &Map, b: Box2) -> Near<'_> {
    Near {
        footprints: map.buildings.iter().filter(|x| meets(bounds(x.rings.iter().flatten()), b)).map(|x| &x.rings).collect(),
        lines: map.barriers.iter().flat_map(|x| x.line.windows(2).map(|w| (w[0], w[1]))).filter(|(a, c)| meets(bounds([a, c].into_iter()), b)).collect(),
        // props, trunks, and the open ends of underpasses (their portals, a tunnel's width across)
        points: map
            .props
            .iter()
            .map(|q| (q.p, 0.0))
            .chain(map.trees.iter().map(|t| (t.p, t.trunk / 2.0)))
            .chain(map.tunnels.iter().flat_map(|t| t.portal.iter().zip([t.line.first(), t.line.last()]).filter(|(open, _)| **open).filter_map(|(_, p)| p.map(|p| (*p, t.width / 2.0)))))
            .filter(|(q, _)| meets([q[0], q[1], q[0], q[1]], b))
            .collect(),
    }
}

/// the blades of one patch (its south-west corner and side), at a density and width scale, leaning
/// away from the player where it stands within the trampling radius
#[allow(clippy::too_many_arguments)]
pub fn patch(map: &Map, lawns: &[usize], d: &GrassDef, at: [f64; 2], density: f64, wide: f64, player: Option<[f64; 2]>, hole: Option<([f64; 2], f64)>) -> (render_kit::Mesh, Vec<f32>) {
    let mut m = render_kit::Mesh::default();
    let mut sky = vec![];
    let area: Box2 = [at[0], at[1], at[0] + d.patch, at[1] + d.patch];
    let here: Vec<&Vec<Vec<[f64; 2]>>> = lawns.iter().map(|i| &map.surfaces[*i].rings).filter(|r| meets(bounds(r.iter().flatten()), area)).collect();
    if here.is_empty() {
        return (m, sky);
    }
    let grown = [area[0] - d.clear, area[1] - d.clear, area[2] + d.clear, area[3] + d.clear];
    let keep_off = near(map, grown);
    let step = density.max(f64::EPSILON).sqrt().recip();
    let n = (d.patch / step).ceil() as i64;
    let ground = |p: [f64; 2]| map.terrain.as_ref().map_or(0.0, |t| t.at(p));
    for j in 0..n {
        for i in 0..n {
            let base = [at[0] + i as f64 * step, at[1] + j as f64 * step];
            // a blade's draws come from its slot on the map, the same every time it is drawn
            let slot = ((base[0] / step).floor() as i64, (base[1] / step).floor() as i64);
            let mut r = sim::replay::rng::Rng::new((slot.0 as u64).rotate_left(u32::BITS) ^ slot.1 as u64);
            let p = [base[0] + r.f() * step, base[1] + r.f() * step];
            let (tall, turn, tone) = (r.f(), r.f(), r.f());
            let Some(lawn) = here.iter().find(|x| inside(x, p)) else { continue };
            if !keep_off.clear(p, d.clear) || hole.is_some_and(|(q, r)| (q[0] - p[0]).hypot(q[1] - p[1]) < r) {
                continue;
            }
            let edge = lawn.iter().flat_map(|x| x.windows(2)).map(|w| seg_dist(p, w[0], w[1])).fold(f64::MAX, f64::min);
            let h = d.blade[1] * (1.0 + if edge < d.edge { d.edge_gain * (1.0 - edge / d.edge) } else { 0.0 }) * (1.0 + d.tint * (tall - 0.5));
            let z = ground(p);
            // the slope: the ground's rise across a blade's width either way
            let e = d.blade[0].max(step / 2.0);
            let (gx, gy) = ((ground([p[0] + e, p[1]]) - ground([p[0] - e, p[1]])) / (2.0 * e), (ground([p[0], p[1] + e]) - ground([p[0], p[1] - e])) / (2.0 * e));
            let l = (gx * gx + gy * gy + 1.0).sqrt();
            let up = [-gx / l, -gy / l, 1.0 / l];
            let a = turn * std::f64::consts::TAU;
            let w = d.blade[0] * wide / 2.0;
            let side = [a.cos() * w, a.sin() * w];
            // trampled: the tip pushed away from the player
            let lean = player.map_or([0.0, 0.0], |q| {
                let (dx, dy) = (p[0] - q[0], p[1] - q[1]);
                let r = dx.hypot(dy);
                if r < d.trample && r > 0.0 {
                    let k = d.push * h * (1.0 - r / d.trample) / r;
                    [dx * k, dy * k]
                } else {
                    [0.0, 0.0]
                }
            });
            let f1 = [p[0] - side[0], p[1] - side[1], z];
            let f2 = [p[0] + side[0], p[1] + side[1], z];
            let tip = [p[0] + up[0] * h + lean[0], p[1] + up[1] * h + lean[1], z + up[2] * h];
            let k = 1.0 + d.tint * (tone - 0.5);
            let colour = d.colour.map(|c| (c as f64 * k).clamp(0.0, u8::MAX as f64) as u8);
            let before = m.positions.len();
            m.push_n(f1, f2, tip, Some([up; 3]), colour);
            if m.positions.len() > before {
                sky.extend([d.foot_sky as f32, d.foot_sky as f32, 1.0]);
            }
        }
    }
    (m, sky)
}

/// the patches shown: by patch cell, the ring they were drawn for, whether trampled, their entity
#[derive(Resource, Default)]
pub struct Sward {
    pub shown: BTreeMap<(i64, i64), (usize, Option<[i64; 2]>, Entity)>,
}

#[allow(clippy::too_many_arguments)]
pub fn grow(mut commands: Commands, view: Res<View>, defs: Res<Defs>, map: Res<TheMap>, table: Res<Table>, play: Option<Res<crate::play::Play>>, mut meshes: ResMut<Assets<Mesh>>, mut sward: Local<Sward>, mut found: Local<Option<Vec<usize>>>) {
    let d = &defs.flora.grass;
    let map = &map.0;
    // the lawns, found once
    let lawns_all = found.get_or_insert_with(|| lawns(map)).clone();
    if lawns_all.is_empty() {
        return;
    }
    let Some(material) = table.handles.get(defs.materials.row(&d.material).map(|(r, _)| r).unwrap_or_default()).cloned() else { return };
    let cam = [view.cam.x, view.cam.y];
    let player = play.as_ref().and_then(|p| p.player_at());
    // the hole over a body below the ground (play/below.rs) grows no grass
    let hole = play.as_ref().and_then(|p| crate::play::below::below(p, &defs.below)).filter(|b| b.2).map(|b| (b.0, defs.below.hole));
    let outer = d.rings.last().map_or(0.0, |r| r[0]);
    let n = (outer / d.patch).ceil() as i64;
    let (ci, cj) = ((cam[0] / d.patch).floor() as i64, (cam[1] / d.patch).floor() as i64);
    let mut keep = vec![];
    for j in cj - n..=cj + n {
        for i in ci - n..=ci + n {
            let at = [i as f64 * d.patch, j as f64 * d.patch];
            let mid = [at[0] + d.patch / 2.0, at[1] + d.patch / 2.0];
            let r = (mid[0] - cam[0]).hypot(mid[1] - cam[1]);
            let Some(ring) = d.rings.iter().position(|x| r <= x[0]) else { continue };
            // trampled: the player within the patch or its trampling reach, at its step
            let near = player.filter(|q| (q[0] - mid[0]).abs() <= d.patch / 2.0 + d.trample && (q[1] - mid[1]).abs() <= d.patch / 2.0 + d.trample);
            let dug = hole.filter(|(q, r)| (q[0] - mid[0]).abs() <= d.patch / 2.0 + r && (q[1] - mid[1]).abs() <= d.patch / 2.0 + r);
            let tramp = near.or(dug.map(|h| h.0)).map(|q| [(q[0] / d.trample_step).round() as i64, (q[1] / d.trample_step).round() as i64]);
            keep.push((i, j));
            if let Some((was, t, _)) = sward.shown.get(&(i, j)) {
                if *was == ring && *t == tramp {
                    continue;
                }
            }
            if let Some((_, _, e)) = sward.shown.remove(&(i, j)) {
                commands.entity(e).despawn();
            }
            let [_, density, wide] = d.rings[ring];
            let (m, sky) = patch(map, &lawns_all, d, at, density, wide, near, dug);
            let e = if m.positions.is_empty() {
                commands.spawn_empty().id()
            } else {
                commands.spawn((Mesh3d(meshes.add(crate::stream::mesh(&m, &sky))), MeshMaterial3d(material.clone()), Transform::default())).id()
            };
            sward.shown.insert((i, j), (ring, tramp, e));
        }
    }
    let gone: Vec<(i64, i64)> = sward.shown.keys().filter(|k| !keep.contains(k)).copied().collect();
    for k in gone {
        if let Some((_, _, e)) = sward.shown.remove(&k) {
            commands.entity(e).despawn();
        }
    }
}
