//! What a home's lot has at its front and on its drive.
//!
//! * [`front_boundaries_with`]: what stands between a front garden and the pavement, by region: a low brick wall with a
//!   gate gap at the path in Britain, a low wall or railings on the Continent (a rendered wall where lots are walled),
//!   the odd picket fence or low wall in North America and Australia (fronts there are mostly open lawn). Where a dense
//!   point cloud measured the front, what it shows decides.
//! * [`street_drives`], [`alley_aprons`]: the drives from garages to the street or the alley behind.
//! * [`make_palms`]: palms where they grow.

use sim::core::rng::Rng;
use sim::map::{door_of, point_in_polygon, BuildingKind, Fence, FenceMaterial, MapData, Vec2};

const SALT: u64 = 0x1075_0000_0000_0017;
/// The gap under a shut garden gate, cm.
pub const GATE_GAP_CM: f32 = 9.0;

fn homes(m: &MapData) -> Vec<usize> {
    (0..m.buildings.len()).filter(|&i| matches!(m.buildings[i].kind, BuildingKind::House | BuildingKind::Terrace)).collect()
}

/// Front boundary walls and fences along each residential lot's front line, by region, with a gate gap where the
/// front path runs. Where a dense cloud measured the lot's sides (`evidence`), a front is bounded only where the cloud
/// shows something on it, as a hedge where it is vegetation, at its measured height (Bern: generated front walls on
/// open fronts, hedged fronts drawn as walls). No front is built in the street (a parcel drawn to the road's middle).
/// Returns how many runs were added.
pub fn front_boundaries_with(m: &mut MapData, seed: u64, evidence: Option<&crate::import::Evidence>) -> usize {
    let lidar = evidence.filter(|e| e.dense);
    let mut rng = Rng::new(seed ^ SALT);
    let region = m.region.clone();
    let mut added = Vec::new();
    for &i in &homes(m) {
        let b = &m.buildings[i];
        let Some(d) = door_of(b, &m.roads) else { continue };
        let Some(li) = m.lots.iter().position(|l| l.residential && point_in_polygon(d.step_centre(), &l.outline)) else { continue };
        let lot = &m.lots[li];
        let roll = rng.unit_f32();
        let pick = rng.unit_f32();
        let regional = match region.as_str() {
            "uk_ireland" if roll < 0.75 => Some(if pick < 0.8 { (FenceMaterial::Brick, 0.8) } else { (FenceMaterial::Hedge, 1.0) }),
            "europe_central" if roll < 0.55 => Some(if pick < 0.5 { (FenceMaterial::Metal, 1.2) } else { (FenceMaterial::Stone, 1.0) }),
            "au_east" | "au_south" | "nz" if roll < 0.4 => Some((FenceMaterial::Brick, 0.9)),
            "na_east" | "na_west" if roll < 0.08 => Some((FenceMaterial::Wood, 1.0)),
            _ => None,
        };
        // With a survey that sees every front, what it shows decides (below); else the regional habit.
        let Some((mat, h)) = regional.or(lidar.map(|_| (FenceMaterial::Metal, 1.2))) else { continue };
        // The front line: the lot edge the door's way out crosses.
        let o = &lot.outline;
        let ray = |t: f32| Vec2::new(d.at.x + d.out.x * t, d.at.y + d.out.y * t);
        let mut best: Option<(usize, f32)> = None;
        for k in 0..o.len() {
            let (a, c) = (o[k], o[(k + 1) % o.len()]);
            let mut t = 0.2;
            while t < 15.0 {
                if sim::map::dist_seg(ray(t), a, c) < 0.25 {
                    if best.is_none_or(|(_, bt)| t < bt) {
                        best = Some((k, t));
                    }
                    break;
                }
                t += 0.2;
            }
        }
        let Some((k, t)) = best else { continue };
        let (a, c) = (o[k], o[(k + 1) % o.len()]);
        let len = (c.x - a.x).hypot(c.y - a.y);
        if len < 2.5 {
            continue;
        }
        let gate = ray(t);
        let sg = ((gate.x - a.x) * (c.x - a.x) + (gate.y - a.y) * (c.y - a.y)) / len;
        // A front a driveway crosses is open (a drive, not a garden wall).
        let lerp = |s: f32| Vec2::new(a.x + (c.x - a.x) * s / len, a.y + (c.y - a.y) * s / len);
        let over_drive = (0..=(len / 0.5) as usize).any(|k| {
            let p = lerp(k as f32 * 0.5);
            m.yard_objects.iter().any(|y| y.kind == sim::map::YardKind::Driveway && point_in_polygon(p, &y.outline))
        });
        // A front line through a building (a garage on the lot line, a neighbour's wing) is no place for a wall.
        let through = (0..=(len / 0.25) as usize).any(|k| {
            let p = lerp(k as f32 * 0.25);
            m.buildings.iter().any(|b| point_in_polygon(p, &b.footprint) || sim::map::dist_to_boundary(&b.footprint, p) < 0.1)
        });
        // Nor a front line that lies in the street (a parcel drawn to the road's middle).
        let in_street = (0..=(len / 0.5) as usize).any(|k| {
            let p = lerp(k as f32 * 0.5);
            m.roads.iter().chain(m.alleys.iter()).any(|w| sim::map::dist_to_way(p, w) <= w.width * 0.5 + 0.3)
        });
        if through || in_street {
            continue;
        }
        let already = m.fences.iter().chain(added.iter().map(|(f, _)| f)).any(|f: &Fence| f.points.windows(2).any(|w| sim::map::dist_seg(lerp(len * 0.5), w[0], w[1]) < 0.3));
        if over_drive || already || sg < 0.7 || sg > len - 0.7 {
            continue;
        }
        let (mat, h) = match lidar {
            Some(e) => match e.seen(li, a, c) {
                None => continue,
                Some((h, true)) => (FenceMaterial::Hedge, h.clamp(0.8, 2.4)),
                Some((h, false)) => (mat, h.clamp(0.8, 2.4)),
            },
            None => (mat, h),
        };
        // One wall the front's length, with a 1.1 m gate where the path runs (`OpeningKind::Gate`: a leaf on hinges).
        // Most gates are shut, with a gap under them; some stand open.
        let shut = rng.unit_f32() < 0.6 && mat != FenceMaterial::Hedge;
        added.push((Fence::of(vec![a, c], h, mat), (sg - 0.55, sg + 0.55, shut)));
    }
    let n = added.len();
    // A hedge fence is drawn from its record; it needs its hedge markers for the routes that look for them.
    for (f, _) in &added {
        if f.material == FenceMaterial::Hedge {
            let (a, b) = (f.points[0], f.points[1]);
            let k = ((b.x - a.x).hypot(b.y - a.y) / 1.8).ceil().max(1.0) as usize;
            for j in 0..k {
                let t = (j as f32 + 0.5) / k as f32;
                m.props.push(sim::map::Prop { kind: sim::map::PropKind::Hedge, pos: Vec2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t) });
            }
        }
    }
    for (f, (g0, g1, shut)) in added {
        let fi = m.fences.len() as u32;
        // A hung gate: shut, with the gap under its leaf; or standing open, the whole height.
        let (top, kind) = if shut { (GATE_GAP_CM, sim::map::OpeningKind::Gate) } else { (f.height * 100.0, sim::map::OpeningKind::Gate) };
        m.fences.push(f);
        m.openings.push(sim::map::Opening { fence: fi, s0: g0, s1: g1, bottom_cm: 0.0, top_cm: top, kind });
    }
    n
}

