#![cfg(test)]

use super::*;
use cc_core::settings::{MatchSettings, StartResources};
use cc_core::system;

fn new_sim(players: u8) -> Sim {
    let settings = MatchSettings { seed: 11, start: StartResources::High, ..Default::default() };
    let content = Arc::new(ContentDb::embedded());
    let sys = Arc::new(system::generate(&settings, players as usize));
    let inits: Vec<PlayerInit> = (0..players).map(|i| PlayerInit::new(i, i)).collect();
    Sim::new(content, sys, &settings, &inits)
}

fn run(sim: &mut Sim, seconds: f32) {
    for _ in 0..(seconds * TICK_RATE as f32) as usize {
        sim.step();
    }
}

fn drones(sim: &Sim, owner: PlayerId) -> Vec<EntityId> {
    let k = sim.content.unit_kind("drone").unwrap();
    sim.units.values().filter(|u| u.owner == owner && u.kind == k).map(|u| u.id).collect()
}

fn home(sim: &Sim, slot: u8) -> (u16, Vec3) {
    let p = sim.system.home_of(slot).unwrap();
    (p.id, p.start_dir)
}

/// What a player holds on its home planet.
fn stock(sim: &Sim, player: PlayerId) -> Amounts {
    sim.stock_at(player, home(sim, player).0)
}

/// The command center of a player (the first building it has).
fn core_of(sim: &Sim, player: PlayerId) -> EntityId {
    sim.buildings.values().find(|b| b.owner == player).unwrap().id
}

#[test]
fn start_state() {
    let sim = new_sim(2);
    assert_eq!(sim.buildings.len(), 2);
    assert_eq!(drones(&sim, 0).len(), 4);
    assert_eq!(sim.player(0).unwrap().pop, 4);
    assert_eq!(sim.player(0).unwrap().pop_cap, 10);
}

#[test]
fn drones_walk_on_their_globe() {
    let mut sim = new_sim(1);
    let (planet, start) = home(&sim, 0);
    let ids = drones(&sim, 0);
    // The far side of the planet.
    let goal = -start;
    sim.command(0, GameCommand::Move { units: vec![ids[0]], to: Target::Ground { planet, dir: goal.to_array() } });
    run(&mut sim, 40.0);
    let u = &sim.units[&ids[0]];
    let Loc::Ground { planet: p, dir } = u.loc else { panic!("left the planet") };
    assert_eq!(p, planet);
    assert!(geo::angle_between(dir, goal) < 0.05, "did not arrive");
    assert_eq!(u.order, Order::Idle);
}

#[test]
fn extractor_on_a_far_deposit_mines() {
    let mut sim = new_sim(1);
    let (planet, start) = home(&sim, 0);
    // A deposit on the other half of the globe: the whole planet is usable.
    let dep = sim.system.deposits.iter().find(|d| d.planet == planet && d.dir.dot(start) < -0.3).unwrap().clone();
    let ext = sim.content.building_kind("extractor").unwrap();
    let before = stock(&sim, 0).units(dep.kind.item());
    sim.command(0, GameCommand::Build { builders: drones(&sim, 0), kind: ext, planet, dir: dep.dir.to_array() });
    assert!(sim.buildings.values().any(|b| b.kind == ext && b.deposit == Some(dep.id)));
    run(&mut sim, 90.0);
    let b = sim.buildings.values().find(|b| b.kind == ext).unwrap();
    assert!(b.finished(), "progress {}", b.progress);
    assert!(sim.deposits[dep.id as usize] < dep.amount);
    let after = stock(&sim, 0).units(dep.kind.item());
    assert!(after > before - 75.0, "{before} -> {after}");
}

#[test]
fn placement_rules() {
    let sim = new_sim(1);
    let (planet, start) = home(&sim, 0);
    let hab = sim.content.building_kind("habitat").unwrap();
    let ext = sim.content.building_kind("extractor").unwrap();
    assert!(sim.placement(hab, planet, start).is_err(), "on top of the command center");
    let far = -start;
    let free = (0..200)
        .map(|i| geo::offset(far, i as f32, 0.02 * i as f32))
        .find(|d| sim.placement(hab, planet, *d).is_ok());
    assert!(free.is_some());
    assert!(sim.placement(ext, planet, free.unwrap()).is_err(), "extractor away from deposits");
}

#[test]
fn training_and_housing() {
    let mut sim = new_sim(1);
    let cc = *sim.buildings.keys().next().unwrap();
    let drone = sim.content.unit_kind("drone").unwrap();
    for _ in 0..5 {
        sim.command(0, GameCommand::Train { building: cc, kind: drone });
    }
    assert_eq!(sim.buildings[&cc].queue.len(), 5);
    sim.command(0, GameCommand::Train { building: cc, kind: drone });
    assert_eq!(sim.buildings[&cc].queue.len(), 5, "queue limit");
    run(&mut sim, 70.0);
    // 4 + 5 drones would fit 10 housing.
    assert_eq!(drones(&sim, 0).len(), 9);
}

#[test]
fn colony_ship_founds_an_outpost() {
    let mut sim = new_sim(2);
    let ship_kind = sim.content.unit_kind("colony_ship").unwrap();
    let outpost = sim.content.building_kind("outpost").unwrap();
    let neutral = sim.system.planets.iter().find(|p| p.home.is_none()).unwrap().clone();
    let (home_id, start) = home(&sim, 0);
    let pos = sim.system.planets[home_id as usize].orbit_point(start);
    let ship = sim.spawn_unit(0, ship_kind, Loc::Space { pos });
    // A free spot on the neutral planet.
    let dir = (0..400)
        .map(|i| geo::offset(Vec3::Y, i as f32 * 0.7, 0.01 * i as f32))
        .find(|d| sim.placement(outpost, neutral.id, *d).is_ok())
        .unwrap();
    sim.command(0, GameCommand::Build { builders: vec![ship], kind: outpost, planet: neutral.id, dir: dir.to_array() });
    run(&mut sim, 120.0);
    assert!(!sim.units.contains_key(&ship), "ship used up");
    let b = sim.buildings.values().find(|b| b.kind == outpost).expect("outpost founded");
    assert_eq!(b.planet, neutral.id);
    assert!(b.finished());
    // The ship's starter cargo is the new planet's first stock (plus a little income).
    let cargo = &sim.content.unit(ship_kind).cargo.amounts;
    assert!(!cargo.is_empty());
    let stock = sim.stock_at(0, neutral.id);
    assert!(stock.get(0) >= cargo.get(0) && stock.get(1) >= cargo.get(1), "{stock:?}");
    assert!(sim.stock_at(1, neutral.id).is_empty(), "the other player has nothing there");
}

