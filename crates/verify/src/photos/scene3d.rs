use super::{barrier_group, SceneDef, UNKNOWN};
use anyhow::Result;
use map::area::ObservedArea;
use map::schema::{Building, Map, Pt};
use render_kit::{Builder, Grid, Paint, Piece};
use std::collections::HashMap;

pub const ORIGIN_OBSERVED: u8 = 0;
pub const ORIGIN_FILLED: u8 = 1;
pub const ORIGIN_SKY: u8 = 2;

#[derive(Clone, Copy)]
pub struct Tri3D {
    pub p: [[f32; 3]; 3],
    pub group: u8,
    pub origin: u8,
    pub is_surface: bool,
    pub cull_back: bool,
}

pub struct RenderBuf {
    pub group: Vec<u8>,
    pub origin: Vec<u8>,
    pub depth: Vec<f32>,
}

pub struct Scene3D {
    pub tris: Vec<Tri3D>,
    grid_idx: HashMap<(i32, i32), Vec<u32>>,
    global_tris: Vec<u32>,
    cell: f64,
    terrain_grid: Option<Grid>,
    surf_grid: HashMap<(i32, i32), Vec<u32>>,
    sky_group: u8,
    reach: f64,
}

fn inside_rings(rings: &[Vec<Pt>], p: Pt) -> bool {
    super::pose::inside_rings(rings, p)
}

fn group_idx(groups: &[String], name: &str) -> u8 {
    groups.iter().position(|g| g == name).map_or(UNKNOWN, |i| i as u8)
}

fn building_is_observed(b: &Building, area: Option<&ObservedArea>) -> bool {
    let geom_filled = b.filled.iter().any(|x| matches!(x.as_str(), "eave" | "ridge" | "height" | "levels" | "roof"));
    if geom_filled {
        return false;
    }
    let Some(a) = area else {
        return !b.inferred.iter().any(|x| matches!(x.as_str(), "eave" | "height" | "levels"));
    };
    if !b.fid.is_empty() {
        if let Some(ab) = a.buildings.iter().find(|ab| ab.fid == b.fid) {
            return ab.eave.is_some() || ab.levels.is_some();
        }
    }
    let Some(c) = b.rings.first().and_then(|r| r.first()).copied() else {
        return false;
    };
    a.buildings.iter().any(|ab| inside_rings(&ab.rings, c) && (ab.eave.is_some() || ab.levels.is_some()))
}

fn ground_material_group<'a>(mat: &str, cx: f64, cy: f64, driveways: &[&Vec<Vec<Pt>>], concrete_roads: &[&Vec<Vec<Pt>>], d: &'a SceneDef) -> &'a str {
    match mat {
        "ground" | "grass" | "soil" | "mulch" | "litter" | "gravel" | "ballast" => "terrain",
        "asphalt" | "sett" => "road",
        "concrete" => {
            if concrete_roads.iter().any(|r| inside_rings(r, [cx, cy])) {
                "road"
            } else {
                "sidewalk"
            }
        }
        "sidewalk" => {
            if driveways.iter().any(|r| inside_rings(r, [cx, cy])) {
                "driveway"
            } else {
                "sidewalk"
            }
        }
        "curb" => "sidewalk",
        "paving" => "paved other",
        "marking" => d.marking.as_str(),
        "bridge" => d.building.as_str(),
        "wall/concrete" => "wall",
        "foliage" | "foliage/oval" | "bark" => d.tree.as_str(),
        "water" | "water/pool" | "water/stream" | "deck" | "track" | "rail" | "sleeper" => "ignore",
        _ => "ignore",
    }
}

fn thing_material_group<'a>(mat: &str, barrier_grp: Option<&'a str>, is_sign: bool, d: &'a SceneDef) -> &'a str {
    if let Some(bg) = barrier_grp {
        return match mat {
            "foliage" | "foliage/oval" => d.tree.as_str(),
            _ => bg,
        };
    }
    if is_sign {
        return match mat {
            "prop" => "pole",
            "wire" | "water" | "water/stream" | "glass/clear" | "fabric" => "ignore",
            _ => "sign",
        };
    }
    match mat {
        "sign" => "sign",
        "lamp" | "signal" | "prop" => "pole",
        "wall" | "wall/concrete" | "wall/brick" | "wall/stone" => "wall",
        "floor/boards" | "wall/metal" | "wall/siding" | "barrier" => "fence",
        "foliage" | "foliage/oval" => d.tree.as_str(),
        "roof" | "window" | "floor" => d.building.as_str(),
        "wire" | "water" | "water/stream" | "glass/clear" | "fabric" => "ignore",
        _ => "furniture",
    }
}

