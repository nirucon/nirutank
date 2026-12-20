//! One network game session (host or guest): a driver thread owns all
//! state; a listener thread (host), connector threads (guest) and one reader
//! thread per connection feed it through a channel.
//!
//! Game messages (SETUP, READY, ACT, RES, REVEAL, RESIGN) are counted on
//! both sides. After a dropped connection the two sides tell each other
//! how many they received (SYNC) and send the rest again, so nothing is
//! lost or doubled.
use super::addr::peer_allowed;
use super::discovery::spawn_announcer;
use super::protocol::{sanitize_name, LineReader, Msg};
use super::{HostConfig, NetCommand, NetEvent, Wake, GAME_PORT, PROTOCOL_VERSION};
use socket2::{Domain, Protocol, Socket, Type};
use std::io::{self, Write};
use std::net::{
    IpAddr, Ipv4Addr, Ipv6Addr, Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs,
};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
const RESUME_GRACE: Duration = Duration::from_millis(1000);
const PING_EVERY: Duration = Duration::from_secs(5);
const SILENCE_LIMIT: Duration = Duration::from_secs(15);
const RETRY_EVERY: Duration = Duration::from_secs(2);
const FIRST_RETRY: Duration = Duration::from_millis(500);
const RETRY_FOR: Duration = Duration::from_secs(120);
/// A host waits a little longer than a guest retries.
const HOST_WAIT: Duration = Duration::from_secs(150);
const MAX_PENDING: usize = 4;
const MAX_MSGS_PER_SEC: u32 = 64;
const MAX_GAME_MSGS: usize = 12_000;

enum Input {
    Cmd(NetCommand),
    Incoming(TcpStream, SocketAddr),
    Connected(TcpStream, SocketAddr),
    ConnectFailed(String),
    Line(u64, Result<Msg, String>),
    Closed(u64),
    DebugDrop,
}

/// A running network session. Dropping it leaves the game (BYE) and stops
/// its threads and listener.
pub struct NetSession {
    tx: Sender<Input>,
    events: Mutex<Receiver<NetEvent>>,
    port: Option<u16>,
    host: bool,
}

impl NetSession {
    /// Host a game: listen on `cfg.port` (dual-stack where possible) and
    /// announce on the LAN while waiting for an opponent.
    pub fn host(cfg: HostConfig, wake: Wake) -> io::Result<Self> {
        let listener = bind_listener(cfg.port)?;
        let port = listener.local_addr()?.port();
        let (tx, rx) = mpsc::channel();
        let (etx, erx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let open = Arc::new(AtomicBool::new(true));
        spawn_listener(listener, tx.clone(), stop.clone());
        if cfg.announce {
            spawn_announcer(
                port,
                cfg.name.clone(),
                cfg.discovery_port,
                open.clone(),
                stop.clone(),
            );
        }
        let d = Driver::new(
            true,
            sanitize_name(&cfg.name),
            wake,
            etx,
            tx.clone(),
            stop,
            open,
        );
        d.emit(NetEvent::Listening { port });
        thread::spawn(move || d.run(rx));
        Ok(NetSession {
            tx,
            events: Mutex::new(erx),
            port: Some(port),
            host: true,
        })
    }

    /// Join a host: `target` is a host name, an address, `host:port` or
    /// `[v6]:port` (port 7466 when left out). Resolving and connecting run
    /// in the background; a refusal comes as [`NetEvent::Error`].
    pub fn join(target: &str, name: String, wake: Wake) -> io::Result<Self> {
        let (tx, rx) = mpsc::channel();
        let (etx, erx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let open = Arc::new(AtomicBool::new(false));
        let d = Driver::new(
            false,
            sanitize_name(&name),
            wake,
            etx,
            tx.clone(),
            stop,
            open,
        );
        spawn_connector(Target::Name(target.trim().to_string()), tx.clone());
        thread::spawn(move || d.run(rx));
        Ok(NetSession {
            tx,
            events: Mutex::new(erx),
            port: None,
            host: false,
        })
    }

    pub fn send(&self, cmd: NetCommand) {
        let _ = self.tx.send(Input::Cmd(cmd));
    }

    /// The next event, if any. Never blocks.
    pub fn poll(&self) -> Option<NetEvent> {
        self.events.lock().ok()?.try_recv().ok()
    }

    /// The TCP port a host listens on.
    pub fn local_port(&self) -> Option<u16> {
        self.port
    }

    pub fn is_host(&self) -> bool {
        self.host
    }

    /// Test hook: cut the connection as if the network failed.
    #[doc(hidden)]
    pub fn debug_drop_connection(&self) {
        let _ = self.tx.send(Input::DebugDrop);
    }
}

impl Drop for NetSession {
    fn drop(&mut self) {
        let _ = self.tx.send(Input::Cmd(NetCommand::Leave));
    }
}

fn bind_listener(port: u16) -> io::Result<TcpListener> {
    let v6 = || -> io::Result<TcpListener> {
        let s = Socket::new(Domain::IPV6, Type::STREAM, Some(Protocol::TCP))?;
        s.set_only_v6(false)?;
        #[cfg(unix)]
        s.set_reuse_address(true)?;
        s.bind(&SocketAddr::new(IpAddr::V6(Ipv6Addr::UNSPECIFIED), port).into())?;
        s.listen(8)?;
        Ok(s.into())
    };
    v6().or_else(|_| {
        let s = Socket::new(Domain::IPV4, Type::STREAM, Some(Protocol::TCP))?;
        #[cfg(unix)]
        s.set_reuse_address(true)?;
        s.bind(&SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), port).into())?;
        s.listen(8)?;
        Ok(s.into())
    })
}

