use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write as _;
use std::process::ExitCode;
use std::sync::Arc;

use bevy::prelude::{Quat, Transform, Vec3};
use sim::map::{FenceMaterial, MapData, PropKind, Vec2 as MapVec2, YardKind};
use sim::motion::{AgeStage, Driver, Individual, Input, Mode, Traits, Vec3 as Pt, World3D, TICK};

use crate::drive::{standing_town, town_cars, town_people};
use crate::engine::gait::Skeleton;
use crate::geom::to_bevy;
use crate::models::Build;
use crate::surface::Surface;
use crate::world_mesh::{self, Owner};

const CELL: f32 = 1.0;
const DEEP_M: f32 = 0.03;
const SINK_M: f32 = 0.08;
const SPECIES: [&str; 3] = ["brown_rat", "raccoon", "eurasian_badger"];
const DIRECTIONS: usize = 8;
const PER_CATEGORY: usize = 24;
const THREADS: usize = 10;

type Tri = [Vec3; 3];
type Cells = HashMap<(i32, i32), Vec<u32>>;

fn flat(p: Vec3) -> MapVec2 {
    MapVec2::new(p.x, -p.z)
}

fn add(a: MapVec2, d: MapVec2, k: f32) -> MapVec2 {
    MapVec2::new(a.x + d.x * k, a.y + d.y * k)
}

fn len(v: MapVec2) -> f32 {
    v.x.hypot(v.y)
}

fn dir(a: f32) -> MapVec2 {
    MapVec2::new(a.cos(), a.sin())
}

