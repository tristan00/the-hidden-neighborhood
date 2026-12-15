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

pub fn load() -> Result<&'static Kit> {
    Kit::shared(|| {
        let table = map::defs::load("render/parts").map_err(|e| format!("{e:#}"))?;
        let font = map::defs::load("render/font").map_err(|e| format!("{e:#}"))?;
        Kit::new(table, font).map_err(|e| format!("defs/render/{e}"))
    })
    .map_err(|e| anyhow!(e))
}

/// the row a prop is drawn by: `kind/text` where present, else `kind`, else `furniture/<kind>`
fn key<'a>(kit: &Kit, p: &'a Prop) -> std::borrow::Cow<'a, str> {
    if !p.text.is_empty() {
        let typed = format!("{}/{}", p.kind, p.text);
        if kit.table.kind.contains_key(&typed) {
            return std::borrow::Cow::Owned(typed);
        }
    }
    if !kit.table.kind.contains_key(&p.kind) {
        let furn = format!("furniture/{}", p.kind);
        if kit.table.kind.contains_key(&furn) {
            return std::borrow::Cow::Owned(furn);
        }
    }
    std::borrow::Cow::Borrowed(p.kind.as_str())
}

/// a thing's measures: direct `[w, d, h]` plus any extra numeric attributes (empty BTreeMap when none)
fn measures_parts(h: f64, attrs: &BTreeMap<String, String>) -> ([f64; 3], BTreeMap<String, f64>) {
    let mut size = [0.0, 0.0, h];
    let mut nums = BTreeMap::new();
    for (k, v) in attrs {
        if let Ok(x) = v.trim().parse::<f64>() {
            match k.as_str() {
                "w" => size[0] = x,
                "d" => size[1] = x,
                "h" => {}
                _ => {
                    nums.insert(k.clone(), x);
                }
            }
        }
    }
    (size, nums)
}

pub fn draw(b: &mut Builder, map: &Map, kit: &Kit, vehicles: &[String], skip: &std::collections::BTreeSet<usize>) -> Result<()> {
    use rayon::prelude::*;
    let ground = b.ground().cloned();
    let chunk_size = 1024usize;
    let batches: Vec<(Vec<render_kit::Piece>, BTreeMap<String, usize>)> = map
        .props
        .par_chunks(chunk_size)
        .enumerate()
        .map(|(ci, slice)| -> Result<(Vec<render_kit::Piece>, BTreeMap<String, usize>)> {
            let mut local = Builder::new(ground.clone());
            let mut unknown = BTreeMap::<String, usize>::new();
            let base = ci * chunk_size;
            for (k, p) in slice.iter().enumerate() {
                let i = base + k;
                if vehicles.contains(&p.kind) || skip.contains(&i) {
                    continue;
                }
                let foot = local.ground().map(|g| g.at(p.p));
                local.stand(foot);
                let kind = key(kit, p);
                // yaw is the compass bearing the prop faces
                let out = [p.yaw.sin(), p.yaw.cos()];
                let (size, mut nums) = measures_parts(p.height, &p.attrs);
                if let (Some(g), Some(z0)) = (local.ground(), foot) {
                    let drop = kit.footprint_drop(g, &kind, p.p, out, size, true, z0);
                    if drop > 0.0 {
                        nums.insert("drop".into(), drop);
                    }
                }
                let colour = p.attrs.get("colour").and_then(|c| map::colour::parse(c));
                let sign_text = if kind.as_ref() == "street_name_sign" { p.text.split('|').next().unwrap_or("") } else { "" };
                // assign perpendicular traffic-signal aspects contrasting red/green phases when unstated
                let mut signal_attrs;
                let attrs = if kind.as_ref() == "traffic_signal" && !p.attrs.contains_key("phase") {
                    signal_attrs = p.attrs.clone();
                    let ns = out[1].abs() >= out[0].abs();
                    signal_attrs.insert("phase".into(), if ns { "green" } else { "red" }.into());
                    &signal_attrs
                } else {
                    &p.attrs
                };
                let t = Thing { p: p.p, out, z: 0.0, size, nums, attrs, colour, text: sign_text };
                if !kit.draw(&mut local, &kind, &t).map_err(|e| anyhow!("defs/render/parts.toml {e}"))? {
                    *unknown.entry(kind.into_owned()).or_default() += 1;
                }
            }
            local.stand(None);
            Ok((local.finish(), unknown))
        })
        .collect::<Result<_>>()?;
    let mut unknown = BTreeMap::<String, usize>::new();
    for (pieces, unk) in batches {
        for piece in pieces {
            b.add(piece);
        }
        for (k, v) in unk {
            *unknown.entry(k).or_default() += v;
        }
    }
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
    let (size, nums) = measures_parts(p.height, &attrs);
    let t = Thing { p: [0.0, 0.0], out, z: 0.0, size, nums, attrs: &attrs, colour: attrs.get("colour").and_then(|c| map::colour::parse(c)), text: "" };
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

/// the game layer's dens, each drawn as the mark it leaves (`den/<kind>` rows) where it is
pub fn dens(b: &mut Builder, game: &GameLayer, kit: &Kit) -> Result<()> {
    let none = BTreeMap::new();
    let mut unknown = BTreeMap::<String, usize>::new();
    for d in &game.dens {
        let g = b.ground().map(|gr| gr.at(d.p));
        b.stand(g);
        let kind = format!("den/{}", d.kind);
        let local_z = (d.z - g.unwrap_or(0.0)).max(0.0);
        let fl = d.facing[0].hypot(d.facing[1]);
        let out = if fl > 1e-4 { [d.facing[0] / fl, d.facing[1] / fl] } else { [0.0, 1.0] };
        let t = Thing { p: d.p, out, z: local_z, size: [0.0; 3], nums: BTreeMap::new(), attrs: &none, colour: None, text: "" };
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bare_furniture_kinds_and_bridge_pier_resolve() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let kit = load().expect("parts.toml loads");
        for kind in ["drinking_water", "vending_machine", "picnic_table", "bridge_pier", "recycling", "street_lamp"] {
            let prop = Prop { kind: kind.into(), p: [0.0, 0.0], height: 0.0, yaw: 0.0, text: String::new(), attrs: BTreeMap::new(), source: String::new(), inferred: false, filled_by: String::new() };
            let resolved = key(&kit, &prop);
            assert!(kit.table.kind.contains_key(resolved.as_ref()), "{kind} resolved to missing row {resolved}");
        }
        // bus_stop draws shelter glazing and timber bench directly from OSM shelter=yes / bench=yes attrs
        let mut attrs = BTreeMap::new();
        attrs.insert("shelter".into(), "yes".into());
        attrs.insert("bench".into(), "yes".into());
        let mut b = Builder::new(None);
        let t = Thing { p: [0.0, 0.0], out: [0.0, 1.0], z: 0.0, size: [0.0; 3], nums: BTreeMap::new(), attrs: &attrs, colour: None, text: "" };
        assert!(kit.draw(&mut b, "bus_stop", &t).expect("bus_stop draws"));
        let pieces = b.finish();
        assert!(pieces.iter().any(|p| p.material == "glass/clear"), "shelter=yes should emit glass windscreens");
        assert!(pieces.iter().any(|p| p.material == "wall/wood"), "bench=yes should emit timber bench");
    }
}
