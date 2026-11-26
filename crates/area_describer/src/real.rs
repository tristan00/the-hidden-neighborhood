//! Real data on top of the OSM import, before the fill: lot lines and assessor storeys from a parcel
//! service, and what an aerial photo shows in the yards (pools, paving, decks, beds, trampolines,
//! sheds the map lacks, tree crowns). Everything added here is placed where the data puts it; the fill
//! only adds what the data cannot show.

use crate::aerial::Aerial;
use crate::build::{clip_polygon_pub, Projection};
use crate::detect::{self, ClassMap};
use crate::parcels::Parcel;
use crate::scene::{Area, AreaKind, Building, BuildingKind, Lot, Scene, Prop, PropKind, Source, Vec2, YardKind};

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
pub fn apply_lots(m: &mut Scene, parcels: &[Parcel], proj: &Projection) {
    for p in parcels {
        let ring: Vec<(f64, f64)> = p.ring.iter().map(|&q| proj.project(q)).collect();
        let clipped = clip_polygon_pub(&ring, proj.size);
        if clipped.len() < 3 {
            continue;
        }
        let outline: Vec<Vec2> = clipped.iter().map(|&(x, y)| Vec2::new(x as f32, y as f32)).collect();
        let area = crate::scene::signed_area(&outline).abs();
        if area < 20.0 {
            continue;
        }
        m.lots.push(Lot { outline, storeys: p.storeys.unwrap_or(0.0), year_built: p.year_built.unwrap_or(0), residential: p.residential && area < 20_000.0, surveyed: true });
    }
    for li in 0..m.lots.len() {
        let lot = &m.lots[li];
        if lot.storeys <= 0.0 {
            continue;
        }
        let main = (0..m.buildings.len())
            .filter(|&bi| !matches!(m.buildings[bi].kind, BuildingKind::Shed | BuildingKind::Garage))
            .filter(|&bi| inside(centroid(&m.buildings[bi].footprint), &lot.outline))
            .max_by(|&a, &b| crate::scene::signed_area(&m.buildings[a].footprint).abs().total_cmp(&crate::scene::signed_area(&m.buildings[b].footprint).abs()));
        if let Some(bi) = main {
            if !m.buildings[bi].height_measured {
                m.buildings[bi].height = (lot.storeys * 3.0 + 1.0).clamp(2.5, 60.0);
                m.buildings[bi].storeys = lot.storeys.round().clamp(1.0, 60.0) as u8;
            }
        }
    }
}

/// Register the parcel lots (the first `n` lots) to the LiDAR: a county's parcels can sit a metre or two off the
/// footprints, the photo and the cloud (Livermore's were 1.75 m east), so every fence on a lot line lands beside the
/// real one. The shift that puts the most lot-line samples on fence-height returns (0.9-2.8 m, not roof) within 3 m
/// wins, if it clearly beats leaving them be. Returns the shift applied (metres east, north).
pub fn register_lots(m: &mut Scene, n: usize, cloud: &crate::lidar::Cloud) -> (f32, f32) {
    use crate::lidar;
    let n = n.min(m.lots.len());
    if n == 0 {
        return (0.0, 0.0);
    }
    let g = lidar::Grids::new(cloud);
    let houses: Vec<&[Vec2]> = m.buildings.iter().filter(|b| !matches!(b.kind, BuildingKind::Shed)).map(|b| b.footprint.as_slice()).collect();
    // A map point p is cloud point p + shift.
    let shift = lidar::registration(&g, &houses, 3.0);
    let mut samples: Vec<Vec2> = Vec::new();
    for l in &m.lots[..n] {
        for i in 0..l.outline.len() {
            let (a, b) = (l.outline[i], l.outline[(i + 1) % l.outline.len()]);
            let len = (b.x - a.x).hypot(b.y - a.y);
            let k = (len / 0.5).floor() as usize;
            for j in 0..k {
                let t = (j as f32 + 0.5) / k.max(1) as f32;
                let p = Vec2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t);
                if p.x < 1.0 || p.y < 1.0 || p.x > m.width - 1.0 || p.y > m.height - 1.0 {
                    continue;
                }
                if m.buildings.iter().any(|bd| crate::scene::point_in_polygon(p, &bd.footprint) || crate::scene::dist_to_boundary(&bd.footprint, p) < 1.0) {
                    continue;
                }
                samples.push(p);
            }
        }
    }
    if samples.len() < 200 {
        return (0.0, 0.0);
    }
    let score = |d: Vec2, quad: Option<(bool, bool)>| -> usize {
        samples
            .iter()
            .filter(|p| quad.is_none_or(|(e, nth)| (p.x >= m.width * 0.5) == e && (p.y >= m.height * 0.5) == nth))
            .filter(|p| match g.cell_of(p.x + shift.x + d.x, p.y + shift.y + d.y) {
                Some(c) => (0.9..2.8).contains(&g.ndsm[c]) && !g.building[c],
                None => false,
            })
            .count()
    };
    let search = |quad: Option<(bool, bool)>| -> (usize, usize, Vec2) {
        let s0 = score(Vec2::new(0.0, 0.0), quad);
        let mut best = (s0, Vec2::new(0.0, 0.0));
        for j in -12..=12 {
            for i in -12..=12 {
                let d = Vec2::new(i as f32 * 0.25, j as f32 * 0.25);
                let s = score(d, quad);
                if s > best.0 {
                    best = (s, d);
                }
            }
        }
        (s0, best.0, best.1)
    };
    let (s0, s, d) = search(None);
    if d.x.hypot(d.y) < 0.4 || (s as f32) < 1.25 * s0 as f32 || s < s0 + 20 {
        return (0.0, 0.0);
    }
    // A real offset of the parcel layer is the same everywhere: at least three quadrants on their own find it (within
    // 0.5 m). A shift only one part of the square likes is fences lining up by chance.
    let agree = [(false, false), (true, false), (false, true), (true, true)]
        .iter()
        .filter(|q| {
            let (_, _, dq) = search(Some(**q));
            (dq.x - d.x).hypot(dq.y - d.y) <= 0.5
        })
        .count();
    if agree < 3 {
        return (0.0, 0.0);
    }
    let (w, h) = (m.width, m.height);
    for l in &mut m.lots[..n] {
        for p in &mut l.outline {
            p.x = (p.x + d.x).clamp(0.01, w - 0.01);
            p.y = (p.y + d.y).clamp(0.01, h - 0.01);
        }
    }
    (d.x, d.y)
}

