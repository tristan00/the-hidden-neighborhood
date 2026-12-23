use map::claims::{ByKind, Claim, Geom};
use map::defs;
use map::ledger::Ledger;
use geo::{Area, BooleanOps, BoundingRect, Coord, MultiPolygon, Simplify};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::sync::OnceLock;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FuseDef {
    pub point_match: f64,
    pub area_iou: f64,
    pub area_contained: f64,
    pub exclusive: Vec<String>,
    pub exclusive_contained: f64,
    pub line_match: f64,
    pub line_share: f64,
    pub part_ratio: f64,
    pub cell: f64,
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

fn point_types_compatible(a: &Claim, b: &Claim, d: &FuseDef) -> bool {
    match (a.attrs.get("type"), b.attrs.get("type")) {
        (Some(va), Some(vb)) if !is_generic(d, "type", va) && !is_generic(d, "type", vb) => match (va.as_str(), vb.as_str()) {
            (Some(sa), Some(sb)) => sa.eq_ignore_ascii_case(sb),
            _ => va == vb,
        },
        _ => true,
    }
}

fn vertex_count(mp: &MultiPolygon) -> usize {
    mp.0.iter().map(|p| p.exterior().0.len() + p.interiors().iter().map(|r| r.0.len()).sum::<usize>()).sum()
}

fn prep_area(c: &Claim) -> (f64, Option<MultiPolygon>) {
    match &c.geom {
        Geom::Area(a) => {
            let area = a.unsigned_area();
            let proxy = (vertex_count(a) > 256).then(|| a.simplify(0.35));
            (area, proxy)
        }
        _ => (0.0, None),
    }
}

#[allow(clippy::too_many_arguments)]
fn same(a: &Claim, ax: f64, abb: (Coord, Coord), aproxy: Option<&MultiPolygon>, b: &Claim, ay: f64, bbb: (Coord, Coord), bproxy: Option<&MultiPolygon>, d: &FuseDef) -> bool {
    match (&a.geom, &b.geom) {
        (Geom::Point(p), Geom::Point(q)) => point_types_compatible(a, b, d) && ((p.x - q.x).powi(2) + (p.y - q.y).powi(2)).sqrt() <= d.point_match,
        (Geom::Area(x), Geom::Area(y)) => {
            if ax <= 0.0 || ay <= 0.0 {
                return false;
            }
            let ox = (abb.1.x.min(bbb.1.x) - abb.0.x.max(bbb.0.x)).max(0.0);
            let oy = (abb.1.y.min(bbb.1.y) - abb.0.y.max(bbb.0.y)).max(0.0);
            let bb_i = ox * oy;
            if bb_i <= 0.0 {
                return false;
            }
            let contained = if d.exclusive.iter().any(|k| *k == a.kind) { d.exclusive_contained } else { d.area_contained };
            let upper = bb_i.min(ax).min(ay);
            if upper / (ax + ay - upper) <= d.area_iou && upper <= contained * ax.min(ay) {
                return false;
            }
            let px = aproxy.unwrap_or(x);
            let py = bproxy.unwrap_or(y);
            let i = px.intersection(py).unsigned_area().min(ax).min(ay);
            if i <= 0.0 {
                return false;
            }
            i / (ax + ay - i) > d.area_iou || i > contained * ax.min(ay)
        }
        (Geom::Line(x), Geom::Line(y)) => {
            let share = |s: &[Coord], o: &[Coord]| s.iter().filter(|p| line_dist(**p, o) <= d.line_match).count() as f64 / s.len().max(1) as f64;
            share(x, y) >= d.line_share || share(y, x) >= d.line_share
        }
        _ => false,
    }
}

const EXTENT_ATTRS: &[&str] = &[
    "type",
    "height",
    "eave_height",
    "min_height",
    "levels",
    "levels_underground",
    "roof_levels",
    "roof_height",
    "roof_shape",
    "roof_direction",
    "roof_angle",
    "roof_orientation",
    "floor_area",
];

fn same_extent(a: &Claim, ax: f64, ay: f64, d: &FuseDef) -> bool {
    match &a.geom {
        Geom::Area(_) => ax.min(ay) / ax.max(ay).max(f64::MIN_POSITIVE) >= d.part_ratio,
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

fn rank(c: &Claim, attr: &str, authority: &BTreeMap<String, BTreeMap<String, i64>>) -> i64 {
    authority.get(&c.source).and_then(|a| a.get(attr)).copied().unwrap_or(c.priority)
}

fn is_generic(d: &FuseDef, attr: &str, v: &serde_json::Value) -> bool {
    v.as_str().is_some_and(|s| d.generic.get(attr).is_some_and(|gs| gs.iter().any(|g| g.eq_ignore_ascii_case(s))))
}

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
            cs.sort_by(|a, b| b.priority.cmp(&a.priority).then(a.attrs_only.cmp(&b.attrs_only)).then(a.source.cmp(&b.source)).then(a.fid.cmp(&b.fid)));
            let mut kept: Vec<Claim> = vec![];
            let mut kept_bb: Vec<(Coord, Coord)> = vec![];
            let mut kept_area: Vec<f64> = vec![];
            let mut kept_proxy: Vec<Option<MultiPolygon>> = vec![];
            let mut grid: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
            let mut oversize: Vec<usize> = vec![];
            let cell = |v: f64| (v / d.cell).floor() as i64;
            let mut conflicts = vec![];
            let mut merged = 0usize;
            let mut parts = 0usize;
            let mut dropped_attrs_only = 0usize;
            let pad = d.point_match.max(d.line_match);
            let mut cands: Vec<usize> = vec![];
            for c in cs {
                let (lo, hi) = bbox(&c);
                let (c_area, c_proxy) = prep_area(&c);
                cands.clear();
                let (qgx0, qgx1) = (cell(lo.x - pad), cell(hi.x + pad));
                let (qgy0, qgy1) = (cell(lo.y - pad), cell(hi.y + pad));
                let qnx = qgx1.saturating_sub(qgx0).saturating_add(1);
                let qny = qgy1.saturating_sub(qgy0).saturating_add(1);
                if qnx.saturating_mul(qny) <= 1024 {
                    for gx in qgx0..=qgx1 {
                        for gy in qgy0..=qgy1 {
                            if let Some(v) = grid.get(&(gx, gy)) {
                                cands.extend(v);
                            }
                        }
                    }
                    cands.extend(oversize.iter().copied());
                    cands.sort_unstable();
                    cands.dedup();
                } else {
                    cands.extend(0..kept.len());
                }
                let hit = cands.iter().copied().find(|&i| {
                    let (klo, khi) = kept_bb[i];
                    kept[i].unit != c.unit
                        && khi.x + pad >= lo.x
                        && klo.x - pad <= hi.x
                        && khi.y + pad >= lo.y
                        && klo.y - pad <= hi.y
                        && same(&kept[i], kept_area[i], (klo, khi), kept_proxy[i].as_ref(), &c, c_area, (lo, hi), c_proxy.as_ref(), d)
                });
                match hit {
                    Some(i) => {
                        merged += 1;
                        let whole = c.attrs_only || same_extent(&kept[i], kept_area[i], c_area, d);
                        if !whole {
                            parts += 1;
                        }
                        let k = &mut kept[i];
                        let mut took: Vec<String> = vec![];
                        for (a, v) in c.attrs.iter().filter(|(a, _)| a.as_str() != "estimated" && (whole || !EXTENT_ATTRS.contains(&a.as_str()))) {
                            match k.attrs.get(a) {
                                None => {
                                    k.attrs.insert(a.clone(), v.clone());
                                    took.push(a.clone());
                                }
                                Some(o) if is_generic(d, a, o) && !v.is_null() && !is_generic(d, a, v) => {
                                    k.attrs.insert(a.clone(), v.clone());
                                    took.push(a.clone());
                                }
                                Some(_) if is_generic(d, a, v) => {}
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
                        if !took.is_empty() {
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
                        let (gx0, gx1) = (cell(lo.x), cell(hi.x));
                        let (gy0, gy1) = (cell(lo.y), cell(hi.y));
                        let nx = gx1.saturating_sub(gx0).saturating_add(1);
                        let ny = gy1.saturating_sub(gy0).saturating_add(1);
                        if nx.saturating_mul(ny) > 512 {
                            oversize.push(i);
                        } else {
                            for gx in gx0..=gx1 {
                                for gy in gy0..=gy1 {
                                    grid.entry((gx, gy)).or_default().push(i);
                                }
                            }
                        }
                        kept_bb.push((lo, hi));
                        kept_area.push(c_area);
                        kept_proxy.push(c_proxy);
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
            ledger.observe(&format!("{kind}: merged claims that are a part of the kept one (extent attributes not taken)"), parts);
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
                claim("reg", "1", 55, 0.0, "yes"),
                claim("osm", "1", 50, 0.0, "apartments"),
                claim("reg", "2", 55, 20.0, "roof"),
                claim("osm", "2", 50, 20.0, "yes"),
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
                pt("bgt_bak", "1", 55, 0.0, "waste_basket"),
                pt("bgt_meub", "2", 55, 1.0, "bench"),
                pt("osm", "3", 50, 1.2, "bench"),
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
        assert!(b.attrs.get("estimated").is_none());
        assert_eq!(ledger.conflicts.len(), 1);
        assert!(ledger.conflicts[0].contains("height"));
    }

    #[test]
    fn partial_extent_merge_preserves_cadastre_attrs_without_clobbering_extent() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let mut main = claim("osm", "1", 50, 0.0, "house");
        main.attrs.insert("levels".into(), json!(3));
        main.attrs.insert("height".into(), json!(10.5));

        let mut wing = Claim {
            source: "cadastre".into(),
            unit: "cadastre".into(),
            fid: "2".into(),
            kind: "building".into(),
            geom: Geom::Area(gx::mp(gx::poly(vec![
                Coord { x: 0.0, y: 0.0 },
                Coord { x: 4.0, y: 0.0 },
                Coord { x: 4.0, y: 4.0 },
                Coord { x: 0.0, y: 4.0 },
                Coord { x: 0.0, y: 0.0 },
            ]))),
            attrs: [
                ("type".into(), json!("garage")),
                ("levels".into(), json!(1)),
                ("height".into(), json!(3.0)),
                ("use_secondary".into(), json!("commercial")),
                ("structure_material".into(), json!("timber")),
                ("building_id".into(), json!("CAD-42")),
            ]
            .into(),
            priority: 40,
            attrs_only: false,
        };
        let mut ledger = Ledger::default();
        let out = fuse(vec![main, wing.clone()], &BTreeMap::new(), &mut ledger);
        let b = &out.get("building")[0];
        assert_eq!(b.s("type"), Some("house"));
        assert_eq!(b.f("levels"), Some(3.0));
        assert_eq!(b.f("height"), Some(10.5));
        assert_eq!(b.s("use_secondary"), Some("commercial"));
        assert_eq!(b.s("structure_material"), Some("timber"));
        assert_eq!(b.s("building_id"), Some("CAD-42"));

        wing.attrs_only = true;
        let out2 = fuse(vec![claim("osm", "1", 50, 0.0, "house"), wing], &BTreeMap::new(), &mut Ledger::default());
        let b2 = &out2.get("building")[0];
        assert_eq!(b2.f("levels"), Some(1.0));
        assert_eq!(b2.s("building_id"), Some("CAD-42"));
    }

    #[test]
    fn high_vertex_polygons_fuse_fast_and_preserve_raw_geom() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let ngon = |cx: f64, cy: f64, r: f64, n: usize| -> Geom {
            let mut pts: Vec<Coord> = (0..n)
                .map(|k| {
                    let a = std::f64::consts::TAU * (k as f64) / (n as f64);
                    let rr = r + 0.05 * (13.0 * a).sin();
                    Coord { x: cx + rr * a.cos(), y: cy + rr * a.sin() }
                })
                .collect();
            pts.push(pts[0]);
            Geom::Area(gx::mp(gx::poly(pts)))
        };
        let n_verts = 1000;
        let mut a = Claim {
            source: "cos2025".into(),
            unit: "cos2025".into(),
            fid: "1".into(),
            kind: "landuse".into(),
            geom: ngon(0.0, 0.0, 40.0, n_verts),
            attrs: [("use".into(), json!("forest"))].into(),
            priority: 40,
            attrs_only: false,
        };
        let b = Claim {
            source: "osm".into(),
            unit: "osm".into(),
            fid: "2".into(),
            kind: "landuse".into(),
            geom: ngon(1.0, 1.0, 40.0, n_verts),
            attrs: [("leaf".into(), json!("broadleaved"))].into(),
            priority: 50,
            attrs_only: false,
        };
        let c = Claim {
            source: "cos2025".into(),
            unit: "cos2025".into(),
            fid: "3".into(),
            kind: "landuse".into(),
            geom: ngon(80.0, 0.0, 41.0, n_verts),
            attrs: [("use".into(), json!("meadow"))].into(),
            priority: 40,
            attrs_only: false,
        };
        let t0 = std::time::Instant::now();
        let mut ledger = Ledger::default();
        let out = fuse(vec![a.clone(), b, c], &BTreeMap::new(), &mut ledger);
        assert!(t0.elapsed() < std::time::Duration::from_secs(1));
        let lu = out.get("landuse");
        assert_eq!(lu.len(), 2);
        let merged = lu.iter().find(|x| x.fid == "2").unwrap();
        assert_eq!(merged.s("use"), Some("forest"));
        assert_eq!(merged.s("leaf"), Some("broadleaved"));
        match &merged.geom {
            Geom::Area(mp) => assert_eq!(vertex_count(mp), n_verts + 1),
            _ => panic!("expected area"),
        }
        a.geom = Geom::Area(MultiPolygon(vec![]));
        let out_empty = fuse(vec![a], &BTreeMap::new(), &mut Ledger::default());
        assert_eq!(out_empty.get("landuse").len(), 1);
    }

    #[test]
    fn oversize_regional_polygons_fuse_without_grid_explosion() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let huge = Claim {
            source: "cos2025".into(),
            unit: "cos2025".into(),
            fid: "huge_1".into(),
            kind: "landuse".into(),
            geom: square(-250_000.0, -250_000.0, 500_000.0),
            attrs: [("use".into(), json!("forest"))].into(),
            priority: 40,
            attrs_only: false,
        };
        let huge_dup = Claim {
            source: "osm".into(),
            unit: "osm".into(),
            fid: "huge_2".into(),
            kind: "landuse".into(),
            geom: square(-249_000.0, -249_000.0, 498_000.0),
            attrs: [("leaf".into(), json!("broadleaved"))].into(),
            priority: 50,
            attrs_only: false,
        };
        let small = Claim {
            source: "osm".into(),
            unit: "osm".into(),
            fid: "small_1".into(),
            kind: "landuse".into(),
            geom: square(0.0, 0.0, 40.0),
            attrs: [("use".into(), json!("grass"))].into(),
            priority: 50,
            attrs_only: false,
        };
        let t0 = std::time::Instant::now();
        let out = fuse(vec![huge, huge_dup, small], &BTreeMap::new(), &mut Ledger::default());
        assert!(t0.elapsed() < std::time::Duration::from_secs(1));
        let lu = out.get("landuse");
        assert_eq!(lu.len(), 2);
        let merged = lu.iter().find(|x| x.fid == "huge_2").unwrap();
        assert_eq!(merged.s("use"), Some("forest"));
        assert_eq!(merged.s("leaf"), Some("broadleaved"));
    }
}
