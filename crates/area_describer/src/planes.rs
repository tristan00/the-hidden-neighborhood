use crate::aerial::Aerial;
use crate::models::Ndsm;
use crate::scene::{AreaKind, BuildingKind, Scene, Vec2};

pub const MPP: f32 = 0.5;
pub const VEC: usize = 12;
pub const IN: usize = 5 + 3 + VEC;

pub fn fill<T: Copy>(n: usize, mpp: f32, ring: &[Vec2], out: &mut [T], v: T) {
    crate::raster::fill_poly(n, n, mpp, mpp, n as f32 * mpp, true, ring, out, v);
}

pub fn line(n: usize, mpp: f32, pts: &[Vec2], half: f32, out: &mut [u8]) {
    crate::raster::fill_way(n, n, mpp, mpp, n as f32 * mpp, true, pts, half, out, 255);
}

pub fn vectors(m: &Scene) -> (usize, Vec<u8>) {
    let n = (m.width / MPP).round() as usize;
    let mut out = vec![0u8; VEC * n * n];
    let mut p: Vec<&mut [u8]> = out.chunks_mut(n * n).collect();
    for b in m.buildings.iter().filter(|b| b.footprint.len() >= 3) {
        fill(n, MPP, &b.footprint, p[0], 255);
        if matches!(b.kind, BuildingKind::House | BuildingKind::Terrace | BuildingKind::Apartments) {
            fill(n, MPP, &b.footprint, p[11], 255);
        }
    }
    for b in m.buildings.iter().filter(|b| b.footprint.len() >= 3) {
        let mut ring = b.footprint.clone();
        ring.push(ring[0]);
        line(n, MPP, &ring, 0.5 * MPP, p[1]);
    }
    for w in &m.roads {
        line(n, MPP, &w.points, 0.5 * w.width, p[if w.service { 3 } else { 2 }]);
    }
    for (ways, k) in [(&m.alleys, 3), (&m.paths, 4), (&m.railways, 5)] {
        for w in ways {
            line(n, MPP, &w.points, 0.5 * w.width, p[k]);
        }
    }
    for a in m.areas.iter().filter(|a| a.polygon.len() >= 3) {
        let k = match a.kind {
            AreaKind::Water => 6,
            AreaKind::Park | AreaKind::Field => 7,
            AreaKind::Wood => 8,
            AreaKind::Paved => 9,
            AreaKind::Yard => continue,
        };
        fill(n, MPP, &a.polygon, p[k], 255);
    }
    for f in &m.fences {
        line(n, MPP, &f.points, 0.75 * MPP, p[10]);
    }
    (n, out)
}

pub fn photo_planes(n: usize, cell: f32, a: &Aerial) -> Vec<u8> {
    let k = n * n;
    let mut out = vec![0u8; 4 * k];
    let (mpp_x, mpp_y) = (a.m_per_px(), a.m_per_px_y());
    let sub = (cell as f64 / mpp_x.min(mpp_y)).ceil().max(1.0) as usize;
    let d = (sub * sub) as f32;
    for r in 0..n {
        for c in 0..n {
            let mut acc = [0f32; 4];
            for sr in 0..sub {
                let fy = (r as f64 + (sr as f64 + 0.5) / sub as f64) * cell as f64 / mpp_y - 0.5;
                for sc in 0..sub {
                    let fx = (c as f64 + (sc as f64 + 0.5) / sub as f64) * cell as f64 / mpp_x - 0.5;
                    crate::raster::sample_u8_add(&a.rgb, a.w, a.h, 3, fx, fy, &mut acc[..3]);
                    crate::raster::sample_u8_add(&a.nir, a.w, a.h, 1, fx, fy, &mut acc[3..4]);
                }
            }
            for (b, v) in acc.iter().enumerate() {
                out[b * k + r * n + c] = (v / d).round() as u8;
            }
        }
    }
    out
}

pub fn input(m: &Scene, photo: Option<&Aerial>, ndsm: Option<&Ndsm>) -> (usize, Vec<u8>) {
    let (n, vec) = vectors(m);
    let k = n * n;
    let mut out = vec![0u8; (IN - VEC) * k];
    if let Some(a) = photo {
        out[..4 * k].copy_from_slice(&photo_planes(n, MPP, a));
        out[5 * k..6 * k].fill(255);
        if a.has_nir() {
            out[6 * k..7 * k].fill(255);
        }
    }
    if let Some(nd) = ndsm {
        let size = n as f32 * MPP;
        for r in 0..n {
            for c in 0..n {
                let (wx, wy) = ((c as f32 + 0.5) * MPP, size - (r as f32 + 0.5) * MPP);
                if nd.seen(wx, wy) {
                    out[4 * k + r * n + c] = height_byte(nd.at(wx, wy));
                    out[7 * k + r * n + c] = 255;
                }
            }
        }
    }
    out.extend(vec);
    (n, out)
}

pub fn norm(c: usize, v: f32) -> f32 {
    let (mean, std) = match c {
        0 | 1 | 3 => (0.45, 0.2),
        2 => (0.42, 0.2),
        4 => (0.10, 0.17),
        c if c < IN - VEC => (0.5, 0.5),
        _ => (0.15, 0.35),
    };
    (v / 255.0 - mean) / std
}

pub fn height_byte(h: f32) -> u8 {
    if h.is_finite() { (h.max(0.0) * 10.0).round().min(255.0) as u8 } else { 0 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::Building;

    #[test]
    fn footprints_land_on_the_right_pixels() {
        let mut m = Scene { width: 10.0, height: 10.0, ..Default::default() };
        m.buildings.push(Building::new(BuildingKind::House, vec![Vec2::new(2.0, 6.0), Vec2::new(4.0, 6.0), Vec2::new(4.0, 9.0), Vec2::new(2.0, 9.0)], 5.0));
        let (n, v) = vectors(&m);
        let on: Vec<(usize, usize)> = (0..n * n).filter(|i| v[*i] > 0).map(|i| (i / n, i % n)).collect();
        assert_eq!(n, 20);
        assert_eq!(on.len(), 24);
        assert!(on.iter().all(|&(r, c)| (2..8).contains(&r) && (4..8).contains(&c)));
        assert_eq!(v[11 * n * n..].iter().filter(|v| **v > 0).count(), 24);
    }
}
