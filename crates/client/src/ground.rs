use bevy::prelude::*;
use std::collections::HashMap;
use sim::map::{parking_depth, point_in_polygon, signed_area, vary, AreaKind, Cover, CrossingMarkings, MapData, PropKind, StreetClass, StreetSurface, Vec2 as MapVec2, WallKind, WayKind};

use crate::engine::look;
use crate::flora::{self, tree::TreeLook, Stand};
use crate::geom::{lerp2 as lerp, to_bevy, unit, Geo};
use crate::paint::{self, candy, grass, mix, shade, tone};
use crate::surface::{self, Surface};
use crate::vernacular;
use crate::world_mesh::{foliage, Chunks};

const SHEET_CHUNK: f32 = 50.0;

const CELL: f32 = 2.0;
const FINE: f32 = 0.0625;
const TOL: f32 = 0.02;
const FLAT: f32 = 0.125;
const SLIVER: f32 = 0.12;
const LEVEL_TOL: f32 = 0.003;
const TERRAIN_TOL: f32 = 0.02;
const SKIRT_STEP_M: f32 = 0.5;
const JOIN_M: f32 = 0.03;
const KERB_STEP_M: f32 = 0.25;
const MIN_KERB_M: f32 = 1.0;
const KERB_LIP: f32 = 0.005;
const KERB_W: f32 = 0.14;
const SLEEPER_M: f32 = 0.65;
const LAP_M: f32 = 0.35;
const POND_Y: f32 = 0.03;
const PAINT_Y: f32 = 0.006;

type Key = (Cover, u32);
type Part = (Geo, Vec<(MapVec2, MapVec2)>);

const SURFACES: [StreetSurface; 13] = [StreetSurface::Asphalt, StreetSurface::Concrete, StreetSurface::PavingStones, StreetSurface::Sett, StreetSurface::Gravel, StreetSurface::Dirt, StreetSurface::Grass, StreetSurface::Sand, StreetSurface::Rubber, StreetSurface::ArtificialTurf, StreetSurface::Woodchips, StreetSurface::Wood, StreetSurface::Clay];

struct Sheet<'a> {
    map: &'a MapData,
    streets: vernacular::Streets,
    open: (Color, Surface),
    arid: bool,
    road_surf: Vec<(Surface, Color)>,
    alley_surf: Vec<(Surface, Color)>,
    sidewalk_surf: Vec<(Surface, Color)>,
    path_surf: Vec<(Surface, Color)>,
    paving_table: [Option<(Surface, Color)>; 13],
    nature_areas: Vec<(usize, MapVec2, MapVec2)>,
}

#[derive(Clone, Copy)]
struct Corner {
    p: MapVec2,
    k: Key,
}

fn mid(a: MapVec2, b: MapVec2) -> MapVec2 {
    a.lerp(b, 0.5)
}

fn apart(a: MapVec2, b: MapVec2) -> f32 {
    a.dist(b)
}

fn chains(segs: Vec<(MapVec2, MapVec2)>) -> Vec<Vec<MapVec2>> {
    let key = |p: MapVec2| ((p.x / JOIN_M).round() as i32, (p.y / JOIN_M).round() as i32);
    let mut ends: HashMap<(i32, i32), Vec<(usize, MapVec2)>> = HashMap::new();
    for (i, s) in segs.iter().enumerate() { for p in [s.0, s.1] { ends.entry(key(p)).or_default().push((i, p)); } }
    let mut used = vec![false; segs.len()];
    let next = |used: &[bool], p: MapVec2| {
        let (x, y) = key(p);
        (-1..=1).flat_map(|dx| (-1..=1).map(move |dy| (x + dx, y + dy))).filter_map(|k| ends.get(&k)).flatten().filter(|(i, q)| !used[*i] && apart(*q, p) < JOIN_M).min_by(|a, b| apart(a.1, p).total_cmp(&apart(b.1, p))).map(|(i, q)| (*i, if apart(segs[*i].0, *q) < 1e-6 { segs[*i].1 } else { segs[*i].0 }))
    };
    let mut out = Vec::new();
    for i in 0..segs.len() {
        if used[i] { continue }
        used[i] = true;
        let mut line = std::collections::VecDeque::from([segs[i].0, segs[i].1]);
        while let Some((j, q)) = next(&used, *line.back().unwrap()) { used[j] = true; line.push_back(q); }
        while let Some((j, q)) = next(&used, line[0]) { used[j] = true; line.push_front(q); }
        let mut line: Vec<MapVec2> = line.into();
        if apart(line[0], line[line.len() - 1]) < JOIN_M * 2.0 { line.push(line[0]); }
        line.dedup_by(|a, b| apart(*a, *b) < 0.02);
        if line.windows(2).map(|s| apart(s[0], s[1])).sum::<f32>() < MIN_KERB_M { continue }
        let mut even = vec![line[0]];
        for s in line.windows(2) {
            let n = (apart(s[0], s[1]) / KERB_STEP_M).ceil().max(1.0) as usize;
            even.extend((1..=n).map(|k| lerp(s[0], s[1], k as f32 / n as f32)));
        }
        out.push(even);
    }
    out
}

fn corners(line: &[MapVec2], top: &[f32]) -> Vec<usize> {
    let mut keep = vec![0];
    let mut i = 0;
    while i + 1 < line.len() {
        let mut j = i + 1;
        while j + 1 < line.len() && apart(line[i], line[j + 1]) < 2.0 && (i + 1..=j).all(|k| sim::map::dist_seg(line[k], line[i], line[j + 1]) < 0.008 && {
            let t = apart(line[i], line[k]) / apart(line[i], line[j + 1]).max(1e-6);
            (top[i] + (top[j + 1] - top[i]) * t - top[k]).abs() < 0.004
        }) { j += 1 }
        keep.push(j);
        i = j;
    }
    keep
}

