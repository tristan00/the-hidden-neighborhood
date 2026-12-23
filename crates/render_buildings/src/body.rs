use crate::occlude::Neighbours;
use crate::openings::{self, Place};
use crate::roof::Planes;
use crate::structure::{self, Kind};
use crate::wall::{self, Hole, Occlusion, Ring};
use crate::{look, Defs};
use map::gx;
use map::layers::Opening;
use render_kit::plane::{grow, inside, open_ring, polygons, signed_area, triangulate};
use render_kit::{Builder, Paint, Pt, P3};

pub struct Body<'a> {
    pub bi: usize,
    pub part: Option<usize>,
    pub ground: f64,
    pub neighbours: Option<&'a Neighbours>,
    pub rings: &'a [Vec<Pt>],
    pub base: f64,
    pub eave: f64,
    pub ridge: f64,
    pub roof: &'a str,
    pub roof_dir: Pt,
    pub roof_material: &'a str,
    pub roof_colour: &'a [u8],
    pub wall_material: &'a str,
    pub wall_colour: &'a [u8],
    pub wells: &'a [usize],
    pub overhang: f64,
    pub floor: f64,
    pub foot: f64,
    pub wear: f64,
    pub inside: bool,
    pub structure: Kind,
    pub piers: bool,
    pub finish: &'a str,
    pub faces: &'a [map::schema::RoofFace],
    pub anchor: Pt,
}

fn ring_walls(b: &mut Builder, r: &Ring, holes: &[Hole], occ: Option<&Occlusion>, kind: Kind, d: &Defs) {
    match kind {
        Kind::Walled => wall::draw(b, r, holes, occ),
        Kind::Open => structure::posts(b, r, &d.walls.structure, occ),
        Kind::Glass => {
            wall::draw(b, r, holes, occ);
            structure::bars(b, r, &d.walls.structure, occ);
        }
        Kind::Decks(n) => structure::decks(b, r, &d.walls.structure, n, r.wall, occ),
    }
}

fn emit_ledge(b: &mut Builder, occ: Option<&Occlusion>, a: Pt, c: Pt, out: Pt, width: f64, z0: f64, z1: f64, paint: &Paint) {
    for (sa, sc) in wall::unoccluded_spans(occ, a, c, out, z0, z1) {
        b.bar(sa, sc, width, z0, z1, paint);
    }
}

fn out_sign(rings: &[Vec<Pt>], k: usize) -> f64 {
    let r = open_ring(&rings[k]);
    let hole = r.first().is_some_and(|p| rings.iter().enumerate().any(|(j, o)| j != k && inside(std::slice::from_ref(o), *p)));
    if (signed_area(r) > 0.0) != hole {
        1.0
    } else {
        -1.0
    }
}

fn starts(r: &[Pt]) -> Vec<f64> {
    let mut s = vec![0.0];
    for i in 0..r.len() {
        let (a, c) = (r[i], r[(i + 1) % r.len()]);
        s.push(s[i] + ((c[0] - a[0]).powi(2) + (c[1] - a[1]).powi(2)).sqrt());
    }
    s
}

pub fn key(role: &str, material: &str) -> String {
    format!("{role}/{}", if material.is_empty() { "unknown" } else { material })
}

