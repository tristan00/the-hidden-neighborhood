use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use std::process::{Command, Stdio};

const MAX_MEMBER: u64 = 512 * 1024 * 1024;

fn read<const N: usize>(input: &mut impl Read) -> Result<[u8; N], String> {
    let mut bytes = [0; N];
    input.read_exact(&mut bytes).map_err(|e| format!("incomplete ZIP stream: {e}"))?;
    Ok(bytes)
}

fn u16_at(b: &[u8], i: usize) -> u16 { u16::from_le_bytes([b[i], b[i + 1]]) }
fn u32_at(b: &[u8], i: usize) -> u32 { u32::from_le_bytes(b[i..i + 4].try_into().unwrap()) }
fn basename(name: &str) -> &str { name.rsplit(['/', '\\']).next().unwrap_or(name) }

fn selected(input: &mut impl BufRead, wanted: &[String], mut accept: impl FnMut(&str, Vec<u8>)) -> Result<(), String> {
    let mut remaining = wanted.to_vec();
    while !remaining.is_empty() {
        let signature = read::<4>(input)?;
        if matches!(&signature, b"PK\x01\x02" | b"PK\x05\x06") { break }
        if &signature != b"PK\x03\x04" { return Err("invalid ZIP local header".into()) }
        let header = read::<26>(input)?;
        let (flags, method) = (u16_at(&header, 2), u16_at(&header, 4));
        let (mut crc, mut compressed, mut size) = (u32_at(&header, 10), u32_at(&header, 14), u32_at(&header, 18));
        if flags & 1 != 0 || !matches!(method, 0 | 8) || compressed == u32::MAX || method == 0 && flags & 8 != 0 {
            return Err("unsupported ZIP member encoding".into());
        }
        let mut name = vec![0; u16_at(&header, 22) as usize];
        input.read_exact(&mut name).map_err(|e| e.to_string())?;
        let name = String::from_utf8(name).map_err(|e| e.to_string())?;
        let mut extra = vec![0; u16_at(&header, 24) as usize];
        input.read_exact(&mut extra).map_err(|e| e.to_string())?;
        let index = remaining.iter().position(|n| basename(n).eq_ignore_ascii_case(basename(&name)));
        let mut data = Vec::new();
        let mut checksum = flate2::Crc::new();
        let mut consume = |source: &mut dyn Read| -> Result<(), String> {
            let mut buffer = [0; 65536];
            let mut length = 0_u64;
            loop {
                let n = source.read(&mut buffer).map_err(|e| e.to_string())?;
                if n == 0 { break }
                length += n as u64;
                if length > MAX_MEMBER { return Err("ZIP member exceeds byte budget".into()) }
                checksum.update(&buffer[..n]);
                if index.is_some() { data.extend_from_slice(&buffer[..n]); }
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
            let first = read::<4>(input)?;
            crc = if &first == b"PK\x07\x08" { u32::from_le_bytes(read::<4>(input)?) } else { u32::from_le_bytes(first) };
            compressed = u32::from_le_bytes(read::<4>(input)?);
            size = u32::from_le_bytes(read::<4>(input)?);
        }
        if consumed != compressed as u64 || checksum.amount() != size || checksum.sum() != crc { return Err(format!("ZIP checksum or size mismatch: {name}")) }
        if let Some(i) = index {
            let key = remaining.remove(i);
            accept(&key, data);
        }
    }
    if remaining.is_empty() { Ok(()) } else { Err(format!("ZIP missing {} requested members", remaining.len())) }
}

pub fn fetch(url: &str, wanted: &[String], cache: &Path) -> Result<Vec<(String, Vec<u8>)>, String> {
    fetch_session(url, wanted, cache, None)
}

pub fn fetch_session(url: &str, wanted: &[String], cache: &Path, cookies: Option<&Path>) -> Result<Vec<(String, Vec<u8>)>, String> {
    let mut found = Vec::new();
    let mut missing = Vec::new();
    for name in wanted {
        if basename(name).is_empty() || matches!(basename(name), "." | "..") { return Err("invalid ZIP member name".into()) }
        match std::fs::read(cache.join(basename(name))) {
            Ok(bytes) if !bytes.is_empty() => found.push((name.clone(), bytes)),
            _ => missing.push(name.clone()),
        }
    }
    if missing.is_empty() { return Ok(found) }
    crate::net::turn(url)?;
    let mut command = Command::new("curl");
    command.args(["-sSfL", "--connect-timeout", "10", "--max-time", "180", "-A", crate::net::USER_AGENT]);
    if let Some(path) = cookies { command.arg("-b").arg(path).arg("-c").arg(path); }
    let mut child = command.args(["--", url]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|e| e.to_string())?;
    let mut input = BufReader::new(child.stdout.take().ok_or("curl stdout unavailable")?.take(1024 * 1024 * 1024));
    let outcome = selected(&mut input, &missing, |name, bytes| {
        let path = cache.join(basename(name));
        let part = cache.join(format!("{}.part", basename(name)));
        if let Err(e) = std::fs::create_dir_all(cache).and_then(|_| std::fs::write(&part, &bytes)).and_then(|_| std::fs::rename(&part, &path)) {
            eprintln!("area_describer: source member cache: {e}");
        }
        found.push((name.to_owned(), bytes));
    });
    let _ = child.kill();
    let _ = child.wait();
    if let Err(e) = outcome {
        eprintln!("area_describer: partial ZIP source {url}: {e}; retained {} complete requested members", found.len());
        if found.is_empty() { return Err(e) }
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
        let mut crc = flate2::Crc::new(); crc.update(data);
        for n in [crc.sum(), compressed.len() as u32, data.len() as u32] { header.extend_from_slice(&n.to_le_bytes()); }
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
            if corrupt { let n = bytes.len(); bytes[n - 12] ^= 1; } else { bytes.truncate(bytes.len() - 4); }
            let mut accepted = false;
            assert!(selected(&mut Cursor::new(bytes), &["wanted.laz".into()], |_, _| accepted = true).is_err());
            assert!(!accepted);
        }
    }
}
