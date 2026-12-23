use super::grid::{SIDEWALK, WALK, WATER};
use super::scene::{at, at_poly, pt, pts, Scene};
use super::{Check, Def};
use map::claims::matches;
use map::gx::{self, P};
use geo::{Area, BooleanOps, Contains, Distance, Euclidean};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ObjectsDef {
    pub props_on_carriageway: String,
    pub pits: String,
    pub yard_surfaces: String,
    pub inlet_props: String,
    pub drain_network: String,
    pub inlet_nodes: String,
    pub gutter: f64,
}

pub(crate) fn checks(s: &Scene, d: &Def) -> Vec<Check> {
    let mut out = standing(s, d);
    out.push(before_doors(s, d));
    out.push(tree_pits(s, d));
    out.push(parked_cars(s, d));
    out.push(yard_surfaces(s, d));
    out.extend(inlets(s, d));
    out
}

fn standing(s: &Scene, d: &Def) -> Vec<Check> {
    let (c, o) = (&d.common, &d.objects);
    let mut props = Check::new("props off carriageways and buildings", format!("hard: deeper than {} m inside a carriageway (but {}), or inside a building", c.stand_slack, o.props_on_carriageway));
    for p in &s.map.props {
        let q = geo::Point(pt(p.p));
        props.tested += 1;
        if (s.deep.contains(&q) && !matches(Some(&p.kind), &o.props_on_carriageway)) || s.blds.contains(&q) {
            props.failed.push(format!("{} ({}) at ({:.0}, {:.0})", p.kind, p.source, p.p[0], p.p[1]));
        }
    }
    let mut trees = Check::new("tree trunks off carriageways and buildings", format!("hard: deeper than {} m inside a carriageway, or inside a building", c.stand_slack));
    for t in &s.map.trees {
        let q = geo::Point(pt(t.p));
        trees.tested += 1;
        if s.deep.contains(&q) || s.blds.contains(&q) {
            trees.failed.push(format!("tree ({}) at ({:.0}, {:.0})", t.source, t.p[0], t.p[1]));
        }
    }
    let mut shrubs = Check::new("shrubs off carriageways and buildings", format!("hard: more than {} m² on a carriageway or a building", c.overlap_area));
    let solid = gx::union_all(&[s.carriage.clone(), s.blds.clone()]);
    for (i, sh) in s.map.shrubs.iter().enumerate() {
        let poly = gx::poly_of(&sh.rings);
        shrubs.tested += 1;
        let over = poly.intersection(&gx::parts_near(&solid, &poly)).unsigned_area();
        if over > c.overlap_area {
            shrubs.failed.push(format!("shrub {i} {:.1} m² on a carriageway or building", over));
        }
    }
    vec![props, trees, shrubs]
}

fn in_front(p: P, door: &map::schema::Door, depth: f64) -> bool {
    let (o, u) = (pt(door.p), gx::norm(pt(door.dir)));
    let v = gx::sub(p, o);
    let (out, side) = (gx::dot(v, u), gx::cross(u, v).abs());
    out > 0.0 && out <= depth && side <= door.width / 2.0
}

fn before_doors(s: &Scene, d: &Def) -> Check {
    let dd = &d.doors;
    let mut k = Check::new("nothing stands before a door", format!("hard (filled things) / soft (observed): a prop or trunk within the {} m in front of a door, across its width", dd.clearance));
    let things: Vec<(P, String, bool)> = s.map.props.iter().map(|p| (pt(p.p), p.kind.clone(), !p.filled_by.is_empty())).chain(s.map.trees.iter().map(|t| (pt(t.p), "tree".to_string(), !t.filled_by.is_empty()))).collect();
    for b in &s.map.buildings {
        for door in b.doors.iter().filter(|x| s.inside(pt(x.p))) {
            k.tested += 1;
            for (p, kind, filled) in things.iter().filter(|(p, _, _)| in_front(*p, door, dd.clearance)) {
                let txt = format!("{kind} at {} before the {} door of building {}", at(*p), door.kind, b.id);
                if *filled { k.failed.push(txt) } else { k.flagged.push(txt) }
            }
        }
    }
    k
}

