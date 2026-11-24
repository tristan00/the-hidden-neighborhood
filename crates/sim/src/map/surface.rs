//! The one surface-height function. [`surface_height`] answers "how high is the thing a foot rests on at
//! this map point?" from `MapData` alone: open ground, pavement, asphalt, kerb, door step, deck, fence
//! top or roof. The client builds the drawn street furniture from the same numbers and the same
//! geometry helpers in this file ([`kerb_runs`], [`door_of`], [`pitched_roof`], [`prop_yaw`]), so what is
//! drawn and what the animal stands on cannot drift apart. The sandbox's animal controller uses it
//! today and the traverse crate will use it later.
//!
//! Heights are metres above the world datum (the bare ground plane, y = 0). Walls, roofs and props are
//! never "surfaces" unless an animal can stand on them: a point inside a building reports its roof.

use super::{point_in_polygon, Building, BuildingKind, MapData, PropKind, RoofShape, Vec2, Way, YardKind};

/// Open grass and earth. The drawn grass layers (ground 0, park 0.004, yard 0.008, lawn patches 0.012 and
/// 0.016) all lie at or below this, so feet are never beneath them and never more than 1.6 cm above.
pub const GRASS_TOP: f32 = 0.016;
/// The footpath either side of a road.
pub const PAVEMENT_TOP: f32 = 0.02;
/// Gravel edge of a footpath.
pub const PATH_EDGE_TOP: f32 = 0.03;
pub const PATH_TOP: f32 = 0.035;
/// Carriageway.
pub const ASPHALT_TOP: f32 = 0.04;
pub const RAIL_TOP: f32 = 0.04;
pub const KERB_TOP: f32 = 0.14;
/// Half the width of a kerb stone.
pub const KERB_HALF_WIDTH: f32 = 0.09;
/// Door step.
pub const STEP_TOP: f32 = 0.14;
/// Timber deck (slab top 0.30; the board seams stand 5 mm proud).
pub const DECK_TOP: f32 = 0.305;
/// Deck footprint: along its yaw, across it.
pub const DECK_SIZE: (f32, f32) = (3.5, 3.0);
/// Pavement is this much wider than the carriageway (both sides together).
pub const PAVEMENT_EXTRA: f32 = 3.6;
/// A footpath's gravel edge is this much wider than the path itself.
pub const PATH_EDGE_EXTRA: f32 = 0.3;
pub const RAIL_MIN_WIDTH: f32 = 2.5;
/// Half the width of the rail along the top of a fence.
pub const FENCE_TOP_HALF_WIDTH: f32 = 0.05;
/// A pitched roof's eaves sit this far below the wall top, and overhang the walls by `ROOF_OVERHANG`.
pub const ROOF_EAVE_DROP: f32 = 0.05;
pub const ROOF_OVERHANG: f32 = 0.4;
/// Door step half-extent along the wall, and out from it; its centre is `STEP_OUT` from the wall.
pub const STEP_HALF_ALONG: f32 = 0.85;
pub const STEP_HALF_OUT: f32 = 0.4;
pub const STEP_OUT: f32 = 0.4;

/// Kerbs are laid in cells of this length, so a junction cuts them to within a quarter metre.
const KERB_CELL: f32 = 0.25;
/// A kerb stone is dropped where another carriageway (plus this margin) covers it.
const KERB_CUT_MARGIN: f32 = 0.25;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SurfaceKind {
    Ground,
    Pavement,
    Road,
    Path,
    Rail,
    Kerb,
    Step,
    Deck,
    FenceTop,
    Roof,
    /// The top of a yard object: a raised bed's soil, a hot tub's rim, a trampoline, a woodpile, a car roof.
    Object,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Surface {
    pub height: f32,
    pub kind: SurfaceKind,
}

/// Which list of ways a segment belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WayKind {
    Road,
    Alley,
    Path,
    Rail,
}

/// Something drawn that can raise the floor. Stored in the obstacle grid by bounding box.
#[derive(Clone, Copy, Debug)]
pub(super) enum Feature {
    Seg { kind: WayKind, way: u32, seg: u32 },
    Joint { kind: WayKind, way: u32, vtx: u32 },
    Fence { fence: u32, seg: u32 },
    Deck(u32),
    /// A solid prop (bin, hydrant, post, ...): its [`PropKind::solid_box`].
    Prop(u32),
    Building(u32),
    Yard(u32),
}

/// Whether a yard object is something to stand on (or be stopped by) at its height. Flat paving is a surface too;
/// a pool is water (its area), a play set is an open frame.
pub fn yard_is_surface(k: YardKind) -> bool {
    !matches!(k, YardKind::Pool | YardKind::PlaySet)
}

/// Cheap deterministic hash for visual variety only.
pub fn vary(x: f32, y: f32, salt: u32) -> u32 {
    let mut h = (x * 7.3) as i32 as u32 ^ ((y * 13.1) as i32 as u32).rotate_left(11) ^ salt.wrapping_mul(0x9E37_79B9);
    h = h.wrapping_mul(0x85EB_CA6B);
    h ^= h >> 15;
    h = h.wrapping_mul(0xC2B2_AE35);
    h ^ (h >> 13)
}

