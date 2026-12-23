use super::{Index, PatchLawn};
use bevy::math::DVec3;
use map::schema::Map;
use render_kit::Mesh;
use sim::replay::rng::Rng;
use std::f64::consts::TAU;

type Point = [f64; 2];

struct Root {
    base: Point,
    angle: f64,
    length: f64,
    width: f64,
    bend: f64,
    phase: f64,
    fork: bool,
}

impl Root {
    fn center(&self, t: f64) -> Point {
        let (s, c) = self.angle.sin_cos();
        let along = self.length * t;
        let curve = along * (self.bend * t + 0.065 * (t * 7.0 + self.phase).sin());
        [self.base[0] + along * c - curve * s, self.base[1] + along * s + curve * c]
    }

    fn draw(&self, mesh: &mut Mesh, ground: &impl Fn(Point) -> Option<f64>) -> f64 {
        let steps = if self.fork { 9 } else { 16 };
        let mut sections = Vec::with_capacity(steps + 1);
        for i in 0..=steps {
            let t = i as f64 / steps as f64;
            let p = self.center(t);
            let q = self.center(t + 0.001);
            let angle = (q[1] - p[1]).atan2(q[0] - p[0]);
            let (s, c) = angle.sin_cos();
            let knot = (t * 21.0 + self.phase).sin();
            let w = self.width * (1.0 - t).powf(0.77) * (1.0 + 0.115 * knot) + 0.002;
            let height = w * if self.fork { 0.49 } else { 0.54 + 1.65 * (-8.5 * t).exp() };
            let mut row = Vec::with_capacity(9);
            for j in 0..=8 {
                let phi = (j as f64 - 4.0) * 0.44;
                let (side, up) = phi.sin_cos();
                let xy = [p[0] - w * side * s, p[1] + w * side * c];
                let Some(z) = ground(xy) else { break };
                let ridge = 0.95 + 0.055 * (phi * 9.0 + self.phase + t * 4.0).cos();
                let lift = height * up * ridge - 0.004 - t * w * 0.39;
                let shade = (0.33 + 0.67 * up.max(0.0)) * (0.93 + 0.07 * knot) * (1.0 - 0.33 * t);
                let hue = [67.0, 60.0, 54.0].map(|v| (v * shade) as u8);
                let uv = [(phi * self.width * 2.65 + self.phase) as f32, (t * self.length * 1.47) as f32];
                row.push(([xy[0], xy[1], z + lift], hue, uv));
            }
            if row.len() != 9 {
                break;
            }
            sections.push(row);
        }
        if sections.len() < 3 {
            return 0.0;
        }
        for point in sections.last_mut().unwrap() {
            point.0[2] = ground([point.0[0], point.0[1]]).unwrap() - 0.009;
        }
        let position = |i: usize, j: usize| DVec3::from_array(sections[i][j].0);
        let vertex = |i: usize, j: usize| {
            let forward = position((i + 1).min(sections.len() - 1), j) - position(i.saturating_sub(1), j);
            let across = position(i, (j + 1).min(8)) - position(i, j.saturating_sub(1));
            let n = forward.cross(across).normalize_or(DVec3::Z);
            let (p, colour, uv) = sections[i][j];
            (p, colour, uv, n.to_array())
        };
        for i in 1..sections.len() {
            for j in 0..8 {
                let (a, b, c, d) = (vertex(i - 1, j), vertex(i, j), vertex(i, j + 1), vertex(i - 1, j + 1));
                for [x, y, z] in [[a, b, c], [a, c, d]] {
                    mesh.push_nc_uv(x.0, y.0, z.0, Some([x.3, y.3, z.3]), [x.1, y.1, z.1], Some([x.2, y.2, z.2]));
                }
            }
        }
        (sections.len() - 2) as f64 / steps as f64
    }
}

