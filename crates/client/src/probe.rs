
use sim::map::Vec2;

use crate::drive::{Driver, Input};

pub const ORBIT_S: f32 = 6.0;
pub const LEAVE_S: f32 = 10.0;
pub const FAR_M: f32 = 5.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Spot {
    pub at: Vec2,
    pub bearings_deg: Vec<f32>,
}

impl Spot {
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
    Leave { t: f32, bearing: f32, run: usize },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Outcome {
    pub spot: Vec2,
    pub bearing_deg: f32,
    pub reached_m: f32,
    pub left_after_s: Option<f32>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Step {
    pub input: Input,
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
    pub fn new(spots: Vec<Spot>, yaw0: f32) -> Result<Probe, String> {
        if spots.is_empty() {
            return Err("--script probe needs at least one --spot X,Y".into());
        }
        Ok(Probe { spots, idx: 0, phase: Phase::Arrive, yaw0, reached: 0.0, outcomes: Vec::new() })
    }

    pub fn finished(&self) -> bool {
        self.idx >= self.spots.len()
    }

    pub fn passed(&self) -> bool {
        self.finished() && self.outcomes.iter().all(|o| o.left_after_s.is_some())
    }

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

fn away_from_wall(d: &Driver) -> f32 {
    crate::engine::track::climb_surface(d, d.pos()).map_or(0.0, |(toward, _)| (-toward.y).atan2(-toward.x))
}