/// Run the detection and add what it found. Returns the class map (the fill reads hedges off it) and the
/// crown radius of every tree it added, for the tree records.
pub fn apply_aerial(m: &mut Scene, a: &Aerial, fine: Option<&Aerial>, tile_country: bool, ndsm: Option<&crate::models::Ndsm>) -> (ClassMap, Vec<(Vec2, f32, f32)>) {
    let mut d = detect::detect(a, m, ndsm);
    // Roof material where the photo sees the roof: clay tile is red-orange from above, shingle and slate are not. How
    // red tile reads depends on the photo (weathered tile in Livermore's NAIP is warm grey-beige; Fresno's is
    // orange, and its grey-brown concrete tile is warm too). So where tile is the local roof, the place's own roofs are
    // split in two by how much redder than green they are; when the two groups stand clearly apart (means 6+ apart)
    // the redder group is tile, else every warm roof is (Livermore: 25 wrong of 98, against 64 for a regional guess).
    let seen: Vec<f32> = d.roof_rgb.iter().flatten().filter(|(_, sh)| *sh >= 0.3).map(|(c, _)| c[0] as f32 - c[1] as f32).collect();
    let red_cut = two_groups_cut(&seen);
    for (bi, rc) in d.roof_rgb.iter().enumerate() {
        if let (Some((rgb, share)), Some(b)) = (rc, m.buildings.get_mut(bi)) {
            if *share >= 0.3 {
                let warm = detect::warm_roof(*rgb) && red_cut.is_none_or(|cut| rgb[0] as f32 - rgb[1] as f32 >= cut);
                b.roof.clay_tile = detect::terracotta(*rgb) || (tile_country && warm);
                b.roof.seen = true;
                // Green or blue standing seam (only on a building big enough for the photo to see it whole: on a
                // small roof, tree cover reads green).
                b.roof.metal = !b.roof.clay_tile && detect::metal_roof(*rgb) && signed_area_abs(&b.footprint) >= 80.0;
            }
        }
    }
    // The 15 cm photo: its outlines win where both photos see the same thing; NAIP keeps what only it sees (a
    // pool uncovered in summer); its outbuildings join NAIP's.
    if let Some(f) = fine {
        let fd = crate::detect_fine::detect(f, m);
        m.photo.fine_shift_m = Some(fd.shift_m);
        let naip = std::mem::take(&mut d.objects);
        d.objects = crate::detect_fine::merge(naip, fd.objects);
        for (o, _garage) in fd.outbuildings {
            let c = centroid(&o);
            if !d.sheds.iter().any(|s| inside(c, s) || s.iter().any(|q| inside(*q, &o))) {
                d.sheds.push(o);
            }
        }
    }
    m.photo.date = a.date.clone();
    m.photo.shift_m = d.classes.shift_m;
    // Paving the photo called a patio because it does not touch the road's pixels can still run out to the street
    // (a gap of kerb, sidewalk or verge between): a big piece reaching within 3 m of a road's edge is a driveway.
    for o in d.objects.iter_mut() {
        if o.kind == YardKind::Patio && crate::scene::signed_area(&o.outline).abs() >= 15.0 {
            let near_road = m.roads.iter().chain(&m.alleys).any(|w| o.outline.iter().any(|p| crate::scene::dist_to_way(*p, w) <= w.width * 0.5 + w.verge_m + w.walk_m + 3.0));
            if near_road {
                o.kind = YardKind::Driveway;
            }
        }
        // A drive is for a car: it reaches a road or alley (within a metre of its kerb, sidewalk and verge). Paving the
        // photo found touching a footpath or a railway is a patio or a path (Bern: 58 "driveways" against about 17).
        if o.kind == YardKind::Driveway {
            let reaches = m.roads.iter().chain(&m.alleys).any(|w| o.outline.iter().any(|p| crate::scene::dist_to_way(*p, w) <= w.width * 0.5 + w.verge_m + w.walk_m + 1.0));
            if !reaches {
                o.kind = YardKind::Patio;
            }
        }
    }
    for o in d.objects {
        let c = centroid(&o.outline);
        // An orchard's or vineyard's rows are not anyone's patio, bed or deck.
        if in_field(m, c) {
            continue;
        }
        // OSM already has it (a mapped pool): keep the mapped one.
        if m.yard_objects.iter().any(|y| y.kind == o.kind && (inside(c, &y.outline) || inside(centroid(&y.outline), &o.outline))) {
            continue;
        }
        if matches!(o.kind, YardKind::Pool | YardKind::HotTub) {
            m.areas.push(Area { kind: AreaKind::Water, polygon: o.outline.clone() });
        }
        m.yard_objects.push(o);
    }
    for s in d.sheds {
        let c = centroid(&s);
        if in_field(m, c) {
            continue;
        }
        let clash = m.buildings.iter().any(|b| inside(c, &b.footprint) || s.iter().any(|q| inside(*q, &b.footprint)) || b.footprint.iter().any(|q| inside(*q, &s)));
        if clash {
            continue;
        }
        let area = crate::scene::signed_area(&s).abs();
        let (kind, h) = if area >= 18.0 { (BuildingKind::Garage, 3.0) } else { (BuildingKind::Shed, 2.4) };
        let mut b = Building::new(kind, s, h);
        b.source = Source::Aerial;
        m.buildings.push(b);
    }
    // Big paved pieces the photo shows off home lots (car parks, yards, platforms): paved ground, not lawn (Atlanta's
    // 3,500 m2 church car park, Bordeaux's 2.4 ha platform).
    // With the ground model (`surface`), its paving is trusted in every lot too: paved stretches no driveway, patio
    // or pool already covers become paved ground at 1 m (a paved yard, a path, a terrace too big or irregular for an
    // object), as the model's lawn stays lawn.
    let model = crate::surface::surface_net().is_some();
    {
        let cm = &d.classes;
        let cell = if model { 1.0f32 } else { 2.0f32 };

        let (w, h) = ((m.width / cell).ceil() as usize, (m.height / cell).ceil() as usize);
        let mut mask = vec![false; w * h];
        let per = ((cell as f64 / cm.mpp).round() as usize).max(1);
        // Cells under a building (or, with the model, a paved or water yard object), rasterized once.
        let mut blocked = vec![false; w * h];
        let mut stamp = |poly: &[Vec2]| {
            let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
            for q in poly {
                x0 = x0.min(q.x);
                y0 = y0.min(q.y);
                x1 = x1.max(q.x);
                y1 = y1.max(q.y);
            }
            for j in ((y0 / cell).floor().max(0.0) as usize)..((y1 / cell).ceil().max(0.0) as usize).min(h) {
                for i in ((x0 / cell).floor().max(0.0) as usize)..((x1 / cell).ceil().max(0.0) as usize).min(w) {
                    if inside(Vec2::new((i as f32 + 0.5) * cell, (j as f32 + 0.5) * cell), poly) {
                        blocked[j * w + i] = true;
                    }
                }
            }
        };
        for b in &m.buildings {
            stamp(&b.footprint);
        }
        if model {
            for o in m.yard_objects.iter().filter(|o| matches!(o.kind, YardKind::Driveway | YardKind::Patio | YardKind::Pool | YardKind::HotTub | YardKind::Deck)) {
                stamp(&o.outline);
            }
        }
        for j in 0..h {
            for i in 0..w {
                let c = Vec2::new((i as f32 + 0.5) * cell, (j as f32 + 0.5) * cell);
                if blocked[j * w + i] || (!model && in_home_lot(m, c)) || in_field(m, c) {
                    continue;
                }
                let (mut n, mut paved) = (0, 0);
                let c0 = (i as f32 * cell / cm.mpp as f32) as usize;
                let r0 = ((cm.size as f32 - (j as f32 + 1.0) * cell) / cm.mpp as f32).max(0.0) as usize;
                for r in r0..(r0 + per).min(cm.h) {
                    for cc in c0..(c0 + per).min(cm.w) {
                        n += 1;
                        paved += (cm.px[r * cm.w + cc] == detect::Px::Paved) as usize;
                    }
                }
                mask[j * w + i] = n > 0 && paved as f32 >= if model { 0.5 } else { 0.7 } * n as f32;
            }
        }
        for r in mask_rects(&mask, w, h, cell, Vec2::new(0.0, 0.0), if model { 4.0 } else { 400.0 }) {
            let r: Vec<Vec2> = r.into_iter().map(|p| Vec2::new(p.x.clamp(0.01, m.width - 0.01), p.y.clamp(0.01, m.height - 0.01))).collect();
            m.areas.push(Area { kind: AreaKind::Paved, polygon: r });
        }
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
    }
    (d.classes, crowns)
}

