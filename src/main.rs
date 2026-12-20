// NIRUTANK: a retro hidden-grid artillery game. The window, the event loop
// and the command line; the game itself lives in the library.
#![cfg_attr(windows, windows_subsystem = "windows")]

use nirutank::audio::{self, Sfx};
use nirutank::config::{Config, Progress};
use nirutank::data::{Data, Level};
use nirutank::map::Rng;
use nirutank::rules::{self, Action, Battle, Board, Rules};
use nirutank::ui::app::{App, Input, Key, Match, Mode, Options, Request, Screen, Wake, Weapon};
use nirutank::ui::canvas::{self, Canvas, Crt, H, W};
use nirutank::ui::palette::{NiruxTheme, ThemeWatch};
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalSize};
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{Key as WKey, NamedKey};
use winit::window::{Fullscreen, Icon, Window, WindowId};

const USAGE: &str = "NIRUTANK: retro hidden-grid artillery. Hide your vehicles, find the enemy's.
Play the computer, a friend at the same computer, or over the LAN and Tailscale.

USAGE
  nirutank                      start the game
  nirutank --fullscreen         start in fullscreen (--windowed: in a window)
  nirutank --version            print the version
  nirutank --screenshots DIR [--scale N]
                                render the screens in every palette to PNG files
  nirutank --render-sounds DIR  write every sound effect as a WAV file
  nirutank --help               this text

Keys: arrows or mouse to aim, Enter or click to fire, 1-4 or Tab to pick
ammunition, 5 barrage, Esc menu, M sound, C CRT look, P palette, F11 fullscreen.
Settings: ~/.config/nirutank/config.toml (Windows: %APPDATA%\\nirutank\\config.toml)
Campaign progress: ~/.local/share/nirutank/campaign.toml";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut fullscreen: Option<bool> = None;
    let mut exit_after: Option<f64> = None;
    let mut dump: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--version" | "-V" => {
                println!("nirutank {}", env!("CARGO_PKG_VERSION"));
                return;
            }
            "--help" | "-h" => {
                println!("{USAGE}");
                return;
            }
            "--screenshots" => {
                let Some(dir) = args.get(i + 1) else {
                    eprintln!("nirutank: --screenshots needs a folder");
                    std::process::exit(2);
                };
                let scale = args
                    .iter()
                    .position(|a| a == "--scale")
                    .and_then(|p| args.get(p + 1))
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(2u32);
                std::process::exit(match screenshots(Path::new(dir), scale) {
                    Ok(n) => {
                        println!("nirutank: wrote {n} screenshots to {dir}");
                        0
                    }
                    Err(e) => {
                        eprintln!("nirutank: {e}");
                        1
                    }
                });
            }
            "--render-sounds" => {
                let Some(dir) = args.get(i + 1) else {
                    eprintln!("nirutank: --render-sounds needs a folder");
                    std::process::exit(2);
                };
                let d = Path::new(dir);
                if let Err(e) = std::fs::create_dir_all(d) {
                    eprintln!("nirutank: {e}");
                    std::process::exit(1);
                }
                for s in Sfx::ALL {
                    let secs = if s == Sfx::Jingle { 3.5 } else { 2.0 };
                    let path = d.join(format!("{}.wav", s.name()));
                    if let Err(e) = std::fs::write(&path, audio::render_wav(s, 44100, secs)) {
                        eprintln!("nirutank: {}: {e}", path.display());
                        std::process::exit(1);
                    }
                }
                println!("nirutank: wrote {} sounds to {dir}", Sfx::ALL.len());
                return;
            }
            // How long one frame takes to draw and scale at 1920x1080.
            "--bench" => {
                bench();
                return;
            }
            // Packaging: the application icon as SVG and PNG.
            "--write-icons" => {
                let Some(dir) = args.get(i + 1) else {
                    eprintln!("nirutank: --write-icons needs a folder");
                    std::process::exit(2);
                };
                if let Err(e) = write_icons(Path::new(dir)) {
                    eprintln!("nirutank: {e}");
                    std::process::exit(1);
                }
                return;
            }
            "--fullscreen" => fullscreen = Some(true),
            "--windowed" => fullscreen = Some(false),
            // For automated tests: quit after N seconds and keep the last
            // frame as a PNG.
            "--exit-after" => {
                exit_after = args.get(i + 1).and_then(|s| s.parse().ok());
                i += 1;
            }
            "--dump-frame" => {
                dump = args.get(i + 1).map(PathBuf::from);
                i += 1;
            }
            "--scale" => i += 1,
            other => {
                eprintln!("nirutank: unknown option {other}\n\n{USAGE}");
                std::process::exit(2);
            }
        }
        i += 1;
    }
    if let Err(e) = run(fullscreen, exit_after, dump) {
        eprintln!("nirutank: {e}");
        std::process::exit(1);
    }
}

