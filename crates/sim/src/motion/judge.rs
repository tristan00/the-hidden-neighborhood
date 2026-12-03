use super::traits::Traits;
use crate::species::Ability;

pub const G: f32 = 9.81;
pub const CLEAR_MARGIN: f32 = 1.15;
pub const STRETCH_RECOVER_S: f32 = 0.35;
pub const RUN_UP_M: f32 = 3.0;
pub const MAX_WALL_CLIMB_KG: f32 = 2.0;
pub const MAX_TRUNK_CLIMB_KG: f32 = 16.0;
pub const MAX_MESH_CLIMB_KG: f32 = 14.0;
pub const MAX_RAIL_CLIMB_KG: f32 = 14.0;
pub const FENCE_TOP_RATIO: f32 = 0.08;
pub const NO_LIMIT: f32 = 99.0;
const ANGLE_MIN_DEG: f32 = 15.0;
const ANGLE_MAX_DEG: f32 = 78.0;
const ANGLE_STEP_DEG: f32 = 0.5;
pub const ROOF_WALK_DEG: f32 = 42.0;
pub const ROOF_SLIDE_DEG: f32 = 52.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Grip {
    Rough,
    Smooth,
    Pipe { diameter_cm: f32, load_kg: f32, smooth: bool },
    Trunk,
    Mesh,
    Rails,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LinkKind {
    Jump { gap_m: f32, dz: f32, run_up: bool },
    Squeeze { w_cm: f32, h_cm: f32 },
    Climb { grip: Grip },
    FenceTop { width_cm: f32 },
    Roof { pitch_deg: f32 },
    Drop { dz: f32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    TooWide,
    TooTall,
    GapTooWide,
    TooHeavy,
    NoAbility,
    TooSmooth,
    TooSteep,
    TopTooNarrow,
    TooHigh,
    NothingToClimb,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Verdict {
    Clear { margin: f32 },
    Stretch { margin: f32 },
    No(Reason),
}

impl Verdict {
    pub fn allowed(self) -> bool {
        !matches!(self, Verdict::No(_))
    }

    pub fn margin(self) -> Option<f32> {
        match self {
            Verdict::Clear { margin } | Verdict::Stretch { margin } => Some(margin),
            Verdict::No(_) => None,
        }
    }

    pub fn worst(self, other: Verdict) -> Verdict {
        match (self, other) {
            (Verdict::No(r), _) | (_, Verdict::No(r)) => Verdict::No(r),
            (Verdict::Stretch { margin: a }, Verdict::Stretch { margin: b }) => Verdict::Stretch { margin: a.min(b) },
            (s @ Verdict::Stretch { .. }, _) | (_, s @ Verdict::Stretch { .. }) => s,
            (Verdict::Clear { margin: a }, Verdict::Clear { margin: b }) => Verdict::Clear { margin: a.min(b) },
        }
    }
}

fn classify(margin: f32, why: Reason) -> Verdict {
    if margin.is_nan() || margin < 1.0 {
        Verdict::No(why)
    } else if margin < CLEAR_MARGIN {
        Verdict::Stretch { margin }
    } else {
        Verdict::Clear { margin: margin.min(NO_LIMIT) }
    }
}

pub fn fence_top_min_cm(t: &Traits) -> f32 {
    if t.upright() {
        35.0
    } else if t.can(Ability::Climb) {
        FENCE_TOP_RATIO * t.length_cm
    } else if t.take_off_ms >= 3.8 {
        0.11 * t.length_cm
    } else {
        0.26 * t.length_cm
    }
}

pub fn drop_limits(t: &Traits) -> (f32, f32) {
    if t.can(Ability::Fly) {
        return (NO_LIMIT, NO_LIMIT);
    }
    if t.upright() {
        return (2.2, 3.6);
    }
    if t.can(Ability::Climb) {
        let safe = (4.6 / t.mass_kg.max(0.25).powf(0.42)).clamp(2.2, 8.5);
        (safe, safe * 1.6)
    } else {
        let safe = (2.1 / t.mass_kg.max(0.5).powf(0.20)).clamp(1.2, 2.2);
        (safe, safe * 1.5)
    }
}

pub fn best_jump(t: &Traits, dz: f32, run_up: bool) -> (f32, f32) {
    let (mut best_theta, mut best_reach) = (ANGLE_MAX_DEG.to_radians(), 0.0_f32);
    let mut deg = ANGLE_MIN_DEG;
    while deg <= ANGLE_MAX_DEG + 1e-3 {
        let th = deg.to_radians();
        let vx = t.take_off_ms * th.cos() + if run_up { t.run_up_ms } else { 0.0 };
        let vy = t.take_off_ms * th.sin();
        let disc = vy * vy - 2.0 * G * dz;
        if disc >= 0.0 {
            let x = vx * (vy + disc.sqrt()) / G;
            if x > best_reach {
                (best_theta, best_reach) = (th, x);
            }
        }
        deg += ANGLE_STEP_DEG;
    }
    (best_theta, if best_reach > 0.0 { best_reach + 0.5 * t.length_m() } else { 0.0 })
}

pub fn judge(t: &Traits, link: &LinkKind) -> Verdict {
    match *link {
        LinkKind::Jump { gap_m, dz, run_up } => {
            if gap_m <= 0.0 {
                return Verdict::Clear { margin: NO_LIMIT };
            }
            classify(best_jump(t, dz, run_up).1 / gap_m, Reason::GapTooWide)
        }
        LinkKind::Squeeze { w_cm, h_cm } => {
            let (mw, mh) = (w_cm / t.squeeze_cm, h_cm / t.squeeze_cm);
            classify(mw.min(mh), if mw <= mh { Reason::TooWide } else { Reason::TooTall })
        }
        LinkKind::Climb { grip } => {
            if !t.can(Ability::Climb) {
                return Verdict::No(Reason::NoAbility);
            }
            match grip {
                Grip::Smooth => Verdict::No(Reason::TooSmooth),
                Grip::Rough => classify(MAX_WALL_CLIMB_KG / t.mass_kg, Reason::TooHeavy),
                Grip::Pipe { diameter_cm, load_kg, smooth } => {
                    if smooth {
                        if t.mass_kg <= 1.0 && diameter_cm <= 10.0 {
                            Verdict::Stretch { margin: (1.0 / t.mass_kg.max(0.1)).min(CLEAR_MARGIN - 0.01) }
                        } else {
                            Verdict::No(Reason::TooSmooth)
                        }
                    } else {
                        let max_diam = (0.36 * t.length_cm).clamp(12.0, 18.0);
                        if diameter_cm > max_diam {
                            Verdict::No(Reason::TooWide)
                        } else {
                            classify(load_kg / t.mass_kg, Reason::TooHeavy)
                        }
                    }
                }
                Grip::Trunk => classify(MAX_TRUNK_CLIMB_KG / t.mass_kg, Reason::TooHeavy),
                Grip::Mesh => classify(MAX_MESH_CLIMB_KG / t.mass_kg, Reason::TooHeavy),
                Grip::Rails => classify(MAX_RAIL_CLIMB_KG / t.mass_kg, Reason::TooHeavy),
            }
        }
        LinkKind::FenceTop { width_cm } => classify(width_cm / fence_top_min_cm(t), Reason::TopTooNarrow),
        LinkKind::Roof { pitch_deg } => {
            let (walk, slide) = if t.can(Ability::Climb) { (ROOF_WALK_DEG, ROOF_SLIDE_DEG) } else { (28.0, 36.0) };
            if pitch_deg <= walk {
                Verdict::Clear { margin: NO_LIMIT }
            } else if pitch_deg <= slide {
                Verdict::Stretch { margin: 1.0 }
            } else {
                Verdict::No(Reason::TooSteep)
            }
        }
        LinkKind::Drop { dz } => {
            if t.can(Ability::Fly) {
                return Verdict::Clear { margin: NO_LIMIT };
            }
            let (safe, max_ok) = drop_limits(t);
            if dz <= safe {
                Verdict::Clear { margin: (safe / dz.max(0.01)).min(NO_LIMIT) }
            } else if dz <= max_ok {
                Verdict::Stretch { margin: (max_ok / dz).max(1.0) }
            } else {
                Verdict::No(Reason::TooHigh)
            }
        }
    }
}

pub fn explain(t: &Traits, link: &LinkKind) -> String {
    let v = judge(t, link);
    match *link {
        LinkKind::Squeeze { w_cm, h_cm } => match v {
            Verdict::No(_) => format!("hole {w_cm:.0} x {h_cm:.0} cm, you need {:.1} x {:.1} cm", t.squeeze_cm, t.squeeze_cm),
            _ => format!("hole {w_cm:.0} x {h_cm:.0} cm, you fit ({:.1} cm needed)", t.squeeze_cm),
        },
        LinkKind::Jump { gap_m, dz, run_up } => {
            let reach = best_jump(t, dz, run_up).1;
            match v {
                Verdict::No(_) => format!("gap {gap_m:.1} m, you reach {reach:.1} m"),
                _ => format!("gap {gap_m:.1} m, you reach {reach:.1} m: you make it"),
            }
        }
        LinkKind::Climb { grip } => match v {
            Verdict::No(Reason::NoAbility) => "you cannot climb".to_string(),
            Verdict::No(Reason::TooSmooth) => "too smooth to grip".to_string(),
            Verdict::No(Reason::TooWide) => "the pipe is too thick for your paws".to_string(),
            Verdict::No(_) => match grip {
                Grip::Pipe { load_kg, .. } => format!("pipe holds {load_kg:.0} kg, you weigh {:.1} kg", t.mass_kg),
                Grip::Trunk => format!("you weigh {:.1} kg, bark holds {MAX_TRUNK_CLIMB_KG:.0} kg", t.mass_kg),
                Grip::Mesh => format!("you weigh {:.1} kg, mesh holds {MAX_MESH_CLIMB_KG:.0} kg", t.mass_kg),
                Grip::Rails => format!("you weigh {:.1} kg, wood holds {MAX_RAIL_CLIMB_KG:.0} kg", t.mass_kg),
                _ => format!("you weigh {:.1} kg, sheer masonry holds {MAX_WALL_CLIMB_KG:.0} kg", t.mass_kg),
            },
            _ => "you can climb it".to_string(),
        },
        LinkKind::FenceTop { width_cm } => match v {
            Verdict::No(_) => format!("fence top {width_cm:.0} cm, you need {:.1} cm", fence_top_min_cm(t)),
            _ => format!("fence top {width_cm:.0} cm holds you"),
        },
        LinkKind::Roof { pitch_deg } => match v {
            Verdict::No(_) => format!("roof pitch {pitch_deg:.0} degrees: you slide"),
            _ => format!("roof pitch {pitch_deg:.0} degrees: you can walk it"),
        },
        LinkKind::Drop { dz } => match v {
            Verdict::No(_) => format!("drop {dz:.1} m is too far for your size"),
            _ => format!("drop {dz:.1} m"),
        },
    }
}
