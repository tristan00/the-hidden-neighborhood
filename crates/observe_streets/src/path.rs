use map::area::{ObservedPath, ObservedSurface};
use map::claims::{matches, Claim};
use map::gx::{self, P};
use observe::world::World;
use anyhow::Result;
use geo::{Area, Contains, Length};
use serde::Deserialize;

#[derive(Deserialize)]
struct Def {
    kind: String,
    sidewalk_kind: String,
    classes: String,
    steps_class: String,
    width_valid: [f64; 2],
    default_surface: String,
    area_kind: String,
    area_class: String,
    area_max: f64,
    area_share: f64,
    slack: f64,
    min_len: f64,
    sample: f64,
    pitch: Pitch,
}

#[derive(Deserialize)]
struct Pitch {
    kind: String,
    type_pat: String,
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("path")?;
    let mut claims: Vec<Claim> = w.facts.get(&d.kind).iter().filter(|c| matches(c.s("class"), &d.classes)).cloned().collect();
    let have: std::collections::BTreeSet<String> = claims.iter().map(|c| c.fid.clone()).collect();
    claims.extend(w.facts.get(&d.sidewalk_kind).iter().filter(|c| !have.contains(&c.fid)).cloned());
    let band = if claims.is_empty() { gx::empty() } else { geo::Buffer::buffer(&w.net.outer, d.slack) };
    let mut obstacles: Vec<(geo::Rect, &geo::Polygon)> = Vec::new();
    if !claims.is_empty() {
        for mp in w.bld.iter().map(|b| &b.poly).chain(w.lots.iter().map(|l| &l.poly)).chain([&band, &w.mapped]) {
            for p in &mp.0 {
                if let Some(bb) = geo::BoundingRect::bounding_rect(p) {
                    obstacles.push((bb, p));
                }
            }
        }
    }
    let areas: Vec<(geo::MultiPolygon, Option<geo::Rect>)> = w
        .facts
        .get(&d.area_kind)
        .iter()
        .filter(|c| matches(c.s("class"), &d.area_class))
        .filter_map(|c| {
            let a = c.area()?;
            Some((a.clone(), geo::BoundingRect::bounding_rect(a)))
        })
        .collect();
    let (mut drawn, mut from_area) = (0, 0);
    struct PathWork {
        path: ObservedPath,
        surface: Option<(String, Option<String>, geo::MultiPolygon, String)>,
        from_area: usize,
    }
    let work: Vec<Option<PathWork>> = {
        use rayon::prelude::*;
        claims
            .par_iter()
            .map(|c| {
                let l = c.line()?;
                if l.len() < 2 || !l.iter().any(|p| w.in_bounds(*p)) {
                    return None;
                }
                let class = c.s("class").unwrap_or(&d.sidewalk_kind).to_string();
                let is_steps = matches(Some(&class), &d.steps_class);
                let len = gx::length(l);
                let n = (len / d.sample).ceil().max(1.0) as usize;
                let pts: Vec<P> = (0..=n).map(|k| gx::along(l, len * k as f64 / n as f64).0).collect();
                let pbb = pts.iter().fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |b, p| [b[0].min(p.x), b[1].min(p.y), b[2].max(p.x), b[3].max(p.y)]);
                let area = areas.iter().find_map(|(a, bb)| {
                    let r = (*bb)?;
                    if r.max().x < pbb[0] || r.min().x > pbb[2] || r.max().y < pbb[1] || r.min().y > pbb[3] {
                        return None;
                    }
                    let hits = pts.iter().filter(|p| p.x >= r.min().x && p.x <= r.max().x && p.y >= r.min().y && p.y <= r.max().y && a.contains(&geo::Point(**p))).count();
                    (hits as f64 >= d.area_share * pts.len() as f64).then_some(a)
                });
                let stated = c.f("width").filter(|x| *x >= d.width_valid[0] && *x <= d.width_valid[1]);
                let mut l_fa = 0;
                let width_obs = match (stated, area) {
                    (Some(x), _) => Some(x),
                    (None, Some(a)) => {
                        l_fa = 1;
                        let per: f64 = a.0.iter().map(|p| geo::Euclidean.length(p.exterior())).sum();
                        Some((2.0 * a.unsigned_area() / per.max(d.sample)).min(d.area_max))
                    }
                    (None, None) => None,
                };
                let stated_s = c.s("surface").and_then(map::surface::normalize_surface).map(str::to_string);
                let surface_mat = stated_s.clone();
                let surface = if let Some(w_val) = width_obs {
                    let strip = gx::strip(l, w_val / 2.0, w_val / 2.0);
                    let near_polys: Vec<geo::MultiPolygon> = match geo::BoundingRect::bounding_rect(&strip) {
                        Some(sb) => obstacles
                            .iter()
                            .filter(|(ob, _)| ob.min().x <= sb.max().x && ob.max().x >= sb.min().x && ob.min().y <= sb.max().y && ob.max().y >= sb.min().y)
                            .map(|(_, p)| geo::MultiPolygon(vec![(*p).clone()]))
                            .collect(),
                        None => vec![],
                    };
                    let part = if near_polys.is_empty() {
                        gx::clean(strip)
                    } else {
                        let near_out = gx::union_all(&near_polys);
                        gx::clean(gx::minus(&strip, &near_out))
                    };
                    let part = geo::MultiPolygon(part.0.into_iter().filter(|p| p.unsigned_area() >= d.min_len * w_val).collect());
                    (!part.0.is_empty()).then(|| (stated_s.clone().unwrap_or_else(|| d.default_surface.clone()), surface_mat.clone(), part, c.source.clone()))
                } else {
                    None
                };
                let path = ObservedPath {
                    class,
                    line: gx::line_of(l),
                    width: width_obs,
                    surface: stated_s,
                    step_count: c.f("step_count").filter(|k| *k >= 1.0).map(|k| k as u32),
                    steps: is_steps,
                    source: c.source.clone(),
                };
                Some(PathWork { path, surface, from_area: l_fa })
            })
            .collect()
    };
    for pw in work.into_iter().flatten() {
        from_area += pw.from_area;
        w.area.paths.push(pw.path);
        if let Some((kind, mat, part, src)) = pw.surface {
            w.area.surfaces.push(ObservedSurface {
                kind,
                rings: gx::rings_of(&part),
                lot: None,
                source: src,
                lift: None,
                area_use: None,
                material: mat,
                colour: None,
            });
            drawn += 1;
        }
    }
    w.ledger.observe("public paths recorded", w.area.paths.len());
    w.ledger.observe("public paths with observed geometry drawn outside streets and lots", drawn);
    w.ledger.observe("path widths read from the footway area they run in", from_area);
    pitches(w, &d.pitch);
    Ok(())
}