/// Yaw of the prop at `pos` (radians, as `Quat::from_rotation_y` turns Bevy's x axis; sim direction
/// `(cos yaw, sin yaw)`). Props face a hash of their position so they need no stored rotation.
pub fn prop_yaw(pos: Vec2) -> f32 {
    ((vary(pos.x, pos.y, 5) % 1000) as f32 / 1000.0) * std::f32::consts::TAU
}

pub fn signed_area(poly: &[Vec2]) -> f32 {
    let mut a = 0.0;
    for i in 0..poly.len() {
        let (p, q) = (poly[i], poly[(i + 1) % poly.len()]);
        a += p.x * q.y - q.x * p.y;
    }
    a * 0.5
}

pub fn dist_to_way(p: Vec2, way: &Way) -> f32 {
    way.points
        .windows(2)
        .map(|s| {
            let (a, b) = (s[0], s[1]);
            let (dx, dy) = (b.x - a.x, b.y - a.y);
            let l2 = dx * dx + dy * dy;
            let t = if l2 < 1e-6 { 0.0 } else { (((p.x - a.x) * dx + (p.y - a.y) * dy) / l2).clamp(0.0, 1.0) };
            ((p.x - (a.x + dx * t)).powi(2) + (p.y - (a.y + dy * t)).powi(2)).sqrt()
        })
        .fold(f32::MAX, f32::min)
}

/// Push every vertex of a polygon outward by `d` metres.
pub fn outset(poly: &[Vec2], d: f32) -> Vec<Vec2> {
    let s = if signed_area(poly) > 0.0 { 1.0 } else { -1.0 };
    let n = poly.len();
    let edge_normal = |a: Vec2, b: Vec2| {
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let l = (dx * dx + dy * dy).sqrt().max(1e-6);
        (dy / l * s, -dx / l * s)
    };
    (0..n)
        .map(|i| {
            let (p, prev, next) = (poly[i], poly[(i + n - 1) % n], poly[(i + 1) % n]);
            let (a, b) = (edge_normal(prev, p), edge_normal(p, next));
            let (mx, my) = (a.0 + b.0, a.1 + b.1);
            let l = (mx * mx + my * my).sqrt();
            if l < 1e-4 {
                p
            } else {
                Vec2::new(p.x + mx / l * d, p.y + my / l * d)
            }
        })
        .collect()
}

pub fn is_rectangle(poly: &[Vec2]) -> bool {
    if poly.len() != 4 {
        return false;
    }
    (0..4).all(|i| {
        let (a, b, c) = (poly[i], poly[(i + 1) % 4], poly[(i + 2) % 4]);
        let (u, v) = ((b.x - a.x, b.y - a.y), (c.x - b.x, c.y - b.y));
        let l = ((u.0 * u.0 + u.1 * u.1) * (v.0 * v.0 + v.1 * v.1)).sqrt().max(1e-6);
        ((u.0 * v.0 + u.1 * v.1) / l).abs() < 0.12
    })
}

fn lerp2(a: Vec2, b: Vec2, t: f32) -> Vec2 {
    Vec2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t)
}

fn len2(a: Vec2, b: Vec2) -> f32 {
    ((a.x - b.x).powi(2) + (a.y - b.y).powi(2)).sqrt()
}

/// A segment's own axes: `local` gives (distance along, distance to the left).
struct Frame {
    a: Vec2,
    ux: f32,
    uy: f32,
    len: f32,
}

impl Frame {
    fn new(a: Vec2, b: Vec2) -> Option<Frame> {
        let len = len2(a, b);
        (len >= 1e-3).then(|| Frame { a, ux: (b.x - a.x) / len, uy: (b.y - a.y) / len, len })
    }
    fn local(&self, p: Vec2) -> (f32, f32) {
        let (dx, dy) = (p.x - self.a.x, p.y - self.a.y);
        (dx * self.ux + dy * self.uy, -dx * self.uy + dy * self.ux)
    }
    fn at(&self, s: f32, lat: f32) -> Vec2 {
        Vec2::new(self.a.x + self.ux * s - self.uy * lat, self.a.y + self.uy * s + self.ux * lat)
    }
}

/// How a pitched roof slopes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoofForm {
    /// Two slopes meeting at a ridge along the long side; triangular gable walls at the ends.
    Gable,
    /// Four slopes: the ends slope too, as steeply as the sides.
    Hip,
    /// One slope, low along `corners[0]..corners[1]`, high along `corners[3]..corners[2]`.
    Skillion,
}

/// A pitched roof over the rectangle `corners` (the footprint's own rectangle grown by the overhang; for a
/// footprint that is not a rectangle the roof is cut to the footprint where it is drawn). The long side is
/// `corners[0]..corners[1]`; the ridge runs from the middle of `corners[0]..corners[3]` to the middle of
/// `corners[1]..corners[2]` (for a skillion, along `corners[3]..corners[2]`).
#[derive(Clone, Copy, Debug)]
pub struct PitchedRoof {
    pub corners: [Vec2; 4],
    pub eave: f32,
    pub ridge: f32,
    pub form: RoofForm,
}

