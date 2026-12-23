use crate::coherence::Check;
use anyhow::Result;
use map::claims::matches;
use map::game::GameLayer;
use map::schema::{Bridge, Map, Pt};
use render_kit::{Grid, Mesh, Piece};
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap};

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields, default)]
pub struct Stage3Def {
    pub sleeper_tilt_max_m: f64,
    pub dem_step_max_m: f64,
    pub dem_step_warn_m: f64,
    pub retaining_wall_reach_m: f64,
    pub surface_lift_tol_m: f64,
    pub curb_surface_tol_m: f64,
    pub den_max_slope: f64,
    pub den_float_tol_m: f64,
    pub den_footprint_drop_max_m: f64,
    pub street_min_len_m: f64,
    pub lamp_reach_m: f64,
    pub marking_reach_m: f64,
    pub marking_min_share: f64,
}

impl Default for Stage3Def {
    fn default() -> Self {
        Stage3Def {
            sleeper_tilt_max_m: 0.08,
            dem_step_max_m: 1.5,
            dem_step_warn_m: 1.0,
            retaining_wall_reach_m: 3.5,
            surface_lift_tol_m: 0.035,
            curb_surface_tol_m: 0.045,
            den_max_slope: 0.55,
            den_float_tol_m: 0.25,
            den_footprint_drop_max_m: 0.35,
            street_min_len_m: 20.0,
            lamp_reach_m: 45.0,
            marking_reach_m: 2.0,
            marking_min_share: 0.35,
        }
    }
}

#[derive(Deserialize)]
struct BridgesDef {
    thickness: f64,
}

#[derive(Deserialize)]
struct RailsDef {
    sleeper: [f64; 4],
}

#[derive(Deserialize)]
struct VerifyOnlyStage3 {
    #[serde(default)]
    stage3: Stage3Def,
}

pub struct BuiltStage3 {
    pub ground_pieces: Vec<Piece>,
    pub building_pieces: Vec<Piece>,
    pub building_err: Option<String>,
    pub thing_pieces: Vec<Piece>,
    pub grid: Option<Grid>,
}

pub fn grid_from_map(map: &Map) -> Option<Grid> {
    map.terrain.as_ref().map(|t| Grid {
        cell: t.cell,
        x0: t.x0,
        y0: t.y0,
        nx: t.nx,
        ny: t.ny,
        z: std::sync::Arc::from(t.z.as_slice()),
    })
}

impl BuiltStage3 {
    pub fn build(map: &Map) -> Result<Self> {
        let grid = grid_from_map(map);
        let g = grid.as_ref();
        map::paths::record_path(
            "stage3",
            if map.terrain.is_some() { "terrain_grid" } else { "flat_ground" },
            map.terrain.is_none().then_some("missing_terrain"),
        );
        let (ground_res, building_res, thing_res) = std::thread::scope(|s| {
            let tg = s.spawn(|| render_ground::pieces(map, g));
            let tb = s.spawn(|| render_buildings::pieces(map, g));
            let tt = s.spawn(|| render_things::pieces(map, g));
            (
                tg.join().unwrap_or_else(|_| Err(anyhow::anyhow!("render_ground panicked"))),
                tb.join().unwrap_or_else(|_| Err(anyhow::anyhow!("render_buildings panicked"))),
                tt.join().unwrap_or_else(|_| Err(anyhow::anyhow!("render_things panicked"))),
            )
        });
        let ground_pieces = ground_res?;
        let (building_pieces, building_err) = match building_res {
            Ok(p) => {
                map::paths::record_path("stage3", "buildings_mesh", None);
                (p, None)
            }
            Err(e) => {
                let msg = format!("{e:#}");
                map::paths::record_path("stage3", "buildings_mesh", Some(msg.as_str()));
                (Vec::new(), Some(msg))
            }
        };
        let thing_pieces = thing_res?;
        map::paths::record_path("stage3", "stage3_mesh_build", None);
        Ok(BuiltStage3 { ground_pieces, building_pieces, building_err, thing_pieces, grid })
    }
}

pub fn check_map(map: &Map, game: Option<&GameLayer>) -> Result<Vec<Check>> {
    let d = map::defs::load::<VerifyOnlyStage3>("verify")?.stage3;
    let built = BuiltStage3::build(map)?;
    check_with_built(map, game, &built, &d)
}

pub fn check_with_built(map: &Map, game: Option<&GameLayer>, built: &BuiltStage3, d: &Stage3Def) -> Result<Vec<Check>> {
    map::paths::record_path("stage3", "stage3_checks", None);
    let mut out = vec![
        bridge_undersides(map, built)?,
        railway_sleepers(map, built, d)?,
        dem_terrain_spikes(map, built, d),
        surface_curb_lift_agreement(map, built, d),
        game_dens_slope_and_grounding(game, built, d),
        solid_interior_ceilings(map, built),
        no_coplanar_wall_zfighting(built),
        stream_bed_grounding(map, built),
        non_floating_steep_barriers(map, built),
    ];
    out.extend(street_markings_and_lighting(map, built, d));
    if let Some(err) = &built.building_err {
        let mut c = Check::new("render_buildings builds all map buildings", "hard: render_buildings::pieces succeeds on map".into());
        c.tested = map.buildings.len().max(1);
        c.failed.push(err.clone());
        out.push(c);
    }
    Ok(out)
}

