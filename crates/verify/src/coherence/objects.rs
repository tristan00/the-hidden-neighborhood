//! Objects: props, trunks and shrubs off carriageways and out of buildings; nothing standing in
//! front of a door; filled trees on paving in a pit; yard surfaces off the street; storm inlets in
//! the gutter, joined to a drain, and spaced as the place's observed inlets are.

use super::grid::WALK;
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
    /// prop kinds that may stand on a carriageway
    pub props_on_carriageway: String,
    /// prop kinds that are tree pits (grates, wells)
    pub pits: String,
    /// surface kinds of yards (beds, patios)
    pub yard_surfaces: String,
    /// prop kinds that are storm inlets, and the network and node kinds of the storm drains
    pub inlet_props: String,
    pub drain_network: String,
    pub inlet_nodes: String,
    /// an inlet lies within this (m) of a carriageway's edge: the gutter
    pub gutter: f64,
}

pub(crate) fn checks(s: &Scene, d: &Def) -> Vec<Check> {
    let mut out = standing(s, d);
    out.push(before_doors(s, d));
    out.push(tree_pits(s, d));
    out.push(yard_surfaces(s, d));
    out.extend(inlets(s, d));
    out
}

/// props, tree trunks and shrubs off carriageways and out of buildings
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

/// whether a point stands in the clearance in front of a door: across its width, out to `depth`
fn in_front(p: P, door: &map::schema::Door, depth: f64) -> bool {
    let (o, u) = (pt(door.p), gx::norm(pt(door.dir)));
    let v = gx::sub(p, o);
    let (out, side) = (gx::dot(v, u), gx::cross(u, v).abs());
    out > 0.0 && out <= depth && side <= door.width / 2.0
}

/// nothing stands in a door's manoeuvring clearance (a filled thing there fails; an observed one is
/// flagged: it points at the door's position)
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

/// a filled tree standing in paving has a pit (an observed tree on paving is an observation)
fn tree_pits(s: &Scene, d: &Def) -> Check {
    let (c, o) = (&d.common, &d.objects);
    let mut k = Check::new("filled trees on paving stand in a pit", format!("hard: a filled tree on a walking surface with no {} within {} m", o.pits, c.touch));
    for t in s.map.trees.iter().filter(|t| !t.filled_by.is_empty()) {
        let p = pt(t.p);
        let Some(cell) = s.grid.at(p) else { continue };
        if !s.grid.has(cell, WALK) {
            continue;
        }
        k.tested += 1;
        if !s.map.props.iter().any(|q| matches(Some(&q.kind), &o.pits) && gx::dist(pt(q.p), p) <= c.touch) {
            k.failed.push(format!("tree ({}) at {} on paving with no pit", t.filled_by, at(p)));
        }
    }
    k
}

/// beds and patios stay off the street and its sidewalks (a filled one there fails; an observed one
/// is flagged: it points at the street's width)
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

/// an inlet: where it is and whether it is filled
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

/// storm inlets: in the gutter, joined to a drain, and no wider apart along a kerbed street side
/// than the widest spacing between the place's observed inlets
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

/// inlets by street side: (street, side) -> distances along the street, each with whether filled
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
