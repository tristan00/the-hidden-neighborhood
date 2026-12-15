use crate::openings::{self, Place};
use crate::roof::Planes;
use crate::structure::{self, Kind};
use crate::wall::{self, Hole, Ring};
use crate::{look, Defs};
use map::layers::Opening;
use render_kit::plane::{grow, inside, open_ring, polygons, signed_area, triangulate};
use render_kit::{Builder, Paint, Pt, P3};

pub struct Body<'a> {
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

fn ring_walls(b: &mut Builder, r: &Ring, holes: &[Hole], kind: Kind, d: &Defs) {
    match kind {
        Kind::Walled => wall::draw(b, r, holes),
        Kind::Open => structure::posts(b, r, &d.walls.structure),
        Kind::Glass => {
            wall::draw(b, r, holes);
            structure::bars(b, r, &d.walls.structure);
        }
        Kind::Decks(n) => structure::decks(b, r, &d.walls.structure, n, r.wall),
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
    let base_wall_c = look(body.wall_colour, &d.walls.colour, body.wall_material);
    let p = body.anchor;
    let h0 = ((p[0] * 12.9898 + p[1] * 78.233).sin() * 43758.5453).fract().abs();
    let h1 = ((p[0] * 39.3468 + p[1] * 11.1353).sin() * 24634.6345).fract().abs();
    let h2 = ((p[0] * 91.731 + p[1] * 53.417).sin() * 19283.7465).fract().abs();
    let unstated_wall = matches!(body.wall_material, "" | "unknown") && body.wall_colour.len() < 3;
    let (wall_c, wall_key_override) = if body.wall_colour.len() >= 3 {
        (base_wall_c, None)
    } else if unstated_wall {
        const PALETTE: &[([u8; 3], Option<&str>)] = &[
            ([214, 206, 190], Some("wall/plaster")),
            ([198, 188, 170], Some("wall/plaster")),
            ([210, 186, 150], Some("wall/plaster")),
            ([168, 108, 86], Some("wall/brick")),
            ([154, 96, 78], Some("wall/brick")),
            ([188, 166, 146], Some("wall/plaster")),
            ([182, 182, 176], Some("wall/plaster")),
            ([222, 218, 208], Some("wall/plaster")),
            ([176, 134, 106], Some("wall/brick")),
        ];
        let idx = (h2 * PALETTE.len() as f64) as usize % PALETTE.len();
        let (base, mat) = PALETTE[idx];
        let val = 0.94 + 0.12 * h0;
        let warm = 0.04 * (h1 - 0.5);
        let c = [
            (base[0] as f64 * (val + warm)).clamp(0.0, 255.0).round() as u8,
            (base[1] as f64 * val).clamp(0.0, 255.0).round() as u8,
            (base[2] as f64 * (val - warm)).clamp(0.0, 255.0).round() as u8,
        ];
        (c, mat)
    } else if body.wall_material == "metal" {
        const METAL_PALETTE: &[[u8; 3]] = &[
            [156, 162, 168],
            [118, 126, 134],
            [138, 144, 146],
            [92, 98, 106],
            [148, 152, 144],
            [126, 136, 146],
            [162, 156, 146],
            [106, 114, 112],
        ];
        let base = METAL_PALETTE[(h2 * METAL_PALETTE.len() as f64) as usize % METAL_PALETTE.len()];
        let val = 0.93 + 0.14 * h0;
        let warm = 0.04 * (h1 - 0.5);
        let c = [
            (base[0] as f64 * (val + warm)).clamp(0.0, 255.0).round() as u8,
            (base[1] as f64 * val).clamp(0.0, 255.0).round() as u8,
            (base[2] as f64 * (val - warm)).clamp(0.0, 255.0).round() as u8,
        ];
        (c, None)
    } else {
        let val = 0.90 + 0.18 * h0;
        let warm = 0.09 * (h1 - 0.35);
        let c = [
            (base_wall_c[0] as f64 * (val + warm)).clamp(0.0, 255.0).round() as u8,
            (base_wall_c[1] as f64 * val).clamp(0.0, 255.0).round() as u8,
            (base_wall_c[2] as f64 * (val - warm)).clamp(0.0, 255.0).round() as u8,
        ];
        (c, None)
    };
    let s = &d.walls.structure;
    let glasshouse = body.structure == Kind::Glass;
    let clear = Paint::new("glass/clear", d.openings.glass);
    let mut wall_key = wall_key_override.map(str::to_string).unwrap_or_else(|| key("wall", body.wall_material));
    if d.walls.finishes.iter().any(|f| *f == format!("{}/{}", body.wall_material, body.finish)) {
        wall_key = format!("{wall_key}/{}", body.finish);
    }
    let wall = if glasshouse { clear.clone() } else { Paint::new(&wall_key, wall_c).worn(body.wear, body.base + body.foot) };
    let glass = if body.inside { clear.clone() } else { Paint::new("glass", d.interior.wall) };
    let plinth_c = if unstated_wall {
        [
            (wall_c[0] as f64 * 0.72).clamp(0.0, 255.0).round() as u8,
            (wall_c[1] as f64 * 0.73).clamp(0.0, 255.0).round() as u8,
            (wall_c[2] as f64 * 0.75).clamp(0.0, 255.0).round() as u8,
        ]
    } else {
        look(&[], &d.walls.plinth, body.wall_material)
    };
    let plinth = if glasshouse { Paint::new("wall/brick", s.dwarf_colour) } else { Paint::new("plinth", plinth_c) };
    let rise = body.ridge - body.eave;
    let form = d.roofs.form(body.roof).filter(|f| f.kind != "flat" && rise > 0.0);
    let (roof_key, roof_c) = if body.roof_colour.len() >= 3 {
        (key("roof", body.roof_material), look(body.roof_colour, &d.roofs.colour, body.roof_material))
    } else if !matches!(body.roof_material, "" | "unknown") {
        let rbase = look(&[], &d.roofs.colour, body.roof_material);
        let rv = 0.86 + 0.24 * h0;
        let rwarm = 0.04 * (h1 - 0.5);
        let rc = [
            (rbase[0] as f64 * (rv + rwarm)).clamp(0.0, 255.0).round() as u8,
            (rbase[1] as f64 * rv).clamp(0.0, 255.0).round() as u8,
            (rbase[2] as f64 * (rv - rwarm)).clamp(0.0, 255.0).round() as u8,
        ];
        (key("roof", body.roof_material), rc)
    } else if form.is_some() {
        const PITCHED_ROOFS: &[(&str, [u8; 3])] = &[
            ("roof/tile", [148, 76, 54]),
            ("roof/tile", [132, 68, 48]),
            ("roof/slate", [68, 72, 78]),
            ("roof/slate", [80, 82, 86]),
            ("roof/tile", [112, 72, 58]),
            ("roof/slate", [58, 62, 68]),
        ];
        let ridx = ((h1 * 3.7 + h2 * 5.3).fract() * PITCHED_ROOFS.len() as f64) as usize % PITCHED_ROOFS.len();
        let (rmat, rbase) = PITCHED_ROOFS[ridx];
        let rv = 0.92 + 0.16 * h0;
        let rc = [
            (rbase[0] as f64 * rv).clamp(0.0, 255.0).round() as u8,
            (rbase[1] as f64 * rv).clamp(0.0, 255.0).round() as u8,
            (rbase[2] as f64 * rv).clamp(0.0, 255.0).round() as u8,
        ];
        (rmat.to_string(), rc)
    } else {
        (key("roof", body.roof_material), look(body.roof_colour, &d.roofs.colour, body.roof_material))
    };
    let roof = if glasshouse { clear.clone() } else { Paint::new(&roof_key, roof_c).along(body.roof_dir) };
    let index = |r: &Vec<Pt>| body.rings.iter().position(|x| std::ptr::eq(x, r)).unwrap_or(0);
    let (z0, floor) = (body.base + body.foot, body.base + if glasshouse { body.floor.max(s.dwarf) } else { body.floor });
    let holes = |k: usize| -> Vec<Hole> {
        let s = starts(open_ring(&body.rings[k]));
        ops.iter()
            .filter(|o| o.ring == k && o.edge + 1 < s.len())
            .map(|o| {
                let c = s[o.edge] + o.along;
                Hole { s0: c - o.width / 2.0, s1: c + o.width / 2.0, z0: body.base + o.sill, z1: body.base + o.sill + o.height, reveal: o.reveal }
            })
            .collect()
    };
    let faces = if glasshouse { None } else { crate::faces::Faces::of(body.faces, body.base) };
    if let Some(f) = &faces {
        let tol = d.roofs.faces.seek;
        f.draw(b, d.roofs.faces.step, tol, &roof);
        for (k, ring) in body.rings.iter().enumerate() {
            let top = |p: Pt| f.top(p, tol);
            let r = Ring { pts: open_ring(ring), out_sign: out_sign(body.rings, k), foot: z0, floor, top: &top, wall: &wall, plinth: &plinth };
            if body.piers {
                structure::piers(b, &r, &d.walls.structure, &plinth);
            }
            ring_walls(b, &Ring { foot: if body.piers { floor } else { z0 }, ..r }, &holes(k), body.structure, d);
            f.gables(b, open_ring(ring), tol, &wall);
        }
    }
    for poly in polygons(body.rings).into_iter().filter(|_| faces.is_none()) {
        let Some(form) = form else {
            for ring in &poly {
                let k = index(ring);
                let r = Ring { pts: open_ring(ring), out_sign: out_sign(body.rings, k), foot: z0, floor, top: &|_| body.eave, wall: &wall, plinth: &plinth };
                if body.piers {
                    structure::piers(b, &r, &d.walls.structure, &plinth);
                    ring_walls(b, &Ring { foot: floor, ..r }, &holes(k), body.structure, d);
                    continue;
                }
                ring_walls(b, &r, &holes(k), body.structure, d);
            }
            if let Kind::Decks(n) = body.structure {
                let deck = Paint::new("floor/concrete", s.deck_colour);
                for k in 1..n {
                    let z = floor + (body.eave - floor) * k as f64 / n as f64;
                    b.cap(&poly, &|_| z, &deck);
                }
            }
            b.cap(&poly, &|_| body.eave, &roof);
            if body.structure == Kind::Walled && !glasshouse {
                let tall = (body.eave - floor) > 4.2;
                let para_h = if tall { 0.34 } else { 0.18 };
                let coping = Paint::new("trim", render_kit::scale(d.openings.sill.colour, 0.92));
                let outer = open_ring(poly[0]);
                for i in 0..outer.len() {
                    let (a, c) = (outer[i], outer[(i + 1) % outer.len()]);
                    if (c[0] - a[0]).hypot(c[1] - a[1]) > 0.05 {
                        b.bar(a, c, 0.20, body.eave - 0.04, body.eave + para_h - 0.07, &wall);
                        b.bar(a, c, 0.28, body.eave + para_h - 0.07, body.eave + para_h, &coping);
                        if !body.piers && floor > z0 + 0.15 && floor < body.eave - 0.8 {
                            b.bar(a, c, 0.09, floor - 0.06, floor + 0.04, &coping);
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
            let t = d.roofs.thickness;
            let fascia = Paint::new("trim", d.openings.sill.colour);
            let soffit = Paint::new("trim", render_kit::scale(d.openings.sill.colour, 0.72));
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
                structure::piers(b, &r, &d.walls.structure, &plinth);
            }
            let r = Ring { foot: if body.piers { floor } else { z0 }, ..r };
            ring_walls(b, &r, &holes(*k), body.structure, d);
        }
    }
    for o in ops {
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
        let s = out_sign(body.rings, o.ring);
        let place = Place { a, ax, out: [ax[1] * s, -ax[0] * s], base: body.base, wall: wall_c, glass: glass.clone() };
        openings::draw(b, o, &place, d);
    }
}
