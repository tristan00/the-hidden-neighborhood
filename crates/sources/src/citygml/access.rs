//! How a provider's files are reached, each answer handed on as it arrives:
//! - `grid`: one file per tile of a grid in the provider's coordinates (Bavaria's 2 km
//!   `{e}_{n}.gml`, North Rhine-Westphalia's 1 km tiles), named by `template::fill` from the tile's
//!   lower-left corner `{e}`, `{n}` in metres; a tile the server answers 404 for holds nothing (it is
//!   cached empty: the grid has no file there);
//! - `archive`: one remote ZIP of the whole region, the member of each tile read by byte range;
//! - `stac`: STAC items over the place (`{west}` `{south}` `{east}` `{north}` in degrees), their
//!   assets whose key matches `asset` (ZIPs), the latest item of each footprint;
//! - `box`: one request over the place's box (`{minx}` `{miny}` `{maxx}` `{maxy}` in the provider's
//!   coordinates, or the degrees above), e.g. a WFS answering CityGML;
//! - `pages`: the same request, its answer's `next` link followed (an OGC API of CityJSONFeatures).

use super::Params;
use anyhow::{bail, Context, Result};
use serde_json::Value;
use sources_core::{net, template, zip};
use std::path::Path;

/// what one answer holds: the bytes, and the ZIP members to read when they are an archive
pub struct Body {
    pub bytes: Vec<u8>,
    pub member: Option<String>,
}

/// the place in the provider's coordinates (min x, min y, max x, max y) and in degrees (s, w, n, e)
pub struct Place {
    pub native: [f64; 4],
    pub degrees: (f64, f64, f64, f64),
}

fn req(p: &Params) -> net::Req {
    net::Req { answer_s: p.answer_s, named: true, ..Default::default() }
}

/// GET through the cache; a 404, or the provider's own answer that it holds no such file, is
/// cached as an empty answer
fn get_cached(url: &str, p: &Params, cache: &Path, ext: &str) -> Result<(Vec<u8>, bool)> {
    net::cached_bytes(&cache.join(format!("{}.{ext}", net::hash8(url))), || {
        let b = net::get_req(url, &req(p))?.unwrap_or_default();
        let head = &b[..b.len().min(net::def().soft_error_bytes)];
        match &p.missing {
            Some(m) if String::from_utf8_lossy(head).contains(m.as_str()) => Ok(vec![]),
            _ => Ok(b),
        }
    })
}

fn box_value(pl: &Place, k: &str) -> Option<Value> {
    let (s, w, n, e) = pl.degrees;
    let v = match k {
        "minx" => pl.native[0],
        "miny" => pl.native[1],
        "maxx" => pl.native[2],
        "maxy" => pl.native[3],
        "south" => s,
        "west" => w,
        "north" => n,
        "east" => e,
        _ => return None,
    };
    Some(Value::from(v))
}

/// the lower-left corners of the grid tiles over the place
fn tiles(p: &Params, pl: &Place) -> Result<Vec<(i64, i64)>> {
    let g = p.grid_m.context("access grid/archive needs grid_m")?;
    let [oe, on] = p.grid_origin;
    let idx = |v: f64, o: f64| ((v - o) / g).floor() as i64;
    let mut out = vec![];
    for i in idx(pl.native[0], oe)..=idx(pl.native[2], oe) {
        for j in idx(pl.native[1], on)..=idx(pl.native[3], on) {
            out.push(((oe + i as f64 * g) as i64, (on + j as f64 * g) as i64));
        }
    }
    Ok(out)
}

fn tile_fill(t: &str, e: i64, n: i64) -> Result<String> {
    template::fill(t, &|k| match k {
        "e" => Some(Value::from(e)),
        "n" => Some(Value::from(n)),
        _ => None,
    })
}

