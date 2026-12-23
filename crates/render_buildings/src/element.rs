use crate::inside::Under;
use crate::Defs;
use anyhow::{anyhow, Result};
use map::schema::Building;
use render_kit::parts::{Kit, Thing};
use render_kit::plane::inside;
use render_kit::Builder;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

fn glb_arch_kinds() -> &'static BTreeSet<String> {
    static SET: OnceLock<BTreeSet<String>> = OnceLock::new();
    SET.get_or_init(|| {
        let mut out = BTreeSet::new();
        let dir = map::defs::root().join("assets/models/arch");
        if let Ok(entries) = std::fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|e| e.to_str()) == Some("glb") {
                    if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                        out.insert(stem.to_string());
                    }
                }
            }
        }
        out
    })
}

pub fn has_glb_arch(kind: &str) -> bool {
    matches!(
        kind,
        "chimney"
            | "condenser"
            | "rooftop_unit"
            | "hvac"
            | "vent"
            | "skylight"
            | "solar_panel"
            | "awning"
            | "canopy"
            | "balcony"
            | "porch"
            | "stoop"
            | "fire_escape"
            | "lantern"
            | "hose_reel"
            | "doormat"
            | "letterbox"
            | "bay_window"
            | "dormer"
            | "cat_flap"
            | "blade_sign"
            | "bollard"
            | "loading_dock"
            | "meter_box"
    ) || glb_arch_kinds().contains(kind)
}

pub fn load() -> Result<&'static Kit> {
    Kit::shared(|| {
        let table = map::defs::load("render/parts").map_err(|e| format!("{e:#}"))?;
        let font = render_kit::text::Font::from_root(map::defs::root())?;
        Kit::new(table, font).map_err(|e| format!("defs/render/{e}"))
    })
    .map_err(|e| anyhow!(e))
}

