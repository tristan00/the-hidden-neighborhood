use crate::build::Projection;
use crate::crs::{lambert93, Affine};
use crate::found::{BuildingFact, Found};
use crate::layers::{arcgis_attributes, arcgis_point_attributes, arcgis_where_attributes, geojson_outer_xy};
use crate::net::{enc, HttpClient};
use area::{Demographics, RoofMaterial, Vec2, Wall};
use serde_json::Value;

pub struct Output {
    pub demographics: Option<Demographics>,
    pub layer: Option<Found>,
}

pub fn fetch(http: &HttpClient, lat: f64, lon: f64, proj: &Projection) -> Result<Output, String> {
    match crate::export::country(lat, lon) {
        Some("US") => us_acs(http, lat, lon).map(|d| Output { demographics: Some(d), layer: None }),
        Some("GB") => uk_nomis(http, lat, lon).map(|d| Output { demographics: Some(d), layer: None }),
        Some("NL") => nl_cbs(http, proj.bbox()).map(|d| Output { demographics: Some(d), layer: None }),
        Some("FR") => fr_insee_bdnb(http, lat, lon, proj),
        Some("AU") => au_abs(http, lat, lon).map(|d| Output { demographics: Some(d), layer: None }),
        Some("DE") => de_zensus(http, proj.bbox()).map(|d| Output { demographics: Some(d), layer: None }),
        _ => Err("no open small-area census provider covers this location".into()),
    }
}

pub(crate) fn uk_postcode_codes(http: &HttpClient, lat: f64, lon: f64) -> Result<Value, String> {
    let pc = http.get_json(&format!("https://api.postcodes.io/postcodes?lon={lon:.6}&lat={lat:.6}&limit=1"), 25, 2)?;
    pc.get("result")
        .and_then(Value::as_array)
        .and_then(|a| a.first())
        .and_then(|r| r.get("codes"))
        .cloned()
        .ok_or_else(|| "postcodes.io: no nearby postcode".into())
}

fn car_shares(tot: f64, zero: f64, two_plus: f64) -> Option<(f32, f32)> {
    if tot <= 0.0 {
        return None;
    }
    let with_car = (tot - zero).max(1.0);
    Some(((zero / tot).clamp(0.0, 0.95) as f32, (two_plus / with_car).clamp(0.0, 0.95) as f32))
}

fn num(v: &Value, k: &str) -> Option<f64> {
    v.get(k)?.as_f64().filter(|x| x.is_finite())
}

fn norm5(raw: [f64; 5]) -> Option<([f32; 5], f32)> {
    let sum: f64 = raw.iter().map(|x| x.max(0.0)).sum();
    if sum <= 0.0 {
        return None;
    }
    let mut s = [0.0f32; 5];
    for i in 0..5 {
        s[i] = (raw[i].max(0.0) / sum) as f32;
    }
    let mean = s[0] + 2.0 * s[1] + 3.0 * s[2] + 4.0 * s[3] + 5.4 * s[4];
    Some((s, mean))
}

fn size_from_p1_mean(p1: f32, mean: f32) -> [f32; 5] {
    let p1 = p1.clamp(0.05, 0.90);
    let rem = (1.0 - p1).max(0.01);
    let target = ((mean - p1) / rem).clamp(2.0, 5.2);
    let mut best = [p1, rem, 0.0, 0.0, 0.0];
    let mut best_err = f32::MAX;
    for step in 0..=80 {
        let r = 0.05 + step as f32 * 0.015;
        let w = [1.0f32, r, r * r, r * r * r];
        let ws: f32 = w.iter().sum();
        let m = (2.0 * w[0] + 3.0 * w[1] + 4.0 * w[2] + 5.4 * w[3]) / ws;
        let err = (m - target).abs();
        if err < best_err {
            best_err = err;
            best = [p1, rem * w[0] / ws, rem * w[1] / ws, rem * w[2] / ws, rem * w[3] / ws];
        }
    }
    best
}

fn esri_tract_attrs(http: &HttpClient, service: &str, geoid: &str, fields: &str) -> Result<Value, String> {
    let url = format!("https://services.arcgis.com/P3ePLMYs2RVChkJx/arcgis/rest/services/{service}/FeatureServer/2/query");
    arcgis_where_attributes(http, &url, &format!("GEOID='{geoid}'"), fields)?
        .into_iter()
        .next()
        .ok_or_else(|| format!("Esri ACS {service}: no tract {geoid}"))
}

