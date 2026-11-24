//! Neighbourhood covariates for surveyed places: what the census says about the people and housing round a spot
//! (income, density, when the housing was built, what share is detached, owner-occupied), so a model can learn how
//! the observed traits of homes and lots follow them and predict those traits where the map sources are thin.
//!
//! United States: the Census Bureau geocoder gives the tract and ZIP code tabulation area (with land area), and the
//! American Community Survey 5-year tables come from Census Reporter's API (no key needed). Other countries are to
//! come (Eurostat, ONS, Statistics Canada, ABS). Climate everywhere: 1991-2020 daily temperature and precipitation
//! from the Open-Meteo climate API (EC-Earth3P-HR, about 30 km), reduced to monthly normals, frost and hot days and
//! the Koppen-Geiger class. Answers are cached under the survey's `covariates/http` folder.

use std::path::Path;
use std::process::Command;

/// ACS tables fetched per geography.
pub const ACS_TABLES: &str = "B01003,B19013,B25003,B25024,B25035,B25034,B25077,B25018,B25040";

fn get(url: &str, cache: &Path) -> Result<String, String> {
    let name: String = url.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    let name = if name.len() > 180 { format!("{}_{:x}", &name[..120], fnv(url)) } else { name };
    let file = cache.join(name);
    if let Ok(t) = std::fs::read_to_string(&file) {
        return Ok(t);
    }
    // Rate-limited services (the climate API weighs 30 years of days heavily): back off and retry.
    let mut out = None;
    for attempt in 0..5u64 {
        std::thread::sleep(std::time::Duration::from_millis(400 + attempt * attempt * 15_000));
        let o = Command::new("curl").args(["-s", "-f", "-m", "90", "-A", crate::fetch::USER_AGENT]).arg(url).output().map_err(|e| e.to_string())?;
        if o.status.success() {
            out = Some(o);
            break;
        }
        if attempt == 4 {
            return Err(format!("{url}: {}", o.status));
        }
    }
    let out = out.ok_or("no answer")?;
    let t = String::from_utf8_lossy(&out.stdout).into_owned();
    let _ = std::fs::create_dir_all(cache);
    let _ = std::fs::write(&file, &t);
    Ok(t)
}

fn fnv(s: &str) -> u64 {
    s.bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3))
}

/// The tract and ZCTA round a US point: `(tract GEOID, tract land m2, ZCTA, ZCTA land m2)`.
pub fn us_geographies(lat: f64, lon: f64, cache: &Path) -> Result<(String, f64, Option<(String, f64)>), String> {
    let url = format!(
        "https://geocoding.geo.census.gov/geocoder/geographies/coordinates?x={lon:.6}&y={lat:.6}&benchmark=Public_AR_Current&vintage=Current_Current&layers=8,2&format=json"
    );
    let t = get(&url, cache)?;
    let j = crate::json::parse(&t)?;
    let geos = j.get("result").and_then(|r| r.get("geographies")).ok_or("no geographies")?;
    let first = |k: &str| geos.get(k).and_then(|v| v.as_arr()).and_then(|a| a.first()).cloned();
    let tract = first("Census Tracts").ok_or("no tract")?;
    let land = |v: &crate::json::Json| v.get("AREALAND").and_then(|x| x.as_f64().or_else(|| x.as_str().and_then(|s| s.parse().ok()))).unwrap_or(0.0);
    let geoid = tract.get("GEOID").and_then(|v| v.as_str()).ok_or("no GEOID")?.to_string();
    let zcta = first("2020 Census ZIP Code Tabulation Areas").and_then(|z| Some((z.get("GEOID")?.as_str()?.to_string(), land(&z))));
    Ok((geoid, land(&tract), zcta))
}

