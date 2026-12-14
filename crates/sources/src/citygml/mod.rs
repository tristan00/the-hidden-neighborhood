//! LoD2 building models: CityGML 1.0/2.0 (the German Laender, swissBUILDINGS3D) and CityJSON
//! (3D BAG), from grid tiles, a regional ZIP, STAC items, a box request or API pages (`access`).
//! Each bldg:Building and bldg:BuildingPart becomes a record whose fields are its properties (see
//! read_gml, read_json) plus what its boundary surfaces measure, in map coordinates:
//! - `object` (Building, BuildingPart), `object_id` (gml:id or object key), `building` (a part's
//!   building);
//! - `measured_height`: the highest roof point above the ground (the lowest point of the ground
//!   surfaces, else of the walls); `measured_eave_height`: the lowest roof point above it;
//! - `measured_roof_shape`: "flat" when every roof face slopes at most defs citygml.toml
//!   flat_slope_deg (otherwise nothing: a shape is never guessed from the faces);
//! and its geometry is its footprint (ground surfaces, else the outline of its roof). A building
//! made of parts measures over its own and its parts' surfaces. Each RoofSurface is a record of
//! its own (`object` RoofSurface, `object_id`, `building`, `slope_deg`, `aspect_deg` (compass
//! bearing it looks down to), `z_min`, `z_max` above the ground of its building or part), its
//! geometry its outline. Records become claims through the manifest's rules (building,
//! building_part, roof_face).
//! Coordinates go to the map through sources_core::reproject (PROJ, EPSG codes: PROJ picks the
//! datum shift a national system needs, e.g. LV95 to WGS 84).

pub mod access;
pub mod measure;
pub mod model;
pub mod read_gml;
pub mod read_json;
pub mod scan;

use anyhow::{bail, Context, Result};
use map::claims::{Claim, Geom};
use map::proj::Proj;
use model::{meets, Kind, Model, Surface};
use serde::Deserialize;
use serde_json::Value;
use sources_core::manifest::Manifest;
use sources_core::reproject::{self, Runner};
use sources_core::{net, zip, Got};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::sync::Mutex;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Params {
    /// citygml or cityjson
    pub format: String,
    /// grid, archive, stac, box or pages (access.rs)
    pub access: String,
    /// the file, archive, items or request template (access.rs names its values)
    pub url: String,
    /// the EPSG code of the models' x/y (posList order: easting first)
    pub crs: u32,
    /// grid: the tile size in metres, and the corner of one tile (tiles start at whole multiples
    /// of the size from it)
    #[serde(default)]
    pub grid_m: Option<f64>,
    #[serde(default)]
    pub grid_origin: [f64; 2],
    /// the ZIP members to read (a pattern of `claims::matches`, filled per tile like `url`)
    #[serde(default)]
    pub member: Option<String>,
    /// stac: the asset keys to read (a pattern)
    #[serde(default)]
    pub asset: Option<String>,
    /// cityjson: the level of detail of the geometry read ("2.2")
    #[serde(default)]
    pub lod: Option<String>,
    /// stac, pages: pages read at most (more is an error, not a silent cut)
    #[serde(default)]
    pub max_pages: usize,
    /// seconds a file may take to arrive, when longer than defs net.toml allows (whole tiles run
    /// to a few hundred MB)
    #[serde(default)]
    pub answer_s: Option<u64>,
    pub reproject: Runner,
}

/// how models are read and measured (`defs/citygml.toml`)
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    flat_slope_deg: f64,
    read_chunk_bytes: usize,
}

static D: std::sync::OnceLock<Def> = std::sync::OnceLock::new();
fn def() -> &'static Def {
    map::defs::once(&D, "citygml")
}

/// the models in one answer (a document, or the members of an archive) that reach `native`
fn read_body(p: &Params, b: access::Body, native: &[f64; 4], out: &Mutex<Vec<Model>>) -> Result<()> {
    if b.bytes.is_empty() {
        return Ok(());
    }
    if zip::is_zip(&b.bytes) {
        let pat = b.member.as_deref().context("the answer is a ZIP and the manifest names no member")?;
        let src = zip::Source::Bytes(&b.bytes);
        let ms: Vec<zip::Member> = zip::members(&src)?.into_iter().filter(|m| map::claims::matches(Some(&m.name), pat)).collect();
        if ms.is_empty() {
            bail!("the archive holds no member {pat}");
        }
        for m in ms {
            read_doc(p, zip::member_reader(&b.bytes, &m)?, native, out).with_context(|| m.name.clone())?;
        }
        return Ok(());
    }
    read_doc(p, &b.bytes[..], native, out)
}

