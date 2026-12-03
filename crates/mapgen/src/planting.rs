
use sim::core::rng::Rng;
use sim::map::{dist_seg, dist_to_way, door_of, point_in_polygon, BuildingKind, MapData, Source, Vec2, YardKind, YardObject};

const SALT: u64 = 0x5A17_0E11_0000_0011;
const SLOT_M: f32 = 1.6;
const OUT_M: f32 = 0.75;
const PASSAGE_M: f32 = 2.1;

struct Rates {
    front: f32,
    street_side: f32,
    side: f32,
    back: f32,
    flower_box: f32,
    row: f32,
}

fn rates(region: &str) -> Rates {
    match region {
        "na_east" | "na_west" => Rates { front: 0.95, street_side: 0.75, side: 0.35, back: 0.1, flower_box: 0.1, row: 0.7 },
        "uk_ireland" => Rates { front: 0.55, street_side: 0.35, side: 0.12, back: 0.08, flower_box: 0.12, row: 0.6 },
        "europe_central" => Rates { front: 0.45, street_side: 0.3, side: 0.12, back: 0.08, flower_box: 0.06, row: 0.6 },
        _ => Rates { front: 0.7, street_side: 0.45, side: 0.2, back: 0.1, flower_box: 0.08, row: 0.6 },
    }
}

fn octagon(c: Vec2, r: f32) -> Vec<Vec2> {
    (0..8).map(|k| c + Vec2::new(1.0, 0.0).rot(std::f32::consts::TAU * (k as f32 + 0.5) / 8.0) * r).collect()
}

struct Obstacles<'a> {
    m: &'a MapData,
    boxes: Vec<(Vec2, Vec2)>,
    trunks: Vec<(Vec2, f32)>,
}

impl Obstacles<'_> {
    fn in_object(&self, p: Vec2, pad: f32) -> bool {
        self.boxes.iter().zip(&self.m.yard_objects).any(|((lo, hi), y)| {
            p.x >= lo.x - pad && p.x <= hi.x + pad && p.y >= lo.y - pad && p.y <= hi.y + pad && (point_in_polygon(p, &y.outline) || sim::map::dist_to_boundary(&y.outline, p) < pad)
        })
    }
    fn near_fence(&self, p: Vec2, r: f32) -> bool {
        self.m.fences.iter().any(|f| f.points.windows(2).any(|s| dist_seg(p, s[0], s[1]) < r))
    }
    fn near_way(&self, p: Vec2, pad: f32) -> bool {
        self.m.roads.iter().chain(&self.m.alleys).any(|w| dist_to_way(p, w) <= w.outer_half() + pad)
            || self.m.paths.iter().any(|w| dist_to_way(p, w) <= w.width * 0.5 + pad)
    }
    fn fits(&self, c: Vec2, r: f32, own: usize) -> bool {
        let m = self.m;
        let ring = octagon(c, r + 0.1);
        std::iter::once(c).chain(ring).all(|p| !m.is_blocked_scan(p) && !self.in_object(p, 0.15) && !self.near_way(p, 0.2))
            && c.dist(m.spawn) >= 2.0
            && !self.near_fence(c, r + 0.45)
            && !m.drainpipes.iter().any(|d| d.pos.dist(c) < r + 0.6)
            && !self.trunks.iter().any(|(t, tr)| t.dist(c) < r + tr + 0.3)
            && m.buildings.iter().enumerate().all(|(k, b)| k == own || sim::map::dist_to_boundary(&b.footprint, c) > r + 1.2)
    }
}