/// The ACS figures for one Census Reporter geography id, as a JSON object of covariates (and the release).
fn acs(geo: &str, land_m2: f64, cache: &Path) -> Result<String, String> {
    let url = format!("https://api.censusreporter.org/1.0/data/show/latest?table_ids={ACS_TABLES}&geo_ids={geo}");
    let t = get(&url, cache)?;
    let j = crate::json::parse(&t)?;
    let release = j.get("release").and_then(|r| r.get("id")).and_then(|v| v.as_str()).unwrap_or("").to_string();
    let data = j.get("data").and_then(|d| d.get(geo)).ok_or_else(|| format!("no data for {geo}"))?;
    let est = |table: &str, col: u32| data.get(table).and_then(|t| t.get("estimate")).and_then(|e| e.get(&format!("{table}{col:03}"))).and_then(|v| v.as_f64());
    let share = |table: &str, cols: &[u32]| -> Option<f64> {
        let tot = est(table, 1)?;
        (tot > 0.0).then(|| cols.iter().filter_map(|&c| est(table, c)).sum::<f64>() / tot)
    };
    let f = |v: Option<f64>, dp: usize| v.filter(|x| x.is_finite() && *x >= 0.0).map_or("null".to_string(), |x| format!("{x:.dp$}"));
    let pop = est("B01003", 1);
    let density = pop.filter(|_| land_m2 > 0.0).map(|p| p / (land_m2 / 1e6));
    // B25034: year structure built, 2 = 2020 or later ... 11 = 1939 or earlier (2024 release has 11 bins).
    let built = |cols: &[u32]| share("B25034", cols);
    Ok(format!(
        "{{\"geo\":\"{geo}\",\"release\":\"{release}\",\"land_km2\":{},\"population\":{},\"density_per_km2\":{},\"median_income\":{},\"median_year_built\":{},\"median_home_value\":{},\"median_rooms\":{},\"owner_share\":{},\"detached_share\":{},\"attached_share\":{},\"small_multi_share\":{},\"large_multi_share\":{},\"mobile_share\":{},\"built_pre1940\":{},\"built_1940_1969\":{},\"built_1970_1999\":{},\"built_2000_on\":{},\"heat_gas\":{},\"heat_electric\":{},\"heat_oil\":{}}}",
        f(Some(land_m2 / 1e6), 3),
        f(pop, 0),
        f(density, 0),
        f(est("B19013", 1), 0),
        f(est("B25035", 1), 0),
        f(est("B25077", 1), 0),
        f(est("B25018", 1), 1),
        f(share("B25003", &[2]), 3),
        f(share("B25024", &[2]), 3),
        f(share("B25024", &[3]), 3),
        f(share("B25024", &[4, 5, 6]), 3),
        f(share("B25024", &[7, 8, 9]), 3),
        f(share("B25024", &[10, 11]), 3),
        f(built(&[11]), 3),
        f(built(&[8, 9, 10]), 3),
        f(built(&[5, 6, 7]), 3),
        f(built(&[2, 3, 4]), 3),
        f(share("B25040", &[2]), 3),
        f(share("B25040", &[4]), 3),
        f(share("B25040", &[5]), 3),
    ))
}

/// The census covariates for a US point: tract and ZCTA figures.
pub fn us_census(lat: f64, lon: f64, cache: &Path) -> Result<String, String> {
    let (tract, tract_land, zcta) = us_geographies(lat, lon, cache)?;
    let t = acs(&format!("14000US{tract}"), tract_land, cache)?;
    let z = match zcta {
        Some((z, land)) => acs(&format!("86000US{z}"), land, cache).unwrap_or_else(|_| "null".into()),
        None => "null".into(),
    };
    Ok(format!("{{\"source\":\"US Census Bureau geocoder; ACS 5-year via Census Reporter\",\"tract\":{t},\"zcta\":{z}}}"))
}

/// Monthly normals: mean temperature (C) and precipitation (mm) per calendar month, and frost and hot days per year.
#[derive(Clone, Debug, PartialEq)]
pub struct Normals {
    pub t: [f64; 12],
    pub p: [f64; 12],
    pub frost_days: f64,
    pub hot_days: f64,
}

/// Normals from daily series (dates `YYYY-MM-DD`).
pub fn normals(time: &[&str], tmean: &[f64], tmin: &[f64], tmax: &[f64], precip: &[f64]) -> Option<Normals> {
    let mut ts = [0.0; 12];
    let mut ps = [0.0; 12];
    let mut n = [0usize; 12];
    let mut years = std::collections::BTreeSet::new();
    let (mut frost, mut hot) = (0usize, 0usize);
    for (i, d) in time.iter().enumerate() {
        let (Some(y), Some(m)) = (d.get(0..4), d.get(5..7).and_then(|m| m.parse::<usize>().ok())) else { continue };
        if !(1..=12).contains(&m) {
            continue;
        }
        let (Some(&tm), Some(&pr)) = (tmean.get(i), precip.get(i)) else { continue };
        if !tm.is_finite() || !pr.is_finite() {
            continue;
        }
        years.insert(y.to_string());
        ts[m - 1] += tm;
        ps[m - 1] += pr;
        n[m - 1] += 1;
        frost += tmin.get(i).is_some_and(|v| *v < 0.0) as usize;
        hot += tmax.get(i).is_some_and(|v| *v > 30.0) as usize;
    }
    let ny = years.len() as f64;
    if ny < 1.0 || n.iter().any(|&k| k == 0) {
        return None;
    }
    let mut t = [0.0; 12];
    let mut p = [0.0; 12];
    for m in 0..12 {
        t[m] = ts[m] / n[m] as f64;
        p[m] = ps[m] / ny;
    }
    Some(Normals { t, p, frost_days: frost as f64 / ny, hot_days: hot as f64 / ny })
}

