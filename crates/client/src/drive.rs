//! The client side of the controller. The controller itself ([`sim::motion::Driver`]) is the sim's: the player,
//! the squad, the crew, people and pets all move by it. Here: a Bevy resource wrapping it with the client-only
//! questions (what surface a climbing animal is on, its skeleton's gait numbers), the camera's guards against ending
//! up inside a building, and the scripted course runs ([`Script`]), which feed the same [`Input`] a keyboard would.

use sim::map::{nearest_on_boundary, outset, pitched_roof, MapData, Vec2};

use crate::world_mesh::{roof_boxes, PARAPET_OUT, PARAPET_RISE};
pub use sim::motion::drive::{Input, Member, Place, TICK, VERDICT_SHOWN_S};
use traverse::{Mode, World3D};

/// The driven animal as a Bevy resource: derefs to the sim's [`sim::motion::Driver`].
#[derive(bevy::prelude::Resource, Clone)]
pub struct Driver(pub sim::motion::Driver);

impl std::ops::Deref for Driver {
    type Target = sim::motion::Driver;
    fn deref(&self) -> &sim::motion::Driver {
        &self.0
    }
}

impl std::ops::DerefMut for Driver {
    fn deref_mut(&mut self) -> &mut sim::motion::Driver {
        &mut self.0
    }
}

impl Driver {
    pub fn new(map: &MapData, start: Vec2, name: Option<&str>, species: &str) -> Result<Driver, String> {
        sim::motion::Driver::new(map, start, name, species).map(Driver)
    }

    /// What the animal climbing is on: the surface kind and distance (to its front), and the unit direction from the
    /// animal to it, map coordinates. The nearest wall, pipe, trunk or fence side within climbing reach.
    pub fn climb_surface(&self) -> Option<(Vec2, crate::engine::gait::Surface)> {
        use crate::engine::gait::Surface;
        let p = self.body.pos.xy();
        let r = traverse::body::CLIMB_REACH_M + 0.15;
        let mut best: Option<(f32, Vec2, Surface)> = None;
        let mut offer = |c: Vec2, radius: f32, pipe: bool, thick: f32| {
            let (dx, dy) = (c.x - p.x, c.y - p.y);
            let d = dx.hypot(dy);
            if d < 1e-4 {
                return;
            }
            let dist = (d - radius - thick).max(0.02);
            let s = if pipe { Surface::Pipe { dist, radius } } else { Surface::Wall { dist } };
            if best.as_ref().map_or(true, |b| dist < b.0) {
                best = Some((dist, Vec2::new(dx / d, dy / d), s));
            }
        };
        for d in self.world.pipes_near(p, r) {
            offer(d.pos, d.diameter_cm * 0.005, true, 0.0);
        }
        for t in self.world.trees_near(p, r) {
            offer(t.pos, t.trunk_radius_m, true, 0.0);
        }
        for (_, q) in self.world.walls_near(p, r) {
            offer(q, 0.0, false, 0.0);
        }
        for (fi, q) in self.world.fences_near(p, r) {
            offer(q, 0.0, false, self.world.fence(fi).top_width_cm * 0.005);
        }
        best.map(|b| (b.1, b.2))
    }
}

// ---------------------------------------------------------------------------------------------------------------
// The camera must never end up inside a building.

/// A camera that ends up over a roof stays at least this far above it, metres (the near plane is 5 cm).
pub const CAM_MARGIN: f32 = 0.1;

thread_local! {
    /// The building whose rooms the camera may be in: the one the animal is inside (set by [`with_open`]).
    static OPEN: std::cell::Cell<Option<u32>> = const { std::cell::Cell::new(None) };
}

/// The building the animal (its head at `target`) is inside, below the roof, if any.
pub fn home_of(w: &World3D, target: bevy::prelude::Vec3) -> Option<u32> {
    let xy = Vec2::new(target.x, -target.z);
    let bi = w.building_at(xy)?;
    (w.interior(bi).is_some() && w.below_roof(bi, xy, target.y)).then_some(bi)
}