struct Runner {
    app: App,
    window: Option<Rc<Window>>,
    surface: Option<softbuffer::Surface<Rc<Window>, Rc<Window>>>,
    canvas: Canvas,
    crt: Crt,
    start_fullscreen: bool,
    exit_at: Option<Instant>,
    dump: Option<PathBuf>,
    last_frame: Vec<u32>,
    last_size: (u32, u32),
    next_frame: Instant,
}

fn run(
    fullscreen: Option<bool>,
    exit_after: Option<f64>,
    dump: Option<PathBuf>,
) -> Result<(), String> {
    let event_loop = EventLoop::<()>::with_user_event()
        .build()
        .map_err(|e| e.to_string())?;
    let proxy: Arc<Mutex<EventLoopProxy<()>>> = Arc::new(Mutex::new(event_loop.create_proxy()));
    let wake: Wake = Arc::new(move || {
        if let Ok(p) = proxy.lock() {
            let _ = p.send_event(());
        }
    });
    let mut cfg = Config::load();
    if let Some(f) = fullscreen {
        cfg.fullscreen = f;
    }
    let start_fullscreen = cfg.fullscreen;
    let app = App::new(
        cfg,
        Options {
            // NIRUTANK_NO_AUDIO=1 keeps the game silent (tests, remote
            // sessions) without touching the sound setting.
            audio: std::env::var_os("NIRUTANK_NO_AUDIO").is_none(),
            theme: ThemeWatch::new(),
            wake,
            persist: true,
        },
    );
    let mut runner = Runner {
        app,
        window: None,
        surface: None,
        canvas: Canvas::new(W, H),
        crt: Crt::new(),
        start_fullscreen,
        exit_at: exit_after.map(|s| Instant::now() + Duration::from_secs_f64(s)),
        dump,
        last_frame: Vec::new(),
        last_size: (0, 0),
        next_frame: Instant::now(),
    };
    runner.app.sfx(Sfx::Jingle);
    event_loop.run_app(&mut runner).map_err(|e| e.to_string())
}

impl Runner {
    fn fit(&self) -> canvas::Fit {
        let s = self
            .window
            .as_ref()
            .map(|w| w.inner_size())
            .unwrap_or(PhysicalSize::new(W as u32, H as u32));
        canvas::fit(s.width.max(1), s.height.max(1))
    }

    fn redraw(&mut self) {
        let Some(window) = self.window.clone() else {
            return;
        };
        let Some(surface) = self.surface.as_mut() else {
            return;
        };
        let size = window.inner_size();
        let (w, h) = (size.width.max(1), size.height.max(1));
        let (Some(nw), Some(nh)) = (NonZeroU32::new(w), NonZeroU32::new(h)) else {
            return;
        };
        if surface.resize(nw, nh).is_err() {
            return;
        }
        self.app.draw(&mut self.canvas);
        let Ok(mut buf) = surface.buffer_mut() else {
            return;
        };
        let crt = if self.app.cfg.crt {
            Some(&mut self.crt)
        } else {
            None
        };
        canvas::present(&self.canvas, &mut buf, w, h, self.app.pal.border, crt);
        if self.dump.is_some() {
            self.last_frame = buf.to_vec();
            self.last_size = (w, h);
        }
        let _ = buf.present();
    }

    fn finish(&mut self, el: &ActiveEventLoop) {
        self.app.on_exit();
        if let Some(p) = &self.dump {
            if !self.last_frame.is_empty() {
                let png = canvas::png(self.last_size.0, self.last_size.1, &self.last_frame);
                if let Err(e) = std::fs::write(p, png) {
                    eprintln!("nirutank: {}: {e}", p.display());
                }
            }
        }
        el.exit();
    }
}

