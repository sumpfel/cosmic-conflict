//! # cc_protocol — client/server messages
//!
//! Server-authoritative: clients send intents ([`GameCommand`]), the server validates them,
//! runs the simulation at [`TICK_RATE`] Hz and sends a [`Snapshot`] every [`SNAPSHOT_EVERY`]
//! ticks. Frames are `[u32 len][postcard]` over TCP (see [`transport`]).

pub mod transport;

use cc_core::{Amounts, Inventory, ItemKind, PlayerId};
use cc_core::content::{BuildingKind, UnitKind};
use cc_core::research::TechKind;
use cc_core::settings::{BotConfig, MatchSettings, SystemSize};
use serde::{Deserialize, Serialize};

pub use cc_core::system::NO_PLANET;

/// Bump on every incompatible message change.
pub const PROTOCOL_VERSION: u32 = 10;
pub const DEFAULT_PORT: u16 = 47900;
/// UDP port on which servers answer LAN discovery queries ([`discovery`]).
pub const DISCOVERY_PORT: u16 = 47901;
pub const TICK_RATE: u32 = 20;
pub const TICK_DT: f32 = 1.0 / TICK_RATE as f32;
/// A snapshot is sent every this many ticks (10 Hz).
pub const SNAPSHOT_EVERY: u64 = 2;
/// Research projects a lab can have queued.
pub const MAX_RESEARCH_QUEUE: usize = 5;

