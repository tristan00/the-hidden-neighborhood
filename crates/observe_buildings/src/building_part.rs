use crate::building::Def as BDef;
use crate::{building_height, roof};
use map::claims::{matches, Claim};
use map::gx;
use map::area::ObservedPart;
use observe::world::World;
use anyhow::Result;
use geo::{Area, BoundingRect, InteriorPoint, Intersects, MultiPolygon};

fn own_element(b: &Claim, c: &Claim) -> bool {
    b.key() == c.key() || b.attrs.get("also_from").and_then(|v| v.as_array()).is_some_and(|v| v.iter().any(|k| k.as_str() == Some(&c.key())))
}

type Lidar = Option<building_height::Height>;

pub fn run(w: &mut World) -> Result<()> {
    let bd: BDef = w.def("building")?;
    let rd: roof::Def = w.def("roof")?;
    let hd: building_height::Def = w.def("building_height")?;
    let claims: Vec<Claim> = w.facts.get("building_part").to_vec();
    if claims.is_empty() {
        return Ok(());
    }
    let lidar: Lidar = building_height::height_raster(w, &hd).ok();
    use rayon::prelude::*;
    let boxes: Vec<Option<geo::Rect>> = w.bld.iter().map(|b| b.poly.bounding_rect()).collect();
    enum Match {
        Skip,
        SelfElem,
        Part(usize, Claim, MultiPolygon),
        Orphan(String),
    }
    let matched: Vec<Match> = claims
        .into_par_iter()
        .map(|c| {
            let Some(a) = c.area().map(|a| gx::clean(a.clone())) else { return Match::Skip };
            let (Some(p), Some(ab)) = (a.interior_point(), a.bounding_rect()) else { return Match::Skip };
            let holder = (0..w.bld.len())
                .filter(|&i| boxes[i].is_some_and(|r| r.intersects(&ab)))
                .map(|i| (i, gx::inter(&w.bld[i].poly, &a).unsigned_area()))
                .filter(|(_, o)| *o > gx::gd().sliver_area)
                .max_by(|x, y| x.1.total_cmp(&y.1))
                .map(|(i, _)| i);
            match holder {
                Some(i) if own_element(&w.bld[i].claim, &c) => Match::SelfElem,
                Some(i) => Match::Part(i, c, a),
                None if w.in_bounds(p.0) => Match::Orphan(c.key()),
                None => Match::Skip,
            }
        })
        .collect();
    let mut by: Vec<Vec<(Claim, MultiPolygon)>> = vec![vec![]; w.bld.len()];
    let mut orphans: Vec<String> = vec![];
    let mut selves = 0;
    for m in matched {
        match m {
            Match::Skip => {}
            Match::SelfElem => selves += 1,
            Match::Part(i, c, a) => by[i].push((c, a)),
            Match::Orphan(k) => orphans.push(k),
        }
    }
    struct BldPartOut {
        i: usize,
        out: Vec<ObservedPart>,
        conflicts_log: Vec<String>,
        measured: usize,
        stated: usize,
        from_levels: usize,
        inherited: usize,
        conflicts: usize,
        dropped: usize,
    }
    let built: Vec<Option<BldPartOut>> = by
        .into_par_iter()
        .enumerate()
        .map(|(i, parts)| {
            if parts.is_empty() {
                return None;
            }
            let part_areas: Vec<f64> = parts.iter().map(|(_, a)| a.unsigned_area()).collect();
            let part_bbs: Vec<Option<geo::Rect>> = parts.iter().map(|(_, a)| a.bounding_rect()).collect();
            let mut out: Vec<ObservedPart> = vec![];
            let mut conflicts_log: Vec<String> = vec![];
            let (mut measured, mut stated, mut from_levels, mut inherited, mut conflicts, mut dropped) = (0, 0, 0, 0, 0, 0);
            for (j, (c, a)) in parts.iter().enumerate() {
                let mut attr_sources = std::collections::BTreeMap::new();
                let base = c.f("min_height").filter(|h| *h >= 0.0);
                if base.is_some() {
                    attr_sources.insert("base".into(), c.source.clone());
                }
                let area = part_areas[j];
                let bb_j = part_bbs[j];
                let on_it: Vec<MultiPolygon> = parts
                    .iter()
                    .enumerate()
                    .filter(|(o, (_, b))| *o != j && part_areas[*o] < area && bb_j.zip(part_bbs[*o]).is_some_and(|(x, y)| x.intersects(&y)) && b.intersects(a))
                    .map(|(_, (_, b))| b.clone())
                    .collect();
                let exposed = if on_it.is_empty() { a.clone() } else { gx::minus(a, &gx::union_all(&on_it)) };
                let roof = c.s("roof_shape").map(crate::roof::normalize_shape);
                if roof.is_some() {
                    attr_sources.insert("roof".into(), c.source.clone());
                }
                let roof_h = if roof.as_deref().is_some_and(|s| !matches(Some(s), &rd.sloped)) {
                    Some(0.0)
                } else if let Some(h) = c.f("roof_height").filter(|h| *h > 0.0) {
                    Some(h)
                } else if let Some(l) = c.f("roof_levels").filter(|l| *l > 0.0) {
                    Some(l * rd.level_height)
                } else {
                    None
                };
                let valid = |x: &f64| *x >= bd.height_valid[0] && *x <= bd.height_valid[1];
                let is_open = matches!(c.s("type"), Some("roof" | "canopy" | "carport" | "shelter"));
                let lidar_top = lidar.as_ref().and_then(|h| building_height::top_in(h, &exposed, &hd)).filter(|&t| !(is_open && t > 5.5));
                let stated_top = c.f("height").filter(valid);
                if let (Some(m), Some(s)) = (lidar_top, stated_top) {
                    if (m - s).abs() > hd.conflict_m {
                        conflicts_log.push(format!("building part {}: height {:.1} m stated, {:.1} m measured in {} (stated kept)", c.key(), s, m, lidar.as_ref().map_or("", |h| h.src.as_str())));
                        conflicts += 1;
                    }
                }
                let stated_levels = c.f("levels").filter(|l| *l >= bd.levels_valid[0] && *l <= bd.levels_valid[1]);
                if stated_levels.is_some() {
                    from_levels += 1;
                    attr_sources.insert("levels".into(), c.source.clone());
                }
                let base_v = base.unwrap_or(0.0);
                let (eave, ridge) = match (stated_top, lidar_top) {
                    (Some(top), _) => {
                        stated += 1;
                        attr_sources.insert("eave".into(), c.source.clone());
                        attr_sources.insert("ridge".into(), c.source.clone());
                        (Some(roof_h.map(|rh| (top - rh).max(base_v)).unwrap_or(top)), Some(top))
                    }
                    (None, Some(top)) => {
                        measured += 1;
                        let lsrc = lidar.as_ref().map(|h| h.src.as_str()).unwrap_or("lidar").to_string();
                        attr_sources.insert("eave".into(), lsrc.clone());
                        attr_sources.insert("ridge".into(), lsrc);
                        (Some(roof_h.map(|rh| (top - rh).max(base_v)).unwrap_or(top)), Some(top))
                    }
                    (None, None) => {
                        inherited += 1;
                        (None, None)
                    }
                };
                if ridge.is_some_and(|r| r <= base_v) {
                    conflicts_log.push(format!("building part {}: top {:.1} m at or below its base {:.1} m (left out)", c.key(), ridge.unwrap_or(0.0), base_v));
                    dropped += 1;
                    continue;
                }
                let roof_dir = c.f("roof_direction").map(|deg| {
                    attr_sources.insert("roof_dir".into(), c.source.clone());
                    [deg.to_radians().sin(), deg.to_radians().cos()]
                });
                let wall_material = c.s("wall_material").map(|m| {
                    attr_sources.insert("wall_material".into(), c.source.clone());
                    m.to_lowercase()
                });
                let roof_material = c.s("roof_material").map(|m| {
                    attr_sources.insert("roof_material".into(), c.source.clone());
                    m.to_lowercase()
                });
                let wall_colour = c.s("colour").and_then(map::colour::parse);
                if wall_colour.is_some() {
                    attr_sources.insert("wall_colour".into(), c.source.clone());
                }
                let roof_colour = c.s("roof_colour").and_then(map::colour::parse);
                if roof_colour.is_some() {
                    attr_sources.insert("roof_colour".into(), c.source.clone());
                }
                out.push(ObservedPart {
                    rings: gx::rings_of(a),
                    base,
                    eave,
                    ridge,
                    levels: stated_levels,
                    roof,
                    roof_dir,
                    roof_material,
                    roof_colour,
                    wall_material,
                    wall_colour,
                    source: c.key(),
                    attr_sources,
                });
            }
            Some(BldPartOut { i, out, conflicts_log, measured, stated, from_levels, inherited, conflicts, dropped })
        })
        .collect();
    let (mut n_parts, mut n_bld) = (0, 0);
    let (mut measured, mut stated, mut from_levels, mut inherited, mut conflicts, mut dropped) = (0, 0, 0, 0, 0, 0);
    for b in built.into_iter().flatten() {
        w.ledger.conflicts.extend(b.conflicts_log);
        measured += b.measured;
        stated += b.stated;
        from_levels += b.from_levels;
        inherited += b.inherited;
        conflicts += b.conflicts;
        dropped += b.dropped;
        if !b.out.is_empty() {
            n_parts += b.out.iter().filter(|p| p.source != "outline").count();
            n_bld += 1;
            let max_eave = b.out.iter().filter_map(|p| p.eave).fold(w.bld[b.i].b.eave, |acc, v| Some(acc.map_or(v, |a| a.max(v))));
            let max_ridge = b.out.iter().filter_map(|p| p.ridge).fold(w.bld[b.i].b.ridge, |acc, v| Some(acc.map_or(v, |a| a.max(v))));
            w.bld[b.i].b.eave = max_eave;
            w.bld[b.i].b.ridge = max_ridge;
            w.bld[b.i].b.parts = b.out;
        }
    }
    w.ledger.observe("building parts", n_parts);
    w.ledger.observe("building parts that are the building's own outline (one element tagged as both; drawn as the building)", selves);
    w.ledger.observe("buildings drawn as their parts", n_bld);
    w.ledger.observe(&format!("building part tops measured in {}", lidar.as_ref().map_or("", |h| h.src.as_str())), measured);
    w.ledger.observe("building part heights stated", stated);
    w.ledger.observe("stated building part heights the lidar disagrees with", conflicts);
    w.ledger.observe("building parts with no volume (top at or below the base), left out", dropped);
    w.ledger.infer("building part heights from stated storeys", from_levels);
    w.ledger.infer("building part heights taken from the building", inherited);
    if !orphans.is_empty() {
        w.ledger.gap("building parts outside every building outline (not drawn)", format!("{} parts: {:?}", orphans.len(), map::ledger::examples(orphans.iter())));
    }
    Ok(())
}
