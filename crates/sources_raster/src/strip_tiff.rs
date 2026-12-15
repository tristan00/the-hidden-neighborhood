//! Large remote GeoTIFFs in Web Mercator (e.g. Meta's 1 m canopy height), read by HTTP range
//! requests: only the strips or tiles over the place are downloaded. TIFF and BigTIFF; deflate or
//! no compression; horizontal predictor; 8-bit or float samples.

use sources_core::Got;
use map::gx::P;
use sources_core::manifest::Manifest;
use sources_core::net;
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

/// TIFF 6.0 (Adobe, 1992), BigTIFF (Aware Systems, "BigTIFF File Format Proposal") and GeoTIFF 1.0
/// (OGC 19-008r4) numbers
mod spec {
    /// header version that marks a BigTIFF (TIFF 6.0 has 42)
    pub const BIGTIFF_VERSION: u64 = 43;

    /// where the parts of a header and of a directory entry are, in bytes (TIFF 6.0 section 2,
    /// "Image File Directory"; BigTIFF widens offsets and counts to 8 bytes)
    pub struct Layout {
        /// position and size of the first directory's offset in the header, and of every offset
        pub ifd_offset_at: usize,
        pub offset_bytes: usize,
        /// size of a directory's entry count, and of one entry
        pub entry_count_bytes: u64,
        pub entry_bytes: u64,
        /// position of an entry's value (or value offset); values up to `offset_bytes` sit there
        pub value_at: usize,
    }
    pub const CLASSIC: Layout = Layout { ifd_offset_at: 4, offset_bytes: 4, entry_count_bytes: 2, entry_bytes: 12, value_at: 8 };
    pub const BIG: Layout = Layout { ifd_offset_at: 8, offset_bytes: 8, entry_count_bytes: 8, entry_bytes: 20, value_at: 12 };
    /// an entry's tag, field type and count positions (the count is `offset_bytes` long)
    pub const ENTRY_TYPE_AT: usize = 2;
    pub const ENTRY_COUNT_AT: usize = 4;

    /// bytes per value of each field type by its number (TIFF 6.0 section 2, BigTIFF types 16-18);
    /// unknown types are read as single bytes
    pub const TYPE_BYTES: [u64; 19] = [1, 1, 1, 2, 4, 8, 1, 1, 2, 4, 8, 4, 8, 1, 1, 1, 8, 8, 8];
    /// field type DOUBLE
    pub const DOUBLE: u64 = 12;

    /// baseline and extension tags (TIFF 6.0 sections 8, 14, 15, 19)
    pub const IMAGE_WIDTH: u16 = 256;
    pub const IMAGE_LENGTH: u16 = 257;
    pub const BITS_PER_SAMPLE: u16 = 258;
    pub const COMPRESSION: u16 = 259;
    pub const STRIP_OFFSETS: u16 = 273;
    pub const ROWS_PER_STRIP: u16 = 278;
    pub const STRIP_BYTE_COUNTS: u16 = 279;
    pub const PREDICTOR: u16 = 317;
    pub const TILE_WIDTH: u16 = 322;
    pub const TILE_LENGTH: u16 = 323;
    pub const TILE_OFFSETS: u16 = 324;
    pub const TILE_BYTE_COUNTS: u16 = 325;
    pub const SAMPLE_FORMAT: u16 = 339;
    /// GeoTIFF tags (OGC 19-008r4, section 7.1)
    pub const MODEL_PIXEL_SCALE: u16 = 33550;
    pub const MODEL_TIEPOINT: u16 = 33922;
    pub const GEO_KEY_DIRECTORY: u16 = 34735;
    /// GeoKeys naming the CRS by EPSG code (OGC 19-008r4, 7.5): ProjectedCRS, GeodeticCRS
    pub const PROJECTED_CRS_KEY: u64 = 3072;
    pub const GEODETIC_CRS_KEY: u64 = 2048;
    /// Compression: none, Deflate (TIFF 6.0 supplement / Adobe), and the older Deflate code
    pub const UNCOMPRESSED: u64 = 1;
    pub const DEFLATE: u64 = 8;
    pub const DEFLATE_OLD: u64 = 32946;
    /// Predictor: horizontal differencing (TIFF 6.0 section 14)
    pub const HORIZONTAL: u64 = 2;
    /// SampleFormat: IEEE floating point (TIFF 6.0 section 19)
    pub const IEEE_FLOAT: u64 = 3;
    /// the default of SampleFormat, Compression and Predictor: unsigned integer, none, none
    pub const DEFAULT_CODE: u64 = 1;
}
use spec::*;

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
        v = (v << u8::BITS) | s[k] as u64;
    }
    v
}

