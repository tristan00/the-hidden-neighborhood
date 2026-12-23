use map::claims::{matches, Claim};
use map::gx;
use map::area::ObservedBuilding;
use observe::world::{Bld, World};
use anyhow::Result;
use geo::{Area, Contains, Intersects};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    #[serde(default)]
    when: BTreeMap<String, String>,
    #[serde(default)]
    area: Option<[f64; 2]>,
    #[serde(default)]
    holds: Option<String>,
    #[serde(default)]
    min_units: Option<f64>,
    class: String,
    #[serde(default)]
    kind: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TypeFact {
    when: String,
    #[serde(default)]
    levels: Option<f64>,
    #[serde(default)]
    wall_material: Option<String>,
}

#[derive(Deserialize, Clone)]
pub struct Class {
    pub levels: f64,
    pub wall_material: String,
    pub main: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AttachedDef {
    pub touch_m: f64,
    pub shared_min: f64,
    pub min_area: f64,
}

#[derive(Deserialize)]
pub struct Def {
    pub rule: Vec<Rule>,
    pub class: BTreeMap<String, Class>,
    pub min_area: f64,
    pub levels_valid: [f64; 2],
    pub height_valid: [f64; 2],
    pub shop_kinds: String,
    pub year_valid: [i32; 2],
    not_building: Vec<BTreeMap<String, String>>,
    open_types: String,
    type_fact: Vec<TypeFact>,
    pub attached: AttachedDef,
    bridge: crate::building_bridge::BridgeDef,
}

pub fn year_of(v: &str, valid: [i32; 2]) -> Option<i32> {
    let b = v.as_bytes();
    (0..b.len().saturating_sub(3))
        .find(|&i| b[i..i + 4].iter().all(u8::is_ascii_digit) && (i == 0 || !b[i - 1].is_ascii_digit()) && b.get(i + 4).is_none_or(|c| !c.is_ascii_digit()))
        .and_then(|i| v[i..i + 4].parse().ok())
        .filter(|y| *y >= valid[0] && *y <= valid[1])
}

pub fn derive_typology(b: &ObservedBuilding, c: &Claim) -> Option<String> {
    let raw_type = c.s("type").map(|s| s.to_ascii_lowercase());
    let bf = c.s("built_form").map(|s| s.to_ascii_lowercase());
    let gsi = c.s("gsi_class").map(|s| s.to_ascii_lowercase());
    if gsi.as_deref() == Some("high_rise") {
        return Some("apartments".into());
    }
    if let Some(cl) = b.class.as_deref() {
        let typ = match cl {
            "house" => {
                if bf.as_deref().is_some_and(|x| x.contains("terrace") || x.contains("semi") || x.contains("row") || x.contains("attached"))
                    || matches!(raw_type.as_deref(), Some("terrace" | "semidetached_house" | "semi_detached" | "semi-detached" | "townhouse" | "row" | "rowhouse"))
                {
                    "attached_house"
                } else {
                    "detached_house"
                }
            }
            "apartments" | "commercial" | "civic" | "industrial" | "outbuilding" => cl,
            _ => cl,
        };
        return Some(typ.to_string());
    }
    if b.units.is_some_and(|u| u >= 3) {
        return Some("apartments".into());
    }
    if let Some(bf_s) = bf.as_deref() {
        if bf_s.contains("terrace") || bf_s.contains("semi") || bf_s.contains("row") || bf_s.contains("attached") {
            return Some("attached_house".into());
        }
        if bf_s.contains("detached") {
            return Some("detached_house".into());
        }
    }
    if let Some(u) = b.use_.as_deref() {
        match u {
            "residential" => return Some(if b.units.is_some_and(|n| n >= 3) { "apartments" } else { "detached_house" }.into()),
            "commercial" | "retail" | "office" => return Some("commercial".into()),
            "industrial" => return Some("industrial".into()),
            "civic" | "public" => return Some("civic".into()),
            _ => {}
        }
    }
    None
}

pub fn apply_observed(b: &mut Bld, d: &Def, class: Option<(&str, &str)>) {
    let c = &b.claim;
    if let Some((cl, src)) = class {
        b.b.class = Some(cl.to_string());
        b.b.attr_sources.insert("class".into(), src.to_string());
    }
    let fact = d.type_fact.iter().find(|f| matches(c.s("type"), &f.when));
    if let Some(lv) = c.f("levels").or_else(|| c.f("storeys_total")).filter(|x| *x >= d.levels_valid[0] && *x <= d.levels_valid[1]) {
        b.b.levels = Some(lv);
        b.b.attr_sources.insert("levels".into(), c.source.clone());
    } else if let Some(lv) = fact.and_then(|f| f.levels) {
        b.b.levels = Some(lv);
        b.b.attr_sources.insert("levels".into(), c.source.clone());
    }
    if let Some(mh) = c.f("min_height").filter(|h| *h >= 0.0) {
        b.b.base = Some(mh);
        b.b.attr_sources.insert("base".into(), c.source.clone());
    }
    let valid = |x: &f64| *x >= d.height_valid[0] && *x <= d.height_valid[1];
    let h_src = c.s("height_source").unwrap_or(&c.source);
    let base = b.b.base.unwrap_or(0.0);
    let alt_ridge = c.f("roof_top_elevation").zip(c.f("ground_elevation")).map(|(r, g)| r - g).filter(valid);
    let alt_eave = c.f("eave_altitude").zip(c.f("ground_altitude")).map(|(e, g)| e - g).filter(valid);
    match (c.f("height").filter(valid).or(alt_ridge), c.f("eave_height").filter(valid).or(alt_eave)) {
        (Some(h), Some(e)) => {
            b.b.eave = Some(base + e.min(h));
            b.b.ridge = Some(base + h);
            b.b.attr_sources.insert("eave".into(), h_src.to_string());
            b.b.attr_sources.insert("ridge".into(), h_src.to_string());
        }
        (Some(h), None) | (None, Some(h)) => {
            b.b.eave = Some(base + h);
            b.b.ridge = Some(base + h);
            b.b.attr_sources.insert("eave".into(), h_src.to_string());
            b.b.attr_sources.insert("ridge".into(), h_src.to_string());
        }
        (None, None) => {}
    }
    if b.b.typology.is_none() {
        b.b.typology = derive_typology(&b.b, c);
    }
    if let Some(m) = c
        .s("wall_material")
        .map(str::to_lowercase)
        .or_else(|| {
            ["building_wall_material", "facade_material", "exterior_wall", "cladding"]
                .into_iter()
                .find_map(|k| c.s(k))
                .and_then(crate::walls::normalize_wall_tag)
        })
        .or_else(|| fact.and_then(|f| f.wall_material.clone()))
    {
        b.b.wall_material = Some(m);
        b.b.attr_sources.insert("wall_material".into(), c.source.clone());
    }
    if let Some(col) = c.s("colour").and_then(map::colour::parse) {
        b.b.wall_colour = Some(col);
        b.b.attr_sources.insert("wall_colour".into(), c.source.clone());
    }
}

pub fn make(w: &World, d: &Def, c: Claim) -> Option<Bld> {
    let a = gx::clean(c.area()?.clone());
    let area = a.unsigned_area();
    if area < d.min_area || not_standing(d, &c) {
        return None;
    }
    let inside = |kinds: &str| w.facts.kinds().filter(|(k, _)| matches(Some(k), kinds)).flat_map(|(_, v)| v.iter()).filter(|c| c.point().is_some_and(|p| a.contains(&geo::Point(p)))).collect::<Vec<_>>();
    let rule = d.rule.iter().find(|r| {
        (!r.when.is_empty() || r.holds.is_some() || r.min_units.is_some())
            && r.when.iter().all(|(k, p)| matches(c.s(k), p))
            && r.area.is_none_or(|[lo, hi]| area >= lo && area < hi)
            && r.holds.as_ref().is_none_or(|k| !inside(k).is_empty())
            && r.min_units.is_none_or(|u| c.f("units").is_some_and(|n| n >= u))
    });
    let class = rule.map(|r| {
        let src = if r.holds.is_some() { "poi" } else { c.source.as_str() };
        (r.class.clone(), src.to_string())
    });
    let rule_kind = rule.and_then(|r| r.kind.clone());
    let shops = inside(&d.shop_kinds);
    let kind = c.s("type").filter(|t| !t.eq_ignore_ascii_case("yes")).map(str::to_string);
    let mut b = Bld {
        b: ObservedBuilding {
            fid: c.key(),
            kind,
            rings: gx::rings_of(&a),
            shop: !shops.is_empty(),
            source: c.source.clone(),
            ..Default::default()
        },
        poly: a,
        claim: c,
    };
    if b.b.kind.is_some() {
        b.b.attr_sources.insert("kind".into(), b.claim.source.clone());
    }
    apply_observed(&mut b, d, class.as_ref().map(|(cl, s)| (cl.as_str(), s.as_str())));
    b.b.open = matches(b.claim.s("type"), &d.open_types);
    if let Some(k) = rule_kind.filter(|_| untyped(&b.claim)) {
        b.b.kind = Some(k);
        b.b.attr_sources.insert("kind".into(), "poi".into());
    }
    Some(b)
}

pub fn untyped(c: &Claim) -> bool {
    c.s("type").is_none_or(|t| t.eq_ignore_ascii_case("yes"))
}

fn not_standing(d: &Def, c: &Claim) -> bool {
    d.not_building.iter().any(|m| m.iter().all(|(k, p)| matches(c.s(k), p)))
}

pub fn classify_attached(blds: &mut [Bld], cfg: &AttachedDef) -> usize {
    let idx: Vec<usize> = blds
        .iter()
        .enumerate()
        .filter(|(_, b)| {
            (b.b.class.as_deref() == Some("house") || matches!(b.b.typology.as_deref(), Some("detached_house" | "attached_house")))
                && b.poly.unsigned_area() >= cfg.min_area
        })
        .map(|(i, _)| i)
        .collect();
    if idx.len() < 2 {
        return 0;
    }
    let polys: Vec<geo::MultiPolygon> = idx.iter().map(|&i| blds[i].poly.clone()).collect();
    let groups = crate::walls::attached_groups(&polys, cfg.touch_m, cfg.shared_min);
    let mut sizes: BTreeMap<usize, usize> = BTreeMap::new();
    for &g in &groups {
        *sizes.entry(g).or_default() += 1;
    }
    let mut promoted = 0;
    for (&bi, &g) in idx.iter().zip(&groups) {
        if sizes.get(&g).copied().unwrap_or(0) >= 2 && matches!(blds[bi].b.typology.as_deref(), None | Some("detached_house")) {
            blds[bi].b.typology = Some("attached_house".into());
            blds[bi].b.attr_sources.insert("typology".into(), "adjacency".into());
            promoted += 1;
        }
    }
    promoted
}

pub fn run(w: &mut World) -> Result<()> {
    let d: Def = w.def("building")?;
    let mut claims: Vec<Claim> = w.facts.get("building").to_vec();
    claims.sort_by(|a, b| b.priority.cmp(&a.priority));
    let mut kept: Vec<(geo::MultiPolygon, usize)> = vec![];
    let mut trimmed = 0;
    let merge_keys = ["levels", "height", "eave_height", "min_height", "min_level", "roof_shape", "roof_height", "roof_levels", "wall_material", "roof_material", "colour", "roof_colour", "name", "start_date", "units", "height_source", "estimated"];
    for i in 0..claims.len() {
        let Some(a) = claims[i].area().cloned() else { continue };
        let bb = geo::BoundingRect::bounding_rect(&a);
        let near: Vec<(geo::MultiPolygon, usize)> = kept
            .iter()
            .filter(|(k, _)| match (bb, geo::BoundingRect::bounding_rect(k)) {
                (Some(x), Some(y)) => !(x.max().x < y.min().x || y.max().x < x.min().x || x.max().y < y.min().y || y.max().y < x.min().y),
                _ => false,
            })
            .cloned()
            .collect();
        let mut a2 = a.clone();
        let a_orig = a.unsigned_area();
        for (k, ki) in near {
            if a2.intersects(&k) {
                let ov = gx::clean(geo::BooleanOps::intersection(&a2, &k)).unsigned_area();
                if ov > 0.35 * a_orig.min(k.unsigned_area()) {
                    let (lo, hi) = claims.split_at_mut(i);
                    let donor = &hi[0];
                    let mut attrs_to_copy: Vec<(String, serde_json::Value)> = vec![];
                    if untyped(&lo[ki]) && !untyped(donor) {
                        if let Some(v) = donor.attrs.get("type") {
                            attrs_to_copy.push(("type".into(), v.clone()));
                        }
                    }
                    for key in merge_keys {
                        if !lo[ki].attrs.contains_key(key) {
                            if let Some(v) = donor.attrs.get(key) {
                                attrs_to_copy.push((key.into(), v.clone()));
                            }
                        }
                    }
                    for (k_attr, v_attr) in attrs_to_copy {
                        lo[ki].attrs.insert(k_attr, v_attr);
                    }
                }
                a2 = gx::clean(geo::BooleanOps::difference(&a2, &k));
            }
        }
        if (a2.unsigned_area() - a_orig).abs() > gx::gd().sliver_area {
            trimmed += 1;
            claims[i].geom = map::claims::Geom::Area(a2.clone());
        }
        kept.push((a2, i));
    }
    w.ledger.infer("building outlines trimmed where a better source's footprint overlaps them", trimmed);
    let mut out = vec![];
    let mut below = 0;
    for c in claims {
        if not_standing(&d, &c) || crate::building_bridge::is_deck(w, &c, &d.bridge) {
            below += 1;
            continue;
        }
        if let Some(b) = make(w, &d, c) {
            out.push(b);
        }
    }
    let attached = classify_attached(&mut out, &d.attached);
    w.ledger.infer("houses classed as attached from shared walls", attached);
    w.ledger.observe("buildings mapped on a bridge or under the ground (not standing buildings, left out)", below);
    w.ledger.observe("open structures (a roof on posts, no walls)", out.iter().filter(|b| b.b.open).count());
    w.ledger.observe("building storeys stated", out.iter().filter(|b| b.b.levels.is_some()).count());
    w.ledger.observe("building wall colours stated", out.iter().filter(|b| b.b.wall_colour.is_some()).count());
    w.ledger.observe("building wall materials stated", out.iter().filter(|b| b.b.wall_material.is_some()).count());
    let unknown = out.iter().filter(|b| b.b.wall_material.is_none()).count();
    if unknown > 0 {
        w.ledger.gap("building wall materials", format!("{unknown} buildings: no source states their material here"));
    }
    for attr in ["wall_material", "roof_material", "type"] {
        let key = format!("{attr}_unread");
        let codes: Vec<String> = out.iter().filter_map(|b| b.claim.attrs.get(&key).map(|v| v.to_string())).collect();
        if !codes.is_empty() {
            w.ledger.gap(&format!("building {attr} codes no code table names"), format!("{} buildings: {:?}", codes.len(), map::ledger::examples(codes.iter())));
        }
    }
    let unread: Vec<String> = out.iter().filter(|b| b.b.wall_colour.is_none()).filter_map(|b| b.claim.s("colour").map(String::from)).collect();
    if !unread.is_empty() {
        w.ledger.gap("building wall colours stated in a form not read (defs/colours.toml)", format!("{} buildings: {:?}", unread.len(), map::ledger::examples(unread.iter())));
    }
    w.ledger.observe("buildings", out.len());
    w.bld = out;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::claims::{ByKind, Geom};
    use map::ledger::Ledger;
    use observe::world::Place;

    fn mk_bld(id: usize, fid: &str, x0: f64, y0: f64, x1: f64, y1: f64, class: &str, typ: &str) -> Bld {
        let poly = gx::mp(gx::rect_poly(x0, y0, x1, y1));
        let claim = Claim {
            kind: "building".into(),
            source: "osm".into(),
            unit: String::new(),
            fid: fid.into(),
            priority: 10,
            attrs_only: false,
            geom: Geom::Area(poly.clone()),
            attrs: Default::default(),
        };
        Bld {
            b: ObservedBuilding {
                id,
                fid: fid.into(),
                class: Some(class.into()),
                typology: Some(typ.into()),
                rings: gx::rings_of(&poly),
                ..Default::default()
            },
            poly,
            claim,
        }
    }

    #[test]
    fn rowhouse_pair_becomes_attached_while_detached_and_shed_stay_unchanged() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let cfg = AttachedDef { touch_m: 0.2, shared_min: 3.0, min_area: 40.0 };
        let mut blds = vec![
            mk_bld(1, "r1", 0.0, 0.0, 6.0, 10.0, "house", "detached_house"),
            mk_bld(2, "r2", 6.0, 0.0, 12.0, 10.0, "house", "detached_house"),
            mk_bld(3, "h_shed", 20.0, 0.0, 28.0, 10.0, "house", "detached_house"),
            mk_bld(4, "shed", 28.0, 0.0, 31.0, 4.0, "outbuilding", "outbuilding"),
            mk_bld(5, "h_mis", 40.0, 0.0, 48.0, 10.0, "house", "detached_house"),
            mk_bld(6, "tiny_mis", 48.0, 0.0, 53.0, 5.0, "house", "detached_house"),
            mk_bld(7, "gap1", 60.0, 0.0, 68.0, 10.0, "house", "detached_house"),
            mk_bld(8, "gap2", 68.6, 0.0, 76.6, 10.0, "house", "detached_house"),
            mk_bld(9, "graze1", 90.0, 0.0, 98.0, 10.0, "house", "detached_house"),
            mk_bld(10, "graze2", 98.0, 8.5, 106.0, 18.5, "house", "detached_house"),
        ];
        let promoted = classify_attached(&mut blds, &cfg);
        assert_eq!(promoted, 2);
        assert_eq!(blds[0].b.typology.as_deref(), Some("attached_house"));
        assert_eq!(blds[1].b.typology.as_deref(), Some("attached_house"));
        assert_eq!(blds[0].b.attr_sources.get("typology").map(String::as_str), Some("adjacency"));
        assert_eq!(blds[2].b.typology.as_deref(), Some("detached_house"));
        assert_eq!(blds[3].b.typology.as_deref(), Some("outbuilding"));
        assert_eq!(blds[4].b.typology.as_deref(), Some("detached_house"));
        assert_eq!(blds[5].b.typology.as_deref(), Some("detached_house"));
        assert_eq!(blds[6].b.typology.as_deref(), Some("detached_house"));
        assert_eq!(blds[7].b.typology.as_deref(), Some("detached_house"));
        assert_eq!(blds[8].b.typology.as_deref(), Some("detached_house"));
        assert_eq!(blds[9].b.typology.as_deref(), Some("detached_house"));
    }

