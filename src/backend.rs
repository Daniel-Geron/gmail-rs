//! Minimal native runner: winit window + egui-winit input + CPU rendering via softbuffer (GDI).
//! Replaces eframe so that no OpenGL/Direct3D driver gets loaded into the process.

use crate::raster::{self, Textures};
use egui::{ViewportBuilder, ViewportId};
use std::num::NonZeroU32;
use std::rc::Rc;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::window::{Window, WindowId};
use std::sync::atomic::AtomicIsize;

/// The main window, for owner-drawn Windows dialogs (file pickers).
pub static HWND: AtomicIsize = AtomicIsize::new(0);

pub trait App {
    /// Non-UI work (draining channels, timers). Called before every `ui`.
    fn logic(&mut self, ctx: &egui::Context);
    fn ui(&mut self, ui: &mut egui::Ui);
    fn on_exit(&mut self) {}
}

enum UserEvent {
    Repaint(Duration),
}

struct Gfx {
    window: Rc<Window>,
    surface: softbuffer::Surface<Rc<Window>, Rc<Window>>,
    state: egui_winit::State,
    info: egui::ViewportInfo,
}

struct Runner<A: App, F: FnOnce(&egui::Context) -> A> {
    ctx: egui::Context,
    builder: ViewportBuilder,
    make: Option<F>,
    app: Option<A>,
    gfx: Option<Gfx>,
    textures: Textures,
    next_repaint: Option<Instant>,
    clear_color: u32,
    script: Option<Script>,
}

/// For automated testing only: `GM_SCRIPT="secs:step;secs:step;..."` feeds input to the UI at
/// those times (seconds after start), since synthetic clicks from another process don't reach
/// an unfocused window. Steps: `c:x,y` click, `r:x,y` right click, `m:x,y` move, `w:dy` wheel
/// (points), `d:x,y` / `u:x,y` press / let go (for drags), `k:Key` or `k:ctrl+Key` key press, `t:text` typing, `q` quit. Every step is
/// written to `GM_SCRIPT_LOG` (if set) with the time it ran, to line screenshots up with.
/// Also `s:name` (the window-less test in shots.rs saves a picture), `b:back` / `b:forward`
/// (the mouse's side buttons), `k:shift+Key`.
pub struct Script {
    start: Instant,
    steps: std::collections::VecDeque<(f64, String)>,
    release: Option<(egui::Pos2, egui::PointerButton)>,
    /// Ctrl, Shift or Alt are down
    held: bool,
    log: Option<std::path::PathBuf>,
    /// a picture asked for by `s:name`
    pub shot: Option<String>,
    /// `q` was reached
    pub quit: bool,
}

impl Script {
    pub fn from_env() -> Option<Script> {
        let v = std::env::var("GM_SCRIPT").ok()?;
        let steps = v
            .split(';')
            .filter_map(|s| {
                let (t, step) = s.trim().split_once(':')?;
                Some((t.trim().parse::<f64>().ok()?, step.to_string()))
            })
            .collect();
        Some(Script { start: Instant::now(), steps, release: None, held: false, log: std::env::var_os("GM_SCRIPT_LOG").map(Into::into), shot: None, quit: false })
    }

    pub fn pending(&self) -> bool {
        !self.steps.is_empty() || self.release.is_some() || self.held
    }

