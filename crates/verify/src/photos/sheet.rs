use anyhow::{bail, Context, Result};
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

use image::ImageDecoder;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SampleDef {
    photos: usize,
    pub(crate) seed: u64,
    panel_width: u32,
    gap: u32,
    gap_grey: u8,
}

pub(crate) struct Rng(u64);

const SPLITMIX: (u64, u64, u64, [u32; 3]) = (0x9E37_79B9_7F4A_7C15, 0xBF58_476D_1CE4_E5B9, 0x94D0_49BB_1331_11EB, [30, 27, 31]);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed)
    }
    pub fn next(&mut self) -> u64 {
        let (inc, m1, m2, [s1, s2, s3]) = SPLITMIX;
        self.0 = self.0.wrapping_add(inc);
        let mut z = self.0;
        z = (z ^ (z >> s1)).wrapping_mul(m1);
        z = (z ^ (z >> s2)).wrapping_mul(m2);
        z ^ (z >> s3)
    }
    pub fn unit(&mut self) -> f64 {
        (self.next() >> (u64::BITS - f64::MANTISSA_DIGITS)) as f64 / (1u64 << f64::MANTISSA_DIGITS) as f64
    }
    pub fn range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.unit()
    }
    pub fn shuffle<T>(&mut self, v: &mut [T]) {
        for i in (1..v.len()).rev() {
            let j = (self.next() % (i as u64 + 1)) as usize;
            v.swap(i, j);
        }
    }
}

pub(crate) fn draw(photos: &[Value], n: usize, seed: u64) -> Vec<Value> {
    let mut by: std::collections::BTreeMap<String, Vec<Value>> = std::collections::BTreeMap::new();
    for p in photos {
        by.entry(format!("{}/{}", p["service"].as_str().unwrap_or(""), p["drive"].as_str().unwrap_or(""))).or_default().push(p.clone());
    }
    let mut rng = Rng::new(seed);
    let mut drives: Vec<Vec<Value>> = by.into_values().collect();
    for v in drives.iter_mut() {
        rng.shuffle(v);
    }
    rng.shuffle(&mut drives);
    let total: usize = drives.iter().map(Vec::len).sum();
    let mut out = vec![];
    let mut k = 0;
    while out.len() < n.min(total) {
        for v in &drives {
            if let (Some(x), true) = (v.get(k), out.len() < n) {
                out.push(x.clone());
            }
        }
        k += 1;
    }
    out
}

fn oriented_dimensions(path: &Path) -> Result<(u32, u32)> {
    let mut dec = image::ImageReader::open(path)
        .with_context(|| path.display().to_string())?
        .with_guessed_format()
        .with_context(|| path.display().to_string())?
        .into_decoder()
        .with_context(|| path.display().to_string())?;
    let (w, h) = dec.dimensions();
    let ori = dec.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
    Ok(match ori {
        image::metadata::Orientation::Rotate90
        | image::metadata::Orientation::Rotate270
        | image::metadata::Orientation::Rotate90FlipH
        | image::metadata::Orientation::Rotate270FlipH => (h, w),
        _ => (w, h),
    })
}

fn open_oriented(path: &Path) -> Result<image::RgbImage> {
    let mut dec = image::ImageReader::open(path)
        .with_context(|| path.display().to_string())?
        .with_guessed_format()
        .with_context(|| path.display().to_string())?
        .into_decoder()
        .with_context(|| path.display().to_string())?;
    let ori = dec.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut dyn_img = image::DynamicImage::from_decoder(dec).with_context(|| path.display().to_string())?;
    dyn_img.apply_orientation(ori);
    Ok(dyn_img.to_rgb8())
}

fn pose_when(p: &Value) -> Option<String> {
    let raw = p["time"].as_str()?.trim();
    if raw.is_empty() {
        return None;
    }
    if map::sun::parse_utc(raw).is_some() {
        return Some(raw.to_string());
    }
    let (d, rest) = raw.split_once([' ', 'T'])?;
    let norm = format!("{} {rest}", d.replace(':', "-"));
    map::sun::parse_utc(&norm).map(|_| norm)
}

