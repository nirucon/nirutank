//! Colour palettes. Four built-in looks: FIELD (an old military map, with
//! a green radar screen for the enemy sector), RADAR (all green
//! phosphor), AMBER and NOIR; and, on NIRUX, one derived from the active
//! desktop theme. Every palette goes through [`Palette::fix_contrast`] so
//! text and markers stay readable whatever the theme.
//!
//! The NIRUX theme is read the way NIRUX apps do (NIRUKIT's contract): the
//! `theme` in `~/.config/niruwm/config.toml`, a user theme file
//! `~/.config/niruwm/themes/NAME.toml` (top-level keys or `[colors]`) over
//! the built-in colours, then the `[colors]` of `appearance.toml`. The game
//! polls the files' modification times once a second and switches live.
use super::canvas::{blend, contrast, luminance};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Base and detail colour of one terrain look.
pub type Pair = (u32, u32);

#[derive(Clone, Debug, PartialEq)]
pub struct Palette {
    pub name: String,
    pub bg: u32,
    pub border: u32,
    pub text: u32,
    pub muted: u32,
    pub accent: u32,
    pub panel: u32,
    pub panel_light: u32,
    pub panel_dark: u32,
    pub good: u32,
    pub bad: u32,
    pub warn: u32,
    /// Grid lines over your own sector.
    pub grid: u32,
    /// The radar screen of the enemy sector, darkest to brightest.
    pub radar: [u32; 5],
    /// Terrain of your own sector: open, forest, hills, water, sand,
    /// dunes, palms, ruins, snow, ice.
    pub terrain: [Pair; 10],
    /// Your vehicles: outline, shade, body, light, detail.
    pub hull: [u32; 5],
    /// Burnt wrecks: dark, mid, light.
    pub wreck: [u32; 3],
    /// Flames: dark, mid, bright.
    pub fire: [u32; 3],
    /// Smoke: dark, light.
    pub smoke: [u32; 2],
    /// Snow in the storm.
    pub snow: u32,
}

/// The palette names the settings screen cycles through.
pub const BUILTIN: [&str; 4] = ["field", "radar", "amber", "noir"];

/// Terrain looks in the order of [`Palette::terrain`].
pub const LOOKS: [&str; 10] = [
    "open", "forest", "hills", "water", "sand", "dunes", "palms", "ruins", "snow", "ice",
];

pub fn label(name: &str) -> &'static str {
    match name {
        "nirux" => "NIRUX THEME",
        "field" => "FIELD MAP",
        "radar" => "RADAR",
        "amber" => "AMBER",
        "noir" => "NOIR",
        _ => "AUTO",
    }
}

const FIELD_TERRAIN: [Pair; 10] = [
    (0xb3ad82, 0x9f9a70),
    (0x5c7a3a, 0x40592a),
    (0xa88d5c, 0x846c43),
    (0x557c8f, 0x86aabb),
    (0xd6bd86, 0xc0a56e),
    (0xc39a5d, 0x9d7743),
    (0x8a9a4a, 0x5c6b2e),
    (0x8c857a, 0x5f594f),
    (0xe6eaec, 0xbfcbd3),
    (0x9cc4d6, 0xd9edf5),
];

impl Palette {
    pub fn builtin(name: &str) -> Palette {
        let mut p = match name {
            "radar" => Self::mono(
                "radar",
                [
                    0x020d05, 0x07210f, 0x0f4a22, 0x1d7a38, 0x33b852, 0x5cf07a, 0xb8ffc4,
                ],
            ),
            "amber" => Self::mono(
                "amber",
                [
                    0x140c02, 0x2a1a05, 0x5e3a08, 0x9a6410, 0xd99a1e, 0xffc24a, 0xffe2a0,
                ],
            ),
            "noir" => Self::mono(
                "noir",
                [
                    0x0b0b0c, 0x1c1c1f, 0x38383c, 0x5c5c62, 0x8d8d92, 0xc4c4c8, 0xf0f0f0,
                ],
            ),
            _ => Palette {
                name: "field".into(),
                bg: 0x1c2016,
                border: 0x0e100a,
                text: 0xece5c8,
                muted: 0xa39d7e,
                accent: 0xe0b85a,
                panel: 0x252a1c,
                panel_light: 0x56603d,
                panel_dark: 0x0d0f09,
                good: 0x9bd16f,
                bad: 0xe8643f,
                warn: 0xf0c04a,
                grid: 0x2e3324,
                radar: [0x03170a, 0x083019, 0x11542a, 0x239447, 0x7af59a],
                terrain: FIELD_TERRAIN,
                hull: [0x15180e, 0x3c4a26, 0x5f7340, 0x8ea25e, 0xd8cf8a],
                wreck: [0x141210, 0x2f2b25, 0x55504a],
                fire: [0x96301a, 0xe8662c, 0xffd860],
                smoke: [0x5e5e58, 0x9c9c94],
                snow: 0xf4f8ff,
            },
        };
        p.fix_contrast();
        p
    }