impl PitchedRoof {
    /// The ridge line (for a hip roof, the full length before the hips cut it; see [`PitchedRoof::hip_ridge`]).
    pub fn ridge_ends(&self) -> (Vec2, Vec2) {
        match self.form {
            RoofForm::Skillion => (self.corners[3], self.corners[2]),
            _ => (lerp2(self.corners[0], self.corners[3], 0.5), lerp2(self.corners[1], self.corners[2], 0.5)),
        }
    }

    /// Half the short side: the run from eave to ridge.
    pub fn half_span(&self) -> f32 {
        len2(self.corners[0], self.corners[3]) * 0.5
    }

    /// The ridge of a hip roof, between where the hips meet it.
    pub fn hip_ridge(&self) -> (Vec2, Vec2) {
        let (r0, r1) = (lerp2(self.corners[0], self.corners[3], 0.5), lerp2(self.corners[1], self.corners[2], 0.5));
        let len = len2(r0, r1).max(1e-6);
        let run = self.half_span().min(len * 0.5) / len;
        (lerp2(r0, r1, run), lerp2(r0, r1, 1.0 - run))
    }

    /// Roof height above `p`, clamped to the eave height outside the roof.
    pub fn height_at(&self, p: Vec2) -> f32 {
        let (r0, r1) = (lerp2(self.corners[0], self.corners[3], 0.5), lerp2(self.corners[1], self.corners[2], 0.5));
        let Some(f) = Frame::new(r0, r1) else { return self.eave };
        let half = self.half_span().max(1e-3);
        let (s, lat) = f.local(p);
        let frac = match self.form {
            RoofForm::Gable => 1.0 - lat.abs() / half,
            RoofForm::Hip => {
                let run = half.min(f.len * 0.5).max(1e-3);
                (1.0 - lat.abs() / half).min(s.min(f.len - s) / run)
            }
            RoofForm::Skillion => {
                let low = f.local(self.corners[0]).1;
                let sign = if low >= 0.0 { 1.0 } else { -1.0 };
                0.5 * (1.0 - sign * lat / half)
            }
        };
        self.eave + (self.ridge - self.eave) * frac.clamp(0.0, 1.0)
    }

    /// Pitch of the main slopes, degrees.
    pub fn pitch_deg(&self) -> f32 {
        let run = match self.form {
            RoofForm::Skillion => 2.0 * self.half_span(),
            _ => self.half_span(),
        };
        ((self.ridge - self.eave) / run.max(1e-3)).atan().to_degrees()
    }
}

/// The footprint's rectangle in the frame of unit axis `u`, grown by `grow`: corners with the long side along `u`.
fn oriented_rect(poly: &[Vec2], u: Vec2, grow: f32) -> [Vec2; 4] {
    let v = Vec2::new(-u.y, u.x);
    let (mut s0, mut s1, mut t0, mut t1) = (f32::INFINITY, f32::NEG_INFINITY, f32::INFINITY, f32::NEG_INFINITY);
    for q in poly {
        let (s, t) = (q.x * u.x + q.y * u.y, q.x * v.x + q.y * v.y);
        s0 = s0.min(s);
        s1 = s1.max(s);
        t0 = t0.min(t);
        t1 = t1.max(t);
    }
    let (s0, s1, t0, t1) = (s0 - grow, s1 + grow, t0 - grow, t1 + grow);
    let at = |s: f32, t: f32| Vec2::new(u.x * s + v.x * t, u.y * s + v.y * t);
    [at(s0, t0), at(s1, t0), at(s1, t1), at(s0, t1)]
}

/// Unit vector along the footprint's longest edge.
pub fn longest_edge_dir(poly: &[Vec2]) -> Vec2 {
    let n = poly.len();
    let mut best = (0.0, Vec2::new(1.0, 0.0));
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + 1) % n]);
        let l = len2(a, b);
        if l > best.0 {
            best = (l, Vec2::new((b.x - a.x) / l, (b.y - a.y) / l));
        }
    }
    best.1
}