/// What the LiDAR shows, put where it is (after the lot lines and the photo, before the fill): every building the
/// cloud covers gets its measured roof (shape, eave, ridge, ridge direction) and, where the assessor gave none,
/// storeys from the eave; trees get their measured height, and trees the photo missed are added; fence and hedge
/// lines are added (snapped onto a lot line they run along, within 2.5 m and 15 degrees), so the fill fences only what LiDAR does not show; a
/// "shed" the photo found that has no height is dropped. `crowns` (from the photo) gain the heights. Returns the
/// LiDAR grids for the fill's fence evidence.
pub fn apply_lidar(m: &mut Scene, cloud: &crate::lidar::Cloud, crowns: &mut Vec<(Vec2, f32, f32)>, classes: Option<&ClassMap>, country: crate::models::Country) -> crate::lidar::Grids {
    use crate::lidar::{self, RoofShape as L};
    use crate::scene::{Fence, FenceMaterial, RoofShape, Source};
    let mut cloud = cloud.clone();
    let g0 = lidar::Grids::new(&cloud);
    let houses: Vec<&[Vec2]> = m.buildings.iter().filter(|b| !matches!(b.kind, BuildingKind::Shed)).map(|b| b.footprint.as_slice()).collect();
    let shift = lidar::registration(&g0, &houses, 3.0);
    cloud.translate(Vec2::new(-shift.x, -shift.y));
    let g = lidar::Grids::new(&cloud);
    // Sheds the photo found: a real one stands up from the ground; one that does not was paving or a shadow.
    let mut drop = vec![false; m.buildings.len()];
    for (bi, b) in m.buildings.iter().enumerate() {
        if matches!(b.kind, BuildingKind::Shed | BuildingKind::Garage) && signed_area_abs(&b.footprint) < 45.0 {
            if let Some((_, med, _)) = lidar::height_stats(&g, &b.footprint) {
                if med < 0.6 && b.source == Source::Aerial {
                    drop[bi] = true;
                }
            }
        }
    }
    // Only the photo's sheds can be dropped.
    let keep: Vec<bool> = drop.iter().map(|d| !d).collect();
    if drop.iter().any(|d| *d) {
        let mut k = keep.iter();
        m.buildings.retain(|_| *k.next().unwrap());
    }
    let lot_storeys: Vec<f32> = m.buildings.iter().map(|b| {
        let c = centroid(&b.footprint);
        m.lots.iter().find(|l| inside(c, &l.outline)).map_or(0.0, |l| l.storeys)
    }).collect();
    // Measured eaves, given storeys once every roof is fitted (the place's own eaves set where one storey ends).
    let mut eaves: Vec<(usize, f32)> = Vec::new();
    // Per building, for the learned models below: the fit kept, the eave settled on, and whether the storeys are the
    // rules' (no register, no tag).
    let mut fits: Vec<Option<lidar::RoofFit>> = vec![None; m.buildings.len()];
    let mut used_eave = vec![f32::NAN; m.buildings.len()];
    let mut rule_storeys = vec![false; m.buildings.len()];
    for (bi, b) in m.buildings.iter_mut().enumerate() {
        // A roof the classifier put in vegetation leaves little building mask under the footprint; its fit still counts
        // when it has the shape of a house (a low eave, a modest rise), not of a canopy.
        let fit = lidar::roof_of(&cloud, &g, &b.footprint).filter(|fit| {
            let house_like = fit.points >= 40 && (2.2..7.5).contains(&fit.eave_m) && fit.ridge_m - fit.eave_m <= 4.0;
            fit.points >= 20 && (fit.mask_cover >= 0.4 || house_like) && fit.ridge_m > 1.5 && fit.ridge_m < 80.0
        });
        let Some(fit) = fit else {
            // No roof to fit (a sparse cloud, a roof under branches): the median height over the footprint still tells
            // one storey from two, where it is low enough not to be the canopy.
            let home = !matches!(b.kind, BuildingKind::Shed | BuildingKind::Garage);
            let tagged = b.height_measured;
            if home && !tagged && lot_storeys.get(bi).copied().unwrap_or(0.0) <= 0.0 {
                if let Some((_, med, _)) = lidar::height_stats(&g, &b.footprint) {
                    if (2.2..9.0).contains(&med) {
                        let storeys = if med < 5.5 { 1 } else { 2 };
                        b.storeys = storeys;
                        b.height = 2.9 * storeys as f32 + 0.3;
                        rule_storeys[bi] = true;
                    }
                }
            }
            continue;
        };
        let shape = match fit.shape {
            L::Flat => RoofShape::Flat,
            L::Gabled => RoofShape::Gabled,
            L::Hipped => RoofShape::Hipped,
            L::Complex => RoofShape::Complex,
            L::Skillion => RoofShape::Skillion,
        };
        let eave = match fit.wing_eave_m {
            // Rows (garages under the row's outline), and houses whose upper part is most of the roof: a one-storey
            // garage wing beside a two-storey core (Fresno). A porch in front of a house is a small share.
            Some(e) if e > fit.eave_m && (b.kind == BuildingKind::Terrace || (b.kind == BuildingKind::House && fit.wing_share >= 0.45)) => e,
            _ => fit.eave_m,
        }
        .clamp(1.8, 60.0);
        // A storey standing above a one-storey skirt or wing has walls: along much of the upper part's edge the
        // height jumps 1.2 m or more between neighbouring cells, which a sloped roof never does. Then the main eave is
        // the upper part's (Livermore's address block: a skirt round two-storey units, heights rising smoothly).
        let eave = match (matches!(b.kind, BuildingKind::House | BuildingKind::Terrace) && eave < 4.5).then(|| upper_core_eave(&g, &b.footprint, eave)).flatten() {
            Some(e) => e,
            None => eave,
        };
        if shape == RoofShape::Flat || fit.ridge_m - eave < 0.3 {
            b.roof.shape = RoofShape::Flat;
            b.height = fit.ridge_m.clamp(1.8, 80.0);
            b.height_measured = true;
            b.roof.rise_m = 0.0;
        } else {
            b.roof.shape = shape;
            b.height = eave;
            b.height_measured = true;
            b.roof.rise_m = (fit.ridge_m - eave).clamp(0.3, 12.0);
            if let Some(d) = fit.ridge_dir {
                b.roof.ridge_dir = d;
            }
        }
        b.roof.source = Source::Lidar;
        if lot_storeys.get(bi).copied().unwrap_or(0.0) <= 0.0 && !matches!(b.kind, BuildingKind::Shed | BuildingKind::Garage) {
            eaves.push((bi, eave));
            rule_storeys[bi] = true;
        }
        used_eave[bi] = eave;
        fits[bi] = Some(fit);
    }
    let home_eaves: Vec<f32> = eaves.iter().filter(|(bi, _)| matches!(m.buildings[*bi].kind, BuildingKind::House | BuildingKind::Terrace | BuildingKind::Apartments)).map(|(_, e)| *e).collect();
    let cut = lidar::storey_cut(&home_eaves);
    for (bi, e) in eaves {
        m.buildings[bi].storeys = lidar::storeys_from_eave_cut(e, cut);
    }
    apply_models(m, &cloud, &g, &fits, &used_eave, &rule_storeys, cut, country);
    // Trees: where the cloud covers, its tops are the tree list. A photographed crown sits up to ~5 m off its trunk
    // (lean, leaf-on against leaf-off), so each top takes the nearest photo crown within a lean-sized radius (for the
    // crown's look) and moves it onto the trunk with the measured height. A photo crown no top claimed is a second
    // piece of a crown a top already stands for (dropped), something low the photo took for a crown (a car, a shrub:
    // dropped), or a tree too young for the cloud (kept small when the photo is years newer).
    let fps: Vec<&[Vec2]> = m.buildings.iter().map(|b| b.footprint.as_slice()).collect();
    let tops = lidar::trees(&g, &fps);
    let photo_trees: Vec<usize> = (0..m.props.len()).filter(|&i| m.props[i].kind == PropKind::Tree).collect();
    let crown_of = |q: Vec2, crowns: &[(Vec2, f32, f32)]| crowns.iter().position(|c| (c.0.x - q.x).abs() < 0.01 && (c.0.y - q.y).abs() < 0.01);
    // Greedy nearest pairs, closest first.
    let mut pairs: Vec<(f32, usize, usize)> = Vec::new();
    for (ti, t) in tops.iter().enumerate() {
        for (k, &pi) in photo_trees.iter().enumerate() {
            let q = m.props[pi].pos;
            let d = (q.x - t.pos.x).hypot(q.y - t.pos.y);
            let r = crown_of(q, crowns).map_or(2.5, |c| crowns[c].1);
            if d <= (r * 0.75).max(5.0) {
                pairs.push((d, ti, k));
            }
        }
    }
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut top_taken = vec![false; tops.len()];
    let mut photo_match: Vec<Option<usize>> = vec![None; photo_trees.len()];
    for (_, ti, k) in pairs {
        if !top_taken[ti] && photo_match[k].is_none() {
            top_taken[ti] = true;
            photo_match[k] = Some(ti);
        }
    }
    let canopy_max = |p: Vec2, r: f32| -> f32 {
        let mut best = 0.0f32;
        let steps = (r / g.cell).ceil() as i32;
        for dj in -steps..=steps {
            for di in -steps..=steps {
                let q = Vec2::new(p.x + di as f32 * g.cell, p.y + dj as f32 * g.cell);
                if (q.x - p.x).hypot(q.y - p.y) > r {
                    continue;
                }
                if let Some(c) = g.cell_of(q.x, q.y) {
                    best = best.max(g.ndsm[c]);
                }
            }
        }
        best
    };
    let photo_year: u32 = m.photo.date.get(..4).and_then(|y| y.parse().ok()).unwrap_or(0);
    let photo_newer = cloud.year > 0 && photo_year >= cloud.year + 3;
    let mut drop_prop = vec![false; m.props.len()];
    for (k, &pi) in photo_trees.iter().enumerate() {
        let q = m.props[pi].pos;
        let ci = crown_of(q, crowns);
        match photo_match[k] {
            Some(ti) => {
                let t = &tops[ti];
                m.props[pi].pos = t.pos;
                match ci {
                    Some(c) => {
                        crowns[c].0 = t.pos;
                        crowns[c].1 = crowns[c].1.max(t.crown_radius_m);
                        crowns[c].2 = t.height_m;
                    }
                    None => crowns.push((t.pos, t.crown_radius_m, t.height_m)),
                }
            }
            None => {
                let r = ci.map_or(2.5, |c| crowns[c].1);
                // Part of a crown a top already stands for.
                let split = tops.iter().any(|t| (t.pos.x - q.x).hypot(t.pos.y - q.y) < t.crown_radius_m.max(5.0));
                let tall = canopy_max(q, (r * 0.6).max(1.0));
                if split {
                    drop_prop[pi] = true;
                } else if tall >= 4.0 {
                    if let Some(c) = ci {
                        crowns[c].2 = tall;
                    }
                } else if photo_newer && tall < 2.5 && g.density >= 1.0 {
                    // Planted since the flight: a young tree. Its 4 m is a guess, not a measurement: a negative
                    // crown height carries a guessed height (see `features`).
                    match ci {
                        Some(c) => {
                            crowns[c].1 = crowns[c].1.min(2.0);
                            crowns[c].2 = -4.0;
                        }
                        None => crowns.push((q, 2.0, -4.0)),
                    }
                } else if g.density >= 1.0 {
                    drop_prop[pi] = true;
                }
            }
        }
    }
    if drop_prop.iter().any(|d| *d) {
        let gone: Vec<Vec2> = (0..m.props.len()).filter(|&i| drop_prop[i]).map(|i| m.props[i].pos).collect();
        crowns.retain(|c| !gone.iter().any(|q| (c.0.x - q.x).abs() < 0.01 && (c.0.y - q.y).abs() < 0.01));
        let mut it = drop_prop.iter();
        m.props.retain(|_| !*it.next().unwrap());
        }
    for (ti, t) in tops.iter().enumerate() {
        if top_taken[ti] {
            continue;
        }
        let blocked = m.buildings.iter().any(|b| inside(t.pos, &b.footprint))
            || m.areas.iter().any(|a| a.kind == AreaKind::Water && inside(t.pos, &a.polygon));
        if blocked || t.height_m < 3.0 {
            continue;
        }
        m.props.push(Prop { kind: PropKind::Tree, pos: t.pos });
        crowns.push((t.pos, t.crown_radius_m, t.height_m));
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
        // A raster surface model (1 m cells, one surface point each) makes fence lines of hedges, crown edges and
        // steps in the ground: in Bordeaux 6 % of its lines were real. Only a point cloud measures fences.
        if cloud.raster {
            continue;
        }
        // Tree and vine rows in a field (and the outer row along its edge) look like fence lines to the detector.
        let mid = Vec2::new((a.x + b.x) * 0.5, (a.y + b.y) * 0.5);
        if in_field(m, mid) || m.areas.iter().any(|ar| ar.kind == AreaKind::Field && crate::scene::dist_to_boundary(&ar.polygon, mid) < 3.0) {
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
            m.fences.push(Fence { points: vec![a, b], height: h.max(1.0), material: FenceMaterial::Hedge, source: Source::Lidar });
        } else {
            m.fences.push(Fence { points: vec![a, b], height: h, material: FenceMaterial::Unknown, source: Source::Lidar });
        }
    }
    // What the photo took for a hot tub or a deck, checked against its height: a "hot tub" standing over 1.4 m is a
    // parked RV or car roof; a "deck" flat on the ground is paving or lawn, and one 1.4-2.5 m up is a car. Under
    // canopy (over 2.5 m) the cloud cannot tell, so it stays.
    if g.density >= 2.0 {
        m.yard_objects.retain(|y| {
            if y.source != Source::Aerial || !matches!(y.kind, YardKind::HotTub | YardKind::Deck) {
                return true;
            }
            let Some((_, med, _)) = lidar::height_stats(&g, &y.outline) else { return true };
            match y.kind {
                YardKind::HotTub => !(1.4..2.5).contains(&med),
                _ => !(med < 0.12 || (1.4..2.5).contains(&med)),
            }
        });
    }
    add_lidar_outbuildings(m, &g, classes, photo_newer);
    add_lidar_woods(m, &g);
    measure_mapped_fences(m, &g);
    measure_bridges(m, &g);
    g
}