/// Run `f` with the rooms of the animal's building open to the camera.
pub fn with_open<R>(w: &World3D, target: bevy::prelude::Vec3, f: impl FnOnce() -> R) -> R {
    let prev = OPEN.with(|o| o.replace(home_of(w, target)));
    let r = f();
    OPEN.with(|o| o.set(prev));
    r
}

/// The solid parts of buildings drawn over the column at map point `xy`, as `(bottom, top)` heights: the walls
/// and roof over the footprint (from the ground to the roof surface), a pitched roof's overhang (from the eave
/// to the roof surface: the drawn roof is closed underneath at the eave), a flat roof's parapet, and the
/// chimneys and rooftop units on top. These are what is drawn, so the camera test and the push-out see every
/// piece of roof, not just the wall footprint.
pub fn solids_over(w: &World3D, xy: Vec2) -> Vec<(f32, f32)> {
    let mut out = Vec::new();
    let open = OPEN.with(|o| o.get());
    for bi in w.buildings_near(xy) {
        let b = &w.map().buildings[bi as usize];
        let in_walls = traverse::world::point_in_polygon(xy, &b.footprint);
        // Inside a building with an interior, its levels' rooms are open: the solid parts of the column are under the
        // lowest floor, the slabs between levels and the roof above the top one. The outer wall stays solid.
        let open_inside = open == Some(bi) && in_walls && sim::map::dist_to_boundary(&b.footprint, xy) >= sim::map::OUTER_WALL_M;
        let levels: Vec<(f32, f32)> = match w.interior(bi) {
            Some(it) if open_inside => it.levels.iter().map(|l| (l.floor_z, it.ceiling(b, l, xy))).filter(|(f, c)| c - f > 0.3).collect(),
            _ => Vec::new(),
        };
        if !levels.is_empty() {
            let top = sim::map::roof_height(b, xy);
            let mut lo = f32::NEG_INFINITY;
            for (f, c) in &levels {
                out.push((lo, *f));
                lo = *c;
            }
            out.push((lo, top));
            for (c, size) in roof_boxes(b, bi as usize) {
                let (dx, dz) = ((xy.x - c.x).abs(), (-xy.y - c.z).abs());
                if dx <= size.x * 0.5 && dz <= size.z * 0.5 {
                    out.push((c.y - size.y * 0.5, c.y + size.y * 0.5));
                }
            }
            continue;
        }
        match pitched_roof(b) {
            Some(r) => {
                if in_walls {
                    out.push((f32::NEG_INFINITY, r.height_at(xy)));
                } else if traverse::world::point_in_polygon(xy, &r.corners) {
                    // The overhang, given the thickness of rafters and gutter: at its edge the roof plane alone is no
                    // thicker than paper, and a line of sight sampled through it would pass.
                    out.push((r.eave - 0.12, r.height_at(xy).max(r.eave) + 0.08));
                }
            }
            None => {
                if in_walls {
                    out.push((f32::NEG_INFINITY, b.height));
                }
                let near_edge = nearest_on_boundary(&b.footprint, xy).1 <= PARAPET_OUT + 0.02;
                if near_edge && (in_walls || traverse::world::point_in_polygon(xy, &outset(&b.footprint, PARAPET_OUT))) {
                    out.push((b.height, b.height + PARAPET_RISE));
                }
            }
        }
        for (c, size) in roof_boxes(b, bi as usize) {
            let (dx, dz) = ((xy.x - c.x).abs(), (-xy.y - c.z).abs());
            if dx <= size.x * 0.5 && dz <= size.z * 0.5 {
                out.push((c.y - size.y * 0.5, c.y + size.y * 0.5));
            }
        }
    }
    out
}

/// Whether the point (Bevy coordinates: x east, y up, -z north) is inside any drawn building part: its walls, its
/// roof (overhang included), a parapet, a chimney or a rooftop unit.
pub fn inside_building(w: &World3D, p: bevy::prelude::Vec3) -> bool {
    solids_over(w, Vec2::new(p.x, -p.z)).iter().any(|&(lo, hi)| p.y >= lo && p.y < hi)
}

