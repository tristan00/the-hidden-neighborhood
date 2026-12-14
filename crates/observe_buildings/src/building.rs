//! Buildings: footprints from every building source (fused), classed by their own type, or by the
//! land use they stand on when untyped. Storeys, heights and wall materials come from the
//! building's own attributes first, then from values measured around the place; every guess is
//! marked on the building.

use map::claims::{matches, Claim};
use map::gx;
use map::schema::{Building, Business};
use observe::world::{Bld, World};
use anyhow::Result;
use geo::{Area, Contains, InteriorPoint, Intersects};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    #[serde(default)]
    when: BTreeMap<String, String>,
    /// land use the footprint stands on (from land-use areas), when untyped
    #[serde(default)]
    zone: Option<String>,
    #[serde(default)]
    area: Option<[f64; 2]>,
    /// kinds of mapped places standing inside the footprint (a shop, a place of worship)
    #[serde(default)]
    holds: Option<String>,
    class: String,
    /// the kind an untyped footprint this rule classes is taken to be (marked inferred)
    #[serde(default)]
    kind: Option<String>,
}

/// what a stated type says by its own definition (a bungalow has one storey, a greenhouse glass walls)
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TypeFact {
    when: String,
    #[serde(default)]
    levels: Option<f64>,
    #[serde(default)]
    wall_material: Option<String>,
}

