use crate::Ctx;
use anyhow::Result;
use geo::MultiPolygon;
use map::gx;
use map::layers::{Interior, Level};
use map::schema::Building;
use serde::Deserialize;
use std::collections::BTreeMap;

pub const NAME: &str = "interior/levels";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    pub no_interior: Vec<String>,
    pub wall: BTreeMap<String, f64>,
    pub slab: f64,
    pub min_clear: f64,
    pub basement_clear: f64,
    pub crawl_min: f64,
    pub attic_min: f64,
    pub min_width: f64,
    pub miter_min_angle: f64,
    pub basement_min_samples: usize,
    pub basement_default: Vec<crate::common::Cited>,
    pub basement_default_for: Vec<String>,
}

impl Def {
    pub fn load() -> Result<Def> {
        map::defs::load("fill/interior/levels")
    }

    pub fn wall_of(&self, material: &str) -> f64 {
        self.wall.get(material).or(self.wall.get("default")).copied().unwrap_or_default()
    }
}

struct Volume {
    poly: MultiPolygon,
    base: f64,
    eave: f64,
    ridge: f64,
    roof: String,
    roof_dir: [f64; 2],
}

fn volumes(b: &Building) -> Vec<Volume> {
    let foot = gx::poly_of(&b.rings);
    if b.parts.is_empty() {
        return vec![Volume {
            poly: foot,
            base: b.base,
            eave: b.eave,
            ridge: b.ridge.max(b.eave),
            roof: b.roof.clone(),
            roof_dir: b.roof_dir,
        }];
    }
    b.parts
        .iter()
        .filter_map(|p| {
            let poly = gx::clean(gx::inter(&gx::poly_of(&p.rings), &foot));
            let roof = if p.roof.is_empty() { b.roof.clone() } else { p.roof.clone() };
            let roof_dir = if p.roof_dir == [0.0, 0.0] { b.roof_dir } else { p.roof_dir };
            (!poly.0.is_empty()).then_some(Volume { poly, base: p.base, eave: p.eave, ridge: p.ridge.max(p.eave), roof, roof_dir })
        })
        .collect()
}

pub fn storeys(walls: f64, stated: f64, d: &Def) -> (usize, f64) {
    let n = stated.round().max(1.0) as usize;
    let fit = ((walls / (d.min_clear + d.slab)).floor() as usize).max(1);
    let n = n.min(fit);
    (n, walls / n as f64)
}

fn basement_shares(c: &mut Ctx, d: &Def) -> BTreeMap<String, f64> {
    let mut n: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for b in &c.map.buildings {
        if let Some(u) = b.levels_underground {
            let e = n.entry(b.class.clone()).or_default();
            e.0 += 1;
            e.1 += (u >= 1.0) as usize;
        }
    }
    let mut out = BTreeMap::new();
    for (class, (stating, with)) in n {
        if stating >= d.basement_min_samples {
            let s = with as f64 / stating as f64;
            c.ledger.param(&format!("interior.basement_share.{class}"), serde_json::json!(s), true, stating);
            out.insert(class, s);
        }
    }
    out
}

fn roof_envelope(v: &Volume, z_env: f64, d: &Def) -> MultiPolygon {
    if z_env <= v.eave || v.ridge <= v.eave + 0.05 || v.roof == "flat" {
        return v.poly.clone();
    }
    let t = ((z_env - v.eave) / (v.ridge - v.eave)).clamp(0.0, 1.0);
    if t >= 0.92 {
        return MultiPolygon(vec![]);
    }
    let rings = gx::rings_of(&v.poly);
    let Some((center, u, _, half_short)) = gx::obb(&v.poly) else {
        return v.poly.clone();
    };
    let _ = rings;
    if half_short <= 0.1 {
        return MultiPolygon(vec![]);
    }
    if matches!(v.roof.as_str(), "gabled" | "gambrel" | "saltbox" | "half-hipped") {
        let dl = v.roof_dir[0].hypot(v.roof_dir[1]);
        let rdir = if dl > 1e-6 { gx::P { x: v.roof_dir[0] / dl, y: v.roof_dir[1] / dl } } else { u };
        let across = gx::perp(rdir);
        let pts: Vec<gx::P> = v.poly.0.iter().flat_map(|p| p.exterior().0.iter().copied()).collect();
        let (mut alo, mut ahi) = (f64::INFINITY, f64::NEG_INFINITY);
        let (mut slo, mut shi) = (f64::INFINITY, f64::NEG_INFINITY);
        for q in &pts {
            let dp = gx::sub(*q, center);
            let a = gx::dot(dp, across);
            let s = gx::dot(dp, rdir);
            alo = alo.min(a);
            ahi = ahi.max(a);
            slo = slo.min(s);
            shi = shi.max(s);
        }
        let amid = 0.5 * (alo + ahi);
        let ahalf = 0.5 * (ahi - alo) * (1.0 - t);
        if ahalf <= 0.1 {
            return MultiPolygon(vec![]);
        }
        let strip = gx::strip(&[
            gx::add(center, gx::add(gx::mul(across, amid), gx::mul(rdir, slo - 1.0))),
            gx::add(center, gx::add(gx::mul(across, amid), gx::mul(rdir, shi + 1.0))),
        ], ahalf, ahalf);
        return gx::clean(gx::inter(&v.poly, &strip));
    }
    offset(&v.poly, -t * half_short, d)
}

