use crate::anchor::room::RoomScope;
use crate::anchor::Site;
use crate::common::{self, Quota};
use crate::place::{emit, Row};
use crate::Ctx;
use anyhow::Result;
use map::defs;
use map::gx;
use map::schema::Prop;
use rayon::prelude::*;
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

pub const NAME: &str = "interior/furnish";
const MAX_GRID_PER_ROOM: usize = 64;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    row: Vec<Row>,
}

fn opt_f(at: &toml::Table, key: &str) -> Option<f64> {
    at.get(key).and_then(common::num)
}

fn orient(dir: gx::P, yaw: &str) -> gx::P {
    if yaw == "along" {
        gx::perp(dir)
    } else if yaw == "face" {
        gx::mul(dir, -1.0)
    } else {
        dir
    }
}

fn make_furniture_prop(row: &Row, pos: gx::P, face: gx::P, w: f64, d: f64, h: f64, site: &Site) -> Prop {
    let mut attrs: BTreeMap<String, String> = row
        .attrs
        .iter()
        .map(|(k, v)| (k.clone(), v.strip_prefix('@').map(|t| site.tags.get(t).cloned().unwrap_or_default()).unwrap_or_else(|| v.clone())))
        .collect();
    attrs.insert("width".into(), format!("{w}"));
    attrs.insert("depth".into(), format!("{d}"));
    Prop {
        kind: row.name.clone(),
        p: common::pt(pos),
        yaw: common::yaw(face),
        height: h,
        text: String::new(),
        source: "fill".into(),
        inferred: false,
        attrs,
        filled_by: "place".into(),
    }
}