fn spawn_listener(listener: TcpListener, tx: Sender<Input>, stop: Arc<AtomicBool>) {
    thread::spawn(move || {
        if listener.set_nonblocking(true).is_err() {
            return;
        }
        while !stop.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((s, a)) => {
                    // Anything outside the LAN and Tailscale is closed unread.
                    if !peer_allowed(a.ip()) || s.set_nonblocking(false).is_err() {
                        let _ = s.shutdown(Shutdown::Both);
                        continue;
                    }
                    if tx.send(Input::Incoming(s, a)).is_err() {
                        break;
                    }
                }
                Err(_) => thread::sleep(Duration::from_millis(40)),
            }
        }
        // The listener closes here: no port is open after the session.
    });
}

enum Target {
    Name(String),
    Addr(SocketAddr),
}

/// Split "host", "host:port", "v4:port", "v6", "[v6]:port".
fn split_target(t: &str) -> (String, u16) {
    if let Ok(sa) = t.parse::<SocketAddr>() {
        return (sa.ip().to_string(), sa.port());
    }
    if let Ok(ip) = t.parse::<IpAddr>() {
        return (ip.to_string(), GAME_PORT);
    }
    if let Some(inner) = t.strip_prefix('[').and_then(|r| r.strip_suffix(']')) {
        return (inner.to_string(), GAME_PORT);
    }
    if let Some((h, p)) = t.rsplit_once(':') {
        if !h.contains(':') {
            if let Ok(p) = p.parse::<u16>() {
                return (h.to_string(), p);
            }
        }
    }
    (t.to_string(), GAME_PORT)
}

fn spawn_connector(target: Target, tx: Sender<Input>) {
    thread::spawn(move || {
        let addrs: Vec<SocketAddr> = match &target {
            Target::Addr(a) => vec![*a],
            Target::Name(t) => {
                if t.is_empty() || t.len() > 255 {
                    let _ = tx.send(Input::ConnectFailed("Enter a host name or address".into()));
                    return;
                }
                let (host, port) = split_target(t);
                if port == 0 {
                    let _ = tx.send(Input::ConnectFailed("Port 0 is not a valid port".into()));
                    return;
                }
                let resolved: Vec<SocketAddr> = match (host.as_str(), port).to_socket_addrs() {
                    Ok(it) => it.collect(),
                    Err(_) => {
                        let _ = tx.send(Input::ConnectFailed(format!("Cannot find {host}")));
                        return;
                    }
                };
                let allowed: Vec<SocketAddr> = resolved
                    .iter()
                    .copied()
                    .filter(|a| peer_allowed(a.ip()))
                    .collect();
                if allowed.is_empty() {
                    let msg = match resolved.first() {
                        Some(a) => format!(
                            "{} is not on the local network or Tailscale; NIRUTANK does not play over the internet",
                            a.ip()
                        ),
                        None => format!("Cannot find {host}"),
                    };
                    let _ = tx.send(Input::ConnectFailed(msg));
                    return;
                }
                allowed
            }
        };
        let mut last = String::from("no address");
        for a in addrs {
            match TcpStream::connect_timeout(&a, CONNECT_TIMEOUT) {
                Ok(s) => {
                    let _ = tx.send(Input::Connected(s, a));
                    return;
                }
                Err(e) => last = format!("Cannot connect to {a}: {e}"),
            }
        }
        let _ = tx.send(Input::ConnectFailed(last));
    });
}

