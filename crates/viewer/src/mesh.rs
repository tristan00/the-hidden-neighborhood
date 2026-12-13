//! The map as triangles: ground layers, curbs and markings, buildings with walls, pitched or flat
//! roofs and doors, barriers with their gates, trees, shrubs, props, wires. Flat-shaded: each
//! triangle carries its own face normal.

use crate::cfg::{lin, pick, Cfg, Palette};
use crate::map::{polygons, Building, Map, Pt, Terrain};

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
            m.cap(&poly, &|_| z, col);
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
        let h = if c.lowered { cfg.curb.lowered_height } else if c.height > 0.0 { c.height } else { map.meta.curb_height };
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
    let boxes: Vec<[f64; 4]> = map.buildings.iter().map(|b| bbox(&b.rings)).collect();
    for (i, b) in map.buildings.iter().enumerate() {
        // heights are measured over the ground under a building: it stands on the mean ground under
        // its outline, its walls reaching down to the lowest
        let gs: Vec<f64> = m.terrain.as_ref().map(|t| b.rings.iter().flatten().map(|p| t.at(*p)).collect()).unwrap_or_default();
        let mean = (!gs.is_empty()).then(|| gs.iter().sum::<f64>() / gs.len() as f64);
        m.rigid = mean;
        let foot = mean.map_or(0.0, |g| gs.iter().cloned().fold(f64::INFINITY, f64::min) - g);
        building(&mut m, b, cfg, foot);
        windows(&mut m, b, cfg, &|p| map.buildings.iter().zip(&boxes).enumerate().any(|(j, (o, bx))| j != i && p[0] >= bx[0] && p[0] <= bx[2] && p[1] >= bx[1] && p[1] <= bx[3] && o.rings.first().is_some_and(|r| inside(p, r))));
    }
    m.rigid = None;
    // barriers, gate spans in the gate colour
    for b in &map.barriers {
        let col = lin(*pal.barrier.get(&b.kind).unwrap_or(&pal.barrier_default));
        let gate = lin(pal.gate);
        let wid = *pick(&cfg.barrier.thickness, &b.kind);
        let mut along = 0.0;
        for s in b.line.windows(2) {
            let (a, e) = (s[0], s[1]);
            let len = ((e[0] - a[0]).powi(2) + (e[1] - a[1]).powi(2)).sqrt();
            if len <= 0.0 {
                continue;
            }
            let mut cuts = vec![0.0, len];
            for g in &b.gates {
                for x in [g.from - along, g.to - along] {
                    if x > 0.0 && x < len {
                        cuts.push(x);
                    }
                }
            }
            cuts.sort_by(|x, y| x.total_cmp(y));
            for w in cuts.windows(2) {
                let mid = along + (w[0] + w[1]) / 2.0;
                let in_gate = b.gates.iter().any(|g| mid >= g.from && mid <= g.to);
                let p = |u: f64| [a[0] + (e[0] - a[0]) * u / len, a[1] + (e[1] - a[1]) * u / len];
                m.bar(p(w[0]), p(w[1]), wid, 0.0, b.height, if in_gate { gate } else { col });
            }
            along += len;
        }
    }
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

