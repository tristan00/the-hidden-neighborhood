//! Simplified tiers of a chunk: vertex clustering (Rossignac & Borrel 1993). Every vertex moves to
//! the centre of its cell on a grid of `cell` m and a triangle left with no area is dropped. The
//! triangles keep their own vertices, so material and colour seams stay where they are.

use render_kit::Mesh;

/// the chunk's triangles with their vertices merged on a `cell` m grid, and the sky each keeps
pub fn cluster(m: &Mesh, sky: &[f32], cell: f64) -> (Mesh, Vec<f32>) {
    let snap = |p: [f32; 3]| p.map(|v| (((v as f64 / cell).floor() + 0.5) * cell) as f32);
    let mut out = Mesh::default();
    let mut kept = vec![];
    for t in 0..m.triangles() {
        let v = [3 * t, 3 * t + 1, 3 * t + 2];
        let q = v.map(|i| snap(m.positions[i]));
        if q[0] == q[1] || q[1] == q[2] || q[0] == q[2] {
            continue;
        }
        let (e1, e2) = ([q[1][0] - q[0][0], q[1][1] - q[0][1], q[1][2] - q[0][2]], [q[2][0] - q[0][0], q[2][1] - q[0][1], q[2][2] - q[0][2]]);
        let n = [e1[1] * e2[2] - e1[2] * e2[1], e1[2] * e2[0] - e1[0] * e2[2], e1[0] * e2[1] - e1[1] * e2[0]];
        if n == [0.0; 3] {
            continue;
        }
        for (k, &i) in v.iter().enumerate() {
            out.positions.push(q[k]);
            out.normals.push(m.normals[i]);
            out.uvs.push(m.uvs[i]);
            out.colours.push(m.colours[i]);
            out.wear.push(m.wear[i]);
            kept.push(sky[i]);
        }
    }
    (out, kept)
}

#[cfg(test)]
mod tests {
    use super::*;
    use render_kit::{Builder, Paint};

    #[test]
    fn small_parts_vanish_and_large_ones_stay() {
        let mut b = Builder::new(None);
        let p = Paint::new("wall", [10, 20, 30]);
        // a 10 m wall and a 5 cm post
        b.quad([0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [10.0, 0.0, 6.0], [0.0, 0.0, 6.0], &p);
        b.boxy([20.2, 20.2], [1.0, 0.0], 0.05, 0.05, 0.0, 1.0, &p);
        let m = b.finish().remove(0).mesh;
        let sky = vec![0.5; m.positions.len()];
        let (c, s) = cluster(&m, &sky, 0.4);
        assert_eq!(c.triangles(), 2, "the wall's two triangles stay, the post's go");
        assert_eq!(s.len(), c.positions.len());
        assert!(c.colours.iter().all(|&x| x == [10, 20, 30]));
    }
}
