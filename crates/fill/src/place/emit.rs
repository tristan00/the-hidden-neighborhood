use super::Row;
use crate::anchor::{Host, Site};
use crate::common::{p, pt, rect, yaw};
use map::gx::{self, P};
use map::layers::{Element, Opening};
use map::schema::{Building, Map, Marking, Prop, Shrub, Surface};

pub struct Have {
    pub p: P,
    pub observed: bool,
    pub height: f64,
    pub area: f64,
}

fn have(p: P, by: &str, height: f64, area: f64) -> Have {
    Have { p, observed: by.is_empty(), height, area }
}

fn ring_of(r: &[[f64; 2]]) -> (P, f64) {
    let l = crate::common::line(r);
    (crate::common::centroid(&l), crate::common::ring_area(&l))
}

pub(super) fn opening_position(b: &Building, o: &Opening) -> Option<(P, f64)> {
    let (rings, base) = match o.part {
        Some(i) => {
            let part = b.parts.get(i)?;
            (&part.rings, part.base - b.base)
        }
        None => (&b.rings, 0.0),
    };
    let r = rings.get(o.ring)?;
    let a = p(*r.get(o.edge)?);
    let end = p(*r.get(o.edge + 1)?);
    Some((gx::add(a, gx::mul(gx::norm(gx::sub(end, a)), o.along)), base + o.sill))
}

pub(super) fn near_opening(b: &Building, site: P, width: f64, z: f64, height: f64, gap: f64) -> bool {
    b.openings.iter().any(|o| {
        let Some((pos, sill)) = opening_position(b, o) else { return false };
        gx::dist(site, pos) < (width + o.width) * 0.5 + gap && z < sill + o.height + 0.20 && z + height > sill - 0.20
    }) || b.doors.iter().any(|dr| gx::dist(site, p(dr.p)) < (width + dr.width) * 0.5 + gap && z < dr.height + b.floor.unwrap_or_default() + 0.20)
}

fn fit_opening(b: &Building, o: &mut Opening) -> bool {
    let Some((site, bottom)) = opening_position(b, o) else { return false };
    if !b.parts.is_empty() {
        let mut best = 0.15;
        for (i, part) in b.parts.iter().enumerate() {
            let sill = b.base + bottom - part.base;
            if sill < 0.0 || part.base + sill + o.height > part.eave {
                continue;
            }
            let Some(r) = part.rings.first() else { continue };
            for (edge, pair) in r.windows(2).enumerate() {
                let a = p(pair[0]);
                let (hit, _) = gx::seg_closest(site, a, p(pair[1]));
                let distance = gx::dist(site, hit);
                if distance < best {
                    best = distance;
                    o.part = Some(i);
                    o.edge = edge;
                    o.along = gx::dist(a, hit);
                    o.sill = sill;
                }
            }
        }
        if o.part.is_none() {
            return false;
        }
    }
    let rings = o.part.map_or(&b.rings, |i| &b.parts[i].rings);
    let r = &rings[0];
    let len = gx::dist(p(r[o.edge]), p(r[o.edge + 1]));
    let inset = 0.5 * o.width + 0.12;
    if len < inset * 2.0 {
        return false;
    }
    if o.kind == "cat_flap" {
        return true;
    }
    o.along = o.along.clamp(inset, len - inset);
    let Some((pos, z)) = opening_position(b, o) else { return false };
    !near_opening(b, pos, o.width, z, o.height, 0.15)
}

pub fn existing(m: &Map, emit: &str, kinds: &[String]) -> Vec<Have> {
    let has = |k: &str| kinds.iter().any(|x| x == k);
    match emit {
        "prop" => m.props.iter().filter(|o| has(&o.kind)).map(|o| have(p(o.p), &o.filled_by, o.height, 0.0)).collect(),
        "element" => m.buildings.iter().flat_map(|b| b.elements.iter()).filter(|e| has(&e.kind)).map(|e| have(p(e.p), &e.filled_by, e.size[2], 0.0)).collect(),
        "opening" => m
            .buildings
            .iter()
            .flat_map(|b| {
                b.openings.iter().filter(|o| has(&o.kind)).filter_map(move |o| {
                    let (pos, _) = opening_position(b, o)?;
                    Some(have(pos, &o.filled_by, o.height, 0.0))
                })
            })
            .collect(),
        "shrub" => m.shrubs.iter().filter_map(|s| s.rings.first().map(|r| { let (c, a) = ring_of(r); have(c, &s.filled_by, s.height, a) })).collect(),
        "surface" => m.surfaces.iter().filter(|s| has(&s.kind)).filter_map(|s| s.rings.first().map(|r| { let (c, a) = ring_of(r); have(c, &s.filled_by, 0.0, a) })).collect(),
        "marking" => m.markings.iter().filter(|s| has(&s.kind)).filter_map(|s| s.line.get(s.line.len() / 2).map(|q| have(p(*q), &s.filled_by, 0.0, 0.0))).collect(),
        _ => vec![],
    }
}