/// The Koppen-Geiger class (Peel, Finlayson and McMahon 2007) of monthly normals; `north` picks the summer half.
pub fn koppen(nm: &Normals, north: bool) -> String {
    let t = &nm.t;
    let p = &nm.p;
    let mat = t.iter().sum::<f64>() / 12.0;
    let map: f64 = p.iter().sum();
    let tcold = t.iter().copied().fold(f64::MAX, f64::min);
    let thot = t.iter().copied().fold(f64::MIN, f64::max);
    let summer: Vec<usize> = if north { (3..9).collect() } else { (0..3).chain(9..12).collect() };
    let winter: Vec<usize> = (0..12).filter(|m| !summer.contains(m)).collect();
    let psum: f64 = summer.iter().map(|&m| p[m]).sum();
    let pdry = p.iter().copied().fold(f64::MAX, f64::min);
    let psdry = summer.iter().map(|&m| p[m]).fold(f64::MAX, f64::min);
    let pswet = summer.iter().map(|&m| p[m]).fold(f64::MIN, f64::max);
    let pwdry = winter.iter().map(|&m| p[m]).fold(f64::MAX, f64::min);
    let pwwet = winter.iter().map(|&m| p[m]).fold(f64::MIN, f64::max);
    let pth = if map > 0.0 && (map - psum) >= 0.7 * map {
        2.0 * mat
    } else if map > 0.0 && psum >= 0.7 * map {
        2.0 * mat + 28.0
    } else {
        2.0 * mat + 14.0
    };
    if thot < 10.0 {
        return if thot > 0.0 { "ET".into() } else { "EF".into() };
    }
    if map < 10.0 * pth {
        let a = if map < 5.0 * pth { "BW" } else { "BS" };
        return format!("{a}{}", if mat >= 18.0 { "h" } else { "k" });
    }
    if tcold >= 18.0 {
        return if pdry >= 60.0 {
            "Af".into()
        } else if pdry >= 100.0 - map / 25.0 {
            "Am".into()
        } else {
            "Aw".into()
        };
    }
    let first = if tcold > 0.0 { 'C' } else { 'D' };
    let second = if psdry < 40.0 && psdry < pwwet / 3.0 {
        's'
    } else if pwdry < pswet / 10.0 {
        'w'
    } else {
        'f'
    };
    let warm = t.iter().filter(|&&x| x >= 10.0).count();
    let third = if thot >= 22.0 {
        'a'
    } else if warm >= 4 {
        'b'
    } else if first == 'D' && tcold < -38.0 {
        'd'
    } else {
        'c'
    };
    format!("{first}{second}{third}")
}

/// The climate covariates of a point (Open-Meteo climate API, 1991-2020).
pub fn climate(lat: f64, lon: f64, cache: &Path) -> Result<String, String> {
    let url = format!(
        "https://climate-api.open-meteo.com/v1/climate?latitude={lat:.3}&longitude={lon:.3}&start_date=1991-01-01&end_date=2020-12-31&models=EC_Earth3P_HR&daily=temperature_2m_mean,temperature_2m_min,temperature_2m_max,precipitation_sum"
    );
    let t = get(&url, cache)?;
    let j = crate::json::parse(&t)?;
    let d = j.get("daily").ok_or("no daily series")?;
    let nums = |k: &str| -> Vec<f64> { d.get(k).and_then(|v| v.as_arr()).map(|a| a.iter().map(|x| x.as_f64().unwrap_or(f64::NAN)).collect()).unwrap_or_default() };
    let time: Vec<&str> = d.get("time").and_then(|v| v.as_arr()).map(|a| a.iter().filter_map(|x| x.as_str()).collect()).unwrap_or_default();
    let nm = normals(&time, &nums("temperature_2m_mean"), &nums("temperature_2m_min"), &nums("temperature_2m_max"), &nums("precipitation_sum")).ok_or("no normals")?;
    let list = |v: &[f64; 12]| v.iter().map(|x| format!("{x:.1}")).collect::<Vec<_>>().join(",");
    let mat = nm.t.iter().sum::<f64>() / 12.0;
    let map: f64 = nm.p.iter().sum();
    Ok(format!(
        "{{\"source\":\"Open-Meteo climate API, EC_Earth3P_HR, 1991-2020\",\"koppen\":\"{}\",\"mean_temp_c\":{mat:.1},\"coldest_month_c\":{:.1},\"warmest_month_c\":{:.1},\"precip_mm\":{map:.0},\"frost_days\":{:.0},\"hot_days\":{:.0},\"monthly_temp_c\":[{}],\"monthly_precip_mm\":[{}]}}",
        koppen(&nm, lat >= 0.0),
        nm.t.iter().copied().fold(f64::MAX, f64::min),
        nm.t.iter().copied().fold(f64::MIN, f64::max),
        nm.frost_days,
        nm.hot_days,
        list(&nm.t),
        list(&nm.p),
    ))
}

