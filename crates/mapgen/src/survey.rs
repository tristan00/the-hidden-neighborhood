//! A survey of real neighbourhoods: what the sources measured about each home, its lot and its street, so that
//! regional choices (wall and roof materials, roof shapes, storeys, how big lots are, how often yards are fenced or
//! hedged, pools, sheds, trees) can come from data instead of hand-written rules per place.
//!
//! A survey runs the map build's observed stages only ([`crate::observe_sources`]): nothing generated is recorded.
//! Every value carries where it came from (`osm`, `overture`, `lidar`, `photo`, `assessor`, `streets` or `synth`
//! for lot lines drawn from the street layout), and a value no source gave is `null`, so statistics count only what
//! was seen. One place gives one JSON record (one line), with one entry per home.

use crate::detect::Px;
use crate::gather::Gathered;
use crate::osm::Tags;
use sim::map::{BuildingKind, FenceMaterial, MapData, PropKind, RoofShape, Source, Vec2, YardKind};
use std::fmt::Write as _;
use std::io::Write as _;

/// Where a surveyed place is and what it was picked as.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlaceMeta {
    pub id: String,
    pub city: String,
    /// ISO 3166-1 alpha-2.
    pub country: String,
    /// First-level division (state, province, region), as the place list gives it.
    pub admin1: String,
    pub lat: f64,
    pub lon: f64,
    /// The city the spot was drawn round: its population and centre (distance to the centre is a covariate).
    pub city_pop: u32,
    pub centre_lat: f64,
    pub centre_lon: f64,
}

impl PlaceMeta {
    /// Candidates drawn round one city share a group (the id up to its last `-`): the runner surveys the first
    /// residential one.
    pub fn group(&self) -> &str {
        self.id.rsplit_once('-').map_or(&self.id, |(g, _)| g)
    }
}

/// Tags of the OSM (or Overture, or LiDAR-roof) way a building came from.
struct Origin<'a> {
    tags: Option<&'a Tags>,
}

impl Origin<'_> {
    fn tag(&self, k: &str) -> Option<&str> {
        self.tags.and_then(|t| t.get(k)).map(String::as_str)
    }
    fn source(&self) -> &'static str {
        match self.tag("source") {
            Some(s) if s.starts_with("Overture") => "overture",
            Some("LiDAR roof") => "lidar",
            _ if self.tags.is_some() => "osm",
            _ => "unknown",
        }
    }
}

fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            c if (c as u32) < 0x20 => {
                let _ = write!(o, "\\u{:04x}", c as u32);
            }
            c => o.push(c),
        }
    }
    o.push('"');
    o
}
fn opt_s(v: Option<&str>) -> String {
    v.map_or("null".into(), esc)
}
fn opt_f(v: Option<f32>, dp: usize) -> String {
    v.filter(|x| x.is_finite()).map_or("null".into(), |x| format!("{x:.dp$}"))
}

fn centroid(p: &[Vec2]) -> Vec2 {
    let k = p.len().max(1) as f32;
    Vec2::new(p.iter().map(|v| v.x).sum::<f32>() / k, p.iter().map(|v| v.y).sum::<f32>() / k)
}
fn area(p: &[Vec2]) -> f32 {
    sim::map::signed_area(p).abs()
}
fn inside(p: Vec2, poly: &[Vec2]) -> bool {
    sim::map::point_in_polygon(p, poly)
}

/// The leading year of an OSM `start_date` ("1925", "1925-06", "c1925", "~1925", "1920s" as 1925).
fn osm_year(v: &str) -> Option<u16> {
    let digits: String = v.chars().skip_while(|c| !c.is_ascii_digit()).take(4).collect();
    let y: u16 = digits.parse().ok()?;
    let y = if v.contains(&format!("{y}s")) && y % 10 == 0 { y + 5 } else { y };
    (1500..=2030).contains(&y).then_some(y)
}

fn roof_name(s: RoofShape) -> &'static str {
    match s {
        RoofShape::Flat => "flat",
        RoofShape::Gabled => "gabled",
        RoofShape::Hipped => "hipped",
        RoofShape::Skillion => "skillion",
        _ => "other",
    }
}

fn kind_name(k: BuildingKind) -> &'static str {
    match k {
        BuildingKind::House => "house",
        BuildingKind::Terrace => "terrace",
        BuildingKind::Apartments => "apartments",
        BuildingKind::Shop => "shop",
        BuildingKind::Restaurant => "restaurant",
        BuildingKind::School => "school",
        BuildingKind::Shed => "shed",
        BuildingKind::Garage => "garage",
        BuildingKind::Other => "other",
    }
}

fn fence_name(m: FenceMaterial) -> &'static str {
    match m {
        FenceMaterial::Wood => "wood",
        FenceMaterial::ChainLink => "chainlink",
        FenceMaterial::Metal => "metal",
        FenceMaterial::Brick => "brick",
        FenceMaterial::Stone => "stone",
        FenceMaterial::Hedge => "hedge",
    }
}

