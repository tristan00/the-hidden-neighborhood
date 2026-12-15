//! What is built onto a building (Building.elements: balconies, canopies, awnings, dormers, bay
//! windows, porches, steps, fire escapes, signs, chimneys, gutters, downpipes, cornices, wall fittings, ...),
//! each drawn from its row in the part table (defs/render/parts.toml, render_kit::parts): the row
//! `wall/<kind>` where there is one (a sign on a wall is not a sign on its post), else `<kind>`,
//! else the table's marker (counted and reported). It stands at its point on the wall facing away
//! from it, its foot at its height over the building's ground; its size, text, colour and numeric
//! attributes are its measures, its `form` attribute picks the row's form, and the building's floor
//! height over the ground is `floor_h`.

use crate::inside::Under;
use crate::Defs;
use anyhow::{anyhow, Result};
use map::schema::Building;
use render_kit::parts::{Kit, Thing};
use render_kit::plane::inside;
use render_kit::{Builder, Paint, Pt};
use std::collections::BTreeMap;

pub fn load() -> Result<&'static Kit> {
    Kit::shared(|| {
        let table = map::defs::load("render/parts").map_err(|e| format!("{e:#}"))?;
        let font = map::defs::load("render/font").map_err(|e| format!("{e:#}"))?;
        Kit::new(table, font).map_err(|e| format!("defs/render/{e}"))
    })
    .map_err(|e| anyhow!(e))
}

/// draws rooftop solar PV array rows aligned with `e.dir` (long axis = `size[0]`, short axis =
/// `size[1]`) and clipped strictly inside the building's roof polygon so panels never overhang
/// parapets or jut into mid-air over L-shaped / irregular footprints
fn draw_solar_panel(b: &mut Builder, bl: &Building, e: &map::layers::Element) {
    let w = if e.size[0] > 0.0 { e.size[0] } else { 3.4 };
    let d = if e.size[1] > 0.0 { e.size[1] } else { 2.0 };
    let len = e.dir[0].hypot(e.dir[1]);
    let ax = if len > 1e-6 { [e.dir[0] / len, e.dir[1] / len] } else { [1.0, 0.0] };
    let perp = [-ax[1], ax[0]];
    let z = e.z;
    let margin = 0.45f64;
    let inside_roof = |pt: Pt| -> bool {
        if bl.rings.is_empty() {
            return true;
        }
        // require centre and 4 inset probes inside the roof footprint so panels stay clear of parapets
        inside(&bl.rings, pt)
            && inside(&bl.rings, [pt[0] + margin, pt[1]])
            && inside(&bl.rings, [pt[0] - margin, pt[1]])
            && inside(&bl.rings, [pt[0], pt[1] + margin])
            && inside(&bl.rings, [pt[0], pt[1] - margin])
    };
    let frame_paint = Paint::new("frame", [168, 172, 178]);
    let cell_paint = Paint::new("window", [22, 32, 54]);
    let rail_paint = Paint::new("rail", [122, 126, 132]);
    // subdivide large arrays into realistic PV rows (~1.75 m module width + 0.65 m service aisle)
    // and ~3.6 m bank segments so L-shaped/courtyard roofs receive clean roof-hugging PV banks
    let row_pitch = 2.40f64;
    let row_d = 1.72f64;
    let bank_w = 3.80f64;
    let bank_gap = 0.20f64;
    let n_rows = ((d / row_pitch).floor() as usize).max(1);
    let n_cols = ((w / (bank_w + bank_gap)).floor() as usize).max(1);
    let actual_d = if n_rows == 1 { d.min(row_d) } else { row_d };
    let actual_w = if n_cols == 1 { w.min(bank_w) } else { (w - (n_cols.saturating_sub(1)) as f64 * bank_gap) / n_cols as f64 };
    let row_step = if n_rows == 1 { 0.0 } else { (d - actual_d) / (n_rows - 1) as f64 };
    let col_step = if n_cols == 1 { 0.0 } else { (w - actual_w) / (n_cols - 1) as f64 };
    for r in 0..n_rows {
        let v_off = if n_rows == 1 { 0.0 } else { -d * 0.5 + actual_d * 0.5 + r as f64 * row_step };
        for c in 0..n_cols {
            let u_off = if n_cols == 1 { 0.0 } else { -w * 0.5 + actual_w * 0.5 + c as f64 * col_step };
            let cx = e.p[0] + ax[0] * u_off + perp[0] * v_off;
            let cy = e.p[1] + ax[1] * u_off + perp[1] * v_off;
            let hw = actual_w * 0.5;
            let hd = actual_d * 0.5;
            let corners = [
                [cx - ax[0] * hw - perp[0] * hd, cy - ax[1] * hw - perp[1] * hd],
                [cx + ax[0] * hw - perp[0] * hd, cy + ax[1] * hw - perp[1] * hd],
                [cx + ax[0] * hw + perp[0] * hd, cy + ax[1] * hw + perp[1] * hd],
                [cx - ax[0] * hw + perp[0] * hd, cy - ax[1] * hw + perp[1] * hd],
            ];
            if !corners.iter().all(|&q| inside_roof(q)) {
                continue;
            }
            // low-profile aluminium ballast rack + gently tilted dark PV glass panel (10 deg rise)
            let z_lo = z + 0.08;
            let z_hi = z + 0.08 + actual_d * 0.16;
            b.boxy([cx, cy], ax, actual_w * 0.92, actual_d * 0.80, z, z_lo, &rail_paint);
            let p0 = [corners[0][0], corners[0][1], z_lo];
            let p1 = [corners[1][0], corners[1][1], z_lo];
            let p2 = [corners[2][0], corners[2][1], z_hi];
            let p3 = [corners[3][0], corners[3][1], z_hi];
            // outer aluminium frame underside + tilted front glass face
            b.quad(p0, p1, p2, p3, &cell_paint);
            b.quad([p0[0], p0[1], z_lo - 0.03], [p1[0], p1[1], z_lo - 0.03], p1, p0, &frame_paint);
            b.quad([p1[0], p1[1], z_lo - 0.03], [p2[0], p2[1], z_hi - 0.03], p2, p1, &frame_paint);
            b.quad([p2[0], p2[1], z_hi - 0.03], [p3[0], p3[1], z_hi - 0.03], p3, p2, &frame_paint);
            b.quad([p3[0], p3[1], z_hi - 0.03], [p0[0], p0[1], z_lo - 0.03], p0, p3, &frame_paint);
        }
    }
}

