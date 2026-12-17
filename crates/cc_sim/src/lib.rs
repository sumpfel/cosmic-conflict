//! # cc_sim — the authoritative simulation
//!
//! Runs on the server only. Ground units live on a planet's surface (a unit direction from its
//! centre) and walk along great circles; ships fly in straight lines through space, slide around
//! planets and the sun, and hover in low orbit when sent to a planet. The terrain relief is
//! cosmetic: the simulation uses each planet's base sphere.
//!
//! Every number of a unit or building comes from its owner's [`Stats`] (the data files changed
//! by finished research). Hits drain shields first, then the hull (damage kind × armour class,
//! minus armour, see `data/combat.ron`); splash hits other enemies around the target.
//! Stealthed units can only be targeted by players with a detector in range.
//! The planet type (`Biome::traits`) scales housing, extraction, construction and ground speed.
//!
//! `Sim::step()` order: economy (income, extraction, population) → training → research →
//! detection → units (orders, movement, weapons) → building weapons → separation → damage →
//! shields, repair and auras → deaths → defeat / victory.

mod tests;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use cc_core::content::{Aura, BuildingKind, DamageKind, Domain, Sensors, UnitKind, Weapon};
use cc_core::research::{self, Stats, TechKind};
use cc_core::settings::MatchSettings;
use cc_core::system::{ORBIT_ALTITUDE, PAD_RADIUS, SUN_RADIUS, StarSystem};
use cc_core::item::{ItemDef, MILLI, milli, transfer};
use cc_core::{Amounts, ContentDb, Inventory, ItemKind, PlayerId, Res, Vec3, geo};
use cc_protocol::*;