fn wrap(a: f32) -> f32 {
    (a + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI
}

fn clip(t: &Tri, lo: f32, hi: f32, out: &mut Vec<Vec3>) {
    let side = |from: &[Vec3], to: &mut Vec<Vec3>, over: &dyn Fn(Vec3) -> f32| {
        for i in 0..from.len() {
            let (p, q) = (from[i], from[(i + 1) % from.len()]);
            let (dp, dq) = (over(p), over(q));
            if dp >= 0.0 {
                to.push(p);
            }
            if (dp >= 0.0) != (dq >= 0.0) {
                to.push(p + (q - p) * (dp / (dp - dq)));
            }
        }
    };
    out.clear();
    let mut a = Vec::with_capacity(6);
    side(t, &mut a, &|p| p.y - lo);
    side(&a, out, &|p| hi - p.y);
}

fn poly_d(p: MapVec2, poly: &[Vec3]) -> f32 {
    let n = poly.len();
    let (mut pos, mut neg, mut area, mut d) = (false, false, 0.0f32, f32::MAX);
    for i in 0..n {
        let (a, b) = (flat(poly[i]), flat(poly[(i + 1) % n]));
        let c = (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x);
        pos |= c > 1e-9;
        neg |= c < -1e-9;
        area += a.x * b.y - b.x * a.y;
        d = d.min(sim::map::dist_seg(p, a, b));
    }
    if n > 2 && area.abs() > 1e-5 && !(pos && neg) { 0.0 } else { d }
}

struct Station {
    ahead: f32,
    lo: f32,
    hi: f32,
    r: f32,
}

struct Volume {
    stations: Vec<Station>,
    top: f32,
    mid: f32,
}

impl Volume {
    fn of(sk: &Skeleton) -> Volume {
        let mut stations: Vec<Station> = sk.trunk.iter().map(|[z, y, rx, ry]| Station { ahead: -z, lo: y - ry, hi: y + ry, r: *rx }).collect();
        let skull = 0.3 * (sk.nose - sk.head).length();
        for k in 0..3 {
            let p = sk.head.lerp(sk.nose, k as f32 * 0.42);
            stations.push(Station { ahead: -p.z, lo: p.y - skull, hi: p.y + skull, r: skull });
        }
        let (a, b) = (stations.iter().map(|s| s.lo).fold(f32::MAX, f32::min), stations.iter().map(|s| s.hi).fold(0.0, f32::max));
        Volume { stations, top: b, mid: (a + b) * 0.5 }
    }

    fn posed(&self, b: &sim::motion::Body) -> Volume {
        let (shape, fit) = (&b.shape, b.fit());
        let (k, tall) = if b.tight { (shape.slim / shape.r, shape.crouch / self.top) } else { (1.0, 1.0) };
        let (tip, tail) = ((fit.ahead + fit.r) / shape.front, (fit.behind + fit.r) / shape.back);
        Volume { stations: self.stations.iter().map(|s| Station { ahead: s.ahead * if s.ahead > 0.0 { tip } else { tail }, lo: s.lo * tall, hi: s.hi * tall, r: s.r * k }).collect(), top: self.top * tall, mid: self.mid * tall }
    }
}

struct Soup {
    tris: Vec<Tri>,
    cells: Cells,
}

fn cell(p: MapVec2) -> (i32, i32) {
    ((p.x / CELL).floor() as i32, (p.y / CELL).floor() as i32)
}

impl Soup {
    fn new() -> Soup {
        Soup { tris: Vec::new(), cells: HashMap::new() }
    }

    fn push(&mut self, t: Tri) {
        let (mut lo, mut hi) = (flat(t[0]), flat(t[0]));
        for v in &t[1..] {
            let p = flat(*v);
            lo = MapVec2::new(lo.x.min(p.x), lo.y.min(p.y));
            hi = MapVec2::new(hi.x.max(p.x), hi.y.max(p.y));
        }
        let (lo, hi) = (cell(lo), cell(hi));
        for y in lo.1..=hi.1 {
            for x in lo.0..=hi.0 {
                self.cells.entry((x, y)).or_default().push(self.tris.len() as u32);
            }
        }
        self.tris.push(t);
    }

    fn near(&self, p: MapVec2, r: f32) -> Vec<u32> {
        let (lo, hi) = (cell(MapVec2::new(p.x - r, p.y - r)), cell(MapVec2::new(p.x + r, p.y + r)));
        let mut out: Vec<u32> = (lo.1..=hi.1).flat_map(|y| (lo.0..=hi.0).map(move |x| (x, y))).filter_map(|c| self.cells.get(&c)).flatten().copied().collect();
        out.sort_unstable();
        out.dedup();
        out
    }

    fn height(&self, p: MapVec2, top: f32) -> Option<f32> {
        let at = |i: &u32| {
            let t = &self.tris[*i as usize];
            let (a, b, c) = (flat(t[0]), flat(t[1]), flat(t[2]));
            let det = (b.y - c.y) * (a.x - c.x) + (c.x - b.x) * (a.y - c.y);
            let u = ((b.y - c.y) * (p.x - c.x) + (c.x - b.x) * (p.y - c.y)) / det;
            let v = ((c.y - a.y) * (p.x - c.x) + (a.x - c.x) * (p.y - c.y)) / det;
            (det.abs() > 1e-7 && u >= -1e-3 && v >= -1e-3 && u + v <= 1.001).then(|| t[0].y * u + t[1].y * v + t[2].y * (1.0 - u - v))
        };
        self.cells.get(&cell(p))?.iter().filter_map(at).filter(|y| *y <= top).max_by(f32::total_cmp)
    }
}

struct Drawn {
    owners: Vec<(Owner, &'static str)>,
    ways: HashMap<usize, Vec<(MapVec2, MapVec2)>>,
    of: Vec<u32>,
    solid: Soup,
    floor: Soup,
    earth: Soup,
}

fn category(map: &MapData, o: Owner) -> &'static str {
    match o {
        Owner::Ways => "way",
        Owner::Bridges => "bridge",
        Owner::Drains => "drain",
        Owner::Yard(i) => match map.yard_objects[i].kind {
            YardKind::Pool | YardKind::HotTub | YardKind::Pond | YardKind::Puddle => "pool, hot tub",
            YardKind::Patio | YardKind::Driveway | YardKind::GardenBed => "paving, bed",
            YardKind::Deck | YardKind::Porch | YardKind::Balcony | YardKind::LoadingDock => "deck, porch",
            YardKind::Steps | YardKind::ExteriorStairs | YardKind::FireEscape => "steps",
            YardKind::RaisedBed => "raised bed",
            YardKind::Trampoline | YardKind::PlaySet => "play equipment",
            YardKind::Woodpile => "woodpile",
            YardKind::Car => "vehicle",
            YardKind::Greenhouse => "greenhouse",
            YardKind::Shrub | YardKind::Bramble => "shrub",
            YardKind::Bay => "bay window",
            YardKind::Canopy | YardKind::Pergola | YardKind::Trellis => "canopy",
        },
        Owner::Thing(_) => "household thing",
        Owner::Building(_) => "building",
        Owner::Fence(i) => match map.fences[i].material {
            FenceMaterial::Hedge => "hedge",
            FenceMaterial::Brick | FenceMaterial::Stone => "garden wall",
            _ => "fence",
        },
        Owner::Pipe(_) => "drainpipe",
        Owner::Prop(i) => match map.props[i].kind {
            PropKind::Tree => "tree",
            PropKind::Bin | PropKind::Dumpster | PropKind::Compost => "bin",
            PropKind::Bench => "bench",
            _ => "street furniture",
        },
        Owner::Car(_) => "vehicle",
        Owner::Person(_) => "person",
    }
}

fn bed_top(map: &MapData, o: Owner) -> f32 {
    match o {
        Owner::Yard(i) => map.yard_base(&map.yard_objects[i].outline) + map.yard_objects[i].height_m,
        _ => f32::MAX,
    }
}

fn openings(map: &MapData) -> HashMap<usize, Vec<(MapVec2, MapVec2)>> {
    let mut out: HashMap<usize, Vec<(MapVec2, MapVec2)>> = HashMap::new();
    for o in &map.openings {
        let mut s = 0.0;
        for w in map.fences[o.fence as usize].points.windows(2) {
            let l = len(MapVec2::new(w[1].x - w[0].x, w[1].y - w[0].y)).max(1e-3);
            let at = |k: f32| add(w[0], MapVec2::new((w[1].x - w[0].x) / l, (w[1].y - w[0].y) / l), (k - s).clamp(0.0, l));
            if o.s1 > s && o.s0 < s + l {
                out.entry(o.fence as usize).or_default().push((at(o.s0), at(o.s1)));
            }
            s += l;
        }
    }
    out
}

fn mesh_tris(m: &bevy::mesh::Mesh, at: &Transform) -> Vec<Tri> {
    use bevy::mesh::{Mesh, VertexAttributeValues};
    let Some(VertexAttributeValues::Float32x3(pos)) = m.attribute(Mesh::ATTRIBUTE_POSITION) else { return Vec::new() };
    let idx: Vec<usize> = m.indices().map_or(Vec::new(), |i| i.iter().collect());
    idx.chunks_exact(3).map(|t| [0, 1, 2].map(|k| at.transform_point(Vec3::from(pos[t[k]])))).collect()
}

impl Drawn {
    fn own(&mut self, o: Owner, cat: &'static str) -> u32 {
        self.owners.push((o, cat));
        self.owners.len() as u32 - 1
    }

    fn stand(&mut self, t: Tri) {
        if (t[1] - t[0]).cross(t[2] - t[0]).y > 0.0 {
            self.floor.push(t);
        }
    }

    fn solid(&mut self, t: Tri, owner: u32) {
        self.solid.push(t);
        self.of.push(owner);
    }

    fn build(map: &MapData, plan: Option<&sim::humans::TownPlan>) -> Drawn {
        let mut d = Drawn { owners: Vec::new(), ways: openings(map), of: Vec::new(), solid: Soup::new(), floor: Soup::new(), earth: Soup::new() };
        let world = world_mesh::build_observed(map, &mut |owner, drawn| {
            let cat = category(map, owner);
            let id = d.own(owner, cat);
            for stand in drawn.stands() {
                let mut g = crate::flora::leaves::LeafGeo::default();
                if matches!(cat, "shrub" | "hedge") {
                    g.append(&crate::flora::tree::model(stand.key).near, &stand.pose(Vec3::ZERO));
                }
                crate::flora::plant::trunk(&mut g, stand, Vec3::ZERO, 6);
                g.tris_since(0, false).for_each(|t| d.solid(t, id));
            }
            for (t, s) in drawn.tris() {
                d.stand(t);
                if cat == "way" {
                    d.earth.push(t);
                } else if cat != "paving, bed" && !(cat == "tree" && s == Surface::Foliage as u8) && !(cat == "raised bed" && t.iter().all(|v| v.y > bed_top(map, owner) - 0.06)) {
                    d.solid(t, id);
                }
            }
        });
        for (t, _) in world.ground.tris_since(0) {
            d.floor.push(t);
            d.earth.push(t);
        }
        let Some(plan) = plan else { return d };
        for (i, c) in town_cars(map, plan) {
            let parked = crate::car::Parked::new(map, c.parking.pos(), c.parking.heading(), c.length_m, c.width_m, c.look);
            let id = d.own(Owner::Car(i), "vehicle");
            for t in parked.tris() {
                d.solid(t, id);
                d.stand(t);
            }
        }
        for (i, t) in plan.things.iter().enumerate() {
            let id = d.own(Owner::Thing(i), "household thing");
            let mut g = crate::geom::Geo::default();
            g.append_transformed(&crate::furnishings::mesh(t, t.seeds, 0.0, false).0, &crate::furnishings::transform(t, map, false));
            for (t, _) in g.tris_since(0) {
                d.solid(t, id);
                d.stand(t);
            }
        }
        for (i, r) in town_people(map, plan) {
            let id = crate::people::model_id(r.look, r.age, r.height_m);
            let Some(m) = crate::engine::source::bake_by_spawning(&crate::engine::source::ProceduralSource, &id) else { continue };
            let at = Transform::from_translation(to_bevy(r.start_pos, map.walking_height(r.start_pos))).with_rotation(Quat::from_rotation_y((-r.start_facing.x).atan2(r.start_facing.y)));
            let id = d.own(Owner::Person(i), "person");
            for t in mesh_tris(&m, &at) {
                d.solid(t, id);
            }
        }
        d
    }

    fn crosses(&self, a: Vec3, b: Vec3) -> Option<u32> {
        let d = b - a;
        self.solid.near(flat((a + b) * 0.5), flat(d).x.hypot(d.z) * 0.5 + 0.05).into_iter().find_map(|i| {
            let t = &self.solid.tris[i as usize];
            let (e1, e2) = (t[1] - t[0], t[2] - t[0]);
            let h = d.cross(e2);
            let det = e1.dot(h);
            let s = a - t[0];
            let u = s.dot(h) / det;
            let q = s.cross(e1);
            let v = d.dot(q) / det;
            let k = e2.dot(q) / det;
            (det.abs() > 1e-9 && u >= 0.0 && v >= 0.0 && u + v <= 1.0 && (0.0..=1.0).contains(&k)).then(|| self.of[i as usize])
        })
    }

    fn depths(&self, v: &Volume, pos: Pt, heading: f32, stride: f32, reach: f32, out: &mut Vec<(u32, f32)>) {
        out.clear();
        let f = dir(heading);
        let tilt = |s: f32| {
            let give = s.abs();
            (self.floor.height(add(pos.xy(), f, s), pos.z + give).map_or(0.0, |y| y - pos.z)).clamp(-give, give) / s.abs()
        };
        let (tip, tail) = v.stations.iter().fold((0.1, 0.1), |(a, b): (f32, f32), s| (a.max(s.ahead), b.max(-s.ahead)));
        let (up, down) = (tilt(tip), tilt(-tail));
        let wide = v.stations.iter().map(|s| s.r).fold(0.0, f32::max);
        let side = |k: f32| self.floor.height(add(pos.xy(), dir(heading + std::f32::consts::FRAC_PI_2), k * wide), pos.z + wide).map_or(0.0, |y| (y - pos.z).clamp(-wide, wide));
        let roll = (side(1.0) - side(-1.0)).abs() * 0.5;
        let far = v.stations.iter().map(|s| s.ahead.abs() + s.r).fold(0.0, f32::max) + reach;
        let mut poly = Vec::with_capacity(8);
        for i in self.solid.near(pos.xy(), far) {
            let t = &self.solid.tris[i as usize];
            let (lo, hi) = t.iter().fold((f32::MAX, f32::MIN), |(l, h), p| (l.min(p.y), h.max(p.y)));
            if hi < pos.z + stride - far || lo > pos.z + v.top + far {
                continue;
            }
            for s in &v.stations {
                let base = pos.z + if s.ahead > 0.0 { up * s.ahead } else { -down * s.ahead };
                let (a, b) = ((base + s.lo).max(base.max(pos.z) + stride + roll), base + s.hi);
                if hi <= a || lo >= b {
                    continue;
                }
                clip(t, a, b, &mut poly);
                let d = (s.r - poly_d(add(pos.xy(), f, s.ahead), &poly)).min(hi - a).min(b - lo);
                if d > -reach {
                    let o = self.of[i as usize];
                    match out.iter_mut().find(|e| e.0 == o) {
                        Some(e) => e.1 = e.1.max(d),
                        None => out.push((o, d)),
                    }
                }
            }
        }
    }
}

const FAULTS: [&str; 8] = ["deep", "through", "invisible", "stuck", "off surface", "fell", "jitter", "teleport"];

#[derive(Clone, Default)]
struct Tally {
    tries: u32,
    worst_cm: f32,
    faults: [u32; FAULTS.len()],
}

impl Tally {
    fn merge(&mut self, o: &Tally) {
        self.tries += o.tries;
        self.worst_cm = self.worst_cm.max(o.worst_cm);
        for (a, b) in self.faults.iter_mut().zip(o.faults) {
            *a += b;
        }
    }

    fn row(&self, name: &str) -> String {
        let f: Vec<String> = self.faults.iter().map(|n| n.to_string()).collect();
        format!("{name}\t{}\t{:.1}\t{}\n", self.tries, self.worst_cm, f.join("\t"))
    }
}

struct Run<'a> {
    drawn: &'a Drawn,
    d: Driver,
    v: &'a Volume,
    target: u32,
    log: Vec<(&'static str, u32, String)>,
    deepest: BTreeMap<u32, (f32, String)>,
    flags: BTreeSet<(&'static str, u32)>,
    turns: u32,
    backs: u32,
    last_turn: f32,
    last_move: MapVec2,
    held: u32,
    off: u32,
}

impl Run<'_> {
    fn place(&self) -> String {
        let p = self.d.body.pos;
        let mode = match self.d.body.mode {
            Mode::Ground => "ground",
            Mode::Climbing { .. } => "climb",
            Mode::Airborne { .. } => "air",
            Mode::Recovering { .. } => "recover",
            Mode::Vault { .. } => "vault",
        };
        format!("at {:.2},{:.2},{:.2} heading {:.0}{} {mode}", p.x, p.y, p.z, self.d.body.heading.to_degrees(), if self.d.body.tight { " tight" } else { "" })
    }

    fn flag(&mut self, what: &'static str, owner: u32, why: String) {
        if self.flags.insert((what, owner)) {
            self.log.push((what, owner, format!("{why} {}", self.place())));
        }
    }

    fn lets(&self, o: u32, at: Pt) -> bool {
        let w = &self.d.world;
        match self.drawn.owners[o as usize].0 {
            Owner::Building(bi) => w.interior(bi as u32).is_some_and(|it| w.building_at(at.xy()) == Some(bi as u32) && w.below_roof(bi as u32, at.xy(), at.z) || it.passages.iter().any(|p| p.kind.is_entry() && w.passage_fits(self.d.traits(), p) && sim::map::dist_seg(at.xy(), p.a, p.b) < 0.5 + p.half_width_m && at.z < p.top_z())),
            Owner::Fence(fi) if w.fence(fi as u32).material == FenceMaterial::Hedge => self.drawn.ways.get(&fi).is_some_and(|v| v.iter().any(|(a, b)| sim::map::dist_seg(at.xy(), *a, *b) < 0.8)),
            Owner::Fence(fi) => self.d.body.tight && w.fence(fi as u32).resolved_form() == sim::map::BarrierForm::ChainLink,
            _ => false,
        }
    }

    fn step(&mut self, input: Input) {
        let (from, h0, mode) = (self.d.body.pos, self.d.body.heading, self.d.body.mode);
        self.d.tick(input, TICK);
        let (to, h1) = (self.d.body.pos, self.d.body.heading);
        let v = &self.v.posed(&self.d.body);
        let hung = |m: &Mode| matches!(m, Mode::Climbing { .. } | Mode::Vault { .. });
        let free = !hung(&mode) && !hung(&self.d.body.mode);
        let moved = MapVec2::new(to.x - from.x, to.y - from.y);
        if len(moved) > 0.16 || (to.z - from.z).abs() > 0.2 {
            self.flag("teleport", self.target, format!("{:.2} m, {:.2} up", len(moved), to.z - from.z));
        }
        let stride = self.d.traits().stride_up_m();
        if free {
            let up = from.z.max(to.z) + v.mid;
            if let Some(o) = self.drawn.crosses(to_bevy(from.xy(), up), to_bevy(to.xy(), up)).filter(|o| !self.lets(*o, to)) {
                self.flag("through", o, String::new());
            }
            let mut deep = Vec::new();
            self.drawn.depths(v, to, h1, stride, 0.0, &mut deep);
            deep.retain(|(o, _)| !self.lets(*o, to));
            for (o, depth) in deep {
                if self.deepest.get(&o).is_none_or(|e| depth > e.0) {
                    self.deepest.insert(o, (depth, self.place()));
                }
            }
        }
        let (wet, home) = (self.d.world.wet(self.d.traits(), to.xy()) > 0.0, self.d.world.building_at(to.xy()).is_some());
        if !home && !wet && self.drawn.earth.height(to.xy(), f32::MAX).is_some_and(|y| to.z < y - 0.35) {
            self.flag("fell", self.target, String::new());
        }
        let ground = mode == Mode::Ground && self.d.body.mode == Mode::Ground && self.d.place != sim::motion::Place::Tree;
        if ground && !wet {
            let inside = self.d.world.building_at(to.xy()).is_some_and(|bi| self.d.world.below_roof(bi, to.xy(), to.z));
            let seams = [(0.0, 0.0), (0.03, 0.0), (-0.03, 0.0), (0.0, 0.03), (0.0, -0.03)];
            let over = seams.iter().filter_map(|(x, y)| self.drawn.floor.height(MapVec2::new(to.x + x, to.y + y), to.z + SINK_M)).fold(1.0f32, |o, y| o.min(to.z - y));
            let under = self.drawn.earth.height(to.xy(), to.z + 0.5).map_or(0.0, |y| to.z - y);
            let gap = if over > SINK_M { over } else { under.min(0.0) };
            self.off = if gap.abs() > SINK_M && !(gap < 0.0 && home) && !inside { self.off + 1 } else { 0 };
            if self.off == 8 {
                self.flag("off surface", self.target, format!("{gap:.2} m"));
            }
        } else {
            self.off = 0;
        }
        if self.d.body.mode == Mode::Ground {
            let turn = wrap(h1 - h0);
            self.turns += (turn * self.last_turn < 0.0 && turn.abs() > 0.03 && self.last_turn.abs() > 0.03) as u32;
            self.last_turn = turn;
            let v = MapVec2::new(moved.x / TICK, moved.y / TICK);
            self.backs += (v.x * self.last_move.x + v.y * self.last_move.y < -0.02) as u32;
            self.last_move = v;
        }
        let wish = len(input.dir);
        let slow = len(moved) / TICK < 0.12 * self.d.traits().gait_ms(input.run, input.sneak);
        self.held = if ground && wish > 0.5 && slow && wrap(h1 - h0).abs() < 0.01 { self.held + 1 } else { 0 };
        if self.held == 30 {
            let w = MapVec2::new(input.dir.x / wish, input.dir.y / wish);
            let map = self.d.world.map();
            let mut near = Vec::new();
            let seen = [0.06f32, 0.14, 0.22].iter().any(|k| {
                self.drawn.depths(v, Pt::at(add(to.xy(), w, *k), to.z), h1, 0.05, 0.05, &mut near);
                !near.is_empty()
            });
            let edge = [0.1f32, 0.3, 0.6].iter().any(|k| {
                let p = add(to.xy(), w, *k);
                !map.in_bounds(p) || map.is_blocked(p) || self.drawn.floor.height(p, to.z + 3.0).is_none_or(|y| y > to.z + stride * 0.9 || y < to.z - 0.3)
            });
            if !seen && !edge {
                self.flag("invisible", self.target, format!("wish {:.0}", w.y.atan2(w.x).to_degrees()));
            }
        }
    }

    fn hold(&mut self, d: MapVec2, run: bool, jump_at: Option<u32>, ticks: u32) {
        let (turns, backs) = (self.turns, self.backs);
        for k in 0..ticks {
            self.step(Input { dir: d, run, jump: jump_at == Some(k), ..Input::default() });
        }
        let (t, b) = (self.turns - turns, self.backs - backs);
        if t >= 8 || b >= 8 {
            self.flag("jitter", self.target, format!("{t} turns, {b} reversals"));
        }
    }
}

struct Job {
    target: u32,
    at: MapVec2,
    top: Option<f32>,
}

struct Subject {
    id: &'static str,
    traits: Traits,
    who: Individual,
    volume: Volume,
}

fn subject(id: &'static str) -> Subject {
    let def = crate::models::species_db().get(id).expect("a species");
    let who = Individual { name: id.into(), species: id.into(), age: AgeStage::Adult, bcs: 5, seed: 1, size: Some(1.0) };
    let traits = Traits::derive(def, &who).expect("traits");
    let sk = crate::creature::skeleton(id, Build::of(5, 0.0)).expect("a skeleton").scaled(traits.length_m());
    Subject { id, traits, who, volume: Volume::of(&sk) }
}

struct Stage {
    map: MapData,
    drawn: Drawn,
    world: Arc<World3D>,
    around: Arc<sim::motion::Around>,
    jobs: Vec<Job>,
}

impl Stage {
    fn attempt(&self, s: &Subject, j: &Job, k: usize, run: bool, along: bool, tally: &mut BTreeMap<&'static str, Tally>, found: &mut Vec<String>) {
        let toward = (k as f32 + 0.25) * std::f32::consts::TAU / DIRECTIONS as f32;
        let start = if j.top.is_some() { j.at } else { add(j.at, dir(toward), -(1.1 + s.traits.length_m())) };
        let Ok(mut d) = Driver::with_traits(self.world.clone(), s.who.clone(), s.traits.clone(), start) else { return };
        d.quiet = true;
        d.around = self.around.clone();
        if d.pos() != start || self.world.building_at(start).is_some() && j.top.is_none() {
            return;
        }
        if let Some(z) = j.top {
            let flat = |a: usize| self.drawn.floor.height(add(start, dir(a as f32 * 1.57), 0.4 * s.traits.length_m()), z + 0.1).is_some_and(|y| y > z - 0.1);
            if !(0..4).all(flat) {
                return;
            }
            d.body.pos.z = z;
        }
        d.face_to(toward);
        if d.scene(&s.traits).excess(d.body.pos, toward, d.body.shape.stretched(1.0)) > 0.0 {
            return;
        }
        let aim = toward + if along { 0.6 } else { 0.0 };
        let mut r = Run { drawn: &self.drawn, d, v: &s.volume, target: j.target, log: Vec::new(), deepest: BTreeMap::new(), flags: BTreeSet::new(), turns: 0, backs: 0, last_turn: 0.0, last_move: MapVec2::default(), held: 0, off: 0 };
        let ticks = (180.0 / s.traits.gait_ms(run, false)).clamp(90.0, 300.0) as u32;
        r.hold(dir(aim), run, (along && run).then_some(20), ticks);
        if r.d.body.mode == Mode::Ground && j.top.is_none() {
            let back = r.d.pos();
            let mut freed = 0.0f32;
            for turn in [std::f32::consts::PI, 2.0, -2.0] {
                r.hold(dir(aim + turn), run, None, 75);
                let p = r.d.pos();
                freed = freed.max((p.x - back.x).hypot(p.y - back.y));
            }
            if freed < 0.25 && r.d.body.mode == Mode::Ground {
                r.flag("stuck", j.target, format!("moved {freed:.2} m"));
            }
        }
        let name = |o: u32| self.drawn.owners[o as usize].1;
        tally.entry(name(j.target)).or_default().tries += 1;
        for (o, (depth, at)) in &r.deepest {
            let e = tally.entry(name(*o)).or_default();
            e.worst_cm = e.worst_cm.max(depth * 100.0);
            if *depth > DEEP_M {
                r.log.push(("deep", *o, at.clone()));
            }
        }
        for (what, o, why) in r.log {
            tally.entry(name(o)).or_default().faults[FAULTS.iter().position(|f| *f == what).expect("a fault")] += 1;
            let worst = r.deepest.get(&o).map_or(0.0, |d| d.0) * 100.0;
            found.push(format!("{}\t{what}\t{:?}\t{}\t{}{}\t{worst:.1} cm\tfrom {:.4},{:.4}{} aim {:.2}\t{why}", name(o), self.drawn.owners[o as usize].0, s.id, if run { "run" } else { "walk" }, if along { " along" } else { "" }, start.x, start.y, j.top.map_or(String::new(), |z| format!(",{z:.2}")), aim.to_degrees()));
        }
    }

    fn bench(&self) -> String {
        let mut seed = 7u32;
        let mut next = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as f32 / (1u32 << 24) as f32
        };
        let mut herd: Vec<(Driver, f32)> = Vec::new();
        while herd.len() < 60 {
            let p = MapVec2::new(next() * self.map.width, next() * self.map.height);
            if let Ok(mut d) = Driver::one(self.world.clone(), ["raccoon", "red_fox", "grey_squirrel", "eurasian_badger"][herd.len() % 4], "herd", 1, p) {
                d.quiet = true;
                d.around = self.around.clone();
                herd.push((d, next() * std::f32::consts::TAU));
            }
        }
        let mut spent: Vec<f32> = (0..1200).map(|k| {
            let t0 = std::time::Instant::now();
            for (d, a) in &mut herd {
                *a += if k % 90 == 0 { 1.9 } else { 0.0 };
                d.tick(Input { dir: dir(*a), run: k / 180 % 2 == 0, ..Input::default() }, TICK);
            }
            t0.elapsed().as_secs_f32() * 1000.0
        }).collect();
        spent.sort_by(f32::total_cmp);
        let mean = spent.iter().sum::<f32>() / spent.len() as f32;
        format!("60 animals, one 60 Hz step: mean {mean:.3} ms, p99 {:.3} ms, max {:.3} ms; one body {:.1} us", spent[spent.len() * 99 / 100], spent[spent.len() - 1], mean / 60.0 * 1000.0)
    }
}