fn spawn_reader(id: u64, stream: TcpStream, tx: Sender<Input>) {
    thread::spawn(move || {
        let mut r = LineReader::new(stream);
        let mut window = Instant::now();
        let mut count = 0u32;
        loop {
            match r.next_line() {
                Ok(Some(line)) => {
                    if window.elapsed() >= Duration::from_secs(1) {
                        window = Instant::now();
                        count = 0;
                    }
                    count += 1;
                    if count > MAX_MSGS_PER_SEC {
                        let _ = tx.send(Input::Line(id, Err("too many messages".into())));
                        break;
                    }
                    let msg = Msg::parse(&line);
                    let bad = msg.is_err();
                    if tx.send(Input::Line(id, msg)).is_err() || bad {
                        break;
                    }
                }
                Ok(None) => break,
                Err(e) => {
                    let _ = tx.send(Input::Line(id, Err(e)));
                    break;
                }
            }
        }
        let _ = tx.send(Input::Closed(id));
    });
}

struct Conn {
    id: u64,
    stream: TcpStream,
    addr: SocketAddr,
    last_rx: Instant,
}

impl Conn {
    fn new(id: u64, stream: TcpStream, addr: SocketAddr, tx: &Sender<Input>) -> Option<Conn> {
        let _ = stream.set_nodelay(true);
        let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
        let reader = stream.try_clone().ok()?;
        spawn_reader(id, reader, tx.clone());
        Some(Conn {
            id,
            stream,
            addr,
            last_rx: Instant::now(),
        })
    }

    fn send(&mut self, m: &Msg) -> bool {
        let line = format!("{m}\n");
        (&self.stream).write_all(line.as_bytes()).is_ok()
    }

    fn close(&self) {
        let _ = self.stream.shutdown(Shutdown::Both);
    }
}

struct Pending {
    conn: Conn,
    deadline: Instant,
    hello: Option<(String, Instant)>,
}

/// The game messages of the current game, for re-sending after a drop.
struct GameLink {
    id: u64,
    sent: Vec<Msg>,
    received: u32,
    over: bool,
}

struct Driver {
    is_host: bool,
    name: String,
    wake: Wake,
    events: Sender<NetEvent>,
    tx: Sender<Input>,
    stop: Arc<AtomicBool>,
    open: Arc<AtomicBool>,
    next_id: u64,
    peer: Option<Conn>,
    peer_ready: bool,
    announced_peer: bool,
    pending: Vec<Pending>,
    game: Option<GameLink>,
    // Handshake deadline (guest) and resume in progress (both).
    awaiting: Option<Instant>,
    resuming: bool,
    // Guest reconnects.
    server: Option<SocketAddr>,
    connecting: bool,
    retry_until: Option<Instant>,
    next_attempt: Option<Instant>,
    // Host waits for the guest to come back.
    lost_at: Option<Instant>,
    ping_n: u64,
    last_ping: Instant,
    dead: bool,
}

impl Driver {
    fn new(
        is_host: bool,
        name: String,
        wake: Wake,
        events: Sender<NetEvent>,
        tx: Sender<Input>,
        stop: Arc<AtomicBool>,
        open: Arc<AtomicBool>,
    ) -> Self {
        Driver {
            is_host,
            name,
            wake,
            events,
            tx,
            stop,
            open,
            next_id: 1,
            peer: None,
            peer_ready: false,
            announced_peer: false,
            pending: Vec::new(),
            game: None,
            awaiting: if is_host {
                None
            } else {
                Some(Instant::now() + CONNECT_TIMEOUT + HANDSHAKE_TIMEOUT + Duration::from_secs(20))
            },
            resuming: false,
            server: None,
            connecting: !is_host,
            retry_until: None,
            next_attempt: None,
            lost_at: None,
            ping_n: 0,
            last_ping: Instant::now(),
            dead: false,
        }
    }

