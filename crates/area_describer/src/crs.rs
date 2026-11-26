//! National grids the point clouds and registers are delivered in.

/// France: Lambert-93 (EPSG:2154).
pub fn lambert93(lat: f64, lon: f64) -> (f64, f64) {
    let (a, e) = (6378137.0f64, 0.0818191910428158f64);
    let (lon0, lat0, p1, p2) = (3f64.to_radians(), 46.5f64.to_radians(), 44f64.to_radians(), 49f64.to_radians());
    let m = |p: f64| p.cos() / (1.0 - e * e * p.sin().powi(2)).sqrt();
    let t = |p: f64| (std::f64::consts::FRAC_PI_4 - p / 2.0).tan() / ((1.0 - e * p.sin()) / (1.0 + e * p.sin())).powf(e / 2.0);
    let n = (m(p1).ln() - m(p2).ln()) / (t(p1).ln() - t(p2).ln());
    let f = m(p1) / (n * t(p1).powf(n));
    let r0 = a * f * t(lat0).powf(n);
    let r = a * f * t(lat.to_radians()).powf(n);
    let th = n * (lon.to_radians() - lon0);
    (700000.0 + r * th.sin(), 6600000.0 + r0 - r * th.cos())
}