fn floor(vs: &[Volume], lo: f64, hi: f64, top: impl Fn(&Volume) -> f64, roof_z: Option<f64>, wall: f64, d: &Def, doors: &[map::schema::Pt]) -> MultiPolygon {
    let reach: Vec<MultiPolygon> = vs
        .iter()
        .filter(|v| v.base <= lo && top(v) >= hi)
        .filter_map(|v| {
            let poly = match roof_z {
                Some(rz) => roof_envelope(v, rz, d),
                None => v.poly.clone(),
            };
            (!poly.0.is_empty()).then_some(poly)
        })
        .collect();
    let all = gx::union_all(&reach);
    if all.0.is_empty() {
        return all;
    }
    let inner = offset(&all, -wall, d);
    let opened = offset(&offset(&inner, -d.min_width / 2.0, d), d.min_width / 2.0, d);
    let mut clean_opened = gx::clean(gx::inter(&opened, &inner));
    if clean_opened.0.len() > inner.0.len() || (clean_opened.0.is_empty() && !inner.0.is_empty()) {
        let half_corr = (d.min_width * 0.3).max(0.35);
        let soft = offset(&offset(&inner, -half_corr, d), half_corr, d);
        let clean_soft = gx::clean(gx::inter(&soft, &inner));
        if !clean_soft.0.is_empty() && clean_soft.0.len() <= clean_opened.0.len() {
            clean_opened = clean_soft;
        }
    }
    if !doors.is_empty() && !inner.0.is_empty() {
        use geo::{Distance, Euclidean};
        let mut keep = vec![];
        for &dp in doors {
            let gp = geo::Point(gx::P { x: dp[0], y: dp[1] });
            if clean_opened.0.is_empty() || Euclidean.distance(&gp, &clean_opened) > 0.49 {
                for poly in &inner.0 {
                    let mp = gx::mp(poly.clone());
                    if Euclidean.distance(&gp, &mp) <= 0.49 {
                        keep.push(mp);
                    }
                }
            }
        }
        if !keep.is_empty() {
            keep.push(clean_opened);
            clean_opened = gx::clean(gx::union_all(&keep));
        }
    }
    clean_opened
}

fn offset(m: &MultiPolygon, by: f64, d: &Def) -> MultiPolygon {
    use geo::algorithm::buffer::{BufferStyle, LineJoin};
    use geo::Buffer;
    if m.0.is_empty() {
        return m.clone();
    }
    gx::clean(m.buffer_with_style(BufferStyle::new(by).line_join(LineJoin::Miter(d.miter_min_angle))))
}

