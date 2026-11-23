//! Real data on top of the OSM import, before the fill: lot lines and assessor storeys from a parcel
//! service, and what an aerial photo shows in the yards (pools, paving, decks, beds, trampolines,
//! sheds the map lacks, tree crowns). Everything added here is placed where the data puts it; the fill
//! only adds what the data cannot show.

use crate::aerial::Aerial;
use crate::build::{clip_polygon_pub, Projection};
use crate::detect::{self, ClassMap};
use crate::parcels::Parcel;
use sim::map::{Area, AreaKind, Building, BuildingKind, Lot, MapData, Prop, PropKind, Vec2, YardKind};

/// What the real data added.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RealReport {
    /// Townhouse rows split into homes.
    pub split: SplitReport,
    pub lots: usize,
    pub residential_lots: usize,
    /// Buildings whose height now comes from the assessor's storeys.
    pub storeys_applied: usize,
    pub aerial_date: String,
    pub aerial_m_per_px: f64,
    /// Registration shift of the photo onto the map, metres (east, north).
    pub aerial_shift_m: (f64, f64),
    pub pools: usize,
    pub hot_tubs: usize,
    pub patios: usize,
    pub driveways: usize,
    pub decks: usize,
    pub raised_beds: usize,
    pub garden_beds: usize,
    pub trampolines: usize,
    pub sheds: usize,
    pub trees: usize,
    /// What the 15 cm photo found (before merging with NAIP), and its date.
    pub fine_objects: usize,
    pub fine_date: String,
    pub fine_shift_m: Option<(f64, f64)>,
    pub greenhouses: usize,
    pub cars: usize,
    pub play_sets: usize,
    pub woodpiles: usize,
    /// LiDAR: the cloud's shift onto the footprints (metres east, north), roofs measured, shapes, storeys set,
    /// tree heights measured, trees added, fences and hedges added, photo sheds that were flat, patios that stood up.
    pub lidar_shift_m: (f32, f32),
    pub lidar_roofs: usize,
    pub lidar_shapes: Vec<(&'static str, usize)>,
    pub lidar_storeys: usize,
    pub lidar_tree_heights: usize,
    pub lidar_trees_added: usize,
    pub lidar_fences: usize,
    pub lidar_fence_m: f32,
    pub lidar_hedges: usize,
    pub lidar_flat_sheds_dropped: usize,
}

fn centroid(p: &[Vec2]) -> Vec2 {
    let n = p.len().max(1) as f32;
    Vec2::new(p.iter().map(|q| q.x).sum::<f32>() / n, p.iter().map(|q| q.y).sum::<f32>() / n)
}

fn inside(p: Vec2, poly: &[Vec2]) -> bool {
    let mut c = false;
    let mut j = poly.len() - 1;
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[j]);
        if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
            c = !c;
        }
        j = i;
    }
    c
}

/// Project, clip and add the parcels as lots; set the main building's height from the assessor's storeys
/// where OSM gave none.
pub fn apply_lots(m: &mut MapData, parcels: &[Parcel], proj: &Projection, height_tagged: &[bool], rep: &mut RealReport) {
    for p in parcels {
        let ring: Vec<(f64, f64)> = p.ring.iter().map(|&q| proj.project(q)).collect();
        let clipped = clip_polygon_pub(&ring, proj.size);
        if clipped.len() < 3 {
            continue;
        }
        let outline: Vec<Vec2> = clipped.iter().map(|&(x, y)| Vec2::new(x as f32, y as f32)).collect();
        let area = sim::map::signed_area(&outline).abs();
        if area < 20.0 {
            continue;
        }
        m.lots.push(Lot { outline, storeys: p.storeys.unwrap_or(0.0), year_built: p.year_built.unwrap_or(0), residential: p.residential && area < 20_000.0 });
        rep.lots += 1;
        rep.residential_lots += (p.residential && area < 20_000.0) as usize;
    }
    for li in 0..m.lots.len() {
        let lot = &m.lots[li];
        if lot.storeys <= 0.0 {
            continue;
        }
        let main = (0..m.buildings.len())
            .filter(|&bi| !matches!(m.buildings[bi].kind, BuildingKind::Shed | BuildingKind::Garage))
            .filter(|&bi| inside(centroid(&m.buildings[bi].footprint), &lot.outline))
            .max_by(|&a, &b| sim::map::signed_area(&m.buildings[a].footprint).abs().total_cmp(&sim::map::signed_area(&m.buildings[b].footprint).abs()));
        if let Some(bi) = main {
            if !height_tagged.get(bi).copied().unwrap_or(false) {
                m.buildings[bi].height = (lot.storeys * 3.0 + 1.0).clamp(2.5, 60.0);
                m.buildings[bi].storeys = lot.storeys.round().clamp(1.0, 60.0) as u8;
                rep.storeys_applied += 1;
            }
        }
    }
}

