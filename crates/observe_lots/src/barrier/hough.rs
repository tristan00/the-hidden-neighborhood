//! Fences and hedges no source maps, found as lines in the lidar's returns at fence height (LOT47).
//! The returns are taken where the lidar gives them: each cell of the survey's raster that holds
//! returns between the fence heights is a weighted point at its centre (the sources rasterise the
//! point cloud; a source giving the points themselves would feed the same detector). Over tiles that
//! overlap by half, a Hough transform finds the strongest lines; each line's run of returns is
//! judged: its returns lie in a thin core with few beside it (a fence) or in a band of foliage (a
//! hedge), continuous along it, with an even top, stricter under a crown. Lines found twice are
//! merged, overlapping ones kept once, a hedge wins over a fence on the same line, and a tall line
//! running along a building wall is its eave or wall (LOT48).

use super::def::Lines;
use map::gx::{self, P};
use observe::world::World;
use std::collections::HashMap;

/// a return (or a cell of returns) at fence height
#[derive(Clone, Copy, Debug)]
pub(super) struct Bp {
    pub p: P,
    /// returns it stands for
    pub w: f64,
    /// height over the ground, when the cell's top is a fence's (NaN under a crown or a roof)
    pub hag: f64,
    pub veg: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Seg {
    pub a: P,
    pub b: P,
    pub height: f64,
    pub hedge: bool,
}

/// the points in 1 m buckets
struct Buckets(HashMap<(i64, i64), Vec<usize>>);

impl Buckets {
    fn new(pts: &[Bp]) -> Self {
        let mut m: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
        for (k, q) in pts.iter().enumerate() {
            m.entry((q.p.x.floor() as i64, q.p.y.floor() as i64)).or_default().push(k);
        }
        Buckets(m)
    }
    fn in_box(&self, x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<usize> {
        let mut v = vec![];
        for j in y0.floor() as i64..=y1.floor() as i64 {
            for i in x0.floor() as i64..=x1.floor() as i64 {
                if let Some(b) = self.0.get(&(i, j)) {
                    v.extend_from_slice(b);
                }
            }
        }
        v.sort_unstable();
        v
    }
}

/// what the detector needs besides its points: the surface height over the ground at a point, and
/// the survey's returns per square metre
pub(super) struct Ctx<'a> {
    pub ndsm: &'a dyn Fn(P) -> Option<f64>,
    pub density: f64,
    /// the survey classifies vegetation: the classified share along a line, else None
    pub classed_veg: &'a dyn Fn(P, P) -> Option<f64>,
}

fn quantile(v: &mut [f64], q: f64) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(|a, b| a.total_cmp(b));
    v[((v.len() - 1) as f64 * q).round() as usize]
}

/// the returns per metre a fence line needs
fn per_m(d: &Lines, density: f64) -> f64 {
    (density * d.per_m_of_density).clamp(d.per_m[0], d.per_m[1])
}

