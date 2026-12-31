// SPDX-License-Identifier: AGPL-3.0-or-later
mod hud;
mod instance;
#[cfg(test)]
mod preview;
use egui::{Context, Pos2, RawInput, Rect};
use glam::Vec2;
use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};
use vcity::{
    controls::{Action, Session},
    overlay::Overlay,
    render::{self, Renderer},
    street::{self, Fleet},
    view::View,
};
use vcity_sim::Sim;
use winit::{
    application::ApplicationHandler,
    dpi::LogicalSize,
    event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    keyboard::{KeyCode, PhysicalKey},
    window::{CursorIcon, Fullscreen, Window, WindowId},
};

fn assets() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let dir = exe.parent().ok_or("Kein Programmpfad")?;
    if dir.ends_with("Contents/MacOS") {
        return Ok(dir.join("../Resources/assets"));
    }
    Ok(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets"))
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let Some(_session_lock) = instance::acquire()? else {
        return Ok(());
    };
    let dir = assets()?;
    let read =
        |name: &str| std::fs::read_to_string(dir.join(name)).map_err(|e| format!("{name} · {e}"));
    let view = View::parse(&read("bridge.json")?)?;
    let sim = Sim::new(&read("traffic.json")?).map_err(|e| format!("traffic.json · {e}"))?;
    let fleet = Fleet::parse(&read("vehicles.json")?)?;
    let mut city =
        vcity_scenery::build(&read("city.json")?).map_err(|e| format!("city.json · {e}"))?;
    city.extend(street::roads(&view.road));
    let game = Session::new(view, sim);
    let mut app = App {
        game,
        fleet,
        city,
        display: None,
        last: Instant::now(),
        cursor: Vec2::ZERO,
        drag: None,
        hits: Default::default(),
        hidden: false,
        profile: std::env::var_os("VCITY_PROFILE").map(|_| Vec::with_capacity(360)),
    };
    EventLoop::new()?.run_app(&mut app)?;
    Ok(())
}