    /// A one-colour phosphor screen from seven shades, darkest first.
    fn mono(name: &str, s: [u32; 7]) -> Palette {
        let t = |a: usize, b: usize| (s[a], s[b]);
        Palette {
            name: name.into(),
            bg: s[0],
            border: blend(s[0], 0, 0.5),
            text: s[5],
            muted: s[4],
            accent: s[6],
            panel: blend(s[0], s[1], 0.6),
            panel_light: s[3],
            panel_dark: blend(s[0], 0, 0.6),
            good: s[6],
            bad: s[6],
            warn: s[5],
            grid: s[1],
            radar: [s[0], s[1], s[2], s[3], s[6]],
            terrain: [
                t(2, 1),
                t(3, 2),
                t(3, 4),
                t(1, 2),
                t(2, 3),
                t(3, 2),
                t(3, 4),
                t(3, 1),
                t(4, 3),
                t(4, 5),
            ],
            hull: [s[0], s[3], s[4], s[5], s[6]],
            wreck: [s[0], s[1], s[2]],
            fire: [s[4], s[5], s[6]],
            smoke: [s[2], s[4]],
            snow: s[6],
        }
    }

    /// A palette from the NIRUX theme: the chrome in the theme's colours,
    /// the radar in its focus colour, the field map tinted by it.
    pub fn from_nirux(t: &NiruxTheme) -> Palette {
        let bg = t.background;
        let fg = t.foreground;
        let light = luminance(bg) > 0.35;
        let dark_base = if light {
            blend(fg, 0x000000, 0.55)
        } else {
            blend(bg, 0x000000, 0.35)
        };
        // The radar ramp: from near black to the focus colour, brightened.
        let hi = blend(t.focus, 0xffffff, 0.45);
        let radar = [
            blend(dark_base, 0x000000, 0.5),
            blend(dark_base, t.focus, 0.18),
            blend(dark_base, t.focus, 0.38),
            blend(dark_base, t.focus, 0.68),
            hi,
        ];
        let mut terrain = FIELD_TERRAIN;
        for pair in terrain.iter_mut() {
            pair.0 = blend(pair.0, bg, 0.22);
            pair.1 = blend(pair.1, bg, 0.22);
        }
        let mut p = Palette {
            name: "nirux".into(),
            bg,
            border: blend(bg, 0x000000, 0.35),
            text: fg,
            muted: t.muted,
            accent: t.focus,
            panel: if light {
                blend(bg, 0xffffff, 0.25)
            } else {
                blend(bg, 0x000000, 0.25)
            },
            panel_light: blend(bg, fg, 0.25),
            panel_dark: blend(bg, 0x000000, 0.5),
            good: t.success,
            bad: t.error,
            warn: t.warning,
            grid: blend(bg, fg, 0.12),
            radar,
            terrain,
            hull: [
                0x111111,
                blend(0x3c4a26, t.focus, 0.25),
                blend(0x5f7340, t.focus, 0.25),
                blend(0x8ea25e, t.focus, 0.2),
                blend(0xd8cf8a, fg, 0.3),
            ],
            wreck: [0x141210, 0x2f2b25, 0x55504a],
            fire: [blend(t.error, 0x000000, 0.3), 0xe8662c, 0xffd860],
            smoke: [0x5e5e58, 0x9c9c94],
            snow: 0xf4f8ff,
        };
        p.fix_contrast();
        p
    }

