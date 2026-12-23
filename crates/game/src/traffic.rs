use crate::rng::Rng;
use crate::roads::offset;
use crate::{def, Ctx};
use anyhow::Result;
use map::game::{Car, Flow};
use map::gx::{self, P};
use map::schema::{Map, Pt};
use serde::Deserialize;
use std::collections::BTreeMap;

const AADT: &str = "aadt";

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct NoParking {
    pub junction: f64,
    pub crossing: f64,
    pub hydrant: f64,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct TrafficDef {
    pub car: [f64; 2],
    pub bus: [f64; 2],
    pub tram: [f64; 2],
    pub van: [f64; 2],
    pub bicycle: [f64; 2],
    pub kerb_stall: f64,
    pub car_step: f64,
    pub car_height: f64,
    pub car_crosses: Vec<String>,
    pub kerb_default_classes: Vec<String>,
    pub travel_lane: f64,
    pub parking_lane: f64,
    pub bay_stall: f64,
    pub kerb_max: f64,
    pub bay_max: f64,
    pub drive_gap: f64,
    pub no_parking: BTreeMap<String, NoParking>,
    pub aadt: BTreeMap<String, f64>,
    pub active: [f64; 2],
    pub headway: [f64; 2],
    pub tram_headway: f64,
    pub tram_active: [f64; 2],
    pub rail_kinds: Vec<String>,
    pub van_headway: f64,
    pub van_active: [f64; 2],
    pub bike_stands: Vec<String>,
    pub bike_share: f64,
    pub bus_modes: Vec<String>,
    pub observed_car: String,
    pub pull_out: f64,
    pub pull_out_speed: f64,
    pub drive_out_speed: f64,
    pub measure: crate::drivable::MeasureDef,
}

pub fn td() -> Result<TrafficDef> {
    def("traffic")
}

const S_PER_DAY: f64 = map::units::HOURS_PER_DAY * map::units::MIN_PER_HOUR * map::units::MIN_PER_HOUR;

fn p(q: Pt) -> P {
    P { x: q[0], y: q[1] }
}

struct BldBox {
    x0: f64,
    x1: f64,
    y0: f64,
    y1: f64,
    rings: Vec<Vec<Pt>>,
}

fn car_bld_boxes(map: &Map) -> Vec<BldBox> {
    map.buildings
        .iter()
        .filter(|b| !b.rings.is_empty() && !b.rings[0].is_empty())
        .map(|b| {
            let (mut x0, mut x1, mut y0, mut y1) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
            for &[x, y] in &b.rings[0] {
                x0 = x0.min(x);
                x1 = x1.max(x);
                y0 = y0.min(y);
                y1 = y1.max(y);
            }
            BldBox { x0, x1, y0, y1, rings: b.rings.clone() }
        })
        .collect()
}

fn car_tree_circles(map: &Map) -> Vec<(Pt, f64)> {
    map.trees
        .iter()
        .filter(|t| t.height > 1.5)
        .map(|t| {
            let dia = if t.trunk > 0.0 { t.trunk } else { 0.14 + 0.012 * t.height };
            (t.p, (dia * 0.5).clamp(0.12, 0.6) + 0.25)
        })
        .collect()
}

fn car_footprint_clear(q: Pt, dir: Pt, length: f64, width: f64, g: &crate::grid::Grid, blds: &[BldBox], trees: &[(Pt, f64)]) -> bool {
    let dl = (dir[0] * dir[0] + dir[1] * dir[1]).sqrt();
    if dl < 0.5 {
        return false;
    }
    let (ux, uy) = (dir[0] / dl, dir[1] / dl);
    let (px, py) = (-uy, ux);
    let pad = 0.15;
    let hl = length * 0.5 + pad;
    let hw = width * 0.5 + pad;
    let samples = [
        (0.0, 0.0),
        (hl, hw),
        (hl, -hw),
        (-hl, hw),
        (-hl, -hw),
        (hl, 0.0),
        (-hl, 0.0),
        (0.0, hw),
        (0.0, -hw),
    ];
    for (al, ac) in samples {
        let pt = [q[0] + ux * al + px * ac, q[1] + uy * al + py * ac];
        if g.f.at(pt).is_some_and(|k| g.bld[k] != 0) {
            return false;
        }
        if blds.iter().any(|b| pt[0] >= b.x0 && pt[0] <= b.x1 && pt[1] >= b.y0 && pt[1] <= b.y1 && crate::route::inside(pt, &b.rings)) {
            return false;
        }
    }
    for &(tp, tr) in trees {
        let rx = tp[0] - q[0];
        let ry = tp[1] - q[1];
        let along = (rx * ux + ry * uy).abs();
        let across = (rx * px + ry * py).abs();
        if along < hl + tr && across < hw + tr {
            return false;
        }
    }
    true
}

fn kerb_spaces(map: &Map, t: &TrafficDef, np: &NoParking, junctions: &[Pt], keep_right: bool) -> Vec<(Pt, Pt)> {
    let hydrants: Vec<Pt> = map.props.iter().filter(|q| q.kind == "fire_hydrant").map(|q| q.p).collect();
    let crossings: Vec<Vec<P>> = map.markings.iter().filter(|m| m.kind.contains("cross")).map(|m| m.line.iter().map(|q| p(*q)).collect()).collect();
    let drives: Vec<geo::MultiPolygon> = map.surfaces.iter().filter(|s| s.kind == "driveway").map(|s| gx::poly_of(&s.rings)).collect();
    let mut out = vec![];
    for s in &map.streets {
        if s.context || s.bridge || s.parking_regime.as_deref() == Some("none") {
            continue;
        }
        let lanes = if s.oneway { s.lanes.max(1) } else { s.lanes.max(2) } as f64;
        let spare = s.half[0] + s.half[1] - lanes * t.travel_lane;
        let fit = (spare / t.parking_lane).floor().max(0.0) as usize;
        let first = if keep_right { 1 } else { 0 };
        for side in 0..2 {
            let pos = s.parking[side].position.as_str();
            let rank = if side == first { 1 } else { 2 };
            let default = pos.is_empty() && t.kerb_default_classes.contains(&s.class) && fit >= rank;
            if !(default || matches!(pos, "lane" | "street_side" | "on_kerb" | "half_on_kerb")) || s.line.len() < 2 {
                continue;
            }
            let sg = if side == 0 { 1.0 } else { -1.0 };
            let line: Vec<P> = offset(&s.line, sg * (s.half[side] - t.car[1] * 0.5)).iter().map(|q| p(*q)).collect();
            let len = gx::length(&line);
            let n = (len / t.kerb_stall).floor() as usize;
            for i in 0..n {
                let (q, dir) = gx::along(&line, (i as f64 + 0.5) * t.kerb_stall);
                let near = |pts: &[Pt], r: f64| pts.iter().any(|x| gx::dist(p(*x), q) < r);
                if near(junctions, np.junction) || near(&hydrants, np.hydrant) || crossings.iter().any(|l| l.len() > 1 && gx::line_dist(q, l) < np.crossing) {
                    continue;
                }
                let behind = gx::add(q, gx::mul(gx::perp(dir), sg * (t.car[1] + s.verge[side] + s.sidewalk[side])));
                if drives.iter().any(|m| geo::Contains::contains(m, &behind)) {
                    continue;
                }
                let heading = if !s.oneway && (side == 0) == keep_right { gx::mul(dir, -1.0) } else { dir };
                out.push(([q.x, q.y], [heading.x, heading.y]));
            }
        }
    }
    out
}

pub fn run(c: &mut Ctx) -> Result<()> {
    let t = td()?;
    let map = c.map;
    let mut rng = Rng::new(c.layer.seed, "traffic");
    let country = sources::countries::at(map.meta.lat, map.meta.lon)?.unwrap_or_default();
    let mut degree: BTreeMap<usize, usize> = BTreeMap::new();
    for e in &c.layer.roads.edges {
        *degree.entry(e.a).or_default() += 1;
        *degree.entry(e.b).or_default() += 1;
    }
    let junctions: Vec<Pt> = degree.iter().filter(|(_, d)| **d >= 3).map(|(n, _)| c.layer.roads.nodes[*n]).collect();
    let default_np = NoParking { junction: 5.0, crossing: 5.0, hydrant: 5.0 };
    let (np, np_note) = match t.no_parking.get(&country) {
        Some(np) => (np, format!("{} streets state kerb parking", map.streets.iter().filter(|s| s.parking.iter().any(|x| !x.position.is_empty())).count())),
        None => (&default_np, format!("neutral kerb parking clearance baseline used (country {country} has no specific override)")),
    };
    c.note("traffic", "kerb parking", format!("{np_note}; elsewhere a street of a kerb-parking class parks on as many sides as its carriageway holds parking lanes beside its travel lanes (defs/game/traffic.toml)"));
    let mut kerb = kerb_spaces(map, &t, np, &junctions, c.layer.roads.side == "right");
    c.grid()?;
    let g = c.grid.as_ref().expect("checked above");
    let drivable = |q: P| g.f.at([q.x, q.y]).is_some_and(|k| g.drive[k] || g.road[k]);
    kerb.retain(|(q, _)| drivable(p(*q)));
    let road_lines: Vec<Vec<P>> = c.layer.roads.edges.iter().filter(|e| !e.inferred && !e.blocked && e.line.len() >= 2).map(|e| e.line.iter().map(|q| p(*q)).collect()).collect();
    let nearest_road_dir = |q: P| -> Option<P> {
        road_lines
            .iter()
            .map(|l| gx::line_closest(q, l))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(rp, _, _)| gx::norm(gx::sub(rp, q)))
    };
    let mut bays: Vec<(Pt, Pt)> = vec![];
    for s in map.surfaces.iter().filter(|s| s.kind == "parking_bay" || s.kind == "parking") {
        for pg in gx::poly_of(&s.rings).0 {
            let mp = geo::MultiPolygon(vec![pg.clone()]);
            let Some((ctr, ax, hl, hs)) = gx::obb(&mp) else { continue };
            let to_road = nearest_road_dir(ctr).unwrap_or(ax);
            if (2.0 * hl <= 6.2 && 2.0 * hs <= 3.6) || (s.kind == "parking_bay" && 2.0 * hl <= 6.5) {
                if 2.0 * hl >= 3.6 && 2.0 * hs >= 1.8 && drivable(ctr) && crate::route::inside([ctr.x, ctr.y], &s.rings) {
                    let h = if gx::dot(ax, to_road) >= 0.0 { ax } else { gx::mul(ax, -1.0) };
                    bays.push(([ctr.x, ctr.y], [h.x, h.y]));
                }
                continue;
            }
            let perp = gx::perp(ax);
            if 2.0 * hs >= 3.8 {
                let row_step = t.car[0] + 3.2;
                let row_offsets: Vec<f64> = if 2.0 * hs <= 6.8 {
                    vec![0.0]
                } else {
                    let mut rs = vec![];
                    let mut y = -hs + t.car[0] * 0.5 + 0.35;
                    while y <= hs - t.car[0] * 0.5 - 0.35 {
                        rs.push(y);
                        y += row_step;
                    }
                    rs
                };
                let n = (2.0 * hl / t.bay_stall).floor().max(1.0) as usize;
                let start = -0.5 * (n as f64 - 1.0) * t.bay_stall;
                let h = if gx::dot(perp, to_road) >= 0.0 { perp } else { gx::mul(perp, -1.0) };
                for ry in row_offsets {
                    for i in 0..n {
                        let q = gx::add(gx::add(ctr, gx::mul(ax, start + i as f64 * t.bay_stall)), gx::mul(perp, ry));
                        if drivable(q) && geo::Contains::contains(&pg, &geo::Point::from(q)) {
                            bays.push(([q.x, q.y], [h.x, h.y]));
                        }
                    }
                }
            } else if 2.0 * hs >= 1.8 {
                let n = (2.0 * hl / t.kerb_stall).floor().max(1.0) as usize;
                let start = -0.5 * (n as f64 - 1.0) * t.kerb_stall;
                let h = if gx::dot(ax, to_road) >= 0.0 { ax } else { gx::mul(ax, -1.0) };
                for i in 0..n {
                    let q = gx::add(ctr, gx::mul(ax, start + i as f64 * t.kerb_stall));
                    if drivable(q) && geo::Contains::contains(&pg, &geo::Point::from(q)) {
                        bays.push(([q.x, q.y], [h.x, h.y]));
                    }
                }
            }
        }
    }
    let blds = car_bld_boxes(map);
    let trees = car_tree_circles(map);
    let mut cars = vec![];
    let observed: Vec<_> = map.props.iter().filter(|o| o.kind == t.observed_car).collect();
    let mut occupied: Vec<_> = observed.iter().map(|o| o.car_footprint()).collect();
    let mut reserve = |q: Pt, dir: Pt, outdoor: bool| {
        if gx::len(p(dir)) < 0.5 {
            return false;
        }
        let qp = gx::round_pt(p(q));
        if outdoor && !car_footprint_clear(qp, dir, t.car[0], t.car[1], g, &blds, &trees) {
            return false;
        }
        let proposed = gx::Footprint::new(qp, dir, t.car[0], t.car[1]);
        if occupied.iter().any(|f| f.overlaps(proposed, 0.15)) {
            return false;
        }
        occupied.push(proposed);
        true
    };
    let mut order: Vec<usize> = (0..c.layer.homes.len()).collect();
    rng.shuffle(&mut order);
    let (mut unplaced, mut placed_kerb) = (0, 0);
    for hi in order {
        let h = &c.layer.homes[hi];
        let mut left = h.cars as usize;
        let put = |q: Pt, dir: Pt, spot: &str, cars: &mut Vec<Car>| {
            cars.push(Car { home: Some(hi), p: gx::round_pt(p(q)), dir, spot: spot.into(), length: t.car[0], width: t.car[1], leave: vec![], out: vec![], out_speed: 0.0 });
        };
        if left > 0 {
            if let Some(garage) = h.garage {
                let dir = gx::norm(gx::sub(p(h.kerb), p(garage)));
                let on_site = g.f.at(garage).is_some_and(|k| g.bld[k] != 0 || g.drive[k] || g.road[k]);
                if on_site && reserve(garage, [dir.x, dir.y], false) {
                    put(garage, [dir.x, dir.y], "garage", &mut cars);
                    left -= 1;
                }
            }
        }
        for o in &observed {
            if left == 0 {
                break;
            }
            let [length, width] = o.car_size();
            let along = gx::norm(gx::sub(p(h.kerb), p(o.p)));
            let yaw = P { x: o.yaw.sin(), y: o.yaw.cos() };
            let dir = if gx::dot(yaw, along) >= 0.0 { yaw } else { gx::mul(yaw, -1.0) };
            if drivable(p(o.p)) && car_footprint_clear(o.p, [dir.x, dir.y], length, width, g, &blds, &trees) && !h.share.is_empty() && crate::route::inside(o.p, &h.share) && !cars.iter().any(|c: &Car| {
                c.spot == "seen" && gx::Footprint::new(c.p, c.dir, c.length, c.width).overlaps(o.car_footprint(), 0.0)
            }) {
                cars.push(Car { home: Some(hi), p: o.p, dir: [dir.x, dir.y], spot: "seen".into(), length, width, leave: vec![], out: vec![], out_speed: 0.0 });
                left -= 1;
            }
        }
        if let Some([street_end, house_end]) = h.drive {
            let ax = gx::norm(gx::sub(p(street_end), p(house_end)));
            let len = gx::dist(p(street_end), p(house_end));
            let mut along = t.car[0] * 0.5 + t.drive_gap;
            while left > 0 && along + t.car[0] * 0.5 <= len {
                let q = gx::add(p(house_end), gx::mul(ax, along));
                if drivable(q) && reserve([q.x, q.y], [ax.x, ax.y], true) {
                    put([q.x, q.y], [ax.x, ax.y], "drive", &mut cars);
                    left -= 1;
                }
                along += t.kerb_stall;
            }
        }
        for (pool, max, spot) in [(&mut kerb, t.kerb_max, "kerb"), (&mut bays, t.bay_max, "bay")] {
            while left > 0 {
                let best = pool.iter().enumerate().map(|(i, (q, _))| (gx::dist(p(*q), p(h.door)), i)).filter(|(d, _)| *d <= max).min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
                let Some((_, i)) = best else { break };
                let (q, dir) = pool.remove(i);
                if !reserve(q, dir, true) {
                    continue;
                }
                put(q, dir, spot, &mut cars);
                if spot == "kerb" {
                    placed_kerb += 1;
                }
                left -= 1;
            }
        }
        unplaced += left;
    }
    for (q, dir) in bays {
        if !rng.chance(0.55) {
            continue;
        }
        let qp = p(q);
        if !reserve(q, dir, true) {
            continue;
        }
        cars.push(Car { home: None, p: gx::round_pt(qp), dir, spot: "bay".into(), length: t.car[0], width: t.car[1], leave: vec![], out: vec![], out_speed: 0.0 });
    }
    let body = crate::body::Body::car(t.car[1], t.car_height, t.car_step, &t.car_crosses);
    let private = crate::access::private_lots(map)?;
    let w = crate::grid::pass::Walker::new(g, &body, map, &private);
    let pd = crate::path::pd()?;
    let mut stuck = 0;
    for car in cars.iter_mut().filter(|x| x.home.is_some() && x.spot != "kerb") {
        let cells = crate::path::nearest(&w, car.p, pd.snap).and_then(|k| crate::path::to_nearest(&w, &pd, k, |m| g.road[m] && g.drive[m]));
        car.out = cells.map(|cs| crate::path::pull(&w, &cs)).unwrap_or_default();
        stuck += usize::from(car.out.is_empty());
    }
    if stuck > 0 {
        c.ledger.param("game.traffic.cars_without_drive_out", serde_json::json!(stuck), true, stuck);
    }
    let mut off = crate::drivable::Measure::default();
    for car in cars.iter().filter(|x| !x.out.is_empty() && x.spot != "kerb") {
        let m = crate::drivable::measure(map, g, &t.measure, &car.out);
        off.lawn_m += m.lawn_m;
        off.building_m += m.building_m;
        off.fences += m.fences;
    }
    c.ledger.param("game.traffic.drive_out_off_drivable", serde_json::json!({"lawn_m": off.lawn_m, "building_m": off.building_m, "fence_crossings": off.fences}), false, off.fences);
    for car in cars.iter_mut().filter(|x| x.home.is_some()) {
        if car.spot != "kerb" {
            car.out_speed = t.drive_out_speed;
            continue;
        }
        let q = p(car.p);
        let lanes = c.layer.roads.edges.iter().filter(|e| !e.inferred && !e.blocked).flat_map(|e| e.lanes.iter());
        let best = lanes.map(|l| l.iter().map(|x| p(*x)).collect::<Vec<_>>()).filter(|l| l.len() >= 2).map(|l| (gx::line_dist(q, &l), l)).min_by(|a, b| a.0.total_cmp(&b.0));
        let Some((_, l)) = best else { continue };
        let (_, at, k) = gx::line_closest(q, &l);
        let ahead = if gx::dot(gx::sub(l[k + 1], l[k]), p(car.dir)) >= 0.0 { at + t.pull_out } else { at - t.pull_out };
        let to = gx::along(&l, ahead.clamp(0.0, gx::length(&l))).0;
        car.out = vec![car.p, gx::round_pt(to)];
        car.out_speed = t.pull_out_speed;
    }
    let exit_min = def::<crate::roads::RoadsDef>("roads")?.exit_min;
    let roads = &c.layer.roads;
    for car in cars.iter_mut().filter(|x| x.home.is_some()) {
        let near = roads.nodes.iter().enumerate().min_by(|a, b| gx::dist(p(*a.1), p(car.p)).total_cmp(&gx::dist(p(*b.1), p(car.p))).then(a.0.cmp(&b.0))).map(|x| x.0);
        car.leave = near.and_then(|n| crate::roads::to_exit(roads, n, exit_min)).unwrap_or_default();
    }
    c.ledger.param("game.traffic.kerb_cars", serde_json::json!(placed_kerb), false, placed_kerb);
    if unplaced > 0 {
        c.note("traffic", "household cars", format!("{unplaced} household cars found no garage, driveway, legal kerb space or bay near home: they are away"));
    }
    for s in map.props.iter().filter(|s| t.bike_stands.contains(&s.kind)) {
        if rng.chance(t.bike_share) {
            cars.push(Car { home: None, p: s.p, dir: [s.yaw.cos(), s.yaw.sin()], spot: "stand".into(), length: t.bicycle[0], width: t.bicycle[1], leave: vec![], out: vec![], out_speed: 0.0 });
        }
    }
    let mut flows = vec![];
    let (mut counted_flows, mut default_flows) = (0usize, 0usize);
    for e in c.layer.roads.edges.iter().filter(|e| !e.inferred && !e.blocked) {
        let own = e.street.and_then(|i| map.streets[i].attrs.get(AADT)).and_then(|v| v.parse::<f64>().ok()).filter(|v| *v > 0.0);
        let Some(aadt) = own.or_else(|| t.aadt.get(&e.class).copied()) else { continue };
        let from = if own.is_some() { format!("street aadt ({})", e.class) } else { format!("class default ({})", e.class) };
        let dirs = if e.lanes.len() > e.forward { 2.0 } else { 1.0 };
        let headway = (S_PER_DAY / (aadt / dirs)).clamp(t.headway[0], t.headway[1]);
        let mut lanes = vec![];
        if let Some(l) = e.lanes.first() {
            lanes.push(l.clone());
        }
        if e.lanes.len() > e.forward {
            lanes.push(e.lanes[e.forward].clone());
        }
        for l in lanes {
            if own.is_some() {
                counted_flows += 1;
            } else {
                default_flows += 1;
            }
            flows.push(Flow { kind: "car".into(), path: l, headway, active: t.active, length: t.car[0], width: t.car[1], from: from.clone() });
        }
    }
    for r in map.rails.iter().filter(|r| t.rail_kinds.contains(&r.kind)) {
        flows.push(Flow { kind: "tram".into(), path: r.line.clone(), headway: t.tram_headway, active: t.tram_active, length: t.tram[0], width: t.tram[1], from: "mode default".into() });
    }
    let food: Vec<String> = crate::things::td()?.store.into_iter().filter(|s| s.sells_food).map(|s| s.name).collect();
    let mut served: Vec<usize> = vec![];
    for s in c.layer.stores.iter().filter(|s| food.contains(&s.category)) {
        let best = c.layer.roads.edges.iter().enumerate().filter(|(_, e)| !e.inferred).map(|(i, e)| (gx::line_dist(p(s.door), &e.line.iter().map(|q| p(*q)).collect::<Vec<_>>()), i)).min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        if let Some((_, i)) = best {
            if !served.contains(&i) {
                served.push(i);
                let e = &c.layer.roads.edges[i];
                flows.push(Flow { kind: "van".into(), path: e.lanes.first().cloned().unwrap_or_else(|| e.line.clone()), headway: t.van_headway, active: t.van_active, length: t.van[0], width: t.van[1], from: "game rule".into() });
            }
        }
    }
    let mut bus: BTreeMap<(usize, u64, u64), f64> = BTreeMap::new();
    for st in map.transit.iter().filter(|s| t.bus_modes.contains(&s.mode)) {
        let q = p(st.p);
        let best = c.layer.roads.edges.iter().enumerate().filter(|(_, e)| !e.inferred && !e.blocked).map(|(i, e)| (gx::line_dist(q, &e.line.iter().map(|x| p(*x)).collect::<Vec<_>>()), i)).min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let Some((_, i)) = best else { continue };
        for [h0, h1, hw] in &st.headways {
            let e = bus.entry((i, h0.to_bits(), h1.to_bits())).or_insert(*hw);
            *e = e.min(*hw);
        }
    }
    if bus.is_empty() {
        c.note("traffic", "buses", "no timetable source states a bus stop here: no buses run");
    }
    for ((i, h0, h1), hw) in bus {
        let e = &c.layer.roads.edges[i];
        flows.push(Flow { kind: "bus".into(), path: e.lanes.first().cloned().unwrap_or_else(|| e.line.clone()), headway: hw, active: [f64::from_bits(h0), f64::from_bits(h1)], length: t.bus[0], width: t.bus[1], from: "timetable".into() });
    }
    if counted_flows == 0 {
        c.note("traffic", "traffic counts", "the map holds no traffic counts: every car flow's headway is its street class's default (defs/game/traffic.toml)");
    } else {
        c.note("traffic", "traffic counts", format!("{counted_flows} car flows use observed street AADT; {default_flows} use street class defaults (defs/game/traffic.toml)"));
    }
    c.layer.cars = cars;
    c.layer.flows = flows;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outdoor_car_footprints_reject_buildings_and_trees() {
        map::defs::init(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap());
        let mut map = Map::default();
        map.meta.half_size = 30.0;
        map.buildings.push(map::schema::Building {
            rings: vec![vec![[4.0, -3.0], [10.0, -3.0], [10.0, 3.0], [4.0, 3.0], [4.0, -3.0]]],
            ..Default::default()
        });
        map.trees.push(map::schema::Tree {
            p: [-5.0, 1.5],
            height: 10.0,
            crown: 4.0,
            crown_base: 2.5,
            leaf: "broadleaved".into(),
            species: String::new(),
            genus: String::new(),
            leaf_cycle: String::new(),
            trunk: 0.5,
            form: String::new(),
            form_from: String::new(),
            profile: vec![],
            source: "test".into(),
            inferred: false,
            filled_by: String::new(),
        });
        let g = crate::grid::Grid::build(&map).unwrap();
        let blds = car_bld_boxes(&map);
        let trees = car_tree_circles(&map);
        assert!(!car_footprint_clear([2.2, 0.0], [1.0, 0.0], 4.4, 1.8, &g, &blds, &trees));
        assert!(!car_footprint_clear([-5.0, 0.0], [1.0, 0.0], 4.4, 1.8, &g, &blds, &trees));
        assert!(car_footprint_clear([0.0, -10.0], [1.0, 0.0], 4.4, 1.8, &g, &blds, &trees));
    }

    #[test]
    fn kerb_spaces_follow_the_travel_direction_and_exclude_restricted_streets() {
        map::defs::init(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap());
        let mut map = Map::default();
        let mut street = map::schema::Street {
            line: vec![[0.0, 0.0], [30.0, 0.0]],
            half: [5.0, 5.0],
            lanes: 2,
            ..Default::default()
        };
        for side in &mut street.parking {
            side.position = "lane".into();
        }
        map.streets.push(street);
        let t = td().unwrap();
        let np = NoParking { junction: 5.0, crossing: 5.0, hydrant: 5.0 };
        let spaces = |m: &Map, right| kerb_spaces(m, &t, &np, &[], right);
        for right in [true, false] {
            let places = spaces(&map, right);
            assert!(!places.is_empty());
            assert!(places.iter().all(|(q, d)| (d[0] > 0.0) == ((q[1] < 0.0) == right)));
        }
        map.streets[0].oneway = true;
        assert!(spaces(&map, true).iter().all(|(_, d)| d[0] > 0.0));
        map.streets[0].parking_regime = Some("none".into());
        assert!(spaces(&map, true).is_empty());
    }
}