/// The height the camera must be lifted to when it is inside, or within `margin` of, a drawn building part over
/// its column (just under an eave counts too: the near plane would cut it). Repeats until clear, since the lift
/// may bring it to a chimney above.
fn roof_top(w: &World3D, p: bevy::prelude::Vec3, margin: f32) -> Option<f32> {
    let solids = solids_over(w, Vec2::new(p.x, -p.z));
    let mut y = p.y;
    for _ in 0..8 {
        match solids.iter().filter(|&&(lo, hi)| y >= lo - margin && y < hi + margin).map(|&(_, hi)| hi + margin).reduce(f32::max) {
            Some(top) => y = top,
            None => break,
        }
    }
    (y > p.y).then_some(y)
}

/// One frame's easing of the camera's offset from the animal's head towards `want`, share `k` of the way: the
/// direction turns round the animal and the length eases, so the camera never swings through the animal.
pub fn ease_offset(prev: bevy::prelude::Vec3, want: bevy::prelude::Vec3, k: f32) -> bevy::prelude::Vec3 {
    use bevy::prelude::Quat;
    let (lp, lw) = (prev.length(), want.length());
    if lp < 1e-4 || lw < 1e-4 {
        return prev.lerp(want, k);
    }
    let turn = Quat::IDENTITY.slerp(Quat::from_rotation_arc(prev / lp, want / lw), k);
    turn * (prev / lp) * (lp + (lw - lp) * k)
}

/// The camera keeps this far from any wall, metres: the near plane is 5 cm, and a camera closer than this to a wall
/// fills the screen with the wall's flat colour.
pub const CAM_CLEARANCE: f32 = 0.2;
/// Samples along the line of sight, and the share of the wanted distance a view must keep to count as open.
const SIGHT_STEPS: u32 = 24;
const OPEN_SHARE: f32 = 0.8;
/// Turns tried about the animal when the way back is walled in, radians, nearest to the wanted view first.
const TURN_STEP: f32 = std::f32::consts::PI / 12.0;

/// How close under an eave a climbing animal is mantling onto the roof (the camera goes over the roof, not under).
pub const MANTLE_BAND_M: f32 = 0.6;
/// The camera tilts toward overhead before it comes closer than this to the animal.
const MIN_VIEW_M: f32 = 0.9;

/// Whether `p` is within `margin` of a drawn building part, sideways (a roof above or below is [`roof_top`]'s).
pub fn near_wall(w: &World3D, p: bevy::prelude::Vec3, margin: f32) -> bool {
    use bevy::prelude::Vec3;
    inside_building(w, p)
        || (0..8).any(|k| {
            let a = k as f32 * std::f32::consts::FRAC_PI_4;
            inside_building(w, p + Vec3::new(a.cos(), 0.0, a.sin()) * margin)
        })
}

/// [`inside_scenery`] at `p` or anywhere within `margin` of it round about: the camera keeps that far off a fence or
/// hedge face, as it does off a wall.
pub fn near_scenery(w: &World3D, p: bevy::prelude::Vec3, target: bevy::prelude::Vec3, margin: f32) -> bool {
    use bevy::prelude::Vec3;
    inside_scenery(w, p, target)
        || (0..8).any(|k| {
            let a = k as f32 * std::f32::consts::FRAC_PI_4;
            inside_scenery(w, p + Vec3::new(a.cos(), 0.0, a.sin()) * margin, target)
        })
}

