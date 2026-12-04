
use crate::net;
use crate::scene::Vec2;
use serde_json::Value;

pub const STAC: &str = "https://planetarycomputer.microsoft.com/api/stac/v1/search";
pub const CROP: &str = "https://planetarycomputer.microsoft.com/api/data/v1/item/bbox";
pub const USDA_NAIP: &str = "https://apps.geo.fpac.usda.gov/geo-imagery/rest/services/naip/conus_naip/ImageServer";
pub const MAX_PX: usize = 2400;

#[derive(Clone, Debug)]
pub struct Aerial {
    pub w: usize,
    pub h: usize,
    pub size: f64,
    pub rgb: Vec<u8>,
    pub nir: Vec<u8>,
    pub date: String,
    pub items: String,
}

impl Aerial {
    pub fn m_per_px(&self) -> f64 {
        self.size / self.w as f64
    }
    pub fn m_per_px_y(&self) -> f64 {
        self.size / self.h as f64
    }
    pub fn px(&self, x: f64, y: f64) -> Option<(usize, usize)> {
        let (c, r) = (x / self.size * self.w as f64, (1.0 - y / self.size) * self.h as f64);
        (c >= 0.0 && r >= 0.0 && (c as usize) < self.w && (r as usize) < self.h).then_some((c as usize, r as usize))
    }
    pub fn at(&self, c: usize, r: usize) -> Vec2 {
        Vec2::new(((c as f64 + 0.5) / self.w as f64 * self.size) as f32, ((1.0 - (r as f64 + 0.5) / self.h as f64) * self.size) as f32)
    }
    pub fn rgb_at(&self, c: usize, r: usize) -> [u8; 3] {
        let i = (r * self.w + c) * 3;
        [self.rgb[i], self.rgb[i + 1], self.rgb[i + 2]]
    }
    pub fn has_nir(&self) -> bool {
        self.nir.iter().any(|&v| v != 0)
    }

    pub fn from_jpegs(size: f64, rgb_jpg: &[u8], nir_jpg: Option<&[u8]>, date: &str, items: &str) -> Result<Aerial, String> {
        let (w, h, rgb) = decode(rgb_jpg, 3)?;
        let nir = match nir_jpg {
            Some(b) => {
                let (nw, nh, n) = decode(b, 1)?;
                if (nw, nh) != (w, h) {
                    return Err(format!("near-infrared crop is {nw}x{nh}, colour is {w}x{h}"));
                }
                n
            }
            None => vec![0; w * h],
        };
        Ok(Aerial { w, h, size, rgb, nir, date: date.into(), items: items.into() })
    }
}

pub(crate) fn decode(bytes: &[u8], channels: usize) -> Result<(usize, usize, Vec<u8>), String> {
    let mut d = jpeg_decoder::Decoder::new(bytes);
    let px = d.decode().map_err(|e| format!("jpeg: {e}"))?;
    let info = d.info().ok_or("jpeg: no header")?;
    let (w, h) = (info.width as usize, info.height as usize);
    let have = match info.pixel_format {
        jpeg_decoder::PixelFormat::L8 => 1,
        jpeg_decoder::PixelFormat::RGB24 => 3,
        f => return Err(format!("jpeg: unsupported pixel format {f:?}")),
    };
    let out = match (have, channels) {
        (a, b) if a == b => px,
        (3, 1) => px.as_chunks::<3>().0.iter().map(|p| p[0]).collect(),
        (1, 3) => px.iter().flat_map(|&v| [v, v, v]).collect(),
        _ => unreachable!(),
    };
    Ok((w, h, out))
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub id: String,
    pub date: String,
    pub gsd: f64,
}

pub fn search(http: &net::HttpClient, bbox: (f64, f64, f64, f64)) -> Result<Vec<Item>, String> {
    let (s, w, n, e) = bbox;
    let url = format!("{STAC}?collections=naip&bbox={w:.6},{s:.6},{e:.6},{n:.6}&limit=100");
    let body = http.get_retry(&url, 60, 3)?;
    parse_search(&String::from_utf8_lossy(&body))
}

pub fn parse_search(text: &str) -> Result<Vec<Item>, String> {
    let j: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let mut v: Vec<Item> = j
        .get("features")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice)
        .iter()
        .filter_map(|f| {
            let p = f.get("properties")?;
            Some(Item {
                id: f.get("id")?.as_str()?.to_string(),
                date: p.get("datetime")?.as_str()?.chars().take(10).collect(),
                gsd: p.get("gsd").and_then(Value::as_f64).unwrap_or(0.6),
            })
        })
        .collect();
    v.sort_by(|a, b| b.date.cmp(&a.date).then(a.id.cmp(&b.id)));
    Ok(v)
}

fn crop_url(item: &str, (s, w, n, e): (f64, f64, f64, f64), px: usize, bands: &str) -> String {
    format!(
        "{CROP}/{w:.7},{s:.7},{e:.7},{n:.7}/{px}x{px}.jpg?collection=naip&item={}&assets=image&asset_bidx={}",
        net::enc(item),
        net::enc(&format!("image|{bands}"))
    )
}

#[derive(Clone, Debug, PartialEq)]
pub struct UsdaTile {
    pub id: i64,
    pub year: i64,
    pub date: String,
    pub name: String,
}

pub fn usda_tiles(http: &net::HttpClient, bbox: (f64, f64, f64, f64)) -> Result<Vec<UsdaTile>, String> {
    let rows = crate::layers::arcgis_attributes(http, &format!("{USDA_NAIP}/query"), bbox, "year_ts IS NOT NULL", "OBJECTID,Name,year_ts,QQDATE", 1000)?;
    Ok(collect_usda_tiles(&rows))
}

