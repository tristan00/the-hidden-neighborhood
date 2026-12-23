use map::claims::matches;
use map::gx::{self, P};
use map::schema::BarrierBase;
use observe::world::World;
use super::def::{BarrierPhotos, Def, Imagery, Measure, Profile};
use super::{Draft, Tally};

#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Seen {
    seen: f64,
    height: f64,
    thickness: f64,
    see_through: Option<f64>,
    veg: Option<f64>,
    profile: Vec<f64>,
}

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
        let stands = |j: i64| h(j).is_some_and(|v| v >= d.stand && v <= d.top);
        let open = |j: i64| h(j).is_some_and(|v| v < d.stand);
        let Some((j0, top)) = (-k..=k).filter(|j| stands(*j)).filter_map(|j| h(j).map(|v| (j, v))).max_by(|a, b| a.1.total_cmp(&b.1).then(b.0.abs().cmp(&a.0.abs()))) else { continue };
        seen += 1;
        hs.push(top);
        let (mut a, mut b) = (j0, j0);
        while b - a + 1 < kmax {
            let la = stands(a - 1);
            let rb = stands(b + 1);
            if !la && !rb {
                break;
            }
            if la {
                a -= 1;
            }
            if rb && b - a + 1 < kmax {
                b += 1;
            }
        }
        ws.push((b - a + 1) as f64 * pm);
        let cells = (b - a + 1) as f64;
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
            if w.lidar_veg_trusted {
                if let Some(v) = r.at(vb, q).filter(|v| v.is_finite()) {
                    mid_w += m;
                    veg_w += m * v as f64;
                }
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
    fn open(&self, d: &Measure) -> bool {
        self.seen >= d.min_seen && self.see_through.is_some_and(|t| t >= d.open_min) && self.thickness <= d.open_thickness
    }

    fn prof_hedge(&self, d: &Measure) -> bool {
        if self.seen < d.min_seen || self.thickness < d.hedge_min_thickness || self.see_through.is_some_and(|t| t > d.solid_max + 0.15) {
            return false;
        }
        let total: f64 = self.profile.iter().sum();
        if total <= 0.0 {
            return false;
        }
        let active_bins = self.profile.iter().filter(|&&v| v / total >= 0.10).count();
        active_bins >= d.hedge_min_bins && self.veg.is_none_or(|v| v >= d.hedge_prof_veg_min)
    }

    fn form(&self, d: &Measure) -> Option<&'static str> {
        if self.seen < d.min_seen {
            return None;
        }
        if self.open(d) {
            return Some("open");
        }
        if self.veg.is_some_and(|v| v >= d.veg_min) || self.prof_hedge(d) {
            return Some("hedge");
        }
        match self.see_through {
            Some(t) if t >= d.open_min => Some("open"),
            Some(t) if t <= d.solid_max => Some("solid"),
            _ if self.thickness <= d.fence_max_thickness => Some("panel"),
            _ => None,
        }
    }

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

pub(super) fn green(w: &World, d: &Imagery, line: &[P], step: f64) -> Option<f64> {
    let cov = w.cover.as_ref()?;
    let ss = samples(line, step);
    let stands = |p: P| cov.layer(&d.height_layer, p).is_none_or(|h| h as f64 >= d.min_height);
    let seen: Vec<bool> = ss.iter().filter_map(|(p, _)| Some((*p, cov.at(*p)?))).map(|(p, c)| d.classes.iter().any(|k| k == c) && stands(p)).collect();
    (!seen.is_empty()).then(|| seen.iter().filter(|x| **x).count() as f64 / seen.len() as f64)
}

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

pub(super) fn word_match<'a>(text: &str, table: &'a [(String, Vec<String>)]) -> Option<&'a str> {
    let t = words_of(text);
    table.iter().find(|(_, ws)| ws.iter().any(|w| t.contains(&words_of(w)))).map(|(v, _)| v.as_str())
}

pub(super) fn stated<'a>(c: &map::claims::Claim, attrs: &[String], table: &'a [(String, Vec<String>)]) -> Option<(&'a str, String)> {
    attrs.iter().find_map(|a| c.s(a).and_then(|t| word_match(t, table)).map(|v| (v, a.clone())))
}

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

