//! Wing roofs: a pitched roof over an L, T or U footprint is one roof per wing, not one ridge over
//! the bounding rectangle. A footprint whose walls run along its two axes (short cants allowed) is
//! snapped to a grid of its wall lines; the largest rectangles of grid cells that cannot grow are its
//! wings, chosen largest first until they cover it. Each wing's ridge runs along its long side. A
//! wing whose end runs through a wing at least as wide, across it, stops at that wing's ridge line:
//! its gable or hip then lies under the wider roof, and the two roofs meet in valleys as real cross
//! wings do. The wings share the building's eave; each rises at the building's pitch (the widest
//! wing rises as the building's roof does). They become the building's parts (drawn as buildings of
//! their own), clipped to its outline, marked inferred.

use map::claims::matches;
use map::gx::{self, P};
use map::schema::Part;
use observe::world::World;
use anyhow::Result;
use geo::{Area, Contains};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    /// roof shapes drawn along a ridge (the others are not split into wings)
    ridged: String,
    /// footprints filling at least this share of their oriented rectangle are rectangles
    rect_fill: f64,
    /// a wall runs along an axis when its direction is within this cosine of it ...
    aligned: f64,
    /// ... unless it is shorter than this (m): a cant or a corner chamfer
    cant: f64,
    /// wall lines closer than this (m) are one
    snap: f64,
    /// at most this many wall lines along each axis, and this many wings
    max_lines: usize,
    max_wings: usize,
}

/// a wing in the footprint's frame: [s0, s1] along u, [t0, t1] along v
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

/// the wings of an outline ring (in the frame u, v), trimmed where they run through a wider one;
/// None when it is not made of wings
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
    // maximal full rectangles of cells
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
    // the largest first, while each covers a cell not yet covered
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
    if chosen.len() < 2 || chosen.len() > d.max_wings || !all {
        return None;
    }
    // a wing's end running through a wider (or as wide) wing across it stops at that wing's ridge line
    let orig = chosen.clone();
    for (k, w) in chosen.iter_mut().enumerate() {
        let me = orig[k];
        for a in orig.iter().filter(|a| **a != me && a.along_s() != me.along_s() && a.width() >= me.width()) {
            // in w's frame: x along w's ridge, y across it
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

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("roof_wings")?;
    let (mut split, mut wings) = (0, 0);
    for b in w.bld.iter_mut() {
        if !b.b.parts.is_empty() || b.b.open || !matches(Some(&b.b.roof), &d.ridged) || b.b.ridge <= b.b.eave || b.poly.0.len() != 1 || !b.poly.0[0].interiors().is_empty() {
            continue;
        }
        let Some((_, u, hl, hs)) = gx::obb(&b.poly) else { continue };
        if b.poly.unsigned_area() >= d.rect_fill * (2.0 * hl) * (2.0 * hs) {
            continue;
        }
        let v = gx::perp(u);
        let ring = b.poly.0[0].exterior().0.clone();
        let Some(ws) = wings_of(&ring, u, v, &d) else { continue };
        let widest = ws.iter().map(|x| x.width()).fold(0.0, f64::max);
        let rise = b.b.ridge - b.b.eave;
        let mut parts = vec![];
        for x in &ws {
            let corner = |s: f64, t: f64| gx::add(gx::mul(u, s), gx::mul(v, t));
            // grown by the snap so the clip to the outline keeps the true walls
            let (s0, s1, t0, t1) = (x.s[0] - d.snap, x.s[1] + d.snap, x.t[0] - d.snap, x.t[1] + d.snap);
            let rect = gx::mp(gx::poly(vec![corner(s0, t0), corner(s1, t0), corner(s1, t1), corner(s0, t1), corner(s0, t0)]));
            let piece = gx::clean(gx::inter(&rect, &b.poly));
            if piece.unsigned_area() <= gx::gd().sliver_area {
                continue;
            }
            let dir = if x.along_s() { u } else { v };
            let mut inferred: Vec<String> = b.b.inferred.iter().filter(|k| ["height", "levels", "roof", "roof_height", "wall_material", "roof_material", "roof_colour"].contains(&k.as_str())).cloned().collect();
            inferred.push("footprint: a wing of the building's outline (roof_wings)".into());
            parts.push(Part {
                rings: gx::rings_of(&piece),
                base: b.b.base,
                eave: b.b.eave,
                ridge: b.b.eave + rise * x.width() / widest,
                levels: b.b.levels,
                roof: b.b.roof.clone(),
                roof_dir: [dir.x, dir.y],
                roof_material: b.b.roof_material.clone(),
                roof_colour: b.b.roof_colour.clone(),
                wall_material: b.b.wall_material.clone(),
                wall_colour: b.b.wall_colour.clone(),
                source: "wing".into(),
                inferred,
            });
        }
        if parts.len() >= 2 {
            split += 1;
            wings += parts.len();
            b.b.parts = parts;
        }
    }
    w.ledger.infer("pitched roofs over L, T and U footprints split into wing roofs", split);
    w.ledger.infer("wing roofs", wings);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn def() -> Def {
        map::defs::init(&map::defs::test_root());
        map::defs::load("concepts/roof_wings").unwrap()
    }

    #[test]
    fn an_l_is_two_wings_the_narrower_stopping_at_the_wider_ridge() {
        // a 12 x 6 m main wing along x, a 5 m wide wing running north from its west end to y = 11
        let p = |x: f64, y: f64| P { x, y };
        let ring = vec![p(0.0, 0.0), p(12.0, 0.0), p(12.0, 6.0), p(5.0, 6.0), p(5.0, 11.0), p(0.0, 11.0), p(0.0, 0.0)];
        let ws = wings_of(&ring, p(1.0, 0.0), p(0.0, 1.0), &def()).unwrap();
        assert_eq!(ws.len(), 2, "{ws:?}");
        let main = ws.iter().find(|w| w.along_s()).unwrap();
        let wing = ws.iter().find(|w| !w.along_s()).unwrap();
        assert_eq!((main.s, main.t), ([0.0, 12.0], [0.0, 6.0]));
        // the 5 m wing runs from the main wing's ridge line (y = 3) to its end
        assert_eq!((wing.s, wing.t), ([0.0, 5.0], [3.0, 11.0]));
    }

    #[test]
    fn a_rectangle_and_a_round_outline_are_not_wings() {
        let p = |x: f64, y: f64| P { x, y };
        let rect = vec![p(0.0, 0.0), p(10.0, 0.0), p(10.0, 6.0), p(0.0, 6.0), p(0.0, 0.0)];
        assert!(wings_of(&rect, p(1.0, 0.0), p(0.0, 1.0), &def()).is_none());
        let oct: Vec<P> = (0..=8).map(|k| {
            let a = k as f64 * std::f64::consts::TAU / 8.0;
            p(10.0 * a.cos(), 10.0 * a.sin())
        }).collect();
        assert!(wings_of(&oct, p(1.0, 0.0), p(0.0, 1.0), &def()).is_none());
    }
}
