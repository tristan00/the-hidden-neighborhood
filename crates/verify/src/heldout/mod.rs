//! Held-out verification: for each holdout in `defs/verify.toml`, the place is rebuilt with one
//! source's claims of one kind (or one raster) withheld (from the facts, and that kind from the
//! evidence inside the square, so no measured value can see it). What the builder made is compared
//! with what was withheld. The builder never reads this.
//!
//! Every comparison reports its counts and, beside each number, a trivial baseline (EVL-068): the
//! commonest class, the median value, points spread evenly at the map's own density, every lot line
//! a fence, every block one building or one lot. A holdout whose truth does not exist at the place
//! says which truth it needs (`needs`) instead of a number.
//!
//! An attribute holdout withholds the attributes from the evidence inside the square too (measured
//! values such as a class's most common roof shape are read from evidence around the place). A
//! holdout may stop the rebuild after the concept `until` when nothing later changes what it compares.
//!
//! Before anything is built, the guards of `split` run: a test place with a development site too
//! near, a definition value measured on a test place, or a builder source reading the verification
//! photo services fails the run. A `regime` (EVL-083) withholds whole source families from every
//! build of the run (the map with every source too), to show how a place without them degrades.

mod buildings;
mod cover;
mod lots;
mod matching;
mod objects;
mod regimes;
mod roofs3d;
pub mod split;
mod stats;
mod streets;

use anyhow::Result;
use geo::Intersects;
use map::claims::{matches, Claim};
use map::gx::{self, P};
use map::ledger::Ledger;
use observe::build;
use observe::world::{Place, World};
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Def {
    holdout: Vec<Holdout>,
    regime: Vec<regimes::Regime>,
    pub(crate) split: split::SplitDef,
    /// spacing (m) of samples along withheld lines
    pub(crate) sample: f64,
    /// a map building covering more than this share of a withheld footprint stands on it
    pub(crate) building_match: f64,
    /// two areas are one object above this intersection over union
    pub(crate) match_iou: f64,
    /// an area is found / right when the other side covers at least this share of it
    pub(crate) cover_share: f64,
    /// a withheld area is split when two map areas each hold at least this share of it
    pub(crate) split_share: f64,
    /// a matched pair fits well at or above this intersection over union
    pub(crate) good_iou: f64,
    /// storeys within one: a difference under this
    pub(crate) within_one: f64,
    /// how many faces each roof form has
    pub(crate) roof_faces: std::collections::BTreeMap<String, f64>,
    /// decimals kept in the report's numbers, and in its timings (seconds)
    decimals: i32,
    seconds_decimals: i32,
}

static D: std::sync::OnceLock<Def> = std::sync::OnceLock::new();
pub(crate) fn def() -> &'static Def {
    map::defs::once(&D, "verify")
}

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub(crate) struct Holdout {
    pub(crate) name: String,
    /// the source withheld (a pattern: `parcels_*` withholds every parcel source); empty when the
    /// truth is a raster
    #[serde(default)]
    source: String,
    #[serde(default)]
    kind: String,
    /// rasters withheld and compared (their names, a pattern)
    #[serde(default)]
    pub(crate) raster: String,
    compare: String,
    /// the truth this comparison needs, named in the report where the place has none
    needs: String,
    /// the last concept the rebuild runs (empty: all)
    #[serde(default)]
    until: String,
    /// lots: boundaries within this distance (m) agree
    pub(crate) tolerance: Option<f64>,
    /// lots: only lots inside the square shrunk by this (m) are compared; their area range (m2)
    pub(crate) edge: Option<f64>,
    pub(crate) area: Option<[f64; 2]>,
    /// widths: a map street is the withheld road when their directions' |cos| is at least this
    pub(crate) parallel: Option<f64>,
    /// widths: withheld roads with less length than this (m) inside the square are not compared
    pub(crate) min_length: Option<f64>,
    /// cover: what each withheld area (or raster value) is, and the map cover classes that agree
    #[serde(default)]
    pub(crate) truth: Vec<cover::Truth>,
    /// yard objects: each type compared, with its withheld and map kinds
    #[serde(default)]
    pub(crate) objects: Vec<objects::ObjType>,
    /// points / lines: the map layer ("trees", "props", "barriers"); lines_on: surface kinds
    #[serde(default)]
    pub(crate) layer: String,
    /// props kinds compared (points on the props layer); for roofs, the sloped shapes
    #[serde(default)]
    pub(crate) kinds: String,
    #[serde(default)]
    pub(crate) reach: f64,
    /// points: the trivial layout beside the map ("grid": evenly over the square, "kerbs": evenly
    /// along the kerbs), at the map's own count
    #[serde(default)]
    pub(crate) baseline: String,
    /// cross_section: the words stating a sidewalk present, and absent
    #[serde(default)]
    pub(crate) present: String,
    #[serde(default)]
    pub(crate) absent: String,
    /// attribute names withheld (the claims themselves stay); empty withholds whole claims
    #[serde(default)]
    pub(crate) attrs: String,
}