    /// Text and markers must read on the backgrounds they sit on.
    pub fn fix_contrast(&mut self) {
        if contrast(self.text, self.bg) < 4.5 {
            self.text = push(self.text, self.bg, 4.5, luminance(self.bg) < 0.4);
        }
        if contrast(self.text, self.panel) < 4.5 {
            self.panel = push(self.panel, self.text, 4.5, luminance(self.text) < 0.4);
        }
        if contrast(self.muted, self.panel) < 2.6 {
            self.muted = push(self.muted, self.panel, 2.6, luminance(self.panel) < 0.4);
        }
        if contrast(self.accent, self.panel) < 3.0 {
            self.accent = push(self.accent, self.panel, 3.0, luminance(self.panel) < 0.4);
        }
        for c in [&mut self.good, &mut self.bad, &mut self.warn] {
            if contrast(*c, self.panel) < 2.5 {
                *c = push(*c, self.panel, 2.5, luminance(self.panel) < 0.4);
            }
        }
        // The radar's brightest shade must stand out on its darkest.
        if contrast(self.radar[4], self.radar[0]) < 5.0 {
            self.radar[4] = push(self.radar[4], self.radar[0], 5.0, true);
        }
    }

    /// Colours of a terrain look (unknown looks are drawn as open ground).
    pub fn look(&self, look: &str) -> (usize, Pair) {
        let i = LOOKS.iter().position(|l| *l == look).unwrap_or(0);
        (i, self.terrain[i])
    }

    /// A colour as the radar screen shows it: its brightness on the radar
    /// ramp, kept dim so the markers stand out.
    pub fn radarize(&self, c: u32) -> u32 {
        let l = luminance(c).sqrt().clamp(0.0, 1.0);
        let pos = l * 2.6;
        let i = (pos as usize).min(2);
        blend(self.radar[i], self.radar[i + 1], pos - i as f32)
    }
}

/// Move `c` toward white (`up`) or black until it has `ratio` against
/// `other`. Gives up at pure white or black.
fn push(c: u32, other: u32, ratio: f32, up: bool) -> u32 {
    let target = if up { 0xffffff } else { 0x000000 };
    let mut t = 0.0;
    let mut out = c;
    while contrast(out, other) < ratio && t < 1.0 {
        t += 0.04;
        out = blend(c, target, t);
    }
    if contrast(out, other) < ratio {
        let alt = if up { 0x000000 } else { 0xffffff };
        let mut t = 0.0;
        let mut o2 = c;
        while contrast(o2, other) < ratio && t < 1.0 {
            t += 0.04;
            o2 = blend(c, alt, t);
        }
        if contrast(o2, other) > contrast(out, other) {
            return o2;
        }
    }
    out
}

/// The colours of the active NIRUX theme.
#[derive(Clone, Debug, PartialEq)]
pub struct NiruxTheme {
    pub name: String,
    pub background: u32,
    pub foreground: u32,
    pub muted: u32,
    pub border: u32,
    pub focus: u32,
    pub success: u32,
    pub warning: u32,
    pub error: u32,
}

const NIRUX_BUILTINS: &[(&str, [u32; 5])] = &[
    (
        "niru-noir",
        [0x0f0f10, 0xe5e5e5, 0xa8a8a8, 0x2a2a2d, 0x5a5a60],
    ),
    (
        "niru-nord",
        [0x2e3440, 0xeceff4, 0x9aa5b1, 0x3b4252, 0x88c0d0],
    ),
    (
        "niru-satie",
        [0x141414, 0xdedad4, 0x8f8b86, 0x2a2724, 0xb08d7d],
    ),
    (
        "niru-carl-larsson",
        [0xf3ece0, 0x3b3228, 0x7d6f5f, 0xd8cdbb, 0xa63d2f],
    ),
    (
        "niru-forest-vigil",
        [0x0b100c, 0xd8ded2, 0x96a292, 0x2b362c, 0x8aa87e],
    ),
    (
        "niru-blood-of-urdr",
        [0x120808, 0xe8d6cf, 0xb09a92, 0x3a1d1b, 0xc96050],
    ),
    (
        "niru-root-and-stone",
        [0x17100b, 0xeadfd2, 0xb5a08c, 0x3a2a1e, 0xc19768],
    ),
    (
        "niru-blue-horizon",
        [0x0b1821, 0xdce6eb, 0x93a6b2, 0x243846, 0x86aec8],
    ),
    (
        "niru-the-norns",
        [0x111110, 0xece9e4, 0xa6a19b, 0x3b3936, 0xc9c2b9],
    ),
    (
        "niru-winter-nights",
        [0x1f232b, 0xead9c3, 0xb9aa9a, 0x4e5157, 0xd8c4aa],
    ),
];

