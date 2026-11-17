//! OpenStreetMap raster tiles for the menu's city map: web-mercator maths and a cached fetch.
//!
//! Tile policy (operations.osmfoundation.org/policies/tiles): identifying User-Agent, every tile is
//! cached on disk and never fetched twice, and a view is a handful of tiles (see [`View`]).
//! The tiles live in `<cache>/tiles/<zoom>/<x>/<y>.png`; a committed copy of that folder is the
//! offline fixture the menu checks use.

use std::path::{Path, PathBuf};
use std::process::Command;

pub const TILE_PX: f64 = 256.0;
pub const USER_AGENT: &str = "pest-heist-mapgen/0.1";
/// Ground metres per pixel at the equator at zoom 0.
const EQUATOR_M_PER_PX: f64 = 156_543.033_928_041;

/// A square block of `n` x `n` tiles; pixels are measured from its top-left corner at native size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub zoom: u32,
    pub x0: u32,
    pub y0: u32,
    pub n: u32,
}

/// Position of a coordinate on the whole zoom-level world image, in native pixels.
pub fn world_px(lat: f64, lon: f64, zoom: u32) -> (f64, f64) {
    let world = TILE_PX * (1u64 << zoom) as f64;
    let x = (lon + 180.0) / 360.0 * world;
    let lat_r = lat.to_radians();
    let y = (1.0 - (lat_r.tan() + 1.0 / lat_r.cos()).ln() / std::f64::consts::PI) / 2.0 * world;
    (x, y)
}

pub fn latlon_of_world_px(x: f64, y: f64, zoom: u32) -> (f64, f64) {
    let world = TILE_PX * (1u64 << zoom) as f64;
    let lon = x / world * 360.0 - 180.0;
    let lat = (std::f64::consts::PI * (1.0 - 2.0 * y / world)).sinh().atan().to_degrees();
    (lat, lon)
}

/// Ground metres per native pixel at a latitude.
pub fn metres_per_px(lat: f64, zoom: u32) -> f64 {
    EQUATOR_M_PER_PX * lat.to_radians().cos() / (1u64 << zoom) as f64
}

/// The city map the menu shows: 4 x 4 tiles at zoom 16 (about 1.8 km across at mid latitudes, 1.4 px per
/// metre at 256 px per tile), so an 800 m box fits with room to move it a few hundred metres.
pub const CITY_ZOOM: u32 = 16;
pub const CITY_TILES: u32 = 4;

impl View {
    pub fn city(lat: f64, lon: f64) -> View {
        View::around(lat, lon, CITY_ZOOM, CITY_TILES)
    }

    /// The `n` x `n` block of tiles centred (to within half a tile) on a coordinate.
    pub fn around(lat: f64, lon: f64, zoom: u32, n: u32) -> View {
        let (x, y) = world_px(lat, lon, zoom);
        let top = |v: f64| ((v / TILE_PX - n as f64 / 2.0).round().max(0.0)) as u32;
        View { zoom, x0: top(x), y0: top(y), n }
    }

    pub fn size_px(&self) -> f64 {
        self.n as f64 * TILE_PX
    }

    /// Native pixels from the view's top-left corner.
    pub fn px_of(&self, lat: f64, lon: f64) -> (f64, f64) {
        let (x, y) = world_px(lat, lon, self.zoom);
        (x - self.x0 as f64 * TILE_PX, y - self.y0 as f64 * TILE_PX)
    }

    pub fn latlon_of(&self, px: f64, py: f64) -> (f64, f64) {
        latlon_of_world_px(px + self.x0 as f64 * TILE_PX, py + self.y0 as f64 * TILE_PX, self.zoom)
    }

    /// (south, west, north, east) of the whole view, degrees.
    pub fn bbox(&self) -> (f64, f64, f64, f64) {
        let (n, w) = self.latlon_of(0.0, 0.0);
        let (s, e) = self.latlon_of(self.size_px(), self.size_px());
        (s, w, n, e)
    }