/// The pitched roof a building gets, if any. A measured or tagged shape (`b.roof.shape`) is used as given, on
/// any footprint; `Auto` gives houses a gable (over the rectangle along the longest wall when the footprint has bays
/// or offsets: a house is pitched whatever its plan, Bern audit), garages, sheds and restaurants with a rectangular
/// footprint a gable, and everything else a flat roof at `height`.
pub fn pitched_roof(b: &Building) -> Option<PitchedRoof> {
    let form = match b.roof.shape {
        RoofShape::Flat => return None,
        RoofShape::Gabled => RoofForm::Gable,
        RoofShape::Hipped => RoofForm::Hip,
        RoofShape::Skillion => RoofForm::Skillion,
        RoofShape::Auto if b.kind == BuildingKind::House && b.footprint.len() >= 3 && !is_rectangle(&b.footprint) => RoofForm::Gable,
        RoofShape::Auto => {
            let pitched = matches!(b.kind, BuildingKind::House | BuildingKind::Garage | BuildingKind::Shed | BuildingKind::Restaurant)
                && is_rectangle(&b.footprint);
            if !pitched {
                return None;
            }
            let mut p = outset(&b.footprint, ROOF_OVERHANG);
            if len2(p[1], p[2]) > len2(p[0], p[1]) {
                p.rotate_left(1);
            }
            let short = len2(p[1], p[2]);
            let rise = if b.roof.rise_m > 0.0 { b.roof.rise_m } else { (short * 0.28).clamp(0.8, 2.2) };
            return Some(PitchedRoof { corners: [p[0], p[1], p[2], p[3]], eave: b.height - ROOF_EAVE_DROP, ridge: b.height + rise, form: RoofForm::Gable });
        }
    };
    if b.footprint.len() < 3 {
        return None;
    }
    let d = b.roof.ridge_dir;
    let l = d.x.hypot(d.y);
    let u = if l > 1e-3 { Vec2::new(d.x / l, d.y / l) } else { longest_edge_dir(&b.footprint) };
    let corners = oriented_rect(&b.footprint, u, ROOF_OVERHANG);
    let short = len2(corners[1], corners[2]);
    let rise = if b.roof.rise_m > 0.0 {
        b.roof.rise_m
    } else if form == RoofForm::Skillion {
        (short * 0.15).clamp(0.4, 1.5)
    } else {
        (short * 0.28).clamp(0.8, 2.2)
    };
    Some(PitchedRoof { corners, eave: b.height - ROOF_EAVE_DROP, ridge: b.height + rise, form })
}

/// Height of the roof above a point inside the footprint.
pub fn roof_height(b: &Building, p: Vec2) -> f32 {
    pitched_roof(b).map_or(b.height, |r| r.height_at(p))
}

/// A building's front door and the step in front of it.
#[derive(Clone, Copy, Debug)]
pub struct Door {
    /// Index of the footprint edge the door is in.
    pub edge: usize,
    /// Door position on the wall.
    pub at: Vec2,
    /// Unit vector along the wall and unit vector out of the building.
    pub along: Vec2,
    pub out: Vec2,
    /// Length of the wall.
    pub wall_len: f32,
}

impl Door {
    pub fn step_centre(&self) -> Vec2 {
        Vec2::new(self.at.x + self.out.x * STEP_OUT, self.at.y + self.out.y * STEP_OUT)
    }

    /// Whether `p` is on the step.
    pub fn on_step(&self, p: Vec2) -> bool {
        let c = self.step_centre();
        let (dx, dy) = (p.x - c.x, p.y - c.y);
        (dx * self.along.x + dy * self.along.y).abs() <= STEP_HALF_ALONG && (dx * self.out.x + dy * self.out.y).abs() <= STEP_HALF_OUT
    }
}

/// The door of a building: on the wall nearest a road (the longest wall when there are none). Sheds have
/// none, and walls shorter than 2.4 m take none.
pub fn door_of(b: &Building, roads: &[Way]) -> Option<Door> {
    let poly = &b.footprint;
    let kind = b.kind;
    let n = poly.len();
    if n < 3 || b.kind == BuildingKind::Shed {
        return None;
    }
    let s = if signed_area(poly) > 0.0 { 1.0 } else { -1.0 };
    let score = |i: usize| {
        let (a, b) = (poly[i], poly[(i + 1) % n]);
        let m = lerp2(a, b, 0.5);
        let len = len2(a, b);
        if roads.is_empty() {
            len
        } else if len < 2.5 {
            -1e6
        } else {
            -roads.iter().map(|w| dist_to_way(m, w)).fold(f32::MAX, f32::min)
        }
    };
    let edge = (0..n).max_by(|&i, &j| score(i).partial_cmp(&score(j)).unwrap()).unwrap_or(0);
    let (a, b) = (poly[edge], poly[(edge + 1) % n]);
    let len = len2(a, b);
    if len < 2.4 {
        return None;
    }
    let (ux, uy) = ((b.x - a.x) / len, (b.y - a.y) / len);
    // A narrow front (a terrace or semi, 4-7.5 m) has its door to one side and the front room's window beside it;
    // the hand alternates along a row, as mirrored pairs are built. A wider front has it in the middle.
    let t = if (4.0..7.5).contains(&len) && matches!(kind, BuildingKind::House | BuildingKind::Terrace) {
        let m = lerp2(a, b, 0.5);
        if ((m.x * 0.37).floor() as i64 + (m.y * 0.37).floor() as i64).rem_euclid(2) == 0 { 0.24 } else { 0.76 }
    } else {
        0.5
    };
    Some(Door { edge, at: lerp2(a, b, t), along: Vec2::new(ux, uy), out: Vec2::new(uy * s, -ux * s), wall_len: len })
}

