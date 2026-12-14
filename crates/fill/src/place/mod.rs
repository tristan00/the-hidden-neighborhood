//! Place: objects of any kind at an anchor's sites, as often as the observed ones of that kind
//! stand there in this map. Along lines and over areas the spacing is measured on the groups
//! (streets, lots, areas) that have any, and the share of groups that have any; at points the share
//! of sites that have one. Too few observed and a cited default whose source covers the place is
//! used, else nothing is placed (a ledger gap). A site with an observed or earlier filled one
//! within reach gets none (no duplicates); every spot is asked of `check`. Each placed object is
//! marked `filled_by = "place"`. The table is `defs/fill/place.toml`: a new kind is a row.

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
    /// the kind placed (a prop, element, opening, shrub, surface or marking kind)
    pub name: String,
    /// several kinds drawn in the observed mix (equal shares when none is observed); empty: `name`
    #[serde(default)]
    pub kinds: Vec<String>,
    /// prop | element | opening | shrub | surface | marking
    pub emit: String,
    pub anchor: String,
    /// anchor options
    #[serde(default)]
    pub at: toml::Table,
    /// site tags the row keeps (a value, `!value`, or `*` for any non-empty)
    #[serde(default)]
    pub when: BTreeMap<String, Vec<String>>,
    /// kinds already in the map that count as this one (default: `name` and `kinds`)
    #[serde(default)]
    pub observed: Vec<String>,
    /// an object within this distance (m) of a site stands at it
    pub reach: f64,
    /// step (m) of the sites the observed ones are counted on, along lines and over areas
    #[serde(default)]
    pub probe: f64,
    pub min_samples: usize,
    /// what is used when too few are observed: spacing (m) along lines, area (m²) per object over
    /// areas, share of sites at points
    #[serde(default)]
    pub default: Vec<Cited>,
    /// footprint radius (m) asked of `check`; 0: check's own for things on the ground (props,
    /// shrubs, surfaces), none for things on walls, roofs or paint
    #[serde(default)]
    pub radius: f64,
    /// it belongs where check would refuse it (a turning head on the carriageway, a tree pit under
    /// its tree): not asked of check
    #[serde(default)]
    pub unchecked: bool,
    /// width, depth, height (m)
    #[serde(default)]
    pub size: [f64; 3],
    /// height (m) of its bottom (a sill, a bracket)
    #[serde(default)]
    pub z: f64,
    /// elements: `z` counts from the site's own height (a roof's ridge) and not the ground
    #[serde(default)]
    pub on_top: bool,
    /// distance (m) out from the anchor
    #[serde(default)]
    pub offset: f64,
    /// face (the site's direction) or along (across it)
    #[serde(default)]
    pub yaw: String,
    #[serde(default)]
    pub attrs: BTreeMap<String, String>,
    /// only beside objects an earlier row placed in this run (`beside` = along, out from them)
    #[serde(default)]
    pub with: String,
    #[serde(default)]
    pub beside: [f64; 2],
    /// what could have observed the kind: sites it saw are measured and never filled; only the
    /// sites it could not see are filled (none set: every site is unseen)
    #[serde(default)]
    pub seen_by: Option<Seen>,
    /// claim kinds which, mapped completely by a source that answered (map meta known), make every
    /// absent object of the row none: the row fills nothing there (SRC121, LOT163)
    #[serde(default)]
    pub known_by: Vec<String>,
    /// the synthesis rows the row serves
    pub why: String,
}

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Seen {
    /// the observing stage logged one of these gaps: it did not look anywhere
    #[serde(default)]
    pub gaps: Vec<String>,
    /// it cannot see under tree crowns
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

/// a rate measured over the development sites (defs/fill/rates.toml, written by tools/osm_corpus.py
/// and tools/facade_rates.py) where no published source gives one
#[derive(Deserialize)]
struct Measured {
    value: f64,
    source: String,
}

#[derive(Deserialize)]
struct Rates {
    #[serde(default)]
    rate: BTreeMap<String, Measured>,
}

pub fn run(c: &mut Ctx) -> Result<()> {
    let mut d: Def = defs::load("fill/place")?;
    // a measured rate is a row's last cited default: any published source covering the place first
    let rates: Rates = defs::load("fill/rates")?;
    for row in &mut d.row {
        if let Some(m) = rates.rate.get(&row.name) {
            row.default.push(Cited { value: toml::Value::Float(m.value), source: m.source.clone(), coverage: vec![] });
        }
    }
    let mut check = Check::new(c.map);
    let mut placed: BTreeMap<String, Vec<Site>> = BTreeMap::new();
    for row in &d.row {
        let got = place_row(c, row, &mut check, &placed)?;
        placed.entry(row.name.clone()).or_default().extend(got);
    }
    Ok(())
}

/// the sites a row works on, at a step
fn sites_of(c: &Ctx, row: &Row, step: f64, placed: &BTreeMap<String, Vec<Site>>) -> Result<anchor::Sites> {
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
    let a = Args { name: &row.anchor, step, offset: row.offset, opt: &row.at };
    let mut s = anchor::sites(c.map, &a)?;
    // only inside the map's square (when it has one): the sources' streets and lots run past it,
    // its ground does not
    let h = c.map.meta.half_size;
    s.list.retain(|x| anchor::selects(x, &row.when) && (h <= 0.0 || (x.p.x.abs() <= h && x.p.y.abs() <= h)));
    Ok(s)
}

pub(crate) fn place_row(c: &mut Ctx, row: &Row, check: &mut Check, placed: &BTreeMap<String, Vec<Site>>) -> Result<Vec<Site>> {
    let label = format!("fill/place {}", row.name);
    if let Some((k, by)) = row.known_by.iter().find_map(|k| c.map.meta.known.get(k).map(|b| (k, b))) {
        c.ledger.observe(&format!("{label}: none filled, {k} mapped completely by {}", by.join(", ")), 1);
        return Ok(vec![]);
    }
    let blind = row.seen_by.as_ref().is_none_or(|s| s.gaps.iter().any(|g| c.ledger.gaps.contains_key(g)));
    let crowns = row.seen_by.as_ref().is_some_and(|s| s.crowns).then(|| crate::lot::Crowns::new(c.map));
    let unseen = |q: gx::P| blind || crowns.as_ref().is_some_and(|k| k.hides(q));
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
    // the observed ones' median height and plan area stand in for the row's size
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
    // measure on the probe sites
    let mut probe = sites_of(c, row, row.probe, placed)?;
    if row.seen_by.is_some() && !blind {
        probe.list.retain(|s| !unseen(s.p));
    }
    let mut site_at = Near::new(row.reach);
    for s in &probe.list {
        site_at.add(s.p);
    }
    let mut with_obs = vec![false; probe.list.len()];
    let mut n_obs = 0;
    for q in &seen.pts {
        if let Some(&i) = site_at.within(*q, row.reach).first() {
            with_obs[i] = true;
            n_obs += 1;
        }
    }
    let groups_with: std::collections::BTreeSet<usize> = probe.list.iter().zip(&with_obs).filter(|(_, o)| **o).map(|(s, _)| s.group).collect();
    let (measured, group_share) = match probe.shape {
        Shape::Point => {
            let n = probe.list.len();
            ((n > 0).then(|| with_obs.iter().filter(|x| **x).count() as f64 / n as f64), 1.0)
        }
        _ => {
            let w_with: f64 = probe.list.iter().filter(|s| groups_with.contains(&s.group)).map(|s| s.w).sum();
            let w_all: f64 = probe.list.iter().map(|s| s.w).sum();
            ((n_obs > 0).then(|| w_with / n_obs as f64), if w_all > 0.0 { w_with / w_all } else { 0.0 })
        }
    };
    let what = match probe.shape {
        Shape::Line => "spacing",
        Shape::Area => "area_per",
        Shape::Point => "share",
    };
    let Some(rate) = common::measured_or(c, &format!("{label}/{what}"), measured, n_obs, row.min_samples, &row.default) else {
        c.ledger.gap(&label, format!("{n_obs} observed (fewer than {}) and no default whose source covers the place", row.min_samples));
        return Ok(vec![]);
    };
    let is_measured = n_obs >= row.min_samples;
    // a default speaks for every site the row selects; a measure for the share of groups observed
    let group_share = if is_measured { group_share } else { 1.0 };
    let (sites, spacing) = match probe.shape {
        Shape::Line => (sites_of(c, row, rate, placed)?, rate),
        Shape::Area => (sites_of(c, row, rate.sqrt(), placed)?, rate.sqrt()),
        Shape::Point => (sites_of(c, row, row.probe, placed)?, 0.0),
    };
    // which groups get any
    let mut groups: BTreeMap<usize, bool> = BTreeMap::new();
    let mut gq = Quota::default();
    for s in &sites.list {
        groups.entry(s.group).or_insert_with(|| groups_with.contains(&s.group) || gq.yes(group_share));
    }
    // at points: the share of the free sites that makes the place's total reach the rate
    let free: Vec<bool> = sites.list.iter().map(|s| any.within(s.p, row.reach).is_empty()).collect();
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
    let (mut q, mut out, mut refused) = (Quota::default(), vec![], BTreeMap::<String, usize>::new());
    let mut mine = Near::new(spacing.max(row.reach));
    for (s, f) in sites.list.iter().zip(&free) {
        if !groups.get(&s.group).copied().unwrap_or(false) || !*f || !unseen(s.p) {
            continue;
        }
        if sites.shape != Shape::Point && (!any.within(s.p, spacing * 0.5).is_empty() || !mine.within(s.p, spacing * 0.5).is_empty()) {
            continue;
        }
        if sites.shape == Shape::Point && !q.yes(point_share) {
            continue;
        }
        // on a wall or a corner: only where the wall is outside, not against a neighbour's
        if matches!(row.emit.as_str(), "element" | "opening") && !row.on_top && check.in_building(gx::add(s.p, gx::mul(s.dir, crate::check::def().object_radius)), 0.0) {
            *refused.entry("Building".into()).or_default() += 1;
            continue;
        }
        let radius = if row.radius > 0.0 { row.radius } else if matches!(row.emit.as_str(), "prop" | "shrub" | "surface") { crate::check::def().object_radius } else { 0.0 };
        if radius > 0.0 && !row.unchecked {
            if let Err(e) = check.claim(s.p, radius) {
                *refused.entry(format!("{e:?}")).or_default() += 1;
                continue;
            }
        }
        let kind = if row.kinds.is_empty() { row.name.clone() } else { kinds_mix.draw().unwrap_or_else(|| row.name.clone()) };
        if emit::put(c.map, row, size, &kind, s) {
            mine.add(s.p);
            out.push(s.clone());
        }
    }
    c.ledger.infer(&format!("{label}: placed ({}, {n_obs} observed)", if is_measured { "measured" } else { "cited default" }), out.len());
    for (why, n) in refused {
        c.ledger.observe(&format!("{label}: sites refused by check ({why})"), n);
    }
    Ok(out)
}

#[cfg(test)]
mod tests;
