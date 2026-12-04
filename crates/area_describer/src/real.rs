
use crate::aerial::Aerial;
use crate::build::{clip_polygon, Projection};
use crate::detect::{self, ClassMap};
use crate::parcels::Parcel;
use crate::authority::{Attr, Claim, SourceKind};
use crate::scene::{Area, AreaKind, Building, BuildingKind, Lot, Scene, Prop, PropKind, Vec2, YardKind};
use area::geom::{bbox, centroid, clip_half_plane, convex_hull, dist_seg, dist_to_boundary, nearest_on_segment, point_in_polygon, signed_area, simplify_ring};

const REMAINDER_LOTS: usize = 20;

pub fn apply_lots(m: &mut Scene, parcels: &[Parcel], proj: &Projection) {
    for p in parcels {
        let ring: Vec<(f64, f64)> = p.ring.iter().map(|&q| proj.project(q)).collect();
        let clipped = clip_polygon(&ring, proj.size);
        if clipped.len() < 3 {
            continue;
        }
        let outline: Vec<Vec2> = clipped.iter().map(|&(x, y)| Vec2::new(x as f32, y as f32)).collect();
        let area = signed_area(&outline).abs();
        if area < 20.0 {
            continue;
        }
        let home = !p.surveyed && m.buildings.iter().any(|b| matches!(b.kind, BuildingKind::House | BuildingKind::Terrace | BuildingKind::Apartments) && point_in_polygon(centroid(&b.footprint), &outline));
        let residential = (p.residential || home) && area < 20_000.0 && !m.areas.iter().any(|a| matches!(a.kind, AreaKind::Park | AreaKind::Water | AreaKind::Wood | AreaKind::Field) && point_in_polygon(centroid(&outline), &a.polygon));
        m.lots.push(Lot { outline, storeys: p.storeys.unwrap_or(0.0), year_built: p.year_built.unwrap_or(0), residential, surveyed: p.surveyed });
    }
    let centres: Vec<Vec2> = m.lots.iter().map(|l| centroid(&l.outline)).collect();
    m.lots.retain(|l| centres.iter().filter(|c| point_in_polygon(**c, &l.outline)).count() < REMAINDER_LOTS);
    for li in 0..m.lots.len() {
        let lot = &m.lots[li];
        if lot.storeys <= 0.0 {
            continue;
        }
        let main = (0..m.buildings.len())
            .filter(|&bi| !matches!(m.buildings[bi].kind, BuildingKind::Shed | BuildingKind::Garage))
            .filter(|&bi| point_in_polygon(centroid(&m.buildings[bi].footprint), &lot.outline))
            .max_by(|&a, &b| signed_area(&m.buildings[a].footprint).abs().total_cmp(&signed_area(&m.buildings[b].footprint).abs()));
        if let Some(bi) = main {
            if !m.buildings[bi].observed_storeys.is_known() {
                m.buildings[bi].observed_storeys = Claim::known(SourceKind::Register, lot.storeys);
                m.buildings[bi].storeys = lot.storeys.round().clamp(1.0, 60.0) as u8;
            }
            if !m.buildings[bi].eave.is_known() {
                m.buildings[bi].height = (m.buildings[bi].storeys as f32 * 3.0 + 1.0).clamp(2.5, 60.0);
            }
        }
    }
}

