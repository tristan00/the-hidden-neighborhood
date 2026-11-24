//! Streets as the photo shows them: the carriageway's real width (kerb to kerb), the grass verge between kerb and
//! sidewalk, the sidewalk's width (or that there is none), and where cars park.
//!
//! Every road is crossed by profiles every [`STEP_M`]: from the centreline outward on each side the photo is read
//! (registered like the yard detection) and each sample is asphalt (as grey as the road's own middle), concrete
//! (clearly lighter and as grey), vegetation (near-infrared, or green) or other (a car, a shadow, a driveway's
//! paving). The carriageway ends where asphalt stops for good (a parked car is stepped over); the verge is the
//! vegetation after it; the sidewalk the concrete after that. Profiles hidden under trees or crossing a junction or
//! a driveway are dropped; a road needs [`MIN_PROFILES`] good ones to be measured, and then takes their medians.
//! Where nothing could be measured, the road keeps its OSM or default width and the default sidewalk.
//!
//! Parking: a carriageway at least [`PARK_BOTH_M`] wide has a parking lane each side, at least [`PARK_ONE_M`] one;
//! parked cars are put in those lanes (generated: about one slot in three, never across a driveway or within
//! [`JUNCTION_M`] of a junction). The 15 cm photos (Massachusetts) find the real parked cars where they are.

use crate::aerial::Aerial;
use sim::map::{dist_seg, dist_to_way, point_in_polygon, MapData, Source, Vec2, YardKind, YardObject};
use sim::core::rng::Rng;

/// Profile spacing along a road, metres.
pub const STEP_M: f32 = 4.0;
/// How far out a profile reads, metres from the centreline.
const REACH_M: f32 = 14.0;
pub const MIN_PROFILES: usize = 6;
/// Carriageways this wide park cars both sides, one side, metres.
pub const PARK_BOTH_M: f32 = 9.5;
pub const PARK_ONE_M: f32 = 7.2;
/// No parking this close to another road's centreline.
pub const JUNCTION_M: f32 = 9.0;
const CAR_LEN_M: f32 = 4.6;
const CAR_W_M: f32 = 1.85;
const SALT: u64 = 0x57EE_7000_0000_0005;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct StreetReport {
    pub roads: usize,
    /// Roads whose width the photo measured.
    pub measured: usize,
    /// Of those, with a sidewalk and with a grass verge.
    pub with_walk: usize,
    pub with_verge: usize,
    /// Of those with a sidewalk, the ones with it on one side only.
    pub one_sided_walk: usize,
    /// Mean carriageway width before (OSM or default) and after, of the measured roads.
    pub width_before: f32,
    pub width_after: f32,
    /// Parking lanes (one per side) and the cars parked in them.
    pub parking_lanes: usize,
    pub cars: usize,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum S {
    Asphalt,
    Concrete,
    Veg,
    Other,
}

struct Photo<'a> {
    a: &'a Aerial,
    shift: (f64, f64),
    nir: bool,
}

impl Photo<'_> {
    /// Luma, saturation and vegetation flag at a map point (in the registered frame).
    fn sample(&self, p: Vec2) -> Option<(f32, f32, bool)> {
        let (c, r) = self.a.px(p.x as f64 - self.shift.0, p.y as f64 - self.shift.1)?;
        let [rr, gg, bb] = self.a.rgb_at(c, r);
        let (rf, gf, bf) = (rr as f32, gg as f32, bb as f32);
        let l = 0.299 * rf + 0.587 * gf + 0.114 * bf;
        let mx = rf.max(gf).max(bf);
        let mn = rf.min(gf).min(bf);
        let sat = if mx < 1.0 { 0.0 } else { (mx - mn) / mx };
        let veg = if self.nir {
            let n = self.a.nir[r * self.a.w + c] as f32;
            (n - rf) / (n + rf).max(1.0) > 0.15
        } else {
            gf > rf + 8.0 && gf > bf + 4.0
        };
        if mx < 4.0 {
            return None; // no data
        }
        Some((l, sat, veg))
    }
}

