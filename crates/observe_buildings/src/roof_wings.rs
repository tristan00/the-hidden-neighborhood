use map::claims::matches;
use map::gx::{self, P};
use map::area::ObservedPart;
use observe::world::World;
use anyhow::Result;
use geo::{Area, Contains};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    ridged: String,
    rect_fill: f64,
    aligned: f64,
    cant: f64,
    snap: f64,
    max_lines: usize,
    max_wings: usize,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wing {
    pub s: [f64; 2],
    pub t: [f64; 2],
}

impl Wing {
    fn along_s(&self) -> bool {
        self.s[1] - self.s[0] >= self.t[1] - self.t[0]
    }
    fn width(&self) -> f64 {
        (self.s[1] - self.s[0]).min(self.t[1] - self.t[0])
    }
}

fn lines(mut v: Vec<f64>, snap: f64) -> Vec<f64> {
    v.sort_by(|a, b| a.total_cmp(b));
    let mut out: Vec<Vec<f64>> = vec![];
    for x in v {
        match out.last_mut() {
            Some(g) if x - g[g.len() - 1] < snap => g.push(x),
            _ => out.push(vec![x]),
        }
    }
    out.iter().map(|g| g.iter().sum::<f64>() / g.len() as f64).collect()
}

fn wings_of(ring: &[P], u: P, v: P, d: &Def) -> Option<Vec<Wing>> {
    let n = ring.len();
    let square = (0..n.saturating_sub(1)).all(|i| {
        let e = gx::sub(ring[i + 1], ring[i]);
        let l = gx::len(e);
        l < d.cant || gx::dot(e, u).abs().max(gx::dot(e, v).abs()) >= d.aligned * l
    });
    if !square {
        return None;
    }
    let ss = lines(ring.iter().map(|p| gx::dot(*p, u)).collect(), d.snap);
    let ts = lines(ring.iter().map(|p| gx::dot(*p, v)).collect(), d.snap);
    if ss.len() < 2 || ts.len() < 2 || ss.len().max(ts.len()) > d.max_lines {
        return None;
    }
    let (ns, nt) = (ss.len() - 1, ts.len() - 1);
    let poly = geo::Polygon::new(geo::LineString::new(ring.to_vec()), vec![]);
    let cell: Vec<Vec<bool>> = (0..ns).map(|i| (0..nt).map(|j| poly.contains(&geo::Point(gx::add(gx::mul(u, (ss[i] + ss[i + 1]) / 2.0), gx::mul(v, (ts[j] + ts[j + 1]) / 2.0))))).collect()).collect();
    let full = |i0: usize, i1: usize, j0: usize, j1: usize| (i0..i1).all(|i| (j0..j1).all(|j| cell[i][j]));
    let mut rects = vec![];
    for i0 in 0..ns {
        for i1 in i0 + 1..=ns {
            for j0 in 0..nt {
                for j1 in j0 + 1..=nt {
                    if !full(i0, i1, j0, j1) {
                        continue;
                    }
                    let grows = (i0 > 0 && full(i0 - 1, i0, j0, j1)) || (i1 < ns && full(i1, i1 + 1, j0, j1)) || (j0 > 0 && full(i0, i1, j0 - 1, j0)) || (j1 < nt && full(i0, i1, j1, j1 + 1));
                    if !grows {
                        rects.push((i0, i1, j0, j1));
                    }
                }
            }
        }
    }
    let area = |r: &(usize, usize, usize, usize)| (ss[r.1] - ss[r.0]) * (ts[r.3] - ts[r.2]);
    rects.sort_by(|a, b| area(b).total_cmp(&area(a)));
    let mut covered = vec![vec![false; nt]; ns];
    let mut chosen = vec![];
    for r in rects {
        if (r.0..r.1).all(|i| (r.2..r.3).all(|j| covered[i][j])) {
            continue;
        }
        for row in covered.iter_mut().take(r.1).skip(r.0) {
            for c in row.iter_mut().take(r.3).skip(r.2) {
                *c = true;
            }
        }
        chosen.push(Wing { s: [ss[r.0], ss[r.1]], t: [ts[r.2], ts[r.3]] });
    }
    let all = (0..ns).all(|i| (0..nt).all(|j| !cell[i][j] || covered[i][j]));
    let has_notch = (0..ns).any(|i| (0..nt).any(|j| !cell[i][j] && (ss[i + 1] - ss[i]) >= 1.5 && (ts[j + 1] - ts[j]) >= 1.5));
    if chosen.len() < 2 || chosen.len() > d.max_wings || !all || !has_notch {
        return None;
    }
    let orig = chosen.clone();
    for (k, w) in chosen.iter_mut().enumerate() {
        let me = orig[k];
        for a in orig.iter().filter(|a| **a != me && a.along_s() != me.along_s() && a.width() >= me.width()) {
            let (wx, wy, ax, ay) = if w.along_s() { (&mut w.s, w.t, a.s, a.t) } else { (&mut w.t, w.s, a.t, a.s) };
            let mid = (ax[0] + ax[1]) / 2.0;
            let inside_across = wy[0] >= ay[0] - d.snap && wy[1] <= ay[1] + d.snap;
            if !inside_across {
                continue;
            }
            if wx[1] > mid && wx[1] <= ax[1] + d.snap && wx[0] < ax[0] {
                wx[1] = mid;
            } else if wx[0] < mid && wx[0] >= ax[0] - d.snap && wx[1] > ax[1] {
                wx[0] = mid;
            }
        }
    }
    Some(chosen)
}

