//! Ground surfaces, each kind in its layer and its palette colour (the background's where the
//! palette has none); a raised surface (a sidewalk behind a curb) shows its edge down to the ground.

use crate::layers::Layers;
use crate::palette::Palette;
use map::schema::Map;
use render_kit::plane::{open_ring, polygons};
use render_kit::{Builder, Paint};

pub fn draw(b: &mut Builder, map: &Map, pal: &Palette, lay: &Layers) {
    for s in &map.surfaces {
        let paint = Paint::new("ground", *pal.surface.get(&s.kind).unwrap_or(&pal.background));
        let z = lay.of(&s.kind);
        for poly in polygons(&s.rings) {
            b.cap(&poly, &|_| z + s.lift, &paint);
            if s.lift > 0.0 {
                for ring in &poly {
                    b.walls(open_ring(ring), 0.0, &|_| z + s.lift, &paint);
                }
            }
        }
    }
}
