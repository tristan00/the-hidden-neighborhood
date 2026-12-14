//! Vector tiles in a PMTiles (v3) archive, read by byte ranges (for example the Overture Maps
//! releases). The release is named by a STAC catalogue; the manifest's rules turn each feature's
//! fields into claims, as for OpenStreetMap tags.

use super::mvt::{self, Shape};
use crate::protobuf::{VARINT_BITS, VARINT_MORE, VARINT_PAYLOAD};
use super::Got;
use map::claims::{Claim, Geom};
use crate::manifest::Manifest;
use crate::net;
use map::proj::{tiles_covering, Proj};
use anyhow::{bail, Context, Result};
use flate2::read::GzDecoder;
use geo::{Coord, LineString, MultiPolygon, Polygon};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::io::Read;

/// The PMTiles v3 header (PMTiles Version 3 Specification, section 3, "Header"): 127 bytes, the
/// 7-byte magic "PMTiles" and the version byte, then little-endian u64 fields and single bytes.
mod header {
    pub const LEN: usize = 127;
    pub const MAGIC: &[u8] = b"PMTiles";
    pub const VERSION: u8 = 3;
    /// the u64 fields start after the magic and the version byte
    pub const U64_FIELDS_AT: usize = 8;
    /// u64 fields by number: root directory offset and length, leaf directories offset, tile data offset
    pub const ROOT_OFFSET: usize = 0;
    pub const ROOT_LENGTH: usize = 1;
    pub const LEAF_OFFSET: usize = 4;
    pub const DATA_OFFSET: usize = 6;
    /// byte positions: internal compression, tile compression, tile type
    pub const INTERNAL_COMPRESSION_AT: usize = 97;
    pub const TILE_COMPRESSION_AT: usize = 98;
    pub const TILE_TYPE_AT: usize = 99;
    /// tile type of Mapbox vector tiles
    pub const MVT: u8 = 1;
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    /// STAC catalogue whose `latest_key` names the current release
    catalog: String,
    latest_key: String,
    /// archive URL; {release} is replaced by the release
    url: String,
    /// the vector layer read
    layer: String,
    /// zoom at which the layer holds every feature
    zoom: u32,
    /// fields never read (contact details)
    drop_fields: Vec<String>,
    /// fields holding JSON text, read into dotted fields ("taxonomy.hierarchy.0")
    #[serde(default)]
    json_fields: Vec<String>,
    /// numeric fields a feature must reach to be read
    #[serde(default)]
    at_least: BTreeMap<String, f64>,
    /// bytes read first: the header and the root directory
    head_bytes: u64,
}

/// a JSON value as dotted fields
fn flatten(prefix: &str, v: &serde_json::Value, out: &mut BTreeMap<String, serde_json::Value>) {
    match v {
        serde_json::Value::Object(o) => o.iter().for_each(|(k, x)| flatten(&format!("{prefix}.{k}"), x, out)),
        serde_json::Value::Array(a) => a.iter().enumerate().for_each(|(i, x)| flatten(&format!("{prefix}.{i}"), x, out)),
        x => {
            out.insert(prefix.to_string(), x.clone());
        }
    }
}

fn gunzip(b: &[u8], comp: u8) -> Result<Vec<u8>> {
    match comp {
        1 => Ok(b.to_vec()),
        2 => {
            let mut o = vec![];
            GzDecoder::new(b).read_to_end(&mut o).context("gzip in pmtiles")?;
            Ok(o)
        }
        c => bail!("pmtiles compression {c} not supported"),
    }
}

fn varints(b: &[u8]) -> Result<Vec<u64>> {
    let mut v = vec![];
    let (mut x, mut s) = (0u64, 0);
    for &c in b {
        x |= ((c & VARINT_PAYLOAD) as u64) << s;
        if c < VARINT_MORE {
            v.push(x);
            x = 0;
            s = 0;
        } else {
            s += VARINT_BITS;
        }
    }
    if s != 0 {
        bail!("pmtiles directory ends inside a varint");
    }
    Ok(v)
}

/// directory entries: (tile id, offset, length, run length)
fn directory(b: &[u8]) -> Result<Vec<(u64, u64, u64, u64)>> {
    let v = varints(b)?;
    let n = *v.first().context("empty pmtiles directory")? as usize;
    if v.len() < 1 + 4 * n {
        bail!("pmtiles directory has {} values for {n} entries", v.len());
    }
    let mut out: Vec<(u64, u64, u64, u64)> = Vec::with_capacity(n);
    let mut id = 0;
    for i in 0..n {
        id += v[1 + i];
        let (run, len, off) = (v[1 + n + i], v[1 + 2 * n + i], v[1 + 3 * n + i]);
        let off = if off == 0 && i > 0 { out[i - 1].1 + out[i - 1].2 } else { off.saturating_sub(1) };
        out.push((id, off, len, run));
    }
    Ok(out)
}

