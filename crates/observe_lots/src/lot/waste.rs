use geo::{Contains, InteriorPoint};
use observe::world::World;

const KINDS: &[&str] = &["waste_zone", "waste_collection"];
const DAYS: &[(&str, &str)] = &[
    ("waste_days", "waste_days"),
    ("refuse_days", "waste_days"),
    ("recycling_days", "recycling_days"),
];

pub fn attach(w: &mut World) {
    let zones: Vec<_> = KINDS
        .iter()
        .flat_map(|k| w.facts.get(k).iter())
        .filter_map(|c| {
            let days: Vec<_> = DAYS
                .iter()
                .filter_map(|&(src, dst)| Some((dst.to_string(), c.s(src)?.to_string())))
                .collect();
            Some((c.area()?.clone(), days))
        })
        .collect();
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