/// walls from the base (lowered by `foot` to reach the lowest ground); a flat roof at the eave, or a pitched one rising to a ridge along roof_dir
/// across the footprint's middle (gable walls rise with it)
fn building(m: &mut Mesh, b: &Building, cfg: &Cfg, foot: f64) {
    let wall = lin(match b.wall_colour[..] {
        [r, g, bl] => [r, g, bl],
        _ => *pick(&cfg.building.wall, &b.wall_material),
    });
    let roof = lin(match b.roof_colour[..] {
        [r, g, bl] => [r, g, bl],
        _ => *pick(&cfg.building.roof, &b.roof_material),
    });
    let rise = b.ridge - b.eave;
    for poly in polygons(&b.rings) {
        if b.roof == "flat" || rise <= 0.0 {
            for ring in &poly {
                m.walls(open_ring(ring), b.base + foot, &|_| b.eave, wall);
            }
            m.cap(&poly, &|_| b.eave, roof);
            continue;
        }
        let l = (b.roof_dir[0].powi(2) + b.roof_dir[1].powi(2)).sqrt();
        let d = if l > 0.0 { [b.roof_dir[0] / l, b.roof_dir[1] / l] } else { [1.0, 0.0] };
        let n = [-d[1], d[0]];
        // across the ridge (t) and along it (s), from the footprint's middle
        let t = |p: Pt| p[0] * n[0] + p[1] * n[1];
        let s = |p: Pt| p[0] * d[0] + p[1] * d[1];
        let ring0 = open_ring(poly[0]);
        let span = |f: &dyn Fn(Pt) -> f64| {
            let v: Vec<f64> = ring0.iter().map(|p| f(*p)).collect();
            let (a, c) = (v.iter().cloned().fold(f64::MAX, f64::min), v.iter().cloned().fold(f64::MIN, f64::max));
            ((a + c) / 2.0, ((c - a) / 2.0).max(f64::MIN_POSITIVE))
        };
        let ((tr, w), (sr, hl)) = (span(&t), span(&s));
        // a hipped roof also slopes in from the ends at the same pitch: the ridge stops w short of each end
        let hipped = cfg.building.hipped.iter().any(|h| *h == b.roof);
        // past the walls (the overhang) the planes keep falling
        let z = |p: Pt| {
            let mut k = 1.0 - (t(p) - tr).abs() / w;
            if hipped {
                k = k.min(((hl - (s(p) - sr).abs()) / w).min(1.0));
            }
            b.eave + rise * k
        };
        // the lines where the roof's planes meet: the ridge, and for a hip the hips and the middle across
        let ext = w - hl;
        let mut cuts: Vec<Box<dyn Fn(Pt) -> f64 + '_>> = vec![Box::new(move |p: Pt| t(p) - tr)];
        if hipped {
            cuts.push(Box::new(move |p: Pt| s(p) - sr));
            for (a, c) in [(1.0, 1.0), (1.0, -1.0), (-1.0, 1.0), (-1.0, -1.0)] {
                cuts.push(Box::new(move |p: Pt| a * (t(p) - tr) + c * (s(p) - sr) - ext));
            }
        }
        // walls, with a point wherever an edge passes under one of those lines
        for ring in &poly {
            let r = open_ring(ring);
            let mut pts: Vec<Pt> = vec![];
            for i in 0..r.len() {
                let (a, c) = (r[i], r[(i + 1) % r.len()]);
                pts.push(a);
                let mut us: Vec<f64> = cuts
                    .iter()
                    .filter_map(|f| {
                        let (sa, sc) = (f(a), f(c));
                        (sa * sc < 0.0).then(|| sa / (sa - sc))
                    })
                    .collect();
                us.sort_by(|x, y| x.total_cmp(y));
                pts.extend(us.iter().map(|u| [a[0] + (c[0] - a[0]) * u, a[1] + (c[1] - a[1]) * u]));
            }
            m.walls(&pts, b.base + foot, &z, wall);
        }
        // roof: the footprint grown by the overhang, its triangles split along every such line so
        // each piece is planar
        let grown = grow(open_ring(poly[0]), cfg.building.overhang);
        let mut roof_poly: Vec<&Vec<Pt>> = vec![&grown];
        roof_poly.extend(poly[1..].iter().copied());
        let (pts, tris) = triangulate(&roof_poly);
        for tri in tris.chunks(3) {
            let mut pieces = vec![[pts[tri[0] as usize], pts[tri[1] as usize], pts[tri[2] as usize]]];
            for f in &cuts {
                pieces = pieces.into_iter().flat_map(|v| split(v, f.as_ref())).collect();
            }
            for [a, c, e] in pieces {
                m.tri([a[0], a[1], z(a)], [c[0], c[1], z(c)], [e[0], e[1], z(e)], roof);
            }
        }
    }
    for dr in &b.doors {
        let ax = [-dr.dir[1], dr.dir[0]];
        let c = [dr.p[0] + dr.dir[0] * (cfg.building.door_out + cfg.building.door_depth / 2.0), dr.p[1] + dr.dir[1] * (cfg.building.door_out + cfg.building.door_depth / 2.0)];
        m.boxy(c, ax, dr.width, cfg.building.door_depth, b.base, b.base + dr.height, lin(cfg.building.door));
        if dr.kind == "shop" {
            let s = &cfg.building.shop;
            for side in [-1.0, 1.0] {
                let off = side * (dr.width + s.window_width) / 2.0;
                let wc = [c[0] + ax[0] * off, c[1] + ax[1] * off];
                m.boxy(wc, ax, s.window_width, cfg.building.door_depth, b.base + s.sill, b.base + s.head, lin(s.window));
            }
            let out = cfg.building.door_out + s.sign_depth / 2.0;
            let sc = [dr.p[0] + dr.dir[0] * out, dr.p[1] + dr.dir[1] * out];
            let top = b.base + dr.height.max(s.head) + s.sign_gap;
            m.boxy(sc, ax, dr.width + 2.0 * s.window_width, s.sign_depth, top, top + s.sign_height, lin(s.sign));
        }
    }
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

/// a ring moved out by `d` (each edge along its outward normal, corners mitred; a corner sharper
/// than a right angle's mitre keeps the right angle's length)
fn grow(r: &[Pt], d: f64) -> Vec<Pt> {
    let n = r.len();
    let area: f64 = (0..n).map(|i| r[i][0] * r[(i + 1) % n][1] - r[(i + 1) % n][0] * r[i][1]).sum();
    let sg = if area >= 0.0 { 1.0 } else { -1.0 };
    let normal = |a: Pt, b: Pt| {
        let l = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt().max(f64::MIN_POSITIVE);
        [(b[1] - a[1]) / l * sg, -(b[0] - a[0]) / l * sg]
    };
    let mut out: Vec<Pt> = (0..n)
        .map(|i| {
            let (p, a, b) = (r[(i + n - 1) % n], r[i], r[(i + 1) % n]);
            let (n1, n2) = (normal(p, a), normal(a, b));
            let k = (1.0 + n1[0] * n2[0] + n1[1] * n2[1]).max(1.0);
            [a[0] + (n1[0] + n2[0]) / k * d, a[1] + (n1[1] + n2[1]) / k * d]
        })
        .collect();
    out.push(out[0]);
    out
}

fn bbox(rings: &[Vec<Pt>]) -> [f64; 4] {
    rings.iter().flatten().fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |b, p| [b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])])
}

