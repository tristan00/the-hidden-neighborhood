mod buildings;
mod cover;
mod lots;
mod matching;
mod objects;
mod regimes;
mod roofs3d;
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
    pub(crate) sample: f64,
    pub(crate) building_match: f64,
    pub(crate) match_iou: f64,
    pub(crate) cover_share: f64,
    pub(crate) split_share: f64,
    pub(crate) good_iou: f64,
    pub(crate) within_one: f64,
    pub(crate) roof_faces: std::collections::BTreeMap<String, f64>,
    decimals: i32,
    seconds_decimals: i32,
    #[serde(default, rename = "stage3")]
    _stage3: serde::de::IgnoredAny,
}

static D: std::sync::OnceLock<Def> = std::sync::OnceLock::new();
pub(crate) fn def() -> &'static Def {
    map::defs::once(&D, "verify")
}

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub(crate) struct Holdout {
    pub(crate) name: String,
    #[serde(default)]
    source: String,
    #[serde(default)]
    kind: String,
    #[serde(default)]
    pub(crate) raster: String,
    compare: String,
    needs: String,
    #[serde(default)]
    until: String,
    #[serde(default)]
    stage: String,
    #[serde(default)]
    also_withhold: String,
    pub(crate) tolerance: Option<f64>,
    pub(crate) edge: Option<f64>,
    pub(crate) area: Option<[f64; 2]>,
    pub(crate) parallel: Option<f64>,
    pub(crate) min_length: Option<f64>,
    #[serde(default)]
    pub(crate) truth: Vec<cover::Truth>,
    #[serde(default)]
    pub(crate) objects: Vec<objects::ObjType>,
    #[serde(default)]
    pub(crate) layer: String,
    #[serde(default)]
    pub(crate) kinds: String,
    #[serde(default)]
    pub(crate) reach: f64,
    #[serde(default)]
    pub(crate) baseline: String,
    #[serde(default)]
    pub(crate) present: String,
    #[serde(default)]
    pub(crate) absent: String,
    #[serde(default)]
    pub(crate) attrs: String,
}

fn needs_roof_imagery(h: &Holdout) -> bool {
    matches!(h.compare.as_str(), "roofs" | "roofs3d")
        || (h.compare == "materials" && matches(Some("roof_material"), &h.attrs))
}

pub fn run(place: Place, out: &std::path::Path, regime: Option<&str>) -> Result<()> {
    let val = evaluate(place, out, regime)?;
    let tag = regime.map_or(String::new(), |r| format!("_{r}"));
    std::fs::create_dir_all(out)?;
    let file = out.join(format!("verify{tag}.json"));
    sources::cache::write_atomic(&file, &serde_json::to_vec_pretty(&val)?)?;
    eprintln!("-> {}", file.display());
    Ok(())
}

pub fn evaluate(place: Place, out: &std::path::Path, regime: Option<&str>) -> Result<Value> {
    let d: Def = map::defs::load("verify")?;
    let regime = regime.map(|r| d.regime.iter().find(|x| x.name == r).ok_or_else(|| anyhow::anyhow!("defs/verify.toml: no regime {r} (regimes: {})", d.regime.iter().map(|x| x.name.as_str()).collect::<Vec<_>>().join(", ")))).transpose()?;
    let half = place.half;
    let bd: build::BuildDef = map::defs::load("build")?;
    let proj = map::proj::Proj::new(place.lat, place.lon);
    let full = sources::fetch_all(&map::defs::root().join("sources"), &proj, half + bd.margin, &mut Ledger::default())?;
    let mut fetched = full.clone();
    let regime_note = regime.map(|r| r.apply(&mut fetched));
    let tag = regime.map_or(String::new(), |r| format!("_{}", r.name));
    use rayon::prelude::*;
    let compare = |h: &Holdout, withheld: &[Claim], rasters: &[map::raster::Raster], w: &World, filled: Option<&map::schema::Map>| -> Result<Value> {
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
            "lots" => lots::compare(&d, h, withheld, w, filled)?,
            "widths" => streets::widths(&d, h, withheld, w)?,
            "cross_section" => streets::cross_section(&d, h, withheld, w)?,
            other => anyhow::bail!("defs/verify.toml: holdout {} has unknown compare {other}", h.name),
        })
    };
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
                let hide = |c: &Claim| take(c) || (!h.also_withhold.is_empty() && matches(Some(&c.source), &h.also_withhold) && matches(Some(&c.kind), &h.kind));
                f.facts.retain(|c| !hide(c));
                f.evidence.retain(|c| !(!h.source.is_empty() && matches(Some(&c.kind), &h.kind) && claim_inside(c, half)));
            } else {
                for c in f.facts.iter_mut().filter(|c| take(c)) {
                    c.attrs.retain(|k, _| !matches(Some(k), &h.attrs));
                }
                for c in f.evidence.iter_mut().filter(|c| matches(Some(&c.kind), &h.kind) && claim_inside(c, half)) {
                    c.attrs.retain(|k, _| !matches(Some(k), &h.attrs));
                }
            }
            let until = (!h.until.is_empty()).then_some(h.until.as_str());
            let keep_roof_imagery = needs_roof_imagery(h);
            let run_concepts = move |name: &str, w: &mut World| -> Option<Result<()>> {
                if !keep_roof_imagery && name == "roof_imagery" {
                    return Some(Ok(()));
                }
                concepts::run(name, w)
            };
            let built = build::assemble_until(place.clone(), f, Ledger::default(), until, &run_concepts)?;
            write_holdout(out, &tag, h, &built, &withheld)?;
            let filled = (h.stage == "fill").then(|| fill::complete(&built.area, &mut Ledger::default())).transpose()?;
            let mut r = compare(h, &withheld, &truth_rasters, &built, filled.as_ref())?;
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
            r["when_given"] = compare(h, &withheld, &rasters, &given, None)?;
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
    Ok(Value::Array(results))
}

fn write_holdout(out: &std::path::Path, tag: &str, h: &Holdout, built: &World, withheld: &[Claim]) -> Result<()> {
    let dir = out.join(format!("verify{tag}"));
    std::fs::create_dir_all(&dir)?;
    let name = h.name.replace(' ', "_");
    sources::cache::write_atomic(&dir.join(format!("{name}.json")), &serde_json::to_vec(&built.area)?)?;
    let wg: Vec<Value> = withheld
        .iter()
        .map(|c| match &c.geom {
            map::claims::Geom::Point(p) => json!({"fid": c.fid, "point": [p.x, p.y]}),
            map::claims::Geom::Line(l) => json!({"fid": c.fid, "line": l.iter().map(|q| [q.x, q.y]).collect::<Vec<_>>()}),
            map::claims::Geom::Area(a) => json!({"fid": c.fid, "rings": gx::rings_of(a)}),
        })
        .collect();
    sources::cache::write_atomic(&dir.join(format!("{name}.withheld.json")), &serde_json::to_vec(&wg)?)?;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_roof_holdouts_skip_roof_imagery() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let d: Def = map::defs::load("verify").unwrap();
        let needed: Vec<&str> = d.holdout.iter().filter(|h| needs_roof_imagery(h)).map(|h| h.name.as_str()).collect();
        assert_eq!(needed, vec!["OSM roof shapes", "OSM roof materials", "BD TOPO roof materials", "LoD2 roofs"]);
    }
}