    /// Adds this frame's scripted events; true while more are to come.
    pub fn feed(&mut self, ev: &mut Vec<egui::Event>) -> bool {
        use egui::{Event, Modifiers, PointerButton, pos2};
        if let Some((p, b)) = self.release.take() {
            ev.push(Event::PointerButton { pos: p, button: b, pressed: false, modifiers: Modifiers::NONE });
            return self.pending();
        }
        if std::mem::take(&mut self.held) {
            ev.push(Event::ModifiersChanged(Modifiers::NONE));
        }
        let now = self.start.elapsed().as_secs_f64();
        if let Some((t, _)) = self.steps.front() {
            if *t <= now {
                let (_, step) = self.steps.pop_front().unwrap();
                if let Some(path) = &self.log {
                    use std::io::Write;
                    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
                        let _ = writeln!(f, "{now:.2} {step}");
                    }
                }
                let (kind, arg) = step.split_once(':').unwrap_or((step.as_str(), ""));
                let xy = || {
                    let mut it = arg.split(',').filter_map(|n| n.trim().parse::<f32>().ok());
                    pos2(it.next().unwrap_or(0.0), it.next().unwrap_or(0.0))
                };
                match kind {
                    "c" | "r" => {
                        let p = xy();
                        let b = if kind == "c" { PointerButton::Primary } else { PointerButton::Secondary };
                        ev.push(Event::PointerMoved(p));
                        ev.push(Event::PointerButton { pos: p, button: b, pressed: true, modifiers: Modifiers::NONE });
                        self.release = Some((p, b));
                    }
                    "m" => ev.push(Event::PointerMoved(xy())),
                    // press and hold / let go (drags: `d`, then `m` steps, then `u`)
                    "d" | "u" => {
                        let p = xy();
                        ev.push(Event::PointerMoved(p));
                        ev.push(Event::PointerButton { pos: p, button: PointerButton::Primary, pressed: kind == "d", modifiers: Modifiers::NONE });
                    }
                    "w" => ev.push(Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta: egui::vec2(0.0, arg.parse().unwrap_or(0.0)),
                        phase: egui::TouchPhase::Move,
                        source: egui::MouseWheelSource::Unknown,
                        modifiers: Modifiers::NONE,
                    }),
                    "k" => {
                        ev.extend(key_events(arg));
                        self.held = arg.contains('+');
                    }
                    "t" => ev.push(Event::Text(arg.to_string())),
                    // Ctrl+V: text, or files copied in Explorer
                    "p" => ev.push(Event::Paste(arg.replace("\\n", "\n"))),
                    "f" => PASTED.lock().unwrap_or_else(|e| e.into_inner()).extend(arg.split('|').map(Into::into)),
                    // a letter after another, all in one frame (a busy PC)
                    "l" => ev.extend(arg.chars().map(|c| Event::Text(c.to_string()))),
                    "s" => self.shot = Some(arg.to_string()),
                    "b" => {
                        let b = if arg == "forward" { PointerButton::Extra2 } else { PointerButton::Extra1 };
                        for pressed in [true, false] {
                            ev.push(Event::PointerButton { pos: egui::Pos2::ZERO, button: b, pressed, modifiers: Modifiers::NONE });
                        }
                    }
                    "q" => self.quit = true,
                    _ => {}
                }
            }
        }
        self.pending()
    }
}

/// A key for a test, also "ctrl+shift+Num7": pressed and let go. (Ctrl and the like stay down.)
pub fn key_events(name: &str) -> Vec<egui::Event> {
    use egui::{Event, Modifiers};
    let mut ev = vec![];
    let (mut mods, mut name) = (Modifiers::NONE, name);
    while let Some((m, rest)) = name.split_once('+').filter(|x| !x.1.is_empty()) {
        match m {
            "ctrl" => (mods.ctrl, mods.command) = (true, true),
            "shift" => mods.shift = true,
            "alt" => mods.alt = true,
            _ => break,
        }
        name = rest;
    }
    if mods.any() {
        ev.push(Event::ModifiersChanged(mods));
    }
    // (Windows' copy and cut come as events of their own)
    match (name, mods.command && !mods.shift) {
        ("C", true) => ev.push(Event::Copy),
        ("X", true) => ev.push(Event::Cut),
        _ => {}
    }
    let key = egui::Key::from_name(name.strip_prefix("Num").unwrap_or(name)).unwrap_or_else(|| panic!("no such key: {name:?}"));
    for pressed in [true, false] {
        ev.push(Event::Key { key, physical_key: Some(key), pressed, repeat: false, modifiers: mods });
    }
    ev
}

static PASTED: std::sync::Mutex<Vec<std::path::PathBuf>> = std::sync::Mutex::new(vec![]);

/// Files copied in Explorer that were pasted since last asked (egui knows only text and pictures).
pub fn pasted_files() -> Vec<std::path::PathBuf> {
    std::mem::take(&mut *PASTED.lock().unwrap_or_else(|e| e.into_inner()))
}

/// Ctrl+V or Shift+Insert, whatever the keyboard's language is.
fn is_paste(k: &winit::event::KeyEvent) -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL, VK_MENU, VK_SHIFT};
    use winit::keyboard::{KeyCode, PhysicalKey};
    let down = |vk: u16| unsafe { GetKeyState(vk as i32) } < 0;
    let (ctrl, shift, alt) = (down(VK_CONTROL), down(VK_SHIFT), down(VK_MENU));
    k.state.is_pressed() && !k.repeat && !alt && match k.physical_key {
        PhysicalKey::Code(KeyCode::KeyV) => ctrl && !shift,
        PhysicalKey::Code(KeyCode::Insert) => shift && !ctrl,
        _ => false,
    }
}