impl Sheet<'_> {
    fn key(&self, p: MapVec2) -> Key {
        let g = self.map.footing(p);
        match g.cover {
            Cover::Street if self.road_surf[g.of as usize].0 == Surface::Asphalt => (Cover::Street, u32::MAX),
            Cover::Alley if self.alley_surf[g.of as usize].0 == Surface::Asphalt => (Cover::Street, u32::MAX),
            Cover::Sidewalk if self.streets.pavement.0 == Surface::Asphalt && self.map.roads[g.of as usize].sidewalk_surface.is_none() => (Cover::Sidewalk, u32::MAX),
            Cover::Carriageway | Cover::Bay | Cover::Cycleway | Cover::Hump | Cover::Footway => (g.cover, self.map.areas[g.of as usize].surface.map_or(u32::MAX, |s| s as u32)),
            Cover::Park | Cover::Field | Cover::Wood | Cover::Wetland | Cover::Grass | Cover::Planting | Cover::Bank | Cover::Paved | Cover::Open => (g.cover, u32::MAX),
            c => (c, g.of),
        }
    }

    fn corner(&self, p: MapVec2) -> Corner {
        Corner { p, k: self.key(p) }
    }

    fn look(&self, (cover, of): Key, at: MapVec2) -> (Color, Surface, f32) {
        let map = self.map;
        let along = |points: &[MapVec2]| {
            let s = points.windows(2).min_by(|a, b| sim::map::dist_seg(at, a[0], a[1]).total_cmp(&sim::map::dist_seg(at, b[0], b[1])));
            s.map_or(0.0, |s| surface::along(s[1].x - s[0].x, s[1].y - s[0].y))
        };
        let yard = |i: u32| {
            let y = &map.yard_objects[i as usize];
            let u = sim::map::longest_edge_dir(&y.outline);
            (y, surface::along(u.x, u.y), vary(y.outline[0].x, y.outline[0].y, 61))
        };
        let t = |salt: u32| (vary(of as f32 * 7.7, of as f32 * 3.1, salt) % 18) as f32 / 300.0;
        let recorded = |fallback: (Surface, Color)| {
            let way = map.roads.iter().min_by(|a, b| sim::map::dist_to_way(at, a).total_cmp(&sim::map::dist_to_way(at, b)));
            let (s, c) = SURFACES.iter().position(|s| *s as u32 == of).and_then(|i| self.paving_table[i]).unwrap_or(fallback);
            (c, s, way.map_or(0.0, |w| along(&w.points)))
        };
        match cover {
            Cover::Carriageway | Cover::Bay => recorded(self.streets.road),
            Cover::Hump => { let (c, s, d) = recorded(self.streets.road); (mix(c, tone(&look::PAVEMENT, 1.0), 0.25), s, d) }
            Cover::Cycleway => recorded(self.streets.road),
            Cover::Footway => recorded(self.streets.pavement),
            Cover::Pitch => vernacular::pitch(&map.areas[of as usize]),
            Cover::Playground if map.areas[of as usize].play_lawn() => (grass(0.92), Surface::Grass, 0.0),
            Cover::Playground => vernacular::playground(&map.areas[of as usize]),
            Cover::Grass if self.arid => (candy(174, 152, 120), Surface::Soil, 0.0),
            Cover::Grass => (grass(0.86), Surface::Grass, 0.0),
            Cover::Planting => (tone(&look::FENCE_WOOD, 0.45), Surface::Chips, 0.0),
            Cover::Bare => (candy(140, 124, 98), Surface::Soil, 0.0),
            Cover::Street | Cover::Alley if of == u32::MAX => (self.streets.road.1, Surface::Asphalt, 0.0),
            Cover::Street | Cover::Alley => {
                let w = &map.ways(if cover == Cover::Alley { WayKind::Alley } else { WayKind::Road })[of as usize];
                let (s, c) = if cover == Cover::Alley { self.alley_surf[of as usize] } else { self.road_surf[of as usize] };
                (c, s, along(&w.points))
            }
            Cover::Sidewalk => {
                let (s, c) = if of == u32::MAX { self.streets.pavement } else { self.sidewalk_surf[of as usize] };
                (c, s, if of == u32::MAX { 0.0 } else { along(&map.roads[of as usize].points) })
            }
            Cover::Path | Cover::Stair => {
                let w = &map.paths[of as usize];
                let in_nature = self.nature_areas.iter().any(|&(idx, lo, hi)| at.x >= lo.x && at.x <= hi.x && at.y >= lo.y && at.y <= hi.y && point_in_polygon(at, &map.areas[idx].polygon));
                let (s, c) = match w.surface {
                    Some(StreetSurface::Concrete) => self.streets.pavement,
                    None if w.unpaved && in_nature => (Surface::Soil, candy(132, 114, 92)),
                    None if !w.unpaved && in_nature => (Surface::Asphalt, candy(104, 103, 101)),
                    None if !w.unpaved => self.streets.pavement,
                    _ => self.path_surf[of as usize],
                };
                (c, s, along(&w.points))
            }
            Cover::Drive => {
                let (y, dir, seed) = yard(of);
                let (s, c) = match y.surface {
                    Some(StreetSurface::PavingStones) => (Surface::BrickPaving, candy(134, 112, 98)),
                    Some(st) => vernacular::paving(st).unwrap_or_else(|| vernacular::drive(seed)),
                    None => vernacular::drive(seed),
                };
                (y.colour.map_or(c, |[r, g, b]| candy(r, g, b)), s, dir)
            }
            Cover::Patio => {
                let (y, dir, _) = yard(of);
                let (s, c) = match y.surface {
                    Some(StreetSurface::PavingStones) => (Surface::Flags, tone(&look::CONCRETE, 1.02)),
                    Some(st) => vernacular::paving(st).unwrap_or((Surface::Flags, tone(&look::CONCRETE, 1.02))),
                    None => (Surface::Flags, tone(&look::CONCRETE, 1.02)),
                };
                (y.colour.map_or(c, |[r, g, b]| candy(r, g, b)), s, dir)
            }
            Cover::Bed => (candy(78, 58, 44), Surface::Chips, 0.0),
            Cover::Bank => (mix(tone(&look::FENCE_WOOD, 0.35), grass(0.4), 0.6), Surface::Soil, 0.0),
            Cover::Paved => (tone(&look::ASPHALT, 1.06), Surface::Asphalt, 0.0),
            Cover::Rail => (candy(128, 122, 114), Surface::Gravel, 0.0),
            Cover::Yard if self.arid => (mix(self.open.0, candy(214, 190, 156), t(3) * 6.0), Surface::Soil, 0.0),
            Cover::Yard => (grass(0.90 + t(3)), Surface::Grass, 0.0),
            Cover::Park if self.arid => (candy(166, 148, 114), Surface::Soil, 0.0),
            Cover::Park => (grass(0.86), Surface::Grass, 0.0),
            Cover::Field if self.arid => (candy(178, 154, 118), Surface::Soil, 0.0),
            Cover::Field => (grass(0.78), Surface::Grass, 0.0),
            Cover::Wetland => (mix(grass(0.55), candy(74, 82, 58), 0.55), Surface::Soil, 0.0),
            Cover::Wood => (mix(grass(0.5), tone(&look::FENCE_WOOD, 0.5), 0.6), Surface::Litter, 0.0),
            Cover::Open => (self.open.0, self.open.1, 0.0),
        }
    }

    fn lift(&self, (cover, of): Key, p: MapVec2) -> f32 {
        match cover {
            c if c.carriageway() => self.map.bed_lift(p),
            Cover::Stair => self.map.stair_lift(of, p),
            c => self.map.kerb_lift(p) + if c.soft() { sim::map::GRASS_TOP } else { 0.0 },
        }
    }

    fn at(&self, p: MapVec2, lift: f32) -> Vec3 {
        to_bevy(p, self.map.terrain_height(p) + lift)
    }

    fn slope(&self, p: MapVec2) -> Vec3 {
        let h = |x: f32, y: f32| self.map.terrain_height(MapVec2::new(p.x + x, p.y + y));
        Vec3::new(h(-1.0, 0.0) - h(1.0, 0.0), 2.0, h(0.0, 1.0) - h(0.0, -1.0)).normalize()
    }

    fn level(&self, k: Key, poly: &[MapVec2]) -> bool {
        (0..poly.len()).all(|i| {
            let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
            ((self.lift(k, a) + self.lift(k, b)) * 0.5 - self.lift(k, mid(a, b))).abs() < LEVEL_TOL
        })
    }

    fn flat(&self, c: &[Corner; 4], size: f32) -> bool {
        let h = |p: MapVec2| self.map.terrain_height(p);
        if c.iter().any(|c| self.map.wall_at(c.p).is_some()) { return size <= FLAT }
        size <= 1.0 || {
            let z = c.each_ref().map(|c| h(c.p));
            (0..4).all(|i| ((z[i] + z[(i + 1) % 4]) * 0.5 - h(mid(c[i].p, c[(i + 1) % 4].p))).abs() < TERRAIN_TOL) && ((z[1] + z[3]) * 0.5 - h(mid(c[1].p, c[3].p))).abs() < TERRAIN_TOL
        }
    }

    fn face(&self, (g, _): &mut Part, k: Key, poly: &[MapVec2]) {
        let c = MapVec2::new(poly.iter().map(|p| p.x).sum::<f32>() / poly.len() as f32, poly.iter().map(|p| p.y).sum::<f32>() / poly.len() as f32);
        let (colour, surface, dir) = self.look(k, c);
        g.paint(colour, surface, dir);
        let ids: Vec<u32> = poly.iter().map(|&p| g.point(self.at(p, self.lift(k, p)), self.slope(p))).collect();
        let turn = signed_area(poly);
        if turn.abs() < 1e-7 { return }
        for i in 1..ids.len() - 1 {
            g.face(if turn > 0.0 { [ids[0], ids[i], ids[i + 1]] } else { [ids[0], ids[i + 1], ids[i]] });
        }
    }

    fn crossing(&self, a: &Corner, b: &Corner) -> MapVec2 {
        let (mut lo, mut hi) = (a.p, b.p);
        for _ in 0..9 {
            let m = mid(lo, hi);
            if self.key(m) == a.k { lo = m } else { hi = m }
        }
        mid(lo, hi)
    }

    fn outward(&self, p: MapVec2) -> MapVec2 {
        let d = |x: f32, y: f32| self.map.kerb_edge(MapVec2::new(p.x + x, p.y + y));
        MapVec2::new(d(0.06, 0.0) - d(-0.06, 0.0), d(0.0, 0.06) - d(0.0, -0.06))
    }

    fn kerb(&self, c: &mut Chunks, line: &[MapVec2]) {
        let map = self.map;
        let n = line.len();
        let closed = n > 3 && apart(line[0], line[n - 1]) < 1e-4;
        let along = |i: usize, d: isize| if closed { (i as isize + d).rem_euclid(n as isize - 1) as usize } else { (i as isize + d).clamp(0, n as isize - 1) as usize };
        let mut normal: Vec<MapVec2> = (0..n).map(|i| {
            let (a, b) = (line[along(i, -2)], line[along(i, 2)]);
            let l = apart(a, b).max(1e-6);
            MapVec2::new((b.y - a.y) / l, (a.x - b.x) / l)
        }).collect();
        if (0..n).map(|i| { let o = self.outward(line[i]); o.x * normal[i].x + o.y * normal[i].y }).sum::<f32>() < 0.0 { for v in &mut normal { *v = MapVec2::new(-v.x, -v.y); } }
        let off = |i: usize, d: f32| MapVec2::new(line[i].x + normal[i].x * d, line[i].y + normal[i].y * d);
        let smooth = |v: Vec<f32>| -> Vec<f32> { (0..n).map(|i| (-1..=1).map(|d| v[along(i, d)]).sum::<f32>() / 3.0).collect() };
        let bed = smooth((0..n).map(|i| map.bed_lift(off(i, -0.03))).collect());
        let top = smooth((0..n).map(|i| map.kerb_lift(off(i, KERB_W)).max(bed[i]) + KERB_LIP + if self.key(off(i, KERB_W + 0.1)).0.soft() { sim::map::GRASS_TOP } else { 0.0 }).collect());
        let throat_cut = |p: MapVec2| {
            map.drain_nodes.iter().any(|dn| {
                if dn.kind != sim::map::DrainNodeKind::CurbInlet {
                    return false;
                }
                let u = dn.facing_unit();
                let r = u.perp();
                let kp = dn.pos - u * sim::map::KERB_INSET_M;
                let d = p - kp;
                let hw = (dn.aperture_w_cm / 200.0).max(0.28);
                d.dot(r).abs() < hw + 0.06 && d.dot(u).abs() < 0.28
            })
        };
        let keep = corners(line, &top);
        let mut pts = Vec::with_capacity(line.len());
        for s in keep.windows(2) {
            let (i, j) = (s[0], s[1]);
            if (i..=j).any(|k| throat_cut(line[k])) {
                pts.extend(i..j);
            } else {
                pts.push(i);
            }
        }
        pts.push(n - 1);
        for s in pts.windows(2) {
            let (i, j) = (s[0], s[1]);
            if throat_cut(lerp(line[i], line[j], 0.5)) { continue }
            let g = &mut c.at(line[i]).flat;
            let out = Vec3::new(normal[i].x + normal[j].x, 0.0, -normal[i].y - normal[j].y).normalize_or_zero();
            g.paint(self.streets.kerb, Surface::Kerb, surface::along(line[j].x - line[i].x, line[j].y - line[i].y));
            if bed[i].min(bed[j]) > -0.03 { continue }
            let at = |i: usize, d: f32, lift: f32| self.at(off(i, d), lift);
            g.quad(at(i, 0.0, bed[i] - 0.03), at(j, 0.0, bed[j] - 0.03), at(j, 0.0, top[j]), at(i, 0.0, top[i]), -out);
            g.quad(at(i, 0.0, top[i]), at(j, 0.0, top[j]), at(j, KERB_W, top[j]), at(i, KERB_W, top[i]), Vec3::Y);
            g.quad(at(i, KERB_W, top[i]), at(j, KERB_W, top[j]), at(j, KERB_W, top[j] - 0.04), at(i, KERB_W, top[i] - 0.04), out);
        }
    }

    fn split(&self, g: &mut Part, c: &[Corner; 4], size: f32) -> bool {
        let edges: Vec<usize> = (0..4).filter(|&i| c[i].k != c[(i + 1) % 4].k).collect();
        if edges.len() != 2 { return false }
        let (i, j) = (edges[0], edges[1]);
        let (a, b) = (c[(i + 1) % 4].k, c[(j + 1) % 4].k);
        if size > FINE && (0..4).any(|e| {
            let m = self.key(mid(c[e].p, c[(e + 1) % 4].p));
            m != c[e].k && m != c[(e + 1) % 4].k
        }) { return false }
        let (p, q) = (self.crossing(&c[i], &c[(i + 1) % 4]), self.crossing(&c[j], &c[(j + 1) % 4]));
        let (dx, dy) = (q.x - p.x, q.y - p.y);
        let len = dx.hypot(dy);
        if size > FINE && len > TOL * 2.0 {
            let n = MapVec2::new(-dy / len * TOL, dx / len * TOL);
            let left_is_a = (c[(i + 1) % 4].p.x - p.x) * n.x + (c[(i + 1) % 4].p.y - p.y) * n.y > 0.0;
            for t in [0.2, 0.5, 0.8] {
                let m = lerp(p, q, t);
                let (l, r) = (self.key(MapVec2::new(m.x + n.x, m.y + n.y)), self.key(MapVec2::new(m.x - n.x, m.y - n.y)));
                if (l, r) != if left_is_a { (a, b) } else { (b, a) } { return false }
            }
        }
        let mut first = vec![p];
        first.extend((i + 1..=j).map(|k| c[k].p));
        first.push(q);
        let mut second = vec![q];
        second.extend((j + 1..=i + 4).map(|k| c[k % 4].p));
        second.push(p);
        if size > FLAT && (a.0 == Cover::Stair || b.0 == Cover::Stair || !(self.level(a, &first) && self.level(b, &second) && self.flat(c, size))) { return false }
        self.face(g, a, &first);
        self.face(g, b, &second);
        if a.0.carriageway() != b.0.carriageway() && len > 1e-4 { g.1.push((p, q)); }
        true
    }

    fn seam(&self, g: &mut Part, c: &[Corner; 4]) {
        let on = |i: usize| c[i % 4].k.0.carriageway();
        let cuts: Vec<usize> = (0..4).filter(|&i| on(i) != on(i + 1)).collect();
        if cuts.len() != 2 {
            self.face(g, self.key(mid(c[0].p, c[2].p)), &[c[0].p, c[1].p, c[2].p, c[3].p]);
            return;
        }
        let ends: Vec<MapVec2> = cuts.iter().map(|&i| {
            let (mut lo, mut hi) = (c[i].p, c[(i + 1) % 4].p);
            for _ in 0..7 {
                let m = mid(lo, hi);
                if self.key(m).0.carriageway() == on(i) { lo = m } else { hi = m }
            }
            mid(lo, hi)
        }).collect();
        for (a, b, p, q) in [(cuts[0], cuts[1], ends[0], ends[1]), (cuts[1], cuts[0] + 4, ends[1], ends[0])] {
            let poly: Vec<MapVec2> = std::iter::once(p).chain((a + 1..=b).map(|k| c[k % 4].p)).chain([q]).collect();
            self.face(g, c[(a + 1) % 4].k, &poly);
        }
        g.1.push((ends[0], ends[1]));
    }

    fn bridged(&self, p: MapVec2) -> Option<Key> {
        [(SLIVER, 0.0), (0.0, SLIVER), (SLIVER * 0.7, SLIVER * 0.7), (SLIVER * 0.7, -SLIVER * 0.7)].into_iter().find_map(|(x, y)| {
            let a = self.key(MapVec2::new(p.x + x, p.y + y));
            (!a.0.soft() && !self.key(MapVec2::new(p.x - x, p.y - y)).0.soft()).then_some(a)
        })
    }

    fn cell(&self, g: &mut Part, mut c: [Corner; 4], size: f32) {
        let orig = c;
        let o = c[0].p;
        if size <= FINE * 4.0 || size <= 1.0 && c.iter().any(|c| !c.k.0.soft()) {
            c.iter_mut().filter(|c| c.k.0.soft()).for_each(|c| c.k = self.bridged(c.p).unwrap_or(c.k));
        }
        let uniform = c.iter().all(|k| k.k == c[0].k) && {
            let n = if size > 1.0 { 4 } else { 2 };
            size < 0.5 || (0..=n).flat_map(|i| (0..=n).map(move |j| (i, j))).all(|(i, j)| {
                (i % n == 0 && j % n == 0) || self.key(MapVec2::new(o.x + size * i as f32 / n as f32, o.y + size * j as f32 / n as f32)) == c[0].k
            })
        };
        if uniform {
            let k = c[0].k;
            if size <= FLAT || k.0 != Cover::Stair && self.flat(&c, size) && self.level(k, &c.each_ref().map(|c| c.p)) && self.level(k, &[c[1].p, c[3].p]) {
                self.face(g, k, &[c[0].p, c[1].p, c[3].p]);
                self.face(g, k, &[c[1].p, c[2].p, c[3].p]);
                return;
            }
        } else if size <= 1.0 && self.split(g, &c, size) {
            return;
        }
        if size <= FINE {
            self.seam(g, &c);
            return;
        }
        let h = size * 0.5;
        let at = |x: f32, y: f32| self.corner(MapVec2::new(o.x + x, o.y + y));
        let (m01, m12, m23, m30, ctr) = (at(h, 0.0), at(size, h), at(h, size), at(0.0, h), at(h, h));
        self.cell(g, [orig[0], m01, ctr, m30], h);
        self.cell(g, [m01, orig[1], m12, ctr], h);
        self.cell(g, [ctr, m12, orig[2], m23], h);
        self.cell(g, [m30, ctr, m23, orig[3]], h);
    }

    fn chunk(&self, (cx, cy): (i32, i32)) -> Part {
        let mut g = Part::default();
        let (x0, y0) = (cx as f32 * SHEET_CHUNK, cy as f32 * SHEET_CHUNK);
        let (x1, y1) = ((x0 + SHEET_CHUNK).min(self.map.width), (y0 + SHEET_CHUNK).min(self.map.height));
        let mut y = y0;
        while y < y1 {
            let mut x = x0;
            while x < x1 {
                let (xe, ye) = ((x + CELL).min(x1), (y + CELL).min(y1));
                if xe - x == CELL && ye - y == CELL {
                    let at = |x: f32, y: f32| self.corner(MapVec2::new(x, y));
                    self.cell(&mut g, [at(x, y), at(xe, y), at(xe, ye), at(x, ye)], CELL);
                } else {
                    let k = self.key(MapVec2::new((x + xe) * 0.5, (y + ye) * 0.5));
                    self.face(&mut g, k, &[MapVec2::new(x, y), MapVec2::new(xe, y), MapVec2::new(xe, ye), MapVec2::new(x, ye)]);
                }
                x += CELL;
            }
            y += CELL;
        }
        g
    }
}