fn median_from_bins(bins: &[(f64, u16)]) -> Option<u16> {
    let total: f64 = bins.iter().map(|(c, _)| c.max(0.0)).sum();
    if total <= 0.0 {
        return None;
    }
    let mut acc = 0.0;
    for &(c, yr) in bins {
        acc += c.max(0.0);
        if acc >= total * 0.5 {
            return Some(yr);
        }
    }
    None
}

fn acs_median_year(a: &Value) -> Option<u16> {
    let bins: Vec<(f64, u16)> = [
        ("B25034_011E", 1935u16),
        ("B25034_010E", 1945),
        ("B25034_009E", 1955),
        ("B25034_008E", 1965),
        ("B25034_007E", 1975),
        ("B25034_006E", 1985),
        ("B25034_005E", 1995),
        ("B25034_004E", 2005),
        ("B25034_003E", 2015),
        ("B25034_002E", 2022),
    ]
    .into_iter()
    .map(|(k, yr)| (num(a, k).unwrap_or(0.0), yr))
    .collect();
    median_from_bins(&bins)
}

fn us_acs(http: &HttpClient, lat: f64, lon: f64) -> Result<Demographics, String> {
    let geoid = arcgis_point_attributes(
        http,
        "https://tigerweb.geo.census.gov/arcgis/rest/services/TIGERweb/Tracts_Blocks/MapServer/0/query",
        lat,
        lon,
        "GEOID,NAME",
    )?
    .into_iter()
    .next()
    .and_then(|a| a.get("GEOID").and_then(Value::as_str).map(str::to_string))
    .filter(|s| s.len() == 11)
    .ok_or("TigerWeb: no census tract at coordinate")?;
    let hh = esri_tract_attrs(
        http,
        "ACS_Household_Size_Boundaries",
        &geoid,
        "B25009_001E,B25009_002E,B25009_003E,B25009_004E,B25009_005E,B25009_006E,B25009_007E,B25009_008E,B25009_009E,B25009_011E,B25009_012E,B25009_013E,B25009_014E,B25009_015E,B25009_016E,B25009_017E",
    )?;
    let raw = [
        num(&hh, "B25009_003E").unwrap_or(0.0) + num(&hh, "B25009_011E").unwrap_or(0.0),
        num(&hh, "B25009_004E").unwrap_or(0.0) + num(&hh, "B25009_012E").unwrap_or(0.0),
        num(&hh, "B25009_005E").unwrap_or(0.0) + num(&hh, "B25009_013E").unwrap_or(0.0),
        num(&hh, "B25009_006E").unwrap_or(0.0) + num(&hh, "B25009_014E").unwrap_or(0.0),
        num(&hh, "B25009_007E").unwrap_or(0.0)
            + num(&hh, "B25009_008E").unwrap_or(0.0)
            + num(&hh, "B25009_009E").unwrap_or(0.0)
            + num(&hh, "B25009_015E").unwrap_or(0.0)
            + num(&hh, "B25009_016E").unwrap_or(0.0)
            + num(&hh, "B25009_017E").unwrap_or(0.0),
    ];
    let (size, mean_size) = norm5(raw).ok_or("Esri ACS: zero households in tract")?;
    let owner_share = num(&hh, "B25009_002E")
        .zip(num(&hh, "B25009_001E"))
        .filter(|(_, tot)| *tot > 0.0)
        .map(|(own, tot)| (own / tot).clamp(0.0, 1.0) as f32);
    let veh = esri_tract_attrs(http, "ACS_Vehicle_Availability_Boundaries", &geoid, "B08201_001E,B08201_002E,B08201_003E,B08201_004E,B08201_005E,B08201_006E").ok();
    let (no_car, second_car) = veh.as_ref().and_then(|v| {
        car_shares(
            num(v, "B08201_001E")?,
            num(v, "B08201_002E").unwrap_or(0.0),
            num(v, "B08201_004E").unwrap_or(0.0) + num(v, "B08201_005E").unwrap_or(0.0) + num(v, "B08201_006E").unwrap_or(0.0),
        )
    }).unzip();
    let hi = esri_tract_attrs(http, "ACS_Highlights_Population_Housing_Basics_Boundaries", &geoid, "B01001_calc_pctLT18E,B01001_calc_pctGE65E").ok();
    let senior = hi.as_ref().and_then(|v| num(v, "B01001_calc_pctGE65E")).map(|p| ((p as f32 / 100.0) * mean_size / 1.4).clamp(0.02, 0.85));
    let children = hi.as_ref().and_then(|v| num(v, "B01001_calc_pctLT18E")).map(|p| ((p as f32 / 100.0) * mean_size / 1.85).clamp(0.01, 0.80));
    let yr_attrs = esri_tract_attrs(
        http,
        "ACS_Housing_Units_by_Year_Built_Boundaries",
        &geoid,
        "B25034_002E,B25034_003E,B25034_004E,B25034_005E,B25034_006E,B25034_007E,B25034_008E,B25034_009E,B25034_010E,B25034_011E",
    ).ok();
    let median_year_built = yr_attrs.as_ref().and_then(acs_median_year);
    Ok(Demographics {
        source: format!("US Census ACS 5-year tract {geoid} (Esri Living Atlas)"),
        size: Some(size),
        mean_size,
        children,
        senior,
        no_car,
        second_car,
        owner_share,
        median_year_built,
        single_family_share: None,
        modelled: false,
    })
}

