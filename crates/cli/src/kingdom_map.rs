//! mapmaker kingdom_map <map dir> <out.png>: each kingdom of the game layer (game.json beside
//! map.json) printed with its centre, its animals by species (the dens' species and the pets of
//! the homes in it), its dens by kind, and its food and water by thing kind; and the plan tinted
//! by kingdom with the dens, food and water marked. What counts as food and water is in
//! `defs/cli/kingdom_map.toml`; the den marks are the den map's (defs/cli/den_map.toml).

use crate::den_map::{self, count};
use crate::sheet::{centre, inside, Rgb3, Sheet};
use crate::{pos, read_game, read_map};
use anyhow::Result;
use map::defs;
use map::game::{Den, GameLayer, Kingdom, Thing};
use map::schema::{Map, Pt};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::fmt::Write;
use std::path::Path;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    tints: Vec<Rgb3>,
    tint_share: f64,
    edge: Rgb3,
    edge_px: f64,
    centre_px: f64,
    thing_px: f64,
    food: Rgb3,
    water: Rgb3,
    food_kinds: Vec<String>,
    water_kinds: Vec<String>,
    pet_roles: Vec<String>,
}

/// what one kingdom holds
#[derive(Debug, Default)]
pub struct Holding<'a> {
    pub centre: Option<Pt>,
    pub area: f64,
    pub dens: Vec<&'a Den>,
    /// animals by species: one per den, and the homes' pets
    pub animals: BTreeMap<String, usize>,
    pub food: BTreeMap<&'a str, usize>,
    pub water: BTreeMap<&'a str, usize>,
}

fn holding<'a>(k: &Kingdom, g: &'a GameLayer, d: &Def) -> Holding<'a> {
    use geo::Area;
    let dens: Vec<&Den> = g.dens.iter().filter(|x| inside(&k.rings, x.p)).collect();
    let things: Vec<&Thing> = g.things.iter().filter(|t| inside(&k.rings, t.p)).collect();
    let mut animals: BTreeMap<String, usize> = count(dens.iter().map(|x| x.species.as_str())).into_iter().map(|(s, n)| (s.to_string(), n)).collect();
    for h in g.homes.iter().filter(|h| inside(&k.rings, h.door)) {
        for r in h.residents.iter().filter(|r| d.pet_roles.contains(&r.role)) {
            *animals.entry(r.role.clone()).or_default() += 1;
        }
    }
    Holding {
        centre: centre(&k.rings),
        area: map::gx::poly_of(&k.rings).unsigned_area(),
        animals,
        food: count(things.iter().filter(|t| d.food_kinds.contains(&t.kind)).map(|t| t.kind.as_str())),
        water: count(things.iter().filter(|t| d.water_kinds.contains(&t.kind)).map(|t| t.kind.as_str())),
        dens,
    }
}

fn counts<K: std::fmt::Display>(c: &BTreeMap<K, usize>) -> String {
    if c.is_empty() {
        return "none".into();
    }
    c.iter().map(|(k, n)| format!("{k} {n}")).collect::<Vec<_>>().join(", ")
}

/// the printed report
pub fn report(m: &Map, g: &GameLayer, hs: &[Holding]) -> String {
    let mut s = String::new();
    let _ = writeln!(s, "{}: {} kingdoms, {} dens, {} things, {} homes", m.meta.label, g.kingdoms.len(), g.dens.len(), g.things.len(), g.homes.len());
    for (i, (k, h)) in g.kingdoms.iter().zip(hs).enumerate() {
        let at = h.centre.map(|c| format!("{:.0},{:.0}", c[0], c[1])).unwrap_or_else(|| "nowhere".into());
        let _ = writeln!(s, "  {} {} at {at}: {:.0} m2, {} animals ({})", i + 1, k.name, h.area, h.animals.values().sum::<usize>(), counts(&h.animals));
        let _ = writeln!(s, "    dens: {}", counts(&count(h.dens.iter().map(|x| x.kind.as_str()))));
        let _ = writeln!(s, "    food: {}", counts(&h.food));
        let _ = writeln!(s, "    water: {}", counts(&h.water));
    }
    s
}