#[test]
fn ships_fly_around_planets() {
    let mut sim = new_sim(2);
    let fighter = sim.content.unit_kind("fighter").unwrap();
    let a = &sim.system.planets[0];
    let b = sim.system.planets.iter().find(|p| p.id != 0).unwrap().clone();
    // Start on the far side of planet 0 so the straight line crosses it.
    let away = (a.center - b.center).normalize();
    let start = a.center + away * (a.radius + 25.0);
    let ship = sim.spawn_unit(0, fighter, Loc::Space { pos: start });
    sim.command(0, GameCommand::Move { units: vec![ship], to: Target::Ground { planet: b.id, dir: [0.0, 1.0, 0.0] } });
    let a = sim.system.planets[0].clone();
    for _ in 0..(120 * TICK_RATE) {
        sim.step();
        let pos = sim.world_pos(sim.units[&ship].loc);
        assert!(pos.distance(a.center) > a.radius, "flew through the planet");
    }
    let pos = sim.world_pos(sim.units[&ship].loc);
    assert!(pos.distance(b.orbit_point(Vec3::Y)) < 3.0, "arrived");
}

#[test]
fn combat_and_victory() {
    let mut sim = new_sim(2);
    let bomber = sim.content.unit_kind("bomber").unwrap();
    let (enemy_home, enemy_start) = home(&sim, 1);
    let pos = sim.system.planets[enemy_home as usize].orbit_point(enemy_start);
    let cc = sim.buildings.values().find(|b| b.owner == 1).unwrap().id;
    let mut fleet = Vec::new();
    for i in 0..12 {
        fleet.push(sim.spawn_unit(0, bomber, Loc::Space { pos: pos + Vec3::X * i as f32 * 3.0 }));
    }
    sim.command(0, GameCommand::Attack { units: fleet, target: cc });
    for _ in 0..(200 * TICK_RATE) {
        sim.step();
        if sim.winner.is_some() {
            break;
        }
    }
    assert!(!sim.buildings.contains_key(&cc), "command center destroyed");
    assert_eq!(sim.winner, Some(Some(0)));
    assert!(sim.player(1).unwrap().defeated);
}

#[test]
fn snapshot_contains_everything() {
    let mut sim = new_sim(2);
    run(&mut sim, 1.0);
    let s = sim.snapshot();
    assert_eq!(s.players.len(), 2);
    // 4 drones + the personal ship each.
    assert_eq!(s.units.len(), 10);
    assert_eq!(s.buildings.len(), 2);
}

/// A finished building of `owner` on its home planet, `dist` metres from the start.
fn place(sim: &mut Sim, owner: PlayerId, id: &str, az: f32, dist: f32) -> EntityId {
    let kind = sim.content.building_kind(id).unwrap();
    let (planet, start) = home(sim, owner);
    let r = sim.system.planets[planet as usize].radius;
    let dir = geo::offset(start, az, dist / r);
    let b = sim.spawn_building(owner, kind, planet, dir, None);
    let st = sim.stats_of(owner).building(kind).clone();
    let b2 = sim.buildings.get_mut(&b).unwrap();
    b2.progress = 1.0;
    b2.hp = st.hp;
    b2.shield = st.shield;
    b
}

fn ground_unit(sim: &mut Sim, owner: PlayerId, id: &str, planet: u16, dir: Vec3) -> EntityId {
    let kind = sim.content.unit_kind(id).unwrap();
    sim.spawn_unit(owner, kind, Loc::Ground { planet, dir })
}

#[test]
fn research_unlocks_units_and_buildings() {
    let mut sim = new_sim(1);
    let lab = place(&mut sim, 0, "research_lab", 1.0, 20.0);
    place(&mut sim, 0, "factory", 3.0, 22.0);
    let robotics = sim.content.tech_kind("robotics").unwrap();
    let bay = sim.content.building_kind("robotics_bay").unwrap();
    let (planet, start) = home(&sim, 0);
    let site = (0..300)
        .map(|i| geo::offset(-start, i as f32 * 0.7, 0.01 * i as f32))
        .find(|d| sim.placement(bay, planet, *d).is_ok())
        .unwrap();
    // Locked before the research.
    sim.command(0, GameCommand::Build { builders: drones(&sim, 0), kind: bay, planet, dir: site.to_array() });
    assert!(!sim.buildings.values().any(|b| b.kind == bay));
    let before = stock(&sim, 0).clone();
    sim.command(0, GameCommand::Research { building: lab, tech: robotics });
    assert_eq!(sim.buildings[&lab].research, vec![robotics]);
    assert!(stock(&sim, 0).get(0) < before.get(0), "paid");
    sim.command(0, GameCommand::Research { building: lab, tech: robotics });
    assert_eq!(sim.buildings[&lab].research.len(), 1, "no double research");
    let t = sim.content.tech(robotics).time;
    run(&mut sim, t + 1.0);
    assert!(sim.has_tech(0, robotics));
    assert!(sim.snapshot().players[0].techs.contains(&robotics));
    sim.command(0, GameCommand::Build { builders: drones(&sim, 0), kind: bay, planet, dir: site.to_array() });
    assert!(sim.buildings.values().any(|b| b.kind == bay), "unlocked");
}

