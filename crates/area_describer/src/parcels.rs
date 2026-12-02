
use crate::json::Json;
use crate::layers::{self, Bbox, Endpoint};
use crate::osm::LatLon;
use std::path::Path;

pub struct Provider {
    pub id: &'static str,
    pub title: &'static str,
    pub covers: (f64, f64, f64, f64),
    pub endpoint: Endpoint,
    pub storeys: Option<&'static str>,
    pub year: Option<&'static str>,
    pub use_field: Option<&'static str>,
    pub residential: fn(&str) -> bool,
}

pub const PROVIDERS: &[Provider] = &[
    Provider {
        id: "nyc_mappluto",
        title: "NYC Department of City Planning MapPLUTO tax lots",
        covers: (40.47, -74.27, 40.93, -73.68),
        endpoint: Endpoint::ArcGis { url: "https://services5.arcgis.com/GfwWNkhOj9bNBqoJ/ArcGIS/rest/services/MAPPLUTO/FeatureServer/0", filter: "1=1", fields: "BBL,NumFloors,YearBuilt,LandUse,Version" },
        storeys: Some("NumFloors"),
        year: Some("YearBuilt"),
        use_field: Some("LandUse"),
        residential: |c| matches!(c.trim(), "01" | "02" | "03" | "04" | "1" | "2" | "3" | "4"),
    },
    Provider {
        id: "ga_fulton",
        title: "Fulton County tax parcels (Georgia; Atlanta and its north and south suburbs)",
        covers: (33.50, -84.86, 34.19, -84.09),
        endpoint: Endpoint::ArcGis { url: "https://gismaps.fultoncountyga.gov/arcgispub/rest/services/OpenData/Tax_Parcels/MapServer/0", filter: "1=1", fields: "LUCode,LivUnits" },
        storeys: None,
        year: None,
        use_field: Some("LUCode"),
        residential: |c| c.starts_with('1') && c != "100",
    },
    Provider {
        id: "ma",
        title: "MassGIS Property Tax Parcels (Massachusetts assessors)",
        covers: (41.18, -73.51, 42.89, -69.85),
        endpoint: Endpoint::ArcGis { url: "https://services1.arcgis.com/hGdibHYSPO59RG1h/arcgis/rest/services/Massachusetts_Property_Tax_Parcels/FeatureServer/0", filter: "1=1", fields: "STORIES,YEAR_BUILT,USE_CODE,STYLE,UNITS" },
        storeys: Some("STORIES"),
        year: Some("YEAR_BUILT"),
        use_field: Some("USE_CODE"),
        residential: |c| c.starts_with('1') || c.starts_with("01"),
    },
    Provider {
        id: "wi",
        title: "Wisconsin Statewide Parcel Map (V12)",
        covers: (42.49, -92.89, 47.31, -86.25),
        endpoint: Endpoint::ArcGis { url: "https://services3.arcgis.com/n6uYoouQZW75n5WI/arcgis/rest/services/Wisconsin_Statewide_Parcels_DB/FeatureServer/0", filter: "1=1", fields: "PROPCLASS,AUXCLASS" },
        storeys: None,
        year: None,
        use_field: Some("PROPCLASS"),
        residential: |c| c.split(',').any(|p| p.trim() == "1"),
    },
    Provider {
        id: "ut_slco",
        title: "UGRC Land Information Records, Salt Lake County (Utah)",
        covers: (40.41, -112.23, 40.92, -111.55),
        endpoint: Endpoint::ArcGis { url: "https://services1.arcgis.com/99lidPhWCzftIe9K/arcgis/rest/services/Parcels_SaltLake_LIR/FeatureServer/0", filter: "1=1", fields: "PROP_CLASS,FLOORS_CNT,BUILT_YR" },
        storeys: Some("FLOORS_CNT"),
        year: Some("BUILT_YR"),
        use_field: Some("PROP_CLASS"),
        residential: |c| c.starts_with("Residential") || c.contains("Apartment") || c.contains("Condo"),
    },
    Provider {
        id: "mn_ramsey",
        title: "Ramsey County attributed parcels (Minnesota)",
        covers: (44.89, -93.23, 45.12, -92.98),
        endpoint: Endpoint::ArcGis { url: "https://gis.ramseycountymn.gov/server/rest/services/Cadastral/CAD_AttributedParcelPoly_ViewOnly/FeatureServer/0", filter: "1=1", fields: "LandUseCode,Stories,YearBuilt" },
        storeys: Some("Stories"),
        year: Some("YearBuilt"),
        use_field: Some("LandUseCode"),
        residential: |c| c.starts_with('4') || c.starts_with('5'),
    },
    Provider {
        id: "tx_travis",
        title: "Travis Central Appraisal District parcels, via Travis County tax maps (Texas)",
        covers: (30.02, -98.18, 30.63, -97.37),
        endpoint: Endpoint::ArcGis { url: "https://taxmaps.traviscountytx.gov/arcgis/rest/services/Parcels/FeatureServer/0", filter: "1=1", fields: "land_state_cd,F1year_imprv" },
        storeys: None,
        year: Some("F1year_imprv"),
        use_field: Some("land_state_cd"),
        residential: |c| c.starts_with('A') || c.starts_with('B') || c.starts_with('E'),
    },
    Provider {
        id: "co_denver",
        title: "City and County of Denver parcels (Colorado)",
        covers: (39.61, -105.22, 39.92, -104.60),
        endpoint: Endpoint::ArcGis { url: "https://services1.arcgis.com/zdB7qR0BtYrg0Xpl/arcgis/rest/services/ODC_PROP_PARCELS_A/FeatureServer/245", filter: "1=1", fields: "D_CLASS_CN,RES_ORIG_YEAR_BUILT" },
        storeys: None,
        year: Some("RES_ORIG_YEAR_BUILT"),
        use_field: Some("D_CLASS_CN"),
        residential: |c| {
            let c = c.to_ascii_uppercase();
            ["SFR", "RESID", "CONDO", "MULTI", "DUPLEX", "TRIPLEX", "ROW", "APART"].iter().any(|k| c.contains(k))
        },
    },
    Provider {
        id: "tx_collin",
        title: "Collin Central Appraisal District parcels (Texas)",
        covers: (32.98, -96.85, 33.41, -96.29),
        endpoint: Endpoint::ArcGis { url: "https://services2.arcgis.com/uXyoacYrZTPTKD3R/arcgis/rest/services/CCAD_Parcel_Feature_Set/FeatureServer/4", filter: "1=1", fields: "imprvClassCd,imprvYearBuilt" },
        storeys: None,
        year: Some("imprvYearBuilt"),
        use_field: Some("imprvClassCd"),
        residential: |c| c.starts_with('R'),
    },
    Provider {
        id: "ca_scc",
        title: "Santa Clara County parcels (California)",
        covers: (36.89, -122.21, 37.49, -121.21),
        endpoint: Endpoint::ArcGis { url: "https://services2.arcgis.com/tcv2cMrq63AgvbHF/arcgis/rest/services/Parcels_Public_View/FeatureServer/0", filter: "1=1", fields: "Year_Built" },
        storeys: None,
        year: Some("Year_Built"),
        use_field: None,
        residential: |_| true,
    },
    Provider {
        id: "ca_alameda",
        title: "Alameda County parcels (California)",
        covers: (37.45, -122.37, 37.91, -121.47),
        endpoint: Endpoint::ArcGis { url: "https://services5.arcgis.com/ROBnTHSNjoZ2Wm1P/arcgis/rest/services/Parcels/FeatureServer/0", filter: "1=1", fields: "UseCode" },
        storeys: None,
        year: None,
        use_field: Some("UseCode"),
        residential: |c| ["1", "2", "3", "7"].iter().any(|k| c.starts_with(k)),
    },
    Provider {
        id: "mn",
        title: "Minnesota open parcels (MnGeo, opted-in counties)",
        covers: (43.49, -97.24, 49.39, -89.49),
        endpoint: Endpoint::ArcGis { url: "https://enterprise.gisdata.mn.gov/aghost/rest/services/us_mn_state_mngeo/plan_parcels_open/FeatureServer/0", filter: "1=1", fields: "useclass1,year_built" },
        storeys: None,
        year: Some("year_built"),
        use_field: Some("useclass1"),
        residential: |c| {
            let c = c.to_ascii_uppercase();
            c.contains("RES") || c.contains("APART") || c.contains("HOMESTEAD")
        },
    },
    Provider {
        id: "co",
        title: "Colorado public parcels (OIT, statewide)",
        covers: (36.99, -109.06, 41.00, -102.05),
        endpoint: Endpoint::ArcGis { url: "https://gis.colorado.gov/public/rest/services/Address_and_Parcel/Colorado_Public_Parcels/FeatureServer/0", filter: "1=1", fields: "landUseDsc" },
        storeys: None,
        year: None,
        use_field: Some("landUseDsc"),
        residential: |c| {
            let c = c.to_ascii_uppercase();
            ["SFR", "RESID", "CONDO", "MULTI", "DUPLEX", "APART", "SINGLE FAM", "TOWNH"].iter().any(|k| c.contains(k))
        },
    },
    Provider {
        id: "ca_sf",
        title: "San Francisco Parcels, active and retired (ODC PDDL)",
        covers: (37.70, -122.52, 37.84, -122.35),
        endpoint: Endpoint::Soda { url: "https://data.sfgov.org/resource/acdm-wktn", geometry: "shape", filter: "active='true'" },
        storeys: None,
        year: None,
        use_field: Some("zoning_code"),
        residential: |c| c.starts_with("RH") || c.starts_with("RM"),
    },
    Provider {
        id: "il_cook",
        title: "Cook County parcels 2020 (public domain)",
        covers: (41.46, -88.27, 42.16, -87.52),
        endpoint: Endpoint::Soda { url: "https://datacatalog.cookcountyil.gov/resource/2yvh-uwrw", geometry: "the_geom", filter: "" },
        storeys: None,
        year: None,
        use_field: None,
        residential: |_| true,
    },
    Provider {
        id: "wa",
        title: "Washington State Current Parcels (Washington Geoportal, informational use, no warranty)",
        covers: (45.54, -124.8, 49.01, -116.91),
        endpoint: Endpoint::ArcGis { url: "https://services.arcgis.com/jsIt88o09Q0r1j8h/arcgis/rest/services/Current_Parcels/FeatureServer/0", filter: "1=1", fields: "LANDUSE_CD" },
        storeys: None,
        year: None,
        use_field: Some("LANDUSE_CD"),
        residential: |c| c.starts_with('1'),
    },
    Provider {
        id: "ca",
        title: "California statewide parcels (CAL FIRE)",
        covers: (32.38, -125.00, 42.15, -113.35),
        endpoint: Endpoint::ArcGis { url: "https://bz1uwWPKUInZBK94.svcs5.arcgis.com/bz1uwWPKUInZBK94/arcgis/rest/services/CA_Statewide_Parcels_Public_view/FeatureServer/0", filter: "1=1", fields: "OBJECTID" },
        storeys: None,
        year: None,
        use_field: None,
        residential: |_| true,
    },
    Provider {
        id: "va",
        title: "Virginia parcels (VGIN)",
        covers: (36.54, -83.68, 39.47, -75.24),
        endpoint: Endpoint::ArcGis { url: "https://vginmaps.vdem.virginia.gov/arcgis/rest/services/VA_Base_Layers/VA_Parcels/FeatureServer/0", filter: "1=1", fields: "PTM_ID" },
        storeys: None,
        year: None,
        use_field: None,
        residential: |_| true,
    },
    Provider {
        id: "nc",
        title: "North Carolina parcels (NC OneMap)",
        covers: (33.84, -84.33, 36.59, -75.45),
        endpoint: Endpoint::ArcGis { url: "https://services.nconemap.gov/secure/rest/services/NC1Map_Parcels/MapServer/1", filter: "1=1", fields: "parusecode,parusedesc,structyear" },
        storeys: None,
        year: Some("structyear"),
        use_field: Some("parusedesc"),
        residential: |c| c.starts_with('R'),
    },
    Provider {
        id: "nj",
        title: "New Jersey parcels and MOD-IV (NJOGIS)",
        covers: (38.92, -75.57, 41.36, -73.89),
        endpoint: Endpoint::ArcGis { url: "https://services2.arcgis.com/XVOqAjTOJ5P6ngMu/arcgis/rest/services/Parcels_Composite_NJ_WM/FeatureServer/0", filter: "1=1", fields: "PROP_CLASS,BLDG_DESC,YR_CONSTR" },
        storeys: None,
        year: Some("YR_CONSTR"),
        use_field: Some("PROP_CLASS"),
        residential: |c| matches!(c.trim(), "2" | "4C"),
    },
    Provider {
        id: "fl",
        title: "Florida statewide cadastral (FDOR)",
        covers: (24.4, -87.64, 31.01, -79.97),
        endpoint: Endpoint::ArcGis { url: "https://services9.arcgis.com/Gh9awoU677aKree0/arcgis/rest/services/Florida_Statewide_Cadastral/FeatureServer/0", filter: "1=1", fields: "DOR_UC,ACT_YR_BLT" },
        storeys: None,
        year: Some("ACT_YR_BLT"),
        use_field: Some("DOR_UC"),
        residential: |c| c.trim().parse::<u16>().is_ok_and(|n| n < 10),
    },
    Provider {
        id: "md",
        title: "Maryland parcel boundaries (MD iMAP)",
        covers: (37.88, -79.49, 39.73, -75.04),
        endpoint: Endpoint::ArcGis { url: "https://mdgeodata.md.gov/imap/rest/services/PlanningCadastre/MD_ParcelBoundaries/MapServer/0", filter: "1=1", fields: "LU,YEARBLT,BLDG_STORY" },
        storeys: Some("BLDG_STORY"),
        year: Some("YEARBLT"),
        use_field: Some("LU"),
        residential: |c| matches!(c.trim(), "R" | "M" | "TH" | "U" | "CR"),
    },
    Provider {
        id: "or_metro",
        title: "Portland Metro taxlots (RLIS)",
        covers: (45.1, -123.2, 45.75, -122.2),
        endpoint: Endpoint::ArcGis { url: "https://services2.arcgis.com/McQ0OlIABe29rJJy/arcgis/rest/services/Taxlots_(Public)/FeatureServer/3", filter: "1=1", fields: "LANDUSE,YEARBUILT" },
        storeys: None,
        year: Some("YEARBUILT"),
        use_field: Some("LANDUSE"),
        residential: |c| c.ends_with("FR"),
    },
    Provider {
        id: "az_maricopa",
        title: "Maricopa County parcels (Arizona)",
        covers: (32.5, -113.34, 34.05, -111.03),
        endpoint: Endpoint::ArcGis { url: "https://gis.mcassessor.maricopa.gov/arcgis/rest/services/Parcels/MapServer/0", filter: "1=1", fields: "PUC,FLOOR,CONST_YEAR" },
        storeys: Some("FLOOR"),
        year: Some("CONST_YEAR"),
        use_field: Some("PUC"),
        residential: |c| ["01", "02", "03", "07"].iter().any(|k| c.starts_with(k)),
    },
    Provider {
        id: "az_pima",
        title: "Pima County parcels (Arizona)",
        covers: (31.42, -113.34, 32.52, -110.44),
        endpoint: Endpoint::ArcGis { url: "https://gisdata.pima.gov/arcgis1/rest/services/GISOpenData/LandRecords/MapServer/12", filter: "1=1", fields: "PARCEL_USE" },
        storeys: None,
        year: None,
        use_field: Some("PARCEL_USE"),
        residential: |c| ["01", "02", "03", "07", "08"].iter().any(|k| c.starts_with(k)),
    },
    Provider {
        id: "oh_franklin",
        title: "Franklin County parcels (Ohio)",
        covers: (39.79, -83.27, 40.16, -82.75),
        endpoint: Endpoint::ArcGis { url: "https://gis.franklincountyohio.gov/hosting/rest/services/ParcelFeatures/Parcel_Features/MapServer/0", filter: "1=1", fields: "PCLASS,RESYRBLT" },
        storeys: None,
        year: Some("RESYRBLT"),
        use_field: Some("PCLASS"),
        residential: |c| c.trim() == "R",
    },
    Provider {
        id: "pa_phila",
        title: "Philadelphia parcels (PWD)",
        covers: (39.86, -75.29, 40.14, -74.95),
        endpoint: Endpoint::ArcGis { url: "https://services.arcgis.com/fLeGjb7u4uXqeF9q/arcgis/rest/services/PWD_PARCELS/FeatureServer/0", filter: "1=1", fields: "bldg_code,bldg_desc" },
        storeys: None,
        year: None,
        use_field: Some("bldg_desc"),
        residential: |c| ["ROW", "APT", "DET", "S/D", "SEMI", "RES"].iter().any(|k| c.starts_with(k)),
    },
    Provider {
        id: "pa_allegheny",
        title: "Allegheny County parcels (Pennsylvania)",
        covers: (40.19, -80.37, 40.68, -79.68),
        endpoint: Endpoint::ArcGis { url: "https://gisdata.alleghenycounty.us/arcgis/rest/services/OPENDATA/Parcels/MapServer/0", filter: "1=1", fields: "PIN" },
        storeys: None,
        year: None,
        use_field: None,
        residential: |_| true,
    },
    Provider {
        id: "ut",
        title: "Utah parcels, Land Information Records (UGRC)",
        covers: (36.99, -114.06, 42.01, -109.04),
        endpoint: Endpoint::ArcGis { url: "https://services1.arcgis.com/99lidPhWCzftIe9K/arcgis/rest/services/Parcels_Utah_LIR/FeatureServer/0", filter: "1=1", fields: "PROP_CLASS,FLOORS_CNT,BUILT_YR" },
        storeys: Some("FLOORS_CNT"),
        year: Some("BUILT_YR"),
        use_field: Some("PROP_CLASS"),
        residential: |c| c.starts_with("Residential") || c.contains("Apartment") || c.contains("Condo"),
    },
    Provider {
        id: "ct",
        title: "Connecticut CAMA and parcels 2025",
        covers: (40.95, -73.74, 42.06, -71.78),
        endpoint: Endpoint::ArcGis { url: "https://services3.arcgis.com/3FL1kr7L4LvwA2Kb/arcgis/rest/services/Connecticut_CAMA_and_Parcel_Layer_2025/FeatureServer/0", filter: "1=1", fields: "State_Use_Description" },
        storeys: None,
        year: None,
        use_field: Some("State_Use_Description"),
        residential: |c| ["Residential", "Condo", "Apart", "Single", "Two Fam", "Three Fam", "Multi"].iter().any(|k| c.contains(k)),
    },
    Provider {
        id: "in",
        title: "Indiana parcels (DLGF)",
        covers: (37.77, -88.1, 41.77, -84.78),
        endpoint: Endpoint::ArcGis { url: "https://gisdata.in.gov/server/rest/services/Hosted/Parcel_Boundaries_of_Indiana_Current/FeatureServer/0", filter: "1=1", fields: "dlgf_prop_class_code" },
        storeys: None,
        year: None,
        use_field: Some("dlgf_prop_class_code"),
        residential: |c| c.starts_with('5') || c.starts_with("40"),
    },
    Provider {
        id: "nv_clark",
        title: "Clark County parcels (Nevada)",
        covers: (35.0, -115.9, 36.85, -114.04),
        endpoint: Endpoint::ArcGis { url: "https://maps.clarkcountynv.gov/arcgis/rest/services/GISMO/AssessorMap/MapServer/1", filter: "1=1", fields: "PARCELTYPE" },
        storeys: None,
        year: None,
        use_field: None,
        residential: |_| true,
    },
    Provider {
        id: "au_nsw",
        title: "NSW Land Parcel and Property Theme (NSW Spatial Services, CC BY 4.0)",
        covers: (-37.6, 140.9, -28.1, 153.7),
        endpoint: Endpoint::ArcGis { url: "https://portal.spatial.nsw.gov.au/server/rest/services/NSW_Land_Parcel_Property_Theme/FeatureServer/8", filter: "1=1", fields: "classsubtype" },
        storeys: None,
        year: None,
        use_field: Some("classsubtype"),
        residential: |c| c == "1",
    },
    Provider {
        id: "au_qld",
        title: "Queensland Land Parcel Property Framework, base parcels (State of Queensland, CC BY 4.0)",
        covers: (-29.2, 137.9, -9.0, 153.6),
        endpoint: Endpoint::ArcGis { url: "https://spatial-gis.information.qld.gov.au/arcgis/rest/services/PlanningCadastre/LandParcelPropertyFramework/MapServer/8", filter: "1=1", fields: "parcel_typ" },
        storeys: None,
        year: None,
        use_field: Some("parcel_typ"),
        residential: |c| c == "Lot Type Parcel",
    },
    Provider {
        id: "ca_mississauga",
        title: "City of Mississauga parcels (Open Government Licence - Mississauga)",
        covers: (43.47, -79.81, 43.74, -79.52),
        endpoint: Endpoint::ArcGis { url: "https://services6.arcgis.com/hM5ymMLbxIyWTjn2/arcgis/rest/services/Parcel/FeatureServer/0", filter: "1=1", fields: "CITY_PIN" },
        storeys: None,
        year: None,
        use_field: None,
        residential: |_| true,
    },
    Provider {
        id: "ca_toronto",
        title: "City of Toronto property boundaries (Open Government Licence - Toronto)",
        covers: (43.58, -79.64, 43.86, -79.11),
        endpoint: Endpoint::ArcGis { url: "https://gis.toronto.ca/arcgis/rest/services/cot_geospatial27/MapServer/36", filter: "1=1", fields: "FEATURE_TYPE" },
        storeys: None,
        year: None,
        use_field: None,
        residential: |_| true,
    },
    Provider {
        id: "ca_london",
        title: "City of London (Ontario) parcels (open data)",
        covers: (42.82, -81.42, 43.08, -81.08),
        endpoint: Endpoint::ArcGis { url: "https://maps.london.ca/server/rest/services/OpenData/OpenData_BaseMaps/MapServer/53", filter: "1=1", fields: "GIS_ID" },
        storeys: None,
        year: None,
        use_field: None,
        residential: |_| true,
    },
    Provider {
        id: "ch_av",
        title: "Amtliche Vermessung (official cadastral survey), cantons via geodienste.ch",
        covers: (45.8, 5.9, 47.85, 10.5),
        endpoint: Endpoint::Wfs { url: "https://wfs.geodienste.ch/av_0/deu", types: "RESF", format: "application/json;%20subtype=geojson" },
        storeys: None,
        year: None,
        use_field: None,
        residential: |_| true,
    },
    Provider {
        id: "nl_brk",
        title: "Kadastrale kaart, Kadaster via PDOK (CC0)",
        covers: (50.75, 3.2, 53.7, 7.25),
        endpoint: Endpoint::Wfs { url: "https://service.pdok.nl/kadaster/kadastralekaart/wfs/v5_0", types: "kadastralekaart:Perceel", format: "application/json" },
        storeys: None,
        year: None,
        use_field: None,
        residential: |_| true,
    },
    Provider {
        id: "fr_cadastre",
        title: "Parcellaire Express, IGN (Licence Ouverte 2.0)",
        covers: (41.3, -5.2, 51.1, 9.6),
        endpoint: Endpoint::Wfs { url: "https://data.geopf.fr/wfs/ows", types: "CADASTRALPARCELS.PARCELLAIRE_EXPRESS:parcelle", format: "application/json" },
        storeys: None,
        year: None,
        use_field: None,
        residential: |_| true,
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

pub fn fetch_cached(p: &Provider, bbox: Bbox, cache_dir: &Path) -> Result<Json, String> {
    layers::fetch(&format!("parcels_{}", p.id), &p.endpoint, bbox, cache_dir)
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

pub fn parse(p: &Provider, j: &Json) -> Vec<Parcel> {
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
    out
}

fn ring_area(r: &[LatLon]) -> f64 {
    (0..r.len()).map(|i| r[i].1 * r[(i + 1) % r.len()].0 - r[(i + 1) % r.len()].1 * r[i].0).sum::<f64>().abs() / 2.0
}
