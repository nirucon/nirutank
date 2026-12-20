//! Settings in `~/.config/nirutank/config.toml` (on Windows
//! `%APPDATA%\nirutank\config.toml`), campaign progress and the battle in
//! progress in `~/.local/share/nirutank` (`%APPDATA%\nirutank`).
//!
//! The folders are resolved here rather than with the dirs crate, whose
//! helper dependency is MPL-licensed: XDG on Linux, `%APPDATA%` on Windows.
use crate::data::{Data, Level};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::PathBuf;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Config {
    /// auto, nirux, field, radar, amber or noir.
    pub palette: String,
    pub crt: bool,
    pub sound: bool,
    /// 0 to 10.
    pub volume: u8,
    /// The radar line sweeping over the enemy sector.
    pub sweep: bool,
    /// off, fast or normal.
    pub animation: String,
    pub player_name: String,
    /// easy, normal or hard.
    pub level: String,
    /// Board size: 8, 10, 12 or 14.
    pub size: usize,
    /// Theatre id, or "random".
    pub theatre: String,
    /// Extra vehicle ids chosen for skirmish and network games.
    pub extras: Vec<String>,
    /// Who fires first: you, enemy or random.
    pub first: String,
    /// The TCP port for network games.
    pub port: u16,
    /// The address typed last on the join screen.
    pub last_address: String,
    pub fullscreen: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            palette: "auto".into(),
            crt: true,
            sound: true,
            volume: 7,
            sweep: true,
            animation: "normal".into(),
            player_name: default_name(),
            level: "normal".into(),
            size: 10,
            theatre: "forest".into(),
            extras: Vec::new(),
            first: "random".into(),
            port: crate::net::GAME_PORT,
            last_address: String::new(),
            fullscreen: false,
        }
    }
}

fn default_name() -> String {
    let raw = std::env::var("USER")
        .or_else(|_| std::env::var("USERNAME"))
        .unwrap_or_else(|_| "PLAYER".into());
    sanitize_name(&raw)
}

/// Printable ASCII, at most 16 characters, never empty.
pub fn sanitize_name(s: &str) -> String {
    let n: String = s
        .chars()
        .filter(|c| c.is_ascii_graphic() || *c == ' ')
        .take(16)
        .collect();
    let n = n.trim().to_string();
    if n.is_empty() {
        "PLAYER".into()
    } else {
        n
    }
}

fn env_dir(var: &str) -> Option<PathBuf> {
    std::env::var_os(var)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}

fn home() -> Option<PathBuf> {
    env_dir("HOME").or_else(|| env_dir("USERPROFILE"))
}

/// The user's configuration folder: `$XDG_CONFIG_HOME` or `~/.config`;
/// `%APPDATA%` on Windows.
pub fn config_base() -> Option<PathBuf> {
    if cfg!(windows) {
        env_dir("APPDATA")
    } else {
        env_dir("XDG_CONFIG_HOME").or_else(|| home().map(|h| h.join(".config")))
    }
}

/// The user's data folder: `$XDG_DATA_HOME` or `~/.local/share`;
/// `%APPDATA%` on Windows.
pub fn data_base() -> Option<PathBuf> {
    if cfg!(windows) {
        env_dir("APPDATA")
    } else {
        env_dir("XDG_DATA_HOME").or_else(|| home().map(|h| h.join(".local/share")))
    }
}

/// `~/.local/share/nirutank` (`%APPDATA%\nirutank`).
pub fn data_dir() -> Option<PathBuf> {
    data_base().map(|d| d.join("nirutank"))
}

/// Write a file through a temporary name, so a crash never leaves half a
/// file.
pub fn write_atomic(path: &std::path::Path, text: &str) -> std::io::Result<()> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)
}

impl Config {
    pub fn path() -> Option<PathBuf> {
        config_base().map(|d| d.join("nirutank").join("config.toml"))
    }

