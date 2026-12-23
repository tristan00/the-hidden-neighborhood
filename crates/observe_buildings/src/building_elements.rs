use map::claims::matches;
use map::gx::{self, P};
use map::layers::Element;
use observe::world::World;
use anyhow::Result;
use geo::{Area, Contains, Intersects};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Porch {
    classes: String,
    height: [f64; 2],
    out: [f64; 2],
    min_depth: f64,
    eave: f64,
    min_width: f64,
    min_area: f64,
    max_vegetation: f64,
    vegetation: Vec<String>,
}

#[derive(Deserialize)]
struct Def {
    porch: Porch,
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("building_elements")?;
    let rd: crate::roof_lidar::Def = w.def("roof_lidar")?;
    let lidar = crate::roof_lidar::sample::Lidar::of(w, &rd.lidar);
    if let Err(why) = &lidar {
        w.ledger.gap("porches measured in the lidar", why.clone());
    }
    let step = rd.sample.step;
    let carriage = w.net.carriage.clone();
    let polys: Vec<geo::MultiPolygon> = w.bld.iter().map(|b| b.poly.clone()).collect();
    let boxes: Vec<Option<geo::Rect>> = polys.iter().map(geo::BoundingRect::bounding_rect).collect();
    let in_building = |p: P| boxes.iter().zip(&polys).any(|(bx, m)| bx.is_some_and(|r| p.x >= r.min().x && p.x <= r.max().x && p.y >= r.min().y && p.y <= r.max().y) && m.contains(&geo::Point(p)));
    let cover = w.cover.clone();
    let veg: Vec<&str> = d.porch.vegetation.iter().map(String::as_str).collect();
    let (mut porches, mut green) = (0, 0);
    let mut new: Vec<(usize, Element)> = vec![];
    for (bi, b) in w.bld.iter().enumerate() {
        let Ok(l) = &lidar else { continue };
        if !b.b.class.as_deref().is_none_or(|c| matches(Some(c), &d.porch.classes)) || b.b.doors.is_empty() {
            continue;
        }
        let Some(ground) = b.b.ground.zip(w.area.terrain.as_ref()).map(|(g, t)| g + t.datum) else { continue };
        let Some(pg) = b.poly.0.first() else { continue };
        let ring = &geo::Orient::orient(pg, geo::orient::Direction::Default).exterior().0.clone();
        let mut seen_walls = vec![];
        for door in &b.b.doors {
            let dp = P { x: door.p[0], y: door.p[1] };
            let Some(e) = (0..ring.len().saturating_sub(1)).min_by(|&x, &y| gx::seg_dist(dp, ring[x], ring[x + 1]).total_cmp(&gx::seg_dist(dp, ring[y], ring[y + 1]))) else { continue };
            if seen_walls.contains(&e) {
                continue;
            }
            seen_walls.push(e);
            let (a, c) = (ring[e], ring[e + 1]);
            let len = gx::dist(a, c);
            let t = gx::norm(gx::sub(c, a));
            let o = P { x: t.y, y: -t.x };
            let mut cols: Vec<(f64, f64, Vec<f64>)> = vec![];
            let mut s = step / 2.0;
            while s < len {
                let mut off = d.porch.out[0];
                let mut col = 0.0;
                let mut col_hs = vec![];
                while off < d.porch.out[1] {
                    let p = gx::add(gx::add(a, gx::mul(t, s)), gx::mul(o, off));
                    let Some(h) = l.top(p).map(|z| z - ground) else { break };
                    if h > d.porch.height[1] && off < d.porch.eave {
                        off += step;
                        continue;
                    }
                    if h < d.porch.height[0] || h > d.porch.height[1] {
                        break;
                    }
                    if in_building(p) || carriage.contains(&geo::Point(p)) {
                        break;
                    }
                    col = off;
                    col_hs.push(h);
                    off += step;
                }
                if col >= d.porch.min_depth {
                    cols.push((s, col, col_hs));
                }
                s += step;
            }
            let at = gx::dot(gx::sub(dp, a), t);
            let mut runs: Vec<Vec<&(f64, f64, Vec<f64>)>> = vec![];
            for c in &cols {
                match runs.last_mut() {
                    Some(r) if c.0 - r[r.len() - 1].0 <= step + step / 2.0 => r.push(c),
                    _ => runs.push(vec![c]),
                }
            }
            let gap = |r: &Vec<&(f64, f64, Vec<f64>)>| (r[0].0 - at).max(at - r[r.len() - 1].0).max(0.0);
            let Some(run) = runs.iter().min_by(|x, y| gap(x).total_cmp(&gap(y))).filter(|r| gap(r) <= d.porch.min_width) else { continue };
            let (s0, s1) = (run[0].0, run[run.len() - 1].0);
            let depth = run.iter().map(|c| c.1).fold(0.0, f64::max);
            let mut hs: Vec<f64> = run.iter().flat_map(|c| c.2.iter().copied()).collect();
            let cells = hs.len();
            let width = s1 - s0 + step;
            if hs.is_empty() || width < d.porch.min_width || cells as f64 * step * step < d.porch.min_area {
                continue;
            }
            let depth = depth + step / 2.0;
            let outline = gx::mp(gx::poly(vec![gx::add(a, gx::mul(t, s0 - step / 2.0)), gx::add(a, gx::mul(t, s1 + step / 2.0)), gx::add(gx::add(a, gx::mul(t, s1 + step / 2.0)), gx::mul(o, depth)), gx::add(gx::add(a, gx::mul(t, s0 - step / 2.0)), gx::mul(o, depth)), gx::add(a, gx::mul(t, s0 - step / 2.0))]));
            if let Some(c) = &cover {
                let (sh, _) = c.shares(&outline);
                if veg.iter().map(|k| sh.get(*k).copied().unwrap_or(0.0)).sum::<f64>() > d.porch.max_vegetation {
                    green += 1;
                    continue;
                }
            }
            if outline.unsigned_area() <= 0.0 || polys.iter().enumerate().any(|(k, m)| k != bi && m.intersects(&outline)) {
                continue;
            }
            let h = map::quantile(&mut hs, 0.5).unwrap_or(f64::NAN);
            let mid = gx::add(a, gx::mul(t, (s0 + s1) / 2.0));
            new.push((bi, Element { kind: "porch".into(), p: gx::round_pt(mid), dir: [o.x, o.y], z: 0.0, size: [width, depth, h], source: "lidar".into(), ..Default::default() }));
            porches += 1;
        }
    }
    let mut has_solar = vec![false; w.bld.len()];
    let mut solar = 0usize;
    let mut solar_rejected = 0usize;
    let mut mapped_by_src: std::collections::BTreeMap<String, Vec<(usize, geo::MultiPolygon, String, f64, bool)>> = std::collections::BTreeMap::new();
    for cl in w.facts.get("solar") {
        let Some(a) = cl.area() else { continue };
        let Some(c) = geo::Centroid::centroid(a).map(|p| p.0) else { continue };
        let Some(bi) = w.bld.iter().position(|b| b.poly.contains(&geo::Point(c))) else { continue };
        let area = a.unsigned_area();
        if area < 1.5 {
            solar_rejected += 1;
            continue;
        }
        let has_install_attr = cl.s("status").is_some() || cl.f("capacity").is_some() || cl.f("power").is_some() || cl.f("panels").is_some();
        mapped_by_src.entry(cl.source.clone()).or_default().push((bi, a.clone(), cl.key(), area, has_install_attr));
    }
    let mut potential_sources: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    for (src, items) in &mapped_by_src {
        if items.iter().any(|it| it.4) {
            continue;
        }
        let mut by_bld: std::collections::BTreeMap<usize, f64> = std::collections::BTreeMap::new();
        for (bi, _, _, area, _) in items {
            *by_bld.entry(*bi).or_default() += *area;
        }
        let whole_roof_blds = by_bld
            .iter()
            .filter(|&(&bi, &tot)| {
                let ba = w.bld[bi].poly.unsigned_area();
                ba > 0.0 && tot >= 0.50 * ba
            })
            .count();
        if by_bld.len() >= 5 && whole_roof_blds * 10 >= by_bld.len() * 4 {
            potential_sources.insert(src.clone());
            w.ledger.gap(
                &format!("solar layer rejected as whole-roof potential ({src})"),
                format!("{whole_roof_blds}/{} buildings covered >=50% without installation attributes", by_bld.len()),
            );
            solar_rejected += items.len();
        }
    }
    for (src, items) in mapped_by_src {
        if potential_sources.contains(&src) {
            continue;
        }
        let mut bld_totals: std::collections::BTreeMap<usize, f64> = std::collections::BTreeMap::new();
        for (bi, _, _, area, _) in &items {
            *bld_totals.entry(*bi).or_default() += *area;
        }
        for (bi, a, key, area, _) in items {
            let bpoly = &w.bld[bi].poly;
            let ba = bpoly.unsigned_area();
            if ba <= 0.0 || area > 0.45 * ba || bld_totals.get(&bi).copied().unwrap_or(0.0) > 0.50 * ba {
                solar_rejected += 1;
                continue;
            }
            let outside = gx::minus(&a, bpoly).unsigned_area();
            if outside > 0.10 * area {
                solar_rejected += 1;
                continue;
            }
            let Some((c, u, hl, hs)) = gx::obb(&a) else {
                solar_rejected += 1;
                continue;
            };
            if 4.0 * hl * hs > 0.55 * ba {
                solar_rejected += 1;
                continue;
            }
            let b = &w.bld[bi].b;
            let pitched = b.roof.as_deref().is_some_and(|r| r != "flat")
                && b.ridge.zip(b.eave).is_some_and(|(r, e)| r > e + 0.1);
            let mut anchor = c;
            let mut pw = 2.0 * hl;
            let mut pd = 2.0 * hs;
            if pitched {
                if let Some([rx, ry]) = b.roof_dir {
                    let rl = rx.hypot(ry).max(1e-6);
                    let rd = P { x: rx / rl, y: ry / rl };
                    let perp = P { x: -rd.y, y: rd.x };
                    if let Some((bc, _, _, b_hs)) = gx::obb(bpoly) {
                        let off = gx::dot(gx::sub(anchor, bc), perp);
                        let half_span = (b_hs - 0.35).max(0.8);
                        if pd > half_span && off.abs() < half_span * 0.45 {
                            solar_rejected += 1;
                            continue;
                        }
                        if off.abs() < 0.35 {
                            let sgn = if off >= 0.0 { 1.0 } else { -1.0 };
                            let shift = (pd * 0.5 + 0.35).min(half_span * 0.55);
                            anchor = gx::add(anchor, gx::mul(perp, sgn * shift));
                        }
                        pd = pd.min(half_span);
                        pw = pw.min((b_hs * 2.5).max(pw));
                    }
                }
            }
            if !bpoly.contains(&geo::Point(anchor)) {
                solar_rejected += 1;
                continue;
            }
            let z = b.eave.map(|e| e - b.base.unwrap_or(0.0)).unwrap_or(0.0);
            new.push((bi, Element { kind: "solar_panel".into(), p: gx::round_pt(anchor), dir: [u.x, u.y], z, size: [pw, pd, 0.0], source: key, ..Default::default() }));
            has_solar[bi] = true;
            solar += 1;
        }
    }
    let seen = solar_seen(w);
    let mut seen_n = 0usize;
    for (bi, e) in seen {
        if !has_solar[bi] {
            has_solar[bi] = true;
            new.push((bi, e));
            seen_n += 1;
        }
    }
    let mut imagery_solar = 0usize;
    for sc in &w.solar_candidates {
        let Some(b) = w.bld.get(sc.bld) else { continue };
        if has_solar[sc.bld] || b.b.open || b.poly.unsigned_area() < 16.0 || b.b.class.as_deref() == Some("outbuilding") {
            continue;
        }
        let Some(c) = geo::Centroid::centroid(&b.poly).map(|p| p.0) else { continue };
        let (_, u, hl, hs) = gx::obb(&b.poly).unwrap_or((c, P { x: 1.0, y: 0.0 }, 2.0, 1.5));
        let dir = b.b.roof_dir.unwrap_or([u.x, u.y]);
        let pitched = b.b.roof.as_deref().is_some_and(|r| r != "flat");
        let (pw, pd, anchor) = if pitched {
            let dl = dir[0].hypot(dir[1]).max(1e-6);
            let perp = P { x: -dir[1] / dl, y: dir[0] / dl };
            let pw = (hl * 0.72).clamp(1.6, 4.4);
            let pd = (hs * 0.44).clamp(0.9, 2.2);
            let cand = gx::add(c, gx::mul(perp, (hs * 0.48).max(pd * 0.5 + 0.25)));
            let anchor = if b.poly.contains(&geo::Point(cand)) { cand } else { c };
            (pw, pd, anchor)
        } else {
            ((hl * 0.8).clamp(1.6, 5.0), (hs * 0.6).clamp(1.0, 3.0), c)
        };
        let z = b.b.eave.map(|e| e - b.b.base.unwrap_or(0.0)).unwrap_or(0.0);
        new.push((
            sc.bld,
            Element { kind: "solar_panel".into(), p: gx::round_pt(anchor), dir, z, size: [pw, pd, 0.0], source: "roof_imagery".into(), ..Default::default() },
        ));
        has_solar[sc.bld] = true;
        imagery_solar += 1;
    }
    for (bi, e) in new {
        w.bld[bi].b.elements.push(e);
    }
    w.ledger.observe("porches measured in the lidar at house doors", porches);
    w.ledger.observe("porch candidates left out: the orthophoto shows vegetation there", green);
    w.ledger.observe("solar panels mapped on roofs", solar);
    if solar_rejected > 0 {
        w.ledger.observe("solar polygons rejected (whole-roof potential, overhang or ridge straddle)", solar_rejected);
    }
    w.ledger.observe("solar panels detected by roof imagery", imagery_solar);
    if w.cover.as_ref().is_some_and(|c| c.layers.contains_key(SOLAR_LAYER)) {
        w.ledger.observe("solar panels seen on roofs by the imagery detector", seen_n);
    } else {
        w.ledger.gap("solar panels seen in imagery", format!("no {SOLAR_LAYER} layer in the aerial cover here"));
    }
    Ok(())
}

