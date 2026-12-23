use crate::check::{Check, Fault};
use crate::common::{self, line, Cited, Near};
use crate::Ctx;
use anyhow::Result;
use geo::Contains;
use map::defs;
use map::gx::{self, P};
use map::layers::{Link, Network, Node};
use map::schema::{Map, Prop, Underpass, Wire};
use serde::Deserialize;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap};

const GUTTER_M: f64 = 0.16;
const FAR_M: f64 = 68.0;
const KERB_INSET_M: f64 = 0.12;
const MIN_COVER_M: f64 = 0.65;
const MIN_SLOPE: f64 = 0.008;
const MAX_TRUNK_SLOPE: f64 = 0.05;
const LATERAL_SLOPE: f64 = 0.025;
const LATERAL_R: f64 = 0.15;
const CURB_CHAMBER_R: f64 = 0.44;
const GRATE_CHAMBER_R: f64 = 0.36;
const CURB_APERTURE_W: f64 = 0.85;
const CURB_APERTURE_H: f64 = 0.135;
const GRATE_APERTURE_W: f64 = 0.03;
const GRATE_APERTURE_H: f64 = 0.38;
const DRAINAGE_RATE: &str = "drainage";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    pole_kinds: Vec<String>,
    wire_kind: String,
    telecom_kind: String,
    drop_kind: String,
    wires_only_if_gap: Vec<String>,
    pole_reach: f64,
    min_spans: usize,
    default_span: f64,
    default_drop: f64,
    drop_classes: Vec<String>,
    inlet_kind: String,
    manhole_kind: String,
    drain_reach: f64,
    kerb_sample: f64,
    drain_classes: Vec<String>,
    manhole_spacing: Vec<Cited>,
}

pub fn run(c: &mut Ctx) -> Result<()> {
    let d: Def = defs::load("fill/network")?;
    overhead(c, &d);
    rail_catenary(c, &d);
    drains(c, &d)?;
    culverts(c);
    underpasses(c);
    Ok(())
}

fn prop(kind: &str, q: P, yaw: f64, h: f64, attrs: BTreeMap<String, String>) -> Prop {
    Prop {
        kind: kind.into(),
        p: common::pt(q),
        yaw,
        height: h,
        text: String::new(),
        source: "fill".into(),
        inferred: false,
        attrs,
        filled_by: "network".into(),
    }
}

fn ground_z(m: &Map, q: P) -> f64 {
    m.terrain.as_ref().map(|t| t.at([q.x, q.y])).unwrap_or(0.0)
}

fn in_bounds(m: &Map, q: P) -> bool {
    let h = m.meta.half_size;
    h <= 0.0 || (q.x.abs() <= h && q.y.abs() <= h)
}

fn unit_or(v: P, fallback: P) -> P {
    let l = (v.x * v.x + v.y * v.y).sqrt();
    if l.is_finite() && l > 1e-6 { P { x: v.x / l, y: v.y / l } } else { fallback }
}

fn seg_hits_building(check: &Check, a: P, b: P) -> bool {
    let n = (gx::dist(a, b) / 2.0).ceil().max(1.0) as usize;
    (1..n).any(|k| check.in_building(gx::lerp(a, b, k as f64 / n as f64), 0.1))
}

fn overhead(c: &mut Ctx, d: &Def) {
    let mut pole_idx = vec![];
    for (pi, o) in c.map.props.iter_mut().enumerate() {
        if d.pole_kinds.contains(&o.kind) {
            if o.height <= 0.0 {
                o.height = 9.6;
            }
            if o.kind == "utility_pole" && !o.attrs.contains_key("form") && pole_idx.len() % 4 == 1 {
                o.attrs.insert("form".into(), "transformer".into());
            }
            pole_idx.push(pi);
        }
    }
    let poles: Vec<(P, f64)> = pole_idx.iter().map(|&pi| (common::p(c.map.props[pi].p), c.map.props[pi].height)).collect();
    if poles.is_empty() {
        return;
    }
    let mut spans: Vec<f64> = c.map.wires.iter().filter(|w| w.filled_by.is_empty()).map(|w| gx::length(&line(&w.line))).collect();
    let n = spans.len();
    let span_defaults = [Cited { value: toml::Value::Float(d.default_span), source: "Overhead distribution span default".into(), coverage: vec![] }];
    let span = common::measured_or(c, "fill/network wires/span", spans.iter().copied().fold(None, |a: Option<f64>, x| Some(a.map_or(x, |a| a.max(x)))), n, d.min_spans, &span_defaults).unwrap_or(d.default_span);
    let drop_max = map::median(&mut spans).unwrap_or(d.default_drop);
    let m = &*c.map;
    let check = Check::new(m);
    let mut net = Network { kind: "power".into(), filled_by: "network".into(), ..Default::default() };
    for (q, h) in &poles {
        net.nodes.push(Node { kind: "pole".into(), p: common::pt(*q), z: *h, ..Default::default() });
    }
    let mut new_wires = vec![];
    let mut main_spans = 0usize;
    let mut telecom_spans = 0usize;
    if n < d.min_spans || (poles.len() >= 2 && n * 2 < poles.len()) || d.wires_only_if_gap.iter().all(|g| c.ledger.gaps.contains_key(g)) {
        let mut by: BTreeMap<(usize, usize), Vec<(f64, usize)>> = BTreeMap::new();
        for (i, (q, _)) in poles.iter().enumerate() {
            if let Some((si, _, _, side)) = common::nearest_street(m, *q) {
                let (_, along, _) = gx::line_closest(*q, &line(&m.streets[si].line));
                by.entry((si, side)).or_default().push((along, i));
            }
        }
        let mut linked: std::collections::BTreeSet<(usize, usize)> = Default::default();
        let mut deg = vec![0usize; poles.len()];
        let mut connect = |i: usize, j: usize, deg: &mut [usize]| {
            let key = if i < j { (i, j) } else { (j, i) };
            if i == j || linked.contains(&key) {
                return;
            }
            let (a, b) = (poles[i], poles[j]);
            let dist = gx::dist(a.0, b.0);
            if dist <= span && dist >= 4.0 && check.line_fault(&[a.0, b.0], 0.0, d.pole_reach).is_none_or(|f| f != Fault::Building) {
                linked.insert(key);
                deg[i] += 1;
                deg[j] += 1;
                let ha = (a.1 - 0.4).clamp(3.0, 25.0);
                let hb = (b.1 - 0.4).clamp(3.0, 25.0);
                let h_mid = 0.5 * (ha + hb);
                new_wires.push(Wire {
                    kind: d.wire_kind.clone(),
                    line: vec![common::pt(a.0), common::pt(b.0)],
                    height: h_mid,
                    heights: vec![ha, hb],
                    source: "fill".into(),
                    filled_by: "network".into(),
                });
                main_spans += 1;
                if ha >= 5.5 && hb >= 5.5 {
                    let ta = (ha - 1.55).max(3.5);
                    let tb = (hb - 1.55).max(3.5);
                    new_wires.push(Wire {
                        kind: d.telecom_kind.clone(),
                        line: vec![common::pt(a.0), common::pt(b.0)],
                        height: 0.5 * (ta + tb),
                        heights: vec![ta, tb],
                        source: "fill".into(),
                        filled_by: "network".into(),
                    });
                    telecom_spans += 1;
                }
                net.links.push(Link {
                    a: i,
                    b: j,
                    size: 0.03,
                    from_z: ground_z(m, a.0) + ha,
                    to_z: ground_z(m, b.0) + hb,
                    kind: d.wire_kind.clone(),
                });
            }
        };
        for v in by.values_mut() {
            v.sort_by(|a, b| a.0.total_cmp(&b.0));
            for w in v.windows(2) {
                connect(w[0].1, w[1].1, &mut deg);
            }
        }
        let mut pairs: Vec<(f64, usize, usize)> = vec![];
        for i in 0..poles.len() {
            for j in (i + 1)..poles.len() {
                let dist = gx::dist(poles[i].0, poles[j].0);
                if dist <= span && dist >= 4.0 {
                    pairs.push((dist, i, j));
                }
            }
        }
        pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (_, i, j) in pairs {
            if deg[i] < 2 && deg[j] < 2 {
                connect(i, j, &mut deg);
            }
        }
        for i in 0..poles.len() {
            if deg[i] == 0 {
                if let Some((j, _)) = (0..poles.len())
                    .filter(|&j| j != i)
                    .map(|j| (j, gx::dist(poles[i].0, poles[j].0)))
                    .filter(|(_, dist)| *dist <= span * 1.25 && *dist >= 4.0)
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                {
                    connect(i, j, &mut deg);
                }
            }
        }
    } else {
        c.ledger.observe("fill/network: wires not filled, the lidar looked for them", 1);
    }
    let mut wired = Near::new(d.pole_reach);
    let ends: Vec<P> = m
        .wires
        .iter()
        .chain(new_wires.iter())
        .filter(|w| w.kind != d.drop_kind)
        .flat_map(|w| [w.line.first(), w.line.last()])
        .flatten()
        .map(|q| common::p(*q))
        .collect();
    let mut wired_idx = vec![];
    for (i, (q, _)) in poles.iter().enumerate() {
        if ends.iter().any(|e| gx::dist(*e, *q) <= d.pole_reach) {
            wired.add(*q);
            wired_idx.push(i);
        }
    }
    let mut drops = 0usize;
    for b in m.buildings.iter().filter(|b| d.drop_classes.contains(&b.class)) {
        let r = common::outer(b);
        if r.len() < 4 || b.eave < 2.4 {
            continue;
        }
        let c0 = common::centroid(&r);
        let Some((k, wall)) = wired
            .within(c0, drop_max + gx::dist(c0, r[0]))
            .into_iter()
            .map(|k| (k, gx::line_closest(wired.pts[k], &r).0))
            .filter(|(k, w)| {
                let dd = gx::dist(wired.pts[*k], *w);
                dd >= 3.0 && dd <= drop_max
            })
            .min_by(|a, b| gx::dist(wired.pts[a.0], a.1).total_cmp(&gx::dist(wired.pts[b.0], b.1)))
        else {
            continue;
        };
        let pole = wired.pts[k];
        let towards = gx::norm(gx::sub(wall, pole));
        let short = gx::sub(wall, gx::mul(towards, crate::check::def().margin));
        if check.line_fault(&[pole, short], 0.0, d.pole_reach).is_some_and(|f| f == Fault::Building) {
            continue;
        }
        let pole_h = (poles[wired_idx[k]].1 - 0.8).clamp(3.2, 9.5);
        let eave_h = (b.eave - 0.35).clamp(2.8, 9.5);
        new_wires.push(Wire {
            kind: d.drop_kind.clone(),
            line: vec![common::pt(pole), common::pt(wall)],
            height: 0.5 * (pole_h + eave_h),
            heights: vec![pole_h, eave_h],
            source: "fill".into(),
            filled_by: "network".into(),
        });
        net.nodes.push(Node { kind: "service".into(), p: common::pt(wall), z: eave_h, ..Default::default() });
        net.links.push(Link {
            a: wired_idx[k],
            b: net.nodes.len() - 1,
            size: 0.022,
            from_z: ground_z(m, pole) + pole_h,
            to_z: ground_z(m, wall) + eave_h,
            kind: d.drop_kind.clone(),
        });
        drops += 1;
    }
    c.ledger.infer("fill/network: power wires between consecutive poles", main_spans);
    c.ledger.infer("fill/network: telecom wires between consecutive poles", telecom_spans);
    c.ledger.infer("fill/network: service drops from a wired pole", drops);
    crate::signals::record_provenance(
        c.ledger,
        "network",
        "overhead_wires",
        if n >= d.min_spans { crate::signals::Tier::SiteObservedDist } else { crate::signals::Tier::GlobalDefault },
        main_spans + telecom_spans + drops,
    );
    c.map.wires.extend(new_wires);
    if !net.links.is_empty() {
        c.map.networks.push(net);
    }
}

