//! urban: the game's menu. The title screen lists the places built and their saves and starts a
//! play run in the viewer (mapview); a new place is picked on a map of tiles and built in the
//! background (mapmaker build), its progress followed; scenarios run in the sim.
//!
//! urban [--tour DIR]   (--tour: a screenshot of each screen into DIR, then quit)
//!
//! def.rs the values; widgets.rs buttons, choices and fields; skyline.rs the title's picture;
//! screens.rs the title and run screens; picker.rs and tiles.rs the location picker; launch.rs
//! the programs it starts.

mod def;
mod launch;
mod picker;
mod screens;
mod skyline;
mod tiles;
mod widgets;

use anyhow::Result;
use bevy::app::{AppExit, ScheduleRunnerPlugin};
use bevy::camera::RenderTarget;
use bevy::prelude::*;
use bevy::render::render_resource::{TextureFormat, TextureUsages};
use bevy::render::view::screenshot::{save_to_disk, Screenshot, ScreenshotCaptured};
use bevy::window::{ExitCondition, WindowResolution};
use bevy::winit::WinitPlugin;
use def::MenuDef;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use widgets::{Field, Focus, Icons, MenuFonts, Widget};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Screen {
    Title,
    Picker,
    Run,
}

/// the root node of the screen shown
#[derive(Component)]
pub struct Root;

#[derive(Resource)]
pub struct Menu {
    pub root: PathBuf,
    pub screen: Screen,
    pub dirty: bool,
    pub builds: Vec<launch::Build>,
    pub place: usize,
    pub species: Vec<String>,
    pub kind: usize,
    pub saves: Vec<(String, f64)>,
    pub saves_folder: String,
    pub scenario: usize,
    pub status: String,
    pub run: Option<launch::Run>,
    pub pick: picker::Pick,
    pub skyline: Handle<Image>,
    pub icons: Icons,
}

impl Menu {
    /// updates species and saves for the currently selected place without rescanning every build on disk
    fn select_place(&mut self) {
        self.place = self.place.min(self.builds.len().saturating_sub(1));
        let dir = self.builds.get(self.place).map(|b| b.dir.clone());
        self.species = dir.as_ref().map(|p| launch::species(p)).unwrap_or_default();
        self.kind = self.kind.min(self.species.len().saturating_sub(1));
        self.saves = dir.as_ref().map(|p| launch::saves(p, &self.saves_folder)).unwrap_or_default();
        self.dirty = true;
    }
    /// rescans built places on disk and optionally focuses `select_dir` (e.g. a freshly built place)
    fn refresh(&mut self, d: &MenuDef, select_dir: Option<&std::path::Path>) {
        self.builds = launch::builds(&self.root.join(&d.builds));
        if let Some(target) = select_dir {
            if let Some(idx) = self.builds.iter().position(|b| b.dir == target) {
                self.place = idx;
                self.kind = 0;
            }
        }
        self.select_place();
    }
    fn chosen(&self) -> Option<&launch::Build> {
        self.builds.get(self.place)
    }
    /// returns to the title screen, cancelling any active background run and selecting a finished build
    fn return_to_title(&mut self, d: &MenuDef) {
        let finished_out = self.run.as_ref().filter(|r| r.done == Some(true)).and_then(|r| r.out.clone());
        if let Some(r) = self.run.as_mut() {
            r.cancel();
        }
        self.screen = Screen::Title;
        self.status.clear();
        self.refresh(d, finished_out.as_deref());
    }
}

/// a play run of a built place in the viewer, left to run on its own
fn play(dir: &std::path::Path, kind: Option<&str>, load: Option<&str>) -> Result<()> {
    let mut args = vec![dir.to_string_lossy().into_owned()];
    if let Some(k) = kind {
        args.extend(["--as".to_string(), k.to_string()]);
    }
    if let Some(s) = load {
        args.extend(["--load".to_string(), s.to_string()]);
    }
    std::process::Command::new(launch::exe("mapview")?).args(args).spawn()?;
    Ok(())
}

