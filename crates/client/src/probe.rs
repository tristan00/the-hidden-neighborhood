//! The spot probe (`--script probe --spot X,Y[@DEG[/DEG...]] ...`): a scripted sandbox run for places on a real map where the
//! camera used to sit inside a building or the animal used to stand pinned against a wall. At each spot it
//!
//! 1. puts the animal there and turns the camera once round it (360 degrees, [`ORBIT_S`] seconds), so the sandbox's
//!    camera audit sees every angle at the spot;
//! 2. drives the animal away, pushing at the bearing `@DEG` (map degrees, 0 = east, 90 = north; default: straight
//!    away from the nearest wall) for up to [`LEAVE_S`] seconds, and logs how far from the spot it got. With
//!    several bearings (`@180/215/225`) it goes back to the spot before each one.
//!
//! The animal is "pinned" when it is not at least [`FAR_M`] away by then. The run's verdict is [`Probe::summary`].
//! No Bevy in here: [`Probe::step`] is fed the driver and gives the input and camera yaw for the tick.

use sim::map::Vec2;

use crate::drive::{Driver, Input};

/// One full turn of the camera takes this long, seconds.
pub const ORBIT_S: f32 = 6.0;
/// The animal gets this long to get [`FAR_M`] from the spot, seconds.
pub const LEAVE_S: f32 = 10.0;
/// How far from the spot counts as away, metres.
pub const FAR_M: f32 = 5.0;

/// A place to probe, map metres, and the bearings to leave at, one run each (map degrees); none: one run "away
/// from the wall".
#[derive(Clone, Debug, PartialEq)]
pub struct Spot {
    pub at: Vec2,
    pub bearings_deg: Vec<f32>,
}

impl Spot {
    /// `X,Y`, `X,Y@DEG` or `X,Y@DEG/DEG/...`.
    pub fn parse(s: &str) -> Result<Spot, String> {
        let bad = || format!("--spot '{s}': expected X,Y or X,Y@DEG[/DEG...] (metres, degrees)");
        let num = |v: &str| v.trim().parse::<f32>().ok().filter(|v| v.is_finite()).ok_or_else(bad);
        let (xy, degs) = match s.split_once('@') {
            Some((xy, d)) => (xy, d.split('/').map(num).collect::<Result<Vec<_>, _>>()?),
            None => (s, Vec::new()),
        };
        let (x, y) = xy.split_once(',').ok_or_else(bad)?;
        Ok(Spot { at: Vec2::new(num(x)?, num(y)?), bearings_deg: degs })
    }

    /// The bearings this spot is left at, map radians; `None` for "away from the wall".
    fn runs(&self) -> Vec<Option<f32>> {
        if self.bearings_deg.is_empty() {
            vec![None]
        } else {
            self.bearings_deg.iter().map(|d| Some(d.to_radians())).collect()
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    Arrive,
    Orbit { t: f32 },
    /// Leaving at the `run`th bearing of the spot.
    Leave { t: f32, bearing: f32, run: usize },
}

/// How one spot went.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Outcome {
    pub spot: Vec2,
    /// The bearing it was driven at, map degrees (NaN when it never got that far).
    pub bearing_deg: f32,
    /// The most metres from the spot the animal reached.
    pub reached_m: f32,
    /// Seconds it took to get [`FAR_M`] away, `None` if it never did.
    pub left_after_s: Option<f32>,
}

/// What the probe asks of this tick.
#[derive(Clone, Copy, Debug, Default)]
pub struct Step {
    pub input: Input,
    /// The camera's yaw, while the probe turns it.
    pub yaw: Option<f32>,
}

pub struct Probe {
    spots: Vec<Spot>,
    idx: usize,
    phase: Phase,
    yaw0: f32,
    reached: f32,
    pub outcomes: Vec<Outcome>,
}

impl Probe {
    /// A probe over `spots` (at least one), the camera starting at `yaw0`.
    pub fn new(spots: Vec<Spot>, yaw0: f32) -> Result<Probe, String> {
        if spots.is_empty() {
            return Err("--script probe needs at least one --spot X,Y".into());
        }
        Ok(Probe { spots, idx: 0, phase: Phase::Arrive, yaw0, reached: 0.0, outcomes: Vec::new() })
    }

