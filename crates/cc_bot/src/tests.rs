use std::sync::Arc;

use cc_core::ContentDb;
use cc_core::settings::{BotConfig, BotDifficulty, BotStyle, MatchSettings};
use cc_protocol::TICK_RATE;
use cc_sim::{PlayerInit, Sim};

use super::*;

fn arena(configs: &[BotConfig], seed: u64) -> (Sim, Vec<Bot>) {
    let settings = MatchSettings { seed, max_players: configs.len() as u8, ..Default::default() };
    let content = Arc::new(ContentDb::embedded());
    let sys = Arc::new(cc_core::system::generate(&settings, configs.len()));
    let inits: Vec<PlayerInit> = configs
        .iter()
        .enumerate()
        .map(|(i, c)| PlayerInit { id: i as u8, slot: i as u8, bonus: c.difficulty.income_bonus() })
        .collect();
    let sim = Sim::new(content, sys, &settings, &inits);
    let bots = configs.iter().enumerate().map(|(i, c)| Bot::new(&sim, i as u8, *c, seed)).collect();
    (sim, bots)
}

fn run(sim: &mut Sim, bots: &mut [Bot], seconds: f32) {
    for _ in 0..(seconds * TICK_RATE as f32) as u32 {
        for b in bots.iter_mut() {
            b.tick(sim);
        }
        sim.step();
        sim.take_notices();
        if sim.winner.is_some() {
            break;
        }
    }
}

fn count(sim: &Sim, owner: u8, id: &str) -> usize {
    if let Some(k) = sim.content.building_kind(id) {
        return sim.buildings.values().filter(|b| b.owner == owner && b.kind == k).count();
    }
    let k = sim.content.unit_kind(id).expect("known id");
    sim.units.values().filter(|u| u.owner == owner && u.kind == k).count()
}

/// A bot alone builds a whole economy: drones, extractors, housing, production, research.
#[test]
fn a_bot_builds_up() {
    let cfg = BotConfig { difficulty: BotDifficulty::Hard, style: BotStyle::Balanced };
    let (mut sim, mut bots) = arena(&[cfg], 3);
    run(&mut sim, &mut bots, 420.0);
    let summary = bots[0].summary(&sim);
    assert!(count(&sim, 0, "extractor") >= 8, "{summary}");
    assert!(count(&sim, 0, "drone") >= 10, "{summary}");
    assert!(count(&sim, 0, "habitat") >= 1, "{summary}");
    assert!(count(&sim, 0, "factory") >= 1, "{summary}");
    assert!(count(&sim, 0, "research_lab") >= 1, "{summary}");
    assert!(sim.player(0).unwrap().techs.iter().any(|t| *t), "no research: {summary}");
    let army = sim.units.values().filter(|u| u.owner == 0 && sim.content.unit(u.kind).weapon.is_some()).count();
    assert!(army >= 4, "no army: {summary}");
}

/// Random styles resolve to concrete ones, the same for the same seed.
#[test]
fn random_style_resolves() {
    let cfg = BotConfig { difficulty: BotDifficulty::Normal, style: BotStyle::Random };
    for seed in 0..20 {
        let a = resolve(cfg, seed, 3);
        assert_ne!(a.style, BotStyle::Random);
        assert_eq!(a, resolve(cfg, seed, 3));
    }
    let fixed = BotConfig { difficulty: BotDifficulty::Easy, style: BotStyle::Turtle };
    assert_eq!(resolve(fixed, 1, 1), fixed);
}

/// Every style and difficulty plays a few minutes against another bot without getting stuck.
#[test]
fn every_style_and_difficulty_plays() {
    for (i, style) in BotStyle::CONCRETE.into_iter().enumerate() {
        let difficulty = BotDifficulty::ALL[i % BotDifficulty::ALL.len()];
        let other = BotDifficulty::ALL[(i + 2) % BotDifficulty::ALL.len()];
        let cfgs = [BotConfig { difficulty, style }, BotConfig { difficulty: other, style: BotStyle::Balanced }];
        let (mut sim, mut bots) = arena(&cfgs, 10 + i as u64);
        run(&mut sim, &mut bots, 240.0);
        for b in &bots {
            let id = b.id;
            assert!(count(&sim, id, "extractor") >= 4, "{}", b.summary(&sim));
            assert!(sim.buildings.values().filter(|x| x.owner == id).count() >= 7, "{}", b.summary(&sim));
        }
    }
}

/// The difficulty levels mean something: Brutal beats Easy, well before half an hour.
#[test]
fn brutal_beats_easy() {
    let cfgs = [
        BotConfig { difficulty: BotDifficulty::Easy, style: BotStyle::Balanced },
        BotConfig { difficulty: BotDifficulty::Brutal, style: BotStyle::Balanced },
    ];
    let (mut sim, mut bots) = arena(&cfgs, 2);
    run(&mut sim, &mut bots, 25.0 * 60.0);
    assert_eq!(sim.winner, Some(Some(1)), "{}\n{}", bots[0].summary(&sim), bots[1].summary(&sim));
}
