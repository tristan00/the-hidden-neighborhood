use crate::plots::{self, Site};
use crate::{lots, streets};
use sim::map::{dist_to_boundary, dist_to_way, point_in_polygon, signed_area, AreaKind, BuildingKind, FootAccess, MapData, Source, StreetSurface, Vec2, Way, YardKind, YardObject};

const CELL: f32 = 0.5;
const STRIP_M: f32 = 8.0;
const STRIP_SKEW_M: f32 = 1.5;
const STRIP_REACH_M: f32 = 5.0;
const KERB_SLOP_M: f32 = 2.0;
const COURT_M2: f32 = 140.0;
const COURT_INNER_M: f32 = 2.5;
const COURT_FILL: f32 = 0.6;
const PARK_FILL: f32 = 0.84;
const SEEN_DRIVE: f32 = 0.4;
const DRIVE_REACH_M: f32 = 28.0;
const SLAB_M2: f32 = 24.0;
const PUBLIC_REACH_M: f32 = 80.0;
const PUBLIC_M2: f32 = 100.0;
const WALK_W: f32 = 1.1;
const MIN_DRIVE_M: f32 = 2.1;
const MAX_STRAY_M: f32 = 4.0;

pub struct Seen {
    g: area::grid::GridBounds,
    cells: Vec<bool>,
    pub any: bool,
    pub sure: bool,
}

impl Seen {
    fn at(&self, p: Vec2) -> bool {
        p.x >= 0.0 && p.y >= 0.0 && p.x < self.g.cols as f32 * CELL && p.y < self.g.rows as f32 * CELL && self.cells[self.g.slot(p)]
    }
    fn centre(&self, i: usize) -> Vec2 {
        Vec2::new(((i % self.g.cols) as f32 + 0.5) * CELL, ((i / self.g.cols) as f32 + 0.5) * CELL)
    }
    fn stamp(&mut self, poly: &[Vec2]) {
        let (lo, hi) = sim::map::bbox(poly);
        self.g.for_rect(lo, hi, |x, y, i| {
            if point_in_polygon(Vec2::new((x as f32 + 0.5) * CELL, (y as f32 + 0.5) * CELL), poly) {
                self.cells[i] = true;
                self.any = true;
            }
        });
    }
    pub fn over(&self, poly: &[Vec2]) -> f32 {
        let (lo, hi) = sim::map::bbox(poly);
        let (mut hits, mut all) = (0, 0);
        let mut y = lo.y + CELL * 0.5;
        while y < hi.y {
            let mut x = lo.x + CELL * 0.5;
            while x < hi.x {
                let p = Vec2::new(x, y);
                if point_in_polygon(p, poly) { all += 1; hits += usize::from(self.at(p)); }
                x += CELL * 2.0;
            }
            y += CELL * 2.0;
        }
        hits as f32 / all.max(1) as f32
    }
    fn share(&self, s: &Site, u: (f32, f32), v: (f32, f32)) -> f32 {
        let (nu, nv) = (((u.1 - u.0) / CELL).ceil().max(1.0) as usize, ((v.1 - v.0) / CELL).ceil().max(1.0) as usize);
        let hits = (0..nu).flat_map(|i| (0..nv).map(move |j| (i, j))).filter(|&(i, j)| self.at(s.frame.p(u.0 + (u.1 - u.0) * (i as f32 + 0.5) / nu as f32, v.0 + (v.1 - v.0) * (j as f32 + 0.5) / nv as f32))).count();
        hits as f32 / (nu * nv) as f32
    }
}

pub fn ragged(poly: &[Vec2]) -> bool {
    let whole = |v: f32| (v - v.round()).abs() < 0.015;
    let n = poly.len();
    let square = (0..n).filter(|&i| { let (a, b) = (poly[i], poly[(i + 1) % n]); (a.x - b.x).abs() < 0.02 || (a.y - b.y).abs() < 0.02 }).count();
    n >= 5 && square * 3 > n || n >= 3 && poly.iter().filter(|p| whole(p.x) && whole(p.y)).count() * 5 > n * 4
}