fn seg_dist(p: Pt, a: Pt, b: Pt) -> f64 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let l2 = dx * dx + dy * dy;
    let t = if l2 > 0.0 { (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
    (p[0] - a[0] - t * dx).hypot(p[1] - a[1] - t * dy)
}

fn line_dist(p: Pt, line: &[Pt]) -> f64 {
    if line.len() == 1 {
        return (p[0] - line[0][0]).hypot(p[1] - line[0][1]);
    }
    line.windows(2).map(|w| seg_dist(p, w[0], w[1])).fold(f64::INFINITY, f64::min)
}

fn inside_rings(rings: &[Vec<Pt>], p: Pt) -> bool {
    let mut inside = false;
    for r in rings {
        for (a, b) in r.iter().zip(r.iter().cycle().skip(1)) {
            if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < a[0] + (p[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0]) {
                inside = !inside;
            }
        }
    }
    inside
}

fn tri_geom_normal(a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> [f64; 3] {
    let ab = [b[0] as f64 - a[0] as f64, b[1] as f64 - a[1] as f64, b[2] as f64 - a[2] as f64];
    let ac = [c[0] as f64 - a[0] as f64, c[1] as f64 - a[1] as f64, c[2] as f64 - a[2] as f64];
    let n = [ab[1] * ac[2] - ab[2] * ac[1], ab[2] * ac[0] - ab[0] * ac[2], ab[0] * ac[1] - ab[1] * ac[0]];
    let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    if l > 1e-12 { [n[0] / l, n[1] / l, n[2] / l] } else { [0.0, 0.0, 0.0] }
}

fn bridge_deck_at(br: &Bridge, grid: Option<&Grid>, p: Pt) -> f64 {
    render_ground::bridge_deck_z(br, grid, p)
}

fn bridge_undersides(map: &Map, built: &BuiltStage3) -> Result<Check> {
    let bd: BridgesDef = map::defs::load("render/bridges")?;
    let mut k = Check::new(
        "stage3: bridge undersides face downward",
        "hard: raised bridge deck bottom faces in render_ground have n.z < 0 (never backface-culled from below)".into(),
    );
    let raised: Vec<(usize, &Bridge)> = map.bridges.iter().enumerate().filter(|(_, b)| b.line.len() >= 2 && b.deck.len() == b.line.len() && !b.rings.is_empty()).collect();
    if raised.is_empty() {
        k.info.push("no raised bridges in map".into());
        return Ok(k);
    }
    let bridge_mesh = built.ground_pieces.iter().find(|p| p.material == "bridge").map(|p| &p.mesh);
    let Some(mesh) = bridge_mesh else {
        k.tested = raised.len();
        k.failed.push("render_ground produced no bridge mesh despite raised bridges".into());
        return Ok(k);
    };
    for (bi, br) in raised {
        k.tested += 1;
        let mut inverted = 0usize;
        let mut downward = 0usize;
        for (ps, ns) in mesh.positions.chunks_exact(3).zip(mesh.normals.chunks_exact(3)) {
            let cx = (ps[0][0] + ps[1][0] + ps[2][0]) as f64 / 3.0;
            let cy = (ps[0][1] + ps[1][1] + ps[2][1]) as f64 / 3.0;
            if !inside_rings(&br.rings, [cx, cy]) && !ps.iter().any(|p| inside_rings(&br.rings, [p[0] as f64, p[1] as f64])) {
                continue;
            }
            let is_bot = ps.iter().all(|p| {
                let top_z = bridge_deck_at(br, built.grid.as_ref(), [p[0] as f64, p[1] as f64]);
                let bot_z = top_z - bd.thickness;
                (p[2] as f64 - bot_z).abs() < 0.20
            });
            if is_bot {
                let gn = tri_geom_normal(ps[0], ps[1], ps[2]);
                let vnz = (ns[0][2] + ns[1][2] + ns[2][2]) as f64 / 3.0;
                if gn[2] > 0.0 || vnz > 0.0 {
                    inverted += 1;
                } else if gn[2] < -0.5 && vnz < -0.5 {
                    downward += 1;
                }
            }
        }
        if inverted > 0 || downward == 0 {
            let loc = br.line.first().map_or_else(String::new, |p| format!("({:.0}, {:.0})", p[0], p[1]));
            k.failed.push(format!("bridge {bi} ({}) at {loc}: {inverted} upward-facing underside tris (n.z > 0), {downward} downward", br.kind));
        }
    }
    Ok(k)
}

struct DisjointSet {
    parent: Vec<usize>,
}

impl DisjointSet {
    fn new(n: usize) -> Self {
        DisjointSet { parent: (0..n).collect() }
    }
    fn find(&mut self, mut x: usize) -> usize {
        while self.parent[x] != x {
            self.parent[x] = self.parent[self.parent[x]];
            x = self.parent[x];
        }
        x
    }
    fn union(&mut self, a: usize, b: usize) {
        let ra = self.find(a);
        let rb = self.find(b);
        if ra != rb {
            self.parent[rb] = ra;
        }
    }
}

fn railway_sleepers(map: &Map, built: &BuiltStage3, d: &Stage3Def) -> Result<Check> {
    let rd: RailsDef = map::defs::load("render/rails")?;
    let sd = rd.sleeper[2];
    let mut k = Check::new(
        "stage3: railway sleepers horizontal",
        format!("hard: non-street sleeper end-to-end height delta > {:.2} m or vertical top face", d.sleeper_tilt_max_m),
    );
    let non_street_rails = map.rails.iter().filter(|r| !r.in_street && r.line.len() >= 2).count();
    let Some(mesh) = built.ground_pieces.iter().find(|p| p.material == "sleeper").map(|p| &p.mesh) else {
        if non_street_rails > 0 {
            k.tested = non_street_rails;
            k.failed.push(format!("{non_street_rails} non-street rails produced zero sleeper mesh triangles"));
        } else {
            k.info.push("no ballasted rails in map".into());
        }
        return Ok(k);
    };
    let n_tris = mesh.positions.len() / 3;
    if n_tris == 0 {
        return Ok(k);
    }
    let mut dsu = DisjointSet::new(n_tris);
    let mut v_owner: HashMap<(i64, i64, i64), usize> = HashMap::with_capacity(n_tris * 2);
    for (ti, ps) in mesh.positions.chunks_exact(3).enumerate() {
        for p in ps {
            let key = ((p[0] * 100.0).round() as i64, (p[1] * 100.0).round() as i64, (p[2] * 100.0).round() as i64);
            if let Some(&first) = v_owner.get(&key) {
                dsu.union(first, ti);
            } else {
                v_owner.insert(key, ti);
            }
        }
    }
    struct Comp {
        min_z: f64,
        max_z: f64,
        top_min_z: f64,
        top_max_z: f64,
        top_tris: usize,
        cx: f64,
        cy: f64,
        tris: usize,
    }
    let mut comps: BTreeMap<usize, Comp> = BTreeMap::new();
    for (ti, ps) in mesh.positions.chunks_exact(3).enumerate() {
        let root = dsu.find(ti);
        let gn = tri_geom_normal(ps[0], ps[1], ps[2]);
        let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
        let (mut sx, mut sy) = (0.0, 0.0);
        for p in ps {
            lo = lo.min(p[2] as f64);
            hi = hi.max(p[2] as f64);
            sx += p[0] as f64;
            sy += p[1] as f64;
        }
        let e = comps.entry(root).or_insert(Comp {
            min_z: f64::INFINITY,
            max_z: f64::NEG_INFINITY,
            top_min_z: f64::INFINITY,
            top_max_z: f64::NEG_INFINITY,
            top_tris: 0,
            cx: 0.0,
            cy: 0.0,
            tris: 0,
        });
        e.min_z = e.min_z.min(lo);
        e.max_z = e.max_z.max(hi);
        e.cx += sx / 3.0;
        e.cy += sy / 3.0;
        e.tris += 1;
        if gn[2] > 0.25 {
            e.top_min_z = e.top_min_z.min(lo);
            e.top_max_z = e.top_max_z.max(hi);
            e.top_tris += 1;
        }
    }
    let mut max_delta = 0.0f64;
    for c in comps.values() {
        k.tested += 1;
        let delta = if c.top_tris > 0 {
            c.top_max_z - c.top_min_z
        } else {
            (c.max_z - c.min_z - sd).max(0.0) + 1.0
        };
        max_delta = max_delta.max(delta);
        if c.top_tris == 0 || delta > d.sleeper_tilt_max_m {
            let cx = c.cx / c.tris as f64;
            let cy = c.cy / c.tris as f64;
            k.failed.push(format!("sleeper at ({cx:.0}, {cy:.0}): height delta {delta:.2} m (top_tris={})", c.top_tris));
        }
    }
    k.info.push(format!("sleepers: {}, max height delta: {max_delta:.3} m", comps.len()));
    Ok(k)
}

fn dem_terrain_spikes(map: &Map, built: &BuiltStage3, d: &Stage3Def) -> Check {
    let mut k = Check::new(
        "stage3: DEM terrain free of unpinned spikes",
        format!("hard: adjacent cell step > {:.2} m outside pinned retaining walls; soft: > {:.2} m", d.dem_step_max_m, d.dem_step_warn_m),
    );
    let Some(tr) = &map.terrain else {
        k.info.push("no terrain in map".into());
        return k;
    };
    let half = map.meta.half_size;
    let walls: Vec<&[Pt]> = map
        .barriers
        .iter()
        .filter(|b| matches(Some(&b.kind), "wall|retaining_wall|city_wall") && b.line.len() >= 2)
        .map(|b| b.line.as_slice())
        .collect();
    let pinned = |p: Pt| -> bool {
        walls.iter().any(|l| line_dist(p, l) <= d.retaining_wall_reach_m)
            || map.underpasses.iter().any(|u| seg_dist(p, u.a, u.b) <= u.half_width + d.retaining_wall_reach_m)
            || map.tunnels.iter().any(|t| line_dist(p, &t.line) <= t.width * 0.5 + d.retaining_wall_reach_m)
    };
    let z = |i: usize, j: usize| tr.z[j * tr.nx + i] as f64;
    let mut max_step = 0.0f64;
    let mut max_mesh_step = 0.0f64;
    for j in 0..tr.ny {
        let y = tr.y0 + j as f64 * tr.cell;
        for i in 0..tr.nx {
            let x = tr.x0 + i as f64 * tr.cell;
            let nbs = [(i + 1 < tr.nx).then_some((i + 1, j)), (j + 1 < tr.ny).then_some((i, j + 1))];
            for nb in nbs.into_iter().flatten() {
                let mx = 0.5 * (x + tr.x0 + nb.0 as f64 * tr.cell);
                let my = 0.5 * (y + tr.y0 + nb.1 as f64 * tr.cell);
                if mx.abs() > half || my.abs() > half {
                    continue;
                }
                k.tested += 1;
                if pinned([mx, my]) {
                    continue;
                }
                let step = (z(i, j) - z(nb.0, nb.1)).abs();
                max_step = max_step.max(step);
                if step > d.dem_step_max_m {
                    k.failed.push(format!("DEM cell step {step:.2} m at ({mx:.0}, {my:.0})"));
                } else if step > d.dem_step_warn_m {
                    k.flagged.push(format!("DEM cell step {step:.2} m at ({mx:.0}, {my:.0})"));
                }
            }
        }
    }
    if let Some(gm) = built.ground_pieces.iter().find(|p| p.material == "ground").map(|p| &p.mesh) {
        for ps in gm.positions.chunks_exact(3) {
            let cx = (ps[0][0] + ps[1][0] + ps[2][0]) as f64 / 3.0;
            let cy = (ps[0][1] + ps[1][1] + ps[2][1]) as f64 / 3.0;
            if cx.abs() > half || cy.abs() > half || pinned([cx, cy]) {
                continue;
            }
            let lo = ps[0][2].min(ps[1][2]).min(ps[2][2]) as f64;
            let hi = ps[0][2].max(ps[1][2]).max(ps[2][2]) as f64;
            max_mesh_step = max_mesh_step.max(hi - lo);
        }
    }
    k.info.push(format!("max_adj_step={max_step:.2} m, max_ground_tri_dz={max_mesh_step:.2} m"));
    k
}

struct TriGrid {
    cell: f64,
    buckets: HashMap<(i64, i64), Vec<[f64; 9]>>,
}

impl TriGrid {
    fn from_meshes<'a>(meshes: impl Iterator<Item = &'a Mesh>, cell: f64, bound: f64) -> Self {
        let mut buckets: HashMap<(i64, i64), Vec<[f64; 9]>> = HashMap::new();
        let cmin = (-bound / cell).floor() as i64;
        let cmax = (bound / cell).floor() as i64;
        for m in meshes {
            for ps in m.positions.chunks_exact(3) {
                let tri = [
                    ps[0][0] as f64, ps[0][1] as f64, ps[0][2] as f64,
                    ps[1][0] as f64, ps[1][1] as f64, ps[1][2] as f64,
                    ps[2][0] as f64, ps[2][1] as f64, ps[2][2] as f64,
                ];
                let x0 = (tri[0].min(tri[3]).min(tri[6]) / cell).floor() as i64;
                let x1 = (tri[0].max(tri[3]).max(tri[6]) / cell).floor() as i64;
                let y0 = (tri[1].min(tri[4]).min(tri[7]) / cell).floor() as i64;
                let y1 = (tri[1].max(tri[4]).max(tri[7]) / cell).floor() as i64;
                if x1 < cmin || x0 > cmax || y1 < cmin || y0 > cmax {
                    continue;
                }
                for gy in y0.max(cmin)..=y1.min(cmax) {
                    for gx in x0.max(cmin)..=x1.min(cmax) {
                        buckets.entry((gx, gy)).or_default().push(tri);
                    }
                }
            }
        }
        TriGrid { cell, buckets }
    }

    fn max_z_at(&self, p: Pt) -> Option<f64> {
        let key = ((p[0] / self.cell).floor() as i64, (p[1] / self.cell).floor() as i64);
        let tris = self.buckets.get(&key)?;
        let mut best: Option<f64> = None;
        for t in tris {
            if let Some(z) = tri_z_at(t, p) {
                best = Some(best.map_or(z, |b| b.max(z)));
            }
        }
        best
    }

    fn min_z_at(&self, p: Pt) -> Option<f64> {
        let key = ((p[0] / self.cell).floor() as i64, (p[1] / self.cell).floor() as i64);
        let tris = self.buckets.get(&key)?;
        let mut best: Option<f64> = None;
        for t in tris {
            if let Some(z) = tri_z_at(t, p) {
                best = Some(best.map_or(z, |b| b.min(z)));
            }
        }
        best
    }

    fn min_vertex_z_near(&self, p: Pt, r: f64) -> Option<f64> {
        let x0 = ((p[0] - r) / self.cell).floor() as i64;
        let x1 = ((p[0] + r) / self.cell).floor() as i64;
        let y0 = ((p[1] - r) / self.cell).floor() as i64;
        let y1 = ((p[1] + r) / self.cell).floor() as i64;
        let mut best: Option<f64> = None;
        for gy in y0..=y1 {
            for gx in x0..=x1 {
                let Some(tris) = self.buckets.get(&(gx, gy)) else {
                    continue;
                };
                for t in tris {
                    let tx0 = t[0].min(t[3]).min(t[6]);
                    let tx1 = t[0].max(t[3]).max(t[6]);
                    let ty0 = t[1].min(t[4]).min(t[7]);
                    let ty1 = t[1].max(t[4]).max(t[7]);
                    if tx1 < p[0] - r || tx0 > p[0] + r || ty1 < p[1] - r || ty0 > p[1] + r {
                        continue;
                    }
                    let tz = t[2].min(t[5]).min(t[8]);
                    best = Some(best.map_or(tz, |b| b.min(tz)));
                }
            }
        }
        best
    }
}

fn tri_z_at(t: &[f64; 9], p: Pt) -> Option<f64> {
    let (ax, ay, az) = (t[0], t[1], t[2]);
    let (bx, by, bz) = (t[3], t[4], t[5]);
    let (cx, cy, cz) = (t[6], t[7], t[8]);
    let det = (by - cy) * (ax - cx) + (cx - bx) * (ay - cy);
    if det.abs() < 1e-10 {
        return None;
    }
    let w0 = ((by - cy) * (p[0] - cx) + (cx - bx) * (p[1] - cy)) / det;
    let w1 = ((cy - ay) * (p[0] - cx) + (ax - cx) * (p[1] - cy)) / det;
    let w2 = 1.0 - w0 - w1;
    let eps = -1e-4;
    if w0 >= eps && w1 >= eps && w2 >= eps {
        Some(w0 * az + w1 * bz + w2 * cz)
    } else {
        None
    }
}

fn ring_sample(rings: &[Vec<Pt>]) -> Option<Pt> {
    let r = rings.first()?;
    if r.len() < 3 {
        return None;
    }
    let n = if r.first() == r.last() { r.len() - 1 } else { r.len() };
    if n < 3 {
        return None;
    }
    let c = r[..n].iter().fold([0.0, 0.0], |a, p| [a[0] + p[0] / n as f64, a[1] + p[1] / n as f64]);
    if inside_rings(rings, c) {
        return Some(c);
    }
    for i in 0..n {
        let a = r[i];
        let b = r[(i + 1) % n];
        let m = [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5];
        let u = [b[0] - a[0], b[1] - a[1]];
        let l = u[0].hypot(u[1]);
        if l < 0.2 {
            continue;
        }
        for s in [-0.35, 0.35] {
            let cand = [m[0] - u[1] / l * s, m[1] + u[0] / l * s];
            if inside_rings(rings, cand) {
                return Some(cand);
            }
        }
    }
    None
}

fn is_surface_mat(m: &str) -> bool {
    matches!(m, "asphalt" | "paving" | "concrete" | "sidewalk" | "sett" | "gravel" | "soil" | "mulch" | "litter" | "grass" | "water" | "water/pool" | "water/stream" | "deck" | "track")
}

fn surface_curb_lift_agreement(map: &Map, built: &BuiltStage3, d: &Stage3Def) -> Check {
    let mut k = Check::new(
        "stage3: Surface.lift agrees with render_ground mesh and curbs",
        format!("hard: raised Surface.lift vs render_ground mesh lift > {:.3} m or raised curb vs sidewalk mesh > {:.3} m", d.surface_lift_tol_m, d.curb_surface_tol_m),
    );
    let half = map.meta.half_size;
    let bound = half + 16.0;
    let surf_grid = TriGrid::from_meshes(built.ground_pieces.iter().filter(|p| is_surface_mat(&p.material)).map(|p| &p.mesh), 8.0, bound);
    let curb_grid = TriGrid::from_meshes(built.ground_pieces.iter().filter(|p| p.material == "curb").map(|p| &p.mesh), 8.0, bound);
    let sidewalk_grid = TriGrid::from_meshes(built.ground_pieces.iter().filter(|p| matches!(p.material.as_str(), "sidewalk" | "concrete" | "paving")).map(|p| &p.mesh), 8.0, bound);
    let ground_at = |p: Pt| built.grid.as_ref().map_or(0.0, |g| g.at(p));

    let mut checked_lift = 0usize;
    let mut max_lift_err = 0.0f64;
    for (si, s) in map.surfaces.iter().enumerate() {
        if s.lift <= 0.02 || s.rings.is_empty() {
            continue;
        }
        let Some(p) = ring_sample(&s.rings) else { continue };
        if p[0].abs() >= half - 1.0 || p[1].abs() >= half - 1.0 {
            continue;
        }
        if map.buildings.iter().any(|b| inside_rings(&b.rings, p))
            || map.bridges.iter().any(|br| inside_rings(&br.rings, p))
            || map.surfaces.iter().enumerate().any(|(oi, o)| oi != si && o.lift > s.lift + d.surface_lift_tol_m && inside_rings(&o.rings, p))
        {
            continue;
        }
        let Some(mesh_z) = surf_grid.max_z_at(p) else { continue };
        k.tested += 1;
        checked_lift += 1;
        let mesh_lift = mesh_z - ground_at(p);
        let expected = render_ground::surface_cap_z(&s.kind, s.lift);
        let diff = (mesh_lift - expected).abs();
        max_lift_err = max_lift_err.max(diff);
        if diff > d.surface_lift_tol_m {
            k.failed.push(format!("{} surface {si} at ({:.0}, {:.0}): expected lift {:.3} m vs render_ground mesh lift {:.3} m", s.kind, p[0], p[1], expected, mesh_lift));
        }
    }

    let mut checked_curbs = 0usize;
    let mut max_curb_gap = 0.0f64;
    for (ci, c) in map.curbs.iter().enumerate().filter(|(_, c)| !c.lowered && c.height >= 0.06 && c.line.len() >= 2) {
        let mid_seg = c.line.len() / 2 - 1;
        let (a, b) = (c.line[mid_seg], c.line[mid_seg + 1]);
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let l = dx.hypot(dy);
        if l < 0.2 {
            continue;
        }
        let m = [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5];
        if m[0].abs() >= half - 1.0 || m[1].abs() >= half - 1.0 || map.bridges.iter().any(|br| inside_rings(&br.rings, m)) {
            continue;
        }
        let n = [-dy / l, dx / l];
        let Some(curb_z) = curb_grid.max_z_at(m) else { continue };
        let side_z = [0.45, -0.45]
            .into_iter()
            .filter_map(|s| sidewalk_grid.max_z_at([m[0] + n[0] * s, m[1] + n[1] * s]))
            .fold(f64::NEG_INFINITY, f64::max);
        if !side_z.is_finite() {
            continue;
        }
        k.tested += 1;
        checked_curbs += 1;
        let gap = curb_z - side_z;
        max_curb_gap = max_curb_gap.max(gap.abs());
        if gap > d.curb_surface_tol_m {
            k.failed.push(format!("curb {ci} at ({:.0}, {:.0}): curb top {:.3} m sits {:.3} m above sidewalk mesh {:.3} m", m[0], m[1], curb_z - ground_at(m), gap, side_z - ground_at(m)));
        }
    }
    k.info.push(format!("checked {checked_lift} lifted surfaces (max_err={max_lift_err:.3} m), {checked_curbs} curb-sidewalk pairs (max_gap={max_curb_gap:.3} m)"));
    k
}

fn game_dens_slope_and_grounding(game: Option<&GameLayer>, built: &BuiltStage3, d: &Stage3Def) -> Check {
    let mut k = Check::new(
        "stage3: wildlife dens sit on safe slopes and ground",
        format!("hard: ground den slope > {:.2} or floating > {:.2} m above terrain / footprint drop > {:.2} m", d.den_max_slope, d.den_float_tol_m, d.den_footprint_drop_max_m),
    );
    let Some(g) = game else {
        k.info.push("no game.json loaded".into());
        return k;
    };
    let Some(grid) = &built.grid else {
        k.info.push("no terrain grid in map".into());
        return k;
    };
    let den_bound = g.dens.iter().map(|dn| dn.p[0].abs().max(dn.p[1].abs())).fold(64.0f64, f64::max) + 16.0;
    let surf_grid = TriGrid::from_meshes(
        built.ground_pieces.iter().filter(|p| is_surface_mat(&p.material) || p.material == "ground").map(|p| &p.mesh),
        8.0,
        den_bound,
    );
    let mut max_slope = 0.0f64;
    let mut max_float = 0.0f64;
    let sample_ground = |p: Pt, gz: f64| -> f64 {
        surf_grid.max_z_at(p).filter(|&z| (z - gz).abs() <= 0.5).unwrap_or(gz)
    };
    for (di, den) in g.dens.iter().enumerate() {
        let gz = grid.at(den.p);
        if !map::wildlife::is_ground_den(den, gz) {
            continue;
        }
        k.tested += 1;
        let n = grid.normal(den.p);
        let slope = (1.0 - n[2] * n[2]).max(0.0).sqrt() / n[2].abs().max(1e-4);
        max_slope = max_slope.max(slope);
        let mesh_z = sample_ground(den.p, gz);
        let gap = den.z - mesh_z;
        max_float = max_float.max(gap);
        let mut foot_min = mesh_z;
        for o in [[0.4, 0.0], [-0.4, 0.0], [0.0, 0.4], [0.0, -0.4]] {
            let qp = [den.p[0] + o[0], den.p[1] + o[1]];
            let pz = sample_ground(qp, grid.at(qp));
            foot_min = foot_min.min(pz);
        }
        let drop = den.z - foot_min;
        let open_ground = matches!(den.kind.as_str(), "earth" | "sett");
        if slope > d.den_max_slope {
            k.failed.push(format!("den {di} ({} {}) at ({:.0}, {:.0}) on steep slope {:.2}", den.species, den.kind, den.p[0], den.p[1], slope));
        } else if gap > d.den_float_tol_m || gap < -0.35 || (open_ground && drop > d.den_footprint_drop_max_m) {
            k.failed.push(format!("den {di} ({} {}) at ({:.0}, {:.0}) ungrounded: z_gap={gap:.2} m, foot_drop={drop:.2} m", den.species, den.kind, den.p[0], den.p[1]));
        }
    }
    k.info.push(format!("ground_dens={}, max_slope={max_slope:.2}, max_z_float={max_float:.2} m", k.tested));
    k
}

fn street_len_in_bounds(line: &[Pt], half: f64) -> f64 {
    line.windows(2)
        .filter(|w| {
            let mx = 0.5 * (w[0][0] + w[1][0]);
            let my = 0.5 * (w[0][1] + w[1][1]);
            mx.abs() <= half && my.abs() <= half
        })
        .map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]))
        .sum()
}