fn rail_electrification(c: &Ctx, ri: usize, r: &map::schema::Rail, pts: &[P]) -> Option<(bool, Option<f64>)> {
    if r.in_street || pts.len() < 2 {
        return None;
    }
    if let Some(area) = c.area {
        let matched = area.rails.get(ri).filter(|ar| ar.kind == r.kind).or_else(|| {
            let mid = gx::along(pts, gx::length(pts) * 0.5).0;
            area.rails.iter().find(|ar| {
                let al = line(&ar.line);
                !al.is_empty() && gx::line_dist(mid, &al) <= 3.0
            })
        });
        if let Some(ar) = matched {
            if ar.electrified == Some(false) {
                return None;
            }
            if ar.electrified == Some(true) || ar.voltage.is_some() {
                return Some((true, ar.voltage));
            }
        }
    }
    if matches!(r.kind.as_str(), "tram" | "light_rail") {
        return Some((false, None));
    }
    None
}

fn rail_catenary(c: &mut Ctx, d: &Def) {
    let wires_gapped = d.wires_only_if_gap.iter().any(|g| c.ledger.gaps.contains_key(g))
        || c.ledger.gaps.contains_key("contact lines");
    let existing_contact: Vec<Vec<P>> = c
        .map
        .wires
        .iter()
        .filter(|w| w.kind == "contact" && w.line.len() >= 2)
        .map(|w| line(&w.line))
        .collect();
    let all_rails: Vec<Vec<P>> = c.map.rails.iter().map(|r| line(&r.line)).collect();

    let mut elec_rails: Vec<(usize, Vec<P>, f64, bool, Option<f64>)> = vec![];
    for (ri, r) in c.map.rails.iter().enumerate() {
        let pts = &all_rails[ri];
        let Some((obs_elec, voltage)) = rail_electrification(c, ri, r, pts) else {
            continue;
        };
        let len = gx::length(pts);
        if len < 4.0 {
            continue;
        }
        let mid = gx::along(pts, len * 0.5).0;
        let has_contact = existing_contact.iter().any(|cl| gx::line_dist(mid, cl) <= 3.5);
        if !wires_gapped && has_contact {
            continue;
        }
        elec_rails.push((ri, pts.clone(), len, obs_elec, voltage));
    }
    if elec_rails.is_empty() {
        return;
    }

    let check = Check::new(c.map);
    let mut existing_masts: Vec<(P, P)> = c
        .map
        .props
        .iter()
        .filter(|o| o.kind == "catenary_mast")
        .map(|o| (common::p(o.p), P { x: o.yaw.sin(), y: o.yaw.cos() }))
        .collect();
    let mut new_wires = vec![];
    let mut new_props = vec![];
    let mut obs_masts = 0usize;
    let mut inferred_masts = 0usize;

    let rail_clear = |q: P| -> bool { all_rails.iter().all(|rl| rl.len() < 2 || gx::line_dist(q, rl) >= 1.35) };
    let mast_clear = |q: P, u_track: P, placed: &[(P, P)]| -> bool {
        if !in_bounds(c.map, q) || check.in_building(q, 0.35) || check.on_carriageway(q, 0.35) || !rail_clear(q) {
            return false;
        }
        !placed.iter().any(|&(pp, p_in)| {
            let d_m = gx::dist(pp, q);
            if d_m < 2.2 {
                return true;
            }
            if d_m < 22.0 {
                let dv = gx::sub(q, pp);
                let along = gx::dot(dv, u_track).abs();
                let same_side = gx::dot(p_in, gx::perp(u_track)).abs() > 0.25 && gx::dot(dv, p_in) < 1.5;
                return along < 20.0 && same_side;
            }
            false
        })
    };

    for idx in 0..elec_rails.len() {
        let (ri, ref pts, len, obs_elec, voltage) = elec_rails[idx];
        let r = &c.map.rails[ri];
        let mid = gx::along(pts, len * 0.5).0;
        let has_contact = existing_contact.iter().any(|cl| gx::line_dist(mid, cl) <= 3.5);
        if !has_contact {
            new_wires.push(Wire {
                kind: "contact".into(),
                line: r.line.clone(),
                height: 5.5,
                heights: vec![5.5; r.line.len()],
                source: "fill".into(),
                filled_by: "network".into(),
            });
        }
        let pitch = if len >= 45.0 {
            (len / (len / 50.0).round().max(1.0)).clamp(45.0, 55.0)
        } else {
            len
        };
        let mast_off = (r.gauge.max(1.0) * 0.5 + 1.05).clamp(1.65, 2.15);
        let mut stations: Vec<f64> = vec![];
        if len < 14.0 {
            stations.push(len * 0.5);
        } else {
            let mut s = (pitch * 0.5).min(len * 0.5);
            while s <= len - 4.0 {
                stations.push(s);
                s += pitch;
            }
        }
        for s in stations {
            let (q, u) = gx::along(pts, s);
            let n_left = gx::perp(u);
            let twin = elec_rails.iter().enumerate().find(|&(oidx, (_, opts, _, _, _))| {
                if oidx == idx {
                    return false;
                }
                let (oq, _, oseg) = gx::line_closest(q, opts);
                let dist = gx::dist(q, oq);
                if !(2.2..=6.8).contains(&dist) {
                    return false;
                }
                let ou = unit_or(gx::sub(opts[(oseg + 1).min(opts.len() - 1)], opts[oseg]), u);
                gx::dot(u, ou).abs() >= 0.85
            });
            let mut placed_here = false;
            if let Some((_, (_, opts, _, _, ovolt))) = twin {
                let (oq, _, _) = gx::line_closest(q, opts);
                let to_other = unit_or(gx::sub(oq, q), n_left);
                let p_a = gx::sub(q, gx::mul(to_other, mast_off));
                let p_b = gx::add(oq, gx::mul(to_other, mast_off));
                let mut add_mast = |pos: P, inward: P, v_opt: Option<f64>, form: &str| {
                    if mast_clear(pos, u, &existing_masts) {
                        let mut attrs = BTreeMap::new();
                        attrs.insert("form".into(), form.into());
                        if let Some(v) = v_opt {
                            attrs.insert("voltage".into(), format!("{v:.0}"));
                        }
                        existing_masts.push((pos, inward));
                        new_props.push(prop("catenary_mast", pos, common::yaw(inward), 6.2, attrs));
                        if obs_elec {
                            obs_masts += 1;
                        } else {
                            inferred_masts += 1;
                        }
                        true
                    } else {
                        false
                    }
                };
                let ok_a = add_mast(p_a, to_other, voltage, "portal");
                let ok_b = add_mast(p_b, gx::mul(to_other, -1.0), *ovolt, "portal");
                placed_here = ok_a || ok_b;
            }
            if !placed_here {
                for sign in [1.0, -1.0] {
                    let outward = gx::mul(n_left, sign);
                    let pos = gx::add(q, gx::mul(outward, mast_off));
                    let inward = gx::mul(outward, -1.0);
                    if mast_clear(pos, u, &existing_masts) {
                        let mut attrs = BTreeMap::new();
                        attrs.insert("form".into(), "single".into());
                        if let Some(v) = voltage {
                            attrs.insert("voltage".into(), format!("{v:.0}"));
                        }
                        existing_masts.push((pos, inward));
                        new_props.push(prop("catenary_mast", pos, common::yaw(inward), 6.2, attrs));
                        if obs_elec {
                            obs_masts += 1;
                        } else {
                            inferred_masts += 1;
                        }
                        break;
                    }
                }
            }
        }
    }

    if !new_wires.is_empty() {
        c.ledger.infer("fill/network: contact wires along electrified rail lines", new_wires.len());
        crate::signals::record_provenance(
            c.ledger,
            "network",
            "rail_contact_wires",
            if elec_rails.iter().any(|x| x.3) {
                crate::signals::Tier::SiteObservedDist
            } else {
                crate::signals::Tier::FabricPrior
            },
            new_wires.len(),
        );
        c.map.wires.extend(new_wires);
    }
    if !new_props.is_empty() {
        c.ledger.infer("fill/network: catenary masts and portals along electrified rail", new_props.len());
        crate::signals::record_provenance(c.ledger, "network", "catenary_masts", crate::signals::Tier::SiteObservedDist, obs_masts);
        crate::signals::record_provenance(c.ledger, "network", "catenary_masts", crate::signals::Tier::FabricPrior, inferred_masts);
        c.map.props.extend(new_props);
    }
}

