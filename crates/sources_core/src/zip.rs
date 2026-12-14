//! ZIP archives (PKWARE APPNOTE 6.3.10), local or remote: the central directory is read from the
//! end of the file (ZIP64 included), and one member is read by its byte range, so a national
//! download of shapefiles, CityGML or GML costs only the member a place needs. A member that does
//! not inflate to its stated size and CRC-32 is an error, never a partial answer.

use crate::net;
use anyhow::{bail, Context, Result};
use std::io::Read;

/// APPNOTE 4.3.16: end of central directory record signature and fixed length
const EOCD_SIG: u32 = 0x06054b50;
const EOCD_LEN: usize = 22;
/// APPNOTE 4.3.16: the archive comment after the record is at most 65535 bytes
const MAX_COMMENT: usize = 0xffff;
/// APPNOTE 4.3.15 and 4.3.14: ZIP64 end of central directory locator and record
const ZIP64_LOCATOR_SIG: u32 = 0x07064b50;
const ZIP64_LOCATOR_LEN: usize = 20;
const ZIP64_EOCD_SIG: u32 = 0x06064b50;
/// APPNOTE 4.3.12: central directory file header signature and fixed length
const CDIR_SIG: u32 = 0x02014b50;
const CDIR_LEN: usize = 46;
/// APPNOTE 4.3.7: local file header signature and fixed length
const LOCAL_SIG: u32 = 0x04034b50;
const LOCAL_LEN: usize = 30;
/// APPNOTE 4.5.3: the ZIP64 extended information extra field id
const ZIP64_EXTRA: u16 = 0x0001;
/// APPNOTE 4.4.5: compression methods stored and deflated
const STORED: u16 = 0;
const DEFLATED: u16 = 8;
/// a 32-bit or 16-bit field at its maximum says the value is in the ZIP64 field
const U32_MAX: u64 = 0xffff_ffff;
const U16_MAX: u64 = 0xffff;

/// APPNOTE field offsets within the records above (each record's table in section 4.3)
const EOCD_COUNT_AT: usize = 10;
const EOCD_CD_SIZE_AT: usize = 12;
const EOCD_CD_OFFSET_AT: usize = 16;
const ZIP64_LOCATOR_RECORD_AT: usize = 8;
const ZIP64_EOCD_LEN: u64 = 56;
const ZIP64_EOCD_COUNT_AT: usize = 32;
const ZIP64_EOCD_CD_SIZE_AT: usize = 40;
const ZIP64_EOCD_CD_OFFSET_AT: usize = 48;
const CDIR_METHOD_AT: usize = 10;
const CDIR_CRC_AT: usize = 16;
const CDIR_PACKED_AT: usize = 20;
const CDIR_SIZE_AT: usize = 24;
const CDIR_NAME_LEN_AT: usize = 28;
const CDIR_EXTRA_LEN_AT: usize = 30;
const CDIR_COMMENT_LEN_AT: usize = 32;
const CDIR_OFFSET_AT: usize = 42;
const LOCAL_NAME_LEN_AT: usize = 26;
const LOCAL_EXTRA_LEN_AT: usize = 28;
/// an extra field's header: id and length, two bytes each (APPNOTE 4.5.1)
const EXTRA_HEAD: usize = 4;
const U64_BYTES: usize = std::mem::size_of::<u64>();

fn u16_at(b: &[u8], i: usize) -> Result<u16> {
    Ok(u16::from_le_bytes(b.get(i..i + 2).context("zip: truncated record")?.try_into()?))
}
fn u32_at(b: &[u8], i: usize) -> Result<u32> {
    Ok(u32::from_le_bytes(b.get(i..i + 4).context("zip: truncated record")?.try_into()?))
}
fn u64_at(b: &[u8], i: usize) -> Result<u64> {
    Ok(u64::from_le_bytes(b.get(i..i + U64_BYTES).context("zip: truncated record")?.try_into()?))
}

/// one member as the central directory lists it
#[derive(Clone, Debug)]
pub struct Member {
    pub name: String,
    pub method: u16,
    pub crc: u32,
    pub packed: u64,
    pub size: u64,
    pub offset: u64,
}

/// where the bytes come from: a local file's bytes, or a remote file read by ranges
pub enum Source<'a> {
    Bytes(&'a [u8]),
    Url { url: String, len: u64 },
}

impl Source<'_> {
    fn len(&self) -> u64 {
        match self {
            Source::Bytes(b) => b.len() as u64,
            Source::Url { len, .. } => *len,
        }
    }
    fn read(&self, start: u64, n: u64) -> Result<Vec<u8>> {
        match self {
            Source::Bytes(b) => Ok(b.get(start as usize..(start + n) as usize).context("zip: range beyond the file")?.to_vec()),
            Source::Url { url, .. } => net::get_range(url, start, n),
        }
    }
}

