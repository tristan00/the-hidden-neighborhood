use super::spec::{hex, Spec, Window};
use super::walls::{add, mul, Run};
use super::FILLED_BY;
use map::layers::{Element, Opening};
use map::schema::{Building, Pt};

fn element(kind: &str, p: Pt, dir: Pt, z: f64, size: [f64; 3]) -> Element {
    Element { kind: kind.into(), p, dir, z, size, filled_by: FILLED_BY.into(), ..Default::default() }
}

pub fn steps(spec: &Spec, p: Pt, out: Pt, width: f64, z_top: f64, rise: f64, max_depth: f64) -> Option<Element> {
    let st = &spec.steps;
    if rise < st.riser || rise > 0.90 || max_depth < 0.55 {
        return None;
    }
    let risers = (rise / st.riser).ceil().min(4.0);
    if max_depth < 1.25 && risers > 3.0 {
        return None;
    }
    let max_landing = (max_depth - (risers - 1.0) * st.tread).max(0.45);
    let landing = width.max(st.landing).min(max_landing);
    let depth = (landing + (risers - 1.0) * st.tread).min(max_depth);
    let h = rise.min(risers * st.riser);
    let mut e = element("steps", p, out, z_top - h, [width, depth, h]);
    e.attrs.insert("risers".into(), format!("{risers}"));
    e.attrs.insert("tread".into(), format!("{}", st.tread));
    Some(e)
}

pub fn fascia(spec: &Spec, b: &Building, run: &Run, s0: f64, s1: f64, head: f64, show_text: bool, bay_idx: usize) -> Element {
    let sh = &spec.shopfront;
    let margin = 0.20f64.min(run.len() * 0.1);
    let a = s0.clamp(margin, (run.len() - margin).max(margin));
    let c = s1.clamp(a, (run.len() - margin).max(a));
    let (p, _, out, _, _) = run.at((a + c) / 2.0);
    let mut e = element("sign", p, out, head + sh.fascia_gap, [(c - a).max(0.4), sh.fascia_depth, sh.fascia]);
    e.attrs.insert("form".into(), "fascia".into());
    let distance = |q: Option<Pt>| q.map_or(f64::INFINITY, |q| (q[0] - p[0]).hypot(q[1] - p[1]));
    let biz = b.business.iter().filter(|x| !x.name.trim().is_empty()).min_by(|a, b| distance(a.p).total_cmp(&distance(b.p)));
    if show_text {
        if let Some(x) = biz {
            e.text = x.name.trim().to_string();
        }
    }
    let stated = biz.and_then(|x| x.attrs.get("colour")).and_then(|c| map::colour::parse(c));
    let board = match stated {
        Some(c) if show_text => {
            let grey = (c.iter().map(|v| *v as f64).sum::<f64>() / c.len() as f64).round();
            c.map(|v| (v as f64 + (grey - v as f64) * sh.sign_mute).round() as u8)
        }
        _ if !sh.sign_palette.is_empty() => {
            let key = if show_text {
                biz.map_or("", |x| x.name.trim()).to_string()
            } else {
                format!("{}:{bay_idx}", b.id)
            };
            e.attrs.insert("colour_from".into(), FILLED_BY.into());
            sh.sign_palette[map::colour::pick(&key, sh.sign_palette.len())]
        }
        _ => return e,
    };
    e.colour = board.to_vec();
    let (white, black) = ([u8::MAX; 3], [u8::MIN; 3]);
    let ink = if map::colour::contrast(board, white) >= map::colour::contrast(board, black) { white } else { black };
    e.attrs.insert("ink".into(), format!("{},{},{}", ink[0], ink[1], ink[2]));
    e
}

pub fn downpipe_material(b: &Building) -> &'static str {
    if b.year.is_some_and(|y| y < 1965) || b.wall_material == "stone" || matches!(b.kind.as_str(), "church" | "cathedral" | "chapel" | "historic") {
        "cast_iron"
    } else {
        "pvc"
    }
}

pub fn gutters(spec: &Spec, b: &Building, run: &Run, eave: f64, overhang: f64, out: &mut Vec<Element>) {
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
    let mut dp = element("downpipe", p, o, 0.0, [g.pipe, g.pipe, eave]);
    dp.attrs.insert("material".into(), downpipe_material(b).into());
    out.push(dp);
}

#[allow(clippy::too_many_arguments)]
pub fn dormers(spec: &Spec, run: &Run, rings: &[Vec<Pt>], win: &Window, eave: f64, pitch: f64, rise: f64, hipped: bool, frame: &str, out: &mut Vec<Element>) {
    let d = &spec.dormer;
    let height = (win.height + d.cap).min(rise * 0.85);
    let width = win.width + 2.0 * d.cheek;
    if pitch <= 0.05 || height < 0.65 || rise <= 0.0 {
        return;
    }
    let hw = width * 0.5;
    let depth = height / pitch;
    let margin = if hipped { depth + 0.35 } else { spec.pier.max(0.35) };
    let span = run.len() - 2.0 * margin;
    let n = (span / win.bay).floor();
    if n < 1.0 || width >= span / n {
        return;
    }
    let min_edge_dist = |pt: Pt, skip_edge: usize| -> f64 {
        rings
            .iter()
            .enumerate()
            .flat_map(|(ri, r)| {
                let open = super::walls::open(r);
                let rn = open.len();
                (0..rn).filter(move |&ei| !(ri == run.ring && ei == skip_edge)).map(move |ei| {
                    let (q, _) = super::walls::closest(pt, open[ei], open[(ei + 1) % rn]);
                    super::walls::len(super::walls::sub(q, pt))
                })
            })
            .fold(f64::INFINITY, f64::min)
    };
    for q in 0..n as usize {
        let s = margin + (q as f64 + 0.5) * span / n;
        let (p, ax, o, edge, along) = run.at(s);
        let edge_len = run.edge(edge).2;
        if along < hw + 0.25 || along > edge_len - hw - 0.25 {
            continue;
        }
        let mut min_span = f64::INFINITY;
        for lat in [-hw, 0.0, hw] {
            let start = add(add(p, mul(ax, lat)), mul(o, -0.05));
            if !super::walls::inside(rings, start) {
                min_span = 0.0;
                break;
            }
            if let Some(hit) = super::walls::ray(rings, start, add(start, mul(o, -200.0)), &|_, _| true) {
                min_span = min_span.min(hit + 0.05);
            }
        }
        if !min_span.is_finite() {
            continue;
        }
        let max_inward = 0.5 * min_span - 0.25;
        let d_use = depth.min(max_inward);
        let h_use = (d_use * pitch).min(height);
        if d_use < 0.45 || h_use < 0.65 {
            continue;
        }
        let back = add(p, mul(o, -d_use));
        let mid = add(p, mul(o, -d_use * 0.5));
        let corners_ok = [-hw, 0.0, hw].into_iter().all(|lat| {
            let b_pt = add(back, mul(ax, lat));
            let m_pt = add(mid, mul(ax, lat));
            super::walls::inside(rings, b_pt)
                && super::walls::inside(rings, m_pt)
                && (!hipped || min_edge_dist(b_pt, edge) >= d_use * 0.95)
        });
        if !corners_ok {
            continue;
        }
        let mut e = element("dormer", back, o, eave, [width, d_use, h_use]);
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
        els.push(element("vestibule", p, out, o.sill, [width, v.depth.min(0.85), o.height + spec.storey.head_room]));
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
