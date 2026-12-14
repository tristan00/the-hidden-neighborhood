//! CityGML 1.0 and 2.0 buildings (OGC 08-007r1, OGC 12-019, module Building): bldg:Building and
//! bldg:BuildingPart with their thematic boundary surfaces (bldg:boundedBy: RoofSurface,
//! WallSurface, GroundSurface ...) and their properties. Fields: each property by its local name
//! (`function`, `roofType`, `measuredHeight`, `storeysAboveGround` ...; a repeated one `name[2]`;
//! a nested one by its path, `externalReference.externalObject.name`), each generic attribute (gen:stringAttribute, intAttribute, doubleAttribute ...) by
//! its `name` (a generic attribute the building states only on its surfaces, as swissBUILDINGS3D
//! does for roofs on posts, is taken from the first surface stating it). Surfaces: every gml:Polygon (and polygon patch, triangle) under the surface.

use super::model::{Kind, Model, Ring, Surface};
use super::scan::CITYGML_DIM;
use crate::gml::xml::Node;
use anyhow::{bail, Context, Result};
use serde_json::Value;
use std::collections::BTreeMap;

/// the CityGML building module namespaces (1.0 and 2.0) start so; generics likewise
const BLDG_NS: &str = "http://www.opengis.net/citygml/building/";
const GEN_NS: &str = "http://www.opengis.net/citygml/generics/";
const GML_NS: &str = "http://www.opengis.net/gml";

fn is_building(n: &Node) -> bool {
    n.ns.starts_with(BLDG_NS) && (n.name == "Building" || n.name == "BuildingPart")
}

fn gml_id(n: &Node) -> Option<String> {
    n.attrs.iter().find(|a| a.1 == "id" && a.0.starts_with(GML_NS)).map(|a| a.2.clone())
}

/// every building and building part under `n` (a member of a CityModel or a WFS answer)
pub fn models(n: &Node, out: &mut Vec<Model>) -> Result<()> {
    if is_building(n) {
        return building(n, None, out);
    }
    for k in &n.kids {
        models(k, out)?;
    }
    Ok(())
}

fn put(fields: &mut BTreeMap<String, Value>, k: &str, v: &str) {
    let mut key = k.to_string();
    let mut i = 1;
    while fields.contains_key(&key) {
        i += 1;
        key = format!("{k}[{i}]");
    }
    fields.insert(key, Value::String(v.to_string()));
}

fn building(n: &Node, parent: Option<String>, out: &mut Vec<Model>) -> Result<()> {
    let id = gml_id(n).with_context(|| format!("a {} without gml:id", n.name))?;
    let mut fields = BTreeMap::new();
    let mut surfaces = vec![];
    let mut parts = vec![];
    // generic attributes of the surfaces, for a building that states them only there
    let mut lifted: BTreeMap<String, String> = BTreeMap::new();
    for k in &n.kids {
        if k.ns.starts_with(GEN_NS) && k.name.ends_with("Attribute") {
            if let (Some(name), Some(v)) = (k.attr("name"), k.kid("value")) {
                put(&mut fields, name, v.text.trim());
            }
            continue;
        }
        match k.name.as_str() {
            "boundedBy" => {
                for s in &k.kids {
                    for a in s.kids.iter().filter(|a| a.ns.starts_with(GEN_NS) && a.name.ends_with("Attribute")) {
                        if let (Some(name), Some(v)) = (a.attr("name"), a.kid("value")) {
                            lifted.entry(name.to_string()).or_insert_with(|| v.text.trim().to_string());
                        }
                    }
                    let mut polys = vec![];
                    polygons(s, CITYGML_DIM, &mut polys).with_context(|| format!("{id}: {}", s.name))?;
                    surfaces.push(Surface { kind: Kind::of(&s.name), id: gml_id(s), polys });
                }
            }
            "consistsOfBuildingPart" => parts.extend(k.kids.iter().filter(|p| is_building(p))),
            // geometries (lod1Solid, lod2MultiSurface, lod2TerrainIntersection ...) are not fields
            g if g.starts_with("lod") => {}
            _ => flatten(k, &k.name, &mut fields),
        }
    }
    for (k, v) in lifted {
        fields.entry(k).or_insert(Value::String(v));
    }
    out.push(Model { id: id.clone(), object: n.name.clone(), parent, fields, surfaces });
    for p in parts {
        building(p, Some(id.clone()), out)?;
    }
    Ok(())
}

/// a property's text and its sub-elements' texts, by the path of their local names
/// (`externalReference.externalObject.name`)
fn flatten(n: &Node, path: &str, fields: &mut BTreeMap<String, Value>) {
    if !n.text.trim().is_empty() {
        put(fields, path, n.text.trim());
    }
    for k in &n.kids {
        flatten(k, &format!("{path}.{}", k.name), fields);
    }
}

/// the positions of one ring element (gml:posList, or a run of gml:pos)
fn ring(n: &Node, dim: usize) -> Result<Ring> {
    let mut v: Vec<f64> = vec![];
    let mut d = dim;
    for k in n.kids.iter().filter(|k| k.name == "posList" || k.name == "pos") {
        d = k.attr("srsDimension").and_then(|x| x.parse().ok()).unwrap_or(d);
        for x in k.text.split_ascii_whitespace() {
            v.push(x.parse::<f64>().with_context(|| format!("bad coordinate {x}"))?);
        }
    }
    if d != CITYGML_DIM || v.len() % d != 0 {
        bail!("a ring of {} numbers in dimension {d} (three-dimensional positions are read)", v.len());
    }
    Ok(v.chunks(d).map(|c| [c[0], c[1], c[2]]).collect())
}

/// every polygon under `n`: exterior ring first, then holes
fn polygons(n: &Node, dim: usize, out: &mut Vec<Vec<Ring>>) -> Result<()> {
    let dim = n.attr("srsDimension").and_then(|d| d.parse().ok()).unwrap_or(dim);
    if n.ns.starts_with(GML_NS) && matches!(n.name.as_str(), "Polygon" | "PolygonPatch" | "Triangle" | "Rectangle") {
        let mut rings = vec![];
        for b in n.kids.iter().filter(|b| b.name == "exterior").chain(n.kids.iter().filter(|b| b.name == "interior")) {
            let r = b.kids.first().with_context(|| format!("empty {}", b.name))?;
            rings.push(ring(r, dim)?);
        }
        if rings.first().is_some_and(|r| !r.is_empty()) {
            out.push(rings);
        }
        return Ok(());
    }
    for k in &n.kids {
        polygons(k, dim, out)?;
    }
    Ok(())
}