/// Whether `p` is inside a solid thing other than a building, for the camera: a fence, wall or hedge's body (a hedge
/// its full 0.9 m), a shrub, car, shed or other yard object, a bin, post or other solid prop, a tree's trunk or the
/// leafy mass under its canopy. One that holds `target` (the animal's head: in a hedge, climbing through a crown) does
/// not count, or the camera would be pulled onto the animal.
pub fn inside_scenery(w: &World3D, p: bevy::prelude::Vec3, target: bevy::prelude::Vec3) -> bool {
    let (xy, txy) = (Vec2::new(p.x, -p.z), Vec2::new(target.x, -target.z));
    let d2 = |a: Vec2, b: Vec2| (a.x - b.x).hypot(a.y - b.y);
    for (fi, on) in w.fences_near(xy, 0.5) {
        let f = w.fence(fi);
        let half = match f.material {
            sim::map::FenceMaterial::Hedge => 0.45,
            sim::map::FenceMaterial::Brick | sim::map::FenceMaterial::Stone => 0.15,
            _ => 0.07,
        };
        let holds_target = w.fences_near(txy, half).any(|(fj, _)| fj == fi) && target.y < f.height + 0.05;
        // An animal inside a hedge is seen from inside it, close by (the leaves are one-sided, so the camera looks
        // through them at the animal), never from outside, where the hedge would fill the frame.
        if d2(xy, on) <= half && p.y < f.height + 0.05 && (!holds_target || d2(xy, txy) > 0.7) {
            return true;
        }
    }
    let s = w.map().surface_at(xy);
    if matches!(s.kind, sim::map::SurfaceKind::Object | sim::map::SurfaceKind::Deck) && p.y < s.height + 0.05 {
        // A car's body is solid to the camera (only the gap under it is open: an animal under a car is seen from low
        // down); another object holding the animal (a shrub it is in) is not.
        let car = w.under_car_floor(xy);
        let open_under_car = car.is_some_and(|g| p.y < g + sim::map::CAR_CLEARANCE_M);
        let same = car.is_none() && d2(xy, txy) < 0.6 && target.y < s.height + 0.05;
        if !open_under_car && !same {
            return true;
        }
    }
    for t in w.trees_near(xy, 14.0) {
        let d = d2(xy, t.pos);
        let canopy = t.canopy_z();
        if d < t.trunk_radius_m + 0.08 && p.y < t.height_m * 0.85 {
            return true;
        }
        let lower = (canopy - (canopy - t.lowest_branch_m) * 0.75).max(t.lowest_branch_m);
        let in_crown = |q: Vec2, y: f32| d2(q, t.pos) < t.crown_radius_m * 0.85 && y > lower && y < canopy - 0.05;
        if in_crown(xy, p.y) && !in_crown(txy, target.y) {
            return true;
        }
    }
    false
}

/// How far (0..=1) along `target -> target + offset` the line of sight runs before it enters a building.
fn open_fraction(w: &World3D, target: bevy::prelude::Vec3, offset: bevy::prelude::Vec3) -> f32 {
    for i in 1..=SIGHT_STEPS {
        let p = target + offset * (i as f32 / SIGHT_STEPS as f32);
        if inside_building(w, p) || inside_scenery(w, p, target) {
            return (i - 1) as f32 / SIGHT_STEPS as f32;
        }
    }
    1.0
}

/// Where the camera goes for the wanted spot `desired` (the orbit point round `target`, the animal's head): the
/// wanted spot when the way is open; else the spot turned round the animal to the nearest side that is open, so a
/// wall at the animal's back shows the animal rather than the wall; else (walled in all round) the nearest open
/// point along the best line. Never inside a building, and never within [`CAM_CLEARANCE`] of a wall; a camera
/// that would graze a roof is lifted to [`CAM_MARGIN`] over it. The animal itself may be on that roof.
pub fn clear_camera(w: &World3D, target: bevy::prelude::Vec3, desired: bevy::prelude::Vec3) -> bevy::prelude::Vec3 {
    with_open(w, target, || clear_camera_in(w, target, desired))
}