fn nomis_map(http: &HttpClient, dataset: &str, geo: &str, dim: &str) -> Result<Vec<(i64, f64)>, String> {
    let u = format!("https://www.nomisweb.co.uk/api/v01/dataset/{dataset}.data.json?geography={}&measures=20100", enc(geo));
    let v = http.get_json(&u, 30, 2)?;
    let obs = v.get("obs").and_then(Value::as_array).ok_or_else(|| format!("Nomis {dataset}: missing obs"))?;
    let out: Vec<(i64, f64)> = obs.iter().filter_map(|o| {
        let code = o.get(dim)?.get("value")?.as_i64()?;
        let val = o.get("obs_value")?.get("value")?.as_f64()?;
        Some((code, val))
    }).collect();
    if out.is_empty() { Err(format!("Nomis {dataset}: no rows for {geo}")) } else { Ok(out) }
}

fn uk_nomis(http: &HttpClient, lat: f64, lon: f64) -> Result<Demographics, String> {
    let codes = uk_postcode_codes(http, lat, lon)?;
    let lsoa = codes.get("lsoa21").or_else(|| codes.get("lsoa")).and_then(Value::as_str).ok_or("postcodes.io: missing LSOA")?;
    let find = |rows: &[(i64, f64)], code: i64| rows.iter().find(|r| r.0 == code).map_or(0.0, |r| r.1).max(0.0);
    let hh = nomis_map(http, "NM_2037_1", lsoa, "c2021_hhsize_10")?;
    let raw = [find(&hh, 2), find(&hh, 3), find(&hh, 4), find(&hh, 5), find(&hh, 6) + find(&hh, 7) + find(&hh, 8) + find(&hh, 9)];
    let (size, mean_size) = norm5(raw).ok_or("Nomis TS017: zero households")?;
    let cars = nomis_map(http, "NM_2063_1", lsoa, "c2021_cars_5").ok();
    let (no_car, second_car) = cars.as_ref().and_then(|r| car_shares(find(r, 0), find(r, 1), find(r, 3) + find(r, 4))).unzip();
    let comp = nomis_map(http, "NM_2023_1", lsoa, "c2021_hhcomp_15").ok();
    let (children, senior) = match comp.as_ref().and_then(|r| {
        let tot = find(r, 0);
        if tot <= 0.0 { return None; }
        let kids = find(r, 5) + find(r, 8) + find(r, 10) + find(r, 13);
        let olds = find(r, 1) + find(r, 3);
        Some(((kids / tot).clamp(0.01, 0.8) as f32, (olds / tot).clamp(0.02, 0.85) as f32))
    }) {
        Some((c, s)) => (Some(c), Some(s)),
        None => (None, None),
    };
    Ok(Demographics {
        source: format!("ONS Census 2021 LSOA {lsoa} via Nomis (OGL v3)"),
        size: Some(size),
        mean_size,
        children,
        senior,
        no_car,
        second_car,
        owner_share: None,
        median_year_built: None,
        single_family_share: None,
        modelled: false,
    })
}