/// what a press or a choice does
fn act(d: &MenuDef, menu: &mut Menu, focus: &Focus, fields: &[(String, String)], exit: &mut MessageWriter<AppExit>) -> Result<()> {
    for (id, at) in &focus.chosen {
        match id.as_str() {
            "place" => {
                menu.place = *at;
                menu.kind = 0;
                menu.select_place();
            }
            "as" => menu.kind = *at,
            "scenario" => menu.scenario = *at,
            "preset" => {
                menu.pick.preset = *at;
                if let Some((name, lat, lon)) = menu.pick.presets.get(*at).cloned() {
                    let (x, y) = map::proj::merc(lat, lon);
                    (menu.pick.centre, menu.pick.pin, menu.status) = ([x, y], [x, y], name);
                }
            }
            "size" => menu.pick.half = *at,
            _ => {}
        }
    }
    for id in &focus.pressed {
        let chosen = menu.chosen().cloned();
        let dir = chosen.as_ref().map(|b| b.dir.clone());
        match id.as_str() {
            "play" => {
                if let Some(b) = &chosen {
                    play(&b.dir, menu.species.get(menu.kind).map(String::as_str), None)?;
                    menu.status = format!("Launching {}…", b.display_name());
                }
            }
            "run" => {
                if let (Some(b), Some(name)) = (&chosen, sim::replay::scenario::ALL.get(menu.scenario)) {
                    let args = vec![b.dir.to_string_lossy().into_owned(), "--scenario".into(), name.to_string()];
                    menu.run = Some(launch::Run::start(&format!("Scenario {} — {}", launch::title_case(name), b.display_name()), "sim", &args, None)?);
                    menu.status.clear();
                    (menu.screen, menu.dirty) = (Screen::Run, true);
                }
            }
            "new" => {
                menu.status.clear();
                (menu.screen, menu.dirty) = (Screen::Picker, true);
            }
            "quit" => {
                exit.write(AppExit::Success);
            }
            "search" | "address" => {
                let address = fields.iter().find(|f| f.0 == "address").map(|f| f.1.clone()).unwrap_or_default();
                if !address.trim().is_empty() {
                    picker::search(menu, address);
                }
            }
            "build" => {
                let (lat, lon) = menu.pick.latlon();
                let half = d.halves.get(menu.pick.half).copied().unwrap_or_default();
                let out = menu.root.join(&d.builds).join(format!("{lat:.4}_{lon:.4}_{half:.0}"));
                let args: Vec<String> = vec!["build".into(), lat.to_string(), lon.to_string(), "--half".into(), half.to_string(), "--out".into(), out.to_string_lossy().into_owned(), "--progress".into()];
                menu.run = Some(launch::Run::start(&format!("building {lat:.5}, {lon:.5} ({half:.0} m)"), "mapmaker", &args, Some(out))?);
                menu.status.clear();
                (menu.screen, menu.dirty) = (Screen::Run, true);
            }
            "play_built" => {
                if let Some(out) = menu.run.as_ref().and_then(|r| r.out.clone()) {
                    // never pass a stale species from a previously selected region to a newly built place
                    play(&out, None, None)?;
                    let name = out.file_name().map_or_else(|| out.display().to_string(), |n| n.to_string_lossy().into_owned());
                    menu.status = format!("Launching {name}…");
                }
            }
            "cancel" => {
                if let Some(r) = menu.run.as_mut() {
                    r.cancel();
                    menu.dirty = true;
                }
            }
            "back" => {
                menu.return_to_title(d);
            }
            s => {
                if let (Some(slot), Some(dir)) = (s.strip_prefix("load:"), &dir) {
                    play(dir, menu.species.get(menu.kind).map(String::as_str), Some(slot))?;
                    menu.status = format!("Loading save {slot}…");
                }
            }
        }
    }
    Ok(())
}