/// tile id on the Hilbert curve of all zooms
fn tile_id(z: u32, x: u32, y: u32) -> u64 {
    let base: u64 = (0..z).map(|i| 1u64 << (2 * i)).sum();
    let (mut x, mut y) = (x as u64, y as u64);
    let mut d = 0u64;
    let mut s = (1u64 << z) / 2;
    while s > 0 {
        let rx = u64::from(x & s > 0);
        let ry = u64::from(y & s > 0);
        d += s * s * ((3 * rx) ^ ry);
        if ry == 0 {
            if rx == 1 {
                x = s.wrapping_sub(1).wrapping_sub(x);
                y = s.wrapping_sub(1).wrapping_sub(y);
            }
            std::mem::swap(&mut x, &mut y);
        }
        s /= 2;
    }
    base + d
}

struct Archive {
    url: String,
    dir: std::path::PathBuf,
    root: Vec<(u64, u64, u64, u64)>,
    leaf_off: u64,
    data_off: u64,
    icomp: u8,
    tcomp: u8,
    /// whether anything was read from the network (not the cache)
    fetched: std::cell::Cell<bool>,
}

impl Archive {
    fn open(url: &str, dir: std::path::PathBuf, head: u64) -> Result<Self> {
        let (h, _) = net::cached_bytes(&dir.join("head.bin"), || net::get_range(url, 0, head))?;
        if h.len() < header::LEN || &h[..header::MAGIC.len()] != header::MAGIC || h[header::MAGIC.len()] != header::VERSION {
            bail!("{url} is not a PMTiles v3 archive");
        }
        let n = std::mem::size_of::<u64>();
        let u = |i: usize| u64::from_le_bytes(h[header::U64_FIELDS_AT + n * i..header::U64_FIELDS_AT + n * (i + 1)].try_into().expect("8 bytes"));
        let (root_off, root_len, leaf_off, data_off) = (u(header::ROOT_OFFSET), u(header::ROOT_LENGTH), u(header::LEAF_OFFSET), u(header::DATA_OFFSET));
        let (icomp, tcomp, ty) = (h[header::INTERNAL_COMPRESSION_AT], h[header::TILE_COMPRESSION_AT], h[header::TILE_TYPE_AT]);
        if ty != header::MVT {
            bail!("{url} holds tile type {ty}, not vector tiles");
        }
        let rb = if root_off + root_len <= h.len() as u64 { h[root_off as usize..(root_off + root_len) as usize].to_vec() } else { net::get_range(url, root_off, root_len)? };
        let root = directory(&gunzip(&rb, icomp)?)?;
        Ok(Archive { url: url.to_string(), dir, root, leaf_off, data_off, icomp, tcomp, fetched: std::cell::Cell::new(false) })
    }

    /// the tile's bytes, or None where the archive has no tile
    fn tile(&self, z: u32, x: u32, y: u32) -> Result<Option<Vec<u8>>> {
        let id = tile_id(z, x, y);
        let mut entries = self.root.clone();
        for _ in 0..4 {
            let i = entries.partition_point(|e| e.0 <= id);
            if i == 0 {
                return Ok(None);
            }
            let (eid, off, len, run) = entries[i - 1];
            if run == 0 {
                let path = self.dir.join("leaf").join(format!("{off}_{len}.bin"));
                let (b, hit) = net::cached_bytes(&path, || net::get_range(&self.url, self.leaf_off + off, len))?;
                self.fetched.set(self.fetched.get() || !hit);
                entries = directory(&gunzip(&b, self.icomp)?)?;
                continue;
            }
            if id >= eid + run {
                return Ok(None);
            }
            let path = self.dir.join("tile").join(format!("{z}_{x}_{y}.mvt"));
            let (b, hit) = net::cached_bytes(&path, || net::get_range(&self.url, self.data_off + off, len))?;
            self.fetched.set(self.fetched.get() || !hit);
            return Ok(Some(gunzip(&b, self.tcomp)?));
        }
        bail!("{}: directories nest deeper than the format allows", self.url)
    }
}

