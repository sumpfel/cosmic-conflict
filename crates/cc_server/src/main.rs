//! Dedicated server: `cc-server [--port N] [--name NAME] [--bots N] [--difficulty D] [--no-lan]`.

use std::sync::Arc;

use cc_core::ContentDb;
use cc_core::settings::{BotConfig, BotDifficulty};
use cc_protocol::DEFAULT_PORT;
use cc_server::{ServerConfig, start};

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    let mut port = DEFAULT_PORT;
    let mut name = "Cosmic Conflict Server".to_string();
    let mut bots = 0usize;
    let mut difficulty = BotDifficulty::Normal;
    let mut lan = true;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--port" => port = args.next().and_then(|v| v.parse().ok()).unwrap_or(port),
            "--name" => name = args.next().unwrap_or(name),
            "--bots" => bots = args.next().and_then(|v| v.parse().ok()).unwrap_or(0),
            "--difficulty" => {
                let d = args.next().unwrap_or_default();
                difficulty = BotDifficulty::ALL.into_iter().find(|x| x.label().eq_ignore_ascii_case(&d)).unwrap_or(difficulty);
            }
            "--no-lan" => lan = false,
            "-h" | "--help" => {
                println!("cc-server [--port N] [--name NAME] [--bots N] [--difficulty easy|normal|hard|brutal|insane] [--no-lan]");
                println!("  default port {DEFAULT_PORT}; LAN discovery answers on UDP {}", cc_protocol::DISCOVERY_PORT);
                return;
            }
            other => eprintln!("unknown argument {other}"),
        }
    }
    let content = Arc::new(ContentDb::embedded());
    let config = ServerConfig {
        bind: format!("0.0.0.0:{port}"),
        name,
        bots: vec![BotConfig { difficulty, ..Default::default() }; bots.min(7)],
        lan,
        ..Default::default()
    };
    match start(config, content) {
        Ok(handle) => handle.wait(),
        Err(e) => {
            eprintln!("could not start the server: {e}");
            std::process::exit(1);
        }
    }
}