/// Where palms line the streets and stand in yards: Florida, the Gulf coast, the desert Southwest, coastal southern
/// California, southern Iberia. Returns (share of street trees, share of yard trees) that are palms.
pub fn palm_share_at(lat: f64, lon: f64) -> (f32, f32) {
    let florida = (24.4..30.6).contains(&lat) && (-87.7..-79.8).contains(&lon);
    let gulf = (25.8..30.2).contains(&lat) && (-98.0..-88.0).contains(&lon);
    let socal = (32.5..34.6).contains(&lat) && (-119.5..-116.0).contains(&lon);
    let iberia = (36.0..38.6).contains(&lat) && (-9.0..-0.3).contains(&lon);
    if florida || socal {
        (0.55, 0.3)
    } else if crate::fill::desert_at(lat, lon) || gulf || iberia {
        (0.4, 0.18)
    } else {
        (0.0, 0.0)
    }
}

/// Make some trees palms (see [`palm_share_at`]): a palm keeps its height, has no limbs below its crown and a smaller
/// crown of fronds; its record's walkable crown (at the canopy fraction of the height) is where the fronds are drawn.
pub fn make_palms(m: &mut MapData, street_share: f32, yard_share: f32) -> usize {
    if street_share <= 0.0 && yard_share <= 0.0 {
        return 0;
    }
    let mut n = 0;
    for t in m.trees.iter_mut() {
        let Some(p) = m.props.get(t.prop as usize) else { continue };
        let street = m.roads.iter().any(|w| sim::map::dist_to_way(p.pos, w) <= w.width * 0.5 + w.verge_m + w.walk_m + 2.0);
        let hv = sim::map::vary(p.pos.x, p.pos.y, 4242) % 1000;
        if (hv as f32) < 1000.0 * if street { street_share } else { yard_share } {
            t.palm = true;
            t.crown_radius_m = t.crown_radius_m.clamp(1.8, 3.2);
            t.trunk_radius_m = t.trunk_radius_m.clamp(0.14, 0.24);
            t.lowest_branch_m = t.height_m * 0.58;
            n += 1;
        }
    }
    n
}