pub fn add_planting(m: &mut MapData, seed: u64) {
    let rates = rates(&m.region);
    let mut rng = Rng::new(seed ^ SALT);
    let trunks: Vec<(Vec2, f32)> = m.trees.iter()
        .filter_map(|t| m.props.get(t.prop as usize).map(|p| (p.pos, t.trunk_radius_m)))
        .chain(m.props.iter().filter(|p| p.kind == sim::map::PropKind::Tree).map(|p| (p.pos, 0.3)))
        .chain(m.openings.iter().filter_map(|o| {
            let f = m.fences.get(o.fence as usize)?;
            (f.points.len() >= 2).then(|| (area::geom::polyline_at(&f.points, (o.s0 + o.s1) * 0.5), (o.s1 - o.s0) * 0.5 + 0.5))
        }))
        .collect();
    let boxes: Vec<(Vec2, Vec2)> = m.yard_objects.iter().map(|y| sim::map::bbox(&y.outline)).collect();
    let obs = Obstacles { m, boxes, trunks };
    let mut added: Vec<YardObject> = Vec::new();
    for bi in 0..m.buildings.len() {
        let b = &m.buildings[bi];
        if !matches!(b.kind, BuildingKind::House | BuildingKind::Terrace) && !(b.kind == BuildingKind::Apartments && b.storeys <= 4.0) { continue; }
        let door = door_of(b, &m.roads);
        let poly = &b.footprint;
        let sgn = if sim::map::signed_area(poly) > 0.0 { 1.0 } else { -1.0 };
        for i in 0..poly.len() {
            let (a, e) = (poly[i], poly[(i + 1) % poly.len()]);
            let len = a.dist(e);
            if len < 3.5 { continue; }
            let u = (e - a) / len;
            let out = -u.perp() * sgn;
            let mid = a.lerp(e, 0.5);
            let road_d = |p: Vec2| m.roads.iter().map(|w| dist_to_way(p, w) - w.width * 0.5).fold(f32::INFINITY, f32::min);
            let is_door = door.is_some_and(|d| d.edge == i);
            let faces_street = road_d(mid + out * 8.0) < road_d(mid) - 5.0;
            let back = door.is_some_and(|d| d.out.dot(out) < -0.5);
            let p_keep = if is_door { rates.front.min(0.62) } else if faces_street { rates.street_side.min(0.62) } else if back { rates.back } else { rates.side };
            if rng.unit_f32() >= p_keep { continue; }
            let slots = ((len - 1.2) / SLOT_M).floor().max(1.0) as usize;
            let cluster_a = rng.unit_f32() * len;
            let cluster_b = if len > 8.0 { rng.unit_f32() * len } else { -100.0 };
            for k in 0..slots {
                let base_s = (len - (slots - 1) as f32 * SLOT_M) * 0.5 + k as f32 * SLOT_M;
                let s = (base_s + (rng.unit_f32() * 2.0 - 1.0) * 0.35).clamp(0.6, (len - 0.6).max(0.6));
                if (s - cluster_a).abs() > 2.6 && (s - cluster_b).abs() > 2.2 { continue; }
                if door.filter(|_| is_door).is_some_and(|d| (a + u * s - d.at).dot(u).abs() < 1.5) || rng.unit_f32() > rates.row { continue; }
                let flower_box = (is_door || faces_street) && rng.unit_f32() < rates.flower_box;
                let r = 0.35 + 0.35 * rng.unit_f32();
                let c = a + u * s + out * (OUT_M + (rng.unit_f32() - 0.5) * 0.25 + (r - 0.5).max(0.0));
                let beyond = a + u * s + out * PASSAGE_M;
                if m.is_blocked_scan(beyond) || obs.near_fence(beyond, 0.3) { continue; }
                let clash_new = |p: Vec2, pad: f32| added.iter().any(|y| point_in_polygon(p, &y.outline) || sim::map::dist_to_boundary(&y.outline, p) < pad);
                if flower_box {
                    let cb = a + u * s + out * 0.55;
                    let outline = [(-0.7, -0.28), (0.7, -0.28), (0.7, 0.28), (-0.7, 0.28)].map(|(sa, so)| cb + u * sa + out * so).to_vec();
                    if outline.iter().all(|p| obs.fits(*p, 0.05, bi) && !clash_new(*p, 0.1)) && obs.fits(cb, 0.2, bi) {
                        added.push(YardObject { colour: None, surface: None, kind: YardKind::RaisedBed, outline, height_m: 0.3, source: Source::Generated });
                    }
                } else if obs.fits(c, r, bi) && !clash_new(c, r + 0.05) {
                    added.push(YardObject { colour: None, surface: None, kind: YardKind::Shrub, outline: octagon(c, r), height_m: 0.55 + 0.5 * rng.unit_f32(), source: Source::Generated });
                }
            }
        }
    }
    m.yard_objects.extend(added);
}
