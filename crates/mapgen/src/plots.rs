use area::geom::{nearest_on_segment, simplify_line};
use sim::map::{dist_to_boundary, dist_to_way, door_of, point_in_polygon, signed_area, AreaKind, Building, BuildingKind, Lot, MapData, Vec2, Way};

pub const NEIGHBOUR_M: f32 = 70.0;
const SIDE_M: f32 = 11.0;
const FRONT_M: f32 = 40.0;
const BACK_M: f32 = 22.0;
const UNIT_M: f32 = 6.5;
const MIN_PLOT_M2: f32 = 30.0;
const MIN_OVERLAP_M2: f32 = 12.0;
const TIGHT_M: f32 = 0.9;
const ROOMY_M: f32 = 2.2;
const LINE_M: f32 = 1.4;
const STRIP_M: f32 = 2.4;
const YARD_M: f32 = 1.0;
const LINE_STEP_M: f32 = 1.0;
const ESTATE_M2: f32 = 6000.0;
const LODGE_M: f32 = 30.0;
const SAMPLE_M: f32 = 1.0;
const OUTHOUSE_M2: f32 = 75.0;
const OUTHOUSE_EAVE_M: f32 = 3.4;
const OUTHOUSE_WAY_M: f32 = 6.0;
const BEHIND_M: f32 = 7.0;

#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub at: Vec2,
    pub along: Vec2,
    pub out: Vec2,
}

impl Frame {
    pub fn of(m: &MapData, b: &Building) -> Option<Frame> {
        let d = door_of(b, &m.roads)?;
        Some(Frame { at: d.at, along: d.along, out: d.out })
    }
    pub fn uv(&self, p: Vec2) -> (f32, f32) {
        let d = p - self.at;
        (d.dot(self.along), d.dot(self.out))
    }
    pub fn p(&self, u: f32, v: f32) -> Vec2 {
        self.at + self.along * u + self.out * v
    }
    pub fn rect(&self, u0: f32, u1: f32, v0: f32, v1: f32) -> Vec<Vec2> {
        vec![self.p(u0, v0), self.p(u1, v0), self.p(u1, v1), self.p(u0, v1)]
    }
}

impl Site {
    pub fn has_door(&self) -> bool {
        (self.u0..=self.u1).contains(&0.0)
    }
}

#[derive(Clone, Debug)]
pub struct Site {
    pub building: usize,
    pub lot: usize,
    pub frame: Frame,
    pub u0: f32,
    pub u1: f32,
    pub back: f32,
    pub front: f32,
}

pub use area::geom::clip_half_plane as clip;
pub use sim::map::centroid;

pub fn is_home(b: &Building) -> bool {
    matches!(b.kind, BuildingKind::House | BuildingKind::Terrace | BuildingKind::Apartments)
}

pub fn outbuilding(b: &Building) -> bool {
    matches!(b.kind, BuildingKind::Shed | BuildingKind::Garage | BuildingKind::Greenhouse)
}

pub fn cadastral(a: &area::Area) -> bool {
    if a.known.lot_lines { return true }
    let lots: Vec<&Vec<area::Vec2>> = a.properties.iter().map(|p| &p.lot.boundary).collect();
    let key = |p: &area::Vec2| ((p.x * 5.0).round() as i32, (p.y * 5.0).round() as i32);
    let mut seen = std::collections::BTreeMap::new();
    for l in &lots {
        let corners: std::collections::BTreeSet<_> = l.iter().map(key).collect();
        for k in corners { *seen.entry(k).or_insert(0) += 1; }
    }
    let shared = lots.iter().filter(|l| l.iter().filter(|p| seen[&key(p)] > 1).count() >= 2).count();
    shared * 2 > lots.len()
}

pub fn spots(poly: &[Vec2]) -> Vec<Vec2> {
    let (lo, hi) = sim::map::bbox(poly);
    let (nx, ny) = (((hi.x - lo.x) / SAMPLE_M).ceil() as usize, ((hi.y - lo.y) / SAMPLE_M).ceil() as usize);
    (0..nx).flat_map(|i| (0..ny).map(move |j| (i, j))).map(|(i, j)| Vec2::new(lo.x + (i as f32 + 0.5) * SAMPLE_M, lo.y + (j as f32 + 0.5) * SAMPLE_M)).filter(|p| point_in_polygon(*p, poly)).collect()
}