    #[test]
    fn zone_and_area_rules_classify_untyped_buildings_with_honest_sources() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let res_poly = gx::mp(gx::rect_poly(-50.0, -50.0, 50.0, 50.0));
        let mut res_attrs = BTreeMap::new();
        res_attrs.insert("use".into(), serde_json::json!("residential"));
        let landuse = Claim {
            kind: "landuse".into(),
            source: "osm".into(),
            unit: String::new(),
            fid: "lu1".into(),
            priority: 1,
            attrs_only: false,
            geom: Geom::Area(res_poly),
            attrs: res_attrs,
        };
        let shop = Claim {
            kind: "shop".into(),
            source: "osm".into(),
            unit: String::new(),
            fid: "s1".into(),
            priority: 1,
            attrs_only: false,
            geom: Geom::Point(gx::P { x: 120.0, y: 5.0 }),
            attrs: Default::default(),
        };
        let b_shed = Claim {
            kind: "building".into(),
            source: "lod2".into(),
            unit: String::new(),
            fid: "b1".into(),
            priority: 10,
            attrs_only: false,
            geom: Geom::Area(gx::mp(gx::rect_poly(80.0, 0.0, 83.0, 3.5))),
            attrs: Default::default(),
        };
        let b_house = Claim {
            kind: "building".into(),
            source: "overture_buildings".into(),
            unit: String::new(),
            fid: "b2".into(),
            priority: 10,
            attrs_only: false,
            geom: Geom::Area(gx::mp(gx::rect_poly(0.0, 0.0, 12.0, 10.0))),
            attrs: Default::default(),
        };
        let b_shop = Claim {
            kind: "building".into(),
            source: "osm".into(),
            unit: String::new(),
            fid: "b3".into(),
            priority: 10,
            attrs_only: false,
            geom: Geom::Area(gx::mp(gx::rect_poly(118.0, 2.0, 122.0, 7.0))),
            attrs: Default::default(),
        };
        let mut w = World::new(
            Place { lat: 0.0, lon: 0.0, half: 150.0, label: "t".into() },
            ByKind::new(vec![landuse, shop, b_shed, b_house, b_shop]),
            vec![],
            Ledger::default(),
        );
        run(&mut w).expect("building run succeeds");
        let find = |fid: &str| w.bld.iter().find(|b| b.claim.fid == fid).unwrap();
        assert!(find("b1").b.class.is_none());
        assert!(find("b2").b.class.is_none());
        assert_eq!(find("b3").b.class.as_deref(), Some("commercial"));
        assert_eq!(find("b3").b.attr_sources.get("class").map(String::as_str), Some("poi"));
    }

    #[test]
    fn ground_anchored_buildings_emit_zero_base_when_terrain_verified_and_preserve_min_height() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let b_ground = Claim {
            kind: "building".into(),
            source: "osm".into(),
            unit: String::new(),
            fid: "g1".into(),
            priority: 10,
            attrs_only: false,
            geom: Geom::Area(gx::mp(gx::rect_poly(-5.0, -5.0, 5.0, 5.0))),
            attrs: Default::default(),
        };
        let b_elev = Claim {
            kind: "building".into(),
            source: "osm".into(),
            unit: String::new(),
            fid: "e1".into(),
            priority: 10,
            attrs_only: false,
            geom: Geom::Area(gx::mp(gx::rect_poly(15.0, -5.0, 25.0, 5.0))),
            attrs: [("min_height".into(), serde_json::json!(4.5))].into(),
        };
        let mut w = World::new(
            Place { lat: 0.0, lon: 0.0, half: 40.0, label: "t".into() },
            ByKind::new(vec![b_ground, b_elev]),
            vec![],
            Ledger::default(),
        );
        w.area.terrain = Some(map::area::ObservedTerrain {
            cell: 10.0,
            x0: -40.0,
            y0: -40.0,
            nx: 9,
            ny: 9,
            datum: 120.0,
            z: vec![Some(1.5); 81],
            source: "dem/elevation".into(),
        });
        run(&mut w).unwrap();
        let g1 = w.bld.iter().find(|b| b.claim.fid == "g1").unwrap();
        let e1 = w.bld.iter().find(|b| b.claim.fid == "e1").unwrap();
        assert_eq!(g1.b.base, None);
        assert_eq!(g1.b.attr_sources.get("base"), None);
        assert_eq!(e1.b.base, Some(4.5));
        assert_eq!(e1.b.attr_sources.get("base").map(String::as_str), Some("osm"));
    }
}
