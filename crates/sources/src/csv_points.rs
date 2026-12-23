use crate::join::delimited;
use anyhow::{Context, Result};
use map::claims::{Claim, Geom};
use map::proj::Proj;
use serde::Deserialize;
use serde_json::Value;
use sources_core::manifest::Manifest;
use sources_core::reproject::{self, Runner};
use sources_core::{net, zip, Got};
use std::collections::BTreeMap;
use std::io::Read;

fn default_delimiter() -> String {
    ",".into()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    url: String,
    #[serde(default = "default_delimiter")]
    delimiter: String,
    #[serde(default)]
    member: Option<String>,
    #[serde(default)]
    skip_rows: usize,
    lat_field: String,
    lon_field: String,
    #[serde(default)]
    id_field: Option<String>,
    #[serde(default)]
    crs: Option<u32>,
    #[serde(default)]
    reproject: Option<Runner>,
    #[serde(default)]
    headers: BTreeMap<String, String>,
    #[serde(default)]
    answer_s: Option<u64>,
}

pub(crate) fn decompress_if_needed(raw: &[u8], member: Option<&str>, exts: &[&str]) -> Result<Vec<u8>> {
    if raw.starts_with(&[0x1f, 0x8b]) {
        let mut out = Vec::new();
        flate2::read::GzDecoder::new(raw).read_to_end(&mut out).context("decompressing gzip response")?;
        return Ok(out);
    }
    if zip::is_zip(raw) {
        let src = zip::Source::Bytes(raw);
        let members = zip::members(&src)?;
        let m = match member {
            Some(name) => members.iter().find(|m| m.name == name || m.name.ends_with(name)).with_context(|| format!("no zip member matching {name}"))?,
            None => members.iter().find(|m| exts.iter().any(|e| m.name.to_ascii_lowercase().ends_with(e))).context("no matching data file inside zip archive")?,
        };
        return zip::read_member(&src, m, net::def().max_body_bytes);
    }
    Ok(raw.to_vec())
}

fn col_idx(head: &[String], name: &str) -> Result<usize> {
    head.iter()
        .position(|h| h.trim() == name)
        .or_else(|| head.iter().position(|h| h.trim().eq_ignore_ascii_case(name)))
        .with_context(|| format!("no column {name} in header {head:?}"))
}

