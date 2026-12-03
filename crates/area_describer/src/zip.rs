use crate::net::HttpClient;
use crate::util::{u16_le, u32_le, u64_le};
use std::io::{BufRead, BufReader, Read};

const MAX_MEMBER: u64 = 512 * 1024 * 1024;

fn read_exact<const N: usize>(input: &mut impl Read) -> Result<[u8; N], String> {
    let mut bytes = [0; N];
    input.read_exact(&mut bytes).map_err(|e| format!("incomplete ZIP stream: {e}"))?;
    Ok(bytes)
}

fn basename(name: &str) -> &str {
    name.rsplit(['/', '\\']).next().unwrap_or(name)
}

fn inflate_member(method: u16, data: &[u8], expected: Option<usize>) -> Result<Vec<u8>, String> {
    let out = match method {
        0 => data.to_vec(),
        8 => {
            let mut buf = Vec::with_capacity(expected.unwrap_or(0));
            flate2::read::DeflateDecoder::new(data)
                .take(MAX_MEMBER + 1)
                .read_to_end(&mut buf)
                .map_err(|e| format!("zip inflate: {e}"))?;
            if buf.len() as u64 > MAX_MEMBER {
                return Err("ZIP member exceeds byte budget".into());
            }
            buf
        }
        m => return Err(format!("zip: method {m} not supported")),
    };
    if let Some(size) = expected {
        if out.len() != size {
            return Err(format!("zip: expanded {} of {size} bytes", out.len()));
        }
    }
    Ok(out)
}

pub fn unzip_matching(archive: &[u8], pick: impl Fn(&str) -> bool) -> Result<Vec<u8>, String> {
    let lo = archive.len().saturating_sub(22 + 65_535);
    let eocd = (lo..=archive.len().saturating_sub(22))
        .rev()
        .find(|&i| archive.get(i..i + 4) == Some(b"PK\x05\x06"))
        .ok_or("zip: no end of central directory")?;
    let mut cd = u32_le(archive, eocd + 16)? as u64;
    if cd == 0xFFFF_FFFF {
        let loc = eocd.checked_sub(20).filter(|&l| archive.get(l..l + 4) == Some(b"PK\x06\x07")).ok_or("zip64: no locator")?;
        let z = u64_le(archive, loc + 8)? as usize;
        cd = u64_le(archive, z + 48)?;
    }
    let mut i = cd as usize;
    while archive.get(i..i + 4) == Some(b"PK\x01\x02") {
        let method = u16_le(archive, i + 10)?;
        let (mut comp, mut size, mut local) = (u32_le(archive, i + 20)? as u64, u32_le(archive, i + 24)? as u64, u32_le(archive, i + 42)? as u64);
        let (name_len, extra_len, note_len) = (u16_le(archive, i + 28)? as usize, u16_le(archive, i + 30)? as usize, u16_le(archive, i + 32)? as usize);
        let name = std::str::from_utf8(archive.get(i + 46..i + 46 + name_len).ok_or("zip: filename truncated")?).map_err(|e| e.to_string())?;
        if pick(name) {
            if comp == 0xFFFF_FFFF || size == 0xFFFF_FFFF || local == 0xFFFF_FFFF {
                let mut o = i + 46 + name_len;
                let end = o + extra_len;
                while o + 4 <= end {
                    let (id, len) = (u16_le(archive, o)?, u16_le(archive, o + 2)? as usize);
                    if id == 1 {
                        let mut q = o + 4;
                        for v in [&mut size, &mut comp, &mut local] {
                            if *v == 0xFFFF_FFFF {
                                *v = u64_le(archive, q)?;
                                q += 8;
                            }
                        }
                    }
                    o += 4 + len;
                }
            }
            let l = local as usize;
            if archive.get(l..l + 4) != Some(b"PK\x03\x04") {
                return Err("zip: bad local header".into());
            }
            let data = l + 30 + u16_le(archive, l + 26)? as usize + u16_le(archive, l + 28)? as usize;
            let input = archive.get(data..data + comp as usize).ok_or("zip: truncated data")?;
            return inflate_member(method, input, Some(size as usize));
        }
        i += 46 + name_len + extra_len + note_len;
    }
    Err("zip: requested member not found".into())
}

