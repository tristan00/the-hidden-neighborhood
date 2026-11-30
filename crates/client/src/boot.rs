use std::path::{Path, PathBuf};

use sim::map::MapData;
use sim::progress::Phase;

use crate::Settings;

const PREVIEW_PX: usize = 400;

pub fn step_file(ready: &Path) -> PathBuf {
    ready.with_extension("step")
}

pub fn preview_file(ready: &Path) -> PathBuf {
    ready.with_extension("map")
}

pub fn report(settings: &Settings) {
    std::thread::spawn(crate::tex::painted);
    std::thread::spawn(crate::flora::leaves::painted);
    if let Some(ready) = &settings.ready_file {
        let file = step_file(ready);
        sim::progress::listen(move |phase, share| {
            let _ = std::fs::write(&file, format!("{} {share}", phase as usize));
        });
    }
}

pub fn read(ready: &Path) -> Option<(Phase, f32)> {
    let text = std::fs::read_to_string(step_file(ready)).ok()?;
    let (phase, share) = text.split_once(' ')?;
    Some((*Phase::ALL.get(phase.parse::<usize>().ok()?)?, share.parse().ok()?))
}

pub fn write_preview(settings: &Settings, map: &MapData) {
    let Some(ready) = &settings.ready_file else { return };
    let (w, h, px) = mapgen::png::render_rgba(map);
    let f = (w / PREVIEW_PX).max(1);
    let (tw, th) = (w / f, h / f);
    let mut out = [tw as u32, th as u32].map(u32::to_le_bytes).concat();
    for (ty, tx) in (0..th).flat_map(|y| (0..tw).map(move |x| (y, x))) {
        let mut sum = [0u32; 3];
        for (dy, dx) in (0..f).flat_map(|y| (0..f).map(move |x| (y, x))) {
            let i = ((ty * f + dy) * w + tx * f + dx) * 4;
            for c in 0..3 {
                sum[c] += px[i + c] as u32;
            }
        }
        out.extend(sum.map(|v| (v / (f * f) as u32) as u8));
        out.push(255);
    }
    let file = preview_file(ready);
    let part = file.with_extension("part");
    let _ = std::fs::write(&part, out).and_then(|()| std::fs::rename(&part, &file));
}

pub fn read_preview(ready: &Path) -> Option<(u32, u32, Vec<u8>)> {
    let mut bytes = std::fs::read(preview_file(ready)).ok()?;
    let size = |at: usize| Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
    let (w, h) = (size(0)?, size(4)?);
    let rgba = bytes.split_off(8);
    (rgba.len() == (w * h * 4) as usize).then_some((w, h, rgba))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_and_preview_reach_the_menu() {
        let ready = std::env::temp_dir().join(format!("urban-life-boot-{}", std::process::id()));
        let args = ["--sandbox", "--ready-file", ready.to_str().unwrap()].map(String::from);
        let settings = crate::parse_args(args.into_iter()).unwrap();
        assert_eq!(read(&ready), None);
        report(&settings);
        sim::progress::at(Phase::Doors, 0.5);
        assert_eq!(read(&ready), Some((Phase::Doors, 0.5)));
        write_preview(&settings, &sim::map::test_map());
        let (w, h, px) = read_preview(&ready).unwrap();
        assert_eq!(px.len() as u32, w * h * 4);
        for f in [step_file(&ready), preview_file(&ready)] {
            std::fs::remove_file(f).unwrap();
        }
    }
}
