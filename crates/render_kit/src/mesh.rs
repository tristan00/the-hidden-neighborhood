//! A triangle list: every triangle its own three vertices with its face normal (flat shading),
//! texture coordinates projected on the plane the face most nearly lies in, and a colour.

use crate::{Rgb, P3};

#[derive(Clone, Debug, Default)]
pub struct Mesh {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    /// metres along the two axes the face is most nearly flat in (a box mapping)
    pub uvs: Vec<[f32; 2]>,
    pub colours: Vec<Rgb>,
    /// per vertex: the paint's wear and the height of its wall's foot ([`crate::Paint`])
    pub wear: Vec<[f32; 2]>,
}

fn sub(a: P3, b: P3) -> P3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub(crate) fn cross(a: P3, b: P3) -> P3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

impl Mesh {
    /// a triangle with its face normal (counter-clockwise seen from the side it faces); a
    /// triangle with no area is left out
    pub fn push(&mut self, a: P3, b: P3, c: P3, col: Rgb) {
        self.push_n(a, b, c, None, col);
    }

    /// a triangle with a normal of its own at each corner (a smooth surface), else its face's
    pub fn push_n(&mut self, a: P3, b: P3, c: P3, normals: Option<[P3; 3]>, col: Rgb) {
        self.push_nc(a, b, c, normals, [col; 3]);
    }

    /// a triangle with optional per-corner normals and per-corner colours
    pub fn push_nc(&mut self, a: P3, b: P3, c: P3, normals: Option<[P3; 3]>, cols: [Rgb; 3]) {
        self.push_nc_uv(a, b, c, normals, cols, None);
    }

    /// a triangle with optional per-corner normals, per-corner colours, and explicit per-corner UVs
    /// (preserving rest-space texture mapping on skinned/animated meshes instead of world projection)
    pub fn push_nc_uv(&mut self, a: P3, b: P3, c: P3, normals: Option<[P3; 3]>, cols: [Rgb; 3], uvs: Option<[[f32; 2]; 3]>) {
        let n = cross(sub(b, a), sub(c, a));
        let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        if !(l > 0.0) {
            return;
        }
        let n = [n[0] / l, n[1] / l, n[2] / l];
        // level faces project on (x, y); vertical/steep faces project along their true horizontal
        // tangent (-ny, nx) and z so diagonal walls keep 1:1 masonry/siding scale without stretching
        let (ax, ay, az) = (n[0].abs(), n[1].abs(), n[2].abs());
        let hl = n[0].hypot(n[1]);
        let (tx, ty) = if hl > f64::EPSILON { (-n[1] / hl, n[0] / hl) } else { (1.0, 0.0) };
        let proj_uv = |p: P3| -> [f32; 2] {
            if az >= ax && az >= ay {
                [p[0] as f32, p[1] as f32]
            } else {
                [(p[0] * tx + p[1] * ty) as f32, p[2] as f32]
            }
        };
        let f = |n: P3| [n[0] as f32, n[1] as f32, n[2] as f32];
        let ns = normals.map(|v| v.map(f)).unwrap_or([f(n); 3]);
        let uv_tri = uvs.unwrap_or_else(|| [proj_uv(a), proj_uv(b), proj_uv(c)]);
        for (((p, nv), uv), col) in [a, b, c].into_iter().zip(ns).zip(uv_tri).zip(cols) {
            self.positions.push([p[0] as f32, p[1] as f32, p[2] as f32]);
            self.normals.push(nv);
            self.uvs.push(uv);
            self.colours.push(col);
            self.wear.push([0.0, 0.0]);
        }
    }

    pub fn append(&mut self, o: &mut Mesh) {
        self.positions.append(&mut o.positions);
        self.normals.append(&mut o.normals);
        self.uvs.append(&mut o.uvs);
        self.colours.append(&mut o.colours);
        self.wear.append(&mut o.wear);
    }

    pub fn triangles(&self) -> usize {
        self.positions.len() / 3
    }

    pub fn is_empty(&self) -> bool {
        self.positions.is_empty()
    }

    /// the lowest and highest corner of the box holding every vertex
    pub fn bounds(&self) -> Option<([f32; 3], [f32; 3])> {
        let first = *self.positions.first()?;
        Some(self.positions.iter().fold((first, first), |(lo, hi), p| ([lo[0].min(p[0]), lo[1].min(p[1]), lo[2].min(p[2])], [hi[0].max(p[0]), hi[1].max(p[1]), hi[2].max(p[2])])))
    }
}
