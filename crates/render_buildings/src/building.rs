//! One building's volume: walls from the base (lowered by `foot` to reach the lowest ground) up to
//! the roof; a flat roof at the eave, or the form the map states (defs/render/roofs.toml [form])
//! rising from the eave to the ridge over the footprint's bounding rectangle along roof_dir (gable
//! walls rise with it). Walls in their stated colour, else their material's (defs/render/walls.toml).

use crate::roof::Planes;
use crate::{colour, Defs};
use map::schema::Building;
use render_kit::plane::{grow, inside, open_ring, polygons, triangulate};
use render_kit::{Builder, Paint, Pt};

pub fn draw(b: &mut Builder, bl: &Building, d: &Defs, foot: f64) {
    let wall = Paint::new("wall", colour(&bl.wall_colour, &d.walls.colour, &bl.wall_material));
    let roof = Paint::new("roof", colour(&bl.roof_colour, &d.roofs.colour, &bl.roof_material));
    let rise = bl.ridge - bl.eave;
    let form = d.roofs.form(&bl.roof);
    for poly in polygons(&bl.rings) {
        if form.kind == "flat" || rise <= 0.0 {
            for ring in &poly {
                b.walls(open_ring(ring), bl.base + foot, &|_| bl.eave, &wall);
            }
            b.cap(&poly, &|_| bl.eave, &roof);
            continue;
        }
        let planes = Planes::of(bl.roof_dir, form, &poly, &d.roofs);
        // roof: the footprint (grown by the overhang where the form has eaves; past the walls the
        // planes keep falling), its triangles split wherever the planes meet so each piece is planar
        let grown = if form.eaves { grow(open_ring(poly[0]), d.roofs.overhang) } else { poly[0].clone() };
        let mut roof_poly: Vec<&Vec<Pt>> = vec![&grown];
        roof_poly.extend(poly[1..].iter().copied());
        let (pts, tris) = triangulate(&roof_poly);
        let mut pieces = vec![];
        for tri in tris.chunks(3) {
            planes.pieces([pts[tri[0] as usize], pts[tri[1] as usize], pts[tri[2] as usize]], &mut pieces);
        }
        // walls up to the roof, with a point wherever an edge passes under a line where two of its
        // planes meet (gable walls rise with it)
        let walls: Vec<Vec<Pt>> = poly
            .iter()
            .map(|ring| {
                let r = open_ring(ring);
                let mut pts: Vec<Pt> = vec![];
                for i in 0..r.len() {
                    let (a, c) = (r[i], r[(i + 1) % r.len()]);
                    pts.push(a);
                    planes.edge(a, c, &mut pts);
                }
                pts
            })
            .collect();
        // the top reaches the ridge the map states, wherever the footprint lets the planes rise
        // (a courtyard's wings, or an outline the rectangle's middle misses, stop short of 1):
        // the highest of the roof's corners over the walls and within them
        let rings: Vec<Vec<Pt>> = poly.iter().map(|r| r.to_vec()).collect();
        let within = pieces.iter().flatten().filter(|p| inside(&rings, **p));
        let top = walls.iter().flatten().chain(within).map(|p| planes.share(*p)).fold(f64::NEG_INFINITY, f64::max);
        let top = if top > 0.0 { top } else { 1.0 };
        let z = |p: Pt| bl.eave + rise * planes.share(p) / top;
        for [a, c, e] in pieces {
            b.tri([a[0], a[1], z(a)], [c[0], c[1], z(c)], [e[0], e[1], z(e)], &roof);
        }
        for pts in &walls {
            b.walls(pts, bl.base + foot, &z, &wall);
        }
    }
}