fn slim(poly: &[Vec2]) -> bool {
    area::geom::obb_axes(poly).4 < MIN_DRIVE_M
}

fn drawn(m: &MapData, poly: &[Vec2]) -> bool {
    let fill = area::geom::min_rect(poly).map_or(0.0, |(_, l, w, _)| signed_area(poly).abs() / (l * w).max(1.0));
    let served = m.roads.iter().any(|w| w.points.windows(2).any(|s| point_in_polygon(s[0].lerp(s[1], 0.5), poly)));
    let in_res = !served && m.lots.iter().any(|l| l.residential && (point_in_polygon(plots::centroid(poly), &l.outline) || poly.iter().filter(|p| point_in_polygon(**p, &l.outline)).count() * 2 >= poly.len()));
    if in_res && (poly.len() > 8 || fill < 0.8) {
        return false;
    }
    let slab = signed_area(poly).abs() >= SLAB_M2;
    !ragged(poly) && (served || (poly.len() <= 8 && fill >= 0.8 && slab))
}

fn object(kind: YardKind, outline: Vec<Vec2>, source: Source) -> YardObject {
    YardObject { colour: None, surface: None, kind, outline, height_m: kind.default_height_m(), source }
}

pub fn on_commercial(m: &MapData, p: Vec2) -> bool {
    !m.lots.iter().any(|l| l.residential && point_in_polygon(p, &l.outline))
        && m.buildings.iter().enumerate().any(|(bi, b)| {
            (matches!(b.kind, BuildingKind::Shop | BuildingKind::Restaurant | BuildingKind::Other) || !m.stores_in(bi).is_empty())
                && sim::map::dist_to_boundary(&b.footprint, p) < 12.0
        })
}

pub fn interpret(m: &mut MapData, sure: bool) -> Seen {
    let g = area::grid::GridBounds::from_size(m.width, m.height, CELL);
    let mut seen = Seen { cells: vec![false; g.len()], g, any: false, sure };
    let kept: Vec<bool> = m.areas.iter().map(|a| match a.kind {
        AreaKind::Paved | AreaKind::CarPark => !a.modelled || drawn(m, &a.polygon),
        AreaKind::Bare => !a.modelled || a.surface.is_some() || (!ragged(&a.polygon) && signed_area(&a.polygon).abs() >= 40.0),
        _ => true,
    }).collect();
    for (a, _) in m.areas.iter().zip(&kept).filter(|(_, k)| !**k) { seen.stamp(&a.polygon); }
    let evidence = |y: &YardObject| !sure && (matches!(y.kind, YardKind::Driveway | YardKind::Patio) && ragged(&y.outline) || y.kind == YardKind::Driveway && slim(&y.outline));
    for y in m.yard_objects.iter().filter(|y| evidence(y)) { seen.stamp(&y.outline); }
    let mut kept = kept.into_iter();
    m.areas.retain(|_| kept.next().unwrap());
    let mut dropped_waters: Vec<Vec<Vec2>> = Vec::new();
    let streetside: Vec<bool> = m.yard_objects.iter().map(|y| {
        if !sure && matches!(y.kind, YardKind::HotTub | YardKind::Pool | YardKind::Trampoline | YardKind::PlaySet) && on_commercial(m, plots::centroid(&y.outline)) {
            if matches!(y.kind, YardKind::HotTub | YardKind::Pool) { dropped_waters.push(y.outline.clone()); }
            return true;
        }
        evidence(y) || !sure && y.kind == YardKind::Driveway && {
            let (a, b, _) = lots::drive_ends(&y.outline);
            plots::nearest_road(m, a).is_some_and(|(w, d)| { let e = dist_to_way(b, w); a.dist(b) > STRIP_M && (d - e).abs() < STRIP_SKEW_M && d.max(e) < w.outer_half() + STRIP_REACH_M })
        }
    }).collect();
    m.retain_yard_objects(|i, _| !streetside[i]);
    if !dropped_waters.is_empty() {
        m.areas.retain(|a| a.kind != AreaKind::Water || !dropped_waters.contains(&a.polygon));
    }
    let mut remapped_pools: Vec<(Vec<Vec2>, Vec<Vec2>)> = Vec::new();
    for y in m.yard_objects.iter_mut().filter(|y| !sure && matches!(y.kind, YardKind::Deck | YardKind::Porch | YardKind::RaisedBed | YardKind::Pool) && ragged(&y.outline)) {
        let Some((rect, l, w, _)) = area::geom::min_rect(&y.outline) else { continue };
        let area = l * w;
        if area < 1e-4 { continue }
        let (c, k) = (plots::centroid(&rect), (signed_area(&y.outline).abs() / area).sqrt().min(1.0));
        let clean: Vec<Vec2> = rect.into_iter().map(|p| Vec2::new((c.x + (p.x - c.x) * k).clamp(0.0, m.width), (c.y + (p.y - c.y) * k).clamp(0.0, m.height))).collect();
        if y.kind == YardKind::Pool { remapped_pools.push((y.outline.clone(), clean.clone())); }
        y.outline = clean;
    }
    for (old, clean) in remapped_pools {
        for a in m.areas.iter_mut().filter(|a| a.kind == AreaKind::Water && a.polygon == old) { a.polygon = clean.clone(); }
    }
    courts(m, &seen);
    seen
}