fn push_piece(
    tris: &mut Vec<Tri3D>,
    piece: &Piece,
    group_of: &dyn Fn([f32; 3], [f32; 3], [f32; 3]) -> u8,
    origin: u8,
    is_surface: bool,
    cull_back: bool,
) {
    for ps in piece.mesh.positions.chunks_exact(3) {
        let g = group_of(ps[0], ps[1], ps[2]);
        if g == UNKNOWN {
            continue;
        }
        tris.push(Tri3D { p: [ps[0], ps[1], ps[2]], group: g, origin, is_surface, cull_back });
    }
}

fn emit_tree_mesh(b: &mut Builder, map: &Map, d: &SceneDef, g_grid: Option<&Grid>, tree_indices: &[usize]) {
    let trunk_paint = Paint::new(d.tree.as_str(), [90, 70, 50]);
    let crown_paint = Paint::new(d.tree.as_str(), [60, 110, 50]);
    let ground = |p: Pt| g_grid.map_or(0.0, |g| g.at(p));
    b.stand(Some(0.0));
    for &ti in tree_indices {
        let t = &map.trees[ti];
        let gz = ground(t.p);
        let r = (t.trunk * 0.5).max(d.trunk_radius).min(0.8);
        let cb = t.crown_base.max(0.5).min(t.height * 0.85);
        b.cylinder(t.p, r, gz, gz + cb + 0.4, 6, &trunk_paint);
        let cr = (t.crown * 0.5).max(0.5);
        let ch = (t.height - cb).max(0.8);
        let z0 = gz + cb;
        let z1 = z0 + ch;
        let outline: &[[f64; 2]] = if matches!(t.form.as_str(), "conifer" | "pyramidal" | "columnar") {
            &[[0.0, 0.25], [0.2, 1.0], [0.6, 0.65], [1.0, 0.05]]
        } else {
            &[[0.0, 0.25], [0.35, 0.92], [0.65, 1.0], [0.9, 0.65], [1.0, 0.1]]
        };
        b.revolve(t.p, cr, z0, z1, outline, 8, &crown_paint);
    }
    b.stand(None);
}

fn emit_shrub_mesh(b: &mut Builder, map: &Map, d: &SceneDef, g_grid: Option<&Grid>, shrub_indices: &[usize]) {
    let paint = Paint::new(d.shrub.as_str(), [70, 125, 45]);
    let ground = |p: Pt| g_grid.map_or(0.0, |g| g.at(p));
    b.stand(Some(0.0));
    for &si in shrub_indices {
        let sh = &map.shrubs[si];
        let Some(ring) = sh.rings.first() else { continue };
        let z0 = ring.first().map_or(0.0, |p| ground(*p));
        let z1 = z0 + sh.height.max(0.4);
        let poly: Vec<&Vec<Pt>> = sh.rings.iter().collect();
        b.prism(&poly, z0, z1, &paint);
    }
    b.stand(None);
}

fn emit_glb_props(b: &mut Builder, map: &Map, d: &SceneDef, g_grid: Option<&Grid>, prop_indices: &[usize]) {
    let ground = |p: Pt| g_grid.map_or(0.0, |g| g.at(p));
    b.stand(Some(0.0));
    for &pi in prop_indices {
        let p = &map.props[pi];
        if !render_things::has_glb_prop(&p.kind) {
            continue;
        }
        let Some((grp, rad)) = d.prop.get(&p.kind) else { continue };
        if grp == "ignore" || *rad <= 0.0 {
            continue;
        }
        let gz = ground(p.p);
        let h = if p.height > 0.2 {
            p.height
        } else if grp == "pole" {
            5.0
        } else {
            0.9
        };
        let paint = Paint::new(grp.as_str(), [160, 160, 160]);
        b.cylinder(p.p, *rad, gz, gz + h, 6, &paint);
    }
    b.stand(None);
}

