//! Learned per-building models: roof shape and storeys.
//!
//! Both are gradient-boosted trees (scikit-learn `HistGradientBoosting*`) trained by `tools/property/describer_models.py`
//! on this crate's own features ([`features`]), dumped from describer runs over the five training places, against the
//! registers there (roof shape: NRW LoD2 in Hiltrup, swissBUILDINGS3D in Uster; storeys: GWR in Uster, the
//! Massachusetts assessor in Needham, BD TOPO in Tournefeuille). They are scored on the five novel places
//! (`docs/evaluation.md`), which no model has seen. The trees are stored as JSON in `models/` and compiled in.
//!
//! A model names the features it reads; [`Gbdt::predict_raw`] looks them up by name, so the feature list can grow
//! without breaking a stored model. Missing values are NaN and go down each split's learned missing side.

use crate::json::{self, Json};
use crate::lidar::{Cloud, Grids, RoofFit, RoofShape};
use crate::scene::{point_in_polygon, signed_area, BuildingKind, Vec2};
use std::sync::OnceLock;

// ------------------------------------------------------------------------------------------------ trees

struct Tree {
    feat: Vec<i32>,
    thr: Vec<f64>,
    missing_left: Vec<bool>,
    left: Vec<u32>,
    right: Vec<u32>,
    value: Vec<f64>,
}

impl Tree {
    fn eval(&self, x: &[f32]) -> f64 {
        let mut n = 0usize;
        loop {
            let f = self.feat[n];
            if f < 0 {
                return self.value[n];
            }
            let v = x[f as usize];
            let go_left = if v.is_nan() { self.missing_left[n] } else { (v as f64) <= self.thr[n] };
            n = if go_left { self.left[n] } else { self.right[n] } as usize;
        }
    }
}

/// A gradient-boosted tree ensemble: a regressor (one output) or a classifier (one output per class, softmax).
pub struct Gbdt {
    /// Feature names, in the order the trees index them.
    pub features: Vec<String>,
    /// Class labels (empty for a regressor).
    pub classes: Vec<String>,
    baseline: Vec<f64>,
    /// Per boosting iteration, one tree per output.
    trees: Vec<Vec<Tree>>,
}

fn nums(j: Option<&Json>) -> Vec<f64> {
    j.and_then(Json::as_arr).map_or(Vec::new(), |a| a.iter().filter_map(Json::as_f64).collect())
}

impl Gbdt {
    pub fn from_json(text: &str) -> Result<Gbdt, String> {
        let j = json::parse(text)?;
        let strs = |k: &str| -> Vec<String> { j.get(k).and_then(Json::as_arr).map_or(Vec::new(), |a| a.iter().filter_map(|s| s.as_str().map(String::from)).collect()) };
        let features = strs("features");
        let classes = strs("classes");
        let baseline = nums(j.get("baseline"));
        let mut trees = Vec::new();
        for it in j.get("trees").and_then(Json::as_arr).ok_or("no trees")? {
            let mut per = Vec::new();
            for t in it.as_arr().ok_or("bad iteration")? {
                let tree = Tree {
                    feat: nums(t.get("f")).into_iter().map(|v| v as i32).collect(),
                    thr: nums(t.get("t")),
                    missing_left: nums(t.get("m")).into_iter().map(|v| v != 0.0).collect(),
                    left: nums(t.get("l")).into_iter().map(|v| v as u32).collect(),
                    right: nums(t.get("r")).into_iter().map(|v| v as u32).collect(),
                    value: nums(t.get("v")),
                };
                let n = tree.feat.len();
                if n == 0 || [tree.thr.len(), tree.missing_left.len(), tree.left.len(), tree.right.len(), tree.value.len()].iter().any(|&l| l != n) {
                    return Err("tree arrays differ in length".into());
                }
                per.push(tree);
            }
            trees.push(per);
        }
        let outputs = if classes.is_empty() { 1 } else { classes.len() };
        if baseline.len() != outputs || trees.iter().any(|t| t.len() != outputs) {
            return Err(format!("{} outputs, baseline {}, trees per iteration {:?}", outputs, baseline.len(), trees.first().map(|t| t.len())));
        }
        Ok(Gbdt { features, classes, baseline, trees })
    }

    /// Raw scores (regression value, or one logit per class) for the named feature row `row` (names in
    /// [`FEATURES`] order).
    pub fn predict_raw(&self, row: &[f32]) -> Vec<f64> {
        let x: Vec<f32> = self.features.iter().map(|n| FEATURES.iter().position(|f| f == n).map_or(f32::NAN, |i| row[i])).collect();
        let mut out = self.baseline.clone();
        for it in &self.trees {
            for (k, t) in it.iter().enumerate() {
                out[k] += t.eval(&x);
            }
        }
        out
    }

    /// Class probabilities (softmax of the raw scores).
    pub fn predict_proba(&self, row: &[f32]) -> Vec<f64> {
        let z = self.predict_raw(row);
        let m = z.iter().cloned().fold(f64::MIN, f64::max);
        let e: Vec<f64> = z.iter().map(|v| (v - m).exp()).collect();
        let s: f64 = e.iter().sum();
        e.into_iter().map(|v| v / s).collect()
    }
}