/// One side of one profile: (carriageway edge, verge width, sidewalk width) from the centreline, if readable.
fn profile(ph: &Photo, c: Vec2, n: Vec2, step: f32, asphalt: f32) -> Option<(f32, f32, f32)> {
    let mut v = Vec::new();
    let mut d = 0.0;
    while d <= REACH_M {
        let q = Vec2::new(c.x + n.x * d, c.y + n.y * d);
        let s = match ph.sample(q) {
            None => return None,
            Some((_, _, true)) => S::Veg,
            Some((l, sat, false)) if (l - asphalt).abs() <= 22.0 && sat < 0.25 => S::Asphalt,
            Some((l, sat, false)) if l >= asphalt + 26.0 && sat < 0.2 => S::Concrete,
            _ => S::Other,
        };
        v.push((d, s));
        d += step;
    }
    // A divided road mapped as one centreline starts on its median: skip up to 6 m of planting or kerb to the first
    // 1.5 m of road. Otherwise the first 1.5 m must be road: else a tree or a car hides the middle.
    let lead = v.iter().position(|(_, s)| *s == S::Asphalt).filter(|&k| v[k].0 <= 6.0).unwrap_or(0);
    let v: Vec<(f32, S)> = if lead > 0 && v[..lead].iter().any(|(_, s)| *s == S::Veg) { v[lead..].to_vec() } else { v };
    let first: Vec<&(f32, S)> = v.iter().take_while(|(d, _)| *d <= v[0].0 + 1.5).collect();
    if first.iter().filter(|(_, s)| *s == S::Asphalt).count() * 3 < first.len() * 2 {
        return None;
    }
    // Carriageway edge: the last asphalt sample before a run of 0.6 m with none; a run of "other" up to 3 m long with
    // asphalt after it (a parked car) does not end it.
    let run_n = (0.6 / step).ceil() as usize;
    let mut edge = None;
    let mut i = 0;
    while i < v.len() {
        if v[i].1 == S::Asphalt {
            i += 1;
            continue;
        }
        let j = (i..v.len()).find(|&k| v[k].1 == S::Asphalt).unwrap_or(v.len());
        let gap_m = (j - i) as f32 * step;
        let car = v[i..j].iter().all(|(_, s)| *s == S::Other) && gap_m <= 3.0 && j < v.len();
        if j - i >= run_n && !car {
            edge = Some(v[i].0);
            break;
        }
        i = j;
    }
    let edge = edge?;
    if !(1.8..=12.0).contains(&edge) {
        return None;
    }
    let k0 = v.iter().position(|(d, _)| *d >= edge)?;
    // Verge: vegetation right after the edge (a sample or two of kerb in between is allowed).
    let mut k = k0;
    while k < v.len() && v[k].1 != S::Veg && v[k].0 - edge < 0.4 {
        k += 1;
    }
    let vs = k;
    while k < v.len() && v[k].1 == S::Veg {
        k += 1;
    }
    let verge = if k > vs { v[k - 1].0 - v[vs].0 + step } else { 0.0 };
    let k1 = if k > vs { k } else { k0 };
    // Sidewalk: concrete starting within 0.4 m.
    let mut k = k1;
    while k < v.len() && v[k].1 != S::Concrete && v[k].0 - v[k1.min(v.len() - 1)].0 < 0.4 {
        k += 1;
    }
    let ws = k;
    while k < v.len() && v[k].1 == S::Concrete {
        k += 1;
    }
    let walk = if k > ws { v[k - 1].0 - v[ws].0 + step } else { 0.0 };
    let walk = if (0.8..=3.5).contains(&walk) { walk } else { 0.0 };
    Some((edge, if verge <= 6.0 { verge } else { 0.0 }, walk))
}

fn median(v: &mut [f32]) -> f32 {
    v.sort_by(|a, b| a.total_cmp(b));
    if v.is_empty() {
        0.0
    } else {
        v[v.len() / 2]
    }
}

