//! Roof colours and materials from evidence. A stated roof colour first. Else the orthophoto under
//! the roof: its pixels inside the walls with vegetation left out (the aerial cover's crown and
//! vegetation cells: a branch over a roof is not the roof), the darkest and brightest shares trimmed
//! (shadows, skylights, glare), the mean white-balanced by the place's pavement (asphalt and
//! concrete are near grey, so the image's cast over the place's paved cells is the camera's and is
//! taken out). Else, where the image does not reach, the median measured colour of the place's roofs
//! of the same material (marked inferred).
//!
//! Untold materials: where enough of the place's roofs state their material and have a colour, each
//! material's colours are a cluster, and an untold roof takes the material of the nearest cluster,
//! only when that rule, checked by leaving each stated roof out, names the stated materials more often
//! than the place's most common stated material does (the ledger holds both rates).
//!
//! The orthophoto colour is to be measured against roof colours in daylight street
//! photos from areas and dates apart from the verification photos before it is kept: no such builder
//! photo set is in the tree, so the ledger records the check as not done.

use map::gx::P;
use observe::world::World;
use anyhow::Result;
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    image: String,
    /// pixels this far (m) inside the walls
    inset: f64,
    /// cover classes left out under a roof
    vegetation: Vec<String>,
    /// the luminance quantiles kept (darker and brighter pixels trimmed)
    keep: [f64; 2],
    min_pixels: usize,
    /// the cover classes that are pavement, and every this-many-th cell of them read
    pavement: Vec<String>,
    pavement_stride: usize,
    /// white-balance gains outside this range mean the pavement is not grey here: none applied
    gain_valid: [f64; 2],
    /// a material's cluster needs at least this many stated roofs with a colour
    cluster_min: usize,
}

type Rgb = [f64; 3];

fn dist(a: Rgb, b: Rgb) -> f64 {
    a.iter().zip(b).map(|(x, y)| (x - y).powi(2)).sum::<f64>().sqrt()
}

