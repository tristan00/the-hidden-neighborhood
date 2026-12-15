//! Openings on one run of wall: the run cut into equal bays no narrower than the window row's bay,
//! a window centred in each on every storey; none on a party wall, fewer near a lot line or another
//! building (by fire separation)
//! (tested at the window's own height, so a window over a lower neighbour stays), none where a door
//! is. The ground storey of a run holding a shop door is shop windows between piers instead. A
//! gable wall over stated roof storeys gets a window in the gable where it fits under the roof.

use super::spec::{hex, Spec, Wall, Window};
use super::walls::{add, mul, Index, Run};
use super::{Storeys, FILLED_BY};
use map::layers::Opening;
use map::schema::{Door, Pt};
use std::collections::BTreeMap;

/// what an opening is laid against: the building, the body, its run and its storeys
pub struct On<'a> {
    pub spec: &'a Spec,
    pub index: &'a Index,
    pub bi: usize,
    pub part: Option<usize>,
    pub run: &'a Run<'a>,
    pub st: &'a Storeys,
    pub win: &'a Window,
    pub wall: &'a Wall,
    /// heights over the ground of the body's base
    pub base: f64,
}

/// a door on the run: its distance along the run and its width
pub struct DoorAt<'a> {
    pub along: f64,
    pub door: &'a Door,
}