/// the members of an archive, from its central directory
pub fn members(src: &Source) -> Result<Vec<Member>> {
    let len = src.len();
    let tail_n = len.min((EOCD_LEN + MAX_COMMENT) as u64);
    let tail = src.read(len - tail_n, tail_n)?;
    let at = (0..=tail.len().saturating_sub(EOCD_LEN)).rev().find(|&i| u32_at(&tail, i).ok() == Some(EOCD_SIG)).context("zip: no end of central directory record")?;
    let (mut count, mut cd_size, mut cd_off) = (u16_at(&tail, at + EOCD_COUNT_AT)? as u64, u32_at(&tail, at + EOCD_CD_SIZE_AT)? as u64, u32_at(&tail, at + EOCD_CD_OFFSET_AT)? as u64);
    if count == U16_MAX || cd_size == U32_MAX || cd_off == U32_MAX {
        let loc = at.checked_sub(ZIP64_LOCATOR_LEN).context("zip: ZIP64 locator missing")?;
        if u32_at(&tail, loc)? != ZIP64_LOCATOR_SIG {
            bail!("zip: ZIP64 locator missing");
        }
        let rec_off = u64_at(&tail, loc + ZIP64_LOCATOR_RECORD_AT)?;
        let rec = src.read(rec_off, ZIP64_EOCD_LEN)?;
        if u32_at(&rec, 0)? != ZIP64_EOCD_SIG {
            bail!("zip: bad ZIP64 end of central directory record");
        }
        count = u64_at(&rec, ZIP64_EOCD_COUNT_AT)?;
        cd_size = u64_at(&rec, ZIP64_EOCD_CD_SIZE_AT)?;
        cd_off = u64_at(&rec, ZIP64_EOCD_CD_OFFSET_AT)?;
    }
    let cd = src.read(cd_off, cd_size)?;
    let mut out = vec![];
    let mut i = 0;
    for _ in 0..count {
        if u32_at(&cd, i)? != CDIR_SIG {
            bail!("zip: bad central directory entry at {i}");
        }
        let method = u16_at(&cd, i + CDIR_METHOD_AT)?;
        let crc = u32_at(&cd, i + CDIR_CRC_AT)?;
        let (mut packed, mut size) = (u32_at(&cd, i + CDIR_PACKED_AT)? as u64, u32_at(&cd, i + CDIR_SIZE_AT)? as u64);
        let (nl, xl, cl) = (u16_at(&cd, i + CDIR_NAME_LEN_AT)? as usize, u16_at(&cd, i + CDIR_EXTRA_LEN_AT)? as usize, u16_at(&cd, i + CDIR_COMMENT_LEN_AT)? as usize);
        let mut offset = u32_at(&cd, i + CDIR_OFFSET_AT)? as u64;
        let name = String::from_utf8_lossy(cd.get(i + CDIR_LEN..i + CDIR_LEN + nl).context("zip: truncated name")?).into_owned();
        // the ZIP64 field holds, in order, those of size, packed size and offset that overflowed
        let mut x = i + CDIR_LEN + nl;
        let xend = x + xl;
        while x + EXTRA_HEAD <= xend {
            let (id, n) = (u16_at(&cd, x)?, u16_at(&cd, x + 2)? as usize);
            if id == ZIP64_EXTRA {
                let mut k = x + EXTRA_HEAD;
                for v in [&mut size, &mut packed, &mut offset] {
                    if *v == U32_MAX {
                        *v = u64_at(&cd, k)?;
                        k += U64_BYTES;
                    }
                }
            }
            x += EXTRA_HEAD + n;
        }
        out.push(Member { name, method, crc, packed, size, offset });
        i = xend + cl;
    }
    Ok(out)
}

/// whether bytes start like a ZIP archive (a local file header, APPNOTE 4.3.7)
pub fn is_zip(b: &[u8]) -> bool {
    u32_at(b, 0).ok() == Some(LOCAL_SIG)
}

/// where a member's packed bytes start in the archive (after its local header)
fn data_start(src: &Source, m: &Member) -> Result<u64> {
    let head = src.read(m.offset, LOCAL_LEN as u64)?;
    if u32_at(&head, 0)? != LOCAL_SIG {
        bail!("zip member {}: bad local header", m.name);
    }
    Ok(m.offset + LOCAL_LEN as u64 + u16_at(&head, LOCAL_NAME_LEN_AT)? as u64 + u16_at(&head, LOCAL_EXTRA_LEN_AT)? as u64)
}