fn read_doc(p: &Params, mut r: impl Read, native: &[f64; 4], out: &Mutex<Vec<Model>>) -> Result<()> {
    let mut got = vec![];
    match p.format.as_str() {
        "citygml" => scan::members(r, def().read_chunk_bytes, &mut |mem| {
            if mem.bbox.is_some_and(|b| meets(&b, native)) {
                read_gml::models(&crate::gml::xml::parse(&mem.doc)?, &mut got)?;
            }
            Ok(())
        })?,
        "cityjson" => {
            let mut v = vec![];
            r.read_to_end(&mut v)?;
            let j: Value = serde_json::from_slice(&v).with_context(|| format!("not JSON: {}", net::excerpt(&v)))?;
            read_json::models(&j, p.lod.as_deref().context("cityjson needs lod")?, &mut got)?;
        }
        f => bail!("format {f} is not citygml or cityjson"),
    }
    out.lock().unwrap_or_else(|e| e.into_inner()).extend(got);
    Ok(())
}

/// buildings (with their parts) that reach the box, each once
fn select(models: Vec<Model>, native: &[f64; 4]) -> Vec<Model> {
    let mut seen = BTreeSet::new();
    let models: Vec<Model> = models.into_iter().filter(|m| seen.insert(m.id.clone())).collect();
    let reach: BTreeSet<&str> = models.iter().filter(|m| m.bbox().is_some_and(|b| meets(&b, native))).map(|m| m.parent.as_deref().unwrap_or(&m.id)).collect();
    let keep: BTreeSet<String> = reach.into_iter().map(String::from).collect();
    models.into_iter().filter(|m| keep.contains(m.parent.as_deref().unwrap_or(&m.id))).collect()
}

fn num(v: f64) -> Value {
    Value::from(v)
}

/// the records of the models (already in map coordinates) and their geometries
fn records<'a>(models: &'a [Model], flat_deg: f64) -> Vec<(BTreeMap<String, Value>, geo::MultiPolygon)> {
    let mut kids: BTreeMap<&'a str, Vec<&'a Model>> = BTreeMap::new();
    for m in models {
        if let Some(pa) = &m.parent {
            kids.entry(pa.as_str()).or_default().push(m);
        }
    }
    let surfaces = |m: &'a Model| -> Vec<&'a Surface> { m.surfaces.iter().chain(kids.get(m.id.as_str()).into_iter().flatten().flat_map(|k| k.surfaces.iter())).collect() };
    let grounds: BTreeMap<&str, Option<f64>> = models.iter().map(|m| (m.id.as_str(), measure::ground(&surfaces(m)))).collect();
    let mut out = vec![];
    for m in models {
        let ss = surfaces(m);
        let ground = grounds[m.id.as_str()].or_else(|| m.parent.as_deref().and_then(|pa| grounds.get(pa).copied().flatten()));
        let mut f = m.fields.clone();
        f.insert("object".into(), Value::from(m.object.clone()));
        f.insert("object_id".into(), Value::from(m.id.clone()));
        if let Some(pa) = &m.parent {
            f.insert("building".into(), Value::from(pa.clone()));
        }
        if let (Some(g), Some((top, low))) = (ground, measure::roof_span(&ss)) {
            if top >= g {
                f.insert("measured_height".into(), num(top - g));
                f.insert("measured_eave_height".into(), num(low - g));
            }
        }
        let faces: Vec<measure::Face> = ss.iter().filter(|s| s.kind == Kind::Roof).filter_map(|s| measure::face(s)).collect();
        if !faces.is_empty() && faces.iter().all(|x| x.slope_deg <= flat_deg) {
            f.insert("measured_roof_shape".into(), Value::from("flat"));
        }
        out.push((f, measure::footprint(&ss)));
        for (k, s) in m.surfaces.iter().enumerate().filter(|(_, s)| s.kind == Kind::Roof) {
            let Some(x) = measure::face(s) else { continue };
            let mut r = BTreeMap::new();
            r.insert("object".into(), Value::from("RoofSurface"));
            r.insert("object_id".into(), Value::from(s.id.clone().unwrap_or_else(|| format!("{}#{k}", m.id))));
            r.insert("building".into(), Value::from(m.id.clone()));
            r.insert("slope_deg".into(), num(x.slope_deg));
            if let Some(a) = x.aspect_deg {
                r.insert("aspect_deg".into(), num(a));
            }
            if let Some(g) = ground {
                r.insert("z_min".into(), num(x.z_min - g));
                r.insert("z_max".into(), num(x.z_max - g));
            }
            out.push((r, x.area));
        }
    }
    out
}

