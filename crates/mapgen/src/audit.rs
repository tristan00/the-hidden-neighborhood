
mod coherence;
mod ground;
pub mod interiors;
mod objects;
pub use objects::tight;

use crate::{features, gamify_area};
use sim::map::{AreaKind, MapData, PropKind, Source, Vec2};

pub struct Check {
    pub name: String,
    pub value: String,
    pub pass: bool,
    pub hard: bool,
}

fn check(out: &mut Vec<Check>, name: &str, value: String, pass: bool, hard: bool) {
    out.push(Check { name: name.into(), value, pass, hard });
}

fn v(p: area::Vec2) -> Vec2 {
    Vec2::new(p.x, p.y)
}

fn centroid(poly: &[Vec2]) -> Vec2 {
    let n = poly.len().max(1) as f32;
    Vec2::new(poly.iter().map(|p| p.x).sum::<f32>() / n, poly.iter().map(|p| p.y).sum::<f32>() / n)
}

fn area_of(poly: &[Vec2]) -> f32 {
    let mut s = 0.0;
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
        s += a.x * b.y - b.x * a.y;
    }
    (s / 2.0).abs()
}

fn dist_seg(p: Vec2, a: Vec2, b: Vec2) -> f32 {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let l2 = dx * dx + dy * dy;
    let t = if l2 > 0.0 { (((p.x - a.x) * dx + (p.y - a.y) * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
    (p.x - a.x - t * dx).hypot(p.y - a.y - t * dy)
}

fn inside(p: Vec2, poly: &[Vec2]) -> bool {
    let mut c = false;
    let mut j = poly.len().wrapping_sub(1);
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[j]);
        if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
            c = !c;
        }
        j = i;
    }
    c
}

fn pct(n: usize, d: usize) -> String {
    if d == 0 {
        "n/a".into()
    } else {
        format!("{:.1} % ({n}/{d})", 100.0 * n as f64 / d as f64)
    }
}

