//! The per-link question: does this fit / reach / hold you? Pure functions of a body and a feature, with the
//! answer as a margin (`ability / demand`). See `docs/sandbox/traversal.md` section 2.

use crate::traits::Traits;
use sim::species::Ability;

pub const G: f32 = 9.81;
/// Margin from which a move costs nothing.
pub const CLEAR_MARGIN: f32 = 1.15;
/// A `Stretch` move leaves the animal winded this long.
pub const STRETCH_RECOVER_S: f32 = 0.8;
/// Flat run-up needed before the edge for the run-up speed to count.
pub const RUN_UP_M: f32 = 3.0;
/// Heaviest animal whose claws hold on a rough wall.
pub const MAX_WALL_CLIMB_KG: f32 = 15.0;
/// A fence top must be this fraction of the body length wide to stand on.
pub const FENCE_TOP_RATIO: f32 = 0.08;
/// Margin reported when nothing limits the body.
pub const NO_LIMIT: f32 = 99.0;
/// Launch angles tried, degrees (a roof edge allows no steeper take-off).
const ANGLE_MIN_DEG: f32 = 15.0;
const ANGLE_MAX_DEG: f32 = 45.0;
const ANGLE_STEP_DEG: f32 = 0.25;
/// Steepest roof walkable without sliding, and the start of the stretch band.
pub const ROOF_WALK_DEG: f32 = 40.0;
pub const ROOF_SLIDE_DEG: f32 = 50.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Grip {
    /// Brick, stone, wood or plaster wall.
    Rough,
    /// Glass, metal or painted concrete.
    Smooth,
    Pipe { diameter_cm: f32, load_kg: f32 },
    Trunk,
    /// Chain-link: fingers in the mesh.
    Mesh,
    /// Rails and boards of a wood or metal fence.
    Rails,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LinkKind {
    /// `dz` = landing height minus take-off height. `run_up` = a flat run of at least [`RUN_UP_M`] came before.
    Jump { gap_m: f32, dz: f32, run_up: bool },
    Squeeze { w_cm: f32, h_cm: f32 },
    Climb { grip: Grip },
    FenceTop { width_cm: f32 },
    Roof { pitch_deg: f32 },
    /// A fall of `dz` metres (positive).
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
    /// Nothing in reach to climb (reported by the controller, never by `judge`).
    NothingToClimb,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Verdict {
    /// Margin >= [`CLEAR_MARGIN`]: no penalty.
    Clear { margin: f32 },
    /// Margin 1.00..1.15: allowed, the animal is winded afterwards.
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

    /// The worse of two verdicts (a `No` beats a `Stretch` beats a `Clear`).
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

/// Best launch for a jump whose landing is `dz` above the take-off: `(angle in radians, horizontal reach in
/// metres including the forepaw grab)`. `run_up` adds the run-up speed to the horizontal speed.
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
            let (mw, mh) = (w_cm / t.squeeze_cm, h_cm / (1.3 * t.squeeze_cm));
            classify(mw.min(mh), if mw <= mh { Reason::TooWide } else { Reason::TooTall })
        }
        LinkKind::Climb { grip } => {
            if !t.can(Ability::Climb) {
                return Verdict::No(Reason::NoAbility);
            }
            match grip {
                Grip::Smooth => Verdict::No(Reason::TooSmooth),
                Grip::Rough => classify(MAX_WALL_CLIMB_KG / t.mass_kg, Reason::TooHeavy),
                Grip::Pipe { diameter_cm, load_kg } => {
                    let paw_span_cm = 0.18 * t.length_cm;
                    if diameter_cm > 2.0 * paw_span_cm {
                        Verdict::No(Reason::TooWide)
                    } else {
                        classify(load_kg / t.mass_kg, Reason::TooHeavy)
                    }
                }
                Grip::Trunk | Grip::Mesh | Grip::Rails => Verdict::Clear { margin: NO_LIMIT },
            }
        }
        LinkKind::FenceTop { width_cm } => classify(width_cm / (FENCE_TOP_RATIO * t.length_cm), Reason::TopTooNarrow),
        LinkKind::Roof { pitch_deg } => {
            if pitch_deg <= ROOF_WALK_DEG {
                Verdict::Clear { margin: NO_LIMIT }
            } else if pitch_deg <= ROOF_SLIDE_DEG {
                Verdict::Stretch { margin: 1.0 }
            } else {
                Verdict::No(Reason::TooSteep)
            }
        }
        LinkKind::Drop { dz } => {
            let len = t.length_m();
            if dz <= 6.0 * len {
                Verdict::Clear { margin: NO_LIMIT }
            } else if dz <= 10.0 * len {
                Verdict::Stretch { margin: 1.0 }
            } else {
                Verdict::No(Reason::TooHigh)
            }
        }
    }
}

