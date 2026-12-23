use super::spec::{hex, Spec, Wall, Window};
use super::walls::{self, add, mul, Index, Run};
use super::{Storeys, FILLED_BY};
use map::layers::{Interior, Opening};
use map::schema::{Door, Pt};
use std::collections::BTreeMap;

pub struct On<'a> {
    pub spec: &'a Spec,
    pub index: &'a Index,
    pub bi: usize,
    pub part: Option<usize>,
    pub run: &'a Run<'a>,
    pub st: &'a Storeys,
    pub win: &'a Window,
    pub wall: &'a Wall,
    pub base: f64,
}

pub struct DoorAt<'a> {
    pub along: f64,
    pub door: &'a Door,
}

impl On<'_> {
    fn clear(&self, s: f64, lo: f64, hi: f64) -> bool {
        let len = self.run.len();
        let (p, _, out, _, _) = self.run.at(s.clamp(0.0, len));
        let start = if self.part.is_some() { -0.04 } else { 0.02 };
        for dist in [start, 0.02, 0.08, 0.20, 0.35, self.spec.neighbour.party] {
            let probe = add(p, mul(out, dist));
            if self.index.against(self.bi, self.part, probe, self.base + lo, self.base + hi) {
                return false;
            }
        }
        true
    }

    fn clear_span(&self, s: f64, w: f64, lo: f64, hi: f64) -> bool {
        let hw = (w * 0.45).max(0.0);
        self.clear(s, lo, hi) && self.clear(s - hw, lo, hi) && self.clear(s + hw, lo, hi)
    }

    fn opening(&self, kind: &str, s: f64, sill: f64, width: f64, height: f64, attrs: BTreeMap<String, String>) -> Opening {
        let (_, _, _, edge, along) = self.run.at(s);
        Opening { kind: kind.into(), part: self.part, ring: self.run.ring, edge, along, sill, width, height, reveal: self.wall.reveal, attrs, filled_by: FILLED_BY.into(), source: String::new() }
    }

    fn window_attrs(&self, panes: [u32; 2], frame: &str) -> BTreeMap<String, String> {
        let mut a = BTreeMap::new();
        a.insert("panes".into(), format!("{}x{}", panes[0], panes[1]));
        a.insert("frame".into(), frame.to_string());
        a.insert("frame_colour".into(), hex(self.spec.frame[frame]));
        for (k, v) in [("head", &self.wall.head), ("sill", &self.wall.sill), ("trim", &self.wall.trim)] {
            if v != "none" {
                a.insert(k.into(), v.clone());
            }
        }
        a
    }

    fn at_door(&self, doors: &[DoorAt], s0: f64, s1: f64) -> bool {
        let pier = self.spec.pier;
        doors.iter().any(|d| d.along - d.door.width / 2.0 - pier < s1 && d.along + d.door.width / 2.0 + pier > s0)
    }

    pub fn windows(
        &self,
        doors: &[DoorAt],
        shop: bool,
        blank_ground: bool,
        taken: &[(f64, f64, f64, f64)],
        it: Option<&Interior>,
        allow_broken: bool,
        share: &dyn Fn(f64, f64) -> f64,
        roll: &dyn Fn(&str, f64, usize) -> f64,
        out: &mut Vec<Opening>,
    ) {
        let (w, st, len) = (self.win, self.st, self.run.len());
        if st.levels == 0 || len < 0.7 {
            return;
        }
        let first = usize::from(shop || blank_ground);
        let rs = &self.spec.rooms;
        for l in first..st.levels {
            let floor = st.floor + l as f64 * st.h;
            let room_h = st.h - self.spec.storey.head_room;
            let base_sill = if w.full {
                w.sill
            } else if w.strip {
                (room_h - w.height).max(0.0)
            } else {
                w.sill.min((room_h * 0.35).max(0.45))
            };
            let base_h = if w.full { st.h - w.sill } else { w.height.min(room_h - base_sill) };
            let mid_z = floor + st.h * 0.5;
            let lvl = it
                .filter(|_| self.part.is_none())
                .and_then(|it| it.levels.iter().find(|lv| lv.z <= mid_z && mid_z <= lv.z + lv.height && !lv.rooms.is_empty()));
            let spans: Vec<(f64, f64, Option<&str>)> = if let Some(lv) = lvl {
                let step = 0.25;
                let n_pts = ((len / step).ceil() as usize).max(1);
                let mut raw: Vec<(f64, f64, Option<usize>)> = vec![];
                for k in 0..n_pts {
                    let s0 = k as f64 * len / n_pts as f64;
                    let s1 = (k + 1) as f64 * len / n_pts as f64;
                    let (p, _, out_dir, _, _) = self.run.at(0.5 * (s0 + s1));
                    let probe = add(p, mul(out_dir, -rs.probe));
                    let ri = lv.rooms.iter().position(|r| walls::inside(&r.rings, probe));
                    if let Some(last) = raw.last_mut().filter(|last| last.2 == ri) {
                        last.1 = s1;
                    } else {
                        raw.push((s0, s1, ri));
                    }
                }
                let margin = 0.22;
                let n_raw = raw.len();
                raw.into_iter()
                    .enumerate()
                    .filter_map(|(i, (lo, hi, ri))| {
                        let a = if i > 0 { lo + margin } else { lo };
                        let b = if i + 1 < n_raw { hi - margin } else { hi };
                        (b > a + 0.35).then(|| (a, b, ri.map(|idx| lv.rooms[idx].kind.as_str())))
                    })
                    .collect()
            } else {
                vec![(0.0, len, None)]
            };
            for (span_lo, span_hi, room_kind) in spans {
                if let Some(rk) = room_kind {
                    if rs.blank.iter().any(|k| k == rk) {
                        continue;
                    }
                }
                let span_len = span_hi - span_lo;
                let mut target_w = if w.full { span_len } else { w.width };
                let mut sill = floor + base_sill;
                let mut height = base_h;
                if let Some(rk) = room_kind {
                    if let Some(s) = rs.small.get(rk) {
                        let nw = target_w.min(s.width);
                        let nh = height.min(s.height);
                        sill += height - nh;
                        target_w = nw;
                        height = nh;
                    }
                    if let Some(&min_sill) = rs.raised_sill.get(rk) {
                        let target_sill = floor + min_sill;
                        if target_sill > sill {
                            let top = sill + height;
                            sill = target_sill;
                            height = (top - sill).max(0.45);
                        }
                    }
                }
                height = height.min(floor + st.h - self.spec.storey.head_room - sill);
                if height <= 0.2 {
                    continue;
                }
                let min_span = if room_kind.is_some() { 0.65 } else { 0.85 };
                let n = (span_len / w.bay).floor().max(if span_len >= min_span { 1.0 } else { 0.0 });
                if n < 1.0 {
                    continue;
                }
                let bay = span_len / n;
                let margin = if bay >= target_w + 2.0 * self.spec.pier { 2.0 * self.spec.pier } else { (bay * 0.22).max(0.16) };
                let width = if w.full { bay } else { target_w.min((bay - margin).max(0.45)).min(bay - 0.12) };
                if width < 0.35 {
                    continue;
                }
                let bays: Vec<f64> = (0..n as usize)
                    .map(|q| span_lo + (q as f64 + 0.5) * bay)
                    .filter(|&s| {
                        let s0 = s - width * 0.5;
                        let s1 = s + width * 0.5;
                        let z0 = sill;
                        let z1 = sill + height;
                        !(l == 0 && self.at_door(doors, s0, s1))
                            && !taken.iter().any(|&(t0, t1, tz0, tz1)| s0 < t1 + self.spec.pier && s1 > t0 - self.spec.pier && z0 < tz1 && z1 > tz0)
                            && self.clear_span(s, width, z0, z1)
                    })
                    .collect();
                if bays.is_empty() {
                    continue;
                }
                let sh = share(sill, sill + height);
                let allowed = if sh >= 1.0 {
                    usize::MAX
                } else if sh > 0.0 {
                    ((sh * span_len * st.h) / (width * height)).round().max(1.0) as usize
                } else {
                    0
                };
                let keep = allowed.min(bays.len());
                for k in 0..keep {
                    let s = bays[((k as f64 + 0.5) * bays.len() as f64 / keep as f64) as usize];
                    if w.open {
                        out.push(self.opening("open", s, sill, width, height, BTreeMap::new()));
                        continue;
                    }
                    let mut attrs = self.window_attrs(w.panes, &w.frame);
                    let r = roll("win_state", s, l);
                    let b_cut = if allow_broken && l == 0 { rs.broken_share } else { 0.0 };
                    let o_cut = b_cut + rs.open_share;
                    let a_cut = o_cut + rs.ajar_share;
                    let kind = if r < b_cut {
                        attrs.insert("state".into(), "open".into());
                        "broken_window"
                    } else if r < o_cut {
                        attrs.insert("state".into(), "open".into());
                        "window"
                    } else if r < a_cut {
                        attrs.insert("state".into(), "ajar".into());
                        attrs.insert("gap".into(), "0.14".into());
                        "window"
                    } else {
                        "window"
                    };
                    out.push(self.opening(kind, s, sill, width, height, attrs));
                }
            }
        }
    }

    pub fn vent(&self, kind: &str, s: f64, sill: f64, width: f64, height: f64, out: &mut Vec<Opening>) {
        if self.clear_span(s, width, sill, sill + height) {
            out.push(self.opening(kind, s, sill, width, height, BTreeMap::new()));
        }
    }

    pub fn shopfront(&self, doors: &[DoorAt], residential: bool, out: &mut Vec<Opening>) -> Vec<(f64, f64, f64)> {
        let (sh, st, len) = (&self.spec.shopfront, self.st, self.run.len());
        let n = (len / (sh.window + self.spec.pier)).floor();
        if n < 1.0 {
            return vec![];
        }
        let bay = len / n;
        let width = bay - self.spec.pier;
        let head = sh.head.min(st.h - sh.fascia - sh.fascia_gap);
        let (sill, height) = (st.floor + sh.sill, head - sh.sill);
        if height <= 0.0 {
            return vec![];
        }
        let panes = (width / sh.pane).ceil() as u32;
        let entrances: Vec<_> = doors.iter().filter(|d| sh.doors.contains(&d.door.kind)).map(|d| {
            let (lo, hi) = self.run.straight_span(d.along, sh.fascia_depth * 0.5);
            let reach = d.door.width * 0.5 + 2.0 * bay;
            (lo.max(d.along - reach), hi.min(d.along + reach))
        }).collect();
        let mut placed: Vec<(f64, f64)> = vec![];
        for q in 0..n as usize {
            let s = (q as f64 + 0.5) * bay;
            if residential && !entrances.iter().any(|&(lo, hi)| s - width * 0.5 >= lo && s + width * 0.5 <= hi) {
                continue;
            }
            if self.at_door(doors, s - width / 2.0, s + width / 2.0) || !self.clear_span(s, width, sill, sill + height) {
                continue;
            }
            let mut a = self.window_attrs([panes, 1], &sh.frame);
            a.remove("sill");
            out.push(self.opening("shopfront", s, sill, width, height, a));
            placed.push((s - width / 2.0, s + width / 2.0));
        }
        let sign_z = st.floor + head;
        if residential {
            let Some(door) = doors.iter().find(|d| sh.doors.contains(&d.door.kind)) else {
                return vec![];
            };
            let (lo, hi) = self.run.straight_span(door.along, sh.fascia_depth * 0.5);
            let mut span = placed.into_iter().fold(None, |acc: Option<(f64, f64)>, (a, z)| Some(acc.map_or((a, z), |(p, q)| (p.min(a), q.max(z)))));
            for d in doors {
                span = span.map(|(a, z)| (a.min(d.along - d.door.width / 2.0), z.max(d.along + d.door.width / 2.0)));
            }
            let Some((a, z)) = span else { return vec![] };
            let reach = door.door.width * 0.5 + 2.0 * bay;
            let left = a.max(lo + 0.10).max(door.along - reach);
            let right = z.min(hi - 0.10).min(door.along + reach);
            return if right - left >= 0.4 { vec![(left, right, sign_z)] } else { vec![] };
        }
        let mut spans: Vec<(f64, f64)> = placed;
        for d in doors {
            spans.push((d.along - d.door.width * 0.5, d.along + d.door.width * 0.5));
        }
        if spans.is_empty() {
            return vec![];
        }
        let mut out_signs = vec![];
        let mut s = 0.0;
        while s < len - 0.2 {
            let (lo, hi) = self.run.straight_span((s + 0.1).min(len), sh.fascia_depth * 0.5);
            let sl = lo.max(0.0) + 0.10;
            let sr = hi.min(len) - 0.10;
            let covered: Vec<(f64, f64)> = spans.iter().filter(|&&(a, b)| b > sl && a < sr).map(|&(a, b)| (a.max(sl), b.min(sr))).collect();
            if let (Some(min_a), Some(max_b)) = (covered.iter().map(|x| x.0).reduce(f64::min), covered.iter().map(|x| x.1).reduce(f64::max)) {
                let seg_len = max_b - min_a;
                let chunks = (seg_len / 8.0).ceil().max(1.0) as usize;
                let cw = seg_len / chunks as f64;
                for ci in 0..chunks {
                    let c0 = min_a + ci as f64 * cw + if ci > 0 { 0.15 } else { 0.0 };
                    let c1 = min_a + (ci + 1) as f64 * cw - if ci + 1 < chunks { 0.15 } else { 0.0 };
                    if c1 - c0 >= 0.4 && covered.iter().any(|&(a, b)| b > c0 && a < c1) {
                        out_signs.push((c0, c1, sign_z));
                    }
                }
            }
            if hi <= s + 0.05 {
                break;
            }
            s = hi;
        }
        out_signs
    }

    pub fn gable(&self, eave: f64, ridge: f64, out: &mut Vec<Opening>) {
        let (w, len) = (self.win, self.run.len());
        let (rise, half) = (ridge - eave, len / 2.0);
        let sill = eave + w.sill;
        let under = |width: f64| eave + rise * (1.0 - width / 2.0 / half) - self.spec.storey.head_room;
        let height = w.height.min(under(w.width) - sill);
        if rise <= 0.0 || w.width >= len || height <= 0.0 || !self.clear_span(half, w.width, sill, sill + height) {
            return;
        }
        out.push(self.opening("window", half, sill, w.width, height, self.window_attrs(w.panes, &w.frame)));
    }

    pub fn doors(&self, building: &map::schema::Building, doors: &[DoorAt], out: &mut Vec<Opening>) {
        let len = self.run.len();
        if len <= 0.0 {
            return;
        }
        let pier = self.spec.pier.max(0.25);
        let mut order: Vec<usize> = (0..doors.len()).collect();
        order.sort_by_key(|&i| usize::from(self.spec.door(&doors[i].door.kind).leaf == "sectional"));
        let mut taken: Vec<(f64, f64)> = vec![];
        for i in order {
            let d = &doors[i];
            let dr = d.door;
            let spec = self.spec.door(&dr.kind);
            let is_garage = spec.leaf == "sectional";
            let kind = if is_garage { "garage_door" } else { "door" };
            let sill = spec.sill.unwrap_or(self.st.floor);
            let mut width = dr.width.min(len);
            let lo = width / 2.0;
            let hi = (len - lo).max(lo);
            let mut center = d.along.clamp(lo, hi);
            let overlaps = |c: f64, w: f64, spans: &[(f64, f64)]| spans.iter().any(|&(a, b)| c - w / 2.0 < b + pier && c + w / 2.0 > a - pier);
            if overlaps(center, width, &taken) {
                let mut blocked = taken.clone();
                blocked.sort_by(|a, b| a.0.total_cmp(&b.0));
                let mut free = vec![];
                let mut cur = 0.0;
                for (a, b) in &blocked {
                    let hi = (a - pier).max(cur);
                    if hi > cur {
                        free.push((cur, hi));
                    }
                    cur = cur.max(b + pier);
                }
                if len > cur {
                    free.push((cur, len));
                }
                let min_w = if is_garage { 2.0 } else { 0.7 };
                let best = free
                    .into_iter()
                    .filter(|(a, b)| b - a >= min_w)
                    .map(|(a, b)| {
                        let w = width.min(b - a);
                        let clo = a + w / 2.0;
                        let chi = (b - w / 2.0).max(clo);
                        let c = d.along.clamp(clo, chi);
                        (c, w, (c - d.along).abs())
                    })
                    .min_by(|x, y| x.2.total_cmp(&y.2));
                let Some((c, w, _)) = best else {
                    continue;
                };
                center = c;
                width = w;
            }
            if self.part.is_some() && !self.clear_span(center, width, sill, sill + dr.height) {
                continue;
            }
            taken.push((center - width / 2.0, center + width / 2.0));
            let mut a = BTreeMap::new();
            a.insert("leaf".into(), spec.leaf.clone());
            a.insert("panels".into(), format!("{}x{}", spec.panels[0], spec.panels[1]));
            let tone = super::share_roll(building, "door_colour");
            let colour = spec.palette.get((tone * spec.palette.len() as f64) as usize).copied().unwrap_or(spec.colour);
            a.insert("colour".into(), hex(colour));
            a.insert("door".into(), dr.kind.clone());
            let mut o = self.opening(kind, center, sill, width, dr.height, a);
            if dr.filled_by.is_empty() {
                o.source = "door".into();
            }
            out.push(o);
        }
    }
}

pub fn door_on(runs: &[Run], p: Pt) -> Option<(usize, f64, f64)> {
    runs.iter().enumerate().map(|(k, r)| (k, r.locate(p))).map(|(k, (d, s))| (k, d, s)).min_by(|a, b| a.1.total_cmp(&b.1))
}
