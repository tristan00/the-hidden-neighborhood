//! Sky occlusion baked per vertex at load: how much of the sky a vertex sees past the solid pieces
//! around it (walls and ground in courts and narrow streets, under eaves), from rays cast against a
//! raster of the solids' heights. It darkens only the light from the sky (the shader multiplies the
//! ambient term by it), the same for every view.

use rayon::prelude::*;
use render_kit::Mesh;
use serde::Deserialize;
use std::collections::HashMap;
use std::f64::consts::TAU;

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct OcclusionDef {
    pub ssao_thickness: f64,
    pub cell: f64,
    pub reach: f64,
    pub rings: usize,
    pub bearings: usize,
}

/// the highest solid surface over each cell (map coordinates)
pub struct Raster {
    x0: f64,
    y0: f64,
    cell: f64,
    nx: usize,
    ny: usize,
    z: Vec<f32>,
    top: f64,
}

impl Raster {
    fn at(&self, x: f64, y: f64) -> f32 {
        let (i, j) = (((x - self.x0) / self.cell).floor(), ((y - self.y0) / self.cell).floor());
        if i < 0.0 || j < 0.0 || i >= self.nx as f64 || j >= self.ny as f64 {
            return f32::MIN;
        }
        self.z[j as usize * self.nx + i as usize]
    }
}

/// the raster of the solid meshes, sampled every half cell over each triangle
pub fn raster(solids: &[&Mesh], cell: f64) -> Option<Raster> {
    let (mut lo, mut hi) = ([f64::MAX; 2], [f64::MIN; 2]);
    let mut top = f64::MIN;
    for m in solids {
        let Some((a, b)) = m.bounds() else { continue };
        lo = [lo[0].min(a[0] as f64), lo[1].min(a[1] as f64)];
        hi = [hi[0].max(b[0] as f64), hi[1].max(b[1] as f64)];
        top = top.max(b[2] as f64);
    }
    if lo[0] > hi[0] {
        return None;
    }
    let (nx, ny) = (((hi[0] - lo[0]) / cell).ceil() as usize + 1, ((hi[1] - lo[1]) / cell).ceil() as usize + 1);
    let mut r = Raster { x0: lo[0], y0: lo[1], cell, nx, ny, z: vec![f32::MIN; nx * ny], top };
    let step = cell * 0.5;
    for m in solids {
        for t in m.positions.chunks(3) {
            let [a, b, c] = [t[0], t[1], t[2]].map(|p| p.map(|v| v as f64));
            let len = |p: [f64; 3], q: [f64; 3]| ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2) + (p[2] - q[2]).powi(2)).sqrt();
            let n = (len(a, b).max(len(a, c)).max(len(b, c)) / step).ceil().max(1.0) as usize;
            for i in 0..=n {
                for j in 0..=n - i {
                    let (s, u) = (i as f64 / n as f64, j as f64 / n as f64);
                    let p: Vec<f64> = (0..3).map(|k| a[k] + s * (b[k] - a[k]) + u * (c[k] - a[k])).collect();
                    let (ci, cj) = (((p[0] - r.x0) / cell) as usize, ((p[1] - r.y0) / cell) as usize);
                    let at = cj.min(ny - 1) * nx + ci.min(nx - 1);
                    r.z[at] = r.z[at].max(p[2] as f32);
                }
            }
        }
    }
    Some(r)
}

/// the share of the sky seen from `p` (facing `n`): cosine-weighted rays over the hemisphere around
/// the normal; a ray below the horizon sees the ground the sky light already leaves out
pub fn sky_seen(r: &Raster, p: [f64; 3], n: [f64; 3], d: &OcclusionDef) -> f64 {
    let t = if n[2].abs() < 1.0 - f64::EPSILON { normalize(cross(n, [0.0, 0.0, 1.0])) } else { [1.0, 0.0, 0.0] };
    let b = cross(n, t);
    let start = [p[0] + n[0] * d.cell, p[1] + n[1] * d.cell, p[2] + n[2] * d.cell];
    let (mut open, mut all) = (0.0, 0.0);
    for ring in 0..d.rings {
        // cosine-weighted rings: equal shares of the projected solid angle
        let sin_off = ((ring as f64 + 0.5) / d.rings as f64).sqrt();
        let cos_off = (1.0 - sin_off * sin_off).sqrt();
        for k in 0..d.bearings {
            let a = TAU * (k as f64 + 0.5) / d.bearings as f64;
            let dir: Vec<f64> = (0..3).map(|i| t[i] * sin_off * a.cos() + b[i] * sin_off * a.sin() + n[i] * cos_off).collect();
            all += 1.0;
            if dir[2] <= 0.0 || !blocked(r, start, &dir, d) {
                open += 1.0;
            }
        }
    }
    if all > 0.0 {
        open / all
    } else {
        1.0
    }
}