/// a run of returns along a line: a fence, a hedge or nothing
pub(super) fn judge(d: &Lines, a: P, b: P, pts: &[Bp], ids: &[usize], cx: &Ctx) -> Option<Seg> {
    let l = gx::dist(a, b);
    if l < d.min_run {
        return None;
    }
    let pm = per_m(d, cx.density);
    let u = gx::mul(gx::sub(b, a), 1.0 / l);
    let n = gx::perp(u);
    let bin = if pm >= d.fine_density { d.bin[0] } else { d.bin[1] };
    let nb = ((l / bin).ceil() as usize).max(1);
    let mut core_top = vec![f64::NAN; nb];
    let mut core_any = vec![false; nb];
    let mut wide_bins = vec![false; nb];
    let (mut core, mut flank, mut outer, mut wide, mut wide_veg) = (0.0, 0.0, 0.0, 0.0, 0.0);
    let (mut core_h, mut wide_h, mut across) = (vec![], vec![], vec![]);
    let (mut sw, mut st, mut ss, mut stt, mut sts, mut sss) = (0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
    for &k in ids {
        let q = &pts[k];
        let dv = gx::sub(q.p, a);
        let t = gx::dot(dv, u);
        if t < 0.0 || t > l {
            continue;
        }
        let sg = gx::dot(dv, n);
        let s = sg.abs();
        let bi = ((t / bin) as usize).min(nb - 1);
        if s < d.window {
            across.push(sg);
            sw += q.w;
            st += q.w * t;
            ss += q.w * sg;
            stt += q.w * t * t;
            sts += q.w * t * sg;
            sss += q.w * sg * sg;
        }
        if s < d.core {
            core += q.w;
            core_any[bi] = true;
            if q.hag.is_finite() {
                if core_top[bi].is_nan() || core_top[bi] < q.hag {
                    core_top[bi] = q.hag;
                }
                core_h.push(q.hag);
            }
        } else if s >= d.flank[0] && s < d.flank[1] {
            flank += q.w;
        } else if s >= d.outer[0] && s < d.outer[1] {
            outer += q.w;
        }
        if s < d.wide {
            wide += q.w;
            wide_bins[bi] = true;
            if q.hag.is_finite() {
                wide_h.push(q.hag);
            }
            if q.veg {
                wide_veg += q.w;
            }
        }
    }
    let tops: Vec<f64> = core_top.iter().copied().filter(|v| v.is_finite()).collect();
    let cont = core_any.iter().filter(|x| **x).count() as f64 / nb as f64;
    let mean = tops.iter().sum::<f64>() / tops.len().max(1) as f64;
    let top_sd = (tops.iter().map(|t| (t - mean).powi(2)).sum::<f64>() / tops.len().max(1) as f64).sqrt();
    // densities per metre across: each band's count over its width
    let core_d = core / (2.0 * d.core);
    let flank_d = flank / (2.0 * (d.flank[1] - d.flank[0]));
    let outer_d = outer / (2.0 * (d.outer[1] - d.outer[0]));
    let thin = core_d / (core_d + flank_d).max(f64::EPSILON);
    // the surface along the line: a low top (fence or hedge height) or a crown over it
    let ns = (l / d.bin[0]).ceil() as usize + 1;
    let (mut low_top, mut canopy) = (0.0, 0.0);
    for k in 0..ns {
        let h = (cx.ndsm)(gx::lerp(a, b, k as f64 / (ns - 1) as f64)).unwrap_or(0.0);
        if h >= d.low_top[0] && h <= d.low_top[1] {
            low_top += 1.0;
        }
        if h > d.canopy {
            canopy += 1.0;
        }
    }
    let (low_top, canopy) = (low_top / ns as f64, canopy / ns as f64);
    let alone = core / wide.max(f64::EPSILON);
    let under = usize::from(canopy > d.canopy_share);
    let fence = core >= pm * l && thin >= d.thin && alone >= d.alone[under] && cont >= d.continuity[under] && top_sd <= d.top_sd[under];
    let x = &d.dense;
    let fence = fence || (cx.density >= x.density && l >= x.min_len && canopy <= x.canopy && core >= pm * l && thin >= x.thin && cont >= x.continuity && top_sd <= x.top_sd);
    let wide_cont = wide_bins.iter().filter(|v| **v).count() as f64 / nb as f64;
    let m = sw.max(f64::EPSILON);
    let (vt, vs, cts) = (stt / m - (st / m).powi(2), sss / m - (ss / m).powi(2), sts / m - (st / m) * (ss / m));
    let axis_deg = (0.5 * (2.0 * cts).atan2(vt - vs)).to_degrees().abs();
    let h = &d.hedge;
    let width = if across.len() >= 2 {
        let mut ac = across.clone();
        quantile(&mut ac, 1.0 - d.q_height) - quantile(&mut across, d.q_height)
    } else {
        0.0
    };
    let veg_share = wide_veg / wide.max(f64::EPSILON);
    let hedge = !fence
        && veg_share >= h.veg
        && axis_deg <= h.axis_deg
        && width >= h.width[0]
        && width <= h.width[1]
        && wide >= h.wide_votes * pm * l
        && flank_d >= h.flank * core_d
        && outer_d <= h.outer * core_d.max(flank_d)
        && wide_cont >= h.continuity
        && low_top >= h.low_top
        && canopy <= h.canopy;
    // a line the survey classed as vegetation is a hedge where it is as wide as one: surveys class
    // thin fences (chain link, wire) as vegetation too
    let classed_hedge = (hedge || (fence && width >= h.width[0])) && (cx.classed_veg)(a, b).is_some_and(|v| v >= h.classed_veg);
    if fence && !classed_hedge {
        return Some(Seg { a, b, height: quantile(&mut core_h, d.q_height_top()), hedge: false });
    }
    if hedge || classed_hedge {
        let mut hs = if wide_h.len() >= core_h.len() { wide_h } else { core_h };
        return Some(Seg { a, b, height: quantile(&mut hs, d.q_height_top()), hedge: true });
    }
    None
}

impl Lines {
    /// the quantile of the returns' heights that is the line's top
    fn q_height_top(&self) -> f64 {
        1.0 - self.q_height
    }
}

/// the share of `s` lying along `t` (within `off` across, `deg` in direction)
pub(super) fn along_share(s: &Seg, t: &Seg, off: f64, deg: f64) -> f64 {
    let (ls, lt) = (gx::dist(s.a, s.b), gx::dist(t.a, t.b));
    if ls <= 0.0 || lt <= 0.0 {
        return 0.0;
    }
    let u = gx::mul(gx::sub(t.b, t.a), 1.0 / lt);
    let us = gx::mul(gx::sub(s.b, s.a), 1.0 / ls);
    if gx::dot(u, us).abs().min(1.0).acos().to_degrees() > deg {
        return 0.0;
    }
    let n = (ls / off.max(f64::EPSILON)).ceil().max(1.0) as usize;
    let k = (0..=n)
        .filter(|&i| {
            let p = gx::sub(gx::lerp(s.a, s.b, i as f64 / n as f64), t.a);
            let tt = gx::dot(p, u);
            tt >= -off && tt <= lt + off && gx::dot(p, gx::perp(u)).abs() <= off
        })
        .count();
    k as f64 / (n + 1) as f64
}

fn angle_deg(s: &Seg) -> f64 {
    (s.b.y - s.a.y).atan2(s.b.x - s.a.x).to_degrees().rem_euclid(map::units::DEG_HALF_TURN)
}

/// collinear pieces of one kind joined into one line, the height length-weighted
pub(super) fn merge_collinear(mut segs: Vec<Seg>, d: &super::def::Merge) -> Vec<Seg> {
    let len = |s: &Seg| gx::dist(s.a, s.b);
    segs.sort_by(|x, y| len(y).total_cmp(&len(x)).then(x.a.x.total_cmp(&y.a.x)).then(x.a.y.total_cmp(&y.a.y)));
    let mut alive = vec![true; segs.len()];
    let mut out = vec![];
    for i in 0..segs.len() {
        if !alive[i] {
            continue;
        }
        alive[i] = false;
        let (mut p0, mut p1) = (segs[i].a, segs[i].b);
        let mut members = vec![i];
        loop {
            let l = gx::dist(p0, p1);
            let u = gx::mul(gx::sub(p1, p0), 1.0 / l);
            let nrm = gx::perp(u);
            let a0 = angle_deg(&Seg { a: p0, b: p1, ..segs[i] });
            let (mut lo, mut hi, mut grew) = (0.0f64, l, false);
            for j in 0..segs.len() {
                if !alive[j] || segs[j].hedge != segs[i].hedge {
                    continue;
                }
                let s = &segs[j];
                let da = (angle_deg(s) - a0).abs();
                if da.min(map::units::DEG_HALF_TURN - da) > d.angle_deg {
                    continue;
                }
                let proj = |p: P| (gx::dot(gx::sub(p, p0), u), gx::dot(gx::sub(p, p0), nrm).abs());
                let ((t0, o0), (t1, o1)) = (proj(s.a), proj(s.b));
                let off = if s.hedge { d.off_hedge } else { d.off_fence };
                if o0.max(o1) > off || t0.min(t1) > l + d.reach || t0.max(t1) < -d.reach {
                    continue;
                }
                alive[j] = false;
                members.push(j);
                lo = lo.min(t0.min(t1));
                hi = hi.max(t0.max(t1));
                grew = true;
            }
            let (q0, q1) = (gx::add(p0, gx::mul(u, lo)), gx::add(p0, gx::mul(u, hi)));
            p0 = q0;
            p1 = q1;
            if !grew {
                break;
            }
        }
        let wsum: f64 = members.iter().map(|&m| len(&segs[m])).sum();
        let height = members.iter().map(|&m| segs[m].height * len(&segs[m])).sum::<f64>() / wsum.max(f64::EPSILON);
        out.push(Seg { a: p0, b: p1, height, hedge: segs[i].hedge });
    }
    out
}

/// the line runs along a building's wall (parallel, close, mostly covered by it): its eave or wall
pub(super) fn along_wall(s: &Seg, walls: &[Vec<P>], d: &super::def::Eave) -> bool {
    let sl = gx::dist(s.a, s.b).max(f64::EPSILON);
    let su = gx::mul(gx::sub(s.b, s.a), 1.0 / sl);
    let mut spans: Vec<(f64, f64)> = vec![];
    for ring in walls {
        for e in ring.windows(2) {
            let (p, q) = (e[0], e[1]);
            let el = gx::dist(p, q);
            if el < d.min_edge {
                continue;
            }
            let eu = gx::mul(gx::sub(q, p), 1.0 / el);
            if gx::dot(su, eu).abs() < d.cos {
                continue;
            }
            let en = gx::perp(eu);
            let off = |v: P| gx::dot(gx::sub(v, p), en).abs();
            if off(s.a).max(off(s.b)) > d.off {
                continue;
            }
            let r = |v: P| gx::dot(gx::sub(v, s.a), su);
            let (r0, r1) = (r(p).min(r(q)).max(0.0), r(p).max(r(q)).min(sl));
            if r1 > r0 {
                spans.push((r0, r1));
            }
        }
    }
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (mut covered, mut end) = (0.0, 0.0f64);
    for (a, b) in spans {
        let a = a.max(end);
        if b > a {
            covered += b - a;
            end = b;
        }
    }
    covered >= d.share * sl
}

/// lines in the points: per tile, the Hough transform's strongest lines, each run judged
pub(super) fn detect(d: &Lines, pts: &[Bp], bounds: (P, P), cx: &Ctx) -> Vec<Seg> {
    let bk = Buckets::new(pts);
    let pm = per_m(d, cx.density);
    let nth = d.angles;
    let (cos_t, sin_t): (Vec<f64>, Vec<f64>) = (0..nth).map(|t| t as f64 * std::f64::consts::PI / nth as f64).map(|a| (a.cos(), a.sin())).unzip();
    let rmax = d.tile * std::f64::consts::FRAC_1_SQRT_2 + d.rho;
    let nr = (2.0 * rmax / d.rho).ceil() as usize + 1;
    let min_votes = (pm * d.votes_per_m).max(d.min_votes);
    let gap = (d.gap_per_m / pm).clamp(d.gap[0], d.gap[1]);
    let (lo, hi) = bounds;
    let ntx = ((hi.x - lo.x - d.tile) / d.stride).ceil().max(0.0) as usize + 1;
    let nty = ((hi.y - lo.y - d.tile) / d.stride).ceil().max(0.0) as usize + 1;
    let mut segs = vec![];
    for tj in 0..nty {
        for ti in 0..ntx {
            let (x0, y0) = (lo.x + ti as f64 * d.stride, lo.y + tj as f64 * d.stride);
            let ctr = P { x: x0 + d.tile / 2.0, y: y0 + d.tile / 2.0 };
            let mut local: Vec<usize> = bk.in_box(x0, y0, x0 + d.tile, y0 + d.tile).into_iter().filter(|&k| pts[k].p.x >= x0 && pts[k].p.x < x0 + d.tile && pts[k].p.y >= y0 && pts[k].p.y < y0 + d.tile).collect();
            if local.iter().map(|&k| pts[k].w).sum::<f64>() < min_votes {
                continue;
            }
            let mut acc = vec![0.0f64; nth * nr];
            let vote = |acc: &mut Vec<f64>, k: usize, sign: f64| {
                let dv = gx::sub(pts[k].p, ctr);
                for t in 0..nth {
                    let r = (((dv.x * cos_t[t] + dv.y * sin_t[t] + rmax) / d.rho) as usize).min(nr - 1);
                    acc[t * nr + r] += sign * pts[k].w;
                }
            };
            for &k in &local {
                vote(&mut acc, k, 1.0);
            }
            let near_box = bk.in_box(x0 - d.outer[1], y0 - d.outer[1], x0 + d.tile + d.outer[1], y0 + d.tile + d.outer[1]);
            for _ in 0..d.max_lines {
                let (bi, bv) = acc.iter().enumerate().fold((0, 0.0), |m, (i, &v)| if v > m.1 { (i, v) } else { m });
                if bv < min_votes {
                    break;
                }
                let (t, r) = (bi / nr, bi % nr);
                let rho = (r as f64 + 0.5) * d.rho - rmax;
                let n0 = P { x: cos_t[t], y: sin_t[t] };
                let near = |k: usize, n: P, rho: f64, tol: f64| (gx::dot(gx::sub(pts[k].p, ctr), n) - rho).abs() < tol;
                let inl: Vec<usize> = local.iter().copied().filter(|&k| near(k, n0, rho, d.inlier)).collect();
                let m: f64 = inl.iter().map(|&k| pts[k].w).sum();
                if m <= 0.0 {
                    break;
                }
                // the line refit to its inliers (weighted principal axis)
                let c = inl.iter().fold(P { x: 0.0, y: 0.0 }, |a, &k| gx::add(a, gx::mul(gx::sub(pts[k].p, ctr), pts[k].w / m)));
                let (mut sxx, mut sxy, mut syy) = (0.0, 0.0, 0.0);
                for &k in &inl {
                    let dv = gx::sub(gx::sub(pts[k].p, ctr), c);
                    sxx += pts[k].w * dv.x * dv.x;
                    sxy += pts[k].w * dv.x * dv.y;
                    syy += pts[k].w * dv.y * dv.y;
                }
                let th = 0.5 * (2.0 * sxy).atan2(sxx - syy);
                let u = P { x: th.cos(), y: th.sin() };
                let n1 = gx::perp(u);
                let rho1 = gx::dot(c, n1);
                let on: Vec<usize> = local.iter().copied().filter(|&k| near(k, n1, rho1, d.refit)).collect();
                let mut along: Vec<f64> = on.iter().map(|&k| gx::dot(gx::sub(pts[k].p, ctr), u)).collect();
                along.sort_by(|a, b| a.total_cmp(b));
                let base = gx::add(ctr, gx::mul(n1, rho1));
                let mut s = 0;
                for i in 1..=along.len() {
                    if i == along.len() || along[i] - along[i - 1] > gap {
                        let (t0, t1) = (along[s], along[i - 1]);
                        if t1 - t0 >= d.min_run {
                            if let Some(sg) = judge(d, gx::add(base, gx::mul(u, t0)), gx::add(base, gx::mul(u, t1)), pts, &near_box, cx) {
                                segs.push(sg);
                            }
                        }
                        s = i;
                    }
                }
                let mut gone = inl;
                gone.extend(on);
                gone.sort_unstable();
                gone.dedup();
                for &k in &gone {
                    vote(&mut acc, k, -1.0);
                }
                local.retain(|k| gone.binary_search(k).is_err());
            }
        }
    }
    segs
}

/// the lines kept: merged, each once, hedges over fences on the same line, eaves out
pub(super) fn keep(d: &Lines, segs: Vec<Seg>, walls: &[Vec<P>]) -> Vec<Seg> {
    let g = &d.merge;
    let mut merged = merge_collinear(segs, g);
    let len = |s: &Seg| gx::dist(s.a, s.b);
    merged.sort_by(|x, y| len(y).total_cmp(&len(x)).then(x.a.x.total_cmp(&y.a.x)).then(x.a.y.total_cmp(&y.a.y)));
    let mut kept: Vec<Seg> = vec![];
    for sg in merged {
        let off = if sg.hedge { g.dup_hedge } else { g.dup_fence };
        if !kept.iter().any(|k| k.hedge == sg.hedge && along_share(&sg, k, off, g.dup_angle_deg) > g.dup_share) {
            kept.push(sg);
        }
    }
    let hedges: Vec<Seg> = kept.iter().copied().filter(|s| s.hedge).collect();
    kept.into_iter()
        .filter(|s| s.hedge || !hedges.iter().any(|h| along_share(s, h, g.hedge_off, g.hedge_angle_deg) > g.dup_share))
        .filter(|s| s.hedge || s.height < d.eave.height || !along_wall(s, walls, &d.eave))
        .filter(|s| len(s) >= d.min_len)
        .collect()
}

/// the detector over a place's lidar: (line, height, hedge); None where the raster lacks a band
pub(super) fn lidar_lines(w: &World, d: &Lines, blocked: &dyn Fn(P) -> bool, walls: &[Vec<P>]) -> Option<Vec<Seg>> {
    let r = w.raster(&d.raster)?;
    let (mb, hb, vb, xb, db) = (r.band(&d.mid_band)?, r.band(&d.height_band)?, r.band(&d.veg_band)?, r.band(&d.multi_band)?, r.band(&d.density_band)?);
    let pm2 = r.pixel_m() * r.pixel_m();
    let mut pts = vec![];
    let (mut dsum, mut dn) = (0.0, 0usize);
    for y in 0..r.h {
        for x in 0..r.w {
            let p = r.at_px(x as f64, y as f64);
            if !w.in_bounds(p) {
                continue;
            }
            let dens = r.get(db, x, y) as f64;
            if dens > 0.0 {
                dsum += dens;
                dn += 1;
            }
            let m = r.get(mb, x, y) as f64;
            if m <= 0.0 || blocked(p) {
                continue;
            }
            let h = r.get(hb, x, y) as f64;
            let multi = r.get(xb, x, y) as f64;
            // a roof's returns are single: what stands at fence height under one is its wall
            if h >= d.roof_height && multi < d.veg_min {
                continue;
            }
            let cv = r.get(vb, x, y);
            let veg = if cv.is_finite() { cv as f64 >= d.veg_min } else { multi >= d.veg_min };
            let hag = if h >= d.height[0] && h <= d.height[1] { h } else { f64::NAN };
            pts.push(Bp { p, w: m, hag, veg });
        }
    }
    let density = if dn > 0 { dsum / dn as f64 / pm2 } else { 0.0 };
    let ndsm = |p: P| r.at(hb, p).map(|v| v as f64);
    let classed = (0..r.w * r.h).any(|i| r.data[vb].get(i).is_finite());
    let classed_veg = |a: P, b: P| -> Option<f64> {
        if !classed {
            return None;
        }
        let n = (gx::dist(a, b) / r.pixel_m()).ceil().max(1.0) as usize;
        let v: Vec<f64> = (0..=n).filter_map(|k| r.at(vb, gx::lerp(a, b, k as f64 / n as f64))).filter(|v| v.is_finite()).map(|v| v as f64).collect();
        (!v.is_empty()).then(|| v.iter().sum::<f64>() / v.len() as f64)
    };
    let cx = Ctx { ndsm: &ndsm, density, classed_veg: &classed_veg };
    let segs = detect(d, &pts, (P { x: -w.half, y: -w.half }, P { x: w.half, y: w.half }), &cx);
    Some(keep(d, segs, walls))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::barrier::def::Def;

    fn def() -> Lines {
        let d: Def = crate::test_def("barrier");
        d.lines
    }

    fn init() {
        map::defs::init(&map::defs::test_root());
    }

    /// a fence along y = 0 from x = -8 to 8 (one cell wide, dense), scattered lawn returns, and a
    /// thick bush that is no line
    fn scene() -> Vec<Bp> {
        let mut pts = vec![];
        let mut x = -8.0;
        while x <= 8.0 {
            pts.push(Bp { p: P { x, y: 0.1 }, w: 6.0, hag: 1.6, veg: false });
            x += 0.5;
        }
        for i in 0..6 {
            for j in 0..6 {
                pts.push(Bp { p: P { x: 3.0 + i as f64 * 0.5, y: 4.0 + j as f64 * 0.5 }, w: 4.0, hag: 1.2, veg: true });
            }
        }
        pts
    }

    #[test]
    fn finds_a_fence_line_and_not_a_bush() {
        init();
        let d = def();
        let ndsm = |p: P| Some(if p.y.abs() < 0.3 && p.x.abs() <= 8.0 { 1.6 } else { 0.0 });
        let none = |_: P, _: P| None;
        let cx = Ctx { ndsm: &ndsm, density: 40.0, classed_veg: &none };
        let segs = detect(&d, &scene(), (P { x: -12.0, y: -12.0 }, P { x: 12.0, y: 12.0 }), &cx);
        let kept = keep(&d, segs, &[]);
        assert_eq!(kept.iter().filter(|s| !s.hedge).count(), 1, "{kept:?}");
        let f = kept.iter().find(|s| !s.hedge).unwrap();
        assert!((gx::dist(f.a, f.b) - 16.0).abs() < 1.5, "{f:?}");
        assert!(f.a.y.abs() < 0.3 && f.b.y.abs() < 0.3);
        assert!((f.height - 1.6).abs() < 0.01);
    }

    #[test]
    fn a_line_along_a_wall_is_its_eave() {
        init();
        let d = def();
        let wall = vec![vec![P { x: -10.0, y: 0.5 }, P { x: 10.0, y: 0.5 }, P { x: 10.0, y: 10.0 }, P { x: -10.0, y: 10.0 }, P { x: -10.0, y: 0.5 }]];
        let s = Seg { a: P { x: -8.0, y: 0.0 }, b: P { x: 8.0, y: 0.0 }, height: d.eave.height + 0.2, hedge: false };
        assert!(along_wall(&s, &wall, &d.eave));
        assert!(keep(&d, vec![s], &wall).is_empty());
        let low = Seg { height: d.eave.height - 0.5, ..s };
        assert_eq!(keep(&d, vec![low], &wall).len(), 1);
    }
}
