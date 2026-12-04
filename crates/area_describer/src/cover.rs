use crate::build::Projection;
use crate::elevation;
use crate::net::HttpClient;
use area::{LeafType, Vec2};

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
    pub coarse: bool,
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

fn cosia(http: &HttpClient, proj: &Projection) -> Result<Cover, String> {
    let px = (proj.size / 0.4).round() as usize;
    let url = crate::layers::wms_get_map_url("https://data.geopf.fr/wms-r/wms", "IGNF_COSIA_2024-2026", "", proj.bbox(), px, px, "image/png");
    let bytes = http.get_retry(&url, 120, 3)?;
    let (w, h, channels, buf) = crate::util::decode_png(&bytes).map_err(|e| format!("CoSIA: {e}"))?;
    if channels < 3 || (w, h) != (px, px) {
        return Err("CoSIA: unexpected image layout".into());
    }
    let of: Vec<Kind> = buf.chunks_exact(channels).map(|p| {
        let near = CLASSES.iter().map(|(c, k)| (c.iter().zip(p).map(|(a, b)| (a - *b as i32).abs()).sum::<i32>(), *k)).min_by_key(|v| v.0);
        near.filter(|v| v.0 <= 24).map_or(Kind::Unknown, |v| v.1)
    }).collect();
    let known = of.iter().filter(|k| **k != Kind::Unknown).count();
    if known * 2 < of.len() {
        return Err("CoSIA: no cover over the square".into());
    }
    Ok(Cover { n: px, size: proj.size, of, complete: true, coarse: false, title: "ground cover from CoSIA, IGN (Licence Ouverte 2.0)" })
}

fn ccap(http: &HttpClient, proj: &Projection) -> Result<Cover, String> {
    let (s, w, n, e) = proj.bbox();
    let px = proj.size.round() as usize;
    let get = |layer: &str| {
        let width = elevation::degree_width((s, w, n, e), px);
        let url = format!("https://imagery.coast.noaa.gov/arcgis/rest/services/Landcover/CCAP_High_Resolution_{layer}/ImageServer/exportImage?bbox={w:.7},{s:.7},{e:.7},{n:.7}&bboxSR=4326&imageSR=4326&size={width},{px}&format=tiff&pixelType=U8&interpolation=RSP_NearestNeighbor&f=image");
        http.get_retry(&url, 60, 2).and_then(|b| elevation::decode_tiff(&b))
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
    Ok(Cover { n: px, size: proj.size, of, complete: false, coarse: false, title: "impervious cover from NOAA C-CAP high-resolution land cover (US public domain)" })
}

fn worldcover_class(v: u8) -> Kind {
    match v {
        10 => Kind::Broadleaf,
        20 => Kind::Shrub,
        30 | 40 | 100 => Kind::Lawn,
        50 => Kind::Paved,
        60 => Kind::Soil,
        80 | 90 | 95 => Kind::Water,
        _ => Kind::Unknown,
    }
}

fn worldcover(http: &HttpClient, lat: f64, lon: f64, proj: &Projection) -> Result<Cover, String> {
    let la = (lat / 3.0).floor() as i32 * 3;
    let lo = (lon / 3.0).floor() as i32 * 3;
    let ns = if la >= 0 { 'N' } else { 'S' };
    let ew = if lo >= 0 { 'E' } else { 'W' };
    let url = format!(
        "https://esa-worldcover.s3.eu-central-1.amazonaws.com/v200/2021/map/ESA_WorldCover_10m_2021_v200_{ns}{:02}{ew}{:03}_Map.tif",
        la.abs(),
        lo.abs()
    );
    let cog = crate::cog::Cog::open(http, &url)?;
    let (s, w, n, e) = proj.bbox();
    let (c0, r0, ww, wh) = cog.window_bounds(w, n, e, s);
    let win = cog.read_window_u8(http, c0, r0, ww, wh)?;
    let side = (proj.size / 5.0).round().clamp(32.0, 256.0) as usize;
    let mut of = vec![Kind::Unknown; side * side];
    let mut known = 0usize;
    for r in 0..side {
        let la_p = n - (r as f64 + 0.5) / side as f64 * (n - s);
        for c in 0..side {
            let lo_p = w + (c as f64 + 0.5) / side as f64 * (e - w);
            let (px, py) = cog.pixel_of(lo_p, la_p);
            let (ix, iy) = ((px.floor() as isize - c0 as isize).clamp(0, ww as isize - 1) as usize, (py.floor() as isize - r0 as isize).clamp(0, wh as isize - 1) as usize);
            let k = worldcover_class(win[iy * ww + ix]);
            if k != Kind::Unknown { known += 1; }
            of[r * side + c] = k;
        }
    }
    if known * 4 < of.len() {
        return Err("ESA WorldCover: insufficient coverage in square".into());
    }
    Ok(Cover { n: side, size: proj.size, of, complete: false, coarse: true, title: "land cover from ESA WorldCover 10 m 2021 v200 (CC BY 4.0)" })
}

pub fn fetch(http: &HttpClient, lat: f64, lon: f64, proj: &Projection) -> Result<Cover, String> {
    if crate::fr_buildings::covers(lat, lon) {
        if let Ok(c) = cosia(http, proj) { return Ok(c); }
    } else if crate::export::in_us(lat, lon) {
        if let Ok(c) = ccap(http, proj) { return Ok(c); }
    }
    worldcover(http, lat, lon, proj)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cover_is_read_north_up_and_a_crown_needs_a_clear_majority() {
        let mut of = vec![Kind::Lawn; 100];
        of[0] = Kind::Paved;
        let c = Cover { n: 10, size: 10.0, of, complete: true, coarse: false, title: "" };
        assert_eq!((c.at(0.5, 9.5), c.at(0.5, 0.5), c.at(-1.0, 0.5)), (Kind::Paved, Kind::Lawn, Kind::Unknown));
        let mixed = Cover { n: 10, size: 10.0, of: (0..100).map(|i| if i % 10 < 5 { Kind::Conifer } else { Kind::Broadleaf }).collect(), complete: true, coarse: false, title: "" };
        assert_eq!((mixed.leaf(Vec2::new(2.5, 5.5)), mixed.leaf(Vec2::new(5.2, 5.5)), mixed.leaf(Vec2::new(8.0, 5.5))), (Some(LeafType::Needleleaved), None, Some(LeafType::Broadleaved)));
    }
}
