//! Orders for the army: ground forces per planet, the fleet across the system.
//!
//! Ground units cannot leave their planet, so every planet is its own front: defend what is
//! ours, clear enemy buildings on the same planet when strong enough (invasions land an outpost
//! on enemy planets for this). The fleet defends first, otherwise picks the enemy planet with
//! the best value for its defences, gathers, attacks with focus fire and pulls back when losing.

use std::collections::BTreeMap;

use cc_core::Vec3;
use cc_protocol::{EntityId, GameCommand, Target};
use cc_sim::{Order, Sim};

use crate::{Bot, Fleet, Foe, Mine, Role, UnitRole, View};

/// Ships further than this from the fleet's target are reinforcements.
const REINFORCE_DIST: f32 = 380.0;

impl Bot {
    pub(crate) fn military(&mut self, sim: &mut Sim, v: &mut View) {
        self.command_ground(sim, v);
        self.command_fleet(sim, v);
    }

    /// Error in judging the enemy (Easy over- and underestimates).
    fn misjudge(&mut self) -> f32 {
        1.0 + self.rng.range(-self.prof.misjudge, self.prof.misjudge)
    }

    fn command_ground(&mut self, sim: &mut Sim, v: &View) {
        let mut planets: Vec<u16> = v.units.iter().filter(|u| u.role == UnitRole::Ground).filter_map(|u| u.planet).collect();
        planets.sort_unstable();
        planets.dedup();
        self.ground_attack.retain(|p| planets.contains(p));
        for planet in planets {
            let mine: Vec<&Mine> = v.units.iter().filter(|u| u.role == UnitRole::Ground && u.planet == Some(planet)).collect();
            let my_buildings: Vec<Vec3> = v.buildings.iter().filter(|b| b.planet == planet).map(|b| b.pos).collect();
            // Enemies on (or right above) this planet.
            let center = sim.system.planets[planet as usize].center;
            let radius = sim.system.planets[planet as usize].radius;
            let here: Vec<&Foe> = v
                .foes
                .iter()
                .filter(|f| f.targetable && (f.planet == planet || (f.space && f.pos.distance(center) < radius + 45.0)))
                .collect();
            // 1. Defence: enemy units close to our buildings or soldiers.
            let threats: Vec<&Foe> = here
                .iter()
                .copied()
                .filter(|f| f.unit.is_some())
                .filter(|f| my_buildings.iter().any(|b| b.distance(f.pos) < 75.0) || mine.iter().any(|u| u.pos.distance(f.pos) < 32.0))
                .collect();
            if !threats.is_empty() {
                self.engage(sim, &mine, &threats, 1e9);
                continue;
            }
            // 2. Attack enemy buildings / units on the planet when strong enough.
            let enemy_ground: Vec<&Foe> = here.iter().copied().filter(|f| !f.space).collect();
            let role = v.base_on(planet).map(|b| b.role);
            if !enemy_ground.is_empty() {
                let mine_str: f32 = mine.iter().map(|u| u.vs_ground).sum();
                let enemy_str: f32 = enemy_ground.iter().map(|f| f.vs_ground).sum::<f32>() * self.misjudge();
                let attacking = self.ground_attack.contains(&planet);
                let pop: u32 = mine.iter().map(|u| u.pop).sum();
                let allowed = role == Some(Role::Beachhead) || v.time >= self.prof.first_attack * self.plan.attack_time * 0.6 || role.is_none();
                let ratio = self.prof.attack_ratio;
                let start = allowed && pop >= 6 && mine_str >= enemy_str * ratio;
                let keep = attacking && (!self.prof.retreats || mine_str >= enemy_str * 0.65);
                if start || keep {
                    if !attacking {
                        self.ground_attack.push(planet);
                    }
                    // Fight what is near the army first (defences on the way), then advance.
                    let centroid = mine.iter().map(|u| u.pos).sum::<Vec3>() / mine.len() as f32;
                    let near: Vec<&Foe> = enemy_ground.iter().copied().filter(|f| f.pos.distance(centroid) < 45.0).collect();
                    if near.is_empty() {
                        let next = enemy_ground
                            .iter()
                            .copied()
                            .min_by(|a, b| a.pos.distance(centroid).total_cmp(&b.pos.distance(centroid)))
                            .expect("non-empty");
                        // Advance together: stragglers catch up first.
                        self.engage(sim, &mine, &[next], 1e9);
                    } else {
                        self.engage(sim, &mine, &near, 1e9);
                    }
                    continue;
                }
                self.ground_attack.retain(|p| *p != planet);
            }
            // 3. Rally near our base on this planet.
            let Some(base) = v.base_on(planet) else { continue };
            let p = &sim.system.planets[planet as usize];
            let toward = enemy_ground
                .iter()
                .map(|f| (f.pos - p.center).normalize())
                .next()
                .unwrap_or_else(|| cc_core::geo::offset(base.dir, self.id as f32 * 1.3, 1.0));
            let rally_dir = step_dir(base.dir, toward, 20.0 / p.radius);
            let rally = p.ground(rally_dir);
            let far: Vec<EntityId> = mine
                .iter()
                .filter(|u| u.order == Order::Idle && u.pos.distance(rally) > 22.0)
                .map(|u| u.id)
                .collect();
            if !far.is_empty() {
                self.cmd(sim, GameCommand::Move { units: far, to: Target::Ground { planet, dir: rally_dir.to_array() } });
            }
        }
    }