fn courts(m: &mut MapData, seen: &Seen) {
    let (gw, gh) = (seen.g.cols, seen.g.rows);
    let free: Vec<bool> = (0..seen.cells.len()).map(|i| seen.cells[i] && {
        let p = seen.centre(i);
        !m.roads.iter().chain(&m.alleys).any(|w| dist_to_way(p, w) < w.outer_half() + KERB_SLOP_M) && !m.lots.iter().any(|l| l.residential && point_in_polygon(p, &l.outline)) && !m.buildings.iter().any(|b| point_in_polygon(p, &b.footprint))
    }).collect();
    let r = (COURT_INNER_M / CELL) as i32;
    let on = |cells: &[bool], x: i32, y: i32| x >= 0 && y >= 0 && (x as usize) < gw && (y as usize) < gh && cells[y as usize * gw + x as usize];
    let disc: Vec<(i32, i32)> = (-r..=r).flat_map(|x| (-r..=r).map(move |y| (x, y))).filter(|(x, y)| x * x + y * y <= r * r).collect();
    let xy = |i: usize| ((i % gw) as i32, (i / gw) as i32);
    let core: Vec<bool> = (0..free.len()).map(|i| free[i] && { let (x, y) = xy(i); disc.iter().all(|(dx, dy)| on(&free, x + dx, y + dy)) }).collect();
    let mut open = vec![false; free.len()];
    for i in (0..core.len()).filter(|&i| core[i]) {
        let (x, y) = xy(i);
        for (dx, dy) in &disc { open[((y + dy) as usize) * gw + (x + dx) as usize] = true; }
    }
    let mut done = vec![false; open.len()];
    let mut found = Vec::new();
    for start in 0..open.len() {
        if !open[start] || done[start] { continue }
        let mask = area::geom::flood_fill(gw, gh, |x, y| open[y * gw + x] && !done[y * gw + x], (start % gw, start / gw));
        let mut blob = Vec::new();
        for (i, hit) in mask.into_iter().enumerate() {
            if hit { done[i] = true; blob.push(seen.centre(i)); }
        }
        if blob.len() as f32 * CELL * CELL < COURT_M2 { continue }
        let Some((rect, l, w, _)) = area::geom::min_rect(&blob) else { continue };
        let fill = blob.len() as f32 * CELL * CELL / (l * w).max(1e-4);
        let c = plots::centroid(&rect);
        let park = m.areas.iter().any(|a| a.kind.green() && a.contains(c));
        let served = m.roads.iter().chain(&m.alleys).any(|w| rect.iter().chain([&c]).any(|p| dist_to_way(*p, w) < w.outer_half() + 7.0));
        if fill >= PARK_FILL || fill >= COURT_FILL && !park && served { found.push(rect.to_vec()); }
    }
    let clear = |rect: &[Vec2]| !m.buildings.iter().any(|b| b.footprint.iter().any(|p| point_in_polygon(*p, rect)));
    found.retain(|r| clear(r));
    m.areas.extend(found.into_iter().map(|polygon| sim::map::Area::new(AreaKind::Paved, polygon.into_iter().map(|p| Vec2::new(p.x.clamp(0.0, m.width), p.y.clamp(0.0, m.height))).collect())));
}

