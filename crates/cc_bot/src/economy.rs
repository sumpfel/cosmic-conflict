//! Drones, extractors, housing, buildings from the plan, colony ships, research and training.

use cc_core::content::{BuildingKind, Domain, UnitKind};
use cc_core::research::{self, TechKind};
use cc_core::item::MILLI;
use cc_core::{Res, Vec3, geo};
use cc_protocol::{EntityId, GameCommand};
use cc_sim::{Order, POP_LIMIT, Sim};

use crate::{Bot, Job, Role, UnitRole, View, Wallet};

/// Seconds between two expansions once expanding started.
const EXPAND_EVERY: f32 = 140.0;
/// Seconds between two invasion attempts.
const INVADE_EVERY: f32 = 240.0;

impl Bot {
    pub(crate) fn economy(&mut self, sim: &mut Sim, v: &mut View) {
        let mut w = Wallet::new(v.stock.clone());
        self.jobs.retain(|id, _| v.units.iter().any(|u| u.id == *id));
        self.assign_builders(sim, v);
        // Under attack: soldiers before anything else.
        if self.threatened(v) {
            self.train_army(sim, v, &mut w);
        }
        self.housing(sim, v, &mut w);
        self.storage(sim, v, &mut w);
        self.train_builders(sim, v, &mut w);
        self.extractors(sim, v, &mut w);
        self.construct(sim, v, &mut w);
        self.colonize(sim, v, &mut w);
        self.research(sim, v, &mut w);
        self.train_army(sim, v, &mut w);
    }

    /// Enemy ground units or ships close to one of our buildings.
    pub(crate) fn threatened(&self, v: &View) -> bool {
        v.foes.iter().any(|f| {
            f.unit.is_some() && (f.vs_ground > 0.0) && v.buildings.iter().any(|b| b.pos.distance(f.pos) < 70.0 && (f.space || f.planet == b.planet))
        })
    }

    /// Every construction site gets a builder (big ones two, when drones are free).
    fn assign_builders(&mut self, sim: &mut Sim, v: &mut View) {
        let sites: Vec<(EntityId, u16, Vec3, BuildingKind)> =
            v.buildings.iter().filter(|b| !b.finished).map(|b| (b.id, b.planet, b.pos, b.kind)).collect();
        for (id, planet, pos, kind) in sites {
            let have = v.units.iter().filter(|u| u.order == Order::Build(id)).count();
            let big = sim.content.building(kind).time >= 40.0;
            let want = if big && self.prof.sites >= 3 { 2 } else { 1 };
            for _ in have..want {
                let Some(d) = v
                    .idle_builders(planet)
                    .min_by(|a, b| a.pos.distance(pos).total_cmp(&b.pos.distance(pos)))
                    .map(|u| u.id)
                else {
                    break;
                };
                self.cmd(sim, GameCommand::Assist { builders: vec![d], building: id });
                v.mark_busy(d);
            }
        }
    }

    fn pop_room(v: &View) -> i64 {
        v.pop_cap as i64 - v.pop as i64 - v.queued_pop as i64
    }

    fn housing(&mut self, sim: &mut Sim, v: &mut View, w: &mut Wallet) {
        let Some(habitat) = self.k.habitat else { return };
        if v.pop_cap >= POP_LIMIT {
            return;
        }
        let production = v.buildings.iter().filter(|b| b.finished && !sim.content.building(b.kind).trains.is_empty()).count() as i64;
        let margin = 3 + production * 2 + v.bases.len() as i64;
        let building = v.buildings.iter().filter(|b| !b.finished && b.kind == habitat).count() as i64;
        if Self::pop_room(v) >= margin || building > production / 3 {
            return;
        }
        let cost = sim.content.building(habitat).cost.amounts.clone();
        let bases: Vec<(u16, Vec3)> = v.bases.iter().map(|b| (b.planet, b.dir)).collect();
        let mut held = false;
        for (planet, dir) in bases {
            if !w.can(planet, &cost) {
                if !held {
                    w.hold(planet, &cost, 3);
                    held = true;
                }
                continue;
            }
            let Some(drone) = self.nearest_idle(sim, v, planet, dir) else { continue };
            if let Some(site) = self.find_site(sim, habitat, planet, dir, 16.0, 70.0, &[]) {
                self.cmd(sim, GameCommand::Build { builders: vec![drone], kind: habitat, planet, dir: site.to_array() });
                v.mark_busy(drone);
                w.pay(planet, &cost);
                return;
            }
        }
    }

