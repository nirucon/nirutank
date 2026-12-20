//! Chip sounds of war, synthesized at run time: pulse, triangle, saw and
//! noise voices with ADSR envelopes and pitch slides, a gentle low-pass and
//! soft clipping, played through cpal. Nothing is loaded from files. The
//! synthesizer is the one NIRUCHESS uses.
//!
//! When there is no audio device the game simply stays silent.
use std::sync::mpsc::{channel, Receiver, Sender};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sfx {
    Fire,
    Incoming,
    Miss,
    Splash,
    Hit,
    Held,
    Destroyed,
    Uncertain,
    Drone,
    DroneDown,
    Smoke,
    Barrage,
    Ping,
    Blip,
    Select,
    Place,
    Rotate,
    Illegal,
    Win,
    Lose,
    Connect,
    Unlock,
    Jingle,
}

impl Sfx {
    pub const ALL: [Sfx; 23] = [
        Sfx::Fire,
        Sfx::Incoming,
        Sfx::Miss,
        Sfx::Splash,
        Sfx::Hit,
        Sfx::Held,
        Sfx::Destroyed,
        Sfx::Uncertain,
        Sfx::Drone,
        Sfx::DroneDown,
        Sfx::Smoke,
        Sfx::Barrage,
        Sfx::Ping,
        Sfx::Blip,
        Sfx::Select,
        Sfx::Place,
        Sfx::Rotate,
        Sfx::Illegal,
        Sfx::Win,
        Sfx::Lose,
        Sfx::Connect,
        Sfx::Unlock,
        Sfx::Jingle,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Sfx::Fire => "fire",
            Sfx::Incoming => "incoming",
            Sfx::Miss => "miss",
            Sfx::Splash => "splash",
            Sfx::Hit => "hit",
            Sfx::Held => "held",
            Sfx::Destroyed => "destroyed",
            Sfx::Uncertain => "uncertain",
            Sfx::Drone => "drone",
            Sfx::DroneDown => "drone-down",
            Sfx::Smoke => "smoke",
            Sfx::Barrage => "barrage",
            Sfx::Ping => "ping",
            Sfx::Blip => "blip",
            Sfx::Select => "select",
            Sfx::Place => "place",
            Sfx::Rotate => "rotate",
            Sfx::Illegal => "illegal",
            Sfx::Win => "win",
            Sfx::Lose => "lose",
            Sfx::Connect => "connect",
            Sfx::Unlock => "unlock",
            Sfx::Jingle => "jingle",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Wave {
    Pulse(f32),
    Triangle,
    Saw,
    Noise,
}

#[derive(Clone, Copy, Debug)]
struct Note {
    start: f32,
    dur: f32,
    wave: Wave,
    f0: f32,
    f1: f32,
    vol: f32,
    attack: f32,
    decay: f32,
    sustain: f32,
    release: f32,
}

fn midi(n: f32) -> f32 {
    440.0 * 2f32.powf((n - 69.0) / 12.0)
}

fn note(start: f32, dur: f32, wave: Wave, f: f32, vol: f32) -> Note {
    Note {
        start,
        dur,
        wave,
        f0: f,
        f1: f,
        vol,
        attack: 0.002,
        decay: dur * 0.6,
        sustain: 0.6,
        release: 0.03,
    }
}

impl Note {
    fn slide(mut self, to: f32) -> Self {
        self.f1 = to;
        self
    }
    fn env(mut self, a: f32, d: f32, s: f32, r: f32) -> Self {
        self.attack = a;
        self.decay = d;
        self.sustain = s;
        self.release = r;
        self
    }
    /// The same note later and quieter: an echo off the hills.
    fn echo(self, delay: f32, gain: f32) -> Self {
        let mut n = self;
        n.start += delay;
        n.vol *= gain;
        n
    }
}

/// The boom of a gun firing.
fn gun(t: f32, vol: f32) -> Vec<Note> {
    use Wave::*;
    vec![
        note(t, 0.16, Noise, 1400.0, 0.75 * vol)
            .slide(160.0)
            .env(0.001, 0.14, 0.15, 0.08),
        note(t, 0.2, Pulse(0.5), 110.0, 0.6 * vol)
            .slide(42.0)
            .env(0.001, 0.15, 0.2, 0.06),
    ]
}

fn notes(s: Sfx) -> Vec<Note> {
    use Wave::*;
    match s {
        Sfx::Fire => gun(0.0, 1.0),
        Sfx::Barrage => {
            let mut v = gun(0.0, 1.0);
            v.extend(gun(0.2, 0.9));
            v
        }
        Sfx::Incoming => vec![note(0.0, 0.42, Triangle, 1900.0, 0.22)
            .slide(650.0)
            .env(0.02, 0.4, 0.8, 0.03)],
        Sfx::Miss => vec![
            note(0.0, 0.18, Noise, 520.0, 0.6)
                .slide(140.0)
                .env(0.001, 0.16, 0.1, 0.05),
            note(0.0, 0.15, Triangle, 95.0, 0.6)
                .slide(48.0)
                .env(0.001, 0.12, 0.2, 0.04),
        ],
        Sfx::Splash => {
            let main = note(0.0, 0.24, Noise, 3200.0, 0.5)
                .slide(700.0)
                .env(0.002, 0.2, 0.2, 0.08);
            let low = note(0.0, 0.16, Triangle, 160.0, 0.35)
                .slide(70.0)
                .env(0.001, 0.12, 0.2, 0.04);
            vec![main, low, main.echo(0.26, 0.32), main.echo(0.52, 0.12)]
        }
        Sfx::Hit => vec![
            note(0.0, 0.42, Noise, 1900.0, 0.85)
                .slide(110.0)
                .env(0.001, 0.35, 0.15, 0.15),
            note(0.0, 0.4, Pulse(0.5), 115.0, 0.7)
                .slide(34.0)
                .env(0.001, 0.3, 0.3, 0.12),
            note(0.05, 0.2, Noise, 5000.0, 0.25)
                .slide(1500.0)
                .env(0.001, 0.15, 0.0, 0.05),
        ],
        Sfx::Held => vec![
            note(0.0, 0.14, Pulse(0.25), 1480.0, 0.32).env(0.001, 0.12, 0.2, 0.08),
            note(0.0, 0.18, Pulse(0.125), 1975.0, 0.22).env(0.001, 0.16, 0.2, 0.1),
            note(0.0, 0.06, Noise, 4000.0, 0.35).env(0.0005, 0.05, 0.0, 0.02),
            note(0.0, 0.14, Triangle, 220.0, 0.4)
                .slide(110.0)
                .env(0.001, 0.12, 0.2, 0.04),
        ],
        Sfx::Destroyed => {
            let mut v = vec![
                note(0.0, 0.9, Noise, 2400.0, 0.9)
                    .slide(70.0)
                    .env(0.001, 0.8, 0.2, 0.35),
                note(0.0, 1.1, Triangle, 72.0, 0.85)
                    .slide(28.0)
                    .env(0.002, 0.9, 0.3, 0.3),
                note(0.26, 0.5, Noise, 1500.0, 0.6)
                    .slide(90.0)
                    .env(0.001, 0.45, 0.1, 0.2),
            ];
            // Metal settling: a slow falling tone.
            v.push(
                note(0.35, 0.9, Pulse(0.3), 540.0, 0.16)
                    .slide(70.0)
                    .env(0.05, 0.8, 0.5, 0.2),
            );
            v
        }
        Sfx::Uncertain => vec![
            note(0.0, 0.3, Noise, 420.0, 0.55)
                .slide(110.0)
                .env(0.004, 0.25, 0.2, 0.1),
            note(0.0, 0.22, Triangle, 80.0, 0.45)
                .slide(40.0)
                .env(0.004, 0.2, 0.2, 0.06),
        ],
        Sfx::Drone => vec![
            note(0.0, 0.7, Saw, 170.0, 0.16)
                .slide(230.0)
                .env(0.08, 0.5, 0.8, 0.12),
            note(0.0, 0.7, Pulse(0.3), 340.0, 0.08)
                .slide(462.0)
                .env(0.08, 0.5, 0.8, 0.12),
        ],
        Sfx::DroneDown => vec![
            note(0.0, 0.06, Noise, 3500.0, 0.6).env(0.0005, 0.05, 0.0, 0.03),
            note(0.04, 0.6, Triangle, 1250.0, 0.25)
                .slide(140.0)
                .env(0.005, 0.5, 0.7, 0.08),
            note(0.62, 0.2, Noise, 600.0, 0.4)
                .slide(150.0)
                .env(0.001, 0.18, 0.1, 0.06),
        ],
        Sfx::Smoke => vec![note(0.0, 0.9, Noise, 7000.0, 0.22)
            .slide(2500.0)
            .env(0.15, 0.6, 0.6, 0.3)],
        Sfx::Ping => {
            let p = note(0.0, 0.07, Triangle, 1320.0, 0.22).env(0.002, 0.06, 0.4, 0.05);
            vec![p, p.echo(0.28, 0.35), p.echo(0.56, 0.12)]
        }
        Sfx::Blip => vec![note(0.0, 0.025, Pulse(0.5), 1250.0, 0.25).env(0.001, 0.02, 0.0, 0.01)],
        Sfx::Select => vec![
            note(0.0, 0.03, Pulse(0.25), 990.0, 0.3).env(0.001, 0.02, 0.4, 0.01),
            note(0.035, 0.05, Pulse(0.25), 1480.0, 0.3).env(0.001, 0.04, 0.3, 0.02),
        ],
        Sfx::Place => vec![
            note(0.0, 0.07, Triangle, 230.0, 0.8)
                .slide(110.0)
                .env(0.001, 0.06, 0.2, 0.03),
            note(0.0, 0.015, Noise, 3000.0, 0.3).env(0.0005, 0.012, 0.0, 0.005),
        ],
        Sfx::Rotate => vec![note(0.0, 0.025, Pulse(0.25), 760.0, 0.25).env(0.001, 0.02, 0.2, 0.01)],
        Sfx::Illegal => vec![
            note(0.0, 0.14, Pulse(0.5), 98.0, 0.5)
                .slide(82.0)
                .env(0.002, 0.1, 0.5, 0.03),
            note(0.0, 0.14, Saw, 99.5, 0.25)
                .slide(83.0)
                .env(0.002, 0.1, 0.5, 0.03),
        ],
        Sfx::Connect => vec![
            note(0.0, 0.06, Triangle, midi(76.0), 0.7),
            note(0.07, 0.09, Triangle, midi(83.0), 0.7),
        ],
        Sfx::Unlock => {
            let mut v = Vec::new();
            for (i, n) in [67.0, 72.0, 76.0, 79.0, 84.0].iter().enumerate() {
                v.push(
                    note(i as f32 * 0.07, 0.07, Pulse(0.25), midi(*n), 0.32)
                        .env(0.001, 0.05, 0.6, 0.03),
                );
            }
            v.push(note(0.35, 0.5, Pulse(0.25), midi(88.0), 0.3).env(0.004, 0.3, 0.5, 0.2));
            v
        }
        Sfx::Win => {
            // A bugle call: G C E G, then a long C.
            let mut v = Vec::new();
            let seq: [(f32, f32, f32); 6] = [
                (67.0, 0.0, 0.12),
                (72.0, 0.14, 0.12),
                (76.0, 0.28, 0.12),
                (79.0, 0.42, 0.26),
                (76.0, 0.7, 0.12),
                (79.0, 0.84, 0.7),
            ];
            for (n, t, d) in seq {
                v.push(note(t, d, Pulse(0.25), midi(n), 0.34).env(0.006, 0.08, 0.7, 0.06));
                v.push(note(t, d, Triangle, midi(n - 12.0), 0.3).env(0.006, 0.08, 0.7, 0.06));
            }
            for b in 0..4 {
                v.push(
                    note(b as f32 * 0.28, 0.04, Noise, 5000.0, 0.15).env(0.0005, 0.035, 0.0, 0.01),
                );
            }
            v
        }
        Sfx::Lose => {
            let mut v = Vec::new();
            for (i, n) in [72.0, 69.0, 65.0, 60.0].iter().enumerate() {
                v.push(
                    note(i as f32 * 0.22, 0.22, Pulse(0.4), midi(*n), 0.3)
                        .slide(midi(*n - 0.5))
                        .env(0.004, 0.16, 0.5, 0.06),
                );
            }
            v.push(
                note(0.88, 0.9, Triangle, midi(36.0), 0.8)
                    .slide(midi(33.0))
                    .env(0.004, 0.6, 0.4, 0.3),
            );
            v
        }
        Sfx::Jingle => jingle(),
    }
}

/// The title tune: a snare roll, then a short march on the bugle with a
/// bass drum, about three seconds.
fn jingle() -> Vec<Note> {
    use Wave::*;
    let mut v = Vec::new();
    // Snare roll.
    for i in 0..10 {
        let t = i as f32 * 0.045;
        v.push(note(t, 0.03, Noise, 5200.0, 0.08 + i as f32 * 0.02).env(0.0005, 0.025, 0.0, 0.01));
    }
    let step = 0.14;
    let t0 = 0.5;
    // Melody in D minor: (midi, steps).
    let lead: [(f32, u32); 11] = [
        (62.0, 1),
        (62.0, 1),
        (69.0, 2),
        (67.0, 1),
        (65.0, 1),
        (64.0, 2),
        (65.0, 1),
        (67.0, 1),
        (69.0, 2),
        (65.0, 1),
        (62.0, 4),
    ];
    let mut t = t0;
    for (n, len) in lead {
        let d = len as f32 * step;
        v.push(note(t, d * 0.9, Pulse(0.25), midi(n), 0.3).env(0.004, 0.06, 0.7, 0.05));
        t += d;
    }
    // Bass drum on the beats and a low drone.
    let beats = ((t - t0) / (2.0 * step)) as usize;
    for b in 0..beats {
        let tb = t0 + b as f32 * 2.0 * step;
        v.push(
            note(tb, 0.1, Triangle, 110.0, 0.7)
                .slide(45.0)
                .env(0.001, 0.08, 0.1, 0.03),
        );
        if b % 2 == 1 {
            v.push(note(tb, 0.04, Noise, 4500.0, 0.14).env(0.0005, 0.035, 0.0, 0.01));
        }
    }
    v.push(note(t0, t - t0, Triangle, midi(38.0), 0.35).env(0.05, 0.3, 0.8, 0.2));
    v
}

struct Voice {
    n: Note,
    t: f32,
    phase: f32,
    lfsr: u32,
    noise: f32,
}

/// The mixer: plays any number of notes at `rate`.
pub struct Synth {
    rate: f32,
    voices: Vec<Voice>,
    lp: f32,
    pub volume: f32,
    seed: u32,
}

impl Synth {
    pub fn new(rate: u32) -> Self {
        Synth {
            rate: rate as f32,
            voices: Vec::new(),
            lp: 0.0,
            volume: 0.7,
            seed: 0x1234_5678,
        }
    }

    pub fn trigger(&mut self, s: Sfx) {
        for n in notes(s) {
            if self.voices.len() >= 64 {
                break;
            }
            self.seed = self.seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            self.voices.push(Voice {
                n,
                t: -n.start,
                phase: 0.0,
                lfsr: self.seed | 1,
                noise: 0.0,
            });
        }
    }

    pub fn idle(&self) -> bool {
        self.voices.is_empty()
    }

    /// Mono samples into `out`.
    pub fn render(&mut self, out: &mut [f32]) {
        let dt = 1.0 / self.rate;
        let cutoff = 1.0 - (-2.0 * std::f32::consts::PI * 7000.0 / self.rate).exp();
        for s in out.iter_mut() {
            let mut mix = 0.0f32;
            for v in self.voices.iter_mut() {
                v.t += dt;
                if v.t < 0.0 {
                    continue;
                }
                let n = &v.n;
                let p = (v.t / n.dur.max(1e-4)).min(1.0);
                // Exponential slide.
                let f = n.f0 * (n.f1 / n.f0).powf(p);
                let env = envelope(n, v.t);
                let old = v.phase;
                v.phase = (v.phase + f * dt).fract();
                let x = match n.wave {
                    Wave::Pulse(w) => {
                        if v.phase < w {
                            1.0
                        } else {
                            -1.0
                        }
                    }
                    Wave::Triangle => 1.0 - 4.0 * (v.phase - 0.5).abs(),
                    Wave::Saw => 2.0 * v.phase - 1.0,
                    Wave::Noise => {
                        if v.phase < old {
                            // 23-bit LFSR like the SID's noise generator.
                            let bit = ((v.lfsr >> 22) ^ (v.lfsr >> 17)) & 1;
                            v.lfsr = ((v.lfsr << 1) | bit) & 0x7f_ffff;
                            v.noise = (v.lfsr & 0xff) as f32 / 127.5 - 1.0;
                        }
                        v.noise
                    }
                };
                mix += x * env * n.vol;
            }
            self.voices.retain(|v| v.t < v.n.dur + v.n.release);
            self.lp += (mix - self.lp) * cutoff;
            let y = (self.lp * 0.45 * self.volume).tanh();
            *s = y;
        }
    }
}

fn envelope(n: &Note, t: f32) -> f32 {
    if t < n.attack {
        return t / n.attack.max(1e-5);
    }
    if t < n.dur {
        let td = t - n.attack;
        if td < n.decay {
            1.0 - (1.0 - n.sustain) * (td / n.decay.max(1e-5))
        } else {
            n.sustain
        }
    } else {
        let td = n.dur - n.attack;
        let held = if td < n.decay {
            1.0 - (1.0 - n.sustain) * (td / n.decay.max(1e-5))
        } else {
            n.sustain
        };
        let r = (t - n.dur) / n.release.max(1e-5);
        held * (1.0 - r).max(0.0)
    }
}

enum Cmd {
    Play(Sfx),
    Volume(f32),
}

/// The audio output. Silent when no device could be opened.
pub struct Audio {
    tx: Option<Sender<Cmd>>,
    _stream: Option<cpal::Stream>,
    pub muted: bool,
    /// An output device was asked for (false for screenshots and tests).
    pub tried: bool,
}

impl Audio {
    pub fn silent() -> Self {
        Audio {
            tx: None,
            _stream: None,
            muted: true,
            tried: false,
        }
    }

    pub fn open(volume: u8, muted: bool) -> Self {
        match open_stream(volume) {
            Some((tx, stream)) => Audio {
                tx: Some(tx),
                _stream: Some(stream),
                muted,
                tried: true,
            },
            None => Audio {
                tx: None,
                _stream: None,
                muted,
                tried: true,
            },
        }
    }

    pub fn available(&self) -> bool {
        self.tx.is_some()
    }

    pub fn play(&self, s: Sfx) {
        if self.muted {
            return;
        }
        if let Some(tx) = &self.tx {
            let _ = tx.send(Cmd::Play(s));
        }
    }

    pub fn set_volume(&self, volume: u8) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(Cmd::Volume(volume as f32 / 10.0));
        }
    }
}

