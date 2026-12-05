use super::grid::{building_excl, median, pct, Grids};
use super::{class, Cloud, BUFFER_M};
use crate::scene::Vec2;
use area::geom::{centroid, line_length};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TreeTop {
    pub pos: Vec2,
    pub height_m: f32,
    pub crown_radius_m: f32,
}

fn gauss_blur(v: &[f32], w: usize, h: usize, sigma_cells: f32) -> Vec<f32> {
    let r = (sigma_cells * 2.5).ceil() as i64;
    let k: Vec<f32> = (-r..=r).map(|d| (-(d * d) as f32 / (2.0 * sigma_cells * sigma_cells)).exp()).collect();
    let ks: f32 = k.iter().sum();
    let mut tmp = vec![0.0; w * h];
    for j in 0..h {
        for i in 0..w {
            let mut s = 0.0;
            for (t, kv) in k.iter().enumerate() {
                let a = (i as i64 + t as i64 - r).clamp(0, w as i64 - 1) as usize;
                s += v[j * w + a] * kv;
            }
            tmp[j * w + i] = s / ks;
        }
    }
    let mut out = vec![0.0; w * h];
    for j in 0..h {
        for i in 0..w {
            let mut s = 0.0;
            for (t, kv) in k.iter().enumerate() {
                let b = (j as i64 + t as i64 - r).clamp(0, h as i64 - 1) as usize;
                s += tmp[b * w + i] * kv;
            }
            out[j * w + i] = s / ks;
        }
    }
    out
}

pub fn trees(g: &Grids, buildings: &[&[Vec2]]) -> Vec<TreeTop> {
    let (w, h) = (g.w, g.h);
    let n = w * h;
    let excl = building_excl(g, buildings, 2, 1);
    let chm: Vec<f32> = (0..n).map(|c| if g.veg[c] && !excl[c] { g.ndsm[c] } else { 0.0 }).collect();
    let sm = gauss_blur(&chm, w, h, 1.3 / g.cell);
    let r = (3.6 / g.cell).round() as i64;
    let mut peaks: Vec<usize> = Vec::new();
    for c in 0..n {
        if chm[c] < 2.0 || sm[c] < 3.0 {
            continue;
        }
        let (i, j) = ((c % w) as i64, (c / w) as i64);
        let mut top = true;
        'scan: for dj in -r..=r {
            for di in -r..=r {
                if di * di + dj * dj > r * r || (di == 0 && dj == 0) {
                    continue;
                }
                let (a, b) = (i + di, j + dj);
                if a < 0 || b < 0 || a as usize >= w || b as usize >= h {
                    continue;
                }
                let d = b as usize * w + a as usize;
                if sm[d] > sm[c] || (sm[d] == sm[c] && d < c) {
                    top = false;
                    break 'scan;
                }
            }
        }
        if top {
            peaks.push(c);
        }
    }
    let canopy: Vec<bool> = (0..n)
        .map(|c| {
            if chm[c] >= 1.5 {
                return true;
            }
            if excl[c] || sm[c] < 1.5 {
                return false;
            }
            let (i, j) = (c % w, c / w);
            let mut hits = 0usize;
            if i > 0 && chm[c - 1] >= 1.5 {
                hits += 1;
            }
            if i + 1 < w && chm[c + 1] >= 1.5 {
                hits += 1;
            }
            if j > 0 && chm[c - w] >= 1.5 {
                hits += 1;
            }
            if j + 1 < h && chm[c + w] >= 1.5 {
                hits += 1;
            }
            hits >= 2
        })
        .collect();
    let mut up = vec![usize::MAX; n];
    for c in 0..n {
        if !canopy[c] {
            continue;
        }
        let (i, j) = ((c % w) as i64, (c / w) as i64);
        let mut best = c;
        for (di, dj) in [(-1, -1), (0, -1), (1, -1), (-1, 0), (1, 0), (-1, 1), (0, 1), (1, 1)] {
            let (a, b) = (i + di, j + dj);
            if a < 0 || b < 0 || a as usize >= w || b as usize >= h {
                continue;
            }
            let d = b as usize * w + a as usize;
            if canopy[d] && sm[d] > sm[best] {
                best = d;
            }
        }
        up[c] = best;
    }
    let peak_id: std::collections::BTreeMap<usize, usize> = peaks.iter().enumerate().map(|(k, &c)| (c, k)).collect();
    let mut owner_of_max: std::collections::BTreeMap<usize, Option<usize>> = Default::default();
    let mut area = vec![0usize; peaks.len()];
    for c in 0..n {
        if up[c] == usize::MAX {
            continue;
        }
        let mut m = c;
        let mut steps = 0;
        while up[m] != m && up[m] != usize::MAX && steps < 10_000 {
            m = up[m];
            steps += 1;
        }
        let own = *owner_of_max.entry(m).or_insert_with(|| {
            if let Some(&k) = peak_id.get(&m) {
                return Some(k);
            }
            let p = g.centre(m);
            peaks
                .iter()
                .enumerate()
                .map(|(k, &pc)| (k, g.centre(pc).dist(p)))
                .filter(|&(_, d)| d <= 3.5)
                .min_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)))
                .map(|(k, _)| k)
        });
        if let Some(k) = own {
            area[k] += 1;
        }
    }
    let size = (g.w as f32 * g.cell) - 2.0 * BUFFER_M as f32;
    peaks
        .iter()
        .enumerate()
        .filter_map(|(k, &c)| {
            let pos = g.centre(c);
            if pos.x < 0.0 || pos.y < 0.0 || pos.x >= size || pos.y >= size {
                return None;
            }
            let (i, j) = ((c % w) as i64, (c / w) as i64);
            let mut hm = chm[c];
            for dj in -2..=2i64 {
                for di in -2..=2i64 {
                    let (a, b) = (i + di, j + dj);
                    if a >= 0 && b >= 0 && (a as usize) < w && (b as usize) < h {
                        hm = hm.max(chm[b as usize * w + a as usize]);
                    }
                }
            }
            let a = area[k] as f32 * g.cell * g.cell;
            Some(TreeTop { pos, height_m: hm, crown_radius_m: (a / std::f32::consts::PI).sqrt().max(g.cell) })
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq)]
pub struct FenceLine {
    pub points: Vec<Vec2>,
    pub height_m: f32,
    pub hedge: bool,
}