/// What stands in the yards that no source outlined: flat roofs 1.8-4.5 m up of 4-40 m2 (sheds, patio covers,
/// carports; the cloud's roof cells) become sheds or garages, and level platforms 0.3-1.2 m up of 3-40 m2 against a
/// home's wall become decks. Not on ways, drives or water, and not where something is already. A cloud under 4
/// returns per square metre is too coarse for either. A round platform 0.7-1.6 m up where the photo shows water or a
/// dark cover is an above-ground pool, not a deck (Fresno, 286 Blosser: a 1 m ring in the 2021 cloud, water in the
/// 2022 and 2024 photos).
///
/// When the photo is `photo_newer` (3+ years after the flight), a platform 0.8 m or more up (taller than a raised bed)
/// whose inner cells the photo sees as lawn on 35 % or more is gone (boards hide the grass): Fresno's 2021 pool ring
/// is lawn by 2024.
fn add_lidar_outbuildings(m: &mut Scene, g: &crate::lidar::Grids, classes: Option<&ClassMap>, photo_newer: bool) {
    // A raster surface model has no returns per pulse to tell a shed roof or a deck from a trimmed crown or shrub.
    if g.density < 4.0 || g.raster {
        return;
    }
    let (w, h) = (g.w, g.h);
    let n = w * h;
    let mut in_building = vec![false; n];
    let mut near_home = vec![false; n];
    for b in &m.buildings {
        let cells = g.cells_in(&b.footprint, Vec2::new(0.0, 0.0));
        let home = matches!(b.kind, BuildingKind::House | BuildingKind::Terrace | BuildingKind::Apartments);
        for &c in &cells {
            in_building[c] = true;
        }
        if home {
            for &c in &cells {
                let (i, j) = ((c % w) as i64, (c / w) as i64);
                for dj in -3..=3i64 {
                    for di in -3..=3i64 {
                        let (x, y) = (i + di, j + dj);
                        if x >= 0 && y >= 0 && (x as usize) < w && (y as usize) < h {
                            near_home[y as usize * w + x as usize] = true;
                        }
                    }
                }
            }
        }
    }
    // Keep a cell clear of buildings by a cell.
    let mut by_building = in_building.clone();
    for c in 0..n {
        if in_building[c] {
            let (i, j) = (c % w, c / w);
            for (x, y) in [(i.wrapping_sub(1), j), (i + 1, j), (i, j.wrapping_sub(1)), (i, j + 1)] {
                if x < w && y < h {
                    by_building[y * w + x] = true;
                }
            }
        }
    }
    // Level: most of the 8 neighbours within 0.3 m (a sparse cloud leaves empty cells, and an edge has some off).
    let flat = |c: usize| -> bool {
        let (i, j) = ((c % w) as i64, (c / w) as i64);
        let z = g.ndsm[c];
        let mut level = 0;
        for dj in -1..=1i64 {
            for di in -1..=1i64 {
                let (x, y) = (i + di, j + dj);
                if (di, dj) == (0, 0) || x < 0 || y < 0 || x as usize >= w || y as usize >= h {
                    continue;
                }
                level += ((g.ndsm[y as usize * w + x as usize] - z).abs() <= 0.3) as usize;
            }
        }
        level >= 5
    };
    // A roof: every neighbour with returns within 0.25 m, and at least 5 of them (canopy and shrub tops are rough).
    let roof_flat = |c: usize| -> bool {
        let (i, j) = ((c % w) as i64, (c / w) as i64);
        let z = g.ndsm[c];
        let mut level = 0;
        for dj in -1..=1i64 {
            for di in -1..=1i64 {
                let (x, y) = (i + di, j + dj);
                if (di, dj) == (0, 0) || x < 0 || y < 0 || x as usize >= w || y as usize >= h {
                    continue;
                }
                let v = g.ndsm[y as usize * w + x as usize];
                if v < 0.1 {
                    continue;
                }
                if (v - z).abs() > 0.25 {
                    return false;
                }
                level += 1;
            }
        }
        level >= 5
    };
    let open = |p: Vec2| -> bool {
        p.x > 0.5
            && p.y > 0.5
            && p.x < m.width - 0.5
            && p.y < m.height - 0.5
            && !m.roads.iter().chain(&m.alleys).any(|wy| crate::scene::dist_to_way(p, wy) < wy.width * 0.5 + wy.verge_m + wy.walk_m + 0.5)
            && !m.yard_objects.iter().any(|y| matches!(y.kind, YardKind::Driveway | YardKind::Pool) && inside(p, &y.outline))
            && !m.areas.iter().any(|a| matches!(a.kind, AreaKind::Water | AreaKind::Field) && inside(p, &a.polygon))
    };
    // 1 = shed-like, 2 = deck-like.
    let mut kind = vec![0u8; n];
    for c in 0..n {
        if by_building[c] {
            continue;
        }
        let z = g.ndsm[c];
        let k = if (1.8..4.5).contains(&z) && (g.building[c] || roof_flat(c)) {
            1
        } else if (0.3..1.2).contains(&z) && !g.building[c] && flat(c) {
            2
        } else {
            0
        };
        if k > 0 && open(g.centre(c)) {
            kind[c] = k;
        }
    }
    let mut seen = vec![false; n];
    let mut sheds = Vec::new();
    let mut decks = Vec::new();
    for c0 in 0..n {
        if kind[c0] == 0 || seen[c0] {
            continue;
        }
        let k = kind[c0];
        let mut comp = vec![c0];
        seen[c0] = true;
        let mut q = 0;
        while q < comp.len() {
            let c = comp[q];
            q += 1;
            let (i, j) = ((c % w) as i64, (c / w) as i64);
            for (di, dj) in [(-1i64, 0i64), (1, 0), (0, -1), (0, 1)] {
                let (x, y) = (i + di, j + dj);
                if x < 0 || y < 0 || x as usize >= w || y as usize >= h {
                    continue;
                }
                let d = y as usize * w + x as usize;
                if !seen[d] && kind[d] == k {
                    seen[d] = true;
                    comp.push(d);
                }
            }
        }
        let area = comp.len() as f32 * g.cell * g.cell;
        match k {
            1 if (4.0..=40.0).contains(&area) => sheds.push(comp),
            2 if (2.5..=40.0).contains(&area) && comp.iter().any(|&c| near_home[c]) => decks.push(comp),
            _ => {}
        }
    }
    // An oriented rectangle round a component's cells (principal axis), and its median height.
    let rect = |comp: &[usize]| -> (Vec<Vec2>, f32) {
        let pts: Vec<Vec2> = comp.iter().map(|&c| g.centre(c)).collect();
        let k = pts.len() as f32;
        let (mx, my) = (pts.iter().map(|p| p.x).sum::<f32>() / k, pts.iter().map(|p| p.y).sum::<f32>() / k);
        let (mut sxx, mut syy, mut sxy) = (0.0f32, 0.0f32, 0.0f32);
        for p in &pts {
            sxx += (p.x - mx) * (p.x - mx);
            syy += (p.y - my) * (p.y - my);
            sxy += (p.x - mx) * (p.y - my);
        }
        let a = 0.5 * (2.0 * sxy).atan2(sxx - syy);
        let (u, v) = (Vec2::new(a.cos(), a.sin()), Vec2::new(-a.sin(), a.cos()));
        let (mut u0, mut u1, mut v0, mut v1) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
        for p in &pts {
            let (pu, pv) = ((p.x - mx) * u.x + (p.y - my) * u.y, (p.x - mx) * v.x + (p.y - my) * v.y);
            u0 = u0.min(pu);
            u1 = u1.max(pu);
            v0 = v0.min(pv);
            v1 = v1.max(pv);
        }
        let hc = g.cell * 0.5;
        let (u0, u1, v0, v1) = (u0 - hc, u1 + hc, v0 - hc, v1 + hc);
        let at = |a: f32, b: f32| Vec2::new(mx + u.x * a + v.x * b, my + u.y * a + v.y * b);
        let mut hs: Vec<f32> = comp.iter().map(|&c| g.ndsm[c]).collect();
        hs.sort_by(|a, b| a.total_cmp(b));
        (vec![at(u0, v0), at(u1, v0), at(u1, v1), at(u0, v1)], hs[hs.len() / 2])
    };
    let inb = |p: &Vec2| p.x >= 0.0 && p.y >= 0.0 && p.x <= m.width && p.y <= m.height;
    for comp in sheds {
        let (poly, z) = rect(&comp);
        let c = centroid(&poly);
        if !poly.iter().all(inb) || m.buildings.iter().any(|b| inside(c, &b.footprint) || b.footprint.iter().any(|q| inside(*q, &poly))) || share_on_buildings(m, &poly) > 0.25
            // Wagons on a siding are flat 3 m roofs too (Duesseldorf's Eller yard): nothing within 4 m of a track.
            || m.railways.iter().any(|w| crate::scene::dist_to_way(c, w) <= w.width * 0.5 + 4.0) {
            continue;
        }
        let area = crate::scene::signed_area(&poly).abs();
        // A clipped hedge is flat on top too, but long and thin.
        let (s0, s1) = ((poly[1].x - poly[0].x).hypot(poly[1].y - poly[0].y), (poly[2].x - poly[1].x).hypot(poly[2].y - poly[1].y));
        if s0.min(s1) < 1.6 || s0.max(s1) > 4.0 * s0.min(s1) {
            continue;
        }
        let kind = if area >= 18.0 { BuildingKind::Garage } else { BuildingKind::Shed };
        m.buildings.push(Building::new(kind, poly, z.clamp(2.0, 4.5)));
    }
    for comp in decks {
        let (poly, z) = rect(&comp);
        let c = centroid(&poly);
        if !poly.iter().all(inb) || m.buildings.iter().any(|b| inside(c, &b.footprint)) {
            continue;
        }
        if let Some(pool) = above_ground_pool(&comp, &poly, z, g, classes) {
            if m.yard_objects.iter().any(|y| y.kind == YardKind::Pool && inside(c, &y.outline)) {
                continue;
            }
            m.yard_objects.retain(|y| !(y.source == crate::scene::Source::Aerial && inside(c, &y.outline)));
            m.areas.push(Area { kind: AreaKind::Water, polygon: pool.clone() });
            m.yard_objects.push(crate::scene::YardObject { kind: YardKind::Pool, outline: pool, height_m: z.clamp(0.7, 1.6), source: crate::scene::Source::Lidar });
            continue;
        }
        // A planted raised bed (0.3-0.6 m) is green from above too: only a platform taller than a bed is judged.
        if let (true, Some(cl), true) = (photo_newer, classes, z >= 0.8) {
            // Only cells inside the platform (all four neighbours in it): at its rim the photo sees the grass round it.
            let set: std::collections::HashSet<usize> = comp.iter().copied().collect();
            let interior = comp.iter().copied().filter(|&c| {
                let (i, j) = (c % w, c / w);
                i > 0 && j > 0 && i + 1 < w && j + 1 < h && [c - 1, c + 1, c - w, c + w].iter().all(|n| set.contains(n))
            });
            let seen: Vec<crate::detect::Px> = interior.filter_map(|c| cl.class_at(g.centre(c))).collect();
            let lawn = seen.iter().filter(|k| **k == crate::detect::Px::Lawn).count();
            if seen.len() >= 6 && lawn * 100 >= seen.len() * 35 {
                continue;
            }
        }
        // A raised platform where the photo saw flat paving or soil is a deck; anything else there stays.
        let flat_guess = |y: &crate::scene::YardObject| y.source == crate::scene::Source::Aerial && matches!(y.kind, YardKind::Patio | YardKind::GardenBed) && inside(c, &y.outline);
        if m.yard_objects.iter().any(|y| inside(c, &y.outline) && !flat_guess(y)) {
            continue;
        }
        m.yard_objects.retain(|y| !flat_guess(y));
        m.yard_objects.push(crate::scene::YardObject { kind: YardKind::Deck, outline: poly, height_m: z.clamp(0.3, 1.2), source: crate::scene::Source::Lidar });
    }
}

