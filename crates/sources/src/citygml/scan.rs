//! A CityGML document read as a stream of its top-level members (`core:cityObjectMember`,
//! `wfs:member`, `gml:featureMember`), each handed on as a small document of its own: the
//! declaration and the root's start tag (its namespace declarations) around the member. A
//! national sheet inflates to gigabytes, but one member is one building, so memory stays small.
//! Each member also gets the box of the positions in its `posList`/`pos` elements, so members far
//! from the place are skipped before they are parsed.

use anyhow::{bail, Context, Result};
use std::io::Read;

/// CityGML 2.0 (OGC 12-019), 10.3: building geometries of LoD1 to LoD4 are three-dimensional, so a
/// position list that states no `srsDimension` holds x, y, z triples
pub const CITYGML_DIM: usize = 3;

/// one member: a document holding it, and the box (min x, min y, max x, max y) of its positions
pub struct Member {
    pub doc: Vec<u8>,
    pub bbox: Option<[f64; 4]>,
}

struct Buf<R: Read> {
    r: R,
    b: Vec<u8>,
    eof: bool,
    chunk: usize,
}

impl<R: Read> Buf<R> {
    /// read more; false at the end of the stream
    fn more(&mut self) -> Result<bool> {
        if self.eof {
            return Ok(false);
        }
        let at = self.b.len();
        self.b.resize(at + self.chunk, 0);
        let n = loop {
            match self.r.read(&mut self.b[at..]) {
                Ok(n) => break n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e).context("reading the document"),
            }
        };
        self.b.truncate(at + n);
        self.eof = n == 0;
        Ok(n > 0)
    }
    /// the position of `pat` at or after `from`, reading as needed
    fn find(&mut self, from: usize, pat: &[u8]) -> Result<Option<usize>> {
        let mut s = from;
        loop {
            if let Some(k) = self.b.get(s..).and_then(|t| t.windows(pat.len()).position(|w| w == pat)) {
                return Ok(Some(s + k));
            }
            s = from.max((self.b.len() + 1).saturating_sub(pat.len()));
            if !self.more()? {
                return Ok(None);
            }
        }
    }
    fn starts(&mut self, i: usize, pat: &[u8]) -> Result<bool> {
        while self.b.len() < i + pat.len() {
            if !self.more()? {
                break;
            }
        }
        Ok(self.b.get(i..).is_some_and(|t| t.starts_with(pat)))
    }
    fn expect(&mut self, from: usize, pat: &[u8]) -> Result<usize> {
        self.find(from, pat)?.with_context(|| format!("unterminated markup: {} missing", String::from_utf8_lossy(pat)))
    }
    /// the end ('>') of the start or end tag opened at `i`, quotes respected
    fn tag_end(&mut self, i: usize) -> Result<usize> {
        let mut q = 0u8;
        let mut k = i;
        loop {
            if k >= self.b.len() && !self.more()? {
                bail!("unterminated tag at byte {i} of the buffer");
            }
            let c = self.b[k];
            if q != 0 {
                if c == q {
                    q = 0;
                }
            } else if c == b'"' || c == b'\'' {
                q = c;
            } else if c == b'>' {
                return Ok(k);
            }
            k += 1;
        }
    }
}

/// what markup starts at a '<'
enum Mark {
    /// a comment, CDATA section, processing instruction or declaration, ending at the index given
    Skip(usize),
    End(usize),
    /// a start tag: its end, whether it closes itself, its local name and its srsDimension
    Start(usize, bool, String, Option<usize>),
}

fn mark<R: Read>(f: &mut Buf<R>, i: usize) -> Result<Mark> {
    for (open, close) in [(&b"<!--"[..], &b"-->"[..]), (b"<![CDATA[", b"]]>"), (b"<?", b"?>")] {
        if f.starts(i, open)? {
            return Ok(Mark::Skip(f.expect(i + open.len(), close)? + close.len() - 1));
        }
    }
    if f.starts(i, b"<!")? {
        return Ok(Mark::Skip(f.tag_end(i)?));
    }
    let e = f.tag_end(i)?;
    if f.b[i + 1] == b'/' {
        return Ok(Mark::End(e));
    }
    let tag = &f.b[i + 1..e];
    let qname: String = tag.iter().take_while(|c| !c.is_ascii_whitespace() && **c != b'/').map(|&c| c as char).collect();
    let local = qname.rsplit(':').next().unwrap_or("").to_string();
    let t = String::from_utf8_lossy(tag);
    let dim = t.split("srsDimension=").nth(1).and_then(|r| r.trim_start_matches(['"', '\'']).split(['"', '\'']).next()).and_then(|d| d.trim().parse().ok());
    Ok(Mark::Start(e, tag.last() == Some(&b'/'), local, dim))
}