impl FenceLine {
    pub fn length(&self) -> f32 {
        line_length(&self.points)
    }
}

const FENCE_LOW_M: f32 = 0.6;
const EAVE_LIKE_M: f32 = 2.2;
const FENCE_HIGH_M: f32 = 2.6;

fn along_wall(s: &Seg, buildings: &[&[Vec2]]) -> bool {
    let sl = s.a.dist(s.b).max(1e-3);
    let su = (s.b - s.a) / sl;
    let mut spans: Vec<(f32, f32)> = Vec::new();
    for poly in buildings {
        for i in 0..poly.len() {
            let (p, q) = (poly[i], poly[(i + 1) % poly.len()]);
            let el = p.dist(q);
            if el < 1.5 {
                continue;
            }
            let eu = (q - p) / el;
            if su.dot(eu).abs() < 0.978 {
                continue;
            }
            let en = eu.perp();
            let off = |v: Vec2| (v - p).dot(en).abs();
            if off(s.a).max(off(s.b)) > 1.6 {
                continue;
            }
            let r = |v: Vec2| (v - s.a).dot(su);
            let (r0, r1) = (r(p).min(r(q)).max(0.0), r(p).max(r(q)).min(sl));
            if r1 > r0 {
                spans.push((r0, r1));
            }
        }
    }
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (mut covered, mut end) = (0.0f32, 0.0f32);
    for (a, b) in spans {
        let a = a.max(end);
        if b > a {
            covered += b - a;
            end = b;
        }
    }
    covered >= 0.6 * sl
}

#[derive(Clone, Copy, Debug)]
struct BandPt {
    p: Vec2,
    hag: f32,
    veg: bool,
}

#[derive(Clone, Copy, Debug)]
struct Seg {
    a: Vec2,
    b: Vec2,
    height: f32,
    hedge: bool,
}

struct Buckets {
    w: usize,
    h: usize,
    ox: f32,
    start: Vec<u32>,
    idx: Vec<u32>,
}

impl Buckets {
    fn new(pts: &[BandPt], ox: f32, side: f32) -> Buckets {
        let w = side.ceil() as usize + 1;
        let h = w;
        let key = |p: Vec2| -> usize {
            let i = ((p.x - ox).floor().max(0.0) as usize).min(w - 1);
            let j = ((p.y - ox).floor().max(0.0) as usize).min(h - 1);
            j * w + i
        };
        let mut cnt = vec![0u32; w * h + 1];
        for p in pts {
            cnt[key(p.p)] += 1;
        }
        let mut start = vec![0u32; w * h + 1];
        let mut acc = 0;
        for c in 0..w * h {
            start[c] = acc;
            acc += cnt[c];
        }
        start[w * h] = acc;
        let mut fill = start.clone();
        let mut idx = vec![0u32; acc as usize];
        for (k, p) in pts.iter().enumerate() {
            let c = key(p.p);
            idx[fill[c] as usize] = k as u32;
            fill[c] += 1;
        }
        Buckets { w, h, ox, start, idx }
    }

