use serde::Deserialize;
use sim::map::{centroid, point_in_polygon as inside, AreaKind, BuildingKind, MapData, RoomKind, Vec2, YardKind};
use std::sync::OnceLock;

#[derive(Deserialize)]
struct Tree {
    f: Vec<i32>,
    t: Vec<f64>,
    m: Vec<u8>,
    l: Vec<usize>,
    r: Vec<usize>,
    v: Vec<f64>,
}

#[derive(Deserialize)]
struct Gbdt {
    features: Vec<String>,
    classes: Vec<String>,
    baseline: Vec<f64>,
    trees: Vec<Vec<Tree>>,
}

const PRIORS_FEATS: &[&str] = &[
    "floor_m2", "footprint_m2", "storeys", "lot_m2", "lot_cover",
    "year_built", "lat", "lon", "abs_lat", "is_us",
    "is_detached", "is_terrace", "is_apartment",
    "clim_mean_temp", "clim_min_temp", "clim_max_temp",
    "clim_precip_yr", "clim_humidity", "clim_frost_mo", "clim_arid",
];

impl Gbdt {
    fn raw_with(&self, names: &[&str], row: &[f32]) -> Vec<f64> {
        let x: Vec<f32> = self.features.iter().map(|n| names.iter().position(|f| f == n).map_or(f32::NAN, |i| row[i])).collect();
        let mut out = self.baseline.clone();
        for it in &self.trees {
            for (k, t) in it.iter().enumerate() {
                let mut n = 0usize;
                while t.f[n] >= 0 {
                    let v = x.get(t.f[n] as usize).copied().unwrap_or(f32::NAN) as f64;
                    let left = if v.is_nan() { t.m[n] != 0 } else { v <= t.t[n] };
                    n = if left { t.l[n] } else { t.r[n] };
                }
                out[k] += t.v[n];
            }
        }
        out
    }

    fn reg(&self, row: &[f32]) -> f32 {
        self.raw_with(PRIORS_FEATS, row).first().copied().unwrap_or(0.0) as f32
    }

    fn prob_yes(&self, row: &[f32]) -> f32 {
        let raw = self.raw_with(PRIORS_FEATS, row);
        if raw.len() == 1 {
            let p = 1.0 / (1.0 + (-raw[0]).exp());
            if self.classes.last().is_some_and(|c| c == "1" || c == "yes") { p as f32 } else { (1.0 - p) as f32 }
        } else {
            let mx = raw.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            let ex: Vec<f64> = raw.iter().map(|v| (v - mx).exp()).collect();
            let sum: f64 = ex.iter().sum();
            let idx = self.classes.iter().position(|c| c == "1" || c == "yes").unwrap_or(raw.len() - 1);
            (ex[idx] / sum.max(1e-12)) as f32
        }
    }
}

#[derive(Deserialize)]
struct Models {
    bedrooms: Gbdt,
    bathrooms: Gbdt,
    has_basement: Gbdt,
}

#[derive(Deserialize)]
struct Stats {
    open_plan_rate: f32,
}

#[derive(Deserialize)]
struct PriorsDoc {
    models: Models,
    stats: Stats,
}

#[derive(Clone)]
pub struct Template {
    pub source: String,
    pub aspect: f32,
    pub bedrooms: usize,
    pub has_garage: bool,
    pub open_plan: bool,
    pub rooms: Vec<(RoomKind, f32, f32, f32, f32)>,
}

#[derive(Deserialize)]
struct RawTemplate {
    source: String,
    aspect: f32,
    bedrooms: usize,
    has_garage: bool,
    open_plan: bool,
    rooms: Vec<(String, f32, f32, f32, f32)>,
}

#[derive(Deserialize)]
struct TemplatesDoc {
    templates: Vec<RawTemplate>,
}

