//! What one barrier is, read from what says so: its source's own words (form and material
//! tables), its own lidar (height, thickness, foliage, see-through, a plinth) and the aerial
//! imagery (a hedge), fused per attribute.

use map::claims::matches;
use map::gx::{self, P};
use map::schema::BarrierBase;
use observe::world::World;
use super::def::{Def, Imagery, Measure, Profile};
use super::{Draft, Tally};

/// what a barrier's own lidar shows
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Seen {
    /// share of the samples standing
    seen: f64,
    /// median top over the ground (m)
    height: f64,
    /// median width across of the standing cells (m)
    thickness: f64,
    /// ground returns on the barrier's cells over those on open ground beside it (capped at 1)
    see_through: Option<f64>,
    /// share of the returns at fence height that split their pulse
    veg: Option<f64>,
    /// returns per profile band, summed over the barrier's cells
    profile: Vec<f64>,
}

/// the samples along a line: (point, unit left normal)
pub(super) fn samples(line: &[P], step: f64) -> Vec<(P, P)> {
    let len = gx::length(line);
    if len <= 0.0 {
        return vec![];
    }
    let k = (len / step).ceil().max(1.0) as usize;
    (0..k)
        .map(|i| {
            let (p, t) = gx::along(line, (i as f64 + 0.5) * len / k as f64);
            (p, gx::perp(t))
        })
        .collect()
}

/// a barrier's own lidar along its line; None where the raster or a band is missing
pub(super) fn measure(w: &World, d: &Measure, line: &[P]) -> Option<Seen> {
    let r = w.raster(&d.raster)?;
    let (hb, gb, mb, vb) = (r.band(&d.height_band)?, r.band(&d.ground_band)?, r.band(&d.mid_band)?, r.band(&d.veg_band)?);
    let pbs: Vec<usize> = d.profile.iter().map(|b| r.band(b)).collect::<Option<_>>()?;
    let pm = r.pixel_m();
    let k = (d.reach / pm).ceil() as i64;
    let kmax = (d.max_thickness / pm).ceil() as i64;
    let ks = (d.side / pm).round().max(1.0) as i64;
    let ss = samples(line, d.sample);
    let (mut seen, mut hs, mut ws) = (0usize, vec![], vec![]);
    let (mut g_line, mut g_side, mut veg_w, mut mid_w) = (0.0, 0.0, 0.0, 0.0);
    let mut prof = vec![0.0; pbs.len()];
    for &(p, n) in &ss {
        let at = |j: i64| gx::add(p, gx::mul(n, j as f64 * pm));
        let h = |j: i64| r.at(hb, at(j)).map(|v| v as f64);
        // standing at a barrier's height (taller is a crown or a roof over it)
        let stands = |j: i64| h(j).is_some_and(|v| v >= d.stand && v <= d.top);
        let open = |j: i64| h(j).is_some_and(|v| v < d.stand);
        // the barrier here: the tallest standing cell within reach of the line
        let Some((j0, top)) = (-k..=k).filter(|j| stands(*j)).filter_map(|j| h(j).map(|v| (j, v))).max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.abs().cmp(&a.0.abs()))) else { continue };
        seen += 1;
        hs.push(top);
        // its width: the run of standing cells through it
        let (mut a, mut b) = (j0, j0);
        while j0 - a < kmax && stands(a - 1) {
            a -= 1;
        }
        while b - j0 < kmax && stands(b + 1) {
            b += 1;
        }
        ws.push((b - a + 1) as f64 * pm);
        let cells = (b - a + 1) as f64;
        // ground let through: per cell on the barrier against per cell on open ground beside it
        let side: Vec<f64> = [a - ks, b + ks].iter().filter(|j| open(**j)).filter_map(|j| r.at(gb, at(*j))).map(|v| v as f64).collect();
        if !side.is_empty() {
            let gs = side.iter().sum::<f64>() / side.len() as f64;
            if gs > 0.0 {
                g_line += (a..=b).filter_map(|j| r.at(gb, at(j))).map(|v| v as f64).sum::<f64>() / cells;
                g_side += gs;
            }
        }
        for j in a..=b {
            let q = at(j);
            let m = r.at(mb, q).unwrap_or(0.0) as f64;
            // a survey that does not classify vegetation has no share here (NaN)
            if let Some(v) = r.at(vb, q).filter(|v| v.is_finite()) {
                mid_w += m;
                veg_w += m * v as f64;
            }
            for (i, pb) in pbs.iter().enumerate() {
                prof[i] += r.at(*pb, q).unwrap_or(0.0) as f64;
            }
        }
    }
    if ss.is_empty() {
        return None;
    }
    let med = |v: &mut Vec<f64>| {
        v.sort_by(|a, b| a.total_cmp(b));
        v.get(v.len() / 2).copied().unwrap_or(0.0)
    };
    Some(Seen {
        seen: seen as f64 / ss.len() as f64,
        height: med(&mut hs),
        thickness: med(&mut ws),
        see_through: (g_side > 0.0).then(|| (g_line / g_side).min(1.0)),
        veg: (mid_w > 0.0).then(|| veg_w / mid_w),
        profile: prof,
    })
}