impl On<'_> {
    /// no other volume stands against the wall at s between the heights lo and hi over the body's
    /// base (a party wall)
    fn clear(&self, s: f64, lo: f64, hi: f64) -> bool {
        let (p, _, out, _, _) = self.run.at(s);
        let probe = add(p, mul(out, self.spec.neighbour.party));
        !self.index.against(self.bi, self.part, probe, self.base + lo, self.base + hi)
    }

    /// an opening centred at s along the run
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

    /// a door's span (with a pier either side) overlaps [s0, s1]
    fn at_door(&self, doors: &[DoorAt], s0: f64, s1: f64) -> bool {
        let pier = self.spec.pier;
        doors.iter().any(|d| d.along - d.door.width / 2.0 - pier < s1 && d.along + d.door.width / 2.0 + pier > s0)
    }

    /// the windows of every storey (the ground storey's left out where `shop` glazes it, or where
    /// `blank_ground`); on each storey no more window area than `share(lo, hi)` of the wall's (as
    /// its fire separation between the window heights allows), the windows kept spread evenly over
    /// the bays
    pub fn windows(&self, doors: &[DoorAt], shop: bool, blank_ground: bool, share: &dyn Fn(f64, f64) -> f64, out: &mut Vec<Opening>) {
        let (w, st, len) = (self.win, self.st, self.run.len());
        let n = (len / w.bay).floor();
        if n < 1.0 || st.levels == 0 {
            return;
        }
        let bay = len / n;
        let width = if w.full { bay } else { w.width.min(bay) };
        let first = usize::from(shop || blank_ground);
        for l in first..st.levels {
            let floor = st.floor + l as f64 * st.h;
            let room = st.h - self.spec.storey.head_room;
            let (sill, height) = if w.full {
                (floor + w.sill, st.h - w.sill)
            } else if w.strip {
                (floor + (room - w.height).max(0.0), w.height.min(room))
            } else {
                (floor + w.sill, w.height.min(room - w.sill))
            };
            if height <= 0.0 {
                continue;
            }
            let bays: Vec<f64> = (0..n as usize).map(|q| (q as f64 + 0.5) * bay).filter(|s| !(l == 0 && self.at_door(doors, s - width / 2.0, s + width / 2.0)) && self.clear(*s, sill, sill + height)).collect();
            if bays.is_empty() {
                continue;
            }
            let share = share(sill, sill + height);
            let allowed = if share >= 1.0 { usize::MAX } else { ((share * len * st.h) / (width * height)).floor() as usize };
            let keep = allowed.min(bays.len());
            for k in 0..keep {
                // the k-th of `keep` spread evenly over the bays
                let s = bays[((k as f64 + 0.5) * bays.len() as f64 / keep as f64) as usize];
                if w.open {
                    out.push(self.opening("open", s, sill, width, height, BTreeMap::new()));
                } else {
                    out.push(self.opening("window", s, sill, width, height, self.window_attrs(w.panes, &w.frame)));
                }
            }
        }
    }

    /// the ground storey glazed between piers, the doors left in their places; returns the glazed
    /// span (first and last glass along the run) and the glass head over the base
    pub fn shopfront(&self, doors: &[DoorAt], out: &mut Vec<Opening>) -> Option<(f64, f64, f64)> {
        let (sh, st, len) = (&self.spec.shopfront, self.st, self.run.len());
        let n = (len / (sh.window + self.spec.pier)).floor();
        if n < 1.0 {
            return None;
        }
        let bay = len / n;
        let width = bay - self.spec.pier;
        let head = sh.head.min(st.h - sh.fascia - sh.fascia_gap);
        let (sill, height) = (st.floor + sh.sill, head - sh.sill);
        if height <= 0.0 {
            return None;
        }
        let panes = (width / sh.pane).ceil() as u32;
        let mut span: Option<(f64, f64)> = None;
        for q in 0..n as usize {
            let s = (q as f64 + 0.5) * bay;
            if self.at_door(doors, s - width / 2.0, s + width / 2.0) || !self.clear(s, sill, sill + height) {
                continue;
            }
            let mut a = self.window_attrs([panes, 1], &sh.frame);
            a.remove("sill");
            out.push(self.opening("shopfront", s, sill, width, height, a));
            span = Some(span.map_or((s - width / 2.0, s + width / 2.0), |(a, _)| (a, s + width / 2.0)));
        }
        // the doors belong to the shop front too: its fascia spans them
        for d in doors {
            span = span.map(|(a, z)| (a.min(d.along - d.door.width / 2.0), z.max(d.along + d.door.width / 2.0)));
        }
        span.map(|(a, z)| (a, z, st.floor + head))
    }

    /// a window in a gable wall over stated roof storeys, where it fits under the roof: the gable
    /// rises from the eave at the run's ends to the ridge over its middle
    pub fn gable(&self, eave: f64, ridge: f64, out: &mut Vec<Opening>) {
        let (w, len) = (self.win, self.run.len());
        let (rise, half) = (ridge - eave, len / 2.0);
        let sill = eave + w.sill;
        // the roof over the window's top corners, less the room a head needs
        let under = |width: f64| eave + rise * (1.0 - width / 2.0 / half) - self.spec.storey.head_room;
        let height = w.height.min(under(w.width) - sill);
        if rise <= 0.0 || w.width >= len || height <= 0.0 || !self.clear(half, sill, sill + height) {
            return;
        }
        out.push(self.opening("window", half, sill, w.width, height, self.window_attrs(w.panes, &w.frame)));
    }

    /// the run's doors as openings: their place observed (source "door"), their leaf filled
    pub fn doors(&self, doors: &[DoorAt], out: &mut Vec<Opening>) {
        for d in doors {
            let dr = d.door;
            let spec = self.spec.door(&dr.kind);
            let kind = match spec.leaf.as_str() {
                "sectional" => "garage_door",
                _ => "door",
            };
            // a door's sill as its row states it (a garage's at the drive, a loading door's at the
            // dock), others at the ground floor
            let sill = spec.sill.unwrap_or(self.st.floor);
            let mut a = BTreeMap::new();
            a.insert("leaf".into(), spec.leaf.clone());
            a.insert("panels".into(), format!("{}x{}", spec.panels[0], spec.panels[1]));
            a.insert("colour".into(), hex(spec.colour));
            a.insert("door".into(), dr.kind.clone());
            // the opening stays on its run of wall (a door mapped at a corner, or wider than the
            // wall, is fitted to it)
            let len = self.run.len();
            let width = dr.width.min(len);
            let mut o = self.opening(kind, d.along.clamp(width / 2.0, len - width / 2.0), sill, width, dr.height, a);
            if dr.filled_by.is_empty() {
                o.source = "door".into();
            }
            out.push(o);
        }
    }
}

/// a door's place: on the run whose edges pass nearest it
pub fn door_on(runs: &[Run], p: Pt) -> Option<(usize, f64, f64)> {
    runs.iter().enumerate().map(|(k, r)| (k, r.locate(p))).map(|(k, (d, s))| (k, d, s)).min_by(|a, b| a.1.total_cmp(&b.1))
}
