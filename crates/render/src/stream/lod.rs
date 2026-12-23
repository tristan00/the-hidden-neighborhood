use render_kit::Mesh;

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
        let n2 = n[0] * n[0] + n[1] * n[1] + n[2] * n[2];
        if n2 <= 1e-12 {
            continue;
        }
        let orig = m.normals[v[0]];
        if n[0] * orig[0] + n[1] * orig[1] + n[2] * orig[2] <= 0.0 {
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