/// Sidewalks mapped in OSM as their own footways (`footway=sidewalk`, imported as paths): a path running parallel
/// to a road, 1-9 m beyond its kerb, along most of its length on both sides, is that road's sidewalk. The road then
/// draws none of its own (`walk_m` 0) and the strip between its kerb and the footway is its grass verge. Returns
/// which roads were set (the photo does not measure those again).
pub fn from_osm_sidewalks(m: &mut MapData, rep: &mut StreetReport) -> Vec<bool> {
    let mut done = vec![false; m.roads.len()];
    let paths = m.paths.clone();
    for (wi, w) in m.roads.clone().iter().enumerate() {
        let (mut offs, mut hits, mut n) = (Vec::new(), [0usize; 2], 0usize);
        for seg in w.points.windows(2) {
            let len = (seg[1].x - seg[0].x).hypot(seg[1].y - seg[0].y);
            if len < 2.0 {
                continue;
            }
            let u = Vec2::new((seg[1].x - seg[0].x) / len, (seg[1].y - seg[0].y) / len);
            let nrm = Vec2::new(-u.y, u.x);
            let mut s = 1.0;
            while s < len - 1.0 {
                let c = Vec2::new(seg[0].x + u.x * s, seg[0].y + u.y * s);
                s += STEP_M;
                n += 1;
                for (k, side) in [1.0f32, -1.0].iter().enumerate() {
                    // The nearest parallel footway on this side, 1-9 m beyond the kerb.
                    let mut best: Option<f32> = None;
                    for p in &paths {
                        for ps in p.points.windows(2) {
                            let pl = (ps[1].x - ps[0].x).hypot(ps[1].y - ps[0].y);
                            if pl < 1.0 {
                                continue;
                            }
                            let cos = ((ps[1].x - ps[0].x) * u.x + (ps[1].y - ps[0].y) * u.y).abs() / pl;
                            if cos < 0.95 {
                                continue;
                            }
                            // Where the line through c along the normal meets the footway segment.
                            let d = dist_seg(c, ps[0], ps[1]);
                            let mid = Vec2::new((ps[0].x + ps[1].x) * 0.5, (ps[0].y + ps[1].y) * 0.5);
                            let on_side = ((mid.x - c.x) * nrm.x + (mid.y - c.y) * nrm.y) * side > 0.0;
                            let beyond = d - w.width * 0.5;
                            if on_side && (1.0..=9.0).contains(&beyond) && best.is_none_or(|b| d < b) {
                                best = Some(d);
                            }
                        }
                    }
                    if let Some(d) = best {
                        hits[k] += 1;
                        offs.push(d);
                    }
                }
            }
        }
        if n < 3 || hits[0] * 2 < n || hits[1] * 2 < n {
            continue;
        }
        let d = median(&mut offs);
        let path_w = paths.iter().map(|p| p.width).fold(1.5f32, f32::min).max(1.2);
        let r = &mut m.roads[wi];
        r.verge_m = ((d - r.width * 0.5 - path_w * 0.5).max(0.0) * 10.0).round() / 10.0;
        r.walk_m = 0.0;
        done[wi] = true;
        rep.with_verge += (r.verge_m > 0.3) as usize;
        rep.with_walk += 1;
    }
    done
}