/// `mapmaker verify`: every holdout, under the named regime (none: every source)
pub fn run(place: Place, out: &std::path::Path, regime: Option<&str>) -> Result<()> {
    let d: Def = map::defs::load("verify")?;
    // a refusal is kept beside the map, so the place's report names why it has no held-out numbers
    let guards = split::guard(&place, &d.split).inspect_err(|e| {
        let _ = std::fs::write(out.join("verify.json"), json!({"refused": e.to_string()}).to_string());
    })?;
    std::fs::write(out.join("split.json"), serde_json::to_vec_pretty(&guards)?)?;
    let regime = regime.map(|r| d.regime.iter().find(|x| x.name == r).ok_or_else(|| anyhow::anyhow!("defs/verify.toml: no regime {r} (regimes: {})", d.regime.iter().map(|x| x.name.as_str()).collect::<Vec<_>>().join(", ")))).transpose()?;
    let half = place.half;
    // the sources are fetched once (from the cache when they are there); each holdout rebuilds from a copy
    let bd: build::BuildDef = map::defs::load("build")?;
    let proj = map::proj::Proj::new(place.lat, place.lon);
    let full = sources::fetch_all(&map::defs::root().join("sources"), &proj, half + bd.margin, &mut Ledger::default())?;
    // what the builds receive: everything, or what the regime leaves; what is withheld and compared
    // is always taken from everything (a regime without a county's trees is still checked against them)
    let mut fetched = full.clone();
    let regime_note = regime.map(|r| r.apply(&mut fetched));
    let tag = regime.map_or(String::new(), |r| format!("_{}", r.name));
    use rayon::prelude::*;
    let compare = |h: &Holdout, withheld: &[Claim], rasters: &[map::raster::Raster], w: &World| -> Result<Value> {
        Ok(match h.compare.as_str() {
            "points" => objects::points(h, withheld, w),
            "lines" => objects::lines(h, withheld, w, d.sample),
            "lines_on" => objects::lines_on(h, withheld, w, d.sample),
            "buildings" => objects::buildings(&d, withheld, w),
            "objects" => objects::yard(&d, h, withheld, w)?,
            "businesses" => objects::businesses(h, withheld, w),
            "heights" => buildings::heights(&d, withheld, w)?,
            "roofs" => buildings::roofs(&d, h, withheld, w)?,
            "materials" => buildings::materials(&d, h, withheld, w)?,
            "roofs3d" => roofs3d::compare(&d, h, withheld, w)?,
            "cover" => cover::compare(h, withheld, rasters, w)?,
            "lots" => lots::compare(&d, h, withheld, w)?,
            "widths" => streets::widths(&d, h, withheld, w)?,
            "cross_section" => streets::cross_section(&d, h, withheld, w)?,
            other => anyhow::bail!("defs/verify.toml: holdout {} has unknown compare {other}", h.name),
        })
    };
    // the map with every source, for the same comparisons: what each one gives when nothing is
    // withheld (a comparison that scores low even then measures the comparison, not the builder);
    // built beside the holdouts' rebuilds
    type Held = (Value, Vec<Claim>, Vec<map::raster::Raster>);
    let (given, held) = rayon::join(|| build::assemble(place.clone(), fetched.clone(), Ledger::default(), &concepts::run), || d.holdout.par_iter().map(|h| -> Result<Held> {
        let t = std::time::Instant::now();
        let take = |c: &Claim| !h.source.is_empty() && matches(Some(&c.source), &h.source) && matches(Some(&c.kind), &h.kind);
        let stated = |c: &Claim| h.attrs.is_empty() || c.attrs.keys().any(|k| matches(Some(k), &h.attrs));
        let withheld: Vec<Claim> = full.facts.iter().filter(|c| take(c) && stated(c) && claim_inside(c, half)).cloned().collect();
        let truth_rasters: Vec<map::raster::Raster> = full.rasters.iter().filter(|r| !h.raster.is_empty() && matches(Some(&r.source), &h.raster)).cloned().collect();
        let mut r = if withheld.is_empty() && truth_rasters.is_empty() {
            json!({"holdout": h.name, "withheld": 0, "result": "no truth here", "needs": h.needs})
        } else {
            let mut f = fetched.clone();
            f.rasters.retain(|r| h.raster.is_empty() || !matches(Some(&r.source), &h.raster));
            if h.attrs.is_empty() {
                f.facts.retain(|c| !take(c));
                // the same kind is not measured from evidence inside the square either
                f.evidence.retain(|c| !(!h.source.is_empty() && matches(Some(&c.kind), &h.kind) && claim_inside(c, half)));
            } else {
                for c in f.facts.iter_mut().filter(|c| take(c)) {
                    c.attrs.retain(|k, _| !matches(Some(k), &h.attrs));
                }
                // nor are the withheld attributes measured from evidence inside the square
                for c in f.evidence.iter_mut().filter(|c| matches(Some(&c.kind), &h.kind) && claim_inside(c, half)) {
                    c.attrs.retain(|k, _| !matches(Some(k), &h.attrs));
                }
            }
            let until = (!h.until.is_empty()).then_some(h.until.as_str());
            let built = build::assemble_until(place.clone(), f, Ledger::default(), until, &concepts::run)?;
            write_holdout(out, &tag, h, &built, &withheld)?;
            let mut r = compare(h, &withheld, &truth_rasters, &built)?;
            r["holdout"] = json!(h.name);
            r["withheld"] = json!(withheld.len() + truth_rasters.len());
            r
        };
        r["seconds"] = json!(map::units::round_dp(t.elapsed().as_secs_f64(), def().seconds_decimals));
        Ok((r, withheld, truth_rasters))
    }).collect::<Result<Vec<_>>>());
    let given = given?;
    let mut results: Vec<Value> = vec![];
    for (h, (mut r, withheld, rasters)) in d.holdout.iter().zip(held?) {
        if !withheld.is_empty() || !rasters.is_empty() {
            r["when_given"] = compare(h, &withheld, &rasters, &given)?;
            if let Some(o) = r["when_given"].as_object_mut() {
                o.remove("compare");
            }
        }
        if let Some(n) = &regime_note {
            r["regime"] = n.clone();
        }
        eprintln!("{}", r);
        results.push(r);
    }
    let file = out.join(format!("verify{tag}.json"));
    std::fs::write(&file, serde_json::to_vec_pretty(&results)?)?;
    eprintln!("-> {}", file.display());
    Ok(())
}