    fn in_box(&self, x0: f32, y0: f32, x1: f32, y1: f32) -> Vec<u32> {
        let i0 = ((x0 - self.ox).floor().max(0.0) as usize).min(self.w - 1);
        let i1 = ((x1 - self.ox).floor().max(0.0) as usize).min(self.w - 1);
        let j0 = ((y0 - self.ox).floor().max(0.0) as usize).min(self.h - 1);
        let j1 = ((y1 - self.ox).floor().max(0.0) as usize).min(self.h - 1);
        let mut v = Vec::new();
        for j in j0..=j1 {
            for i in i0..=i1 {
                let c = j * self.w + i;
                v.extend_from_slice(&self.idx[self.start[c] as usize..self.start[c + 1] as usize]);
            }
        }
        v.sort_unstable();
        v
    }
}

fn judge(a: Vec2, b: Vec2, pts: &[BandPt], bk: &Buckets, per_m: f32, g: &Grids) -> Option<Seg> {
    let l = a.dist(b);
    if l < 2.0 {
        return None;
    }
    let u = (b - a) / l;
    let nrm = u.perp();
    let ids = bk.in_box(a.x.min(b.x) - 2.7, a.y.min(b.y) - 2.7, a.x.max(b.x) + 2.7, a.y.max(b.y) + 2.7);
    let bin = if per_m >= 2.0 { 0.5 } else { 1.0 };
    let nb = ((l / bin).ceil() as usize).max(1);
    let mut core_top = vec![f32::NAN; nb];
    let mut wide_bins = vec![false; nb];
    let (mut core, mut flank, mut outer, mut wide, mut wide_veg) = (0u32, 0u32, 0u32, 0u32, 0u32);
    let mut core_h = Vec::new();
    let mut wide_h = Vec::new();
    let mut across: Vec<f32> = Vec::new();
    let (mut st, mut ss, mut stt, mut sts, mut sss) = (0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32);
    for &k in &ids {
        let q = &pts[k as usize];
        let d = q.p - a;
        let t = d.dot(u);
        if t < 0.0 || t > l {
            continue;
        }
        let sg = d.dot(nrm);
        if sg.abs() < 1.5 {
            across.push(sg);
            st += t;
            ss += sg;
            stt += t * t;
            sts += t * sg;
            sss += sg * sg;
        }
        let s = sg.abs();
        let bi = ((t / bin) as usize).min(nb - 1);
        if s < 0.3 {
            core += 1;
            if core_top[bi].is_nan() || core_top[bi] < q.hag {
                core_top[bi] = q.hag;
            }
            core_h.push(q.hag);
        } else if (0.4..1.2).contains(&s) {
            flank += 1;
        } else if (1.6..2.6).contains(&s) {
            outer += 1;
        }
        if s < 1.5 {
            wide += 1;
            wide_bins[bi] = true;
            wide_h.push(q.hag);
            if q.veg {
                wide_veg += 1;
            }
        }
    }
    let tops: Vec<f32> = core_top.iter().copied().filter(|v| v.is_finite()).collect();
    let cont = tops.len() as f32 / nb as f32;
    let top_mean = tops.iter().sum::<f32>() / tops.len().max(1) as f32;
    let top_sd = (tops.iter().map(|t| (t - top_mean).powi(2)).sum::<f32>() / tops.len().max(1) as f32).sqrt();
    let core_d = core as f32 / 0.6;
    let flank_d = flank as f32 / 1.6;
    let outer_d = outer as f32 / 2.0;
    let thin = core_d / (core_d + flank_d).max(1e-6);
    let ns = (l / 0.5).ceil() as usize + 1;
    let (mut low_top, mut canopy) = (0, 0);
    for k in 0..ns {
        let t = l * k as f32 / (ns - 1) as f32;
        let p = a + u * t;
        let h = g.ndsm_at(p.x, p.y).unwrap_or(0.0);
        if (0.6..=3.5).contains(&h) {
            low_top += 1;
        }
        if h > 4.5 {
            canopy += 1;
        }
    }
    let (low_top, canopy) = (low_top as f32 / ns as f32, canopy as f32 / ns as f32);
    let p90 = |v: &mut Vec<f32>| {
        v.sort_by(|a, b| a.total_cmp(b));
        pct(v, 0.9)
    };
    let alone = core as f32 / wide.max(1) as f32;
    let under = canopy > 0.5;
    let fence = core as f32 >= per_m * l
        && thin >= 0.8
        && alone >= if under { 0.75 } else { 0.6 }
        && cont >= if under { 0.9 } else { 0.75 }
        && top_sd <= if under { 0.2 } else { 0.3 };
    let fence = fence || (g.density >= 6.0 && l >= 8.0 && canopy <= 0.1 && core as f32 >= per_m * l && thin >= 0.6 && cont >= 0.9 && top_sd <= 0.2);
    let wide_cont = wide_bins.iter().filter(|&&v| v).count() as f32 / nb as f32;
    let m = across.len().max(1) as f32;
    let (vt, vs, cts) = (stt / m - (st / m).powi(2), sss / m - (ss / m).powi(2), sts / m - (st / m) * (ss / m));
    let axis_deg = (0.5 * (2.0 * cts).atan2(vt - vs)).to_degrees().abs();
    across.sort_by(|a, b| a.total_cmp(b));
    let width = if across.len() >= 10 { pct(&across, 0.9) - pct(&across, 0.1) } else { 0.0 };
    let veg_share = wide_veg as f32 / wide.max(1) as f32;
    let hedge = !fence
        && veg_share >= 0.3
        && axis_deg <= 10.0
        && (0.6..=3.0).contains(&width)
        && wide as f32 >= 3.0 * per_m * l
        && flank_d >= 0.35 * core_d
        && outer_d <= 0.3 * core_d.max(flank_d)
        && wide_cont >= 0.85
        && low_top >= 0.75
        && canopy <= 0.1;
    let classed_hedge = g.veg_classed && (fence || hedge) && g.veg_share_along(a, b, 0.5).is_some_and(|v| v >= 0.5);
    if fence && !classed_hedge {
        return Some(Seg { a, b, height: p90(&mut core_h), hedge: false });
    }
    if hedge || classed_hedge {
        let mut hs = if wide_h.len() >= core_h.len() { wide_h } else { core_h };
        return Some(Seg { a, b, height: p90(&mut hs), hedge: true });
    }
    None
}