pub(super) fn patch(map: &Map, index: &Index, at: Point, size: f64, hole: Option<(Point, f64)>) -> Mesh {
    let mut mesh = Mesh::default();
    let key = at.map(|v| ((v + size * 0.5) * index.inv_cell).floor() as i64);
    let Some(trees) = index.crowns.get(&(key[0], key[1])) else { return mesh };
    for &i in trees {
        let tree = &map.trees[i];
        let [x, y] = tree.p;
        if tree.trunk < 0.13 || tree.height < 2.5 || x < at[0] || x >= at[0] + size || y < at[1] || y >= at[1] + size {
            continue;
        }
        let radius = tree.trunk.min(0.98) * 0.5;
        let reach = radius * 7.0;
        let area = [x - reach, y - reach, x + reach, y + reach];
        let mut near = index.near(map, area, area);
        near.points.retain(|&(p, _)| p != tree.p);
        let masks: Vec<_> = index.lawns_near(area).iter().filter_map(|&li| {
            let surface = &map.surfaces[index.lawns[li].1];
            if matches!(surface.kind.as_str(), "pitch" | "turf" | "wetland") {
                return None;
            }
            let mask = PatchLawn::from_rings(&surface.rings, area)?;
            Some((mask, render_ground::surface_cap_z(&surface.kind, surface.lift)))
        }).collect();
        let ground = |p: Point| {
            if !near.clear(p, 0.032) || hole.is_some_and(|(q, r)| (q[0] - p[0]).hypot(q[1] - p[1]) < r + 0.045) {
                return None;
            }
            let lift = masks.iter().filter(|(m, _)| m.contains(p)).map(|(_, z)| *z).reduce(f64::max)?;
            let terrain = if let Some(g) = &index.banks {
                if g.retaining_segment(p).is_some() { return None; }
                g.at(p)
            } else {
                map.terrain.as_ref().map_or(0.0, |t| t.at(p))
            };
            Some(terrain + lift)
        };
        if ground(tree.p).is_none() {
            continue;
        }
        let mut rng = Rng::new(x.to_bits().rotate_left(23) ^ y.to_bits());
        let count = 5 + rng.below(4);
        let start = rng.f() * TAU;
        for j in 0..count {
            let angle = start + (j as f64 + rng.range(-0.24, 0.24)) * TAU / count as f64;
            let (s, c) = angle.sin_cos();
            let root = Root {
                base: [x + radius * c * 0.65, y + radius * s * 0.65],
                angle,
                length: radius * rng.range(2.2, 4.82),
                width: radius * rng.range(0.31, 0.53),
                bend: rng.range(-0.23, 0.23),
                phase: rng.f() * TAU,
                fork: false,
            };
            let visible = root.draw(&mut mesh, &ground);
            if rng.chance(0.75) {
                let fork = rng.range(0.27, 0.48);
                let branch = Root {
                    base: root.center(fork),
                    angle: angle + rng.range(0.38, 0.91) * if rng.chance(0.5) { 1.0 } else { -1.0 },
                    length: root.length * rng.range(0.30, 0.59),
                    width: root.width * 0.42,
                    bend: rng.range(-0.31, 0.31),
                    phase: rng.f() * TAU,
                    fork: true,
                };
                if fork < visible {
                    branch.draw(&mut mesh, &ground);
                }
            }
        }
    }
    mesh
}

type Cell = (i64, i64);
type Triangle = [[f32; 3]; 3];

#[derive(bevy::prelude::Resource, Default)]
pub(crate) struct RootHeights {
    cells: map::gx::GridMap<Cell, Vec<(Cell, Triangle)>>,
    occupied: map::gx::GridMap<Cell, Vec<Cell>>,
}

impl RootHeights {
    pub(super) fn remove(&mut self, owner: Cell) {
        if let Some(keys) = self.occupied.remove(&owner) {
            for key in keys {
                let Some(tris) = self.cells.get_mut(&key) else { continue };
                tris.retain(|(id, _)| *id != owner);
                if tris.is_empty() {
                    self.cells.remove(&key);
                }
            }
        }
    }

