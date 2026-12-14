//! CityJSON 1.1/2.0 buildings (cityjson.org/specs/2.0.1): a CityJSON document, or an OGC API
//! answer holding CityJSONFeatures (3D BAG: `features`, with the transform in `metadata`).
//! Building and BuildingPart objects become models; their fields are the object's `attributes`;
//! surfaces come from the geometry of the level of detail the manifest names, typed by its
//! semantics (RoofSurface, WallSurface, GroundSurface). Vertices are integers scaled and
//! translated by the transform (spec 2.0.1, "Transform object").

use super::model::{Kind, Model, Ring, Surface};
use anyhow::{bail, Context, Result};
use serde_json::Value;

fn arr(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}

fn triple(v: &Value) -> Option<[f64; 3]> {
    let a = v.as_array()?;
    Some([a.first()?.as_f64()?, a.get(1)?.as_f64()?, a.get(2)?.as_f64()?])
}

/// a geometry's level of detail as written ("2.2" or 2)
fn lod_of(g: &Value) -> String {
    match &g["lod"] {
        Value::String(s) => s.clone(),
        v => v.to_string(),
    }
}

/// the models of one document (CityJSON, or a page of CityJSONFeatures); `lod` picks the geometry
pub fn models(doc: &Value, lod: &str, out: &mut Vec<Model>) -> Result<()> {
    let tr = doc.get("transform").or_else(|| doc.get("metadata").and_then(|m| m.get("transform")));
    let (scale, shift) = match tr {
        Some(t) => (triple(&t["scale"]).context("transform without scale")?, triple(&t["translate"]).context("transform without translate")?),
        None => ([1.0; 3], [0.0; 3]),
    };
    let feats: Vec<&Value> = if doc.get("CityObjects").is_some() { vec![doc] } else { arr(&doc["features"]).iter().collect() };
    for f in feats {
        let verts: Vec<[f64; 3]> = arr(&f["vertices"]).iter().map(|v| triple(v).map(|p| [p[0] * scale[0] + shift[0], p[1] * scale[1] + shift[1], p[2] * scale[2] + shift[2]]).context("bad vertex")).collect::<Result<_>>()?;
        let Some(objs) = f["CityObjects"].as_object() else { continue };
        for (id, o) in objs {
            let object = o["type"].as_str().unwrap_or("");
            if object != "Building" && object != "BuildingPart" {
                continue;
            }
            let fields = o["attributes"].as_object().map(|a| a.iter().map(|(k, v)| (k.clone(), v.clone())).collect()).unwrap_or_default();
            let mut surfaces = vec![];
            for g in arr(&o["geometry"]).iter().filter(|g| lod_of(g) == lod) {
                geometry(g, &verts, &mut surfaces).with_context(|| format!("{id}: lod {lod}"))?;
            }
            let parent = arr(&o["parents"]).first().and_then(Value::as_str).map(String::from);
            out.push(Model { id: id.clone(), object: object.to_string(), parent, fields, surfaces });
        }
    }
    Ok(())
}

/// one geometry's surfaces: a MultiSurface/CompositeSurface lists surfaces, a Solid shells of them
fn geometry(g: &Value, verts: &[[f64; 3]], out: &mut Vec<Surface>) -> Result<()> {
    let sem = &g["semantics"];
    let types: Vec<Kind> = arr(&sem["surfaces"]).iter().map(|s| Kind::of(s["type"].as_str().unwrap_or(""))).collect();
    let (surfs, vals): (Vec<&Value>, Vec<&Value>) = match g["type"].as_str().unwrap_or("") {
        "MultiSurface" | "CompositeSurface" => (arr(&g["boundaries"]).iter().collect(), arr(&sem["values"]).iter().collect()),
        "Solid" => (arr(&g["boundaries"]).iter().flat_map(arr).collect(), arr(&sem["values"]).iter().flat_map(arr).collect()),
        t => bail!("geometry type {t} is not read"),
    };
    // polygons sharing a semantic object are one surface (3D BAG: one roof plane, several polygons)
    let mut by_sem: Vec<Option<usize>> = vec![None; types.len()];
    for (i, s) in surfs.iter().enumerate() {
        let k = vals.get(i).and_then(|v| v.as_u64()).map(|k| k as usize).filter(|k| *k < types.len());
        let rings: Vec<Ring> = arr(s).iter().map(|r| arr(r).iter().map(|k| k.as_u64().and_then(|k| verts.get(k as usize)).copied().context("vertex index out of range")).collect::<Result<Ring>>()).collect::<Result<_>>()?;
        if !rings.first().is_some_and(|r| !r.is_empty()) {
            continue;
        }
        match k {
            Some(k) => match by_sem[k] {
                Some(at) => out[at].polys.push(rings),
                None => {
                    by_sem[k] = Some(out.len());
                    out.push(Surface { kind: types[k], id: None, polys: vec![rings] });
                }
            },
            None => out.push(Surface { kind: Kind::Other, id: None, polys: vec![rings] }),
        }
    }
    Ok(())
}
