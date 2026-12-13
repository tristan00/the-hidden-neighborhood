//! Mapbox vector tiles (protobuf) decoded to features in longitude/latitude.

use anyhow::{bail, Result};
use serde_json::Value;
use std::collections::BTreeMap;

pub enum Shape {
    Points(Vec<(f64, f64)>),
    Lines(Vec<Vec<(f64, f64)>>),
    /// polygons: each an exterior ring then its holes, as (lon, lat)
    Polygons(Vec<Vec<Vec<(f64, f64)>>>),
}

pub struct Feature {
    pub id: u64,
    pub fields: BTreeMap<String, Value>,
    pub shape: Shape,
}

struct Pb<'a> {
    b: &'a [u8],
    i: usize,
}

impl<'a> Pb<'a> {
    fn varint(&mut self) -> Result<u64> {
        let mut v = 0u64;
        let mut s = 0;
        loop {
            let Some(&c) = self.b.get(self.i) else { bail!("protobuf ends inside a varint") };
            self.i += 1;
            v |= ((c & 0x7f) as u64) << s;
            if c < 0x80 {
                return Ok(v);
            }
            s += 7;
            if s > 63 {
                bail!("protobuf varint too long");
            }
        }
    }
    fn bytes(&mut self) -> Result<&'a [u8]> {
        let n = self.varint()? as usize;
        let Some(s) = self.b.get(self.i..self.i + n) else { bail!("protobuf field runs past its message") };
        self.i += n;
        Ok(s)
    }
    fn fixed(&mut self, n: usize) -> Result<&'a [u8]> {
        let Some(s) = self.b.get(self.i..self.i + n) else { bail!("protobuf fixed field runs past its message") };
        self.i += n;
        Ok(s)
    }
    fn more(&self) -> bool {
        self.i < self.b.len()
    }
    /// (field number, wire type)
    fn key(&mut self) -> Result<(u64, u64)> {
        let k = self.varint()?;
        Ok((k >> 3, k & 7))
    }
    fn skip(&mut self, wire: u64) -> Result<()> {
        match wire {
            0 => {
                self.varint()?;
            }
            1 => {
                self.fixed(8)?;
            }
            2 => {
                self.bytes()?;
            }
            5 => {
                self.fixed(4)?;
            }
            w => bail!("protobuf wire type {w} not supported"),
        }
        Ok(())
    }
}

fn packed(b: &[u8]) -> Result<Vec<u32>> {
    let mut p = Pb { b, i: 0 };
    let mut v = vec![];
    while p.more() {
        v.push(p.varint()? as u32);
    }
    Ok(v)
}

fn zigzag(n: u32) -> i64 {
    ((n >> 1) as i64) ^ -((n & 1) as i64)
}

fn value(b: &[u8]) -> Result<Value> {
    let mut p = Pb { b, i: 0 };
    let mut out = Value::Null;
    while p.more() {
        let (f, w) = p.key()?;
        out = match (f, w) {
            (1, 2) => Value::String(String::from_utf8_lossy(p.bytes()?).to_string()),
            (2, 5) => serde_json::json!(f32::from_le_bytes(p.fixed(4)?.try_into()?) as f64),
            (3, 1) => serde_json::json!(f64::from_le_bytes(p.fixed(8)?.try_into()?)),
            (4, 0) => serde_json::json!(p.varint()? as i64),
            (5, 0) => serde_json::json!(p.varint()?),
            (6, 0) => {
                let v = p.varint()?;
                serde_json::json!(((v >> 1) as i64) ^ -((v & 1) as i64))
            }
            (7, 0) => Value::Bool(p.varint()? != 0),
            (_, w) => {
                p.skip(w)?;
                continue;
            }
        };
    }
    Ok(out)
}

fn signed_area(r: &[(f64, f64)]) -> f64 {
    let mut a = 0.0;
    for i in 0..r.len() {
        let (x0, y0) = r[i];
        let (x1, y1) = r[(i + 1) % r.len()];
        a += x0 * y1 - x1 * y0;
    }
    a / 2.0
}

