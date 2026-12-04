use crate::util::{f64_le, i32_le, u16_le, u32_le, u64_le, unix_ymd};
use std::io::Cursor;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RawPoint {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub class: u8,
    pub ret: u8,
    pub nret: u8,
    pub gps: f64,
}

pub fn decode_las_each(bytes: &[u8], f: &mut dyn FnMut(RawPoint)) -> Result<(), String> {
    if bytes.len() < 227 || &bytes[0..4] != b"LASF" {
        return Err("not a LAS file".into());
    }
    let adjusted_gps = (u16_le(bytes, 6)? & 1) != 0;
    let minor = bytes[25];
    let header_size = u16_le(bytes, 94)? as usize;
    let data_off = u32_le(bytes, 96)? as usize;
    let n_vlr = u32_le(bytes, 100)? as usize;
    let fmt_byte = bytes[104];
    let compressed = fmt_byte & 0x80 != 0 || fmt_byte & 0x40 != 0;
    let fmt = fmt_byte & 0x3f;
    let rec_len = u16_le(bytes, 105)? as usize;
    let mut count = u32_le(bytes, 107)? as u64;
    if minor >= 4 && bytes.len() >= 255 && count == 0 {
        count = u64_le(bytes, 247)?;
    }
    let scale = [f64_le(bytes, 131)?, f64_le(bytes, 139)?, f64_le(bytes, 147)?];
    let offset = [f64_le(bytes, 155)?, f64_le(bytes, 163)?, f64_le(bytes, 171)?];
    if fmt > 10 || rec_len < 20 || data_off > bytes.len() {
        return Err(format!("unsupported LAS point format {fmt} / record {rec_len}"));
    }
    let n = count as usize;
    let ext = fmt >= 6;
    let gps_off = match fmt {
        1 | 3 | 4 | 5 => Some(20),
        6..=10 => Some(22),
        _ => None,
    };
    let mut emit = |raw: &[u8]| {
        for r in raw.chunks_exact(rec_len) {
            let (ret, nret, class) = if ext {
                (r[14] & 0x0f, r[14] >> 4, r[16])
            } else {
                (r[14] & 0x07, (r[14] >> 3) & 0x07, r[15] & 0x1f)
            };
            f(RawPoint {
                x: i32_le(r, 0).unwrap() as f64 * scale[0] + offset[0],
                y: i32_le(r, 4).unwrap() as f64 * scale[1] + offset[1],
                z: i32_le(r, 8).unwrap() as f64 * scale[2] + offset[2],
                class,
                ret,
                nret,
                gps: if adjusted_gps { gps_off.filter(|&o| o + 8 <= rec_len).and_then(|o| f64_le(r, o).ok()).unwrap_or(0.0) } else { 0.0 },
            });
        }
    };
    if compressed {
        let mut o = header_size;
        let mut vlr = None;
        for _ in 0..n_vlr {
            if o + 54 > bytes.len() {
                break;
            }
            let user = &bytes[o + 2..o + 18];
            let rid = u16_le(bytes, o + 18)?;
            let len = u16_le(bytes, o + 20)? as usize;
            let body = o + 54;
            if user.starts_with(b"laszip encoded") && rid == 22204 && body + len <= bytes.len() {
                vlr = Some(laz::LazVlr::from_buffer(&bytes[body..body + len]).map_err(|e| format!("laz vlr: {e}"))?);
            }
            o = body + len;
        }
        let vlr = vlr.ok_or("LAZ file without a LASzip VLR")?;
        let mut cur = Cursor::new(bytes);
        cur.set_position(data_off as u64);
        let mut d = laz::LasZipDecompressor::new(cur, vlr).map_err(|e| format!("laz: {e}"))?;
        const BATCH: usize = 200_000;
        let mut buf = vec![0u8; BATCH.min(n.max(1)) * rec_len];
        let mut left = n;
        while left > 0 {
            let k = left.min(BATCH);
            d.decompress_many(&mut buf[..k * rec_len]).map_err(|e| format!("laz: {e}"))?;
            emit(&buf[..k * rec_len]);
            left -= k;
        }
    } else {
        let end = n.checked_mul(rec_len).and_then(|s| data_off.checked_add(s)).ok_or("LAS header size overflow")?;
        if end > bytes.len() {
            return Err("LAS file is truncated".into());
        }
        emit(&bytes[data_off..end]);
    }
    Ok(())
}

pub fn gps_date(t: f64) -> String {
    unix_ymd(t + 1e9 + 315_964_800.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gps_week_time_without_adjusted_bit_yields_zero_gps() {
        let mut buf = vec![0u8; 227 + 28];
        buf[0..4].copy_from_slice(b"LASF");
        buf[25] = 2;
        buf[94..96].copy_from_slice(&227u16.to_le_bytes());
        buf[96..100].copy_from_slice(&227u32.to_le_bytes());
        buf[104] = 1;
        buf[105..107].copy_from_slice(&28u16.to_le_bytes());
        buf[107..111].copy_from_slice(&1u32.to_le_bytes());
        buf[131..139].copy_from_slice(&1.0f64.to_le_bytes());
        buf[139..147].copy_from_slice(&1.0f64.to_le_bytes());
        buf[147..155].copy_from_slice(&1.0f64.to_le_bytes());
        buf[227 + 20..227 + 28].copy_from_slice(&123_456.0f64.to_le_bytes());
        let mut week = Vec::new();
        decode_las_each(&buf, &mut |p| week.push(p)).unwrap();
        assert_eq!(week[0].gps, 0.0);
        buf[6..8].copy_from_slice(&1u16.to_le_bytes());
        let mut adj = Vec::new();
        decode_las_each(&buf, &mut |p| adj.push(p)).unwrap();
        assert_eq!(adj[0].gps, 123_456.0);
    }
}