fn trunk_radius(inlets: usize) -> f64 {
    match inlets {
        0..=2 => 0.19,
        3..=4 => 0.225,
        5..=8 => 0.30,
        9..=14 => 0.375,
        15..=24 => 0.45,
        _ => 0.55,
    }
}

struct KerbRun {
    line: Vec<P>,
    out: Vec<P>,
    kerb_m: f64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum InletKind {
    Curb,
    Grate,
}

impl InletKind {
    fn as_str(self) -> &'static str {
        match self {
            InletKind::Curb => "curb_inlet",
            InletKind::Grate => "grate_inlet",
        }
    }
}

struct InletSeed {
    pos: P,
    facing: P,
    kind: InletKind,
    recorded: bool,
}

impl InletSeed {
    fn chamber_pos(&self) -> P {
        match self.kind {
            InletKind::Curb => gx::sub(self.pos, gx::mul(self.facing, KERB_INSET_M + CURB_CHAMBER_R)),
            InletKind::Grate => self.pos,
        }
    }
}

struct DrainEnv {
    check: Check,
    intersections: Vec<(P, f64)>,
    crossings: Vec<P>,
    driveways: Vec<Vec<P>>,
    water_rings: Vec<(Vec<P>, Option<f64>)>,
    res_lots: Vec<Vec<P>>,
}

impl DrainEnv {
    fn new(m: &Map) -> Self {
        let check = Check::new(m);
        let intersections = crate::anchor::street::junctions(m)
            .into_iter()
            .map(|(v, arms)| {
                let mut hs: Vec<f64> = arms.iter().map(|a| m.streets[a.0].half[0].max(m.streets[a.0].half[1])).collect();
                hs.sort_by(f64::total_cmp);
                let w = match hs.len() {
                    0 => 3.5,
                    1 => hs[0] * 2.0,
                    n => hs[n - 1] + hs[n - 2],
                };
                (v, w + 2.2)
            })
            .collect();
        let crossings = m
            .markings
            .iter()
            .filter(|mk| mk.kind.contains("cross") && !mk.line.is_empty())
            .map(|mk| {
                let l = line(&mk.line);
                gx::along(&l, gx::length(&l) * 0.5).0
            })
            .collect();
        let driveways = m
            .surfaces
            .iter()
            .filter(|s| s.kind == "driveway")
            .flat_map(|s| s.rings.iter().map(|r| line(r)))
            .filter(|r| r.len() >= 4)
            .collect();
        let mut water_rings: Vec<(Vec<P>, Option<f64>)> = m
            .water
            .iter()
            .flat_map(|w| w.rings.iter().map(|r| (line(r), Some(w.level))))
            .filter(|(r, _)| r.len() >= 4)
            .collect();
        for s in m.surfaces.iter().filter(|s| matches!(s.kind.as_str(), "water" | "wetland")) {
            for r in &s.rings {
                let rl = line(r);
                if rl.len() >= 4 {
                    water_rings.push((rl, None));
                }
            }
        }
        let res_lots = m
            .lots
            .iter()
            .filter(|l| l.house.is_some() || l.land_use == "residential")
            .filter_map(|l| l.rings.first().map(|r| line(r)))
            .filter(|r| r.len() >= 4)
            .collect();
        DrainEnv { check, intersections, crossings, driveways, water_rings, res_lots }
    }

    fn in_water(&self, q: P) -> bool {
        self.water_rings.iter().any(|(r, _)| common::inside(q, r))
    }

    fn near_water(&self, q: P, dist: f64) -> bool {
        self.water_rings.iter().any(|(r, _)| common::inside(q, r) || gx::line_dist(q, r) < dist)
    }

    fn on_driveway(&self, q: P, pad: f64) -> bool {
        self.driveways.iter().any(|r| common::inside(q, r) || gx::line_dist(q, r) < pad)
    }

    fn on_res_lot(&self, q: P) -> bool {
        self.res_lots.iter().any(|r| common::inside(q, r))
    }

    fn clear_inlet(&self, m: &Map, p: P, facing: P) -> bool {
        let outer = gx::add(p, gx::mul(facing, 0.45));
        let inner = gx::sub(p, gx::mul(facing, 1.05));
        let other_deep = m.streets.iter().filter(|s| !s.bridge && !s.context && s.line.len() >= 2).any(|s| {
            let l = line(&s.line);
            let (q, _, seg) = gx::line_closest(p, &l);
            let a = l[seg];
            let b = l[(seg + 1).min(l.len() - 1)];
            let side = if gx::cross(gx::sub(b, a), gx::sub(p, a)) > 0.0 { 0 } else { 1 };
            s.half[side] > 0.8 && gx::dist(p, q) < (s.half[side] - 0.55).max(0.0)
        });
        let in_front_door = m.buildings.iter().flat_map(|b| b.doors.iter()).any(|dr| {
            let dp = common::p(dr.p);
            let du = unit_or(common::p(dr.dir), P { x: 0.0, y: 1.0 });
            let v = gx::sub(p, dp);
            let out = gx::dot(v, du);
            let side = gx::cross(du, v).abs();
            out > -0.2 && out <= 1.75 && side <= dr.width * 0.5 + 0.45
        });
        in_bounds(m, p)
            && in_bounds(m, outer)
            && in_bounds(m, inner)
            && !other_deep
            && !in_front_door
            && !self.check.in_building(p, 0.2)
            && !matches!(self.check.fault(p, 0.45), Some(Fault::Door | Fault::Building))
            && !self.intersections.iter().any(|&(ip, r)| gx::dist(ip, p) < r)
            && !self.crossings.iter().any(|&cp| gx::dist(cp, p) < 2.4)
            && !self.on_driveway(p, 0.7)
            && !self.on_driveway(outer, 0.2)
            && !self.in_water(p)
    }
}

fn kerb_runs(m: &Map, d: &Def) -> Vec<KerbRun> {
    let mut out = vec![];
    let step = d.kerb_sample.clamp(0.5, 2.0);
    for st in m.streets.iter().filter(|s| !s.bridge && !s.context && s.line.len() >= 2 && d.drain_classes.contains(&s.class)) {
        let l = line(&st.line);
        let total = gx::length(&l);
        if total < 4.0 {
            continue;
        }
        let n = (total / step).floor().max(1.0) as usize;
        for side in [0usize, 1usize] {
            if st.half[side] <= 0.5 {
                continue;
            }
            let curbed = st.sidewalk[side] > 0.0 || st.verge[side] > 0.0;
            let km = if curbed { m.meta.curb_height.max(0.12) } else { 0.0 };
            if km <= 0.0 {
                continue;
            }
            let mut pts = Vec::with_capacity(n + 1);
            let mut outs = Vec::with_capacity(n + 1);
            let off = (st.half[side] - GUTTER_M).max(0.2);
            for k in 0..=n {
                let (q, u) = gx::along(&l, (k as f64 * step).min(total));
                let n0 = gx::perp(u);
                let o = if side == 0 { n0 } else { gx::mul(n0, -1.0) };
                pts.push(gx::add(q, gx::mul(o, off)));
                outs.push(o);
            }
            out.push(KerbRun { line: pts, out: outs, kerb_m: km });
        }
    }
    out
}

fn drain_spacing(c: &Ctx, d: &Def) -> (f64, f64, f64, f64) {
    let m = &*c.map;
    let mut slopes = vec![];
    for st in m.streets.iter().filter(|s| !s.bridge && !s.context && s.line.len() >= 2 && d.drain_classes.contains(&s.class)) {
        let l = line(&st.line);
        for seg in l.windows(2) {
            let len = gx::dist(seg[0], seg[1]);
            if len > 2.0 {
                slopes.push((ground_z(m, seg[1]) - ground_z(m, seg[0])).abs() / len);
            }
        }
    }
    let med_slope = map::median(&mut slopes).unwrap_or(0.01);
    let precip = m.season.as_ref().and_then(|s| s.precip_mm).unwrap_or(850.0).clamp(250.0, 2200.0);
    let frost_months = m.season.as_ref().map(|s| s.freezing_months.len()).unwrap_or(0);
    let frost_m = (frost_months as f64 * 0.06).min(0.45);
    let hydro = (48.0 * (850.0 / precip).sqrt() / (1.0 + 3.0 * med_slope.min(0.15))).clamp(22.0, 60.0);
    let gap = m
        .meta
        .rates
        .get(DRAINAGE_RATE)
        .filter(|(r, _)| r.is_finite() && *r > 0.0)
        .map(|(per_km, _)| (2000.0 / *per_km).clamp(16.0, 80.0))
        .unwrap_or(hydro);
    let mh_cap = common::cited(c, &d.manhole_spacing).and_then(|x| common::num(&x.value)).unwrap_or(56.0).min(56.0);
    let mh_gap = (gap * 1.2).clamp(24.0, mh_cap);
    let sump = (0.30 + 0.15 * ((precip - 400.0) / 1400.0).clamp(0.0, 1.0)).clamp(0.30, 0.45);
    (gap, mh_gap, frost_m, sump)
}