fn dominant_axis(ring: &[P]) -> Option<P> {
    let mut best_len = 0.0f64;
    let mut best_u = None;
    for w in ring.windows(2) {
        let e = gx::sub(w[1], w[0]);
        let l = gx::len(e);
        if l > best_len {
            best_len = l;
            best_u = Some(gx::mul(e, 1.0 / l));
        }
    }
    best_u
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("roof_wings")?;
    let high_density_lidar = w.raster("lidar").is_some_and(|r| {
        if let Some(db) = r.band("density") {
            let mut vals = Vec::new();
            let step = (r.w / 16).max(1);
            for j in (0..r.h).step_by(step) {
                for i in (0..r.w).step_by(step) {
                    let v = r.get(db, i, j) as f64;
                    if v.is_finite() && v > 0.0 {
                        vals.push(v);
                    }
                }
            }
            map::quantile(&mut vals, 0.5).is_some_and(|v| v >= 4.0)
        } else {
            let pm = r.pixel_m();
            pm > 0.0 && (1.0 / (pm * pm)) >= 3.9
        }
    });
    let (mut split, mut wings) = (0, 0);
    for b in w.bld.iter_mut() {
        let area = b.poly.unsigned_area();
        if !b.b.parts.is_empty() || b.b.open || b.poly.0.len() != 1 || !b.poly.0[0].interiors().is_empty() || area < 45.0 {
            continue;
        }
        let is_ridged = matches(b.b.roof.as_deref(), &d.ridged);
        let is_res_comm = matches!(b.b.class.as_deref(), Some("house" | "apartments" | "commercial" | "civic")) || b.b.shop;
        let allow_multiwing = is_res_comm || (b.b.roof.is_none() && high_density_lidar);
        if !is_ridged && !allow_multiwing {
            continue;
        }
        let Some((_, obb_u, hl, hs)) = gx::obb(&b.poly) else { continue };
        let obb_area = (2.0 * hl) * (2.0 * hs);
        if obb_area <= 0.0 || area / obb_area > 0.85_f64.min(d.rect_fill) {
            continue;
        }
        let ring = b.poly.0[0].exterior().0.clone();
        let (u, v, ws) = match wings_of(&ring, obb_u, gx::perp(obb_u), &d) {
            Some(ws) => (obb_u, gx::perp(obb_u), ws),
            None => {
                let Some(du) = dominant_axis(&ring) else { continue };
                let dv = gx::perp(du);
                let Some(ws) = wings_of(&ring, du, dv, &d) else { continue };
                (du, dv, ws)
            }
        };
        let widest = ws.iter().map(|x| x.width()).fold(0.0, f64::max);
        let rise = match (b.b.eave, b.b.ridge) {
            (Some(e), Some(r)) if r > e && widest > 0.0 => Some((e, r - e)),
            _ => None,
        };
        let mut parts = vec![];
        let mut covered_area = 0.0f64;
        for x in &ws {
            let corner = |s: f64, t: f64| gx::add(gx::mul(u, s), gx::mul(v, t));
            let (s0, s1, t0, t1) = (x.s[0] - d.snap, x.s[1] + d.snap, x.t[0] - d.snap, x.t[1] + d.snap);
            let rect = gx::mp(gx::poly(vec![corner(s0, t0), corner(s1, t0), corner(s1, t1), corner(s0, t1), corner(s0, t0)]));
            let piece = gx::clean(gx::inter(&rect, &b.poly));
            let pa = piece.unsigned_area();
            if pa < 12.0 {
                continue;
            }
            covered_area += pa;
            let dir = if x.along_s() { u } else { v };
            let part_ridge = rise.map(|(e, r)| e + r * x.width() / widest).or(b.b.ridge);
            parts.push(ObservedPart {
                rings: gx::rings_of(&piece),
                base: b.b.base,
                eave: b.b.eave,
                ridge: part_ridge,
                levels: b.b.levels,
                roof: b.b.roof.clone(),
                roof_dir: Some([dir.x, dir.y]),
                roof_material: b.b.roof_material.clone(),
                roof_colour: b.b.roof_colour,
                wall_material: b.b.wall_material.clone(),
                wall_colour: b.b.wall_colour,
                source: "wing".into(),
                attr_sources: Default::default(),
            });
        }
        if parts.len() >= 2 && covered_area >= 0.90 * area {
            split += 1;
            wings += parts.len();
            b.b.parts = parts;
            b.b.attr_sources.insert("parts".into(), "footprint_wings".into());
        }
    }
    w.ledger.infer("pitched roofs over L, T and U footprints split into wing roofs", split);
    w.ledger.infer("wing roofs", wings);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::area::ObservedBuilding;
    use map::claims::{ByKind, Claim, Geom};
    use map::ledger::Ledger;
    use observe::world::{Bld, Place};

    #[test]
    fn concave_l_footprint_decomposes_into_wings_even_when_ridge_equals_eave() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let l_poly = gx::mp(gx::poly(vec![
            P { x: 0.0, y: 0.0 },
            P { x: 14.0, y: 0.0 },
            P { x: 14.0, y: 6.0 },
            P { x: 6.0, y: 6.0 },
            P { x: 6.0, y: 14.0 },
            P { x: 0.0, y: 14.0 },
            P { x: 0.0, y: 0.0 },
        ]));
        let flat_comm = gx::mp(gx::poly(vec![
            P { x: 20.0, y: 0.0 },
            P { x: 34.0, y: 0.0 },
            P { x: 34.0, y: 6.0 },
            P { x: 26.0, y: 6.0 },
            P { x: 26.0, y: 14.0 },
            P { x: 20.0, y: 14.0 },
            P { x: 20.0, y: 0.0 },
        ]));
        let tiny_notch = gx::mp(gx::poly(vec![
            P { x: 40.0, y: 0.0 },
            P { x: 52.0, y: 0.0 },
            P { x: 52.0, y: 8.5 },
            P { x: 50.8, y: 8.5 },
            P { x: 50.8, y: 10.0 },
            P { x: 40.0, y: 10.0 },
            P { x: 40.0, y: 0.0 },
        ]));
        let mut w = World::new(Place { lat: 0.0, lon: 0.0, half: 80.0, label: "t".into() }, ByKind::default(), vec![], Ledger::default());
        w.bld = vec![
            Bld {
                b: ObservedBuilding { id: 0, class: Some("house".into()), base: Some(0.0), eave: Some(6.0), ridge: Some(6.0), roof: Some("gabled".into()), rings: gx::rings_of(&l_poly), ..Default::default() },
                poly: l_poly.clone(),
                claim: Claim { kind: "building".into(), source: "osm".into(), unit: String::new(), fid: "b0".into(), priority: 10, attrs_only: false, geom: Geom::Area(l_poly), attrs: Default::default() },
            },
            Bld {
                b: ObservedBuilding { id: 1, class: Some("commercial".into()), base: Some(0.0), eave: Some(8.0), ridge: Some(8.0), roof: Some("flat".into()), rings: gx::rings_of(&flat_comm), ..Default::default() },
                poly: flat_comm.clone(),
                claim: Claim { kind: "building".into(), source: "osm".into(), unit: String::new(), fid: "b1".into(), priority: 10, attrs_only: false, geom: Geom::Area(flat_comm), attrs: Default::default() },
            },
            Bld {
                b: ObservedBuilding { id: 2, class: Some("house".into()), base: Some(0.0), eave: Some(6.0), ridge: Some(6.0), roof: Some("gabled".into()), rings: gx::rings_of(&tiny_notch), ..Default::default() },
                poly: tiny_notch.clone(),
                claim: Claim { kind: "building".into(), source: "osm".into(), unit: String::new(), fid: "b2".into(), priority: 10, attrs_only: false, geom: Geom::Area(tiny_notch), attrs: Default::default() },
            },
        ];
        run(&mut w).unwrap();
        assert_eq!(w.bld[0].b.parts.len(), 2);
        assert_eq!(w.bld[0].b.parts[0].source, "wing");
        assert_eq!(w.bld[0].b.attr_sources.get("parts").map(String::as_str), Some("footprint_wings"));
        assert_eq!(w.bld[1].b.parts.len(), 2);
        assert_eq!(w.bld[1].b.attr_sources.get("parts").map(String::as_str), Some("footprint_wings"));
        assert!(w.bld[2].b.parts.is_empty());
    }
}