/// Measure every road on the photo (registered by `shift`, as `detect::ClassMap::shift_m`) and set its width,
/// verge and sidewalk. Roads flagged in `skip` (their sidewalks are mapped) keep them, but their width is measured.
pub fn measure(m: &mut MapData, a: &Aerial, shift: (f64, f64), skip: &[bool], rep: &mut StreetReport) {
    let ph = Photo { a, shift, nir: a.has_nir() };
    let step = (a.m_per_px() as f32 * 0.6).clamp(0.08, 0.3);
    let drives: Vec<Vec<Vec2>> = m.yard_objects.iter().filter(|y| y.kind == YardKind::Driveway).map(|y| y.outline.clone()).collect();
    let roads = m.roads.clone();
    rep.roads += roads.len();
    let (mut before, mut after) = (0.0, 0.0);
    for (wi, w) in roads.iter().enumerate() {
        // The road's own asphalt: median luma along the centreline (non-vegetation samples).
        let mut centre = Vec::new();
        for seg in w.points.windows(2) {
            let len = (seg[1].x - seg[0].x).hypot(seg[1].y - seg[0].y);
            let mut s = 1.0;
            while s < len - 1.0 {
                let t = s / len;
                let p = Vec2::new(seg[0].x + (seg[1].x - seg[0].x) * t, seg[0].y + (seg[1].y - seg[0].y) * t);
                if let Some((l, sat, false)) = ph.sample(p) {
                    if sat < 0.25 {
                        centre.push(l);
                    }
                }
                s += 1.0;
            }
        }
        if centre.len() < 10 {
            continue;
        }
        let asphalt = median(&mut centre);
        let (mut edges, mut verges, mut walks) = (Vec::new(), Vec::new(), Vec::new());
        // Sidewalks per side (+n and -n of the way's direction): a street can have one on one side only.
        let mut side_walks: [Vec<f32>; 2] = [Vec::new(), Vec::new()];
        let mut sides = 0usize;
        for seg in w.points.windows(2) {
            let len = (seg[1].x - seg[0].x).hypot(seg[1].y - seg[0].y);
            if len < 3.0 {
                continue;
            }
            let u = Vec2::new((seg[1].x - seg[0].x) / len, (seg[1].y - seg[0].y) / len);
            let n = Vec2::new(-u.y, u.x);
            let mut s = STEP_M * 0.5;
            while s < len {
                let c = Vec2::new(seg[0].x + u.x * s, seg[0].y + u.y * s);
                s += STEP_M;
                let junction = roads.iter().enumerate().any(|(k, o)| k != wi && dist_to_way(c, o) < JUNCTION_M);
                if junction {
                    continue;
                }
                for side in [1.0f32, -1.0] {
                    let nn = Vec2::new(n.x * side, n.y * side);
                    // A driveway crossing the verge and sidewalk here makes it all paving: skip.
                    let probe = Vec2::new(c.x + nn.x * (w.width * 0.5 + 2.0), c.y + nn.y * (w.width * 0.5 + 2.0));
                    if drives.iter().any(|d| point_in_polygon(probe, d)) {
                        continue;
                    }
                    if let Some((e, v, k)) = profile(&ph, c, nn, step, asphalt) {
                        edges.push(e);
                        verges.push(v);
                        walks.push(k);
                        side_walks[(side < 0.0) as usize].push(k);
                        sides += 1;
                    }
                }
            }
        }
        if sides < MIN_PROFILES {
            continue;
        }
        let half = median(&mut edges);
        let osm = w.width;
        // Up to twice the OSM width for an arterial (8 m or wider in OSM: mapped by its lanes alone, it misses its median
        // and bike lanes), 30 m at most; a residential street, lane or service road by 30 % at most (Duesseldorf: a 4.5 m
        // service track beside a gravel brownfield read 9 m, a 6.5 m forest lane 9.9 m: bare ground and gravel look
        // like the road); a service road (an access road or track) not at all.
        let hi = if osm >= 8.0 {
            (osm * 2.2).min(30.0)
        } else if w.service {
            osm
        } else {
            osm * 1.3
        }
        .max(osm);
        let width = (half * 2.0).clamp((osm * 0.6).max(4.0).min(hi), hi);
        // Each side is decided on its own: a street with a sidewalk on one side only gets it on that side
        // (Livermore's north street). Index 0 is the left of the way's direction.
        // A side is drawn without one only when its profiles clearly show none (6 or more, under 15 % with paving),
        // not when they failed (parked cars, shade, drive aprons: Fresno's Blosser east side).
        let side_has = |v: &Vec<f32>| v.len() >= 3 && v.iter().filter(|k| **k > 0.0).count() * 5 >= v.len() * 2;
        let side_lacks = |v: &Vec<f32>| v.len() >= 6 && v.iter().filter(|k| **k > 0.0).count() * 100 < v.len() * 15;
        let (left_walk, right_walk) = (side_has(&side_walks[0]), side_has(&side_walks[1]));
        let with_walk = left_walk || right_walk;
        let walk_sides = match (left_walk, right_walk) {
            (true, false) if side_lacks(&side_walks[1]) => sim::map::WalkSides::Left,
            (false, true) if side_lacks(&side_walks[0]) => sim::map::WalkSides::Right,
            _ => sim::map::WalkSides::Both,
        };
        let walk = if with_walk { median(&mut walks.iter().copied().filter(|k| *k > 0.0).collect::<Vec<_>>()).clamp(0.9, 3.0) } else { 0.0 };
        let verge = if with_walk {
            median(&mut verges).clamp(0.0, 4.0)
        } else {
            0.0
        };
        let r = &mut m.roads[wi];
        r.width = (width * 10.0).round() / 10.0;
        if !skip.get(wi).copied().unwrap_or(false) {
            r.verge_m = (verge * 10.0).round() / 10.0;
            r.walk_m = (walk * 10.0).round() / 10.0;
            r.walk_sides = walk_sides;
            rep.with_walk += (walk > 0.0) as usize;
            rep.one_sided_walk += (walk > 0.0 && walk_sides != sim::map::WalkSides::Both) as usize;
            rep.with_verge += (verge > 0.3) as usize;
        }
        rep.measured += 1;
        before += osm;
        after += r.width;
    }
    if rep.measured > 0 {
        rep.width_before = before / rep.measured as f32;
        rep.width_after = after / rep.measured as f32;
    }
}