    /// A planet whose storage is nearly full gets a warehouse or tank for what piles up: a full
    /// storage stops the extractors, and one item can crowd out all the others.
    fn storage(&mut self, sim: &mut Sim, v: &mut View, w: &mut Wallet) {
        let content = sim.content.clone();
        let bases: Vec<(u16, Vec3)> = v.bases.iter().map(|b| (b.planet, b.dir)).collect();
        for (planet, dir) in bases {
            let has_store = |b: &crate::MyBuilding| b.planet == planet && content.building(b.kind).storage.is_some();
            if v.buildings.iter().any(|b| has_store(b) && !b.finished) {
                continue;
            }
            let cap: u64 =
                v.buildings.iter().filter(|b| has_store(b) && b.finished).filter_map(|b| content.building(b.kind).storage.as_ref()).map(|s| (s.capacity * 1000.0) as u64).sum();
            let stock = sim.stock_at(self.id, planet);
            let mass = |k: cc_core::ItemKind, a: u64| a * content.item(k).mass / MILLI as u64;
            let used: u64 = stock.iter().map(|(k, a)| mass(k, a)).sum();
            if cap == 0 || used * 100 < cap * 75 {
                continue;
            }
            // What piles up most decides which storage helps: the cheapest one that takes it.
            let Some((item, _)) = stock.iter().max_by_key(|(k, a)| mass(*k, *a)) else { continue };
            let kind = content
                .buildings
                .iter()
                .enumerate()
                .filter(|(_, d)| !d.core && !d.obsolete && d.storage.as_ref().is_some_and(|s| s.filter.is_empty() || s.filter.iter().any(|t| content.item(item).tags.contains(t))))
                .filter(|(k, _)| sim.missing_requirement(self.id, *k as BuildingKind).is_none() && sim.missing_building_tech(self.id, *k as BuildingKind).is_none())
                .min_by(|a, b| a.1.cost.amounts.total_units().total_cmp(&b.1.cost.amounts.total_units()))
                .map(|(k, _)| k as BuildingKind);
            let Some(kind) = kind else { continue };
            let cost = content.building(kind).cost.amounts.clone();
            if !w.can(planet, &cost) {
                continue;
            }
            let Some(drone) = self.nearest_idle(sim, v, planet, dir) else { continue };
            let Some(site) = self.find_site(sim, kind, planet, dir, 16.0, 70.0, &[]) else { continue };
            self.cmd(sim, GameCommand::Build { builders: vec![drone], kind, planet, dir: site.to_array() });
            v.mark_busy(drone);
            w.pay(planet, &cost);
            v.buildings.push(crate::MyBuilding {
                id: 0,
                kind,
                planet,
                dir: site,
                pos: sim.system.planets[planet as usize].ground(site),
                finished: false,
                queue: Vec::new(),
                research: 0,
                vs_ground: 0.0,
                vs_space: 0.0,
            });
        }
    }

    /// The idle builder on `planet` closest to the direction `dir`.
    fn nearest_idle(&self, sim: &Sim, v: &View, planet: u16, dir: Vec3) -> Option<EntityId> {
        let at = sim.system.planets[planet as usize].ground(dir);
        v.idle_builders(planet).min_by(|a, b| a.pos.distance(at).total_cmp(&b.pos.distance(at))).map(|u| u.id)
    }

    /// Free deposits on a planet that are not next to an enemy.
    fn free_deposits(&self, sim: &Sim, v: &View, planet: u16) -> Vec<(u32, Vec3, Res)> {
        let p = &sim.system.planets[planet as usize];
        sim.system
            .deposits
            .iter()
            .filter(|d| d.planet == planet && sim.deposits[d.id as usize] > 60.0)
            .filter(|d| !sim.buildings.values().any(|b| b.deposit == Some(d.id)))
            .filter(|d| {
                let pos = p.ground(d.dir);
                !v.foes.iter().any(|f| f.planet == planet && f.pos.distance(pos) < if f.building.is_some() { 45.0 } else { 25.0 })
            })
            .map(|d| (d.id, d.dir, d.kind))
            .collect()
    }

