mod ept;
mod features;
mod grid;
mod las;
mod roofs;
mod tiled;

use crate::scene::Vec2;

pub use ept::{budget_for, fetch, thin_to};
pub use features::{fences, poles, retaining_walls, trees};
pub use grid::{height_stats, Grids};
pub use las::{decode_las_each, gps_date};
pub use roofs::{register, registration, roof_of, storeys_from_eave_cut, RoofFit, RoofShape};
pub use tiled::{asprs_ground_only, asprs_standard, CloudBuilder};

pub const BUFFER_M: f64 = 10.0;
pub const CELL: f32 = 0.5;
const ATTRIBUTION: &str = "USGS 3DEP LiDAR, public domain";

pub mod class {
    pub const UNCLASSIFIED: u8 = 1;
    pub const GROUND: u8 = 2;
    pub const LOW_VEG: u8 = 3;
    pub const MED_VEG: u8 = 4;
    pub const HIGH_VEG: u8 = 5;
    pub const BUILDING: u8 = 6;
    pub const LOW_NOISE: u8 = 7;
    pub const BRIDGE: u8 = 17;
    pub const HIGH_NOISE: u8 = 18;
    pub fn is_noise(c: u8) -> bool {
        c == LOW_NOISE || c == HIGH_NOISE
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub class: u8,
    pub ret: u8,
    pub nret: u8,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Cloud {
    pub points: Vec<Point>,
    pub size: f64,
    pub work_unit: String,
    pub year: u32,
    pub date: String,
    pub raw_points: u64,
    pub raster: bool,
}

impl Cloud {
    pub fn attribution(&self) -> &'static str {
        if let Some(p) = crate::elevation::providers().iter().find(|p| p.name == self.work_unit) {
            return p.attribution.as_str();
        }
        match self.work_unit.as_str() {
            "IGN_LiDAR_HD" => "IGN LiDAR HD (Licence Ouverte 2.0)",
            "swissSURFACE3D" => "swissSURFACE3D, swisstopo (Open Government Data)",
            "NRW_3D_Messdaten" => "3D-Messdaten, Geobasis NRW (dl-de/zero-2-0)",
            "Bavaria_DOM20_DGM1" => "DOM20/DGM1, Bayerische Vermessungsverwaltung (CC BY 4.0)",
            "Scottish_Public_Sector_LiDAR" => "Scottish Public Sector LiDAR (Open Government Licence v3)",
            "AHN5" => "AHN5 point cloud via GeoTiles.nl (CC0)",
            "Welsh_Government_LiDAR" => "Welsh Government LiDAR 2020-23 (Open Government Licence v3)",
            "Saxony_DOM1_DGM1" => "DOM1 and DGM1, Landesamt fuer Geobasisinformation Sachsen (dl-de/by-2-0)",
            "EA_National_LIDAR" => "Environment Agency National LIDAR Programme (Open Government Licence v3; OSGB36/ODN)",
            "AWS_Terrarium_DEM" => "Mapzen / AWS Terrain Tiles global DEM (public domain / open data)",
            "Copernicus_GLO30_DEM" => "Copernicus DEM GLO-30 (ESA / Airbus, open licence)",
            _ => ATTRIBUTION,
        }
    }

    pub fn has_surface(&self) -> bool {
        self.points.iter().any(|p| p.class != class::GROUND)
    }

    pub fn translate(&mut self, d: Vec2) {
        for p in &mut self.points {
            p.x += d.x;
            p.y += d.y;
        }
    }
}

pub fn buffered((s, w, n, e): (f64, f64, f64, f64), m: f64) -> (f64, f64, f64, f64) {
    let dlat = m / 111_320.0;
    let dlon = m / (111_320.0 * ((s + n) / 2.0).to_radians().cos());
    (s - dlat, w - dlon, n + dlat, e + dlon)
}

pub fn canonical(points: &mut [Point]) {
    points.sort_by(|a, b| {
        let ka = ((a.y / 2.56).floor() as i32, (a.x / 2.56).floor() as i32);
        let kb = ((b.y / 2.56).floor() as i32, (b.x / 2.56).floor() as i32);
        ka.cmp(&kb)
            .then(a.x.total_cmp(&b.x))
            .then(a.y.total_cmp(&b.y))
            .then(a.z.total_cmp(&b.z))
            .then((a.class, a.ret, a.nret).cmp(&(b.class, b.ret, b.nret)))
    });
}

pub(super) fn mix(mut v: u64) -> u64 {
    v = (v ^ (v >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    v = (v ^ (v >> 27)).wrapping_mul(0x94d049bb133111eb);
    v ^ (v >> 31)
}