pub fn unzip_first(archive: &[u8]) -> Result<Vec<u8>, String> {
    unzip_matching(archive, |_| true)
}

pub fn fetch_range_members(http: &HttpClient, url: &str, size: u64, pick: impl Fn(&str) -> Option<String>) -> Result<Vec<(String, Vec<u8>)>, String> {
    let tail = http.get_range(url, size.saturating_sub(65536), size.min(65536))?;
    let end = tail.windows(4).rposition(|v| v == b"PK\x05\x06").ok_or("ZIP directory missing")?;
    let directory = http.get_range(url, u32_le(&tail, end + 16)? as u64, u32_le(&tail, end + 12)? as u64)?;
    let mut i = 0;
    let mut files = Vec::new();
    while directory.get(i..i + 4) == Some(b"PK\x01\x02") {
        let (length, extra, note) = (u16_le(&directory, i + 28)? as usize, u16_le(&directory, i + 30)? as usize, u16_le(&directory, i + 32)? as usize);
        let member = std::str::from_utf8(directory.get(i + 46..i + 46 + length).ok_or("ZIP filename truncated")?).map_err(|e| e.to_string())?;
        if let Some(key) = pick(member) {
            let method = u16_le(&directory, i + 10)?;
            let compressed = u32_le(&directory, i + 20)? as u64;
            let uncompressed = u32_le(&directory, i + 24)? as usize;
            let offset = u32_le(&directory, i + 42)? as u64;
            let header = http.get_range(url, offset, 30)?;
            let start = offset + 30 + u16_le(&header, 26)? as u64 + u16_le(&header, 28)? as u64;
            let raw = http.get_range(url, start, compressed)?;
            files.push((key, inflate_member(method, &raw, Some(uncompressed))?));
        }
        i += 46 + length + extra + note;
    }
    Ok(files)
}

fn selected(input: &mut impl BufRead, wanted: &[String], mut accept: impl FnMut(&str, Vec<u8>)) -> Result<(), String> {
    let mut remaining = wanted.to_vec();
    while !remaining.is_empty() {
        let signature = read_exact::<4>(input)?;
        if matches!(&signature, b"PK\x01\x02" | b"PK\x05\x06") {
            break;
        }
        if &signature != b"PK\x03\x04" {
            return Err("invalid ZIP local header".into());
        }
        let header = read_exact::<26>(input)?;
        let (flags, method) = (u16_le(&header, 2)?, u16_le(&header, 4)?);
        let (mut crc, mut compressed, mut size) = (u32_le(&header, 10)?, u32_le(&header, 14)?, u32_le(&header, 18)?);
        if flags & 1 != 0 || !matches!(method, 0 | 8) || compressed == u32::MAX || method == 0 && flags & 8 != 0 {
            return Err("unsupported ZIP member encoding".into());
        }
        let mut name = vec![0; u16_le(&header, 22)? as usize];
        input.read_exact(&mut name).map_err(|e| e.to_string())?;
        let name = String::from_utf8(name).map_err(|e| e.to_string())?;
        let mut extra = vec![0; u16_le(&header, 24)? as usize];
        input.read_exact(&mut extra).map_err(|e| e.to_string())?;
        let index = remaining.iter().position(|n| basename(n).eq_ignore_ascii_case(basename(&name)));
        let mut data = Vec::new();
        let mut checksum = flate2::Crc::new();
        let mut consume = |source: &mut dyn Read| -> Result<(), String> {
            let mut buffer = [0; 65536];
            let mut length = 0_u64;
            loop {
                let n = source.read(&mut buffer).map_err(|e| e.to_string())?;
                if n == 0 {
                    break;
                }
                length += n as u64;
                if length > MAX_MEMBER {
                    return Err("ZIP member exceeds byte budget".into());
                }
                checksum.update(&buffer[..n]);
                if index.is_some() {
                    data.extend_from_slice(&buffer[..n]);
                }
            }
            Ok(())
        };
        let consumed = if method == 8 {
            let mut decoder = flate2::bufread::DeflateDecoder::new(&mut *input);
            consume(&mut decoder)?;
            decoder.total_in()
        } else {
            consume(&mut (&mut *input).take(compressed as u64))?;
            compressed as u64
        };
        if flags & 8 != 0 {
            let first = read_exact::<4>(input)?;
            crc = if &first == b"PK\x07\x08" { u32::from_le_bytes(read_exact::<4>(input)?) } else { u32::from_le_bytes(first) };
            compressed = u32::from_le_bytes(read_exact::<4>(input)?);
            size = u32::from_le_bytes(read_exact::<4>(input)?);
        }
        if consumed != compressed as u64 || checksum.amount() != size || checksum.sum() != crc {
            return Err(format!("ZIP checksum or size mismatch: {name}"));
        }
        if let Some(i) = index {
            let key = remaining.remove(i);
            accept(&key, data);
        }
    }
    if remaining.is_empty() {
        Ok(())
    } else {
        Err(format!("ZIP missing {} requested members", remaining.len()))
    }
}

