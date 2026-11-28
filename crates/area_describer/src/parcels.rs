
use crate::json::{self, Json};
use crate::net;
use crate::osm::LatLon;
use std::path::Path;

pub struct Provider {
    pub id: &'static str,
    pub title: &'static str,
    pub covers: (f64, f64, f64, f64),
    pub url: &'static str,
    pub fields: &'static str,
    pub storeys: Option<&'static str>,
    pub year: Option<&'static str>,
    pub use_field: Option<&'static str>,
    pub residential: fn(&str) -> bool,
    pub page: u32,
    pub wfs_type: Option<&'static str>,
}

pub const PROVIDERS: &[Provider] = &[
    Provider {
        id: "nyc_mappluto",
        title: "NYC Department of City Planning MapPLUTO tax lots",
        covers: (40.47, -74.27, 40.93, -73.68),
        url: "https://services5.arcgis.com/GfwWNkhOj9bNBqoJ/ArcGIS/rest/services/MAPPLUTO/FeatureServer/0",
        fields: "BBL,NumFloors,YearBuilt,LandUse,Version",
        storeys: Some("NumFloors"),
        year: Some("YearBuilt"),
        use_field: Some("LandUse"),
        residential: |c| matches!(c.trim(), "01" | "02" | "03" | "04" | "1" | "2" | "3" | "4"),
        page: 2000,
        wfs_type: None,
    },
    Provider {
        id: "ga_fulton",
        title: "Fulton County tax parcels (Georgia; Atlanta and its north and south suburbs)",
        covers: (33.50, -84.86, 34.19, -84.09),
        url: "https://gismaps.fultoncountyga.gov/arcgispub/rest/services/OpenData/Tax_Parcels/MapServer/0",
        fields: "LUCode,LivUnits",
        storeys: None,
        year: None,
        use_field: Some("LUCode"),
        residential: |c| c.starts_with('1') && c != "100",
        page: 2000,
        wfs_type: None,
    },
    Provider {
        id: "ma",
        title: "MassGIS Property Tax Parcels (Massachusetts assessors)",
        covers: (41.18, -73.51, 42.89, -69.85),
        url: "https://services1.arcgis.com/hGdibHYSPO59RG1h/arcgis/rest/services/Massachusetts_Property_Tax_Parcels/FeatureServer/0",
        fields: "STORIES,YEAR_BUILT,USE_CODE,STYLE,UNITS",
        storeys: Some("STORIES"),
        year: Some("YEAR_BUILT"),
        use_field: Some("USE_CODE"),
        residential: |c| c.starts_with('1') || c.starts_with("01"),
        page: 2000,
        wfs_type: None,
    },
    Provider {
        id: "wi",
        title: "Wisconsin Statewide Parcel Map (V12)",
        covers: (42.49, -92.89, 47.31, -86.25),
        url: "https://services3.arcgis.com/n6uYoouQZW75n5WI/arcgis/rest/services/Wisconsin_Statewide_Parcels_DB/FeatureServer/0",
        fields: "PROPCLASS,AUXCLASS",
        storeys: None,
        year: None,
        use_field: Some("PROPCLASS"),
        residential: |c| c.split(',').any(|p| p.trim() == "1"),
        page: 1000,
        wfs_type: None,
    },
    Provider {
        id: "ut_slco",
        title: "UGRC Land Information Records, Salt Lake County (Utah)",
        covers: (40.41, -112.23, 40.92, -111.55),
        url: "https://services1.arcgis.com/99lidPhWCzftIe9K/arcgis/rest/services/Parcels_SaltLake_LIR/FeatureServer/0",
        fields: "PROP_CLASS,FLOORS_CNT,BUILT_YR",
        storeys: Some("FLOORS_CNT"),
        year: Some("BUILT_YR"),
        use_field: Some("PROP_CLASS"),
        residential: |c| c.starts_with("Residential") || c.contains("Apartment") || c.contains("Condo"),
        page: 2000,
        wfs_type: None,
    },
    Provider {
        id: "mn_ramsey",
        title: "Ramsey County attributed parcels (Minnesota)",
        covers: (44.89, -93.23, 45.12, -92.98),
        url: "https://gis.ramseycountymn.gov/server/rest/services/Cadastral/CAD_AttributedParcelPoly_ViewOnly/FeatureServer/0",
        fields: "LandUseCode,Stories,YearBuilt",
        storeys: Some("Stories"),
        year: Some("YearBuilt"),
        use_field: Some("LandUseCode"),
        residential: |c| c.starts_with('4') || c.starts_with('5'),
        page: 2000,
        wfs_type: None,
    },
    Provider {
        id: "tx_travis",
        title: "Travis Central Appraisal District parcels, via Travis County tax maps (Texas)",
        covers: (30.02, -98.18, 30.63, -97.37),
        url: "https://taxmaps.traviscountytx.gov/arcgis/rest/services/Parcels/FeatureServer/0",
        fields: "land_state_cd,F1year_imprv",
        storeys: None,
        year: Some("F1year_imprv"),
        use_field: Some("land_state_cd"),
        residential: |c| c.starts_with('A') || c.starts_with('B') || c.starts_with('E'),
        page: 2000,
        wfs_type: None,
    },
    Provider {
        id: "co_denver",
        title: "City and County of Denver parcels (Colorado)",
        covers: (39.61, -105.22, 39.92, -104.60),
        url: "https://services1.arcgis.com/zdB7qR0BtYrg0Xpl/arcgis/rest/services/ODC_PROP_PARCELS_A/FeatureServer/245",
        fields: "D_CLASS_CN,RES_ORIG_YEAR_BUILT",
        storeys: None,
        year: Some("RES_ORIG_YEAR_BUILT"),
        use_field: Some("D_CLASS_CN"),
        residential: |c| {
            let c = c.to_ascii_uppercase();
            ["SFR", "RESID", "CONDO", "MULTI", "DUPLEX", "TRIPLEX", "ROW", "APART"].iter().any(|k| c.contains(k))
        },
        page: 2000,
        wfs_type: None,
    },
    Provider {
        id: "tx_collin",
        title: "Collin Central Appraisal District parcels (Texas)",
        covers: (32.98, -96.85, 33.41, -96.29),
        url: "https://services2.arcgis.com/uXyoacYrZTPTKD3R/arcgis/rest/services/CCAD_Parcel_Feature_Set/FeatureServer/4",
        fields: "imprvClassCd,imprvYearBuilt",
        storeys: None,
        year: Some("imprvYearBuilt"),
        use_field: Some("imprvClassCd"),
        residential: |c| c.starts_with('R'),
        page: 2000,
        wfs_type: None,
    },
    Provider {
        id: "ca_scc",
        title: "Santa Clara County parcels (California)",
        covers: (36.89, -122.21, 37.49, -121.21),
        url: "https://services2.arcgis.com/tcv2cMrq63AgvbHF/arcgis/rest/services/Parcels_Public_View/FeatureServer/0",
        fields: "Year_Built",
        storeys: None,
        year: Some("Year_Built"),
        use_field: None,
        residential: |_| true,
        page: 2000,
        wfs_type: None,
    },
    Provider {
        id: "ca_alameda",
        title: "Alameda County parcels (California)",
        covers: (37.45, -122.37, 37.91, -121.47),
        url: "https://services5.arcgis.com/ROBnTHSNjoZ2Wm1P/arcgis/rest/services/Parcels/FeatureServer/0",
        fields: "UseCode",
        storeys: None,
        year: None,
        use_field: Some("UseCode"),
        residential: |c| ["1", "2", "3", "7"].iter().any(|k| c.starts_with(k)),
        page: 2000,
        wfs_type: None,
    },
    Provider {
        id: "mn",
        title: "Minnesota open parcels (MnGeo, opted-in counties)",
        covers: (43.49, -97.24, 49.39, -89.49),
        url: "https://enterprise.gisdata.mn.gov/aghost/rest/services/us_mn_state_mngeo/plan_parcels_open/FeatureServer/0",
        fields: "useclass1,year_built",
        storeys: None,
        year: Some("year_built"),
        use_field: Some("useclass1"),
        residential: |c| {
            let c = c.to_ascii_uppercase();
            c.contains("RES") || c.contains("APART") || c.contains("HOMESTEAD")
        },
        page: 2000,
        wfs_type: None,
    },
    Provider {
        id: "co",
        title: "Colorado public parcels (OIT, statewide)",
        covers: (36.99, -109.06, 41.00, -102.05),
        url: "https://gis.colorado.gov/public/rest/services/Address_and_Parcel/Colorado_Public_Parcels/FeatureServer/0",
        fields: "landUseDsc",
        storeys: None,
        year: None,
        use_field: Some("landUseDsc"),
        residential: |c| {
            let c = c.to_ascii_uppercase();
            ["SFR", "RESID", "CONDO", "MULTI", "DUPLEX", "APART", "SINGLE FAM", "TOWNH"].iter().any(|k| c.contains(k))
        },
        page: 2000,
        wfs_type: None,
    },
    Provider {
        id: "ca",
        title: "California statewide parcels (CAL FIRE)",
        covers: (32.38, -125.00, 42.15, -113.35),
        url: "https://bz1uwWPKUInZBK94.svcs5.arcgis.com/bz1uwWPKUInZBK94/arcgis/rest/services/CA_Statewide_Parcels_Public_view/FeatureServer/0",
        fields: "OBJECTID",
        storeys: None,
        year: None,
        use_field: None,
        residential: |_| true,
        page: 2000,
        wfs_type: None,
    },
    Provider {
        id: "au_nsw",
        title: "NSW Land Parcel and Property Theme (NSW Spatial Services, CC BY 4.0)",
        covers: (-37.6, 140.9, -28.1, 153.7),
        url: "https://portal.spatial.nsw.gov.au/server/rest/services/NSW_Land_Parcel_Property_Theme/FeatureServer/8",
        fields: "classsubtype",
        storeys: None,
        year: None,
        use_field: Some("classsubtype"),
        residential: |c| c == "1",
        page: 2000,
        wfs_type: None,
    },
    Provider {
        id: "au_qld",
        title: "Queensland Land Parcel Property Framework, base parcels (State of Queensland, CC BY 4.0)",
        covers: (-29.2, 137.9, -9.0, 153.6),
        url: "https://spatial-gis.information.qld.gov.au/arcgis/rest/services/PlanningCadastre/LandParcelPropertyFramework/MapServer/8",
        fields: "parcel_typ",
        storeys: None,
        year: None,
        use_field: Some("parcel_typ"),
        residential: |c| c == "Lot Type Parcel",
        page: 1000,
        wfs_type: None,
    },
    Provider {
        id: "ca_mississauga",
        title: "City of Mississauga parcels (Open Government Licence - Mississauga)",
        covers: (43.47, -79.81, 43.74, -79.52),
        url: "https://services6.arcgis.com/hM5ymMLbxIyWTjn2/arcgis/rest/services/Parcel/FeatureServer/0",
        fields: "CITY_PIN",
        storeys: None,
        year: None,
        use_field: None,
        residential: |_| true,
        page: 2000,
        wfs_type: None,
    },
    Provider {
        id: "ca_toronto",
        title: "City of Toronto property boundaries (Open Government Licence - Toronto)",
        covers: (43.58, -79.64, 43.86, -79.11),
        url: "https://gis.toronto.ca/arcgis/rest/services/cot_geospatial27/MapServer/36",
        fields: "FEATURE_TYPE",
        storeys: None,
        year: None,
        use_field: None,
        residential: |_| true,
        page: 1000,
        wfs_type: None,
    },
    Provider {
        id: "ca_london",
        title: "City of London (Ontario) parcels (open data)",
        covers: (42.82, -81.42, 43.08, -81.08),
        url: "https://maps.london.ca/server/rest/services/OpenData/OpenData_BaseMaps/MapServer/53",
        fields: "GIS_ID",
        storeys: None,
        year: None,
        use_field: None,
        residential: |_| true,
        page: 1000,
        wfs_type: None,
    },
    Provider {
        id: "ch_av",
        title: "Amtliche Vermessung (official cadastral survey), cantons via geodienste.ch",
        covers: (45.8, 5.9, 47.85, 10.5),
        url: "https://wfs.geodienste.ch/av_0/deu",
        fields: "",
        storeys: None,
        year: None,
        use_field: None,
        residential: |_| true,
        page: 1000,
        wfs_type: Some("RESF"),
    },
    Provider {
        id: "nl_brk",
        title: "Kadastrale kaart, Kadaster via PDOK (CC0)",
        covers: (50.75, 3.2, 53.7, 7.25),
        url: "https://service.pdok.nl/kadaster/kadastralekaart/wfs/v5_0",
        fields: "",
        storeys: None,
        year: None,
        use_field: None,
        residential: |_| true,
        page: 1000,
        wfs_type: Some("kadastralekaart:Perceel"),
    },
    Provider {
        id: "fr_cadastre",
        title: "Parcellaire Express, IGN (Licence Ouverte 2.0)",
        covers: (41.3, -5.2, 51.1, 9.6),
        url: "https://data.geopf.fr/wfs/ows",
        fields: "",
        storeys: None,
        year: None,
        use_field: None,
        residential: |_| true,
        page: 1000,
        wfs_type: Some("CADASTRALPARCELS.PARCELLAIRE_EXPRESS:parcelle"),
    },
];

