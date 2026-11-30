//! Client networking: connecting (non-blocking), the message pump, and the embedded server
//! used by "Host Game".

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;

use bevy::prelude::*;
use cc_core::{ContentDb, PlayerId};
use cc_protocol::transport::{Connection, Incoming};
use cc_protocol::*;
use crossbeam_channel::{Receiver, TryRecvError};

use crate::settings::Settings;
use crate::{AppState, Content, MenuScreen};

pub type ClientConn = Connection<ClientMsg, ServerMsg>;

#[derive(Clone, Debug, PartialEq, Default)]
pub enum NetStatus {
    #[default]
    Idle,
    Connecting(String),
    Connected,
}

#[derive(Resource, Default)]
pub struct Net {
    conn: Option<ClientConn>,
    pending: Option<Receiver<Result<ClientConn, String>>>,
    pub status: NetStatus,
    pub server_name: String,
    pub me: Option<PlayerId>,
    pub ping_ms: f32,
    ping_timer: f32,
}

impl Net {
    pub fn connect(&mut self, addr: String) {
        self.disconnect();
        let (tx, rx) = crossbeam_channel::bounded(1);
        let a = addr.clone();
        std::thread::spawn(move || {
            let r = ClientConn::connect(&a, Duration::from_secs(5)).map_err(|e| format!("Could not connect to {a}: {e}"));
            let _ = tx.send(r);
        });
        self.pending = Some(rx);
        self.status = NetStatus::Connecting(addr);
    }

    pub fn send(&self, msg: ClientMsg) {
        if let Some(c) = &self.conn {
            c.send(&msg);
        }
    }

    pub fn command(&self, cmd: GameCommand) {
        self.send(ClientMsg::Command(cmd));
    }

    pub fn disconnect(&mut self) {
        if let Some(c) = self.conn.take() {
            c.send(&ClientMsg::Leave);
            c.close();
        }
        self.pending = None;
        self.me = None;
        self.status = NetStatus::Idle;
    }
}

/// The embedded server when this client hosts.
#[derive(Resource, Default)]
pub struct HostedServer {
    pub handle: Option<cc_server::ServerHandle>,
    /// A skirmish: local only, started right away, no lobby for others.
    pub skirmish: bool,
    /// Send `Start` as soon as the lobby arrives (skirmish).
    pub auto_start: bool,
    /// Computer opponents to add once we are in the lobby (after our colour, so the host keeps
    /// its colour and seat 0).
    pub pending_bots: Option<Vec<cc_core::settings::BotConfig>>,
}

impl HostedServer {
    /// Starts the embedded server; returns the address to connect to.
    pub fn start(&mut self, config: cc_server::ServerConfig, content: Arc<ContentDb>) -> Result<std::net::SocketAddr, String> {
        self.stop();
        let bind = config.bind.clone();
        let h = cc_server::start(config, content).map_err(|e| format!("Could not host on {bind}: {e}"))?;
        let addr = std::net::SocketAddr::from(([127, 0, 0, 1], h.addr.port()));
        self.handle = Some(h);
        Ok(addr)
    }

    pub fn stop(&mut self) {
        if let Some(mut h) = self.handle.take() {
            h.stop();
        }
        self.skirmish = false;
        self.auto_start = false;
        self.pending_bots = None;
    }

    pub fn port(&self) -> Option<u16> {
        self.handle.as_ref().map(|h| h.addr.port())
    }
}

/// This machine's address in the local network (what others type to join), if it has one.
/// Connecting a UDP socket sends nothing; it only asks the OS which interface it would use.
pub fn lan_address() -> Option<std::net::IpAddr> {
    let s = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("192.0.2.1:9").ok()?;
    let ip = s.local_addr().ok()?.ip();
    (!ip.is_loopback() && !ip.is_unspecified()).then_some(ip)
}

/// A game found on the local network.
#[derive(Clone, Debug)]
pub struct LanGame {
    pub addr: std::net::SocketAddr,
    pub info: ServerInfo,
    pub ping_ms: f32,
    pub seen: f64,
}

