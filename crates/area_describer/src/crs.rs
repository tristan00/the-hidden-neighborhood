use crate::build::Projection;
use crate::net::HttpClient;
use crate::zip;
use proj4rs::{proj::Proj, transform::transform};
use std::sync::{Mutex, OnceLock};

pub struct Affine {
    o: (f64, f64),
    ex: (f64, f64),
    ey: (f64, f64),
    inv: [f64; 4],
}

impl Affine {
    pub fn with(proj: &Projection, grid: impl Fn(f64, f64) -> (f64, f64)) -> Affine {
        let l = |x: f64, y: f64| {
            let (lat, lon) = proj.unproject(x, y);
            grid(lat, lon)
        };
        let s = proj.size;
        let o = l(0.0, 0.0);
        let px = l(s, 0.0);
        let py = l(0.0, s);
        let ex = ((px.0 - o.0) / s, (px.1 - o.1) / s);
        let ey = ((py.0 - o.0) / s, (py.1 - o.1) / s);
        let det = ex.0 * ey.1 - ey.0 * ex.1;
        Affine { o, ex, ey, inv: [ey.1 / det, -ey.0 / det, -ex.1 / det, ex.0 / det] }
    }

    pub fn to_grid(&self, x: f64, y: f64) -> (f64, f64) {
        (self.o.0 + self.ex.0 * x + self.ey.0 * y, self.o.1 + self.ex.1 * x + self.ey.1 * y)
    }

    pub fn to_map(&self, e: f64, n: f64) -> (f64, f64) {
        let (de, dn) = (e - self.o.0, n - self.o.1);
        (self.inv[0] * de + self.inv[1] * dn, self.inv[2] * de + self.inv[3] * dn)
    }

    pub fn span(&self, size: f64, buffer: f64) -> (f64, f64, f64, f64) {
        let corners = [(-buffer, -buffer), (size + buffer, -buffer), (-buffer, size + buffer), (size + buffer, size + buffer)].map(|p| self.to_grid(p.0, p.1));
        corners.iter().fold((f64::MAX, f64::MAX, f64::MIN, f64::MIN), |r, c| (r.0.min(c.0), r.1.min(c.1), r.2.max(c.0), r.3.max(c.1)))
    }
}

pub fn span(proj: &Projection, grid: impl Fn(f64, f64) -> (f64, f64), buffer: f64) -> (f64, f64, f64, f64) {
    Affine::with(proj, grid).span(proj.size, buffer)
}

pub fn grid_tiles(proj: &Projection, grid: impl Fn(f64, f64) -> (f64, f64), buffer: f64, step: f64) -> Vec<(i64, i64)> {
    let (e0, n0, e1, n1) = span(proj, grid, buffer);
    let range = |a: f64, z: f64| (a / step).floor() as i64..=(z / step).floor() as i64;
    range(e0, e1).flat_map(|e| range(n0, n1).map(move |n| (e, n))).collect()
}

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

