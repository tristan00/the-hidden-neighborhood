use anyhow::{anyhow, Result};
use map::schema::{Map, Prop};
use render_kit::parts::{Kit, Thing};
use render_kit::Builder;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

fn glb_prop_kinds() -> &'static BTreeSet<String> {
    static SET: OnceLock<BTreeSet<String>> = OnceLock::new();
    SET.get_or_init(|| {
        let mut out = BTreeSet::new();
        let root = map::defs::root();
        for sub in ["assets/models/props", "assets/models/flora", "assets/models/arch", "assets/models/vehicles"] {
            let dir = root.join(sub);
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
        }
        out
    })
}

fn glb_prop_alias(kind: &str) -> &str {
    match kind {
        "fallen_log" => "log",
        "boulder" => "rock_pile",
        "flower" => "flower_clump",
        "chicken_coop" => "coop",
        "flower_pot" | "planter_pot" => "pot",
        "waste_basket" => "trash_can",
        "waste_disposal" => "dumpster",
        "surveillance" | "camera" => "cctv",
        "grill" | "barbecue" => "bbq",
        "play_structure" | "play_equipment" | "play_roundabout" => "play_set",
        "car" | "sedan" => "saloon",
        "truck" | "lorry" => "box",
        "bike" => "bicycle",
        _ => kind,
    }
}

pub fn has_glb_prop(kind: &str) -> bool {
    let set = glb_prop_kinds();
    let stripped = kind.strip_prefix("wall/").or_else(|| kind.strip_prefix("vehicles/")).unwrap_or(kind);
    let k = glb_prop_alias(stripped);
    if set.contains(k) {
        return true;
    }
    if let Some((base, _)) = k.split_once('/') {
        return set.contains(glb_prop_alias(base));
    }
    false
}

pub fn load() -> Result<&'static Kit> {
    Kit::shared(|| {
        let table = map::defs::load("render/parts").map_err(|e| format!("{e:#}"))?;
        let font = render_kit::text::Font::from_root(map::defs::root())?;
        Kit::new(table, font).map_err(|e| format!("defs/render/{e}"))
    })
    .map_err(|e| anyhow!(e))
}

fn key<'a>(kit: &Kit, p: &'a Prop) -> std::borrow::Cow<'a, str> {
    if !p.text.is_empty() {
        let typed = format!("{}/{}", p.kind, p.text);
        if kit.table.kind.contains_key(&typed) {
            return std::borrow::Cow::Owned(typed);
        }
    }
    if p.kind == "information" {
        return std::borrow::Cow::Borrowed("sign");
    }
    std::borrow::Cow::Borrowed(p.kind.as_str())
}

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

