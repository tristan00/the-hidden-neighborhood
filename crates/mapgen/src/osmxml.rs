//! Fallback source: the OSM API 0.6 `map` call (XML) converted into the same Overpass-style
//! JSON (`out geom tags`) that the rest of the crate consumes. Used only when every Overpass
//! server is unavailable; tag filtering mirrors the Overpass query in `fetch::query`.

use std::collections::BTreeMap;
use std::fmt::Write;

type Attrs = BTreeMap<String, String>;

fn unescape(s: &str) -> String {
    s.replace("&quot;", "\"").replace("&apos;", "'").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&")
}

fn attrs(tag: &str) -> (String, Attrs, bool) {
    let selfclose = tag.ends_with('/');
    let t = tag.trim_end_matches('/').trim();
    let name_end = t.find(char::is_whitespace).unwrap_or(t.len());
    let mut a = Attrs::new();
    let mut rest = &t[name_end..];
    while let Some(eq) = rest.find('=') {
        let key = rest[..eq].trim().to_string();
        let after = &rest[eq + 1..];
        let Some(q) = after.chars().next().filter(|c| *c == '"' || *c == '\'') else { break };
        let Some(end) = after[1..].find(q) else { break };
        a.insert(key, unescape(&after[1..1 + end]));
        rest = &after[end + 2..];
    }
    (t[..name_end].to_string(), a, selfclose)
}

/// Same selection as the Overpass query (building/highway/railway/water/waterway/leisure/some landuse).
fn wanted(t: &Attrs) -> bool {
    let v = |k: &str| t.get(k).map(String::as_str);
    t.contains_key("building")
        || t.contains_key("highway")
        || t.contains_key("railway")
        || v("natural") == Some("water")
        || t.contains_key("waterway")
        || t.contains_key("leisure")
        || matches!(v("landuse"), Some("grass" | "recreation_ground" | "village_green" | "meadow" | "cemetery" | "forest"))
}

fn esc(s: &str) -> String {
    let mut o = String::new();
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(o, "\\u{:04x}", c as u32);
            }
            c => o.push(c),
        }
    }
    o
}

struct WayRec {
    refs: Vec<i64>,
    tags: Attrs,
}
struct RelRec {
    members: Vec<(i64, String)>,
    tags: Attrs,
}

fn tags_json(t: &Attrs) -> String {
    let body: Vec<String> = t.iter().map(|(k, v)| format!("\"{}\":\"{}\"", esc(k), esc(v))).collect();
    format!("{{{}}}", body.join(","))
}