pub const MAX_QUEUE: usize = 5;
pub const POP_LIMIT: u32 = 200;
/// An `AvatarMove` may cover at most this many seconds of sprinting (+ 2 m), so a client
/// cannot teleport its avatar, while a short network hitch does not rubber-band it.
pub const AVATAR_STEP_SECS: f32 = 0.6;
/// How close the avatar must stand to its ship to board it (m).
pub const BOARD_RANGE: f32 = 8.0;
/// Highest the ship may be above the terrain for its pilot to step out (m). Generous: the
/// server does not know roofs, and the client only lets the pilot out once landed.
pub const DISEMBARK_HEIGHT: f32 = 22.0;
/// A parked ship floats this high above the landing pad (m).
pub const PARK_HEIGHT: f32 = 1.6;
/// How close the avatar must stand to a pile to pick it up (m); the client aims a bit shorter.
pub const PICKUP_RANGE: f32 = 4.5;
/// Height of the avatar's eyes above its feet (m): where shots start. The client uses the same.
pub const EYE_HEIGHT: f32 = 1.7;
/// How close to a storage building's edge the avatar must stand to use it (m).
pub const STORE_RANGE: f32 = 5.0;
/// Farthest a thrown item lands from the avatar (m).
pub const DROP_RANGE: f32 = 3.0;
/// Piles lying around at most (a full match must not fill the snapshot).
pub const MAX_PILES: usize = 400;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Loc {
    Ground { planet: u16, dir: Vec3 },
    Space { pos: Vec3 },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Order {
    Idle,
    Move(Loc),
    Attack(EntityId),
    /// Help constructing this building.
    Build(EntityId),
    /// Colonizer: fly to the planet and found the building there.
    Found { kind: BuildingKind, planet: u16, dir: Vec3 },
}

#[derive(Clone, Debug)]
pub struct Unit {
    pub id: EntityId,
    pub owner: PlayerId,
    pub kind: UnitKind,
    pub loc: Loc,
    pub hp: f32,
    pub order: Order,
    pub cooldown: f32,
    pub shield: f32,
    /// Seconds since the last hit (shields recharge after `CombatRules::shield_delay`).
    pub since_hit: f32,
    /// Stealth: seconds left during which everyone can target it (after firing).
    pub revealed: f32,
}

#[derive(Clone, Debug)]
pub struct Building {
    pub id: EntityId,
    pub owner: PlayerId,
    pub kind: BuildingKind,
    pub planet: u16,
    pub dir: Vec3,
    pub hp: f32,
    pub progress: f32,
    pub queue: Vec<UnitKind>,
    pub train_time: f32,
    pub cooldown: f32,
    /// Extractors: the deposit they mine.
    pub deposit: Option<u32>,
    /// Training is waiting for housing (notice sent once).
    pub stalled: bool,
    pub shield: f32,
    pub since_hit: f32,
    /// Labs: queued research projects (the first one runs).
    pub research: Vec<TechKind>,
    pub research_time: f32,
    /// Storage buildings: what is in them (empty and unused for every other building).
    pub items: Inventory,
}

impl Building {
    pub fn finished(&self) -> bool {
        self.progress >= 1.0
    }
}

/// Items lying on the ground, picked up in first person.
#[derive(Clone, Debug)]
pub struct Pile {
    pub id: EntityId,
    pub planet: u16,
    pub dir: Vec3,
    pub items: Inventory,
}

#[derive(Clone, Debug)]
pub struct PlayerState {
    pub id: PlayerId,
    pub slot: u8,
    /// Resources per second on each planet (index = planet), for the HUD. The stock itself is
    /// not here: it lives in the storage buildings (`Building::items`).
    pub income: Vec<Amounts>,
    /// Income below one milli-unit, kept for the next tick (index = planet * items + item).
    carry: Vec<f32>,
    pub pop: u32,
    pub pop_cap: u32,
    pub defeated: bool,
    pub surrendered: bool,
    /// Finished research (index = tech kind).
    pub techs: Vec<bool>,
    /// The avatar while the player is in first person.
    pub avatar: Option<EntityId>,
    /// The personal ship (`None` while destroyed).
    pub ship: Option<EntityId>,
    /// Flying the personal ship (the avatar is inside it).
    pub piloting: bool,
    /// What the avatar carries; it stays when the player goes back to command mode.
    pub bag: Inventory,
    /// The item held in the hand (the bag contains it).
    pub hand: Option<ItemKind>,
    /// Seconds until the held weapon can fire again.
    pub fire_cooldown: f32,
    /// Income and mining multiplier (1 for everyone but the Insane computer opponent).
    pub bonus: f32,
}

impl PlayerState {
    pub fn done_techs(&self) -> Vec<TechKind> {
        (0..self.techs.len() as TechKind).filter(|k| self.techs[*k as usize]).collect()
    }
}

#[derive(Clone, Copy, Debug)]
pub struct PlayerInit {
    pub id: PlayerId,
    /// Which home planet of the star system.
    pub slot: u8,
    /// Income and mining multiplier (see [`PlayerState::bonus`]).
    pub bonus: f32,
}

impl PlayerInit {
    pub fn new(id: PlayerId, slot: u8) -> Self {
        PlayerInit { id, slot, bonus: 1.0 }
    }
}

pub struct Sim {
    pub content: Arc<ContentDb>,
    pub system: Arc<StarSystem>,
    pub tick: u64,
    pub players: Vec<PlayerState>,
    pub units: BTreeMap<EntityId, Unit>,
    pub buildings: BTreeMap<EntityId, Building>,
    /// Items on the ground.
    pub piles: BTreeMap<EntityId, Pile>,
    /// Amount left per deposit (index = deposit id).
    pub deposits: Vec<f32>,
    next_id: EntityId,
    shots: Vec<Shot>,
    changed_deposits: BTreeSet<u32>,
    notices: Vec<(PlayerId, String)>,
    /// Set when the match is over: `Some(winner)`.
    pub winner: Option<Option<PlayerId>>,
    /// Effective stats per player (recomputed when research finishes).
    stats: BTreeMap<PlayerId, Arc<Stats>>,
    /// Stealthed units: bit mask of the players who can target them right now.
    detected: BTreeMap<EntityId, u32>,
}

/// Puts `amount` of `kind` into the containers `ids` in turn; what no container has room for is
/// lost, unless `force` is set (then the first container takes the rest above its capacity).
/// Returns how much went in.
fn deposit_into(buildings: &mut BTreeMap<EntityId, Building>, items: &[ItemDef], ids: &[EntityId], kind: ItemKind, amount: u64, force: bool) -> u64 {
    let mut left = amount;
    for id in ids {
        if left == 0 {
            break;
        }
        if let Some(b) = buildings.get_mut(id) {
            left -= b.items.deposit(items, kind, left);
        }
    }
    if force
        && left > 0
        && let Some(b) = ids.first().and_then(|id| buildings.get_mut(id))
    {
        b.items.items.add(kind, left);
        left = 0;
    }
    amount - left
}

/// A weapon hit, applied after everything moved and fired.
#[derive(Clone, Copy, Debug)]
struct Hit {
    target: EntityId,
    damage: f32,
    kind: DamageKind,
}

/// The strongest aura effects reaching one entity.
#[derive(Clone, Copy, Debug, Default)]
struct AuraEffect {
    shield: f32,
    shield_regen: f32,
    repair: f32,
}

fn bit(p: PlayerId) -> u32 {
    1 << (p as u32 & 31)
}

/// Something that can be shot at.
#[derive(Clone, Copy, Debug)]
struct Body {
    id: EntityId,
    owner: PlayerId,
    pos: Vec3,
    /// A ship (in space) rather than something on a surface.
    space: bool,
    planet: u16,
    radius: f32,
    stealth: bool,
    /// Players that can target it although it is stealthed.
    detected: u32,
}

impl Body {
    fn targetable_by(&self, player: PlayerId) -> bool {
        !self.stealth || self.detected & bit(player) != 0
    }
}

fn can_hit(w: &Weapon, attacker_planet: Option<u16>, target: &Body) -> bool {
    if target.space {
        w.space
    } else {
        // Ground weapons only reach the surface of the planet they stand on.
        w.ground && attacker_planet.is_none_or(|p| p == target.planet)
    }
}

fn arr(v: Vec3) -> [f32; 3] {
    [v.x, v.y, v.z]
}

fn vec(a: [f32; 3]) -> Option<Vec3> {
    let v = Vec3::from_array(a);
    (v.is_finite() && v.length_squared() > 1e-8).then_some(v)
}

/// Formation offset for the i-th unit of a group (sunflower spiral), in metres.
fn spread(i: usize) -> (f32, f32) {
    if i == 0 { (0.0, 0.0) } else { (i as f32 * 2.399_963, 2.6 * (i as f32).sqrt()) }
}

impl Sim {
    pub fn new(content: Arc<ContentDb>, system: Arc<StarSystem>, settings: &MatchSettings, players: &[PlayerInit]) -> Self {
        let deposits = system.deposits.iter().map(|d| d.amount).collect();
        let mut sim = Sim {
            content,
            system,
            tick: 0,
            players: Vec::new(),
            units: BTreeMap::new(),
            buildings: BTreeMap::new(),
            piles: BTreeMap::new(),
            deposits,
            next_id: 1,
            shots: Vec::new(),
            changed_deposits: BTreeSet::new(),
            notices: Vec::new(),
            winner: None,
            stats: BTreeMap::new(),
            detected: BTreeMap::new(),
        };
        let base = Arc::new(Stats::new(&sim.content, &[]));
        let content = sim.content.clone();
        let cc = content.buildings.iter().position(|b| b.start).expect("validated: one start building") as BuildingKind;
        // One entry per unit to spawn, in data order.
        let crew: Vec<UnitKind> = content.units.iter().enumerate().flat_map(|(k, u)| std::iter::repeat_n(k as UnitKind, u.start as usize)).collect();
        let mut start_stock = Amounts::default();
        for (r, amount) in Res::ALL.into_iter().zip(settings.start.amounts()) {
            start_stock.add(r.item(), milli(amount));
        }
        let planets = sim.system.planets.len();
        for p in players {
            sim.players.push(PlayerState {
                id: p.id,
                slot: p.slot,
                income: vec![Amounts::default(); planets],
                carry: vec![0.0; planets * content.items.len()],
                pop: 0,
                pop_cap: 0,
                defeated: false,
                surrendered: false,
                techs: vec![false; sim.content.techs.len()],
                avatar: None,
                ship: None,
                piloting: false,
                bag: Inventory::with_capacity(content.avatar_kind().map_or(0, |k| content.unit(k).bag)),
                hand: None,
                fire_cooldown: 0.0,
                bonus: p.bonus.max(0.0),
            });
            sim.stats.insert(p.id, base.clone());
            let Some(home) = sim.system.home_of(p.slot) else { continue };
            let (planet, start, radius) = (home.id, home.start_dir, home.radius);
            let id = sim.spawn_building(p.id, cc, planet, start, None);
            let b = sim.buildings.get_mut(&id).expect("just spawned");
            b.progress = 1.0;
            b.hp = base.building(cc).hp;
            b.shield = base.building(cc).shield;
            for (kind, amount) in start_stock.iter() {
                b.items.deposit(&content.items, kind, amount);
            }
            let ring = (sim.content.building(cc).radius + 3.0) / radius;
            for (i, kind) in crew.iter().enumerate() {
                let dir = geo::offset(start, 0.4 + i as f32 * 1.5, ring);
                sim.spawn_unit(p.id, *kind, Loc::Ground { planet, dir });
            }
            sim.spawn_personal_ship(p.id);
            sim.scatter_items(planet, start, radius, sim.system.landing_pad(p.slot).map(|pad| pad.dir));
        }
        sim.update_population();
        sim
    }

    fn alloc(&mut self) -> EntityId {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    /// Puts the items with `scatter` on the ground around a home base, away from the landing pad.
    fn scatter_items(&mut self, planet: u16, start: Vec3, radius: f32, pad: Option<Vec3>) {
        let content = self.content.clone();
        for (kind, def) in content.items.iter().enumerate().filter(|(_, d)| d.portable.is_some() && d.scatter > 0) {
            for i in 0..def.scatter {
                // Sunflower spiral around the base, 14 m and further out.
                let dir = geo::offset(start, i as f32 * 2.399_963 + kind as f32 * 1.3, (14.0 + 2.6 * (i as f32).sqrt()) / radius);
                if pad.is_some_and(|pad| geo::angle_between(dir, pad) < (PAD_RADIUS + 3.0) / radius) {
                    continue;
                }
                let mut items = Inventory::default();
                items.items.add(kind as ItemKind, MILLI as u64);
                self.spawn_pile(planet, dir, items);
            }
        }
    }

    fn spawn_pile(&mut self, planet: u16, dir: Vec3, items: Inventory) -> EntityId {
        let id = self.alloc();
        self.piles.insert(id, Pile { id, planet, dir, items });
        id
    }

    pub fn spawn_unit(&mut self, owner: PlayerId, kind: UnitKind, loc: Loc) -> EntityId {
        let id = self.alloc();
        let st = self.stats_of(owner).unit(kind).clone();
        self.units.insert(
            id,
            Unit { id, owner, kind, loc, hp: st.hp, order: Order::Idle, cooldown: 0.0, shield: st.shield, since_hit: 99.0, revealed: 0.0 },
        );
        id
    }

    fn spawn_building(&mut self, owner: PlayerId, kind: BuildingKind, planet: u16, dir: Vec3, deposit: Option<u32>) -> EntityId {
        let id = self.alloc();
        let hp = self.stats_of(owner).building(kind).hp * 0.1;
        self.buildings.insert(
            id,
            Building {
                id,
                owner,
                kind,
                planet,
                dir,
                hp,
                progress: 0.0,
                queue: Vec::new(),
                train_time: 0.0,
                cooldown: 0.0,
                deposit,
                stalled: false,
                shield: 0.0,
                since_hit: 99.0,
                research: Vec::new(),
                research_time: 0.0,
                items: self.content.building(kind).storage.as_ref().map(|s| s.container()).unwrap_or_default(),
            },
        );
        id
    }

    /// The effective stats of a player's units and buildings (data + finished research).
    pub fn stats_of(&self, player: PlayerId) -> Arc<Stats> {
        self.stats.get(&player).cloned().unwrap_or_else(|| Arc::new(Stats::new(&self.content, &[])))
    }

    pub fn has_tech(&self, player: PlayerId, tech: TechKind) -> bool {
        self.player(player).is_some_and(|p| p.techs.get(tech as usize).copied().unwrap_or(false))
    }

    /// Research `player` still needs for a unit / building (first missing tech).
    pub fn missing_unit_tech(&self, player: PlayerId, kind: UnitKind) -> Option<TechKind> {
        self.content.unit_tech[kind as usize].iter().copied().find(|t| !self.has_tech(player, *t))
    }

    pub fn missing_building_tech(&self, player: PlayerId, kind: BuildingKind) -> Option<TechKind> {
        self.content.building_tech[kind as usize].iter().copied().find(|t| !self.has_tech(player, *t))
    }

    /// Research queued in any of the player's labs.
    fn queued_research(&self, player: PlayerId) -> Vec<TechKind> {
        self.buildings.values().filter(|b| b.owner == player).flat_map(|b| b.research.iter().copied()).collect()
    }

    /// Effective sensors of a unit or building with its owner and world position (for fog of
    /// war). Buildings under construction only have half their sight.
    pub fn sensors_of(&self, id: EntityId) -> Option<(PlayerId, Vec3, Sensors)> {
        if let Some(u) = self.units.get(&id) {
            return Some((u.owner, self.world_pos(u.loc), self.stats_of(u.owner).unit(u.kind).sensors));
        }
        let b = self.buildings.get(&id)?;
        let mut s = self.stats_of(b.owner).building(b.kind).sensors;
        if !b.finished() {
            s = Sensors { sight: s.sight * 0.5, ..Sensors::default() };
        }
        Some((b.owner, self.system.planets[b.planet as usize].ground(b.dir), s))
    }

    /// Whether `player` can target this entity (false for stealthed enemy units that no detector
    /// of theirs sees and that have not fired recently).
    pub fn targetable_by(&self, id: EntityId, player: PlayerId) -> bool {
        match self.units.get(&id) {
            Some(u) if u.owner != player && self.content.unit(u.kind).stealth && u.revealed <= 0.0 => {
                self.detected.get(&id).is_some_and(|m| m & bit(player) != 0)
            }
            _ => true,
        }
    }

    pub fn player(&self, id: PlayerId) -> Option<&PlayerState> {
        self.players.iter().find(|p| p.id == id)
    }

    fn player_mut(&mut self, id: PlayerId) -> Option<&mut PlayerState> {
        self.players.iter_mut().find(|p| p.id == id)
    }

    fn notice(&mut self, player: PlayerId, text: impl Into<String>) {
        self.notices.push((player, text.into()));
    }

    /// Messages for single players produced since the last call.
    pub fn take_notices(&mut self) -> Vec<(PlayerId, String)> {
        std::mem::take(&mut self.notices)
    }

    pub fn world_pos(&self, loc: Loc) -> Vec3 {
        match loc {
            Loc::Ground { planet, dir } => self.system.planets[planet as usize].ground(dir),
            Loc::Space { pos } => pos,
        }
    }

    /// Checks a building site. Returns the (possibly snapped) direction and the deposit an
    /// extractor would mine.
    pub fn placement(&self, kind: BuildingKind, planet: u16, dir: Vec3) -> Result<(Vec3, Option<u32>), String> {
        let def = self.content.building(kind);
        let Some(p) = self.system.planet(planet) else { return Err("No such planet.".into()) };
        let mut dir = dir.normalize();
        let mut deposit = None;
        if def.extracts {
            let best = self
                .system
                .deposits
                .iter()
                .filter(|d| d.planet == planet && self.deposits[d.id as usize] > 0.0)
                .map(|d| (p.arc(d.dir, dir), d))
                .filter(|(a, _)| *a < def.radius + 2.5)
                .min_by(|a, b| a.0.total_cmp(&b.0));
            let Some((_, d)) = best else { return Err("Extractors must be built on a resource deposit.".into()) };
            if self.buildings.values().any(|b| b.deposit == Some(d.id)) {
                return Err("This deposit is already being mined.".into());
            }
            dir = d.dir;
            deposit = Some(d.id);
        } else if self
            .system
            .deposits
            .iter()
            .any(|d| d.planet == planet && self.deposits[d.id as usize] > 0.0 && p.arc(d.dir, dir) < def.radius + 1.5)
        {
            return Err("Too close to a resource deposit.".into());
        }
        for b in self.buildings.values().filter(|b| b.planet == planet) {
            let r = self.content.building(b.kind).radius;
            if p.arc(b.dir, dir) < r + def.radius + 1.0 {
                return Err("Blocked by another building.".into());
            }
        }
        if self.players.iter().filter_map(|pl| self.system.landing_pad(pl.slot)).any(|pad| pad.planet == planet && p.arc(pad.dir, dir) < PAD_RADIUS + def.radius + 1.0) {
            return Err("Keep the landing pad free.".into());
        }
        Ok((dir, deposit))
    }

    fn has_finished(&self, player: PlayerId, kind: BuildingKind) -> bool {
        self.buildings.values().any(|b| b.owner == player && b.kind == kind && b.finished())
    }

    /// Missing requirement for `kind`, if any.
    pub fn missing_requirement(&self, player: PlayerId, kind: BuildingKind) -> Option<BuildingKind> {
        self.content.building_requires[kind as usize].iter().copied().find(|r| !self.has_finished(player, *r))
    }

    /// The finished storage buildings of a player on a planet, by id: the planet's stock lives
    /// in them.
    fn stores(&self, player: PlayerId, planet: u16) -> Vec<EntityId> {
        self.buildings
            .values()
            .filter(|b| b.owner == player && b.planet == planet && b.finished() && self.content.building(b.kind).storage.is_some())
            .map(|b| b.id)
            .collect()
    }

    /// Everything a player holds on a planet (the sum over its storage buildings there).
    pub fn stock_at(&self, player: PlayerId, planet: u16) -> Amounts {
        let mut total = Amounts::default();
        for b in self.buildings.values().filter(|b| b.owner == player && b.planet == planet && b.finished()) {
            total.add_all(&b.items.items);
        }
        total
    }

    /// Takes `cost` from the stock of `planet` (all or nothing).
    fn pay(&mut self, player: PlayerId, planet: u16, cost: Amounts) -> bool {
        if let Some(missing) = self.stock_at(player, planet).missing(&cost) {
            let name = self.content.item(missing).name.to_lowercase();
            let pname = self.system.planets[planet as usize].name.clone();
            self.notice(player, format!("Not enough {name} on {pname}."));
            return false;
        }
        let mut left = cost;
        for id in self.stores(player, planet) {
            let b = self.buildings.get_mut(&id).expect("listed above");
            for (kind, amount) in left.clone().iter() {
                let take = amount.min(b.items.items.get(kind));
                b.items.items.remove(kind, take);
                left.remove(kind, take);
            }
        }
        true
    }

    /// Gives `factor` of `cost` back to the stock of `planet` (above the capacity if need be).
    fn refund(&mut self, player: PlayerId, planet: u16, cost: Amounts, factor: f32) {
        let ids = self.stores(player, planet);
        for (kind, amount) in cost.iter() {
            deposit_into(&mut self.buildings, &self.content.items, &ids, kind, (amount as f64 * factor as f64).round() as u64, true);
        }
    }

    /// Moves items between the avatar's bag and a storage building of the player next to it.
    fn store_move(&mut self, player: PlayerId, building: EntityId, item: ItemKind, amount: u64, into: bool) {
        if let Err(why) = self.try_store_move(player, building, item, amount, into)
            && !why.is_empty()
        {
            self.notice(player, why);
        }
    }

    fn try_store_move(&mut self, player: PlayerId, building: EntityId, item: ItemKind, amount: u64, into: bool) -> Result<(), &'static str> {
        let (planet, _, feet) = self.avatar_spot(player).ok_or("")?;
        if amount == 0 || item as usize >= self.content.items.len() {
            return Err("");
        }
        let content = self.content.clone();
        let b = self.buildings.get_mut(&building).ok_or("")?;
        let def = content.building(b.kind);
        if b.owner != player || !b.finished() || def.storage.is_none() || b.planet != planet {
            return Err("");
        }
        if self.system.planets[planet as usize].ground(b.dir).distance(feet) > def.radius + STORE_RANGE {
            return Err("Too far away.");
        }
        let p = self.players.iter_mut().find(|p| p.id == player).ok_or("")?;
        let (from, to) = if into { (&mut p.bag, &mut b.items) } else { (&mut b.items, &mut p.bag) };
        if from.items.get(item) == 0 {
            return Err("There is none of that.");
        }
        if !to.accepts(content.item(item)) {
            return Err("That does not go in there.");
        }
        let amount = amount.min(from.items.get(item)).min(to.free_for(&content.items, item));
        if amount == 0 {
            return Err(if into { "The storage is full." } else { "Your bag is full." });
        }
        transfer(&content.items, from, to, item, amount).map_err(|_| "That does not fit.")?;
        if into && p.hand == Some(item) && p.bag.items.get(item) == 0 {
            p.hand = None;
        }
        Ok(())
    }

    /// The player's units among `ids` that take orders (avatars are moved by their client).
    fn owned_units(&self, player: PlayerId, ids: &[EntityId]) -> Vec<EntityId> {
        let mut v: Vec<EntityId> = ids
            .iter()
            .copied()
            .filter(|id| self.units.get(id).is_some_and(|u| u.owner == player && !self.content.unit(u.kind).piloted()))
            .collect();
        v.sort_unstable();
        v.dedup();
        v
    }

    /// Applies a player's command (everything is validated here).
    pub fn command(&mut self, player: PlayerId, cmd: GameCommand) {
        if self.player(player).is_none_or(|p| p.defeated) || self.winner.is_some() {
            return;
        }
        match cmd {
            GameCommand::EnterFirstPerson { planet } => self.enter_first_person(player, planet),
            GameCommand::LeaveFirstPerson => {
                // A flown ship stays where it is.
                let p = self.player_mut(player).expect("checked above");
                p.piloting = false;
                if let Some(id) = p.avatar.take() {
                    self.units.remove(&id);
                }
            }
            GameCommand::AvatarMove { dir } => self.move_avatar(player, dir),
            GameCommand::Pickup { pile } => self.pickup(player, pile),
            GameCommand::Drop { item, amount, dir } => self.drop_item(player, item, amount, dir),
            GameCommand::Hold { item } => self.hold(player, item),
            GameCommand::Fire { dir } => self.fire_held(player, dir),
            GameCommand::Deposit { building, item, amount } => self.store_move(player, building, item, amount, true),
            GameCommand::Withdraw { building, item, amount } => self.store_move(player, building, item, amount, false),
            GameCommand::Board => self.board(player),
            GameCommand::Disembark => self.disembark(player),
            GameCommand::ShipMove { pos } => self.move_ship(player, pos),
            GameCommand::Move { units, to } => {
                let ids = self.owned_units(player, &units);
                let mut stranded = false;
                for (i, id) in ids.iter().enumerate() {
                    let u = &self.units[id];
                    let domain = self.content.unit(u.kind).domain;
                    let (az, dist) = spread(i);
                    let goal = match (domain, to) {
                        (Domain::Ground, Target::Ground { planet, dir }) => {
                            let Some(dir) = vec(dir) else { continue };
                            match u.loc {
                                Loc::Ground { planet: here, .. } if here == planet => {
                                    let r = self.system.planets[planet as usize].radius;
                                    Some(Loc::Ground { planet, dir: geo::offset(dir.normalize(), az, dist / r) })
                                }
                                _ => {
                                    stranded = true;
                                    None
                                }
                            }
                        }
                        (Domain::Ground, Target::Space { .. }) => {
                            stranded = true;
                            None
                        }
                        (Domain::Space, Target::Ground { planet, dir }) => {
                            let (Some(p), Some(dir)) = (self.system.planet(planet), vec(dir)) else { continue };
                            let d = geo::offset(dir.normalize(), az, dist * 1.6 / p.radius);
                            Some(Loc::Space { pos: p.orbit_point(d) })
                        }
                        (Domain::Space, Target::Space { pos }) => {
                            let Some(pos) = Vec3::from_array(pos).is_finite().then(|| Vec3::from_array(pos)) else { continue };
                            let off = Vec3::new(az.cos(), 0.0, az.sin()) * dist * 1.6;
                            Some(Loc::Space { pos: pos + off })
                        }
                    };
                    if let Some(g) = goal {
                        self.units.get_mut(id).expect("owned").order = Order::Move(g);
                    }
                }
                if stranded {
                    self.notice(player, "Ground units cannot leave their planet.");
                }
            }
            GameCommand::Attack { units, target } => {
                let Some(body) = self.body(target) else { return };
                if body.owner == player || !self.targetable_by(target, player) {
                    return;
                }
                for id in self.owned_units(player, &units) {
                    let u = &self.units[&id];
                    let planet = match u.loc {
                        Loc::Ground { planet, .. } => Some(planet),
                        Loc::Space { .. } => None,
                    };
                    if let Some(w) = &self.content.unit(u.kind).weapon
                        && can_hit(w, planet, &body)
                    {
                        self.units.get_mut(&id).expect("owned").order = Order::Attack(target);
                    }
                }
            }
            GameCommand::Stop { units } => {
                for id in self.owned_units(player, &units) {
                    self.units.get_mut(&id).expect("owned").order = Order::Idle;
                }
            }
            GameCommand::Build { builders, kind, planet, dir } => {
                if kind as usize >= self.content.buildings.len() {
                    return;
                }
                let Some(dir) = vec(dir) else { return };
                if self.system.planet(planet).is_none() {
                    return;
                }
                let ids: Vec<EntityId> = self
                    .owned_units(player, &builders)
                    .into_iter()
                    .filter(|id| self.content.unit_builds[self.units[id].kind as usize].contains(&kind))
                    .collect();
                if ids.is_empty() {
                    self.notice(player, "None of the selected units can build that.");
                    return;
                }
                if let Some(r) = self.missing_requirement(player, kind) {
                    let name = self.content.building(r).name.clone();
                    self.notice(player, format!("Requires a finished {name}."));
                    return;
                }
                if let Some(t) = self.missing_building_tech(player, kind) {
                    let name = self.content.tech(t).name.clone();
                    self.notice(player, format!("Requires research: {name}."));
                    return;
                }
                // A colonizer founds the building itself (one ship per order).
                if let Some(ship) = ids.iter().copied().find(|id| self.content.unit(self.units[id].kind).colonizer) {
                    if let Err(e) = self.placement(kind, planet, dir) {
                        self.notice(player, e);
                        return;
                    }
                    self.units.get_mut(&ship).expect("owned").order = Order::Found { kind, planet, dir: dir.normalize() };
                    return;
                }
                let ids: Vec<EntityId> = ids
                    .into_iter()
                    .filter(|id| matches!(self.units[id].loc, Loc::Ground { planet: p, .. } if p == planet))
                    .collect();
                if ids.is_empty() {
                    self.notice(player, "Builders can only build on the planet they stand on.");
                    return;
                }
                if self.content.building(kind).obsolete {
                    return;
                }
                let (dir, deposit) = match self.placement(kind, planet, dir) {
                    Ok(x) => x,
                    Err(e) => {
                        self.notice(player, e);
                        return;
                    }
                };
                if !self.pay(player, planet, self.content.building(kind).cost.amounts.clone()) {
                    return;
                }
                let b = self.spawn_building(player, kind, planet, dir, deposit);
                for id in ids {
                    self.units.get_mut(&id).expect("owned").order = Order::Build(b);
                }
            }
            GameCommand::Assist { builders, building } => {
                let Some(b) = self.buildings.get(&building) else { return };
                if b.owner != player || b.finished() {
                    return;
                }
                let planet = b.planet;
                for id in self.owned_units(player, &builders) {
                    let u = &self.units[&id];
                    if !self.content.unit_builds[u.kind as usize].is_empty()
                        && matches!(u.loc, Loc::Ground { planet: p, .. } if p == planet)
                    {
                        self.units.get_mut(&id).expect("owned").order = Order::Build(building);
                    }
                }
            }
            GameCommand::Train { building, kind } => {
                let Some(b) = self.buildings.get(&building) else { return };
                let planet = b.planet;
                if b.owner != player || !b.finished() || !self.content.building_trains[b.kind as usize].contains(&kind) {
                    return;
                }
                if b.queue.len() >= MAX_QUEUE {
                    self.notice(player, "The queue is full.");
                    return;
                }
                if let Some(t) = self.missing_unit_tech(player, kind) {
                    let name = self.content.tech(t).name.clone();
                    self.notice(player, format!("Requires research: {name}."));
                    return;
                }
                if self.content.unit(kind).obsolete {
                    return;
                }
                if self.pay(player, planet, self.content.unit(kind).price()) {
                    self.buildings.get_mut(&building).expect("exists").queue.push(kind);
                }
            }
            GameCommand::CancelTrain { building } => {
                let Some(b) = self.buildings.get_mut(&building) else { return };
                if b.owner != player {
                    return;
                }
                let planet = b.planet;
                if let Some(k) = b.queue.pop() {
                    if b.queue.is_empty() {
                        b.train_time = 0.0;
                        b.stalled = false;
                    }
                    let cost = self.content.unit(k).price();
                    self.refund(player, planet, cost, 1.0);
                }
            }
            GameCommand::Demolish { building } => {
                let Some(b) = self.buildings.get_mut(&building) else { return };
                if b.owner != player {
                    return;
                }
                b.hp = 0.0;
                let (kind, planet, finished, queue, research) =
                    (b.kind, b.planet, b.finished(), std::mem::take(&mut b.queue), std::mem::take(&mut b.research));
                if !finished {
                    let cost = self.content.building(kind).cost.amounts.clone();
                    self.refund(player, planet, cost, 0.75);
                }
                for k in queue {
                    let cost = self.content.unit(k).price();
                    self.refund(player, planet, cost, 1.0);
                }
                for t in research {
                    let cost = self.content.tech(t).cost.amounts.clone();
                    self.refund(player, planet, cost, 1.0);
                }
            }
            GameCommand::Research { building, tech } => {
                if tech as usize >= self.content.techs.len() {
                    return;
                }
                let Some(b) = self.buildings.get(&building) else { return };
                if b.owner != player || !b.finished() || !self.content.building(b.kind).research {
                    return;
                }
                let planet = b.planet;
                if b.research.len() >= MAX_RESEARCH_QUEUE {
                    self.notice(player, "The research queue is full.");
                    return;
                }
                // Prerequisites must be finished or queued earlier in this same lab.
                let lab_queue = b.research.clone();
                let done = self.player(player).map(|p| p.techs.clone()).unwrap_or_default();
                let everywhere = self.queued_research(player);
                if everywhere.contains(&tech) {
                    self.notice(player, "That is already being researched.");
                    return;
                }
                if let Some(why) = research::blocked(&self.content, tech, &done, &lab_queue) {
                    self.notice(player, why);
                    return;
                }
                if self.pay(player, planet, self.content.tech(tech).cost.amounts.clone()) {
                    self.buildings.get_mut(&building).expect("exists").research.push(tech);
                }
            }
            GameCommand::CancelResearch { building } => {
                let Some(b) = self.buildings.get_mut(&building) else { return };
                if b.owner != player {
                    return;
                }
                let planet = b.planet;
                if let Some(t) = b.research.pop() {
                    if b.research.is_empty() {
                        b.research_time = 0.0;
                    }
                    let cost = self.content.tech(t).cost.amounts.clone();
                    self.refund(player, planet, cost, 1.0);
                }
            }
            GameCommand::Surrender => {
                if let Some(p) = self.player_mut(player) {
                    p.surrendered = true;
                }
            }
        }
    }

    /// Where the walking avatar stands: planet, direction from its centre, world position.
    fn avatar_spot(&self, player: PlayerId) -> Option<(u16, Vec3, Vec3)> {
        let p = self.player(player)?;
        let u = self.units.get(&p.avatar?)?;
        let Loc::Ground { planet, dir } = u.loc else { return None };
        Some((planet, dir, self.system.planets[planet as usize].ground(dir)))
    }

    /// Everything from a pile near the avatar goes into the bag, as much as fits. An empty hand
    /// takes the first thing picked up.
    fn pickup(&mut self, player: PlayerId, id: EntityId) {
        let Some((planet, _, feet)) = self.avatar_spot(player) else { return };
        let Some(pile) = self.piles.get(&id) else { return };
        if pile.planet != planet || self.system.planets[planet as usize].ground(pile.dir).distance(feet) > PICKUP_RANGE {
            self.notice(player, "Too far away.");
            return;
        }
        let content = self.content.clone();
        let mut pile = self.piles.remove(&id).expect("checked above");
        let Some(p) = self.players.iter_mut().find(|p| p.id == player) else { return };
        let mut full = false;
        for (kind, amount) in pile.items.items.iter().collect::<Vec<_>>() {
            // Whole units only once the bag is limited by its mass.
            let take = amount.min(p.bag.room_for(&content.items, kind) / MILLI as u64 * MILLI as u64);
            full |= take < amount;
            if take > 0 && transfer(&content.items, &mut pile.items, &mut p.bag, kind, take).is_ok() && p.hand.is_none() {
                p.hand = Some(kind);
            }
        }
        if !pile.items.items.is_empty() {
            self.piles.insert(id, pile);
        }
        if full {
            self.notice(player, "Your bag is full.");
        }
    }

    /// Throws `amount` out of the bag into a new pile at most `DROP_RANGE` from the avatar.
    fn drop_item(&mut self, player: PlayerId, item: ItemKind, amount: u64, dir: [f32; 3]) {
        let Some((planet, here, _)) = self.avatar_spot(player) else { return };
        let Some(goal) = vec(dir).map(Vec3::normalize) else { return };
        if amount == 0 || item as usize >= self.content.items.len() {
            return;
        }
        if self.piles.len() >= MAX_PILES {
            self.notice(player, "Too many things lie around already.");
            return;
        }
        let (spot, _) = geo::step_towards(here, goal, DROP_RANGE / self.system.planets[planet as usize].radius);
        let content = self.content.clone();
        let Some(p) = self.players.iter_mut().find(|p| p.id == player) else { return };
        let mut pile = Inventory::default();
        if transfer(&content.items, &mut p.bag, &mut pile, item, amount).is_err() {
            return;
        }
        if p.hand == Some(item) && p.bag.items.get(item) == 0 {
            p.hand = None;
        }
        self.spawn_pile(planet, spot, pile);
    }

    /// The weapon in the hand fires along `dir`, a world direction from the eyes: the first
    /// enemy on the line within range takes the hit at once (same damage rules as every weapon).
    fn fire_held(&mut self, player: PlayerId, dir: [f32; 3]) {
        let Some((planet, up, feet)) = self.avatar_spot(player) else { return };
        let Some(aim) = vec(dir).map(Vec3::normalize) else { return };
        let Some(p) = self.player(player) else { return };
        let Some(weapon) = p.hand.and_then(|k| self.content.item(k).weapon) else { return };
        let Some(me) = p.avatar else { return };
        if p.fire_cooldown > 0.0 || p.piloting {
            return;
        }
        let eye = feet + up * EYE_HEIGHT;
        let centre_of = |b: &Body| {
            if b.space {
                b.pos
            } else {
                // The middle of a standing thing, not its feet.
                b.pos + (b.pos - self.system.planets[b.planet as usize].center).normalize_or_zero() * b.radius * 0.7
            }
        };
        let hit = self
            .units
            .keys()
            .chain(self.buildings.keys())
            .filter_map(|id| self.body(*id))
            .filter(|b| b.owner != player && b.targetable_by(player) && can_hit(&weapon, Some(planet), b))
            .filter_map(|b| geo::ray_sphere(eye, aim, centre_of(&b), b.radius).filter(|t| *t <= weapon.range).map(|t| (t, b.id)))
            .min_by(|a, b| a.0.total_cmp(&b.0));
        if let Some(p) = self.player_mut(player) {
            p.fire_cooldown = weapon.cooldown;
        }
        if let Some((_, target)) = hit {
            self.shots.push(Shot { from: me, to: target });
            self.apply_hits(&[Hit { target, damage: weapon.damage, kind: weapon.kind }]);
        }
    }

    /// Holds an item of the bag in the hand (`None` empties the hand).
    fn hold(&mut self, player: PlayerId, item: Option<ItemKind>) {
        if self.avatar_spot(player).is_none() {
            return;
        }
        if let Some(p) = self.player_mut(player)
            && item.is_none_or(|k| p.bag.items.get(k) > 0)
        {
            p.hand = item;
        }
    }

    /// Spawns the player's avatar next to an own core building (command centre / outpost):
    /// on `planet` if there is one, else on the home planet, else at any.
    fn enter_first_person(&mut self, player: PlayerId, planet: u16) {
        let Some(kind) = self.content.avatar_kind() else { return };
        let Some(p) = self.player(player) else { return };
        if p.piloting || p.avatar.is_some_and(|id| self.units.contains_key(&id)) {
            return;
        }
        // A destroyed personal ship is replaced on the landing pad.
        if p.ship.is_none() {
            self.spawn_personal_ship(player);
        }
        let Some(p) = self.player(player) else { return };
        let home = self.system.home_of(p.slot).map(|h| h.id);
        let cores: Vec<&Building> = self.buildings.values().filter(|b| b.owner == player && b.finished() && self.content.building(b.kind).core).collect();
        let base = cores.iter().find(|b| b.planet == planet).or_else(|| cores.iter().find(|b| Some(b.planet) == home)).or(cores.first());
        let Some(base) = base else {
            self.notice(player, "You need a command centre or outpost to step out.");
            return;
        };
        let (bplanet, bdir, bkind) = (base.planet, base.dir, base.kind);
        let r = self.system.planets[bplanet as usize].radius;
        let ring = (self.content.building(bkind).radius + 2.5) / r;
        let dir = geo::offset(bdir, self.tick as f32 * 0.37, ring);
        let id = self.spawn_unit(player, kind, Loc::Ground { planet: bplanet, dir });
        if let Some(p) = self.player_mut(player) {
            p.avatar = Some(id);
        }
    }

    /// Puts a personal ship on the player's landing pad.
    fn spawn_personal_ship(&mut self, player: PlayerId) {
        let Some(kind) = self.content.personal_ship_kind() else { return };
        let Some(slot) = self.player(player).map(|p| p.slot) else { return };
        let Some(pad) = self.system.landing_pad(slot) else { return };
        let pos = self.system.planets[pad.planet as usize].center + pad.dir * (pad.top + PARK_HEIGHT);
        let id = self.spawn_unit(player, kind, Loc::Space { pos });
        if let Some(p) = self.player_mut(player) {
            p.ship = Some(id);
        }
    }

    /// The avatar climbs into the personal ship standing next to it.
    fn board(&mut self, player: PlayerId) {
        let Some(p) = self.player(player) else { return };
        let (Some(avatar), Some(ship)) = (p.avatar, p.ship) else { return };
        let (Some(a), Some(s)) = (self.units.get(&avatar), self.units.get(&ship)) else { return };
        if self.world_pos(a.loc).distance(self.world_pos(s.loc)) > BOARD_RANGE {
            self.notice(player, "Walk up to your ship to board it.");
            return;
        }
        self.units.remove(&avatar);
        let p = self.player_mut(player).expect("exists");
        p.avatar = None;
        p.piloting = true;
    }

    /// The pilot steps out onto the ground under the landed ship.
    fn disembark(&mut self, player: PlayerId) {
        let Some(kind) = self.content.avatar_kind() else { return };
        let Some(p) = self.player(player) else { return };
        let Some(ship) = p.ship.filter(|_| p.piloting) else { return };
        let Some(Loc::Space { pos }) = self.units.get(&ship).map(|u| u.loc) else { return };
        let Some(planet) = self.system.planets.iter().min_by(|a, b| pos.distance(a.center).total_cmp(&pos.distance(b.center))) else { return };
        let dir = (pos - planet.center).normalize_or(Vec3::Y);
        let height = pos.distance(planet.center) - planet.radius - planet.height(dir).max(0.0);
        if height > DISEMBARK_HEIGHT {
            self.notice(player, "Land first.");
            return;
        }
        let planet = planet.id;
        let id = self.spawn_unit(player, kind, Loc::Ground { planet, dir });
        let p = self.player_mut(player).expect("exists");
        p.avatar = Some(id);
        p.piloting = false;
    }

    /// Accepts the client's ship position, limited to what it could have flown.
    fn move_ship(&mut self, player: PlayerId, pos: [f32; 3]) {
        let Some(p) = self.player(player) else { return };
        let Some(id) = p.ship.filter(|_| p.piloting) else { return };
        let goal = Vec3::from_array(pos);
        if !goal.is_finite() {
            return;
        }
        let Some(u) = self.units.get(&id) else { return };
        let Loc::Space { pos: here } = u.loc else { return };
        let max = self.stats_of(player).unit(u.kind).speed * AVATAR_STEP_SECS + 3.0;
        let next = here + (goal - here).clamp_length_max(max);
        if let Some(u) = self.units.get_mut(&id) {
            u.loc = Loc::Space { pos: next };
        }
    }

    /// Accepts the client's avatar position, limited to what it could have walked.
    fn move_avatar(&mut self, player: PlayerId, dir: [f32; 3]) {
        let Some(id) = self.player(player).and_then(|p| p.avatar) else { return };
        let Some(goal) = vec(dir).map(Vec3::normalize) else { return };
        let Some(u) = self.units.get(&id) else { return };
        let speed = self.stats_of(player).unit(u.kind).speed;
        let Loc::Ground { planet, dir: here } = u.loc else { return };
        let r = self.system.planets[planet as usize].radius;
        let (d, _) = geo::step_towards(here, goal, (speed * AVATAR_STEP_SECS + 2.0) / r);
        if let Some(u) = self.units.get_mut(&id) {
            u.loc = Loc::Ground { planet, dir: d };
        }
    }

    fn body(&self, id: EntityId) -> Option<Body> {
        if let Some(u) = self.units.get(&id) {
            let def = self.content.unit(u.kind);
            let (space, planet) = match u.loc {
                Loc::Ground { planet, .. } => (false, planet),
                Loc::Space { .. } => (true, NO_PLANET),
            };
            return Some(Body {
                id,
                owner: u.owner,
                pos: self.world_pos(u.loc),
                space,
                planet,
                radius: def.radius,
                stealth: def.stealth && u.revealed <= 0.0,
                detected: self.detected.get(&id).copied().unwrap_or(0),
            });
        }
        self.buildings.get(&id).map(|b| Body {
            id,
            owner: b.owner,
            pos: self.system.planets[b.planet as usize].ground(b.dir),
            space: false,
            planet: b.planet,
            radius: self.content.building(b.kind).radius,
            stealth: false,
            detected: 0,
        })
    }

    pub fn step(&mut self) {
        self.tick += 1;
        let dt = TICK_DT;
        for p in &mut self.players {
            p.fire_cooldown = (p.fire_cooldown - dt).max(0.0);
        }
        self.economy(dt);
        self.training(dt);
        self.research(dt);
        self.detection();
        let bodies: Vec<Body> = self.units.keys().chain(self.buildings.keys()).filter_map(|id| self.body(*id)).collect();
        let index: HashMap<EntityId, usize> = bodies.iter().enumerate().map(|(i, b)| (b.id, i)).collect();
        let mut hits: Vec<Hit> = Vec::new();
        self.update_units(dt, &bodies, &index, &mut hits);
        self.building_weapons(dt, &bodies, &mut hits);
        self.separate();
        self.apply_hits(&hits);
        self.recover(dt);
        self.cleanup_dead();
        if self.tick.is_multiple_of(10) {
            self.check_victory();
        }
    }

    fn update_population(&mut self) {
        for p in &mut self.players {
            p.pop = 0;
            p.pop_cap = 0;
        }
        for u in self.units.values() {
            let pop = self.content.unit(u.kind).pop;
            if let Some(p) = self.players.iter_mut().find(|p| p.id == u.owner) {
                p.pop += pop;
            }
        }
        for b in self.buildings.values().filter(|b| b.finished()) {
            let pop = self.stats.get(&b.owner).map(|s| s.building(b.kind).pop).unwrap_or(0);
            // Fertile worlds house more people than gas giants (`Biome::traits`).
            let pop = (pop as f32 * self.system.planets[b.planet as usize].biome.traits().pop).round() as u32;
            if let Some(p) = self.players.iter_mut().find(|p| p.id == b.owner) {
                p.pop_cap = (p.pop_cap + pop).min(POP_LIMIT);
            }
        }
    }

    fn economy(&mut self, dt: f32) {
        let n = self.content.items.len();
        let planets = self.system.planets.len();
        // The finished storage buildings of every (player, planet): where income goes.
        let mut stores: BTreeMap<(PlayerId, u16), Vec<EntityId>> = BTreeMap::new();
        for b in self.buildings.values().filter(|b| b.finished() && self.content.building(b.kind).storage.is_some()) {
            stores.entry((b.owner, b.planet)).or_default().push(b.id);
        }
        // Per second: one row of `n` items for every (player, planet).
        let mut rates = vec![0.0f32; self.players.len() * planets * n];
        for b in self.buildings.values().filter(|b| b.finished()) {
            let Some(st) = self.stats.get(&b.owner) else { continue };
            let st = st.building(b.kind);
            let Some(player) = self.players.iter().position(|p| p.id == b.owner) else { continue };
            let row = &mut rates[(player * planets + b.planet as usize) * n..][..n];
            for &(kind, rate) in &st.income {
                row[kind as usize] += rate;
            }
            if let Some(d) = b.deposit {
                let left = self.deposits[d as usize];
                if left > 0.0 {
                    let item = self.system.deposits[d as usize].kind.item();
                    // A full storage stops the extractor: nothing is mined that has no room.
                    let room = stores
                        .get(&(b.owner, b.planet))
                        .map_or(0, |ids| ids.iter().map(|id| self.buildings[id].items.free_for(&self.content.items, item)).fold(0, u64::saturating_add));
                    let mining = self.system.planets[b.planet as usize].biome.traits().mining;
                    let take = (st.rate * mining * dt).min(left).min(room as f32 / MILLI);
                    self.deposits[d as usize] = left - take;
                    self.changed_deposits.insert(d);
                    row[item as usize] += take / dt;
                }
            }
        }
        for (pi, p) in self.players.iter_mut().enumerate() {
            for planet in 0..planets {
                p.income[planet] = Amounts::default();
                let row = &rates[(pi * planets + planet) * n..][..n];
                for (k, rate) in row.iter().enumerate() {
                    let rate = rate * p.bonus;
                    let slot = planet * n + k;
                    let due = rate * dt * MILLI + p.carry[slot];
                    p.carry[slot] = due.fract();
                    if due >= 1.0
                        && let Some(ids) = stores.get(&(p.id, planet as u16))
                    {
                        deposit_into(&mut self.buildings, &self.content.items, ids, k as ItemKind, due as u64, false);
                    }
                    p.income[planet].add(k as ItemKind, milli(rate));
                }
            }
        }
        self.update_population();
    }

    fn training(&mut self, dt: f32) {
        let ids: Vec<EntityId> = self.buildings.values().filter(|b| b.finished() && !b.queue.is_empty()).map(|b| b.id).collect();
        for id in ids {
            let b = &self.buildings[&id];
            let (owner, kind) = (b.owner, b.queue[0]);
            let def = self.content.unit(kind);
            let (pop, time) = (def.pop, def.time);
            let p = self.player(owner).expect("owner exists");
            if p.pop + pop > p.pop_cap {
                let b = self.buildings.get_mut(&id).expect("exists");
                if !b.stalled {
                    b.stalled = true;
                    self.notice(owner, "Not enough housing — build a Habitat Dome.");
                }
                continue;
            }
            let b = self.buildings.get_mut(&id).expect("exists");
            b.stalled = false;
            b.train_time += dt;
            if b.train_time < time {
                continue;
            }
            b.train_time = 0.0;
            b.queue.remove(0);
            let (planet, dir, bkind) = (b.planet, b.dir, b.kind);
            let p = &self.system.planets[planet as usize];
            let around = id as f32 * 2.4 + self.tick as f32 * 0.37;
            let loc = match self.content.unit(kind).domain {
                Domain::Ground => {
                    let r = self.content.building(bkind).radius + 2.5;
                    Loc::Ground { planet, dir: geo::offset(dir, around, r / p.radius) }
                }
                Domain::Space => Loc::Space { pos: p.orbit_point(geo::offset(dir, around, 4.0 / p.radius)) },
            };
            self.spawn_unit(owner, kind, loc);
            if let Some(pl) = self.player_mut(owner) {
                pl.pop += pop;
            }
            let name = self.content.unit(kind).name.clone();
            self.notice(owner, format!("{name} ready."));
        }
    }

    fn update_units(&mut self, dt: f32, bodies: &[Body], index: &HashMap<EntityId, usize>, hits: &mut Vec<Hit>) {
        let splash = self.content.combat.splash_damage;
        let reveal = self.content.combat.reveal_time;
        let ids: Vec<EntityId> = self.units.keys().copied().collect();
        let mut founded: Vec<(EntityId, PlayerId, BuildingKind, u16, Vec3)> = Vec::new();
        let mut progress: Vec<(EntityId, f32)> = Vec::new();
        for id in ids {
            let u = self.units[&id].clone();
            let def = self.content.unit(u.kind);
            let stats = self.stats_of(u.owner);
            let st = stats.unit(u.kind);
            let weapon = st.weapon;
            let here_planet = match u.loc {
                Loc::Ground { planet, .. } => Some(planet),
                Loc::Space { .. } => None,
            };
            let terrain = here_planet.map_or(1.0, |p| self.system.planets[p as usize].biome.traits().speed);
            let speed = st.speed * terrain * dt;
            let my_pos = self.world_pos(u.loc);
            let mut loc = u.loc;
            let mut order = u.order.clone();
            let mut cooldown = (u.cooldown - dt).max(0.0);
            let mut revealed = u.revealed;
            let mut fire_at: Option<Body> = None;

            match &u.order {
                // Cloaked units hold fire unless ordered to attack (firing reveals them).
                Order::Idle if !def.stealth => {
                    if let Some(w) = &weapon {
                        fire_at = nearest_enemy(bodies, u.owner, my_pos, w, here_planet);
                    }
                }
                Order::Idle => {}
                Order::Move(goal) => {
                    if self.move_towards(&mut loc, *goal, speed, 0.0) {
                        order = Order::Idle;
                    }
                }
                Order::Attack(t) => match (index.get(t).map(|i| bodies[*i]), &weapon) {
                    (Some(target), Some(w)) if can_hit(w, here_planet, &target) && target.targetable_by(u.owner) => {
                        if my_pos.distance(target.pos) <= w.range + target.radius {
                            fire_at = Some(target);
                        } else {
                            let goal = match (here_planet, target.space) {
                                (Some(_), false) => {
                                    let p = &self.system.planets[target.planet as usize];
                                    Some(Loc::Ground { planet: target.planet, dir: (target.pos - p.center).normalize() })
                                }
                                // Ground units cannot chase ships.
                                (Some(_), true) => None,
                                (None, true) => Some(Loc::Space { pos: target.pos }),
                                (None, false) => {
                                    let p = &self.system.planets[target.planet as usize];
                                    Some(Loc::Space { pos: p.orbit_point((target.pos - p.center).normalize()) })
                                }
                            };
                            match goal {
                                Some(g) => {
                                    self.move_towards(&mut loc, g, speed, w.range * 0.7);
                                }
                                None => order = Order::Idle,
                            }
                        }
                    }
                    _ => order = Order::Idle,
                },
                Order::Build(bid) => match self.buildings.get(bid) {
                    Some(b) if !b.finished() && b.owner == u.owner && here_planet == Some(b.planet) => {
                        let reach = self.content.building(b.kind).radius + def.radius + 1.5;
                        let goal = Loc::Ground { planet: b.planet, dir: b.dir };
                        if self.move_towards(&mut loc, goal, speed, reach) {
                            let build = self.system.planets[b.planet as usize].biome.traits().build;
                            progress.push((*bid, dt * build / self.content.building(b.kind).time));
                        }
                    }
                    _ => order = Order::Idle,
                },
                Order::Found { kind, planet, dir } => {
                    let p = &self.system.planets[*planet as usize];
                    if self.move_towards(&mut loc, Loc::Space { pos: p.orbit_point(*dir) }, speed, 1.0) {
                        founded.push((id, u.owner, *kind, *planet, *dir));
                        order = Order::Idle;
                    }
                }
            }

            if let (Some(target), Some(w)) = (fire_at, &weapon)
                && cooldown <= 0.0
            {
                fire(&mut self.shots, hits, splash, id, u.owner, &target, w, bodies);
                cooldown = w.cooldown;
                if def.stealth {
                    revealed = reveal;
                }
            }
            let u = self.units.get_mut(&id).expect("exists");
            u.loc = loc;
            u.order = order;
            u.cooldown = cooldown;
            u.revealed = revealed;
        }
        for (bid, amount) in progress {
            if let Some(b) = self.buildings.get_mut(&bid) {
                let max = self.stats.get(&b.owner).map(|s| s.building(b.kind).hp).unwrap_or(1.0);
                let before = b.progress;
                b.progress = (b.progress + amount).min(1.0);
                b.hp = (b.hp + max * 0.9 * (b.progress - before)).min(max);
                if before < 1.0 && b.finished() {
                    let (owner, name) = (b.owner, self.content.building(b.kind).name.clone());
                    self.notice(owner, format!("{name} complete."));
                }
            }
        }
        for (ship, owner, kind, planet, dir) in founded {
            match self.placement(kind, planet, dir) {
                Ok((dir, deposit)) => {
                    let id = self.spawn_building(owner, kind, planet, dir, deposit);
                    let st = self.stats_of(owner).building(kind).clone();
                    // The ship's starter cargo becomes the new planet's first stock.
                    let cargo = self.units.get(&ship).map(|u| self.content.unit(u.kind).cargo.amounts.clone()).unwrap_or_default();
                    let b = self.buildings.get_mut(&id).expect("just spawned");
                    b.progress = 1.0;
                    b.hp = st.hp;
                    b.shield = st.shield;
                    for (item, amount) in cargo.iter() {
                        b.items.deposit(&self.content.items, item, amount);
                    }
                    self.units.remove(&ship);
                    let (name, pname) = (self.content.building(kind).name.clone(), self.system.planets[planet as usize].name.clone());
                    self.notice(owner, format!("{name} founded on {pname}."));
                }
                Err(e) => self.notice(owner, format!("Cannot land: {e}")),
            }
        }
    }

    /// Moves `loc` towards `goal` by `step` metres, stopping `stop` metres short.
    /// Returns true when arrived.
    fn move_towards(&self, loc: &mut Loc, goal: Loc, step: f32, stop: f32) -> bool {
        match (*loc, goal) {
            (Loc::Ground { planet, dir }, Loc::Ground { planet: gp, dir: gdir }) if planet == gp => {
                let r = self.system.planets[planet as usize].radius;
                let remaining = geo::angle_between(dir, gdir) * r - stop;
                if remaining <= 0.0 {
                    return true;
                }
                let (d, done) = geo::step_towards(dir, gdir, step.min(remaining) / r);
                *loc = Loc::Ground { planet, dir: d };
                done || remaining <= step
            }
            (Loc::Space { pos }, Loc::Space { pos: gpos }) => {
                let to = gpos - pos;
                let remaining = to.length() - stop;
                if remaining <= 0.0 {
                    return true;
                }
                let mut next = pos + to.normalize() * step.min(remaining);
                // Slide around planets and the sun instead of flying through them.
                for p in &self.system.planets {
                    let keep = p.radius + p.relief + ORBIT_ALTITUDE * 0.6;
                    let off = next - p.center;
                    if off.length() < keep {
                        next = p.center + off.normalize_or(Vec3::Y) * keep;
                    }
                }
                let keep = SUN_RADIUS + 25.0;
                if next.length() < keep {
                    next = next.normalize_or(Vec3::Y) * keep;
                }
                *loc = Loc::Space { pos: next };
                remaining <= step
            }
            _ => true,
        }
    }

    fn building_weapons(&mut self, dt: f32, bodies: &[Body], hits: &mut Vec<Hit>) {
        let system = self.system.clone();
        let splash = self.content.combat.splash_damage;
        for b in self.buildings.values_mut() {
            let Some(st) = self.stats.get(&b.owner) else { continue };
            let Some(w) = st.building(b.kind).weapon else { continue };
            b.cooldown = (b.cooldown - dt).max(0.0);
            if !b.finished() || b.cooldown > 0.0 {
                continue;
            }
            let pos = system.planets[b.planet as usize].ground(b.dir);
            if let Some(t) = nearest_enemy(bodies, b.owner, pos, &w, Some(b.planet)) {
                fire(&mut self.shots, hits, splash, b.id, b.owner, &t, &w, bodies);
                b.cooldown = w.cooldown;
            }
        }
    }

    /// Shields first, then the hull (see `CombatRules::hit`).
    fn apply_hits(&mut self, hits: &[Hit]) {
        let content = self.content.clone();
        for h in hits {
            if let Some(u) = self.units.get_mut(&h.target) {
                let def = content.unit(u.kind);
                let armor = self.stats.get(&u.owner).map(|s| s.unit(u.kind).armor).unwrap_or(def.armor);
                u.hp -= content.combat.hit(h.damage, h.kind, def.armor_class, armor, &mut u.shield);
                u.since_hit = 0.0;
            } else if let Some(b) = self.buildings.get_mut(&h.target) {
                let def = content.building(b.kind);
                let armor = self.stats.get(&b.owner).map(|s| s.building(b.kind).armor).unwrap_or(def.armor);
                b.hp -= content.combat.hit(h.damage, h.kind, def.armor_class, armor, &mut b.shield);
                b.since_hit = 0.0;
            }
        }
    }

    /// The strongest shield / repair aura reaching each own unit and building.
    fn auras(&self) -> HashMap<EntityId, AuraEffect> {
        let mut sources: Vec<(PlayerId, Option<u16>, Vec3, Aura)> = Vec::new();
        for u in self.units.values() {
            if let Some(a) = self.stats.get(&u.owner).and_then(|s| s.unit(u.kind).aura) {
                let planet = match u.loc {
                    Loc::Ground { planet, .. } => Some(planet),
                    Loc::Space { .. } => None,
                };
                sources.push((u.owner, planet, self.world_pos(u.loc), a));
            }
        }
        for b in self.buildings.values().filter(|b| b.finished()) {
            if let Some(a) = self.stats.get(&b.owner).and_then(|s| s.building(b.kind).aura) {
                sources.push((b.owner, Some(b.planet), self.system.planets[b.planet as usize].ground(b.dir), a));
            }
        }
        let mut out: HashMap<EntityId, AuraEffect> = HashMap::new();
        if sources.is_empty() {
            return out;
        }
        let mut apply = |id: EntityId, owner: PlayerId, planet: Option<u16>, pos: Vec3, radius: f32| {
            for (o, p, at, a) in &sources {
                if *o == owner && *p == planet && at.distance(pos) <= a.radius + radius {
                    let e = out.entry(id).or_default();
                    e.shield = e.shield.max(a.shield);
                    e.shield_regen = e.shield_regen.max(a.shield_regen);
                    e.repair = e.repair.max(a.repair);
                }
            }
        };
        for u in self.units.values() {
            let planet = match u.loc {
                Loc::Ground { planet, .. } => Some(planet),
                Loc::Space { .. } => None,
            };
            apply(u.id, u.owner, planet, self.world_pos(u.loc), self.content.unit(u.kind).radius);
        }
        for b in self.buildings.values() {
            let pos = self.system.planets[b.planet as usize].ground(b.dir);
            apply(b.id, b.owner, Some(b.planet), pos, self.content.building(b.kind).radius);
        }
        out
    }

    /// Shield recharge, self-repair, auras and stealth timers.
    fn recover(&mut self, dt: f32) {
        let auras = self.auras();
        let delay = self.content.combat.shield_delay;
        for u in self.units.values_mut() {
            let Some(st) = self.stats.get(&u.owner) else { continue };
            let st = st.unit(u.kind);
            let a = auras.get(&u.id).copied().unwrap_or_default();
            u.since_hit += dt;
            u.revealed = (u.revealed - dt).max(0.0);
            if u.since_hit >= delay {
                u.shield += st.shield_regen.max(a.shield_regen) * dt;
            }
            u.shield = u.shield.min(st.shield + a.shield);
            let heal = st.regen + a.repair;
            if heal > 0.0 && u.hp > 0.0 {
                u.hp = (u.hp + heal * dt).min(st.hp);
            }
        }
        for b in self.buildings.values_mut() {
            let Some(st) = self.stats.get(&b.owner) else { continue };
            let st = st.building(b.kind);
            let a = auras.get(&b.id).copied().unwrap_or_default();
            b.since_hit += dt;
            if !b.finished() {
                continue;
            }
            if b.since_hit >= delay {
                b.shield += st.shield_regen.max(a.shield_regen) * dt;
            }
            b.shield = b.shield.min(st.shield + a.shield);
            let heal = st.regen + a.repair;
            if heal > 0.0 && b.hp > 0.0 {
                b.hp = (b.hp + heal * dt).min(st.hp);
            }
        }
    }

    /// Which players can target each stealthed unit (detectors in range).
    fn detection(&mut self) {
        self.detected.clear();
        let stealthy: Vec<(EntityId, PlayerId, Vec3)> = self
            .units
            .values()
            .filter(|u| self.content.unit(u.kind).stealth)
            .map(|u| (u.id, u.owner, self.world_pos(u.loc)))
            .collect();
        if stealthy.is_empty() {
            return;
        }
        let detectors: Vec<(PlayerId, Vec3, f32)> = self
            .units
            .keys()
            .chain(self.buildings.keys())
            .filter_map(|id| self.sensors_of(*id))
            .filter(|(_, _, s)| s.detect > 0.0)
            .map(|(owner, pos, s)| (owner, pos, s.detect))
            .collect();
        for (id, owner, pos) in stealthy {
            let mask = detectors.iter().filter(|(p, at, r)| *p != owner && at.distance(pos) <= *r).fold(0, |m, (p, _, _)| m | bit(*p));
            if mask != 0 {
                self.detected.insert(id, mask);
            }
        }
    }

    fn research(&mut self, dt: f32) {
        let mut finished: Vec<(PlayerId, TechKind)> = Vec::new();
        for b in self.buildings.values_mut().filter(|b| b.finished() && !b.research.is_empty()) {
            let tech = b.research[0];
            b.research_time += dt;
            if b.research_time >= self.content.tech(tech).time {
                b.research_time = 0.0;
                b.research.remove(0);
                finished.push((b.owner, tech));
            }
        }
        for (owner, tech) in finished {
            self.complete_research(owner, tech);
        }
    }

    /// Marks a tech as researched and applies its effects (hit point upgrades also heal by the
    /// difference).
    pub fn complete_research(&mut self, player: PlayerId, tech: TechKind) {
        let Some(p) = self.player_mut(player) else { return };
        if p.techs.get(tech as usize).is_none_or(|d| *d) {
            return;
        }
        p.techs[tech as usize] = true;
        let done = p.done_techs();
        let old = self.stats_of(player);
        let new = Arc::new(Stats::new(&self.content, &done));
        for u in self.units.values_mut().filter(|u| u.owner == player) {
            let gain = new.unit(u.kind).hp - old.unit(u.kind).hp;
            if gain > 0.0 {
                u.hp += gain;
            }
        }
        for b in self.buildings.values_mut().filter(|b| b.owner == player) {
            let gain = new.building(b.kind).hp - old.building(b.kind).hp;
            if gain > 0.0 {
                b.hp += gain * (0.1 + 0.9 * b.progress.min(1.0));
            }
        }
        self.stats.insert(player, new);
        self.update_population();
        let name = self.content.tech(tech).name.clone();
        self.notice(player, format!("Research complete: {name}."));
    }

    /// Pushes overlapping ground units apart along the surface, and ships apart in space.
    fn separate(&mut self) {
        // Avatars are placed by their client and are not pushed around.
        let list: Vec<(EntityId, Loc, f32)> = self
            .units
            .values()
            .filter(|u| !self.content.unit(u.kind).piloted())
            .map(|u| (u.id, u.loc, self.content.unit(u.kind).radius))
            .collect();
        let mut push: HashMap<EntityId, Vec3> = HashMap::new();
        for i in 0..list.len() {
            for j in (i + 1)..list.len() {
                let (a, b) = (&list[i], &list[j]);
                match (a.1, b.1) {
                    (Loc::Ground { planet: pa, dir: da }, Loc::Ground { planet: pb, dir: db }) if pa == pb => {
                        let r = self.system.planets[pa as usize].radius;
                        let d = (db - da) * r;
                        let min = a.2 + b.2;
                        let len = d.length();
                        if len < min {
                            let n = if len > 1e-4 { d / len } else { geo::any_perpendicular(da) };
                            let f = n * (min - len) * 0.25 / r;
                            *push.entry(a.0).or_default() -= f;
                            *push.entry(b.0).or_default() += f;
                        }
                    }
                    (Loc::Space { pos: pa }, Loc::Space { pos: pb }) => {
                        let d = pb - pa;
                        let min = a.2 + b.2 + 1.0;
                        let len = d.length();
                        if len < min {
                            let n = if len > 1e-4 { d / len } else { Vec3::X };
                            let f = n * (min - len) * 0.25;
                            *push.entry(a.0).or_default() -= f;
                            *push.entry(b.0).or_default() += f;
                        }
                    }
                    _ => {}
                }
            }
        }
        for (id, p) in push {
            if let Some(u) = self.units.get_mut(&id) {
                u.loc = match u.loc {
                    Loc::Ground { planet, dir } => Loc::Ground { planet, dir: (dir + p).normalize() },
                    Loc::Space { pos } => Loc::Space { pos: pos + p },
                };
            }
        }
    }

    fn cleanup_dead(&mut self) {
        self.units.retain(|_, u| u.hp > 0.0);
        // A dead avatar sends its player back to command mode.
        let fallen: Vec<PlayerId> = self
            .players
            .iter()
            .filter(|p| p.avatar.is_some_and(|id| !self.units.contains_key(&id)))
            .map(|p| p.id)
            .collect();
        for id in fallen {
            if let Some(p) = self.player_mut(id) {
                p.avatar = None;
            }
            self.notice(id, "You were killed — back in command.");
        }
        // A destroyed personal ship takes its pilot with it; a new one waits on the pad later.
        let wrecked: Vec<(PlayerId, bool)> = self
            .players
            .iter()
            .filter(|p| p.ship.is_some_and(|id| !self.units.contains_key(&id)))
            .map(|p| (p.id, p.piloting))
            .collect();
        for (id, piloting) in wrecked {
            if let Some(p) = self.player_mut(id) {
                p.ship = None;
                p.piloting = false;
            }
            self.notice(id, if piloting { "Your ship was shot down — back in command." } else { "Your ship was destroyed." });
        }
        let dead: Vec<Building> = self.buildings.values().filter(|b| b.hp <= 0.0).cloned().collect();
        self.buildings.retain(|_, b| b.hp > 0.0);
        for b in dead {
            let name = self.content.building(b.kind).name.clone();
            self.notice(b.owner, format!("{name} destroyed."));
            // What was inside lies on the ground, half of it.
            let mut rest = Inventory::default();
            for (kind, amount) in b.items.items.iter() {
                rest.items.add(kind, amount / 2);
            }
            if !rest.items.is_empty() {
                // Next to the wreck, not inside it, so the avatar can walk up to the pile.
                let reach = (self.content.building(b.kind).radius + 2.0) / self.system.planets[b.planet as usize].radius;
                self.spawn_pile(b.planet, geo::offset(b.dir, 0.0, reach), rest);
            }
        }
    }

    fn check_victory(&mut self) {
        if self.winner.is_some() {
            return;
        }
        for i in 0..self.players.len() {
            let id = self.players[i].id;
            if self.players[i].defeated {
                continue;
            }
            let has_core = self.buildings.values().any(|b| b.owner == id && self.content.building(b.kind).core);
            let has_colonizer = self.units.values().any(|u| u.owner == id && self.content.unit(u.kind).colonizer);
            if self.players[i].surrendered || (!has_core && !has_colonizer) {
                self.players[i].defeated = true;
                self.players[i].avatar = None;
                self.players[i].ship = None;
                self.players[i].piloting = false;
                self.units.retain(|_, u| u.owner != id);
                self.buildings.retain(|_, b| b.owner != id);
            }
        }
        let alive: Vec<PlayerId> = self.players.iter().filter(|p| !p.defeated).map(|p| p.id).collect();
        if self.players.len() >= 2 && alive.len() <= 1 {
            self.winner = Some(alive.first().copied());
        } else if alive.is_empty() {
            self.winner = Some(None);
        }
    }

    /// Development helper (`CC_SHOWCASE` on the server): finishes research (all of it, or only
    /// tier 1) and places one finished building of every kind and one of every unit around the
    /// player's start, for screenshots and trying things out.
    pub fn dev_showcase(&mut self, player: PlayerId, all_research: bool) {
        let Some(slot) = self.player(player).map(|p| p.slot) else { return };
        let Some(home) = self.system.home_of(slot) else { return };
        let (planet, start, radius) = (home.id, home.start_dir, home.radius);
        let mut techs: Vec<TechKind> = (0..self.content.techs.len() as TechKind).filter(|t| all_research || self.content.tech(*t).tier == 1).collect();
        techs.sort_by_key(|t| self.content.tech(*t).tier);
        for t in techs {
            self.complete_research(player, t);
        }
        let kinds: Vec<BuildingKind> = (0..self.content.buildings.len() as BuildingKind)
            .filter(|k| {
                let d = self.content.building(*k);
                !d.core && !d.extracts && d.id != "habitat"
            })
            .collect();
        let mut i = 0;
        for kind in kinds {
            let site = (i..i + 600).map(|j| (j, geo::offset(start, j as f32 * 0.61, (14.0 + j as f32 * 0.09) / radius))).find(|(_, d)| self.placement(kind, planet, *d).is_ok());
            let Some((j, dir)) = site else { continue };
            i = j + 1;
            let id = self.spawn_building(player, kind, planet, dir, None);
            let st = self.stats_of(player).building(kind).clone();
            let b = self.buildings.get_mut(&id).expect("just spawned");
            b.progress = 1.0;
            b.hp = st.hp;
            b.shield = st.shield;
        }
        let units: Vec<UnitKind> = (0..self.content.units.len() as UnitKind).filter(|k| !self.content.unit(*k).piloted()).collect();
        for (n, kind) in units.into_iter().enumerate() {
            let az = n as f32 * 0.45 + 2.0;
            let loc = match self.content.unit(kind).domain {
                Domain::Ground => Loc::Ground { planet, dir: geo::offset(start, az, 11.0 / radius) },
                Domain::Space => Loc::Space { pos: self.system.planets[planet as usize].orbit_point(geo::offset(start, az, 22.0 / radius)) },
            };
            self.spawn_unit(player, kind, loc);
        }
        self.update_population();
    }

    /// Development helper (`CC_SHOWCASE=battle` on the server): drops one of every unit of
    /// `attacker` next to the start base of `defender`'s home planet, so a battle starts at once
    /// (for screenshots of combat).
    pub fn dev_raid(&mut self, attacker: PlayerId, defender: PlayerId) {
        let Some(slot) = self.player(defender).map(|p| p.slot) else { return };
        let Some(home) = self.system.home_of(slot) else { return };
        let (planet, start, radius) = (home.id, home.start_dir, home.radius);
        let units: Vec<UnitKind> = (0..self.content.units.len() as UnitKind)
            .filter(|k| !self.content.unit(*k).piloted() && self.content.unit(*k).weapon.is_some())
            .collect();
        for (n, kind) in units.into_iter().enumerate() {
            let az = n as f32 * 0.21 - 0.6;
            let loc = match self.content.unit(kind).domain {
                Domain::Ground => Loc::Ground { planet, dir: geo::offset(start, az, (30.0 + (n % 3) as f32 * 3.0) / radius) },
                Domain::Space => Loc::Space { pos: self.system.planets[planet as usize].orbit_point(geo::offset(start, az, 34.0 / radius)) },
            };
            self.spawn_unit(attacker, kind, loc);
        }
        self.update_population();
    }

    /// Removes a player who left (counts as surrender).
    pub fn remove_player(&mut self, id: PlayerId) {
        if let Some(p) = self.player_mut(id) {
            p.surrendered = true;
        }
        self.check_victory();
    }

    /// The state for the clients; drains the shots and changed deposits since the last call.
    pub fn snapshot(&mut self) -> Snapshot {
        let units = self
            .units
            .values()
            .map(|u| {
                let (planet, pos) = match u.loc {
                    Loc::Ground { planet, dir } => (planet, arr(dir)),
                    Loc::Space { pos } => (NO_PLANET, arr(pos)),
                };
                let activity = match u.order {
                    Order::Idle => Activity::Idle,
                    Order::Move(_) | Order::Found { .. } => Activity::Moving,
                    Order::Attack(_) => Activity::Attacking,
                    Order::Build(_) => Activity::Building,
                };
                UnitSnap { id: u.id, owner: u.owner, kind: u.kind, planet, pos, hp: u.hp, shield: u.shield, activity }
            })
            .collect();
        let buildings = self
            .buildings
            .values()
            .map(|b| BuildingSnap {
                id: b.id,
                owner: b.owner,
                kind: b.kind,
                planet: b.planet,
                dir: arr(b.dir),
                hp: b.hp,
                progress: b.progress,
                queue: b.queue.clone(),
                train_progress: b.queue.first().map(|k| b.train_time / self.content.unit(*k).time).unwrap_or(0.0),
                shield: b.shield,
                research: b.research.clone(),
                research_progress: b.research.first().map(|t| b.research_time / self.content.tech(*t).time).unwrap_or(0.0),
                items: b.items.items.clone(),
            })
            .collect();
        let players = self
            .players
            .iter()
            .map(|p| PlayerSnap {
                id: p.id,
                income: p.income.iter().enumerate().filter(|(_, a)| !a.is_empty()).map(|(i, a)| (i as u16, a.clone())).collect(),
                pop: p.pop,
                pop_cap: p.pop_cap,
                defeated: p.defeated,
                techs: p.done_techs(),
                avatar: p.avatar,
                ship: p.ship,
                piloting: p.piloting,
                bag: p.bag.clone(),
                hand: p.hand,
            })
            .collect();
        let piles = self.piles.values().map(|p| PileSnap { id: p.id, planet: p.planet, dir: arr(p.dir), items: p.items.items.clone() }).collect();
        let deposits = std::mem::take(&mut self.changed_deposits).into_iter().map(|d| (d, self.deposits[d as usize])).collect();
        Snapshot { tick: self.tick, players, units, buildings, deposits, shots: std::mem::take(&mut self.shots), piles }
    }
}

/// Records a shot: the hit on the target plus splash hits on other enemies around it.
#[allow(clippy::too_many_arguments)]
fn fire(shots: &mut Vec<Shot>, hits: &mut Vec<Hit>, splash_frac: f32, from: EntityId, owner: PlayerId, target: &Body, w: &Weapon, bodies: &[Body]) {
    hits.push(Hit { target: target.id, damage: w.damage, kind: w.kind });
    if w.splash > 0.0 {
        let damage = w.damage * splash_frac;
        for b in bodies
            .iter()
            .filter(|b| b.id != target.id && b.owner != owner && b.space == target.space && b.pos.distance(target.pos) - b.radius <= w.splash)
        {
            hits.push(Hit { target: b.id, damage, kind: w.kind });
        }
    }
    shots.push(Shot { from, to: target.id });
}

fn nearest_enemy(bodies: &[Body], owner: PlayerId, pos: Vec3, w: &Weapon, planet: Option<u16>) -> Option<Body> {
    bodies
        .iter()
        .filter(|b| b.owner != owner && b.targetable_by(owner) && can_hit(w, planet, b))
        .map(|b| (b.pos.distance(pos) - b.radius, b))
        .filter(|(d, _)| *d <= w.range)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, b)| *b)
}