/// Median roof colour the photo shows inside a footprint (its building pixels at least 1.2 m in from the walls), and
/// the share of the footprint those pixels are (low under trees).
fn roof_colour(g: &Gathered, classes: &crate::detect::ClassMap, fp: &[Vec2]) -> Option<([u8; 3], f32)> {
    let a = g.aerial.as_ref()?;
    if a.w != classes.w || a.h != classes.h {
        return None;
    }
    let mpp = classes.mpp as f32;
    let (lo, hi) = sim::map::bbox(fp);
    let c0 = (lo.x / mpp).floor().max(0.0) as usize;
    let c1 = ((hi.x / mpp).ceil() as usize).min(classes.w);
    let r0 = ((classes.size as f32 - hi.y) / mpp).floor().max(0.0) as usize;
    let r1 = (((classes.size as f32 - lo.y) / mpp).ceil() as usize).min(classes.h);
    let (mut rs, mut gs, mut bs) = (Vec::new(), Vec::new(), Vec::new());
    let mut total = 0usize;
    for r in r0..r1 {
        for c in c0..c1 {
            let p = Vec2::new((c as f32 + 0.5) * mpp, classes.size as f32 - (r as f32 + 0.5) * mpp);
            if !inside(p, fp) || sim::map::dist_to_boundary(fp, p) < 1.2 {
                continue;
            }
            total += 1;
            if classes.px[r * classes.w + c] != Px::Building {
                continue;
            }
            let k = (r * a.w + c) * 3;
            rs.push(a.rgb[k]);
            gs.push(a.rgb[k + 1]);
            bs.push(a.rgb[k + 2]);
        }
    }
    if rs.len() < 6 {
        return None;
    }
    let med = |v: &mut Vec<u8>| {
        v.sort_unstable();
        v[v.len() / 2]
    };
    let share = rs.len() as f32 / total.max(1) as f32;
    Some(([med(&mut rs), med(&mut gs), med(&mut bs)], share))
}

/// Lot edge classes: front (nearest a street), back (facing away from the front), side.
#[derive(Clone, Copy, PartialEq)]
enum Edge {
    Front,
    Side,
    Back,
}

fn edge_classes(m: &MapData, lot: &[Vec2]) -> Vec<Edge> {
    let n = lot.len();
    let mid = |i: usize| Vec2::new((lot[i].x + lot[(i + 1) % n].x) * 0.5, (lot[i].y + lot[(i + 1) % n].y) * 0.5);
    let road_d = |p: Vec2| m.roads.iter().map(|w| sim::map::dist_to_way(p, w) - w.width * 0.5).fold(f32::MAX, f32::min);
    let d: Vec<f32> = (0..n).map(|i| road_d(mid(i))).collect();
    let best = d.iter().copied().fold(f32::MAX, f32::min);
    let c = centroid(lot);
    let fronts: Vec<usize> = (0..n).filter(|&i| d[i] < 25.0 && d[i] <= best + 3.0).collect();
    let fdir: Vec<Vec2> = fronts
        .iter()
        .map(|&i| {
            let v = Vec2::new(mid(i).x - c.x, mid(i).y - c.y);
            let l = v.x.hypot(v.y).max(1e-3);
            Vec2::new(v.x / l, v.y / l)
        })
        .collect();
    (0..n)
        .map(|i| {
            if fronts.contains(&i) {
                return Edge::Front;
            }
            let v = Vec2::new(mid(i).x - c.x, mid(i).y - c.y);
            let l = v.x.hypot(v.y).max(1e-3);
            let back = !fdir.is_empty() && fdir.iter().all(|f| (v.x * f.x + v.y * f.y) / l < -0.5);
            if back { Edge::Back } else { Edge::Side }
        })
        .collect()
}

/// Fence cover of a lot's boundary per edge class: (share fenced, share hedged, mean height of what is fenced, sampled
/// metres), leaving out the stretches a building wall runs along (the wall is the boundary there).
fn fence_cover(m: &MapData, lot: &[Vec2], classes: &[Edge], want: Edge) -> Option<(f32, f32, f32, f32)> {
    let n = lot.len();
    let (mut tot, mut fenced, mut hedged, mut hsum) = (0u32, 0u32, 0u32, 0f32);
    for i in 0..n {
        if classes[i] != want {
            continue;
        }
        let (a, b) = (lot[i], lot[(i + 1) % n]);
        let len = (b.x - a.x).hypot(b.y - a.y);
        let k = (len / 0.5).ceil().max(1.0) as usize;
        for j in 0..k {
            let t = (j as f32 + 0.5) / k as f32;
            let p = Vec2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t);
            if p.x < 0.5 || p.y < 0.5 || p.x > m.width - 0.5 || p.y > m.height - 0.5 {
                continue;
            }
            if m.buildings.iter().any(|bd| inside(p, &bd.footprint) || sim::map::dist_to_boundary(&bd.footprint, p) < 0.6) {
                continue;
            }
            tot += 1;
            let near = m.fences.iter().filter(|f| f.points.windows(2).any(|s| sim::map::dist_seg(p, s[0], s[1]) < 0.75)).max_by(|x, y| x.height.total_cmp(&y.height));
            if let Some(f) = near {
                fenced += 1;
                hsum += f.height;
                if f.material == FenceMaterial::Hedge {
                    hedged += 1;
                }
            }
        }
    }
    (tot >= 4).then(|| (fenced as f32 / tot as f32, hedged as f32 / tot as f32, if fenced > 0 { hsum / fenced as f32 } else { 0.0 }, tot as f32 * 0.5))
}

