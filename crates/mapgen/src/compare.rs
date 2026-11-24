//! The proof pages: every generated yard from above next to the aerial photo of the same ground.
//!
//! For one map this writes `index.html` (self-contained apart from three images beside it):
//! the whole square as photo and as map, then one card per real residential lot with the photo crop
//! and the map crop at the same scale, the lot line drawn on both, and a list of what is in the yard
//! and where each thing came from (OSM, parcels, the photo, or the generator).

use crate::aerial::Aerial;
use crate::detect::{class_pixels, ClassMap, CLASS_PALETTE};
use crate::png;
use crate::SourcesReport;
use sim::map::{bbox, AreaKind, BuildingKind, MapData, PropKind, Source, Vec2, YardKind};
use std::fmt::Write as _;
use std::path::Path;

/// Display scale of the yard cards, pixels per metre.
const CARD_PX_PER_M: f64 = 7.0;
/// Margin round a lot in its card, metres.
const MARGIN_M: f64 = 4.0;

fn inside(p: Vec2, poly: &[Vec2]) -> bool {
    let mut c = false;
    let mut j = poly.len() - 1;
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[j]);
        if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
            c = !c;
        }
        j = i;
    }
    c
}

fn centroid(p: &[Vec2]) -> Vec2 {
    let n = p.len().max(1) as f32;
    Vec2::new(p.iter().map(|q| q.x).sum::<f32>() / n, p.iter().map(|q| q.y).sum::<f32>() / n)
}

fn kind_name(k: YardKind) -> &'static str {
    match k {
        YardKind::Pool => "pool",
        YardKind::HotTub => "hot tub",
        YardKind::Patio => "patio",
        YardKind::Driveway => "driveway",
        YardKind::Deck => "deck",
        YardKind::RaisedBed => "raised bed",
        YardKind::GardenBed => "garden bed",
        YardKind::Trampoline => "trampoline",
        YardKind::PlaySet => "play set",
        YardKind::Woodpile => "woodpile",
        YardKind::Car => "car",
        YardKind::Greenhouse => "greenhouse",
        YardKind::Porch => "porch",
        YardKind::Shrub => "shrub",
        YardKind::Bay => "bay",
    }
}

fn source_name(s: Source) -> &'static str {
    match s {
        Source::Osm => "OSM",
        Source::Parcels => "parcels",
        Source::Aerial => "photo",
        Source::Generated => "generated",
        Source::Lidar => "LiDAR",
        Source::Places => "places database",
    }
}

