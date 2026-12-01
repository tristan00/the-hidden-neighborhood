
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

const REMAINDER_LOTS: usize = 20;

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
        let home = !p.surveyed && m.buildings.iter().any(|b| matches!(b.kind, BuildingKind::House | BuildingKind::Terrace | BuildingKind::Apartments) && inside(centroid(&b.footprint), &outline));
        let residential = (p.residential || home) && area < 20_000.0 && !m.areas.iter().any(|a| matches!(a.kind, AreaKind::Park | AreaKind::Water | AreaKind::Wood | AreaKind::Field) && inside(centroid(&outline), &a.polygon));
        m.lots.push(Lot { outline, storeys: p.storeys.unwrap_or(0.0), year_built: p.year_built.unwrap_or(0), residential, surveyed: p.surveyed });
    }
    let centres: Vec<Vec2> = m.lots.iter().map(|l| centroid(&l.outline)).collect();
    m.lots.retain(|l| centres.iter().filter(|c| inside(**c, &l.outline)).count() < REMAINDER_LOTS);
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
            if m.buildings[bi].observed_storeys.is_none() {
                m.buildings[bi].observed_storeys = Some(lot.storeys);
                m.buildings[bi].storeys = lot.storeys.round().clamp(1.0, 60.0) as u8;
            }
            if !m.buildings[bi].height_measured {
                m.buildings[bi].height = (m.buildings[bi].storeys as f32 * 3.0 + 1.0).clamp(2.5, 60.0);
            }
        }
    }
}

