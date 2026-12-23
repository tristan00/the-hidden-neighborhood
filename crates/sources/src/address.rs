use crate::{countries, fetch_one, geocode, manifest, Got};
use anyhow::Result;
use map::{claims::Claim, defs, proj::Proj};

fn address_point(c: &Claim, proj: &Proj) -> Option<geocode::AddressPoint> {
    if c.kind != "address" {
        return None;
    }
    let text = |key| match c.attrs.get(key)? {
        serde_json::Value::String(s) => Some(s.clone()),
        serde_json::Value::Number(n) => Some(n.to_string()),
        _ => None,
    };
    let (lat, lon) = proj.inv(c.point()?);
    Some(geocode::AddressPoint {
        lat, lon, number: text("housenumber")?, street: text("street")?,
        postcode: text("postcode").unwrap_or_default(),
        places: ["district", "city"].into_iter().filter_map(|key| c.s(key).map(str::to_owned)).collect(),
    })
}

fn registers(proj: &Proj, radius: f64) -> Result<Vec<geocode::AddressPoint>> {
    let country = countries::at(proj.lat0, proj.lon0)?;
    let (s, w, n, e) = proj.bbox(radius);
    let mut points = Vec::new();
    let mut sources = manifest::load_all(&defs::root().join("sources"))?;
    sources.sort_by_key(|m| std::cmp::Reverse(m.priority));
    for m in sources {
        if m.role != "facts" || !matches!(m.adapter.as_str(), "features" | "json_records" | "gml_wfs")
            || !m.rules.iter().any(|r| r.kind == "address" && r.attrs.contains_key("housenumber") && r.attrs.contains_key("street"))
            || !m.covers(s, w, n, e, country.as_deref())
        {
            continue;
        }
        match fetch_one(&m, proj, radius, &[], &[]) {
            Ok(Got::Claims(claims, ..)) => points.extend(claims.iter().filter_map(|c| address_point(c, proj))),
            Ok(_) => {}
            Err(e) => eprintln!("{}: {e:#}", m.id),
        }
    }
    Ok(points)
}

pub fn resolve(address: &str) -> Result<geocode::Resolution> {
    geocode::resolve(address, registers)
}
