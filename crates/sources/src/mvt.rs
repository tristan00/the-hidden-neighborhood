//! Mapbox vector tiles (protobuf) decoded to features in tile units: a point (gx, gy) at zoom z
//! lies in tile (floor gx, floor gy), so tile edges fall on whole numbers (where `mvt_stitch` joins
//! the pieces a feature was cut into); `lonlat` turns tile units into longitude/latitude.

use crate::protobuf::{Pb, I32, I64, LEN, VARINT};
use anyhow::{bail, Result};
use map::units::{DEG_HALF_TURN, DEG_TURN};
use serde_json::Value;
use std::collections::BTreeMap;

/// Field numbers and codes of the Mapbox Vector Tile Specification 2.1 (vector_tile.proto and
/// section 4.3, "Geometry Encoding")
mod spec {
    /// Tile.layers
    pub const TILE_LAYERS: u64 = 3;
    /// Layer fields
    pub const LAYER_NAME: u64 = 1;
    pub const LAYER_FEATURES: u64 = 2;
    pub const LAYER_KEYS: u64 = 3;
    pub const LAYER_VALUES: u64 = 4;
    pub const LAYER_EXTENT: u64 = 5;
    /// Layer.extent when the layer does not state it
    pub const DEFAULT_EXTENT: u64 = 4096;
    /// Value fields: string, float, double, int, uint, sint, bool
    pub const VALUE_STRING: u64 = 1;
    pub const VALUE_FLOAT: u64 = 2;
    pub const VALUE_DOUBLE: u64 = 3;
    pub const VALUE_INT: u64 = 4;
    pub const VALUE_UINT: u64 = 5;
    pub const VALUE_SINT: u64 = 6;
    pub const VALUE_BOOL: u64 = 7;
    /// Feature fields
    pub const FEATURE_ID: u64 = 1;
    pub const FEATURE_TAGS: u64 = 2;
    pub const FEATURE_TYPE: u64 = 3;
    pub const FEATURE_GEOMETRY: u64 = 4;
    /// GeomType
    pub const POINT: u64 = 1;
    pub const LINESTRING: u64 = 2;
    pub const POLYGON: u64 = 3;
    /// geometry commands: MoveTo, LineTo, ClosePath; a command integer is (count << 3) | id
    pub const MOVE_TO: u32 = 1;
    pub const LINE_TO: u32 = 2;
    pub const CLOSE_PATH: u32 = 7;
    pub const COMMAND_ID_MASK: u32 = 7;
    pub const COMMAND_ID_BITS: u32 = 3;
}
use spec::*;

/// shapes in tile units at the tile's zoom
pub enum Shape {
    Points(Vec<(f64, f64)>),
    Lines(Vec<Vec<(f64, f64)>>),
    /// polygons: each an exterior ring (positive signed area, y down) then its holes
    Polygons(Vec<Vec<Vec<(f64, f64)>>>),
}

/// (lon, lat) of a point in tile units at zoom z (Web Mercator, as the tile grid)
pub fn lonlat(z: u32, p: (f64, f64)) -> (f64, f64) {
    let n = (1u64 << z) as f64;
    let (fx, fy) = (p.0 / n, p.1 / n);
    (fx * DEG_TURN - DEG_HALF_TURN, (std::f64::consts::PI * (1.0 - 2.0 * fy)).sinh().atan().to_degrees())
}

pub struct Feature {
    pub id: u64,
    pub fields: BTreeMap<String, Value>,
    pub shape: Shape,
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
            (VALUE_STRING, LEN) => Value::String(String::from_utf8_lossy(p.bytes()?).to_string()),
            (VALUE_FLOAT, I32) => serde_json::json!(f32::from_le_bytes(p.fixed(std::mem::size_of::<f32>())?.try_into()?) as f64),
            (VALUE_DOUBLE, I64) => serde_json::json!(f64::from_le_bytes(p.fixed(std::mem::size_of::<f64>())?.try_into()?)),
            (VALUE_INT, VARINT) => serde_json::json!(p.varint()? as i64),
            (VALUE_UINT, VARINT) => serde_json::json!(p.varint()?),
            (VALUE_SINT, VARINT) => {
                let v = p.varint()?;
                serde_json::json!(((v >> 1) as i64) ^ -((v & 1) as i64))
            }
            (VALUE_BOOL, VARINT) => Value::Bool(p.varint()? != 0),
            (_, w) => {
                p.skip(w)?;
                continue;
            }
        };
    }
    Ok(out)
}

