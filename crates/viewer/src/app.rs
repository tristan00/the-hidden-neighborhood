//! The window: look by dragging (or double-click to capture the mouse), WASD to move, Shift to run,
//! F walk/fly, Space and C up and down while flying, T top view, Esc to release the mouse or quit.
//! The title names the street and lot under the camera.

use crate::cam::Cam;
use crate::cfg::Cfg;
use crate::gpu::{self, Renderer};
use crate::map::{inside, line_near, Map};
use crate::mesh::Mesh;
use anyhow::{Context, Result};
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Instant;
use winit::application::ApplicationHandler;
use winit::event::{DeviceEvent, DeviceId, ElementState, KeyEvent, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{CursorGrabMode, Window, WindowId};

struct Gfx {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    renderer: Renderer,
}

struct App {
    map: Map,
    mesh: Mesh,
    cfg: Cfg,
    cam: Cam,
    fov: f64,
    gfx: Option<Gfx>,
    keys: HashSet<KeyCode>,
    drag: bool,
    captured: bool,
    last_click: Option<Instant>,
    last: Instant,
    walk: bool,
    title: String,
    err: Option<anyhow::Error>,
}

pub fn run(map: Map, mesh: Mesh, cfg: Cfg, cam: Cam, fov: f64) -> Result<()> {
    let el = EventLoop::new()?;
    el.set_control_flow(ControlFlow::Poll);
    let mut app = App::new(map, mesh, cfg, cam, fov);
    el.run_app(&mut app)?;
    match app.err {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

impl App {
    fn new(map: Map, mesh: Mesh, cfg: Cfg, cam: Cam, fov: f64) -> Self {
        App { map, mesh, cfg, cam, fov, gfx: None, keys: HashSet::new(), drag: false, captured: false, last_click: None, last: Instant::now(), walk: true, title: String::new(), err: None }
    }

    fn start(&mut self, el: &ActiveEventLoop) -> Result<()> {
        let attrs = Window::default_attributes().with_title("mapview").with_inner_size(winit::dpi::PhysicalSize::new(self.cfg.size[0], self.cfg.size[1]));
        let window = Arc::new(el.create_window(attrs)?);
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let surface = instance.create_surface(window.clone())?;
        let (adapter, device, queue) = pollster::block_on(gpu::device(&instance, Some(&surface)))?;
        let size = window.inner_size();
        let mut config = surface.get_default_config(&adapter, size.width.max(1), size.height.max(1)).context("the window's surface does not suit this adapter")?;
        let caps = surface.get_capabilities(&adapter);
        config.format = caps.formats.iter().copied().find(|f| f.add_srgb_suffix() == *f).unwrap_or(config.format);
        surface.configure(&device, &config);
        let renderer = Renderer::new(&device, config.format, self.cfg.msaa, self.cfg.shadow_map, self.cfg.shadow_offset as f32, &self.mesh);
        self.gfx = Some(Gfx { window, surface, device, queue, config, renderer });
        self.last = Instant::now();
        Ok(())
    }

    fn capture(&mut self, on: bool) {
        let Some(g) = &self.gfx else { return };
        if on {
            let grabbed = g.window.set_cursor_grab(CursorGrabMode::Locked).or_else(|_| g.window.set_cursor_grab(CursorGrabMode::Confined));
            self.captured = grabbed.is_ok();
        } else {
            let _ = g.window.set_cursor_grab(CursorGrabMode::None);
            self.captured = false;
        }
        g.window.set_cursor_visible(!self.captured);
    }

    /// mouse movement (pixels) turns the view
    fn look(&mut self, dx: f64, dy: f64) {
        self.cam.yaw = (self.cam.yaw + dx * self.cfg.look).rem_euclid(360.0);
        self.cam.pitch = (self.cam.pitch - dy * self.cfg.look).clamp(-self.cfg.max_pitch, self.cfg.max_pitch);
    }

    fn step(&mut self) {
        let dt = self.last.elapsed().as_secs_f64();
        self.last = Instant::now();
        self.advance(dt);
    }

    /// moves the camera for the keys held over `dt` seconds, and names where it is in the title
    fn advance(&mut self, dt: f64) {
        let run = self.keys.contains(&KeyCode::ShiftLeft) || self.keys.contains(&KeyCode::ShiftRight);
        let c = &self.cfg;
        let speed = match (self.walk && self.cam.top.is_none(), run) {
            (true, false) => c.walk_speed,
            (true, true) => c.run_speed,
            (false, false) => c.fly_speed,
            (false, true) => c.fly_run,
        };
        let y = self.cam.yaw.to_radians();
        let (fw, rt) = ([y.sin(), y.cos()], [y.cos(), -y.sin()]);
        let k = |code: KeyCode| if self.keys.contains(&code) { 1.0 } else { 0.0 };
        let (f, r) = (k(KeyCode::KeyW) - k(KeyCode::KeyS), k(KeyCode::KeyD) - k(KeyCode::KeyA));
        self.cam.x += (fw[0] * f + rt[0] * r) * speed * dt;
        self.cam.y += (fw[1] * f + rt[1] * r) * speed * dt;
        self.cam.ground = crate::map::ground(&self.map.terrain, [self.cam.x, self.cam.y]);
        if self.walk {
            self.cam.z = c.eye;
        } else {
            self.cam.z = (self.cam.z + (k(KeyCode::Space) - k(KeyCode::KeyC)) * speed * dt).max(c.near);
        }
        // title: the street nearest the camera and the lot it stands on
        let p = [self.cam.x, self.cam.y];
        let street = self.map.streets.iter().filter(|s| !s.name.is_empty()).filter_map(|s| line_near(&s.line, p).map(|(d, _, _)| (d, &s.name))).min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, n)| n.clone()).unwrap_or_default();
        let lot = self.map.lots.iter().find(|l| inside(&l.rings, p)).map(|l| format!(" · lot {} {}", l.id, l.land_use.trim())).unwrap_or_default();
        let mode = if self.cam.top.is_some() { "top" } else if self.walk { "walk" } else { "fly" };
        let title = format!("{} · {street}{lot} · {mode}", self.map.meta.label);
        if title != self.title {
            if let Some(g) = &self.gfx {
                g.window.set_title(&title);
            }
            self.title = title;
        }
    }

    fn frame(&mut self) {
        self.step();
        let Some(g) = &mut self.gfx else { return };
        let frame = match g.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(t) | wgpu::CurrentSurfaceTexture::Suboptimal(t) => t,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                g.surface.configure(&g.device, &g.config);
                return;
            }
            _ => return,
        };
        let view = frame.texture.create_view(&Default::default());
        let size = (g.config.width, g.config.height);
        let u = crate::uniforms(&self.cfg, &self.cam, size, self.fov);
        g.renderer.draw(&g.device, &g.queue, &view, size, &u);
        g.queue.present(frame);
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.gfx.is_none() {
            if let Err(e) = self.start(el) {
                self.err = Some(e);
                el.exit();
            }
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::Resized(s) => {
                if let Some(g) = &mut self.gfx {
                    g.config.width = s.width.max(1);
                    g.config.height = s.height.max(1);
                    g.surface.configure(&g.device, &g.config);
                }
            }
            WindowEvent::KeyboardInput { event: KeyEvent { physical_key: PhysicalKey::Code(code), state, repeat, .. }, .. } => {
                if state == ElementState::Pressed {
                    self.keys.insert(code);
                    if !repeat {
                        match code {
                            KeyCode::KeyF => {
                                self.walk = !self.walk;
                            }
                            KeyCode::KeyT => {
                                self.cam.top = if self.cam.top.is_some() { None } else { Some(self.cfg.top_span) };
                            }
                            KeyCode::Escape => {
                                if self.captured {
                                    self.capture(false);
                                } else {
                                    el.exit();
                                }
                            }
                            _ => {}
                        }
                    }
                } else {
                    self.keys.remove(&code);
                }
            }
            WindowEvent::Focused(false) => {
                self.keys.clear();
                self.drag = false;
            }
            WindowEvent::MouseInput { state, button: MouseButton::Left, .. } => {
                if state == ElementState::Pressed {
                    let now = Instant::now();
                    if self.last_click.is_some_and(|t| now.duration_since(t).as_secs_f64() <= self.cfg.double_click) {
                        let on = !self.captured;
                        self.capture(on);
                        self.last_click = None;
                    } else {
                        self.last_click = Some(now);
                    }
                    self.drag = true;
                } else {
                    self.drag = false;
                }
            }
            WindowEvent::RedrawRequested => self.frame(),
            _ => {}
        }
    }

    fn device_event(&mut self, _: &ActiveEventLoop, _: DeviceId, event: DeviceEvent) {
        if let DeviceEvent::MouseMotion { delta } = event {
            if self.drag || self.captured {
                self.look(delta.0, delta.1);
            }
        }
    }

    fn about_to_wait(&mut self, _: &ActiveEventLoop) {
        if let Some(g) = &self.gfx {
            g.window.request_redraw();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> App {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../defs");
        let (cfg, _) = crate::cfg::load(&root).unwrap();
        let mut map = Map::default();
        map.meta.label = "test".into();
        map.streets.push(crate::map::Street { name: "Test Street".into(), class: "residential".into(), line: vec![[-50.0, 0.0], [50.0, 0.0]] });
        map.lots.push(crate::map::Lot { id: 7, rings: vec![vec![[0.0, 5.0], [20.0, 5.0], [20.0, 25.0], [0.0, 25.0], [0.0, 5.0]]], land_use: "HOUSE".into() });
        App::new(map, Mesh::default(), cfg, Cam { x: 0.0, y: 0.0, z: 0.0, ground: 0.0, yaw: 0.0, pitch: 0.0, top: None }, 70.0)
    }

    #[test]
    fn keys_move_along_the_view_and_title_names_the_place() {
        let mut a = app();
        // walking north (yaw 0) for 2 s at walking speed
        a.keys.insert(KeyCode::KeyW);
        a.advance(2.0);
        assert!((a.cam.y - 2.0 * a.cfg.walk_speed).abs() < 1e-9 && a.cam.x.abs() < 1e-9);
        assert_eq!(a.cam.z, a.cfg.eye);
        // running east after turning right by mouse
        a.keys.clear();
        a.look(90.0 / a.cfg.look, 0.0);
        assert!((a.cam.yaw - 90.0).abs() < 1e-9);
        a.keys.extend([KeyCode::KeyW, KeyCode::ShiftLeft]);
        a.advance(1.0);
        assert!((a.cam.x - a.cfg.run_speed).abs() < 1e-9);
        // into the lot: the title names the street and the lot
        a.keys.clear();
        a.cam.y = 10.0;
        a.advance(0.0);
        assert!(a.title.contains("Test Street") && a.title.contains("lot 7 HOUSE") && a.title.contains("walk"), "{}", a.title);
        // flying: Space climbs, C descends, never below the near plane
        a.walk = false;
        a.keys.insert(KeyCode::Space);
        a.advance(1.0);
        assert!((a.cam.z - (a.cfg.eye + a.cfg.fly_speed)).abs() < 1e-9);
        a.keys.clear();
        a.keys.insert(KeyCode::KeyC);
        a.advance(100.0);
        assert_eq!(a.cam.z, a.cfg.near);
        // looking up stops at the pitch limit
        a.look(0.0, -1e6);
        assert_eq!(a.cam.pitch, a.cfg.max_pitch);
    }
}