fn along_share(s: &Seg, t: &Seg, off: f32, deg: f32) -> f32 {
    let ls = s.a.dist(s.b);
    let lt = t.a.dist(t.b);
    if ls < 1e-3 || lt < 1e-3 {
        return 0.0;
    }
    let u = (t.b - t.a) / lt;
    let us = (s.b - s.a) / ls;
    if u.dot(us).abs().min(1.0).acos().to_degrees() > deg {
        return 0.0;
    }
    let n = 20;
    let mut k = 0;
    for i in 0..=n {
        let p = s.a.lerp(s.b, i as f32 / n as f32) - t.a;
        let tt = p.dot(u);
        let o = p.dot(u.perp()).abs();
        if (-0.5..=lt + 0.5).contains(&tt) && o <= off {
            k += 1;
        }
    }
    k as f32 / (n + 1) as f32
}

fn merge_collinear(mut segs: Vec<Seg>) -> Vec<Seg> {
    let len = |s: &Seg| s.a.dist(s.b);
    segs.sort_by(|x, y| len(y).total_cmp(&len(x)).then(x.a.x.total_cmp(&y.a.x)).then(x.a.y.total_cmp(&y.a.y)));
    let mut alive = vec![true; segs.len()];
    let mut out = Vec::new();
    for i in 0..segs.len() {
        if !alive[i] {
            continue;
        }
        alive[i] = false;
        let (mut p0, mut p1) = (segs[i].a, segs[i].b);
        let mut members = vec![i];
        loop {
            let l = p0.dist(p1);
            let u = (p1 - p0) / l;
            let nrm = u.perp();
            let a0 = u.y.atan2(u.x).to_degrees().rem_euclid(180.0);
            let mut grew = false;
            let (mut lo, mut hi) = (0.0f32, l);
            for j in 0..segs.len() {
                if !alive[j] || segs[j].hedge != segs[i].hedge {
                    continue;
                }
                let s = &segs[j];
                let aj = (s.b.y - s.a.y).atan2(s.b.x - s.a.x).to_degrees().rem_euclid(180.0);
                let da = (aj - a0).abs();
                if da.min(180.0 - da) > 10.0 {
                    continue;
                }
                let proj = |p: Vec2| ((p - p0).dot(u), (p - p0).dot(nrm).abs());
                let (t0, o0) = proj(s.a);
                let (t1, o1) = proj(s.b);
                if o0.max(o1) > if s.hedge { 1.0 } else { 0.5 } || t0.min(t1) > l + 1.5 || t0.max(t1) < -1.5 {
                    continue;
                }
                alive[j] = false;
                members.push(j);
                lo = lo.min(t0.min(t1));
                hi = hi.max(t0.max(t1));
                grew = true;
            }
            let (q0, q1) = (p0 + u * lo, p0 + u * hi);
            p0 = q0;
            p1 = q1;
            if !grew {
                break;
            }
        }
        let wsum: f32 = members.iter().map(|&m| len(&segs[m])).sum();
        let height = members.iter().map(|&m| segs[m].height * len(&segs[m])).sum::<f32>() / wsum.max(1e-6);
        out.push(Seg { a: p0, b: p1, height, hedge: segs[i].hedge });
    }
    out
}