#[derive(Clone, Debug, PartialEq)]
pub struct Parcel {
    pub ring: Vec<LatLon>,
    pub storeys: Option<f32>,
    pub year_built: Option<u16>,
    pub residential: bool,
    pub surveyed: bool,
    pub source: String,
}

pub fn providers_for(lat: f64, lon: f64) -> Vec<&'static Provider> {
    PROVIDERS
        .iter()
        .filter(|p| p.covers.0 <= lat && lat <= p.covers.2 && p.covers.1 <= lon && lon <= p.covers.3)
        .filter(|p| !(crate::swiss::covers(lat, lon) && p.id == "fr_cadastre"))
        .filter(|p| p.id != "nl_brk" || crate::borders::in_netherlands(lat, lon))
        .collect()
}

pub fn parse_storeys(v: &str) -> Option<f32> {
    let v = v.trim();
    let end = v.find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(v.len());
    let n: f32 = v[..end].parse().ok()?;
    let extra = match v[end..].trim().chars().next() {
        Some('H') | Some('h') | Some('A') | Some('a') => 0.5,
        _ => 0.0,
    };
    let s = n + extra;
    (s > 0.0 && s <= 60.0).then_some(s)
}

fn query_url(p: &Provider, (s, w, n, e): (f64, f64, f64, f64), offset: u32, ordered: bool) -> String {
    if let Some(t) = p.wfs_type {
        return format!(
            "{}?SERVICE=WFS&VERSION=2.0.0&REQUEST=GetFeature&TYPENAMES={t}&OUTPUTFORMAT={}&SRSNAME=EPSG:4326&BBOX={s:.6},{w:.6},{n:.6},{e:.6},urn:ogc:def:crs:EPSG::4326&COUNT={}&STARTINDEX={offset}",
            p.url,
            if p.id == "ch_av" { "application/json;%20subtype=geojson" } else { "application/json" },
            p.page
        );
    }
    let mut params = vec![
        ("where", "1=1".to_string()),
        ("geometry", format!("{w:.6},{s:.6},{e:.6},{n:.6}")),
        ("geometryType", "esriGeometryEnvelope".into()),
        ("inSR", "4326".into()),
        ("spatialRel", "esriSpatialRelIntersects".into()),
        ("outFields", p.fields.into()),
        ("outSR", "4326".into()),
        ("geometryPrecision", "7".into()),
        ("resultOffset", offset.to_string()),
        ("resultRecordCount", p.page.to_string()),
        ("f", "geojson".into()),
    ];
    if ordered {
        params.push(("orderByFields", "OBJECTID".into()));
    }
    let q: Vec<String> = params.iter().map(|(k, v)| format!("{k}={}", net::enc(v))).collect();
    format!("{}/query?{}", p.url, q.join("&"))
}

