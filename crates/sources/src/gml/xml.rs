//! A small XML reader for service answers (WFS GML, STAC-adjacent XML): elements with resolved
//! namespaces, attributes and text, as a tree. No DTDs or external entities (services do not send
//! them); the declared encoding is honoured for UTF-8 and ISO-8859-1 (Spain's Catastro answers in
//! ISO-8859-1), any other is an error, not a guess.

use anyhow::{bail, Context, Result};
use std::collections::BTreeMap;

pub const XSI: &str = "http://www.w3.org/2001/XMLSchema-instance";

#[derive(Debug, Default, Clone)]
pub struct Node {
    /// namespace URI ("" for none) and local name
    pub ns: String,
    pub name: String,
    /// (namespace URI, local name, value); namespace declarations are not attributes
    pub attrs: Vec<(String, String, String)>,
    /// the element's own text (CDATA included), as written
    pub text: String,
    pub kids: Vec<Node>,
}

impl Node {
    pub fn attr(&self, local: &str) -> Option<&str> {
        self.attrs.iter().find(|a| a.1 == local).map(|a| a.2.as_str())
    }
    pub fn attr_ns(&self, ns: &str, local: &str) -> Option<&str> {
        self.attrs.iter().find(|a| a.0 == ns && a.1 == local).map(|a| a.2.as_str())
    }
    pub fn kid(&self, local: &str) -> Option<&Node> {
        self.kids.iter().find(|k| k.name == local)
    }
    /// all text under the element
    pub fn all_text(&self) -> String {
        let mut s = self.text.clone();
        for k in &self.kids {
            s += &k.all_text();
        }
        s
    }
}

/// the document's characters, from its declared encoding
fn decode(b: &[u8]) -> Result<String> {
    let b = b.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(b);
    let head = String::from_utf8_lossy(&b[..b.len().min(super::def().declaration_bytes)]).to_lowercase();
    let enc = head
        .strip_prefix("<?xml")
        .and_then(|h| h.split("?>").next())
        .and_then(|d| d.split("encoding").nth(1))
        .and_then(|e| e.split(['"', '\'']).nth(1))
        .map(|e| e.trim().to_string())
        .unwrap_or_else(|| "utf-8".into());
    match enc.as_str() {
        "utf-8" | "utf8" => String::from_utf8(b.to_vec()).context("document declared UTF-8 is not"),
        // ISO-8859-1 maps each byte to the code point of the same number
        "iso-8859-1" | "latin1" | "iso8859-1" | "latin-1" => Ok(b.iter().map(|&c| c as char).collect()),
        e => bail!("XML encoding {e} is not read"),
    }
}

fn unescape(s: &str) -> Result<String> {
    if !s.contains('&') {
        return Ok(s.to_string());
    }
    let mut o = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        o += &rest[..i];
        let j = rest[i..].find(';').with_context(|| format!("unterminated entity in {}", &rest[i..rest.len().min(i + super::def().entity_excerpt)]))?;
        let ent = &rest[i + 1..i + j];
        match ent {
            "amp" => o.push('&'),
            "lt" => o.push('<'),
            "gt" => o.push('>'),
            "quot" => o.push('"'),
            "apos" => o.push('\''),
            _ if ent.starts_with("#x") || ent.starts_with("#X") => o.push(u32::from_str_radix(&ent[2..], map::units::HEX_RADIX).ok().and_then(char::from_u32).with_context(|| format!("bad character reference &{ent};"))?),
            _ if ent.starts_with('#') => o.push(ent[1..].parse::<u32>().ok().and_then(char::from_u32).with_context(|| format!("bad character reference &{ent};"))?),
            _ => bail!("unknown entity &{ent};"),
        }
        rest = &rest[i + j + 1..];
    }
    o += rest;
    Ok(o)
}

struct Open {
    node: Node,
    /// the qualified name as written, to check the end tag
    qname: String,
    /// prefix -> URI declared on this element
    decl: BTreeMap<String, String>,
}

fn resolve(stack: &[Open], own: &BTreeMap<String, String>, prefix: &str) -> Option<String> {
    if prefix == "xml" {
        return Some("http://www.w3.org/XML/1998/namespace".into());
    }
    own.get(prefix).cloned().or_else(|| stack.iter().rev().find_map(|o| o.decl.get(prefix).cloned()))
}

