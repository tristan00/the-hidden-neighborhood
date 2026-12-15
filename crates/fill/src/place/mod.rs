mod emit;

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

pub fn run(c: &mut Ctx) -> Result<()> {
    let d: Def = defs::load("fill/place")?;
    let mut check = Check::new(c.map);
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

fn sites_of(c: &Ctx, row: &Row, step: f64, placed: &BTreeMap<String, Vec<Site>>, keep: bool) -> Result<anchor::Sites> {
    if !row.with.is_empty() {
        let list = placed
            .get(&row.with)
            .map(|v| {
                v.iter()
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
    let a = Args { name: &row.anchor, step, offset: row.offset, opt: &row.at, when: Some(&row.when), need_tags };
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
    let obs_h: Vec<f64> = have.iter().filter(|h| h.observed && h.height > 0.0).map(|h| h.height).collect();
    let obs_a: Vec<f64> = have.iter().filter(|h| h.observed && h.area > 0.0).map(|h| h.area).collect();
    let mut size = row.size;
    if obs_h.len() >= row.min_samples {
        size[2] = common::median(obs_h).unwrap_or(size[2]);
    }
    if obs_a.len() >= row.min_samples {
        let side = common::median(obs_a).unwrap_or(0.0).sqrt();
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
    let Some(rate) = common::measured_or(c, &format!("{label}/{what}"), measured, n_obs, row.min_samples, &row.default) else {
        c.ledger.gap(&label, format!("{n_obs} observed (fewer than {}) and no cited default", row.min_samples));
        return Ok(vec![]);
    };
    let is_measured = n_obs >= row.min_samples;
    let group_share = if is_measured { group_share } else { 1.0 };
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
        }
        let radius = if row.radius > 0.0 { row.radius } else if !row.allow_overlap && matches!(row.emit.as_str(), "prop" | "shrub" | "surface") { crate::check::def().object_radius } else { 0.0 };
        if !row.unchecked {
            if row.allow_overlap {
                if let Some(e) = check.fault(s.p, radius).filter(|f| *f != crate::check::Fault::Object) {
                    *refused.entry(format!("{e:?}")).or_default() += 1;
                    continue;
                }
            } else if radius > 0.0 {
                if let Err(e) = check.claim(s.p, radius) {
                    *refused.entry(format!("{e:?}")).or_default() += 1;
                    continue;
                }
            }
        }
        let kind = if row.kinds.is_empty() { row.name.clone() } else { kinds_mix.draw().unwrap_or_else(|| row.name.clone()) };
        if emit::put(c.map, row, size, &kind, s) {
            if sites.shape != Shape::Point {
                mine.add(s.p);
            }
            placed_count += 1;
            if keep {
                out.push(s.clone());
            }
        }
    }
    c.ledger.infer(&format!("{label}: placed ({}, {n_obs} observed)", if is_measured { "measured" } else { "cited default" }), placed_count);
    for (why, n) in refused {
        c.ledger.observe(&format!("{label}: sites refused by check ({why})"), n);
    }
    Ok(out)
}