fn held(m: &MapData, poly: &[Vec2]) -> Vec<(usize, Vec<Vec2>)> {
    let inside = spots(poly);
    m.lots.iter().enumerate().map(|(li, l)| (li, inside.iter().filter(|p| point_in_polygon(**p, &l.outline)).copied().collect::<Vec<_>>())).filter(|(_, p)| p.len() as f32 >= MIN_OVERLAP_M2).collect()
}

fn occupy(m: &mut MapData) {
    let homes: Vec<usize> = m.buildings.iter().filter(|b| is_home(b)).flat_map(|b| held(m, &b.footprint).into_iter().map(|h| h.0).collect::<Vec<_>>()).collect();
    let public = |l: &Lot| signed_area(&l.outline).abs() > ESTATE_M2 || m.roads.iter().filter(|w| !w.service).flat_map(|w| &w.points).any(|p| point_in_polygon(*p, &l.outline));
    let homes: Vec<usize> = homes.into_iter().filter(|&li| !public(&m.lots[li])).collect();
    for li in homes { m.lots[li].residential = true; }
}

pub fn sites(m: &MapData) -> Vec<Site> {
    let mut best: Vec<Option<(usize, Site)>> = vec![None; m.lots.len()];
    let mut homes = vec![0; m.lots.len()];
    for (bi, b) in m.buildings.iter().enumerate().filter(|(_, b)| is_home(b)) {
        let Some(frame) = Frame::of(m, b) else { continue };
        let shares = held(m, &b.footprint);
        let all = spots(&b.footprint).len();
        let row = shares.iter().filter(|s| s.1.len() * 5 < all * 3).count() > 1;
        let (mut back, mut front) = (f32::MAX, f32::MIN);
        for p in &b.footprint {
            let v = frame.uv(*p).1;
            (back, front) = (back.min(v), front.max(v));
        }
        for (li, here) in shares.into_iter().filter(|s| m.lots[s.0].residential) {
            let here: Vec<f32> = here.into_iter().map(|p| frame.uv(p).0).collect();
            if here.len() * 4 < all && !row { continue }
            homes[li] += usize::from(here.len() * 2 > all);
            let (u0, u1) = here.iter().fold((f32::MAX, f32::MIN), |(a, b), u| (a.min(u - SAMPLE_M * 0.5), b.max(u + SAMPLE_M * 0.5)));
            if best[li].as_ref().is_none_or(|(n, _)| here.len() > *n) { best[li] = Some((here.len(), Site { building: bi, lot: li, frame, u0, u1, back, front })); }
        }
    }
    best.into_iter().zip(homes).filter(|(_, n)| *n < crate::fill::COMMON_HOMES).filter_map(|(s, _)| s.map(|s| s.1)).collect()
}

fn divide(a: &[Vec2], b: &[Vec2]) -> (Vec2, Vec2) {
    let span = |poly: &[Vec2], n: Vec2| poly.iter().map(|p| p.dot(n)).fold((f32::MAX, f32::MIN), |(lo, hi), v| (lo.min(v), hi.max(v)));
    let (ca, cb) = (centroid(a), centroid(b));
    let axis = (ca - cb) / ca.dist(cb).max(1e-3);
    let mut best = (f32::MIN, ca, Vec2::new(1.0, 0.0));
    let edges = [a, b].into_iter().flat_map(|p| (0..p.len()).map(move |i| (p[i], p[(i + 1) % p.len()])));
    let normals = edges.filter_map(|(p, q)| { let l = p.dist(q); (l > 1.5).then(|| -((q - p) / l).perp()) });
    for n in normals.chain([axis]) {
        for n in [n, -n] {
            let (near, far) = (span(a, n).0, span(b, n).1);
            if near - far > best.0 { best = (near - far, n * ((near + far) * 0.5), n); }
        }
    }
    if best.0 < -1.5 { (ca.lerp(cb, 0.5), axis) } else { (best.1, best.2) }
}

pub struct Reach {
    pub side: f32,
    pub front: f32,
    pub back: f32,
}