fn load(name: &str, text: &str) -> Option<Gbdt> {
    // `AREA_DESCRIBER_NO_MODELS` (training dumps) or an empty placeholder: the rules alone.
    if text.trim() == "{}" || std::env::var_os("AREA_DESCRIBER_NO_MODELS").is_some_and(|v| !v.is_empty()) {
        return None;
    }
    match Gbdt::from_json(text) {
        Ok(m) => {
            let unknown: Vec<&String> = m.features.iter().filter(|f| !FEATURES.contains(&f.as_str())).collect();
            if !unknown.is_empty() {
                eprintln!("area_describer: model {name} reads unknown features {unknown:?}; not used");
                return None;
            }
            Some(m)
        }
        Err(e) => {
            eprintln!("area_describer: model {name}: {e}; not used");
            None
        }
    }
}

/// The roof shape model (classes `flat`, `gable`, `hip`, `shed`, `complex`).
pub fn roof_model() -> Option<&'static Gbdt> {
    static M: OnceLock<Option<Gbdt>> = OnceLock::new();
    M.get_or_init(|| load("roof", include_str!("../models/roof.json"))).as_ref()
}

/// The storeys model (a regressor, rounded).
pub fn storeys_model() -> Option<&'static Gbdt> {
    static M: OnceLock<Option<Gbdt>> = OnceLock::new();
    M.get_or_init(|| load("storeys", include_str!("../models/storeys.json"))).as_ref()
}

// ------------------------------------------------------------------------------------------------ features

/// Every feature [`features`] computes, in row order. Models read a subset by name.
pub const FEATURES: &[&str] = &[
    // footprint
    "area", "perimeter", "compact", "elong", "n_vertices",
    // surface model over the footprint (0.5 m cells, 0.5 m in from the walls)
    "h10", "h25", "h50", "h75", "h90", "h98", "roof_h25", "roof_h98", "slope50", "flat_share", "mask_share", "veg_share", "returns_m2",
    // plane fit (`lidar::roof_of`)
    "fit_ok", "fit_flat", "fit_gable", "fit_hip", "fit_shed", "fit_complex", "fit_eave", "fit_ridge", "fit_rise", "fit_pitch", "fit_planes",
    "fit_cover", "fit_rms", "fit_points", "fit_mask_cover", "fit_wing_share", "fit_wing_rise", "p1_share", "p1_slope", "p2_share", "p2_slope",
    "p3_share", "p3_slope", "p12_az", "p1_axis",
    // roof returns: normals (12 nearest), where the slopes face against the long axis, plane groups, profiles
    "n_pts", "planar_share", "multi_return", "flat_share_pc", "tilt25", "tilt50", "tilt75", "across", "along", "diag", "across_bal",
    "along_bal", "az0", "az1", "az2", "az3", "az4", "az5", "az6", "az7", "groups", "relief", "end_drop", "side_asym", "centre_rise",
    // storeys context
    "eave", "storey_cut", "storeys_rule", "kind_house", "kind_terrace", "kind_apartments", "kind_other",
    // survey and country
    "raster", "classified", "density", "is_us", "is_ch", "is_fr", "is_de", "is_nl",
];

pub fn feature_index(name: &str) -> usize {
    FEATURES.iter().position(|f| *f == name).unwrap_or_else(|| panic!("no feature {name}"))
}

/// Country of a square, from the registers that covered it (else borders), for the conventions that differ by
/// country (what a register counts as a storey).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Country {
    Us,
    Ch,
    Fr,
    De,
    Nl,
    Other,
}

fn pct(sorted: &[f32], q: f32) -> f32 {
    if sorted.is_empty() {
        return f32::NAN;
    }
    sorted[((sorted.len() - 1) as f32 * q).round() as usize]
}