pub fn build(c: &mut Chunks, ground: &mut Geo, stands: &mut Vec<Stand>, map: &MapData) {
    let streets = vernacular::streets(map);
    let dense = sim::map::dense_core(map);
    let arid = map.is_arid();
    let map_area = (map.width * map.height).max(1.0);
    let non_res_area: f32 = map.buildings.iter()
        .filter(|b| matches!(b.kind, sim::map::BuildingKind::Shop | sim::map::BuildingKind::Restaurant | sim::map::BuildingKind::Other | sim::map::BuildingKind::Apartments))
        .map(|b| signed_area(&b.footprint).abs())
        .sum();
    let paved_area: f32 = map.areas.iter()
        .filter(|a| matches!(a.kind, AreaKind::CarPark | AreaKind::Paved | AreaKind::Forecourt | AreaKind::Apron | AreaKind::Bay))
        .map(|a| signed_area(&a.polygon).abs())
        .sum();
    let green_area: f32 = map.areas.iter()
        .filter(|a| matches!(a.kind, AreaKind::Park | AreaKind::Wood | AreaKind::Field | AreaKind::Wetland))
        .map(|a| signed_area(&a.polygon).abs())
        .sum();
    let urban_paved = dense || ((non_res_area + paved_area) / map_area > 0.14 && green_area / map_area < 0.25);
    let open = if arid { (candy(182, 158, 124), Surface::Soil) } else if urban_paved { (streets.paved_core.1, streets.paved_core.0) } else { (grass(0.80), Surface::Grass) };
    crate::backdrop::build(map, ground, stands, open.0, open.1);
    ground.paint(tone(&look::ROAD, 0.9), Surface::Soil, 0.0);
    let (nx, ny) = ((map.width / CELL).ceil() as usize, (map.height / CELL).ceil() as usize);
    let has_terrain = map.terrain.is_some();
    let under_verts: Vec<Vec3> = (0..=nx)
        .flat_map(|x| {
            (0..=ny).map(move |y| {
                let p = MapVec2::new((x as f32 * CELL).min(map.width), (y as f32 * CELL).min(map.height));
                let low = if has_terrain {
                    (-2..=2).flat_map(|i| (-2..=2).map(move |j| (i, j))).map(|(i, j)| map.terrain_height(MapVec2::new(p.x + i as f32, p.y + j as f32))).fold(f32::MAX, f32::min)
                } else {
                    0.0
                };
                to_bevy(p, low - 0.25)
            })
        })
        .collect();
    let stride = ny + 1;
    for x in 0..nx {
        for y in 0..ny {
            ground.quad(under_verts[x * stride + y], under_verts[(x + 1) * stride + y], under_verts[(x + 1) * stride + y + 1], under_verts[x * stride + y + 1], Vec3::Y);
        }
    }
    let road_surf: Vec<(Surface, Color)> = map.roads.iter().map(|w| vernacular::road(w, map)).collect();
    let alley_surf: Vec<(Surface, Color)> = map.alleys.iter().map(|w| vernacular::road(w, map)).collect();
    let sidewalk_surf: Vec<(Surface, Color)> = map.roads.iter().map(|w| w.sidewalk_surface.and_then(vernacular::paving).unwrap_or(streets.pavement)).collect();
    let path_surf: Vec<(Surface, Color)> = map.paths.iter().map(|w| vernacular::road(w, map)).collect();
    let paving_table = SURFACES.map(vernacular::paving);
    let nature_areas = map.areas.iter().enumerate().filter(|(_, a)| matches!(a.kind, AreaKind::Park | AreaKind::Field | AreaKind::Wetland | AreaKind::Wood)).map(|(i, a)| { let (lo, hi) = sim::map::bbox(&a.polygon); (i, lo, hi) }).collect();
    let sheet = Sheet { map, streets, open, arid, road_surf, alley_surf, sidewalk_surf, path_surf, paving_table, nature_areas };
    let keys: Vec<(i32, i32)> = (0..(map.width / SHEET_CHUNK).ceil() as i32).flat_map(|x| (0..(map.height / SHEET_CHUNK).ceil() as i32).map(move |y| (x, y))).collect();
    let parts = sim::par::map(&keys, |&k| sheet.chunk(k));
    let mut kerbs = Vec::new();
    for (&(x, y), part) in keys.iter().zip(parts) {
        c.at(MapVec2::new(x as f32 * SHEET_CHUNK, y as f32 * SHEET_CHUNK)).flat.append(&part.0);
        kerbs.extend(part.1);
    }
    for line in chains(kerbs) { sheet.kerb(c, &line); }
    for a in map.areas.iter().filter(|a| a.kind == AreaKind::Water && !map.is_pool(&a.polygon)) {
        let water = &mut c.at(sim::map::centroid(&a.polygon)).water;
        water.colour(paint::water());
        let at = |p: MapVec2| to_bevy(p, map.water_level(&a.polygon, p) + POND_Y);
        for [p, q, r] in crate::geom::triangulate(&sim::map::outset(&a.polygon, LAP_M)) { water.level_tri([at(p), at(q), at(r)]); }
    }
    let marks = c.mark();
    for a in map.areas.iter().filter(|a| a.kind == AreaKind::Water && !map.is_pool(&a.polygon)) { shore(c, &a.polygon); }
    for way in map.roads.iter().filter(|w| !w.is_bridge()) { markings(c, map, way); }
    crossings(c, map);
    for a in &map.areas { area_lines(c, a); }
    for p in map.props.iter().filter(|p| p.kind.fixture() == Some(area::FixtureKind::MiniRoundabout)) {
        let g = &mut c.at(p.pos).flat;
        road_paint(g, candy(224, 222, 214), streets.road.1, 0.35);
        let ring: Vec<MapVec2> = (0..=16).map(|i| { let a = i as f32 * std::f32::consts::TAU / 16.0; MapVec2::new(p.pos.x + 1.3 * a.cos(), p.pos.y + 1.3 * a.sin()) }).collect();
        g.polygon(&ring[..16], PAINT_Y);
    }
    for w in map.railways.iter().filter(|w| !w.is_bridge()) { track(c, map, w); }
    stop_lines(c, map);
    for k in &map.marks {
        let g = &mut c.at(mid(k.a, k.b)).flat;
        road_paint(g, candy(224, 222, 214), streets.road.1, 0.35);
        g.strip(&[k.a, k.b], k.width, PAINT_Y);
    }
    c.finish(&marks, map, None);
    for (wi, w) in map.walls.iter().enumerate() { retaining(c, wi, w, map); }
    for b in &map.buildings { skirt(c, b, map); }
    let marks = c.mark();
    ground_cover(c, map);
    c.finish(&marks, map, None);
}