pub fn lv95(lat: f64, lon: f64) -> (f64, f64) {
    use std::f64::consts::FRAC_PI_4;
    let (a, f) = (6378137.0f64, 1.0 / 298.257223563);
    let e2 = f * (2.0 - f);
    let (p, l) = (lat.to_radians(), lon.to_radians());
    let n = a / (1.0 - e2 * p.sin().powi(2)).sqrt();
    let x = n * p.cos() * l.cos() - 674.374;
    let y = n * p.cos() * l.sin() - 15.056;
    let z = n * (1.0 - e2) * p.sin() - 405.346;
    let (ab, eb2) = (6377397.155f64, 0.006674372230614f64);
    let lam = y.atan2(x);
    let pp = (x * x + y * y).sqrt();
    let mut phi = (z / (pp * (1.0 - eb2))).atan();
    for _ in 0..8 {
        let nb = ab / (1.0 - eb2 * phi.sin().powi(2)).sqrt();
        let h = pp / phi.cos() - nb;
        phi = (z / pp / (1.0 - eb2 * nb / (nb + h))).atan();
    }
    let e = eb2.sqrt();
    let phi0 = (46.0f64 + 57.0 / 60.0 + 8.66 / 3600.0).to_radians();
    let lam0 = (7.0f64 + 26.0 / 60.0 + 22.5 / 3600.0).to_radians();
    let r = ab * (1.0 - eb2).sqrt() / (1.0 - eb2 * phi0.sin().powi(2));
    let alpha = (1.0 + eb2 / (1.0 - eb2) * phi0.cos().powi(4)).sqrt();
    let b0 = (phi0.sin() / alpha).asin();
    let iso = |q: f64| (FRAC_PI_4 + q / 2.0).tan().ln() - e / 2.0 * ((1.0 + e * q.sin()) / (1.0 - e * q.sin())).ln();
    let k = (FRAC_PI_4 + b0 / 2.0).tan().ln() - alpha * iso(phi0);
    let s = alpha * iso(phi) + k;
    let b = 2.0 * (s.exp().atan() - FRAC_PI_4);
    let ll = alpha * (lam - lam0);
    let lb = (ll.sin() / (b0.sin() * b.tan() + b0.cos() * ll.cos())).atan();
    let bb = (b0.cos() * b.sin() - b0.sin() * b.cos() * ll.cos()).asin();
    (2_600_000.0 + r * lb, 1_200_000.0 + r / 2.0 * ((1.0 + bb.sin()) / (1.0 - bb.sin())).ln())
}

pub fn utm_hemisphere(lat: f64, lon: f64, zone: u32, south: bool) -> (f64, f64) {
    let (a, f) = (6378137.0f64, 1.0 / 298.257222101);
    let n = f / (2.0 - f);
    let big_a = a / (1.0 + n) * (1.0 + n * n / 4.0 + n.powi(4) / 64.0);
    let al = [n / 2.0 - 2.0 * n * n / 3.0 + 5.0 * n.powi(3) / 16.0, 13.0 * n * n / 48.0 - 3.0 * n.powi(3) / 5.0, 61.0 * n.powi(3) / 240.0];
    let lon0 = (zone as f64 * 6.0 - 183.0).to_radians();
    let (p, dl) = (lat.to_radians(), lon.to_radians() - lon0);
    let c = 2.0 * n.sqrt() / (1.0 + n);
    let t = (p.sin().atanh() - c * (c * p.sin()).atanh()).sinh();
    let xi = (t / dl.cos()).atan();
    let eta = (dl.sin() / (1.0 + t * t).sqrt()).atanh();
    let (mut e, mut nn) = (eta, xi);
    for (j, a) in al.iter().enumerate() {
        let k = 2.0 * (j + 1) as f64;
        e += a * (k * xi).cos() * (k * eta).sinh();
        nn += a * (k * xi).sin() * (k * eta).cosh();
    }
    let false_n = if south { 10_000_000.0 } else { 0.0 };
    (500_000.0 + 0.9996 * big_a * e, false_n + 0.9996 * big_a * nn)
}

pub fn utm(lat: f64, lon: f64, zone: u32) -> (f64, f64) {
    utm_hemisphere(lat, lon, zone, lat < 0.0)
}

pub fn web_mercator(lat: f64, lon: f64) -> (f64, f64) {
    const R: f64 = 6_378_137.0;
    (R * lon.to_radians(), R * (std::f64::consts::FRAC_PI_4 + lat.to_radians() * 0.5).tan().ln())
}