fn infer_weather(panel: &Path, sky_rgb: Option<[u8; 3]>) -> Option<&'static str> {
    let sky_rgb = sky_rgb?;
    let img = image::open(panel).ok()?.to_rgb8();
    let (w, h3) = img.dimensions();
    let h = h3 / 3;
    if w == 0 || h == 0 {
        return None;
    }
    let mut all_sky = Vec::new();
    let mut unclipped = Vec::new();
    for y in 0..h {
        for x in 0..w {
            if img.get_pixel(x, y + h).0 == sky_rgb {
                let px = img.get_pixel(x, y).0;
                let max = px[0].max(px[1]).max(px[2]);
                let min = px[0].min(px[1]).min(px[2]);
                let sat = (max - min) as f64 / (max as f64).max(1.0);
                let abs_br = (px[2] as i16 - px[0] as i16).abs();
                all_sky.push((sat, abs_br));
                if max < 252 {
                    unclipped.push((sat, abs_br));
                }
            }
        }
    }
    if all_sky.len() < 100 {
        return None;
    }
    let mut sample = if unclipped.len() >= 60 { unclipped } else { all_sky };
    sample.sort_by(|a, b| a.0.total_cmp(&b.0));
    let n = sample.len();
    let med_sat = sample[n / 2].0;
    let q75_sat = sample[(n * 3) / 4].0;
    sample.sort_by_key(|a| a.1);
    let med_br = sample[n / 2].1;
    if med_sat <= 0.10 && q75_sat <= 0.16 && med_br <= 16 {
        Some("overcast")
    } else {
        None
    }
}

