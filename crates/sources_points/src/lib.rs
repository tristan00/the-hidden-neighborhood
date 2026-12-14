//! Lidar point clouds: Entwine Point Tiles, cloud-optimised point clouds and tiled LAS/LAZ
//! downloads, rasterised over the place by a runner script.

pub mod copc;
pub mod ept;
pub mod las_tiles;
mod sheets;

/// how far beyond the square the lidar is fetched (defs/raster.toml [fetch]), so what stands on the
/// square's edge is measured whole (SRC4)
pub fn buffer_m() -> anyhow::Result<f64> {
    #[derive(serde::Deserialize)]
    struct Fetch {
        buffer_m: f64,
    }
    #[derive(serde::Deserialize)]
    struct Def {
        fetch: Fetch,
    }
    Ok(map::defs::load::<Def>("raster")?.fetch.buffer_m)
}
