use map::schema::{Map, Pt, Terrain};
use map::scan::scan_fill;
use rayon::prelude::*;
use serde::Deserialize;
use std::collections::BTreeMap;

pub const UNKNOWN: u8 = u8::MAX;

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct SceneDef {
    pub cell: f64,
    pub reach: f64,
    pub surface: BTreeMap<String, String>,
    pub barrier: BTreeMap<String, String>,
    pub barrier_form: BTreeMap<String, String>,
    pub building: String,
    pub tree: String,
    pub shrub: String,
    pub marking: String,
    pub sky: String,
    pub trunk_radius: f64,
    pub barrier_width: BTreeMap<String, f64>,
    pub hipped: String,
    pub prop: BTreeMap<String, (String, f64)>,
}

pub fn barrier_group<'a>(d: &'a SceneDef, b: &map::schema::Barrier) -> Option<&'a str> {
    d.barrier_form.get(&b.form).or_else(|| d.barrier.get(&b.kind)).map(String::as_str)
}

pub struct Scene {
    pub groups: Vec<String>,
    nx: usize,
    ny: usize,
    x0: f64,
    y0: f64,
    cell: f64,
    reach: f64,
    ground: Vec<u8>,
    gz: Vec<f32>,
    terrain: Option<Terrain>,
    solid_top: Vec<f32>,
    solid: Vec<u8>,
    crown_lo: Vec<f32>,
    crown_hi: Vec<f32>,
    max_top: f64,
    sky: u8,
    tree: u8,
}

fn gid(groups: &mut Vec<String>, g: &str) -> u8 {
    if let Some(i) = groups.iter().position(|x| x == g) {
        return i as u8;
    }
    groups.push(g.to_string());
    (groups.len() - 1) as u8
}