pub fn run<A: App, F: FnOnce(&egui::Context) -> A>(builder: ViewportBuilder, make: F) -> Result<(), String> {
    let builder = test_placement(builder);
    let event_loop = EventLoop::<UserEvent>::with_user_event()
        .build()
        .map_err(|e| e.to_string())?;
    let ctx = egui::Context::default();
    let proxy: EventLoopProxy<UserEvent> = event_loop.create_proxy();
    ctx.set_request_repaint_callback(move |info| {
        let _ = proxy.send_event(UserEvent::Repaint(info.delay));
    });
    // Short fades for popups, menus, dropdowns, dialogs and the sidebar (see anim.rs). Kept
    // brief so they never get in the way, and frames are only drawn while one runs.
    ctx.all_styles_mut(|s| s.animation_time = crate::anim::DUR);
    crate::motion::init();
    // Draw circles as real geometry instead of sampling pre-rasterized discs from the atlas.
    ctx.tessellation_options_mut(|o| o.prerasterized_discs = false);
    let mut runner = Runner {
        ctx,
        builder,
        make: Some(make),
        app: None,
        gfx: None,
        textures: Textures::default(),
        next_repaint: None,
        clear_color: 0,
        script: Script::from_env(),
    };
    event_loop.run_app(&mut runner).map_err(|e| e.to_string())
}

impl<A: App, F: FnOnce(&egui::Context) -> A> Runner<A, F> {
    fn paint(&mut self) {
        let (Some(gfx), Some(app)) = (self.gfx.as_mut(), self.app.as_mut()) else { return };
        let window = gfx.window.clone();
        egui_winit::update_viewport_info(&mut gfx.info, &self.ctx, &window, false);
        let mut raw = gfx.state.take_egui_input(&window);
        if let Some(s) = self.script.as_mut() {
            if s.quit {
                crate::sys::quit();
            }
            if s.feed(&mut raw.events) {
                // keep frames coming so later steps run on time
                self.next_repaint = Some(Instant::now() + Duration::from_millis(50));
            }
            raw.focused = true;
        }
        raw.viewports.insert(ViewportId::ROOT, gfx.info.clone());

        let t_ui = Instant::now();
        let mut full = self.ctx.run_ui(raw, |ui| {
            app.logic(ui.ctx());
            app.ui(ui);
            // RustCord's motion: buttons dip while pressed, popups/menus/dialogs ease in and out
            crate::press::end_frame(ui.ctx());
            crate::motion::end_frame(ui.ctx());
        });

        gfx.state.handle_platform_output(&window, full.platform_output);
        let mut repaint_delay = Duration::MAX;
        for (id, out) in full.viewport_output {
            if id != ViewportId::ROOT {
                continue;
            }
            let mut actions = vec![];
            egui_winit::process_viewport_commands(&self.ctx, &mut gfx.info, out.commands, &window, &mut actions);
            repaint_delay = out.repaint_delay;
        }

        for (id, deltas) in &full.textures_delta.set {
            for delta in deltas {
                self.textures.set(*id, delta);
            }
        }

        let ui_time = t_ui.elapsed();
        let t0 = Instant::now();
        let mut tess_time = Duration::ZERO;
        let size = window.inner_size();
        if let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) {
            let tt = Instant::now();
            let prims = self.ctx.tessellate(full.shapes, full.pixels_per_point);
            tess_time = tt.elapsed();
            if gfx.surface.resize(w, h).is_ok() {
                if let Ok(mut buf) = gfx.surface.buffer_mut() {
                    raster::paint_frame(&mut buf, size.width as usize, size.height as usize, self.clear_color, &mut self.textures, &prims, full.pixels_per_point);
                    let _ = buf.present();
                }
            }
        }

        if std::env::var_os("GM_TRACE").is_some() {
            use std::io::Write;
            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(crate::config::data_dir().join("trace.log")) {
                let _ = writeln!(f, "{}x{} ui {:?} tess {:?} raster+present {:?}", size.width, size.height, ui_time, tess_time, t0.elapsed() - tess_time);
            }
        }
        for id in &full.textures_delta.free {
            self.textures.free(*id);
        }
        full.textures_delta.clear();

        if repaint_delay.is_zero() {
            window.request_redraw();
        } else if repaint_delay < Duration::from_secs(3600 * 24) {
            let t = Instant::now() + repaint_delay;
            self.next_repaint = Some(self.next_repaint.map_or(t, |n| n.min(t)));
        }
    }
}