/// Rear-entry garages off an alley (North America): a house whose back faces an alley within 15 m has its garage
/// there, reached by a concrete apron the photo cannot tell from the alley's own concrete. The apron is a driveway from
/// the alley's edge to one rear corner of the house, so the garage door is drawn on that wall and the fence along the
/// alley opens across it. Skipped where the photo already found a drive at that wall. Returns how many were added.
/// A detached house with no drive to its street (the photo found none: under trees, shade or parked cars, or drawn
/// as lawn) gets one where North American and Australian houses have it: from one end of its front (the garage end,
/// picked by a position hash), straight out to the kerb, 3.2 m wide, or 5.6 m for a house over 14 m wide. Skipped
/// where a drive, pool, deck or another building is in the way, or the house has an alley apron. Returns how many.
pub fn street_drives(m: &mut MapData) -> usize {
    if !matches!(m.region.as_str(), "na_east" | "na_west" | "au_east" | "au_south") {
        return 0;
    }
    let mut added: Vec<sim::map::YardObject> = Vec::new();
    for &i in &homes(m) {
        let b = &m.buildings[i];
        // Townhouse units get a pad each, out to the street or private drive they face (Atlanta audit).
        let unit = b.kind == BuildingKind::Terrace;
        if b.kind != BuildingKind::House && !unit {
            continue;
        }
        let Some(d) = door_of(b, &m.roads) else { continue };
        let (u, n) = (d.along, d.out);
        let st = |p: Vec2| ((p.x - d.at.x) * u.x + (p.y - d.at.y) * u.y, (p.x - d.at.x) * n.x + (p.y - d.at.y) * n.y);
        let (mut s0, mut s1, mut t0, mut t1) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
        for p in &b.footprint {
            let (s, t) = st(*p);
            s0 = s0.min(s);
            s1 = s1.max(s);
            t0 = t0.min(t);
            t1 = t1.max(t);
        }
        let at = |s: f32, t: f32| Vec2::new(d.at.x + u.x * s + n.x * t, d.at.y + u.y * s + n.y * t);
        // A drive already in front of the house (or an apron behind it from an alley).
        let pad = if unit { 0.3 } else { -3.0 };
        let front_zone = vec![at(s0 + pad, t0 - 1.0), at(s1 - pad, t0 - 1.0), at(s1 - pad, t1 + 25.0), at(s0 + pad, t1 + 25.0)];
        let has_drive = m.yard_objects.iter().any(|y| {
            y.kind == sim::map::YardKind::Driveway && y.outline.iter().chain(std::iter::once(&centroid_of(&y.outline))).any(|p| point_in_polygon(*p, &front_zone))
        });
        if has_drive {
            continue;
        }
        let width = if unit { (s1 - s0 - 0.8).min(5.6) } else if s1 - s0 > 14.0 { 5.6 } else { 3.2 };
        if width < 2.6 || s1 - s0 < width + if unit { 0.6 } else { 1.0 } {
            continue;
        }
        let left = ((b.footprint[0].x * 0.37).floor() as i64 + (b.footprint[0].y * 0.41).floor() as i64).rem_euclid(2) == 0;
        let (g0, g1) = if unit {
            let mid = (s0 + s1) / 2.0;
            (mid - width / 2.0, mid + width / 2.0)
        } else if left {
            (s0 + 0.3, s0 + 0.3 + width)
        } else {
            (s1 - 0.3 - width, s1 - 0.3)
        };
        let gm = (g0 + g1) * 0.5;
        // Out from the front wall to the carriageway's edge.
        let front_t = (0..=20).map(|k| g0 + (g1 - g0) * k as f32 / 20.0).map(|s| {
            // The wall's own position along this line (fronts are not always straight).
            let mut tt = t0;
            let mut q = t1;
            while q >= t0 {
                if point_in_polygon(at(s, q), &b.footprint) {
                    tt = q;
                    break;
                }
                q -= 0.2;
            }
            tt
        }).fold(f32::MIN, f32::max);
        let mut reach = None;
        let mut dd = 0.3;
        while dd < 30.0 {
            let p = at(gm, front_t + dd);
            if m.roads.iter().any(|w| (unit || !w.service) && sim::map::dist_to_way(p, w) <= w.width * 0.5 + 0.1) {
                reach = Some(dd);
                break;
            }
            if m.buildings.iter().enumerate().any(|(k, o)| k != i && point_in_polygon(p, &o.footprint)) || m.areas.iter().any(|a| a.kind == sim::map::AreaKind::Water && point_in_polygon(p, &a.polygon)) {
                break;
            }
            dd += 0.3;
        }
        let Some(dd) = reach else { continue };
        let outline = vec![at(g0, front_t + 0.05), at(g1, front_t + 0.05), at(g1, front_t + dd), at(g0, front_t + dd)];
        let inb = |p: &Vec2| p.x > 0.5 && p.y > 0.5 && p.x < m.width - 0.5 && p.y < m.height - 0.5;
        if !outline.iter().all(inb) {
            continue;
        }
        let (lo, hi) = sim::map::bbox(&outline);
        let clash = m.yard_objects.iter().chain(&added).any(|y| {
            let (a, c) = sim::map::bbox(&y.outline);
            a.x < hi.x && c.x > lo.x && a.y < hi.y && c.y > lo.y && matches!(y.kind, sim::map::YardKind::Driveway | sim::map::YardKind::Pool | sim::map::YardKind::Deck | sim::map::YardKind::HotTub | sim::map::YardKind::Porch)
        }) || m.buildings.iter().enumerate().any(|(k, o)| k != i && (outline.iter().any(|p| point_in_polygon(*p, &o.footprint)) || o.footprint.iter().any(|p| point_in_polygon(*p, &outline))));
        if clash {
            continue;
        }
        added.push(sim::map::YardObject { kind: sim::map::YardKind::Driveway, outline, height_m: sim::map::YardKind::Driveway.default_height_m(), source: sim::map::Source::Generated });
    }
    let n = added.len();
    m.yard_objects.extend(added);
    n
}

fn centroid_of(p: &[Vec2]) -> Vec2 {
    let k = p.len().max(1) as f32;
    Vec2::new(p.iter().map(|q| q.x).sum::<f32>() / k, p.iter().map(|q| q.y).sum::<f32>() / k)
}