fn blocked(r: &Raster, s: [f64; 3], dir: &[f64], d: &OcclusionDef) -> bool {
    let mut t = d.cell;
    while t <= d.reach {
        let q = [s[0] + dir[0] * t, s[1] + dir[1] * t, s[2] + dir[2] * t];
        if q[2] > r.top {
            return false;
        }
        if r.at(q[0], q[1]) as f64 > q[2] {
            return true;
        }
        t += d.cell;
    }
    false
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn normalize(v: [f64; 3]) -> [f64; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(f64::EPSILON);
    [v[0] / l, v[1] / l, v[2] / l]
}

/// the sky seen at every vertex of every mesh; vertices in the same cell facing the same way share
/// one answer (the cell is the raster's)
pub fn bake(meshes: &[&Mesh], solid: &[bool], d: &OcclusionDef) -> Vec<Vec<f32>> {
    let solids: Vec<&Mesh> = meshes.iter().zip(solid).filter(|(_, s)| **s).map(|(m, _)| *m).collect();
    let Some(r) = raster(&solids, d.cell) else {
        return meshes.iter().map(|m| vec![1.0; m.positions.len()]).collect();
    };
    // the cell of the position and the direction of the normal
    type Key = ([i64; 3], [i64; 3]);
    let key = |p: &[f32; 3], n: &[f32; 3]| -> Key {
        let c = |v: f32| (v as f64 / d.cell).floor() as i64;
        // normals to the nearest of 26 directions (each axis -1, 0 or 1)
        let q = |v: f32| (v as f64 * 2.0).round().clamp(-1.0, 1.0) as i64;
        (p.map(c), n.map(q))
    };
    let mut keys: HashMap<Key, ([f64; 3], [f64; 3])> = HashMap::new();
    for m in meshes {
        for (p, n) in m.positions.iter().zip(&m.normals) {
            keys.entry(key(p, n)).or_insert_with(|| (p.map(|v| v as f64), n.map(|v| v as f64)));
        }
    }
    let list: Vec<(Key, ([f64; 3], [f64; 3]))> = keys.into_iter().collect();
    let seen: HashMap<Key, f32> = list.par_iter().map(|(k, (p, n))| (*k, sky_seen(&r, *p, *n, d) as f32)).collect();
    meshes.iter().map(|m| m.positions.iter().zip(&m.normals).map(|(p, n)| seen[&key(p, n)]).collect()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use render_kit::{Builder, Paint};

    #[test]
    fn a_court_sees_less_sky_than_open_ground() {
        let d = OcclusionDef { ssao_thickness: 0.25, cell: 1.0, reach: 40.0, rings: 4, bearings: 8 };
        // two 12 m high walls 6 m apart, running north-south
        let mut b = Builder::new(None);
        let p = Paint::new("wall", [200, 200, 200]);
        b.quad([-3.0, -20.0, 0.0], [-3.0, 20.0, 0.0], [-3.0, 20.0, 12.0], [-3.0, -20.0, 12.0], &p);
        b.quad([3.0, 20.0, 0.0], [3.0, -20.0, 0.0], [3.0, -20.0, 12.0], [3.0, 20.0, 12.0], &p);
        let walls = b.finish().into_iter().next().unwrap().mesh;
        let r = raster(&[&walls], d.cell).unwrap();
        let up = [0.0, 0.0, 1.0];
        let court = sky_seen(&r, [0.0, 0.0, 0.0], up, &d);
        let open = sky_seen(&r, [100.0, 0.0, 0.0], up, &d);
        assert_eq!(open, 1.0);
        assert!(court < 0.7, "{court}");
        // the foot of a wall sees less than its top
        let foot = sky_seen(&r, [-2.9, 0.0, 0.5], [1.0, 0.0, 0.0], &d);
        let top = sky_seen(&r, [-2.9, 0.0, 11.5], [1.0, 0.0, 0.0], &d);
        assert!(foot < top, "{foot} {top}");
    }
}