pub fn cache_path(cache_dir: &Path, p: &Provider, (s, w, n, e): (f64, f64, f64, f64)) -> std::path::PathBuf {
    cache_dir.join(format!("parcels_{}_{s:.5}_{w:.5}_{n:.5}_{e:.5}.json", p.id))
}

pub fn fetch_cached(p: &Provider, bbox: (f64, f64, f64, f64), cache_dir: &Path) -> Result<String, String> {
    let path = cache_path(cache_dir, p, bbox);
    let bytes = net::cached(&path, || {
        let mut feats: Vec<String> = Vec::new();
        let mut offset = 0;
        let mut ordered = true;
        loop {
            let body = net::get_retry(&query_url(p, bbox, offset, ordered), 90, 3)?;
            let text = String::from_utf8_lossy(&body).into_owned();
            let j = json::parse(&text)?;
            if j.get("error").is_some() {
                if ordered && offset == 0 && text.contains("OBJECTID") {
                    ordered = false;
                    continue;
                }
                return Err(format!("{}: {}", p.id, text.chars().take(200).collect::<String>()));
            }
            let n = j.get("features").and_then(Json::as_arr).map_or(0, |a| a.len());
            feats.push(features_text(&text));
            let more = j.get("exceededTransferLimit").or_else(|| j.get("properties").and_then(|q| q.get("exceededTransferLimit")));
            let full_wfs_page = p.wfs_type.is_some() && n as u32 >= p.page;
            if n == 0 || !(matches!(more, Some(Json::Bool(true))) || full_wfs_page) {
                break;
            }
            offset += n as u32;
        }
        let body: Vec<&str> = feats.iter().map(String::as_str).filter(|s| !s.trim().is_empty()).collect();
        Ok(format!("{{\"type\":\"FeatureCollection\",\"features\":[{}]}}", body.join(",")).into_bytes())
    })?;
    String::from_utf8(bytes).map_err(|e| e.to_string())
}