/// Where kerb stones are laid along segment `seg` of a road or alley, as `(side, start, end)` in metres
/// along the segment (`side` is +1 left of the direction of travel, -1 right). Stones are left out where
/// another carriageway crosses or joins, so kerbs never wall off a junction.
pub fn kerb_runs(map: &MapData, kind: WayKind, way: usize, seg: usize) -> Vec<(f32, f32, f32)> {
    let mut out = Vec::new();
    let w = &map.ways(kind)[way];
    let (Some(f), true) = (Frame::new(w.points[seg], w.points[seg + 1]), matches!(kind, WayKind::Road | WayKind::Alley)) else {
        return out;
    };
    let n = (f.len / KERB_CELL).ceil().max(1.0) as usize;
    for side in [-1.0_f32, 1.0] {
        let mut start: Option<usize> = None;
        for j in 0..=n {
            let kept = j < n && map.kerb_cell_kept(kind, way, seg, side, j, n);
            match (kept, start) {
                (true, None) => start = Some(j),
                (false, Some(s0)) => {
                    out.push((side, s0 as f32 * f.len / n as f32, j as f32 * f.len / n as f32));
                    start = None;
                }
                _ => {}
            }
        }
    }
    out
}

impl MapData {
    pub fn ways(&self, kind: WayKind) -> &[Way] {
        match kind {
            WayKind::Road => &self.roads,
            WayKind::Alley => &self.alleys,
            WayKind::Path => &self.paths,
            WayKind::Rail => &self.railways,
        }
    }

    /// Visit every feature that could raise the floor at `p`: the grid cell's list when the index is built,
    /// else (slowly) everything on the map.
    fn each_feature(&self, p: Vec2, f: &mut dyn FnMut(Feature)) {
        if let Some(grid) = self.index.surface_grid(self) {
            grid.cell(p).iter().for_each(|ft| f(*ft));
            return;
        }
        self.all_features(&mut |_, ft| f(ft));
    }

    /// Every feature with its bounding box (min, max), for the grid and the scan fallback.
    pub(super) fn all_features(&self, f: &mut dyn FnMut((Vec2, Vec2), Feature)) {
        let bb = |pts: &[Vec2], r: f32| {
            let (mut lo, mut hi) = (Vec2::new(f32::MAX, f32::MAX), Vec2::new(f32::MIN, f32::MIN));
            for p in pts {
                lo = Vec2::new(lo.x.min(p.x), lo.y.min(p.y));
                hi = Vec2::new(hi.x.max(p.x), hi.y.max(p.y));
            }
            (Vec2::new(lo.x - r, lo.y - r), Vec2::new(hi.x + r, hi.y + r))
        };
        for kind in [WayKind::Road, WayKind::Alley, WayKind::Path, WayKind::Rail] {
            for (wi, w) in self.ways(kind).iter().enumerate() {
                let reach = match kind {
                    WayKind::Road | WayKind::Alley => w.width * 0.5 + (w.verge_m + w.walk_m).max(2.0 * KERB_HALF_WIDTH) + 0.5,
                    WayKind::Path => w.width * 0.5 + 0.5,
                    WayKind::Rail => w.width.max(RAIL_MIN_WIDTH) * 0.5 + 0.5,
                };
                for si in 0..w.points.len().saturating_sub(1) {
                    f(bb(&w.points[si..si + 2], reach), Feature::Seg { kind, way: wi as u32, seg: si as u32 });
                }
                if kind != WayKind::Rail {
                    for vi in 1..w.points.len().saturating_sub(1) {
                        f(bb(&w.points[vi..vi + 1], reach), Feature::Joint { kind, way: wi as u32, vtx: vi as u32 });
                    }
                }
            }
        }
        for (fi, fe) in self.fences.iter().enumerate() {
            for si in 0..fe.points.len().saturating_sub(1) {
                f(bb(&fe.points[si..si + 2], 0.3), Feature::Fence { fence: fi as u32, seg: si as u32 });
            }
        }
        for (pi, pr) in self.props.iter().enumerate() {
            if pr.kind == PropKind::Deck {
                f(bb(&[pr.pos], 2.5), Feature::Deck(pi as u32));
            } else if let Some((l, w, _)) = pr.kind.solid_box() {
                f(bb(&[pr.pos], 0.5 * l.hypot(w) + 0.01), Feature::Prop(pi as u32));
            }
        }
        for (bi, b) in self.buildings.iter().enumerate() {
            f(bb(&b.footprint, STEP_OUT + STEP_HALF_OUT + STEP_HALF_ALONG + 0.5), Feature::Building(bi as u32));
        }
        for (yi, y) in self.yard_objects.iter().enumerate() {
            if yard_is_surface(y.kind) {
                f(bb(&y.outline, 0.0), Feature::Yard(yi as u32));
            }
        }
    }

    pub(super) fn door_cached(&self, bi: usize) -> Option<Door> {
        match self.index.surface_grid(self) {
            Some(g) => g.doors[bi],
            None => door_of(&self.buildings[bi], &self.roads),
        }
    }