    /// Tile coordinates, row by row from the top-left.
    pub fn tiles(&self) -> Vec<(u32, u32)> {
        (0..self.n).flat_map(|r| (0..self.n).map(move |c| (self.x0 + c, self.y0 + r))).collect()
    }

    /// Move a square box's centre the least distance that keeps the box (plus a few metres of margin)
    /// inside the view, so every box the menu allows lies on tiles and inside a saved area extract.
    pub fn clamp_centre(&self, lat: f64, lon: f64, size_m: f64) -> (f64, f64) {
        let half = (size_m / 2.0 + 8.0) / metres_per_px(lat, self.zoom);
        let (x, y) = self.px_of(lat, lon);
        let lim = |v: f64| if self.size_px() <= 2.0 * half { self.size_px() / 2.0 } else { v.clamp(half, self.size_px() - half) };
        self.latlon_of(lim(x), lim(y))
    }
}

pub fn tile_path(cache_dir: &Path, zoom: u32, x: u32, y: u32) -> PathBuf {
    cache_dir.join("tiles").join(zoom.to_string()).join(x.to_string()).join(format!("{y}.png"))
}

fn is_png(b: &[u8]) -> bool {
    b.starts_with(&[0x89, b'P', b'N', b'G'])
}

/// PNG bytes of one tile: from the cache, else downloaded once (then cached).
pub fn fetch_tile(cache_dir: &Path, zoom: u32, x: u32, y: u32) -> Result<Vec<u8>, String> {
    let path = tile_path(cache_dir, zoom, x, y);
    if let Ok(b) = std::fs::read(&path) {
        if is_png(&b) {
            return Ok(b);
        }
    }
    let url = format!("https://tile.openstreetmap.org/{zoom}/{x}/{y}.png");
    let out = Command::new("curl")
        .args(["-s", "-f", "--connect-timeout", "8", "-m", "30", "-A", USER_AGENT])
        .arg(&url)
        .output()
        .map_err(|e| format!("cannot run curl: {e}"))?;
    if !out.status.success() || !is_png(&out.stdout) {
        return Err(format!("tile {zoom}/{x}/{y} could not be fetched ({})", out.status));
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    std::fs::write(&path, &out.stdout).map_err(|e| e.to_string())?;
    Ok(out.stdout)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn world_pixels_round_trip() {
        let (x, y) = world_px(51.5, -0.12, 16);
        let (lat, lon) = latlon_of_world_px(x, y, 16);
        assert!((lat - 51.5).abs() < 1e-9 && (lon + 0.12).abs() < 1e-9);
        // London at zoom 16 is tile 32746 / 21794 (x = 32768 - 0.12/360*65536)
        assert_eq!(((x / TILE_PX) as u32, (y / TILE_PX) as u32), (32746, 21794));
    }

    #[test]
    fn scale_matches_the_known_figure() {
        assert!((metres_per_px(0.0, 0) - 156_543.03).abs() < 0.1);
        assert!((metres_per_px(60.0, 16) - 1.194).abs() < 0.01);
    }

    #[test]
    fn view_is_centred_and_clamps_the_box() {
        let v = View::around(43.55, -80.25, 16, 4);
        let (cx, cy) = v.px_of(43.55, -80.25);
        assert!((cx - 512.0).abs() <= 128.0 && (cy - 512.0).abs() <= 128.0);
        let (s, w, n, e) = v.bbox();
        assert!(s < 43.55 && n > 43.55 && w < -80.25 && e > -80.25);
        // far away: pulled back so the 800 m box fits inside the view
        let (la, lo) = v.clamp_centre(44.5, -79.0, 800.0);
        let b = crate::build::Projection::with_size(la, lo, 800.0).bbox();
        assert!(b.0 >= s && b.1 >= w && b.2 <= n && b.3 <= e, "{b:?} not inside {:?}", v.bbox());
        // an already fine centre is left alone
        let (la2, lo2) = v.clamp_centre(43.55, -80.25, 800.0);
        assert!((la2 - 43.55).abs() < 1e-9 && (lo2 + 80.25).abs() < 1e-9);
    }
}