/// Run the detection and add what it found. Returns the class map (the fill reads hedges off it) and the
/// crown radius of every tree it added, for the tree records.
pub fn apply_aerial(m: &mut MapData, a: &Aerial, fine: Option<&Aerial>, rep: &mut RealReport) -> (ClassMap, Vec<(Vec2, f32, f32)>) {
    let mut d = detect::detect(a, m);
    // The 15 cm photo: its outlines win where both photos see the same thing; NAIP keeps what only it sees (a
    // pool uncovered in summer); its outbuildings join NAIP's.
    if let Some(f) = fine {
        let fd = crate::detect_fine::detect(f, m);
        rep.fine_objects = fd.objects.len();
        rep.fine_shift_m = Some(fd.shift_m);
        rep.fine_date = f.date.clone();
        let naip = std::mem::take(&mut d.objects);
        d.objects = crate::detect_fine::merge(naip, fd.objects);
        for (o, _garage) in fd.outbuildings {
            let c = centroid(&o);
            if !d.sheds.iter().any(|s| inside(c, s) || s.iter().any(|q| inside(*q, &o))) {
                d.sheds.push(o);
            }
        }
    }
    rep.aerial_date = a.date.clone();
    rep.aerial_m_per_px = a.m_per_px();
    rep.aerial_shift_m = d.classes.shift_m;
    // Paving the photo called a patio because it does not touch the road's pixels can still run out to the street
    // (a gap of kerb, sidewalk or verge between): a big piece reaching within 3 m of a road's edge is a driveway.
    for o in d.objects.iter_mut() {
        if o.kind == YardKind::Patio && sim::map::signed_area(&o.outline).abs() >= 15.0 {
            let near_road = m.roads.iter().chain(&m.alleys).any(|w| o.outline.iter().any(|p| sim::map::dist_to_way(*p, w) <= w.width * 0.5 + w.verge_m + w.walk_m + 3.0));
            if near_road {
                o.kind = YardKind::Driveway;
            }
        }
    }
    for o in d.objects {
        let c = centroid(&o.outline);
        // OSM already has it (a mapped pool): keep the mapped one.
        if m.yard_objects.iter().any(|y| y.kind == o.kind && (inside(c, &y.outline) || inside(centroid(&y.outline), &o.outline))) {
            continue;
        }
        if matches!(o.kind, YardKind::Pool | YardKind::HotTub) {
            if inside(m.spawn, &o.outline) {
                continue;
            }
            m.areas.push(Area { kind: AreaKind::Water, polygon: o.outline.clone() });
        }
        match o.kind {
            YardKind::Pool => rep.pools += 1,
            YardKind::HotTub => rep.hot_tubs += 1,
            YardKind::Patio => rep.patios += 1,
            YardKind::Driveway => rep.driveways += 1,
            YardKind::Deck => rep.decks += 1,
            YardKind::RaisedBed => rep.raised_beds += 1,
            YardKind::GardenBed => rep.garden_beds += 1,
            YardKind::Trampoline => rep.trampolines += 1,
            YardKind::Greenhouse => rep.greenhouses += 1,
            YardKind::Car => rep.cars += 1,
            YardKind::PlaySet => rep.play_sets += 1,
            YardKind::Woodpile => rep.woodpiles += 1,
            _ => {}
        }
        m.yard_objects.push(o);
    }
    for s in d.sheds {
        let c = centroid(&s);
        let clash = m.buildings.iter().any(|b| inside(c, &b.footprint) || s.iter().any(|q| inside(*q, &b.footprint)) || b.footprint.iter().any(|q| inside(*q, &s)));
        if clash || inside(m.spawn, &s) {
            continue;
        }
        let area = sim::map::signed_area(&s).abs();
        let (kind, h) = if area >= 18.0 { (BuildingKind::Garage, 3.0) } else { (BuildingKind::Shed, 2.4) };
        m.buildings.push(Building::new(kind, s, h));
        rep.sheds += 1;
    }
    let mut crowns = Vec::new();
    let existing: Vec<Vec2> = m.props.iter().filter(|p| p.kind == PropKind::Tree).map(|p| p.pos).collect();
    for (p, r) in d.trees {
        if existing.iter().any(|q| (q.x - p.x).hypot(q.y - p.y) < 2.5) {
            continue;
        }
        if m.buildings.iter().any(|b| inside(p, &b.footprint)) || m.areas.iter().any(|ar| ar.kind == AreaKind::Water && inside(p, &ar.polygon)) {
            continue;
        }
        m.props.push(Prop { kind: PropKind::Tree, pos: p });
        crowns.push((p, r, 0.0));
        rep.trees += 1;
    }
    (d.classes, crowns)
}