fn act_system(
    d: Res<MenuDef>,
    keys: Res<ButtonInput<KeyCode>>,
    mut menu: ResMut<Menu>,
    mut focus: ResMut<Focus>,
    widgets: Query<(&Widget, Option<&Field>)>,
    mut exit: MessageWriter<AppExit>,
) {
    if keys.just_pressed(KeyCode::Escape) && menu.screen != Screen::Title {
        // if typing in a text field (e.g. address search), Escape blurs the field first before leaving the screen
        let editing = widgets.iter().any(|(w, f)| f.is_some() && w.order == focus.at);
        if editing {
            if let Some((w, _)) = widgets.iter().find(|(w, _)| w.id == "build") {
                focus.at = w.order;
                return;
            }
        }
        menu.return_to_title(&d);
        return;
    }
    if focus.pressed.is_empty() && focus.chosen.is_empty() {
        return;
    }
    let f: Vec<(String, String)> = widgets.iter().filter_map(|(w, f)| f.map(|f| (w.id.clone(), f.text.clone()))).collect();
    if let Err(e) = act(&d, &mut menu, &focus, &f, &mut exit) {
        menu.status = format!("{e:#}");
    }
}

/// the shown screen drawn again when it changed, preserving focus when staying on the same screen
fn redraw(
    mut commands: Commands,
    d: Res<MenuDef>,
    fonts: Res<MenuFonts>,
    mut menu: ResMut<Menu>,
    roots: Query<Entity, With<Root>>,
    mut focus: ResMut<Focus>,
    mut last_screen: Local<Option<Screen>>,
) {
    if !menu.dirty {
        return;
    }
    menu.dirty = false;
    for e in &roots {
        commands.entity(e).despawn();
    }
    if *last_screen != Some(menu.screen) {
        focus.at = 0;
        *last_screen = Some(menu.screen);
    }
    match menu.screen {
        Screen::Title => screens::title(&mut commands, &d, &fonts, &menu.icons, &menu, menu.skyline.clone()),
        Screen::Picker => picker::spawn(&mut commands, &d, &fonts, &menu.icons, &menu),
        Screen::Run => screens::run(&mut commands, &d, &fonts, &menu.icons, &menu, menu.skyline.clone()),
    }
}

#[derive(Resource)]
struct HeadlessTarget(Handle<Image>);

/// the screenshot tour: each screen held, shot, then the next; quit after the last
#[derive(Resource)]
struct Tour {
    dir: PathBuf,
    at: usize,
    frames: u32,
    shooting: bool,
    pending: Arc<AtomicUsize>,
}

const TOUR: [Screen; 3] = [Screen::Title, Screen::Picker, Screen::Run];

fn tour(
    mut commands: Commands,
    d: Res<MenuDef>,
    target: Option<Res<HeadlessTarget>>,
    mut t: ResMut<Tour>,
    mut menu: ResMut<Menu>,
    mut exit: MessageWriter<AppExit>,
) {
    // wait until the in-flight screenshot finishes writing before advancing to the next screen
    if t.shooting {
        if t.pending.load(Ordering::Acquire) > 0 {
            return;
        }
        t.shooting = false;
        t.at += 1;
        t.frames = 0;
        if let Some(next) = TOUR.get(t.at) {
            (menu.screen, menu.dirty) = (*next, true);
        } else {
            exit.write(AppExit::Success);
        }
        return;
    }
    let Some(&s) = TOUR.get(t.at) else {
        exit.write(AppExit::Success);
        return;
    };
    t.frames += 1;
    if t.frames < d.tour_frames {
        return;
    }
    let out = t.dir.join(format!("{s:?}.png").to_lowercase());
    if let Some(tgt) = target.as_deref() {
        let pend = t.pending.clone();
        pend.fetch_add(1, Ordering::AcqRel);
        t.shooting = true;
        commands.spawn(Screenshot::image(tgt.0.clone())).observe(move |shot: On<ScreenshotCaptured>| {
            if let Ok(img) = shot.image.clone().try_into_dynamic() {
                let _ = img.to_rgb8().save(&out);
            }
            pend.fetch_sub(1, Ordering::AcqRel);
        });
    } else {
        commands.spawn(Screenshot::primary_window()).observe(save_to_disk(out));
        t.at += 1;
        t.frames = 0;
        if let Some(next) = TOUR.get(t.at) {
            (menu.screen, menu.dirty) = (*next, true);
        }
    }
}