fn clear_camera_in(w: &World3D, target: bevy::prelude::Vec3, desired: bevy::prelude::Vec3) -> bevy::prelude::Vec3 {
    use bevy::prelude::Quat;
    let offset = desired - target;
    let mut best = (open_fraction(w, target, offset), offset);
    if best.0 < OPEN_SHARE {
        for k in 1..=(std::f32::consts::PI / TURN_STEP) as u32 {
            for sign in [1.0_f32, -1.0] {
                let turned = Quat::from_rotation_y(sign * k as f32 * TURN_STEP) * offset;
                let f = open_fraction(w, target, turned);
                if f >= OPEN_SHARE {
                    best = (f, turned);
                    break;
                }
                if f > best.0 {
                    best = (f, turned);
                }
            }
            if best.0 >= OPEN_SHARE {
                break;
            }
        }
    }
    // Walled in on every side (a slot between a wall and a fence, a corner): rather than shrink onto the animal's head,
    // tilt the line up toward overhead, where the way out of a slot is.
    let len = offset.length();
    if best.0 * len < MIN_VIEW_M && len > 0.01 {
        let dir = best.1.normalize();
        for lift in [0.35_f32, 0.55, 0.75, 0.9] {
            let up = (dir * (1.0 - lift) + bevy::prelude::Vec3::Y * lift).normalize() * len;
            let f = open_fraction(w, target, up);
            if f * len > best.0 * len + 0.2 {
                best = (f, up);
            }
            if best.0 * len >= MIN_VIEW_M {
                break;
            }
        }
    }
    let (mut f, offset) = best;
    while f > 0.0 && (near_wall(w, target + offset * f, CAM_CLEARANCE) || near_scenery(w, target + offset * f, target, CAM_CLEARANCE)) {
        f = (f - 1.0 / SIGHT_STEPS as f32).max(0.0);
    }
    let mut cam = target + offset * f;
    // Nowhere to stand off (a wedge where a fence meets a wall, a slot): look down from over the animal, a little to
    // the open side, under anything overhead. The walls beside a camera looking down do not fill the frame.
    if (cam - target).length() < 0.35 && OPEN.with(|o| o.get()).is_none() {
        let away = bevy::prelude::Vec3::new(offset.x, 0.0, offset.z).normalize_or_zero();
        for (h, s) in [(1.6_f32, 0.45_f32), (1.6, 0.25), (1.25, 0.35), (0.95, 0.3), (0.7, 0.25)] {
            let p = target + bevy::prelude::Vec3::Y * h + away * s;
            if near_wall(w, p, CAM_CLEARANCE * 0.5) {
                continue;
            }
            let over = solids_over(w, Vec2::new(p.x, -p.z)).iter().any(|&(lo, hi)| p.y > lo - CAM_MARGIN && p.y < hi + CAM_MARGIN);
            let clear_line = (1..=8).all(|i| {
                let q = target + (p - target) * (i as f32 / 8.0);
                !inside_building(w, q) && !inside_scenery(w, q, target)
            });
            if !over && clear_line {
                return p;
            }
        }
    }
    // Indoors the camera stays in the animal's level: between its floor and its ceiling, under the attic's roof.
    if let Some(bi) = OPEN.with(|o| o.get()) {
        let xy = Vec2::new(cam.x, -cam.z);
        let b = &w.map().buildings[bi as usize];
        if let Some(it) = w.interior(bi) {
            if traverse::world::point_in_polygon(xy, &b.footprint) {
                let txy = Vec2::new(target.x, -target.z);
                if let Some(l) = it.level_at(b, txy, target.y - 0.05).map(|li| it.levels[li]) {
                    let ceil = it.ceiling(b, &l, xy);
                    cam.y = cam.y.clamp(l.floor_z + 0.12, (ceil - 0.12).max(l.floor_z + 0.12));
                    return cam;
                }
            }
        }
    }
    // A camera grazing a roof part is lifted over it, unless the animal is well below that part (climbing a pipe under
    // the eave): then the roof would hide it, so the camera drops under the eave instead. An animal within
    // [`MANTLE_BAND_M`] of the eave is about to mantle onto the roof: under the eave the camera would sit on its head
    // looking at the gutter, so it goes over the roof and looks down at the edge the animal comes up over.
    let solids = solids_over(w, Vec2::new(cam.x, -cam.z));
    if let Some(&(lo, _)) = solids.iter().filter(|&&(lo, hi)| cam.y >= lo - CAM_MARGIN && cam.y < hi + CAM_MARGIN).min_by(|a, b| a.0.total_cmp(&b.0)) {
        if lo.is_finite() && target.y < lo - MANTLE_BAND_M && lo - CAM_MARGIN > 0.3 {
            cam.y = lo - CAM_MARGIN;
            return cam;
        }
    }
    if let Some(top) = roof_top(w, cam, CAM_MARGIN) {
        cam.y = top;
    }
    cam
}