/// What the LiDAR shows, put where it is (after the lot lines and the photo, before the fill): every building the
/// cloud covers gets its measured roof (shape, eave, ridge, ridge direction) and, where the assessor gave none,
/// storeys from the eave; trees get their measured height, and trees the photo missed are added; fence and hedge
/// lines are added (snapped onto a lot line they run along, within 2.5 m and 15 degrees), so the fill fences only what LiDAR does not show; a
/// "shed" the photo found that has no height is dropped. `crowns` (from the photo) gain the heights. Returns the
/// LiDAR grids for the fill's fence evidence.
pub fn apply_lidar(m: &mut MapData, cloud: &crate::lidar::Cloud, height_tagged: &[bool], crowns: &mut Vec<(Vec2, f32, f32)>, rep: &mut RealReport) -> crate::lidar::Grids {
    use crate::lidar::{self, RoofShape as L};
    use sim::map::{Fence, FenceMaterial, RoofShape, Source};
    let mut cloud = cloud.clone();
    let g0 = lidar::Grids::new(&cloud);
    let houses: Vec<&[Vec2]> = m.buildings.iter().filter(|b| !matches!(b.kind, BuildingKind::Shed)).map(|b| b.footprint.as_slice()).collect();
    let shift = lidar::registration(&g0, &houses, 3.0);
    cloud.translate(Vec2::new(-shift.x, -shift.y));
    rep.lidar_shift_m = (shift.x, shift.y);
    let g = lidar::Grids::new(&cloud);
    // Sheds the photo found: a real one stands up from the ground; one that does not was paving or a shadow.
    let mut drop = vec![false; m.buildings.len()];
    for (bi, b) in m.buildings.iter().enumerate() {
        if matches!(b.kind, BuildingKind::Shed | BuildingKind::Garage) && signed_area_abs(&b.footprint) < 45.0 {
            if let Some((_, med, _)) = lidar::height_stats(&g, &b.footprint) {
                if med < 0.6 && !height_tagged.get(bi).copied().unwrap_or(false) && bi >= height_tagged.len() {
                    drop[bi] = true;
                }
            }
        }
    }
    // Only buildings added after the OSM import (the photo's sheds) can be dropped: their index is past `height_tagged`.
    let keep: Vec<bool> = drop.iter().map(|d| !d).collect();
    rep.lidar_flat_sheds_dropped = drop.iter().filter(|d| **d).count();
    if rep.lidar_flat_sheds_dropped > 0 {
        let mut k = keep.iter();
        m.buildings.retain(|_| *k.next().unwrap());
    }
    let lot_storeys: Vec<f32> = m.buildings.iter().map(|b| {
        let c = centroid(&b.footprint);
        m.lots.iter().find(|l| inside(c, &l.outline)).map_or(0.0, |l| l.storeys)
    }).collect();
    for (bi, b) in m.buildings.iter_mut().enumerate() {
        let Some(fit) = lidar::roof_of(&cloud, &g, &b.footprint) else { continue };
        if fit.points < 20 || fit.mask_cover < 0.4 || !(fit.ridge_m > 1.5 && fit.ridge_m < 80.0) {
            continue;
        }
        rep.lidar_roofs += 1;
        let shape = match fit.shape {
            L::Flat => RoofShape::Flat,
            L::Gabled => RoofShape::Gabled,
            L::Hipped | L::Complex => RoofShape::Hipped,
            L::Skillion => RoofShape::Skillion,
        };
        let name = match fit.shape {
            L::Flat => "flat",
            L::Gabled => "gabled",
            L::Hipped => "hipped",
            L::Complex => "complex",
            L::Skillion => "skillion",
        };
        match rep.lidar_shapes.iter_mut().find(|(n, _)| *n == name) {
            Some(e) => e.1 += 1,
            None => rep.lidar_shapes.push((name, 1)),
        }
        let eave = fit.eave_m.clamp(1.8, 60.0);
        if shape == RoofShape::Flat || fit.ridge_m - eave < 0.3 {
            b.roof.shape = RoofShape::Flat;
            b.height = fit.ridge_m.clamp(1.8, 80.0);
            b.roof.rise_m = 0.0;
        } else {
            b.roof.shape = shape;
            b.height = eave;
            b.roof.rise_m = (fit.ridge_m - eave).clamp(0.3, 12.0);
            if let Some(d) = fit.ridge_dir {
                b.roof.ridge_dir = d;
            }
        }
        b.roof.source = Source::Lidar;
        if lot_storeys.get(bi).copied().unwrap_or(0.0) <= 0.0 && !matches!(b.kind, BuildingKind::Shed | BuildingKind::Garage) {
            b.storeys = fit.storeys;
            rep.lidar_storeys += 1;
        }
    }
    // Trees: measured heights for the trees there are, and the trees the photo missed.
    let fps: Vec<&[Vec2]> = m.buildings.iter().map(|b| b.footprint.as_slice()).collect();
    let tops = lidar::trees(&g, &fps);
    let mut existing: Vec<(usize, Vec2)> = m.props.iter().enumerate().filter(|(_, p)| p.kind == PropKind::Tree).map(|(i, p)| (i, p.pos)).collect();
    existing.sort_by_key(|e| e.0);
    // A photographed crown's centre can sit a few metres off the LiDAR top (leaf-on against leaf-off, a lean): match
    // within most of the photo's crown radius.
    let reach = |q: Vec2| crowns.iter().find(|c| (c.0.x - q.x).abs() < 0.01 && (c.0.y - q.y).abs() < 0.01).map_or(2.5, |c| (c.1 * 0.75).max(2.5));
    let reach_of: Vec<f32> = existing.iter().map(|(_, q)| reach(*q)).collect();
    for t in &tops {
        let near = existing.iter().enumerate().filter(|(k, (_, q))| (q.x - t.pos.x).hypot(q.y - t.pos.y) < reach_of.get(*k).copied().unwrap_or(2.5)).map(|(_, e)| e).min_by(|a, b| {
            let d = |q: Vec2| (q.x - t.pos.x).hypot(q.y - t.pos.y);
            d(a.1).total_cmp(&d(b.1))
        });
        match near {
            Some(&(_, q)) => {
                match crowns.iter_mut().find(|c| (c.0.x - q.x).abs() < 0.01 && (c.0.y - q.y).abs() < 0.01) {
                    Some(c) => c.2 = t.height_m,
                    None => crowns.push((q, t.crown_radius_m, t.height_m)),
                }
                rep.lidar_tree_heights += 1;
            }
            None => {
                let blocked = m.buildings.iter().any(|b| inside(t.pos, &b.footprint))
                    || m.areas.iter().any(|a| a.kind == AreaKind::Water && inside(t.pos, &a.polygon))
                    || (m.spawn.x - t.pos.x).hypot(m.spawn.y - t.pos.y) < 1.0;
                if blocked || t.height_m < 3.0 {
                    continue;
                }
                m.props.push(Prop { kind: PropKind::Tree, pos: t.pos });
                existing.push((m.props.len() - 1, t.pos));
                crowns.push((t.pos, t.crown_radius_m, t.height_m));
                rep.lidar_trees_added += 1;
                rep.trees += 1;
            }
        }
    }
    // Fences and hedges, snapped onto a lot line they run along (within 1.5 m and 15 degrees).
    let fps: Vec<&[Vec2]> = m.buildings.iter().map(|b| b.footprint.as_slice()).collect();
    let lines = lidar::fences(&cloud, &g, &fps);
    let lot_edges: Vec<(Vec2, Vec2)> = m.lots.iter().flat_map(|l| (0..l.outline.len()).map(move |i| (l.outline[i], l.outline[(i + 1) % l.outline.len()]))).collect();
    for fl in lines {
        if fl.points.len() < 2 || fl.length() < 2.0 {
            continue;
        }
        let (mut a, mut b) = (fl.points[0], fl.points[fl.points.len() - 1]);
        let on_lot = lot_edges.iter().find(|(p, q)| along_line(a, b, *p, *q)).copied();
        if let Some((p, q)) = on_lot {
            a = project(a, p, q);
            b = project(b, p, q);
        }
        // A hedge off every lot line is mostly a shrub row along a wall or a false line under canopy: kept only on a
        // lot line (where there are lots). A fence is kept where it was measured (pool and yard fences need no lot line).
        if fl.hedge && on_lot.is_none() && !lot_edges.is_empty() {
            continue;
        }
        let inb = |v: Vec2| v.x >= 0.0 && v.y >= 0.0 && v.x <= m.width && v.y <= m.height;
        if !inb(a) || !inb(b) || (b.x - a.x).hypot(b.y - a.y) < 1.5 {
            continue;
        }
        // Already fenced (OSM): skip.
        if m.fences.iter().any(|f| f.points.windows(2).any(|w| along_line(a, b, w[0], w[1]))) {
            continue;
        }
        if m.buildings.iter().any(|bd| crosses(a, b, &bd.footprint)) {
            continue;
        }
        let h = fl.height_m.clamp(0.6, 2.6);
        if fl.hedge {
            let mut f = Fence::of(vec![a, b], h.max(1.0), FenceMaterial::Hedge);
            f.top_width_cm = 0.0;
            m.fences.push(f);
            // Hedge sections are what gets drawn.
            let n = ((b.x - a.x).hypot(b.y - a.y) / 1.8).ceil().max(1.0) as usize;
            for k in 0..n {
                let t = (k as f32 + 0.5) / n as f32;
                m.props.push(Prop { kind: PropKind::Hedge, pos: Vec2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t) });
            }
            rep.lidar_hedges += 1;
        } else {
            m.fences.push(Fence::of(vec![a, b], h, FenceMaterial::Wood));
            rep.lidar_fences += 1;
            rep.lidar_fence_m += (b.x - a.x).hypot(b.y - a.y);
        }
    }
    g
}