/// An above-ground pool: a platform component that is round (it fills 60-90 % of its bounding rectangle, sides
/// within 1.4 of each other), 7-45 m2, 0.7-1.6 m up, where half the photo pixels are water, pool or dark (a cover,
/// green water). Its outline is the ellipse inscribed in the rectangle.
fn above_ground_pool(comp: &[usize], rect: &[Vec2], z: f32, g: &crate::lidar::Grids, classes: Option<&ClassMap>) -> Option<Vec<Vec2>> {
    use crate::detect::Px;
    let classes = classes?;
    let area = crate::scene::signed_area(rect).abs();
    let (s0, s1) = ((rect[1].x - rect[0].x).hypot(rect[1].y - rect[0].y), (rect[2].x - rect[1].x).hypot(rect[2].y - rect[1].y));
    let fill = comp.len() as f32 * g.cell * g.cell / area.max(1e-3);
    if !(0.7..=1.6).contains(&z) || !(7.0..=45.0).contains(&area) || s0.max(s1) > 1.4 * s0.min(s1) || !(0.6..=0.9).contains(&fill) {
        return None;
    }
    let (mut wet, mut all) = (0usize, 0usize);
    for &c in comp {
        if let Some(k) = classes.class_at(g.centre(c)) {
            all += 1;
            wet += matches!(k, Px::Pool | Px::Water | Px::Dark) as usize;
        }
    }
    if all == 0 || wet * 2 < all {
        return None;
    }
    let cen = centroid(rect);
    let u = Vec2::new((rect[1].x - rect[0].x) * 0.5, (rect[1].y - rect[0].y) * 0.5);
    let v = Vec2::new((rect[2].x - rect[1].x) * 0.5, (rect[2].y - rect[1].y) * 0.5);
    Some(
        (0..16)
            .map(|i| {
                let t = i as f32 / 16.0 * std::f32::consts::TAU;
                Vec2::new(cen.x + u.x * t.cos() + v.x * t.sin(), cen.y + u.y * t.cos() + v.y * t.sin())
            })
            .collect(),
    )
}

/// Split values into a low and a high group (1-D two-means, best split of the sorted values); the threshold between them
/// when the groups' means are at least 6 apart and each has 2+ members, else `None`.
fn two_groups_cut(v: &[f32]) -> Option<f32> {
    if v.len() < 6 {
        return None;
    }
    let mut s = v.to_vec();
    s.sort_by(|a, b| a.total_cmp(b));
    let n = s.len();
    let mut best: Option<(f32, usize)> = None;
    for k in 2..=n - 2 {
        let (lo, hi) = (&s[..k], &s[k..]);
        let (ml, mh) = (lo.iter().sum::<f32>() / lo.len() as f32, hi.iter().sum::<f32>() / hi.len() as f32);
        let sse: f32 = lo.iter().map(|x| (x - ml).powi(2)).sum::<f32>() + hi.iter().map(|x| (x - mh).powi(2)).sum::<f32>();
        if best.is_none_or(|(b, _)| sse < b) {
            best = Some((sse, k));
        }
    }
    let (_, k) = best?;
    let (ml, mh) = (s[..k].iter().sum::<f32>() / k as f32, s[k..].iter().sum::<f32>() / (n - k) as f32);
    (mh - ml >= 6.0).then(|| (s[k - 1] + s[k]) / 2.0)
}

/// The learned roof and storeys models (`models`) over the rules' answers: every footprint with roof returns gets
/// the roof model's shape (also where the plane fit gave none); every building whose storeys came from the rules
/// gets the storeys model's. Heights stay measured: a roof the fit read flat that the model calls sloped keeps its
/// ridge and takes the lower quarter of its roof returns as the eave.
#[allow(clippy::too_many_arguments)]
fn apply_models(m: &mut Scene, cloud: &crate::lidar::Cloud, g: &crate::lidar::Grids, fits: &[Option<crate::lidar::RoofFit>], used_eave: &[f32], rule_storeys: &[bool], cut: f32, country: crate::models::Country) {
    use crate::models::{self, feature_index as fi, Context};
    use crate::scene::{RoofShape, Source};
    let rows: Vec<Vec<f32>> = m.buildings.iter().enumerate().map(|(bi, b)| {
        models::features(cloud, g, &b.footprint, fits[bi].as_ref(), Context { country, kind: b.kind, eave: used_eave[bi], cut })
    }).collect();
    models::dump(&m.buildings.iter().zip(&rows).map(|(b, r)| (b.footprint.clone(), b.kind, r.clone())).collect::<Vec<_>>());
    // The roof model learned from point clouds (Hiltrup, Uster); on a raster surface model (two points per cell) its
    // features mean something else (Zeist on AHN: flat vs sloped 81 % by the rule, 75 % by the model), so the rule stays.
    if let Some(rm) = models::roof_model().filter(|_| !g.raster) {
        for (bi, b) in m.buildings.iter_mut().enumerate() {
            let row = &rows[bi];
            if !row[fi("n_pts")].is_finite() && fits[bi].is_none() {
                continue;
            }
            let p = rm.predict_proba(row);
            let k = (0..p.len()).max_by(|&a, &c| p[a].total_cmp(&p[c])).unwrap_or(0);
            let Some(shape) = models::shape_of_class(&rm.classes[k]) else { continue };
            if let Some(fit) = &fits[bi] {
                if shape == RoofShape::Flat {
                    b.height = fit.ridge_m.clamp(1.8, 80.0);
                    b.roof.rise_m = 0.0;
                } else if b.roof.shape == RoofShape::Flat {
                    let low = row[fi("roof_h25")];
                    let eave = if low.is_finite() { low.min(fit.ridge_m - 0.3) } else { fit.ridge_m - 0.3 }.clamp(1.8, 60.0);
                    b.height = eave;
                    b.roof.rise_m = (fit.ridge_m - eave).clamp(0.3, 12.0);
                }
            }
            b.roof.shape = shape;
            b.roof.source = Source::Lidar;
        }
    }
    if let Some(sm) = models::storeys_model() {
        for (bi, b) in m.buildings.iter_mut().enumerate() {
            if !rule_storeys[bi] || !rows[bi][fi("h50")].is_finite() {
                continue;
            }
            let v = sm.predict_raw(&rows[bi])[0];
            if v.is_finite() {
                b.storeys = v.round().clamp(1.0, 60.0) as u8;
            }
        }
    }
}