    /// Whether kerb stone `j` of `n` (of one side) on a road segment is laid: not under another carriageway.
    fn kerb_cell_kept(&self, kind: WayKind, way: usize, seg: usize, side: f32, j: usize, n: usize) -> bool {
        let w = &self.ways(kind)[way];
        let Some(f) = Frame::new(w.points[seg], w.points[seg + 1]) else { return false };
        let m = f.at((j as f32 + 0.5) / n as f32 * f.len, side * (w.width * 0.5 + KERB_HALF_WIDTH));
        let mut cut = false;
        self.each_feature(m, &mut |ft| {
            if let Feature::Seg { kind: k2, way: w2, seg: s2 } = ft {
                if matches!(k2, WayKind::Road | WayKind::Alley) && !(k2 == kind && w2 as usize == way) {
                    let ow = &self.ways(k2)[w2 as usize];
                    if let Some(of) = Frame::new(ow.points[s2 as usize], ow.points[s2 as usize + 1]) {
                        let (s, lat) = of.local(m);
                        if s >= -KERB_CUT_MARGIN && s <= of.len + KERB_CUT_MARGIN && lat.abs() <= ow.width * 0.5 + KERB_CUT_MARGIN {
                            cut = true;
                        }
                    }
                }
            }
        });
        !cut
    }

    fn eval_feature(&self, ft: Feature, p: Vec2, best: &mut Surface) {
        let mut raise = |height: f32, kind: SurfaceKind| {
            if height > best.height {
                *best = Surface { height, kind };
            }
        };
        match ft {
            Feature::Seg { kind, way, seg } => {
                let w = &self.ways(kind)[way as usize];
                let Some(f) = Frame::new(w.points[seg as usize], w.points[seg as usize + 1]) else { return };
                let (s, lat) = f.local(p);
                if s < 0.0 || s > f.len {
                    return;
                }
                let left = lat >= 0.0;
                let lat = lat.abs();
                match kind {
                    WayKind::Road | WayKind::Alley => {
                        if lat <= w.width * 0.5 {
                            raise(ASPHALT_TOP, SurfaceKind::Road);
                        } else if lat <= w.width * 0.5 + 2.0 * KERB_HALF_WIDTH {
                            let n = (f.len / KERB_CELL).ceil().max(1.0) as usize;
                            let j = ((s / f.len * n as f32) as usize).min(n - 1);
                            let side = if f.local(p).1 >= 0.0 { 1.0 } else { -1.0 };
                            if self.kerb_cell_kept(kind, way as usize, seg as usize, side, j, n) {
                                raise(KERB_TOP, SurfaceKind::Kerb);
                            }
                        }
                        let walk0 = w.width * 0.5 + w.verge_m;
                        let walk = w.walk_on(left);
                        if lat >= walk0 - 1e-4 && lat <= walk0 + walk && walk > 0.0 {
                            raise(PAVEMENT_TOP, SurfaceKind::Pavement);
                        }
                    }
                    WayKind::Path if w.deck_m > 0.0 => {
                        // A bridge: its deck, with a railing's width either side.
                        if lat <= w.width * 0.5 + 0.1 {
                            let h = w.deck_height(w.along_to(seg as usize) + s);
                            raise(h.max(PATH_TOP), if h > PATH_TOP { SurfaceKind::Deck } else { SurfaceKind::Path });
                        }
                    }
                    WayKind::Path => {
                        if lat <= w.width * 0.5 {
                            raise(PATH_TOP, SurfaceKind::Path);
                        } else if lat <= (w.width + PATH_EDGE_EXTRA) * 0.5 {
                            raise(PATH_EDGE_TOP, SurfaceKind::Path);
                        }
                    }
                    WayKind::Rail => {
                        if lat <= w.width.max(RAIL_MIN_WIDTH) * 0.5 {
                            raise(RAIL_TOP, SurfaceKind::Rail);
                        }
                    }
                }
            }
            Feature::Joint { kind, way, vtx } => {
                let w = &self.ways(kind)[way as usize];
                let q = w.points[vtx as usize];
                let d = (p.x - q.x).abs().max((p.y - q.y).abs());
                match kind {
                    WayKind::Road | WayKind::Alley => {
                        if d <= w.width * 0.5 {
                            raise(ASPHALT_TOP, SurfaceKind::Road);
                        } else if d >= w.width * 0.5 + w.verge_m - 1e-4
                            && d <= w.width * 0.5 + w.verge_m + w.walk_m
                            && w.walk_m > 0.0
                            && w.walk_sides == crate::map::WalkSides::Both
                        {
                            raise(PAVEMENT_TOP, SurfaceKind::Pavement);
                        }
                    }
                    WayKind::Path => {
                        if d <= w.width * 0.5 {
                            raise(PATH_TOP, SurfaceKind::Path);
                        }
                    }
                    WayKind::Rail => {}
                }
            }
            Feature::Fence { fence, seg } => {
                let fe = &self.fences[fence as usize];
                if let Some(f) = Frame::new(fe.points[seg as usize], fe.points[seg as usize + 1]) {
                    let (s, lat) = f.local(p);
                    if s >= 0.0 && s <= f.len && lat.abs() <= FENCE_TOP_HALF_WIDTH {
                        raise(fe.height, SurfaceKind::FenceTop);
                    }
                }
            }
            Feature::Deck(pi) => {
                let pos = self.props[pi as usize].pos;
                let yaw = prop_yaw(pos);
                let (dx, dy) = (p.x - pos.x, p.y - pos.y);
                let lx = dx * yaw.cos() + dy * yaw.sin();
                let lz = dx * yaw.sin() - dy * yaw.cos();
                if lx.abs() <= DECK_SIZE.0 * 0.5 && lz.abs() <= DECK_SIZE.1 * 0.5 {
                    raise(DECK_TOP, SurfaceKind::Deck);
                }
            }
            Feature::Prop(pi) => {
                let pr = &self.props[pi as usize];
                if let Some((l, w, h)) = pr.kind.solid_box() {
                    let yaw = prop_yaw(pr.pos);
                    let (dx, dy) = (p.x - pr.pos.x, p.y - pr.pos.y);
                    let lx = dx * yaw.cos() + dy * yaw.sin();
                    let lz = dx * yaw.sin() - dy * yaw.cos();
                    if lx.abs() <= l * 0.5 && lz.abs() <= w * 0.5 {
                        raise(h, SurfaceKind::Object);
                    }
                }
            }
            Feature::Yard(yi) => {
                let y = &self.yard_objects[yi as usize];
                if point_in_polygon(p, &y.outline) {
                    let kind = match y.kind {
                        YardKind::Patio | YardKind::Driveway => SurfaceKind::Pavement,
                        YardKind::Deck => SurfaceKind::Deck,
                        YardKind::GardenBed => SurfaceKind::Ground,
                        _ => SurfaceKind::Object,
                    };
                    raise(y.height_m.max(GRASS_TOP), kind);
                }
            }
            Feature::Building(bi) => {
                let b = &self.buildings[bi as usize];
                if point_in_polygon(p, &b.footprint) {
                    raise(roof_height(b, p), SurfaceKind::Roof);
                } else if let Some(d) = self.door_cached(bi as usize) {
                    if d.on_step(p) {
                        raise(STEP_TOP, SurfaceKind::Step);
                    }
                }
            }
        }
    }