pub(super) fn attributes(w: &World, d: &Def, dr: &mut Draft, t: &mut Tally) {
    let line: Vec<P> = dr.b.line.iter().map(|q| P { x: q[0], y: q[1] }).collect();
    let seen = measure(w, &d.own_lidar, &line);
    let lf = seen.as_ref().and_then(|s| s.form(&d.own_lidar));
    let plinth = seen.as_ref().and_then(|s| s.plinth(&d.own_lidar));
    let (lsrc, isrc) = (d.own_lidar.raster.as_str(), "aerial_cover");
    let classed = seen.as_ref().is_some_and(|s| s.seen >= d.own_lidar.min_seen && s.veg.is_some());
    let open = seen.as_ref().is_some_and(|s| s.open(&d.own_lidar));
    let thin_structure = seen.as_ref().is_some_and(|s| s.seen >= d.own_lidar.min_seen && s.thickness <= d.own_lidar.fence_max_thickness && s.veg.is_none_or(|v| v < d.own_lidar.hedge_prof_veg_min));
    let img_hedge = !classed && !open && !thin_structure && green(w, &d.imagery, &line, d.own_lidar.sample).is_some_and(|g| g >= d.imagery.hedge_min);
    let (lf, fsrc, fhow) = if img_hedge { (Some("hedge"), isrc, "imagery") } else { (lf, lsrc, "lidar") };
    let (lf, fhow) = if lf.is_none() && !open && dr.prof.is_some_and(|p| p.0 == "hedge") { (Some("hedge"), "the lidar's surface profile") } else { (lf, fhow) };
    let (lf, fhow) = if lf.is_none() && !open && dr.b.kind == d.untyped && dr.prof.is_some_and(|p| p.0 == "fence_or_wall") { (Some("solid"), "the lidar's surface profile") } else { (lf, fhow) };
    let found = d.fusion.tiers.first().is_some_and(|t0| d.fusion.tiers.get(dr.tier) != Some(t0));
    let b = &mut dr.b;
    if open && found && b.kind == "hedge" {
        b.kind = d.untyped.clone();
        b.form = d.unknown.clone();
        b.attr_src.remove("kind");
        b.attr_src.remove("form");
    }
    let untyped = b.kind == d.untyped;
    let walled = matches(Some(&b.kind), &d.wall_kinds);
    if b.form == d.unknown {
        let kf = d.kind_form.get(&b.kind).cloned();
        let ksrc = b.attr_src.get("kind").cloned().unwrap_or_default();
        match (kf, lf) {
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
                if walled {
                    b.form = "wall".into();
                    t.got(b, "form", &ksrc, "the kind");
                }
            }
            (Some(f), Some(_)) => {
                b.form = f;
                t.got(b, "form", &ksrc, "the kind");
            }
            (None, Some(lf)) => {
                let masonry = matches!(b.material.as_str(), "brick" | "stone" | "concrete");
                let resolved = if lf == "solid" && !walled && !masonry { "panel" } else { lf };
                b.form = resolved.into();
                t.got(b, "form", fsrc, fhow);
            }
            (Some(f), None) => {
                b.form = f;
                t.got(b, "form", &ksrc, "the kind");
            }
            (None, None) => {}
        }
    }
    if b.form == "solid" && !walled && !matches!(b.material.as_str(), "brick" | "stone" | "concrete") {
        b.form = "panel".into();
    }
    if b.kind == d.untyped {
        if let Some(k) = d.form_kind.get(&b.form) {
            let src = b.attr_src.get("form").cloned().unwrap_or_default();
            b.kind = k.clone();
            t.got(b, "kind", &src, "the form");
        }
    }
    if let Some(base) = b.base.as_mut().filter(|x| x.height.is_nan()) {
        if let Some(h) = plinth {
            base.height = h;
            t.got(b, "base_height", lsrc, "lidar");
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
        if b.form == "hedge" || b.kind == "hedge" {
            b.thickness = Some(s.thickness.min(1.5));
        } else if s.thickness <= 0.45 {
            b.thickness = Some(s.thickness);
        }
        b.see_through = s.see_through;
        if dr.height.is_none() && s.height >= d.height_valid[0] && s.height <= d.height_valid[1] {
            dr.height = Some(s.height);
            t.got(b, "height", lsrc, "lidar");
        }
    }
    b.height = dr.height.unwrap_or(f64::NAN);
    if b.base.as_ref().is_some_and(|x| x.height.is_finite() && b.height.is_finite() && x.height >= b.height) {
        b.base = None;
        b.attr_src.remove("base");
        b.attr_src.remove("base_height");
    }
}