/// Share of a lot's edges of one class (left out: stretches along a building wall) within 0.75 m of one of `lines`.
fn line_cover(m: &MapData, lot: &[Vec2], classes: &[Edge], want: Edge, lines: &[&[Vec2]]) -> Option<f32> {
    let n = lot.len();
    let (mut tot, mut hit) = (0u32, 0u32);
    for i in 0..n {
        if classes[i] != want {
            continue;
        }
        let (a, b) = (lot[i], lot[(i + 1) % n]);
        let len = (b.x - a.x).hypot(b.y - a.y);
        let k = (len / 0.5).ceil().max(1.0) as usize;
        for j in 0..k {
            let t = (j as f32 + 0.5) / k as f32;
            let p = Vec2::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t);
            if p.x < 0.5 || p.y < 0.5 || p.x > m.width - 0.5 || p.y > m.height - 0.5 {
                continue;
            }
            if m.buildings.iter().any(|bd| inside(p, &bd.footprint) || sim::map::dist_to_boundary(&bd.footprint, p) < 0.6) {
                continue;
            }
            tot += 1;
            if lines.iter().any(|l| l.windows(2).any(|s| sim::map::dist_seg(p, s[0], s[1]) < 0.75)) {
                hit += 1;
            }
        }
    }
    (tot >= 4).then(|| hit as f32 / tot as f32)
}

/// Canopy share of the open part of a lot: LiDAR vegetation cells where there is LiDAR, else the photo's canopy pixels.
fn canopy_share(obs: &crate::Observed, lot: &[Vec2]) -> Option<(f32, &'static str)> {
    let m = &obs.map;
    let open = |p: Vec2| inside(p, lot) && !m.buildings.iter().any(|b| inside(p, &b.footprint));
    let (lo, hi) = sim::map::bbox(lot);
    let mut samples = Vec::new();
    let mut y = lo.y + 0.5;
    while y < hi.y {
        let mut x = lo.x + 0.5;
        while x < hi.x {
            let p = Vec2::new(x, y);
            if open(p) {
                samples.push(p);
            }
            x += 1.0;
        }
        y += 1.0;
    }
    if samples.len() < 10 {
        return None;
    }
    if let Some(g) = &obs.grids {
        let veg = samples.iter().filter(|p| g.cell_of(p.x, p.y).is_some_and(|c| g.veg[c] && g.ndsm[c] > 2.0)).count();
        return Some((veg as f32 / samples.len() as f32, "lidar"));
    }
    let cm = obs.classes.as_ref()?;
    let mpp = cm.mpp as f32;
    let veg = samples
        .iter()
        .filter(|p| {
            let (c, r) = ((p.x / mpp) as usize, ((cm.size as f32 - p.y) / mpp) as usize);
            c < cm.w && r < cm.h && cm.px[r * cm.w + c] == Px::Canopy
        })
        .count();
    Some((veg as f32 / samples.len() as f32, "photo"))
}