    fn train_builders(&mut self, sim: &mut Sim, v: &mut View, w: &mut Wallet) {
        let Some(drone) = self.k.builder else { return };
        let cost = sim.content.unit(drone).price();
        let pop = sim.content.unit(drone).pop;
        let bases: Vec<(u16, Role)> = v.bases.iter().map(|b| (b.planet, b.role)).collect();
        for (planet, role) in bases {
            let have = v.units.iter().filter(|u| u.role == UnitRole::Builder && u.planet == Some(planet)).count() as u32;
            let queued: u32 = v.buildings.iter().filter(|b| b.planet == planet).map(|b| b.queue.iter().filter(|k| **k == drone).count() as u32).sum();
            let free = self.free_deposits(sim, v, planet).len() as u32;
            let target = match role {
                Role::Home => {
                    // Extra builders while there is money and housing to spare; fewer once the
                    // planet is mined out.
                    let spare = if v.pop + v.queued_pop < POP_LIMIT * 2 / 3 { wealth(v) * 2 } else { 0 };
                    let base = if free == 0 { self.prof.drones_home.div_ceil(2).max(4) } else { self.prof.drones_home };
                    base + (free / 12).min(4) + spare
                }
                Role::Beachhead => self.prof.drones_colony + (free / 15).min(2),
                Role::Colony if free == 0 => 1,
                Role::Colony => self.prof.drones_colony.min(free + 1) + (free / 15).min(2),
            };
            if have + queued >= target || Self::pop_room(v) < pop as i64 {
                continue;
            }
            let trainer = v
                .buildings
                .iter()
                .filter(|b| b.planet == planet && b.finished && b.queue.len() < 2 && sim.content.building_trains[b.kind as usize].contains(&drone))
                .min_by_key(|b| b.queue.len())
                .map(|b| b.id);
            let Some(trainer) = trainer else { continue };
            if w.can(planet, &cost) {
                self.cmd(sim, GameCommand::Train { building: trainer, kind: drone });
                w.pay(planet, &cost);
                v.queued_pop += pop;
                if let Some(b) = v.buildings.iter_mut().find(|b| b.id == trainer) {
                    b.queue.push(drone);
                }
            } else {
                w.hold(planet, &cost, 3);
            }
        }
    }

    /// Extractors on free deposits of every planet we hold, the resource we lack most first.
    fn extractors(&mut self, sim: &mut Sim, v: &mut View, w: &mut Wallet) {
        let Some(extractor) = self.k.extractor else { return };
        let cost = sim.content.building(extractor).cost.amounts.clone();
        let mix = self.plan.income_mix;
        let need: Vec<f32> = (0..3).map(|i| mix[i] / (v.income[i] + 2.0)).collect();
        let planets: Vec<u16> = v.bases.iter().map(|b| b.planet).collect();
        for planet in planets {
            let mut slots = self.prof.sites as i64 - v.buildings.iter().filter(|b| b.planet == planet && !b.finished).count() as i64;
            let mut free = self.free_deposits(sim, v, planet);
            while slots > 0 && !free.is_empty() {
                let drones: Vec<(EntityId, Vec3)> = v.idle_builders(planet).map(|u| (u.id, u.pos)).collect();
                if drones.is_empty() {
                    break;
                }
                if !w.can(planet, &cost) {
                    break;
                }
                let p = &sim.system.planets[planet as usize];
                // Best deposit: wanted resource, close to an idle drone.
                let (i, drone) = free
                    .iter()
                    .enumerate()
                    .map(|(i, (_, dir, kind))| {
                        let pos = p.ground(*dir);
                        let (d, dist) = drones
                            .iter()
                            .map(|(id, at)| (*id, at.distance(pos)))
                            .min_by(|a, b| a.1.total_cmp(&b.1))
                            .expect("drones");
                        (i, d, need[kind.idx()] * 100.0 / (dist + 25.0))
                    })
                    .max_by(|a, b| a.2.total_cmp(&b.2))
                    .map(|(i, d, _)| (i, d))
                    .expect("free deposits");
                let (_, dir, _) = free.swap_remove(i);
                if sim.placement(extractor, planet, dir).is_err() {
                    continue;
                }
                self.cmd(sim, GameCommand::Build { builders: vec![drone], kind: extractor, planet, dir: dir.to_array() });
                v.mark_busy(drone);
                w.pay(planet, &cost);
                slots -= 1;
            }
        }
    }

    /// How many of a building the plan wants, scaled by the difficulty.
    fn wanted(&self, sim: &Sim, v: &View, kind: BuildingKind, count: u32) -> u32 {
        let def = sim.content.building(kind);
        let rich = wealth(v);
        if def.research {
            let labs = (self.prof.labs as i32 + self.plan.labs).max(1) as u32;
            return count.min(labs) + rich.min(4);
        }
        let mut n = if count <= 1 { count } else { ((count as f32 * self.prof.buildings).round() as u32).max(1) };
        // Money nobody spends is wasted: more defences (they need no housing) and production.
        if def.weapon.is_some() || def.aura.is_some() {
            n += rich;
        } else if !def.trains.is_empty() {
            n += rich / 2;
        }
        n
    }