#[test]
fn research_prerequisites_queue_and_refund() {
    let mut sim = new_sim(1);
    let lab = place(&mut sim, 0, "research_lab", 1.0, 20.0);
    let other = place(&mut sim, 0, "research_lab", 3.0, 22.0);
    let du = sim.content.tech_kind("depleted_uranium").unwrap();
    let ballistics = sim.content.tech_kind("ballistics").unwrap();
    sim.command(0, GameCommand::Research { building: lab, tech: du });
    assert!(sim.buildings[&lab].research.is_empty(), "prerequisite missing");
    // Chained in the same lab is fine, in another lab it has to wait for the result.
    sim.command(0, GameCommand::Research { building: lab, tech: ballistics });
    sim.command(0, GameCommand::Research { building: other, tech: du });
    assert!(sim.buildings[&other].research.is_empty());
    sim.command(0, GameCommand::Research { building: lab, tech: du });
    assert_eq!(sim.buildings[&lab].research, vec![ballistics, du]);
    let held = stock(&sim, 0);
    sim.command(0, GameCommand::CancelResearch { building: lab });
    let refunded = stock(&sim, 0).clone();
    assert_eq!(refunded.get(0), held.get(0) + sim.content.tech(du).cost.amounts.get(0));
    let t = sim.content.tech(ballistics).time;
    run(&mut sim, t + 1.0);
    assert!(sim.has_tech(0, ballistics) && !sim.has_tech(0, du));
}

#[test]
fn upgrades_raise_stats_and_heal_the_difference() {
    let mut sim = new_sim(1);
    let cc = *sim.buildings.keys().next().unwrap();
    let hp = sim.buildings[&cc].hp;
    let t = sim.content.tech_kind("reinforced_structures").unwrap();
    sim.complete_research(0, t);
    assert!((sim.buildings[&cc].hp - hp * 1.25).abs() < 1.0, "{} -> {}", hp, sim.buildings[&cc].hp);
    let ext = sim.content.building_kind("extractor").unwrap();
    let drills = sim.content.tech_kind("deep_core_drills").unwrap();
    let base = sim.stats_of(0).building(ext).rate;
    sim.complete_research(0, drills);
    assert!(sim.stats_of(0).building(ext).rate > base);
}

#[test]
fn armour_and_shields_soak_damage() {
    let mut sim = new_sim(2);
    let (planet, start) = home(&sim, 0);
    let r = sim.system.planets[planet as usize].radius;
    // Troopers against a bare turret and against a bunker: armour makes the difference.
    let turret = place(&mut sim, 0, "turret", 0.5, 25.0);
    let bunker = place(&mut sim, 0, "bunker", 2.5, 25.0);
    for (b, az) in [(turret, 0.5_f32), (bunker, 2.5)] {
        let dir = geo::offset(start, az, 37.0 / r);
        for i in 0..3 {
            let u = ground_unit(&mut sim, 1, "trooper", planet, geo::offset(dir, i as f32 * 2.0, 2.0 / r));
            sim.units.get_mut(&u).unwrap().hp = 1e6;
            sim.command(1, GameCommand::Attack { units: vec![u], target: b });
        }
    }
    // Keep the defences from shooting back.
    for b in [turret, bunker] {
        sim.buildings.get_mut(&b).unwrap().cooldown = 1e9;
    }
    let (t0, b0) = (sim.buildings[&turret].hp, sim.buildings[&bunker].hp);
    run(&mut sim, 20.0);
    let lost_turret = t0 - sim.buildings[&turret].hp;
    let lost_bunker = b0 - sim.buildings[&bunker].hp;
    assert!(lost_turret > 0.0 && lost_bunker > 0.0);
    assert!(lost_bunker < lost_turret * 0.6, "bunker {lost_bunker} vs turret {lost_turret}");

    // A shield takes hits first and recharges after a pause.
    let shield_gen = place(&mut sim, 0, "shield_generator", 4.0, 25.0);
    run(&mut sim, 25.0);
    let s = sim.buildings[&shield_gen].shield;
    assert!(s > 100.0, "aura shield charged: {s}");
    sim.apply_hits(&[Hit { target: shield_gen, damage: 50.0, kind: DamageKind::Kinetic }]);
    let hp = sim.buildings[&shield_gen].hp;
    assert_eq!(sim.buildings[&shield_gen].shield, s - 50.0);
    run(&mut sim, 1.0);
    assert_eq!(sim.buildings[&shield_gen].hp, hp, "hull untouched");
    assert!(sim.buildings[&shield_gen].shield <= s - 50.0 + 1e-3, "no recharge yet");
    run(&mut sim, 5.0);
    assert!(sim.buildings[&shield_gen].shield > s - 50.0, "recharging");
    // Ion damage tears shields down much faster.
    let before = sim.buildings[&shield_gen].shield;
    sim.apply_hits(&[Hit { target: shield_gen, damage: 20.0, kind: DamageKind::Ion }]);
    assert!(before - sim.buildings[&shield_gen].shield > 40.0);
}

#[test]
fn splash_hits_neighbours() {
    let mut sim = new_sim(2);
    let (planet, start) = home(&sim, 1);
    let r = sim.system.planets[planet as usize].radius;
    let far = -start;
    let a = ground_unit(&mut sim, 1, "trooper", planet, far);
    let b = ground_unit(&mut sim, 1, "trooper", planet, geo::offset(far, 0.0, 1.6 / r));
    let c = ground_unit(&mut sim, 1, "trooper", planet, geo::offset(far, 1.0, 12.0 / r));
    let mortar = ground_unit(&mut sim, 0, "artillery", planet, geo::offset(far, 3.0, 40.0 / r));
    sim.command(0, GameCommand::Attack { units: vec![mortar], target: a });
    // The troopers stay put (no weapons range) for the test.
    for id in [a, b, c] {
        sim.units.get_mut(&id).unwrap().cooldown = 1e9;
    }
    run(&mut sim, 0.5);
    let full = sim.content.unit(sim.units[&a].kind).hp;
    assert!(sim.units[&a].hp < full);
    assert!(sim.units[&b].hp < full, "splash");
    assert_eq!(sim.units[&c].hp, full, "out of the blast");
}