pub fn bridges(c: &mut Chunks, map: &MapData) {
    for w in map.paths.iter().chain(&map.roads).chain(&map.alleys).chain(&map.railways).filter(|w| w.is_bridge()) { bridge_deck(c, w, map); }
}

fn retaining(c: &mut Chunks, wi: usize, line: &[MapVec2], map: &MapData) {
    let rows = sim::map::retaining(map, line);
    let n = rows.len();
    let style = map.wall_styles.iter().find(|s| s.wall == wi as u32);
    let kind = match style.and_then(|s| s.material) {
        Some(sim::map::FenceMaterial::Brick) => WallKind::Brick,
        Some(sim::map::FenceMaterial::Wood) => WallKind::Wood,
        _ => WallKind::Stone,
    };
    let (surface, bond) = vernacular::wall(kind, 0);
    let wall_col = style.and_then(|s| s.colour).map(|[r, g, b]| candy(r, g, b)).unwrap_or_else(|| tone(&look::CONCRETE, 0.92));
    for i in 0..n - 1 {
        let g = &mut c.at(rows[i].0).solid;
        let (a, b, z, h) = (&rows[i], &rows[i + 1], rows[i].2.min(rows[i + 1].2), [rows[i].3, rows[i + 1].3]);
        let out = Vec3::new(a.1.x - a.0.x, 0.0, a.0.y - a.1.y);
        g.paint(wall_col, surface, bond);
        g.quad(to_bevy(a.0, z), to_bevy(b.0, z), to_bevy(b.0, h[1]), to_bevy(a.0, h[0]), -out);
        g.quad(to_bevy(a.1, z), to_bevy(b.1, z), to_bevy(b.1, h[1]), to_bevy(a.1, h[0]), out);
        for (end, r, y, sign) in [(0, a, h[0], -1.0), (n - 2, b, h[1], 1.0)] {
            if i == end { g.quad(to_bevy(r.0, z), to_bevy(r.1, z), to_bevy(r.1, y), to_bevy(r.0, y), (to_bevy(b.0, 0.0) - to_bevy(a.0, 0.0)) * sign); }
        }
        g.paint(tone(&look::CONCRETE, 1.02), Surface::Concrete, bond);
        g.quad(to_bevy(a.0, h[0]), to_bevy(b.0, h[1]), to_bevy(b.1, h[1]), to_bevy(a.1, h[0]), Vec3::Y);
    }
}

fn skirt(c: &mut Chunks, b: &sim::map::Building, map: &MapData) {
    let sign = if signed_area(&b.footprint) > 0.0 { 1.0 } else { -1.0 };
    let g = &mut c.at(b.footprint[0]).solid;
    let (surface, tint) = vernacular::plinth(b);
    for i in 0..b.footprint.len() {
        let (p, q) = (b.footprint[i], b.footprint[(i + 1) % b.footprint.len()]);
        let l = (q.x - p.x).hypot(q.y - p.y);
        let n = (l / SKIRT_STEP_M).ceil().max(1.0) as usize;
        let out = Vec3::new((q.y - p.y) * sign, 0.0, (q.x - p.x) * sign);
        g.paint(tint, surface, surface::along(q.x - p.x, q.y - p.y));
        for k in 0..n {
            let (s, t) = (lerp(p, q, k as f32 / n as f32), lerp(p, q, (k + 1) as f32 / n as f32));
            let low = |v: MapVec2| map.terrain_height(MapVec2::new(v.x + out.x / l * 0.2, v.y - out.z / l * 0.2)).min(map.terrain_height(v)) - 0.25;
            if low(s).min(low(t)) < b.base_m { g.quad(to_bevy(s, low(s).min(b.base_m)), to_bevy(t, low(t).min(b.base_m)), to_bevy(t, b.base_m + 0.02), to_bevy(s, b.base_m + 0.02), out); }
        }
    }
}