pub fn plot(m: &MapData, home: &[Vec2], f: &Frame, reach: Reach, others: &[&[Vec2]]) -> Option<Vec<Vec2>> {
    let c = centroid(home);
    let (u0, u1, v0) = home.iter().map(|p| f.uv(*p)).fold((f32::MAX, f32::MIN, f32::MAX), |(a, b, v), p| (a.min(p.0), b.max(p.0), v.min(p.1)));
    let wild = |p: Vec2| m.areas.iter().any(|a| (a.kind.green() || a.kind == AreaKind::Water) && a.contains(p));
    let na = crate::streets::america(m);
    let mut depth = reach.back;
    while depth > 5.0 && (0..=4).filter(|i| wild(f.p(u0 + (u1 - u0) * *i as f32 / 4.0, v0 - depth + 1.0))).count() > 1 && !wild(c) { depth -= 1.5; }
    let mut poly = f.rect(u0 - reach.side, u1 + reach.side, v0 - depth, reach.front);
    for o in others { let (at, n) = divide(home, o); poly = clip(&poly, at, n); }
    for o in m.buildings.iter().filter(|o| !outbuilding(o)).map(|o| &o.footprint) {
        if !o.iter().any(|p| point_in_polygon(*p, &poly) && dist_to_boundary(&poly, *p) > 0.4) || home.iter().any(|p| point_in_polygon(*p, o) || dist_to_boundary(o, *p) < 0.3) { continue }
        let s = if signed_area(o) > 0.0 { 1.0 } else { -1.0 };
        let cut = (0..o.len()).filter_map(|i| {
            let (a, b) = (o[i], o[(i + 1) % o.len()]);
            let n = -((b - a) / a.dist(b).max(1e-3)).perp() * s;
            home.iter().all(|&p| (p - a).dot(n) > 0.2).then(|| clip(&poly, a + n * 0.3, n))
        }).filter(|p| p.len() >= 3).max_by(|a, b| signed_area(a).abs().total_cmp(&signed_area(b).abs()));
        if let Some(p) = cut { poly = p; }
    }
    let edges = m.roads.iter().map(|w| (w, w.outer_half().max(w.width * 0.5 + if na && !w.service { STRIP_M } else { 0.2 }) + 0.1)).chain(m.alleys.iter().map(|w| (w, w.width * 0.5 + 0.4))).chain(m.paths.iter().map(|w| (w, w.width * 0.5 + 0.4))).chain(m.railways.iter().map(|w| (w, 4.0)));
    for (w, reach) in edges {
        for s in w.points.windows(2) {
            let l = s[0].dist(s[1]);
            if l < 0.2 || poly.len() < 3 || sim::map::dist_seg(c, s[0], s[1]) > NEIGHBOUR_M { continue }
            let n = l.ceil() as usize;
            if !(0..=n).any(|i| { let q = s[0].lerp(s[1], i as f32 / n as f32); point_in_polygon(q, &poly) || dist_to_boundary(&poly, q) < reach - 0.02 }) { continue }
            let u = (s[1] - s[0]) / l;
            let normal = u.perp() * if u.cross(c - s[0]) >= 0.0 { 1.0 } else { -1.0 };
            let at = s[0] + normal * reach;
            if home.iter().all(|&p| (p - at).dot(normal) > -0.5) {
                poly = clip(&poly, at, normal);
            } else {
                let tight = s[0] + normal * (w.width * 0.5 + 0.1);
                if home.iter().all(|&p| (p - tight).dot(normal) > -0.2) {
                    poly = clip(&poly, tight, normal);
                } else if (c - s[0]).dot(normal) > 0.5 {
                    poly = clip(&poly, s[0] + normal * 0.1, normal);
                }
            }
        }
    }
    for a in m.areas.iter().filter(|a| matches!(a.kind, AreaKind::Water | AreaKind::Carriageway) && !a.contains(c) && a.edge_distance(c) < NEIGHBOUR_M) {
        let o = &a.polygon;
        let sgn = if signed_area(o) > 0.0 { 1.0 } else { -1.0 };
        let best = (0..o.len()).filter_map(|i| {
            let (p, q) = (o[i], o[(i + 1) % o.len()]);
            let l = p.dist(q);
            if l < 0.5 { return None }
            let n = -((q - p) / l).perp() * sgn;
            ((c - p).dot(n) > 0.0 && home.iter().all(|&h| (h - p).dot(n) > -0.1)).then(|| (sim::map::dist_seg(c, p, q), p + n * 0.2, n))
        }).min_by(|x, y| x.0.total_cmp(&y.0));
        if let Some((_, at, n)) = best {
            let cut = clip(&poly, at, n);
            if cut.len() >= 3 && signed_area(&cut).abs() > MIN_PLOT_M2 { poly = cut; }
        }
    }
    for (at, n) in [(Vec2::ZERO, Vec2::new(1.0, 0.0)), (Vec2::ZERO, Vec2::new(0.0, 1.0)), (Vec2::new(m.width, m.height), Vec2::new(-1.0, 0.0)), (Vec2::new(m.width, m.height), Vec2::new(0.0, -1.0))] { poly = clip(&poly, at, n); }
    for p in &mut poly { *p = Vec2::new(p.x.clamp(0.0, m.width), p.y.clamp(0.0, m.height)); }
    (poly.len() >= 3 && signed_area(&poly).abs() > MIN_PLOT_M2).then_some(poly)
}

