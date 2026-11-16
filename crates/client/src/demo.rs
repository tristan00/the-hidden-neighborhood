//! `--demo`: a scripted walk instead of keyboard input, for smoke tests and replay checks.

use sim::Gait;

/// (seconds, x, y, gait): up the footpath to the main road, west past the houses, then a loop back.
const LEG: &[(f32, i16, i16, Option<Gait>)] = &[
    (7.0, 0, 1000, Some(Gait::Run)),
    (9.0, -1000, 0, Some(Gait::Run)),
    (3.0, 0, 0, None),
    (6.0, -700, 700, Some(Gait::Walk)),
    (6.0, 1000, 0, Some(Gait::Sneak)),
    (4.0, 0, -1000, Some(Gait::Walk)),
    (10.0, 1000, 0, Some(Gait::Run)),
    (4.0, 0, -1000, Some(Gait::Run)),
];

pub fn script(t: f32) -> Option<(i16, i16, Gait)> {
    let total: f32 = LEG.iter().map(|l| l.0).sum();
    let mut t = t % total;
    for &(d, x, y, g) in LEG {
        if t < d {
            return g.map(|g| (x, y, g));
        }
        t -= d;
    }
    None
}
