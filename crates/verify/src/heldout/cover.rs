//! Held-out land cover (VEG95, EVL-076): withheld cover, as areas (planimetric or mapped polygons)
//! or as a raster of classes (impervious, canopy, water where published), against the map's aerial
//! cover per cell, outside every mapped footprint (a roof covers the ground there). Reported per
//! class in m2: the confusion with the map's classes, the share found, the share of the map's
//! agreeing area that is that class (precision on the labelled ground), their IoU, and the
//! majority baseline (every cell the commonest withheld class).

use super::stats::{commonest, share};
use super::{round, Holdout};
use anyhow::{bail, Result};
use geo::{Area, MultiPolygon};
use map::claims::{matches, Claim};
use map::gx::{self, P};
use map::raster::Raster;
use observe::world::World;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// one class of withheld land cover
#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub(crate) struct Truth {
    /// the name reported for it
    pub(crate) class: String,
    /// withheld claims of this kind ...
    #[serde(default)]
    pub(crate) kind: String,
    /// ... whose attributes match these patterns
    #[serde(default)]
    pub(crate) r#where: BTreeMap<String, String>,
    /// or: cells where the withheld raster's band holds a value in [low, high)
    #[serde(default)]
    pub(crate) band: String,
    pub(crate) range: Option<[f64; 2]>,
    /// the map's cover classes that agree with it
    pub(crate) agrees: String,
}

const NONE: u16 = u16::MAX;

