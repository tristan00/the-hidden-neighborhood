use super::scene::{at, pt, pts, Scene};
use super::{Check, Def};
use map::claims::matches;
use map::gx;
use geo::{Distance, Euclidean};
use serde::Deserialize;
use std::collections::BTreeSet;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SignsDef {
    pub name_signs: String,
    pub junction_signs: String,
    pub junction_reach: f64,
    pub signals: String,
    pub facing_signs: String,
}

pub(crate) fn checks(s: &Scene, d: &Def) -> Vec<Check> {
    vec![names(s, d), junctions(s, d), signals(s, d), facing(s, d)]
}

fn to_street(s: &Scene, i: usize, p: map::gx::P) -> f64 {
    Euclidean.distance(&geo::Point(p), &s.strips[i])
}

fn names(s: &Scene, d: &Def) -> Check {
    let g = &d.signs;
    let mut k = Check::new("street-name signs name a street there", format!("hard: the sign's text is not the name of a street within {} m", g.junction_reach));
    for p in s.map.props.iter().filter(|p| matches(Some(&p.kind), &g.name_signs) && s.inside(pt(p.p))) {
        k.tested += 1;
        let q = pt(p.p);
        let ok = !p.text.is_empty()
            && p.text
                .split('|')
                .all(|name| !name.is_empty() && s.map.streets.iter().enumerate().any(|(i, t)| t.name.eq_ignore_ascii_case(name) && to_street(s, i, q) <= g.junction_reach));
        if !ok {
            k.failed.push(format!("{} at {} says '{}'", p.kind, at(q), p.text));
        }
    }
    k
}

fn streets_near(s: &Scene, p: map::gx::P, r: f64) -> BTreeSet<String> {
    s.map.streets.iter().enumerate().filter(|(i, t)| !t.bridge && t.lanes > 0 && to_street(s, *i, p) <= r).map(|(_, t)| if t.name.is_empty() { format!("#{}", t.id) } else { t.name.clone() }).collect()
}

fn junctions(s: &Scene, d: &Def) -> Check {
    let g = &d.signs;
    let mut k = Check::new("stop and give-way signs stand at a junction", format!("hard (inferred) / soft (observed): fewer than two streets' carriageways within {} m", g.junction_reach));
    for p in s.map.props.iter().filter(|p| matches(Some(&p.kind), &g.junction_signs) && s.inside(pt(p.p))) {
        k.tested += 1;
        let near = streets_near(s, pt(p.p), g.junction_reach);
        if near.len() < 2 {
            let txt = format!("{} ({}) at {} near {}", p.kind, p.source, at(pt(p.p)), if near.is_empty() { "no street".into() } else { near.into_iter().collect::<Vec<_>>().join(", ") });
            if p.inferred || !p.filled_by.is_empty() { k.failed.push(txt) } else { k.flagged.push(txt) }
        }
    }
    k
}

fn signals(s: &Scene, d: &Def) -> Check {
    let (c, g) = (&d.common, &d.signs);
    let mut k = Check::new("traffic signals beside a carriageway", format!("hard (inferred) / soft (observed): more than {} m outside every street's property line", c.touch));
    for p in s.map.props.iter().filter(|p| matches(Some(&p.kind), &g.signals) && s.inside(pt(p.p))) {
        k.tested += 1;
        let off = Euclidean.distance(&geo::Point(pt(p.p)), &s.outer);
        if off > c.touch {
            let txt = format!("{} ({}) at {} is {:.1} m from any street", p.kind, p.source, at(pt(p.p)), off);
            if p.inferred || !p.filled_by.is_empty() { k.failed.push(txt) } else { k.flagged.push(txt) }
        }
    }
    k
}

fn facing(s: &Scene, d: &Def) -> Check {
    let g = &d.signs;
    let mut k = Check::new("regulatory signs face along the road", "hard: the sign's face turned more than half a right angle from the nearest carriageway's direction".into());
    let lim = (map::units::DEG_RIGHT * 0.5).to_radians().cos();
    for p in s.map.props.iter().filter(|p| matches(Some(&p.kind), &g.facing_signs) && s.inside(pt(p.p))) {
        let q = pt(p.p);
        let dists: Vec<(f64, &map::schema::Street)> = s.map.streets.iter().enumerate().filter(|(_, t)| !t.bridge && !t.context && t.lanes > 0).map(|(i, t)| (to_street(s, i, q), t)).collect();
        let Some(&(min_d, near_t)) = dists.iter().min_by(|a, b| a.0.total_cmp(&b.0)) else { continue };
        k.tested += 1;
        let f = map::gx::P { x: p.yaw.sin(), y: p.yaw.cos() };
        let best_cos = dists
            .iter()
            .filter(|(dd, _)| *dd <= min_d + d.common.touch)
            .map(|(_, t)| {
                let l = pts(&t.line);
                let (_, _, seg) = gx::line_closest(q, &l);
                let u = gx::norm(gx::sub(l[(seg + 1).min(l.len() - 1)], l[seg]));
                gx::dot(f, u).abs()
            })
            .fold(0.0f64, f64::max);
        if best_cos < lim {
            k.failed.push(format!("{} ({}) at {} faces {:.0} deg off street {} {}", p.kind, p.source, at(q), best_cos.acos().to_degrees(), near_t.id, near_t.name));
        }
    }
    k
}