pub fn fetch(m: &Manifest, proj: &Proj, half: f64) -> Result<Got> {
    let p: Params = serde_json::from_value(m.params.clone()).with_context(|| format!("{} params", m.id))?;
    let root = net::cache_root().join(&m.id);
    // the release is fixed once read: the cache holds it, so rebuilds read the same tiles
    let (cat, _) = net::cached_json(&root.join("catalog.json"), || net::get_json(&p.catalog))?;
    let release = cat.get(&p.latest_key).and_then(|v| v.as_str()).with_context(|| format!("{} has no {}", p.catalog, p.latest_key))?.to_string();
    let url = p.url.replace("{release}", &release);
    let ar = Archive::open(&url, root.join(&release), p.head_bytes)?;
    let (s, w, n, e) = proj.bbox(half);
    let inside = |lo: f64, la: f64| la >= s && la <= n && lo >= w && lo <= e;
    let fwd = |c: &(f64, f64)| -> Coord { proj.fwd(c.1, c.0) };
    let mut claims = vec![];
    let (mut tiles, mut feats, mut weak) = (0, 0, 0);
    for (x, y) in tiles_covering((s, w, n, e), p.zoom) {
        let Some(t) = ar.tile(p.zoom, x, y)? else { continue };
        tiles += 1;
        for f in mvt::decode(&t, &p.layer, p.zoom, x, y)? {
            let mut fields = f.fields;
            fields.retain(|k, _| !p.drop_fields.contains(k));
            for k in &p.json_fields {
                if let Some(v) = fields.get(k).and_then(|v| v.as_str()).and_then(|t| serde_json::from_str::<serde_json::Value>(t).ok()) {
                    flatten(k, &v, &mut fields);
                }
            }
            if p.at_least.iter().any(|(k, lo)| fields.get(k).and_then(|v| v.as_f64()).is_none_or(|v| v < *lo)) {
                weak += 1;
                continue;
            }
            let (gk, geoms): (&str, Vec<Geom>) = match &f.shape {
                Shape::Points(ps) => ("point", ps.iter().filter(|c| inside(c.0, c.1)).map(|c| Geom::Point(fwd(c))).collect()),
                Shape::Lines(ls) => ("line", ls.iter().filter(|l| l.iter().any(|c| inside(c.0, c.1))).map(|l| Geom::Line(l.iter().map(fwd).collect())).collect()),
                Shape::Polygons(ps) => {
                    let polys: Vec<Polygon> = ps
                        .iter()
                        .filter(|rs| rs[0].iter().any(|c| inside(c.0, c.1)))
                        .map(|rs| Polygon::new(LineString::new(rs[0].iter().map(fwd).collect()), rs[1..].iter().map(|r| LineString::new(r.iter().map(fwd).collect())).collect()))
                        .collect();
                    ("area", if polys.is_empty() { vec![] } else { vec![Geom::Area(MultiPolygon(polys))] })
                }
            };
            if geoms.is_empty() {
                continue;
            }
            feats += 1;
            let fid = fields.get("id").and_then(|v| v.as_str()).map(String::from).unwrap_or_else(|| f.id.to_string());
            for (kind, attrs) in m.apply(&fields, gk) {
                for (k, g) in geoms.iter().enumerate() {
                    let fid = if k == 0 { fid.clone() } else { format!("{fid}#{k}") };
                    claims.push(Claim { source: m.id.clone(), unit: format!("{}|{}", m.id, release), fid, kind: kind.clone(), geom: g.clone(), attrs: attrs.clone(), priority: m.priority, attrs_only: false });
                }
            }
        }
    }
    if tiles == 0 {
        return Ok(Got::Nothing(format!("release {release} has no {} tile here", p.layer)));
    }
    let note = format!("release {release}: {tiles} tile(s), {feats} features here, {weak} below {:?}", p.at_least);
    Ok(Got::Claims(claims, !ar.fetched.get(), note))
}

#[cfg(test)]
mod tests {
    use super::tile_id;
    #[test]
    fn tile_ids_follow_the_hilbert_curve() {
        // values from the PMTiles specification
        assert_eq!(tile_id(0, 0, 0), 0);
        assert_eq!(tile_id(1, 0, 0), 1);
        assert_eq!(tile_id(1, 0, 1), 2);
        assert_eq!(tile_id(1, 1, 1), 3);
        assert_eq!(tile_id(1, 1, 0), 4);
        assert_eq!(tile_id(2, 0, 0), 5);
    }
}