impl Scene {
    pub fn new(map: &Map, d: &SceneDef, groups: &mut Vec<String>) -> anyhow::Result<Scene> {
        let half = map.meta.half_size;
        let n = (2.0 * half / d.cell).ceil() as usize;
        let (x0, y0) = (-half, -half);
        let mut s = Scene {
            groups: vec![],
            nx: n,
            ny: n,
            x0,
            y0,
            cell: d.cell,
            reach: d.reach,
            ground: vec![UNKNOWN; n * n],
            gz: vec![0.0; n * n],
            terrain: map.terrain.clone(),
            solid_top: vec![f32::MIN; n * n],
            solid: vec![UNKNOWN; n * n],
            crown_lo: vec![0.0; n * n],
            crown_hi: vec![0.0; n * n],
            max_top: 0.0,
            sky: gid(groups, &d.sky),
            tree: UNKNOWN,
        };
        let px = |p: &Pt| ((p[0] - x0) / d.cell, (y0 + n as f64 * d.cell - p[1]) / d.cell);
        let idx = |x: i64, y: i64| y as usize * n + x as usize;
        let ni = n as i64;
        if let Some(t) = &map.terrain {
            for y in 0..n {
                for x in 0..n {
                    s.gz[y * n + x] = t.at([x0 + (x as f64 + 0.5) * d.cell, y0 + n as f64 * d.cell - (y as f64 + 0.5) * d.cell]) as f32;
                }
            }
        }
        let ground_at = |p: Pt| map.terrain.as_ref().map_or(0.0, |t| t.at(p));
        for sf in &map.surfaces {
            let g = d.surface.get(&sf.kind).ok_or_else(|| anyhow::anyhow!("photos.toml [scene.surface] has no group for surface {}", sf.kind))?;
            let g = if g == "ignore" { UNKNOWN } else { gid(groups, g) };
            let rs: Vec<Vec<(f64, f64)>> = sf.rings.iter().map(|r| r.iter().map(px).collect()).collect();
            scan_fill(&rs, ni, ni, |x, y| s.ground[idx(x, y)] = g);
        }
        let mg = gid(groups, &d.marking);
        for mk in &map.markings {
            let r = (mk.width / 2.0 / d.cell).max(0.5);
            let mut start = 0.0;
            for seg in mk.line.windows(2) {
                let len = ((seg[1][0] - seg[0][0]).powi(2) + (seg[1][1] - seg[0][1]).powi(2)).sqrt();
                let steps = (len / (d.cell * 0.5)).ceil().max(1.0) as usize;
                for k in 0..=steps {
                    let t = k as f64 / steps as f64;
                    let at = start + t * len;
                    if mk.dash[0] > 0.0 && at.rem_euclid(mk.dash[0] + mk.dash[1]) > mk.dash[0] {
                        continue;
                    }
                    let (cx, cy) = px(&[seg[0][0] + (seg[1][0] - seg[0][0]) * t, seg[0][1] + (seg[1][1] - seg[0][1]) * t]);
                    for yy in (cy - r).floor() as i64..=(cy + r).floor() as i64 {
                        for xx in (cx - r).floor() as i64..=(cx + r).floor() as i64 {
                            if xx >= 0 && yy >= 0 && xx < ni && yy < ni {
                                s.ground[idx(xx, yy)] = mg;
                            }
                        }
                    }
                }
                start += len;
            }
        }
        let bg = gid(groups, &d.building);
        for b in &map.buildings {
            let pts: Vec<Pt> = b.rings.iter().flatten().copied().collect();
            if pts.is_empty() {
                continue;
            }
            let c = [pts.iter().map(|p| p[0]).sum::<f64>() / pts.len() as f64, pts.iter().map(|p| p[1]).sum::<f64>() / pts.len() as f64];
            let dir = b.roof_dir;
            let nrm = [-dir[1], dir[0]];
            let hs = pts.iter().map(|p| ((p[0] - c[0]) * nrm[0] + (p[1] - c[1]) * nrm[1]).abs()).fold(0.0, f64::max).max(d.cell);
            let hl = pts.iter().map(|p| ((p[0] - c[0]) * dir[0] + (p[1] - c[1]) * dir[1]).abs()).fold(0.0, f64::max).max(d.cell);
            let hipped = map::claims::matches(Some(&b.roof), &d.hipped);
            let rise = (b.ridge - b.eave).max(0.0);
            let g0 = pts.iter().map(|p| ground_at(*p)).sum::<f64>() / pts.len() as f64;
            let rs: Vec<Vec<(f64, f64)>> = b.rings.iter().map(|r| r.iter().map(px).collect()).collect();
            let (cell, sx0, sy1) = (d.cell, x0, y0 + n as f64 * d.cell);
            scan_fill(&rs, ni, ni, |x, y| {
                let p = [sx0 + (x as f64 + 0.5) * cell, sy1 - (y as f64 + 0.5) * cell];
                let (dx, dy) = (p[0] - c[0], p[1] - c[1]);
                let across = 1.0 - (dx * nrm[0] + dy * nrm[1]).abs() / hs;
                let along = (hl - (dx * dir[0] + dy * dir[1]).abs()) / hs;
                let k = if hipped { across.min(along) } else { across }.clamp(0.0, 1.0);
                let top = g0 + b.eave + rise * k;
                let i = idx(x, y);
                if top as f32 > s.solid_top[i] {
                    s.solid_top[i] = top as f32;
                    s.solid[i] = bg;
                }
            });
            s.max_top = s.max_top.max(g0 + b.ridge);
        }
        for br in &map.barriers {
            let g = barrier_group(d, br).unwrap_or("ignore");
            if g == "ignore" {
                continue;
            }
            let g = gid(groups, g);
            let w = d.barrier_width.get(&br.kind).copied().unwrap_or(d.cell);
            let mut start = 0.0;
            for seg in br.line.windows(2) {
                let len = ((seg[1][0] - seg[0][0]).powi(2) + (seg[1][1] - seg[0][1]).powi(2)).sqrt();
                let seg_start = start;
                start += len;
                let steps = (len / (d.cell * 0.5)).ceil().max(1.0) as usize;
                for k in 0..=steps {
                    let t = k as f64 / steps as f64;
                    let at = seg_start + t * len;
                    if br.gates.iter().any(|gt| at >= gt.from && at <= gt.to) {
                        continue;
                    }
                    let p = [seg[0][0] + (seg[1][0] - seg[0][0]) * t, seg[0][1] + (seg[1][1] - seg[0][1]) * t];
                    let (cx, cy) = px(&p);
                    let r = (w / 2.0 / d.cell).max(0.5);
                    for yy in (cy - r).floor() as i64..=(cy + r).floor() as i64 {
                        for xx in (cx - r).floor() as i64..=(cx + r).floor() as i64 {
                            if xx < 0 || yy < 0 || xx >= ni || yy >= ni {
                                continue;
                            }
                            let i = idx(xx, yy);
                            let top = s.gz[i] + br.height as f32;
                            if top > s.solid_top[i] {
                                s.solid_top[i] = top;
                                s.solid[i] = g;
                                s.max_top = s.max_top.max(top as f64);
                            }
                        }
                    }
                }
            }
        }
        for sh in &map.shrubs {
            let rs: Vec<Vec<(f64, f64)>> = sh.rings.iter().map(|r| r.iter().map(px).collect()).collect();
            let sg = gid(groups, &d.shrub);
            scan_fill(&rs, ni, ni, |x, y| {
                let i = idx(x, y);
                let top = s.gz[i] + sh.height as f32;
                if top > s.solid_top[i] {
                    s.solid_top[i] = top;
                    s.solid[i] = sg;
                    s.max_top = s.max_top.max(top as f64);
                }
            });
        }
        let tg = gid(groups, &d.tree);
        for t in &map.trees {
            let r = (t.crown / 2.0).max(d.cell);
            let rv = ((t.height - t.crown_base) / 2.0).max(d.cell);
            let g0 = ground_at(t.p);
            let zc = g0 + t.height - rv;
            let (cx, cy) = px(&t.p);
            let rc = r / d.cell;
            for yy in (cy - rc).floor() as i64..=(cy + rc).ceil() as i64 {
                for xx in (cx - rc).floor() as i64..=(cx + rc).ceil() as i64 {
                    if xx < 0 || yy < 0 || xx >= ni || yy >= ni {
                        continue;
                    }
                    let (ddx, ddy) = ((xx as f64 + 0.5 - cx) * d.cell, (yy as f64 + 0.5 - cy) * d.cell);
                    let q = 1.0 - (ddx * ddx + ddy * ddy) / (r * r);
                    let i = idx(xx, yy);
                    if q > 0.0 {
                        let hz = rv * q.sqrt();
                        let (lo, hi) = ((zc - hz) as f32, (zc + hz) as f32);
                        if s.crown_hi[i] <= s.crown_lo[i] {
                            s.crown_lo[i] = lo;
                            s.crown_hi[i] = hi;
                        } else {
                            s.crown_lo[i] = s.crown_lo[i].min(lo);
                            s.crown_hi[i] = s.crown_hi[i].max(hi);
                        }
                    }
                    if (ddx * ddx + ddy * ddy).sqrt() <= d.trunk_radius.max(d.cell / 2.0) && zc as f32 > s.solid_top[i] {
                        s.solid_top[i] = zc as f32;
                        s.solid[i] = tg;
                    }
                }
            }
            s.max_top = s.max_top.max(g0 + t.height);
        }
        for pr in &map.props {
            let Some((g, rad)) = d.prop.get(&pr.kind) else { anyhow::bail!("prop kind {:?} has no group in [scene.prop]", pr.kind) };
            let g = gid(groups, g);
            let (cx, cy) = px(&pr.p);
            let top = (ground_at(pr.p) + pr.height) as f32;
            let rc = rad.max(d.cell / 2.0) / d.cell;
            for yy in (cy - rc).floor() as i64..=(cy + rc).ceil() as i64 {
                for xx in (cx - rc).floor() as i64..=(cx + rc).ceil() as i64 {
                    if xx < 0 || yy < 0 || xx >= ni || yy >= ni {
                        continue;
                    }
                    let (ddx, ddy) = (xx as f64 + 0.5 - cx, yy as f64 + 0.5 - cy);
                    let i = idx(xx, yy);
                    if (ddx * ddx + ddy * ddy).sqrt() <= rc && top > s.solid_top[i] {
                        s.solid_top[i] = top;
                        s.solid[i] = g;
                    }
                }
            }
            s.max_top = s.max_top.max(top as f64);
        }
        s.tree = tg;
        s.groups = groups.clone();
        Ok(s)
    }

