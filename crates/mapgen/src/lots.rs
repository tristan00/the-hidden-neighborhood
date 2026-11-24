//! Lot lines where no parcel service gives them, and the front boundary of every home's lot.
//!
//! * [`synth_lots`]: each home's lot, drawn from the street layout the way such lots are laid out: from the pavement
//!   back to halfway to the buildings behind (back-to-back gardens meet in the middle; a back alley ends the lot at its
//!   edge), and sideways to halfway to the neighbours (a terrace's lot is its own width). These go through the same
//!   lot pipeline as real parcels: yards, fences on the lines at the local rates, LiDAR fences snapped onto them.
//! * [`front_boundaries`]: what stands between a front garden and the pavement, by region: a low brick wall with a gate
//!   gap at the path in Britain, a low wall or railings on the Continent (a rendered wall where lots are walled), the odd
//!   picket fence or low wall in North America and Australia (fronts there are mostly open lawn).

use sim::core::rng::Rng;
use sim::map::{dist_to_way, door_of, point_in_polygon, BuildingKind, Fence, FenceMaterial, Lot, MapData, Vec2};

const SALT: u64 = 0x1075_0000_0000_0017;
/// The gap under a shut garden gate, cm.
pub const GATE_GAP_CM: f32 = 9.0;

fn homes(m: &MapData) -> Vec<usize> {
    (0..m.buildings.len()).filter(|&i| matches!(m.buildings[i].kind, BuildingKind::House | BuildingKind::Terrace)).collect()
}

/// Clip a polygon to the map square (Sutherland-Hodgman against the four sides).
fn clip_to_map(poly: &[Vec2], w: f32, h: f32) -> Vec<Vec2> {
    let mut out = poly.to_vec();
    let sides: [(fn(Vec2, f32) -> f32, f32); 4] = [(|p, _| p.x, 0.0), (|p, w| w - p.x, 0.0), (|p, _| p.y, 0.0), (|p, h| h - p.y, 0.0)];
    for (k, (f, _)) in sides.iter().enumerate() {
        let lim = if k == 1 { w } else { h };
        let inside = |p: Vec2| f(p, lim) >= 0.0;
        let input = std::mem::take(&mut out);
        for i in 0..input.len() {
            let (a, b) = (input[i], input[(i + 1) % input.len()]);
            let (fa, fb) = (f(a, lim), f(b, lim));
            if inside(a) {
                out.push(a);
            }
            if inside(a) != inside(b) {
                let t = fa / (fa - fb);
                out.push(Vec2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t));
            }
        }
        if out.len() < 3 {
            return Vec::new();
        }
    }
    out
}