fn poly_center(m: &geo::MultiPolygon) -> Option<P> {
    use geo::BoundingRect;
    let r = m.bounding_rect()?;
    let c = r.center();
    Some(P { x: c.x, y: c.y })
}

fn tree_pits(s: &Scene, d: &Def) -> Check {
    let (c, o) = (&d.common, &d.objects);
    let mut k = Check::new("filled trees on paving stand in a pit", format!("hard: a filled tree on a walking surface with no {} surface within {} m", o.pits, c.touch));
    let pits: Vec<(&map::schema::Surface, geo::MultiPolygon)> = s
        .map
        .surfaces
        .iter()
        .filter(|f| matches(Some(&f.kind), &o.pits))
        .map(|f| (f, gx::poly_of(&f.rings)))
        .collect();
    let collars: Vec<(&map::schema::Surface, geo::MultiPolygon)> = s
        .map
        .surfaces
        .iter()
        .filter(|f| f.area_use == "tree_pit_collar")
        .map(|f| (f, gx::poly_of(&f.rings)))
        .collect();
    let collar_owner: Vec<Option<usize>> = collars
        .iter()
        .map(|(_, cpoly)| {
            let cc = poly_center(cpoly);
            pits.iter()
                .enumerate()
                .filter_map(|(pi, (_, ppoly))| {
                    let dist = Euclidean.distance(ppoly, cpoly);
                    (dist <= 0.5).then(|| {
                        let cdist = cc.zip(poly_center(ppoly)).map_or(f64::INFINITY, |(a, b)| gx::dist(a, b));
                        (dist, cdist, pi)
                    })
                })
                .min_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)))
                .map(|(_, _, pi)| pi)
        })
        .collect();
    for t in s.map.trees.iter().filter(|t| !t.filled_by.is_empty()) {
        let p = pt(t.p);
        let Some(cell) = s.grid.at(p) else { continue };
        if !s.grid.has(cell, WALK) {
            continue;
        }
        k.tested += 1;
        let gp = geo::Point(p);
        let matched = pits.iter().enumerate().find(|(_, (_, poly))| poly.contains(&gp) || Euclidean.distance(&gp, poly) <= c.touch);
        match matched {
            None => k.failed.push(format!("tree ({}) at {} on paving with no {} surface", t.filled_by, at(p), o.pits)),
            Some((pi, (pit, _))) if pit.filled_by == "fill/complete" => {
                for (ci, (col, _)) in collars.iter().enumerate() {
                    if collar_owner[ci] == Some(pi) && (col.kind != "concrete" || col.material != "concrete" || col.lift < pit.lift + 0.04) {
                        k.failed.push(format!("tree_pit collar at {} violates concrete/lift contract (kind={}, material={}, lift={:.3})", at(p), col.kind, col.material, col.lift));
                    }
                }
            }
            _ => {}
        }
    }
    k
}