fn nl_cbs(http: &HttpClient, (s, w, n, e): (f64, f64, f64, f64)) -> Result<Demographics, String> {
    let url = format!(
        "https://service.pdok.nl/cbs/wijkenbuurten/2024/wfs/v1_0?service=WFS&version=2.0.0&request=GetFeature&typeNames=wijkenbuurten:buurten&outputFormat=application/json&srsName=EPSG:4326&bbox={s:.6},{w:.6},{n:.6},{e:.6},urn:ogc:def:crs:EPSG::4326&count=5"
    );
    let v = http.get_json(&url, 30, 2)?;
    let props = v.get("features").and_then(Value::as_array).and_then(|a| {
        a.iter().filter_map(|f| f.get("properties")).max_by(|a, b| {
            num(a, "aantalHuishoudens").unwrap_or(-1.0).total_cmp(&num(b, "aantalHuishoudens").unwrap_or(-1.0))
        })
    }).ok_or("PDOK CBS: no buurt in square")?;
    let valid = |k: &str| num(props, k).filter(|x| *x >= 0.0);
    let mean_size = valid("gemiddeldeHuishoudsgrootte").filter(|x| *x >= 1.0).ok_or("PDOK CBS: missing mean household size")? as f32;
    let size = valid("percentageEenpersoonshuishoudens").map(|p| size_from_p1_mean((p / 100.0) as f32, mean_size));
    let children = valid("percentageHuishoudensMetKinderen").map(|x| (x / 100.0).clamp(0.01, 0.8) as f32);
    let senior = valid("percentagePersonen65JaarEnOuder").map(|x| ((x as f32 / 100.0) * mean_size / 1.35).clamp(0.02, 0.85));
    let (no_car, second_car) = match valid("personenautosPerHuishouden") {
        Some(c) => {
            let c = c as f32;
            let nc = (-c).exp().clamp(0.04, 0.90);
            let sc = ((1.0 - (1.0 + c) * (-c).exp()).max(0.0) / (1.0 - nc).max(0.05)).clamp(0.02, 0.85);
            (Some(nc), Some(sc))
        }
        None => (None, None),
    };
    let owner_share = valid("percentageKoopwoningen").map(|x| (x / 100.0).clamp(0.0, 1.0) as f32);
    let single_family_share = valid("percentageEengezinswoning").map(|x| (x / 100.0).clamp(0.0, 1.0) as f32);
    let name = props.get("buurtnaam").and_then(Value::as_str).unwrap_or("buurt");
    Ok(Demographics {
        source: format!("CBS Wijken en Buurten 2024 ({name}) via PDOK (CC BY 4.0)"),
        size,
        mean_size,
        children,
        senior,
        no_car,
        second_car,
        owner_share,
        median_year_built: None,
        single_family_share,
        modelled: false,
    })
}

fn fr_wall(txt: &str) -> Option<Wall> {
    let t = txt.to_ascii_uppercase();
    if t.contains("PIERRE") || t.contains("MEULIERE") || t.contains("MOELLON") { Some(Wall::Stone) }
    else if t.contains("BRIQUE") { Some(Wall::Brick) }
    else if t.contains("BETON") || t.contains("AGGLOMERE") || t.contains("PARPAING") { Some(Wall::Concrete) }
    else if t.contains("BOIS") { Some(Wall::Wood) }
    else if t.contains("METAL") { Some(Wall::Metal) }
    else { None }
}

fn fr_roof(txt: &str) -> Option<RoofMaterial> {
    let t = txt.to_ascii_uppercase();
    if t.contains("TUILE") { Some(RoofMaterial::ClayTile) }
    else if t.contains("ARDOISE") { Some(RoofMaterial::Slate) }
    else if t.contains("ZINC") || t.contains("ACIER") || t.contains("METAL") || t.contains("TOLE") { Some(RoofMaterial::Metal) }
    else if t.contains("BETON") || t.contains("BITUME") { Some(RoofMaterial::Bitumen) }
    else { None }
}

fn bdnb_ring(g: &Value, aff: &Affine) -> Option<Vec<Vec2>> {
    Some(geojson_outer_xy(g)?.into_iter().map(|(e, n)| {
        let (x, y) = aff.to_map(e, n);
        Vec2::new(x as f32, y as f32)
    }).collect())
}

