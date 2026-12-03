use super::{Interior, MapData, PropKind, Vec2};
use crate::core::SimError;

fn fin(v: f32) -> bool { v.is_finite() }
fn pos(v: f32) -> bool { v.is_finite() && v > 0.0 }
fn nonneg(v: f32) -> bool { v.is_finite() && v >= 0.0 }
fn fin2(p: &Vec2) -> bool { p.x.is_finite() && p.y.is_finite() }
fn req(ok: bool, msg: impl FnOnce() -> String) -> Result<(), SimError> {
    if ok { Ok(()) } else { Err(SimError::InvalidMap(msg())) }
}

impl MapData {
    pub fn validate(&self) -> Result<(), SimError> {
        req(pos(self.width) && pos(self.height), || format!("bad size {}x{}", self.width, self.height))?;
        req(self.terrain.as_ref().is_none_or(|t| t.valid()), || "invalid terrain grid".into())?;
        let ok_pt = |p: &Vec2| fin2(p) && self.in_bounds(*p);
        let ok_poly = |pts: &[Vec2]| pts.len() >= 3 && pts.iter().all(ok_pt);
        let ok_line = |pts: &[Vec2]| pts.len() >= 2 && pts.iter().all(ok_pt);
        for (i, b) in self.buildings.iter().enumerate() {
            req(b.footprint.len() >= 3, || format!("building {i}: footprint needs >= 3 points"))?;
            req(b.footprint.iter().all(ok_pt) && b.holes.iter().all(|h| ok_poly(h)), || format!("building {i}: footprint point out of bounds or non-finite"))?;
            req(b.parts.iter().all(|p| ok_poly(&p.outline) && fin(p.base_m) && fin(p.top_m) && p.top_m > p.base_m), || format!("building {i}: invalid building part"))?;
            req(pos(b.height) && fin(b.base_m), || format!("building {i}: height must be positive"))?;
            req(b.roof_faces.iter().chain(&b.roof_completion).all(|f| f.vertices.len() >= 3 && f.vertices.iter().flatten().all(|v| fin(*v))), || format!("building {i}: invalid roof face"))?;
            req(nonneg(b.roof.rise_m) && fin2(&b.roof.ridge_dir), || format!("building {i}: bad roof"))?;
        }
        for (what, ways) in [("road", &self.roads), ("path", &self.paths), ("alley", &self.alleys), ("railway", &self.railways)] {
            for (i, w) in ways.iter().enumerate() {
                req(ok_line(&w.points), || format!("{what} {i}: needs >= 2 in-bounds points"))?;
                req(pos(w.width), || format!("{what} {i}: width must be positive"))?;
                req(w.edges.iter().flat_map(|e| [e.kerb_m, e.verge_m, e.walk_m]).chain([w.turn_start_m, w.turn_end_m]).all(nonneg), || format!("{what} {i}: verge, sidewalk, kerb and turning radius must be >= 0"))?;
            }
        }
        for (i, a) in self.areas.iter().enumerate() {
            req(a.holes.iter().chain([&a.polygon]).all(|r| ok_poly(r)), || format!("area {i}: needs >= 3 in-bounds points"))?;
        }
        for (i, f) in self.fences.iter().enumerate() {
            req(ok_line(&f.points), || format!("fence {i}: needs >= 2 in-bounds points"))?;
            req(pos(f.height), || format!("fence {i}: height must be positive"))?;
            req(f.base.is_none_or(|b| pos(b.height_m) && b.height_m < f.height), || format!("fence {i}: base height must be positive and below total height"))?;
            req(nonneg(f.top_width_cm) && nonneg(f.see_through_cm), || format!("fence {i}: top_width_cm must be >= 0"))?;
        }
        for (i, p) in self.props.iter().enumerate() {
            req(ok_pt(&p.pos), || format!("prop {i}: position out of bounds"))?;
        }
        for (i, t) in self.things.iter().enumerate() {
            req(ok_pt(&t.pos) && fin2(&t.facing) && pos(t.radius_m) && pos(t.height_m), || format!("thing {i}: invalid position, radius or height"))?;
        }
        for (i, f) in self.fixture_details.iter().enumerate() {
            req((f.prop as usize) < self.props.len() && f.height_m.is_none_or(pos), || format!("fixture {i}: invalid prop or height"))?;
        }
        for (i, o) in self.openings.iter().enumerate() {
            let f = self.fences.get(o.fence as usize).ok_or_else(|| SimError::InvalidMap(format!("opening {i}: fence {} does not exist", o.fence)))?;
            req(nonneg(o.s0) && fin(o.s1) && o.s0 < o.s1 && o.s1 <= f.length() + 1e-3, || format!("opening {i}: s0..s1 must lie inside its fence"))?;
            req(nonneg(o.bottom_cm) && fin(o.top_cm) && o.bottom_cm < o.top_cm, || format!("opening {i}: needs 0 <= bottom_cm < top_cm"))?;
            req(o.top_cm <= f.height * 100.0 + 1e-3, || format!("opening {i}: taller than its fence"))?;
        }
        for (i, d) in self.drainpipes.iter().enumerate() {
            req(ok_pt(&d.pos) && (d.building as usize) < self.buildings.len(), || format!("drainpipe {i}: position out of bounds or building missing"))?;
            req(pos(d.top_m) && pos(d.diameter_cm), || format!("drainpipe {i}: top_m and diameter_cm must be positive"))?;
        }
        for (i, t) in self.trees.iter().enumerate() {
            req(self.props.get(t.prop as usize).map(|p| p.kind) == Some(PropKind::Tree), || format!("tree {i}: prop {} is not a tree", t.prop))?;
            req([t.height_m, t.trunk_radius_m, t.crown_radius_m, t.lowest_branch_m].into_iter().all(pos) && t.lowest_branch_m < t.height_m, || format!("tree {i}: sizes must be positive and the lowest branch below the top"))?;
        }
        for (i, r) in self.roof_links.iter().enumerate() {
            let n = self.buildings.len() as u32;
            req(fin2(&r.from) && fin2(&r.to) && nonneg(r.gap_m) && fin(r.dz) && r.a < n && r.b < n, || format!("roof link {i}: bad buildings or non-finite numbers"))?;
        }
        for (i, l) in self.lots.iter().enumerate() {
            req(ok_poly(&l.outline) && nonneg(l.storeys), || format!("lot {i}: needs >= 3 in-bounds points and storeys >= 0"))?;
        }
        for (i, y) in self.yard_objects.iter().enumerate() {
            req(ok_poly(&y.outline) && nonneg(y.height_m), || format!("yard object {i}: needs >= 3 in-bounds points and height >= 0"))?;
        }
        let mut last: Option<u32> = None;
        for (k, it) in self.interiors.iter().enumerate() {
            req((it.building as usize) < self.buildings.len() && last.is_none_or(|l| l < it.building), || format!("interior {k}: building {} missing or out of order", it.building))?;
            last = Some(it.building);
            validate_interior(it).map_err(|m| SimError::InvalidMap(format!("interior {k} (building {}): {m}", it.building)))?;
        }
        for (k, st) in self.stores.iter().enumerate() {
            req((st.building as usize) < self.buildings.len() && (k == 0 || self.stores[k - 1].building <= st.building), || format!("store {k}: building {} missing or out of order", st.building))?;
            req(st.hours.days.iter().all(|&(o, c)| c == 0 || (c > o && c <= 2880)), || format!("store {k}: bad hours"))?;
        }
        for (i, ws) in self.wall_styles.iter().enumerate() {
            req((ws.wall as usize) < self.walls.len() && ws.height_m.is_none_or(pos), || format!("wall style {i}: wall {} does not exist or bad height", ws.wall))?;
        }
        for (i, w) in self.wires.iter().enumerate() {
            req(ok_line(&w.points) && pos(w.height_m), || format!("wire {i}: needs >= 2 in-bounds points and positive height"))?;
        }
        for (i, k) in self.kerbs.iter().enumerate() {
            req(ok_line(&k.points), || format!("kerb {i}: needs >= 2 in-bounds points"))?;
        }
        req(ok_pt(&self.spawn) && !self.is_blocked(self.spawn), || "spawn is out of bounds or inside a building/water".into())
    }
}