/// the truth class of each cell (`NONE` where nothing withheld says), from withheld areas (larger
/// first: an area inside another, a pitch in a park, is what that ground is) or rasters
pub(crate) fn label(truth: &[Truth], withheld: &[Claim], rasters: &[Raster], nx: usize, ny: usize, centre: &dyn Fn(usize, usize) -> P, px: &dyn Fn(&MultiPolygon) -> Vec<Vec<(f64, f64)>>) -> Vec<u16> {
    let mut label = vec![NONE; nx * ny];
    let mut areas: Vec<(f64, usize, &MultiPolygon)> = withheld
        .iter()
        .filter_map(|c| {
            let a = c.area()?;
            let t = truth.iter().position(|t| t.band.is_empty() && matches(Some(&c.kind), &t.kind) && t.r#where.iter().all(|(k, p)| matches(c.s(k), p)))?;
            Some((a.unsigned_area(), t, a))
        })
        .collect();
    areas.sort_by(|a, b| b.0.total_cmp(&a.0));
    for (_, t, a) in &areas {
        map::scan::scan_fill(&px(a), nx as i64, ny as i64, |i, j| label[j as usize * nx + i as usize] = *t as u16);
    }
    for r in rasters {
        for j in 0..ny {
            for i in 0..nx {
                let (fx, fy) = r.px(centre(i, j));
                if fx < 0.0 || fy < 0.0 || fx >= r.w as f64 || fy >= r.h as f64 {
                    continue;
                }
                let k = fy as usize * r.w + fx as usize;
                let hit = truth.iter().position(|t| {
                    let (Some(b), Some([lo, hi])) = (r.band(&t.band), t.range) else { return false };
                    let v = r.data[b].get(k) as f64;
                    v >= lo && v < hi
                });
                if let Some(t) = hit {
                    label[j * nx + i] = t as u16;
                }
            }
        }
    }
    label
}

/// per truth class: cells by map class; then the report
pub(crate) fn score(truth: &[Truth], label: &[u16], map_class: &dyn Fn(usize) -> String, m2: f64) -> Value {
    let mut by: Vec<BTreeMap<String, usize>> = vec![BTreeMap::new(); truth.len()];
    let mut map_on_labelled: BTreeMap<String, usize> = BTreeMap::new();
    for (k, l) in label.iter().enumerate() {
        if *l != NONE {
            let c = map_class(k);
            *by[*l as usize].entry(c.clone()).or_default() += 1;
            *map_on_labelled.entry(c).or_default() += 1;
        }
    }
    let (mut cells, mut agree) = (0usize, 0usize);
    // per reported class (several truth rows may report one class): cells, agreeing cells, map cells
    let mut per: BTreeMap<String, (usize, usize, BTreeMap<String, usize>, String)> = BTreeMap::new();
    for (t, counts) in truth.iter().zip(&by) {
        let n: usize = counts.values().sum();
        if n == 0 {
            continue;
        }
        let ok: usize = counts.iter().filter(|(k, _)| matches(Some(k), &t.agrees)).map(|(_, v)| v).sum();
        cells += n;
        agree += ok;
        let e = per.entry(t.class.clone()).or_default();
        e.0 += n;
        e.1 += ok;
        e.3 = t.agrees.clone();
        for (k, v) in counts {
            *e.2.entry(k.clone()).or_default() += v;
        }
    }
    let truth_cells: BTreeMap<String, usize> = per.iter().map(|(k, v)| (k.clone(), v.0)).collect();
    let base = commonest(&truth_cells);
    let by_class: serde_json::Map<String, Value> = per
        .iter()
        .map(|(class, (n, ok, maps, agrees))| {
            // the map's agreeing classes over all labelled ground
            let drawn: usize = map_on_labelled.iter().filter(|(k, _)| matches(Some(k), agrees)).map(|(_, v)| v).sum();
            let is_base = base.is_some_and(|b| b.0 == class);
            let v = json!({
                "m2": round(*n as f64 * m2),
                "agrees_with": agrees,
                "found": share(*ok, *n),
                "precision": share(*ok, drawn),
                "iou": share(*ok, n + drawn - ok),
                "baseline_iou": if is_base { share(*n, cells) } else { json!(0.0) },
                "map_m2": maps.iter().map(|(k, v)| (k.clone(), json!(round(*v as f64 * m2)))).collect::<serde_json::Map<_, _>>(),
            });
            (class.clone(), v)
        })
        .collect();
    json!({
        "compared_m2": round(cells as f64 * m2),
        "agrees": share(agree, cells),
        "baseline": {"always": base.map(|b| b.0.clone()), "agrees": share(base.map_or(0, |b| b.1), cells)},
        "by_class": by_class,
    })
}

/// withheld cover against the map's aerial cover, per cell, outside every mapped footprint
pub(crate) fn compare(h: &Holdout, withheld: &[Claim], rasters: &[Raster], w: &World) -> Result<Value> {
    if h.truth.is_empty() {
        bail!("defs/verify.toml: holdout {} needs [[holdout.truth]] classes", h.name);
    }
    let Some(cv) = &w.cover else {
        return Ok(json!({"compare": "aerial cover", "result": "the map has no aerial cover here"}));
    };
    let (nx, ny) = (cv.nx, cv.ny);
    let px = |m: &MultiPolygon| -> Vec<Vec<(f64, f64)>> { gx::rings_of(m).iter().map(|r| r.iter().map(|q| ((q[0] - cv.x0) / cv.cell, (q[1] - cv.y0) / cv.cell)).collect()).collect() };
    let centre = |i: usize, j: usize| P { x: cv.x0 + (i as f64 + 0.5) * cv.cell, y: cv.y0 + (j as f64 + 0.5) * cv.cell };
    let mut label = label(&h.truth, withheld, rasters, nx, ny, &centre, &px);
    for c in w.facts.get("building") {
        if let Some(a) = c.area() {
            map::scan::scan_fill(&px(a), nx as i64, ny as i64, |i, j| label[j as usize * nx + i as usize] = NONE);
        }
    }
    let mut r = score(&h.truth, &label, &|k| cv.names[cv.class[k] as usize].clone(), cv.cell * cv.cell);
    r["compare"] = json!("withheld land cover against the map's aerial cover per cell, outside mapped footprints (the confusion is in m2 per map cover class; precision is over the labelled ground)");
    r["map_classes"] = json!(cv.names);
    r["square_m2"] = json!(round(nx as f64 * ny as f64 * cv.cell * cv.cell));
    Ok(r)
}

#[cfg(test)]
mod t {
    use super::*;

    fn truth(class: &str, kind: &str, agrees: &str) -> Truth {
        Truth { class: class.into(), kind: kind.into(), r#where: BTreeMap::new(), band: String::new(), range: None, agrees: agrees.into() }
    }

    /// a 10 x 10 grid: the left half withheld as grass, the right as paved; the map calls the left
    /// half vegetation in its top 4 rows only, and everything else paved
    #[test]
    fn cover_reports_found_precision_iou_and_majority() {
        map::defs::init(&map::defs::test_root());
        let t = vec![truth("grass", "grass", "vegetation"), truth("paved", "paved", "paved"), truth("water", "water", "water")];
        let (nx, ny) = (10, 10);
        let label: Vec<u16> = (0..nx * ny).map(|k| if k % nx < 5 { 0 } else if k / nx < 8 { 1 } else { NONE }).collect();
        let map_class = |k: usize| if k % nx < 5 && k / nx < 4 { "vegetation".to_string() } else { "paved".to_string() };
        let r = score(&t, &label, &map_class, 1.0);
        assert_eq!(r["compared_m2"], json!(90.0));
        // grass: 20 of 50 cells; paved: 40 of 40, and 30 of the map's 70 paved cells lie on grass
        assert_eq!(r["by_class"]["grass"]["found"], json!(0.4));
        assert_eq!(r["by_class"]["grass"]["precision"], json!(1.0));
        assert_eq!(r["by_class"]["paved"]["found"], json!(1.0));
        assert_eq!(r["by_class"]["paved"]["precision"], json!(0.571));
        assert_eq!(r["by_class"]["paved"]["iou"], json!(0.571));
        assert_eq!(r["agrees"], json!(0.667));
        assert_eq!(r["baseline"]["always"], json!("grass"));
        assert_eq!(r["baseline"]["agrees"], json!(0.556));
        assert!(r["by_class"].get("water").is_none());
    }
}