/// Every top-level member of the document in `r`, in order, to `each`. Unterminated markup is an
/// error (a truncated download is never read as a shorter document).
pub fn members(r: impl Read, chunk: usize, each: &mut dyn FnMut(Member) -> Result<()>) -> Result<()> {
    let mut f = Buf { r, b: vec![], eof: false, chunk };
    // the prolog: the declaration is kept, comments and the doctype skipped, up to the root
    let mut i = 0;
    let mut decl: Vec<u8> = vec![];
    let (root_tag, root_q) = loop {
        let Some(k) = f.find(i, b"<")? else { bail!("no root element") };
        match mark(&mut f, k)? {
            Mark::Skip(e) => {
                if f.b[k..].starts_with(b"<?xml ") {
                    decl = f.b[k..=e].to_vec();
                }
                i = e + 1;
            }
            Mark::End(_) => bail!("an end tag before the root element"),
            Mark::Start(e, closed, _, _) => {
                if closed {
                    return Ok(());
                }
                let q: String = f.b[k + 1..e].iter().take_while(|c| !c.is_ascii_whitespace() && **c != b'/').map(|&c| c as char).collect();
                let tag = f.b[k..=e].to_vec();
                i = e + 1;
                break (tag, q);
            }
        }
    };
    let root_dim = String::from_utf8_lossy(&root_tag).split("srsDimension=").nth(1).and_then(|r| r.trim_start_matches(['"', '\'']).split(['"', '\'']).next()?.trim().parse().ok()).unwrap_or(CITYGML_DIM);
    let close = format!("</{root_q}>");
    loop {
        // drop what is read: the buffer holds one member at a time
        f.b.drain(..i);
        let Some(k) = f.find(0, b"<")? else { bail!("the document ends inside its root element") };
        let mut start = k;
        let (mut depth, mut dims) = (0usize, vec![root_dim]);
        let mut bbox: Option<[f64; 4]> = None;
        let mut at = k;
        loop {
            match mark(&mut f, at)? {
                // a comment between members belongs to none
                Mark::Skip(e) if depth == 0 => {
                    start = f.expect(e + 1, b"<")?;
                    at = start;
                    continue;
                }
                Mark::Skip(e) => at = e + 1,
                Mark::End(e) => {
                    if depth == 0 {
                        // the root's end tag
                        return Ok(());
                    }
                    depth -= 1;
                    dims.pop();
                    at = e + 1;
                }
                Mark::Start(e, closed, local, dim) => {
                    let d = dim.unwrap_or(*dims.last().unwrap_or(&root_dim));
                    at = e + 1;
                    if !closed {
                        depth += 1;
                        dims.push(d);
                        if local == "posList" || local == "pos" {
                            let t = f.expect(at, b"<")?;
                            let nums: Vec<f64> = String::from_utf8_lossy(&f.b[at..t]).split_ascii_whitespace().filter_map(|x| x.parse().ok()).collect();
                            for c in nums.chunks_exact(d.max(2)) {
                                let b = bbox.get_or_insert([c[0], c[1], c[0], c[1]]);
                                *b = [b[0].min(c[0]), b[1].min(c[1]), b[2].max(c[0]), b[3].max(c[1])];
                            }
                            at = t;
                        }
                    }
                }
            }
            if depth == 0 {
                break;
            }
            match f.find(at, b"<")? {
                Some(k) => at = k,
                None => bail!("the document ends inside a member"),
            }
        }
        let mut doc = Vec::with_capacity(decl.len() + root_tag.len() + at - start + close.len());
        doc.extend_from_slice(&decl);
        doc.extend_from_slice(&root_tag);
        doc.extend_from_slice(&f.b[start..at]);
        doc.extend_from_slice(close.as_bytes());
        each(Member { doc, bbox })?;
        i = at;
        if f.b[i..].starts_with(close.as_bytes()) {
            return Ok(());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// members come one by one, read through tiny chunks, with their boxes; comments, CDATA and
    /// self-closed members pass; a truncated document is an error
    #[test]
    fn members_streamed_with_boxes() {
        map::defs::init(&map::defs::test_root());
        let doc = br#"<?xml version="1.0" encoding="UTF-8"?>
<!-- a comment -->
<c:CityModel xmlns:c="urn:c" xmlns:gml="http://www.opengis.net/gml">
 <gml:name>t</gml:name>
 <c:cityObjectMember><b a="x>y"><gml:posList srsDimension="3">10 20 1 30 5 2</gml:posList><![CDATA[<not a tag>]]></b></c:cityObjectMember>
 <!-- between -->
 <c:cityObjectMember><e/><g srsDimension="2"><gml:pos>7 8</gml:pos></g></c:cityObjectMember>
</c:CityModel>"#;
        let mut got = vec![];
        members(&doc[..], 7, &mut |m| {
            got.push((String::from_utf8(m.doc).unwrap(), m.bbox));
            Ok(())
        })
        .unwrap();
        assert_eq!(got.len(), 3, "{got:?}");
        assert!(got[0].0.contains("<gml:name>t</gml:name>") && got[0].1.is_none());
        assert!(got[1].0.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\"?><c:CityModel xmlns:c=\"urn:c\""));
        assert!(got[1].0.ends_with("</c:cityObjectMember></c:CityModel>"));
        assert_eq!(got[1].1, Some([10.0, 5.0, 30.0, 20.0]));
        assert_eq!(got[2].1, Some([7.0, 8.0, 7.0, 8.0]));
        assert!(crate::gml::xml::parse(got[1].0.as_bytes()).is_ok());
        let cut = &doc[..doc.len() - 40];
        assert!(members(cut, 7, &mut |_| Ok(())).is_err());
    }
}