struct Display {
    window: Arc<Window>,
    gpu: wgpu::Instance,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    d: wgpu::Device,
    q: wgpu::Queue,
    renderer: Renderer,
    overlay: Overlay,
    ctx: Context,
}
impl Display {
    fn new(window: Arc<Window>, city: &[vcity_scenery::Part]) -> Result<Self, String> {
        let gpu = render::instance();
        let surface = gpu
            .create_surface(window.clone())
            .map_err(|e| e.to_string())?;
        let adapter = pollster::block_on(gpu.request_adapter(&wgpu::RequestAdapterOptions {
            compatible_surface: Some(&surface),
            ..Default::default()
        }))
        .map_err(|e| format!("Metal · {e}"))?;
        let (d, q) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
            .map_err(|e| format!("Metal · {e}"))?;
        let size = window.inner_size();
        let mut config = surface
            .get_default_config(&adapter, size.width.max(1), size.height.max(1))
            .ok_or("Kein Fensterformat")?;
        config.format = surface
            .get_capabilities(&adapter)
            .formats
            .iter()
            .copied()
            .find(wgpu::TextureFormat::has_srgb_suffix)
            .unwrap_or(config.format);
        config.present_mode = wgpu::PresentMode::Fifo;
        eprintln!(
            "vCity {} · {:?} · {} × {} · {:?} · {} Objekte",
            env!("CARGO_PKG_VERSION"),
            adapter.get_info().name,
            size.width,
            size.height,
            config.format,
            city.len()
        );
        surface.configure(&d, &config);
        let renderer = Renderer::new(&d, config.format, city);
        let overlay = Overlay::new(&d, config.format);
        Ok(Self {
            window,
            gpu,
            surface,
            config,
            d,
            q,
            renderer,
            overlay,
            ctx: Context::default(),
        })
    }
    fn scale(&self) -> f32 {
        (self.window.scale_factor() as f32)
            .min(self.config.width as f32 / hud::MIN_WIDTH)
            .min(self.config.height as f32 / hud::MIN_HEIGHT)
    }
    fn screen(&self) -> Vec2 {
        Vec2::new(self.config.width as f32, self.config.height as f32) / self.scale()
    }
    fn frame(&mut self, session: &Session, fleet: &Fleet, cursor: Vec2, hits: &mut hud::Hits) {
        use wgpu::CurrentSurfaceTexture::*;
        let frame = match self.surface.get_current_texture() {
            Success(f) | Suboptimal(f) => f,
            Timeout | Occluded => return,
            Lost | Outdated => {
                if let Ok(surface) = self.gpu.create_surface(self.window.clone()) {
                    self.surface = surface;
                }
                self.surface.configure(&self.d, &self.config);
                return;
            }
            Validation => {
                eprintln!("Ungültige Metal-Oberfläche");
                return;
            }
        };
        let view = frame.texture.create_view(&Default::default());
        let mut encoder = self.d.create_command_encoder(&Default::default());
        let moving = fleet.moving(&session.view.road, &session.game.sim, session.game.alpha);
        self.renderer
            .draw(&self.d, &self.q, &mut encoder, &view, &session.cam, &moving);
        let size = self.screen();
        let mut input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(size.x, size.y))),
            ..Default::default()
        };
        input
            .viewports
            .get_mut(&input.viewport_id)
            .unwrap()
            .native_pixels_per_point = Some(self.scale());
        let output = self
            .ctx
            .run_pass(input, |ctx| *hits = hud::paint(ctx, session, size, cursor));
        self.overlay
            .paint(&self.d, &self.q, &mut encoder, &view, &self.ctx, output);
        self.q.submit([encoder.finish()]);
        self.window.pre_present_notify();
        self.q.present(frame);
    }
}
enum Drag {
    Pan(Vec2),
    Orbit,
    Lane,
}
struct App {
    game: Session,
    fleet: Fleet,
    city: Vec<vcity_scenery::Part>,
    display: Option<Display>,
    last: Instant,
    cursor: Vec2,
    drag: Option<Drag>,
    hits: hud::Hits,
    hidden: bool,
    profile: Option<Vec<f32>>,
}
impl ApplicationHandler for App {
    fn resumed(&mut self, e: &ActiveEventLoop) {
        if self.display.is_some() {
            return;
        }
        let [w, h] = self.game.view.ui.window;
        let attr = Window::default_attributes()
            .with_title(format!(
                "vCity  {}  ·  Altstadtbrücke",
                env!("CARGO_PKG_VERSION")
            ))
            .with_inner_size(LogicalSize::new(w, h))
            .with_min_inner_size(LogicalSize::new(
                hud::MIN_WIDTH * 0.75,
                hud::MIN_HEIGHT * 0.75,
            ));
        let win = Arc::new(
            e.create_window(attr)
                .expect("Fenster konnte nicht geöffnet werden"),
        );
        self.display =
            Some(Display::new(win, &self.city).expect("Metal konnte nicht gestartet werden"));
        self.last = Instant::now();
    }
    fn window_event(&mut self, e: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let Some(d) = self.display.as_mut() else {
            return;
        };
        let screen = d.screen();
        let game = &mut self.game;
        // A sleeping window gets one redraw for input even when time is paused.
        if !matches!(event, WindowEvent::RedrawRequested) && !game.needs_frame() {
            self.last = Instant::now();
            d.window.request_redraw();
        }
        match event {
            WindowEvent::CloseRequested => e.exit(),
            WindowEvent::Focused(false) => {
                self.drag = None;
            }
            WindowEvent::Occluded(hidden) => {
                self.hidden = hidden;
                if !hidden {
                    d.window.request_redraw();
                }
                self.last = Instant::now();
            }
            WindowEvent::Resized(sz) if sz.width > 0 && sz.height > 0 => {
                d.config.width = sz.width;
                d.config.height = sz.height;
                d.surface.configure(&d.d, &d.config);
                self.drag = None;
            }
            WindowEvent::RedrawRequested
                if !self.hidden
                    && d.window.inner_size().width > 0
                    && d.window.inner_size().height > 0 =>
            {
                let now = Instant::now();
                let dt = (now - self.last).as_secs_f32();
                if let Some(samples) = &mut self.profile
                    && !game.game.paused
                    && !game.game.sim.finished()
                {
                    samples.push(dt * 1000.);
                    if samples.len() == 360 {
                        let data = &mut samples[60..];
                        data.sort_unstable_by(f32::total_cmp);
                        eprintln!(
                            "300 Bildintervalle · {} × {} · Median {:.2} ms · P95 {:.2} ms",
                            d.config.width,
                            d.config.height,
                            data[data.len() / 2],
                            data[data.len() * 95 / 100]
                        );
                        self.profile = None;
                    }
                }
                game.advance(dt);
                self.last = now;
                d.frame(game, &self.fleet, self.cursor, &mut self.hits);
            }
            WindowEvent::CursorMoved { position, .. } => {
                let prev = self.cursor;
                self.cursor = Vec2::new(position.x as f32, position.y as f32) / d.scale();
                match self.drag {
                    Some(Drag::Orbit) => {
                        game.manual();
                        game.cam.orbit((prev - self.cursor) * 0.32);
                    }
                    Some(Drag::Lane) => game.drag_lane(screen, self.cursor),
                    Some(Drag::Pan(_)) => {
                        game.manual();
                        game.cam.pan(
                            game.cam.ground(screen, prev) - game.cam.ground(screen, self.cursor),
                        );
                    }
                    None => {}
                }
                let icon = match self.hits.at(self.cursor) {
                    Some(Action::DragLane) => CursorIcon::Grab,
                    Some(Action::Block) => CursorIcon::Default,
                    Some(_) => CursorIcon::Pointer,
                    None if self.drag.is_some() => CursorIcon::Grabbing,
                    _ => CursorIcon::Default,
                };
                d.window.set_cursor(icon);
            }
            WindowEvent::MouseInput {
                button,
                state: ElementState::Pressed,
                ..
            } => match (button, self.hits.at(self.cursor)) {
                (MouseButton::Left, Some(action)) => {
                    if action == Action::DragLane {
                        self.drag = Some(Drag::Lane);
                    }
                    game.command(action)
                }
                (MouseButton::Left, None) => self.drag = Some(Drag::Pan(self.cursor)),
                (MouseButton::Right | MouseButton::Middle, None) => self.drag = Some(Drag::Orbit),
                _ => {}
            },
            WindowEvent::MouseInput {
                state: ElementState::Released,
                ..
            } => {
                if let Some(Drag::Pan(start)) = self.drag.take()
                    && start.distance(self.cursor) < 4.
                {
                    let p = game.cam.ground(screen, self.cursor);
                    let r = &game.view.road;
                    if p.x.abs() < r.halt_x
                        && (-r.halt_z..r.halt_z + game.game.sim.limits().max_lane as f32)
                            .contains(&p.z)
                    {
                        game.panel = true;
                        if !game.above {
                            game.command(Action::Above);
                        }
                    }
                }
            }
            WindowEvent::MouseWheel { delta, .. } if self.hits.at(self.cursor).is_none() => {
                let zoom = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y * 0.1,
                    MouseScrollDelta::PixelDelta(p) => p.y as f32 * 0.002,
                };
                let old = game.cam.ground(screen, self.cursor);
                game.command(Action::Zoom((-zoom).exp()));
                game.cam.pan(old - game.cam.ground(screen, self.cursor));
            }
            WindowEvent::PinchGesture { delta, .. } => {
                game.command(Action::Zoom((-delta as f32).exp()))
            }
            WindowEvent::RotationGesture { delta, .. } => game.command(Action::Rotate(delta)),
            WindowEvent::KeyboardInput { event: key, .. }
                if key.state == ElementState::Pressed && !key.repeat =>
            {
                if let PhysicalKey::Code(k) = key.physical_key {
                    use KeyCode::*;
                    let a = match k {
                        Space => Action::Play,
                        KeyR => Action::Restart,
                        KeyF | F11 => {
                            d.window.set_fullscreen(if d.window.fullscreen().is_some() {
                                None
                            } else {
                                Some(Fullscreen::Borderless(None))
                            });
                            return;
                        }
                        Enter | NumpadEnter => Action::Accept,
                        Escape => Action::Revert,
                        KeyH => Action::Home,
                        KeyT => Action::Above,
                        KeyQ => Action::Rotate(-15.),
                        KeyE => Action::Rotate(15.),
                        Digit1 | Digit2 | Digit3 | Digit4 => Action::Speed(
                            match k {
                                Digit1 => 0,
                                Digit2 => 1,
                                Digit3 => 2,
                                _ => 3,
                            }
                            .min(game.view.ui.speed.len() - 1),
                        ),
                        ArrowUp => Action::Green(1),
                        ArrowDown => Action::Green(-1),
                        ArrowLeft => Action::Lane(-1),
                        ArrowRight => Action::Lane(1),
                        _ => return,
                    };
                    game.command(a)
                }
            }
            _ => {}
        }
    }
    fn about_to_wait(&mut self, e: &ActiveEventLoop) {
        if let Some(d) = &self.display
            && !self.hidden
            && d.window.inner_size().width > 0
            && d.window.inner_size().height > 0
            && self.game.needs_frame()
        {
            let deadline = self.last + Duration::from_secs_f64(1. / 60.);
            if Instant::now() >= deadline {
                d.window.request_redraw();
                e.set_control_flow(ControlFlow::Wait);
            } else {
                e.set_control_flow(ControlFlow::WaitUntil(deadline));
            }
        } else {
            e.set_control_flow(ControlFlow::Wait)
        }
    }
}
