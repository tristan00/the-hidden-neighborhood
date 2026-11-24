//! Sources the survey reads beyond what the map build uses: building registers, national building datasets,
//! land-cover rasters, statistics. Each is an adapter that, for a surveyed square, returns observations: an attribute,
//! a value and the source, either about one building (matched to a surveyed home by position) or about the place.
//! The survey record keeps every source's value side by side (see [`crate::survey`]), so sources can be compared
//! where they overlap and a model can weigh them.

use crate::build::Projection;
use sim::map::Vec2;
use std::path::Path;
use std::process::Command;

/// The shape an observation is about, in map metres.
#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    None,
    /// A building or parcel outline: a home whose centre is inside it is matched.
    Polygon(Vec<Vec2>),
    /// A boundary line (fence, wall, hedge).
    Line(Vec<Vec2>),
}

/// One observation: `at` is a map point on the building it is about (`None` with no shape: about the whole place).
#[derive(Clone, Debug, PartialEq)]
pub struct Obs {
    pub at: Option<Vec2>,
    pub shape: Shape,
    pub attr: &'static str,
    /// A JSON value (number, string or literal).
    pub value: String,
    pub source: &'static str,
}

/// What an adapter gets: the square and where to cache.
pub struct Ctx<'a> {
    pub lat: f64,
    pub lon: f64,
    /// ISO country code when the place list gives one (empty: decided from the position).
    pub country: &'a str,
    pub proj: &'a Projection,
    pub cache: &'a Path,
}

impl Ctx<'_> {
    fn bbox(&self) -> (f64, f64, f64, f64) {
        self.proj.bbox()
    }
    fn local(&self, lat: f64, lon: f64) -> Vec2 {
        let (x, y) = self.proj.project((lat, lon));
        Vec2::new(x as f32, y as f32)
    }
}

/// GET `url` with curl, cached by a hash of the URL under `cache/extra`.
pub fn get(url: &str, cache: &Path) -> Result<String, String> {
    let h = url.bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3));
    let dir = cache.join("extra");
    let file = dir.join(format!("{h:016x}.txt"));
    if let Ok(t) = std::fs::read_to_string(&file) {
        return Ok(t);
    }
    let out = Command::new("curl").args(["-s", "-f", "-m", "120", "-A", crate::fetch::USER_AGENT]).arg(url).output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(format!("{}: {}", url.split('?').next().unwrap_or(url), out.status));
    }
    let t = String::from_utf8_lossy(&out.stdout).into_owned();
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(&file, &t);
    Ok(t)
}

fn enc(s: &str) -> String {
    s.bytes()
        .map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect()
}

/// Every feature's attributes from an ArcGIS feature layer `layer` (its URL up to the layer id) inside the square,
/// paged. Geometry is not returned: layers used this way carry a position in their attributes, or `centroid` asks
/// the server for each feature's centroid (`x`, `y` in WGS84 added to the attributes).
pub fn arcgis(layer: &str, fields: &str, ctx: &Ctx, centroid: bool) -> Result<Vec<crate::json::Json>, String> {
    let (s, w, n, e) = ctx.bbox();
    let mut out = Vec::new();
    let mut offset = 0;
    loop {
        let url = format!(
            "{layer}/query?where=1%3D1&geometry={}&geometryType=esriGeometryEnvelope&inSR=4326&spatialRel=esriSpatialRelIntersects&outFields={}&returnGeometry=false&returnCentroid={centroid}&outSR=4326&resultOffset={offset}&resultRecordCount=1000&f=json",
            enc(&format!("{w:.6},{s:.6},{e:.6},{n:.6}")),
            enc(fields)
        );
        let t = get(&url, ctx.cache)?;
        let j = crate::json::parse(&t)?;
        if let Some(err) = j.get("error") {
            return Err(format!("{layer}: {err:?}"));
        }
        let feats = j.get("features").and_then(|f| f.as_arr()).map(|a| a.to_vec()).unwrap_or_default();
        let n = feats.len();
        for f in feats {
            let mut attrs = match f.get("attributes") {
                Some(crate::json::Json::Obj(v)) => v.clone(),
                _ => continue,
            };
            if let Some(c) = f.get("centroid") {
                if let (Some(x), Some(y)) = (c.get("x").and_then(|v| v.as_f64()), c.get("y").and_then(|v| v.as_f64())) {
                    attrs.push(("x".into(), crate::json::Json::Num(x)));
                    attrs.push(("y".into(), crate::json::Json::Num(y)));
                }
            }
            out.push(crate::json::Json::Obj(attrs));
        }
        let more = j.get("exceededTransferLimit") == Some(&crate::json::Json::Bool(true));
        if n == 0 || !more {
            break;
        }
        offset += n;
    }
    Ok(out)
}

fn jstr(v: Option<&crate::json::Json>) -> Option<String> {
    match v? {
        crate::json::Json::Str(s) if !s.trim().is_empty() => Some(s.trim().to_string()),
        crate::json::Json::Num(n) => Some(format!("{n}")),
        _ => None,
    }
}
fn quoted(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

/// FEMA USA Structures (every US building over 40 m2: occupancy class and type, outbuilding flag, height from LiDAR or
/// imagery, floor area; public domain).
pub fn fema_structures(ctx: &Ctx) -> Result<Vec<Obs>, String> {
    const LAYER: &str = "https://services2.arcgis.com/FiaPA4ga0iQKduv3/arcgis/rest/services/USA_Structures_View/FeatureServer/0";
    const SRC: &str = "fema_usa_structures";
    let rows = arcgis(LAYER, "OCC_CLS,PRIM_OCC,SEC_OCC,OUTBLDG,HEIGHT,SQMETERS,SOURCE,IMAGE_DATE,VAL_METHOD,LATITUDE,LONGITUDE", ctx, false)?;
    let mut out = Vec::new();
    for r in rows {
        let (Some(lat), Some(lon)) = (r.get("LATITUDE").and_then(|v| v.as_f64()), r.get("LONGITUDE").and_then(|v| v.as_f64())) else { continue };
        let at = Some(ctx.local(lat, lon));
        for (attr, key) in [("occupancy_class", "OCC_CLS"), ("occupancy", "PRIM_OCC"), ("occupancy_secondary", "SEC_OCC"), ("outbuilding", "OUTBLDG")] {
            if let Some(v) = jstr(r.get(key)) {
                out.push(Obs { at, shape: Shape::None, attr, value: quoted(&v), source: SRC });
            }
        }
        if let Some(h) = r.get("HEIGHT").and_then(|v| v.as_f64()).filter(|h| *h > 0.0) {
            out.push(Obs { at, shape: Shape::None, attr: "height_m", value: format!("{h:.1}"), source: SRC });
        }
        if let Some(a) = r.get("SQMETERS").and_then(|v| v.as_f64()).filter(|a| *a > 0.0) {
            out.push(Obs { at, shape: Shape::None, attr: "footprint_m2", value: format!("{a:.0}"), source: SRC });
        }
    }
    Ok(out)
}

/// An adapter: its name, whether it covers a point, and the call.
pub struct Adapter {
    pub name: &'static str,
    pub covers: fn(f64, f64) -> bool,
    /// The countries it covers (ISO codes): checked when the place's country is known.
    pub countries: &'static [&'static str],
    pub run: fn(&Ctx) -> Result<Vec<Obs>, String>,
}