pub type EntityId = u32;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LobbyPlayer {
    pub id: PlayerId,
    pub name: String,
    pub color: u8,
    pub ready: bool,
    /// A computer opponent (added by the host).
    pub bot: Option<BotConfig>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LobbyState {
    pub players: Vec<LobbyPlayer>,
    pub host: PlayerId,
    pub settings: MatchSettings,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum LobbyCmd {
    SetColor(u8),
    SetReady(bool),
    /// Host only.
    Settings(MatchSettings),
    /// Host only.
    Start,
    /// Host only.
    Kick(PlayerId),
    Chat(String),
    /// Host only: the computer opponents. Bots keep their name and colour by position, extra
    /// ones are added, missing ones removed; the server keeps humans + bots within the limit.
    Bots(Vec<BotConfig>),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MatchPlayer {
    pub id: PlayerId,
    pub name: String,
    pub color: u8,
    /// Index into the generated star system's home planets.
    pub slot: u8,
    /// Computer opponent (a random style is resolved when the match starts).
    pub bot: Option<BotConfig>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GameStart {
    pub settings: MatchSettings,
    pub players: Vec<MatchPlayer>,
    pub you: PlayerId,
    /// Hash of the generated star system; the client compares after generating it.
    pub map_hash: u64,
}

/// Where a move order goes.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Target {
    /// A point on a planet's surface (unit direction from its centre).
    Ground { planet: u16, dir: [f32; 3] },
    /// A point in space.
    Space { pos: [f32; 3] },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum GameCommand {
    /// Ground units walk on their planet; ships fly (to low orbit when the target is a planet).
    Move { units: Vec<EntityId>, to: Target },
    Attack { units: Vec<EntityId>, target: EntityId },
    Stop { units: Vec<EntityId> },
    /// Builders start a building (pays the cost). A colonizer flies there and founds it.
    Build { builders: Vec<EntityId>, kind: BuildingKind, planet: u16, dir: [f32; 3] },
    /// Builders help finishing an own construction site.
    Assist { builders: Vec<EntityId>, building: EntityId },
    Train { building: EntityId, kind: UnitKind },
    /// Removes the last queued unit (refunded).
    CancelTrain { building: EntityId },
    Demolish { building: EntityId },
    /// Queues a research project in an own lab (pays the cost).
    Research { building: EntityId, tech: TechKind },
    /// Removes the last queued research project of a lab (refunded).
    CancelResearch { building: EntityId },
    Surrender,
    /// First person: spawns the player's avatar next to an own command centre / outpost
    /// (preferably on `planet`, else at home). Its id arrives in `PlayerSnap::avatar`.
    EnterFirstPerson { planet: u16 },
    /// Back to command mode: the avatar is removed.
    LeaveFirstPerson,
    /// Where the avatar stands now (unit direction from its planet's centre). The client moves
    /// it; the server only accepts steps it could have walked.
    AvatarMove { dir: [f32; 3] },
    /// The avatar gets into the player's personal ship (it must stand next to it).
    Board,
    /// The pilot steps out onto the planet the landed ship stands on.
    Disembark,
    /// Where the piloted ship is now (world position); limited like `AvatarMove`.
    ShipMove { pos: [f32; 3] },
    /// First person: takes everything from a pile on the ground into the bag (as much as
    /// fits). The avatar must stand close to it.
    Pickup { pile: EntityId },
    /// First person: throws `amount` milli-units out of the bag; they land in a new pile at
    /// `dir` (unit direction from the planet's centre), at most a few metres from the avatar.
    Drop { item: ItemKind, amount: u64, dir: [f32; 3] },
    /// First person: holds an item from the bag in the hand (`None` = empty hand).
    Hold { item: Option<ItemKind> },
    /// First person: the weapon in the hand fires along `dir` (unit vector in world space, from
    /// the eyes). The server checks cooldown and range; the first enemy on the line is hit.
    Fire { dir: [f32; 3] },
    /// First person: puts `amount` milli-units from the bag into a storage building of the
    /// player (the avatar must stand next to it). As much as fits goes in.
    Deposit { building: EntityId, item: ItemKind, amount: u64 },
    /// First person: takes `amount` milli-units from a storage building into the bag (as much
    /// as fits).
    Withdraw { building: EntityId, item: ItemKind, amount: u64 },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum ClientMsg {
    Hello { protocol: u32, content_hash: u64, name: String },
    Lobby(LobbyCmd),
    /// The client generated the star system and is ready to play.
    MapReady { map_hash: u64 },
    Command(GameCommand),
    Ping(u64),
    Leave,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Activity {
    Idle,
    Moving,
    Attacking,
    Building,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UnitSnap {
    pub id: EntityId,
    pub owner: PlayerId,
    pub kind: UnitKind,
    /// The planet a ground unit stands on, `NO_PLANET` for ships.
    pub planet: u16,
    /// Ground: unit direction from the planet's centre. Space: world position.
    pub pos: [f32; 3],
    pub hp: f32,
    pub shield: f32,
    pub activity: Activity,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BuildingSnap {
    pub id: EntityId,
    pub owner: PlayerId,
    pub kind: BuildingKind,
    pub planet: u16,
    pub dir: [f32; 3],
    pub hp: f32,
    /// Construction progress 0..1 (1 = finished).
    pub progress: f32,
    pub queue: Vec<UnitKind>,
    /// Progress of the first unit in the queue 0..1.
    pub train_progress: f32,
    pub shield: f32,
    /// Labs: queued research projects, the first one is running.
    pub research: Vec<TechKind>,
    /// Progress of the running research project 0..1.
    pub research_progress: f32,
    /// Storage buildings: what is in them (empty for every other building). The stock of a
    /// planet is the sum over the finished storage buildings the player has there.
    pub items: Amounts,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlayerSnap {
    pub id: PlayerId,
    /// Resources per second right now, per planet (only planets with income).
    pub income: Vec<(u16, Amounts)>,
    pub pop: u32,
    pub pop_cap: u32,
    pub defeated: bool,
    /// Finished research.
    pub techs: Vec<TechKind>,
    /// The player's avatar while in first person (`None` again when it died or left).
    pub avatar: Option<EntityId>,
    /// The player's personal ship (`None` while destroyed; a new one waits on the pad the next
    /// time the player enters first person).
    pub ship: Option<EntityId>,
    /// The player is flying the personal ship.
    pub piloting: bool,
    /// What the avatar carries (stays when it steps back to command mode).
    pub bag: Inventory,
    /// The item held in the hand; always something the bag contains.
    pub hand: Option<ItemKind>,
}

/// Items lying on the ground.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PileSnap {
    pub id: EntityId,
    pub planet: u16,
    /// Unit direction from the planet's centre.
    pub dir: [f32; 3],
    pub items: Amounts,
}

/// A weapon fired (for visual effects).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Shot {
    pub from: EntityId,
    pub to: EntityId,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Snapshot {
    pub tick: u64,
    pub players: Vec<PlayerSnap>,
    pub units: Vec<UnitSnap>,
    pub buildings: Vec<BuildingSnap>,
    /// Deposits whose amount changed since the previous snapshot: (id, amount left).
    pub deposits: Vec<(u32, f32)>,
    pub shots: Vec<Shot>,
    pub piles: Vec<PileSnap>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum ServerMsg {
    Welcome { you: PlayerId, server_name: String },
    Rejected(String),
    Kicked(String),
    Lobby(LobbyState),
    Chat { from: Option<PlayerId>, text: String },
    StartGame(GameStart),
    /// Every client has loaded; the simulation runs.
    GameRunning,
    Snapshot(Box<Snapshot>),
    /// A message for this player only (e.g. "not enough metal").
    Notice(String),
    GameOver { winner: Option<PlayerId> },
    Pong(u64),
}

/// LAN discovery: a client broadcasts [`discovery::QUERY`] to [`DISCOVERY_PORT`]; every server
/// on the network answers with [`discovery::REPLY`] followed by a postcard [`ServerInfo`].
pub mod discovery {
    pub const QUERY: &[u8; 8] = b"CCQUERY3";
    pub const REPLY: &[u8; 8] = b"CCREPLY3";
}

/// What a server tells LAN clients about itself.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ServerInfo {
    pub name: String,
    /// TCP port to connect to.
    pub port: u16,
    pub protocol: u32,
    pub content_hash: u64,
    /// The host's commander name (empty before the host joined).
    pub host: String,
    pub humans: u8,
    pub bots: u8,
    pub max_players: u8,
    pub size: SystemSize,
    /// A match is running (joining is not possible right now).
    pub in_match: bool,
}

impl ServerInfo {
    pub fn encode_reply(&self) -> Vec<u8> {
        let mut out = discovery::REPLY.to_vec();
        out.extend(postcard::to_allocvec(self).unwrap_or_default());
        out
    }

    pub fn decode_reply(bytes: &[u8]) -> Option<ServerInfo> {
        let body = bytes.strip_prefix(discovery::REPLY.as_slice())?;
        postcard::from_bytes(body).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_round_trip() {
        let m = ClientMsg::Command(GameCommand::Build { builders: vec![1, 2], kind: 3, planet: 0, dir: [0.0, 1.0, 0.0] });
        let bytes = postcard::to_allocvec(&m).unwrap();
        let back: ClientMsg = postcard::from_bytes(&bytes).unwrap();
        assert!(matches!(back, ClientMsg::Command(GameCommand::Build { kind: 3, .. })));
        let m = ClientMsg::Command(GameCommand::Research { building: 7, tech: 12 });
        let back: ClientMsg = postcard::from_bytes(&postcard::to_allocvec(&m).unwrap()).unwrap();
        assert!(matches!(back, ClientMsg::Command(GameCommand::Research { building: 7, tech: 12 })));
        let m = ClientMsg::Command(GameCommand::AvatarMove { dir: [0.0, 0.6, 0.8] });
        let back: ClientMsg = postcard::from_bytes(&postcard::to_allocvec(&m).unwrap()).unwrap();
        assert!(matches!(back, ClientMsg::Command(GameCommand::AvatarMove { dir }) if dir == [0.0, 0.6, 0.8]));
        let m = ClientMsg::Command(GameCommand::Drop { item: 3, amount: 1000, dir: [0.0, 0.6, 0.8] });
        let back: ClientMsg = postcard::from_bytes(&postcard::to_allocvec(&m).unwrap()).unwrap();
        assert!(matches!(back, ClientMsg::Command(GameCommand::Drop { item: 3, amount: 1000, .. })));
        let m = ClientMsg::Command(GameCommand::Fire { dir: [0.0, 0.0, 1.0] });
        let back: ClientMsg = postcard::from_bytes(&postcard::to_allocvec(&m).unwrap()).unwrap();
        assert!(matches!(back, ClientMsg::Command(GameCommand::Fire { dir: [0.0, 0.0, 1.0] })));
        let m = ClientMsg::Command(GameCommand::Hold { item: Some(3) });
        let back: ClientMsg = postcard::from_bytes(&postcard::to_allocvec(&m).unwrap()).unwrap();
        assert!(matches!(back, ClientMsg::Command(GameCommand::Hold { item: Some(3) })));
        let m = ClientMsg::Lobby(LobbyCmd::Bots(vec![BotConfig::default(); 3]));
        let back: ClientMsg = postcard::from_bytes(&postcard::to_allocvec(&m).unwrap()).unwrap();
        assert!(matches!(back, ClientMsg::Lobby(LobbyCmd::Bots(b)) if b.len() == 3));
    }

    #[test]
    fn discovery_reply_round_trip() {
        let info = ServerInfo {
            name: "LAN party".into(),
            port: 47900,
            protocol: PROTOCOL_VERSION,
            content_hash: 42,
            host: "Ann".into(),
            humans: 1,
            bots: 2,
            max_players: 4,
            size: SystemSize::Huge,
            in_match: false,
        };
        assert_eq!(ServerInfo::decode_reply(&info.encode_reply()), Some(info));
        assert_eq!(ServerInfo::decode_reply(b"garbage"), None);
    }
}
