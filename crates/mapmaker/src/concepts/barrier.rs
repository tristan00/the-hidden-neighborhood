//! Barriers: fences, walls and hedges, only where a source shows one. Mapped barrier lines (any
//! fact source) are drawn as mapped. Hedges are also seen in the canopy height: vegetation between
//! hedge and tree height running along a lot line. Fences are also seen in lidar as thin standing
//! lines off the carriageway, and along lot lines. No barrier is assumed.
//!
//! What each barrier is (kind), how it is built (form: picket, panel, chain-link, railing, wall,
//! railings on a plinth, hedge, ...), its material and height are fused per attribute: a source's
//! own words first (OSM barrier, fence_type, material, wall, height; a city layer's type text),
//! then the barrier's own lidar (height; foliage share of its returns: hedge; how much ground it
//! lets through: open or solid; a dense low band under sparse returns: a plinth under railings),
//! then the aerial imagery (vegetation along it: a hedge), then for height only the place's tagged
//! median or a default (inferred). A kind, form or material nothing states stays unknown and is
//! counted; there is no regional default.

use crate::core::claims::matches;
use crate::core::gx::{self, P};
use crate::core::map::{Barrier, BarrierBase};
use crate::core::world::World;
use anyhow::Result;
use geo::{Contains, Distance, Intersects};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Kind {
    height: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Hedge {
    canopy: String,
    band: String,
    vegetation_class: String,
    height: [f64; 2],
    /// a lot-line point has a hedge when such vegetation is this close
    reach: f64,
    /// no vegetation of tree height within this distance (a crown's tapering edge is not a hedge)
    clear: f64,
    sample: f64,
    min_len: f64,
}

/// each barrier's own lidar, measured across its line at samples along it
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Measure {
    raster: String,
    height_band: String,
    ground_band: String,
    mid_band: String,
    veg_band: String,
    profile: Vec<String>,
    profile_edges: Vec<f64>,
    sample: f64,
    reach: f64,
    stand: f64,
    top: f64,
    min_seen: f64,
    side: f64,
    veg_min: f64,
    open_min: f64,
    solid_max: f64,
    plinth_gap: f64,
    plinth_max: f64,
    upper: [f64; 2],
    max_thickness: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Imagery {
    classes: Vec<String>,
    hedge_min: f64,
}

/// barriers seen in a lidar raster: thin lines of cells standing between fence heights over the
/// ground (thin: gone after an opening by one cell, which keeps cars, shrubs and roofs), long and
/// mostly straight, away from buildings and from mapped barriers
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Lidar {
    raster: String,
    band: String,
    /// band counting returns at fence height, and the count a cell needs
    mid_band: String,
    mid_min: f64,
    /// a cell over `roof_height` with a vegetation share under `veg_min` is roof; fence cells
    /// within `roof_gap` of a roof are its walls
    veg_band: String,
    veg_min: f64,
    roof_height: f64,
    roof_gap: f64,
    /// fence heights: the line's height is its cells' median surface height, capped at the top
    height: [f64; 2],
    /// a line traced end to end must make this length (m) ...
    min_len: f64,
    /// ... and its cells spread over it no wider than this on average (m; a blob's rim is wider)
    max_width: f64,
    /// lines this close to a building footprint (its rim) or to a mapped barrier are left out
    building_gap: f64,
    mapped_gap: f64,
    /// simplification tolerance of the traced line (m)
    simplify: f64,
}

/// fences along lot lines, seen in the lidar: returns at fence height along a lot line more often
/// than in the yards beside it. Each sample along a lot line is a hit when a return at fence height
/// (not under a crown) lies within `reach` across the line; the yards' rate is the same test `probe`
/// metres to either side, pooled over the place. A run of a lot line is a fence when its hits beat
/// that rate by `z` standard deviations over at least `min_len`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LotLidar {
    raster: String,
    mid_band: String,
    veg_band: String,
    veg_min: f64,
    height_band: String,
    height: [f64; 2],
    reach: f64,
    probe: f64,
    sample: f64,
    z: f64,
    min_len: f64,
    building_gap: f64,
    min_hits: f64,
}

/// what a barrier's own lidar shows
#[derive(Debug, Clone, Default, PartialEq)]
struct Seen {
    /// share of the samples standing
    seen: f64,
    /// median top over the ground (m)
    height: f64,
    /// median width across of the standing cells (m)
    thickness: f64,
    /// ground returns on the barrier's cells over those on open ground beside it (capped at 1)
    see_through: Option<f64>,
    /// share of the returns at fence height that split their pulse
    veg: Option<f64>,
    /// returns per profile band, summed over the barrier's cells
    profile: Vec<f64>,
}

/// the samples along a line: (point, unit left normal)
fn samples(line: &[P], step: f64) -> Vec<(P, P)> {
    let len = gx::length(line);
    if len <= 0.0 {
        return vec![];
    }
    let k = (len / step).ceil().max(1.0) as usize;
    (0..k)
        .map(|i| {
            let (p, t) = gx::along(line, (i as f64 + 0.5) * len / k as f64);
            (p, gx::perp(t))
        })
        .collect()
}

/// a barrier's own lidar along its line; None where the raster or a band is missing
fn measure(w: &World, d: &Measure, line: &[P]) -> Option<Seen> {
    let r = w.raster(&d.raster)?;
    let (hb, gb, mb, vb) = (r.band(&d.height_band)?, r.band(&d.ground_band)?, r.band(&d.mid_band)?, r.band(&d.veg_band)?);
    let pbs: Vec<usize> = d.profile.iter().map(|b| r.band(b)).collect::<Option<_>>()?;
    let pm = r.pixel_m();
    let k = (d.reach / pm).ceil() as i64;
    let kmax = (d.max_thickness / pm).ceil() as i64;
    let ks = (d.side / pm).round().max(1.0) as i64;
    let ss = samples(line, d.sample);
    let (mut seen, mut hs, mut ws) = (0usize, vec![], vec![]);
    let (mut g_line, mut g_side, mut veg_w, mut mid_w) = (0.0, 0.0, 0.0, 0.0);
    let mut prof = vec![0.0; pbs.len()];
    for &(p, n) in &ss {
        let at = |j: i64| gx::add(p, gx::mul(n, j as f64 * pm));
        let h = |j: i64| r.at(hb, at(j)).map(|v| v as f64);
        // standing at a barrier's height (taller is a crown or a roof over it)
        let stands = |j: i64| h(j).is_some_and(|v| v >= d.stand && v <= d.top);
        let open = |j: i64| h(j).is_some_and(|v| v < d.stand);
        // the barrier here: the tallest standing cell within reach of the line
        let Some((j0, top)) = (-k..=k).filter(|j| stands(*j)).filter_map(|j| h(j).map(|v| (j, v))).max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.abs().cmp(&a.0.abs()))) else { continue };
        seen += 1;
        hs.push(top);
        // its width: the run of standing cells through it
        let (mut a, mut b) = (j0, j0);
        while j0 - a < kmax && stands(a - 1) {
            a -= 1;
        }
        while b - j0 < kmax && stands(b + 1) {
            b += 1;
        }
        ws.push((b - a + 1) as f64 * pm);
        let cells = (b - a + 1) as f64;
        // ground let through: per cell on the barrier against per cell on open ground beside it
        let side: Vec<f64> = [a - ks, b + ks].iter().filter(|j| open(**j)).filter_map(|j| r.at(gb, at(*j))).map(|v| v as f64).collect();
        if !side.is_empty() {
            let gs = side.iter().sum::<f64>() / side.len() as f64;
            if gs > 0.0 {
                g_line += (a..=b).filter_map(|j| r.at(gb, at(j))).map(|v| v as f64).sum::<f64>() / cells;
                g_side += gs;
            }
        }
        for j in a..=b {
            let q = at(j);
            let m = r.at(mb, q).unwrap_or(0.0) as f64;
            // a survey that does not classify vegetation has no share here (NaN)
            if let Some(v) = r.at(vb, q).filter(|v| v.is_finite()) {
                mid_w += m;
                veg_w += m * v as f64;
            }
            for (i, pb) in pbs.iter().enumerate() {
                prof[i] += r.at(*pb, q).unwrap_or(0.0) as f64;
            }
        }
    }
    if ss.is_empty() {
        return None;
    }
    let med = |v: &mut Vec<f64>| {
        v.sort_by(|a, b| a.total_cmp(b));
        v.get(v.len() / 2).copied().unwrap_or(0.0)
    };
    Some(Seen {
        seen: seen as f64 / ss.len() as f64,
        height: med(&mut hs),
        thickness: med(&mut ws),
        see_through: (g_side > 0.0).then(|| (g_line / g_side).min(1.0)),
        veg: (mid_w > 0.0).then(|| veg_w / mid_w),
        profile: prof,
    })
}

