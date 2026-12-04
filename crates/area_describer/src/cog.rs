use crate::net::HttpClient;
use crate::util::{f64_le, u16_le, u32_le, u64_le};
use flate2::read::ZlibDecoder;
use std::io::Read;

struct Tag {
    typ: u16,
    count: u64,
    val_off: u64,
    inline: [u8; 8],
}

pub struct Cog {
    url: String,
    big: bool,
    pub width: usize,
    pub height: usize,
    bits: u16,
    compression: u16,
    predictor: u16,
    sample_fmt: u16,
    tiled: bool,
    tile_w: usize,
    tile_h: usize,
    rows_per_strip: usize,
    offsets_tag: (u16, u64, u64),
    counts_tag: (u16, u64, u64),
    pub transform: [f64; 4],
    head: Vec<u8>,
}

fn type_size(typ: u16) -> u64 {
    match typ {
        1 | 2 | 6 | 7 => 1,
        3 | 8 => 2,
        4 | 9 | 11 => 4,
        5 | 10 | 12 | 16 | 17 | 18 => 8,
        _ => 1,
    }
}

impl Cog {
    pub fn open(http: &HttpClient, url: &str) -> Result<Cog, String> {
        let head = http.get_range(url, 0, 16384)?;
        if head.len() < 16 {
            return Err("COG: truncated header".into());
        }
        let big = match &head[..4] {
            b"II*\0" => false,
            b"II+\0" => true,
            _ => return Err("COG: unsupported TIFF header".into()),
        };
        let mut tags: Vec<(u16, Tag)> = Vec::new();
        if !big {
            let off = u32_le(&head, 4)? as usize;
            let n = u16_le(&head, off).map_err(|_| "COG: IFD past initial range")? as usize;
            let need = off + 2 + n * 12;
            let buf = if need <= head.len() { head.clone() } else { http.get_range(url, 0, need as u64)? };
            for i in 0..n {
                let p = off + 2 + i * 12;
                let id = u16_le(&buf, p)?;
                let typ = u16_le(&buf, p + 2)?;
                let count = u32_le(&buf, p + 4)? as u64;
                let val_off = u32_le(&buf, p + 8)? as u64;
                let mut inline = [0u8; 8];
                inline[..4].copy_from_slice(&buf[p + 8..p + 12]);
                tags.push((id, Tag { typ, count, val_off, inline }));
            }
        } else {
            let off = u64_le(&head, 8)? as usize;
            let n = u64_le(&head, off).map_err(|_| "COG: BigTIFF IFD past initial range")? as usize;
            let need = off + 8 + n * 20;
            let buf = if need <= head.len() { head.clone() } else { http.get_range(url, 0, need as u64)? };
            for i in 0..n {
                let p = off + 8 + i * 20;
                let id = u16_le(&buf, p)?;
                let typ = u16_le(&buf, p + 2)?;
                let count = u64_le(&buf, p + 4)?;
                let val_off = u64_le(&buf, p + 12)?;
                let mut inline = [0u8; 8];
                inline.copy_from_slice(&buf[p + 12..p + 20]);
                tags.push((id, Tag { typ, count, val_off, inline }));
            }
        }
        let get = |id: u16| tags.iter().find(|(k, _)| *k == id).map(|(_, t)| t);
        let scalar = |id: u16| -> Option<u64> {
            let t = get(id)?;
            Some(match t.typ {
                3 => u16_le(&t.inline, 0).ok()? as u64,
                4 => u32_le(&t.inline, 0).ok()? as u64,
                16 => u64_le(&t.inline, 0).ok()?,
                _ => t.val_off,
            })
        };
        let width = scalar(256).ok_or("COG: missing width")? as usize;
        let height = scalar(257).ok_or("COG: missing height")? as usize;
        let bits = scalar(258).unwrap_or(8) as u16;
        let compression = scalar(259).unwrap_or(1) as u16;
        let predictor = scalar(317).unwrap_or(1) as u16;
        let sample_fmt = scalar(339).unwrap_or(1) as u16;
        let tiled = get(324).is_some();
        let (tile_w, tile_h, rows_per_strip, offsets_tag, counts_tag) = if tiled {
            let tw = scalar(322).ok_or("COG: missing tile_w")? as usize;
            let th = scalar(323).ok_or("COG: missing tile_h")? as usize;
            let ot = get(324).ok_or("COG: missing tile offsets")?;
            let ct = get(325).ok_or("COG: missing tile counts")?;
            (tw, th, 0, (ot.typ, ot.count, ot.val_off), (ct.typ, ct.count, ct.val_off))
        } else {
            let rps = scalar(278).unwrap_or(height as u64) as usize;
            let ot = get(273).ok_or("COG: missing strip offsets")?;
            let ct = get(279).ok_or("COG: missing strip counts")?;
            (0, 0, rps, (ot.typ, ot.count, ot.val_off), (ct.typ, ct.count, ct.val_off))
        };
        let read_f64s = |t: &Tag| -> Result<Vec<f64>, String> {
            let len = t.count * 8;
            let bytes = if t.val_off + len <= head.len() as u64 {
                head[t.val_off as usize..(t.val_off + len) as usize].to_vec()
            } else {
                http.get_range(url, t.val_off, len)?
            };
            (0..t.count as usize).map(|i| f64_le(&bytes, i * 8)).collect()
        };
        let scale = read_f64s(get(33550).ok_or("COG: missing ModelPixelScaleTag")?)?;
        let tie = read_f64s(get(33922).ok_or("COG: missing ModelTiepointTag")?)?;
        if scale.len() < 2 || tie.len() < 6 || scale[0] <= 0.0 || scale[1] <= 0.0 {
            return Err("COG: invalid geotransform".into());
        }
        let transform = [tie[3] - tie[0] * scale[0], tie[4] + tie[1] * scale[1], scale[0], scale[1]];
        Ok(Cog { url: url.to_string(), big, width, height, bits, compression, predictor, sample_fmt, tiled, tile_w, tile_h, rows_per_strip, offsets_tag, counts_tag, transform, head })
    }