fn picker_shown(menu: Res<Menu>) -> bool {
    menu.screen == Screen::Picker
}

fn main() -> Result<()> {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let root = std::env::var_os("MAPMAKER_ROOT").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
    map::defs::init(&root);
    let d = def::load()?;
    let headless = argv.iter().any(|a| a == "--headless");
    let tour_dir = argv.iter().position(|a| a == "--tour").map(|i| PathBuf::from(argv.get(i + 1).cloned().unwrap_or_default()));
    if headless && tour_dir.is_none() {
        anyhow::bail!("--headless requires --tour DIR");
    }
    let mut app = App::new();
    if headless {
        let plugins = DefaultPlugins
            .set(WindowPlugin { primary_window: None, exit_condition: ExitCondition::DontExit, ..default() })
            .disable::<WinitPlugin>();
        app.add_plugins((plugins, ScheduleRunnerPlugin::run_loop(std::time::Duration::ZERO)));
    } else {
        let window = Window { title: d.title.clone(), resolution: WindowResolution::new(d.window[0], d.window[1]), ..default() };
        app.add_plugins(DefaultPlugins.set(WindowPlugin { primary_window: Some(window), ..default() }));
    }
    let (skyline, icons, fonts) = {
        let mut imgs = app.world_mut().resource_mut::<Assets<Image>>();
        let sky = imgs.add(skyline::image(&d));
        let ic = Icons::new(&d, &mut imgs);
        let mut f_assets = app.world_mut().resource_mut::<Assets<Font>>();
        let mf = MenuFonts::load(&mut f_assets);
        (sky, ic, mf)
    };
    let saves_folder = map::defs::load::<toml::Value>("render/play").ok().and_then(|v| v.get("saves").and_then(|s| s.as_str()).map(str::to_string)).unwrap_or_default();
    let mut menu = Menu { root: root.clone(), screen: Screen::Title, dirty: true, builds: vec![], place: 0, species: vec![], kind: 0, saves: vec![], saves_folder, scenario: 0, status: String::new(), run: None, pick: picker::Pick::new(&d), skyline, icons };
    menu.refresh(&d, None);
    let fetcher = tiles::Fetcher::new(&d, &root);
    app.insert_resource(ClearColor(Color::srgb_u8(8, 11, 18)))
        .insert_resource(menu)
        .insert_resource(fonts)
        .insert_resource(picker::TileImages { fetcher, images: Default::default(), shown: vec![] })
        .insert_resource(d.clone())
        .init_resource::<Focus>();
    if headless {
        let size = d.window;
        app.add_systems(Startup, move |mut commands: Commands, mut images: ResMut<Assets<Image>>| {
            let mut img = Image::new_target_texture(size[0], size[1], TextureFormat::Rgba8UnormSrgb, None);
            img.texture_descriptor.usage |= TextureUsages::COPY_SRC;
            let h = images.add(img);
            commands.insert_resource(HeadlessTarget(h.clone()));
            commands.spawn((Camera2d, IsDefaultUiCamera, RenderTarget::Image(h.into())));
        });
    } else {
        app.add_systems(Startup, |mut commands: Commands| {
            commands.spawn(Camera2d);
        });
    }
    app.add_systems(Update, (widgets::input, act_system, redraw, picker::update.run_if(picker_shown), screens::follow).chain());
    if let Some(dir) = tour_dir {
        std::fs::create_dir_all(&dir)?;
        app.insert_resource(Tour { dir, at: 0, frames: 0, shooting: false, pending: Arc::new(AtomicUsize::new(0)) }).add_systems(Update, tour);
    }
    app.run();
    Ok(())
}