fn collect_inlets(m: &Map, d: &Def, env: &DrainEnv, gap: f64) -> Vec<InletSeed> {
    let known = m.meta.known.contains_key(&d.inlet_kind);
    let kerbs = kerb_runs(m, d);
    let mut seeds: Vec<InletSeed> = vec![];
    for o in m.props.iter().filter(|o| o.kind == d.inlet_kind || o.kind == "drain") {
        let op = common::p(o.p);
        if !in_bounds(m, op) {
            continue;
        }
        let nearest_kerb = kerbs
            .iter()
            .flat_map(|k| {
                k.line
                    .iter()
                    .zip(&k.out)
                    .filter(|(&p, _)| in_bounds(m, p))
                    .map(move |(&p, &o)| (gx::dist(p, op), p, gx::mul(o, -1.0), k.kerb_m))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((_, kp, raw_facing, km)) = nearest_kerb.filter(|x| x.0 < d.drain_reach) {
            let facing = unit_or(raw_facing, P { x: 0.0, y: 1.0 });
            let inner = gx::sub(kp, gx::mul(facing, 0.72));
            let kind = if km >= 0.06 && in_bounds(m, inner) && !env.check.in_building(inner, 0.2) {
                InletKind::Curb
            } else {
                InletKind::Grate
            };
            seeds.push(InletSeed { pos: kp, facing, kind, recorded: true });
        } else {
            let dir = common::nearest_street(m, op)
                .map(|(si, _, _, _)| {
                    let sl = line(&m.streets[si].line);
                    let (_, _, k) = gx::line_closest(op, &sl);
                    unit_or(gx::sub(sl[(k + 1).min(sl.len() - 1)], sl[k]), P { x: 1.0, y: 0.0 })
                })
                .unwrap_or(P { x: 1.0, y: 0.0 });
            seeds.push(InletSeed { pos: op, facing: dir, kind: InletKind::Grate, recorded: true });
        }
    }
    if known {
        return seeds;
    }
    let min_sep = gap * 0.42;
    let mut placed_idx = 0usize;
    let mut try_add = |seeds: &mut Vec<InletSeed>, p: P, out: P, kerb_m: f64| {
        let facing = unit_or(gx::mul(out, -1.0), P { x: 0.0, y: 1.0 });
        if !env.clear_inlet(m, p, facing) {
            return;
        }
        if seeds.iter().any(|s| {
            let dist = gx::dist(s.pos, p);
            dist < 3.0 || (gx::dot(s.facing, facing) > 0.35 && dist < min_sep)
        }) {
            return;
        }
        let inner = gx::sub(p, gx::mul(facing, 0.72));
        let can_curb = kerb_m >= 0.06 && !env.check.in_building(inner, 0.25);
        let kind = if can_curb && placed_idx % 4 != 3 { InletKind::Curb } else { InletKind::Grate };
        placed_idx += 1;
        seeds.push(InletSeed { pos: p, facing, kind, recorded: false });
    };
    let step_m = d.kerb_sample.clamp(0.5, 2.0);
    let step_idx = (gap / step_m).round().max(6.0) as usize;
    for k in &kerbs {
        if k.line.len() < 4 {
            continue;
        }
        let zs: Vec<f64> = k.line.iter().map(|&p| ground_z(m, p)).collect();
        let win = (3.0 / step_m).round().max(2.0) as usize;
        let far = (10.0 / step_m).round().max(4.0) as usize;
        let mut spots: Vec<usize> = (win..zs.len().saturating_sub(win))
            .filter(|&i| {
                (i - win..=i + win).all(|j| zs[j] >= zs[i])
                    && zs[i.saturating_sub(far)].min(zs[(i + far).min(zs.len() - 1)]) > zs[i] + 0.025
            })
            .collect();
        for &cp in &env.crossings {
            if let Some((ci, dist)) = k.line.iter().enumerate().map(|(i, p)| (i, gx::dist(*p, cp))).min_by(|a, b| a.1.total_cmp(&b.1)) {
                if dist < 6.0 {
                    let shift = (4.0 / step_m).round().max(2.0) as usize;
                    let prev = ci.saturating_sub(shift);
                    let next = (ci + shift).min(k.line.len() - 1);
                    spots.push(if zs[prev] >= zs[next] { prev } else { next });
                }
            }
        }
        spots.extend((0..zs.len()).skip((step_idx * 2 / 5).max(2)).step_by(step_idx));
        let search_r = (18.0 / step_m).ceil().max(6.0) as usize;
        for i in spots {
            let Some(j) = (0..search_r)
                .flat_map(|delta| [i + delta, i.saturating_sub(delta)])
                .find(|&j| j < k.line.len() && env.clear_inlet(m, k.line[j], unit_or(gx::mul(k.out[j], -1.0), P { x: 0.0, y: 1.0 })))
            else {
                continue;
            };
            try_add(&mut seeds, k.line[j], k.out[j], k.kerb_m);
        }
    }
    let edge_margin = if m.meta.half_size > 0.0 { m.meta.half_size - 4.0 } else { f64::INFINITY };
    for st in m.streets.iter().filter(|s| !s.bridge && !s.context && s.line.len() >= 2 && d.drain_classes.contains(&s.class)) {
        let l = line(&st.line);
        let total = gx::length(&l);
        let mut s = 8.0;
        while s < total - 8.0 {
            let (q, _) = gx::along(&l, s);
            let cur_s = s;
            s += 18.0;
            if q.x.abs() > edge_margin || q.y.abs() > edge_margin || seeds.iter().any(|i| gx::dist(i.pos, q) < FAR_M) {
                continue;
            }
            let spot = (0..24)
                .flat_map(|delta| [cur_s + delta as f64 * 2.0, cur_s - delta as f64 * 2.0])
                .filter(|pos_s| *pos_s >= 2.0 && *pos_s <= total - 2.0)
                .flat_map(|pos_s| {
                    let (pt0, u) = gx::along(&l, pos_s);
                    let n0 = gx::perp(u);
                    [0usize, 1usize].into_iter().filter_map(move |side| {
                        let o = if side == 0 { n0 } else { gx::mul(n0, -1.0) };
                        let curbed = st.sidewalk[side] > 0.0 || st.verge[side] > 0.0 || m.meta.curb_height > 0.0 || !m.curbs.is_empty();
                        let km = if curbed { m.meta.curb_height.max(0.12) } else { 0.0 };
                        (km > 0.0 && st.half[side] > 0.5).then(|| (gx::add(pt0, gx::mul(o, (st.half[side] - GUTTER_M).max(0.2))), o, km))
                    })
                })
                .find(|&(p, o, _)| env.clear_inlet(m, p, unit_or(gx::mul(o, -1.0), P { x: 0.0, y: 1.0 })));
            if let Some((p, o, km)) = spot {
                let facing = unit_or(gx::mul(o, -1.0), P { x: 0.0, y: 1.0 });
                let inner = gx::sub(p, gx::mul(facing, 0.72));
                let kind = if km >= 0.06 && !env.check.in_building(inner, 0.25) { InletKind::Curb } else { InletKind::Grate };
                seeds.push(InletSeed { pos: p, facing, kind, recorded: false });
            }
        }
    }
    seeds
}

fn collect_junctions(m: &Map, d: &Def, env: &DrainEnv, mh_gap: f64) -> (Vec<P>, Vec<(usize, usize)>) {
    let mut pts: Vec<P> = vec![];
    let mut edges: Vec<(usize, usize)> = vec![];
    let merge = |pts: &mut Vec<P>, q: P, r: f64| -> usize {
        if let Some(i) = pts.iter().position(|p| gx::dist(*p, q) < r) {
            i
        } else {
            pts.push(q);
            pts.len() - 1
        }
    };
    for st in m.streets.iter().filter(|s| !s.bridge && !s.context && s.line.len() >= 2 && d.drain_classes.contains(&s.class)) {
        let l = line(&st.line);
        let total = gx::length(&l);
        if total < 4.0 {
            continue;
        }
        let n = (total / mh_gap).ceil().max(1.0) as usize;
        let width = st.half[0] + st.half[1];
        let mut prev: Option<usize> = None;
        for k in 0..=n {
            let s = (total * k as f64 / n as f64).clamp(1.5, (total - 1.5).max(1.5));
            let (p0, u) = gx::along(&l, s);
            let q = gx::add(p0, gx::mul(gx::perp(u), width * 0.1));
            if !in_bounds(m, q) || env.check.in_building(q, 0.2) {
                prev = None;
                continue;
            }
            let idx = merge(&mut pts, q, 6.0);
            if let Some(pr) = prev.filter(|&pr| pr != idx && !seg_hits_building(&env.check, pts[pr], pts[idx])) {
                edges.push((pr, idx));
            }
            prev = Some(idx);
        }
    }
    for i in 0..pts.len() {
        for j in (i + 1)..pts.len() {
            let dist = gx::dist(pts[i], pts[j]);
            if dist > 1.0 && dist <= 14.0 && !edges.iter().any(|&(a, b)| (a == i && b == j) || (a == j && b == i)) && !seg_hits_building(&env.check, pts[i], pts[j]) {
                edges.push((i, j));
            }
        }
    }
    (pts, edges)
}

fn outfall_spot(m: &Map, env: &DrainEnv, sink: P, sink_z: f64) -> Option<(P, P, bool)> {
    let mut best: Option<(f64, P, P)> = None;
    for k in 0..16 {
        let a = k as f64 * std::f64::consts::TAU / 16.0;
        let dir = P { x: a.cos(), y: a.sin() };
        for dist in [8.0, 12.0, 16.0, 22.0] {
            let p = gx::add(sink, gx::mul(dir, dist));
            let apron_end = gx::add(p, gx::mul(dir, 2.0));
            if !in_bounds(m, p)
                || !in_bounds(m, apron_end)
                || env.check.in_building(p, 1.0)
                || env.check.in_building(apron_end, 0.6)
                || seg_hits_building(&env.check, sink, p)
                || env.check.on_carriageway(p, 0.5)
                || env.in_water(p)
                || env.in_water(apron_end)
            {
                continue;
            }
            let gz = ground_z(m, p);
            let az = ground_z(m, apron_end);
            let proj_inv = sink_z - MIN_SLOPE * dist;
            let cover = (gz - proj_inv).max(0.0);
            if cover > 2.2 {
                continue;
            }
            let bank_drop = (gz - az).clamp(-0.6, 2.0);
            let near_w = env.near_water(p, 6.0);
            let on_lawn = env.on_res_lot(p);
            if !near_w && (bank_drop < 0.75 || on_lawn) {
                continue;
            }
            let score = gz + cover * 1.4 - bank_drop * 2.6 - if near_w { 3.2 } else { 0.0 } + dist * 0.03;
            if best.is_none_or(|b| score < b.0) {
                best = Some((score, p, dir));
            }
        }
    }
    if let Some((_, p, d)) = best {
        return Some((p, d, false));
    }
    let h = m.meta.half_size;
    if h <= 3.0 {
        return None;
    }
    let lim = h - 1.5;
    let edges = [
        (sink.x + lim, P { x: -lim, y: sink.y }, P { x: -1.0, y: 0.0 }),
        (lim - sink.x, P { x: lim, y: sink.y }, P { x: 1.0, y: 0.0 }),
        (sink.y + lim, P { x: sink.x, y: -lim }, P { x: 0.0, y: -1.0 }),
        (lim - sink.y, P { x: sink.x, y: lim }, P { x: 0.0, y: 1.0 }),
    ];
    edges
        .into_iter()
        .filter(|&(d, p, _)| (1.5..=28.0).contains(&d) && in_bounds(m, p) && !env.check.in_building(p, 0.4) && !seg_hits_building(&env.check, sink, p))
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, p, dir)| (p, dir, true))
}

