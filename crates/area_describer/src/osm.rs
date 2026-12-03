
use serde_json::Value;
use std::collections::BTreeMap;

pub type Tags = BTreeMap<String, String>;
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
    pub outers: Vec<Vec<LatLon>>,
    pub inners: Vec<Vec<LatLon>>,
}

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

fn geometry(j: Option<&Value>) -> Vec<LatLon> {
    j.and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|n| Some((n.get("lat")?.as_f64()?, n.get("lon")?.as_f64()?)))
                .collect()
        })
        .unwrap_or_default()
}

fn tags(j: &Value) -> Tags {
    j.get("tags")
        .and_then(Value::as_object)
        .map(|v| v.iter().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string()))).collect())
        .unwrap_or_default()
}

pub fn parse(text: &str) -> Result<Osm, String> {
    let root: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let els = root
        .get("elements")
        .and_then(Value::as_array)
        .ok_or("overpass json has no 'elements' array")?;
    let mut osm = Osm::default();
    for e in els {
        let id = e.get("id").and_then(Value::as_i64).or_else(|| e.get("id").and_then(Value::as_f64).map(|v| v as i64)).unwrap_or(0);
        match e.get("type").and_then(Value::as_str) {
            Some("node") => {
                let t = tags(e);
                if let (false, Some(lat), Some(lon)) = (t.is_empty(), e.get("lat").and_then(Value::as_f64), e.get("lon").and_then(Value::as_f64)) {
                    osm.nodes.push(OsmNode { id, tags: t, pos: (lat, lon) });
                }
            }
            Some("way") => osm.ways.push(OsmWay { id, tags: tags(e), geom: geometry(e.get("geometry")) }),
            Some("relation") => {
                let (mut outers, mut inners) = (Vec::new(), Vec::new());
                for m in e.get("members").and_then(Value::as_array).map_or(&[][..], Vec::as_slice) {
                    if m.get("type").and_then(Value::as_str) != Some("way") {
                        continue;
                    }
                    let list = match m.get("role").and_then(Value::as_str) {
                        Some("outer" | "outline" | "") => &mut outers,
                        Some("inner") => &mut inners,
                        _ => continue,
                    };
                    let g = geometry(m.get("geometry"));
                    if g.len() >= 2 {
                        list.push(g);
                    }
                }
                osm.relations.push(OsmRelation { id, tags: tags(e), outers, inners });
            }
            _ => {}
        }
    }
    osm.nodes.sort_by_key(|n| n.id);
    osm.ways.sort_by_key(|w| w.id);
    osm.relations.sort_by_key(|r| r.id);
    Ok(osm)
}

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
                None => break,
            }
        }
    }
    rings.reverse();
    rings
}
