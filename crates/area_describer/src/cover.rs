use crate::build::Projection;
use crate::{elevation, net};
use area::{LeafType, Vec2};
use std::path::Path;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Unknown,
    Building,
    Paved,
    Gravel,
    Soil,
    Water,
    Pool,
    Lawn,
    Shrub,
    Broadleaf,
    Conifer,
}

pub struct Cover {
    n: usize,
    size: f64,
    of: Vec<Kind>,
    pub complete: bool,
    pub title: &'static str,
}

impl Cover {
    pub fn at(&self, x: f64, y: f64) -> Kind {
        let cell = self.size / self.n as f64;
        if x < 0.0 || y < 0.0 || x >= self.size || y >= self.size {
            return Kind::Unknown;
        }
        let (c, r) = ((x / cell) as usize, ((self.size - y) / cell) as usize);
        self.of[r.min(self.n - 1) * self.n + c.min(self.n - 1)]
    }

    pub fn leaf(&self, p: Vec2) -> Option<LeafType> {
        let around = (0..9).map(|k| self.at((p.x + (k % 3) as f32 - 1.0) as f64, (p.y + (k / 3) as f32 - 1.0) as f64));
        let (mut broad, mut needle) = (0, 0);
        for k in around {
            broad += (k == Kind::Broadleaf) as i32;
            needle += (k == Kind::Conifer) as i32;
        }
        match broad - needle {
            5.. => Some(LeafType::Broadleaved),
            ..=-5 => Some(LeafType::Needleleaved),
            _ => None,
        }
    }
}

const CLASSES: &[([i32; 3], Kind)] = &[
    ([206, 112, 121], Kind::Building),
    ([185, 226, 212], Kind::Building),
    ([166, 170, 183], Kind::Paved),
    ([152, 119, 82], Kind::Gravel),
    ([187, 176, 150], Kind::Soil),
    ([208, 163, 73], Kind::Soil),
    ([51, 117, 161], Kind::Water),
    ([98, 208, 255], Kind::Pool),
    ([18, 100, 33], Kind::Conifer),
    ([76, 145, 41], Kind::Broadleaf),
    ([181, 195, 53], Kind::Shrub),
    ([176, 130, 144], Kind::Shrub),
    ([140, 215, 106], Kind::Lawn),
    ([222, 207, 85], Kind::Lawn),
];

fn cosia(proj: &Projection, cache: &Path) -> Result<Cover, String> {
    let (s, w, n, e) = proj.bbox();
    let px = (proj.size / 0.4).round() as usize;
    let url = format!("https://data.geopf.fr/wms-r/wms?SERVICE=WMS&VERSION=1.3.0&REQUEST=GetMap&STYLES=&CRS=EPSG:4326&BBOX={s:.7},{w:.7},{n:.7},{e:.7}&WIDTH={px}&HEIGHT={px}&LAYERS=IGNF_COSIA_2024-2026&FORMAT=image/png");
    let bytes = net::cached(&cache.join(format!("cosia_{s:.5}_{w:.5}_{n:.5}_{e:.5}.png")), || {
        let b = net::get_retry(&url, 120, 3)?;
        if b.starts_with(b"\x89PNG") { Ok(b) } else { Err("CoSIA: not a PNG".into()) }
    })?;
    let mut decoder = png::Decoder::new(std::io::Cursor::new(&bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().map_err(|e| e.to_string())?;
    let mut buf = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).map_err(|e| e.to_string())?;
    let channels = info.color_type.samples();
    if channels < 3 || (info.width as usize, info.height as usize) != (px, px) {
        return Err("CoSIA: unexpected image layout".into());
    }
    let of: Vec<Kind> = buf[..info.buffer_size()].chunks_exact(channels).map(|p| {
        let near = CLASSES.iter().map(|(c, k)| (c.iter().zip(p).map(|(a, b)| (a - *b as i32).abs()).sum::<i32>(), *k)).min_by_key(|v| v.0);
        near.filter(|v| v.0 <= 24).map_or(Kind::Unknown, |v| v.1)
    }).collect();
    let known = of.iter().filter(|k| **k != Kind::Unknown).count();
    if known * 2 < of.len() {
        return Err("CoSIA: no cover over the square".into());
    }
    Ok(Cover { n: px, size: proj.size, of, complete: true, title: "ground cover from CoSIA, IGN (Licence Ouverte 2.0)" })
}

fn ccap(proj: &Projection, cache: &Path) -> Result<Cover, String> {
    let (s, w, n, e) = proj.bbox();
    let px = proj.size.round() as usize;
    let get = |layer: &str| {
        let width = elevation::degree_width((s, w, n, e), px);
        let url = format!("https://imagery.coast.noaa.gov/arcgis/rest/services/Landcover/CCAP_High_Resolution_{layer}/ImageServer/exportImage?bbox={w:.7},{s:.7},{e:.7},{n:.7}&bboxSR=4326&imageSR=4326&size={width},{px}&format=tiff&pixelType=U8&interpolation=RSP_NearestNeighbor&f=image");
        net::cached(&cache.join(format!("ccap_{layer}_{s:.5}_{w:.5}_{n:.5}_{e:.5}.tif")), || net::get_retry(&url, 60, 2)).and_then(|b| elevation::decode_tiff(&b))
    };
    let paved = get("Impervious")?;
    if paved.v.iter().filter(|v| **v == 1.0).count() * 50 < paved.v.len() {
        return Err("C-CAP: no high-resolution cover here".into());
    }
    let of = (0..px * px).map(|i| {
        let (r, c) = (i / px, i % px);
        let k = (r * paved.h / px).min(paved.h - 1) * paved.w + (c * paved.w / px).min(paved.w - 1);
        if paved.v[k] == 1.0 { Kind::Paved } else { Kind::Unknown }
    }).collect();
    Ok(Cover { n: px, size: proj.size, of, complete: false, title: "impervious cover from NOAA C-CAP high-resolution land cover (US public domain)" })
}

pub fn fetch(lat: f64, lon: f64, proj: &Projection, cache: &Path) -> Result<Cover, String> {
    if crate::fr_buildings::covers(lat, lon) {
        cosia(proj, cache)
    } else if crate::gather::in_us(lat, lon) {
        ccap(proj, cache)
    } else {
        Err("no cover raster is read here".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cover_is_read_north_up_and_a_crown_needs_a_clear_majority() {
        let mut of = vec![Kind::Lawn; 100];
        of[0] = Kind::Paved;
        let c = Cover { n: 10, size: 10.0, of, complete: true, title: "" };
        assert_eq!((c.at(0.5, 9.5), c.at(0.5, 0.5), c.at(-1.0, 0.5)), (Kind::Paved, Kind::Lawn, Kind::Unknown));
        let mixed = Cover { n: 10, size: 10.0, of: (0..100).map(|i| if i % 10 < 5 { Kind::Conifer } else { Kind::Broadleaf }).collect(), complete: true, title: "" };
        assert_eq!((mixed.leaf(Vec2::new(2.5, 5.5)), mixed.leaf(Vec2::new(5.2, 5.5)), mixed.leaf(Vec2::new(8.0, 5.5))), (Some(LeafType::Needleleaved), None, Some(LeafType::Broadleaved)));
    }
}