/// The survey record of one place (one JSON object, no newlines).
pub fn record(meta: &PlaceMeta, g: &Gathered, obs: &crate::Observed, real_lots: usize, extra: &[crate::extra_sources::Obs], extra_notes: &[(&str, bool, String)]) -> String {
    let m = &obs.map;
    let proj = &obs.proj;
    // OSM-side building polygons with their tags.
    let is_building = |t: &Tags| t.get("building").is_some_and(|v| v != "no");
    let ways: Vec<(Vec<Vec2>, &Tags)> = obs
        .osm
        .ways
        .iter()
        .filter(|w| is_building(&w.tags) && w.geom.len() >= 3)
        .map(|w| {
            (
                w.geom.iter().map(|ll| {
                    let (x, y) = proj.project(*ll);
                    Vec2::new(x as f32, y as f32)
                })
                .collect(),
                &w.tags,
            )
        })
        .collect();
    let origin = |fp: &[Vec2]| {
        let c = centroid(fp);
        Origin { tags: ways.iter().find(|(poly, _)| inside(c, poly)).map(|(_, t)| *t) }
    };
    let photo = obs.classes.is_some();
    let lidar = obs.grids.is_some();
    let mut homes = Vec::new();
    for (bi, b) in m.buildings.iter().enumerate() {
        if !matches!(b.kind, BuildingKind::House | BuildingKind::Terrace | BuildingKind::Apartments) {
            continue;
        }
        let c = centroid(&b.footprint);
        if c.x < 0.0 || c.y < 0.0 || c.x > m.width || c.y > m.height {
            continue;
        }
        let o = origin(&b.footprint);
        let (lat, lon) = proj.unproject(c.x as f64, c.y as f64);
        let attached = m.buildings.iter().enumerate().any(|(j, x)| {
            j != bi && matches!(x.kind, BuildingKind::House | BuildingKind::Terrace | BuildingKind::Apartments) && crate::build::shares_wall(&b.footprint, &x.footprint, 6)
        });
        let li = m.lots.iter().position(|l| inside(c, &l.outline));
        let lot = li.map(|i| &m.lots[i]);
        let lidar_roof = b.roof.source == Source::Lidar;
        let osm_levels = o.tag("building:levels").and_then(|v| v.parse::<f32>().ok());
        let (storeys, st_src) = match lot.filter(|l| l.storeys > 0.0) {
            Some(l) => (Some(l.storeys), "assessor"),
            None if lidar_roof => (Some(b.storeys as f32), "lidar"),
            None => match osm_levels {
                Some(v) => (Some(v), "osm"),
                None => (None, "none"),
            },
        };
        let (year, yr_src) = match lot.filter(|l| l.year_built > 0) {
            Some(l) => (Some(l.year_built), "assessor"),
            None => match o.tag("start_date").and_then(osm_year) {
                Some(y) => (Some(y), "osm"),
                None => (None, "none"),
            },
        };
        let (roof_shape, roof_src) = if lidar_roof {
            (Some(roof_name(b.roof.shape)), "lidar")
        } else if let Some(s) = o.tag("roof:shape") {
            (Some(s), "osm")
        } else {
            (None, "none")
        };
        let (h_eave, rise) = if lidar_roof { (Some(b.height), Some(b.roof.rise_m)) } else { (None, None) };
        let pitch = if lidar_roof && b.roof.rise_m > 0.0 {
            // Rise over half the footprint's short side.
            let (lo, hi) = sim::map::bbox(&b.footprint);
            let short = area(&b.footprint) / (hi.x - lo.x).hypot(hi.y - lo.y).max(1.0) * 1.4;
            Some((b.roof.rise_m / (short * 0.5).max(1.0)).atan().to_degrees())
        } else {
            None
        };
        let colour = obs.classes.as_ref().and_then(|cm| roof_colour(g, cm, &b.footprint));
        let mut s = String::new();
        let _ = write!(
            s,
            "{{\"x\":{:.1},\"y\":{:.1},\"lat\":{:.6},\"lon\":{:.6},\"kind\":{},\"attached\":{},\"area_m2\":{:.0},\"fp_src\":{},\"osm_building\":{},\"wall_material\":{},\"roof_material\":{},\"roof_colour_tag\":{},\"building_colour\":{},\"storeys\":{},\"storeys_src\":{},\"year\":{},\"year_src\":{},\"roof_shape\":{},\"roof_src\":{},\"eave_m\":{},\"roof_rise_m\":{},\"roof_pitch_deg\":{},\"roof_rgb\":{},\"roof_seen\":{},\"height_tag_m\":{},\"roof_height_tag_m\":{},\"levels_tag\":{},\"overture_subtype\":{}",
            c.x,
            c.y,
            lat,
            lon,
            esc(kind_name(b.kind)),
            attached,
            area(&b.footprint),
            esc(o.source()),
            opt_s(o.tag("building")),
            opt_s(o.tag("building:material").or(o.tag("building:facade:material"))),
            opt_s(o.tag("roof:material")),
            opt_s(o.tag("roof:colour")),
            opt_s(o.tag("building:colour")),
            opt_f(storeys, 1),
            esc(st_src),
            year.map_or("null".into(), |y| y.to_string()),
            esc(yr_src),
            opt_s(roof_shape),
            esc(roof_src),
            opt_f(h_eave, 1),
            opt_f(rise, 1),
            opt_f(pitch, 0),
            colour.map_or("null".into(), |(c, _)| format!("[{},{},{}]", c[0], c[1], c[2])),
            opt_f(colour.map(|c| c.1), 2),
            opt_f(o.tag("height").and_then(|v| v.trim_end_matches(" m").parse::<f32>().ok()), 1),
            opt_f(o.tag("roof:height").and_then(|v| v.trim_end_matches(" m").parse::<f32>().ok()), 1),
            opt_f(osm_levels, 1),
            opt_s(o.tag("overture:subtype")),
        );
        match (li, lot) {
            (Some(i), Some(l)) => {
                let lot_src = if i < real_lots { "parcel" } else { "synth" };
                let classes = edge_classes(m, &l.outline);
                let fp_in: f32 = m.buildings.iter().filter(|x| inside(centroid(&x.footprint), &l.outline)).map(|x| area(&x.footprint)).sum();
                let outbuildings = m.buildings.iter().filter(|x| matches!(x.kind, BuildingKind::Shed | BuildingKind::Garage) && inside(centroid(&x.footprint), &l.outline)).count();
                let yard = |k: YardKind| m.yard_objects.iter().filter(|y| y.kind == k && y.source != Source::Generated && inside(centroid(&y.outline), &l.outline)).count();
                let trees = m.props.iter().filter(|p| p.kind == PropKind::Tree && inside(p.pos, &l.outline)).count();
                // Front setback: the house's nearest corner to a front edge.
                let n = l.outline.len();
                let setback = (0..n)
                    .filter(|&k| classes[k] == Edge::Front)
                    .flat_map(|k| b.footprint.iter().map(move |p| (k, *p)))
                    .map(|(k, p)| sim::map::dist_seg(p, l.outline[k], l.outline[(k + 1) % n]))
                    .fold(f32::MAX, f32::min);
                let fc = |e: Edge| match fence_cover(m, &l.outline, &classes, e) {
                    Some((f, h, ht, len)) => format!("{{\"fenced\":{f:.2},\"hedged\":{h:.2},\"height_m\":{ht:.1},\"sampled_m\":{len:.0}}}"),
                    None => "null".into(),
                };
                let canopy = canopy_share(obs, &l.outline);
                let osm_fence_kinds: Vec<String> = {
                    let mut k: Vec<&str> = m.fences[..obs.osm_fences.min(m.fences.len())]
                        .iter()
                        .filter(|f| f.points.iter().any(|p| sim::map::dist_to_boundary(&l.outline, *p) < 1.0))
                        .map(|f| fence_name(f.material))
                        .collect();
                    k.sort();
                    k.dedup();
                    k.iter().map(|x| esc(x)).collect()
                };
                let _ = write!(
                    s,
                    ",\"lot\":{{\"src\":{},\"residential\":{},\"area_m2\":{:.0},\"open_m2\":{:.0},\"front_setback_m\":{},\"outbuildings\":{},\"trees\":{},\"canopy\":{},\"canopy_src\":{},\"front\":{},\"side\":{},\"back\":{},\"osm_fences\":[{}]",
                    esc(lot_src),
                    l.residential,
                    area(&l.outline),
                    (area(&l.outline) - fp_in).max(0.0),
                    opt_f((setback < 60.0).then_some(setback), 1),
                    outbuildings,
                    trees,
                    opt_f(canopy.map(|c| c.0), 2),
                    opt_s(canopy.map(|c| c.1)),
                    fc(Edge::Front),
                    fc(Edge::Side),
                    fc(Edge::Back),
                    osm_fence_kinds.join(","),
                );
                // Boundary lines from other sources (fences, walls, hedges), per source: share of each edge class covered.
                let mut srcs: Vec<&str> = extra.iter().filter(|o| matches!(o.shape, crate::extra_sources::Shape::Line(_))).map(|o| o.source).collect();
                srcs.sort();
                srcs.dedup();
                let mut covers = Vec::new();
                for src in srcs {
                    let lines: Vec<&[Vec2]> = extra.iter().filter(|o| o.source == src).filter_map(|o| match &o.shape {
                        crate::extra_sources::Shape::Line(l) => Some(l.as_slice()),
                        _ => None,
                    }).collect();
                    let cov = |e: Edge| opt_f(line_cover(m, &l.outline, &classes, e, &lines), 2);
                    covers.push(format!("{}:{{\"front\":{},\"side\":{},\"back\":{}}}", esc(src), cov(Edge::Front), cov(Edge::Side), cov(Edge::Back)));
                }
                let _ = write!(s, ",\"other_boundaries\":{{{}}}", covers.join(","));
                if photo {
                    let _ = write!(
                        s,
                        ",\"photo\":{{\"pool\":{},\"hot_tub\":{},\"patio\":{},\"deck\":{},\"driveway\":{},\"trampoline\":{},\"play_set\":{},\"greenhouse\":{},\"garden_bed\":{},\"raised_bed\":{}}}",
                        yard(YardKind::Pool),
                        yard(YardKind::HotTub),
                        yard(YardKind::Patio),
                        yard(YardKind::Deck),
                        yard(YardKind::Driveway),
                        yard(YardKind::Trampoline),
                        yard(YardKind::PlaySet),
                        yard(YardKind::Greenhouse),
                        yard(YardKind::GardenBed),
                        yard(YardKind::RaisedBed),
                    );
                }
                s.push('}');
            }
            _ => s.push_str(",\"lot\":null"),
        }
        // Other sources' observations about this building: a point inside the footprint (or within 0.5 m), an outline holding its centre.
        let mine: Vec<&crate::extra_sources::Obs> = extra
            .iter()
            .filter(|o| match &o.shape {
                crate::extra_sources::Shape::Polygon(p) => inside(c, p) || o.at.is_some_and(|q| inside(q, &b.footprint)),
                crate::extra_sources::Shape::Line(_) => false,
                crate::extra_sources::Shape::None => o.at.is_some_and(|p| inside(p, &b.footprint) || sim::map::dist_to_boundary(&b.footprint, p) < 0.5),
            })
            .collect();
        let mut attrs: Vec<&str> = mine.iter().map(|o| o.attr).collect();
        attrs.sort();
        attrs.dedup();
        let more: Vec<String> = attrs
            .iter()
            .map(|a| format!("{}:[{}]", esc(a), mine.iter().filter(|o| o.attr == *a).map(|o| format!("[{},{}]", esc(o.source), o.value)).collect::<Vec<_>>().join(",")))
            .collect();
        let _ = write!(s, ",\"more\":{{{}}}", more.join(","));
        s.push('}');
        homes.push(s);
    }
    // The place.
    let roads = &m.roads;
    let mut widths: Vec<f32> = roads.iter().map(|w| w.width).collect();
    widths.sort_by(f32::total_cmp);
    let med_w = widths.get(widths.len() / 2).copied();
    let walk = roads.iter().filter(|w| w.walk_m > 0.0).count() as f32 / roads.len().max(1) as f32;
    let verge = roads.iter().filter(|w| w.verge_m > 0.0).count() as f32 / roads.len().max(1) as f32;
    let mut notes: Vec<String> = g.notes.iter().map(|n| format!("[{},{},{},{}]", esc(n.kind.name()), esc(&n.source), n.ok, esc(&n.detail))).collect();
    notes.extend(extra_notes.iter().map(|(n, ok, d)| format!("[\"extra\",{},{ok},{}]", esc(n), esc(d))));
    let place_more: Vec<String> = extra.iter().filter(|o| o.at.is_none() && o.shape == crate::extra_sources::Shape::None).map(|o| format!("[{},{},{}]", esc(o.attr), esc(o.source), o.value)).collect();
    let kinds = |k: BuildingKind| m.buildings.iter().filter(|b| b.kind == k).count();
    let mut s = String::new();
    let _ = write!(
        s,
        "{{\"v\":1,\"id\":{},\"city\":{},\"country\":{},\"admin1\":{},\"lat\":{:.6},\"lon\":{:.6},\"size_m\":{:.0},\"region\":{},\"photo\":{},\"photo_date\":{},\"photo_m_per_px\":{},\"lidar\":{},\"lidar_source\":{},\"parcels\":{},\"buildings\":{{\"house\":{},\"terrace\":{},\"apartments\":{},\"shop\":{},\"shed\":{},\"garage\":{},\"other\":{},\"from_overture\":{},\"from_lidar\":{}}},\"roads\":{{\"count\":{},\"median_width_m\":{},\"with_walk\":{:.2},\"with_verge\":{:.2},\"measured\":{},\"alleys\":{}}},\"trees\":{},\"sources\":[{}],\"place_more\":[{}],\"homes\":[{}]}}",
        esc(&meta.id),
        esc(&meta.city),
        esc(&meta.country),
        esc(&meta.admin1),
        meta.lat,
        meta.lon,
        proj.size,
        esc(&m.region),
        photo,
        opt_s(g.aerial.as_ref().map(|a| a.date.as_str())),
        opt_f(g.aerial.as_ref().map(|a| a.m_per_px() as f32), 2),
        lidar,
        opt_s(g.lidar.as_ref().map(|c| c.work_unit.as_str())),
        real_lots > 0,
        kinds(BuildingKind::House),
        kinds(BuildingKind::Terrace),
        kinds(BuildingKind::Apartments),
        kinds(BuildingKind::Shop),
        kinds(BuildingKind::Shed),
        kinds(BuildingKind::Garage),
        kinds(BuildingKind::Other),
        ways.iter().filter(|(_, t)| t.get("source").is_some_and(|s| s.starts_with("Overture"))).count(),
        obs.roof_homes.buildings,
        roads.len(),
        opt_f(med_w, 1),
        walk,
        verge,
        obs.streets.measured,
        m.alleys.len(),
        m.props.iter().filter(|p| p.kind == PropKind::Tree).count(),
        notes.join(","),
        place_more.join(","),
        homes.join(","),
    );
    s
}