fn dist_boundary(p: Vec2, poly: &[Vec2]) -> f32 {
    let mut best = f32::MAX;
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let l2 = dx * dx + dy * dy;
        let t = if l2 > 0.0 { (((p.x - a.x) * dx + (p.y - a.y) * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
        best = best.min((p.x - a.x - t * dx).hypot(p.y - a.y - t * dy));
    }
    best
}

/// Minimum-area bounding rectangle over the footprint's edge directions: (centre, unit long axis, half length,
/// half width).
fn min_rect(fp: &[Vec2]) -> (Vec2, Vec2, f32, f32) {
    let mut best = (f32::MAX, Vec2::new(0.0, 0.0), Vec2::new(1.0, 0.0), 0.0, 0.0);
    for i in 0..fp.len() {
        let (a, b) = (fp[i], fp[(i + 1) % fp.len()]);
        let l = (b.x - a.x).hypot(b.y - a.y);
        if l < 0.2 {
            continue;
        }
        let d = Vec2::new((b.x - a.x) / l, (b.y - a.y) / l);
        let n = Vec2::new(-d.y, d.x);
        let (mut u0, mut u1, mut v0, mut v1) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
        for p in fp {
            let (u, v) = (p.x * d.x + p.y * d.y, p.x * n.x + p.y * n.y);
            u0 = u0.min(u);
            u1 = u1.max(u);
            v0 = v0.min(v);
            v1 = v1.max(v);
        }
        let area = (u1 - u0) * (v1 - v0);
        if area < best.0 {
            let (uc, vc) = ((u0 + u1) / 2.0, (v0 + v1) / 2.0);
            let c = Vec2::new(uc * d.x + vc * n.x, uc * d.y + vc * n.y);
            best = if u1 - u0 >= v1 - v0 { (area, c, d, (u1 - u0) / 2.0, (v1 - v0) / 2.0) } else { (area, c, n, (v1 - v0) / 2.0, (u1 - u0) / 2.0) };
        }
    }
    (best.1, best.2, best.3, best.4)
}

/// Eigenvalues (ascending) and the eigenvector of the smallest, of a symmetric 3x3 matrix (Jacobi rotations).
fn eig3_min(m: [[f64; 3]; 3]) -> ([f64; 3], [f64; 3]) {
    let mut a = m;
    let mut v = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    for _ in 0..30 {
        let off = a[0][1].abs() + a[0][2].abs() + a[1][2].abs();
        if off < 1e-12 {
            break;
        }
        for (p, q) in [(0usize, 1usize), (0, 2), (1, 2)] {
            if a[p][q].abs() < 1e-15 {
                continue;
            }
            let theta = (a[q][q] - a[p][p]) / (2.0 * a[p][q]);
            let t = theta.signum() / (theta.abs() + (theta * theta + 1.0).sqrt());
            let t = if theta == 0.0 { 1.0 } else { t };
            let c = 1.0 / (t * t + 1.0).sqrt();
            let s = t * c;
            for k in 0..3 {
                let (akp, akq) = (a[k][p], a[k][q]);
                a[k][p] = c * akp - s * akq;
                a[k][q] = s * akp + c * akq;
            }
            for k in 0..3 {
                let (apk, aqk) = (a[p][k], a[q][k]);
                a[p][k] = c * apk - s * aqk;
                a[q][k] = s * apk + c * aqk;
            }
            for k in 0..3 {
                let (vkp, vkq) = (v[k][p], v[k][q]);
                v[k][p] = c * vkp - s * vkq;
                v[k][q] = s * vkp + c * vkq;
            }
        }
    }
    let mut idx = [0usize, 1, 2];
    idx.sort_by(|&i, &j| a[i][i].total_cmp(&a[j][j]));
    let w = [a[idx[0]][idx[0]], a[idx[1]][idx[1]], a[idx[2]][idx[2]]];
    let k = idx[0];
    (w, [v[0][k], v[1][k], v[2][k]])
}

/// 4-connected components of `cells` (grid coordinates), sizes.
fn component_sizes(cells: &[(i32, i32)]) -> Vec<usize> {
    use std::collections::HashSet;
    let set: HashSet<(i32, i32)> = cells.iter().copied().collect();
    let mut seen: HashSet<(i32, i32)> = HashSet::new();
    let mut out = Vec::new();
    for &c in &set {
        if !seen.insert(c) {
            continue;
        }
        let mut stack = vec![c];
        let mut n = 0;
        while let Some((x, y)) = stack.pop() {
            n += 1;
            for d in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let q = (x + d.0, y + d.1);
                if set.contains(&q) && seen.insert(q) {
                    stack.push(q);
                }
            }
        }
        out.push(n);
    }
    out
}

/// Context the storeys features need from the whole place.
#[derive(Clone, Copy, Debug)]
pub struct Context {
    pub country: Country,
    pub kind: BuildingKind,
    /// The eave `real::apply_lidar` settles on (wing and upper-storey corrections), NaN without a fit.
    pub eave: f32,
    /// The place's one-storey cut (`lidar::storey_cut`), NaN until known.
    pub cut: f32,
}

/// One row of [`FEATURES`] for a footprint (map metres, before any shift). NaN where a value cannot be measured.
pub fn features(cloud: &Cloud, g: &Grids, footprint: &[Vec2], fit: Option<&RoofFit>, ctx: Context) -> Vec<f32> {
    let mut f = vec![f32::NAN; FEATURES.len()];
    let mut set = |name: &str, v: f32| f[feature_index(name)] = v;
    let area = signed_area(footprint).abs();
    let perim: f32 = (0..footprint.len()).map(|i| {
        let (a, b) = (footprint[i], footprint[(i + 1) % footprint.len()]);
        (b.x - a.x).hypot(b.y - a.y)
    }).sum();
    let (rc, axis, hl, hw) = min_rect(footprint);
    set("area", area);
    set("perimeter", perim);
    set("compact", 4.0 * std::f32::consts::PI * area / (perim * perim).max(1e-6));
    set("elong", hl / hw.max(0.05));
    set("n_vertices", footprint.len() as f32);
    let kind = |k: BuildingKind| if ctx.kind == k { 1.0 } else { 0.0 };
    set("kind_house", kind(BuildingKind::House));
    set("kind_terrace", kind(BuildingKind::Terrace));
    set("kind_apartments", kind(BuildingKind::Apartments));
    set("kind_other", if matches!(ctx.kind, BuildingKind::House | BuildingKind::Terrace | BuildingKind::Apartments) { 0.0 } else { 1.0 });
    let c = |k: Country| if ctx.country == k { 1.0 } else { 0.0 };
    set("is_us", c(Country::Us));
    set("is_ch", c(Country::Ch));
    set("is_fr", c(Country::Fr));
    set("is_de", c(Country::De));
    set("is_nl", c(Country::Nl));
    set("raster", if g.raster { 1.0 } else { 0.0 });
    set("classified", if g.classified { 1.0 } else { 0.0 });
    set("density", g.density);
    set("eave", ctx.eave);
    set("storey_cut", ctx.cut);
    if ctx.eave.is_finite() && ctx.cut.is_finite() {
        set("storeys_rule", crate::lidar::storeys_from_eave_cut(ctx.eave, ctx.cut) as f32);
    }

    // Plane fit.
    let shift = match fit {
        Some(fit) => fit.shift,
        None => crate::lidar::register(g, footprint, 2.5).0,
    };
    set("fit_ok", if fit.is_some() { 1.0 } else { 0.0 });
    if let Some(fit) = fit {
        let one = |s: RoofShape| if fit.shape == s { 1.0 } else { 0.0 };
        set("fit_flat", one(RoofShape::Flat));
        set("fit_gable", one(RoofShape::Gabled));
        set("fit_hip", one(RoofShape::Hipped));
        set("fit_shed", one(RoofShape::Skillion));
        set("fit_complex", one(RoofShape::Complex));
        set("fit_eave", fit.eave_m);
        set("fit_ridge", fit.ridge_m);
        set("fit_rise", fit.ridge_m - fit.eave_m);
        set("fit_pitch", fit.pitch_deg);
        set("fit_planes", fit.planes.len() as f32);
        set("fit_cover", fit.cover);
        set("fit_rms", fit.fit_rms_m);
        set("fit_points", fit.points as f32);
        set("fit_mask_cover", fit.mask_cover);
        set("fit_wing_share", fit.wing_share);
        set("fit_wing_rise", fit.wing_eave_m.map_or(f32::NAN, |w| w - fit.eave_m));
        for (k, p) in fit.planes.iter().take(3).enumerate() {
            set(["p1_share", "p2_share", "p3_share"][k], p.share);
            set(["p1_slope", "p2_slope", "p3_slope"][k], p.slope_deg);
        }
        if fit.planes.len() >= 2 {
            let d = (fit.planes[0].azimuth_deg - fit.planes[1].azimuth_deg).rem_euclid(360.0);
            set("p12_az", d.min(360.0 - d));
        }
        if let Some(p) = fit.planes.first() {
            // Bearing (0 = north, clockwise) of the long axis, folded against the plane's facing to 0..90.
            let ax = axis.x.atan2(axis.y).to_degrees();
            let d = (p.azimuth_deg - ax).rem_euclid(180.0);
            set("p1_axis", d.min(180.0 - d));
        }
    }

    // Cells and returns inside the footprint, 0.5 m in from the walls where that leaves 6 m2.
    let cells = g.cells_in(footprint, shift);
    if cells.is_empty() {
        return f;
    }
    let local = |p: Vec2| Vec2::new(p.x - shift.x, p.y - shift.y);
    let eroded = area - perim * 0.5 >= 6.0;
    let inner = |p: Vec2| -> bool {
        let q = local(p);
        point_in_polygon(q, footprint) && (!eroded || dist_boundary(q, footprint) >= 0.5)
    };
    let in_cells: Vec<usize> = cells.iter().copied().filter(|&c| inner(g.centre(c))).collect();
    let in_cells = if in_cells.len() >= 4 { in_cells } else { cells.clone() };
    let mut v: Vec<f32> = in_cells.iter().map(|&c| g.ndsm[c]).collect();
    v.sort_by(|a, b| a.total_cmp(b));
    for (name, q) in [("h10", 0.10), ("h25", 0.25), ("h50", 0.5), ("h75", 0.75), ("h90", 0.9), ("h98", 0.98)] {
        set(name, pct(&v, q));
    }
    let roofv: Vec<f32> = v.iter().copied().filter(|h| *h > 1.5).collect();
    if roofv.len() >= 10 {
        set("roof_h25", pct(&roofv, 0.25));
        set("roof_h98", pct(&roofv, 0.98));
    } else {
        set("roof_h25", pct(&v, 0.25));
        set("roof_h98", pct(&v, 0.98));
    }
    let mut slopes: Vec<f32> = Vec::with_capacity(in_cells.len());
    for &c in &in_cells {
        let (i, j) = (c % g.w, c / g.w);
        if i == 0 || j == 0 || i + 1 >= g.w || j + 1 >= g.h {
            continue;
        }
        let dx = (g.dsm[c + 1] - g.dsm[c - 1]) / (2.0 * g.cell);
        let dy = (g.dsm[c + g.w] - g.dsm[c - g.w]) / (2.0 * g.cell);
        slopes.push(dx.hypot(dy).atan().to_degrees());
    }
    slopes.sort_by(|a, b| a.total_cmp(b));
    set("slope50", pct(&slopes, 0.5));
    set("flat_share", if slopes.is_empty() { f32::NAN } else { slopes.iter().filter(|s| **s < 8.0).count() as f32 / slopes.len() as f32 });
    let n = in_cells.len() as f32;
    set("mask_share", in_cells.iter().filter(|&&c| g.building[c]).count() as f32 / n);
    set("veg_share", in_cells.iter().filter(|&&c| g.veg[c]).count() as f32 / n);
    set("returns_m2", in_cells.iter().map(|&c| g.returns[c] as f32).sum::<f32>() / (n * g.cell * g.cell));

    // Roof returns: above 1 m, not ground, inside the eroded footprint; then the top layer only (within 1 m of the
    // highest return of their cell: walls and annexes under eaves drop out).
    let mut pts: Vec<(usize, f32, f32, f32)> = Vec::new(); // (cell, x, y, h)
    let mut multi = 0usize;
    for &c in &cells {
        for &pi in &g.cell_pts[g.cell_start[c] as usize..g.cell_start[c + 1] as usize] {
            let p = &cloud.points[pi as usize];
            let h = g.hag[pi as usize];
            if !h.is_finite() || h <= 1.0 || p.class == 2 || crate::lidar::class::is_noise(p.class) || !inner(Vec2::new(p.x, p.y)) {
                continue;
            }
            pts.push((c, p.x, p.y, h));
            multi += (p.nret > 1) as usize;
        }
    }
    if pts.len() < 30 {
        return f;
    }
    set("multi_return", multi as f32 / pts.len() as f32);
    {
        use std::collections::HashMap;
        let mut top: HashMap<usize, f32> = HashMap::new();
        for &(c, _, _, h) in &pts {
            let t = top.entry(c).or_insert(f32::MIN);
            *t = t.max(h);
        }
        pts.retain(|&(c, _, _, h)| h >= top[&c] - 1.0);
    }
    if pts.len() < 30 {
        return f;
    }
    set("n_pts", pts.len() as f32);
    // Normals: PCA over the 12 nearest (in plan) on a 0.5 m bucket grid.
    let (bx0, by0) = pts.iter().fold((f32::MAX, f32::MAX), |(a, b), p| (a.min(p.1), b.min(p.2)));
    let key = |x: f32, y: f32| (((x - bx0) / 0.5).floor() as i32, ((y - by0) / 0.5).floor() as i32);
    let mut buckets: std::collections::HashMap<(i32, i32), Vec<usize>> = std::collections::HashMap::new();
    for (k, p) in pts.iter().enumerate() {
        buckets.entry(key(p.1, p.2)).or_default().push(k);
    }
    const K: usize = 12;
    let mut normals: Vec<([f64; 3], f64)> = Vec::with_capacity(pts.len());
    let mut cand: Vec<(f32, usize)> = Vec::new();
    for p in &pts {
        let (ci, cj) = key(p.1, p.2);
        let mut r = 1;
        loop {
            cand.clear();
            for dj in -r..=r {
                for di in -r..=r {
                    if let Some(b) = buckets.get(&(ci + di, cj + dj)) {
                        for &k in b {
                            let q = &pts[k];
                            cand.push(((q.1 - p.1).powi(2) + (q.2 - p.2).powi(2), k));
                        }
                    }
                }
            }
            // Exact once the k-th nearest lies within the searched ring's inner radius.
            if cand.len() >= K || r >= 8 {
                cand.sort_by(|a, b| a.0.total_cmp(&b.0));
                let kth = cand.get(K.min(cand.len()) - 1).map_or(0.0, |c| c.0.sqrt());
                if kth <= r as f32 * 0.5 || r >= 8 {
                    break;
                }
            }
            r += 1;
        }
        let nn = &cand[..K.min(cand.len())];
        let m = nn.len() as f64;
        let (mut sx, mut sy, mut sz) = (0.0, 0.0, 0.0);
        for &(_, k) in nn {
            sx += pts[k].1 as f64;
            sy += pts[k].2 as f64;
            sz += pts[k].3 as f64;
        }
        let (mx, my, mz) = (sx / m, sy / m, sz / m);
        let mut cv = [[0.0f64; 3]; 3];
        for &(_, k) in nn {
            let d = [pts[k].1 as f64 - mx, pts[k].2 as f64 - my, pts[k].3 as f64 - mz];
            for a in 0..3 {
                for b in 0..3 {
                    cv[a][b] += d[a] * d[b] / m;
                }
            }
        }
        let (w, mut nv) = eig3_min(cv);
        if nv[2] < 0.0 {
            nv = [-nv[0], -nv[1], -nv[2]];
        }
        let curv = w[0] / (w[0] + w[1] + w[2]).max(1e-9);
        normals.push((nv, curv));
    }
    let mut planar: Vec<bool> = normals.iter().map(|n| n.1 < 0.02).collect();
    if planar.iter().filter(|p| **p).count() < 20 {
        planar = normals.iter().map(|n| n.1 < 0.05).collect();
    }
    set("planar_share", planar.iter().filter(|p| **p).count() as f32 / pts.len() as f32);
    let sel: Vec<usize> = (0..pts.len()).filter(|&k| planar[k]).collect();
    if sel.len() < 10 {
        return f;
    }
    const FLAT_DEG: f32 = 10.0;
    let tilt: Vec<f32> = sel.iter().map(|&k| (normals[k].0[2].clamp(-1.0, 1.0) as f32).acos().to_degrees()).collect();
    let sloped: Vec<usize> = (0..sel.len()).filter(|&i| tilt[i] >= FLAT_DEG).collect();
    set("flat_share_pc", 1.0 - sloped.len() as f32 / sel.len() as f32);
    if sloped.len() >= 10 {
        let mut t: Vec<f32> = sloped.iter().map(|&i| tilt[i]).collect();
        t.sort_by(|a, b| a.total_cmp(b));
        set("tilt25", pct(&t, 0.25));
        set("tilt50", pct(&t, 0.5));
        set("tilt75", pct(&t, 0.75));
    } else {
        set("tilt25", 0.0);
        set("tilt50", 0.0);
        set("tilt75", 0.0);
    }
    // Facing (downhill, radians from east, counter-clockwise) against the long axis.
    let ax = axis.y.atan2(axis.x);
    let mut b8 = [0f32; 8];
    let mut a8 = [0f32; 8];
    let mut abin = Vec::with_capacity(sloped.len());
    for &i in &sloped {
        let n = normals[sel[i]].0;
        let az = (n[1] as f32).atan2(n[0] as f32);
        let rel = (az - ax).rem_euclid(std::f32::consts::TAU).to_degrees();
        b8[(((rel + 22.5) % 360.0) / 45.0) as usize % 8] += 1.0;
        let ab = (((az.to_degrees().rem_euclid(360.0) + 22.5) % 360.0) / 45.0) as usize % 8;
        a8[ab] += 1.0;
        abin.push(ab);
    }
    let tot = (b8.iter().sum::<f32>()).max(1.0);
    set("across", (b8[2] + b8[6]) / tot);
    set("along", (b8[0] + b8[4]) / tot);
    set("diag", (b8[1] + b8[3] + b8[5] + b8[7]) / tot);
    set("across_bal", b8[2].min(b8[6]) / b8[2].max(b8[6]).max(1.0));
    set("along_bal", b8[0].min(b8[4]) / b8[0].max(b8[4]).max(1.0));
    let k0 = (0..8).max_by(|&a, &b| a8[a].total_cmp(&a8[b]).then(b.cmp(&a))).unwrap_or(0);
    for i in 0..8 {
        set(["az0", "az1", "az2", "az3", "az4", "az5", "az6", "az7"][i], a8[(k0 + i) % 8] / tot);
    }
    // Plane groups: facing bin x 4-connectivity on a 0.5 m grid.
    let mut groups = 0;
    if sloped.len() >= 10 {
        let mut sizes = Vec::new();
        for b in 0..8 {
            let cells: Vec<(i32, i32)> = sloped.iter().zip(&abin).filter(|(_, ab)| **ab == b).map(|(&i, _)| {
                let p = &pts[sel[i]];
                key(p.1, p.2)
            }).collect();
            let mut uniq = cells;
            uniq.sort();
            uniq.dedup();
            sizes.extend(component_sizes(&uniq));
        }
        let tot_c: usize = sizes.iter().sum();
        let min = (0.05 * tot_c as f32).max(4.0);
        groups = sizes.iter().filter(|&&s| s as f32 >= min).count();
    }
    set("groups", groups as f32);
    // Height profiles along the long axis (centre strip) and across it.
    let rcs = Vec2::new(rc.x + shift.x, rc.y + shift.y);
    let nrm = Vec2::new(-axis.y, axis.x);
    let mut z: Vec<f32> = sel.iter().map(|&k| pts[k].3).collect();
    let uv: Vec<(f32, f32)> = sel.iter().map(|&k| {
        let (dx, dy) = (pts[k].1 - rcs.x, pts[k].2 - rcs.y);
        (dx * axis.x + dy * axis.y, dx * nrm.x + dy * nrm.y)
    }).collect();
    let zs = z.clone();
    z.sort_by(|a, b| a.total_cmp(b));
    let (lo, hi) = (pct(&z, 0.05), pct(&z, 0.98));
    set("relief", hi - lo);
    let q_of = |idx: &[usize], q: f32| -> Option<f32> {
        if idx.len() < 3 {
            return None;
        }
        let mut v: Vec<f32> = idx.iter().map(|&i| zs[i]).collect();
        v.sort_by(|a, b| a.total_cmp(b));
        Some(pct(&v, q))
    };
    let strip: Vec<usize> = (0..uv.len()).filter(|&i| uv[i].1.abs() < 0.25 * hw).collect();
    if strip.len() >= 10 && hi - lo > 0.5 {
        let mid: Vec<usize> = strip.iter().copied().filter(|&i| uv[i].0.abs() < 0.3 * hl).collect();
        let ends: Vec<usize> = strip.iter().copied().filter(|&i| uv[i].0.abs() > 0.75 * hl).collect();
        let zm = q_of(&mid, 0.9).unwrap_or(hi);
        let ze = q_of(&ends, 0.9).unwrap_or(lo);
        set("end_drop", (zm - ze) / (hi - lo));
    } else {
        set("end_drop", 0.0);
    }
    let acr: Vec<usize> = (0..uv.len()).filter(|&i| uv[i].0.abs() < 0.5 * hl).collect();
    if acr.len() >= 10 && hi - lo > 0.5 {
        let left: Vec<usize> = acr.iter().copied().filter(|&i| uv[i].1 < -0.6 * hw).collect();
        let right: Vec<usize> = acr.iter().copied().filter(|&i| uv[i].1 > 0.6 * hw).collect();
        let cen: Vec<usize> = acr.iter().copied().filter(|&i| uv[i].1.abs() < 0.2 * hw).collect();
        let zl = q_of(&left, 0.5).unwrap_or(lo);
        let zr = q_of(&right, 0.5).unwrap_or(lo);
        let zc = q_of(&cen, 0.5).unwrap_or(lo);
        set("side_asym", (zl - zr).abs() / (hi - lo));
        set("centre_rise", (zc - (zl + zr) / 2.0) / (hi - lo));
    } else {
        set("side_asym", 0.0);
        set("centre_rise", 0.0);
    }
    f
}

/// The scene roof shape for a model class label.
pub fn shape_of_class(c: &str) -> Option<crate::scene::RoofShape> {
    use crate::scene::RoofShape as S;
    Some(match c {
        "flat" => S::Flat,
        "gable" => S::Gabled,
        "hip" => S::Hipped,
        "shed" => S::Skillion,
        "complex" => S::Complex,
        _ => return None,
    })
}

/// Where `AREA_DESCRIBER_DUMP` names a folder, one JSON line per building (footprint in map metres, kind, feature
/// row) is appended to `<folder>/buildings.jsonl` for training (`tools/property/describer_models.py`).
pub fn dump(rows: &[(Vec<Vec2>, BuildingKind, Vec<f32>)]) {
    let Some(dir) = std::env::var_os("AREA_DESCRIBER_DUMP").filter(|d| !d.is_empty()) else { return };
    let dir = std::path::PathBuf::from(dir);
    let _ = std::fs::create_dir_all(&dir);
    let mut s = String::new();
    s.push_str(&format!("{{\"features\":[{}]}}\n", FEATURES.iter().map(|f| format!("\"{f}\"")).collect::<Vec<_>>().join(",")));
    for (fp, kind, row) in rows {
        let pts: Vec<String> = fp.iter().map(|p| format!("[{:.2},{:.2}]", p.x, p.y)).collect();
        let vals: Vec<String> = row.iter().map(|v| if v.is_finite() { format!("{v:.4}") } else { "null".into() }).collect();
        s.push_str(&format!("{{\"fp\":[{}],\"kind\":\"{:?}\",\"f\":[{}]}}\n", pts.join(","), kind, vals.join(",")));
    }
    let _ = std::fs::write(dir.join("buildings.jsonl"), s);
}

// ------------------------------------------------------------------------------------------------ ground surface

/// Ground surface model grid, metres per cell.
pub const SURF_MPP: f64 = 0.4;
/// Input planes of the ground surface model, each 0-255: red, green, blue, near-infrared, near-infrared present,
/// building (lean-masked roofs), mapped way, mapped water, height above ground (5 cm steps to 12.75 m; 0 without a
/// cloud).
pub const SURF_IN: usize = 9;

/// The height above ground of the square, from the cloud registered onto the footprints as `real::apply_lidar` does
/// it, for the ground surface model (which runs on the photo, before the cloud is applied).
pub struct Ndsm {
    ox: f32,
    oy: f32,
    cell: f32,
    w: usize,
    h: usize,
    v: Vec<f32>,
}

impl Ndsm {
    pub fn of(cloud: &Cloud, m: &crate::scene::Scene) -> Ndsm {
        let g0 = Grids::new(cloud);
        let houses: Vec<&[Vec2]> = m.buildings.iter().filter(|b| !matches!(b.kind, BuildingKind::Shed)).map(|b| b.footprint.as_slice()).collect();
        let shift = crate::lidar::registration(&g0, &houses, 3.0);
        let mut c = cloud.clone();
        c.translate(Vec2::new(-shift.x, -shift.y));
        let g = Grids::new(&c);
        Ndsm { ox: g.ox, oy: g.oy, cell: g.cell, w: g.w, h: g.h, v: g.ndsm }
    }
    pub fn at(&self, x: f32, y: f32) -> f32 {
        let i = ((x - self.ox) / self.cell).floor();
        let j = ((y - self.oy) / self.cell).floor();
        if i < 0.0 || j < 0.0 || i as usize >= self.w || j as usize >= self.h {
            return 0.0;
        }
        self.v[j as usize * self.w + i as usize]
    }
}
/// Output classes of the ground surface model.
pub const SURF_CLASSES: [&str; 4] = ["paved", "pervious", "water", "bare"];

/// The model input on the [`SURF_MPP`] grid (row 0 north), `SURF_IN` planes: an average of the photo pixels in each
/// cell where the photo is finer, bilinear where it is coarser. Masks are per photo pixel.
pub fn surface_input(a: &crate::aerial::Aerial, bmask: &[bool], wmask: &[bool], water: &[bool], ndsm: Option<&Ndsm>) -> (usize, usize, Vec<u8>) {
    let mpp = a.m_per_px();
    let n = (a.size / SURF_MPP).round() as usize;
    let mut out = vec![0u8; SURF_IN * n * n];
    let nir = a.has_nir();
    let plane = |i: usize, k: usize| -> f32 {
        match k {
            0..=2 => a.rgb[i * 3 + k] as f32,
            3 => a.nir[i] as f32,
            4 => if nir { 255.0 } else { 0.0 },
            5 => if bmask[i] { 255.0 } else { 0.0 },
            6 => if wmask[i] { 255.0 } else { 0.0 },
            7 => if water[i] { 255.0 } else { 0.0 },
            _ => 0.0, // height: per cell below
        }
    };
    let (w, h) = (a.w, a.h);
    for j in 0..n {
        for i in 0..n {
            let mut acc = [0f32; SURF_IN];
            if mpp <= SURF_MPP {
                // Photo pixels whose centres fall in the cell.
                let (x0, x1) = (i as f64 * SURF_MPP, (i + 1) as f64 * SURF_MPP);
                let (y0, y1) = (j as f64 * SURF_MPP, (j + 1) as f64 * SURF_MPP);
                let (c0, c1) = (((x0 / mpp) - 0.5).ceil().max(0.0) as usize, (((x1 / mpp) - 0.5).ceil().max(0.0) as usize).min(w));
                let (r0, r1) = (((y0 / mpp) - 0.5).ceil().max(0.0) as usize, (((y1 / mpp) - 0.5).ceil().max(0.0) as usize).min(h));
                let mut cnt = 0f32;
                for r in r0..r1.max(r0 + 1).min(h) {
                    for c in c0..c1.max(c0 + 1).min(w) {
                        let px = r * w + c;
                        for (k, v) in acc.iter_mut().enumerate() {
                            *v += plane(px, k);
                        }
                        cnt += 1.0;
                    }
                }
                for v in &mut acc {
                    *v /= cnt.max(1.0);
                }
            } else {
                let (fx, fy) = (((i as f64 + 0.5) * SURF_MPP / mpp - 0.5).max(0.0), ((j as f64 + 0.5) * SURF_MPP / mpp - 0.5).max(0.0));
                let (c0, r0) = ((fx.floor() as usize).min(w - 1), (fy.floor() as usize).min(h - 1));
                let (c1, r1) = ((c0 + 1).min(w - 1), (r0 + 1).min(h - 1));
                let (tx, ty) = ((fx - c0 as f64) as f32, (fy - r0 as f64) as f32);
                for (k, v) in acc.iter_mut().enumerate() {
                    let top = plane(r0 * w + c0, k) * (1.0 - tx) + plane(r0 * w + c1, k) * tx;
                    let bot = plane(r1 * w + c0, k) * (1.0 - tx) + plane(r1 * w + c1, k) * tx;
                    *v = top * (1.0 - ty) + bot * ty;
                }
            }
            if let Some(nd) = ndsm {
                acc[8] = nd.at(((i as f64 + 0.5) * SURF_MPP) as f32, (a.size - (j as f64 + 0.5) * SURF_MPP) as f32) * 20.0;
            }
            for (k, v) in acc.iter().enumerate() {
                out[k * n * n + j * n + i] = v.round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    (n, n, out)
}

/// Where `AREA_DESCRIBER_DUMP` names a folder, the ground model's input is written there for training:
/// `surface.json` (grid, photo resolution and shift) and `surface.bin` (`SURF_IN` planes of u8, row 0 north).
pub fn dump_surface(a: &crate::aerial::Aerial, n: usize, input: &[u8], shift_m: (f64, f64)) {
    let Some(dir) = std::env::var_os("AREA_DESCRIBER_DUMP").filter(|d| !d.is_empty()) else { return };
    let dir = std::path::PathBuf::from(dir);
    let _ = std::fs::create_dir_all(&dir);
    let meta = format!(
        "{{\"n\":{n},\"planes\":{SURF_IN},\"mpp\":{SURF_MPP},\"size\":{},\"photo_mpp\":{},\"shift_m\":[{},{}],\"date\":\"{}\"}}",
        a.size, a.m_per_px(), shift_m.0, shift_m.1, a.date
    );
    let _ = std::fs::write(dir.join("surface.json"), meta);
    let _ = std::fs::write(dir.join("surface.bin"), input);
}