fn features_text(text: &str) -> String {
    let Some(at) = text.find("\"features\"") else { return String::new() };
    let Some(open) = text[at..].find('[').map(|i| at + i) else { return String::new() };
    let b = text.as_bytes();
    let (mut depth, mut in_str, mut esc) = (0i32, false, false);
    for (i, &c) in b.iter().enumerate().skip(open) {
        if in_str {
            match (esc, c) {
                (true, _) => esc = false,
                (false, b'\\') => esc = true,
                (false, b'"') => in_str = false,
                _ => {}
            }
            continue;
        }
        match c {
            b'"' => in_str = true,
            b'[' | b'{' => depth += 1,
            b']' | b'}' => {
                depth -= 1;
                if depth == 0 {
                    return text[open + 1..i].to_string();
                }
            }
            _ => {}
        }
    }
    String::new()
}

fn ring_of(j: &Json) -> Option<Vec<LatLon>> {
    let mut r: Vec<LatLon> = j.as_arr()?.iter().filter_map(|c| {
        let c = c.as_arr()?;
        Some((c.get(1)?.as_f64()?, c.first()?.as_f64()?))
    }).collect();
    if r.len() > 1 && r.first() == r.last() {
        r.pop();
    }
    (r.len() >= 3).then_some(r)
}