fn open_stream(volume: u8) -> Option<(Sender<Cmd>, cpal::Stream)> {
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    let host = cpal::default_host();
    let device = host.default_output_device()?;
    let supported = device.default_output_config().ok()?;
    let format = supported.sample_format();
    let config: cpal::StreamConfig = supported.into();
    let channels = config.channels as usize;
    let rate = config.sample_rate.0;
    let (tx, rx) = channel::<Cmd>();
    let mut synth = Synth::new(rate);
    synth.volume = volume as f32 / 10.0;
    let err = |e| eprintln!("nirutank: audio: {e}");
    let mut mono: Vec<f32> = Vec::new();
    macro_rules! build {
        ($t:ty, $conv:expr) => {{
            let rx: Receiver<Cmd> = rx;
            device
                .build_output_stream(
                    &config,
                    move |data: &mut [$t], _| {
                        while let Ok(c) = rx.try_recv() {
                            match c {
                                Cmd::Play(s) => synth.trigger(s),
                                Cmd::Volume(v) => synth.volume = v,
                            }
                        }
                        let frames = data.len() / channels.max(1);
                        mono.resize(frames, 0.0);
                        if synth.idle() {
                            mono.fill(0.0);
                        } else {
                            synth.render(&mut mono);
                        }
                        for (i, frame) in data.chunks_mut(channels.max(1)).enumerate() {
                            let v: $t = $conv(mono[i]);
                            frame.fill(v);
                        }
                    },
                    err,
                    None,
                )
                .ok()?
        }};
    }
    let stream = match format {
        cpal::SampleFormat::F32 => build!(f32, |x: f32| x),
        cpal::SampleFormat::I16 => build!(i16, |x: f32| (x * 32767.0) as i16),
        cpal::SampleFormat::U16 => build!(u16, |x: f32| ((x * 0.5 + 0.5) * 65535.0) as u16),
        cpal::SampleFormat::I32 => build!(i32, |x: f32| (x as f64 * 2147483647.0) as i32),
        _ => return None,
    };
    stream.play().ok()?;
    Some((tx, stream))
}

