use super::spec::{hex, Spec, Window};
use super::walls::{add, mul, Run};
use super::FILLED_BY;
use map::layers::{Element, Opening};
use map::schema::{Building, Pt};

fn element(kind: &str, p: Pt, dir: Pt, z: f64, size: [f64; 3]) -> Element {
    Element { kind: kind.into(), p, dir, z, size, filled_by: FILLED_BY.into(), ..Default::default() }
}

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

pub fn fascia(spec: &Spec, b: &Building, run: &Run, s0: f64, s1: f64, head: f64) -> Element {
    let sh = &spec.shopfront;
    let (p, _, out, _, _) = run.at((s0 + s1) / 2.0);
    let mut e = element("sign", p, out, head + sh.fascia_gap, [s1 - s0, sh.fascia_depth, sh.fascia]);
    e.attrs.insert("form".into(), "fascia".into());
    let biz = b.business.iter().find(|x| !x.name.trim().is_empty());
    if let Some(x) = biz {
        e.text = x.name.trim().to_string();
    }
    let stated = biz.and_then(|x| x.attrs.get("colour")).and_then(|c| map::colour::parse(c));
    let board = match stated {
        Some(c) => {
            let grey = (c.iter().map(|v| *v as f64).sum::<f64>() / c.len() as f64).round();
            c.map(|v| (v as f64 + (grey - v as f64) * sh.sign_mute).round() as u8)
        }
        None if !sh.sign_palette.is_empty() => {
            let name = biz.map_or("", |x| x.name.trim());
            e.attrs.insert("colour_from".into(), FILLED_BY.into());
            sh.sign_palette[map::colour::pick(name, sh.sign_palette.len())]
        }
        None => return e,
    };
    e.colour = board.to_vec();
    let (white, black) = ([u8::MAX; 3], [u8::MIN; 3]);
    let ink = if map::colour::contrast(board, white) >= map::colour::contrast(board, black) { white } else { black };
    e.attrs.insert("ink".into(), format!("{},{},{}", ink[0], ink[1], ink[2]));
    e
}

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

#[allow(clippy::too_many_arguments)]
pub fn dormers(spec: &Spec, run: &Run, rings: &[Vec<Pt>], win: &Window, eave: f64, pitch: f64, rise: f64, hipped: bool, frame: &str, out: &mut Vec<Element>) {
    let d = &spec.dormer;
    let height = win.height + d.cap;
    let width = win.width + 2.0 * d.cheek;
    if pitch <= 0.0 || height > rise {
        return;
    }
    let depth = height / pitch;
    let margin = if hipped { depth } else { spec.pier };
    let span = run.len() - 2.0 * margin;
    let n = (span / win.bay).floor();
    if n < 1.0 || width >= span / n {
        return;
    }
    for q in 0..n as usize {
        let (p, _, o, _, _) = run.at(margin + (q as f64 + 0.5) * span / n);
        let back = add(p, mul(o, -depth));
        if !super::walls::inside(rings, back) {
            continue;
        }
        let mut e = element("dormer", back, o, eave, [width, depth, height]);
        e.attrs.insert("window".into(), format!("{}x{}", win.width, win.height));
        e.attrs.insert("panes".into(), format!("{}x{}", win.panes[0], win.panes[1]));
        e.attrs.insert("frame_colour".into(), hex(spec.frame[frame]));
        out.push(e);
    }
}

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

pub fn shared(kind: &str, p: Pt, out: Pt, z: f64, size: [f64; 3]) -> Element {
    element(kind, p, out, z, size)
}
