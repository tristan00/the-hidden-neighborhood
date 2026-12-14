//! Shrubs: each body of low woody vegetation a prism as high as measured, in the palette's shrub
//! colour, draped on the ground.

use map::schema::Map;
use render_kit::plane::polygons;
use render_kit::{Builder, Paint, Rgb};

pub fn draw(b: &mut Builder, map: &Map, colour: Rgb) {
    let paint = Paint::new("foliage", colour);
    for s in &map.shrubs {
        for poly in polygons(&s.rings) {
            b.prism(&poly, 0.0, s.height, &paint);
        }
    }
}
