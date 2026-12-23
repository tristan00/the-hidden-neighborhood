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
    #[serde(default)]
    raster: String,
    #[serde(default)]
    expr: String,
    #[serde(default)]
    facts: String,
    #[serde(default)]
    max_within: f64,
    #[serde(default)]
    classes: Vec<String>,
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
    #[serde(default)]
    range: BTreeMap<String, [Bound; 2]>,
    #[serde(default)]
    is: BTreeMap<String, String>,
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
    unknown: String,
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

fn max_filter(v: &[f32], n: usize, k: usize) -> Vec<f32> {
    use rayon::prelude::*;
    let mut row_max = vec![f32::NAN; n * n];
    row_max.par_chunks_mut(n).enumerate().for_each_init(std::collections::VecDeque::new, |dq, (a, out)| {
        let row = &v[a * n..(a + 1) * n];
        max_1d(|c| row[c], |b, val| out[b] = val, n, k, dq);
    });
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
    let has_raster = d.layer.iter().any(|l| l.facts.is_empty() && w.raster(&l.raster).is_some());
    let present: Vec<&Layer> = d.layer.iter().filter(|l| if l.facts.is_empty() { w.raster(&l.raster).is_some() } else { has_raster || w.facts.get(&l.facts).iter().any(|c| c.area().is_some()) }).collect();
    if present.is_empty() {
        w.ledger.gap("aerial land cover", format!("no raster among {:?}", d.layer.iter().map(|l| &l.raster).collect::<Vec<_>>()));
        return Ok(());
    }
    let n = (2.0 * w.half / d.cell).ceil() as usize;
    let x0 = -w.half;
    let mut layers: BTreeMap<String, Vec<f32>> = BTreeMap::new();
    let mut cats: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for l in &present {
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
        if !usable || (rng.is_empty() && is.is_empty()) {
            rules.push((vec![(String::new(), f64::INFINITY, f64::NEG_INFINITY)], vec![]));
        } else {
            rules.push((rng, is));
        }
    }
    let crown: Vec<bool> = d.class.iter().map(|c| d.crown_classes.contains(&c.name)).collect();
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
    let road_corridor = road_corridor_mask(w, n, x0, d.cell)?;
    let roof_id = names.iter().position(|n| n == "roof").map(|i| i as u8);
    let paved_id = names.iter().position(|n| n == "paved").map(|i| i as u8);
    {
        use rayon::prelude::*;
        class.par_chunks_mut(n).zip(under.par_chunks_mut(n)).enumerate().for_each(|(j, (c_row, u_row))| {
            let base = j * n;
            for i in 0..n {
                let k = base + i;
                let on_road = road_corridor[k];
                let mut first = true;
                let mut saw_roof = false;
                for (name_id, is_crown, rng, is) in &resolved {
                    let ok = rng.iter().all(|(v, lo, hi)| {
                        let x = v[k];
                        !x.is_nan() && (x as f64) >= *lo && (x as f64) < *hi
                    }) && is.iter().all(|(v, vals)| vals.contains(&v[k]));
                    if !ok {
                        continue;
                    }
                    if on_road && roof_id == Some(*name_id) {
                        saw_roof = true;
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
                if first && saw_roof {
                    if let Some(pid) = paved_id {
                        c_row[i] = pid;
                        u_row[i] = pid;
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
        for j in (0..cov.ny).rev() {
            img.extend(&cov.class[j * cov.nx..(j + 1) * cov.nx]);
        }
        std::fs::write(dir.join("cover.pgm"), img)?;
        std::fs::write(dir.join("cover.json"), serde_json::to_vec_pretty(&serde_json::json!({"names": cov.names, "cell": cov.cell, "x0": cov.x0, "y0": cov.y0}))?)?;
    }
    w.cover = Some(cov);
    Ok(())
}

fn road_corridor_mask(w: &World, n: usize, x0: f64, cell: f64) -> Result<Vec<bool>> {
    let mut mask = vec![false; n * n];
    let sw = map::street::StreetWidths::load()?;
    let mut strips = Vec::new();
    for c in w.facts.get("road") {
        if c.s("tunnel").is_some_and(|v| !v.eq_ignore_ascii_case("no")) {
            continue;
        }
        let Some(line) = c.line() else { continue };
        let cls = c.s("class").unwrap_or("");
        let resolved_cls = if cls.ends_with("_link") { "link" } else { cls };
        let (half, _) = sw.half_and_verge(cls, c.f("width"), c.f("lanes"));
        let pad = if matches!(resolved_cls, "motorway" | "trunk" | "primary" | "link") { 2.5 } else { 1.2 };
        let hw = half + pad;
        strips.push(gx::strip(line, hw, hw));
    }
    for kind in ["road_area", "bridge_area"] {
        for c in w.facts.get(kind) {
            if let Some(a) = c.area() {
                strips.push(a.clone());
            }
        }
    }
    for c in w.facts.get("rail") {
        if c.s("tunnel").is_some_and(|v| !v.eq_ignore_ascii_case("no")) {
            continue;
        }
        if let Some(line) = c.line() {
            strips.push(gx::strip(line, 3.0, 3.0));
        }
    }
    if strips.is_empty() {
        return Ok(mask);
    }
    for s in &strips {
        let rings: Vec<Vec<(f64, f64)>> = gx::rings_of(s)
            .iter()
            .map(|ring| ring.iter().map(|q| ((q[0] - x0) / cell, (q[1] - x0) / cell)).collect())
            .collect();
        map::scan::scan_fill(&rings, n as i64, n as i64, |i, j| mask[j as usize * n + i as usize] = true);
    }
    for c in w.facts.get("building") {
        if let Some(a) = c.area() {
            let rings: Vec<Vec<(f64, f64)>> = gx::rings_of(a)
                .iter()
                .map(|ring| ring.iter().map(|q| ((q[0] - x0) / cell, (q[1] - x0) / cell)).collect())
                .collect();
            map::scan::scan_fill(&rings, n as i64, n as i64, |i, j| mask[j as usize * n + i as usize] = false);
        }
    }
    Ok(mask)
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::claims::{ByKind, Claim, Geom};
    use map::ledger::Ledger;
    use map::proj::Proj;
    use map::raster::{Band, Raster};
    use observe::world::Place;

    #[test]
    fn highway_corridor_suppresses_roof_false_positives() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let road = Claim {
            kind: "road".into(),
            source: "osm".into(),
            unit: String::new(),
            fid: "r1".into(),
            priority: 1,
            attrs_only: false,
            geom: Geom::Line(vec![gx::P { x: -20.0, y: 0.0 }, gx::P { x: 20.0, y: 0.0 }]),
            attrs: serde_json::from_value(serde_json::json!({ "class": "motorway", "bridge": "yes" })).unwrap(),
        };
        let mut w = World::new(Place { lat: 0.0, lon: 0.0, half: 20.0, label: "test".into() }, ByKind::new(vec![road]), vec![], Ledger::default());
        let proj = Proj::new(0.0, 0.0);
        let mk = |src: &str, bands: Vec<&str>, data: Vec<Vec<f32>>| Raster {
            source: src.into(),
            bands: bands.into_iter().map(String::from).collect(),
            w: 40,
            h: 40,
            data: data.into_iter().map(Band::F32).collect(),
            merc: [-20.0, -20.0, 20.0, 20.0],
            proj: proj.clone(),
            shift: gx::P { x: 0.0, y: 0.0 },
        };
        let mut r = vec![120.0f32; 1600];
        let mut g = vec![120.0f32; 1600];
        let mut b = vec![120.0f32; 1600];
        let mut h = vec![6.0f32; 1600];
        for j in 30..40 {
            for i in 0..40 {
                let k = j * 40 + i;
                r[k] = 60.0;
                g[k] = 160.0;
                b[k] = 60.0;
                h[k] = 0.2;
            }
        }
        w.rasters.push(mk("ortho", vec!["red", "green", "blue"], vec![r, g, b]));
        w.rasters.push(mk("lidar", vec!["height"], vec![h]));
        run(&mut w).unwrap();
        let cov = w.cover.as_ref().unwrap();
        assert_ne!(cov.at(gx::P { x: 0.0, y: 0.0 }), Some("roof"));
        assert_eq!(cov.at(gx::P { x: 0.0, y: 0.0 }), Some("paved"));
    }

    #[test]
    fn fine_ortho_beats_coarse_land_cover_and_falls_back_when_absent() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let proj = Proj::new(0.0, 0.0);
        let mk = |src: &str, bands: Vec<&str>, data: Vec<Vec<f32>>| Raster {
            source: src.into(),
            bands: bands.into_iter().map(String::from).collect(),
            w: 20,
            h: 20,
            data: data.into_iter().map(Band::F32).collect(),
            merc: [-10.0, -10.0, 10.0, 10.0],
            proj: proj.clone(),
            shift: gx::P { x: 0.0, y: 0.0 },
        };
        let mut w = World::new(Place { lat: 0.0, lon: 0.0, half: 10.0, label: "test".into() }, ByKind::new(vec![]), vec![], Ledger::default());
        let mut r = vec![120.0f32; 400];
        let mut g = vec![120.0f32; 400];
        let mut b = vec![120.0f32; 400];
        for j in 10..20 {
            for i in 0..20 {
                let k = j * 20 + i;
                r[k] = 50.0;
                g[k] = 175.0;
                b[k] = 50.0;
            }
        }
        w.rasters.push(mk("ortho", vec!["red", "green", "blue"], vec![r, g, b]));
        w.rasters.push(mk("land_cover", vec!["class"], vec![vec![1.0; 400]]));
        w.rasters.push(mk("lidar", vec!["height"], vec![vec![0.1; 400]]));
        run(&mut w).unwrap();
        let cov = w.cover.as_ref().unwrap();
        assert_eq!(cov.at(gx::P { x: 0.0, y: -5.0 }), Some("vegetation"));

        let mut w_coarse = World::new(Place { lat: 0.0, lon: 0.0, half: 10.0, label: "test".into() }, ByKind::new(vec![]), vec![], Ledger::default());
        w_coarse.rasters.push(mk("land_cover", vec!["class"], vec![vec![1.0; 400]]));
        run(&mut w_coarse).unwrap();
        let cov_c = w_coarse.cover.as_ref().unwrap();
        assert_eq!(cov_c.at(gx::P { x: 0.0, y: -5.0 }), Some("paved"));
    }

    #[test]
    fn seg_ortho_low_veg_and_exg_resolve_lawn_over_coarse_flair() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let proj = Proj::new(0.0, 0.0);
        let mk = |src: &str, bands: Vec<&str>, data: Vec<Vec<f32>>| Raster {
            source: src.into(),
            bands: bands.into_iter().map(String::from).collect(),
            w: 20,
            h: 20,
            data: data.into_iter().map(Band::F32).collect(),
            merc: [-10.0, -10.0, 10.0, 10.0],
            proj: proj.clone(),
            shift: gx::P { x: 0.0, y: 0.0 },
        };
        let mut r = vec![120.0f32; 400];
        let mut g = vec![120.0f32; 400];
        let mut b = vec![120.0f32; 400];
        let mut seg = vec![0.0f32; 400];
        let mut flair = vec![1.0f32; 400];
        for j in 0..20 {
            for i in 0..20 {
                let k = j * 20 + i;
                if j >= 10 {
                    r[k] = 75.0;
                    g[k] = 135.0;
                    b[k] = 65.0;
                    seg[k] = 2.0;
                    flair[k] = 1.0;
                } else if i >= 10 {
                    r[k] = 60.0;
                    g[k] = 145.0;
                    b[k] = 60.0;
                    seg[k] = 0.0;
                    flair[k] = 2.0;
                } else {
                    r[k] = 160.0;
                    g[k] = 158.0;
                    b[k] = 155.0;
                    seg[k] = 0.0;
                    flair[k] = 1.0;
                }
            }
        }
        let mut w = World::new(Place { lat: 0.0, lon: 0.0, half: 10.0, label: "test".into() }, ByKind::new(vec![]), vec![], Ledger::default());
        w.rasters.push(mk("ortho", vec!["red", "green", "blue"], vec![r, g, b]));
        w.rasters.push(mk("seg_ortho", vec!["class"], vec![seg]));
        w.rasters.push(mk("land_cover_flair", vec!["class"], vec![flair]));
        w.rasters.push(mk("lidar", vec!["height"], vec![vec![0.1; 400]]));
        run(&mut w).unwrap();
        let cov = w.cover.as_ref().unwrap();
        assert_eq!(cov.at(gx::P { x: -5.0, y: -5.0 }), Some("vegetation"));
        assert_eq!(cov.at(gx::P { x: 5.0, y: 5.0 }), Some("vegetation"));
        assert_eq!(cov.at(gx::P { x: -5.0, y: 5.0 }), Some("gravel"));
    }

    #[test]
    fn shadow_vs_asphalt_and_road_impervious_priors_do_not_bleed() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let proj = Proj::new(0.0, 0.0);
        let mk = |src: &str, bands: Vec<&str>, data: Vec<Vec<f32>>| Raster {
            source: src.into(),
            bands: bands.into_iter().map(String::from).collect(),
            w: 40,
            h: 40,
            data: data.into_iter().map(Band::F32).collect(),
            merc: [-20.0, -20.0, 20.0, 20.0],
            proj: proj.clone(),
            shift: gx::P { x: 0.0, y: 0.0 },
        };
        let road = Claim {
            kind: "road".into(),
            source: "osm".into(),
            unit: String::new(),
            fid: "r1".into(),
            priority: 1,
            attrs_only: false,
            geom: Geom::Line(vec![gx::P { x: -20.0, y: 0.0 }, gx::P { x: 20.0, y: 0.0 }]),
            attrs: serde_json::from_value(serde_json::json!({ "class": "residential" })).unwrap(),
        };
        let mut w = World::new(Place { lat: 0.0, lon: 0.0, half: 20.0, label: "test".into() }, ByKind::new(vec![road]), vec![], Ledger::default());
        let mut r = vec![30.0f32; 1600];
        let mut g = vec![30.0f32; 1600];
        let mut b = vec![30.0f32; 1600];
        let mut h = vec![0.1f32; 1600];
        let mut seg = vec![0.0f32; 1600];
        let mut flair = vec![2.0f32; 1600];
        for j in 0..40 {
            let y = 20.0 - (j as f64 + 0.5);
            for i in 0..40 {
                let k = j * 40 + i;
                if y >= 10.0 {
                    h[k] = 5.0;
                    flair[k] = 0.0;
                    seg[k] = 1.0;
                    r[k] = 120.0;
                    g[k] = 110.0;
                    b[k] = 100.0;
                } else if y <= -8.0 {
                    r[k] = 20.0;
                    g[k] = 38.0;
                    b[k] = 20.0;
                    seg[k] = 2.0;
                    flair[k] = 9.0;
                } else if y >= -2.0 && y <= 2.0 {
                    r[k] = 30.0;
                    g[k] = 30.0;
                    b[k] = 30.0;
                    seg[k] = 0.0;
                    flair[k] = 3.0;
                }
            }
        }
        w.rasters.push(mk("ortho", vec!["red", "green", "blue"], vec![r, g, b]));
        w.rasters.push(mk("seg_ortho", vec!["class"], vec![seg]));
        w.rasters.push(mk("land_cover_flair", vec!["class"], vec![flair]));
        w.rasters.push(mk("lidar", vec!["height"], vec![h]));
        run(&mut w).unwrap();
        let cov = w.cover.as_ref().unwrap();
        assert_eq!(cov.at(gx::P { x: 0.0, y: 0.0 }), Some("paved"));
        assert_eq!(cov.at(gx::P { x: 0.0, y: -12.0 }), Some("vegetation"));
    }
}
