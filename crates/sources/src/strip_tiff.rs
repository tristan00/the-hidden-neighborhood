//! Large remote GeoTIFFs in Web Mercator (e.g. Meta's 1 m canopy height), read by HTTP range
//! requests: only the strips or tiles over the place are downloaded. TIFF and BigTIFF; deflate or
//! no compression; horizontal predictor; 8-bit or float samples.

use super::Got;
use map::gx::P;
use crate::manifest::Manifest;
use crate::net;
use map::proj::{merc, quadkey, tiles_covering, Proj};
use map::raster::Raster;
use anyhow::{bail, Context, Result};
use flate2::read::ZlibDecoder;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::io::Read;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    /// `{quadkey}` is replaced by the quadkey at the manifest's tile_zoom
    url_template: String,
    band: String,
    /// bytes read first to find the directory
    head_bytes: u64,
    epsg: u32,
    /// sample values at or above this are no data
    nodata_from: Option<f64>,
}

struct Tiff {
    big: bool,
    le: bool,
    tags: BTreeMap<u16, Vec<u64>>,
    doubles: BTreeMap<u16, Vec<f64>>,
}

fn rd(b: &[u8], o: usize, n: usize, le: bool) -> u64 {
    let s = &b[o..o + n];
    let mut v = 0u64;
    for i in 0..n {
        let k = if le { n - 1 - i } else { i };
        v = (v << 8) | s[k] as u64;
    }
    v
}

fn parse(url: &str, head: &[u8], fetch: &dyn Fn(u64, u64) -> Result<Vec<u8>>) -> Result<Tiff> {
    let le = &head[0..2] == b"II";
    let magic = rd(head, 2, 2, le);
    let big = magic == 43;
    let ifd = if big { rd(head, 8, 8, le) } else { rd(head, 4, 4, le) };
    let need = |o: u64, n: u64| -> Result<Vec<u8>> {
        if o + n <= head.len() as u64 {
            Ok(head[o as usize..(o + n) as usize].to_vec())
        } else {
            fetch(o, n)
        }
    };
    let (cnt_sz, ent_sz) = if big { (8, 20) } else { (2, 12) };
    let cb = need(ifd, cnt_sz)?;
    let n = rd(&cb, 0, cnt_sz as usize, le);
    let ents = need(ifd + cnt_sz, n * ent_sz)?;
    let mut tags = BTreeMap::new();
    let mut doubles = BTreeMap::new();
    for i in 0..n as usize {
        let e = &ents[i * ent_sz as usize..(i + 1) * ent_sz as usize];
        let tag = rd(e, 0, 2, le) as u16;
        let ty = rd(e, 2, 2, le);
        let count = if big { rd(e, 4, 8, le) } else { rd(e, 4, 4, le) };
        let size = match ty {
            1 | 2 | 6 | 7 => 1,
            3 | 8 => 2,
            4 | 9 | 11 => 4,
            5 | 10 | 12 | 16 | 17 | 18 => 8,
            _ => 1,
        };
        let total = count * size;
        let inline = if big { 8 } else { 4 };
        let data = if total <= inline {
            e[if big { 12 } else { 8 }..][..total as usize].to_vec()
        } else {
            let off = if big { rd(e, 12, 8, le) } else { rd(e, 8, 4, le) };
            need(off, total)?
        };
        if ty == 12 {
            doubles.insert(tag, (0..count as usize).map(|k| f64::from_bits(rd(&data, k * 8, 8, le))).collect());
        } else {
            tags.insert(tag, (0..count as usize).map(|k| rd(&data, k * size as usize, size as usize, le)).collect());
        }
    }
    if !tags.contains_key(&256) {
        bail!("{url}: no image width");
    }
    Ok(Tiff { big, le, tags, doubles })
}