    pub fn pixel_of(&self, x: f64, y: f64) -> (f64, f64) {
        ((x - self.transform[0]) / self.transform[2], (self.transform[1] - y) / self.transform[3])
    }

    pub fn window_bounds(&self, x0: f64, y0: f64, x1: f64, y1: f64) -> (usize, usize, usize, usize) {
        let (c0f, r0f) = self.pixel_of(x0, y0);
        let (c1f, r1f) = self.pixel_of(x1, y1);
        let c0 = (c0f.floor() as isize - 1).clamp(0, self.width.saturating_sub(1) as isize) as usize;
        let r0 = (r0f.floor() as isize - 1).clamp(0, self.height.saturating_sub(1) as isize) as usize;
        let c1 = (c1f.ceil() as isize + 1).clamp(c0 as isize + 1, self.width as isize) as usize;
        let r1 = (r1f.ceil() as isize + 1).clamp(r0 as isize + 1, self.height as isize) as usize;
        (c0, r0, c1 - c0, r1 - r0)
    }

    fn read_u64_slice(&self, http: &HttpClient, tag: (u16, u64, u64), start: usize, len: usize) -> Result<Vec<u64>, String> {
        let esz = type_size(tag.0) as usize;
        let inline_max = if self.big { 8 } else { 4 };
        if tag.1 as usize * esz <= inline_max {
            return Ok(vec![tag.2]);
        }
        let off = tag.2 + (start * esz) as u64;
        let bytes_len = (len * esz) as u64;
        let buf = if off + bytes_len <= self.head.len() as u64 {
            self.head[off as usize..(off + bytes_len) as usize].to_vec()
        } else {
            http.get_range(&self.url, off, bytes_len)?
        };
        (0..len).map(|i| match esz {
            2 => u16_le(&buf, i * 2).map(u64::from),
            4 => u32_le(&buf, i * 4).map(u64::from),
            _ => u64_le(&buf, i * 8),
        }).collect()
    }

