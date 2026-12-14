//! Signs: each sign's code is kept with its code system, read from the code's own prefix (its
//! catalogue) or, for a bare code, its shape (`defs/signs.toml`); the code's meaning gives the
//! prop's kind and the system the face it is drawn with. A sign whose system nothing states takes
//! the one most of this place's signs follow (inferred). A speed sign's legend is its code's
//! bracketed number, else its own maxspeed, else its road's (inferred), with a unit only where the
//! value states one; a street-name plate reads the named road beside it. A stop or give-way sign
//! stating the direction it serves stands on the kerb of the side traffic keeps to, before the node.

use super::{at, bearing, Def as PropDef};
use map::claims::matches;
use map::gx::{self, P};
use map::schema::Prop;
use observe::world::World;
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    catalogue: BTreeMap<String, String>,
    shapes: BTreeMap<String, Vec<String>>,
    /// catalogue (or system, or "words") -> meaning -> code patterns
    code: BTreeMap<String, BTreeMap<String, String>>,
    face: BTreeMap<String, BTreeMap<String, String>>,
    kind: BTreeMap<String, String>,
    speed_attr: String,
    road_reach: f64,
    units: BTreeMap<String, String>,
    name_reach: f64,
    approach: String,
    before: f64,
}

/// a bare code's shape: `A` a capital letter, `9` a run of digits, others as written, from the start
fn shaped(code: &str, shape: &str) -> bool {
    let c: Vec<char> = code.chars().collect();
    let mut i = 0;
    for s in shape.chars() {
        match s {
            'A' if c.get(i).is_some_and(|x| x.is_ascii_uppercase()) => i += 1,
            '9' if c.get(i).is_some_and(|x| x.is_ascii_digit()) => {
                while c.get(i).is_some_and(|x| x.is_ascii_digit()) {
                    i += 1;
                }
            }
            x if c.get(i) == Some(&x) => i += 1,
            _ => return false,
        }
    }
    true
}

/// (table, system, core code, legend) of a sign code: its first sign, prefix and bracketed legend
fn parse<'a>(code: &'a str, d: &Def) -> (String, String, String, String) {
    let first = code.split([',', ';']).next().unwrap_or("").trim();
    let (core, legend) = match first.split_once('[') {
        Some((a, b)) => (a, b.trim_end_matches(']')),
        None => (first, ""),
    };
    if let Some((pre, rest)) = core.split_once(':') {
        if let Some(sys) = d.catalogue.get(pre) {
            return (pre.to_string(), sys.clone(), rest.to_string(), legend.to_string());
        }
    }
    for (sys, shapes) in &d.shapes {
        if shapes.iter().any(|s| shaped(core, s)) {
            return (sys.clone(), sys.clone(), core.to_string(), legend.to_string());
        }
    }
    ("words".into(), String::new(), core.to_string(), legend.to_string())
}

fn meaning(table: &str, core: &str, d: &Def) -> Option<String> {
    d.code.get(table)?.iter().find(|(_, pat)| matches(Some(core), pat)).map(|(m, _)| m.clone())
}

/// the leading number of a value and the unit it states
fn speed(v: &str, d: &Def) -> Option<(String, String)> {
    let n: String = v.trim().chars().take_while(|c| c.is_ascii_digit()).collect();
    if n.is_empty() {
        return None;
    }
    let rest = v.trim()[n.len()..].trim().to_lowercase();
    let unit = d.units.iter().find(|(_, pat)| !rest.is_empty() && matches(Some(&rest), pat)).map(|(u, _)| u.clone()).unwrap_or_default();
    Some((n, unit))
}