    fn emit(&self, e: NetEvent) {
        let _ = self.events.send(e);
        (self.wake)();
    }

    fn run(mut self, rx: Receiver<Input>) {
        loop {
            match rx.recv_timeout(Duration::from_millis(250)) {
                Ok(i) => self.handle(i),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
            if self.dead {
                break;
            }
            self.tick();
            if self.dead {
                break;
            }
        }
        if let Some(p) = self.peer.take() {
            p.close();
        }
        for p in self.pending.drain(..) {
            p.conn.close();
        }
        self.stop.store(true, Ordering::Relaxed);
    }

    fn next_conn_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    fn game_active(&self) -> bool {
        self.game.as_ref().is_some_and(|g| !g.over)
    }

    /// Write to the peer; a failed write counts as a dropped connection.
    fn write(&mut self, m: &Msg) {
        let ok = match self.peer.as_mut() {
            Some(p) if self.peer_ready => p.send(m),
            _ => return,
        };
        if !ok {
            self.connection_lost();
        }
    }

    /// Send a message from the UI: game messages are kept for re-sending
    /// and held back while a resume is being agreed.
    fn send_msg(&mut self, m: Msg) {
        if let Msg::Setup(s) = &m {
            self.game = Some(GameLink {
                id: s.game_id,
                sent: Vec::new(),
                received: 0,
                over: false,
            });
        }
        if m.is_game() {
            let Some(g) = self.game.as_mut() else {
                return;
            };
            if g.sent.len() >= MAX_GAME_MSGS {
                return;
            }
            g.sent.push(m.clone());
            if self.resuming {
                return;
            }
        }
        self.write(&m);
    }

    fn handle(&mut self, input: Input) {
        match input {
            Input::Cmd(c) => self.command(c),
            Input::Incoming(s, a) => {
                if self.pending.len() >= MAX_PENDING {
                    let _ = s.shutdown(Shutdown::Both);
                    return;
                }
                let id = self.next_conn_id();
                if let Some(conn) = Conn::new(id, s, a, &self.tx) {
                    self.pending.push(Pending {
                        conn,
                        deadline: Instant::now() + HANDSHAKE_TIMEOUT,
                        hello: None,
                    });
                }
            }
            Input::Connected(s, a) => {
                self.connecting = false;
                if self.peer.is_some() || self.dead {
                    let _ = s.shutdown(Shutdown::Both);
                    return;
                }
                let id = self.next_conn_id();
                let Some(conn) = Conn::new(id, s, a, &self.tx) else {
                    self.connect_failed("Cannot use the connection".into());
                    return;
                };
                self.server = Some(a);
                self.peer = Some(conn);
                self.awaiting = Some(Instant::now() + HANDSHAKE_TIMEOUT);
                let resume = self.game.as_ref().filter(|g| !g.over).map(|g| g.id);
                let hello = Msg::Hello {
                    version: PROTOCOL_VERSION,
                    name: self.name.clone(),
                };
                let p = self.peer.as_mut().expect("just set");
                let mut ok = p.send(&hello);
                if let Some(id) = resume {
                    self.resuming = true;
                    ok &= p.send(&Msg::Resume { game_id: id });
                }
                if !ok {
                    self.connection_lost();
                }
            }
            Input::ConnectFailed(e) => {
                self.connecting = false;
                self.connect_failed(e);
            }
            Input::Line(id, msg) => {
                if self.peer.as_ref().is_some_and(|p| p.id == id) {
                    if let Some(p) = self.peer.as_mut() {
                        p.last_rx = Instant::now();
                    }
                    match msg {
                        Ok(m) => self.peer_msg(m),
                        Err(e) => self.protocol_error(&e),
                    }
                } else if let Some(i) = self.pending.iter().position(|p| p.conn.id == id) {
                    match msg {
                        Ok(m) => self.pending_msg(i, m),
                        Err(e) => {
                            let mut p = self.pending.remove(i);
                            p.conn.send(&Msg::Error(e));
                            p.conn.close();
                        }
                    }
                }
            }
            Input::Closed(id) => {
                if self.peer.as_ref().is_some_and(|p| p.id == id) {
                    self.connection_lost();
                } else {
                    self.pending.retain(|p| p.conn.id != id);
                }
            }
            Input::DebugDrop => {
                if let Some(p) = &self.peer {
                    p.close();
                }
            }
        }
    }

    fn connect_failed(&mut self, e: String) {
        if self.retry_until.is_some() {
            self.next_attempt = Some(Instant::now() + RETRY_EVERY);
        } else {
            self.emit(NetEvent::Error(e));
            self.dead = true;
        }
    }

    fn tick(&mut self) {
        let now = Instant::now();
        // Host: pending connections that took too long, or a HELLO
        // without the RESUME a busy host waits for.
        let mut i = 0;
        while i < self.pending.len() {
            let p = &self.pending[i];
            let busy = p
                .hello
                .as_ref()
                .is_some_and(|(_, at)| at.elapsed() > RESUME_GRACE);
            if busy || now > p.deadline {
                let mut p = self.pending.remove(i);
                if busy {
                    p.conn.send(&Msg::Error("busy".into()));
                }
                p.conn.close();
            } else {
                i += 1;
            }
        }
        if self.is_host {
            if let Some(at) = self.lost_at {
                if at.elapsed() > HOST_WAIT {
                    self.lost_at = None;
                    self.reset_host();
                    self.emit(NetEvent::PeerLeft);
                }
            }
            self.open.store(
                self.peer.is_none() && self.game.is_none(),
                Ordering::Relaxed,
            );
        } else {
            if let Some(d) = self.awaiting {
                if now > d {
                    self.awaiting = None;
                    if self.retry_until.is_some() || self.resuming {
                        if let Some(p) = self.peer.take() {
                            p.close();
                        }
                        self.peer_ready = false;
                        self.next_attempt = Some(now + RETRY_EVERY);
                    } else {
                        if let Some(p) = &self.peer {
                            p.close();
                        }
                        self.emit(NetEvent::Error("The host did not answer".into()));
                        self.dead = true;
                        return;
                    }
                }
            }
            if let (Some(until), None, false) = (self.retry_until, &self.peer, self.connecting) {
                if now > until {
                    self.retry_until = None;
                    self.emit(NetEvent::Disconnected { retrying: false });
                    self.emit(NetEvent::PeerLeft);
                    self.dead = true;
                    return;
                }
                if self.next_attempt.is_some_and(|t| now >= t) {
                    if let Some(a) = self.server {
                        self.connecting = true;
                        self.next_attempt = None;
                        spawn_connector(Target::Addr(a), self.tx.clone());
                    }
                }
            }
        }
        if self.peer_ready && self.peer.is_some() {
            if self.last_ping.elapsed() >= PING_EVERY {
                self.last_ping = now;
                self.ping_n += 1;
                let n = self.ping_n;
                self.write(&Msg::Ping(n));
            }
            if self
                .peer
                .as_ref()
                .is_some_and(|p| p.last_rx.elapsed() > SILENCE_LIMIT)
            {
                if let Some(p) = &self.peer {
                    p.close();
                }
                self.connection_lost();
            }
        }
    }

    /// The connection to the peer is gone without a BYE.
    fn connection_lost(&mut self) {
        let Some(p) = self.peer.take() else {
            return;
        };
        p.close();
        self.peer_ready = false;
        self.awaiting = None;
        if self.game_active() {
            self.emit(NetEvent::Disconnected { retrying: true });
            self.resuming = true;
            if self.is_host {
                self.lost_at = Some(Instant::now());
            } else if self.retry_until.is_none() {
                self.retry_until = Some(Instant::now() + RETRY_FOR);
                self.next_attempt = Some(Instant::now() + FIRST_RETRY);
            } else {
                self.next_attempt = Some(Instant::now() + RETRY_EVERY);
            }
        } else if self.is_host {
            self.reset_host();
            self.emit(NetEvent::PeerLeft);
        } else if self.retry_until.is_some() {
            // A reconnect attempt that failed during its handshake.
            self.next_attempt = Some(Instant::now() + RETRY_EVERY);
        } else {
            self.emit(NetEvent::Disconnected { retrying: false });
            self.emit(NetEvent::PeerLeft);
            self.dead = true;
        }
    }

    /// Host: forget the opponent and the game, listen for a new one.
    fn reset_host(&mut self) {
        if let Some(p) = self.peer.take() {
            p.close();
        }
        self.peer_ready = false;
        self.announced_peer = false;
        self.game = None;
        self.resuming = false;
        self.lost_at = None;
    }

    fn protocol_error(&mut self, e: &str) {
        if let Some(mut p) = self.peer.take() {
            p.send(&Msg::Error(e.to_string()));
            p.close();
        }
        self.peer_ready = false;
        self.emit(NetEvent::Error(format!("Network error: {e}")));
        if self.is_host {
            self.reset_host();
        } else {
            self.dead = true;
        }
    }

    // ---- host handshake -------------------------------------------------

    fn pending_msg(&mut self, i: usize, m: Msg) {
        match m {
            Msg::Hello { version, name } if self.pending[i].hello.is_none() => {
                if version != PROTOCOL_VERSION {
                    let mut p = self.pending.remove(i);
                    p.conn.send(&Msg::Error("version".into()));
                    p.conn.close();
                    return;
                }
                if self.peer.is_none() && self.game.is_none() {
                    let p = self.pending.remove(i);
                    self.accept_fresh(p.conn, name);
                } else {
                    // Busy, unless this is our guest coming back (RESUME).
                    self.pending[i].hello = Some((name, Instant::now()));
                }
            }
            Msg::Resume { game_id } if self.pending[i].hello.is_some() => {
                let ok = self
                    .game
                    .as_ref()
                    .is_some_and(|g| g.id == game_id && !g.over);
                let mut p = self.pending.remove(i);
                if !ok {
                    p.conn.send(&Msg::Error("busy".into()));
                    p.conn.close();
                    return;
                }
                if let Some(old) = self.peer.take() {
                    old.close();
                }
                let received = self.game.as_ref().map(|g| g.received).unwrap_or(0);
                let mut ok = p.conn.send(&Msg::Welcome {
                    version: PROTOCOL_VERSION,
                    name: self.name.clone(),
                });
                ok &= p.conn.send(&Msg::Sync { game_id, received });
                self.peer = Some(p.conn);
                self.peer_ready = true;
                self.resuming = true;
                self.lost_at = None;
                self.last_ping = Instant::now();
                if !ok {
                    self.connection_lost();
                }
            }
            _ => {
                let mut p = self.pending.remove(i);
                p.conn.send(&Msg::Error("expected HELLO".into()));
                p.conn.close();
            }
        }
    }

    fn accept_fresh(&mut self, mut conn: Conn, name: String) {
        if !conn.send(&Msg::Welcome {
            version: PROTOCOL_VERSION,
            name: self.name.clone(),
        }) {
            conn.close();
            return;
        }
        let addr = conn.addr;
        self.peer = Some(conn);
        self.peer_ready = true;
        self.announced_peer = true;
        self.resuming = false;
        self.open.store(false, Ordering::Relaxed);
        self.last_ping = Instant::now();
        self.emit(NetEvent::PeerConnected { name, addr });
    }

    // ---- messages from the established peer ---------------------------

    fn peer_msg(&mut self, m: Msg) {
        if !self.is_host && !self.peer_ready {
            match m {
                Msg::Welcome { version, name } => {
                    if version != PROTOCOL_VERSION {
                        self.protocol_error("the host runs another protocol version");
                        return;
                    }
                    self.peer_ready = true;
                    self.last_ping = Instant::now();
                    if !self.announced_peer {
                        self.announced_peer = true;
                        let addr = self.peer.as_ref().map(|p| p.addr).unwrap_or_else(|| {
                            SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0)
                        });
                        self.awaiting = None;
                        self.emit(NetEvent::PeerConnected { name, addr });
                    }
                }
                Msg::Error(t) => self.refused(&t),
                _ => self.protocol_error("expected WELCOME"),
            }
            return;
        }
        match m {
            Msg::Ping(n) => self.write(&Msg::Pong(n)),
            Msg::Pong(_) => {}
            Msg::Sync { game_id, received } => self.sync(game_id, received),
            Msg::Bye => {
                if let Some(p) = self.peer.take() {
                    p.close();
                }
                self.peer_ready = false;
                if let Some(g) = self.game.as_mut() {
                    g.over = true;
                }
                self.emit(NetEvent::PeerLeft);
                if self.is_host {
                    self.reset_host();
                } else {
                    self.dead = true;
                }
            }
            Msg::Error(t) => self.refused(&t),
            Msg::Hello { .. } | Msg::Welcome { .. } | Msg::Resume { .. } => {
                self.protocol_error("unexpected handshake message")
            }
            Msg::Rematch(_) => self.emit(NetEvent::Game(m)),
            m if m.is_game() => {
                if let Msg::Setup(s) = &m {
                    if self.is_host {
                        self.protocol_error("only the host sets up a game");
                        return;
                    }
                    self.game = Some(GameLink {
                        id: s.game_id,
                        sent: Vec::new(),
                        received: 0,
                        over: false,
                    });
                    self.awaiting = None;
                    self.retry_until = None;
                    self.resuming = false;
                }
                if self.resuming && !self.is_host {
                    // The host's SYNC comes before anything else.
                    self.protocol_error("a game message before SYNC");
                    return;
                }
                let Some(g) = self.game.as_mut() else {
                    self.protocol_error("a game message without a game");
                    return;
                };
                g.received += 1;
                self.emit(NetEvent::Game(m));
            }
            _ => self.protocol_error("unexpected message"),
        }
    }

