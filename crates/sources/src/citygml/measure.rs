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

/// the highest and lowest roof points
pub fn roof_span(s: &[&Surface]) -> Option<(f64, f64)> {
    let roof = || s.iter().copied().filter(|s| s.kind == Kind::Roof);
    Some((max(zs(roof()))?, min(zs(roof()))?))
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

    fn roof(ring: Ring) -> Surface {
        Surface { kind: Kind::Roof, id: None, polys: vec![vec![ring]] }
    }

    /// a face rising to the north looks south (aspect 180) at its pitch; a level one has no aspect
    #[test]
    fn slope_and_aspect_of_faces() {
        let f = face(&roof(vec![[0.0, 0.0, 10.0], [10.0, 0.0, 10.0], [10.0, 10.0, 20.0], [0.0, 10.0, 20.0]])).unwrap();
        assert!((f.slope_deg - 45.0).abs() < 1e-9 && (f.aspect_deg.unwrap() - 180.0).abs() < 1e-9);
        assert!((f.z_min - 10.0).abs() < 1e-12 && (f.z_max - 20.0).abs() < 1e-12);
        assert!((geo::Area::unsigned_area(&f.area) - 100.0).abs() < 1e-9);
        // written clockwise, rising to the east: looks west
        let f = face(&roof(vec![[0.0, 0.0, 5.0], [0.0, 10.0, 5.0], [10.0, 10.0, 8.0], [10.0, 0.0, 8.0]])).unwrap();
        assert!((f.aspect_deg.unwrap() - 270.0).abs() < 1e-9);
        let f = face(&roof(vec![[0.0, 0.0, 5.0], [4.0, 0.0, 5.0], [4.0, 4.0, 5.0]])).unwrap();
        assert!(f.slope_deg.abs() < 1e-12 && f.aspect_deg.is_none());
    }
}