/// The eave of a storey standing above the rest of a footprint (see `apply_lidar`), if the roof cells show one:
/// a quarter or more of them a storey (2.3 m) over `eave`, walled by height steps of 1.2 m between neighbouring cells
/// (a 67-degree slope: steeper than any roof) on 30 % of its edge.
fn upper_core_eave(g: &crate::lidar::Grids, fp: &[Vec2], eave: f32) -> Option<f32> {
    // Onto the roof first, as the roof fit does (an outline 1-2 m off mixes in the yard).
    let (shift, _) = crate::lidar::register(g, fp, 2.5);
    let moved: Vec<Vec2> = fp.iter().map(|p| Vec2::new(p.x + shift.x, p.y + shift.y)).collect();
    let fp = moved.as_slice();
    let cells = g.cells_in(fp, Vec2::new(0.0, 0.0));
    let set: std::collections::BTreeSet<usize> = cells.iter().copied().filter(|&c| g.building[c] || !g.veg[c]).collect();
    if set.len() < 40 {
        return None;
    }
    let up = |c: usize| g.ndsm[c] >= eave + 2.3 && g.ndsm[c] <= eave + 9.0;
    let upper: Vec<usize> = set.iter().copied().filter(|&c| up(c)).collect();
    if (upper.len() as f32) < 0.25 * set.len() as f32 {
        return None;
    }
    let (mut edge, mut steps) = (0, 0);
    for &c in &upper {
        let (i, j) = (c % g.w, c / g.w);
        for (x, y) in [(i.wrapping_sub(1), j), (i + 1, j), (i, j.wrapping_sub(1)), (i, j + 1)] {
            if x >= g.w || y >= g.h {
                continue;
            }
            let d = y * g.w + x;
            if set.contains(&d) && !up(d) {
                edge += 1;
                steps += (g.ndsm[c] - g.ndsm[d] >= 1.2) as usize;
            }
        }
    }
    // Walled, or a skirt: a ring under 1.5 m deep round a core (cells 1.5 m or more inside the outline are mostly
    // upper: their median 2.5 m or more over the eave, which a one-storey roof's middle never is).
    let walled = edge >= 8 && (steps as f32) >= 0.3 * edge as f32;
    let mut inner: Vec<f32> = set.iter().copied().filter(|&c| crate::scene::dist_to_boundary(fp, g.centre(c)) >= 1.5 && inside(g.centre(c), fp)).map(|c| g.ndsm[c]).collect();
    inner.sort_by(|a, b| a.total_cmp(b));
    // The rise must be a step, not a steep roof's slope (Bern: one storey under 45-55 degree roofs, whose middles stand
    // 3-5 m over the eave): along the cells 0.5 m apart inward from the edge, the median climbs 2 m or more within 1 m.
    let band = |lo: f32, hi: f32| -> Option<f32> {
        let mut v: Vec<f32> = set
            .iter()
            .copied()
            .filter(|&c| inside(g.centre(c), fp) && (lo..hi).contains(&crate::scene::dist_to_boundary(fp, g.centre(c))))
            .map(|c| g.ndsm[c])
            .collect();
        if v.len() < 6 {
            return None;
        }
        v.sort_by(|a, b| a.total_cmp(b));
        Some(v[v.len() / 2])
    };
    let profile: Vec<Option<f32>> = (0..6).map(|k| band(k as f32 * 0.5, k as f32 * 0.5 + 0.5)).collect();
    let stepped = profile.windows(3).any(|w| matches!((w[0], w[2]), (Some(a), Some(b)) if b - a >= 2.0));
    let skirt = inner.len() >= 30 && inner[inner.len() / 2] >= eave + 2.5 && stepped;
    if !walled && !skirt {
        return None;
    }
    let mut hs: Vec<f32> = upper.iter().map(|&c| g.ndsm[c]).collect();
    hs.sort_by(|a, b| a.total_cmp(b));
    Some(hs[hs.len() / 10])
}

/// Rectangles covering the true cells of a `w` x `h` mask of `cell`-metre cells whose (0, 0) corner is at `origin`:
/// runs along each row, joined with the identical run in the row below. Only connected pieces of `min_m2` or more.
fn mask_rects(mask: &[bool], w: usize, h: usize, cell: f32, origin: Vec2, min_m2: f32) -> Vec<Vec<Vec2>> {
    // Keep only big enough 4-connected pieces.
    let mut keep = vec![false; w * h];
    let mut seen = vec![false; w * h];
    let mut hulls: Vec<Vec<Vec2>> = Vec::new();
    for s0 in 0..w * h {
        if !mask[s0] || seen[s0] {
            continue;
        }
        let mut comp = vec![s0];
        seen[s0] = true;
        let mut k = 0;
        while k < comp.len() {
            let c = comp[k];
            k += 1;
            let (i, j) = (c % w, c / w);
            for (x, y) in [(i.wrapping_sub(1), j), (i + 1, j), (i, j.wrapping_sub(1)), (i, j + 1)] {
                if x < w && y < h && mask[y * w + x] && !seen[y * w + x] {
                    seen[y * w + x] = true;
                    comp.push(y * w + x);
                }
            }
        }
        if comp.len() as f32 * cell * cell >= min_m2 {
            // A compact piece (filling 85 % of its convex hull: a car park, a yard) is its hull, with straight edges,
            // not a staircase of cells.
            let corners: Vec<Vec2> = comp
                .iter()
                .flat_map(|&c| {
                    let (i, j) = ((c % w) as f32, (c / w) as f32);
                    [(i, j), (i + 1.0, j), (i + 1.0, j + 1.0), (i, j + 1.0)].map(|(x, y)| Vec2::new(origin.x + x * cell, origin.y + y * cell))
                })
                .collect();
            let hull = convex_hull(&corners);
            let hull_area = crate::scene::signed_area(&hull).abs();
            if hull.len() >= 3 && comp.len() as f32 * cell * cell >= 0.85 * hull_area {
                hulls.push(hull);
            } else {
                for c in comp {
                    keep[c] = true;
                }
            }
        }
    }
    // Row runs, merged downward while the run below is identical.
    let mut used = vec![false; w * h];
    let mut out = Vec::new();
    for j in 0..h {
        let mut i = 0;
        while i < w {
            if !keep[j * w + i] || used[j * w + i] {
                i += 1;
                continue;
            }
            let i0 = i;
            while i < w && keep[j * w + i] && !used[j * w + i] {
                i += 1;
            }
            let i1 = i;
            let mut j1 = j + 1;
            while j1 < h && (i0..i1).all(|x| keep[j1 * w + x] && !used[j1 * w + x]) && (i0 == 0 || !keep[j1 * w + i0 - 1] || used[j1 * w + i0 - 1]) && (i1 == w || !keep[j1 * w + i1] || used[j1 * w + i1]) {
                j1 += 1;
            }
            for y in j..j1 {
                for x in i0..i1 {
                    used[y * w + x] = true;
                }
            }
            let (x0, x1) = (origin.x + i0 as f32 * cell, origin.x + i1 as f32 * cell);
            let (y0, y1) = (origin.y + j as f32 * cell, origin.y + j1 as f32 * cell);
            out.push(vec![Vec2::new(x0, y0), Vec2::new(x1, y0), Vec2::new(x1, y1), Vec2::new(x0, y1)]);
        }
    }
    out.extend(hulls);
    out
}

