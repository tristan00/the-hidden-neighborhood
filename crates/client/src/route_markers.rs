//! Route markers for the sandbox's overhead view (`--sandbox --overhead`): the ways in and over that mapgen
//! made, drawn as bright unlit blocks that stay readable from far above. They are bigger than the real things
//! (a 12 cm hole is a 0.9 m block) and are not part of the map's meshes or the draw-call budget.
//!
//! Green pillar = open gate, pink block = hole, yellow pillar = drainpipe (up to its eave), violet slab = the
//! jump across a roof gap. Trees are the map's own trees. See `docs/maps/routes.md`.

use bevy::prelude::*;
use sim::map::{roof_height, MapData, OpeningKind, Vec2 as MapVec2};

use crate::geom::to_bevy;

const GATE: Color = Color::srgb(0.30, 0.95, 0.40);
const HOLE: Color = Color::srgb(1.0, 0.25, 0.45);
const PIPE: Color = Color::srgb(1.0, 0.92, 0.15);
const JUMP: Color = Color::srgb(0.70, 0.40, 1.0);

/// How many of each marker a map has, for the log line and tests.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MarkerCounts {
    pub gates: usize,
    pub holes: usize,
    pub pipes: usize,
    pub jumps: usize,
}

/// The point `s` metres along the fence.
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

/// One block: centre, size (x, y, z) and rotation about the vertical.
type Block = (Vec3, Vec3, f32);

/// The blocks of each kind for `map`: gates, holes, pipes, jumps.
fn blocks(map: &MapData) -> [Vec<Block>; 4] {
    let mut out: [Vec<Block>; 4] = Default::default();
    for o in &map.openings {
        let Some(p) = point_along(&map.fences[o.fence as usize], (o.s0 + o.s1) / 2.0) else { continue };
        match o.kind {
            OpeningKind::Gap => out[0].push((to_bevy(p, 1.1), Vec3::new(1.4, 2.2, 1.4), 0.0)),
            OpeningKind::Hole => out[1].push((to_bevy(p, 0.45), Vec3::splat(0.9), 0.0)),
        }
    }
    for d in &map.drainpipes {
        out[2].push((to_bevy(d.pos, d.top_m / 2.0), Vec3::new(0.5, d.top_m, 0.5), 0.0));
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

/// Spawn the markers; returns how many of each.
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_marker_for_every_route_of_a_generated_map() {
        let m = mapgen::load_bundled_sized("london-hackney", 1, 300.0, std::path::Path::new("cache")).unwrap();
        let b = blocks(&m);
        let gaps = m.openings.iter().filter(|o| o.kind == OpeningKind::Gap).count();
        assert!(gaps > 0 && !m.drainpipes.is_empty() && !m.roof_links.is_empty());
        assert_eq!((b[0].len(), b[1].len(), b[2].len(), b[3].len()), (gaps, m.openings.len() - gaps, m.drainpipes.len(), m.roof_links.len()));
        assert!(b.iter().flatten().all(|(at, size, yaw)| at.is_finite() && size.is_finite() && yaw.is_finite()));
    }
}