    fn decode_block(&self, raw: &[u8], w: usize, h: usize) -> Result<Vec<u8>, String> {
        let mut buf = match self.compression {
            1 => raw.to_vec(),
            8 | 32946 => {
                let mut dec = ZlibDecoder::new(raw);
                let mut out = Vec::with_capacity(w * h * (self.bits as usize / 8));
                dec.read_to_end(&mut out).map_err(|e| format!("COG deflate: {e}"))?;
                out
            }
            c => return Err(format!("COG: unsupported compression {c}")),
        };
        let bpp = (self.bits / 8) as usize;
        let need = w.checked_mul(h).and_then(|n| n.checked_mul(bpp)).ok_or("COG: block size overflow")?;
        if buf.len() < need {
            return Err(format!("COG: truncated block ({} < {need} bytes)", buf.len()));
        }
        if self.predictor == 2 {
            for r in 0..h {
                let row = &mut buf[r * w * bpp..(r + 1) * w * bpp];
                if bpp == 1 {
                    for i in 1..w { row[i] = row[i].wrapping_add(row[i - 1]); }
                } else {
                    for i in bpp..row.len() { row[i] = row[i].wrapping_add(row[i - bpp]); }
                }
            }
        } else if self.predictor == 3 && bpp == 4 {
            let mut dst = vec![0u8; need];
            for r in 0..h {
                let s = &mut buf[r * w * 4..(r + 1) * w * 4];
                for i in 1..s.len() { s[i] = s[i].wrapping_add(s[i - 1]); }
                for c in 0..w {
                    for k in 0..4 {
                        dst[(r * w + c) * 4 + (3 - k)] = s[k * w + c];
                    }
                }
            }
            buf = dst;
        }
        Ok(buf)
    }

    fn for_each_tile(&self, http: &HttpClient, c0: usize, r0: usize, w: usize, h: usize, mut f: impl FnMut(&[u8], usize, usize, usize, usize, usize, usize)) -> Result<(), String> {
        let ntx = self.width.div_ceil(self.tile_w);
        let (tx0, tx1) = (c0 / self.tile_w, (c0 + w - 1) / self.tile_w);
        let (ty0, ty1) = (r0 / self.tile_h, (r0 + h - 1) / self.tile_h);
        for ty in ty0..=ty1 {
            let idx0 = ty * ntx + tx0;
            let n = tx1 - tx0 + 1;
            let offs = self.read_u64_slice(http, self.offsets_tag, idx0, n)?;
            let cnts = self.read_u64_slice(http, self.counts_tag, idx0, n)?;
            for (k, tx) in (tx0..=tx1).enumerate() {
                if cnts[k] == 0 { continue; }
                let raw = http.get_range(&self.url, offs[k], cnts[k])?;
                let tile = self.decode_block(&raw, self.tile_w, self.tile_h)?;
                let (ox, oy) = (tx * self.tile_w, ty * self.tile_h);
                let (y0, y1) = (oy.max(r0), (oy + self.tile_h).min(r0 + h));
                let (x0, x1) = (ox.max(c0), (ox + self.tile_w).min(c0 + w));
                f(&tile, ox, oy, x0, x1, y0, y1);
            }
        }
        Ok(())
    }