/// Render a sound to a 16-bit mono WAV (for tests and listening).
pub fn render_wav(s: Sfx, rate: u32, secs: f32) -> Vec<u8> {
    let mut synth = Synth::new(rate);
    synth.volume = 0.8;
    synth.trigger(s);
    let mut buf = vec![0f32; (rate as f32 * secs) as usize];
    synth.render(&mut buf);
    let mut out = Vec::with_capacity(44 + buf.len() * 2);
    let data_len = (buf.len() * 2) as u32;
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for x in buf {
        out.extend_from_slice(&((x.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_sound_is_audible_bounded_and_ends() {
        for s in Sfx::ALL {
            let mut synth = Synth::new(48000);
            synth.trigger(s);
            let mut buf = vec![0f32; 48000 * 4];
            synth.render(&mut buf);
            let peak = buf.iter().fold(0f32, |m, x| m.max(x.abs()));
            assert!(peak > 0.02, "{s:?} is silent");
            assert!(peak <= 1.0, "{s:?} clips");
            assert!(buf.iter().all(|x| x.is_finite()));
            assert!(synth.idle(), "{s:?} does not end within 4 s");
        }
    }

    #[test]
    fn wav_header() {
        let w = render_wav(Sfx::Fire, 22050, 0.2);
        assert_eq!(&w[..4], b"RIFF");
        assert_eq!(&w[8..12], b"WAVE");
        assert_eq!(w.len(), 44 + (22050.0f32 * 0.2) as usize * 2);
    }
}