pub fn draw(b: &mut Builder, map: &Map, kit: &Kit, banks: Option<&map::ground::Ground>) -> Result<()> {
    use rayon::prelude::*;
    let ground = b.ground().cloned();
    let chunk_size = 1024usize;
    let batches: Vec<(Vec<render_kit::Piece>, BTreeMap<String, usize>)> = map
        .props
        .par_chunks(chunk_size)
        .map(|slice| -> Result<(Vec<render_kit::Piece>, BTreeMap<String, usize>)> {
            let mut local = Builder::new(ground.clone());
            let mut unknown = BTreeMap::<String, usize>::new();
            for p in slice {
                if has_glb_prop(&p.kind) {
                    continue;
                }
                let foot = banks.map(|g| g.at(p.p)).or_else(|| local.ground().map(|g| g.at(p.p)));
                local.stand(foot);
                let kind = key(kit, p);
                let out = [p.yaw.sin(), p.yaw.cos()];
                let (mut size, mut nums) = measures_parts(p.height, &p.attrs);
                if kind.as_ref() == "bridge_pier" {
                    let g = local.ground();
                    let base = |q: [f64; 2]| g.map_or(0.0, |gr| gr.at(q));
                    let deck_z = map.bridges.iter().filter(|br| br.line.len() >= 2 && br.deck.len() == br.line.len()).find_map(|br| {
                        let mut best = (f64::MAX, 0.0);
                        for (bi, s) in br.line.windows(2).enumerate() {
                            let (a, c) = (s[0], s[1]);
                            let d = [c[0] - a[0], c[1] - a[1]];
                            let l2 = d[0] * d[0] + d[1] * d[1];
                            let t = if l2 > 0.0 { (((p.p[0] - a[0]) * d[0] + (p.p[1] - a[1]) * d[1]) / l2).clamp(0.0, 1.0) } else { 0.0 };
                            let q = [a[0] + d[0] * t, a[1] + d[1] * t];
                            let dist = (p.p[0] - q[0]).hypot(p.p[1] - q[1]);
                            if dist < best.0 {
                                let (za, zb) = (base(a) + br.deck[bi], base(c) + br.deck[bi + 1]);
                                best = (dist, za + t * (zb - za));
                            }
                        }
                        (best.0 <= 8.0 || render_kit::plane::inside(&br.rings, p.p)).then_some(best.1)
                    });
                    if let Some(dz) = deck_z {
                        let clear = (dz - 0.8) - foot.unwrap_or(0.0);
                        if clear <= 0.25 {
                            continue;
                        }
                        size[2] = if size[2] > 0.0 { size[2].min(clear) } else { clear };
                    }
                }
                if let (Some(g), Some(z0)) = (local.ground(), foot) {
                    let drop = kit.footprint_drop(g, &kind, p.p, out, size, true, z0);
                    if drop > 0.0 {
                        nums.insert("drop".into(), drop);
                    }
                }
                let colour = p.attrs.get("colour").and_then(|c| map::colour::parse(c));
                let sign_text = if matches!(kind.as_ref(), "sign" | "one_way_sign" | "parking_sign") {
                    p.text.split('|').next().unwrap_or("")
                } else {
                    ""
                };
                let t = Thing { p: p.p, out, z: 0.0, size, nums, attrs: &p.attrs, colour, text: sign_text };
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

pub fn report(unknown: &BTreeMap<String, usize>, what: &str) {
    if !unknown.is_empty() {
        eprintln!("{what} with no row in defs/render/parts.toml, drawn as its unknown marker: {unknown:?}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parametric_props_and_signs_resolve() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        map::defs::init(&root);
        let kit = load().expect("parts.toml loads");
        for kind in ["bridge_pier", "sign", "one_way_sign", "speed_hump", "gutter", "downpipe", "wall/sign", "clock"] {
            let prop = Prop { kind: kind.into(), p: [0.0, 0.0], height: 0.0, yaw: 0.0, text: String::new(), attrs: BTreeMap::new(), source: String::new(), inferred: false, filled_by: String::new() };
            let resolved = key(kit, &prop);
            assert!(kit.table.kind.contains_key(resolved.as_ref()), "{kind} resolved to missing row {resolved}");
        }
        assert!(has_glb_prop("bench"));
        assert!(has_glb_prop("wheelie_bin"));
        assert!(has_glb_prop("fern"));
        assert!(has_glb_prop("condenser"));
        assert!(has_glb_prop("log"));
        assert!(has_glb_prop("fallen_log"));
        assert!(has_glb_prop("flower_clump"));
        assert!(has_glb_prop("bramble"));
        assert!(has_glb_prop("rock_pile"));
        assert!(has_glb_prop("play_equipment"));
        assert!(has_glb_prop("play_roundabout"));
        let info = Prop { kind: "information".into(), p: [0.0, 0.0], height: 2.0, yaw: 0.0, text: "MAP".into(), attrs: BTreeMap::new(), source: String::new(), inferred: false, filled_by: String::new() };
        assert_eq!(key(kit, &info).as_ref(), "sign");
        assert!(!has_glb_prop("bridge_pier"));
        assert!(!has_glb_prop("speed_hump"));
        assert!(!has_glb_prop("wall/sign"));
        for kind in [
            "car",
            "car/parked",
            "car/traffic",
            "saloon",
            "sedan",
            "hatchback",
            "suv",
            "pickup",
            "van",
            "box",
            "truck",
            "lorry",
            "bus",
            "tram",
            "bicycle",
            "bike",
            "vehicles/saloon",
        ] {
            assert!(has_glb_prop(kind), "{kind} should resolve as GLB vehicle prop");
        }
        let mut map = Map::default();
        for kind in ["car", "van", "suv", "bicycle"] {
            map.props.push(Prop {
                kind: kind.into(),
                p: [1.0, 2.0],
                height: 1.5,
                yaw: 0.4,
                text: String::new(),
                attrs: BTreeMap::from([("length".into(), "4.55".into()), ("width".into(), "1.84".into())]),
                source: "fill".into(),
                inferred: false,
                filled_by: "place".into(),
            });
        }
        let mut b = Builder::new(None);
        draw(&mut b, &map, kit, None).expect("draw succeeds");
        assert!(b.finish().is_empty(), "GLB vehicle props should not emit fallback kit pieces");
    }
}
