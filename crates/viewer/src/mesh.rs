//! The map as triangles: ground layers, curbs and markings, buildings with walls, pitched or flat
//! roofs and doors, barriers with their gates, trees, shrubs, props, wires. Flat-shaded: each
//! triangle carries its own face normal.

use crate::cfg::{lin, pick, Cfg, Palette};
use crate::map::{polygons, Map, Pt, Terrain};

mod building;
mod fence;
mod roof;

use building::{building, parts, windows};

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct V {
    pub p: [f32; 3],
    pub n: [f32; 3],
    pub c: [f32; 3],
}

#[derive(Default)]
pub struct Mesh {
    pub v: Vec<V>,
    /// the map square's half size (the mesh's land beyond it is a backdrop)
    pub half: f32,
    terrain: Option<Terrain>,
    /// how triangles meet the terrain: None drapes them over it (each piece on one of its
    /// triangles), Some(dz) lifts them whole
    rigid: Option<f64>,
}

type P3 = [f64; 3];

fn sub(a: P3, b: P3) -> P3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: P3, b: P3) -> P3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

impl Mesh {
    /// a triangle, set on the terrain
    pub fn tri(&mut self, a: P3, b: P3, c: P3, col: [f32; 3]) {
        let Some(t) = &self.terrain else { return self.put(a, b, c, col) };
        if let Some(dz) = self.rigid {
            return self.put([a[0], a[1], a[2] + dz], [b[0], b[1], b[2] + dz], [c[0], c[1], c[2] + dz], col);
        }
        // draped: clipped to each terrain triangle it crosses, each piece raised by that plane
        let (cell, x0, y0) = (t.cell, t.x0, t.y0);
        let (lo, hi) = ([a[0].min(b[0]).min(c[0]), a[1].min(b[1]).min(c[1])], [a[0].max(b[0]).max(c[0]), a[1].max(b[1]).max(c[1])]);
        let i0 = ((lo[0] - x0) / cell).floor().max(0.0) as usize;
        let j0 = ((lo[1] - y0) / cell).floor().max(0.0) as usize;
        let i1 = (((hi[0] - x0) / cell).ceil().max(0.0) as usize).min(t.nx - 1);
        let j1 = (((hi[1] - y0) / cell).ceil().max(0.0) as usize).min(t.ny - 1);
        let t = t.clone();
        for j in j0..j1.max(j0 + 1).min(t.ny - 1) {
            for i in i0..i1.max(i0 + 1).min(t.nx - 1) {
                let (xa, ya) = (x0 + i as f64 * cell, y0 + j as f64 * cell);
                // below-right of the diagonal, then above-left
                let halves: [[Box<dyn Fn(P3) -> f64>; 3]; 2] = [
                    [Box::new(move |p: P3| p[1] - ya), Box::new(move |p: P3| xa + cell - p[0]), Box::new(move |p: P3| (p[0] - xa) - (p[1] - ya))],
                    [Box::new(move |p: P3| p[0] - xa), Box::new(move |p: P3| ya + cell - p[1]), Box::new(move |p: P3| (p[1] - ya) - (p[0] - xa))],
                ];
                for h in &halves {
                    let mut poly = vec![a, b, c];
                    for f in h {
                        poly = clip(&poly, f.as_ref());
                        if poly.len() < 3 {
                            break;
                        }
                    }
                    let up = |p: P3| [p[0], p[1], p[2] + t.at([p[0], p[1]])];
                    for k in 1..poly.len().saturating_sub(1) {
                        self.put(up(poly[0]), up(poly[k]), up(poly[k + 1]), col);
                    }
                }
            }
        }
    }
    fn put(&mut self, a: P3, b: P3, c: P3, col: [f32; 3]) {
        let n = cross(sub(b, a), sub(c, a));
        let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        if !(l > 0.0) {
            return;
        }
        let n = [(n[0] / l) as f32, (n[1] / l) as f32, (n[2] / l) as f32];
        for p in [a, b, c] {
            self.v.push(V { p: [p[0] as f32, p[1] as f32, p[2] as f32], n, c: col });
        }
    }
    fn quad(&mut self, a: P3, b: P3, c: P3, d: P3, col: [f32; 3]) {
        self.tri(a, b, c, col);
        self.tri(a, c, d, col);
    }
    /// a flat polygon (outline and holes) at heights given per point
    fn cap(&mut self, poly: &[&Vec<Pt>], z: &dyn Fn(Pt) -> f64, col: [f32; 3]) {
        let (pts, tris) = triangulate(poly);
        for t in tris.chunks(3) {
            let [a, b, c] = [pts[t[0] as usize], pts[t[1] as usize], pts[t[2] as usize]];
            self.tri([a[0], a[1], z(a)], [b[0], b[1], z(b)], [c[0], c[1], z(c)], col);
        }
    }
    /// vertical faces along a ring from z0 up to z1(point)
    fn walls(&mut self, ring: &[Pt], z0: f64, z1: &dyn Fn(Pt) -> f64, col: [f32; 3]) {
        let n = ring.len();
        for i in 0..n {
            let (a, b) = (ring[i], ring[(i + 1) % n]);
            if a == b {
                continue;
            }
            self.quad([a[0], a[1], z0], [b[0], b[1], z0], [b[0], b[1], z1(b)], [a[0], a[1], z1(a)], col);
        }
    }
    /// a box: centre, unit axis along its length, length, width, from z0 to z1
    fn boxy(&mut self, c: Pt, ax: Pt, len: f64, wid: f64, z0: f64, z1: f64, col: [f32; 3]) {
        let (u, v) = ([ax[0] * len / 2.0, ax[1] * len / 2.0], [-ax[1] * wid / 2.0, ax[0] * wid / 2.0]);
        let ring = [[c[0] - u[0] - v[0], c[1] - u[1] - v[1]], [c[0] + u[0] - v[0], c[1] + u[1] - v[1]], [c[0] + u[0] + v[0], c[1] + u[1] + v[1]], [c[0] - u[0] + v[0], c[1] - u[1] + v[1]]];
        self.walls(&ring, z0, &|_| z1, col);
        self.quad([ring[0][0], ring[0][1], z1], [ring[1][0], ring[1][1], z1], [ring[2][0], ring[2][1], z1], [ring[3][0], ring[3][1], z1], col);
        self.quad([ring[0][0], ring[0][1], z0], [ring[3][0], ring[3][1], z0], [ring[2][0], ring[2][1], z0], [ring[1][0], ring[1][1], z0], col);
    }
    /// a box between two points
    fn bar(&mut self, a: Pt, b: Pt, wid: f64, z0: f64, z1: f64, col: [f32; 3]) {
        let d = [b[0] - a[0], b[1] - a[1]];
        let len = (d[0] * d[0] + d[1] * d[1]).sqrt();
        if len <= 0.0 {
            return;
        }
        self.boxy([(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0], [d[0] / len, d[1] / len], len, wid, z0, z1, col);
    }
    /// a flat ribbon on the ground between two points
    fn ribbon(&mut self, a: Pt, b: Pt, wid: f64, z: f64, col: [f32; 3]) {
        let d = [b[0] - a[0], b[1] - a[1]];
        let len = (d[0] * d[0] + d[1] * d[1]).sqrt();
        if len <= 0.0 {
            return;
        }
        let v = [-d[1] / len * wid / 2.0, d[0] / len * wid / 2.0];
        self.quad([a[0] - v[0], a[1] - v[1], z], [b[0] - v[0], b[1] - v[1], z], [b[0] + v[0], b[1] + v[1], z], [a[0] + v[0], a[1] + v[1], z], col);
    }
    fn cylinder(&mut self, c: Pt, r: f64, z0: f64, z1: f64, sides: usize, col: [f32; 3]) {
        let ring: Vec<Pt> = (0..sides).map(|k| {
            let a = std::f64::consts::TAU * k as f64 / sides as f64;
            [c[0] + r * a.cos(), c[1] + r * a.sin()]
        }).collect();
        self.walls(&ring, z0, &|_| z1, col);
        for k in 1..sides - 1 {
            self.tri([ring[0][0], ring[0][1], z1], [ring[k][0], ring[k][1], z1], [ring[k + 1][0], ring[k + 1][1], z1], col);
        }
    }
    /// a solid of revolution about the vertical through c from z0 to z1: outline points [t, share]
    /// give the radius r * share at height z0 + t (z1 - z0); open ends are closed flat
    fn revolve(&mut self, c: Pt, r: f64, z0: f64, z1: f64, outline: &[[f64; 2]], seg: usize, col: [f32; 3]) {
        let at = |k: usize, i: usize| -> P3 {
            let a = std::f64::consts::TAU * i as f64 / seg as f64;
            let [t, s] = outline[k];
            [c[0] + r * s * a.cos(), c[1] + r * s * a.sin(), z0 + t * (z1 - z0)]
        };
        for k in 0..outline.len() - 1 {
            for i in 0..seg {
                let (a, b, cc, d) = (at(k, i), at(k, i + 1), at(k + 1, i + 1), at(k + 1, i));
                if outline[k][1] > 0.0 {
                    self.tri(a, b, cc, col);
                }
                if outline[k + 1][1] > 0.0 {
                    self.tri(a, cc, d, col);
                }
            }
        }
        // flat ends where the outline does not close
        for (k, up) in [(0, false), (outline.len() - 1, true)] {
            if outline[k][1] <= 0.0 {
                continue;
            }
            let z = z0 + outline[k][0] * (z1 - z0);
            for i in 0..seg {
                let (p, q) = (at(k, i), at(k, i + 1));
                if up {
                    self.tri(p, q, [c[0], c[1], z], col);
                } else {
                    self.tri(q, p, [c[0], c[1], z], col);
                }
            }
        }
    }
    /// a palm's leaves: blades from the top outward to the crown radius, their tips hanging
    fn palm(&mut self, top: P3, r: f64, p: &crate::cfg::Palm, col: [f32; 3]) {
        for i in 0..p.fronds {
            let a = std::f64::consts::TAU * i as f64 / p.fronds as f64;
            let (dx, dy) = (a.cos(), a.sin());
            let w = r * p.width / 2.0;
            let path: Vec<(f64, f64, f64)> = p.blade.iter().map(|b| (b[0], b[1], b[2])).collect();
            let pt = |(f, z, _): (f64, f64, f64), side: f64, wd: f64| -> P3 { [top[0] + dx * r * f - dy * wd * side, top[1] + dy * r * f + dx * wd * side, top[2] + z * r] };
            for k in 0..path.len() - 1 {
                let (a0, a1) = (path[k], path[k + 1]);
                let (l0, r0, l1, r1) = (pt(a0, -1.0, w * a0.2), pt(a0, 1.0, w * a0.2), pt(a1, -1.0, w * a1.2), pt(a1, 1.0, w * a1.2));
                // both faces (a leaf is seen from above and below)
                self.quad(l0, r0, r1, l1, col);
                self.quad(l0, l1, r1, r0, col);
            }
        }
    }
}

/// an outline with holes as triangles (earcut); points without the closing repeat
fn triangulate(poly: &[&Vec<Pt>]) -> (Vec<Pt>, Vec<u32>) {
    let mut pts: Vec<Pt> = vec![];
    let mut holes: Vec<u32> = vec![];
    for (k, ring) in poly.iter().enumerate() {
        let r: &[Pt] = if ring.len() > 1 && ring.first() == ring.last() { &ring[..ring.len() - 1] } else { ring };
        if k > 0 {
            holes.push(pts.len() as u32);
        }
        pts.extend_from_slice(r);
    }
    let mut tris: Vec<u32> = vec![];
    earcut::Earcut::new().earcut(pts.iter().copied(), &holes, &mut tris);
    (pts, tris)
}

fn open_ring(r: &[Pt]) -> &[Pt] {
    if r.len() > 1 && r.first() == r.last() { &r[..r.len() - 1] } else { r }
}

pub fn build(map: &Map, cfg: &Cfg, pal: &Palette) -> Mesh {
    let mut m = Mesh::default();
    let half = map.meta.half_size;
    m.half = half as f32;
    m.terrain = map.terrain.clone();
    // ground: the map square, and land beyond it a little lower
    let bg = lin(pal.background);
    m.quad([-half, -half, 0.0], [half, -half, 0.0], [half, half, 0.0], [-half, half, 0.0], bg);
    let (o, oz) = (cfg.outside_reach, -cfg.layer_step);
    // the land beyond stays flat, at the map's lowest ground
    m.rigid = m.terrain.as_ref().map(|t| t.lowest());
    m.quad([-o, -o, oz], [o, -o, oz], [o, o, oz], [-o, o, oz], lin(cfg.outside));
    m.rigid = None;
    // ground surfaces, each kind a layer in drawing order
    let layer = |k: &str| (pal.surface_order.iter().position(|s| s == k).unwrap_or(pal.surface_order.len()) + 1) as f64 * cfg.layer_step;
    let top = (pal.surface_order.len() + 2) as f64 * cfg.layer_step;
    for s in &map.surfaces {
        let col = lin(*pal.surface.get(&s.kind).unwrap_or(&pal.background));
        let z = layer(&s.kind);
        for poly in polygons(&s.rings) {
            m.cap(&poly, &|_| z + s.lift, col);
            // a raised surface (sidewalk behind a curb) shows its edge down to the ground
            if s.lift > 0.0 {
                for ring in &poly {
                    m.walls(open_ring(ring), 0.0, &|_| z + s.lift, col);
                }
            }
        }
    }
    for b in &map.bridges {
        for poly in polygons(&b.rings) {
            m.cap(&poly, &|_| top, lin(cfg.bridge.colour));
        }
    }
    // curbs
    let curb = lin(cfg.curb.colour);
    for c in &map.curbs {
        // a lowered curb keeps its own upstand where the map gives one
        let h = if c.lowered { if c.height > 0.0 { c.height } else { cfg.curb.lowered_height } } else if c.height > 0.0 { c.height } else { map.meta.curb_height };
        for s in c.line.windows(2) {
            m.bar(s[0], s[1], cfg.curb.width, 0.0, h, curb);
        }
    }
    // markings, dashed where they say
    for mk in &map.markings {
        let col = lin(*pal.marking.get(&mk.color).unwrap_or(&pal.marking_default));
        let z = top + cfg.marking.lift;
        let [on, off] = mk.dash;
        let mut along = 0.0;
        for s in mk.line.windows(2) {
            let (a, b) = (s[0], s[1]);
            let len = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt();
            if len <= 0.0 {
                continue;
            }
            if on <= 0.0 || off <= 0.0 {
                m.ribbon(a, b, mk.width, z, col);
            } else {
                // each dash period's "on" span, where it overlaps this segment
                let period = on + off;
                let p = |u: f64| [a[0] + (b[0] - a[0]) * u / len, a[1] + (b[1] - a[1]) * u / len];
                let mut k = (along / period).floor();
                while k * period < along + len {
                    let (s0, s1) = ((k * period).max(along), (k * period + on).min(along + len));
                    if s1 > s0 {
                        m.ribbon(p(s0 - along), p(s1 - along), mk.width, z, col);
                    }
                    k += 1.0;
                }
            }
            along += len;
        }
    }
    // rails: two heads a gauge apart (inner faces), just above the street's surface
    let rail_col = lin(cfg.rail.colour);
    for r in &map.rails {
        let z = top + 2.0 * cfg.marking.lift;
        let off = r.gauge / 2.0 + cfg.rail.width / 2.0;
        for s in r.line.windows(2) {
            let (a, b) = (s[0], s[1]);
            let len = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt();
            if len <= 0.0 {
                continue;
            }
            let n = [-(b[1] - a[1]) / len, (b[0] - a[0]) / len];
            for k in [-1.0, 1.0] {
                let o = [n[0] * off * k, n[1] * off * k];
                m.ribbon([a[0] + o[0], a[1] + o[1]], [b[0] + o[0], b[1] + o[1]], cfg.rail.width, z, rail_col);
            }
        }
    }
    let boxes: Vec<[f64; 4]> = map.buildings.iter().map(|b| bbox(&b.rings)).collect();
    // sloped roof forms the viewer has no drawing for (drawn as its default form): say which
    let mut unknown = std::collections::BTreeMap::<&str, usize>::new();
    for b in map.buildings.iter().filter(|b| b.parts.is_empty() && b.ridge > b.eave && !cfg.building.roof_form.contains_key(&b.roof)) {
        *unknown.entry(b.roof.as_str()).or_default() += 1;
    }
    for p in map.buildings.iter().flat_map(|b| &b.parts).filter(|p| p.ridge > p.eave && !cfg.building.roof_form.contains_key(&p.roof)) {
        *unknown.entry(p.roof.as_str()).or_default() += 1;
    }
    if !unknown.is_empty() {
        eprintln!("roof forms not in defs/viewer.toml [building.roof_form], drawn as its default: {unknown:?}");
    }
    for b in &map.buildings {
        // heights are measured over the ground under a building: it stands on the mean ground under
        // its outline, its walls reaching down to the lowest
        let gs: Vec<f64> = m.terrain.as_ref().map(|t| b.rings.iter().flatten().map(|p| t.at(*p)).collect()).unwrap_or_default();
        let mean = (!gs.is_empty()).then(|| gs.iter().sum::<f64>() / gs.len() as f64);
        m.rigid = mean;
        let foot = mean.map_or(0.0, |g| gs.iter().cloned().fold(f64::INFINITY, f64::min) - g);
        // a point on another building's floor (or another polygon of this one: just outside one of
        // its own walls the point is on its floor only where a second polygon stands against it)
        let on_floor = |p: Pt, me: bool| map.buildings.iter().zip(&boxes).any(|(o, bx)| (me || !std::ptr::eq(o, b)) && p[0] >= bx[0] && p[0] <= bx[2] && p[1] >= bx[1] && p[1] <= bx[3] && crate::map::inside(&o.rings, p));
        if b.parts.is_empty() {
            building(&mut m, b, cfg, foot);
            windows(&mut m, b, cfg, &|p, _| on_floor(p, true));
        } else {
            // its own outline is not drawn: only other buildings and its parts stand against a part
            parts(&mut m, b, cfg, foot, &|p| on_floor(p, false));
        }
    }
    m.rigid = None;
    // barriers by form, gate spans in the gate colour
    fence::draw(&mut m, map, cfg, pal);
    // trees: a trunk to the crown's middle, the crown a solid of revolution with its form's outline
    // (defs/viewer.toml [tree.form]); a palm: a trunk to its top and a rosette of leaves
    let t = &cfg.tree;
    for tr in &map.trees {
        m.rigid = m.terrain.as_ref().map(|g| g.at(tr.p));
        let r = if tr.trunk > 0.0 { tr.trunk / 2.0 } else { (tr.crown * t.trunk_ratio).max(t.trunk_min) };
        let form = if tr.form.is_empty() || !t.form.contains_key(&tr.form) { pick(&t.unknown_form, &tr.leaf).as_str() } else { tr.form.as_str() };
        let col = if tr.leaf == "needleleaved" { lin(pal.tree.map(|v| (v as f64 * t.needle_dim) as u8)) } else { lin(pal.tree) };
        if form == "palm" {
            m.cylinder(tr.p, r, 0.0, tr.height, t.trunk_sides, lin(t.trunk));
            m.palm([tr.p[0], tr.p[1], tr.height], tr.crown / 2.0, &t.palm, col);
            continue;
        }
        let mid = (tr.crown_base + tr.height) / 2.0;
        m.cylinder(tr.p, r, 0.0, mid, t.trunk_sides, lin(t.trunk));
        if tr.height <= tr.crown_base {
            continue;
        }
        m.revolve(tr.p, tr.crown / 2.0, tr.crown_base, tr.height, &t.form[form].outline, t.crown_segments, col);
    }
    m.rigid = None;
    for s in &map.shrubs {
        let col = lin(pal.shrub);
        for poly in polygons(&s.rings) {
            for ring in &poly {
                m.walls(open_ring(ring), 0.0, &|_| s.height, col);
            }
            m.cap(&poly, &|_| s.height, col);
        }
    }
    for p in &map.props {
        m.rigid = m.terrain.as_ref().map(|g| g.at(p.p));
        let k = pick(&cfg.prop, &p.kind);
        let col = lin(k.colour);
        // yaw is the compass bearing the prop faces (toward the carriageway); plates lie across it
        let face = [p.yaw.sin(), p.yaw.cos()];
        let ax = [face[1], -face[0]];
        match k.shape.as_str() {
            "box" => m.boxy(p.p, ax, k.size[0], k.size[1], 0.0, p.height, col),
            "sign" => {
                m.cylinder(p.p, k.radius, 0.0, p.height, t.trunk_sides, col);
                m.boxy(p.p, ax, k.plate[0], k.radius, p.height - k.plate[1], p.height, col);
            }
            // a pole with an arm reaching over the way it faces, the lamp head at its end
            "lamp" => {
                m.cylinder(p.p, k.radius, 0.0, p.height, t.trunk_sides, col);
                let end = [p.p[0] + face[0] * k.arm, p.p[1] + face[1] * k.arm];
                m.bar(p.p, end, k.radius, p.height - k.radius * 2.0, p.height, col);
                let head = [p.p[0] + face[0] * (k.arm - k.size[0] / 2.0), p.p[1] + face[1] * (k.arm - k.size[0] / 2.0)];
                m.boxy(head, face, k.size[0], k.size[1], p.height - k.plate[1], p.height, col);
            }
            _ => m.cylinder(p.p, k.radius, 0.0, p.height, t.trunk_sides, col),
        }
    }
    m.rigid = None;
    let wc = lin(cfg.wire.colour);
    for w in &map.wires {
        for s in w.line.windows(2) {
            m.bar(s[0], s[1], cfg.wire.width, w.height - cfg.wire.width / 2.0, w.height + cfg.wire.width / 2.0, wc);
        }
    }
    m
}

/// the part of a convex polygon where f >= 0
fn clip(poly: &[P3], f: &dyn Fn(P3) -> f64) -> Vec<P3> {
    let mut out = vec![];
    for k in 0..poly.len() {
        let (p, q) = (poly[k], poly[(k + 1) % poly.len()]);
        let (fp, fq) = (f(p), f(q));
        if fp >= 0.0 {
            out.push(p);
        }
        if (fp >= 0.0) != (fq >= 0.0) {
            let u = fp / (fp - fq);
            out.push([p[0] + (q[0] - p[0]) * u, p[1] + (q[1] - p[1]) * u, p[2] + (q[2] - p[2]) * u]);
        }
    }
    out
}

fn bbox(rings: &[Vec<Pt>]) -> [f64; 4] {
    rings.iter().flatten().fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |b, p| [b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])])
}
