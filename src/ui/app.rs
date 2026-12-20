//! The game's state machine: screens, menus, placement, the battle in
//! progress, input, the computer opponent and the network session.
//! Drawing lives in `draw.rs`; this file decides what happens.
use super::canvas::Canvas;
use super::palette::{self, Palette, ThemeWatch};
use crate::ai::{self, View, Worker};
use crate::audio::{Audio, Sfx};
use crate::config::{self, Best, Config, Progress};
use crate::data::{Data, Effect, Level};
use crate::hash::hex;
use crate::map::Rng;
use crate::net::{self, Discovery, HostConfig, Msg, NetCommand, NetEvent, NetSession, Setup};
use crate::rules::{
    self, can_place, cells_of, coord, Action, Battle, Board, CellRes, Intel, Outcome, Placed, Rules,
};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Instant;

pub type Wake = Arc<dyn Fn() + Send + Sync>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Up,
    Down,
    Left,
    Right,
    Enter,
    Space,
    Escape,
    Backspace,
    Delete,
    Tab,
    Home,
    End,
    PageUp,
    PageDown,
    F1,
    F11,
    Char(char),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Input {
    Key(Key),
    MouseMove(i32, i32),
    MouseDown(i32, i32),
    MouseUp(i32, i32),
    RightClick(i32, i32),
    Wheel(i32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request {
    ToggleFullscreen,
    Quit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    Title,
    Main,
    Campaign,
    Briefing,
    SetupCpu,
    SetupHotseat,
    Network,
    SetupHost,
    Hosting,
    Join,
    Connecting,
    Settings,
    Help,
    Place,
    Battle,
    Handover,
    Pause,
    ConfirmResign,
}

/// Who plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mode {
    /// Against the computer; `mission` in the campaign.
    Cpu {
        level: Level,
        mission: Option<usize>,
    },
    Hotseat,
    Net,
}

/// What the player has chosen to fire.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Weapon {
    Ammo(usize),
    Barrage,
}

/// A vehicle being placed.
#[derive(Clone, Debug)]
pub struct Placement {
    pub side: usize,
    pub fleet: Vec<Option<Placed>>,
    pub sel: usize,
    pub orient: u8,
    pub cursor: (i32, i32),
}

/// The action on screen: in flight, then its impact.
#[derive(Clone, Debug)]
pub struct Shot {
    pub side: usize,
    pub action: Action,
    pub outcome: Option<Outcome>,
    pub start: f64,
    /// When it lands (unknown while a network answer is awaited).
    pub impact_at: Option<f64>,
    pub landed: bool,
    /// The defender's intel before this action, shown until impact.
    pub before: Option<Intel>,
    pub end_at: Option<f64>,
}

/// A spark, puff of smoke, splash or clod of earth.
#[derive(Clone, Copy, Debug)]
pub struct Particle {
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
    pub age: f32,
    pub life: f32,
    pub kind: u8,
}

pub const P_SPARK: u8 = 0;
pub const P_SMOKE: u8 = 1;
pub const P_WATER: u8 = 2;
pub const P_DIRT: u8 = 3;
pub const P_RING: u8 = 4;

#[derive(Clone, Debug, PartialEq)]
pub enum NetState {
    Live,
    Reconnecting,
    Gone,
}

/// Network game state of a match.
#[derive(Clone, Debug)]
pub struct NetGame {
    pub me: usize,
    pub salt: String,
    pub my_commit: Option<String>,
    pub peer_commit: Option<String>,
    pub pending: Option<(u32, Action)>,
    pub verified: Option<Result<(), String>>,
    pub revealed: bool,
    pub peer_rematch: bool,
    pub my_rematch: bool,
    pub state: NetState,
    pub game_id: u64,
}

/// A game being played.
pub struct Match {
    pub battle: Battle,
    pub mode: Mode,
    pub names: [String; 2],
    /// The side whose own sector is shown (the human; in two-player games
    /// the one whose turn it is).
    pub viewer: usize,
    pub placing: Option<Placement>,
    pub ready: [bool; 2],
    pub weapon: Weapon,
    pub cursor: (i32, i32),
    pub own_cursor: (i32, i32),
    pub barrage: Vec<(i32, i32)>,
    pub shot: Option<Shot>,
    pub fx: Vec<Particle>,
    /// Recent events, newest last: (text, colour role).
    pub log: Vec<(String, u8)>,
    pub flash: Option<(String, f64, u8)>,
    pub thinking: Option<(Worker, f64)>,
    pub cpu_next: Option<(Action, f64)>,
    pub over_at: Option<f64>,
    pub net: Option<NetGame>,
    pub deferred: VecDeque<Msg>,
    pub news: Vec<String>,
    pub seed: u64,
    /// The hotseat screen hides the sectors until the next player is ready.
    pub handover_to: Option<usize>,
    /// The burning time of wrecks: until when flames flicker.
    pub burn_until: f64,
}

impl Match {
    pub fn new(battle: Battle, mode: Mode, names: [String; 2], viewer: usize, seed: u64) -> Match {
        let n = battle.rules.n as i32;
        Match {
            battle,
            mode,
            names,
            viewer,
            placing: None,
            ready: [false, false],
            weapon: Weapon::Ammo(0),
            cursor: (n / 2, n / 2),
            own_cursor: (n / 2, n / 2),
            barrage: Vec::new(),
            shot: None,
            fx: Vec::new(),
            log: Vec::new(),
            flash: None,
            thinking: None,
            cpu_next: None,
            over_at: None,
            net: None,
            deferred: VecDeque::new(),
            news: Vec::new(),
            seed,
            handover_to: None,
            burn_until: 0.0,
        }
    }

    /// The human's side in games against the computer and over the network.
    pub fn me(&self) -> usize {
        match (&self.mode, &self.net) {
            (Mode::Net, Some(n)) => n.me,
            _ => 0,
        }
    }

    pub fn cpu_side(&self) -> Option<usize> {
        matches!(self.mode, Mode::Cpu { .. }).then_some(1)
    }

    /// May the viewer act now?
    pub fn my_turn(&self) -> bool {
        let b = &self.battle;
        if b.over()
            || self.shot.is_some()
            || self.placing.is_some()
            || !self.ready.iter().all(|r| *r)
        {
            return false;
        }
        match self.mode {
            Mode::Cpu { .. } => b.to_move() == 0,
            Mode::Hotseat => b.to_move() == self.viewer && self.handover_to.is_none(),
            Mode::Net => {
                let n = self.net.as_ref();
                b.to_move() == self.me()
                    && n.is_some_and(|n| n.pending.is_none() && n.state == NetState::Live)
            }
        }
    }

    pub fn say(&mut self, text: impl Into<String>, role: u8) {
        self.log.push((text.into(), role));
        if self.log.len() > 40 {
            self.log.remove(0);
        }
    }

    /// The intel shown for side `s`'s sector (before the current shot lands).
    pub fn intel_shown(&self, s: usize) -> &Intel {
        if let Some(shot) = &self.shot {
            if !shot.landed && Battle::defender(shot.side, &shot.action) == s {
                if let Some(b) = &shot.before {
                    return b;
                }
            }
        }
        &self.battle.intel[s]
    }
}

/// The text being edited, and what it is for.
#[derive(Clone, Debug, PartialEq)]
pub enum EditField {
    Name,
    Address,
}

#[derive(Clone, Debug)]
pub struct Edit {
    pub field: EditField,
    pub buf: String,
}

/// One row of a menu.
#[derive(Clone, Debug)]
pub struct Item {
    pub label: String,
    pub value: Option<String>,
    pub act: Act,
    pub enabled: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Goto(Screen),
    Back,
    Quit,
    Continue,
    Mission(usize),
    StartMission,
    StartCpu,
    StartHotseat,
    StartHost,
    CancelHost,
    Theatre,
    Size,
    Level,
    Extra(usize),
    First,
    Palette,
    Crt,
    Sound,
    Volume,
    Sweep,
    Animation,
    Name,
    Fullscreen,
    Join(String),
    TypeAddress,
    Rescan,
    Resume,
    Resign,
    ConfirmResign,
    ToMain,
    Nothing,
}

fn item(label: &str, act: Act) -> Item {
    Item {
        label: label.into(),
        value: None,
        act,
        enabled: true,
    }
}

fn val(label: &str, value: String, act: Act) -> Item {
    Item {
        label: label.into(),
        value: Some(value),
        act,
        enabled: true,
    }
}

/// A Tailscale peer in the join list.
#[derive(Clone, Debug)]
pub struct Peer {
    pub label: String,
    pub target: String,
    pub detail: String,
}

pub struct Options {
    pub audio: bool,
    pub theme: ThemeWatch,
    pub wake: Wake,
    /// Write settings, progress and saved games (off for screenshots and
    /// tests).
    pub persist: bool,
}

/// A battle kept on exit, to continue later.
#[derive(Serialize, Deserialize)]
struct Saved {
    fingerprint: String,
    battle: Battle,
    mode: Mode,
    names: [String; 2],
    seed: u64,
}

pub struct App {
    pub cfg: Config,
    pub progress: Progress,
    pub screen: Screen,
    pub back_stack: Vec<Screen>,
    pub sel: usize,
    pub hover: Option<usize>,
    pub pal: Palette,
    pub theme: ThemeWatch,
    pub audio: Audio,
    pub now: f64,
    pub t0: Instant,
    pub m: Option<Match>,
    pub edit: Option<Edit>,
    pub toast: Option<(String, f64)>,
    pub error: Option<String>,
    pub mouse: (i32, i32),
    pub requests: Vec<Request>,
    pub quit: bool,
    pub net: Option<NetSession>,
    pub discovery: Option<Discovery>,
    pub ts_peers: Arc<Mutex<Option<Vec<Peer>>>>,
    pub join_target: String,
    pub wake: Wake,
    pub persist: bool,
    pub pending_sfx: Vec<(f64, Sfx)>,
    pub last_theme_poll: f64,
    pub dirty: bool,
    pub rng: Rng,
    pub host_addresses: Vec<String>,
    pub fixed_time: Option<f64>,
    pub peer_name: Option<String>,
    /// Announce hosted games on the LAN (off in tests).
    pub announce: bool,
    /// The mission picked on the campaign screen.
    pub mission: usize,
    /// The help page shown.
    pub help_page: usize,
    /// When the player last did something (animations rest after a while).
    pub last_input: f64,
    /// Sprite cache, cleared when the palette changes.
    pub cache: super::draw::Cache,
}

const FLIGHT: f64 = 0.55;
const LINGER: f64 = 0.9;
/// Animations rest when nobody has touched anything for this long.
const IDLE_AFTER: f64 = 30.0;

impl App {
    pub fn new(cfg: Config, opts: Options) -> Self {
        let pal = palette::resolve(&cfg.palette, &opts.theme);
        let audio = if opts.audio {
            Audio::open(cfg.volume, !cfg.sound)
        } else {
            Audio::silent()
        };
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(1)
            | 1;
        let progress = if opts.persist {
            Progress::load()
        } else {
            Progress::default()
        };
        let d = Data::get();
        let mission = (0..d.missions.len())
            .rev()
            .find(|&i| progress.mission_open(i))
            .unwrap_or(0);
        App {
            cfg,
            progress,
            screen: Screen::Title,
            back_stack: Vec::new(),
            sel: 0,
            hover: None,
            pal,
            theme: opts.theme,
            audio,
            now: 0.0,
            t0: Instant::now(),
            m: None,
            edit: None,
            toast: None,
            error: None,
            mouse: (-1, -1),
            requests: Vec::new(),
            quit: false,
            net: None,
            discovery: None,
            ts_peers: Arc::new(Mutex::new(None)),
            join_target: String::new(),
            wake: opts.wake,
            persist: opts.persist,
            pending_sfx: Vec::new(),
            last_theme_poll: 0.0,
            dirty: true,
            rng: Rng::new(seed),
            host_addresses: Vec::new(),
            fixed_time: None,
            peer_name: None,
            announce: true,
            mission,
            help_page: 0,
            last_input: 0.0,
            cache: Default::default(),
        }
    }

    pub fn sfx(&self, s: Sfx) {
        self.audio.play(s);
    }

    fn sfx_at(&mut self, delay: f64, s: Sfx) {
        self.pending_sfx.push((self.now + delay, s));
    }

