pub(crate) mod emit;

use crate::anchor::{self, Args, Shape, Site};
use crate::check::Check;
use crate::common::{self, Cited, Near, Quota};
use crate::Ctx;
use anyhow::Result;
use map::defs;
use map::gx;
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    row: Vec<Row>,
}

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Row {
    pub name: String,
    #[serde(default)]
    pub kinds: Vec<String>,
    pub emit: String,
    pub anchor: String,
    #[serde(default)]
    pub at: toml::Table,
    #[serde(default)]
    pub when: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    pub observed: Vec<String>,
    pub reach: f64,
    #[serde(default)]
    pub probe: f64,
    pub min_samples: usize,
    #[serde(default)]
    pub default: Vec<Cited>,
    #[serde(default)]
    pub radius: f64,
    #[serde(default)]
    pub unchecked: bool,
    #[serde(default)]
    pub allow_overlap: bool,
    #[serde(default)]
    pub all_groups: bool,
    #[serde(default)]
    pub size: [f64; 3],
    #[serde(default)]
    pub z: f64,
    #[serde(default)]
    pub on_top: bool,
    #[serde(default)]
    pub offset: f64,
    #[serde(default)]
    pub yaw: String,
    #[serde(default)]
    pub attrs: BTreeMap<String, String>,
    #[serde(default)]
    pub with: String,
    #[serde(default)]
    pub beside: [f64; 2],
    #[serde(default)]
    pub seen_by: Option<Seen>,
    #[serde(default)]
    pub known_by: Vec<String>,
    #[serde(default)]
    pub signal: String,
    pub why: String,
}

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Seen {
    #[serde(default)]
    pub gaps: Vec<String>,
    #[serde(default)]
    pub crowns: bool,
}

impl Row {
    fn observed_kinds(&self) -> Vec<String> {
        if !self.observed.is_empty() {
            return self.observed.clone();
        }
        let mut v = vec![self.name.clone()];
        v.extend(self.kinds.iter().cloned());
        v
    }
}

fn upgrade_roadside_poles(c: &mut Ctx) {
    let mut road_idx = gx::SegIndex::new();
    let mut reach = Vec::with_capacity(c.map.streets.len());
    let mut max_reach = 0.0f64;
    for (i, st) in c.map.streets.iter().enumerate() {
        let r = st.half[0].max(st.half[1]) + st.verge[0].max(st.verge[1]) + st.sidewalk[0].max(st.sidewalk[1]) + 1.8;
        reach.push(r);
        if st.context || st.bridge || st.line.len() < 2 {
            continue;
        }
        max_reach = max_reach.max(r);
        road_idx.add_line(&common::line(&st.line), i);
    }
    if max_reach <= 0.0 {
        return;
    }
    let mut rail_idx = gx::SegIndex::new();
    for (i, r) in c.map.rails.iter().enumerate() {
        if r.line.len() >= 2 {
            rail_idx.add_line(&common::line(&r.line), i);
        }
    }
    let mut upgraded = 0usize;
    for pr in &mut c.map.props {
        if pr.kind != "pole" || pr.height < 3.0 || pr.height > 9.5 {
            continue;
        }
        let q = common::p(pr.p);
        if rail_idx.near(q, 3.5).is_some() {
            continue;
        }
        let Some((foot, dist, si)) = road_idx.near(q, max_reach) else { continue };
        if dist > reach[si] {
            continue;
        }
        pr.kind = "street_lamp".into();
        let form = if matches!(c.map.streets[si].class.as_str(), "residential" | "living_street") {
            "res_arm"
        } else {
            "arm"
        };
        pr.attrs.entry("form".into()).or_insert_with(|| form.into());
        if pr.yaw == 0.0 {
            let dir = gx::norm(gx::sub(foot, q));
            if gx::len(dir) > 0.0 {
                pr.yaw = common::yaw(dir);
            }
        }
        upgraded += 1;
    }
    if upgraded > 0 {
        c.ledger.infer("fill/place: roadside poles upgraded to street lamps", upgraded);
    }
}

pub fn run(c: &mut Ctx) -> Result<()> {
    upgrade_roadside_poles(c);
    let d: Def = defs::load("fill/place")?;
    let mut check = Check::new(c.map);
    synthesize_lot_facts(c, &mut check);
    place_transit_stops(c, &mut check);
    let crowns = crate::lot::Crowns::new(c.map);
    let keep_placed: std::collections::BTreeSet<&str> = d.row.iter().filter(|r| !r.with.is_empty()).map(|r| r.with.as_str()).collect();
    let mut placed: BTreeMap<String, Vec<Site>> = BTreeMap::new();
    for row in &d.row {
        let keep = keep_placed.contains(row.name.as_str());
        let got = place_row(c, row, &mut check, Some(&crowns), &placed, keep)?;
        if keep {
            placed.entry(row.name.clone()).or_default().extend(got);
        }
    }
    Ok(())
}

