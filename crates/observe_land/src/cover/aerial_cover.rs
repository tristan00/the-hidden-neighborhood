//! Aerial land cover: a grid over the map giving, per cell, what the imagery and models show
//! (tree, grass, paved, bare, water, ...). Layers are read from any raster source (an index such as
//! NDVI from multispectral imagery, canopy height, a segmentation model's class). Classes are
//! defined by conditions on layers in `defs/concepts/aerial_cover.toml`; the first class whose
//! conditions all hold wins. A threshold may be `"otsu"`: split at the place's own histogram.

use map::gx;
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
    /// a band name, or "ndvi" (nir, red), "ndwi" (green, nir), "luma" (red, green, blue), "exg" (2g - r - b), "warmth" (r + g - 2b)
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

enum Expr {
    Ndvi(usize, usize),
    Ndwi(usize, usize),
    Luma(usize, usize, usize),
    Exg(usize, usize, usize),
    Straw(usize, usize, usize),
    Band(usize),
}

impl Expr {
    fn resolve(r: &Raster, expr: &str) -> Option<Expr> {
        match expr {
            "ndvi" => Some(Expr::Ndvi(r.band("nir")?, r.band("red")?)),
            "ndwi" => Some(Expr::Ndwi(r.band("green")?, r.band("nir")?)),
            "luma" => Some(Expr::Luma(r.band("red")?, r.band("green")?, r.band("blue")?)),
            "exg" => Some(Expr::Exg(r.band("red")?, r.band("green")?, r.band("blue")?)),
            "straw" => Some(Expr::Straw(r.band("red")?, r.band("green")?, r.band("blue")?)),
            name => Some(Expr::Band(r.band(name)?)),
        }
    }

    #[inline]
    fn eval_xy(&self, r: &Raster, ix: usize, iy: usize) -> Option<f64> {
        match *self {
            Expr::Ndvi(ni, ri) => {
                let (n, red) = (r.get(ni, ix, iy) as f64, r.get(ri, ix, iy) as f64);
                (n + red > 0.0).then(|| (n - red) / (n + red))
            }
            Expr::Ndwi(gi, ni) => {
                let (g, n) = (r.get(gi, ix, iy) as f64, r.get(ni, ix, iy) as f64);
                (g + n > 0.0).then(|| (g - n) / (g + n))
            }
            Expr::Luma(ri, gi, bi) => Some((r.get(ri, ix, iy) as f64 + r.get(gi, ix, iy) as f64 + r.get(bi, ix, iy) as f64) / 3.0),
            Expr::Exg(ri, gi, bi) => {
                let (r_, g, bl) = (r.get(ri, ix, iy) as f64, r.get(gi, ix, iy) as f64, r.get(bi, ix, iy) as f64);
                let s = r_ + g + bl;
                (s > 0.0).then(|| (2.0 * g - r_ - bl) / s)
            }
            Expr::Straw(ri, gi, bi) => {
                let (r_, g, bl) = (r.get(ri, ix, iy) as f64, r.get(gi, ix, iy) as f64, r.get(bi, ix, iy) as f64);
                let s = r_ + g + bl;
                (s > 0.0).then(|| (r_.min(g) - bl) / s)
            }
            Expr::Band(i) => {
                let v = r.get(i, ix, iy) as f64;
                (!v.is_nan()).then_some(v)
            }
        }
    }
}

/// 1D sliding-window maximum over finite values with half-width k (O(n) monotonic deque)
fn max_1d(src: impl Fn(usize) -> f32, mut dst: impl FnMut(usize, f32), n: usize, k: usize, dq: &mut std::collections::VecDeque<(usize, f32)>) {
    dq.clear();
    let mut r = 0usize;
    for b in 0..n {
        let hi = (b + k).min(n - 1);
        while r <= hi {
            let x = src(r);
            if x.is_finite() {
                while dq.back().is_some_and(|&(_, v)| v <= x) {
                    dq.pop_back();
                }
                dq.push_back((r, x));
            }
            r += 1;
        }
        while dq.front().is_some_and(|&(idx, _)| idx + k < b) {
            dq.pop_front();
        }
        dst(b, dq.front().map_or(f32::NAN, |&(_, v)| v));
    }
}

/// each cell's largest finite value within k cells (a square window), along rows then columns
fn max_filter(v: &[f32], n: usize, k: usize) -> Vec<f32> {
    use rayon::prelude::*;
    // pass 1: along rows into transposed layout so pass 2 reads contiguously
    let mut row_max = vec![f32::NAN; n * n];
    row_max.par_chunks_mut(n).enumerate().for_each_init(std::collections::VecDeque::new, |dq, (a, out)| {
        let row = &v[a * n..(a + 1) * n];
        max_1d(|c| row[c], |b, val| out[b] = val, n, k, dq);
    });
    // pass 2: along columns in parallel (one column per task into a local buffer, then transposed or row-wise)
    let cols: Vec<Vec<f32>> = (0..n)
        .into_par_iter()
        .map_init(std::collections::VecDeque::new, |dq, a| {
            let mut col = vec![f32::NAN; n];
            max_1d(|c| row_max[c * n + a], |b, val| col[b] = val, n, k, dq);
            col
        })
        .collect();
    let mut out = vec![f32::NAN; n * n];
    out.par_chunks_mut(n).enumerate().for_each(|(b, row)| {
        for (a, col) in cols.iter().enumerate() {
            row[a] = col[b];
        }
    });
    out
}