// ---------------------------------------------------------------------------------------------------------------
// The scripted run.

/// One leg of the script: go to `to` (map metres), then the next.
#[derive(Clone, Copy, Debug)]
pub struct Leg {
    pub stage: &'static str,
    pub to: Vec2,
    pub run: bool,
    pub sneak: bool,
    /// Press the jump key once when this close to `to`; the leg ends when the animal is down again.
    pub jump_within: Option<f32>,
    pub timeout_s: f32,
}

/// Seconds without progress after which a leg is given up.
const GIVE_UP_S: f32 = 1.6;
const ARRIVE_M: f32 = 0.04;

/// One waypoint of `--script route`: map metres, and whether the leg to it is run.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RoutePoint {
    pub at: Vec2,
    pub run: bool,
}

impl RoutePoint {
    /// `"X,Y X,Yr ..."` (space- or `;`-separated; a trailing `r` runs that leg).
    pub fn parse_list(s: &str) -> Result<Vec<RoutePoint>, String> {
        s.split(|c: char| c == ';' || c.is_whitespace())
            .filter(|p| !p.is_empty())
            .map(|p| {
                let (body, run) = match p.strip_suffix(['r', 'R']) {
                    Some(b) => (b, true),
                    None => (p, false),
                };
                let (x, y) = body.split_once(',').ok_or_else(|| format!("--route: '{p}' is not X,Y"))?;
                let (x, y): (f32, f32) = (x.trim().parse().map_err(|_| format!("--route: bad x in '{p}'"))?, y.trim().parse().map_err(|_| format!("--route: bad y in '{p}'"))?);
                Ok(RoutePoint { at: Vec2::new(x, y), run })
            })
            .collect()
    }
}

pub struct Script {
    pub legs: Vec<Leg>,
    idx: usize,
    leg_time: f32,
    jumped_at: Option<f32>,
    announced: Option<usize>,
    pub finished: bool,
    /// `--script explore`: legs are drawn as the run goes (see `explore.rs`).
    pub explore: Option<crate::explore::Explorer>,
    /// Explore only: the closest the body has come to the leg's target, and the seconds since it last got closer.
    best_d: f32,
    since_best: f32,
}

impl Script {
    /// The sandbox course run: garden, hole, fence, tree, roof, alley jump, roof, sneak. Points are metres from the
    /// course's south-west corner. Every individual gets the same legs; what each one manages differs.
    pub fn course(course: &traverse::course::Course) -> Script {
        let c = |x: f32, y: f32| course.at(x, y);
        let leg = |stage, to, run, sneak, jump_within, timeout_s| Leg { stage, to, run, sneak, jump_within, timeout_s };
        let legs = vec![
            leg("garden", c(6.0, 8.0), false, false, None, 8.0),
            leg("hole", c(10.06, 8.6), true, false, None, 6.0),
            leg("hole", c(10.06, 11.6), false, false, None, 5.0),
            leg("fence", c(7.0, 10.0), true, false, None, 6.0),
            leg("fence", c(13.5, 10.0), false, false, None, 8.0),
            leg("tree", c(14.0, 8.9), false, false, None, 5.0),
            leg("tree", c(14.0, 7.4), false, false, None, 8.0),
            leg("roof", c(14.0, 3.0), false, false, None, 8.0),
            leg("roof", c(17.5, 2.5), true, false, None, 6.0),
            leg("alley jump", c(9.0, 2.5), true, false, Some(1.5), 6.0),
            leg("roof", c(4.0, 2.5), true, false, None, 6.0),
            leg("sneak", c(1.5, 2.5), false, true, None, 8.0),
        ];
        Script { legs, idx: 0, leg_time: 0.0, jumped_at: None, announced: None, finished: false, explore: None, best_d: f32::MAX, since_best: 0.0 }
    }