fn synthesize_lot_facts(c: &mut Ctx, check: &mut Check) {
    use geo::Contains;
    let mut add_surfaces: Vec<(usize, map::schema::Surface)> = vec![];
    let mut add_props: Vec<map::schema::Prop> = vec![];
    for li in 0..c.map.lots.len() {
        let lot = &c.map.lots[li];
        let want_pool = lot.facts.get("pools").and_then(|v| v.parse::<usize>().ok()).unwrap_or(0) > 0;
        let want_deck = lot.facts.get("decks").and_then(|v| v.parse::<usize>().ok()).unwrap_or(0) > 0;
        let want_shed = lot.facts.get("sheds").and_then(|v| v.parse::<usize>().ok()).unwrap_or(0) > 0;
        let want_waste = lot.facts.get("waste_days").is_some_and(|v| !v.is_empty());
        let want_recycle = lot.facts.get("recycling_days").is_some_and(|v| !v.is_empty());
        if !want_pool && !want_deck && !want_shed && !want_waste && !want_recycle {
            continue;
        }
        let lot_poly = gx::poly_of(&lot.rings);
        if lot_poly.0.is_empty() {
            continue;
        }
        let Some(front) = crate::anchor::lot::front_of(c.map, lot) else { continue };
        let Some(h_idx) = crate::anchor::lot::house(c.map, lot) else { continue };
        let house_ring = common::line(&c.map.buildings[h_idx].rings.first().map(|v| v.as_slice()).unwrap_or(&[]));
        if house_ring.len() < 3 {
            continue;
        }
        let hc = common::centroid(&house_ring);
        let back_dir = gx::norm(gx::sub(hc, front.0));
        let back_dir = if gx::len(back_dir) > 1e-4 { back_dir } else { gx::perp(front.1) };
        let lat_dir = gx::perp(back_dir);
        let spread = house_ring.iter().map(|p| gx::dist(*p, hc)).fold(3.0f64, f64::max);

        let rect_ok = |cand: gx::P, w: f64, d: f64, dir: gx::P, chk: &Check| -> Option<Vec<[f64; 2]>> {
            let ring = common::rect(cand, dir, w, d);
            let pts: Vec<gx::P> = ring.iter().map(|q| common::p(*q)).collect();
            if pts.iter().any(|p| !lot_poly.contains(&geo::Point(*p))) || !lot_poly.contains(&geo::Point(cand)) {
                return None;
            }
            if pts.iter().chain(std::iter::once(&cand)).any(|p| chk.fault_with(*p, 0.45, false).is_some()) {
                return None;
            }
            Some(ring)
        };

        let has_deck = c.map.surfaces.iter().any(|s| s.kind == "deck" && s.lot == Some(li));
        if want_deck && !has_deck {
            for back_off in [spread + 1.8, spread + 3.2] {
                let cand = gx::add(hc, gx::mul(back_dir, back_off));
                if let Some(ring) = rect_ok(cand, 4.4, 2.8, lat_dir, check) {
                    let poly = gx::poly_of(&vec![ring.clone()]);
                    check.add_path(&poly, true);
                    check.take(cand, 1.8);
                    add_surfaces.push((
                        li,
                        map::schema::Surface {
                            kind: "deck".into(),
                            rings: vec![ring],
                            lot: Some(li),
                            inferred: true,
                            source: "fill".into(),
                            lift: 0.15,
                            filled_by: "place".into(),
                            ..Default::default()
                        },
                    ));
                    break;
                }
            }
        }

        let has_pool = c.map.surfaces.iter().any(|s| s.kind == "pool" && s.lot == Some(li));
        if want_pool && !has_pool {
            for back_off in [spread + 6.2, spread + 8.5, spread + 4.5] {
                for side in [0.0, 3.5, -3.5] {
                    let cand = gx::add(hc, gx::add(gx::mul(back_dir, back_off), gx::mul(lat_dir, side)));
                    if let Some(ring) = rect_ok(cand, 6.0, 3.5, lat_dir, check) {
                        let poly = gx::poly_of(&vec![ring.clone()]);
                        check.add_path(&poly, false);
                        check.take(cand, 3.0);
                        add_surfaces.push((
                            li,
                            map::schema::Surface {
                                kind: "pool".into(),
                                rings: vec![ring],
                                lot: Some(li),
                                inferred: true,
                                source: "fill".into(),
                                lift: 0.0,
                                filled_by: "place".into(),
                                ..Default::default()
                            },
                        ));
                        break;
                    }
                }
                if add_surfaces.last().is_some_and(|(i, s)| *i == li && s.kind == "pool") {
                    break;
                }
            }
        }

        let has_shed = c.map.props.iter().any(|p| p.kind == "shed" && lot_poly.contains(&geo::Point(common::p(p.p))));
        if want_shed && !has_shed {
            for (bo, so) in [(spread + 6.5, 4.5), (spread + 6.5, -4.5), (spread + 4.5, 3.5)] {
                let cand = gx::add(hc, gx::add(gx::mul(back_dir, bo), gx::mul(lat_dir, so)));
                if lot_poly.contains(&geo::Point(cand)) && check.claim(cand, 1.4).is_ok() {
                    add_props.push(map::schema::Prop {
                        kind: "shed".into(),
                        p: common::pt(cand),
                        yaw: common::yaw(back_dir),
                        height: 2.2,
                        text: String::new(),
                        source: "fill".into(),
                        inferred: true,
                        attrs: Default::default(),
                        filled_by: "place".into(),
                    });
                    break;
                }
            }
        }

        if want_waste || want_recycle {
            let has_bin = c.map.props.iter().any(|p| {
                matches!(p.kind.as_str(), "wheelie_bin" | "wheelie_bin_open" | "recycling")
                    && lot_poly.contains(&geo::Point(common::p(p.p)))
            });
            if !has_bin {
                let side_sign = if lot.facts.get("drive_side").map(String::as_str) == Some("left") { -1.0 } else { 1.0 };
                let front_off = gx::sub(front.0, gx::mul(back_dir, 0.0));
                let dir_to_front = gx::norm(gx::sub(front_off, hc));
                let anchor = gx::add(hc, gx::add(gx::mul(dir_to_front, spread * 0.55), gx::mul(lat_dir, side_sign * (spread * 0.75 + 0.9))));
                if lot_poly.contains(&geo::Point(anchor)) && check.claim_with(anchor, 0.45, true).is_ok() {
                    if want_waste {
                        add_props.push(map::schema::Prop {
                            kind: "wheelie_bin".into(),
                            p: common::pt(anchor),
                            yaw: common::yaw(dir_to_front),
                            height: 1.05,
                            text: String::new(),
                            source: "fill".into(),
                            inferred: true,
                            attrs: Default::default(),
                            filled_by: "place".into(),
                        });
                    }
                    if want_recycle {
                        let rec_p = gx::add(anchor, gx::mul(dir_to_front, 1.05));
                        if lot_poly.contains(&geo::Point(rec_p)) && check.claim_with(rec_p, 0.45, true).is_ok() {
                            add_props.push(map::schema::Prop {
                                kind: "recycling".into(),
                                p: common::pt(rec_p),
                                yaw: common::yaw(dir_to_front),
                                height: 1.05,
                                text: String::new(),
                                source: "fill".into(),
                                inferred: true,
                                attrs: Default::default(),
                                filled_by: "place".into(),
                            });
                        }
                    }
                }
            }
        }
    }
    let added = add_surfaces.len() + add_props.len();
    for (_, s) in add_surfaces {
        if crate::common::is_hard_surface(&s.kind) {
            let poly = gx::poly_of(&s.rings);
            crate::common::subtract_soft_surfaces(c.map, &poly);
        }
        c.map.surfaces.push(s);
    }
    c.map.props.extend(add_props);
    if added > 0 {
        c.ledger.infer("fill/place: lot.facts structures and waste collection bins synthesized", added);
        crate::signals::record_provenance(c.ledger, "place", "lot_facts", crate::signals::Tier::SiteObservedDist, added);
    }
}

