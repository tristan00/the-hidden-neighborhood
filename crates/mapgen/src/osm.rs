//! Overpass JSON (`out geom tags`) -> plain ways and multipolygon relations.

use crate::json::{self, Json};
use std::collections::BTreeMap;

pub type Tags = BTreeMap<String, String>;
/// (lat, lon) in degrees.
pub type LatLon = (f64, f64);

#[derive(Clone, Debug)]
pub struct OsmWay {
    pub id: i64,
    pub tags: Tags,
    pub geom: Vec<LatLon>,
}

#[derive(Clone, Debug)]
pub struct OsmRelation {
    pub id: i64,
    pub tags: Tags,
    /// Outer member ways, in member order (not yet joined into rings).
    pub outers: Vec<Vec<LatLon>>,
    /// Number of inner-role members (holes are not representable in `MapData`).
    pub inner_count: usize,
}

/// A tagged node (trees, gates, ...).
#[derive(Clone, Debug)]
pub struct OsmNode {
    pub id: i64,
    pub tags: Tags,
    pub pos: LatLon,
}

#[derive(Clone, Debug, Default)]
pub struct Osm {
    pub nodes: Vec<OsmNode>,
    pub ways: Vec<OsmWay>,
    pub relations: Vec<OsmRelation>,
}

fn geometry(j: Option<&Json>) -> Vec<LatLon> {
    j.and_then(Json::as_arr)
        .map(|a| {
            a.iter()
                .filter_map(|n| Some((n.get("lat")?.as_f64()?, n.get("lon")?.as_f64()?)))
                .collect()
        })
        .unwrap_or_default()
}

fn tags(j: &Json) -> Tags {
    match j.get("tags") {
        Some(Json::Obj(v)) => v
            .iter()
            .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string())))
            .collect(),
        _ => Tags::new(),
    }
}

pub fn parse(text: &str) -> Result<Osm, String> {
    let root = json::parse(text)?;
    let els = root
        .get("elements")
        .and_then(Json::as_arr)
        .ok_or("overpass json has no 'elements' array")?;
    let mut osm = Osm::default();
    for e in els {
        let id = e.get("id").and_then(Json::as_f64).unwrap_or(0.0) as i64;
        match e.get("type").and_then(Json::as_str) {
            Some("node") => {
                let t = tags(e);
                if let (false, Some(lat), Some(lon)) = (t.is_empty(), e.get("lat").and_then(Json::as_f64), e.get("lon").and_then(Json::as_f64)) {
                    osm.nodes.push(OsmNode { id, tags: t, pos: (lat, lon) });
                }
            }
            Some("way") => osm.ways.push(OsmWay { id, tags: tags(e), geom: geometry(e.get("geometry")) }),
            Some("relation") => {
                let mut outers = Vec::new();
                let mut inner_count = 0;
                for m in e.get("members").and_then(Json::as_arr).unwrap_or(&[]) {
                    if m.get("type").and_then(Json::as_str) != Some("way") {
                        continue;
                    }
                    match m.get("role").and_then(Json::as_str) {
                        Some("outer") | Some("") => {
                            let g = geometry(m.get("geometry"));
                            if g.len() >= 2 {
                                outers.push(g);
                            }
                        }
                        Some("inner") => inner_count += 1,
                        _ => {}
                    }
                }
                osm.relations.push(OsmRelation { id, tags: tags(e), outers, inner_count });
            }
            _ => {}
        }
    }
    osm.nodes.sort_by_key(|n| n.id);
    osm.ways.sort_by_key(|w| w.id);
    osm.relations.sort_by_key(|r| r.id);
    Ok(osm)
}

/// Join open way fragments into closed rings by matching endpoints. Unclosable pieces are dropped.
pub fn assemble_rings(parts: &[Vec<LatLon>]) -> Vec<Vec<LatLon>> {
    let mut rest: Vec<Vec<LatLon>> = parts.to_vec();
    let mut rings = Vec::new();
    while let Some(mut cur) = rest.pop() {
        loop {
            if cur.len() >= 4 && cur.first() == cur.last() {
                cur.pop();
                rings.push(cur);
                break;
            }
            let end = *cur.last().unwrap();
            let pos = rest.iter().position(|p| p.first() == Some(&end) || p.last() == Some(&end));
            match pos {
                Some(i) => {
                    let mut p = rest.remove(i);
                    if p.first() != Some(&end) {
                        p.reverse();
                    }
                    cur.extend(p.into_iter().skip(1));
                }
                None => break, // cannot close
            }
        }
    }
    rings.reverse();
    rings
}