/// Convex hull (Andrew's monotone chain), counter-clockwise.
fn convex_hull(pts: &[Vec2]) -> Vec<Vec2> {
    let mut p: Vec<Vec2> = pts.to_vec();
    p.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    p.dedup_by(|a, b| (a.x - b.x).abs() < 1e-4 && (a.y - b.y).abs() < 1e-4);
    if p.len() < 3 {
        return p;
    }
    let cross = |o: Vec2, a: Vec2, b: Vec2| (a.x - o.x) * (b.y - o.y) - (a.y - o.y) * (b.x - o.x);
    let mut lower: Vec<Vec2> = Vec::new();
    for &q in &p {
        while lower.len() >= 2 && cross(lower[lower.len() - 2], lower[lower.len() - 1], q) <= 0.0 {
            lower.pop();
        }
        lower.push(q);
    }
    let mut upper: Vec<Vec2> = Vec::new();
    for &q in p.iter().rev() {
        while upper.len() >= 2 && cross(upper[upper.len() - 2], upper[upper.len() - 1], q) <= 0.0 {
            upper.pop();
        }
        upper.push(q);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

/// The same building from two sources (an Overture or FEMA copy beside OSM's outline, offset a little so neither
/// centroid falls in the other): a building 70 % or more inside a bigger one is dropped (Bordeaux: a hall drawn twice).
/// Returns how many went. Indices shift: run before anything refers to buildings by index (right after the import).
pub fn drop_duplicate_buildings(m: &mut Scene) -> usize {
    let n = m.buildings.len();
    let mut drop = vec![false; n];
    let boxes: Vec<(Vec2, Vec2)> = m.buildings.iter().map(|b| crate::scene::bbox(&b.footprint)).collect();
    let areas: Vec<f32> = m.buildings.iter().map(|b| signed_area_abs(&b.footprint)).collect();
    for i in 0..n {
        let (lo, hi) = boxes[i];
        for j in 0..n {
            if i == j || drop[j] || areas[j] < areas[i] || (areas[j] == areas[i] && j > i) {
                continue;
            }
            let (l2, h2) = boxes[j];
            if l2.x > hi.x || h2.x < lo.x || l2.y > hi.y || h2.y < lo.y {
                continue;
            }
            let (mut tot, mut inn) = (0, 0);
            let mut y = lo.y + 0.25;
            while y < hi.y {
                let mut x = lo.x + 0.25;
                while x < hi.x {
                    let q = Vec2::new(x, y);
                    if inside(q, &m.buildings[i].footprint) {
                        tot += 1;
                        inn += inside(q, &m.buildings[j].footprint) as usize;
                    }
                    x += 0.5;
                }
                y += 0.5;
            }
            if tot > 0 && inn as f32 >= 0.7 * tot as f32 {
                drop[i] = true;
                break;
            }
        }
    }
    let gone = drop.iter().filter(|d| **d).count();
    if gone > 0 {
        let mut k = drop.iter();
        m.buildings.retain(|_| !*k.next().unwrap());
    }
    gone
}

/// One home on its parcel mapped as two touching outlines (front and back massing): the smaller is part of the
/// bigger, not a second terraced home (Livermore: 6 houses drawn as 12 terraces). Returns how many were joined.
pub fn join_home_halves(m: &mut Scene) -> usize {
    let mut joined = 0;
    for li in 0..m.lots.len() {
        if !m.lots[li].residential {
            continue;
        }
        let on: Vec<usize> = (0..m.buildings.len())
            .filter(|&bi| matches!(m.buildings[bi].kind, BuildingKind::House | BuildingKind::Terrace))
            .filter(|&bi| inside(centroid(&m.buildings[bi].footprint), &m.lots[li].outline))
            .collect();
        let [a, b] = on[..] else { continue };
        if !crate::build::shares_wall(&m.buildings[a].footprint, &m.buildings[b].footprint, 6) {
            continue;
        }
        let (big, small) = if signed_area_abs(&m.buildings[a].footprint) >= signed_area_abs(&m.buildings[b].footprint) { (a, b) } else { (b, a) };
        // Touching homes on other lots make it a row after all.
        let others = (0..m.buildings.len()).filter(|&o| o != a && o != b && matches!(m.buildings[o].kind, BuildingKind::House | BuildingKind::Terrace)).any(|o| {
            crate::build::shares_wall(&m.buildings[big].footprint, &m.buildings[o].footprint, 6)
        });
        m.buildings[small].kind = BuildingKind::Other;
        m.buildings[small].wall = m.buildings[big].wall;
        if !others {
            m.buildings[big].kind = BuildingKind::House;
        }
        joined += 1;
    }
    joined
}

/// In a common lot (four or more homes on one parcel: a condo or HOA complex), a small freestanding one-storey
/// building is a garage or carport block, a cabana or a clubhouse, not a home (Livermore: 5 such typed House).
/// Run after the LiDAR has given storeys. Returns how many were retyped.
pub fn retype_common_outbuildings(m: &mut Scene) -> usize {
    let mut n = 0;
    for li in 0..m.lots.len() {
        if !m.lots[li].residential {
            continue;
        }
        let on: Vec<usize> = (0..m.buildings.len())
            .filter(|&bi| matches!(m.buildings[bi].kind, BuildingKind::House | BuildingKind::Terrace))
            .filter(|&bi| inside(centroid(&m.buildings[bi].footprint), &m.lots[li].outline))
            .collect();
        if on.len() < 4 {
            continue;
        }
        for &bi in &on {
            let b = &m.buildings[bi];
            let small = signed_area_abs(&b.footprint) <= 120.0 && b.storeys <= 1 && b.height <= 3.8;
            let alone = !on.iter().any(|&o| o != bi && crate::build::shares_wall(&b.footprint, &m.buildings[o].footprint, 6));
            if small && alone {
                m.buildings[bi].kind = BuildingKind::Garage;
                n += 1;
            }
        }
    }
    n
}

/// Inside a home's lot (where the yard, not woods or a car park, is the ground).
fn in_home_lot(m: &Scene, p: Vec2) -> bool {
    m.lots.iter().any(|l| l.residential && inside(p, &l.outline))
}

/// Closed woods the cloud shows (canopy over 10 m on 60 % or more of a 4 m cell, in pieces of 400 m2 or more, off
/// home lots, buildings and ways): a woodland floor instead of lawn (Atlanta: 1.5 ha drawn as lawn).
/// A mapped fence or wall with no height of its own carries a default (1.5 m); where the cloud shows it standing along
/// half or more of its length (returns at 0.6-3 m within 0.3 m, every 0.5 m), its height is the median measured top
/// (Duesseldorf: a 2.0-2.1 m industrial fence drawn 1.5 m). Hedges are left: their top is the plants'. Returns how
/// many changed. Not on a raster surface model.
fn measure_mapped_fences(m: &mut Scene, g: &crate::lidar::Grids) -> usize {
    if g.raster {
        return 0;
    }
    let mut n = 0;
    for f in m.fences.iter_mut().filter(|f| f.source == crate::scene::Source::Osm && f.material != crate::scene::FenceMaterial::Hedge) {
        let (mut samples, mut hs) = (0usize, Vec::new());
        for s in f.points.windows(2) {
            let (a, b) = (s[0], s[1]);
            let len = (b.x - a.x).hypot(b.y - a.y);
            let k = (len / 0.5).ceil().max(1.0) as usize;
            let nrm = if len > 1e-3 { Vec2::new(-(b.y - a.y) / len, (b.x - a.x) / len) } else { Vec2::new(0.0, 0.0) };
            for i in 0..k {
                let t = (i as f32 + 0.5) / k as f32;
                let p = Vec2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t);
                samples += 1;
                let top = [-0.3f32, 0.0, 0.3]
                    .iter()
                    .filter_map(|&o| {
                        let q = Vec2::new(p.x + nrm.x * o, p.y + nrm.y * o);
                        let c = g.cell_of(q.x, q.y)?;
                        // The surface's height where it is the fence's; under canopy the band's own top.
                        (g.band_n[c] > 0).then(|| if (0.6..=3.0).contains(&g.ndsm[c]) { g.ndsm[c] } else { g.band_top[c] })
                    })
                    .filter(|h| (0.6..=3.0).contains(h))
                    .fold(None, |m: Option<f32>, h| Some(m.map_or(h, |m| m.max(h))));
                if let Some(h) = top {
                    hs.push(h);
                }
            }
        }
        if samples >= 6 && hs.len() * 2 >= samples {
            hs.sort_by(|a, b| a.total_cmp(b));
            let h = hs[hs.len() / 2];
            if (h - f.height).abs() > 0.3 {
                f.height = h;
                n += 1;
            }
        }
    }
    n
}

/// A bridge path's deck height: the median height over the ground along its middle half, where the cloud shows a
/// deck 2-20 m up there (Duesseldorf's footbridge over the Eller yard: 6.6 m). Not on a raster surface model.
fn measure_bridges(m: &mut Scene, g: &crate::lidar::Grids) -> usize {
    if g.raster {
        return 0;
    }
    let mut n = 0;
    for w in m.paths.iter_mut().filter(|w| w.deck_m > 0.0) {
        let total: f32 = w.points.windows(2).map(|s| (s[1].x - s[0].x).hypot(s[1].y - s[0].y)).sum();
        let mut hs = Vec::new();
        let mut along = 0.0;
        for s in w.points.windows(2) {
            let len = (s[1].x - s[0].x).hypot(s[1].y - s[0].y);
            let k = (len / 0.5).ceil().max(1.0) as usize;
            for i in 0..k {
                let t = (i as f32 + 0.5) / k as f32;
                let d = along + len * t;
                if d < total * 0.25 || d > total * 0.75 {
                    continue;
                }
                if let Some(h) = g.ndsm_at(s[0].x + (s[1].x - s[0].x) * t, s[0].y + (s[1].y - s[0].y) * t) {
                    hs.push(h);
                }
            }
            along += len;
        }
        if hs.len() >= 6 {
            hs.sort_by(|a, b| a.total_cmp(b));
            let h = hs[hs.len() / 2];
            if (2.0..=20.0).contains(&h) {
                w.deck_m = h;
                n += 1;
            }
        }
    }
    n
}

fn add_lidar_woods(m: &mut Scene, g: &crate::lidar::Grids) -> usize {
    if g.raster || g.density < 2.0 {
        return 0;
    }
    let cell = 4.0f32;
    let (w, h) = ((m.width / cell).ceil() as usize, (m.height / cell).ceil() as usize);
    let mut mask = vec![false; w * h];
    for j in 0..h {
        for i in 0..w {
            let c = Vec2::new((i as f32 + 0.5) * cell, (j as f32 + 0.5) * cell);
            if in_home_lot(m, c) || m.buildings.iter().any(|b| inside(c, &b.footprint)) {
                continue;
            }
            if m.roads.iter().chain(&m.alleys).any(|wy| crate::scene::dist_to_way(c, wy) < wy.width * 0.5 + 2.0) {
                continue;
            }
            let (mut n, mut tall) = (0, 0);
            let k = (cell / g.cell) as i32;
            for dj in 0..k {
                for di in 0..k {
                    let q = Vec2::new(i as f32 * cell + (di as f32 + 0.5) * g.cell, j as f32 * cell + (dj as f32 + 0.5) * g.cell);
                    if let Some(gc) = g.cell_of(q.x, q.y) {
                        n += 1;
                        tall += (g.veg[gc] && g.ndsm[gc] > 10.0) as usize;
                    }
                }
            }
            mask[j * w + i] = n > 0 && tall as f32 >= 0.6 * n as f32;
        }
    }
    let rects = mask_rects(&mask, w, h, cell, Vec2::new(0.0, 0.0), 400.0);
    let n = rects.len();
    for r in rects {
        let r: Vec<Vec2> = r.into_iter().map(|p| Vec2::new(p.x.clamp(0.01, m.width - 0.01), p.y.clamp(0.01, m.height - 0.01))).collect();
        m.areas.push(Area { kind: AreaKind::Wood, polygon: r });
    }
    n
}

/// Inside an orchard, vineyard or farm field.
fn in_field(m: &Scene, p: Vec2) -> bool {
    m.areas.iter().any(|a| a.kind == AreaKind::Field && inside(p, &a.polygon))
}

/// The share of `poly` that lies on the map's buildings (0.25 m samples). A shed roof the cloud shows that is a
/// quarter or more on a mapped building is that building's roof edge, not a shed (Bern: two "sheds" over the ends of
/// two garages walled a pocket in, and a gate was cut through a garage); a patio cover's rectangle grazes its house.
fn share_on_buildings(m: &Scene, poly: &[Vec2]) -> f32 {
    let (x0, x1) = poly.iter().fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p.x), b.max(p.x)));
    let (y0, y1) = poly.iter().fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p.y), b.max(p.y)));
    let near: Vec<&Building> = m.buildings.iter().filter(|b| b.footprint.iter().any(|q| q.x > x0 - 30.0 && q.x < x1 + 30.0 && q.y > y0 - 30.0 && q.y < y1 + 30.0)).collect();
    let (mut n, mut on) = (0usize, 0usize);
    let mut y = y0 + 0.125;
    while y < y1 {
        let mut x = x0 + 0.125;
        while x < x1 {
            let p = Vec2::new(x, y);
            if inside(p, poly) {
                n += 1;
                on += near.iter().any(|b| inside(p, &b.footprint)) as usize;
            }
            x += 0.25;
        }
        y += 0.25;
    }
    on as f32 / n.max(1) as f32
}

