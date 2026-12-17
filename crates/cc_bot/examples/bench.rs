//! Headless benchmark: 8 bots play, the server's work per tick is timed.
//!
//! ```text
//! cargo run --release -p cc_bot --example bench -- [--minutes 20] [--seed 7] [--planets 24]
//! ```
//!
//! A tick here is what the server does while a match runs: every bot thinks, the simulation
//! steps, and every `SNAPSHOT_EVERY` ticks a snapshot is built and encoded. Network sends are
//! not timed. The same seed gives the same match, so runs before and after a change compare.

use std::sync::Arc;
use std::time::{Duration, Instant};

use cc_bot::Bot;
use cc_core::ContentDb;
use cc_core::settings::{BotConfig, BotDifficulty, BotStyle, MatchSettings};
use cc_protocol::transport::encode;
use cc_protocol::{SNAPSHOT_EVERY, ServerMsg, TICK_DT, TICK_RATE};
use cc_sim::{PlayerInit, Sim};

const PLAYERS: u8 = MatchSettings::MAX_PLAYERS;

/// `p`-th percentile (0..=100) of sorted durations, in milliseconds.
fn percentile(sorted: &[Duration], p: usize) -> f64 {
    sorted[(sorted.len() - 1) * p / 100].as_secs_f64() * 1000.0
}

fn report(name: &str, times: &mut [Duration]) {
    times.sort_unstable();
    println!(
        "  {name:<20} p50 {:8.3} ms   p99 {:8.3} ms   max {:8.3} ms",
        percentile(times, 50),
        percentile(times, 99),
        percentile(times, 100)
    );
}

fn main() {
    let mut args = std::env::args().skip(1);
    let mut minutes = 20.0f32;
    let mut seed = 7u64;
    // About what the old "Medium" size gave 8 players.
    let mut planets = 24u8;
    while let Some(a) = args.next() {
        match a.as_str() {
            "--minutes" => minutes = args.next().and_then(|x| x.parse().ok()).expect("minutes"),
            "--seed" => seed = args.next().and_then(|x| x.parse().ok()).expect("seed"),
            "--planets" => planets = args.next().and_then(|x| x.parse().ok()).expect("planets"),
            other => panic!("unknown argument {other}"),
        }
    }

    let settings = MatchSettings { seed, planets, max_players: PLAYERS, ..Default::default() };
    let content = Arc::new(ContentDb::embedded());
    let sys = Arc::new(cc_core::system::generate(&settings, PLAYERS as usize));
    let config = BotConfig { difficulty: BotDifficulty::Brutal, style: BotStyle::Balanced };
    let inits: Vec<PlayerInit> = (0..PLAYERS)
        .map(|i| PlayerInit { id: i, slot: i, bonus: config.difficulty.income_bonus() })
        .collect();
    let mut sim = Sim::new(content, sys, &settings, &inits);
    let mut bots: Vec<Bot> = (0..PLAYERS).map(|i| Bot::new(&sim, i, config, seed)).collect();

    let ticks = (minutes * 60.0 * TICK_RATE as f32) as u64;
    let (mut total, mut think, mut step, mut snap) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let (mut bytes, mut largest, mut done) = (0usize, 0usize, 0u64);
    let (mut units, mut buildings) = (0usize, 0usize);
    while done < ticks && sim.winner.is_none() {
        let t0 = Instant::now();
        for b in bots.iter_mut() {
            b.tick(&mut sim);
        }
        let t1 = Instant::now();
        sim.step();
        sim.take_notices();
        let t2 = Instant::now();
        if sim.tick.is_multiple_of(SNAPSHOT_EVERY) {
            let msg = ServerMsg::Snapshot(Box::new(sim.snapshot()));
            let len = encode(&msg).len();
            snap.push(t2.elapsed());
            bytes += len;
            largest = largest.max(len);
            if let ServerMsg::Snapshot(s) = &msg {
                units = units.max(s.units.len());
                buildings = buildings.max(s.buildings.len());
            }
        }
        total.push(t0.elapsed());
        think.push(t1 - t0);
        step.push(t2 - t1);
        done += 1;
    }
    assert!(done > 0 && !snap.is_empty(), "run at least one snapshot (raise --minutes)");

    let game_secs = done as f64 * TICK_DT as f64;
    println!("{PLAYERS} bots, seed {seed}, {:.1} game minutes, peak {units} units / {buildings} buildings", game_secs / 60.0);
    println!("Time per tick (budget {:.0} ms):", TICK_DT * 1000.0);
    report("whole tick", &mut total);
    report("bots", &mut think);
    report("simulation", &mut step);
    report("snapshot + encode", &mut snap);
    let per_client = bytes as f64 / game_secs;
    println!("Snapshots:");
    println!("  per client           {:8.1} KB/s   largest {:.1} KB", per_client / 1000.0, largest as f64 / 1000.0);
    println!("  server upload (x{PLAYERS})   {:8.1} KB/s", per_client * PLAYERS as f64 / 1000.0);
}
