//! Street fixtures a trained model marks on the imagery (the yard model's point bands: SRC147,
//! STR206; observe::marks::points): each band's peaks are fixtures of the band's kind, marked
//! inferred; one within `reach` of a mapped fixture of the kind is that fixture. Read only where the
//! model ran (sources/yard_model.json); else a gap.

use map::gx;
use map::schema::Prop;
use observe::world::World;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Marked {
    pub raster: String,
    /// prop kind -> the model's band
    pub classes: Vec<(String, String)>,
    pub threshold: f64,
    /// one fixture per this distance at most (m)
    pub spacing: f64,
    /// a mapped fixture of the kind this close is the one the model marks (m)
    pub reach: f64,
}

pub fn run(w: &mut World, d: &Marked, props: &mut Vec<Prop>) {
    let mut found: Vec<Prop> = vec![];
    for (kind, band) in &d.classes {
        let ps = match observe::marks::points(w, &d.raster, band, d.threshold, d.spacing) {
            Ok(ps) => ps,
            Err(why) => {
                w.ledger.gap("street fixtures from imagery", why);
                return;
            }
        };
        for p in ps {
            if props.iter().any(|o| &o.kind == kind && gx::dist(super::at(o), p) < d.reach) {
                continue;
            }
            found.push(Prop { kind: kind.clone(), p: gx::round_pt(p), yaw: 0.0, height: 0.0, text: String::new(), source: d.raster.clone(), inferred: true, attrs: Default::default(), filled_by: String::new() });
        }
    }
    w.ledger.infer("street fixtures the yard model marks where none is mapped", found.len());
    props.extend(found);
}