fn validate_interior(it: &Interior) -> Result<(), String> {
    if it.levels.is_empty() { return Err("no levels".into()); }
    for (i, l) in it.levels.iter().enumerate() {
        if !(fin(l.floor_z) && fin(l.ceiling_z) && l.ceiling_z > l.floor_z) { return Err(format!("level {i}: needs floor < ceiling")); }
        if i > 0 && it.levels[i - 1].ceiling_z > l.floor_z + 1e-3 { return Err(format!("level {i} overlaps the one below")); }
    }
    let nl = it.levels.len();
    if it.rooms.iter().any(|r| r.level as usize >= nl || r.outline.len() < 3 || !r.outline.iter().all(fin2)) { return Err("bad room".into()); }
    if it.walls.iter().any(|w| w.level as usize >= nl || !fin2(&w.a) || !fin2(&w.b)) { return Err("bad inner wall".into()); }
    for (i, p) in it.passages.iter().enumerate() {
        if !(fin2(&p.a) && fin2(&p.b) && fin(p.bottom_z) && fin(p.rise_m) && p.length() >= 1e-3 && [p.half_width_m, p.headroom_m, p.gap_w_cm, p.gap_h_cm].into_iter().all(pos)) {
            return Err(format!("passage {i}: needs a length, a width, headroom and an aperture"));
        }
    }
    if it.furniture.iter().any(|f| f.level as usize >= nl || !fin2(&f.centre) || !fin2(&f.along) || !(f.half.x > 0.0 && f.half.y > 0.0)) { return Err("bad furniture".into()); }
    if it.stashes.iter().any(|s| s.level as usize >= nl || !fin2(&s.pos) || !fin(s.z)) { return Err("bad stash".into()); }
    if it.windows.iter().any(|w| w.level as usize >= nl || !(w.top_z > w.sill_z)) { return Err("bad window".into()); }
    Ok(())
}
