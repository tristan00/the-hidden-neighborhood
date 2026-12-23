use map::ground::Ground;
use render_kit::{plane::dir, Mesh, Pt};

#[derive(Clone, Copy)]
struct Vertex {
    pos: [f32; 3],
    uv: [f32; 2],
    colour: [u8; 3],
    wear: [f32; 2],
}

impl Vertex {
    fn read(mesh: &Mesh, i: usize) -> Self {
        Self { pos: mesh.positions[i], uv: mesh.uvs[i], colour: mesh.colours[i], wear: mesh.wear[i] }
    }

    fn point(self) -> Pt {
        [self.pos[0] as f64, self.pos[1] as f64]
    }

    fn interpolate(self, other: Self, t: f64) -> Self {
        let lerp = |a: f32, b: f32| a + (b - a) * t as f32;
        Self {
            pos: std::array::from_fn(|i| lerp(self.pos[i], other.pos[i])),
            uv: std::array::from_fn(|i| lerp(self.uv[i], other.uv[i])),
            colour: std::array::from_fn(|i| lerp(self.colour[i] as f32, other.colour[i] as f32).round() as u8),
            wear: std::array::from_fn(|i| lerp(self.wear[i], other.wear[i])),
        }
    }

    fn bank(mut self, ground: &Ground, normal: Pt, along: f64, length: f64) -> Self {
        let p = self.point();
        let blend = (along.min(length - along) / ground.terrain.cell.min(1.0)).clamp(0.0, 1.0);
        self.pos[2] += ((ground.bank_height(p, normal) - ground.terrain.at(p)) * blend) as f32;
        self
    }
}

fn write_triangle(mesh: &mut Mesh, first: &mut Option<usize>, triangle: [Vertex; 3]) {
    let [a, b, c] = triangle.map(|v| v.pos);
    let [u, v] = [b, c].map(|q| [q[0] - a[0], q[1] - a[1], q[2] - a[2]]);
    let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
    let length = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    if length < 1e-9 {
        return;
    }
    let normal = n.map(|v| v / length);
    if let Some(i) = first.take() {
        for (k, q) in triangle.iter().enumerate() {
            mesh.positions[i + k] = q.pos;
            mesh.normals[i + k] = normal;
            mesh.uvs[i + k] = q.uv;
            mesh.colours[i + k] = q.colour;
            mesh.wear[i + k] = q.wear;
        }
    } else {
        for q in triangle {
            mesh.positions.push(q.pos);
            mesh.normals.push(normal);
            mesh.uvs.push(q.uv);
            mesh.colours.push(q.colour);
            mesh.wear.push(q.wear);
        }
    }
}

pub fn split(mesh: &mut Mesh, ground: &Ground) {
    for i in (0..mesh.positions.len()).step_by(3) {
        let p = &mesh.positions[i..i + 3];
        let centre = [0, 1].map(|k| (p[0][k] + p[1][k] + p[2][k]) as f64 / 3.0);
        let Some([a, e]) = ground.retaining_segment(centre) else { continue };
        let Some((u, len)) = dir(a, e) else { continue };
        let tri = [0, 1, 2].map(|k| Vertex::read(mesh, i + k));
        let dist = tri.map(|q| {
            let p = q.point();
            let d = (p[1] - a[1]) * u[0] - (p[0] - a[0]) * u[1];
            if d.abs() < 1e-5 { 0.0 } else { d }
        });
        let corrected = tri.map(|mut q| {
            let p = q.point();
            q.pos[2] += (ground.at(p) - ground.terrain.at(p)) as f32;
            q
        });
        let mut slot = Some(i);
        if dist.iter().all(|v| *v > 0.0) || dist.iter().all(|v| *v < 0.0) {
            write_triangle(mesh, &mut slot, corrected);
            continue;
        }
        for side in [-1.0, 1.0] {
            let project = |q: Vertex| {
                let p = q.point();
                let along = (p[0] - a[0]) * u[0] + (p[1] - a[1]) * u[1];
                q.bank(ground, [-side * u[1], side * u[0]], along, len)
            };
            let mut polygon = [tri[0]; 4];
            let mut count = 0;
            for j in 0..3 {
                let k = (j + 1) % 3;
                if side * dist[j] >= 0.0 {
                    polygon[count] = if dist[j] == 0.0 { project(tri[j]) } else { corrected[j] };
                    count += 1;
                }
                if dist[j] * dist[k] < 0.0 {
                    polygon[count] = project(tri[j].interpolate(tri[k], dist[j] / (dist[j] - dist[k])));
                    count += 1;
                }
            }
            for j in 2..count {
                write_triangle(mesh, &mut slot, [polygon[0], polygon[j - 1], polygon[j]]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::schema::{Barrier, Map, Terrain};

    #[test]
    fn a_bank_ends_at_the_wall_on_each_side_without_a_ramp() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let mut z = vec![0.; 36];
        z[18..].fill(3.);
        let map = Map {
            terrain: Some(Terrain { cell: 1., x0: -2.5, y0: -2.5, nx: 6, ny: 6, datum: 0., z, filled: vec![] }),
            barriers: vec![Barrier { kind: "retaining_wall".into(), line: vec![[-2., 0.], [2., 0.]], ..Default::default() }],
            ..Default::default()
        };
        let ground = Ground::new(&map).unwrap();
        let mut mesh = Mesh::default();
        mesh.push([-0.5, -0.5, 0.02], [0.5, -0.5, 0.02], [0.5, 0.5, 3.02], [80, 77, 65]);
        split(&mut mesh, &ground);
        assert_eq!(mesh.triangles(), 3);
        let mut area = 0.;
        for t in mesh.positions.chunks_exact(3) {
            let height = if t.iter().any(|p| p[1] < 0.) { 0.02 } else { 3.02 };
            assert!(t.iter().all(|p| (p[2] - height).abs() < 1e-5));
            area += ((t[1][0] - t[0][0]) * (t[2][1] - t[0][1]) - (t[2][0] - t[0][0]) * (t[1][1] - t[0][1])) * 0.5;
        }
        assert!((area - 0.5).abs() < 1e-6);
        assert!(mesh.normals.iter().all(|n| n[2] > 0.99));
        assert_eq!(mesh.uvs.len(), mesh.positions.len());
        assert_eq!(mesh.wear.len(), mesh.positions.len());
        let mut overlay = Mesh::default();
        let raised = |x, y| [x, y, ground.terrain.at([x, y]) + 0.09];
        overlay.push(raised(-0.25, -0.35), raised(0.32, -0.15), raised(0.18, -0.03), [78, 78, 78]);
        split(&mut overlay, &ground);
        assert_eq!(overlay.triangles(), 1);
        assert!(overlay.positions.iter().all(|p| (p[2] - 0.09).abs() < 1e-5));
    }
}
