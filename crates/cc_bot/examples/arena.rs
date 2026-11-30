//! Bots against bots without graphics, for tuning:
//!
//! ```text
//! cargo run --release -p cc_bot --example arena -- [--minutes 40] [--seed 7] [--size medium] brutal:rusher hard:turtle …
//! ```
//!
//! Prints every bot's state each minute and the winner.

use std::sync::Arc;
use std::time::Instant;

use cc_bot::Bot;
use cc_core::ContentDb;
use cc_core::settings::{BotConfig, BotDifficulty, BotStyle, MatchSettings, SystemSize};
use cc_protocol::TICK_RATE;
use cc_sim::{PlayerInit, Sim};

fn parse_bot(s: &str) -> BotConfig {
    let (d, st) = s.split_once(':').unwrap_or((s, "balanced"));
    let difficulty = BotDifficulty::ALL.into_iter().find(|x| x.label().eq_ignore_ascii_case(d)).unwrap_or_else(|| panic!("difficulty {d}"));
    let style = BotStyle::ALL.into_iter().find(|x| x.label().eq_ignore_ascii_case(st)).unwrap_or_else(|| panic!("style {st}"));
    BotConfig { difficulty, style }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let mut minutes = 40.0f32;
    let mut seed = 7u64;
    let mut size = SystemSize::Medium;
    let mut bots = Vec::new();
    while let Some(a) = args.next() {
        match a.as_str() {
            "--minutes" => minutes = args.next().and_then(|x| x.parse().ok()).expect("minutes"),
            "--seed" => seed = args.next().and_then(|x| x.parse().ok()).expect("seed"),
            "--size" => {
                let s = args.next().expect("size");
                size = SystemSize::ALL.into_iter().find(|x| x.label().eq_ignore_ascii_case(&s)).expect("size");
            }
            other => bots.push(parse_bot(other)),
        }
    }
    if bots.len() < 2 {
        bots = vec![parse_bot("brutal:balanced"), parse_bot("normal:balanced")];
    }
    let settings = MatchSettings { seed, size, max_players: bots.len() as u8, ..Default::default() };
    let content = Arc::new(ContentDb::embedded());
    let sys = Arc::new(cc_core::system::generate(&settings, bots.len()));
    let inits: Vec<PlayerInit> = bots
        .iter()
        .enumerate()
        .map(|(i, b)| PlayerInit { id: i as u8, slot: i as u8, bonus: b.difficulty.income_bonus() })
        .collect();
    let mut sim = Sim::new(content, sys, &settings, &inits);
    let mut bots: Vec<Bot> = bots.iter().enumerate().map(|(i, b)| Bot::new(&sim, i as u8, *b, seed)).collect();
    let t0 = Instant::now();
    let ticks = (minutes * 60.0 * TICK_RATE as f32) as u64;
    for t in 0..ticks {
        for b in bots.iter_mut() {
            b.tick(&mut sim);
        }
        sim.step();
        sim.take_notices();
        let _ = sim.snapshot();
        if (t + 1) % (60 * TICK_RATE as u64) == 0 {
            println!("--- minute {} ({:.1}s real)", (t + 1) / (60 * TICK_RATE as u64), t0.elapsed().as_secs_f32());
            for b in &bots {
                println!("  {}", b.summary(&sim));
            }
        }
        if let Some(w) = sim.winner {
            println!("=== winner after {:.1} min: {:?}", sim.tick as f32 / TICK_RATE as f32 / 60.0, w.map(|w| bots[w as usize].config));
            return;
        }
    }
    println!("=== no winner after {minutes} min");
}
