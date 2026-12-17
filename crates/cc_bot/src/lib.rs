//! # cc_bot — computer opponents
//!
//! A bot plays through the same [`GameCommand`]s as a human, validated by the same
//! [`Sim::command`]. It runs on the server next to the simulation and decides a few times per
//! second (the difficulty sets how often and how well, see [`Profile`]):
//!
//! * **economy** (`economy.rs`): drones per planet, extractors on every free deposit of every
//!   planet it holds (the resource it lacks most first), housing ahead of need, production,
//!   research and defence buildings from its style's plan (`plan.rs`), colony ships for neutral
//!   planets, research in every lab, and an army mix that answers what the enemies field;
//! * **military** (`military.rs`): ground armies defend every planet it holds and clear
//!   enemy bases on the same planet; the fleet defends, picks the softest valuable enemy planet,
//!   gathers, attacks with focus fire and retreats when losing; **invasions** found an outpost
//!   on an enemy planet (as far from the enemy base as possible) and grow a factory and a
//!   ground army there, because ground units cannot leave their planet.
//!
//! Everything numeric (costs, damage, ranges, research effects) is read from the game data and
//! the player's effective [`Stats`], so new or rebalanced content works without changes here.
//! Ids in the plans are skipped when they do not exist.

mod economy;
mod military;
mod plan;
mod profile;

use std::collections::BTreeMap;
use std::sync::Arc;

use cc_core::content::{BuildingKind, Domain, UnitKind, Weapon};
use cc_core::research::{Stats, TechKind};
use cc_core::rng::Rng;
use cc_core::settings::{BotConfig, BotStyle};
use cc_core::{Amounts, PlayerId, Vec3, geo};
use cc_protocol::{EntityId, GameCommand, NO_PLANET};
use cc_sim::{Loc, Order, Sim};

pub use plan::Role;
pub use profile::Profile;

use plan::{Plan, Rule, plan};

/// Picks the concrete style of a bot whose style is [`BotStyle::Random`] (deterministic per
/// match seed and player).
pub fn resolve(config: BotConfig, seed: u64, player: PlayerId) -> BotConfig {
    if config.style != BotStyle::Random {
        return config;
    }
    let mut rng = Rng::new(seed ^ 0xB07 ^ ((player as u64 + 1) * 0x9E37_79B9));
    let style = BotStyle::CONCRETE[rng.range_u32(0, BotStyle::CONCRETE.len() as u32) as usize];
    BotConfig { style, ..config }
}

/// Resources the bot can still spend during this decision. Every planet has its own stock, and
/// a purchase is paid on the planet where it happens.
pub(crate) struct Wallet {
    /// Units per item, per planet.
    cash: Vec<Vec<f32>>,
    held: Vec<Vec<f32>>,
    holds: u32,
}

impl Wallet {
    fn new(cash: Vec<Vec<f32>>) -> Wallet {
        Wallet { held: cash.iter().map(|c| vec![0.0; c.len()]).collect(), cash, holds: 0 }
    }

    /// Only the resources the purchase needs count: holding back gas must not block a drone.
    pub(crate) fn can(&self, planet: u16, cost: &Amounts) -> bool {
        let (cash, held) = (&self.cash[planet as usize], &self.held[planet as usize]);
        cost.iter().all(|(k, _)| cash[k as usize] - held[k as usize] + 1e-3 >= cost.units(k))
    }

    pub(crate) fn pay(&mut self, planet: u16, cost: &Amounts) {
        for (k, _) in cost.iter() {
            self.cash[planet as usize][k as usize] -= cost.units(k);
        }
    }