/// Otsu's threshold over finite values (optionally masked by `within`), without allocating a copy
fn otsu(v: &[f32], within: Option<&[bool]>, bins: usize) -> (Option<f64>, usize) {
    let (mut lo, mut hi, mut n) = (f64::MAX, f64::MIN, 0usize);
    for (i, &x) in v.iter().enumerate() {
        if within.is_none_or(|m| m[i]) && !x.is_nan() {
            let xf = x as f64;
            lo = lo.min(xf);
            hi = hi.max(xf);
            n += 1;
        }
    }
    if n == 0 || hi <= lo {
        return (None, n);
    }
    let mut h = vec![0f64; bins];
    let scale = (bins - 1) as f64 / (hi - lo);
    for (i, &x) in v.iter().enumerate() {
        if within.is_none_or(|m| m[i]) && !x.is_nan() {
            h[((x as f64 - lo) * scale).round() as usize] += 1.0;
        }
    }
    let total = n as f64;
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
    (Some(lo + (at as f64 + 0.5) / (bins - 1) as f64 * (hi - lo)), n)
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
        // first present source for a layer name wins (e.g. lidar before dem)
        if layers.contains_key(&l.name) {
            continue;
        }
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
        if let Some(ex) = Expr::resolve(r, &l.expr) {
            use rayon::prelude::*;
            let cell = d.cell;
            let xs: Vec<Option<usize>> = (0..n).map(|i| r.col_x(x0 + (i as f64 + 0.5) * cell)).collect();
            v.par_chunks_mut(n).enumerate().for_each(|(j, row)| {
                let Some(iy) = r.row_y(x0 + (j as f64 + 0.5) * cell) else { return };
                for (i, dst) in row.iter_mut().enumerate() {
                    if let Some(ix) = xs[i] {
                        if let Some(x) = ex.eval_xy(r, ix, iy) {
                            *dst = x as f32;
                        }
                    }
                }
            });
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
                let mask = match (s.as_str(), within) {
                    ("otsu_within", Some(m)) => Some(m),
                    ("otsu_within", None) => bail!("aerial_cover: {c}.{layer} uses otsu_within but has no categorical condition"),
                    _ => None,
                };
                let (t, count) = otsu(v, mask, d.otsu_bins);
                if let Some(t) = t {
                    w.ledger.param(&format!("aerial_cover.{c}.{layer}"), serde_json::json!(t), true, count);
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
        let needs_within = c.range.values().any(|[a, b]| {
            matches!(a, Bound::Word(s) if s == "otsu_within") || matches!(b, Bound::Word(s) if s == "otsu_within")
        });
        let within: Option<Vec<bool>> = (needs_within && !is.is_empty() && usable).then(|| {
            let slices: Vec<(&[f32], &[f32])> = is.iter().map(|(l, vals)| (layers[l].as_slice(), vals.as_slice())).collect();
            (0..n * n).map(|k| slices.iter().all(|(v, vals)| vals.contains(&v[k]))).collect()
        });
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
    // resolve layer references once so classification never touches BTreeMap per pixel
    let resolved: Vec<(u8, bool, Vec<(&[f32], f64, f64)>, Vec<(&[f32], Vec<f32>)>)> = rules
        .iter()
        .enumerate()
        .filter_map(|(ci, (rng, is))| {
            let mut r_slices = Vec::with_capacity(rng.len());
            for (l, lo, hi) in rng {
                let s = layers.get(l)?.as_slice();
                r_slices.push((s, *lo, *hi));
            }
            let mut i_slices = Vec::with_capacity(is.len());
            for (l, vals) in is {
                let s = layers.get(l)?.as_slice();
                i_slices.push((s, vals.clone()));
            }
            Some((name_of[ci], crown[ci], r_slices, i_slices))
        })
        .collect();
    let (mut class, mut under) = (vec![unknown; n * n], vec![unknown; n * n]);
    {
        use rayon::prelude::*;
        class.par_chunks_mut(n).zip(under.par_chunks_mut(n)).enumerate().for_each(|(j, (c_row, u_row))| {
            let base = j * n;
            for i in 0..n {
                let k = base + i;
                let mut first = true;
                for (name_id, is_crown, rng, is) in &resolved {
                    let ok = rng.iter().all(|(v, lo, hi)| {
                        let x = v[k];
                        !x.is_nan() && (x as f64) >= *lo && (x as f64) < *hi
                    }) && is.iter().all(|(v, vals)| vals.contains(&v[k]));
                    if !ok {
                        continue;
                    }
                    if first {
                        c_row[i] = *name_id;
                        first = false;
                    }
                    if !*is_crown {
                        u_row[i] = *name_id;
                        break;
                    }
                }
            }
        });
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