pub fn project_epsg(epsg: u16, lat: f64, lon: f64) -> Option<(f64, f64)> {
    match epsg {
        4326 | 4258 => Some((lon, lat)),
        3857 => Some(web_mercator(lat, lon)),
        25828..=25838 => Some(utm_hemisphere(lat, lon, (epsg - 25800) as u32, false)),
        32601..=32660 => Some(utm_hemisphere(lat, lon, (epsg - 32600) as u32, false)),
        32701..=32760 => Some(utm_hemisphere(lat, lon, (epsg - 32700) as u32, true)),
        28992 => Some(rd_new(lat, lon)),
        2154 => Some(lambert93(lat, lon)),
        2056 => Some(lv95(lat, lon)),
        27700 if OSGB36.get().is_some() => Some(osgb36(lat, lon)),
        _ => None,
    }
}

pub fn utm32(lat: f64, lon: f64) -> (f64, f64) {
    utm(lat, lon, 32)
}

pub fn utm33(lat: f64, lon: f64) -> (f64, f64) {
    utm(lat, lon, 33)
}

static RD_NEW: OnceLock<(Proj, Proj)> = OnceLock::new();

pub fn rd_new(lat: f64, lon: f64) -> (f64, f64) {
    let (world, grid) = RD_NEW.get_or_init(|| (
        Proj::from_proj_string("+proj=longlat +datum=WGS84 +no_defs").unwrap(),
        Proj::from_proj_string("+proj=sterea +lat_0=52.1561605555556 +lon_0=5.38763888888889 +k=0.9999079 +x_0=155000 +y_0=463000 +ellps=bessel +towgs84=565.4171,50.3319,465.5524,-0.398957,0.343988,-1.877402,4.0725 +units=m +no_defs").unwrap(),
    ));
    let mut p = (lon.to_radians(), lat.to_radians(), 0.0);
    if transform(world, grid, &mut p).is_err() { return (f64::NAN, f64::NAN); }
    (p.0, p.1)
}

static OSGB36: OnceLock<(Proj, Proj)> = OnceLock::new();
static OSGB36_INIT: Mutex<()> = Mutex::new(());

pub fn init_osgb36(http: &HttpClient) -> Result<(), String> {
    let _guard = OSGB36_INIT.lock().unwrap();
    if OSGB36.get().is_some() { return Ok(()); }
    let archive = http.get_retry("https://www.ordnancesurvey.co.uk/documents/resources/OSTN15-NTv2.zip", 120, 2)?;
    let bytes = zip::unzip_matching(&archive, |name| name.contains("OSGBtoETRS") && name.ends_with(".gsb"))?;
    std::panic::catch_unwind(|| proj4rs::nadgrids::catalog::with_catalog(|catalog| proj4rs::nadgrids::formats::read(catalog, "uk_ostn15", &mut std::io::Cursor::new(bytes))))
        .map_err(|_| "OSTN15 grid decoder failed".to_string())?.map_err(|e| e.to_string())?;
    let world = Proj::from_proj_string("+proj=longlat +datum=WGS84 +no_defs").map_err(|e| e.to_string())?;
    let grid = Proj::from_proj_string("+proj=tmerc +lat_0=49 +lon_0=-2 +k=0.9996012717 +x_0=400000 +y_0=-100000 +ellps=airy +nadgrids=uk_ostn15 +units=m +no_defs").map_err(|e| e.to_string())?;
    let _ = OSGB36.set((world, grid));
    Ok(())
}

pub fn osgb36(lat: f64, lon: f64) -> (f64, f64) {
    let (world, grid) = OSGB36.get().unwrap();
    let mut p = (lon.to_radians(), lat.to_radians(), 0.0);
    if transform(world, grid, &mut p).is_err() { return (f64::NAN, f64::NAN); }
    (p.0, p.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utm_applies_southern_hemisphere_false_northing() {
        let (es, ns) = utm(-33.8688, 151.2093, 56);
        assert!((es - 334_369.0).abs() < 50.0, "e={es}");
        assert!((ns - 6_251_000.0).abs() < 1_000.0, "n={ns}");
        let (en, nn) = utm(50.1109, 8.6821, 32);
        assert!((en - 477_260.0).abs() < 50.0, "e={en}");
        assert!((nn - 5_551_000.0).abs() < 1_000.0, "n={nn}");
    }
}
