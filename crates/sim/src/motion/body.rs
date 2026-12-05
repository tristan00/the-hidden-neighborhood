use super::judge::{best_jump, judge, Grip, LinkKind, Reason, Verdict, G, RUN_UP_M, STRETCH_RECOVER_S};
use super::shape::{Fit, Shape};
use super::traits::Traits;
use super::world::{fence_grip, nearest_on_boundary, point_in_polygon, wall_grip, Around, Contact, Scene, Vec3, World3D, SLOP_M};
use crate::map::{FenceMaterial, Owner, Vec2};

pub const SUB_M: f32 = 0.04;
pub const CLIMB_REACH_M: f32 = 0.4;
pub const SNEAK_FACTOR: f32 = 0.4;
pub const SQUEEZE_FACTOR: f32 = 0.5;
pub const JUMP_LINK_RADIUS_M: f32 = 3.0;
pub const MAX_DT: f32 = 1.0;
const VAULT_S: f32 = 0.18;
const VAULT_S_PER_M: f32 = 1.1;
const MANTLE_S: f32 = 0.6;
const MANTLE_REACH: f32 = 0.62;
const CLIMB_MS: (f32, f32) = (0.35, 3.2);
const LEAP_LIFT: f32 = 0.95;
const LEAP_PUSH_MS: f32 = 0.4;
const EDGE_TURNS: u32 = 7;
const ROOF_SLACK_M: f32 = 0.5;
const GRAB_STEP_M: f32 = 0.03;
const LEDGE_M: f32 = 0.08;
const OUT_MS: f32 = 1.6;
const SLIP_MS: f32 = -0.15;
const LEAVE_S: f32 = 0.22;
const CURL_MS: f32 = 15.0;
const CURL_OVER_M: f32 = 0.05;
const SETTLE_M: f32 = 0.02;
const AIR_OVER_M: f32 = 0.03;
const NUDGE: f32 = 0.04;
const NUDGE_M: f32 = 0.01;
const STRETCH_MS: f32 = 4.0;
const OUT_SHARE: f32 = 0.3;
const SLIDES: usize = 3;
const HUG_MS: f32 = 1.2;
const LEDGE_OVER_M: f32 = 0.06;
const PUSH_M: f32 = 0.08;
const PUSHES: usize = 2;
const CLIMB_AHEAD: f32 = 0.4;
pub const ENTRY_REACH_M: f32 = 0.6;
const EDGE_TURN_STEP: f32 = 0.2;