fn area_lines(c: &mut Chunks, a: &sim::map::Area) {
    let white = tone(&look::PAVEMENT, 1.0);
    let u = sim::map::longest_edge_dir(&a.polygon);
    let n = MapVec2::new(-u.y, u.x);
    let span = |d: MapVec2| a.polygon.iter().map(|p| p.x * d.x + p.y * d.y).fold((f32::MAX, f32::MIN), |(lo, hi), v| (lo.min(v), hi.max(v)));
    let ((s0, s1), (t0, t1)) = (span(u), span(n));
    let at = |s: f32, t: f32| MapVec2::new(u.x * s + n.x * t, u.y * s + n.y * t);
    let filled = signed_area(&a.polygon).abs() > 0.8 * (s1 - s0) * (t1 - t0);
    if a.kind != AreaKind::Pitch || !filled { return }
    let (cs, ct, long, wide) = ((s0 + s1) * 0.5, (t0 + t1) * 0.5, s1 - s0, t1 - t0);
    let mut line = |pts: &[(f32, f32)], w: f32| {
        let pts: Vec<MapVec2> = pts.iter().map(|&(s, t)| at(cs + s, ct + t)).collect();
        let g = &mut c.at(at(cs, ct)).flat;
        g.colour(white);
        g.strip(&pts, w, PAINT_Y);
    };
    let ring = |r: f32| (0..=20).map(|i| { let a = i as f32 * std::f32::consts::TAU / 20.0; (a.cos() * r, a.sin() * r) }).collect::<Vec<_>>();
    let boxed = |s0: f32, s1: f32, t: f32| [(s0, -t), (s1, -t), (s1, t), (s0, t), (s0, -t)];
    match a.sport.as_deref().unwrap_or("") {
        "tennis" if long > 22.0 && wide > 10.0 => {
            let courts = (wide / 16.0).round().max(1.0);
            for k in 0..courts as usize {
                let o = (k as f32 + 0.5 - courts * 0.5) * wide / courts;
                let mv = |v: &[(f32, f32)]| v.iter().map(|&(s, t)| (s, t + o)).collect::<Vec<_>>();
                line(&mv(&boxed(-11.88, 11.88, 5.48)), 0.05);
                line(&mv(&boxed(-11.88, 11.88, 4.11)), 0.05);
                line(&mv(&boxed(-6.4, 6.4, 4.11)), 0.05);
                line(&mv(&[(-6.4, 0.0), (6.4, 0.0)]), 0.05);
            }
        }
        s if s.contains("basketball") => {
            let (hs, ht) = (long * 0.5 - 0.6, wide * 0.5 - 0.6);
            line(&boxed(-hs, hs, ht), 0.05);
            line(&[(0.0, -ht), (0.0, ht)], 0.05);
            line(&ring(1.8_f32.min(ht * 0.4)), 0.05);
            for e in [-1.0, 1.0] { line(&[(e * hs, -2.45), (e * (hs - 5.8), -2.45), (e * (hs - 5.8), 2.45), (e * hs, 2.45)], 0.05); }
        }
        s if s.contains("soccer") || s.contains("football") || s.contains("multi") => {
            let m = if wide > 30.0 { 2.0 } else { 0.4 };
            let (hs, ht) = (long * 0.5 - m, wide * 0.5 - m);
            line(&boxed(-hs, hs, ht), 0.1);
            line(&[(0.0, -ht), (0.0, ht)], 0.1);
            line(&ring((ht * 0.3).min(9.15)), 0.1);
            let (bd, bw) = ((long * 0.16).min(16.5), (wide * 0.3).min(20.16));
            for e in [-1.0, 1.0] { line(&[(e * hs, -bw), (e * (hs - bd), -bw), (e * (hs - bd), bw), (e * hs, bw)], 0.1); }
        }
        _ => {}
    }
}

fn road_paint(g: &mut Geo, col: Color, road_col: Color, wear: f32) {
    let w = wear.clamp(0.05, 0.95);
    g.paint(mix(col, road_col, 0.1 + 0.16 * w), Surface::Asphalt, w);
}

fn track(c: &mut Chunks, map: &MapData, w: &sim::map::Way) {
    let total = w.along_to(w.points.len() - 1);
    if total < 0.2 {
        return;
    }
    let tram = w.class == Some(StreetClass::Tram);
    let side = |s: f32, d: f32| { let (p, u) = w.at(s); MapVec2::new(p.x - u.y * d, p.y + u.x * d) };
    let steps = (total / SLEEPER_M).ceil().max(1.0) as usize;
    for i in 0..steps {
        let (s0, s1) = (i as f32 * SLEEPER_M, ((i + 1) as f32 * SLEEPER_M).min(total));
        let seg = s1 - s0;
        if seg < 0.02 {
            continue;
        }
        let (p, u) = w.at(s0);
        let embedded = tram && map.footing(p).cover != Cover::Rail && map.roads.iter().any(|r| sim::map::dist_to_way(p, r) < r.width * 0.5 + 0.8);
        let g = c.at(p);
        if embedded {
            g.flat.paint(candy(24, 25, 27), Surface::Asphalt, 0.4);
            for d in [-0.675, 0.675] { g.flat.strip(&[side(s0, d), side(s1, d)], 0.045, PAINT_Y); }
            g.flat.paint(candy(166, 170, 174), Surface::Metal, 0.2);
            for d in [-0.725, 0.725] { g.flat.strip(&[side(s0, d), side(s1, d)], 0.06, PAINT_Y + 0.006); }
            continue;
        }
        let yaw = u.y.atan2(u.x);
        g.solid.paint(tone(&look::CONCRETE, 0.8), Surface::Concrete, 0.0);
        g.solid.cuboid(to_bevy(p, 0.03), Vec3::new(0.24, 0.12, 2.45), yaw);
        let sm = s0 + seg * 0.5;
        for d in [-0.72, 0.72] {
            let r = side(sm, d);
            g.solid.paint(candy(88, 78, 70), Surface::Metal, 0.3);
            g.solid.cuboid(to_bevy(r, 0.13), Vec3::new(seg + 0.01, 0.09, 0.044), yaw);
            g.solid.paint(candy(168, 172, 176), Surface::Metal, 0.15);
            g.solid.cuboid(to_bevy(r, 0.19), Vec3::new(seg + 0.01, 0.045, 0.07), yaw);
        }
    }
}

fn stop_lines(c: &mut Chunks, map: &MapData) {
    let k = if map.driving_side == sim::map::DrivingSide::Left { 1.0 } else { -1.0 };
    for w in map.roads.iter().filter(|w| !w.service && w.drawn && matches!(vernacular::road(w, map).0, Surface::Asphalt | Surface::Concrete)) {
        let total = w.along_to(w.points.len() - 1);
        if total < 30.0 && w.name.is_none() { continue }
        for (end, inward) in [(0.0, 1.0), (total, -1.0)] {
            let (p, _) = w.at(end);
            let Some(o) = map.roads.iter().find(|o| !std::ptr::eq(*o, w) && !o.service && o.drawn && (o.name.is_none() || o.name != w.name) && sim::map::dist_to_way(p, o) < o.width * 0.5 && {
                let near = o.points.iter().map(|q| apart(*q, p)).fold(f32::MAX, f32::min);
                near > 0.6 || o.points[1..o.points.len() - 1].iter().any(|q| apart(*q, p) < 0.6)
            }) else { continue };
            let walked = map.crossings.iter().filter(|x| x.marks.is_some() && apart(x.at, p) < o.width + 6.0 && sim::map::dist_to_way(x.at, w) < 1.0).map(|x| apart(x.at, p) + 2.9).fold(0.0, f32::max);
            let back = end + inward * (o.width * 0.5 + 1.2).max(walked);
            if !(0.5..total - 0.5).contains(&back) { continue }
            let (q, u) = w.at(back);
            let heading = MapVec2::new(-u.x * inward, -u.y * inward);
            let controlled = map.props.iter().any(|s| matches!(s.kind, PropKind::StopSign | PropKind::TrafficLight) && apart(s.pos, q) < 9.0);
            let n = MapVec2::new(-heading.y * k, heading.x * k);
            let (lo, hi) = if w.oneway == Some(true) { (-w.width * 0.5, w.width * 0.5) } else { (0.0, w.width * 0.5) };
            let road_col = vernacular::road(w, map).1;
            let wear = surface::road_wear(w);
            let mut line = |row: f32, dash: f32, gap: f32, wide: f32| {
                let mut s = lo + 0.15;
                while s + dash <= hi - 0.1 {
                    let m = MapVec2::new(q.x + n.x * (s + dash * 0.5) - heading.x * row, q.y + n.y * (s + dash * 0.5) - heading.y * row);
                    road_paint(&mut c.at(m).flat, candy(226, 224, 218), road_col, wear);
                    stripe(c, m, n, dash, wide, PAINT_Y);
                    s += dash + gap;
                }
            };
            if controlled {
                line(0.0, hi - lo - 0.3, 1.0, 0.35);
            } else {
                line(0.0, 0.5, 0.5, 0.35);
            }
        }
    }
}