fn parked_cars(s: &Scene, d: &Def) -> Check {
    let mut k = Check::new(
        "parked cars clear crossings, hydrants, sidewalks and other cars",
        "hard: filled car props must have valid size, no footprint overlap, and respect kerbside clearances".into(),
    );
    let cars: Vec<(usize, &map::schema::Prop)> = s
        .map
        .props
        .iter()
        .enumerate()
        .filter(|(_, p)| p.kind == "car" && !p.filled_by.is_empty() && s.inside(pt(p.p)))
        .collect();
    if cars.is_empty() {
        return k;
    }
    let offstreet = gx::union_all(
        &s.map
            .surfaces
            .iter()
            .filter(|f| matches(Some(&f.kind), "driveway|parking_bay|parking_lane|apron"))
            .map(|f| gx::poly_of(&f.rings))
            .collect::<Vec<_>>(),
    );
    let crossings: Vec<Vec<P>> = s
        .map
        .markings
        .iter()
        .filter(|m| matches(Some(&m.kind), &d.streets.crossings) && m.line.len() >= 2)
        .map(|m| pts(&m.line))
        .collect();
    let hydrants: Vec<P> = s.map.props.iter().filter(|p| p.kind == "fire_hydrant").map(|p| pt(p.p)).collect();
    let bus_stops: Vec<P> = s.map.props.iter().filter(|p| p.kind == "bus_stop" || p.bus_shelter()).map(|p| pt(p.p)).collect();
    let street_lines: Vec<Vec<P>> = s.map.streets.iter().map(|st| pts(&st.line)).collect();

    for (idx, (_, car)) in cars.iter().enumerate() {
        k.tested += 1;
        let p = pt(car.p);
        let gp = geo::Point(p);
        let parse_attr = |key: &str| car.attrs.get(key).and_then(|v| v.parse::<f64>().ok()).filter(|v| v.is_finite());
        let len_ok = parse_attr("length").is_some_and(|v| (3.0..=7.0).contains(&v));
        let wid_ok = parse_attr("width").is_some_and(|v| (1.3..=2.8).contains(&v));
        if !len_ok || !wid_ok || !(1.0..=3.0).contains(&car.height) || !car.yaw.is_finite() {
            k.failed.push(format!("car at {} has invalid dims (attrs={:?}, h={:.2})", at(p), car.attrs, car.height));
            continue;
        }
        if s.blds.contains(&gp) {
            k.failed.push(format!("car at {} inside building", at(p)));
        }
        if s.grid.at(p).is_some_and(|cell| s.grid.has(cell, WATER)) {
            k.failed.push(format!("car at {} in water", at(p)));
        }
        let fp = car.car_footprint();
        if crossings.iter().any(|l| gx::line_dist(p, l) < 2.0) {
            k.failed.push(format!("car at {} overlaps crosswalk", at(p)));
        }
        if hydrants.iter().any(|&h| fp.overlaps(gx::Footprint::new([h.x, h.y], [1.0, 0.0], 0.3, 0.3), 0.5)) {
            k.failed.push(format!("car at {} blocks fire_hydrant", at(p)));
        }
        for (_, other) in &cars[idx + 1..] {
            if fp.overlaps(other.car_footprint(), 0.0) {
                k.failed.push(format!("car at {} overlaps car at {}", at(p), at(pt(other.p))));
                break;
            }
        }
        if !offstreet.contains(&gp) {
            if bus_stops.iter().any(|&bs| gx::dist(p, bs) < 3.5) {
                k.failed.push(format!("kerbside car at {} blocks bus stop/shelter", at(p)));
            }
            if s.grid.at(p).is_some_and(|cell| s.grid.has(cell, SIDEWALK)) {
                let near_st = s
                    .map
                    .streets
                    .iter()
                    .zip(&street_lines)
                    .filter(|(st, l)| !st.context && !st.bridge && l.len() >= 2)
                    .map(|(st, l)| {
                        let (q, _, seg) = gx::line_closest(p, l);
                        (gx::dist(p, q), st, l, q, seg)
                    })
                    .min_by(|a, b| a.0.total_cmp(&b.0));
                let kerb_ok = near_st.is_some_and(|(_, st, l, q, seg)| {
                    let dir = gx::sub(l[(seg + 1).min(l.len() - 1)], l[seg]);
                    let side = if gx::cross(dir, gx::sub(p, q)) > 0.0 { 0 } else { 1 };
                    matches!(st.parking[side].position.as_str(), "on_kerb" | "half_on_kerb")
                });
                if !kerb_ok {
                    k.failed.push(format!("kerbside car at {} parked on sidewalk without on_kerb permission", at(p)));
                }
            }
        }
    }
    k
}

fn yard_surfaces(s: &Scene, d: &Def) -> Check {
    let (c, o) = (&d.common, &d.objects);
    let mut k = Check::new("yard surfaces off streets", format!("hard (filled) / soft (observed): a {} surface with more than {} m² on a street's carriageway or sidewalk", o.yard_surfaces, c.overlap_area));
    let street = gx::union_all(&[s.street_ground.clone(), gx::union_all(&s.sidewalks.iter().map(|x| x.2.clone()).collect::<Vec<_>>())]);
    for (i, f) in s.map.surfaces.iter().enumerate().filter(|(_, f)| matches(Some(&f.kind), &o.yard_surfaces)) {
        let m = gx::poly_of(&f.rings);
        k.tested += 1;
        let a = m.intersection(&gx::parts_near(&street, &m)).unsigned_area();
        if a > c.overlap_area {
            let txt = format!("{} surface {i} at {} has {:.1} m² on the street", f.kind, at_poly(&m), a);
            if f.filled_by.is_empty() { k.flagged.push(txt) } else { k.failed.push(txt) }
        }
    }
    k
}