fn street_markings_and_lighting(map: &Map, built: &BuiltStage3, d: &Stage3Def) -> Vec<Check> {
    let mut mk_check = Check::new(
        "stage3: drivable streets have road markings",
        format!("hard: arterial/collector streets with 0 marking mesh tris, or major-road marking coverage < {:.0}%; soft: multi-lane residential/unclassified streets without markings", d.marking_min_share * 100.0),
    );
    let mut lamp_check = Check::new(
        "stage3: drivable streets have street lighting",
        "hard: lit urban/suburban streets >= 20 m without any lit street_lamp prop".into(),
    );
    let half = map.meta.half_size;
    let mut marking_pts: Vec<Pt> = Vec::new();
    if let Some(mk_mesh) = built.ground_pieces.iter().find(|p| p.material == "marking").map(|p| &p.mesh) {
        for ps in mk_mesh.positions.chunks_exact(3) {
            marking_pts.push([
                (ps[0][0] + ps[1][0] + ps[2][0]) as f64 / 3.0,
                (ps[0][1] + ps[1][1] + ps[2][1]) as f64 / 3.0,
            ]);
        }
    }
    let lamps: Vec<Pt> = map.props.iter().filter(|p| p.kind == "street_lamp").map(|p| p.p).collect();
    let bare_poles = map.props.iter().filter(|p| matches!(p.kind.as_str(), "pole" | "utility_pole" | "power_pole")).count();

    let mut mk_covered = 0usize;
    let mut mk_major_tested = 0usize;
    let mut mk_major_covered = 0usize;
    let mut lamp_covered = 0usize;
    for st in &map.streets {
        if st.context || st.lanes == 0 || matches(Some(&st.class), "pedestrian|living_street|footway|path|steps|cycleway|bridleway|track|service") {
            continue;
        }
        let len = street_len_in_bounds(&st.line, half);
        if len < d.street_min_len_m {
            continue;
        }
        let hw = st.half[0].max(st.half[1]);
        let sw = st.verge[0].max(st.verge[1]) + st.sidewalk[0].max(st.sidewalk[1]);
        let is_marked_class = matches!(st.class.as_str(), "motorway" | "trunk" | "primary" | "secondary" | "tertiary");
        mk_check.tested += 1;
        if is_marked_class {
            mk_major_tested += 1;
        }
        let has_mk = marking_pts.iter().any(|&p| line_dist(p, &st.line) <= hw + d.marking_reach_m);
        if has_mk {
            mk_covered += 1;
            if is_marked_class {
                mk_major_covered += 1;
            }
        } else {
            let txt = format!("street {} {} ({}, {} lanes, {:.0} m) has no road markings", st.id, st.name, st.class, st.lanes, len);
            if is_marked_class {
                mk_check.failed.push(txt);
            } else if st.lanes >= 2 {
                mk_check.flagged.push(txt);
            }
        }

        let unlit = st.attrs.get("lit").is_some_and(|v| v == "no");
        let is_highway_ramp = matches!(
            st.class.as_str(),
            "motorway" | "motorway_link" | "trunk" | "trunk_link" | "primary_link" | "secondary_link" | "tertiary_link"
        );
        if !unlit && !is_highway_ramp {
            lamp_check.tested += 1;
            let has_lamp = lamps.iter().any(|&p| line_dist(p, &st.line) <= hw + sw + 5.0);
            if has_lamp {
                lamp_covered += 1;
            } else {
                lamp_check.failed.push(format!("street {} {} ({}, {:.0} m) has no street_lamp", st.id, st.name, st.class, len));
            }
        }
    }
    if mk_major_tested > 0 {
        let share = mk_major_covered as f64 / mk_major_tested as f64;
        if share < d.marking_min_share && mk_check.failed.is_empty() {
            mk_check.failed.push(format!("only {mk_major_covered}/{mk_major_tested} ({:.0}%) major streets have markings", share * 100.0));
        }
    }
    if mk_check.tested > 0 {
        mk_check.info.push(format!("covered={mk_covered}/{}, major={mk_major_covered}/{mk_major_tested}, marking_tris={}", mk_check.tested, marking_pts.len()));
    }
    lamp_check.info.push(format!("covered={lamp_covered}/{}, street_lamps={}, bare_poles={bare_poles}", lamp_check.tested, lamps.len()));
    vec![mk_check, lamp_check]
}