pub fn register_lots(m: &mut Scene, n: usize, g: &crate::lidar::Grids) -> (f32, f32) {
    let n = n.min(m.lots.len());
    if n == 0 {
        return (0.0, 0.0);
    }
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
            .filter(|p| match g.cell_of(p.x + d.x, p.y + d.y) {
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

pub fn apply_aerial(m: &mut Scene, a: &Aerial, shift: (i64, i64), fine: Option<&Aerial>, tile_country: bool, ground: Option<&crate::ground::Ground>, cover: Option<&crate::cover::Cover>, yard: Option<&crate::yard::Yard>) -> (ClassMap, Vec<(Vec2, f32, f32)>) {
    let mut d = detect::detect(a, shift, m, ground, cover);
    let seen: Vec<f32> = d.roof_rgb.iter().flatten().filter(|(_, sh)| *sh >= 0.3).map(|(c, _)| c[0] as f32 - c[1] as f32).collect();
    let red_cut = two_groups_cut(&seen);
    for (bi, rc) in d.roof_rgb.iter().enumerate() {
        if let (Some((rgb, share)), Some(b)) = (rc, m.buildings.get_mut(bi)) {
            if *share >= 0.3 {
                let warm = detect::warm_roof(*rgb) && red_cut.is_none_or(|cut| rgb[0] as f32 - rgb[1] as f32 >= cut);
                let tile = tile_country && (detect::terracotta(*rgb) || warm);
                let metal = detect::metal_roof(*rgb) && signed_area(&b.footprint).abs() >= 80.0;
                b.roof.colour = Some(*rgb);
                if !b.roof.material.is_known() {
                    if tile {
                        b.roof.material = Claim::known(SourceKind::AerialHeuristic, area::RoofMaterial::ClayTile);
                    } else if metal {
                        b.roof.material = Claim::known(SourceKind::AerialHeuristic, area::RoofMaterial::Metal);
                    }
                }
            }
        }
    }
    if let Some(f) = fine {
        let fd = crate::detect_fine::detect(f, m);
        let naip = std::mem::take(&mut d.objects);
        d.objects = crate::detect_fine::merge(naip, fd);
    }
    if yard.is_some() {
        d.objects.retain(|o| !matches!(o.kind, YardKind::Pool | YardKind::Patio | YardKind::Driveway | YardKind::Deck | YardKind::Greenhouse));
    }
    let by_size = |s: Vec<Vec2>| (if signed_area(&s).abs() >= 18.0 { BuildingKind::Garage } else { BuildingKind::Shed }, s);
    let sheds = yard.map_or_else(|| std::mem::take(&mut d.sheds).into_iter().map(by_size).collect(), |y| y.outbuildings());
    m.photo.date = a.date.clone();
    m.photo.shift_m = d.classes.shift_m;
    eprintln!("area_describer: imagery registration {:.2},{:.2} m", m.photo.shift_m.0, m.photo.shift_m.1);
    let front = if m.lots.iter().any(|l| l.surveyed) { 6.0 } else { 0.0 };
    for o in d.objects.iter_mut() {
        if o.kind == YardKind::Patio && signed_area(&o.outline).abs() >= 15.0 {
            let near_road = m.roads.iter().chain(&m.alleys).any(|w| o.outline.iter().any(|p| crate::scene::dist_to_way(*p, w) <= w.width * 0.5 + w.verge_m + w.walk_m + 3.0 + front));
            if near_road {
                o.kind = YardKind::Driveway;
            }
        }
        if o.kind == YardKind::Driveway {
            let reaches = m.roads.iter().chain(&m.alleys).any(|w| o.outline.iter().any(|p| crate::scene::dist_to_way(*p, w) <= w.width * 0.5 + w.verge_m + w.walk_m + 1.0 + front));
            if !reaches {
                o.kind = YardKind::Patio;
            }
        }
    }
    for o in d.objects {
        let c = centroid(&o.outline);
        if in_field(m, c) {
            continue;
        }
        if m.yard_objects.iter().any(|y| y.kind == o.kind && (point_in_polygon(c, &y.outline) || point_in_polygon(centroid(&y.outline), &o.outline))) {
            continue;
        }
        if matches!(o.kind, YardKind::Pool | YardKind::HotTub) {
            m.areas.push(Area::new(AreaKind::Water, o.outline.clone()));
        }
        m.yard_objects.push(o);
    }
    for (kind, s) in sheds {
        let c = centroid(&s);
        if in_field(m, c) {
            continue;
        }
        let clash = m.buildings.iter().any(|b| point_in_polygon(c, &b.footprint) || s.iter().any(|q| point_in_polygon(*q, &b.footprint)) || b.footprint.iter().any(|q| point_in_polygon(*q, &s)));
        if clash {
            continue;
        }
        let mut b = Building::new(kind, s, if kind == BuildingKind::Garage { 3.0 } else { 2.4 });
        b.source = SourceKind::FineModel;
        m.buildings.push(b);
    }
    let model = ground.is_some();
    if yard.is_none() {
        let cm = &d.classes;
        let cell = if model { 1.0f32 } else { 2.0f32 };
        let size = m.width;

        let (w, h) = ((m.width / cell).ceil() as usize, (m.height / cell).ceil() as usize);
        let mut mask = vec![false; w * h];
        let per_x = ((cell as f64 / cm.mpp).round() as usize).max(1);
        let per_y = ((cell as f64 / cm.mpp_y()).round() as usize).max(1);
        let mut blocked = vec![false; w * h];
        for b in &m.buildings {
            crate::raster::fill_poly(w, h, cell, cell, m.height, false, &b.footprint, &mut blocked, true);
        }
        if model {
            for o in m.yard_objects.iter().filter(|o| matches!(o.kind, YardKind::Driveway | YardKind::Patio | YardKind::Pool | YardKind::HotTub | YardKind::Deck)) {
                crate::raster::fill_poly(w, h, cell, cell, m.height, false, &o.outline, &mut blocked, true);
            }
        }
        for way in m.roads.iter().chain(m.alleys.iter()) {
            let reach = way.width * 0.5 + way.verge_m + way.walk_m + 0.5;
            crate::raster::fill_way(w, h, cell, cell, m.height, false, &way.points, reach, &mut blocked, true);
        }
        let mut pieces = |want: detect::Px, least: f32, skip: &dyn Fn(Vec2) -> bool| {
            for j in 0..h {
                for i in 0..w {
                    let c = Vec2::new((i as f32 + 0.5) * cell, (j as f32 + 0.5) * cell);
                    mask[j * w + i] = false;
                    if blocked[j * w + i] || skip(c) {
                        continue;
                    }
                    let (mut n, mut hits) = (0, 0);
                    let c0 = (i as f32 * cell / cm.mpp as f32) as usize;
                    let r0 = ((cm.size as f32 - (j as f32 + 1.0) * cell) / cm.mpp_y() as f32).max(0.0) as usize;
                    for r in r0..(r0 + per_y).min(cm.h) {
                        for cc in c0..(c0 + per_x).min(cm.w) {
                            n += 1;
                            hits += (cm.px[r * cm.w + cc] == want) as usize;
                        }
                    }
                    mask[j * w + i] = n > 0 && hits as f32 >= if model { 0.5 } else { 0.7 } * n as f32;
                }
            }
            let rings = mask_rects(&mask, w, h, cell, Vec2::ZERO, least);
            rings.into_iter().map(|r| r.into_iter().map(|p| Vec2::new(p.x.clamp(0.01, size - 0.01), p.y.clamp(0.01, size - 0.01))).collect::<Vec<Vec2>>()).collect::<Vec<_>>()
        };
        let mut bare = Vec::new();
        if cover.is_some_and(|c| c.complete) {
            let off_lots = |c: Vec2| m.lots.iter().any(|l| point_in_polygon(c, &l.outline));
            for r in pieces(detect::Px::Gravel, 8.0, &|_| false) {
                let mut g = area::Ground::new(area::GroundKind::Bare, r);
                g.surface = Some(area::StreetSurface::Gravel);
                bare.push(g);
            }
            bare.extend(pieces(detect::Px::Lawn, 12.0, &off_lots).into_iter().map(|r| area::Ground::new(area::GroundKind::Grass, r)));
        }
        let surveyed = m.lots.iter().any(|l| l.surveyed);
        let plots: Vec<&[Vec2]> = m.lots.iter().filter(|l| l.residential || !m.roads.iter().flat_map(|w| &w.points).any(|p| point_in_polygon(*p, &l.outline))).map(|l| l.outline.as_slice()).collect();
        let street = |c: Vec2| surveyed && m.roads.iter().any(|w| !w.service && crate::scene::dist_to_way(c, w) <= w.width * 0.5 + 8.0) && !plots.iter().any(|l| point_in_polygon(c, l));
        let least = if model { 4.0 } else { 400.0 };
        let paved = pieces(detect::Px::Paved, least, &|c| street(c) || !model && in_home_lot(m, c) || in_field(m, c));
        let edging = |r: &Vec<Vec2>| crate::reconcile::mean_width(r) < 1.3 && {
            let at_wall = r.iter().filter(|p| m.buildings.iter().any(|b| dist_to_boundary(&b.footprint, **p) < 1.6)).count();
            at_wall * 5 >= r.len() * 3
        };
        let paved: Vec<Vec<Vec2>> = paved.into_iter().filter(|r| !edging(r)).collect();
        m.areas.extend(paved.into_iter().map(|r| Area::new(AreaKind::Paved, r)));
        m.covered.extend(bare);
    }
    let mut crowns = Vec::new();
    let existing: Vec<Vec2> = m.props.iter().filter(|p| p.kind == PropKind::Tree).map(|p| p.pos).collect();
    for (p, r) in d.trees {
        if existing.iter().any(|q| q.dist(p) < 2.5) {
            continue;
        }
        if m.buildings.iter().any(|b| point_in_polygon(p, &b.footprint))
            || m.areas.iter().any(|ar| ar.kind == AreaKind::Water && point_in_polygon(p, &ar.polygon))
            || m.on_road(p)
        {
            continue;
        }
        m.props.push(Prop { kind: PropKind::Tree, pos: p });
        crowns.push((p, r, 0.0));
    }
    (d.classes, crowns)
}

fn give_faces(m: &mut Scene, fits: &[Option<crate::lidar::RoofFit>]) {
    let mut given = 0;
    for (b, fit) in m.buildings.iter_mut().zip(fits) {
        if b.roof.source == SourceKind::Register {
            continue;
        }
        let Some(fit) = fit.as_ref().filter(|_| b.roof_faces.is_empty()) else { continue };
        let local: Vec<Vec2> = b.footprint.iter().map(|p| Vec2::new(p.x - fit.centre.x, p.y - fit.centre.y)).collect();
        let Some(mut faces) = crate::roof_faces::build(&fit.cloud, &local) else { continue };
        for v in faces.iter_mut().flat_map(|f| &mut f.vertices) {
            v[0] += fit.centre.x;
            v[1] += fit.centre.y;
        }
        let eave = crate::roof_faces::eave(&faces, &b.footprint);
        let top = faces.iter().flat_map(|f| &f.vertices).map(|v| v[2]).fold(f32::MIN, f32::max);
        if eave < 1.8 {
            continue;
        }
        let flat = faces.iter().filter_map(|f| f.plane()).all(|p| p[0].hypot(p[1]) < 0.09);
        let shape = if flat {
            crate::scene::RoofShape::Flat
        } else {
            match b.roof.shape {
                crate::scene::RoofShape::Flat | crate::scene::RoofShape::Auto => crate::scene::RoofShape::Complex,
                s => s,
            }
        };
        let shape_set = b.set_roof_shape(SourceKind::Sensor, shape);
        b.set_ridge(SourceKind::Sensor, top);
        if b.eave.can_set(Attr::BuildingHeight, SourceKind::Sensor) {
            if !shape_set && b.roof.shape == crate::scene::RoofShape::Flat {
                let r = b.ridge.value.unwrap_or(top);
                b.eave = Claim::known(b.ridge.source, r);
                b.height = r;
            } else {
                b.set_eave(SourceKind::Sensor, if flat && shape_set { top } else { eave });
            }
        }
        if let Some(ridge) = b.ridge.value {
            if ridge < b.height {
                b.eave = Claim::default();
            } else {
                b.roof.rise_m = ridge - b.height;
            }
        }
        b.footprint = crate::roof_faces::parted(&faces, &b.footprint);
        b.roof_faces = faces;
        given += 1;
    }
    eprintln!("area_describer: roof faces built for {given} of {} buildings", m.buildings.len());
}

pub fn apply_lidar(m: &mut Scene, cloud: &crate::lidar::Cloud, g: &crate::lidar::Grids, crowns: &mut Vec<(Vec2, f32, f32)>, classes: Option<&ClassMap>, country: crate::models::Country) {
    use crate::lidar::{self, RoofShape as L};
    use crate::scene::{Fence, FenceMaterial, RoofShape};
    let photo_year: u32 = m.photo.date.get(..4).and_then(|y| y.parse().ok()).unwrap_or(0);
    let photo_newer = cloud.year > 0 && photo_year >= cloud.year + 3;
    let mut drop = vec![false; m.buildings.len()];
    for (bi, b) in m.buildings.iter().enumerate() {
        let area_m2 = signed_area(&b.footprint).abs();
        if matches!(b.source, SourceKind::FineModel | SourceKind::Overture) {
            let short = lidar::height_stats(g, &b.footprint).is_some_and(|(_, med, top)| med < 1.6 || top < 2.1);
            let veg = {
                let cells = g.cells_in(&b.footprint, Vec2::ZERO);
                !cells.is_empty() && cells.iter().filter(|&&c| g.veg[c]).count() * 2 > cells.len()
            };
            let c = centroid(&b.footprint);
            let on_drive = m.on_road(c) || m.yard_objects.iter().any(|y| y.kind == YardKind::Driveway && point_in_polygon(c, &y.outline));
            drop[bi] |= short || veg || on_drive || (photo_newer && area_m2 >= 20.0 && classes.is_some_and(|c| lawn_share(c, &b.footprint) > 0.6));
        } else if area_m2 >= 20.0 && b.source == SourceKind::Register && !m.photo.date.is_empty() && b.roof.colour.is_none() {
            drop[bi] |= lidar::height_stats(g, &b.footprint).is_some_and(|h| h.1 < 0.7);
        }
    }
    let keep: Vec<bool> = drop.iter().map(|d| !d).collect();
    if drop.iter().any(|d| *d) {
        m.retain_buildings(&keep);
    }
    let mut fits: Vec<Option<lidar::RoofFit>> = vec![None; m.buildings.len()];
    let mut used_eave = vec![f32::NAN; m.buildings.len()];
    for (bi, b) in m.buildings.iter_mut().enumerate() {
        if b.roof.source == SourceKind::Register { continue; }
        let fit = lidar::roof_of(cloud, g, &b.footprint).filter(|fit| {
            let house_like = fit.points >= 40 && (2.2..7.5).contains(&fit.eave_m) && fit.ridge_m - fit.eave_m <= 4.0;
            fit.points >= 20 && (fit.mask_cover >= 0.4 || house_like) && fit.ridge_m > 1.5 && fit.ridge_m < 80.0
        });
        let Some(fit) = fit else {
            if b.eave.can_set(Attr::BuildingHeight, SourceKind::Sensor) {
                if let Some((_, med, top)) = lidar::height_stats(g, &b.footprint) {
                    if (2.2..40.0).contains(&med) {
                        b.set_eave(SourceKind::Sensor, med);
                        b.set_ridge(SourceKind::Sensor, top.max(med));
                    }
                }
            }
            continue;
        };
        let shape = match fit.shape {
            L::Flat => RoofShape::Flat,
            L::Gabled => RoofShape::Gabled,
            L::Gambrel => RoofShape::Gambrel,
            L::Hipped => RoofShape::Hipped,
            L::Complex => RoofShape::Complex,
            L::Skillion => RoofShape::Skillion,
        };
        let eave = match fit.wing_eave_m {
            Some(e) if e > fit.eave_m && (b.kind == BuildingKind::Terrace || (b.kind == BuildingKind::House && fit.wing_share >= 0.45)) => e,
            _ => fit.eave_m,
        }
        .clamp(1.8, 60.0);
        let eave = match (!fit.plane_envelope && matches!(b.kind, BuildingKind::House | BuildingKind::Terrace) && eave < 4.5).then(|| upper_core_eave(g, &b.footprint, eave)).flatten() {
            Some(e) => e,
            None => eave,
        };
        b.set_ridge(SourceKind::Sensor, fit.ridge_m);
        if g.raster {
            b.set_eave(SourceKind::Sensor, eave);
            b.roof.rise_m = (fit.ridge_m - eave).clamp(0.0, 12.0);
        } else {
            let flat = shape == RoofShape::Flat || fit.ridge_m - eave < 0.3;
            if b.set_roof_shape(SourceKind::Sensor, if flat { RoofShape::Flat } else { shape }) {
                if flat {
                    b.set_eave(SourceKind::Sensor, fit.ridge_m.clamp(1.8, 80.0));
                    b.roof.rise_m = 0.0;
                } else {
                    b.set_eave(SourceKind::Sensor, eave);
                    b.roof.rise_m = (fit.ridge_m - eave).clamp(0.3, 12.0);
                    if let Some(d) = fit.ridge_dir { b.roof.ridge_dir = d; }
                }
            } else {
                if b.roof.ridge_dir.x.hypot(b.roof.ridge_dir.y) <= 0.1 {
                    if let Some(d) = fit.ridge_dir { b.roof.ridge_dir = d; }
                }
                if b.eave.can_set(Attr::BuildingHeight, SourceKind::Sensor) {
                    if b.roof.shape == RoofShape::Flat {
                        let r = b.ridge.value.unwrap();
                        b.eave = Claim::known(b.ridge.source, r);
                        b.height = r;
                    } else if shape == RoofShape::Flat {
                        b.eave = Claim::default();
                    } else {
                        b.set_eave(SourceKind::Sensor, eave);
                    }
                }
            }
        }
        if let Some(top) = b.ridge.value {
            if top < b.height { b.eave = Claim::default(); }
            else { b.roof.rise_m = top - b.height; }
        }
        b.ground_elevation_m = fit.ground_observed.then_some(fit.ground_z);
        used_eave[bi] = eave;
        fits[bi] = Some(fit);
    }
    apply_models(m, cloud, g, &fits, &used_eave, country);
    if !g.raster {
        give_faces(m, &fits);
    }
    plausible_buildings(m);
    let fps: Vec<&[Vec2]> = m.buildings.iter().map(|b| b.footprint.as_slice()).collect();
    let tops = lidar::trees(g, &fps);
    let photo_trees: Vec<usize> = (0..m.props.len()).filter(|&i| m.props[i].kind == PropKind::Tree).collect();
    let crown_of = |q: Vec2, crowns: &[(Vec2, f32, f32)]| crowns.iter().position(|c| (c.0.x - q.x).abs() < 0.01 && (c.0.y - q.y).abs() < 0.01);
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
    let mut drop_prop = vec![false; m.props.len()];
    for (k, &pi) in photo_trees.iter().enumerate() {
        let q = m.props[pi].pos;
        let ci = crown_of(q, crowns);
        match photo_match[k] {
            Some(ti) => {
                let t = &tops[ti];
                let mapped_tree = m.observed_trees.iter().any(|tree| (tree.position.x - q.x).hypot(tree.position.y - q.y) < 0.1);
                let position = if mapped_tree || m.on_road(t.pos) || m.buildings.iter().any(|b| point_in_polygon(t.pos, &b.footprint)) { q } else { t.pos };
                m.props[pi].pos = position;
                match ci {
                    Some(c) => {
                        crowns[c].0 = position;
                        crowns[c].1 = crowns[c].1.max(t.crown_radius_m);
                        crowns[c].2 = t.height_m;
                    }
                    None => crowns.push((position, t.crown_radius_m, t.height_m)),
                }
            }
            None => {
                if m.observed_trees.iter().any(|tree| (tree.position.x - q.x).hypot(tree.position.y - q.y) < 0.1) { continue; }
                let r = ci.map_or(2.5, |c| crowns[c].1);
                let split = tops.iter().any(|t| (t.pos.x - q.x).hypot(t.pos.y - q.y) + r <= t.crown_radius_m);
                let tall = canopy_max(q, (r * 0.6).max(1.0));
                if split {
                    drop_prop[pi] = true;
                } else if tall >= 4.0 {
                    if let Some(c) = ci {
                        crowns[c].2 = tall;
                    }
                } else if g.density >= 1.0 && !(photo_newer && r >= 2.5) {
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
        let blocked = m.buildings.iter().any(|b| point_in_polygon(t.pos, &b.footprint))
            || m.areas.iter().any(|a| a.kind == AreaKind::Water && point_in_polygon(t.pos, &a.polygon))
            || m.on_road(t.pos);
        if blocked || t.height_m < 3.0 {
            continue;
        }
        m.props.push(Prop { kind: PropKind::Tree, pos: t.pos });
        crowns.push((t.pos, t.crown_radius_m, t.height_m));
    }
    if !cloud.raster {
        let lines = lidar::fences(cloud, g, &fps);
        let lot_edges: Vec<(Vec2, Vec2)> = m.lots.iter().flat_map(|l| (0..l.outline.len()).map(move |i| (l.outline[i], l.outline[(i + 1) % l.outline.len()]))).collect();
        for fl in lines {
            if fl.points.len() < 2 || fl.length() < if g.density < 6.0 { 5.0 } else { 2.0 } {
                continue;
            }
            let (mut a, mut b) = (fl.points[0], fl.points[fl.points.len() - 1]);
            let on_lot = lot_edges.iter().find(|(p, q)| along_line(a, b, *p, *q)).copied();
            if let Some((p, q)) = on_lot {
                a = nearest_on_segment(a, p, q);
                b = nearest_on_segment(b, p, q);
            }
            if fl.hedge && on_lot.is_none() && !lot_edges.is_empty() {
                continue;
            }
            let inb = |v: Vec2| v.x >= 0.0 && v.y >= 0.0 && v.x <= m.width && v.y <= m.height;
            if !inb(a) || !inb(b) || a.dist(b) < 1.5 {
                continue;
            }
            let mid = (a + b) * 0.5;
            if in_field(m, mid) || m.areas.iter().any(|ar| ar.kind == AreaKind::Field && dist_to_boundary(&ar.polygon, mid) < 3.0) {
                continue;
            }
            let in_park = m.areas.iter().any(|ar| ar.kind == AreaKind::Park && point_in_polygon(mid, &ar.polygon)) && !m.lots.iter().any(|l| dist_to_boundary(&l.outline, mid) < 3.0);
            if in_park || m.fences.iter().any(|f| f.points.windows(2).any(|w| along_line(a, b, w[0], w[1]))) {
                continue;
            }
            if m.buildings.iter().any(|bd| crosses(a, b, &bd.footprint)) {
                continue;
            }
            let h = fl.height_m.clamp(0.6, 2.6);
            if fl.hedge {
                m.fences.push(Fence { points: vec![a, b], height: h.max(1.0), material: FenceMaterial::Hedge, source: SourceKind::Sensor, form: None, colour: None, base: None });
            } else {
                m.fences.push(Fence { points: vec![a, b], height: h, material: FenceMaterial::Unknown, source: SourceKind::Sensor, form: None, colour: None, base: None });
            }
        }
    }
    for (pts, h) in lidar::retaining_walls(g, &fps) {
        let (a, b) = (pts[0], pts[pts.len() - 1]);
        let mid = Vec2::new((a.x + b.x) * 0.5, (a.y + b.y) * 0.5);
        let wet = m.areas.iter().any(|ar| ar.kind == AreaKind::Water && crate::scene::dist_to_boundary(&ar.polygon, mid) < 3.0);
        let on_road = m.roads.iter().any(|w| crate::scene::dist_to_way(mid, w) < w.width * 0.5 + 1.0);
        if !wet && !on_road && !m.fences.iter().any(|f| f.points.windows(2).any(|w| along_line(a, b, w[0], w[1]))) {
            m.fences.push(Fence { points: pts, height: h, material: FenceMaterial::Retaining, source: SourceKind::Sensor, form: None, colour: None, base: None });
        }
    }
    if g.density >= 2.0 {
        m.yard_objects.retain(|y| {
            if y.source != SourceKind::FineModel || !matches!(y.kind, YardKind::HotTub | YardKind::Deck) {
                return true;
            }
            let Some((_, med, _)) = lidar::height_stats(g, &y.outline) else { return true };
            match y.kind {
                YardKind::HotTub => !(1.4..2.5).contains(&med),
                _ => !(med < 0.12 || (1.4..2.5).contains(&med)),
            }
        });
    }
    add_lidar_outbuildings(m, g, classes, photo_newer);
    if let Some(classes) = classes { add_low_woody(m, g, cloud, classes, crowns); }
    add_lidar_woods(m, g);
    measure_mapped_fences(m, g);
    measure_bridges(m, cloud, g);
}

fn lawn_share(classes: &ClassMap, fp: &[Vec2]) -> f32 {
    let (lo, hi) = bbox(fp);
    let (mut n, mut lawn) = (0, 0);
    for k in 0..400 {
        let p = Vec2::new(lo.x + (hi.x - lo.x) * ((k % 20) as f32 + 0.5) / 20.0, lo.y + (hi.y - lo.y) * ((k / 20) as f32 + 0.5) / 20.0);
        if point_in_polygon(p, fp) {
            n += 1;
            lawn += (classes.class_at(p) == Some(detect::Px::Lawn)) as i32;
        }
    }
    lawn as f32 / n.max(1) as f32
}

fn add_low_woody(m: &mut Scene, g: &crate::lidar::Grids, cloud: &crate::lidar::Cloud, classes: &ClassMap, crowns: &[(Vec2, f32, f32)]) {
    if cloud.raster && !classes.has_nir { return; }
    let mut veg_n = vec![0u16; g.w * g.h];
    let mut non_ground = vec![0u16; g.w * g.h];
    for p in &cloud.points {
        if let Some(c) = g.cell_of(p.x, p.y) {
            if matches!(p.class, 3..=5) {
                veg_n[c] = veg_n[c].saturating_add(1);
                non_ground[c] = non_ground[c].saturating_add(1);
            } else if !matches!(p.class, 2 | 7 | 18) && g.ground_seen[c] && p.z - g.dtm[c] >= 0.25 {
                non_ground[c] = non_ground[c].saturating_add(1);
            }
        }
    }
    let blocked = |p: Vec2| {
        m.buildings.iter().any(|b| point_in_polygon(p, &b.footprint) || dist_to_boundary(&b.footprint, p) < 2.0 * g.cell)
            || m.roads.iter().chain(&m.alleys).chain(&m.paths).any(|w| crate::scene::dist_to_way(p, w) <= w.width * 0.5 + 0.4)
            || m.areas.iter().any(|a| matches!(a.kind, AreaKind::Paved | AreaKind::Water) && point_in_polygon(p, &a.polygon))
            || m.yard_objects.iter().any(|y| matches!(y.kind, YardKind::Driveway | YardKind::Patio | YardKind::Pool | YardKind::HotTub | YardKind::Deck) && point_in_polygon(p, &y.outline))
    };
    let mask: Vec<bool> = (0..g.w * g.h).map(|c| {
        let p = g.centre(c);
        let veg_ok = cloud.raster || (veg_n[c] > 0 && veg_n[c] as u32 * 2 >= non_ground[c] as u32);
        p.x >= 0.0 && p.y >= 0.0 && p.x < m.width && p.y < m.height && g.ground_seen[c] && veg_ok
            && (0.45..=2.5).contains(&g.ndsm[c]) && classes.class_at(p) == Some(detect::Px::Canopy)
            && !crowns.iter().any(|(q, r, _)| q.dist(p) <= *r)
            && !blocked(p)
    }).collect();
    for cells in crate::raster::components(g.w, g.h, &mask, None, false, 1) {
        if cells.len() as f32 * g.cell * g.cell < if cloud.raster { 4.0 } else { 1.5 } { continue; }
        let Some(outline) = trace_outline(&cells, g.w, g.cell, Vec2::new(g.ox, g.oy)) else { continue };
        if signed_area(&outline).abs() > cells.len() as f32 * g.cell * g.cell * 1.25 { continue; }
        let mut heights: Vec<_> = cells.iter().map(|c| g.ndsm[*c]).collect();
        heights.sort_unstable_by(f32::total_cmp);
        let height_m = heights[heights.len() * 3 / 4];
        m.yard_objects.push(crate::scene::YardObject { kind: YardKind::Shrub, outline, height_m, source: SourceKind::Sensor, colour: None, surface: None });
    }
}

fn add_lidar_outbuildings(m: &mut Scene, g: &crate::lidar::Grids, classes: Option<&ClassMap>, photo_newer: bool) {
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
    let is_flat = |c: usize, tol: f32, strict: bool| -> bool {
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
                if strict && v < 0.1 {
                    continue;
                }
                if (v - z).abs() <= tol {
                    level += 1;
                } else if strict {
                    return false;
                }
            }
        }
        level >= 5
    };
    let surveyed = m.lots.iter().any(|l| l.surveyed);
    let open = |p: Vec2| -> bool {
        (!surveyed || m.lots.iter().any(|l| point_in_polygon(p, &l.outline)))
            && !m.areas.iter().any(|a| a.ground.is_some() && matches!(a.kind, AreaKind::Park) && point_in_polygon(p, &a.polygon))
            && p.x > 0.5
            && p.y > 0.5
            && p.x < m.width - 0.5
            && p.y < m.height - 0.5
            && !m.roads.iter().chain(&m.alleys).any(|wy| crate::scene::dist_to_way(p, wy) < wy.width * 0.5 + wy.verge_m + wy.walk_m + 0.5)
            && !m.yard_objects.iter().any(|y| matches!(y.kind, YardKind::Driveway | YardKind::Pool) && point_in_polygon(p, &y.outline))
            && !m.areas.iter().any(|a| matches!(a.kind, AreaKind::Water | AreaKind::Field) && point_in_polygon(p, &a.polygon))
    };
    let mut kind = vec![0u32; n];
    for c in 0..n {
        if by_building[c] {
            continue;
        }
        let z = g.ndsm[c];
        let k = if (2.0..4.5).contains(&z) && (g.building[c] || (z >= 2.2 && !g.veg[c] && is_flat(c, 0.25, true))) {
            1
        } else if (0.3..1.2).contains(&z) && !g.building[c] && is_flat(c, 0.3, false) {
            2
        } else {
            0
        };
        if k > 0 && open(g.centre(c)) {
            kind[c] = k;
        }
    }
    let on: Vec<bool> = kind.iter().map(|&k| k != 0).collect();
    let mut sheds = Vec::new();
    let mut decks = Vec::new();
    for comp in crate::raster::components(w, h, &on, Some(&kind), false, 1) {
        let k = kind[comp[0]];
        let area = comp.len() as f32 * g.cell * g.cell;
        match k {
            1 if (7.0..=40.0).contains(&area) => sheds.push(comp),
            2 if (2.5..=40.0).contains(&area) && comp.iter().any(|&c| near_home[c]) => decks.push(comp),
            _ => {}
        }
    }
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
        if !poly.iter().all(inb) || m.buildings.iter().any(|b| point_in_polygon(c, &b.footprint) || b.footprint.iter().any(|q| point_in_polygon(*q, &poly))) || share_on_buildings(m, &poly) > 0.25
            || m.railways.iter().any(|w| crate::scene::dist_to_way(c, w) <= w.width * 0.5 + 4.0) {
            continue;
        }
        let area = signed_area(&poly).abs();
        let (s0, s1) = (poly[0].dist(poly[1]), poly[1].dist(poly[2]));
        if s0.min(s1) < 1.6 || s0.max(s1) > 4.0 * s0.min(s1) {
            continue;
        }
        let kind = if area >= 18.0 { BuildingKind::Garage } else { BuildingKind::Shed };
        let mut b = Building::new(kind, poly, z.clamp(2.0, 4.5));
        b.source = SourceKind::Sensor;
        b.eave = Claim::known(SourceKind::Sensor, b.height);
        m.buildings.push(b);
    }
    for comp in decks {
        let (poly, z) = rect(&comp);
        let c = centroid(&poly);
        if !poly.iter().all(inb) || m.buildings.iter().any(|b| point_in_polygon(c, &b.footprint)) {
            continue;
        }
        if let Some(pool) = above_ground_pool(&comp, &poly, z, g, classes) {
            if m.yard_objects.iter().any(|y| y.kind == YardKind::Pool && point_in_polygon(c, &y.outline)) {
                continue;
            }
            let drop_water: Vec<Vec<Vec2>> = m.yard_objects.iter()
                .filter(|y| y.source == SourceKind::FineModel && matches!(y.kind, YardKind::Pool | YardKind::HotTub) && point_in_polygon(c, &y.outline))
                .map(|y| y.outline.clone())
                .collect();
            m.yard_objects.retain(|y| !(y.source == SourceKind::FineModel && point_in_polygon(c, &y.outline)));
            m.areas.retain(|a| a.kind != AreaKind::Water || !drop_water.contains(&a.polygon));
            m.areas.push(Area::new(AreaKind::Water, pool.clone()));
            m.yard_objects.push(crate::scene::YardObject { kind: YardKind::Pool, outline: pool, height_m: z.clamp(0.7, 1.6), source: SourceKind::Sensor, colour: None, surface: None });
            continue;
        }
        if let (true, Some(cl), true) = (photo_newer, classes, z >= 0.8) {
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
        let flat_guess = |y: &crate::scene::YardObject| y.source == SourceKind::FineModel && matches!(y.kind, YardKind::Patio | YardKind::GardenBed) && point_in_polygon(c, &y.outline);
        if m.yard_objects.iter().any(|y| point_in_polygon(c, &y.outline) && !flat_guess(y)) {
            continue;
        }
        m.yard_objects.retain(|y| !flat_guess(y));
        m.yard_objects.push(crate::scene::YardObject { kind: YardKind::Deck, outline: poly, height_m: z.clamp(0.3, 1.2), source: SourceKind::Sensor, colour: None, surface: None });
    }
}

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

fn apply_models(m: &mut Scene, cloud: &crate::lidar::Cloud, g: &crate::lidar::Grids, fits: &[Option<crate::lidar::RoofFit>], used_eave: &[f32], country: crate::models::Country) {
    use crate::models::{self, feature_index as fi, Context};
    use crate::scene::RoofShape;
    let rows: Vec<Vec<f32>> = m.buildings.iter().enumerate().map(|(bi, b)| {
        models::features(cloud, g, &b.footprint, fits[bi].as_ref(), Context { country, kind: b.kind, eave: used_eave[bi], cut: 5.55 })
    }).collect();
    models::dump(&m.buildings.iter().zip(&rows).map(|(b, r)| (b.footprint.clone(), b.kind, r.clone())).collect::<Vec<_>>());
    if let Some(rm) = models::roof_model().filter(|_| !g.raster) {
        for (bi, b) in m.buildings.iter_mut().enumerate() {
            if !b.roof_faces.is_empty() || !b.can_set_roof_shape(SourceKind::Sensor) || fits[bi].as_ref().is_some_and(|fit| fit.plane_envelope) { continue; }
            let row = &rows[bi];
            if fits[bi].is_none() && (!row[fi("n_pts")].is_finite() || row[fi("n_pts")] < 20.0) {
                continue;
            }
            let Some(shape) = models::shape_of_class(rm.best_class_row(row)) else { continue };
            if let Some(fit) = &fits[bi] {
                if shape == RoofShape::Flat {
                    b.set_ridge(SourceKind::Sensor, fit.ridge_m.clamp(1.8, 80.0));
                    if b.eave.can_set(Attr::BuildingHeight, SourceKind::Sensor) {
                        let r = b.ridge.value.unwrap_or(fit.ridge_m.clamp(1.8, 80.0));
                        b.eave = Claim::known(b.ridge.source, r);
                        b.height = r;
                    }
                    b.roof.rise_m = 0.0;
                } else if b.roof.shape == RoofShape::Flat {
                    let low = row[fi("roof_h25")];
                    let top = b.ridge.value.unwrap_or(fit.ridge_m);
                    let eave = if low.is_finite() { low.min(top - 0.3) } else { top - 0.3 }.clamp(1.8, 60.0);
                    b.set_eave(SourceKind::Sensor, eave);
                    b.roof.rise_m = (top - b.height).clamp(0.3, 12.0);
                }
            } else if shape == RoofShape::Flat {
                b.roof.rise_m = 0.0;
                if b.eave.is_known() && b.ridge.can_set(Attr::BuildingHeight, SourceKind::Sensor) {
                    b.ridge = Claim::known(b.eave.source, b.height);
                }
            }
            b.set_roof_shape(SourceKind::Sensor, shape);
        }
    }
}

fn upper_core_eave(g: &crate::lidar::Grids, fp: &[Vec2], eave: f32) -> Option<f32> {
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
    let walled = edge >= 8 && (steps as f32) >= 0.3 * edge as f32;
    let mut inner: Vec<f32> = set.iter().copied().filter(|&c| dist_to_boundary(fp, g.centre(c)) >= 1.5 && point_in_polygon(g.centre(c), fp)).map(|c| g.ndsm[c]).collect();
    inner.sort_by(|a, b| a.total_cmp(b));
    let band = |lo: f32, hi: f32| -> Option<f32> {
        let mut v: Vec<f32> = set
            .iter()
            .copied()
            .filter(|&c| point_in_polygon(g.centre(c), fp) && (lo..hi).contains(&dist_to_boundary(fp, g.centre(c))))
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

fn mask_rects(mask: &[bool], w: usize, h: usize, cell: f32, origin: Vec2, min_m2: f32) -> Vec<Vec<Vec2>> {
    let mut keep = vec![false; w * h];
    let mut hulls: Vec<Vec<Vec2>> = Vec::new();
    for comp in crate::raster::components(w, h, mask, None, false, 1) {
        if comp.len() as f32 * cell * cell >= min_m2 {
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
            } else if let Some(ring) = trace_outline(&comp, w, cell, origin) {
                hulls.push(ring);
            } else {
                for c in comp {
                    keep[c] = true;
                }
            }
        }
    }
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

pub fn drop_duplicate_buildings(m: &mut Scene) -> usize {
    let n = m.buildings.len();
    let mut drop = vec![false; n];
    let boxes: Vec<(Vec2, Vec2)> = m.buildings.iter().map(|b| bbox(&b.footprint)).collect();
    let areas: Vec<f32> = m.buildings.iter().map(|b| signed_area(&b.footprint).abs()).collect();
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
            if area::geom::overlap_ratio(&m.buildings[i].footprint, &m.buildings[j].footprint, 16) >= 0.7 {
                drop[i] = true;
                break;
            }
        }
    }
    let gone = drop.iter().filter(|d| **d).count();
    if gone > 0 {
        let keep: Vec<bool> = drop.iter().map(|d| !*d).collect();
        m.retain_buildings(&keep);
    }
    gone
}

pub fn join_home_halves(m: &mut Scene) -> usize {
    let mut joined = 0;
    for li in 0..m.lots.len() {
        if !m.lots[li].residential {
            continue;
        }
        let on: Vec<usize> = (0..m.buildings.len())
            .filter(|&bi| matches!(m.buildings[bi].kind, BuildingKind::House | BuildingKind::Terrace))
            .filter(|&bi| point_in_polygon(centroid(&m.buildings[bi].footprint), &m.lots[li].outline))
            .collect();
        let [a, b] = on[..] else { continue };
        if !crate::build::shares_wall(&m.buildings[a].footprint, &m.buildings[b].footprint, 6) {
            continue;
        }
        let (big, small) = if signed_area(&m.buildings[a].footprint).abs() >= signed_area(&m.buildings[b].footprint).abs() { (a, b) } else { (b, a) };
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

pub fn retype_common_outbuildings(m: &mut Scene) -> usize {
    let mut n = 0;
    for li in 0..m.lots.len() {
        if !m.lots[li].residential {
            continue;
        }
        let on: Vec<usize> = (0..m.buildings.len())
            .filter(|&bi| matches!(m.buildings[bi].kind, BuildingKind::House | BuildingKind::Terrace))
            .filter(|&bi| point_in_polygon(centroid(&m.buildings[bi].footprint), &m.lots[li].outline))
            .collect();
        if on.len() < 4 {
            continue;
        }
        for &bi in &on {
            let b = &m.buildings[bi];
            let small = signed_area(&b.footprint).abs() <= 120.0 && b.storeys <= 1 && b.height <= 3.8;
            let alone = !on.iter().any(|&o| o != bi && crate::build::shares_wall(&b.footprint, &m.buildings[o].footprint, 6));
            if small && alone {
                m.buildings[bi].kind = BuildingKind::Garage;
                n += 1;
            }
        }
    }
    n
}

fn in_home_lot(m: &Scene, p: Vec2) -> bool {
    m.lots.iter().any(|l| l.residential && point_in_polygon(p, &l.outline))
}

fn measure_mapped_fences(m: &mut Scene, g: &crate::lidar::Grids) -> usize {
    if g.raster {
        return 0;
    }
    let mut n = 0;
    for f in m.fences.iter_mut().filter(|f| f.source == SourceKind::Osm && f.material != crate::scene::FenceMaterial::Hedge) {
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

fn measure_bridges(m: &mut Scene, cloud: &crate::lidar::Cloud, g: &crate::lidar::Grids) -> usize {
    if g.raster {
        return 0;
    }
    let mut n = 0;
    for w in m.paths.iter_mut().chain(&mut m.roads).chain(&mut m.alleys).filter(|w| w.bridge) {
        let mut cells: std::collections::BTreeMap<usize, f32> = Default::default();
        for p in cloud.points.iter().filter(|p| p.class == crate::lidar::class::BRIDGE) {
            if crate::scene::dist_to_way(Vec2::new(p.x, p.y), w) > w.width * 0.5 { continue; }
            let Some(c) = g.cell_of(p.x, p.y) else { continue };
            if !p.z.is_finite() { continue; }
            cells.entry(c).and_modify(|v| *v = v.min(p.z)).or_insert(p.z);
        }
        if cells.len() >= 3 {
            let mut hs: Vec<_> = cells.into_values().collect();
            hs.sort_by(|a, b| a.total_cmp(b));
            w.deck_elevation_m = Some(hs[hs.len() / 2]);
            n += 1;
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
            if m.lots.iter().any(|l| point_in_polygon(c, &l.outline)) || m.areas.iter().any(|a| a.ground.is_some() && point_in_polygon(c, &a.polygon)) || m.buildings.iter().any(|b| point_in_polygon(c, &b.footprint)) {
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
        m.areas.push(Area::new(AreaKind::Wood, r));
    }
    n
}

fn in_field(m: &Scene, p: Vec2) -> bool {
    m.areas.iter().any(|a| a.kind == AreaKind::Field && point_in_polygon(p, &a.polygon))
}

fn share_on_buildings(m: &Scene, poly: &[Vec2]) -> f32 {
    let (lo, hi) = bbox(poly);
    let near: Vec<&Building> = m.buildings.iter().filter(|b| b.footprint.iter().any(|q| q.x > lo.x - 30.0 && q.x < hi.x + 30.0 && q.y > lo.y - 30.0 && q.y < hi.y + 30.0)).collect();
    let (mut n, mut on) = (0usize, 0usize);
    let mut y = lo.y + 0.125;
    while y < hi.y {
        let mut x = lo.x + 0.125;
        while x < hi.x {
            let p = Vec2::new(x, y);
            if point_in_polygon(p, poly) {
                n += 1;
                on += near.iter().any(|b| point_in_polygon(p, &b.footprint)) as usize;
            }
            x += 0.25;
        }
        y += 0.25;
    }
    on as f32 / n.max(1) as f32
}

fn along_line(a: Vec2, b: Vec2, p: Vec2, q: Vec2) -> bool {
    let (u, v) = (b - a, q - p);
    let (lu, lv) = (u.len(), v.len());
    if lu < 1e-3 || lv < 1e-3 {
        return false;
    }
    let cos = (u.dot(v) / (lu * lv)).abs();
    cos > 0.966 && dist_seg(a, p, q) < 2.5 && dist_seg(b, p, q) < 2.5
}

fn crosses(a: Vec2, b: Vec2, poly: &[Vec2]) -> bool {
    (1..10).any(|k| point_in_polygon(a.lerp(b, k as f32 / 10.0), poly))
}

fn slice_along_min(poly: &[Vec2], ax: Vec2, lo: f32, hi: f32, min_m2: f32) -> Option<Vec<Vec2>> {
    let p = clip_half_plane(&clip_half_plane(poly, ax * hi, -ax), ax * lo, ax);
    (p.len() >= 3 && signed_area(&p).abs() >= min_m2).then_some(p)
}

fn clip_face_half_plane(verts: &[[f32; 3]], origin: Vec2, normal: Vec2) -> Vec<[f32; 3]> {
    if verts.len() < 3 {
        return Vec::new();
    }
    let side = |v: [f32; 3]| (v[0] - origin.x) * normal.x + (v[1] - origin.y) * normal.y;
    let mut out = Vec::new();
    for i in 0..verts.len() {
        let (a, b) = (verts[i], verts[(i + 1) % verts.len()]);
        let (da, db) = (side(a), side(b));
        let lerp = || {
            let t = (da / (da - db)).clamp(0.0, 1.0);
            [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
        };
        match (da >= 0.0, db >= 0.0) {
            (true, true) => out.push(b),
            (true, false) => out.push(lerp()),
            (false, true) => {
                out.push(lerp());
                out.push(b);
            }
            (false, false) => {}
        }
    }
    out.dedup_by(|a, b| (a[0] - b[0]).hypot(a[1] - b[1]) < 1e-4 && (a[2] - b[2]).abs() < 1e-4);
    if out.len() > 1 && (out[0][0] - out[out.len() - 1][0]).hypot(out[0][1] - out[out.len() - 1][1]) < 1e-4 && (out[0][2] - out[out.len() - 1][2]).abs() < 1e-4 {
        out.pop();
    }
    out
}

fn face_area_3d(v: &[[f32; 3]]) -> f32 {
    if v.len() < 3 {
        return 0.0;
    }
    let o = v[0];
    let mut s = [0.0f32; 3];
    for i in 1..v.len() - 1 {
        let a = [v[i][0] - o[0], v[i][1] - o[1], v[i][2] - o[2]];
        let b = [v[i + 1][0] - o[0], v[i + 1][1] - o[1], v[i + 1][2] - o[2]];
        s[0] += a[1] * b[2] - a[2] * b[1];
        s[1] += a[2] * b[0] - a[0] * b[2];
        s[2] += a[0] * b[1] - a[1] * b[0];
    }
    0.5 * (s[0] * s[0] + s[1] * s[1] + s[2] * s[2]).sqrt()
}

fn slice_face_along(face: &area::RoofFace, ax: Vec2, lo: f32, hi: f32) -> Option<area::RoofFace> {
    let v = clip_face_half_plane(&clip_face_half_plane(&face.vertices, ax * hi, -ax), ax * lo, ax);
    let area2d = |pts: &[[f32; 3]]| signed_area(&pts.iter().map(|p| Vec2::new(p[0], p[1])).collect::<Vec<_>>()).abs();
    let non_vertical = area2d(&face.vertices) >= 0.05;
    (v.len() >= 3 && face_area_3d(&v) >= 0.05 && (!non_vertical || area2d(&v) >= 0.05)).then_some(area::RoofFace { vertices: v })
}

fn long_axis(f: &[Vec2]) -> Vec2 {
    area::geom::min_rect(f).map_or(Vec2::new(1.0, 0.0), |(_, _, _, a)| Vec2::new(a.cos(), a.sin()))
}

const ROW_UNIT_M: f32 = 7.0;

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
        if signed_area(&b.footprint).abs() < 60.0 {
            continue;
        }
        let mut pieces: Vec<(Vec<Vec2>, f32, f32)> = Vec::new();
        let ax = long_axis(&b.footprint);
        let along = |v: Vec2| v.dot(ax);
        let (flo, fhi) = bbox(&b.footprint);
        let near: Vec<usize> = (0..homes.len())
            .filter(|&li| {
                let (lo, hi) = bbox(&homes[li]);
                !(lo.x > fhi.x || flo.x > hi.x || lo.y > fhi.y || flo.y > hi.y)
            })
            .collect();
        let mut per: Vec<(usize, f32, f32)> = vec![(0, f32::MAX, f32::MIN); near.len()];
        let mut total = 0usize;
        let mut y = flo.y + 0.25;
        while y < fhi.y {
            let mut x = flo.x + 0.25;
            while x < fhi.x {
                let q = Vec2::new(x, y);
                if point_in_polygon(q, &b.footprint) {
                    total += 1;
                    if let Some(k) = near.iter().position(|&li| point_in_polygon(q, &homes[li])) {
                        let a = along(q);
                        per[k] = (per[k].0 + 1, per[k].1.min(a), per[k].2.max(a));
                    }
                }
                x += 0.5;
            }
            y += 0.5;
        }
        let biggest = per.iter().map(|p| p.0).max().unwrap_or(0);
        let mut spans: Vec<(f32, f32)> = per.iter().filter(|p| p.0 as f32 * 0.25 >= 15.0 && p.0 * 4 >= biggest).map(|p| (p.1, p.2)).collect();
        spans.sort_by(|a, b| a.0.total_cmp(&b.0));
        let in_lots: usize = per.iter().filter(|p| p.0 as f32 * 0.25 >= 15.0 && p.0 * 4 >= biggest).map(|p| p.0).sum();
        let (r0, r1) = b.footprint.iter().fold((f32::MAX, f32::MIN), |(a, z), &p| (a.min(along(p)), z.max(along(p))));
        let units: Vec<(f32, f32)> = {
            let mut s: Vec<(f32, f32)> = per
                .iter()
                .zip(&near)
                .filter(|(p, li)| p.0 as f32 * 0.25 >= 4.0 && p.0 * 4 >= biggest && signed_area(&homes[**li]).abs() < 250.0)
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
            let mut edges = vec![r0 - 1.0];
            edges.extend(spans.windows(2).map(|w| (w[0].1 + w[1].0) / 2.0));
            edges.push(r1 + 1.0);
            for w in edges.windows(2) {
                if let Some(p) = slice_along_min(&b.footprint, ax, w[0], w[1], 10.0) {
                    pieces.push((p, w[0], w[1]));
                }
            }
        }
        if pieces.len() < 2 {
            pieces.clear();
            let c = centroid(&b.footprint);
            let in_home = homes.iter().any(|l| point_in_polygon(c, l));
            let perp = ax.perp();
            let (w0, w1) = b.footprint.iter().fold((f32::MAX, f32::MIN), |(a, z), &p| (a.min(p.dot(perp)), z.max(p.dot(perp))));
            let (len, wid) = (r1 - r0, w1 - w0);
            let row_kind = matches!(b.kind, BuildingKind::Other | BuildingKind::Apartments | BuildingKind::Terrace);
            if in_home && row_kind && len >= 18.0 && len >= 1.8 * wid && wid <= 14.0 {
                let k = (len / ROW_UNIT_M).round().max(2.0) as usize;
                for i in 0..k {
                    let (a, z) = (r0 + len * i as f32 / k as f32, r0 + len * (i + 1) as f32 / k as f32);
                    if let Some(p) = slice_along_min(&b.footprint, ax, a, z, 10.0) {
                        pieces.push((p, a, z));
                    }
                }
            }
        }
        if pieces.len() < 2 {
            continue;
        }
        let mut slice_ids = Vec::with_capacity(pieces.len());
        for (i, (p, lo, hi)) in pieces.into_iter().enumerate() {
            let mut u = b.clone();
            u.footprint = p;
            u.holes = b.holes.iter().filter_map(|h| slice_along_min(h, ax, lo, hi, 1.0)).collect();
            u.roof_faces = b.roof_faces.iter().filter_map(|f| slice_face_along(f, ax, lo, hi)).collect();
            u.kind = BuildingKind::Terrace;
            if i == 0 {
                m.buildings[bi] = u;
                slice_ids.push(bi);
            } else {
                slice_ids.push(m.buildings.len());
                m.buildings.push(u);
            }
        }
        for s in m.stores.iter_mut().filter(|s| s.building as usize == bi) {
            let at = s.entrance.unwrap_or(s.pos);
            let target = slice_ids.iter().copied()
                .find(|&si| point_in_polygon(at, &m.buildings[si].footprint))
                .or_else(|| slice_ids.iter().copied().min_by(|&a, &b| dist_to_boundary(&m.buildings[a].footprint, at).total_cmp(&dist_to_boundary(&m.buildings[b].footprint, at))));
            if let Some(si) = target {
                s.building = si as u32;
            }
        }
    }
    for lot in &homes {
        let on: Vec<usize> = (0..m.buildings.len())
            .filter(|&bi| !matches!(m.buildings[bi].kind, BuildingKind::Shed | BuildingKind::Garage))
            .filter(|&bi| point_in_polygon(centroid(&m.buildings[bi].footprint), lot))
            .collect();
        if let [bi] = on[..] {
            let b = &mut m.buildings[bi];
            if b.kind == BuildingKind::Other && b.height <= 12.0 && signed_area(&b.footprint).abs() < 700.0 {
                b.kind = BuildingKind::House;
            }
        }
    }
}

fn plausible_buildings(m: &mut Scene) {
    let area = |b: &crate::scene::Building| crate::scene::signed_area(&b.footprint).abs();
    for b in m.buildings.iter_mut().filter(|b| b.eave.is_known()) {
        let cap = (((b.height + 0.8) / 2.6).floor() as u8).max(1);
        if b.storeys > cap {
            b.storeys = cap;
        }
        if let Some(s) = &mut b.observed_storeys.value {
            if *s > cap as f32 {
                *s = cap as f32;
            }
        }
        if b.kind == BuildingKind::Apartments && b.height < 3.6 && area(b) < 150.0 {
            b.kind = BuildingKind::Garage;
            b.storeys = 1;
            b.observed_storeys.value = b.observed_storeys.value.map(|_| 1.0);
        }
    }
    let fps: Vec<Vec<Vec2>> = m.buildings.iter().map(|b| b.footprint.clone()).collect();
    for (bi, b) in m.buildings.iter_mut().enumerate() {
        let alone = fps.iter().enumerate().all(|(k, fp)| k == bi || fp.iter().all(|q| crate::scene::dist_to_boundary(&b.footprint, *q) > 1.0));
        if alone && matches!(b.kind, BuildingKind::House | BuildingKind::Shed | BuildingKind::Garage) && area(b) < 60.0 && b.height > 9.0 {
            b.height = 2.8;
            b.storeys = 1;
            b.observed_storeys = Claim::default();
            b.eave = Claim::default();
            b.ridge = Claim::default();
            b.roof.rise_m = b.roof.rise_m.min(2.0);
        }
    }
    let rows: Vec<(Vec<Vec2>, f32)> = m.buildings.iter().filter(|b| b.kind == BuildingKind::Terrace && b.eave.is_known()).map(|b| (b.footprint.clone(), b.height)).collect();
    for b in m.buildings.iter_mut().filter(|b| b.kind == BuildingKind::Other && b.eave.is_known()) {
        let a = area(b);
        if !(150.0..=1200.0).contains(&a) || !(4.5..=11.0).contains(&b.height) {
            continue;
        }
        let near_row = rows.iter().any(|(fp, h)| {
            (h - b.height).abs() <= 1.5 && fp.iter().any(|q| crate::scene::dist_to_boundary(&b.footprint, *q) <= 20.0)
        });
        if near_row {
            b.kind = BuildingKind::Terrace;
        }
    }
}

fn trace_outline(comp: &[usize], w: usize, cell: f32, origin: Vec2) -> Option<Vec<Vec2>> {
    let loops = crate::raster::trace_loops(w, comp);
    let area = |r: &[(i32, i32)]| (0..r.len()).map(|k| (r[k].0 as i64 * r[(k + 1) % r.len()].1 as i64 - r[(k + 1) % r.len()].0 as i64 * r[k].1 as i64) as f64).sum::<f64>() * 0.5;
    let outer = loops.into_iter().filter(|r| r.len() >= 4).max_by(|a, b| area(a).total_cmp(&area(b)))?;
    let pts: Vec<Vec2> = outer.iter().map(|&(x, y)| Vec2::new(origin.x + x as f32 * cell, origin.y + y as f32 * cell)).collect();
    let simple = simplify_ring(&pts, cell * 0.8);
    (simple.len() >= 3 && signed_area(&simple).abs() > cell * cell).then_some(simple)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn observed_parcel_floors_survive_independent_measured_height() {
        let proj = Projection::with_size(51.0, 0.0, 200.0);
        let outline = vec![Vec2::new(90.0, 90.0), Vec2::new(110.0, 90.0), Vec2::new(110.0, 110.0), Vec2::new(90.0, 110.0)];
        let mut building = Building::new(BuildingKind::House, outline.clone(), 8.0);
        building.eave = Claim::known(SourceKind::Sensor, 8.0);
        let parcel = Parcel { ring: outline.iter().map(|p| proj.unproject(p.x as f64, p.y as f64)).collect(), storeys: Some(2.5), year_built: None, residential: true, surveyed: true, source: "observed parcel fixture".into() };
        let mut m = Scene { buildings: vec![building], ..Scene::default() };
        apply_lots(&mut m, &[parcel], &proj);
        assert_eq!((m.buildings[0].storeys, m.buildings[0].height, m.buildings[0].eave.is_known()), (3, 8.0, true));
        assert_eq!(m.buildings[0].observed_storeys.value, Some(2.5));
    }

    #[test]
    fn bridge_height_uses_deck_returns_not_overhead_canopy() {
        let mut points = Vec::new();
        for x in [5.25, 6.25, 7.25] {
            for (z, class) in [(100.0, 2), (110.0, 5)] { points.push(crate::lidar::Point { x, y: 5.25, z, class, ret: 1, nret: 1 }); }
        }
        let mut cloud = crate::lidar::Cloud { raw_points: points.len() as u64, points, size: 20.0, work_unit: String::new(), year: 2020, date: String::new(), raster: false };
        let mut way = crate::scene::Way::new(vec![Vec2::new(4.0, 5.25), Vec2::new(9.0, 5.25)], 1.0);
        way.bridge = true;
        let mut scene = Scene { width: 20.0, height: 20.0, paths: vec![way], ..Scene::default() };
        assert_eq!(measure_bridges(&mut scene, &cloud, &crate::lidar::Grids::new(&cloud)), 0);
        assert_eq!(scene.paths[0].deck_elevation_m, None);
        for x in [5.25, 6.25, 7.25] { cloud.points.push(crate::lidar::Point { x, y: 5.25, z: 102.0, class: 17, ret: 1, nret: 1 }); }
        assert_eq!(measure_bridges(&mut scene, &cloud, &crate::lidar::Grids::new(&cloud)), 1);
        assert_eq!(scene.paths[0].deck_elevation_m, Some(102.0));
    }

    #[test]
    fn low_woody_observations_require_vegetation_height_and_observed_ground() {
        let mut points = Vec::new();
        let mut px = vec![detect::Px::Canopy; 40 * 40];
        for y in 0..40 {
            for x in 0..40 {
                let (x, y) = ((x as f32 + 0.5) * 0.5, (y as f32 + 0.5) * 0.5);
                let known = !(12.0..16.0).contains(&x);
                if known { points.push(crate::lidar::Point { x, y, z: 100.0, class: 2, ret: 1, nret: 1 }); }
                let height = if (5.0..9.0).contains(&y) && ((5.0..9.0).contains(&x) || !known) { 1.2 } else { 0.0 };
                points.push(crate::lidar::Point { x, y, z: 100.0 + height, class: 1, ret: 1, nret: 1 });
            }
        }
        px[0] = detect::Px::Lawn;
        let cloud = crate::lidar::Cloud { raw_points: points.len() as u64, points, size: 20.0, work_unit: String::new(), year: 2020, date: String::new(), raster: true };
        let grid = crate::lidar::Grids::new(&cloud);
        let classes = ClassMap { w: 40, h: 40, px, mpp: 0.5, size: 20.0, shift_m: (0.0, 0.0), has_nir: true };
        let mut m = Scene { width: 20.0, height: 20.0, ..Scene::default() };
        add_low_woody(&mut m, &grid, &cloud, &classes, &[]);
        assert_eq!(m.yard_objects.len(), 1);
        let shrub = &m.yard_objects[0];
        assert_eq!(shrub.kind, YardKind::Shrub);
        assert!(point_in_polygon(Vec2::new(7.0, 7.0), &shrub.outline));
        assert!(!point_in_polygon(Vec2::new(14.0, 7.0), &shrub.outline));
        assert!((shrub.height_m - 1.2).abs() < 0.01);
        let mut raw = cloud;
        raw.raster = false;
        m.yard_objects.clear();
        add_low_woody(&mut m, &grid, &raw, &classes, &[]);
        assert!(m.yard_objects.is_empty());
        for p in raw.points.iter_mut().filter(|p| p.class == 1 && p.z > 100.5) { p.class = 3; }
        add_low_woody(&mut m, &grid, &raw, &classes, &[]);
        assert_eq!(m.yard_objects.len(), 1);
        m.yard_objects.clear();
        m.areas.push(crate::scene::Area::new(AreaKind::Paved, vec![Vec2::new(4.0, 4.0), Vec2::new(10.0, 4.0), Vec2::new(10.0, 10.0), Vec2::new(4.0, 10.0)]));
        add_low_woody(&mut m, &grid, &raw, &classes, &[]);
        assert!(m.yard_objects.is_empty());
    }

    #[test]
    fn split_rows_clips_holes_and_roof_faces_and_remaps_stores() {
        let mut m = Scene { width: 100.0, height: 100.0, ..Scene::default() };
        let mut row = Building::new(BuildingKind::Terrace, vec![Vec2::new(10.0, 10.0), Vec2::new(34.0, 10.0), Vec2::new(34.0, 20.0), Vec2::new(10.0, 20.0)], 6.0);
        row.holes.push(vec![Vec2::new(26.0, 12.0), Vec2::new(30.0, 12.0), Vec2::new(30.0, 18.0), Vec2::new(26.0, 18.0)]);
        row.roof_faces.push(area::RoofFace { vertices: vec![[10.0, 10.0, 6.0], [34.0, 10.0, 6.0], [34.0, 20.0, 6.0], [10.0, 20.0, 6.0]] });
        m.buildings.push(row);
        m.lots.push(Lot { outline: vec![Vec2::new(8.0, 5.0), Vec2::new(22.0, 5.0), Vec2::new(22.0, 25.0), Vec2::new(8.0, 25.0)], storeys: 0.0, year_built: 0, residential: true, surveyed: true });
        m.lots.push(Lot { outline: vec![Vec2::new(22.0, 5.0), Vec2::new(36.0, 5.0), Vec2::new(36.0, 25.0), Vec2::new(22.0, 25.0)], storeys: 0.0, year_built: 0, residential: true, surveyed: true });
        m.stores.push(crate::scene::Store { building: 0, pos: Vec2::new(28.0, 15.0), name: "Cafe".into(), brand: String::new(), brand_wikidata: String::new(), category: area::Category::Cafe, hours: crate::scene::Hours::ALWAYS, hours_known: false, source: SourceKind::Osm, cuisine: None, entrance: Some(Vec2::new(28.0, 15.0)), drive_through: false, outdoor_seating: false, takeaway: false });
        split_rows(&mut m);
        assert_eq!(m.buildings.len(), 2);
        assert!(m.buildings[0].holes.is_empty());
        assert_eq!(m.buildings[1].holes.len(), 1);
        assert!(m.buildings[0].roof_faces[0].vertices.iter().all(|v| v[0] <= 22.5));
        assert!(m.buildings[1].roof_faces[0].vertices.iter().all(|v| v[0] >= 21.5));
        assert_eq!(m.stores[0].building, 1);
    }

    #[test]
    fn plausible_buildings_clamps_observed_storeys() {
        let mut m = Scene { width: 100.0, height: 100.0, ..Scene::default() };
        let mut b = Building::new(BuildingKind::House, vec![Vec2::new(10.0, 10.0), Vec2::new(20.0, 10.0), Vec2::new(20.0, 20.0), Vec2::new(10.0, 20.0)], 3.0);
        b.eave = Claim::known(SourceKind::Sensor, 3.0);
        b.storeys = 5;
        b.observed_storeys = Claim::known(SourceKind::Osm, 5.0);
        m.buildings.push(b);
        plausible_buildings(&mut m);
        assert_eq!(m.buildings[0].storeys, 1);
        assert_eq!(m.buildings[0].observed_storeys.value, Some(1.0));
    }

    #[test]
    fn apply_lidar_and_give_faces_preserve_osm_heights_without_roof_shape() {
        let mut pts = Vec::new();
        for ix in 0..80 {
            for iy in 0..80 {
                let (x, y) = (ix as f32 * 0.5 + 0.25, iy as f32 * 0.5 + 0.25);
                pts.push(crate::lidar::Point { x, y, z: 100.0, class: 2, ret: 1, nret: 1 });
                for (bx0, bx1) in [(4.0f32, 16.0f32), (22.0f32, 34.0f32)] {
                    if (bx0..=bx1).contains(&x) && (10.0..=18.0).contains(&y) {
                        let rz = 4.0 + 0.5 * (4.0 - (y - 14.0).abs());
                        pts.push(crate::lidar::Point { x, y, z: 100.0 + rz, class: 6, ret: 1, nret: 1 });
                    }
                }
            }
        }
        let cloud = crate::lidar::Cloud { raw_points: pts.len() as u64, points: pts, size: 40.0, work_unit: String::new(), year: 2022, date: String::new(), raster: false };
        let g = crate::lidar::Grids::new(&cloud);
        let mut b_ridge = Building::new(BuildingKind::House, vec![Vec2::new(4.0, 10.0), Vec2::new(16.0, 10.0), Vec2::new(16.0, 18.0), Vec2::new(4.0, 18.0)], 11.5);
        b_ridge.ridge = Claim::known(SourceKind::Osm, 11.5);
        let mut b_both = Building::new(BuildingKind::House, vec![Vec2::new(22.0, 10.0), Vec2::new(34.0, 10.0), Vec2::new(34.0, 18.0), Vec2::new(22.0, 18.0)], 8.5);
        b_both.eave = Claim::known(SourceKind::Osm, 8.5);
        b_both.ridge = Claim::known(SourceKind::Osm, 11.5);
        let mut m = Scene { width: 40.0, height: 40.0, buildings: vec![b_ridge, b_both], ..Scene::default() };
        let mut crowns = Vec::new();
        apply_lidar(&mut m, &cloud, &g, &mut crowns, None, crate::models::Country::Other);
        assert!(!m.buildings[0].roof_faces.is_empty());
        assert_eq!(m.buildings[0].ridge, Claim::known(SourceKind::Osm, 11.5));
        assert!(!m.buildings[1].roof_faces.is_empty());
        assert_eq!(m.buildings[1].height, 8.5);
        assert_eq!(m.buildings[1].eave, Claim::known(SourceKind::Osm, 8.5));
        assert_eq!(m.buildings[1].ridge, Claim::known(SourceKind::Osm, 11.5));
    }

    #[test]
    fn slice_face_along_rejects_collinear_boundary_touch() {
        let face = area::RoofFace {
            vertices: vec![[10.0, 10.0, 6.0], [22.0, 10.0, 6.0], [22.0, 15.0, 7.0], [22.0, 20.0, 8.0], [10.0, 20.0, 8.0]],
        };
        assert!(slice_face_along(&face, Vec2::new(1.0, 0.0), 22.0, 34.0).is_none());
        let kept = slice_face_along(&face, Vec2::new(1.0, 0.0), 10.0, 22.0).unwrap();
        assert!(face_area_3d(&kept.vertices) > 100.0);
        let drop_wall = area::RoofFace {
            vertices: vec![[16.0, 10.0, 6.0], [16.0, 20.0, 6.0], [16.0, 20.0, 4.0], [16.0, 10.0, 4.0]],
        };
        assert!(slice_face_along(&drop_wall, Vec2::new(1.0, 0.0), 10.0, 22.0).is_some());
        assert!(slice_face_along(&drop_wall, Vec2::new(1.0, 0.0), 16.0, 34.0).is_some());
        let edge_wall = area::RoofFace {
            vertices: vec![[10.0, 10.0, 6.0], [22.0, 10.0, 6.0], [22.0, 10.0, 4.0], [10.0, 10.0, 4.0]],
        };
        assert!(slice_face_along(&edge_wall, Vec2::new(1.0, 0.0), 22.0, 34.0).is_none());
    }
}