impl Scene3D {
    pub fn build(map: &Map, area: Option<&ObservedArea>, d: &SceneDef, groups: &[String]) -> Result<Self> {
        let terrain_grid = crate::stage3::grid_from_map(map);
        let g = terrain_grid.as_ref();
        let mut tris: Vec<Tri3D> = Vec::new();
        let sky_group = group_idx(groups, &d.sky);
        let ignore_group = group_idx(groups, "ignore");

        let driveways: Vec<&Vec<Vec<Pt>>> = map.surfaces.iter().filter(|s| s.kind == "driveway").map(|s| &s.rings).collect();
        let concrete_roads: Vec<&Vec<Vec<Pt>>> = map.surfaces.iter().filter(|s| s.kind == "concrete_road").map(|s| &s.rings).collect();

        let obs_terrain = area.is_none_or(|a| a.terrain.is_some());
        let mut obs_ground = Map {
            meta: map.meta.clone(),
            streets: map.streets.clone(),
            bridges: map.bridges.clone(),
            rails: map.rails.clone(),
            tunnels: map.tunnels.clone(),
            underpasses: map.underpasses.clone(),
            steps: map.steps.clone(),
            backdrop: map.backdrop.clone(),
            terrain: if obs_terrain { map.terrain.clone() } else { None },
            ..Default::default()
        };
        let mut fill_ground = Map {
            meta: map.meta.clone(),
            terrain: if obs_terrain { None } else { map.terrain.clone() },
            ..Default::default()
        };
        for s in &map.surfaces {
            let filled = !s.filled_by.is_empty() || s.source == "fill";
            if filled {
                fill_ground.surfaces.push(s.clone());
            } else {
                obs_ground.surfaces.push(s.clone());
            }
        }
        for c in &map.curbs {
            if !c.filled_by.is_empty() || c.inferred {
                fill_ground.curbs.push(c.clone());
            } else {
                obs_ground.curbs.push(c.clone());
            }
        }
        for mk in &map.markings {
            if !mk.filled_by.is_empty() || mk.inferred {
                fill_ground.markings.push(mk.clone());
            } else {
                obs_ground.markings.push(mk.clone());
            }
        }

        let obs_ground_pieces = render_ground::pieces(&obs_ground, g)?;
        let fill_ground_pieces = if fill_ground.surfaces.is_empty() && fill_ground.curbs.is_empty() && fill_ground.markings.is_empty() && fill_ground.terrain.is_none() {
            Vec::new()
        } else {
            render_ground::pieces(&fill_ground, g)?
        };

        for (origin, pieces) in [(ORIGIN_OBSERVED, &obs_ground_pieces), (ORIGIN_FILLED, &fill_ground_pieces)] {
            for piece in pieces {
                let mat = piece.material.as_str();
                if mat == "ground" && origin == ORIGIN_FILLED && obs_terrain {
                    continue;
                }
                push_piece(
                    &mut tris,
                    piece,
                    &|a, b, c| {
                        let cx = (a[0] + b[0] + c[0]) as f64 / 3.0;
                        let cy = (a[1] + b[1] + c[1]) as f64 / 3.0;
                        let gname = ground_material_group(mat, cx, cy, &driveways, &concrete_roads, d);
                        if gname == "ignore" {
                            ignore_group
                        } else {
                            group_idx(groups, gname)
                        }
                    },
                    origin,
                    true,
                    mat == "bridge",
                );
            }
        }

        let mut obs_buildings = Vec::new();
        let mut fill_buildings = Vec::new();
        for b in &map.buildings {
            if building_is_observed(b, area) {
                obs_buildings.push(b.clone());
            } else {
                fill_buildings.push(b.clone());
            }
        }
        for (origin, buildings) in [(ORIGIN_OBSERVED, obs_buildings), (ORIGIN_FILLED, fill_buildings)] {
            if buildings.is_empty() {
                continue;
            }
            let bm = Map { meta: map.meta.clone(), season: map.season.clone(), buildings, ..Default::default() };
            if let Ok(pieces) = render_buildings::exterior_pieces_in(&bm, g, None) {
                let b_grp = group_idx(groups, &d.building);
                let veg_grp = group_idx(groups, &d.tree);
                for piece in &pieces {
                    let is_veg = matches!(piece.material.as_str(), "foliage" | "foliage/oval");
                    let grp = if is_veg { veg_grp } else { b_grp };
                    push_piece(&mut tris, piece, &|_, _, _| grp, origin, false, false);
                }
            }
        }

        let mut barrier_buckets: HashMap<(u8, String), Vec<map::schema::Barrier>> = HashMap::new();
        for br in &map.barriers {
            let Some(bg) = barrier_group(d, br) else { continue };
            let origin = if !br.filled_by.is_empty() || br.inferred || br.source == "fill" {
                ORIGIN_FILLED
            } else {
                ORIGIN_OBSERVED
            };
            barrier_buckets.entry((origin, bg.to_string())).or_default().push(br.clone());
        }
        for ((origin, bg), barriers) in barrier_buckets {
            let bm = Map { meta: map.meta.clone(), barriers, terrain: map.terrain.clone(), ..Default::default() };
            for piece in &render_things::pieces(&bm, g)? {
                let gname = thing_material_group(&piece.material, Some(&bg), false, d);
                let grp = group_idx(groups, gname);
                push_piece(&mut tris, piece, &|_, _, _| grp, origin, false, false);
            }
        }

        let mut obs_props = Vec::new();
        let mut obs_signs = Vec::new();
        let mut fill_props = Vec::new();
        let mut fill_signs = Vec::new();
        let mut obs_glb_props = Vec::new();
        let mut fill_glb_props = Vec::new();
        let is_sign_kind = |k: &str| k == "sign" || k.ends_with("_sign");
        for (pi, pr) in map.props.iter().enumerate() {
            let filled = !pr.filled_by.is_empty() || pr.inferred || pr.source == "fill";
            if render_things::has_glb_prop(&pr.kind) {
                if filled { fill_glb_props.push(pi); } else { obs_glb_props.push(pi); }
            } else if is_sign_kind(&pr.kind) {
                if filled { fill_signs.push(pr.clone()); } else { obs_signs.push(pr.clone()); }
            } else if filled {
                fill_props.push(pr.clone());
            } else {
                obs_props.push(pr.clone());
            }
        }
        for (origin, is_sign, props, wires) in [
            (ORIGIN_OBSERVED, false, obs_props, map.wires.clone()),
            (ORIGIN_OBSERVED, true, obs_signs, Vec::new()),
            (ORIGIN_FILLED, false, fill_props, Vec::new()),
            (ORIGIN_FILLED, true, fill_signs, Vec::new()),
        ] {
            if props.is_empty() && wires.is_empty() {
                continue;
            }
            let pm = Map { meta: map.meta.clone(), props, wires, bridges: map.bridges.clone(), terrain: map.terrain.clone(), ..Default::default() };
            for piece in &render_things::pieces(&pm, g)? {
                let gname = thing_material_group(&piece.material, None, is_sign, d);
                let grp = if gname == "ignore" { ignore_group } else { group_idx(groups, gname) };
                push_piece(&mut tris, piece, &|_, _, _| grp, origin, false, false);
            }
        }

        let (mut obs_trees, mut fill_trees) = (Vec::new(), Vec::new());
        for (ti, t) in map.trees.iter().enumerate() {
            if !t.filled_by.is_empty() || t.inferred || t.source == "fill" {
                fill_trees.push(ti);
            } else {
                obs_trees.push(ti);
            }
        }
        let (mut obs_shrubs, mut fill_shrubs) = (Vec::new(), Vec::new());
        for (si, sh) in map.shrubs.iter().enumerate() {
            if !sh.filled_by.is_empty() || sh.inferred || sh.source == "fill" {
                fill_shrubs.push(si);
            } else {
                obs_shrubs.push(si);
            }
        }

        for (origin, t_idx, s_idx, p_idx) in [
            (ORIGIN_OBSERVED, obs_trees, obs_shrubs, obs_glb_props),
            (ORIGIN_FILLED, fill_trees, fill_shrubs, fill_glb_props),
        ] {
            let mut b = Builder::new(None);
            emit_tree_mesh(&mut b, map, d, g, &t_idx);
            emit_shrub_mesh(&mut b, map, d, g, &s_idx);
            emit_glb_props(&mut b, map, d, g, &p_idx);
            for piece in &b.finish() {
                let grp = group_idx(groups, &piece.material);
                push_piece(&mut tris, piece, &|_, _, _| grp, origin, false, false);
            }
        }

        let cell = 16.0;
        let smax = ((map.meta.half_size + 32.0) / cell).floor() as i32;
        let smin = -smax;
        let mut grid_idx: HashMap<(i32, i32), Vec<u32>> = HashMap::new();
        let mut global_tris: Vec<u32> = Vec::new();
        let mut surf_grid: HashMap<(i32, i32), Vec<u32>> = HashMap::new();
        let ground_grp = group_idx(groups, "terrain");
        let road_grp = group_idx(groups, "road");
        let sw_grp = group_idx(groups, "sidewalk");
        let drv_grp = group_idx(groups, "driveway");
        let pav_grp = group_idx(groups, "paved other");
        let bld_grp = group_idx(groups, &d.building);

        for (ti, t) in tris.iter().enumerate() {
            let x0 = t.p[0][0].min(t.p[1][0]).min(t.p[2][0]) as f64;
            let x1 = t.p[0][0].max(t.p[1][0]).max(t.p[2][0]) as f64;
            let y0 = t.p[0][1].min(t.p[1][1]).min(t.p[2][1]) as f64;
            let y1 = t.p[0][1].max(t.p[1][1]).max(t.p[2][1]) as f64;
            let ix0 = (x0 / cell).floor() as i32;
            let ix1 = (x1 / cell).floor() as i32;
            let iy0 = (y0 / cell).floor() as i32;
            let iy1 = (y1 / cell).floor() as i32;
            if (ix1 - ix0 + 1) * (iy1 - iy0 + 1) > 64 {
                global_tris.push(ti as u32);
            } else {
                for gy in iy0..=iy1 {
                    for gx in ix0..=ix1 {
                        grid_idx.entry((gx, gy)).or_default().push(ti as u32);
                    }
                }
            }
            if t.is_surface
                && (t.group == ground_grp || t.group == road_grp || t.group == sw_grp || t.group == drv_grp || t.group == pav_grp || t.group == bld_grp)
                && ix1 >= smin
                && ix0 <= smax
                && iy1 >= smin
                && iy0 <= smax
            {
                for gy in iy0.max(smin)..=iy1.min(smax) {
                    for gx in ix0.max(smin)..=ix1.min(smax) {
                        surf_grid.entry((gx, gy)).or_default().push(ti as u32);
                    }
                }
            }
        }

        Ok(Scene3D {
            tris,
            grid_idx,
            global_tris,
            cell,
            terrain_grid,
            surf_grid,
            sky_group,
            reach: d.reach,
        })
    }