fn parse_room_kind(s: &str) -> RoomKind {
    match s {
        "Hall" => RoomKind::Hall,
        "Living" => RoomKind::Living,
        "Kitchen" => RoomKind::Kitchen,
        "Dining" => RoomKind::Dining,
        "Bedroom" => RoomKind::Bedroom,
        "Bathroom" => RoomKind::Bathroom,
        "Storage" => RoomKind::Storage,
        "Utility" => RoomKind::Utility,
        "Office" => RoomKind::Office,
        "GarageBay" => RoomKind::GarageBay,
        _ => RoomKind::Storage,
    }
}

fn priors() -> Option<&'static PriorsDoc> {
    static P: OnceLock<Option<PriorsDoc>> = OnceLock::new();
    P.get_or_init(|| serde_json::from_str(include_str!("../models/interior_priors.json")).ok()).as_ref()
}

fn templates() -> &'static [Template] {
    static T: OnceLock<Vec<Template>> = OnceLock::new();
    T.get_or_init(|| {
        let Ok(doc) = serde_json::from_str::<TemplatesDoc>(include_str!("../models/interior_templates.json")) else {
            return Vec::new();
        };
        doc.templates
            .into_iter()
            .map(|r| Template {
                source: r.source,
                aspect: r.aspect,
                bedrooms: r.bedrooms,
                has_garage: r.has_garage,
                open_plan: r.open_plan,
                rooms: r.rooms.into_iter().map(|(k, a, b, c, d)| (parse_room_kind(&k), a, b, c, d)).collect(),
            })
            .collect()
    })
}

#[derive(Clone, Copy, Debug)]
pub struct Prediction {
    pub bedrooms: usize,
    pub bathrooms: usize,
    pub p_basement: f32,
    pub open_plan_rate: f32,
}

pub fn predict(
    floor_m2: f32,
    footprint_m2: f32,
    storeys: usize,
    lot_m2: Option<f32>,
    year: u16,
    lat: f32,
    lon: f32,
    is_us: bool,
    kind: BuildingKind,
    climate: Option<&area::Climate>,
) -> Option<Prediction> {
    let doc = priors()?;
    let lot = lot_m2.filter(|v| *v > 10.0).unwrap_or(f32::NAN);
    let cover = if lot.is_finite() { footprint_m2 / lot.max(1.0) } else { f32::NAN };
    let yr = if (1750..=2026).contains(&year) { year as f32 } else { f32::NAN };
    let (mt, mn, mx, pr, hu, fr, ar) = match climate {
        Some(c) => (c.mean_temp_c, c.min_temp_c, c.max_temp_c, c.precip_mm_yr, c.humidity_pct, c.frost_months as f32, if c.arid { 1.0 } else { 0.0 }),
        None => (f32::NAN, f32::NAN, f32::NAN, f32::NAN, f32::NAN, f32::NAN, f32::NAN),
    };
    let row = [
        floor_m2,
        footprint_m2,
        storeys.max(1) as f32,
        lot,
        cover,
        yr,
        lat,
        lon,
        lat.abs(),
        if is_us { 1.0 } else { 0.0 },
        if kind == BuildingKind::House { 1.0 } else { 0.0 },
        if kind == BuildingKind::Terrace { 1.0 } else { 0.0 },
        if kind == BuildingKind::Apartments { 1.0 } else { 0.0 },
        mt,
        mn,
        mx,
        pr,
        hu,
        fr,
        ar,
    ];
    let beds = doc.models.bedrooms.reg(&row).round().clamp(1.0, 6.0) as usize;
    let baths = doc.models.bathrooms.reg(&row).round().clamp(1.0, 5.0) as usize;
    let p_basement = doc.models.has_basement.prob_yes(&row).clamp(0.02, 0.95);
    Some(Prediction {
        bedrooms: beds,
        bathrooms: baths,
        p_basement,
        open_plan_rate: doc.stats.open_plan_rate,
    })
}

