//! Tables from the survey ([`crate::survey`]) and its covariates ([`crate::covariates`]): one row per home with its
//! place's covariates (for fitting a model), and one row per place summarising what was observed there (for priors
//! looked up by location). Values no source saw are left empty, and each summary carries how many homes it rests on.

use crate::json::Json;
use std::fmt::Write as _;
use std::path::Path;

fn num(j: Option<&Json>) -> Option<f64> {
    j.and_then(Json::as_f64)
}
fn st<'a>(j: Option<&'a Json>) -> Option<&'a str> {
    j.and_then(Json::as_str)
}
fn path<'a>(j: &'a Json, keys: &[&str]) -> Option<&'a Json> {
    keys.iter().try_fold(j, |v, k| v.get(k))
}
fn cell_f(v: Option<f64>, dp: usize) -> String {
    v.filter(|x| x.is_finite()).map_or(String::new(), |x| format!("{x:.dp$}"))
}
fn cell_s(v: Option<&str>) -> String {
    v.map_or(String::new(), |s| if s.contains([',', '"', '\n']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s.to_string() })
}
fn median(mut v: Vec<f64>) -> Option<f64> {
    v.retain(|x| x.is_finite());
    if v.is_empty() {
        return None;
    }
    v.sort_by(f64::total_cmp);
    Some(v[v.len() / 2])
}
fn mean(v: &[f64]) -> Option<f64> {
    (!v.is_empty()).then(|| v.iter().sum::<f64>() / v.len() as f64)
}
fn km(a: (f64, f64), b: (f64, f64)) -> f64 {
    let dy = (a.0 - b.0) * 111.32;
    let dx = (a.1 - b.1) * 111.32 * ((a.0 + b.0) * 0.5).to_radians().cos();
    dx.hypot(dy)
}

/// The place-level covariate columns, in order (header names).
const PLACE_COLS: &[&str] = &[
    "place", "country", "admin1", "city", "city_pop", "region", "lat", "lon", "dist_centre_km", "photo", "lidar", "parcels", "koppen", "mean_temp_c", "coldest_month_c", "warmest_month_c",
    "precip_mm", "frost_days", "hot_days", "income", "density_km2", "median_year_built_acs", "home_value", "owner_share", "detached_share", "attached_share", "large_multi_share",
    "built_pre1940", "built_2000_on", "heat_gas", "heat_electric", "heat_oil",
];

fn place_cells(p: &Json, cov: Option<&Json>, centre: Option<(f64, f64)>) -> Vec<String> {
    let c = |k: &[&str]| cov.and_then(|j| path(j, k));
    let tract = |k: &str| num(c(&["census", "tract", k]));
    let lat = num(p.get("lat"));
    let lon = num(p.get("lon"));
    let dist = match (lat, lon, centre) {
        (Some(a), Some(b), Some(cc)) => Some(km((a, b), cc)),
        _ => None,
    };
    vec![
        cell_s(st(p.get("id"))),
        cell_s(st(p.get("country"))),
        cell_s(st(p.get("admin1"))),
        cell_s(st(p.get("city"))),
        cell_f(num(p.get("city_pop")), 0),
        cell_s(st(p.get("region"))),
        cell_f(lat, 5),
        cell_f(lon, 5),
        cell_f(dist, 1),
        cell_s(p.get("photo").map(|b| if *b == Json::Bool(true) { "1" } else { "0" })),
        cell_s(p.get("lidar").map(|b| if *b == Json::Bool(true) { "1" } else { "0" })),
        cell_s(p.get("parcels").map(|b| if *b == Json::Bool(true) { "1" } else { "0" })),
        cell_s(st(c(&["climate", "koppen"]))),
        cell_f(num(c(&["climate", "mean_temp_c"])), 1),
        cell_f(num(c(&["climate", "coldest_month_c"])), 1),
        cell_f(num(c(&["climate", "warmest_month_c"])), 1),
        cell_f(num(c(&["climate", "precip_mm"])), 0),
        cell_f(num(c(&["climate", "frost_days"])), 0),
        cell_f(num(c(&["climate", "hot_days"])), 0),
        cell_f(tract("median_income"), 0),
        cell_f(tract("density_per_km2"), 0),
        cell_f(tract("median_year_built"), 0),
        cell_f(tract("median_home_value"), 0),
        cell_f(tract("owner_share"), 3),
        cell_f(tract("detached_share"), 3),
        cell_f(tract("attached_share"), 3),
        cell_f(tract("large_multi_share"), 3),
        cell_f(tract("built_pre1940"), 3),
        cell_f(tract("built_2000_on"), 3),
        cell_f(tract("heat_gas"), 3),
        cell_f(tract("heat_electric"), 3),
        cell_f(tract("heat_oil"), 3),
    ]
}