fn map_key(k: &WKey) -> Option<Key> {
    Some(match k {
        WKey::Named(n) => match n {
            NamedKey::ArrowUp => Key::Up,
            NamedKey::ArrowDown => Key::Down,
            NamedKey::ArrowLeft => Key::Left,
            NamedKey::ArrowRight => Key::Right,
            NamedKey::Enter => Key::Enter,
            NamedKey::Space => Key::Space,
            NamedKey::Escape => Key::Escape,
            NamedKey::Backspace => Key::Backspace,
            NamedKey::Delete => Key::Delete,
            NamedKey::Tab => Key::Tab,
            NamedKey::Home => Key::Home,
            NamedKey::End => Key::End,
            NamedKey::PageUp => Key::PageUp,
            NamedKey::PageDown => Key::PageDown,
            NamedKey::F1 => Key::F1,
            NamedKey::F11 => Key::F11,
            _ => return None,
        },
        WKey::Character(s) => {
            let mut it = s.chars();
            let c = it.next()?;
            if it.next().is_some() {
                return None;
            }
            if c == ' ' {
                Key::Space
            } else {
                Key::Char(c)
            }
        }
        _ => return None,
    })
}

impl ApplicationHandler<()> for Runner {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let ic = nirutank::ui::draw::icon_canvas(64);
        let mut rgba = Vec::with_capacity(64 * 64 * 4);
        for px in &ic.px {
            let a = if *px == nirutank::ui::sprites::KEY {
                0
            } else {
                255
            };
            rgba.extend_from_slice(&[(px >> 16) as u8, (px >> 8) as u8, *px as u8, a]);
        }
        let icon = Icon::from_rgba(rgba, 64, 64).ok();
        let mut attrs = Window::default_attributes()
            .with_title("NIRUTANK")
            .with_inner_size(LogicalSize::new(W as f64 * 2.0, H as f64 * 2.0))
            .with_min_inner_size(PhysicalSize::new(W as u32, H as u32))
            .with_window_icon(icon);
        if self.start_fullscreen {
            attrs = attrs.with_fullscreen(Some(Fullscreen::Borderless(None)));
        }
        let window = match el.create_window(attrs) {
            Ok(w) => Rc::new(w),
            Err(e) => {
                eprintln!("nirutank: cannot open a window: {e}");
                el.exit();
                return;
            }
        };
        let context = match softbuffer::Context::new(window.clone()) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("nirutank: no framebuffer: {e}");
                el.exit();
                return;
            }
        };
        let surface = match softbuffer::Surface::new(&context, window.clone()) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("nirutank: no framebuffer surface: {e}");
                el.exit();
                return;
            }
        };
        self.surface = Some(surface);
        self.window = Some(window.clone());
        window.request_redraw();
    }

    fn user_event(&mut self, _el: &ActiveEventLoop, _ev: ()) {
        if let Some(w) = &self.window {
            w.request_redraw();
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => self.finish(el),
            WindowEvent::RedrawRequested => self.redraw(),
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                if let Some(w) = &self.window {
                    w.request_redraw();
                }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if event.state == ElementState::Pressed {
                    if let Some(k) = map_key(&event.logical_key) {
                        if std::env::var_os("NIRUTANK_DEBUG_KEYS").is_some() {
                            eprintln!("nirutank: key {k:?} on {:?}", self.app.screen);
                        }
                        self.app.input(Input::Key(k));
                    }
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                let (x, y) = self.fit().to_logical(position.x, position.y);
                self.app.input(Input::MouseMove(x, y));
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let (x, y) = self.app.mouse;
                match (button, state) {
                    (MouseButton::Left, ElementState::Pressed) => {
                        self.app.input(Input::MouseDown(x, y))
                    }
                    (MouseButton::Left, ElementState::Released) => {
                        self.app.input(Input::MouseUp(x, y))
                    }
                    (MouseButton::Right, ElementState::Pressed) => {
                        self.app.input(Input::RightClick(x, y))
                    }
                    _ => {}
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let d = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y.signum() as i32,
                    MouseScrollDelta::PixelDelta(p) => p.y.signum() as i32,
                };
                if d != 0 {
                    self.app.input(Input::Wheel(d));
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        let animating = self.app.update();
        for r in self.app.take_requests() {
            match r {
                Request::ToggleFullscreen => {
                    if let Some(w) = &self.window {
                        w.set_fullscreen(if self.app.cfg.fullscreen {
                            Some(Fullscreen::Borderless(None))
                        } else {
                            None
                        });
                    }
                }
                Request::Quit => self.app.quit = true,
            }
        }
        if self.app.wants_quit() || self.exit_at.is_some_and(|t| Instant::now() >= t) {
            self.finish(el);
            return;
        }
        let now = Instant::now();
        if let Some(every) = animating {
            if now >= self.next_frame {
                self.next_frame = now + Duration::from_secs_f64(every);
                if let Some(w) = &self.window {
                    w.request_redraw();
                }
            }
            el.set_control_flow(ControlFlow::WaitUntil(self.next_frame));
        } else {
            if self.app.dirty {
                if let Some(w) = &self.window {
                    w.request_redraw();
                }
            }
            // Wake now and then for the theme watch and the network.
            el.set_control_flow(match self.exit_at {
                Some(t) => ControlFlow::WaitUntil(t.min(now + Duration::from_millis(500))),
                None => ControlFlow::WaitUntil(now + Duration::from_millis(1000)),
            });
        }
    }
}

// ── Screenshots ─────────────────────────────────────────────────────────

fn shot_app(palette: &str, theme: Option<NiruxTheme>) -> App {
    let cfg = Config {
        palette: palette.into(),
        player_name: "NIRU".into(),
        ..Config::default()
    };
    let mut app = App::new(
        cfg,
        Options {
            audio: false,
            theme: ThemeWatch::fixed(theme),
            wake: Arc::new(|| {}),
            persist: false,
        },
    );
    app.progress = Progress::everything();
    app.announce = false;
    app.fixed_time = Some(1.25);
    app.update();
    app
}

/// A battle in the middle: both sides placed, `turns` actions played by
/// two hard computers, the human's sector on the right.
fn battle_scene(app: &mut App, theatre: &str, n: usize, extras: &[&str], turns: usize, seed: u64) {
    let d = Data::get();
    let extras: Vec<usize> = extras.iter().filter_map(|e| d.vehicle(e)).collect();
    let rules = Rules::new(
        d.size_of(n).unwrap_or(1),
        d.theatre(theatre).unwrap_or(0),
        &extras,
    );
    let map = rules::playable_map(&rules, seed);
    let mut b = Battle::new(rules, map, 0);
    let mut rng = Rng::new(seed);
    for s in 0..2 {
        let f = nirutank::ai::place(&b.map, &b.rules, Level::Hard, &mut rng);
        b.boards[s] = Some(Board::new(&b.map, &b.rules, f).expect("legal"));
    }
    let mut played = 0;
    while played < turns && !b.over() {
        let side = b.to_move();
        let level = if side == 0 {
            Level::Hard
        } else {
            Level::Normal
        };
        let a = nirutank::ai::choose(&nirutank::ai::View::of(&b, side), level, &mut rng);
        b.play(side, a).expect("legal");
        played += 1;
    }
    let mut m = Match::new(
        b,
        Mode::Cpu {
            level: Level::Hard,
            mission: None,
        },
        ["NIRU".into(), "CPU HARD".into()],
        0,
        seed,
    );
    m.ready = [true, true];
    m.say("FOREST THEATRE. BATTLE STATIONS!", 2);
    for e in m.battle.log.clone().iter().rev().take(2).rev() {
        let who = if e.side == 0 { "YOU" } else { "ENEMY" };
        let hit = e
            .outcome
            .cells
            .iter()
            .any(|c| matches!(c.2, rules::CellRes::Hit));
        let place = match &e.action {
            Action::Fire { x, y, .. } => rules::coord(*x, *y),
            Action::Barrage { cells } => rules::coord(cells[0].0, cells[0].1),
        };
        m.say(
            format!("{who}: SHELL {place} {}", if hit { "HIT" } else { "MISS" }),
            if hit { 3 } else { 1 },
        );
    }
    app.m = Some(m);
    app.screen = Screen::Battle;
}

fn screenshots(dir: &Path, scale: u32) -> Result<usize, String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let nirux = NiruxTheme {
        name: "nirux".into(),
        background: 0x1d1f21,
        foreground: 0xd8d8d8,
        muted: 0x8a8f94,
        border: 0x3a3d40,
        focus: 0x7aa2c8,
        success: 0x8fbf7f,
        warning: 0xd7b36a,
        error: 0xd77a7a,
    };
    let looks: [(&str, &str, Option<NiruxTheme>); 5] = [
        ("field", "field", None),
        ("radar", "radar", None),
        ("amber", "amber", None),
        ("noir", "noir", None),
        ("nirux", "auto", Some(nirux)),
    ];
    let scenes = [
        "title",
        "menu",
        "campaign",
        "briefing",
        "setup",
        "place",
        "battle",
        "desert",
        "city",
        "winter",
        "aim",
        "over",
        "help",
        "help-ammo",
        "settings",
        "hosting",
        "join",
        "handover",
    ];
    let mut n = 0;
    for (tag, palette, theme) in looks {
        for scene in scenes {
            // The other palettes only for the main screens.
            if tag != "field" && !matches!(scene, "title" | "menu" | "place" | "battle" | "winter")
            {
                continue;
            }
            let mut app = shot_app(palette, theme.clone());
            match scene {
                "title" => {
                    app.fixed_time = Some(5.2);
                    app.update();
                    app.screen = Screen::Title;
                }
                "menu" => app.goto(Screen::Main),
                "campaign" => {
                    app.progress = Progress::default();
                    for id in ["forest-1", "forest-2", "forest-3", "fjord-1"] {
                        app.progress.won.insert(id.into());
                    }
                    app.progress.unlocked.insert("fjord".into());
                    app.progress.unlocked.insert("antiair".into());
                    app.mission = 4;
                    app.goto(Screen::Campaign);
                }
                "briefing" => {
                    app.mission = 6;
                    app.goto(Screen::Briefing);
                }
                "setup" => {
                    app.cfg.extras = vec!["antiair".into(), "artillery".into()];
                    app.goto(Screen::SetupCpu);
                }
                "place" => {
                    app.cfg.size = 10;
                    app.cfg.theatre = "forest".into();
                    app.start_cpu();
                    if let Some(m) = app.m.as_mut() {
                        let p = m.placing.as_mut().expect("placing");
                        let mut rng = Rng::new(7);
                        if let Some(f) = rules::auto_place(
                            &m.battle.map,
                            &m.battle.rules,
                            &mut rng,
                            true,
                            &p.fleet,
                        ) {
                            for (i, q) in f.into_iter().enumerate().take(3) {
                                p.fleet[i] = Some(q);
                            }
                        }
                        p.sel = 3;
                        p.cursor = (0, 4);
                    }
                }
                "battle" => battle_scene(&mut app, "forest", 10, &[], 26, 11),
                "desert" => battle_scene(&mut app, "desert", 12, &["artillery", "antiair"], 40, 5),
                "city" => battle_scene(&mut app, "city", 12, &["carrier"], 34, 21),
                "winter" => battle_scene(&mut app, "winter", 14, &["snowcat"], 44, 3),
                "aim" => {
                    battle_scene(&mut app, "fjord", 10, &["antiair"], 12, 8);
                    if let Some(m) = app.m.as_mut() {
                        m.weapon = Weapon::Ammo(1);
                        m.cursor = (5, 4);
                    }
                }
                "over" => {
                    battle_scene(&mut app, "forest", 8, &[], 400, 2);
                    let won = app.m.as_ref().is_some_and(|m| m.battle.winner == Some(0));
                    if let Some(m) = app.m.as_mut() {
                        m.over_at = Some(0.0);
                        if won {
                            m.mode = Mode::Cpu {
                                level: Level::Hard,
                                mission: Some(2),
                            };
                            m.news = vec!["NEW THEATRE: FJORD".into()];
                        }
                    }
                }
                "help" => {
                    app.help_page = 1;
                    app.goto(Screen::Help);
                }
                "help-ammo" => {
                    app.help_page = 2;
                    app.goto(Screen::Help);
                }
                "settings" => app.goto(Screen::Settings),
                "hosting" => {
                    app.host_addresses = vec!["192.168.1.23".into(), "100.101.102.103".into()];
                    app.screen = Screen::Hosting;
                }
                "join" => {
                    if let Ok(mut g) = app.ts_peers.lock() {
                        *g = Some(vec![
                            nirutank::ui::app::Peer {
                                label: "othala".into(),
                                target: "100.64.0.2".into(),
                                detail: "100.64.0.2 LINUX".into(),
                            },
                            nirutank::ui::app::Peer {
                                label: "laptop".into(),
                                target: "100.64.0.3".into(),
                                detail: "100.64.0.3 WINDOWS".into(),
                            },
                        ]);
                    }
                    app.screen = Screen::Join;
                }
                "handover" => {
                    battle_scene(&mut app, "forest", 10, &[], 10, 4);
                    if let Some(m) = app.m.as_mut() {
                        m.mode = Mode::Hotseat;
                        m.names = ["ANNA".into(), "ERIK".into()];
                        m.handover_to = Some(1);
                    }
                    app.screen = Screen::Handover;
                }
                _ => {}
            }
            let mut c = Canvas::new(W, H);
            app.draw(&mut c);
            for crt in [false, true] {
                if crt && !matches!(scene, "title" | "battle") {
                    continue;
                }
                let (ww, wh) = (W as u32 * scale, H as u32 * scale);
                let mut out = vec![0u32; (ww * wh) as usize];
                let mut crt_state = Crt::new();
                canvas::present(
                    &c,
                    &mut out,
                    ww,
                    wh,
                    app.pal.border,
                    if crt { Some(&mut crt_state) } else { None },
                );
                let name = format!("{scene}-{tag}{}.png", if crt { "-crt" } else { "" });
                std::fs::write(dir.join(&name), canvas::png(ww, wh, &out))
                    .map_err(|e| format!("{name}: {e}"))?;
                n += 1;
            }
        }
    }
    Ok(n)
}

fn write_icons(dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let c = nirutank::ui::draw::icon_canvas(32);
    let key = nirutank::ui::sprites::KEY;
    let mut svg = String::from(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 32 32\" width=\"256\" height=\"256\" shape-rendering=\"crispEdges\">\n",
    );
    for y in 0..32 {
        let mut x = 0;
        while x < 32 {
            let col = c.get(x, y);
            let mut w = 1;
            while x + w < 32 && c.get(x + w, y) == col {
                w += 1;
            }
            if col != key {
                svg.push_str(&format!(
                    "<rect x=\"{x}\" y=\"{y}\" width=\"{w}\" height=\"1\" fill=\"#{col:06x}\"/>\n"
                ));
            }
            x += w;
        }
    }
    svg.push_str("</svg>\n");
    std::fs::write(dir.join("nirutank.svg"), svg).map_err(|e| e.to_string())?;
    for size in [48i32, 256] {
        let big = nirutank::ui::draw::icon_canvas(size);
        // Transparent corners become the page colour in PNG (no alpha).
        let px: Vec<u32> = big
            .px
            .iter()
            .map(|p| if *p == key { 0x000000 } else { *p })
            .collect();
        let name = format!("nirutank-{size}.png");
        std::fs::write(dir.join(&name), canvas::png(size as u32, size as u32, &px))
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn bench() {
    let mut app = shot_app("field", None);
    battle_scene(&mut app, "winter", 14, &["snowcat"], 40, 3);
    app.fixed_time = None;
    app.last_input = 0.0;
    let mut c = Canvas::new(W, H);
    let (ww, wh) = (1920u32, 1080u32);
    let mut out = vec![0u32; (ww * wh) as usize];
    let mut crt = Crt::new();
    for (label, use_crt) in [("plain", false), ("crt", true)] {
        let t = Instant::now();
        let n = 120;
        for _ in 0..n {
            app.update();
            app.draw(&mut c);
            canvas::present(
                &c,
                &mut out,
                ww,
                wh,
                0,
                if use_crt { Some(&mut crt) } else { None },
            );
        }
        let per = t.elapsed().as_secs_f64() * 1000.0 / n as f64;
        println!("{label}: {per:.2} ms per frame at {ww}x{wh}");
    }
}