fn place_transit_stops(c: &mut Ctx, check: &mut Check) {
    let half = c.map.meta.half_size;
    let mut stops: Vec<&map::schema::TransitStop> = c.map.transit.iter().collect();
    if let Some(area) = c.area {
        for ts in &area.transit {
            let qp = common::p(ts.p);
            if !stops.iter().any(|s| gx::dist(common::p(s.p), qp) < 5.0) {
                stops.push(ts);
            }
        }
    }
    if stops.is_empty() && !c.map.props.iter().any(|p| p.kind == "bus_stop") {
        return;
    }
    let street_lines: Vec<(Vec<gx::P>, &map::schema::Street)> = c
        .map
        .streets
        .iter()
        .filter(|s| !s.context && !s.bridge && s.line.len() >= 2 && !matches!(s.class.as_str(), "footway" | "path" | "cycleway" | "pedestrian"))
        .map(|s| (common::line(&s.line), s))
        .collect();
    let closest_road = |p| {
        street_lines.iter().enumerate().map(|(i, (line, _))| {
            let (q, _, k) = gx::line_closest(p, line);
            (q, gx::dist(q, p), i, k)
        }).min_by(|a, b| a.1.total_cmp(&b.1))
    };
    for prop in c.map.props.iter_mut().filter(|p| p.kind == "bus_stop" && p.inferred) {
        if prop.height <= 1.0 {
            prop.height = if prop.bus_shelter() { 2.54 } else { 2.72 };
        }
        if prop.yaw != 0.0 || prop.attrs.contains_key("direction") {
            continue;
        }
        let p = common::p(prop.p);
        if let Some((q, _, _, _)) = closest_road(p).filter(|(_, d, _, _)| (0.01..18.0).contains(d)) {
            prop.yaw = common::yaw(gx::sub(q, p));
        }
    }
    let existing_stops: Vec<gx::P> = c
        .map
        .props
        .iter()
        .filter(|p| matches!(p.kind.as_str(), "bus_stop" | "shelter"))
        .map(|p| common::p(p.p))
        .collect();

    let mut added_props: Vec<map::schema::Prop> = vec![];
    for ts in stops {
        let mut p = common::p(ts.p);
        if half > 0.0 && (p.x.abs() > half || p.y.abs() > half) {
            continue;
        }
        if existing_stops.iter().any(|&ep| gx::dist(ep, p) < 6.0)
            || added_props.iter().any(|ap| gx::dist(common::p(ap.p), p) < 6.0)
        {
            continue;
        }
        let mut along_dir = gx::P { x: 1.0, y: 0.0 };
        let mut face_dir = gx::P { x: 0.0, y: 1.0 };
        if let Some((best_foot, _, i, k)) = closest_road(p) {
            let (sl, st) = &street_lines[i];
            let seg = gx::norm(gx::sub(sl[k + 1], sl[k]));
            if gx::len(seg) > 1e-4 {
                along_dir = seg;
                let side_sign = if gx::cross(seg, gx::sub(p, sl[k])) >= 0.0 { 1.0 } else { -1.0 };
                let out_n = gx::mul(gx::perp(seg), side_sign);
                let side_idx = if side_sign > 0.0 { 0 } else { 1 };
                let min_off = st.half[side_idx] + st.verge[side_idx] + 0.55;
                if gx::dist(p, best_foot) < min_off || check.on_carriageway(p, 0.3) {
                    p = gx::add(best_foot, gx::mul(out_n, min_off));
                }
                face_dir = gx::mul(out_n, -1.0);
            }
        }
        if half > 0.0 && (p.x.abs() > half || p.y.abs() > half) {
            continue;
        }
        if check.claim_with(p, 0.35, true).is_err() {
            continue;
        }
        let min_hw = ts.headways.iter().flat_map(|h| h.iter().copied()).filter(|&v| v > 0.0).min_by(f64::total_cmp);
        let n_routes = ts.routes.split([',', ';']).filter(|x| !x.trim().is_empty()).count();
        let high_freq = min_hw.is_some_and(|h| h <= 20.0)
            || n_routes >= 2
            || matches!(ts.mode.as_str(), "tram" | "light_rail" | "rail" | "bus_rapid");
        let med_freq = high_freq || n_routes >= 1 || min_hw.is_some_and(|h| h <= 45.0);

        added_props.push(map::schema::Prop {
            kind: "bus_stop".into(),
            p: common::pt(p),
            yaw: common::yaw(face_dir),
            height: 2.72,
            text: ts.name.clone(),
            source: "fill".into(),
            inferred: false,
            attrs: Default::default(),
            filled_by: "place".into(),
        });
        if high_freq {
            let shelter_p = gx::add(p, gx::add(gx::mul(along_dir, 2.0), gx::mul(face_dir, -0.8)));
            if check.claim_with(shelter_p, 0.85, true).is_ok() {
                added_props.push(map::schema::Prop {
                    kind: "shelter".into(),
                    p: common::pt(shelter_p),
                    yaw: common::yaw(face_dir),
                    height: 2.54,
                    text: String::new(),
                    source: "fill".into(),
                    inferred: true,
                    attrs: BTreeMap::from([("form".into(), "bus_shelter".into())]),
                    filled_by: "place".into(),
                });
            }
            let trash_p = gx::add(p, gx::mul(along_dir, -1.2));
            if check.claim_with(trash_p, 0.35, true).is_ok() {
                added_props.push(map::schema::Prop {
                    kind: "trash_can".into(),
                    p: common::pt(trash_p),
                    yaw: common::yaw(face_dir),
                    height: 1.0,
                    text: String::new(),
                    source: "fill".into(),
                    inferred: true,
                    attrs: Default::default(),
                    filled_by: "place".into(),
                });
            }
        }
        if med_freq {
            let bench_p = gx::add(p, gx::add(gx::mul(along_dir, 2.0), gx::mul(face_dir, -0.45)));
            if check.claim_with(bench_p, 0.55, true).is_ok() {
                added_props.push(map::schema::Prop {
                    kind: "bench".into(),
                    p: common::pt(bench_p),
                    yaw: common::yaw(face_dir),
                    height: 0.85,
                    text: String::new(),
                    source: "fill".into(),
                    inferred: true,
                    attrs: Default::default(),
                    filled_by: "place".into(),
                });
            }
        }
    }
    let added = added_props.len();
    c.map.props.extend(added_props);
    if added > 0 {
        c.ledger.infer("fill/place: transit stops and shelter/bench props placed from area.transit", added);
        crate::signals::record_provenance(c.ledger, "place", "transit_stops", crate::signals::Tier::SiteObservedDist, added);
    }
}