    /// The short scripted scenes for the animation frame strips (`--script NAME`): one move each, over the course.
    /// `walk`, `run`, `sneak`, `jump` on the garden lawn; `climb` up the fence side; `balance` the climb and then along
    /// the fence top. Every individual gets the same legs.
    pub fn scenario(name: &str, course: &traverse::course::Course) -> Option<Script> {
        let c = |x: f32, y: f32| course.at(x, y);
        let leg = |stage, to, run, sneak, jump_within, timeout_s| Leg { stage, to, run, sneak, jump_within, timeout_s };
        let legs = match name {
            "course" => return Some(Script::course(course)),
            "walk" => vec![leg("walk", c(13.0, 7.0), false, false, None, 16.0)],
            "run" => vec![leg("run", c(13.0, 7.0), true, false, None, 6.0), leg("run", c(2.5, 7.0), true, false, None, 6.0)],
            "sneak" => vec![leg("sneak", c(9.0, 7.0), false, true, None, 20.0)],
            "jump" => vec![leg("run", c(6.0, 7.0), true, false, None, 6.0), leg("jump", c(12.0, 7.0), true, false, Some(2.5), 6.0)],
            "climb" => vec![leg("approach", c(7.0, 8.2), false, false, None, 8.0), leg("climb", c(7.0, 10.0), false, false, None, 8.0)],
            "balance" => vec![
                leg("approach", c(7.0, 8.2), false, false, None, 8.0),
                leg("climb", c(7.0, 10.0), false, false, None, 8.0),
                leg("balance", c(13.5, 10.0), false, false, None, 14.0),
            ],
            _ => return None,
        };
        Some(Script { legs, idx: 0, leg_time: 0.0, jumped_at: None, announced: None, finished: false, explore: None, best_d: f32::MAX, since_best: 0.0 })
    }

    /// `--script route`: walk (or run) to each waypoint in turn over the real map. The animal starts on the first
    /// point; a leg it cannot finish (a wall it cannot climb, a closed yard) is given up after a generous timeout or
    /// [`GIVE_UP_S`] without progress, and the next one starts from wherever it is.
    pub fn route(points: &[RoutePoint]) -> Script {
        let mut legs = Vec::new();
        for (i, w) in points.iter().enumerate().skip(1) {
            let prev = points[i - 1].at;
            let d = (w.at.x - prev.x).hypot(w.at.y - prev.y);
            // About twice a walking raccoon's time, plus a little for a climb: a wall it keeps trying to climb (refused
            // climbs do not count as a stall) must not hold the whole route up.
            legs.push(Leg { stage: "route", to: w.at, run: w.run, sneak: false, jump_within: None, timeout_s: d / 0.9 + 6.0 });
        }
        Script { legs, idx: 0, leg_time: 0.0, jumped_at: None, announced: None, finished: false, explore: None, best_d: f32::MAX, since_best: 0.0 }
    }

    /// `--script explore`: an endless random exploration of the map for `duration_s` seconds of script time.
    pub fn explore(map: &MapData, seed: u64, duration_s: f32) -> Script {
        Script {
            legs: Vec::new(),
            idx: 0,
            leg_time: 0.0,
            jumped_at: None,
            announced: None,
            finished: false,
            explore: Some(crate::explore::Explorer::new(map, seed, duration_s)),
            best_d: f32::MAX,
            since_best: 0.0,
        }
    }

    pub fn leg(&self) -> Option<&Leg> {
        self.legs.get(self.idx)
    }

    /// Where the course starts: a few metres into the garden, facing east.
    pub fn start(course: &traverse::course::Course) -> Vec2 {
        course.at(2.0, 7.0)
    }