/// Every adapter, in order.
pub const ADAPTERS: &[Adapter] = &[
    Adapter { name: "usace_nsi", countries: &["US"], covers: |lat, lon| crate::gather::in_us(lat, lon), run: nsi },
    Adapter { name: "fema_usa_structures", countries: &["US"], covers: |lat, lon| crate::gather::in_us(lat, lon), run: fema_structures },
    Adapter { name: "us_state_parcels", countries: &["US"], covers: |lat, lon| PARCEL_LAYERS.iter().any(|l| in_box(lat, lon, l.area)), run: us_state_parcels },
    Adapter { name: "fr_bdnb", countries: &["FR"], covers: |lat, lon| in_box(lat, lon, (41.3, -5.2, 51.1, 9.6)), run: bdnb },
    Adapter { name: "fr_bdtopo", countries: &["FR"], covers: |lat, lon| in_box(lat, lon, (41.3, -5.2, 51.1, 9.6)), run: bdtopo },
    Adapter { name: "nl_bag", countries: &["NL"], covers: |lat, lon| in_box(lat, lon, (50.75, 3.2, 53.7, 7.25)), run: nl_bag },
    Adapter { name: "nl_3dbag", countries: &["NL"], covers: |lat, lon| in_box(lat, lon, (50.75, 3.2, 53.7, 7.25)), run: nl_3dbag },
    Adapter { name: "nl_bgt", countries: &["NL"], covers: |lat, lon| in_box(lat, lon, (50.75, 3.2, 53.7, 7.25)), run: nl_bgt },
    Adapter { name: "nl_cbs", countries: &["NL"], covers: |lat, lon| in_box(lat, lon, (50.75, 3.2, 53.7, 7.25)), run: nl_cbs },
    Adapter { name: "ch_gwr", countries: &["CH", "LI"], covers: |lat, lon| in_box(lat, lon, (45.8, 5.9, 47.9, 10.6)), run: ch_gwr },
    Adapter { name: "gb_census", countries: &["GB"], covers: |lat, lon| in_box(lat, lon, (49.9, -6.4, 55.9, 1.8)), run: gb_census },
    Adapter { name: "fi_paavo", countries: &["FI"], covers: |lat, lon| in_box(lat, lon, (59.7, 19.0, 70.1, 31.6)), run: fi_paavo },
    Adapter { name: "ca_census", countries: &["CA"], covers: |lat, lon| lat > 41.6 && lon < -52.0 && lon > -141.1 && !crate::gather::in_us(lat, lon), run: ca_census },
    Adapter { name: "au_census", countries: &["AU"], covers: |lat, lon| in_box(lat, lon, (-44.0, 112.0, -10.0, 154.0)), run: au_census },
];

