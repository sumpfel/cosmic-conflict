//! Persisted player settings (RON in the OS config directory, e.g. `~/.config/cosmic-conflict/`).

use std::collections::BTreeMap;
use std::path::PathBuf;

use bevy::prelude::*;
use cc_core::settings::{Abundance, BotConfig, MatchSettings, StartResources, SystemSize};
use serde::{Deserialize, Serialize};

#[derive(Resource, Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub name: String,
    /// Last address used in "Join".
    pub address: String,
    pub port: u16,
    pub color: u8,
    /// Master volume 0..1.
    pub volume: f32,
    /// Camera rotation speed factor.
    pub camera_speed: f32,
    /// Interface size on top of the automatic scale (1 = automatic).
    pub ui_scale: f32,
    /// Rendering quality (planet shaders, shadows, atmosphere, clouds, anti-aliasing).
    pub graphics: Graphics,
    /// The last match setup (skirmish and hosting).
    pub host: HostSetup,
    /// Addresses joined before, newest first.
    pub recent: Vec<String>,
    /// Best score of every lobby minigame (`ui::arcade::Game::key`).
    pub arcade_best: BTreeMap<String, u32>,
    /// Interface language (`i18n::LANGUAGES`); the system's language the first time.
    pub language: String,
    /// ARIA, the assistant that reports what happens (subtitles), and whether it speaks.
    pub assistant: bool,
    pub assistant_voice: bool,
}

/// What the host picked last time: star system, seats, computer opponents, network.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HostSetup {
    /// Empty: "<name>'s game".
    pub server_name: String,
    pub size: SystemSize,
    pub abundance: Abundance,
    pub start: StartResources,
    /// Seats (humans + bots) when hosting.
    pub seats: u8,
    pub seed: u64,
    /// Keep the seed (otherwise a new one for every setup).
    pub fixed_seed: bool,
    pub bots: Vec<BotConfig>,
    /// Answer LAN searches.
    pub lan: bool,
}

impl Default for HostSetup {
    fn default() -> Self {
        HostSetup {
            server_name: String::new(),
            size: SystemSize::Medium,
            abundance: Abundance::Normal,
            start: StartResources::Normal,
            seats: 4,
            seed: 1,
            fixed_seed: false,
            bots: vec![BotConfig::default()],
            lan: true,
        }
    }
}

impl HostSetup {
    pub fn match_settings(&self, seats: u8) -> MatchSettings {
        MatchSettings {
            seed: self.seed,
            max_players: seats.clamp(1, MatchSettings::MAX_PLAYERS),
            size: self.size,
            abundance: self.abundance,
            start: self.start,
        }
    }
}

/// Interface sizes the player can pick (factor on the automatic scale).
pub const UI_SCALES: [f32; 9] = [0.75, 0.85, 1.0, 1.1, 1.25, 1.4, 1.6, 1.8, 2.0];

impl Settings {
    /// egui zoom for a window of this logical size: the interface is laid out for at least
    /// 1100 × 900 points and grows with bigger windows, times the player's own factor.
    pub fn ui_zoom(&self, window_width: f32, window_height: f32) -> f32 {
        let auto = (window_height / 900.0).min(window_width / 1100.0).clamp(1.0, 2.4);
        (auto * self.ui_scale.clamp(0.5, 2.5)).clamp(0.6, 4.0)
    }

    /// Remembers a joined address (newest first, at most 8).
    pub fn remember(&mut self, address: &str) {
        self.recent.retain(|a| a != address);
        self.recent.insert(0, address.to_string());
        self.recent.truncate(8);
    }
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            name: "Commander".into(),
            address: format!("127.0.0.1:{}", cc_protocol::DEFAULT_PORT),
            port: cc_protocol::DEFAULT_PORT,
            color: 0,
            volume: 0.6,
            camera_speed: 1.0,
            ui_scale: 1.0,
            graphics: Graphics::default(),
            host: HostSetup::default(),
            recent: Vec::new(),
            arcade_best: BTreeMap::new(),
            language: crate::i18n::detect().to_string(),
            assistant: true,
            assistant_voice: true,
        }
    }
}