    /// This tick's input, or `None` once the script is over. Writes a line to the driver's log at each new stage.
    pub fn input(&mut self, d: &mut Driver, dt: f32) -> Option<Input> {
        if let Some(e) = self.explore.as_mut() {
            e.observe(d, dt);
            if let Some(line) = e.report_due(d.clock) {
                d.say(format!("explore: {line}"));
            }
            if d.clock >= e.duration_s {
                self.finished = true;
                return None;
            }
        }
        loop {
            if self.idx >= self.legs.len() {
                if let Some(e) = self.explore.as_mut() {
                    let more = e.next_legs(d);
                    if more.is_empty() {
                        return Some(Input::default());
                    }
                    self.legs.extend(more);
                }
            }
            let leg = *self.legs.get(self.idx)?;
            if self.announced != Some(self.idx) && self.legs.get(self.idx.wrapping_sub(1)).map_or(true, |p| p.stage != leg.stage) {
                d.say(format!("script: {}", leg.stage));
            }
            self.announced = Some(self.idx);
            let here = d.pos();
            let (dx, dy) = (leg.to.x - here.x, leg.to.y - here.y);
            let dist = dx.hypot(dy);
            self.leg_time += dt;
            let landed = self.jumped_at.map_or(false, |t| self.leg_time - t > 0.25 && d.body.mode == Mode::Ground);
            let arrived = leg.jump_within.is_none() && dist <= ARRIVE_M;
            let mut gave_up = self.leg_time >= leg.timeout_s || d.stalled >= GIVE_UP_S;
            if self.explore.is_some() {
                // Sliding along a wall is not a stall to the driver: give up a leg that has not got 0.5 m closer in 3 s
                // on the ground, or 10 s while climbing (a pipe or trunk is climbed straight up, making no ground).
                if dist < self.best_d - 0.5 {
                    self.best_d = dist;
                    self.since_best = 0.0;
                } else {
                    let climbing = matches!(d.body.mode, Mode::Climbing { .. } | Mode::Airborne { .. });
                    self.since_best += if climbing { dt * 0.3 } else { dt };
                }
                gave_up |= self.since_best >= 3.0;
                // And never more than 15 s on one leg on the ground (sliding along a wall can keep making half-metre
                // gains for ever).
                gave_up |= self.leg_time >= 15.0 && matches!(d.body.mode, Mode::Ground);
            }
            if landed || arrived || gave_up {
                if let Some(e) = self.explore.as_mut() {
                    e.leg_ended(landed || arrived);
                }
                self.idx += 1;
                // An explorer's queue is one act (the route there, then the climb, the walk, the jump): every leg after
                // one it gave up on starts from where that one should have ended, so drop them and pick afresh.
                if gave_up && !(landed || arrived) && self.explore.is_some() {
                    let line = format!("explore: gave up {} at {:.1},{:.1} ({:?}) {:.1} m short of {:.1},{:.1} after {:.1} s", leg.stage, here.x, here.y, d.body.mode, dist, leg.to.x, leg.to.y, self.leg_time);
                    d.say(line);
                    self.idx = self.legs.len();
                }
                self.leg_time = 0.0;
                self.best_d = f32::MAX;
                self.since_best = 0.0;
                self.jumped_at = None;
                d.stalled = 0.0;
                if self.idx >= self.legs.len() && self.explore.is_none() {
                    self.finished = true;
                    return None;
                }
                continue;
            }
            let t = d.traits();
            let base = if leg.run { t.run_ms } else { t.walk_ms } * if leg.sneak { traverse::body::SNEAK_FACTOR } else { 1.0 };
            let mag = (dist / (base * TICK).max(1e-4)).min(1.0);
            let dir = if dist > 1e-5 { Vec2::new(dx / dist * mag, dy / dist * mag) } else { Vec2::default() };
            let mut jump = false;
            if let Some(w) = leg.jump_within {
                if self.jumped_at.is_none() && dist <= w && d.body.mode == Mode::Ground {
                    jump = true;
                    self.jumped_at = Some(self.leg_time);
                }
            }
            return Some(Input { dir, run: leg.run, sneak: leg.sneak, jump });
        }
    }

    /// The end-of-run summary, one line.
    pub fn summary(d: &Driver) -> String {
        let c = d.counts;
        format!(
            "{}: {} transitions, jumps {} made / {} refused, squeezes {} made / {} refused, climbs {} made / {} refused, roster switches {}",
            d.me().who.name,
            c.transitions,
            c.jumps,
            c.jumps_refused,
            c.squeezes,
            c.squeezes_refused,
            c.climbs,
            c.climbs_refused,
            c.switches
        )
    }
}