fn parse(url: &str, head: &[u8], fetch: &dyn Fn(u64, u64) -> Result<Vec<u8>>) -> Result<Tiff> {
    let le = &head[0..2] == b"II";
    let magic = rd(head, 2, 2, le);
    let big = magic == BIGTIFF_VERSION;
    let l = if big { &BIG } else { &CLASSIC };
    let ifd = rd(head, l.ifd_offset_at, l.offset_bytes, le);
    let need = |o: u64, n: u64| -> Result<Vec<u8>> {
        if o + n <= head.len() as u64 {
            Ok(head[o as usize..(o + n) as usize].to_vec())
        } else {
            fetch(o, n)
        }
    };
    let (cnt_sz, ent_sz) = (l.entry_count_bytes, l.entry_bytes);
    let cb = need(ifd, cnt_sz)?;
    let n = rd(&cb, 0, cnt_sz as usize, le);
    let ents = need(ifd + cnt_sz, n * ent_sz)?;
    let mut tags = BTreeMap::new();
    let mut doubles = BTreeMap::new();
    for i in 0..n as usize {
        let e = &ents[i * ent_sz as usize..(i + 1) * ent_sz as usize];
        let tag = rd(e, 0, 2, le) as u16;
        // only read tags this reader actually inspects; skipping large unused metadata tags avoids
        // extra HTTP range round trips
        if !matches!(
            tag,
            IMAGE_WIDTH
                | IMAGE_LENGTH
                | BITS_PER_SAMPLE
                | COMPRESSION
                | STRIP_OFFSETS
                | ROWS_PER_STRIP
                | STRIP_BYTE_COUNTS
                | PREDICTOR
                | TILE_WIDTH
                | TILE_LENGTH
                | TILE_OFFSETS
                | TILE_BYTE_COUNTS
                | SAMPLE_FORMAT
                | MODEL_PIXEL_SCALE
                | MODEL_TIEPOINT
                | GEO_KEY_DIRECTORY
        ) {
            continue;
        }
        let ty = rd(e, ENTRY_TYPE_AT, 2, le);
        let count = rd(e, ENTRY_COUNT_AT, l.offset_bytes, le);
        let size = TYPE_BYTES.get(ty as usize).copied().unwrap_or(1);
        let total = count * size;
        let inline = l.offset_bytes as u64;
        let data = if total <= inline {
            e[l.value_at..][..total as usize].to_vec()
        } else {
            let off = rd(e, l.value_at, l.offset_bytes, le);
            need(off, total)?
        };
        if ty == DOUBLE {
            let n = std::mem::size_of::<f64>();
            doubles.insert(tag, (0..count as usize).map(|k| f64::from_bits(rd(&data, k * n, n, le))).collect());
        } else {
            tags.insert(tag, (0..count as usize).map(|k| rd(&data, k * size as usize, size as usize, le)).collect());
        }
    }
    if !tags.contains_key(&IMAGE_WIDTH) {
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
            let (iw, ih) = (g(IMAGE_WIDTH).unwrap() as usize, g(IMAGE_LENGTH).context("height")? as usize);
            // a file that does not state its sample size is read as one byte a sample
            let bits = g(BITS_PER_SAMPLE).unwrap_or(u8::BITS as u64);
            let comp = g(COMPRESSION).unwrap_or(DEFAULT_CODE);
            let pred = g(PREDICTOR).unwrap_or(DEFAULT_CODE);
            let fmt = g(SAMPLE_FORMAT).unwrap_or(DEFAULT_CODE);
            let scale = t.doubles.get(&MODEL_PIXEL_SCALE).context("no pixel scale")?;
            let tie = t.doubles.get(&MODEL_TIEPOINT).context("no tiepoint")?;
            let geo = t.tags.get(&GEO_KEY_DIRECTORY).cloned().unwrap_or_default();
            let epsg = geo.chunks(4).find(|k| k[0] == PROJECTED_CRS_KEY || k[0] == GEODETIC_CRS_KEY).map(|k| k[3] as u32).unwrap_or(0);
            if epsg != p.epsg {
                bail!("{url}: EPSG {epsg}, manifest says {}", p.epsg);
            }
            let (x0, y0, sx, sy) = (tie[3], tie[4], scale[0], scale[1]);
            // pixel window over the place
            let c0 = (((mw - x0) / sx).floor().max(0.0) as usize).min(iw);
            let c1 = (((me - x0) / sx).ceil().max(0.0) as usize).min(iw);
            let r0 = (((y0 - mn) / sy).floor().max(0.0) as usize).min(ih);
            let r1 = (((y0 - ms) / sy).ceil().max(0.0) as usize).min(ih);
            let bps = (bits / u8::BITS as u64) as usize;
            let tiled = t.tags.contains_key(&TILE_WIDTH);
            let (bw, bh, offs, lens) = if tiled {
                (g(TILE_WIDTH).unwrap() as usize, g(TILE_LENGTH).context("tile length")? as usize, t.tags[&TILE_OFFSETS].clone(), t.tags[&TILE_BYTE_COUNTS].clone())
            } else {
                (iw, g(ROWS_PER_STRIP).unwrap_or(ih as u64) as usize, t.tags[&STRIP_OFFSETS].clone(), t.tags[&STRIP_BYTE_COUNTS].clone())
            };
            let blocks_x = iw.div_ceil(bw);
            let mut vals = vec![f32::NAN; (c1 - c0) * (r1 - r0)];
            let mut wanted: Vec<(usize, usize, u64, u64)> = vec![];
            for br in r0 / bh..=((r1.max(1) - 1) / bh) {
                for bc in c0 / bw..=((c1.max(1) - 1) / bw) {
                    let k = br * blocks_x + bc;
                    wanted.push((br, bc, offs[k], lens[k]));
                }
            }
            // sort by file offset and coalesce adjacent/nearby block ranges to replace dozens of
            // small HTTP Range GETs with a few contiguous fetches
            wanted.sort_by_key(|x| x.2);
            const MAX_GAP: u64 = 64 * 1024;
            const MAX_CHUNK: u64 = 4 * 1024 * 1024;
            let mut groups: Vec<(u64, u64, Vec<(usize, usize, u64, u64)>)> = vec![];
            for item in wanted {
                let end = item.2 + item.3;
                if let Some(last) = groups.last_mut() {
                    let new_end = last.1.max(end);
                    if item.2 <= last.1 + MAX_GAP && new_end - last.0 <= MAX_CHUNK {
                        last.1 = new_end;
                        last.2.push(item);
                        continue;
                    }
                }
                groups.push((item.2, end, vec![item]));
            }
            let fetched_groups: Vec<Result<Vec<(usize, usize, Vec<u8>)>>> = {
                use sources_core::net::NetMap;
                groups.net_map(|(start, end, items)| {
                    let buf = fetch_rng(*start, end - start)?;
                    let mut out = Vec::with_capacity(items.len());
                    for &(br, bc, off, len) in items {
                        let lo = (off - start) as usize;
                        let hi = lo + len as usize;
                        out.push((br, bc, buf[lo..hi].to_vec()));
                    }
                    Ok(out)
                })
            };
            let mut got = Vec::new();
            for g in fetched_groups {
                got.extend(g?);
            }
            for (br, bc, raw) in got {
                let mut dec = vec![];
                if comp == DEFLATE || comp == DEFLATE_OLD {
                    ZlibDecoder::new(&raw[..]).read_to_end(&mut dec)?;
                } else if comp == UNCOMPRESSED {
                    dec = raw;
                } else {
                    bail!("{url}: compression {comp} not supported");
                }
                let row_bytes = bw * bps;
                if pred == HORIZONTAL && bps == 1 {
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
                            (4, IEEE_FLOAT) => f32::from_bits(rd(&dec, o, 4, t.le) as u32),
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
        let &[cw, ch, cx0, cy0, sx, sy, ..] = &h[..] else { bail!("{}: cut header {h:?} is not 6 numbers", m.id) };
        let (cw, ch) = (cw as usize, ch as usize);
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