fn insee_obs(http: &HttpClient, dataset: &str, query: &str) -> Result<Vec<(Value, f64)>, String> {
    let url = format!("https://api.insee.fr/melodi/data/{dataset}?{query}&maxResult=250");
    let v = http.get_json_headers(&url, &[("Accept", "application/json")], 30)?;
    let obs = v.get("observations").and_then(Value::as_array).ok_or_else(|| format!("INSEE {dataset}: missing observations"))?;
    let mut rows: Vec<(String, Value, f64)> = obs.iter().filter_map(|o| {
        let dims = o.get("dimensions")?.clone();
        let yr = dims.get("TIME_PERIOD").and_then(Value::as_str).unwrap_or("").to_string();
        let val = o.get("measures")?.get("OBS_VALUE_NIVEAU")?.get("value")?.as_f64()?;
        Some((yr, dims, val))
    }).collect();
    let latest = rows.iter().map(|r| r.0.as_str()).max().unwrap_or("").to_string();
    rows.retain(|r| r.0 == latest);
    if rows.is_empty() {
        Err(format!("INSEE {dataset}: no observations"))
    } else {
        Ok(rows.into_iter().map(|(_, d, v)| (d, v)).collect())
    }
}

fn fr_insee_bdnb(http: &HttpClient, lat: f64, lon: f64, proj: &Projection) -> Result<Output, String> {
    let comm = http.get_json(&format!("https://geo.api.gouv.fr/communes?lat={lat:.6}&lon={lon:.6}&fields=code,nom"), 30, 2)?;
    let c0 = comm.as_array().and_then(|a| a.first());
    let code = c0.and_then(|c| c.get("code")).and_then(Value::as_str);
    let nom = c0.and_then(|c| c.get("nom")).and_then(Value::as_str).unwrap_or("commune");
    let aff = Affine::with(proj, lambert93);
    let (e0, n0, e1, n1) = aff.span(proj.size, 20.0);
    let bdnb_url = format!(
        "https://api.bdnb.io/v1/bdnb/donnees/batiment_groupe_complet/bbox?xmin={e0:.1}&ymin={n0:.1}&xmax={e1:.1}&ymax={n1:.1}&srid=2154&limit=400"
    );
    let mut facts = Vec::new();
    let mut years = Vec::new();
    if let Ok(rows) = http.get_json(&bdnb_url, 30, 2) {
        if let Some(arr) = rows.as_array() {
            for r in arr {
                let year = num(r, "annee_construction").filter(|y| (1600.0..=2026.0).contains(y)).map(|y| y as u16);
                let units = num(r, "nb_log").filter(|u| *u >= 1.0 && *u <= 500.0).map(|u| u as u16);
                let wall = r.get("mat_mur_txt").and_then(Value::as_str).and_then(fr_wall);
                let roof = r.get("mat_toit_txt").and_then(Value::as_str).and_then(fr_roof);
                if let Some(y) = year { years.push(y); }
                if year.is_some() || units.is_some() || wall.is_some() || roof.is_some() {
                    if let Some(ring) = r.get("geom_groupe").and_then(|g| bdnb_ring(g, &aff)) {
                        facts.push(BuildingFact { at: ring, year, units, wall, roof, ..Default::default() });
                    }
                }
            }
        }
    }
    years.sort_unstable();
    let median_year_built = (!years.is_empty()).then(|| years[years.len() / 2]);
    let layer = (!facts.is_empty()).then(|| Found {
        title: "BDNB housing stock (CSTB, Licence Ouverte 2.0)".into(),
        source: crate::authority::SourceKind::Register,
        buildings: facts,
        ..Default::default()
    });
    let demographics = code.and_then(|insee| {
        let log = insee_obs(http, "DS_RP_LOGEMENT_PRINC", &format!("GEO=COM-{insee}&OCS=DW_MAIN&BUILD_END=_T&NRG_SRC=_T&NOR=_T&L_STAY=_T&CARPARK=_T")).ok()?;
        fn dim<'a>(d: &'a Value, k: &str) -> &'a str {
            d.get(k).and_then(Value::as_str).unwrap_or("")
        }
        let find_log = |m: &str, cars: &str, tdw: &str, tsh: &str| {
            log.iter().find(|(d, _)| dim(d, "RP_MEASURE") == m && dim(d, "CARS") == cars && dim(d, "TDW") == tdw && dim(d, "TSH") == tsh).map(|(_, v)| *v)
        };
        let hh = find_log("DWELLINGS", "_T", "_T", "_T").filter(|&v| v > 0.0)?;
        let pop = find_log("DWELLINGS_POPSIZE", "_T", "_T", "_T").filter(|&v| v > 0.0)?;
        let mean_size = (pop / hh).clamp(1.0, 6.0) as f32;
        let c0 = find_log("DWELLINGS", "C0", "_T", "_T");
        let c_ge1 = find_log("DWELLINGS", "C_GE1", "_T", "_T");
        let c_ge2 = find_log("DWELLINGS", "C_GE2", "_T", "_T");
        let no_car = c0.map(|v| (v / hh).clamp(0.0, 0.95) as f32);
        let second_car = c_ge2.zip(c_ge1).filter(|(_, g1)| *g1 > 0.0).map(|(g2, g1)| (g2 / g1).clamp(0.0, 0.95) as f32);
        let single_family_share = find_log("DWELLINGS", "_T", "1", "_T").map(|v| (v / hh).clamp(0.0, 1.0) as f32);
        let owner_share = find_log("DWELLINGS", "_T", "_T", "100").map(|v| (v / hh).clamp(0.0, 1.0) as f32);
        let men = insee_obs(http, "DS_RP_MENAGES_COMP", &format!("GEO=COM-{insee}&OCS=DW_MAIN&PCS=_T&RP_MEASURE=DWELLINGS")).ok();
        let find_tph = |tph: &str| men.as_ref()?.iter().find(|(d, _)| dim(d, "TPH") == tph).map(|(_, v)| *v);
        let size = find_tph("11").map(|p1| size_from_p1_mean((p1 / hh) as f32, mean_size));
        let children = find_tph("MF21").zip(find_tph("MF222")).map(|(a, b)| ((a + b) / hh).clamp(0.01, 0.85) as f32);
        let ages = insee_obs(http, "DS_RP_MENAGES_PRINC", &format!("GEO=COM-{insee}&CIVIL_STATUS=_T&COUPLE=_T&OCS=_T&NOC=_T&RP_MEASURE=POP")).ok();
        let find_age = |a: &str| ages.as_ref()?.iter().find(|(d, _)| dim(d, "AGE") == a).map(|(_, v)| *v);
        let senior = find_age("Y65T79")
            .zip(find_age("Y_GE80"))
            .zip(find_age("Y_GE15"))
            .filter(|(_, tot)| *tot > 0.0)
            .map(|((a, b), tot)| (((a + b) / tot) as f32 * mean_size / 1.35).clamp(0.02, 0.85));
        Some(Demographics {
            source: format!("INSEE RP commune {nom} ({insee}) via Melodi (Licence Ouverte 2.0)"),
            size,
            mean_size,
            children,
            senior,
            no_car,
            second_car,
            owner_share,
            median_year_built,
            single_family_share,
            modelled: false,
        })
    });
    if demographics.is_none() && layer.is_none() {
        Err("FR INSEE / BDNB: no records".into())
    } else {
        Ok(Output { demographics, layer })
    }
}