pub fn alley_aprons(m: &mut MapData) -> usize {
    if !matches!(m.region.as_str(), "na_east" | "na_west") || m.alleys.is_empty() {
        return 0;
    }
    let mut added: Vec<sim::map::YardObject> = Vec::new();
    for &i in &homes(m) {
        let b = &m.buildings[i];
        if b.kind != BuildingKind::House {
            continue;
        }
        let Some(d) = door_of(b, &m.roads) else { continue };
        let (u, n) = (d.along, d.out);
        let st = |p: Vec2| ((p.x - d.at.x) * u.x + (p.y - d.at.y) * u.y, (p.x - d.at.x) * n.x + (p.y - d.at.y) * n.y);
        let (mut s0, mut s1, mut t0) = (f32::MAX, f32::MIN, f32::MAX);
        for p in &b.footprint {
            let (s, t) = st(*p);
            s0 = s0.min(s);
            s1 = s1.max(s);
            t0 = t0.min(t);
        }
        let at = |s: f32, t: f32| Vec2::new(d.at.x + u.x * s + n.x * t, d.at.y + u.y * s + n.y * t);
        if s1 - s0 < 6.5 {
            continue;
        }
        // The garage end: the rear corner on the side the hash picks.
        let left = ((b.footprint[0].x * 0.31).floor() as i64 + (b.footprint[0].y * 0.29).floor() as i64).rem_euclid(2) == 0;
        let (g0, g1) = if left { (s0 + 0.3, s0 + 5.8) } else { (s1 - 5.8, s1 - 0.3) };
        let gm = (g0 + g1) * 0.5;
        // Straight back from the garage end to an alley.
        let mut reach = None;
        let mut dd = 0.3;
        while dd < 15.0 {
            let p = at(gm, t0 - dd);
            if m.alleys.iter().any(|w| sim::map::dist_to_way(p, w) <= w.width * 0.5) {
                reach = Some(dd);
                break;
            }
            if m.is_blocked_scan(p) {
                break;
            }
            dd += 0.3;
        }
        let Some(dd) = reach else { continue };
        let outline = vec![at(g0, t0 - 0.05), at(g1, t0 - 0.05), at(g1, t0 - dd), at(g0, t0 - dd)];
        let inb = |p: &Vec2| p.x > 0.5 && p.y > 0.5 && p.x < m.width - 0.5 && p.y < m.height - 0.5;
        if !outline.iter().all(inb) {
            continue;
        }
        // Not where the photo found a drive, a pool or a deck already, nor across another building.
        let (lo, hi) = sim::map::bbox(&outline);
        let clash = m.yard_objects.iter().chain(&added).any(|y| {
            let (a, c) = sim::map::bbox(&y.outline);
            a.x < hi.x && c.x > lo.x && a.y < hi.y && c.y > lo.y && matches!(y.kind, sim::map::YardKind::Driveway | sim::map::YardKind::Pool | sim::map::YardKind::Deck | sim::map::YardKind::HotTub | sim::map::YardKind::Porch)
        }) || m.buildings.iter().enumerate().any(|(k, o)| k != i && outline.iter().any(|p| point_in_polygon(*p, &o.footprint)));
        if clash {
            continue;
        }
        added.push(sim::map::YardObject { kind: sim::map::YardKind::Driveway, outline, height_m: sim::map::YardKind::Driveway.default_height_m(), source: sim::map::Source::Generated });
    }
    let n = added.len();
    m.yard_objects.extend(added);
    n
}

/// Buildings, water and the yard objects a drive never crosses, with their boxes, for the drive tests below.
struct Obstacles {
    polys: Vec<(Vec2, Vec2, Vec<Vec2>, usize)>,
}

impl Obstacles {
    fn new(m: &MapData) -> Obstacles {
        let mut polys = Vec::new();
        for (i, b) in m.buildings.iter().enumerate() {
            let (lo, hi) = sim::map::bbox(&b.footprint);
            polys.push((lo, hi, b.footprint.clone(), i));
        }
        for a in m.areas.iter().filter(|a| a.kind == sim::map::AreaKind::Water) {
            let (lo, hi) = sim::map::bbox(&a.polygon);
            polys.push((lo, hi, a.polygon.clone(), usize::MAX));
        }
        for y in m.yard_objects.iter().filter(|y| matches!(y.kind, sim::map::YardKind::Pool | sim::map::YardKind::HotTub | sim::map::YardKind::Deck | sim::map::YardKind::Porch | sim::map::YardKind::Greenhouse)) {
            let (lo, hi) = sim::map::bbox(&y.outline);
            polys.push((lo, hi, y.outline.clone(), usize::MAX));
        }
        Obstacles { polys }
    }
    /// Whether `p` is inside something solid other than building `skip`.
    fn hit(&self, p: Vec2, skip: usize) -> bool {
        self.polys.iter().any(|(lo, hi, o, i)| *i != skip && p.x >= lo.x && p.y >= lo.y && p.x <= hi.x && p.y <= hi.y && point_in_polygon(p, o))
    }
}