pub fn audit(a: &area::Area, seeds: &[u64]) -> Vec<Check> {
    let mut out = Vec::new();
    let mut maps = Vec::new();
    for &s in seeds {
        match gamify_area(a, s) {
            Ok(m) => maps.push(m),
            Err(e) => {
                check(&mut out, &format!("valid map, seed {s}"), e.to_string(), false, true);
                return out;
            }
        }
    }
    check(&mut out, "valid map (MapData::validate), every seed", format!("{} seeds", seeds.len()), true, true);
    let again = gamify_area(a, seeds[0]).map(|m| m.content_hash()).ok();
    let h0 = maps[0].content_hash();
    check(&mut out, "same seed twice, same hash", format!("{h0:016x} / {}", again.map_or("error".into(), |h| format!("{h:016x}"))), again == Some(h0), true);
    let hashes: std::collections::BTreeSet<u64> = maps.iter().map(|m| m.content_hash()).collect();
    check(&mut out, "different seeds, different maps", format!("{} distinct of {}", hashes.len(), maps.len()), hashes.len() == maps.len() || maps.len() < 2, true);
    let m = &maps[0];

    let all_buildings: Vec<&area::Building> = a.properties.iter().flat_map(|p| p.buildings.iter()).chain(a.buildings.iter()).collect();
    let find = |mb: &[sim::map::Building], fp: &[Vec2]| -> Option<usize> {
        let c = centroid(fp);
        let ar = area_of(fp);
        mb.iter().position(|b| {
            let d = centroid(&b.footprint);
            (d.x - c.x).abs() < 0.5 && (d.y - c.y).abs() < 0.5 && (d.x - c.x).hypot(d.y - c.y) < 0.5 && (area_of(&b.footprint) - ar).abs() <= 0.05 * ar.max(1.0)
        })
    };
    let mut missing: Vec<String> = Vec::new();
    let mut carved = 0usize;
    let mut lost_out = 0usize;
    let (mut kept, mut eave_n, mut eave_ok, mut st_n, mut st_ok, mut roof_n, mut roof_ok) = (0, 0, 0, 0, 0, 0, 0);
    for b in &all_buildings {
        let fp: Vec<Vec2> = b.footprint.iter().map(|p| v(*p)).collect();
        let Some(i) = find(&m.buildings, &fp) else {
            let ar = area_of(&fp);
            let on = |q: Vec2| inside(q, &fp) || (0..fp.len()).any(|i| dist_seg(q, fp[i], fp[(i + 1) % fp.len()]) < 0.05);
            if m.buildings.iter().any(|mb| area_of(&mb.footprint) < ar && (inside(centroid(&mb.footprint), &fp) || mb.footprint.iter().filter(|q| on(**q)).count() * 4 >= mb.footprint.len() * 3)) {
                carved += 1;
                continue;
            }
            if b.kind.is_outbuilding() {
                lost_out += 1;
                continue;
            }
            if missing.len() < 4 {
                let c = centroid(&fp);
                let near = m.buildings.iter().map(|b| (centroid(&b.footprint), area_of(&b.footprint))).min_by(|x, y| ((x.0.x - c.x).hypot(x.0.y - c.y)).total_cmp(&(y.0.x - c.x).hypot(y.0.y - c.y)));
                missing.push(match near {
                    Some((d, ar)) => format!("{:?} {:.0} m2 at ({:.0},{:.0}): nearest {:.1} m off, {:.0} m2", b.kind, area_of(&fp), c.x, c.y, (d.x - c.x).hypot(d.y - c.y), ar),
                    None => "no buildings".into(),
                });
            }
            continue;
        };
        kept += 1;
        let mb = &m.buildings[i];
        if let Some(e) = b.eaves_m {
            eave_n += 1;
            eave_ok += ((mb.height - e).abs() <= 0.25) as usize;
        }
        if let Some(s) = b.storeys {
            st_n += 1;
            st_ok += ((mb.storeys - s).abs() < 0.001) as usize;
        }
        if let Some(r) = b.roof.shape {
            roof_n += 1;
            let want = crate::import::roof_shape(r);
            roof_ok += (mb.roof.shape == want) as usize;
        }
    }
    let nb = all_buildings.len();
    check(&mut out, "observed buildings carved for a passage", pct(carved, nb), carved == 0, true);
    check(&mut out, "observed outbuildings lost", pct(lost_out, nb), lost_out == 0, true);
    check(&mut out, "observed building footprints kept", format!("{}{}", pct(kept, nb), if missing.is_empty() { String::new() } else { format!("; e.g. {}", missing.join("; ")) }), kept == nb, true);
    check(&mut out, "measured eave kept (0.25 m)", pct(eave_ok, eave_n), eave_ok == eave_n, true);
    check(&mut out, "storeys kept", pct(st_ok, st_n), st_ok == st_n, true);
    check(&mut out, "roof shape kept", pct(roof_ok, roof_n), roof_ok == roof_n, true);
    let tagged: Vec<Vec2> = a.barriers.iter().chain(a.properties.iter().flat_map(|p| &p.yard.barriers)).filter(|b| crate::import::mapped(b)).flat_map(|b| b.line.windows(2)).flat_map(|w| {
        let n = (w[1].x - w[0].x).hypot(w[1].y - w[0].y).ceil().max(1.0);
        (0..n as usize).map(move |k| { let t = (k as f32 + 0.5) / n; Vec2::new(w[0].x + (w[1].x - w[0].x) * t, w[0].y + (w[1].y - w[0].y) * t) })
    }).filter(|p| !m.buildings.iter().any(|b| inside(*p, &b.footprint) || sim::map::dist_to_boundary(&b.footprint, *p) < 0.7) && !m.yard_objects.iter().any(|y| y.kind == sim::map::YardKind::Driveway && (inside(*p, &y.outline) || sim::map::dist_to_boundary(&y.outline, *p) < 0.9)) && !m.roads.iter().chain(&m.alleys).any(|w| sim::map::dist_to_way(*p, w) < w.width * 0.5 + 0.5)).collect();
    let laid = tagged.iter().filter(|p| m.fences.iter().map(|f| &f.points).chain(&m.walls).any(|f| f.windows(2).any(|s| dist_seg(**p, s[0], s[1]) < 0.5))).count();
    check(&mut out, "mapped barriers, by length (0.5 m; not at walls, drives, streets)", pct(laid, tagged.len()), laid * 10 >= tagged.len() * 9, true);
    let shaped: Vec<&area::Feature> = a.properties.iter().flat_map(|p| &p.yard.features).chain(&a.features).filter(|f| !matches!(f.kind, area::FeatureKind::Driveway | area::FeatureKind::Patio)).collect();
    let stands = shaped.iter().filter(|f| {
        let c = centroid(&f.outline.iter().copied().map(v).collect::<Vec<_>>());
        m.yard_objects.iter().any(|y| y.kind == crate::import::yard_kind(f.kind) && y.source != Source::Generated && inside(c, &y.outline) || y.kind == crate::import::yard_kind(f.kind) && (centroid(&y.outline).x - c.x).hypot(centroid(&y.outline).y - c.y) < 1.5)
    }).count();
    check(&mut out, "yard features (but photo paving) in place", pct(stands, shaped.len()), stands * 20 >= shaped.len() * 19, true);
    let register = crate::plots::cadastral(a);
    let kept_lots = a.properties.iter().filter(|p| { let o: Vec<Vec2> = p.lot.boundary.iter().map(|q| v(*q)).collect(); let c = centroid(&o); m.lots.iter().any(|l| (centroid(&l.outline).x - c.x).hypot(centroid(&l.outline).y - c.y) < 0.5) }).count();
    check(&mut out, "plots kept where a register gives them", if register { pct(kept_lots, a.properties.len()) } else { "no register".into() }, !register || kept_lots == a.properties.len(), true);
    let ground = { let mut g = m.clone(); g.build_index(); g };
    let tree_pos: Vec<(Vec2, f32)> = a.properties.iter().flat_map(|p| p.yard.trees.iter()).chain(a.trees.iter()).map(|t| {
        let p = v(t.position);
        (p, crate::placing::crown(t).filter(|_| !ground.footing(p).cover.soft()).map_or(0.5, |r| r + 0.1))
    }).collect();
    let map_trees: Vec<Vec2> = m.props.iter().filter(|p| p.kind == PropKind::Tree).map(|p| p.pos).collect();
    let mut tidx: std::collections::HashMap<(i32, i32), Vec<Vec2>> = std::collections::HashMap::new();
    for p in &map_trees {
        tidx.entry(((p.x / 4.0).floor() as i32, (p.y / 4.0).floor() as i32)).or_default().push(*p);
    }
    let trees_ok = tree_pos.iter().filter(|(t, reach)| {
        let (ci, cj) = ((t.x / 4.0).floor() as i32, (t.y / 4.0).floor() as i32);
        (ci - 2..=ci + 2).any(|i| (cj - 2..=cj + 2).any(|j| tidx.get(&(i, j)).into_iter().flatten().any(|q| (q.x - t.x).hypot(q.y - t.y) < *reach)))
    }).count();
    check(&mut out, "area trees on the map (0.5 m; a crown seen over hard ground: rooted within the crown)", pct(trees_ok, tree_pos.len()), trees_ok as f64 >= 0.99 * tree_pos.len() as f64, true);
    let real = |mm: &MapData| -> (usize, usize, Vec<u64>) {
        let fh: Vec<u64> = mm.fences.iter().filter(|f| f.source != Source::Generated).map(|f| f.points.iter().fold(0u64, |h, p| h.wrapping_mul(31).wrapping_add((p.x * 100.0) as i64 as u64 ^ ((p.y * 100.0) as i64 as u64) << 1))).collect();
        (mm.lots.len(), all_buildings.iter().filter(|b| find(&mm.buildings, &b.footprint.iter().map(|p| v(*p)).collect::<Vec<_>>()).is_some()).count(), fh)
    };
    let r0 = real(m);
    let diff: Vec<String> = maps.iter().zip(seeds).skip(1).filter_map(|(mm, sd)| {
        let r = real(mm);
        (r != r0).then(|| {
            let len = |x: &MapData| -> f32 { x.fences.iter().filter(|f| f.source != Source::Generated).map(|f| f.points.windows(2).map(|w| (w[1].x - w[0].x).hypot(w[1].y - w[0].y)).sum::<f32>()).sum() };
            format!("seed {sd}: lots {} vs {}, buildings {} vs {}, measured fences {} ({:.0} m) vs {} ({:.0} m)", r.0, r0.0, r.1, r0.1, r.2.len(), len(mm), r0.2.len(), len(m))
        })
    }).collect();
    let lots_same = maps.iter().all(|mm| mm.lots.len() == m.lots.len() && mm.lots.iter().zip(&m.lots).all(|(x, y)| x.outline == y.outline));
    check(&mut out, "lots identical across seeds", if lots_same { "yes".into() } else { "no".into() }, lots_same, true);
    check(&mut out, "real buildings and measured fences identical across seeds", if diff.is_empty() { "yes".into() } else { diff.join("; ") }, diff.is_empty(), false);

    let mut mm = m.clone();
    mm.build_index();
    let (w, h) = (mm.width.floor() as i32, mm.height.floor() as i32);
    let id = |x: i32, y: i32| (y * w + x) as usize;
    let mut reach = vec![false; (w * h).max(0) as usize];
    let s0 = (mm.spawn.x.floor() as i32, mm.spawn.y.floor() as i32);
    let mut stack = vec![s0];
    if s0.0 >= 0 && s0.1 >= 0 && s0.0 < w && s0.1 < h {
        reach[id(s0.0, s0.1)] = true;
    }
    while let Some((x, y)) = stack.pop() {
        for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let (nx, ny) = (x + dx, y + dy);
            if nx < 0 || ny < 0 || nx >= w || ny >= h || reach[id(nx, ny)] || mm.is_blocked(Vec2::new(nx as f32 + 0.5, ny as f32 + 0.5)) {
                continue;
            }
            reach[id(nx, ny)] = true;
            stack.push((nx, ny));
        }
    }
    let yards: Vec<usize> = (0..mm.areas.len()).filter(|&i| mm.areas[i].kind == AreaKind::Yard).collect();
    let (mut with_ground, mut reached, mut entr_ok, mut entr_none, mut no_ground, mut courtyards) = (0, 0, 0, 0, 0, 0);
    let mut sealed = Vec::new();
    let mut closed: Vec<String> = Vec::new();
    for &yi in &yards {
        let poly = &mm.areas[yi].polygon;
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for p in poly {
            x0 = x0.min(p.x);
            y0 = y0.min(p.y);
            x1 = x1.max(p.x);
            y1 = y1.max(p.y);
        }
        let (mut free, mut hit) = (false, false);
        'cells: for y in (y0.floor().max(0.0) as i32)..(y1.ceil() as i32).min(h) {
            for x in (x0.floor().max(0.0) as i32)..(x1.ceil() as i32).min(w) {
                let c = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                if !inside(c, poly) || mm.is_blocked(c) {
                    continue;
                }
                free = true;
                if reach[id(x, y)] {
                    hit = true;
                    break 'cells;
                }
            }
        }
        if free {
            with_ground += 1;
            reached += hit as usize;
            if !hit && sealed.len() < 3 {
                let c = centroid(poly);
                sealed.push(format!("({:.0}, {:.0})", c.x, c.y));
            }
        }
        if !free {
            no_ground += 1;
            continue;
        }
        let e = features::yard_entrances(&mm, yi);
        entr_ok += (e >= features::MIN_ENTRANCES) as usize;
        let fenced = !features::gate_runs(&mm, poly).is_empty();
        if e == 0 && !fenced {
            courtyards += 1;
        }
        entr_none += (e == 0 && fenced) as usize;
        if e == 0 && fenced && closed.len() < 3 {
            let c = centroid(poly);
            closed.push(format!("({:.0}, {:.0})", c.x, c.y));
        }
    }
    check(&mut out, "yards whose open ground joins the spawn's", format!("{}{}", pct(reached, with_ground), if sealed.is_empty() { String::new() } else { format!("; e.g. {}", sealed.join(" ")) }), reached == with_ground, true);
    check(&mut out, "lots their building covers whole (no garden; left out below)", pct(no_ground, yards.len()), true, false);
    check(&mut out, "gardens boxed in by buildings (courtyards, entered through the house)", pct(courtyards, with_ground), true, false);
    check(&mut out, "gardens with no way in (fenced all round, no opening)", format!("{}{}", pct(entr_none, with_ground), if closed.is_empty() { String::new() } else { format!("; e.g. {}", closed.join(" ")) }), entr_none == 0, true);
    check(&mut out, &format!("gardens with {}+ ways in (features promises it where a fence can be cut)", features::MIN_ENTRANCES), pct(entr_ok, with_ground), entr_ok == with_ground, false);

    ground::ground(a, m, &mut out);
    interiors::interiors(m, &mut out);
    coherence::coherence(a, m, seeds[0], &mut out);
    out
}