fn signed_area_abs(p: &[Vec2]) -> f32 {
    crate::scene::signed_area(p).abs()
}

fn dist_seg(p: Vec2, a: Vec2, b: Vec2) -> f32 {
    crate::scene::dist_seg(p, a, b)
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

/// The long side of the footprint's minimum-area bounding rectangle (a stepped row's longest edge can be an end
/// wall).
fn long_axis(f: &[Vec2]) -> Vec2 {
    let mut best = (f32::MAX, Vec2::new(1.0, 0.0));
    for i in 0..f.len() {
        let (a, b) = (f[i], f[(i + 1) % f.len()]);
        let l = (b.x - a.x).hypot(b.y - a.y);
        if l < 0.5 {
            continue;
        }
        let d = Vec2::new((b.x - a.x) / l, (b.y - a.y) / l);
        let n = Vec2::new(-d.y, d.x);
        let (mut u0, mut u1, mut v0, mut v1) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
        for p in f {
            let (u, v) = (p.x * d.x + p.y * d.y, p.x * n.x + p.y * n.y);
            u0 = u0.min(u);
            u1 = u1.max(u);
            v0 = v0.min(v);
            v1 = v1.max(v);
        }
        let area = (u1 - u0) * (v1 - v0);
        if area < best.0 {
            best = (area, if u1 - u0 >= v1 - v0 { d } else { n });
        }
    }
    best.1
}

const ROW_UNIT_M: f32 = 7.0;

/// Townhouse rows that OSM maps as one footprint become one building per home:
/// * along the real lot lines where the row stands on several homes' lots (county parcels draw a lot per unit);
/// * else, for a long low row of homes inside one common lot (a condo common), every ~7 m along its length.
///
/// A large untyped building alone on a home's lot is that home ([`BuildingKind::House`]). The first piece keeps the
/// building's index (stores refer to buildings by index); the others are appended.
pub fn split_rows(m: &mut Scene) {
    let homes: Vec<Vec<Vec2>> = m.lots.iter().filter(|l| l.residential).map(|l| l.outline.clone()).collect();
    if homes.is_empty() {
        return;
    }
    let n0 = m.buildings.len();
    for bi in 0..n0 {
        let b = m.buildings[bi].clone();
        if !matches!(b.kind, BuildingKind::House | BuildingKind::Terrace | BuildingKind::Apartments | BuildingKind::Other) || b.height > 14.0 {
            continue;
        }
        let area = crate::scene::signed_area(&b.footprint).abs();
        if area < 60.0 {
            continue;
        }
        // 1. Along lot lines: sample the footprint every 0.5 m, note which home lot each sample is in, and cut across
        //    the row's long axis midway between neighbouring lots' samples (lots of any shape: townhouse lots are
        //    often L-shaped round a garage).
        let mut pieces: Vec<Vec<Vec2>> = Vec::new();
        let ax = long_axis(&b.footprint);
        let along = |v: Vec2| v.x * ax.x + v.y * ax.y;
        let (flo, fhi) = crate::scene::bbox(&b.footprint);
        let near: Vec<usize> = (0..homes.len())
            .filter(|&li| {
                let (lo, hi) = crate::scene::bbox(&homes[li]);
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
        let biggest = per.iter().map(|p| p.0).max().unwrap_or(0);
        let spans_of = |min_m2: f32| {
            // Townhouse units are much of a size: a sliver of a house over the next lot line (under a quarter of the
            // biggest share) is not one.
            let mut s: Vec<(f32, f32)> = per.iter().filter(|p| p.0 as f32 * 0.25 >= min_m2 && p.0 * 4 >= biggest).map(|p| (p.1, p.2)).collect();
            s.sort_by(|a, b| a.0.total_cmp(&b.0));
            s
        };
        let mut spans = spans_of(15.0);
        let in_lots: usize = per.iter().filter(|p| p.0 as f32 * 0.25 >= 15.0 && p.0 * 4 >= biggest).map(|p| p.0).sum();
        // Unit parcels can cover only part of a row's depth (a condo plat drawn over the front half, or a row drawn a few
        // metres off its plat): small unit lots (under 250 m2) still cut it when, end to end, they cover most of its
        // length without overlapping.
        let (r0, r1) = b.footprint.iter().fold((f32::MAX, f32::MIN), |(a, z), &p| (a.min(along(p)), z.max(along(p))));
        let units: Vec<(f32, f32)> = {
            let mut s: Vec<(f32, f32)> = per
                .iter()
                .zip(&near)
                .filter(|(p, li)| p.0 as f32 * 0.25 >= 4.0 && p.0 * 4 >= biggest && crate::scene::signed_area(&homes[**li]).abs() < 250.0)
                .map(|(p, _)| (p.1, p.2))
                .collect();
            s.sort_by(|a, b| a.0.total_cmp(&b.0));
            s
        };
        let unit_len: f32 = units.iter().map(|s| s.1 - s.0).sum();
        let disjoint = units.windows(2).all(|w| w[1].0 >= w[0].1 - 0.6);
        let tiles_length = units.len() >= 2 && disjoint && unit_len >= 0.7 * (r1 - r0) && !(in_lots as f32 >= 0.8 * total as f32);
        if tiles_length {
            spans = units;
        }
        if spans.len() >= 2 && (in_lots as f32 >= 0.8 * total as f32 || tiles_length) {
            let cuts: Vec<f32> = spans.windows(2).map(|w| (w[0].1 + w[1].0) / 2.0).collect();
            let (l0, l1) = b.footprint.iter().fold((f32::MAX, f32::MIN), |(a, z), &p| (a.min(along(p)), z.max(along(p))));
            let mut edges = vec![l0 - 1.0];
            edges.extend(cuts);
            edges.push(l1 + 1.0);
            let neg = Vec2::new(-ax.x, -ax.y);
            for w in edges.windows(2) {
                let p = clip_half(&clip_half(&b.footprint, ax, w[1]), neg, -w[0]);
                if p.len() >= 3 && crate::scene::signed_area(&p).abs() >= 10.0 {
                    pieces.push(p);
                }
            }
        }
        let by_lots = pieces.len() >= 2;
        if by_lots {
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
                    if p.len() >= 3 && crate::scene::signed_area(&p).abs() >= 10.0 {
                        pieces.push(p);
                    }
                }
                if pieces.len() >= 2 {
                } else {
                    pieces.clear();
                }
            }
        }
        if pieces.len() < 2 {
            continue;
        }
        for (i, p) in pieces.into_iter().enumerate() {
            let mut u = b.clone();
            u.footprint = p;
            u.kind = BuildingKind::Terrace;
            if i == 0 {
                m.buildings[bi] = u;
            } else {
                m.buildings.push(u);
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
            if b.kind == BuildingKind::Other && b.height <= 12.0 && crate::scene::signed_area(&b.footprint).abs() < 700.0 {
                b.kind = BuildingKind::House;
            }
        }
    }
}