fn pitches(w: &mut World, d: &Pitch) {
    let mut n = 0;
    for c in w.facts.get(&d.kind).iter().filter(|c| matches(c.s("type"), &d.type_pat)) {
        let Some(a) = c.area() else { continue };
        let Some((ctr, _, _, _)) = gx::obb(a) else { continue };
        if !w.in_bounds(ctr) {
            continue;
        }
        let sport_s = c.s("sport").unwrap_or("").to_string();
        w.area.surfaces.push(ObservedSurface {
            kind: "pitch".into(),
            rings: gx::rings_of(a),
            lot: None,
            source: c.source.clone(),
            lift: None,
            area_use: (!sport_s.is_empty()).then_some(sport_s),
            material: c.s("surface").and_then(map::surface::normalize_surface).map(str::to_string),
            colour: None,
        });
        n += 1;
    }
    w.ledger.observe("mapped sport pitches", n);
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::claims::{ByKind, Geom};
    use map::ledger::Ledger;
    use observe::world::Place;

    #[test]
    fn paths_without_surface_or_with_raw_osm_surface_emit_canonical_kinds() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let mk = |fid: &str, y: f64, surf: Option<&str>| {
            let mut attrs = std::collections::BTreeMap::new();
            attrs.insert("class".into(), serde_json::json!("footway"));
            attrs.insert("width".into(), serde_json::json!(2.0));
            if let Some(s) = surf {
                attrs.insert("surface".into(), serde_json::json!(s));
            }
            Claim { source: "osm".into(), unit: String::new(), fid: fid.into(), kind: "path".into(), geom: Geom::Line(vec![P { x: -10.0, y }, P { x: 10.0, y }]), attrs, priority: 1, attrs_only: false }
        };
        let facts = ByKind::new(vec![mk("p0", 0.0, None), mk("p1", 5.0, Some("pebblestone")), mk("p2", 10.0, Some("concrete:plates"))]);
        let mut w = World::new(Place { lat: 52.21, lon: 5.39, half: 30.0, label: "nl_0013".into() }, facts, vec![], Ledger::default());
        run(&mut w).unwrap();
        let pal = map::defs::raw("render/palette").unwrap();
        let order: Vec<&str> = pal["surface_order"].as_array().unwrap().iter().filter_map(|v| v.as_str()).collect();
        assert_eq!(w.area.surfaces.len(), 3);
        for s in &w.area.surfaces {
            assert!(order.contains(&s.kind.as_str()), "unexpected surface kind {}", s.kind);
        }
        assert!(w.area.surfaces.iter().any(|s| s.kind == "walk"));
        assert!(w.area.surfaces.iter().any(|s| s.kind == "gravel" && s.material.as_deref() == Some("gravel")));
        assert!(w.area.surfaces.iter().any(|s| s.kind == "concrete" && s.material.as_deref() == Some("concrete")));
    }
}