/// How far from `p` along `dir` (unit) a strip `width` wide runs clear of everything solid (but building `skip`) to a
/// carriageway or alley: `None` when something is in the way within `max` metres.
fn reach_street(m: &MapData, obs: &Obstacles, p: Vec2, dir: Vec2, width: f32, skip: usize, max: f32) -> Option<f32> {
    let side = Vec2::new(-dir.y, dir.x);
    let mut d = 0.3;
    while d < max {
        let c = Vec2::new(p.x + dir.x * d, p.y + dir.y * d);
        if m.roads.iter().any(|w| sim::map::dist_to_way(c, w) <= w.width * 0.5 + 0.1) || m.alleys.iter().any(|w| sim::map::dist_to_way(c, w) <= w.width * 0.5 + 0.1) {
            return Some(d);
        }
        for k in [-0.5f32, 0.0, 0.5] {
            let q = Vec2::new(c.x + side.x * width * k, c.y + side.y * width * k);
            if !(q.x > 0.3 && q.y > 0.3 && q.x < m.width - 0.3 && q.y < m.height - 0.3) || obs.hit(q, skip) {
                return None;
            }
        }
        d += 0.3;
    }
    None
}

/// The ends of a drive along its long axis and its width across: (end a, end b, width).
fn drive_ends(o: &[Vec2]) -> (Vec2, Vec2, f32) {
    let n = o.len();
    let ax = (0..n)
        .map(|i| (o[i], o[(i + 1) % n]))
        .max_by(|a, b| (a.1.x - a.0.x).hypot(a.1.y - a.0.y).total_cmp(&(b.1.x - b.0.x).hypot(b.1.y - b.0.y)))
        .map_or(Vec2::new(1.0, 0.0), |(a, b)| unit(a, b));
    let side = Vec2::new(-ax.y, ax.x);
    let p0 = o[0];
    let (mut s0, mut s1, mut t0, mut t1) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
    for p in o {
        let (s, t) = ((p.x - p0.x) * ax.x + (p.y - p0.y) * ax.y, (p.x - p0.x) * side.x + (p.y - p0.y) * side.y);
        s0 = s0.min(s);
        s1 = s1.max(s);
        t0 = t0.min(t);
        t1 = t1.max(t);
    }
    let tm = (t0 + t1) * 0.5;
    let at = |s: f32| Vec2::new(p0.x + ax.x * s + side.x * tm, p0.y + ax.y * s + side.y * tm);
    (at(s0), at(s1), t1 - t0)
}

fn unit(from: Vec2, to: Vec2) -> Vec2 {
    let l = (to.x - from.x).hypot(to.y - from.y).max(1e-6);
    Vec2::new((to.x - from.x) / l, (to.y - from.y) / l)
}

fn on_street(m: &MapData, p: Vec2, slack: f32) -> bool {
    m.roads.iter().any(|w| sim::map::dist_to_way(p, w) <= w.outer_half() + slack) || m.alleys.iter().any(|w| sim::map::dist_to_way(p, w) <= w.width * 0.5 + slack)
}

fn strip(a: Vec2, dir: Vec2, len: f32, width: f32) -> Vec<Vec2> {
    let side = Vec2::new(-dir.y * width * 0.5, dir.x * width * 0.5);
    let b = Vec2::new(a.x + dir.x * len, a.y + dir.y * len);
    vec![Vec2::new(a.x + side.x, a.y + side.y), Vec2::new(b.x + side.x, b.y + side.y), Vec2::new(b.x - side.x, b.y - side.y), Vec2::new(a.x - side.x, a.y - side.y)]
}

fn nearest_carriageway(m: &MapData, p: Vec2) -> Option<Vec2> {
    let mut best: Option<(f32, Vec2)> = None;
    for w in m.roads.iter().chain(m.alleys.iter()) {
        for s in w.points.windows(2) {
            let (dx, dy) = (s[1].x - s[0].x, s[1].y - s[0].y);
            let l2 = (dx * dx + dy * dy).max(1e-9);
            let t = (((p.x - s[0].x) * dx + (p.y - s[0].y) * dy) / l2).clamp(0.0, 1.0);
            let q = Vec2::new(s[0].x + dx * t, s[0].y + dy * t);
            let d = (q.x - p.x).hypot(q.y - p.y) - w.width * 0.5;
            if best.is_none_or(|b| d < b.0) {
                best = Some((d, q));
            }
        }
    }
    best.map(|b| b.1)
}

/// Drives that stop short of the street (a photo drive ending at the lot line, under trees, or at a sidewalk the
/// photo could not tell apart) are carried on to the carriageway or alley: straight on out of the drive or straight
/// to the nearest carriageway, at the drive's width (2.6-3.5 m), where nothing solid is in the way within 20 m; else
/// round what is in the way from the end nearer a street, within 30 m. A car then never crosses lawn to reach its
/// drive. Returns how many were joined.
pub fn connect_drives(m: &mut MapData) -> usize {
    let obs = Obstacles::new(m);
    let mut added = Vec::new();
    let mut grid: Option<DriveGrid> = None;
    for y in m.yard_objects.iter().filter(|y| y.kind == sim::map::YardKind::Driveway) {
        let (a, b, w) = drive_ends(&y.outline);
        if on_street(m, a, 0.5) || on_street(m, b, 0.5) || y.outline.iter().any(|p| on_street(m, *p, 0.3)) {
            continue;
        }
        let width = w.clamp(2.6, 3.5);
        let mut best: Option<(f32, Vec2, Vec2)> = None;
        for (end, other) in [(a, b), (b, a)] {
            let mut tries = vec![unit(other, end)];
            if let Some(q) = nearest_carriageway(m, end) {
                tries.push(unit(end, q));
            }
            for dir in tries {
                if let Some(d) = reach_street(m, &obs, end, dir, width, usize::MAX, 20.0) {
                    if best.is_none_or(|bb| d < bb.0) {
                        best = Some((d, end, dir));
                    }
                }
            }
        }
        if let Some((d, end, dir)) = best {
            added.push(sim::map::YardObject { kind: sim::map::YardKind::Driveway, outline: strip(end, dir, d + 0.2, width), height_m: sim::map::YardKind::Driveway.default_height_m(), source: sim::map::Source::Generated });
        } else {
            // Round what is in the way, from the end nearer a street.
            let grid = grid.get_or_insert_with(|| DriveGrid::new(m, 1.3));
            let near = |p: Vec2| nearest_carriageway(m, p).map_or(f32::MAX, |q| (q.x - p.x).hypot(q.y - p.y));
            let end = if near(a) <= near(b) { a } else { b };
            if let Some(route) = grid.route(end, 30.0) {
                added.extend(drive_strips(&route, 2.6));
            }
        }
    }
    let n = added.len();
    clamp_to_map(m, &mut added);
    m.yard_objects.extend(added);
    n
}

