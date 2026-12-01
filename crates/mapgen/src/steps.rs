use sim::map::{bbox, dist_seg, dist_to_boundary, dist_to_way, point_in_polygon, signed_area, MapData, Source, Vec2, YardKind, YardObject};

const SILL_M: f32 = 0.06;
const DECK_RISE_M: f32 = 0.3;

fn level_porches(m: &mut MapData) {
    for i in 0..m.yard_objects.len() {
        let y = &m.yard_objects[i];
        if !matches!(y.kind, YardKind::Porch | YardKind::Deck) || y.source != Source::Generated { continue }
        let Some(b) = m.buildings.iter().find(|b| y.outline.iter().any(|p| dist_to_boundary(&b.footprint, *p) < 0.3)) else { continue };
        let rise = b.base_m + SILL_M - m.yard_base(&y.outline);
        let kind = if y.kind == YardKind::Deck && rise < DECK_RISE_M { YardKind::Patio } else { y.kind };
        m.yard_objects[i].height_m = if kind == YardKind::Patio { kind.default_height_m() } else { rise.clamp(0.12, 2.5) };
        m.yard_objects[i].kind = kind;
    }
}

const REACH_M: f32 = 14.0;

pub fn add_steps(m: &mut MapData) -> usize {
    level_porches(m);
    let mut added = Vec::new();
    for (yi, deck) in m.yard_objects.iter().enumerate().filter(|(_, y)| matches!(y.kind, YardKind::Deck | YardKind::Porch) && y.height_m > 0.2) {
        let top = m.yard_base(&deck.outline) + deck.height_m;
        if m.yard_objects.iter().chain(&added).any(|y: &YardObject| y.kind == YardKind::Steps && y.outline.iter().skip(2).all(|p| dist_to_boundary(&deck.outline, *p) < 0.2)) { continue; }
        let centre = Vec2::new(deck.outline.iter().map(|p| p.x).sum::<f32>() / deck.outline.len() as f32, deck.outline.iter().map(|p| p.y).sum::<f32>() / deck.outline.len() as f32);
        let own = m.lots.iter().find(|l| point_in_polygon(centre, &l.outline));
        let (lo, hi) = bbox(&deck.outline);
        let near = |o: &[Vec2], r: f32| { let (a, b) = bbox(o); a.x - r < hi.x && b.x + r > lo.x && a.y - r < hi.y && b.y + r > lo.y };
        let rails: Vec<&[Vec2]> = m.fences.iter().flat_map(|f| f.points.windows(2)).filter(|s| near(s, REACH_M)).collect();
        let ways: Vec<_> = m.roads.iter().chain(&m.alleys).filter(|w| near(&w.points, REACH_M + w.outer_half())).collect();
        let walls: Vec<_> = m.buildings.iter().filter(|b| near(&b.footprint, REACH_M)).collect();
        let yard: Vec<_> = m.yard_objects.iter().enumerate().filter(|(i, y)| *i != yi && !matches!(y.kind, YardKind::Patio | YardKind::Driveway) && !crate::access::movable(y) && near(&y.outline, REACH_M)).map(|(_, y)| y).collect();
        let props: Vec<_> = m.props.iter().filter(|q| near(&[q.pos], REACH_M)).collect();
        let mut candidates = Vec::new();
        let sign = signed_area(&deck.outline).signum();
        for i in 0..deck.outline.len() {
            let (a, b) = (deck.outline[i], deck.outline[(i + 1) % deck.outline.len()]);
            let len = (b.x - a.x).hypot(b.y - a.y);
            let width = (len - 0.3).min(1.2);
            if width < 0.8 { continue; }
            let u = Vec2::new((b.x - a.x) / len, (b.y - a.y) / len);
            let outward = Vec2::new(u.y * sign, -u.x * sign);
            for fraction in [0.5f32, 0.25, 0.75] {
                let s = (len * fraction).clamp(width * 0.5 + 0.1, len - width * 0.5 - 0.1);
                let high = Vec2::new(a.x + u.x * s, a.y + u.y * s);
                let mut run = (deck.height_m / 0.18).ceil() * 0.28;
                let mut steps = YardObject { kind: YardKind::Steps, outline: Vec::new(), height_m: deck.height_m, colour: deck.colour, surface: None, source: Source::Generated };
                for _ in 0..3 {
                    let low = Vec2::new(high.x + outward.x * run, high.y + outward.y * run);
                    let offset = |p: Vec2, side: f32| Vec2::new(p.x + u.x * width * 0.5 * side, p.y + u.y * width * 0.5 * side);
                    steps.outline = vec![offset(low, -1.0), offset(low, 1.0), offset(high, 1.0), offset(high, -1.0)];
                    steps.height_m = top - m.step_base(&steps);
                    run = (steps.height_m / 0.18).ceil().max(1.0) * 0.28;
                }
                if !(0.2..=4.0).contains(&steps.height_m) { continue; }
                let low = Vec2::new((steps.outline[0].x + steps.outline[1].x) * 0.5, (steps.outline[0].y + steps.outline[1].y) * 0.5);
                if (high.x - low.x).hypot(high.y - low.y) / (steps.step_count() as f32) < 0.25 { continue; }
                if rails.iter().any(|s| point_in_polygon(s[0], &steps.outline) || point_in_polygon(s[1], &steps.outline)
                    || (0..4).any(|i| crate::gamify::drivable::seg_cross(s[0], s[1], steps.outline[i], steps.outline[(i + 1) % 4]).is_some())) { continue; }
                let fits = (0..=12).all(|j| (0..=4).all(|k| {
                    let t = j as f32 / 12.0;
                    let p = Vec2::new(low.x + (high.x - low.x) * t + u.x * width * (k as f32 / 4.0 - 0.5), low.y + (high.y - low.y) * t + u.y * width * (k as f32 / 4.0 - 0.5));
                    m.in_bounds(p) && own.is_none_or(|l| point_in_polygon(p, &l.outline) || dist_to_boundary(&l.outline, p) < 0.05)
                        && !m.is_blocked(p) && !ways.iter().any(|r| dist_to_way(p, r) < r.outer_half() + 0.2)
                        && !walls.iter().any(|b| dist_to_boundary(&b.footprint, p) < 0.25)
                        && !rails.iter().any(|s| dist_seg(p, s[0], s[1]) < 0.2)
                        && !yard.iter().copied().chain(&added).any(|y| point_in_polygon(p, &y.outline))
                        && !props.iter().any(|q| {
                            let radius = match q.kind { sim::map::PropKind::Tree => Some(0.4), sim::map::PropKind::Hedge => Some(0.8), _ => q.kind.solid_box().map(|(w, d, _)| w.max(d) * 0.5) };
                            radius.is_some_and(|r| (q.pos.x - p.x).hypot(q.pos.y - p.y) < r + 0.2)
                        })
                }));
                if !fits { continue; }
                let distance = m.paths.iter().chain(&m.roads).chain(&m.alleys).map(|w| dist_to_way(low, w)).fold(100.0f32, f32::min);
                candidates.push((distance, steps));
            }
        }
        if let Some((_, steps)) = candidates.into_iter().min_by(|a, b| a.0.total_cmp(&b.0)) { added.push(steps); }
    }
    let count = added.len();
    for y in m.yard_objects.iter_mut().filter(|y| y.kind == YardKind::Deck && y.height_m > 0.2) {
        if added.iter().any(|s| s.outline.iter().skip(2).all(|p| dist_to_boundary(&y.outline, *p) < 0.2)) { continue }
        if y.source == Source::Generated { (y.kind, y.height_m) = (YardKind::Patio, YardKind::Patio.default_height_m()); }
        else if y.height_m <= 0.75 { y.height_m = 0.18; }
    }
    m.yard_objects.retain(|y| !crate::access::movable(y) || !added.iter().any(|s| s.outline.iter().any(|p| point_in_polygon(*p, &y.outline)) || y.outline.iter().any(|p| point_in_polygon(*p, &s.outline))));
    m.yard_objects.extend(added);
    count
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raised_deck_gets_bounded_steps_and_keeps_source_geometry() {
        let mut m = sim::map::test_map();
        m.buildings.clear();
        m.areas.clear();
        m.props.clear();
        m.fences.clear();
        m.lots.clear();
        m.roads.clear();
        m.alleys.clear();
        m.paths.clear();
        let deck = YardObject { kind: YardKind::Deck, outline: vec![Vec2::new(20.0, 20.0), Vec2::new(25.0, 20.0), Vec2::new(25.0, 25.0), Vec2::new(20.0, 25.0)], height_m: 1.4, colour: Some([180, 120, 100]), surface: None, source: Source::Observed };
        m.yard_objects = vec![deck.clone()];
        m.build_index();
        assert_eq!(add_steps(&mut m), 1);
        let steps = &m.yard_objects[1];
        assert!(steps.height_m / steps.step_count() as f32 <= 0.18001);
        let high = Vec2::new((steps.outline[2].x + steps.outline[3].x) * 0.5, (steps.outline[2].y + steps.outline[3].y) * 0.5);
        assert!((m.step_height(steps, high) - 1.4).abs() < 0.001);
        assert_eq!(m.yard_objects[0], deck);
        assert_eq!(add_steps(&mut m), 0);
    }
}