    pub fn load() -> Config {
        let Some(p) = Self::path() else {
            return Config::default();
        };
        match std::fs::read_to_string(&p) {
            Ok(t) => Self::parse(&t),
            Err(_) => Config::default(),
        }
    }

    pub fn parse(text: &str) -> Config {
        let mut c: Config = toml::from_str(text).unwrap_or_default();
        c.normalize();
        c
    }

    pub fn level(&self) -> Level {
        Level::parse(&self.level).unwrap_or(Level::Normal)
    }

    /// Clamp everything to valid values.
    pub fn normalize(&mut self) {
        let d = Data::get();
        if !["auto", "nirux", "field", "radar", "amber", "noir"].contains(&self.palette.as_str()) {
            self.palette = "auto".into();
        }
        self.volume = self.volume.min(10);
        if !["off", "fast", "normal"].contains(&self.animation.as_str()) {
            self.animation = "normal".into();
        }
        if Level::parse(&self.level).is_none() {
            self.level = "normal".into();
        }
        if d.size_of(self.size).is_none() {
            self.size = 10;
        }
        if self.theatre != "random" && d.theatre(&self.theatre).is_none() {
            self.theatre = "forest".into();
        }
        self.extras
            .retain(|e| d.vehicle(e).is_some_and(|v| d.vehicles[v].unlock));
        self.extras.sort();
        self.extras.dedup();
        if !["you", "enemy", "random"].contains(&self.first.as_str()) {
            self.first = "random".into();
        }
        if self.port < 1024 {
            self.port = crate::net::GAME_PORT;
        }
        self.player_name = sanitize_name(&self.player_name);
        self.last_address = self
            .last_address
            .chars()
            .filter(|c| c.is_ascii_graphic())
            .take(64)
            .collect();
    }

    pub fn save(&self) -> std::io::Result<()> {
        let Some(p) = Self::path() else {
            return Ok(());
        };
        let text = format!(
            "# NIRUTANK settings. Written by the game; edit while it is closed.\n{}",
            toml::to_string(self).unwrap_or_default()
        );
        write_atomic(&p, &text)
    }
}

/// The best result in one mission.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Best {
    /// Your actions until victory (fewer is better).
    pub turns: u32,
    /// Hits per hundred shells fired.
    pub accuracy: u32,
}

/// Campaign progress: missions won and what they unlocked.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Progress {
    pub won: BTreeSet<String>,
    pub unlocked: BTreeSet<String>,
    pub best: std::collections::BTreeMap<String, Best>,
}

impl Progress {
    pub fn path() -> Option<PathBuf> {
        data_dir().map(|d| d.join("campaign.toml"))
    }

    pub fn load() -> Progress {
        Self::path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|t| toml::from_str(&t).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) -> std::io::Result<()> {
        let Some(p) = Self::path() else {
            return Ok(());
        };
        let text = format!(
            "# NIRUTANK campaign progress. Delete this file to start the campaign over.\n{}",
            toml::to_string(self).unwrap_or_default()
        );
        write_atomic(&p, &text)
    }

    /// Everything unlocked, for screenshots and testing.
    pub fn everything() -> Progress {
        let d = Data::get();
        let mut p = Progress::default();
        for m in &d.missions {
            p.won.insert(m.id.clone());
            p.unlocked.extend(m.unlocks.iter().cloned());
        }
        p
    }

    /// Is mission `i` open (the first, or the one before it won)?
    pub fn mission_open(&self, i: usize) -> bool {
        let d = Data::get();
        i == 0
            || d.missions
                .get(i - 1)
                .is_some_and(|m| self.won.contains(&m.id))
    }

    pub fn theatre_open(&self, t: usize) -> bool {
        let th = &Data::get().theatres[t];
        th.unlock.is_empty() || self.unlocked.contains(&th.unlock)
    }

