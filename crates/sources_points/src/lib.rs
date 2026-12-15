pub mod copc;
pub mod ept;
pub mod las_tiles;
mod sheets;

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
