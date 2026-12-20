//! NIRUTANK: a retro hidden-grid artillery game on land.
//!
//! The library holds everything that can be tested without a window: the
//! data definitions, maps, rules, the computer opponent, campaign
//! progress, the network protocol, the palettes, the pixel renderer and
//! the synthesizer.
pub mod ai;
pub mod audio;
pub mod config;
pub mod data;
pub mod hash;
pub mod map;
pub mod net;
pub mod rules;
pub mod ui;