    /// The topmost thing an animal's foot can rest on at `p`, and what it is.
    pub fn surface_at(&self, p: Vec2) -> Surface {
        let mut best = Surface { height: GRASS_TOP, kind: SurfaceKind::Ground };
        self.each_feature(p, &mut |ft| self.eval_feature(ft, p, &mut best));
        best
    }

    /// Height of the surface under `p`: see [`surface_height`].
    pub fn surface_height(&self, p: Vec2) -> f32 {
        self.surface_at(p).height
    }
}

/// How high the surface is at map point `p`, in metres above the ground datum: open ground
/// ([`GRASS_TOP`]), pavement, asphalt, kerb, door step, deck, the top rail of a fence, or the roof
/// of the building `p` is inside. The max of everything drawn there. Feet rest exactly at this height.
pub fn surface_height(map: &MapData, p: Vec2) -> f32 {
    map.surface_height(p)
}

/// Grid of [`Feature`]s over the map, built with `MapData::build_index`.
#[derive(Debug)]
pub(super) struct SurfaceGrid {
    w: usize,
    h: usize,
    cells: Vec<Vec<Feature>>,
    pub(super) doors: Vec<Option<Door>>,
}

impl SurfaceGrid {
    pub(super) fn build(map: &MapData, cell_m: f32, w: usize, h: usize) -> SurfaceGrid {
        let mut cells = vec![Vec::new(); w * h];
        let clamp = |v: f32, n: usize| ((v / cell_m).floor().max(0.0) as usize).min(n - 1);
        map.all_features(&mut |(lo, hi), ft| {
            for cy in clamp(lo.y, h)..=clamp(hi.y, h) {
                for cx in clamp(lo.x, w)..=clamp(hi.x, w) {
                    cells[cy * w + cx].push(ft);
                }
            }
        });
        let doors = map.buildings.iter().map(|b| door_of(b, &map.roads)).collect();
        SurfaceGrid { w, h, cells, doors }
    }