/// Whether surveys download point clouds (`MAPGEN_SURVEY_LIDAR=1`): off by default, since each takes minutes.
fn point_clouds() -> bool {
    std::env::var("MAPGEN_SURVEY_LIDAR").is_ok_and(|v| v == "1")
}

/// Survey one place: gather every source, build the observed map, and return its record.
pub fn survey_place(meta: &PlaceMeta, size: f64, cache_dir: &std::path::Path) -> Result<String, crate::MapgenError> {
    let g = crate::gather::gather_with(meta.lat, meta.lon, size, cache_dir, point_clouds())?;
    let obs = crate::observe_sources(&meta.id, meta.lat, meta.lon, size, crate::fill::DEFAULT_SEED, &g.sources())?;
    let real_lots = obs.real_lots;
    let ctx = crate::extra_sources::Ctx { lat: meta.lat, lon: meta.lon, country: &meta.country, proj: &obs.proj, cache: cache_dir };
    let (extra, extra_notes) = crate::extra_sources::run_all(&ctx);
    Ok(record(meta, &g, &obs, real_lots, &extra, &extra_notes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn osm_years_parse_the_usual_forms() {
        assert_eq!(osm_year("1925"), Some(1925));
        assert_eq!(osm_year("1925-06-01"), Some(1925));
        assert_eq!(osm_year("c1925"), Some(1925));
        assert_eq!(osm_year("1920s"), Some(1925));
        assert_eq!(osm_year("late 19th century"), None);
    }

    #[test]
    fn strings_are_escaped() {
        assert_eq!(esc("a\"b\\c\n"), "\"a\\\"b\\\\c\\u000a\"");
    }
}

/// The place list's header.
pub const LIST_HEADER: &str = "id,lat,lon,country,admin1,city_pop,centre_lat,centre_lon,city";

/// Read a place list: CSV with the [`LIST_HEADER`] columns (city is the rest of the line, so it may hold commas).
/// Lines starting with `#` are skipped.
pub fn read_list(text: &str) -> Vec<PlaceMeta> {
    text.lines()
        .skip(1)
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .filter_map(|l| {
            let mut it = l.splitn(9, ',');
            let id = it.next()?.trim().to_string();
            let lat = it.next()?.trim().parse().ok()?;
            let lon = it.next()?.trim().parse().ok()?;
            let country = it.next().unwrap_or("").trim().to_string();
            let admin1 = it.next().unwrap_or("").trim().to_string();
            let city_pop = it.next().and_then(|v| v.trim().parse().ok()).unwrap_or(0);
            let centre_lat = it.next().and_then(|v| v.trim().parse().ok()).unwrap_or(lat);
            let centre_lon = it.next().and_then(|v| v.trim().parse().ok()).unwrap_or(lon);
            let city = it.next().unwrap_or("").trim().trim_matches('"').to_string();
            Some(PlaceMeta { id, city, country, admin1, lat, lon, city_pop, centre_lat, centre_lon })
        })
        .collect()
}

/// Cities to survey per country (ISO code): the US most, for its spread of regions and eras; Canada, Western Europe,
/// Australia and New Zealand.
pub const QUOTAS: &[(&str, usize)] = &[
    ("US", 320),
    ("CA", 45),
    ("GB", 70),
    ("IE", 10),
    ("FR", 45),
    ("DE", 45),
    ("NL", 22),
    ("BE", 12),
    ("LU", 2),
    ("CH", 10),
    ("AT", 10),
    ("DK", 10),
    ("SE", 12),
    ("NO", 8),
    ("FI", 6),
    ("ES", 30),
    ("PT", 10),
    ("IT", 30),
    ("AU", 45),
    ("NZ", 12),
];

/// Candidate spots per city (the runner surveys the first that is residential).
pub const CANDIDATES: usize = 6;

/// A place list from the GeoNames `cities15000.txt` dump: per country its quota of cities, spread over its first-level
/// divisions (each gets a share by the square root of its population, at least one while the quota lasts), picked
/// within a division by the square root of population; per city [`CANDIDATES`] spots at random bearings, from 0.8 km
/// out to a radius that grows with the city. Deterministic from `seed`.
pub fn plan(geonames: &str, quotas: &[(&str, usize)], seed: u64) -> Vec<PlaceMeta> {
    use std::collections::BTreeMap;
    struct City {
        name: String,
        country: String,
        admin1: String,
        lat: f64,
        lon: f64,
        pop: u32,
    }
    let mut by: BTreeMap<(String, String), Vec<City>> = BTreeMap::new();
    for l in geonames.lines() {
        let f: Vec<&str> = l.split('\t').collect();
        if f.len() < 15 || f[6] != "P" {
            continue;
        }
        let country = f[8].to_string();
        if !quotas.iter().any(|(c, _)| *c == country) {
            continue;
        }
        let (Ok(lat), Ok(lon), Ok(pop)) = (f[4].parse(), f[5].parse(), f[14].parse()) else { continue };
        by.entry((country.clone(), f[10].to_string())).or_default().push(City { name: f[2].to_string(), country, admin1: f[10].to_string(), lat, lon, pop });
    }
    let mut rng = sim::core::rng::Rng::new(seed);
    let mut out = Vec::new();
    for &(country, quota) in quotas {
        let mut regions: Vec<(&(String, String), &Vec<City>)> = by.iter().filter(|((c, _), _)| c == country).collect();
        if regions.is_empty() {
            continue;
        }
        // Shares by sqrt(population), largest first; at least one each while the quota lasts.
        let w: Vec<f64> = regions.iter().map(|(_, v)| (v.iter().map(|c| c.pop as f64).sum::<f64>()).sqrt()).collect();
        let total: f64 = w.iter().sum();
        let mut order: Vec<usize> = (0..regions.len()).collect();
        order.sort_by(|&a, &b| w[b].total_cmp(&w[a]));
        let mut take = vec![0usize; regions.len()];
        let mut left = quota;
        for &i in &order {
            if left == 0 {
                break;
            }
            take[i] = 1;
            left -= 1;
        }
        for &i in &order {
            let extra = ((w[i] / total) * quota as f64).round() as usize;
            let n = extra.saturating_sub(take[i]).min(left).min(regions[i].1.len().saturating_sub(take[i]));
            take[i] += n;
            left -= n;
        }
        for (i, (_, cities)) in regions.iter_mut().enumerate() {
            // Weighted picks without replacement, by sqrt(population).
            let mut pool: Vec<&City> = cities.iter().collect();
            for _ in 0..take[i].min(pool.len()) {
                let tw: f64 = pool.iter().map(|c| (c.pop as f64).sqrt()).sum();
                let mut x = rng.unit_f32() as f64 * tw;
                let mut k = 0;
                while k + 1 < pool.len() && x > (pool[k].pop as f64).sqrt() {
                    x -= (pool[k].pop as f64).sqrt();
                    k += 1;
                }
                let c = pool.remove(k);
                let rmax = (1.5 + 2.2 * (c.pop as f64 / 100_000.0).sqrt()).clamp(2.5, 14.0);
                let gid = format!("{}-{}-{}", c.country.to_lowercase(), c.admin1.to_lowercase(), c.name.to_lowercase().chars().filter(|ch| ch.is_ascii_alphanumeric()).collect::<String>());
                for j in 0..CANDIDATES {
                    let r = 0.8 + (rmax - 0.8) * (rng.unit_f32() as f64).powf(0.7);
                    let a = rng.unit_f32() as f64 * std::f64::consts::TAU;
                    let lat = c.lat + r * a.sin() / 111.32;
                    let lon = c.lon + r * a.cos() / (111.32 * c.lat.to_radians().cos());
                    out.push(PlaceMeta {
                        id: format!("{gid}-{j}"),
                        city: c.name.clone(),
                        country: c.country.clone(),
                        admin1: c.admin1.clone(),
                        lat,
                        lon,
                        city_pop: c.pop,
                        centre_lat: c.lat,
                        centre_lon: c.lon,
                    });
                }
            }
        }
    }
    out
}

/// One line of a place list (see [`LIST_HEADER`]).
pub fn list_line(p: &PlaceMeta) -> String {
    format!("{},{:.6},{:.6},{},{},{},{:.5},{:.5},{}", p.id, p.lat, p.lon, p.country, p.admin1, p.city_pop, p.centre_lat, p.centre_lon, p.city)
}

/// Whether a square looks residential from its building footprints: at least 12 buildings with their centre in it
/// (Overture misses whole streets in places: few is not none), buildings covering under 60% of the ground, and a
/// median footprint under 800 m2 (terraces and blocks of flats are homes too; a business park is not).
pub fn residential(fps: &[crate::overture::Footprint], bbox: (f64, f64, f64, f64), size: f64) -> bool {
    let (s, w, n, e) = bbox;
    let kx = 111_320.0 * ((s + n) * 0.5).to_radians().cos();
    let mut count = 0usize;
    let mut areas = Vec::new();
    let mut cover = 0.0;
    for f in fps {
        let k = f.ring.len() as f64;
        let (la, lo) = (f.ring.iter().map(|p| p.0).sum::<f64>() / k, f.ring.iter().map(|p| p.1).sum::<f64>() / k);
        if la < s || la > n || lo < w || lo > e {
            continue;
        }
        let a = (0..f.ring.len())
            .map(|i| {
                let (p, q) = (f.ring[i], f.ring[(i + 1) % f.ring.len()]);
                (p.1 * kx) * (q.0 * 111_320.0) - (q.1 * kx) * (p.0 * 111_320.0)
            })
            .sum::<f64>()
            .abs()
            / 2.0;
        count += 1;
        cover += a;
        areas.push(a);
    }
    areas.sort_by(f64::total_cmp);
    let median = areas.get(areas.len() / 2).copied().unwrap_or(0.0);
    count >= 12 && cover < 0.6 * size * size && median < 800.0
}

/// Survey every place in `list` into `out/places/<id>.json` (one line each), `workers` at a time. A place already
/// surveyed is skipped, so a run can be stopped and resumed; a failure is logged to `out/errors.log` and the run goes
/// on. Each place downloads into its own cache under `out/tmp`, deleted afterwards unless `keep_cache` (the LiDAR
/// and photos are large; the record keeps what was measured).
pub fn run_list(all: &[PlaceMeta], out: &std::path::Path, size: f64, workers: usize, keep_cache: bool, check: bool) -> std::io::Result<(usize, usize, usize)> {
    // Candidates by city: the first residential one is surveyed.
    let mut groups: Vec<Vec<&PlaceMeta>> = Vec::new();
    for p in all {
        match groups.last_mut() {
            Some(g) if g[0].group() == p.group() => g.push(p),
            _ => groups.push(vec![p]),
        }
    }
    let list = &groups;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Mutex;
    let places_dir = out.join("places");
    std::fs::create_dir_all(&places_dir)?;
    let next = AtomicUsize::new(0);
    let (done, skipped, failed) = (AtomicUsize::new(0), AtomicUsize::new(0), AtomicUsize::new(0));
    let log = Mutex::new(std::fs::OpenOptions::new().create(true).append(true).open(out.join("errors.log"))?);
    std::thread::scope(|sc| {
        for _ in 0..workers.max(1) {
            sc.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::SeqCst);
                let Some(group) = list.get(i) else { break };
                let gid = group[0].group().to_string();
                let file = places_dir.join(format!("{gid}.json"));
                let none = places_dir.join(format!("{gid}.none"));
                if file.exists() || none.exists() {
                    skipped.fetch_add(1, Ordering::SeqCst);
                    continue;
                }
                let tmp = out.join("tmp").join(&gid);
                let _ = std::fs::create_dir_all(&tmp);
                let t0 = std::time::Instant::now();
                // The first candidate whose square is residential (Overture's footprints; the tile is cached for the survey).
                let pick = group.iter().find(|p| {
                    if !check {
                        return true;
                    }
                    let bb = crate::build::Projection::with_size(p.lat, p.lon, size).bbox();
                    crate::overture::fetch_buildings(bb, &tmp).is_ok_and(|f| residential(&f, bb, size))
                });
                let Some(p) = pick else {
                    let _ = std::fs::write(&none, "no residential candidate\n");
                    eprintln!("survey: {gid}: no residential candidate");
                    if !keep_cache {
                        let _ = std::fs::remove_dir_all(&tmp);
                    }
                    continue;
                };
                let r = std::panic::catch_unwind(|| survey_place(p, size, &tmp));
                match r {
                    Ok(Ok(rec)) => {
                        let _ = std::fs::write(&file, rec + "\n");
                        done.fetch_add(1, Ordering::SeqCst);
                        eprintln!("survey: {} {} ({}) in {:.0} s", p.id, p.city, p.country, t0.elapsed().as_secs_f32());
                    }
                    Ok(Err(e)) => {
                        failed.fetch_add(1, Ordering::SeqCst);
                        let _ = writeln!(log.lock().unwrap(), "{}\t{}\t{e:?}", p.id, p.city);
                        eprintln!("survey: {} {} failed: {e:?}", p.id, p.city);
                    }
                    Err(_) => {
                        failed.fetch_add(1, Ordering::SeqCst);
                        let _ = writeln!(log.lock().unwrap(), "{}\t{}\tpanicked", p.id, p.city);
                        eprintln!("survey: {} {} panicked", p.id, p.city);
                    }
                }
                if !keep_cache {
                    let _ = std::fs::remove_dir_all(&tmp);
                }
            });
        }
    });
    Ok((done.into_inner(), skipped.into_inner(), failed.into_inner()))
}