    pub fn read_window_u8(&self, http: &HttpClient, c0: usize, r0: usize, w: usize, h: usize) -> Result<Vec<u8>, String> {
        if self.bits != 8 {
            return Err(format!("COG: expected 8-bit, got {}", self.bits));
        }
        if w == 0 || h == 0 || c0 + w > self.width || r0 + h > self.height {
            return Err("COG: window out of bounds".into());
        }
        let mut out = vec![0u8; w * h];
        if self.tiled {
            self.for_each_tile(http, c0, r0, w, h, |tile, ox, oy, x0, x1, y0, y1| {
                for y in y0..y1 {
                    let dst = (y - r0) * w + (x0 - c0);
                    let src = (y - oy) * self.tile_w + (x0 - ox);
                    out[dst..dst + (x1 - x0)].copy_from_slice(&tile[src..src + (x1 - x0)]);
                }
            })?;
        } else {
            let s0 = r0 / self.rows_per_strip;
            let s1 = (r0 + h - 1) / self.rows_per_strip;
            let n = s1 - s0 + 1;
            let offs = self.read_u64_slice(http, self.offsets_tag, s0, n)?;
            let cnts = self.read_u64_slice(http, self.counts_tag, s0, n)?;
            let valid: Vec<(usize, u64, u64)> = (0..n).filter(|&k| cnts[k] > 0).map(|k| (s0 + k, offs[k], cnts[k])).collect();
            if valid.is_empty() { return Ok(out); }
            let lo = valid.iter().map(|v| v.1).min().unwrap();
            let hi = valid.iter().map(|v| v.1 + v.2).max().unwrap();
            let span = hi.saturating_sub(lo);
            let bulk = (span <= 8 * 1024 * 1024).then(|| http.get_range(&self.url, lo, span)).transpose()?;
            for (si, off, cnt) in valid {
                let raw_owned;
                let raw: &[u8] = if let Some(b) = &bulk {
                    &b[(off - lo) as usize..(off - lo + cnt) as usize]
                } else {
                    raw_owned = http.get_range(&self.url, off, cnt)?;
                    &raw_owned
                };
                let oy = si * self.rows_per_strip;
                let sh = self.rows_per_strip.min(self.height - oy);
                let strip = self.decode_block(raw, self.width, sh)?;
                let (y0, y1) = (oy.max(r0), (oy + sh).min(r0 + h));
                for y in y0..y1 {
                    let dst = (y - r0) * w;
                    let src = (y - oy) * self.width + c0;
                    out[dst..dst + w].copy_from_slice(&strip[src..src + w]);
                }
            }
        }
        Ok(out)
    }

    pub fn read_window_f32(&self, http: &HttpClient, c0: usize, r0: usize, w: usize, h: usize) -> Result<Vec<f32>, String> {
        if self.bits != 32 || self.sample_fmt != 3 || !self.tiled {
            return Err("COG: expected tiled f32 raster".into());
        }
        if w == 0 || h == 0 || c0 + w > self.width || r0 + h > self.height {
            return Err("COG: window out of bounds".into());
        }
        let mut out = vec![f32::NAN; w * h];
        self.for_each_tile(http, c0, r0, w, h, |tile, ox, oy, x0, x1, y0, y1| {
            for y in y0..y1 {
                for x in x0..x1 {
                    let s = ((y - oy) * self.tile_w + (x - ox)) * 4;
                    out[(y - r0) * w + (x - c0)] = f32::from_le_bytes(tile[s..s + 4].try_into().unwrap());
                }
            }
        })?;
        Ok(out)
    }
}

pub fn quadkey(lat: f64, lon: f64, zoom: u32) -> String {
    let n = (1u64 << zoom) as f64;
    let (fx, fy) = crate::tiles::tile_xy(lat.clamp(-85.0511, 85.0511), lon, zoom);
    let (tx, ty) = (fx.floor().clamp(0.0, n - 1.0) as u64, fy.floor().clamp(0.0, n - 1.0) as u64);
    let mut out = String::with_capacity(zoom as usize);
    for i in (1..=zoom).rev() {
        let m = 1u64 << (i - 1);
        let d = ((tx & m) != 0) as u8 + 2 * (((ty & m) != 0) as u8);
        out.push((b'0' + d) as char);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quadkey_matches_zoom9_tile() {
        assert_eq!(quadkey(35.2050, -80.8400, 9), "032003121");
    }

    #[test]
    fn decode_block_rejects_truncated_data() {
        let c = Cog {
            url: String::new(),
            big: false,
            width: 4,
            height: 4,
            tile_w: 4,
            tile_h: 4,
            rows_per_strip: 4,
            tiled: true,
            bits: 8,
            sample_fmt: 1,
            compression: 1,
            predictor: 2,
            offsets_tag: (0, 0, 0),
            counts_tag: (0, 0, 0),
            transform: [0.0, 0.0, 1.0, 1.0],
            head: Vec::new(),
        };
        assert!(c.decode_block(&[1, 2, 3], 4, 4).is_err());
    }
}
