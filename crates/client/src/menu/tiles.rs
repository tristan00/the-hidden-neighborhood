use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};

use area::store::Key as Square;
use area_describer::geocode::Hit;
use area_describer::tiles::{self, View};
use bevy::asset::RenderAssetUsages;
use bevy::image::{CompressedImageFormats, ImageSampler, ImageType};
use bevy::prelude::*;
use bevy::ui::RelativeCursorPosition;

use crate::screen::SharedPipeline;

use super::state::{poll, split_name, Menu, Rx, Screen, MAP_PX, M_PER_DEG};

pub(super) const TILE_SLOTS: usize = 16;
const MAX_UPLOADS_PER_FRAME: usize = 4;

#[derive(Component)]
pub(super) struct MapSurface;
#[derive(Component)]
pub(super) struct BoxMarker;
#[derive(Component)]
pub(super) struct TileSlot(pub usize);

pub(super) struct Spot {
    pub hit: usize,
    pub name: String,
    pub lat: f64,
    pub lon: f64,
    pub view: View,
    pub tiles: Vec<Option<Handle<Image>>>,
    pub failed: bool,
}

impl Spot {
    pub fn loading(&self) -> bool {
        !self.failed && self.tiles.iter().any(Option::is_none)
    }
}

pub(super) type TileMsg = (u64, usize, (u32, u32, u32), Result<Image, String>);

pub(super) struct TileState {
    pub gen: u64,
    pub live: Arc<AtomicU64>,
    pub cache: HashMap<(u32, u32, u32), Handle<Image>>,
    pub rx: Option<Rx<TileMsg>>,
}

impl Default for TileState {
    fn default() -> Self {
        Self { gen: 0, live: Arc::new(AtomicU64::new(0)), cache: HashMap::new(), rx: None }
    }
}

pub(super) fn refresh_fresh(m: &mut Menu, pipe: &place::Pipeline) {
    if m.grab.is_some() {
        return;
    }
    let key = m.spot.as_ref().map(|_| (m.box_at.0.to_bits(), m.box_at.1.to_bits(), m.size_m.to_bits()));
    if m.fresh_key != key {
        m.fresh_key = key;
        m.cached_fresh = key.is_some() && pipe.store.is_fresh(Square::new(m.box_at.0, m.box_at.1, m.size_m));
        m.dirty_ui = true;
    }
}

pub(super) fn pick_spot(m: &mut Menu, hit: usize, pipe: &Arc<place::Pipeline>) {
    let Some(Hit { name, lat, lon }) = m.hits.get(hit).cloned() else { return };
    let view = View::city(lat, lon);
    m.tiles.gen += 1;
    let gen = m.tiles.gen;
    m.tiles.live.store(gen, Ordering::Relaxed);
    let coords = view.tiles();
    let mut handles = Vec::with_capacity(coords.len());
    let mut missing = Vec::new();
    for (i, (x, y)) in coords.into_iter().enumerate() {
        if let Some(h) = m.tiles.cache.get(&(view.zoom, x, y)) {
            handles.push(Some(h.clone()));
        } else {
            handles.push(None);
            missing.push((i, x, y));
        }
    }
    m.spot = Some(Spot { hit, name: split_name(&name).0, lat, lon, view, tiles: handles, failed: false });
    m.centre_box(lat, lon);
    m.problem = None;
    m.grab = None;
    let elig = m.eligible();
    if !m.species.is_some_and(|sp| elig.iter().any(|(s, _)| *s == sp)) {
        m.species = elig.first().map(|(s, _)| *s);
    }
    refresh_fresh(m, pipe);
    m.mark_all();
    if missing.is_empty() {
        m.tiles.rx = None;
        return;
    }
    let (tx, rx) = channel();
    let live = Arc::clone(&m.tiles.live);
    let pipe = Arc::clone(pipe);
    std::thread::spawn(move || {
        let http = &pipe.http;
        std::thread::scope(|s| {
            for (i, x, y) in missing {
                let tx = tx.clone();
                let live = Arc::clone(&live);
                s.spawn(move || {
                    if live.load(Ordering::Relaxed) != gen {
                        return;
                    }
                    let res = tiles::fetch_tile_with(http, view.zoom, x, y).and_then(|png| {
                        if live.load(Ordering::Relaxed) != gen {
                            return Err("cancelled".into());
                        }
                        Image::from_buffer(&png, ImageType::Extension("png"), CompressedImageFormats::NONE, true, ImageSampler::linear(), RenderAssetUsages::RENDER_WORLD)
                            .map_err(|e| e.to_string())
                    });
                    if live.load(Ordering::Relaxed) == gen {
                        let _ = tx.send((gen, i, (view.zoom, x, y), res));
                    }
                });
            }
        });
    });
    m.tiles.rx = Some(Mutex::new(rx));
}