    pub fn finished(&self) -> bool {
        self.idx >= self.spots.len()
    }

    /// Whether every spot was left (the animal got [`FAR_M`] away within [`LEAVE_S`]).
    pub fn passed(&self) -> bool {
        self.finished() && self.outcomes.iter().all(|o| o.left_after_s.is_some())
    }

    /// The input and camera yaw for this tick of `d`; `None` once every spot is done.
    pub fn step(&mut self, d: &mut Driver, dt: f32) -> Option<Step> {
        let spot = self.spots.get(self.idx)?.clone();
        let runs = spot.runs();
        let n = self.idx + 1;
        match self.phase {
            Phase::Arrive => {
                if let Err(e) = d.teleport(spot.at) {
                    d.log_line(format!("probe: spot {n} ({:.0}, {:.0}) cannot be stood on: {e}", spot.at.x, spot.at.y));
                    for b in runs {
                        let bearing_deg = b.map_or(f32::NAN, f32::to_degrees);
                        self.outcomes.push(Outcome { spot: spot.at, bearing_deg, reached_m: 0.0, left_after_s: None });
                    }
                    self.next_spot();
                    return Some(Step::default());
                }
                d.log_line(format!("probe: spot {n} at {:.0}, {:.0}: the camera turns once round the animal", spot.at.x, spot.at.y));
                self.phase = Phase::Orbit { t: 0.0 };
                Some(Step { input: Input::default(), yaw: Some(self.yaw0) })
            }
            Phase::Orbit { t } => {
                let t = t + dt;
                if t >= ORBIT_S {
                    d.log_line(format!("probe: spot {n}: orbit done (360 degrees)"));
                    return Some(self.start_leave(d, runs[0], 0));
                }
                self.phase = Phase::Orbit { t };
                Some(Step { input: Input::default(), yaw: Some(self.yaw0 + std::f32::consts::TAU * t / ORBIT_S) })
            }
            Phase::Leave { t, bearing, run } => {
                let t = t + dt;
                let away = (d.pos().x - spot.at.x).hypot(d.pos().y - spot.at.y);
                self.reached = self.reached.max(away);
                let deg = bearing.to_degrees().rem_euclid(360.0);
                let left_after_s = if away >= FAR_M {
                    d.log_line(format!("probe: spot {n} at {deg:.0} degrees: the fox is {away:.1} m away after {t:.1} s"));
                    Some(Some(t))
                } else if t >= LEAVE_S {
                    d.log_line(format!("probe: spot {n} at {deg:.0} degrees: PINNED, only {:.1} m away after {LEAVE_S:.0} s", self.reached));
                    Some(None)
                } else {
                    None
                };
                if let Some(left_after_s) = left_after_s {
                    self.outcomes.push(Outcome { spot: spot.at, bearing_deg: deg, reached_m: self.reached, left_after_s });
                    if run + 1 < runs.len() {
                        if let Err(e) = d.teleport(spot.at) {
                            // It stood there a moment ago, so this is a bug, not a pin; it fails the run all the same.
                            d.log_line(format!("probe: spot {n}: cannot go back to the spot: {e}"));
                            self.outcomes.push(Outcome { spot: spot.at, bearing_deg: f32::NAN, reached_m: 0.0, left_after_s: None });
                            self.next_spot();
                            return Some(Step { input: Input::default(), yaw: Some(self.yaw0) });
                        }
                        return Some(self.start_leave(d, runs[run + 1], run + 1));
                    }
                    self.next_spot();
                    return Some(Step { input: Input::default(), yaw: Some(self.yaw0) });
                }
                self.phase = Phase::Leave { t, bearing, run };
                Some(Step { input: Input { dir: Vec2::new(bearing.cos(), bearing.sin()), ..Input::default() }, yaw: Some(self.yaw0) })
            }
        }
    }

    /// Begin the `run`th run from the current spot, at `bearing` (map radians; `None`: away from the wall).
    fn start_leave(&mut self, d: &mut Driver, bearing: Option<f32>, run: usize) -> Step {
        let bearing = bearing.unwrap_or_else(|| away_from_wall(d));
        d.log_line(format!("probe: spot {}: driving away at {:.0} degrees", self.idx + 1, bearing.to_degrees().rem_euclid(360.0)));
        self.phase = Phase::Leave { t: 0.0, bearing, run };
        self.reached = 0.0;
        Step { input: Input::default(), yaw: Some(self.yaw0) }
    }