    /// Gives every unit the best target it can hit. With focus fire, units share targets until
    /// the damage assigned to one is enough to kill it soon.
    fn engage(&mut self, sim: &mut Sim, units: &[&Mine], foes: &[&Foe], reach: f32) {
        let focus = self.prof.focus_fire;
        let mut assigned: BTreeMap<EntityId, f32> = BTreeMap::new();
        let mut orders: BTreeMap<EntityId, Vec<EntityId>> = BTreeMap::new();
        let mut sorted: Vec<&&Mine> = units.iter().collect();
        // Closest units choose first.
        if let Some(f) = foes.first() {
            sorted.sort_by(|a, b| a.pos.distance(f.pos).total_cmp(&b.pos.distance(f.pos)));
        }
        for u in sorted {
            let Some(w) = u.weapon else { continue };
            let ground_unit = u.planet.is_some();
            let mut best: Option<(f32, &Foe)> = None;
            for f in foes {
                if f.space && !w.space || !f.space && !w.ground {
                    continue;
                }
                if ground_unit && !f.space && Some(f.planet) != u.planet {
                    continue;
                }
                let dist = u.pos.distance(f.pos);
                if dist > reach {
                    continue;
                }
                // Danger to us first, then worth; close and wounded targets preferred.
                let shoots_back = if u.planet.is_some() { f.vs_ground } else { f.vs_space };
                let mut score = (f.worth + shoots_back / 40.0) * 100.0 / (dist.max(w.range) - w.range * 0.5 + 15.0) * (1.6 - f.hp_frac * 0.6);
                if focus {
                    let done = assigned.get(&f.id).copied().unwrap_or(0.0);
                    let enough = f.ehp / 4.0;
                    if done > 0.0 && done < enough {
                        score *= 1.8;
                    } else if done >= enough * 1.5 {
                        score *= 0.4;
                    }
                }
                if best.is_none_or(|(s, _)| score > s) {
                    best = Some((score, f));
                }
            }
            let Some((_, f)) = best else { continue };
            *assigned.entry(f.id).or_default() += w.damage / w.cooldown.max(0.05);
            if u.order != Order::Attack(f.id) {
                orders.entry(f.id).or_default().push(u.id);
            }
        }
        for (target, units) in orders {
            self.cmd(sim, GameCommand::Attack { units, target });
        }
    }