pub(super) fn collect_tiles(mut menu: ResMut<Menu>, mut images: ResMut<Assets<Image>>, mut slots: Query<(&TileSlot, &mut ImageNode, &mut Visibility)>) {
    let m = &mut *menu;
    let (Some(rx), Some(c)) = (&m.tiles.rx, &mut m.spot) else { return };
    let mut uploaded = 0;
    while uploaded < MAX_UPLOADS_PER_FRAME {
        let Some((gen, i, key, res)) = poll(rx) else { break };
        if gen != m.tiles.gen {
            continue;
        }
        match res {
            Ok(img) => {
                let h = images.add(img);
                m.tiles.cache.insert(key, h.clone());
                if i < c.tiles.len() {
                    c.tiles[i] = Some(h.clone());
                }
                for (slot, mut node, mut vis) in &mut slots {
                    if slot.0 == i {
                        node.image = h.clone();
                        vis.set_if_neq(Visibility::Inherited);
                        break;
                    }
                }
                uploaded += 1;
            }
            Err(_) => {
                if !c.failed {
                    c.failed = true;
                    m.dirty_map = true;
                }
            }
        }
    }
    if !c.loading() {
        m.tiles.rx = None;
    }
}

pub(super) fn move_box_m(m: &mut Menu, east: f64, north: f64, pipe: &place::Pipeline) {
    let (lat, lon) = m.box_at;
    m.centre_box(lat + north / M_PER_DEG, lon + east / (M_PER_DEG * lat.to_radians().cos()));
    refresh_fresh(m, pipe);
}

pub(super) fn pointer(m: &mut Menu, fx: f64, fy: f64, press: bool) {
    let Some(c) = &m.spot else { return };
    let size = c.view.size_px();
    let (px, py) = (fx * size, fy * size);
    if press {
        let (bx, by) = c.view.px_of(m.box_at.0, m.box_at.1);
        let half = m.size_m / 2.0 / tiles::metres_per_px(m.box_at.0, c.view.zoom);
        m.grab = Some(if (px - bx).abs() <= half && (py - by).abs() <= half { (bx - px, by - py) } else { (0.0, 0.0) });
    }
    let (ox, oy) = m.grab.unwrap_or((0.0, 0.0));
    let (lat, lon) = c.view.latlon_of(px + ox, py + oy);
    m.centre_box(lat, lon);
}

pub(super) fn box_rect(m: &Menu) -> Option<(f32, f32, f32)> {
    let c = m.spot.as_ref()?;
    let k = MAP_PX as f64 / c.view.size_px();
    let (x, y) = c.view.px_of(m.box_at.0, m.box_at.1);
    let side = m.size_m / tiles::metres_per_px(m.box_at.0, c.view.zoom) * k;
    Some(((x * k - side / 2.0) as f32, (y * k - side / 2.0) as f32, side as f32))
}

pub(super) fn drag_box(mouse: Res<ButtonInput<MouseButton>>, surf: Query<&RelativeCursorPosition, With<MapSurface>>, pipe: Res<SharedPipeline>, mut menu: ResMut<Menu>) {
    if menu.screen != Screen::Start {
        return;
    }
    if mouse.just_released(MouseButton::Left) && menu.grab.take().is_some() {
        refresh_fresh(&mut menu, &pipe.0);
    }
    let Ok(rel) = surf.single() else { return };
    let Some(n) = rel.normalized else { return };
    if !mouse.pressed(MouseButton::Left) || (menu.grab.is_none() && !(rel.cursor_over && mouse.just_pressed(MouseButton::Left))) {
        return;
    }
    let press = mouse.just_pressed(MouseButton::Left);
    if press && menu.search_focused {
        menu.search_focused = false;
        menu.dirty_ui = true;
    }
    pointer(&mut menu, n.x as f64 + 0.5, n.y as f64 + 0.5, press);
}

pub(super) fn update_box(menu: Res<Menu>, mut boxes: Query<&mut Node, With<BoxMarker>>) {
    let Some((l, t, s)) = box_rect(&menu) else { return };
    for mut n in &mut boxes {
        let (l, t, s) = (Val::Px(l), Val::Px(t), Val::Px(s));
        if n.left != l || n.top != t || n.width != s {
            n.left = l;
            n.top = t;
            n.width = s;
            n.height = s;
        }
    }
}
