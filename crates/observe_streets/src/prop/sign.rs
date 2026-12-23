use super::{at, Def as PropDef};
use map::area::ObservedProp;
use map::claims::matches;
use map::gx::{self, P};
use observe::world::World;
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
pub struct Def {
    catalogue: BTreeMap<String, String>,
    shapes: BTreeMap<String, Vec<String>>,
    code: BTreeMap<String, BTreeMap<String, String>>,
    face: BTreeMap<String, BTreeMap<String, String>>,
    kind: BTreeMap<String, String>,
    speed_attr: String,
    units: BTreeMap<String, String>,
    name_reach: f64,
}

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

fn speed(v: &str, d: &Def) -> Option<(String, String)> {
    let n: String = v.trim().chars().take_while(|c| c.is_ascii_digit()).collect();
    if n.is_empty() {
        return None;
    }
    let rest = v.trim()[n.len()..].trim().to_lowercase();
    let unit = d.units.iter().find(|(_, pat)| !rest.is_empty() && matches(Some(&rest), pat)).map(|(u, _)| u.clone()).unwrap_or_default();
    Some((n, unit))
}

pub fn run(w: &mut World, d: &Def, _pd: &PropDef, props: &mut [ObservedProp]) {
    let mut coded = 0;
    let mut named = 0;
    let streets: Vec<(Vec<P>, &map::area::ObservedStreet)> = w.area.streets.iter().filter(|s| !s.context).map(|s| (s.line.iter().map(|p| P { x: p[0], y: p[1] }).collect(), s)).collect();
    let nearest = |p: P, r: f64, ok: &dyn Fn(&map::area::ObservedStreet) -> bool| streets.iter().filter(|(l, s)| ok(s) && gx::line_dist(p, l) <= r).min_by(|a, b| gx::line_dist(p, &a.0).total_cmp(&gx::line_dist(p, &b.0))).map(|(l, s)| (l.clone(), *s));
    for o in props.iter_mut() {
        let p = at(o);
        let Some(code) = o.attrs.get("code").cloned() else { continue };
        let (table, sys, core, legend) = parse(&code, d);
        let m = meaning(&table, &core, d);
        if let Some(k) = m.as_ref().and_then(|m| d.kind.get(m)) {
            o.kind = k.clone();
        }
        if o.yaw.is_none()
            && matches!(
                o.kind.as_str(),
                "sign" | "stop_sign" | "yield_sign" | "speed_limit_sign" | "no_entry_sign" | "one_way_sign" | "street_name_sign" | "parking_sign" | "school_sign" | "crossing_sign" | "warning_sign"
            )
        {
            if let Some((l, _)) = nearest(p, _pd.face_reach, &|s| !s.bridge && s.lanes.unwrap_or(0) > 0 && s.line.len() >= 2) {
                let (_, _, seg) = gx::line_closest(p, &l);
                let a = l[seg];
                let b = l[(seg + 1).min(l.len() - 1)];
                let u = gx::norm(gx::sub(b, a));
                if gx::len(u) > 0.0 {
                    o.yaw = Some(u.x.atan2(u.y));
                }
            }
        }
        let m = m.unwrap_or_else(|| "sign".into());
        o.attrs.insert("meaning".into(), m.clone());
        if !sys.is_empty() {
            o.attrs.insert("system".into(), sys.clone());
            if let Some(f) = d.face.get(&sys).and_then(|f| f.get(&m).or_else(|| f.get("sign"))) {
                o.attrs.insert("face".into(), f.clone());
            }
            coded += 1;
        }
        if m == "speed_limit" {
            if let Some((n, unit)) = speed(&legend, d).or_else(|| o.attrs.get(&d.speed_attr).and_then(|v| speed(v, d))) {
                o.text = Some(n);
                if !unit.is_empty() {
                    o.attrs.insert("unit".into(), unit);
                }
            }
        } else if !legend.is_empty() && o.text.is_none() {
            o.text = Some(legend);
        }
        if m == "street_name" {
            let said = o.text.as_deref().unwrap_or("").to_lowercase();
            if !said.is_empty() {
                if let Some((_, s)) = nearest(p, d.name_reach, &|s| s.name.as_deref().is_some_and(|nm| !nm.is_empty() && nm.to_lowercase().starts_with(&said))) {
                    o.text = s.name.clone();
                    named += 1;
                }
            }
        }
    }
    w.ledger.observe("signs whose code names its system", coded);
    w.ledger.observe("street-name plates reading the road their legend names", named);
}