pub fn fetch_stream(http: &HttpClient, url: &str, wanted: &[String]) -> Result<Vec<(String, Vec<u8>)>, String> {
    fetch_stream_with_cookies(http, url, wanted, None)
}

pub fn fetch_stream_with_cookies(http: &HttpClient, url: &str, wanted: &[String], cookies: Option<&str>) -> Result<Vec<(String, Vec<u8>)>, String> {
    for name in wanted {
        if basename(name).is_empty() || matches!(basename(name), "." | "..") {
            return Err("invalid ZIP member name".into());
        }
    }
    if wanted.is_empty() {
        return Ok(Vec::new());
    }
    let reader = http.get_reader(url, cookies, 180)?;
    let mut input = BufReader::new(reader.take(1024 * 1024 * 1024));
    let mut found = Vec::new();
    let outcome = selected(&mut input, wanted, |name, bytes| found.push((name.to_owned(), bytes)));
    if let Err(e) = outcome {
        eprintln!("area_describer: partial ZIP source {url}: {e}; retained {} complete requested members", found.len());
        if found.is_empty() {
            return Err(e);
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};

    fn member(name: &str, data: &[u8]) -> Vec<u8> {
        let mut compressed = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::fast());
        compressed.write_all(data).unwrap();
        let compressed = compressed.finish().unwrap();
        let mut header = vec![0; 30];
        header[..4].copy_from_slice(b"PK\x03\x04");
        header[6..8].copy_from_slice(&8_u16.to_le_bytes());
        header[8..10].copy_from_slice(&8_u16.to_le_bytes());
        header[26..28].copy_from_slice(&(name.len() as u16).to_le_bytes());
        header.extend_from_slice(name.as_bytes());
        header.extend_from_slice(&compressed);
        header.extend_from_slice(b"PK\x07\x08");
        let mut crc = flate2::Crc::new();
        crc.update(data);
        for n in [crc.sum(), compressed.len() as u32, data.len() as u32] {
            header.extend_from_slice(&n.to_le_bytes());
        }
        header
    }

    #[test]
    fn accepts_complete_requested_members_before_unrelated_truncation() {
        let mut bytes = member("unneeded.ecw", b"other data");
        bytes.extend(member("nested/wanted.ecw", b"valid data"));
        bytes.extend(b"PK\x03\x04");
        let mut found = Vec::new();
        selected(&mut Cursor::new(bytes), &["wanted.ecw".into()], |n, b| found.push((n.to_owned(), b))).unwrap();
        assert_eq!(found, vec![("wanted.ecw".into(), b"valid data".to_vec())]);
    }

    #[test]
    fn never_accepts_members_with_incomplete_or_corrupt_checksums() {
        let bytes = member("wanted.laz", b"point cloud");
        for corrupt in [false, true] {
            let mut bytes = bytes.clone();
            if corrupt {
                let n = bytes.len();
                bytes[n - 12] ^= 1;
            } else {
                bytes.truncate(bytes.len() - 4);
            }
            let mut accepted = false;
            assert!(selected(&mut Cursor::new(bytes), &["wanted.laz".into()], |_, _| accepted = true).is_err());
            assert!(!accepted);
        }
    }
}