fn drains(c: &mut Ctx, d: &Def) -> Result<()> {
    let (gap, mh_gap, frost_m, sump_m) = drain_spacing(c, d);
    let m = &*c.map;
    let env = DrainEnv::new(m);
    let dated: Vec<i32> = m.buildings.iter().filter_map(|b| b.year).collect();
    let old_share = if dated.is_empty() { 0.0 } else { dated.iter().filter(|&&y| y < 1945).count() as f64 / dated.len() as f64 };
    let combined = old_share > 0.5 || m.meta.fabric.era_regime.as_deref() == Some("pre_1940");
    let min_cover = MIN_COVER_M + frost_m + if combined { 0.35 } else { 0.0 };
    let seeds = collect_inlets(m, d, &env, gap);
    let (mut j_pts, mut j_edges) = collect_junctions(m, d, &env, mh_gap);
    for s in &seeds {
        let near = j_pts.iter().any(|p| gx::dist(*p, s.pos) < gap.max(30.0));
        if !near {
            let center = gx::add(s.pos, gx::mul(s.facing, 2.4));
            let jp = if in_bounds(m, center) && !env.check.in_building(center, 0.3) { center } else { s.pos };
            let idx = j_pts.len();
            j_pts.push(jp);
            if let Some((oi, _)) = j_pts[..idx]
                .iter()
                .enumerate()
                .filter(|(_, p)| gx::dist(**p, jp) < gap * 1.4 && !seg_hits_building(&env.check, **p, jp))
                .min_by(|x, y| gx::dist(*x.1, jp).total_cmp(&gx::dist(*y.1, jp)))
            {
                j_edges.push((oi, idx));
            }
        }
    }
    let nj = j_pts.len();
    let mut net = Network { kind: "storm_drain".into(), filled_by: "network".into(), ..Default::default() };
    let mut added_props: Vec<Prop> = vec![];
    if nj > 0 && !seeds.is_empty() {
        let mut adj: Vec<Vec<(usize, f64)>> = vec![vec![]; nj];
        for &(u, v) in &j_edges {
            let dist = gx::dist(j_pts[u], j_pts[v]);
            if dist >= 0.5 {
                adj[u].push((v, dist));
                adj[v].push((u, dist));
            }
        }
        let j_surf: Vec<f64> = j_pts.iter().map(|&p| ground_z(m, p)).collect();
        let mut parent: Vec<Option<usize>> = vec![None; nj];
        let mut comp: Vec<Option<usize>> = vec![None; nj];
        let mut sinks: Vec<usize> = vec![];
        let mut orders: Vec<Vec<usize>> = vec![];
        let half = m.meta.half_size;
        for start in 0..nj {
            if comp[start].is_some() {
                continue;
            }
            let cid = sinks.len();
            let mut members = vec![];
            let mut stack = vec![start];
            comp[start] = Some(cid);
            while let Some(u) = stack.pop() {
                members.push(u);
                for &(v, _) in &adj[u] {
                    if comp[v].is_none() {
                        comp[v] = Some(cid);
                        stack.push(v);
                    }
                }
            }
            let sink = *members
                .iter()
                .min_by(|&&x, &&y| {
                    let score = |i: usize| {
                        let p = j_pts[i];
                        let near_w = env.near_water(p, 25.0);
                        let edge = half > 0.0 && ((half - p.x.abs()).min(half - p.y.abs()) < 16.0);
                        j_surf[i] - if near_w { 2.0 } else if edge { 0.8 } else { 0.0 }
                    };
                    score(x).total_cmp(&score(y)).then(x.cmp(&y))
                })
                .expect("component is non-empty");
            sinks.push(sink);
            let mut dist = vec![f64::INFINITY; nj];
            let mut order = vec![];
            let mut heap: BinaryHeap<Reverse<(i64, usize)>> = BinaryHeap::new();
            dist[sink] = 0.0;
            heap.push(Reverse((0, sink)));
            while let Some(Reverse((d_mm, u))) = heap.pop() {
                if d_mm as f64 * 1e-3 > dist[u] + 1e-2 {
                    continue;
                }
                order.push(u);
                for &(v, w) in &adj[u] {
                    let uphill = (j_surf[u] - j_surf[v]).max(0.0);
                    let nd = dist[u] + w + uphill * 35.0;
                    if nd < dist[v] {
                        dist[v] = nd;
                        parent[v] = Some(u);
                        heap.push(Reverse(((nd * 1000.0) as i64, v)));
                    }
                }
            }
            orders.push(order);
        }
        let mut inlet_j: Vec<Option<usize>> = Vec::with_capacity(seeds.len());
        let mut direct_inlets = vec![0usize; nj];
        for s in &seeds {
            let ch = s.chamber_pos();
            let cost = |j: usize| {
                let dist = gx::dist(j_pts[j], ch);
                let align = gx::dot(unit_or(gx::sub(j_pts[j], ch), s.facing), s.facing);
                dist + if align > 0.85 { 12.0 * (align - 0.85) / 0.15 } else { 0.0 }
            };
            let best = (0..nj)
                .filter(|&j| gx::dist(j_pts[j], ch) >= 1.1 && gx::dist(j_pts[j], s.pos) <= gap.max(45.0) && !seg_hits_building(&env.check, ch, j_pts[j]))
                .min_by(|&a, &b| cost(a).total_cmp(&cost(b)));
            inlet_j.push(best);
            if let Some(j) = best {
                direct_inlets[j] += 1;
            }
        }
        let mut contrib = direct_inlets;
        for order in &orders {
            for &u in order.iter().rev() {
                if let Some(p) = parent[u] {
                    contrib[p] += contrib[u];
                }
            }
        }
        let j_r: Vec<f64> = (0..nj).map(|j| trunk_radius(contrib[j])).collect();
        let mut j_inv: Vec<f64> = (0..nj).map(|j| j_surf[j] - min_cover - 2.0 * j_r[j]).collect();
        for order in &orders {
            for &u in order.iter().rev() {
                if let Some(p) = parent[u] {
                    let dist = gx::dist(j_pts[u], j_pts[p]);
                    let crown_step = (j_r[p] - j_r[u]).max(0.0) * 2.0;
                    j_inv[p] = j_inv[p].min(j_inv[u] - MIN_SLOPE * dist - crown_step);
                }
            }
        }
        let mut inlet_inv: Vec<f64> = vec![0.0; seeds.len()];
        for (si, s) in seeds.iter().enumerate() {
            let Some(j) = inlet_j[si] else { continue };
            let surf = ground_z(m, s.pos);
            let chamber = s.chamber_pos();
            let dist = gx::dist(chamber, j_pts[j]).max(0.5);
            let lat_max_inv = surf - min_cover - 2.0 * LATERAL_R;
            let mut iz = (j_inv[j] + LATERAL_SLOPE * dist).min(lat_max_inv);
            if iz < j_inv[j] + 0.04 {
                j_inv[j] = iz - 0.05;
                let mut cur = j;
                while let Some(p) = parent[cur] {
                    let dd = gx::dist(j_pts[cur], j_pts[p]);
                    let crown_step = (j_r[p] - j_r[cur]).max(0.0) * 2.0;
                    j_inv[p] = j_inv[p].min(j_inv[cur] - MIN_SLOPE * dd - crown_step);
                    cur = p;
                }
            }
            iz = iz.max(j_inv[j] + 0.04).min(lat_max_inv);
            inlet_inv[si] = iz;
        }
        let mut outfalls: Vec<Option<(P, P, bool)>> = vec![None; sinks.len()];
        for (cid, &sink) in sinks.iter().enumerate() {
            if contrib[sink] == 0 {
                continue;
            }
            outfalls[cid] = outfall_spot(m, &env, j_pts[sink], j_inv[sink]);
        }
        let mut j_node: Vec<Option<usize>> = vec![None; nj];
        let known_mh = m.meta.known.contains_key(&d.manhole_kind);
        let mut mh_placed: Vec<P> = m.props.iter().filter(|p| p.kind == d.manhole_kind).map(|p| common::p(p.p)).collect();
        for j in 0..nj {
            if contrib[j] == 0 {
                continue;
            }
            let dir = parent[j].map_or(P { x: 1.0, y: 0.0 }, |p| unit_or(gx::sub(j_pts[p], j_pts[j]), P { x: 1.0, y: 0.0 }));
            let nid = net.nodes.len();
            net.nodes.push(Node {
                kind: "junction".into(),
                p: common::pt(j_pts[j]),
                z: j_inv[j] - j_surf[j],
                radius: (j_r[j] + 0.24).clamp(0.55, 0.85),
                aperture_w: 0.0,
                aperture_h: 0.0,
                sump: 0.0,
                barred: false,
                facing: common::pt(dir),
            });
            j_node[j] = Some(nid);
            if (!known_mh || mh_placed.is_empty()) && mh_placed.iter().all(|h| gx::dist(*h, j_pts[j]) > 12.0) {
                mh_placed.push(j_pts[j]);
                added_props.push(prop(&d.manhole_kind, j_pts[j], 0.0, 0.0, BTreeMap::new()));
            }
        }
        for j in 0..nj {
            let (Some(u), Some(p)) = (j_node[j], parent[j].and_then(|p| j_node[p])) else { continue };
            let dist = gx::dist(j_pts[j], j_pts[parent[j].unwrap()]);
            if dist >= 0.4 {
                let uz = j_inv[j];
                let pz = j_inv[parent[j].unwrap()];
                let to_z = pz.max(uz - MAX_TRUNK_SLOPE * dist).min(uz - MIN_SLOPE * dist);
                net.links.push(Link {
                    a: u,
                    b: p,
                    size: j_r[j] * 2.0,
                    from_z: uz,
                    to_z,
                    kind: "trunk".into(),
                });
            }
        }
        let mut existing_inlets: Vec<P> = m.props.iter().filter(|p| p.kind == d.inlet_kind).map(|p| common::p(p.p)).collect();
        for (si, s) in seeds.iter().enumerate() {
            let Some(j) = inlet_j[si] else { continue };
            let Some(jn) = j_node[j] else { continue };
            let surf = ground_z(m, s.pos);
            let (aw, ah, rad) = match s.kind {
                InletKind::Curb => (CURB_APERTURE_W, CURB_APERTURE_H, CURB_CHAMBER_R),
                InletKind::Grate => (GRATE_APERTURE_W, GRATE_APERTURE_H, GRATE_CHAMBER_R),
            };
            let jz = j_inv[j];
            if jz + 0.02 > surf {
                continue;
            }
            let iz = inlet_inv[si].min(surf - min_cover - 2.0 * LATERAL_R).max(jz + 0.02);
            if gx::dist(s.chamber_pos(), j_pts[j]) < 0.35 {
                continue;
            }
            let nid = net.nodes.len();
            net.nodes.push(Node {
                kind: s.kind.as_str().into(),
                p: common::pt(s.pos),
                z: iz - surf,
                radius: rad,
                aperture_w: aw,
                aperture_h: ah,
                sump: sump_m,
                barred: false,
                facing: common::pt(s.facing),
            });
            net.links.push(Link {
                a: nid,
                b: jn,
                size: LATERAL_R * 2.0,
                from_z: iz,
                to_z: jz,
                kind: "lateral".into(),
            });
            if !s.recorded && existing_inlets.iter().all(|q| gx::dist(*q, s.pos) > 2.0) {
                existing_inlets.push(s.pos);
                let mut attrs = BTreeMap::new();
                attrs.insert("form".into(), s.kind.as_str().into());
                added_props.push(prop(&d.inlet_kind, s.pos, common::yaw(s.facing), 0.16, attrs));
            }
        }
        for (cid, &sink) in sinks.iter().enumerate() {
            let (Some(sn), Some((op, od, barred))) = (j_node[sink], outfalls[cid]) else { continue };
            let sz = j_inv[sink];
            let dist = gx::dist(j_pts[sink], op);
            if dist < 0.5 {
                continue;
            }
            let osurf = ground_z(m, op);
            let r = (j_r[sink] + 0.02).min(0.60);
            let oinv = (sz - MIN_SLOPE * dist).min(osurf - if barred { min_cover + 2.0 * r } else { 0.35 });
            let ap = if barred { 0.0 } else { r * 2.0 };
            let on = net.nodes.len();
            net.nodes.push(Node {
                kind: "outfall".into(),
                p: common::pt(op),
                z: oinv - osurf,
                radius: r,
                aperture_w: ap,
                aperture_h: ap,
                sump: 0.0,
                barred,
                facing: common::pt(od),
            });
            net.links.push(Link {
                a: sn,
                b: on,
                size: r * 2.0,
                from_z: sz,
                to_z: oinv,
                kind: "trunk".into(),
            });
        }
    }
    let inlet_count = added_props.iter().filter(|p| p.kind == d.inlet_kind).count();
    let manhole_count = added_props.iter().filter(|p| p.kind == d.manhole_kind).count();
    c.ledger.infer("fill/network: storm inlets along curbed streets", inlet_count);
    c.ledger.infer("fill/network: manholes at junctions and along streets", manhole_count);
    c.ledger.infer("fill/network: gravity storm-drain pipes", net.links.len());
    crate::signals::record_provenance(
        c.ledger,
        "network",
        "storm_drains",
        crate::signals::Tier::SiteObservedDist,
        inlet_count + manhole_count + net.links.len(),
    );
    c.map.props.extend(added_props);
    if !net.nodes.is_empty() {
        c.map.networks.push(net);
    }
    Ok(())
}