fn parse_hex(s: &str) -> Option<u32> {
    let s = s.trim().trim_start_matches('#');
    (s.len() == 6 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| u32::from_str_radix(s, 16).ok())
        .flatten()
}

fn read_toml(path: &Path) -> Option<toml::Value> {
    let text = std::fs::read_to_string(path).ok()?;
    if text.len() > 1 << 20 {
        return None;
    }
    text.parse::<toml::Value>().ok()
}

/// `~/.config/niruwm`, or `None` when this is not a NIRUX desktop.
pub fn niruwm_dir() -> Option<PathBuf> {
    let base = crate::config::config_base()?;
    let d = base.join("niruwm");
    d.join("config.toml").is_file().then_some(d)
}

/// Read the active NIRUX theme from a niruwm config directory.
pub fn load_nirux(dir: &Path) -> Option<NiruxTheme> {
    let config = read_toml(&dir.join("config.toml"))?;
    let name = config
        .get("theme")
        .and_then(|v| v.as_str())
        .unwrap_or("niru-noir")
        .to_string();
    let base = NIRUX_BUILTINS
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, c)| *c)
        .unwrap_or(NIRUX_BUILTINS[0].1);
    let light = luminance(base[0]) > 0.3;
    let mut t = NiruxTheme {
        name: name.clone(),
        background: base[0],
        foreground: base[1],
        muted: base[2],
        border: base[3],
        focus: base[4],
        success: if light { 0x2f6f41 } else { 0x8fbf7f },
        warning: if light { 0x8c5c1a } else { 0xd7b36a },
        error: if light { 0x9b3737 } else { 0xd77a7a },
    };
    let set = |t: &mut NiruxTheme, key: &str, c: u32| match key {
        "background" => t.background = c,
        "foreground" => t.foreground = c,
        "muted" => t.muted = c,
        "border" => t.border = c,
        "focus" | "accent" => t.focus = c,
        "success" => t.success = c,
        "warning" => t.warning = c,
        "error" => t.error = c,
        _ => {}
    };
    if let Some(file) = read_toml(&dir.join("themes").join(format!("{name}.toml"))) {
        let table = file.get("colors").unwrap_or(&file);
        if let Some(tab) = table.as_table() {
            for (k, v) in tab {
                if let Some(c) = v.as_str().and_then(parse_hex) {
                    set(&mut t, k, c);
                }
            }
        }
    }
    if let Some(file) = read_toml(&dir.join("appearance.toml")) {
        if let Some(tab) = file.get("colors").and_then(|v| v.as_table()) {
            for (k, v) in tab {
                if let Some(c) = v.as_str().and_then(parse_hex) {
                    set(&mut t, k, c);
                }
            }
        }
    }
    Some(t)
}

/// Watches the NIRUX theme files and reports when the theme changed.
pub struct ThemeWatch {
    dir: Option<PathBuf>,
    stamp: Vec<Option<SystemTime>>,
    pub theme: Option<NiruxTheme>,
}

impl ThemeWatch {
    pub fn new() -> Self {
        let dir = niruwm_dir();
        let mut w = ThemeWatch {
            dir,
            stamp: Vec::new(),
            theme: None,
        };
        w.poll();
        w
    }

    /// For tests and screenshots: a fixed theme.
    pub fn fixed(theme: Option<NiruxTheme>) -> Self {
        ThemeWatch {
            dir: None,
            stamp: Vec::new(),
            theme,
        }
    }

    pub fn available(&self) -> bool {
        self.theme.is_some()
    }

    fn files(&self) -> Vec<PathBuf> {
        let Some(d) = &self.dir else {
            return Vec::new();
        };
        let mut v = vec![d.join("config.toml"), d.join("appearance.toml")];
        if let Some(t) = &self.theme {
            v.push(d.join("themes").join(format!("{}.toml", t.name)));
        }
        v
    }

