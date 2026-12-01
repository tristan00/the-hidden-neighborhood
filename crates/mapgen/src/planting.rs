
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
    (0..8).map(|k| {
        let a = std::f32::consts::TAU * (k as f32 + 0.5) / 8.0;
        Vec2::new(c.x + r * a.cos(), c.y + r * a.sin())
    }).collect()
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
        let pts = std::iter::once(c).chain(ring.iter().copied());
        for p in pts {
            if m.is_blocked_scan(p) || self.in_object(p, 0.15) || self.near_way(p, 0.2) {
                return false;
            }
        }
        if (c.x - m.spawn.x).hypot(c.y - m.spawn.y) < 2.0 || self.near_fence(c, r + 0.45) {
            return false;
        }
        if m.drainpipes.iter().any(|d| (d.pos.x - c.x).hypot(d.pos.y - c.y) < r + 0.6) {
            return false;
        }
        if self.trunks.iter().any(|(t, tr)| (t.x - c.x).hypot(t.y - c.y) < r + tr + 0.3) {
            return false;
        }
        m.buildings.iter().enumerate().all(|(k, b)| k == own || sim::map::dist_to_boundary(&b.footprint, c) > r + 1.2)
    }
}

pub fn add_planting(m: &mut MapData, seed: u64) {
    let rates = rates(&m.region);
    let mut rng = Rng::new(seed ^ SALT);
    let trunks: Vec<(Vec2, f32)> = m
        .trees
        .iter()
        .filter_map(|t| m.props.get(t.prop as usize).map(|p| (p.pos, t.trunk_radius_m)))
        .chain(m.props.iter().filter(|p| p.kind == sim::map::PropKind::Tree).map(|p| (p.pos, 0.3)))
        .chain(m.openings.iter().filter_map(|o| {
            let f = m.fences.get(o.fence as usize)?;
            let (a, b) = (f.points[0], *f.points.get(1)?);
            let t = (o.s0 + o.s1) * 0.5 / (b.x - a.x).hypot(b.y - a.y).max(1e-6);
            (t <= 1.0).then(|| (Vec2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t), (o.s1 - o.s0) * 0.5 + 0.5))
        }))
        .collect();
    let mut added: Vec<YardObject> = Vec::new();
    for bi in 0..m.buildings.len() {
        let b = &m.buildings[bi];
        if !matches!(b.kind, BuildingKind::House | BuildingKind::Terrace) && !(b.kind == BuildingKind::Apartments && b.storeys <= 4.0) {
            continue;
        }
        let door = door_of(b, &m.roads);
        let poly = b.footprint.clone();
        let n = poly.len();
        let ccw = sim::map::signed_area(&poly) > 0.0;
        for i in 0..n {
            let (a, e) = (poly[i], poly[(i + 1) % n]);
            let len = (e.x - a.x).hypot(e.y - a.y);
            if len < 3.5 {
                continue;
            }
            let u = Vec2::new((e.x - a.x) / len, (e.y - a.y) / len);
            let out = if ccw { Vec2::new(u.y, -u.x) } else { Vec2::new(-u.y, u.x) };
            let mid = Vec2::new((a.x + e.x) * 0.5, (a.y + e.y) * 0.5);
            let road_d = |p: Vec2| m.roads.iter().map(|w| dist_to_way(p, w) - w.width * 0.5).fold(f32::INFINITY, f32::min);
            let is_door = door.is_some_and(|d| d.edge == i);
            let faces_street = road_d(Vec2::new(mid.x + out.x * 8.0, mid.y + out.y * 8.0)) < road_d(mid) - 5.0;
            let back = door.is_some_and(|d| d.out.x * out.x + d.out.y * out.y < -0.5);
            let p_keep = if is_door {
                rates.front
            } else if faces_street {
                rates.street_side
            } else if back {
                rates.back
            } else {
                rates.side
            };
            if rng.unit_f32() >= p_keep.min(0.95) + 0.05 {
                continue;
            }
            let slots = ((len - 1.2) / SLOT_M).floor().max(1.0) as usize;
            let obs = Obstacles { m, boxes: m.yard_objects.iter().chain(&added).map(|y| sim::map::bbox(&y.outline)).collect(), trunks: trunks.clone() };
            for k in 0..slots {
                let s = (len - (slots - 1) as f32 * SLOT_M) * 0.5 + k as f32 * SLOT_M;
                if let Some(d) = door.filter(|_| is_door) {
                    let ds = (a.x + u.x * s - d.at.x) * u.x + (a.y + u.y * s - d.at.y) * u.y;
                    if ds.abs() < 1.5 {
                        continue;
                    }
                }
                let roll = rng.unit_f32();
                if roll > rates.row {
                    continue;
                }
                let flower_box = (is_door || faces_street) && rng.unit_f32() < rates.flower_box;
                let r = 0.4 + 0.22 * rng.unit_f32();
                let c = Vec2::new(a.x + u.x * s + out.x * (OUT_M + (r - 0.5).max(0.0)), a.y + u.y * s + out.y * (OUT_M + (r - 0.5).max(0.0)));
                let beyond = Vec2::new(a.x + u.x * s + out.x * PASSAGE_M, a.y + u.y * s + out.y * PASSAGE_M);
                if m.is_blocked_scan(beyond) || obs.near_fence(beyond, 0.3) {
                    continue;
                }
                let clash_new = |p: Vec2, pad: f32| added.iter().any(|y| point_in_polygon(p, &y.outline) || sim::map::dist_to_boundary(&y.outline, p) < pad);
                if flower_box {
                    let (hl, hw) = (0.7, 0.28);
                    let cb = Vec2::new(a.x + u.x * s + out.x * 0.55, a.y + u.y * s + out.y * 0.55);
                    let corner = |sa: f32, so: f32| Vec2::new(cb.x + u.x * sa + out.x * so, cb.y + u.y * sa + out.y * so);
                    let outline = vec![corner(-hl, -hw), corner(hl, -hw), corner(hl, hw), corner(-hl, hw)];
                    if outline.iter().all(|p| obs.fits(*p, 0.05, bi) && !clash_new(*p, 0.1)) && obs.fits(cb, 0.2, bi) {
                        added.push(YardObject { colour: None, surface: None, kind: YardKind::RaisedBed, outline, height_m: 0.3, source: Source::Generated });
                    }
                    continue;
                }
                if !obs.fits(c, r, bi) || clash_new(c, r + 0.05) {
                    continue;
                }
                let h = 0.55 + 0.5 * rng.unit_f32();
                added.push(YardObject { colour: None, surface: None, kind: YardKind::Shrub, outline: octagon(c, r), height_m: h, source: Source::Generated });
            }
        }
    }
    m.yard_objects.extend(added);
}