/// the root element of an XML document
pub fn parse(bytes: &[u8]) -> Result<Node> {
    let s = decode(bytes)?;
    let mut stack: Vec<Open> = vec![];
    let mut root: Option<Node> = None;
    let mut i = 0;
    let b = s.as_bytes();
    let until = |from: usize, pat: &str| -> Result<usize> { s[from..].find(pat).map(|k| from + k).with_context(|| format!("unterminated markup at byte {from}: {pat} missing")) };
    while i < b.len() {
        if b[i] != b'<' {
            let j = s[i..].find('<').map(|k| i + k).unwrap_or(b.len());
            if let Some(top) = stack.last_mut() {
                top.node.text += &unescape(&s[i..j])?;
            } else if !s[i..j].trim().is_empty() {
                bail!("text outside the root element at byte {i}");
            }
            i = j;
            continue;
        }
        let r = &s[i..];
        if r.starts_with("<?") {
            i = until(i, "?>")? + 2;
        } else if r.starts_with("<!--") {
            i = until(i, "-->")? + 3;
        } else if r.starts_with("<![CDATA[") {
            let j = until(i, "]]>")?;
            if let Some(top) = stack.last_mut() {
                top.node.text += &s[i + "<![CDATA[".len()..j];
            }
            i = j + 3;
        } else if r.starts_with("<!") {
            if r[..until(i, ">")? - i].contains('[') {
                bail!("a DTD with an internal subset is not read");
            }
            i = until(i, ">")? + 1;
        } else if r.starts_with("</") {
            let j = until(i, ">")?;
            let name = s[i + 2..j].trim();
            let o = stack.pop().with_context(|| format!("end tag </{name}> with nothing open"))?;
            if o.qname != name {
                bail!("end tag </{name}> closes <{}>", o.qname);
            }
            match stack.last_mut() {
                Some(p) => p.node.kids.push(o.node),
                None => root = Some(o.node),
            }
            i = j + 1;
        } else {
            // a start tag: name, attributes (quoted values may hold '>'), then '>' or '/>'
            let mut j = i + 1;
            while j < b.len() && !b[j].is_ascii_whitespace() && b[j] != b'>' && b[j] != b'/' {
                j += 1;
            }
            let qname = s[i + 1..j].to_string();
            let mut raw: Vec<(String, String)> = vec![];
            let empty;
            loop {
                while j < b.len() && b[j].is_ascii_whitespace() {
                    j += 1;
                }
                if j >= b.len() {
                    bail!("unterminated tag <{qname}");
                }
                if b[j] == b'>' {
                    empty = false;
                    j += 1;
                    break;
                }
                if b[j] == b'/' && b.get(j + 1) == Some(&b'>') {
                    empty = true;
                    j += 2;
                    break;
                }
                let k = j + s[j..].find('=').with_context(|| format!("attribute without value in <{qname}"))?;
                let an = s[j..k].trim().to_string();
                let mut q = k + 1;
                while q < b.len() && b[q].is_ascii_whitespace() {
                    q += 1;
                }
                let quote = *b.get(q).with_context(|| format!("unterminated tag <{qname}"))?;
                if quote != b'"' && quote != b'\'' {
                    bail!("unquoted attribute {an} in <{qname}");
                }
                let end = q + 1 + s[q + 1..].find(quote as char).with_context(|| format!("unterminated attribute {an} in <{qname}"))?;
                raw.push((an, unescape(&s[q + 1..end])?));
                j = end + 1;
            }
            let mut decl = BTreeMap::new();
            for (k, v) in &raw {
                if k == "xmlns" {
                    decl.insert(String::new(), v.clone());
                } else if let Some(p) = k.strip_prefix("xmlns:") {
                    decl.insert(p.to_string(), v.clone());
                }
            }
            let split = |q: &str| -> (String, String) {
                match q.split_once(':') {
                    Some((p, l)) => (p.to_string(), l.to_string()),
                    None => (String::new(), q.to_string()),
                }
            };
            let (p, local) = split(&qname);
            let ns = resolve(&stack, &decl, &p).unwrap_or_default();
            if !p.is_empty() && ns.is_empty() {
                bail!("undeclared namespace prefix {p} on <{qname}>");
            }
            let mut attrs = vec![];
            for (k, v) in raw {
                if k == "xmlns" || k.starts_with("xmlns:") {
                    continue;
                }
                let (ap, al) = split(&k);
                // an unprefixed attribute is in no namespace
                let ans = if ap.is_empty() { String::new() } else { resolve(&stack, &decl, &ap).with_context(|| format!("undeclared namespace prefix {ap} on attribute {k}"))? };
                attrs.push((ans, al, v));
            }
            let node = Node { ns, name: local, attrs, text: String::new(), kids: vec![] };
            if empty {
                match stack.last_mut() {
                    Some(p) => p.node.kids.push(node),
                    None => root = Some(node),
                }
            } else {
                stack.push(Open { node, qname, decl });
            }
            i = j;
        }
        if root.is_some() && stack.is_empty() {
            break;
        }
    }
    if let Some(o) = stack.last() {
        bail!("document ends inside <{}>", o.qname);
    }
    root.context("no root element")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn elements_namespaces_text_and_encodings() {
        map::defs::init(&map::defs::test_root());
        let doc = "<?xml version=\"1.0\" encoding=\"ISO-8859-1\"?>\n<!-- c -->\n<a:R xmlns:a=\"urn:a\" xmlns=\"urn:d\"><x k='1 &gt; 0'>caf\u{e9} &amp; <![CDATA[<b>]]></x><a:y/><z xmlns=\"urn:z\" a:q=\"v\"/></a:R>";
        let bytes: Vec<u8> = doc.chars().map(|c| c as u32 as u8).collect();
        let r = parse(&bytes).unwrap();
        assert_eq!((r.ns.as_str(), r.name.as_str()), ("urn:a", "R"));
        let x = &r.kids[0];
        assert_eq!((x.ns.as_str(), x.text.as_str(), x.attr("k")), ("urn:d", "café & <b>", Some("1 > 0")));
        assert_eq!(r.kids[1].ns, "urn:a");
        assert_eq!(r.kids[2].ns, "urn:z");
        assert_eq!(r.kids[2].attr_ns("urn:a", "q"), Some("v"));
        assert!(parse(b"<a><b></a>").is_err());
        assert!(parse(b"<?xml version='1.0' encoding='Shift_JIS'?><a/>").is_err());
    }
}