impl Seen {
    /// what the lidar tells of the form: hedge (vegetation-class returns), open or solid (None when
    /// it did not see it or cannot tell)
    fn form(&self, d: &Measure) -> Option<&'static str> {
        if self.seen < d.min_seen {
            return None;
        }
        if self.veg.is_some_and(|v| v >= d.veg_min) {
            return Some("hedge");
        }
        // between the two the lidar sees the barrier but cannot tell
        match self.see_through {
            Some(t) if t >= d.open_min => Some("open"),
            Some(t) if t <= d.solid_max => Some("solid"),
            _ => None,
        }
    }

    /// the top of a plinth: the densest profile band lies under the barrier's top by `plinth_gap`
    /// and the bands above it hold a sparse share of the returns (bars on a low wall)
    fn plinth(&self, d: &Measure) -> Option<f64> {
        if self.seen < d.min_seen || self.veg.is_some_and(|v| v >= d.veg_min) {
            return None;
        }
        let total: f64 = self.profile.iter().sum();
        if total <= 0.0 {
            return None;
        }
        let (k, _) = self.profile.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1))?;
        let top = *d.profile_edges.get(k + 1)?;
        let above = self.profile[k + 1..].iter().sum::<f64>() / total;
        (top <= d.plinth_max && self.height - top >= d.plinth_gap && above >= d.upper[0] && above <= d.upper[1]).then_some(top)
    }
}

/// the share of a line's samples on the given aerial cover classes; None without aerial cover
fn green(w: &World, d: &Imagery, line: &[P], step: f64) -> Option<f64> {
    let cov = w.cover.as_ref()?;
    let ss = samples(line, step);
    let seen: Vec<bool> = ss.iter().filter_map(|(p, _)| cov.at(*p)).map(|c| d.classes.iter().any(|k| k == c)).collect();
    (!seen.is_empty()).then(|| seen.iter().filter(|x| **x).count() as f64 / seen.len() as f64)
}

/// lower-cased, every run of other characters made one "_"
fn words_of(s: &str) -> String {
    let mut out = String::new();
    for ch in s.to_lowercase().chars() {
        if ch.is_alphanumeric() {
            out.push(ch);
        } else if !out.ends_with('_') {
            out.push('_');
        }
    }
    out
}

/// the first entry one of whose words occurs in the text
fn word_match<'a>(text: &str, table: &'a [(String, Vec<String>)]) -> Option<&'a str> {
    let t = words_of(text);
    table.iter().find(|(_, ws)| ws.iter().any(|w| t.contains(&words_of(w)))).map(|(v, _)| v.as_str())
}

/// the first attribute (in order) whose text names an entry: (entry, attribute)
fn stated<'a>(c: &crate::core::claims::Claim, attrs: &[String], table: &'a [(String, Vec<String>)]) -> Option<(&'a str, String)> {
    attrs.iter().find_map(|a| c.s(a).and_then(|t| word_match(t, table)).map(|v| (v, a.clone())))
}

