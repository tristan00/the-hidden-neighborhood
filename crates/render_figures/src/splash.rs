use crate::defs::motion;

#[derive(Clone, Debug, PartialEq)]
pub struct Ring {
    pub radius: f64,
    pub strength: f64,
}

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