#[test]
fn stealth_needs_a_detector() {
    let mut sim = new_sim(2);
    let (planet, start) = home(&sim, 0);
    let r = sim.system.planets[planet as usize].radius;
    let turret = place(&mut sim, 0, "turret", 1.0, 30.0);
    let tdir = geo::offset(start, 1.0, 30.0 / r);
    let ghost = ground_unit(&mut sim, 1, "infiltrator", planet, geo::offset(tdir, 0.0, 10.0 / r));
    let full = sim.units[&ghost].hp;
    run(&mut sim, 3.0);
    assert_eq!(sim.units[&ghost].hp, full, "the turret cannot see it");
    assert!(!sim.targetable_by(ghost, 0));
    sim.command(0, GameCommand::Attack { units: drones(&sim, 0), target: ghost });
    // A gravimetric beacon next to the turret reveals it.
    place(&mut sim, 0, "gravimetric_beacon", 1.3, 34.0);
    run(&mut sim, 3.0);
    assert!(sim.targetable_by(ghost, 0));
    assert!(sim.units.get(&ghost).is_none_or(|u| u.hp < full), "shot once detected");
    let _ = turret;
}

#[test]
fn firing_reveals_a_stealthed_unit() {
    let mut sim = new_sim(2);
    let (planet, start) = home(&sim, 0);
    let r = sim.system.planets[planet as usize].radius;
    let ghost = ground_unit(&mut sim, 1, "infiltrator", planet, geo::offset(start, 0.0, 14.0 / r));
    let cc = sim.buildings.values().find(|b| b.owner == 0).unwrap().id;
    sim.command(1, GameCommand::Attack { units: vec![ghost], target: cc });
    for _ in 0..40 {
        sim.step();
        if sim.units[&ghost].revealed > 0.0 {
            break;
        }
    }
    assert!(sim.targetable_by(ghost, 0), "fired, so it can be shot back");
}

#[test]
fn repair_aura_mends() {
    let mut sim = new_sim(1);
    let (planet, start) = home(&sim, 0);
    let r = sim.system.planets[planet as usize].radius;
    let tank = ground_unit(&mut sim, 0, "tank", planet, geo::offset(start, 2.0, 20.0 / r));
    sim.units.get_mut(&tank).unwrap().hp = 50.0;
    run(&mut sim, 2.0);
    assert_eq!(sim.units[&tank].hp, 50.0, "no self-repair without research");
    ground_unit(&mut sim, 0, "repair_bot", planet, geo::offset(start, 2.0, 24.0 / r));
    run(&mut sim, 5.0);
    assert!(sim.units[&tank].hp > 70.0, "{}", sim.units[&tank].hp);
}

#[test]
fn sensors_for_fog_of_war() {
    let mut sim = new_sim(1);
    let radar = place(&mut sim, 0, "radar_station", 1.0, 20.0);
    let (_, _, s) = sim.sensors_of(radar).unwrap();
    assert!(s.radar > s.sight && s.sight > 0.0);
    let t = sim.content.tech_kind("phased_array").unwrap();
    sim.complete_research(0, t);
    let (_, _, upgraded) = sim.sensors_of(radar).unwrap();
    assert!(upgraded.radar > s.radar);
}

#[test]
fn first_person_avatar_spawns_moves_and_dies() {
    let mut sim = new_sim(2);
    let (planet, start) = home(&sim, 0);
    let r = sim.system.planets[planet as usize].radius;
    // Enter: the avatar stands next to the command centre.
    sim.command(0, GameCommand::EnterFirstPerson { planet });
    let id = sim.player(0).unwrap().avatar.expect("avatar spawned");
    let Loc::Ground { planet: p, dir } = sim.units[&id].loc else { panic!("not on the ground") };
    assert_eq!(p, planet);
    assert!(sim.system.planets[planet as usize].arc(dir, start) < 12.0, "spawned at the base");
    assert_eq!(sim.snapshot().players[0].avatar, Some(id));
    // Entering again does not make a second one; it takes no orders and needs no housing.
    sim.command(0, GameCommand::EnterFirstPerson { planet });
    assert_eq!(sim.player(0).unwrap().avatar, Some(id));
    sim.command(0, GameCommand::Move { units: vec![id], to: Target::Ground { planet, dir: (-start).to_array() } });
    assert_eq!(sim.units[&id].order, Order::Idle);
    run(&mut sim, 0.5);
    assert_eq!(sim.player(0).unwrap().pop, 4);
    // A short step is taken as is, a teleport only as far as it could have sprinted.
    let near = geo::offset(dir, 0.0, 1.0 / r);
    sim.command(0, GameCommand::AvatarMove { dir: near.to_array() });
    let Loc::Ground { dir: now, .. } = sim.units[&id].loc else { panic!() };
    assert!(geo::angle_between(now, near) < 1e-4);
    sim.command(0, GameCommand::AvatarMove { dir: (-start).to_array() });
    let Loc::Ground { dir: after, .. } = sim.units[&id].loc else { panic!() };
    let max = sim.content.unit(sim.units[&id].kind).speed * AVATAR_STEP_SECS + 2.0;
    assert!(geo::angle_between(now, after) * r <= max + 0.01, "teleported");
    // Leave: removed. Enter again: a fresh one at the base.
    sim.command(0, GameCommand::LeaveFirstPerson);
    assert!(sim.player(0).unwrap().avatar.is_none() && !sim.units.contains_key(&id));
    sim.command(0, GameCommand::EnterFirstPerson { planet });
    let id = sim.player(0).unwrap().avatar.unwrap();
    // Dying sends the player back to command mode.
    sim.units.get_mut(&id).unwrap().hp = 0.0;
    sim.step();
    assert!(sim.player(0).unwrap().avatar.is_none());
    assert!(sim.take_notices().iter().any(|(p, t)| *p == 0 && t.contains("killed")));
}