/// Keep new drives' corners on the map (a drive to a street at the map's edge).
fn clamp_to_map(m: &MapData, drives: &mut [sim::map::YardObject]) {
    for y in drives.iter_mut() {
        for p in y.outline.iter_mut() {
            p.x = p.x.clamp(0.05, m.width - 0.05);
            p.y = p.y.clamp(0.05, m.height - 0.05);
        }
    }
}

/// A drive for every garage of [`MIN_GARAGE_M2`] or more: one that no drive touches gets the shortest drive (2.6 m
/// wide) from one of its walls (2 m or longer: a garage in a row is one car wide) to a street or alley, round
/// whatever is solid in the way (a garage behind the house gets its drive alongside the house), within 150 m. A garage the fill made (index `generated_from` on) that no drive
/// can reach becomes a garden shed. Runs after the fill (whose back garages get their drives here) and before the
/// fence cuts (a new drive opens the fences it crosses). Returns (drives added, garages made sheds).
pub fn garage_drives(m: &mut MapData, generated_from: usize) -> (usize, usize) {
    const WIDTH: f32 = 2.6;
    let need: Vec<usize> = (0..m.buildings.len())
        .filter(|&gi| {
            let b = &m.buildings[gi];
            b.kind == BuildingKind::Garage
                && sim::map::signed_area(&b.footprint).abs() >= MIN_GARAGE_M2
                && garage_door_of(m, b).is_none()
        })
        .collect();
    if need.is_empty() {
        return (0, 0);
    }
    let grid = DriveGrid::new(m, WIDTH * 0.5);
    let mut added: Vec<sim::map::YardObject> = Vec::new();
    let mut to_shed = Vec::new();
    for gi in need {
        let fp = m.buildings[gi].footprint.clone();
        let sgn = if sim::map::signed_area(&fp) >= 0.0 { 1.0 } else { -1.0 };
        let n = fp.len();
        let mut best: Option<(f32, Vec<Vec2>)> = None;
        for i in 0..n {
            let (a, b) = (fp[i], fp[(i + 1) % n]);
            let len = (b.x - a.x).hypot(b.y - a.y);
            if len < 2.0 {
                continue;
            }
            let out = Vec2::new((b.y - a.y) / len * sgn, -(b.x - a.x) / len * sgn);
            let mid = Vec2::new((a.x + b.x) * 0.5 + out.x * 0.05, (a.y + b.y) * 0.5 + out.y * 0.05);
            // Out of the door onto an apron clear of the drive's sides (a garage in a row has its neighbours close
            // either side of its door: the car squeezes straight out between them first), then the drive.
            let start = Vec2::new(mid.x + out.x * 0.2, mid.y + out.y * 0.2);
            for d in [WIDTH * 0.5 + 0.5, 3.0, 4.5, 6.0] {
                let apron = Vec2::new(mid.x + out.x * d, mid.y + out.y * d);
                if !grid.squeeze(start, apron) {
                    break;
                }
                if let Some(route) = grid.route(apron, 150.0) {
                    let mut line = vec![mid];
                    line.extend(route);
                    let l: f32 = line.windows(2).map(|w| (w[1].x - w[0].x).hypot(w[1].y - w[0].y)).sum();
                    if best.as_ref().is_none_or(|bb| l < bb.0) {
                        best = Some((l, line));
                    }
                    break;
                }
            }
        }
        match best {
            Some((_, line)) => added.extend(drive_strips(&line, WIDTH)),
            None if gi >= generated_from => to_shed.push(gi),
            None => {}
        }
    }
    for &gi in &to_shed {
        m.buildings[gi].kind = BuildingKind::Shed;
        m.buildings[gi].height = m.buildings[gi].height.min(2.6);
    }
    let n = added.len();
    clamp_to_map(m, &mut added);
    m.yard_objects.extend(added);
    (n, to_shed.len())
}