pub(super) fn photo_colour(w: &World, bp: &BarrierPhotos, line: &[P], kind: &str) -> Option<(String, Vec<u8>)> {
    let photos = w.evidence.get(&bp.kind);
    if photos.is_empty() || line.is_empty() {
        return None;
    }
    let (attr, col_attr) = if bp.wall_forms.iter().any(|wf| wf == kind) || kind == "wall" || kind == "retaining_wall" || kind == "city_wall" {
        ("wall", bp.wall_colour.as_str())
    } else if kind == "fence" || kind == "guard_rail" {
        ("fence", bp.fence_colour.as_str())
    } else {
        return None;
    };
    let mid = gx::along(line, gx::length(line) * 0.5).0;
    let mut rs = vec![];
    let mut gs = vec![];
    let mut bs = vec![];
    for c in photos {
        let Some(p) = c.point() else { continue };
        if gx::dist(p, mid) > 40.0 {
            continue;
        }
        if c.f(attr).unwrap_or(0.0) < 0.08 {
            continue;
        }
        if let Some(arr) = c.attrs.get(col_attr).and_then(|v| v.as_array()).filter(|a| a.len() == 3) {
            if let (Some(r), Some(g), Some(b)) = (arr[0].as_u64(), arr[1].as_u64(), arr[2].as_u64()) {
                rs.push(r.min(255) as u8);
                gs.push(g.min(255) as u8);
                bs.push(b.min(255) as u8);
            }
        }
    }
    if rs.is_empty() {
        return None;
    }
    rs.sort_unstable();
    gs.sort_unstable();
    bs.sort_unstable();
    let k = rs.len() / 2;
    Some((bp.source.clone(), vec![rs[k], gs[k], bs[k]]))
}

pub(super) fn hedge_ortho_colour(w: &World, blds: &gx::PolyBoxes, line: &[P], step: f64) -> Option<Vec<u8>> {
    let img = w.raster("ortho")?;
    let (ri, gi, bi) = (img.band("red")?, img.band("green")?, img.band("blue")?);
    let ss = samples(line, step);
    let mut rs = vec![];
    let mut gs = vec![];
    let mut bs = vec![];
    for (p, _) in ss {
        if blds.contains_pt(p) {
            continue;
        }
        let (Some(r), Some(g), Some(b)) = (img.at(ri, p), img.at(gi, p), img.at(bi, p)) else { continue };
        let (rf, gf, bf) = (r as f64, g as f64, b as f64);
        if !rf.is_finite() || !gf.is_finite() || !bf.is_finite() {
            continue;
        }
        let luma = (rf + gf + bf) / 3.0;
        if !(25.0..=245.0).contains(&luma) {
            continue;
        }
        let s = rf + gf + bf;
        let exg = if s > 0.0 { (2.0 * gf - rf - bf) / s } else { 0.0 };
        if exg <= 0.02 {
            continue;
        }
        rs.push(rf.round().clamp(0.0, 255.0) as u8);
        gs.push(gf.round().clamp(0.0, 255.0) as u8);
        bs.push(bf.round().clamp(0.0, 255.0) as u8);
    }
    if rs.len() < 2 {
        return None;
    }
    rs.sort_unstable();
    gs.sort_unstable();
    bs.sort_unstable();
    let k = rs.len() / 2;
    Some(vec![rs[k], gs[k], bs[k]])
}