impl<A: App, F: FnOnce(&egui::Context) -> A> ApplicationHandler<UserEvent> for Runner<A, F> {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.gfx.is_some() {
            return;
        }
        let window = match egui_winit::create_window(&self.ctx, el, &self.builder) {
            Ok(w) => Rc::new(w),
            Err(e) => {
                eprintln!("failed to create window: {e}");
                el.exit();
                return;
            }
        };
        let context = softbuffer::Context::new(window.clone()).expect("softbuffer context");
        let surface = softbuffer::Surface::new(&context, window.clone()).expect("softbuffer surface");
        let state = egui_winit::State::new(
            self.ctx.clone(),
            ViewportId::ROOT,
            el,
            Some(window.scale_factor() as f32),
            window.theme(),
            Some(8192),
        );
        let mut info = egui::ViewportInfo::default();
        egui_winit::update_viewport_info(&mut info, &self.ctx, &window, true);
        if let Some(make) = self.make.take() {
            self.app = Some(make(&self.ctx));
        }
        {
            use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
            if let Ok(h) = window.window_handle() {
                if let RawWindowHandle::Win32(w) = h.as_raw() {
                    HWND.store(w.hwnd.get(), std::sync::atomic::Ordering::Relaxed);
                }
            }
        }
        window.request_redraw();
        self.gfx = Some(Gfx { window, surface, state, info });
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        let Some(gfx) = self.gfx.as_mut() else { return };
        match &event {
            WindowEvent::RedrawRequested => {
                self.paint();
                return;
            }
            WindowEvent::CloseRequested => {
                save_placement(&gfx.window);
                // gone at once for the user, even if something still has to be sent or saved
                gfx.window.set_visible(false);
                if let Some(app) = self.app.as_mut() {
                    app.on_exit();
                }
                el.exit();
                return;
            }
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                gfx.window.request_redraw();
            }
            WindowEvent::KeyboardInput { event, .. } if is_paste(event) => {
                if let Ok(files) = arboard::Clipboard::new().and_then(|mut c| c.get().file_list()) {
                    PASTED.lock().unwrap_or_else(|e| e.into_inner()).extend(files);
                    gfx.window.request_redraw();
                }
            }
            _ => {}
        }
        let resp = gfx.state.on_window_event(&gfx.window, &event);
        if resp.repaint {
            gfx.window.request_redraw();
        }
    }

    fn user_event(&mut self, _el: &ActiveEventLoop, event: UserEvent) {
        let UserEvent::Repaint(delay) = event;
        let Some(gfx) = self.gfx.as_ref() else { return };
        if delay.is_zero() {
            gfx.window.request_redraw();
        } else if delay < Duration::from_secs(3600 * 24) {
            let t = Instant::now() + delay;
            self.next_repaint = Some(self.next_repaint.map_or(t, |n| n.min(t)));
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        match self.next_repaint {
            Some(t) if Instant::now() >= t => {
                self.next_repaint = None;
                if let Some(g) = &self.gfx {
                    g.window.request_redraw();
                }
                el.set_control_flow(ControlFlow::Wait);
            }
            Some(t) => el.set_control_flow(ControlFlow::WaitUntil(t)),
            None => el.set_control_flow(ControlFlow::Wait),
        }
    }
}

/// For automated testing only: `UI_TEST_POS=x,y` opens the window at that screen point
/// (e.g. on a second monitor) without taking focus, so tests don't get in the way.
fn test_placement(builder: ViewportBuilder) -> ViewportBuilder {
    let Ok(v) = std::env::var("UI_TEST_POS") else { return saved_placement(builder) };
    let mut it = v.split(',').filter_map(|n| n.trim().parse::<f32>().ok());
    match (it.next(), it.next()) {
        (Some(x), Some(y)) => builder.with_position(egui::pos2(x, y)).with_active(false),
        _ => builder,
    }
}

fn placement_file() -> std::path::PathBuf {
    crate::config::data_dir().join("placement.txt")
}

/// Remembers where the window was (logical x y w h, maximized) for next time.
fn save_placement(w: &winit::window::Window) {
    if std::env::var_os("UI_TEST_POS").is_some() || std::env::args().any(|a| a == "--demo") {
        return;
    }
    let scale = w.scale_factor();
    let max = w.is_maximized();
    let (Ok(pos), size) = (w.outer_position(), w.inner_size()) else { return };
    if w.is_minimized() == Some(true) {
        return;
    }
    let p = pos.to_logical::<f64>(scale);
    let z = size.to_logical::<f64>(scale);
    let _ = std::fs::write(placement_file(), format!("{} {} {} {} {}", p.x.round(), p.y.round(), z.width.round(), z.height.round(), max as u8));
}

fn saved_placement(builder: ViewportBuilder) -> ViewportBuilder {
    let Ok(s) = std::fs::read_to_string(placement_file()) else { return builder };
    let v: Vec<f32> = s.split_whitespace().filter_map(|n| n.parse().ok()).collect();
    let [x, y, w, h, max] = v[..] else { return builder };
    // only if that spot is still on a monitor (a screen may have been unplugged)
    let on_screen = unsafe {
        use windows_sys::Win32::Graphics::Gdi::{MonitorFromPoint, MONITOR_DEFAULTTONULL};
        let pt = windows_sys::Win32::Foundation::POINT { x: (x + w / 2.0) as i32, y: (y + 20.0) as i32 };
        !MonitorFromPoint(pt, MONITOR_DEFAULTTONULL).is_null()
    };
    let mut b = builder;
    if w >= 400.0 && h >= 300.0 {
        b = b.with_inner_size([w, h]);
    }
    if on_screen {
        b = b.with_position(egui::pos2(x, y));
    }
    b.with_maximized(max > 0.5)
}