pub fn fetch(m: &Manifest, proj: &Proj, half: f64) -> Result<Got> {
    let p: Params = serde_json::from_value(m.params.clone()).with_context(|| format!("{} params", m.id))?;
    let (s, w, n, e) = proj.bbox(half);
    let (mw, ms) = merc(s, w);
    let (me, mn) = merc(n, e);
    let tiles = tiles_covering((s, w, n, e), m.tile_zoom);
    let dir = net::cache_root().join(&m.id);
    // one output grid at the source's own resolution, filled from each file
    let mut out: Option<(usize, usize, Vec<f32>, f64)> = None;
    let mut all_hit = true;
    for (tx, ty) in tiles {
        let url = p.url_template.replace("{quadkey}", &quadkey(tx, ty, m.tile_zoom));
        let key = net::hash8(&url);
        let cut_path = dir.join(format!("{key}_{:.0}_{:.0}_{:.0}_{:.0}.bin", mw, ms, me, mn));
        let fetch_rng = |o: u64, l: u64| net::get_range(&url, o, l);
        let (cut, hit) = net::cached_bytes(&cut_path, || {
            let (head, _) = net::cached_bytes(&dir.join(format!("{key}_head.bin")), || fetch_rng(0, p.head_bytes))?;
            let t = parse(&url, &head, &fetch_rng)?;
            let g = |k: u16| t.tags.get(&k).and_then(|v| v.first().copied());
            let (iw, ih) = (g(256).unwrap() as usize, g(257).context("height")? as usize);
            let bits = g(258).unwrap_or(8);
            let comp = g(259).unwrap_or(1);
            let pred = g(317).unwrap_or(1);
            let fmt = g(339).unwrap_or(1);
            let scale = t.doubles.get(&33550).context("no pixel scale")?;
            let tie = t.doubles.get(&33922).context("no tiepoint")?;
            let geo = t.tags.get(&34735).cloned().unwrap_or_default();
            let epsg = geo.chunks(4).find(|k| k[0] == 3072 || k[0] == 2048).map(|k| k[3] as u32).unwrap_or(0);
            if epsg != p.epsg {
                bail!("{url}: EPSG {epsg}, manifest says {}", p.epsg);
            }
            let (x0, y0, sx, sy) = (tie[3], tie[4], scale[0], scale[1]);
            // pixel window over the place
            let c0 = (((mw - x0) / sx).floor().max(0.0) as usize).min(iw);
            let c1 = (((me - x0) / sx).ceil().max(0.0) as usize).min(iw);
            let r0 = (((y0 - mn) / sy).floor().max(0.0) as usize).min(ih);
            let r1 = (((y0 - ms) / sy).ceil().max(0.0) as usize).min(ih);
            let bps = (bits / 8) as usize;
            let tiled = t.tags.contains_key(&322);
            let (bw, bh, offs, lens) = if tiled {
                (g(322).unwrap() as usize, g(323).context("tile length")? as usize, t.tags[&324].clone(), t.tags[&325].clone())
            } else {
                (iw, g(278).unwrap_or(ih as u64) as usize, t.tags[&273].clone(), t.tags[&279].clone())
            };
            let blocks_x = iw.div_ceil(bw);
            let mut vals = vec![f32::NAN; (c1 - c0) * (r1 - r0)];
            let mut wanted = vec![];
            for br in r0 / bh..=((r1.max(1) - 1) / bh) {
                for bc in c0 / bw..=((c1.max(1) - 1) / bw) {
                    wanted.push((br, bc, br * blocks_x + bc));
                }
            }
            let got: Vec<Result<(usize, usize, Vec<u8>)>> = {
                use rayon::prelude::*;
                wanted.par_iter().map(|&(br, bc, k)| Ok((br, bc, fetch_rng(offs[k], lens[k])?))).collect()
            };
            for g in got {
                let (br, bc, raw) = g?;
                let mut dec = vec![];
                if comp == 8 || comp == 32946 {
                    ZlibDecoder::new(&raw[..]).read_to_end(&mut dec)?;
                } else if comp == 1 {
                    dec = raw;
                } else {
                    bail!("{url}: compression {comp} not supported");
                }
                let row_bytes = bw * bps;
                if pred == 2 && bps == 1 {
                    for r in dec.chunks_mut(row_bytes) {
                        for i in 1..r.len() {
                            r[i] = r[i].wrapping_add(r[i - 1]);
                        }
                    }
                }
                for rr in 0..bh {
                    let y = br * bh + rr;
                    if y < r0 || y >= r1 {
                        continue;
                    }
                    for cc in 0..bw {
                        let x = bc * bw + cc;
                        if x < c0 || x >= c1 {
                            continue;
                        }
                        let o = rr * row_bytes + cc * bps;
                        if o + bps > dec.len() {
                            continue;
                        }
                        let v = match (bps, fmt) {
                            (1, _) => dec[o] as f32,
                            (4, 3) => f32::from_bits(rd(&dec, o, 4, t.le) as u32),
                            (2, _) => rd(&dec, o, 2, t.le) as f32,
                            _ => bail!("{url}: {bits}-bit samples (format {fmt}) not supported"),
                        };
                        vals[(y - r0) * (c1 - c0) + (x - c0)] = v;
                    }
                }
            }
            let _ = t.big;
            let mut b = serde_json::to_vec(&serde_json::json!([c1 - c0, r1 - r0, x0 + c0 as f64 * sx, y0 - r0 as f64 * sy, sx, sy]))?;
            b.push(b'\n');
            for v in vals {
                b.extend(v.to_le_bytes());
            }
            Ok(b)
        })?;
        all_hit &= hit;
        let nl = cut.iter().position(|b| *b == b'\n').context("cut header")?;
        let h: Vec<f64> = serde_json::from_slice(&cut[..nl])?;
        let (cw, ch, cx0, cy0, sx, sy) = (h[0] as usize, h[1] as usize, h[2], h[3], h[4], h[5]);
        let vals: Vec<f32> = cut[nl + 1..].chunks(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
        let (ow, oh) = (((me - mw) / sx).round() as usize, ((mn - ms) / sy).round() as usize);
        let o = out.get_or_insert_with(|| (ow, oh, vec![f32::NAN; ow * oh], sx));
        for y in 0..ch {
            for x in 0..cw {
                let gx = ((cx0 + (x as f64 + 0.5) * sx - mw) / sx).floor();
                let gy = ((mn - (cy0 - (y as f64 + 0.5) * sy)) / sy).floor();
                if gx >= 0.0 && gy >= 0.0 && (gx as usize) < o.0 && (gy as usize) < o.1 {
                    let v = vals[y * cw + x];
                    if !v.is_nan() {
                        o.2[gy as usize * o.0 + gx as usize] = v;
                    }
                }
            }
        }
    }
    let Some((ow, oh, mut vals, _)) = out else { bail!("{}: no file covers the place", m.id) };
    let missing = vals.iter().filter(|v| v.is_nan()).count();
    if missing > 0 {
        bail!("{}: {missing} of {} pixels over the place were not read", m.id, vals.len());
    }
    if let Some(nd) = p.nodata_from {
        for v in vals.iter_mut() {
            if *v as f64 >= nd {
                *v = 0.0;
            }
        }
    }
    Ok(Got::Raster(Raster { source: m.id.clone(), bands: vec![p.band.clone()], w: ow, h: oh, data: vec![map::raster::Band::F32(vals)], merc: [mw, ms, me, mn], proj: *proj, shift: P { x: 0.0, y: 0.0 } }, all_hit, String::new()))
}
