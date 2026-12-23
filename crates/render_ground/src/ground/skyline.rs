use super::BackdropGround;
use map::schema::{Building, Map};
use render_kit::plane::{clip, dir, open_ring, polygons, signed_area, triangulate};
use render_kit::{Builder, Paint, Pt, Rgb};

struct Sample<'a> {
    building: &'a Building,
    center: Pt,
    span: f64,
}

fn center(ring: &[Pt]) -> Pt {
    let n = ring.len().max(1) as f64;
    ring.iter().fold([0.0; 2], |c, p| [c[0] + p[0] / n, c[1] + p[1] / n])
}

fn finish(rgb: &[u8], fallback: Rgb) -> Rgb {
    rgb.try_into().unwrap_or(fallback)
}

fn panel(b: &mut Builder, a: Pt, axis: Pt, x: [f64; 2], z: [f64; 2], offset: f64, paint: &Paint) {
    let p = |t: f64, h| [a[0] + t * axis[0] + offset * axis[1], a[1] + t * axis[1] - offset * axis[0], h];
    b.quad(p(x[0], z[0]), p(x[1], z[0]), p(x[1], z[1]), p(x[0], z[1]), paint);
}

struct Facade {
    wall: Paint,
    roof: Paint,
    foot: f64,
    eave: f64,
    levels: usize,
    industrial: bool,
    distance: f64,
}

impl Facade {
    fn openings(&self, b: &mut Builder, a: Pt, axis: Pt, len: f64) {
        let h = self.eave - self.foot;
        if self.distance > 220.0 || h < 2.4 || len < 2.25 { return; }
        let near = self.distance < 75.0;
        let stride = if self.industrial { 6.0 } else { 3.35 };
        let count = ((len / stride).round() as usize).clamp(1, 32);
        let pitch = len / count as f64;
        let floor = h / self.levels as f64;
        let seed = ((a[0] * 2.71 + a[1] * 5.93).sin() * 37273.11).fract().abs();
        let frame = Paint::new("frame", if self.industrial || seed < 0.23 { [93, 100, 102] } else { [203, 197, 182] });
        let sill = Paint::new("trim", [127, 121, 109]);
        let glass = Paint::new("glass", [119, 139, 148]);
        let band = Paint::new("trim", [70, 65, 61]);
        let center = |x: f64, offset: f64| [a[0] + axis[0]*x + axis[1]*offset, a[1] + axis[1]*x - axis[0]*offset];
        if near {
            if len > 4.0 {
                let pipes = (len / 14.0).ceil().min(8.0) as usize;
                for i in 0..pipes {
                    let along = (i * count / pipes) as f64 * pitch + 0.21;
                    b.cylinder(center(along, 0.085), 0.053, self.foot + 0.07, self.eave - 0.06, 6, &band);
                }
                b.boxy(center(len * 0.5, 0.065), axis, len, 0.19, self.eave - 0.14, self.eave, &band);
            }
            panel(b, a, axis, [0.0, len], [self.foot - 0.16, self.foot + 0.32], 0.012, &sill);
            panel(b, a, axis, [0.0, len], [self.eave - 0.14, self.eave], 0.018, &band);
        }
        for i in 0..count {
            let x = (i as f64 + 0.5) * pitch;
            let half = if self.industrial { (pitch * 0.39).min(2.4) } else { (pitch * 0.22).min(0.84) };
            for j in 0..self.levels {
                let base = self.foot + j as f64 * floor;
                let door = near && j == 0 && count > 1 && i == count / 2 && len >= 5.0;
                let low = if door { base } else { base + floor * if self.industrial { 0.58 } else { 0.30 } };
                let high = base + (floor * 0.8).min(if self.industrial { 5.5 } else { 2.58 });
                if high <= low + 0.25 { continue; }
                let w = if door && !self.industrial { 0.52 } else { half };
                if near {
                    panel(b, a, axis, [x-w-0.078, x+w+0.078], [low-0.065, high+0.08], 0.023, &frame);
                }
                panel(b, a, axis, [x-w, x+w], [low, high], 0.046, if door { &band } else { &glass });
                if !near { continue; }
                if !door {
                    let variation = (seed * 36.8 + i as f64 * 0.75487 + j as f64 * 0.56984).fract();
                    if !self.industrial && variation < 0.32 {
                        let shade = if variation < 0.13 { [125, 114, 98] } else { [169, 162, 147] };
                        panel(b, a, axis, [x-w, x+w], [high - (high-low)*(0.19+variation*1.6), high], 0.054, &Paint::new("trim", shade));
                    }
                    if seed > 0.41 && !self.industrial {
                        let cross = high - (high-low)*0.30;
                        panel(b, a, axis, [x-w, x+w], [cross-0.028, cross+0.028], 0.067, &frame);
                    }
                    panel(b, a, axis, [x-w-0.13, x+w+0.13], [low-0.118, low-0.038], 0.086, &sill);
                    panel(b, a, axis, [x-0.03, x+0.03], [low, high], 0.066, &frame);
                } else if self.industrial {
                    panel(b, a, axis, [x-w, x+w], [high-0.58, high-0.25], 0.071, &glass);
                } else {
                    b.boxy(center(x,0.38), axis, 1.53, 0.80, high + 0.08, high + 0.19, &sill);
                    b.boxy(center(x,0.22), axis, 1.38, 0.48, low - 0.16, low + 0.07, &sill);
                    b.boxy(center(x+0.39,0.098), axis, 0.037, 0.07, low + 0.87, low + 1.19, &frame);
                    panel(b, a, axis, [x-0.36, x+0.36], [high-0.84, high-0.19], 0.071, &glass);
                }
            }
        }
    }
}