/// A stick lies near every base, the bag starts empty.
fn stick(sim: &Sim) -> ItemKind {
    sim.content.items.iter().position(|d| d.portable.is_some() && d.scatter > 0).expect("a scattered item") as ItemKind
}

#[test]
fn items_lie_around_the_base_and_can_be_picked_up_held_and_thrown() {
    let mut sim = new_sim(2);
    let (planet, _) = home(&sim, 0);
    let r = sim.system.planets[planet as usize].radius;
    let stick = stick(&sim);
    let content = sim.content.clone();
    let per_player = content.item(stick).scatter as usize;
    let sticks = sim.piles.values().filter(|p| p.items.items.get(stick) > 0).count();
    assert!((per_player..=2 * per_player).contains(&sticks), "sticks around both bases");
    let rifle = sim.content.item_kind("rifle").unwrap();
    assert!(sim.piles.values().any(|p| p.items.items.get(rifle) > 0), "a rifle lies near a base");
    assert!(sim.player(0).unwrap().bag.items.is_empty());

    // Nothing works without a walking avatar.
    let (&pile, _) = sim.piles.iter().find(|(_, p)| p.planet == planet).unwrap();
    sim.command(0, GameCommand::Pickup { pile });
    assert!(sim.piles.contains_key(&pile));

    sim.command(0, GameCommand::EnterFirstPerson { planet });
    let me = sim.player(0).unwrap().avatar.unwrap();
    // Too far away: refused with a notice, the pile stays.
    sim.command(0, GameCommand::AvatarMove { dir: (-sim.piles[&pile].dir).to_array() });
    sim.command(0, GameCommand::Pickup { pile });
    assert!(sim.piles.contains_key(&pile));
    assert!(sim.take_notices().iter().any(|(p, t)| *p == 0 && t.contains("far")));

    // Teleport next to it (the test moves the unit directly) and pick it up: it goes into the
    // empty hand as well.
    let at = sim.piles[&pile].dir;
    sim.units.get_mut(&me).unwrap().loc = Loc::Ground { planet, dir: geo::offset(at, 0.0, 1.0 / r) };
    sim.command(0, GameCommand::Pickup { pile });
    assert!(!sim.piles.contains_key(&pile), "the pile is gone");
    let p = sim.player(0).unwrap();
    assert_eq!(p.bag.items.get(stick), MILLI as u64);
    assert_eq!(p.hand, Some(stick));
    let snap = sim.snapshot();
    assert_eq!(snap.players[0].hand, Some(stick));
    assert_eq!(snap.players[0].bag.items.get(stick), MILLI as u64);
    assert_eq!(snap.piles.len(), sim.piles.len());

    // Holding something the bag does not contain is refused; an empty hand is fine.
    sim.command(0, GameCommand::Hold { item: Some(0) });
    assert_eq!(sim.player(0).unwrap().hand, Some(stick));
    sim.command(0, GameCommand::Hold { item: None });
    assert_eq!(sim.player(0).unwrap().hand, None);
    sim.command(0, GameCommand::Hold { item: Some(stick) });
    assert_eq!(sim.player(0).unwrap().hand, Some(stick));

    // Throwing it far away lands it no farther than DROP_RANGE; the hand empties.
    let before = sim.piles.len();
    let Loc::Ground { dir: here, .. } = sim.units[&me].loc else { panic!() };
    sim.command(0, GameCommand::Drop { item: stick, amount: MILLI as u64, dir: (-here).to_array() });
    assert_eq!(sim.piles.len(), before + 1);
    let thrown = sim.piles.values().last().unwrap();
    assert!(geo::angle_between(thrown.dir, here) * r <= DROP_RANGE + 0.01, "thrown too far");
    assert_eq!(thrown.items.items.get(stick), MILLI as u64);
    let p = sim.player(0).unwrap();
    assert!(p.bag.items.is_empty() && p.hand.is_none());
    // Dropping what is not there changes nothing.
    sim.command(0, GameCommand::Drop { item: stick, amount: MILLI as u64, dir: here.to_array() });
    assert_eq!(sim.piles.len(), before + 1);
}

#[test]
fn a_full_bag_takes_what_fits_and_leaves_the_rest() {
    let mut sim = new_sim(1);
    let (planet, _) = home(&sim, 0);
    let r = sim.system.planets[planet as usize].radius;
    let stick = stick(&sim);
    let mass = sim.content.item(stick).mass;
    sim.command(0, GameCommand::EnterFirstPerson { planet });
    let me = sim.player(0).unwrap().avatar.unwrap();
    let Loc::Ground { dir: here, .. } = sim.units[&me].loc else { panic!() };
    // The bag holds three sticks at most.
    sim.player_mut(0).unwrap().bag.max_mass = Some(mass * 3);
    let mut items = Inventory::default();
    items.items.add(stick, 5 * MILLI as u64);
    let pile = sim.spawn_pile(planet, geo::offset(here, 0.0, 1.0 / r), items);
    sim.command(0, GameCommand::Pickup { pile });
    assert_eq!(sim.player(0).unwrap().bag.items.get(stick), 3 * MILLI as u64);
    assert_eq!(sim.piles[&pile].items.items.get(stick), 2 * MILLI as u64, "the rest stays");
    assert!(sim.take_notices().iter().any(|(_, t)| t.contains("full")));
}

