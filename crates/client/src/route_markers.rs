
use bevy::prelude::*;
use sim::map::{roof_height, MapData, OpeningKind, Vec2 as MapVec2};

use crate::geom::to_bevy;

const GATE: Color = Color::srgb(0.30, 0.95, 0.40);
const HOLE: Color = Color::srgb(1.0, 0.25, 0.45);
const PIPE: Color = Color::srgb(1.0, 0.92, 0.15);
const JUMP: Color = Color::srgb(0.70, 0.40, 1.0);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MarkerCounts {
    pub gates: usize,
    pub holes: usize,
    pub pipes: usize,
    pub jumps: usize,
}

fn point_along(f: &sim::map::Fence, s: f32) -> Option<MapVec2> {
    let mut left = s;
    for w in f.points.windows(2) {
        let l = (w[1].x - w[0].x).hypot(w[1].y - w[0].y);
        if l > 1e-6 && left <= l + 1e-6 {
            let t = (left / l).clamp(0.0, 1.0);
            return Some(MapVec2::new(w[0].x + (w[1].x - w[0].x) * t, w[0].y + (w[1].y - w[0].y) * t));
        }
        left -= l;
    }
    None
}

type Block = (Vec3, Vec3, f32);

fn blocks(map: &MapData) -> [Vec<Block>; 4] {
    let mut out: [Vec<Block>; 4] = Default::default();
    for o in &map.openings {
        let Some(p) = point_along(&map.fences[o.fence as usize], (o.s0 + o.s1) / 2.0) else { continue };
        let base = map.ground_height(p);
        match o.kind {
            OpeningKind::Gap | OpeningKind::Gate => out[0].push((to_bevy(p, base + 1.1), Vec3::new(1.4, 2.2, 1.4), 0.0)),
            OpeningKind::Hole => out[1].push((to_bevy(p, base + 0.45), Vec3::splat(0.9), 0.0)),
        }
    }
    for d in &map.drainpipes {
        let base = map.buildings.get(d.building as usize).map_or_else(|| map.ground_height(d.pos), |b| b.base_m);
        out[2].push((to_bevy(d.pos, base + d.top_m / 2.0), Vec3::new(0.5, d.top_m, 0.5), 0.0));
    }
    for l in &map.roof_links {
        let z = roof_height(&map.buildings[l.a as usize], l.from);
        let (a, b) = (to_bevy(l.from, z), to_bevy(l.to, z));
        let d = b - a;
        let yaw = (-d.z).atan2(d.x);
        out[3].push(((a + b) / 2.0, Vec3::new(d.length().max(0.3), 0.25, 0.7), yaw));
    }
    out
}

pub fn spawn(commands: &mut Commands, meshes: &mut Assets<Mesh>, mats: &mut Assets<StandardMaterial>, map: &MapData) -> MarkerCounts {
    let cube = meshes.add(Cuboid::new(1.0, 1.0, 1.0));
    let kinds = blocks(map);
    for (blocks, colour) in kinds.iter().zip([GATE, HOLE, PIPE, JUMP]) {
        let mat = mats.add(StandardMaterial { base_color: colour, unlit: true, ..default() });
        for &(at, size, yaw) in blocks {
            commands.spawn((
                Mesh3d(cube.clone()),
                MeshMaterial3d(mat.clone()),
                Transform::from_translation(at).with_rotation(Quat::from_rotation_y(yaw)).with_scale(size),
            ));
        }
    }
    MarkerCounts { gates: kinds[0].len(), holes: kinds[1].len(), pipes: kinds[2].len(), jumps: kinds[3].len() }
}