    /// The peer sent ERROR.
    fn refused(&mut self, t: &str) {
        if let Some(p) = self.peer.take() {
            p.close();
        }
        self.peer_ready = false;
        let text = match t {
            "busy" => "That host already has an opponent".to_string(),
            "version" => "The other player runs an incompatible NIRUTANK version".to_string(),
            other => format!("The other player reported: {other}"),
        };
        self.emit(NetEvent::Error(text));
        if self.is_host {
            self.reset_host();
        } else {
            self.dead = true;
        }
    }

    /// After a reconnect: send what the peer has not received.
    fn sync(&mut self, game_id: u64, received: u32) {
        if !self.resuming {
            self.protocol_error("unexpected SYNC");
            return;
        }
        let Some(g) = self.game.as_ref().filter(|g| g.id == game_id) else {
            self.protocol_error("SYNC for another game");
            return;
        };
        if received as usize > g.sent.len() {
            self.protocol_error("SYNC counts more messages than were sent");
            return;
        }
        let mine = g.received;
        let missing: Vec<Msg> = g.sent[received as usize..].to_vec();
        if !self.is_host {
            // The guest answers with its own count first.
            self.write(&Msg::Sync {
                game_id,
                received: mine,
            });
        }
        for m in &missing {
            self.write(m);
        }
        self.resuming = false;
        self.awaiting = None;
        self.retry_until = None;
        self.next_attempt = None;
        self.last_ping = Instant::now();
        self.emit(NetEvent::Resumed);
    }