/// The home columns, in order.
const HOME_COLS: &[&str] = &[
    "kind", "attached", "area_m2", "fp_src", "storeys", "storeys_src", "year", "year_src", "roof_shape", "roof_src", "eave_m", "roof_pitch_deg", "roof_r", "roof_g", "roof_b", "wall_material_tag",
    "roof_material_tag", "lot_src", "lot_m2", "open_m2", "front_setback_m", "outbuildings", "lot_trees", "canopy", "front_fenced", "front_hedged", "front_fence_h", "side_fenced", "side_hedged",
    "side_fence_h", "back_fenced", "back_hedged", "back_fence_h", "pool", "deck", "patio", "driveway", "trampoline", "play_set", "garden_bed",
];

fn home_cells(h: &Json) -> Vec<String> {
    let l = h.get("lot").filter(|v| **v != Json::Null);
    let lf = |k: &[&str]| l.and_then(|j| path(j, k));
    let photo = |k: &str| num(lf(&["photo", k]));
    let rgb = h.get("roof_rgb").and_then(Json::as_arr);
    let ch = |i: usize| rgb.and_then(|a| a.get(i)).and_then(Json::as_f64);
    vec![
        cell_s(st(h.get("kind"))),
        cell_s(h.get("attached").map(|b| if *b == Json::Bool(true) { "1" } else { "0" })),
        cell_f(num(h.get("area_m2")), 0),
        cell_s(st(h.get("fp_src"))),
        cell_f(num(h.get("storeys")), 1),
        cell_s(st(h.get("storeys_src"))),
        cell_f(num(h.get("year")), 0),
        cell_s(st(h.get("year_src"))),
        cell_s(st(h.get("roof_shape"))),
        cell_s(st(h.get("roof_src"))),
        cell_f(num(h.get("eave_m")), 1),
        cell_f(num(h.get("roof_pitch_deg")), 0),
        cell_f(ch(0), 0),
        cell_f(ch(1), 0),
        cell_f(ch(2), 0),
        cell_s(st(h.get("wall_material"))),
        cell_s(st(h.get("roof_material"))),
        cell_s(st(lf(&["src"]))),
        cell_f(num(lf(&["area_m2"])), 0),
        cell_f(num(lf(&["open_m2"])), 0),
        cell_f(num(lf(&["front_setback_m"])), 1),
        cell_f(num(lf(&["outbuildings"])), 0),
        cell_f(num(lf(&["trees"])), 0),
        cell_f(num(lf(&["canopy"])), 2),
        cell_f(num(lf(&["front", "fenced"])), 2),
        cell_f(num(lf(&["front", "hedged"])), 2),
        cell_f(num(lf(&["front", "height_m"])), 1),
        cell_f(num(lf(&["side", "fenced"])), 2),
        cell_f(num(lf(&["side", "hedged"])), 2),
        cell_f(num(lf(&["side", "height_m"])), 1),
        cell_f(num(lf(&["back", "fenced"])), 2),
        cell_f(num(lf(&["back", "hedged"])), 2),
        cell_f(num(lf(&["back", "height_m"])), 1),
        cell_f(photo("pool"), 0),
        cell_f(photo("deck"), 0),
        cell_f(photo("patio"), 0),
        cell_f(photo("driveway"), 0),
        cell_f(photo("trampoline"), 0),
        cell_f(photo("play_set"), 0),
        cell_f(photo("garden_bed"), 0),
    ]
}