fn roll(p: Vec2, salt: u32) -> f32 {
    (sim::map::vary(p.x, p.y, salt) % 1000) as f32 / 1000.0
}

fn reach(m: &MapData, s: &Site, u: f32, v: f32) -> Option<f32> {
    let (mut d, mut strayed) = (0.2, 0.0);
    while d < DRIVE_REACH_M {
        let p = s.frame.p(u, v + d);
        if streets::on_carriage(m, p, 0.0) { return Some(d) }
        if m.lots.iter().enumerate().any(|(i, l)| i != s.lot && l.residential && point_in_polygon(p, &l.outline)) { strayed += 0.2; }
        if d > 0.4 && m.is_blocked_scan(p) || strayed > 2.0 { return None }
        d += 0.2;
    }
    None
}

fn gap(m: &MapData, s: &Site, dir: f32) -> f32 {
    let u = if dir > 0.0 { s.u1 } else { s.u0 };
    let o = &m.lots[s.lot].outline;
    let vs = [s.front - 0.5, s.front - 2.5, s.front - 4.5];
    vs.iter().map(|&v| {
        let mut d = 0.1;
        while d < 6.0 && { let p = s.frame.p(u + dir * d, v); point_in_polygon(p, o) && !m.buildings.iter().enumerate().any(|(i, b)| i != s.building && point_in_polygon(p, &b.footprint)) } { d += 0.2; }
        d
    }).fold(f32::MAX, f32::min)
}

