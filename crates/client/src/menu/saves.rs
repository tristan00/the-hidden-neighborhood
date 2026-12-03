use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Mutex;
use std::time::SystemTime;

use bevy::prelude::*;
use mechanics::game::{Game, GameSpec};

use super::state::{poll, species_name, Menu, Rx};

pub(super) struct Save {
    pub name: String,
    pub title: String,
    pub detail: Result<String, String>,
}

pub(super) enum SavesState {
    Loading,
    Ready(Vec<Save>),
}

impl SavesState {
    pub fn as_slice(&self) -> &[Save] {
        match self {
            SavesState::Loading => &[],
            SavesState::Ready(v) => v,
        }
    }

    pub fn is_loading(&self) -> bool {
        matches!(self, SavesState::Loading)
    }

    pub fn newest(&self) -> Option<usize> {
        self.as_slice().iter().position(|s| s.detail.is_ok())
    }
}

fn ago(at: SystemTime) -> String {
    let mins = at.elapsed().map_or(0, |d| d.as_secs() / 60);
    match mins {
        0..=59 => format!("{mins} min ago"),
        60..=1439 => format!("{} h ago", mins / 60),
        _ => format!("{} days ago", mins / 1440),
    }
}

fn save_detail(log: &Path) -> Result<(String, String), String> {
    let read = |p: &Path| std::fs::read_to_string(p).map_err(|e| e.to_string());
    let spec = GameSpec::parse(&read(&log.with_extension("spec"))?)?;
    let minutes = mechanics::ActionLog::parse(&read(log)?).map_err(|e| e.to_string())?.ticks() / sim::TICKS_PER_SECOND as u64 / 60;
    let place = read(&log.with_extension("name")).unwrap_or_else(|_| spec.place.title());
    Ok((format!("{}, {place}", species_name(spec.species)), format!("{minutes} min played")))
}

fn scan_saves() -> Vec<Save> {
    let Ok(rd) = std::fs::read_dir(Game::save_dir()) else { return Vec::new() };
    let mut files: Vec<(SystemTime, PathBuf)> = rd
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "log"))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    files.sort_by(|a, b| b.0.cmp(&a.0));
    files
        .into_iter()
        .map(|(at, p)| {
            let name = p.file_stem().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
            match save_detail(&p) {
                Ok((title, detail)) => Save { name, title, detail: Ok(format!("{detail}, {}", ago(at))) },
                Err(e) => Save { title: name.clone(), name, detail: Err(e) },
            }
        })
        .collect()
}

pub(super) fn start_scan() -> Rx<Vec<Save>> {
    let (tx, rx): (_, Receiver<Vec<Save>>) = channel();
    std::thread::spawn(move || {
        let _ = tx.send(scan_saves());
    });
    Mutex::new(rx)
}

pub(super) fn collect_saves(mut menu: ResMut<Menu>) {
    let Some(list) = menu.saves_rx.as_ref().and_then(poll) else { return };
    menu.saves_rx = None;
    menu.saves = SavesState::Ready(list);
    menu.dirty_ui = true;
}