struct Inlet {
    p: P,
    filled: bool,
    what: String,
}

fn all_inlets(s: &Scene, o: &super::objects::ObjectsDef) -> Vec<Inlet> {
    let mut out: Vec<Inlet> = s.map.props.iter().filter(|p| matches(Some(&p.kind), &o.inlet_props)).map(|p| Inlet { p: pt(p.p), filled: !p.filled_by.is_empty(), what: format!("{} ({})", p.kind, p.source) }).collect();
    for (ni, n) in s.map.networks.iter().enumerate().filter(|n| matches(Some(&n.1.kind), &o.drain_network)) {
        for (i, node) in n.nodes.iter().enumerate().filter(|(_, x)| matches(Some(&x.kind), &o.inlet_nodes)) {
            out.push(Inlet { p: pt(node.p), filled: !n.filled_by.is_empty(), what: format!("{} node {i} of network {ni}", node.kind) });
        }
    }
    out
}

fn inlets(s: &Scene, d: &Def) -> Vec<Check> {
    let o = &d.objects;
    let mut gutter = Check::new("storm inlets in the gutter", format!("hard (filled) / soft (observed): more than {} m from a carriageway's edge", o.gutter));
    let inner = geo::Buffer::buffer(&s.carriage, -o.gutter);
    let all = all_inlets(s, o);
    for i in all.iter().filter(|i| s.inside(i.p)) {
        gutter.tested += 1;
        let q = geo::Point(i.p);
        if inner.contains(&q) || Euclidean.distance(&q, &s.carriage) > o.gutter {
            let txt = format!("{} at {} is out of the gutter", i.what, at(i.p));
            if i.filled { gutter.failed.push(txt) } else { gutter.flagged.push(txt) }
        }
    }
    let mut joined = Check::new("storm inlets join a drain", "hard (filled networks) / soft (observed): an inlet node no pipe joins".into());
    for (ni, n) in s.map.networks.iter().enumerate().filter(|(_, n)| matches(Some(&n.kind), &o.drain_network)) {
        for (i, node) in n.nodes.iter().enumerate().filter(|(_, x)| matches(Some(&x.kind), &o.inlet_nodes)) {
            joined.tested += 1;
            if !n.links.iter().any(|l| l.a == i || l.b == i) {
                let txt = format!("{} node {i} of network {ni} at {} joins no pipe", node.kind, at(pt(node.p)));
                if n.filled_by.is_empty() { joined.flagged.push(txt) } else { joined.failed.push(txt) }
            }
        }
    }
    vec![gutter, joined, spacing(s, d, &all)]
}

fn by_side(s: &Scene, all: &[Inlet]) -> BTreeMap<(usize, usize), Vec<(f64, bool)>> {
    let mut out: BTreeMap<(usize, usize), Vec<(f64, bool)>> = BTreeMap::new();
    for i in all {
        let near = s.map.streets.iter().enumerate().filter(|(_, t)| !t.bridge && t.lanes > 0).map(|(j, t)| (Euclidean.distance(&geo::Point(i.p), &s.strips[j]), j, t)).min_by(|a, b| a.0.total_cmp(&b.0));
        let Some((_, j, t)) = near else { continue };
        let l = pts(&t.line);
        let (q, along, seg) = gx::line_closest(i.p, &l);
        let dir = gx::sub(l[(seg + 1).min(l.len() - 1)], l[seg]);
        let side = if gx::cross(dir, gx::sub(i.p, q)) > 0.0 { 0 } else { 1 };
        out.entry((j, side)).or_default().push((along, i.filled));
    }
    for v in out.values_mut() {
        v.sort_by(|a, b| a.0.total_cmp(&b.0));
    }
    out
}