fn inside(p: Pt, ring: &[Pt]) -> bool {
    let mut c = false;
    for i in 0..ring.len() {
        let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
        if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0] {
            c = !c;
        }
    }
    c
}

/// a row of windows on each storey of each facade (a run of outer wall turning gently): the run
/// cut into equal bays no narrower than `bay`, a window centred in each; none on a wall another building stands against (tested just
/// outside it), none where a door is, none on the ground storey of a shop (its front is drawn)
fn windows(m: &mut Mesh, b: &Building, cfg: &Cfg, other: &dyn Fn(Pt) -> bool) {
    let w = &cfg.building.window;
    let levels = b.levels.round().max(1.0);
    let storey = (b.eave - b.base) / levels;
    if storey <= 0.0 {
        return;
    }
    let col = lin(w.colour);
    let shop = b.doors.iter().any(|d| d.kind == "shop");
    let Some(ring) = b.rings.first() else { return };
    let r = open_ring(ring);
    // outward: to the right of a counter-clockwise ring's edges
    let area: f64 = (0..r.len()).map(|i| r[i][0] * r[(i + 1) % r.len()][1] - r[(i + 1) % r.len()][0] * r[i][1]).sum();
    let out_sign = if area >= 0.0 { 1.0 } else { -1.0 };
    // facades: runs of edges turning less than `run_turn` at each corner (a curved wall is one)
    let n = r.len();
    let dir = |i: usize| {
        let (a, c) = (r[i % n], r[(i + 1) % n]);
        let l = ((c[0] - a[0]).powi(2) + (c[1] - a[1]).powi(2)).sqrt();
        (if l > 0.0 { [(c[0] - a[0]) / l, (c[1] - a[1]) / l] } else { [0.0, 0.0] }, l)
    };
    let turn = |i: usize| {
        let (u, v) = (dir(i + n - 1).0, dir(i).0);
        (u[0] * v[1] - u[1] * v[0]).atan2(u[0] * v[0] + u[1] * v[1]).abs().to_degrees()
    };
    let corners: Vec<usize> = (0..n).filter(|&i| turn(i) >= w.run_turn).collect();
    let starts = if corners.is_empty() { vec![0] } else { corners.clone() };
    for (k, &s0) in starts.iter().enumerate() {
        let s1 = if corners.is_empty() { s0 + n } else if k + 1 < starts.len() { starts[k + 1] } else { starts[0] + n };
        let edges: Vec<usize> = (s0..s1).collect();
        let len: f64 = edges.iter().map(|&e| dir(e).1).sum();
        let n_bays = (len / w.bay).floor();
        if n_bays < 1.0 {
            continue;
        }
        let bay = len / n_bays;
        let width = w.width.min(bay * w.max_share);
        for q in 0..n_bays as usize {
            // the point a distance along the run, and its edge's direction
            let mut along = (q as f64 + 0.5) * bay;
            let mut at = None;
            for &e in &edges {
                let (ax, l) = dir(e);
                if along <= l || e == *edges.last().unwrap() {
                    at = Some((r[e % n], ax, along.min(l)));
                    break;
                }
                along -= l;
            }
            let Some((a, ax, t0)) = at else { continue };
            let p = [a[0] + ax[0] * t0, a[1] + ax[1] * t0];
            let out = [ax[1] * out_sign, -ax[0] * out_sign];
            if other([p[0] + out[0] * w.party_test, p[1] + out[1] * w.party_test]) {
                continue;
            }
            // a door on the wall here: near the window's line, overlapping its span
            let door_here = |d: &crate::map::Door| {
                let (dx, dy) = (d.p[0] - p[0], d.p[1] - p[1]);
                let (t, off) = (dx * ax[0] + dy * ax[1], (dx * out[0] + dy * out[1]).abs());
                off < w.party_test && t.abs() < (d.width + width) / 2.0 + w.door_clear
            };
            for l in 0..levels as usize {
                if l == 0 && (shop || b.doors.iter().any(door_here)) {
                    continue;
                }
                let floor = b.base + l as f64 * storey;
                let (z0, z1) = (floor + w.sill.min(storey * w.max_share), floor + w.head.min(storey * (1.0 - (1.0 - w.max_share) / 2.0)));
                if z1 <= z0 {
                    continue;
                }
                let c = [p[0] + out[0] * (w.out + w.depth / 2.0), p[1] + out[1] * (w.out + w.depth / 2.0)];
                m.boxy(c, ax, width, w.depth, z0, z1, col);
            }
        }
    }
}