    pub fn vehicle_open(&self, v: usize) -> bool {
        let veh = &Data::get().vehicles[v];
        !veh.unlock || self.unlocked.contains(&veh.id)
    }

    /// Record a victory in mission `i`; returns the names of what it
    /// unlocked for the first time.
    pub fn win(&mut self, i: usize, best: Best) -> Vec<String> {
        let d = Data::get();
        let m = &d.missions[i];
        self.won.insert(m.id.clone());
        let better = match self.best.get(&m.id) {
            Some(b) => {
                best.turns < b.turns || (best.turns == b.turns && best.accuracy > b.accuracy)
            }
            None => true,
        };
        if better {
            self.best.insert(m.id.clone(), best);
        }
        let mut news = Vec::new();
        for u in &m.unlocks {
            if self.unlocked.insert(u.clone()) {
                if let Some(v) = d.vehicle(u) {
                    news.push(format!("NEW VEHICLE: {}", d.vehicles[v].name));
                } else if let Some(t) = d.theatres.iter().find(|t| &t.unlock == u) {
                    news.push(format!("NEW THEATRE: {}", t.name));
                }
            }
        }
        news
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_normalize() {
        let c = Config::default();
        let t = toml::to_string(&c).unwrap();
        assert_eq!(Config::parse(&t), c);
        let bad = Config::parse(
            "palette = \"pink\"\nvolume = 99\nsize = 9\ntheatre = \"moon\"\nextras = [\"tank\", \"antiair\", \"nope\"]\nlevel = \"insane\"\nport = 80\nplayer_name = \"\"\n",
        );
        assert_eq!(bad.palette, "auto");
        assert_eq!(bad.volume, 10);
        assert_eq!(bad.size, 10);
        assert_eq!(bad.theatre, "forest");
        assert_eq!(bad.extras, vec!["antiair".to_string()]);
        assert_eq!(bad.level, "normal");
        assert_eq!(bad.port, crate::net::GAME_PORT);
        assert_eq!(bad.player_name, "PLAYER");
        assert_eq!(Config::parse("this is not toml"), Config::default());
    }

    #[test]
    fn campaign_unlocks_in_order() {
        let d = Data::get();
        let mut p = Progress::default();
        assert!(p.mission_open(0));
        assert!(!p.mission_open(1));
        let fjord = d.theatre("fjord").unwrap();
        let aa = d.vehicle("antiair").unwrap();
        assert!(p.theatre_open(0));
        assert!(!p.theatre_open(fjord));
        assert!(!p.vehicle_open(aa));
        assert!(p.vehicle_open(d.vehicle("tank").unwrap()));
        let best = Best {
            turns: 30,
            accuracy: 50,
        };
        assert!(p.win(0, best.clone()).is_empty());
        assert!(p.mission_open(1));
        p.win(1, best.clone());
        let news = p.win(2, best.clone());
        assert_eq!(news, vec!["NEW THEATRE: FJORD".to_string()]);
        assert!(p.theatre_open(fjord));
        let news = p.win(3, best.clone());
        assert_eq!(news, vec!["NEW VEHICLE: ANTI-AIR".to_string()]);
        assert!(p.vehicle_open(aa));
        // Winning again unlocks nothing new; a better result is kept.
        assert!(p
            .win(
                3,
                Best {
                    turns: 20,
                    accuracy: 40
                }
            )
            .is_empty());
        assert_eq!(p.best["fjord-1"].turns, 20);
        p.win(
            3,
            Best {
                turns: 25,
                accuracy: 90,
            },
        );
        assert_eq!(p.best["fjord-1"].turns, 20);
        let t = toml::to_string(&p).unwrap();
        assert_eq!(toml::from_str::<Progress>(&t).unwrap(), p);
        let all = Progress::everything();
        assert!(d.unlockable().iter().all(|&v| all.vehicle_open(v)));
        assert!((0..d.theatres.len()).all(|t| all.theatre_open(t)));
    }
}
