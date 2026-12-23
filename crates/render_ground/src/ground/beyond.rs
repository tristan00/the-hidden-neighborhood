use super::palette::Palette;
use map::land::{Backdrop, Horizon};
use map::schema::{Map, Terrain};
use render_kit::plane::{inside as ring_inside, seg_dist};
use render_kit::{Builder, Grid, Paint, Rgb};
use serde::Deserialize;

#[derive(Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    pub earth_radius: f64,
    pub refraction: f64,
    pub crown_share: f64,
    pub road_lift: f64,
}

fn curve(d: &Def, dist: f64) -> f64 {
    dist * dist * (1.0 - d.refraction) / (2.0 * d.earth_radius)
}

fn grid(t: &Terrain) -> Grid {
    Grid { cell: t.cell, x0: t.x0, y0: t.y0, nx: t.nx, ny: t.ny, z: std::sync::Arc::from(t.z.as_slice()) }
}

fn smoothstep(edge0: f64, edge1: f64, x: f64) -> f64 {
    let t = ((x - edge0) / (edge1 - edge0).max(1e-6)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn mix_rgb(a: Rgb, b: Rgb, t: f64) -> Rgb {
    let k = t.clamp(0.0, 1.0);
    [
        (a[0] as f64 * (1.0 - k) + b[0] as f64 * k).round().clamp(0.0, 255.0) as u8,
        (a[1] as f64 * (1.0 - k) + b[1] as f64 * k).round().clamp(0.0, 255.0) as u8,
        (a[2] as f64 * (1.0 - k) + b[2] as f64 * k).round().clamp(0.0, 255.0) as u8,
    ]
}

struct Woodland {
    cell: f64,
    x0: f64,
    y0: f64,
    nx: usize,
    ny: usize,
    density: Vec<f64>,
    tree_rgb: Rgb,
    crown_share: f64,
}

impl Woodland {
    fn from_backdrop(back: &Backdrop, tree_rgb: Rgb, crown_share: f64) -> Self {
        if back.trees.is_empty() {
            return Self { cell: 24.0, x0: 0.0, y0: 0.0, nx: 0, ny: 0, density: vec![], tree_rgb, crown_share };
        }
        let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
        for t in &back.trees {
            lo[0] = lo[0].min(t.p[0]);
            lo[1] = lo[1].min(t.p[1]);
            hi[0] = hi[0].max(t.p[0]);
            hi[1] = hi[1].max(t.p[1]);
        }
        let pad = 48.0;
        let x0 = lo[0] - pad;
        let y0 = lo[1] - pad;
        let span = (hi[0] - x0 + pad).max(hi[1] - y0 + pad).max(48.0);
        let cell = (span / 160.0).max(20.0);
        let nx = ((hi[0] + pad - x0) / cell).ceil().max(1.0) as usize;
        let ny = ((hi[1] + pad - y0) / cell).ceil().max(1.0) as usize;
        let mut raw = vec![0.0; nx * ny];
        let cell_area = cell * cell;
        for t in &back.trees {
            if t.height <= 0.0 {
                continue;
            }
            let r = (if t.crown > 0.5 { t.crown } else { t.height * 0.6 }).max(2.0) * 0.5;
            let i = (((t.p[0] - x0) / cell).floor() as isize).clamp(0, nx as isize - 1) as usize;
            let j = (((t.p[1] - y0) / cell).floor() as isize).clamp(0, ny as isize - 1) as usize;
            raw[j * nx + i] += std::f64::consts::PI * r * r / cell_area;
        }
        let norm = (crown_share * 0.5).max(0.10);
        let mut density = vec![0.0; nx * ny];
        for j in 0..ny {
            for i in 0..nx {
                let mut sum = 0.0;
                let mut wsum = 0.0;
                for dj in -1..=1isize {
                    for di in -1..=1isize {
                        let ni = i as isize + di;
                        let nj = j as isize + dj;
                        if ni >= 0 && ni < nx as isize && nj >= 0 && nj < ny as isize {
                            let w = if di == 0 && dj == 0 { 4.0 } else if di == 0 || dj == 0 { 2.0 } else { 1.0 };
                            sum += raw[nj as usize * nx + ni as usize] * w;
                            wsum += w;
                        }
                    }
                }
                density[j * nx + i] = ((sum / wsum.max(1.0)) / norm).clamp(0.0, 1.0);
            }
        }
        Self { cell, x0, y0, nx, ny, density, tree_rgb, crown_share }
    }

    fn at(&self, p: [f64; 2]) -> f64 {
        if self.nx < 2 || self.ny < 2 {
            return 0.0;
        }
        let fx = (p[0] - self.x0) / self.cell - 0.5;
        let fy = (p[1] - self.y0) / self.cell - 0.5;
        if fx < -1.0 || fy < -1.0 || fx > self.nx as f64 || fy > self.ny as f64 {
            return 0.0;
        }
        let fx = fx.clamp(0.0, (self.nx - 2) as f64);
        let fy = fy.clamp(0.0, (self.ny - 2) as f64);
        let (i, j) = (fx as usize, fy as usize);
        let (u, v) = (fx - i as f64, fy - j as f64);
        let row0 = j * self.nx + i;
        let row1 = row0 + self.nx;
        let a = self.density[row0] * (1.0 - u) + self.density[row0 + 1] * u;
        let b = self.density[row1] * (1.0 - u) + self.density[row1 + 1] * u;
        (a * (1.0 - v) + b * v).clamp(0.0, 1.0)
    }
}

fn landscape_colour(base: Rgb, mid: [f64; 2], wood: Option<&Woodland>, horizon_dist: f64) -> Rgb {
    let n0 = (mid[0] * 0.0021 + 0.3).sin() * (mid[1] * 0.0019 + 0.7).cos();
    let n1 = (mid[0] * 0.00085 + mid[1] * 0.00115).sin() * 0.5 + 0.5;
    let n2 = ((mid[0] * 0.0037 - mid[1] * 0.0029).cos() * (mid[0] * 0.0014 + mid[1] * 0.0031).sin()) * 0.5 + 0.5;
    let patch = ((mid[0] * 0.011 + 1.1).sin() * (mid[1] * 0.0095 - 0.6).cos()) * 0.5 + 0.5;
    let shade = 0.78 + 0.24 * (0.5 + 0.5 * n0) * (0.80 + 0.25 * n2) * (0.86 + 0.24 * patch);
    let warm_field = (n1 - 0.44).clamp(0.0, 0.56) * 0.26;
    let deep_wood = (0.44 - n1).clamp(0.0, 0.44) * 0.30 + (0.35 - patch).clamp(0.0, 0.35) * 0.22;
    let mut r = base[0] as f64 * shade * (1.0 + warm_field * 0.85 - deep_wood * 0.55);
    let mut g = base[1] as f64 * shade * (1.0 + warm_field * 0.45 - deep_wood * 0.20);
    let mut b = base[2] as f64 * shade * (0.94 - warm_field * 0.35 - deep_wood * 0.35);
    if let Some(w) = wood {
        let dens = w.at(mid);
        if dens > 0.0 {
            let k = (dens * w.crown_share.clamp(0.2, 1.0) * 0.78).clamp(0.0, 0.65);
            let ts = 0.64 + 0.34 * shade;
            r = r * (1.0 - k) + w.tree_rgb[0] as f64 * ts * k;
            g = g * (1.0 - k) + w.tree_rgb[1] as f64 * ts * k;
            b = b * (1.0 - k) + w.tree_rgb[2] as f64 * ts * k;
        }
    }
    if horizon_dist > 0.0 {
        let mist = smoothstep(450.0, 2200.0, horizon_dist) * 0.22;
        r = r * (1.0 - mist) + 154.0 * mist;
        g = g * (1.0 - mist) + 164.0 * mist;
        b = b * (1.0 - mist) + 172.0 * mist;
    }
    [
        r.clamp(0.0, 255.0).round() as u8,
        g.clamp(0.0, 255.0).round() as u8,
        b.clamp(0.0, 255.0).round() as u8,
    ]
}

#[derive(Default)]
pub(super) struct BorderWater {
    polys: Vec<(Vec<Vec<[f64; 2]>>, f64)>,
    half: f64,
}

impl BorderWater {
    pub(super) fn from_map(map: &Map, at: &dyn Fn([f64; 2]) -> f64, half: f64) -> Self {
        let mut polys = vec![];
        let levels = map.water.iter().map(|w| (&w.rings, super::surface::measured_level(w)));
        let extra = map.surfaces.iter().filter(|s| {
            s.kind == "water" && !map.water.iter().any(|w| w.rings.first() == s.rings.first())
        }).map(|s| (&s.rings, None));
        for (rings, level) in levels.chain(extra) {
            let Some(outer) = rings.first() else { continue };
            if outer.is_empty() {
                continue;
            }
            let touches = outer.iter().any(|p| p[0].abs() >= half - 14.0 || p[1].abs() >= half - 14.0);
            if !touches {
                continue;
            }
            let mut zs: Vec<f64> = outer
                .iter()
                .filter(|p| p[0].abs() >= half - 28.0 || p[1].abs() >= half - 28.0)
                .map(|p| at(*p))
                .filter(|z| z.is_finite())
                .collect();
            if zs.is_empty() {
                zs = outer.iter().map(|p| at(*p)).filter(|z| z.is_finite()).collect();
            }
            if zs.is_empty() {
                continue;
            }
            zs.sort_by(|a, b| a.total_cmp(b));
            let median = zs[zs.len() / 2];
            let wz = level.unwrap_or(median);
            polys.push((rings.clone(), wz));
        }
        Self { polys, half }
    }

    fn water_at(&self, p: [f64; 2], z: f64) -> Option<f64> {
        if self.polys.is_empty() {
            return None;
        }
        let m = p[0].abs().max(p[1].abs());
        if m <= 1e-6 {
            return None;
        }
        let s = (self.half - 2.0) / m;
        let rim = [p[0] * s, p[1] * s];
        for (rings, wz) in &self.polys {
            if z > *wz + 1.8 {
                continue;
            }
            if ring_inside(rings, rim) {
                return Some(*wz);
            }
            if let Some(outer) = rings.first() {
                if outer.windows(2).any(|w| seg_dist(rim, w[0], w[1]) <= 12.0) {
                    return Some(*wz);
                }
            }
        }
        None
    }
}

#[derive(Clone, Copy)]
struct ShoreVertex {
    p: [f64; 3],
    n: [f64; 3],
    depth: f64,
}

fn shore_triangle(b: &mut Builder, tri: [ShoreVertex; 3], land: &Paint, water: &Paint) {
    let wet = tri.map(|v| v.depth >= 0.0);
    let draw = |b: &mut Builder, [a, c, e]: [ShoreVertex; 3], material| {
        b.tri_n(a.p, c.p, e.p, Some([a.n, c.n, e.n]), material);
    };
    if wet[0] == wet[1] && wet[1] == wet[2] {
        draw(b, tri, if wet[0] { water } else { land });
        return;
    }
    let i = (0..3).find(|&k| wet[k] != wet[(k + 1) % 3] && wet[k] != wet[(k + 2) % 3]).unwrap();
    let (a, c, e) = (tri[i], tri[(i + 1) % 3], tri[(i + 2) % 3]);
    let crossing = |v: ShoreVertex| {
        let t = a.depth / (a.depth - v.depth);
        let level = if wet[i] { a.p[2] } else { v.p[2] };
        let p = [a.p[0] + t * (v.p[0] - a.p[0]), a.p[1] + t * (v.p[1] - a.p[1]), level];
        ShoreVertex { p, n: [0.,0.,1.], depth: 0.0 }
    };
    let (x, y) = (crossing(c), crossing(e));
    let (single, pair) = if wet[i] { (water, land) } else { (land, water) };
    draw(b, [a, x, y], single);
    draw(b, [x, c, e], pair);
    draw(b, [x, e, y], pair);
}

fn ground(b: &mut Builder, t: &Terrain, g: &Grid, half: f64, drop: f64, paint: &Paint, water: &Paint, bw: &BorderWater, wood: Option<&Woodland>) {
    let main = b.ground().cloned();
    let on_edge = |p: [f64; 2]| (p[0].abs().max(p[1].abs()) - half).abs() < 1e-5;
    let vertex = |p: [f64; 2]| {
        let edge = main.as_ref().filter(|_| on_edge(p));
        let grid = edge.unwrap_or(g);
        let z = grid.at(p);
        let offset = if edge.is_some() { 0.0 } else { drop };
        let level = bw.water_at(p, z);
        let depth = level.map_or(-1.0, |w| w + 0.35 - z);
        let (height, n) = match level {
            Some(w) if depth >= 0.0 => (w, [0., 0., 1.]),
            _ => (z, grid.normal(p)),
        };
        ShoreVertex { p: [p[0],p[1],height - offset], n, depth }
    };
    for j in 0..t.ny.saturating_sub(1) {
        for i in 0..t.nx.saturating_sub(1) {
            let (x0, y0) = (t.x0 + i as f64 * t.cell, t.y0 + j as f64 * t.cell);
            let (x1, y1) = (x0 + t.cell, y0 + t.cell);
            if x0 >= -half && x1 <= half && y0 >= -half && y1 <= half {
                continue;
            }
            let mid = [(x0 + x1) * 0.5, (y0 + y1) * 0.5];
            let corners = [[x0,y0], [x1,y0], [x1,y1], [x0,y1]];
            let mut qp = paint.clone();
            qp.colour = landscape_colour(paint.colour, mid, wood, 0.0);
            if let Some(grid) = main.as_ref().filter(|grid| grid.cell > 0.0 && grid.cell < t.cell) {
                if let Some(k) = (0..4).find(|&k| on_edge(corners[k]) && on_edge(corners[(k+1)%4])) {
                    let (a, z) = (corners[k], corners[(k + 1) % 4]);
                    let count = (t.cell / grid.cell).ceil() as usize;
                    let center = vertex(mid);
                    for side in 0..4 {
                        let p = corners[side];
                        let q = corners[(side + 1) % 4];
                        let mut previous = vertex(p);
                        let n = if side == k { count } else { 1 };
                        for step in 1..=n {
                            let t = step as f64 / n as f64;
                            let next = if n > 1 { vertex([a[0] + (z[0]-a[0])*t, a[1] + (z[1]-a[1])*t]) } else { vertex(q) };
                            shore_triangle(b, [center, previous, next], &qp, water);
                            previous = next;
                        }
                    }
                    continue;
                }
            }
            let [a,c,e,f] = corners.map(vertex);
            shore_triangle(b, [a,c,e], &qp, water);
            shore_triangle(b, [a,e,f], &qp, water);
        }
    }
}

fn ring_vertex(h: &Horizon, d: &Def, row: usize, bin: usize, inner: f64, edge: &dyn Fn([f64; 2]) -> f64, drop: f64) -> [f64; 3] {
    if row == 0 {
        let [x, y, _] = h.node(0, bin);
        let s = inner / x.abs().max(y.abs()).max(f64::EPSILON);
        let p = [x * s, y * s];
        return [p[0], p[1], edge(p) - drop];
    }
    let [x, y, z] = h.node(row - 1, bin);
    [x, y, z - curve(d, h.rings[row - 1]) - drop]
}

pub struct BackdropGround<'a> {
    pub(super) back: &'a Backdrop,
    pub(super) inner: f64,
    pub(super) base: f64,
    pub(super) drop: f64,
    pub(super) def: Def,
    pub(super) water: BorderWater,
}

impl BackdropGround<'_> {
    pub fn water_level(&self, p: [f64; 2]) -> Option<f64> {
        let height = self.at(p);
        self.water.water_at(p, height + self.drop).filter(|level| height <= *level + 0.35)
    }

    pub fn at(&self, p: [f64; 2]) -> f64 {
        let edge = |q| self.back.terrain.as_ref().map_or(self.base, |g| g.at(q)) - self.drop;
        let Some(h) = self.back.horizon.as_ref().filter(|h| h.bins >= 3 && !h.rings.is_empty()) else { return edge(p) };
        if p[0].abs().max(p[1].abs()) <= self.inner {
            return edge(p);
        }
        let bin = (p[1].atan2(p[0]).rem_euclid(std::f64::consts::TAU) * h.bins as f64 / std::f64::consts::TAU).floor() as usize;
        let node = |row, k| ring_vertex(h, &self.def, row, k, self.inner, &edge, self.drop * 2.0);
        let mut a = node(0, bin);
        let mut b = node(0, bin + 1);
        for row in 1..=h.rings.len() {
            let c = node(row, bin);
            let d = node(row, bin + 1);
            for [u, v] in [[c, d], [d, b]] {
                let det = (u[0] - a[0]) * (v[1] - a[1]) - (u[1] - a[1]) * (v[0] - a[0]);
                if det <= 1e-10 { continue; }
                let i = ((p[0] - a[0]) * (v[1] - a[1]) - (p[1] - a[1]) * (v[0] - a[0])) / det;
                let j = ((p[1] - a[1]) * (u[0] - a[0]) - (p[0] - a[0]) * (u[1] - a[1])) / det;
                if i >= -1e-8 && j >= -1e-8 && i + j <= 1.00000001 {
                    return a[2] + (u[2] - a[2]) * i + (v[2] - a[2]) * j;
                }
            }
            a = c;
            b = d;
        }
        edge(p)
    }
}

