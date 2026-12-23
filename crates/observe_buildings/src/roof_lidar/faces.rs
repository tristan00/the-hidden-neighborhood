use super::planes::Fit;
use crate::fit::z_at;
use map::grid::Mask;
use map::gx::{self, P};
use map::schema::RoofFace;
use serde::Deserialize;

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct FaceDef {
    pub simplify: f64,
    pub min_area: f64,
    pub max_slope: f64,
}

pub fn faces(pts: &[[f64; 3]], fit: &Fit, poly: &geo::MultiPolygon, step: f64, inset: f64, tol: f64, d: &FaceDef) -> Vec<RoofFace> {
    let Some(bb) = geo::BoundingRect::bounding_rect(poly) else { return vec![] };
    let (x0, y0) = ((bb.min().x / step).floor() * step - step, (bb.min().y / step).floor() * step - step);
    let nx = ((bb.max().x - x0) / step).ceil() as usize + 1;
    let ny = ((bb.max().y - y0) / step).ceil() as usize + 1;
    let at = |x: f64, y: f64| -> Option<usize> {
        let (i, j) = (((x - x0) / step).floor(), ((y - y0) / step).floor());
        (i >= 0.0 && j >= 0.0 && (i as usize) < nx && (j as usize) < ny).then(|| j as usize * nx + i as usize)
    };
    let lims: Vec<(f64, f64)> = fit
        .planes
        .iter()
        .map(|pl| {
            let margin = (inset + step) * pl.slope.to_radians().tan() + tol;
            ((pl.lo - margin).max(0.0), pl.hi + margin)
        })
        .collect();
    let mut label: Vec<Option<usize>> = vec![None; nx * ny];
    for (p, l) in pts.iter().zip(&fit.label) {
        if let (Some(k), Some(l)) = (at(p[0], p[1]), l) {
            if fit.planes[*l].slope <= d.max_slope {
                label[k] = Some(*l);
            }
        }
    }
    let mut inside = Mask::empty(nx, ny, x0, y0, step);
    inside.fill(poly, true);
    loop {
        let mut next = label.clone();
        let mut grew = false;
        for k in 0..nx * ny {
            if label[k].is_some() || !inside.v[k] {
                continue;
            }
            let (i, j) = (k % nx, k / nx);
            let (cx, cy) = (x0 + (i as f64 + 0.5) * step, y0 + (j as f64 + 0.5) * step);
            let near = [(i.wrapping_sub(1), j), (i + 1, j), (i, j.wrapping_sub(1)), (i, j + 1)]
                .into_iter()
                .filter(|(a, b)| *a < nx && *b < ny)
                .filter_map(|(a, b)| label[b * nx + a])
                .find(|&l| {
                    let z = z_at(&fit.planes[l].c, cx, cy);
                    z >= lims[l].0 && z <= lims[l].1
                });
            if near.is_some() {
                next[k] = near;
                grew = true;
            }
        }
        label = next;
        if !grew {
            break;
        }
    }
    if !fit.planes.is_empty() {
        let mut rem: Vec<usize> = (0..nx * ny).filter(|&k| inside.v[k] && label[k].is_none()).collect();
        while !rem.is_empty() {
            let mut next = label.clone();
            let mut any = false;
            rem.retain(|&k| {
                let (i, j) = (k % nx, k / nx);
                let (cx, cy) = (x0 + (i as f64 + 0.5) * step, y0 + (j as f64 + 0.5) * step);
                let cand = [(i.wrapping_sub(1), j), (i + 1, j), (i, j.wrapping_sub(1)), (i, j + 1)]
                    .into_iter()
                    .filter(|(a, b)| *a < nx && *b < ny)
                    .filter_map(|(a, b)| label[b * nx + a])
                    .min_by(|&la, &lb| {
                        let za = z_at(&fit.planes[la].c, cx, cy);
                        let zb = z_at(&fit.planes[lb].c, cx, cy);
                        let da = if za < lims[la].0 { lims[la].0 - za } else if za > lims[la].1 { za - lims[la].1 } else { 0.0 };
                        let db = if zb < lims[lb].0 { lims[lb].0 - zb } else if zb > lims[lb].1 { zb - lims[lb].1 } else { 0.0 };
                        da.total_cmp(&db)
                    });
                if let Some(l) = cand {
                    next[k] = Some(l);
                    any = true;
                    false
                } else {
                    true
                }
            });
            label = next;
            if !any {
                break;
            }
        }
    }
    let dec = map::units::decimal_scale(gx::gd().decimals);
    let mut out = vec![];
    for (l, pl) in fit.planes.iter().enumerate() {
        if pl.slope > d.max_slope {
            continue;
        }
        let mut m = Mask::empty(nx, ny, x0, y0, step);
        for k in 0..nx * ny {
            m.v[k] = inside.v[k] && label[k] == Some(l);
        }
        let shape = gx::inter(&m.polys(d.simplify), poly);
        for pg in &shape.0 {
            if geo::Area::unsigned_area(pg) < d.min_area {
                continue;
            }
            let ring: Vec<[f64; 3]> = pg
                .exterior()
                .0
                .iter()
                .map(|c: &P| {
                    let q = gx::round_pt(*c);
                    let z = z_at(&pl.c, c.x, c.y).clamp(lims[l].0, lims[l].1);
                    [q[0], q[1], (z * dec).round() / dec]
                })
                .collect();
            out.push(RoofFace { ring, source: "lidar".into(), inferred: false });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::roof_lidar::planes::Pl;

    #[test]
    fn steep_plane_does_not_plunge_across_unlabelled_extension() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let poly = gx::mp(gx::poly(vec![P { x: 0.0, y: 0.0 }, P { x: 20.0, y: 0.0 }, P { x: 20.0, y: 10.0 }, P { x: 0.0, y: 10.0 }, P { x: 0.0, y: 0.0 }]));
        let mut pts = vec![];
        let mut label = vec![];
        for ix in 1..=7 {
            let x = ix as f64 * 0.5;
            for iy in 1..=18 {
                let y = iy as f64 * 0.5;
                pts.push([x, y, 10.0 - x]);
                label.push(Some(0));
            }
        }
        let fit = Fit {
            planes: vec![Pl { c: [10.0, -1.0, 0.0], share: 1.0, slope: 45.0, az: 90.0, lo: 6.5, hi: 9.5 }],
            label,
            fitted: 1.0,
            median: 0.0,
            rms: 0.0,
            close: 1.0,
        };
        let d = FaceDef { simplify: 0.5, min_area: 1.0, max_slope: 67.0 };
        let fs = faces(&pts, &fit, &poly, 0.5, 0.75, 0.15, &d);
        assert!(!fs.is_empty());
        let min_z = fs.iter().flat_map(|f| f.ring.iter().map(|p| p[2])).fold(f64::INFINITY, f64::min);
        assert!(min_z >= 5.0, "roof face plunged to {min_z} m across unlabelled extension");
    }
}
