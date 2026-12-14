//! The waste-collection days a city publishes by zone (SRC99): each lot takes the days of the zone
//! its interior point lies in, as stated facts (waste_days, recycling_days: the source's text, e.g.
//! "Mon, Thu"). The game's plan reads them.

use geo::{Contains, InteriorPoint};
use observe::world::World;

/// the claims' kind and the attributes carried onto the lots as facts of the same name
const KIND: &str = "waste_zone";
const DAYS: &[&str] = &["waste_days", "recycling_days"];

pub fn attach(w: &mut World) {
    let zones: Vec<_> = w.facts.get(KIND).iter().filter_map(|c| Some((c.area()?.clone(), DAYS.iter().filter_map(|k| Some((k.to_string(), c.s(k)?.to_string()))).collect::<Vec<_>>()))).collect();
    if zones.is_empty() {
        return;
    }
    let mut n = 0;
    for l in &mut w.lots {
        let Some(p) = l.poly.interior_point() else { continue };
        if let Some((_, days)) = zones.iter().find(|(a, _)| a.contains(&p)) {
            l.rec.facts.extend(days.iter().cloned());
            n += 1;
        }
    }
    w.ledger.observe("lots given a waste-collection zone's days", n);
}
