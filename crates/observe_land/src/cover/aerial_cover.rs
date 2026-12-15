//! Aerial land cover: a grid over the map giving, per cell, what the imagery and models show
//! (tree, grass, paved, bare, water, ...). Layers are read from any raster source (an index such as
//! NDVI from multispectral imagery, canopy height, a segmentation model's class). Classes are
//! defined by conditions on layers in `defs/concepts/aerial_cover.toml`; the first class whose
//! conditions all hold wins. A threshold may be `"otsu"`: split at the place's own histogram.

use map::gx::{self, P};
use map::raster::Raster;
use observe::world::World;
use anyhow::{bail, Result};
use observe::cover::Cover;
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Layer {
    name: String,
    /// a raster, read by `expr` ...
    #[serde(default)]
    raster: String,
    /// a band name, or "ndvi" (nir, red), "ndwi" (green, nir), "luma" (red, green, blue), "exg" (2g - r - b)
    #[serde(default)]
    expr: String,
    /// ... or mapped areas of this kind: 1 inside one, 0 elsewhere
    #[serde(default)]
    facts: String,
    /// each cell takes the largest value within this many metres (a square window): what stands
    /// near enough to cast a shadow on it
    #[serde(default)]
    max_within: f64,
    /// a categorical layer: these names, by value
    #[serde(default)]
    classes: Vec<String>,
    /// ... or the names of this defs file's `classes` list (one list shared with the sources that
    /// write the raster, e.g. "land_cover" for defs/land_cover.toml)
    #[serde(default)]
    classes_from: String,
}

#[derive(Deserialize)]
struct ClassList {
    classes: Vec<String>,
}

