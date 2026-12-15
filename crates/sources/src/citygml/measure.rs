//! What the boundary surfaces measure, in map coordinates (x east, y north, metres; z as the source
//! gives it): the ground under a building, its highest and lowest roof points, each roof face's
//! slope and aspect, and its footprint.

use super::model::{Kind, Ring, Surface};
use geo::{Coord, LineString, MultiPolygon, Polygon};
use map::units::DEG_TURN;

/// one roof face: slope and aspect from its polygons' summed normal, its altitudes, its outline
pub struct Face {
    pub slope_deg: f64,
    /// compass bearing (clockwise from north) the face looks down to; none for a level face
    pub aspect_deg: Option<f64>,
    pub z_min: f64,
    pub z_max: f64,
    pub area: MultiPolygon,
}

fn zs<'a>(s: impl Iterator<Item = &'a Surface> + 'a) -> impl Iterator<Item = f64> + 'a {
    s.flat_map(|s| s.polys.iter().flatten().flatten().map(|p| p[2]))
}

fn min(v: impl Iterator<Item = f64>) -> Option<f64> {
    v.fold(None, |m: Option<f64>, z| Some(m.map_or(z, |m| m.min(z))))
}

fn max(v: impl Iterator<Item = f64>) -> Option<f64> {
    v.fold(None, |m: Option<f64>, z| Some(m.map_or(z, |m| m.max(z))))
}

/// the ground altitude: the lowest point of the ground surfaces, else of the walls (a building
/// modelled without its floor stands where its walls end)
pub fn ground(s: &[&Surface]) -> Option<f64> {
    min(zs(s.iter().copied().filter(|s| s.kind == Kind::Ground))).or_else(|| min(zs(s.iter().copied().filter(|s| s.kind == Kind::Wall))))
}

/// the highest roof point and the main roof's eave altitude. When every roof face is flat, the
/// eave equals the top (zero roof rise, even if a lower wing sits beside it). When sloped faces
/// exist, the eave is the bottom of the sloped faces vertically connected to the highest sloped
/// face, so a 1-storey flat extension or porch does not drag a multi-storey building's eave down.
pub fn roof_span(s: &[&Surface], faces: &[Face], flat_deg: f64) -> Option<(f64, f64)> {
    let roof = || s.iter().copied().filter(|s| s.kind == Kind::Roof);
    let top = max(zs(roof()))?;
    if faces.is_empty() {
        return Some((top, min(zs(roof()))?));
    }
    let sloped: Vec<&Face> = faces.iter().filter(|f| f.slope_deg > flat_deg).collect();
    if sloped.is_empty() {
        return Some((top, top));
    }
    let peak = sloped.iter().max_by(|a, b| a.z_max.total_cmp(&b.z_max))?;
    let mut band_lo = peak.z_min;
    loop {
        let next = sloped.iter().filter(|f| f.z_max >= band_lo).map(|f| f.z_min).fold(band_lo, f64::min);
        if next >= band_lo {
            break;
        }
        band_lo = next;
    }
    Some((top.max(peak.z_max), band_lo))
}

/// Newell's normal of a ring (twice its vector area), turned to face up
fn normal(r: &Ring) -> [f64; 3] {
    let mut n = [0.0; 3];
    for (a, b) in r.iter().zip(r.iter().cycle().skip(1)) {
        n[0] += (a[1] - b[1]) * (a[2] + b[2]);
        n[1] += (a[2] - b[2]) * (a[0] + b[0]);
        n[2] += (a[0] - b[0]) * (a[1] + b[1]);
    }
    if n[2] < 0.0 {
        n = [-n[0], -n[1], -n[2]];
    }
    n
}

fn polygon(rings: &[Ring]) -> Option<Polygon> {
    let ls = |r: &Ring| LineString::new(r.iter().map(|p| Coord { x: p[0], y: p[1] }).collect());
    let p = Polygon::new(ls(rings.first()?), rings[1..].iter().map(ls).collect());
    (geo::Area::unsigned_area(&p) > 0.0).then_some(p)
}

/// the union of the surfaces' polygons seen from above
pub fn outline<'a>(s: impl Iterator<Item = &'a Surface>) -> MultiPolygon {
    let ps: Vec<Polygon> = s.flat_map(|s| s.polys.iter()).filter_map(|r| polygon(r)).collect();
    map::gx::union_polys(&ps)
}

/// a building's footprint: its ground surfaces, else the outline of its roof
pub fn footprint(s: &[&Surface]) -> MultiPolygon {
    let g = outline(s.iter().copied().filter(|s| s.kind == Kind::Ground));
    if g.0.is_empty() {
        outline(s.iter().copied().filter(|s| s.kind == Kind::Roof))
    } else {
        g
    }
}

/// a roof surface as a face; none when it holds no area
pub fn face(s: &Surface) -> Option<Face> {
    let mut n = [0.0; 3];
    for p in &s.polys {
        let q = normal(&p[0]);
        n = [n[0] + q[0], n[1] + q[1], n[2] + q[2]];
    }
    let h = n[0].hypot(n[1]);
    if h == 0.0 && n[2] == 0.0 {
        return None;
    }
    let area = outline(std::iter::once(s));
    Some(Face {
        slope_deg: h.atan2(n[2]).to_degrees(),
        aspect_deg: (h > 0.0).then(|| n[0].atan2(n[1]).to_degrees().rem_euclid(DEG_TURN)),
        z_min: min(zs(std::iter::once(s)))?,
        z_max: max(zs(std::iter::once(s)))?,
        area,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn surf(zs: &[f64]) -> Surface {
        Surface { id: None, kind: Kind::Roof, polys: vec![vec![zs.iter().enumerate().map(|(i, &z)| [i as f64, 0.0, z]).collect()]] }
    }

    fn mk_face(slope_deg: f64, z_min: f64, z_max: f64) -> Face {
        Face { slope_deg, aspect_deg: None, z_min, z_max, area: MultiPolygon::new(vec![]) }
    }

    #[test]
    fn roof_span_ignores_flat_annex_and_disjoint_porch() {
        let s = surf(&[2.8, 6.5, 10.0]);
        let faces = vec![
            mk_face(40.0, 6.5, 10.0),
            mk_face(40.0, 6.5, 10.0),
            mk_face(0.0, 2.8, 2.8),   // 1-storey flat extension
            mk_face(25.0, 2.6, 3.5),  // low disjoint porch roof
        ];
        let (top, low) = roof_span(&[&s], &faces, 6.5).unwrap();
        assert_eq!((top, low), (10.0, 6.5));
    }

    #[test]
    fn roof_span_flat_building_with_low_wing_has_zero_rise() {
        let s = surf(&[3.0, 12.0]);
        let faces = vec![mk_face(1.0, 12.0, 12.0), mk_face(0.5, 3.0, 3.0)];
        let (top, low) = roof_span(&[&s], &faces, 6.5).unwrap();
        assert_eq!((top, low), (12.0, 12.0));
    }
}