/// Run every adapter that covers the square: the observations, and one note per adapter (`name`, ok, detail).
pub fn run_all(ctx: &Ctx) -> (Vec<Obs>, Vec<(&'static str, bool, String)>) {
    let mut obs = Vec::new();
    let mut notes = Vec::new();
    let applies = |a: &Adapter| if ctx.country.is_empty() { (a.covers)(ctx.lat, ctx.lon) } else { a.countries.contains(&ctx.country) && (a.covers)(ctx.lat, ctx.lon) };
    for a in ADAPTERS.iter().filter(|a| applies(a)) {
        match (a.run)(ctx) {
            Ok(v) => {
                notes.push((a.name, true, format!("{} observations", v.len())));
                obs.extend(v);
            }
            Err(e) => notes.push((a.name, false, e)),
        }
    }
    (obs, notes)
}

// ------------------------------------------------------------------------------------------------ shapes and frames

/// Parse a GeoJSON geometry in WGS84 into map-metre rings (polygon outer rings) or lines.
fn geojson_parts(g: &crate::json::Json, ctx: &Ctx) -> Vec<Vec<Vec2>> {
    let coords = |v: &crate::json::Json| -> Vec<Vec2> {
        v.as_arr()
            .map(|a| a.iter().filter_map(|p| Some(ctx.local(p.as_arr()?.get(1)?.as_f64()?, p.as_arr()?.first()?.as_f64()?))).collect())
            .unwrap_or_default()
    };
    let Some(c) = g.get("coordinates") else { return Vec::new() };
    match g.get("type").and_then(|t| t.as_str()) {
        Some("Polygon") => c.as_arr().and_then(|r| r.first()).map(|r| vec![coords(r)]).unwrap_or_default(),
        Some("MultiPolygon") => c.as_arr().map(|ps| ps.iter().filter_map(|p| p.as_arr()?.first().map(coords)).collect()).unwrap_or_default(),
        Some("LineString") => vec![coords(c)],
        Some("MultiLineString") => c.as_arr().map(|ls| ls.iter().map(coords).collect()).unwrap_or_default(),
        Some("Point") => c.as_arr().and_then(|p| Some(vec![vec![ctx.local(p.get(1)?.as_f64()?, p.first()?.as_f64()?)]])).unwrap_or_default(),
        _ => Vec::new(),
    }
}

fn centroid(p: &[Vec2]) -> Option<Vec2> {
    (!p.is_empty()).then(|| {
        let k = p.len() as f32;
        Vec2::new(p.iter().map(|v| v.x).sum::<f32>() / k, p.iter().map(|v| v.y).sum::<f32>() / k)
    })
}

/// An affine map from a national grid (metres) to map metres, fitted on the square's corners: over 300 m every
/// conformal grid is affine to well under a centimetre.
struct Grid {
    x0: f64,
    y0: f64,
    inv: [f64; 4],
}

impl Grid {
    fn new(ctx: &Ctx, fwd: fn(f64, f64) -> (f64, f64)) -> Grid {
        let s = ctx.proj.size;
        let p = |x: f64, y: f64| {
            let (la, lo) = ctx.proj.unproject(x, y);
            fwd(la, lo)
        };
        let (o, ex, ny) = (p(0.0, 0.0), p(s, 0.0), p(0.0, s));
        let (a, c) = ((ex.0 - o.0) / s, (ex.1 - o.1) / s);
        let (b, d) = ((ny.0 - o.0) / s, (ny.1 - o.1) / s);
        let det = a * d - b * c;
        Grid { x0: o.0, y0: o.1, inv: [d / det, -b / det, -c / det, a / det] }
    }
    fn local(&self, gx: f64, gy: f64) -> Vec2 {
        let (dx, dy) = (gx - self.x0, gy - self.y0);
        Vec2::new((self.inv[0] * dx + self.inv[1] * dy) as f32, (self.inv[2] * dx + self.inv[3] * dy) as f32)
    }
    /// The square's corners in grid metres: (xmin, ymin, xmax, ymax).
    fn bbox(ctx: &Ctx, fwd: fn(f64, f64) -> (f64, f64)) -> (f64, f64, f64, f64) {
        let s = ctx.proj.size;
        let pts: Vec<(f64, f64)> = [(0.0, 0.0), (s, 0.0), (0.0, s), (s, s)].iter().map(|&(x, y)| {
            let (la, lo) = ctx.proj.unproject(x, y);
            fwd(la, lo)
        }).collect();
        let f = |k: usize, mx: bool| pts.iter().map(|p| if k == 0 { p.0 } else { p.1 }).fold(if mx { f64::MIN } else { f64::MAX }, |a, b| if mx { a.max(b) } else { a.min(b) });
        (f(0, false), f(1, false), f(0, true), f(1, true))
    }
}

/// France: Lambert-93 (EPSG:2154).
pub fn lambert93(lat: f64, lon: f64) -> (f64, f64) {
    let (a, e) = (6378137.0f64, 0.0818191910428158f64);
    let (lon0, lat0, p1, p2) = (3f64.to_radians(), 46.5f64.to_radians(), 44f64.to_radians(), 49f64.to_radians());
    let m = |p: f64| p.cos() / (1.0 - e * e * p.sin().powi(2)).sqrt();
    let t = |p: f64| (std::f64::consts::FRAC_PI_4 - p / 2.0).tan() / ((1.0 - e * p.sin()) / (1.0 + e * p.sin())).powf(e / 2.0);
    let n = (m(p1).ln() - m(p2).ln()) / (t(p1).ln() - t(p2).ln());
    let f = m(p1) / (n * t(p1).powf(n));
    let r0 = a * f * t(lat0).powf(n);
    let r = a * f * t(lat.to_radians()).powf(n);
    let th = n * (lon.to_radians() - lon0);
    (700000.0 + r * th.sin(), 6600000.0 + r0 - r * th.cos())
}

/// The Netherlands: Rijksdriehoek (EPSG:28992), the Kadaster's polynomial approximation (decimetre accuracy).
pub fn rd(lat: f64, lon: f64) -> (f64, f64) {
    let dp = 0.36 * (lat - 52.155_174_40);
    let dl = 0.36 * (lon - 5.387_206_21);
    let x = 155000.0 + 190094.945 * dl - 11832.228 * dp * dl - 114.221 * dp * dp * dl - 32.391 * dl.powi(3) - 0.705 * dp - 2.340 * dp.powi(3) * dl - 0.608 * dp * dl.powi(3) - 0.008 * dl * dl
        + 0.148 * dp * dp * dl.powi(3);
    let y = 463000.0 + 309056.544 * dp + 3638.893 * dl * dl + 73.077 * dp * dp - 157.984 * dp * dl * dl + 59.788 * dp.powi(3) + 0.433 * dl - 6.439 * dp * dp * dl * dl - 0.032 * dp * dl
        + 0.092 * dl.powi(4) - 0.054 * dp * dl.powi(4);
    (x, y)
}

/// Switzerland: LV95 (EPSG:2056), swisstopo's approximate formulas (metre accuracy).
pub fn lv95(lat: f64, lon: f64) -> (f64, f64) {
    let p = (lat * 3600.0 - 169028.66) / 10000.0;
    let l = (lon * 3600.0 - 26782.5) / 10000.0;
    let e = 2600072.37 + 211455.93 * l - 10938.51 * l * p - 0.36 * l * p * p - 44.54 * l.powi(3);
    let n = 1200147.07 + 308807.95 * p + 3745.25 * l * l + 76.63 * p * p - 194.56 * l * l * p + 119.79 * p.powi(3);
    (e, n)
}

fn in_box(lat: f64, lon: f64, b: (f64, f64, f64, f64)) -> bool {
    (b.0..=b.2).contains(&lat) && (b.1..=b.3).contains(&lon)
}

/// A JSON scalar as an observation value (strings quoted; empty strings and nulls skipped).
fn value_of(v: Option<&crate::json::Json>) -> Option<String> {
    match v? {
        crate::json::Json::Str(s) if !s.trim().is_empty() && s != "None" => Some(quoted(s.trim())),
        // Statistics offices code "no figure" as large negatives (CBS -99997, -99995).
        crate::json::Json::Num(n) if n.is_finite() && *n > -99990.0 => Some(if n.fract() == 0.0 { format!("{n:.0}") } else { format!("{n:.2}") }),
        crate::json::Json::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

/// Observations for `fields` (attribute name, property key) of one feature, on its shape.
fn feature_obs(out: &mut Vec<Obs>, props: &crate::json::Json, shape: &Shape, at: Option<Vec2>, fields: &[(&'static str, &str)], source: &'static str) {
    for &(attr, key) in fields {
        if let Some(v) = value_of(props.get(key)) {
            out.push(Obs { at, shape: shape.clone(), attr, value: v, source });
        }
    }
}

/// Every feature of a paged OGC API Features collection (PDOK) in the square.
fn ogc_features(base: &str, ctx: &Ctx, extra: &str) -> Result<Vec<crate::json::Json>, String> {
    let (s, w, n, e) = ctx.bbox();
    let mut url = format!("{base}/items?bbox={w:.6},{s:.6},{e:.6},{n:.6}&f=json&limit=1000{extra}");
    let mut out = Vec::new();
    for _ in 0..30 {
        let j = crate::json::parse(&get(&url, ctx.cache)?)?;
        if let Some(f) = j.get("features").and_then(|f| f.as_arr()) {
            out.extend(f.iter().cloned());
        }
        let next = j.get("links").and_then(|l| l.as_arr()).and_then(|ls| ls.iter().find(|l| l.get("rel").and_then(|r| r.as_str()) == Some("next")).and_then(|l| l.get("href")?.as_str().map(String::from)));
        match next {
            Some(n) => url = n,
            None => break,
        }
    }
    Ok(out)
}

/// The polygon parts and a representative point of a GeoJSON feature, as a building or parcel shape.
fn feature_shape(f: &crate::json::Json, ctx: &Ctx) -> (Shape, Option<Vec2>) {
    let parts = f.get("geometry").map(|g| geojson_parts(g, ctx)).unwrap_or_default();
    let biggest = parts.into_iter().max_by_key(|p| p.len());
    match biggest {
        Some(p) if p.len() >= 3 => {
            let c = centroid(&p);
            (Shape::Polygon(p), c)
        }
        Some(p) => (Shape::None, centroid(&p)),
        None => (Shape::None, None),
    }
}

// ------------------------------------------------------------------------------------------------ United States

/// USACE National Structure Inventory: per structure wall type, foundation, storeys, height, Hazus occupancy (single
/// family by storeys and basement, duplex, multi-unit), dwelling units, floor area; `med_yr_blt` is the census block's
/// median year, recorded as such.
pub fn nsi(ctx: &Ctx) -> Result<Vec<Obs>, String> {
    let (s, w, n, e) = ctx.bbox();
    let url = format!("https://nsi.sec.usace.army.mil/nsiapi/structures?bbox={w:.6},{s:.6},{w:.6},{n:.6},{e:.6},{n:.6},{e:.6},{s:.6},{w:.6},{s:.6}&fmt=fc");
    let j = crate::json::parse(&get(&url, ctx.cache)?)?;
    let mut out = Vec::new();
    for f in j.get("features").and_then(|f| f.as_arr()).unwrap_or(&[]) {
        let (_, at) = feature_shape(f, ctx);
        let Some(p) = f.get("properties") else { continue };
        feature_obs(
            &mut out,
            p,
            &Shape::None,
            at,
            &[
                ("wall_type", "bldgtype"),
                ("foundation", "found_type"),
                ("storeys", "num_story"),
                ("height_m", "bldheight"),
                ("occupancy", "occtype"),
                ("dwellings", "resunits"),
                ("floor_area_sqft", "sqft"),
                ("block_median_year", "med_yr_blt"),
                ("record_basis", "source"),
            ],
            "usace_nsi",
        );
    }
    Ok(out)
}

/// A statewide parcel layer with building fields (ArcGIS): (name, area (s, w, n, e), layer URL, fields).
struct ParcelLayer {
    name: &'static str,
    area: (f64, f64, f64, f64),
    url: &'static str,
    fields: &'static [(&'static str, &'static str)],
}

const PARCEL_LAYERS: &[ParcelLayer] = &[
    ParcelLayer {
        name: "florida_dor_parcels",
        area: (24.4, -87.7, 31.1, -79.8),
        url: "https://services9.arcgis.com/Gh9awoU677aKree0/arcgis/rest/services/Florida_Statewide_Cadastral/FeatureServer/0",
        fields: &[("year_built", "ACT_YR_BLT"), ("effective_year", "EFF_YR_BLT"), ("use_code", "DOR_UC"), ("dwellings", "NO_RES_UNT"), ("buildings_on_lot", "NO_BULDNG"), ("living_area_sqft", "TOT_LVG_AR"), ("lot_sqft", "LND_SQFOOT"), ("construction_class", "CONST_CLAS"), ("extra_features_value", "SPEC_FEAT_")],
    },
    ParcelLayer {
        name: "new_jersey_modiv",
        area: (38.9, -75.6, 41.4, -73.9),
        url: "https://services2.arcgis.com/XVOqAjTOJ5P6ngMu/arcgis/rest/services/Parcels_Composite_NJ_WM/FeatureServer/0",
        fields: &[("year_built", "YR_CONSTR"), ("use_code", "PROP_CLASS"), ("building_desc", "BLDG_DESC"), ("building_class", "BLDG_CLASS"), ("dwellings", "DWELL"), ("lot_acres", "CALC_ACRE")],
    },
    ParcelLayer {
        name: "new_york_parcels",
        area: (40.5, -79.8, 45.1, -71.8),
        url: "https://services6.arcgis.com/EbVsqZ18sv1kVJ3k/arcgis/rest/services/NYS_Tax_Parcels_Public/FeatureServer/1",
        fields: &[("year_built", "YR_BLT"), ("use_code", "PROP_CLASS"), ("style", "BLDG_STYLE_DESC"), ("living_area_sqft", "SQFT_LIVING"), ("bedrooms", "NBR_BEDROOMS"), ("heat", "HEAT_TYPE_DESC"), ("fuel", "FUEL_TYPE_DESC"), ("lot_front_ft", "FRONT"), ("lot_depth_ft", "DEPTH")],
    },
    ParcelLayer {
        name: "connecticut_cama",
        area: (40.9, -73.8, 42.1, -71.7),
        url: "https://services3.arcgis.com/3FL1kr7L4LvwA2Kb/arcgis/rest/services/Connecticut_CAMA_and_Parcel_Layer_2025/FeatureServer/0",
        fields: &[("year_built", "AYB"), ("effective_year", "EYB"), ("style", "Model"), ("use", "State_Use_Description"), ("living_area_sqft", "Living_Area"), ("occupancy", "Occupancy"), ("lot_acres", "Land_Acres")],
    },
    ParcelLayer {
        name: "north_carolina_parcels",
        area: (33.8, -84.4, 36.6, -75.4),
        url: "https://services.nconemap.gov/secure/rest/services/NC1Map_Parcels/MapServer/1",
        fields: &[("year_built", "structyear"), ("use", "parusedesc"), ("structure", "struct"), ("lot_acres", "gisacres")],
    },
];

/// Every feature of an ArcGIS layer in the square with its polygon (WGS84), as GeoJSON features.
fn arcgis_geojson(layer: &str, fields: &str, ctx: &Ctx) -> Result<Vec<crate::json::Json>, String> {
    let (s, w, n, e) = ctx.bbox();
    let mut out = Vec::new();
    let mut offset = 0;
    for _ in 0..20 {
        let url = format!(
            "{layer}/query?where=1%3D1&geometry={}&geometryType=esriGeometryEnvelope&inSR=4326&spatialRel=esriSpatialRelIntersects&outFields={}&returnGeometry=true&outSR=4326&resultOffset={offset}&resultRecordCount=1000&f=geojson",
            enc(&format!("{w:.6},{s:.6},{e:.6},{n:.6}")),
            enc(fields)
        );
        let j = crate::json::parse(&get(&url, ctx.cache)?)?;
        if let Some(err) = j.get("error") {
            return Err(format!("{layer}: {err:?}"));
        }
        let f = j.get("features").and_then(|f| f.as_arr()).map(|a| a.to_vec()).unwrap_or_default();
        let k = f.len();
        out.extend(f);
        let more = j.get("exceededTransferLimit") == Some(&crate::json::Json::Bool(true)) || j.get("properties").and_then(|p| p.get("exceededTransferLimit")) == Some(&crate::json::Json::Bool(true));
        if k == 0 || !more {
            break;
        }
        offset += k;
    }
    Ok(out)
}

/// Statewide parcels with building fields (see `PARCEL_LAYERS`): observations on the parcel polygon (a home is matched
/// when its centre is inside). Owner fields are never requested.
pub fn us_state_parcels(ctx: &Ctx) -> Result<Vec<Obs>, String> {
    let mut out = Vec::new();
    let mut tried = Vec::new();
    for l in PARCEL_LAYERS.iter().filter(|l| in_box(ctx.lat, ctx.lon, l.area)) {
        let fields: Vec<&str> = l.fields.iter().map(|f| f.1).collect();
        match arcgis_geojson(l.url, &fields.join(","), ctx) {
            Ok(fs) => {
                for f in fs {
                    let (shape, at) = feature_shape(&f, ctx);
                    if let Some(p) = f.get("properties") {
                        feature_obs(&mut out, p, &shape, at, l.fields, l.name);
                    }
                }
            }
            Err(e) => tried.push(e),
        }
    }
    if out.is_empty() && !tried.is_empty() {
        return Err(tried.join("; "));
    }
    Ok(out)
}

// ------------------------------------------------------------------------------------------------ France

/// BDNB (Base de données nationale des bâtiments, open API): year built, wall and roof materials, storeys, dwellings,
/// use, mean height, per building group.
pub fn bdnb(ctx: &Ctx) -> Result<Vec<Obs>, String> {
    let (x0, y0, x1, y1) = Grid::bbox(ctx, lambert93);
    let grid = Grid::new(ctx, lambert93);
    let mut out = Vec::new();
    let mut offset = 0;
    for _ in 0..20 {
        let url = format!(
            "https://api.bdnb.io/v1/bdnb/donnees/batiment_groupe_complet/bbox?xmin={x0:.0}&ymin={y0:.0}&xmax={x1:.0}&ymax={y1:.0}&limit=500&offset={offset}&select=annee_construction,mat_mur_txt,mat_toit_txt,nb_niveau,nb_log,usage_niveau_1_txt,hauteur_mean,surface_emprise_sol,geom_groupe"
        );
        let j = crate::json::parse(&get(&url, ctx.cache)?)?;
        let rows = j.as_arr().map(|a| a.to_vec()).unwrap_or_default();
        let k = rows.len();
        for r in rows {
            // The group's outline is Lambert-93 GeoJSON.
            let ring: Vec<Vec2> = r
                .get("geom_groupe")
                .and_then(|g| g.get("coordinates"))
                .and_then(|c| c.as_arr()?.first()?.as_arr()?.first()?.as_arr().map(|r| r.to_vec()))
                .map(|pts| pts.iter().filter_map(|p| Some(grid.local(p.as_arr()?.first()?.as_f64()?, p.as_arr()?.get(1)?.as_f64()?))).collect())
                .unwrap_or_default();
            let at = centroid(&ring);
            let shape = if ring.len() >= 3 { Shape::Polygon(ring) } else { Shape::None };
            feature_obs(
                &mut out,
                &r,
                &shape,
                at,
                &[("year_built", "annee_construction"), ("wall_material", "mat_mur_txt"), ("roof_material", "mat_toit_txt"), ("storeys", "nb_niveau"), ("dwellings", "nb_log"), ("use", "usage_niveau_1_txt"), ("height_m", "hauteur_mean")],
                "fr_bdnb",
            );
        }
        if k < 500 {
            break;
        }
        offset += k;
    }
    Ok(out)
}

/// IGN BD TOPO buildings (WFS): use, storeys, dwellings, wall and roof material codes, height, date first seen.
pub fn bdtopo(ctx: &Ctx) -> Result<Vec<Obs>, String> {
    let (s, w, n, e) = ctx.bbox();
    let url = format!(
        "https://data.geopf.fr/wfs/ows?SERVICE=WFS&VERSION=2.0.0&REQUEST=GetFeature&TYPENAMES=BDTOPO_V3:batiment&BBOX={s:.6},{w:.6},{n:.6},{e:.6},urn:ogc:def:crs:EPSG::4326&outputFormat=application/json&COUNT=5000"
    );
    let j = crate::json::parse(&get(&url, ctx.cache)?)?;
    let mut out = Vec::new();
    for f in j.get("features").and_then(|f| f.as_arr()).unwrap_or(&[]) {
        let (shape, at) = feature_shape(f, ctx);
        if let Some(p) = f.get("properties") {
            feature_obs(
                &mut out,
                p,
                &shape,
                at,
                &[("use", "usage_1"), ("nature", "nature"), ("storeys", "nombre_d_etages"), ("dwellings", "nombre_de_logements"), ("wall_material_code", "materiaux_des_murs"), ("roof_material_code", "materiaux_de_la_toiture"), ("first_seen", "date_d_apparition"), ("height_m", "hauteur")],
                "fr_bdtopo",
            );
        }
    }
    Ok(out)
}

// ------------------------------------------------------------------------------------------------ Netherlands

/// BAG buildings (PDOK): year built, use, dwelling count.
pub fn nl_bag(ctx: &Ctx) -> Result<Vec<Obs>, String> {
    let mut out = Vec::new();
    for f in ogc_features("https://api.pdok.nl/kadaster/bag/ogc/v2/collections/pand", ctx, "")? {
        let (shape, at) = feature_shape(&f, ctx);
        if let Some(p) = f.get("properties") {
            if p.get("status").and_then(|s| s.as_str()).is_some_and(|s| s.contains("gesloopt") || s.contains("niet gerealiseerd")) {
                continue;
            }
            feature_obs(&mut out, p, &shape, at, &[("year_built", "bouwjaar"), ("use", "gebruiksdoel"), ("dwellings", "aantal_verblijfsobjecten")], "nl_bag");
        }
    }
    Ok(out)
}

/// 3D BAG: roof type, roof heights, ground height, party-wall area, flat and sloped roof areas, storeys estimate.
pub fn nl_3dbag(ctx: &Ctx) -> Result<Vec<Obs>, String> {
    let (x0, y0, x1, y1) = Grid::bbox(ctx, rd);
    let grid = Grid::new(ctx, rd);
    let mut url = format!("https://api.3dbag.nl/collections/pand/items?bbox={x0:.0},{y0:.0},{x1:.0},{y1:.0}&limit=100");
    let mut out = Vec::new();
    for _ in 0..40 {
        let j = crate::json::parse(&get(&url, ctx.cache)?)?;
        for f in j.get("features").and_then(|f| f.as_arr()).unwrap_or(&[]) {
            // CityJSON feature: vertices are integers with the collection's transform.
            let (sc, tr) = (j.get("metadata").and_then(|m| m.get("transform")).or_else(|| j.get("transform")), ());
            let _ = tr;
            let scale = sc.and_then(|t| t.get("scale")).and_then(|s| s.as_arr()).map(|a| a.iter().filter_map(|v| v.as_f64()).collect::<Vec<_>>()).unwrap_or(vec![1.0, 1.0, 1.0]);
            let trans = sc.and_then(|t| t.get("translate")).and_then(|s| s.as_arr()).map(|a| a.iter().filter_map(|v| v.as_f64()).collect::<Vec<_>>()).unwrap_or(vec![0.0, 0.0, 0.0]);
            let verts: Vec<Vec2> = f
                .get("vertices")
                .and_then(|v| v.as_arr())
                .map(|vs| {
                    vs.iter()
                        .filter_map(|v| {
                            let a = v.as_arr()?;
                            Some(grid.local(a.first()?.as_f64()? * scale[0] + trans[0], a.get(1)?.as_f64()? * scale[1] + trans[1]))
                        })
                        .collect()
                })
                .unwrap_or_default();
            let at = centroid(&verts);
            let Some(crate::json::Json::Obj(objs)) = f.get("CityObjects") else { continue };
            for (_, o) in objs.iter().filter(|(_, o)| o.get("type").and_then(|t| t.as_str()) == Some("Building")) {
                if let Some(a) = o.get("attributes") {
                    feature_obs(
                        &mut out,
                        a,
                        &Shape::None,
                        at,
                        &[
                            ("roof_type", "b3_dak_type"),
                            ("roof_max_m", "b3_h_dak_max"),
                            ("roof_min_m", "b3_h_dak_min"),
                            ("roof_70p_m", "b3_h_dak_70p"),
                            ("ground_m", "b3_h_maaiveld"),
                            ("party_wall_m2", "b3_opp_scheidingsmuur"),
                            ("roof_flat_m2", "b3_opp_dak_plat"),
                            ("roof_sloped_m2", "b3_opp_dak_schuin"),
                            ("storeys", "b3_bouwlagen"),
                            ("year_built", "oorspronkelijkbouwjaar"),
                        ],
                        "nl_3dbag",
                    );
                }
            }
        }
        let next = j.get("links").and_then(|l| l.as_arr()).and_then(|ls| ls.iter().find(|l| l.get("rel").and_then(|r| r.as_str()) == Some("next")).and_then(|l| l.get("href")?.as_str().map(String::from)));
        match next {
            Some(n) => url = n,
            None => break,
        }
    }
    Ok(out)
}

/// BGT boundaries: fences, walls and hedges as lines (`boundary_line`, valued by type).
pub fn nl_bgt(ctx: &Ctx) -> Result<Vec<Obs>, String> {
    let mut out = Vec::new();
    for (coll, kind_key, default) in [("overigescheiding", "plus_type", "fence"), ("scheiding_lijn", "type", "wall"), ("vegetatieobject_lijn", "type", "hedge")] {
        for f in ogc_features(&format!("https://api.pdok.nl/lv/bgt/ogc/v1/collections/{coll}"), ctx, "")? {
            let Some(p) = f.get("properties") else { continue };
            // Current records only (a superseded one has an end of registration).
            if p.get("eind_registratie").is_some_and(|v| *v != crate::json::Json::Null) {
                continue;
            }
            let kind = p.get(kind_key).and_then(|v| v.as_str()).filter(|s| !s.is_empty() && *s != "niet-bgt").unwrap_or(default).to_string();
            if coll == "vegetatieobject_lijn" && !kind.contains("haag") && kind != "hedge" {
                continue;
            }
            for line in f.get("geometry").map(|g| geojson_parts(g, ctx)).unwrap_or_default() {
                if line.len() >= 2 {
                    out.push(Obs { at: centroid(&line), shape: Shape::Line(line), attr: "boundary_line", value: quoted(&kind), source: "nl_bgt" });
                }
            }
        }
    }
    Ok(out)
}

/// CBS neighbourhood figures (place): density, house shares, tenure, build year class, income, home value.
pub fn nl_cbs(ctx: &Ctx) -> Result<Vec<Obs>, String> {
    let (lat, lon) = (ctx.lat, ctx.lon);
    let url = format!("https://api.pdok.nl/cbs/wijken-en-buurten-2023/ogc/v1/collections/buurten/items?bbox={:.6},{:.6},{:.6},{:.6}&f=json&limit=1", lon, lat, lon + 1e-5, lat + 1e-5);
    let j = crate::json::parse(&get(&url, ctx.cache)?)?;
    let f = j.get("features").and_then(|f| f.as_arr()).and_then(|a| a.first()).ok_or("no neighbourhood")?;
    let mut out = Vec::new();
    if let Some(p) = f.get("properties") {
        feature_obs(
            &mut out,
            p,
            &Shape::None,
            None,
            &[
                ("density_per_km2", "bevolkingsdichtheid_inwoners_per_km2"),
                ("single_family_pct", "percentage_eengezinswoning"),
                ("multi_family_pct", "percentage_meergezinswoning"),
                ("owner_pct", "percentage_koopwoningen"),
                ("rent_pct", "percentage_huurwoningen"),
                ("built_from_2000_pct", "percentage_bouwjaarklasse_vanaf_2000"),
                ("income_per_resident", "gemiddeld_inkomen_per_inwoner"),
                ("home_value_k_eur", "gemiddelde_woningwaarde"),
                ("address_density", "omgevingsadressendichtheid"),
            ],
            "nl_cbs",
        );
    }
    Ok(out)
}

// ------------------------------------------------------------------------------------------------ Switzerland

/// The federal building and dwelling register (GWR): year built, period, category, class (single / two / multi
/// dwelling), storeys, dwellings, footprint, heating.
pub fn ch_gwr(ctx: &Ctx) -> Result<Vec<Obs>, String> {
    let (x0, y0, x1, y1) = Grid::bbox(ctx, lv95);
    let grid = Grid::new(ctx, lv95);
    let mut out = Vec::new();
    let mut offset = 0;
    for _ in 0..20 {
        let url = format!(
            "https://api3.geo.admin.ch/rest/services/ech/MapServer/identify?geometryType=esriGeometryEnvelope&geometry={x0:.0},{y0:.0},{x1:.0},{y1:.0}&sr=2056&layers=all:ch.bfs.gebaeude_wohnungs_register&tolerance=0&returnGeometry=false&limit=200&offset={offset}"
        );
        let j = crate::json::parse(&get(&url, ctx.cache)?)?;
        let rows = j.get("results").and_then(|r| r.as_arr()).map(|a| a.to_vec()).unwrap_or_default();
        let k = rows.len();
        for r in rows {
            let Some(a) = r.get("attributes") else { continue };
            let at = match (a.get("gkode").and_then(|v| v.as_f64()), a.get("gkodn").and_then(|v| v.as_f64())) {
                (Some(e), Some(n)) => Some(grid.local(e, n)),
                _ => None,
            };
            feature_obs(
                &mut out,
                a,
                &Shape::None,
                at,
                &[("year_built", "gbauj"), ("period_code", "gbaup"), ("category_code", "gkat"), ("class_code", "gklas"), ("storeys", "gastw"), ("dwellings", "ganzwhg"), ("footprint_m2", "garea"), ("heating_code", "gwaerzh1"), ("heating_energy_code", "genh1")],
                "ch_gwr",
            );
        }
        if k < 200 {
            break;
        }
        offset += k;
    }
    Ok(out)
}

// ------------------------------------------------------------------------------------------------ Britain, Finland

/// Census 2021 for the output areas under the square (England and Wales): postcodes.io gives the output area round
/// each point of a 3 x 3 grid over the square, Nomis the tables for all of them, summed: accommodation type and tenure.
pub fn gb_census(ctx: &Ctx) -> Result<Vec<Obs>, String> {
    let mut oas: Vec<String> = Vec::new();
    let s = ctx.proj.size;
    for i in 0..3 {
        for j in 0..3 {
            let (la, lo) = ctx.proj.unproject(s * (0.17 + 0.33 * i as f64), s * (0.17 + 0.33 * j as f64));
            let Ok(t) = get(&format!("https://api.postcodes.io/postcodes?lon={lo:.6}&lat={la:.6}&limit=1&radius=200"), ctx.cache) else { continue };
            let Ok(pc) = crate::json::parse(&t) else { continue };
            if let Some(oa) = pc.get("result").and_then(|r| r.as_arr()).and_then(|a| a.first()).and_then(|r| r.get("codes")).and_then(|c| c.get("oa21")).and_then(|v| v.as_str()) {
                if !oas.iter().any(|o| o == oa) {
                    oas.push(oa.to_string());
                }
            }
        }
    }
    if oas.is_empty() {
        return Err("no output area under the square".into());
    }
    let mut out = vec![Obs { at: None, shape: Shape::None, attr: "output_areas", value: quoted(&oas.join(" ")), source: "gb_census" }];
    for (table, prefix) in [("NM_2062_1", "accommodation"), ("NM_2072_1", "tenure")] {
        let url = format!("https://www.nomisweb.co.uk/api/v01/dataset/{table}.data.csv?date=latest&geography={}&measures=20100", oas.join(","));
        let csv = get(&url, ctx.cache)?;
        let mut sums: Vec<(String, f64)> = Vec::new();
        let mut lines = csv.lines();
        let header: Vec<String> = lines.next().unwrap_or("").split(',').map(|h| h.trim_matches('"').to_string()).collect();
        let name_col = header.iter().position(|h| h.ends_with("_NAME") && h.starts_with("C2021_"));
        let val_col = header.iter().position(|h| h == "OBS_VALUE");
        let (Some(nc), Some(vc)) = (name_col, val_col) else { continue };
        for l in lines {
            let cells = split_csv(l);
            if let (Some(name), Some(v)) = (cells.get(nc), cells.get(vc).and_then(|v| v.parse::<f64>().ok())) {
                match sums.iter_mut().find(|(n, _)| n == name) {
                    Some(e) => e.1 += v,
                    None => sums.push((name.clone(), v)),
                }
            }
        }
        for (name, v) in sums {
            let attr: &'static str = Box::leak(format!("{prefix}: {name}").into_boxed_str());
            out.push(Obs { at: None, shape: Shape::None, attr, value: format!("{v:.0}"), source: "gb_census" });
        }
    }
    Ok(out)
}

fn split_csv(l: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut q = false;
    for c in l.chars() {
        match c {
            '"' => q = !q,
            ',' if !q => out.push(std::mem::take(&mut cur)),
            c => cur.push(c),
        }
    }
    out.push(cur);
    out
}

/// Statistics Finland Paavo: the postal area's figures (all numeric fields).
pub fn fi_paavo(ctx: &Ctx) -> Result<Vec<Obs>, String> {
    let (lat, lon) = (ctx.lat, ctx.lon);
    let url = format!(
        "https://geo.stat.fi/geoserver/postialue/wfs?service=WFS&version=2.0.0&request=GetFeature&typeNames=postialue:pno_tilasto_2024&outputFormat=application/json&count=1&srsName=EPSG:4326&bbox={:.6},{:.6},{:.6},{:.6},urn:ogc:def:crs:EPSG::4326",
        lat,
        lon,
        lat + 1e-5,
        lon + 1e-5
    );
    let j = crate::json::parse(&get(&url, ctx.cache)?)?;
    let p = j.get("features").and_then(|f| f.as_arr()).and_then(|a| a.first()).and_then(|f| f.get("properties")).ok_or("no postal area")?;
    let mut out = Vec::new();
    if let crate::json::Json::Obj(kv) = p {
        for (k, v) in kv {
            if let Some(val) = value_of(Some(v)) {
                let attr: &'static str = Box::leak(k.clone().into_boxed_str());
                out.push(Obs { at: None, shape: Shape::None, attr, value: val, source: "fi_paavo" });
            }
        }
    }
    Ok(out)
}

// ------------------------------------------------------------------------------------------------ Canada, Australia

/// Census 2021 profile of the point's dissemination area (StatCan boundary service and SDMX API): density, dwelling
/// types, median household income, tenure, period of construction.
pub fn ca_census(ctx: &Ctx) -> Result<Vec<Obs>, String> {
    let q = format!(
        "https://geo.statcan.gc.ca/geo_wa/rest/services/2021/Digital_boundary_files/MapServer/12/query?geometry={:.6},{:.6}&geometryType=esriGeometryPoint&inSR=4326&outFields=DAUID&returnGeometry=false&f=json",
        ctx.lon, ctx.lat
    );
    let j = crate::json::parse(&get(&q, ctx.cache)?)?;
    let da = j.get("features").and_then(|f| f.as_arr()).and_then(|a| a.first()).and_then(|f| f.get("attributes")).and_then(|a| a.get("DAUID")).and_then(|v| v.as_str()).ok_or("no dissemination area")?.to_string();
    let csv = get(&format!("https://api.statcan.gc.ca/census-recensement/profile/sdmx/rest/data/STC_CP,DF_DA/A5.2021S0512{da}.1..?format=csv"), ctx.cache)?;
    const WANT: &[(&str, &str)] = &[
        ("6", "density_per_km2"),
        ("41", "dwellings_total"),
        ("42", "single_detached"),
        ("43", "semi_detached"),
        ("44", "row_house"),
        ("45", "duplex_flat"),
        ("46", "apartment_under_5_storeys"),
        ("47", "apartment_5_plus_storeys"),
        ("229", "median_household_income"),
        ("1401", "owner"),
        ("1402", "renter"),
        ("1427", "built_1960_or_before"),
        ("1428", "built_1961_1980"),
        ("1429", "built_1981_1990"),
        ("1430", "built_1991_2000"),
        ("1431", "built_2001_2005"),
        ("1432", "built_2006_2010"),
        ("1433", "built_2011_2015"),
        ("1434", "built_2016_2021"),
    ];
    let mut lines = csv.lines();
    let h: Vec<&str> = lines.next().unwrap_or("").split(',').collect();
    let col = |n: &str| h.iter().position(|c| *c == n);
    let (Some(ci), Some(si), Some(vi)) = (col("CHARACTERISTIC"), col("STATISTIC"), col("OBS_VALUE")) else { return Err("unexpected StatCan columns".into()) };
    let mut out = vec![Obs { at: None, shape: Shape::None, attr: "dissemination_area", value: quoted(&da), source: "ca_census" }];
    let mut done = std::collections::BTreeSet::new();
    for l in lines {
        let c = split_csv(l);
        let (Some(code), Some(stat), Some(v)) = (c.get(ci), c.get(si), c.get(vi).and_then(|v| v.parse::<f64>().ok())) else { continue };
        if stat != "1" {
            continue;
        }
        if let Some(&(_, attr)) = WANT.iter().find(|(k, _)| k == code) {
            if done.insert(attr) {
                out.push(Obs { at: None, shape: Shape::None, attr, value: format!("{v}"), source: "ca_census" });
            }
        }
    }
    Ok(out)
}

/// Census 2021 for the point's SA2 (ABS boundary service and Data API): dwelling structure (G36) and tenure (G37).
pub fn au_census(ctx: &Ctx) -> Result<Vec<Obs>, String> {
    let q = format!(
        "https://geo.abs.gov.au/arcgis/rest/services/ASGS2021/SA1/MapServer/0/query?geometry={:.6},{:.6}&geometryType=esriGeometryPoint&inSR=4326&outFields=sa1_code_2021,sa2_code_2021&returnGeometry=false&f=json",
        ctx.lon, ctx.lat
    );
    let j = crate::json::parse(&get(&q, ctx.cache)?)?;
    let a = j.get("features").and_then(|f| f.as_arr()).and_then(|a| a.first()).and_then(|f| f.get("attributes")).ok_or("no SA2")?;
    let sa2 = a.get("sa2_code_2021").and_then(|v| v.as_str()).ok_or("no SA2 code")?.to_string();
    let mut out = vec![Obs { at: None, shape: Shape::None, attr: "sa2", value: quoted(&sa2), source: "au_census" }];
    for (table, prefix) in [("C21_G36_SA2", "dwelling"), ("C21_G37_SA2", "tenure")] {
        let Ok(csv) = get(&format!("https://data.api.abs.gov.au/rest/data/{table}/..{sa2}.SA2.?format=csvfilewithlabels"), ctx.cache) else { continue };
        let mut lines = csv.lines();
        let h = split_csv(lines.next().unwrap_or(""));
        // The first labelled dimension (column 5) names the row; tenure tables cross tenure with dwelling structure.
        let Some(vi) = h.iter().position(|c| c == "OBS_VALUE") else { continue };
        for l in lines {
            let c = split_csv(l);
            let label = c.get(5).cloned().unwrap_or_default();
            let second = if table == "C21_G37_SA2" { c.get(7).cloned().unwrap_or_default() } else { String::new() };
            if table == "C21_G37_SA2" && !second.starts_with("Total") {
                continue;
            }
            if let Some(v) = c.get(vi).and_then(|v| v.parse::<f64>().ok()) {
                let attr: &'static str = Box::leak(format!("{prefix}: {label}").into_boxed_str());
                out.push(Obs { at: None, shape: Shape::None, attr, value: format!("{v:.0}"), source: "au_census" });
            }
        }
    }
    Ok(out)
}