pub fn run(map_dir: &Path, out: &Path, label: &str) -> Result<PathBuf> {
    let d: super::Def = map::defs::load("photos")?;
    let s = &d.sample;
    let mut all = vec![];
    for svc in super::load_services(&d)? {
        let rp = map_dir.join("photos").join(&svc.id).join("report.json");
        let Ok(b) = std::fs::read(&rp) else { continue };
        let r: Value = serde_json::from_slice(&b)?;
        for p in r["photos"].as_array().cloned().unwrap_or_default() {
            let mut p = p;
            p["service"] = json!(svc.id);
            p["camera_height"] = json!(svc.camera_height);
            all.push(p);
        }
    }
    if all.is_empty() {
        bail!("no posed photos in {}/photos/*/report.json: run `mapmaker photos` first", map_dir.display());
    }
    let picked = draw(&all, s.photos, s.seed);
    let m: map::schema::Map = serde_json::from_slice(&std::fs::read(map_dir.join("map.json")).context("map.json")?)?;
    let clear = |q: [f64; 2]| {
        !m.buildings.iter().any(|b| {
            super::pose::inside_rings(&b.rings, q)
                || b.rings.iter().any(|r| r.iter().zip(r.iter().cycle().skip(1)).any(|(a, c)| super::pose::seg_dist(q, *a, *c) < 0.5))
        })
    };
    let work = out.join(format!("{label}_renders"));
    std::fs::create_dir_all(&work)?;
    let mut poses = vec![];
    let mut rows = vec![];
    for (k, p) in picked.iter().enumerate() {
        let img = PathBuf::from(p["img"].as_str().context("photo without an image path")?);
        let (w, h) = oriented_dimensions(&img)?;
        let pose = &p["pose"];
        let lo = pose["hfov"].as_f64().context("pose hfov")?;
        let hi = pose["hfov_hi"].as_f64().unwrap_or(lo);
        let hfov = (lo + hi) / 2.0;
        let vfov = 2.0 * ((hfov.to_radians() / 2.0).tan() * h as f64 / w as f64).atan().to_degrees();
        let render = work.join(format!("{k:02}_{}.png", p["id"].as_str().unwrap_or("")));
        let panel = map_dir.join("photos").join(p["service"].as_str().unwrap_or("")).join(format!("{}.png", p["id"].as_str().unwrap_or("")));
        let (mut cx, mut cy) = (p["x"].as_f64().unwrap_or(0.0), p["y"].as_f64().unwrap_or(0.0));
        if !clear([cx, cy]) {
            'nudge: for step in 1..=12 {
                let r = step as f64 * 0.5;
                for dir in 0..8 {
                    let ang = std::f64::consts::TAU * dir as f64 / 8.0;
                    let cand = [cx + r * ang.cos(), cy + r * ang.sin()];
                    if clear(cand) {
                        cx = cand[0];
                        cy = cand[1];
                        break 'nudge;
                    }
                }
            }
        }
        let mut entry = json!({"out": render, "cam": [cx, cy, pose["heading"], pose["pitch"], p["camera_height"]], "fov": vfov});
        if let Some(when) = pose_when(p) {
            entry["when"] = json!(when);
        }
        if let Some(weather) = infer_weather(&panel, d.colour.get(&d.scene.sky).copied()) {
            entry["weather"] = json!(weather);
        }
        poses.push(entry);
        rows.push((img, render.clone(), panel, w, h, p.clone(), hfov));
    }
    let exe = std::env::current_exe()?.with_file_name(format!("hidden_kingdom{}", std::env::consts::EXE_SUFFIX));
    let pw = s.panel_width;
    let ph = |w: u32, h: u32| (pw as u64 * h as u64 / w as u64) as u32;
    let mut shapes: Vec<u32> = rows.iter().map(|r| ph(r.3, r.4)).collect();
    shapes.sort();
    shapes.dedup();
    for (k, hh) in shapes.iter().enumerate() {
        let these: Vec<&Value> = poses.iter().zip(&rows).filter(|(_, r)| ph(r.3, r.4) == *hh).map(|(p, _)| p).collect();
        let list = work.join(format!("poses_{k}.json"));
        std::fs::write(&list, serde_json::to_string_pretty(&these)?)?;
        let st = std::process::Command::new(&exe).arg(map_dir).arg("--poses").arg(&list).arg("--size").arg(format!("{pw}x{hh}")).status().with_context(|| format!("running {}", exe.display()))?;
        if !st.success() {
            bail!("hidden_kingdom failed on {}", list.display());
        }
    }
    let g = s.gap;
    let height: u32 = rows.iter().map(|r| ph(r.3, r.4) + g).sum::<u32>() + g;
    let mut sheet = image::RgbImage::from_pixel(2 * pw + 3 * g, height, image::Rgb([s.gap_grey; 3]));
    let mut y = g;
    let mut index = vec![];
    let mut deltas = vec![];
    let mut deltas2000 = vec![];
    let mut b_ssims = vec![];
    let mut f_ssims = vec![];
    for (img, render, panel, w, h, p, hfov) in &rows {
        let hh = ph(*w, *h);
        let photo = image::imageops::resize(&open_oriented(img)?, pw, hh, image::imageops::FilterType::Triangle);
        let ren = image::imageops::resize(&image::open(render).with_context(|| render.display().to_string())?.to_rgb8(), pw, hh, image::imageops::FilterType::Triangle);
        image::imageops::replace(&mut sheet, &photo, g as i64, y as i64);
        image::imageops::replace(&mut sheet, &ren, (2 * g + pw) as i64, y as i64);
        let facade = super::colour::row(panel, render, &d.colour, &d.difference);
        if let Some(f) = facade.as_ref() {
            if let Some(de) = f["delta_e76"].as_f64() {
                deltas.push(de);
            }
            if let Some(de2k) = f["delta_e2000"].as_f64() {
                deltas2000.push(de2k);
            }
            if let Some(s) = f["building_ssim"].as_f64() {
                b_ssims.push(s);
            }
            if let Some(s) = f["frame_ssim"].as_f64() {
                f_ssims.push(s);
            }
        }
        index.push(json!({"facade_colour": facade, "row": index.len(), "y_px": y, "photo": p["id"], "service": p["service"], "drive": p["drive"], "time": p["time"], "x": p["x"], "y": p["y"], "pose": p["pose"], "drawn_hfov_deg": hfov, "camera_inside_map_geometry": p["inside"]}));
        y += hh + g;
    }
    let png = out.join(format!("{label}.png"));
    sheet.save(&png)?;
    std::fs::write(out.join(format!("{label}.json")), serde_json::to_string_pretty(&json!({
        "place": label, "map": map_dir, "drawn": rows.len(), "posed_photos": all.len(), "seed": s.seed,
        "how_drawn": "seeded random, an even draw across drives among every photo the check posed; never by agreement with the map",
        "columns": ["street photo", "the map rendered by mapview from the photo-only pose (roll not applied)"],
        "facade_delta_e76_median": super::quantile(&deltas, 0.5),
        "facade_delta_e2000_median": super::quantile(&deltas2000, 0.5),
        "facade_ssim_median": super::quantile(&b_ssims, 0.5),
        "frame_ssim_median": super::quantile(&f_ssims, 0.5),
        "facade_delta_e76_rows": deltas.len(),
        "facade_colour": "where photo and map both show a building: the photo's and the render's mean colour, each white-balanced on its own road, CIE76 and CIEDE2000 delta E in CIELAB plus luminance SSIM; a finding only, render colours are never tuned on it",
        "rows": index,
    }))?)?;
    Ok(png)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pose_when_accepts_iso_and_exif_formats() {
        assert_eq!(pose_when(&json!({"time": "2024-02-10T11:20:00+01:00"})).as_deref(), Some("2024-02-10T11:20:00+01:00"));
        assert_eq!(pose_when(&json!({"time": "2024:02:10 11:20:00"})).as_deref(), Some("2024-02-10 11:20:00"));
        assert_eq!(pose_when(&json!({"time": ""})), None);
        assert_eq!(pose_when(&json!({"time": "unknown"})), None);
    }

    #[test]
    fn infer_weather_distinguishes_overcast_and_clear_sky() {
        let dir = std::env::temp_dir().join(format!("hk_sheet_weather_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let sky_label = [70, 130, 180];
        let write_panel = |name: &str, sky_px: [u8; 3]| -> PathBuf {
            let mut img = image::RgbImage::new(20, 60);
            for y in 0..20 {
                for x in 0..20 {
                    img.put_pixel(x, y, image::Rgb(sky_px));
                    img.put_pixel(x, y + 20, image::Rgb(sky_label));
                    img.put_pixel(x, y + 40, image::Rgb([70, 70, 70]));
                }
            }
            let p = dir.join(name);
            img.save(&p).unwrap();
            p
        };
        let overcast = write_panel("overcast.png", [184, 186, 190]);
        let clear = write_panel("clear.png", [90, 148, 224]);
        assert_eq!(infer_weather(&overcast, Some(sky_label)), Some("overcast"));
        assert_eq!(infer_weather(&clear, Some(sky_label)), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn exif_orientation_swaps_dimensions_and_rotates_pixels() {
        let dir = std::env::temp_dir().join(format!("hk_sheet_exif_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("rot6.jpg");
        let mut raw = image::RgbImage::from_pixel(4, 2, image::Rgb([10, 20, 200]));
        for y in 0..2 {
            raw.put_pixel(0, y, image::Rgb([220, 30, 30]));
        }
        let mut jpg = Vec::new();
        raw.write_to(&mut std::io::Cursor::new(&mut jpg), image::ImageFormat::Jpeg).unwrap();
        let app1: [u8; 36] = [
            0xFF, 0xE1, 0x00, 0x22,
            0x45, 0x78, 0x69, 0x66, 0x00, 0x00,
            0x49, 0x49, 0x2A, 0x00, 0x08, 0x00, 0x00, 0x00,
            0x01, 0x00,
            0x12, 0x01, 0x03, 0x00, 0x01, 0x00, 0x00, 0x00, 0x06, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00,
        ];
        let mut out = Vec::with_capacity(jpg.len() + app1.len());
        out.extend_from_slice(&jpg[..2]);
        out.extend_from_slice(&app1);
        out.extend_from_slice(&jpg[2..]);
        std::fs::write(&path, &out).unwrap();
        assert_eq!(oriented_dimensions(&path).unwrap(), (2, 4));
        let oriented = open_oriented(&path).unwrap();
        assert_eq!(oriented.dimensions(), (2, 4));
        assert!(oriented.get_pixel(0, 0).0[0] > 170);
        assert!(oriented.get_pixel(0, 3).0[2] > 150);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