/// each holdout's map is kept beside the result, to look at what was missed, with what was
/// withheld as local geometry
fn write_holdout(out: &std::path::Path, tag: &str, h: &Holdout, built: &World, withheld: &[Claim]) -> Result<()> {
    let dir = out.join(format!("verify{tag}"));
    std::fs::create_dir_all(&dir)?;
    let name = h.name.replace(' ', "_");
    std::fs::write(dir.join(format!("{name}.json")), serde_json::to_vec(&built.map)?)?;
    let wg: Vec<Value> = withheld
        .iter()
        .map(|c| match &c.geom {
            map::claims::Geom::Point(p) => json!({"fid": c.fid, "point": [p.x, p.y]}),
            map::claims::Geom::Line(l) => json!({"fid": c.fid, "line": l.iter().map(|q| [q.x, q.y]).collect::<Vec<_>>()}),
            map::claims::Geom::Area(a) => json!({"fid": c.fid, "rings": gx::rings_of(a)}),
        })
        .collect();
    std::fs::write(dir.join(format!("{name}.withheld.json")), serde_json::to_vec(&wg)?)?;
    Ok(())
}

pub(crate) fn square(half: f64) -> geo::MultiPolygon {
    gx::mp(gx::rect_poly(-half, -half, half, half))
}

pub(crate) fn claim_inside(c: &Claim, half: f64) -> bool {
    if let Some(p) = c.point() {
        return p.x.abs() <= half && p.y.abs() <= half;
    }
    let sq = square(half);
    if let Some(l) = c.line() {
        return geo::LineString::new(l.clone()).intersects(&sq);
    }
    if let Some(a) = c.area() {
        return a.intersects(&sq);
    }
    false
}

pub(crate) fn inside(p: P, half: f64) -> bool {
    p.x.abs() <= half && p.y.abs() <= half
}

pub(crate) fn need<T: Copy>(v: Option<T>, h: &Holdout, what: &str) -> Result<T> {
    use anyhow::Context;
    v.with_context(|| format!("defs/verify.toml: holdout {} needs `{what}`", h.name))
}

/// a value from a concept's definition (a plain value, not a measured one)
pub(crate) fn def_num(concept: &str, path: &[&str]) -> Result<toml::Value> {
    use anyhow::Context;
    let mut v = map::defs::raw(&format!("concepts/{concept}"))?;
    for k in path {
        v = v.get(k).cloned().with_context(|| format!("defs/concepts/{concept}.toml: no {k}"))?;
    }
    Ok(v)
}

pub(crate) fn def_range(concept: &str, key: &str) -> Result<[f64; 2]> {
    let v = def_num(concept, &[key])?;
    let bad = || anyhow::anyhow!("defs/concepts/{concept}.toml: {key} is not [low, high]");
    let a = v.as_array().ok_or_else(bad)?;
    let f = |x: &toml::Value| x.as_float().or_else(|| x.as_integer().map(|i| i as f64));
    match (a.first().and_then(f), a.get(1).and_then(f)) {
        (Some(lo), Some(hi)) => Ok([lo, hi]),
        _ => Err(bad()),
    }
}

pub(crate) fn round(v: f64) -> f64 {
    map::units::round_dp(v, def().decimals)
}
