//! Props, by kind (defs/render/props.toml): a pole, a box, a sign (a pole with a plate on top
//! across the way it faces) or a lamp (a pole with an arm over the way it faces and a head at its
//! end); a kind not listed takes the default. Each stands on the ground at its foot.

use anyhow::{ensure, Result};
use map::schema::Map;
use render_kit::{Builder, Paint, Rgb};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    /// a pole is a prism of this many sides
    sides: usize,
    kind: BTreeMap<String, Kind>,
}

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
struct Kind {
    shape: String,
    #[serde(default)]
    radius: f64,
    #[serde(default)]
    plate: [f64; 2],
    #[serde(default)]
    size: [f64; 2],
    /// a lamp's arm, from the pole toward the way it faces (m)
    #[serde(default)]
    arm: f64,
    colour: Rgb,
}

pub fn draw(b: &mut Builder, map: &Map) -> Result<()> {
    let d: Def = map::defs::load("render/props")?;
    ensure!(d.kind.contains_key("default"), "defs/render/props.toml: [kind] needs a default entry");
    for p in &map.props {
        b.stand(b.ground().map(|g| g.at(p.p)));
        let k = d.kind.get(&p.kind).unwrap_or(&d.kind["default"]);
        let paint = Paint::new("prop", k.colour);
        // yaw is the compass bearing the prop faces (toward the carriageway); plates lie across it
        let face = [p.yaw.sin(), p.yaw.cos()];
        let ax = [face[1], -face[0]];
        match k.shape.as_str() {
            "box" => b.boxy(p.p, ax, k.size[0], k.size[1], 0.0, p.height, &paint),
            "sign" => {
                b.cylinder(p.p, k.radius, 0.0, p.height, d.sides, &paint);
                b.boxy(p.p, ax, k.plate[0], k.radius, p.height - k.plate[1], p.height, &paint);
            }
            "lamp" => {
                b.cylinder(p.p, k.radius, 0.0, p.height, d.sides, &paint);
                let end = [p.p[0] + face[0] * k.arm, p.p[1] + face[1] * k.arm];
                b.bar(p.p, end, k.radius, p.height - k.radius * 2.0, p.height, &paint);
                let head = [p.p[0] + face[0] * (k.arm - k.size[0] / 2.0), p.p[1] + face[1] * (k.arm - k.size[0] / 2.0)];
                b.boxy(head, face, k.size[0], k.size[1], p.height - k.plate[1], p.height, &paint);
            }
            _ => b.cylinder(p.p, k.radius, 0.0, p.height, d.sides, &paint),
        }
    }
    b.stand(None);
    Ok(())
}
