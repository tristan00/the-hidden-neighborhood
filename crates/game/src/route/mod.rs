//! The route graph: one graph of every way the walk grid does not hold. Doors join the ground to a
//! building's inside, inner doors and stairs join its rooms, walls, downpipes and branches lead to
//! roofs, roofs close enough are jumped between, trunks lead into crowns and crowns touch, fence
//! tops are walked, drains run under the street and bridge decks cross over what runs below.
//! Every node on the ground stands on a grid cell; `reach` joins grid parts through the links a
//! body can use. Values: `defs/game/route.toml`.

pub mod reach;

use crate::{def, Ctx};
use anyhow::Result;
use geo::Centroid;
use map::game::{Link, Node, Route};
use map::gx::{self, P};
use map::schema::{Building, Map, Pt};
use serde::Deserialize;

#[derive(Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct RouteDef {
    /// how far (m) outside a door a walker stands to go in
    pub entry_reach: f64,
    /// how far (m) a branch reaches from the crown's edge onto a roof
    pub branch_reach: f64,
    /// the widest gap (m) between two roofs or two crowns worth a link (wider is no jump any body
    /// makes), and the largest height difference (m) across it
    pub jump_gap: f64,
    pub jump_drop: f64,
    /// facade elements climbed like a pipe
    pub pipe_elements: Vec<String>,
    /// network kinds that are drains a body may walk, and the node kinds that open to the street
    pub drain_networks: Vec<String>,
    pub portals: Vec<String>,
    /// barrier forms whose top a climber walks along
    pub top_forms: Vec<String>,
    /// how far (m) out from a wall or trunk a ground node stands
    pub foot: f64,
    /// props climbed to their top like a pole (utility poles, lamps, flagpoles, masts)
    pub pole_props: Vec<String>,
}

pub fn rd() -> Result<RouteDef> {
    def("route")
}

fn pt(p: P) -> Pt {
    [p.x, p.y]
}
fn p(q: Pt) -> P {
    P { x: q[0], y: q[1] }
}

/// a point inside rings, by the even-odd rule
pub fn inside(q: Pt, rings: &[Vec<Pt>]) -> bool {
    let mut c = false;
    for r in rings {
        for w in r.windows(2) {
            if (w[0][1] > q[1]) != (w[1][1] > q[1]) && q[0] < w[0][0] + (q[1] - w[0][1]) / (w[1][1] - w[0][1]) * (w[1][0] - w[0][0]) {
                c = !c;
            }
        }
    }
    c
}

pub fn centroid(rings: &[Vec<Pt>]) -> Pt {
    gx::poly_of(&rings.to_vec()).centroid().map(|c| [c.x(), c.y()]).unwrap_or_else(|| rings.first().and_then(|r| r.first()).copied().unwrap_or([0.0, 0.0]))
}

/// a roof's pitch (degrees): the rise from eave to ridge over the half width of its footprint
pub fn pitch(b: &Building) -> f64 {
    let rise = (b.ridge - b.eave).max(0.0);
    if rise <= 0.0 {
        return 0.0;
    }
    match gx::obb(&gx::poly_of(&b.rings)) {
        Some((_, _, _, hw)) if hw > 0.0 => (rise / hw).atan().to_degrees(),
        _ => 0.0,
    }
}

/// the height (m over the datum) of a building's roof at a point of its footprint: level at the
/// eave for a flat roof, else rising from the eave at the long sides to the ridge on the long axis
pub fn roof_height(map: &Map, b: &Building, q: Pt) -> f64 {
    let ground = map.terrain.as_ref().map(|t| t.at(q)).unwrap_or(0.0);
    let rise = (b.ridge - b.eave).max(0.0);
    let Some((c, axis, _, hw)) = gx::obb(&gx::poly_of(&b.rings)) else { return ground + b.eave };
    if rise <= 0.0 || hw <= 0.0 {
        return ground + b.eave;
    }
    let off = gx::dot(gx::sub(p(q), c), gx::perp(axis)).abs();
    ground + b.ridge - rise * (off / hw).min(1.0)
}