fn signal_density_multiplier(sigs: &crate::signals::EnvSignals, row: &Row) -> Option<(f64, crate::signals::Tier)> {
    match row.signal.as_str() {
        "understory" => sigs.understory_density().map(|u| ((0.25 + u * 1.9).clamp(0.20, 2.2), crate::signals::Tier::SiteObservedDist)),
        "puddle" => {
            if sigs.has_soil() || sigs.humidity_pct.is_some() {
                Some((sigs.puddle_propensity(), crate::signals::Tier::SiteObservedDist))
            } else if sigs.fabric.climate_biome.is_some() {
                Some((sigs.puddle_propensity(), crate::signals::Tier::FabricPrior))
            } else {
                None
            }
        }
        "damp" => {
            if sigs.humidity_pct.is_some() || sigs.precip_mm.is_some() || sigs.ph().is_some() {
                Some((sigs.dampness_scale(), crate::signals::Tier::SiteObservedDist))
            } else {
                None
            }
        }
        "fertility" => {
            if sigs.phenology_green.is_some() || sigs.nitrogen_g_kg().is_some() {
                Some((sigs.greenness_scale(), crate::signals::Tier::SiteObservedDist))
            } else {
                None
            }
        }
        "rock" => {
            let cf = sigs.cfvo_share()?;
            Some(((0.6 + cf * 3.0).clamp(0.4, 2.0), crate::signals::Tier::SiteObservedDist))
        }
        "cars" => {
            if sigs.cars_per_household.is_some() || sigs.no_car_share.is_some() || sigs.two_cars_share.is_some() {
                Some((sigs.car_density_scale(), crate::signals::Tier::SiteObservedDist))
            } else {
                None
            }
        }
        "family" => {
            if sigs.children_share.is_some() || sigs.vacancy_share.is_some() {
                Some((sigs.family_prop_scale(), crate::signals::Tier::SiteObservedDist))
            } else {
                None
            }
        }
        "senior" => sigs.seniors_share.map(|_| (sigs.senior_prop_scale(), crate::signals::Tier::SiteObservedDist)),
        "upkeep" => {
            if sigs.vacancy_share.is_some() || sigs.social_share.is_some() {
                Some((sigs.upkeep_scale(), crate::signals::Tier::SiteObservedDist))
            } else {
                None
            }
        }
        "lamp" => sigs.nightlights_luma.map(|_| ((1.0 / sigs.lamp_spacing_scale()).clamp(0.65, 1.6), crate::signals::Tier::SiteObservedDist)),
        "frost" => {
            if sigs.frost_days.is_some() || sigs.freezing_months > 0 {
                let sev = sigs.frost_severity();
                Some((if sev < 0.15 { 0.0 } else { sev }, crate::signals::Tier::SiteObservedDist))
            } else if matches!(sigs.fabric.climate_biome.as_deref(), Some("arid" | "tropical")) {
                Some((0.0, crate::signals::Tier::FabricPrior))
            } else {
                None
            }
        }
        _ => None,
    }
}

fn meta_when_matches(c: &Ctx, when: &BTreeMap<String, Vec<String>>) -> bool {
    let f = &c.map.meta.fabric;
    when.iter().all(|(k, vals)| {
        let val = match k.as_str() {
            "meta.driving_side" => Some(c.map.meta.driving_side.as_str()),
            "fabric.wall_regime" => Some(f.wall_regime.as_deref().unwrap_or("")),
            "fabric.roof_regime" => Some(f.roof_regime.as_deref().unwrap_or("")),
            "fabric.demographic_regime" => Some(f.demographic_regime.as_deref().unwrap_or("")),
            "fabric.frontage_enclosure" => Some(f.frontage_enclosure.as_deref().unwrap_or("")),
            "fabric.era_regime" => Some(f.era_regime.as_deref().unwrap_or("")),
            "fabric.climate_biome" => Some(f.climate_biome.as_deref().unwrap_or("")),
            "fabric.utility_overhead" => Some(f.utility_overhead.as_deref().unwrap_or("")),
            "fabric.marking_convention" => Some(f.marking_convention.as_deref().unwrap_or("")),
            _ => None,
        };
        let Some(v) = val else { return true };
        let mut has_pos = false;
        let mut pos_ok = false;
        for x in vals {
            if let Some(neg) = x.strip_prefix('!') {
                if neg == v {
                    return false;
                }
            } else {
                has_pos = true;
                if x == v || (x == "*" && !v.is_empty()) {
                    pos_ok = true;
                }
            }
        }
        !has_pos || pos_ok
    })
}

fn sites_of(c: &Ctx, row: &Row, step: f64, placed: &BTreeMap<String, Vec<Site>>, keep: bool) -> Result<anchor::Sites> {
    if !meta_when_matches(c, &row.when) {
        let shape = if !row.with.is_empty() { Shape::Point } else { anchor::shape_of(&row.anchor).unwrap_or(Shape::Point) };
        return Ok(anchor::Sites { shape, list: vec![] });
    }
    let site_when: BTreeMap<String, Vec<String>> = row
        .when
        .iter()
        .filter(|(k, _)| !k.starts_with("fabric.") && !k.starts_with("meta."))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    if !row.with.is_empty() {
        let list = placed
            .get(&row.with)
            .map(|v| {
                v.iter()
                    .filter(|s| site_when.is_empty() || anchor::selects(s, &site_when))
                    .map(|s| {
                        let mut t = s.clone();
                        let along = gx::perp(s.dir);
                        t.p = gx::add(s.p, gx::add(gx::mul(along, row.beside[0]), gx::mul(s.dir, row.beside[1])));
                        t
                    })
                    .collect()
            })
            .unwrap_or_default();
        return Ok(anchor::Sites { shape: Shape::Point, list });
    }
    let need_tags = keep || row.attrs.values().any(|v| v.starts_with('@'));
    let a = Args { name: &row.anchor, step, offset: row.offset, opt: &row.at, when: Some(&site_when), need_tags };
    let mut s = anchor::sites(c.map, &a)?;
    let h = c.map.meta.half_size;
    if h > 0.0 {
        s.list.retain(|x| x.p.x.abs() <= h && x.p.y.abs() <= h);
    }
    Ok(s)
}