/// One quality step. Not every option uses every step (the planet surface has no `Off`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Level {
    Off,
    Low,
    #[default]
    Medium,
    High,
    Ultra,
}

impl Level {
    pub const ALL: [Level; 5] = [Level::Off, Level::Low, Level::Medium, Level::High, Level::Ultra];

    pub fn label(self) -> &'static str {
        match self {
            Level::Off => "Off",
            Level::Low => "Low",
            Level::Medium => "Medium",
            Level::High => "High",
            Level::Ultra => "Ultra",
        }
    }

    /// 0 (Off) ..= 4 (Ultra).
    pub fn index(self) -> u32 {
        self as u32
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AntiAliasing {
    Off,
    Fxaa,
    #[default]
    Msaa4,
}

impl AntiAliasing {
    pub const ALL: [AntiAliasing; 3] = [AntiAliasing::Off, AntiAliasing::Fxaa, AntiAliasing::Msaa4];

    pub fn label(self) -> &'static str {
        match self {
            AntiAliasing::Off => "Off",
            AntiAliasing::Fxaa => "FXAA (fast)",
            AntiAliasing::Msaa4 => "MSAA 4x",
        }
    }
}

/// Graphics options. A preset fills in all of them; changing one afterwards makes it "Custom".
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Graphics {
    /// The preset the options came from (`None` = custom).
    pub preset: Option<Level>,
    /// Planet surface shader: Low = plain colours, Medium = detail noise, slope rock, ocean
    /// glint, High = + bump mapping, animated waves, cloud shadows, Ultra = + finest detail.
    pub surface: Level,
    /// Sun shadows (directional shadow map aimed at the planet in view).
    pub shadows: Level,
    /// Atmospheric scattering (ray-marched; more steps = smoother sunsets).
    pub atmosphere: Level,
    /// Cloud layers on planets with an atmosphere.
    pub clouds: Level,
    /// Planet mesh resolution (applies to the next match).
    pub planet_mesh: Level,
    pub antialiasing: AntiAliasing,
    pub bloom: bool,
}

impl Default for Graphics {
    fn default() -> Self {
        Graphics::preset(Level::High)
    }
}

impl Graphics {
    pub const PRESETS: [Level; 4] = [Level::Low, Level::Medium, Level::High, Level::Ultra];

    pub fn preset(level: Level) -> Self {
        use Level::*;
        let (surface, shadows, atmosphere, clouds, planet_mesh, antialiasing, bloom) = match level {
            Off | Low => (Low, Off, Low, Off, Low, AntiAliasing::Fxaa, false),
            Medium => (Medium, Low, Medium, Low, Medium, AntiAliasing::Msaa4, true),
            High => (High, Medium, High, Medium, High, AntiAliasing::Msaa4, true),
            Ultra => (Ultra, Ultra, Ultra, Ultra, High, AntiAliasing::Msaa4, true),
        };
        Graphics {
            preset: Some(if level == Off { Low } else { level }),
            surface,
            shadows,
            atmosphere,
            clouds,
            planet_mesh,
            antialiasing,
            bloom,
        }
    }

    /// Icosphere subdivisions for a planet of `radius` (Bevy's limit is 79 ≈ 64k vertices).
    pub fn planet_subdivisions(&self, radius: f32) -> u32 {
        let base: u32 = match self.planet_mesh {
            Level::Off | Level::Low => 40,
            Level::Medium => 60,
            Level::High | Level::Ultra => 79,
        };
        if radius >= 50.0 { base } else { (base * 4 / 5).max(24) }
    }
}

pub fn config_file(name: &str) -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(|p| PathBuf::from(p).join("cosmic-conflict"))
        .or_else(|| directories::ProjectDirs::from("", "", "cosmic-conflict").map(|d| d.config_dir().to_path_buf()))?;
    Some(base.join(name))
}

