//! Fusion: claims of the same kind from different sources that describe the same object become one
//! object. The higher-priority source keeps its geometry; attributes are filled in priority order,
//! and every disagreement is logged in the ledger. Objects of one source unit never merge with each
//! other (a source does not repeat itself; adapters deduplicate).

use map::claims::{ByKind, Claim, Geom};
use map::defs;
use map::ledger::Ledger;
use geo::{Area, BooleanOps, BoundingRect, Coord};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::sync::OnceLock;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FuseDef {
    /// points closer than this are one object
    pub point_match: f64,
    /// areas match when intersection over union exceeds this, or the overlap exceeds `area_contained` of the smaller
    pub area_iou: f64,
    pub area_contained: f64,
    /// kinds whose objects never overlap one another (one footprint per spot): two of them overlapping
    /// more than `exclusive_contained` of the smaller are one object outlined twice
    pub exclusive: Vec<String>,
    pub exclusive_contained: f64,
    /// lines match when `line_share` of one lies within `line_match` of the other
    pub line_match: f64,
    pub line_share: f64,
    /// a matched outline under this share of the other's area is a part of it: its attributes are not the whole's
    pub part_ratio: f64,
    /// grid cell of the spatial index
    pub cell: f64,
    /// placeholder attribute values (e.g. type = "yes") that yield to any specific value from a merged source
    #[serde(default)]
    pub generic: BTreeMap<String, Vec<String>>,
}

static D: OnceLock<FuseDef> = OnceLock::new();