/// (polyline, height) of fences along lot lines, and the yards' hit rate
fn lot_line_fences(w: &World, d: &LotLidar, blds: &geo::MultiPolygon, taken: &[Vec<P>]) -> Option<(Vec<(Vec<P>, f64)>, f64, usize)> {
    let r = w.raster(&d.raster)?;
    let (mb, vb, hb) = (r.band(&d.mid_band)?, r.band(&d.veg_band)?, r.band(&d.height_band)?);
    let pm = r.pixel_m();
    // where no fence is looked for, as a mask on the raster: the carriageway, the walls of
    // buildings, and mapped barriers
    let mut blocked = vec![false; r.w * r.h];
    let taken_mp: Vec<geo::MultiPolygon> = taken.iter().filter(|l| l.len() >= 2).map(|l| geo::Buffer::buffer(&geo::LineString::new(l.clone()), d.reach)).collect();
    for m in [w.net.carriage.clone(), geo::Buffer::buffer(blds, d.building_gap)].iter().chain(taken_mp.iter()) {
        let rings: Vec<Vec<(f64, f64)>> = gx::rings_of(m).iter().map(|ring| ring.iter().map(|q| r.px(P { x: q[0], y: q[1] })).collect()).collect();
        crate::render::scan_fill(&rings, r.w as i64, r.h as i64, |x, y| blocked[y as usize * r.w + x as usize] = true);
    }
    let free = |p: P| {
        let (x, y) = r.px(p);
        x >= 0.0 && y >= 0.0 && (x as usize) < r.w && (y as usize) < r.h && !blocked[y as usize * r.w + x as usize]
    };
    // a return at fence height not under a crown, somewhere across the window centred `off` from p
    let window = |p: P, n: P, off: f64| -> (bool, Option<f64>) {
        let k = (d.reach / pm).ceil() as i64;
        let mut seen = false;
        let mut best: Option<f64> = None;
        for j in -k..=k {
            let o = off + j as f64 * pm;
            let q = gx::add(p, gx::mul(n, o));
            let (Some(m), Some(v)) = (r.at(mb, q), r.at(vb, q)) else { continue };
            if (v as f64) >= d.veg_min {
                continue;
            }
            seen = true;
            if (m as f64) >= d.min_hits && best.is_none_or(|b: f64| (o - off).abs() < (b - off).abs()) {
                best = Some(o);
            }
        }
        (seen, best)
    };
    let usable = |p: P| w.in_bounds(p) && free(p);
    // lot lines once each, as chains of samples: (point, unit normal)
    let mut done: Vec<(P, P)> = vec![];
    let mut chains: Vec<Vec<(P, P)>> = vec![];
    let eps = gx::gd().eps_len.sqrt();
    for lot in &w.lots {
        for poly in &lot.poly.0 {
            let mut cur: Vec<(P, P)> = vec![];
            for s in poly.exterior().0.windows(2) {
                if done.iter().any(|(a, b)| (gx::dist(*a, s[1]) < eps && gx::dist(*b, s[0]) < eps) || (gx::dist(*a, s[0]) < eps && gx::dist(*b, s[1]) < eps)) {
                    if !cur.is_empty() {
                        chains.push(std::mem::take(&mut cur));
                    }
                    continue;
                }
                done.push((s[0], s[1]));
                let len = gx::dist(s[0], s[1]);
                if len < eps {
                    continue;
                }
                let t = gx::mul(gx::sub(s[1], s[0]), 1.0 / len);
                let n = P { x: -t.y, y: t.x };
                let k = (len / d.sample).ceil().max(1.0) as usize;
                for i in 0..k {
                    cur.push((gx::lerp(s[0], s[1], (i as f64 + 0.5) / k as f64), n));
                }
            }
            if !cur.is_empty() {
                chains.push(cur);
            }
        }
    }
    // the yards' rate, pooled
    let (mut bh, mut bn) = (0usize, 0usize);
    for c in &chains {
        for &(p, n) in c {
            if !usable(p) {
                continue;
            }
            for off in [-d.probe, d.probe] {
                let q = gx::add(p, gx::mul(n, off));
                if !usable(q) {
                    continue;
                }
                let (seen, hit) = window(p, n, off);
                if seen {
                    bn += 1;
                    bh += usize::from(hit.is_some());
                }
            }
        }
    }
    if bn == 0 {
        return Some((vec![], 0.0, 0));
    }
    let b = bh as f64 / bn as f64;
    let mut out = vec![];
    for c in &chains {
        // per sample: None unseen, Some(None) miss, Some(Some(offset)) hit
        let e: Vec<Option<Option<f64>>> = c.iter().map(|&(p, n)| if usable(p) { let (seen, hit) = window(p, n, 0.0); seen.then_some(hit) } else { None }).collect();
        // runs: the best-scoring stretch (hits minus the yards' rate), then the parts either side
        let mut todo = vec![(0usize, e.len())];
        while let Some((lo, hi)) = todo.pop() {
            let (mut best, mut cur, mut start, mut span) = (0.0, 0.0, lo, (lo, lo));
            for i in lo..hi {
                // an unusable sample (a building, the road, a mapped barrier) ends a run
                let Some(x) = e[i] else {
                    cur = 0.0;
                    start = i + 1;
                    continue;
                };
                let s = if x.is_some() { 1.0 - b } else { -b };
                if cur <= 0.0 {
                    cur = 0.0;
                    start = i;
                }
                cur += s;
                if cur > best {
                    best = cur;
                    span = (start, i + 1);
                }
            }
            if span.1 <= span.0 {
                continue;
            }
            let seen: Vec<Option<f64>> = e[span.0..span.1].iter().flatten().copied().collect();
            let (n, k) = (seen.len() as f64, seen.iter().filter(|x| x.is_some()).count() as f64);
            let len = (span.1 - span.0) as f64 * d.sample;
            let z = (k - n * b) / (n * b * (1.0 - b)).sqrt().max(f64::EPSILON);
            if len >= d.min_len && z >= d.z {
                // the fence stands where its returns are: the line moved by their median offset
                let mut offs: Vec<f64> = seen.iter().flatten().copied().collect();
                offs.sort_by(|a, b| a.total_cmp(b));
                // not moved onto the road, a wall or a mapped barrier
                let off = Some(offs[offs.len() / 2]).filter(|o| (span.0..span.1).all(|i| usable(gx::add(c[i].0, gx::mul(c[i].1, *o))))).unwrap_or(0.0);
                // a chain turns at lot corners: every sample's moved point, simplified
                let pts: Vec<P> = (span.0..span.1).map(|i| gx::add(c[i].0, gx::mul(c[i].1, off))).collect();
                let mut hs: Vec<f64> = (span.0..span.1).filter_map(|i| r.at(hb, gx::add(c[i].0, gx::mul(c[i].1, off)))).map(|h| h as f64).filter(|h| *h >= d.height[0] && *h <= d.height[1]).collect();
                hs.sort_by(|a, b| a.total_cmp(b));
                let h = hs.get(hs.len() / 2).copied().unwrap_or(0.0);
                out.push((simplify(&pts, d.sample / 2.0), h));
                todo.push((lo, span.0));
                todo.push((span.1, hi));
            }
        }
    }
    Some((out, b, bn))
}