    fn command_fleet(&mut self, sim: &mut Sim, v: &View) {
        let ships: Vec<&Mine> = v.units.iter().filter(|u| u.role == UnitRole::Ship && u.weapon.is_some()).collect();
        if ships.is_empty() {
            self.fleet = Fleet::Home;
            return;
        }
        let strength = |list: &[&Mine]| list.iter().map(|u| u.vs_ground.max(u.vs_space)).sum::<f32>();
        let fleet_str = strength(&ships);
        let Some(home) = v.main_base().cloned() else { return };
        let home_planet = &sim.system.planets[home.planet as usize];

        // 1. Defence: anything attacking one of our planets.
        let threats: Vec<&Foe> = v
            .foes
            .iter()
            .filter(|f| f.targetable && f.unit.is_some() && (f.vs_ground > 0.0 || f.vs_space > 0.0))
            .filter(|f| {
                v.bases.iter().any(|b| {
                    let p = &sim.system.planets[b.planet as usize];
                    (f.space && f.pos.distance(p.center) < p.radius + 110.0)
                        || (!f.space && f.planet == b.planet && v.buildings.iter().any(|x| x.planet == b.planet && x.pos.distance(f.pos) < 70.0))
                })
            })
            .collect();
        if !threats.is_empty() {
            let threat: f32 = threats.iter().map(|f| f.vs_space.max(f.vs_ground)).sum();
            let attacking = !matches!(self.fleet, Fleet::Home);
            // A real raid calls the fleet back; a lone fighter is left to the defences.
            if !attacking || threat > fleet_str * 0.35 || !self.prof.retreats {
                self.fleet = Fleet::Home;
                self.engage(sim, &ships, &threats, 1e9);
                return;
            }
        }

        // 2. Offence. A maxed-out army that waits only wastes the money it could rebuild with.
        let army_full = v.army_pop() >= self.prof.army_cap * 9 / 10 || v.pop >= cc_sim::POP_LIMIT - 10;
        if !army_full {
            self.maxed_since = None;
        } else if self.maxed_since.is_none() {
            self.maxed_since = Some(v.time);
        }
        let maxed_for = self.maxed_since.map(|t| v.time - t).unwrap_or(0.0);
        match self.fleet {
            Fleet::Home => {
                let pop: u32 = ships.iter().map(|u| u.pop).sum();
                let ready = v.time >= self.prof.first_attack * self.plan.attack_time && pop >= self.prof.min_wave;
                let need = if maxed_for > 75.0 {
                    0.45
                } else if army_full {
                    0.8
                } else {
                    self.prof.attack_ratio
                };
                let judge = self.misjudge();
                let target = if ready { self.pick_target(sim, v).into_iter().find(|(_, d)| fleet_str >= d * need * judge) } else { None };
                if let Some((planet, _)) = target {
                    {
                        let p = &sim.system.planets[planet as usize];
                        let away = (home_planet.center - p.center).normalize_or(Vec3::Y);
                        let point = p.center + away * (p.radius + 150.0);
                        self.fleet = if self.prof.gathers {
                            Fleet::Gather { planet, point, since: v.time }
                        } else {
                            Fleet::Attack { planet, since: v.time }
                        };
                        return;
                    }
                }
                self.park(sim, &ships, home.planet, home.dir);
            }
            Fleet::Gather { planet, point, since } => {
                if !self.enemy_holds(v, planet) {
                    self.fleet = Fleet::Home;
                    return;
                }
                let near = ships.iter().filter(|u| u.pos.distance(point) < 55.0).count();
                if near * 10 >= ships.len() * 8 || v.time - since > 60.0 {
                    self.fleet = Fleet::Attack { planet, since: v.time };
                    return;
                }
                let go: Vec<EntityId> = ships
                    .iter()
                    .filter(|u| u.pos.distance(point) > 40.0 && !matches!(u.order, Order::Move(_)))
                    .map(|u| u.id)
                    .collect();
                if !go.is_empty() {
                    self.cmd(sim, GameCommand::Move { units: go, to: Target::Space { pos: point.to_array() } });
                }
            }
            Fleet::Attack { planet, since: _ } => {
                let p = &sim.system.planets[planet as usize];
                let foes: Vec<&Foe> = v
                    .foes
                    .iter()
                    .filter(|f| f.targetable && (f.planet == planet || (f.space && f.pos.distance(p.center) < p.radius + 160.0)))
                    .collect();
                if foes.is_empty() {
                    self.fleet = Fleet::Home;
                    return;
                }
                let (front, rest): (Vec<&Mine>, Vec<&Mine>) = ships.iter().partition(|u| u.pos.distance(p.center) < REINFORCE_DIST);
                let local: f32 = foes.iter().map(|f| f.vs_space).sum::<f32>() * self.misjudge();
                let front_str = strength(&front);
                if self.prof.retreats && !front.is_empty() && front_str < local * 0.5 && !army_full {
                    self.fleet = Fleet::Home;
                    self.park(sim, &ships, home.planet, home.dir);
                    return;
                }
                self.engage(sim, &ships.iter().copied().filter(|u| u.pos.distance(p.center) < REINFORCE_DIST || rest.len() >= 3 || !self.prof.gathers).collect::<Vec<_>>(), &foes, 1e9);
                if self.prof.gathers && rest.len() < 3 {
                    self.park(sim, &rest, home.planet, home.dir);
                }
            }
        }
    }