    // ---- commands from the UI -------------------------------------------

    fn command(&mut self, c: NetCommand) {
        match c {
            NetCommand::Send(m) => self.send_msg(m),
            NetCommand::GameOver => {
                if let Some(g) = self.game.as_mut() {
                    g.over = true;
                }
            }
            NetCommand::Abort(reason) => self.protocol_error(&reason),
            NetCommand::Leave => {
                if let Some(mut p) = self.peer.take() {
                    if self.peer_ready {
                        p.send(&Msg::Bye);
                    }
                    p.close();
                }
                self.dead = true;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targets() {
        assert_eq!(split_target("othala"), ("othala".into(), GAME_PORT));
        assert_eq!(split_target("othala:9000"), ("othala".into(), 9000));
        assert_eq!(split_target("10.0.0.2"), ("10.0.0.2".into(), GAME_PORT));
        assert_eq!(split_target("10.0.0.2:1"), ("10.0.0.2".into(), 1));
        assert_eq!(
            split_target("fd7a:115c:a1e0::1"),
            ("fd7a:115c:a1e0::1".into(), GAME_PORT)
        );
        assert_eq!(
            split_target("[fd7a:115c:a1e0::1]:99"),
            ("fd7a:115c:a1e0::1".into(), 99)
        );
        assert_eq!(split_target("[fe80::1]"), ("fe80::1".into(), GAME_PORT));
    }
}