    /// Production, research, defence and sensor buildings from the style's plan, plus answers
    /// to what the enemies do.
    fn construct(&mut self, sim: &mut Sim, v: &mut View, w: &mut Wallet) {
        let income = v.income_total();
        let mut rules: Vec<(BuildingKind, Role, u32)> = self
            .k
            .rules
            .iter()
            .filter(|(_, r)| v.time >= r.after * (0.6 + 0.4 * self.plan.attack_time.min(1.0)) && income >= r.income)
            .map(|(k, r)| (*k, r.role, self.wanted(sim, v, *k, r.count)))
            .collect();
        if self.prof.adapts {
            self.adapt_buildings(sim, v, &mut rules);
        }
        let mut holds = 0;
        for (kind, role, want) in rules {
            if sim.missing_requirement(self.id, kind).is_some() || sim.missing_building_tech(self.id, kind).is_some() {
                continue;
            }
            let cost = sim.content.building(kind).cost.amounts.clone();
            let bases: Vec<(u16, Vec3)> = v.bases.iter().filter(|b| b.role == role).map(|b| (b.planet, b.dir)).collect();
            for (planet, center) in bases {
                let have = v.buildings.iter().filter(|b| b.planet == planet && b.kind == kind).count() as u32;
                if have >= want {
                    continue;
                }
                let sites = v.buildings.iter().filter(|b| b.planet == planet && !b.finished).count() as u32;
                if sites >= self.prof.sites + wealth(v).min(3) {
                    continue;
                }
                let Some(drone) = self.nearest_idle(sim, v, planet, center) else { continue };
                if !w.can(planet, &cost) {
                    if holds < 1 {
                        w.hold(planet, &cost, 4);
                        holds += 1;
                    }
                    continue;
                }
                let def = sim.content.building(kind);
                let (min, max, spread): (f32, f32, Vec<Vec3>) = if def.weapon.is_some() || def.aura.is_some() {
                    let others = v.buildings.iter().filter(|b| b.planet == planet && (b.vs_ground > 0.0 || b.vs_space > 0.0 || sim.content.building(b.kind).weapon.is_some())).map(|b| b.dir).collect();
                    (10.0, 34.0, others)
                } else {
                    (16.0, 70.0, Vec::new())
                };
                let Some(site) = self.find_site(sim, kind, planet, center, min, max, &spread) else { continue };
                self.cmd(sim, GameCommand::Build { builders: vec![drone], kind, planet, dir: site.to_array() });
                v.mark_busy(drone);
                w.pay(planet, &cost);
                v.buildings.push(crate::MyBuilding {
                    id: 0,
                    kind,
                    planet,
                    dir: site,
                    pos: sim.system.planets[planet as usize].ground(site),
                    finished: false,
                    queue: Vec::new(),
                    research: 0,
                    vs_ground: 0.0,
                    vs_space: 0.0,
                });
            }
        }
    }

    /// Anti-orbit defences against fleets, detectors against cloaked units.
    fn adapt_buildings(&self, sim: &Sim, v: &View, rules: &mut Vec<(BuildingKind, Role, u32)>) {
        let enemy_fleet: f32 = v.foes.iter().filter(|f| f.space).map(|f| f.vs_ground).sum();
        let my_air_defence: f32 = v.buildings.iter().map(|b| b.vs_space).sum::<f32>()
            + v.units.iter().filter(|u| u.role == UnitRole::Ship).map(|u| u.vs_space).sum::<f32>();
        if enemy_fleet > my_air_defence * 0.7 && enemy_fleet > 100.0 {
            let extra = ((enemy_fleet / (my_air_defence + 100.0)).min(3.0)) as u32 + 1;
            for id in ["missile_battery", "turret"] {
                if let Some(k) = sim.content.building_kind(id) {
                    let have = v.buildings.iter().filter(|b| b.kind == k && v.base_on(b.planet).is_some_and(|x| x.role == Role::Home)).count() as u32;
                    rules.insert(0, (k, Role::Home, have + extra.min(2)));
                    rules.push((k, Role::Colony, 1));
                }
            }
        }
        let stealth_near = v.foes.iter().any(|f| f.stealth && v.buildings.iter().any(|b| b.pos.distance(f.pos) < 90.0));
        if stealth_near && let Some(k) = sim.content.building_kind("gravimetric_beacon") {
            rules.insert(0, (k, Role::Home, 2));
            rules.push((k, Role::Colony, 1));
        }
    }

    fn free_planets(&self, sim: &Sim, v: &View) -> Vec<u16> {
        sim.system
            .planets
            .iter()
            .filter(|p| p.home.is_none())
            .filter(|p| !sim.buildings.values().any(|b| b.planet == p.id && sim.content.building(b.kind).core))
            .filter(|p| !self.jobs.values().any(|j| j.planet == p.id))
            .filter(|p| !v.foes.iter().any(|f| f.planet == p.id && f.vs_ground > 0.0 && f.building.is_some()))
            .map(|p| p.id)
            .collect()
    }