fn jobs(drawn: &Drawn, map: &MapData) -> Vec<Job> {
    let mut by: BTreeMap<&'static str, Vec<u32>> = BTreeMap::new();
    for (i, (_, c)) in drawn.owners.iter().enumerate() {
        by.entry(c).or_default().push(i as u32);
    }
    let pick: Vec<u32> = by.iter().filter(|(c, _)| **c != "way").flat_map(|(c, v)| {
        let many = if matches!(*c, "building" | "fence" | "household thing" | "street furniture") { PER_CATEGORY * 2 } else { PER_CATEGORY };
        (0..many.min(v.len())).map(move |k| v[(k as f32 * (v.len() as f32 / many as f32).max(1.0)) as usize])
    }).collect();
    let wanted: BTreeSet<u32> = pick.iter().copied().collect();
    let (mut low, mut tops): (BTreeMap<u32, Vec<MapVec2>>, BTreeMap<u32, (MapVec2, f32)>) = (BTreeMap::new(), BTreeMap::new());
    for (t, o) in drawn.solid.tris.iter().zip(&drawn.of).filter(|(_, o)| wanted.contains(o)) {
        let c = (t[0] + t[1] + t[2]) / 3.0;
        let lowest = t.iter().min_by(|a, b| a.y.total_cmp(&b.y)).expect("three");
        let p = flat(lowest.lerp(c, 0.4));
        if lowest.y < map.ground_height(p) + 0.6 {
            low.entry(*o).or_default().push(p);
        }
        let n = (t[1] - t[0]).cross(t[2] - t[0]);
        if n.y.abs() > 0.95 * n.length() && n.length() > 0.02 {
            let high = matches!(drawn.owners[*o as usize].0, Owner::Prop(_)) && c.y > map.ground_height(flat(c)) + 2.5;
            if high {
                continue;
            }
            let e = tops.entry(*o).or_insert((flat(c), c.y));
            if c.y > e.1 {
                *e = (flat(c), c.y);
            }
        }
    }
    let mut out = Vec::new();
    for o in pick {
        let Some(v) = low.get(&o) else { continue };
        let n = match drawn.owners[o as usize].0 {
            Owner::Building(_) => 5,
            Owner::Fence(_) => 3,
            _ => 1,
        };
        out.extend((0..n).map(|k| Job { target: o, at: v[(k * v.len() + v.len() / 2) / n % v.len()], top: None }));
        out.extend(tops.get(&o).filter(|(p, z)| *z - map.ground_height(*p) < 8.0).map(|&(at, z)| Job { target: o, at, top: Some(z) }));
    }
    out
}

