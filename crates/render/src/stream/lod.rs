//! Simplified tiers of a chunk: vertex clustering (Rossignac & Borrel 1993). Every vertex moves to
//! the centre of its cell on a grid of `cell` m and a triangle left with no area is dropped. The
//! triangles keep their own vertices, so material and colour seams stay where they are.

use render_kit::Mesh;

/// the chunk's triangles with their vertices merged on a `cell` m grid, and the sky each keeps
pub fn cluster(m: &Mesh, sky: &[f32], cell: f64) -> (Mesh, Vec<f32>) {
    let inv_cell = 1.0 / cell;
    let snap = |p: [f32; 3]| p.map(|v| (((v as f64 * inv_cell).floor() + 0.5) * cell) as f32);
    let cap = m.positions.len() / 2;
    let mut out = Mesh {
        positions: Vec::with_capacity(cap),
        normals: Vec::with_capacity(cap),
        uvs: Vec::with_capacity(cap),
        colours: Vec::with_capacity(cap),
        wear: Vec::with_capacity(cap),
    };
    let mut kept = Vec::with_capacity(cap);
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
