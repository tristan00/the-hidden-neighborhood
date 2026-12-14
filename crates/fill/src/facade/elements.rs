//! Facade elements on one run of wall: steps up to a door whose floor stands over the ground
//! outside it, the fascia sign over a shop front (its text the business the map holds), a gutter
//! along each level eave with a downpipe at its end, and dormers over stated roof storeys. Each is
//! placed on the wall it hangs from (its point on the wall line in plan, out from it) and marked
//! filled.

use super::spec::{hex, Spec, Window};
use super::walls::{add, mul, Run};
use super::FILLED_BY;
use map::layers::{Element, Opening};
use map::schema::{Building, Pt};

fn element(kind: &str, p: Pt, dir: Pt, z: f64, size: [f64; 3]) -> Element {
    Element { kind: kind.into(), p, dir, z, size, filled_by: FILLED_BY.into(), ..Default::default() }
}

/// steps from the ground at a door up to its floor: risers no higher than the table's, a landing
/// at the top as deep as the door is wide (at least the table's landing); none under one riser
pub fn steps(spec: &Spec, p: Pt, out: Pt, width: f64, rise: f64) -> Option<Element> {
    let st = &spec.steps;
    if rise < st.riser {
        return None;
    }
    let risers = (rise / st.riser).ceil();
    let landing = width.max(st.landing);
    let mut e = element("steps", p, out, 0.0, [width, landing + (risers - 1.0) * st.tread, rise]);
    e.attrs.insert("risers".into(), format!("{risers}"));
    e.attrs.insert("tread".into(), format!("{}", st.tread));
    Some(e)
}

/// the fascia sign over a shop front's glazed span (from s0 to s1 along the run) whose glass head
/// stands `head` over the ground
pub fn fascia(spec: &Spec, b: &Building, run: &Run, s0: f64, s1: f64, head: f64) -> Element {
    let sh = &spec.shopfront;
    let (p, _, out, _, _) = run.at((s0 + s1) / 2.0);
    let mut e = element("sign", p, out, head + sh.fascia_gap, [s1 - s0, sh.fascia_depth, sh.fascia]);
    e.attrs.insert("form".into(), "fascia".into());
    if let Some(name) = b.business.iter().map(|x| x.name.trim()).find(|n| !n.is_empty()) {
        // the name is observed (the business the map holds); the board it is on is filled
        e.text = name.to_string();
    }
    e
}

/// a gutter along each edge of an eave run, `eave` over the ground, reaching `overhang` out, and a
/// downpipe down the wall at the run's end
pub fn gutters(spec: &Spec, run: &Run, eave: f64, overhang: f64, out: &mut Vec<Element>) {
    let g = &spec.gutter;
    for &e in &run.edges {
        let (a, ax, l) = run.edge(e);
        let o = run.out(ax);
        let mid = add(add(a, mul(ax, l / 2.0)), mul(o, overhang));
        let mut el = element("gutter", mid, o, eave - g.size, [l, g.size, g.size]);
        el.attrs.insert("form".into(), "half_round".into());
        out.push(el);
    }
    let (end, ax, o, _, _) = run.at(run.len());
    let p = add(add(end, mul(ax, -g.pipe)), mul(o, g.pipe / 2.0));
    out.push(element("downpipe", p, o, 0.0, [g.pipe, g.pipe, eave]));
}

/// dormers along an eave run over stated roof storeys, one per bay of the storeys' window row:
/// the row's window in cheeks, standing at the eave line and reaching back into the roof until
/// the roof (rising `pitch` metres a metre) meets its cap
pub fn dormers(spec: &Spec, run: &Run, win: &Window, eave: f64, pitch: f64, frame: &str, out: &mut Vec<Element>) {
    let d = &spec.dormer;
    let len = run.len();
    let n = (len / win.bay).floor();
    let width = win.width + 2.0 * d.cheek;
    if n < 1.0 || pitch <= 0.0 || width >= len / n {
        return;
    }
    let height = win.height + d.cap;
    for q in 0..n as usize {
        let (p, _, o, _, _) = run.at((q as f64 + 0.5) * len / n);
        let mut e = element("dormer", p, o, eave, [width, height / pitch, height]);
        e.attrs.insert("window".into(), format!("{}x{}", win.width, win.height));
        e.attrs.insert("panes".into(), format!("{}x{}", win.panes[0], win.panes[1]));
        e.attrs.insert("frame_colour".into(), hex(spec.frame[frame]));
        out.push(e);
    }
}

/// at a door opening: a vestibule standing out from a large shop's or hall's entrance, bollards
/// and dock bumpers either side of a loading door
pub fn at_door(spec: &Spec, b: &Building, p: Pt, out: Pt, o: &Opening, ground_area: f64) -> Vec<Element> {
    let mut els = vec![];
    let kind = o.attrs.get("door").map(String::as_str).unwrap_or("");
    let v = &spec.vestibule;
    if v.classes.contains(&b.class) && ground_area >= v.area && o.kind == "door" {
        let width = o.width + 2.0 * spec.pier;
        els.push(element("vestibule", p, out, o.sill, [width, v.depth, o.height + spec.storey.head_room]));
    }
    let ind = &spec.industrial;
    if kind == ind.door.kind {
        let across = [-out[1], out[0]];
        for side in [-1.0, 1.0] {
            let [w, d, h] = ind.bumper;
            let edge = add(p, mul(across, side * (o.width / 2.0 + w / 2.0)));
            els.push(element("dock_bumper", edge, out, o.sill - h, [w, d, h]));
            let [dia, high] = ind.bollard;
            let post = add(p, mul(across, side * (o.width / 2.0 + w + dia)));
            let mut b = element("bollard", add(post, mul(out, dia)), out, 0.0, [dia, dia, high]);
            b.colour = ind.bollard_colour.to_vec();
            els.push(b);
        }
    }
    els
}

/// an element of a kind filled at a measured share, at an anchor point on a wall
pub fn shared(kind: &str, p: Pt, out: Pt, z: f64, size: [f64; 3]) -> Element {
    element(kind, p, out, z, size)
}