pub fn drives(m: &mut MapData, seen: &Seen, sites: &[Site]) {
    let wide = streets::america(m) || matches!(m.country.as_str(), "AU" | "NZ");
    let british = matches!(m.country.as_str(), "GB" | "IE");
    let mut added: Vec<YardObject> = Vec::new();
    for s in sites {
        let b = &m.buildings[s.building];
        if b.kind == BuildingKind::Apartments { continue }
        let lot = &m.lots[s.lot].outline;
        let attached = wide && b.garage.is_some_and(|g| g.attached == Some(true));
        let fronts = |y: &YardObject| y.outline.iter().map(|p| s.frame.uv(*p).0).fold((f32::MAX, f32::MIN), |(a, z), u| (a.min(u), z.max(u)));
        let feeds_any_wall = !m.garage_candidates(s.building).is_empty();
        let has_obs_drive = m.yard_objects.iter().any(|y| {
            y.kind == YardKind::Driveway
                && y.source != Source::Generated
                && (y.outline.iter().any(|p| point_in_polygon(*p, lot) || sim::map::dist_to_boundary(&b.footprint, *p) < 1.5)
                    || b.footprint.iter().any(|p| sim::map::dist_to_boundary(&y.outline, *p) < 1.5))
        });
        let has = feeds_any_wall
            || has_obs_drive
            || m.yard_objects.iter().chain(&added).any(|y| {
                y.kind == YardKind::Driveway
                    && (!attached || { let (a, z) = fronts(y); z.min(s.u1) - a.max(s.u0) >= 2.4 })
                    && y.outline.iter().chain([&plots::centroid(&y.outline)]).any(|p| point_in_polygon(*p, lot) && s.frame.uv(*p).1 > s.back)
            });
        let garage = m.buildings.iter().any(|g| g.kind == BuildingKind::Garage && point_in_polygon(plots::centroid(&g.footprint), lot));
        let alley = m.alleys.iter().any(|w| lot.iter().any(|p| dist_to_way(*p, w) < w.width * 0.5 + 4.0));
        if has || garage && !attached { continue }
        let width = if let Some(g) = b.garage.filter(|_| wide) { if g.cars >= 2 { 5.4 } else { 3.2 } } else if s.u1 - s.u0 > 13.0 && wide { 5.4 } else if wide { 3.2 } else { 2.8 };
        let row = b.kind == BuildingKind::Terrace || s.u1 - s.u0 < 7.5;
        let facade = (s.u0, s.u1);
        let mut choices: Vec<(f32, f32, f32, f32)> = Vec::new();
        for dir in [-1.0, 1.0] {
            if gap(m, s, dir) >= width + 0.3 {
                let u = if dir > 0.0 { facade.1 + width * 0.5 + 0.2 } else { facade.0 - width * 0.5 - 0.2 };
                let v0 = (s.front - 6.0).max(s.back + 0.5);
                if !attached || seen.share(s, (u - width * 0.5, u + width * 0.5), (v0, s.front + 2.0)) >= SEEN_DRIVE {
                    choices.push((u, v0, 0.25, width));
                }
            }
            if attached && facade.1 - facade.0 > width || facade.1 - facade.0 > width + 1.4 || row && wide && facade.1 - facade.0 > width {
                let u = if dir > 0.0 { facade.1 - width * 0.5 - 0.3 } else { facade.0 + width * 0.5 + 0.3 };
                let wall = (0..=8).map(|k| u - width * 0.5 + width * k as f32 / 8.0).map(|u| {
                    let mut v = s.front;
                    while v > s.back && !point_in_polygon(s.frame.p(u, v), &b.footprint) { v -= 0.2; }
                    v
                }).fold(f32::MIN, f32::max);
                let door = if (u - s.frame.uv(s.frame.at).0).abs() < width * 0.5 + 0.7 { -0.6 } else { 0.0 };
                choices.push((u, wall + 0.05, door, width));
            }
        }
        let scored = choices.into_iter().filter_map(|(u, v, bias, w)| {
            let d = reach(m, s, u, v)?;
            let (ok_l, ok_r) = (reach(m, s, u - w * 0.45, v)?, reach(m, s, u + w * 0.45, v)?);
            let ends = v + d.max(ok_l).max(ok_r) + 0.3;
            let share = seen.share(s, (u - w * 0.5, u + w * 0.5), (v, ends - 1.0));
            Some((share * 2.0 + bias + roll(s.frame.p(u, v), 3) * 0.05, share, u, v, ends, w))
        }).max_by(|a, b| a.0.total_cmp(&b.0));
        let Some((_, share, u, v, ends, w)) = scored else { continue };
        let depth = ends - v;
        let odds = match () {
            _ if alley => 0.0,
            _ if b.garage.is_some() => 1.0,
            _ if seen.sure => 0.0,
            _ if row && !wide && !british => 0.0,
            _ if share >= SEEN_DRIVE => 1.0,
            _ if wide && row => if b.year.unwrap_or(m.lots[s.lot].year_built) >= 1950 { 0.6 } else { 0.0 },
            _ if wide => if m.country == "US" && m.region == "na_west" { 0.95 } else { 0.88 },
            _ if british && row => if depth > 6.5 { 0.2 } else { 0.0 },
            _ if british => if depth > 6.0 { 0.75 } else { 0.0 },
            _ => 0.45,
        };
        if depth < 4.6 || roll(s.frame.at, 17) >= odds { continue }
        let outline = s.frame.rect(u - w * 0.5, u + w * 0.5, v, ends);
        let clash = m.yard_objects.iter().chain(&added).any(|y| !matches!(y.kind, YardKind::GardenBed | YardKind::Shrub | YardKind::Car | YardKind::Patio) && !(attached && y.kind == YardKind::Driveway) && (y.outline.iter().any(|p| point_in_polygon(*p, &outline)) || outline.iter().any(|p| point_in_polygon(*p, &y.outline))));
        if clash || !outline.iter().all(|p| m.in_bounds(*p)) { continue }
        added.push(object(YardKind::Driveway, outline, if share >= SEEN_DRIVE { Source::Observed } else { Source::Generated }));
    }
    m.yard_objects.extend(added);
}

