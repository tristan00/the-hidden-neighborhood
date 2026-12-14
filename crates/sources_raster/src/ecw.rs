//! Images published as zipped ECW tiles found through a tile index (England's Environment Agency
//! vertical aerial photography: one zip per survey and 5 km OS tile, the ECW images inside). The
//! newest survey of each tile over the place is fetched; the zip is fetched whole once (the server
//! streams it without byte ranges), its member read out (sources_core zip) and decoded and warped onto the square's Web Mercator box by the
//! runner script (tools/raster.py --ecw, GDAL's ECW driver), newest tile first where tiles overlap.

use anyhow::{bail, Context, Result};
use map::proj::{merc, Proj};
use map::raster::{Band, Raster};
use map::gx::P;
use serde::Deserialize;
use sources_core::manifest::Manifest;
use sources_core::tile_index::from_features;
use sources_core::{net, zip, Got};
use std::process::Command;

/// tools/raster.py's exit status when its GDAL has no ECW driver
const NO_DECODER: i32 = 3;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    /// the tile index query over {w} {s} {e} {n} (degrees), GeoJSON features
    index: String,
    /// pages of the index read at most
    max_pages: usize,
    /// a tile's key (one image per key: the newest edition), its edition, its zip's url and the
    /// ECW member inside, from the feature's properties
    key: String,
    edition: String,
    href: String,
    member: String,
    /// the bands kept, by name, and their 1-based numbers in the image
    bands: Vec<String>,
    band_numbers: Vec<usize>,
    /// ground metres per pixel read (the survey's resolution)
    pixel_m: f64,
    /// the runner script, relative to the repository, and its interpreter and packages
    script: String,
    python: String,
    packages: Vec<(String, String)>,
}

pub fn fetch(m: &Manifest, proj: &Proj, half: f64) -> Result<Got> {
    let p: Params = serde_json::from_value(m.params.clone()).with_context(|| format!("{} params", m.id))?;
    if p.bands.len() != p.band_numbers.len() {
        bail!("{}: {} bands named, {} numbered", m.id, p.bands.len(), p.band_numbers.len());
    }
    let ll = proj.bbox(half);
    let cache = net::cache_root().join(&m.id);
    let tiles = from_features(&cache, &p.index, p.max_pages, &p.key, &p.edition, &Some(p.href.clone()), &None, &Some(p.member.clone()), ll)?;
    if tiles.is_empty() {
        return Ok(Got::Nothing("no image tile in the index covers the place".into()));
    }
    let (s, w, n, e) = ll;
    let (mw, ms) = merc(s, w);
    let (me, mn) = merc(n, e);
    // Mercator metres per ground metre here
    let res = p.pixel_m / proj.lat0.to_radians().cos();
    let (pw, ph) = (((me - mw) / res).ceil() as usize, ((mn - ms) / res).ceil() as usize);
    let mut tiles: Vec<_> = tiles.into_iter().collect();
    // newest first: the runner keeps the first image that covers a pixel
    tiles.sort_by(|a, b| b.1.edition.cmp(&a.1.edition));
    let mut files = vec![];
    let mut hit = true;
    for (k, t) in &tiles {
        let path = cache.join("tiles").join(format!("{}_{}", net::hash8(&t.url), t.member.rsplit('/').next().unwrap_or(&t.member)));
        if !path.exists() {
            if net::offline() {
                bail!("{}: tile {k} not cached and offline", m.id);
            }
            hit = false;
            // the archive is streamed without a length (no byte ranges): fetched whole, once
            let archive = cache.join("zips").join(format!("{}.zip", net::hash8(&t.url)));
            net::download(&t.url, &archive)?;
            let whole = std::fs::read(&archive)?;
            let src = zip::Source::Bytes(&whole);
            let all = zip::members(&src)?;
            let mem = all.iter().find(|x| x.name.ends_with(&t.member)).with_context(|| format!("{}: {} has no member {}", m.id, t.url, t.member))?;
            let bytes = zip::read_member(&src, mem, mem.size)?;
            std::fs::create_dir_all(path.parent().context("tile path")?)?;
            std::fs::write(&path, bytes)?;
        }
        files.push(path.display().to_string());
    }
    let job = serde_json::json!({ "merc": [mw, mn - ph as f64 * res, mw + pw as f64 * res, mn], "width": pw, "height": ph, "files": files, "bands": p.band_numbers });
    let h = net::hash8(&job.to_string());
    let out = cache.join(format!("{h}.f32"));
    // the runner's exit status when this GDAL has no ECW driver (tools/raster.py NO_DECODER)
    let mut no_decoder = None;
    let made = sources_core::cache::cached_derived(&out, || {
        sources_core::python::ensure(&p.python, &p.packages)?;
        let job_path = cache.join(format!("{h}.json"));
        std::fs::write(&job_path, job.to_string())?;
        let script = map::defs::root().join(&p.script);
        let tmp = cache.join(format!("{h}.part"));
        let o = Command::new(&p.python).arg(&script).arg("--ecw").arg(&job_path).arg(&tmp).output().with_context(|| format!("running {}", script.display()))?;
        if o.status.code() == Some(NO_DECODER) {
            no_decoder = Some(String::from_utf8_lossy(&o.stderr).trim().to_string());
            bail!("no ECW decoder");
        }
        if !o.status.success() {
            bail!("{} failed: {}", p.script, String::from_utf8_lossy(&o.stderr).lines().rev().take(3).collect::<Vec<_>>().join(" | "));
        }
        let b = std::fs::read(&tmp)?;
        let _ = std::fs::remove_file(&tmp);
        Ok(b)
    });
    if let Some(why) = no_decoder {
        return Ok(Got::Nothing(why));
    }
    let (bytes, made_hit) = made?;
    let n_px = pw * ph;
    if bytes.len() != n_px * p.bands.len() * 4 {
        bail!("{}: the runner gave {} bytes for {} px x {} bands", m.id, bytes.len(), n_px, p.bands.len());
    }
    let vals: Vec<f32> = bytes.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
    let data = vals.chunks_exact(n_px).map(|b| Band::F32(b.to_vec())).collect();
    let note = format!("{} tiles ({})", tiles.len(), tiles.iter().map(|(k, t)| format!("{k} {}", t.edition)).collect::<Vec<_>>().join(", "));
    Ok(Got::Raster(Raster { source: m.raster_name(), bands: p.bands, w: pw, h: ph, data, merc: [mw, mn - ph as f64 * res, mw + pw as f64 * res, mn], proj: *proj, shift: P { x: 0.0, y: 0.0 } }, hit && made_hit, note))
}
