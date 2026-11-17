//! The spot probe (`--script probe --spot X,Y[@DEG] ...`): a scripted sandbox run for places on a real map where the
//! camera used to sit inside a building or the animal used to stand pinned against a wall. At each spot it
//!
//! 1. puts the animal there and turns the camera once round it (360 degrees, [`ORBIT_S`] seconds), so the sandbox's
//!    camera audit sees every angle at the spot;
//! 2. drives the animal away, pushing at the bearing `@DEG` (map degrees, 0 = east, 90 = north; default: straight
//!    away from the nearest wall) for up to [`LEAVE_S`] seconds, and logs how far from the spot it got.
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

/// A place to probe, map metres, and the bearing to leave at (map degrees) if it is not "away from the wall".
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub at: Vec2,
    pub bearing_deg: Option<f32>,
}

impl Spot {
    /// `X,Y` or `X,Y@DEG`.
    pub fn parse(s: &str) -> Result<Spot, String> {
        let bad = || format!("--spot '{s}': expected X,Y or X,Y@DEG (metres, degrees)");
        let (xy, deg) = match s.split_once('@') {
            Some((xy, d)) => (xy, Some(d.trim().parse::<f32>().map_err(|_| bad())?)),
            None => (s, None),
        };
        let (x, y) = xy.split_once(',').ok_or_else(bad)?;
        let (x, y) = (x.trim().parse::<f32>().map_err(|_| bad())?, y.trim().parse::<f32>().map_err(|_| bad())?);
        if !(x.is_finite() && y.is_finite() && deg.map_or(true, f32::is_finite)) {
            return Err(bad());
        }
        Ok(Spot { at: Vec2::new(x, y), bearing_deg: deg })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    Arrive,
    Orbit { t: f32 },
    Leave { t: f32, bearing: f32 },
}

/// How one spot went.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Outcome {
    pub spot: Vec2,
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
        let spot = *self.spots.get(self.idx)?;
        let n = self.idx + 1;
        match self.phase {
            Phase::Arrive => {
                if let Err(e) = d.teleport(spot.at) {
                    d.log_line(format!("probe: spot {n} ({:.0}, {:.0}) cannot be stood on: {e}", spot.at.x, spot.at.y));
                    self.outcomes.push(Outcome { spot: spot.at, reached_m: 0.0, left_after_s: None });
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
                    let bearing = spot.bearing_deg.map_or_else(|| away_from_wall(d), f32::to_radians);
                    d.log_line(format!("probe: spot {n}: orbit done (360 degrees); driving away at {:.0} degrees", bearing.to_degrees()));
                    self.phase = Phase::Leave { t: 0.0, bearing };
                    self.reached = 0.0;
                    return Some(Step { input: Input::default(), yaw: Some(self.yaw0) });
                }
                self.phase = Phase::Orbit { t };
                Some(Step { input: Input::default(), yaw: Some(self.yaw0 + std::f32::consts::TAU * t / ORBIT_S) })
            }
            Phase::Leave { t, bearing } => {
                let t = t + dt;
                let away = (d.pos().x - spot.at.x).hypot(d.pos().y - spot.at.y);
                self.reached = self.reached.max(away);
                let left_after_s = if away >= FAR_M {
                    d.log_line(format!("probe: spot {n}: the fox is {away:.1} m away after {t:.1} s"));
                    Some(Some(t))
                } else if t >= LEAVE_S {
                    d.log_line(format!("probe: spot {n}: PINNED, only {:.1} m away after {LEAVE_S:.0} s", self.reached));
                    Some(None)
                } else {
                    None
                };
                if let Some(left_after_s) = left_after_s {
                    self.outcomes.push(Outcome { spot: spot.at, reached_m: self.reached, left_after_s });
                    self.next_spot();
                    return Some(Step { input: Input::default(), yaw: Some(self.yaw0) });
                }
                self.phase = Phase::Leave { t, bearing };
                Some(Step { input: Input { dir: Vec2::new(bearing.cos(), bearing.sin()), ..Input::default() }, yaw: Some(self.yaw0) })
            }
        }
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
                Some(s) => format!("({:.0}, {:.0}) left in {s:.1} s", o.spot.x, o.spot.y),
                None => format!("({:.0}, {:.0}) PINNED at {:.1} m", o.spot.x, o.spot.y, o.reached_m),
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
            assert!(n < 60 * 40, "the probe takes more than 40 s");
        }
        let turned = yaws.iter().cloned().fold(0.0_f32, f32::max) - yaws.iter().cloned().fold(0.0_f32, f32::min);
        assert!(turned >= std::f32::consts::TAU * 0.95, "the camera turned {turned} rad, not a full turn");
        (p, d)
    }

    #[test]
    fn spots_parse_and_reject_junk() {
        assert_eq!(Spot::parse("364,430").unwrap(), Spot { at: Vec2::new(364.0, 430.0), bearing_deg: None });
        assert_eq!(Spot::parse("1.5, 2@180").unwrap().bearing_deg, Some(180.0));
        for bad in ["", "1", "a,b", "1,2@x", "1,2,3", "NaN,1"] {
            assert!(Spot::parse(bad).is_err(), "{bad}");
        }
        assert!(Probe::new(vec![], 0.0).is_err());
    }

    /// The two Guelph spots: the fox is driven at the bearing that used to pin it (west, into the diagonal glass
    /// wall) and gets 5 m away within 10 s from each.
    #[test]
    fn fox_leaves_both_guelph_spots_within_ten_seconds() {
        let spots = guelph::SPOTS.iter().map(|&(x, y)| Spot { at: Vec2::new(x, y), bearing_deg: Some(180.0) }).collect();
        let (p, d) = run(spots);
        println!("{}", d.log.join("\n"));
        assert!(p.passed(), "{}", p.summary());
    }

    /// Without a bearing the probe drives straight away from the nearest wall.
    #[test]
    fn default_bearing_is_away_from_the_wall() {
        let spots = guelph::SPOTS.iter().map(|&(x, y)| Spot { at: Vec2::new(x, y), bearing_deg: None }).collect();
        let (p, _) = run(spots);
        assert!(p.passed(), "{}", p.summary());
    }
}