fn rings(b: &mut Builder, h: &Horizon, d: &Def, inner: f64, edge: &dyn Fn([f64; 2]) -> f64, drop: f64, paint: &Paint, water: Option<(&Paint, &BorderWater)>, wood: Option<&Woodland>) {
    let bins = h.bins;
    let nr = h.rings.len();
    if bins == 0 || nr == 0 {
        return;
    }
    let rows = nr + 1;
    let mut pts = vec![[0.0f64; 3]; rows * bins];
    for (i, point) in pts.iter_mut().enumerate() {
        *point = ring_vertex(h, d, i / bins, i % bins, inner, edge, drop);
    }
    let idx = |row: usize, k: usize| row * bins + (k % bins);
    let inside = |p: [f64; 3]| p[0].abs() <= inner && p[1].abs() <= inner;
    let mut quads: Vec<[usize; 4]> = Vec::with_capacity(nr * bins);
    for k in 0..bins {
        quads.push([idx(0, k), idx(1, k), idx(1, k + 1), idx(0, k + 1)]);
    }
    for r in 0..nr.saturating_sub(1) {
        for k in 0..bins {
            let q = [idx(r + 1, k), idx(r + 2, k), idx(r + 2, k + 1), idx(r + 1, k + 1)];
            if q.iter().all(|&i| inside(pts[i])) {
                continue;
            }
            quads.push(q);
        }
    }
    let mut acc = vec![[0.0f64; 3]; pts.len()];
    let add_tri = |acc: &mut [[f64; 3]], ia: usize, ib: usize, ic: usize| {
        let (a, p, c) = (pts[ia], pts[ib], pts[ic]);
        let (u, v) = ([p[0] - a[0], p[1] - a[1], p[2] - a[2]], [c[0] - a[0], c[1] - a[1], c[2] - a[2]]);
        let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
        for i in [ia, ib, ic] {
            acc[i][0] += n[0];
            acc[i][1] += n[1];
            acc[i][2] += n[2];
        }
    };
    for &[ia, ib, ic, id] in &quads {
        add_tri(&mut acc, ia, ib, ic);
        add_tri(&mut acc, ia, ic, id);
    }
    let normals: Vec<[f64; 3]> = acc
        .into_iter()
        .map(|n| {
            let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
            if l > f64::EPSILON { [n[0] / l, n[1] / l, n[2] / l] } else { [0.0, 0.0, 1.0] }
        })
        .collect();
    for [ia, ib, ic, id] in quads {
        let mid = [
            (pts[ia][0] + pts[ib][0] + pts[ic][0] + pts[id][0]) * 0.25,
            (pts[ia][1] + pts[ib][1] + pts[ic][1] + pts[id][1]) * 0.25,
        ];
        let z_mid = (pts[ia][2] + pts[ib][2] + pts[ic][2] + pts[id][2]) * 0.25 + curve(d, mid[0].hypot(mid[1])) + drop;
        if let Some((wp, bw)) = water {
            if let Some(wz) = bw.water_at(mid, z_mid) {
                let clamp_p = |p: [f64; 3]| [p[0], p[1], p[2].min(wz - curve(d, p[0].hypot(p[1])) - drop)];
                b.quad_n(clamp_p(pts[ia]), clamp_p(pts[ib]), clamp_p(pts[ic]), clamp_p(pts[id]), [[0.0, 0.0, 1.0]; 4], wp);
                continue;
            }
        }
        let mut qp = paint.clone();
        qp.colour = landscape_colour(paint.colour, mid, wood, mid[0].hypot(mid[1]));
        b.quad_n(pts[ia], pts[ib], pts[ic], pts[id], [normals[ia], normals[ib], normals[ic], normals[id]], &qp);
    }
}