fn stripe(c: &mut Chunks, m: MapVec2, dir: MapVec2, len: f32, wid: f32, lift: f32) {
    let at = |s: f32, t: f32| MapVec2::new(m.x + dir.x * s - dir.y * t, m.y + dir.y * s + dir.x * t);
    c.at(m).flat.polygon(&[at(-len * 0.5, -wid * 0.5), at(len * 0.5, -wid * 0.5), at(len * 0.5, wid * 0.5), at(-len * 0.5, wid * 0.5)], lift);
}

fn cycle_symbol(g: &mut Geo, pos: MapVec2, dir: MapVec2) {
    let at = |s: f32, t: f32| MapVec2::new(pos.x + dir.x * s - dir.y * t, pos.y + dir.y * s + dir.x * t);
    for s in [-0.55, 0.55] {
        let ring: Vec<_> = (0..=12).map(|i| {
            let a = i as f32 * std::f32::consts::TAU / 12.0;
            at(s + a.cos() * 0.3, a.sin() * 0.3)
        }).collect();
        g.strip(&ring, 0.07, PAINT_Y);
    }
    for points in [
        vec![at(-0.55, 0.0), at(-0.2, 0.35), at(0.2, 0.35), at(-0.1, 0.0), at(-0.55, 0.0)],
        vec![at(-0.2, 0.35), at(-0.1, 0.0)],
        vec![at(0.55, 0.0), at(0.2, 0.5), at(0.4, 0.5)],
        vec![at(1.25, -0.35), at(1.65, 0.0), at(1.25, 0.35)],
    ] {
        g.strip(&points, 0.07, PAINT_Y);
    }
}

fn markings(c: &mut Chunks, map: &MapData, w: &sim::map::Way) {
    let (road_surf, road_col) = vernacular::road(w, map);
    if !matches!(road_surf, Surface::Asphalt | Surface::Concrete) { return }
    let wear = surface::road_wear(w);
    let total = w.along_to(w.points.len() - 1);
    let white = candy(228, 226, 220);
    let yellow = candy(224, 182, 58);
    let bike_tint = mix(road_col, candy(54, 118, 82), 0.36);
    let (right, left) = w.travel_bounds();
    let clear = |p: MapVec2| !map.roads.iter().chain(&map.alleys).any(|o| !std::ptr::eq(o, w) && !o.service && sim::map::dist_to_way(p, o) < o.width * 0.5 + 1.0)
        && !map.crossings.iter().any(|x| (x.marks.is_some() || x.signals) && { let d = MapVec2::new(p.x - x.at.x, p.y - x.at.y); (d.x * x.along.x + d.y * x.along.y).abs() < 2.8 && (d.x * x.along.y - d.y * x.along.x).abs() < x.width * 0.5 });
    let mut lines: Vec<(f32, f32, f32, f32, Color)> = Vec::new();
    let major = matches!(w.class, Some(StreetClass::Motorway | StreetClass::Arterial | StreetClass::Collector));
    let lanes = w.lanes.unwrap_or(if w.oneway == Some(true) { 1 } else if w.width >= 10.5 { 4 } else { 2 }).clamp(1, 8);
    let has_center = w.oneway != Some(true) && (w.center_marking == Some(true) || (w.center_marking.is_none() && (major || (!w.service && lanes >= 2 && w.width >= 6.8))));
    if has_center {
        let centre = (left + right) * 0.5;
        if major && w.width >= 8.0 {
            lines.extend([(centre - 0.12, 1.0, 1.0, 0.12, yellow), (centre + 0.12, 1.0, 1.0, 0.12, yellow)]);
        } else {
            lines.push((centre, 2.5, 6.5, 0.14, white));
        }
        let per_dir = lanes / 2;
        if per_dir >= 2 {
            let half_span = (left - right) * 0.5;
            for k in 1..per_dir {
                let frac = k as f32 / per_dir as f32;
                lines.push((centre + half_span * frac, 3.0, 8.0, 0.12, white));
                lines.push((centre - half_span * frac, 3.0, 8.0, 0.12, white));
            }
        }
    }
    if major || (!w.service && w.width >= 6.4 && !w.kerbed()) {
        let edge = (w.width * 0.5 - if w.class == Some(StreetClass::Motorway) { 0.8 } else { 0.35 }).max(1.5);
        lines.extend([(edge, 1.0, 1.0, 0.13, white), (-edge, 1.0, 1.0, 0.13, white)]);
    }
    if w.oneway == Some(true) { lines.extend((1..lanes).map(|k| (right + (left - right) * k as f32 / lanes as f32, 3.0, 8.0, 0.13, white))); }
    for (side, parking) in [(1.0, w.parking_left), (-1.0, w.parking_right)] {
        let cycle = w.cycle_width(side > 0.0);
        let depth = parking.map_or(0.0, parking_depth);
        let edge = w.width * 0.5 - depth;
        if cycle > 0.0 {
            let lane_mid = side * (edge - cycle * 0.5);
            let lane_w = (cycle - 0.16).max(0.6);
            let mut s = 0.0;
            while s + 1.5 <= total {
                let (p, u) = w.at(s + 0.75);
                let q = MapVec2::new(p.x - u.y * lane_mid, p.y + u.x * lane_mid);
                if clear(q) {
                    c.at(q).flat.paint(bike_tint, Surface::Asphalt, wear);
                    stripe(c, q, u, 1.52, lane_w, PAINT_Y * 0.6);
                }
                s += 1.5;
            }
            lines.push((side * (edge - cycle), 1.0, 1.0, 0.14, white));
        }
        if depth > 0.0 && cycle > 0.0 { lines.push((side * edge, 1.0, 1.0, 0.08, white)); }
        let mut s = 10.0;
        while cycle > 0.0 && s < total {
            let (p, u) = w.at(s);
            let q = MapVec2::new(p.x - u.y * side * (edge - cycle * 0.5), p.y + u.x * side * (edge - cycle * 0.5));
            if [-1.0, 0.0, 1.0, 1.8].iter().all(|d| clear(MapVec2::new(q.x + u.x * d, q.y + u.y * d))) {
                let g = &mut c.at(q).flat;
                road_paint(g, white, bike_tint, wear);
                cycle_symbol(g, q, u);
            }
            s += 18.0;
        }
    }
    for (off, dash, period, wid, colour) in lines {
        let mut s = 0.0;
        while s + dash <= total {
            let (p, u) = w.at(s + dash * 0.5);
            let q = MapVec2::new(p.x - u.y * off, p.y + u.x * off);
            if clear(q) {
                road_paint(&mut c.at(q).flat, colour, road_col, wear);
                stripe(c, q, u, dash, wid, PAINT_Y);
            }
            s += period;
        }
    }
}

fn crossings(c: &mut Chunks, map: &MapData) {
    let white = candy(228, 226, 220);
    let usual = CrossingMarkings::Zebra;
    let default_road = vernacular::streets(map).road.1;
    for x in &map.crossings {
        let n = MapVec2::new(-x.along.y, x.along.x);
        let (road_col, wear) = map.roads.iter()
            .min_by(|a, b| sim::map::dist_to_way(x.at, a).total_cmp(&sim::map::dist_to_way(x.at, b)))
            .map_or((default_road, 0.35), |w| (vernacular::road(w, map).1, surface::road_wear(w)));
        if x.island {
            let g = &mut c.at(x.at).solid;
            let yaw = x.along.y.atan2(x.along.x);
            g.paint(tone(&look::CONCRETE, 1.0), Surface::Concrete, 0.0);
            g.cuboid(to_bevy(x.at, 0.06), Vec3::new(1.3, 0.14, (x.width * 0.44).clamp(1.4, 2.8)), yaw);
        }
        if x.tactile {
            let tactile_col = candy(198, 174, 140);
            for side in [-1.0f32, 1.0] {
                let m = MapVec2::new(x.at.x + n.x * side * (x.width * 0.5 + 0.35), x.at.y + n.y * side * (x.width * 0.5 + 0.35));
                c.at(m).flat.paint(tactile_col, Surface::Tiles, 0.0);
                stripe(c, m, x.along, 1.8, 0.55, PAINT_Y);
            }
        }
        let Some(marks) = x.marks.or_else(|| x.signals.then_some(CrossingMarkings::Lines)) else { continue };
        let marks = if marks == CrossingMarkings::Marked { usual } else { marks };
        let mut paint = |s: f32, off: f32, len: f32, wid: f32| {
            let m = MapVec2::new(x.at.x + x.along.x * s + n.x * off, x.at.y + x.along.y * s + n.y * off);
            road_paint(&mut c.at(m).flat, white, road_col, wear);
            stripe(c, m, x.along, len, wid, PAINT_Y);
        };
        let half = (x.width * 0.5 - 0.35).max(0.6);
        if matches!(marks, CrossingMarkings::Lines | CrossingMarkings::Ladder) { for s in [-1.5f32, 1.5] { paint(s, 0.0, 0.3, half * 2.0); } }
        let (bar, period, long) = match marks { CrossingMarkings::Zebra => (0.5, 1.0, 2.6), CrossingMarkings::Ladder => (0.35, 0.9, 2.6), CrossingMarkings::Dots => (0.12, 0.5, 0.12), _ => continue };
        let mut off = -half + bar * 0.5;
        while off <= half - bar * 0.5 {
            if marks == CrossingMarkings::Dots { for s in [-1.3f32, 1.3] { paint(s, off, long, bar); } } else { paint(0.0, off, long, bar); }
            off += period;
        }
    }
}