impl Seen {
    /// the lidar sees the ground through it and it is thin: a fence of wire or mesh, whatever class
    /// the survey gave its returns (a leaf-off hedge lets the ground through too, but it is wide)
    fn open(&self, d: &Measure) -> bool {
        self.seen >= d.min_seen && self.see_through.is_some_and(|t| t >= d.open_min) && self.thickness <= d.open_thickness
    }

    /// what the lidar tells of the form: hedge (vegetation-class returns), open or solid (None when
    /// it did not see it or cannot tell)
    fn form(&self, d: &Measure) -> Option<&'static str> {
        if self.seen < d.min_seen {
            return None;
        }
        // thin and the ground seen through it: open, whatever class the survey gave its returns
        // (surveys class wire and chain-link fences as vegetation too)
        if self.open(d) {
            return Some("open");
        }
        if self.veg.is_some_and(|v| v >= d.veg_min) {
            return Some("hedge");
        }
        // between the two the lidar sees the barrier but cannot tell
        match self.see_through {
            Some(t) if t >= d.open_min => Some("open"),
            Some(t) if t <= d.solid_max => Some("solid"),
            _ => None,
        }
    }

    /// the top of a plinth: the densest profile band lies under the barrier's top by `plinth_gap`
    /// and the bands above it hold a sparse share of the returns (bars on a low wall)
    fn plinth(&self, d: &Measure) -> Option<f64> {
        if self.seen < d.min_seen || self.veg.is_some_and(|v| v >= d.veg_min) {
            return None;
        }
        let total: f64 = self.profile.iter().sum();
        if total <= 0.0 {
            return None;
        }
        let (k, _) = self.profile.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1))?;
        let top = *d.profile_edges.get(k + 1)?;
        let above = self.profile[k + 1..].iter().sum::<f64>() / total;
        (top <= d.plinth_max && self.height - top >= d.plinth_gap && above >= d.upper[0] && above <= d.upper[1]).then_some(top)
    }
}

/// the share of a line's samples on the given aerial cover classes; None without aerial cover
pub(super) fn green(w: &World, d: &Imagery, line: &[P], step: f64) -> Option<f64> {
    let cov = w.cover.as_ref()?;
    let ss = samples(line, step);
    // green that stands: lawn and turf beside a fence are green too; where no height was measured
    // the colour alone tells
    let stands = |p: P| cov.layer(&d.height_layer, p).is_none_or(|h| h as f64 >= d.min_height);
    let seen: Vec<bool> = ss.iter().filter_map(|(p, _)| Some((*p, cov.at(*p)?))).map(|(p, c)| d.classes.iter().any(|k| k == c) && stands(p)).collect();
    (!seen.is_empty()).then(|| seen.iter().filter(|x| **x).count() as f64 / seen.len() as f64)
}

/// lower-cased, every run of other characters made one "_"
pub(super) fn words_of(s: &str) -> String {
    let mut out = String::new();
    for ch in s.to_lowercase().chars() {
        if ch.is_alphanumeric() {
            out.push(ch);
        } else if !out.ends_with('_') {
            out.push('_');
        }
    }
    out
}

/// the first entry one of whose words occurs in the text
pub(super) fn word_match<'a>(text: &str, table: &'a [(String, Vec<String>)]) -> Option<&'a str> {
    let t = words_of(text);
    table.iter().find(|(_, ws)| ws.iter().any(|w| t.contains(&words_of(w)))).map(|(v, _)| v.as_str())
}

/// the first attribute (in order) whose text names an entry: (entry, attribute)
pub(super) fn stated<'a>(c: &map::claims::Claim, attrs: &[String], table: &'a [(String, Vec<String>)]) -> Option<(&'a str, String)> {
    attrs.iter().find_map(|a| c.s(a).and_then(|t| word_match(t, table)).map(|v| (v, a.clone())))
}