/// Convert OSM XML to Overpass-style JSON text. Elements are emitted in id order.
/// Every tagged node, and every tagged way at the centre of its nodes, from an OSM API `map` answer, as Overpass
/// `out center tags` JSON (the businesses' fallback when Overpass is down: `brands::parse_pois` keeps the stores).
pub fn to_poi_json(xml: &str) -> Result<String, String> {
    let mut nodes: BTreeMap<i64, (f64, f64)> = BTreeMap::new();
    let mut out: Vec<String> = Vec::new();
    let mut cur: Option<(&'static str, i64, Option<(f64, f64)>, Vec<i64>, Attrs)> = None;
    let flush = |c: (&'static str, i64, Option<(f64, f64)>, Vec<i64>, Attrs), nodes: &BTreeMap<i64, (f64, f64)>, out: &mut Vec<String>| {
        let (kind, id, pos, refs, tags) = c;
        if tags.is_empty() {
            return;
        }
        let at = pos.or_else(|| {
            let pts: Vec<(f64, f64)> = refs.iter().filter_map(|r| nodes.get(r).copied()).collect();
            (!pts.is_empty()).then(|| (pts.iter().map(|p| p.0).sum::<f64>() / pts.len() as f64, pts.iter().map(|p| p.1).sum::<f64>() / pts.len() as f64))
        });
        if let Some((lat, lon)) = at {
            let key = if kind == "node" { "" } else { "center" };
            let place = if key.is_empty() { format!(r#""lat":{lat},"lon":{lon}"#) } else { format!(r#""center":{{"lat":{lat},"lon":{lon}}}"#) };
            out.push(format!(r#"{{"type":"{kind}","id":{id},{place},"tags":{}}}"#, tags_json(&tags)));
        }
    };
    for piece in xml.split('<').skip(1) {
        let Some(end) = piece.find('>') else { continue };
        let (name, a, selfclose) = attrs(&piece[..end]);
        let num = |k: &str| a.get(k).and_then(|v| v.parse::<i64>().ok());
        match name.as_str() {
            "node" | "way" => {
                let id = num("id").unwrap_or(0);
                let pos = match (a.get("lat").and_then(|v| v.parse().ok()), a.get("lon").and_then(|v| v.parse().ok())) {
                    (Some(la), Some(lo)) => {
                        nodes.insert(id, (la, lo));
                        Some((la, lo))
                    }
                    _ => None,
                };
                let kind = if name == "node" { "node" } else { "way" };
                if selfclose {
                    cur = None;
                } else {
                    cur = Some((kind, id, pos, Vec::new(), Attrs::new()));
                }
            }
            "nd" => {
                if let (Some(c), Some(r)) = (cur.as_mut(), num("ref")) {
                    c.3.push(r);
                }
            }
            "tag" => {
                if let (Some(c), Some(k), Some(v)) = (cur.as_mut(), a.get("k"), a.get("v")) {
                    c.4.insert(k.clone(), v.clone());
                }
            }
            "/node" | "/way" => {
                if let Some(c) = cur.take() {
                    flush(c, &nodes, &mut out);
                }
            }
            _ => {}
        }
    }
    Ok(format!(r#"{{"version":0.6,"generator":"osm api map (pois)","elements":[{}]}}"#, out.join(",")))
}

pub fn to_overpass_json(xml: &str) -> Result<String, String> {
    let mut nodes: BTreeMap<i64, (f64, f64)> = BTreeMap::new();
    let mut ways: BTreeMap<i64, WayRec> = BTreeMap::new();
    let mut rels: BTreeMap<i64, RelRec> = BTreeMap::new();
    enum Cur {
        None,
        Node,
        Way(i64),
        Rel(i64),
    }
    let mut cur = Cur::None;
    for piece in xml.split('<').skip(1) {
        let Some(end) = piece.find('>') else { continue };
        let (name, a, selfclose) = attrs(&piece[..end]);
        let num = |k: &str| a.get(k).and_then(|v| v.parse::<i64>().ok());
        match name.as_str() {
            "node" => {
                if let (Some(id), Some(lat), Some(lon)) =
                    (num("id"), a.get("lat").and_then(|v| v.parse().ok()), a.get("lon").and_then(|v| v.parse().ok()))
                {
                    nodes.insert(id, (lat, lon));
                }
                cur = if selfclose { Cur::None } else { Cur::Node };
            }
            "way" => {
                let id = num("id").ok_or("way without id")?;
                ways.insert(id, WayRec { refs: vec![], tags: Attrs::new() });
                cur = if selfclose { Cur::None } else { Cur::Way(id) };
            }
            "relation" => {
                let id = num("id").ok_or("relation without id")?;
                rels.insert(id, RelRec { members: vec![], tags: Attrs::new() });
                cur = if selfclose { Cur::None } else { Cur::Rel(id) };
            }
            "nd" => {
                if let (Cur::Way(id), Some(r)) = (&cur, num("ref")) {
                    ways.get_mut(id).unwrap().refs.push(r);
                }
            }
            "member" => {
                if let (Cur::Rel(id), Some(r)) = (&cur, num("ref")) {
                    if a.get("type").map(String::as_str) == Some("way") {
                        rels.get_mut(id).unwrap().members.push((r, a.get("role").cloned().unwrap_or_default()));
                    }
                }
            }
            "tag" => {
                if let (Some(k), Some(v)) = (a.get("k"), a.get("v")) {
                    match &cur {
                        Cur::Way(id) => {
                            ways.get_mut(id).unwrap().tags.insert(k.clone(), v.clone());
                        }
                        Cur::Rel(id) => {
                            rels.get_mut(id).unwrap().tags.insert(k.clone(), v.clone());
                        }
                        _ => {}
                    }
                }
            }
            "/node" | "/way" | "/relation" => cur = Cur::None,
            _ => {}
        }
    }
    if nodes.is_empty() && ways.is_empty() {
        return Err("no OSM elements in XML".to_string());
    }
    let geom = |refs: &[i64]| -> String {
        let pts: Vec<String> = refs
            .iter()
            .filter_map(|r| nodes.get(r))
            .map(|(la, lo)| format!("{{\"lat\":{la:.7},\"lon\":{lo:.7}}}"))
            .collect();
        format!("[{}]", pts.join(","))
    };
    let mut els: Vec<String> = Vec::new();
    for (id, w) in &ways {
        if wanted(&w.tags) {
            els.push(format!("{{\"type\":\"way\",\"id\":{id},\"geometry\":{},\"tags\":{}}}", geom(&w.refs), tags_json(&w.tags)));
        }
    }
    for (id, r) in &rels {
        let wanted_rel = r.tags.contains_key("building")
            || r.tags.get("natural").map(String::as_str) == Some("water")
            || matches!(r.tags.get("leisure").map(String::as_str), Some("park" | "garden" | "common"));
        if !wanted_rel {
            continue;
        }
        let members: Vec<String> = r
            .members
            .iter()
            .filter_map(|(wid, role)| {
                let w = ways.get(wid)?;
                Some(format!("{{\"type\":\"way\",\"ref\":{wid},\"role\":\"{}\",\"geometry\":{}}}", esc(role), geom(&w.refs)))
            })
            .collect();
        els.push(format!("{{\"type\":\"relation\",\"id\":{id},\"members\":[{}],\"tags\":{}}}", members.join(","), tags_json(&r.tags)));
    }
    Ok(format!(
        "{{\"version\":0.6,\"generator\":\"OSM API 0.6 map call, converted by mapgen::osmxml\",\"elements\":[{}]}}",
        els.join(",")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_a_building_and_a_road() {
        let xml = r#"<?xml version="1.0"?><osm version="0.6">
 <node id="1" lat="1.0" lon="2.0"/><node id="2" lat="1.0" lon="2.001"/><node id="3" lat="1.001" lon="2.001"/>
 <way id="10"><nd ref="1"/><nd ref="2"/><nd ref="3"/><nd ref="1"/><tag k="building" v="house"/><tag k="name" v="A &amp; B"/></way>
 <way id="11"><nd ref="1"/><nd ref="3"/><tag k="highway" v="residential"/></way>
 <way id="12"><nd ref="1"/><nd ref="3"/><tag k="barrier" v="fence"/></way>
</osm>"#;
        let j = to_overpass_json(xml).unwrap();
        let osm = crate::osm::parse(&j).unwrap();
        assert_eq!(osm.ways.len(), 2);
        assert_eq!(osm.ways[0].tags["name"], "A & B");
        assert_eq!(osm.ways[0].geom.len(), 4);
    }
}