/// Write the comparison page for `m` into `dir`. `aerial_jpg` is the photo file as fetched.
pub fn write_page(
    dir: &Path,
    title: &str,
    blurb: &str,
    m: &MapData,
    rep: &SourcesReport,
    aerial: &Aerial,
    aerial_jpg: &[u8],
    classes: Option<&ClassMap>,
    fine: Option<(&Aerial, &[u8])>,
) -> std::io::Result<usize> {
    std::fs::create_dir_all(dir)?;
    std::fs::write(dir.join("aerial.jpg"), aerial_jpg)?;
    if let Some((_, jpg)) = fine {
        std::fs::write(dir.join("fine.jpg"), jpg)?;
    }
    let fine_shift = rep.real.fine_shift_m.unwrap_or((0.0, 0.0));
    std::fs::write(dir.join("map.png"), png::preview_png(m))?;
    if let Some(c) = classes {
        std::fs::write(dir.join("classes.png"), png::encode_png_with(c.w, c.h, &class_pixels(c), CLASS_PALETTE))?;
    }
    let size = m.width as f64;
    let shift = rep.real.aerial_shift_m;
    let r = &rep.real;
    let f = &rep.fill;
    let mut h = String::new();
    let _ = write!(
        h,
        r#"<!doctype html><html><head><meta charset="utf-8"><title>{title}: yards vs aerial photo</title>
<style>
body{{font:14px/1.4 system-ui,sans-serif;margin:24px;background:#16181a;color:#ddd}}
h1{{font-size:22px;margin:0 0 4px}} h2{{font-size:16px;margin:28px 0 8px}} .muted{{color:#999}}
.pair{{display:flex;gap:10px;flex-wrap:wrap}} .crop{{position:relative;background-repeat:no-repeat;image-rendering:auto;border:1px solid #333}}
.crop svg{{position:absolute;left:0;top:0}} .grid{{display:flex;flex-wrap:wrap;gap:18px}}
.card{{background:#202326;padding:8px;border-radius:6px}} .card p{{margin:6px 0 0;max-width:520px;font-size:12px}}
table{{border-collapse:collapse}} td,th{{padding:2px 10px 2px 0;text-align:left}} .key span{{display:inline-block;width:12px;height:12px;margin:0 4px 0 12px;vertical-align:-2px}}
</style></head><body>
<h1>{title}</h1><div class="muted">{blurb}</div>
<p>Left: NAIP aerial photo ({date}, {mpp:.2} m/px, shifted {sx:+.1} m east, {sy:+.1} m north onto the OSM footprints).
Right: the generated map, same ground, same scale. Yellow lines are the real lot lines from the parcel service.</p>
<table><tr><th>lots</th><td>{lots} ({res} homes)</td><th>storeys from assessor</th><td>{st}</td></tr>
<tr><th>from the photo</th><td colspan=3>{pools} pools, {tubs} hot tubs, {patios} patios, {drives} driveways, {decks} decks, {rb} raised beds, {gb} garden beds, {tr} trampolines, {sheds} sheds/garages, {trees} trees</td></tr>
<tr><th>from OSM</th><td colspan=3>{ofen} fences/walls/hedges, {otree} trees, {opool} pools, {obld} buildings</td></tr>
<tr><th>generated</th><td colspan=3>{lf} fence runs on lot lines ({hedges} hedge sections), {bins} bins, {comp} compost heaps, {wood} woodpiles, {drains} drains, {lamps} street lights</td></tr>
<tr><th>from LiDAR</th><td colspan=3>{lroofs} roofs measured ({lshapes}), storeys for {lst} houses, {lth} tree heights, {lta} trees added, {lf2} fence lines ({lfm:.0} m), {lh} hedges on lot lines, {lporch} porches; cloud shifted {lsx:+.1} m east, {lsy:+.1} m north</td></tr>
<tr><th>15 cm photo</th><td colspan=3>{fine_line}</td></tr>
<tr><th>streets</th><td colspan=3>{sm} of {sr} roads measured (mean carriageway {wb:.1} m before, {wa:.1} m after), {sw} with a sidewalk, {sv} with a grass verge, {pl} parking lanes, {pc} parked cars (generated)</td></tr>
<tr><th>inside</th><td colspan=3>{ib} buildings with interiors: {il} levels ({bas} basements, {cra} crawlspaces, {att} attics), {ir} rooms, {ifu} pieces of furniture, {ist} food stashes; {ie} ways in from outside, {ih} hidden passages</td></tr></table>
<div class="key">key:<span style="background:#46cdeb"></span>pool<span style="background:#c4beb4"></span>patio<span style="background:#808086"></span>driveway<span style="background:#a07042"></span>deck<span style="background:#7a4622"></span>raised bed<span style="background:#5c4028"></span>garden bed<span style="background:#12121c"></span>trampoline<span style="background:#3a703c"></span>tree crown<span style="background:#ebebeb"></span>wood fence<span style="background:#afb4ba"></span>chain link<span style="background:#24782c"></span>hedge<span style="background:#968c82"></span>shed/garage</div>
"#,
        date = aerial.date,
        mpp = aerial.m_per_px(),
        sx = shift.0,
        sy = shift.1,
        lots = r.lots,
        res = r.residential_lots,
        st = r.storeys_applied,
        pools = r.pools,
        tubs = r.hot_tubs,
        patios = r.patios,
        drives = r.driveways,
        decks = r.decks,
        rb = r.raised_beds,
        gb = r.garden_beds,
        tr = r.trampolines,
        sheds = r.sheds,
        trees = r.trees,
        ofen = rep.build.fences,
        otree = rep.build.trees,
        opool = rep.build.pools,
        obld = rep.build.buildings,
        lf = f.lot_fences,
        hedges = f.hedges,
        bins = f.bins,
        comp = f.compost,
        wood = f.woodpiles,
        drains = f.drains,
        lamps = f.streetlights,
        lroofs = r.lidar_roofs,
        lshapes = r.lidar_shapes.iter().map(|(n, c)| format!("{c} {n}")).collect::<Vec<_>>().join(", "),
        lst = r.lidar_storeys,
        lth = r.lidar_tree_heights,
        lta = r.lidar_trees_added,
        lf2 = r.lidar_fences,
        lfm = r.lidar_fence_m,
        lh = r.lidar_hedges,
        lporch = rep.porches.measured,
        lsx = r.lidar_shift_m.0,
        lsy = r.lidar_shift_m.1,
        fine_line = if r.fine_date.is_empty() {
            "none here (MassGIS covers Massachusetts only)".to_string()
        } else {
            format!("{} ({} objects before merging): {} greenhouses, {} cars, {} play sets, {} woodpiles among the counts above", r.fine_date, r.fine_objects, r.greenhouses, r.cars, r.play_sets, r.woodpiles)
        },
        sm = rep.streets.measured,
        sr = rep.streets.roads,
        wb = rep.streets.width_before,
        wa = rep.streets.width_after,
        sw = rep.streets.with_walk,
        sv = rep.streets.with_verge,
        pl = rep.streets.parking_lanes,
        pc = rep.streets.cars,
        ib = rep.interior.buildings,
        il = rep.interior.levels,
        bas = rep.interior.basements,
        cra = rep.interior.crawlspaces,
        att = rep.interior.attics,
        ir = rep.interior.rooms,
        ifu = rep.interior.furniture,
        ist = rep.interior.stashes,
        ie = rep.interior.entries_total(),
        ih = rep.interior.hidden.iter().map(|h| h.1).sum::<usize>(),
    );
    if fine.is_some() {
        let _ = write!(h, r#"<p>Each yard below shows three pictures: the summer NAIP photo, the leaf-off 15 cm MassGIS photo (shifted {:+.1} m east, {:+.1} m north), and the generated map.</p>"#, fine_shift.0, fine_shift.1);
    }
    // The whole square.
    let full = 560.0 / size;
    let _ = write!(h, r#"<h2>The whole square ({size:.0} m)</h2><div class="pair">{}{}</div>"#, crop(m, size, (0.0, 0.0, size, size), full, "aerial.jpg", shift, true, None), crop(m, size, (0.0, 0.0, size, size), full, "map.png", (0.0, 0.0), false, None));
    if classes.is_some() {
        let _ = write!(h, r#"<p class="muted">Pixel classes the detection saw: <a href="classes.png" style="color:#9cf">classes.png</a> (cyan pool, light green lawn, dark green canopy, white paving, brown soil/timber, magenta dark objects).</p>"#);
    }
    // One card per residential lot with a yard.
    let mut cards = 0;
    let _ = write!(h, "<h2>Every yard</h2><div class=\"grid\">");
    for (li, lot) in m.lots.iter().enumerate() {
        if !lot.residential || !m.areas.iter().any(|a| a.kind == AreaKind::Yard && a.polygon == lot.outline) {
            continue;
        }
        let (lo, hi) = bbox(&lot.outline);
        let b = ((lo.x as f64 - MARGIN_M).max(0.0), (lo.y as f64 - MARGIN_M).max(0.0), (hi.x as f64 + MARGIN_M).min(size), (hi.y as f64 + MARGIN_M).min(size));
        let scale = CARD_PX_PER_M.min(520.0 / (b.2 - b.0).max(b.3 - b.1));
        let mut things: Vec<String> = Vec::new();
        for y in m.yard_objects.iter().filter(|y| inside(centroid(&y.outline), &lot.outline)) {
            let a = sim::map::signed_area(&y.outline).abs();
            things.push(format!("{} {a:.0} m² ({})", kind_name(y.kind), source_name(y.source)));
        }
        let outb = m.buildings.iter().filter(|b| matches!(b.kind, BuildingKind::Shed | BuildingKind::Garage) && inside(centroid(&b.footprint), &lot.outline)).count();
        if outb > 0 {
            things.push(format!("{outb} shed/garage"));
        }
        let trees = m.trees.iter().filter(|t| m.props.get(t.prop as usize).is_some_and(|p| inside(p.pos, &lot.outline))).count();
        if trees > 0 {
            things.push(format!("{trees} trees"));
        }
        let small = m.props.iter().filter(|p| matches!(p.kind, PropKind::Bin | PropKind::Compost) && inside(p.pos, &lot.outline)).count();
        if small > 0 {
            things.push(format!("{small} bins/compost (generated)"));
        }
        // The house: its roof (measured or generated), storeys, and what is inside it.
        let house = m.buildings.iter().enumerate().filter(|(_, b)| matches!(b.kind, BuildingKind::House | BuildingKind::Terrace | BuildingKind::Apartments) && inside(centroid(&b.footprint), &lot.outline)).max_by(|a, b| sim::map::signed_area(&a.1.footprint).abs().total_cmp(&sim::map::signed_area(&b.1.footprint).abs()));
        if let Some((bi, b)) = house {
            let roof = match (b.roof.shape, sim::map::pitched_roof(b)) {
                (_, Some(r)) => format!("{:?} roof, eave {:.1} m, ridge {:.1} m, {:.0} deg", r.form, b.height, r.ridge, r.pitch_deg()),
                _ => format!("flat roof at {:.1} m", b.height),
            };
            let src = if b.roof.source == sim::map::Source::Lidar { "LiDAR" } else { "generated" };
            let mut s = format!("house: {roof} ({src}), {} storeys", b.storey_count());
            if let Some(it) = m.interior_of(bi) {
                let lv: Vec<String> = it.levels.iter().map(|l| format!("{:?}", l.kind).to_lowercase()).collect();
                let ways: Vec<&str> = it.entries().map(|(_, p)| p.kind.name()).collect();
                s.push_str(&format!("; inside: {}, {} rooms, {} ways in{}", lv.join(" + "), it.rooms.len(), ways.len(), if ways.is_empty() { String::new() } else { format!(" ({})", ways.join(", ")) }));
            }
            things.insert(0, s);
        }
        let area = sim::map::signed_area(&lot.outline).abs();
        let storeys = if lot.storeys > 0.0 { format!(", {} storeys", lot.storeys) } else { String::new() };
        let year = if lot.year_built > 0 { format!(", built {}", lot.year_built) } else { String::new() };
        let _ = write!(
            h,
            r#"<div class="card"><div class="pair">{}{}{}</div><p><b>lot {li}</b>: {area:.0} m²{storeys}{year}. {}</p></div>"#,
            crop(m, size, b, scale, "aerial.jpg", shift, true, Some(&lot.outline)),
            if fine.is_some() { crop(m, size, b, scale, "fine.jpg", fine_shift, true, Some(&lot.outline)) } else { String::new() },
            crop(m, size, b, scale, "map.png", (0.0, 0.0), false, Some(&lot.outline)),
            if things.is_empty() { "Nothing found in the yard.".to_string() } else { things.join(", ") }
        );
        cards += 1;
    }
    let _ = write!(h, "</div><p class=\"muted\">{}</p></body></html>", m.attribution);
    std::fs::write(dir.join("index.html"), h)?;
    Ok(cards)
}

/// One cropped view: `img` (covering the whole square) shown for the box (x0, y0, x1, y1) in map metres.
#[allow(clippy::too_many_arguments)]
fn crop(m: &MapData, size: f64, (x0, y0, x1, y1): (f64, f64, f64, f64), scale: f64, img: &str, shift: (f64, f64), photo: bool, lot: Option<&[Vec2]>) -> String {
    let (w, h) = ((x1 - x0) * scale, (y1 - y0) * scale);
    let bx = -(x0 * scale) + if photo { shift.0 * scale } else { 0.0 };
    let by = -((size - y1) * scale) - if photo { shift.1 * scale } else { 0.0 };
    let full = size * scale;
    let mut svg = String::new();
    if let Some(l) = lot {
        let pts: Vec<String> = l.iter().map(|p| format!("{:.1},{:.1}", (p.x as f64 - x0) * scale, (y1 - p.y as f64) * scale)).collect();
        svg = format!(
            r##"<svg width="{w:.0}" height="{h:.0}"><polygon points="{}" fill="none" stroke="#fae85a" stroke-width="1.5" stroke-dasharray="{}"/></svg>"##,
            pts.join(" "),
            if photo { "5,3" } else { "none" }
        );
    }
    let _ = m;
    format!(r#"<div class="crop" style="width:{w:.0}px;height:{h:.0}px;background-image:url({img});background-size:{full:.0}px {full:.0}px;background-position:{bx:.1}px {by:.1}px">{svg}</div>"#)
}
