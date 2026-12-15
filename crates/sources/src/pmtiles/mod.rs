//! Vector tiles in a PMTiles (v3) archive, read by byte ranges (the Overture Maps releases, the
//! AllThePlaces weekly runs). The release is read from the publisher's own listing (a JSON index
//! asked again daily); the manifest's rules turn each feature's fields into claims, as for
//! OpenStreetMap tags. Polygons and lines cut by tile edges are joined again (`mvt_stitch`), lines
//! with ranged rules are cut where the rules change (`fields`), and points piled on one spot (a
//! geocoder's pile-up at a parcel centroid) can be dropped as a source-side filter.

mod archive;
pub mod fields;

use crate::mvt::{self, Shape};
use crate::mvt_stitch::{Piece, Stitch};
use anyhow::{bail, Context, Result};
use archive::Archive;
use fields::{flatten, Fields, Ranged};
use geo::{Coord, LineString, MultiPolygon, Polygon};
use map::claims::{Claim, Geom};
use map::proj::{tiles_covering, Proj};
use serde::Deserialize;
use serde_json::Value;
use sources_core::manifest::Manifest;
use sources_core::net;
use sources_core::Got;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    /// the publisher's listing of releases (JSON), and the JSON pointer of the current release in it
    index: String,
    release_at: String,
    /// archive URL; {release} is replaced by the release
    url: String,
    /// the vector layer read
    layer: String,
    /// zoom at which the layer holds every feature
    zoom: u32,
    /// the field naming a feature, shared by its pieces in several tiles (the MVT feature id when absent)
    #[serde(default)]
    id_field: Option<String>,
    /// fields never read (contact details)
    #[serde(default)]
    drop_fields: Vec<String>,
    /// fields holding JSON text, read into dotted fields ("taxonomy.hierarchy.0")
    #[serde(default)]
    json_fields: Vec<String>,
    /// numeric fields a feature must reach to be read
    #[serde(default)]
    at_least: BTreeMap<String, f64>,
    /// bytes read first: the header and the root directory
    head_bytes: u64,
    /// how pieces of polygons and lines are matched across tile edges (needed for those layers)
    #[serde(default)]
    stitch: Option<Stitch>,
    /// fields of rules holding over stretches of a line
    #[serde(default)]
    ranged: Option<Ranged>,
    /// points this many or more in one cell are dropped (a geocoder's pile-up, not places)
    #[serde(default)]
    stack: Option<Stack>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Stack {
    /// cell side (m)
    cell_m: f64,
    count: usize,
}

/// one feature, gathered from every tile holding a piece of it
#[derive(Default)]
struct Gathered {
    fields: Fields,
    points: Vec<(f64, f64)>,
    lines: Vec<Piece>,
    polygons: Vec<Piece>,
}

/// the current release named by the publisher's listing (asked again daily)
fn release(m: &Manifest, p: &Params) -> Result<String> {
    let (idx, _) = net::cached_json_index(&net::cache_root().join(&m.id).join("release.json"), || net::get_json(&p.index))?;
    let r = idx.pointer(&p.release_at).and_then(|v| v.as_str()).with_context(|| format!("{} has no {}", p.index, p.release_at))?;
    if r.is_empty() || !r.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.' || c == '_') {
        bail!("{}: release {r:?} at {} is not a release name", p.index, p.release_at);
    }
    Ok(r.to_string())
}

/// a line in metres cut at fractions of its length: (the fraction at the middle of each stretch, the stretch)
fn cut(line: &[Coord], breaks: &[f64]) -> Vec<(f64, Vec<Coord>)> {
    let mut acc = vec![0.0];
    for w in line.windows(2) {
        acc.push(acc.last().expect("starts at 0") + ((w[1].x - w[0].x).powi(2) + (w[1].y - w[0].y).powi(2)).sqrt());
    }
    let total = *acc.last().expect("starts at 0");
    if total <= 0.0 {
        return vec![];
    }
    let at = |d: f64| -> Coord {
        let i = acc.partition_point(|a| *a < d).clamp(1, line.len() - 1);
        let (a, b) = (line[i - 1], line[i]);
        let t = if acc[i] > acc[i - 1] { (d - acc[i - 1]) / (acc[i] - acc[i - 1]) } else { 0.0 };
        Coord { x: a.x + t * (b.x - a.x), y: a.y + t * (b.y - a.y) }
    };
    breaks
        .windows(2)
        .filter(|w| w[1] > w[0])
        .map(|w| {
            let (d0, d1) = (w[0] * total, w[1] * total);
            let mut pts = vec![at(d0)];
            pts.extend((0..line.len()).filter(|i| acc[*i] > d0 && acc[*i] < d1).map(|i| line[i]));
            pts.push(at(d1));
            ((w[0] + w[1]) / 2.0, pts)
        })
        .collect()
}

