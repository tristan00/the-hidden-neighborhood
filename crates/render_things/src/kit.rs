//! Every prop, piece of street and yard furniture and playground or yard object the map holds,
//! drawn from its row in the part table (defs/render/parts.toml, render_kit::parts): as tall as the
//! map says, facing the way it faces, in its stated colour; numeric attributes
//! (width, depth, capacity, ...) as its measures, `form` choosing the row's form. The row is the
//! one for `kind/text` where the table has it (the prop rules write a source's type into the text:
//! furniture/bench), else `kind`, else the table's marker for a thing nothing here draws (counted
//! and reported). Since a prop's text is its source's type, not words on it, plates carry only the
//! row's own lettering (STOP). Each stands on the ground at its foot.

use anyhow::{anyhow, Result};
use map::game::GameLayer;
use map::schema::{Map, Prop};
use render_kit::parts::{Kit, Thing};
use render_kit::Builder;
use std::collections::BTreeMap;

pub fn load() -> Result<Kit> {
    Kit::new(map::defs::load("render/parts")?, map::defs::load("render/font")?).map_err(|e| anyhow!("defs/render/{e}"))
}

/// the row a prop is drawn by
fn key<'a>(kit: &Kit, p: &'a Prop) -> String {
    let typed = format!("{}/{}", p.kind, p.text);
    if !p.text.is_empty() && kit.table.kind.contains_key(&typed) {
        typed
    } else {
        p.kind.clone()
    }
}

/// a thing's measures: its height and every attribute that reads as a number
pub fn measures(h: f64, attrs: &BTreeMap<String, String>) -> BTreeMap<String, f64> {
    let mut nums: BTreeMap<String, f64> = attrs.iter().filter_map(|(k, v)| v.trim().parse::<f64>().ok().map(|x| (k.clone(), x))).collect();
    nums.insert("h".into(), h);
    nums
}

pub fn draw(b: &mut Builder, map: &Map, kit: &Kit) -> Result<()> {
    let mut unknown = BTreeMap::<String, usize>::new();
    for p in &map.props {
        b.stand(b.ground().map(|g| g.at(p.p)));
        let kind = key(kit, p);
        // yaw is the compass bearing the prop faces
        let t = Thing { p: p.p, out: [p.yaw.sin(), p.yaw.cos()], z: 0.0, nums: measures(p.height, &p.attrs), attrs: &p.attrs, colour: p.attrs.get("colour").and_then(|c| map::colour::parse(c)), text: "" };
        if !kit.draw(b, &kind, &t).map_err(|e| anyhow!("defs/render/parts.toml {e}"))? {
            *unknown.entry(kind).or_default() += 1;
        }
    }
    b.stand(None);
    report(&unknown, "props");
    Ok(())
}

/// the furniture of every interior (`Level.furniture`), each on its level's floor in the building's
/// stand (a ceiling fitting, `mount = ceiling`, hangs from the level's ceiling)
pub fn furniture(b: &mut Builder, map: &Map, kit: &Kit) -> Result<()> {
    let mut unknown = BTreeMap::<String, usize>::new();
    for it in &map.interiors {
        let Some(bl) = map.buildings.get(it.building) else { continue };
        b.stand(bl.ground);
        for lvl in &it.levels {
            for p in &lvl.furniture {
                let floor = bl.base + lvl.z;
                let z = if p.attrs.get("mount").is_some_and(|m| m == "ceiling") { floor + lvl.height - p.height } else { floor };
                // the plan size it was placed with is the row's width and depth
                let mut nums = measures(p.height, &p.attrs);
                for (from, to) in [("width", "w"), ("depth", "d")] {
                    if let Some(v) = nums.get(from).copied() {
                        nums.insert(to.into(), v);
                    }
                }
                let t = Thing { p: p.p, out: [p.yaw.sin(), p.yaw.cos()], z, nums, attrs: &p.attrs, colour: p.attrs.get("colour").and_then(|c| map::colour::parse(c)), text: "" };
                if !kit.draw(b, &p.kind, &t).map_err(|e| anyhow!("defs/render/parts.toml {e}"))? {
                    *unknown.entry(p.kind.clone()).or_default() += 1;
                }
            }
        }
    }
    b.stand(None);
    report(&unknown, "furniture");
    Ok(())
}

/// the game layer's dens, each drawn as the mark it leaves (`den/<kind>` rows) where it is
pub fn dens(b: &mut Builder, game: &GameLayer, kit: &Kit) -> Result<()> {
    let none = BTreeMap::new();
    let mut unknown = BTreeMap::<String, usize>::new();
    for d in &game.dens {
        b.stand(b.ground().map(|g| g.at(d.p)));
        let kind = format!("den/{}", d.kind);
        let t = Thing { p: d.p, out: [0.0, 1.0], z: d.z, nums: BTreeMap::new(), attrs: &none, colour: None, text: "" };
        if !kit.draw(b, &kind, &t).map_err(|e| anyhow!("defs/render/parts.toml {e}"))? {
            *unknown.entry(kind).or_default() += 1;
        }
    }
    b.stand(None);
    report(&unknown, "dens");
    Ok(())
}

/// kinds drawn as the marker: say which
pub fn report(unknown: &BTreeMap<String, usize>, what: &str) {
    if !unknown.is_empty() {
        eprintln!("{what} with no row in defs/render/parts.toml, drawn as its unknown marker: {unknown:?}");
    }
}