/// every answer over the place, each to `each` as it arrives (grid tiles fetched in parallel, as
/// many as one host is asked at once); returns whether all came from the cache
pub fn bodies(p: &Params, pl: &Place, cache: &Path, each: &(dyn Fn(Body) -> Result<()> + Sync)) -> Result<bool> {
    match p.access.as_str() {
        "grid" => {
            let ts = tiles(p, pl)?;
            let mut hit = true;
            for chunk in ts.chunks(net::def().per_host.max(1)) {
                let got: Vec<Result<bool>> = std::thread::scope(|sc| {
                    let hs: Vec<_> = chunk
                        .iter()
                        .map(|&(e, n)| {
                            sc.spawn(move || -> Result<bool> {
                                let url = tile_fill(&p.url, e, n)?;
                                let (bytes, h) = get_cached(&url, p, cache, "tile")?;
                                let member = p.member.as_deref().map(|m| tile_fill(m, e, n)).transpose()?;
                                each(Body { bytes, member }).with_context(|| url.clone())?;
                                Ok(h)
                            })
                        })
                        .collect();
                    hs.into_iter().map(|h| h.join().unwrap_or_else(|_| Err(anyhow::anyhow!("tile fetch panicked")))).collect()
                });
                for g in got {
                    hit &= g?;
                }
            }
            Ok(hit)
        }
        "archive" => {
            let pat = p.member.as_deref().context("access archive needs member")?;
            let mut hit = true;
            for (e, n) in tiles(p, pl)? {
                let want = tile_fill(pat, e, n)?;
                let key = cache.join(format!("{}.member", net::hash8(&format!("{} {want}", p.url))));
                // a member the archive does not hold is cached empty: no tile there
                let (bytes, h) = net::cached_bytes(&key, || {
                    let src = zip::remote(&p.url)?;
                    let ms = zip::members(&src)?;
                    match ms.iter().find(|m| map::claims::matches(Some(&m.name), &want)) {
                        Some(m) => zip::read_member(&src, m, net::def().max_body_bytes),
                        None => Ok(vec![]),
                    }
                })?;
                hit &= h;
                each(Body { bytes, member: None }).with_context(|| format!("{} member {want}", p.url))?;
            }
            Ok(hit)
        }
        "stac" => {
            let pat = p.asset.as_deref().context("access stac needs asset")?;
            let url = template::fill(&p.url, &|k| box_value(pl, k))?;
            let mut items: Vec<Value> = vec![];
            let mut next = Some(url);
            let mut hit = true;
            let mut pages = 0;
            while let Some(u) = next.take() {
                pages += 1;
                if pages > p.max_pages {
                    bail!("more than {} pages of STAC items over the place", p.max_pages);
                }
                let (j, h) = net::cached_json_index(&cache.join(format!("{}.json", net::hash8(&u))), || net::get_json_named(&u))?;
                hit &= h;
                items.extend(j["features"].as_array().cloned().unwrap_or_default());
                next = link(&j, "next");
            }
            // items of one footprint are editions: the latest that holds the asset is read
            let with: Vec<(String, &Value)> = items.iter().filter_map(|it| it["assets"].as_object()?.iter().find(|(k, _)| map::claims::matches(Some(k), pat)).and_then(|(_, a)| Some((a["href"].as_str()?.to_string(), it)))).collect();
            let mut latest: Vec<(String, &Value)> = vec![];
            for (href, it) in with {
                match latest.iter_mut().find(|(_, o)| o["bbox"] == it["bbox"]) {
                    Some(o) if o.1["properties"]["datetime"].as_str() < it["properties"]["datetime"].as_str() => *o = (href, it),
                    Some(_) => {}
                    None => latest.push((href, it)),
                }
            }
            for (href, _) in latest {
                let (bytes, h) = net::cached_bytes(&cache.join(format!("{}.zip", net::hash8(&href))), || net::get_req(&href, &req(p))?.with_context(|| format!("404 from {href}")))?;
                hit &= h;
                each(Body { bytes, member: p.member.clone() }).with_context(|| href.clone())?;
            }
            Ok(hit)
        }
        "box" => {
            let url = template::fill(&p.url, &|k| box_value(pl, k))?;
            let (bytes, h) = net::cached_bytes(&cache.join(format!("{}.box", net::hash8(&url))), || net::get_req(&url, &req(p))?.with_context(|| format!("404 from {url}")))?;
            each(Body { bytes, member: p.member.clone() }).with_context(|| url.clone())?;
            Ok(h)
        }
        "pages" => {
            let mut next = Some(template::fill(&p.url, &|k| box_value(pl, k))?);
            let mut hit = true;
            let mut pages = 0;
            while let Some(u) = next.take() {
                pages += 1;
                if pages > p.max_pages {
                    bail!("more than {} pages over the place", p.max_pages);
                }
                let (bytes, h) = net::cached_bytes(&cache.join(format!("{}.page", net::hash8(&u))), || net::get_req(&u, &req(p))?.with_context(|| format!("404 from {u}")))?;
                hit &= h;
                let j: Value = serde_json::from_slice(&bytes).with_context(|| format!("not JSON from {u}: {}", net::excerpt(&bytes)))?;
                next = link(&j, "next");
                each(Body { bytes, member: None }).with_context(|| u.clone())?;
            }
            Ok(hit)
        }
        a => bail!("access {a} is not one of grid, archive, stac, box, pages"),
    }
}

/// the href of an answer's link of relation `rel`
fn link(j: &Value, rel: &str) -> Option<String> {
    j["links"].as_array()?.iter().find(|l| l["rel"].as_str() == Some(rel))?["href"].as_str().map(String::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// grid tiles over a box, on a grid whose origin is offset (Baden-Wuerttemberg's 2 km tiles
    /// start at odd kilometres of easting), named through the template
    #[test]
    fn grid_tiles_and_names() {
        let p: Params = serde_json::from_value(serde_json::json!({"format": "citygml", "access": "grid", "url": "t/{e/1000}_{n/1000}.zip", "crs": 25832, "grid_m": 2000.0, "grid_origin": [1000.0, 0.0],
            "reproject": {"script": "tools/reproject.py", "python": "python", "packages": []}})).unwrap();
        let pl = Place { native: [512_400.0, 5_401_900.0, 513_600.0, 5_402_100.0], degrees: (0.0, 0.0, 0.0, 0.0) };
        let ts = tiles(&p, &pl).unwrap();
        assert_eq!(ts, vec![(511_000, 5_400_000), (511_000, 5_402_000), (513_000, 5_400_000), (513_000, 5_402_000)]);
        assert_eq!(tile_fill(&p.url, ts[3].0, ts[3].1).unwrap(), "t/513_5402.zip");
    }
}