fn tri_contains_2d(p: Pt, a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> bool {
    let sign = |p1: Pt, p2: Pt, p3: Pt| (p1[0] - p3[0]) * (p2[1] - p3[1]) - (p2[0] - p3[0]) * (p1[1] - p3[1]);
    let (d1, d2, d3) = (sign(p, [a[0] as f64, a[1] as f64], [b[0] as f64, b[1] as f64]), sign(p, [b[0] as f64, b[1] as f64], [c[0] as f64, c[1] as f64]), sign(p, [c[0] as f64, c[1] as f64], [a[0] as f64, a[1] as f64]));
    let has_neg = (d1 < -1e-6) || (d2 < -1e-6) || (d3 < -1e-6);
    let has_pos = (d1 > 1e-6) || (d2 > 1e-6) || (d3 > 1e-6);
    !(has_neg && has_pos)
}

fn solid_interior_ceilings(map: &Map, built: &BuiltStage3) -> Check {
    let mut c = Check::new("stage3: interiors have solid top ceilings", "hard: downward ceiling tris above every interior top storey".into());
    if map.interiors.is_empty() {
        return c;
    }
    let mut caps: Vec<([f32; 3], [f32; 3], [f32; 3], f64, [f64; 4])> = vec![];
    for piece in built.building_pieces.iter().filter(|p| p.material.starts_with("inner_wall")) {
        for ps in piece.mesh.positions.chunks_exact(3) {
            let gn = tri_geom_normal(ps[0], ps[1], ps[2]);
            if gn[2] < -0.15 {
                let z = (ps[0][2] + ps[1][2] + ps[2][2]) as f64 / 3.0;
                let x0 = ps[0][0].min(ps[1][0]).min(ps[2][0]) as f64;
                let y0 = ps[0][1].min(ps[1][1]).min(ps[2][1]) as f64;
                let x1 = ps[0][0].max(ps[1][0]).max(ps[2][0]) as f64;
                let y1 = ps[0][1].max(ps[1][1]).max(ps[2][1]) as f64;
                caps.push((ps[0], ps[1], ps[2], z, [x0, y0, x1, y1]));
            }
        }
    }
    if caps.is_empty() {
        c.info.push("no interior ceiling geometry in built building_pieces".into());
        return c;
    }
    for it in &map.interiors {
        let Some(b) = map.buildings.get(it.building) else { continue };
        if b.open {
            continue;
        }
        let Some(top_lvl) = it.levels.iter().rfind(|l| l.kind != "attic" && l.kind != "basement" && l.kind != "crawlspace" && !l.rooms.is_empty()) else {
            continue;
        };
        let lift = b.ground.unwrap_or(0.0);
        let min_z = lift + b.base + top_lvl.z + 0.05;
        let top_rel = b.parts.iter().fold(b.base + b.ridge.max(b.eave), |m, p| m.max(p.base + p.ridge.max(p.eave)));
        let max_z = lift + top_rel + 0.5;
        for (ri, r) in top_lvl.rooms.iter().enumerate() {
            let Some(ring) = r.rings.first().filter(|ring| ring.len() >= 4) else { continue };
            let n = (ring.len() - 1) as f64;
            let cx = ring[..ring.len() - 1].iter().map(|p| p[0]).sum::<f64>() / n;
            let cy = ring[..ring.len() - 1].iter().map(|p| p[1]).sum::<f64>() / n;
            if !inside_rings(&r.rings, [cx, cy]) {
                continue;
            }
            c.tested += 1;
            let ok = caps.iter().any(|&(a, pb, pc, z, bb)| {
                z >= min_z && z <= max_z && cx >= bb[0] && cx <= bb[2] && cy >= bb[1] && cy <= bb[3] && tri_contains_2d([cx, cy], a, pb, pc)
            });
            if !ok {
                c.failed.push(format!("building {} room {ri} ({}) at ({cx:.1}, {cy:.1}) lacks solid ceiling cap", b.id, r.kind));
            }
        }
    }
    c
}

fn ccw_tri_2d(mut pts: [[f64; 2]; 3]) -> [[f64; 2]; 3] {
    let cross = (pts[1][0] - pts[0][0]) * (pts[2][1] - pts[0][1]) - (pts[1][1] - pts[0][1]) * (pts[2][0] - pts[0][0]);
    if cross < 0.0 {
        pts.swap(1, 2);
    }
    pts
}

fn tri_overlap_area_2d(a: &[[f64; 2]; 3], b: &[[f64; 2]; 3]) -> f64 {
    let mut poly = a.to_vec();
    for i in 0..3 {
        if poly.len() < 3 {
            return 0.0;
        }
        let e0 = b[i];
        let e1 = b[(i + 1) % 3];
        let ex = e1[0] - e0[0];
        let ey = e1[1] - e0[1];
        let side = |p: [f64; 2]| ex * (p[1] - e0[1]) - ey * (p[0] - e0[0]);
        let mut next = Vec::with_capacity(poly.len() + 2);
        for j in 0..poly.len() {
            let cur = poly[j];
            let nxt = poly[(j + 1) % poly.len()];
            let dc = side(cur);
            let dn = side(nxt);
            if dc >= 0.0 {
                next.push(cur);
                if dn < 0.0 {
                    let t = dc / (dc - dn);
                    next.push([cur[0] + t * (nxt[0] - cur[0]), cur[1] + t * (nxt[1] - cur[1])]);
                }
            } else if dn >= 0.0 {
                let t = dc / (dc - dn);
                next.push([cur[0] + t * (nxt[0] - cur[0]), cur[1] + t * (nxt[1] - cur[1])]);
            }
        }
        poly = next;
    }
    if poly.len() < 3 {
        return 0.0;
    }
    let mut area2 = 0.0;
    for i in 0..poly.len() {
        let p0 = poly[i];
        let p1 = poly[(i + 1) % poly.len()];
        area2 += p0[0] * p1[1] - p1[0] * p0[1];
    }
    area2.abs() * 0.5
}

fn no_coplanar_wall_zfighting(built: &BuiltStage3) -> Check {
    let mut c = Check::new("stage3: no coplanar overlapping wall triangles", "hard: same-facing exterior wall tris never coplanar-overlap".into());
    #[derive(Clone)]
    struct WallTri {
        mat: String,
        n: [f64; 3],
        d: f64,
        u0: f64,
        u1: f64,
        z0: f64,
        z1: f64,
        pts: [[f64; 2]; 3],
    }
    let mut buckets: HashMap<(i32, i32, i32), Vec<WallTri>> = HashMap::new();
    for piece in built.building_pieces.iter().filter(|p| {
        !p.material.starts_with("inner_wall")
            && !matches!(p.material.as_str(), "frame" | "glass/clear" | "prop" | "trim" | "door" | "lamp" | "fabric" | "rail" | "stair")
            && !p.material.starts_with("roof/")
            && !p.material.starts_with("floor/")
    }) {
        for ps in piece.mesh.positions.chunks_exact(3) {
            let gn = tri_geom_normal(ps[0], ps[1], ps[2]);
            if gn[2].abs() > 0.05 {
                continue;
            }
            let z0 = ps[0][2].min(ps[1][2]).min(ps[2][2]) as f64;
            let z1 = ps[0][2].max(ps[1][2]).max(ps[2][2]) as f64;
            if z1 - z0 < 0.3 {
                continue;
            }
            let u = [-gn[1], gn[0]];
            let us = [ps[0][0] as f64 * u[0] + ps[0][1] as f64 * u[1], ps[1][0] as f64 * u[0] + ps[1][1] as f64 * u[1], ps[2][0] as f64 * u[0] + ps[2][1] as f64 * u[1]];
            let (u0, u1) = (us[0].min(us[1]).min(us[2]), us[0].max(us[1]).max(us[2]));
            if u1 - u0 < 0.3 {
                continue;
            }
            let cx = (ps[0][0] + ps[1][0] + ps[2][0]) as f64 / 3.0;
            let cy = (ps[0][1] + ps[1][1] + ps[2][1]) as f64 / 3.0;
            let d = gn[0] * cx + gn[1] * cy;
            let key = ((gn[0] * 50.0).round() as i32, (gn[1] * 50.0).round() as i32, (d * 200.0).round() as i32);
            let pts = ccw_tri_2d([[us[0], ps[0][2] as f64], [us[1], ps[1][2] as f64], [us[2], ps[2][2] as f64]]);
            buckets.entry(key).or_default().push(WallTri { mat: piece.material.clone(), n: gn, d, u0, u1, z0, z1, pts });
        }
    }
    for tris in buckets.values() {
        for i in 0..tris.len() {
            let a = &tris[i];
            c.tested += 1;
            for b in &tris[i + 1..] {
                if a.n[0] * b.n[0] + a.n[1] * b.n[1] > 0.995
                    && (a.d - b.d).abs() < 0.002
                    && a.u1.min(b.u1) - a.u0.max(b.u0) > 0.1
                    && a.z1.min(b.z1) - a.z0.max(b.z0) > 0.1
                    && tri_overlap_area_2d(&a.pts, &b.pts) > 0.04
                {
                    c.failed.push(format!("coplanar wall overlap ({}/{}) u=[{:.1},{:.1}] z=[{:.1},{:.1}]", a.mat, b.mat, a.u0.max(b.u0), a.u1.min(b.u1), a.z0.max(b.z0), a.z1.min(b.z1)));
                    break;
                }
            }
            if c.failed.len() >= 10 {
                return c;
            }
        }
    }
    c
}

fn stream_bed_grounding(map: &Map, built: &BuiltStage3) -> Check {
    let mut c = Check::new(
        "stage3: streams grounded in recessed streambed",
        "hard: water/stream sits cleanly over a grounded streambed/terrain without floating or burying".into(),
    );
    let streams: Vec<&map::land::Water> = map.water.iter().filter(|w| w.kind == "stream" && !w.rings.is_empty()).collect();
    if streams.is_empty() {
        c.info.push("no narrow streams in map".into());
        return c;
    }
    let half = map.meta.half_size;
    let stream_grid = TriGrid::from_meshes(
        built.ground_pieces.iter().filter(|p| p.material == "water/stream").map(|p| &p.mesh),
        4.0,
        half + 10.0,
    );
    let bed_grid = TriGrid::from_meshes(
        built.ground_pieces.iter().filter(|p| matches!(p.material.as_str(), "gravel" | "ground")).map(|p| &p.mesh),
        4.0,
        half + 10.0,
    );
    let mut max_gap = 0.0_f64;
    for s in streams {
        let Some(outer) = s.rings.first() else {
            continue;
        };
        if outer.len() < 3 {
            continue;
        }
        let mut pts = Vec::new();
        if let Some(p) = ring_sample(&s.rings) {
            pts.push(p);
        }
        let mut min_x = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        let mut min_y = f64::INFINITY;
        let mut max_y = f64::NEG_INFINITY;
        for p in outer {
            min_x = min_x.min(p[0]);
            max_x = max_x.max(p[0]);
            min_y = min_y.min(p[1]);
            max_y = max_y.max(p[1]);
        }
        let step = ((max_x - min_x).hypot(max_y - min_y) / 6.0).max(1.5);
        let mut y = min_y + step * 0.5;
        while y < max_y && pts.len() < 16 {
            let mut x = min_x + step * 0.5;
            while x < max_x && pts.len() < 16 {
                let q = [x, y];
                if inside_rings(&s.rings, q) {
                    pts.push(q);
                }
                x += step;
            }
            y += step;
        }
        for m in pts {
            if m[0].abs() > half - 0.5 || m[1].abs() > half - 0.5 {
                continue;
            }
            if map.bridges.iter().any(|b| inside_rings(&b.rings, m))
                || map.underpasses.iter().any(|u| seg_dist(m, u.a, u.b) <= u.half_width + 0.5)
                || map.tunnels.iter().any(|t| line_dist(m, &t.line) <= t.width * 0.5 + 0.5)
            {
                continue;
            }
            c.tested += 1;
            let Some(wz) = stream_grid.max_z_at(m) else {
                c.failed.push(format!("stream sample at ({:.1}, {:.1}) has no water/stream geometry", m[0], m[1]));
                continue;
            };
            let bz = bed_grid.min_z_at(m).or_else(|| built.grid.as_ref().map(|g| g.at(m)));
            let Some(bz) = bz else {
                continue;
            };
            let dz = wz - bz;
            max_gap = max_gap.max(dz.abs());
            if dz < -0.05 {
                c.failed.push(format!("stream at ({:.1}, {:.1}) submerged {dz:.2} m below bed ({bz:.2} m)", m[0], m[1]));
            } else if dz > 0.65 {
                c.failed.push(format!("stream at ({:.1}, {:.1}) floats {dz:.2} m above streambed ({bz:.2} m)", m[0], m[1]));
            }
        }
    }
    c.info.push(format!("stream samples: {}, max water-to-bed dz: {max_gap:.3} m", c.tested));
    c
}

fn non_floating_steep_barriers(map: &Map, built: &BuiltStage3) -> Check {
    let mut c = Check::new(
        "stage3: steep-slope hedges and walls grounded to lowest local DEM",
        "hard: hedges, walls and retaining walls extend to lowest local ground vertex without floating".into(),
    );
    let barriers: Vec<&map::schema::Barrier> = map
        .barriers
        .iter()
        .filter(|b| matches(Some(&b.kind), "hedge|wall|retaining_wall|city_wall") && b.line.len() >= 2)
        .collect();
    if barriers.is_empty() {
        c.info.push("no solid barriers or hedges in map".into());
        return c;
    }
    let half = map.meta.half_size;
    let thing_grid = TriGrid::from_meshes(
        built.thing_pieces.iter().filter(|p| !matches!(p.material.as_str(), "wire" | "lamp" | "sign" | "signal" | "foliage" | "foliage/oval")).map(|p| &p.mesh),
        4.0,
        half + 10.0,
    );
    let ground_grid = TriGrid::from_meshes(
        built.ground_pieces.iter().filter(|p| p.material == "ground").map(|p| &p.mesh),
        4.0,
        half + 10.0,
    );
    let local_min_dem = |p: Pt| -> Option<f64> {
        let mut lo: Option<f64> = None;
        for dx in [-0.6, 0.0, 0.6] {
            for dy in [-0.6, 0.0, 0.6] {
                let q = [p[0] + dx, p[1] + dy];
                let z = built.grid.as_ref().map(|g| g.at(q)).or_else(|| ground_grid.min_z_at(q));
                if let Some(z) = z {
                    lo = Some(lo.map_or(z, |b| b.min(z)));
                }
            }
        }
        lo
    };
    let mut worst_float = f64::NEG_INFINITY;
    for b in barriers {
        for seg in b.line.windows(2) {
            let m = [(seg[0][0] + seg[1][0]) * 0.5, (seg[0][1] + seg[1][1]) * 0.5];
            if m[0].abs() > half - 0.5 || m[1].abs() > half - 0.5 {
                continue;
            }
            if map.bridges.iter().any(|br| inside_rings(&br.rings, m)) {
                continue;
            }
            let Some(dem_lo) = local_min_dem(m) else {
                continue;
            };
            c.tested += 1;
            let Some(base_z) = thing_grid.min_vertex_z_near(m, 0.85) else {
                continue;
            };
            let gap = base_z - dem_lo;
            worst_float = worst_float.max(gap);
            if gap > 0.15 {
                c.failed.push(format!(
                    "{} at ({:.1}, {:.1}) floats {gap:.2} m above lowest local DEM ({dem_lo:.2} m)",
                    b.kind, m[0], m[1]
                ));
            }
        }
    }
    if worst_float.is_finite() {
        c.info.push(format!("barriers tested: {}, max base-above-min-DEM: {worst_float:.3} m", c.tested));
    }
    c
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::game::Den;
    use map::land::Water;
    use map::schema::{Barrier, Curb, Prop, Rail, Street, Surface, Terrain};
    use render_kit::{Builder, Paint};

    fn init_defs() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
    }

    #[test]
    fn stage3_detects_inverted_and_valid_bridge_undersides() {
        init_defs();
        let mut map = Map::default();
        map.meta.half_size = 50.0;
        let ring = vec![[-10.0, -3.0], [10.0, -3.0], [10.0, 3.0], [-10.0, 3.0], [-10.0, -3.0]];
        map.bridges.push(Bridge {
            kind: "road".into(),
            rings: vec![ring],
            line: vec![[-10.0, 0.0], [10.0, 0.0]],
            deck: vec![5.0, 5.0],
            ..Default::default()
        });
        let paint = Paint::new("bridge", [128, 128, 128]);

        let mut bad_b = Builder::new(None);
        bad_b.tri([-5.0, -2.0, 4.2], [5.0, -2.0, 4.2], [5.0, 2.0, 4.2], &paint);
        let bad_built = BuiltStage3 {
            ground_pieces: bad_b.finish(),
            building_pieces: vec![],
            building_err: None,
            thing_pieces: vec![],
            grid: None,
        };
        assert_eq!(bridge_undersides(&map, &bad_built).unwrap().failed.len(), 1);

        let mut good_b = Builder::new(None);
        good_b.tri([-5.0, -2.0, 4.2], [5.0, 2.0, 4.2], [5.0, -2.0, 4.2], &paint);
        let good_built = BuiltStage3 {
            ground_pieces: good_b.finish(),
            building_pieces: vec![],
            building_err: None,
            thing_pieces: vec![],
            grid: None,
        };
        assert!(bridge_undersides(&map, &good_built).unwrap().failed.is_empty());
    }

    #[test]
    fn stage3_detects_tilted_vs_level_sleepers() {
        init_defs();
        let d = Stage3Def::default();
        let mut map = Map::default();
        map.rails.push(Rail { kind: "rail".into(), line: vec![[0.0, -5.0], [0.0, 5.0]], gauge: 1.435, in_street: false, inferred: false });
        let paint = Paint::new("sleeper", [120, 115, 110]);

        let mut bad_b = Builder::new(None);
        bad_b.quad([-1.2, -0.1, 0.22], [1.2, -0.1, 1.22], [1.2, 0.1, 1.22], [-1.2, 0.1, 0.22], &paint);
        let bad_built = BuiltStage3 { ground_pieces: bad_b.finish(), building_pieces: vec![], building_err: None, thing_pieces: vec![], grid: None };
        assert_eq!(railway_sleepers(&map, &bad_built, &d).unwrap().failed.len(), 1);

        let mut good_b = Builder::new(None);
        good_b.bar([-1.2, 0.0], [1.2, 0.0], 0.26, 0.3, 0.52, &paint);
        let good_built = BuiltStage3 { ground_pieces: good_b.finish(), building_pieces: vec![], building_err: None, thing_pieces: vec![], grid: None };
        assert!(railway_sleepers(&map, &good_built, &d).unwrap().failed.is_empty());
    }

    #[test]
    fn stage3_detects_dem_spikes_and_respects_retaining_walls() {
        init_defs();
        let d = Stage3Def::default();
        let mut map = Map::default();
        map.meta.half_size = 10.0;
        let mut z = vec![0.0f32; 11 * 11];
        z[5 * 11 + 5] = 3.5;
        map.terrain = Some(Terrain { cell: 2.0, x0: -10.0, y0: -10.0, nx: 11, ny: 11, datum: 0.0, z, filled: vec![] });
        let built = BuiltStage3 { ground_pieces: vec![], building_pieces: vec![], building_err: None, thing_pieces: vec![], grid: grid_from_map(&map) };
        assert!(!dem_terrain_spikes(&map, &built, &d).failed.is_empty());

        map.barriers.push(Barrier {
            kind: "retaining_wall".into(),
            line: vec![[-3.0, -3.0], [3.0, 3.0]],
            height: 3.5,
            ..Default::default()
        });
        assert!(dem_terrain_spikes(&map, &built, &d).failed.is_empty());
    }

    #[test]
    fn stage3_checks_surface_lift_dens_and_streets() {
        init_defs();
        let d = Stage3Def::default();
        let mut map = Map::default();
        map.meta.half_size = 30.0;
        let nx = 31usize;
        let mut z = vec![0.0f32; nx * nx];
        for j in 0..nx {
            for i in 0..nx {
                if i >= 20 {
                    z[j * nx + i] = ((i - 20) as f32) * 2.5;
                }
            }
        }
        map.terrain = Some(Terrain { cell: 2.0, x0: -30.0, y0: -30.0, nx, ny: nx, datum: 0.0, z, filled: vec![] });
        let sq = vec![[-10.0, -5.0], [-2.0, -5.0], [-2.0, 5.0], [-10.0, 5.0], [-10.0, -5.0]];
        map.surfaces.push(Surface { kind: "concrete".into(), rings: vec![sq], lift: 0.15, ..Default::default() });
        map.curbs.push(Curb { line: vec![[-1.8, -5.0], [-1.8, 5.0]], height: 0.15, lowered: false, inferred: false, filled_by: String::new() });
        map.streets.push(Street {
            id: 1,
            name: "Main".into(),
            class: "tertiary".into(),
            line: vec![[0.0, -25.0], [0.0, 25.0]],
            half: [3.0, 3.0],
            lanes: 2,
            ..Default::default()
        });
        map.streets.push(Street {
            id: 2,
            name: "Elm".into(),
            class: "residential".into(),
            line: vec![[12.0, -25.0], [12.0, 25.0]],
            half: [3.0, 3.0],
            lanes: 2,
            attrs: [("lit".into(), "no".into())].into_iter().collect(),
            ..Default::default()
        });
        let game = GameLayer {
            dens: vec![
                Den { species: "fox".into(), kind: "earth".into(), p: [14.0, 0.0], z: 0.0, ..Default::default() },
                Den { species: "fox".into(), kind: "earth".into(), p: [-20.0, 0.0], z: 1.5, ..Default::default() },
            ],
            ..Default::default()
        };

        let mut gb = Builder::new(None);
        gb.quad([-10.0, -5.0, 0.017], [-2.0, -5.0, 0.017], [-2.0, 5.0, 0.017], [-10.0, 5.0, 0.017], &Paint::new("sidewalk", [150, 150, 150]));
        gb.bar([-1.8, -5.0], [-1.8, 5.0], 0.15, 0.0, 0.15, &Paint::new("curb", [160, 160, 160]));
        let built = BuiltStage3 { ground_pieces: gb.finish(), building_pieces: vec![], building_err: None, thing_pieces: vec![], grid: grid_from_map(&map) };

        let surf_chk = surface_curb_lift_agreement(&map, &built, &d);
        assert_eq!(surf_chk.failed.len(), 2);
        let den_chk = game_dens_slope_and_grounding(Some(&game), &built, &d);
        assert_eq!(den_chk.failed.len(), 2);
        let st_chks = street_markings_and_lighting(&map, &built, &d);
        assert_eq!(st_chks[0].failed.len(), 1);
        assert_eq!(st_chks[0].flagged.len(), 1);
        assert_eq!(st_chks[1].failed.len(), 1);

        map.props.push(Prop { kind: "street_lamp".into(), p: [3.5, 0.0], yaw: 0.0, height: 5.0, text: String::new(), source: String::new(), inferred: false, attrs: Default::default(), filled_by: String::new() });
        let expected = render_ground::surface_cap_z("concrete", 0.15);
        let curb_top = render_ground::surface_cap_z("asphalt", 0.0) + 0.15;
        let mut gb2 = Builder::new(None);
        gb2.quad([-10.0, -5.0, expected], [-2.0, -5.0, expected], [-2.0, 5.0, expected], [-10.0, 5.0, expected], &Paint::new("sidewalk", [150, 150, 150]));
        gb2.bar([-1.8, -5.0], [-1.8, 5.0], 0.15, 0.0, curb_top, &Paint::new("curb", [160, 160, 160]));
        gb2.ribbon([0.0, -10.0], [0.0, 10.0], 0.15, 0.02, &Paint::new("marking", [220, 220, 220]));
        let built2 = BuiltStage3 { ground_pieces: gb2.finish(), building_pieces: vec![], building_err: None, thing_pieces: vec![], grid: grid_from_map(&map) };
        assert!(surface_curb_lift_agreement(&map, &built2, &d).failed.is_empty());
        let st_chks2 = street_markings_and_lighting(&map, &built2, &d);
        assert!(st_chks2[0].failed.is_empty());
        assert!(st_chks2[1].failed.is_empty());

        let mut bridge_map = map.clone();
        bridge_map.bridges.push(Bridge {
            kind: "road".into(),
            rings: vec![vec![[-10.0, -5.0], [-2.0, -5.0], [-2.0, 5.0], [-10.0, 5.0], [-10.0, -5.0]]],
            line: vec![[-10.0, 0.0], [-2.0, 0.0]],
            deck: vec![8.0, 8.0],
            ..Default::default()
        });
        let mut gb3 = Builder::new(None);
        gb3.quad([-10.0, -5.0, 6.0], [-2.0, -5.0, 6.0], [-2.0, 5.0, 6.0], [-10.0, 5.0, 6.0], &Paint::new("concrete", [150, 150, 150]));
        let built3 = BuiltStage3 { ground_pieces: gb3.finish(), building_pieces: vec![], building_err: None, thing_pieces: vec![], grid: grid_from_map(&bridge_map) };
        assert!(surface_curb_lift_agreement(&bridge_map, &built3, &d).failed.is_empty());
    }

    #[test]
    fn stage3_builds_real_render_crates_on_clean_map() {
        init_defs();
        let mut map = Map::default();
        map.meta.half_size = 20.0;
        map.terrain = Some(Terrain { cell: 2.0, x0: -20.0, y0: -20.0, nx: 21, ny: 21, datum: 0.0, z: vec![0.0; 21 * 21], filled: vec![] });
        map.surfaces.push(Surface { kind: "asphalt".into(), rings: vec![vec![[-5.0, -20.0], [5.0, -20.0], [5.0, 20.0], [-5.0, 20.0], [-5.0, -20.0]]], ..Default::default() });
        let built = BuiltStage3::build(&map).unwrap();
        assert!(!built.ground_pieces.is_empty());
        assert!(built.building_err.is_none());
    }

    #[test]
    fn stage3_checks_stream_bed_and_steep_barrier_grounding() {
        init_defs();
        let mut map = Map::default();
        map.meta.half_size = 24.0;
        let nx = 25;
        let ny = 25;
        let mut z = Vec::with_capacity(nx * ny);
        for j in 0..ny {
            let y = -24.0 + j as f64 * 2.0;
            for _ in 0..nx {
                z.push((y * 0.4) as f32);
            }
        }
        map.terrain = Some(Terrain { cell: 2.0, x0: -24.0, y0: -24.0, nx, ny, datum: 0.0, z, filled: vec![] });
        map.water.push(Water {
            kind: "stream".into(),
            rings: vec![vec![[-1.0, -14.0], [1.0, -14.0], [1.0, 14.0], [-1.0, 14.0], [-1.0, -14.0]]],
            ..Default::default()
        });
        map.barriers.push(Barrier {
            kind: "hedge".into(),
            line: vec![[-12.0, -6.0], [-4.0, -6.0], [-4.0, 4.0]],
            height: 1.2,
            ..Default::default()
        });
        map.barriers.push(Barrier {
            kind: "retaining_wall".into(),
            line: vec![[4.0, -6.0], [12.0, -6.0]],
            height: 1.5,
            ..Default::default()
        });

        let built = BuiltStage3::build(&map).unwrap();
        let d = Stage3Def::default();
        let checks = check_with_built(&map, None, &built, &d).unwrap();
        assert!(checks.iter().all(|c| c.failed.is_empty()), "unexpected failures: {:?}", checks.iter().filter(|c| !c.failed.is_empty()).map(|c| (&c.name, &c.failed)).collect::<Vec<_>>());
        assert!(map::paths::snapshot().by_stage.contains_key("stage3"));

        let mut bad_builder = Builder::new(None);
        bad_builder.boxy([8.0, -6.0], [1.0, 0.0], 2.0, 1.0, -1.0, 0.5, &Paint::new("wall", [160, 160, 160]));
        let mut floating_built = BuiltStage3 {
            ground_pieces: vec![],
            building_pieces: vec![],
            building_err: None,
            thing_pieces: bad_builder.finish(),
            grid: built.grid.clone(),
        };
        let bf = non_floating_steep_barriers(&map, &floating_built);
        assert!(!bf.failed.is_empty());

        let mut wire_builder = Builder::new(None);
        wire_builder.bar([-12.0, -6.0], [-4.0, -6.0], 0.03, 5.4, 5.46, &Paint::new("wire", [30, 32, 36]));
        let mut wire_map = map.clone();
        wire_map.barriers.clear();
        wire_map.barriers.push(Barrier {
            kind: "hedge".into(),
            form: "hedge".into(),
            line: vec![[-12.0, -6.0], [-4.0, -6.0]],
            height: 1.2,
            ..Default::default()
        });
        let wire_built = BuiltStage3 {
            ground_pieces: vec![],
            building_pieces: vec![],
            building_err: None,
            thing_pieces: wire_builder.finish(),
            grid: built.grid.clone(),
        };
        let wf = non_floating_steep_barriers(&wire_map, &wire_built);
        assert!(wf.failed.is_empty(), "overhead wire must not trigger barrier float: {:?}", wf.failed);

        let mut sb = Builder::new(None);
        sb.ribbon([0.0, -14.0], [0.0, 14.0], 2.0, 12.0, &Paint::new("water/stream", [60, 100, 120]));
        floating_built.ground_pieces = sb.finish();
        let sf = stream_bed_grounding(&map, &floating_built);
        assert!(!sf.failed.is_empty());
    }

    #[test]
    fn stage3_coplanar_walls_and_sloped_part_ceilings() {
        init_defs();
        let mut wall_b = Builder::new(None);
        wall_b.quad([0.0, 0.0, 0.0], [4.0, 0.0, 0.0], [4.0, 0.0, 3.0], [0.0, 0.0, 3.0], &Paint::new("wall/brick", [150, 90, 70]));
        wall_b.quad([0.0, 0.0, 0.0], [4.0, 0.0, 0.0], [4.0, 0.0, 3.0], [0.0, 0.0, 3.0], &Paint::new("inner_wall/tile", [220, 220, 220]));
        let single_built = BuiltStage3 {
            ground_pieces: vec![],
            building_pieces: wall_b.finish(),
            building_err: None,
            thing_pieces: vec![],
            grid: None,
        };
        assert!(no_coplanar_wall_zfighting(&single_built).failed.is_empty());

        let mut dup_b = Builder::new(None);
        dup_b.quad([0.0, 0.0, 0.0], [4.0, 0.0, 0.0], [4.0, 0.0, 3.0], [0.0, 0.0, 3.0], &Paint::new("wall/brick", [150, 90, 70]));
        dup_b.quad([1.0, 0.0, 0.5], [3.0, 0.0, 0.5], [3.0, 0.0, 2.5], [1.0, 0.0, 2.5], &Paint::new("wall/stone", [160, 160, 150]));
        let dup_built = BuiltStage3 {
            ground_pieces: vec![],
            building_pieces: dup_b.finish(),
            building_err: None,
            thing_pieces: vec![],
            grid: None,
        };
        assert!(!no_coplanar_wall_zfighting(&dup_built).failed.is_empty());

        let mut map = Map::default();
        let ring = vec![[0.0, 0.0], [6.0, 0.0], [6.0, 6.0], [0.0, 6.0], [0.0, 0.0]];
        map.buildings.push(map::schema::Building {
            id: 1,
            rings: vec![ring.clone()],
            eave: 3.0,
            ridge: 3.0,
            parts: vec![map::schema::Part { rings: vec![ring.clone()], base: 0.0, eave: 9.0, ridge: 27.0, ..Default::default() }],
            ..Default::default()
        });
        map.interiors.push(map::layers::Interior {
            building: 0,
            levels: vec![map::layers::Level {
                z: 6.0,
                kind: "storey".into(),
                rooms: vec![map::layers::Room {
                    kind: "living".into(),
                    rings: vec![ring],
                    ..Default::default()
                }],
                ..Default::default()
            }],
            ..Default::default()
        });
        let mut ceil_b = Builder::new(None);
        ceil_b.quad([0.0, 0.0, 9.0], [0.0, 6.0, 9.0], [6.0, 6.0, 27.0], [6.0, 0.0, 27.0], &Paint::new("inner_wall/plaster", [230, 230, 230]));
        let ceil_built = BuiltStage3 {
            ground_pieces: vec![],
            building_pieces: ceil_b.finish(),
            building_err: None,
            thing_pieces: vec![],
            grid: None,
        };
        assert!(solid_interior_ceilings(&map, &ceil_built).failed.is_empty());
    }
}