pub fn register_lots(m: &mut Scene, n: usize, cloud: &crate::lidar::Cloud) -> (f32, f32) {
    use crate::lidar;
    let n = n.min(m.lots.len());
    if n == 0 {
        return (0.0, 0.0);
    }
    let g = lidar::Grids::new(cloud);
    let houses: Vec<&[Vec2]> = m.buildings.iter().filter(|b| !matches!(b.kind, BuildingKind::Shed)).map(|b| b.footprint.as_slice()).collect();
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

pub fn apply_aerial(m: &mut Scene, a: &Aerial, fine: Option<&Aerial>, tile_country: bool, ground: Option<&crate::ground::Ground>, cover: Option<&crate::cover::Cover>, yard: Option<&crate::yard::Yard>) -> (ClassMap, Vec<(Vec2, f32, f32)>) {
    let mut d = detect::detect(a, m, ground, cover);
    let seen: Vec<f32> = d.roof_rgb.iter().flatten().filter(|(_, sh)| *sh >= 0.3).map(|(c, _)| c[0] as f32 - c[1] as f32).collect();
    let red_cut = two_groups_cut(&seen);
    for (bi, rc) in d.roof_rgb.iter().enumerate() {
        if let (Some((rgb, share)), Some(b)) = (rc, m.buildings.get_mut(bi)) {
            if *share >= 0.3 {
                let warm = detect::warm_roof(*rgb) && red_cut.is_none_or(|cut| rgb[0] as f32 - rgb[1] as f32 >= cut);
                let tile = tile_country && (detect::terracotta(*rgb) || warm);
                let metal = detect::metal_roof(*rgb) && signed_area_abs(&b.footprint) >= 80.0;
                b.roof.colour = Some(*rgb);
                b.roof.material = b.roof.material.or(Some(if tile { area::RoofMaterial::ClayTile } else if metal { area::RoofMaterial::Metal } else { area::RoofMaterial::Other }));
            }
        }
    }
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
    if yard.is_some() {
        d.objects.retain(|o| !matches!(o.kind, YardKind::Pool | YardKind::Patio | YardKind::Driveway | YardKind::Deck | YardKind::Trampoline | YardKind::PlaySet | YardKind::HotTub));
    }
    let by_size = |s: Vec<Vec2>| (if crate::scene::signed_area(&s).abs() >= 18.0 { BuildingKind::Garage } else { BuildingKind::Shed }, s);
    let sheds = yard.map_or_else(|| std::mem::take(&mut d.sheds).into_iter().map(by_size).collect(), |y| y.outbuildings());
    m.photo.date = a.date.clone();
    m.photo.shift_m = d.classes.shift_m;
    eprintln!("area_describer: imagery registration {:.2},{:.2} m", m.photo.shift_m.0, m.photo.shift_m.1);
    let front = if m.lots.iter().any(|l| l.surveyed) { 6.0 } else { 0.0 };
    for o in d.objects.iter_mut() {
        if o.kind == YardKind::Patio && crate::scene::signed_area(&o.outline).abs() >= 15.0 {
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
        if m.yard_objects.iter().any(|y| y.kind == o.kind && (inside(c, &y.outline) || inside(centroid(&y.outline), &o.outline))) {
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
        let clash = m.buildings.iter().any(|b| inside(c, &b.footprint) || s.iter().any(|q| inside(*q, &b.footprint)) || b.footprint.iter().any(|q| inside(*q, &s)));
        if clash {
            continue;
        }
        let mut b = Building::new(kind, s, if kind == BuildingKind::Garage { 3.0 } else { 2.4 });
        b.source = Source::Aerial;
        m.buildings.push(b);
    }
    let model = ground.is_some();
    if yard.is_none() {
        let cm = &d.classes;
        let cell = if model { 1.0f32 } else { 2.0f32 };
        let size = m.width;

        let (w, h) = ((m.width / cell).ceil() as usize, (m.height / cell).ceil() as usize);
        let mut mask = vec![false; w * h];
        let per = ((cell as f64 / cm.mpp).round() as usize).max(1);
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
        for way in m.roads.iter().chain(m.alleys.iter()) {
            let reach = way.width * 0.5 + way.verge_m + way.walk_m + 0.5;
            let (lo, hi) = way.points.iter().fold((Vec2::new(f32::MAX, f32::MAX), Vec2::new(f32::MIN, f32::MIN)), |(lo, hi), p| (Vec2::new(lo.x.min(p.x), lo.y.min(p.y)), Vec2::new(hi.x.max(p.x), hi.y.max(p.y))));
            for j in (((lo.y - reach) / cell).floor().max(0.0) as usize)..(((hi.y + reach) / cell).ceil().max(0.0) as usize).min(h) {
                for i in (((lo.x - reach) / cell).floor().max(0.0) as usize)..(((hi.x + reach) / cell).ceil().max(0.0) as usize).min(w) {
                    let c = Vec2::new((i as f32 + 0.5) * cell, (j as f32 + 0.5) * cell);
                    if crate::scene::dist_to_way(c, way) <= reach {
                        blocked[j * w + i] = true;
                    }
                }
            }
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
                    let r0 = ((cm.size as f32 - (j as f32 + 1.0) * cell) / cm.mpp as f32).max(0.0) as usize;
                    for r in r0..(r0 + per).min(cm.h) {
                        for cc in c0..(c0 + per).min(cm.w) {
                            n += 1;
                            hits += (cm.px[r * cm.w + cc] == want) as usize;
                        }
                    }
                    mask[j * w + i] = n > 0 && hits as f32 >= if model { 0.5 } else { 0.7 } * n as f32;
                }
            }
            let rings = mask_rects(&mask, w, h, cell, Vec2::new(0.0, 0.0), least);
            rings.into_iter().map(|r| r.into_iter().map(|p| Vec2::new(p.x.clamp(0.01, size - 0.01), p.y.clamp(0.01, size - 0.01))).collect::<Vec<Vec2>>()).collect::<Vec<_>>()
        };
        let mut bare = Vec::new();
        if cover.is_some_and(|c| c.complete) {
            let off_lots = |c: Vec2| m.lots.iter().any(|l| inside(c, &l.outline));
            for r in pieces(detect::Px::Gravel, 8.0, &|_| false) {
                let mut g = area::Ground::new(area::GroundKind::Bare, r);
                g.surface = Some(area::StreetSurface::Gravel);
                bare.push(g);
            }
            bare.extend(pieces(detect::Px::Lawn, 12.0, &off_lots).into_iter().map(|r| area::Ground::new(area::GroundKind::Grass, r)));
        }
        let surveyed = m.lots.iter().any(|l| l.surveyed);
        let plots: Vec<&[Vec2]> = m.lots.iter().filter(|l| l.residential || !m.roads.iter().flat_map(|w| &w.points).any(|p| inside(*p, &l.outline))).map(|l| l.outline.as_slice()).collect();
        let street = |c: Vec2| surveyed && m.roads.iter().any(|w| !w.service && crate::scene::dist_to_way(c, w) <= w.width * 0.5 + 8.0) && !plots.iter().any(|l| inside(c, l));
        let least = if model { 4.0 } else { 400.0 };
        let walks = pieces(detect::Px::Paved, least, &|c| !street(c));
        let paved = pieces(detect::Px::Paved, least, &|c| street(c) || !model && in_home_lot(m, c) || in_field(m, c));
        bare.extend(walks.into_iter().map(|r| area::Ground::new(area::GroundKind::Footway, r)));
        let edging = |r: &Vec<Vec2>| crate::reconcile::mean_width(r) < 1.3 && {
            let at_wall = r.iter().filter(|p| m.buildings.iter().any(|b| crate::scene::dist_to_boundary(&b.footprint, **p) < 1.6)).count();
            at_wall * 5 >= r.len() * 3
        };
        let paved: Vec<Vec<Vec2>> = paved.into_iter().filter(|r| !edging(r)).collect();
        m.areas.extend(paved.into_iter().map(|r| Area::new(AreaKind::Paved, r)));
        m.covered.extend(bare);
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

const CHECK_EVERY: usize = 5;

fn give_faces(m: &mut Scene, fits: &[Option<crate::lidar::RoofFit>]) {
    let dump = std::env::var("AREA_DESCRIBER_ROOF_CHECK").ok();
    let mut rows = String::new();
    let mut given = 0;
    for (b, fit) in m.buildings.iter_mut().zip(fits) {
        let Some(fit) = fit.as_ref().filter(|_| b.roof_faces.is_empty()) else { continue };
        let local: Vec<Vec2> = b.footprint.iter().map(|p| Vec2::new(p.x - fit.centre.x, p.y - fit.centre.y)).collect();
        let used = |i: usize| dump.is_none() || i % CHECK_EVERY != 0;
        let pts: Vec<_> = fit.cloud.iter().enumerate().filter(|(i, _)| used(*i)).map(|(_, p)| *p).collect();
        if dump.is_some() {
            let held: Vec<String> = fit.cloud.iter().enumerate().filter(|(i, _)| !used(*i)).map(|(_, p)| format!("[{:.2},{:.2},{:.2}]", p.0 + fit.centre.x as f64, p.1 + fit.centre.y as f64, p.2)).collect();
            rows.push_str(&format!("{{\"points\":[{}]}}
", held.join(",")));
        }
        let Some(mut faces) = crate::roof_faces::build(&pts, &local) else { continue };
        for v in faces.iter_mut().flat_map(|f| &mut f.vertices) {
            v[0] += fit.centre.x;
            v[1] += fit.centre.y;
        }
        let eave = crate::roof_faces::eave(&faces, &b.footprint);
        let top = faces.iter().flat_map(|f| &f.vertices).map(|v| v[2]).fold(f32::MIN, f32::max);
        if eave < 1.8 {
            continue;
        }
        (b.height, b.height_measured, b.roof.rise_m, b.observed_ridge_m) = (eave, true, (top - eave).max(0.0), Some(top));
        let flat = faces.iter().filter_map(|f| f.plane()).all(|p| p[0].hypot(p[1]) < 0.09);
        b.roof.shape = match b.roof.shape {
            _ if flat => crate::scene::RoofShape::Flat,
            crate::scene::RoofShape::Flat | crate::scene::RoofShape::Auto => crate::scene::RoofShape::Complex,
            s => s,
        };
        b.footprint = crate::roof_faces::parted(&faces, &b.footprint);
        b.roof_faces = faces;
        given += 1;
    }
    eprintln!("area_describer: roof faces built for {given} of {} buildings", m.buildings.len());
    if let Some(path) = dump {
        let _ = std::fs::write(path, rows);
    }
}

pub fn apply_lidar(m: &mut Scene, cloud: &crate::lidar::Cloud, crowns: &mut Vec<(Vec2, f32, f32)>, classes: Option<&ClassMap>, country: crate::models::Country) -> crate::lidar::Grids {
    use crate::lidar::{self, RoofShape as L};
    use crate::scene::{Fence, FenceMaterial, RoofShape, Source};
    let mut cloud = cloud.clone();
    let g0 = lidar::Grids::new(&cloud);
    let houses: Vec<&[Vec2]> = m.buildings.iter().filter(|b| !matches!(b.kind, BuildingKind::Shed)).map(|b| b.footprint.as_slice()).collect();
    let shift = lidar::registration(&g0, &houses, 3.0);
    eprintln!("area_describer: elevation registration {:.2},{:.2} m", shift.x, shift.y);
    cloud.translate(Vec2::new(-shift.x, -shift.y));
    let g = lidar::Grids::new(&cloud);
    let photo_year: u32 = m.photo.date.get(..4).and_then(|y| y.parse().ok()).unwrap_or(0);
    let photo_newer = cloud.year > 0 && photo_year >= cloud.year + 3;
    let mut drop = vec![false; m.buildings.len()];
    for (bi, b) in m.buildings.iter().enumerate() {
        if matches!(b.kind, BuildingKind::Shed | BuildingKind::Garage) && signed_area_abs(&b.footprint) < 45.0 {
            if let Some((_, med, _)) = lidar::height_stats(&g, &b.footprint) {
                if med < 0.6 && b.source == Source::Aerial {
                    drop[bi] = true;
                }
            }
        }
        if signed_area_abs(&b.footprint) >= 20.0 && (b.source == Source::Aerial || b.source == Source::Parcels && !m.photo.date.is_empty() && b.roof.colour.is_none()) {
            let level = lidar::height_stats(&g, &b.footprint).is_some_and(|h| h.1 < 0.7);
            drop[bi] |= level || photo_newer && b.source == Source::Aerial && classes.is_some_and(|c| lawn_share(c, &b.footprint) > 0.6);
        }
    }
    let keep: Vec<bool> = drop.iter().map(|d| !d).collect();
    if drop.iter().any(|d| *d) {
        let mut k = keep.iter();
        m.buildings.retain(|_| *k.next().unwrap());
    }
    let lot_storeys: Vec<f32> = m.buildings.iter().map(|b| {
        let c = centroid(&b.footprint);
        m.lots.iter().find(|l| inside(c, &l.outline)).map_or(0.0, |l| l.storeys)
    }).collect();
    let mut eaves: Vec<(usize, f32)> = Vec::new();
    let mut fits: Vec<Option<lidar::RoofFit>> = vec![None; m.buildings.len()];
    let mut used_eave = vec![f32::NAN; m.buildings.len()];
    let mut rule_storeys = vec![false; m.buildings.len()];
    for (bi, b) in m.buildings.iter_mut().enumerate() {
        if b.roof.source == Source::Parcels { continue; }
        let mapped = (b.roof.source == Source::Osm && b.roof.shape != RoofShape::Auto).then_some(b.roof);
        let mapped_eave = (mapped.is_some() && b.height_measured).then_some(b.height);
        let fit = lidar::roof_of(&cloud, &g, &b.footprint).filter(|fit| {
            let house_like = fit.points >= 40 && (2.2..7.5).contains(&fit.eave_m) && fit.ridge_m - fit.eave_m <= 4.0;
            fit.points >= 20 && (fit.mask_cover >= 0.4 || house_like) && fit.ridge_m > 1.5 && fit.ridge_m < 80.0
        });
        let Some(fit) = fit else {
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
        let eave = match (!fit.plane_envelope && matches!(b.kind, BuildingKind::House | BuildingKind::Terrace) && eave < 4.5).then(|| upper_core_eave(&g, &b.footprint, eave)).flatten() {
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
        b.observed_ridge_m = b.observed_ridge_m.or(Some(fit.ridge_m));
        if let Some(mapped) = mapped {
            b.roof.shape = mapped.shape;
            b.roof.source = Source::Osm;
            if mapped.ridge_dir.x.hypot(mapped.ridge_dir.y) > 0.1 { b.roof.ridge_dir = mapped.ridge_dir; }
            if let Some(eave) = mapped_eave { b.height = eave; }
            else if mapped.shape == RoofShape::Flat { b.height = b.observed_ridge_m.unwrap(); }
            else if shape == RoofShape::Flat { b.height_measured = false; }
        }
        if let Some(top) = b.observed_ridge_m {
            if top < b.height { b.height_measured = false; }
            else { b.roof.rise_m = top - b.height; }
        }
        b.ground_elevation_m = fit.ground_observed.then_some(fit.ground_z);
        if lot_storeys.get(bi).copied().unwrap_or(0.0) <= 0.0 && !matches!(b.kind, BuildingKind::Shed | BuildingKind::Garage) {
            eaves.push((bi, eave));
            rule_storeys[bi] = true;
        }
        used_eave[bi] = eave;
        fits[bi] = Some(fit);
    }
    let home_eaves: Vec<f32> = eaves.iter().filter(|(bi, _)| matches!(m.buildings[*bi].kind, BuildingKind::House | BuildingKind::Terrace | BuildingKind::Apartments)).map(|(_, e)| *e).collect();
    let cut = lidar::storey_cut(&home_eaves, if country == crate::models::Country::Other { 4.6 } else { 5.55 });
    for (bi, e) in eaves {
        m.buildings[bi].storeys = lidar::storeys_from_eave_cut(e, cut);
    }
    apply_models(m, &cloud, &g, &fits, &used_eave, &rule_storeys, cut, country);
    if !g.raster {
        give_faces(m, &fits);
    }
    plausible_buildings(m);
    let fps: Vec<&[Vec2]> = m.buildings.iter().map(|b| b.footprint.as_slice()).collect();
    let tops = lidar::trees(&g, &fps);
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
                let position = if m.observed_trees.iter().any(|tree| (tree.position.x - q.x).hypot(tree.position.y - q.y) < 0.1) { q } else { t.pos };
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
        let blocked = m.buildings.iter().any(|b| inside(t.pos, &b.footprint))
            || m.areas.iter().any(|a| a.kind == AreaKind::Water && inside(t.pos, &a.polygon));
        if blocked || t.height_m < 3.0 {
            continue;
        }
        m.props.push(Prop { kind: PropKind::Tree, pos: t.pos });
        crowns.push((t.pos, t.crown_radius_m, t.height_m));
    }
    let fps: Vec<&[Vec2]> = m.buildings.iter().map(|b| b.footprint.as_slice()).collect();
    let lines = lidar::fences(&cloud, &g, &fps);
    let lot_edges: Vec<(Vec2, Vec2)> = m.lots.iter().flat_map(|l| (0..l.outline.len()).map(move |i| (l.outline[i], l.outline[(i + 1) % l.outline.len()]))).collect();
    for fl in lines {
        if fl.points.len() < 2 || fl.length() < if g.density < 6.0 { 5.0 } else { 2.0 } {
            continue;
        }
        let (mut a, mut b) = (fl.points[0], fl.points[fl.points.len() - 1]);
        let on_lot = lot_edges.iter().find(|(p, q)| along_line(a, b, *p, *q)).copied();
        if let Some((p, q)) = on_lot {
            a = project(a, p, q);
            b = project(b, p, q);
        }
        if fl.hedge && on_lot.is_none() && !lot_edges.is_empty() {
            continue;
        }
        let inb = |v: Vec2| v.x >= 0.0 && v.y >= 0.0 && v.x <= m.width && v.y <= m.height;
        if !inb(a) || !inb(b) || (b.x - a.x).hypot(b.y - a.y) < 1.5 {
            continue;
        }
        if cloud.raster {
            continue;
        }
        let mid = Vec2::new((a.x + b.x) * 0.5, (a.y + b.y) * 0.5);
        if in_field(m, mid) || m.areas.iter().any(|ar| ar.kind == AreaKind::Field && crate::scene::dist_to_boundary(&ar.polygon, mid) < 3.0) {
            continue;
        }
        let in_park = m.areas.iter().any(|ar| ar.kind == AreaKind::Park && inside(mid, &ar.polygon)) && !m.lots.iter().any(|l| crate::scene::dist_to_boundary(&l.outline, mid) < 3.0);
        if in_park || m.fences.iter().any(|f| f.points.windows(2).any(|w| along_line(a, b, w[0], w[1]))) {
            continue;
        }
        if m.buildings.iter().any(|bd| crosses(a, b, &bd.footprint)) {
            continue;
        }
        let h = fl.height_m.clamp(0.6, 2.6);
        if fl.hedge {
            m.fences.push(Fence { points: vec![a, b], height: h.max(1.0), material: FenceMaterial::Hedge, source: Source::Lidar, form: None, colour: None, base: None });
        } else {
            m.fences.push(Fence { points: vec![a, b], height: h, material: FenceMaterial::Unknown, source: Source::Lidar, form: None, colour: None, base: None });
        }
    }
    for (pts, h) in lidar::retaining_walls(&g, &fps) {
        let (a, b) = (pts[0], pts[pts.len() - 1]);
        let mid = Vec2::new((a.x + b.x) * 0.5, (a.y + b.y) * 0.5);
        let wet = m.areas.iter().any(|ar| ar.kind == AreaKind::Water && crate::scene::dist_to_boundary(&ar.polygon, mid) < 3.0);
        let on_road = m.roads.iter().any(|w| crate::scene::dist_to_way(mid, w) < w.width * 0.5 + 1.0);
        if !wet && !on_road && !m.fences.iter().any(|f| f.points.windows(2).any(|w| along_line(a, b, w[0], w[1]))) {
            m.fences.push(Fence { points: pts, height: h, material: FenceMaterial::Retaining, source: Source::Lidar, form: None, colour: None, base: None });
        }
    }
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
    if let Some(classes) = classes { add_low_woody(m, &g, &cloud, classes, crowns); }
    add_lidar_woods(m, &g);
    measure_mapped_fences(m, &g);
    measure_bridges(m, &cloud, &g);
    g
}

fn lawn_share(classes: &ClassMap, fp: &[Vec2]) -> f32 {
    let (lo, hi) = crate::scene::bbox(fp);
    let (mut n, mut lawn) = (0, 0);
    for k in 0..400 {
        let p = Vec2::new(lo.x + (hi.x - lo.x) * ((k % 20) as f32 + 0.5) / 20.0, lo.y + (hi.y - lo.y) * ((k / 20) as f32 + 0.5) / 20.0);
        if inside(p, fp) {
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
        m.buildings.iter().any(|b| inside(p, &b.footprint) || crate::scene::dist_to_boundary(&b.footprint, p) < 2.0 * g.cell)
            || m.roads.iter().chain(&m.alleys).chain(&m.paths).any(|w| crate::scene::dist_to_way(p, w) <= w.width * 0.5 + 0.4)
            || m.areas.iter().any(|a| matches!(a.kind, AreaKind::Paved | AreaKind::Water) && inside(p, &a.polygon))
            || m.yard_objects.iter().any(|y| matches!(y.kind, YardKind::Driveway | YardKind::Patio | YardKind::Pool | YardKind::HotTub | YardKind::Deck) && inside(p, &y.outline))
    };
    let mut mask: Vec<_> = (0..g.w * g.h).map(|c| {
        let p = g.centre(c);
        let veg_ok = cloud.raster || (veg_n[c] > 0 && veg_n[c] as u32 * 2 >= non_ground[c] as u32);
        p.x >= 0.0 && p.y >= 0.0 && p.x < m.width && p.y < m.height && g.ground_seen[c] && veg_ok
            && (0.45..=2.5).contains(&g.ndsm[c]) && classes.class_at(p) == Some(detect::Px::Canopy)
            && !crowns.iter().any(|(q, r, _)| (q.x - p.x).hypot(q.y - p.y) <= *r)
            && !blocked(p)
    }).collect();
    for start in 0..mask.len() {
        if !mask[start] { continue; }
        let mut cells = vec![start];
        mask[start] = false;
        let mut index = 0;
        while index < cells.len() {
            let c = cells[index];
            index += 1;
            for d in [c.checked_sub(g.w), c.checked_add(g.w).filter(|d| *d < mask.len()), (c % g.w > 0).then(|| c - 1), (c % g.w + 1 < g.w).then_some(c + 1)].into_iter().flatten() {
                if mask[d] { mask[d] = false; cells.push(d); }
            }
        }
        if cells.len() as f32 * g.cell * g.cell < if cloud.raster { 4.0 } else { 1.5 } { continue; }
        let Some(outline) = trace_outline(&cells, g.w, g.cell, Vec2::new(g.ox, g.oy)) else { continue };
        if signed_area_abs(&outline) > cells.len() as f32 * g.cell * g.cell * 1.25 { continue; }
        let mut heights: Vec<_> = cells.iter().map(|c| g.ndsm[*c]).collect();
        heights.sort_unstable_by(f32::total_cmp);
        let height_m = heights[heights.len() * 3 / 4];
        m.yard_objects.push(crate::scene::YardObject { kind: YardKind::Shrub, outline, height_m, source: crate::scene::Source::Lidar, colour: None });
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
    let surveyed = m.lots.iter().any(|l| l.surveyed);
    let open = |p: Vec2| -> bool {
        (!surveyed || m.lots.iter().any(|l| inside(p, &l.outline)))
            && !m.areas.iter().any(|a| a.ground.is_some() && matches!(a.kind, AreaKind::Park) && inside(p, &a.polygon))
            && p.x > 0.5
            && p.y > 0.5
            && p.x < m.width - 0.5
            && p.y < m.height - 0.5
            && !m.roads.iter().chain(&m.alleys).any(|wy| crate::scene::dist_to_way(p, wy) < wy.width * 0.5 + wy.verge_m + wy.walk_m + 0.5)
            && !m.yard_objects.iter().any(|y| matches!(y.kind, YardKind::Driveway | YardKind::Pool) && inside(p, &y.outline))
            && !m.areas.iter().any(|a| matches!(a.kind, AreaKind::Water | AreaKind::Field) && inside(p, &a.polygon))
    };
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
            || m.railways.iter().any(|w| crate::scene::dist_to_way(c, w) <= w.width * 0.5 + 4.0) {
            continue;
        }
        let area = crate::scene::signed_area(&poly).abs();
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
            m.areas.push(Area::new(AreaKind::Water, pool.clone()));
            m.yard_objects.push(crate::scene::YardObject { kind: YardKind::Pool, outline: pool, height_m: z.clamp(0.7, 1.6), source: crate::scene::Source::Lidar, colour: None });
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
        let flat_guess = |y: &crate::scene::YardObject| y.source == crate::scene::Source::Aerial && matches!(y.kind, YardKind::Patio | YardKind::GardenBed) && inside(c, &y.outline);
        if m.yard_objects.iter().any(|y| inside(c, &y.outline) && !flat_guess(y)) {
            continue;
        }
        m.yard_objects.retain(|y| !flat_guess(y));
        m.yard_objects.push(crate::scene::YardObject { kind: YardKind::Deck, outline: poly, height_m: z.clamp(0.3, 1.2), source: crate::scene::Source::Lidar, colour: None });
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

#[allow(clippy::too_many_arguments)]
fn apply_models(m: &mut Scene, cloud: &crate::lidar::Cloud, g: &crate::lidar::Grids, fits: &[Option<crate::lidar::RoofFit>], used_eave: &[f32], rule_storeys: &[bool], cut: f32, country: crate::models::Country) {
    use crate::models::{self, feature_index as fi, Context};
    use crate::scene::{RoofShape, Source};
    let rows: Vec<Vec<f32>> = m.buildings.iter().enumerate().map(|(bi, b)| {
        models::features(cloud, g, &b.footprint, fits[bi].as_ref(), Context { country, kind: b.kind, eave: used_eave[bi], cut })
    }).collect();
    models::dump(&m.buildings.iter().zip(&rows).map(|(b, r)| (b.footprint.clone(), b.kind, r.clone())).collect::<Vec<_>>());
    if let Some(rm) = models::roof_model().filter(|_| !g.raster) {
        for (bi, b) in m.buildings.iter_mut().enumerate() {
            if !b.roof_faces.is_empty() || b.roof.source == Source::Osm && b.roof.shape != RoofShape::Auto || fits[bi].as_ref().is_some_and(|fit| fit.plane_envelope) { continue; }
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
    if let Some(sm) = models::storeys_model().filter(|_| country != crate::models::Country::Other) {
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
    let mut inner: Vec<f32> = set.iter().copied().filter(|&c| crate::scene::dist_to_boundary(fp, g.centre(c)) >= 1.5 && inside(g.centre(c), fp)).map(|c| g.ndsm[c]).collect();
    inner.sort_by(|a, b| a.total_cmp(b));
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

fn mask_rects(mask: &[bool], w: usize, h: usize, cell: f32, origin: Vec2, min_m2: f32) -> Vec<Vec<Vec2>> {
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

fn in_home_lot(m: &Scene, p: Vec2) -> bool {
    m.lots.iter().any(|l| l.residential && inside(p, &l.outline))
}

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
            if m.lots.iter().any(|l| inside(c, &l.outline)) || m.areas.iter().any(|a| a.ground.is_some() && inside(c, &a.polygon)) || m.buildings.iter().any(|b| inside(c, &b.footprint)) {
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
    m.areas.iter().any(|a| a.kind == AreaKind::Field && inside(p, &a.polygon))
}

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

fn crosses(a: Vec2, b: Vec2, poly: &[Vec2]) -> bool {
    (1..10).any(|k| {
        let t = k as f32 / 10.0;
        inside(Vec2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t), poly)
    })
}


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
            let mut s: Vec<(f32, f32)> = per.iter().filter(|p| p.0 as f32 * 0.25 >= min_m2 && p.0 * 4 >= biggest).map(|p| (p.1, p.2)).collect();
            s.sort_by(|a, b| a.0.total_cmp(&b.0));
            s
        };
        let mut spans = spans_of(15.0);
        let in_lots: usize = per.iter().filter(|p| p.0 as f32 * 0.25 >= 15.0 && p.0 * 4 >= biggest).map(|p| p.0).sum();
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

fn plausible_buildings(m: &mut Scene) {
    let area = |b: &crate::scene::Building| crate::scene::signed_area(&b.footprint).abs();
    for b in m.buildings.iter_mut().filter(|b| b.height_measured) {
        let cap = (((b.height + 0.8) / 2.6).floor() as u8).max(1);
        if b.storeys > cap {
            b.storeys = cap;
        }
        if b.kind == BuildingKind::Apartments && b.height < 3.6 && area(b) < 150.0 {
            b.kind = BuildingKind::Garage;
            b.storeys = 1;
        }
    }
    let fps: Vec<Vec<Vec2>> = m.buildings.iter().map(|b| b.footprint.clone()).collect();
    for (bi, b) in m.buildings.iter_mut().enumerate() {
        let alone = fps.iter().enumerate().all(|(k, fp)| k == bi || fp.iter().all(|q| crate::scene::dist_to_boundary(&b.footprint, *q) > 1.0));
        if alone && matches!(b.kind, BuildingKind::House | BuildingKind::Shed | BuildingKind::Garage) && area(b) < 60.0 && b.height > 9.0 {
            b.height = 2.8;
            b.storeys = 1;
            b.observed_storeys = None;
            b.height_measured = false;
            b.observed_ridge_m = None;
            b.roof.rise_m = b.roof.rise_m.min(2.0);
        }
    }
    let rows: Vec<(Vec<Vec2>, f32)> = m.buildings.iter().filter(|b| b.kind == BuildingKind::Terrace && b.height_measured).map(|b| (b.footprint.clone(), b.height)).collect();
    for b in m.buildings.iter_mut().filter(|b| b.kind == BuildingKind::Other && b.height_measured) {
        let a = area(b);
        if !(150.0..=1200.0).contains(&a) || !(2..=3).contains(&b.storeys) {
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
    let set: std::collections::BTreeSet<usize> = comp.iter().copied().collect();
    let inside = |i: i64, j: i64| i >= 0 && j >= 0 && (i as usize) < w && set.contains(&(j as usize * w + i as usize));
    let mut next: std::collections::BTreeMap<(i64, i64), Vec<(i64, i64)>> = std::collections::BTreeMap::new();
    for &c in comp {
        let (i, j) = ((c % w) as i64, (c / w) as i64);
        if !inside(i, j - 1) {
            next.entry((i, j)).or_default().push((i + 1, j));
        }
        if !inside(i + 1, j) {
            next.entry((i + 1, j)).or_default().push((i + 1, j + 1));
        }
        if !inside(i, j + 1) {
            next.entry((i + 1, j + 1)).or_default().push((i, j + 1));
        }
        if !inside(i - 1, j) {
            next.entry((i, j + 1)).or_default().push((i, j));
        }
    }
    let mut loops: Vec<Vec<(i64, i64)>> = Vec::new();
    while let Some((&start, _)) = next.iter().find(|(_, v)| !v.is_empty()) {
        let mut ring = vec![start];
        let mut at = start;
        loop {
            let Some(list) = next.get_mut(&at) else { break };
            let Some(to) = list.pop() else { break };
            if to == start {
                break;
            }
            ring.push(to);
            at = to;
            if ring.len() > 4 * comp.len() + 8 {
                break;
            }
        }
        loops.push(ring);
    }
    let area = |r: &[(i64, i64)]| (0..r.len()).map(|k| (r[k].0 * r[(k + 1) % r.len()].1 - r[(k + 1) % r.len()].0 * r[k].1) as f64).sum::<f64>() * 0.5;
    let outer = loops.into_iter().filter(|r| r.len() >= 4).max_by(|a, b| area(a).total_cmp(&area(b)))?;
    let pts: Vec<Vec2> = outer.iter().map(|&(x, y)| Vec2::new(origin.x + x as f32 * cell, origin.y + y as f32 * cell)).collect();
    let simple = simplify_ring(&pts, cell * 0.8);
    (simple.len() >= 3 && crate::scene::signed_area(&simple).abs() > cell * cell).then_some(simple)
}

pub(crate) fn simplify_ring(pts: &[Vec2], eps: f32) -> Vec<Vec2> {
    if pts.len() < 4 {
        return pts.to_vec();
    }
    let far = (1..pts.len()).max_by(|&a, &b| {
        let d = |k: usize| (pts[k].x - pts[0].x).hypot(pts[k].y - pts[0].y);
        d(a).total_cmp(&d(b))
    }).unwrap_or(pts.len() / 2);
    let mut first = dp(&pts[..=far], eps);
    let mut second: Vec<Vec2> = pts[far..].to_vec();
    second.push(pts[0]);
    let second = dp(&second, eps);
    first.pop();
    first.extend(second);
    first.pop();
    first
}

fn dp(pts: &[Vec2], eps: f32) -> Vec<Vec2> {
    if pts.len() < 3 {
        return pts.to_vec();
    }
    let (a, b) = (pts[0], pts[pts.len() - 1]);
    let (mut best, mut idx) = (0.0f32, 0usize);
    for (k, p) in pts.iter().enumerate().take(pts.len() - 1).skip(1) {
        let d = crate::scene::dist_seg(*p, a, b);
        if d > best {
            best = d;
            idx = k;
        }
    }
    if best <= eps {
        return vec![a, b];
    }
    let mut left = dp(&pts[..=idx], eps);
    let right = dp(&pts[idx..], eps);
    left.pop();
    left.extend(right);
    left
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn observed_parcel_floors_survive_independent_measured_height() {
        let proj = Projection::with_size(51.0, 0.0, 200.0);
        let outline = vec![Vec2::new(90.0, 90.0), Vec2::new(110.0, 90.0), Vec2::new(110.0, 110.0), Vec2::new(90.0, 110.0)];
        let mut building = Building::new(BuildingKind::House, outline.clone(), 8.0);
        building.height_measured = true;
        let parcel = Parcel { ring: outline.iter().map(|p| proj.unproject(p.x as f64, p.y as f64)).collect(), storeys: Some(2.5), year_built: None, residential: true, surveyed: true, source: "observed parcel fixture".into() };
        let mut m = Scene { buildings: vec![building], ..Scene::default() };
        apply_lots(&mut m, &[parcel], &proj);
        assert_eq!((m.buildings[0].storeys, m.buildings[0].height, m.buildings[0].height_measured), (3, 8.0, true));
        assert_eq!(m.buildings[0].observed_storeys, Some(2.5));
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
        assert!(inside(Vec2::new(7.0, 7.0), &shrub.outline));
        assert!(!inside(Vec2::new(14.0, 7.0), &shrub.outline));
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
}