    pub fn toast(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), self.now + 2.6));
    }

    pub fn take_requests(&mut self) -> Vec<Request> {
        std::mem::take(&mut self.requests)
    }

    pub fn wants_quit(&self) -> bool {
        self.quit
    }

    fn save_config(&self) {
        if self.persist {
            if let Err(e) = self.cfg.save() {
                eprintln!("nirutank: could not save settings: {e}");
            }
        }
    }

    pub fn apply_palette(&mut self) {
        self.pal = palette::resolve(&self.cfg.palette, &self.theme);
        self.cache = Default::default();
        self.dirty = true;
    }

    fn anim_scale(&self) -> f64 {
        match self.cfg.animation.as_str() {
            "off" => 0.0,
            "fast" => 0.5,
            _ => 1.0,
        }
    }

    // ── Screens ─────────────────────────────────────────────────────────

    pub fn goto(&mut self, s: Screen) {
        if s != self.screen {
            self.back_stack.push(self.screen);
        }
        self.enter(s);
    }

    fn enter(&mut self, s: Screen) {
        self.screen = s;
        self.sel = 0;
        self.hover = None;
        self.edit = None;
        self.error = if s == Screen::Join || s == Screen::Connecting {
            self.error.take()
        } else {
            None
        };
        self.dirty = true;
        match s {
            Screen::Join => self.start_join_screen(),
            Screen::Main => {
                self.back_stack.clear();
                self.discovery = None;
            }
            Screen::Campaign => {
                self.sel = self.mission;
                return;
            }
            _ => {}
        }
        let items = self.items();
        if let Some(i) = items.iter().position(|i| i.enabled) {
            self.sel = i;
        }
    }

    fn back(&mut self) {
        match self.screen {
            Screen::Hosting | Screen::Connecting => {
                self.net = None;
            }
            Screen::Join => {
                self.discovery = None;
            }
            _ => {}
        }
        let prev = self.back_stack.pop().unwrap_or(Screen::Main);
        let prev = if matches!(prev, Screen::Hosting | Screen::Connecting) {
            Screen::Network
        } else {
            prev
        };
        self.enter(prev);
        self.audio.play(Sfx::Blip);
    }

    fn theatre_value(&self) -> String {
        let d = Data::get();
        match d.theatre(&self.cfg.theatre) {
            Some(t) if self.progress.theatre_open(t) => d.theatres[t].name.clone(),
            _ if self.cfg.theatre == "random" => "RANDOM".into(),
            _ => d.theatres[0].name.clone(),
        }
    }

    fn size_value(&self) -> String {
        let d = Data::get();
        let s = &d.sizes[d.size_of(self.cfg.size).unwrap_or(0)];
        format!("{0}X{0} {1}", s.n, s.name)
    }

    /// Extra vehicle rows for the setup screens.
    fn extra_items(&self) -> Vec<Item> {
        let d = Data::get();
        let open: Vec<usize> = d
            .unlockable()
            .into_iter()
            .filter(|&v| self.progress.vehicle_open(v))
            .collect();
        if open.is_empty() {
            return vec![Item {
                label: "EXTRA VEHICLES".into(),
                value: Some("WIN THEM IN THE CAMPAIGN".into()),
                act: Act::Nothing,
                enabled: false,
            }];
        }
        open.into_iter()
            .map(|v| {
                let on = self.cfg.extras.contains(&d.vehicles[v].id);
                val(
                    &format!("+ {}", d.vehicles[v].name),
                    if on { "ON".into() } else { "OFF".into() },
                    Act::Extra(v),
                )
            })
            .collect()
    }

    /// The menu rows of the current screen.
    pub fn items(&self) -> Vec<Item> {
        let c = &self.cfg;
        let d = Data::get();
        let onoff = |b: bool| {
            if b {
                "ON".to_string()
            } else {
                "OFF".to_string()
            }
        };
        match self.screen {
            Screen::Main => {
                let mut v = Vec::new();
                if self.continue_available() {
                    v.push(item("CONTINUE BATTLE", Act::Continue));
                }
                v.push(item("CAMPAIGN", Act::Goto(Screen::Campaign)));
                v.push(item(
                    "SKIRMISH AGAINST THE COMPUTER",
                    Act::Goto(Screen::SetupCpu),
                ));
                v.push(item(
                    "TWO PLAYERS, ONE COMPUTER",
                    Act::Goto(Screen::SetupHotseat),
                ));
                v.push(item("NETWORK GAME", Act::Goto(Screen::Network)));
                v.push(item("SETTINGS", Act::Goto(Screen::Settings)));
                v.push(item("HELP AND RULES", Act::Goto(Screen::Help)));
                v.push(item("QUIT", Act::Quit));
                v
            }
            Screen::Campaign => {
                let mut v: Vec<Item> = d
                    .missions
                    .iter()
                    .enumerate()
                    .map(|(i, m)| {
                        let open = self.progress.mission_open(i);
                        let won = self.progress.won.contains(&m.id);
                        let label = format!(
                            "{} {}  {}",
                            d.theatres[m.theatre].name,
                            i + 1,
                            if open { m.title.as_str() } else { "LOCKED" }
                        );
                        let value = if won {
                            match self.progress.best.get(&m.id) {
                                Some(b) => format!("WON IN {}", b.turns),
                                None => "WON".into(),
                            }
                        } else if open {
                            "NEW".into()
                        } else {
                            String::new()
                        };
                        Item {
                            label,
                            value: Some(value),
                            act: Act::Mission(i),
                            enabled: open,
                        }
                    })
                    .collect();
                v.push(item("BACK", Act::Back));
                v
            }
            Screen::Briefing => vec![
                item("TO YOUR POSITIONS", Act::StartMission),
                item("BACK", Act::Back),
            ],
            Screen::SetupCpu => {
                let mut v = vec![
                    val("MAP", self.theatre_value(), Act::Theatre),
                    val("BOARD", self.size_value(), Act::Size),
                    val("COMPUTER", c.level().label().to_string(), Act::Level),
                ];
                v.extend(self.extra_items());
                v.push(val("FIRST SHOT", c.first.to_uppercase(), Act::First));
                v.push(item("START", Act::StartCpu));
                v.push(item("BACK", Act::Back));
                v
            }
            Screen::SetupHotseat => {
                let mut v = vec![
                    val("MAP", self.theatre_value(), Act::Theatre),
                    val("BOARD", self.size_value(), Act::Size),
                ];
                v.extend(self.extra_items());
                v.push(item("START", Act::StartHotseat));
                v.push(item("BACK", Act::Back));
                v
            }
            Screen::Network => vec![
                item("HOST A GAME", Act::Goto(Screen::SetupHost)),
                item("JOIN A GAME", Act::Goto(Screen::Join)),
                val(
                    "YOUR NAME",
                    self.edit_or(EditField::Name, &c.player_name),
                    Act::Name,
                ),
                item("BACK", Act::Back),
            ],
            Screen::SetupHost => {
                let mut v = vec![
                    val("MAP", self.theatre_value(), Act::Theatre),
                    val("BOARD", self.size_value(), Act::Size),
                ];
                v.extend(self.extra_items());
                v.push(val("FIRST SHOT", c.first.to_uppercase(), Act::First));
                v.push(val(
                    "YOUR NAME",
                    self.edit_or(EditField::Name, &c.player_name),
                    Act::Name,
                ));
                v.push(item("START HOSTING", Act::StartHost));
                v.push(item("BACK", Act::Back));
                v
            }
            Screen::Hosting => vec![item("CANCEL", Act::CancelHost)],
            Screen::Connecting => vec![item("CANCEL", Act::Back)],
            Screen::Join => {
                let mut v = Vec::new();
                if let Some(dsc) = &self.discovery {
                    for h in dsc.hosts() {
                        v.push(Item {
                            label: format!("LAN  {}", font_safe(&h.name, 16)),
                            value: Some(h.addr.ip().to_string()),
                            act: Act::Join(h.addr.to_string()),
                            enabled: true,
                        });
                    }
                }
                if let Ok(g) = self.ts_peers.lock() {
                    if let Some(peers) = g.as_ref() {
                        for p in peers.iter().take(8) {
                            v.push(Item {
                                label: format!("NET  {}", font_safe(&p.label, 16)),
                                value: Some(p.detail.clone()),
                                act: Act::Join(p.target.clone()),
                                enabled: true,
                            });
                        }
                    }
                }
                v.push(val(
                    "ADDRESS",
                    self.edit_or(
                        EditField::Address,
                        if c.last_address.is_empty() {
                            "TYPE IT"
                        } else {
                            &c.last_address
                        },
                    ),
                    Act::TypeAddress,
                ));
                v.push(item("REFRESH", Act::Rescan));
                v.push(item("BACK", Act::Back));
                v
            }
            Screen::Settings => {
                let mut v = vec![
                    val(
                        "PALETTE",
                        palette_value(&c.palette, &self.theme),
                        Act::Palette,
                    ),
                    val("CRT EFFECT", onoff(c.crt), Act::Crt),
                    val("SOUND", onoff(c.sound), Act::Sound),
                    val("VOLUME", format!("{}", c.volume), Act::Volume),
                    val("RADAR SWEEP", onoff(c.sweep), Act::Sweep),
                    val("ANIMATION", c.animation.to_uppercase(), Act::Animation),
                    val(
                        "YOUR NAME",
                        self.edit_or(EditField::Name, &c.player_name),
                        Act::Name,
                    ),
                    val("FULLSCREEN", onoff(c.fullscreen), Act::Fullscreen),
                    item("BACK", Act::Back),
                ];
                if self.audio.tried && !self.audio.available() {
                    v[2].value = Some(format!("{} (NO DEVICE)", onoff(c.sound)));
                }
                v
            }
            Screen::Help => vec![item("BACK", Act::Back)],
            Screen::Pause => {
                let over = self.m.as_ref().is_none_or(|m| m.battle.over());
                let mut v = vec![item("RESUME", Act::Resume)];
                if !over {
                    v.push(item("RESIGN", Act::Resign));
                }
                v.push(item("SETTINGS", Act::Goto(Screen::Settings)));
                v.push(item("HELP AND RULES", Act::Goto(Screen::Help)));
                v.push(item("MAIN MENU", Act::ToMain));
                v
            }
            Screen::ConfirmResign => vec![
                item("YES, RESIGN", Act::ConfirmResign),
                item("NO", Act::Back),
            ],
            Screen::Title | Screen::Place | Screen::Battle | Screen::Handover => Vec::new(),
        }
    }

    fn edit_or(&self, f: EditField, current: &str) -> String {
        match &self.edit {
            Some(e) if e.field == f => {
                let cursor = if ((self.now * 2.0) as i64) % 2 == 0 {
                    "_"
                } else {
                    " "
                };
                format!("{}{}", e.buf, cursor)
            }
            _ => current.to_string(),
        }
    }

    fn saved_path() -> Option<std::path::PathBuf> {
        config::data_dir().map(|d| d.join("battle.json"))
    }

    pub fn continue_available(&self) -> bool {
        self.persist && Self::saved_path().is_some_and(|p| p.is_file())
    }

    pub fn menu_title(&self) -> String {
        match self.screen {
            Screen::Main => "MAIN MENU".into(),
            Screen::Campaign => "CAMPAIGN".into(),
            Screen::Briefing => {
                let d = Data::get();
                let m = &d.missions[self.mission];
                format!("MISSION {}: {}", self.mission + 1, m.title)
            }
            Screen::SetupCpu => "SKIRMISH".into(),
            Screen::SetupHotseat => "TWO PLAYERS".into(),
            Screen::Network => "NETWORK GAME".into(),
            Screen::SetupHost => "HOST A GAME".into(),
            Screen::Hosting => "HOSTING".into(),
            Screen::Join => "JOIN A GAME".into(),
            Screen::Connecting => "CONNECTING".into(),
            Screen::Settings => "SETTINGS".into(),
            Screen::Help => "HELP".into(),
            Screen::Pause => "PAUSED".into(),
            Screen::ConfirmResign => "RESIGN THIS BATTLE?".into(),
            _ => String::new(),
        }
    }

    // ── Input ───────────────────────────────────────────────────────────

    pub fn input(&mut self, ev: Input) {
        self.dirty = true;
        self.last_input = self.now;
        if let Input::Key(k) = ev {
            if self.edit.is_some() {
                self.edit_key(k);
                return;
            }
            match k {
                Key::F11 => {
                    self.cfg.fullscreen = !self.cfg.fullscreen;
                    self.requests.push(Request::ToggleFullscreen);
                    self.save_config();
                    return;
                }
                Key::Char('m') | Key::Char('M') => {
                    self.toggle_sound();
                    return;
                }
                Key::Char('c') | Key::Char('C') if self.screen != Screen::Join => {
                    self.cfg.crt = !self.cfg.crt;
                    self.toast(if self.cfg.crt {
                        "CRT EFFECT ON"
                    } else {
                        "CRT EFFECT OFF"
                    });
                    self.save_config();
                    return;
                }
                Key::Char('p') | Key::Char('P') if self.screen != Screen::Join => {
                    self.cycle_palette(1);
                    return;
                }
                _ => {}
            }
        }
        match self.screen {
            Screen::Title => match ev {
                Input::Key(Key::Escape) => self.quit = true,
                Input::Key(_) | Input::MouseDown(..) => {
                    self.audio.play(Sfx::Select);
                    self.goto(Screen::Main);
                }
                _ => {}
            },
            Screen::Place => self.place_input(ev),
            Screen::Battle => self.battle_input(ev),
            Screen::Handover => match ev {
                Input::Key(Key::Enter) | Input::Key(Key::Space) | Input::MouseDown(..) => {
                    self.end_handover()
                }
                Input::Key(Key::Escape) => self.goto(Screen::Pause),
                _ => {}
            },
            Screen::Help => match ev {
                Input::Key(Key::Left) | Input::Key(Key::PageUp) => {
                    self.help_page =
                        (self.help_page + super::draw::HELP_PAGES - 1) % super::draw::HELP_PAGES;
                    self.audio.play(Sfx::Blip);
                }
                Input::Key(Key::Right) | Input::Key(Key::PageDown) | Input::Key(Key::Tab) => {
                    self.help_page = (self.help_page + 1) % super::draw::HELP_PAGES;
                    self.audio.play(Sfx::Blip);
                }
                Input::MouseDown(x, _)
                    if super::draw::menu_hit(self, self.mouse.0, self.mouse.1).is_none() =>
                {
                    let dir = if x < super::canvas::W / 2 {
                        super::draw::HELP_PAGES - 1
                    } else {
                        1
                    };
                    self.help_page = (self.help_page + dir) % super::draw::HELP_PAGES;
                    self.audio.play(Sfx::Blip);
                }
                _ => self.menu_input(ev),
            },
            _ => self.menu_input(ev),
        }
    }

    fn toggle_sound(&mut self) {
        self.cfg.sound = !self.cfg.sound;
        self.audio.muted = !self.cfg.sound;
        self.toast(if self.cfg.sound {
            "SOUND ON"
        } else {
            "SOUND OFF"
        });
        if self.cfg.sound {
            self.audio.play(Sfx::Blip);
        }
        self.save_config();
    }

    fn cycle_palette(&mut self, dir: i32) {
        let mut names: Vec<&str> = vec!["auto"];
        names.extend(palette::choices(&self.theme));
        if !self.theme.available() {
            names.retain(|n| *n != "auto");
        } else {
            names.retain(|n| *n != "nirux");
        }
        let i = names
            .iter()
            .position(|n| *n == self.cfg.palette)
            .unwrap_or(0) as i32;
        let n = names.len() as i32;
        self.cfg.palette = names[((i + dir).rem_euclid(n)) as usize].to_string();
        self.apply_palette();
        let label = palette_value(&self.cfg.palette, &self.theme);
        self.toast(format!("PALETTE: {label}"));
        self.save_config();
    }

    fn edit_key(&mut self, k: Key) {
        let Some(e) = self.edit.as_mut() else { return };
        match k {
            Key::Enter => {
                let e = self.edit.take().expect("editing");
                match e.field {
                    EditField::Name => {
                        self.cfg.player_name = config::sanitize_name(&e.buf);
                        self.save_config();
                    }
                    EditField::Address => {
                        let t = e.buf.trim().to_string();
                        if !t.is_empty() {
                            self.cfg.last_address = t.clone();
                            self.save_config();
                            self.connect(t);
                        }
                    }
                }
                self.audio.play(Sfx::Select);
            }
            Key::Escape => self.edit = None,
            Key::Backspace | Key::Delete => {
                e.buf.pop();
            }
            Key::Char(c) => {
                let max = if e.field == EditField::Name { 16 } else { 64 };
                let ok = match e.field {
                    EditField::Name => c.is_ascii_graphic() || c == ' ',
                    EditField::Address => c.is_ascii_alphanumeric() || ".:-[]%_".contains(c),
                };
                if ok && e.buf.chars().count() < max {
                    e.buf.push(c);
                }
            }
            Key::Space if e.field == EditField::Name && e.buf.len() < 16 => e.buf.push(' '),
            _ => {}
        }
    }

    fn menu_input(&mut self, ev: Input) {
        let items = self.items();
        let n = items.len();
        match ev {
            Input::Key(Key::Up) | Input::Key(Key::Char('k')) => self.move_sel(&items, -1),
            Input::Key(Key::Down) | Input::Key(Key::Char('j')) | Input::Key(Key::Tab) => {
                self.move_sel(&items, 1)
            }
            Input::Key(Key::Home) => self.sel = 0,
            Input::Key(Key::End) => self.sel = n.saturating_sub(1),
            Input::Key(Key::Left) => self.activate(&items, -1),
            Input::Key(Key::Right) => self.activate(&items, 1),
            Input::Key(Key::Enter) | Input::Key(Key::Space) => self.activate(&items, 0),
            Input::Key(Key::Escape) | Input::Key(Key::Backspace) => {
                if self.screen == Screen::Main {
                    self.enter(Screen::Title);
                } else if self.screen == Screen::Pause {
                    self.resume();
                } else {
                    self.back();
                }
            }
            Input::Key(Key::Char('r')) | Input::Key(Key::Char('R'))
                if self.screen == Screen::Join =>
            {
                self.rescan();
            }
            Input::MouseMove(x, y) => {
                self.mouse = (x, y);
                let h = super::draw::menu_hit(self, x, y);
                if let Some(i) = h {
                    if items.get(i).is_some_and(|it| it.enabled) && self.sel != i {
                        self.sel = i;
                        if self.screen == Screen::Campaign {
                            self.mission = i.min(Data::get().missions.len() - 1);
                        }
                    }
                }
                self.hover = h;
            }
            Input::MouseDown(x, y) => {
                if let Some(i) = super::draw::menu_hit(self, x, y) {
                    if items.get(i).is_some_and(|it| it.enabled) {
                        self.sel = i;
                        self.activate(&items, 0);
                    }
                }
            }
            Input::RightClick(..) => {
                if self.screen == Screen::Pause {
                    self.resume();
                } else if self.screen != Screen::Main {
                    self.back();
                }
            }
            Input::Wheel(d) => self.move_sel(&items, -d.signum()),
            _ => {}
        }
    }

    fn move_sel(&mut self, items: &[Item], dir: i32) {
        if items.is_empty() {
            return;
        }
        let n = items.len() as i32;
        let mut i = self.sel as i32;
        for _ in 0..n {
            i = (i + dir).rem_euclid(n);
            if items[i as usize].enabled {
                break;
            }
        }
        if i as usize != self.sel {
            self.sel = i as usize;
            self.audio.play(Sfx::Blip);
            if self.screen == Screen::Campaign {
                self.mission = self.sel.min(Data::get().missions.len() - 1);
            }
        }
    }

    /// Activate the selected row. `dir` is -1/+1 for left/right on a
    /// value row, 0 for Enter or a click.
    fn activate(&mut self, items: &[Item], dir: i32) {
        let Some(it) = items.get(self.sel) else {
            return;
        };
        if !it.enabled {
            return;
        }
        let step = if dir == 0 { 1 } else { dir };
        if dir != 0 && it.value.is_none() {
            return;
        }
        let d = Data::get();
        match it.act.clone() {
            Act::Goto(s) => {
                self.audio.play(Sfx::Select);
                self.goto(s);
            }
            Act::Back => self.back(),
            Act::Quit => self.quit = true,
            Act::Continue => self.continue_game(),
            Act::Mission(i) => {
                if dir == 0 {
                    self.mission = i;
                    self.audio.play(Sfx::Select);
                    self.goto(Screen::Briefing);
                }
            }
            Act::StartMission => self.start_mission(),
            Act::StartCpu => self.start_cpu(),
            Act::StartHotseat => self.start_hotseat(),
            Act::StartHost => self.start_host(),
            Act::CancelHost => {
                self.net = None;
                self.back();
            }
            Act::Theatre => {
                let mut v: Vec<String> = (0..d.theatres.len())
                    .filter(|&t| self.progress.theatre_open(t))
                    .map(|t| d.theatres[t].id.clone())
                    .collect();
                if v.len() > 1 {
                    v.push("random".into());
                }
                let refs: Vec<&str> = v.iter().map(|s| s.as_str()).collect();
                self.cfg.theatre = cycle(&refs, &self.cfg.theatre, step);
                self.changed();
            }
            Act::Size => {
                let v: Vec<String> = d.sizes.iter().map(|s| s.n.to_string()).collect();
                let refs: Vec<&str> = v.iter().map(|s| s.as_str()).collect();
                self.cfg.size = cycle(&refs, &self.cfg.size.to_string(), step)
                    .parse()
                    .unwrap_or(10);
                self.changed();
            }
            Act::Level => {
                let v = ["easy", "normal", "hard"];
                self.cfg.level = cycle(&v, &self.cfg.level, step);
                self.changed();
            }
            Act::Extra(v) => {
                let id = d.vehicles[v].id.clone();
                if let Some(p) = self.cfg.extras.iter().position(|e| *e == id) {
                    self.cfg.extras.remove(p);
                } else {
                    self.cfg.extras.push(id);
                    self.cfg.extras.sort();
                }
                self.changed();
            }
            Act::First => {
                let v = ["you", "enemy", "random"];
                self.cfg.first = cycle(&v, &self.cfg.first, step);
                self.changed();
            }
            Act::Palette => {
                self.cycle_palette(step);
                self.audio.play(Sfx::Blip);
            }
            Act::Crt => {
                self.cfg.crt = !self.cfg.crt;
                self.changed();
            }
            Act::Sound => self.toggle_sound(),
            Act::Volume => {
                self.cfg.volume = (self.cfg.volume as i32 + step).rem_euclid(11) as u8;
                self.audio.set_volume(self.cfg.volume);
                self.changed();
            }
            Act::Sweep => {
                self.cfg.sweep = !self.cfg.sweep;
                self.changed();
            }
            Act::Animation => {
                let v = ["off", "fast", "normal"];
                self.cfg.animation = cycle(&v, &self.cfg.animation, step);
                self.changed();
            }
            Act::Name => {
                if dir == 0 {
                    self.edit = Some(Edit {
                        field: EditField::Name,
                        buf: self.cfg.player_name.clone(),
                    });
                }
            }
            Act::Fullscreen => {
                self.cfg.fullscreen = !self.cfg.fullscreen;
                self.requests.push(Request::ToggleFullscreen);
                self.changed();
            }
            Act::Join(target) => {
                if dir == 0 {
                    self.connect(target);
                }
            }
            Act::TypeAddress => {
                if dir == 0 {
                    self.edit = Some(Edit {
                        field: EditField::Address,
                        buf: self.cfg.last_address.clone(),
                    });
                }
            }
            Act::Rescan => self.rescan(),
            Act::Resume => self.resume(),
            Act::Resign => self.goto(Screen::ConfirmResign),
            Act::ConfirmResign => {
                self.resign();
                self.back_stack.clear();
                self.screen = Screen::Battle;
            }
            Act::ToMain => self.go_main(),
            Act::Nothing => {}
        }
    }

    fn changed(&mut self) {
        self.audio.play(Sfx::Blip);
        self.save_config();
    }

    fn resume(&mut self) {
        match self.m.as_ref() {
            Some(m) => {
                self.screen = if m.placing.is_some() {
                    Screen::Place
                } else if m.handover_to.is_some() {
                    Screen::Handover
                } else {
                    Screen::Battle
                };
                self.back_stack.clear();
                self.dirty = true;
                self.audio.play(Sfx::Blip);
            }
            None => self.enter(Screen::Main),
        }
    }

    fn go_main(&mut self) {
        self.autosave();
        self.leave_match();
        self.enter(Screen::Main);
        self.audio.play(Sfx::Blip);
    }

    fn leave_match(&mut self) {
        if let Some(n) = self.net.take() {
            n.send(NetCommand::Leave);
        }
        self.m = None;
    }

    pub fn on_exit(&mut self) {
        self.autosave();
        self.leave_match();
        self.save_config();
    }

    // ── Starting games ──────────────────────────────────────────────────

    fn pick_theatre(&mut self) -> usize {
        let d = Data::get();
        let open: Vec<usize> = (0..d.theatres.len())
            .filter(|&t| self.progress.theatre_open(t))
            .collect();
        match d.theatre(&self.cfg.theatre) {
            Some(t) if open.contains(&t) => t,
            _ if self.cfg.theatre == "random" => open[self.rng.below(open.len())],
            _ => 0,
        }
    }

    fn chosen_extras(&self) -> Vec<usize> {
        let d = Data::get();
        self.cfg
            .extras
            .iter()
            .filter_map(|e| d.vehicle(e))
            .filter(|&v| self.progress.vehicle_open(v))
            .collect()
    }

    fn first_side(&mut self) -> usize {
        match self.cfg.first.as_str() {
            "you" => 0,
            "enemy" => 1,
            _ => self.rng.below(2),
        }
    }

    pub fn start_mission(&mut self) {
        let d = Data::get();
        let mi = self.mission.min(d.missions.len() - 1);
        let m = &d.missions[mi];
        let rules = Rules::new(m.size, m.theatre, &m.extras);
        let seed = self.rng.next_u64();
        self.begin_cpu(rules, seed, m.level, Some(mi), 0);
    }

    pub fn start_cpu(&mut self) {
        let d = Data::get();
        let theatre = self.pick_theatre();
        let size = d.size_of(self.cfg.size).unwrap_or(1);
        let rules = Rules::new(size, theatre, &self.chosen_extras());
        let seed = self.rng.next_u64();
        let first = self.first_side();
        let level = self.cfg.level();
        self.begin_cpu(rules, seed, level, None, first);
    }

    fn begin_cpu(
        &mut self,
        rules: Rules,
        seed: u64,
        level: Level,
        mission: Option<usize>,
        first: usize,
    ) {
        let map = rules::playable_map(&rules, seed);
        let mut battle = Battle::new(rules, map, first);
        let mut rng = Rng::new(seed ^ 0x00c0_ffee);
        let fleet = ai::place(&battle.map, &battle.rules, level, &mut rng);
        battle.boards[1] = Some(Board::new(&battle.map, &battle.rules, fleet).expect("legal"));
        let names = [
            self.cfg.player_name.clone(),
            format!("CPU {}", level.label()),
        ];
        let mut m = Match::new(battle, Mode::Cpu { level, mission }, names, 0, seed);
        m.ready[1] = true;
        self.begin_placement(m, 0);
    }

    pub fn start_hotseat(&mut self) {
        let d = Data::get();
        let theatre = self.pick_theatre();
        let size = d.size_of(self.cfg.size).unwrap_or(1);
        let rules = Rules::new(size, theatre, &self.chosen_extras());
        let seed = self.rng.next_u64();
        let map = rules::playable_map(&rules, seed);
        let first = self.rng.below(2);
        let battle = Battle::new(rules, map, first);
        let m = Match::new(
            battle,
            Mode::Hotseat,
            ["PLAYER 1".into(), "PLAYER 2".into()],
            0,
            seed,
        );
        self.begin_placement(m, 0);
    }

    fn begin_placement(&mut self, mut m: Match, side: usize) {
        let n = m.battle.rules.n;
        m.viewer = side;
        m.placing = Some(Placement {
            side,
            fleet: vec![None; m.battle.rules.roster.len()],
            sel: 0,
            orient: 0,
            cursor: (n as i32 / 2 - 1, n as i32 / 2),
        });
        self.m = Some(m);
        self.back_stack.clear();
        self.screen = Screen::Place;
        self.dirty = true;
        self.audio.play(Sfx::Select);
    }

    // ── Placement ───────────────────────────────────────────────────────

    fn place_input(&mut self, ev: Input) {
        let Some(m) = self.m.as_mut() else { return };
        let Some(p) = m.placing.as_mut() else { return };
        let n = m.battle.rules.n as i32;
        let mut sound: Option<Sfx> = None;
        let mut finish = false;
        let mut place_at: Option<(i32, i32)> = None;
        match ev {
            Input::Key(Key::Escape) => {
                self.goto(Screen::Pause);
                return;
            }
            Input::Key(Key::Up) => p.cursor.1 = (p.cursor.1 - 1).rem_euclid(n),
            Input::Key(Key::Down) => p.cursor.1 = (p.cursor.1 + 1).rem_euclid(n),
            Input::Key(Key::Left) => p.cursor.0 = (p.cursor.0 - 1).rem_euclid(n),
            Input::Key(Key::Right) => p.cursor.0 = (p.cursor.0 + 1).rem_euclid(n),
            Input::Key(Key::Char('r')) | Input::Key(Key::Char('R')) | Input::RightClick(..) => {
                p.orient = (p.orient + 1) % 4;
                sound = Some(Sfx::Rotate);
            }
            Input::Key(Key::Tab) => {
                let k = p.fleet.len();
                p.sel = (p.sel + 1) % k;
                sound = Some(Sfx::Blip);
            }
            Input::Key(Key::Enter) | Input::Key(Key::Space) => place_at = Some(p.cursor),
            Input::Key(Key::Backspace) | Input::Key(Key::Delete) => {
                let c = p.cursor;
                let rules = &m.battle.rules;
                if let Some(i) = (0..p.fleet.len()).find(|&i| {
                    p.fleet[i].is_some_and(|q| cells_of(rules.roster[i], q).contains(&c))
                }) {
                    p.fleet[i] = None;
                    p.sel = i;
                    sound = Some(Sfx::Rotate);
                }
            }
            Input::Key(Key::Char('a')) | Input::Key(Key::Char('A')) => {
                let mut rng = Rng::new(self.rng.next_u64());
                if let Some(f) =
                    rules::auto_place(&m.battle.map, &m.battle.rules, &mut rng, true, &p.fleet)
                {
                    p.fleet = f.into_iter().map(Some).collect();
                    sound = Some(Sfx::Place);
                }
            }
            Input::Key(Key::Char('x')) | Input::Key(Key::Char('X')) => {
                p.fleet.iter_mut().for_each(|f| *f = None);
                p.sel = 0;
                sound = Some(Sfx::Rotate);
            }
            Input::Key(Key::Char('f')) | Input::Key(Key::Char('F')) => finish = true,
            Input::MouseMove(x, y) => {
                self.mouse = (x, y);
                if let Some(c) = super::draw::place_hit(n as usize, x, y) {
                    p.cursor = c;
                }
            }
            Input::MouseDown(x, y) => {
                if let Some(b) = super::draw::place_button(x, y) {
                    match b {
                        0 => {
                            let mut rng = Rng::new(self.rng.next_u64());
                            if let Some(f) = rules::auto_place(
                                &m.battle.map,
                                &m.battle.rules,
                                &mut rng,
                                true,
                                &p.fleet,
                            ) {
                                p.fleet = f.into_iter().map(Some).collect();
                                sound = Some(Sfx::Place);
                            }
                        }
                        1 => {
                            p.fleet.iter_mut().for_each(|f| *f = None);
                            p.sel = 0;
                            sound = Some(Sfx::Rotate);
                        }
                        2 => {
                            p.orient = (p.orient + 1) % 4;
                            sound = Some(Sfx::Rotate);
                        }
                        _ => finish = true,
                    }
                } else if let Some(i) = super::draw::roster_hit(p.fleet.len(), x, y) {
                    let p = m.placing.as_mut().expect("placing");
                    p.sel = i;
                    sound = Some(Sfx::Blip);
                } else if let Some(c) = super::draw::place_hit(n as usize, x, y) {
                    place_at = Some(c);
                }
            }
            Input::Wheel(_) => {
                p.orient = (p.orient + 1) % 4;
                sound = Some(Sfx::Rotate);
            }
            _ => {}
        }
        if let Some(c) = place_at {
            let m = self.m.as_mut().expect("match");
            let p = m.placing.as_mut().expect("placing");
            let rules = &m.battle.rules;
            // On a placed vehicle: pick it up.
            if let Some(i) = (0..p.fleet.len())
                .find(|&i| p.fleet[i].is_some_and(|q| cells_of(rules.roster[i], q).contains(&c)))
            {
                let q = p.fleet[i].take().expect("placed");
                p.sel = i;
                p.orient = q.o;
                sound = Some(Sfx::Rotate);
            } else if p.fleet.iter().all(|f| f.is_some()) {
                finish = true;
            } else {
                if p.fleet[p.sel].is_some() {
                    p.sel = p.fleet.iter().position(|f| f.is_none()).unwrap_or(0);
                }
                let at = ghost_origin(rules.roster[p.sel], p.orient, c);
                if can_place(&m.battle.map, rules, &p.fleet, p.sel, at) {
                    p.fleet[p.sel] = Some(at);
                    if let Some(next) = (1..=p.fleet.len())
                        .map(|k| (p.sel + k) % p.fleet.len())
                        .find(|&i| p.fleet[i].is_none())
                    {
                        p.sel = next;
                    }
                    sound = Some(Sfx::Place);
                } else {
                    sound = Some(Sfx::Illegal);
                }
            }
        }
        if let Some(s) = sound {
            self.audio.play(s);
        }
        if finish {
            self.finish_placement();
        }
    }

    fn finish_placement(&mut self) {
        let Some(m) = self.m.as_mut() else { return };
        let Some(p) = m.placing.as_ref() else { return };
        if p.fleet.iter().any(|f| f.is_none()) {
            self.toast("PLACE EVERY VEHICLE FIRST (A PLACES THE REST)");
            self.audio.play(Sfx::Illegal);
            return;
        }
        let side = p.side;
        let fleet: Vec<Placed> = p.fleet.iter().map(|f| f.expect("placed")).collect();
        let board = match Board::new(&m.battle.map, &m.battle.rules, fleet.clone()) {
            Ok(b) => b,
            Err(e) => {
                self.toast(font_safe(&e.to_uppercase(), 50));
                return;
            }
        };
        m.battle.boards[side] = Some(board);
        m.placing = None;
        m.ready[side] = true;
        self.audio.play(Sfx::Select);
        match m.mode {
            Mode::Hotseat if side == 0 => {
                m.handover_to = Some(1);
                self.screen = Screen::Handover;
            }
            Mode::Hotseat => {
                let first = m.battle.first;
                m.handover_to = Some(first);
                self.screen = Screen::Handover;
            }
            Mode::Net => {
                let salt = m.net.as_ref().map(|n| n.salt.clone()).unwrap_or_default();
                let commit = rules::commitment(&fleet, &salt);
                if let Some(n) = m.net.as_mut() {
                    n.my_commit = Some(commit.clone());
                }
                self.net_send(Msg::Ready { commit });
                let m = self.m.as_mut().expect("match");
                if !m.ready[1 - side] {
                    m.say("WAITING FOR THE ENEMY TO DEPLOY", 1);
                }
                self.screen = Screen::Battle;
                self.begin_battle_log();
            }
            Mode::Cpu { .. } => {
                self.screen = Screen::Battle;
                self.begin_battle_log();
            }
        }
        self.dirty = true;
    }

    fn begin_battle_log(&mut self) {
        let Some(m) = self.m.as_mut() else { return };
        if !m.ready.iter().all(|r| *r) {
            return;
        }
        let d = Data::get();
        let th = &d.theatres[m.battle.rules.theatre];
        m.say(format!("{} THEATRE. BATTLE STATIONS!", th.name), 2);
        let first = m.battle.first;
        let who = if Some(first) == m.cpu_side() || (m.mode == Mode::Net && first != m.me()) {
            "THE ENEMY FIRES FIRST".to_string()
        } else if m.mode == Mode::Hotseat {
            format!("{} FIRES FIRST", m.names[first])
        } else {
            "YOU FIRE FIRST".to_string()
        };
        m.say(who, 1);
        self.sfx_at(0.2, Sfx::Ping);
    }

    fn end_handover(&mut self) {
        let Some(m) = self.m.as_mut() else { return };
        let Some(to) = m.handover_to.take() else {
            return;
        };
        self.audio.play(Sfx::Select);
        if m.battle.boards[to].is_none() {
            // Player 2 still has to deploy.
            let mm = self.m.take().expect("match");
            self.begin_placement(mm, to);
            return;
        }
        m.viewer = to;
        if m.log.is_empty() {
            self.screen = Screen::Battle;
            self.begin_battle_log();
        } else {
            self.screen = Screen::Battle;
        }
        self.dirty = true;
    }

    // ── Firing ──────────────────────────────────────────────────────────

    fn battle_input(&mut self, ev: Input) {
        let Some(m) = self.m.as_mut() else { return };
        let n = m.battle.rules.n as i32;
        let d = Data::get();
        let smoke_mode = matches!(m.weapon, Weapon::Ammo(a) if d.ammo[a].effect == Effect::Smoke);
        let mut fire: Option<(i32, i32)> = None;
        match ev {
            Input::Key(Key::Escape) => {
                self.goto(Screen::Pause);
                return;
            }
            Input::Key(Key::Up | Key::Down | Key::Left | Key::Right) => {
                let (dx, dy) = match ev {
                    Input::Key(Key::Up) => (0, -1),
                    Input::Key(Key::Down) => (0, 1),
                    Input::Key(Key::Left) => (-1, 0),
                    _ => (1, 0),
                };
                let c = if smoke_mode {
                    &mut m.own_cursor
                } else {
                    &mut m.cursor
                };
                c.0 = (c.0 + dx).rem_euclid(n);
                c.1 = (c.1 + dy).rem_euclid(n);
            }
            Input::Key(Key::Enter) | Input::Key(Key::Space) => {
                if m.battle.over() {
                    self.over_action(0);
                    return;
                }
                fire = Some(if smoke_mode { m.own_cursor } else { m.cursor });
            }
            Input::Key(Key::Tab) => self.cycle_weapon(1),
            Input::Key(Key::Char('b')) | Input::Key(Key::Char('B')) => {
                self.choose_weapon(Weapon::Barrage)
            }
            Input::Key(Key::Char('r')) | Input::Key(Key::Char('R')) if m.battle.over() => {
                self.over_action(1)
            }
            Input::Key(Key::Char(ch)) => {
                if let Some(a) = d.ammo.iter().position(|a| a.key == ch) {
                    self.choose_weapon(Weapon::Ammo(a));
                } else if ch == '5' {
                    self.choose_weapon(Weapon::Barrage);
                }
            }
            Input::MouseMove(x, y) => {
                self.mouse = (x, y);
                if let Some((side_own, c)) = super::draw::battle_hit(self, x, y) {
                    let m = self.m.as_mut().expect("match");
                    if side_own {
                        m.own_cursor = c;
                    } else {
                        m.cursor = c;
                    }
                }
            }
            Input::MouseDown(x, y) => {
                if let Some(b) = super::draw::over_button(self, x, y) {
                    self.over_action(b);
                    return;
                }
                if let Some(w) = super::draw::weapon_hit(self, x, y) {
                    self.choose_weapon(w);
                    return;
                }
                if let Some((side_own, c)) = super::draw::battle_hit(self, x, y) {
                    let m = self.m.as_mut().expect("match");
                    let smoke_mode =
                        matches!(m.weapon, Weapon::Ammo(a) if d.ammo[a].effect == Effect::Smoke);
                    if side_own == smoke_mode {
                        fire = Some(c);
                        if side_own {
                            m.own_cursor = c;
                        } else {
                            m.cursor = c;
                        }
                    }
                }
            }
            Input::RightClick(..) => self.cycle_weapon(1),
            Input::Wheel(dw) => self.cycle_weapon(-dw.signum()),
            _ => {}
        }
        if let Some(c) = fire {
            self.fire_at(c);
        }
    }

    /// The weapons the viewer can choose now.
    pub fn weapons(&self) -> Vec<(Weapon, bool)> {
        let d = Data::get();
        let Some(m) = self.m.as_ref() else {
            return Vec::new();
        };
        let side = m.viewer;
        let mut v: Vec<(Weapon, bool)> = (0..d.ammo.len())
            .map(|a| (Weapon::Ammo(a), m.battle.left(side, a) != Some(0)))
            .collect();
        let has_art = m
            .battle
            .rules
            .roster
            .iter()
            .any(|&r| matches!(d.vehicles[r].ability, crate::data::Ability::Barrage { .. }));
        if has_art {
            v.push((Weapon::Barrage, m.battle.barrage(side).is_ok()));
        }
        v
    }

    fn choose_weapon(&mut self, w: Weapon) {
        let ok = self.weapons().iter().any(|(x, ok)| *x == w && *ok);
        let Some(m) = self.m.as_mut() else { return };
        if ok {
            m.weapon = w;
            m.barrage.clear();
            self.audio.play(Sfx::Blip);
        } else {
            let why = match w {
                Weapon::Barrage => m
                    .battle
                    .barrage(m.viewer)
                    .err()
                    .unwrap_or("NOT READY")
                    .to_string(),
                Weapon::Ammo(a) => format!("NO {} LEFT", Data::get().ammo[a].name),
            };
            self.toast(why);
            self.audio.play(Sfx::Illegal);
        }
    }

    fn cycle_weapon(&mut self, dir: i32) {
        let ws = self.weapons();
        let Some(m) = self.m.as_ref() else { return };
        let cur = ws.iter().position(|(w, _)| *w == m.weapon).unwrap_or(0) as i32;
        let n = ws.len() as i32;
        for k in 1..=n {
            let i = (cur + dir * k).rem_euclid(n) as usize;
            if ws[i].1 {
                let w = ws[i].0;
                self.choose_weapon(w);
                return;
            }
        }
    }

    fn fire_at(&mut self, c: (i32, i32)) {
        let Some(m) = self.m.as_mut() else { return };
        if !m.my_turn() {
            if m.battle.over() {
                return;
            }
            self.audio.play(Sfx::Illegal);
            return;
        }
        let side = m.viewer;
        let action = match m.weapon {
            Weapon::Ammo(a) => Action::Fire {
                ammo: a,
                x: c.0,
                y: c.1,
            },
            Weapon::Barrage => {
                let shots = m.battle.barrage(side).unwrap_or(2) as usize;
                if m.barrage.contains(&c) {
                    m.barrage.retain(|x| *x != c);
                    self.audio.play(Sfx::Rotate);
                    return;
                }
                if !m.battle.intel[1 - side].targetable(&m.battle.map, c.0, c.1) {
                    self.toast(format!("{} IS NOT A TARGET", coord(c.0, c.1)));
                    self.audio.play(Sfx::Illegal);
                    return;
                }
                m.barrage.push(c);
                if m.barrage.len() < shots {
                    self.audio.play(Sfx::Place);
                    return;
                }
                Action::Barrage {
                    cells: std::mem::take(&mut m.barrage),
                }
            }
        };
        if let Err(e) = m.battle.check(side, &action) {
            self.toast(font_safe(&e.to_uppercase(), 50));
            self.audio.play(Sfx::Illegal);
            return;
        }
        self.act(side, action);
    }

    /// Carry out an action by `side` (human or computer).
    fn act(&mut self, side: usize, action: Action) {
        let now = self.now;
        let flight = FLIGHT * self.anim_scale();
        if self.m.is_none() {
            return;
        }
        let def = Battle::defender(side, &action);
        let sound = match &action {
            Action::Barrage { .. } => Sfx::Barrage,
            Action::Fire { ammo, .. } => match Data::get().ammo[*ammo].effect {
                Effect::Damage => Sfx::Fire,
                Effect::Reveal => Sfx::Drone,
                Effect::Smoke => Sfx::Smoke,
            },
        };
        self.audio.play(sound);
        if action.effect() == Effect::Damage {
            self.sfx_at(flight * 0.35, Sfx::Incoming);
        }
        let m = self.m.as_mut().expect("match");
        if m.mode == Mode::Net && side == m.me() {
            // Ask the enemy; the shot flies until the answer comes.
            let turn = m.battle.turn;
            if let Some(n) = m.net.as_mut() {
                n.pending = Some((turn, action.clone()));
            }
            m.shot = Some(Shot {
                side,
                action: action.clone(),
                outcome: None,
                start: now,
                impact_at: None,
                landed: false,
                before: None,
                end_at: None,
            });
            m.weapon = Weapon::Ammo(0);
            self.net_send(Msg::Act { turn, action });
            return;
        }
        let Some(outcome) = m.battle.resolve(side, &action) else {
            return;
        };
        let before = m.battle.intel[def].clone();
        m.battle.commit(side, action.clone(), outcome.clone());
        m.shot = Some(Shot {
            side,
            action,
            outcome: Some(outcome),
            start: now,
            impact_at: Some(now + flight),
            landed: false,
            before: Some(before),
            end_at: None,
        });
        if side == m.viewer || m.mode != Mode::Hotseat {
            m.weapon = Weapon::Ammo(0);
        }
        if flight <= 0.0 {
            self.land();
        }
    }

    /// The shot on screen lands: effects, sounds and messages.
    fn land(&mut self) {
        let now = self.now;
        let scale = self.anim_scale();
        let linger = if scale == 0.0 { 0.02 } else { LINGER * scale };
        let d = Data::get();
        let Some(m) = self.m.as_mut() else { return };
        let Some(shot) = m.shot.as_mut() else { return };
        if shot.landed {
            return;
        }
        let Some(out) = shot.outcome.clone() else {
            return;
        };
        shot.landed = true;
        shot.end_at = Some(
            now + linger
                + if out.destroyed.is_empty() {
                    0.0
                } else {
                    0.8 * scale
                },
        );
        let side = shot.side;
        let action = shot.action.clone();
        let mine = match m.mode {
            Mode::Hotseat => side == m.viewer,
            _ => side == m.me(),
        };
        let who = match m.mode {
            Mode::Hotseat => m.names[side].clone(),
            _ if mine => "YOU".into(),
            _ => "ENEMY".into(),
        };
        let def = Battle::defender(side, &action);
        // Effects in sector pixels: draw.rs maps cells to the screen.
        let spawn: Vec<(usize, i32, i32, CellRes)> =
            out.cells.iter().map(|&(x, y, r)| (def, x, y, r)).collect();
        let mut best = Sfx::Miss;
        let rank = |s: Sfx| match s {
            Sfx::Destroyed => 9,
            Sfx::Hit => 8,
            Sfx::Held => 7,
            Sfx::DroneDown => 6,
            Sfx::Uncertain => 5,
            Sfx::Splash => 4,
            Sfx::Ping => 3,
            Sfx::Smoke => 2,
            _ => 1,
        };
        let mut hits = 0;
        let mut held = 0;
        let mut unsure = 0;
        let mut spotted = 0;
        for &(_, _, _, r) in &spawn {
            let s = match r {
                CellRes::Hit => {
                    hits += 1;
                    Sfx::Hit
                }
                CellRes::Held => {
                    held += 1;
                    Sfx::Held
                }
                CellRes::Uncertain => {
                    unsure += 1;
                    Sfx::Uncertain
                }
                CellRes::Splash => Sfx::Splash,
                CellRes::Spotted => {
                    spotted += 1;
                    Sfx::Ping
                }
                CellRes::Clear | CellRes::Hidden => Sfx::Ping,
                _ => Sfx::Miss,
            };
            if rank(s) > rank(best) {
                best = s;
            }
        }
        let place = match &action {
            Action::Fire { x, y, .. } => coord(*x, *y),
            Action::Barrage { cells } => cells
                .iter()
                .map(|c| coord(c.0, c.1))
                .collect::<Vec<_>>()
                .join("+"),
        };
        let what = match &action {
            Action::Fire { ammo, .. } => d.ammo[*ammo].name.clone(),
            Action::Barrage { .. } => "BARRAGE".into(),
        };
        let (msg, role) = match action.effect() {
            Effect::Smoke => {
                best = Sfx::Smoke;
                (format!("{who}: SMOKE SCREEN AT {place}"), 1)
            }
            Effect::Reveal if out.drone_down => {
                best = Sfx::DroneDown;
                (format!("{who}: DRONE SHOT DOWN AT {place}"), 3)
            }
            Effect::Reveal => (format!("{who}: DRONE OVER {place}, {spotted} CONTACTS"), 2),
            Effect::Damage => {
                let r = if hits > 0 {
                    "HIT"
                } else if held > 0 {
                    "ARMOUR HELD"
                } else if unsure > 0 {
                    "UNCERTAIN"
                } else {
                    "MISS"
                };
                (
                    format!("{who}: {what} {place} {r}"),
                    if hits + held > 0 { 3 } else { 1 },
                )
            }
        };
        m.say(msg, role);
        let flash = match action.effect() {
            Effect::Smoke => ("SMOKE".to_string(), 1),
            Effect::Reveal if out.drone_down => ("DRONE DOWN".into(), 3),
            Effect::Reveal => (format!("{spotted} CONTACTS"), 2),
            Effect::Damage if hits > 0 => ("DIRECT HIT".into(), 3),
            Effect::Damage if held > 0 => ("ARMOUR HELD".into(), 4),
            Effect::Damage if unsure > 0 => ("UNCERTAIN".into(), 4),
            _ => ("MISS".into(), 1),
        };
        let mut flash = flash;
        for &(i, _) in &out.destroyed {
            let name = d.vehicles[m.battle.rules.roster[i]].name.clone();
            let owner = if def == m.viewer && m.mode != Mode::Hotseat {
                format!("YOUR {name} DESTROYED")
            } else if m.mode == Mode::Hotseat {
                format!("{}'S {name} DESTROYED", m.names[def])
            } else {
                format!("ENEMY {name} DESTROYED")
            };
            m.say(owner, 3);
            flash = (format!("{name} DESTROYED"), 3);
            best = Sfx::Destroyed;
            m.burn_until = now + 5.0;
        }
        m.flash = Some((flash.0, now + 1.4, flash.1));
        super::draw::spawn_effects(m, &spawn, &out, &action, def, &mut self.rng);
        self.audio.play(best);
        if best == Sfx::Destroyed {
            self.sfx_at(0.25, Sfx::Hit);
        }
        if self.m.as_ref().is_some_and(|m| m.battle.over()) {
            self.game_over();
        }
        self.dirty = true;
    }

    fn game_over(&mut self) {
        let now = self.now;
        let Some(m) = self.m.as_mut() else { return };
        if m.over_at.is_some() {
            return;
        }
        m.over_at = Some(now + 1.0);
        let winner = m.battle.winner.unwrap_or(0);
        let won = match m.mode {
            Mode::Hotseat => true,
            _ => winner == m.me(),
        };
        let me = m.me();
        let (shots, hits) = m.battle.stats(me);
        if let Mode::Cpu {
            mission: Some(mi), ..
        } = m.mode
        {
            if won {
                let turns = m.battle.log.iter().filter(|e| e.side == 0).count() as u32;
                let best = Best {
                    turns,
                    accuracy: (hits * 100).checked_div(shots).unwrap_or(0),
                };
                let news = self.progress.win(mi, best);
                if self.persist {
                    let _ = self.progress.save();
                }
                let m = self.m.as_mut().expect("match");
                m.news = news;
                if !m.news.is_empty() {
                    self.sfx_at(2.6, Sfx::Unlock);
                }
                let d = Data::get();
                if mi + 1 < d.missions.len() {
                    self.mission = mi + 1;
                }
            }
        }
        self.sfx_at(1.0, if won { Sfx::Win } else { Sfx::Lose });
        self.remove_autosave();
        let m = self.m.as_mut().expect("match");
        if m.mode == Mode::Net {
            self.reveal();
            self.net_cmd(NetCommand::GameOver);
        }
    }

    /// Buttons on the game-over panel: 0 = again / rematch / next, 1 = menu.
    fn over_action(&mut self, b: usize) {
        let Some(m) = self.m.as_ref() else { return };
        if !m.battle.over() {
            return;
        }
        if b == 1 {
            self.go_main();
            return;
        }
        match m.mode {
            Mode::Cpu {
                mission: Some(_), ..
            } => {
                self.leave_match();
                self.goto(Screen::Briefing);
            }
            Mode::Cpu { .. } => self.start_cpu(),
            Mode::Hotseat => self.start_hotseat(),
            Mode::Net => self.offer_rematch(),
        }
    }

    fn resign(&mut self) {
        let Some(m) = self.m.as_mut() else { return };
        if m.battle.over() || m.placing.is_some() && m.mode != Mode::Net {
            if m.placing.is_some() {
                self.go_main();
            }
            return;
        }
        let side = match m.mode {
            Mode::Hotseat => m.battle.to_move(),
            _ => m.me(),
        };
        m.battle.resign(side);
        m.say(format!("{} RESIGNED", m.names[side]), 3);
        m.shot = None;
        m.placing = None;
        if m.mode == Mode::Net {
            self.net_send(Msg::Resign);
        }
        self.game_over();
    }

    // ── Saving ──────────────────────────────────────────────────────────

    fn autosave(&mut self) {
        if !self.persist {
            return;
        }
        let Some(m) = self.m.as_ref() else { return };
        if m.mode == Mode::Net
            || m.battle.over()
            || m.placing.is_some()
            || !m.ready.iter().all(|r| *r)
        {
            return;
        }
        let s = Saved {
            fingerprint: Data::get().fingerprint.clone(),
            battle: m.battle.clone(),
            mode: m.mode,
            names: m.names.clone(),
            seed: m.seed,
        };
        if let (Some(p), Ok(text)) = (Self::saved_path(), serde_json::to_string(&s)) {
            if let Err(e) = config::write_atomic(&p, &text) {
                eprintln!("nirutank: could not keep the battle: {e}");
            }
        }
    }

    fn remove_autosave(&self) {
        if self.persist {
            if let Some(p) = Self::saved_path() {
                let _ = std::fs::remove_file(p);
            }
        }
    }

    fn continue_game(&mut self) {
        let saved: Option<Saved> = Self::saved_path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|t| serde_json::from_str(&t).ok());
        match saved {
            Some(s) if s.fingerprint == Data::get().fingerprint => {
                let viewer = if s.mode == Mode::Hotseat {
                    s.battle.to_move()
                } else {
                    0
                };
                let mut m = Match::new(s.battle, s.mode, s.names, viewer, s.seed);
                m.ready = [true, true];
                m.say("BATTLE RESUMED", 2);
                if s.mode == Mode::Hotseat {
                    m.handover_to = Some(viewer);
                    self.screen = Screen::Handover;
                } else {
                    self.screen = Screen::Battle;
                }
                self.m = Some(m);
                self.back_stack.clear();
                self.audio.play(Sfx::Select);
            }
            _ => {
                self.remove_autosave();
                self.toast("THE SAVED BATTLE COULD NOT BE READ");
                self.enter(Screen::Main);
            }
        }
    }

    // ── Network ─────────────────────────────────────────────────────────

    fn net_send(&self, m: Msg) {
        self.net_cmd(NetCommand::Send(m));
    }

    fn net_cmd(&self, c: NetCommand) {
        if let Some(n) = &self.net {
            n.send(c);
        }
    }

    fn start_host(&mut self) {
        let cfg = HostConfig {
            port: self.cfg.port,
            name: self.cfg.player_name.clone(),
            discovery_port: net::DISCOVERY_PORT,
            announce: self.announce,
        };
        match NetSession::host(cfg, self.wake.clone()) {
            Ok(s) => {
                self.net = Some(s);
                self.host_addresses = net::local_addresses()
                    .into_iter()
                    .filter(|ip| !ip.is_loopback())
                    .map(|ip| ip.to_string())
                    .take(4)
                    .collect();
                self.goto(Screen::Hosting);
                self.audio.play(Sfx::Select);
            }
            Err(e) => {
                self.toast(format!("CANNOT HOST: {e}"));
                self.audio.play(Sfx::Illegal);
            }
        }
    }

    fn start_join_screen(&mut self) {
        if self.discovery.is_none() {
            match Discovery::start(net::DISCOVERY_PORT, self.wake.clone()) {
                Ok(d) => self.discovery = Some(d),
                Err(e) => self.error = Some(format!("LAN SEARCH UNAVAILABLE: {e}")),
            }
        }
        self.fetch_tailscale();
    }

    fn rescan(&mut self) {
        self.discovery = None;
        self.start_join_screen();
        self.audio.play(Sfx::Blip);
        self.toast("SEARCHING...");
    }

    fn fetch_tailscale(&mut self) {
        let slot = self.ts_peers.clone();
        let wake = self.wake.clone();
        std::thread::spawn(move || {
            let peers: Vec<Peer> = net::tailscale_peers()
                .into_iter()
                .filter(|p| p.online)
                .map(|p| Peer {
                    label: p.name.clone(),
                    target: p.ip.to_string(),
                    detail: format!("{} {}", p.ip, p.os.to_uppercase()),
                })
                .collect();
            if let Ok(mut g) = slot.lock() {
                *g = Some(peers);
            }
            wake();
        });
    }

    pub fn connect(&mut self, target: String) {
        self.join_target = target.clone();
        match NetSession::join(&target, self.cfg.player_name.clone(), self.wake.clone()) {
            Ok(s) => {
                self.net = Some(s);
                self.error = None;
                self.goto(Screen::Connecting);
            }
            Err(e) => {
                self.error = Some(format!("{e}").to_uppercase());
                self.audio.play(Sfx::Illegal);
            }
        }
    }

    /// Host: propose a new game to the connected guest.
    fn host_setup(&mut self) {
        let d = Data::get();
        let theatre = self.pick_theatre();
        let size = d.size_of(self.cfg.size).unwrap_or(1);
        let first = self.first_side();
        let s = Setup {
            game_id: self.rng.next_u64() | 1,
            seed: self.rng.next_u64(),
            n: d.sizes[size].n,
            theatre: d.theatres[theatre].id.clone(),
            host_first: first == 0,
            extras: self
                .chosen_extras()
                .into_iter()
                .map(|v| d.vehicles[v].id.clone())
                .collect(),
            rules: d.fingerprint.clone(),
        };
        self.net_send(Msg::Setup(s.clone()));
        self.begin_net(&s, 0);
    }

    fn begin_net(&mut self, s: &Setup, me: usize) {
        let d = Data::get();
        let size = d.size_of(s.n).unwrap_or(1);
        let theatre = d.theatre(&s.theatre).unwrap_or(0);
        let extras: Vec<usize> = s.extras.iter().filter_map(|e| d.vehicle(e)).collect();
        let rules = Rules::new(size, theatre, &extras);
        let map = rules::playable_map(&rules, s.seed);
        let first = if s.host_first { 0 } else { 1 };
        let battle = Battle::new(rules, map, first);
        let peer = self.peer_name.clone().unwrap_or_else(|| "ENEMY".into());
        let mut names = [String::new(), String::new()];
        names[me] = self.cfg.player_name.clone();
        names[1 - me] = font_safe(&peer, 16);
        let mut m = Match::new(battle, Mode::Net, names, me, s.seed);
        let mut salt = [0u8; 16];
        for b in salt.iter_mut() {
            *b = self.rng.next_u64() as u8;
        }
        m.net = Some(NetGame {
            me,
            salt: hex(&salt),
            my_commit: None,
            peer_commit: None,
            pending: None,
            verified: None,
            revealed: false,
            peer_rematch: false,
            my_rematch: false,
            state: NetState::Live,
            game_id: s.game_id,
        });
        self.begin_placement(m, me);
    }

    fn poll_net(&mut self) {
        while let Some(ev) = self.net.as_ref().and_then(|n| n.poll()) {
            self.dirty = true;
            self.net_event(ev);
        }
        // Messages held back while a shot was on screen.
        loop {
            let busy = self.m.as_ref().is_none_or(|m| m.shot.is_some());
            if busy {
                break;
            }
            let Some(msg) = self.m.as_mut().and_then(|m| m.deferred.pop_front()) else {
                break;
            };
            self.game_msg(msg);
        }
    }

    fn net_event(&mut self, ev: NetEvent) {
        match ev {
            NetEvent::Listening { .. } => {}
            NetEvent::PeerConnected { name, .. } => {
                self.audio.play(Sfx::Connect);
                self.toast(format!("{} CONNECTED", font_safe(&name, 16)));
                self.peer_name = Some(name);
                if self.net.as_ref().is_some_and(|n| n.is_host()) {
                    self.host_setup();
                }
            }
            NetEvent::Game(msg) => {
                let defer = self.m.as_ref().is_some_and(|m| m.shot.is_some())
                    && matches!(msg, Msg::Act { .. } | Msg::Resign | Msg::Reveal { .. });
                if defer {
                    if let Some(m) = self.m.as_mut() {
                        m.deferred.push_back(msg);
                    }
                } else {
                    self.game_msg(msg);
                }
            }
            NetEvent::Disconnected { retrying } => {
                if let Some(m) = self.m.as_mut() {
                    if let Some(n) = m.net.as_mut() {
                        n.state = if retrying {
                            NetState::Reconnecting
                        } else {
                            NetState::Gone
                        };
                    }
                    m.say(
                        if retrying {
                            "CONNECTION LOST, RECONNECTING"
                        } else {
                            "CONNECTION LOST"
                        },
                        3,
                    );
                }
            }
            NetEvent::Resumed => {
                if let Some(m) = self.m.as_mut() {
                    if let Some(n) = m.net.as_mut() {
                        n.state = NetState::Live;
                    }
                    m.say("CONNECTION RESTORED", 2);
                }
                self.audio.play(Sfx::Connect);
            }
            NetEvent::PeerLeft => {
                let host = self.net.as_ref().is_some_and(|n| n.is_host());
                if let Some(m) = self.m.as_mut() {
                    if let Some(n) = m.net.as_mut() {
                        n.state = NetState::Gone;
                    }
                    m.say("THE OTHER PLAYER LEFT", 3);
                    if !m.battle.over() {
                        let me = m.me();
                        m.battle.resign(1 - me);
                        m.over_at = Some(self.now);
                    }
                } else if self.screen == Screen::Connecting {
                    self.error = Some("THE HOST CLOSED THE GAME".into());
                    self.net = None;
                    self.enter(Screen::Join);
                }
                if !host && self.m.is_none() {
                    self.net = None;
                }
            }
            NetEvent::Error(e) => {
                self.audio.play(Sfx::Illegal);
                if let Some(m) = self.m.as_mut() {
                    m.say(font_safe(&e.to_uppercase(), 60), 3);
                    if let Some(n) = m.net.as_mut() {
                        n.state = NetState::Gone;
                    }
                } else {
                    self.error = Some(font_safe(&e.to_uppercase(), 60));
                    if self.screen == Screen::Connecting {
                        self.net = None;
                        self.enter(Screen::Join);
                    } else {
                        self.toast(font_safe(&e.to_uppercase(), 50));
                    }
                }
            }
        }
    }

    fn abort(&mut self, why: &str) {
        self.net_cmd(NetCommand::Abort(why.to_string()));
        if let Some(m) = self.m.as_mut() {
            m.say(
                font_safe(&format!("NETWORK ERROR: {why}").to_uppercase(), 60),
                3,
            );
            if let Some(n) = m.net.as_mut() {
                n.state = NetState::Gone;
            }
        }
    }

    /// A game message from the opponent, checked against the rules.
    fn game_msg(&mut self, msg: Msg) {
        let now = self.now;
        let flight = FLIGHT * self.anim_scale();
        match msg {
            Msg::Setup(s) => {
                if self.net.as_ref().is_some_and(|n| n.is_host()) {
                    return;
                }
                let d = Data::get();
                if s.rules != d.fingerprint {
                    self.abort("the rules differ: both players need the same NIRUTANK version");
                    return;
                }
                if d.theatre(&s.theatre).is_none()
                    || d.size_of(s.n).is_none()
                    || s.extras
                        .iter()
                        .any(|e| d.vehicle(e).is_none_or(|v| !d.vehicles[v].unlock))
                {
                    self.abort("unknown map, board size or vehicle");
                    return;
                }
                self.audio.play(Sfx::Connect);
                self.begin_net(&s, 1);
            }
            Msg::Ready { commit } => {
                let Some(m) = self.m.as_mut() else { return };
                let me = m.me();
                if m.ready[1 - me] {
                    self.abort("READY twice");
                    return;
                }
                m.ready[1 - me] = true;
                if let Some(n) = m.net.as_mut() {
                    n.peer_commit = Some(commit);
                }
                m.say("THE ENEMY HAS DEPLOYED", 1);
                if m.ready[me] {
                    self.begin_battle_log();
                }
            }
            Msg::Act { turn, action } => {
                let Some(m) = self.m.as_mut() else { return };
                let me = m.me();
                if !m.ready.iter().all(|r| *r) {
                    self.abort("an action before both sides deployed");
                    return;
                }
                if turn != m.battle.turn {
                    self.abort("an action out of turn");
                    return;
                }
                if let Err(e) = m.battle.check(1 - me, &action) {
                    self.abort(&format!("illegal action: {e}"));
                    return;
                }
                let Some(outcome) = m.battle.resolve(1 - me, &action) else {
                    return;
                };
                self.net_send(Msg::Res {
                    turn,
                    outcome: outcome.clone(),
                });
                let m = self.m.as_mut().expect("match");
                let def = Battle::defender(1 - me, &action);
                let before = m.battle.intel[def].clone();
                m.battle.commit(1 - me, action.clone(), outcome.clone());
                let s = match action.effect() {
                    Effect::Damage => Sfx::Fire,
                    Effect::Reveal => Sfx::Drone,
                    Effect::Smoke => Sfx::Smoke,
                };
                m.shot = Some(Shot {
                    side: 1 - me,
                    action,
                    outcome: Some(outcome),
                    start: now,
                    impact_at: Some(now + flight),
                    landed: false,
                    before: Some(before),
                    end_at: None,
                });
                self.audio.play(s);
                if flight <= 0.0 {
                    self.land();
                }
            }
            Msg::Res { turn, outcome } => {
                let Some(m) = self.m.as_mut() else { return };
                let me = m.me();
                let Some((t, action)) = m.net.as_mut().and_then(|n| n.pending.take()) else {
                    self.abort("an answer to nothing");
                    return;
                };
                if t != turn {
                    self.abort("an answer to another turn");
                    return;
                }
                if let Err(e) = m.battle.plausible(me, &action, &outcome) {
                    self.abort(&format!("impossible answer: {e}"));
                    return;
                }
                let def = Battle::defender(me, &action);
                let before = m.battle.intel[def].clone();
                m.battle.commit(me, action, outcome.clone());
                if let Some(shot) = m.shot.as_mut() {
                    shot.outcome = Some(outcome);
                    shot.before = Some(before);
                    shot.impact_at = Some((shot.start + flight).max(now));
                }
                if flight <= 0.0 {
                    self.land();
                }
            }
            Msg::Reveal { salt, fleet } => {
                let Some(m) = self.m.as_mut() else { return };
                let me = m.me();
                if !m.battle.over() {
                    self.abort("a reveal before the end");
                    return;
                }
                let commit = m
                    .net
                    .as_ref()
                    .and_then(|n| n.peer_commit.clone())
                    .unwrap_or_default();
                let r = rules::verify_reveal(&m.battle, 1 - me, &fleet, &salt, &commit);
                if r.is_ok() {
                    // Show where everything stood.
                    if let Ok(b) = Board::new(&m.battle.map, &m.battle.rules, fleet) {
                        m.battle.boards[1 - me] = Some(b);
                    }
                    m.say("ENEMY PLACEMENT VERIFIED", 2);
                } else {
                    m.say("ENEMY PLACEMENT DID NOT MATCH ITS ANSWERS", 3);
                }
                if let Some(n) = m.net.as_mut() {
                    n.verified = Some(r);
                }
            }
            Msg::Resign => {
                let Some(m) = self.m.as_mut() else { return };
                let me = m.me();
                if m.battle.over() {
                    return;
                }
                m.battle.resign(1 - me);
                m.placing = None;
                m.say("THE ENEMY RESIGNED", 2);
                self.game_over();
            }
            Msg::Rematch(a) => self.rematch_msg(a),
            _ => {}
        }
    }

    /// Reveal our placement at the end, once.
    fn reveal(&mut self) {
        let Some(m) = self.m.as_mut() else { return };
        let me = m.me();
        let Some(n) = m.net.as_mut() else { return };
        if n.revealed || n.my_commit.is_none() {
            return;
        }
        n.revealed = true;
        let salt = n.salt.clone();
        if let Some(b) = &m.battle.boards[me] {
            let fleet = b.fleet.clone();
            self.net_send(Msg::Reveal { salt, fleet });
        }
    }

    fn offer_rematch(&mut self) {
        let host = self.net.as_ref().is_some_and(|n| n.is_host());
        let Some(m) = self.m.as_mut() else { return };
        let Some(n) = m.net.as_mut() else { return };
        if n.state != NetState::Live {
            self.toast("THE OTHER PLAYER IS GONE");
            return;
        }
        if n.peer_rematch {
            if host {
                self.host_setup();
            } else {
                self.net_send(Msg::Rematch(net::Answer::Accept));
                self.toast("WAITING FOR THE HOST");
            }
        } else if !n.my_rematch {
            n.my_rematch = true;
            self.net_send(Msg::Rematch(net::Answer::Offer));
            self.toast("REMATCH OFFERED");
        }
    }

    fn rematch_msg(&mut self, a: net::Answer) {
        let host = self.net.as_ref().is_some_and(|n| n.is_host());
        let Some(m) = self.m.as_mut() else { return };
        if !m.battle.over() {
            return;
        }
        let Some(n) = m.net.as_mut() else { return };
        match a {
            net::Answer::Offer => {
                if n.my_rematch && host {
                    self.host_setup();
                } else if n.my_rematch {
                    self.net_send(Msg::Rematch(net::Answer::Accept));
                } else {
                    n.peer_rematch = true;
                    m.say("THE ENEMY WANTS A REMATCH (ENTER)", 2);
                    self.audio.play(Sfx::Connect);
                }
            }
            net::Answer::Accept => {
                if host && n.my_rematch {
                    self.host_setup();
                }
            }
            net::Answer::Decline => {
                n.my_rematch = false;
                m.say("REMATCH DECLINED", 1);
            }
        }
    }

    // ── Time ────────────────────────────────────────────────────────────

    /// Advance timers, the computer, effects and the network. Returns the
    /// time in seconds until the next frame is due, or None when nothing
    /// moves.
    pub fn update(&mut self) -> Option<f64> {
        let now = self
            .fixed_time
            .unwrap_or_else(|| self.t0.elapsed().as_secs_f64());
        let dt = (now - self.now).clamp(0.0, 0.25);
        self.now = now;
        let due: Vec<Sfx> = self
            .pending_sfx
            .iter()
            .filter(|(t, _)| *t <= now)
            .map(|(_, s)| *s)
            .collect();
        self.pending_sfx.retain(|(t, _)| *t > now);
        for s in due {
            self.audio.play(s);
        }
        if let Some((_, until)) = &self.toast {
            if *until < now {
                self.toast = None;
                self.dirty = true;
            }
        }
        if now - self.last_theme_poll > 1.0 {
            self.last_theme_poll = now;
            if self.theme.poll() {
                self.apply_palette();
            }
        }
        self.poll_net();
        self.tick_match(dt as f32);
        let fast: f64 = 1.0 / 60.0;
        let calm: f64 = 1.0 / 12.0;
        let active = now - self.last_input < IDLE_AFTER;
        let want = match self.screen {
            Screen::Battle | Screen::Place => self.m.as_ref().and_then(|m| {
                if m.shot.is_some() || !m.fx.is_empty() || m.flash.is_some() {
                    Some(fast)
                } else if m.thinking.is_some()
                    || m.cpu_next.is_some()
                    || m.burn_until > now
                    || m.over_at.is_some_and(|t| now - t < 4.0)
                    || m.net
                        .as_ref()
                        .is_some_and(|n| n.state == NetState::Reconnecting || n.pending.is_some())
                {
                    Some(1.0 / 30.0)
                } else if active && self.cfg.sweep && m.placing.is_none() {
                    Some(calm)
                } else if active {
                    Some(0.5)
                } else {
                    None
                }
            }),
            Screen::Pause | Screen::ConfirmResign | Screen::Handover => {
                if active {
                    Some(0.5)
                } else {
                    None
                }
            }
            Screen::Hosting | Screen::Connecting | Screen::Join => Some(calm),
            _ => {
                if active {
                    Some(calm)
                } else {
                    None
                }
            }
        };
        let extra = (self.toast.is_some() || !self.pending_sfx.is_empty()).then_some(0.1);
        match (want, extra) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    fn tick_match(&mut self, dt: f32) {
        let now = self.now;
        let Some(m) = self.m.as_mut() else { return };
        // Effects.
        for p in m.fx.iter_mut() {
            p.age += dt;
            p.x += p.vx * dt;
            p.y += p.vy * dt;
            match p.kind {
                P_SMOKE => {
                    p.vx *= 0.98;
                    p.vy = p.vy * 0.97 - 2.0 * dt;
                }
                P_WATER | P_DIRT => p.vy += 60.0 * dt,
                P_SPARK => {
                    p.vx *= 0.96;
                    p.vy = p.vy * 0.96 + 20.0 * dt;
                }
                _ => {}
            }
        }
        m.fx.retain(|p| p.age < p.life);
        if m.flash.as_ref().is_some_and(|f| f.1 < now) {
            m.flash = None;
        }
        // The shot on screen.
        let mut land = false;
        let mut done = false;
        if let Some(s) = &m.shot {
            if !s.landed && s.impact_at.is_some_and(|t| now >= t) {
                land = true;
            }
            if s.landed && s.end_at.is_some_and(|t| now >= t) {
                done = true;
            }
        }
        if land {
            self.land();
        }
        let Some(m) = self.m.as_mut() else { return };
        if done {
            m.shot = None;
            self.dirty = true;
            if m.mode == Mode::Hotseat && !m.battle.over() {
                let next = m.battle.to_move();
                if next != m.viewer {
                    m.handover_to = Some(next);
                    self.screen = Screen::Handover;
                }
            }
        }
        if self.screen == Screen::Battle || self.screen == Screen::Pause {
            self.drive_cpu();
        }
    }

    fn drive_cpu(&mut self) {
        let now = self.now;
        let self_scale = self.anim_scale();
        let wake = self.wake.clone();
        let Some(m) = self.m.as_mut() else { return };
        let Some(cpu) = m.cpu_side() else { return };
        if m.battle.over() || m.battle.to_move() != cpu || m.shot.is_some() || m.placing.is_some() {
            return;
        }
        if let Some((a, at)) = m.cpu_next.clone() {
            if now >= at {
                m.cpu_next = None;
                self.act(cpu, a);
            }
            return;
        }
        let Mode::Cpu { level, .. } = m.mode else {
            return;
        };
        match &m.thinking {
            None => {
                let view = View::of(&m.battle, cpu);
                let seed = m.seed ^ (m.battle.turn as u64).wrapping_mul(0x9e37_79b9);
                m.thinking = Some((Worker::start(view, level, seed, wake), now));
            }
            Some((w, started)) => {
                if let Some(a) = w.poll() {
                    let at = (started + 0.75 * self_scale.max(0.1)).max(now);
                    m.thinking = None;
                    m.cpu_next = Some((a, at));
                }
            }
        }
    }

    /// Draw the current screen.
    pub fn draw(&mut self, c: &mut Canvas) {
        super::draw::draw(self, c);
        self.dirty = false;
    }
}