pub fn fetch(m: &Manifest, proj: &Proj, half: f64) -> Result<Got> {
    let p: Params = serde_json::from_value(m.params.clone()).with_context(|| format!("{} params", m.id))?;
    let degrees = proj.bbox(half);
    let b = reproject::bboxes_to(&p.reproject, &[degrees], p.crs)?[0];
    let place = access::Place { native: [b.0, b.1, b.2, b.3], degrees };
    let cache = net::cache_root().join(&m.id);
    let got: Mutex<Vec<Model>> = Mutex::new(vec![]);
    let hit = access::bodies(&p, &place, &cache, &|body| read_body(&p, body, &place.native, &got)).with_context(|| m.id.clone())?;
    let models = select(got.into_inner().unwrap_or_else(|e| e.into_inner()), &place.native);
    if models.is_empty() {
        return Ok(Got::Nothing("no building models over the place".into()));
    }
    let claims = claims(m, proj, &p, models)?;
    let note = format!("{} building, {} part and {} roof face claims", count(&claims, "building"), count(&claims, "building_part"), count(&claims, "roof_face"));
    Ok(Got::Claims(claims, hit, note))
}

fn count(c: &[Claim], kind: &str) -> usize {
    c.iter().filter(|c| c.kind == kind).count()
}

/// the models reprojected to the map, measured and turned into claims by the manifest's rules
fn claims(m: &Manifest, proj: &Proj, p: &Params, mut models: Vec<Model>) -> Result<Vec<Claim>> {
    let xy: Vec<f64> = models.iter().flat_map(|md| md.points().flat_map(|q| [q[0], q[1]])).collect();
    let ll = reproject::transform(&p.reproject, p.crs, reproject::WGS84, &xy)?;
    let mut it = ll.chunks(2);
    for md in models.iter_mut() {
        for q in md.points_mut() {
            let c = it.next().context("reprojection lost a point")?;
            let at = proj.fwd(c[1], c[0]);
            q[0] = at.x;
            q[1] = at.y;
        }
    }
    let mut out = vec![];
    for (fields, area) in records(&models, def().flat_slope_deg) {
        if area.0.is_empty() {
            continue;
        }
        let fid = fields["object_id"].as_str().unwrap_or("").to_string();
        for (kind, attrs) in m.apply(&fields, "area") {
            out.push(Claim { source: m.id.clone(), unit: m.id.clone(), fid: fid.clone(), kind, geom: Geom::Area(area.clone()), attrs, priority: m.priority, attrs_only: false });
        }
    }
    Ok(out)
}