struct G<'a> {
    map: &'a Map,
    r: Route,
}

impl G<'_> {
    fn ground(&self, q: Pt) -> f64 {
        self.map.terrain.as_ref().map(|t| t.at(q)).unwrap_or(0.0)
    }
    fn node(&mut self, kind: &str, q: Pt, z: f64, from: String) -> usize {
        self.r.nodes.push(Node { kind: kind.into(), p: gx::round_pt(p(q)), z, slope: 0.0, from });
        self.r.nodes.len() - 1
    }
    fn link(&mut self, a: usize, b: usize, kind: &str, width: f64, both: bool) {
        let (na, nb) = (&self.r.nodes[a], &self.r.nodes[b]);
        let length = ((na.p[0] - nb.p[0]).powi(2) + (na.p[1] - nb.p[1]).powi(2)).sqrt();
        let rise = nb.z - na.z;
        self.r.links.push(Link { a, b, kind: kind.into(), length, rise, width, both });
    }
}

/// the graph for a map (the grid is not needed: ground nodes are points, resolved to cells per body)
pub fn build(map: &Map, d: &RouteDef) -> Route {
    let mut g = G { map, r: Route::default() };
    let mut roof_of: Vec<Option<usize>> = vec![None; map.buildings.len()];
    let open = crate::grid::gd().map(|x| x.open_buildings).unwrap_or_default();
    for (bi, b) in map.buildings.iter().enumerate() {
        if b.rings.is_empty() || open.contains(&b.kind) {
            continue;
        }
        let c = centroid(&b.rings);
        let indoor = g.node("indoor", c, g.ground(c) + b.floor.unwrap_or(0.0), format!("building:{bi}"));
        for (di, dr) in b.doors.iter().enumerate() {
            let out = [dr.p[0] + dr.dir[0] * d.entry_reach, dr.p[1] + dr.dir[1] * d.entry_reach];
            let n = g.node("door", out, g.ground(out), format!("building:{bi}/door:{di}"));
            g.link(n, indoor, "enter", dr.width, true);
        }
        let rh = roof_height(map, b, c);
        let roof = g.node("roof", c, rh, format!("building:{bi}"));
        g.r.nodes[roof].slope = pitch(b);
        roof_of[bi] = Some(roof);
        // a wall climbed from the ground beside its longest side
        if let Some((q, out)) = longest_wall(b) {
            let foot = [q[0] + out[0] * d.foot, q[1] + out[1] * d.foot];
            let n = g.node("ground", foot, g.ground(foot), format!("building:{bi}"));
            g.link(n, roof, "climb_wall", 0.0, true);
        }
        for (ei, e) in b.elements.iter().enumerate() {
            if !d.pipe_elements.contains(&e.kind) {
                continue;
            }
            let foot = [e.p[0] + e.dir[0] * d.foot, e.p[1] + e.dir[1] * d.foot];
            let n = g.node("ground", foot, g.ground(foot), format!("building:{bi}/element:{ei}"));
            g.link(n, roof, "climb_pipe", 0.0, true);
        }
    }
    interiors(&mut g, d);
    poles(&mut g, d);
    let trees = trees(&mut g, d);
    // roofs to roofs, and crowns to roofs
    let polys: Vec<_> = map.buildings.iter().map(|b| gx::poly_of(&b.rings)).collect();
    let mut idx = gx::SegIndex::new();
    for (bi, pl) in polys.iter().enumerate() {
        if roof_of[bi].is_some() {
            idx.add_mp(pl, bi);
        }
    }
    for (bi, b) in map.buildings.iter().enumerate() {
        let Some(ra) = roof_of[bi] else { continue };
        let mut near: Vec<usize> = vec![];
        for r in &b.rings {
            for q in r {
                near.extend(idx.tags_near(p(*q), d.jump_gap));
            }
        }
        near.sort();
        near.dedup();
        for bj in near.into_iter().filter(|bj| *bj > bi) {
            let Some(rb) = roof_of[bj] else { continue };
            let gap = ring_gap(&b.rings, &map.buildings[bj].rings);
            let dz = (g.r.nodes[ra].z - g.r.nodes[rb].z).abs();
            if dz <= d.jump_drop {
                let len = gap.max(0.0);
                g.link(ra, rb, "jump", 0.0, true);
                let l = g.r.links.len() - 1;
                g.r.links[l].length = len;
            }
        }
    }
    for (ti, tn) in trees {
        let t = &map.trees[ti];
        for bi in idx.tags_near(p(t.p), t.crown * 0.5 + d.branch_reach) {
            let Some(rb) = roof_of[bi] else { continue };
            let b = &map.buildings[bi];
            if t.height >= b.eave {
                g.link(tn, rb, "branch", 0.0, true);
                let l = g.r.links.len() - 1;
                g.r.links[l].length = (gx::line_dist(p(t.p), &b.rings[0].iter().map(|q| p(*q)).collect::<Vec<_>>()) - t.crown * 0.5).max(0.0);
            }
        }
    }
    fence_tops(&mut g, d);
    drains(&mut g, d);
    decks(&mut g);
    g.r
}

