//! The NIRUTANK wire protocol, version 1: one message per line, ASCII
//! keywords, space separated fields. docs/PROTOCOL.md describes it.
//!
//! [`Msg::parse`] never panics and rejects anything that is not exactly one
//! of the messages below, with every field bounded.
use crate::data::Data;
use crate::rules::{parse_fleet, Action, CellRes, Outcome, Placed};
use std::fmt;
use std::io::{ErrorKind, Read};

/// The longest line either side accepts, without the newline.
pub const MAX_LINE: usize = 8192;
/// Player names are cut to this many characters.
pub const MAX_NAME: usize = 24;
const MAX_ERROR: usize = 120;
/// No battle lasts longer than this many actions.
pub const MAX_TURNS: u32 = 5000;
const MAX_COORD: i32 = 31;
const MAX_TOKENS: usize = 64;

/// Offer, accept or decline (rematches).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Offer,
    Accept,
    Decline,
}

impl Answer {
    fn word(self) -> &'static str {
        match self {
            Answer::Offer => "offer",
            Answer::Accept => "accept",
            Answer::Decline => "decline",
        }
    }

    fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "offer" => Answer::Offer,
            "accept" => Answer::Accept,
            "decline" => Answer::Decline,
            _ => return None,
        })
    }
}

/// The game the host proposes: both sides build the same map and rules
/// from it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Setup {
    pub game_id: u64,
    pub seed: u64,
    /// Board size (cells per side).
    pub n: usize,
    pub theatre: String,
    /// Does the host fire first?
    pub host_first: bool,
    /// Extra vehicle ids.
    pub extras: Vec<String>,
    /// The rules fingerprint ([`crate::data::Data::fingerprint`]).
    pub rules: String,
}

/// One protocol message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Msg {
    Hello {
        version: u32,
        name: String,
    },
    Welcome {
        version: u32,
        name: String,
    },
    Resume {
        game_id: u64,
    },
    /// After a reconnect: how many game messages the sender has received.
    Sync {
        game_id: u64,
        received: u32,
    },
    Setup(Setup),
    /// Placement done: the SHA-256 commitment to it.
    Ready {
        commit: String,
    },
    /// An action in turn `turn` (counted from 0 over both sides).
    Act {
        turn: u32,
        action: Action,
    },
    /// The answer to the action of turn `turn`.
    Res {
        turn: u32,
        outcome: Outcome,
    },
    /// At the end: the placement and the salt of the commitment.
    Reveal {
        salt: String,
        fleet: Vec<Placed>,
    },
    Resign,
    Rematch(Answer),
    Ping(u64),
    Pong(u64),
    Bye,
    Error(String),
}

impl Msg {
    /// Game messages are counted and sent again after a reconnect.
    pub fn is_game(&self) -> bool {
        matches!(
            self,
            Msg::Setup(_)
                | Msg::Ready { .. }
                | Msg::Act { .. }
                | Msg::Res { .. }
                | Msg::Reveal { .. }
                | Msg::Resign
        )
    }
}

/// A player name as it goes on the wire: printable ASCII, single spaces,
/// at most [`MAX_NAME`] characters, never empty.
pub fn sanitize_name(name: &str) -> String {
    let s = clean_text(name, MAX_NAME);
    if s.is_empty() {
        "PLAYER".to_string()
    } else {
        s
    }
}

fn clean_text(text: &str, max: usize) -> String {
    let mut out = String::new();
    for c in text.chars() {
        let c = if c.is_ascii_graphic() { c } else { ' ' };
        if c == ' ' && (out.is_empty() || out.ends_with(' ')) {
            continue;
        }
        if out.len() >= max {
            break;
        }
        out.push(c);
    }
    out.trim_end().to_string()
}

