//! Water rings around a swimming body: one at entry, another every interval while it swims, each
//! spreading at the speed of short surface waves and fading over its life. The renderer draws them
//! as rings on the water at the body's place.

use crate::defs::motion;

#[derive(Clone, Debug, PartialEq)]
pub struct Ring {
    /// metres
    pub radius: f64,
    /// 1 when new, 0 when gone
    pub strength: f64,
}

/// the rings at `now` (s) of a body that went into the water at `entered` (s) and is still in
pub fn rings(entered: f64, now: f64) -> Vec<Ring> {
    let d = &motion().splash;
    let mut out = vec![];
    let since = now - entered;
    if since < 0.0 {
        return out;
    }
    let newest = (since / d.every).floor();
    let mut k = newest;
    while k >= 0.0 {
        let age = since - k * d.every;
        if age > d.life {
            break;
        }
        out.push(Ring { radius: d.start + d.speed * age, strength: 1.0 - age / d.life });
        k -= 1.0;
    }
    out
}