pub fn fetch(m: &Manifest, proj: &Proj, half: f64) -> Result<Got> {
    let p: Params = serde_json::from_value(m.params.clone()).with_context(|| format!("{} params", m.id))?;
    let release = release(m, &p)?;
    let url = p.url.replace("{release}", &release);
    let ar = Archive::open(&url, net::cache_root().join(&m.id).join(&release), p.head_bytes)?;
    let (s, w, n, e) = proj.bbox(half);
    let inside = |(lo, la): (f64, f64)| la >= s && la <= n && lo >= w && lo <= e;
    let z = p.zoom;
    let to_m = |q: &(f64, f64)| -> Coord {
        let (lo, la) = mvt::lonlat(z, *q);
        proj.fwd(la, lo)
    };
    // every feature's pieces, by the name its pieces share
    let mut feats: BTreeMap<String, Gathered> = BTreeMap::new();
    let mut tiles = 0;
    for (x, y) in tiles_covering((s, w, n, e), z) {
        let Some(t) = ar.tile(z, x, y)? else { continue };
        tiles += 1;
        for f in mvt::decode(&t, &p.layer, x, y)? {
            let mut fields = f.fields;
            fields.retain(|k, _| !p.drop_fields.contains(k));
            let named = p.id_field.as_ref().and_then(|k| fields.get(k)).map(|v| v.as_str().map_or_else(|| v.to_string(), String::from));
            let key = named.unwrap_or_else(|| if f.id != 0 { f.id.to_string() } else { serde_json::to_string(&fields).unwrap_or_default() });
            let g = feats.entry(key).or_default();
            if g.fields.is_empty() {
                g.fields = fields;
            }
            match f.shape {
                // a point in a tile's buffer belongs to the next tile, which holds it too
                Shape::Points(ps) => g.points.extend(ps.into_iter().filter(|q| q.0.floor() == x as f64 && q.1.floor() == y as f64)),
                Shape::Lines(ls) => g.lines.push(Piece { tile: (x, y), parts: ls }),
                Shape::Polygons(ps) => g.polygons.push(Piece { tile: (x, y), parts: ps.into_iter().flatten().collect() }),
            }
        }
    }
    if tiles == 0 {
        return Ok(Got::Nothing(format!("release {release} has no {} tile here", p.layer)));
    }
    let want_point = m.rules.iter().any(|r| r.geom == "point" || r.geom.is_empty());
    let want_area = m.rules.iter().any(|r| r.geom == "area" || r.geom.is_empty());
    let want_line = m.rules.iter().any(|r| r.geom == "line" || r.geom.is_empty());
    let stitch = || -> Result<Stitch> { p.stitch.with_context(|| format!("{}: layer {} has lines or polygons: params.stitch is needed", m.id, p.layer)) };
    // (name, fields, geometry kind, geometries)
    let mut out: Vec<(String, Fields, &str, Vec<Geom>)> = vec![];
    let (mut weak, mut unplaced, mut stretches) = (0, 0, 0);
    let mut points: Vec<(String, Fields, Coord)> = vec![];
    for (key, mut g) in feats {
        for k in &p.json_fields {
            if let Some(v) = g.fields.get(k).and_then(|v| v.as_str()).and_then(|t| serde_json::from_str::<Value>(t).ok()) {
                flatten(k, &v, &mut g.fields);
            }
        }
        if p.at_least.iter().any(|(k, lo)| g.fields.get(k).and_then(|v| v.as_f64()).is_none_or(|v| v < *lo)) {
            weak += 1;
            continue;
        }
        for q in g.points.iter().filter(|q| inside(mvt::lonlat(z, **q))) {
            points.push((key.clone(), g.fields.clone(), to_m(q)));
        }
        // A point-only manifest (e.g. AllThePlaces) may receive polygon brand footprints:
        // emit the exterior ring centroid as a point rather than dropping the feature or requiring stitch.
        if want_point && !want_area && g.points.is_empty() && !g.polygons.is_empty() {
            if let Some(q) = polygon_centroid(&g.polygons) {
                if inside(mvt::lonlat(z, q)) {
                    points.push((key.clone(), g.fields.clone(), to_m(&q)));
                }
            }
        }
        if want_area && !g.polygons.is_empty() {
            let polys: Vec<Polygon> = stitch()?
                .polygons(&g.polygons)
                .into_iter()
                .filter(|rs| rs[0].iter().any(|q| inside(mvt::lonlat(z, *q))))
                .map(|rs| Polygon::new(LineString::new(rs[0].iter().map(to_m).collect()), rs[1..].iter().map(|r| LineString::new(r.iter().map(to_m).collect())).collect()))
                .collect();
            if !polys.is_empty() {
                out.push((key.clone(), g.fields.clone(), "area", vec![Geom::Area(MultiPolygon(polys))]));
            }
        }
        if want_line && !g.lines.is_empty() {
            let joined: Vec<_> = stitch()?.lines(&g.lines).into_iter().filter(|j| j.pts.iter().any(|q| inside(mvt::lonlat(z, *q)))).collect();
            let whole = joined.len() == 1 && !joined[0].cut_start && !joined[0].cut_end;
            for (k, j) in joined.iter().enumerate() {
                let line: Vec<Coord> = j.pts.iter().map(to_m).collect();
                let name = if k == 0 { key.clone() } else { format!("{key}#{k}") };
                match &p.ranged {
                    Some(r) if r.has_ranges(&g.fields) && whole => {
                        let parts = cut(&line, &r.breaks(&g.fields));
                        stretches += parts.len();
                        for (i, (mid, l)) in parts.into_iter().enumerate() {
                            out.push((format!("{name}@{i}"), r.read(&g.fields, Some(mid)), "line", vec![Geom::Line(l)]));
                        }
                    }
                    Some(r) => {
                        unplaced += usize::from(r.has_ranges(&g.fields));
                        out.push((name, r.read(&g.fields, None), "line", vec![Geom::Line(line)]));
                    }
                    None => out.push((name, g.fields.clone(), "line", vec![Geom::Line(line)])),
                }
            }
        }
    }
    // points piled on one spot: every point of a cell holding `count` or more is dropped
    let mut piled = 0;
    if let Some(st) = &p.stack {
        let cell = |c: &Coord| ((c.x / st.cell_m).floor() as i64, (c.y / st.cell_m).floor() as i64);
        let mut per: BTreeMap<(i64, i64), usize> = BTreeMap::new();
        points.iter().for_each(|(_, _, c)| *per.entry(cell(c)).or_default() += 1);
        let before = points.len();
        points.retain(|(_, _, c)| per[&cell(c)] < st.count);
        piled = before - points.len();
    }
    out.extend(points.into_iter().map(|(k, f, c)| (k, f, "point", vec![Geom::Point(c)])));
    let mut claims = vec![];
    for (fid, fields, gk, geoms) in &out {
        for (kind, attrs) in m.apply(fields, gk) {
            for g in geoms {
                claims.push(Claim { source: m.id.clone(), unit: format!("{}|{}", m.id, release), fid: fid.clone(), kind: kind.clone(), geom: g.clone(), attrs: attrs.clone(), priority: m.priority, attrs_only: false });
            }
        }
    }
    let mut note = format!("release {release}: {tiles} tile(s), {} features here, {weak} below {:?}", out.len(), p.at_least);
    if let Some(st) = &p.stack {
        note += &format!(", {piled} points dropped as piled {}+ in a {} m cell", st.count, st.cell_m);
    }
    if p.ranged.is_some() {
        note += &format!(", {stretches} stretches cut at ranged rules, {unplaced} lines not whole here (ranged rules left out)");
    }
    Ok(Got::Claims(claims, !ar.fetched.get(), note))
}

