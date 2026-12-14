//! A table published as one delimited text file (tab or comma separated, a header line naming the
//! columns, fields optionally in double quotes with "" for a quote), alone or as a member of a ZIP
//! archive (read by byte ranges, so only that member is fetched). Publishers that put a new edition
//! in a new dated folder each month are followed through their directory listings (`latest`).
//! The file is cached as fetched; the rows of one place's keys are cached apart, so a rebuild does
//! not read the whole file again.

use super::{Key, Row};
use anyhow::{bail, Context, Result};
use serde::Deserialize;
use serde_json::Value;
use sources_core::lexicon::holds;
use sources_core::{cache, net, zip};
use std::collections::BTreeSet;

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct File {
    /// the file's address (or the archive's), when it does not move
    #[serde(default)]
    url: Option<String>,
    /// or found through directory listings
    #[serde(default)]
    latest: Option<Latest>,
    /// the member of a ZIP archive holding the table
    #[serde(default)]
    member: Option<String>,
    /// the field separator ("\t", ",")
    delimiter: String,
    key_field: String,
    /// the columns kept (the rules' fields); the key is always kept
    columns: Vec<String>,
    /// the largest file (or member) read, bytes
    max_bytes: u64,
}

/// a file in the newest of a publisher's dated folders: from the listing at `listing`, at each
/// step the entry whose name holds the step's pattern (sources_core::lexicon patterns) and sorts
/// last (dated names sort by date), then `file` in the folder reached
#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Latest {
    listing: String,
    steps: Vec<String>,
    file: String,
}

/// the links of an HTML directory listing: (absolute URL, the entry's name)
fn links(base: &str, html: &str) -> Vec<(String, String)> {
    let lower = html.to_lowercase();
    let origin = base.splitn(4, '/').take(3).collect::<Vec<_>>().join("/");
    let mut out = vec![];
    let mut at = 0;
    while let Some(i) = lower[at..].find("href=\"") {
        let s = at + i + "href=\"".len();
        let Some(j) = html[s..].find('"') else { break };
        let href = &html[s..s + j];
        at = s + j;
        let abs = if href.starts_with("http") {
            href.to_string()
        } else if href.starts_with('/') {
            format!("{origin}{href}")
        } else {
            format!("{}/{href}", base.trim_end_matches('/'))
        };
        let name = href.trim_end_matches('/').rsplit('/').next().unwrap_or("").replace("%20", " ");
        out.push((abs.replace(' ', "%20"), name));
    }
    out
}

fn resolve(id: &str, f: &File) -> Result<String> {
    match (&f.url, &f.latest) {
        (Some(u), None) => Ok(u.clone()),
        (None, Some(l)) => {
            let mut at = l.listing.clone();
            for step in &l.steps {
                let path = net::cache_root().join(id).join(format!("listing_{}.html", net::hash8(&at)));
                let (b, _) = cache::cached_page(&path, || net::get(&at))?;
                let html = String::from_utf8_lossy(&b);
                let best = links(&at, &html).into_iter().filter(|(_, n)| !n.is_empty() && holds(step, n)).max_by(|a, b| a.1.cmp(&b.1));
                at = best.with_context(|| format!("{id}: no entry of {at} holds {step}"))?.0;
            }
            Ok(format!("{}/{}", at.trim_end_matches('/'), l.file))
        }
        _ => bail!("{id}: a delimited table gives url or latest, not both or neither"),
    }
}

/// one line's fields; quoted fields may hold the separator
pub fn split(line: &str, sep: char) -> Vec<String> {
    let mut out = vec![];
    let mut cur = String::new();
    let mut quoted = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                cur.push('"');
                chars.next();
            }
            '"' => quoted = !quoted,
            c if c == sep && !quoted => out.push(std::mem::take(&mut cur)),
            c => cur.push(c),
        }
    }
    out.push(cur);
    out
}

