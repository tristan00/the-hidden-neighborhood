//! What is built onto a building (Building.elements: balconies, canopies, awnings, dormers, bay
//! windows, porches, steps, fire escapes, signs, chimneys, gutters, downpipes, cornices, wall fittings, ...),
//! each drawn from its row in the part table (defs/render/parts.toml, render_kit::parts): the row
//! `wall/<kind>` where there is one (a sign on a wall is not a sign on its post), else `<kind>`,
//! else the table's marker (counted and reported). It stands at its point on the wall facing away
//! from it, its foot at its height over the building's ground; its size, text, colour and numeric
//! attributes are its measures, its `form` attribute picks the row's form, and the building's floor
//! height over the ground is `floor_h`.

use anyhow::{anyhow, Result};
use map::schema::Building;
use render_kit::parts::{Kit, Thing};
use render_kit::Builder;
use std::collections::BTreeMap;

pub fn load() -> Result<Kit> {
    Kit::new(map::defs::load("render/parts")?, map::defs::load("render/font")?).map_err(|e| anyhow!("defs/render/{e}"))
}

/// draws a building's elements (the builder stands where the building does); counts the kinds
/// drawn as the marker
pub fn draw(b: &mut Builder, bl: &Building, kit: &Kit, unknown: &mut BTreeMap<String, usize>) -> Result<()> {
    for e in &bl.elements {
        let on_wall = format!("wall/{}", e.kind);
        let kind = if kit.table.kind.contains_key(&on_wall) { on_wall } else { e.kind.clone() };
        let mut nums: BTreeMap<String, f64> = e.attrs.iter().filter_map(|(k, v)| v.trim().parse::<f64>().ok().map(|x| (k.clone(), x))).collect();
        for (k, v) in ["w", "d", "h"].iter().zip(e.size) {
            nums.insert(k.to_string(), v);
        }
        if let Some(f) = bl.floor {
            nums.insert("floor_h".into(), f);
        }
        let colour = match e.colour.as_slice() {
            [r, g, bb] => Some([*r, *g, *bb]),
            _ => None,
        };
        let t = Thing { p: e.p, out: e.dir, z: e.z, nums, attrs: &e.attrs, colour, text: &e.text };
        if !kit.draw(b, &kind, &t).map_err(|err| anyhow!("defs/render/parts.toml {err}"))? {
            *unknown.entry(kind).or_default() += 1;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::layers::Element;

    fn el(kind: &str, z: f64, size: [f64; 3], text: &str) -> Element {
        Element { kind: kind.into(), p: [5.0, 0.0], dir: [0.0, -1.0], z, size, text: text.into(), ..Default::default() }
    }

    #[test]
    fn elements_stand_out_from_their_wall() {
        map::defs::init(&map::defs::test_root());
        let kit = load().unwrap();
        let bl = Building { floor: Some(0.85), elements: vec![el("balcony", 3.0, [3.0, 1.2, 1.1], ""), el("steps", 0.0, [1.2, 0.0, 0.85], ""), el("sign", 3.0, [4.0, 0.08, 0.6], "Boulangerie")], ..Default::default() };
        let mut b = Builder::new(None);
        let mut unknown = BTreeMap::new();
        draw(&mut b, &bl, &kit, &mut unknown).unwrap();
        assert!(unknown.is_empty());
        let pieces = b.finish();
        let all: Vec<[f32; 3]> = pieces.iter().flat_map(|p| p.mesh.positions.clone()).collect();
        // everything stands out from the wall (y = 0, facing south: y <= 0)
        assert!(all.iter().all(|v| v[1] <= 1e-4), "out from the wall");
        // the balcony reaches 1.2 m out, its slab under its floor at 3 m, its guard to 4.1 m
        assert!(all.iter().any(|v| (v[1] + 1.2).abs() < 1e-4) && all.iter().any(|v| (v[2] - 4.1).abs() < 1e-4));
        // five steps (0.85 / 0.17) up to the floor
        let wall = pieces.iter().find(|p| p.material == "wall").unwrap();
        let tops: std::collections::BTreeSet<i64> = wall.mesh.positions.iter().filter(|v| v[2] < 1.0).map(|v| (v[2] * 100.0).round() as i64).collect();
        assert!(tops.contains(&85) && tops.contains(&17), "{tops:?}");
        // the sign on the wall is a lettered fascia, not a sign on a post
        let sign = pieces.iter().find(|p| p.material == "sign").unwrap();
        assert!(sign.mesh.bounds().unwrap().0[2] >= 3.0 - 1e-4);
        assert!(sign.mesh.triangles() > 12 + 20, "letters on it");
        let odd = Building { elements: vec![el("no_such", 2.0, [0.0, 0.0, 0.0], "")], ..Default::default() };
        draw(&mut Builder::new(None), &odd, &kit, &mut unknown).unwrap();
        assert_eq!(unknown.len(), 1, "the unknown kind counted");
    }
}
