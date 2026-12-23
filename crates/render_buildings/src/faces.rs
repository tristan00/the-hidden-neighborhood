use render_kit::plane::{dir, inside, open_ring, seg_dist, signed_area, triangulate};
use render_kit::{Builder, Paint, Pt};

struct Face {
    ring: Vec<Pt>,
    c: [f64; 3],
    zmin: f64,
    zmax: f64,
}

pub struct Faces {
    faces: Vec<Face>,
    base: f64,
}

fn plane(r: &[[f64; 3]]) -> Option<[f64; 3]> {
    let mut n = [0.0; 3];
    for i in 0..r.len() {
        let (p, q) = (r[i], r[(i + 1) % r.len()]);
        n[0] += (p[1] - q[1]) * (p[2] + q[2]);
        n[1] += (p[2] - q[2]) * (p[0] + q[0]);
        n[2] += (p[0] - q[0]) * (p[1] + q[1]);
    }
    let k = r.len() as f64;
    let m = r.iter().fold([0.0; 3], |a, p| [a[0] + p[0] / k, a[1] + p[1] / k, a[2] + p[2] / k]);
    let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    if !l.is_finite() || l <= 0.0 || n[2].abs() / l < f64::EPSILON.sqrt() {
        return None;
    }
    Some([m[2] + (n[0] * m[0] + n[1] * m[1]) / n[2], -n[0] / n[2], -n[1] / n[2]])
}

fn ev(c: [f64; 3], p: Pt) -> f64 {
    c[0] + c[1] * p[0] + c[2] * p[1]
}

fn dist(ring: &[Pt], p: Pt) -> f64 {
    if inside(&[ring.to_vec()], p) {
        return 0.0;
    }
    (0..ring.len()).map(|i| seg_dist(p, ring[i], ring[(i + 1) % ring.len()])).fold(f64::INFINITY, f64::min)
}

impl Faces {
    pub fn of(faces: &[map::schema::RoofFace], base: f64, eave: f64, ridge: f64, rings: &[Vec<Pt>]) -> Option<Faces> {
        if ridge <= eave + 0.05 {
            return None;
        }
        let max_faces = rings.first().map_or(16, |r| r.len() * 2 + 8).min(24);
        if faces.len() > max_faces {
            return None;
        }
        let eave_rel = eave - base;
        let ridge_rel = ridge - base;
        let faces: Vec<Face> = faces
            .iter()
            .filter_map(|f| {
                let r: Vec<[f64; 3]> = open_ring_3(&f.ring);
                if r.len() < 3 {
                    return None;
                }
                let ring: Vec<Pt> = r.iter().map(|p| [p[0], p[1]]).collect();
                if signed_area(&ring).abs() < 0.05 {
                    return None;
                }
                let c = plane(&r)?;
                if (1.0 + c[1] * c[1] + c[2] * c[2]).sqrt() > 2.5 {
                    return None;
                }
                let (mut zmin, mut zmax) = (f64::INFINITY, f64::NEG_INFINITY);
                for v in &r {
                    zmin = zmin.min(v[2]);
                    zmax = zmax.max(v[2]);
                }
                Some(Face { ring, c, zmin, zmax })
            })
            .collect();
        if faces.is_empty() {
            return None;
        }
        let mut all_min = f64::INFINITY;
        let mut all_max = f64::NEG_INFINITY;
        for f in &faces {
            all_min = all_min.min(f.zmin);
            all_max = all_max.max(f.zmax);
            if f.zmin < eave_rel - 0.35 || f.zmax > ridge_rel + 1.5 {
                return None;
            }
            if f.zmin > eave_rel + 0.65 && faces.len() > 1 {
                let meets = faces.iter().any(|g| {
                    !std::ptr::eq(f, g) && (f.zmin - g.zmax).abs() <= 0.30
                });
                if !meets {
                    return None;
                }
            }
        }
        if all_max < eave_rel + 0.05 || all_min > eave_rel + 0.45 {
            return None;
        }
        let fp_area: f64 = rings.iter().enumerate().map(|(i, r)| {
            let a = signed_area(open_ring(r)).abs();
            if i == 0 { a } else { -a }
        }).sum::<f64>().max(0.0);
        if fp_area > 1.0 {
            let cover: f64 = faces.iter().map(|f| signed_area(&f.ring).abs()).sum();
            if cover / fp_area < 0.90 {
                return None;
            }
            let bb = render_kit::plane::bbox(rings);
            let (mut inside_n, mut covered_n) = (0usize, 0usize);
            for iy in 0..14 {
                let y = bb[1] + (iy as f64 + 0.5) * (bb[3] - bb[1]) / 14.0;
                for ix in 0..14 {
                    let x = bb[0] + (ix as f64 + 0.5) * (bb[2] - bb[0]) / 14.0;
                    let q = [x, y];
                    if inside(rings, q) {
                        inside_n += 1;
                        if faces.iter().any(|f| dist(&f.ring, q) <= 0.15) {
                            covered_n += 1;
                        }
                    }
                }
            }
            if inside_n >= 10 && (covered_n as f64) < 0.92 * inside_n as f64 {
                return None;
            }
        }
        Some(Faces { faces, base })
    }