fn shore(c: &mut Chunks, shore: &[MapVec2]) {
    let l = c.at(sim::map::centroid(shore));
    use flora::plant::{clump, Plant};
    let leaves = foliage().0.max(0.5);
    for i in 0..shore.len() {
        let (a, b) = (shore[i], shore[(i + 1) % shore.len()]);
        let n = ((b.x - a.x).hypot(b.y - a.y) / 0.38) as usize;
        for k in 0..n {
            let h = vary(a.x + k as f32, a.y, 211 + i as u32);
            let p = lerp(a, b, (k as f32 + unit(h)) / n as f32);
            let q = MapVec2::new(p.x + unit(h >> 8) * 1.1 - 0.5, p.y + unit(h >> 14) * 1.1 - 0.5);
            let stand = unit(vary((p.x / 3.0).floor(), (p.y / 3.0).floor(), 9));
            match h >> 5 & 7 {
                0..=4 if stand > 0.42 => clump(&mut l.leaf, Plant::Reed, to_bevy(q, 0.0), (0.7 + unit(h >> 17)) * leaves, 1, h),
                5 => clump(&mut l.leaf, Plant::Herb, to_bevy(q, 0.0), 0.3 * leaves, 0, h),
                6 => {
                    let r = 0.06 + 0.12 * unit(h >> 18);
                    l.flat.paint(shade(tone(&look::CONCRETE, 1.0), 0.45 + 0.25 * unit(h >> 20)), Surface::Stone, 0.6);
                    l.flat.blob_smooth(to_bevy(q, r * 0.3), Vec3::new(r * 1.3, r * 0.7, r), 5, 7);
                }
                _ => {}
            }
        }
    }
}

fn ground_cover(c: &mut Chunks, map: &MapData) {
    use flora::plant::{clump, Plant};
    let leaves = foliage().0.max(0.3);
    if leaves > 0.7 {
        for a in map.areas.iter().filter(|a| matches!(a.kind, AreaKind::Park | AreaKind::Yard | AreaKind::Grass) && a.polygon.len() > 2) {
            let (lo, hi) = sim::map::bbox(&a.polygon);
            for k in 0..(((hi.x - lo.x) * (hi.y - lo.y) * 0.035) as usize).min(2500) {
                let h = vary(lo.x + k as f32 * 1.7, hi.y - k as f32, 307);
                let p = MapVec2::new(lo.x + unit(h) * (hi.x - lo.x), lo.y + unit(h >> 11) * (hi.y - lo.y));
                let lush = unit(vary((p.x / 7.0).floor(), (p.y / 7.0).floor(), 5));
                if lush < 0.45 || !point_in_polygon(p, &a.polygon) || map.is_blocked(p) || !map.footing(p).cover.soft() {
                    continue;
                }
                let kind = if h >> 7 & 3 == 0 { Plant::Herb } else { Plant::Daisy };
                clump(&mut c.at(p).leaf, kind, to_bevy(p, 0.0), 0.07 + 0.08 * unit(h >> 5), [0, 3, 0, 6][(h >> 9 & 3) as usize], h);
            }
        }
    }
    let shed = foliage().1.max(1.0 - foliage().0);
    let lying = |p: MapVec2| { let g = map.footing(p); to_bevy(p, g.lift + if g.cover.soft() { 0.03 } else { 0.0 } + map.terrain_height(p) - map.ground_height(p)) };
    for t in map.trees.iter().filter(|_| shed > 0.2) {
        let pos = map.props[t.prop as usize].pos;
        let look = flora::tree::tree_look(Some(t), flora::tree::home(map), vary(pos.x, pos.y, 5) >> 3);
        let count = if flora::tree::evergreen(Some(t), look) { 0.0 } else { (t.crown_radius_m.powi(2) * 30.0).min(700.0) };
        for i in 0..(count * shed) as u32 {
            let v = vary(pos.x + i as f32 * 0.7, pos.y, 401);
            let (a, d) = (unit(v) * 6.28, unit(v >> 10).sqrt() * t.crown_radius_m * 1.15);
            let p = MapVec2::new(pos.x + a.cos() * d, pos.y + a.sin() * d);
            if !map.is_blocked(p) {
                flora::plant::fallen(&mut c.at(p).leaf, lying(p), look.litter(v >> 7), v);
            }
        }
    }
    for w in map.roads.iter().chain(&map.alleys).filter(|w| !w.is_bridge()) {
        for (wi, s) in w.points.windows(2).enumerate() {
            let (dx, dy) = (s[1].x - s[0].x, s[1].y - s[0].y);
            let len = dx.hypot(dy).max(0.01);
            for k in 0..(len * (2.6 + 18.0 * shed)) as u32 {
                let h = vary(s[0].x + k as f32 * 1.3, s[0].y, 503 + wi as u32);
                let (t, side) = (unit(h >> 3), if h & 1 == 0 { 1.0 } else { -1.0 });
                let drift = unit(vary(((s[0].x + dx * t) / 6.0).floor(), ((s[0].y + dy * t) / 6.0).floor(), 61));
                let weed = h >> 13 & 7 == 0 && (k as f32) < len * 2.6;
                let off = side * (w.width * 0.5 + if weed { -0.04 } else { -0.5 * unit(h >> 16).powi(2) - 0.04 });
                let p = MapVec2::new(s[0].x + dx * t - dy / len * off, s[0].y + dy * t + dx / len * off);
                if drift < 0.35 || !weed && shed < 0.2 && h >> 20 & 7 != 0 || weed && (map.kerb_edge(p) < -0.35 || map.areas.iter().any(|a| (a.kind.street() || matches!(a.kind, AreaKind::CarPark | AreaKind::Forecourt | AreaKind::Apron)) && a.contains(p))) || map.roads.iter().any(|o| !std::ptr::eq(o, w) && sim::map::dist_to_way(p, o) < o.width * 0.5 + 0.2) {
                    continue;
                }
                let leaf = &mut c.at(p).leaf;
                if weed {
                    clump(leaf, Plant::Herb, lying(p), 0.05 + 0.08 * unit(h >> 19), 0, h);
                } else if map.trees.iter().any(|t| { let q = map.props[t.prop as usize].pos; (q.x - p.x).hypot(q.y - p.y) < 18.0 }) {
                    flora::plant::fallen(leaf, lying(p), TreeLook::Maple.litter(h >> 7), h);
                }
            }
        }
    }
    for b in &map.buildings {
        let n = b.footprint.len();
        let sign = signed_area(&b.footprint).signum();
        for i in 0..n {
            let (a, e) = (b.footprint[i], b.footprint[(i + 1) % n]);
            let (dx, dy) = (e.x - a.x, e.y - a.y);
            let len = dx.hypot(dy).max(0.01);
            for k in 0..(len * 2.2) as u32 {
                let h = vary(a.x + k as f32, a.y, 607 + i as u32);
                let t = unit(h >> 3);
                let o = 0.06 + 0.12 * unit(h >> 12);
                let p = MapVec2::new(a.x + dx * t + dy / len * sign * o, a.y + dy * t - dx / len * sign * o);
                if unit(vary((p.x / 2.5).floor(), (p.y / 2.5).floor(), 71)) < 0.45 || map.is_blocked(p) || !map.footing(p).cover.soft() || map.yard_objects.iter().any(|y| matches!(y.kind, sim::map::YardKind::Porch | sim::map::YardKind::Deck) && point_in_polygon(p, &y.outline)) {
                    continue;
                }
                clump(&mut c.at(p).leaf, if h >> 6 & 3 == 0 { Plant::Fern } else { Plant::Herb }, to_bevy(p, 0.02), 0.08 + 0.16 * unit(h >> 17), 0, h);
            }
        }
    }
    for (ai, a) in map.areas.iter().enumerate().filter(|(_, a)| matches!(a.kind, AreaKind::Field | AreaKind::Wood | AreaKind::Shrubs | AreaKind::Planting | AreaKind::Wetland) && a.polygon.len() > 2) {
        let (lo, hi) = sim::map::bbox(&a.polygon);
        let density = match a.kind { AreaKind::Wetland => 0.8, AreaKind::Shrubs => 0.7, _ => 0.35 };
        let n = (((hi.x - lo.x) * (hi.y - lo.y) * density) as usize).min(4000);
        for k in 0..n {
            let h = vary(lo.x + k as f32 * 3.7, lo.y + ai as f32, 101 + k as u32);
            let p = MapVec2::new(lo.x + unit(h) * (hi.x - lo.x), lo.y + unit(h >> 11) * (hi.y - lo.y));
            if !a.contains(p) || map.is_blocked(p) || !matches!(map.footing(p).cover, Cover::Field | Cover::Wood | Cover::Planting | Cover::Wetland) {
                continue;
            }
            let kind = match (a.kind, h >> 7 & 7) {
                (AreaKind::Wood, 0..=2) => Plant::Fern,
                (AreaKind::Wood, 3..=5) => Plant::Ivy,
                (AreaKind::Wood, _) => Plant::Herb,
                (AreaKind::Shrubs, 0..=4) => Plant::Fern,
                (AreaKind::Shrubs, _) => Plant::Lavender,
                (AreaKind::Planting, 0..=3) => Plant::Lavender,
                (AreaKind::Planting, _) => Plant::Herb,
                (AreaKind::Wetland, 0..=5) => Plant::Reed,
                (AreaKind::Wetland, _) => Plant::Herb,
                (_, 0) => Plant::Daisy,
                (_, 1) => Plant::Herb,
                _ => Plant::Reed,
            };
            let scale = match a.kind { AreaKind::Wetland => 0.55 + unit(h >> 5) * 0.5, AreaKind::Shrubs => 0.45 + unit(h >> 5) * 0.4, _ => 0.25 + unit(h >> 5) * 0.35 };
            clump(&mut c.at(p).leaf, kind, to_bevy(p, 0.0), scale * leaves, (h >> 9) as u8 % 5, h);
        }
    }
}

