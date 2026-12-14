//! Side by side: real street photos beside the map rendered by the renderer (mapview, headless)
//! from each photo's photo-only camera. The photos are an even random draw (seeded) across the
//! drives among every photo the check posed, never ordered or picked by how well the map agrees
//! (TASKS D9; the earlier tool's best-case ordering is what this replaces). One sheet per place:
//! each row a photo and its render; `sheet.json` lists each row's photo, pose and where its pose
//! came from.

use anyhow::{bail, Context, Result};
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SampleDef {
    /// photos drawn per place, and the generator's seed
    photos: usize,
    pub(crate) seed: u64,
    /// width of each panel on the sheet (px); its height follows the photo's shape
    panel_width: u32,
    /// grey of the gap between panels and rows (px wide)
    gap: u32,
    gap_grey: u8,
}

/// splitmix64 (Steele, Lea and Flood 2014): a small seeded generator, so a draw is repeatable
pub(crate) struct Rng(u64);

/// splitmix64's increment (the golden ratio's fraction in 64 bits), its two multipliers and shifts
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
    /// uniform in [0, 1): the top 53 bits (an f64's mantissa) over 2^53
    pub fn unit(&mut self) -> f64 {
        (self.next() >> (u64::BITS - f64::MANTISSA_DIGITS)) as f64 / (1u64 << f64::MANTISSA_DIGITS) as f64
    }
    pub fn range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.unit()
    }
    /// Fisher-Yates
    pub fn shuffle<T>(&mut self, v: &mut [T]) {
        for i in (1..v.len()).rev() {
            let j = (self.next() % (i as u64 + 1)) as usize;
            v.swap(i, j);
        }
    }
}

/// an even draw across drives: drives in a random order, then one random photo from each in turn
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

/// the sheet for one built place: reads every service's photos/<service>/report.json (written by
/// `mapmaker photos`), draws, renders with mapview and writes `<out>/<label>.png` and `.json`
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
    let work = out.join(format!("{label}_renders"));
    std::fs::create_dir_all(&work)?;
    let mut poses = vec![];
    let mut rows = vec![];
    for (k, p) in picked.iter().enumerate() {
        let img = PathBuf::from(p["img"].as_str().context("photo without an image path")?);
        let (w, h) = image::image_dimensions(&img).with_context(|| img.display().to_string())?;
        let pose = &p["pose"];
        let lo = pose["hfov"].as_f64().context("pose hfov")?;
        let hi = pose["hfov_hi"].as_f64().unwrap_or(lo);
        // a field of view not known is drawn at the middle of its range (the sheet says so)
        let hfov = (lo + hi) / 2.0;
        let vfov = 2.0 * ((hfov.to_radians() / 2.0).tan() * h as f64 / w as f64).atan().to_degrees();
        let render = work.join(format!("{k:02}_{}.png", p["id"].as_str().unwrap_or("")));
        poses.push(json!({"out": render, "cam": [p["x"], p["y"], pose["heading"], pose["pitch"], p["camera_height"]], "fov": vfov}));
        rows.push((img, render.clone(), w, h, p.clone(), hfov));
    }
    let exe = std::env::current_exe()?.with_file_name(format!("mapview{}", std::env::consts::EXE_SUFFIX));
    let pw = s.panel_width;
    let ph = |w: u32, h: u32| (pw as u64 * h as u64 / w as u64) as u32;
    // mapview renders one size per call: one call per photo shape
    let mut shapes: Vec<u32> = rows.iter().map(|r| ph(r.2, r.3)).collect();
    shapes.sort();
    shapes.dedup();
    for (k, hh) in shapes.iter().enumerate() {
        let these: Vec<&Value> = poses.iter().zip(&rows).filter(|(_, r)| ph(r.2, r.3) == *hh).map(|(p, _)| p).collect();
        let list = work.join(format!("poses_{k}.json"));
        std::fs::write(&list, serde_json::to_string_pretty(&these)?)?;
        let st = std::process::Command::new(&exe).arg(map_dir).arg("--poses").arg(&list).arg("--size").arg(format!("{pw}x{hh}")).status().with_context(|| format!("running {}", exe.display()))?;
        if !st.success() {
            bail!("mapview failed on {}", list.display());
        }
    }
    let g = s.gap;
    let height: u32 = rows.iter().map(|r| ph(r.2, r.3) + g).sum::<u32>() + g;
    let mut sheet = image::RgbImage::from_pixel(2 * pw + 3 * g, height, image::Rgb([s.gap_grey; 3]));
    let mut y = g;
    let mut index = vec![];
    let mut deltas = vec![];
    for (img, render, w, h, p, hfov) in &rows {
        let hh = ph(*w, *h);
        let photo = image::imageops::resize(&image::open(img)?.to_rgb8(), pw, hh, image::imageops::FilterType::Triangle);
        let ren = image::imageops::resize(&image::open(render).with_context(|| render.display().to_string())?.to_rgb8(), pw, hh, image::imageops::FilterType::Triangle);
        image::imageops::replace(&mut sheet, &photo, g as i64, y as i64);
        image::imageops::replace(&mut sheet, &ren, (2 * g + pw) as i64, y as i64);
        // the facade colour difference, from the check's label panels (photos/colour.rs)
        let panel = map_dir.join("photos").join(p["service"].as_str().unwrap_or("")).join(format!("{}.png", p["id"].as_str().unwrap_or("")));
        let facade = super::colour::row(&panel, render, &d.colour, &d.difference);
        if let Some(de) = facade.as_ref().and_then(|f| f["delta_e76"].as_f64()) {
            deltas.push(de);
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
        "facade_delta_e76_rows": deltas.len(),
        "facade_colour": "where photo and map both show a building: the photo's and the render's mean colour, each white-balanced on its own road, CIE76 delta E in CIELAB; a finding only, render colours are never tuned on it",
        "rows": index,
    }))?)?;
    Ok(png)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_draw_is_repeatable_and_spreads_over_drives() {
        let photos: Vec<Value> = (0..30).map(|i| json!({"id": i.to_string(), "drive": if i < 25 { "a" } else { "b" }, "service": "s"})).collect();
        let a = draw(&photos, 4, 7);
        assert_eq!(a, draw(&photos, 4, 7));
        // both drives are drawn although one holds most photos
        assert_eq!(a.iter().filter(|p| p["drive"] == "b").count(), 2);
        assert_ne!(a, draw(&photos, 4, 8));
    }
}