fn abs_sdmx(http: &HttpClient, dataflow: &str, key: &str) -> Result<Vec<(Vec<String>, f64)>, String> {
    let url = format!("https://data.api.abs.gov.au/rest/data/ABS,{dataflow}/{key}?dimensionAtObservation=AllDimensions");
    let v = http.get_json_headers(&url, &[("Accept", "application/vnd.sdmx.data+json;version=1.0")], 30)?;
    let dims = v.pointer("/data/structure/dimensions/observation").and_then(Value::as_array).ok_or("ABS: missing dimensions")?;
    let obs = v.pointer("/data/dataSets/0/observations").and_then(Value::as_object).ok_or("ABS: missing observations")?;
    let mut out = Vec::new();
    for (k, arr) in obs {
        let Some(val) = arr.as_array().and_then(|a| a.first()).and_then(Value::as_f64).filter(|x| x.is_finite()) else { continue };
        let codes: Option<Vec<String>> = k.split(':').enumerate().map(|(i, s)| {
            let idx: usize = s.parse().ok()?;
            dims.get(i)?.get("values")?.get(idx)?.get("id")?.as_str().map(str::to_string)
        }).collect();
        if let Some(c) = codes {
            out.push((c, val));
        }
    }
    Ok(out)
}

fn au_abs(http: &HttpClient, lat: f64, lon: f64) -> Result<Demographics, String> {
    let attrs = arcgis_point_attributes(
        http,
        "https://geo.abs.gov.au/arcgis/rest/services/ASGS2021/SA2/MapServer/0/query",
        lat,
        lon,
        "sa2_code_2021,sa2_name_2021,state_code_2021",
    )?
    .into_iter()
    .next()
    .ok_or("ABS: no SA2 at coordinate")?;
    let sa2 = attrs.get("sa2_code_2021").and_then(Value::as_str).ok_or("ABS: missing sa2_code_2021")?;
    let name = attrs.get("sa2_name_2021").and_then(Value::as_str).unwrap_or(sa2);
    let state = attrs.get("state_code_2021").and_then(Value::as_str).ok_or("ABS: missing state_code_2021")?;
    let g35 = abs_sdmx(http, "C21_G35_SA2", &format!("..{sa2}.SA2.{state}"))?;
    let nprd = |code: &str| g35.iter().find(|(c, _)| c.first().map(String::as_str) == Some(code) && c.get(1).map(String::as_str) == Some("_T")).map_or(0.0, |(_, v)| *v);
    let (size, mean_from_dist) = norm5([nprd("1"), nprd("2"), nprd("3"), nprd("4"), nprd("5") + nprd("6")]).ok_or("ABS C21_G35: zero households")?;
    let mean_size = abs_sdmx(http, "C21_G02_SA2", &format!(".{sa2}.SA2.{state}"))
        .ok()
        .and_then(|rows| rows.into_iter().find(|(c, _)| c.first().map(String::as_str) == Some("8")).map(|(_, v)| v as f32))
        .filter(|v| (1.0..=8.0).contains(v))
        .unwrap_or(mean_from_dist);
    let g34 = abs_sdmx(http, "C21_G34_SA2", &format!("..{sa2}.SA2.{state}")).ok();
    let (no_car, second_car) = g34.as_ref().and_then(|rows| {
        let get = |k: &str| rows.iter().find(|(c, _)| c.first().map(String::as_str) == Some(k) && c.get(1).map(String::as_str) == Some("D")).map_or(0.0, |(_, v)| *v);
        let tot = get("V_T").max(get("0") + get("1") + get("2") + get("3") + get("4"));
        car_shares(tot, get("0"), get("2") + get("3") + get("4"))
    }).unzip();
    let owner_share = abs_sdmx(http, "C21_G37_SA2", &format!("..{sa2}.SA2.{state}")).ok().and_then(|rows| {
        let get = |k: &str| rows.iter().find(|(c, _)| c.first().map(String::as_str) == Some(k) && c.get(1).map(String::as_str) == Some("_T")).map_or(0.0, |(_, v)| *v);
        let tot = get("_T");
        (tot > 0.0).then(|| ((get("1") + get("2")) / tot).clamp(0.0, 1.0) as f32)
    });
    let single_family_share = abs_sdmx(http, "C21_G36_SA2", &format!("..{sa2}.SA2.{state}")).ok().and_then(|rows| {
        let get = |k: &str| rows.iter().find(|(c, _)| c.first().map(String::as_str) == Some(k) && c.get(1).map(String::as_str) == Some("D")).map_or(0.0, |(_, v)| *v);
        let tot = get("OCC");
        (tot > 0.0).then(|| (get("11") / tot).clamp(0.0, 1.0) as f32)
    });
    let g01 = abs_sdmx(http, "C21_G01_SA2", &format!("..{sa2}.SA2.{state}")).ok();
    let (children, senior) = match g01.as_ref().and_then(|rows| {
        let get = |k: &str| rows.iter().find(|(c, _)| c.first().map(String::as_str) == Some("3") && c.get(1).map(String::as_str) == Some(k)).map_or(0.0, |(_, v)| *v);
        let tot = get("P_1");
        if tot <= 0.0 { return None; }
        let kids = ((get("0_4") + get("5_14")) / tot) as f32;
        let olds = ((get("65_74") + get("75_84") + get("GE85")) / tot) as f32;
        Some(((kids * mean_size / 1.6).clamp(0.01, 0.80), (olds * mean_size / 1.4).clamp(0.02, 0.85)))
    }) {
        Some((c, s)) => (Some(c), Some(s)),
        None => (None, None),
    };
    Ok(Demographics {
        source: format!("ABS Census 2021 SA2 {name} ({sa2}) (CC BY 4.0)"),
        size: Some(size),
        mean_size,
        children,
        senior,
        no_car,
        second_car,
        owner_share,
        median_year_built: None,
        single_family_share,
        modelled: false,
    })
}