/// A line for the HUD: why the move works or does not, in numbers.
pub fn explain(t: &Traits, link: &LinkKind) -> String {
    let v = judge(t, link);
    match *link {
        LinkKind::Squeeze { w_cm, h_cm } => match v {
            Verdict::No(_) => format!("hole {w_cm:.0} x {h_cm:.0} cm, you need {:.1} x {:.1} cm", t.squeeze_cm, 1.3 * t.squeeze_cm),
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
                _ => format!("you weigh {:.1} kg, claws hold {MAX_WALL_CLIMB_KG:.0} kg", t.mass_kg),
            },
            _ => "you can climb it".to_string(),
        },
        LinkKind::FenceTop { width_cm } => match v {
            Verdict::No(_) => format!("fence top {width_cm:.0} cm, you need {:.1} cm", FENCE_TOP_RATIO * t.length_cm),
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::traits::traits_of;

    fn margin(v: Verdict) -> f32 {
        v.margin().unwrap_or_else(|| panic!("{v:?}"))
    }

    fn jump(who: &str, gap: f32, dz: f32) -> Verdict {
        judge(&traits_of(who), &LinkKind::Jump { gap_m: gap, dz, run_up: true })
    }

    fn squeeze(who: &str) -> Verdict {
        judge(&traits_of(who), &LinkKind::Squeeze { w_cm: 12.0, h_cm: 20.0 })
    }

    #[test]
    fn roof_gap_worked_example() {
        // Biscuit reaches about 1.47 m of a 2.3 m gap; Pip clears it with margin 1.20.
        let b = best_jump(&traits_of("Biscuit"), 0.0, true).1;
        assert!((b - 1.47).abs() < 0.03, "{b}");
        assert_eq!(jump("Biscuit", 2.3, 0.0), Verdict::No(Reason::GapTooWide));
        assert!((margin(jump("Pip", 2.3, 0.0)) - 1.20).abs() < 0.03);
        assert!(matches!(jump("Pip", 2.3, 0.0), Verdict::Clear { .. }));
        // The boundary case: a 2.0 m gap, landing 0.6 m lower, is a stretch for Biscuit and easy for Pip.
        let v = jump("Biscuit", 2.0, -0.6);
        assert!(matches!(v, Verdict::Stretch { .. }), "{v:?}");
        assert!((margin(jump("Pip", 2.0, -0.6)) - 1.71).abs() < 0.05);
        assert_eq!(jump("Biscuit", 2.0, 0.0), Verdict::No(Reason::GapTooWide));
    }

    #[test]
    fn fence_hole_worked_example() {
        assert_eq!(squeeze("Biscuit"), Verdict::No(Reason::TooWide));
        assert!((margin(squeeze("Pip")) - 3.26).abs() < 0.1);
        assert!(matches!(squeeze("Tuck"), Verdict::Clear { .. }));
        assert!(!squeeze("Ember").allowed());
        let t = traits_of("Biscuit");
        assert_eq!(explain(&t, &LinkKind::Squeeze { w_cm: 12.0, h_cm: 20.0 }), "hole 12 x 20 cm, you need 13.3 x 17.2 cm");
    }

    #[test]
    fn drainpipe_worked_example() {
        let pvc = LinkKind::Climb { grip: Grip::Pipe { diameter_cm: 7.0, load_kg: 8.0 } };
        assert_eq!(judge(&traits_of("Biscuit"), &pvc), Verdict::No(Reason::TooHeavy));
        assert!(matches!(judge(&traits_of("Pip"), &pvc), Verdict::Clear { .. }));
        let iron = LinkKind::Climb { grip: Grip::Pipe { diameter_cm: 9.0, load_kg: 40.0 } };
        assert!((margin(judge(&traits_of("Biscuit"), &iron)) - 3.4).abs() < 0.1);
        assert_eq!(judge(&traits_of("Biscuit"), &LinkKind::Climb { grip: Grip::Smooth }), Verdict::No(Reason::TooSmooth));
    }

    #[test]
    fn fence_tops_roofs_drops() {
        let top = |who: &str, w: f32| judge(&traits_of(who), &LinkKind::FenceTop { width_cm: w });
        assert!(top("Biscuit", 9.0).allowed() && top("Pip", 3.0).allowed());
        assert_eq!(top("Biscuit", 3.0), Verdict::No(Reason::TopTooNarrow));
        assert!(!top("Pip", 0.0).allowed());
        let t = traits_of("Pip");
        assert!(judge(&t, &LinkKind::Roof { pitch_deg: 30.0 }).allowed());
        assert_eq!(judge(&t, &LinkKind::Roof { pitch_deg: 60.0 }), Verdict::No(Reason::TooSteep));
        assert!(matches!(judge(&t, &LinkKind::Drop { dz: 1.0 }), Verdict::Clear { .. }));
        assert_eq!(judge(&t, &LinkKind::Drop { dz: 5.0 }), Verdict::No(Reason::TooHigh));
    }
}
