//! Network play over the local network and Tailscale: a host listens on
//! TCP 7466 and announces itself on UDP 7467, a guest joins. Never the
//! internet: both sides only talk to private, link-local, unique-local and
//! Tailscale addresses. docs/PROTOCOL.md describes the protocol.
//!
//! The session is the transport: handshake, keepalive, reconnecting and
//! re-sending game messages after a dropped connection. The rules are
//! checked by the game itself (each side holds only its own sector and
//! answers the other's shots).
//!
//! Everything here is non-blocking for the UI: [`NetSession`] and
//! [`Discovery`] run their own threads, queue events, and call `wake` after
//! queuing one so the UI can poll.
pub mod addr;
pub mod discovery;
pub mod protocol;
mod session;
pub mod tailscale;

pub use addr::{is_tailscale, local_addresses, peer_allowed};
pub use discovery::{Discovery, FoundHost};
pub use protocol::{Answer, Msg, Setup};
pub use session::NetSession;
pub use tailscale::{tailscale_peers, TsPeer};

use std::net::SocketAddr;
use std::sync::Arc;

/// The TCP port of a game.
pub const GAME_PORT: u16 = 7466;
/// The UDP port of LAN discovery.
pub const DISCOVERY_PORT: u16 = 7467;
/// The protocol version both sides must speak.
pub const PROTOCOL_VERSION: u32 = 1;

/// Called by the network threads after they queued an event.
pub type Wake = Arc<dyn Fn() + Send + Sync>;

/// How to host.
#[derive(Clone, Debug)]
pub struct HostConfig {
    /// TCP port; 0 picks a free one (tests).
    pub port: u16,
    pub name: String,
    /// Where announcements go ([`DISCOVERY_PORT`]).
    pub discovery_port: u16,
    /// Announce on the LAN while waiting for an opponent.
    pub announce: bool,
}

impl HostConfig {
    pub fn new(name: impl Into<String>) -> Self {
        HostConfig {
            port: GAME_PORT,
            name: name.into(),
            discovery_port: DISCOVERY_PORT,
            announce: true,
        }
    }
}

/// What the session tells the UI.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NetEvent {
    /// The host listens on this port.
    Listening { port: u16 },
    /// An opponent joined (host), or the host welcomed us (guest).
    PeerConnected { name: String, addr: SocketAddr },
    /// A game message or rematch message from the opponent, in order.
    Game(Msg),
    /// The connection dropped. `retrying`: the game is unfinished and the
    /// guest reconnects (the host waits) for up to two minutes.
    Disconnected { retrying: bool },
    /// The connection is back; missed messages follow as `Game` events.
    Resumed,
    /// The opponent left for good (or did not come back). A host is
    /// listening for a new opponent again.
    PeerLeft,
    /// Something went wrong (refused, protocol violation, network). The
    /// session is over, except on a host, which listens again.
    Error(String),
}

/// What the UI tells the session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NetCommand {
    /// Send a game or rematch message.
    Send(Msg),
    /// The battle ended: a dropped connection is not resumed any more.
    GameOver,
    /// The opponent broke the rules: tell them and end the session.
    Abort(String),
    /// Leave for good (sends BYE).
    Leave,
}