fn culverts(c: &mut Ctx) {
    let m = &*c.map;
    let check = Check::new(m);
    let mut net = Network { kind: "culvert".into(), filled_by: "network".into(), ..Default::default() };
    let ends: Vec<(P, P, f64)> = m
        .props
        .iter()
        .filter(|o| o.kind == "culvert_end")
        .map(|o| {
            let p0 = common::p(o.p);
            let out = P { x: o.yaw.sin(), y: o.yaw.cos() };
            let w = o.attrs.get("width").and_then(|s| s.parse::<f64>().ok()).filter(|w| w.is_finite() && *w > 0.1).unwrap_or(1.4);
            (p0, unit_or(out, P { x: 1.0, y: 0.0 }), w)
        })
        .collect();
    let mut used = vec![false; ends.len()];
    for i in 0..ends.len() {
        if used[i] {
            continue;
        }
        let (pi, out_i, wi) = ends[i];
        let in_i = gx::mul(out_i, -1.0);
        let best = (i + 1..ends.len())
            .filter(|&j| !used[j])
            .filter_map(|j| {
                let (pj, out_j, wj) = ends[j];
                let dist = gx::dist(pi, pj);
                if !(2.0..=80.0).contains(&dist) || seg_hits_building(&check, pi, pj) {
                    return None;
                }
                let u = unit_or(gx::sub(pj, pi), P { x: 1.0, y: 0.0 });
                let in_j = gx::mul(out_j, -1.0);
                let align_i = gx::dot(in_i, u);
                let align_j = gx::dot(in_j, gx::mul(u, -1.0));
                if align_i < 0.35 || align_j < 0.35 {
                    return None;
                }
                let score = dist - (align_i + align_j) * 4.0;
                Some((score, j, 0.5 * (wi + wj)))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((_, j, w)) = best {
            used[i] = true;
            used[j] = true;
            let (p0, p1) = (pi, ends[j].0);
            let (z0, z1) = (ground_z(m, p0), ground_z(m, p1));
            let (hi, lo, zh, zl) = if z0 >= z1 { (p0, p1, z0, z1) } else { (p1, p0, z1, z0) };
            let len = gx::dist(hi, lo);
            let u = unit_or(gx::sub(lo, hi), P { x: 1.0, y: 0.0 });
            let r = (w * 0.5).clamp(0.30, 1.50);
            let samples = (len / 1.5).ceil().max(4.0) as usize;
            let deck_surf = (1..samples)
                .map(|k| ground_z(m, gx::lerp(hi, lo, k as f64 / samples as f64)))
                .fold(zh.max(zl), f64::min);
            let top_cap = deck_surf - 2.0 * r - 0.10;
            let inv_hi = (zh - 0.15).min(top_cap);
            let inv_lo = (zl - 0.15).min(top_cap).min(inv_hi - MIN_SLOPE * len);
            let ap = r * 2.0;
            let i0 = net.nodes.len();
            net.nodes.push(Node {
                kind: "culvert_portal".into(),
                p: common::pt(hi),
                z: inv_hi - zh,
                radius: r,
                aperture_w: ap,
                aperture_h: ap,
                sump: 0.0,
                barred: false,
                facing: common::pt(gx::mul(u, -1.0)),
            });
            let i1 = net.nodes.len();
            net.nodes.push(Node {
                kind: "culvert_portal".into(),
                p: common::pt(lo),
                z: inv_lo - zl,
                radius: r,
                aperture_w: ap,
                aperture_h: ap,
                sump: 0.0,
                barred: false,
                facing: common::pt(u),
            });
            net.links.push(Link {
                a: i0,
                b: i1,
                size: ap,
                from_z: inv_hi,
                to_z: inv_lo,
                kind: "culvert".into(),
            });
        }
    }
    for s in m.surfaces.iter().filter(|s| s.kind == "driveway") {
        let Some(ring) = s.rings.first().map(|r| line(r)) else { continue };
        if ring.len() < 4 {
            continue;
        }
        let ctr = common::centroid(&ring);
        let Some((si, _, on, side)) = common::nearest_street(m, ctr) else { continue };
        let st = &m.streets[si];
        if st.bridge || st.context || st.sidewalk[side] > 0.0 || st.verge[side] > 0.0 || st.half[side] <= 0.5 {
            continue;
        }
        let sl = line(&st.line);
        let (_, _, seg) = gx::line_closest(ctr, &sl);
        let u = unit_or(gx::sub(sl[(seg + 1).min(sl.len() - 1)], sl[seg]), P { x: 1.0, y: 0.0 });
        let n = unit_or(gx::sub(ctr, on), gx::perp(u));
        let mid = gx::add(on, gx::mul(n, st.half[side] + 1.1));
        if !common::inside(mid, &ring) && gx::line_dist(mid, &ring) > 0.8 {
            continue;
        }
        let p0 = gx::sub(mid, gx::mul(u, 2.2));
        let p1 = gx::add(mid, gx::mul(u, 2.2));
        if !in_bounds(m, p0)
            || !in_bounds(m, p1)
            || check.in_building(p0, 0.5)
            || check.in_building(p1, 0.5)
            || check.on_carriageway(p0, 0.2)
            || check.on_carriageway(p1, 0.2)
        {
            continue;
        }
        if net.nodes.iter().any(|dn| {
            let dp = common::p(dn.p);
            gx::dist(dp, p0) < 3.0 || gx::dist(dp, p1) < 3.0
        }) {
            continue;
        }
        let (z0, z1) = (ground_z(m, p0), ground_z(m, p1));
        let (hi, lo, zh, zl) = if z0 >= z1 { (p0, p1, z0, z1) } else { (p1, p0, z1, z0) };
        let du = unit_or(gx::sub(lo, hi), u);
        let r = 0.24;
        let ap = r * 2.0;
        let inv_hi = zh - 2.0 * r - 0.12;
        let inv_lo = (zl - 2.0 * r - 0.12).min(inv_hi - MIN_SLOPE * gx::dist(hi, lo));
        let i0 = net.nodes.len();
        net.nodes.push(Node {
            kind: "culvert_portal".into(),
            p: common::pt(hi),
            z: inv_hi - zh,
            radius: r,
            aperture_w: ap,
            aperture_h: ap,
            sump: 0.0,
            barred: false,
            facing: common::pt(gx::mul(du, -1.0)),
        });
        let i1 = net.nodes.len();
        net.nodes.push(Node {
            kind: "culvert_portal".into(),
            p: common::pt(lo),
            z: inv_lo - zl,
            radius: r,
            aperture_w: ap,
            aperture_h: ap,
            sump: 0.0,
            barred: false,
            facing: common::pt(du),
        });
        net.links.push(Link {
            a: i0,
            b: i1,
            size: ap,
            from_z: inv_hi,
            to_z: inv_lo,
            kind: "culvert".into(),
        });
    }
    if !net.links.is_empty() {
        c.ledger.infer("fill/network: culvert pipes", net.links.len());
        crate::signals::record_provenance(
            c.ledger,
            "network",
            "culverts",
            crate::signals::Tier::SiteObservedDist,
            net.links.len(),
        );
        c.map.networks.push(net);
    }
}

fn bridge_deck_at(bline: &[P], deck: &[f64], total: f64, s: f64) -> f64 {
    if deck.is_empty() {
        return 0.0;
    }
    if deck.len() == 1 || bline.len() < 2 || total <= 0.0 {
        return deck[0];
    }
    let f = (s.clamp(0.0, total) / total) * (deck.len() - 1) as f64;
    let i = (f.floor() as usize).min(deck.len() - 2);
    let t = f - i as f64;
    deck[i] + (deck[i + 1] - deck[i]) * t
}

fn underpasses(c: &mut Ctx) {
    c.map.underpasses.clear();
    let check = Check::new(c.map);
    let water_polys: Vec<(geo::MultiPolygon, f64)> = c.map.water.iter().map(|w| (gx::poly_of(&w.rings), w.level)).collect();
    let water_rings: Vec<(Vec<P>, f64)> = c
        .map
        .water
        .iter()
        .flat_map(|w| w.rings.iter().map(move |r| (line(r), w.level)))
        .filter(|(r, _)| r.len() >= 4)
        .collect();
    let other_ways: Vec<(Vec<P>, f64)> = c
        .map
        .streets
        .iter()
        .filter(|s| !s.bridge && !s.context && s.line.len() >= 2)
        .map(|s| (line(&s.line), (s.half[0] + s.verge[0] + s.sidewalk[0]).max(s.half[1] + s.verge[1] + s.sidewalk[1])))
        .collect();
    let mut specs: Vec<(usize, f64, P, P, f64, f64, f64)> = vec![];
    for (bi, b) in c.map.bridges.iter().enumerate() {
        if b.line.len() < 2 {
            continue;
        }
        let bline = line(&b.line);
        let total = gx::length(&bline);
        if total < 5.0 {
            continue;
        }
        let half_w = gx::obb(&gx::poly_of(&b.rings)).map(|(_, _, hl, hw)| hl.min(hw)).unwrap_or(4.0).clamp(1.5, 16.0);
        let reach = half_w + 1.2;
        let steps = total.ceil().max(4.0) as usize;
        let dry = |p: P| {
            in_bounds(c.map, p)
                && !check.in_building(p, 0.5)
                && !water_polys.iter().any(|(mp, _)| mp.contains(&geo::Point(p)))
        };
        let water_near_level = |p: P| -> Option<(f64, f64)> {
            water_rings
                .iter()
                .map(|(r, lvl)| (gx::line_dist(p, r), *lvl))
                .min_by(|a, b| a.0.total_cmp(&b.0))
        };
        let mut best: Option<(f64, f64, P, P, f64)> = None;
        for k in 1..steps {
            let s = total * k as f64 / steps as f64;
            if s < 2.2 || s > total - 2.2 {
                continue;
            }
            let (mid, u) = gx::along(&bline, s);
            let perp = gx::perp(u);
            let pa = gx::sub(mid, gx::mul(perp, reach));
            let pb = gx::add(mid, gx::mul(perp, reach));
            let appr_a = gx::sub(pa, gx::mul(perp, 1.2));
            let appr_b = gx::add(pb, gx::mul(perp, 1.2));
            if !dry(mid) || !dry(pa) || !dry(pb) || !dry(appr_a) || !dry(appr_b) {
                continue;
            }
            let lower_way = other_ways
                .iter()
                .filter(|(pts, _)| gx::line_dist(mid, pts) < 2.2)
                .map(|(_, oh)| *oh)
                .fold(None::<f64>, |a, b| Some(a.map_or(b, |x| x.max(b))));
            let near_water = water_near_level(mid);
            let hw = match lower_way {
                Some(oh) => (oh + 0.4).clamp(1.2, 6.5),
                None => (total * 0.14).clamp(1.1, 2.2),
            };
            let e_lo = gx::sub(mid, gx::mul(u, hw));
            let e_hi = gx::add(mid, gx::mul(u, hw));
            if !dry(e_lo)
                || !dry(e_hi)
                || !dry(gx::sub(pa, gx::mul(u, hw)))
                || !dry(gx::add(pa, gx::mul(u, hw)))
                || !dry(gx::sub(pb, gx::mul(u, hw)))
                || !dry(gx::add(pb, gx::mul(u, hw)))
            {
                continue;
            }
            let (fa, fb) = (ground_z(c.map, pa), ground_z(c.map, pb));
            if let Some((wd, wl)) = near_water {
                if wd < 5.0 && fa.min(fb) < wl - 0.05 {
                    continue;
                }
            }
            let edge_pen = ((s - total * 0.5) / total).abs();
            let score = edge_pen
                - if lower_way.is_some() {
                    3.0
                } else if near_water.is_some_and(|(wd, _)| wd < 6.0) {
                    1.5
                } else {
                    0.0
                };
            if best.is_none_or(|b0| score < b0.0) {
                best = Some((score, s, pa, pb, hw));
            }
        }
        if let Some((_, s, pa, pb, hw)) = best {
            let (mut fa, mut fb) = (ground_z(c.map, pa), ground_z(c.map, pb));
            if let Some((wd, wl)) = water_near_level(gx::lerp(pa, pb, 0.5)) {
                if wd < 5.0 {
                    fa = fa.max(wl + 0.12);
                    fb = fb.max(wl + 0.12);
                }
            }
            specs.push((bi, s, pa, pb, hw, fa, fb));
        }
    }
    let mut made: Vec<Underpass> = vec![];
    for (bi, s, pa, pb, hw, fa, fb) in specs {
        let floor_hi = fa.max(fb);
        let bline = line(&c.map.bridges[bi].line);
        let total = gx::length(&bline);
        let sample_deck_world = |m: &Map, at_s: f64| -> f64 {
            let clamped = at_s.clamp(0.0, total);
            let q = gx::along(&bline, clamped).0;
            ground_z(m, q) + bridge_deck_at(&bline, &m.bridges[bi].deck, total, clamped)
        };
        let min_deck = |m: &Map| {
            sample_deck_world(m, s - hw)
                .min(sample_deck_world(m, s))
                .min(sample_deck_world(m, s + hw))
        };
        let mut deck_w = min_deck(c.map);
        if c.map.bridges[bi].deck_from != "lidar" && deck_w - 0.25 - floor_hi < 1.35 {
            let n = c.map.bridges[bi].deck.len();
            if n >= 2 {
                for boost in [2.15, 2.75] {
                    for k in 0..n {
                        let sk = total * k as f64 / (n - 1) as f64;
                        if sk >= s - hw - 3.0 && sk <= s + hw + 3.0 {
                            let q = gx::along(&bline, sk).0;
                            let target_rel = (floor_hi + boost - ground_z(c.map, q)).max(0.0);
                            if c.map.bridges[bi].deck[k] < target_rel {
                                c.map.bridges[bi].deck[k] = target_rel;
                            }
                        }
                    }
                    deck_w = min_deck(c.map);
                    if deck_w - 0.25 - floor_hi >= 1.35 {
                        break;
                    }
                }
            }
        }
        let clear_h = deck_w - 0.24 - floor_hi;
        if clear_h >= 0.45 {
            made.push(Underpass {
                a: common::pt(pa),
                b: common::pt(pb),
                half_width: hw,
                floor_a_z: fa,
                floor_b_z: fb,
                clear_h,
            });
        }
    }
    if !made.is_empty() {
        c.ledger.infer("fill/network: dry walkable underpasses beneath bridges", made.len());
        crate::signals::record_provenance(
            c.ledger,
            "network",
            "underpasses",
            crate::signals::Tier::SiteObservedDist,
            made.len(),
        );
        c.map.underpasses.extend(made);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::ledger::Ledger;
    use map::schema::{Bridge, Meta, Street, Terrain};

    fn flat_terrain(half: f64, slope_x: f64) -> Terrain {
        let cell = 4.0;
        let nx = ((half * 2.0) / cell) as usize + 1;
        let ny = nx;
        let mut z = vec![0.0f32; nx * ny];
        for j in 0..ny {
            for i in 0..nx {
                let x = -half + i as f64 * cell;
                z[j * nx + i] = (10.0 + x * slope_x) as f32;
            }
        }
        Terrain { cell, x0: -half, y0: -half, nx, ny, datum: 0.0, z, filled: vec![] }
    }

    #[test]
    fn storm_drain_produces_gravity_grade_and_outfall() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap();
        map::defs::init(root);
        let mut m = Map {
            meta: Meta { half_size: 100.0, curb_height: 0.14, ..Meta::default() },
            terrain: Some(flat_terrain(100.0, 0.02)),
            streets: vec![Street {
                id: 1,
                name: "Main".into(),
                class: "residential".into(),
                line: vec![[-80.0, 0.0], [80.0, 0.0]],
                half: [3.5, 3.5],
                lanes: 2,
                sidewalk: [1.5, 1.5],
                ..Street::default()
            }],
            ..Map::default()
        };
        let mut ledger = Ledger::default();
        let mut ctx = Ctx { map: &mut m, area: None, ledger: &mut ledger, country: Some("USA".into()) };
        run(&mut ctx).unwrap();
        let net = m.networks.iter().find(|n| n.kind == "storm_drain").expect("storm_drain network");
        assert!(!net.nodes.is_empty());
        assert!(!net.links.is_empty());
        assert!(net.nodes.iter().any(|n| n.kind == "curb_inlet" || n.kind == "grate_inlet"));
        assert!(net.nodes.iter().any(|n| n.kind == "junction"));
        assert!(net.nodes.iter().any(|n| n.kind == "outfall"));
        for n in &net.nodes {
            assert!(n.z < -0.2, "node {} must be buried below ground, got z={}", n.kind, n.z);
            assert!(n.radius > 0.0);
        }
        for l in &net.links {
            assert!(l.size >= 0.30, "pipe diameter must be >= 0.30 m, got {}", l.size);
            assert!(l.to_z < l.from_z, "gravity pipe must slope downward: {} -> {}", l.from_z, l.to_z);
        }
    }

    #[test]
    fn underpass_carves_dry_crossing_under_bridge() {
        let mut m = Map {
            meta: Meta { half_size: 80.0, ..Meta::default() },
            terrain: Some(flat_terrain(80.0, 0.0)),
            bridges: vec![Bridge {
                kind: "road".into(),
                rings: vec![vec![[-20.0, -4.0], [20.0, -4.0], [20.0, 4.0], [-20.0, 4.0], [-20.0, -4.0]]],
                line: vec![[-20.0, 0.0], [0.0, 0.0], [20.0, 0.0]],
                deck: vec![0.0, 1.0, 0.0],
                deck_from: "layer".into(),
                ..Bridge::default()
            }],
            ..Map::default()
        };
        let mut ledger = Ledger::default();
        let mut ctx = Ctx { map: &mut m, area: None, ledger: &mut ledger, country: Some("GBR".into()) };
        underpasses(&mut ctx);
        assert_eq!(m.underpasses.len(), 1);
        assert!(m.underpasses[0].clear_h >= 1.35);
    }

    #[test]
    fn rail_catenary_places_masts_and_contact_wire_on_electrified_track() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap();
        map::defs::init(root);
        let d: Def = defs::load("fill/network").unwrap();
        let mut m = Map {
            meta: Meta { half_size: 160.0, ..Meta::default() },
            terrain: Some(flat_terrain(160.0, 0.0)),
            rails: vec![
                map::schema::Rail {
                    kind: "rail".into(),
                    line: vec![[-110.0, 0.0], [110.0, 0.0]],
                    gauge: 1.435,
                    in_street: false,
                    inferred: false,
                },
                map::schema::Rail {
                    kind: "rail".into(),
                    line: vec![[-110.0, 4.2], [110.0, 4.2]],
                    gauge: 1.435,
                    in_street: false,
                    inferred: false,
                },
                map::schema::Rail {
                    kind: "rail".into(),
                    line: vec![[-110.0, 30.0], [110.0, 30.0]],
                    gauge: 1.435,
                    in_street: false,
                    inferred: false,
                },
                map::schema::Rail {
                    kind: "tram".into(),
                    line: vec![[-110.0, -30.0], [110.0, -30.0]],
                    gauge: 1.435,
                    in_street: true,
                    inferred: false,
                },
            ],
            ..Map::default()
        };
        let area = map::area::ObservedArea {
            rails: vec![
                map::area::ObservedRail {
                    kind: "rail".into(),
                    line: vec![[-110.0, 0.0], [110.0, 0.0]],
                    electrified: Some(true),
                    voltage: Some(25000.0),
                    ..Default::default()
                },
                map::area::ObservedRail {
                    kind: "rail".into(),
                    line: vec![[-110.0, 4.2], [110.0, 4.2]],
                    electrified: Some(true),
                    voltage: Some(25000.0),
                    ..Default::default()
                },
                map::area::ObservedRail {
                    kind: "rail".into(),
                    line: vec![[-110.0, 30.0], [110.0, 30.0]],
                    electrified: Some(false),
                    ..Default::default()
                },
                map::area::ObservedRail {
                    kind: "tram".into(),
                    line: vec![[-110.0, -30.0], [110.0, -30.0]],
                    electrified: Some(true),
                    in_street: true,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let mut ledger = Ledger::default();
        let mut ctx = Ctx { map: &mut m, area: Some(&area), ledger: &mut ledger, country: Some("CHE".into()) };
        rail_catenary(&mut ctx, &d);

        let contact_wires: Vec<&Wire> = m.wires.iter().filter(|w| w.kind == "contact").collect();
        assert_eq!(contact_wires.len(), 2);
        assert!((contact_wires[0].height - 5.5).abs() < 1e-6);

        let masts: Vec<&Prop> = m.props.iter().filter(|p| p.kind == "catenary_mast").collect();
        assert!(masts.len() >= 6, "expected twin-track portal masts along 220m corridor, got {}", masts.len());
        assert!(masts.iter().all(|p| p.p[1] < 20.0 && p.p[1] > -20.0));
        let mut xs_south: Vec<f64> = masts.iter().filter(|p| p.p[1] < 0.0).map(|p| p.p[0]).collect();
        xs_south.sort_by(|a, b| a.total_cmp(b));
        assert!(xs_south.len() >= 3);
        for w in xs_south.windows(2) {
            let pitch = w[1] - w[0];
            assert!((44.0..=56.0).contains(&pitch), "expected 45-55m pitch, got {pitch}");
        }
    }
}