/// untyped footprints classed by their typed neighbours
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Neighbours {
    /// the nearest typed buildings voting, within this distance (m, centre to centre)
    k: usize,
    radius: f64,
    /// a class wins with at least this share of the votes
    share: f64,
    /// and only for a footprint no bigger than this quantile of the place's typed footprints of
    /// that class, measured from at least `min_samples` of them
    area_q: f64,
    min_samples: usize,
}

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Class {
    pub levels: f64,
    pub floor_height: f64,
    pub plinth: f64,
    pub wall_material: String,
    /// a lot's main building may be of this class
    pub main: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Def {
    pub rule: Vec<Rule>,
    pub class: BTreeMap<String, Class>,
    pub min_area: f64,
    pub levels_valid: [f64; 2],
    pub height_valid: [f64; 2],
    /// shop and office points inside a building give it a shop front
    pub shop_kinds: String,
    /// a stated start date's year: its first four-digit number, when inside this range
    pub year_valid: [i32; 2],
    /// claims matching any of these are not standing buildings (a building on a bridge, under the ground)
    not_building: Vec<BTreeMap<String, String>>,
    /// stated types that are a roof on posts with no walls (Building.open)
    open_types: String,
    type_fact: Vec<TypeFact>,
    neighbours: Neighbours,
}

/// the year in a start date ("1905", "1900-01-01Z", "~1890", "1890..1900": the first four-digit
/// number), when it lies in the valid range
pub fn year_of(v: &str, valid: [i32; 2]) -> Option<i32> {
    let b = v.as_bytes();
    (0..b.len().saturating_sub(3))
        .find(|&i| b[i..i + 4].iter().all(u8::is_ascii_digit) && (i == 0 || !b[i - 1].is_ascii_digit()) && b.get(i + 4).is_none_or(|c| !c.is_ascii_digit()))
        .and_then(|i| v[i..i + 4].parse().ok())
        .filter(|y| *y >= valid[0] && *y <= valid[1])
}

/// what the building's sources state about it beyond its shape: year built, use, dwellings,
/// storeys below ground and in the roof
fn record(b: &mut Building, c: &Claim, d: &Def) {
    b.year = c.s("start_date").and_then(|v| year_of(v, d.year_valid));
    b.use_ = c.s("use").map(|s| s.to_lowercase()).unwrap_or_default();
    b.units = c.f("units").filter(|u| *u >= 0.0 && u.fract() == 0.0).map(|u| u as u32);
    b.levels_underground = c.f("levels_underground").filter(|l| *l >= 0.0);
    b.roof_levels = c.f("roof_levels").filter(|l| *l >= 0.0);
}

fn zone_of(w: &World, b: &geo::MultiPolygon) -> Option<String> {
    let p = b.interior_point()?;
    w.facts.get("landuse").iter().filter(|c| c.area().is_some_and(|a| a.contains(&p))).filter_map(|c| c.s("use").map(String::from)).next()
}

pub fn apply_class(b: &mut Bld, d: &Def, class: &str, why: &str) {
    let k = d.class.get(class).cloned().unwrap_or_else(|| d.class["other"].clone());
    let c = &b.claim;
    b.b.class = class.to_string();
    b.b.inferred.retain(|x| x != "levels" && x != "height" && x != "wall_material");
    let fact = d.type_fact.iter().find(|f| matches(c.s("type"), &f.when));
    let levels = c.f("levels").filter(|x| *x >= d.levels_valid[0] && *x <= d.levels_valid[1]).or(fact.and_then(|f| f.levels));
    let lv = levels.unwrap_or_else(|| {
        b.b.inferred.push("levels".into());
        k.levels
    });
    b.b.levels = lv;
    b.b.base = c.f("min_height").unwrap_or(0.0);
    let valid = |x: &f64| *x >= d.height_valid[0] && *x <= d.height_valid[1];
    let eave = match (c.f("height").filter(valid), c.f("eave_height").filter(valid)) {
        // a stated height is the top; the roof concept takes its own height off it
        (Some(h), _) => b.b.base + h,
        // a stated eave height (the walls' top) is where the roof starts
        (None, Some(h)) => b.b.base + h,
        (None, None) => {
            b.b.inferred.push("height".into());
            b.b.base + k.plinth + lv * k.floor_height
        }
    };
    b.b.eave = eave;
    b.b.ridge = eave;
    b.b.wall_material = match c.s("wall_material").map(str::to_lowercase).or(fact.and_then(|f| f.wall_material.clone())) {
        Some(m) => m,
        None => {
            b.b.inferred.push("wall_material".into());
            k.wall_material.clone()
        }
    };
    b.b.wall_colour = c.s("colour").and_then(map::colour::parse).map(|c| c.to_vec()).unwrap_or_default();
    if !why.is_empty() {
        b.b.inferred.push(format!("class: {why}"));
    }
}

/// a later change of class (after heights, roofs and storeys are set): only the values still guessed
/// from the old class are guessed again from the new one; stated and measured ones are kept, and a
/// roof keeps its height above the walls
pub fn reclass(b: &mut Bld, d: &Def, rd: &super::roof::Def, learnt: &std::collections::BTreeMap<String, String>, class: &str, why: &str) {
    let k = d.class.get(class).cloned().unwrap_or_else(|| d.class["other"].clone());
    let guessed = |b: &Bld, n: &str| b.b.inferred.iter().any(|x| x == n);
    b.b.class = class.to_string();
    if guessed(b, "levels") {
        b.b.levels = k.levels;
    }
    if guessed(b, "height") {
        let roof_h = b.b.ridge - b.b.eave;
        b.b.eave = b.b.base + k.plinth + b.b.levels * k.floor_height;
        b.b.ridge = b.b.eave + roof_h;
    }
    if guessed(b, "wall_material") {
        b.b.wall_material = k.wall_material.clone();
    }
    if guessed(b, "roof") {
        let half_short = gx::obb(&b.poly).map(|(.., h)| h).unwrap_or(0.0);
        b.b.roof = super::roof::guess_shape(rd, learnt, class, half_short);
        if guessed(b, "roof_height") || b.b.ridge == b.b.eave {
            let roof_h = if matches(Some(&b.b.roof), &rd.sloped) { super::roof::guess_height(rd, half_short) } else { 0.0 };
            if !guessed(b, "roof_height") && roof_h > 0.0 {
                b.b.inferred.push("roof_height".into());
            }
            b.b.ridge = b.b.eave + roof_h;
        }
    }
    if guessed(b, "roof_material") {
        b.b.roof_material = super::roof::class_material(rd, class);
    }
    b.b.inferred.push(format!("class: {why}"));
}

/// a building from a claim with an area: classed by its own type, the land use under it, its size
pub fn make(w: &World, d: &Def, c: Claim) -> Option<Bld> {
    let a = gx::clean(c.area()?.clone());
    let area = a.unsigned_area();
    if area < d.min_area || not_standing(d, &c) {
        return None;
    }
    let zone = zone_of(w, &a);
    let inside = |kinds: &str| w.facts.kinds().filter(|(k, _)| matches(Some(k), kinds)).flat_map(|(_, v)| v.iter()).filter(|c| c.point().is_some_and(|p| a.contains(&geo::Point(p)))).collect::<Vec<_>>();
    let rule = d.rule.iter().find(|r| {
        r.when.iter().all(|(k, p)| matches(c.s(k), p))
            && r.zone.as_ref().is_none_or(|z| matches(zone.as_deref(), z))
            && r.area.is_none_or(|[lo, hi]| area >= lo && area < hi)
            && r.holds.as_ref().is_none_or(|k| !inside(k).is_empty())
    });
    let class = rule.map(|r| r.class.clone()).unwrap_or_else(|| "other".into());
    let shops = inside(&d.shop_kinds);
    let mut business: Vec<Business> = shops.iter().filter_map(|s| Some(Business { name: s.s("name")?.to_string(), category: s.s("type").unwrap_or("").to_string(), source: s.source.clone(), ..Default::default() })).collect();
    business.sort_by(|a, b| (&a.name, &a.category).cmp(&(&b.name, &b.category)));
    business.dedup_by(|a, b| a.name.eq_ignore_ascii_case(&b.name));
    let mut b = Bld {
        b: Building { fid: c.key(), kind: c.s("type").unwrap_or("yes").to_string(), rings: gx::rings_of(&a), shop: !shops.is_empty(), business, ..Default::default() },
        poly: a,
        claim: c,
    };
    apply_class(&mut b, d, &class, "");
    record(&mut b.b, &b.claim, d);
    b.b.open = matches(b.claim.s("type"), &d.open_types);
    if let Some(k) = rule.and_then(|r| r.kind.as_ref()).filter(|_| untyped(&b.claim)) {
        b.b.kind = k.clone();
        b.b.inferred.push("kind".into());
    }
    Some(b)
}

/// a claim no source gives a type (or only "yes")
pub fn untyped(c: &Claim) -> bool {
    c.s("type").is_none_or(|t| t.eq_ignore_ascii_case("yes"))
}

/// a building on a bridge or under the ground: mapped, but not standing here on the ground
fn not_standing(d: &Def, c: &Claim) -> bool {
    d.not_building.iter().any(|m| m.iter().all(|(k, p)| matches(c.s(k), p)))
}

/// untyped footprints classed by the land use or size rule take the class most of their typed
/// neighbours have, when the footprint is no bigger than that class's typed footprints here
fn by_neighbours(bld: &mut [Bld], d: &Def, bd_rules_zone: &dyn Fn(&Bld) -> bool, ledger: &mut map::ledger::Ledger) {
    let n = &d.neighbours;
    let typed: Vec<(gx::P, String, f64)> = bld
        .iter()
        .filter(|b| !untyped(&b.claim))
        .filter_map(|b| Some((geo::Centroid::centroid(&b.poly)?.0, b.b.class.clone(), b.poly.unsigned_area())))
        .collect();
    let mut cap: BTreeMap<String, f64> = BTreeMap::new();
    let mut by: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    for (_, c, a) in &typed {
        by.entry(c.clone()).or_default().push(*a);
    }
    for (c, mut v) in by.into_iter().filter(|(_, v)| v.len() >= n.min_samples) {
        v.sort_by(|a, b| a.total_cmp(b));
        let q = v[((v.len() - 1) as f64 * n.area_q).round() as usize];
        ledger.param(&format!("building.neighbours.{c}.max_area"), serde_json::json!(q), true, v.len());
        cap.insert(c, q);
    }
    let mut changed = 0;
    let mut out: Vec<(usize, String)> = vec![];
    for (i, b) in bld.iter().enumerate() {
        if !untyped(&b.claim) || bd_rules_zone(b) {
            continue;
        }
        let Some(c) = geo::Centroid::centroid(&b.poly).map(|p| p.0) else { continue };
        let mut near: Vec<(f64, &str)> = typed.iter().map(|(p, cl, _)| (gx::dist(*p, c), cl.as_str())).filter(|(dd, _)| *dd <= n.radius).collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        near.truncate(n.k);
        if near.len() < n.k {
            continue;
        }
        let mut votes: BTreeMap<&str, usize> = BTreeMap::new();
        for (_, cl) in &near {
            *votes.entry(cl).or_default() += 1;
        }
        let Some((win, v)) = votes.into_iter().max_by_key(|(_, v)| *v) else { continue };
        if (v as f64) < n.share * near.len() as f64 || win == b.b.class || cap.get(win).is_none_or(|q| b.poly.unsigned_area() > *q) {
            continue;
        }
        out.push((i, win.to_string()));
    }
    for (i, class) in out {
        apply_class(&mut bld[i], d, &class, "typed neighbours");
        changed += 1;
    }
    ledger.infer("untyped buildings classed by their typed neighbours", changed);
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("building")?;
    let mut claims: Vec<Claim> = w.facts.get("building").to_vec();
    // one spot holds one building: where two distinct footprints overlap (outline error), the
    // higher-priority source keeps the overlap and the other's outline yields
    claims.sort_by(|a, b| b.priority.cmp(&a.priority));
    let mut kept: Vec<geo::MultiPolygon> = vec![];
    let mut trimmed = 0;
    for c in claims.iter_mut() {
        let Some(a) = c.area().cloned() else { continue };
        let bb = geo::BoundingRect::bounding_rect(&a);
        let near: Vec<&geo::MultiPolygon> = kept
            .iter()
            .filter(|k| match (bb, geo::BoundingRect::bounding_rect(*k)) {
                (Some(x), Some(y)) => !(x.max().x < y.min().x || y.max().x < x.min().x || x.max().y < y.min().y || y.max().y < x.min().y),
                _ => false,
            })
            .collect();
        let mut a2 = a.clone();
        for k in near {
            if a2.intersects(k) {
                a2 = geo::BooleanOps::difference(&a2, k);
            }
        }
        if (a2.unsigned_area() - a.unsigned_area()).abs() > gx::gd().sliver_area {
            trimmed += 1;
            c.geom = map::claims::Geom::Area(a2.clone());
        }
        kept.push(a2);
    }
    w.ledger.infer("building outlines trimmed where a better source's footprint overlaps them", trimmed);
    let mut out = vec![];
    let (mut below, mut zoned) = (0, std::collections::BTreeSet::new());
    for c in claims {
        if not_standing(&d, &c) {
            below += 1;
            continue;
        }
        let z = c.area().map(|a| zone_of(w, &gx::clean(a.clone())).is_some()).unwrap_or(false);
        if let Some(b) = make(w, &d, c) {
            if z {
                zoned.insert(b.claim.key());
            }
            out.push(b);
        }
    }
    w.ledger.observe("buildings mapped on a bridge or under the ground (not standing buildings, left out)", below);
    by_neighbours(&mut out, &d, &|b: &Bld| zoned.contains(&b.claim.key()), &mut w.ledger);
    w.ledger.observe("open structures (a roof on posts, no walls)", out.iter().filter(|b| b.b.open).count());
    w.ledger.infer("building storeys", out.iter().filter(|b| b.b.inferred.iter().any(|x| x == "levels")).count());
    w.ledger.observe("building wall colours stated", out.iter().filter(|b| !b.b.wall_colour.is_empty()).count());
    let unknown = out.iter().filter(|b| b.b.wall_material == "unknown").count();
    if unknown > 0 {
        w.ledger.gap("building wall materials", format!("{unknown} buildings: no source states their material here or nearby"));
    }
    w.ledger.observe("building wall materials stated", out.iter().filter(|b| !b.b.inferred.iter().any(|x| x == "wall_material")).count());
    // codes a source's code table does not name (sources/*.json "codes")
    for attr in ["wall_material", "roof_material", "type"] {
        let key = format!("{attr}_unread");
        let codes: Vec<String> = out.iter().filter_map(|b| b.claim.attrs.get(&key).map(|v| v.to_string())).collect();
        if !codes.is_empty() {
            w.ledger.gap(&format!("building {attr} codes no code table names"), format!("{} buildings: {:?}", codes.len(), map::ledger::examples(codes.iter())));
        }
    }
    let unread: Vec<String> = out.iter().filter(|b| b.b.wall_colour.is_empty()).filter_map(|b| b.claim.s("colour").map(String::from)).collect();
    if !unread.is_empty() {
        w.ledger.gap("building wall colours stated in a form not read (defs/colours.toml)", format!("{} buildings: {:?}", unread.len(), map::ledger::examples(unread.iter())));
    }
    w.ledger.infer("building wall materials", out.iter().filter(|b| b.b.inferred.iter().any(|x| x == "wall_material")).count());
    w.ledger.observe("buildings with a stated year built", out.iter().filter(|b| b.b.year.is_some()).count());
    w.ledger.observe("buildings with a stated use", out.iter().filter(|b| !b.b.use_.is_empty()).count());
    w.ledger.observe("buildings with a stated dwelling count", out.iter().filter(|b| b.b.units.is_some()).count());
    w.ledger.observe("buildings with stated storeys below ground", out.iter().filter(|b| b.b.levels_underground.is_some()).count());
    w.ledger.observe("buildings with stated storeys in the roof", out.iter().filter(|b| b.b.roof_levels.is_some()).count());
    let unread: Vec<String> = out.iter().filter(|b| b.b.year.is_none()).filter_map(|b| b.claim.s("start_date").map(String::from)).collect();
    if !unread.is_empty() {
        w.ledger.gap("building start dates stated in a form not read as a year", format!("{} buildings: {:?}", unread.len(), map::ledger::examples(unread.iter())));
    }
    w.ledger.observe("buildings", out.len());
    w.bld = out;
    Ok(())
}

#[cfg(test)]
mod tests {
    use map::claims::{ByKind, Claim, Geom};
    use map::ledger::Ledger;
    use observe::world::{Place, World};
    use geo::{Coord, LineString, MultiPolygon, Polygon};
    use serde_json::{json, Value};

    fn rect(kind: &str, fid: &str, x0: f64, y0: f64, x1: f64, y1: f64, attrs: &[(&str, Value)]) -> Claim {
        let r = vec![Coord { x: x0, y: y0 }, Coord { x: x1, y: y0 }, Coord { x: x1, y: y1 }, Coord { x: x0, y: y1 }, Coord { x: x0, y: y0 }];
        Claim {
            source: "test".into(),
            unit: "test".into(),
            fid: fid.into(),
            kind: kind.into(),
            geom: Geom::Area(MultiPolygon::new(vec![Polygon::new(LineString::new(r), vec![])])),
            attrs: attrs.iter().map(|(k, v)| (k.to_string(), v.clone())).collect(),
            priority: 0,
            attrs_only: false,
        }
    }

    /// a skyway on a bridge is left out; a carport is open; a bungalow has one storey and a
    /// greenhouse glass walls; an untyped hut on allotments is a shed
    #[test]
    fn what_a_type_says_and_what_is_not_standing() {
        map::defs::init(&map::defs::test_root());
        let facts = vec![
            rect("building", "skyway", 0.0, 0.0, 20.0, 4.0, &[("type", json!("yes")), ("bridge", json!("yes"))]),
            rect("building", "carport", 30.0, 0.0, 36.0, 5.0, &[("type", json!("carport"))]),
            rect("building", "bungalow", 40.0, 0.0, 52.0, 9.0, &[("type", json!("bungalow"))]),
            rect("building", "greenhouse", 60.0, 0.0, 66.0, 4.0, &[("type", json!("greenhouse"))]),
            rect("building", "hut", 80.0, 0.0, 83.0, 3.0, &[]),
            rect("landuse", "plots", 70.0, -10.0, 100.0, 20.0, &[("use", json!("allotments"))]),
        ];
        let place = Place { lat: 45.0, lon: 3.0, half: 200.0, label: "test".into() };
        let mut w = World::new(place, ByKind::new(facts), vec![], Ledger::default());
        crate::run("building", &mut w).unwrap().unwrap();
        let by = |f: &str| w.bld.iter().find(|b| b.claim.fid == f).map(|b| &b.b);
        assert!(by("skyway").is_none());
        assert!(by("carport").unwrap().open);
        let b = by("bungalow").unwrap();
        assert_eq!(b.levels, 1.0);
        assert!(!b.inferred.iter().any(|x| x == "levels"));
        assert_eq!(by("greenhouse").unwrap().wall_material, "glass");
        let hut = by("hut").unwrap();
        assert_eq!((hut.class.as_str(), hut.kind.as_str()), ("outbuilding", "shed"));
        assert!(hut.inferred.iter().any(|x| x == "kind"));
    }

    #[test]
    fn start_dates_read_as_years() {
        let v = [1000, 2100];
        assert_eq!(super::year_of("1905", v), Some(1905));
        assert_eq!(super::year_of("1900-01-01Z", v), Some(1900));
        assert_eq!(super::year_of("~1890", v), Some(1890));
        assert_eq!(super::year_of("1890..1900", v), Some(1890));
        assert_eq!(super::year_of("C19", v), None);
        assert_eq!(super::year_of("12345", v), None);
        assert_eq!(super::year_of("0950", v), None);
    }
}