pub fn pick_template(aspect: f32, bedrooms: usize, has_garage: bool, prefer_flat: bool, pick_idx: usize) -> Option<&'static Template> {
    let all = templates();
    if all.is_empty() {
        return None;
    }
    let mut scored: Vec<(f32, &Template)> = all
        .iter()
        .map(|t| {
            let da = (aspect.max(0.25) / t.aspect.max(0.25)).ln().abs() * 2.0;
            let db = (bedrooms as f32 - t.bedrooms as f32).abs() * 0.9;
            let dg = if t.has_garage == has_garage { 0.0 } else { 2.5 };
            let df = if prefer_flat == (t.source == "msd") { 0.0 } else { 0.4 };
            (da + db + dg + df, t)
        })
        .collect();
    scored.sort_by(|a, b| a.0.total_cmp(&b.0));
    let pool = scored.len().min(3);
    Some(scored[pick_idx % pool].1)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Front,
    Rear,
    Left,
    Right,
}

#[derive(Clone, Copy, Debug)]
pub struct Surroundings {
    pub lot_m2: Option<f32>,
    pub has_detached_garage: bool,
    pub driveway_side: Option<Side>,
    pub backyard_side: Option<Side>,
    pub backyard_anchor: Option<Vec2>,
}

pub fn surroundings(map: &MapData, bi: usize, o: Vec2, u: Vec2, v: Vec2, w: f32, d: f32) -> Surroundings {
    let b = &map.buildings[bi];
    let c = centroid(&b.footprint);
    let lot = map.lots.iter().find(|l| inside(c, &l.outline));
    let lot_m2 = lot.map(|l| sim::map::signed_area(&l.outline).abs());
    let has_detached_garage = map.has_detached_garage(bi);
    let to_world = |s: f32, t: f32| o + u * s + v * t;
    let side_probes = [
        (Side::Front, to_world(w * 0.5, -1.2), -v),
        (Side::Rear, to_world(w * 0.5, d + 1.2), v),
        (Side::Left, to_world(-1.2, d * 0.5), -u),
        (Side::Right, to_world(w + 1.2, d * 0.5), u),
    ];
    let driveway_side = {
        let mut best: Option<(bool, f32, Side)> = None;
        for y in map.yard_objects.iter().filter(|y| y.kind == YardKind::Driveway) {
            let obs = y.source != sim::map::Source::Generated;
            for &(side, p, _) in &side_probes {
                let dd = if inside(p, &y.outline) {
                    0.0
                } else {
                    sim::map::dist_to_boundary(&y.outline, p)
                };
                if dd < 3.5 && best.is_none_or(|(b_obs, b_dd, _)| (obs, -dd) > (b_obs, -b_dd)) {
                    best = Some((obs, dd, side));
                }
            }
        }
        best.map(|b| b.2)
    };
    let mut backyard_side = None;
    let mut backyard_anchor = None;
    let mut best_yard = 0.0f32;
    for &(side, base, out) in &side_probes {
        if side == Side::Front {
            continue;
        }
        let mut score = if side == Side::Rear { 1.5 } else { 0.6 };
        let mut open = 0.0f32;
        for step in [1.2f32, 2.5, 4.0, 6.0] {
            let q = base + out * (step - 1.2);
            let in_other_bld = map.buildings.iter().enumerate().any(|(j, ob)| j != bi && inside(q, &ob.footprint));
            if in_other_bld {
                break;
            }
            if lot.is_some_and(|l| inside(q, &l.outline)) {
                open += 1.0;
            }
        }
        score += open * 1.2;
        let mut patio_pt = None;
        for y in map.yard_objects.iter().filter(|y| matches!(y.kind, YardKind::Patio | YardKind::Deck | YardKind::Pool | YardKind::Porch)) {
            let near = inside(base, &y.outline) || y.outline.iter().any(|q| q.dist(base) < 3.0);
            if near {
                score += match y.kind {
                    YardKind::Patio | YardKind::Deck => 6.0,
                    YardKind::Pool => 3.5,
                    _ => 1.5,
                };
                if matches!(y.kind, YardKind::Patio | YardKind::Deck) && patio_pt.is_none() {
                    patio_pt = Some(centroid(&y.outline));
                }
            }
        }
        for a in map.areas.iter().filter(|a| matches!(a.kind, AreaKind::Yard | AreaKind::Grass)) {
            if inside(base, &a.polygon) {
                score += 1.0;
            }
        }
        if (open > 0.0 || patio_pt.is_some()) && score > best_yard {
            best_yard = score;
            backyard_side = Some(side);
            backyard_anchor = patio_pt.or(Some(base));
        }
    }
    Surroundings {
        lot_m2,
        has_detached_garage,
        driveway_side,
        backyard_side,
        backyard_anchor,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn real_estate_priors_and_templates_load_and_vary_with_size_and_region() {
        let warm = area::Climate { mean_temp_c: 18.0, min_temp_c: 8.0, max_temp_c: 29.0, precip_mm_yr: 380.0, humidity_pct: 62.0, frost_months: 0, arid: true, ..Default::default() };
        let cold = area::Climate { mean_temp_c: 9.5, min_temp_c: -7.5, max_temp_c: 27.0, precip_mm_yr: 1180.0, humidity_pct: 71.0, frost_months: 4, arid: false, ..Default::default() };
        let small = predict(70.0, 70.0, 1, Some(300.0), 1970, 34.0, -118.2, true, BuildingKind::House, Some(&warm)).unwrap();
        let big = predict(260.0, 130.0, 2, Some(900.0), 1995, 42.3, -71.2, true, BuildingKind::House, Some(&cold)).unwrap();
        assert!(big.bedrooms > small.bedrooms, "small={small:?} big={big:?}");
        assert!(big.bathrooms >= small.bathrooms, "small={small:?} big={big:?}");
        assert!(big.p_basement > small.p_basement, "northeast big house should have higher basement prob than LA small house: small={small:?} big={big:?}");
        let offline = predict(260.0, 130.0, 2, Some(900.0), 1995, 42.3, -71.2, true, BuildingKind::House, None).unwrap();
        assert!(offline.bedrooms >= 3);
        let tpl = pick_template(1.2, 3, false, false, 0).unwrap();
        assert!(!tpl.rooms.is_empty());
    }

    #[test]
    fn surroundings_detects_driveway_and_patio_sides() {
        let mut m = MapData { width: 80.0, height: 80.0, ..Default::default() };
        m.buildings.push(sim::map::Building::new(
            BuildingKind::House,
            vec![Vec2::new(30.0, 30.0), Vec2::new(42.0, 30.0), Vec2::new(42.0, 40.0), Vec2::new(30.0, 40.0)],
            6.0,
        ));
        m.lots.push(sim::map::Lot {
            outline: vec![Vec2::new(24.0, 22.0), Vec2::new(50.0, 22.0), Vec2::new(50.0, 52.0), Vec2::new(24.0, 52.0)],
            residential: true,
            year_built: 1998,
            storeys: 0.0,
        });
        m.yard_objects.push(sim::map::YardObject {
            kind: YardKind::Driveway,
            outline: vec![Vec2::new(42.0, 22.0), Vec2::new(46.0, 22.0), Vec2::new(46.0, 38.0), Vec2::new(42.0, 38.0)],
            height_m: 0.0,
            source: sim::map::Source::Aerial,
            colour: None,
            surface: None,
        });
        m.yard_objects.push(sim::map::YardObject {
            kind: YardKind::Patio,
            outline: vec![Vec2::new(33.0, 40.0), Vec2::new(39.0, 40.0), Vec2::new(39.0, 45.0), Vec2::new(33.0, 45.0)],
            height_m: 0.0,
            source: sim::map::Source::Aerial,
            colour: None,
            surface: None,
        });
        let s = surroundings(&m, 0, Vec2::new(30.0, 30.0), Vec2::new(1.0, 0.0), Vec2::new(0.0, 1.0), 12.0, 10.0);
        assert_eq!(s.driveway_side, Some(Side::Right));
        assert_eq!(s.backyard_side, Some(Side::Rear));
        assert!(s.backyard_anchor.is_some());
        assert!(!s.has_detached_garage);
    }
}
