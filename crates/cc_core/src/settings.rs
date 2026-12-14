//! Match settings chosen by the host in the lobby.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum SystemSize {
    Small,
    #[default]
    Medium,
    Large,
    Huge,
}

impl SystemSize {
    pub const ALL: [SystemSize; 4] = [SystemSize::Small, SystemSize::Medium, SystemSize::Large, SystemSize::Huge];

    /// Fewest and most neutral planets per player; the seed picks the count in between (the
    /// system is rotationally symmetric, so every player gets the same neighbourhood).
    pub fn neutrals_per_player(self) -> (usize, usize) {
        match self {
            SystemSize::Small => (1, 2),
            SystemSize::Medium => (2, 3),
            SystemSize::Large => (3, 5),
            SystemSize::Huge => (4, 6),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            SystemSize::Small => "Small",
            SystemSize::Medium => "Medium",
            SystemSize::Large => "Large",
            SystemSize::Huge => "Huge",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Abundance {
    Scarce,
    #[default]
    Normal,
    Rich,
}

impl Abundance {
    pub const ALL: [Abundance; 3] = [Abundance::Scarce, Abundance::Normal, Abundance::Rich];

    pub fn factor(self) -> f32 {
        match self {
            Abundance::Scarce => 0.6,
            Abundance::Normal => 1.0,
            Abundance::Rich => 1.7,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Abundance::Scarce => "Scarce",
            Abundance::Normal => "Normal",
            Abundance::Rich => "Rich",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum StartResources {
    Low,
    #[default]
    Normal,
    High,
}

impl StartResources {
    pub const ALL: [StartResources; 3] = [StartResources::Low, StartResources::Normal, StartResources::High];

    /// Metal, crystal, gas at the start.
    pub fn amounts(self) -> [f32; 3] {
        match self {
            StartResources::Low => [200.0, 50.0, 0.0],
            StartResources::Normal => [500.0, 150.0, 50.0],
            StartResources::High => [2000.0, 800.0, 400.0],
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            StartResources::Low => "Low",
            StartResources::Normal => "Normal",
            StartResources::High => "High",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MatchSettings {
    pub seed: u64,
    pub max_players: u8,
    pub size: SystemSize,
    pub abundance: Abundance,
    pub start: StartResources,
}

impl MatchSettings {
    pub const MAX_PLAYERS: u8 = 8;
}

impl Default for MatchSettings {
    fn default() -> Self {
        MatchSettings {
            seed: 1,
            max_players: 4,
            size: SystemSize::default(),
            abundance: Abundance::default(),
            start: StartResources::default(),
        }
    }
}

/// How well a computer opponent plays. Easy to Brutal follow exactly the same rules as a human
/// (costs, research, housing) and differ in how fast and how well they decide; **Insane** also
/// mines and earns 50 % more.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, Default)]
pub enum BotDifficulty {
    Easy,
    #[default]
    Normal,
    Hard,
    Brutal,
    Insane,
}

impl BotDifficulty {
    pub const ALL: [BotDifficulty; 5] =
        [BotDifficulty::Easy, BotDifficulty::Normal, BotDifficulty::Hard, BotDifficulty::Brutal, BotDifficulty::Insane];

    pub fn label(self) -> &'static str {
        match self {
            BotDifficulty::Easy => "Easy",
            BotDifficulty::Normal => "Normal",
            BotDifficulty::Hard => "Hard",
            BotDifficulty::Brutal => "Brutal",
            BotDifficulty::Insane => "Insane",
        }
    }

    pub fn describe(self) -> &'static str {
        match self {
            BotDifficulty::Easy => "Slow to react, small economy, attacks late. For learning the game.",
            BotDifficulty::Normal => "A solid opponent with a full economy and mixed armies.",
            BotDifficulty::Hard => "Fast economy, expands early, gathers its fleet before attacking, focuses fire.",
            BotDifficulty::Brutal => "Thinks twice a second, never idles, invades your planet. Plays fair.",
            BotDifficulty::Insane => "Brutal, and its mines and headquarters produce 50 % more.",
        }
    }

    /// Income / mining multiplier (only Insane cheats).
    pub fn income_bonus(self) -> f32 {
        match self {
            BotDifficulty::Insane => 1.5,
            _ => 1.0,
        }
    }
}

/// What a computer opponent leans towards. Every style uses every unit, building and tech the
/// research tree allows; the style sets priorities.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, Default)]
pub enum BotStyle {
    /// Picked at the start of the match (hidden in the lobby).
    Random,
    #[default]
    Balanced,
    /// Early factory and fleet, early invasions, constant pressure.
    Rusher,
    /// Defences, shields and research first; a crushing late army.
    Turtle,
    /// Shipyards first: fighters, bombers, frigates and battlecruisers.
    Armada,
    /// Colonises everything it can reach and outproduces you.
    Expander,
}

impl BotStyle {
    pub const ALL: [BotStyle; 6] =
        [BotStyle::Random, BotStyle::Balanced, BotStyle::Rusher, BotStyle::Turtle, BotStyle::Armada, BotStyle::Expander];
    /// The styles a random pick chooses from.
    pub const CONCRETE: [BotStyle; 5] = [BotStyle::Balanced, BotStyle::Rusher, BotStyle::Turtle, BotStyle::Armada, BotStyle::Expander];

    pub fn label(self) -> &'static str {
        match self {
            BotStyle::Random => "Random",
            BotStyle::Balanced => "Balanced",
            BotStyle::Rusher => "Rusher",
            BotStyle::Turtle => "Turtle",
            BotStyle::Armada => "Armada",
            BotStyle::Expander => "Expander",
        }
    }

    pub fn describe(self) -> &'static str {
        match self {
            BotStyle::Random => "One of the styles below, revealed when the match starts.",
            BotStyle::Balanced => "Economy, research, ground forces and fleet in equal measure.",
            BotStyle::Rusher => "Early fleet and invasions, constant pressure.",
            BotStyle::Turtle => "Defences, shields and research first, then a crushing late army.",
            BotStyle::Armada => "Shipyards first: fighters, bombers, frigates, battlecruisers.",
            BotStyle::Expander => "Colonises every planet it can reach and outproduces you.",
        }
    }
}

/// A computer opponent in the lobby.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub struct BotConfig {
    pub difficulty: BotDifficulty,
    pub style: BotStyle,
}