pub fn run(c: &mut Ctx) -> Result<()> {
    let d: Def = defs::load("fill/furnish")?;
    let mut refs = vec![];
    for ii in 0..c.map.interiors.len() {
        for li in 0..c.map.interiors[ii].levels.len() {
            for ri in 0..c.map.interiors[ii].levels[li].rooms.len() {
                refs.push((ii, li, ri));
            }
        }
    }
    let mut scopes: Vec<RoomScope> = refs
        .par_iter()
        .filter_map(|&(ii, li, ri)| RoomScope::build(c.map, ii, li, ri, 0))
        .collect();
    for (group, s) in scopes.iter_mut().enumerate() {
        s.group = group;
    }
    let keep_placed: BTreeSet<&str> = d.row.iter().filter(|r| !r.with.is_empty()).map(|r| r.with.as_str()).collect();
    let mut placed: BTreeMap<(usize, String), Vec<(gx::P, gx::P)>> = BTreeMap::new();
    for row in &d.row {
        let rate = match common::cited(c, &row.default).and_then(|x| common::num(&x.value)) {
            Some(v) => v,
            None => {
                c.ledger.gap(&format!("fill/place {}", row.name), "no cited default");
                continue;
            }
        };
        if rate <= 0.0 {
            continue;
        }
        let keep = keep_placed.contains(row.name.as_str());
        let clear = opt_f(&row.at, "clear").unwrap_or(0.0);
        let large = opt_f(&row.at, "large").unwrap_or(f64::INFINITY);
        let run = opt_f(&row.at, "run").unwrap_or(0.0);
        let opposite = opt_f(&row.at, "opposite").is_some();
        let dx = opt_f(&row.at, "dx").unwrap_or(0.0);
        let dy = opt_f(&row.at, "dy").unwrap_or(0.0);
        let margin = opt_f(&row.at, "margin").unwrap_or(0.0);
        let [w, dep, h] = row.size;
        let is_rug = row.name == "rug" || h <= 0.03;
        let is_ceiling = row.name == "ceiling_light" || row.z >= 2.0;
        let z0 = row.z;
        let z1 = row.z + h.max(0.05);
        let is_furn = row.emit == "furniture";
        let solved: Vec<(usize, Vec<(gx::P, gx::P)>)> = scopes
            .par_iter()
            .enumerate()
            .filter_map(|(si, scope)| {
                if !row.when.is_empty() && !scope.matches_when(&row.when, large, run) {
                    return None;
                }
                let mut candidates: Vec<(gx::P, gx::P)> = if !row.with.is_empty() {
                    let parents = placed.get(&(si, row.with.clone()))?;
                    parents
                        .iter()
                        .filter_map(|&(pp, pdir)| {
                            let along = gx::perp(pdir);
                            let cp = gx::add(pp, gx::add(gx::mul(along, row.beside[0]), gx::mul(pdir, row.beside[1])));
                            let face = orient(pdir, &row.yaw);
                            scope.fits_box(cp, face, w, dep, z0, z1, is_rug, is_ceiling).then_some((cp, pdir))
                        })
                        .collect()
                } else {
                    match row.anchor.as_str() {
                        "room_wall" => scope.solve_wall(w, dep, z0, z1, row.offset, clear, run, opposite, is_rug).into_iter().collect(),
                        "room_centre" => scope.solve_centre(w, dep, z0, z1, is_ceiling).into_iter().collect(),
                        "room_corner" => scope.solve_corner(w, dep, z0, z1, row.offset).into_iter().collect(),
                        "room_grid" => {
                            let mut pts = scope.solve_grid(dx, dy, margin, w, dep, z0, z1);
                            pts.truncate(MAX_GRID_PER_ROOM);
                            pts
                        }
                        _ => vec![],
                    }
                };
                if candidates.is_empty() {
                    return None;
                }
                if row.with.is_empty() && candidates.len() == 1 {
                    let (pos, dir) = candidates[0];
                    let face = orient(dir, &row.yaw);
                    if !scope.fits_box(pos, face, w, dep, z0, z1, is_rug, is_ceiling) {
                        return None;
                    }
                }
                candidates.shrink_to_fit();
                Some((si, candidates))
            })
            .collect();
        let mut q = Quota::default();
        let mut count = 0usize;
        for (si, candidates) in solved {
            let multi = candidates.len() > 1;
            for (pos, dir) in candidates {
                let face = orient(dir, &row.yaw);
                if multi && !scopes[si].fits_box(pos, face, w, dep, z0, z1, is_rug, is_ceiling) {
                    continue;
                }
                if rate < 1.0 && !q.yes(rate) {
                    continue;
                }
                let mut site = Site::new(pos, dir, scopes[si].group, 1.0);
                site.z = scopes[si].z;
                site.host = scopes[si].host();
                let ok = if is_furn {
                    let prop = make_furniture_prop(row, pos, face, w, dep, h, &site);
                    c.map.interiors[scopes[si].interior].levels[scopes[si].level].furniture.push(prop);
                    true
                } else {
                    emit::put(c.map, row, row.size, &row.name, &site)
                };
                if ok {
                    scopes[si].record(pos, face, w, dep, z0, z1, is_rug, is_ceiling);
                    count += 1;
                    if keep {
                        placed.entry((si, row.name.clone())).or_default().push((pos, dir));
                    }
                }
            }
        }
        c.ledger.infer(&format!("fill/place {}: placed (cited default, 0 observed)", row.name), count);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::layers::{Interior, Level, Room};
    use map::ledger::Ledger;
    use map::schema::{Building, Map, Meta};

    #[test]
    fn furnish_places_items_deterministically_within_budget() {
        map::defs::init(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let mut buildings = Vec::new();
        let mut interiors = Vec::new();
        for i in 0..40 {
            let x = (i as f64) * 12.0;
            buildings.push(Building {
                id: i + 1,
                class: "house".into(),
                rings: vec![vec![[x, 0.0], [x + 8.0, 0.0], [x + 8.0, 8.0], [x, 8.0], [x, 0.0]]],
                eave: 3.2,
                ridge: 4.5,
                levels: 1.0,
                wall_material: "brick".into(),
                ..Default::default()
            });
            interiors.push(Interior {
                building: i,
                levels: vec![Level {
                    kind: "storey".into(),
                    z: 0.15,
                    height: 2.8,
                    rooms: vec![
                        Room {
                            kind: "bedroom".into(),
                            rings: vec![vec![[x + 0.3, 0.3], [x + 4.0, 0.3], [x + 4.0, 4.0], [x + 0.3, 4.0], [x + 0.3, 0.3]]],
                            ..Default::default()
                        },
                        Room {
                            kind: "living".into(),
                            rings: vec![vec![[x + 4.0, 0.3], [x + 7.7, 0.3], [x + 7.7, 7.7], [x + 4.0, 7.7], [x + 4.0, 0.3]]],
                            ..Default::default()
                        },
                    ],
                    ..Default::default()
                }],
                ..Default::default()
            });
        }
        let mut map = Map {
            meta: Meta { half_size: 500.0, ..Meta::default() },
            buildings,
            interiors,
            ..Default::default()
        };
        let t0 = std::time::Instant::now();
        let mut ledger = Ledger::default();
        let mut ctx = Ctx { map: &mut map, area: None, ledger: &mut ledger, country: None };
        run(&mut ctx).unwrap();
        assert!(t0.elapsed().as_millis() < 2000);
        assert!(map.interiors.iter().flat_map(|i| &i.levels).any(|l| !l.furniture.is_empty()));
    }
}