/// Synthesize a lot for every home that has none of its own: where the map has no lots, for a home outside every lot,
/// and (outside North America, where a shared lot is a condo common) for each home of a row a housing corporation owns
/// as one parcel. Those parcels are replaced by the homes' lots, which stay inside them. Returns how many were made.
pub fn synth_lots(m: &mut MapData) -> usize {
    let na = matches!(m.region.as_str(), "na_east" | "na_west");
    let all = homes(m);
    // The lot each home stands in, and how many homes share it.
    let lot_of: Vec<Option<usize>> = all.iter().map(|&i| {
        let c = sim::map::bbox(&m.buildings[i].footprint);
        let c = Vec2::new((c.0.x + c.1.x) * 0.5, (c.0.y + c.1.y) * 0.5);
        m.lots.iter().position(|l| point_in_polygon(c, &l.outline))
    }).collect();
    let mut shared = vec![0usize; m.lots.len()];
    for l in lot_of.iter().flatten() {
        shared[*l] += 1;
    }
    let split: Vec<bool> = (0..m.lots.len()).map(|l| !na && shared[l] >= 3 && m.lots[l].residential).collect();
    let hs: Vec<usize> = all.iter().zip(&lot_of).filter(|(_, l)| l.map_or(true, |l| split[l])).map(|(&i, _)| i).collect();
    let within: Vec<Option<Vec<Vec2>>> = all.iter().zip(&lot_of).filter(|(_, l)| l.map_or(true, |l| split[l])).map(|(_, l)| l.map(|l| m.lots[l].outline.clone())).collect();
    if hs.is_empty() {
        return 0;
    }
    // Garages and sheds stand in yards: a lot runs past them (a detached garage out back is in the lot).
    let blocked_by = |m: &MapData, p: Vec2, own: &[usize]| -> Option<usize> {
        m.buildings
            .iter()
            .enumerate()
            .find(|(k, b)| !own.contains(k) && !matches!(b.kind, BuildingKind::Garage | BuildingKind::Shed) && point_in_polygon(p, &b.footprint))
            .map(|(k, _)| k)
    };
    let mut lots = Vec::new();
    for (hi, &i) in hs.iter().enumerate() {
        let b = &m.buildings[i];
        // A home inside a parcel being divided keeps its lot inside that parcel.
        let inside = |p: Vec2| within[hi].as_ref().map_or(true, |o| point_in_polygon(p, o));
        let Some(d) = door_of(b, &m.roads) else { continue };
        // The house and the extensions on its walls.
        let mut own = vec![i];
        for (k, o) in m.buildings.iter().enumerate() {
            if o.kind == BuildingKind::Other && crate::build::shares_wall(&o.footprint, &b.footprint, 4) {
                own.push(k);
            }
        }
        let (u, n) = (d.along, d.out);
        let st = |p: Vec2| ((p.x - d.at.x) * u.x + (p.y - d.at.y) * u.y, (p.x - d.at.x) * n.x + (p.y - d.at.y) * n.y);
        let pts: Vec<Vec2> = own.iter().flat_map(|&k| m.buildings[k].footprint.iter().copied()).collect();
        let (mut s0, mut s1, mut t0, mut t1) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
        for p in &pts {
            let (s, t) = st(*p);
            s0 = s0.min(s);
            s1 = s1.max(s);
            t0 = t0.min(t);
            t1 = t1.max(t);
        }
        let at = |s: f32, t: f32| Vec2::new(d.at.x + u.x * s + n.x * t, d.at.y + u.y * s + n.y * t);
        let on_way = |p: Vec2, pad: f32| m.roads.iter().chain(&m.alleys).any(|w| dist_to_way(p, w) <= w.width * 0.5 + w.verge_m + w.walk_m + pad);
        // Front: to the back of the pavement (at most 12 m out).
        let mut front = t1 + 3.0;
        let mut t = t1 + 0.3;
        while t < t1 + 12.0 {
            if on_way(at((s0 + s1) * 0.5, t), 0.0) {
                front = t - 0.2;
                break;
            }
            t += 0.4;
        }
        // Back: along three rays, to halfway to a home behind, to just short of anything else, or to an alley's edge.
        let mut back: f32 = 30.0;
        for s in [s0 + 0.6, (s0 + s1) * 0.5, s1 - 0.6] {
            let mut dd = 0.4;
            let mut reach: f32 = 30.0;
            while dd < 60.0 {
                let p = at(s, t0 - dd);
                if !(p.x > 0.0 && p.y > 0.0 && p.x < m.width && p.y < m.height) || !inside(p) {
                    reach = dd;
                    break;
                }
                if on_way(p, 0.0) {
                    reach = dd - 0.2;
                    break;
                }
                if let Some(k) = blocked_by(m, p, &own) {
                    let home = matches!(m.buildings[k].kind, BuildingKind::House | BuildingKind::Terrace | BuildingKind::Other);
                    reach = if home { dd * 0.5 } else { dd - 0.3 };
                    break;
                }
                dd += 0.5;
            }
            back = back.min(reach);
        }
        if back < 2.0 {
            continue;
        }
        // Sides: halfway to the next building along the row (within 8 m), else 2.5 m of side yard.
        let side = |dir: f32, from: f32| -> f32 {
            let mut best: f32 = 2.5;
            for t in [t0 + 0.5, (t0 + t1) * 0.5, t1 - 0.5] {
                let mut dd = 0.2;
                while dd < 8.0 {
                    let p = at(from + dir * dd, t);
                    if !inside(p) {
                        best = best.min(dd);
                        break;
                    }
                    if blocked_by(m, p, &own).is_some() {
                        best = best.min(dd * 0.5);
                        break;
                    }
                    dd += 0.3;
                }
            }
            best
        };
        let (l, r) = (side(-1.0, s0), side(1.0, s1));
        let poly = vec![at(s0 - l, front), at(s1 + r, front), at(s1 + r, t0 - back), at(s0 - l, t0 - back)];
        // 1 cm inside the edge: a point on the edge itself is out of bounds to the map's validation.
        let poly: Vec<Vec2> = clip_to_map(&poly.iter().map(|p| Vec2::new(p.x - 0.01, p.y - 0.01)).collect::<Vec<_>>(), m.width - 0.02, m.height - 0.02)
            .into_iter()
            .map(|p| Vec2::new(p.x + 0.01, p.y + 0.01))
            .collect();
        if poly.len() >= 3 && sim::map::signed_area(&poly).abs() > 20.0 {
            lots.push(Lot { outline: poly, storeys: 0.0, year_built: 0, residential: true });
        }
    }
    let n = lots.len();
    // The divided parcels give way to their homes' lots.
    let mut keep: Vec<Lot> = m.lots.iter().enumerate().filter(|(l, _)| !split[*l]).map(|(_, l)| l.clone()).collect();
    keep.extend(lots);
    m.lots = keep;
    n
}