/// Roof colour family of an RGB from above: terracotta (clay tile), dark (asphalt, slate, anthracite), light (pale
/// shingle, metal, membrane), or other (brown, green, blue).
pub fn roof_family(r: f64, g: f64, b: f64) -> &'static str {
    let lum = 0.3 * r + 0.59 * g + 0.11 * b;
    if r > g + 22.0 && r > b + 35.0 && lum > 70.0 {
        "terracotta"
    } else if lum < 95.0 {
        "dark"
    } else if lum > 165.0 {
        "light"
    } else {
        "mid"
    }
}

/// One summary row per place: the observed shares and medians over its homes (those with a residential lot for the
/// lot columns), each with the count it rests on.
const SUMMARY_COLS: &[&str] = &[
    "homes", "attached_share", "footprint_m2", "storeys_n", "storeys_median", "year_n", "year_median", "roof_n", "roof_flat", "roof_gabled", "roof_hipped", "roof_skillion", "pitch_median",
    "colour_n", "roof_terracotta", "roof_dark", "roof_light", "roof_mid", "lots_parcel", "lot_m2_median", "setback_median", "fenced_lots_n", "back_fenced", "side_fenced", "front_fenced",
    "back_hedged", "front_hedged", "back_fence_h", "canopy_mean", "photo_lots", "pool_share", "deck_share", "patio_share", "trampoline_share", "outbuilding_share",
];

fn summary_cells(homes: &[Json]) -> Vec<String> {
    let n = homes.len() as f64;
    let lots: Vec<&Json> = homes.iter().filter_map(|h| h.get("lot").filter(|v| **v != Json::Null && v.get("residential") != Some(&Json::Bool(false)))).collect();
    let attached = homes.iter().filter(|h| h.get("attached") == Some(&Json::Bool(true))).count() as f64;
    let storeys: Vec<f64> = homes.iter().filter(|h| st(h.get("storeys_src")) != Some("none")).filter_map(|h| num(h.get("storeys"))).collect();
    let years: Vec<f64> = homes.iter().filter_map(|h| num(h.get("year"))).collect();
    let roofs: Vec<&str> = homes.iter().filter(|h| st(h.get("roof_src")) != Some("none")).filter_map(|h| st(h.get("roof_shape"))).collect();
    let rshare = |s: &str| (!roofs.is_empty()).then(|| roofs.iter().filter(|r| **r == s).count() as f64 / roofs.len() as f64);
    let fams: Vec<&str> = homes
        .iter()
        .filter(|h| num(h.get("roof_seen")).is_some_and(|s| s >= 0.5))
        .filter_map(|h| h.get("roof_rgb").and_then(Json::as_arr).and_then(|a| Some(roof_family(a.first()?.as_f64()?, a.get(1)?.as_f64()?, a.get(2)?.as_f64()?))))
        .collect();
    let fshare = |s: &str| (!fams.is_empty()).then(|| fams.iter().filter(|r| **r == s).count() as f64 / fams.len() as f64);
    let parcel: Vec<&&Json> = lots.iter().filter(|l| st(l.get("src")) == Some("parcel")).collect();
    let side = |l: &Json, e: &str, k: &str| path(l, &[e, k]).and_then(Json::as_f64);
    let fence_mean = |e: &str, k: &str| mean(&lots.iter().filter_map(|l| side(l, e, k)).collect::<Vec<_>>());
    let photo: Vec<&&Json> = lots.iter().filter(|l| l.get("photo").is_some()).collect();
    let has = |k: &str| (!photo.is_empty()).then(|| photo.iter().filter(|l| path(l, &["photo", k]).and_then(Json::as_f64).is_some_and(|v| v > 0.0)).count() as f64 / photo.len() as f64);
    vec![
        format!("{}", homes.len()),
        cell_f((n > 0.0).then(|| attached / n), 2),
        cell_f(median(homes.iter().filter_map(|h| num(h.get("area_m2"))).collect()), 0),
        format!("{}", storeys.len()),
        cell_f(median(storeys), 1),
        format!("{}", years.len()),
        cell_f(median(years), 0),
        format!("{}", roofs.len()),
        cell_f(rshare("flat"), 2),
        cell_f(rshare("gabled"), 2),
        cell_f(rshare("hipped"), 2),
        cell_f(rshare("skillion"), 2),
        cell_f(median(homes.iter().filter_map(|h| num(h.get("roof_pitch_deg"))).collect()), 0),
        format!("{}", fams.len()),
        cell_f(fshare("terracotta"), 2),
        cell_f(fshare("dark"), 2),
        cell_f(fshare("light"), 2),
        cell_f(fshare("mid"), 2),
        format!("{}", parcel.len()),
        cell_f(median(parcel.iter().filter_map(|l| num(l.get("area_m2"))).collect()), 0),
        cell_f(median(lots.iter().filter_map(|l| num(l.get("front_setback_m"))).collect()), 1),
        format!("{}", lots.iter().filter(|l| l.get("back").is_some_and(|b| *b != Json::Null)).count()),
        cell_f(fence_mean("back", "fenced"), 2),
        cell_f(fence_mean("side", "fenced"), 2),
        cell_f(fence_mean("front", "fenced"), 2),
        cell_f(fence_mean("back", "hedged"), 2),
        cell_f(fence_mean("front", "hedged"), 2),
        cell_f(median(lots.iter().filter_map(|l| side(l, "back", "height_m")).filter(|h| *h > 0.0).collect()), 1),
        cell_f(mean(&lots.iter().filter_map(|l| num(l.get("canopy"))).collect::<Vec<_>>()), 2),
        format!("{}", photo.len()),
        cell_f(has("pool"), 3),
        cell_f(has("deck"), 3),
        cell_f(has("patio"), 3),
        cell_f(has("trampoline"), 3),
        cell_f((!lots.is_empty()).then(|| lots.iter().filter(|l| num(l.get("outbuildings")).is_some_and(|v| v > 0.0)).count() as f64 / lots.len() as f64), 2),
    ]
}