    /// Whether an enemy still has something on this planet.
    fn enemy_holds(&self, v: &View, planet: u16) -> bool {
        v.foes.iter().any(|f| f.planet == planet && f.building.is_some())
    }

    /// Keeps idle ships in low orbit over the home base.
    fn park(&mut self, sim: &mut Sim, ships: &[&Mine], planet: u16, dir: Vec3) {
        let p = &sim.system.planets[planet as usize];
        let spot = p.orbit_point(dir);
        let far: Vec<EntityId> = ships
            .iter()
            .filter(|u| u.pos.distance(spot) > 55.0 && matches!(u.order, Order::Idle | Order::Attack(_)))
            .filter(|u| !matches!(u.order, Order::Attack(_)) || u.pos.distance(spot) > 200.0)
            .map(|u| u.id)
            .collect();
        if !far.is_empty() {
            self.cmd(sim, GameCommand::Move { units: far, to: Target::Ground { planet, dir: dir.to_array() } });
        }
    }

    /// Enemy planets with their defence, the best value for its defence first.
    fn pick_target(&mut self, sim: &Sim, v: &View) -> Vec<(u16, f32)> {
        let home = v.main_base().map(|b| sim.system.planets[b.planet as usize].center).unwrap_or(Vec3::ZERO);
        let mut planets: Vec<u16> = v.foes.iter().filter(|f| f.building.is_some()).map(|f| f.planet).collect();
        planets.sort_unstable();
        planets.dedup();
        let fleets: BTreeMap<u8, f32> = v.foes.iter().filter(|f| f.space).fold(BTreeMap::new(), |mut m, f| {
            *m.entry(f.owner).or_default() += f.vs_space.max(f.vs_ground);
            m
        });
        let mut out: Vec<(f32, u16, f32)> = Vec::new();
        for planet in planets {
            let p = &sim.system.planets[planet as usize];
            let mut defence = 0.0;
            let mut worth = 0.0;
            let mut owners: Vec<u8> = Vec::new();
            for f in &v.foes {
                let on = f.planet == planet;
                let above = f.space && f.pos.distance(p.center) < p.radius + 200.0;
                if on || above {
                    defence += f.vs_space;
                }
                if on && f.building.is_some() {
                    worth += f.cost * if f.core { 2.5 } else { 1.0 };
                    if !owners.contains(&f.owner) {
                        owners.push(f.owner);
                    }
                }
            }
            // Their fleets can come back to help.
            defence += owners.iter().map(|o| fleets.get(o).copied().unwrap_or(0.0)).sum::<f32>() * 0.5;
            // Support our own ground war there.
            if v.base_on(planet).is_some_and(|b| b.role == Role::Beachhead) || self.ground_attack.contains(&planet) {
                worth *= 2.0;
            }
            let score = if self.prof.misjudge > 0.3 {
                // Easy: simply the closest enemy planet.
                -p.center.distance(home)
            } else {
                worth / (defence + 60.0) / (1.0 + p.center.distance(home) / 1400.0)
            };
            out.push((score, planet, defence));
        }
        out.sort_by(|a, b| b.0.total_cmp(&a.0));
        out.into_iter().map(|(_, p, d)| (p, d)).collect()
    }
}

/// `from` moved by `angle` radians towards `to` along the great circle.
fn step_dir(from: Vec3, to: Vec3, angle: f32) -> Vec3 {
    cc_core::geo::step_towards(from, to, angle).0
}
