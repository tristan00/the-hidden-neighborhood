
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

pub fn to_overpass_json(xml: &str) -> Result<String, String> {
    let mut nodes: BTreeMap<i64, (f64, f64)> = BTreeMap::new();
    let mut node_tags: BTreeMap<i64, Attrs> = BTreeMap::new();
    let mut ways: BTreeMap<i64, WayRec> = BTreeMap::new();
    let mut rels: BTreeMap<i64, RelRec> = BTreeMap::new();
    enum Cur {
        None,
        Node(i64),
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
                cur = if selfclose { Cur::None } else { Cur::Node(num("id").unwrap_or(0)) };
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
                        Cur::Node(id) => { node_tags.entry(*id).or_default().insert(k.clone(), v.clone()); }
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
    for (id, tags) in node_tags {
        if let Some((lat, lon)) = nodes.get(&id) {
            els.push(format!("{{\"type\":\"node\",\"id\":{id},\"lat\":{lat},\"lon\":{lon},\"tags\":{}}}", tags_json(&tags)));
        }
    }
    for (id, w) in &ways {
        if !w.tags.is_empty() {
            els.push(format!("{{\"type\":\"way\",\"id\":{id},\"geometry\":{},\"tags\":{}}}", geom(&w.refs), tags_json(&w.tags)));
        }
    }
    for (id, r) in &rels {
        if !matches!(r.tags.get("type").map(String::as_str), Some("multipolygon" | "building")) {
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
        "{{\"version\":0.6,\"generator\":\"OSM API 0.6 map call\",\"elements\":[{}]}}",
        els.join(",")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fallback_preserves_tagged_trees_fences_and_vegetation() {
        let xml = "<osm><node id=\"1\" lat=\"51\" lon=\"0\"><tag k=\"natural\" v=\"tree\"/><tag k=\"genus\" v=\"Acer\"/></node><node id=\"2\" lat=\"51.0001\" lon=\"0.0001\"/><way id=\"3\"><nd ref=\"1\"/><nd ref=\"2\"/><tag k=\"barrier\" v=\"fence\"/><tag k=\"material\" v=\"wood\"/></way><way id=\"4\"><nd ref=\"1\"/><nd ref=\"2\"/><nd ref=\"1\"/><tag k=\"natural\" v=\"scrub\"/></way></osm>";
        let parsed = crate::osm::parse(&to_overpass_json(xml).unwrap()).unwrap();
        assert_eq!(parsed.nodes.len(), 1);
        assert_eq!(parsed.nodes[0].tags.get("genus").map(String::as_str), Some("Acer"));
        assert_eq!(parsed.ways.len(), 2);
        assert_eq!(parsed.ways[0].tags.get("material").map(String::as_str), Some("wood"));
    }
}