/// the rows of a file's text whose key is wanted: (key in normal form, row of the kept columns)
pub fn parse(text: &str, f: &File, wanted: &BTreeSet<String>, key: &Key) -> Result<Vec<(String, Row)>> {
    let sep = f.delimiter.chars().next().context("an empty delimiter")?;
    let mut lines = text.trim_start_matches('\u{feff}').lines();
    let head = split(lines.next().context("an empty file")?, sep);
    let col = |name: &str| head.iter().position(|h| h.trim() == name);
    let k = col(&f.key_field).with_context(|| format!("no column {} in the header {:?}", f.key_field, head))?;
    let cols: Vec<(String, usize)> = f.columns.iter().map(|c| Ok((c.clone(), col(c).with_context(|| format!("no column {c} in the header"))?))).collect::<Result<_>>()?;
    let mut out = vec![];
    for line in lines {
        let v = split(line, sep);
        let Some(kn) = v.get(k).and_then(|x| key.norm(&Value::String(x.clone()))) else { continue };
        if !wanted.contains(&kn) {
            continue;
        }
        let mut row: Row = cols.iter().filter_map(|(c, i)| Some((c.clone(), Value::String(v.get(*i)?.trim().to_string())))).filter(|(_, x)| x.as_str() != Some("")).collect();
        row.insert(f.key_field.clone(), Value::String(v[k].clone()));
        out.push((kn, row));
    }
    Ok(out)
}

/// The rows of the wanted keys, and whether they came from the cache.
pub fn rows(id: &str, f: &File, wanted: &BTreeSet<String>, key: &Key) -> Result<(Vec<(String, Row)>, bool)> {
    let url = resolve(id, f)?;
    let what = format!("{url}#{}", f.member.as_deref().unwrap_or(""));
    let dir = net::cache_root().join(id);
    let keys: Vec<&String> = wanted.iter().collect();
    let place = dir.join(format!("rows_{}.json", net::hash8(&format!("{what}{:?}{:?}{keys:?}", f.columns, f.key_field))));
    let mut file_hit = true;
    let (v, hit) = cache::cached_json_derived(&place, || {
        let (b, h) = cache::cached_bytes(&dir.join(format!("table_{}.txt", net::hash8(&what))), || match &f.member {
            Some(name) => {
                let src = zip::remote(&url)?;
                let m = zip::members(&src)?.into_iter().find(|m| &m.name == name).with_context(|| format!("no member {name} in {url}"))?;
                zip::read_member(&src, &m, f.max_bytes)
            }
            None => {
                let b = net::get(&url)?;
                if b.len() as u64 > f.max_bytes {
                    bail!("{url} is {} bytes, over the {} allowed", b.len(), f.max_bytes);
                }
                Ok(b)
            }
        })?;
        file_hit = h;
        let rows = parse(&String::from_utf8_lossy(&b), f, wanted, key).with_context(|| format!("reading {what}"))?;
        Ok(Value::Array(rows.into_iter().map(|(k, r)| serde_json::json!([k, r])).collect()))
    })?;
    let rows = v.as_array().cloned().unwrap_or_default().into_iter().filter_map(|p| Some((p.get(0)?.as_str()?.to_string(), serde_json::from_value(p.get(1)?.clone()).ok()?))).collect();
    Ok((rows, hit && file_hit))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// a county's dwelling file (tests/data/dwelling_sample.txt: the header and rows of the Franklin
    /// County Auditor's Dwelling.txt, 2026-11-20 appraisal extract): rows are kept for the wanted
    /// parcels, matched without the card suffix, quoted fields unquoted
    #[test]
    fn dwelling_rows_for_wanted_parcels() {
        let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/dwelling_sample.txt")).unwrap();
        let f: File = serde_json::from_value(serde_json::json!({"url": "u", "delimiter": "\t", "key_field": "PARCEL ID", "columns": ["CARD", "EXTWALL", "STYLE", "YRBLT"], "max_bytes": 1})).unwrap();
        let key = Key { form: "digits".into(), first: Some(9) };
        let wanted: BTreeSet<String> = ["010000002".to_string(), "010000009".to_string()].into();
        let rows = parse(&text, &f, &wanted, &key).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].1["EXTWALL"], Value::String("1 - WD/ALUM/VINYL".into()));
        assert_eq!(rows[1].1["STYLE"], Value::String("01 - CONVENTIONAL".into()));
        assert_eq!(split("\"a\"\"b\"\t\"c\td\"\t", '\t'), ["a\"b", "c\td", ""]);
    }

    /// an IIS directory listing's links, absolute, with their entry names
    #[test]
    fn listing_links() {
        let html = r#"<A HREF="/Outside_User_Files/2026/2026-11-20%20Appraisal/">2026-11-20 Appraisal</A><br><A HREF="/Outside_User_Files/2026/2026-11-20 Tax Accounting/">x</A>"#;
        let l = links("https://example.org/Outside_User_Files/2026/", html);
        assert_eq!(l[0], ("https://example.org/Outside_User_Files/2026/2026-11-20%20Appraisal/".to_string(), "2026-11-20 Appraisal".to_string()));
        assert!(holds("appraisal$", &l[0].1) && !holds("appraisal$", &l[1].1));
    }
}