#[test]
fn enemies_shoot_at_an_avatar() {
    let mut sim = new_sim(2);
    let (planet, start) = home(&sim, 0);
    sim.command(0, GameCommand::EnterFirstPerson { planet });
    let id = sim.player(0).unwrap().avatar.unwrap();
    let r = sim.system.planets[planet as usize].radius;
    // Away from the base, an enemy trooper a few metres further out: the avatar is its only target.
    sim.units.get_mut(&id).unwrap().loc = Loc::Ground { planet, dir: geo::offset(start, 0.0, 40.0 / r) };
    let trooper = sim.content.unit_kind("trooper").unwrap();
    sim.spawn_unit(1, trooper, Loc::Ground { planet, dir: geo::offset(start, 0.0, 46.0 / r) });
    let hp = sim.units[&id].hp;
    run(&mut sim, 3.0);
    assert!(sim.units.get(&id).is_none_or(|u| u.hp < hp), "the avatar is a target");
}
#[test]
fn personal_ship_boards_flies_lands_and_is_lost() {
    let mut sim = new_sim(2);
    let (planet, _) = home(&sim, 0);
    let pad = sim.system.landing_pad(0).unwrap();
    let p = sim.system.planets[planet as usize].clone();
    // Every player starts with a ship parked over the pad; the pad cannot be built on.
    let ship = sim.player(0).unwrap().ship.expect("ship on the pad");
    let Loc::Space { pos } = sim.units[&ship].loc else { panic!("ships fly") };
    assert!(pos.distance(p.center + pad.dir * pad.top) < 3.0);
    let turret = sim.content.building_kind("turret").unwrap();
    assert!(sim.placement(turret, planet, pad.dir).is_err());
    assert_eq!(sim.snapshot().players[0].ship, Some(ship));
    // It takes no orders. Boarding needs the avatar next to it.
    sim.command(0, GameCommand::Move { units: vec![ship], to: Target::Space { pos: [0.0, 500.0, 0.0] } });
    assert_eq!(sim.units[&ship].order, Order::Idle);
    sim.command(0, GameCommand::EnterFirstPerson { planet });
    let avatar = sim.player(0).unwrap().avatar.unwrap();
    sim.units.get_mut(&avatar).unwrap().loc = Loc::Ground { planet, dir: geo::offset(pad.dir, 0.0, 30.0 / p.radius) };
    sim.command(0, GameCommand::Board);
    assert!(!sim.player(0).unwrap().piloting, "too far away");
    sim.units.get_mut(&avatar).unwrap().loc = Loc::Ground { planet, dir: pad.dir };
    sim.command(0, GameCommand::Board);
    assert!(sim.player(0).unwrap().piloting && !sim.units.contains_key(&avatar));
    // Flying: short hops are taken, a teleport only as far as the ship could fly.
    let up = pos + pad.dir * 10.0;
    sim.command(0, GameCommand::ShipMove { pos: up.to_array() });
    let Loc::Space { pos: now } = sim.units[&ship].loc else { panic!() };
    assert!(now.distance(up) < 1e-3);
    sim.command(0, GameCommand::ShipMove { pos: [5000.0, 0.0, 0.0] });
    let Loc::Space { pos: far } = sim.units[&ship].loc else { panic!() };
    let max = sim.content.unit(sim.units[&ship].kind).speed * AVATAR_STEP_SECS + 3.0;
    assert!(far.distance(now) <= max + 0.01, "teleported");
    // High up the pilot cannot step out; landed somewhere else on the planet they can.
    sim.units.get_mut(&ship).unwrap().loc = Loc::Space { pos: pos + pad.dir * 60.0 };
    sim.command(0, GameCommand::Disembark);
    assert!(sim.player(0).unwrap().piloting, "not landed");
    let elsewhere = geo::offset(pad.dir, 1.0, 50.0 / p.radius);
    sim.units.get_mut(&ship).unwrap().loc = Loc::Space { pos: p.surface(elsewhere) + elsewhere * 1.5 };
    sim.command(0, GameCommand::Disembark);
    let avatar = sim.player(0).unwrap().avatar.expect("stepped out");
    let Loc::Ground { dir, .. } = sim.units[&avatar].loc else { panic!() };
    assert!(p.arc(dir, elsewhere) < 0.5 && !sim.player(0).unwrap().piloting);
    // Shot down while flying: back to command; entering first person again brings a new ship.
    sim.command(0, GameCommand::Board);
    assert!(sim.player(0).unwrap().piloting);
    sim.units.get_mut(&ship).unwrap().hp = 0.0;
    sim.step();
    assert!(!sim.player(0).unwrap().piloting && sim.player(0).unwrap().ship.is_none());
    assert!(sim.take_notices().iter().any(|(pl, t)| *pl == 0 && t.contains("shot down")));
    sim.command(0, GameCommand::EnterFirstPerson { planet });
    let new_ship = sim.player(0).unwrap().ship.expect("replaced");
    assert_ne!(new_ship, ship);
}
#[test]
fn a_habitat_on_a_gas_giant_houses_fewer_than_at_home() {
    let (settings, sys, giant) = (0..50)
        .find_map(|seed| {
            let settings = MatchSettings { seed, size: cc_core::settings::SystemSize::Huge, ..Default::default() };
            let sys = system::generate(&settings, 1);
            let giant = sys.planets.iter().find(|p| p.biome == system::Biome::GasGiant)?.id;
            Some((settings, Arc::new(sys), giant))
        })
        .expect("a seed with a gas giant");
    let content = Arc::new(ContentDb::embedded());
    let mut sim = Sim::new(content, sys, &settings, &[PlayerInit::new(0, 0)]);
    let habitat = sim.content.building_kind("habitat").unwrap();
    let (home, start) = home(&sim, 0);
    let cap = sim.player(0).unwrap().pop_cap;
    for (planet, dir) in [(home, geo::offset(start, 1.0, 0.3)), (giant, Vec3::Y)] {
        let id = sim.spawn_building(0, habitat, planet, dir, None);
        sim.buildings.get_mut(&id).unwrap().progress = 1.0;
    }
    sim.update_population();
    // 10 at home (Terran), 10 × 0.3 = 3 on the gas giant.
    assert_eq!(sim.player(0).unwrap().pop_cap, cap + 10 + 3);
}