/// what the surface-height profile across a line shows (LOT49): at samples every `step` m, the
/// highest cell near the line stands between the ridge heights over the ground on either side; it
/// is narrow at half its height (a fence or wall) or green at its top and wider (a hedge). Some
/// ("fence_or_wall" | "hedge", median height) when that share of samples agree, Some(("none", 0))
/// when they do not, None without the raster
pub(super) fn profile(w: &World, d: &Profile, line: &[P]) -> Option<(&'static str, f64)> {
    let r = w.raster(&d.raster)?;
    let b = r.band(&d.band)?;
    let cov = w.cover.as_ref();
    let pm = r.pixel_m();
    let k = (d.across / pm).round() as i64;
    let kc = (d.core / pm).round() as i64;
    let ss = samples(line, d.step);
    if ss.is_empty() {
        return None;
    }
    let (mut fence, mut hedge) = (vec![], vec![]);
    for &(p, n) in &ss {
        let h: Vec<Option<f64>> = (-k..=k).map(|j| r.at(b, gx::add(p, gx::mul(n, j as f64 * pm))).map(|v| v as f64)).collect();
        if h.iter().any(|x| x.is_none()) {
            continue;
        }
        let h: Vec<f64> = h.into_iter().flatten().collect();
        let med = |v: &[f64]| {
            let mut v = v.to_vec();
            v.sort_by(|a, b| a.total_cmp(b));
            v[v.len() / 2]
        };
        let sc = d.side_cells.min(h.len() / 2).max(1);
        let ground = med(&h[..sc]).min(med(&h[h.len() - sc..]));
        let (jk, top) = (-kc..=kc).map(|j| (j, h[(j + k) as usize])).fold((0, f64::MIN), |m, x| if x.1 > m.1 { x } else { m });
        let rel = top - ground;
        if rel < d.ridge[0] || rel > d.ridge[1] {
            continue;
        }
        let width = h.iter().filter(|v| **v > ground + rel / 2.0).count() as f64 * pm;
        let green = cov.and_then(|c| c.at(gx::add(p, gx::mul(n, jk as f64 * pm)))).is_some_and(|c| d.green.iter().any(|g| g == c));
        if green && width >= d.hedge_width {
            hedge.push(rel);
        } else if !green && width <= d.narrow {
            fence.push(rel);
        }
    }
    let (fs, hs) = (fence.len() as f64 / ss.len() as f64, hedge.len() as f64 / ss.len() as f64);
    if fs.max(hs) < d.min_share {
        return Some(("none", 0.0));
    }
    let (kind, mut v) = if fs >= hs { ("fence_or_wall", fence) } else { ("hedge", hedge) };
    v.sort_by(|a, b| a.total_cmp(b));
    Some((kind, v[v.len() / 2]))
}