fn spacing(s: &Scene, d: &Def, all: &[Inlet]) -> Check {
    let c = &d.common;
    let mut k = Check::new("storm inlets spaced as the place's observed ones", "hard: two inlets (one filled) further apart along a street side than the widest gap between observed inlets; soft: a kerbed street side longer than that gap with no inlet".into());
    let sides = by_side(s, all);
    let widest = sides.values().flat_map(|v| {
        let obs: Vec<f64> = v.iter().filter(|x| !x.1).map(|x| x.0).collect();
        obs.windows(2).map(|w| w[1] - w[0]).collect::<Vec<_>>()
    }).fold(None, |m: Option<f64>, g| Some(m.map_or(g, |m| m.max(g))));
    let Some(widest) = widest else {
        k.info.push("no two observed inlets on one street side: no spacing measured".into());
        return k;
    };
    k.info.push(format!("widest gap between observed inlets: {widest:.0} m"));
    for (j, t) in s.map.streets.iter().enumerate().filter(|(_, t)| !t.bridge && t.lanes > 0 && !matches(Some(&t.class), &c.walk_classes)) {
        let len = gx::length(&pts(&t.line));
        for side in 0..2 {
            k.tested += 1;
            match sides.get(&(j, side)) {
                None if len > widest => k.flagged.push(format!("street {} {} {} side, {:.0} m, has no inlet", t.id, t.name, ["left", "right"][side], len)),
                None => {}
                Some(v) => {
                    for w in v.windows(2).filter(|w| w[1].0 - w[0].0 > widest && (w[0].1 || w[1].1)) {
                        k.failed.push(format!("street {} {} {} side: inlets {:.0} m apart at {:.0} m along", t.id, t.name, ["left", "right"][side], w[1].0 - w[0].0, w[0].0));
                    }
                }
            }
        }
    }
    k
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::schema::{Map, Marking, Prop, SideParking, Street, Surface, Tree};

    fn load_def() -> Def {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        map::defs::load("coherence").unwrap()
    }

    fn car_prop(x: f64, y: f64, yaw: f64) -> Prop {
        let mut attrs = BTreeMap::new();
        attrs.insert("length".into(), "4.50".into());
        attrs.insert("width".into(), "1.85".into());
        Prop {
            kind: "car".into(),
            p: [x, y],
            yaw,
            height: 1.5,
            text: String::new(),
            source: "fill".into(),
            inferred: false,
            attrs,
            filled_by: "place".into(),
        }
    }

    #[test]
    fn tree_pits_asserts_surface_and_collar_contract() {
        let d = load_def();
        let mut map = Map::default();
        map.meta.half_size = 30.0;
        map.surfaces.push(Surface {
            kind: "paving".into(),
            rings: vec![vec![[-10.0, -10.0], [10.0, -10.0], [10.0, 10.0], [-10.0, 10.0], [-10.0, -10.0]]],
            lift: 0.15,
            ..Default::default()
        });
        map.trees.push(Tree {
            p: [0.0, 0.0],
            height: 6.0,
            crown: 3.0,
            crown_base: 2.0,
            leaf: "broadleaf".into(),
            species: String::new(),
            genus: String::new(),
            leaf_cycle: String::new(),
            trunk: 0.25,
            form: String::new(),
            form_from: String::new(),
            profile: vec![],
            source: "fill".into(),
            inferred: true,
            filled_by: "fill/complete".into(),
        });

        let s_missing = Scene::new(&map, None, &d);
        assert_eq!(tree_pits(&s_missing, &d).failed.len(), 1);

        map.surfaces.push(Surface {
            kind: "tree_pit".into(),
            rings: vec![vec![[-0.8, -1.5], [0.8, -1.5], [0.8, 1.5], [-0.8, 1.5], [-0.8, -1.5]]],
            lift: 0.15,
            source: "tree".into(),
            inferred: true,
            filled_by: "fill/complete".into(),
            ..Default::default()
        });
        map.surfaces.push(Surface {
            kind: "concrete".into(),
            rings: vec![vec![[-0.94, -1.64], [0.94, -1.64], [0.94, 1.64], [-0.94, 1.64], [-0.94, -1.64]]],
            lift: 0.22,
            area_use: "tree_pit_collar".into(),
            material: "concrete".into(),
            source: "tree".into(),
            inferred: true,
            filled_by: "fill/complete".into(),
            ..Default::default()
        });
        let s_ok = Scene::new(&map, None, &d);
        let res = tree_pits(&s_ok, &d);
        assert!(res.failed.is_empty(), "expected tree_pit surface+collar to pass: {:?}", res.failed);

        map.surfaces.last_mut().unwrap().lift = 0.15;
        let s_bad_collar = Scene::new(&map, None, &d);
        assert_eq!(tree_pits(&s_bad_collar, &d).failed.len(), 1);

        map.surfaces.last_mut().unwrap().lift = 0.22;
        map.trees.push(Tree {
            p: [2.0, 0.0],
            height: 6.0,
            crown: 3.0,
            crown_base: 2.0,
            leaf: "broadleaf".into(),
            species: String::new(),
            genus: String::new(),
            leaf_cycle: String::new(),
            trunk: 0.25,
            form: String::new(),
            form_from: String::new(),
            profile: vec![],
            source: "fill".into(),
            inferred: true,
            filled_by: "fill/complete".into(),
        });
        map.surfaces.push(Surface {
            kind: "tree_pit".into(),
            rings: vec![vec![[1.2, -1.5], [2.8, -1.5], [2.8, 1.5], [1.2, 1.5], [1.2, -1.5]]],
            lift: 0.0,
            source: "tree".into(),
            inferred: true,
            filled_by: "fill/complete".into(),
            ..Default::default()
        });
        map.surfaces.push(Surface {
            kind: "concrete".into(),
            rings: vec![vec![[1.06, -1.64], [2.94, -1.64], [2.94, 1.64], [1.06, 1.64], [1.06, -1.64]]],
            lift: 0.07,
            area_use: "tree_pit_collar".into(),
            material: "concrete".into(),
            source: "tree".into(),
            inferred: true,
            filled_by: "fill/complete".into(),
            ..Default::default()
        });
        let s_neighbor = Scene::new(&map, None, &d);
        let res_neighbor = tree_pits(&s_neighbor, &d);
        assert!(res_neighbor.failed.is_empty(), "neighbor collar with lift=0.07 must not fail adjacent raised pit: {:?}", res_neighbor.failed);
    }

    #[test]
    fn parked_cars_validates_clearances_and_on_kerb_sidewalks() {
        let d = load_def();
        let mut map = Map::default();
        map.meta.half_size = 40.0;
        map.streets.push(Street {
            id: 1,
            name: "Oak".into(),
            class: "residential".into(),
            line: vec![[0.0, -30.0], [0.0, 30.0]],
            half: [3.5, 3.5],
            lanes: 2,
            sidewalk: [2.0, 2.0],
            parking: [
                SideParking { position: "on_kerb".into(), orientation: "parallel".into(), depth: 2.0 },
                SideParking::default(),
            ],
            ..Default::default()
        });
        map.markings.push(Marking {
            kind: "crosswalk".into(),
            line: vec![[-3.5, 0.0], [3.5, 0.0]],
            width: 3.0,
            ..Default::default()
        });
        map.props.push(Prop {
            kind: "fire_hydrant".into(),
            p: [3.6, -15.0],
            yaw: 0.0,
            height: 0.8,
            text: String::new(),
            source: "obs".into(),
            inferred: false,
            attrs: BTreeMap::new(),
            filled_by: String::new(),
        });

        map.props.push(car_prop(-4.4, 15.0, 0.0));
        map.props.push(car_prop(2.4, 15.0, 0.0));
        let s_ok = Scene::new(&map, None, &d);
        let res_ok = parked_cars(&s_ok, &d);
        assert!(res_ok.failed.is_empty(), "valid on_kerb and carriageway cars should pass: {:?}", res_ok.failed);

        map.props.push(car_prop(4.4, 15.0, 0.0));
        map.props.push(car_prop(2.4, 0.5, 0.0));
        map.props.push(car_prop(2.4, -15.0, 0.0));
        map.props.push(car_prop(2.4, 15.5, 0.0));
        let s_bad = Scene::new(&map, None, &d);
        let res_bad = parked_cars(&s_bad, &d);
        assert_eq!(res_bad.failed.len(), 4, "expected 4 clearance failures, got: {:?}", res_bad.failed);
    }
}