fn heading_vec(a: f32) -> Vec2 {
    Vec2::new(a.cos(), a.sin())
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mode {
    Ground,
    Climbing { to: Vec3, speed: f32, winded: bool, hold: Vec2 },
    Airborne { vel: Vec3, origin: Vec3, peak_z: f32, winded: bool },
    Recovering { left_s: f32 },
    Vault { from: Vec3, to: Vec3, t: f32, dur: f32, wall: bool, winded: bool },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Body {
    pub pos: Vec3,
    pub heading: f32,
    pub mode: Mode,
    pub run_up_m: f32,
    pub shape: Shape,
    pub tight: bool,
    curl: f32,
    run_z: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Intent {
    pub vel: Vec2,
    pub dir: Vec2,
    pub run: bool,
    pub jump: bool,
    pub climb: bool,
    pub sneak: bool,
    pub slack: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct StepReport {
    pub verdict: Option<(LinkKind, Verdict)>,
    pub landed: bool,
    pub mantled: bool,
    pub squeezing: bool,
    pub blocked: bool,
    pub blocked_by: Option<Reason>,
    pub moved_m: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum StepError {
    BadDt(f32),
    BadIntent,
    BadBody,
    BadStart(Vec2),
}

impl std::fmt::Display for StepError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StepError::BadDt(dt) => write!(f, "dt {dt} must be in (0, {MAX_DT}]"),
            StepError::BadIntent => write!(f, "intent direction must be finite"),
            StepError::BadBody => write!(f, "body position is not finite"),
            StepError::BadStart(p) => write!(f, "cannot stand at ({}, {})", p.x, p.y),
        }
    }
}

impl std::error::Error for StepError {}

impl Body {
    pub fn new(w: &World3D, t: &Traits, p: Vec2) -> Result<Body, StepError> {
        Body::shaped(w, t, Shape::of("", t), p)
    }

    pub fn shaped(w: &World3D, t: &Traits, shape: Shape, p: Vec2) -> Result<Body, StepError> {
        if !(p.x.is_finite() && p.y.is_finite()) {
            return Err(StepError::BadStart(p));
        }
        let home = w.building_at(p);
        let z0 = home
            .and_then(|bi| w.interior(bi))
            .and_then(|it| it.levels.iter().find(|l| l.kind == crate::map::LevelKind::Storey))
            .map_or_else(|| home.map_or_else(|| w.map().ground_height(p), |bi| crate::map::roof_height(&w.map().buildings[bi as usize], p)), |l| l.floor_z);
        let around = Around::default();
        let c = w.scene(t, &shape, &around);
        let z = c.floor(p, z0, t.step_up_m());
        let mut b = Body { pos: Vec3::at(p, z), heading: 0.0, mode: Mode::Ground, run_up_m: 0.0, shape, tight: false, curl: 1.0, run_z: z };
        b.refit(&c);
        let fits = c.excess(b.pos, 0.0, b.fit()) <= 0.0 && !c.wet(p) && !c.too_steep(p, z);
        fits.then_some(b).ok_or(StepError::BadStart(p))
    }

    pub fn refit(&mut self, c: &Scene) {
        let fits = |k: &f32| c.excess(self.pos, self.heading, self.shape.stretched(*k)) <= 0.0;
        self.curl = [1.0, 0.8, 0.6, 0.4, 0.2].into_iter().find(fits).unwrap_or(0.0);
    }

    pub fn fit(&self) -> Fit {
        if self.tight { self.shape.slimmed(self.curl) } else { self.shape.stretched(self.curl) }
    }

    pub fn turn(&mut self, c: &Scene, to: f32) -> bool {
        if to == self.heading || matches!(self.mode, Mode::Climbing { .. } | Mode::Vault { .. }) || self.shape.front <= self.shape.r {
            self.heading = to;
            return true;
        }
        let fit = self.fit();
        let after = c.excess(self.pos, to, fit);
        if after <= 0.0 {
            self.heading = to;
            return true;
        }
        let allowed = c.excess(self.pos, self.heading, fit) + 1e-4;
        let stride = c.t.stride_up_m();
        let mut q = self.pos;
        for _ in 0..PUSHES {
            let v = c.push(q, to, fit);
            let p = q.xy() + v * (PUSH_M / v.len().max(1e-6)).min(1.0);
            let z = if self.on_ground() { c.floor(p, q.z, stride) } else { q.z };
            if (z - q.z).abs() > stride || c.wet_at(p, z) {
                break;
            }
            q = Vec3::at(p, z);
            if c.excess(q, to, fit) <= allowed {
                self.pos = q;
                self.heading = to;
                return true;
            }
        }
        if after <= allowed {
            self.heading = to;
        }
        after <= allowed
    }

    pub fn hunch(&mut self, c: &Scene, to: f32, dt: f32) {
        if !self.tight && c.excess(self.pos, to, self.shape.slimmed(self.curl)) <= 0.0 {
            self.tight = true;
        } else {
            self.bend(dt);
        }
    }

    fn bend(&mut self, dt: f32) {
        self.curl = (self.curl - CURL_MS * dt).max(0.0);
    }

    fn settle(&mut self, c: &Scene, dt: f32) {
        let fit = self.fit();
        let now = c.excess(self.pos, self.heading, fit);
        if now <= 0.0 {
            if self.tight && c.excess(self.pos, self.heading, self.shape.stretched(self.curl)) <= 0.0 {
                self.tight = false;
            }
            let more = (self.curl + STRETCH_MS * dt).min(1.0);
            let longer = Body { curl: more, ..*self };
            if more > self.curl && c.excess(self.pos, self.heading, longer.fit()) <= 0.0 {
                self.curl = more;
            }
            return;
        }
        if now <= SETTLE_M {
            return;
        }
        let v = c.push(self.pos, self.heading, fit);
        let q = self.pos.xy() + v * (OUT_MS * dt / v.len().max(1e-6)).min(1.0);
        let stride = c.t.stride_up_m();
        let z = if self.on_ground() { c.floor(q, self.pos.z, stride) } else { self.pos.z };
        if (!self.on_ground() || (z - self.pos.z).abs() <= stride) && !c.wet_at(q, z) && c.excess(Vec3::at(q, z), self.heading, fit) < now {
            self.pos = Vec3::at(q, z);
        }
        if c.excess(self.pos, self.heading, fit) > CURL_OVER_M {
            self.bend(dt);
        }
    }

    pub fn on_ground(&self) -> bool {
        self.mode == Mode::Ground
    }
}

pub fn step_body(w: &World3D, t: &Traits, b: &mut Body, intent: &Intent, dt: f32) -> Result<StepReport, StepError> {
    let (shape, around) = (b.shape, Around::default());
    step_among(&w.scene(t, &shape, &around), b, intent, dt)
}

pub fn step_among(c: &Scene, b: &mut Body, intent: &Intent, dt: f32) -> Result<StepReport, StepError> {
    if !(dt.is_finite() && dt > 0.0 && dt <= MAX_DT) {
        return Err(StepError::BadDt(dt));
    }
    if ![intent.dir.x, intent.dir.y, intent.vel.x, intent.vel.y].iter().all(|v| v.is_finite()) {
        return Err(StepError::BadIntent);
    }
    if !b.pos.is_finite() {
        return Err(StepError::BadBody);
    }
    let mut rep = StepReport::default();
    if b.mode == Mode::Ground && intent.climb {
        try_climb(c, b, intent, &mut rep);
    }
    if b.mode == Mode::Ground && intent.jump {
        launch(c.w, c.t, b, intent, &mut rep);
    }
    let air = Scene { over: AIR_OVER_M, ..*c };
    let mut left = dt;
    while left > 1e-7 {
        let before = b.pos;
        let h = match b.mode {
            Mode::Ground | Mode::Recovering { .. } => left.min(SUB_M / intent.vel.len().max(1e-3)),
            Mode::Airborne { vel, .. } => left.min(SUB_M / vel.xy().len().hypot(vel.z).max(1.0)),
            Mode::Climbing { .. } | Mode::Vault { .. } => left,
        }.max(1e-4).min(left);
        match b.mode {
            Mode::Ground => ground_step(c, b, intent, h, &mut rep),
            Mode::Climbing { to, speed, winded, hold } => {
                let k = (HUG_MS * h / b.pos.xy().dist(hold).max(1e-6)).min(1.0);
                b.pos = Vec3::at(b.pos.xy().lerp(hold, k), b.pos.z);
                climb_step(c, b, to, speed * (1.0 - intent.slack), winded, h, &mut rep)
            }
            Mode::Airborne { .. } => air_step(&air, b, h, &mut rep),
            Mode::Vault { from, to, t, dur, wall, winded } => {
                let t = t + h / dur;
                b.pos = Vec3::at(from.xy().lerp(to.xy(), ease(0.2, 1.0, t)), from.z + (to.z - from.z) * ease(0.0, 0.62, t));
                b.run_z = to.z;
                b.mode = match t < 1.0 {
                    true => Mode::Vault { from, to, t, dur, wall, winded },
                    false if winded => Mode::Recovering { left_s: STRETCH_RECOVER_S },
                    false => Mode::Ground,
                };
                rep.landed |= t >= 1.0;
            }
            Mode::Recovering { left_s } => {
                ground_step(c, b, intent, h, &mut rep);
                if matches!(b.mode, Mode::Recovering { .. }) {
                    b.mode = if left_s - h <= 0.0 { Mode::Ground } else { Mode::Recovering { left_s: left_s - h } };
                }
            }
        }
        rep.moved_m += before.xy().dist(b.pos.xy());
        left -= h;
    }
    let idle = b.on_ground() && !b.tight && b.curl >= 1.0 && intent.vel.len() < 1e-4 && !c.crowded(b);
    if !idle && !matches!(b.mode, Mode::Climbing { .. } | Mode::Vault { .. }) {
        b.settle(if b.on_ground() { c } else { &air }, dt);
    }
    Ok(rep)
}

enum Walk {
    Moved,
    Fell,
    Blocked,
}

fn ground_step(c: &Scene, b: &mut Body, i: &Intent, h: f32, rep: &mut StepReport) {
    let speed = i.vel.len();
    if speed <= 1e-4 {
        b.run_up_m = 0.0;
        b.run_z = b.pos.z;
        return;
    }
    let pace = if b.tight { SQUEEZE_FACTOR } else { 1.0 } * h;
    rep.squeezing = b.tight;
    let unit = i.vel / speed;
    let step = i.vel * pace;
    let allowed = c.excess(b.pos, b.heading, b.fit());
    let mut moved = false;
    let mut delta = step;
    for k in 0..SLIDES {
        match try_walk(c, b, delta, unit, speed, allowed, k == 0) {
            Walk::Moved | Walk::Fell => {
                moved = true;
                break;
            }
            Walk::Blocked => rep.blocked = true,
        }
        let q = b.pos.xy() + delta;
        let z = c.floor(q, b.pos.z, c.t.stride_up_m());
        let n = c.push(Vec3::at(q, if (z - b.pos.z).abs() <= c.t.stride_up_m() { z } else { b.pos.z }), b.heading, b.fit());
        let (l, into) = (n.len(), delta.dot(n));
        if l < 1e-6 || into >= 0.0 && k == 0 {
            break;
        }
        let ease = if k > 0 { (OUT_SHARE * step.len() / l).min(1.0) } else { 0.0 };
        delta += n * (ease - into.min(0.0) / (l * l));
        if delta.dot(step) <= 0.02 * step.len_sq() {
            break;
        }
    }
    let side = unit.perp() * NUDGE_M;
    for (turn, over) in [(NUDGE, 0.0), (-NUDGE, 0.0), (0.0, 1.0), (0.0, -1.0)] {
        if moved || !b.tight {
            break;
        }
        let mut bent = Body { heading: b.heading + turn, ..*b };
        if matches!(try_walk(c, &mut bent, step + side * over, unit, speed, allowed, false), Walk::Moved) {
            *b = bent;
            moved = true;
        }
    }
    'edges: for k in 1..=EDGE_TURNS {
        if moved || !c.wet_at(b.pos.xy() + step, b.pos.z) {
            break;
        }
        for sign in [1.0_f32, -1.0] {
            let ang = sign * k as f32 * EDGE_TURN_STEP;
            if !matches!(try_walk(c, b, step.rot(ang) * ang.cos(), unit, speed, allowed, false), Walk::Blocked) {
                moved = true;
                break 'edges;
            }
        }
    }
    if moved && i.run && !i.sneak && (b.pos.z - b.run_z).abs() <= 0.25 && b.on_ground() {
        b.run_up_m += speed * h;
    } else {
        b.run_up_m = 0.0;
        b.run_z = b.pos.z;
    }
}

fn stuck_at(c: &Scene, b: &Body, at: Vec3, allowed: f32) -> Option<bool> {
    let full = b.shape.stretched(b.curl);
    if c.excess(at, b.heading, full) <= if b.tight { 0.0 } else { allowed } + 1e-5 {
        return Some(false);
    }
    let slim = b.shape.slimmed(b.curl);
    if b.shape.r - b.shape.slim <= 1e-3 && b.shape.crouch >= b.shape.height || c.excess(at, b.heading, slim) > if b.tight { allowed } else { 0.0 } + 1e-5 {
        return None;
    }
    if b.tight {
        return Some(true);
    }
    let mut low = true;
    c.press(at, b.heading, full, &mut |k: Contact| low &= k.lo >= k.base + slim.height - 1e-3);
    let v = c.push(at, b.heading, full);
    (low || c.excess(Vec3::at(at.xy() + v, at.z), b.heading, full) > 0.0).then_some(true)
}

fn step_check(c: &Scene, b: &Body, q: Vec2, allowed: f32, strict_steep: bool) -> Option<(Vec3, bool, f32)> {
    let stride = c.t.stride_up_m();
    let floor = c.floor(q, b.pos.z, stride);
    if c.wet_at(q, floor) {
        return None;
    }
    let dz = floor - b.pos.z;
    if c.too_steep(q, floor) && (strict_steep || dz >= -stride) || dz > stride {
        return None;
    }
    let at = Vec3::at(q, if dz >= -stride { floor } else { b.pos.z });
    stuck_at(c, b, at, allowed).map(|tight| (at, tight, dz))
}

fn try_walk(c: &Scene, b: &mut Body, delta: Vec2, unit: Vec2, speed: f32, allowed: f32, straight: bool) -> Walk {
    if let Some((at, tight, dz)) = step_check(c, b, b.pos.xy() + delta, allowed, false) {
        let (from, z, stride) = (b.pos, b.pos.z, c.t.stride_up_m());
        b.pos = at;
        b.tight = tight;
        if dz >= -stride {
            return Walk::Moved;
        }
        let need = b.shape.back + SUB_M;
        let away = speed.max((need / LEAVE_S).min(OUT_MS));
        let hop = (0.5 * G * need / away - stride * away / need).max(0.0);
        b.mode = Mode::Airborne { vel: Vec3::at(unit * away, hop), origin: from, peak_z: z, winded: false };
        return Walk::Fell;
    }
    if straight {
        if let Some((to, dur)) = vault_to(c, b, unit) {
            b.mode = Mode::Vault { from: b.pos, to, t: 0.0, dur, wall: false, winded: false };
            return Walk::Moved;
        }
    }
    Walk::Blocked
}

fn ledge_clear(c: &Scene, b: &Body, q: Vec2, top: f32, fit: Fit) -> bool {
    !c.wet_at(q, top) && !c.too_steep(q, top) && c.excess(Vec3::at(q, top), b.heading, fit) <= 0.0 && c.excess(Vec3::at(b.pos.xy(), top), b.heading, fit) <= 0.0
}

fn vault_to(c: &Scene, b: &Body, unit: Vec2) -> Option<(Vec3, f32)> {
    let (t, p, z) = (c.t, b.pos, b.pos.z);
    if t.upright() || !c.ledges(p.xy(), z) {
        return None;
    }
    let (stride, fit, n) = (t.stride_up_m(), b.shape.stretched(0.5), ((b.shape.front + 0.3) / LEDGE_OVER_M) as usize);
    (0..=n).map(|k| p.xy() + unit * (k as f32 * LEDGE_OVER_M)).find_map(|q| {
        let top = c.floor(q, z, t.step_up_m());
        (top > z + stride && ledge_clear(c, b, q, top, fit)).then(|| (Vec3::at(q, top), VAULT_S + VAULT_S_PER_M * (top - z) + 0.25 * p.xy().dist(q) / t.walk_ms.max(0.3)))
    })
}

pub fn can_step_to(c: &Scene, b: &Body, q: Vec2) -> bool {
    if !q.x.is_finite() || !q.y.is_finite() {
        return false;
    }
    step_check(c, b, q, 0.0, true).is_some() || vault_to(c, b, (q - b.pos.xy()) / (q - b.pos.xy()).len().max(1e-6)).is_some()
}

fn ease(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

struct ClimbTarget {
    d: f32,
    link: LinkKind,
    verdict: Verdict,
    to: Vec3,
    speed_factor: f32,
    hold: Vec2,
}

fn roof_arrival(c: &Scene, bi: u32, near: Vec2) -> Option<Vec3> {
    let b = &c.w.map().buildings[bi as usize];
    let (q, _) = nearest_on_boundary(&b.footprint, near);
    let fit = c.shape.stretched(0.0);
    let mut best: Option<(f32, Vec3)> = None;
    for r in [0.3f32, 0.07] {
        for p in crate::map::ring_poly(q, r, 16) {
            if !point_in_polygon(p, &b.footprint) {
                continue;
            }
            let roof = crate::map::roof_height(b, p);
            let z = c.floor(p, roof, 0.5);
            let at = Vec3::at(p, z);
            let inward = nearest_on_boundary(&b.footprint, p).1;
            if z >= roof - ROOF_SLACK_M && !c.too_steep(p, z) && c.excess(at, 0.0, fit) <= 0.0 && best.is_none_or(|(d, _)| inward > d + 1e-6) {
                best = Some((inward, at));
            }
        }
    }
    best.map(|b| b.1)
}

fn shaft_targets(w: &World3D, t: &Traits, bi: u32, p: Vec2, z: f32, down: bool, out: &mut Vec<ClimbTarget>) {
    let Some(it) = w.interior(bi) else { return };
    let roof = crate::map::roof_height(&w.map().buildings[bi as usize], p);
    for ps in &it.passages {
        if !ps.kind.is_shaft() || !ps.contains(p, z) {
            continue;
        }
        let Some(tf) = ps.along(p) else { continue };
        let (bottom, top) = (ps.floor_at(tf), ps.floor_at(tf) + ps.headroom_m);
        let mut stops: Vec<f32> = it.levels.iter().map(|l| l.floor_z).filter(|f| *f >= bottom - 1e-3 && *f <= top + 1e-3).collect();
        stops.push(bottom);
        if top >= roof - 0.01 {
            stops.push(roof);
        }
        let up = stops.iter().copied().filter(|s| *s > z + 0.05).fold(f32::INFINITY, f32::min);
        let dn = stops.iter().copied().filter(|s| *s < z - 0.05).fold(f32::NEG_INFINITY, f32::max);
        let target = if (down || !up.is_finite()) && dn.is_finite() { dn } else { up };
        if !target.is_finite() {
            continue;
        }
        let link = LinkKind::Squeeze { w_cm: ps.gap_w_cm, h_cm: ps.gap_h_cm };
        let verdict = judge(t, &link).worst(judge(t, &LinkKind::Climb { grip: Grip::Trunk }));
        out.push(ClimbTarget { d: 0.0, link, verdict, to: Vec3::at(p, target), speed_factor: 0.3, hold: p });
    }
}

fn climb_targets(c: &Scene, b: &Body, down: bool) -> Vec<ClimbTarget> {
    let (w, t, p, z) = (c.w, c.t, b.pos.xy(), b.pos.z);
    let mut out = Vec::new();
    if w.in_drain(p, z) {
        return out;
    }
    if let Some(bi) = w.building_at(p) {
        shaft_targets(w, t, bi, p, z, down, &mut out);
        return out;
    }
    if w.bands_at(p).next().is_some() {
        return out;
    }
    let (nose, hug) = (p + heading_vec(b.heading) * b.shape.front, 0.16 * t.length_m() + 0.02);
    let near = CLIMB_REACH_M + b.shape.front;
    let off = |q: Vec2| p.dist(q).min(nose.dist(q));
    let beside = |q: Vec2, gap: f32| q + (p - q) * (gap / p.dist(q).max(1e-4));
    let arrival = |v: Verdict, bi: u32, q: Vec2| if v.allowed() { roof_arrival(c, bi, q) } else { Some(Vec3::at(q, f32::MAX)) };
    for d in w.pipes_near(p, near) {
        let link = LinkKind::Climb { grip: Grip::Pipe { diameter_cm: d.diameter_cm, load_kg: d.load_kg(), smooth: d.is_smooth() } };
        let verdict = judge(t, &link);
        if let Some(to) = arrival(verdict, d.building, d.pos) {
            out.push(ClimbTarget { d: off(d.pos), link, verdict, to, speed_factor: 0.25, hold: beside(d.pos, 0.01 * d.diameter_cm + 0.04 + hug) });
        }
    }
    for tr in w.trees_near(p, near) {
        let bough = tr.bough_z();
        let canopy = tr.canopy_z();
        let target_z = if down {
            if z > bough + 0.15 {
                Some(bough)
            } else if z > tr.base_m + 0.2 {
                Some(tr.base_m)
            } else {
                None
            }
        } else if z < bough - 0.10 {
            Some(bough)
        } else if z < canopy - 0.05 {
            Some(canopy)
        } else {
            None
        };
        if let Some(tz) = target_z {
            let link = LinkKind::Climb { grip: Grip::Trunk };
            out.push(ClimbTarget { d: off(tr.pos), link, verdict: judge(t, &link), to: Vec3::at(tr.pos, tz), speed_factor: 0.4, hold: beside(tr.pos, tr.trunk_radius_m + hug) });
        }
    }
    for (bi, q) in w.walls_near(p, near) {
        let wall = &w.map().buildings[bi as usize];
        let link = LinkKind::Climb { grip: wall_grip(wall.wall) };
        let verdict = judge(t, &link).worst(judge(t, &LinkKind::Roof { pitch_deg: w.roof_pitch_deg(bi) }));
        if let Some(to) = arrival(verdict, bi, q).filter(|to| to.z > z) {
            out.push(ClimbTarget { d: off(q), link, verdict, to, speed_factor: 0.4, hold: beside(q, hug) });
        }
        let ways = w.interior(bi).into_iter().flat_map(|it| &it.passages).filter(|ps| ps.kind.is_entry() && !ps.kind.is_shaft() && ps.bottom_z > z + t.step_up_m() && p.dist(ps.a) <= ENTRY_REACH_M + b.shape.front && w.passage_fits(t, ps));
        out.extend(ways.map(|ps| ClimbTarget { d: 0.0, link, verdict: judge(t, &link), to: Vec3::at(ps.centre(), ps.bottom_z), speed_factor: 0.4, hold: beside(ps.a, 0.0) }));
    }
    for (fi, q) in w.fences_near(p, near) {
        let f = w.fence(fi);
        let top = w.map().ground_height(q) + f.height;
        if z >= top - 0.05 {
            continue;
        }
        let (factor, half) = match f.material {
            FenceMaterial::Wood | FenceMaterial::Metal | FenceMaterial::GuardRail => (0.4, 0.04),
            FenceMaterial::ChainLink => (0.3, 0.02),
            FenceMaterial::Hedge => (0.3, crate::map::hedge_half(f.height)),
            FenceMaterial::Brick | FenceMaterial::Stone | FenceMaterial::TrafficBarrier => (0.4, 0.12),
        };
        let link = LinkKind::Climb { grip: fence_grip(f.material) };
        let verdict = w.fence_climb(t, f, z - w.map().ground_height(q)).worst(judge(t, &LinkKind::FenceTop { width_cm: f.walkable_top_cm() }));
        out.push(ClimbTarget { d: off(q), link, verdict, to: Vec3::at(q, top), speed_factor: factor, hold: beside(q, half + hug) });
    }
    let map = w.map();
    let mut offer_solid = |s: &crate::map::Solid, grip: Grip, is_pole: bool, max_rise: Option<f32>| {
        let g = s.form.gap(p, nose);
        let max_d = if matches!(s.owner, Owner::Wire(_)) { near + 0.5 } else { near };
        if g.d > max_d || g.d < -0.5 {
            return;
        }
        let mut q = g.at - g.n * (g.d.max(0.0) + 0.05);
        let (_, mut hi) = s.span(map, q);
        if is_pole {
            if let Some((wp, wz)) = map.wires.iter().flat_map(|w| {
                w.points.iter().enumerate().map(move |(i, &pt)| (pt, map.ground_height(pt) + w.point_height(i)))
            }).filter(|(pt, _)| pt.dist(q) <= 1.2).min_by(|a, b| a.0.dist(q).total_cmp(&b.0.dist(q))) {
                q = wp;
                hi = wz;
            }
        }
        let wire_ok = matches!(s.owner, Owner::Wire(_)) && (hi - z).abs() <= 1.2 && hi > z - 0.5;
        if !wire_ok && hi <= z + t.step_up_m() + 0.05 {
            return;
        }
        if max_rise.is_some_and(|cap| hi > z + cap) {
            return;
        }
        let link = LinkKind::Climb { grip };
        let stand_ok = if s.stand_cm >= crate::map::NEVER { Verdict::Clear { margin: 1.0 } } else { judge(t, &LinkKind::FenceTop { width_cm: if s.stand_cm <= 0.0 { 18.0 } else { s.stand_cm } }) };
        let verdict = judge(t, &link).worst(stand_ok);
        out.push(ClimbTarget { d: g.d.max(0.0), link, verdict, to: Vec3::at(q, hi), speed_factor: 0.35, hold: q + g.n * (hug + 0.05) });
    };
    map.solids_near(p, &mut |_, s| {
        let is_pole = matches!(s.owner, Owner::Prop(pi) if map.props[pi as usize].kind.fixture() == Some(area::FixtureKind::UtilityPole));
        if s.stand_cm <= 0.0 && !is_pole {
            return;
        }
        let grip = match s.owner {
            Owner::Wall(_) => Grip::Rough,
            Owner::Wire(_) => Grip::Trunk,
            Owner::Car(_) => Grip::Rails,
            Owner::Yard(yi) => match map.yard_objects[yi as usize].kind {
                crate::map::YardKind::Woodpile
                | crate::map::YardKind::PlaySet
                | crate::map::YardKind::Trampoline
                | crate::map::YardKind::Balcony
                | crate::map::YardKind::FireEscape
                | crate::map::YardKind::ExteriorStairs
                | crate::map::YardKind::Pergola
                | crate::map::YardKind::LoadingDock
                | crate::map::YardKind::Car => Grip::Rails,
                crate::map::YardKind::Trellis => Grip::Mesh,
                crate::map::YardKind::Greenhouse | crate::map::YardKind::Canopy => Grip::Smooth,
                _ => return,
            },
            Owner::Prop(pi) => match map.props[pi as usize].kind {
                crate::map::PropKind::PalletStack
                | crate::map::PropKind::CrateStack
                | crate::map::PropKind::ExhaustVent
                | crate::map::PropKind::FallenLog
                | crate::map::PropKind::RockPile => Grip::Rails,
                k => match k.fixture() {
                    Some(area::FixtureKind::UtilityPole) => Grip::Trunk,
                    Some(area::FixtureKind::PlayEquipment | area::FixtureKind::FitnessEquipment) => Grip::Rails,
                    Some(area::FixtureKind::Shelter | area::FixtureKind::Transformer | area::FixtureKind::Mast | area::FixtureKind::Flagpole) => Grip::Smooth,
                    _ => return,
                },
            },
            _ => return,
        };
        offer_solid(s, grip, is_pole, matches!(s.owner, Owner::Car(_)).then_some(1.25));
    });
    for s in c.around.solids(p) {
        if s.stand_cm > 0.0 && matches!(s.owner, Owner::Car(_) | Owner::Thing(_)) {
            offer_solid(s, Grip::Rails, false, Some(1.35));
        }
    }
    out
}

fn try_climb(s: &Scene, b: &mut Body, i: &Intent, rep: &mut StepReport) {
    let mut c = climb_targets(s, b, i.sneak);
    let ahead = |q: Vec2| (q - b.pos.xy()).dot(i.dir) >= CLIMB_AHEAD * q.dist(b.pos.xy()) * i.dir.len();
    c.retain(|t| ahead(t.hold) || ahead(t.to.xy()));
    if c.is_empty() {
        rep.blocked = true;
        rep.blocked_by = Some(Reason::NothingToClimb);
        return;
    }
    c.sort_by(|a, z| (!a.verdict.allowed()).cmp(&!z.verdict.allowed()).then(a.d.total_cmp(&z.d)));
    let pick = &c[0];
    rep.verdict = Some((pick.link, pick.verdict));
    match pick.verdict {
        Verdict::No(r) => {
            rep.blocked = true;
            rep.blocked_by = Some(r);
        }
        v => {
            let winded = matches!(v, Verdict::Stretch { .. });
            let agility = (1.15 / s.t.mass_kg.max(0.25).powf(0.45)).clamp(0.22, 2.2);
            let speed = (pick.speed_factor * s.t.run_ms * agility).clamp(CLIMB_MS.0, CLIMB_MS.1);
            b.mode = Mode::Climbing { to: pick.to, speed, winded, hold: pick.hold };
            b.run_up_m = 0.0;
        }
    }
}

fn climb_step(c: &Scene, b: &mut Body, to: Vec3, speed: f32, winded: bool, h: f32, rep: &mut StepReport) {
    let down = to.z < b.pos.z;
    let z = b.pos.z + speed * h * if down { -1.0 } else { 1.0 };
    let floor = if speed < 0.0 && !down { c.floor(b.pos.xy(), b.pos.z, 0.05) } else { f32::NEG_INFINITY };
    let left = to.z - z;
    if z <= floor || down && left >= 0.0 {
        b.pos.z = if down { to.z } else { floor };
        b.mode = alight(c, b, winded);
        rep.landed = down;
    } else if !down && speed > 0.0 && left <= MANTLE_REACH * c.t.length_m() && b.pos.xy().dist(to.xy()) > 0.02 {
        b.mode = Mode::Vault { from: b.pos, to, t: 0.0, dur: MANTLE_S, wall: true, winded };
    } else if !down && left <= 0.0 {
        b.pos = to;
        b.run_z = to.z;
        b.mode = if winded { Mode::Recovering { left_s: STRETCH_RECOVER_S } } else { Mode::Ground };
        rep.landed = true;
    } else {
        b.pos.z = z;
    }
}

fn alight(c: &Scene, b: &Body, winded: bool) -> Mode {
    let n = ((b.shape.front + 0.3) / LEDGE_OVER_M) as usize;
    let back = heading_vec(b.heading);
    let to = (0..=n)
        .map(|k| b.pos.xy() - back * (k as f32 * LEDGE_OVER_M))
        .map(|q| Vec3::at(q, c.floor(q, b.pos.z, c.t.step_up_m())))
        .find(|p| c.excess(*p, b.heading, b.fit()) <= 0.0 && !c.wet_at(p.xy(), p.z));
    match to {
        Some(to) => Mode::Vault { from: b.pos, to, t: 0.0, dur: VAULT_S, wall: false, winded },
        None if winded => Mode::Recovering { left_s: STRETCH_RECOVER_S },
        None => Mode::Ground,
    }
}

fn launch(w: &World3D, t: &Traits, b: &mut Body, i: &Intent, rep: &mut StepReport) {
    let (p, dir) = (b.pos.xy(), i.dir);
    let run_up = b.run_up_m >= RUN_UP_M;
    let moving = dir.len() > 1e-4;
    let unit = if moving { dir.norm() } else { heading_vec(b.heading) };
    let mut target: Option<(f32, f32, f32)> = None;
    if moving && b.pos.z > w.map().ground_height(p) + 0.8 {
        for l in w.links() {
            for (from, to, dz) in [(l.from, l.to, l.dz), (l.to, l.from, -l.dz)] {
                let d = p.dist(from);
                let cos = (to - from).dot(unit) / from.dist(to).max(1e-3);
                if d <= JUMP_LINK_RADIUS_M && cos >= 0.7 && target.is_none_or(|(bd, _, _)| d < bd) {
                    target = Some((d, l.gap_m, dz));
                }
            }
        }
    }
    let (theta, verdict) = match target {
        Some((_, gap_m, dz)) => {
            let link = LinkKind::Jump { gap_m, dz, run_up };
            (best_jump(t, dz, run_up).0, Some((link, judge(t, &link))))
        }
        None => (90.0_f32.to_radians(), None),
    };
    let judged = t.take_off_ms * theta.cos() + if run_up { t.run_up_ms } else { 0.0 };
    let vel = match target {
        Some(_) => Vec3::at(unit * judged, t.take_off_ms * theta.sin()),
        None if moving => {
            let horiz = (i.vel.len() + LEAP_PUSH_MS).min((t.take_off_ms * 0.72 + t.run_up_ms).max(i.vel.len()));
            let lift = (LEAP_LIFT - 0.30 * (horiz / (t.run_ms + 0.5)).clamp(0.0, 1.0)).max(0.62);
            Vec3::at(unit * horiz, lift * t.take_off_ms)
        }
        None => Vec3::new(0.0, 0.0, t.take_off_ms),
    };
    let winded = matches!(verdict, Some((_, Verdict::Stretch { .. })));
    rep.verdict = verdict;
    b.mode = Mode::Airborne { vel, origin: b.pos, peak_z: b.pos.z, winded };
    b.run_up_m = 0.0;
}

fn air_step(c: &Scene, b: &mut Body, h: f32, rep: &mut StepReport) {
    let Mode::Airborne { mut vel, origin, mut peak_z, winded } = b.mode else { return };
    let t = c.t;
    vel.z -= G * h;
    let fit = b.fit();
    if vel.z <= 0.3 && !c.w.in_drain(b.pos.xy(), b.pos.z) {
        let hs = vel.xy().len();
        let fwd = if hs > 1e-3 { vel.xy() / hs } else { heading_vec(b.heading) };
        let (grab, up, bare) = (b.shape.front + 0.1, 0.7 * t.length_m(), c.shape.stretched(0.0));
        let mut below = c.floor(b.pos.xy(), b.pos.z, up);
        for k in 1..=(grab / GRAB_STEP_M) as usize {
            let q = b.pos.xy() + fwd * (k as f32 * GRAB_STEP_M);
            let f = if c.wet_at(q, b.pos.z) { b.pos.z } else { c.floor(q, b.pos.z, up) };
            let ledge = f - std::mem::replace(&mut below, f) > LEDGE_M;
            if ledge && f > b.pos.z && ledge_clear(c, b, q, f, bare) {
                b.mode = Mode::Vault { from: b.pos, to: Vec3::at(q, f), t: 0.0, dur: VAULT_S + VAULT_S_PER_M * (f - b.pos.z), wall: false, winded };
                rep.mantled = true;
                return;
            }
        }
    }
    let now = c.excess(b.pos, b.heading, fit) + 1e-4;
    let mut next = Vec3::at(b.pos.xy() + vel.xy() * h, b.pos.z);
    if c.wet_at(next.xy(), next.z) || c.excess(next, b.heading, fit) > now {
        let n = c.push(next, b.heading, fit);
        let (l, into) = (n.len(), vel.xy().dot(n));
        if l > 1e-6 && into < 0.0 {
            let v = vel.xy() - n * (into / (l * l));
            (vel.x, vel.y) = (v.x, v.y);
        }
        next = Vec3::at(b.pos.xy() + vel.xy() * h, b.pos.z);
        if c.wet_at(next.xy(), next.z) || c.excess(next, b.heading, fit) > now {
            (vel.x, vel.y, next) = (0.0, 0.0, b.pos);
        }
    }
    let mut nz = b.pos.z + vel.z * h;
    let floor = c.floor(next.xy(), b.pos.z, SUB_M);
    if nz > floor && c.excess(Vec3::at(next.xy(), nz), b.heading, fit) > c.excess(next, b.heading, fit) + SLOP_M {
        let n = c.push(Vec3::at(next.xy(), nz), b.heading, fit);
        if vel.z > 0.0 {
            vel.z = 0.0;
        } else if n.len() > 1e-6 && b.curl > 0.0 {
            vel = Vec3::at(n.norm() * OUT_MS, SLIP_MS);
            b.curl = (b.curl - STRETCH_MS * h).max(0.0);
        }
        nz = b.pos.z + vel.z * h;
    }
    if nz <= floor {
        b.pos = Vec3::at(next.xy(), floor);
        land(t, b, floor, peak_z, winded, rep);
        return;
    }
    next.z = nz;
    peak_z = peak_z.max(next.z);
    b.pos = next;
    b.mode = Mode::Airborne { vel, origin, peak_z, winded };
}

fn land(t: &Traits, b: &mut Body, z: f32, peak_z: f32, winded: bool, rep: &mut StepReport) {
    let drop = peak_z - z;
    let fall = judge(t, &LinkKind::Drop { dz: drop });
    if drop > 0.5 {
        rep.verdict = Some((LinkKind::Drop { dz: drop }, fall));
    }
    b.run_z = z;
    b.run_up_m = 0.0;
    b.mode = if winded || !matches!(fall, Verdict::Clear { .. }) { Mode::Recovering { left_s: STRETCH_RECOVER_S } } else { Mode::Ground };
    rep.landed = true;
}