fn num<T: std::str::FromStr>(s: &str, max_len: usize) -> Option<T> {
    if s.is_empty() || s.len() > max_len || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

fn hex64(s: &str) -> Option<u64> {
    if s.is_empty() || s.len() > 16 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u64::from_str_radix(s, 16).ok()
}

fn coord(s: &str) -> Option<i32> {
    num::<i32>(s, 2).filter(|v| *v <= MAX_COORD)
}

fn ident(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 24
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn is_hex(s: &str, len: usize) -> bool {
    s.len() == len && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn parse_cell_token(t: &str) -> Option<(i32, i32, CellRes)> {
    let mut it = t.split('.');
    let x = coord(it.next()?)?;
    let y = coord(it.next()?)?;
    let c = it.next()?;
    if it.next().is_some() || c.len() != 1 {
        return None;
    }
    Some((x, y, CellRes::from_code(c.chars().next()?)?))
}

fn parse_kill_token(t: &str) -> Option<(usize, Placed)> {
    let rest = t.strip_prefix("k")?;
    let mut it = rest.split('.');
    let _ = it.next().filter(|s| s.is_empty())?;
    let i = num::<usize>(it.next()?, 2)?;
    let x = coord(it.next()?)?;
    let y = coord(it.next()?)?;
    let o = num::<u8>(it.next()?, 1).filter(|o| *o <= 3)?;
    if it.next().is_some() {
        return None;
    }
    Some((i, Placed { x, y, o }))
}

impl Msg {
    /// Parse one line (without its newline). Errors name the problem.
    pub fn parse(line: &str) -> Result<Msg, String> {
        let line = line.strip_suffix('\r').unwrap_or(line);
        if line.len() > MAX_LINE {
            return Err("line too long".into());
        }
        if line.bytes().any(|b| b < 0x20 && b != b'\t') || line.bytes().any(|b| b == 0x7f) {
            return Err("control characters in a message".into());
        }
        let (word, rest) = line.split_once(' ').unwrap_or((line, ""));
        let toks: Vec<&str> = rest.split_ascii_whitespace().collect();
        let bad = || format!("malformed {word} message");
        let arity = |n: usize| if toks.len() == n { Ok(()) } else { Err(bad()) };
        if toks.len() > MAX_TOKENS + 2 {
            return Err(bad());
        }
        let d = Data::get();
        Ok(match word {
            "HELLO" | "WELCOME" => {
                let (v, name) = rest.split_once(' ').unwrap_or((rest, ""));
                let version = num::<u32>(v, 9).ok_or_else(bad)?;
                let name = sanitize_name(name);
                if word == "HELLO" {
                    Msg::Hello { version, name }
                } else {
                    Msg::Welcome { version, name }
                }
            }
            "RESUME" => {
                arity(1)?;
                Msg::Resume {
                    game_id: hex64(toks[0]).ok_or_else(bad)?,
                }
            }
            "SYNC" => {
                arity(2)?;
                Msg::Sync {
                    game_id: hex64(toks[0]).ok_or_else(bad)?,
                    received: num::<u32>(toks[1], 6)
                        .filter(|v| *v <= 2 * MAX_TURNS + 16)
                        .ok_or_else(bad)?,
                }
            }
            "SETUP" => {
                arity(7)?;
                let n = num::<usize>(toks[2], 2).ok_or_else(bad)?;
                if !(4..=MAX_COORD as usize).contains(&n) || !ident(toks[3]) {
                    return Err(bad());
                }
                let host_first = match toks[4] {
                    "h" => true,
                    "g" => false,
                    _ => return Err(bad()),
                };
                let extras: Vec<String> = if toks[5] == "-" {
                    Vec::new()
                } else {
                    let v: Vec<String> = toks[5].split(',').map(str::to_string).collect();
                    if v.len() > 16 || !v.iter().all(|e| ident(e)) {
                        return Err(bad());
                    }
                    v
                };
                if !is_hex(toks[6], 16) {
                    return Err(bad());
                }
                Msg::Setup(Setup {
                    game_id: hex64(toks[0]).ok_or_else(bad)?,
                    seed: hex64(toks[1]).ok_or_else(bad)?,
                    n,
                    theatre: toks[3].to_string(),
                    host_first,
                    extras,
                    rules: toks[6].to_ascii_lowercase(),
                })
            }
            "READY" => {
                arity(1)?;
                if !is_hex(toks[0], 64) {
                    return Err(bad());
                }
                Msg::Ready {
                    commit: toks[0].to_ascii_lowercase(),
                }
            }
            "ACT" => {
                if toks.len() < 4 {
                    return Err(bad());
                }
                let turn = num::<u32>(toks[0], 5)
                    .filter(|t| *t < MAX_TURNS)
                    .ok_or_else(bad)?;
                let action = if toks[1] == "barrage" {
                    let nums = &toks[2..];
                    if nums.len() % 2 != 0 || nums.len() < 4 || nums.len() > 8 {
                        return Err(bad());
                    }
                    let mut cells = Vec::new();
                    for p in nums.chunks(2) {
                        cells.push((coord(p[0]).ok_or_else(bad)?, coord(p[1]).ok_or_else(bad)?));
                    }
                    Action::Barrage { cells }
                } else {
                    arity(4)?;
                    let ammo = d.ammo_id(toks[1]).ok_or_else(bad)?;
                    Action::Fire {
                        ammo,
                        x: coord(toks[2]).ok_or_else(bad)?,
                        y: coord(toks[3]).ok_or_else(bad)?,
                    }
                };
                Msg::Act { turn, action }
            }
            "RES" => {
                if toks.is_empty() {
                    return Err(bad());
                }
                let turn = num::<u32>(toks[0], 5)
                    .filter(|t| *t < MAX_TURNS)
                    .ok_or_else(bad)?;
                let mut out = Outcome::default();
                for t in &toks[1..] {
                    if *t == "down" {
                        if out.drone_down {
                            return Err(bad());
                        }
                        out.drone_down = true;
                    } else if t.starts_with('k') {
                        out.destroyed.push(parse_kill_token(t).ok_or_else(bad)?);
                    } else {
                        out.cells.push(parse_cell_token(t).ok_or_else(bad)?);
                    }
                }
                Msg::Res { turn, outcome: out }
            }
            "REVEAL" => {
                arity(2)?;
                if !is_hex(toks[0], 32) {
                    return Err(bad());
                }
                let fleet = parse_fleet(toks[1]).ok_or_else(bad)?;
                if fleet.is_empty() || fleet.len() > 32 {
                    return Err(bad());
                }
                Msg::Reveal {
                    salt: toks[0].to_ascii_lowercase(),
                    fleet,
                }
            }
            "RESIGN" => {
                arity(0)?;
                Msg::Resign
            }
            "REMATCH" => {
                arity(1)?;
                Msg::Rematch(Answer::parse(toks[0]).ok_or_else(bad)?)
            }
            "BYE" => {
                arity(0)?;
                Msg::Bye
            }
            "PING" | "PONG" => {
                arity(1)?;
                let n = num::<u64>(toks[0], 20).ok_or_else(bad)?;
                if word == "PING" {
                    Msg::Ping(n)
                } else {
                    Msg::Pong(n)
                }
            }
            "ERROR" => {
                let t = clean_text(rest, MAX_ERROR);
                Msg::Error(if t.is_empty() { "error".into() } else { t })
            }
            _ => return Err("unknown message".into()),
        })
    }
}

impl fmt::Display for Msg {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let d = Data::get();
        match self {
            Msg::Hello { version, name } => write!(f, "HELLO {version} {}", sanitize_name(name)),
            Msg::Welcome { version, name } => {
                write!(f, "WELCOME {version} {}", sanitize_name(name))
            }
            Msg::Resume { game_id } => write!(f, "RESUME {game_id:016x}"),
            Msg::Sync { game_id, received } => write!(f, "SYNC {game_id:016x} {received}"),
            Msg::Setup(s) => write!(
                f,
                "SETUP {:016x} {:016x} {} {} {} {} {}",
                s.game_id,
                s.seed,
                s.n,
                s.theatre,
                if s.host_first { "h" } else { "g" },
                if s.extras.is_empty() {
                    "-".to_string()
                } else {
                    s.extras.join(",")
                },
                s.rules
            ),
            Msg::Ready { commit } => write!(f, "READY {commit}"),
            Msg::Act { turn, action } => match action {
                Action::Fire { ammo, x, y } => {
                    let id = d.ammo.get(*ammo).map(|a| a.id.as_str()).unwrap_or("shell");
                    write!(f, "ACT {turn} {id} {x} {y}")
                }
                Action::Barrage { cells } => {
                    write!(f, "ACT {turn} barrage")?;
                    for (x, y) in cells {
                        write!(f, " {x} {y}")?;
                    }
                    Ok(())
                }
            },
            Msg::Res { turn, outcome } => {
                write!(f, "RES {turn}")?;
                for (x, y, r) in &outcome.cells {
                    write!(f, " {x}.{y}.{}", r.code())?;
                }
                for (i, p) in &outcome.destroyed {
                    write!(f, " k.{i}.{}.{}.{}", p.x, p.y, p.o)?;
                }
                if outcome.drone_down {
                    f.write_str(" down")?;
                }
                Ok(())
            }
            Msg::Reveal { salt, fleet } => {
                write!(f, "REVEAL {salt} {}", crate::rules::fleet_text(fleet))
            }
            Msg::Resign => f.write_str("RESIGN"),
            Msg::Rematch(a) => write!(f, "REMATCH {}", a.word()),
            Msg::Bye => f.write_str("BYE"),
            Msg::Ping(n) => write!(f, "PING {n}"),
            Msg::Pong(n) => write!(f, "PONG {n}"),
            Msg::Error(t) => {
                let t = clean_text(t, MAX_ERROR);
                write!(f, "ERROR {}", if t.is_empty() { "error" } else { &t })
            }
        }
    }
}

/// Reads lines of at most [`MAX_LINE`] bytes from a stream. I/O errors
/// and the end of the stream are `Ok(None)`; a line that is too long or not
/// UTF-8 is an error (the connection must then be closed).
pub struct LineReader<R> {
    inner: R,
    buf: Vec<u8>,
}

impl<R: Read> LineReader<R> {
    pub fn new(inner: R) -> Self {
        LineReader {
            inner,
            buf: Vec::with_capacity(512),
        }
    }

    pub fn next_line(&mut self) -> Result<Option<String>, String> {
        loop {
            if let Some(i) = self.buf.iter().position(|&b| b == b'\n') {
                let mut line: Vec<u8> = self.buf.drain(..=i).collect();
                line.pop();
                if line.last() == Some(&b'\r') {
                    line.pop();
                }
                if line.len() > MAX_LINE {
                    return Err("line too long".into());
                }
                return String::from_utf8(line)
                    .map(Some)
                    .map_err(|_| "message is not UTF-8".into());
            }
            if self.buf.len() > MAX_LINE + 1 {
                return Err("line too long".into());
            }
            let mut chunk = [0u8; 2048];
            match self.inner.read(&mut chunk) {
                Ok(0) => return Ok(None),
                Ok(n) => self.buf.extend_from_slice(&chunk[..n]),
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(_) => return Ok(None),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips() {
        let d = Data::get();
        let msgs = vec![
            Msg::Hello {
                version: 1,
                name: "Nicklas R".into(),
            },
            Msg::Welcome {
                version: 1,
                name: "othala".into(),
            },
            Msg::Resume {
                game_id: 0xdead_beef,
            },
            Msg::Sync {
                game_id: 9,
                received: 17,
            },
            Msg::Setup(Setup {
                game_id: u64::MAX,
                seed: 0x1234,
                n: 12,
                theatre: "winter".into(),
                host_first: false,
                extras: vec!["antiair".into(), "snowcat".into()],
                rules: "0123456789abcdef".into(),
            }),
            Msg::Setup(Setup {
                game_id: 1,
                seed: 0,
                n: 8,
                theatre: "forest".into(),
                host_first: true,
                extras: vec![],
                rules: "ffffffffffffffff".into(),
            }),
            Msg::Ready {
                commit: "ab".repeat(32),
            },
            Msg::Act {
                turn: 0,
                action: Action::Fire {
                    ammo: 0,
                    x: 3,
                    y: 4,
                },
            },
            Msg::Act {
                turn: 41,
                action: Action::Fire {
                    ammo: d.ammo_id("smoke").unwrap(),
                    x: 13,
                    y: 0,
                },
            },
            Msg::Act {
                turn: 7,
                action: Action::Barrage {
                    cells: vec![(1, 2), (3, 4)],
                },
            },
            Msg::Res {
                turn: 7,
                outcome: Outcome::default(),
            },
            Msg::Res {
                turn: 8,
                outcome: Outcome {
                    cells: CellRes::ALL
                        .iter()
                        .enumerate()
                        .map(|(i, r)| (i as i32, 13 - i as i32, *r))
                        .collect(),
                    destroyed: vec![(3, Placed { x: 2, y: 9, o: 3 })],
                    drone_down: false,
                },
            },
            Msg::Res {
                turn: 9,
                outcome: Outcome {
                    drone_down: true,
                    ..Default::default()
                },
            },
            Msg::Reveal {
                salt: "0f".repeat(16),
                fleet: vec![Placed { x: 0, y: 1, o: 2 }, Placed { x: 13, y: 13, o: 0 }],
            },
            Msg::Resign,
            Msg::Rematch(Answer::Offer),
            Msg::Rematch(Answer::Accept),
            Msg::Rematch(Answer::Decline),
            Msg::Ping(7),
            Msg::Pong(u64::MAX),
            Msg::Bye,
            Msg::Error("busy".into()),
        ];
        for m in msgs {
            let line = m.to_string();
            assert_eq!(Msg::parse(&line), Ok(m.clone()), "{line}");
            assert_eq!(Msg::parse(&format!("{line}\r")), Ok(m), "{line} with CR");
        }
    }

    #[test]
    fn rejects() {
        for bad in [
            "",
            "HELLO",
            "HELLO x name",
            "SETUP 1 2 10 forest h - 0123",
            "SETUP 1 2 99 forest h - 0123456789abcdef",
            "SETUP 1 2 10 Forest h - 0123456789abcdef",
            "SETUP 1 2 10 forest x - 0123456789abcdef",
            "SETUP 1 2 10 forest h a,,b 0123456789abcdef",
            "READY abc",
            "ACT",
            "ACT 1 shell 3",
            "ACT 1 nuke 3 4",
            "ACT 1 shell 3 40",
            "ACT 1 shell -3 4",
            "ACT 99999 shell 3 4",
            "ACT 1 barrage 1 2 3",
            "ACT 1 barrage 1 2",
            "ACT 1 shell 3 4 5",
            "RES",
            "RES 1 3.4",
            "RES 1 3.4.z",
            "RES 1 3.4.mm",
            "RES 1 k.1.2.3",
            "RES 1 k.1.2.3.9",
            "RES 1 down down",
            "REVEAL 00 1.2.0",
            "REVEAL 0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f 1.2",
            "RESIGN now",
            "REMATCH maybe",
            "PING",
            "move 1 e2e4",
            "WHAT",
            "ACT 1 shell 3 4\0",
        ] {
            assert!(Msg::parse(bad).is_err(), "{bad:?} should be rejected");
        }
        assert!(Msg::parse(&"x".repeat(MAX_LINE + 1)).is_err());
        let many = format!("RES 1{}", " 1.1.m".repeat(80));
        assert!(Msg::parse(&many).is_err());
    }

    #[test]
    fn names_are_sanitized() {
        assert_eq!(sanitize_name("  a\tb\u{1b}[31m  c  "), "a b [31m c");
        assert_eq!(sanitize_name(""), "PLAYER");
        assert_eq!(sanitize_name("åäö"), "PLAYER");
        assert_eq!(sanitize_name(&"n".repeat(100)).len(), MAX_NAME);
    }

    #[test]
    fn line_reader_bounds() {
        let data = b"HELLO 1 a\r\nPING 1\n".to_vec();
        let mut r = LineReader::new(&data[..]);
        assert_eq!(r.next_line(), Ok(Some("HELLO 1 a".into())));
        assert_eq!(r.next_line(), Ok(Some("PING 1".into())));
        assert_eq!(r.next_line(), Ok(None));
        let long = vec![b'a'; MAX_LINE * 3];
        let mut r = LineReader::new(&long[..]);
        assert!(r.next_line().is_err());
    }
}