pub fn parse(p: &Provider, text: &str) -> Result<Vec<Parcel>, String> {
    let j = json::parse(text)?;
    let mut out: Vec<Parcel> = Vec::new();
    for f in j.get("features").and_then(Json::as_arr).unwrap_or(&[]) {
        let Some(g) = f.get("geometry") else { continue };
        let coords = g.get("coordinates");
        let ring = match g.get("type").and_then(Json::as_str) {
            Some("Polygon") => coords.and_then(Json::as_arr).and_then(|a| a.first()).and_then(ring_of),
            Some("MultiPolygon") => coords
                .and_then(Json::as_arr)
                .into_iter()
                .flatten()
                .filter_map(|poly| poly.as_arr().and_then(|a| a.first()).and_then(ring_of))
                .max_by(|a, b| ring_area(a).total_cmp(&ring_area(b))),
            _ => None,
        };
        let Some(ring) = ring else { continue };
        let props = f.get("properties");
        let field = |k: Option<&str>| k.and_then(|k| props.and_then(|q| q.get(k)));
        let storeys = field(p.storeys).and_then(|v| v.as_str().map(str::to_string).or_else(|| v.as_f64().map(|n| n.to_string()))).and_then(|s| parse_storeys(&s));
        let year_built = field(p.year)
            .and_then(|v| v.as_f64().or_else(|| v.as_str().and_then(|s| s.trim().get(..4)).and_then(|s| s.parse().ok())))
            .filter(|y| (1600.0..=2100.0).contains(y))
            .map(|y| y as u16);
        let residential = match p.use_field {
            Some(k) => {
                let code = field(Some(k)).and_then(|v| v.as_str().map(str::to_string).or_else(|| v.as_f64().map(|n| format!("{n}")))).unwrap_or_default();
                (p.residential)(&code)
            }
            None => true,
        };
        let parcel = Parcel { ring, storeys, year_built, residential, surveyed: true, source: p.title.into() };
        if let Some(same) = out.iter_mut().find(|q| q.ring == parcel.ring) {
            same.storeys = match (same.storeys, parcel.storeys) {
                (Some(a), Some(b)) => Some(a.max(b)),
                (a, b) => a.or(b),
            };
            same.year_built = match (same.year_built, parcel.year_built) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            };
            same.residential |= parcel.residential;
            continue;
        }
        out.push(parcel);
    }
    out.sort_by(|a, b| a.ring[0].0.total_cmp(&b.ring[0].0).then(a.ring[0].1.total_cmp(&b.ring[0].1)));
    Ok(out)
}

fn ring_area(r: &[LatLon]) -> f64 {
    (0..r.len()).map(|i| r[i].1 * r[(i + 1) % r.len()].0 - r[(i + 1) % r.len()].1 * r[i].0).sum::<f64>().abs() / 2.0
}