/// a barrier's kind, form, material, base and height, fused over what its source states, what its
/// own lidar shows and what the imagery shows
pub(super) fn attributes(w: &World, d: &Def, dr: &mut Draft, t: &mut Tally) {
    let line: Vec<P> = dr.b.line.iter().map(|q| P { x: q[0], y: q[1] }).collect();
    let seen = measure(w, &d.own_lidar, &line);
    let lf = seen.as_ref().and_then(|s| s.form(&d.own_lidar));
    let plinth = seen.as_ref().and_then(|s| s.plinth(&d.own_lidar));
    // the imagery speaks where the lidar did not see the barrier
    let (lsrc, isrc) = (d.own_lidar.raster.as_str(), "aerial_cover");
    // the imagery tells a hedge where the lidar does not classify vegetation or did not see the barrier
    let classed = seen.as_ref().is_some_and(|s| s.seen >= d.own_lidar.min_seen && s.veg.is_some());
    // nothing the lidar sees the ground through is a hedge
    let open = seen.as_ref().is_some_and(|s| s.open(&d.own_lidar));
    let img_hedge = !classed && !open && green(w, &d.imagery, &line, d.own_lidar.sample).is_some_and(|g| g >= d.imagery.hedge_min);
    let (lf, fsrc, fhow) = if img_hedge { (Some("hedge"), isrc, "imagery") } else { (lf, lsrc, "lidar") };
    // the surface profile across the line tells a hedge where the returns did not
    let (lf, fhow) = if lf.is_none() && !open && dr.prof.is_some_and(|p| p.0 == "hedge") { (Some("hedge"), "the lidar's surface profile") } else { (lf, fhow) };
    // a hedge a detector found (not a source's) that the lidar sees the ground through is a fence
    let found = d.fusion.tiers.first().is_some_and(|t0| d.fusion.tiers.get(dr.tier) != Some(t0));
    let b = &mut dr.b;
    if open && found && b.kind == "hedge" {
        b.kind = d.untyped.clone();
        b.form = d.unknown.clone();
        b.attr_src.remove("kind");
        b.attr_src.remove("form");
        t.conflicts.push(format!("hedge from {} near ({:.0}, {:.0}): the lidar sees the ground through it, a fence", b.source, b.line[0][0], b.line[0][1]));
    }
    let at = format!("({:.0}, {:.0})", b.line[0][0], b.line[0][1]);
    let untyped = b.kind == d.untyped;
    let walled = matches(Some(&b.kind), &d.wall_kinds);
    if b.form == d.unknown {
        let kf = d.kind_form.get(&b.kind).cloned();
        let ksrc = b.attr_src.get("kind").cloned().unwrap_or_default();
        match (kf, lf) {
            // the kind is the form (hedge, guard rail, ...), walls aside: a wall may carry railings
            (Some(f), _) if f != "wall" => {
                b.form = f;
                t.got(b, "form", &ksrc, "the kind");
            }
            (_, Some(lf)) if lf != "hedge" && plinth.is_some() && (untyped || walled || b.kind == "fence") => {
                b.form = "open".into();
                b.base = Some(BarrierBase { height: plinth.unwrap_or_default(), material: d.unknown.clone() });
                t.got(b, "form", lsrc, "lidar");
                t.got(b, "base", lsrc, "lidar");
                if untyped {
                    b.kind = "wall".into();
                    t.got(b, "kind", lsrc, "lidar");
                }
            }
            (_, Some("hedge")) if !untyped && b.kind != "hedge" => {
                t.conflicts.push(format!("{} from {} near {}: the {fhow} shows foliage along it", b.kind, b.source, at));
                if walled {
                    b.form = "wall".into();
                    t.got(b, "form", &ksrc, "the kind");
                }
            }
            // a wall is solid whatever the lidar lets through
            (Some(f), Some(_)) => {
                b.form = f;
                t.got(b, "form", &ksrc, "the kind");
            }
            (None, Some(lf)) => {
                b.form = lf.into();
                t.got(b, "form", fsrc, fhow);
            }
            (Some(f), None) => {
                b.form = f;
                t.got(b, "form", &ksrc, "the kind");
            }
            (None, None) => {}
        }
    }
    // the kind of an untyped barrier from its form
    if b.kind == d.untyped {
        if let Some(k) = d.form_kind.get(&b.form) {
            let src = b.attr_src.get("form").cloned().unwrap_or_default();
            b.kind = k.clone();
            t.got(b, "kind", &src, "the form");
        }
    }
    // a plinth a source states: its height from the lidar, else drawn at the def's height (inferred)
    if let Some(base) = b.base.as_mut().filter(|x| x.height.is_nan()) {
        match plinth {
            Some(h) => {
                base.height = h;
                t.got(b, "base_height", lsrc, "lidar");
            }
            None => {
                base.height = d.plinth_height;
                b.inferred = true;
                t.got(b, "base_height", "default", "the def (inferred)");
            }
        }
    }
    if b.material == d.unknown {
        if let Some(m) = d.form_material.get(&b.form) {
            b.material = m.clone();
            let src = b.attr_src.get("form").cloned().unwrap_or_default();
            t.got(b, "material", &src, "the form");
        }
    }
    if let Some(s) = seen.as_ref().filter(|s| s.seen >= d.own_lidar.min_seen) {
        b.thickness = Some(s.thickness);
        b.see_through = s.see_through;
        if dr.height.is_none() && s.height >= d.height_valid[0] && s.height <= d.height_valid[1] {
            dr.height = Some(s.height);
            t.got(b, "height", lsrc, "lidar");
        }
    }
    b.height = match dr.height {
        Some(h) => h,
        None => {
            b.inferred = true;
            let how = w.ledger.params.get(&format!("barrier.kind.{}.height", b.kind)).map_or("default", |p| p.how);
            let (src, said) = if how == "measured" { ("place_median", "the place's tagged median (inferred)") } else { ("default", "the def's default (inferred)") };
            t.got(b, "height", src, said);
            d.kind.get(&b.kind).map(|k| k.height).unwrap_or(f64::NAN)
        }
    };
    // a plinth as tall as the barrier is no plinth
    if b.base.as_ref().is_some_and(|x| x.height >= b.height) {
        b.base = None;
        b.attr_src.remove("base");
        b.attr_src.remove("base_height");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(v: &[(&str, &[&str])]) -> Vec<(String, Vec<String>)> {
        v.iter().map(|(k, ws)| (k.to_string(), ws.iter().map(|w| w.to_string()).collect())).collect()
    }

    #[test]
    fn words_in_free_text() {
        let t = table(&[("chain_link", &["chain_link", "mesh"]), ("railing", &["railing", "bars"]), ("rail", &["rail"]), ("wall", &["wall"])]);
        assert_eq!(word_match("CHAIN LINK FENCE", &t), Some("chain_link"));
        assert_eq!(word_match("metal_bars", &t), Some("railing"));
        assert_eq!(word_match("Split-Rail", &t), Some("rail"));
        assert_eq!(word_match("Retaining Wall", &t), Some("wall"));
        assert_eq!(word_match("wood", &t), None);
    }

    fn mdef() -> Measure {
        Measure {
            open_thickness: 1.0,
            raster: "lidar".into(),
            height_band: "height".into(),
            ground_band: "ground".into(),
            mid_band: "mid".into(),
            veg_band: "mid_multi".into(),
            profile: (0..7).map(|i| format!("prof{i}")).collect(),
            profile_edges: vec![0.25, 0.55, 0.85, 1.15, 1.45, 1.75, 2.05, 2.5],
            sample: 0.5,
            reach: 1.0,
            stand: 0.5,
            top: 3.0,
            min_seen: 0.5,
            side: 1.5,
            veg_min: 0.3,
            open_min: 0.8,
            solid_max: 0.35,
            plinth_gap: 0.5,
            plinth_max: 1.15,
            upper: [0.1, 0.5],
            max_thickness: 3.0,
        }
    }

    #[test]
    fn forms_from_lidar() {
        let d = mdef();
        let s = |veg: f64, st: f64, height: f64, profile: Vec<f64>| Seen { seen: 0.9, height, thickness: 0.5, see_through: Some(st), veg: Some(veg), profile };
        assert_eq!(s(0.6, 0.2, 1.5, vec![0.0; 7]).form(&d), Some("hedge"));
        // a chain-link fence the survey classed as vegetation: the ground shows through it
        assert_eq!(s(0.6, 0.93, 2.4, vec![0.0; 7]).form(&d), Some("open"));
        // a leaf-off hedge lets the ground through too, but it is wide
        assert_eq!(Seen { thickness: 3.0, ..s(0.6, 0.93, 2.4, vec![0.0; 7]) }.form(&d), Some("hedge"));
        assert_eq!(s(0.05, 0.9, 1.5, vec![0.0; 7]).form(&d), Some("open"));
        assert_eq!(s(0.05, 0.3, 1.8, vec![0.0; 7]).form(&d), Some("solid"));
        assert_eq!(s(0.05, 0.5, 1.8, vec![0.0; 7]).form(&d), None);
        // a plinth to 0.85 m under sparse bars to 1.6 m
        let p = s(0.05, 0.4, 1.6, vec![5.0, 60.0, 4.0, 4.0, 6.0, 1.0, 0.0]);
        assert_eq!(p.plinth(&d), Some(0.85));
        // a dense band high up is a fence's top under something, not a plinth
        assert_eq!(s(0.05, 0.4, 2.8, vec![2.0, 2.0, 3.0, 3.0, 5.0, 6.0, 40.0]).plinth(&d), None);
        // a solid fence: densest at its top, no plinth
        assert_eq!(s(0.05, 0.3, 1.8, vec![4.0, 4.0, 5.0, 5.0, 6.0, 40.0, 1.0]).plinth(&d), None);
        // a low wall alone: nothing stands on it
        assert_eq!(s(0.05, 0.3, 0.8, vec![5.0, 60.0, 0.0, 0.0, 0.0, 0.0, 0.0]).plinth(&d), None);
        // unseen
        assert_eq!(Seen { seen: 0.2, ..s(0.0, 1.0, 1.0, vec![0.0; 7]) }.form(&d), None);
    }
}