/// a member inflated as it is read, for members too large to hold whole (a national CityGML sheet
/// inflates to gigabytes); the end of the stream fails unless the size and CRC-32 agree
struct Checked<R: Read> {
    inner: R,
    crc: flate2::Crc,
    n: u64,
    size: u64,
    want: u32,
    name: String,
}

impl<R: Read> Read for Checked<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let k = self.inner.read(buf)?;
        if k == 0 && !buf.is_empty() {
            if self.n != self.size || self.crc.sum() != self.want {
                return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, format!("zip member {}: {} bytes inflated with CRC-32 {:08x}, stated {} bytes and {:08x}", self.name, self.n, self.crc.sum(), self.size, self.want)));
            }
        } else {
            self.crc.update(&buf[..k]);
            self.n += k as u64;
        }
        Ok(k)
    }
}

/// a member of a local archive as a stream of its inflated bytes (checked at its end)
pub fn member_reader<'a>(b: &'a [u8], m: &Member) -> Result<Box<dyn Read + 'a>> {
    let start = data_start(&Source::Bytes(b), m)? as usize;
    let packed = b.get(start..start + m.packed as usize).with_context(|| format!("zip member {}: beyond the archive", m.name))?;
    let inner: Box<dyn Read + 'a> = match m.method {
        STORED => Box::new(packed),
        // one byte past the stated size is read so that a member inflating to more fails
        DEFLATED => Box::new(flate2::read::DeflateDecoder::new(packed).take(m.size + 1)),
        x => bail!("zip member {}: compression method {x} is not stored or deflated", m.name),
    };
    Ok(Box::new(Checked { inner, crc: flate2::Crc::new(), n: 0, size: m.size, want: m.crc, name: m.name.clone() }))
}

/// one member's bytes, inflated and checked against its size and CRC-32; at most `max` bytes
pub fn read_member(src: &Source, m: &Member, max: u64) -> Result<Vec<u8>> {
    if m.size > max {
        bail!("zip member {} is {} bytes, over the {max} allowed", m.name, m.size);
    }
    let packed = src.read(data_start(src, m)?, m.packed)?;
    let data = match m.method {
        STORED => packed,
        DEFLATED => {
            let mut v = Vec::with_capacity(m.size as usize);
            flate2::read::DeflateDecoder::new(&packed[..]).take(max + 1).read_to_end(&mut v).with_context(|| format!("inflating {}", m.name))?;
            v
        }
        x => bail!("zip member {}: compression method {x} is not stored or deflated", m.name),
    };
    if data.len() as u64 != m.size {
        bail!("zip member {}: {} bytes inflated, {} stated", m.name, data.len(), m.size);
    }
    let mut crc = flate2::Crc::new();
    crc.update(&data);
    if crc.sum() != m.crc {
        bail!("zip member {}: CRC-32 {:08x}, stated {:08x}", m.name, crc.sum(), m.crc);
    }
    Ok(data)
}

/// a remote archive: its length, from the server's answer to a one-byte range
pub fn remote(url: &str) -> Result<Source<'static>> {
    Ok(Source::Url { url: url.to_string(), len: net::size_of(url)? })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// a two-member archive (one stored, one deflated) recorded by Python's zipfile
    /// (tests/data/two_members.zip, 233 bytes): members listed, read, and a corrupted member refused
    #[test]
    fn members_listed_read_and_checked() {
        let b = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/two_members.zip")).unwrap();
        let src = Source::Bytes(&b);
        let ms = members(&src).unwrap();
        let names: Vec<&str> = ms.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(names, ["a.txt", "dir/b.txt"]);
        assert_eq!(read_member(&src, &ms[0], 1 << 20).unwrap(), b"stored member\n");
        let bt = read_member(&src, &ms[1], 1 << 20).unwrap();
        assert!(bt.starts_with(b"deflated deflated") && bt.len() as u64 == ms[1].size);
        assert!(read_member(&src, &ms[1], 4).is_err(), "a member over the cap is read");
        let mut bad = b.clone();
        let at = ms[0].offset as usize + LOCAL_LEN + ms[0].name.len();
        bad[at] ^= 1;
        assert!(read_member(&Source::Bytes(&bad), &ms[0], 1 << 20).is_err(), "a corrupted member passed its CRC");
        // streamed: the same bytes, and a corrupted member fails at its end
        assert!(is_zip(&b));
        let mut v = vec![];
        member_reader(&b, &ms[1]).unwrap().read_to_end(&mut v).unwrap();
        assert_eq!(v, bt);
        assert!(member_reader(&bad, &ms[0]).unwrap().read_to_end(&mut vec![]).is_err(), "a corrupted streamed member passed its CRC");
    }
}