fn clip_outside_square(a: [f64; 2], b: [f64; 2], half: f64) -> Vec<([f64; 2], [f64; 2])> {
    let dx = b[0] - a[0];
    let dy = b[1] - a[1];
    let mut t0 = 0.0f64;
    let mut t1 = 1.0f64;
    for &(p, q) in &[(-dx, a[0] + half), (dx, half - a[0]), (-dy, a[1] + half), (dy, half - a[1])] {
        if p.abs() < 1e-12 {
            if q < 0.0 {
                return vec![(a, b)];
            }
        } else {
            let r = q / p;
            if p < 0.0 {
                t0 = t0.max(r);
            } else {
                t1 = t1.min(r);
            }
            if t0 >= t1 {
                return vec![(a, b)];
            }
        }
    }
    let lerp = |t: f64| [a[0] + dx * t, a[1] + dy * t];
    let mut out = Vec::new();
    if t0 > 1e-4 {
        out.push((a, lerp(t0)));
    }
    if 1.0 - t1 > 1e-4 {
        out.push((lerp(t1), b));
    }
    out
}

pub fn draw(b: &mut Builder, map: &Map, back: &Backdrop, pal: &Palette, d: &Def, outside: Rgb, half: f64, drop: f64) -> Option<f64> {
    let land = Paint::new("ground", outside);
    let water_paint = Paint::new("water", pal.surface.get("water").copied().unwrap_or(outside));
    let g = back.terrain.as_ref().map(grid);
    let base = b.ground().map_or(0.0, |g| g.lowest()) - drop;
    let at = |p: [f64; 2]| g.as_ref().map_or(base, |g| g.at(p));
    let bw = BorderWater::from_map(map, &|p| b.ground().map_or(base, |gr| gr.at(p)), half);
    let wood = Woodland::from_backdrop(back, pal.tree, d.crown_share);
    if let (Some(t), Some(gr)) = (&back.terrain, &g) {
        ground(b, t, gr, half, drop, &land, &water_paint, &bw, Some(&wood));
    }
    let inner = back.terrain.as_ref().map(|_| back.reach);
    let edge_reach = inner.unwrap_or(half);
    if let Some(h) = &back.horizon {
        rings(b, h, d, edge_reach, &|p| at(p) - drop, 2.0 * drop, &land, Some((&water_paint, &bw)), Some(&wood));
    }
    let surface = BackdropGround { back, inner: edge_reach, base, drop, def: *d, water: bw };
    super::skyline::draw(b, map, &surface, pal.building_default, half);
    let asphalt_rgb = pal.surface.get("asphalt").copied().unwrap_or(outside);
    let fade_start = half + (edge_reach - half).max(0.0) * 0.62;
    for r in &back.roads {
        let mut cum = Vec::with_capacity(r.line.len());
        cum.push(0.0);
        for s in r.line.windows(2) {
            cum.push(cum.last().copied().unwrap_or(0.0) + (s[1][0] - s[0][0]).hypot(s[1][1] - s[0][1]));
        }
        let total_len = *cum.last().unwrap_or(&0.0);
        let start_out = r.line.first().is_some_and(|p| p[0].abs().max(p[1].abs()) > half + 1.0);
        let end_out = r.line.last().is_some_and(|p| p[0].abs().max(p[1].abs()) > half + 1.0);
        let end_span = (total_len * 0.30).clamp(6.0, 30.0);
        let fade_at = |pt: [f64; 2], s_along: f64| -> f64 {
            let b_fade = if edge_reach > half + 10.0 {
                smoothstep(fade_start, edge_reach, pt[0].abs().max(pt[1].abs()))
            } else {
                0.0
            };
            let s_fade = if start_out { 1.0 - smoothstep(0.0, end_span, s_along) } else { 0.0 };
            let e_fade = if end_out { 1.0 - smoothstep(0.0, end_span, (total_len - s_along).max(0.0)) } else { 0.0 };
            b_fade.max(s_fade).max(e_fade).clamp(0.0, 1.0)
        };
        for (si, s) in r.line.windows(2).enumerate() {
            let seg_total = (cum[si + 1] - cum[si]).max(1e-9);
            for (p, q) in clip_outside_square(s[0], s[1], half) {
                let Some((axis, len)) = render_kit::plane::dir(p, q) else { continue };
                let tp = ((p[0] - s[0][0]) * (s[1][0] - s[0][0]) + (p[1] - s[0][1]) * (s[1][1] - s[0][1])) / (seg_total * seg_total);
                let tq = ((q[0] - s[0][0]) * (s[1][0] - s[0][0]) + (q[1] - s[0][1]) * (s[1][1] - s[0][1])) / (seg_total * seg_total);
                let sp = cum[si] + tp.clamp(0.0, 1.0) * seg_total;
                let sq = cum[si] + tq.clamp(0.0, 1.0) * seg_total;
                let steps = (len / 12.0).ceil().max(1.0) as usize;
                for step in 0..steps {
                    let u0 = step as f64 / steps as f64;
                    let u1 = (step + 1) as f64 / steps as f64;
                    let a_pt = [p[0] + (q[0] - p[0]) * u0, p[1] + (q[1] - p[1]) * u0];
                    let b_pt = [p[0] + (q[0] - p[0]) * u1, p[1] + (q[1] - p[1]) * u1];
                    let f0 = fade_at(a_pt, sp + (sq - sp) * u0);
                    let f1 = fade_at(b_pt, sp + (sq - sp) * u1);
                    let w0 = r.width * 0.5 * (1.0 - 0.80 * f0);
                    let w1 = r.width * 0.5 * (1.0 - 0.80 * f1);
                    let mid = [(a_pt[0] + b_pt[0]) * 0.5, (a_pt[1] + b_pt[1]) * 0.5];
                    let ground_col = landscape_colour(outside, mid, Some(&wood), 0.0);
                    let paint = Paint::new("asphalt", mix_rgb(asphalt_rgb, ground_col, (f0 + f1) * 0.5));
                    let edge = |v: [f64; 2], w: f64, z: f64| [v[0] + axis[1] * w, v[1] - axis[0] * w, z];
                    if let Some(grid) = &g {
                        let z = d.road_lift - drop;
                        let corners = [edge(a_pt, w0, z), edge(b_pt, w1, z), edge(b_pt, -w1, z), edge(a_pt, -w0, z)];
                        for [a, c, e] in [[0, 1, 2], [0, 2, 3]] {
                            grid.drape(corners[a], corners[c], corners[e], &mut |x, y, gz| b.tri(x, y, gz, &paint));
                        }
                    } else {
                        let z = base + d.road_lift;
                        b.quad(edge(a_pt, w0, z), edge(b_pt, w1, z), edge(b_pt, -w1, z), edge(a_pt, -w0, z), &paint);
                    }
                }
            }
        }
    }
    inner
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shoreline_interpolates_waterline_without_losing_land_area() {
        let v = |x, y, depth: f64| ShoreVertex { p: [x,y,(-depth).max(0.0)], n: [0.,0.,1.], depth };
        let mut b = Builder::new(None);
        shore_triangle(&mut b, [v(0.,0.,1.), v(4.,0.,-1.), v(0.,4.,-1.)], &Paint::new("ground",[140;3]), &Paint::new("water",[100;3]));
        let pieces = b.finish();
        let water = &pieces.iter().find(|p| p.material == "water").unwrap().mesh;
        let land = &pieces.iter().find(|p| p.material == "ground").unwrap().mesh;
        assert_eq!(water.triangles(), 1);
        assert_eq!(land.triangles(), 2);
        for p in [[2.,0.,0.], [0.,2.,0.]] {
            assert!(water.positions.contains(&p) && land.positions.contains(&p));
        }
        let area = |m: &render_kit::Mesh| m.positions.chunks_exact(3).map(|t| {
            ((t[1][0]-t[0][0])*(t[2][1]-t[0][1]) - (t[1][1]-t[0][1])*(t[2][0]-t[0][0]))*0.5
        }).sum::<f32>();
        assert_eq!((area(water), area(land)), (2., 6.));
    }

    #[test]
    fn coarse_border_matches_every_fine_edge_sample() {
        let t = Terrain { cell: 10.0, x0: 10.0, y0: -5.0, nx: 2, ny: 2, datum: 0.0, filled: vec![], z: vec![0.0; 4] };
        let main = Grid { cell: 2.0, x0: 8.0, y0: -5.0, nx: 2, ny: 6, z: vec![0., 1., 0., 3., 0., 4., 0., 3., 0., 1., 0., 0.].into() };
        let mut b = Builder::new(Some(main.clone()));
        b.stand(Some(0.0));
        ground(&mut b, &t, &grid(&t), 10.0, 0.05, &Paint::new("ground", [100;3]), &Paint::new("water", [80;3]), &BorderWater::default(), None);
        let mesh = b.finish().remove(0).mesh;
        for i in 0..6 {
            let y = -5.0 + i as f64 * 2.0;
            assert!(mesh.positions.contains(&[10.0, y as f32, main.at([10.0,y]) as f32]));
        }
        assert!(mesh.normals.iter().all(|n| n[2] > 0.0));
    }

    #[test]
    fn outer_roads_follow_each_grid_triangle() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let pal = super::super::palette::load().unwrap();
        let terrain = Terrain { cell: 5.0, x0: 20.0, y0: -5.0, nx: 4, ny: 3, datum: 0.0, filled: vec![],
            z: vec![1., 3., 5., 0., 1., 4., 4., 0., 1., 2., 3., 0.] };
        let back = Backdrop {
            terrain: Some(terrain.clone()), reach: 35.0, roads: vec![map::land::FarRoad { line: vec![[21.,0.],[34.,0.]], width: 3.0 }],
            ..Default::default()
        };
        let def = Def { earth_radius: 6_371_008.8, refraction: 0.13, crown_share: 0.67, road_lift: 0.05 };
        let mut b = Builder::new(None);
        draw(&mut b, &Map::default(), &back, &pal, &def, [100; 3], 20.0, 0.05);
        let road = b.finish().into_iter().find(|p| p.material == "asphalt").unwrap().mesh;
        assert!(road.triangles() > 2);
        for [x,y,z] in road.positions {
            assert!((z as f64 - terrain.at([x as f64, y as f64])).abs() < 1e-5);
        }
    }

    #[test]
    fn projected_river_uses_water_level_but_leaves_high_banks_dry() {
        let mut map = Map::default();
        map.water.push(map::land::Water {
            rings: vec![vec![[20.,-15.],[50.,-15.],[50.,15.],[20.,15.],[20.,-15.]]],
            level: 3.7, level_from: "shore".into(), ..Default::default()
        });
        let water = BorderWater::from_map(&map, &|_| 6.4, 50.0);
        assert_eq!(water.water_at([62.,0.], 3.1), Some(3.7));
        assert_eq!(water.water_at([62.,0.], 6.1), None);
        assert_eq!(water.water_at([-62.,0.], 3.1), None);
    }

    #[test]
    fn horizon_height_matches_drawn_triangles_across_north_and_wrap() {
        let h = Horizon { rings: vec![80.0, 140.0, 230.0], bins: 16, z: (0..48).map(|i| (i as f32 * 1.31).sin() * 35.0).collect(), filled: vec![] };
        let back = Backdrop { horizon: Some(h.clone()), ..Default::default() };
        let def = Def { earth_radius: 6_371_008.8, refraction: 0.13, crown_share: 0.67, road_lift: 0.05 };
        let ground = BackdropGround { back: &back, inner: 42.0, base: 3.0, drop: 0.05, def, water: BorderWater::default() };
        let mut b = Builder::new(None);
        rings(&mut b, &h, &def, 42.0, &|_| 2.95, 0.1, &Paint::new("ground", [128; 3]), None, None);
        let pieces = b.finish();
        for t in pieces[0].mesh.positions.chunks_exact(3) {
            let avg = |i: usize| (t[0][i] as f64 + t[1][i] as f64 + t[2][i] as f64) / 3.0;
            let actual = ground.at([avg(0), avg(1)]);
            assert!((actual - avg(2)).abs() < 0.0001, "{t:?} {actual}");
        }
    }

    #[test]
    fn skyline_keeps_height_and_courtyard_on_reversed_outlines() {
        let mut map = Map::default();
        let outer = vec![[50.,0.],[50.,8.],[62.,8.],[62.,0.],[50.,0.]];
        let inner = vec![[54.,3.],[54.,5.],[58.,5.],[58.,3.],[54.,3.]];
        map.buildings.push(map::schema::Building {
            rings: vec![outer.iter().map(|p| [p[0]-25., p[1]]).collect()], wall_material: "brick".into(), roof_material: "tile".into(),
            roof: "gabled".into(), ridge: 7.0, ..Default::default()
        });
        let back = Backdrop { buildings: vec![map::land::FarBuilding {
            rings: vec![outer, inner], height: 7.0, inferred: false,
        }], ..Default::default() };
        let def = Def { earth_radius: 6_371_008.8, refraction: 0.13, crown_share: 0.67, road_lift: 0.05 };
        let ground = BackdropGround { back: &back, inner: 42.0, base: 0.0, drop: 0.0, def, water: BorderWater::default() };
        let mut b = Builder::new(None);
        super::super::skyline::draw(&mut b, &map, &ground, [120; 3], 42.0);
        let pieces = b.finish();
        assert!(pieces.iter().any(|p| p.material == "glass"));
        assert!(pieces.iter().any(|p| p.material == "wall/brick"));
        let roof = &pieces.iter().find(|p| p.material == "roof/tile").unwrap().mesh;
        let mut area = 0.0;
        for t in roof.positions.chunks_exact(3) {
            area += ((t[1][0]-t[0][0])*(t[2][1]-t[0][1]) - (t[1][1]-t[0][1])*(t[2][0]-t[0][0])) * 0.5;
        }
        assert!((area - 88.0).abs() < 0.001);
        assert_eq!(roof.positions.iter().map(|p| p[2]).fold(0.0, f32::max), 7.0);
        assert!(roof.normals.iter().all(|n| n[2] > 0.0));
    }

    #[test]
    fn horizon_rings_face_upward_and_smooth_slopes() {
        let mut z = vec![0.0; 16];
        z[9] = 120.0;
        let h = Horizon { rings: vec![400.0, 800.0], bins: 8, z, filled: vec![] };
        let d = Def { earth_radius: 6_371_008.8, refraction: 0.13, crown_share: 0.67, road_lift: 0.05 };
        let mut b = Builder::new(None);
        rings(&mut b, &h, &d, 250.0, &|_| 0.0, 0.05, &Paint::new("ground", [132, 132, 128]), None, None);
        let pieces = b.finish();
        assert!(!pieces.is_empty());
        let mut any_smooth = false;
        for p in &pieces {
            assert!(!p.mesh.normals.is_empty());
            for tri in p.mesh.normals.chunks_exact(3) {
                for n in tri {
                    assert!(n[2] > 0.0, "horizon normal must face upward, got {n:?}");
                }
                if tri[0] != tri[1] || tri[1] != tri[2] {
                    any_smooth = true;
                }
            }
        }
        assert!(any_smooth, "sloped horizon triangles should carry smooth interpolated vertex normals");
    }

    #[test]
    fn distant_road_tapers_and_woodland_blends_into_horizon() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let pal = super::super::palette::load().unwrap();
        let terrain = Terrain {
            cell: 20.0,
            x0: 20.0,
            y0: -40.0,
            nx: 6,
            ny: 5,
            datum: 0.0,
            filled: vec![],
            z: vec![0.0; 30],
        };
        let back = Backdrop {
            terrain: Some(terrain),
            reach: 120.0,
            roads: vec![map::land::FarRoad { line: vec![[20.0, 0.0], [118.0, 0.0]], width: 8.0 }],
            trees: vec![
                map::land::FarTree { p: [70.0, 20.0], height: 18.0, crown: 16.0 },
                map::land::FarTree { p: [80.0, 25.0], height: 18.0, crown: 16.0 },
                map::land::FarTree { p: [75.0, 12.0], height: 18.0, crown: 16.0 },
            ],
            ..Default::default()
        };
        let def = Def { earth_radius: 6_371_008.8, refraction: 0.13, crown_share: 0.67, road_lift: 0.05 };
        let wood = Woodland::from_backdrop(&back, pal.tree, def.crown_share);
        assert!(wood.at([75.0, 20.0]) > 0.2);
        let wooded_col = landscape_colour([140, 140, 130], [75.0, 20.0], Some(&wood), 0.0);
        let bare_col = landscape_colour([140, 140, 130], [75.0, -30.0], Some(&wood), 0.0);
        assert!(wooded_col[1] > wooded_col[0] || wooded_col[0] < bare_col[0]);
        let mut b = Builder::new(None);
        draw(&mut b, &Map::default(), &back, &pal, &def, [140, 140, 130], 20.0, 0.05);
        let road = b.finish().into_iter().find(|p| p.material == "asphalt").unwrap().mesh;
        let near_max_y = road.positions.iter().filter(|p| p[0] < 40.0).map(|p| p[1].abs()).fold(0.0f32, f32::max);
        let far_max_y = road.positions.iter().filter(|p| p[0] > 110.0).map(|p| p[1].abs()).fold(0.0f32, f32::max);
        assert!(near_max_y > 3.5 && far_max_y < near_max_y * 0.5, "expected road taper: near={near_max_y} far={far_max_y}");
    }
}