pub fn fences(cloud: &Cloud, g: &Grids, buildings: &[&[Vec2]]) -> Vec<FenceLine> {
    let excl = building_excl(g, buildings, 1, 1);
    let mut pts: Vec<BandPt> = Vec::new();
    for (k, p) in cloud.points.iter().enumerate() {
        let h = g.hag[k];
        if !(FENCE_LOW_M..=FENCE_HIGH_M).contains(&h) || class::is_noise(p.class) || p.class == class::GROUND {
            continue;
        }
        let Some(c) = g.cell_of(p.x, p.y) else { continue };
        if excl[c] {
            continue;
        }
        pts.push(BandPt { p: Vec2::new(p.x, p.y), hag: h, veg: p.nret > 1 });
    }
    let side = g.w as f32 * g.cell;
    let bk = Buckets::new(&pts, g.ox, side);
    let per_m = (g.density * 0.15).clamp(0.8, 4.0);
    let tile = 12.0f32;
    let stride = 6.0f32;
    let nt = ((side - tile) / stride).ceil() as usize + 1;
    const NTH: usize = 60;
    let (cos_t, sin_t): (Vec<f32>, Vec<f32>) = (0..NTH)
        .map(|t| ((t as f32 * std::f32::consts::PI / NTH as f32).cos(), (t as f32 * std::f32::consts::PI / NTH as f32).sin()))
        .unzip();
    let rho_step = 0.2f32;
    let rmax = tile * std::f32::consts::FRAC_1_SQRT_2 + 0.5;
    let nr = (2.0 * rmax / rho_step).ceil() as usize + 1;
    let min_votes = (per_m * 3.0).max(6.0) as u32;
    let mut segs = Vec::new();
    for tj in 0..nt {
        for ti in 0..nt {
            let (x0, y0) = (g.ox + ti as f32 * stride, g.oy + tj as f32 * stride);
            let ctr = Vec2::new(x0 + tile / 2.0, y0 + tile / 2.0);
            let mut local: Vec<u32> = bk
                .in_box(x0, y0, x0 + tile, y0 + tile)
                .into_iter()
                .filter(|&k| {
                    let p = pts[k as usize].p;
                    p.x >= x0 && p.x < x0 + tile && p.y >= y0 && p.y < y0 + tile
                })
                .collect();
            if (local.len() as u32) < min_votes {
                continue;
            }
            let mut acc = vec![0u32; NTH * nr];
            let vote = |acc: &mut Vec<u32>, k: u32, add: bool| {
                let d = pts[k as usize].p - ctr;
                for t in 0..NTH {
                    let r = (((d.x * cos_t[t] + d.y * sin_t[t] + rmax) / rho_step) as usize).min(nr - 1);
                    if add {
                        acc[t * nr + r] += 1;
                    } else {
                        acc[t * nr + r] -= 1;
                    }
                }
            };
            for &k in &local {
                vote(&mut acc, k, true);
            }
            for _ in 0..12 {
                let (mut bi, mut bv) = (0usize, 0u32);
                for (i, &v) in acc.iter().enumerate() {
                    if v > bv {
                        bv = v;
                        bi = i;
                    }
                }
                if bv < min_votes {
                    break;
                }
                let (t, r) = (bi / nr, bi % nr);
                let rho = (r as f32 + 0.5) * rho_step - rmax;
                let n0 = Vec2::new(cos_t[t], sin_t[t]);
                let near = |k: u32, n: Vec2, rho: f32, tol: f32| ((pts[k as usize].p - ctr).dot(n) - rho).abs() < tol;
                let inl: Vec<u32> = local.iter().copied().filter(|&k| near(k, n0, rho, 0.3)).collect();
                let m = inl.len() as f32;
                let (mx, my) = inl.iter().fold((0.0, 0.0), |a, &k| (a.0 + pts[k as usize].p.x - ctr.x, a.1 + pts[k as usize].p.y - ctr.y));
                let (mx, my) = (mx / m, my / m);
                let (mut sxx, mut sxy, mut syy) = (0.0f32, 0.0f32, 0.0f32);
                for &k in &inl {
                    let (dx, dy) = (pts[k as usize].p.x - ctr.x - mx, pts[k as usize].p.y - ctr.y - my);
                    sxx += dx * dx;
                    sxy += dx * dy;
                    syy += dy * dy;
                }
                let th = 0.5 * (2.0 * sxy).atan2(sxx - syy);
                let u = Vec2::new(th.cos(), th.sin());
                let n1 = u.perp();
                let rho1 = mx * n1.x + my * n1.y;
                let on: Vec<u32> = local.iter().copied().filter(|&k| near(k, n1, rho1, 0.25)).collect();
                let mut along: Vec<f32> = on.iter().map(|&k| (pts[k as usize].p - ctr).dot(u)).collect();
                along.sort_by(|a, b| a.total_cmp(b));
                let gap = (2.5 / per_m).clamp(0.75, 2.0);
                let mut s = 0;
                for i in 1..=along.len() {
                    if i == along.len() || along[i] - along[i - 1] > gap {
                        let (t0, t1) = (along[s], along[i - 1]);
                        if t1 - t0 >= 2.0 {
                            let base = ctr + n1 * rho1;
                            if let Some(sg) = judge(base + u * t0, base + u * t1, &pts, &bk, per_m, g) {
                                segs.push(sg);
                            }
                        }
                        s = i;
                    }
                }
                let mut gone: Vec<u32> = inl;
                gone.extend(on);
                gone.sort_unstable();
                gone.dedup();
                for &k in &gone {
                    vote(&mut acc, k, false);
                }
                local.retain(|k| gone.binary_search(k).is_err());
            }
        }
    }
    let size = side - 2.0 * BUFFER_M as f32;
    let mut merged = merge_collinear(segs);
    let len = |s: &Seg| s.a.dist(s.b);
    merged.sort_by(|x, y| len(y).total_cmp(&len(x)).then(x.a.x.total_cmp(&y.a.x)).then(x.a.y.total_cmp(&y.a.y)));
    let mut kept: Vec<Seg> = Vec::new();
    for sg in merged {
        let off = if sg.hedge { 1.5 } else { 0.75 };
        if !kept.iter().any(|k| k.hedge == sg.hedge && along_share(&sg, k, off, 20.0) > 0.5) {
            kept.push(sg);
        }
    }
    let hedges: Vec<Seg> = kept.iter().copied().filter(|s| s.hedge).collect();
    let mut out: Vec<FenceLine> = kept
        .into_iter()
        .filter(|s| s.hedge || !hedges.iter().any(|h| along_share(s, h, 1.0, 15.0) > 0.5))
        .filter(|s| s.hedge || s.height < EAVE_LIKE_M || !along_wall(s, buildings))
        .filter(|s| s.a.dist(s.b) >= 3.0)
        .filter(|s| {
            let m = (s.a + s.b) * 0.5;
            m.x >= 0.0 && m.y >= 0.0 && m.x < size && m.y < size
        })
        .map(|s| FenceLine { points: vec![s.a, s.b], height_m: s.height, hedge: s.hedge })
        .collect();
    out.sort_by(|a, b| {
        a.points[0].x.total_cmp(&b.points[0].x).then(a.points[0].y.total_cmp(&b.points[0].y)).then(a.points[1].x.total_cmp(&b.points[1].x))
    });
    out
}

