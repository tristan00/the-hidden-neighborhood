use anyhow::Result;
use map::schema::Map;
use render_kit::plane::dir;
use render_kit::{Builder, Paint, P3};

pub fn draw(b: &mut Builder, map: &Map, banks: Option<&map::ground::Ground>) -> Result<()> {
    let d = map::wire::load_def()?;
    b.stand(None);
    for w in &map.wires {
        let (kind_key, radius, sag_base, colour, strands_vec) = map::wire::span_params(&d, &w.kind);
        let paint = Paint::new("wire", colour);
        let is_drop = kind_key == "service_drop";
        let (end_min, mid_min) = map::wire::clearance_limits(kind_key);
        let ground = b.ground().cloned();
        let height = |p| banks.map_or_else(|| ground.as_ref().map_or(0.0, |g| g.at(p)), |g| g.at(p));
        for (idx, s) in w.line.windows(2).enumerate() {
            let Some((u, l)) = dir(s[0], s[1]) else { continue };
            let perp = [-u[1], u[0]];
            let (ha, hb) = map::wire::span_heights(w, idx, is_drop);
            let ga = height(s[0]);
            let gb = height(s[1]);
            for &[lat, dz, r_mul, sag_mul] in &strands_vec {
                let (a0, a1, za, zb) = map::wire::strand_endpoints(s[0], s[1], perp, lat, dz, ha, hb, ga, gb, end_min);
                let at = |k: usize| -> P3 {
                    let t = k as f64 / d.pieces as f64;
                    map::wire::strand_point(a0, a1, za, zb, l, sag_base, sag_mul, mid_min, t, height)
                };
                for k in 0..d.pieces {
                    b.tube(at(k), at(k + 1), radius * r_mul, d.sides, &paint);
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wires_def_loads_kinds_and_sloping_heights() {
        map::defs::init(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let d = map::wire::load_def().expect("wires.toml loads");
        assert!(d.kind.contains_key("power"));
        assert!(d.kind.contains_key("telecom"));
        assert!(d.kind.contains_key("service_drop"));
        assert!(d.kind.contains_key("contact"));
        assert_eq!(d.kind["contact"].strands.len(), 2);
        let mut m = Map::default();
        m.wires.push(map::schema::Wire {
            kind: "service_drop".into(),
            line: vec![[0.0, 0.0], [10.0, 0.0]],
            height: 7.5,
            heights: vec![8.0, 3.6],
            ..Default::default()
        });
        m.wires.push(map::schema::Wire {
            kind: "contact".into(),
            line: vec![[0.0, 5.0], [20.0, 5.0]],
            height: 5.4,
            heights: vec![5.4, 5.4],
            ..Default::default()
        });
        let mut b = Builder::new(None);
        draw(&mut b, &m, None).expect("wires draw");
        let pieces = b.finish();
        assert!(!pieces.is_empty());
        let zs: Vec<f32> = pieces.iter().flat_map(|p| p.mesh.positions.iter().map(|v| v[2])).collect();
        assert!(zs.iter().any(|&z| z < 4.0) && zs.iter().any(|&z| z > 7.5));
    }
}
