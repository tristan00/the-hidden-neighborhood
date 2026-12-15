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
    /// the position of byte `ch` at or after `from`, reading as needed
    fn find_byte(&mut self, from: usize, ch: u8) -> Result<Option<usize>> {
        let mut s = from;
        loop {
            if let Some(k) = self.b.get(s..).and_then(|t| t.iter().position(|&c| c == ch)) {
                return Ok(Some(s + k));
            }
            s = self.b.len();
            if !self.more()? {
                return Ok(None);
            }
        }
    }
    /// the position of `pat` at or after `from`, reading as needed
    fn find(&mut self, from: usize, pat: &[u8]) -> Result<Option<usize>> {
        if pat.len() == 1 {
            return self.find_byte(from, pat[0]);
        }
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

/// parse `srsDimension="..."` directly from tag bytes without allocating
fn parse_srs_dim(tag: &[u8]) -> Option<usize> {
    const NEEDLE: &[u8] = b"srsDimension=";
    if tag.len() < NEEDLE.len() + 3 {
        return None;
    }
    let pos = tag.windows(NEEDLE.len()).position(|w| w == NEEDLE)?;
    let rest = &tag[pos + NEEDLE.len()..];
    let q = *rest.first()?;
    if q != b'"' && q != b'\'' {
        return None;
    }
    let inner = &rest[1..];
    let end = inner.iter().position(|&c| c == q)?;
    std::str::from_utf8(&inner[..end]).ok()?.trim().parse().ok()
}

/// what markup starts at a '<'
enum Mark {
    /// a comment, CDATA section, processing instruction or declaration, ending at the index given
    Skip(usize),
    End(usize),
    /// a start tag: its end, whether it closes itself, whether its local name is `posList`/`pos`, and its srsDimension
    Start(usize, bool, bool, Option<usize>),
}

fn mark<R: Read>(f: &mut Buf<R>, i: usize) -> Result<Mark> {
    // fast path: ordinary start or end tag (next byte is not '!' or '?')
    if !f.starts(i + 1, b"!")? && !f.starts(i + 1, b"?")? {
        let e = f.tag_end(i)?;
        if f.b[i + 1] == b'/' {
            return Ok(Mark::End(e));
        }
        let tag = &f.b[i + 1..e];
        let qend = tag.iter().position(|c| c.is_ascii_whitespace() || *c == b'/').unwrap_or(tag.len());
        let qname = &tag[..qend];
        let local = match qname.iter().rposition(|&c| c == b':') {
            Some(c) => &qname[c + 1..],
            None => qname,
        };
        let is_pos = local == b"posList" || local == b"pos";
        let dim = parse_srs_dim(&tag[qend..]);
        return Ok(Mark::Start(e, tag.last() == Some(&b'/'), is_pos, dim));
    }
    for (open, close) in [(&b"<!--"[..], &b"-->"[..]), (b"<![CDATA[", b"]]>"), (b"<?", b"?>")] {
        if f.starts(i, open)? {
            return Ok(Mark::Skip(f.expect(i + open.len(), close)? + close.len() - 1));
        }
    }
    if f.starts(i, b"<!")? {
        return Ok(Mark::Skip(f.tag_end(i)?));
    }
    unreachable!()
}

/// Every top-level member of the document in `r` whose bbox satisfies `want`, in order, to `each`.
/// Unterminated markup is an error (a truncated download is never read as a shorter document).
pub fn members(r: impl Read, chunk: usize, want: &dyn Fn(Option<[f64; 4]>) -> bool, each: &mut dyn FnMut(Member) -> Result<()>) -> Result<()> {
    let mut f = Buf { r, b: vec![], eof: false, chunk };
    // the prolog: the declaration is kept, comments and the doctype skipped, up to the root
    let mut i = 0;
    let mut decl: Vec<u8> = vec![];
    let (root_tag, root_q) = loop {
        let Some(k) = f.find_byte(i, b'<')? else { bail!("no root element") };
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
    let root_dim = parse_srs_dim(&root_tag).unwrap_or(CITYGML_DIM);
    let close = format!("</{root_q}>");
    let mut dims = Vec::with_capacity(16);
    loop {
        // compact consumed bytes once per chunk instead of shifting the whole buffer every member
        if i >= f.chunk {
            f.b.drain(..i);
            i = 0;
        }
        let Some(k) = f.find_byte(i, b'<')? else { bail!("the document ends inside its root element") };
        let mut start = k;
        let mut depth = 0usize;
        dims.clear();
        dims.push(root_dim);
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
                Mark::Start(e, closed, is_pos, dim) => {
                    let d = dim.unwrap_or(*dims.last().unwrap_or(&root_dim));
                    at = e + 1;
                    if !closed {
                        depth += 1;
                        dims.push(d);
                        if is_pos {
                            let t = f.expect(at, b"<")?;
                            let stride = d.max(2);
                            let mut lane = 0usize;
                            let mut x = 0.0f64;
                            let text = std::str::from_utf8(&f.b[at..t]).ok();
                            let lossy;
                            let s: &str = match text {
                                Some(s) => s,
                                None => {
                                    lossy = String::from_utf8_lossy(&f.b[at..t]);
                                    &lossy
                                }
                            };
                            for tok in s.split_ascii_whitespace() {
                                let Ok(v) = tok.parse::<f64>() else { continue };
                                if lane == 0 {
                                    x = v;
                                } else if lane == 1 {
                                    let b = bbox.get_or_insert([x, v, x, v]);
                                    *b = [b[0].min(x), b[1].min(v), b[2].max(x), b[3].max(v)];
                                }
                                lane += 1;
                                if lane == stride {
                                    lane = 0;
                                }
                            }
                            at = t;
                        }
                    }
                }
            }
            if depth == 0 {
                break;
            }
            match f.find_byte(at, b'<')? {
                Some(k) => at = k,
                None => bail!("the document ends inside a member"),
            }
        }
        if want(bbox) {
            let mut doc = Vec::with_capacity(decl.len() + root_tag.len() + at - start + close.len());
            doc.extend_from_slice(&decl);
            doc.extend_from_slice(&root_tag);
            doc.extend_from_slice(&f.b[start..at]);
            doc.extend_from_slice(close.as_bytes());
            each(Member { doc, bbox })?;
        }
        i = at;
        if f.b[i..].starts_with(close.as_bytes()) {
            return Ok(());
        }
    }
}