pub fn draw(b: &mut Builder, bl: &Building, d: &Defs, under: Option<&Under>, kit: &Kit, unknown: &mut BTreeMap<String, usize>) -> Result<()> {
    let door_spots: Vec<([f64; 2], f64)> = bl
        .openings
        .iter()
        .filter(|o| matches!(o.kind.as_str(), "door" | "open"))
        .filter_map(|o| {
            let (rings, base, eave) = match o.part {
                Some(k) => bl.parts.get(k).map(|p| (&p.rings, p.base, p.eave))?,
                None => (&bl.rings, bl.base, bl.eave),
            };
            if base + o.sill >= eave - 0.15 {
                return None;
            }
            let r = render_kit::plane::open_ring(rings.get(o.ring)?);
            if o.edge >= r.len() {
                return None;
            }
            let (a, c) = (r[o.edge], r[(o.edge + 1) % r.len()]);
            let l = (c[0] - a[0]).hypot(c[1] - a[1]);
            if l <= 0.0 {
                return None;
            }
            Some(([a[0] + (c[0] - a[0]) * (o.along / l), a[1] + (c[1] - a[1]) * (o.along / l)], base + o.sill))
        })
        .collect();
    let mut best_sign: BTreeMap<String, (usize, f64)> = BTreeMap::new();
    let mut seen_elements: BTreeSet<(String, [i64; 3], [i64; 2], [i64; 3])> = BTreeSet::new();
    for (ei, e) in bl.elements.iter().enumerate() {
        if e.kind != "sign" {
            continue;
        }
        let key = e.text.trim().to_ascii_lowercase();
        if key.is_empty() {
            continue;
        }
        let wall_dist = bl.rings.iter().flat_map(|r| (0..r.len()).map(|i| render_kit::plane::seg_dist(e.p, r[i], r[(i + 1) % r.len()]))).fold(f64::INFINITY, f64::min);
        if wall_dist > 1.25 {
            continue;
        }
        let eave_h = under.and_then(|u| u.eave_at(e.p)).unwrap_or(bl.eave - bl.base);
        if e.z + 0.15 >= eave_h {
            continue;
        }
        let d_door = door_spots
            .iter()
            .map(|(dp, _)| (dp[0] - e.p[0]).hypot(dp[1] - e.p[1]))
            .fold(f64::INFINITY, f64::min);
        match best_sign.get(&key) {
            Some(&(_, best_d)) if d_door >= best_d => {}
            _ => {
                best_sign.insert(key, (ei, d_door));
            }
        }
    }
    let has_named_fascia = bl
        .elements
        .iter()
        .any(|e| e.kind == "sign" && e.attrs.get("form").is_some_and(|f| f == "fascia") && !e.text.trim().is_empty());
    let op_spans: Vec<([f64; 2], [f64; 2], f64, f64)> = bl
        .openings
        .iter()
        .filter(|o| matches!(o.kind.as_str(), "door" | "shopfront" | "window" | "open"))
        .filter_map(|o| {
            let (rings, base, eave) = match o.part {
                Some(k) => bl.parts.get(k).map(|p| (&p.rings, p.base, p.eave))?,
                None => (&bl.rings, bl.base, bl.eave),
            };
            let max_top = eave - 0.15;
            if base + o.sill >= max_top {
                return None;
            }
            let r = render_kit::plane::open_ring(rings.get(o.ring)?);
            if o.edge >= r.len() {
                return None;
            }
            let (a, c) = (r[o.edge], r[(o.edge + 1) % r.len()]);
            let l = (c[0] - a[0]).hypot(c[1] - a[1]);
            if l <= 1e-4 {
                return None;
            }
            let ax = [(c[0] - a[0]) / l, (c[1] - a[1]) / l];
            let p = [a[0] + ax[0] * o.along, a[1] + ax[1] * o.along];
            let top = (base + o.sill + o.height).min(max_top) - bl.base;
            Some((p, ax, o.width * 0.5, top))
        })
        .collect();
    for (ei, e) in bl.elements.iter().enumerate() {
        if has_glb_arch(&e.kind) {
            continue;
        }
        if e.kind == "sign" {
            let is_fascia = e.attrs.get("form").is_some_and(|form| form == "fascia");
            let key = e.text.trim().to_ascii_lowercase();
            if is_fascia && key.is_empty() && has_named_fascia {
                continue;
            }
            if !key.is_empty() && best_sign.get(&key).is_some_and(|&(best_i, _)| best_i != ei) {
                continue;
            }
        }
        if e.kind == "steps" && !door_spots.iter().any(|(dp, dz)| (dp[0] - e.p[0]).hypot(dp[1] - e.p[1]) <= 0.65 && (*dz - (e.z + e.size[2])).abs() <= 0.45) {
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
        let mut pos = e.p;
        let mut z = e.z;
        let mut size = e.size;
        let dir_len = e.dir[0].hypot(e.dir[1]);
        let out_dir = if dir_len > 1e-6 { [e.dir[0] / dir_len, e.dir[1] / dir_len] } else { [0.0, 1.0] };
        if e.kind == "gutter" && !bl.rings.is_empty() && size[0] > 0.2 {
            let tan = [-out_dir[1], out_dir[0]];
            let mut s0 = -size[0] * 0.5;
            let mut s1 = size[0] * 0.5;
            let probe = |s: f64| [pos[0] + tan[0] * s - out_dir[0] * 0.35, pos[1] + tan[1] * s - out_dir[1] * 0.35];
            while s0 < s1 - 0.15 && !inside(&bl.rings, probe(s0)) {
                s0 += 0.15;
            }
            while s1 > s0 + 0.15 && !inside(&bl.rings, probe(s1)) {
                s1 -= 0.15;
            }
            let clipped = s1 - s0;
            if clipped < 0.35 {
                continue;
            }
            let shift = 0.5 * (s0 + s1);
            pos = [pos[0] + tan[0] * shift, pos[1] + tan[1] * shift];
            size[0] = clipped;
        }
        if matches!(e.kind.as_str(), "rafter_tail" | "bracket" | "viga" | "balcony" | "awning" | "canopy" | "blade_sign" | "sign" | "gutter") {
            let near_wall = |p, limit| {
                bl.rings.iter().any(|r| (0..r.len()).any(|i| render_kit::plane::seg_dist(p, r[i], r[(i + 1) % r.len()]) <= limit))
            };
            if !near_wall(pos, 1.25) {
                continue;
            }
            if e.kind == "sign" && e.attrs.get("form").is_some_and(|form| form == "fascia")
                && [-0.5, -0.25, 0.25, 0.5].iter().any(|s| {
                    let offset = size[0] * s;
                    !near_wall([pos[0] - out_dir[1] * offset, pos[1] + out_dir[0] * offset], 0.25)
                })
            {
                continue;
            }
        }
        if matches!(e.kind.as_str(), "rafter_tail" | "bracket" | "viga") {
            let eave_h = under.and_then(|u| u.eave_at(pos)).unwrap_or(bl.eave - bl.base);
            if z > eave_h + 0.15 || eave_h - z > 1.5 {
                continue;
            }
            if z + size[2] > eave_h {
                z = (eave_h - size[2]).max(0.0);
            }
        } else if matches!(e.kind.as_str(), "balcony" | "awning" | "canopy" | "blade_sign" | "sign") {
            let eave_h = under.and_then(|u| u.eave_at(pos)).unwrap_or(bl.eave - bl.base);
            if z + 0.15 >= eave_h {
                continue;
            }
            if e.kind == "sign" && e.attrs.get("form").is_some_and(|form| form == "fascia") {
                let tan = [-out_dir[1], out_dir[0]];
                let mut max_op_top: Option<f64> = None;
                for &(op, oax, ohw, otop) in &op_spans {
                    let dx = op[0] - pos[0];
                    let dy = op[1] - pos[1];
                    let perp_d = (dx * out_dir[0] + dy * out_dir[1]).abs();
                    let align = (oax[0] * tan[0] + oax[1] * tan[1]).abs();
                    if perp_d > 0.65 || align < 0.7 {
                        continue;
                    }
                    let along_d = (dx * tan[0] + dy * tan[1]).abs();
                    if along_d <= size[0] * 0.5 + ohw + 0.15 && otop > z {
                        max_op_top = Some(max_op_top.map_or(otop, |m| m.max(otop)));
                    }
                }
                if let Some(op_top) = max_op_top {
                    let lifted = op_top + 0.04;
                    if lifted + size[2] > eave_h + 0.02 {
                        continue;
                    }
                    z = lifted;
                }
            }
        }
        if let Some(u) = under {
            if e.kind == "gutter" {
                let tan = [-out_dir[1], out_dir[0]];
                let half = size[0] * 0.45;
                let pa = [pos[0] - tan[0] * half, pos[1] - tan[1] * half];
                let pb = [pos[0] + tan[0] * half, pos[1] + tan[1] * half];
                if let (Some(rz), Some(ra), Some(rb)) = (u.eave_at(pos), u.eave_at(pa), u.eave_at(pb)) {
                    let lo = ra.min(rb);
                    if (ra - rb).abs() > 0.30 || (rz - lo).abs() > 0.25 {
                        continue;
                    }
                    let target = (rz - d.roofs.thickness * 0.55 - size[2] * 0.5).max(0.0);
                    if (target - z).abs() > 1.2 {
                        continue;
                    }
                    z = target;
                }
            } else if e.kind == "downpipe" {
                if let Some(rz) = u.eave_at(pos) {
                    let top = rz - d.roofs.thickness * 0.45;
                    if z + size[2] > top {
                        size[2] = (top - z).max(0.5);
                    }
                }
            }
        }
        if z <= 0.05 || e.kind == "steps" {
            if let (Some(g), Some(bg)) = (b.ground(), bl.ground) {
                let drop = kit.footprint_drop(g, &kind, pos, e.dir, size, false, bg + z);
                if drop > 0.0 {
                    nums.insert("drop".into(), drop);
                }
            }
        }
        let q = |v: f64| (v * 100.0).round() as i64;
        let qd = |v: f64| (v * 1000.0).round() as i64;
        if !seen_elements.insert((
            kind.clone(),
            [q(pos[0]), q(pos[1]), q(z)],
            [qd(out_dir[0]), qd(out_dir[1])],
            [q(size[0]), q(size[1]), q(size[2])],
        )) {
            continue;
        }
        let colour = match e.colour.as_slice() {
            [r, g, bb] => Some([*r, *g, *bb]),
            _ => None,
        };
        let t = Thing { p: pos, out: e.dir, z, size, nums, attrs: &e.attrs, colour, text: &e.text };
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
    fn skips_arch_glb_kinds_without_blocking_signs_and_gutters() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        for k in ["chimney", "condenser", "solar_panel", "awning", "balcony", "dormer", "bay_window", "doormat", "letterbox"] {
            assert!(has_glb_arch(k), "{k} should be skipped for GLB instancing");
        }
        assert!(!has_glb_arch("gutter"));
        assert!(!has_glb_arch("downpipe"));
        assert!(!has_glb_arch("shop_sign"));
    }
}
