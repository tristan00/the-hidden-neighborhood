
use super::judge::{best_jump, judge, Grip, LinkKind, Reason, Verdict, G, RUN_UP_M, STRETCH_RECOVER_S};
use super::traits::Traits;
use super::world::{nearest_on_boundary, point_in_polygon, Vec3, World3D};
use crate::map::{FenceMaterial, Vec2};

pub const SUB_M: f32 = 0.04;
pub const CLIMB_REACH_M: f32 = 0.4;
pub const SNEAK_FACTOR: f32 = 0.4;
pub const SQUEEZE_FACTOR: f32 = 0.5;
pub const JUMP_LINK_RADIUS_M: f32 = 3.0;
pub const MAX_DT: f32 = 1.0;
const SLIDE_TURNS: u32 = 17;
const ROOF_SLACK_M: f32 = 0.5;
const GRAB_STEP_M: f32 = 0.03;
pub const ENTRY_REACH_M: f32 = 0.6;
const SLIDE_TURN_STEP: f32 = 0.0873;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mode {
    Ground,
    Climbing { to: Vec3, speed: f32, winded: bool },
    Airborne { vel: Vec3, origin: Vec3, peak_z: f32, winded: bool },
    Recovering { left_s: f32 },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Body {
    pub pos: Vec3,
    pub heading: f32,
    pub mode: Mode,
    pub run_up_m: f32,
    run_z: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Intent {
    pub dir: Vec2,
    pub run: bool,
    pub jump: bool,
    pub climb: bool,
    pub sneak: bool,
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
        if !(p.x.is_finite() && p.y.is_finite()) {
            return Err(StepError::BadStart(p));
        }
        let z0 = w
            .building_at(p)
            .and_then(|bi| w.interior(bi))
            .and_then(|it| it.levels.iter().find(|l| l.kind == crate::map::LevelKind::Storey))
            .map_or_else(|| w.map().ground_height(p), |l| l.floor_z);
        let z = w.stand_height(t, p, z0);
        if !w.standable(t, p, z) || w.blocks(t, Vec3::at(p, z)) {
            return Err(StepError::BadStart(p));
        }
        Ok(Body { pos: Vec3::at(p, z), heading: 0.0, mode: Mode::Ground, run_up_m: 0.0, run_z: z })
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
    if !(dt.is_finite() && dt > 0.0 && dt <= MAX_DT) {
        return Err(StepError::BadDt(dt));
    }
    if !(intent.dir.x.is_finite() && intent.dir.y.is_finite()) {
        return Err(StepError::BadIntent);
    }
    if !b.pos.is_finite() {
        return Err(StepError::BadBody);
    }
    let mut dir = intent.dir;
    let m = len(dir);
    if m > 1.0 {
        dir = Vec2::new(dir.x / m, dir.y / m);
    }
    let mut rep = StepReport::default();
    if b.mode == Mode::Ground && intent.climb {
        try_climb(w, t, b, intent.sneak, &mut rep);
    }
    if b.mode == Mode::Ground && intent.jump {
        launch(w, t, b, dir, &mut rep);
    }
    let mut left = dt;
    while left > 1e-7 {
        let before = *b;
        let h = match b.mode {
            Mode::Ground => {
                let speed = ground_speed(t, intent, dir);
                if speed > 1e-4 { left.min(SUB_M / speed) } else { left }
            }
            Mode::Airborne { vel, .. } => left.min(SUB_M / vel.x.hypot(vel.y).hypot(vel.z).max(1.0)),
            Mode::Climbing { .. } | Mode::Recovering { .. } => left,
        };
        let h = h.max(1e-4).min(left);
        match b.mode {
            Mode::Ground => ground_step(w, t, b, intent, dir, h, &mut rep),
            Mode::Climbing { to, speed, winded } => climb_step(b, to, speed, winded, h, &mut rep),
            Mode::Airborne { .. } => air_step(w, t, b, h, &mut rep),
            Mode::Recovering { left_s } => {
                b.mode = if left_s - h <= 0.0 { Mode::Ground } else { Mode::Recovering { left_s: left_s - h } };
            }
        }
        if !b.pos.is_finite() || w.blocks(t, b.pos) {
            *b = before;
            match &mut b.mode {
                Mode::Climbing { .. } => b.mode = Mode::Ground,
                Mode::Airborne { vel, .. } => {
                    vel.x = 0.0;
                    vel.y = 0.0;
                }
                _ => {}
            }
            rep.blocked = true;
        }
        rep.moved_m += dist(before.pos.xy(), b.pos.xy());
        left -= h;
    }
    Ok(rep)
}

fn ground_speed(t: &Traits, i: &Intent, dir: Vec2) -> f32 {
    let base = if i.run { t.run_ms } else { t.walk_ms };
    base * len(dir) * if i.sneak { SNEAK_FACTOR } else { 1.0 }
}

enum Walk {
    Moved,
    Fell,
    Blocked(Option<Reason>, Option<(LinkKind, Verdict)>),
}

fn ground_step(w: &World3D, t: &Traits, b: &mut Body, i: &Intent, dir: Vec2, h: f32, rep: &mut StepReport) {
    let mut speed = ground_speed(t, i, dir);
    if speed <= 1e-4 {
        b.run_up_m = 0.0;
        b.run_z = b.pos.z;
        return;
    }
    if w.opening_at(b.pos.xy()).is_some() {
        speed *= SQUEEZE_FACTOR;
        rep.squeezing = true;
    }
    let unit = Vec2::new(dir.x / len(dir), dir.y / len(dir));
    b.heading = unit.y.atan2(unit.x);
    let step = Vec2::new(unit.x * speed * h, unit.y * speed * h);
    let mut moved = false;
    'attempts: for k in 0..=SLIDE_TURNS {
        let turn = k as f32 * SLIDE_TURN_STEP;
        let (sin, cos) = turn.sin_cos();
        for sign in [1.0_f32, -1.0] {
            if k == 0 && sign < 0.0 {
                continue;
            }
            let s = sign * sin;
            let delta = Vec2::new((step.x * cos - step.y * s) * cos, (step.x * s + step.y * cos) * cos);
            let before = b.pos;
            match try_walk(w, t, b, delta, unit, speed) {
                Walk::Moved | Walk::Fell => {
                    moved = true;
                    break 'attempts;
                }
                Walk::Blocked(reason, verdict) => {
                    b.pos = before;
                    rep.blocked = true;
                    rep.blocked_by = rep.blocked_by.or(reason);
                    rep.verdict = rep.verdict.or(verdict);
                }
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

fn try_walk(w: &World3D, t: &Traits, b: &mut Body, delta: Vec2, unit: Vec2, speed: f32) -> Walk {
    let q = Vec2::new(b.pos.x + delta.x, b.pos.y + delta.y);
    if w.is_water_or_oob(q) {
        return Walk::Blocked(None, None);
    }
    let z = b.pos.z;
    let floor = w.stand_height(t, q, z);
    if !w.standable(t, q, floor) {
        let reason = w.bands_at(q).next().map(|_| Reason::TopTooNarrow);
        return Walk::Blocked(reason, None);
    }
    let dz = floor - z;
    if dz > t.step_up_m() {
        if let Some(o) = w.opening_at(q) {
            let link = LinkKind::Squeeze { w_cm: o.width_cm(), h_cm: o.height_cm() };
            let v = judge(t, &link);
            let reason = if let Verdict::No(r) = v { r } else { Reason::TooHigh };
            return Walk::Blocked(Some(reason), Some((link, v)));
        }
        return Walk::Blocked(None, None);
    }
    if -dz > t.step_up_m() {
        b.pos.x = q.x;
        b.pos.y = q.y;
        b.mode = Mode::Airborne {
            vel: Vec3::new(unit.x * speed, unit.y * speed, 0.0),
            origin: Vec3::new(b.pos.x - delta.x, b.pos.y - delta.y, z),
            peak_z: z,
            winded: false,
        };
        return Walk::Fell;
    }
    b.pos = Vec3::at(q, floor);
    Walk::Moved
}

pub fn can_step_to(w: &World3D, t: &Traits, b: &Body, q: Vec2) -> bool {
    if !q.x.is_finite() || !q.y.is_finite() || w.is_water_or_oob(q) {
        return false;
    }
    let floor = w.stand_height(t, q, b.pos.z);
    w.standable(t, q, floor) && floor - b.pos.z <= t.step_up_m() && !w.blocks(t, Vec3::at(q, floor))
}

struct ClimbTarget {
    d: f32,
    link: LinkKind,
    verdict: Verdict,
    to: Vec3,
    speed_factor: f32,
}

fn roof_arrival(w: &World3D, t: &Traits, bi: u32, near: Vec2) -> Option<Vec3> {
    let poly = &w.map().buildings[bi as usize].footprint;
    let (q, _) = nearest_on_boundary(poly, near);
    let mut best: Option<(f32, Vec2)> = None;
    for k in 0..16 {
        let a = k as f32 * std::f32::consts::TAU / 16.0;
        let c = Vec2::new(q.x + 0.3 * a.cos(), q.y + 0.3 * a.sin());
        if point_in_polygon(c, poly) {
            let d = nearest_on_boundary(poly, c).1;
            if best.map_or(true, |(bd, _)| d > bd + 1e-6) {
                best = Some((d, c));
            }
        }
    }
    let c = best?.1;
    let z = w.stand_height(t, c, w.surface_height(c));
    (z >= crate::map::roof_height(&w.map().buildings[bi as usize], c) - ROOF_SLACK_M && w.standable(t, c, z) && !w.blocks(t, Vec3::at(c, z))).then(|| Vec3::at(c, z))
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
        out.push(ClimbTarget { d: 0.0, link, verdict, to: Vec3::at(p, target), speed_factor: 0.3 });
    }
}

fn climb_targets(w: &World3D, t: &Traits, p: Vec2, z: f32, down: bool) -> Vec<ClimbTarget> {
    let mut out = Vec::new();
    if let Some(bi) = w.building_at(p) {
        shaft_targets(w, t, bi, p, z, down, &mut out);
        return out;
    }
    if w.bands_at(p).next().is_some() {
        return out;
    }
    for d in w.pipes_near(p, CLIMB_REACH_M) {
        let link = LinkKind::Climb { grip: Grip::Pipe { diameter_cm: d.diameter_cm, load_kg: d.load_kg() } };
        if let Some(to) = roof_arrival(w, t, d.building, d.pos) {
            out.push(ClimbTarget { d: dist(p, d.pos), link, verdict: judge(t, &link), to, speed_factor: 0.25 });
        }
    }
    for tr in w.trees_near(p, CLIMB_REACH_M) {
        if z < tr.canopy_z() - 0.05 {
            let link = LinkKind::Climb { grip: Grip::Trunk };
            out.push(ClimbTarget { d: dist(p, tr.pos), link, verdict: judge(t, &link), to: Vec3::at(tr.pos, tr.canopy_z()), speed_factor: 0.4 });
        }
    }
    for (bi, q) in w.walls_near(p, CLIMB_REACH_M) {
        let b = &w.map().buildings[bi as usize];
        let grip = if b.wall.is_rough() { Grip::Rough } else { Grip::Smooth };
        let link = LinkKind::Climb { grip };
        let verdict = judge(t, &link).worst(judge(t, &LinkKind::Roof { pitch_deg: w.roof_pitch_deg(bi) }));
        if let Some(to) = roof_arrival(w, t, bi, q) {
            if to.z > z {
                out.push(ClimbTarget { d: dist(p, q), link, verdict, to, speed_factor: 0.4 });
            }
        }
        let ways = w.interior(bi).into_iter().flat_map(|it| &it.passages).filter(|ps| ps.kind.is_entry() && !ps.kind.is_shaft() && ps.bottom_z > z + t.step_up_m() && dist(p, ps.a) <= ENTRY_REACH_M && w.passage_fits(t, ps));
        out.extend(ways.map(|ps| ClimbTarget { d: 0.0, link, verdict: judge(t, &link), to: Vec3::at(ps.centre(), ps.bottom_z), speed_factor: 0.4 }));
    }
    for (fi, q) in w.fences_near(p, CLIMB_REACH_M) {
        let f = w.fence(fi);
        let top = w.map().ground_height(q) + f.height;
        if z >= top - 0.05 {
            continue;
        }
        let (grip, factor) = match f.material {
            FenceMaterial::Wood | FenceMaterial::Metal => (Grip::Rails, 0.4),
            FenceMaterial::ChainLink | FenceMaterial::Hedge => (Grip::Mesh, 0.3),
            FenceMaterial::Brick | FenceMaterial::Stone => (Grip::Rough, 0.4),
        };
        let link = LinkKind::Climb { grip };
        let verdict = w.fence_climb(t, f, z - w.map().ground_height(q)).worst(judge(t, &LinkKind::FenceTop { width_cm: f.top_width_cm }));
        out.push(ClimbTarget { d: dist(p, q), link, verdict, to: Vec3::at(q, top), speed_factor: factor });
    }
    out
}

fn try_climb(w: &World3D, t: &Traits, b: &mut Body, down: bool, rep: &mut StepReport) {
    let mut c = climb_targets(w, t, b.pos.xy(), b.pos.z, down);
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
            b.mode = Mode::Climbing { to: pick.to, speed: pick.speed_factor * t.run_ms, winded };
            b.run_up_m = 0.0;
        }
    }
}

fn climb_step(b: &mut Body, to: Vec3, speed: f32, winded: bool, h: f32, rep: &mut StepReport) {
    let down = to.z < b.pos.z;
    let z = if down { b.pos.z - speed * h } else { b.pos.z + speed * h };
    if (!down && z >= to.z) || (down && z <= to.z) {
        b.pos = to;
        b.run_z = to.z;
        b.mode = if winded { Mode::Recovering { left_s: STRETCH_RECOVER_S } } else { Mode::Ground };
        rep.landed = true;
    } else {
        b.pos.z = z;
    }
}

fn launch(w: &World3D, t: &Traits, b: &mut Body, dir: Vec2, rep: &mut StepReport) {
    let p = b.pos.xy();
    let run_up = b.run_up_m >= RUN_UP_M;
    let moving = len(dir) > 1e-4;
    let unit = if moving { Vec2::new(dir.x / len(dir), dir.y / len(dir)) } else { Vec2::new(b.heading.cos(), b.heading.sin()) };
    if moving {
        b.heading = unit.y.atan2(unit.x);
    }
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
        None if moving => (45.0_f32.to_radians(), None),
        None => (90.0_f32.to_radians(), None),
    };
    let vx = if moving { t.take_off_ms * theta.cos() + if run_up { t.run_up_ms } else { 0.0 } } else { 0.0 };
    let vel = Vec3::new(unit.x * vx, unit.y * vx, t.take_off_ms * theta.sin());
    let winded = matches!(verdict, Some((_, Verdict::Stretch { .. })));
    rep.verdict = verdict;
    b.mode = Mode::Airborne { vel, origin: b.pos, peak_z: b.pos.z, winded };
    b.run_up_m = 0.0;
}

fn air_step(w: &World3D, t: &Traits, b: &mut Body, h: f32, rep: &mut StepReport) {
    let Mode::Airborne { mut vel, origin, mut peak_z, winded } = b.mode else { return };
    vel.z -= G * h;
    if vel.z <= 0.3 {
        let hs = vel.x.hypot(vel.y);
        let fwd = if hs > 1e-3 { Vec2::new(vel.x / hs, vel.y / hs) } else { Vec2::new(b.heading.cos(), b.heading.sin()) };
        let (grab, up) = (0.5 * t.length_m(), 0.7 * t.length_m());
        let ahead = |k: usize| Vec2::new(b.pos.x + fwd.x * k as f32 * GRAB_STEP_M, b.pos.y + fwd.y * k as f32 * GRAB_STEP_M);
        for k in 1..=(grab / GRAB_STEP_M) as usize {
            let q = ahead(k);
            let f = if w.is_water_or_oob(q) { b.pos.z } else { w.stand_height(t, q, b.pos.z) };
            if f > b.pos.z && f <= b.pos.z + up && w.standable(t, q, f) && (1..=k).all(|j| !w.blocks(t, Vec3::at(ahead(j), f))) {
                b.pos = Vec3::at(q, f);
                land(t, b, f, peak_z, winded, rep);
                rep.mantled = true;
                return;
            }
        }
    }
    let mut next = Vec3::new(b.pos.x + vel.x * h, b.pos.y + vel.y * h, b.pos.z);
    if w.blocks(t, next) {
        vel.x = 0.0;
        vel.y = 0.0;
        next = b.pos;
    }
    let nz = b.pos.z + vel.z * h;
    let floor = w.stand_height(t, next.xy(), b.pos.z);
    if nz <= floor {
        if w.standable(t, next.xy(), floor) && !w.blocks(t, Vec3::at(next.xy(), floor)) {
            b.pos = Vec3::at(next.xy(), floor);
            land(t, b, floor, peak_z, winded, rep);
        } else {
            b.pos = origin;
            b.mode = Mode::Ground;
            b.run_z = origin.z;
            rep.blocked = true;
        }
        return;
    }
    next.z = nz;
    if w.blocks(t, next) {
        vel.z = vel.z.min(0.0);
        next.z = b.pos.z;
    }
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