    /// Keeps these resources back for something more important (at most `max` holds).
    pub(crate) fn hold(&mut self, planet: u16, cost: &Amounts, max: u32) {
        if self.holds < max {
            self.holds += 1;
            for (k, _) in cost.iter() {
                self.held[planet as usize][k as usize] += cost.units(k);
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum UnitRole {
    Builder,
    Colonizer,
    Ground,
    Ship,
    Other,
}

/// One own unit as seen in this decision.
#[derive(Clone, Debug)]
pub(crate) struct Mine {
    pub id: EntityId,
    pub kind: UnitKind,
    pub pos: Vec3,
    /// Planet of a ground unit.
    pub planet: Option<u16>,
    pub order: Order,
    pub role: UnitRole,
    pub pop: u32,
    pub weapon: Option<Weapon>,
    /// Fighting value against ground targets / ships (see [`value`]).
    pub vs_ground: f32,
    pub vs_space: f32,
}

#[derive(Clone, Debug)]
pub(crate) struct MyBuilding {
    pub id: EntityId,
    pub kind: BuildingKind,
    pub planet: u16,
    pub dir: Vec3,
    pub pos: Vec3,
    pub finished: bool,
    pub queue: Vec<UnitKind>,
    pub research: usize,
    pub vs_ground: f32,
    pub vs_space: f32,
}

/// An enemy unit or building.
#[derive(Clone, Debug)]
pub(crate) struct Foe {
    pub id: EntityId,
    pub owner: PlayerId,
    pub unit: Option<UnitKind>,
    pub building: Option<BuildingKind>,
    /// Planet of a ground unit or building, `NO_PLANET` for ships.
    pub planet: u16,
    pub pos: Vec3,
    pub space: bool,
    pub vs_ground: f32,
    pub vs_space: f32,
    /// Hit points + shield.
    pub ehp: f32,
    pub hp_frac: f32,
    pub pop: u32,
    pub targetable: bool,
    pub core: bool,
    pub stealth: bool,
    /// Value as a target (production and defences before housing).
    pub worth: f32,
    /// Resources it cost.
    pub cost: f32,
    pub shield: f32,
    pub heavy: bool,
}

/// A planet where the bot has a core building (command center or outpost).
#[derive(Clone, Debug)]
pub(crate) struct Base {
    pub planet: u16,
    pub role: Role,
    pub dir: Vec3,
}

/// One decision's view of the match.
pub(crate) struct View {
    pub time: f32,
    /// Units per item, per planet (index = planet).
    pub stock: Vec<Vec<f32>>,
    /// Units per second per item, all planets together.
    pub income: Vec<f32>,
    pub pop: u32,
    pub pop_cap: u32,
    /// Population of everything queued in own buildings.
    pub queued_pop: u32,
    pub stats: Arc<Stats>,
    pub done: Vec<bool>,
    pub bases: Vec<Base>,
    pub units: Vec<Mine>,
    pub buildings: Vec<MyBuilding>,
    pub foes: Vec<Foe>,
    pub enemies: Vec<PlayerId>,
}

impl View {
    pub(crate) fn main_base(&self) -> Option<&Base> {
        self.bases.iter().find(|b| b.role == Role::Home).or_else(|| self.bases.first())
    }

    pub(crate) fn base_on(&self, planet: u16) -> Option<&Base> {
        self.bases.iter().find(|b| b.planet == planet)
    }

    pub(crate) fn income_total(&self) -> f32 {
        self.income.iter().sum()
    }

    /// Idle builders on a planet.
    pub(crate) fn idle_builders(&self, planet: u16) -> impl Iterator<Item = &Mine> {
        self.units.iter().filter(move |u| u.role == UnitRole::Builder && u.planet == Some(planet) && u.order == Order::Idle)
    }

    pub(crate) fn mark_busy(&mut self, id: EntityId) {
        if let Some(u) = self.units.iter_mut().find(|u| u.id == id) {
            u.order = Order::Build(0);
        }
    }

    pub(crate) fn army_pop(&self) -> u32 {
        self.units.iter().filter(|u| matches!(u.role, UnitRole::Ground | UnitRole::Ship)).map(|u| u.pop).sum()
    }
}

/// How much a weapon is worth in a fight (damage per second, splash and range included).
pub(crate) fn weapon_value(w: &Weapon) -> f32 {
    let dps = w.damage / w.cooldown.max(0.05);
    let splash = 1.0 + (w.splash / 3.0).min(1.0) * 0.4;
    dps * splash * (1.0 + w.range / 120.0)
}

/// Fighting value of something with this weapon and these hit points (Lanchester: armies
/// compare by the sum of √(damage × toughness)).
pub(crate) fn value(w: Option<&Weapon>, ehp: f32, ground: bool) -> f32 {
    match w {
        Some(w) if (ground && w.ground) || (!ground && w.space) => (weapon_value(w) * ehp.max(1.0)).sqrt(),
        _ => 0.0,
    }
}

/// Kinds the bot needs by name, resolved once.
pub(crate) struct Kinds {
    pub builder: Option<UnitKind>,
    pub colony_ship: Option<UnitKind>,
    pub outpost: Option<BuildingKind>,
    pub extractor: Option<BuildingKind>,
    pub habitat: Option<BuildingKind>,
    pub rules: Vec<(BuildingKind, Rule)>,
    pub ground_mix: Vec<(UnitKind, f32)>,
    pub ship_mix: Vec<(UnitKind, f32)>,
    pub research: Vec<TechKind>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Fleet {
    /// Guarding the home planets.
    Home,
    /// Meeting at `point` before attacking `planet`.
    Gather { planet: u16, point: Vec3, since: f32 },
    Attack { planet: u16, since: f32 },
}

/// A colony ship's destination.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Job {
    pub planet: u16,
    pub invasion: bool,
}

pub struct Bot {
    pub id: PlayerId,
    pub config: BotConfig,
    pub(crate) prof: Profile,
    pub(crate) plan: Plan,
    pub(crate) rng: Rng,
    pub(crate) k: Kinds,
    pub(crate) fleet: Fleet,
    pub(crate) jobs: BTreeMap<EntityId, Job>,
    /// No new invasion before this time (seconds) after one failed.
    pub(crate) invade_after: f32,
    /// Planets on which the ground army is attacking.
    pub(crate) ground_attack: Vec<u16>,
    /// Since when the army is at its population limit (seconds).
    pub(crate) maxed_since: Option<f32>,
    stagger: u64,
    /// Last decision's summary (for logs and the arena).
    pub last: String,
}

impl Bot {
    /// A bot for `player` (its style must be resolved, see [`resolve`]).
    pub fn new(sim: &Sim, player: PlayerId, config: BotConfig, seed: u64) -> Bot {
        let config = resolve(config, seed, player);
        let prof = Profile::of(config.difficulty);
        let plan = plan(config.style);
        let c = &sim.content;
        let builder = c.unit_kind("drone").or_else(|| {
            (0..c.units.len() as UnitKind).find(|k| !c.unit_builds[*k as usize].is_empty() && !c.unit(*k).colonizer)
        });
        let colony_ship = (0..c.units.len() as UnitKind).find(|k| c.unit(*k).colonizer);
        let outpost = c.building_kind("outpost").or_else(|| {
            colony_ship.and_then(|s| c.unit_builds[s as usize].first().copied())
        });
        let extractor = (0..c.buildings.len() as BuildingKind).find(|k| c.building(*k).extracts);
        let habitat = c.building_kind("habitat");
        let rules = plan.builds.iter().filter_map(|r| c.building_kind(r.kind).map(|k| (k, *r))).collect();
        let mix = |list: &[(&str, f32)]| list.iter().filter_map(|(id, w)| c.unit_kind(id).map(|k| (k, *w))).collect::<Vec<_>>();
        let ground_mix = mix(plan.ground);
        let ship_mix = mix(plan.ships);
        // The style's research order, then everything else (lowest tier, cheapest first).
        let mut research: Vec<TechKind> = plan.research.iter().filter_map(|t| c.tech_kind(t)).collect();
        let mut rest: Vec<TechKind> = (0..c.techs.len() as TechKind).filter(|t| !research.contains(t)).collect();
        rest.sort_by(|a, b| {
            let (ta, tb) = (c.tech(*a), c.tech(*b));
            let cost = |t: &cc_core::research::TechDef| t.cost.amounts.total_units();
            ta.tier.cmp(&tb.tier).then(cost(ta).total_cmp(&cost(tb)))
        });
        research.extend(rest);
        Bot {
            id: player,
            config,
            prof,
            plan,
            rng: Rng::new(seed ^ 0xB0B ^ ((player as u64 + 1) << 20)),
            k: Kinds { builder, colony_ship, outpost, extractor, habitat, rules, ground_mix, ship_mix, research },
            fleet: Fleet::Home,
            jobs: BTreeMap::new(),
            invade_after: 0.0,
            ground_attack: Vec::new(),
            maxed_since: None,
            stagger: player as u64 * 7,
            last: String::new(),
        }
    }

    /// Mutable access to the profile (tuning in the arena).
    pub fn profile_mut(&mut self) -> &mut Profile {
        &mut self.prof
    }

    /// Call once per simulation step, before [`Sim::step`].
    pub fn tick(&mut self, sim: &mut Sim) {
        let Some(p) = sim.player(self.id) else { return };
        if p.defeated || sim.winner.is_some() {
            return;
        }
        let t = sim.tick + self.stagger;
        let eco = t.is_multiple_of(self.prof.think_every.max(1) as u64);
        let mil = t.is_multiple_of(self.prof.command_every.max(1) as u64);
        if !eco && !mil {
            return;
        }
        let mut v = self.view(sim);
        if eco {
            self.economy(sim, &mut v);
        }
        if mil {
            self.military(sim, &mut v);
        }
    }

    fn view(&self, sim: &Sim) -> View {
        let me = self.id;
        let c = &sim.content;
        let p = sim.player(me).expect("bot player exists");
        let stats = sim.stats_of(me);
        let time = sim.tick as f32 / cc_protocol::TICK_RATE as f32;
        let my_slot = p.slot;
        let enemies: Vec<PlayerId> = sim.players.iter().filter(|q| q.id != me && !q.defeated).map(|q| q.id).collect();

        let mut buildings = Vec::new();
        let mut queued_pop = 0;
        let mut bases: Vec<Base> = Vec::new();
        for b in sim.buildings.values().filter(|b| b.owner == me) {
            let def = c.building(b.kind);
            let st = stats.building(b.kind);
            let ehp = st.hp + st.shield;
            queued_pop += b.queue.iter().map(|k| c.unit(*k).pop).sum::<u32>();
            let pos = sim.system.planets[b.planet as usize].ground(b.dir);
            buildings.push(MyBuilding {
                id: b.id,
                kind: b.kind,
                planet: b.planet,
                dir: b.dir,
                pos,
                finished: b.finished(),
                queue: b.queue.clone(),
                research: b.research.len(),
                vs_ground: if b.finished() { value(st.weapon.as_ref(), ehp, true) } else { 0.0 },
                vs_space: if b.finished() { value(st.weapon.as_ref(), ehp, false) } else { 0.0 },
            });
            if def.core && b.finished() && !bases.iter().any(|x| x.planet == b.planet) {
                let planet = &sim.system.planets[b.planet as usize];
                let enemy_core = sim
                    .buildings
                    .values()
                    .any(|o| o.owner != me && o.planet == b.planet && c.building(o.kind).core && enemies.contains(&o.owner));
                let role = if planet.home == Some(my_slot) {
                    Role::Home
                } else if enemy_core || planet.home.is_some_and(|h| sim.players.iter().any(|q| q.slot == h && !q.defeated)) {
                    Role::Beachhead
                } else {
                    Role::Colony
                };
                // The command center itself is the base centre on the home planet.
                bases.push(Base { planet: b.planet, role, dir: b.dir });
            }
        }
        // Prefer the home command center as the base centre when there are several cores.
        for base in &mut bases {
            if let Some(b) = sim.buildings.values().find(|b| b.owner == me && b.planet == base.planet && c.building(b.kind).core && !c.building(b.kind).cost.is_zero()) {
                base.dir = b.dir;
            }
        }
        if !bases.iter().any(|b| b.role == Role::Home)
            && let Some(b) = bases.first_mut()
        {
            b.role = Role::Home;
        }
        bases.sort_by_key(|b| (b.role != Role::Home, b.planet));

        let mut units = Vec::new();
        for u in sim.units.values().filter(|u| u.owner == me) {
            let def = c.unit(u.kind);
            let st = stats.unit(u.kind);
            let role = if def.colonizer {
                UnitRole::Colonizer
            } else if !c.unit_builds[u.kind as usize].is_empty() {
                UnitRole::Builder
            } else if def.weapon.is_some() || def.aura.is_some() {
                match def.domain {
                    Domain::Ground => UnitRole::Ground,
                    Domain::Space => UnitRole::Ship,
                }
            } else {
                UnitRole::Other
            };
            let ehp = st.hp + st.shield + st.armor * 15.0;
            let mut vs_ground = value(st.weapon.as_ref(), ehp, true);
            if let Some(a) = st.aura {
                vs_ground += (a.repair * 4.0 * ehp).sqrt() * 0.5;
            }
            units.push(Mine {
                id: u.id,
                kind: u.kind,
                pos: sim.world_pos(u.loc),
                planet: match u.loc {
                    Loc::Ground { planet, .. } => Some(planet),
                    Loc::Space { .. } => None,
                },
                order: u.order.clone(),
                role,
                pop: def.pop,
                weapon: st.weapon,
                vs_ground,
                vs_space: value(st.weapon.as_ref(), ehp, false),
            });
        }

        let mut foes: Vec<Foe> = Vec::new();
        for u in sim.units.values().filter(|u| u.owner != me && enemies.contains(&u.owner)) {
            let def = c.unit(u.kind);
            let st = sim.stats_of(u.owner).unit(u.kind).clone();
            let ehp = u.hp + u.shield + st.armor * 15.0;
            let (planet, space) = match u.loc {
                Loc::Ground { planet, .. } => (planet, false),
                Loc::Space { .. } => (NO_PLANET, true),
            };
            let worth = if def.colonizer {
                3.0
            } else if def.weapon.is_some() {
                2.0
            } else if !c.unit_builds[u.kind as usize].is_empty() {
                1.4
            } else {
                1.0
            };
            foes.push(Foe {
                id: u.id,
                owner: u.owner,
                unit: Some(u.kind),
                building: None,
                planet,
                pos: sim.world_pos(u.loc),
                space,
                vs_ground: value(st.weapon.as_ref(), ehp, true),
                vs_space: value(st.weapon.as_ref(), ehp, false),
                ehp,
                hp_frac: (u.hp / st.hp.max(1.0)).clamp(0.0, 1.0),
                pop: def.pop,
                targetable: sim.targetable_by(u.id, me),
                core: false,
                stealth: def.stealth,
                worth,
                cost: def.cost.amounts.total_units(),
                shield: st.shield,
                heavy: def.armor_class == cc_core::content::ArmorClass::Heavy,
            });
        }
        for b in sim.buildings.values().filter(|b| b.owner != me && enemies.contains(&b.owner)) {
            let def = c.building(b.kind);
            let st = sim.stats_of(b.owner).building(b.kind).clone();
            let ehp = b.hp + b.shield + st.armor * 15.0;
            let worth = if st.weapon.is_some() {
                2.6
            } else if !def.trains.is_empty() && !def.core {
                2.0
            } else if def.core {
                1.8
            } else if def.research || def.aura.is_some() {
                1.6
            } else if def.extracts {
                1.3
            } else {
                1.0
            };
            let fin = b.finished();
            foes.push(Foe {
                id: b.id,
                owner: b.owner,
                unit: None,
                building: Some(b.kind),
                planet: b.planet,
                pos: sim.system.planets[b.planet as usize].ground(b.dir),
                space: false,
                vs_ground: if fin { value(st.weapon.as_ref(), ehp, true) } else { 0.0 },
                vs_space: if fin { value(st.weapon.as_ref(), ehp, false) } else { 0.0 },
                ehp,
                hp_frac: (b.hp / st.hp.max(1.0)).clamp(0.0, 1.0),
                pop: 0,
                targetable: true,
                core: def.core,
                stealth: false,
                worth,
                cost: def.cost.amounts.total_units(),
                shield: st.shield + def.aura.map(|a| a.shield).unwrap_or(0.0),
                heavy: false,
            });
        }

        // Shield generator domes make everything under them much tougher.
        let domes: Vec<(PlayerId, u16, Vec3, f32, f32)> = sim
            .buildings
            .values()
            .filter(|b| b.owner != me && b.finished())
            .filter_map(|b| {
                let a = sim.stats_of(b.owner).building(b.kind).aura?;
                (a.shield > 0.0).then(|| (b.owner, b.planet, sim.system.planets[b.planet as usize].ground(b.dir), a.radius, a.shield))
            })
            .collect();
        if !domes.is_empty() {
            for f in foes.iter_mut().filter(|f| !f.space) {
                let extra = domes
                    .iter()
                    .filter(|(o, pl, at, r, _)| *o == f.owner && *pl == f.planet && at.distance(f.pos) <= *r)
                    .map(|d| d.4)
                    .fold(0.0f32, f32::max);
                if extra > 0.0 {
                    let k = ((f.ehp + extra) / f.ehp.max(1.0)).sqrt();
                    f.ehp += extra;
                    f.shield += extra;
                    f.vs_ground *= k;
                    f.vs_space *= k;
                }
            }
        }

        View {
            time,
            stock: (0..sim.system.planets.len() as u16).map(|planet| sim.stock_at(self.id, planet).dense(sim.content.items.len())).collect(),
            income: {
                let mut all = Amounts::default();
                for a in &p.income {
                    all.add_all(a);
                }
                all.dense(sim.content.items.len())
            },
            pop: p.pop,
            pop_cap: p.pop_cap,
            queued_pop,
            stats,
            done: p.techs.clone(),
            bases,
            units,
            buildings,
            foes,
            enemies,
        }
    }

    /// The enemy to invade: the closest one with a base (FFA: everyone is an enemy).
    pub(crate) fn target_enemy(&self, sim: &Sim, v: &View) -> Option<PlayerId> {
        let home = v.main_base().map(|b| sim.system.planets[b.planet as usize].center).unwrap_or(Vec3::ZERO);
        v.foes
            .iter()
            .filter(|f| f.core)
            .min_by(|a, b| a.pos.distance(home).total_cmp(&b.pos.distance(home)))
            .map(|f| f.owner)
    }

    /// A free place for `kind` on `planet` between `min` and `max` metres from `center`. With
    /// `spread`, prefers places far from those directions (defences around a base).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn find_site(&mut self, sim: &Sim, kind: BuildingKind, planet: u16, center: Vec3, min: f32, max: f32, spread: &[Vec3]) -> Option<Vec3> {
        let p = sim.system.planet(planet)?;
        let tries = 90;
        let start = self.rng.angle();
        let mut best: Option<(f32, Vec3)> = None;
        let mut found = 0;
        for i in 0..tries {
            let f = (i as f32 + 0.5) / tries as f32;
            let dist = min + (max - min) * f.sqrt();
            let dir = geo::offset(center, start + i as f32 * 2.399_963, dist / p.radius);
            let Ok((dir, _)) = sim.placement(kind, planet, dir) else { continue };
            let score = if spread.is_empty() {
                -dist
            } else {
                spread.iter().map(|s| p.arc(*s, dir)).fold(f32::MAX, f32::min).min(30.0) - dist * 0.15
            };
            if best.is_none_or(|(s, _)| score > s) {
                best = Some((score, dir));
            }
            found += 1;
            if found >= 10 {
                break;
            }
        }
        best.map(|(_, d)| d)
    }

    pub(crate) fn cmd(&self, sim: &mut Sim, cmd: GameCommand) {
        sim.command(self.id, cmd);
    }

    /// One line about the bot's state (logs, arena).
    pub fn summary(&self, sim: &Sim) -> String {
        let Some(p) = sim.player(self.id) else { return String::new() };
        let units = sim.units.values().filter(|u| u.owner == self.id).count();
        let buildings = sim.buildings.values().filter(|b| b.owner == self.id).count();
        let techs = p.techs.iter().filter(|t| **t).count();
        let planets: std::collections::BTreeSet<u16> = sim.buildings.values().filter(|b| b.owner == self.id).map(|b| b.planet).collect();
        let v = self.view(sim);
        let ground: u32 = v.units.iter().filter(|u| u.role == UnitRole::Ground).map(|u| u.pop).sum();
        let ships: u32 = v.units.iter().filter(|u| u.role == UnitRole::Ship).map(|u| u.pop).sum();
        let fleet: f32 = v.units.iter().filter(|u| u.role == UnitRole::Ship).map(|u| u.vs_ground.max(u.vs_space)).sum();
        let drones = v.units.iter().filter(|u| u.role == UnitRole::Builder).count();
        let roles: Vec<String> = v.bases.iter().map(|b| format!("{}{:?}", b.planet, b.role)).collect();
        format!(
            "P{} {:?}/{:?}: [ground {ground} ships {ships} fleet {fleet:.0} drones {drones} bases {}] stock {:.0}/{:.0}/{:.0} income {:.1}/{:.1}/{:.1} pop {}/{} units {} buildings {} planets {} techs {} fleet {:?}{}",
            self.id,
            self.config.difficulty,
            self.config.style,
            roles.join(","),
            v.stock.iter().map(|s| s[0]).sum::<f32>(),
            v.stock.iter().map(|s| s[1]).sum::<f32>(),
            v.stock.iter().map(|s| s[2]).sum::<f32>(),
            v.income[0],
            v.income[1],
            v.income[2],
            p.pop,
            p.pop_cap,
            units,
            buildings,
            planets.len(),
            techs,
            self.fleet,
            if p.defeated { " DEFEATED" } else { "" },
        )
    }
}

#[cfg(test)]
mod tests;