/// Searches the local network for games while the join screen is open (UDP broadcast to
/// `DISCOVERY_PORT`, servers answer with a `ServerInfo`).
#[derive(Resource, Default)]
pub struct LanBrowser {
    socket: Option<std::net::UdpSocket>,
    pub games: Vec<LanGame>,
    next_query: f64,
    sent_at: f64,
    pub active: bool,
    pub error: Option<String>,
}

impl LanBrowser {
    fn open(&mut self) {
        if self.socket.is_some() {
            return;
        }
        match std::net::UdpSocket::bind("0.0.0.0:0").and_then(|s| {
            s.set_broadcast(true)?;
            s.set_nonblocking(true)?;
            Ok(s)
        }) {
            Ok(s) => {
                self.socket = Some(s);
                self.error = None;
            }
            Err(e) => self.error = Some(format!("LAN search unavailable: {e}")),
        }
    }

    /// Searches again right away.
    pub fn refresh(&mut self) {
        self.next_query = 0.0;
    }
}

pub fn lan_search(mut lan: ResMut<LanBrowser>, screen: Res<MenuScreen>, time: Res<Time>) {
    lan.active = *screen == MenuScreen::Join;
    if !lan.active {
        lan.socket = None;
        lan.games.clear();
        return;
    }
    lan.open();
    let now = time.elapsed_secs_f64();
    let Some(sock) = lan.socket.as_ref() else { return };
    let mut found = Vec::new();
    let mut buf = [0u8; 1024];
    while let Ok((n, from)) = sock.recv_from(&mut buf) {
        if let Some(info) = ServerInfo::decode_reply(&buf[..n]) {
            found.push((from, info));
        }
    }
    let sent = lan.sent_at;
    for (from, info) in found {
        let addr = std::net::SocketAddr::new(from.ip(), info.port);
        let ping = ((now - sent) * 1000.0).max(0.0) as f32;
        match lan.games.iter_mut().find(|g| g.addr == addr) {
            Some(g) => {
                g.info = info;
                g.seen = now;
                g.ping_ms = ping;
            }
            None => lan.games.push(LanGame { addr, info, ping_ms: ping, seen: now }),
        }
    }
    // The same server answers on loopback and on the LAN address: keep one entry.
    let mut seen_ports: Vec<(u16, String)> = Vec::new();
    lan.games.sort_by_key(|g| g.addr.ip().is_loopback());
    lan.games.retain(|g| {
        let key = (g.info.port, g.info.name.clone());
        if g.addr.ip().is_loopback() && seen_ports.contains(&key) {
            return false;
        }
        seen_ports.push(key);
        true
    });
    lan.games.retain(|g| now - g.seen < 5.0);
    lan.games.sort_by(|a, b| a.info.name.cmp(&b.info.name).then(a.addr.cmp(&b.addr)));
    if now >= lan.next_query {
        if let Some(sock) = lan.socket.as_ref() {
            let _ = sock.send_to(discovery::QUERY, ("255.255.255.255", DISCOVERY_PORT));
            let _ = sock.send_to(discovery::QUERY, ("127.0.0.1", DISCOVERY_PORT));
        }
        lan.sent_at = now;
        lan.next_query = now + 1.5;
    }
}

#[derive(Resource, Default)]
pub struct LobbyRes {
    pub state: Option<LobbyState>,
}

pub struct ChatLine {
    /// `None` = a server message ("X joined.").
    pub from: Option<PlayerId>,
    pub text: String,
    /// `Time::elapsed_secs_f64` when it arrived (the in-game overlay fades old lines).
    pub at: f64,
}

/// Chat of the current server: shown in the lobby and in the in-game overlay.
#[derive(Resource, Default)]
pub struct ChatLog {
    pub lines: Vec<ChatLine>,
    pub input: String,
    /// Lines received so far (keeps counting when old lines are dropped).
    pub received: u64,
}

/// The match being loaded / played.
#[derive(Resource, Default)]
pub struct MatchRes {
    pub start: Option<GameStart>,
    pub running: bool,
    pub game_over: Option<Option<PlayerId>>,
}