pub(super) fn draw(b: &mut Builder, map: &Map, ground: &BackdropGround, fallback: Rgb, half: f64) {
    let samples: Vec<_> = map.buildings.iter().filter_map(|building| {
        let ring = open_ring(building.rings.first()?);
        let span = signed_area(ring).abs().sqrt();
        if span < 3.0 || building.ridge < 2.3 { return None; }
        Some(Sample { building, center: center(ring), span })
    }).collect();
    let covered = ground.back.covered_buildings(&map.buildings, half);
    for (f, duplicate) in ground.back.buildings.iter().zip(covered) {
        if duplicate { continue; }
        if !f.height.is_finite() || f.height <= 0.0 { continue; }
        for poly in polygons(&f.rings) {
            let ring = open_ring(poly[0]);
            let c = center(ring);
            let span = signed_area(ring).abs().sqrt();
            if span < 0.3 { continue; }
            let distance = (c[0].abs().max(c[1].abs()) - half).max(0.0);
            let cost = |s: &Sample| {
                let dist = (c[0] - s.center[0]).hypot(c[1] - s.center[1]);
                let size = (s.span / span).ln().abs();
                let height = (s.building.ridge - f.height).abs();
                dist + size * 85.0 + height * 11.0
            };
            let exemplar = samples.iter().min_by(|a,b| cost(a).total_cmp(&cost(b))).map(|s| s.building);
            let material = exemplar.map_or("", |s| s.wall_material.as_str());
            let wall_key = match material {
                "brick" | "stone" | "plaster" | "metal" | "wood" | "siding" => material,
                _ => "concrete",
            };
            let roof_key = match exemplar.map_or("", |s| s.roof_material.as_str()) {
                key @ ("tile" | "slate" | "asphalt" | "metal" | "concrete" | "gravel") => key,
                _ => "asphalt",
            };
            let industrial = exemplar.is_some_and(|s| s.class == "industrial" || s.class == "warehouse");
            let rgb = exemplar.map_or(fallback, |s| finish(&s.wall_colour, fallback));
            let roof_rgb = exemplar.map_or([90, 85, 81], |s| finish(&s.roof_colour, [90, 85, 81]));
            let Some((axis, _)) = ring.iter().enumerate().filter_map(|(i,&p)| dir(p, ring[(i+1)%ring.len()])).max_by(|a,b| a.1.total_cmp(&b.1)) else { continue };
            let cross = |p: Pt| (p[1] - c[1]) * axis[0] - (p[0] - c[0]) * axis[1];
            let (lo, hi) = ring.iter().map(|&p| cross(p)).fold((f64::INFINITY, f64::NEG_INFINITY), |(l,h),v| (l.min(v), h.max(v)));
            let width = hi - lo;
            let pitched = width > 2.4 && width < 26.0 && span > 3.2 && f.height > 3.5
                && exemplar.is_some_and(|s| matches!(s.roof.as_str(), "gabled" | "hipped" | "half-hipped"));
            let rise = if pitched { (width * 0.235).min(3.6).min(f.height * 0.25) } else { 0.0 };
            let lowest = ring.iter().map(|&p| ground.at(p)).fold(f64::INFINITY, f64::min);
            let mut foot = ground.at(c).max(lowest).min(lowest + f.height * 0.45);
            if let Some(level) = ground.water_level(c) {
                if f.inferred && distance > ground.inner - half { continue; }
                foot = foot.max(level + 0.52);
                let mut apron = render_kit::plane::grow(ring, 1.28);
                if signed_area(&apron) < 0.0 { apron.reverse(); }
                b.prism(&[&apron], lowest.min(level) - 0.48, foot, &Paint::new("wall/concrete", [122, 120, 110]));
            }
            let top = foot + f.height;
            let eave = top - rise;
            let levels = ((eave - foot) / if industrial { 5.6 } else { 2.91 }).round().clamp(1.0, 28.0) as usize;
            let facade = Facade {
                wall: Paint::new(&format!("wall/{wall_key}"), rgb).worn(0.36, foot),
                roof: Paint::new(&format!("roof/{roof_key}"), roof_rgb).along(axis),
                foot, eave, levels, industrial, distance,
            };
            let side = |p: Pt| cross(p) - (lo + hi) * 0.5;
            let lifted = |p: Pt| [p[0], p[1], top - rise * (side(p).abs() * 2.0 / width.max(0.01)).min(1.0)];
            for (inner, boundary) in poly.iter().enumerate() {
                let r = open_ring(boundary);
                let reverse = (signed_area(r) < 0.0) != (inner > 0);
                for i in 0..r.len() {
                    let (mut a, mut z) = (r[i], r[(i+1)%r.len()]);
                    if reverse { std::mem::swap(&mut a, &mut z); }
                    let Some((direction, length)) = dir(a,z) else { continue };
                    let base = |p: Pt| [p[0], p[1], lowest - 0.28];
                    if pitched && side(a) * side(z) < 0.0 {
                        let offset = length * side(a) / (side(a) - side(z));
                        let mid = [a[0] + direction[0]*offset, a[1] + direction[1]*offset];
                        b.quad(base(a), base(mid), lifted(mid), lifted(a), &facade.wall);
                        b.quad(base(mid), base(z), lifted(z), lifted(mid), &facade.wall);
                    } else {
                        b.quad(base(a), base(z), lifted(z), lifted(a), &facade.wall);
                    }
                    if inner == 0 && span >= 3.0 {
                        facade.openings(b, a, direction, length);
                    }
                }
            }
            if pitched {
                let (pts, indices) = triangulate(&poly);
                for tri in indices.chunks_exact(3) {
                    let points = [pts[tri[0] as usize], pts[tri[1] as usize], pts[tri[2] as usize]];
                    for sign in [-1.0, 1.0] {
                        let part = clip(&points, &|p| sign * side(p));
                        for i in 2..part.len() {
                            b.tri(lifted(part[0]), lifted(part[i-1]), lifted(part[i]), &facade.roof);
                        }
                    }
                }
            } else {
                b.cap(&poly, &|_| top, &facade.roof);
            }
        }
    }
}