fn sheet(m: &Map, g: &GameLayer, hs: &[Holding], d: &Def, dd: &den_map::Def) -> Result<Sheet> {
    let half = m.meta.half_size;
    let (mut sh, v) = Sheet::plan(m, [-half, -half, half, half], None)?;
    sh.fade();
    let tint = |i: usize| d.tints[i % d.tints.len().max(1)];
    for (i, k) in g.kingdoms.iter().enumerate() {
        sh.tint(&v.rings(&k.rings), tint(i), d.tint_share);
    }
    for k in &g.kingdoms {
        sh.outline(&v.rings(&k.rings), d.edge_px, d.edge);
    }
    let ink = sh.d.ink;
    for t in &g.things {
        let (f, w) = (d.food_kinds.contains(&t.kind), d.water_kinds.contains(&t.kind));
        if f || w {
            sh.dot(v.px(t.p), d.thing_px + sh.d.mark_outline_px / 2.0, if f && w { d.water } else { ink });
            sh.dot(v.px(t.p), d.thing_px, if f { d.food } else { d.water });
        }
    }
    for den in &g.dens {
        den_map::mark(&mut sh, dd, den, v.px(den.p))?;
    }
    let (scale, paper) = (sh.d.text_scale, sh.d.paper);
    for (i, h) in hs.iter().enumerate() {
        let Some(c) = h.centre else { continue };
        let at = v.px(c);
        let sq = |r: f64| vec![vec![(at.0 - r, at.1 - r), (at.0 + r, at.1 - r), (at.0 + r, at.1 + r), (at.0 - r, at.1 + r), (at.0 - r, at.1 - r)]];
        sh.fill(&sq(d.centre_px + sh.d.mark_outline_px), d.edge);
        sh.fill(&sq(d.centre_px), paper);
        let label = (i + 1).to_string();
        let (tw, th) = (sh.text_w(&label, scale), sh.text_h(scale));
        sh.text((at.0 - tw / 2.0, at.1 - th / 2.0), &label, scale, d.edge);
    }
    let mut at = sh.add_legend();
    sh.legend_text(&mut at, &format!("{} KINGDOMS {} ANIMALS", g.kingdoms.len(), hs.iter().map(|h| h.animals.values().sum::<usize>()).sum::<usize>()));
    for (i, (k, h)) in g.kingdoms.iter().zip(hs).enumerate() {
        let c = tint(i);
        let r = sh.text_h(scale) / 2.0;
        sh.legend_row(&mut at, &format!("{} {} - {} DENS", i + 1, k.name, h.dens.len()), |s, q| s.fill(&[vec![(q.0 - r, q.1 - r), (q.0 + r, q.1 - r), (q.0 + r, q.1 + r), (q.0 - r, q.1 + r), (q.0 - r, q.1 - r)]], c));
    }
    den_map::legend_dens(&mut sh, &mut at, dd, &g.dens.iter().collect::<Vec<_>>())?;
    let (food, water, px) = (d.food, d.water, dd.mark_px / 2.0);
    sh.legend_row(&mut at, &format!("FOOD {}", hs.iter().map(|h| h.food.values().sum::<usize>()).sum::<usize>()), |s, q| s.dot(q, px, food));
    sh.legend_row(&mut at, &format!("WATER {}", hs.iter().map(|h| h.water.values().sum::<usize>()).sum::<usize>()), |s, q| s.dot(q, px, water));
    Ok(sh)
}

pub fn run(args: &[String]) -> Result<()> {
    let d: Def = defs::load("cli/kingdom_map")?;
    let dd = den_map::Def::load()?;
    let dir = Path::new(pos(args, 1, "map directory")?);
    let out = Path::new(pos(args, 2, "out.png")?);
    let (m, g) = (read_map(dir)?, read_game(dir)?);
    let hs: Vec<Holding> = g.kingdoms.iter().map(|k| holding(k, &g, &d)).collect();
    print!("{}", report(&m, &g, &hs));
    sheet(&m, &g, &hs, &d, &dd)?.save(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::game::{Home, Resident};

    #[test]
    fn kingdoms_count_their_animals_dens_food_and_water() {
        defs::init(&defs::test_root());
        let d: Def = defs::load("cli/kingdom_map").unwrap();
        let dd = den_map::Def::load().unwrap();
        let m = crate::map_probe::tests::small_map();
        let mut g = den_map::tests::dens();
        let half = |x0: f64, x1: f64| vec![vec![[x0, -12.0], [x1, -12.0], [x1, 12.0], [x0, 12.0], [x0, -12.0]]];
        g.kingdoms = vec![Kingdom { rings: half(-12.0, 0.0), name: "west".into(), ..Default::default() }, Kingdom { rings: half(0.0, 12.0), name: "east".into(), ..Default::default() }];
        let thing = |kind: &str, p: Pt| Thing { kind: kind.into(), p, z: 0.0, home: None, from: String::new(), ..Default::default() };
        g.things = vec![thing("bin", [-3.0, 9.0]), thing("bin", [-4.0, 9.0]), thing("pet_bowl", [3.0, 9.0]), thing("bird_bath", [4.0, 9.0]), thing("bench", [5.0, 9.0])];
        g.homes = vec![Home { door: [-5.0, 0.0], residents: vec![Resident { role: "adult".into(), age: 40, traits: Default::default(), ..Default::default() }, Resident { role: "dog".into(), age: 3, traits: Default::default(), ..Default::default() }], ..Default::default() }];
        let hs: Vec<Holding> = g.kingdoms.iter().map(|k| holding(k, &g, &d)).collect();
        // west: brown_rat, fox (dens at x = -7) and the dog; east: hedgehog, grey_squirrel; the roof den at x = 0 sits on the edge
        assert_eq!(hs[0].animals.get("dog"), Some(&1));
        assert_eq!(hs[0].animals.get("brown_rat"), Some(&1));
        assert_eq!(hs[1].animals.get("hedgehog"), Some(&1));
        assert_eq!(hs[0].food.get("bin"), Some(&2));
        assert_eq!(hs[1].food.get("pet_bowl"), Some(&1));
        assert_eq!(hs[1].water.get("pet_bowl"), Some(&1));
        assert_eq!(hs[1].water.get("bird_bath"), Some(&1));
        assert!(!hs[1].food.contains_key("bench"));
        let c = hs[0].centre.unwrap();
        assert!((c[0] + 6.0).abs() < 1e-9 && c[1].abs() < 1e-9);
        let text = report(&m, &g, &hs);
        assert!(text.contains("1 west at -6,0"), "{text}");
        assert!(text.contains("food: bin 2"), "{text}");
        let sh = sheet(&m, &g, &hs, &d, &dd).unwrap();
        assert!(sh.img.pixels().any(|p| p.0 == d.food) && sh.img.pixels().any(|p| p.0 == d.water));
        let out = std::env::temp_dir().join(format!("kingdom_map_test_{}.png", std::process::id()));
        sh.save(&out).unwrap();
        let _ = std::fs::remove_file(out);
    }
}