/// Front boundary walls and fences along each residential lot's front line, by region, with a gate gap where the
/// front path runs. Returns how many runs were added.
pub fn front_boundaries(m: &mut MapData, seed: u64) -> usize {
    front_boundaries_with(m, seed, None)
}

/// As [`front_boundaries`]; with a cloud of 6+ returns per square metre (a point survey), a front is bounded only where
/// the cloud shows something on it, as a hedge where it is vegetation, at its measured height (Bern: generated front
/// walls on open fronts, hedged fronts drawn as walls).
pub fn front_boundaries_with(m: &mut MapData, seed: u64, lidar: Option<&crate::lidar::Grids>) -> usize {
    let lidar = lidar.filter(|g| g.density >= 6.0 && !g.raster);
    let mut rng = Rng::new(seed ^ SALT);
    let region = m.region.clone();
    let mut added = Vec::new();
    for &i in &homes(m) {
        let b = &m.buildings[i];
        let Some(d) = door_of(b, &m.roads) else { continue };
        let Some(lot) = m.lots.iter().find(|l| l.residential && point_in_polygon(d.step_centre(), &l.outline)) else { continue };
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
        if through {
            continue;
        }
        let already = m.fences.iter().chain(added.iter().map(|(f, _)| f)).any(|f: &Fence| f.points.windows(2).any(|w| sim::map::dist_seg(lerp(len * 0.5), w[0], w[1]) < 0.3));
        if over_drive || already || sg < 0.7 || sg > len - 0.7 {
            continue;
        }
        let (mat, h) = match lidar {
            Some(g) => match crate::fill::lidar_line(g, a, c) {
                None => continue,
                Some(l) if l.hedge || !l.thin => (FenceMaterial::Hedge, l.height.clamp(0.8, 2.4)),
                Some(l) => (mat, l.height.clamp(0.8, 2.4)),
            },
            None => (mat, h),
        };
        // One wall the front's length, with a 1.1 m gate opening where the path runs.
        // Most gates are shut, with a gap under them; some stand open or were never hung.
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
        let (top, kind) = if shut { (GATE_GAP_CM, sim::map::OpeningKind::Hole) } else { (f.height * 100.0, sim::map::OpeningKind::Gap) };
        m.fences.push(f);
        m.openings.push(sim::map::Opening { fence: fi, s0: g0, s1: g1, bottom_cm: 0.0, top_cm: top, kind });
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim::map::{Building, Way};

    fn rect(x0: f32, y0: f32, x1: f32, y1: f32) -> Vec<Vec2> {
        vec![Vec2::new(x0, y0), Vec2::new(x1, y0), Vec2::new(x1, y1), Vec2::new(x0, y1)]
    }

    /// Two terrace rows back to back between two streets: every house gets its own strip lot, the lots of facing rows
    /// meet in the middle, and none overlaps a house.
    fn back_to_back() -> MapData {
        let mut m = sim::map::test_map();
        m.buildings.clear();
        m.lots.clear();
        m.yard_objects.clear();
        m.fences.clear();
        m.props.clear();
        m.trees.clear();
        m.openings.clear();
        m.drainpipes.clear();
        m.roof_links.clear();
        m.interiors.clear();
        m.stores.clear();
        m.areas.clear();
        m.paths.clear();
        m.alleys.clear();
        m.region = "uk_ireland".into();
        m.roads = vec![
            Way { points: vec![Vec2::new(0.0, 10.0), Vec2::new(m.width, 10.0)], width: 7.0, verge_m: 0.0, walk_m: 2.0, walk_sides: sim::map::WalkSides::Both, service: false, unlit: false, lit: false, unpaved: false, deck_m: 0.0 },
            Way { points: vec![Vec2::new(0.0, 70.0), Vec2::new(m.width, 70.0)], width: 7.0, verge_m: 0.0, walk_m: 2.0, walk_sides: sim::map::WalkSides::Both, service: false, unlit: false, lit: false, unpaved: false, deck_m: 0.0 },
        ];
        for k in 0..6 {
            let x = 20.0 + k as f32 * 5.0;
            m.buildings.push(Building::new(BuildingKind::Terrace, rect(x, 17.0, x + 5.0, 27.0), 7.0));
            m.buildings.push(Building::new(BuildingKind::Terrace, rect(x, 53.0, x + 5.0, 63.0), 7.0));
        }
        m.spawn = Vec2::new(5.0, 40.0);
        m
    }

    #[test]
    fn terraces_get_strip_lots_that_meet_in_the_middle() {
        let mut m = back_to_back();
        assert_eq!(synth_lots(&mut m), 12);
        let narrow = m.lots.iter().filter(|l| {
            let (lo, hi) = sim::map::bbox(&l.outline);
            hi.x - lo.x <= 5.3
        });
        let widths: Vec<(f32, f32, f32)> = m.lots.iter().map(|l| { let (lo, hi) = sim::map::bbox(&l.outline); (lo.x, hi.x, lo.y) }).collect();
        assert_eq!(narrow.count(), 8, "{widths:?} a mid-terrace lot is its house's width (the row ends get a side yard)");
        for l in &m.lots {
            let (lo, hi) = sim::map::bbox(&l.outline);
            assert!(lo.y >= 26.9 - 20.0 && (hi.y <= 40.2 || lo.y >= 39.8), "lots end at the middle: {:?}", (lo, hi));
        }
        m.validate().unwrap();
    }

    #[test]
    fn british_fronts_get_low_walls_with_a_gate() {
        let mut m = back_to_back();
        synth_lots(&mut m);
        let n = front_boundaries(&mut m, 3);
        assert!(n >= 6, "{n}");
        assert!(m.fences.iter().all(|f| f.height <= 1.0));
        assert_eq!(m.openings.len(), n, "every front wall has its gate");
        assert!(m.openings.iter().all(|o| (o.s1 - o.s0 - 1.1).abs() < 1e-3));
        assert!(m.openings.iter().any(|o| o.kind == sim::map::OpeningKind::Hole && o.top_cm == GATE_GAP_CM), "some gates are shut");
        m.validate().unwrap();
    }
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