pub fn retaining_walls(g: &Grids, buildings: &[&[Vec2]]) -> Vec<(Vec<Vec2>, f32)> {
    if g.raster || g.density < 2.0 {
        return Vec::new();
    }
    let excl = building_excl(g, buildings, 2, 2);
    let (w, h) = (g.w, g.h);
    let sample = |x: f32, y: f32| -> Option<f32> {
        let (i, j) = (x.round() as isize, y.round() as isize);
        if i < 0 || j < 0 || i as usize >= w || j as usize >= h {
            return None;
        }
        let c = j as usize * w + i as usize;
        (!excl[c] && g.ground_seen[c] && g.dtm[c].is_finite()).then_some(g.dtm[c])
    };
    let mut grad = vec![0.0f32; w * h];
    let mut drop_m = vec![0.0f32; w * h];
    let mut step_dir = vec![(0.0f32, 0.0f32); w * h];
    for j in 4..h.saturating_sub(4) {
        for i in 4..w.saturating_sub(4) {
            let c = j * w + i;
            if excl[c] || !g.ground_seen[c] {
                continue;
            }
            let (Some(xm), Some(xp), Some(ym), Some(yp)) = (
                sample(i as f32 - 1.0, j as f32),
                sample(i as f32 + 1.0, j as f32),
                sample(i as f32, j as f32 - 1.0),
                sample(i as f32, j as f32 + 1.0),
            ) else {
                continue;
            };
            let (gx, gy) = (xp - xm, yp - ym);
            let mag = gx.hypot(gy);
            if !(0.65..=4.5).contains(&mag) {
                continue;
            }
            let (ux, uy) = (gx / mag, gy / mag);
            let (Some(hi1), Some(hi2), Some(lo1), Some(lo2)) = (
                sample(i as f32 + ux * 2.0, j as f32 + uy * 2.0),
                sample(i as f32 + ux * 4.0, j as f32 + uy * 4.0),
                sample(i as f32 - ux * 2.0, j as f32 - uy * 2.0),
                sample(i as f32 - ux * 4.0, j as f32 - uy * 4.0),
            ) else {
                continue;
            };
            let d = hi1 - lo1;
            if (0.75..=4.5).contains(&d) && (hi2 - hi1).abs() < 0.25 * d && (lo1 - lo2).abs() < 0.25 * d {
                grad[c] = mag;
                drop_m[c] = d;
                step_dir[c] = (ux, uy);
            }
        }
    }
    let mut ridge = vec![false; w * h];
    for j in 4..h.saturating_sub(4) {
        for i in 4..w.saturating_sub(4) {
            let c = j * w + i;
            if grad[c] <= 0.0 {
                continue;
            }
            let (ux, uy) = step_dir[c];
            let (di, dj) = (ux.round() as isize, uy.round() as isize);
            let a = (j as isize + dj) as usize * w + (i as isize + di) as usize;
            let b = (j as isize - dj) as usize * w + (i as isize - di) as usize;
            if grad[c] >= grad[a] && grad[c] > grad[b] {
                ridge[c] = true;
            }
        }
    }
    let size = w as f32 * g.cell - 2.0 * BUFFER_M as f32;
    let mut seen = vec![false; w * h];
    let mut out = Vec::new();
    for s in 0..w * h {
        if !ridge[s] || seen[s] {
            continue;
        }
        let mut stack = vec![s];
        let mut comp = Vec::new();
        seen[s] = true;
        let dir0 = step_dir[s];
        while let Some(c) = stack.pop() {
            comp.push(c);
            let (i, j) = (c % w, c / w);
            for dj in -1isize..=1 {
                for di in -1isize..=1 {
                    if di == 0 && dj == 0 {
                        continue;
                    }
                    let nb = (j as isize + dj) as usize * w + (i as isize + di) as usize;
                    let d = step_dir[nb];
                    if ridge[nb] && !seen[nb] && dir0.0 * d.0 + dir0.1 * d.1 > 0.85 {
                        seen[nb] = true;
                        stack.push(nb);
                    }
                }
            }
        }
        if comp.len() < 6 {
            continue;
        }
        let pts: Vec<Vec2> = comp.iter().map(|&c| g.centre(c)).collect();
        let mean = centroid(&pts);
        let (sxx, sxy, syy) = pts.iter().fold((0.0f32, 0.0f32, 0.0f32), |a, p| {
            let (dx, dy) = (p.x - mean.x, p.y - mean.y);
            (a.0 + dx * dx, a.1 + dx * dy, a.2 + dy * dy)
        });
        let th = 0.5 * (2.0 * sxy).atan2(sxx - syy);
        let u = Vec2::new(th.cos(), th.sin());
        let mut ordered: Vec<(f32, Vec2)> = pts.iter().map(|&p| ((p - mean).dot(u), p)).collect();
        ordered.sort_by(|a, b| a.0.total_cmp(&b.0));
        let len = ordered.last().unwrap().0 - ordered[0].0;
        let perp_rms = (pts.iter().map(|&p| (p - mean).dot(u.perp()).powi(2)).sum::<f32>() / pts.len() as f32).sqrt();
        if len < 3.0 || perp_rms > 0.6 {
            continue;
        }
        let a = mean + u * ordered[0].0;
        let b = mean + u * ordered.last().unwrap().0;
        if a.x < 0.0 || a.y < 0.0 || b.x < 0.0 || b.y < 0.0 || a.x > size || a.y > size || b.x > size || b.y > size {
            continue;
        }
        let mut hs: Vec<f32> = comp.iter().map(|&c| drop_m[c]).collect();
        let height = median(&mut hs).unwrap_or(1.0).clamp(0.75, 4.0);
        out.push((vec![a, b], height));
    }
    out
}