fn lodges(m: &mut MapData) {
    let parks: Vec<sim::map::Area> = m.areas.iter().filter(|a| a.kind == AreaKind::Park && signed_area(&a.polygon).abs() > ESTATE_M2).cloned().collect();
    let homes: Vec<Vec2> = m.buildings.iter().filter(|b| is_home(b)).map(|b| centroid(&b.footprint)).collect();
    for b in m.buildings.iter_mut().filter(|b| is_home(b) && b.kind_source != sim::map::Source::Observed) {
        let c = centroid(&b.footprint);
        if homes.iter().filter(|h| h.dist(c) < LODGE_M).count() < 2 && parks.iter().any(|a| a.contains(c)) { b.kind = BuildingKind::Other; }
    }
}

fn outhouses(m: &mut MapData) {
    let far = |b: &Building, ways: &mut dyn Iterator<Item = &Way>| ways.flat_map(|w| b.footprint.iter().map(move |p| dist_to_way(*p, w) - w.width * 0.5)).fold(f32::MAX, f32::min);
    let homes: Vec<(usize, Vec2, f32, f32)> = m.buildings.iter().enumerate().filter(|(_, b)| matches!(b.kind, BuildingKind::House | BuildingKind::Terrace)).map(|(i, b)| (i, centroid(&b.footprint), signed_area(&b.footprint).abs(), far(b, &mut m.roads.iter().filter(|w| !w.service)))).collect();
    let behind: Vec<usize> = homes.iter().filter(|(i, c, size, road)| {
        let b = &m.buildings[*i];
        b.kind == BuildingKind::House && b.kind_source != sim::map::Source::Observed && *size < OUTHOUSE_M2 && b.height < OUTHOUSE_EAVE_M && b.storeys <= 1.0
            && homes.iter().any(|(j, q, s, r)| i != j && *s >= size * 0.9 && *r < road - BEHIND_M && q.dist(*c) < LODGE_M)
            && far(b, &mut m.roads.iter().chain(&m.alleys).chain(m.paths.iter().filter(|w| w.foot_access != Some(sim::map::FootAccess::Private)))) > OUTHOUSE_WAY_M
    }).map(|h| h.0).collect();
    for i in behind { m.buildings[i].kind = BuildingKind::Shed; }
}

pub fn onto_barriers(m: &mut MapData, barriers: &[(Vec2, Vec2)], first: usize) {
    for l in m.lots[first..].iter_mut().filter(|l| l.residential) {
        let n = l.outline.len();
        let mut out = Vec::new();
        for k in 0..n {
            let (p, q) = (l.outline[k], l.outline[(k + 1) % n]);
            let len = p.dist(q);
            if len < 0.1 { continue }
            let u = (q - p) / len;
            let near: Vec<&(Vec2, Vec2)> = barriers.iter().filter(|(a, b)| a.dist(*b) > 1e-3 && (*b - *a).norm().dot(u).abs() > 0.95).collect();
            let steps = (len / LINE_STEP_M).ceil() as usize;
            for i in 0..steps {
                let c = p.lerp(q, i as f32 / steps as f32);
                let hit = near.iter().map(|&&(a, b)| nearest_on_segment(c, a, b)).min_by(|a, b| a.dist(c).total_cmp(&b.dist(c)));
                out.push(hit.filter(|h| h.dist(c) < LINE_M).unwrap_or(c));
            }
        }
        if out.len() < 3 { continue }
        out.push(out[0]);
        let mut out = simplify_line(&out, 0.05);
        out.pop();
        for p in &mut out { *p = Vec2::new(p.x.clamp(0.0, m.width), p.y.clamp(0.0, m.height)); }
        if out.len() >= 3 && signed_area(&out).abs() > MIN_PLOT_M2 { l.outline = out; }
    }
}