    pub(crate) fn planes(&self) -> impl Iterator<Item = (&[Pt], [f64; 3])> {
        self.faces.iter().map(|f| (f.ring.as_slice(), [self.base + f.c[0], f.c[1], f.c[2]]))
    }

    pub fn top(&self, p: Pt, tol: f64) -> f64 {
        let ds: Vec<f64> = self.faces.iter().map(|f| dist(&f.ring, p)).collect();
        let near = ds.iter().copied().fold(f64::INFINITY, f64::min);
        let z = self.faces.iter().zip(&ds).filter(|(_, d)| **d <= near + tol).map(|(f, _)| ev(f.c, p)).fold(f64::NEG_INFINITY, f64::max);
        self.base + z
    }

    pub fn draw(&self, b: &mut Builder, _rings: &[Vec<Pt>], _step: f64, tol: f64, thickness: f64, paint: &Paint, fascia: &Paint, ridge: &Paint) {
        let cap_w = 0.065;
        let cap_h = 0.042;
        let soffit_t = thickness.max(0.14);
        let soffit = Paint::new(&fascia.material, render_kit::scale(fascia.colour, 0.65));
        for (i, f) in self.faces.iter().enumerate() {
            let (pts, tris) = triangulate(&[&f.ring]);
            let at = |p: Pt, dz: f64| [p[0], p[1], self.base + ev(f.c, p) + dz];
            for t in tris.chunks(3) {
                let (p0, p1, p2) = (pts[t[0] as usize], pts[t[1] as usize], pts[t[2] as usize]);
                b.tri(at(p0, 0.0), at(p1, 0.0), at(p2, 0.0), paint);
                b.tri(at(p0, -soffit_t), at(p2, -soffit_t), at(p1, -soffit_t), &soffit);
            }
            let r = &f.ring;
            for k in 0..r.len() {
                let (a, c) = (r[k], r[(k + 1) % r.len()]);
                let Some((u, seg_len)) = dir(a, c) else { continue };
                let mid = [(a[0] + c[0]) / 2.0, (a[1] + c[1]) / 2.0];
                let n_raw = [-u[1], u[0]];
                let out_n = if inside(&[r.clone()], [mid[0] + n_raw[0] * tol, mid[1] + n_raw[1] * tol]) {
                    [-n_raw[0], -n_raw[1]]
                } else {
                    n_raw
                };
                let right = u[1] * out_n[0] - u[0] * out_n[1] >= 0.0;
                let probe = [mid[0] + out_n[0] * tol, mid[1] + out_n[1] * tol];
                let ha = ev(f.c, a);
                let hc = ev(f.c, c);
                let z = |h: f64| self.base + h;
                if let Some(o) = self.faces.iter().enumerate().find(|(j, g)| *j != i && inside(&[g.ring.clone()], probe)).map(|x| x.1) {
                    let (la, lc) = (ev(o.c, a), ev(o.c, c));
                    if ha - la > 0.015 || hc - lc > 0.015 {
                        let (la, lc) = ((la - soffit_t).min(ha), (lc - soffit_t).min(hc));
                        if right {
                            b.quad([a[0], a[1], z(la)], [c[0], c[1], z(lc)], [c[0], c[1], z(hc)], [a[0], a[1], z(ha)], paint);
                        } else {
                            b.quad([c[0], c[1], z(lc)], [a[0], a[1], z(la)], [a[0], a[1], z(ha)], [c[0], c[1], z(hc)], paint);
                        }
                    } else if (ha - la).abs() <= 0.15 && (hc - lc).abs() <= 0.15 && seg_len > 0.25 && (a[0] < c[0] || (a[0] == c[0] && a[1] < c[1])) {
                        let zm = ev(f.c, mid);
                        let z_in = ev(f.c, [mid[0] - out_n[0] * 0.25, mid[1] - out_n[1] * 0.25]);
                        let z_out = ev(o.c, [mid[0] + out_n[0] * 0.25, mid[1] + out_n[1] * 0.25]);
                        if zm - z_in > 0.015 && zm - z_out > 0.015 {
                            let za = z(ha.max(la));
                            let zc = z(hc.max(lc));
                            let a_top = [a[0], a[1], za + cap_h];
                            let c_top = [c[0], c[1], zc + cap_h];
                            let a_l = [a[0] - out_n[0] * cap_w, a[1] - out_n[1] * cap_w, za - 0.01];
                            let c_l = [c[0] - out_n[0] * cap_w, c[1] - out_n[1] * cap_w, zc - 0.01];
                            let a_r = [a[0] + out_n[0] * cap_w, a[1] + out_n[1] * cap_w, za - 0.01];
                            let c_r = [c[0] + out_n[0] * cap_w, c[1] + out_n[1] * cap_w, zc - 0.01];
                            b.quad(a_l, c_l, c_top, a_top, ridge);
                            b.quad(c_r, a_r, a_top, c_top, ridge);
                        }
                    }
                } else if seg_len > 0.12 {
                    let off = 0.02;
                    let ax = [a[0] + out_n[0] * off, a[1] + out_n[1] * off];
                    let cx = [c[0] + out_n[0] * off, c[1] + out_n[1] * off];
                    if right {
                        b.quad([ax[0], ax[1], z(ha) - soffit_t], [cx[0], cx[1], z(hc) - soffit_t], [cx[0], cx[1], z(hc) + 0.012], [ax[0], ax[1], z(ha) + 0.012], fascia);
                    } else {
                        b.quad([cx[0], cx[1], z(hc) - soffit_t], [ax[0], ax[1], z(ha) - soffit_t], [ax[0], ax[1], z(ha) + 0.012], [cx[0], cx[1], z(hc) + 0.012], fascia);
                    }
                }
            }
        }
    }