#[derive(Deserialize, Clone)]
#[serde(untagged)]
enum Bound {
    Num(f64),
    Word(String),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ClassDef {
    name: String,
    /// layer -> [low, high) for numeric layers
    #[serde(default)]
    range: BTreeMap<String, [Bound; 2]>,
    /// layer -> "a|b" for categorical layers
    #[serde(default)]
    is: BTreeMap<String, String>,
    /// the class applies only where these layers are missing (a fallback for places without them)
    #[serde(default)]
    absent: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    cell: f64,
    layer: Vec<Layer>,
    class: Vec<ClassDef>,
    otsu_bins: usize,
    /// the class of cells no rule matches
    unknown: String,
    /// classes that are tree crowns: under them a leaf-off image shows the ground (Cover.under)
    crown_classes: Vec<String>,
}

fn read(r: &Raster, expr: &str, p: P) -> Option<f64> {
    let b = |n: &str| r.band(n).and_then(|i| r.at(i, p)).map(|v| v as f64);
    match expr {
        "ndvi" => {
            let (n, red) = (b("nir")?, b("red")?);
            (n + red > 0.0).then(|| (n - red) / (n + red))
        }
        "ndwi" => {
            let (g, n) = (b("green")?, b("nir")?);
            (g + n > 0.0).then(|| (g - n) / (g + n))
        }
        "luma" => Some((b("red")? + b("green")? + b("blue")?) / 3.0),
        "exg" => {
            let (r_, g, bl) = (b("red")?, b("green")?, b("blue")?);
            let s = r_ + g + bl;
            (s > 0.0).then(|| (2.0 * g - r_ - bl) / s)
        }
        name => b(name).filter(|v| !v.is_nan()),
    }
}

/// each cell's largest finite value within k cells (a square window), along rows then columns
fn max_filter(v: &[f32], n: usize, k: usize) -> Vec<f32> {
    let pass = |src: &[f32], along_rows: bool| -> Vec<f32> {
        let mut out = vec![f32::NAN; n * n];
        for a in 0..n {
            for b in 0..n {
                let mut m = f32::NAN;
                for c in b.saturating_sub(k)..=(b + k).min(n - 1) {
                    let x = if along_rows { src[a * n + c] } else { src[c * n + a] };
                    if x.is_finite() && !(m >= x) {
                        m = x;
                    }
                }
                if along_rows {
                    out[a * n + b] = m;
                } else {
                    out[b * n + a] = m;
                }
            }
        }
        out
    };
    pass(&pass(v, true), false)
}

/// Otsu's threshold over finite values
fn otsu(v: &[f32], bins: usize) -> Option<f64> {
    let xs: Vec<f64> = v.iter().filter(|x| !x.is_nan()).map(|x| *x as f64).collect();
    if xs.is_empty() {
        return None;
    }
    let (lo, hi) = xs.iter().fold((f64::MAX, f64::MIN), |(a, b), x| (a.min(*x), b.max(*x)));
    if hi <= lo {
        return None;
    }
    let mut h = vec![0f64; bins];
    for x in &xs {
        h[(((x - lo) / (hi - lo)) * (bins - 1) as f64).round() as usize] += 1.0;
    }
    let total = xs.len() as f64;
    let sum: f64 = h.iter().enumerate().map(|(i, c)| i as f64 * c).sum();
    let (mut wb, mut sb, mut best, mut at) = (0.0, 0.0, -1.0, 0);
    for (i, c) in h.iter().enumerate() {
        wb += c;
        if wb == 0.0 || wb == total {
            continue;
        }
        sb += i as f64 * c;
        let (mb, mf) = (sb / wb, (sum - sb) / (total - wb));
        let between = wb * (total - wb) * (mb - mf).powi(2);
        if between > best {
            best = between;
            at = i;
        }
    }
    Some(lo + (at as f64 + 0.5) / (bins - 1) as f64 * (hi - lo))
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("aerial_cover")?;
    let present: Vec<&Layer> = d.layer.iter().filter(|l| if l.facts.is_empty() { w.raster(&l.raster).is_some() } else { w.facts.get(&l.facts).iter().any(|c| c.area().is_some()) }).collect();
    if present.is_empty() {
        w.ledger.gap("aerial land cover", format!("no raster among {:?}", d.layer.iter().map(|l| &l.raster).collect::<Vec<_>>()));
        return Ok(());
    }
    let n = (2.0 * w.half / d.cell).ceil() as usize;
    let x0 = -w.half;
    let mut layers: BTreeMap<String, Vec<f32>> = BTreeMap::new();
    let mut cats: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for l in &present {
        if !l.facts.is_empty() {
            let mut v = vec![0.0f32; n * n];
            for c in w.facts.get(&l.facts) {
                if let Some(a) = c.area() {
                    let rings: Vec<Vec<(f64, f64)>> = gx::rings_of(a).iter().map(|ring| ring.iter().map(|q| ((q[0] - x0) / d.cell, (q[1] - x0) / d.cell)).collect()).collect();
                    map::scan::scan_fill(&rings, n as i64, n as i64, |i, j| v[j as usize * n + i as usize] = 1.0);
                }
            }
            layers.insert(l.name.clone(), v);
            continue;
        }
        let r = w.raster(&l.raster).unwrap();
        let mut v = vec![f32::NAN; n * n];
        for j in 0..n {
            for i in 0..n {
                let p = P { x: x0 + (i as f64 + 0.5) * d.cell, y: x0 + (j as f64 + 0.5) * d.cell };
                if let Some(x) = read(r, &l.expr, p) {
                    v[j * n + i] = x as f32;
                }
            }
        }
        if l.max_within > 0.0 {
            v = max_filter(&v, n, (l.max_within / d.cell).ceil() as usize);
        }
        if !l.classes.is_empty() {
            cats.insert(l.name.clone(), l.classes.clone());
        } else if !l.classes_from.is_empty() {
            cats.insert(l.name.clone(), map::defs::load::<ClassList>(&l.classes_from)?.classes);
        }
        layers.insert(l.name.clone(), v);
    }
    // thresholds
    // "otsu": split the layer's histogram over the map; "otsu_within": over the cells meeting the
    // class's categorical conditions only
    let bound = |c: &str, layer: &str, b: &Bound, within: Option<&[bool]>, layers: &BTreeMap<String, Vec<f32>>, w: &mut World| -> Result<Option<f64>> {
        Ok(match b {
            Bound::Num(x) => Some(*x),
            Bound::Word(s) if s == "otsu" || s == "otsu_within" => {
                let Some(v) = layers.get(layer) else { return Ok(None) };
                let vals: Vec<f32> = match (s.as_str(), within) {
                    ("otsu_within", Some(m)) => v.iter().zip(m).filter(|(_, ok)| **ok).map(|(x, _)| *x).collect(),
                    ("otsu_within", None) => bail!("aerial_cover: {c}.{layer} uses otsu_within but has no categorical condition"),
                    _ => v.clone(),
                };
                let t = otsu(&vals, d.otsu_bins);
                if let Some(t) = t {
                    w.ledger.param(&format!("aerial_cover.{c}.{layer}"), serde_json::json!(t), true, vals.iter().filter(|x| !x.is_nan()).count());
                }
                t
            }
            Bound::Word(s) if s == "-inf" => Some(f64::NEG_INFINITY),
            Bound::Word(s) if s == "inf" => Some(f64::INFINITY),
            Bound::Word(s) => bail!("aerial_cover: unknown bound {s:?} for {c}.{layer}"),
        })
    };
    // one name may have several classes (ways of being seen): each class marks its name's index
    let mut names: Vec<String> = vec![];
    for c in &d.class {
        if !names.contains(&c.name) {
            names.push(c.name.clone());
        }
    }
    let name_of: Vec<u8> = d.class.iter().map(|c| names.iter().position(|n| *n == c.name).unwrap() as u8).collect();
    names.push(d.unknown.clone());
    let unknown = (names.len() - 1) as u8;
    let mut rules: Vec<(Vec<(String, f64, f64)>, Vec<(String, Vec<f32>)>)> = vec![];
    for c in &d.class {
        let mut usable = c.absent.iter().all(|l| !layers.contains_key(l) && !cats.contains_key(l));
        let mut is = vec![];
        for (l, pat) in &c.is {
            let Some(names) = cats.get(l) else {
                usable = false;
                continue;
            };
            let vals: Vec<f32> = names.iter().enumerate().filter(|(_, n)| map::claims::matches(Some(n), pat)).map(|(k, _)| k as f32).collect();
            if vals.is_empty() {
                bail!("aerial_cover: class {} wants {pat} of {l}, which has {:?}", c.name, names);
            }
            is.push((l.clone(), vals));
        }
        let within: Option<Vec<bool>> = (!is.is_empty() && usable).then(|| (0..n * n).map(|k| is.iter().all(|(l, vals): &(String, Vec<f32>)| vals.contains(&layers[l][k]))).collect());
        let mut rng = vec![];
        if usable {
            for (l, [a, b]) in &c.range {
                if !layers.contains_key(l) {
                    usable = false;
                    continue;
                }
                match (bound(&c.name, l, a, within.as_deref(), &layers, w)?, bound(&c.name, l, b, within.as_deref(), &layers, w)?) {
                    (Some(lo), Some(hi)) => rng.push((l.clone(), lo, hi)),
                    _ => usable = false,
                }
            }
        }
        // a class with no usable condition never matches (its layers are missing here)
        if !usable || (rng.is_empty() && is.is_empty()) {
            rules.push((vec![(String::new(), f64::INFINITY, f64::NEG_INFINITY)], vec![]));
        } else {
            rules.push((rng, is));
        }
    }
    let crown: Vec<bool> = d.class.iter().map(|c| d.crown_classes.contains(&c.name)).collect();
    let (mut class, mut under) = (vec![unknown; n * n], vec![unknown; n * n]);
    for k in 0..n * n {
        let mut first = true;
        for (ci, (rng, is)) in rules.iter().enumerate() {
            let ok = rng.iter().all(|(l, lo, hi)| layers.get(l).is_some_and(|v| !v[k].is_nan() && (v[k] as f64) >= *lo && (v[k] as f64) < *hi))
                && is.iter().all(|(l, vals)| vals.contains(&layers[l][k]));
            if !ok {
                continue;
            }
            if first {
                class[k] = name_of[ci];
                first = false;
            }
            // the first class that is not a crown: what lies under it
            if !crown[ci] {
                under[k] = name_of[ci];
                break;
            }
        }
    }
    let cov = Cover { cell: d.cell, nx: n, ny: n, x0, y0: x0, names, class, under, layers };
    let (sh, _) = cov.shares(&w.bounds);
    w.ledger.param("aerial_cover.shares", serde_json::json!(sh), true, n * n);
    if let Some(dir) = std::env::var_os("MAPMAKER_DUMP_RASTERS") {
        let dir = std::path::Path::new(&dir);
        std::fs::create_dir_all(dir)?;
        let mut img = format!("P5\n{} {}\n255\n", cov.nx, cov.ny).into_bytes();
        // rows north first
        for j in (0..cov.ny).rev() {
            img.extend(&cov.class[j * cov.nx..(j + 1) * cov.nx]);
        }
        std::fs::write(dir.join("cover.pgm"), img)?;
        std::fs::write(dir.join("cover.json"), serde_json::to_vec_pretty(&serde_json::json!({"names": cov.names, "cell": cov.cell, "x0": cov.x0, "y0": cov.y0}))?)?;
    }
    w.cover = Some(cov);
    Ok(())
}