/// the midpoint of a building's longest outer wall and the wall's outward normal
fn longest_wall(b: &Building) -> Option<(Pt, Pt)> {
    let r = b.rings.first()?;
    let area: f64 = r.windows(2).map(|w| w[0][0] * w[1][1] - w[1][0] * w[0][1]).sum();
    let w = r.windows(2).max_by(|a, c| gx::dist(p(a[0]), p(a[1])).total_cmp(&gx::dist(p(c[0]), p(c[1]))))?;
    let dir = gx::norm(gx::sub(p(w[1]), p(w[0])));
    // counter-clockwise rings have the outside on the right of each edge
    let out = if area > 0.0 { gx::mul(gx::perp(dir), -1.0) } else { gx::perp(dir) };
    Some((pt(gx::lerp(p(w[0]), p(w[1]), 0.5)), pt(out)))
}

/// the least distance between two ring lists' vertices and edges
fn ring_gap(a: &[Vec<Pt>], b: &[Vec<Pt>]) -> f64 {
    let mut best = f64::INFINITY;
    for (x, y) in [(a, b), (b, a)] {
        for r in x {
            for q in r {
                for s in y {
                    let l: Vec<P> = s.iter().map(|v| p(*v)).collect();
                    best = best.min(gx::line_dist(p(*q), &l));
                }
            }
        }
    }
    best
}

fn trees(g: &mut G, d: &RouteDef) -> Vec<(usize, usize)> {
    let canopy = crate::grid::gd().map(|x| x.canopy).unwrap_or(0.0);
    let mut out = vec![];
    for (ti, t) in g.map.trees.iter().enumerate() {
        let z0 = g.ground(t.p);
        let crown = g.node("tree", t.p, z0 + canopy * t.height, format!("tree:{ti}"));
        let r = t.trunk * 0.5 + d.foot;
        let foot = [t.p[0] + r, t.p[1]];
        let n = g.node("ground", foot, g.ground(foot), format!("tree:{ti}"));
        g.link(n, crown, "climb_tree", 0.0, true);
        out.push((ti, crown));
    }
    // crowns that touch or nearly touch
    let mut cells: std::collections::BTreeMap<(i64, i64), Vec<usize>> = Default::default();
    // a bucket as wide as the farthest two crowns may stand apart and still be linked
    let widest = out.iter().map(|(ti, _)| g.map.trees[*ti].crown).fold(0.0, f64::max);
    let size = (widest + d.jump_gap).max(f64::MIN_POSITIVE);
    for (i, (ti, _)) in out.iter().enumerate() {
        let t = &g.map.trees[*ti];
        cells.entry(((t.p[0] / size).floor() as i64, (t.p[1] / size).floor() as i64)).or_default().push(i);
    }
    let mut links = vec![];
    for (i, (ti, a)) in out.iter().enumerate() {
        let t = &g.map.trees[*ti];
        let (ci, cj) = ((t.p[0] / size).floor() as i64, (t.p[1] / size).floor() as i64);
        for di in -1..=1 {
            for dj in -1..=1 {
                for &j in cells.get(&(ci + di, cj + dj)).map(|v| v.as_slice()).unwrap_or(&[]) {
                    if j <= i {
                        continue;
                    }
                    let (tj, b) = out[j];
                    let u = &g.map.trees[tj];
                    let gap = gx::dist(p(t.p), p(u.p)) - (t.crown + u.crown) * 0.5;
                    if gap <= d.jump_gap {
                        links.push((*a, b, gap.max(0.0)));
                    }
                }
            }
        }
    }
    for (a, b, gap) in links {
        g.link(a, b, "branch", 0.0, true);
        let l = g.r.links.len() - 1;
        g.r.links[l].length = gap;
    }
    out
}