    pub fn ground_at(&self, p: Pt) -> f64 {
        self.terrain.as_ref().map_or(0.0, |t| t.at(p))
    }

    fn cell_of(&self, x: f64, y: f64) -> Option<usize> {
        let side = self.nx as f64 * self.cell;
        let (gx, gy) = ((x - self.x0) / self.cell, (self.y0 + side - y) / self.cell);
        (gx >= 0.0 && gy >= 0.0 && gx < self.nx as f64 && gy < self.ny as f64).then(|| gy as usize * self.nx + gx as usize)
    }

    fn march(&self, eye: [f64; 3], az: f64, el: f64, stop: &dyn Fn(usize, f64) -> bool) -> Result<(f64, usize), bool> {
        let (dx, dy) = (az.sin(), az.cos());
        let tz = el.tan();
        let step = self.cell * 0.5;
        let mut s = 0.0;
        while s < self.reach {
            let z = eye[2] + s * tz;
            if z > self.max_top && tz >= 0.0 {
                return Err(true);
            }
            let Some(i) = self.cell_of(eye[0] + dx * s, eye[1] + dy * s) else { return Err(false) };
            if stop(i, z) {
                return Ok((s, i));
            }
            if z <= self.gz[i] as f64 {
                let sh = if tz < 0.0 { ((eye[2] - self.gz[i] as f64) / -tz).clamp(s - step, s) } else { s };
                let j = self.cell_of(eye[0] + dx * sh, eye[1] + dy * sh).unwrap_or(i);
                return Ok((sh, j));
            }
            s += step;
        }
        Err(tz >= 0.0 && eye[2] + self.reach * tz > self.max_top)
    }

