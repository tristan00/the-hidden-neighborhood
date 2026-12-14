//! The test course (EVL-100): every kind's body on an empty synthetic frame (no place, no geography),
//! checked for what its traits and physics give: the gaps it slips through, the surfaces it climbs,
//! the drops it lands from unhurt, how much it carries, its gaits and clearances, and what a body
//! step costs. Course values in `defs/sim/replay.toml` [course].

use super::def;
use crate::body::solids::Solids;
use crate::body::{self, Body, Intent, Mode};
use crate::mind::traits::{kinds, Traits};
use anyhow::Result;
use map::schema::Map;
use std::time::Instant;

pub fn run(lines: &mut Vec<String>) -> Result<bool> {
    let c = &def().course;
    let solids = Solids::from_map(&Map::default(), &Default::default(), &[], body::def());
    let dt = 1.0 / crate::clock::def().ticks_per_s;
    let grips: std::collections::BTreeSet<&String> = body::def().grip.wall_material.values().chain(body::def().grip.barrier_form.values()).collect();
    let mut ok = true;
    for kind in kinds() {
        let t = Traits::of(&kind, if kind == crate::mind::traits::PERSON { c.person_age } else { c.age }, 1.0)?;
        // drops: from each height onto flat ground, the hurt the landing gives
        let mut hurts = vec![];
        for h in &c.drops {
            let mut b = Body::new(t.clone(), [0.0, 0.0], *h);
            b.mode = Mode::Air;
            b.peak = *h;
            let mut hurt = 0.0;
            for _ in 0..c.max_ticks {
                for e in body::step(&mut b, &Intent::default(), &solids, dt) {
                    if let body::Event::Landed { hurt: x, .. } = e {
                        hurt = x;
                    }
                }
                if b.mode != Mode::Air {
                    break;
                }
            }
            hurts.push(hurt);
        }
        // a higher drop never hurts less
        ok &= hurts.windows(2).all(|w| w[1] >= w[0]);
        let gaps: Vec<String> = c.gaps.iter().map(|g| format!("{g}:{}", if t.squeeze >= *g { "through" } else { "no" })).collect();
        let climbs: Vec<&str> = grips.iter().filter(|g| t.can_grip(g)).map(|g| g.as_str()).collect();
        let carry = crate::act::def().cargo.get(&kind).copied().unwrap_or(crate::act::def().cargo["default"]);
        // clearances: the belly over the ground (hip less the body's half depth) and legs inside the body's height
        let belly = t.hip - (t.height - t.hip) * 0.5;
        ok &= t.hip > 0.0 && t.hip <= t.height && t.walk < t.run;
        lines.push(format!(
            "{kind}: {:.1} kg, {:.2} m tall; walk {:.1} run {:.1} m/s; safe drop {:.1} m, hurt at {:?} m: {:?}; gaps {}; climbs {:?}; carries {carry}; belly {:.2} m",
            t.mass, t.height, t.walk, t.run, t.safe_drop, c.drops, hurts.iter().map(|h| map::units::round_dp(*h, 2)).collect::<Vec<_>>(), gaps.join(" "), climbs, belly
        ));
    }
    // the cost of a body step on the course: a walk across it
    let t = Traits::of(crate::mind::traits::PERSON, c.person_age, 1.0)?;
    let mut b = Body::new(t, [0.0, 0.0], 0.0);
    let it = Intent { dir: [1.0, 0.0], ..Intent::default() };
    let t0 = Instant::now();
    for _ in 0..c.max_ticks {
        body::step(&mut b, &it, &solids, dt);
    }
    let ms_per_s = map::units::decimal_scale(3);
    lines.push(format!("a body step costs {:.4} ms on the course", t0.elapsed().as_secs_f64() * ms_per_s / c.max_ticks as f64));
    Ok(ok)
}