fn interiors(g: &mut G, d: &RouteDef) {
    for (ii, int) in g.map.interiors.iter().enumerate() {
        let Some(b) = g.map.buildings.get(int.building) else { continue };
        let base = g.ground(centroid(&b.rings));
        let indoor = g.r.nodes.iter().position(|n| n.kind == "indoor" && n.from == format!("building:{}", int.building));
        let mut rooms: Vec<Vec<(usize, Vec<Vec<Pt>>)>> = vec![];
        for (li, lv) in int.levels.iter().enumerate() {
            let mut v = vec![];
            for (ri, rm) in lv.rooms.iter().enumerate() {
                let n = g.node("room", centroid(&rm.rings), base + lv.z, format!("interior:{ii}/{li}/room:{ri}"));
                v.push((n, rm.rings.clone()));
            }
            rooms.push(v);
        }
        let room_at = |li: usize, q: Pt| rooms.get(li).and_then(|v| v.iter().find(|(_, r)| inside(q, r)).map(|x| x.0));
        let mut links = vec![];
        for (li, lv) in int.levels.iter().enumerate() {
            for dr in &lv.doors {
                let a = [dr.p[0] + dr.dir[0] * d.foot, dr.p[1] + dr.dir[1] * d.foot];
                let b2 = [dr.p[0] - dr.dir[0] * d.foot, dr.p[1] - dr.dir[1] * d.foot];
                if let (Some(x), Some(y)) = (room_at(li, a), room_at(li, b2)) {
                    if x != y {
                        links.push((x, y, "door", dr.width));
                    }
                }
            }
            for st in &lv.stairs {
                if let (Some(x), Some(y)) = (room_at(li, st.from), room_at(st.to_level, st.to)) {
                    links.push((x, y, "stairs", st.width));
                }
            }
        }
        // the building's way in reaches the ground-level room under each outer door
        if let Some(ind) = indoor {
            let ground_level = int.levels.iter().position(|l| l.z >= 0.0).unwrap_or(0);
            for dr in &b.doors {
                let q = [dr.p[0] - dr.dir[0] * d.foot, dr.p[1] - dr.dir[1] * d.foot];
                if let Some(rm) = room_at(ground_level, q) {
                    links.push((ind, rm, "door", dr.width));
                }
            }
        }
        for (a, b2, k, w) in links {
            g.link(a, b2, k, w, true);
        }
    }
}