pub fn crowd(spec: mechanics::game::GameSpec, minutes: u32) -> String {
    let mut game = match mechanics::game::Game::start(spec) {
        Ok(g) => g,
        Err(e) => return format!("no game: {e}"),
    };
    let (mut overlaps, mut worst, mut cars, mut worst_car, mut jumps) = (0u32, 0.0f32, 0u32, 0.0f32, 0u32);
    let mut pairs: BTreeSet<(u32, u32)> = BTreeSet::new();
    let mut last: BTreeMap<u32, MapVec2> = BTreeMap::new();
    let mut spent: Vec<f32> = Vec::new();
    let mut out = 0;
    for _ in 0..minutes * 1200 {
        let t0 = std::time::Instant::now();
        if let Err(e) = game.tick() {
            return format!("the game stopped: {e}");
        }
        spent.push(t0.elapsed().as_secs_f32() * 1000.0);
        let world = game.play().world();
        let (movers, h) = (&world.shared.movers, &world.modules.humans);
        let here: Vec<_> = movers.drivers.iter().filter(|(id, _)| !movers.is_parked(**id)).map(|(id, d)| (id.0, d.body.pos, d.body.heading, d.body.shape.stretched(1.0))).collect();
        out = out.max(here.len());
        for (i, a) in here.iter().enumerate() {
            let x = sim::motion::Other { id: a.0, at: a.1, heading: a.2, fit: a.3 };
            let (nose, tail) = x.ends();
            for b in &here[i + 1..] {
                if (a.1.x - b.1.x).abs() + (a.1.y - b.1.y).abs() > 4.0 || a.1.z > b.1.z + b.3.height || b.1.z > a.1.z + a.3.height {
                    continue;
                }
                let y = sim::motion::Other { id: b.0, at: b.1, heading: b.2, fit: b.3 };
                let depth = a.3.r - y.gap(nose, tail).d;
                worst = worst.max(depth);
                if depth > DEEP_M {
                    overlaps += 1;
                    pairs.insert((a.0, b.0));
                }
            }
            let vehicles = h
                .cars
                .iter()
                .zip(&h.plan.cars)
                .map(|(c, p)| (c, p.length_m, p.width_m))
                .chain(h.traffic.iter().zip(&h.plan.traffic).map(|(c, f)| (c, f.length_m, f.width_m)));
            for (c, len_m, wid_m) in vehicles.filter(|(c, _, _)| !c.away && a.1.z < game.play().map().walking_height(c.pos) + 0.3) {
                let form = sim::map::Form::Rect { c: c.pos, u: c.heading, half: MapVec2::new(len_m * 0.5 - 0.1, wid_m * 0.5) };
                let depth = a.3.r - form.gap(nose, tail).d;
                if a.3.height > 0.5 && depth > DEEP_M {
                    cars += 1;
                    worst_car = worst_car.max(depth);
                }
            }
            if let Some(p) = last.insert(a.0, a.1.xy()) {
                jumps += (len(MapVec2::new(p.x - a.1.x, p.y - a.1.y)) > 0.9) as u32;
            }
        }
        last.retain(|id, _| here.iter().any(|a| a.0 == *id));
    }
    spent.sort_by(f32::total_cmp);
    let mean = spent.iter().sum::<f32>() / spent.len() as f32;
    let replans = game.play().world().modules.humans.route_replans;
    format!("{minutes} min of play, up to {out} bodies out: overlapping body-ticks {overlaps} ({} pairs, worst {:.0} cm), people in cars {cars} (worst {:.0} cm), jumps {jumps}, people replanning after being stuck {replans}, sim tick mean {mean:.2} ms p99 {:.2} max {:.2}", pairs.len(), worst * 100.0, worst_car * 100.0, spent[spent.len() * 99 / 100], spent[spent.len() - 1])
}