#[test]
fn the_start_stock_lives_in_the_command_center_of_its_planet() {
    let sim = new_sim(2);
    let (planet, _) = home(&sim, 0);
    assert_eq!(sim.buildings[&core_of(&sim, 0)].items.items.units(0), 2000.0, "High start: 2000 metal");
    assert_eq!(stock(&sim, 0).units(0), 2000.0);
    let other = sim.system.planets.iter().find(|p| p.id != planet).unwrap().id;
    assert!(sim.stock_at(0, other).is_empty(), "nothing on another planet");
    assert!(sim.stock_at(1, planet).is_empty(), "and nothing of the enemy on mine");
}

#[test]
fn costs_are_paid_from_the_planet_where_they_are_spent() {
    let mut sim = new_sim(1);
    let (planet, _) = home(&sim, 0);
    let other = sim.system.planets.iter().find(|p| p.id != planet).unwrap().id;
    let cost = sim.content.unit(sim.content.unit_kind("drone").unwrap()).price();
    assert!(!sim.pay(0, other, cost.clone()), "no stock on that planet");
    assert!(sim.take_notices().iter().any(|(p, t)| *p == 0 && t.contains("Not enough")));
    let before = stock(&sim, 0);
    assert!(sim.pay(0, planet, cost.clone()));
    assert_eq!(stock(&sim, 0).get(0), before.get(0) - cost.get(0));
    // A refund goes back to the same planet, never to another.
    sim.refund(0, planet, cost.clone(), 1.0);
    assert_eq!(stock(&sim, 0).get(0), before.get(0));
    assert!(sim.stock_at(0, other).is_empty());
}

#[test]
fn storage_is_limited_and_a_warehouse_adds_room() {
    let mut sim = new_sim(1);
    let content = sim.content.clone();
    let (metal, gas) = (0, 2);
    let cc = core_of(&sim, 0);
    let cap = sim.buildings[&cc].items.max_mass.unwrap();
    // Fill the command center with metal: it stops at the capacity.
    let b = sim.buildings.get_mut(&cc).unwrap();
    let put = b.items.deposit(&content.items, metal, 100_000 * MILLI as u64);
    assert!(put < 100_000 * MILLI as u64);
    assert_eq!(b.items.mass(&content.items), cap);
    // A full storage takes no more income, so nothing is made out of thin air.
    let full = stock(&sim, 0).get(metal);
    run(&mut sim, 5.0);
    assert_eq!(stock(&sim, 0).get(metal), full);
    // A warehouse takes the overflow; a tank does not take solid goods, only gas.
    let wh = place(&mut sim, 0, "warehouse", 2.0, 20.0);
    let tank = place(&mut sim, 0, "tank", 4.0, 20.0);
    assert_eq!(sim.buildings[&tank].items.free_for(&content.items, metal), 0);
    assert!(sim.buildings[&tank].items.free_for(&content.items, gas) > 0);
    run(&mut sim, 5.0);
    assert!(stock(&sim, 0).get(metal) > full, "income flows again");
    assert!(sim.buildings[&wh].items.items.get(metal) > 0, "into the warehouse");
    assert_eq!(sim.buildings[&cc].items.mass(&content.items), cap, "the command center stays full");
}

#[test]
fn an_unfinished_storage_building_holds_no_stock() {
    let mut sim = new_sim(1);
    let (planet, _) = home(&sim, 0);
    let before = stock(&sim, 0);
    let wh = sim.content.building_kind("warehouse").unwrap();
    let (_, start) = home(&sim, 0);
    let id = sim.spawn_building(0, wh, planet, geo::offset(start, 1.0, 30.0 / sim.system.planets[planet as usize].radius), None);
    assert_eq!(sim.stores(0, planet), vec![core_of(&sim, 0)], "only the finished command center");
    sim.buildings.get_mut(&id).unwrap().items.items.add(0, 5 * MILLI as u64);
    assert_eq!(stock(&sim, 0), before, "what is in a building site does not count");
}

#[test]
fn the_avatar_moves_items_between_bag_and_storage() {
    let mut sim = new_sim(2);
    let (planet, _) = home(&sim, 0);
    let metal = 0;
    let cc = core_of(&sim, 0);
    let enemy_cc = core_of(&sim, 1);
    let mine = |sim: &Sim| sim.buildings[&cc].items.items.get(metal);
    let start = mine(&sim);
    let unit = MILLI as u64;

    // Nothing works without a walking avatar.
    sim.command(0, GameCommand::Withdraw { building: cc, item: metal, amount: 5 * unit });
    assert_eq!(mine(&sim), start);
    sim.command(0, GameCommand::EnterFirstPerson { planet });
    let me = sim.player(0).unwrap().avatar.unwrap();

    sim.command(0, GameCommand::Withdraw { building: cc, item: metal, amount: 5 * unit });
    assert_eq!(sim.player(0).unwrap().bag.items.get(metal), 5 * unit);
    assert_eq!(mine(&sim), start - 5 * unit);
    assert_eq!(sim.snapshot().buildings.iter().find(|b| b.id == cc).unwrap().items.get(metal), start - 5 * unit);

    // The bag holds 20 kg: asking for more takes what fits, then it is full.
    sim.command(0, GameCommand::Withdraw { building: cc, item: metal, amount: 100 * unit });
    assert_eq!(sim.player(0).unwrap().bag.items.get(metal), 20 * unit);
    sim.take_notices();
    sim.command(0, GameCommand::Withdraw { building: cc, item: metal, amount: unit });
    assert!(sim.take_notices().iter().any(|(_, t)| t.contains("full")));

    // Back in; the hand lets go of an item that is no longer in the bag.
    sim.player_mut(0).unwrap().hand = Some(metal);
    sim.command(0, GameCommand::Deposit { building: cc, item: metal, amount: 100 * unit });
    assert!(sim.player(0).unwrap().bag.items.is_empty());
    assert_eq!(sim.player(0).unwrap().hand, None);
    assert_eq!(mine(&sim), start);

    // An enemy storage is closed, and so is one the avatar is far from.
    sim.command(0, GameCommand::Withdraw { building: enemy_cc, item: metal, amount: unit });
    assert!(sim.player(0).unwrap().bag.items.is_empty());
    let r = sim.system.planets[planet as usize].radius;
    let Loc::Ground { dir, .. } = sim.units[&me].loc else { panic!() };
    sim.units.get_mut(&me).unwrap().loc = Loc::Ground { planet, dir: geo::offset(dir, 0.0, 200.0 / r) };
    sim.take_notices();
    sim.command(0, GameCommand::Withdraw { building: cc, item: metal, amount: unit });
    assert!(sim.player(0).unwrap().bag.items.is_empty());
    assert!(sim.take_notices().iter().any(|(_, t)| t.contains("far")));
}