pub(crate) fn place_row(c: &mut Ctx, row: &Row, check: &mut Check, map_crowns: Option<&crate::lot::Crowns>, placed: &BTreeMap<String, Vec<Site>>, keep: bool) -> Result<Vec<Site>> {
    let label = format!("fill/place {}", row.name);
    if let Some((k, by)) = row.known_by.iter().find_map(|k| c.map.meta.known.get(k).map(|b| (k, b))) {
        c.ledger.observe(&format!("{label}: none filled, {k} mapped completely by {}", by.join(", ")), 1);
        return Ok(vec![]);
    }
    let blind = row.seen_by.as_ref().is_none_or(|s| s.gaps.iter().any(|g| c.ledger.gaps.contains_key(g)));
    let use_crowns = row.seen_by.as_ref().is_some_and(|s| s.crowns);
    let unseen = |q: gx::P| blind || (use_crowns && map_crowns.is_some_and(|k| k.hides(q)));
    let kinds = row.observed_kinds();
    let have = emit::existing(c.map, &row.emit, &kinds);
    let mut seen = Near::new(row.reach);
    let mut any = Near::new(row.reach);
    for h in &have {
        any.add(h.p);
        if h.observed {
            seen.add(h.p);
        }
    }
    let mut obs_h: Vec<f64> = have.iter().filter(|h| h.observed && h.height > 0.0).map(|h| h.height).collect();
    let mut obs_a: Vec<f64> = have.iter().filter(|h| h.observed && h.area > 0.0).map(|h| h.area).collect();
    let mut size = row.size;
    if size[2] <= 0.0 && obs_h.len() >= row.min_samples {
        size[2] = map::median(&mut obs_h).unwrap_or(size[2]);
    }
    if size[0] <= 0.0 && size[1] <= 0.0 && obs_a.len() >= row.min_samples {
        let side = map::median(&mut obs_a).unwrap_or(0.0).sqrt();
        size[0] = side;
        size[1] = side;
    }
    let static_shape = if !row.with.is_empty() { Some(Shape::Point) } else { anchor::shape_of(&row.anchor) };
    let skip_probe = seen.pts.is_empty()
        && (common::cited(c, &row.default).and_then(|d| common::num(&d.value)).is_none()
            || matches!(static_shape, Some(Shape::Line | Shape::Area)));
    let (probe_shape, probe_all_opt, n_obs, measured, group_share, groups_with) = if skip_probe {
        let shape = static_shape.unwrap_or(Shape::Point);
        (shape, None, 0usize, None, 0.0, std::collections::BTreeSet::new())
    } else {
        let probe_all = sites_of(c, row, row.probe, placed, keep)?;
        let filter_probe = row.seen_by.is_some() && !blind;
        let probe_list: Vec<&Site> = if filter_probe { probe_all.list.iter().filter(|s| !unseen(s.p)).collect() } else { probe_all.list.iter().collect() };
        let mut with_obs = vec![false; probe_list.len()];
        let mut n_obs = 0;
        if !seen.pts.is_empty() && !probe_list.is_empty() {
            let mut site_at = Near::new(row.reach);
            for s in &probe_list {
                site_at.add(s.p);
            }
            for q in &seen.pts {
                if let Some(&i) = site_at.within(*q, row.reach).first() {
                    with_obs[i] = true;
                    n_obs += 1;
                }
            }
        }
        let groups_with: std::collections::BTreeSet<usize> = probe_list.iter().zip(&with_obs).filter(|(_, o)| **o).map(|(s, _)| s.group).collect();
        let (measured, group_share) = match probe_all.shape {
            Shape::Point => {
                let n = probe_list.len();
                ((n > 0).then(|| with_obs.iter().filter(|x| **x).count() as f64 / n as f64), 1.0)
            }
            _ => {
                let w_with: f64 = probe_list.iter().filter(|s| groups_with.contains(&s.group)).map(|s| s.w).sum();
                let w_all: f64 = probe_list.iter().map(|s| s.w).sum();
                ((n_obs > 0).then(|| w_with / n_obs as f64), if w_all > 0.0 { w_with / w_all } else { 0.0 })
            }
        };
        let shape = probe_all.shape;
        (shape, Some(probe_all), n_obs, measured, group_share, groups_with)
    };
    let what = match probe_shape {
        Shape::Line => "spacing",
        Shape::Area => "area_per",
        Shape::Point => "share",
    };
    let Some(mut rate) = common::measured_or(c, &format!("{label}/{what}"), measured, n_obs, row.min_samples, &row.default) else {
        c.ledger.gap(&label, format!("{n_obs} observed (fewer than {}) and no cited default", row.min_samples));
        return Ok(vec![]);
    };
    let sigs = crate::signals::EnvSignals::from_ctx(c);
    let mut sig_tier: Option<crate::signals::Tier> = None;
    if n_obs < row.min_samples {
        if let Some((mul, stier)) = signal_density_multiplier(&sigs, row) {
            if mul <= 0.0 {
                return Ok(vec![]);
            }
            sig_tier = Some(stier);
            match probe_shape {
                Shape::Point => rate = (rate * mul).clamp(0.0, 0.98),
                Shape::Line | Shape::Area => rate = (rate / mul.max(0.15)).clamp(1.5, 5000.0),
            }
        }
    }
    if rate <= 0.0 {
        return Ok(vec![]);
    }
    if row.all_groups && probe_shape == Shape::Line {
        if let Some(def_rate) = common::cited(c, &row.default).and_then(|d| common::num(&d.value)) {
            rate = rate.min(def_rate * 1.25);
        }
    }
    let is_measured = n_obs >= row.min_samples;
    let group_share = if row.all_groups || !is_measured { 1.0 } else { group_share };
    let (sites, spacing) = match probe_shape {
        Shape::Line => (sites_of(c, row, rate, placed, keep)?, rate),
        Shape::Area => (sites_of(c, row, rate.sqrt(), placed, keep)?, rate.sqrt()),
        Shape::Point => (
            match probe_all_opt {
                Some(p) => p,
                None => sites_of(c, row, row.probe, placed, keep)?,
            },
            0.0,
        ),
    };
    let mut groups: BTreeMap<usize, bool> = BTreeMap::new();
    let mut gq = Quota::default();
    for s in &sites.list {
        groups.entry(s.group).or_insert_with(|| groups_with.contains(&s.group) || gq.yes(group_share));
    }
    let free: Vec<bool> = if any.pts.is_empty() {
        vec![true; sites.list.len()]
    } else {
        sites.list.iter().map(|s| !any.has_within(s.p, row.reach)).collect()
    };
    let point_share = if sites.shape == Shape::Point {
        let n = sites.list.len() as f64;
        let nfree = free.iter().filter(|x| **x).count() as f64;
        if nfree > 0.0 { ((rate * n - (n - nfree)) / nfree).clamp(0.0, 1.0) } else { 0.0 }
    } else {
        1.0
    };
    let mut kinds_mix = common::Dist::default();
    let mix: Vec<(String, f64)> = row.kinds.iter().map(|k| (k.clone(), emit::existing(c.map, &row.emit, std::slice::from_ref(k)).iter().filter(|x| x.observed).count() as f64)).collect();
    let observed_mix = mix.iter().any(|x| x.1 > 0.0);
    for (k, n) in &mix {
        kinds_mix.counts.insert(k.clone(), if observed_mix { *n } else { 1.0 });
    }
    let (mut q, mut out, mut placed_count, mut refused) = (Quota::default(), vec![], 0usize, BTreeMap::<String, usize>::new());
    let mut mine = Near::new(spacing.max(row.reach));
    for (s, f) in sites.list.iter().zip(&free) {
        if !groups.get(&s.group).copied().unwrap_or(false) || !*f || !unseen(s.p) {
            continue;
        }
        if sites.shape != Shape::Point && (any.has_within(s.p, spacing * 0.5) || mine.has_within(s.p, spacing * 0.5)) {
            continue;
        }
        if sites.shape == Shape::Point && !q.yes(point_share) {
            continue;
        }
        if matches!(row.emit.as_str(), "element" | "opening") && !row.on_top {
            if check.in_building(gx::add(s.p, gx::mul(s.dir, crate::check::def().object_radius)), 0.0) {
                *refused.entry("Building".into()).or_default() += 1;
                continue;
            }
            if row.emit == "element" && row.z <= 0.1 && check.on_carriageway(s.p, 0.25) {
                *refused.entry("Carriageway".into()).or_default() += 1;
                continue;
            }
            if row.emit == "element" && matches!(row.name.as_str(), "hose_reel" | "meter_box" | "wall_hydrant") {
                if let Some(fault) = check.fault(gx::add(s.p, gx::mul(s.dir, 0.2)), 0.45).filter(|f| !matches!(f, crate::check::Fault::Building)) {
                    *refused.entry(format!("{fault:?}")).or_default() += 1;
                    continue;
                }
                if let crate::anchor::Host::Wall { building, .. } = s.host {
                    let b = &c.map.buildings[building];
                    if emit::near_opening(b, s.p, size[0], row.z, size[2].max(0.4), 0.45) {
                        *refused.entry("Opening".into()).or_default() += 1;
                        continue;
                    }
                }
            }
        }
        let mut site = s.clone();
        let footprint_r = if size[0] > 0.0 || size[1] > 0.0 {
            0.5 * (size[0] * size[0] + size[1] * size[1]).sqrt()
        } else {
            0.0
        };
        let radius = if row.radius > 0.0 {
            row.radius
        } else if !row.allow_overlap && matches!(row.emit.as_str(), "prop" | "shrub" | "surface") {
            footprint_r.max(crate::check::def().object_radius)
        } else {
            0.0
        };
        let allow_walk = row.anchor == "street_edge";
        if row.name == "car" {
            if row.anchor == "kerb_parking" && s.tags.get("parking_regime").map(String::as_str) == Some("none") {
                *refused.entry("ParkingRegime".into()).or_default() += 1;
                continue;
            }
            if check.in_building(site.p, 0.95)
                || check.on_barrier(site.p, 0.8)
                || check.in_water(site.p, 0.8)
                || check.overlaps(site.p, 1.4)
                || (row.anchor != "kerb_parking" && check.on_carriageway(site.p, 0.65))
                || matches!(check.fault_with(site.p, 0.8, true), Some(crate::check::Fault::Door))
            {
                *refused.entry("CarClearance".into()).or_default() += 1;
                continue;
            }
        }
        if !row.unchecked {
            if row.allow_overlap {
                if let Some(e) = check.fault_with(site.p, radius, allow_walk).filter(|f| *f != crate::check::Fault::Object) {
                    *refused.entry(format!("{e:?}")).or_default() += 1;
                    continue;
                }
            } else if radius > 0.0 {
                if let Err(e) = check.claim_with(site.p, radius, allow_walk) {
                    let mut nudged = false;
                    let can_nudge = sites.shape == Shape::Line || (row.anchor == "frontage" && row.at.get("at").and_then(|v| v.as_str()) == Some("kerb"));
                    if can_nudge && matches!(e, crate::check::Fault::Path | crate::check::Fault::Object | crate::check::Fault::Door) {
                        let tangent = gx::perp(site.dir);
                        for delta in [2.5, -2.5, 5.0, -5.0] {
                            let cand = gx::add(s.p, gx::mul(tangent, delta));
                            let spaced = sites.shape == Shape::Point || (!any.has_within(cand, spacing * 0.45) && !mine.has_within(cand, spacing * 0.45));
                            if spaced && check.claim_with(cand, radius, allow_walk).is_ok() {
                                site.p = cand;
                                nudged = true;
                                break;
                            }
                        }
                    }
                    if !nudged {
                        *refused.entry(format!("{e:?}")).or_default() += 1;
                        continue;
                    }
                }
            }
        }
        let kind = if row.kinds.is_empty() { row.name.clone() } else { kinds_mix.draw().unwrap_or_else(|| row.name.clone()) };
        if emit::put(c.map, row, size, &kind, &site) {
            if row.name == "car" {
                check.take(site.p, 1.4);
            }
            if sites.shape != Shape::Point {
                mine.add(site.p);
            }
            placed_count += 1;
            if keep {
                out.push(site);
            }
        }
    }
    c.ledger.infer(&format!("{label}: placed ({}, {n_obs} observed)", if is_measured { "measured" } else { "cited default" }), placed_count);
    let prov_tier = if is_measured {
        crate::signals::Tier::SiteObservedDist
    } else if let Some(st) = sig_tier {
        st
    } else if row.when.keys().any(|k| k.starts_with("fabric.") || k.starts_with("meta.")) {
        crate::signals::Tier::FabricPrior
    } else {
        crate::signals::Tier::GlobalDefault
    };
    crate::signals::record_provenance(c.ledger, "place", &row.name, prov_tier, placed_count);
    for (why, n) in refused {
        c.ledger.observe(&format!("{label}: sites refused by check ({why})"), n);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::check::Fault;
    use map::layers::Element;
    use map::ledger::Ledger;
    use map::schema::{Barrier, Building, Lot, Map, Meta, Surface};

    #[test]
    fn no_yard_object_double_spawn_and_check_rejects_barrier_pool_element_and_concrete() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap();
        map::defs::init(root);
        let mut m = Map {
            meta: Meta { half_size: 40.0, ..Meta::default() },
            buildings: vec![Building {
                id: 1,
                class: "house".into(),
                rings: vec![vec![[0.0, 0.0], [8.0, 0.0], [8.0, 8.0], [0.0, 8.0], [0.0, 0.0]]],
                elements: vec![Element { kind: "porch".into(), p: [4.0, 0.0], dir: [0.0, -1.0], z: 0.0, size: [3.0, 2.0, 2.6], ..Default::default() }],
                ..Default::default()
            }],
            barriers: vec![Barrier {
                kind: "fence".into(),
                form: "panel".into(),
                material: "wood".into(),
                line: vec![[12.0, 0.0], [12.0, 10.0]],
                height: 1.8,
                ..Default::default()
            }],
            surfaces: vec![
                Surface { kind: "pool".into(), rings: vec![vec![[20.0, 0.0], [26.0, 0.0], [26.0, 4.0], [20.0, 4.0], [20.0, 0.0]]], ..Default::default() },
                Surface { kind: "concrete".into(), rings: vec![vec![[-10.0, -4.0], [10.0, -4.0], [10.0, -2.5], [-10.0, -2.5], [-10.0, -4.0]]], ..Default::default() },
            ],
            lots: vec![Lot {
                id: 0,
                rings: vec![vec![[-5.0, -2.0], [11.5, -2.0], [11.5, 22.0], [-5.0, 22.0], [-5.0, -2.0]]],
                land_use: "residential".into(),
                house: Some(1),
                buildings: vec![0],
                frontage: vec![vec![[-5.0, -2.0], [11.5, -2.0]]],
                ..Default::default()
            }],
            ..Default::default()
        };
        let check = Check::new(&m);
        assert_eq!(check.fault(gx::P { x: 4.0, y: -1.0 }, 0.3), Some(Fault::Building));
        assert_eq!(check.fault(gx::P { x: 11.4, y: 5.0 }, 1.5), Some(Fault::Barrier));
        assert_eq!(check.fault(gx::P { x: 23.0, y: 2.0 }, 0.5), Some(Fault::Water));
        assert_eq!(check.fault(gx::P { x: 0.0, y: -3.2 }, 0.3), Some(Fault::Path));

        let row = Row {
            name: "bbq".into(),
            kinds: vec![],
            emit: "prop".into(),
            anchor: "back_yard".into(),
            at: Default::default(),
            when: Default::default(),
            observed: vec![],
            reach: 5.0,
            probe: 2.0,
            min_samples: 10,
            default: vec![Cited { value: toml::Value::Float(1.0), source: "test".into(), coverage: vec![] }],
            radius: 0.0,
            unchecked: false,
            allow_overlap: false,
            all_groups: false,
            size: [0.65, 0.65, 0.95],
            z: 0.0,
            on_top: false,
            offset: 0.0,
            yaw: String::new(),
            attrs: Default::default(),
            with: String::new(),
            beside: [0.0, 0.0],
            seen_by: None,
            known_by: vec![],
            signal: String::new(),
            why: "test".into(),
        };
        let mut ledger = Ledger::default();
        let mut check = Check::new(&m);
        let mut ctx = Ctx { map: &mut m, area: None, ledger: &mut ledger, country: Some("USA".into()) };
        place_row(&mut ctx, &row, &mut check, None, &BTreeMap::new(), false).expect("place_row succeeds");
        assert!(!m.props.is_empty(), "expected bbq prop to be placed");
        assert!(m.yard_objects.is_empty(), "must not double-spawn into yard_objects");
    }

    #[test]
    fn roadside_poles_upgrade_to_lamps_and_street_lamps_place_on_sidewalks() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap();
        map::defs::init(root);
        let mut m = Map {
            streets: vec![map::schema::Street {
                name: "Rue".into(),
                class: "secondary".into(),
                line: vec![[-60.0, 0.0], [60.0, 0.0]],
                half: [3.5, 3.5],
                sidewalk: [2.0, 2.0],
                lanes: 2,
                ..Default::default()
            }],
            surfaces: vec![Surface {
                kind: "walk".into(),
                rings: vec![vec![[-60.0, 3.5], [60.0, 3.5], [60.0, 5.5], [-60.0, 5.5], [-60.0, 3.5]]],
                ..Default::default()
            }],
            props: vec![map::schema::Prop {
                kind: "pole".into(),
                p: [-45.0, 4.1],
                yaw: 0.0,
                height: 8.2,
                text: String::new(),
                source: "lidar".into(),
                inferred: false,
                attrs: Default::default(),
                filled_by: String::new(),
            }],
            ..Default::default()
        };
        let mut ledger = Ledger::default();
        let mut ctx = Ctx { map: &mut m, area: None, ledger: &mut ledger, country: Some("FRA".into()) };
        run(&mut ctx).expect("place::run succeeds");
        assert_eq!(m.props[0].kind, "street_lamp", "roadside pole should upgrade to street_lamp");
        let n_lamps = m.props.iter().filter(|p| p.kind == "street_lamp").count();
        assert!(n_lamps >= 2, "expected street lamps placed along sidewalks, got {n_lamps}");
    }

    #[test]
    fn stop_faces_closest_road_even_when_projection_is_far_along_it() {
        map::defs::init(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap());
        let road = |line| map::schema::Street { line, class: "residential".into(), half: [3.0; 2], ..Default::default() };
        let mut m = Map {
            meta: Meta { half_size: 100.0, ..Default::default() },
            streets: vec![road(vec![[0.0, 15.0], [40.0, 15.0]]), road(vec![[-4.0, -80.0], [-4.0, 40.0]])],
            props: vec![map::schema::Prop {
                kind: "bus_stop".into(), p: [0.0; 2], yaw: 0.0, height: 1.0, text: String::new(),
                source: "osm".into(), inferred: true, filled_by: String::new(), attrs: Default::default(),
            }],
            ..Default::default()
        };
        let mut ledger = Ledger::default();
        let mut check = Check::new(&m);
        let mut ctx = Ctx { map: &mut m, area: None, ledger: &mut ledger, country: None };
        place_transit_stops(&mut ctx, &mut check);
        assert!((m.props[0].yaw + std::f64::consts::FRAC_PI_2).abs() < 1e-6);
    }

    #[test]
    fn lot_facts_and_stage1_signals_drive_place() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap();
        map::defs::init(root);
        let mut m = Map {
            meta: Meta { half_size: 50.0, ..Meta::default() },
            streets: vec![map::schema::Street {
                id: 1,
                name: "Elm".into(),
                class: "residential".into(),
                line: vec![[-40.0, -14.0], [40.0, -14.0]],
                half: [3.5, 3.5],
                sidewalk: [1.5, 1.5],
                lanes: 2,
                parking_regime: Some("parallel_unmarked".into()),
                ..Default::default()
            }],
            buildings: vec![Building {
                id: 1,
                class: "house".into(),
                rings: vec![vec![[-4.0, -4.0], [4.0, -4.0], [4.0, 4.0], [-4.0, 4.0], [-4.0, -4.0]]],
                base: 0.0,
                eave: 6.0,
                ..Default::default()
            }],
            lots: vec![Lot {
                id: 0,
                rings: vec![vec![[-16.0, -9.0], [16.0, -9.0], [16.0, 22.0], [-16.0, 22.0], [-16.0, -9.0]]],
                land_use: "residential".into(),
                house: Some(1),
                buildings: vec![0],
                frontage: vec![vec![[-16.0, -9.0], [16.0, -9.0]]],
                facts: BTreeMap::from([
                    ("pools".into(), "1".into()),
                    ("decks".into(), "1".into()),
                    ("sheds".into(), "1".into()),
                    ("waste_days".into(), "Mon".into()),
                    ("recycling_days".into(), "Thu".into()),
                ]),
                ..Default::default()
            }],
            ..Default::default()
        };
        m.meta.rates.insert("cars_per_household".into(), (1.8, "census".into()));
        m.meta.rates.insert("lidar_mid_veg".into(), (0.85, "lidar".into()));
        m.meta.rates.insert("soil_clay".into(), (420.0, "soilgrids".into()));
        let area = map::area::ObservedArea {
            transit: vec![map::schema::TransitStop {
                p: [15.0, -10.5],
                name: "Elm St".into(),
                mode: "bus".into(),
                routes: "10,22".into(),
                headways: vec![[10.0, 12.0, 15.0]],
                source: "gtfs".into(),
            }],
            ..Default::default()
        };
        let mut ledger = Ledger::default();
        let mut ctx = Ctx { map: &mut m, area: Some(&area), ledger: &mut ledger, country: Some("USA".into()) };
        run(&mut ctx).expect("place::run with signals succeeds");
        assert!(m.surfaces.iter().any(|s| s.kind == "pool"), "expected pool synthesized from lot.facts");
        assert!(m.surfaces.iter().any(|s| s.kind == "deck"), "expected deck synthesized from lot.facts");
        assert!(m.props.iter().any(|p| p.kind == "shed"), "expected shed synthesized from lot.facts");
        assert!(m.props.iter().any(|p| p.kind == "wheelie_bin"), "expected waste bin synthesized");
        assert!(m.props.iter().any(|p| p.kind == "recycling"), "expected recycling bin synthesized");
        assert!(m.props.iter().any(|p| p.kind == "bus_stop" && !p.bus_shelter()), "expected transit bus_stop placed");
        assert!(m.props.iter().any(|p| p.kind == "shelter" && p.bus_shelter()), "expected high-frequency transit shelter placed");
    }

    #[test]
    fn kerbside_parked_cars_respect_driving_side_and_clearances() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap();
        map::defs::init(root);
        let mut m = Map {
            meta: Meta { half_size: 80.0, driving_side: "left".into(), ..Meta::default() },
            streets: vec![
                map::schema::Street {
                    id: 1,
                    name: "High St".into(),
                    class: "residential".into(),
                    line: vec![[-60.0, 0.0], [60.0, 0.0]],
                    half: [3.2, 3.2],
                    sidewalk: [1.5, 1.5],
                    lanes: 2,
                    parking_regime: Some("parallel_unmarked".into()),
                    ..Default::default()
                },
                map::schema::Street {
                    id: 2,
                    name: "NoPark".into(),
                    class: "residential".into(),
                    line: vec![[-60.0, 30.0], [60.0, 30.0]],
                    half: [3.5, 3.5],
                    lanes: 2,
                    parking_regime: Some("none".into()),
                    ..Default::default()
                },
            ],
            props: vec![map::schema::Prop {
                kind: "bus_stop".into(),
                p: [0.0, 4.0],
                yaw: 0.0,
                height: 2.7,
                text: String::new(),
                source: "osm".into(),
                inferred: false,
                attrs: Default::default(),
                filled_by: String::new(),
            }],
            ..Default::default()
        };
        let mut ledger = Ledger::default();
        let mut ctx = Ctx { map: &mut m, area: None, ledger: &mut ledger, country: None };
        run(&mut ctx).expect("place::run succeeds");
        let cars: Vec<_> = m.props.iter().filter(|p| p.kind == "car").collect();
        assert!(!cars.is_empty(), "expected kerbside parked cars on left-hand residential street");
        for car in &cars {
            assert!(car.attrs.contains_key("length") && car.attrs.contains_key("width"));
            assert!((car.p[1] - 30.0).abs() > 4.0, "must not park on parking_regime=none street");
            assert!(car.p[0].hypot(car.p[1] - 4.0) >= 7.5, "must stay clear of bus stop");
            assert!(car.p[1] > 0.0, "left-hand primary kerb is side 0 (+y)");
        }
    }
}