fn de_zensus(http: &HttpClient, bbox: (f64, f64, f64, f64)) -> Result<Demographics, String> {
    let rows = arcgis_attributes(
        http,
        "https://services2.arcgis.com/jUpNdisbWqRpMo35/arcgis/rest/services/Zensus2022_grid_final/FeatureServer/0/query",
        bbox,
        "1=1",
        "Einwohner,Unter18,a65undaelter,DurchschnHHGroesse,Eigentuemerquote,Vor1919,a1919bis1948,a1949bis1978,a1979bis1990,a1991bis2000,a2001bis2010,a2011bis2019,a2020undspaeter",
        100,
    )?;
    let (mut pop, mut u18, mut o65) = (0.0f64, 0.0f64, 0.0f64);
    let (mut hh_w, mut hh_sum) = (0.0f64, 0.0f64);
    let (mut own_w, mut own_sum) = (0.0f64, 0.0f64);
    let era_keys = [
        ("Vor1919", 1905u16),
        ("a1919bis1948", 1934),
        ("a1949bis1978", 1964),
        ("a1979bis1990", 1985),
        ("a1991bis2000", 1995),
        ("a2001bis2010", 2005),
        ("a2011bis2019", 2015),
        ("a2020undspaeter", 2021),
    ];
    let mut era_counts = [0.0f64; 8];
    for a in &rows {
        let p = num(a, "Einwohner").unwrap_or(0.0).max(0.0);
        pop += p;
        u18 += num(a, "Unter18").unwrap_or(0.0).max(0.0);
        o65 += num(a, "a65undaelter").unwrap_or(0.0).max(0.0);
        let wt = p.max(1.0);
        if let Some(h) = num(a, "DurchschnHHGroesse").filter(|&x| (1.0..=8.0).contains(&x)) {
            hh_sum += h * wt;
            hh_w += wt;
        }
        if let Some(o) = num(a, "Eigentuemerquote").filter(|&x| (0.0..=100.0).contains(&x)) {
            own_sum += o * wt;
            own_w += wt;
        }
        for (i, (k, _)) in era_keys.iter().enumerate() {
            era_counts[i] += num(a, k).unwrap_or(0.0).max(0.0);
        }
    }
    if hh_w <= 0.0 {
        return Err("DE Zensus 2022: no populated 100 m grid cells in square".into());
    }
    let mean_size = (hh_sum / hh_w) as f32;
    let children = (pop > 0.0).then(|| ((u18 / pop) as f32 * mean_size / 1.7).clamp(0.01, 0.80));
    let senior = (pop > 0.0).then(|| ((o65 / pop) as f32 * mean_size / 1.35).clamp(0.02, 0.85));
    let owner_share = (own_w > 0.0).then(|| ((own_sum / own_w) / 100.0).clamp(0.0, 1.0) as f32);
    let bins: Vec<(f64, u16)> = era_keys.iter().enumerate().map(|(i, &(_, yr))| (era_counts[i], yr)).collect();
    let median_year_built = median_from_bins(&bins);
    Ok(Demographics {
        source: "Statistische Aemter Zensus 2022 100 m Gitter (Esri Deutschland, dl-de/by-2-0)".into(),
        size: None,
        mean_size,
        children,
        senior,
        no_car: None,
        second_car: None,
        owner_share,
        median_year_built,
        single_family_share: None,
        modelled: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_distribution_preserves_p1_and_mean() {
        let s = size_from_p1_mean(0.83, 1.2);
        assert!((s.iter().sum::<f32>() - 1.0).abs() < 1e-4);
        assert!((s[0] - 0.83).abs() < 1e-4);
        let m = s[0] + 2.0 * s[1] + 3.0 * s[2] + 4.0 * s[3] + 5.4 * s[4];
        assert!((m - 1.2).abs() < 0.08, "{m}");
    }

    #[test]
    fn acs_median_year_finds_middle_decade() {
        let v: Value = serde_json::from_str(r#"{"B25034_004E":100,"B25034_007E":300,"B25034_011E":100}"#).unwrap();
        assert_eq!(acs_median_year(&v), Some(1975));
    }
}