    /// Colony ships: neutral planets over time, and invasions of enemy planets.
    fn colonize(&mut self, sim: &mut Sim, v: &mut View, w: &mut Wallet) {
        let (Some(ship), Some(outpost)) = (self.k.colony_ship, self.k.outpost) else { return };
        let colonies = v.bases.iter().filter(|b| b.role == Role::Colony).count() as u32;
        let max = (self.prof.expansions as i32 + self.plan.expansions).max(0) as u32;
        let from = self.prof.expand_from * self.plan.expand_time;
        let every = EXPAND_EVERY * self.plan.expand_time.max(0.5);
        let allowed = if v.time < from { 0 } else { (1 + ((v.time - from) / every) as u32).min(max) };
        let free = self.free_planets(sim, v);
        let ships: Vec<EntityId> = v.units.iter().filter(|u| u.role == UnitRole::Colonizer).map(|u| u.id).collect();
        let queued = v.buildings.iter().map(|b| b.queue.iter().filter(|k| **k == ship).count() as u32).sum::<u32>();
        let expansions_pending = self.jobs.values().filter(|j| !j.invasion).count() as u32;
        let expansion_due = colonies + expansions_pending < allowed && !free.is_empty();

        let beachhead = v.bases.iter().any(|b| b.role == Role::Beachhead);
        let invasion_running = self.jobs.values().any(|j| j.invasion);
        let invasion_due = self.prof.invades
            && v.time >= self.prof.invade_from * self.plan.invade_time
            && v.time >= self.invade_after
            && !beachhead
            && !invasion_running
            && !v.enemies.is_empty();

        // Idle colony ships get a destination.
        for id in ships.iter().copied() {
            let idle = v.units.iter().any(|u| u.id == id && u.order == Order::Idle);
            if !idle {
                continue;
            }
            self.jobs.remove(&id);
            let invading = invasion_due && !self.jobs.values().any(|j| j.invasion);
            let target = if invading { self.invasion_site(sim, v, outpost) } else { None };
            let (target, invasion) = match target {
                Some(t) => (Some(t), true),
                None => (self.colony_site(sim, v, outpost), false),
            };
            let Some((planet, dir)) = target else { continue };
            self.cmd(sim, GameCommand::Build { builders: vec![id], kind: outpost, planet, dir: dir.to_array() });
            self.jobs.insert(id, Job { planet, invasion });
            if invasion {
                // The next attempt (should this one fail) not before a while.
                self.invade_after = v.time + INVADE_EVERY;
            }
        }

        let wanted = expansion_due as u32 + invasion_due as u32;
        let idle_ships = ships.len() as u32 - self.jobs.len().min(ships.len()) as u32;
        if idle_ships + queued >= wanted || Self::pop_room(v) < sim.content.unit(ship).pop as i64 {
            return;
        }
        let yard = v
            .buildings
            .iter()
            .filter(|b| b.finished && b.queue.len() < 2 && sim.content.building_trains[b.kind as usize].contains(&ship))
            .min_by_key(|b| b.queue.len())
            .map(|b| (b.id, b.planet));
        let Some((yard, planet)) = yard else { return };
        // The starter cargo is part of the price.
        let cost = sim.content.unit(ship).price();
        if w.can(planet, &cost) {
            self.cmd(sim, GameCommand::Train { building: yard, kind: ship });
            w.pay(planet, &cost);
            v.queued_pop += sim.content.unit(ship).pop;
        } else {
            w.hold(planet, &cost, 4);
        }
    }

    /// The best free planet to colonise and where on it (many free deposits around).
    fn colony_site(&self, sim: &Sim, v: &View, outpost: BuildingKind) -> Option<(u16, Vec3)> {
        let home = v.main_base().map(|b| sim.system.planets[b.planet as usize].center).unwrap_or(Vec3::ZERO);
        let mut best: Option<(f32, u16, Vec3)> = None;
        for planet in self.free_planets(sim, v) {
            let p = &sim.system.planets[planet as usize];
            let deps: Vec<(Vec3, f32)> = sim
                .system
                .deposits
                .iter()
                .filter(|d| d.planet == planet && sim.deposits[d.id as usize] > 100.0)
                .map(|d| (d.dir, sim.deposits[d.id as usize]))
                .collect();
            let total: f32 = deps.iter().map(|d| d.1).sum();
            // Danger: enemy ships or defences around the planet.
            let danger: f32 = v.foes.iter().filter(|f| f.pos.distance(p.center) < p.radius + 120.0).map(|f| f.vs_space + f.vs_ground).sum();
            let score = total / (p.center.distance(home) + 300.0) / (1.0 + danger / 50.0);
            if best.as_ref().is_some_and(|b| b.0 >= score) {
                continue;
            }
            // Where: next to the richest cluster of deposits.
            let mut site: Option<(f32, Vec3)> = None;
            for (dir, _) in deps.iter().take(60) {
                for az in [0.0f32, 2.1, 4.2] {
                    let cand = geo::offset(*dir, az, 9.0 / p.radius);
                    if sim.placement(outpost, planet, cand).is_err() {
                        continue;
                    }
                    let near = deps.iter().filter(|(d, _)| p.arc(*d, cand) < 45.0).map(|d| d.1).sum::<f32>();
                    if site.is_none_or(|(s, _)| near > s) {
                        site = Some((near, cand));
                    }
                }
            }
            if let Some((_, dir)) = site {
                best = Some((score, planet, dir));
            }
        }
        best.map(|(_, p, d)| (p, d))
    }