fn share_lines(m: &mut MapData, first: usize) {
    for i in first..m.lots.len() {
        if !m.lots[i].residential { continue }
        let outline = m.lots[i].outline.clone();
        let mut dense: Vec<Vec2> = Vec::new();
        for k in 0..outline.len() {
            let (p, q) = (outline[k], outline[(k + 1) % outline.len()]);
            dense.push(p);
            let mut cuts: Vec<Vec2> = m.lots.iter().enumerate().filter(|(j, l)| *j != i && l.residential).flat_map(|(_, l)| l.outline.iter().copied()).filter(|c| sim::map::dist_seg(*c, p, q) < LINE_M && c.dist(p) > LINE_M && c.dist(q) > LINE_M).collect();
            cuts.sort_by(|a, b| a.dist(p).total_cmp(&b.dist(p)));
            dense.extend(cuts);
        }
        let home: Vec<&Building> = m.buildings.iter().filter(|b| point_in_polygon(centroid(&b.footprint), &outline)).collect();
        for p in &mut dense {
            let near = (0..m.lots.len()).filter(|&j| j != i && (j < first || j < i) && m.lots[j].residential).map(|j| {
                let (q, d) = sim::map::nearest_on_boundary(&m.lots[j].outline, *p);
                let c = m.lots[j].outline.iter().copied().min_by(|a, b| a.dist(*p).total_cmp(&b.dist(*p))).unwrap();
                if c.dist(*p) < LINE_M { (c, c.dist(*p)) } else { (q, d) }
            }).min_by(|a, b| a.1.total_cmp(&b.1));
            let Some((q, d)) = near.filter(|n| n.1 > 0.02 && n.1 < LINE_M) else { continue };
            let c = p.lerp(q, 0.5);
            let parted = m.roads.iter().any(|w| dist_to_way(c, w) < w.outer_half()) || m.paths.iter().chain(&m.alleys).any(|w| dist_to_way(c, w) < w.width * 0.5);
            if !parted && d > 0.0 && !home.iter().any(|b| point_in_polygon(q, &b.footprint) && dist_to_boundary(&b.footprint, q) > 0.4) { *p = q; }
        }
        dense.dedup_by(|a, b| a.dist(*b) < 0.05);
        if dense.len() >= 3 && signed_area(&dense).abs() > MIN_PLOT_M2 { m.lots[i].outline = dense; }
    }
}