    pub fn cast(&self, eye: [f64; 3], az: f64, el: f64, tree: u8) -> u8 {
        let stop = |i: usize, z: f64| (self.solid[i] != UNKNOWN && z <= self.solid_top[i] as f64) || (self.crown_hi[i] > self.crown_lo[i] && z >= self.crown_lo[i] as f64 && z <= self.crown_hi[i] as f64);
        match self.march(eye, az, el, &stop) {
            Ok((s, i)) => {
                let z = eye[2] + s * el.tan();
                if self.solid[i] != UNKNOWN && z <= self.solid_top[i] as f64 && z > self.gz[i] as f64 {
                    self.solid[i]
                } else if self.crown_hi[i] > self.crown_lo[i] && z >= self.crown_lo[i] as f64 && z <= self.crown_hi[i] as f64 {
                    tree
                } else {
                    self.ground[i]
                }
            }
            Err(true) => self.sky,
            Err(false) => UNKNOWN,
        }
    }

    pub fn ground_hit(&self, eye: [f64; 3], az: f64, el: f64) -> Option<[f64; 2]> {
        let (s, _) = self.march(eye, az, el, &|_, _| false).ok()?;
        Some([eye[0] + az.sin() * s, eye[1] + az.cos() * s])
    }

    pub fn tree_group(&self) -> u8 {
        self.tree
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Cam {
    pub eye: [f64; 3],
    pub yaw: f64,
    pub pitch: f64,
    pub hfov: f64,
}

pub fn ray(c: &Cam, w: usize, h: usize, u: f64, v: f64) -> (f64, f64) {
    let f = (w as f64 / 2.0) / (c.hfov / 2.0).tan();
    let (x, y) = ((u - w as f64 / 2.0) / f, -(v - h as f64 / 2.0) / f);
    let (sy, cy, sp, cp) = (c.yaw.sin(), c.yaw.cos(), c.pitch.sin(), c.pitch.cos());
    let fw = [sy * cp, cy * cp, sp];
    let rt = [cy, -sy, 0.0];
    let up = [-sy * sp, -cy * sp, cp];
    let d = [fw[0] + x * rt[0] + y * up[0], fw[1] + x * rt[1] + y * up[1], fw[2] + x * rt[2] + y * up[2]];
    (d[0].atan2(d[1]), d[2].atan2(d[0].hypot(d[1])))
}

pub fn render(sc: &Scene, c: &Cam, w: usize, h: usize) -> Vec<u8> {
    let tree = sc.tree_group();
    (0..w * h)
        .into_par_iter()
        .map(|i| {
            let (az, el) = ray(c, w, h, (i % w) as f64 + 0.5, (i / w) as f64 + 0.5);
            sc.cast(c.eye, az, el, tree)
        })
        .collect()
}