/// The door of a garage: on the wall that opens onto its drive (the most of the ground before it on the drive),
/// else onto the alley or street it stands on, else `None` (the interior then takes the wall nearest a road).
pub fn garage_door_of(m: &MapData, b: &sim::map::Building) -> Option<sim::map::Door> {
    let fp = &b.footprint;
    let n = fp.len();
    if n < 3 {
        return None;
    }
    let sgn = if sim::map::signed_area(fp) >= 0.0 { 1.0 } else { -1.0 };
    let (flo, fhi) = sim::map::bbox(fp);
    let drives: Vec<&Vec<Vec2>> = m
        .yard_objects
        .iter()
        .filter(|y| y.kind == sim::map::YardKind::Driveway)
        .filter(|y| {
            let (lo, hi) = sim::map::bbox(&y.outline);
            lo.x <= fhi.x + 2.0 && hi.x >= flo.x - 2.0 && lo.y <= fhi.y + 2.0 && hi.y >= flo.y - 2.0
        })
        .map(|y| &y.outline)
        .collect();
    let mut best: Option<(f32, usize)> = None;
    for i in 0..n {
        let (a, q) = (fp[i], fp[(i + 1) % n]);
        let len = (q.x - a.x).hypot(q.y - a.y);
        if len < 2.0 {
            continue;
        }
        let out = Vec2::new((q.y - a.y) / len * sgn, -(q.x - a.x) / len * sgn);
        let probe = |t: f32, d: f32| Vec2::new(a.x + (q.x - a.x) * t + out.x * d, a.y + (q.y - a.y) * t + out.y * d);
        // The ground right in front of the door's middle must be drive (or street); the rest of the wall's front
        // counts toward which wall it is.
        let ground = |p: Vec2| if drives.iter().any(|o| point_in_polygon(p, o)) { 2.0 } else if on_street(m, p, 0.0) { 1.0 } else { 0.0 };
        if ground(probe(0.5, 0.6)) == 0.0 || ground(probe(0.5, 1.5)) == 0.0 {
            continue;
        }
        let mut score = 0.0;
        for t in [0.3f32, 0.5, 0.7] {
            for d in [0.6f32, 1.5] {
                score += ground(probe(t, d));
            }
        }
        if score > 0.0 && best.is_none_or(|bb| score > bb.0) {
            best = Some((score, i));
        }
    }
    let (_, e) = best?;
    let (a, q) = (fp[e], fp[(e + 1) % n]);
    let len = (q.x - a.x).hypot(q.y - a.y);
    let along = Vec2::new((q.x - a.x) / len, (q.y - a.y) / len);
    Some(sim::map::Door { edge: e, at: Vec2::new((a.x + q.x) * 0.5, (a.y + q.y) * 0.5), along, out: Vec2::new(along.y * sgn, -along.x * sgn), wall_len: len })
}

/// A garage smaller than this (m2) holds no car: a garden store mapped as a garage.
pub const MIN_GARAGE_M2: f32 = 12.0;

/// Where a drive may run, on a 0.5 m raster: everything solid (buildings, water, pools, decks, porches, greenhouses)
/// grown by half a drive's width is closed; carriageways and alleys are the goal.
struct DriveGrid {
    w: i32,
    h: i32,
    /// What is solid itself, and what is solid grown by half a drive.
    solid: Vec<bool>,
    closed: Vec<bool>,
    goal: Vec<bool>,
}

const DG: f32 = 0.5;

impl DriveGrid {
    fn new(m: &MapData, half_width: f32) -> DriveGrid {
        let (w, h) = ((m.width / DG).ceil() as i32, (m.height / DG).ceil() as i32);
        let mut solid = vec![false; (w * h) as usize];
        let mut goal = vec![false; (w * h) as usize];
        let stamp = |v: &mut Vec<bool>, lo: Vec2, hi: Vec2, f: &dyn Fn(Vec2) -> bool| {
            for y in ((lo.y / DG).floor() as i32).max(0)..=((hi.y / DG).ceil() as i32).min(h - 1) {
                for x in ((lo.x / DG).floor() as i32).max(0)..=((hi.x / DG).ceil() as i32).min(w - 1) {
                    let c = Vec2::new((x as f32 + 0.5) * DG, (y as f32 + 0.5) * DG);
                    if f(c) {
                        v[(y * w + x) as usize] = true;
                    }
                }
            }
        };
        let obs = Obstacles::new(m);
        for (lo, hi, o, _) in &obs.polys {
            stamp(&mut solid, *lo, *hi, &|c| point_in_polygon(c, o));
        }
        for way in m.roads.iter().chain(m.alleys.iter()) {
            let r = way.width * 0.5 + 0.2;
            for s in way.points.windows(2) {
                let lo = Vec2::new(s[0].x.min(s[1].x) - r, s[0].y.min(s[1].y) - r);
                let hi = Vec2::new(s[0].x.max(s[1].x) + r, s[0].y.max(s[1].y) + r);
                stamp(&mut goal, lo, hi, &|c| sim::map::dist_seg(c, s[0], s[1]) <= r);
            }
        }
        // Grow the solid by half a drive's width (a disc of cells).
        let k = (half_width / DG).ceil() as i32;
        let mut closed = solid.clone();
        for y in 0..h {
            for x in 0..w {
                if !solid[(y * w + x) as usize] {
                    continue;
                }
                for dy in -k..=k {
                    for dx in -k..=k {
                        let (nx, ny) = (x + dx, y + dy);
                        if nx >= 0 && ny >= 0 && nx < w && ny < h && ((dx * dx + dy * dy) as f32) * DG * DG <= half_width * half_width {
                            closed[(ny * w + nx) as usize] = true;
                        }
                    }
                }
            }
        }
        DriveGrid { w, h, solid, closed, goal }
    }

    fn cell(&self, p: Vec2) -> Option<(i32, i32)> {
        let (x, y) = ((p.x / DG).floor() as i32, (p.y / DG).floor() as i32);
        (x >= 0 && y >= 0 && x < self.w && y < self.h).then_some((x, y))
    }