/// Where a vehicle's origin goes so that it sits under the cursor.
pub fn ghost_origin(v: usize, o: u8, c: (i32, i32)) -> Placed {
    let cells = &Data::get().vehicles[v].orients[(o % 4) as usize];
    // The cursor holds the vehicle's first cell.
    let (fx, fy) = cells[0];
    Placed {
        x: c.0 - fx,
        y: c.1 - fy,
        o,
    }
}

fn cycle(values: &[&str], cur: &str, dir: i32) -> String {
    let i = values.iter().position(|v| *v == cur).unwrap_or(0) as i32;
    values[((i + dir).rem_euclid(values.len() as i32)) as usize].to_string()
}

fn palette_value(name: &str, theme: &ThemeWatch) -> String {
    match name {
        "auto" if theme.available() => "NIRUX THEME".into(),
        "auto" => "FIELD MAP".into(),
        n => palette::label(n).into(),
    }
}

/// Text the pixel font can show, cut to `max` characters.
pub fn font_safe(s: &str, max: usize) -> String {
    super::font::clip(&super::font::plain(s), max)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    pub fn app() -> App {
        let cfg = Config {
            player_name: "TEST".into(),
            port: 0,
            animation: "off".into(),
            ..Config::default()
        };
        let mut a = App::new(
            cfg,
            Options {
                audio: false,
                theme: ThemeWatch::fixed(None),
                wake: Arc::new(|| {}),
                persist: false,
            },
        );
        a.announce = false;
        a
    }

    fn pump(apps: &mut [&mut App], secs: f64, done: impl Fn(&[&mut App]) -> bool) -> bool {
        let end = Instant::now() + Duration::from_secs_f64(secs);
        while Instant::now() < end {
            for a in apps.iter_mut() {
                a.update();
            }
            if done(apps) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        false
    }

    #[test]
    fn keyboard_reaches_a_battle_and_fires() {
        let mut a = app();
        a.input(Input::Key(Key::Enter));
        assert_eq!(a.screen, Screen::Main);
        a.input(Input::Key(Key::Down));
        a.input(Input::Key(Key::Enter));
        assert_eq!(a.screen, Screen::SetupCpu);
        a.cfg.first = "you".into();
        // START is the second to last row.
        let start = a
            .items()
            .iter()
            .position(|i| i.act == Act::StartCpu)
            .unwrap();
        a.sel = start;
        a.input(Input::Key(Key::Enter));
        assert_eq!(a.screen, Screen::Place);
        a.input(Input::Key(Key::Char('a')));
        a.input(Input::Key(Key::Char('f')));
        assert_eq!(a.screen, Screen::Battle);
        let m = a.m.as_ref().unwrap();
        assert!(m.my_turn());
        // Fire at a cell that can be targeted.
        let (x, y) = (0..10)
            .flat_map(|y| (0..10).map(move |x| (x, y)))
            .find(|&(x, y)| m.battle.intel[1].targetable(&m.battle.map, x, y))
            .unwrap();
        a.m.as_mut().unwrap().cursor = (x, y);
        a.input(Input::Key(Key::Enter));
        assert_eq!(a.m.as_ref().unwrap().battle.turn, 1);
        // The computer answers.
        assert!(pump(&mut [&mut a], 10.0, |x| x[0]
            .m
            .as_ref()
            .unwrap()
            .battle
            .turn
            == 2));
        a.input(Input::Key(Key::Escape));
        assert_eq!(a.screen, Screen::Pause);
        a.input(Input::Key(Key::Escape));
        assert_eq!(a.screen, Screen::Battle);
    }

    #[test]
    fn placement_by_hand_rotates_and_refuses_overlaps() {
        let mut a = app();
        a.cfg.size = 8;
        a.start_hotseat();
        let m = a.m.as_mut().unwrap();
        let rules = m.battle.rules.clone();
        let map = m.battle.map.clone();
        // Find a free open spot for the first vehicle across.
        let p = m.placing.as_mut().unwrap();
        let spot = (0..8)
            .flat_map(|y| (0..8).map(move |x| (x, y)))
            .find(|&c| {
                can_place(
                    &map,
                    &rules,
                    &p.fleet,
                    0,
                    ghost_origin(rules.roster[0], 0, c),
                )
            })
            .unwrap();
        p.cursor = spot;
        a.input(Input::Key(Key::Enter));
        let p = a.m.as_ref().unwrap().placing.as_ref().unwrap();
        assert!(p.fleet[0].is_some());
        assert_eq!(p.sel, 1);
        // The same spot again is refused for the next vehicle.
        a.input(Input::Key(Key::Char('r')));
        assert_eq!(a.m.as_ref().unwrap().placing.as_ref().unwrap().orient, 1);
        let before =
            a.m.as_ref()
                .unwrap()
                .placing
                .as_ref()
                .unwrap()
                .fleet
                .clone();
        a.m.as_mut().unwrap().placing.as_mut().unwrap().cursor = spot;
        a.input(Input::Key(Key::Enter));
        // Clicking the placed jeep picked it up instead.
        let p = a.m.as_ref().unwrap().placing.as_ref().unwrap();
        assert!(p.fleet[0].is_none() || p.fleet != before);
        // Auto places the rest; finishing hands over to player 2.
        a.input(Input::Key(Key::Char('a')));
        a.input(Input::Key(Key::Char('f')));
        assert_eq!(a.screen, Screen::Handover);
        a.input(Input::Key(Key::Enter));
        assert_eq!(a.screen, Screen::Place);
        assert_eq!(a.m.as_ref().unwrap().placing.as_ref().unwrap().side, 1);
        a.input(Input::Key(Key::Char('a')));
        a.input(Input::Key(Key::Char('f')));
        assert_eq!(a.screen, Screen::Handover);
        a.input(Input::Key(Key::Enter));
        assert_eq!(a.screen, Screen::Battle);
        let m = a.m.as_ref().unwrap();
        assert_eq!(m.viewer, m.battle.first);
        assert!(m.my_turn());
    }

    #[test]
    fn campaign_victory_unlocks() {
        let mut a = app();
        let d = Data::get();
        a.mission = 2;
        a.start_mission();
        a.input(Input::Key(Key::Char('a')));
        a.input(Input::Key(Key::Char('f')));
        // Win by destroying every enemy vehicle with the known board.
        let m = a.m.as_mut().unwrap();
        let enemy = m.battle.boards[1].clone().unwrap();
        let rules = m.battle.rules.clone();
        let targets: Vec<(i32, i32)> = enemy
            .fleet
            .iter()
            .enumerate()
            .flat_map(|(i, p)| cells_of(rules.roster[i], *p))
            .collect();
        let mut guard = 0;
        while !a.m.as_ref().unwrap().battle.over() {
            guard += 1;
            assert!(guard < 20_000, "the campaign battle does not end");
            let m = a.m.as_mut().unwrap();
            if m.battle.to_move() == 0 && m.shot.is_none() {
                let t = targets
                    .iter()
                    .copied()
                    .find(|&(x, y)| m.battle.intel[1].targetable(&m.battle.map, x, y))
                    .unwrap();
                a.fire_at(t);
            }
            a.update();
            std::thread::sleep(Duration::from_millis(2));
        }
        let m = a.m.as_ref().unwrap();
        assert_eq!(m.battle.winner, Some(0));
        assert!(a.progress.won.contains(&d.missions[2].id));
        assert!(a.progress.theatre_open(d.theatre("fjord").unwrap()));
        assert_eq!(m.news, vec!["NEW THEATRE: FJORD".to_string()]);
    }

    #[test]
    fn network_battle_between_two_apps() {
        let mut host = app();
        host.cfg.size = 8;
        host.cfg.first = "you".into();
        host.start_host();
        let port = host
            .net
            .as_ref()
            .and_then(|n| n.local_port())
            .expect("listening");
        let mut guest = app();
        guest.cfg.player_name = "GUEST".into();
        guest.connect(format!("127.0.0.1:{port}"));
        assert!(pump(&mut [&mut host, &mut guest], 8.0, |x| x
            .iter()
            .all(|a| a.screen == Screen::Place)));
        assert_eq!(host.m.as_ref().unwrap().me(), 0);
        assert_eq!(guest.m.as_ref().unwrap().me(), 1);
        assert_eq!(
            host.m.as_ref().unwrap().battle.map,
            guest.m.as_ref().unwrap().battle.map
        );
        assert_eq!(host.m.as_ref().unwrap().names[1], "GUEST");
        for a in [&mut host, &mut guest] {
            a.input(Input::Key(Key::Char('a')));
            a.input(Input::Key(Key::Char('f')));
        }
        assert!(pump(&mut [&mut host, &mut guest], 5.0, |x| x
            .iter()
            .all(|a| a.m.as_ref().unwrap().ready.iter().all(|r| *r))));
        // The guest never learns the host's placement during the battle.
        assert!(guest.m.as_ref().unwrap().battle.boards[0].is_none());
        assert!(host.m.as_ref().unwrap().battle.boards[1].is_none());
        // The guest may not fire first.
        assert!(!guest.m.as_ref().unwrap().my_turn());
        // Play it out: each fires at the first cell it can.
        let mut guard = 0;
        loop {
            guard += 1;
            assert!(guard < 40_000, "the battle does not end");
            for a in [&mut host, &mut guest] {
                a.update();
                let m = a.m.as_mut().unwrap();
                if m.my_turn() {
                    let me = m.me();
                    let n = m.battle.rules.n as i32;
                    let t = (0..n)
                        .flat_map(|y| (0..n).map(move |x| (x, y)))
                        .find(|&(x, y)| m.battle.intel[1 - me].targetable(&m.battle.map, x, y))
                        .unwrap();
                    m.weapon = Weapon::Ammo(0);
                    a.fire_at(t);
                }
            }
            if host.m.as_ref().unwrap().battle.over() && guest.m.as_ref().unwrap().battle.over() {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(
            host.m.as_ref().unwrap().battle.log.len(),
            guest.m.as_ref().unwrap().battle.log.len()
        );
        // Both reveal; both verify the other.
        assert!(pump(&mut [&mut host, &mut guest], 5.0, |x| x.iter().all(
            |a| a
                .m
                .as_ref()
                .unwrap()
                .net
                .as_ref()
                .unwrap()
                .verified
                .is_some()
        )));
        for a in [&host, &guest] {
            assert_eq!(
                a.m.as_ref().unwrap().net.as_ref().unwrap().verified,
                Some(Ok(()))
            );
        }
        // A rematch starts a new game, the guest is placing again.
        host.offer_rematch();
        assert!(pump(&mut [&mut host, &mut guest], 5.0, |x| x[1]
            .m
            .as_ref()
            .unwrap()
            .net
            .as_ref()
            .unwrap()
            .peer_rematch));
        guest.offer_rematch();
        assert!(pump(&mut [&mut host, &mut guest], 8.0, |x| x.iter().all(
            |a| a.screen == Screen::Place && !a.m.as_ref().unwrap().battle.over()
        )));
    }

    #[test]
    fn dropped_connection_resumes_mid_battle() {
        let mut host = app();
        host.cfg.size = 8;
        host.cfg.first = "you".into();
        host.start_host();
        let port = host.net.as_ref().and_then(|n| n.local_port()).unwrap();
        let mut guest = app();
        guest.connect(format!("127.0.0.1:{port}"));
        assert!(pump(&mut [&mut host, &mut guest], 8.0, |x| x
            .iter()
            .all(|a| a.screen == Screen::Place)));
        for a in [&mut host, &mut guest] {
            a.input(Input::Key(Key::Char('a')));
            a.input(Input::Key(Key::Char('f')));
        }
        assert!(pump(&mut [&mut host, &mut guest], 5.0, |x| x.iter().all(
            |a| a.m.as_ref().unwrap().my_turn() || a.m.as_ref().unwrap().ready == [true, true]
        )));
        // The connection drops right after the host fires.
        let m = host.m.as_ref().unwrap();
        let t = (0..8)
            .flat_map(|y| (0..8).map(move |x| (x, y)))
            .find(|&(x, y)| m.battle.intel[1].targetable(&m.battle.map, x, y))
            .unwrap();
        host.net.as_ref().unwrap().debug_drop_connection();
        std::thread::sleep(Duration::from_millis(50));
        host.fire_at(t);
        assert!(pump(&mut [&mut host, &mut guest], 15.0, |x| x
            .iter()
            .all(|a| a.m.as_ref().unwrap().battle.turn == 1)));
        assert!(pump(&mut [&mut host, &mut guest], 5.0, |x| x.iter().all(
            |a| a.m.as_ref().unwrap().net.as_ref().unwrap().state == NetState::Live
        )));
        assert_eq!(
            host.m.as_ref().unwrap().battle.log,
            guest.m.as_ref().unwrap().battle.log
        );
    }
}