/// Snapshots waiting to be applied to the client world.
#[derive(Resource, Default)]
pub struct IncomingSnapshots(pub VecDeque<Snapshot>);

/// Messages for this player (shown in the HUD for a few seconds).
#[derive(Resource, Default)]
pub struct Notices(pub Vec<(String, f32)>);

impl Notices {
    pub fn push(&mut self, text: String) {
        self.0.retain(|(t, _)| *t != text);
        self.0.push((text, 6.0));
        if self.0.len() > 6 {
            self.0.remove(0);
        }
    }
}

/// A message on the menu (errors, kicks).
#[derive(Resource, Default)]
pub struct MenuMessage(pub Option<String>);

#[allow(clippy::too_many_arguments)]
pub fn pump_network(
    mut net: ResMut<Net>,
    content: Res<Content>,
    settings: Res<Settings>,
    mut lobby: ResMut<LobbyRes>,
    mut chat: ResMut<ChatLog>,
    mut mres: ResMut<MatchRes>,
    mut snaps: ResMut<IncomingSnapshots>,
    mut notices: ResMut<Notices>,
    mut menu_msg: ResMut<MenuMessage>,
    mut screen: ResMut<MenuScreen>,
    state: Res<State<AppState>>,
    mut next: ResMut<NextState<AppState>>,
    time: Res<Time>,
    mut hosted: ResMut<HostedServer>,
) {
    if let Some(rx) = &net.pending {
        match rx.try_recv() {
            Ok(Ok(conn)) => {
                conn.send(&ClientMsg::Hello {
                    protocol: PROTOCOL_VERSION,
                    content_hash: content.0.hash,
                    name: settings.name.clone(),
                });
                net.conn = Some(conn);
                net.pending = None;
                net.status = NetStatus::Connected;
            }
            Ok(Err(e)) => {
                net.pending = None;
                net.status = NetStatus::Idle;
                menu_msg.0 = Some(e);
                *screen = MenuScreen::Main;
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => {
                net.pending = None;
                net.status = NetStatus::Idle;
            }
        }
    }
    net.ping_timer -= time.delta_secs();
    let ping_due = net.ping_timer <= 0.0;
    if ping_due {
        net.ping_timer = 2.0;
    }
    let Some(conn) = net.conn.as_ref() else { return };
    if ping_due {
        conn.send(&ClientMsg::Ping((time.elapsed_secs_f64() * 1000.0) as u64));
    }
    let mut msgs = Vec::new();
    let mut closed: Option<String> = None;
    for _ in 0..2000 {
        match conn.try_recv() {
            Some(Incoming::Msg(m)) => msgs.push(m),
            Some(Incoming::Closed(r)) => {
                closed = Some(r);
                break;
            }
            None => break,
        }
    }
    for m in msgs {
        match m {
            ServerMsg::Welcome { you, server_name } => {
                net.me = Some(you);
                net.server_name = server_name;
                net.send(ClientMsg::Lobby(LobbyCmd::SetColor(settings.color)));
                *screen = MenuScreen::Lobby;
                chat.lines.clear();
                menu_msg.0 = None;
            }
            ServerMsg::Rejected(reason) | ServerMsg::Kicked(reason) => {
                menu_msg.0 = Some(reason);
                closed = Some(String::new());
            }
            ServerMsg::Lobby(s) => {
                if net.me == Some(s.host) {
                    if let Some(bots) = hosted.pending_bots.take() {
                        net.send(ClientMsg::Lobby(LobbyCmd::Bots(bots)));
                    }
                    // Skirmish: straight into the match.
                    if hosted.auto_start {
                        hosted.auto_start = false;
                        net.send(ClientMsg::Lobby(LobbyCmd::Start));
                    }
                }
                lobby.state = Some(s);
            }
            ServerMsg::Chat { from, text } => {
                chat.lines.push(ChatLine { from, text, at: time.elapsed_secs_f64() });
                chat.received += 1;
                if chat.lines.len() > 200 {
                    chat.lines.remove(0);
                }
            }
            ServerMsg::StartGame(gs) => {
                mres.start = Some(gs);
                mres.running = false;
                mres.game_over = None;
                snaps.0.clear();
                notices.0.clear();
                next.set(AppState::Loading);
            }
            ServerMsg::GameRunning => mres.running = true,
            ServerMsg::Snapshot(s) => snaps.0.push_back(*s),
            ServerMsg::Notice(text) => notices.push(text),
            ServerMsg::GameOver { winner } => mres.game_over = Some(winner),
            ServerMsg::Pong(t) => {
                let now = (time.elapsed_secs_f64() * 1000.0) as u64;
                net.ping_ms = now.saturating_sub(t) as f32;
            }
        }
    }
    if let Some(reason) = closed {
        if !reason.is_empty() && menu_msg.0.is_none() {
            menu_msg.0 = Some(format!("Disconnected: {reason}"));
        }
        net.conn = None;
        net.me = None;
        net.status = NetStatus::Idle;
        lobby.state = None;
        hosted.auto_start = false;
        hosted.pending_bots = None;
        mres.start = None;
        *screen = MenuScreen::Main;
        if *state.get() != AppState::Menu {
            next.set(AppState::Menu);
        }
    }
}

/// Development helper: `CC_AUTOSTART=1` hosts a local game on port 47999, joins it and starts a
/// match immediately (used for screenshots and smoke tests). `CC_SEED`, `CC_SIZE=small|large|huge`,
/// `CC_START=high`, `CC_BOTS=<n>` (computer opponents, `CC_BOT=brutal:rusher` picks them).
pub fn dev_autostart(
    mut stage: Local<u8>,
    mut net: ResMut<Net>,
    mut hosted: ResMut<HostedServer>,
    lobby: Res<LobbyRes>,
    content: Res<Content>,
) {
    if std::env::var("CC_AUTOSTART").is_err() {
        return;
    }
    match *stage {
        0 => {
            let config = cc_server::ServerConfig { bind: "0.0.0.0:47999".into(), name: "Autostart".into(), lan: false, ..Default::default() };
            if let Ok(addr) = hosted.start(config, content.0.clone()) {
                net.connect(addr.to_string());
            }
            *stage = 1;
        }
        1 => {
            if let (Some(me), Some(state)) = (net.me, lobby.state.as_ref())
                && state.host == me
            {
                use cc_core::settings::{BotConfig, BotDifficulty, BotStyle, StartResources, SystemSize};
                let seed = std::env::var("CC_SEED").ok().and_then(|s| s.parse().ok()).unwrap_or(77);
                let size = match std::env::var("CC_SIZE").as_deref() {
                    Ok("small") => SystemSize::Small,
                    Ok("large") => SystemSize::Large,
                    Ok("huge") => SystemSize::Huge,
                    _ => SystemSize::Medium,
                };
                let start = match std::env::var("CC_START").as_deref() {
                    Ok("high") => StartResources::High,
                    _ => StartResources::Normal,
                };
                let s = cc_core::settings::MatchSettings { seed, size, start, max_players: 8, ..state.settings.clone() };
                net.send(ClientMsg::Lobby(LobbyCmd::Settings(s)));
                let bots: usize = std::env::var("CC_BOTS").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
                if bots > 0 {
                    let cfg = std::env::var("CC_BOT").ok().map(|v| {
                        let (d, st) = v.split_once(':').unwrap_or((v.as_str(), "balanced"));
                        BotConfig {
                            difficulty: BotDifficulty::ALL.into_iter().find(|x| x.label().eq_ignore_ascii_case(d)).unwrap_or_default(),
                            style: BotStyle::ALL.into_iter().find(|x| x.label().eq_ignore_ascii_case(st)).unwrap_or_default(),
                        }
                    });
                    net.send(ClientMsg::Lobby(LobbyCmd::Bots(vec![cfg.unwrap_or_default(); bots])));
                }
                *stage = 2;
            }
        }
        2 if std::env::var("CC_AUTOSTART").as_deref() != Ok("lobby") => {
            net.send(ClientMsg::Lobby(LobbyCmd::Start));
            *stage = 3;
        }
        _ => {}
    }
}