    /// Where to land on an enemy planet: as far from its buildings and soldiers as possible.
    fn invasion_site(&self, sim: &Sim, v: &View, outpost: BuildingKind) -> Option<(u16, Vec3)> {
        let enemy = self.target_enemy(sim, v)?;
        let planet = v
            .foes
            .iter()
            .filter(|f| f.owner == enemy && f.core)
            .map(|f| f.planet)
            .min_by_key(|p| if sim.system.planets[*p as usize].home.is_some() { 0 } else { 1 })?;
        let p = &sim.system.planets[planet as usize];
        // Armed things and the base core must be far; lone extractors are welcome targets.
        let armed: Vec<Vec3> = v
            .foes
            .iter()
            .filter(|f| f.planet == planet && (f.vs_ground > 0.0 || f.core || f.building.is_some_and(|k| !sim.content.building_trains[k as usize].is_empty())))
            .map(|f| (f.pos - p.center).normalize())
            .collect();
        let prey: Vec<Vec3> = v.foes.iter().filter(|f| f.planet == planet && f.vs_ground == 0.0 && !f.core).map(|f| (f.pos - p.center).normalize()).collect();
        let n = 128;
        let golden = std::f32::consts::PI * (3.0 - 5.0f32.sqrt());
        let mut best: Option<(f32, Vec3)> = None;
        for i in 0..n {
            let y = 1.0 - 2.0 * (i as f32 + 0.5) / n as f32;
            let r = (1.0 - y * y).max(0.0).sqrt();
            let th = golden * i as f32;
            let dir = Vec3::new(th.cos() * r, y, th.sin() * r).normalize();
            let clearance = armed.iter().map(|h| p.arc(*h, dir)).fold(f32::MAX, f32::min);
            if clearance < 60.0 {
                continue;
            }
            let Ok((dir, _)) = sim.placement(outpost, planet, dir) else { continue };
            let deps = sim
                .system
                .deposits
                .iter()
                .filter(|d| d.planet == planet && sim.deposits[d.id as usize] > 100.0 && p.arc(d.dir, dir) < 40.0)
                .filter(|d| !sim.buildings.values().any(|b| b.deposit == Some(d.id)))
                .count() as f32;
            let targets = prey.iter().filter(|x| p.arc(**x, dir) < 60.0).count() as f32;
            let score = clearance.min(120.0) + deps * 5.0 + targets * 3.0;
            if best.is_none_or(|(s, _)| score > s) {
                best = Some((score, dir));
            }
        }
        best.map(|(_, d)| (planet, d))
    }

    fn research(&mut self, sim: &mut Sim, v: &mut View, w: &mut Wallet) {
        let mut labs: Vec<(EntityId, usize, u16)> =
            v.buildings.iter().filter(|b| b.finished && sim.content.building(b.kind).research).map(|b| (b.id, b.research, b.planet)).collect();
        if labs.is_empty() {
            return;
        }
        labs.sort_by_key(|l| l.1);
        let depth = if self.prof.queue >= 2 { 2 } else { 1 };
        let mut queued: Vec<TechKind> = sim.buildings.values().filter(|b| b.owner == self.id).flat_map(|b| b.research.iter().copied()).collect();
        let order = self.research_order(sim, v);
        for (lab, len, planet) in labs {
            if len >= depth {
                continue;
            }
            let lab_queue: Vec<TechKind> = sim.buildings.get(&lab).map(|b| b.research.clone()).unwrap_or_default();
            let Some(tech) = order
                .iter()
                .copied()
                .find(|t| !queued.contains(t) && research::blocked(&sim.content, *t, &v.done, &lab_queue).is_none())
            else {
                return;
            };
            let cost = sim.content.tech(tech).cost.amounts.clone();
            if w.can(planet, &cost) {
                self.cmd(sim, GameCommand::Research { building: lab, tech });
                w.pay(planet, &cost);
                queued.push(tech);
            } else if len == 0 && v.time > 100.0 {
                w.hold(planet, &cost, 4);
            }
        }
    }

    /// The style's research order, with answers to the enemy in front.
    fn research_order(&self, sim: &Sim, v: &View) -> Vec<TechKind> {
        let mut order = self.k.research.clone();
        if self.prof.adapts {
            let urgent = urgent_techs(&sim.content, v);
            order.sort_by_key(|t| if urgent.contains(t) { 0 } else { 1 });
        }
        order
    }