    fn cell(&self, p: Vec2) -> &[Feature] {
        let cell = super::GRID_CELL_M;
        let cx = ((p.x / cell).floor().max(0.0) as usize).min(self.w - 1);
        let cy = ((p.y / cell).floor().max(0.0) as usize).min(self.h - 1);
        &self.cells[cy * self.w + cx]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::test_map;

    fn indexed() -> MapData {
        let mut m = test_map();
        m.build_index();
        m
    }

    #[test]
    fn a_one_sided_sidewalk_is_paved_on_its_side_only() {
        let mut m = test_map();
        let r = m.roads.iter().position(|w| w.walk_m > 0.0 && w.points.len() >= 2).unwrap();
        m.roads[r].walk_sides = crate::map::WalkSides::Left;
        m.build_index();
        let w = m.roads[r].clone();
        let (a, b) = (w.points[0], w.points[1]);
        let len = (b.x - a.x).hypot(b.y - a.y);
        let (ux, uy) = ((b.x - a.x) / len, (b.y - a.y) / len);
        // A quarter of the way along, clear of junctions.
        let mid = Vec2::new(a.x + (b.x - a.x) * 0.25, a.y + (b.y - a.y) * 0.25);
        let off = w.width * 0.5 + w.verge_m + w.walk_m * 0.5;
        // Left of the way's direction is (-uy, ux).
        let left = Vec2::new(mid.x - uy * off, mid.y + ux * off);
        let right = Vec2::new(mid.x + uy * off, mid.y - ux * off);
        assert_eq!(m.surface_at(left).kind, SurfaceKind::Pavement);
        assert_ne!(m.surface_at(right).kind, SurfaceKind::Pavement);
        assert_eq!(w.walk_on(true), w.walk_m);
        assert_eq!(w.walk_on(false), 0.0);
    }

    #[test]
    fn each_surface_type_has_its_height() {
        let mut m = indexed();
        // Main road y = 100, width 8: asphalt, kerb at 4.0..4.18, pavement to 5.8, grass beyond.
        assert_eq!(m.surface_at(Vec2::new(70.0, 100.0)).kind, SurfaceKind::Road);
        assert_eq!(m.surface_height(Vec2::new(70.0, 100.0)), ASPHALT_TOP);
        let k = m.surface_at(Vec2::new(70.0, 104.09));
        assert_eq!((k.kind, k.height), (SurfaceKind::Kerb, KERB_TOP));
        let p = m.surface_at(Vec2::new(70.0, 105.0));
        assert_eq!((p.kind, p.height), (SurfaceKind::Pavement, PAVEMENT_TOP));
        assert_eq!(m.surface_at(Vec2::new(60.0, 60.0)).kind, SurfaceKind::Ground);
        // Fence top (the 1.8 m fence along y = 40) and roof (a 7 m flat... pitched house).
        let f = m.surface_at(Vec2::new(30.0, 40.0));
        assert_eq!((f.kind, f.height), (SurfaceKind::FenceTop, 1.8));
        let r = m.surface_at(Vec2::new(27.0, 77.0));
        assert_eq!(r.kind, SurfaceKind::Roof);
        assert!(r.height > 7.0 - ROOF_EAVE_DROP && r.height <= 7.0 + 2.2, "{}", r.height);
        // Deck.
        m.props.push(crate::map::Prop { kind: PropKind::Deck, pos: Vec2::new(80.0, 60.0) });
        m.build_index();
        let d = m.surface_at(Vec2::new(80.0, 60.0));
        assert_eq!((d.kind, d.height), (SurfaceKind::Deck, DECK_TOP));
    }

    #[test]
    fn kerbs_are_cut_at_a_junction_and_present_elsewhere() {
        let m = indexed();
        // The side street (x = 100, width 6) meets the main road (y = 100): no kerb across its mouth ...
        let mouth = m.surface_at(Vec2::new(100.0, 104.09));
        assert_ne!(mouth.kind, SurfaceKind::Kerb, "kerb across the junction mouth");
        assert_eq!(mouth.kind, SurfaceKind::Road);
        // ... and a kerb either side of it on the main road, and along the side street.
        assert_eq!(m.surface_at(Vec2::new(90.0, 104.09)).kind, SurfaceKind::Kerb);
        assert_eq!(m.surface_at(Vec2::new(103.09, 150.0)).kind, SurfaceKind::Kerb);
        // The runs agree: none covers the junction mouth.
        for (side, s0, s1) in kerb_runs(&m, WayKind::Road, 0, 0) {
            if side > 0.0 {
                assert!(!(s0 < 100.0 && s1 > 100.0), "run {s0}..{s1} crosses the side street");
            }
        }
    }

    #[test]
    fn index_and_scan_agree() {
        let slow = test_map();
        let fast = indexed();
        let mut n = 0;
        for ix in 0..200 {
            for iy in 0..100 {
                let p = Vec2::new(ix as f32 + 0.37, iy as f32 * 2.0 + 0.61);
                assert_eq!(slow.surface_at(p), fast.surface_at(p), "{p:?}");
                n += 1;
            }
        }
        assert_eq!(n, 20_000);
    }

    #[test]
    fn door_step_and_pitched_roof() {
        let m = indexed();
        let b = &m.buildings[0];
        let door = door_of(b, &m.roads).expect("a house has a door");
        let c = door.step_centre();
        assert_eq!(m.surface_at(c).kind, SurfaceKind::Step);
        assert_eq!(m.surface_height(c), STEP_TOP);
        let roof = pitched_roof(b).expect("a rectangular house has a pitched roof");
        let (r0, r1) = roof.ridge_ends();
        let mid = Vec2::new((r0.x + r1.x) * 0.5, (r0.y + r1.y) * 0.5);
        assert!((roof.height_at(mid) - roof.ridge).abs() < 1e-4);
        assert!((roof_height(b, Vec2::new(21.0, 77.0)) - roof.eave).abs() < 1.0);
    }
}