/// thin standing lines in the lidar: (polyline, median height)
fn lidar_lines(w: &World, d: &Lidar, blds: &geo::MultiPolygon) -> Option<Vec<(Vec<P>, f64)>> {
    let r = w.raster(&d.raster)?;
    let b = r.band(&d.band)?;
    let (nx, ny) = (r.w, r.h);
    let hv = |i: usize| r.data[b].get(i) as f64;
    // standing at fence height: returns in the band's height range (even under a crown)
    let mb = r.band(&d.mid_band)?;
    let vb = r.band(&d.veg_band)?;
    // roofs: cells above roof height whose returns are single (foliage splits pulses); a facade's
    // returns at fence height beside them are walls, not fences
    let roof: Vec<bool> = (0..nx * ny).map(|i| hv(i) >= d.roof_height && (r.data[vb].get(i) as f64) < d.veg_min).collect();
    let rk = (d.roof_gap / r.pixel_m()).ceil() as i64;
    let near_roof = |i: usize| -> bool {
        let (x, y) = ((i % nx) as i64, (i / nx) as i64);
        (-rk..=rk).any(|dy| (-rk..=rk).any(|dx| {
            let (u, t) = (x + dx, y + dy);
            u >= 0 && t >= 0 && (u as usize) < nx && (t as usize) < ny && roof[t as usize * nx + u as usize]
        }))
    };
    // returns at fence height count under open sky or a roof edge, not under a crown, where
    // trunks, branches and shrubs give them too
    let m: Vec<bool> = (0..nx * ny)
        .map(|i| {
            let v = hv(i);
            let under_crown = (r.data[vb].get(i) as f64) >= d.veg_min;
            ((v >= d.height[0] && v <= d.height[1]) || (r.data[mb].get(i) as f64 >= d.mid_min && !under_crown)) && !roof[i]
        })
        .collect();
    // opening by a 3x3 square: erode then dilate
    let morph = |src: &[bool], grow: bool| -> Vec<bool> {
        let mut out = vec![false; src.len()];
        for y in 0..ny {
            for x in 0..nx {
                let mut v = !grow;
                for dy in -1i64..=1 {
                    for dx in -1i64..=1 {
                        let (u, t) = (x as i64 + dx, y as i64 + dy);
                        let s = u >= 0 && t >= 0 && (u as usize) < nx && (t as usize) < ny && src[t as usize * nx + u as usize];
                        if grow { v |= s } else { v &= s }
                    }
                }
                out[y * nx + x] = v;
            }
        }
        out
    };
    let opened = morph(&morph(&m, false), true);
    // on a carriageway, low thin returns are vehicles and road furniture, not fences
    let carriage = &w.net.carriage;
    let thin: Vec<bool> = (0..nx * ny).map(|i| m[i] && !opened[i] && !near_roof(i) && !carriage.contains(&geo::Point(r.at_px((i % nx) as f64, (i / nx) as f64)))).collect();
    let pm = r.pixel_m();
    let nb = |i: usize| -> Vec<usize> {
        let (x, y) = ((i % nx) as i64, (i / nx) as i64);
        let mut v = vec![];
        for dy in -1i64..=1 {
            for dx in -1i64..=1 {
                let (u, t) = (x + dx, y + dy);
                if (dx, dy) != (0, 0) && u >= 0 && t >= 0 && (u as usize) < nx && (t as usize) < ny {
                    v.push(t as usize * nx + u as usize);
                }
            }
        }
        v
    };
    let mut seen = vec![false; nx * ny];
    let mut out = vec![];
    for start in 0..nx * ny {
        if !thin[start] || seen[start] {
            continue;
        }
        // the component
        let mut comp = vec![start];
        seen[start] = true;
        let mut k = 0;
        while k < comp.len() {
            for j in nb(comp[k]) {
                if thin[j] && !seen[j] {
                    seen[j] = true;
                    comp.push(j);
                }
            }
            k += 1;
        }
        if (comp.len() as f64) * pm < d.min_len {
            continue;
        }
        // trace: the farthest cell from any cell, then the farthest from that, and the path between
        let inc: std::collections::HashSet<usize> = comp.iter().copied().collect();
        let bfs = |from: usize| -> (usize, std::collections::HashMap<usize, usize>) {
            let mut prev = std::collections::HashMap::new();
            prev.insert(from, from);
            let mut q = std::collections::VecDeque::from([from]);
            let mut last = from;
            while let Some(c) = q.pop_front() {
                last = c;
                for j in nb(c) {
                    if inc.contains(&j) && !prev.contains_key(&j) {
                        prev.insert(j, c);
                        q.push_back(j);
                    }
                }
            }
            (last, prev)
        };
        let (a, _) = bfs(comp[0]);
        let (bend, prev) = bfs(a);
        let mut path = vec![bend];
        while *path.last().unwrap() != a {
            path.push(prev[path.last().unwrap()]);
        }
        let pts: Vec<P> = path.iter().map(|&i| r.at_px((i % nx) as f64, (i / nx) as f64)).collect();
        if comp.len() as f64 * pm * pm / gx::length(&pts).max(pm) > d.max_width {
            continue;
        }
        let line = simplify(&pts, d.simplify);
        if gx::length(&line) < d.min_len || !line.iter().all(|p| w.in_bounds(*p)) {
            continue;
        }
        if line.iter().any(|p| blds.contains(&geo::Point(*p)) || geo::Euclidean.distance(&geo::Point(*p), blds) < d.building_gap) {
            continue;
        }
        let mut hs: Vec<f64> = comp.iter().map(|&i| hv(i).min(d.height[1])).collect();
        hs.sort_by(|x, y| x.total_cmp(y));
        out.push((line, hs[hs.len() / 2]));
    }
    Some(out)
}