pub fn run(c: &mut Ctx) -> Result<()> {
    let d = Def::load()?;
    let classes = map::defs::raw("concepts/building")?;
    let plinth = |class: &str| -> f64 {
        let t = classes.get("class");
        let k = t.and_then(|t| t.get(class)).or_else(|| t.and_then(|t| t.get("other")));
        k.and_then(|k| k.get("plinth")).and_then(|v| v.as_float()).unwrap_or_default()
    };
    use rayon::prelude::*;
    let shares = basement_shares(c, &d);
    let default_share = crate::common::measured_or(c, "fill/interior/levels basement share", None, 0, d.basement_min_samples, &d.basement_default).unwrap_or(0.0);
    let results: Vec<(Option<Interior>, usize, usize, usize, usize, usize)> = c
        .map
        .buildings
        .par_iter()
        .enumerate()
        .map(|(bi, b)| {
            if d.no_interior.contains(&b.kind) {
                return (None, 0, 0, 0, 0, 0);
            }
            let vs = volumes(b);
            let wall = d.wall_of(&b.wall_material);
            let ground = b.floor.unwrap_or_else(|| plinth(&b.class));
            let want = b.levels.round().max(1.0);
            let max_eave = vs.iter().map(|v| v.eave).fold(b.eave, f64::max);
            let max_ridge = vs.iter().map(|v| v.ridge).fold(b.ridge, f64::max);
            let eave = max_eave.max((b.base + ground + want * (d.min_clear + d.slab)).min(max_ridge));
            let (n, h) = storeys(eave - b.base - ground, b.levels, &d);
            if h <= d.slab {
                return (None, 0, 0, 0, 0, 1);
            }
            let (mut basements, mut crawls, mut attics, mut roof_storeys) = (0, 0, 0, 0);
            let mut levels: Vec<Level> = vec![];
            let level = |kind: &str, z: f64, height: f64, outline: &MultiPolygon| Level { kind: kind.into(), z, height, outline: gx::rings_of(outline), filled_by: NAME.into(), ..Default::default() };
            let door_pts: Vec<map::schema::Pt> = b.doors.iter().map(|dr| dr.p).collect();
            let whole = floor(&vs, f64::INFINITY, f64::NEG_INFINITY, |v| v.eave, None, wall, &d, &door_pts);
            let underground = b.levels_underground.map(|u| u.round() as usize).unwrap_or_else(|| {
                let share = shares.get(&b.class).copied().unwrap_or(if d.basement_default_for.contains(&b.class) { default_share } else { 0.0 });
                (crate::interior::draw(b, "basement") < share) as usize
            });
            if underground > 0 {
                for k in (1..=underground).rev() {
                    levels.push(level("basement", ground - k as f64 * (d.basement_clear + d.slab), d.basement_clear, &whole));
                }
                basements += 1;
            } else if ground >= d.crawl_min {
                levels.push(level("crawlspace", 0.0, ground - d.slab, &whole));
                crawls += 1;
            }
            let shell_top = b.ridge - b.base;
            for i in 0..n {
                let z = ground + i as f64 * h;
                if z > shell_top {
                    continue;
                }
                let f = floor(&vs, b.base + z, b.base + z + h / 2.0, |v| v.eave.max(eave.min(v.ridge)), Some(b.base + z + 0.55), wall, &d, if i == 0 { &door_pts } else { &[] });
                if !f.0.is_empty() {
                    levels.push(level("storey", z, h - d.slab, &f));
                }
            }
            let top = ground + n as f64 * h;
            let rise = b.ridge - eave;
            let rl = b.roof_levels.map(|r| r.round() as usize).unwrap_or(0);
            if rl > 0 && rise > 0.0 {
                let rh = rise / rl as f64;
                for i in 0..rl {
                    let z = top + i as f64 * rh;
                    if z > shell_top {
                        continue;
                    }
                    let f = floor(&vs, b.base + z, b.base + z + d.attic_min, |v| v.ridge, Some(b.base + z + d.attic_min.min(0.65)), wall, &d, &[]);
                    if !f.0.is_empty() && rh - d.slab >= d.attic_min {
                        levels.push(level("storey", z, rh - d.slab, &f));
                        roof_storeys += 1;
                    }
                }
            } else if rise - d.slab >= d.attic_min && top <= shell_top {
                let f = floor(&vs, b.base + top, b.base + top + d.attic_min, |v| v.ridge, Some(b.base + top + d.attic_min.min(0.65)), wall, &d, &[]);
                if !f.0.is_empty() {
                    levels.push(level("attic", top, rise - d.slab, &f));
                    attics += 1;
                }
            }
            if !levels.iter().any(|l| l.kind == "storey") {
                return (None, basements, crawls, attics, roof_storeys, 1);
            }
            (Some(Interior { building: bi, levels, filled_by: NAME.into() }), basements, crawls, attics, roof_storeys, 0)
        })
        .collect();
    let mut out = Vec::with_capacity(results.len());
    let (mut basements, mut crawls, mut attics, mut roof_storeys, mut none) = (0, 0, 0, 0, 0);
    for (it, b, cr, a, rs, no) in results {
        basements += b;
        crawls += cr;
        attics += a;
        roof_storeys += rs;
        none += no;
        if let Some(it) = it {
            out.push(it);
        }
    }
    c.ledger.infer("interiors: buildings given levels (fill/interior/levels)", out.len());
    c.ledger.infer("interiors: basements", basements);
    c.ledger.infer("interiors: crawlspaces under a raised ground floor", crawls);
    c.ledger.infer("interiors: attics", attics);
    c.ledger.infer("interiors: storeys in the roof (stated)", roof_storeys);
    if none > 0 {
        c.ledger.gap("interiors: buildings whose floor is too narrow for a storey inside the outer walls", format!("{none}"));
    }
    c.map.interiors = out;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::ledger::Ledger;
    use map::schema::{Map, Meta};

    #[test]
    fn top_storey_inside_sloped_roof_insets_within_roof_envelope() {
        map::defs::init(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let mut map = Map {
            meta: Meta { half_size: 50.0, ..Meta::default() },
            buildings: vec![Building {
                id: 1,
                class: "house".into(),
                rings: vec![vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0], [0.0, 0.0]]],
                eave: 3.2,
                ridge: 8.0,
                levels: 2.0,
                roof: "gabled".into(),
                roof_dir: [1.0, 0.0],
                wall_material: "brick".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut ledger = Ledger::default();
        let mut ctx = Ctx { map: &mut map, area: None, ledger: &mut ledger, country: None };
        run(&mut ctx).unwrap();
        let lvls = &map.interiors[0].levels;
        let top = lvls.iter().filter(|l| l.kind == "storey").max_by(|a, b| a.z.total_cmp(&b.z)).unwrap();
        assert!(top.z > 2.0);
        for pt in top.outline.iter().flatten() {
            let y_dist = (pt[1] - 5.0).abs();
            let roof_z = 8.0 - (8.0 - 3.2) * (y_dist / 5.0);
            assert!(roof_z >= top.z + 0.45, "outline pt {:?} roof_z={roof_z} below top.z={}", pt, top.z);
        }
    }
}