/// poles climbed from the ground to their top, and the overhead wires that run between pole tops:
/// a wire end within a jump of a pole's top is strung from it
fn poles(g: &mut G, d: &RouteDef) {
    let mut tops: Vec<(Pt, f64, usize)> = vec![];
    for (pi, q) in g.map.props.iter().enumerate().filter(|(_, q)| d.pole_props.contains(&q.kind) && q.height > 0.0) {
        let z0 = g.ground(q.p);
        let top = g.node("pole", q.p, z0 + q.height, format!("prop:{pi}"));
        let n = g.node("ground", q.p, z0, format!("prop:{pi}"));
        g.link(n, top, "climb_pole", 0.0, true);
        tops.push((q.p, z0 + q.height, top));
    }
    for w in &g.map.wires {
        let (Some(a), Some(b)) = (w.line.first(), w.line.last()) else { continue };
        let near = |e: &Pt| {
            tops.iter()
                .map(|(q, z, n)| ((q[0] - e[0]).hypot(q[1] - e[1]).hypot(z - w.height), *n))
                .filter(|x| x.0 <= d.jump_gap)
                .min_by(|x, y| x.0.total_cmp(&y.0))
                .map(|x| x.1)
        };
        if let (Some(na), Some(nb)) = (near(a), near(b)) {
            if na != nb {
                g.link(na, nb, "wire", 0.0, true);
            }
        }
    }
}

fn fence_tops(g: &mut G, d: &RouteDef) {
    for (bi, b) in g.map.barriers.iter().enumerate() {
        if !d.top_forms.contains(&b.form) || b.line.len() < 2 {
            continue;
        }
        let (a, z) = (b.line[0], b.line[b.line.len() - 1]);
        let na = g.node("fence_top", a, g.ground(a) + b.height, format!("barrier:{bi}"));
        let nz = g.node("fence_top", z, g.ground(z) + b.height, format!("barrier:{bi}"));
        g.link(na, nz, "along_top", b.thickness.unwrap_or(0.0), true);
        let l = g.r.links.len() - 1;
        g.r.links[l].length = gx::length(&b.line.iter().map(|q| p(*q)).collect::<Vec<_>>());
        for (end, top) in [(a, na), (z, nz)] {
            let n = g.node("ground", end, g.ground(end), format!("barrier:{bi}"));
            g.link(n, top, "climb_fence", 0.0, true);
        }
    }
}

fn drains(g: &mut G, d: &RouteDef) {
    for (ni, net) in g.map.networks.iter().enumerate() {
        if !d.drain_networks.contains(&net.kind) {
            continue;
        }
        let ids: Vec<usize> = net.nodes.iter().enumerate().map(|(k, n)| g.node("drain", n.p, g.ground(n.p) + n.z, format!("network:{ni}/node:{k}"))).collect();
        for l in &net.links {
            if let (Some(a), Some(b)) = (ids.get(l.a), ids.get(l.b)) {
                g.link(*a, *b, "pipe", l.size, true);
            }
        }
        for (k, n) in net.nodes.iter().enumerate() {
            if d.portals.contains(&n.kind) {
                let s = g.node("ground", n.p, g.ground(n.p), format!("network:{ni}/node:{k}"));
                g.link(s, ids[k], "portal", 0.0, true);
            }
        }
    }
}

/// a street on a bridge crosses over what runs below: its deck joins the ground at the bridge's
/// ends, at the ground's height there
fn decks(g: &mut G) {
    for (si, s) in g.map.streets.iter().enumerate() {
        if !s.bridge || s.line.len() < 2 {
            continue;
        }
        let (a, z) = (s.line[0], s.line[s.line.len() - 1]);
        let na = g.node("deck", a, g.ground(a), format!("street:{si}"));
        let nz = g.node("deck", z, g.ground(z), format!("street:{si}"));
        g.link(na, nz, "deck", 0.0, true);
        let l = g.r.links.len() - 1;
        g.r.links[l].length = gx::length(&s.line.iter().map(|q| p(*q)).collect::<Vec<_>>());
    }
}

pub fn run(c: &mut Ctx) -> Result<()> {
    let d = rd()?;
    c.layer.route = build(c.map, &d);
    if c.map.networks.iter().all(|n| !d.drain_networks.contains(&n.kind)) {
        c.note("route", "drains", "the map holds no drain network (observed or filled): no underground ways");
    }
    if c.map.interiors.is_empty() {
        c.note("route", "rooms", "the map holds no interiors: a building's inside is one node behind its doors");
    }
    Ok(())
}