/// Centroid of the largest polygon ring in tile coordinates (for point-only PMTiles manifests
/// that receive polygon features, e.g. AllThePlaces building-footprint brand entries).
fn polygon_centroid(pieces: &[Piece]) -> Option<(f64, f64)> {
    let mut best: Option<(f64, (f64, f64))> = None;
    for pc in pieces {
        for ring in &pc.parts {
            if ring.len() < 3 {
                continue;
            }
            let (mut a2, mut cx, mut cy) = (0.0, 0.0, 0.0);
            for i in 0..ring.len() {
                let (x0, y0) = ring[i];
                let (x1, y1) = ring[(i + 1) % ring.len()];
                let cross = x0 * y1 - x1 * y0;
                a2 += cross;
                cx += (x0 + x1) * cross;
                cy += (y0 + y1) * cross;
            }
            let area = a2.abs() * 0.5;
            let pt = if a2.abs() > 1e-12 {
                (cx / (3.0 * a2), cy / (3.0 * a2))
            } else {
                let n = ring.len() as f64;
                (ring.iter().map(|p| p.0).sum::<f64>() / n, ring.iter().map(|p| p.1).sum::<f64>() / n)
            };
            if best.is_none_or(|(ba, _)| area > ba) {
                best = Some((area, pt));
            }
        }
    }
    best.map(|(_, pt)| pt)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn polygon_centroid_extracts_largest_ring_center() {
        let pieces = vec![Piece {
            tile: (10, 20),
            parts: vec![
                vec![(10.0, 20.0), (10.2, 20.0), (10.2, 20.2), (10.0, 20.2)],
                vec![(10.0, 20.0), (11.0, 20.0), (11.0, 21.0), (10.0, 21.0)],
            ],
        }];
        let c = polygon_centroid(&pieces).expect("centroid");
        assert!((c.0 - 10.5).abs() < 1e-9);
        assert!((c.1 - 20.5).abs() < 1e-9);
    }
}