pub fn run(out: &std::path::Path, map: MapData, plan: Option<sim::humans::TownPlan>) -> ExitCode {
    let started = std::time::Instant::now();
    let drawn = Drawn::build(&map, plan.as_ref());
    let jobs = jobs(&drawn, &map);
    println!("audit: {} drawn objects, {} triangles, {} targets, ready in {:.1} s", drawn.owners.len(), drawn.of.len(), jobs.len(), started.elapsed().as_secs_f32());
    let stage = Stage { world: Arc::new(World3D::build(&map)), around: Arc::new(plan.as_ref().map_or_else(Default::default, |p| standing_town(&map, p, true))), map, drawn, jobs };
    println!("audit: {}", stage.bench());
    let next = std::sync::atomic::AtomicUsize::new(0);
    let hand = || {
        let subjects: Vec<Subject> = SPECIES.into_iter().map(subject).collect();
        let (mut tally, mut found) = (BTreeMap::new(), Vec::new());
        while let Some(j) = stage.jobs.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
            for (s, k) in subjects.iter().flat_map(|s| (0..DIRECTIONS).map(move |k| (s, k))) {
                for (run, along) in [(false, false), (true, false), (false, true), (true, true)] {
                    if !along || k % 2 == 0 && j.top.is_none() {
                        stage.attempt(s, j, k, run, along, &mut tally, &mut found);
                    }
                }
            }
        }
        (tally, found)
    };
    let (mut tally, mut found): (BTreeMap<&'static str, Tally>, Vec<String>) = (BTreeMap::new(), Vec::new());
    std::thread::scope(|s| {
        let hands: Vec<_> = (0..THREADS).map(|_| s.spawn(hand)).collect();
        for h in hands {
            let (t, f) = h.join().expect("an audit thread");
            for (c, e) in t {
                tally.entry(c).or_default().merge(&e);
            }
            found.extend(f);
        }
    });
    found.sort();
    let mut all = Tally::default();
    let mut text = format!("category\ttries\tworst cm\t{}\n", FAULTS.join("\t"));
    for (c, t) in &tally {
        all.merge(t);
        text.push_str(&t.row(c));
    }
    text.push_str(&all.row("all"));
    print!("{text}");
    println!("audit: {} faults in {} approaches, {:.0} s", all.faults.iter().sum::<u32>(), all.tries, started.elapsed().as_secs_f32());
    for l in &found {
        let _ = writeln!(text, "{l}");
    }
    match std::fs::write(out, text) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("audit: {}: {e}", out.display());
            ExitCode::FAILURE
        }
    }
}