fn signed_area_abs(p: &[Vec2]) -> f32 {
    sim::map::signed_area(p).abs()
}

fn dist_seg(p: Vec2, a: Vec2, b: Vec2) -> f32 {
    sim::map::dist_seg(p, a, b)
}

fn project(v: Vec2, p: Vec2, q: Vec2) -> Vec2 {
    let (dx, dy) = (q.x - p.x, q.y - p.y);
    let l2 = (dx * dx + dy * dy).max(1e-9);
    let t = (((v.x - p.x) * dx + (v.y - p.y) * dy) / l2).clamp(0.0, 1.0);
    Vec2::new(p.x + dx * t, p.y + dy * t)
}

/// Whether segment a-b runs along p-q: both ends within 2.5 m of it (parcel lines are often that far off) and within
/// 15 degrees of its direction.
fn along_line(a: Vec2, b: Vec2, p: Vec2, q: Vec2) -> bool {
    let (ux, uy) = (b.x - a.x, b.y - a.y);
    let (vx, vy) = (q.x - p.x, q.y - p.y);
    let (lu, lv) = (ux.hypot(uy), vx.hypot(vy));
    if lu < 1e-3 || lv < 1e-3 {
        return false;
    }
    let cos = ((ux * vx + uy * vy) / (lu * lv)).abs();
    cos > 0.966 && dist_seg(a, p, q) < 2.5 && dist_seg(b, p, q) < 2.5
}

