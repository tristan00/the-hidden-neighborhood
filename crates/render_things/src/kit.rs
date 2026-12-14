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

pub fn draw(b: &mut Builder, map: &Map, kit: &Kit, vehicles: &[String], skip: &std::collections::BTreeSet<usize>) -> Result<()> {
    let mut unknown = BTreeMap::<String, usize>::new();
    for (_, p) in map.props.iter().enumerate().filter(|(i, p)| !vehicles.contains(&p.kind) && !skip.contains(i)) {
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

/// one prop in a state the game gives it: its lid open (drawn by its row's `open` form, where the
/// row has one) or knocked over (turned onto its side about its foot, away from where it faces)
pub fn one(b: &mut Builder, p: &Prop, kit: &Kit, open: bool, tipped: bool) -> Result<()> {
    let mut attrs = p.attrs.clone();
    if open {
        // its row's `open` form draws the lid raised; parts `when = "!open"` (the shut lid) drop
        attrs.insert("form".into(), "open".into());
        attrs.insert("open".into(), "1".into());
    }
    let kind = key(kit, p);
    let foot = b.ground().map_or(0.0, |g| g.at(p.p));
    let mut own = Builder::new(None);
    let out = [p.yaw.sin(), p.yaw.cos()];
    let t = Thing { p: [0.0, 0.0], out, z: 0.0, nums: measures(p.height, &attrs), attrs: &attrs, colour: attrs.get("colour").and_then(|c| map::colour::parse(c)), text: "" };
    kit.draw(&mut own, &kind, &t).map_err(|e| anyhow!("defs/render/parts.toml {e}"))?;
    // turned a quarter about the horizontal axis across its facing, its top falling back: what
    // pointed up points back, what pointed out points up; then set down on its lowest point
    let o = [out[0] as f32, out[1] as f32];
    let turn = |v: [f32; 3]| -> [f32; 3] {
        if !tipped {
            return v;
        }
        let along = v[0] * o[0] + v[1] * o[1];
        [v[0] - along * o[0] - v[2] * o[0], v[1] - along * o[1] - v[2] * o[1], along]
    };
    let mut pieces = own.finish();
    let low = pieces.iter().flat_map(|q| q.mesh.positions.iter()).map(|v| turn(*v)[2]).fold(f32::INFINITY, f32::min);
    let lift = if tipped && low.is_finite() { -low } else { 0.0 };
    for piece in &mut pieces {
        for v in &mut piece.mesh.positions {
            let q = turn(*v);
            *v = [q[0] + p.p[0] as f32, q[1] + p.p[1] as f32, q[2] + lift + foot as f32];
        }
        for n in &mut piece.mesh.normals {
            *n = turn(*n);
        }
    }
    for piece in pieces {
        b.add(piece);
    }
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