/// Write `out/homes.csv` and `out/summary.csv` from `out/places/*.json` and `out/covariates/*.json`. `centres` maps a
/// place id to its city centre (from the place list) for the distance column. Returns (places, homes).
pub fn write_tables(out: &Path, centres: &std::collections::BTreeMap<String, (f64, f64, u32)>) -> std::io::Result<(usize, usize)> {
    let mut files: Vec<_> = std::fs::read_dir(out.join("places"))?.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json")).collect();
    files.sort();
    // Every other source's attributes become columns: `source.attr` per home ("more"), per place ("place_more").
    let parsed: Vec<(std::path::PathBuf, Json)> = files.iter().filter_map(|f| Some((f.clone(), crate::json::parse(&std::fs::read_to_string(f).ok()?).ok()?))).collect();
    let mut home_keys = std::collections::BTreeSet::new();
    let mut place_keys = std::collections::BTreeSet::new();
    for (_, p) in &parsed {
        for h in p.get("homes").and_then(Json::as_arr).unwrap_or(&[]) {
            if let Some(Json::Obj(kv)) = h.get("more") {
                for (attr, vals) in kv {
                    for v in vals.as_arr().unwrap_or(&[]) {
                        if let Some(src) = v.as_arr().and_then(|a| a.first()).and_then(Json::as_str) {
                            home_keys.insert(format!("{src}.{attr}"));
                        }
                    }
                }
            }
        }
        for v in p.get("place_more").and_then(Json::as_arr).unwrap_or(&[]) {
            if let Some(a) = v.as_arr() {
                if let (Some(attr), Some(src)) = (a.first().and_then(Json::as_str), a.get(1).and_then(Json::as_str)) {
                    place_keys.insert(format!("{src}.{attr}"));
                }
            }
        }
    }
    let home_keys: Vec<String> = home_keys.into_iter().collect();
    let place_keys: Vec<String> = place_keys.into_iter().collect();
    let cell_json = |v: Option<&Json>| match v {
        Some(Json::Num(n)) => cell_f(Some(*n), 2),
        Some(Json::Str(s)) => cell_s(Some(s)),
        Some(Json::Bool(b)) => b.to_string(),
        _ => String::new(),
    };
    let mut homes_csv = String::new();
    let mut summary_csv = String::new();
    let quote_keys = |k: &[String]| k.iter().map(|x| cell_s(Some(x))).collect::<Vec<_>>().join(",");
    let _ = writeln!(homes_csv, "{},{},{},{}", PLACE_COLS.join(","), quote_keys(&place_keys), HOME_COLS.join(","), quote_keys(&home_keys));
    let _ = writeln!(summary_csv, "{},{},{}", PLACE_COLS.join(","), quote_keys(&place_keys), SUMMARY_COLS.join(","));
    let (mut places, mut nhomes) = (0, 0);
    for (f, p) in parsed {
        let id = st(p.get("id")).unwrap_or("").to_string();
        let stem = f.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let cov = std::fs::read_to_string(out.join("covariates").join(format!("{stem}.json"))).ok().and_then(|t| crate::json::parse(&t).ok());
        let centre = centres.get(&id).map(|c| (c.0, c.1));
        let mut pc = place_cells(&p, cov.as_ref(), centre);
        if let Some(c) = centres.get(&id) {
            pc[4] = c.2.to_string();
        }
        let place_vals: Vec<String> = place_keys
            .iter()
            .map(|k| {
                let (src, attr) = k.split_once('.').unwrap_or(("", k));
                let v = p.get("place_more").and_then(Json::as_arr).and_then(|a| a.iter().find(|v| {
                    let a = v.as_arr();
                    a.and_then(|a| a.first()).and_then(Json::as_str) == Some(attr) && a.and_then(|a| a.get(1)).and_then(Json::as_str) == Some(src)
                }));
                cell_json(v.and_then(|v| v.as_arr()).and_then(|a| a.get(2)))
            })
            .collect();
        let pc = format!("{},{}", pc.join(","), place_vals.join(","));
        let homes: Vec<Json> = p.get("homes").and_then(Json::as_arr).map(|a| a.to_vec()).unwrap_or_default();
        for h in &homes {
            let more: Vec<String> = home_keys
                .iter()
                .map(|k| {
                    let (src, attr) = k.split_once('.').unwrap_or(("", k));
                    let v = h.get("more").and_then(|m| m.get(attr)).and_then(Json::as_arr).and_then(|vals| vals.iter().find(|v| v.as_arr().and_then(|a| a.first()).and_then(Json::as_str) == Some(src)));
                    cell_json(v.and_then(|v| v.as_arr()).and_then(|a| a.get(1)))
                })
                .collect();
            let _ = writeln!(homes_csv, "{pc},{},{}", home_cells(h).join(","), more.join(","));
        }
        let _ = writeln!(summary_csv, "{pc},{}", summary_cells(&homes).join(","));
        places += 1;
        nhomes += homes.len();
    }
    std::fs::write(out.join("homes.csv"), homes_csv)?;
    std::fs::write(out.join("summary.csv"), summary_csv)?;
    Ok((places, nhomes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roof_families_from_above() {
        assert_eq!(roof_family(190.0, 110.0, 80.0), "terracotta");
        assert_eq!(roof_family(70.0, 72.0, 78.0), "dark");
        assert_eq!(roof_family(200.0, 200.0, 195.0), "light");
        assert_eq!(roof_family(130.0, 128.0, 125.0), "mid");
    }

    #[test]
    fn csv_cells_quote_commas() {
        assert_eq!(cell_s(Some("Kingston upon Hull, City of")), "\"Kingston upon Hull, City of\"");
        assert_eq!(cell_f(None, 1), "");
    }
}