/// Whether segment a-b passes through the polygon (a sample of it is inside).
fn crosses(a: Vec2, b: Vec2, poly: &[Vec2]) -> bool {
    (1..10).any(|k| {
        let t = k as f32 / 10.0;
        inside(Vec2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t), poly)
    })
}

// ------------------------------------------------------------------------------------------------ rows into units

/// Clip `poly` to the half-plane `dot(p, n) <= d` (Sutherland-Hodgman, one edge).
fn clip_half(poly: &[Vec2], n: Vec2, d: f32) -> Vec<Vec2> {
    let side = |p: Vec2| p.x * n.x + p.y * n.y - d;
    let mut out = Vec::with_capacity(poly.len() + 2);
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
        let (sa, sb) = (side(a), side(b));
        if sa <= 0.0 {
            out.push(a);
        }
        if (sa <= 0.0) != (sb <= 0.0) {
            let t = sa / (sa - sb);
            out.push(Vec2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t));
        }
    }
    out
}

/// The direction of the longest edge of a footprint (a row's long axis), unit length.
fn long_axis(f: &[Vec2]) -> Vec2 {
    let mut best = (0.0f32, Vec2::new(1.0, 0.0));
    for i in 0..f.len() {
        let (a, b) = (f[i], f[(i + 1) % f.len()]);
        let l = (b.x - a.x).hypot(b.y - a.y);
        if l > best.0 {
            best = (l, Vec2::new((b.x - a.x) / l, (b.y - a.y) / l));
        }
    }
    best.1
}