fn bridge_deck(chunks: &mut Chunks, w: &sim::map::Way, map: &MapData) {
    let total = w.along_to(w.points.len() - 1);
    if total < 0.2 {
        return;
    }
    let half = w.width * 0.5;
    let rail = matches!(w.class, Some(StreetClass::Railway | StreetClass::Tram));
    let major = matches!(w.class, Some(StreetClass::Motorway | StreetClass::Arterial | StreetClass::Collector));
    let has_center = !rail && w.oneway != Some(true) && (w.center_marking == Some(true) || (w.center_marking.is_none() && (major || (!w.service && w.width >= 6.8))));
    let road_bridge = !rail && w.width >= 4.2;
    let thick = (0.55 + w.width * 0.03).clamp(0.55, 0.95);
    let (surface, colour) = if rail { (Surface::Gravel, candy(128, 122, 114)) } else { vernacular::road(w, map) };
    let wear = surface::road_wear(w);
    let mut along = 0.0;
    let mut next_pier = 8.0;
    for end_s in [0.0f32, total] {
        let (p, u) = w.at(end_s);
        let h = map.bridge_height(w, end_s);
        let base = map.ground_height(p);
        if h - base > 0.25 {
            let yaw = u.y.atan2(u.x);
            let l = chunks.at(p);
            let h_wall = (h - thick + 0.12) - (base - 1.5);
            l.solid.paint(tone(&look::CONCRETE, 0.78), Surface::Concrete, 0.0);
            l.solid.cuboid(to_bevy(p, (base - 1.5) + h_wall * 0.5), Vec3::new(1.5, h_wall, w.width + 0.9), yaw);
            let wing_dir = if end_s < 0.1 { -1.0 } else { 1.0 };
            for sgn in [-1.0f32, 1.0] {
                let wp = MapVec2::new(p.x + u.x * wing_dir * 0.9 - u.y * sgn * (half + 0.35), p.y + u.y * wing_dir * 0.9 + u.x * sgn * (half + 0.35));
                l.solid.cuboid(to_bevy(wp, (base - 1.5) + h_wall * 0.45), Vec3::new(1.2, h_wall * 0.9, 0.36), yaw);
            }
        }
    }
    for seg in w.points.windows(2) {
        let (a, b) = (seg[0], seg[1]);
        let len = (b.x - a.x).hypot(b.y - a.y);
        if len < 1e-3 {
            continue;
        }
        let (ux, uy) = ((b.x - a.x) / len, (b.y - a.y) / len);
        let yaw = uy.atan2(ux);
        let (nx, ny) = (-uy * half, ux * half);
        let k = (len / 1.0).ceil().max(1.0) as usize;
        for i in 0..k {
            let (s0, s1) = (len * i as f32 / k as f32, len * (i + 1) as f32 / k as f32);
            let (p0, p1) = (MapVec2::new(a.x + ux * s0, a.y + uy * s0), MapVec2::new(a.x + ux * s1, a.y + uy * s1));
            let (h0, h1) = (map.bridge_height(w, along + s0), map.bridge_height(w, along + s1));
            let pm = lerp(p0, p1, 0.5);
            let hm = (h0 + h1) * 0.5;
            let seg_len = s1 - s0;
            let l = chunks.at(pm);
            let side = |p: MapVec2, sgn: f32| MapVec2::new(p.x + nx * sgn, p.y + ny * sgn);
            l.solid.paint(colour, surface, surface::along(ux, uy));
            l.solid.quad(to_bevy(side(p0, 1.0), h0), to_bevy(side(p1, 1.0), h1), to_bevy(side(p1, -1.0), h1), to_bevy(side(p0, -1.0), h0), Vec3::Y);
            if has_center && (along + s0).rem_euclid(6.0) < 3.0 {
                let lw = 0.08;
                let ln = MapVec2::new(-uy * lw, ux * lw);
                road_paint(&mut l.solid, candy(228, 226, 220), colour, wear);
                l.solid.quad(to_bevy(p0 + ln, h0 + 0.018), to_bevy(p1 + ln, h1 + 0.018), to_bevy(p1 - ln, h1 + 0.018), to_bevy(p0 - ln, h0 + 0.018), Vec3::Y);
            }
            if rail {
                l.solid.paint(tone(&look::CONCRETE, 0.8), Surface::Concrete, 0.0);
                l.solid.cuboid(to_bevy(pm, hm + 0.05), Vec3::new(0.24, 0.1, 2.45), yaw);
                for d in [-0.72f32, 0.72] {
                    let r = MapVec2::new(pm.x - uy * d, pm.y + ux * d);
                    l.solid.paint(candy(168, 172, 176), Surface::Metal, 0.15);
                    l.solid.cuboid(to_bevy(r, hm + 0.15), Vec3::new(seg_len + 0.02, 0.12, 0.07), yaw);
                }
            }
            l.solid.paint(tone(&look::CONCRETE, 0.72), Surface::Concrete, 0.0);
            l.solid.quad(to_bevy(side(p0, -1.0), h0 - thick), to_bevy(side(p1, -1.0), h1 - thick), to_bevy(side(p1, 1.0), h1 - thick), to_bevy(side(p0, 1.0), h0 - thick), Vec3::NEG_Y);
            for sgn in [1.0f32, -1.0] {
                let out = Vec3::new(nx * sgn, 0.0, -ny * sgn);
                l.solid.paint(tone(&look::CONCRETE, 0.84), Surface::Concrete, 0.0);
                l.solid.quad(to_bevy(side(p0, sgn), h0 - thick), to_bevy(side(p1, sgn), h1 - thick), to_bevy(side(p1, sgn), h1 + 0.14), to_bevy(side(p0, sgn), h0 + 0.14), out);
                let kerb_p = MapVec2::new(pm.x - uy * sgn * (half - 0.14), pm.y + ux * sgn * (half - 0.14));
                l.solid.cuboid(to_bevy(kerb_p, hm + 0.1), Vec3::new(seg_len + 0.02, 0.2, 0.3), yaw);
                if road_bridge {
                    let par_p = MapVec2::new(pm.x - uy * sgn * (half + 0.02), pm.y + ux * sgn * (half + 0.02));
                    l.solid.paint(tone(&look::CONCRETE, 0.88), Surface::Concrete, 0.0);
                    l.solid.cuboid(to_bevy(par_p, hm + 0.44), Vec3::new(seg_len + 0.02, 0.88, 0.24), yaw);
                    l.solid.paint(tone(&look::CONCRETE, 0.96), Surface::Concrete, 0.0);
                    l.solid.cuboid(to_bevy(par_p, hm + 0.9), Vec3::new(seg_len + 0.02, 0.08, 0.3), yaw);
                } else {
                    l.solid.paint(candy(146, 152, 156), Surface::Galvanised, 0.0);
                    for y in [0.55, 1.05] {
                        let from = to_bevy(side(p0, sgn), h0 + y);
                        let delta = to_bevy(side(p1, sgn), h1 + y) - from;
                        l.solid.taper(from, delta.normalize_or_zero(), delta.length(), 0.035, 0.035, 6);
                    }
                    l.solid.cuboid(to_bevy(side(p0, sgn), h0 + 0.55), Vec3::new(0.06, 1.1, 0.06), yaw);
                }
            }
            while along + s1 >= next_pier {
                let t = next_pier - along;
                let c = MapVec2::new(a.x + ux * t, a.y + uy * t);
                let h = map.bridge_height(w, next_pier);
                let base = map.ground_height(c);
                if h - base > 0.8 && !map.underpass_footprint(c) {
                    let cap_y = h - thick;
                    let col_h = (cap_y + 0.05) - (base - 1.5);
                    l.solid.paint(tone(&look::CONCRETE, 0.74), Surface::Concrete, 0.0);
                    if w.width >= 5.0 {
                        let span = (w.width * 0.72).max(2.4);
                        l.solid.cuboid(to_bevy(c, cap_y - 0.32), Vec3::new(0.9, 0.7, span + 0.6), yaw);
                        for sgn in [-1.0f32, 1.0] {
                            let cp = MapVec2::new(c.x - uy * sgn * span * 0.38, c.y + ux * sgn * span * 0.38);
                            l.solid.cuboid(to_bevy(cp, (base - 1.5) + col_h * 0.5), Vec3::new(0.75, col_h, 0.75), yaw);
                        }
                    } else {
                        l.solid.cuboid(to_bevy(c, (base - 1.5) + col_h * 0.5), Vec3::new(0.75, col_h, 0.75), yaw);
                    }
                }
                next_pier += 12.0;
            }
        }
        along += len;
    }
}