pub fn patios(m: &mut MapData, seen: &Seen, sites: &[Site]) {
    for s in sites {
        let lot = m.lots[s.lot].outline.clone();
        let has = m.yard_objects.iter().any(|y| matches!(y.kind, YardKind::Patio | YardKind::Deck) && point_in_polygon(plots::centroid(&y.outline), &lot));
        let wall = |u: f32| {
            let mut v = s.back;
            while v < s.front && !point_in_polygon(s.frame.p(u, v), &m.buildings[s.building].footprint) { v += 0.2; }
            v
        };
        let best = [0.25, 0.5, 0.75].into_iter().flat_map(|t| [(1.6, 2.4), (2.4, 3.2), (3.0, 4.2)].map(|(h, d)| (s.u0 + (s.u1 - s.u0) * t, h, d))).map(|(u, half, depth)| {
            let v = wall(u - half * 0.8).min(wall(u + half * 0.8)).min(wall(u)) - 0.1;
            (seen.share(s, (u - half, u + half), (v - depth, v)) * (half * depth).sqrt(), u, half, v, depth)
        }).max_by(|a, b| a.0.total_cmp(&b.0));
        let Some((score, u, half, v, depth)) = best.filter(|_| !has) else { continue };
        if score < 0.5 * (half * depth).sqrt() { continue }
        let outline = s.frame.rect(u - half, u + half, v - depth, v);
        let clash = outline.iter().any(|p| !point_in_polygon(*p, &lot) || m.is_blocked_scan(*p)) || m.yard_objects.iter().any(|y| y.kind != YardKind::Shrub && (outline.iter().any(|p| point_in_polygon(*p, &y.outline)) || y.outline.iter().any(|p| point_in_polygon(*p, &outline))));
        if !clash { m.yard_objects.push(object(YardKind::Patio, outline, Source::Observed)); }
    }
}

fn entered(b: &sim::map::Building) -> bool {
    plots::is_home(b) || matches!(b.kind, BuildingKind::Shop | BuildingKind::Restaurant | BuildingKind::School) || b.kind == BuildingKind::Other && signed_area(&b.footprint).abs() > PUBLIC_M2
}