    fn next_spot(&mut self) {
        self.idx += 1;
        self.phase = Phase::Arrive;
    }

    /// The end-of-run line: one result per spot, then the verdict.
    pub fn summary(&self) -> String {
        let per: Vec<String> = self
            .outcomes
            .iter()
            .map(|o| match o.left_after_s {
                Some(s) => format!("({:.0}, {:.0}) at {:.0} left in {s:.1} s", o.spot.x, o.spot.y, o.bearing_deg),
                None => format!("({:.0}, {:.0}) at {:.0} PINNED at {:.1} m", o.spot.x, o.spot.y, o.bearing_deg, o.reached_m),
            })
            .collect();
        format!("{} -> {}", per.join("; "), if self.passed() { "PASS" } else { "FAIL" })
    }
}

/// Straight away from the nearest wall, pipe or fence within reach (map radians); east when there is none.
fn away_from_wall(d: &Driver) -> f32 {
    d.climb_surface().map_or(0.0, |(toward, _)| (-toward.y).atan2(-toward.x))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drive::{guelph, TICK};

    /// Run the probe over `spots` on the Guelph map, checking the camera turned a full circle.
    fn run(spots: Vec<Spot>) -> (Probe, Driver) {
        let map = guelph::map();
        let mut d = Driver::new(&map, spots[0].at, Some("Ember"), "red_fox").unwrap();
        let mut p = Probe::new(spots, 0.0).unwrap();
        let mut yaws = Vec::new();
        let mut n = 0;
        while let Some(s) = p.step(&mut d, TICK) {
            yaws.extend(s.yaw);
            d.tick(s.input, TICK);
            n += 1;
            assert!(n < 60 * 90, "the probe takes more than 90 s");
        }
        let turned = yaws.iter().cloned().fold(0.0_f32, f32::max) - yaws.iter().cloned().fold(0.0_f32, f32::min);
        assert!(turned >= std::f32::consts::TAU * 0.95, "the camera turned {turned} rad, not a full turn");
        (p, d)
    }

    #[test]
    fn spots_parse_and_reject_junk() {
        assert_eq!(Spot::parse("364,430").unwrap(), Spot { at: Vec2::new(364.0, 430.0), bearings_deg: vec![] });
        assert_eq!(Spot::parse("1.5, 2@180").unwrap().bearings_deg, vec![180.0]);
        assert_eq!(Spot::parse("1,2@180/215/225").unwrap().bearings_deg, vec![180.0, 215.0, 225.0]);
        for bad in ["", "1", "a,b", "1,2@x", "1,2,3", "NaN,1", "1,2@", "1,2@180/", "1,2@180/inf"] {
            assert!(Spot::parse(bad).is_err(), "{bad}");
        }
        assert!(Probe::new(vec![], 0.0).is_err());
    }

    /// The two Guelph spots at the bearings the check script drives (`tools/check_probe.ps1`): west, the axis push
    /// that pinned the fox first, and the pushes near the wall's right angle that pinned it after that fix. After
    /// one orbit per spot the fox gets 5 m away within 10 s at every one, back at the spot before each.
    #[test]
    fn fox_leaves_both_guelph_spots_within_ten_seconds() {
        let spots: Vec<Spot> = guelph::PROBE_SPOTS.iter().map(|s| Spot::parse(s).unwrap()).collect();
        let want: usize = spots.iter().map(|s| s.bearings_deg.len()).sum();
        let (p, d) = run(spots);
        println!("{}", d.log.join("\n"));
        assert_eq!(p.outcomes.len(), want, "{}", p.summary());
        assert!(p.passed(), "{}", p.summary());
        assert_eq!(d.log.iter().filter(|l| l.contains("orbit done")).count(), 2);
    }

    /// Without a bearing the probe drives straight away from the nearest wall.
    #[test]
    fn default_bearing_is_away_from_the_wall() {
        let spots = guelph::SPOTS.iter().map(|&(x, y)| Spot { at: Vec2::new(x, y), bearings_deg: vec![] }).collect();
        let (p, _) = run(spots);
        assert!(p.passed(), "{}", p.summary());
    }
}