    fn centre(&self, c: (i32, i32)) -> Vec2 {
        Vec2::new((c.0 as f32 + 0.5) * DG, (c.1 as f32 + 0.5) * DG)
    }

    /// The shortest way for a drive from `from` to a carriageway or alley within `max` metres: the cells' centres,
    /// thinned to the corners, from `from` to the street.
    fn route(&self, from: Vec2, max: f32) -> Option<Vec<Vec2>> {
        use std::cmp::Reverse;
        use std::collections::BinaryHeap;
        let start = self.cell(from)?;
        let idx = |c: (i32, i32)| (c.1 * self.w + c.0) as usize;
        if self.closed[idx(start)] {
            return None;
        }
        let lim = (max / DG) as i32;
        let (x0, y0) = (start.0 - lim, start.1 - lim);
        let side = 2 * lim + 1;
        let li = |c: (i32, i32)| ((c.1 - y0) * side + (c.0 - x0)) as usize;
        let mut dist = vec![u32::MAX; (side * side) as usize];
        let mut prev = vec![u32::MAX; (side * side) as usize];
        let mut heap = BinaryHeap::new();
        dist[li(start)] = 0;
        heap.push(Reverse((0u32, start.0, start.1)));
        let mut end = None;
        while let Some(Reverse((d, x, y))) = heap.pop() {
            if d > dist[li((x, y))] {
                continue;
            }
            if self.goal[idx((x, y))] {
                end = Some((x, y));
                break;
            }
            if d > (max / DG) as u32 * 10 {
                break;
            }
            for (dx, dy, c) in [(1, 0, 10), (-1, 0, 10), (0, 1, 10), (0, -1, 10), (1, 1, 14), (1, -1, 14), (-1, 1, 14), (-1, -1, 14)] {
                let (nx, ny) = (x + dx, y + dy);
                if nx < x0 || ny < y0 || nx >= x0 + side || ny >= y0 + side || nx < 0 || ny < 0 || nx >= self.w || ny >= self.h || self.closed[idx((nx, ny))] {
                    continue;
                }
                let nd = d + c;
                if nd < dist[li((nx, ny))] {
                    dist[li((nx, ny))] = nd;
                    prev[li((nx, ny))] = li((x, y)) as u32;
                    heap.push(Reverse((nd, nx, ny)));
                }
            }
        }
        let end = end?;
        let mut cells = vec![end];
        let mut i = li(end);
        while prev[i] != u32::MAX {
            i = prev[i] as usize;
            cells.push(((i as i32 % side) + x0, (i as i32 / side) + y0));
        }
        cells.reverse();
        // Thin to the corners: keep a point only where the way can no longer be walked straight from the last kept.
        let pts: Vec<Vec2> = cells.iter().map(|&c| self.centre(c)).collect();
        let mut out = vec![from];
        let mut k = 0;
        while k + 1 < pts.len() {
            let mut j = pts.len() - 1;
            while j > k + 1 && !self.clear(*out.last().unwrap(), pts[j]) {
                j -= 1;
            }
            out.push(pts[j]);
            k = j;
        }
        Some(out)
    }

    /// Whether a car (1.8 m wide) gets straight from `a` to `b` between what is solid.
    fn squeeze(&self, a: Vec2, b: Vec2) -> bool {
        let d = unit(a, b);
        let side = Vec2::new(-d.y * 0.95, d.x * 0.95);
        let n = ((b.x - a.x).hypot(b.y - a.y) / (DG * 0.5)).ceil().max(1.0) as usize;
        (0..=n).all(|i| {
            let t = i as f32 / n as f32;
            let c = Vec2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t);
            [Vec2::new(c.x + side.x, c.y + side.y), c, Vec2::new(c.x - side.x, c.y - side.y)]
                .iter()
                .all(|q| self.cell(*q).is_some_and(|k| !self.solid[(k.1 * self.w + k.0) as usize]))
        })
    }

    fn clear(&self, a: Vec2, b: Vec2) -> bool {
        let n = ((b.x - a.x).hypot(b.y - a.y) / (DG * 0.5)).ceil().max(1.0) as usize;
        (0..=n).all(|i| {
            let t = i as f32 / n as f32;
            self.cell(Vec2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t)).is_some_and(|c| !self.closed[(c.1 * self.w + c.0) as usize])
        })
    }
}

/// A drive along `line` (`width` wide): a strip per leg, each carried half a width past its ends so the corners fill.
fn drive_strips(line: &[Vec2], width: f32) -> Vec<sim::map::YardObject> {
    line.windows(2)
        .filter(|w| (w[1].x - w[0].x).hypot(w[1].y - w[0].y) > 0.05)
        .enumerate()
        .map(|(k, w)| {
            let dir = unit(w[0], w[1]);
            let lead = if k == 0 { 0.0 } else { width * 0.5 };
            let start = Vec2::new(w[0].x - dir.x * lead, w[0].y - dir.y * lead);
            let len = (w[1].x - w[0].x).hypot(w[1].y - w[0].y) + lead + width * 0.5;
            sim::map::YardObject { kind: sim::map::YardKind::Driveway, outline: strip(start, dir, len, width), height_m: sim::map::YardKind::Driveway.default_height_m(), source: sim::map::Source::Generated }
        })
        .collect()
}