fn seg_dist(p: Coord, a: Coord, b: Coord) -> f64 {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let l2 = dx * dx + dy * dy;
    let t = if l2 > 0.0 { (((p.x - a.x) * dx + (p.y - a.y) * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
    ((p.x - a.x - t * dx).powi(2) + (p.y - a.y - t * dy).powi(2)).sqrt()
}

pub fn line_dist(p: Coord, l: &[Coord]) -> f64 {
    l.windows(2).map(|w| seg_dist(p, w[0], w[1])).fold(f64::INFINITY, f64::min)
}

/// two point claims with different specific `type` attributes (e.g. a bench beside a waste basket,
/// or a manhole beside a lamp mast) describe distinct objects rather than one object seen twice
fn point_types_compatible(a: &Claim, b: &Claim, d: &FuseDef) -> bool {
    match (a.attrs.get("type"), b.attrs.get("type")) {
        (Some(va), Some(vb)) if !is_generic(d, "type", va) && !is_generic(d, "type", vb) => match (va.as_str(), vb.as_str()) {
            (Some(sa), Some(sb)) => sa.eq_ignore_ascii_case(sb),
            _ => va == vb,
        },
        _ => true,
    }
}

fn same(a: &Claim, b: &Claim, d: &FuseDef) -> bool {
    match (&a.geom, &b.geom) {
        (Geom::Point(p), Geom::Point(q)) => point_types_compatible(a, b, d) && ((p.x - q.x).powi(2) + (p.y - q.y).powi(2)).sqrt() <= d.point_match,
        (Geom::Area(x), Geom::Area(y)) => {
            let i = x.intersection(y).unsigned_area();
            if i <= 0.0 {
                return false;
            }
            let (ax, ay) = (x.unsigned_area(), y.unsigned_area());
            let contained = if d.exclusive.iter().any(|k| *k == a.kind) { d.exclusive_contained } else { d.area_contained };
            i / (ax + ay - i) > d.area_iou || i > contained * ax.min(ay)
        }
        (Geom::Line(x), Geom::Line(y)) => {
            let share = |s: &[Coord], o: &[Coord]| s.iter().filter(|p| line_dist(**p, o) <= d.line_match).count() as f64 / s.len().max(1) as f64;
            share(x, y) >= d.line_share || share(y, x) >= d.line_share
        }
        _ => false,
    }
}

/// whether two matched claims outline the same thing (not one a part of the other): only then do
/// attributes pass between them (a canopy's "roof" type is not the type of the building it touches)
fn same_extent(a: &Claim, b: &Claim, d: &FuseDef) -> bool {
    match (&a.geom, &b.geom) {
        (Geom::Area(x), Geom::Area(y)) => {
            let (ax, ay) = (x.unsigned_area(), y.unsigned_area());
            ax.min(ay) / ax.max(ay).max(f64::MIN_POSITIVE) >= d.part_ratio
        }
        _ => true,
    }
}

fn bbox(c: &Claim) -> (Coord, Coord) {
    match &c.geom {
        Geom::Point(p) => (*p, *p),
        Geom::Line(l) => {
            let r = geo::LineString::new(l.clone()).bounding_rect().unwrap();
            (r.min(), r.max())
        }
        Geom::Area(a) => {
            let r = a.bounding_rect().unwrap_or(geo::Rect::new(Coord::zero(), Coord::zero()));
            (r.min(), r.max())
        }
    }
}

/// a claim's priority for one attribute: its source's authority for it, else the claim's priority
fn rank(c: &Claim, attr: &str, authority: &BTreeMap<String, BTreeMap<String, i64>>) -> i64 {
    authority.get(&c.source).and_then(|a| a.get(attr)).copied().unwrap_or(c.priority)
}

/// whether `v` is a generic placeholder for `attr` (e.g. `type = "yes"`) that yields to any specific value
fn is_generic(d: &FuseDef, attr: &str, v: &serde_json::Value) -> bool {
    v.as_str().is_some_and(|s| d.generic.get(attr).is_some_and(|gs| gs.iter().any(|g| g.eq_ignore_ascii_case(s))))
}

/// whether two attribute values agree (treating numerically-equal strings and JSON numbers, e.g. "6" and 6, as equal)
fn same_val(a: &serde_json::Value, b: &serde_json::Value) -> bool {
    if a == b {
        return true;
    }
    let num = |v: &serde_json::Value| v.as_f64().or_else(|| v.as_str().and_then(|s| s.trim().parse::<f64>().ok()));
    match (num(a), num(b)) {
        (Some(x), Some(y)) if x.is_finite() && y.is_finite() => x == y,
        _ => false,
    }
}

pub fn fuse(claims: Vec<Claim>, authority: &BTreeMap<String, BTreeMap<String, i64>>, ledger: &mut Ledger) -> ByKind {
    use rayon::prelude::*;
    use std::collections::HashMap;
    let d = defs::once(&D, "fusion");
    let mut by: BTreeMap<String, Vec<Claim>> = BTreeMap::new();
    for c in claims {
        by.entry(c.kind.clone()).or_default().push(c);
    }
    let groups: Vec<(String, Vec<Claim>)> = by.into_iter().collect();
    let per_kind: Vec<(String, Vec<Claim>, Vec<String>, usize, usize, usize)> = groups
        .into_par_iter()
        .map(|(kind, mut cs)| {
            // highest priority first; within a priority, stable by source and id
            cs.sort_by(|a, b| b.priority.cmp(&a.priority).then(a.attrs_only.cmp(&b.attrs_only)).then(a.source.cmp(&b.source)).then(a.fid.cmp(&b.fid)));
            let mut kept: Vec<Claim> = vec![];
            let mut kept_bb: Vec<(Coord, Coord)> = vec![];
            let mut grid: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
            let cell = |v: f64| (v / d.cell).floor() as i64;
            let mut conflicts = vec![];
            let mut merged = 0usize;
            let mut parts = 0usize;
            let mut dropped_attrs_only = 0usize;
            let pad = d.point_match.max(d.line_match);
            let mut cands: Vec<usize> = vec![];
            for c in cs {
                let (lo, hi) = bbox(&c);
                cands.clear();
                for gx in cell(lo.x - pad)..=cell(hi.x + pad) {
                    for gy in cell(lo.y - pad)..=cell(hi.y + pad) {
                        if let Some(v) = grid.get(&(gx, gy)) {
                            cands.extend(v);
                        }
                    }
                }
                cands.sort_unstable();
                cands.dedup();
                let hit = cands.iter().copied().find(|&i| {
                    let (klo, khi) = kept_bb[i];
                    kept[i].unit != c.unit
                        && khi.x + pad >= lo.x
                        && klo.x - pad <= hi.x
                        && khi.y + pad >= lo.y
                        && klo.y - pad <= hi.y
                        && same(&kept[i], &c, d)
                });
                match hit {
                    Some(i) => {
                        merged += 1;
                        let whole = same_extent(&kept[i], &c, d);
                        if !whole {
                            parts += 1;
                        }
                        let k = &mut kept[i];
                        let mut took: Vec<String> = vec![];
                        for (a, v) in c.attrs.iter().filter(|(a, _)| whole && a.as_str() != "estimated") {
                            match k.attrs.get(a) {
                                None => {
                                    k.attrs.insert(a.clone(), v.clone());
                                    took.push(a.clone());
                                }
                                // a generic placeholder (e.g. type = "yes") yields to a specific value
                                Some(o) if is_generic(d, a, o) && !v.is_null() && !is_generic(d, a, v) => {
                                    k.attrs.insert(a.clone(), v.clone());
                                    took.push(a.clone());
                                }
                                Some(_) if is_generic(d, a, v) => {}
                                // the merged source is the better authority for this attribute (EVL-088)
                                Some(o) if !same_val(o, v) && !v.is_null() && rank(&c, a, authority) > rank(k, a, authority) => {
                                    conflicts.push(format!("{kind} {} vs {}: {a} = {v} kept over {o} (authority)", c.key(), k.key()));
                                    k.attrs.insert(a.clone(), v.clone());
                                    took.push(a.clone());
                                }
                                Some(o) if !same_val(o, v) && !o.is_null() && !v.is_null() => {
                                    conflicts.push(format!("{kind} {} vs {}: {a} = {o} kept over {v}", k.key(), c.key()));
                                }
                                _ => {}
                            }
                        }
                        // carry `estimated` markers only for attributes actually taken from this claim
                        if whole && !took.is_empty() {
                            if let Some(est) = c.attrs.get("estimated").and_then(|v| v.as_array()) {
                                let kept_est: Vec<serde_json::Value> = est.iter().filter(|x| x.as_str().is_some_and(|s| took.iter().any(|t| t == s))).cloned().collect();
                                if !kept_est.is_empty() {
                                    let arr = k.attrs.entry("estimated".into()).or_insert_with(|| serde_json::json!([]));
                                    if let Some(v) = arr.as_array_mut() {
                                        for e in kept_est {
                                            if !v.contains(&e) {
                                                v.push(e);
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        k.attrs.entry("also_from".into()).or_insert_with(|| serde_json::json!([])).as_array_mut().map(|v| v.push(serde_json::json!(c.key())));
                    }
                    None if c.attrs_only => dropped_attrs_only += 1,
                    None => {
                        let i = kept.len();
                        for gx in cell(lo.x)..=cell(hi.x) {
                            for gy in cell(lo.y)..=cell(hi.y) {
                                grid.entry((gx, gy)).or_default().push(i);
                            }
                        }
                        kept_bb.push((lo, hi));
                        kept.push(c);
                    }
                }
            }
            (kind, kept, conflicts, merged, parts, dropped_attrs_only)
        })
        .collect();
    let mut out = ByKind::default();
    for (kind, kept, conflicts, merged, parts, dropped_attrs_only) in per_kind {
        ledger.conflicts.extend(conflicts);
        if merged > 0 {
            ledger.observe(&format!("{kind}: claims merged across sources"), merged);
            ledger.observe(&format!("{kind}: merged claims that are a part of the kept one (their attributes not taken)"), parts);
        }
        if dropped_attrs_only > 0 {
            ledger.observe(&format!("{kind}: attribute-only claims matching no object"), dropped_attrs_only);
        }
        for c in kept {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::gx;
    use serde_json::json;

    fn square(x: f64, y: f64, s: f64) -> Geom {
        Geom::Area(gx::mp(gx::poly(vec![
            Coord { x, y },
            Coord { x: x + s, y },
            Coord { x: x + s, y: y + s },
            Coord { x, y: y + s },
            Coord { x, y },
        ])))
    }

    fn claim(source: &str, fid: &str, priority: i64, x: f64, btype: &str) -> Claim {
        let mut attrs = BTreeMap::new();
        attrs.insert("type".into(), json!(btype));
        Claim { source: source.into(), unit: source.into(), fid: fid.into(), kind: "building".into(), geom: square(x, 0.0, 10.0), attrs, priority, attrs_only: false }
    }

    #[test]
    fn generic_type_yields_to_specific_and_raises_no_conflict() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let mut ledger = Ledger::default();
        let out = fuse(
            vec![
                // high-priority register says generic "yes"; OSM says "apartments"
                claim("reg", "1", 55, 0.0, "yes"),
                claim("osm", "1", 50, 0.0, "apartments"),
                // high-priority register says specific "roof"; OSM says generic "yes"
                claim("reg", "2", 55, 20.0, "roof"),
                claim("osm", "2", 50, 20.0, "yes"),
                // genuine disagreement: both specific -> higher priority wins and logs conflict
                claim("reg", "3", 55, 40.0, "house"),
                claim("osm", "3", 50, 40.0, "apartments"),
            ],
            &BTreeMap::new(),
            &mut ledger,
        );
        let b = out.get("building");
        assert_eq!(b.len(), 3);
        assert_eq!(b[0].s("type"), Some("apartments"));
        assert_eq!(b[1].s("type"), Some("roof"));
        assert_eq!(b[2].s("type"), Some("house"));
        assert_eq!(ledger.conflicts.len(), 1);
        assert!(ledger.conflicts[0].contains("\"house\" kept over \"apartments\""));
    }

    #[test]
    fn distinct_nearby_point_types_do_not_merge() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let pt = |source: &str, fid: &str, priority: i64, x: f64, ty: &str| {
            let mut attrs = BTreeMap::new();
            attrs.insert("type".into(), json!(ty));
            Claim { source: source.into(), unit: source.into(), fid: fid.into(), kind: "furniture".into(), geom: Geom::Point(Coord { x, y: 0.0 }), attrs, priority, attrs_only: false }
        };
        let mut ledger = Ledger::default();
        let out = fuse(
            vec![
                // waste_basket and bench 1 m apart from different sources: distinct objects, both kept
                pt("bgt_bak", "1", 55, 0.0, "waste_basket"),
                pt("bgt_meub", "2", 55, 1.0, "bench"),
                // same type 1 m apart from different sources: merged into one
                pt("osm", "3", 50, 1.2, "bench"),
                // generic "yes" merges with specific type
                pt("other", "4", 45, 0.2, "yes"),
            ],
            &BTreeMap::new(),
            &mut ledger,
        );
        let f = out.get("furniture");
        assert_eq!(f.len(), 2);
        let types: Vec<&str> = f.iter().filter_map(|c| c.s("type")).collect();
        assert!(types.contains(&"waste_basket"));
        assert!(types.contains(&"bench"));
        assert!(ledger.conflicts.is_empty());
    }

    #[test]
    fn numeric_string_equals_json_number_and_estimated_scopes_to_taken_attrs() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let mut reg = claim("reg", "1", 55, 0.0, "apartments");
        reg.attrs.insert("levels".into(), json!("6"));
        reg.attrs.insert("height".into(), json!("20"));
        let mut ov = claim("ov", "1", 40, 0.0, "apartments");
        ov.attrs.insert("levels".into(), json!(6));
        ov.attrs.insert("height".into(), json!(20.0));
        let mut dbsm = claim("dbsm", "1", 15, 0.0, "apartments");
        dbsm.attrs.insert("height".into(), json!(12.0));
        dbsm.attrs.insert("estimated".into(), json!(["height"]));
        let mut ledger = Ledger::default();
        let out = fuse(vec![reg, ov, dbsm], &BTreeMap::new(), &mut ledger);
        let b = &out.get("building")[0];
        assert_eq!(b.f("levels"), Some(6.0));
        assert_eq!(b.f("height"), Some(20.0));
        // estimated must NOT be copied for height since reg already stated height
        assert!(b.attrs.get("estimated").is_none());
        // only the real height disagreement (20 vs 12) logs a conflict, not "6" vs 6 or "20" vs 20.0
        assert_eq!(ledger.conflicts.len(), 1);
        assert!(ledger.conflicts[0].contains("height"));
    }
}
