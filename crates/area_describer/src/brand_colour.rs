use crate::net::HttpClient;
use serde_json::Value;
use std::collections::BTreeMap;

pub(crate) fn sparql(http: &HttpClient, query: &str) -> Result<String, String> {
    let url = format!("https://query.wikidata.org/sparql?query={}", crate::net::enc(query));
    let out = http.get_with_headers(&url, &[("Accept", "application/sparql-results+json")], 60)?;
    Ok(String::from_utf8_lossy(&out).into_owned())
}

fn logo_urls(http: &HttpClient, qids: &[String]) -> Result<BTreeMap<String, String>, String> {
    let mut found = BTreeMap::new();
    for chunk in qids.chunks(60) {
        let values: Vec<String> = chunk.iter().map(|q| format!("wd:{q}")).collect();
        let q = format!("SELECT ?b ?logo WHERE {{ VALUES ?b {{ {} }} ?b wdt:P154 ?logo . }}", values.join(" "));
        let text = sparql(http, &q)?;
        let j: Value = serde_json::from_str(&text).map_err(|e| format!("Wikidata answer: {e}"))?;
        for r in j.get("results").and_then(|r| r.get("bindings")).and_then(Value::as_array).into_iter().flatten() {
            let b = r.get("b").and_then(|v| v.get("value")).and_then(Value::as_str).unwrap_or("");
            let logo = r.get("logo").and_then(|v| v.get("value")).and_then(Value::as_str).unwrap_or("");
            if let Some(qid) = b.rsplit('/').next() {
                if !logo.is_empty() {
                    found.entry(qid.to_string()).or_insert_with(|| logo.to_string());
                }
            }
        }
    }
    Ok(found)
}

fn fetch_thumbnail(http: &HttpClient, url: &str) -> Option<Vec<u8>> {
    let url = format!("{}?width=96", url.replacen("http://", "https://", 1));
    http.get_retry(&url, 30, 3).ok()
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

pub fn palette(px: &[[u8; 4]]) -> Option<([u8; 3], Option<[u8; 3]>)> {
    let solid: Vec<[u8; 3]> = px.iter().filter(|p| p[3] > 200).map(|p| [p[0], p[1], p[2]]).collect();
    let sat = |p: &[u8; 3]| {
        let (mx, mn) = (*p.iter().max().unwrap() as f32, *p.iter().min().unwrap() as f32);
        (mx - mn) / mx.max(1.0)
    };
    let bucket_list = |pool: Vec<[u8; 3]>| -> Vec<([u8; 3], usize)> {
        let mut buckets: BTreeMap<(u8, u8, u8), Vec<[u8; 3]>> = BTreeMap::new();
        for p in pool {
            buckets.entry((p[0] / 32, p[1] / 32, p[2] / 32)).or_default().push(p);
        }
        let mut ranked: Vec<([u8; 3], usize)> = buckets.into_values().map(|members| {
            let n = members.len() as u32;
            let avg = |i: usize| (members.iter().map(|p| p[i] as u32).sum::<u32>() / n) as u8;
            ([avg(0), avg(1), avg(2)], members.len())
        }).collect();
        ranked.sort_by(|a, b| b.1.cmp(&a.1).then(b.0.cmp(&a.0)));
        ranked
    };
    let dist = |a: [u8; 3], b: [u8; 3]| {
        let (dr, dg, db) = (a[0] as f32 - b[0] as f32, a[1] as f32 - b[1] as f32, a[2] as f32 - b[2] as f32);
        (dr * dr + dg * dg + db * db).sqrt()
    };
    let colourful: Vec<[u8; 3]> = solid.iter().copied().filter(|p| sat(p) > 0.35 && *p.iter().max().unwrap() > 60).collect();
    let ranked = if colourful.len() >= 20 {
        bucket_list(colourful)
    } else {
        let dark: Vec<[u8; 3]> = solid.iter().copied().filter(|p| *p.iter().max().unwrap() < 200).collect();
        if dark.len() >= 20 { bucket_list(dark) } else { return None }
    };
    let primary = ranked.first()?.0;
    let secondary = ranked.iter().skip(1)
        .find(|&&(c, n)| n >= 15 && dist(primary, c) >= 75.0)
        .map(|&(c, _)| c)
        .or_else(|| {
            let other = bucket_list(solid.into_iter().filter(|p| *p.iter().max().unwrap() < 245).collect());
            other.into_iter().find(|&(c, n)| n >= 20 && dist(primary, c) >= 90.0).map(|(c, _)| c)
        });
    Some((primary, secondary))
}

pub fn add_brand_colours(http: &HttpClient, a: &mut area::Area) -> Result<usize, String> {
    let mut qids: Vec<String> = a.businesses.iter().filter(|b| (b.brand_colour.is_none() || b.secondary_colour.is_none()) && b.brand_wikidata.starts_with('Q')).map(|b| b.brand_wikidata.clone()).collect();
    qids.sort();
    qids.dedup();
    if qids.is_empty() {
        return Ok(0);
    }
    let urls = logo_urls(http, &qids)?;
    let mut colours: BTreeMap<String, ([u8; 3], Option<[u8; 3]>)> = BTreeMap::new();
    for q in &qids {
        if let Some(u) = urls.get(q) {
            if let Some(c) = fetch_thumbnail(http, u).and_then(|b| decode_rgba(&b)).and_then(|px| palette(&px)) {
                colours.insert(q.clone(), c);
            }
        }
    }
    let mut n = 0;
    for b in a.businesses.iter_mut() {
        if let Some(&(c, sec)) = colours.get(&b.brand_wikidata) {
            if b.brand_colour.is_none() {
                b.brand_colour = Some(c);
                n += 1;
            }
            if b.secondary_colour.is_none() {
                b.secondary_colour = sec;
            }
        }
    }
    Ok(n)
}