    pub fn bent(&self, ring: &[Pt], tol: f64) -> Vec<Pt> {
        let seek = tol.max(0.35);
        let mut out = Vec::with_capacity(ring.len() * 2);
        for i in 0..ring.len() {
            let (a, c) = (ring[i], ring[(i + 1) % ring.len()]);
            out.push(a);
            let Some((u, len)) = dir(a, c) else { continue };
            let mut ss: Vec<f64> = self
                .faces
                .iter()
                .flat_map(|f| f.ring.iter())
                .filter(|p| seg_dist(**p, a, c) <= 0.45)
                .map(|p| (p[0] - a[0]) * u[0] + (p[1] - a[1]) * u[1])
                .filter(|s| *s > 0.05 && *s < len - 0.05)
                .collect();
            let steps = (len / 0.40).ceil() as usize;
            for k in 1..steps {
                ss.push(len * k as f64 / steps as f64);
            }
            if ss.is_empty() {
                continue;
            }
            ss.sort_by(f64::total_cmp);
            ss.dedup_by(|x, y| (*x - *y).abs() <= 0.05);
            let (za, zc) = (self.top(a, seek), self.top(c, seek));
            let line = |s: f64| za + (zc - za) * s / len;
            for s in ss {
                let p = [a[0] + u[0] * s, a[1] + u[1] * s];
                if (self.top(p, seek) - line(s)).abs() > 0.02 {
                    out.push(p);
                }
            }
        }
        out
    }
}

fn open_ring_3(r: &[[f64; 3]]) -> Vec<[f64; 3]> {
    let n = if r.len() > 1 && r[0] == r[r.len() - 1] { r.len() - 1 } else { r.len() };
    r[..n].to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn incomplete_lidar_roof_faces_fall_back_to_parametric_roof() {
        let fp = vec![vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0], [0.0, 0.0]]];
        let partial = vec![map::schema::RoofFace {
            ring: vec![[0.0, 0.0, 5.0], [6.0, 0.0, 5.0], [6.0, 6.0, 6.5], [0.0, 6.0, 6.5], [0.0, 0.0, 5.0]],
            source: String::new(),
            inferred: false,
        }];
        assert!(Faces::of(&partial, 0.0, 5.0, 6.5, &fp).is_none());
        let full = vec![map::schema::RoofFace {
            ring: vec![[0.0, 0.0, 5.0], [10.0, 0.0, 5.0], [10.0, 10.0, 6.5], [0.0, 10.0, 6.5], [0.0, 0.0, 5.0]],
            source: String::new(),
            inferred: false,
        }];
        assert!(Faces::of(&full, 0.0, 5.0, 6.5, &fp).is_some());
        assert!(Faces::of(&full, 0.0, 5.0, 5.0, &fp).is_none());
        let sunken = vec![map::schema::RoofFace {
            ring: vec![[0.0, 0.0, 4.1], [10.0, 0.0, 4.1], [10.0, 10.0, 6.5], [0.0, 10.0, 6.5], [0.0, 0.0, 4.1]],
            source: String::new(),
            inferred: false,
        }];
        assert!(Faces::of(&sunken, 0.0, 5.0, 6.5, &fp).is_none());
    }
}