pub fn draw(b: &mut Builder, body: &Body, ops: &[&Opening], d: &Defs) {
    let _ = body.anchor;
    let wall_c = look(body.wall_colour, &d.walls.colour, body.wall_material);
    let s = &d.walls.structure;
    let glasshouse = body.structure == Kind::Glass;
    let clear = Paint::new("glass/clear", d.openings.glass);
    let mut wall_key = key("wall", body.wall_material);
    if d.walls.finishes.iter().any(|f| *f == format!("{}/{}", body.wall_material, body.finish)) {
        wall_key = format!("{wall_key}/{}", body.finish);
    }
    let wall = if glasshouse { clear.clone() } else { Paint::new(&wall_key, wall_c).worn(body.wear, body.base + body.foot) };
    let glass = if body.inside { clear.clone() } else { Paint::new("glass", d.interior.wall) };
    let plinth_c = look(&[], &d.walls.plinth, body.wall_material);
    let plinth = if glasshouse {
        Paint::new("wall/brick", s.dwarf_colour)
    } else if wall_key.starts_with("wall/brick") || wall_key.starts_with("wall/stone") {
        Paint::new(&wall_key, render_kit::scale(plinth_c, 0.96)).worn(body.wear, body.base + body.foot)
    } else {
        Paint::new("plinth", plinth_c).worn(body.wear, body.base + body.foot)
    };
    let rise = body.ridge - body.eave;
    let form = d.roofs.form(body.roof).filter(|f| f.kind != "flat" && rise > 0.0);
    let roof_key = key("roof", body.roof_material);
    let roof_c = look(body.roof_colour, &d.roofs.colour, body.roof_material);
    let roof = if glasshouse { clear.clone() } else { Paint::new(&roof_key, roof_c).along(body.roof_dir) };
    let index = |r: &Vec<Pt>| body.rings.iter().position(|x| std::ptr::eq(x, r)).unwrap_or(0);
    let (z0, floor) = (body.base + body.foot, body.base + if glasshouse { body.floor.max(s.dwarf) } else { body.floor });
    let occ = body.neighbours.map(|n| Occlusion {
        bi: body.bi,
        part: body.part,
        eave: body.eave,
        ground: body.ground,
        neighbours: n,
    });
    let visible_ops: Vec<&Opening> = ops
        .iter()
        .copied()
        .filter(|o| {
            let Some(nb) = body.neighbours else { return true };
            let Some(ring) = body.rings.get(o.ring) else { return true };
            let r = open_ring(ring);
            if o.edge >= r.len() {
                return true;
            }
            let (a, c) = (r[o.edge], r[(o.edge + 1) % r.len()]);
            let l = ((c[0] - a[0]).powi(2) + (c[1] - a[1]).powi(2)).sqrt();
            if l <= 1e-4 {
                return true;
            }
            let ax = [(c[0] - a[0]) / l, (c[1] - a[1]) / l];
            let s = out_sign(body.rings, o.ring);
            let out = [ax[1] * s, -ax[0] * s];
            let p = [a[0] + ax[0] * o.along, a[1] + ax[1] * o.along];
            let wz = body.ground + body.base + o.sill + o.height * 0.5;
            !nb.is_occluded_at(body.bi, body.part, body.ground + body.eave, p, out, wz)
        })
        .collect();
    let holes = |k: usize| -> Vec<Hole> {
        let s = starts(open_ring(&body.rings[k]));
        visible_ops
            .iter()
            .filter(|o| o.ring == k && o.edge + 1 < s.len())
            .map(|o| {
                let c = s[o.edge] + o.along;
                let max_z1 = (body.eave - 0.15).max(body.base + o.sill + 0.25);
                let z1 = (body.base + o.sill + o.height).min(max_z1);
                Hole { s0: c - o.width / 2.0, s1: c + o.width / 2.0, z0: body.base + o.sill, z1, reveal: o.reveal }
            })
            .collect()
    };
    let faces = if glasshouse || form.is_none() { None } else { crate::faces::Faces::of(body.faces, body.base, body.eave, body.ridge, body.rings) };
    if let Some(f) = &faces {
        let tol = d.roofs.faces.seek;
        let fascia = Paint::new("trim", render_kit::scale(d.openings.sill.colour, 0.86));
        let ridge = Paint::new("trim", render_kit::scale(roof_c, 0.82));
        f.draw(b, body.rings, d.roofs.faces.step, tol, d.roofs.thickness * 0.85, &roof, &fascia, &ridge);
        if !body.inside {
            let attic_ceil = Paint::new("inner_wall", d.interior.wall);
            for poly in polygons(body.rings) {
                let min_z = poly
                    .iter()
                    .flat_map(|r| open_ring(r))
                    .map(|p| f.top(*p, tol))
                    .fold(f64::INFINITY, f64::min)
                    .min(body.eave);
                let ceil_z = min_z - 0.16;
                let (pts, tris) = triangulate(&poly);
                for tri in tris.chunks(3) {
                    let (p0, p1, p2) = (pts[tri[0] as usize], pts[tri[1] as usize], pts[tri[2] as usize]);
                    b.tri([p0[0], p0[1], ceil_z], [p2[0], p2[1], ceil_z], [p1[0], p1[1], ceil_z], &attic_ceil);
                }
            }
        }
        for (k, ring) in body.rings.iter().enumerate() {
            let seek = tol.max(0.35);
            let top = |p: Pt| f.top(p, seek);
            let sgn = out_sign(body.rings, k);
            let bent_pts = f.bent(open_ring(ring), tol);
            let r = Ring { pts: &bent_pts, out_sign: sgn, foot: z0, floor, top: &top, wall: &wall, plinth: &plinth };
            if body.piers {
                structure::piers(b, &r, &d.walls.structure, &plinth, occ.as_ref());
            }
            ring_walls(b, &Ring { foot: if body.piers { floor } else { z0 }, ..r }, &holes(k), occ.as_ref(), body.structure, d);
        }
    }
    for poly in polygons(body.rings).into_iter().filter(|_| faces.is_none()) {
        let Some(form) = form else {
            for ring in &poly {
                let k = index(ring);
                let r = Ring { pts: open_ring(ring), out_sign: out_sign(body.rings, k), foot: z0, floor, top: &|_| body.eave, wall: &wall, plinth: &plinth };
                if body.piers {
                    structure::piers(b, &r, &d.walls.structure, &plinth, occ.as_ref());
                    ring_walls(b, &Ring { foot: floor, ..r }, &holes(k), occ.as_ref(), body.structure, d);
                    continue;
                }
                ring_walls(b, &r, &holes(k), occ.as_ref(), body.structure, d);
            }
            if let Kind::Decks(n) = body.structure {
                let deck = Paint::new("floor/concrete", s.deck_colour);
                let soffit = Paint::new("concrete", render_kit::scale(s.deck_colour, 0.72));
                let (pts, tris) = triangulate(&poly);
                for k in 1..n {
                    let z = floor + (body.eave - floor) * k as f64 / n as f64;
                    b.cap(&poly, &|_| z, &deck);
                    for tri in tris.chunks(3) {
                        let (p0, p1, p2) = (pts[tri[0] as usize], pts[tri[1] as usize], pts[tri[2] as usize]);
                        b.tri([p0[0], p0[1], z - 0.14], [p2[0], p2[1], z - 0.14], [p1[0], p1[1], z - 0.14], &soffit);
                    }
                }
                for tri in tris.chunks(3) {
                    let (p0, p1, p2) = (pts[tri[0] as usize], pts[tri[1] as usize], pts[tri[2] as usize]);
                    b.tri([p0[0], p0[1], body.eave - 0.14], [p2[0], p2[1], body.eave - 0.14], [p1[0], p1[1], body.eave - 0.14], &soffit);
                }
            }
            if body.base > 0.0 {
                let under = Paint::new("trim", render_kit::scale(wall_c, 0.78));
                let (pts, tris) = triangulate(&poly);
                for tri in tris.chunks(3) {
                    let (p0, p1, p2) = (pts[tri[0] as usize], pts[tri[1] as usize], pts[tri[2] as usize]);
                    b.tri([p0[0], p0[1], z0], [p2[0], p2[1], z0], [p1[0], p1[1], z0], &under);
                }
            }
            if let Some(nb) = body.neighbours.filter(|_| body.part.is_some()) {
                let roof_z = body.ground + body.eave;
                let owned_poly: Vec<Vec<Pt>> = poly.iter().map(|r| r.to_vec()).collect();
                let mut rem = gx::poly_of(&owned_poly);
                for v in nb.part_volumes(body.bi) {
                    if v.part == body.part {
                        continue;
                    }
                    let covers_roof = (v.base <= roof_z + 0.02 && v.eave > roof_z + 0.02)
                        || ((v.eave - roof_z).abs() <= 0.02 && v.part < body.part);
                    if covers_roof {
                        rem = gx::minus(&rem, &gx::poly_of(&v.rings));
                    }
                }
                let rem_rings = gx::rings_of(&rem);
                for cap_poly in polygons(&rem_rings) {
                    b.cap(&cap_poly, &|_| body.eave, &roof);
                }
            } else {
                b.cap(&poly, &|_| body.eave, &roof);
            }
            if body.structure == Kind::Walled && !glasshouse && body.eave > floor + 0.3 {
                let tall = (body.eave - floor) > 4.2;
                let para_h = if tall { 0.34 } else { 0.18 };
                let coping = Paint::new("trim", render_kit::scale(d.openings.sill.colour, 0.92));
                let outer = open_ring(poly[0]);
                let s_out = out_sign(body.rings, index(poly[0]));
                for i in 0..outer.len() {
                    let (a, c) = (outer[i], outer[(i + 1) % outer.len()]);
                    let elen = (c[0] - a[0]).hypot(c[1] - a[1]);
                    if elen > 0.05 {
                        let ax = [(c[0] - a[0]) / elen, (c[1] - a[1]) / elen];
                        let out = [ax[1] * s_out, -ax[0] * s_out];
                        for (sa, sc) in wall::unoccluded_spans(occ.as_ref(), a, c, out, body.eave - 0.02, body.eave - 0.01) {
                            b.bar(sa, sc, 0.20, body.eave - 0.04, body.eave + para_h - 0.07, &wall);
                            b.bar(sa, sc, 0.28, body.eave + para_h - 0.07, body.eave + para_h, &coping);
                        }
                        if !body.piers && floor > z0 + 0.15 && floor < body.eave - 0.8 {
                            emit_ledge(b, occ.as_ref(), a, c, out, 0.09, floor - 0.06, floor + 0.04, &coping);
                        }
                    }
                }
            }
            continue;
        };
        let slopes: Vec<bool> = poly[1..].iter().map(|r| !body.wells.contains(&index(r))).collect();
        let planes = Planes::of(body.roof_dir, form, &poly, &slopes, d.roofs.plane_tolerance);
        let grown = if body.overhang > 0.0 { grow(open_ring(poly[0]), body.overhang) } else { poly[0].clone() };
        let mut roof_poly: Vec<&Vec<Pt>> = vec![&grown];
        roof_poly.extend(poly[1..].iter().copied());
        let (pts, tris) = triangulate(&roof_poly);
        let mut pieces = vec![];
        for tri in tris.chunks(3) {
            planes.pieces([pts[tri[0] as usize], pts[tri[1] as usize], pts[tri[2] as usize]], &mut pieces);
        }
        let bent = |ring: &[Pt]| {
            let mut out: Vec<Pt> = vec![];
            for i in 0..ring.len() {
                let (a, c) = (ring[i], ring[(i + 1) % ring.len()]);
                out.push(a);
                planes.edge(a, c, &mut out);
            }
            out
        };
        let walls: Vec<(usize, Vec<Pt>)> = poly.iter().map(|ring| (index(ring), bent(open_ring(ring)))).collect();
        let rings: Vec<Vec<Pt>> = poly.iter().map(|r| r.to_vec()).collect();
        let within = pieces.iter().flatten().filter(|p| inside(&rings, **p));
        let top = walls.iter().flat_map(|w| &w.1).chain(within).map(|p| planes.share(*p)).fold(f64::NEG_INFINITY, f64::max);
        let top = if top > 0.0 { top } else { 1.0 };
        let z = |p: Pt| body.eave + rise * planes.share(p) / top;
        let at = |p: Pt, dz: f64| -> P3 { [p[0], p[1], z(p) + dz] };
        for [a, c, e] in &pieces {
            b.tri(at(*a, 0.0), at(*c, 0.0), at(*e, 0.0), &roof);
        }
        if !glasshouse && form.kind == "ridge" {
            let ridge_paint = Paint::new("trim", render_kit::scale(roof_c, 0.84));
            let ridge_z = body.eave + rise;
            for [a, c, e] in &pieces {
                for (u, v) in [(*a, *c), (*c, *e), (*e, *a)] {
                    if (planes.share(u) - top).abs() < 1e-3 && (planes.share(v) - top).abs() < 1e-3 {
                        let dx = v[0] - u[0];
                        let dy = v[1] - u[1];
                        if dx * dx + dy * dy > 0.04 && (u[0] < v[0] || (u[0] == v[0] && u[1] < v[1])) {
                            b.bar(u, v, 0.14, ridge_z - 0.03, ridge_z + 0.055, &ridge_paint);
                        }
                    }
                }
            }
        }
        if body.overhang > 0.0 {
            let t = d.roofs.thickness * 0.78;
            let fascia = Paint::new("trim", render_kit::scale(d.openings.sill.colour, 0.86));
            let soffit = Paint::new("trim", render_kit::scale(d.openings.sill.colour, 0.56));
            for [a, c, e] in &pieces {
                b.tri(at(*a, -t), at(*e, -t), at(*c, -t), &soffit);
            }
            let edge = bent(open_ring(&grown));
            for i in 0..edge.len() {
                let (p, q) = (edge[i], edge[(i + 1) % edge.len()]);
                b.quad(at(p, -t), at(q, -t), at(q, 0.0), at(p, 0.0), &fascia);
            }
        }
        for (k, pts) in &walls {
            let r = Ring { pts, out_sign: out_sign(body.rings, *k), foot: z0, floor, top: &z, wall: &wall, plinth: &plinth };
            if body.piers {
                structure::piers(b, &r, &d.walls.structure, &plinth, occ.as_ref());
            }
            let r = Ring { foot: if body.piers { floor } else { z0 }, ..r };
            ring_walls(b, &r, &holes(*k), occ.as_ref(), body.structure, d);
        }
        if body.structure == Kind::Walled && !glasshouse && !body.piers && floor > z0 + 0.18 && floor < body.eave - 0.8 {
            let ledge = Paint::new("trim", render_kit::scale(d.openings.sill.colour, 0.84));
            let outer = open_ring(poly[0]);
            let s_out = out_sign(body.rings, index(poly[0]));
            for i in 0..outer.len() {
                if visible_ops.iter().any(|o| o.ring == 0 && o.edge == i && o.sill < floor + 0.08) {
                    continue;
                }
                let (a, c) = (outer[i], outer[(i + 1) % outer.len()]);
                let elen = (c[0] - a[0]).hypot(c[1] - a[1]);
                if elen > 0.05 {
                    let ax = [(c[0] - a[0]) / elen, (c[1] - a[1]) / elen];
                    let out = [ax[1] * s_out, -ax[0] * s_out];
                    emit_ledge(b, occ.as_ref(), a, c, out, 0.08, floor - 0.05, floor + 0.03, &ledge);
                }
            }
        }
    }
    for o in visible_ops {
        let r = open_ring(&body.rings[o.ring.min(body.rings.len() - 1)]);
        if o.edge >= r.len() {
            continue;
        }
        let (a, c) = (r[o.edge], r[(o.edge + 1) % r.len()]);
        let l = ((c[0] - a[0]).powi(2) + (c[1] - a[1]).powi(2)).sqrt();
        if l <= 0.0 {
            continue;
        }
        let ax = [(c[0] - a[0]) / l, (c[1] - a[1]) / l];
        let p0 = [a[0] + ax[0] * (o.along - o.width * 0.5).max(0.0), a[1] + ax[1] * (o.along - o.width * 0.5).max(0.0)];
        let p1 = [a[0] + ax[0] * (o.along + o.width * 0.5).min(l), a[1] + ax[1] * (o.along + o.width * 0.5).min(l)];
        let wall_top = if let Some(f) = &faces {
            let tol = d.roofs.faces.seek;
            f.top(p0, tol).min(f.top(p1, tol))
        } else if let Some(form) = form {
            let slopes: Vec<bool> = body.rings[1..].iter().map(|_| true).collect();
            let poly: Vec<&Vec<Pt>> = body.rings.iter().collect();
            let planes = Planes::of(body.roof_dir, form, &poly, &slopes, d.roofs.plane_tolerance);
            let rise = (body.ridge - body.eave).max(0.0);
            if rise > 0.0 {
                let top = body.rings.iter().flat_map(|rg| open_ring(rg)).map(|pt| planes.share(*pt)).fold(f64::NEG_INFINITY, f64::max).max(1e-6);
                let z0 = body.eave + rise * planes.share(p0) / top;
                let z1 = body.eave + rise * planes.share(p1) / top;
                z0.min(z1)
            } else {
                body.eave
            }
        } else {
            body.eave
        };
        let max_top = wall_top - 0.15;
        if body.base + o.sill >= max_top {
            continue;
        }
        let mut clamped = (*o).clone();
        if body.base + clamped.sill + clamped.height > max_top {
            clamped.height = (max_top - body.base - clamped.sill).max(0.0);
            if clamped.height < 0.25 {
                continue;
            }
        }
        let s = out_sign(body.rings, o.ring);
        let place = Place { a, ax, out: [ax[1] * s, -ax[0] * s], base: body.base, wall: wall_c, glass: glass.clone() };
        openings::draw(b, &clamped, &place, d);
    }
}