fn collect_usda_tiles(rows: &[Value]) -> Vec<UsdaTile> {
    let mut v: Vec<UsdaTile> = rows
        .iter()
        .filter_map(|a| {
            let ms = a.get("QQDATE").and_then(Value::as_f64)?;
            Some(UsdaTile {
                id: a.get("OBJECTID")?.as_f64()? as i64,
                year: a.get("year_ts")?.as_f64()? as i64,
                date: crate::util::unix_ymd(ms / 1000.0),
                name: a.get("Name").and_then(Value::as_str).unwrap_or("").to_string(),
            })
        })
        .collect();
    v.sort_by(|a, b| b.year.cmp(&a.year).then(b.date.cmp(&a.date)).then(a.id.cmp(&b.id)));
    v
}

pub fn usda_gsd(name: &str) -> f64 {
    name.split('_').nth(4).and_then(|t| t.parse::<f64>().ok()).filter(|v| (10.0..=200.0).contains(v)).map_or(0.6, |v| v / 100.0)
}

fn usda_export_url((s, w, n, e): (f64, f64, f64, f64), px: usize, bands: &str, ids: &[i64]) -> String {
    let rule = format!(
        "{{\"mosaicMethod\":\"esriMosaicLockRaster\",\"lockRasterIds\":[{}]}}",
        ids.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(",")
    );
    format!(
        "{USDA_NAIP}/exportImage?bbox={w:.7},{s:.7},{e:.7},{n:.7}&bboxSR=4326&imageSR=4326&size={},{px}&format=jpg&compressionQuality=92&bandIds={bands}&interpolation=RSP_BilinearInterpolation&mosaicRule={}&f=image",
        crate::elevation::degree_width((s, w, n, e), px),
        net::enc(&rule)
    )
}

fn fetch_usda(http: &net::HttpClient, bbox: (f64, f64, f64, f64), size: f64, tiles: &[UsdaTile]) -> Result<Aerial, String> {
    let newest = tiles.first().ok_or("USDA NAIP: no tile over the square")?;
    let same: Vec<&UsdaTile> = tiles.iter().filter(|t| t.year == newest.year).collect();
    let ids: Vec<i64> = same.iter().map(|t| t.id).collect();
    let gsd = same.iter().map(|t| usda_gsd(&t.name)).fold(f64::MAX, f64::min);
    let px = ((size / gsd).round() as usize).clamp(64, MAX_PX);
    let square = |bytes: &[u8], ch: usize| -> Result<Vec<u8>, String> {
        let (w, h, v) = decode(bytes, ch)?;
        Ok(crate::imagery::resample(&v, w, h, ch, px))
    };
    let rgb = square(&http.get_retry(&usda_export_url(bbox, px, "0,1,2", &ids), 120, 3)?, 3)?;
    let nir = square(&http.get_retry(&usda_export_url(bbox, px, "3", &ids), 120, 3)?, 1)?;
    let date = same.iter().map(|t| t.date.as_str()).max().unwrap_or("").to_string();
    let items = format!("usda_naip:{}", same.iter().map(|t| t.name.as_str()).collect::<Vec<_>>().join(","));
    let a = Aerial { w: px, h: px, size, rgb, nir, date, items };
    if nodata_share(&a) > 0.02 {
        return Err(format!("USDA NAIP crop is {:.0} % empty", nodata_share(&a) * 100.0));
    }
    Ok(a)
}

pub fn fetch(http: &net::HttpClient, bbox: (f64, f64, f64, f64), size: f64) -> Result<Aerial, String> {
    match usda_tiles(http, bbox).and_then(|t| fetch_usda(http, bbox, size, &t)) {
        Ok(a) => return Ok(a),
        Err(e) => eprintln!("USDA NAIP: {e}; using Planetary Computer"),
    }
    let items = search(http, bbox)?;
    let newest = items.first().ok_or("no NAIP imagery covers this place")?;
    let year = &newest.date[..4];
    let same_year: Vec<&Item> = items.iter().filter(|i| i.date.starts_with(year)).collect();
    let gsd = same_year.iter().map(|i| i.gsd).fold(f64::MAX, f64::min);
    let px = ((size / gsd).round() as usize).clamp(64, MAX_PX);
    let mut out: Option<Aerial> = None;
    let mut used = Vec::new();
    for it in &same_year {
        let rgb = http.get_retry(&crop_url(&it.id, bbox, px, "1,2,3"), 120, 3)?;
        let nir = http.get_retry(&crop_url(&it.id, bbox, px, "4"), 120, 3)?;
        let a = Aerial::from_jpegs(size, &rgb, Some(&nir), &it.date, &it.id)?;
        used.push(it.id.clone());
        out = Some(match out {
            None => a,
            Some(mut base) => {
                overlay(&mut base, &a);
                base
            }
        });
        if out.as_ref().is_some_and(|o| nodata_share(o) < 0.001) {
            break;
        }
    }
    let a = out.ok_or("no NAIP crop")?;
    Ok(Aerial { items: used.join(","), ..a })
}

pub fn nodata_share(a: &Aerial) -> f64 {
    a.rgb.as_chunks::<3>().0.iter().filter(|p| p[0] < 3 && p[1] < 3 && p[2] < 3).count() as f64 / (a.w * a.h).max(1) as f64
}

fn overlay(base: &mut Aerial, top: &Aerial) {
    if (base.w, base.h) != (top.w, top.h) {
        return;
    }
    for i in 0..base.w * base.h {
        let b = &base.rgb[i * 3..i * 3 + 3];
        if b.iter().all(|&v| v < 3) {
            base.rgb[i * 3..i * 3 + 3].copy_from_slice(&top.rgb[i * 3..i * 3 + 3]);
            base.nir[i] = top.nir[i];
        }
    }
}
