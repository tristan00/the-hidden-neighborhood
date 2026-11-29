use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;

use crate::json::Json;

pub(crate) fn sparql(query: &str) -> Result<String, String> {
    let out = Command::new("curl")
        .args(["-s", "-f", "-G", "-m", "60", "-A", crate::fetch::USER_AGENT, "-H", "Accept: application/sparql-results+json", "--data-urlencode"])
        .arg(format!("query={query}"))
        .arg("https://query.wikidata.org/sparql")
        .output()
        .map_err(|e| format!("cannot run curl: {e}"))?;
    if !out.status.success() {
        return Err(format!("Wikidata query failed: {}", out.status));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn logo_urls(qids: &[String]) -> Result<BTreeMap<String, String>, String> {
    let mut found = BTreeMap::new();
    for chunk in qids.chunks(60) {
        let values: Vec<String> = chunk.iter().map(|q| format!("wd:{q}")).collect();
        let q = format!("SELECT ?b ?logo WHERE {{ VALUES ?b {{ {} }} ?b wdt:P154 ?logo . }}", values.join(" "));
        let text = sparql(&q)?;
        let j = crate::json::parse(&text).map_err(|e| format!("Wikidata answer: {e}"))?;
        for r in j.get("results").and_then(|r| r.get("bindings")).and_then(Json::as_arr).into_iter().flatten() {
            let b = r.get("b").and_then(|v| v.get("value")).and_then(Json::as_str).unwrap_or("");
            let logo = r.get("logo").and_then(|v| v.get("value")).and_then(Json::as_str).unwrap_or("");
            if let Some(qid) = b.rsplit('/').next() {
                if !logo.is_empty() {
                    found.entry(qid.to_string()).or_insert_with(|| logo.to_string());
                }
            }
        }
    }
    Ok(found)
}

fn fetch_thumbnail(url: &str, path: &Path) -> bool {
    let url = format!("{}?width=96", url.replacen("http://", "https://", 1));
    Command::new("curl")
        .args(["-s", "-f", "-L", "-m", "30", "--retry", "3", "--retry-delay", "2", "-A", crate::fetch::USER_AGENT, "-o"])
        .arg(path)
        .arg(url)
        .status()
        .is_ok_and(|s| s.success())
}

fn decode_rgba(bytes: &[u8]) -> Option<Vec<[u8; 4]>> {
    let mut dec = png::Decoder::new(std::io::Cursor::new(bytes));
    dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = dec.read_info().ok()?;
    let mut buf = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).ok()?;
    let data = &buf[..info.buffer_size()];
    let px: Vec<[u8; 4]> = match info.color_type {
        png::ColorType::Rgba => data.as_chunks::<4>().0.iter().map(|c| [c[0], c[1], c[2], c[3]]).collect(),
        png::ColorType::Rgb => data.as_chunks::<3>().0.iter().map(|c| [c[0], c[1], c[2], 255]).collect(),
        png::ColorType::GrayscaleAlpha => data.as_chunks::<2>().0.iter().map(|c| [c[0], c[0], c[0], c[1]]).collect(),
        png::ColorType::Grayscale => data.iter().map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::Indexed => return None,
    };
    Some(px)
}

pub fn dominant(px: &[[u8; 4]]) -> Option<[u8; 3]> {
    let solid: Vec<[u8; 3]> = px.iter().filter(|p| p[3] > 200).map(|p| [p[0], p[1], p[2]]).collect();
    let sat = |p: &[u8; 3]| {
        let (mx, mn) = (*p.iter().max().unwrap() as f32, *p.iter().min().unwrap() as f32);
        (mx - mn) / mx.max(1.0)
    };
    let pick = |pool: Vec<[u8; 3]>| -> Option<[u8; 3]> {
        let mut buckets: BTreeMap<(u8, u8, u8), Vec<[u8; 3]>> = BTreeMap::new();
        for p in pool {
            buckets.entry((p[0] / 32, p[1] / 32, p[2] / 32)).or_default().push(p);
        }
        let (_, members) = buckets.into_iter().max_by_key(|(k, v)| (v.len(), *k))?;
        let n = members.len() as u32;
        let avg = |i: usize| (members.iter().map(|p| p[i] as u32).sum::<u32>() / n) as u8;
        Some([avg(0), avg(1), avg(2)])
    };
    let colourful: Vec<[u8; 3]> = solid.iter().copied().filter(|p| sat(p) > 0.35 && *p.iter().max().unwrap() > 60).collect();
    if colourful.len() >= 20 {
        return pick(colourful);
    }
    let dark: Vec<[u8; 3]> = solid.into_iter().filter(|p| *p.iter().max().unwrap() < 200).collect();
    if dark.len() >= 20 {
        return pick(dark);
    }
    None
}

pub fn add_brand_colours(a: &mut area::Area, cache_dir: &Path) -> Result<usize, String> {
    let mut qids: Vec<String> = a.businesses.iter().filter(|b| b.brand_colour.is_none() && b.brand_wikidata.starts_with('Q')).map(|b| b.brand_wikidata.clone()).collect();
    qids.sort();
    qids.dedup();
    if qids.is_empty() {
        return Ok(0);
    }
    let dir = cache_dir.join("brands");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let png_of = |q: &str| dir.join(format!("logo_{q}.png"));
    let none_of = |q: &str| dir.join(format!("logo_{q}.none"));
    let missing: Vec<String> = qids.iter().filter(|q| !png_of(q).exists() && !none_of(q).exists()).cloned().collect();
    if !missing.is_empty() {
        let urls = logo_urls(&missing)?;
        for q in &missing {
            match urls.get(q) {
                None => {
                    let _ = std::fs::write(none_of(q), b"");
                }
                Some(u) => {
                    if !fetch_thumbnail(u, &png_of(q)) {
                        let _ = std::fs::remove_file(png_of(q));
                    }
                    std::thread::sleep(std::time::Duration::from_millis(150));
                }
            }
        }
    }
    let mut colours: BTreeMap<String, [u8; 3]> = BTreeMap::new();
    for q in &qids {
        if let Some(c) = std::fs::read(png_of(q)).ok().and_then(|b| decode_rgba(&b)).and_then(|px| dominant(&px)) {
            colours.insert(q.clone(), c);
        }
    }
    let mut n = 0;
    for b in a.businesses.iter_mut() {
        if b.brand_colour.is_none() {
            if let Some(c) = colours.get(&b.brand_wikidata) {
                b.brand_colour = Some(*c);
                n += 1;
            }
        }
    }
    Ok(n)
}