impl Settings {
    pub fn load() -> Self {
        let mut s: Settings = config_file("settings.ron")
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|s| ron::from_str(&s).ok())
            .unwrap_or_default();
        // `CC_LANG=ja` overrides the saved language (test runs, screenshots).
        if let Ok(v) = std::env::var("CC_LANG") {
            s.language = v;
        }
        // `CC_GRAPHICS=low|medium|high|ultra` overrides the saved quality (test runs).
        if let Ok(v) = std::env::var("CC_GRAPHICS") {
            let level = match v.to_ascii_lowercase().as_str() {
                "low" => Some(Level::Low),
                "medium" => Some(Level::Medium),
                "high" => Some(Level::High),
                "ultra" => Some(Level::Ultra),
                _ => None,
            };
            if let Some(l) = level {
                s.graphics = Graphics::preset(l);
            }
        }
        s
    }

    /// The default player name follows the language (a name the player typed stays). Returns
    /// whether the name changed.
    pub fn follow_language(&mut self) -> bool {
        if crate::i18n::is_default_name(&self.name) && self.name != crate::i18n::default_name() {
            self.name = crate::i18n::default_name().to_string();
            return true;
        }
        false
    }

    pub fn save(&self) {
        let Some(path) = config_file("settings.ron") else { return };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(s) = ron::ser::to_string_pretty(self, ron::ser::PrettyConfig::default()) {
            let _ = std::fs::write(path, s);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_settings_files_still_load_with_default_graphics() {
        let old = r#"(name: "Ann", address: "1.2.3.4:5", port: 5, color: 2, volume: 0.3, camera_speed: 1.5)"#;
        let s: Settings = ron::from_str(old).expect("old file parses");
        assert_eq!(s.name, "Ann");
        assert_eq!(s.graphics, Graphics::default());
        assert_eq!(s.host, HostSetup::default());
        assert!(s.recent.is_empty());
        assert!(s.arcade_best.is_empty());
    }

    #[test]
    fn ui_grows_with_the_window() {
        let mut s = Settings::default();
        assert_eq!(s.ui_zoom(1600.0, 900.0), 1.0);
        assert_eq!(s.ui_zoom(1000.0, 600.0), 1.0, "never smaller than designed");
        assert!((s.ui_zoom(2560.0, 1440.0) - 1.6).abs() < 1e-4);
        // A narrow, tall window: the width decides, so nothing is cut off.
        assert!((s.ui_zoom(1265.0, 1369.0) - 1.15).abs() < 1e-3);
        s.ui_scale = 1.25;
        assert!((s.ui_zoom(1600.0, 900.0) - 1.25).abs() < 1e-4);
    }

    #[test]
    fn host_setup_round_trips_and_recent_addresses_stay_unique() {
        use cc_core::settings::{BotDifficulty, BotStyle};
        let mut s = Settings::default();
        s.host.size = SystemSize::Huge;
        s.host.bots = vec![BotConfig { difficulty: BotDifficulty::Brutal, style: BotStyle::Random }; 3];
        let back: Settings = ron::from_str(&ron::ser::to_string(&s).unwrap()).unwrap();
        assert_eq!(back.host, s.host);
        for a in ["a:1", "b:2", "a:1"] {
            s.remember(a);
        }
        assert_eq!(s.recent, vec!["a:1".to_string(), "b:2".to_string()]);
    }

    #[test]
    fn graphics_round_trip_and_presets_are_ordered() {
        let mut s = Settings::default();
        s.graphics = Graphics::preset(Level::Ultra);
        s.graphics.bloom = false;
        s.graphics.preset = None;
        let text = ron::ser::to_string(&s).unwrap();
        let back: Settings = ron::from_str(&text).unwrap();
        assert_eq!(back.graphics, s.graphics);
        let low = Graphics::preset(Level::Low);
        let ultra = Graphics::preset(Level::Ultra);
        assert!(low.surface < ultra.surface && low.shadows < ultra.shadows && low.atmosphere < ultra.atmosphere);
        assert!(low.planet_subdivisions(60.0) < ultra.planet_subdivisions(60.0));
        assert!(ultra.planet_subdivisions(60.0) <= 79 && low.planet_subdivisions(30.0) >= 24);
    }
}