/// decode one layer of a tile at (z, x, y)
pub fn decode(tile: &[u8], layer: &str, z: u32, x: u32, y: u32) -> Result<Vec<Feature>> {
    let mut t = Pb { b: tile, i: 0 };
    let mut out = vec![];
    while t.more() {
        let (f, w) = t.key()?;
        if (f, w) != (3, 2) {
            t.skip(w)?;
            continue;
        }
        let lb = t.bytes()?;
        let mut l = Pb { b: lb, i: 0 };
        let (mut name, mut keys, mut vals, mut feats, mut extent) = (String::new(), vec![], vec![], vec![], 4096u64);
        while l.more() {
            let (f, w) = l.key()?;
            match (f, w) {
                (1, 2) => name = String::from_utf8_lossy(l.bytes()?).to_string(),
                (2, 2) => feats.push(l.bytes()?),
                (3, 2) => keys.push(String::from_utf8_lossy(l.bytes()?).to_string()),
                (4, 2) => vals.push(value(l.bytes()?)?),
                (5, 0) => extent = l.varint()?,
                (_, w) => l.skip(w)?,
            }
        }
        if name != layer {
            continue;
        }
        let n = (1u64 << z) as f64;
        let to_ll = |px: i64, py: i64| -> (f64, f64) {
            let fx = (x as f64 + px as f64 / extent as f64) / n;
            let fy = (y as f64 + py as f64 / extent as f64) / n;
            (fx * 360.0 - 180.0, (std::f64::consts::PI * (1.0 - 2.0 * fy)).sinh().atan().to_degrees())
        };
        for fb in feats {
            let mut p = Pb { b: fb, i: 0 };
            let (mut id, mut tags, mut ty, mut geom) = (0u64, vec![], 0u64, vec![]);
            while p.more() {
                let (f, w) = p.key()?;
                match (f, w) {
                    (1, 0) => id = p.varint()?,
                    (2, 2) => tags = packed(p.bytes()?)?,
                    (3, 0) => ty = p.varint()?,
                    (4, 2) => geom = packed(p.bytes()?)?,
                    (_, w) => p.skip(w)?,
                }
            }
            let mut fields = BTreeMap::new();
            for kv in tags.chunks(2) {
                if let (Some(k), Some(v)) = (keys.get(kv[0] as usize), kv.get(1).and_then(|i| vals.get(*i as usize))) {
                    fields.insert(k.clone(), v.clone());
                }
            }
            // geometry commands in tile pixels, as rings or point lists
            let (mut cx, mut cy) = (0i64, 0i64);
            let mut parts: Vec<Vec<(i64, i64)>> = vec![];
            let mut i = 0;
            while i < geom.len() {
                let cmd = geom[i] & 7;
                let count = (geom[i] >> 3) as usize;
                i += 1;
                match cmd {
                    1 | 2 => {
                        for _ in 0..count {
                            let (Some(&dx), Some(&dy)) = (geom.get(i), geom.get(i + 1)) else { bail!("vector tile geometry ends inside a command") };
                            i += 2;
                            cx += zigzag(dx);
                            cy += zigzag(dy);
                            // points are one list; each move-to of a line or polygon starts a part
                            if cmd == 1 && (ty != 1 || parts.is_empty()) {
                                parts.push(vec![]);
                            }
                            parts.last_mut().expect("a part was started").push((cx, cy));
                        }
                    }
                    7 => {}
                    c => bail!("vector tile geometry command {c} unknown"),
                }
            }
            let shape = match ty {
                1 => Shape::Points(parts.into_iter().flatten().map(|(a, b)| to_ll(a, b)).collect()),
                2 => Shape::Lines(parts.into_iter().map(|r| r.into_iter().map(|(a, b)| to_ll(a, b)).collect()).collect()),
                3 => {
                    // an exterior ring has positive area in tile pixels (y down); holes follow it
                    let mut polys: Vec<Vec<Vec<(f64, f64)>>> = vec![];
                    for r in parts {
                        let px: Vec<(f64, f64)> = r.iter().map(|(a, b)| (*a as f64, *b as f64)).collect();
                        let a = signed_area(&px);
                        if a == 0.0 {
                            continue;
                        }
                        let ring: Vec<(f64, f64)> = r.into_iter().map(|(a, b)| to_ll(a, b)).collect();
                        if a > 0.0 || polys.is_empty() {
                            polys.push(vec![ring]);
                        } else {
                            polys.last_mut().expect("an exterior ring came first").push(ring);
                        }
                    }
                    Shape::Polygons(polys)
                }
                _ => continue,
            };
            out.push(Feature { id, fields, shape });
        }
    }
    Ok(out)
}
