use crate::authority::{SidewalkClaim, SourceKind};
use crate::scene::{dist_seg, Scene, Vec2};

const STEP_M: f32 = 4.0;

pub fn from_osm_sidewalks(m: &mut Scene) {
    let paths = m.paths.clone();
    for (wi, w) in m.roads.clone().iter().enumerate() {
        let (mut hits, mut n) = ([0usize; 2], 0usize);
        for seg in w.points.windows(2) {
            let len = (seg[1].x - seg[0].x).hypot(seg[1].y - seg[0].y);
            if len < 2.0 {
                continue;
            }
            let u = Vec2::new((seg[1].x - seg[0].x) / len, (seg[1].y - seg[0].y) / len);
            let nrm = Vec2::new(-u.y, u.x);
            let mut s = 1.0;
            while s < len - 1.0 {
                let c = Vec2::new(seg[0].x + u.x * s, seg[0].y + u.y * s);
                s += STEP_M;
                n += 1;
                for (k, side) in [1.0f32, -1.0].iter().enumerate() {
                    let mut best: Option<f32> = None;
                    for p in &paths {
                        for ps in p.points.windows(2) {
                            let pl = (ps[1].x - ps[0].x).hypot(ps[1].y - ps[0].y);
                            if pl < 1.0 {
                                continue;
                            }
                            let cos = ((ps[1].x - ps[0].x) * u.x + (ps[1].y - ps[0].y) * u.y).abs() / pl;
                            if cos < 0.95 {
                                continue;
                            }
                            let d = dist_seg(c, ps[0], ps[1]);
                            let mid = Vec2::new((ps[0].x + ps[1].x) * 0.5, (ps[0].y + ps[1].y) * 0.5);
                            let on_side = ((mid.x - c.x) * nrm.x + (mid.y - c.y) * nrm.y) * side > 0.0;
                            let beyond = d - w.width * 0.5;
                            if on_side && (1.0..=9.0).contains(&beyond) && best.is_none_or(|b| d < b) {
                                best = Some(d);
                            }
                        }
                    }
                    if best.is_some() {
                        hits[k] += 1;
                    }
                }
            }
        }
        if n < 3 || hits[0] * 2 < n || hits[1] * 2 < n {
            continue;
        }
        m.roads[wi].set_sidewalk(SourceKind::Osm, SidewalkClaim::SeparatePaths);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::Way;

    #[test]
    fn separate_sidewalk_geometry_does_not_claim_grass() {
        let mut m = Scene::default();
        let mut r = Way::new(vec![Vec2::new(10.0, 20.0), Vec2::new(90.0, 20.0)], 8.0);
        r.set_sidewalk(SourceKind::FineModel, SidewalkClaim::Present { walk_m: Some(1.5), verge_m: Some(0.0), sides: crate::scene::WalkSides::Both });
        m.roads.push(r);
        for y in [10.0, 30.0] { m.paths.push(Way::new(vec![Vec2::new(10.0, y), Vec2::new(90.0, y)], 1.5)); }
        from_osm_sidewalks(&mut m);
        assert_eq!(m.roads[0].export_sidewalk().1, None);
        assert!(!m.roads[0].walk_claim.is_modelled());
    }
}