    /// The ground army population wanted on a planet.
    fn ground_target(&self, v: &View, planet: u16, role: Role) -> u32 {
        let threat: u32 = v.foes.iter().filter(|f| f.planet == planet && f.unit.is_some() && f.vs_ground > 0.0).map(|f| f.pop).sum();
        let enemy_base = v.foes.iter().any(|f| f.planet == planet && f.building.is_some());
        let threat = (threat as f32 * 1.4) as u32;
        match role {
            Role::Home => {
                let garrison = (self.plan.garrison as f32 * self.prof.buildings.min(1.2)) as u32;
                garrison.min(4 + (v.time / 25.0) as u32) + threat + if enemy_base { 20 } else { 0 }
            }
            Role::Beachhead => 60,
            Role::Colony => threat + if enemy_base { 12 } else { 0 },
        }
    }

    /// Mix weights for a production building, adjusted to what the enemies field.
    fn mix(&self, sim: &Sim, v: &View, domain: Domain) -> Vec<(UnitKind, f32)> {
        let base = match domain {
            Domain::Ground => &self.k.ground_mix,
            Domain::Space => &self.k.ship_mix,
        };
        if !self.prof.adapts {
            return base.clone();
        }
        let enemy_fleet: f32 = v.foes.iter().filter(|f| f.space).map(|f| f.vs_ground + f.vs_space).sum();
        let enemy_ground: f32 = v.foes.iter().filter(|f| !f.space).map(|f| f.vs_ground + f.vs_space).sum::<f32>().max(1.0);
        let heavy = v.foes.iter().filter(|f| f.heavy).map(|f| f.pop).sum::<u32>() as f32;
        let all = v.foes.iter().filter(|f| f.unit.is_some()).map(|f| f.pop).sum::<u32>().max(1) as f32;
        let shields: f32 = v.foes.iter().map(|f| f.shield).sum();
        let hull: f32 = v.foes.iter().map(|f| f.ehp).sum::<f32>().max(1.0);
        let stealth = v.foes.iter().any(|f| f.stealth);
        let capped = v.pop_cap >= POP_LIMIT && v.pop + v.queued_pop >= POP_LIMIT * 3 / 4;
        base.iter()
            .map(|(k, w)| {
                let def = sim.content.unit(*k);
                let mut w = *w;
                if let Some(wp) = &def.weapon {
                    if enemy_fleet > enemy_ground * 0.6 && wp.space {
                        w *= 1.8;
                    }
                    if heavy / all > 0.3 && matches!(wp.kind, cc_core::content::DamageKind::Plasma | cc_core::content::DamageKind::Explosive) {
                        w *= 1.5;
                    }
                    if shields / hull > 0.15 && wp.kind == cc_core::content::DamageKind::Ion {
                        w *= 3.0;
                    }
                }
                if stealth && def.sensors.detect > 0.0 {
                    w += 1.5;
                }
                (*k, w)
            })
            .map(|(k, w)| {
                // Housed out: what counts is strength per population.
                if capped {
                    let st = v.stats.unit(k);
                    let ehp = st.hp + st.shield + st.armor * 15.0;
                    let val = crate::value(st.weapon.as_ref(), ehp, true).max(crate::value(st.weapon.as_ref(), ehp, false));
                    let per_pop = val / sim.content.unit(k).pop.max(1) as f32;
                    (k, w * (per_pop / 20.0).powi(3))
                } else {
                    (k, w)
                }
            })
            .collect()
    }

