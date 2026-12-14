//! Local tangent-plane projection (x east, y north, metres) around the place, and Web Mercator.

use crate::defs;
use crate::units::{DEG_HALF_TURN, DEG_TURN};
use geo::Coord;
use serde::Deserialize;
use std::sync::OnceLock;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Geodesy {
    /// metres per degree of latitude: a + b cos 2φ + c cos 4φ
    pub lat: [f64; 3],
    /// metres per degree of longitude: (a cos φ + b cos 3φ + c cos 5φ)
    pub lon: [f64; 3],
    pub mercator_radius: f64,
}

static G: OnceLock<Geodesy> = OnceLock::new();
pub fn geodesy() -> &'static Geodesy {
    defs::once(&G, "geodesy")
}

#[derive(Clone, Copy, Debug)]
pub struct Proj {
    pub lat0: f64,
    pub lon0: f64,
    mlat: f64,
    mlon: f64,
}

impl Proj {
    pub fn new(lat0: f64, lon0: f64) -> Self {
        let g = geodesy();
        let p = lat0.to_radians();
        let mlat = g.lat[0] + g.lat[1] * (2.0 * p).cos() + g.lat[2] * (4.0 * p).cos();
        let mlon = g.lon[0] * p.cos() + g.lon[1] * (3.0 * p).cos() + g.lon[2] * (5.0 * p).cos();
        Proj { lat0, lon0, mlat, mlon }
    }
    pub fn fwd(&self, lat: f64, lon: f64) -> Coord {
        Coord { x: (lon - self.lon0) * self.mlon, y: (lat - self.lat0) * self.mlat }
    }
    pub fn inv(&self, c: Coord) -> (f64, f64) {
        (self.lat0 + c.y / self.mlat, self.lon0 + c.x / self.mlon)
    }
    /// (south, west, north, east) of the square of half-size `half` metres
    pub fn bbox(&self, half: f64) -> (f64, f64, f64, f64) {
        let (s, w) = self.inv(Coord { x: -half, y: -half });
        let (n, e) = self.inv(Coord { x: half, y: half });
        (s, w, n, e)
    }
}

pub fn merc(lat: f64, lon: f64) -> (f64, f64) {
    let r = geodesy().mercator_radius;
    let x = r * lon.to_radians();
    let y = r * (std::f64::consts::FRAC_PI_4 + lat.to_radians() / 2.0).tan().ln();
    (x, y)
}

pub fn from_merc(x: f64, y: f64) -> (f64, f64) {
    let r = geodesy().mercator_radius;
    let lon = (x / r).to_degrees();
    let lat = (2.0 * (y / r).exp().atan() - std::f64::consts::FRAC_PI_2).to_degrees();
    (lat, lon)
}

/// slippy tile of a point
pub fn tile_of(lat: f64, lon: f64, z: u32) -> (u32, u32) {
    let n = (1u64 << z) as f64;
    let x = ((lon + DEG_HALF_TURN) / DEG_TURN * n).floor();
    let lr = lat.to_radians();
    let y = ((1.0 - (lr.tan() + 1.0 / lr.cos()).ln() / std::f64::consts::PI) / 2.0 * n).floor();
    (x as u32, y as u32)
}

/// (south, west, north, east) of a slippy tile
pub fn tile_bbox(x: u32, y: u32, z: u32) -> (f64, f64, f64, f64) {
    let n = (1u64 << z) as f64;
    let lon = |x: f64| x / n * DEG_TURN - DEG_HALF_TURN;
    let lat = |y: f64| (std::f64::consts::PI * (1.0 - 2.0 * y / n)).sinh().atan().to_degrees();
    (lat(y as f64 + 1.0), lon(x as f64), lat(y as f64), lon(x as f64 + 1.0))
}

pub fn tiles_covering(bbox: (f64, f64, f64, f64), z: u32) -> Vec<(u32, u32)> {
    let (s, w, n, e) = bbox;
    let (x0, y0) = tile_of(n, w, z);
    let (x1, y1) = tile_of(s, e, z);
    let mut v = vec![];
    for y in y0..=y1 {
        for x in x0..=x1 {
            v.push((x, y));
        }
    }
    v
}

pub fn quadkey(x: u32, y: u32, z: u32) -> String {
    (1..=z)
        .rev()
        .map(|i| {
            let m = 1 << (i - 1);
            let d = (if x & m != 0 { 1 } else { 0 }) + (if y & m != 0 { 2 } else { 0 });
            char::from(b'0' + d)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn roundtrip_and_quadkey() {
        defs::init(&defs::test_root());
        let p = Proj::new(40.0, -83.0);
        let c = p.fwd(40.001, -82.999);
        let (la, lo) = p.inv(c);
        assert!((la - 40.001).abs() < 1e-12 && (lo + 82.999).abs() < 1e-12);
        assert!(c.y > 110.0 && c.y < 112.0 && c.x > 84.0 && c.x < 86.0);
        assert_eq!(quadkey(3, 5, 3), "213");
        let (mx, my) = merc(40.0, -83.0);
        let (la, lo) = from_merc(mx, my);
        assert!((la - 40.0).abs() < 1e-9 && (lo + 83.0).abs() < 1e-9);
    }
}
