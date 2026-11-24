//! France's classified point cloud: IGN LiDAR HD (keyless; about 10-20 returns per square metre; ground, vegetation,
//! building and water classes). The tile index is the WFS layer `IGNF_LIDAR-HD_METADONNEE:metadata`, whose `url_npl`
//! field links each 1 km tile as a COPC LAZ file (about 90 MB) in Lambert-93. The tiles over a square are
//! downloaded whole (cached under `lidar_raw/ign`), decoded in batches keeping only the points over the square,
//! reprojected to map metres, thinned to the same budget as a 3DEP cloud and saved compactly. The result is a
//! [`lidar::Cloud`] like 3DEP's, so roofs, storeys, trees, fences, sheds and decks come out of the same code.

use crate::build::Projection;
use crate::json::{self, Json};
use crate::lidar::{self, Cloud, Point};
use crate::net;
use std::path::Path;

pub fn covers(lat: f64, lon: f64) -> bool {
    (41.3..51.1).contains(&lat) && (-5.2..9.6).contains(&lon) && !crate::swiss::covers(lat, lon)
}

/// One tile of the index: its COPC URL and acquisition date.
struct Tile {
    url: String,
    date: String,
}

fn tiles_over((s, w, n, e): (f64, f64, f64, f64), cache_dir: &Path) -> Result<Vec<Tile>, String> {
    let path = lidar::raw_dir(cache_dir).join("ign").join(format!("index_{s:.5}_{w:.5}_{n:.5}_{e:.5}.json"));
    let url = format!(
        "https://data.geopf.fr/wfs/ows?SERVICE=WFS&VERSION=2.0.0&REQUEST=GetFeature&TYPENAMES=IGNF_LIDAR-HD_METADONNEE:metadata&BBOX={s:.6},{w:.6},{n:.6},{e:.6},urn:ogc:def:crs:EPSG::4326&outputFormat=application/json&COUNT=50"
    );
    let bytes = net::cached(&path, || net::get_retry(&url, 90, 3))?;
    let j = json::parse(&String::from_utf8_lossy(&bytes))?;
    let feats = j.get("features").and_then(Json::as_arr).ok_or("LiDAR HD index: no features in the answer")?;
    let mut out: Vec<Tile> = feats
        .iter()
        .filter_map(|f| {
            let p = f.get("properties")?;
            let url = p.get("url_npl")?.as_str()?.to_string();
            let date = p.get("date_debut_acquisition").and_then(Json::as_str).unwrap_or("").trim_end_matches('Z').to_string();
            Some(Tile { url, date })
        })
        .collect();
    out.sort_by(|a, b| a.url.cmp(&b.url));
    out.dedup_by(|a, b| a.url == b.url);
    Ok(out)
}

/// Map metres to a national grid (Lambert-93, LV95) and back, as an affine fit over the square (both grids are
/// conformal: across 300 m the fit is good to millimetres).
pub(crate) struct Affine {
    /// Grid coordinates of the map origin and of unit steps along map x and y.
    o: (f64, f64),
    ex: (f64, f64),
    ey: (f64, f64),
    inv: [f64; 4],
}

