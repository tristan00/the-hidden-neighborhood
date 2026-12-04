use crate::build::Projection;
use crate::found::{clip_path, clip_ring, BuildingFact, Found, StreetFact};
use crate::{net, observations};
use area::{Barrier, BarrierKind, BarrierMaterial, Feature, FeatureKind, Fixture, FixtureKind, GarageRecord, Ground, GroundKind, Kerb, StreetSurface, Tree, Vec2, Watercourse, WatercourseKind};
use serde::Deserialize;
use serde_json::{json, Value};
use std::borrow::Cow;

pub type Bbox = (f64, f64, f64, f64);

fn default_filter() -> String {
    "1=1".into()
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum EndpointDef {
    ArcGis { url: String, #[serde(default = "default_filter")] filter: String, fields: String },
    Soda { url: String, geometry: String, #[serde(default)] filter: String },
    Ogc { url: String },
    Wfs { url: String, types: String, format: String },
    GeoJson { template: String },
}

#[derive(Clone)]
pub enum Endpoint {
    ArcGis { url: Cow<'static, str>, filter: Cow<'static, str>, fields: Cow<'static, str> },
    Soda { url: Cow<'static, str>, geometry: Cow<'static, str>, filter: Cow<'static, str> },
    Ogc { url: Cow<'static, str> },
    Wfs { url: Cow<'static, str>, types: Cow<'static, str>, format: Cow<'static, str> },
    GeoJson { template: Cow<'static, str> },
    Joined { parcels: &'static Endpoint, key: &'static str, table: &'static str, column: &'static str, extra: &'static str, select: &'static str },
}

impl<'de> Deserialize<'de> for Endpoint {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(match EndpointDef::deserialize(d)? {
            EndpointDef::ArcGis { url, filter, fields } => Self::ArcGis { url: url.into(), filter: filter.into(), fields: fields.into() },
            EndpointDef::Soda { url, geometry, filter } => Self::Soda { url: url.into(), geometry: geometry.into(), filter: filter.into() },
            EndpointDef::Ogc { url } => Self::Ogc { url: url.into() },
            EndpointDef::Wfs { url, types, format } => Self::Wfs { url: url.into(), types: types.into(), format: format.into() },
            EndpointDef::GeoJson { template } => Self::GeoJson { template: template.into() },
        })
    }
}

impl Endpoint {
    pub const fn arcgis(url: &'static str, filter: &'static str, fields: &'static str) -> Self {
        Self::ArcGis { url: Cow::Borrowed(url), filter: Cow::Borrowed(filter), fields: Cow::Borrowed(fields) }
    }

    pub const fn soda(url: &'static str, geometry: &'static str, filter: &'static str) -> Self {
        Self::Soda { url: Cow::Borrowed(url), geometry: Cow::Borrowed(geometry), filter: Cow::Borrowed(filter) }
    }

    pub const fn ogc(url: &'static str) -> Self {
        Self::Ogc { url: Cow::Borrowed(url) }
    }

    pub const fn wfs(url: &'static str, types: &'static str, format: &'static str) -> Self {
        Self::Wfs { url: Cow::Borrowed(url), types: Cow::Borrowed(types), format: Cow::Borrowed(format) }
    }

    pub const fn geojson(template: &'static str) -> Self {
        Self::GeoJson { template: Cow::Borrowed(template) }
    }

    fn url(&self, (s, w, n, e): Bbox, offset: usize) -> String {
        match self {
            Endpoint::ArcGis { url, filter, fields } => format!(
                "{url}/query?where={}&geometry={w:.6}%2C{s:.6}%2C{e:.6}%2C{n:.6}&geometryType=esriGeometryEnvelope&inSR=4326&outSR=4326&spatialRel=esriSpatialRelIntersects&outFields={}&geometryPrecision=7&resultOffset={offset}&f=geojson",
                net::enc(filter),
                net::enc(fields)
            ),
            Endpoint::Soda { url, geometry, filter } => {
                let place = if geometry.is_empty() {
                    format!("latitude between {s} and {n} AND longitude between {w} and {e}")
                } else {
                    format!("intersects({geometry},'POLYGON(({w} {s},{e} {s},{e} {n},{w} {n},{w} {s}))')")
                };
                let place = if filter.is_empty() { place } else { format!("{place} AND {filter}") };
                format!("{url}.geojson?$limit=5000&$offset={offset}&$order=:id&$where={}", net::enc(&place))
            }
            Endpoint::Ogc { url } => format!("{url}/items?bbox={w:.6},{s:.6},{e:.6},{n:.6}&limit=1000&f=json"),
            Endpoint::Wfs { url, types, format } => format!(
                "{url}?SERVICE=WFS&VERSION=2.0.0&REQUEST=GetFeature&TYPENAMES={types}&OUTPUTFORMAT={format}&SRSNAME=EPSG:4326&BBOX={s:.6},{w:.6},{n:.6},{e:.6},urn:ogc:def:crs:EPSG::4326&COUNT=1000&STARTINDEX={offset}"
            ),
            Endpoint::Joined { parcels, .. } => parcels.url((s, w, n, e), offset),
            Endpoint::GeoJson { template } => ["{s}", "{w}", "{n}", "{e}"].iter().zip([s, w, n, e]).fold(template.to_string(), |t, (k, v)| t.replace(k, &format!("{v:.6}"))),
        }
    }
}

fn next_link(j: &Value) -> Option<String> {
    let link = j.get("links")?.as_array()?.iter().find(|l| l.get("rel").and_then(Value::as_str) == Some("next"))?;
    link.get("href")?.as_str().map(str::to_string)
}

const JOIN_KEYS: usize = 60;

fn join(http: &net::HttpClient, name: &str, parcels: &Endpoint, key: &str, (table, column, extra, select): (&str, &str, &str, &str), bbox: Bbox) -> Result<Value, String> {
    let mut j = fetch(http, &format!("{name}_parcels"), parcels, bbox)?;
    let Some(features) = j.get_mut("features").and_then(Value::as_array_mut) else { return Err(format!("{name}: no features")) };
    let of = |f: &Value| f.get("properties").and_then(|p| p.get(key)).and_then(Value::as_str).map(str::to_string);
    let keys: Vec<String> = features.iter().filter_map(of).collect();
    let mut rows: std::collections::BTreeMap<String, serde_json::Map<String, Value>> = Default::default();
    for batch in keys.chunks(JOIN_KEYS) {
        let list = batch.iter().map(|k| format!("'{}'", k.replace('\'', ""))).collect::<Vec<_>>().join(",");
        let test = net::enc(&format!("{column} in ({list}){extra}"));
        let arcgis = table.ends_with("/query");
        let url = if arcgis { format!("{table}?where={test}&outFields={column},{select}&returnGeometry=false&f=json") } else { format!("{table}?$limit=5000&$select={column},{select}&$where={test}") };
        let body = http.get_retry(&url, 90, 2)?;
        let answer: Value = serde_json::from_slice(&body).map_err(|e| e.to_string())?;
        let found = if arcgis { answer.get("features").and_then(Value::as_array) } else { answer.as_array() };
        for row in found.ok_or_else(|| format!("{name}: no rows"))? {
            let row = row.get("attributes").unwrap_or(row);
            if let (Some(k), Some(obj)) = (row.get(column).and_then(Value::as_str), row.as_object()) {
                rows.insert(k.to_string(), obj.clone());
            }
        }
    }
    for f in features.iter_mut() {
        let Some(row) = of(f).and_then(|k| rows.get(&k).cloned()) else { continue };
        if let Some(props) = f.get_mut("properties").and_then(Value::as_object_mut) {
            props.extend(row);
        }
    }
    Ok(j)
}

fn arcgis_attr_query(http: &net::HttpClient, url: &str) -> Result<Vec<Value>, String> {
    let bytes = http.get_retry(url, 60, 2)?;
    parse_arcgis_attributes(&String::from_utf8_lossy(&bytes))
}

pub fn arcgis_attributes(http: &net::HttpClient, url: &str, (s, w, n, e): Bbox, where_clause: &str, fields: &str, limit: usize) -> Result<Vec<Value>, String> {
    arcgis_attr_query(http, &format!(
        "{url}?f=json&where={}&geometry={w:.7},{s:.7},{e:.7},{n:.7}&geometryType=esriGeometryEnvelope&inSR=4326&spatialRel=esriSpatialRelIntersects&outFields={fields}&returnGeometry=false&resultRecordCount={limit}",
        net::enc(where_clause)
    ))
}

pub fn arcgis_point_attributes(http: &net::HttpClient, url: &str, lat: f64, lon: f64, fields: &str) -> Result<Vec<Value>, String> {
    arcgis_attr_query(http, &format!(
        "{url}?f=json&geometry={lon:.6},{lat:.6}&geometryType=esriGeometryPoint&inSR=4326&spatialRel=esriSpatialRelIntersects&outFields={fields}&returnGeometry=false"
    ))
}

pub fn arcgis_where_attributes(http: &net::HttpClient, url: &str, where_clause: &str, fields: &str) -> Result<Vec<Value>, String> {
    arcgis_attr_query(http, &format!(
        "{url}?f=json&where={}&outFields={}&returnGeometry=false",
        net::enc(where_clause),
        net::enc(fields)
    ))
}

pub fn parse_arcgis_attributes(text: &str) -> Result<Vec<Value>, String> {
    let j: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    if let Some(e) = j.get("error") {
        return Err(e.get("message").and_then(Value::as_str).unwrap_or("ArcGIS query error").into());
    }
    if j.get("exceededTransferLimit") == Some(&Value::Bool(true)) {
        return Err("ArcGIS attribute query truncated".into());
    }
    let features = j.get("features").and_then(Value::as_array).ok_or("ArcGIS query missing features")?;
    Ok(features.iter().filter_map(|f| f.get("attributes").cloned()).collect())
}

pub(crate) fn geojson_outer_xy(g: &Value) -> Option<Vec<(f64, f64)>> {
    let ring_of = |v: &Value| -> Option<Vec<(f64, f64)>> {
        let mut r: Vec<(f64, f64)> = v.as_array()?.iter().filter_map(|c| {
            let c = c.as_array()?;
            Some((c.first()?.as_f64()?, c.get(1)?.as_f64()?))
        }).collect();
        if r.len() > 1 && r.first() == r.last() {
            r.pop();
        }
        (r.len() >= 3).then_some(r)
    };
    let coords = g.get("coordinates")?.as_array()?;
    match g.get("type").and_then(Value::as_str)? {
        "Polygon" => coords.first().and_then(ring_of),
        "MultiPolygon" => coords
            .iter()
            .filter_map(|poly| poly.as_array()?.first().and_then(ring_of))
            .max_by(|a, b| crate::build::signed_area_pts(a).abs().total_cmp(&crate::build::signed_area_pts(b).abs())),
        _ => None,
    }
}

pub fn geojson_outer_ring(g: &Value) -> Option<Vec<crate::osm::LatLon>> {
    geojson_outer_xy(g).map(|r| r.into_iter().map(|(lon, lat)| (lat, lon)).collect())
}

pub fn wms_get_map_url(url: &str, layer: &str, style: &str, (s, w, n, e): Bbox, width: usize, height: usize, format: &str) -> String {
    let sep = if url.contains('?') { "&" } else { "?" };
    format!("{url}{sep}SERVICE=WMS&VERSION=1.3.0&REQUEST=GetMap&LAYERS={layer}&STYLES={style}&CRS=EPSG:4326&BBOX={s:.7},{w:.7},{n:.7},{e:.7}&WIDTH={width}&HEIGHT={height}&FORMAT={format}")
}

pub fn wcs20_url(url: &str, coverage: &str, (x_axis, x0, x1): (&str, f64, f64), (y_axis, y0, y1): (&str, f64, f64), subset_crs: Option<&str>, output_crs: Option<&str>) -> String {
    let sep = if url.contains('?') { "&" } else { "?" };
    let mut u = format!("{url}{sep}SERVICE=WCS&VERSION=2.0.1&REQUEST=GetCoverage&COVERAGEID={coverage}&FORMAT=image/tiff&SUBSET={x_axis}({x0:.7},{x1:.7})&SUBSET={y_axis}({y0:.7},{y1:.7})");
    if let Some(s) = subset_crs {
        u.push_str(&format!("&SUBSETTINGCRS=http://www.opengis.net/def/crs/EPSG/0/{s}"));
    }
    if let Some(o) = output_crs {
        u.push_str(&format!("&OUTPUTCRS=http://www.opengis.net/def/crs/EPSG/0/{o}"));
    }
    u
}

pub fn fetch(http: &net::HttpClient, name: &str, endpoint: &Endpoint, bbox: Bbox) -> Result<Value, String> {
    if let Endpoint::Joined { parcels, key, table, column, extra, select } = endpoint {
        return join(http, name, parcels, key, (table, column, extra, select), bbox);
    }
    let mut all: Vec<Value> = Vec::new();
    let mut offset = 0;
    let mut url = endpoint.url(bbox, 0);
    for _ in 0..40 {
        let body = http.get_retry(&url, 90, 2)?;
        let text = String::from_utf8_lossy(&body);
        let mut j: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| e.to_string())?;
        let more = [Some(&j), j.get("properties")].into_iter().flatten().any(|o| o.get("exceededTransferLimit") == Some(&Value::Bool(true)));
        let next = next_link(&j);
        let Some(rows) = j.get_mut("features").and_then(Value::as_array_mut).map(std::mem::take) else {
            return Err(format!("{name}: {}", text.chars().take(200).collect::<String>()));
        };
        let count = rows.len();
        all.extend(rows);
        offset += count;
        url = match endpoint {
            Endpoint::ArcGis { .. } if more => endpoint.url(bbox, offset),
            Endpoint::Soda { .. } if count == 5000 => endpoint.url(bbox, offset),
            Endpoint::Wfs { .. } if count == 1000 => endpoint.url(bbox, offset),
            Endpoint::Ogc { .. } => match next.filter(|_| count > 0) {
                Some(u) => u,
                None => break,
            },
            _ => break,
        };
    }
    Ok(json!({"type": "FeatureCollection", "features": all}))
}

pub enum Shape {
    Point(Vec2),
    Line(Vec<Vec2>),
    Area(Vec<Vec2>, Vec<Vec<Vec2>>),
}

pub struct Item<'a> {
    props: &'a Value,
    pub shapes: Vec<Shape>,
}

impl Item<'_> {
    pub fn str(&self, k: &str) -> &str {
        self.props.get(k).and_then(Value::as_str).unwrap_or("")
    }

    pub fn num(&self, k: &str) -> Option<f64> {
        let v = self.props.get(k)?;
        v.as_f64().or_else(|| v.as_str()?.trim().parse().ok()).filter(|n| n.is_finite())
    }

    fn positive(&self, k: &str) -> Option<f32> {
        self.num(k).filter(|v| *v > 0.0).map(|v| v as f32)
    }

    fn year(&self, k: &str) -> Option<u16> {
        self.num(k).filter(|y| (1000.0..=2100.0).contains(y)).map(|y| y as u16)
    }

    fn missing(&self, k: &str) -> bool {
        self.props.get(k).is_none_or(Value::is_null)
    }

    pub fn points(&self) -> impl Iterator<Item = Vec2> + '_ {
        self.shapes.iter().filter_map(|s| match s {
            Shape::Point(p) => Some(*p),
            _ => None,
        })
    }

    pub fn lines(&self) -> impl Iterator<Item = &Vec<Vec2>> {
        self.shapes.iter().filter_map(|s| match s {
            Shape::Line(l) => Some(l),
            _ => None,
        })
    }

    pub fn areas(&self) -> impl Iterator<Item = (&Vec<Vec2>, &Vec<Vec<Vec2>>)> {
        self.shapes.iter().filter_map(|s| match s {
            Shape::Area(o, h) => Some((o, h)),
            _ => None,
        })
    }

    pub fn places(&self) -> Vec<Vec2> {
        self.points().chain(self.areas().map(|(o, _)| area::geom::centroid(o))).collect()
    }
}

pub(crate) fn shapes(g: &Value, proj: &Projection) -> Vec<Shape> {
    fn pairs(j: &[Value], proj: &Projection) -> Vec<(f64, f64)> {
        j.iter().filter_map(|c| {
            let c = c.as_array()?;
            Some(proj.project((c.get(1)?.as_f64()?, c.first()?.as_f64()?)))
        }).collect()
    }
    let coords = g.get("coordinates").unwrap_or(&Value::Null);
    let list = coords.as_array().map_or(&[][..], Vec::as_slice);
    let polygon = |rings: &Value| -> Option<Shape> {
        let mut iter = rings.as_array()?.iter();
        let outer = clip_ring(&pairs(iter.next()?.as_array().map_or(&[], Vec::as_slice), proj), proj.size)?;
        let holes = iter.filter_map(|r| clip_ring(&pairs(r.as_array().map_or(&[], Vec::as_slice), proj), proj.size)).collect();
        Some(Shape::Area(outer, holes))
    };
    match g.get("type").and_then(Value::as_str) {
        Some(kind @ ("Point" | "MultiPoint")) => {
            let each = if kind == "Point" { std::slice::from_ref(coords) } else { list };
            pairs(each, proj).into_iter().filter(|p| p.0 >= 0.0 && p.1 >= 0.0 && p.0 <= proj.size && p.1 <= proj.size).map(|p| Shape::Point(crate::build::v2(p))).collect()
        }
        Some("LineString") => clip_path(&pairs(list, proj), proj.size).into_iter().map(Shape::Line).collect(),
        Some("MultiLineString") => list.iter().flat_map(|l| clip_path(&pairs(l.as_array().map_or(&[], Vec::as_slice), proj), proj.size)).map(Shape::Line).collect(),
        Some("Polygon") => polygon(coords).into_iter().collect(),
        Some("MultiPolygon") => list.iter().filter_map(polygon).collect(),
        Some("GeometryCollection") => g.get("geometries").and_then(Value::as_array).map_or(&[][..], Vec::as_slice).iter().flat_map(|g| shapes(g, proj)).collect(),
        _ => Vec::new(),
    }
}

pub fn items<'a>(j: &'a Value, proj: &Projection) -> Vec<Item<'a>> {
    j.get("features").and_then(Value::as_array).map_or(&[][..], Vec::as_slice).iter().filter_map(|f| {
        let mut item = Item { props: f.get("properties")?, shapes: shapes(f.get("geometry")?, proj) };
        if let (true, Some(lat), Some(lon)) = (item.shapes.is_empty(), item.num("latitude"), item.num("longitude")) {
            let (x, y) = proj.project((lat, lon));
            if x >= 0.0 && y >= 0.0 && x <= proj.size && y <= proj.size {
                item.shapes.push(Shape::Point(crate::build::v2((x, y))));
            }
        }
        (!item.shapes.is_empty()).then_some(item)
    }).collect()
}

pub struct Layer {
    pub id: &'static str,
    pub title: &'static str,
    pub covers: fn(f64, f64) -> bool,
    pub endpoint: Endpoint,
    pub read: fn(&Item, &mut Found),
    pub complete: &'static [FixtureKind],
}

const fn layer(id: &'static str, title: &'static str, covers: fn(f64, f64) -> bool, endpoint: Endpoint, read: fn(&Item, &mut Found)) -> Layer {
    Layer { id, title, covers, endpoint, read, complete: &[] }
}

const fn full(mut l: Layer, complete: &'static [FixtureKind]) -> Layer {
    l.complete = complete;
    l
}

pub(crate) fn within(lat: f64, lon: f64, (s, w, n, e): Bbox) -> bool {
    (s..=n).contains(&lat) && (w..=e).contains(&lon)
}

fn nyc(lat: f64, lon: f64) -> bool { within(lat, lon, (40.49, -74.26, 40.92, -73.70)) }
fn san_francisco(lat: f64, lon: f64) -> bool { within(lat, lon, (37.70, -122.52, 37.84, -122.35)) }
fn chicago(lat: f64, lon: f64) -> bool { within(lat, lon, (41.64, -87.95, 42.03, -87.52)) }
fn fresno(lat: f64, lon: f64) -> bool { within(lat, lon, (36.65, -119.95, 36.92, -119.64)) }
fn bordeaux(lat: f64, lon: f64) -> bool { within(lat, lon, (44.70, -0.80, 45.00, -0.40)) }
fn new_jersey(lat: f64, lon: f64) -> bool { within(lat, lon, (38.92, -75.57, 41.36, -73.89)) }
fn philadelphia(lat: f64, lon: f64) -> bool { within(lat, lon, (39.86, -75.29, 40.14, -74.95)) }
fn cook(lat: f64, lon: f64) -> bool { within(lat, lon, (41.46, -88.27, 42.16, -87.52)) }
fn fairfax(lat: f64, lon: f64) -> bool { within(lat, lon, (38.60, -77.54, 39.06, -77.04)) }
fn rotterdam(lat: f64, lon: f64) -> bool { within(lat, lon, (51.85, 4.35, 52.00, 4.62)) }
fn dresden(lat: f64, lon: f64) -> bool { within(lat, lon, (50.97, 13.57, 51.18, 13.97)) }

macro_rules! bgt {
    ($id:literal, $read:expr) => {
        layer(concat!("bgt_", $id), BGT, crate::borders::in_netherlands, Endpoint::ogc(concat!("https://api.pdok.nl/lv/bgt/ogc/v1/collections/", $id)), $read)
    };
}
macro_rules! tow {
    ($region:literal, $bbox:expr) => {
        layer(
            concat!("tow_", $region),
            "Trees Outside Woodland v2, Forest Research (Open Government Licence v3)",
            |lat, lon| within(lat, lon, $bbox),
            Endpoint::ogc(concat!("https://environment.data.gov.uk/spatialdata/national-trees-outside-woodland-map-v2/ogc/features/v1/collections/FR_TOW_V2_", $region)),
            outside_woodland,
        )
    };
}
macro_rules! bdtopo {
    ($id:literal, $read:expr) => {
        layer(concat!("bdtopo_", $id), "BD TOPO, IGN (Licence Ouverte 2.0)", crate::fr_buildings::covers, Endpoint::wfs("https://data.geopf.fr/wfs/ows", concat!("BDTOPO_V3:", $id), "application/json"), $read)
    };
}
macro_rules! sf {
    ($id:literal, $resource:literal, $geometry:literal, $filter:literal, $read:expr) => {
        layer(concat!("sf_", $id), "City and County of San Francisco open data (ODC PDDL)", san_francisco, Endpoint::soda(concat!("https://data.sfgov.org/resource/", $resource), $geometry, $filter), $read)
    };
}

const BGT: &str = "Basisregistratie Grootschalige Topografie via PDOK (CC0)";
static COOK_PARCELS: Endpoint = Endpoint::soda("https://datacatalog.cookcountyil.gov/resource/2yvh-uwrw", "the_geom", "");
static CT_PARCELS: Endpoint = Endpoint::arcgis("https://services3.arcgis.com/3FL1kr7L4LvwA2Kb/arcgis/rest/services/Connecticut_CAMA_and_Parcel_Layer_2025/FeatureServer/0", "1=1", "CAMA_Link");
static FAIRFAX_PARCELS: Endpoint = Endpoint::arcgis("https://vginmaps.vdem.virginia.gov/arcgis/rest/services/VA_Base_Layers/VA_Parcels/FeatureServer/0", "LOCALITY='Fairfax County'", "PTM_ID");

pub static LAYERS: &[Layer] = &[
    layer("nj_modiv", "New Jersey MOD-IV building records (NJOGIS)", new_jersey, Endpoint::arcgis("https://services2.arcgis.com/XVOqAjTOJ5P6ngMu/arcgis/rest/services/Parcels_Composite_NJ_WM/FeatureServer/0", "1=1", "BLDG_DESC,YR_CONSTR"), |i, o| {
        let (storeys, wall, garage) = modiv(i.str("BLDG_DESC"));
        o.buildings.extend(i.areas().map(|(r, _)| BuildingFact { at: r.clone(), storeys, wall, garage, year: i.year("YR_CONSTR"), ..Default::default() }));
    }),
    layer("pa_phila", "Philadelphia building records (PWD)", philadelphia, Endpoint::arcgis("https://services.arcgis.com/fLeGjb7u4uXqeF9q/arcgis/rest/services/PWD_PARCELS/FeatureServer/0", "1=1", "bldg_desc"), |i, o| {
        let d = i.str("bldg_desc");
        let storeys = d.find(" STY").or_else(|| d.find("STY")).and_then(|k| d[..k].chars().next_back()).and_then(|c| c.to_digit(10)).map(|n| n as f32);
        o.buildings.extend(i.areas().map(|(r, _)| BuildingFact { at: r.clone(), storeys, wall: siding(d), garage: d.contains("GAR").then_some(GarageRecord { cars: 1, attached: None }), ..Default::default() }));
    }),
    layer("cook_assessor", "Cook County Assessor improvement characteristics", cook, Endpoint::Joined {
        parcels: &COOK_PARCELS,
        key: "name", table: "https://datacatalog.cookcountyil.gov/resource/x54s-btds.json", column: "pin", extra: " AND year='2025'", select: "char_ext_wall,char_roof_cnst,char_gar1_size,char_gar1_att,char_type_resd,char_yrblt",
    }, |i, o| {
        let cars = i.str("char_gar1_size").split('.').next().and_then(|v| v.trim().split(' ').next()?.parse().ok()).filter(|n| *n > 0);
        let garage = cars.map(|cars| GarageRecord { cars, attached: match i.str("char_gar1_att") { "Yes" => Some(true), "No" => Some(false), _ => None } });
        o.buildings.extend(i.areas().map(|(r, _)| BuildingFact { at: r.clone(), storeys: floors(i.str("char_type_resd")), year: i.year("char_yrblt"), wall: siding(i.str("char_ext_wall")), roof: covering(i.str("char_roof_cnst")), garage, ..Default::default() }));
    }),
    layer("ct_cama", "Connecticut CAMA 2026 (CT OPM)", |lat, lon| within(lat, lon, (40.95, -73.74, 42.06, -71.78)), Endpoint::Joined {
        parcels: &CT_PARCELS,
        key: "CAMA_Link", table: "https://data.ct.gov/resource/ibe8-9i3q.json", column: "link", extra: "", select: "stories,roof_cover_description,ext_wall1_description,style_desc,ayb",
    }, |i, o| {
        o.buildings.extend(i.areas().map(|(r, _)| BuildingFact { at: r.clone(), storeys: i.positive("stories").or_else(|| floors(i.str("stories"))), year: i.year("ayb"), wall: siding(i.str("ext_wall1_description")), roof: covering(i.str("roof_cover_description")), style: house_style(i.str("style_desc")), ..Default::default() }));
    }),
    layer("fairfax_dwellings", "Fairfax County real estate dwelling data", fairfax, Endpoint::Joined {
        parcels: &FAIRFAX_PARCELS,
        key: "PTM_ID", table: "https://services1.arcgis.com/ioennV6PpG5Xodq0/arcgis/rest/services/Tax_Administration_Real_Estate_Dwelling_Data/FeatureServer/0/query", column: "PARID", extra: "", select: "EXTWALL_DESC,USER13_DESC,STYLE_DESC,YRBLT,BSMTCAR",
    }, |i, o| {
        let garage = i.num("BSMTCAR").filter(|n| *n >= 1.0).map(|n| GarageRecord { cars: n as u8, attached: Some(true) });
        o.buildings.extend(i.areas().map(|(r, _)| BuildingFact { at: r.clone(), storeys: floors(i.str("STYLE_DESC")), year: i.year("YRBLT"), wall: siding(i.str("EXTWALL_DESC")), roof: covering(i.str("USER13_DESC")), style: house_style(i.str("STYLE_DESC")), garage, ..Default::default() }));
    }),
    bgt!("wegdeel", bgt_road),
    bgt!("ondersteunendwegdeel", bgt_roadside),
    bgt!("begroeidterreindeel", bgt_planted),
    bgt!("onbegroeidterreindeel", bgt_bare),
    bgt!("waterdeel", |i, o| bgt_ground(i, o, GroundKind::Water, None)),
    bgt!("ondersteunendwaterdeel", |i, o| bgt_ground(i, o, if i.str("type") == "slik" { GroundKind::Bare } else { GroundKind::Grass }, None)),
    bgt!("kunstwerkdeel_lijn", bgt_culvert),
    bgt!("kunstwerkdeel_vlak", |i, o| if i.str("type") == "steiger" { platform(i, o) }),
    bgt!("scheiding_lijn", bgt_barrier),
    bgt!("scheiding_vlak", bgt_barrier),
    bgt!("vegetatieobject_lijn", |i, o| if live(i) { hedge_lines(i, o) }),
    bgt!("vegetatieobject_vlak", |i, o| bgt_ground(i, o, GroundKind::Shrubs, None)),
    full(bgt!("paal", |i, o| bgt_point(i, o, "lichtmast")), &[FixtureKind::StreetLight]),
    full(bgt!("put", |i, o| bgt_point(i, o, "inspectie- / rioolput")), &[FixtureKind::Manhole]),
    bgt!("bak", |i, o| bgt_point(i, o, "afvalbak")),
    bgt!("kast", |i, o| bgt_point(i, o, "kast")),
    bgt!("straatmeubilair", |i, o| bgt_point(i, o, "")),
    bgt!("bord", |i, o| bgt_point(i, o, "")),
    bgt!("mast", |i, o| bgt_point(i, o, "mast")),
    bgt!("gebouwinstallatie", bgt_canopy),
    layer("rotterdam_trees", "Bomen Rotterdam, Gemeente Rotterdam (public domain)", rotterdam, Endpoint::arcgis("https://diensten.rotterdam.nl/arcgis/rest/services/SB_Infra/Bomen/MapServer/0", "1=1", "BOOMSORTIMENT,HOOGTE,DIAMETER,KROONOMVANG"), rotterdam_tree),
    bgt!("vegetatieobject_punt", |i, o| if live(i) && i.str("plus_type") == "boom" { o.public_trees = true; o.trees.extend(i.points().map(Tree::at)) }),
    layer("dresden_trees", "Stadtbaeume, Landeshauptstadt Dresden (dl-de/by-2-0)", dresden, Endpoint::ogc("https://kommisdd.dresden.de/net4/public/ogcapi/collections/L1261"), dresden_tree),
    layer("dresden_storeys", "Gebaeude, Landeshauptstadt Dresden (dl-de/by-2-0)", dresden, Endpoint::ogc("https://kommisdd.dresden.de/net4/public/ogcapi/collections/L1512"), |i, o| {
        o.buildings.extend(i.areas().map(|(r, _)| BuildingFact { at: r.clone(), storeys: i.positive("gesch_zahl"), ..Default::default() }));
    }),
    tow!("East_Midlands", (51.96, -2.04, 53.63, 0.38)),
    tow!("Eastern", (51.41, -0.76, 53.01, 1.81)),
    tow!("London", (51.27, -0.52, 51.70, 0.35)),
    tow!("North_East", (54.44, -2.71, 55.81, -0.75)),
    tow!("North_West", (52.93, -3.67, 55.20, -1.93)),
    tow!("South_East", (50.52, -1.96, 52.21, 1.51)),
    tow!("South_West", (49.94, -5.88, 52.12, -1.47)),
    tow!("West_Midlands", (51.82, -3.26, 53.22, -1.15)),
    tow!("Yorkshire_and_Humber", (53.28, -2.58, 54.57, 0.20)),
    layer("nrw_trees", "Urban Trees 2018, Natural Resources Wales (Open Government Licence v3)", crate::regional::in_wales, Endpoint::wfs("https://datamap.gov.wales/geoserver/ows", "inspire-nrw:NRW_URBAN_TREES_2018_POINTS", "application/json"), |i, o| o.trees.extend(i.points().map(Tree::at))),
    layer("aims", "Asset Information Management System, Environment Agency (Open Government Licence v3)", crate::ea_lidar::covers, Endpoint::arcgis("https://environment.data.gov.uk/KB6uNVj5ZcJr7jUP/ArcGIS/rest/services/AIMS_Channel/FeatureServer/0", "1=1", "asset_sub_type"), |i, o| {
        let culvert = i.str("asset_sub_type").contains("Culvert");
        o.watercourses.extend(i.lines().map(|l| Watercourse { kind: WatercourseKind::River, line: l.clone(), culvert, width_m: None, name: None }));
    }),
    bdtopo!("troncon_de_route", bdtopo_road),
    bdtopo!("zone_de_vegetation", bdtopo_vegetation),
    bdtopo!("construction_lineaire", |i, o| if i.str("nature").starts_with("Mur") {
        let kind = if i.str("nature").contains("sout") { BarrierKind::RetainingWall } else { BarrierKind::Wall };
        o.barriers.extend(i.lines().map(|l| barrier(kind, l.clone())));
    }),
    bdtopo!("terrain_de_sport", |i, o| ground(i, o, GroundKind::Pitch, |g| g.sport = Some(match i.str("nature") {
        "Terrain de tennis" => "tennis".into(),
        "Petit terrain multi-sports" => "multi".into(),
        "Piste de sport" => "athletics".into(),
        other => other.to_lowercase(),
    }))),
    bdtopo!("equipement_de_transport", |i, o| if i.str("nature") == "Parking" { ground(i, o, GroundKind::CarPark, |_| {}) }),
    bdtopo!("troncon_hydrographique", bdtopo_hydro),
    bdtopo!("ligne_electrique", |i, o| o.wires.extend(i.lines().map(|l| area::Wire { kind: area::WireKind::Power, line: l.clone() }))),
    sf!("kerbs", "emxt-b6yg", "the_geom", "", |i, o| o.kerbs.extend(i.lines().map(|l| Kerb { line: l.clone(), kind: None }))),
    full(sf!("signs", "m48z-6ji4", "shape", "", sf_sign), &[FixtureKind::StopSign]),
    full(sf!("drains", "jtgq-b7c5", "location", "", |i, o| fixture(i, o, FixtureKind::Drain, None)), &[FixtureKind::Drain]),
    sf!("ramps", "ch9w-7kih", "location", "crexist='1'", |i, o| fixture(i, o, FixtureKind::KerbRamp, None)),
    sf!("stops", "i28k-bkz6", "shape", "", |i, o| fixture(i, o, FixtureKind::BusStop, None)),
    sf!("speeds", "3t7b-gebn", "shape", "speedlimit>0", |i, o| {
        let speed_limit_kph = i.num("speedlimit").map(|v| (v * 1.609344).round() as u16);
        o.streets.extend(i.lines().map(|l| StreetFact { line: l.clone(), speed_limit_kph, ..Default::default() }));
    }),
    sf!("roll", "wv5m-vpq2", "the_geom", "closed_roll_year='2024'", |i, o| {
        let units = i.num("number_of_units").filter(|u| *u >= 1.0).map(|u| u as u16);
        let frame = match i.str("construction_type") { "D" => Some(area::Frame::Wood), "C" => Some(area::Frame::Masonry), "B" => Some(area::Frame::Concrete), "A" => Some(area::Frame::Steel), _ => None };
        o.buildings.extend(i.points().map(|p| BuildingFact { at: vec![p], storeys: i.positive("number_of_stories"), year: i.year("year_property_built"), units, frame, ..Default::default() }));
    }),
    layer("sf_trees", "San Francisco Public Works Street Tree Inventory (ODC PDDL)", san_francisco, Endpoint::soda("https://data.sfgov.org/resource/tkzw-k3nq", "", "planttype='Tree'"), |i, o| {
        trees(i, o, i.str("species").split("::").next().unwrap_or(""), |t| t.trunk_diameter_m = i.positive("mapdbh").map(|d| d * 0.0254));
    }),
    layer("nyc_kerbs", "NYC OTI 2022 Planimetric Curbs (NYC Open Data)", nyc, Endpoint::arcgis("https://services6.arcgis.com/yG5s3afENB5iO9fj/ArcGIS/rest/services/Curb_2022/FeatureServer/4", "1=1", "SOURCE_ID"), |i, o| o.kerbs.extend(i.lines().map(|l| Kerb { line: l.clone(), kind: None }))),
    layer("nyc_sidewalks", "NYC OTI 2022 Sidewalks (NYC Open Data)", nyc, Endpoint::arcgis("https://services6.arcgis.com/yG5s3afENB5iO9fj/ArcGIS/rest/services/Sidewalk_2022/FeatureServer/22", "SUB_FEATURE_CODE=380000", "SOURCE_ID"), |i, o| ground(i, o, GroundKind::Footway, |_| {})),
    layer("nyc_trees", "NYC Parks 2015 Street Tree Census (NYC Open Data)", nyc, Endpoint::soda("https://data.cityofnewyork.us/resource/uvpi-gqnh", "", "status='Alive'"), |i, o| {
        trees(i, o, i.str("spc_latin"), |t| t.trunk_diameter_m = i.positive("tree_dbh").map(|d| d * 0.0254));
    }),
    layer("chicago_buildings", "Building Footprints, City of Chicago (data terms of use: as is, no warranty)", chicago, Endpoint::soda("https://data.cityofchicago.org/resource/syp8-uezg", "the_geom", "bldg_statu='ACTIVE'"), |i, o| {
        o.buildings.extend(i.areas().map(|(r, _)| BuildingFact { at: r.clone(), storeys: i.positive("stories"), year: i.year("year_built"), units: i.num("no_of_unit").filter(|u| *u >= 1.0).map(|u| u as u16), ..Default::default() }));
    }),
    layer("nsi", "National Structure Inventory 2022, US Army Corps of Engineers", crate::export::in_us, Endpoint::geojson("https://nsi.sec.usace.army.mil/nsiapi/structures?bbox={w},{s},{e},{s},{e},{n},{w},{n},{w},{s}&fmt=fc"), nsi),
    layer("nhd_flowlines", "USGS National Hydrography Dataset Flowlines", crate::export::in_us, Endpoint::arcgis("https://hydro.nationalmap.gov/arcgis/rest/services/nhd/MapServer/6", "1=1", "GNIS_NAME,FTYPE,FCODE"), nhd_flowline),
    layer("nhd_waterbodies", "USGS National Hydrography Dataset Waterbodies", crate::export::in_us, Endpoint::arcgis("https://hydro.nationalmap.gov/arcgis/rest/services/nhd/MapServer/12", "1=1", "GNIS_NAME,FTYPE"), nhd_waterbody),
    layer("hifld_power", "US HIFLD Electric Power Transmission Lines (public domain)", crate::export::in_us, Endpoint::arcgis("https://services1.arcgis.com/Hp6G80Pky0om7QvQ/arcgis/rest/services/Electric_Power_Transmission_Lines/FeatureServer/0", "1=1", "STATUS"), |i, o| {
        if i.str("STATUS") != "NOT AVAILABLE" {
            o.wires.extend(i.lines().map(|l| area::Wire { kind: area::WireKind::Power, line: l.clone() }));
        }
    }),
    full(layer("fresno_lights", "City of Fresno street lights", fresno, Endpoint::arcgis("https://services2.arcgis.com/WkBUojyNPhsWOk1W/arcgis/rest/services/DPW_STREETLIGHTS_5G/FeatureServer/19", "1=1", "OBJECTID"), |i, o| fixture(i, o, FixtureKind::StreetLight, None)), &[FixtureKind::StreetLight]),
    full(layer("fresno_hydrants", "City of Fresno fire hydrants", fresno, Endpoint::arcgis("https://services2.arcgis.com/WkBUojyNPhsWOk1W/arcgis/rest/services/Fire_Hydrants_by_Zone/FeatureServer/18", "1=1", "OBJECTID"), |i, o| fixture(i, o, FixtureKind::Hydrant, None)), &[FixtureKind::Hydrant]),
    full(layer("bordeaux_lights", "Bordeaux Metropole street lights", bordeaux, Endpoint::geojson("https://opendata.bordeaux-metropole.fr/api/explore/v2.1/catalog/datasets/bor_ptlum/exports/geojson?where=in_bbox(geometrie,{s},{w},{n},{e})"), |i, o| fixture(i, o, FixtureKind::StreetLight, None)), &[FixtureKind::StreetLight]),
];

pub fn read(http: &net::HttpClient, l: &Layer, bbox: Bbox, proj: &Projection) -> Result<Found, String> {
    let j = fetch(http, &format!("layer_{}", l.id), &l.endpoint, bbox)?;
    let items = items(&j, proj);
    let mut out = Found { title: l.title.to_string(), source: crate::authority::SourceKind::Register, ..Default::default() };
    for i in &items {
        (l.read)(i, &mut out);
    }
    out.complete = l.complete.iter().copied().filter(|k| out.fixtures.iter().any(|f| f.kind == *k)).collect();
    Ok(out)
}

fn barrier(kind: BarrierKind, line: Vec<Vec2>) -> Barrier {
    Barrier { kind, line, height_m: None, material: None, form: None, colour: None, base: None }
}

fn ground(i: &Item, o: &mut Found, kind: GroundKind, mut fill: impl FnMut(&mut Ground)) {
    for (outline, holes) in i.areas() {
        let mut g = Ground::new(kind, outline.clone());
        g.holes = holes.clone();
        fill(&mut g);
        o.ground.push(g);
    }
}

fn fixture(i: &Item, o: &mut Found, kind: FixtureKind, model: Option<&str>) {
    o.fixtures.extend(i.places().into_iter().map(|p| Fixture { model: model.map(str::to_string), ..Fixture::at(kind, p) }));
}

fn trees(i: &Item, o: &mut Found, species: &str, fill: impl Fn(&mut Tree)) {
    o.public_trees = true;
    for p in i.points() {
        let mut t = Tree::at(p);
        observations::named(&mut t, species);
        fill(&mut t);
        o.trees.push(t);
    }
}

fn strip(outline: &[Vec2]) -> Vec<Vec2> {
    let n = outline.len();
    let mut best = (0.0f32, 0, 0);
    for a in 0..n {
        for b in a + 1..n {
            let d = (outline[a].x - outline[b].x).hypot(outline[a].y - outline[b].y);
            if d > best.0 {
                best = (d, a, b);
            }
        }
    }
    let (_, a, b) = best;
    let one: Vec<Vec2> = outline[a..=b].to_vec();
    let two: Vec<Vec2> = (b..=a + n).map(|k| outline[k % n]).collect();
    if area::geom::line_length(&one) <= area::geom::line_length(&two) { one } else { two }
}

fn lines_of(i: &Item) -> Vec<Vec<Vec2>> {
    i.lines().cloned().chain(i.areas().map(|(o, _)| strip(o))).collect()
}

fn hedge_lines(i: &Item, o: &mut Found) {
    o.barriers.extend(lines_of(i).into_iter().map(|l| barrier(BarrierKind::Hedge, l)));
}

fn platform(i: &Item, o: &mut Found) {
    if live(i) || i.str("relatieve_hoogteligging") == "1" {
        ground(i, o, GroundKind::Platform, |g| g.surface = Some(StreetSurface::Wood));
    }
}

fn live(i: &Item) -> bool {
    i.missing("eind_registratie") && i.missing("termination_date") && i.num("relatieve_hoogteligging").unwrap_or(0.0) == 0.0
}

fn bgt_surface(i: &Item) -> Option<StreetSurface> {
    match i.str("fysiek_voorkomen") {
        "gesloten verharding" => Some(StreetSurface::Asphalt),
        "open verharding" => Some(StreetSurface::PavingStones),
        "half verhard" => Some(StreetSurface::Gravel),
        "onverhard" => Some(StreetSurface::Dirt),
        "zand" => Some(StreetSurface::Sand),
        _ => None,
    }
}

fn bgt_ground(i: &Item, o: &mut Found, kind: GroundKind, surface: Option<StreetSurface>) {
    if live(i) {
        ground(i, o, kind, |g| g.surface = surface);
    }
}

fn bgt_road(i: &Item, o: &mut Found) {
    let use_ = i.str("functie");
    let kind = match use_ {
        _ if i.str("plus_functie") == "verkeersdrempel" => GroundKind::SpeedHump,
        "parkeervlak" => GroundKind::ParkingBay,
        "fietspad" => GroundKind::Cycleway,
        "spoorbaan" => GroundKind::Bare,
        _ if use_.starts_with("voet") || use_ == "ruiterpad" => GroundKind::Footway,
        _ => GroundKind::Carriageway,
    };
    o.street_surfaces = true;
    bgt_ground(i, o, kind, bgt_surface(i));
}

fn bgt_roadside(i: &Item, o: &mut Found) {
    let kind = match i.str("fysiek_voorkomen") {
        "groenvoorziening" => GroundKind::Grass,
        _ if bgt_surface(i).is_some() => GroundKind::Footway,
        _ => GroundKind::Grass,
    };
    bgt_ground(i, o, kind, bgt_surface(i));
}

fn bgt_planted(i: &Item, o: &mut Found) {
    let plus = i.str("plus_fysiek_voorkomen");
    let kind = match (i.str("fysiek_voorkomen"), plus) {
        (_, "planten" | "bodembedekkers" | "struikrozen") => GroundKind::Planting,
        (_, "heesters" | "bosplantsoen") | ("struiken" | "houtwal", _) => GroundKind::Shrubs,
        ("loofbos" | "gemengd bos" | "naaldbos" | "bos", _) => GroundKind::Wood,
        ("bouwland" | "fruitteelt" | "boomteelt", _) => GroundKind::Field,
        ("duin", _) => GroundKind::Bare,
        _ => GroundKind::Grass,
    };
    bgt_ground(i, o, kind, None);
}

fn bgt_bare(i: &Item, o: &mut Found) {
    let surface = if i.str("plus_fysiek_voorkomen") == "kunststof" { Some(StreetSurface::Rubber) } else { bgt_surface(i) };
    match i.str("fysiek_voorkomen") {
        "erf" => {}
        "onverhard" | "zand" => bgt_ground(i, o, GroundKind::Bare, surface),
        _ => bgt_ground(i, o, GroundKind::Paved, surface),
    }
}

fn bgt_culvert(i: &Item, o: &mut Found) {
    if i.missing("eind_registratie") && i.str("plus_type") == "duiker" {
        o.watercourses.extend(i.lines().map(|l| Watercourse { kind: WatercourseKind::Ditch, line: l.clone(), culvert: true, width_m: None, name: None }));
    }
}

fn bgt_barrier(i: &Item, o: &mut Found) {
    if !live(i) {
        return;
    }
    let (kind, material) = match i.str("type") {
        "muur" | "geluidsscherm" => (BarrierKind::Wall, None),
        "hek" => (BarrierKind::Fence, None),
        "draadraster" | "faunaraster" => (BarrierKind::Fence, Some(BarrierMaterial::ChainLink)),
        "walbescherming" | "damwand" | "kademuur" => (BarrierKind::RetainingWall, None),
        _ => return,
    };
    o.barriers.extend(lines_of(i).into_iter().map(|l| Barrier { material, ..barrier(kind, l) }));
}

fn bgt_point(i: &Item, o: &mut Found, default: &str) {
    use FixtureKind::*;
    if !live(i) {
        return;
    }
    let kind = match i.str("plus_type") { "" => default, t => t };
    let (kind, model) = match kind {
        "lichtmast" => (StreetLight, None),
        "poller" => (Bollard, None),
        "vlaggenmast" => (Flagpole, None),
        "verkeersbordpaal" | "portaal" | "haltepaal" | "dijkpaal" => (Pole, None),
        "kolk" => (Drain, None),
        "brandkraan / -put" => (Hydrant, None),
        "inspectie- / rioolput" | "benzine- / olieput" | "drainageput" | "gasput" | "waterleidingput" => (Manhole, None),
        "afvalbak" => (WasteBin, None),
        "container" => (WasteBin, Some("container")),
        "bloembak" => (Planter, None),
        "zand- / zoutbak" => (GritBin, None),
        "kast" | "CAI-kast" | "elektrakast" | "gaskast" | "telecom kast" | "rioolkast" | "openbare verlichtingkast" | "verkeersregelinstallatiekast" | "telkast" => (Cabinet, None),
        "speelvoorziening" => (PlayEquipment, None),
        "kunstobject" => (Artwork, None),
        "abri" => (Shelter, None),
        "fietsenkluis" => (CycleStand, Some("locker")),
        "fietsenrek" => (CycleStand, None),
        "bank" => (Bench, None),
        "picknicktafel" => (PicnicTable, None),
        "brievenbus" => (PostBox, None),
        "fontein" => (Fountain, None),
        "telefooncel" => (PhoneBox, None),
        "betaalautomaat" => (TicketMachine, None),
        "reclamezuil" | "informatiebord" | "wegwijzer" | "lichtkrant" | "reclamebord" => (InformationBoard, Some(i.str("plus_type"))),
        "openbaar toilet" => (Toilets, None),
        "straatnaambord" => (StreetNameSign, None),
        "verkeersbord" | "scheepvaartbord" => (TrafficSign, None),
        "mast" | "bovenleidingmast" | "hoogspanningsmast" | "zendmast" => (Mast, None),
        _ => return,
    };
    fixture(i, o, kind, model);
}

fn bgt_canopy(i: &Item, o: &mut Found) {
    if i.missing("eind_registratie") && i.str("plus_type") == "luifel" {
        o.features.extend(i.areas().map(|(r, _)| Feature { kind: FeatureKind::Canopy, outline: r.clone(), height_m: None, colour: None, surface: None }));
    }
}

fn rotterdam_tree(i: &Item, o: &mut Found) {
    let range: Vec<f32> = i.str("HOOGTE").trim_start_matches('<').trim_end_matches(['m', '.', ' ']).split('-').filter_map(|v| v.trim().parse().ok()).collect();
    trees(i, o, i.str("BOOMSORTIMENT"), |t| {
        t.height_m = match range[..] {
            [a, b] => Some((a + b) * 0.5),
            _ => None,
        };
        t.crown_radius_m = i.positive("KROONOMVANG").map(|d| d * 0.5);
        t.trunk_diameter_m = i.positive("DIAMETER").map(|d| d * 0.01);
    });
}

fn dresden_tree(i: &Item, o: &mut Found) {
    trees(i, o, i.str("art_botanisch"), |t| {
        t.height_m = i.positive("baumhoehe_akt");
        t.crown_radius_m = i.positive("kronendurchmesser_akt").map(|d| d * 0.5);
        t.trunk_diameter_m = i.positive("stammdurchmesser_akt").map(|d| d * 0.01);
    });
}

fn outside_woodland(i: &Item, o: &mut Found) {
    for (outline, _) in i.areas() {
        let m2 = area::geom::signed_area(outline).abs();
        if i.str("woodland_type") == "Lone Tree" {
            let mut t = Tree::at(area::geom::centroid(outline));
            t.height_m = i.positive("max_height");
            t.crown_radius_m = Some((m2 / std::f32::consts::PI).sqrt());
            o.trees.push(t);
        } else if i.str("woodland_type") != "Group of Trees" && m2 > 500.0 {
            let mut g = Ground::new(GroundKind::Wood, outline.clone());
            g.height_m = i.positive("mean_height");
            o.ground.push(g);
        }
    }
}

fn bdtopo_road(i: &Item, o: &mut Found) {
    let name = i.str("nom_collaboratif_gauche");
    o.streets.extend(i.lines().map(|l| StreetFact {
        line: l.clone(),
        width_m: i.positive("largeur_de_chaussee"),
        lanes: i.num("nombre_de_voies").filter(|n| *n >= 1.0).map(|n| n as u8),
        name: (!name.is_empty()).then(|| name.to_string()),
        ..Default::default()
    }));
}

fn bdtopo_vegetation(i: &Item, o: &mut Found) {
    let nature = i.str("nature");
    if nature == "Bois" || nature.starts_with("For") {
        let leaf = if nature.contains("feuillus") { Some(area::LeafType::Broadleaved) } else if nature.contains("conif") { Some(area::LeafType::Needleleaved) } else { None };
        ground(i, o, GroundKind::Wood, |g| g.leaf_type = leaf);
    }
}

fn bdtopo_hydro(i: &Item, o: &mut Found) {
    let nature = i.str("nature");
    let pos = i.str("position_par_rapport_au_sol");
    let culvert = pos == "-1" || nature.contains("buse") || nature.contains("forc") || nature.contains("souterrain");
    let kind = if nature.contains("Canal") {
        WatercourseKind::Canal
    } else if nature.contains("Foss") || nature.contains("buse") {
        WatercourseKind::Ditch
    } else {
        WatercourseKind::Stream
    };
    let name = i.str("cpx_toponyme_de_cours_d_eau");
    let name = (!name.is_empty()).then(|| name.to_string());
    o.watercourses.extend(i.lines().map(|l| Watercourse { kind, line: l.clone(), culvert, width_m: None, name: name.clone() }));
}

fn nhd_flowline(i: &Item, o: &mut Found) {
    let ftype = i.num("FTYPE").or_else(|| i.num("ftype")).unwrap_or(0.0) as u32;
    let (kind, culvert) = match ftype {
        460 | 558 => (WatercourseKind::Stream, false),
        336 => (WatercourseKind::Ditch, false),
        428 => (WatercourseKind::Stream, true),
        334 => (WatercourseKind::Canal, false),
        _ => return,
    };
    let name = [i.str("GNIS_NAME"), i.str("gnis_name")].into_iter().find(|s| !s.is_empty()).map(str::to_string);
    o.watercourses.extend(i.lines().map(|l| Watercourse { kind, line: l.clone(), culvert, width_m: None, name: name.clone() }));
}

fn nhd_waterbody(i: &Item, o: &mut Found) {
    let ftype = i.num("FTYPE").or_else(|| i.num("ftype")).unwrap_or(0.0) as u32;
    if !matches!(ftype, 390 | 436) {
        return;
    }
    let name = [i.str("GNIS_NAME"), i.str("gnis_name")].into_iter().find(|s| !s.is_empty()).map(str::to_string);
    ground(i, o, GroundKind::Water, |g| g.name = name.clone());
}

fn sf_sign(i: &Item, o: &mut Found) {
    let legend = i.str("legend");
    let category = i.str("sign_category");
    let (kind, speed) = match category {
        "STOP" => (FixtureKind::StopSign, None),
        "YIELD" => (FixtureKind::GiveWay, None),
        "ALL WAY" => return,
        "STREET NAME" => (FixtureKind::StreetNameSign, None),
        "SPEED LIMIT" => (FixtureKind::SpeedLimit, legend.rsplit(' ').next().and_then(|n| n.parse::<f32>().ok()).map(|n| (n * 1.609344).round() as u16)),
        _ => (FixtureKind::TrafficSign, None),
    };
    let heading = ["NORTHBOUND", "EASTBOUND", "SOUTHBOUND", "WESTBOUND"].iter().position(|h| i.str("corner_side_facing").contains(h)).map(|k| (k as f32 * 90.0 + 180.0).rem_euclid(360.0));
    for p in i.points() {
        o.fixtures.push(Fixture { speed_limit_kph: speed, direction_deg: heading, text: (kind != FixtureKind::StopSign).then(|| legend.to_string()), model: Some(i.str("sign_code").to_string()).filter(|s| !s.is_empty()), ..Fixture::at(kind, p) });
    }
}

pub fn siding(text: &str) -> Option<area::Wall> {
    use area::Wall::*;
    let t = text.to_ascii_lowercase();
    [("vinyl", Wood), ("alum", Wood), ("wood", Wood), ("frame", Wood), ("cedar", Wood), ("shingle", Wood), ("hardi", Wood), ("fiber", Wood), ("asbestos", Wood), ("siding", Wood), ("clap", Wood), ("shin", Wood), ("stucco", Plaster), ("eifs", Plaster), ("dryvit", Plaster), ("brick", Brick), ("masonry", Brick), ("stone", Stone), ("concrete", Concrete), ("metal", Metal)]
        .into_iter().filter_map(|(k, w)| t.find(k).map(|at| (at, w))).min_by_key(|f| f.0).map(|f| f.1)
}

pub fn covering(text: &str) -> Option<area::RoofMaterial> {
    use area::RoofMaterial::*;
    let t = text.to_ascii_lowercase();
    [("tile", ClayTile), ("slate", Slate), ("shake", Wood), ("metal", Metal), ("tin", Metal), ("tar", Bitumen), ("built", Bitumen), ("membrane", Bitumen), ("wood", Wood), ("shingle", Shingle), ("asph", Shingle), ("shngl", Shingle), ("rubber", Bitumen)].into_iter().find(|(k, _)| t.contains(k)).map(|f| f.1)
}

pub fn house_style(text: &str) -> Option<area::HouseStyle> {
    use area::HouseStyle::*;
    let t = text.to_ascii_lowercase();
    [("raised ranch", RaisedRanch), ("split", SplitLevel), ("bi-level", SplitLevel), ("ranch", Ranch), ("cape", Cape), ("colonial", Colonial), ("contemp", Contemporary), ("modern", Contemporary), ("townh", Townhouse), ("condo", Townhouse), ("family", MultiFamily), ("bungalow", Bungalow), ("convention", Conventional), ("old style", Conventional)]
        .into_iter().find(|(k, _)| t.contains(k)).map(|f| f.1)
}

fn floors(text: &str) -> Option<f32> {
    let n: f32 = text.split(' ').next()?.parse().ok()?;
    Some(n + if text.contains("1/2") || text.contains(".5") && n.fract() == 0.0 { 0.5 } else { 0.0 })
}

fn modiv(text: &str) -> (Option<f32>, Option<area::Wall>, Option<GarageRecord>) {
    use area::Wall::*;
    let t: String = text.to_ascii_uppercase().chars().filter(|c| !c.is_whitespace()).collect();
    let end = t.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(t.len());
    let storeys = t[..end].parse::<f32>().ok().filter(|n| (1.0..=60.0).contains(n) && t[end..].starts_with('S'));
    let rest = if storeys.is_some() { &t[end + 1..] } else { "" };
    let wall = [("AL", Wood), ("CB", Concrete), ("RC", Concrete), ("ST", Stone), ("B", Brick), ("F", Wood), ("M", Metal), ("S", Plaster), ("W", Wood)].into_iter().find(|(k, _)| rest.starts_with(k)).map(|f| f.1);
    let garage = [("AG", true), ("BG", true), ("DG", false)].into_iter().find_map(|(k, attached)| {
        let at = t.find(k)?;
        let cars = t[..at].chars().next_back()?.to_digit(10).filter(|n| (1..=6).contains(n))? as u8;
        Some(GarageRecord { cars, attached: Some(attached) })
    });
    (storeys, wall, garage)
}

fn nsi(i: &Item, o: &mut Found) {
    if i.str("source") != "P" {
        return;
    }
    let occupancy = i.str("occtype");
    let frame = match i.str("bldgtype") {
        "W" => Some(area::Frame::Wood),
        "M" => Some(area::Frame::Masonry),
        "C" => Some(area::Frame::Concrete),
        "S" => Some(area::Frame::Steel),
        "H" => Some(area::Frame::Manufactured),
        _ => None,
    };
    let basement = occupancy.starts_with("RES1-").then(|| occupancy.ends_with("WB"));
    o.buildings.extend(i.points().map(|p| BuildingFact {
        at: vec![p],
        storeys: i.positive("num_story"),
        units: i.num("resunits").filter(|u| *u >= 1.0).map(|u| u as u16),
        basement,
        frame,
        ..Default::default()
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROJ: (f64, f64, f64) = (51.9632, 4.4914, 400.0);

    #[test]
    fn assessor_codes_read() {
        let g = |cars, attached| Some(GarageRecord { cars, attached: Some(attached) });
        assert_eq!(modiv("2S F L 2AG"), (Some(2.0), Some(area::Wall::Wood), g(2, true)));
        assert_eq!(modiv("1.5SB1DG"), (Some(1.5), Some(area::Wall::Brick), g(1, false)));
        assert_eq!(modiv(""), (None, None, None));
        assert_eq!(siding("Vinyl w/brick Trim"), Some(area::Wall::Wood));
        assert_eq!(siding("Masonry"), Some(area::Wall::Brick));
        assert_eq!(siding("Clapboards"), Some(area::Wall::Wood));
        assert_eq!(covering("Asph/F Gls/Cmp"), Some(area::RoofMaterial::Shingle));
        assert_eq!(covering("Wood Shingle"), Some(area::RoofMaterial::Wood));
        assert_eq!(covering("Shingle + Asphalt"), Some(area::RoofMaterial::Shingle));
        assert_eq!(floors("1 1/2 Story"), Some(1.5));
        assert_eq!(floors("Split Foyer"), None);
    }

    fn read_text(read: fn(&Item, &mut Found), features: &str) -> Found {
        let proj = Projection::with_size(PROJ.0, PROJ.1, PROJ.2);
        let j: Value = serde_json::from_str(&format!("{{\"features\":[{features}]}}")).unwrap();
        let mut out = Found::default();
        for i in &items(&j, &proj) {
            read(i, &mut out);
        }
        out
    }

    #[test]
    fn superseded_and_raised_register_rows_are_left_out() {
        let row = |ended: &str, level: &str| format!(r#"{{"properties":{{"functie":"voetpad","fysiek_voorkomen":"open verharding","eind_registratie":{ended},"relatieve_hoogteligging":"{level}"}},"geometry":{{"type":"Polygon","coordinates":[[[4.4914,51.9632],[4.4915,51.9632],[4.4915,51.9633],[4.4914,51.9632]]]}}}}"#);
        let out = read_text(bgt_road, &[row("null", "0"), row("\"2020-01-01\"", "0"), row("null", "1")].join(","));
        assert_eq!(out.ground.len(), 1);
        assert_eq!((out.ground[0].kind, out.ground[0].surface), (GroundKind::Footway, Some(StreetSurface::PavingStones)));
    }

    #[test]
    fn a_tree_register_row_keeps_species_and_measured_size() {
        let out = read_text(rotterdam_tree, r#"{"properties":{"BOOMSORTIMENT":"Platanus hispanica","HOOGTE":"15-18 m.","DIAMETER":50,"KROONOMVANG":14},"geometry":{"type":"Point","coordinates":[4.4914,51.9632]}}"#);
        let t = &out.trees[0];
        assert_eq!((t.genus, t.height_m, t.crown_radius_m, t.trunk_diameter_m), (Some(area::TreeGenus::Platanus), Some(16.5), Some(7.0), Some(0.5)));
        assert_eq!(t.leaf_type, Some(area::LeafType::Broadleaved));
    }

    #[test]
    fn a_thin_outline_becomes_its_long_side() {
        let l = strip(&[Vec2::new(0.0, 0.0), Vec2::new(10.0, 0.0), Vec2::new(10.0, 0.3), Vec2::new(0.0, 0.3)]);
        assert!((area::geom::line_length(&l) - 10.3).abs() < 0.2, "{l:?}");
    }

    #[test]
    fn clipped_out_outer_ring_never_promotes_hole_to_outer() {
        let proj = Projection::with_size(PROJ.0, PROJ.1, 100.0);
        let g: Value = serde_json::from_str(
            r#"{"type":"Polygon","coordinates":[[[4.55,52.05],[4.56,52.05],[4.56,52.06],[4.55,52.05]],[[4.4913,51.9631],[4.4915,51.9631],[4.4915,51.9633],[4.4913,51.9633],[4.4913,51.9631]]]}"#,
        ).unwrap();
        assert!(shapes(&g, &proj).is_empty());
    }
}