const SOLAR_LAYER: &str = "owl";
const SOLAR_CLASS: &str = "solar_panel";

fn solar_seen(w: &World) -> Vec<(usize, Element)> {
    let Some(cv) = w.cover.as_ref() else { return vec![] };
    let Some(l) = cv.layers.get(SOLAR_LAYER) else { return vec![] };
    let Some(k) = owl_classes().iter().position(|c| c == SOLAR_CLASS) else { return vec![] };
    let mut out = vec![];
    for (bi, b) in w.bld.iter().enumerate() {
        let cells = map::grid::Mask::of(&cv.mask(&[], &b.poly, cv.cell), &b.poly);
        let at = |i: usize| geo::Coord { x: cells.x0 + ((i % cells.nx) as f64 + 0.5) * cells.cell, y: cells.y0 + ((i / cells.nx) as f64 + 0.5) * cells.cell };
        let global = |q: geo::Coord| {
            let (gi, gj) = (((q.x - cv.x0) / cv.cell).floor(), ((q.y - cv.y0) / cv.cell).floor());
            (gi >= 0.0 && gj >= 0.0 && (gi as usize) < cv.nx && (gj as usize) < cv.ny).then(|| gj as usize * cv.nx + gi as usize)
        };
        let pts: Vec<geo::Coord> = (0..cells.v.len()).filter(|&i| cells.v[i]).map(at).filter(|q| global(*q).and_then(|g| l.get(g)).is_some_and(|v| *v == k as f32)).collect();
        if pts.len() < 3 {
            continue;
        }
        let hull = geo::ConvexHull::convex_hull(&geo::MultiPoint::from(pts.clone()));
        let mp = geo::MultiPolygon::new(vec![hull]);
        let (Some(c), Some((_, u, hl, hs))) = (geo::Centroid::centroid(&mp).map(|p| p.0), gx::obb(&mp)) else { continue };
        let z = b.b.eave.map(|e| e - b.b.base.unwrap_or(0.0)).unwrap_or(0.0);
        out.push((bi, Element { kind: "solar_panel".into(), p: gx::round_pt(c), dir: [u.x, u.y], z, size: [2.0 * hl, 2.0 * hs, 0.0], source: "owl_ortho".into(), ..Default::default() }));
    }
    out
}