/// Douglas-Peucker
fn simplify(l: &[P], tol: f64) -> Vec<P> {
    if l.len() < 3 {
        return l.to_vec();
    }
    let (a, b) = (l[0], l[l.len() - 1]);
    let (k, dmax) = (1..l.len() - 1).map(|i| (i, gx::seg_dist(l[i], a, b))).fold((0, 0.0), |m, x| if x.1 > m.1 { x } else { m });
    if dmax <= tol {
        return vec![a, b];
    }
    let mut left = simplify(&l[..=k], tol);
    let right = simplify(&l[k..], tol);
    left.pop();
    left.extend(right);
    left
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    lidar: Lidar,
    lot_lidar: LotLidar,
    own_lidar: Measure,
    imagery: Imagery,
    kind: BTreeMap<String, Kind>,
    /// barrier types that may cross a carriageway (gates, bollards across a drive)
    on_road: String,
    /// pieces shorter than this (m) left after cutting at the carriageway are dropped
    clip_min: f64,
    /// barrier types drawn (others, like kerbs, belong to other concepts)
    types: String,
    /// the kind of a mapped barrier whose source states none
    untyped: String,
    /// a material or form nothing states
    unknown: String,
    lot_probe: f64,
    hedge: Hedge,
    height_valid: [f64; 2],
    form_words: Vec<(String, Vec<String>)>,
    form_attrs: Vec<String>,
    material_words: Vec<(String, Vec<String>)>,
    material_attrs: Vec<String>,
    form_material: BTreeMap<String, String>,
    kind_form: BTreeMap<String, String>,
    form_kind: BTreeMap<String, String>,
    wall_kinds: String,
    open_forms: String,
    plinth_height: f64,
}

/// a barrier while its attributes are fused: the map record (kind, form, material and base as far
/// as its source states them) and its height when its source or detector gave one
struct Draft {
    b: Barrier,
    height: Option<f64>,
}

fn draft(kind: &str, unknown: &str, line: &[P], lot: Option<usize>, source: &str) -> Barrier {
    Barrier {
        kind: kind.into(),
        material: unknown.into(),
        line: gx::line_of(line),
        height: 0.0,
        gates: vec![],
        lot,
        inferred: false,
        source: source.into(),
        form: unknown.into(),
        base: None,
        thickness: None,
        see_through: None,
        attr_src: BTreeMap::new(),
    }
}

/// tallies for the ledger
#[derive(Default)]
struct Tally {
    from: BTreeMap<String, usize>,
    conflicts: Vec<String>,
}

impl Tally {
    fn got(&mut self, b: &mut Barrier, attr: &str, src: &str, how: &str) {
        b.attr_src.insert(attr.into(), src.into());
        *self.from.entry(format!("barrier {attr} from {how}")).or_default() += 1;
    }
}