pub fn fetch(m: &Manifest, proj: &Proj, half: f64) -> Result<Got> {
    let p: Params = serde_json::from_value(m.params.clone()).with_context(|| format!("{} params", m.id))?;
    let sep = p.delimiter.chars().next().context("empty delimiter")?;
    let (s, w, n, e) = proj.bbox(half);
    let (lat0, lon0) = proj.inv(geo::Coord { x: 0.0, y: 0.0 });
    let f = |x: f64| format!("{x:.5}");
    let url = p.url.replace("{lat}", &f(lat0)).replace("{lon}", &f(lon0)).replace("{s}", &f(s)).replace("{w}", &f(w)).replace("{n}", &f(n)).replace("{e}", &f(e));
    let dir = net::cache_root().join(&m.id);
    let (raw, hit) = net::cached_bytes(&dir.join(format!("csv_{}.bin", net::hash8(&url))), || {
        let rq = net::Req { named: true, headers: p.headers.clone(), answer_s: p.answer_s, ..Default::default() };
        net::get_req(&url, &rq)?.with_context(|| format!("404 from {url}"))
    })?;
    let bytes = decompress_if_needed(&raw, p.member.as_deref(), &[".csv", ".tsv", ".txt"])?;
    let text = String::from_utf8_lossy(&bytes);
    let mut lines = text.trim_start_matches('\u{feff}').lines().skip(p.skip_rows);
    let head_line = lines.next().context("empty delimited table")?;
    let head: Vec<String> = delimited::split(head_line, sep).into_iter().map(|h| h.trim().to_string()).collect();
    let lat_i = col_idx(&head, &p.lat_field)?;
    let lon_i = col_idx(&head, &p.lon_field)?;
    let id_i = p.id_field.as_deref().and_then(|c| col_idx(&head, c).ok());
    let (bx0, by0, bx1, by1) = match p.crs {
        Some(c) => {
            let r = p.reproject.as_ref().with_context(|| format!("{}: crs EPSG:{c} needs `reproject`", m.id))?;
            reproject::bboxes_to(r, &[(s, w, n, e)], c)?[0]
        }
        None => (w, s, e, n),
    };
    let mut matched: Vec<(usize, f64, f64, Vec<String>)> = vec![];
    for (idx, line) in lines.enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let cols = delimited::split(line, sep);
        let Some(yv) = cols.get(lat_i).and_then(|x| x.trim().parse::<f64>().ok()).filter(|v| v.is_finite()) else { continue };
        let Some(xv) = cols.get(lon_i).and_then(|x| x.trim().parse::<f64>().ok()).filter(|v| v.is_finite()) else { continue };
        if xv < bx0 || xv > bx1 || yv < by0 || yv > by1 {
            continue;
        }
        matched.push((idx, xv, yv, cols));
    }
    let coords: Vec<(f64, f64)> = if let Some(c) = p.crs {
        if matched.is_empty() {
            vec![]
        } else {
            let r = p.reproject.as_ref().unwrap();
            let xy: Vec<f64> = matched.iter().flat_map(|(_, x, y, _)| [*x, *y]).collect();
            let ll = reproject::transform(r, c, reproject::WGS84, &xy)?;
            ll.chunks_exact(2).map(|q| (q[1], q[0])).collect()
        }
    } else {
        matched.iter().map(|(_, x, y, _)| (*y, *x)).collect()
    };
    let mut claims = vec![];
    for ((idx, _, _, cols), (la, lo)) in matched.into_iter().zip(coords) {
        if !(s..=n).contains(&la) || !(w..=e).contains(&lo) {
            continue;
        }
        let mut fields = BTreeMap::new();
        for (k, v) in head.iter().zip(cols.iter()) {
            let t = v.trim();
            if !k.is_empty() && !t.is_empty() {
                fields.insert(k.clone(), Value::String(t.to_string()));
            }
        }
        let fid = id_i.and_then(|i| cols.get(i)).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).unwrap_or_else(|| format!("{idx}"));
        let at = proj.fwd(la, lo);
        for (kind, attrs) in m.apply(&fields, "point") {
            claims.push(Claim { source: m.id.clone(), unit: m.id.clone(), fid: fid.clone(), kind, geom: Geom::Point(at), attrs, priority: m.priority, attrs_only: false });
        }
    }
    if claims.is_empty() {
        return Ok(Got::Nothing(format!("0 rows inside the square from {url}")));
    }
    let n = claims.len();
    Ok(Got::Claims(claims, hit, format!("{n} rows inside the square")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::write::GzEncoder;
    use flate2::Compression;
    use std::io::Write;

    #[test]
    fn decompresses_gzip_csv_and_parses_headers() {
        let csv = b"\xef\xbb\xbfid,lat,lon,species\n1,51.500,-0.100,Quercus\n2,52.000,-0.100,Acer\n";
        let mut enc = GzEncoder::new(Vec::new(), Compression::default());
        enc.write_all(csv).unwrap();
        let gz = enc.finish().unwrap();
        let out = decompress_if_needed(&gz, None, &[".csv"]).unwrap();
        assert_eq!(out, csv);
        let s = String::from_utf8_lossy(&out);
        let mut lines = s.trim_start_matches('\u{feff}').lines();
        let head = delimited::split(lines.next().unwrap(), ',');
        assert_eq!(col_idx(&head, "LAT").unwrap(), 1);
        assert_eq!(col_idx(&head, "lon").unwrap(), 2);
    }
}