pub fn complete(a: &area::Area, m: &mut MapData, barriers: &[(Vec2, Vec2)]) {
    lodges(m);
    outhouses(m);
    let real = cadastral(a);
    if real { occupy(m); }
    for li in 0..m.lots.len() {
        if real && m.buildings.iter().any(|b| is_home(b) && point_in_polygon(centroid(&b.footprint), &m.lots[li].outline)) { continue }
        let inside = spots(&m.lots[li].outline);
        let green = inside.iter().filter(|p| m.areas.iter().any(|a| a.kind.green() && a.contains(**p))).count();
        if inside.len() > 600 && green * 5 > inside.len() * 2 { m.lots[li].residential = false; }
    }
    let taken: Vec<usize> = if real { sites(m).iter().map(|s| s.building).collect() } else { Vec::new() };
    let mut units: Vec<(usize, Frame, Vec<Vec2>)> = Vec::new();
    for (bi, b) in m.buildings.iter().enumerate().filter(|(_, b)| !outbuilding(b)) {
        let Some(f) = Frame::of(m, b) else { continue };
        let (u0, u1) = b.footprint.iter().map(|p| f.uv(*p).0).fold((f32::MAX, f32::MIN), |(a, b), u| (a.min(u), b.max(u)));
        let n = if b.kind == BuildingKind::Terrace { ((u1 - u0) / UNIT_M).floor().max(1.0) as usize } else { 1 };
        for k in 0..n {
            let (a, z) = (u0 + (u1 - u0) * k as f32 / n as f32, u0 + (u1 - u0) * (k + 1) as f32 / n as f32);
            let piece = clip(&clip(&b.footprint, f.p(a, 0.0), f.along), f.p(z, 0.0), -f.along);
            if piece.len() >= 3 { units.push((bi, f, piece)); }
        }
    }
    let made: Vec<(usize, Vec<Vec2>)> = units.iter().enumerate().filter_map(|(i, (bi, f, piece))| {
        let b = &m.buildings[*bi];
        if !matches!(b.kind, BuildingKind::House | BuildingKind::Terrace) || signed_area(&b.footprint).abs() < 30.0 || real && (taken.contains(bi) || !held(m, &b.footprint).is_empty()) { return None }
        let c = centroid(piece);
        let others: Vec<&[Vec2]> = units.iter().enumerate().filter(|(j, o)| *j != i && centroid(&o.2).dist(c) < NEIGHBOUR_M).map(|(_, o)| o.2.as_slice()).collect();
        let yard = || sim::map::outset(piece, YARD_M).into_iter().map(|p| Vec2::new(p.x.clamp(0.0, m.width), p.y.clamp(0.0, m.height))).collect();
        Some((*bi, plot(m, piece, f, Reach { side: SIDE_M, front: FRONT_M, back: BACK_M }, &others).unwrap_or_else(yard)))
    }).collect();
    let mut used = vec![false; m.lots.len()];
    let original = m.lots.len();
    for (bi, outline) in made {
        let c = centroid(&m.buildings[bi].footprint);
        let old = if real { None } else { (0..original).find(|&li| !used[li] && point_in_polygon(c, &m.lots[li].outline)) };
        match old {
            Some(li) => { used[li] = true; m.lots[li].outline = outline; m.lots[li].residential = true; }
            None => m.lots.push(Lot { outline, storeys: m.buildings[bi].storeys, year_built: m.buildings[bi].year.unwrap_or(0), residential: true }),
        }
    }
    for b in m.buildings.iter().filter(|b| matches!(b.kind, BuildingKind::House | BuildingKind::Terrace) && signed_area(&b.footprint).abs() >= 30.0).cloned().collect::<Vec<_>>() {
        let c = centroid(&b.footprint);
        let grounds = |l: &Lot| point_in_polygon(c, &l.outline) && (l.residential || real);
        if m.lots.iter().any(grounds) { continue }
        let outline = sim::map::outset(&b.footprint, YARD_M).into_iter().map(|p| Vec2::new(p.x.clamp(0.0, m.width), p.y.clamp(0.0, m.height))).collect();
        m.lots.push(Lot { outline, storeys: b.storeys, year_built: b.year.unwrap_or(0), residential: true });
    }
    let first = if real { original } else { 0 };
    onto_barriers(m, barriers, first);
    share_lines(m, first);
    if !real {
        for li in (0..original).filter(|li| !used[*li]) { m.lots[li].residential = false; }
    }
}