/// How many buildings [`split_rows`] made from rows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SplitReport {
    pub rows_by_lots: usize,
    pub rows_by_length: usize,
    pub units: usize,
    pub houses_from_other: usize,
}

const ROW_UNIT_M: f32 = 7.0;

/// Townhouse rows that OSM maps as one footprint become one building per home:
/// * along the real lot lines where the row stands on several homes' lots (county parcels draw a lot per unit);
/// * else, for a long low row of homes inside one common lot (a condo common), every ~7 m along its length.
///
/// A large untyped building alone on a home's lot is that home ([`BuildingKind::House`]). The first piece keeps the
/// building's index (stores and the height flags refer to buildings by index); the others are appended, and
/// `tagged` (OSM height tags per building) grows with them.
pub fn split_rows(m: &mut MapData, tagged: &mut Vec<bool>) -> SplitReport {
    let mut rep = SplitReport::default();
    let homes: Vec<Vec<Vec2>> = m.lots.iter().filter(|l| l.residential).map(|l| l.outline.clone()).collect();
    if homes.is_empty() {
        return rep;
    }
    let n0 = m.buildings.len();
    for bi in 0..n0 {
        let b = m.buildings[bi].clone();
        if !matches!(b.kind, BuildingKind::House | BuildingKind::Terrace | BuildingKind::Apartments | BuildingKind::Other) || b.height > 14.0 {
            continue;
        }
        let area = sim::map::signed_area(&b.footprint).abs();
        if area < 60.0 {
            continue;
        }
        // 1. Along lot lines: sample the footprint every 0.5 m, note which home lot each sample is in, and cut across
        //    the row's long axis midway between neighbouring lots' samples (lots of any shape: townhouse lots are
        //    often L-shaped round a garage).
        let mut pieces: Vec<Vec<Vec2>> = Vec::new();
        let ax = long_axis(&b.footprint);
        let along = |v: Vec2| v.x * ax.x + v.y * ax.y;
        let (flo, fhi) = sim::map::bbox(&b.footprint);
        let near: Vec<usize> = (0..homes.len())
            .filter(|&li| {
                let (lo, hi) = sim::map::bbox(&homes[li]);
                !(lo.x > fhi.x || flo.x > hi.x || lo.y > fhi.y || flo.y > hi.y)
            })
            .collect();
        // Per lot: (samples, min along, max along).
        let mut per: Vec<(usize, f32, f32)> = vec![(0, f32::MAX, f32::MIN); near.len()];
        let mut total = 0usize;
        let mut y = flo.y + 0.25;
        while y < fhi.y {
            let mut x = flo.x + 0.25;
            while x < fhi.x {
                let q = Vec2::new(x, y);
                if inside(q, &b.footprint) {
                    total += 1;
                    if let Some(k) = near.iter().position(|&li| inside(q, &homes[li])) {
                        let a = along(q);
                        per[k] = (per[k].0 + 1, per[k].1.min(a), per[k].2.max(a));
                    }
                }
                x += 0.5;
            }
            y += 0.5;
        }
        let mut spans: Vec<(f32, f32)> = per.iter().filter(|p| p.0 as f32 * 0.25 >= 15.0).map(|p| (p.1, p.2)).collect();
        spans.sort_by(|a, b| a.0.total_cmp(&b.0));
        let in_lots: usize = per.iter().filter(|p| p.0 as f32 * 0.25 >= 15.0).map(|p| p.0).sum();
        if spans.len() >= 2 && in_lots as f32 >= 0.8 * total as f32 {
            let cuts: Vec<f32> = spans.windows(2).map(|w| (w[0].1 + w[1].0) / 2.0).collect();
            let (l0, l1) = b.footprint.iter().fold((f32::MAX, f32::MIN), |(a, z), &p| (a.min(along(p)), z.max(along(p))));
            let mut edges = vec![l0 - 1.0];
            edges.extend(cuts);
            edges.push(l1 + 1.0);
            let neg = Vec2::new(-ax.x, -ax.y);
            for w in edges.windows(2) {
                let p = clip_half(&clip_half(&b.footprint, ax, w[1]), neg, -w[0]);
                if p.len() >= 3 && sim::map::signed_area(&p).abs() >= 10.0 {
                    pieces.push(p);
                }
            }
        }
        let by_lots = pieces.len() >= 2;
        if by_lots {
            rep.rows_by_lots += 1;
        } else {
            pieces.clear();
            // 2. By length: a long, narrow, low row of homes inside one home lot (a common).
            let c = centroid(&b.footprint);
            let in_home = homes.iter().any(|l| inside(c, l));
            let ax = long_axis(&b.footprint);
            let perp = Vec2::new(-ax.y, ax.x);
            let along = |v: Vec2, d: Vec2| v.x * d.x + v.y * d.y;
            let (l0, l1) = b.footprint.iter().fold((f32::MAX, f32::MIN), |(a, z), &p| (a.min(along(p, ax)), z.max(along(p, ax))));
            let (w0, w1) = b.footprint.iter().fold((f32::MAX, f32::MIN), |(a, z), &p| (a.min(along(p, perp)), z.max(along(p, perp))));
            let (len, wid) = (l1 - l0, w1 - w0);
            let row_kind = matches!(b.kind, BuildingKind::Other | BuildingKind::Apartments | BuildingKind::Terrace);
            if in_home && row_kind && len >= 18.0 && len >= 1.8 * wid && wid <= 14.0 {
                let k = (len / ROW_UNIT_M).round().max(2.0) as usize;
                let neg = Vec2::new(-ax.x, -ax.y);
                for i in 0..k {
                    let (a, z) = (l0 + len * i as f32 / k as f32, l0 + len * (i + 1) as f32 / k as f32);
                    let p = clip_half(&clip_half(&b.footprint, ax, z), neg, -a);
                    if p.len() >= 3 && sim::map::signed_area(&p).abs() >= 10.0 {
                        pieces.push(p);
                    }
                }
                if pieces.len() >= 2 {
                    rep.rows_by_length += 1;
                } else {
                    pieces.clear();
                }
            }
        }
        if pieces.len() < 2 {
            continue;
        }
        rep.units += pieces.len();
        for (i, p) in pieces.into_iter().enumerate() {
            let mut u = b.clone();
            u.footprint = p;
            u.kind = BuildingKind::Terrace;
            if i == 0 {
                m.buildings[bi] = u;
            } else {
                m.buildings.push(u);
                tagged.push(tagged.get(bi).copied().unwrap_or(false));
            }
        }
    }
    // 3. A large untyped building alone on a home's lot is that home.
    for lot in &homes {
        let on: Vec<usize> = (0..m.buildings.len())
            .filter(|&bi| !matches!(m.buildings[bi].kind, BuildingKind::Shed | BuildingKind::Garage))
            .filter(|&bi| inside(centroid(&m.buildings[bi].footprint), lot))
            .collect();
        if let [bi] = on[..] {
            let b = &mut m.buildings[bi];
            if b.kind == BuildingKind::Other && b.height <= 12.0 && sim::map::signed_area(&b.footprint).abs() < 700.0 {
                b.kind = BuildingKind::House;
                b.wall = BuildingKind::House.default_wall();
                rep.houses_from_other += 1;
            }
        }
    }
    rep
}