pub fn signed_area(r: &[(f64, f64)]) -> f64 {
    let mut a = 0.0;
    for i in 0..r.len() {
        let (x0, y0) = r[i];
        let (x1, y1) = r[(i + 1) % r.len()];
        a += x0 * y1 - x1 * y0;
    }
    a / 2.0
}

/// decode one layer of a tile at (z, x, y)
pub fn decode(tile: &[u8], layer: &str, x: u32, y: u32) -> Result<Vec<Feature>> {
    let mut t = Pb { b: tile, i: 0 };
    let mut out = vec![];
    while t.more() {
        let (f, w) = t.key()?;
        if (f, w) != (TILE_LAYERS, LEN) {
            t.skip(w)?;
            continue;
        }
        let lb = t.bytes()?;
        let mut l = Pb { b: lb, i: 0 };
        let (mut name, mut keys, mut vals, mut feats, mut extent) = (String::new(), vec![], vec![], vec![], DEFAULT_EXTENT);
        while l.more() {
            let (f, w) = l.key()?;
            match (f, w) {
                (LAYER_NAME, LEN) => name = String::from_utf8_lossy(l.bytes()?).to_string(),
                (LAYER_FEATURES, LEN) => feats.push(l.bytes()?),
                (LAYER_KEYS, LEN) => keys.push(String::from_utf8_lossy(l.bytes()?).to_string()),
                (LAYER_VALUES, LEN) => vals.push(value(l.bytes()?)?),
                (LAYER_EXTENT, VARINT) => extent = l.varint()?,
                (_, w) => l.skip(w)?,
            }
        }
        if name != layer {
            continue;
        }
        let to_units = |px: i64, py: i64| -> (f64, f64) { (x as f64 + px as f64 / extent as f64, y as f64 + py as f64 / extent as f64) };
        for fb in feats {
            let mut p = Pb { b: fb, i: 0 };
            let (mut id, mut tags, mut ty, mut geom) = (0u64, vec![], 0u64, vec![]);
            while p.more() {
                let (f, w) = p.key()?;
                match (f, w) {
                    (FEATURE_ID, VARINT) => id = p.varint()?,
                    (FEATURE_TAGS, LEN) => tags = packed(p.bytes()?)?,
                    (FEATURE_TYPE, VARINT) => ty = p.varint()?,
                    (FEATURE_GEOMETRY, LEN) => geom = packed(p.bytes()?)?,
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
                let cmd = geom[i] & COMMAND_ID_MASK;
                let count = (geom[i] >> COMMAND_ID_BITS) as usize;
                i += 1;
                match cmd {
                    MOVE_TO | LINE_TO => {
                        for _ in 0..count {
                            let (Some(&dx), Some(&dy)) = (geom.get(i), geom.get(i + 1)) else { bail!("vector tile geometry ends inside a command") };
                            i += 2;
                            cx += zigzag(dx);
                            cy += zigzag(dy);
                            // points are one list; each move-to of a line or polygon starts a part
                            if cmd == MOVE_TO && (ty != POINT || parts.is_empty()) {
                                parts.push(vec![]);
                            }
                            parts.last_mut().expect("a part was started").push((cx, cy));
                        }
                    }
                    CLOSE_PATH => {}
                    c => bail!("vector tile geometry command {c} unknown"),
                }
            }
            let shape = match ty {
                POINT => Shape::Points(parts.into_iter().flatten().map(|(a, b)| to_units(a, b)).collect()),
                LINESTRING => Shape::Lines(parts.into_iter().map(|r| r.into_iter().map(|(a, b)| to_units(a, b)).collect()).collect()),
                POLYGON => {
                    // an exterior ring has positive area in tile pixels (y down); holes follow it
                    let mut polys: Vec<Vec<Vec<(f64, f64)>>> = vec![];
                    for r in parts {
                        let px: Vec<(f64, f64)> = r.iter().map(|(a, b)| (*a as f64, *b as f64)).collect();
                        let a = signed_area(&px);
                        if a == 0.0 {
                            continue;
                        }
                        let ring: Vec<(f64, f64)> = r.into_iter().map(|(a, b)| to_units(a, b)).collect();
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