pub fn entrances(a: &area::Area, m: &mut MapData) {
    let opens = |p: Vec2, own: Option<&Vec<Vec2>>| m.in_bounds(p) && !m.is_blocked_scan(p) && own.is_none_or(|o| point_in_polygon(p, o) || !m.lots.iter().any(|l| l.residential && point_in_polygon(p, &l.outline)));
    let by_building: Vec<(Vec2, Vec<area::Entrance>)> = a.all_buildings().filter(|b| !b.entrances.is_empty()).map(|b| (centroid(&b.footprint), b.entrances.clone())).collect();
    let lanes = !crate::streets::america(m);
    let mut secondary: Vec<(usize, Vec<(u32, f32)>)> = Vec::new();
    let chosen: Vec<(usize, u32, Option<f32>)> = m.buildings.iter().enumerate().filter(|(_, b)| !outbuilding(b)).filter_map(|(bi, b)| {
        let n = b.footprint.len();
        let edge = |i: usize| (b.footprint[i], b.footprint[(i + 1) % n]);
        let s = if signed_area(&b.footprint) > 0.0 { 1.0 } else { -1.0 };
        let bc = centroid(&b.footprint);
        let own = m.lots.iter().filter(|l| l.residential).find(|l| point_in_polygon(bc, &l.outline)).map(|l| &l.outline);
        let reach = |at: Vec2, out: Vec2, lot: Option<&Vec<Vec2>>| {
            let mut t = 0.3;
            while t < FRONT_M {
                let p = at + out * t;
                if !m.in_bounds(p) { return if t < ROOMY_M { 0.0 } else { t } }
                if m.roads.iter().any(|w| dist_to_way(p, w) < w.outer_half()) || m.paths.iter().chain(m.alleys.iter().filter(|_| lanes)).any(|w| dist_to_way(p, w) < w.width * 0.5) || m.areas.iter().any(|a| a.kind.street() && a.contains(p)) { return FRONT_M }
                if !opens(p, lot) { break }
                t += 0.4;
            }
            t
        };
        let proj = |pos: Vec2| {
            (0..n).filter_map(|i| {
                let (p, q) = edge(i);
                let l = p.dist(q);
                if l < 1.2 { return None }
                let t = (nearest_on_segment(pos, p, q).dist(p) / l).clamp(0.15, 0.85);
                let on = p.lerp(q, t);
                let d = pos.dist(on);
                let o = -((q - p) / l).perp() * s;
                (d < 1.2 && reach(on, o, None) > TIGHT_M).then_some((i as u32, t, d))
            }).min_by(|x, y| x.2.total_cmp(&y.2))
        };
        let mine: Vec<area::Entrance> = by_building.iter().filter(|(c, _)| c.dist(bc) < 1.0).flat_map(|(_, es)| es.iter().copied()).collect();
        let projected: Vec<(bool, u32, f32, f32)> = mine.iter().filter_map(|e| proj(e.position).map(|(i, t, d)| (e.main, i, t, d))).collect();
        let primary = projected.iter().enumerate().filter(|(_, p)| p.0).min_by(|(_, x), (_, y)| x.3.total_cmp(&y.3))
            .or_else(|| projected.iter().enumerate().min_by(|(_, x), (_, y)| x.3.total_cmp(&y.3)))
            .map(|(idx, p)| (idx, p.1, p.2));
        let secs: Vec<(u32, f32)> = projected.iter().enumerate().filter(|(idx, _)| primary.is_none_or(|(pi, _, _)| *idx != pi)).map(|(_, p)| (p.1, p.2)).collect();
        if !secs.is_empty() { secondary.push((bi, secs)); }
        if let Some((_, i, t)) = primary { return Some((bi, i, Some(t))) }
        let d = door_of(b, &m.roads)?;
        let shares = held(m, &b.footprint);
        let row = shares.iter().filter(|s| s.1.len() * 5 < spots(&b.footprint).len() * 3).count() > 1;
        if !is_home(b) { return None }
        let near = |p: Vec2| m.roads.iter().map(|w| dist_to_way(p, w) - w.width * 0.5).chain(m.alleys.iter().filter(|_| lanes).map(|w| dist_to_way(p, w) - w.width * 0.5 + 4.0)).fold(f32::MAX, f32::min);
        let gather = |lot: Option<&Vec<Vec2>>| -> Vec<(u32, Option<f32>, f32, f32, bool)> {
            (0..n).flat_map(|i| {
                let (p, q) = edge(i);
                let l = p.dist(q);
                let out = -((q - p) / l.max(1e-3)).perp() * s;
                let ts: &[f32] = if l >= 4.0 { &[0.5, 0.25, 0.75] } else { &[0.5] };
                ts.iter().filter_map(move |&f| {
                    if l < 1.5 { return None }
                    let c = p.lerp(q, f);
                    let r = reach(c, out, lot);
                    (r > TIGHT_M).then(|| (i as u32, Some(f), r, near(c), l >= 2.4))
                }).collect::<Vec<_>>()
            }).collect()
        };
        let mut faces = gather(own);
        let lot = if !faces.iter().any(|f| f.2 >= FRONT_M) {
            let open = gather(None);
            if open.iter().any(|f| f.2 >= FRONT_M) || faces.is_empty() { faces = open; None } else { own }
        } else {
            own
        };
        let best = faces.into_iter().min_by(|a, b| (b.2 >= FRONT_M).cmp(&(a.2 >= FRONT_M)).then((b.2 > ROOMY_M).cmp(&(a.2 > ROOMY_M))).then(b.4.cmp(&a.4)).then(a.3.total_cmp(&b.3)))?;
        let dr = reach(d.at, d.out, lot);
        if row && dr >= ROOMY_M { return None }
        let stays = dr >= FRONT_M && near(d.at) < best.3 + 4.0;
        (!stays).then_some((bi, best.0, best.1))
    }).collect();
    for (bi, e, t) in chosen { m.buildings[bi].entrance = Some(e); m.buildings[bi].entrance_t = t; }
    for (bi, secs) in secondary { m.buildings[bi].secondary_entrances = secs; }
}

pub fn nearest_road(m: &MapData, p: Vec2) -> Option<(&Way, f32)> {
    m.roads.iter().filter(|w| !w.service).map(|w| (w, dist_to_way(p, w))).min_by(|a, b| a.1.total_cmp(&b.1))
}
