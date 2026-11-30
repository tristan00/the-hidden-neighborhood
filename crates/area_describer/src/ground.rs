use crate::planes;
use crate::unet::Net;
use std::sync::OnceLock;

pub const CARRIAGEWAY: u8 = 0;
pub const PARKING: u8 = 1;
pub const SIDEWALK: u8 = 2;
pub const CYCLEWAY: u8 = 3;
pub const PAVED: u8 = 4;
pub const GREEN: u8 = 5;
const DRIVEWAY: u8 = 13;
const CLASSES: usize = 14;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cover {
    Paved,
    Pervious,
    Water,
    Bare,
}

const DRIVE_SURE: f32 = 0.45;

pub struct Ground {
    pub n: usize,
    prob: Vec<f32>,
}

fn net() -> Option<&'static Net> {
    static M: OnceLock<Option<Net>> = OnceLock::new();
    M.get_or_init(|| {
        if cfg!(test) || crate::models::disabled("ground") {
            return None;
        }
        Net::parse(include_bytes!("../models/ground.w8")).map_err(|e| eprintln!("area_describer: ground model: {e}; not used")).ok()
    })
    .as_ref()
}

pub fn classify(n: usize, x: &[u8]) -> Option<Ground> {
    Some(Ground::of(n, &net()?.run(n, x, planes::norm)))
}

impl Ground {
    pub fn of(n: usize, logits: &[f32]) -> Ground {
        let k = n * n;
        let mut prob = vec![0.0; CLASSES * k];
        for i in 0..k {
            let top = (0..CLASSES).map(|c| logits[c * k + i]).fold(f32::MIN, f32::max);
            let e: [f32; CLASSES] = std::array::from_fn(|c| (logits[c * k + i] - top).exp());
            let sum: f32 = e.iter().sum();
            for (c, v) in e.iter().enumerate() {
                prob[c * k + i] = v / sum;
            }
        }
        Ground { n, prob }
    }

    pub fn classes(&self) -> Vec<u8> {
        let k = self.n * self.n;
        (0..k).map(|i| (0..CLASSES).max_by(|&a, &b| self.prob[a * k + i].total_cmp(&self.prob[b * k + i])).unwrap() as u8).collect()
    }

    pub fn cover(&self, col: usize, row: usize) -> Cover {
        let k = self.n * self.n;
        let at = |c: usize| self.prob[c * k + row.min(self.n - 1) * self.n + col.min(self.n - 1)];
        let paved: f32 = (0..5).map(at).sum::<f32>() + at(DRIVEWAY as usize);
        [(paved, Cover::Paved), (at(5), Cover::Pervious), (at(6), Cover::Water), (at(7), Cover::Bare)].into_iter().max_by(|a, b| a.0.total_cmp(&b.0)).unwrap().1
    }
}

impl Ground {
    pub fn drive(&self, col: usize, row: usize) -> bool {
        self.prob[DRIVEWAY as usize * self.n * self.n + row.min(self.n - 1) * self.n + col.min(self.n - 1)] > DRIVE_SURE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paving_kinds_add_up_to_paved_cover() {
        let g = Ground::of(1, &[1.0, 1.0, 1.0, 1.0, 1.0, 2.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
        assert_eq!(g.cover(0, 0), Cover::Paved);
        assert_eq!(g.classes(), [GREEN]);
    }
}