pub fn run(w: &mut World, d: &Def, pd: &PropDef, props: &mut [Prop]) {
    let mut systems: BTreeMap<String, usize> = BTreeMap::new();
    let mut unknown: Vec<usize> = vec![];
    let (mut coded, mut legend_road, mut named, mut named_nearest, mut placed) = (0, 0, 0, 0, 0);
    let streets: Vec<(Vec<P>, &map::schema::Street)> = w.map.streets.iter().filter(|s| !s.context).map(|s| (s.line.iter().map(|p| P { x: p[0], y: p[1] }).collect(), s)).collect();
    let nearest = |p: P, r: f64, ok: &dyn Fn(&map::schema::Street) -> bool| streets.iter().filter(|(l, s)| ok(s) && gx::line_dist(p, l) <= r).min_by(|a, b| gx::line_dist(p, &a.0).total_cmp(&gx::line_dist(p, &b.0))).map(|(l, s)| (l.clone(), *s));
    for (i, o) in props.iter_mut().enumerate() {
        let Some(code) = o.attrs.get("code").cloned() else { continue };
        let (table, sys, core, legend) = parse(&code, d);
        let m = meaning(&table, &core, d);
        if let Some(k) = m.as_ref().and_then(|m| d.kind.get(m)) {
            o.kind = k.clone();
        }
        let m = m.unwrap_or_else(|| "sign".into());
        o.attrs.insert("meaning".into(), m.clone());
        if sys.is_empty() {
            unknown.push(i);
        } else {
            *systems.entry(sys.clone()).or_default() += 1;
            o.attrs.insert("system".into(), sys.clone());
            if let Some(f) = d.face.get(&sys).and_then(|f| f.get(&m).or_else(|| f.get("sign"))) {
                o.attrs.insert("face".into(), f.clone());
            }
            coded += 1;
        }
        let p = at(o);
        if m == "speed_limit" {
            let own = speed(&legend, d).or_else(|| o.attrs.get(&d.speed_attr).and_then(|v| speed(v, d)));
            let got = own.clone().or_else(|| nearest(p, d.road_reach, &|s| s.attrs.contains_key(&d.speed_attr)).and_then(|(_, s)| speed(&s.attrs[&d.speed_attr], d)));
            if let Some((n, unit)) = got {
                o.text = n;
                if !unit.is_empty() {
                    o.attrs.insert("unit".into(), unit);
                }
                if own.is_none() {
                    o.attrs.insert("legend_from".into(), "street".into());
                    legend_road += 1;
                }
            }
        } else if !legend.is_empty() && o.text.is_empty() {
            o.text = legend.clone();
        }
        if m == "street_name" {
            let said = o.text.to_lowercase();
            match nearest(p, d.name_reach, &|s| !s.name.is_empty() && !said.is_empty() && s.name.to_lowercase().starts_with(&said)) {
                Some((_, s)) => {
                    o.text = s.name.clone();
                    named += 1;
                }
                None => {
                    if let Some((_, s)) = nearest(p, d.name_reach, &|s| !s.name.is_empty()) {
                        o.text = s.name.clone();
                        o.attrs.insert("text_from".into(), "nearest_road".into());
                        named_nearest += 1;
                    }
                }
            }
        }
        // a sign serving one direction stands on the kerb of the side traffic keeps to
        let side = &w.map.meta.driving_side;
        let dir = o.attrs.get("direction").cloned().unwrap_or_default();
        if matches(Some(&m), &d.approach) && !side.is_empty() && (dir == "forward" || dir == "backward") {
            if let Some((l, s)) = nearest(p, pd.face_reach, &|s| s.lanes > 0) {
                let (q, along, _) = gx::line_closest(p, &l);
                let (_, t) = gx::along(&l, along);
                let mv = if dir == "forward" { t } else { gx::mul(t, -1.0) };
                // the kerb on the traffic's right (right-hand traffic) or left
                let right = side == "right";
                let n = if right { gx::mul(gx::perp(mv), -1.0) } else { gx::perp(mv) };
                let hw = if (dir == "forward") == right { s.half[1] } else { s.half[0] };
                let np = gx::add(gx::sub(q, gx::mul(mv, d.before)), gx::mul(n, hw + pd.setback));
                o.p = gx::round_pt(np);
                o.yaw = bearing(np, gx::sub(np, mv));
                o.inferred = true;
                placed += 1;
            }
        }
    }
    // a sign of no stated system takes the one most of this place's signs follow
    if let Some((sys, _)) = systems.iter().max_by_key(|x| x.1) {
        for &i in &unknown {
            let o = &mut props[i];
            let m = o.attrs.get("meaning").cloned().unwrap_or_default();
            o.attrs.insert("system".into(), sys.clone());
            o.attrs.insert("system_from".into(), "place".into());
            if let Some(f) = d.face.get(sys).and_then(|f| f.get(&m).or_else(|| f.get("sign"))) {
                o.attrs.insert("face".into(), f.clone());
            }
        }
        w.ledger.infer(&format!("signs of no stated code system given this place's usual one ({sys})"), unknown.len());
    } else if !unknown.is_empty() {
        w.ledger.gap("sign faces", format!("{} signs state no code system and no sign here states one", unknown.len()));
    }
    w.ledger.observe("signs whose code names its system", coded);
    w.ledger.infer("speed signs showing their road's maxspeed (the sign states none)", legend_road);
    w.ledger.observe("street-name plates reading the road their legend names", named);
    w.ledger.infer("street-name plates reading the nearest named road", named_nearest);
    w.ledger.infer("stop and give-way signs set on the kerb of the side traffic keeps to", placed);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn def() -> Def {
        map::defs::init(&map::defs::test_root());
        map::defs::load("signs").unwrap()
    }

    #[test]
    fn code_system_from_prefix_never_country() {
        let d = def();
        let (table, sys, core, legend) = parse("DE:274[50]", &d);
        assert_eq!((table.as_str(), sys.as_str(), core.as_str(), legend.as_str()), ("DE", "vienna", "274", "50"));
        let (table, sys, ..) = parse("US:R1-1", &d);
        assert_eq!((table.as_str(), sys.as_str()), ("US", "mutcd"));
        // a bare MUTCD-shaped code is read by its shape
        let (_, sys, core, _) = parse("R2-1", &d);
        assert_eq!((sys.as_str(), core.as_str()), ("mutcd", "R2-1"));
        // words have no system
        let (table, sys, ..) = parse("stop", &d);
        assert_eq!((table.as_str(), sys.as_str()), ("words", ""));
    }

    #[test]
    fn shapes_and_speeds() {
        let d = def();
        assert!(shaped("R2-1", "A9-9"));
        assert!(!shaped("274", "A9-9"));
        assert_eq!(speed("30 mph", &d).map(|x| x.0), Some("30".to_string()));
        assert_eq!(speed("50", &d), Some(("50".to_string(), String::new())));
        assert_eq!(speed("none", &d), None);
    }
}