impl Affine {
    fn new(proj: &Projection) -> Affine {
        Affine::with(proj, crate::extra_sources::lambert93)
    }
    pub(crate) fn with(proj: &Projection, grid: fn(f64, f64) -> (f64, f64)) -> Affine {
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
    pub(crate) fn to_l93(&self, x: f64, y: f64) -> (f64, f64) {
        (self.o.0 + self.ex.0 * x + self.ey.0 * y, self.o.1 + self.ex.1 * x + self.ey.1 * y)
    }
    pub(crate) fn to_map(&self, e: f64, n: f64) -> (f64, f64) {
        let (de, dn) = (e - self.o.0, n - self.o.1);
        (self.inv[0] * de + self.inv[1] * dn, self.inv[2] * de + self.inv[3] * dn)
    }
}

/// IGN class codes to the ASPRS ones the rest of the pipeline reads: 1 unclassified, 2 ground, 3-5 vegetation,
/// 6 building, 9 water, 17 bridge deck; 64-67 (IGN's own: virtual points, permanent structures, artefacts) count as
/// unclassified; 7 and 18 (noise) are dropped.
pub(crate) fn asprs(c: u8) -> Option<u8> {
    match c {
        7 | 18 => None,
        1..=6 | 9 | 17 => Some(c),
        _ => Some(1),
    }
}

/// The full-density cloud over `bbox` (+ [`lidar::BUFFER_M`]).
pub fn fetch_full(bbox: (f64, f64, f64, f64), proj: &Projection, cache_dir: &Path) -> Result<Cloud, String> {
    let (s, w, n, e) = lidar::buffered(bbox, lidar::BUFFER_M);
    let tiles = tiles_over((s, w, n, e), cache_dir)?;
    if tiles.is_empty() {
        return Err("no IGN LiDAR HD tile covers the square yet".into());
    }
    let aff = Affine::new(proj);
    let b = lidar::BUFFER_M;
    let (x0, y0, x1, y1) = (-b, -b, proj.size + b, proj.size + b);
    // The square's Lambert-93 box, to reject most of a tile's points before the affine inverse.
    let corners = [aff.to_l93(x0, y0), aff.to_l93(x1, y0), aff.to_l93(x0, y1), aff.to_l93(x1, y1)];
    let (e0, e1) = corners.iter().fold((f64::MAX, f64::MIN), |(a, z), c| (a.min(c.0), z.max(c.0)));
    let (n0, n1) = corners.iter().fold((f64::MAX, f64::MIN), |(a, z), c| (a.min(c.1), z.max(c.1)));
    let mut pts: Vec<Point> = Vec::new();
    let mut dates: Vec<String> = Vec::new();
    for t in &tiles {
        let name = t.url.rsplit('/').next().unwrap_or("tile.copc.laz");
        let path = lidar::raw_dir(cache_dir).join("ign").join(name);
        let bytes = net::cached(&path, || net::get_retry(&t.url, 900, 3))?;
        lidar::decode_las_each(&bytes, &mut |r| {
            if r.x < e0 || r.x > e1 || r.y < n0 || r.y > n1 {
                return;
            }
            let Some(class) = asprs(r.class) else { return };
            let (x, y) = aff.to_map(r.x, r.y);
            if x < x0 || x > x1 || y < y0 || y > y1 {
                return;
            }
            pts.push(Point { x: x as f32, y: y as f32, z: r.z as f32, class, ret: r.ret.max(1), nret: r.nret.max(r.ret).max(1) });
        })?;
        if !t.date.is_empty() {
            dates.push(t.date.clone());
        }
    }
    if pts.is_empty() {
        return Err("IGN LiDAR HD tiles hold no points over the square".into());
    }
    dates.sort();
    dates.dedup();
    let year = dates.first().and_then(|d| d.get(..4)).and_then(|y| y.parse().ok()).unwrap_or(0);
    let date = match (dates.first(), dates.last()) {
        (Some(a), Some(z)) if a != z => format!("{a}/{z}"),
        (Some(a), _) => a.clone(),
        _ => String::new(),
    };
    let raw_points = pts.len() as u64;
    let mut c = Cloud { points: pts, size: proj.size, work_unit: "IGN_LiDAR_HD".into(), year, date, raw_points, raster: false };
    lidar::canonical_pub(&mut c.points);
    Ok(c)
}

/// The compact cloud for `bbox` from `cache_dir`, or fetched, thinned to the 3DEP budget and saved there.
pub fn fetch_cached(bbox: (f64, f64, f64, f64), proj: &Projection, cache_dir: &Path) -> Result<Cloud, String> {
    let dir = cache_dir.join("ign_lidar");
    let (bin, _) = lidar::fixture_paths(&dir, bbox);
    if bin.exists() {
        return lidar::load_fixture(&bin);
    }
    let full = fetch_full(bbox, proj, cache_dir)?;
    let c = lidar::thin_to(&full, lidar::budget_for(proj.size));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    lidar::save_fixture(&c, &dir, bbox, None)?;
    Ok(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn map_and_lambert93_round_trip_within_a_centimetre() {
        let proj = Projection::with_size(44.854959, -0.541065, 300.0);
        let a = Affine::new(&proj);
        for (x, y) in [(0.0, 0.0), (150.0, 150.0), (300.0, 17.0), (42.5, 288.0)] {
            let (e, n) = a.to_l93(x, y);
            let (x2, y2) = a.to_map(e, n);
            assert!((x - x2).abs() < 0.01 && (y - y2).abs() < 0.01, "({x},{y}) -> ({x2},{y2})");
            // Against the exact projection of the point.
            let (lat, lon) = proj.unproject(x, y);
            let (e2, n2) = crate::extra_sources::lambert93(lat, lon);
            assert!((e - e2).abs() < 0.05 && (n - n2).abs() < 0.05, "affine off by ({}, {})", e - e2, n - n2);
        }
    }

    #[test]
    fn ign_classes_map_to_asprs() {
        assert_eq!(asprs(2), Some(2));
        assert_eq!(asprs(6), Some(6));
        assert_eq!(asprs(66), Some(1));
        assert_eq!(asprs(7), None);
    }
}