/// a triangle cut by the line where f = 0 into pieces each on one side (same winding)
fn split(v: [Pt; 3], f: &dyn Fn(Pt) -> f64) -> Vec<[Pt; 3]> {
    let s = [f(v[0]), f(v[1]), f(v[2])];
    if s.iter().all(|x| *x >= 0.0) || s.iter().all(|x| *x <= 0.0) {
        return vec![v];
    }
    // the lone vertex: the one whose side differs from both others
    let k = (0..3).find(|&i| s[i] * s[(i + 1) % 3] < 0.0 && s[i] * s[(i + 2) % 3] < 0.0).or_else(|| (0..3).find(|&i| s[i] != 0.0 && s[(i + 1) % 3] * s[i] <= 0.0 && s[(i + 2) % 3] * s[i] <= 0.0));
    let Some(k) = k else { return vec![v] };
    let (a, b, c) = (v[k], v[(k + 1) % 3], v[(k + 2) % 3]);
    let (sa, sb, sc) = (s[k], s[(k + 1) % 3], s[(k + 2) % 3]);
    let cut = |p: Pt, q: Pt, sp: f64, sq: f64| -> Pt {
        let u = sp / (sp - sq);
        [p[0] + (q[0] - p[0]) * u, p[1] + (q[1] - p[1]) * u]
    };
    // a vertex exactly on the line: two pieces
    if sb == 0.0 {
        let q = cut(a, c, sa, sc);
        return vec![[a, b, q], [q, b, c]];
    }
    if sc == 0.0 {
        let q = cut(a, b, sa, sb);
        return vec![[a, q, c], [q, b, c]];
    }
    let (p, q) = (cut(a, b, sa, sb), cut(a, c, sa, sc));
    vec![[a, p, q], [p, b, c], [p, c, q]]
}