pub fn poles(cloud: &Cloud, g: &Grids, buildings: &[&[Vec2]]) -> Vec<(Vec2, f32)> {
    if cloud.raster || g.density < 2.0 {
        return Vec::new();
    }
    let excl = building_excl(g, buildings, 2, 1);
    let (w, h) = (g.w, g.h);
    let mut cell_pts: Vec<Vec<(Vec2, f32)>> = vec![Vec::new(); w * h];
    for (k, p) in cloud.points.iter().enumerate() {
        let hag = g.hag[k];
        if !(1.0..=15.0).contains(&hag)
            || class::is_noise(p.class)
            || matches!(p.class, class::GROUND | class::BUILDING | class::LOW_VEG | class::MED_VEG | class::HIGH_VEG)
            || p.nret > 1
        {
            continue;
        }
        let Some(c) = g.cell_of(p.x, p.y) else { continue };
        if excl[c] || g.veg[c] {
            continue;
        }
        cell_pts[c].push((Vec2::new(p.x, p.y), hag));
    }
    let size = w as f32 * g.cell - 2.0 * BUFFER_M as f32;
    let mut seen = vec![false; w * h];
    let mut out = Vec::new();
    for s in 0..w * h {
        if cell_pts[s].is_empty() || seen[s] {
            continue;
        }
        let mut stack = vec![s];
        let mut cells = Vec::new();
        seen[s] = true;
        while let Some(c) = stack.pop() {
            cells.push(c);
            let (i, j) = (c % w, c / w);
            for dj in -1isize..=1 {
                for di in -1isize..=1 {
                    let (ni, nj) = (i as isize + di, j as isize + dj);
                    if ni < 0 || nj < 0 || ni as usize >= w || nj as usize >= h {
                        continue;
                    }
                    let nb = nj as usize * w + ni as usize;
                    if !cell_pts[nb].is_empty() && !seen[nb] {
                        seen[nb] = true;
                        stack.push(nb);
                    }
                }
            }
        }
        if cells.len() > 9 {
            continue;
        }
        let (mut min_x, mut max_x, mut min_y, mut max_y) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
        let (mut min_z, mut max_z) = (f32::MAX, f32::MIN);
        let (mut sx, mut sy, mut count) = (0.0f32, 0.0f32, 0usize);
        for &c in &cells {
            for &(pt, z) in &cell_pts[c] {
                min_x = min_x.min(pt.x);
                max_x = max_x.max(pt.x);
                min_y = min_y.min(pt.y);
                max_y = max_y.max(pt.y);
                min_z = min_z.min(z);
                max_z = max_z.max(z);
                sx += pt.x;
                sy += pt.y;
                count += 1;
            }
        }
        if count < 6 || !(3.5..=14.0).contains(&max_z) || max_z - min_z < 2.0 || (max_x - min_x).max(max_y - min_y) > 1.6 {
            continue;
        }
        let pos = Vec2::new(sx / count as f32, sy / count as f32);
        if pos.x < 0.0 || pos.y < 0.0 || pos.x >= size || pos.y >= size {
            continue;
        }
        let (mut ring_sum, mut ring_n) = (0.0f32, 0usize);
        let r_cells = (2.5 / g.cell).ceil() as isize;
        let (ci, cj) = (((pos.x - g.ox) / g.cell) as isize, ((pos.y - g.oy) / g.cell) as isize);
        for dj in -r_cells..=r_cells {
            for di in -r_cells..=r_cells {
                let (ni, nj) = (ci + di, cj + dj);
                if ni < 0 || nj < 0 || ni as usize >= w || nj as usize >= h {
                    continue;
                }
                let d = (di as f32 * g.cell).hypot(dj as f32 * g.cell);
                if (1.5..=2.5).contains(&d) {
                    let nb = nj as usize * w + ni as usize;
                    ring_sum += g.ndsm[nb].max(0.0);
                    ring_n += 1;
                }
            }
        }
        if ring_n > 0 && ring_sum / ring_n as f32 >= 0.5 * max_z {
            continue;
        }
        out.push((pos, max_z));
    }
    out.sort_by(|a, b| a.0.x.total_cmp(&b.0.x).then(a.0.y.total_cmp(&b.0.y)));
    out
}