#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn data(name: &str) -> Vec<u8> {
        std::fs::read(format!("{}/tests/data/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
    }

    fn manifest(id: &str) -> Manifest {
        let all = sources_core::manifest::load_all(&map::defs::root().join("sources")).unwrap();
        all.into_iter().find(|m| m.id == id).unwrap()
    }

    fn read(m: &Manifest, file: &str) -> Vec<Model> {
        let p: Params = serde_json::from_value(m.params.clone()).unwrap();
        let out = Mutex::new(vec![]);
        let all = [f64::MIN, f64::MIN, f64::MAX, f64::MAX];
        read_body(&p, access::Body { bytes: data(file), member: None }, &all, &out).unwrap();
        select(out.into_inner().unwrap(), &all)
    }

    fn claims_at(m: &Manifest, file: &str, lat: f64, lon: f64) -> Vec<Claim> {
        let p: Params = serde_json::from_value(m.params.clone()).unwrap();
        claims(m, &Proj::new(lat, lon), &p, read(m, file)).unwrap()
    }

    fn near(c: &Claim, proj: &Proj, lat: f64, lon: f64) -> f64 {
        let t = proj.fwd(lat, lon);
        let Geom::Area(a) = &c.geom else { panic!() };
        a.0.iter().flat_map(|p| p.exterior().0.iter()).map(|q| (q.x - t.x).hypot(q.y - t.y)).fold(f64::INFINITY, f64::min)
    }

    /// two buildings trimmed from the NRW tile LoD2_32_356_5644_1_NW (Cologne, 2026-12-14): a
    /// gabled school, and a building of two flat-roofed parts. Fields, parts, measured heights,
    /// the AdV roofType and function codes through the manifest, roof faces; and the school lands
    /// within a metre of the same building in ALKIS (ogc-api.nrw.de lika gebaeude_bauwerk
    /// DENW37AL1000qqQwBL, a corner at 6.958212596005038, 50.93146770636133, read 2026-12-14)
    #[test]
    fn citygml_nrw_buildings_parts_roofs_and_position() {
        map::defs::init(&map::defs::test_root());
        let m = manifest("lod2_de_nrw");
        let ms = read(&m, "lod2_nrw.gml");
        let ids: Vec<(&str, &str, Option<&str>)> = ms.iter().map(|x| (x.id.as_str(), x.object.as_str(), x.parent.as_deref())).collect();
        assert_eq!(ids.len(), 4, "{ids:?}");
        let school = ms.iter().find(|x| x.id == "DENW37AL1000qqQw").unwrap();
        assert_eq!(school.fields["roofType"], json!("3100"));
        assert_eq!(school.fields["externalReference.externalObject.name"], json!("DENW37AL1000qqQw"));
        assert!(school.surfaces.iter().any(|s| s.kind == Kind::Roof) && school.surfaces.iter().any(|s| s.kind == Kind::Ground));
        assert_eq!(ms.iter().filter(|x| x.parent.as_deref() == Some("DENW37AL1000quDW")).count(), 2);
        let (lat, lon) = (50.93146770636133, 6.958212596005038);
        let proj = Proj::new(lat, lon);
        let cs = claims_at(&m, "lod2_nrw.gml", lat, lon);
        let b = cs.iter().find(|c| c.kind == "building" && c.fid == "DENW37AL1000qqQw").unwrap();
        assert_eq!(b.attrs["roof_shape"], json!("gabled"));
        assert_eq!(b.attrs["register_id"], json!("DENW37AL1000qqQw"));
        let (h, e) = (b.f("height").unwrap(), b.f("eave_height").unwrap());
        let stated = school.fields["measuredHeight"].as_str().unwrap().parse::<f64>().unwrap();
        assert!((h - stated).abs() < 0.5 && e < h, "height {h} eave {e}, measuredHeight {stated}");
        assert!((b.f("roof_height").unwrap() - (h - e)).abs() < 1e-9);
        assert!(near(b, &proj, lat, lon) < 1.0, "the footprint is {} m from where ALKIS has it", near(b, &proj, lat, lon));
        let faces: Vec<&Claim> = cs.iter().filter(|c| c.kind == "roof_face" && c.s("building") == Some("DENW37AL1000qqQw")).collect();
        assert_eq!(faces.len(), 2);
        // the two faces of a gable look opposite ways at the same pitch
        let (a0, a1) = (faces[0].f("aspect_deg").unwrap(), faces[1].f("aspect_deg").unwrap());
        assert!((map::units::bearing_gap(a0, a1) - map::units::DEG_HALF_TURN).abs() < 10.0, "aspects {a0} {a1}");
        assert!(faces.iter().all(|f| f.f("slope_deg").unwrap() > def().flat_slope_deg && f.f("z_max").unwrap() <= h + 1e-9));
        let parts: Vec<&Claim> = cs.iter().filter(|c| c.kind == "building_part").collect();
        assert_eq!(parts.len(), 2);
        assert!(parts.iter().all(|p| p.s("building") == Some("DENW37AL1000quDW") && p.attrs["roof_shape"] == json!("flat")));
        let whole = cs.iter().find(|c| c.kind == "building" && c.fid == "DENW37AL1000quDW").unwrap();
        assert_eq!(whole.attrs["roof_shape"], json!("flat"), "measured over the parts' roofs: {:?}", whole.attrs);
    }
}