#[test]
fn a_destroyed_storage_drops_half_of_what_was_in_it() {
    let mut sim = new_sim(1);
    let (planet, _) = home(&sim, 0);
    let wh = place(&mut sim, 0, "warehouse", 2.0, 20.0);
    sim.buildings.get_mut(&wh).unwrap().items.items.add(0, 10 * MILLI as u64);
    let piles = sim.piles.len();
    sim.buildings.get_mut(&wh).unwrap().hp = 0.0;
    sim.cleanup_dead();
    assert!(!sim.buildings.contains_key(&wh));
    assert_eq!(sim.piles.len(), piles + 1);
    let pile = sim.piles.values().find(|p| p.items.items.get(0) > 0).unwrap();
    assert_eq!(pile.planet, planet);
    assert_eq!(pile.items.items.get(0), 5 * MILLI as u64);
}

#[test]
fn a_colony_ship_costs_its_cargo_on_top() {
    let sim = new_sim(1);
    let def = sim.content.unit(sim.content.unit_kind("colony_ship").unwrap());
    assert!(def.price().get(0) > def.cost.amounts.get(0), "cargo is part of the price");
    assert_eq!(def.price().get(0), def.cost.amounts.get(0) + def.cargo.amounts.get(0));
}

#[test]
fn a_held_rifle_hits_the_first_enemy_on_the_line() {
    let mut sim = new_sim(2);
    let (planet, _) = home(&sim, 0);
    let r = sim.system.planets[planet as usize].radius;
    let rifle = sim.content.item_kind("rifle").unwrap();
    let w = sim.content.item(rifle).weapon.unwrap();
    sim.command(0, GameCommand::EnterFirstPerson { planet });
    let me = sim.player(0).unwrap().avatar.unwrap();
    let Loc::Ground { dir: here, .. } = sim.units[&me].loc else { panic!() };
    let feet = sim.world_pos(Loc::Ground { planet, dir: here });
    // An enemy trooper 20 m away, and a second one behind it.
    let ahead = geo::offset(here, 0.3, 20.0 / r);
    let behind = geo::offset(here, 0.3, 26.0 / r);
    let near = ground_unit(&mut sim, 1, "trooper", planet, ahead);
    let far = ground_unit(&mut sim, 1, "trooper", planet, behind);
    let aim_at = |sim: &Sim, id: EntityId| {
        let b = sim.body(id).unwrap();
        let up = (b.pos - sim.system.planets[planet as usize].center).normalize();
        (b.pos + up * b.radius * 0.7 - (feet + here * EYE_HEIGHT)).normalize().to_array()
    };
    let (hp_near, hp_far) = (sim.units[&near].hp, sim.units[&far].hp);

    // Nothing in the hand: no shot.
    sim.command(0, GameCommand::Fire { dir: aim_at(&sim, near) });
    assert_eq!(sim.units[&near].hp, hp_near);

    sim.player_mut(0).unwrap().bag.items.add(rifle, MILLI as u64);
    sim.command(0, GameCommand::Hold { item: Some(rifle) });
    sim.command(0, GameCommand::Fire { dir: aim_at(&sim, near) });
    assert!(sim.units[&near].hp < hp_near, "hit");
    assert_eq!(sim.units[&far].hp, hp_far, "only the first one on the line");
    let shot = sim.snapshot().shots;
    assert!(shot.iter().any(|s| s.from == me && s.to == near), "a tracer for the client");

    // The weapon needs its cooldown, then fires again.
    let hp = sim.units[&near].hp;
    sim.command(0, GameCommand::Fire { dir: aim_at(&sim, near) });
    assert_eq!(sim.units[&near].hp, hp, "cooling down");
    run(&mut sim, w.cooldown + 0.1);
    sim.command(0, GameCommand::Fire { dir: aim_at(&sim, near) });
    assert!(sim.units[&near].hp < hp);

    // Aiming away misses; out of range misses; own units are never hit.
    run(&mut sim, w.cooldown + 0.1);
    let hp = sim.units[&near].hp;
    sim.command(0, GameCommand::Fire { dir: (-Vec3::from_array(aim_at(&sim, near))).to_array() });
    assert_eq!(sim.units[&near].hp, hp);
    run(&mut sim, w.cooldown + 0.1);
    let own = ground_unit(&mut sim, 0, "trooper", planet, geo::offset(here, 2.5, 10.0 / r));
    let own_hp = sim.units[&own].hp;
    sim.command(0, GameCommand::Fire { dir: aim_at(&sim, own) });
    assert_eq!(sim.units[&own].hp, own_hp);
    run(&mut sim, w.cooldown + 0.1);
    let distant = ground_unit(&mut sim, 1, "trooper", planet, geo::offset(here, 1.0, (w.range + 30.0) / r));
    let distant_hp = sim.units[&distant].hp;
    sim.command(0, GameCommand::Fire { dir: aim_at(&sim, distant) });
    assert_eq!(sim.units[&distant].hp, distant_hp, "out of range");
}