pub fn walks(m: &mut MapData) {
    let mut added = Vec::new();
    let mut pads = Vec::new();
    let grid = crate::lots::DriveGrid::new(m, WALK_W * 0.5);
    for b in m.buildings.iter().filter(|b| entered(b)) {
        let Some(d) = plots::Frame::of(m, b) else { continue };
        let reach = if matches!(b.kind, BuildingKind::House | BuildingKind::Terrace) { 45.0 } else { PUBLIC_REACH_M };
        let home = plots::centroid(&b.footprint);
        let own: Vec<usize> = (0..m.lots.len()).filter(|&i| point_in_polygon(home, &m.lots[i].outline) || point_in_polygon(d.p(0.0, 0.3), &m.lots[i].outline)).collect();
        let foreign = |p: Vec2| m.lots.iter().enumerate().any(|(i, l)| !own.contains(&i) && l.residential && point_in_polygon(p, &l.outline)) || reach < PUBLIC_REACH_M && m.areas.iter().any(|a| a.kind.green() && a.contains(p)) && !own.iter().any(|i| point_in_polygon(p, &m.lots[*i].outline));
        let porch = m.yard_objects.iter().filter(|y| matches!(y.kind, YardKind::Porch | YardKind::Deck) && (point_in_polygon(d.p(0.0, 0.4), &y.outline) || dist_to_boundary(&y.outline, d.p(0.0, 0.4)) < 0.6)).flat_map(|y| y.outline.iter().map(|p| d.uv(*p).1)).fold(0.0, f32::max);
        let start = if porch > 0.0 { porch + 1.1 } else { 0.8 };
        let drive = |p: Vec2| m.yard_objects.iter().any(|y| y.kind == YardKind::Driveway && point_in_polygon(p, &y.outline));
        let street = |p: Vec2| streets::on_street(m, p);
        let mut runs: Vec<Vec<Vec2>> = Vec::new();
        for (au, av) in [(0.0, 1.0), (1.0, 0.0), (-1.0, 0.0)] {
            let mut t = 0.3;
            while t < reach {
                let p = d.p(au * t, start + av * t);
                if t > 0.5 && (m.is_blocked_scan(p) || foreign(p)) || m.yard_objects.iter().any(|y| !matches!(y.kind, YardKind::Driveway | YardKind::GardenBed | YardKind::Shrub | YardKind::Patio | YardKind::Porch | YardKind::Deck) && point_in_polygon(p, &y.outline)) { break }
                if street(p) || drive(p) {
                    let from = if porch > 0.0 { d.p(0.0, 0.5) } else { d.p(0.0, start - 0.5) };
                    runs.push(vec![from, d.p(0.0, start), p]);
                    break;
                }
                t += 0.2;
            }
        }
        let len = |r: &Vec<Vec2>| area::geom::line_length(r);
        let detour = || {
            let run: Vec<Vec2> = std::iter::once(d.p(0.0, start - 0.5)).chain(grid.route(d.p(0.0, start), reach)?).collect();
            let strayed = run.windows(2).flat_map(|q| { let n = (q[0].dist(q[1]) * 2.0).ceil().max(1.0); (0..n as usize).map(move |k| q[0].lerp(q[1], (k as f32 + 0.5) / n)) }).filter(|p| foreign(*p)).count() as f32 * 0.5;
            (strayed <= MAX_STRAY_M).then_some(run)
        };
        let Some(mut best) = runs.into_iter().min_by(|a, b| len(a).total_cmp(&len(b))).or_else(detour) else {
            let clear_pad = |r: &Vec<Vec2>, strict: bool| r.iter().all(|p| m.in_bounds(*p) && !street(*p) && if strict { !m.is_blocked_scan(*p) } else { !m.buildings.iter().any(|b| point_in_polygon(*p, &b.footprint)) });
            let pad = [(0.75, 1.6), (0.6, 1.1), (0.45, 0.9)].into_iter().map(|(w, h)| d.rect(-w, w, 0.1, h)).find(|r| clear_pad(r, true))
                .or_else(|| [(0.6, 1.1), (0.45, 0.9)].into_iter().map(|(w, h)| d.rect(-w, w, 0.1, h)).find(|r| clear_pad(r, false)));
            if let Some(pad) = pad { pads.push(object(YardKind::Patio, pad, Source::Generated)); }
            continue
        };
        best.dedup_by(|a, b| a.dist(*b) < 0.05);
        if best.len() < 2 || len(&best) < 0.5 || best.iter().any(|p| !m.in_bounds(*p)) { continue }
        let mut w = Way::new(best, WALK_W);
        (w.edges, w.unlit, w.foot_access) = (Default::default(), true, Some(FootAccess::Private));
        w.surface = Some(if streets::america(m) { StreetSurface::Concrete } else { StreetSurface::PavingStones });
        added.push(w);
    }
    m.paths.extend(added);
    m.yard_objects.extend(pads);
}
