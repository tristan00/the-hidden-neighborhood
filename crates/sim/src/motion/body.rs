
use super::judge::{best_jump, judge, Grip, LinkKind, Reason, Verdict, G, RUN_UP_M, STRETCH_RECOVER_S};
use super::shape::{Fit, Shape};
use super::traits::Traits;
use super::world::{nearest_on_boundary, point_in_polygon, Around, Contact, Scene, Vec3, World3D, SLOP_M};
use crate::map::{FenceMaterial, Vec2};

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
const CLIMB_MS: (f32, f32) = (0.4, 0.8);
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
            let k = (PUSH_M / len(v).max(1e-6)).min(1.0);
            let p = Vec2::new(q.x + v.x * k, q.y + v.y * k);
            let z = if self.on_ground() { c.floor(p, q.z, stride) } else { q.z };
            if (z - q.z).abs() > stride || c.wet(p) {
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
        let k = (OUT_MS * dt / len(v).max(1e-6)).min(1.0);
        let q = Vec2::new(self.pos.x + v.x * k, self.pos.y + v.y * k);
        let stride = c.t.stride_up_m();
        let z = if self.on_ground() { c.floor(q, self.pos.z, stride) } else { self.pos.z };
        let held = !self.on_ground() || (z - self.pos.z).abs() <= stride;
        if held && !c.wet(q) && c.excess(Vec3::at(q, z), self.heading, fit) < now {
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

fn len(v: Vec2) -> f32 {
    v.x.hypot(v.y)
}

fn dist(a: Vec2, b: Vec2) -> f32 {
    len(Vec2::new(a.x - b.x, a.y - b.y))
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
            Mode::Ground | Mode::Recovering { .. } => left.min(SUB_M / len(intent.vel).max(1e-3)),
            Mode::Airborne { vel, .. } => left.min(SUB_M / vel.x.hypot(vel.y).hypot(vel.z).max(1.0)),
            Mode::Climbing { .. } | Mode::Vault { .. } => left,
        };
        let h = h.max(1e-4).min(left);
        match b.mode {
            Mode::Ground => ground_step(c, b, intent, h, &mut rep),
            Mode::Climbing { to, speed, winded, hold } => {
                let k = (HUG_MS * h / dist(b.pos.xy(), hold).max(1e-6)).min(1.0);
                b.pos = Vec3::new(b.pos.x + (hold.x - b.pos.x) * k, b.pos.y + (hold.y - b.pos.y) * k, b.pos.z);
                climb_step(c, b, to, speed * (1.0 - intent.slack), winded, h, &mut rep)
            }
            Mode::Airborne { .. } => air_step(&air, b, h, &mut rep),
            Mode::Vault { from, to, t, dur, wall, winded } => {
                let t = t + h / dur;
                let (along, up) = (ease(0.2, 1.0, t), ease(0.0, 0.62, t));
                b.pos = Vec3::new(from.x + (to.x - from.x) * along, from.y + (to.y - from.y) * along, from.z + (to.z - from.z) * up);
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
        rep.moved_m += dist(before.xy(), b.pos.xy());
        left -= h;
    }
    let idle = b.on_ground() && !b.tight && b.curl >= 1.0 && len(intent.vel) < 1e-4 && !c.crowded(b);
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
    let speed = len(i.vel);
    if speed <= 1e-4 {
        b.run_up_m = 0.0;
        b.run_z = b.pos.z;
        return;
    }
    let pace = if b.tight { SQUEEZE_FACTOR } else { 1.0 } * h;
    rep.squeezing = b.tight;
    let unit = Vec2::new(i.vel.x / speed, i.vel.y / speed);
    let step = Vec2::new(i.vel.x * pace, i.vel.y * pace);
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
        let q = Vec2::new(b.pos.x + delta.x, b.pos.y + delta.y);
        let z = c.floor(q, b.pos.z, c.t.stride_up_m());
        let n = c.push(Vec3::at(q, if (z - b.pos.z).abs() <= c.t.stride_up_m() { z } else { b.pos.z }), b.heading, b.fit());
        let (l, into) = (len(n), delta.x * n.x + delta.y * n.y);
        if l < 1e-6 || into >= 0.0 && k == 0 {
            break;
        }
        let ease = if k > 0 { (OUT_SHARE * len(step) / l).min(1.0) } else { 0.0 };
        let out = ease - into.min(0.0) / (l * l);
        delta = Vec2::new(delta.x + n.x * out, delta.y + n.y * out);
        if delta.x * step.x + delta.y * step.y <= 0.02 * len(step) * len(step) {
            break;
        }
    }
    let side = Vec2::new(-unit.y * NUDGE_M, unit.x * NUDGE_M);
    for (turn, over) in [(NUDGE, 0.0), (-NUDGE, 0.0), (0.0, 1.0), (0.0, -1.0)] {
        if moved || !b.tight {
            break;
        }
        let mut bent = Body { heading: b.heading + turn, ..*b };
        let shifted = Vec2::new(step.x + side.x * over, step.y + side.y * over);
        if matches!(try_walk(c, &mut bent, shifted, unit, speed, allowed, false), Walk::Moved) {
            *b = bent;
            moved = true;
        }
    }
    'edges: for k in 1..=EDGE_TURNS {
        if moved || !(c.wet(Vec2::new(b.pos.x + step.x, b.pos.y + step.y))) {
            break;
        }
        for sign in [1.0_f32, -1.0] {
            let (s, cos) = (sign * k as f32 * EDGE_TURN_STEP).sin_cos();
            let turned = Vec2::new((step.x * cos - step.y * s) * cos, (step.x * s + step.y * cos) * cos);
            if !matches!(try_walk(c, b, turned, unit, speed, allowed, false), Walk::Blocked) {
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
    let give = b.shape.r - b.shape.slim;
    let slim = b.shape.slimmed(b.curl);
    if give <= 1e-3 && b.shape.crouch >= b.shape.height || c.excess(at, b.heading, slim) > if b.tight { allowed } else { 0.0 } + 1e-5 {
        return None;
    }
    if b.tight {
        return Some(true);
    }
    let mut low = true;
    c.press(at, b.heading, full, &mut |k: Contact| low &= k.lo >= k.base + slim.height - 1e-3);
    let v = c.push(at, b.heading, full);
    let pinched = || c.excess(Vec3::new(at.x + v.x, at.y + v.y, at.z), b.heading, full) > 0.0;
    (low || pinched()).then_some(true)
}

fn try_walk(c: &Scene, b: &mut Body, delta: Vec2, unit: Vec2, speed: f32, allowed: f32, straight: bool) -> Walk {
    let (t, z) = (c.t, b.pos.z);
    let q = Vec2::new(b.pos.x + delta.x, b.pos.y + delta.y);
    if c.wet(q) {
        return Walk::Blocked;
    }
    let stride = t.stride_up_m();
    let floor = c.floor(q, z, stride);
    let dz = floor - z;
    if c.too_steep(q, floor) && dz >= -stride {
        return Walk::Blocked;
    }
    if dz <= stride {
        let at = Vec3::at(q, if dz >= -stride { floor } else { z });
        if let Some(tight) = stuck_at(c, b, at, allowed) {
            let from = b.pos;
            b.pos = at;
            b.tight = tight;
            if dz >= -stride {
                return Walk::Moved;
            }
            let need = b.shape.back + SUB_M;
            let away = speed.max((need / LEAVE_S).min(OUT_MS));
            let hop = (0.5 * G * need / away - stride * away / need).max(0.0);
            b.mode = Mode::Airborne { vel: Vec3::new(unit.x * away, unit.y * away, hop), origin: from, peak_z: z, winded: false };
            return Walk::Fell;
        }
    }
    if straight {
        if let Some((to, dur)) = vault_to(c, b, unit) {
            b.mode = Mode::Vault { from: b.pos, to, t: 0.0, dur, wall: false, winded: false };
            return Walk::Moved;
        }
    }
    Walk::Blocked
}

fn vault_to(c: &Scene, b: &Body, unit: Vec2) -> Option<(Vec3, f32)> {
    let (t, p, z) = (c.t, b.pos, b.pos.z);
    let stride = t.stride_up_m();
    if t.upright() || !c.ledges(p.xy(), z) {
        return None;
    }
    let fit = b.shape.stretched(0.5);
    let n = ((b.shape.front + 0.3) / LEDGE_OVER_M) as usize;
    (0..=n).map(|k| Vec2::new(p.x + unit.x * k as f32 * LEDGE_OVER_M, p.y + unit.y * k as f32 * LEDGE_OVER_M)).find_map(|q| {
        let top = c.floor(q, z, t.step_up_m());
        let ok = top > z + stride && !c.wet(q) && !c.too_steep(q, top) && c.excess(Vec3::at(q, top), b.heading, fit) <= 0.0 && c.excess(Vec3::at(p.xy(), top), b.heading, fit) <= 0.0;
        ok.then(|| (Vec3::at(q, top), VAULT_S + VAULT_S_PER_M * (top - z) + 0.25 * dist(p.xy(), q) / t.walk_ms.max(0.3)))
    })
}

pub fn can_step_to(c: &Scene, b: &Body, q: Vec2) -> bool {
    if !q.x.is_finite() || !q.y.is_finite() || c.wet(q) {
        return false;
    }
    let stride = c.t.stride_up_m();
    let floor = c.floor(q, b.pos.z, stride);
    let dz = floor - b.pos.z;
    if c.too_steep(q, floor) {
        return false;
    }
    let z = if dz.abs() <= stride { floor } else { b.pos.z };
    dz <= stride && stuck_at(c, b, Vec3::at(q, z), 0.0).is_some() || {
        let (dx, dy) = (q.x - b.pos.x, q.y - b.pos.y);
        let l = dx.hypot(dy).max(1e-6);
        vault_to(c, b, Vec2::new(dx / l, dy / l)).is_some()
    }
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
    let spots = [0.3f32, 0.07].into_iter().flat_map(|r| (0..16).map(move |k| (r, k as f32 * std::f32::consts::TAU / 16.0)));
    let inward = |p: &Vec2| nearest_on_boundary(&b.footprint, *p).1;
    let mut best: Option<(f32, Vec3)> = None;
    for (r, a) in spots {
        let p = Vec2::new(q.x + r * a.cos(), q.y + r * a.sin());
        if !point_in_polygon(p, &b.footprint) {
            continue;
        }
        let roof = crate::map::roof_height(b, p);
        let z = c.floor(p, roof, 0.5);
        let at = Vec3::at(p, z);
        if z >= roof - ROOF_SLACK_M && !c.too_steep(p, z) && c.excess(at, 0.0, fit) <= 0.0 && best.is_none_or(|(d, _)| inward(&p) > d + 1e-6) {
            best = Some((inward(&p), at));
        }
    }
    best.map(|b| b.1)
}

fn shaft_targets(w: &World3D, t: &Traits, bi: u32, p: Vec2, z: f32, down: bool, out: &mut Vec<ClimbTarget>) {
    let Some(it) = w.interior(bi) else { return };
    let b = &w.map().buildings[bi as usize];
    let roof = crate::map::roof_height(b, p);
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
        let verdict = judge(t, &link).worst(judge(t, &LinkKind::Climb { grip: Grip::Rough }));
        out.push(ClimbTarget { d: 0.0, link, verdict, to: Vec3::at(p, target), speed_factor: 0.3, hold: p });
    }
}

fn climb_targets(c: &Scene, b: &Body, down: bool) -> Vec<ClimbTarget> {
    let (w, t, p, z) = (c.w, c.t, b.pos.xy(), b.pos.z);
    let mut out = Vec::new();
    if let Some(bi) = w.building_at(p) {
        shaft_targets(w, t, bi, p, z, down, &mut out);
        return out;
    }
    if w.bands_at(p).next().is_some() {
        return out;
    }
    let (nose, hug) = (Vec2::new(p.x + b.heading.cos() * b.shape.front, p.y + b.heading.sin() * b.shape.front), 0.16 * t.length_m() + 0.02);
    let near = CLIMB_REACH_M + b.shape.front;
    let off = |q: Vec2| dist(p, q).min(dist(nose, q));
    let beside = |q: Vec2, gap: f32| {
        let d = dist(p, q).max(1e-4);
        Vec2::new(q.x + (p.x - q.x) / d * gap, q.y + (p.y - q.y) / d * gap)
    };
    let arrival = |v: Verdict, bi: u32, q: Vec2| if v.allowed() { roof_arrival(c, bi, q) } else { Some(Vec3::at(q, f32::MAX)) };
    for d in w.pipes_near(p, near) {
        let link = LinkKind::Climb { grip: Grip::Pipe { diameter_cm: d.diameter_cm, load_kg: d.load_kg() } };
        let verdict = judge(t, &link);
        if let Some(to) = arrival(verdict, d.building, d.pos) {
            out.push(ClimbTarget { d: off(d.pos), link, verdict, to, speed_factor: 0.25, hold: beside(d.pos, 0.01 * d.diameter_cm + 0.04 + hug) });
        }
    }
    for tr in w.trees_near(p, near) {
        if z < tr.canopy_z() - 0.05 {
            let link = LinkKind::Climb { grip: Grip::Trunk };
            out.push(ClimbTarget { d: off(tr.pos), link, verdict: judge(t, &link), to: Vec3::at(tr.pos, tr.canopy_z()), speed_factor: 0.4, hold: beside(tr.pos, tr.trunk_radius_m + hug) });
        }
    }
    for (bi, q) in w.walls_near(p, near) {
        let wall = &w.map().buildings[bi as usize];
        let grip = if wall.wall.is_rough() { Grip::Rough } else { Grip::Smooth };
        let link = LinkKind::Climb { grip };
        let verdict = judge(t, &link).worst(judge(t, &LinkKind::Roof { pitch_deg: w.roof_pitch_deg(bi) }));
        if let Some(to) = arrival(verdict, bi, q) {
            if to.z > z {
                out.push(ClimbTarget { d: off(q), link, verdict, to, speed_factor: 0.4, hold: beside(q, hug) });
            }
        }
        let ways = w.interior(bi).into_iter().flat_map(|it| &it.passages).filter(|ps| ps.kind.is_entry() && !ps.kind.is_shaft() && ps.bottom_z > z + t.step_up_m() && dist(p, ps.a) <= ENTRY_REACH_M + b.shape.front && w.passage_fits(t, ps));
        out.extend(ways.map(|ps| ClimbTarget { d: 0.0, link, verdict: judge(t, &link), to: Vec3::at(ps.centre(), ps.bottom_z), speed_factor: 0.4, hold: beside(ps.a, 0.0) }));
    }
    for (fi, q) in w.fences_near(p, near) {
        let f = w.fence(fi);
        let top = w.map().ground_height(q) + f.height;
        if z >= top - 0.05 {
            continue;
        }
        let (grip, factor, half) = match f.material {
            FenceMaterial::Wood | FenceMaterial::Metal => (Grip::Rails, 0.4, 0.04),
            FenceMaterial::ChainLink => (Grip::Mesh, 0.3, 0.02),
            FenceMaterial::Hedge => (Grip::Mesh, 0.3, crate::map::hedge_half(f.height)),
            FenceMaterial::Brick | FenceMaterial::Stone => (Grip::Rough, 0.4, 0.12),
        };
        let link = LinkKind::Climb { grip };
        let verdict = w.fence_climb(t, f, z - w.map().ground_height(q)).worst(judge(t, &LinkKind::FenceTop { width_cm: f.top_width_cm }));
        out.push(ClimbTarget { d: off(q), link, verdict, to: Vec3::at(q, top), speed_factor: factor, hold: beside(q, half + hug) });
    }
    out
}

fn try_climb(s: &Scene, b: &mut Body, i: &Intent, rep: &mut StepReport) {
    let mut c = climb_targets(s, b, i.sneak);
    let ahead = |q: Vec2| (q.x - b.pos.x) * i.dir.x + (q.y - b.pos.y) * i.dir.y >= CLIMB_AHEAD * dist(q, b.pos.xy()) * len(i.dir);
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
            b.mode = Mode::Climbing { to: pick.to, speed: (pick.speed_factor * s.t.run_ms).clamp(CLIMB_MS.0, CLIMB_MS.1), winded, hold: pick.hold };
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
    } else if !down && speed > 0.0 && left <= MANTLE_REACH * c.t.length_m() && dist(b.pos.xy(), to.xy()) > 0.02 {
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
    let off = (0..=n).map(|k| k as f32 * LEDGE_OVER_M).map(|d| Vec2::new(b.pos.x - b.heading.cos() * d, b.pos.y - b.heading.sin() * d));
    let to = off.map(|q| Vec3::at(q, c.floor(q, b.pos.z, c.t.step_up_m()))).find(|p| c.excess(*p, b.heading, b.fit()) <= 0.0 && !c.wet(p.xy()));
    match to {
        Some(to) => Mode::Vault { from: b.pos, to, t: 0.0, dur: VAULT_S, wall: false, winded },
        None if winded => Mode::Recovering { left_s: STRETCH_RECOVER_S },
        None => Mode::Ground,
    }
}

fn launch(w: &World3D, t: &Traits, b: &mut Body, i: &Intent, rep: &mut StepReport) {
    let (p, dir) = (b.pos.xy(), i.dir);
    let run_up = b.run_up_m >= RUN_UP_M;
    let moving = len(dir) > 1e-4;
    let unit = if moving { Vec2::new(dir.x / len(dir), dir.y / len(dir)) } else { Vec2::new(b.heading.cos(), b.heading.sin()) };
    let mut target: Option<(f32, f32, f32)> = None;
    if moving {
        for l in w.links() {
            for (from, to, dz) in [(l.from, l.to, l.dz), (l.to, l.from, -l.dz)] {
                let d = dist(p, from);
                let span = dist(from, to).max(1e-3);
                let cos = ((to.x - from.x) * unit.x + (to.y - from.y) * unit.y) / span;
                if d <= JUMP_LINK_RADIUS_M && cos >= 0.7 && target.map_or(true, |(bd, _, _)| d < bd) {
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
        Some(_) => Vec3::new(unit.x * judged, unit.y * judged, t.take_off_ms * theta.sin()),
        None if moving => Vec3::new(i.vel.x + unit.x * LEAP_PUSH_MS, i.vel.y + unit.y * LEAP_PUSH_MS, LEAP_LIFT * t.take_off_ms),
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
    if vel.z <= 0.3 {
        let hs = vel.x.hypot(vel.y);
        let fwd = if hs > 1e-3 { Vec2::new(vel.x / hs, vel.y / hs) } else { Vec2::new(b.heading.cos(), b.heading.sin()) };
        let (grab, up) = (b.shape.front + 0.1, 0.7 * t.length_m());
        let mut below = c.floor(b.pos.xy(), b.pos.z, up);
        for k in 1..=(grab / GRAB_STEP_M) as usize {
            let q = Vec2::new(b.pos.x + fwd.x * k as f32 * GRAB_STEP_M, b.pos.y + fwd.y * k as f32 * GRAB_STEP_M);
            let f = if c.wet(q) { b.pos.z } else { c.floor(q, b.pos.z, up) };
            let ledge = f - std::mem::replace(&mut below, f) > LEDGE_M;
            if ledge && f > b.pos.z && !c.too_steep(q, f) && c.excess(Vec3::at(q, f), b.heading, c.shape.stretched(0.0)) <= 0.0 && c.excess(Vec3::at(b.pos.xy(), f), b.heading, c.shape.stretched(0.0)) <= 0.0 {
                let dur = VAULT_S + VAULT_S_PER_M * (f - b.pos.z);
                b.mode = Mode::Vault { from: b.pos, to: Vec3::at(q, f), t: 0.0, dur, wall: false, winded };
                rep.mantled = true;
                return;
            }
        }
    }
    let now = c.excess(b.pos, b.heading, fit) + 1e-4;
    let mut next = Vec3::new(b.pos.x + vel.x * h, b.pos.y + vel.y * h, b.pos.z);
    if c.wet(next.xy()) || c.excess(next, b.heading, fit) > now {
        let n = c.push(next, b.heading, fit);
        let (l, into) = (len(n), vel.x * n.x + vel.y * n.y);
        if l > 1e-6 && into < 0.0 {
            vel.x -= n.x * into / (l * l);
            vel.y -= n.y * into / (l * l);
        }
        next = Vec3::new(b.pos.x + vel.x * h, b.pos.y + vel.y * h, b.pos.z);
        if c.wet(next.xy()) || c.excess(next, b.heading, fit) > now {
            vel.x = 0.0;
            vel.y = 0.0;
            next = b.pos;
        }
    }
    let mut nz = b.pos.z + vel.z * h;
    let floor = c.floor(next.xy(), b.pos.z, SUB_M);
    if nz > floor && c.excess(Vec3::at(next.xy(), nz), b.heading, fit) > c.excess(next, b.heading, fit) + SLOP_M {
        let n = c.push(Vec3::at(next.xy(), nz), b.heading, fit);
        if vel.z > 0.0 {
            vel.z = 0.0;
        } else if len(n) > 1e-6 && b.curl > 0.0 {
            let k = OUT_MS / len(n);
            vel = Vec3::new(n.x * k, n.y * k, SLIP_MS);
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