    /// Re-read when a file changed. True when the theme is different.
    pub fn poll(&mut self) -> bool {
        let Some(dir) = self.dir.clone() else {
            return false;
        };
        let stamp: Vec<Option<SystemTime>> = self
            .files()
            .iter()
            .map(|f| std::fs::metadata(f).and_then(|m| m.modified()).ok())
            .collect();
        if stamp == self.stamp && self.theme.is_some() {
            return false;
        }
        self.stamp = stamp;
        let new = load_nirux(&dir);
        // The theme file list depends on the name; refresh the stamps.
        let changed = new != self.theme;
        self.theme = new;
        self.stamp = self
            .files()
            .iter()
            .map(|f| std::fs::metadata(f).and_then(|m| m.modified()).ok())
            .collect();
        changed
    }
}

impl Default for ThemeWatch {
    fn default() -> Self {
        Self::new()
    }
}

/// The palette for a configured name ("auto" picks the NIRUX theme when
/// there is one, else the field map).
pub fn resolve(name: &str, watch: &ThemeWatch) -> Palette {
    match (name, &watch.theme) {
        ("nirux" | "auto", Some(t)) => Palette::from_nirux(t),
        ("nirux" | "auto", None) => Palette::builtin("field"),
        (n, _) => Palette::builtin(n),
    }
}

/// The names the settings screen offers, in order.
pub fn choices(watch: &ThemeWatch) -> Vec<&'static str> {
    let mut v = Vec::new();
    if watch.available() {
        v.push("nirux");
    }
    v.extend(BUILTIN);
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(p: &Palette) {
        assert!(contrast(p.text, p.bg) >= 4.4, "{} text", p.name);
        assert!(contrast(p.text, p.panel) >= 4.4, "{} panel text", p.name);
        assert!(contrast(p.accent, p.panel) >= 2.9, "{} accent", p.name);
        assert!(contrast(p.radar[4], p.radar[0]) >= 4.9, "{} radar", p.name);
        // Water and open ground must not look the same.
        assert!(p.terrain[0] != p.terrain[3], "{} water", p.name);
    }

    #[test]
    fn builtins_are_readable() {
        for n in BUILTIN {
            check(&Palette::builtin(n));
        }
    }

    #[test]
    fn every_nirux_theme_is_readable() {
        for (name, c) in NIRUX_BUILTINS {
            let t = NiruxTheme {
                name: name.to_string(),
                background: c[0],
                foreground: c[1],
                muted: c[2],
                border: c[3],
                focus: c[4],
                success: 0x8fbf7f,
                warning: 0xd7b36a,
                error: 0xd77a7a,
            };
            check(&Palette::from_nirux(&t));
        }
        let grey = NiruxTheme {
            name: "grey".into(),
            background: 0x808080,
            foreground: 0x808080,
            muted: 0x808080,
            border: 0x808080,
            focus: 0x808080,
            success: 0x808080,
            warning: 0x808080,
            error: 0x808080,
        };
        check(&Palette::from_nirux(&grey));
    }

    #[test]
    fn radar_keeps_brightness_order() {
        let p = Palette::builtin("field");
        let water = p.radarize(p.terrain[3].0);
        let snow = p.radarize(p.terrain[8].0);
        assert!(luminance(snow) > luminance(water));
    }

    #[test]
    fn reads_theme_files() {
        let d = std::env::temp_dir().join(format!("nirutank-theme-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("themes")).unwrap();
        std::fs::write(d.join("config.toml"), "theme = \"mine\"\n").unwrap();
        std::fs::write(
            d.join("themes/mine.toml"),
            "[colors]\nbackground = \"#102030\"\nfocus = \"abcdef\"\n",
        )
        .unwrap();
        std::fs::write(
            d.join("appearance.toml"),
            "[colors]\nforeground = \"#fafafa\"\n",
        )
        .unwrap();
        let t = load_nirux(&d).unwrap();
        assert_eq!(t.background, 0x102030);
        assert_eq!(t.focus, 0xabcdef);
        assert_eq!(t.foreground, 0xfafafa);
        let _ = std::fs::remove_dir_all(&d);
    }
}
