//! The map as triangles: ground layers, curbs and markings, buildings with walls, pitched or flat
//! roofs and doors, barriers with their gates, trees, shrubs, props, wires. Flat-shaded: each
//! triangle carries its own face normal.

use crate::cfg::{lin, pick, Cfg, Palette, RoofForm};
use crate::map::{polygons, signed_area, Building, Door, Map, Pt, Terrain};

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

/// walls from the base (lowered by `foot` to reach the lowest ground) up to the roof; a flat roof
/// at the eave, or the form the map states (defs/viewer.toml [building.roof_form]) rising from the
/// eave to the ridge over the footprint's bounding rectangle along roof_dir (gable walls rise with it)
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
    let form = pick(&cfg.building.roof_form, &b.roof);
    if !b.roof_faces.is_empty() {
        faces_roof(m, b, foot, wall, roof);
    }
    for poly in polygons(&b.rings).into_iter().filter(|_| b.roof_faces.is_empty()) {
        // a form drawn from faces with none stated has nothing to draw: flat
        if form.kind == "flat" || form.kind == "faces" || rise <= 0.0 {
            let top = b.eave + b.parapet;
            for ring in &poly {
                m.walls(open_ring(ring), b.base + foot, &|_| top, wall);
            }
            m.cap(&poly, &|_| b.eave, roof);
            if b.parapet > 0.0 {
                parapet(m, &poly, b.eave, top, cfg.building.parapet_thickness, wall);
            }
            continue;
        }
        let planes = Planes::of(b, form, &poly, cfg);
        // roof: the footprint (grown by the overhang where the form has eaves; past the walls the
        // planes keep falling), its triangles split wherever the planes meet so each piece is planar
        let grown = if form.eaves { grow(open_ring(poly[0]), cfg.building.overhang) } else { poly[0].clone() };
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
        let within = pieces.iter().flatten().filter(|p| crate::map::inside(&rings, **p));
        let top = walls.iter().flatten().chain(within).map(|p| planes.share(*p)).fold(f64::NEG_INFINITY, f64::max);
        let top = if top > 0.0 { top } else { 1.0 };
        let z = |p: Pt| b.eave + rise * planes.share(p) / top;
        for [a, c, e] in pieces {
            m.tri([a[0], a[1], z(a)], [c[0], c[1], z(c)], [e[0], e[1], z(e)], roof);
        }
        for pts in &walls {
            m.walls(pts, b.base + foot, &z, wall);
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

/// a roof the map states as measured faces: the walls up to the eave, each face on its plane (never
/// below the eave) and, under each face's edges, upright walls down to the eave: the steps between
/// faces and the gable ends (where a neighbouring face is as high they stay hidden under it)
fn faces_roof(m: &mut Mesh, b: &Building, foot: f64, wall: [f32; 3], roof: [f32; 3]) {
    for poly in polygons(&b.rings) {
        for ring in &poly {
            m.walls(open_ring(ring), b.base + foot, &|_| b.eave, wall);
        }
    }
    for f in &b.roof_faces {
        let z = |p: Pt| (f.plane[0] + f.plane[1] * p[0] + f.plane[2] * p[1]).max(b.eave);
        for poly in polygons(&f.rings) {
            m.cap(&poly, &z, roof);
            for ring in &poly {
                m.walls(open_ring(ring), b.eave, &z, wall);
            }
        }
    }
}

/// a parapet round a flat roof: its walls' inner faces (`thick` in from the outline, out from a
/// courtyard) and its top, from the roof at z0 to z1
fn parapet(m: &mut Mesh, poly: &[&Vec<Pt>], z0: f64, z1: f64, thick: f64, col: [f32; 3]) {
    for (k, ring) in poly.iter().enumerate() {
        let r = open_ring(ring);
        // in from the outline, out from a courtyard: into the roof either way
        let inner = grow(r, if k == 0 { -thick } else { thick });
        let mut back: Vec<Pt> = open_ring(&inner).to_vec();
        back.reverse();
        m.walls(&back, z0, &|_| z1, col);
        let outer = r.to_vec();
        m.cap(&[&outer, &inner], &|_| z1, col);
    }
}

/// a roof as planes: its height over the eave, as a share of the rise, is the lowest of them at
/// each point (never below `floor` where one is set). Every form is drawn so: a concave profile is
/// the lowest of its segments' lines, the slopes from each side the lowest of theirs. A courtyard
/// wide enough has the roof slope down to it as to the outer walls: there the profile is taken
/// over the distance out from the courtyard (from the nearest of its walls' lines, so from its
/// convex hull, and never less than none).
struct Planes {
    /// share = p[0] + p[1] x + p[2] y
    planes: Vec<[f64; 3]>,
    /// for each courtyard sloped to, its walls' distances out from it (m) as planes, and zero
    holes: Vec<Vec<[f64; 3]>>,
    /// the profile's lines [a, k] (share = a + k q; the profile is the lowest) and the metres per
    /// unit of q for slopes down to a courtyard
    lines: Vec<[f64; 2]>,
    ws: f64,
    floor: Option<f64>,
    tol: f64,
}

fn ev(c: [f64; 3], p: Pt) -> f64 {
    c[0] + c[1] * p[0] + c[2] * p[1]
}
fn diff(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

impl Planes {
    /// a form's planes over one polygon (outline and courtyards), from its outline's bounding
    /// rectangle along roof_dir
    fn of(b: &Building, form: &RoofForm, poly: &[&Vec<Pt>], cfg: &Cfg) -> Planes {
        let ring0 = open_ring(poly[0]);
        let l = (b.roof_dir[0].powi(2) + b.roof_dir[1].powi(2)).sqrt();
        let d = if l > 0.0 { [b.roof_dir[0] / l, b.roof_dir[1] / l] } else { [1.0, 0.0] };
        let n = [-d[1], d[0]];
        // across the ridge (t) and along it (s), and the rectangle's middle and half sizes on each
        let t = |p: Pt| p[0] * n[0] + p[1] * n[1];
        let s = |p: Pt| p[0] * d[0] + p[1] * d[1];
        let span = |f: &dyn Fn(Pt) -> f64| {
            let v: Vec<f64> = ring0.iter().map(|p| f(*p)).collect();
            let (a, c) = (v.iter().cloned().fold(f64::MAX, f64::min), v.iter().cloned().fold(f64::MIN, f64::max));
            ((a + c) / 2.0, ((c - a) / 2.0).max(f64::MIN_POSITIVE))
        };
        let ((tr, w), (sr, hl)) = (span(&t), span(&s));
        let lines: Vec<[f64; 2]> = form
            .half_profile()
            .windows(2)
            .map(|seg| {
                let ([q0, h0], [q1, h1]) = (seg[0], seg[1]);
                let k = (h1 - h0) / (q1 - q0);
                [h0 - k * q0, k]
            })
            .collect();
        let mut planes = vec![];
        // the profile over a measure of the way in, q = c + al (t - tr) + be (s - sr), raised by
        // `up`: one plane per segment
        let mut add = |c: f64, al: f64, be: f64, up: f64| {
            for [a, k] in &lines {
                let (c, al, be) = (a + up + k * c, k * al, k * be);
                planes.push([c - al * tr - be * sr, al * n[0] + be * d[0], al * n[1] + be * d[1]]);
            }
        };
        let mut floor = None;
        let mut holes = vec![];
        match form.kind.as_str() {
            "shed" => add(0.5, 0.0, -1.0 / (2.0 * hl), 0.0),
            "radial" => {
                // a pyramid of many sides standing in the ellipse in the rectangle (its corners on
                // the ellipse, so a round footprint's walls end level at the eave), never below
                // the eave (a dome on a square leaves the corners flat)
                let k = cfg.building.radial_sides;
                let inner = (std::f64::consts::PI / k as f64).cos();
                for i in 0..k {
                    let a = std::f64::consts::TAU * i as f64 / k as f64;
                    add(1.0, -a.cos() / (w * inner), -a.sin() / (hl * inner), 0.0);
                }
                floor = Some(0.0);
            }
            _ => {
                // from the side right of roof_dir to the ridge, and from the left
                let r = form.ridge;
                add(1.0 / (2.0 * r), 1.0 / (2.0 * w * r), 0.0, 0.0);
                add(1.0 / (2.0 * (1.0 - r)), -1.0 / (2.0 * w * (1.0 - r)), 0.0, 0.0);
                if form.hip_from < 1.0 {
                    // the ends, at the sides' pitch (steeper where the rectangle is shorter than
                    // wide, so the top still reaches the ridge), or rising to one apex
                    let e = if form.apex { hl } else { w.min(hl) };
                    add(hl / e, 0.0, -1.0 / e, form.hip_from);
                    add(hl / e, 0.0, 1.0 / e, form.hip_from);
                }
                // courtyards: each hull edge's distance out (away from the courtyard)
                for ring in &poly[1..] {
                    let r = open_ring(ring);
                    let area = signed_area(r).abs();
                    let per: f64 = (0..r.len()).map(|i| ((r[(i + 1) % r.len()][0] - r[i][0]).powi(2) + (r[(i + 1) % r.len()][1] - r[i][1]).powi(2)).sqrt()).sum();
                    if per <= 0.0 || 4.0 * area / per < cfg.building.courtyard_width {
                        continue;
                    }
                    let h = hull(r);
                    if h.len() < 3 {
                        continue;
                    }
                    let mut ds: Vec<[f64; 3]> = (0..h.len())
                        .map(|i| {
                            let (a, c) = (h[i], h[(i + 1) % h.len()]);
                            let l = ((c[0] - a[0]).powi(2) + (c[1] - a[1]).powi(2)).sqrt();
                            // the hull turns counter-clockwise: out is to the right
                            let o = [(c[1] - a[1]) / l, -(c[0] - a[0]) / l];
                            [-(o[0] * a[0] + o[1] * a[1]), o[0], o[1]]
                        })
                        .collect();
                    ds.push([0.0; 3]);
                    holes.push(ds);
                }
            }
        }
        let tol = cfg.building.plane_tolerance;
        Planes { planes: dedup(planes, tol), holes, lines, ws: w, floor, tol }
    }
    /// a courtyard wall's distance plane as the profile's planes
    fn over(&self, dist: [f64; 3]) -> impl Iterator<Item = [f64; 3]> + '_ {
        self.lines.iter().map(move |[a, k]| [a + k * dist[0] / self.ws, k * dist[1] / self.ws, k * dist[2] / self.ws])
    }
    fn share(&self, p: Pt) -> f64 {
        let mut v = self.planes.iter().map(|c| ev(*c, p)).fold(f64::INFINITY, f64::min);
        for h in &self.holes {
            let far = h.iter().map(|c| ev(*c, p)).fold(f64::NEG_INFINITY, f64::max);
            v = v.min(self.lines.iter().map(|[a, k]| a + k * far / self.ws).fold(f64::INFINITY, f64::min));
        }
        self.floor.map_or(v, |f| v.max(f))
    }
    /// a convex polygon cut where the nearest wall of each courtyard changes: each part with the
    /// planes that hold over it
    fn cells(&self, poly: Vec<Pt>) -> Vec<(Vec<Pt>, Vec<[f64; 3]>)> {
        let mut cells = vec![(poly, self.planes.clone())];
        for h in &self.holes {
            let mut next = vec![];
            for (poly, act) in cells {
                for de in h {
                    let mut z = poly.clone();
                    for df in h.iter().filter(|df| *df != de) {
                        z = clip2(&z, &|p| ev(diff(*de, *df), p));
                        if z.len() < 3 {
                            break;
                        }
                    }
                    if z.len() >= 3 {
                        let mut a = act.clone();
                        a.extend(self.over(*de));
                        next.push((z, dedup(a, self.tol)));
                    }
                }
            }
            cells = next;
        }
        cells
    }
    /// a triangle cut into pieces each on one plane (or on the floor): each plane's part of it is
    /// where it is no higher than any other
    fn pieces(&self, tri: [Pt; 3], out: &mut Vec<[Pt; 3]>) {
        for (cell, act) in self.cells(tri.to_vec()) {
            for (i, pi) in act.iter().enumerate() {
                let mut poly = cell.clone();
                for (_, pj) in act.iter().enumerate().filter(|(j, _)| *j != i) {
                    poly = clip2(&poly, &|p| ev(diff(*pj, *pi), p));
                    if poly.len() < 3 {
                        break;
                    }
                }
                let mut parts = vec![poly];
                if let Some(f) = self.floor {
                    let p = parts.pop().unwrap();
                    parts = vec![clip2(&p, &|q| ev(*pi, q) - f), clip2(&p, &|q| f - ev(*pi, q))];
                }
                for p in parts.iter().filter(|p| p.len() >= 3) {
                    out.extend((1..p.len() - 1).map(|k| [p[0], p[k], p[k + 1]]));
                }
            }
        }
    }
    /// the points strictly between a and c where the roof over the line a-c bends, in order
    fn edge(&self, a: Pt, c: Pt, out: &mut Vec<Pt>) {
        // where along a-c (0 to 1) a plane is no lower than zero, within [lo, hi]
        let keep = |g: [f64; 3], lo: &mut f64, hi: &mut f64| {
            let (g0, g1) = (ev(g, a), ev(g, c));
            if g0 == g1 {
                if g0 < 0.0 {
                    *hi = *lo - 1.0;
                }
            } else if g1 > g0 {
                *lo = lo.max(g0 / (g0 - g1));
            } else {
                *hi = hi.min(g0 / (g0 - g1));
            }
        };
        let mut cells = vec![(0.0f64, 1.0f64, self.planes.clone())];
        for h in &self.holes {
            let mut next = vec![];
            for (lo0, hi0, act) in &cells {
                for de in h {
                    let (mut lo, mut hi) = (*lo0, *hi0);
                    for df in h.iter().filter(|df| *df != de) {
                        keep(diff(*de, *df), &mut lo, &mut hi);
                    }
                    if lo < hi {
                        let mut a = act.clone();
                        a.extend(self.over(*de));
                        next.push((lo, hi, dedup(a, self.tol)));
                    }
                }
            }
            cells = next;
        }
        let mut us: Vec<f64> = vec![];
        for (lo0, hi0, act) in &cells {
            us.extend([*lo0, *hi0]);
            for (i, pi) in act.iter().enumerate() {
                let (mut lo, mut hi) = (*lo0, *hi0);
                for (_, pj) in act.iter().enumerate().filter(|(j, _)| *j != i) {
                    keep(diff(*pj, *pi), &mut lo, &mut hi);
                }
                if lo >= hi {
                    continue;
                }
                us.extend([lo, hi]);
                if let Some(f) = self.floor {
                    let (fa, fc) = (ev(*pi, a) - f, ev(*pi, c) - f);
                    if fa != fc {
                        us.push((fa / (fa - fc)).clamp(lo, hi));
                    }
                }
            }
        }
        us.retain(|u| *u > self.tol && *u < 1.0 - self.tol);
        us.sort_by(|x, y| x.total_cmp(y));
        us.dedup_by(|x, y| (*x - *y).abs() <= self.tol);
        out.extend(us.iter().map(|u| [a[0] + (c[0] - a[0]) * u, a[1] + (c[1] - a[1]) * u]));
    }
}

/// planes without any equal (within tol) to an earlier one
fn dedup(planes: Vec<[f64; 3]>, tol: f64) -> Vec<[f64; 3]> {
    let mut kept: Vec<[f64; 3]> = vec![];
    for p in planes {
        if !kept.iter().any(|k| (0..3).all(|c| (k[c] - p[c]).abs() <= tol)) {
            kept.push(p);
        }
    }
    kept
}

/// a ring's convex hull, counter-clockwise (monotone chain)
fn hull(r: &[Pt]) -> Vec<Pt> {
    let mut p = r.to_vec();
    p.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    p.dedup();
    let turn = |o: Pt, a: Pt, b: Pt| (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0]);
    let mut h: Vec<Pt> = vec![];
    for pass in 0..2 {
        let start = h.len();
        let pts: Vec<Pt> = if pass == 0 { p.clone() } else { p.iter().rev().cloned().collect() };
        for q in pts {
            while h.len() >= start + 2 && turn(h[h.len() - 2], h[h.len() - 1], q) <= 0.0 {
                h.pop();
            }
            h.push(q);
        }
        h.pop();
    }
    h
}

/// the part of a convex polygon where f >= 0
fn clip2(poly: &[Pt], f: &dyn Fn(Pt) -> f64) -> Vec<Pt> {
    let mut out = vec![];
    for k in 0..poly.len() {
        let (p, q) = (poly[k], poly[(k + 1) % poly.len()]);
        let (fp, fq) = (f(p), f(q));
        if fp >= 0.0 {
            out.push(p);
        }
        if (fp >= 0.0) != (fq >= 0.0) {
            let u = fp / (fp - fq);
            out.push([p[0] + (q[0] - p[0]) * u, p[1] + (q[1] - p[1]) * u]);
        }
    }
    out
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

/// windows on every facade (a run of wall turning gently) of every ring, outlines and courtyards
/// alike, each facing away from the building's floor: each storey a row, the run cut into equal
/// bays no narrower than `bay`, a window centred in each; none on a wall another building (or
/// another part of this one) stands against at the window's height (tested just outside it, at the
/// window's head), none where a door is. The
/// ground storey of a run holding a shop door is shop windows along its length instead.
fn windows(m: &mut Mesh, b: &Building, cfg: &Cfg, other: &dyn Fn(Pt, f64) -> bool) {
    let w = &cfg.building.window;
    let sh = &cfg.building.shop;
    let levels = b.levels.round().max(1.0);
    let storey = (b.eave - b.base) / levels;
    if storey <= 0.0 {
        return;
    }
    let (col, shop_col) = (lin(w.colour), lin(sh.window));
    for poly in polygons(&b.rings) {
        for (h, ring) in poly.iter().enumerate() {
            let r = open_ring(ring);
            let n = r.len();
            if n < 2 {
                continue;
            }
            // outward: right of the edges of an outline turning counter-clockwise, and of a
            // courtyard's ring turning clockwise
            let out_sign = if (signed_area(r) >= 0.0) == (h == 0) { 1.0 } else { -1.0 };
            // facades: runs of edges turning less than `run_turn` at each corner (a curved wall is one)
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
                // the point a distance along the run, its edge's direction and the outward normal
                let point = |mut along: f64| {
                    for &e in &edges {
                        let (ax, l) = dir(e);
                        if along <= l || e == *edges.last().unwrap() {
                            let (a, t0) = (r[e % n], along.min(l));
                            return ([a[0] + ax[0] * t0, a[1] + ax[1] * t0], ax, [ax[1] * out_sign, -ax[0] * out_sign]);
                        }
                        along -= l;
                    }
                    (r[s0 % n], [0.0, 0.0], [0.0, 0.0])
                };
                let on_run = |d: &crate::map::Door| edges.iter().any(|&e| seg_dist(d.p, r[e % n], r[(e + 1) % n]) < w.party_test);
                let shopfront = b.doors.iter().any(|d| d.kind == "shop" && on_run(d));
                // a row: bays at least `bay_min` wide, windows `width(bay)` wide, from sill to head
                // over the floor of each storey in `ls`
                let mut row = |bay_min: f64, width: &dyn Fn(f64) -> f64, ls: std::ops::Range<usize>, sill: f64, head: f64, colour: [f32; 3]| {
                    let n_bays = (len / bay_min).floor();
                    if n_bays < 1.0 {
                        return;
                    }
                    let bay = len / n_bays;
                    let width = width(bay);
                    for q in 0..n_bays as usize {
                        let (p, ax, out) = point((q as f64 + 0.5) * bay);
                        let party = [p[0] + out[0] * w.party_test, p[1] + out[1] * w.party_test];
                        // a door on the wall here: near the window's line, overlapping its span (a
                        // shop door with the shop windows drawn beside it)
                        let door_here = |d: &crate::map::Door| {
                            let (dx, dy) = (d.p[0] - p[0], d.p[1] - p[1]);
                            let (t, off) = (dx * ax[0] + dy * ax[1], (dx * out[0] + dy * out[1]).abs());
                            let beside = if d.kind == "shop" { sh.window_width } else { 0.0 };
                            off < w.party_test && t.abs() < d.width / 2.0 + beside + width / 2.0 + w.door_clear
                        };
                        for l in ls.clone() {
                            if l == 0 && b.doors.iter().any(door_here) {
                                continue;
                            }
                            let floor = b.base + l as f64 * storey;
                            let (z0, z1) = (floor + sill.min(storey * w.max_share), floor + head.min(storey * (1.0 - (1.0 - w.max_share) / 2.0)));
                            if z1 <= z0 || other(party, z1) {
                                continue;
                            }
                            let c = [p[0] + out[0] * (w.out + w.depth / 2.0), p[1] + out[1] * (w.out + w.depth / 2.0)];
                            m.boxy(c, ax, width, w.depth, z0, z1, colour);
                        }
                    }
                };
                let first = if shopfront { 1 } else { 0 };
                row(w.bay, &|bay| w.width.min(bay * w.max_share), first..levels as usize, w.sill, w.head, col);
                if shopfront {
                    row(sh.window_width + sh.pier, &|bay| bay - sh.pier, 0..1, sh.sill, sh.head, shop_col);
                }
            }
        }
    }
}

/// distance from a point to a segment
fn seg_dist(p: Pt, a: Pt, c: Pt) -> f64 {
    let d = [c[0] - a[0], c[1] - a[1]];
    let l2 = d[0] * d[0] + d[1] * d[1];
    let u = if l2 > 0.0 { (((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / l2).clamp(0.0, 1.0) } else { 0.0 };
    ((p[0] - a[0] - d[0] * u).powi(2) + (p[1] - a[1] - d[1] * u).powi(2)).sqrt()
}

/// a building drawn as its mapped parts (its own outline is not drawn): each part through the same
/// wall, roof-form and window routines as a building, its walls reaching the lowest ground only when
/// it stands on the ground; each door on the ground-standing part whose wall is nearest it; no window
/// where another part stands against the wall at its height
fn parts(m: &mut Mesh, b: &Building, cfg: &Cfg, foot: f64, other: &dyn Fn(Pt) -> bool) {
    let ring_dist = |p: Pt, rings: &[Vec<Pt>]| rings.iter().flat_map(|r| r.windows(2)).map(|s| seg_dist(p, s[0], s[1])).fold(f64::INFINITY, f64::min);
    let grounded = |k: usize| b.parts[k].base <= b.base;
    let door_of: Vec<Option<usize>> = b.doors.iter().map(|d| (0..b.parts.len()).filter(|&k| grounded(k)).min_by(|&x, &y| ring_dist(d.p, &b.parts[x].rings).total_cmp(&ring_dist(d.p, &b.parts[y].rings)))).collect();
    for (k, pt) in b.parts.iter().enumerate() {
        let doors: Vec<Door> = b.doors.iter().zip(&door_of).filter(|(_, o)| **o == Some(k)).map(|(d, _)| Door { p: d.p, dir: d.dir, width: d.width, height: d.height, kind: d.kind.clone() }).collect();
        let pb = Building {
            rings: pt.rings.clone(),
            base: pt.base,
            eave: pt.eave,
            ridge: pt.ridge,
            levels: pt.levels,
            roof: pt.roof.clone(),
            roof_dir: pt.roof_dir,
            roof_material: pt.roof_material.clone(),
            roof_colour: pt.roof_colour.clone(),
            wall_material: pt.wall_material.clone(),
            wall_colour: pt.wall_colour.clone(),
            shop: b.shop && !doors.is_empty(),
            doors,
            parts: vec![],
            roof_faces: vec![],
            parapet: 0.0,
        };
        building(m, &pb, cfg, if grounded(k) { foot } else { 0.0 });
        // another part against this one's wall at a window's height (its floor below the window's
        // head, its eave above the storey's floor), or another polygon of this part
        let beside = |p: Pt, z: f64| {
            crate::map::inside(&pt.rings, p) || b.parts.iter().enumerate().any(|(j, o)| j != k && o.base < z && o.eave > z - cfg.building.window.head && crate::map::inside(&o.rings, p))
        };
        windows(m, &pb, cfg, &|p, z| other(p) || beside(p, z));
    }
}