#[cfg(test)]
mod split_tests {
    use super::*;

    fn rect(x0: f32, y0: f32, x1: f32, y1: f32) -> Vec<Vec2> {
        vec![Vec2::new(x0, y0), Vec2::new(x1, y0), Vec2::new(x1, y1), Vec2::new(x0, y1)]
    }

    fn lot(outline: Vec<Vec2>) -> Lot {
        Lot { outline, storeys: 0.0, year_built: 0, residential: true }
    }

    #[test]
    fn a_row_on_four_unit_lots_becomes_four_homes() {
        let mut m = sim::map::test_map();
        m.buildings.clear();
        m.lots = (0..4).map(|i| lot(rect(10.0 + 8.0 * i as f32, 0.0, 18.0 + 8.0 * i as f32, 30.0))).collect();
        m.buildings.push(Building::new(BuildingKind::Other, rect(11.0, 5.0, 41.0, 15.0), 7.0));
        let mut tagged = vec![false];
        let r = split_rows(&mut m, &mut tagged);
        assert_eq!((r.rows_by_lots, r.units), (1, 4));
        assert_eq!(m.buildings.len(), 4);
        assert_eq!(tagged.len(), 4);
        assert!(m.buildings.iter().all(|b| b.kind == BuildingKind::Terrace && b.height == 7.0));
        let total: f32 = m.buildings.iter().map(|b| sim::map::signed_area(&b.footprint).abs()).sum();
        assert!((total - 300.0).abs() < 0.5, "the pieces cover the row: {total}");
    }