/// Covariates for every surveyed place in `out/places` that has none yet: `out/covariates/<id>.json`. Returns
/// (written, already there, not covered, failed).
pub fn run(out: &Path) -> std::io::Result<(usize, usize, usize, usize)> {
    let dir = out.join("covariates");
    let cache = dir.join("http");
    std::fs::create_dir_all(&cache)?;
    let (mut written, mut had, mut uncovered, mut failed) = (0, 0, 0, 0);
    let mut files: Vec<_> = std::fs::read_dir(out.join("places"))?.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json")).collect();
    files.sort();
    for f in files {
        let id = f.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let target = dir.join(format!("{id}.json"));
        if target.exists() {
            had += 1;
            continue;
        }
        let text = std::fs::read_to_string(&f)?;
        let Ok(j) = crate::json::parse(&text) else { continue };
        let (Some(lat), Some(lon)) = (j.get("lat").and_then(|v| v.as_f64()), j.get("lon").and_then(|v| v.as_f64())) else { continue };
        let country = j.get("country").and_then(|v| v.as_str()).unwrap_or("");
        let us = country == "US" || (country.is_empty() && crate::gather::in_us(lat, lon));
        let clim = climate(lat, lon, &cache);
        let census = if us { Some(us_census(lat, lon, &cache)) } else { None };
        if let Err(e) = &clim {
            eprintln!("covariates: {id}: climate: {e}");
        }
        if let Some(Err(e)) = &census {
            eprintln!("covariates: {id}: census: {e}");
        }
        if clim.is_err() && !matches!(census, Some(Ok(_))) {
            failed += 1;
            continue;
        }
        if census.is_none() {
            uncovered += 1;
        }
        let r = format!(
            "{{\"id\":\"{id}\",\"lat\":{lat:.6},\"lon\":{lon:.6},\"climate\":{},\"census\":{}}}",
            clim.unwrap_or_else(|_| "null".into()),
            census.and_then(Result::ok).unwrap_or_else(|| "null".into())
        );
        std::fs::write(&target, r + "\n")?;
        written += 1;
    }
    Ok((written, had, uncovered, failed))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nm(t: [f64; 12], p: [f64; 12]) -> Normals {
        Normals { t, p, frost_days: 0.0, hot_days: 0.0 }
    }

    #[test]
    fn koppen_classes_of_known_climates() {
        // Austin TX (Cfa), London (Cfb), Phoenix (BWh), Sacramento (Csa), Minneapolis (Dfa).
        let austin = nm([10.0, 12.0, 16.0, 20.0, 24.0, 28.0, 29.5, 29.7, 26.5, 21.0, 15.0, 11.0], [65.0, 55.0, 70.0, 60.0, 115.0, 95.0, 50.0, 60.0, 80.0, 95.0, 70.0, 65.0]);
        assert_eq!(koppen(&austin, true), "Cfa");
        let london = nm([5.0, 5.5, 7.5, 9.5, 13.0, 16.0, 18.5, 18.0, 15.5, 12.0, 8.0, 5.5], [55.0, 40.0, 42.0, 44.0, 49.0, 45.0, 45.0, 50.0, 49.0, 69.0, 60.0, 55.0]);
        assert_eq!(koppen(&london, true), "Cfb");
        let phoenix = nm([13.0, 15.0, 18.5, 22.5, 27.5, 32.5, 35.0, 34.5, 31.5, 25.0, 17.5, 12.5], [23.0, 23.0, 25.0, 6.0, 3.0, 1.0, 26.0, 25.0, 17.0, 15.0, 17.0, 23.0]);
        assert_eq!(koppen(&phoenix, true), "BWh");
        let sacramento = nm([8.0, 10.5, 12.5, 15.0, 19.0, 22.5, 24.5, 24.0, 22.0, 18.0, 12.0, 8.0], [92.0, 89.0, 70.0, 30.0, 14.0, 4.0, 0.0, 1.0, 5.0, 27.0, 59.0, 79.0]);
        assert_eq!(koppen(&sacramento, true), "Csa");
        let minneapolis = nm([-9.0, -6.5, 0.5, 8.5, 15.5, 21.0, 23.5, 22.0, 17.0, 9.5, 1.0, -6.5], [23.0, 20.0, 47.0, 75.0, 99.0, 111.0, 102.0, 109.0, 77.0, 66.0, 41.0, 29.0]);
        assert_eq!(koppen(&minneapolis, true), "Dfa");
    }

    #[test]
    fn normals_average_days_into_months() {
        let time = ["2000-01-01", "2000-01-02", "2000-02-01"];
        // Only January and February: incomplete, no normals.
        assert!(normals(&time, &[1.0, 3.0, 5.0], &[-1.0, 1.0, 1.0], &[5.0, 6.0, 7.0], &[2.0, 2.0, 1.0]).is_none());
    }
}