    pub fn ground_or_deck_at(&self, map: &Map, p: Pt) -> f64 {
        for br in &map.bridges {
            if br.line.len() >= 2 && br.deck.len() == br.line.len() && inside_rings(&br.rings, p) {
                let base = |q: Pt| self.terrain_grid.as_ref().map_or(0.0, |g| g.at(q));
                let mut best = (f64::MAX, 0.0);
                for (i, s) in br.line.windows(2).enumerate() {
                    let (a, b) = (s[0], s[1]);
                    let d = [b[0] - a[0], b[1] - a[1]];
                    let l2 = d[0] * d[0] + d[1] * d[1];
                    let t = if l2 > 0.0 { (((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / l2).clamp(0.0, 1.0) } else { 0.0 };
                    let q = [a[0] + d[0] * t, a[1] + d[1] * t];
                    let dist = (p[0] - q[0]).hypot(p[1] - q[1]);
                    if dist < best.0 {
                        let (za, zb) = (base(a) + br.deck[i], base(b) + br.deck[i + 1]);
                        best = (dist, za + t * (zb - za));
                    }
                }
                return best.1;
            }
        }
        let key = ((p[0] / self.cell).floor() as i32, (p[1] / self.cell).floor() as i32);
        let mut best = self.terrain_grid.as_ref().map_or(0.0, |g| g.at(p));
        if let Some(list) = self.surf_grid.get(&key) {
            for &ti in list {
                let t = &self.tris[ti as usize];
                if let Some(z) = tri_z_xy(&t.p, p) {
                    if z > best && z < best + 0.5 {
                        best = z;
                    }
                }
            }
        }
        best
    }

    pub fn render(&self, eye: [f64; 3], yaw_deg: f64, pitch_deg: f64, roll_deg: f64, hfov_deg: f64, near: f64, w: usize, h: usize) -> RenderBuf {
        let mut group = vec![self.sky_group; w * h];
        let mut origin = vec![ORIGIN_SKY; w * h];
        let mut depth = vec![f32::INFINITY; w * h];

        let (yaw, pitch, roll, hfov) = (yaw_deg.to_radians(), pitch_deg.to_radians(), roll_deg.to_radians(), hfov_deg.to_radians());
        let (sy, cy) = yaw.sin_cos();
        let (sp, cp) = pitch.sin_cos();
        let (sr, cr) = roll.sin_cos();
        let fwd = [sy * cp, cy * cp, sp];
        let right0 = [cy, -sy, 0.0];
        let up0 = [-sy * sp, -cy * sp, cp];
        let right = [right0[0] * cr + up0[0] * sr, right0[1] * cr + up0[1] * sr, right0[2] * cr + up0[2] * sr];
        let up = [up0[0] * cr - right0[0] * sr, up0[1] * cr - right0[1] * sr, up0[2] * cr - right0[2] * sr];
        let f = (w as f64 * 0.5) / (hfov * 0.5).tan();
        let hw = w as f64 * 0.5;
        let hh = h as f64 * 0.5;

        let reach = self.reach;
        let c0 = ((eye[0] - reach) / self.cell).floor() as i32;
        let c1 = ((eye[0] + reach) / self.cell).floor() as i32;
        let r0 = ((eye[1] - reach) / self.cell).floor() as i32;
        let r1 = ((eye[1] + reach) / self.cell).floor() as i32;
        let mut seen: HashMap<u32, ()> = HashMap::new();
        let mut cands: Vec<u32> = Vec::with_capacity(self.global_tris.len() + 4096);
        for &ti in &self.global_tris {
            seen.insert(ti, ());
            cands.push(ti);
        }
        let fwd2 = [sy, cy];
        let half_cos = ((hfov * 0.5) + 0.35).cos();
        for gy in r0..=r1 {
            let cy_cell = (gy as f64 + 0.5) * self.cell - eye[1];
            for gx in c0..=c1 {
                let cx_cell = (gx as f64 + 0.5) * self.cell - eye[0];
                let dist = cx_cell.hypot(cy_cell);
                if dist > reach + self.cell {
                    continue;
                }
                if dist > self.cell * 1.5 && (cx_cell * fwd2[0] + cy_cell * fwd2[1]) / dist < half_cos {
                    continue;
                }
                if let Some(list) = self.grid_idx.get(&(gx, gy)) {
                    for &ti in list {
                        if seen.insert(ti, ()).is_none() {
                            cands.push(ti);
                        }
                    }
                }
            }
        }

        let to_cam = |p: [f32; 3]| -> [f64; 3] {
            let d = [p[0] as f64 - eye[0], p[1] as f64 - eye[1], p[2] as f64 - eye[2]];
            [
                d[0] * right[0] + d[1] * right[1] + d[2] * right[2],
                d[0] * up[0] + d[1] * up[1] + d[2] * up[2],
                d[0] * fwd[0] + d[1] * fwd[1] + d[2] * fwd[2],
            ]
        };

        let near_f = near.max(0.05);
        for &ti in &cands {
            let t = &self.tris[ti as usize];
            if t.cull_back {
                let ab = [t.p[1][0] as f64 - t.p[0][0] as f64, t.p[1][1] as f64 - t.p[0][1] as f64, t.p[1][2] as f64 - t.p[0][2] as f64];
                let ac = [t.p[2][0] as f64 - t.p[0][0] as f64, t.p[2][1] as f64 - t.p[0][1] as f64, t.p[2][2] as f64 - t.p[0][2] as f64];
                let n = [ab[1] * ac[2] - ab[2] * ac[1], ab[2] * ac[0] - ab[0] * ac[2], ab[0] * ac[1] - ab[1] * ac[0]];
                let view = [eye[0] - t.p[0][0] as f64, eye[1] - t.p[0][1] as f64, eye[2] - t.p[0][2] as f64];
                if n[0] * view[0] + n[1] * view[1] + n[2] * view[2] <= 0.0 {
                    continue;
                }
            }
            let c0 = to_cam(t.p[0]);
            let c1 = to_cam(t.p[1]);
            let c2 = to_cam(t.p[2]);
            if c0[2] < near_f && c1[2] < near_f && c2[2] < near_f {
                continue;
            }
            if c0[2] > reach && c1[2] > reach && c2[2] > reach {
                continue;
            }
            let mut clipped = [[0.0; 3]; 4];
            let mut n_clip = 0usize;
            let src = [c0, c1, c2];
            for k in 0..3 {
                let a = src[k];
                let b = src[(k + 1) % 3];
                let fa = a[2] - near_f;
                let fb = b[2] - near_f;
                if fa >= 0.0 {
                    clipped[n_clip] = a;
                    n_clip += 1;
                }
                if (fa >= 0.0) != (fb >= 0.0) {
                    let u = fa / (fa - fb);
                    clipped[n_clip] = [a[0] + (b[0] - a[0]) * u, a[1] + (b[1] - a[1]) * u, near_f];
                    n_clip += 1;
                }
            }
            if n_clip < 3 {
                continue;
            }
            let proj = |v: [f64; 3]| -> [f64; 3] { [hw + f * (v[0] / v[2]), hh - f * (v[1] / v[2]), v[2]] };
            let s0 = proj(clipped[0]);
            for k in 1..n_clip - 1 {
                let s1 = proj(clipped[k]);
                let s2 = proj(clipped[k + 1]);
                raster_tri(s0, s1, s2, w, h, t.group, t.origin, &mut group, &mut origin, &mut depth);
            }
        }

        RenderBuf { group, origin, depth }
    }
}

fn tri_z_xy(p: &[[f32; 3]; 3], q: Pt) -> Option<f64> {
    let (ax, ay, az) = (p[0][0] as f64, p[0][1] as f64, p[0][2] as f64);
    let (bx, by, bz) = (p[1][0] as f64, p[1][1] as f64, p[1][2] as f64);
    let (cx, cy, cz) = (p[2][0] as f64, p[2][1] as f64, p[2][2] as f64);
    let det = (by - cy) * (ax - cx) + (cx - bx) * (ay - cy);
    if det.abs() < 1e-10 {
        return None;
    }
    let w0 = ((by - cy) * (q[0] - cx) + (cx - bx) * (q[1] - cy)) / det;
    let w1 = ((cy - ay) * (q[0] - cx) + (ax - cx) * (q[1] - cy)) / det;
    let w2 = 1.0 - w0 - w1;
    if w0 >= -1e-4 && w1 >= -1e-4 && w2 >= -1e-4 {
        Some(w0 * az + w1 * bz + w2 * cz)
    } else {
        None
    }
}

#[allow(clippy::too_many_arguments)]
fn raster_tri(
    a: [f64; 3],
    b: [f64; 3],
    c: [f64; 3],
    w: usize,
    h: usize,
    grp: u8,
    org: u8,
    out_grp: &mut [u8],
    out_org: &mut [u8],
    out_z: &mut [f32],
) {
    let area = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
    if area.abs() < 1e-5 {
        return;
    }
    let inv = 1.0 / area;
    let min_x = (a[0].min(b[0]).min(c[0]).floor() as i64).clamp(0, w as i64 - 1) as usize;
    let max_x = (a[0].max(b[0]).max(c[0]).ceil() as i64).clamp(0, w as i64 - 1) as usize;
    let min_y = (a[1].min(b[1]).min(c[1]).floor() as i64).clamp(0, h as i64 - 1) as usize;
    let max_y = (a[1].max(b[1]).max(c[1]).ceil() as i64).clamp(0, h as i64 - 1) as usize;
    let sign = if area > 0.0 { 1.0 } else { -1.0 };
    for py in min_y..=max_y {
        let y = py as f64 + 0.5;
        let row = py * w;
        for px in min_x..=max_x {
            let x = px as f64 + 0.5;
            let e0 = ((c[0] - b[0]) * (y - b[1]) - (c[1] - b[1]) * (x - b[0])) * sign;
            let e1 = ((a[0] - c[0]) * (y - c[1]) - (a[1] - c[1]) * (x - c[0])) * sign;
            let e2 = ((b[0] - a[0]) * (y - a[1]) - (b[1] - a[1]) * (x - a[0])) * sign;
            if e0 >= 0.0 && e1 >= 0.0 && e2 >= 0.0 {
                let w0 = e0 * sign * inv;
                let w1 = e1 * sign * inv;
                let w2 = 1.0 - w0 - w1;
                let z = (w0 * a[2] + w1 * b[2] + w2 * c[2]) as f32;
                let idx = row + px;
                if z < out_z[idx] {
                    out_z[idx] = z;
                    out_grp[idx] = grp;
                    out_org[idx] = org;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::area::{ObservedArea, ObservedBuilding};
    use map::schema::{Bridge, Building, Surface, Terrain};

    #[test]
    fn scene3d_renders_bridge_and_separates_observed_vs_filled() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let d: super::super::Def = map::defs::load("photos").unwrap();
        let mut groups: Vec<String> = d.scene.surface.values().chain(d.scene.barrier.values()).chain(d.scene.prop.values().map(|v| &v.0)).cloned().collect();
        for x in [&d.scene.building, &d.scene.tree, &d.scene.shrub, &d.scene.marking, &d.scene.sky] {
            groups.push(x.clone());
        }
        groups.sort();
        groups.dedup();

        let obs_ring = vec![[-6.0, 20.0], [0.0, 20.0], [0.0, 26.0], [-6.0, 26.0], [-6.0, 20.0]];
        let fill_ring = vec![[1.0, 20.0], [7.0, 20.0], [7.0, 26.0], [1.0, 26.0], [1.0, 20.0]];
        let bridge_ring = vec![[-4.0, -10.0], [4.0, -10.0], [4.0, 10.0], [-4.0, 10.0], [-4.0, -10.0]];
        let map = Map {
            meta: map::schema::Meta { half_size: 40.0, ..Default::default() },
            terrain: Some(Terrain { cell: 2.0, x0: -40.0, y0: -40.0, nx: 41, ny: 41, datum: 0.0, z: vec![0.0; 41 * 41], filled: vec![] }),
            surfaces: vec![Surface { kind: "asphalt".into(), rings: vec![vec![[-5.0, -40.0], [5.0, -40.0], [5.0, 40.0], [-5.0, 40.0], [-5.0, -40.0]]], ..Default::default() }],
            bridges: vec![Bridge { kind: "road".into(), rings: vec![bridge_ring], line: vec![[0.0, -10.0], [0.0, 10.0]], deck: vec![4.0, 4.0], ..Default::default() }],
            buildings: vec![
                Building { id: 0, fid: "b0".into(), class: "house".into(), rings: vec![obs_ring.clone()], base: 0.0, eave: 8.0, ridge: 10.0, levels: 2.0, roof: "gabled".into(), roof_dir: [1.0, 0.0], ground: Some(0.0), ..Default::default() },
                Building { id: 1, fid: "b1".into(), class: "house".into(), rings: vec![fill_ring], base: 0.0, eave: 8.0, ridge: 10.0, levels: 2.0, roof: "gabled".into(), roof_dir: [1.0, 0.0], ground: Some(0.0), filled: vec!["eave".into(), "roof".into()], ..Default::default() },
            ],
            ..Default::default()
        };
        let area = ObservedArea {
            buildings: vec![ObservedBuilding { id: 0, fid: "b0".into(), rings: vec![obs_ring], eave: Some(8.0), ..Default::default() }],
            terrain: Some(map::area::ObservedTerrain { cell: 2.0, x0: -40.0, y0: -40.0, nx: 41, ny: 41, datum: 0.0, z: vec![Some(0.0); 41 * 41], source: "dem".into() }),
            ..Default::default()
        };
        let scene = Scene3D::build(&map, Some(&area), &d.scene, &groups).unwrap();
        let gz = scene.ground_or_deck_at(&map, [0.0, 0.0]);
        assert!((gz - 4.0).abs() < 0.05, "expected bridge deck z ~4.0 m, got {gz}");
        let buf = scene.render([0.0, 0.0, gz + 1.5], 0.0, 0.0, 0.0, 70.0, 0.1, 160, 90);
        let b_grp = group_idx(&groups, &d.scene.building);
        let obs_b_px = buf.group.iter().zip(&buf.origin).filter(|(&g, &o)| g == b_grp && o == ORIGIN_OBSERVED).count();
        let fill_b_px = buf.group.iter().zip(&buf.origin).filter(|(&g, &o)| g == b_grp && o == ORIGIN_FILLED).count();
        assert!(obs_b_px > 20 && fill_b_px > 20, "expected both observed ({obs_b_px}) and filled ({fill_b_px}) building pixels");
    }

    #[test]
    fn scene3d_groups_non_glb_signs_under_sign_without_misclassifying_furniture() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let d: super::super::Def = map::defs::load("photos").unwrap();
        let mut groups: Vec<String> = d.scene.surface.values().chain(d.scene.barrier.values()).chain(d.scene.prop.values().map(|v| &v.0)).cloned().collect();
        for x in [&d.scene.building, &d.scene.tree, &d.scene.shrub, &d.scene.marking, &d.scene.sky, "ignore"] {
            if !groups.iter().any(|g| g == x) {
                groups.push(x.into());
            }
        }
        groups.sort();
        groups.dedup();
        assert_eq!(thing_material_group("frame", None, true, &d.scene), "sign");
        assert_eq!(thing_material_group("prop", None, true, &d.scene), "pole");
        assert_eq!(thing_material_group("frame", None, false, &d.scene), "furniture");

        let map = Map {
            meta: map::schema::Meta { half_size: 40.0, ..Default::default() },
            terrain: Some(Terrain { cell: 2.0, x0: -40.0, y0: -40.0, nx: 41, ny: 41, datum: 0.0, z: vec![0.0; 41 * 41], filled: vec![] }),
            props: vec![
                map::schema::Prop { kind: "no_entry_sign".into(), p: [-2.0, 8.0], yaw: std::f64::consts::PI, height: 2.2, text: String::new(), source: "osm".into(), inferred: false, attrs: Default::default(), filled_by: String::new() },
                map::schema::Prop { kind: "parking_sign".into(), p: [2.0, 8.0], yaw: std::f64::consts::PI, height: 2.2, text: "P".into(), source: "osm".into(), inferred: false, attrs: Default::default(), filled_by: String::new() },
                map::schema::Prop { kind: "barrier_post".into(), p: [0.0, 8.0], yaw: std::f64::consts::PI, height: 0.95, text: String::new(), source: "osm".into(), inferred: false, attrs: Default::default(), filled_by: String::new() },
            ],
            ..Default::default()
        };
        let scene = Scene3D::build(&map, None, &d.scene, &groups).unwrap();
        let buf = scene.render([0.0, 0.0, 1.5], 0.0, 0.0, 0.0, 70.0, 0.1, 160, 90);
        let sign_grp = group_idx(&groups, "sign");
        let pole_grp = group_idx(&groups, "pole");
        let sign_px = buf.group.iter().filter(|&&g| g == sign_grp).count();
        let pole_px = buf.group.iter().filter(|&&g| g == pole_grp).count();
        assert!(sign_px > 5, "expected non-GLB sign face pixels, got {sign_px}");
        assert!(pole_px > 5, "expected pole pixels from sign/post, got {pole_px}");
    }
}