pub fn put(m: &mut Map, row: &Row, size: [f64; 3], kind: &str, s: &Site) -> bool {
    let by = || "place".to_string();
    let attrs: std::collections::BTreeMap<String, String> = row.attrs.iter().map(|(k, v)| (k.clone(), v.strip_prefix('@').map(|t| s.tags.get(t).cloned().unwrap_or_default()).unwrap_or_else(|| v.clone()))).collect();
    let face = if row.yaw == "along" {
        gx::perp(s.dir)
    } else if row.yaw == "face" {
        gx::mul(s.dir, -1.0)
    } else {
        s.dir
    };
    let [w, d, h] = size;
    match row.emit.as_str() {
        "prop" => {
            let mut attrs = attrs;
            let mut h = h;
            if kind == "car" && !attrs.contains_key("length") {
                const PASSENGER: [(f64, f64, f64); 5] = [
                    (4.05, 1.78, 1.48),
                    (4.55, 1.84, 1.46),
                    (4.68, 1.86, 1.50),
                    (4.88, 1.94, 1.68),
                    (5.05, 1.96, 1.74),
                ];
                const COMMERCIAL: [(f64, f64, f64); 6] = [
                    (4.05, 1.78, 1.48),
                    (4.55, 1.84, 1.46),
                    (4.85, 1.92, 1.66),
                    (5.22, 1.98, 1.96),
                    (5.35, 2.02, 2.04),
                    (4.68, 1.86, 1.50),
                ];
                let is_comm = s.tags.get("use").is_some_and(|u| matches!(u.as_str(), "commercial" | "industrial" | "retail"));
                let table: &[(f64, f64, f64)] = if is_comm { &COMMERCIAL } else { &PASSENGER };
                let idx = (((s.p.x * 17.31 + s.p.y * 41.19).sin().abs() * 1000.0) as usize) % table.len();
                let (cl, cw, ch) = table[idx];
                attrs.insert("length".into(), format!("{cl:.2}"));
                attrs.insert("width".into(), format!("{cw:.2}"));
                if cl >= 5.2 && idx % 2 == 1 {
                    attrs.insert("colour".into(), "#eceee8".into());
                }
                h = ch;
            } else {
                if w > 0.0 && !attrs.contains_key("w") {
                    attrs.insert("w".into(), format!("{w}"));
                }
                if d > 0.0 && !attrs.contains_key("d") {
                    attrs.insert("d".into(), format!("{d}"));
                }
            }
            let prop = Prop { kind: kind.into(), p: pt(s.p), yaw: yaw(face), height: h, text: s.tags.get("text").cloned().unwrap_or_default(), source: "fill".into(), inferred: false, attrs, filled_by: by() };
            if kind == "car" {
                let footprint = prop.car_footprint();
                if m.props.iter().any(|p| p.kind == "car" && p.car_footprint().overlaps(footprint, 0.15)) {
                    return false;
                }
            }
            m.props.push(prop);
        }
        "element" => {
            let b = match s.host {
                Host::Wall { building, .. } | Host::Building(building) => building,
                _ => return false,
            };
            let mut attrs = attrs;
            if kind == "downpipe" && !attrs.contains_key("material") {
                let bld = &m.buildings[b];
                let mat = if bld.year.is_some_and(|y| y < 1965) || bld.wall_material == "stone" || matches!(bld.kind.as_str(), "church" | "cathedral" | "chapel" | "historic") {
                    "cast_iron"
                } else {
                    "pvc"
                };
                attrs.insert("material".into(), mat.into());
            }
            let z = row.z + if row.on_top { s.z } else { 0.0 };
            let height = if h > 0.0 { h } else { (s.z - z).max(0.0) };
            m.buildings[b].elements.push(Element { kind: kind.into(), p: pt(s.p), dir: pt(s.dir), z, size: [w, d, height], text: String::new(), colour: vec![], attrs, filled_by: by(), source: String::new() });
        }
        "opening" => {
            let Host::Wall { building, edge, along } = s.host else { return false };
            let mut opening = Opening { kind: kind.into(), part: None, ring: 0, edge, along, sill: row.z, width: w, height: h, reveal: 0.0, attrs, filled_by: by(), source: String::new() };
            if !fit_opening(&m.buildings[building], &mut opening) {
                return false;
            }
            m.buildings[building].openings.push(opening);
        }
        "furniture" => {
            let Host::Room { interior, level, room } = s.host else { return false };
            let r_poly = m
                .interiors
                .get(interior)
                .and_then(|it| it.levels.get(level))
                .and_then(|lv| lv.rooms.get(room))
                .map(|rm| gx::poly_of(&rm.rings));
            if let Some(poly) = r_poly.filter(|p| !p.0.is_empty()) {
                if w > 0.0 && d > 0.0 {
                    use geo::Contains;
                    let lat = gx::perp(face);
                    let hw = w * 0.5;
                    let hd = d * 0.5;
                    let corners = [
                        gx::add(gx::add(s.p, gx::mul(lat, hw)), gx::mul(face, hd)),
                        gx::add(gx::sub(s.p, gx::mul(lat, hw)), gx::mul(face, hd)),
                        gx::sub(gx::add(s.p, gx::mul(lat, hw)), gx::mul(face, hd)),
                        gx::sub(gx::sub(s.p, gx::mul(lat, hw)), gx::mul(face, hd)),
                    ];
                    if corners.iter().any(|&c| !poly.contains(&geo::Point::from(c))) {
                        return false;
                    }
                }
            } else {
                let b = &m.buildings[m.interiors[interior].building];
                let br = crate::common::outer(b);
                if br.len() >= 4 && w > 0.0 {
                    let lat = gx::perp(face);
                    let hw = w * 0.5;
                    let hd = d * 0.5;
                    let corners = [
                        gx::add(gx::add(s.p, gx::mul(lat, hw)), gx::mul(face, hd)),
                        gx::add(gx::sub(s.p, gx::mul(lat, hw)), gx::mul(face, hd)),
                        gx::sub(gx::add(s.p, gx::mul(lat, hw)), gx::mul(face, hd)),
                        gx::sub(gx::sub(s.p, gx::mul(lat, hw)), gx::mul(face, hd)),
                    ];
                    if corners.iter().any(|&c| !crate::common::inside(c, &br) || gx::line_dist(c, &br) < 0.18) {
                        return false;
                    }
                }
            }
            let mut attrs = attrs;
            attrs.insert("width".into(), format!("{w}"));
            attrs.insert("depth".into(), format!("{d}"));
            m.interiors[interior].levels[level].furniture.push(Prop { kind: kind.into(), p: pt(s.p), yaw: yaw(face), height: h, text: String::new(), source: "fill".into(), inferred: false, attrs, filled_by: by() });
        }
        "shrub" => {
            let depth = if d > 0.0 { d } else { w };
            m.shrubs.push(Shrub { rings: vec![rect(s.p, face, w, depth)], height: h, source: "fill".into(), inferred: false, filled_by: by(), ..Default::default() });
        }
        "surface" => {
            let depth = if d > 0.0 { d } else { w };
            let ring = rect(s.p, face, w, depth);
            let lift = if kind == "tree_pit" { crate::common::raised_lift_at(m, s.p) } else { 0.0 };
            if crate::common::is_hard_surface(kind) {
                let poly = gx::poly_of(&vec![ring.clone()]);
                crate::common::subtract_soft_surfaces(m, &poly);
            }
            m.surfaces.push(Surface { kind: kind.into(), rings: vec![ring], lot: None, inferred: false, source: "fill".into(), lift, filled_by: by(), ..Default::default() });
        }
        "marking" => {
            let half = gx::mul(face, d.max(w) * 0.5);
            m.markings.push(Marking { kind: kind.into(), line: vec![pt(gx::sub(s.p, half)), pt(gx::add(s.p, half))], width: w, dash: [0.0, 0.0], color: row.attrs.get("colour").cloned().unwrap_or_default(), inferred: false, filled_by: by(), attrs: Default::default() });
        }
        _ => return false,
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::schema::Part;

    #[test]
    fn vents_attach_to_the_grounded_part_and_avoid_a_door_on_its_reversed_edge() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap();
        map::defs::init(root);
        let rings = vec![vec![[0.0, 0.0], [6.0, 0.0], [6.0, 4.0], [0.0, 4.0], [0.0, 0.0]]];
        let mut reversed = rings.clone();
        reversed[0].reverse();
        let door = Opening { part: Some(1), kind: "door".into(), edge: 3, along: 4.0, width: 1.0, height: 2.1, ..Opening::default() };
        let b = Building {
            rings,
            parts: vec![
                Part { rings: reversed.clone(), base: 3.0, eave: 6.0, ..Part::default() },
                Part { rings: reversed, base: 0.1, eave: 3.0, ..Part::default() },
            ],
            openings: vec![door],
            ..Building::default()
        };
        let vent = |along| Opening { kind: "wall_vent".into(), along, sill: 0.35, width: 0.22, height: 0.15, ..Opening::default() };
        assert!(!fit_opening(&b, &mut vent(2.0)));
        let mut other = vent(5.0);
        assert!(fit_opening(&b, &mut other));
        assert_eq!((other.part, other.edge), (Some(1), 3));
        assert!((other.along - 1.0).abs() < 1e-6);
        assert!((other.sill - 0.25).abs() < 1e-6);
        let mut flap = Opening { kind: "cat_flap".into(), ..vent(2.0) };
        assert!(fit_opening(&b, &mut flap));
    }
}
