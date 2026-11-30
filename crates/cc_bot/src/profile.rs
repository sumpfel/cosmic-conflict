//! What separates the difficulty levels. Easy to Brutal use the same rules as a human; a higher
//! level decides more often, runs a bigger economy, judges fights better and handles its army
//! better. Insane additionally earns 50 % more (applied by the simulation, `PlayerInit::bonus`).

use cc_core::settings::BotDifficulty;

#[derive(Clone, Copy, Debug)]
pub struct Profile {
    /// Simulation ticks between two economy decisions (20 ticks = 1 s).
    pub think_every: u32,
    /// Simulation ticks between two orders to the army.
    pub command_every: u32,
    /// Drones on the home planet (more while there are free deposits to claim).
    pub drones_home: u32,
    /// Drones on every colony / beachhead.
    pub drones_colony: u32,
    /// Construction sites per planet at the same time.
    pub sites: u32,
    /// Research labs (the style adds or removes some).
    pub labs: u32,
    /// Factor on the number of production buildings and defences.
    pub buildings: f32,
    /// Seconds before the first attack with the fleet.
    pub first_attack: f32,
    /// Own strength needed relative to the defenders before attacking.
    pub attack_ratio: f32,
    /// Minimum fleet (population) for an attack.
    pub min_wave: u32,
    /// Colonies on neutral planets over the match.
    pub expansions: u32,
    /// Seconds into the match before the first colony ship.
    pub expand_from: f32,
    /// Founds outposts on enemy planets and builds a ground army there.
    pub invades: bool,
    /// Seconds into the match before the first invasion.
    pub invade_from: f32,
    /// Gathers the fleet at a staging point before attacking.
    pub gathers: bool,
    /// Concentrates fire on the most valuable target in reach.
    pub focus_fire: bool,
    /// Pulls a losing army back.
    pub retreats: bool,
    /// Answers what the enemy builds (anti-air against fleets, ion against shields, …).
    pub adapts: bool,
    /// Largest army (population).
    pub army_cap: u32,
    /// Error in judging strengths (0 = exact).
    pub misjudge: f32,
    /// Training queue per production building.
    pub queue: usize,
}

impl Profile {
    pub fn of(d: BotDifficulty) -> Profile {
        match d {
            BotDifficulty::Easy => Profile {
                think_every: 60,
                command_every: 50,
                drones_home: 7,
                drones_colony: 2,
                sites: 1,
                labs: 1,
                buildings: 0.6,
                first_attack: 900.0,
                attack_ratio: 1.6,
                min_wave: 10,
                expansions: 1,
                expand_from: 720.0,
                invades: false,
                invade_from: f32::MAX,
                gathers: false,
                focus_fire: false,
                retreats: false,
                adapts: false,
                army_cap: 50,
                misjudge: 0.35,
                queue: 1,
            },
            BotDifficulty::Normal => Profile {
                think_every: 30,
                command_every: 24,
                drones_home: 10,
                drones_colony: 3,
                sites: 2,
                labs: 1,
                buildings: 1.0,
                first_attack: 600.0,
                attack_ratio: 1.3,
                min_wave: 14,
                expansions: 2,
                expand_from: 420.0,
                invades: false,
                invade_from: f32::MAX,
                gathers: true,
                focus_fire: false,
                retreats: false,
                adapts: true,
                army_cap: 120,
                misjudge: 0.15,
                queue: 1,
            },
            BotDifficulty::Hard => Profile {
                think_every: 16,
                command_every: 12,
                drones_home: 13,
                drones_colony: 4,
                sites: 3,
                labs: 2,
                buildings: 1.25,
                first_attack: 420.0,
                attack_ratio: 1.15,
                min_wave: 16,
                expansions: 4,
                expand_from: 270.0,
                invades: true,
                invade_from: 600.0,
                gathers: true,
                focus_fire: true,
                retreats: true,
                adapts: true,
                army_cap: 200,
                misjudge: 0.05,
                queue: 2,
            },
            BotDifficulty::Brutal | BotDifficulty::Insane => Profile {
                think_every: 10,
                command_every: 8,
                drones_home: 16,
                drones_colony: 5,
                sites: 4,
                labs: 2,
                buildings: 1.5,
                first_attack: 330.0,
                attack_ratio: 1.05,
                min_wave: 18,
                expansions: 8,
                expand_from: 200.0,
                invades: true,
                invade_from: 450.0,
                gathers: true,
                focus_fire: true,
                retreats: true,
                adapts: true,
                army_cap: 200,
                misjudge: 0.0,
                queue: 2,
            },
        }
    }
}