/// a barrier's kind, form, material, base and height, fused over what its source states, what its
/// own lidar shows and what the imagery shows
fn fuse(w: &World, d: &Def, dr: &mut Draft, t: &mut Tally) {
    let line: Vec<P> = dr.b.line.iter().map(|q| P { x: q[0], y: q[1] }).collect();
    let seen = measure(w, &d.own_lidar, &line);
    let lf = seen.as_ref().and_then(|s| s.form(&d.own_lidar));
    let plinth = seen.as_ref().and_then(|s| s.plinth(&d.own_lidar));
    // the imagery speaks where the lidar did not see the barrier
    let (lsrc, isrc) = (d.own_lidar.raster.as_str(), "aerial_cover");
    // the imagery tells a hedge where the lidar does not classify vegetation or did not see the barrier
    let classed = seen.as_ref().is_some_and(|s| s.seen >= d.own_lidar.min_seen && s.veg.is_some());
    let img_hedge = !classed && green(w, &d.imagery, &line, d.own_lidar.sample).is_some_and(|g| g >= d.imagery.hedge_min);
    let (lf, fsrc, fhow) = if img_hedge { (Some("hedge"), isrc, "imagery") } else { (lf, lsrc, "lidar") };
    let b = &mut dr.b;
    let at = format!("({:.0}, {:.0})", b.line[0][0], b.line[0][1]);
    let untyped = b.kind == d.untyped;
    let walled = matches(Some(&b.kind), &d.wall_kinds);
    if b.form == d.unknown {
        let kf = d.kind_form.get(&b.kind).cloned();
        let ksrc = b.attr_src.get("kind").cloned().unwrap_or_default();
        match (kf, lf) {
            // the kind is the form (hedge, guard rail, ...), walls aside: a wall may carry railings
            (Some(f), _) if f != "wall" => {
                b.form = f;
                t.got(b, "form", &ksrc, "the kind");
            }
            (_, Some(lf)) if lf != "hedge" && plinth.is_some() && (untyped || walled || b.kind == "fence") => {
                b.form = "open".into();
                b.base = Some(BarrierBase { height: plinth.unwrap_or_default(), material: d.unknown.clone() });
                t.got(b, "form", lsrc, "lidar");
                t.got(b, "base", lsrc, "lidar");
                if untyped {
                    b.kind = "wall".into();
                    t.got(b, "kind", lsrc, "lidar");
                }
            }
            (_, Some("hedge")) if !untyped && b.kind != "hedge" => {
                t.conflicts.push(format!("{} from {} near {}: the {fhow} shows foliage along it", b.kind, b.source, at));
                if walled {
                    b.form = "wall".into();
                    t.got(b, "form", &ksrc, "the kind");
                }
            }
            // a wall is solid whatever the lidar lets through
            (Some(f), Some(_)) => {
                b.form = f;
                t.got(b, "form", &ksrc, "the kind");
            }
            (None, Some(lf)) => {
                b.form = lf.into();
                t.got(b, "form", fsrc, fhow);
            }
            (Some(f), None) => {
                b.form = f;
                t.got(b, "form", &ksrc, "the kind");
            }
            (None, None) => {}
        }
    }
    // the kind of an untyped barrier from its form
    if b.kind == d.untyped {
        if let Some(k) = d.form_kind.get(&b.form) {
            let src = b.attr_src.get("form").cloned().unwrap_or_default();
            b.kind = k.clone();
            t.got(b, "kind", &src, "the form");
        }
    }
    // a plinth a source states: its height from the lidar, else drawn at the def's height (inferred)
    if let Some(base) = b.base.as_mut().filter(|x| x.height.is_nan()) {
        match plinth {
            Some(h) => {
                base.height = h;
                t.got(b, "base_height", lsrc, "lidar");
            }
            None => {
                base.height = d.plinth_height;
                b.inferred = true;
                t.got(b, "base_height", "default", "the def (inferred)");
            }
        }
    }
    if b.material == d.unknown {
        if let Some(m) = d.form_material.get(&b.form) {
            b.material = m.clone();
            let src = b.attr_src.get("form").cloned().unwrap_or_default();
            t.got(b, "material", &src, "the form");
        }
    }
    if let Some(s) = seen.as_ref().filter(|s| s.seen >= d.own_lidar.min_seen) {
        b.thickness = Some(s.thickness);
        b.see_through = s.see_through;
        if dr.height.is_none() && s.height >= d.height_valid[0] && s.height <= d.height_valid[1] {
            dr.height = Some(s.height);
            t.got(b, "height", lsrc, "lidar");
        }
    }
    b.height = match dr.height {
        Some(h) => h,
        None => {
            b.inferred = true;
            let how = w.ledger.params.get(&format!("barrier.kind.{}.height", b.kind)).map_or("default", |p| p.how);
            let (src, said) = if how == "measured" { ("place_median", "the place's tagged median (inferred)") } else { ("default", "the def's default (inferred)") };
            t.got(b, "height", src, said);
            d.kind.get(&b.kind).map(|k| k.height).unwrap_or(f64::NAN)
        }
    };
    // a plinth as tall as the barrier is no plinth
    if b.base.as_ref().is_some_and(|x| x.height >= b.height) {
        b.base = None;
        b.attr_src.remove("base");
        b.attr_src.remove("base_height");
    }
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("barrier")?;
    for k in [&d.untyped].into_iter().chain(d.form_kind.values()).chain(d.kind_form.keys()) {
        anyhow::ensure!(d.kind.contains_key(k), "defs/concepts/barrier.toml: kind {k} has no [kind] height");
    }
    let mut out: Vec<Draft> = vec![];
    let lot_of = |w: &World, l: &[P]| -> Option<usize> {
        let m = gx::along(l, gx::length(l) / 2.0).0;
        // a barrier on a lot line belongs to the lot it bounds most: the one on its left at the middle
        let (_, t) = gx::along(l, gx::length(l) / 2.0);
        let probe = gx::add(m, gx::mul(gx::perp(t), d.lot_probe));
        w.lots.iter().position(|lot| lot.poly.contains(&geo::Point(probe))).or_else(|| w.lots.iter().position(|lot| lot.poly.contains(&geo::Point(gx::sub(m, gx::mul(gx::perp(t), d.lot_probe))))))
    };
    let (mut clipped, mut untyped) = (0, 0);
    for c in w.facts.get("barrier") {
        let Some(l) = c.line() else { continue };
        let ty = c.s("type").map(|t| t.to_lowercase());
        if ty.as_ref().is_some_and(|t| !matches(Some(t), &d.types)) || !geo::LineString::new(l.clone()).intersects(&w.bounds) {
            continue;
        }
        untyped += usize::from(ty.is_none());
        let kind = ty.clone().unwrap_or_else(|| d.untyped.clone());
        let height = c.f("height").filter(|h| *h >= d.height_valid[0] && *h <= d.height_valid[1]);
        let form = stated(c, &d.form_attrs, &d.form_words);
        let material = stated(c, &d.material_attrs, &d.material_words);
        // a wall a source also gives an open form: that form on a plinth of the wall's material
        let plinth = ty.is_some() && matches(Some(&kind), &d.wall_kinds) && form.as_ref().is_some_and(|(f, _)| matches(Some(f), &d.open_forms));
        // a mapped barrier never runs in the carriageway (gates across a drive aside): where the two
        // disagree beyond what the walls already narrowed, the road keeps its lanes
        let line = geo::LineString::new(l.clone());
        let pieces: Vec<Vec<P>> = if matches(Some(&kind), &d.on_road) || !w.net.carriage.intersects(&line) {
            vec![l.clone()]
        } else {
            let outside = geo::BooleanOps::clip(&w.net.carriage, &geo::MultiLineString::new(vec![line]), true);
            // the clip returns pieces segment by segment: rejoin those that meet
            let mut joined: Vec<Vec<P>> = vec![];
            for q in outside.0 {
                let q = q.0;
                match joined.last_mut() {
                    Some(last) if gx::dist(*last.last().unwrap(), q[0]) < gx::gd().eps_len => last.extend_from_slice(&q[1..]),
                    _ => joined.push(q),
                }
            }
            if joined.iter().map(|q| gx::length(q)).sum::<f64>() + d.clip_min < gx::length(l) {
                clipped += 1;
                w.ledger.conflicts.push(format!("{} from {} runs into the carriageway near ({:.0}, {:.0}): the part inside left out", kind, c.source, l[0].x, l[0].y));
            }
            joined.into_iter().filter(|q| q.len() >= 2 && gx::length(q) >= d.clip_min).collect()
        };
        for l in &pieces {
            let mut b = draft(&kind, &d.unknown, l, lot_of(w, l), &c.source);
            if ty.is_some() {
                b.attr_src.insert("kind".into(), c.source.clone());
            }
            if height.is_some() {
                b.attr_src.insert("height".into(), c.source.clone());
            }
            if let Some((f, _)) = &form {
                b.form = f.to_string();
                b.attr_src.insert("form".into(), c.source.clone());
            }
            if let Some((m, _)) = &material {
                if plinth {
                    b.base = Some(BarrierBase { height: f64::NAN, material: m.to_string() });
                } else {
                    b.material = m.to_string();
                    b.attr_src.insert("material".into(), c.source.clone());
                }
            }
            if plinth {
                let m = b.base.as_ref().map_or(d.unknown.clone(), |x| x.material.clone());
                b.base = Some(BarrierBase { height: f64::NAN, material: m });
                b.attr_src.insert("base".into(), c.source.clone());
            }
            out.push(Draft { b, height });
        }
    }
    w.ledger.observe("mapped barriers cut where they run into the carriageway", clipped);
    w.ledger.observe("mapped barrier lines whose source states no type", untyped);
    let mapped = out.len();
    let lines_of = |out: &[Draft]| -> Vec<Vec<P>> { out.iter().map(|dr| dr.b.line.iter().map(|q| P { x: q[0], y: q[1] }).collect()).collect() };
    // hedges along lot lines seen in the canopy height
    let mut hedges = 0;
    let canopy = w.raster(&d.hedge.canopy).cloned();
    if let (Some(r), Some(cov)) = (canopy, w.cover.clone()) {
        let band = r.band(&d.hedge.band).unwrap_or(0);
        let mapped_lines = lines_of(&out);
        let near_mapped = |p: P| mapped_lines.iter().any(|l| gx::line_dist(p, l) < d.hedge.reach);
        let hedge_at = |p: P| -> bool {
            let ok = |q: P| r.at(band, q).is_some_and(|h| (h as f64) >= d.hedge.height[0] && (h as f64) < d.hedge.height[1]) && cov.at(q).is_some_and(|c| c == d.hedge.vegetation_class || c == "tree");
            let k = (d.hedge.reach / r.pixel_m()).ceil() as i64;
            let found = (-k..=k).any(|dy| (-k..=k).any(|dx| ok(P { x: p.x + dx as f64 * r.pixel_m(), y: p.y + dy as f64 * r.pixel_m() })));
            // not the tapering edge of a tree crown: nothing of tree height close by
            let c = (d.hedge.clear / r.pixel_m()).ceil() as i64;
            found && !(-c..=c).any(|dy| (-c..=c).any(|dx| (dx * dx + dy * dy) as f64 * r.pixel_m().powi(2) <= d.hedge.clear.powi(2) && r.at(band, P { x: p.x + dx as f64 * r.pixel_m(), y: p.y + dy as f64 * r.pixel_m() }).is_some_and(|h| (h as f64) >= d.hedge.height[1])))
        };
        let mut done: Vec<(P, P)> = vec![];
        for li in 0..w.lots.len() {
            for poly in &w.lots[li].poly.0 {
                let ring = &poly.exterior().0;
                let mut cur: Vec<P> = vec![];
                let mut runs: Vec<Vec<P>> = vec![];
                for s in ring.windows(2) {
                    // each shared lot line once
                    if done.iter().any(|(a, b)| gx::dist(*a, s[1]) < gx::gd().eps_len.sqrt() && gx::dist(*b, s[0]) < gx::gd().eps_len.sqrt()) {
                        if cur.len() >= 2 {
                            runs.push(std::mem::take(&mut cur));
                        }
                        cur.clear();
                        continue;
                    }
                    done.push((s[0], s[1]));
                    let n = (gx::dist(s[0], s[1]) / d.hedge.sample).ceil().max(1.0) as usize;
                    for k in 0..n {
                        let (a, b) = (gx::lerp(s[0], s[1], k as f64 / n as f64), gx::lerp(s[0], s[1], (k + 1) as f64 / n as f64));
                        let m = gx::lerp(a, b, 0.5);
                        // vegetation over the carriageway is a crown over the road, not a hedge
                        if w.in_bounds(m) && hedge_at(m) && !near_mapped(m) && !w.net.carriage.contains(&geo::Point(m)) {
                            if cur.is_empty() {
                                cur.push(a);
                            }
                            cur.push(b);
                        } else if cur.len() >= 2 {
                            runs.push(std::mem::take(&mut cur));
                        } else {
                            cur.clear();
                        }
                    }
                }
                if cur.len() >= 2 {
                    runs.push(cur);
                }
                for run in runs.into_iter().filter(|r| gx::length(r) >= d.hedge.min_len) {
                    let h = run.iter().filter_map(|p| r.at(band, *p)).map(|x| x as f64).filter(|x| *x >= d.hedge.height[0]).fold(0.0, f64::max);
                    let mut b = draft("hedge", &d.unknown, &run, Some(li), &d.hedge.canopy);
                    b.attr_src.insert("kind".into(), d.hedge.canopy.clone());
                    if h > 0.0 {
                        b.attr_src.insert("height".into(), d.hedge.canopy.clone());
                    }
                    out.push(Draft { b, height: (h > 0.0).then_some(h) });
                    hedges += 1;
                }
            }
        }
    } else {
        w.ledger.gap("hedges from canopy height", "no canopy raster or aerial cover here");
    }
    // barriers seen in the lidar, where nothing mapped stands: along lot lines, then anywhere. What
    // they are (hedge, open or solid fence, railings on a plinth) is read from their own lidar below
    let blds = gx::union_all(&w.bld.iter().map(|b| b.poly.clone()).collect::<Vec<_>>());
    let taken = lines_of(&out);
    match lot_line_fences(w, &d.lot_lidar, &blds, &taken) {
        Some((lines, rate, samples)) => {
            let n = lines.len();
            for (line, h) in lines {
                let mid = gx::along(&line, gx::length(&line) / 2.0).0;
                let lot = w.lots.iter().position(|l| l.poly.contains(&geo::Point(mid)));
                let mut b = draft(&d.untyped, &d.unknown, &line, lot, &d.lot_lidar.raster);
                if h > 0.0 {
                    b.attr_src.insert("height".into(), d.lot_lidar.raster.clone());
                }
                out.push(Draft { b, height: (h > 0.0).then_some(h) });
            }
            w.ledger.observe("fences along lot lines seen in the lidar", n);
            w.ledger.param("barrier.lot_lidar.yard_rate", serde_json::json!(rate), true, samples);
        }
        None => w.ledger.gap("fences along lot lines from lidar", format!("no {} raster with bands {}, {}, {} here", d.lot_lidar.raster, d.lot_lidar.mid_band, d.lot_lidar.veg_band, d.lot_lidar.height_band)),
    }
    match lidar_lines(w, &d.lidar, &blds) {
        Some(lines) => {
            let before = lines_of(&out);
            let mut n = 0;
            for (line, h) in lines {
                let mid = gx::along(&line, gx::length(&line) / 2.0).0;
                if before.iter().any(|l| gx::line_dist(mid, l) < d.lidar.mapped_gap) {
                    continue;
                }
                let lot = w.lots.iter().position(|l| l.poly.contains(&geo::Point(mid)));
                let mut b = draft(&d.untyped, &d.unknown, &line, lot, &d.lidar.raster);
                b.attr_src.insert("height".into(), d.lidar.raster.clone());
                out.push(Draft { b, height: Some(h) });
                n += 1;
            }
            w.ledger.observe("fences seen in the lidar (thin standing lines)", n);
        }
        None => w.ledger.gap("fences from lidar", format!("no {} raster with band {} here", d.lidar.raster, d.lidar.band)),
    }
    w.ledger.observe("barriers from a mapped line", mapped);
    w.ledger.observe("hedges along lot lines seen in the canopy height", hedges);
    // every barrier's attributes, fused
    if w.raster(&d.own_lidar.raster).is_none_or(|r| r.band(&d.own_lidar.ground_band).is_none() || d.own_lidar.profile.iter().any(|b| r.band(b).is_none())) {
        w.ledger.gap("barrier form and height from each barrier's own lidar", format!("no {} raster with bands {}, {}, {} here", d.own_lidar.raster, d.own_lidar.ground_band, d.own_lidar.veg_band, d.own_lidar.profile.join(", ")));
    }
    if w.cover.is_none() {
        w.ledger.gap("hedges from imagery along barriers", "no aerial cover here");
    }
    let mut t = Tally::default();
    for dr in out.iter_mut() {
        fuse(w, &d, dr, &mut t);
    }
    let out: Vec<Barrier> = out.into_iter().map(|dr| dr.b).collect();
    for (k, n) in t.from {
        w.ledger.observe(&k, n);
    }
    w.ledger.infer("barrier heights from the place's median or the def (no source, not seen in the lidar)", out.iter().filter(|b| b.attr_src.get("height").is_some_and(|s| s == "place_median" || s == "default")).count());
    w.ledger.infer("plinth heights from the def (a source states the plinth, the lidar did not measure it)", out.iter().filter(|b| b.attr_src.get("base_height").is_some_and(|s| s == "default")).count());
    w.ledger.conflicts.extend(t.conflicts);
    let mut forms: BTreeMap<String, usize> = BTreeMap::new();
    for b in &out {
        *forms.entry(format!("barriers by form: {}{}", b.form, if b.base.is_some() { " on a plinth" } else { "" })).or_default() += 1;
    }
    for (k, n) in forms {
        w.ledger.observe(&k, n);
    }
    for (what, n) in [("kind", out.iter().filter(|b| b.kind == d.untyped).count()), ("form", out.iter().filter(|b| b.form == d.unknown).count()), ("material", out.iter().filter(|b| b.material == d.unknown).count())] {
        if n > 0 {
            w.ledger.gap(&format!("barrier {what}"), format!("{n} of {} barriers: no source states it and nothing measured tells it (left unknown)", out.len()));
        }
    }
    for (i, b) in out.iter().enumerate() {
        if let Some(l) = b.lot {
            w.lots[l].rec.barriers.push(i);
        }
    }
    w.map.barriers = out;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(v: &[(&str, &[&str])]) -> Vec<(String, Vec<String>)> {
        v.iter().map(|(k, ws)| (k.to_string(), ws.iter().map(|w| w.to_string()).collect())).collect()
    }

    #[test]
    fn words_in_free_text() {
        let t = table(&[("chain_link", &["chain_link", "mesh"]), ("railing", &["railing", "bars"]), ("rail", &["rail"]), ("wall", &["wall"])]);
        assert_eq!(word_match("CHAIN LINK FENCE", &t), Some("chain_link"));
        assert_eq!(word_match("metal_bars", &t), Some("railing"));
        assert_eq!(word_match("Split-Rail", &t), Some("rail"));
        assert_eq!(word_match("Retaining Wall", &t), Some("wall"));
        assert_eq!(word_match("wood", &t), None);
    }

    fn mdef() -> Measure {
        Measure {
            raster: "lidar".into(),
            height_band: "height".into(),
            ground_band: "ground".into(),
            mid_band: "mid".into(),
            veg_band: "mid_multi".into(),
            profile: (0..7).map(|i| format!("prof{i}")).collect(),
            profile_edges: vec![0.25, 0.55, 0.85, 1.15, 1.45, 1.75, 2.05, 2.5],
            sample: 0.5,
            reach: 1.0,
            stand: 0.5,
            top: 3.0,
            min_seen: 0.5,
            side: 1.5,
            veg_min: 0.3,
            open_min: 0.8,
            solid_max: 0.35,
            plinth_gap: 0.5,
            plinth_max: 1.15,
            upper: [0.1, 0.5],
            max_thickness: 3.0,
        }
    }

    #[test]
    fn forms_from_lidar() {
        let d = mdef();
        let s = |veg: f64, st: f64, height: f64, profile: Vec<f64>| Seen { seen: 0.9, height, thickness: 0.5, see_through: Some(st), veg: Some(veg), profile };
        assert_eq!(s(0.6, 0.2, 1.5, vec![0.0; 7]).form(&d), Some("hedge"));
        assert_eq!(s(0.05, 0.9, 1.5, vec![0.0; 7]).form(&d), Some("open"));
        assert_eq!(s(0.05, 0.3, 1.8, vec![0.0; 7]).form(&d), Some("solid"));
        assert_eq!(s(0.05, 0.5, 1.8, vec![0.0; 7]).form(&d), None);
        // a plinth to 0.85 m under sparse bars to 1.6 m
        let p = s(0.05, 0.4, 1.6, vec![5.0, 60.0, 4.0, 4.0, 6.0, 1.0, 0.0]);
        assert_eq!(p.plinth(&d), Some(0.85));
        // a dense band high up is a fence's top under something, not a plinth
        assert_eq!(s(0.05, 0.4, 2.8, vec![2.0, 2.0, 3.0, 3.0, 5.0, 6.0, 40.0]).plinth(&d), None);
        // a solid fence: densest at its top, no plinth
        assert_eq!(s(0.05, 0.3, 1.8, vec![4.0, 4.0, 5.0, 5.0, 6.0, 40.0, 1.0]).plinth(&d), None);
        // a low wall alone: nothing stands on it
        assert_eq!(s(0.05, 0.3, 0.8, vec![5.0, 60.0, 0.0, 0.0, 0.0, 0.0, 0.0]).plinth(&d), None);
        // unseen
        assert_eq!(Seen { seen: 0.2, ..s(0.0, 1.0, 1.0, vec![0.0; 7]) }.form(&d), None);
    }
}
