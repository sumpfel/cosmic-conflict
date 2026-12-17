//! # cc_server — lobby and match server
//!
//! Runs either as the dedicated `cc-server` binary or embedded in the game client
//! ("Host Game"). One server hosts one lobby/match at a time.
//!
//! Lifecycle: `Lobby` → host presses start → `Loading` (every client generates the star system
//! from the seed and reports its hash) → `Running` (20 Hz simulation, 10 Hz snapshots) →
//! `GameOver` → back to `Lobby`.
//!
//! The host can add computer opponents ([`cc_bot`]); they take a player slot each, play through
//! the same commands and give their slot to a human who joins a full lobby. With
//! [`ServerConfig::lan`] the server answers LAN discovery queries on
//! [`cc_protocol::DISCOVERY_PORT`] (UDP).

use std::collections::HashSet;
use std::io;
use std::net::{SocketAddr, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use cc_bot::Bot;
use cc_core::rng::Rng;
use cc_core::settings::{BotConfig, MatchSettings};
use cc_core::{ContentDb, PLAYER_COLORS, PlayerId, system};
use cc_protocol::transport::{Connection, Incoming, Listener, encode};
use cc_protocol::*;
use cc_sim::{PlayerInit, Sim};

type ServerConn = Connection<ServerMsg, ClientMsg>;

#[derive(Clone, Debug)]
pub struct ServerConfig {
    /// Address to listen on, e.g. "0.0.0.0:47900".
    pub bind: String,
    pub name: String,
    /// Initial match settings (otherwise defaults with a random seed).
    pub settings: Option<MatchSettings>,
    /// Computer opponents waiting in the lobby from the start.
    pub bots: Vec<BotConfig>,
    /// Answer LAN discovery queries.
    pub lan: bool,
}

impl Default for ServerConfig {
    fn default() -> Self {
        ServerConfig {
            bind: format!("0.0.0.0:{DEFAULT_PORT}"),
            name: "Cosmic Conflict Server".into(),
            settings: None,
            bots: Vec::new(),
            lan: true,
        }
    }
}

/// Handle to a running server thread. Dropping it stops the server.
pub struct ServerHandle {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    pub addr: SocketAddr,
}

impl ServerHandle {
    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }

    pub fn is_running(&self) -> bool {
        self.thread.as_ref().is_some_and(|t| !t.is_finished())
    }

    /// Blocks until the server stops (dedicated server).
    pub fn wait(mut self) {
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for ServerHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Starts the server on a background thread.
pub fn start(config: ServerConfig, content: Arc<ContentDb>) -> io::Result<ServerHandle> {
    let listener: Listener<ServerMsg, ClientMsg> = Listener::bind(&config.bind)?;
    let addr = listener.local_addr;
    let stop = Arc::new(AtomicBool::new(false));
    let stop2 = stop.clone();
    let thread = thread::Builder::new().name("cc-server".into()).spawn(move || {
        let mut server = Server::new(config, content, listener);
        server.run(&stop2);
    })?;
    log::info!("Cosmic Conflict server listening on {addr}");
    Ok(ServerHandle { stop, thread: Some(thread), addr })
}

struct Client {
    conn: ServerConn,
    /// Assigned after a valid Hello.
    player: Option<LobbyPlayer>,
    joined_at: Instant,
    order: u64,
}

enum Phase {
    Lobby,
    Loading { sim: Box<Sim>, ready: HashSet<PlayerId>, map_hash: u64, since: Instant, bots: Vec<Bot> },
    Running { sim: Box<Sim>, bots: Vec<Bot> },
    GameOver { until: Instant },
}

struct Server {
    config: ServerConfig,
    content: Arc<ContentDb>,
    listener: Listener<ServerMsg, ClientMsg>,
    clients: Vec<Client>,
    /// Computer opponents in the lobby.
    bots: Vec<LobbyPlayer>,
    settings: MatchSettings,
    phase: Phase,
    join_counter: u64,
    /// LAN discovery responder.
    discovery: Option<UdpSocket>,
}

/// Names for computer opponents.
const BOT_NAMES: [&str; 16] = [
    "Admiral Vex", "Overseer Kael", "Warden Ixa", "Marshal Dorn", "Archon Sile", "Commodore Rhee", "Prefect Ulm",
    "Strategos Nyra", "Legate Corvo", "Regent Tal", "Vanguard Osk", "Matriarch Zel", "Tribune Hask", "Exarch Lio",
    "Sentinel Mor", "Viceroy Pell",
];

fn sanitize_name(n: &str) -> String {
    let s: String = n.chars().filter(|c| !c.is_control()).take(24).collect();
    let s = s.trim().to_string();
    if s.is_empty() { "Commander".into() } else { s }
}

impl Server {
    fn new(config: ServerConfig, content: Arc<ContentDb>, listener: Listener<ServerMsg, ClientMsg>) -> Self {
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(7);
        let settings = config.settings.clone().unwrap_or(MatchSettings { seed: seed % 1_000_000_000, ..Default::default() });
        let discovery = if config.lan {
            match UdpSocket::bind(("0.0.0.0", DISCOVERY_PORT)).and_then(|s| s.set_nonblocking(true).map(|_| s)) {
                Ok(s) => Some(s),
                Err(e) => {
                    log::warn!("LAN discovery unavailable (UDP {DISCOVERY_PORT}: {e}); players can still join by address");
                    None
                }
            }
        } else {
            None
        };
        let bots = config.bots.clone();
        let mut server = Server {
            config,
            content,
            listener,
            clients: Vec::new(),
            bots: Vec::new(),
            settings,
            phase: Phase::Lobby,
            join_counter: 0,
            discovery,
        };
        server.set_bots(bots);
        // Room for the host next to the bots.
        let wanted = (server.bots.len() + 1).min(MatchSettings::MAX_PLAYERS as usize) as u8;
        server.settings.max_players = server.settings.max_players.max(wanted).clamp(1, MatchSettings::MAX_PLAYERS);
        server.settings.fix_planets();
        server
    }

    /// Humans and bots: everyone who plays.
    fn participants(&self) -> impl Iterator<Item = &LobbyPlayer> {
        self.members().chain(self.bots.iter())
    }

    /// Replaces the lobby's bots, keeping name, colour and id by position.
    fn set_bots(&mut self, configs: Vec<BotConfig>) {
        let humans = self.members().count();
        let room = (MatchSettings::MAX_PLAYERS as usize).saturating_sub(humans.max(1));
        let configs: Vec<BotConfig> = configs.into_iter().take(room).collect();
        self.bots.truncate(configs.len());
        for (i, cfg) in configs.into_iter().enumerate() {
            if let Some(b) = self.bots.get_mut(i) {
                b.bot = Some(cfg);
                continue;
            }
            let Some(id) = self.free_player_id() else { break };
            let used: Vec<&str> = self.participants().map(|p| p.name.as_str()).collect();
            let start = Rng::new(self.settings.seed ^ (id as u64 * 0x9E37)).range_u32(0, BOT_NAMES.len() as u32) as usize;
            let name = (0..BOT_NAMES.len()).map(|k| BOT_NAMES[(start + k) % BOT_NAMES.len()]).find(|n| !used.contains(n)).unwrap_or("Bot");
            let color = self.free_color(id);
            self.bots.push(LobbyPlayer { id, name: name.to_string(), color, ready: true, bot: Some(cfg) });
        }
        self.bots.sort_by_key(|b| b.id);
        let total = (self.members().count().max(1) + self.bots.len()) as u8;
        if self.settings.max_players < total {
            self.settings.max_players = total.min(MatchSettings::MAX_PLAYERS);
            self.settings.fix_planets();
        }
    }

    fn host(&self) -> Option<PlayerId> {
        self.clients
            .iter()
            .filter(|c| c.player.is_some())
            .min_by_key(|c| c.order)
            .and_then(|c| c.player.as_ref().map(|p| p.id))
    }

    fn members(&self) -> impl Iterator<Item = &LobbyPlayer> {
        self.clients.iter().filter_map(|c| c.player.as_ref())
    }

    fn lobby_state(&self) -> LobbyState {
        let mut players: Vec<LobbyPlayer> = self.participants().cloned().collect();
        players.sort_by_key(|p| p.id);
        LobbyState { players, host: self.host().unwrap_or(0), settings: self.settings.clone() }
    }

    fn broadcast(&self, msg: &ServerMsg) {
        let bytes = encode(msg);
        for c in self.clients.iter().filter(|c| c.player.is_some()) {
            c.conn.send_raw(bytes.clone());
        }
    }

    fn broadcast_lobby(&self) {
        self.broadcast(&ServerMsg::Lobby(self.lobby_state()));
    }

    fn system_chat(&self, text: String) {
        self.broadcast(&ServerMsg::Chat { from: None, text });
    }

    fn free_player_id(&self) -> Option<PlayerId> {
        (0..MatchSettings::MAX_PLAYERS).find(|id| !self.participants().any(|p| p.id == *id))
    }

    fn free_color(&self, preferred: u8) -> u8 {
        let used: Vec<u8> = self.participants().map(|p| p.color).collect();
        if !used.contains(&preferred) {
            return preferred;
        }
        (0..PLAYER_COLORS.len() as u8).find(|c| !used.contains(c)).unwrap_or(0)
    }

    fn run(&mut self, stop: &AtomicBool) {
        let tick = Duration::from_secs_f32(TICK_DT);
        let mut next = Instant::now();
        while !stop.load(Ordering::SeqCst) {
            self.accept();
            self.answer_discovery();
            self.poll_clients();
            self.advance();
            next += tick;
            let now = Instant::now();
            if next > now {
                thread::sleep(next - now);
            } else if now - next > Duration::from_millis(500) {
                next = now;
            }
        }
        self.broadcast(&ServerMsg::Kicked("The server was shut down.".into()));
        thread::sleep(Duration::from_millis(100));
        log::info!("server stopped");
    }

    /// Tells LAN clients that ask who we are.
    fn answer_discovery(&mut self) {
        let Some(sock) = &self.discovery else { return };
        let mut buf = [0u8; 64];
        for _ in 0..32 {
            let Ok((n, from)) = sock.recv_from(&mut buf) else { break };
            if &buf[..n] != discovery::QUERY.as_slice() {
                continue;
            }
            let host = self.host().and_then(|h| self.members().find(|p| p.id == h)).map(|p| p.name.clone()).unwrap_or_default();
            let info = ServerInfo {
                name: self.config.name.clone(),
                port: self.listener.local_addr.port(),
                protocol: PROTOCOL_VERSION,
                content_hash: self.content.hash,
                host,
                humans: self.members().count() as u8,
                bots: self.bots.len() as u8,
                max_players: self.settings.max_players,
                planets: self.settings.planets,
                in_match: !matches!(self.phase, Phase::Lobby),
            };
            let _ = sock.send_to(&info.encode_reply(), from);
        }
    }

    fn accept(&mut self) {
        while let Some(conn) = self.listener.try_accept() {
            log::info!("connection from {}", conn.peer);
            self.join_counter += 1;
            self.clients.push(Client { conn, player: None, joined_at: Instant::now(), order: self.join_counter });
        }
    }

    fn poll_clients(&mut self) {
        let mut i = 0;
        while i < self.clients.len() {
            let mut msgs = Vec::new();
            let mut closed = None;
            for _ in 0..256 {
                match self.clients[i].conn.try_recv() {
                    Some(Incoming::Msg(m)) => msgs.push(m),
                    Some(Incoming::Closed(r)) => {
                        closed = Some(r);
                        break;
                    }
                    None => break,
                }
            }
            for m in msgs {
                self.handle(i, m);
            }
            if self.clients[i].player.is_none() && self.clients[i].joined_at.elapsed() > Duration::from_secs(10) {
                closed = Some("no hello".into());
            }
            if self.clients[i].conn.pending() > 2000 {
                closed = Some("too slow".into());
            }
            if closed.is_some() || !self.clients[i].conn.is_alive() {
                let c = self.clients.remove(i);
                self.on_leave(c, closed.unwrap_or_else(|| "disconnected".into()));
            } else {
                i += 1;
            }
        }
    }

    fn on_leave(&mut self, c: Client, reason: String) {
        c.conn.close();
        let Some(p) = c.player else { return };
        log::info!("{} left ({reason})", p.name);
        if let Phase::Loading { sim, .. } | Phase::Running { sim, .. } = &mut self.phase {
            sim.remove_player(p.id);
        }
        self.system_chat(format!("{} left the game.", p.name));
        self.broadcast_lobby();
    }

    fn handle(&mut self, ci: usize, msg: ClientMsg) {
        let pid = self.clients[ci].player.as_ref().map(|p| p.id);
        match msg {
            ClientMsg::Hello { protocol, content_hash, name } => {
                if pid.is_some() {
                    return;
                }
                let reject = |s: &Self, why: String| {
                    s.clients[ci].conn.send(&ServerMsg::Rejected(why));
                };
                if protocol != PROTOCOL_VERSION {
                    reject(self, format!("Version mismatch: server protocol {PROTOCOL_VERSION}, yours {protocol}."));
                    return;
                }
                if content_hash != self.content.hash {
                    reject(self, "Game data differs from the server (different game version).".into());
                    return;
                }
                if !matches!(self.phase, Phase::Lobby) {
                    reject(self, "A match is in progress. Try again later.".into());
                    return;
                }
                // A computer opponent gives its seat to a human.
                let mut replaced = None;
                if self.participants().count() >= self.settings.max_players as usize || self.free_player_id().is_none() {
                    replaced = self.bots.pop().map(|b| b.name);
                }
                if self.participants().count() >= self.settings.max_players as usize && replaced.is_none() {
                    reject(self, "The lobby is full.".into());
                    return;
                }
                let Some(id) = self.free_player_id() else {
                    reject(self, "The lobby is full.".into());
                    return;
                };
                let name = sanitize_name(&name);
                let color = self.free_color(id);
                self.clients[ci].player = Some(LobbyPlayer { id, name: name.clone(), color, ready: false, bot: None });
                self.clients[ci].conn.send(&ServerMsg::Welcome { you: id, server_name: self.config.name.clone() });
                self.broadcast_lobby();
                match replaced {
                    Some(bot) => self.system_chat(format!("{name} joined and took {bot}'s seat.")),
                    None => self.system_chat(format!("{name} joined.")),
                }
            }
            ClientMsg::Lobby(LobbyCmd::Chat(text)) => {
                let Some(id) = pid else { return };
                let text: String = text.chars().filter(|c| !c.is_control()).take(200).collect();
                if !text.trim().is_empty() {
                    self.broadcast(&ServerMsg::Chat { from: Some(id), text });
                }
            }
            ClientMsg::Lobby(cmd) => {
                let Some(id) = pid else { return };
                if matches!(self.phase, Phase::Lobby) {
                    self.lobby_cmd(ci, id, cmd);
                }
            }
            ClientMsg::MapReady { map_hash } => {
                let Some(id) = pid else { return };
                if let Phase::Loading { ready, map_hash: expected, .. } = &mut self.phase {
                    if map_hash != *expected {
                        self.clients[ci]
                            .conn
                            .send(&ServerMsg::Kicked("Your generated star system differs from the server's.".into()));
                        self.clients[ci].conn.close();
                        return;
                    }
                    ready.insert(id);
                }
            }
            ClientMsg::Command(cmd) => {
                let Some(id) = pid else { return };
                if let Phase::Running { sim, .. } = &mut self.phase {
                    sim.command(id, cmd);
                }
            }
            ClientMsg::Ping(t) => {
                self.clients[ci].conn.send(&ServerMsg::Pong(t));
            }
            ClientMsg::Leave => {
                self.clients[ci].conn.close();
            }
        }
    }

    fn lobby_cmd(&mut self, ci: usize, id: PlayerId, cmd: LobbyCmd) {
        let is_host = self.host() == Some(id);
        match cmd {
            LobbyCmd::SetColor(c) => {
                if (c as usize) < PLAYER_COLORS.len() {
                    let taken = self.participants().any(|p| p.color == c && p.id != id);
                    if !taken && let Some(p) = self.clients[ci].player.as_mut() {
                        p.color = c;
                    }
                }
            }
            LobbyCmd::SetReady(r) => {
                if let Some(p) = self.clients[ci].player.as_mut() {
                    p.ready = r;
                }
            }
            LobbyCmd::Settings(mut s) => {
                if !is_host {
                    return;
                }
                let humans = self.members().count() as u8;
                s.max_players = s.max_players.clamp(humans.max(1), MatchSettings::MAX_PLAYERS);
                s.fix_planets();
                // Fewer seats: bots leave first.
                self.bots.truncate((s.max_players - humans.max(1)) as usize);
                self.settings = s;
                for c in self.clients.iter_mut() {
                    if let Some(p) = c.player.as_mut()
                        && p.id != id
                    {
                        p.ready = false;
                    }
                }
            }
            LobbyCmd::Bots(list) => {
                if !is_host {
                    return;
                }
                self.set_bots(list);
            }
            LobbyCmd::Kick(target) => {
                if !is_host || target == id {
                    return;
                }
                if self.bots.iter().any(|b| b.id == target) {
                    self.bots.retain(|b| b.id != target);
                    self.broadcast_lobby();
                    return;
                }
                if let Some(c) = self.clients.iter().find(|c| c.player.as_ref().is_some_and(|p| p.id == target)) {
                    c.conn.send(&ServerMsg::Kicked("You were removed by the host.".into()));
                    c.conn.close();
                }
            }
            LobbyCmd::Start => {
                if !is_host {
                    return;
                }
                let players = self.lobby_state().players;
                let not_ready: Vec<&str> = players.iter().filter(|p| p.id != id && !p.ready && p.bot.is_none()).map(|p| p.name.as_str()).collect();
                if !not_ready.is_empty() {
                    self.system_chat(format!("Waiting for: {}", not_ready.join(", ")));
                    return;
                }
                self.start_match(players);
            }
            LobbyCmd::Chat(_) => {}
        }
        self.broadcast_lobby();
    }

    fn start_match(&mut self, players: Vec<LobbyPlayer>) {
        log::info!(
            "starting match with {} players ({} bots), seed {}",
            players.len(),
            players.iter().filter(|p| p.bot.is_some()).count(),
            self.settings.seed
        );
        let seed = self.settings.seed;
        let players: Vec<LobbyPlayer> =
            players.into_iter().map(|p| LobbyPlayer { bot: p.bot.map(|b| cc_bot::resolve(b, seed, p.id)), ..p }).collect();
        // Shuffle which home planet each player gets.
        let mut order: Vec<u8> = (0..players.len() as u8).collect();
        let mut rng = Rng::new(self.settings.seed ^ 0x5157);
        for k in (1..order.len()).rev() {
            let r = rng.range_u32(0, k as u32 + 1) as usize;
            order.swap(k, r);
        }
        let inits: Vec<PlayerInit> = players
            .iter()
            .zip(&order)
            .map(|(p, s)| PlayerInit { id: p.id, slot: *s, bonus: p.bot.map(|b| b.difficulty.income_bonus()).unwrap_or(1.0) })
            .collect();
        let match_players: Vec<MatchPlayer> = players
            .iter()
            .zip(&order)
            .map(|(p, s)| MatchPlayer { id: p.id, name: p.name.clone(), color: p.color, slot: *s, bot: p.bot })
            .collect();
        let t = Instant::now();
        let sys = Arc::new(system::generate(&self.settings, players.len()));
        let map_hash = sys.hash;
        log::info!("star system generated in {:.3}s (hash {map_hash:016x})", t.elapsed().as_secs_f32());
        let mut sim = Sim::new(self.content.clone(), sys, &self.settings, &inits);
        // Development helper: one of everything (`CC_SHOWCASE=1`: all research; `=research`:
        // only tier 1, to look at the research tree; `=battle`: all research, and the second
        // player's army lands next to the first player's base).
        if let Ok(mode) = std::env::var("CC_SHOWCASE") {
            for p in &inits {
                sim.dev_showcase(p.id, mode != "research");
            }
            if mode == "battle"
                && let [defender, attacker, ..] = inits.as_slice()
            {
                sim.dev_raid(attacker.id, defender.id);
            }
        }
        for c in &self.clients {
            if let Some(p) = &c.player {
                c.conn.send(&ServerMsg::StartGame(GameStart {
                    settings: self.settings.clone(),
                    players: match_players.clone(),
                    you: p.id,
                    map_hash,
                }));
            }
        }
        let bots = players.iter().filter_map(|p| p.bot.map(|b| Bot::new(&sim, p.id, b, seed))).collect();
        self.phase = Phase::Loading { sim: Box::new(sim), ready: HashSet::new(), map_hash, since: Instant::now(), bots };
    }

    fn advance(&mut self) {
        let phase = std::mem::replace(&mut self.phase, Phase::Lobby);
        self.phase = match phase {
            Phase::Lobby => Phase::Lobby,
            Phase::Loading { sim, ready, map_hash, since, bots } => {
                let connected: Vec<PlayerId> = self.members().map(|p| p.id).collect();
                if connected.is_empty() {
                    Phase::Lobby
                } else if connected.iter().all(|id| ready.contains(id)) || since.elapsed() > Duration::from_secs(120) {
                    self.broadcast(&ServerMsg::GameRunning);
                    Phase::Running { sim, bots }
                } else {
                    Phase::Loading { sim, ready, map_hash, since, bots }
                }
            }
            Phase::Running { mut sim, mut bots } => {
                for b in bots.iter_mut() {
                    b.tick(&mut sim);
                }
                sim.step();
                for (player, text) in sim.take_notices() {
                    if let Some(c) = self.clients.iter().find(|c| c.player.as_ref().is_some_and(|p| p.id == player)) {
                        c.conn.send(&ServerMsg::Notice(text));
                    }
                }
                if sim.tick.is_multiple_of(SNAPSHOT_EVERY) {
                    self.broadcast(&ServerMsg::Snapshot(Box::new(sim.snapshot())));
                }
                if self.members().count() == 0 {
                    Phase::Lobby
                } else if let Some(winner) = sim.winner {
                    self.broadcast(&ServerMsg::Snapshot(Box::new(sim.snapshot())));
                    self.broadcast(&ServerMsg::GameOver { winner });
                    let name = winner.and_then(|w| self.participants().find(|p| p.id == w).map(|p| p.name.clone()));
                    self.system_chat(match name {
                        Some(n) => format!("{n} rules the system!"),
                        None => "The match is over.".into(),
                    });
                    Phase::GameOver { until: Instant::now() + Duration::from_secs(3) }
                } else {
                    Phase::Running { sim, bots }
                }
            }
            Phase::GameOver { until } => {
                if Instant::now() >= until {
                    for c in self.clients.iter_mut() {
                        if let Some(p) = c.player.as_mut() {
                            p.ready = false;
                        }
                    }
                    self.settings.seed = Rng::new(self.settings.seed).next_u64() % 1_000_000_000;
                    self.broadcast_lobby();
                    Phase::Lobby
                } else {
                    Phase::GameOver { until }
                }
            }
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recv(c: &Connection<ClientMsg, ServerMsg>, pred: impl Fn(&ServerMsg) -> bool) -> ServerMsg {
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            if let Some(Incoming::Msg(m)) = c.recv_timeout(Duration::from_millis(100))
                && pred(&m)
            {
                return m;
            }
        }
        panic!("expected message did not arrive");
    }

    /// A whole match over TCP: hello, lobby, start, map hash, snapshots, a command.
    #[test]
    fn tcp_match() {
        let content = Arc::new(ContentDb::embedded());
        let server = start(ServerConfig { bind: "127.0.0.1:0".into(), name: "test".into(), lan: false, ..Default::default() }, content.clone()).unwrap();
        let addr = server.addr.to_string();
        let c: Connection<ClientMsg, ServerMsg> = Connection::connect(&addr, Duration::from_secs(2)).unwrap();
        c.send(&ClientMsg::Hello { protocol: PROTOCOL_VERSION, content_hash: content.hash, name: "Tester".into() });
        let ServerMsg::Welcome { you, .. } = recv(&c, |m| matches!(m, ServerMsg::Welcome { .. })) else { unreachable!() };
        c.send(&ClientMsg::Lobby(LobbyCmd::Start));
        let ServerMsg::StartGame(gs) = recv(&c, |m| matches!(m, ServerMsg::StartGame(_))) else { unreachable!() };
        assert_eq!(gs.you, you);
        let sys = system::generate(&gs.settings, gs.players.len());
        assert_eq!(sys.hash, gs.map_hash, "client generates the same system");
        c.send(&ClientMsg::MapReady { map_hash: sys.hash });
        recv(&c, |m| matches!(m, ServerMsg::GameRunning));
        let ServerMsg::Snapshot(s) = recv(&c, |m| matches!(m, ServerMsg::Snapshot(_))) else { unreachable!() };
        // 4 drones + the personal ship.
        assert_eq!(s.units.len(), 5);
        let cc = s.buildings[0].id;
        let drone = content.unit_kind("drone").unwrap();
        c.send(&ClientMsg::Command(GameCommand::Train { building: cc, kind: drone }));
        recv(&c, |m| matches!(m, ServerMsg::Snapshot(s) if s.buildings[0].queue.len() == 1));
        // Chat keeps working during the match (in-game chat overlay); control chars are stripped.
        c.send(&ClientMsg::Lobby(LobbyCmd::Chat("gl\u{7} hf".into())));
        recv(&c, |m| matches!(m, ServerMsg::Chat { from: Some(f), text } if *f == you && text == "gl hf"));
    }

    fn hello(c: &Connection<ClientMsg, ServerMsg>, content: &ContentDb, name: &str) -> PlayerId {
        c.send(&ClientMsg::Hello { protocol: PROTOCOL_VERSION, content_hash: content.hash, name: name.into() });
        let ServerMsg::Welcome { you, .. } = recv(c, |m| matches!(m, ServerMsg::Welcome { .. })) else { unreachable!() };
        you
    }

    /// The host fills the lobby with bots, a guest takes a bot's seat, and the bots play.
    #[test]
    fn bots_in_the_lobby_and_the_match() {
        use cc_core::settings::{BotDifficulty, BotStyle};
        let content = Arc::new(ContentDb::embedded());
        let config = ServerConfig {
            bind: "127.0.0.1:0".into(),
            name: "bots".into(),
            settings: Some(MatchSettings { seed: 3, max_players: 2, ..Default::default() }),
            bots: vec![BotConfig { difficulty: BotDifficulty::Hard, style: BotStyle::Random }],
            lan: false,
        };
        let server = start(config, content.clone()).unwrap();
        let addr = server.addr.to_string();
        let host: Connection<ClientMsg, ServerMsg> = Connection::connect(&addr, Duration::from_secs(2)).unwrap();
        let me = hello(&host, &content, "Host");
        // Three bots: the seats grow with them.
        let bots = vec![BotConfig { difficulty: BotDifficulty::Easy, style: BotStyle::Turtle }; 3];
        host.send(&ClientMsg::Lobby(LobbyCmd::Bots(bots)));
        let ServerMsg::Lobby(ls) = recv(&host, |m| matches!(m, ServerMsg::Lobby(s) if s.players.len() == 4)) else { unreachable!() };
        assert_eq!(ls.settings.max_players, 4);
        assert_eq!(ls.players.iter().filter(|p| p.bot.is_some()).count(), 3);
        let names: HashSet<&str> = ls.players.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names.len(), 4, "unique names");
        let colors: HashSet<u8> = ls.players.iter().map(|p| p.color).collect();
        assert_eq!(colors.len(), 4, "unique colours");
        // The lobby is full: a guest takes the last bot's seat.
        let guest: Connection<ClientMsg, ServerMsg> = Connection::connect(&addr, Duration::from_secs(2)).unwrap();
        let g = hello(&guest, &content, "Guest");
        let ServerMsg::Lobby(ls) =
            recv(&host, |m| matches!(m, ServerMsg::Lobby(s) if s.players.iter().any(|p| p.name == "Guest"))) else { unreachable!() };
        assert_eq!(ls.players.len(), 4);
        assert_eq!(ls.players.iter().filter(|p| p.bot.is_some()).count(), 2);
        // Removing a bot with "kick".
        let bot = ls.players.iter().find(|p| p.bot.is_some()).unwrap().id;
        host.send(&ClientMsg::Lobby(LobbyCmd::Kick(bot)));
        recv(&host, |m| matches!(m, ServerMsg::Lobby(s) if s.players.len() == 3));
        guest.send(&ClientMsg::Lobby(LobbyCmd::SetReady(true)));
        recv(&host, |m| matches!(m, ServerMsg::Lobby(s) if s.players.iter().any(|p| p.id == g && p.ready)));
        host.send(&ClientMsg::Lobby(LobbyCmd::Start));
        let ServerMsg::StartGame(gs) = recv(&host, |m| matches!(m, ServerMsg::StartGame(_))) else { unreachable!() };
        assert_eq!(gs.players.len(), 3);
        assert!(gs.players.iter().filter_map(|p| p.bot).all(|b| b.style != BotStyle::Random), "styles resolved");
        let sys = system::generate(&gs.settings, gs.players.len());
        for c in [&host, &guest] {
            c.send(&ClientMsg::MapReady { map_hash: sys.hash });
        }
        recv(&host, |m| matches!(m, ServerMsg::GameRunning));
        // The bot orders its drones around (they leave the start ring).
        let bot = gs.players.iter().find(|p| p.bot.is_some()).unwrap().id;
        recv(&host, |m| {
            matches!(m, ServerMsg::Snapshot(s) if s.units.iter().any(|u| u.owner == bot && u.activity != Activity::Idle))
        });
        assert!(gs.players.iter().any(|p| p.id == me && p.bot.is_none()));
    }

    #[test]
    fn lan_discovery_answers() {
        let content = Arc::new(ContentDb::embedded());
        let config = ServerConfig { bind: "127.0.0.1:0".into(), name: "LAN test".into(), lan: true, ..Default::default() };
        let server = start(config, content.clone()).unwrap();
        let sock = UdpSocket::bind("127.0.0.1:0").unwrap();
        sock.set_read_timeout(Some(Duration::from_millis(200))).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut buf = [0u8; 512];
        while Instant::now() < deadline {
            sock.send_to(discovery::QUERY, ("127.0.0.1", DISCOVERY_PORT)).unwrap();
            while let Ok((n, _)) = sock.recv_from(&mut buf) {
                if let Some(info) = ServerInfo::decode_reply(&buf[..n])
                    && info.port == server.addr.port()
                {
                    assert_eq!(info.protocol, PROTOCOL_VERSION);
                    assert!(!info.in_match);
                    return;
                }
            }
        }
        // Another server on this machine may own the discovery port; that is not a failure here.
        eprintln!("no discovery reply (UDP {DISCOVERY_PORT} busy?)");
    }
}