/// draws a building's elements (the builder stands where the building does); counts the kinds
/// drawn as the marker
pub fn draw(b: &mut Builder, bl: &Building, d: &Defs, under: Option<&Under>, kit: &Kit, unknown: &mut BTreeMap<String, usize>) -> Result<()> {
    for e in &bl.elements {
        if e.kind == "solar_panel" {
            draw_solar_panel(b, bl, e);
            continue;
        }
        let on_wall = format!("wall/{}", e.kind);
        let kind = if kit.table.kind.contains_key(&on_wall) { on_wall } else { e.kind.clone() };
        let mut nums = BTreeMap::new();
        for (k, v) in &e.attrs {
            if let Ok(x) = v.trim().parse::<f64>() {
                if !matches!(k.as_str(), "w" | "d" | "h") {
                    nums.insert(k.clone(), x);
                }
            }
        }
        if let Some(f) = bl.floor {
            nums.insert("floor_h".into(), f);
        }
        let mut z = e.z;
        let mut size = e.size;
        if e.kind == "doormat" {
            // sit flush on any step/stoop/porch landing at this door, else on the local walkway/ground
            let landing = bl.elements.iter().find_map(|o| {
                let d2 = (o.p[0] - e.p[0]).powi(2) + (o.p[1] - e.p[1]).powi(2);
                if d2 > 0.95 * 0.95 {
                    return None;
                }
                match o.kind.as_str() {
                    "steps" | "stoop" => Some(o.z + o.size[2]),
                    "porch" => Some(bl.floor.unwrap_or(0.6)),
                    _ => None,
                }
            });
            if let Some(lz) = landing {
                z = lz + 0.004;
            } else if let (Some(g), Some(bg)) = (b.ground(), bl.ground) {
                z = (g.at(e.p) - bg) + 0.008;
            }
        }
        if e.kind == "chimney" && bl.eave < 12.0 {
            if size[0] > 0.0 {
                size[0] = size[0].min(1.1);
            }
            if size[1] > 0.0 {
                size[1] = size[1].min(0.9);
            }
            if size[2] > 0.0 {
                size[2] = size[2].min(1.5);
            }
        }
        // sloped overhangs drop below the wall eave: align gutters and downpipes to the actual
        // extrapolated roof edge so gutters tuck cleanly against the fascia instead of floating
        if let Some(u) = under {
            if e.kind == "gutter" {
                if let Some(rz) = u.eave_at(e.p) {
                    let target = (rz - d.roofs.thickness * 0.55 - size[2] * 0.5).max(0.0);
                    if (target - z).abs() > 1.2 {
                        continue;
                    }
                    z = target;
                }
            } else if e.kind == "downpipe" {
                if let Some(rz) = u.eave_at(e.p) {
                    let top = rz - d.roofs.thickness * 0.45;
                    if z + size[2] > top {
                        size[2] = (top - z).max(0.5);
                    }
                }
            }
        }
        if z <= 0.05 {
            if let (Some(g), Some(bg)) = (b.ground(), bl.ground) {
                let drop = kit.footprint_drop(g, &kind, e.p, e.dir, size, false, bg + z);
                if drop > 0.0 {
                    nums.insert("drop".into(), drop);
                }
            }
        }
        let colour = match e.colour.as_slice() {
            [r, g, bb] => Some([*r, *g, *bb]),
            _ => None,
        };
        let t = Thing { p: e.p, out: e.dir, z, size, nums, attrs: &e.attrs, colour, text: &e.text };
        if !kit.draw(b, &kind, &t).map_err(|err| anyhow!("defs/render/parts.toml {err}"))? {
            *unknown.entry(kind).or_default() += 1;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solar_panel_aligns_long_axis_with_dir_and_clips_inside_roof() {
        let bl = Building {
            rings: vec![vec![[0.0, 0.0], [6.0, 0.0], [6.0, 20.0], [0.0, 20.0], [0.0, 0.0]]],
            eave: 8.0,
            ..Default::default()
        };
        // long axis along +Y (length 18 m, width 5 m) — must stay strictly inside [0..6, 0..20]
        let e = map::layers::Element {
            kind: "solar_panel".into(),
            p: [3.0, 10.0],
            dir: [0.0, 1.0],
            z: 8.0,
            size: [18.0, 5.0, 0.0],
            ..Default::default()
        };
        let mut b = Builder::new(None);
        draw_solar_panel(&mut b, &bl, &e);
        let pieces = b.finish();
        let glass = pieces.iter().find(|p| p.material == "window").expect("solar panel glass");
        for p in &glass.mesh.positions {
            assert!(p[0] >= 0.0 && p[0] <= 6.0 && p[1] >= 0.0 && p[1] <= 20.0, "solar vertex outside roof: {p:?}");
        }
    }
}