    /// Keeps every production building busy with the unit the mix lacks most.
    pub(crate) fn train_army(&mut self, sim: &mut Sim, v: &mut View, w: &mut Wallet) {
        let mut army = v.army_pop() + v.buildings.iter().flat_map(|b| b.queue.iter()).filter(|k| Some(**k) != self.k.builder && Some(**k) != self.k.colony_ship).map(|k| sim.content.unit(*k).pop).sum::<u32>();
        if army >= self.prof.army_cap {
            return;
        }
        let ground_mix = self.mix(sim, v, Domain::Ground);
        let ship_mix = self.mix(sim, v, Domain::Space);
        let producers: Vec<EntityId> = v
            .buildings
            .iter()
            .filter(|b| b.finished && b.queue.len() < self.prof.queue)
            .filter(|b| sim.content.building_trains[b.kind as usize].iter().any(|k| ground_mix.iter().chain(&ship_mix).any(|(m, _)| m == k)))
            .map(|b| b.id)
            .collect();
        for bid in producers {
            let Some(b) = v.buildings.iter().find(|b| b.id == bid) else { continue };
            let (planet, bkind) = (b.planet, b.kind);
            let trains = sim.content.building_trains[bkind as usize].clone();
            let space = trains.iter().any(|k| ship_mix.iter().any(|(m, _)| m == k));
            let mix = if space { &ship_mix } else { &ground_mix };
            if !space {
                let role = v.base_on(planet).map(|b| b.role).unwrap_or(Role::Colony);
                let have: u32 = v.units.iter().filter(|u| u.role == UnitRole::Ground && u.planet == Some(planet)).map(|u| u.pop).sum();
                let queued: u32 = v
                    .buildings
                    .iter()
                    .filter(|b| b.planet == planet)
                    .flat_map(|b| b.queue.iter())
                    .filter(|k| sim.content.unit(**k).domain == Domain::Ground && Some(**k) != self.k.builder)
                    .map(|k| sim.content.unit(*k).pop)
                    .sum();
                if have + queued >= self.ground_target(v, planet, role) {
                    continue;
                }
            }
            // Population of each kind we have (and queued) in this domain.
            let domain = if space { Domain::Space } else { Domain::Ground };
            let mut have: Vec<(UnitKind, f32)> = Vec::new();
            for u in v.units.iter().filter(|u| matches!(u.role, UnitRole::Ground | UnitRole::Ship)) {
                if sim.content.unit(u.kind).domain == domain && (space || u.planet == Some(planet)) {
                    add(&mut have, u.kind, u.pop as f32);
                }
            }
            for k in v.buildings.iter().flat_map(|b| b.queue.iter()) {
                if sim.content.unit(*k).domain == domain {
                    add(&mut have, *k, sim.content.unit(*k).pop as f32);
                }
            }
            let options: Vec<(UnitKind, f32)> =
                mix.iter().copied().filter(|(k, w)| *w > 0.0 && trains.contains(k) && sim.missing_unit_tech(self.id, *k).is_none()).collect();
            if options.is_empty() {
                continue;
            }
            let total_w: f32 = options.iter().map(|o| o.1).sum();
            let total_have: f32 = options.iter().map(|(k, _)| get(&have, *k)).sum::<f32>().max(1.0);
            let mut ranked: Vec<(UnitKind, f32)> = options
                .iter()
                .map(|(k, wt)| (*k, wt / total_w - get(&have, *k) / total_have + self.rng.range(0.0, 0.03)))
                .collect();
            ranked.sort_by(|a, b| b.1.total_cmp(&a.1));
            for (kind, _) in ranked {
                let (pop, cost) = (sim.content.unit(kind).pop, sim.content.unit(kind).price());
                // Keep a little housing free for drones and colony ships.
                if Self::pop_room(v) < pop as i64 + 4 || army + pop > self.prof.army_cap {
                    continue;
                }
                if !w.can(planet, &cost) {
                    continue;
                }
                self.cmd(sim, GameCommand::Train { building: bid, kind });
                w.pay(planet, &cost);
                v.queued_pop += pop;
                army += pop;
                if let Some(b) = v.buildings.iter_mut().find(|b| b.id == bid) {
                    b.queue.push(kind);
                }
                break;
            }
        }
    }
}

/// How rich the bot is: 0 normally, up to 4 when resources pile up.
pub(crate) fn wealth(v: &View) -> u32 {
    // Every planet has its own stock; the richest one counts.
    let w = v.stock.iter().map(|s| (s[0] / 2000.0).min(s[1] / 1200.0).min(s[2] / 800.0 + 1.0)).fold(0.0f32, f32::max);
    (w.max(0.0) as u32).min(4)
}

/// Research that answers what the enemies field (stealth, fleets, shields).
fn urgent_techs(db: &cc_core::ContentDb, v: &View) -> Vec<TechKind> {
    let mut out = Vec::new();
    let mut push = |id: &str| {
        if let Some(t) = db.tech_kind(id) {
            out.push(t);
        }
    };
    let enemy_fleet: f32 = v.foes.iter().filter(|f| f.space).map(|f| f.vs_ground + f.vs_space).sum();
    let enemy_ground: f32 = v.foes.iter().filter(|f| f.unit.is_some() && !f.space).map(|f| f.vs_ground).sum();
    if v.foes.iter().any(|f| f.stealth) {
        for id in ["phased_array", "seismic_mapping", "gravimetric_detection"] {
            push(id);
        }
    }
    if enemy_fleet > enemy_ground.max(60.0) {
        push("guided_missiles");
    }
    let shields: f32 = v.foes.iter().map(|f| f.shield).sum();
    let hull: f32 = v.foes.iter().map(|f| f.ehp).sum::<f32>().max(1.0);
    if shields / hull > 0.15 {
        push("lasers");
        push("ion_weapons");
    }
    out
}

fn add(list: &mut Vec<(UnitKind, f32)>, k: UnitKind, x: f32) {
    match list.iter_mut().find(|e| e.0 == k) {
        Some(e) => e.1 += x,
        None => list.push((k, x)),
    }
}

fn get(list: &[(UnitKind, f32)], k: UnitKind) -> f32 {
    list.iter().find(|e| e.0 == k).map(|e| e.1).unwrap_or(0.0)
}