    pub(super) fn insert(&mut self, owner: Cell, mesh: &Mesh) {
        self.remove(owner);
        let mut keys = Vec::new();
        for t in mesh.positions.chunks_exact(3) {
            let bounds = |axis: usize| {
                let values = [t[0][axis], t[1][axis], t[2][axis]].map(|x| (x * 8.0).floor() as i64);
                *values.iter().min().unwrap()..=*values.iter().max().unwrap()
            };
            for y in bounds(1) {
                for x in bounds(0) {
                    let bin = self.cells.entry((x, y)).or_default();
                    if bin.last().is_none_or(|(id, _)| *id != owner) {
                        keys.push((x, y));
                    }
                    bin.push((owner, [t[0], t[1], t[2]]));
                }
            }
        }
        if !keys.is_empty() {
            self.occupied.insert(owner, keys);
        }
    }

    pub(crate) fn at(&self, p: Point, floor: f64) -> f64 {
        let [x, y] = p.map(|v| (v * 8.0).floor() as i64);
        let Some(tris) = self.cells.get(&(x, y)) else { return floor };
        let mut height = floor;
        for (_, [a, b, c]) in tris {
            let a = DVec3::from_array(a.map(f64::from));
            let u = DVec3::from_array(b.map(f64::from)) - a;
            let v = DVec3::from_array(c.map(f64::from)) - a;
            let d = u.x * v.y - u.y * v.x;
            if d <= 1e-12 {
                continue;
            }
            let i = ((p[0] - a.x) * v.y - (p[1] - a.y) * v.x) / d;
            let j = ((p[1] - a.y) * u.x - (p[0] - a.x) * u.y) / d;
            if i >= 0.0 && j >= 0.0 && i + j <= 1.0 {
                height = height.max(a.z + i * u.z + j * v.z);
            }
        }
        height
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::schema::{Surface, Terrain, Tree};

    #[test]
    fn roots_follow_grade_and_stop_at_paths_and_burrows() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let mut map = Map::default();
        map.trees.push(Tree {
            p: [3.92, 2.0], trunk: 0.48, height: 14.0, crown: 10.0, crown_base: 4.0,
            leaf: "broadleaved".into(), species: String::new(), genus: String::new(),
            leaf_cycle: String::new(), form: String::new(), form_from: String::new(),
            profile: vec![], source: String::new(), inferred: false, filled_by: String::new(),
        });
        map.terrain = Some(Terrain { cell: 10.0, x0: 0.0, y0: 0.0, nx: 2, ny: 2, datum: 0.0, filled: vec![], z: vec![0.0, 2.0, 0.0, 2.0] });
        for (kind, x) in [("forest_floor", 0.0), ("walk", 4.46)] {
            map.surfaces.push(Surface {
                kind: kind.into(),
                rings: vec![vec![[x, 0.0], [8.0, 0.0], [8.0, 4.0], [x, 4.0], [x, 0.0]]],
                ..Default::default()
            });
        }
        let index = Index::new(&map, 16.0, &[]);
        let mesh = patch(&map, &index, [0.0; 2], 4.0, None);
        let cap = render_ground::surface_cap_z("forest_floor", 0.0) as f32;
        assert!(mesh.triangles() > 100);
        let mut roots = RootHeights::default();
        let mut sample = Mesh::default();
        sample.push([0.0, 0.0, 0.02], [1.0, 0.0, 0.12], [0.0, 1.0, 0.06], [40; 3]);
        roots.insert((0, 0), &sample);
        assert!((roots.at([0.5, 0.25], 0.0) - 0.08).abs() < 1e-6);
        assert_eq!(roots.at([0.9, 0.9], 0.0), 0.0);
        roots.insert((1, 1), &sample);
        roots.remove((0, 0));
        assert!(roots.at([0.5, 0.25], 0.0) > 0.07);
        roots.remove((1, 1));
        assert!(roots.cells.is_empty());
        assert!(mesh.positions.iter().any(|p| p[0] > 4.0));
        for &[x, _, z] in &mesh.positions {
            assert!(x < 4.46 && (-0.09..0.41).contains(&(z - x * 0.2 - cap)));
        }
        assert!(patch(&map, &index, [4.0, 0.0], 4.0, None).positions.is_empty());
        assert!(patch(&map, &index, [0.0; 2], 4.0, Some(([3.92, 2.0], 0.2))).positions.is_empty());
    }
}