/// the nearest cluster's material, leaving out one roof's colour from its own material's mean
fn nearest(clusters: &BTreeMap<String, (Rgb, usize)>, c: Rgb, leave_out: Option<(&str, Rgb)>) -> Option<String> {
    clusters
        .iter()
        .filter_map(|(m, (sum, n))| {
            let (mut s, mut k) = (*sum, *n);
            if let Some((_, lc)) = leave_out.filter(|(lm, _)| *lm == m) {
                for i in 0..3 {
                    s[i] -= lc[i];
                }
                k -= 1;
            }
            (k > 0).then(|| (m, dist([s[0] / k as f64, s[1] / k as f64, s[2] / k as f64], c)))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(m, _)| m.clone())
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("roof_colour")?;
    w.ledger.gap("roof colours checked against street photos", "no builder street-photo set apart from the verification photos is in the tree: orthophoto colours are kept unchecked");
    let img = w.raster(&d.image).cloned();
    let bands = img.as_ref().and_then(|i| Some([i.band("red")?, i.band("green")?, i.band("blue")?]));
    let cover = w.cover.clone();
    // white balance from the pavement
    let mut gain = [1.0; 3];
    if let (Some(img), Some(bd), Some(cov)) = (&img, bands, &cover) {
        let names: Vec<&str> = d.pavement.iter().map(String::as_str).collect();
        let m = cov.mask(&names, &w.bounds, 0.0);
        let (mut sum, mut n) = ([0f64; 3], 0usize);
        for k in (0..m.v.len()).filter(|k| m.v[*k]).step_by(d.pavement_stride.max(1)) {
            let p = P { x: m.x0 + ((k % m.nx) as f64 + 0.5) * m.cell, y: m.y0 + ((k / m.nx) as f64 + 0.5) * m.cell };
            if let Some((ix, iy)) = img.index(p) {
                sum[0] += img.get(bd[0], ix, iy) as f64;
                sum[1] += img.get(bd[1], ix, iy) as f64;
                sum[2] += img.get(bd[2], ix, iy) as f64;
                n += 1;
            }
        }
        let grey = sum.iter().sum::<f64>() / sum.len() as f64;
        let g: Vec<f64> = sum.iter().map(|s| grey / s.max(f64::MIN_POSITIVE)).collect();
        if n >= d.min_pixels && g.iter().all(|x| *x >= d.gain_valid[0] && *x <= d.gain_valid[1]) {
            gain = [g[0], g[1], g[2]];
            w.ledger.param("roof_colour.white_balance", serde_json::json!(gain), true, n);
        } else {
            w.ledger.gap("roof colour white balance", format!("{n} pavement pixels, gains {g:?} outside {:?}: none applied", d.gain_valid));
        }
    }
    let veg: Vec<&str> = d.vegetation.iter().map(String::as_str).collect();
    let (mut stated, mut imaged, mut by_material) = (0, 0, 0);
    let mut unread = vec![];
    enum ColourRes {
        Stated(Vec<u8>),
        Imaged(Vec<u8>, Option<String>),
        None(Option<String>),
    }
    let results: Vec<ColourRes> = {
        use rayon::prelude::*;
        w.bld
            .par_iter()
            .map(|b| {
                let raw = b.claim.s("roof_colour");
                if let Some(rgb) = raw.and_then(map::colour::parse) {
                    return ColourRes::Stated(rgb.to_vec());
                }
                let bad = raw.map(ToString::to_string);
                let (Some(img), Some(bd)) = (&img, bands) else { return ColourRes::None(bad) };
                let inner = geo::Buffer::buffer(&b.poly, -d.inset);
                let mut px: Vec<(f64, Rgb)> = vec![];
                for p in crate::roof_lidar::sample::grid(&inner, img.pixel_m()) {
                    if cover.as_ref().and_then(|c| c.at(p)).is_some_and(|k| veg.contains(&k)) {
                        continue;
                    }
                    if let Some((ix, iy)) = img.index(p) {
                        let c = [img.get(bd[0], ix, iy) as f64 * gain[0], img.get(bd[1], ix, iy) as f64 * gain[1], img.get(bd[2], ix, iy) as f64 * gain[2]];
                        px.push((c[0] + c[1] + c[2], c));
                    }
                }
                if px.len() < d.min_pixels {
                    return ColourRes::None(bad);
                }
                px.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
                let (lo, hi) = (((px.len() - 1) as f64 * d.keep[0]).round() as usize, ((px.len() - 1) as f64 * d.keep[1]).round() as usize);
                let kept = &px[lo..=hi];
                let n = kept.len() as f64;
                let mean: Vec<u8> = (0..3).map(|i| (kept.iter().map(|x| x.1[i]).sum::<f64>() / n).round().clamp(0.0, u8::MAX as f64) as u8).collect();
                ColourRes::Imaged(mean, bad)
            })
            .collect()
    };
    for (b, res) in w.bld.iter_mut().zip(results) {
        match res {
            ColourRes::Stated(rgb) => {
                b.b.roof_colour = rgb;
                stated += 1;
            }
            ColourRes::Imaged(mean, bad) => {
                if let Some(r) = bad {
                    unread.push(r);
                }
                b.b.roof_colour = mean;
                imaged += 1;
            }
            ColourRes::None(bad) => {
                if let Some(r) = bad {
                    unread.push(r);
                }
                b.b.roof_colour.clear();
            }
        }
    }
    // untold materials from the place's colour clusters
    let colour = |b: &observe::world::Bld| -> Option<Rgb> { (b.b.roof_colour.len() == 3).then(|| [b.b.roof_colour[0] as f64, b.b.roof_colour[1] as f64, b.b.roof_colour[2] as f64]) };
    let told = |b: &observe::world::Bld| !b.b.inferred.iter().any(|x| x == "roof_material");
    let mut clusters: BTreeMap<String, (Rgb, usize)> = BTreeMap::new();
    for b in w.bld.iter().filter(|b| told(b)) {
        if let Some(c) = colour(b) {
            let e = clusters.entry(b.b.roof_material.clone()).or_insert(([0.0; 3], 0));
            for i in 0..3 {
                e.0[i] += c[i];
            }
            e.1 += 1;
        }
    }
    clusters.retain(|_, (_, n)| *n >= d.cluster_min);
    if clusters.len() >= 2 {
        let tests: Vec<(String, Rgb)> = w.bld.iter().filter(|b| told(b) && clusters.contains_key(&b.b.roof_material)).filter_map(|b| Some((b.b.roof_material.clone(), colour(b)?))).collect();
        let most = clusters.iter().max_by_key(|(_, (_, n))| *n).map(|(m, _)| m.clone()).unwrap_or_default();
        let by_rule = tests.iter().filter(|(m, c)| nearest(&clusters, *c, Some((m.as_str(), *c))).as_deref() == Some(m.as_str())).count();
        let by_most = tests.iter().filter(|(m, _)| *m == most).count();
        let rate = |k: usize| k as f64 / tests.len().max(1) as f64;
        w.ledger.param("roof_colour.material.rule_agrees", serde_json::json!(rate(by_rule)), true, tests.len());
        w.ledger.param("roof_colour.material.most_common_agrees", serde_json::json!(rate(by_most)), true, tests.len());
        if by_rule > by_most {
            let roof_def: crate::roof::Def = w.def("roof")?;
            let flat_clusters: BTreeMap<String, (Rgb, usize)> = clusters
                .iter()
                .filter(|(m, _)| !map::claims::matches(Some(m.as_str()), &roof_def.slope_materials))
                .map(|(k, v)| (k.clone(), *v))
                .collect();
            for b in w.bld.iter_mut().filter(|b| !told(b)) {
                let pool = if map::claims::matches(Some(b.b.roof.as_str()), &roof_def.sloped) { &clusters } else { &flat_clusters };
                if pool.len() >= 2 {
                    if let Some(m) = colour(b).and_then(|c| nearest(pool, c, None)) {
                        b.b.roof_material = m;
                        by_material += 1;
                    }
                }
            }
        }
    } else {
        w.ledger.gap("roof materials from orthophoto colour", format!("{} materials with {} stated roofs each here (2 needed)", clusters.len(), d.cluster_min));
    }
    // roofs the image does not reach: the place's measured colour for their material
    let mut by: BTreeMap<String, Vec<[u8; 3]>> = BTreeMap::new();
    for b in w.bld.iter().filter(|b| b.b.roof_colour.len() == 3) {
        by.entry(b.b.roof_material.clone()).or_default().push([b.b.roof_colour[0], b.b.roof_colour[1], b.b.roof_colour[2]]);
    }
    let mut placed = 0;
    for b in w.bld.iter_mut().filter(|b| b.b.roof_colour.is_empty()) {
        if let Some(v) = by.get(&b.b.roof_material).filter(|v| v.len() >= d.cluster_min) {
            let med: Vec<u8> = (0..3).map(|i| {
                let mut c: Vec<u8> = v.iter().map(|x| x[i]).collect();
                c.sort();
                c[c.len() / 2]
            }).collect();
            b.b.roof_colour = med;
            b.b.inferred.push("roof_colour".into());
            placed += 1;
        }
    }
    w.ledger.observe("roof colours stated by a source", stated);
    w.ledger.observe("roof colours from the orthophoto (vegetation left out, shadows trimmed, white-balanced)", imaged);
    w.ledger.infer("roof materials from the place's roof colour clusters", by_material);
    w.ledger.infer("roof colours from the place's measured colour for the material (no image here)", placed);
    if !unread.is_empty() {
        w.ledger.gap("roof colours stated in a form not read (defs/colours.toml)", format!("{} roofs: {:?}", unread.len(), map::ledger::examples(unread.iter())));
    }
    let unknown = w.bld.iter().filter(|b| b.b.roof_material == "unknown" && b.b.roof_colour.is_empty()).count();
    if unknown > 0 {
        w.ledger.gap("roof materials and colours", format!("{unknown} roofs: no source states the material nearby and no orthophoto gives the colour"));
    }
    Ok(())
}
