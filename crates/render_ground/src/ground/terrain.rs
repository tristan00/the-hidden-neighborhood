use super::beyond;
use super::palette::Palette;
use anyhow::Result;
use map::schema::Map;
use render_kit::{Builder, Paint, Rgb};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Def {
    unstated: Rgb,
    outside: Rgb,
    outside_reach: f64,
    outside_drop: f64,
    beyond: beyond::Def,
}

fn beyond_colour(map: &Map, pal: &Palette, fallback: Rgb) -> Rgb {
    const NATURAL: &[&str] = &["grass", "lawn", "vegetation", "long_grass", "scrub", "forest_floor", "wetland", "allotment", "bare", "sand", "rock", "clay", "gravel"];
    let (mut wr, mut wg, mut wb, mut wsum) = (0.0, 0.0, 0.0, 0.0);
    for s in &map.surfaces {
        if !NATURAL.contains(&s.kind.as_str()) {
            continue;
        }
        let Some(&c) = pal.surface.get(&s.kind) else { continue };
        let Some(ring) = s.rings.first() else { continue };
        if ring.len() < 3 {
            continue;
        }
        let area = render_kit::plane::signed_area(render_kit::plane::open_ring(ring)).abs();
        if area <= 0.0 {
            continue;
        }
        wr += c[0] as f64 * area;
        wg += c[1] as f64 * area;
        wb += c[2] as f64 * area;
        wsum += area;
    }
    if wsum <= 0.0 {
        return fallback;
    }
    let blend = 0.72;
    let mix = |mean: f64, fb: u8| (mean * blend + fb as f64 * (1.0 - blend)).clamp(0.0, 255.0).round() as u8;
    [mix(wr / wsum, fallback[0]), mix(wg / wsum, fallback[1]), mix(wb / wsum, fallback[2])]
}

pub fn draw(b: &mut Builder, map: &Map, pal: &Palette) -> Result<()> {
    let d: Def = map::defs::load("render/terrain")?;
    let half = map.meta.half_size;
    let outside = super::surface::soil_earth_colour(beyond_colour(map, pal, d.outside), map, 0.25);
    let unstated = super::surface::soil_earth_colour(d.unstated, map, 0.22);
    b.stand(None);
    b.ground_square(half, &Paint::new("ground", unstated));
    b.stand(Some(0.0));
    let back = map.backdrop.as_ref();
    let covered = back.and_then(|k| beyond::draw(b, map, k, pal, &d.beyond, outside, half, d.outside_drop)).unwrap_or(half);
    if back.is_some_and(|k| k.horizon.is_some()) {
        b.stand(None);
        return Ok(());
    }
    let o = d.outside_reach.max(covered);
    b.stand(b.ground().map(|g| g.lowest()));
    let ring = [[-o, -o], [o, -o], [o, o], [-o, o]];
    let inner = [[-covered, -covered], [covered, -covered], [covered, covered], [-covered, covered]];
    let paint = Paint::new("ground", outside);
    for k in 0..4 {
        let (a, c) = (ring[k], ring[(k + 1) % 4]);
        let (e, f) = (inner[(k + 1) % 4], inner[k]);
        b.quad([a[0], a[1], -d.outside_drop], [c[0], c[1], -d.outside_drop], [e[0], e[1], -d.outside_drop], [f[0], f[1], -d.outside_drop], &paint);
    }
    b.stand(None);
    Ok(())
}

pub fn backdrop_ground(map: &Map) -> Result<Option<beyond::BackdropGround<'_>>> {
    let Some(back) = &map.backdrop else { return Ok(None) };
    let d: Def = map::defs::load("render/terrain")?;
    let base = map.terrain.as_ref().and_then(|t| t.z.iter().copied().reduce(f32::min)).unwrap_or(0.0) as f64 - d.outside_drop;
    Ok(Some(beyond::BackdropGround {
        back,
        inner: if back.terrain.is_some() { back.reach } else { map.meta.half_size },
        base,
        drop: d.outside_drop,
        def: d.beyond,
        water: beyond::BorderWater::from_map(map, &|p| map.terrain.as_ref().map_or(base, |g| g.at(p)), map.meta.half_size),
    }))
}