fn owl_classes() -> Vec<String> {
    #[derive(serde::Deserialize)]
    struct L {
        layer: Vec<Lay>,
    }
    #[derive(serde::Deserialize)]
    struct Lay {
        name: String,
        #[serde(default)]
        classes: Vec<String>,
    }
    map::defs::load::<L>("concepts/aerial_cover").ok().and_then(|l| l.layer.into_iter().find(|x| x.name == SOLAR_LAYER)).map(|x| x.classes).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::area::ObservedBuilding;
    use map::claims::{ByKind, Claim, Geom};
    use map::ledger::Ledger;
    use observe::world::{Bld, Place, SolarCandidate};

    #[test]
    fn solar_candidates_fuse_without_duplicating_mapped_solar_facts() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let p0 = gx::mp(gx::rect_poly(0.0, 0.0, 10.0, 10.0));
        let p1 = gx::mp(gx::rect_poly(20.0, 0.0, 30.0, 10.0));
        let solar_fact = Claim {
            kind: "solar".into(),
            source: "solar_arcgis".into(),
            unit: String::new(),
            fid: "s1".into(),
            priority: 10,
            attrs_only: false,
            geom: Geom::Area(gx::mp(gx::rect_poly(2.0, 2.0, 6.0, 6.0))),
            attrs: Default::default(),
        };
        let mut w = World::new(Place { lat: 0.0, lon: 0.0, half: 50.0, label: "t".into() }, ByKind::new(vec![solar_fact]), vec![], Ledger::default());
        w.bld = vec![
            Bld {
                b: ObservedBuilding { id: 0, eave: Some(6.0), base: Some(0.0), rings: gx::rings_of(&p0), ..Default::default() },
                poly: p0.clone(),
                claim: Claim { kind: "building".into(), source: "osm".into(), unit: String::new(), fid: "b0".into(), priority: 10, attrs_only: false, geom: Geom::Area(p0), attrs: Default::default() },
            },
            Bld {
                b: ObservedBuilding { id: 1, eave: Some(6.0), base: Some(0.0), rings: gx::rings_of(&p1), ..Default::default() },
                poly: p1.clone(),
                claim: Claim { kind: "building".into(), source: "osm".into(), unit: String::new(), fid: "b1".into(), priority: 10, attrs_only: false, geom: Geom::Area(p1), attrs: Default::default() },
            },
        ];
        w.solar_candidates = vec![SolarCandidate { bld: 0, prob: 0.9 }, SolarCandidate { bld: 1, prob: 0.85 }];
        run(&mut w).unwrap();
        assert_eq!(w.bld[0].b.elements.len(), 1);
        assert_eq!(w.bld[0].b.elements[0].source, "solar_arcgis:s1");
        assert_eq!(w.bld[1].b.elements.len(), 1);
        assert_eq!(w.bld[1].b.elements[0].kind, "solar_panel");
        assert_eq!(w.bld[1].b.elements[0].source, "roof_imagery");
    }

    #[test]
    fn whole_roof_potential_source_without_attributes_is_rejected() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let mut claims = Vec::new();
        let mut blds = Vec::new();
        for i in 0..6 {
            let x0 = i as f64 * 20.0;
            let p = gx::mp(gx::rect_poly(x0, 0.0, x0 + 6.0, 5.0));
            blds.push(Bld {
                b: ObservedBuilding { id: i, roof: Some("gabled".into()), eave: Some(3.0), ridge: Some(4.5), base: Some(0.0), rings: gx::rings_of(&p), ..Default::default() },
                poly: p.clone(),
                claim: Claim { kind: "building".into(), source: "osm".into(), unit: String::new(), fid: format!("b{i}"), priority: 10, attrs_only: false, geom: Geom::Area(p.clone()), attrs: Default::default() },
            });
            claims.push(Claim {
                kind: "solar".into(),
                source: "solar_arcgis".into(),
                unit: String::new(),
                fid: format!("s{i}"),
                priority: 10,
                attrs_only: false,
                geom: Geom::Area(p),
                attrs: Default::default(),
            });
        }
        let mut w = World::new(Place { lat: 0.0, lon: 0.0, half: 100.0, label: "t".into() }, ByKind::new(claims), vec![], Ledger::default());
        w.bld = blds;
        run(&mut w).unwrap();
        assert!(w.bld.iter().all(|b| b.b.elements.iter().all(|e| e.kind != "solar_panel")));
    }
}
