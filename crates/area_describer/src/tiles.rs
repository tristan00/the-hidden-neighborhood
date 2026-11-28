
use std::path::{Path, PathBuf};
use std::process::Command;

pub const TILE_PX: f64 = 256.0;
pub const USER_AGENT: &str = "urban-life-mapgen/0.1";
const EQUATOR_M_PER_PX: f64 = 156_543.033_928_041;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub zoom: u32,
    pub x0: u32,
    pub y0: u32,
    pub n: u32,
}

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

pub fn metres_per_px(lat: f64, zoom: u32) -> f64 {
    EQUATOR_M_PER_PX * lat.to_radians().cos() / (1u64 << zoom) as f64
}

pub const CITY_ZOOM: u32 = 16;
pub const CITY_TILES: u32 = 4;

impl View {
    pub fn city(lat: f64, lon: f64) -> View {
        View::around(lat, lon, CITY_ZOOM, CITY_TILES)
    }

    pub fn around(lat: f64, lon: f64, zoom: u32, n: u32) -> View {
        let (x, y) = world_px(lat, lon, zoom);
        let top = |v: f64| ((v / TILE_PX - n as f64 / 2.0).round().max(0.0)) as u32;
        View { zoom, x0: top(x), y0: top(y), n }
    }

    pub fn size_px(&self) -> f64 {
        self.n as f64 * TILE_PX
    }

    pub fn px_of(&self, lat: f64, lon: f64) -> (f64, f64) {
        let (x, y) = world_px(lat, lon, self.zoom);
        (x - self.x0 as f64 * TILE_PX, y - self.y0 as f64 * TILE_PX)
    }

    pub fn latlon_of(&self, px: f64, py: f64) -> (f64, f64) {
        latlon_of_world_px(px + self.x0 as f64 * TILE_PX, py + self.y0 as f64 * TILE_PX, self.zoom)
    }

    pub fn bbox(&self) -> (f64, f64, f64, f64) {
        let (n, w) = self.latlon_of(0.0, 0.0);
        let (s, e) = self.latlon_of(self.size_px(), self.size_px());
        (s, w, n, e)
    }

    pub fn tiles(&self) -> Vec<(u32, u32)> {
        (0..self.n).flat_map(|r| (0..self.n).map(move |c| (self.x0 + c, self.y0 + r))).collect()
    }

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