/// Parking lanes and generated parked cars along every road wide enough (see the module doc). Cars already on the
/// road (from a photo) are kept and their slots are not filled again.
pub fn park(m: &mut MapData, seed: u64, rep: &mut StreetReport) {
    let mut rng = Rng::new(seed ^ SALT);
    let roads = m.roads.clone();
    let drives: Vec<Vec<Vec2>> = m.yard_objects.iter().filter(|y| y.kind == YardKind::Driveway).map(|y| y.outline.clone()).collect();
    let mut cars: Vec<Vec<Vec2>> = m.yard_objects.iter().filter(|y| y.kind == YardKind::Car).map(|y| y.outline.clone()).collect();
    for (wi, w) in roads.iter().enumerate() {
        let sides: &[f32] = if w.width >= PARK_BOTH_M {
            &[1.0, -1.0]
        } else if w.width >= PARK_ONE_M {
            &[1.0]
        } else {
            &[]
        };
        rep.parking_lanes += sides.len();
        for seg in w.points.windows(2) {
            let len = (seg[1].x - seg[0].x).hypot(seg[1].y - seg[0].y);
            if len < CAR_LEN_M + 2.0 {
                continue;
            }
            let u = Vec2::new((seg[1].x - seg[0].x) / len, (seg[1].y - seg[0].y) / len);
            let n = Vec2::new(-u.y, u.x);
            for &side in sides {
                let off = w.width * 0.5 - CAR_W_M * 0.5 - 0.25;
                let mut s = 1.0 + CAR_LEN_M * 0.5;
                while s + CAR_LEN_M * 0.5 < len - 1.0 {
                    let c = Vec2::new(seg[0].x + u.x * s + n.x * side * off, seg[0].y + u.y * s + n.y * side * off);
                    s += CAR_LEN_M + 1.4;
                    let take = rng.unit_f32() < 0.35;
                    if !take {
                        continue;
                    }
                    let junction = roads.iter().enumerate().any(|(k, o)| k != wi && dist_to_way(c, o) < JUNCTION_M);
                    let kerb = Vec2::new(c.x + n.x * side * (CAR_W_M * 0.5 + 1.0), c.y + n.y * side * (CAR_W_M * 0.5 + 1.0));
                    let across_drive = drives.iter().any(|d| point_in_polygon(kerb, d) || point_in_polygon(c, d));
                    let taken = cars.iter().any(|o| {
                        let oc = Vec2::new(o.iter().map(|p| p.x).sum::<f32>() / o.len() as f32, o.iter().map(|p| p.y).sum::<f32>() / o.len() as f32);
                        (oc.x - c.x).hypot(oc.y - c.y) < CAR_LEN_M
                    });
                    let inb = |p: Vec2| p.x > 1.0 && p.y > 1.0 && p.x < m.width - 1.0 && p.y < m.height - 1.0;
                    if junction || across_drive || taken || !inb(c) || dist_seg(m.spawn, c, c) < 4.0 {
                        continue;
                    }
                    let hl = CAR_LEN_M * 0.5;
                    let hw = CAR_W_M * 0.5;
                    let at = |a: f32, b: f32| Vec2::new(c.x + u.x * a + n.x * b, c.y + u.y * a + n.y * b);
                    let outline = vec![at(-hl, -hw), at(hl, -hw), at(hl, hw), at(-hl, hw)];
                    if !outline.iter().all(|p| inb(*p)) {
                        continue;
                    }
                    cars.push(outline.clone());
                    m.yard_objects.push(YardObject { kind: YardKind::Car, outline, height_m: YardKind::Car.default_height_m(), source: Source::Generated });
                    rep.cars += 1;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Print profiles across Arlington's roads as letters (A asphalt, C concrete, v vegetation, . other), with
    /// the luma: `cargo test -p mapgen --release dump_profiles -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn dump_profiles() {
        let f = crate::usfixtures::find("us-arlington-ma").unwrap();
        let l = crate::usfixtures::sources(f, &f.dir()).unwrap();
        let (m, r) = crate::build_from_sources(f.name, f.lat, f.lon, f.size, 1, &crate::Sources { overpass: &l.osm, parcels: l.parcels.as_deref(), aerial: l.aerial.as_ref(), lidar: None, fine: None, places: None, buildings: None, street_points: None, fr_buildings: None, ch: None, de: None }).unwrap();
        let fine = std::env::var("FINE").is_ok();
        let a = if fine { l.fine.as_ref().unwrap() } else { l.aerial.as_ref().unwrap() };
        let shift = if fine { crate::detect_fine::detect(a, &m).shift_m } else { r.real.aerial_shift_m };
        let ph = Photo { a, shift, nir: a.has_nir() };
        for w in m.roads.iter().take(6) {
            let seg = &w.points[..2];
            let len = (seg[1].x - seg[0].x).hypot(seg[1].y - seg[0].y);
            let u = Vec2::new((seg[1].x - seg[0].x) / len, (seg[1].y - seg[0].y) / len);
            let n = Vec2::new(-u.y, u.x);
            let c = Vec2::new(seg[0].x + u.x * len * 0.5, seg[0].y + u.y * len * 0.5);
            let mut line = String::new();
            let mut lum = String::new();
            let mut d = 0.0;
            while d < 12.0 {
                let q = Vec2::new(c.x + n.x * d, c.y + n.y * d);
                let (ch, l) = match ph.sample(q) {
                    None => ('?', 0.0),
                    Some((l, _, true)) => ('v', l),
                    Some((l, s, _)) => (if s < 0.2 { 'g' } else { '.' }, l),
                };
                line.push(ch);
                lum.push_str(&format!("{:>4}", l as i32));
                d += 0.25;
            }
            println!("road width {:.1}: {line}\n  {lum}", w.width);
        }
    }

    #[test]
    fn the_us_suburbs_streets_are_measured_from_the_photo() {
        for f in crate::usfixtures::US_FIXTURES.iter().filter(|f| f.residential) {
            let (m, r, _) = crate::usfixtures::build(f, crate::fill::DEFAULT_SEED).unwrap();
            let s = &r.streets;
            println!("{}: {:?}", f.name, s);
            assert!(s.measured > 0, "{}: measured {} of {} roads", f.name, s.measured, s.roads);
            for w in &m.roads {
                assert!(w.width > 0.0 && w.width <= 40.0, "{}: road width {}", f.name, w.width);
            }
            assert!(s.cars > 0, "{}: some cars parked on the street", f.name);
            m.validate().unwrap();
        }
    }
}