    #[test]
    fn a_row_on_l_shaped_unit_lots_is_cut_between_them() {
        // Three 10 m-wide lots, each L-shaped (a notch at the back), under one 30 x 10 m row.
        let mut m = sim::map::test_map();
        m.buildings.clear();
        m.lots = (0..3)
            .map(|i| {
                let x = 10.0 * i as f32;
                lot(vec![Vec2::new(x, 0.0), Vec2::new(x + 10.0, 0.0), Vec2::new(x + 10.0, 25.0), Vec2::new(x + 6.0, 25.0), Vec2::new(x + 6.0, 30.0), Vec2::new(x, 30.0)])
            })
            .collect();
        m.buildings.push(Building::new(BuildingKind::Other, rect(0.5, 5.0, 29.5, 15.0), 7.0));
        let mut tagged = vec![false];
        let r = split_rows(&mut m, &mut tagged);
        assert_eq!((r.rows_by_lots, r.units), (1, 3));
        for b in &m.buildings {
            let a = sim::map::signed_area(&b.footprint).abs();
            assert!((a - 96.67).abs() < 6.0, "about a third of the row each: {a}");
        }
    }

    #[test]
    fn a_long_row_in_a_common_is_cut_every_seven_metres_and_a_big_house_alone_stays_whole() {
        let mut m = sim::map::test_map();
        m.buildings.clear();
        m.lots = vec![lot(rect(0.0, 0.0, 100.0, 60.0)), lot(rect(120.0, 0.0, 160.0, 40.0))];
        m.buildings.push(Building::new(BuildingKind::Other, rect(10.0, 10.0, 52.0, 20.0), 7.0));
        m.buildings.push(Building::new(BuildingKind::Other, rect(125.0, 5.0, 145.0, 25.0), 7.0));
        let mut tagged = vec![false, false];
        let r = split_rows(&mut m, &mut tagged);
        assert_eq!((r.rows_by_length, r.units, r.houses_from_other), (1, 6, 1));
        assert_eq!(m.buildings[1].kind, BuildingKind::House, "the 400 m2 house keeps its index and is a house");
        assert_eq!(m.buildings.len(), 7);
    }
}
