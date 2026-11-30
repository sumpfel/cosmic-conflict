//! What each play style wants: buildings over time, research order, army mix. Ids refer to
//! `data/*.ron`; unknown ids are skipped, so content changes never break a bot. Whatever a
//! research list leaves out is researched afterwards (cheapest tier first).

use cc_core::settings::BotStyle;

/// Where a building rule applies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// The planet of the main command center.
    Home,
    /// An outpost on a neutral planet.
    Colony,
    /// An outpost on a planet where an enemy has a base (invasion).
    Beachhead,
}

/// "Have `count` of `kind` on every planet of this role once `after` seconds passed and the
/// income (all resources per second) reached `income`."
#[derive(Clone, Copy, Debug)]
pub struct Rule {
    pub kind: &'static str,
    pub role: Role,
    pub count: u32,
    pub after: f32,
    pub income: f32,
}

const fn r(kind: &'static str, role: Role, count: u32, after: f32, income: f32) -> Rule {
    Rule { kind, role, count, after, income }
}

use Role::*;

pub struct Plan {
    pub builds: &'static [Rule],
    pub research: &'static [&'static str],
    /// Ground army mix (share of the population).
    pub ground: &'static [(&'static str, f32)],
    /// Fleet mix (share of the population).
    pub ships: &'static [(&'static str, f32)],
    /// Ground army population kept on the home planet.
    pub garrison: u32,
    /// Factor on the difficulty's first attack time.
    pub attack_time: f32,
    /// Extra colonies over the difficulty's number.
    pub expansions: i32,
    /// Factor on the difficulty's first expansion time.
    pub expand_time: f32,
    /// Factor on the difficulty's first invasion time.
    pub invade_time: f32,
    /// Extra research labs over the difficulty's number.
    pub labs: i32,
    /// Wanted income ratio metal : crystal : gas.
    pub income_mix: [f32; 3],
}

const BALANCED_BUILDS: &[Rule] = &[
    r("factory", Home, 1, 20.0, 0.0),
    r("research_lab", Home, 1, 70.0, 6.0),
    r("shipyard", Home, 1, 150.0, 9.0),
    r("turret", Home, 2, 170.0, 9.0),
    r("radar_station", Home, 1, 260.0, 12.0),
    r("robotics_bay", Home, 1, 280.0, 14.0),
    r("missile_battery", Home, 2, 280.0, 14.0),
    r("laser_turret", Home, 2, 380.0, 18.0),
    r("shipyard", Home, 2, 400.0, 19.0),
    r("factory", Home, 2, 480.0, 22.0),
    r("shield_generator", Home, 1, 480.0, 20.0),
    r("bunker", Home, 1, 540.0, 22.0),
    r("plasma_cannon", Home, 2, 600.0, 26.0),
    r("gravimetric_beacon", Home, 1, 700.0, 24.0),
    r("shipyard", Home, 3, 800.0, 34.0),
    r("turret", Colony, 1, 0.0, 10.0),
    r("missile_battery", Colony, 1, 0.0, 18.0),
    r("laser_turret", Colony, 1, 0.0, 24.0),
    r("factory", Beachhead, 1, 0.0, 0.0),
    r("turret", Beachhead, 2, 0.0, 0.0),
    r("robotics_bay", Beachhead, 1, 0.0, 22.0),
    r("shield_generator", Beachhead, 1, 0.0, 26.0),
];

const RUSHER_BUILDS: &[Rule] = &[
    r("factory", Home, 1, 10.0, 0.0),
    r("shipyard", Home, 1, 70.0, 5.0),
    r("turret", Home, 1, 150.0, 7.0),
    r("research_lab", Home, 1, 160.0, 8.0),
    r("shipyard", Home, 2, 260.0, 13.0),
    r("factory", Home, 2, 320.0, 15.0),
    r("missile_battery", Home, 1, 360.0, 16.0),
    r("robotics_bay", Home, 1, 420.0, 18.0),
    r("turret", Home, 2, 420.0, 16.0),
    r("shipyard", Home, 3, 600.0, 26.0),
    r("shield_generator", Home, 1, 700.0, 26.0),
    r("plasma_cannon", Home, 1, 800.0, 30.0),
    r("turret", Colony, 1, 0.0, 14.0),
    r("factory", Beachhead, 1, 0.0, 0.0),
    r("turret", Beachhead, 1, 0.0, 0.0),
    r("factory", Beachhead, 2, 0.0, 16.0),
    r("robotics_bay", Beachhead, 1, 0.0, 20.0),
];

const TURTLE_BUILDS: &[Rule] = &[
    r("factory", Home, 1, 25.0, 0.0),
    r("research_lab", Home, 1, 40.0, 4.0),
    r("turret", Home, 2, 90.0, 6.0),
    r("research_lab", Home, 2, 200.0, 11.0),
    r("turret", Home, 4, 260.0, 12.0),
    r("bunker", Home, 2, 280.0, 13.0),
    r("missile_battery", Home, 3, 300.0, 14.0),
    r("radar_station", Home, 1, 300.0, 12.0),
    r("shield_generator", Home, 2, 350.0, 16.0),
    r("laser_turret", Home, 3, 360.0, 16.0),
    r("shipyard", Home, 1, 360.0, 14.0),
    r("robotics_bay", Home, 1, 380.0, 16.0),
    r("plasma_cannon", Home, 3, 450.0, 20.0),
    r("research_lab", Home, 3, 500.0, 22.0),
    r("gravimetric_beacon", Home, 1, 500.0, 20.0),
    r("seismic_sensor", Home, 1, 500.0, 20.0),
    r("shipyard", Home, 2, 700.0, 28.0),
    r("factory", Home, 2, 700.0, 28.0),
    r("deep_space_array", Home, 1, 900.0, 30.0),
    r("turret", Colony, 2, 0.0, 10.0),
    r("missile_battery", Colony, 1, 0.0, 14.0),
    r("shield_generator", Colony, 1, 0.0, 24.0),
    r("plasma_cannon", Colony, 1, 0.0, 26.0),
    r("factory", Beachhead, 1, 0.0, 0.0),
    r("turret", Beachhead, 3, 0.0, 0.0),
    r("bunker", Beachhead, 1, 0.0, 14.0),
];

const ARMADA_BUILDS: &[Rule] = &[
    r("factory", Home, 1, 20.0, 0.0),
    r("shipyard", Home, 1, 60.0, 4.0),
    r("research_lab", Home, 1, 120.0, 7.0),
    r("turret", Home, 1, 180.0, 9.0),
    r("shipyard", Home, 2, 240.0, 12.0),
    r("missile_battery", Home, 2, 300.0, 14.0),
    r("research_lab", Home, 2, 420.0, 20.0),
    r("shipyard", Home, 3, 480.0, 22.0),
    r("deep_space_array", Home, 1, 600.0, 22.0),
    r("shield_generator", Home, 1, 600.0, 24.0),
    r("shipyard", Home, 4, 800.0, 34.0),
    r("turret", Colony, 1, 0.0, 12.0),
    r("missile_battery", Colony, 1, 0.0, 16.0),
    r("shipyard", Colony, 1, 0.0, 26.0),
    r("factory", Beachhead, 1, 0.0, 0.0),
    r("turret", Beachhead, 2, 0.0, 0.0),
];

const EXPANDER_BUILDS: &[Rule] = &[
    r("factory", Home, 1, 25.0, 0.0),
    r("shipyard", Home, 1, 90.0, 5.0),
    r("research_lab", Home, 1, 110.0, 6.0),
    r("turret", Home, 1, 200.0, 9.0),
    r("research_lab", Home, 2, 360.0, 16.0),
    r("missile_battery", Home, 1, 360.0, 16.0),
    r("shipyard", Home, 2, 400.0, 18.0),
    r("robotics_bay", Home, 1, 420.0, 18.0),
    r("factory", Home, 2, 500.0, 22.0),
    r("turret", Home, 3, 500.0, 22.0),
    r("shield_generator", Home, 1, 600.0, 26.0),
    r("shipyard", Home, 3, 700.0, 30.0),
    r("turret", Colony, 1, 0.0, 8.0),
    r("missile_battery", Colony, 1, 0.0, 16.0),
    r("factory", Colony, 1, 0.0, 22.0),
    r("shipyard", Colony, 1, 0.0, 28.0),
    r("factory", Beachhead, 1, 0.0, 0.0),
    r("turret", Beachhead, 2, 0.0, 0.0),
];

const BALANCED_RESEARCH: &[&str] = &[
    "deep_core_drills", "guided_missiles", "composite_armor", "automated_logistics", "robotics", "lasers",
    "arcology", "ion_drives", "phased_lasers", "deflector_shields", "shaped_charges", "ablative_hulls",
    "reinforced_structures", "plasma_weapons", "reactive_armor", "molecular_refining", "capital_ships",
    "targeting_ai", "ballistics", "heavy_robotics", "nanite_repair", "fusion_afterburners", "depleted_uranium",
    "shield_harmonics", "personal_shields", "ion_weapons", "railguns", "plasma_overcharge", "neutronium",
];

const RUSHER_RESEARCH: &[&str] = &[
    "guided_missiles", "ion_drives", "deep_core_drills", "composite_armor", "servo_actuators",
    "fusion_afterburners", "shaped_charges", "lasers", "automated_logistics", "ablative_hulls", "robotics",
    "ballistics", "depleted_uranium", "targeting_ai", "phased_lasers", "arcology", "ion_weapons",
    "capital_ships", "plasma_weapons", "railguns",
];

const TURTLE_RESEARCH: &[&str] = &[
    "reinforced_structures", "deep_core_drills", "lasers", "fortification", "guided_missiles",
    "deflector_shields", "automated_logistics", "composite_armor", "phased_lasers", "arcology", "robotics",
    "shield_harmonics", "phased_array", "plasma_weapons", "reactive_armor", "molecular_refining",
    "seismic_mapping", "gravimetric_detection", "nanite_repair", "heavy_robotics", "personal_shields",
    "ablative_hulls", "ion_drives", "capital_ships", "plasma_overcharge", "neutronium",
];

const ARMADA_RESEARCH: &[&str] = &[
    "ion_drives", "guided_missiles", "deep_core_drills", "composite_armor", "lasers", "ablative_hulls",
    "automated_logistics", "shaped_charges", "fusion_afterburners", "phased_lasers", "arcology",
    "capital_ships", "plasma_weapons", "ion_weapons", "deflector_shields", "molecular_refining",
    "shield_harmonics", "plasma_overcharge", "phased_array", "deep_space_scanning",
];

const EXPANDER_RESEARCH: &[&str] = &[
    "deep_core_drills", "automated_logistics", "arcology", "ion_drives", "guided_missiles",
    "molecular_refining", "composite_armor", "robotics", "lasers", "reinforced_structures", "ablative_hulls",
    "shaped_charges", "phased_lasers", "capital_ships", "plasma_weapons", "fusion_afterburners",
];

pub fn plan(style: BotStyle) -> Plan {
    match style {
        BotStyle::Rusher => Plan {
            builds: RUSHER_BUILDS,
            research: RUSHER_RESEARCH,
            ground: &[("trooper", 3.0), ("scout_rover", 1.0), ("tank", 2.0), ("lancer", 2.0), ("sentinel", 1.5), ("flak", 0.6)],
            ships: &[("fighter", 3.0), ("bomber", 3.0), ("missile_frigate", 2.0), ("ion_frigate", 0.5), ("battlecruiser", 1.0)],
            garrison: 10,
            attack_time: 0.6,
            expansions: 0,
            expand_time: 1.3,
            invade_time: 0.6,
            labs: -1,
            income_mix: [1.0, 0.55, 0.35],
        },
        BotStyle::Turtle => Plan {
            builds: TURTLE_BUILDS,
            research: TURTLE_RESEARCH,
            ground: &[("tank", 3.0), ("lancer", 2.0), ("flak", 2.0), ("artillery", 2.0), ("sentinel", 2.0), ("repair_bot", 0.8), ("juggernaut", 3.0)],
            ships: &[("missile_frigate", 2.0), ("battlecruiser", 4.0), ("ion_frigate", 1.0), ("bomber", 1.0), ("fighter", 1.0)],
            garrison: 24,
            attack_time: 1.6,
            expansions: -1,
            expand_time: 1.2,
            invade_time: 1.6,
            labs: 1,
            income_mix: [1.0, 0.7, 0.45],
        },
        BotStyle::Armada => Plan {
            builds: ARMADA_BUILDS,
            research: ARMADA_RESEARCH,
            ground: &[("trooper", 1.0), ("lancer", 2.0), ("flak", 2.0), ("tank", 1.0)],
            ships: &[("fighter", 3.0), ("bomber", 3.0), ("missile_frigate", 3.0), ("ion_frigate", 1.5), ("battlecruiser", 3.0)],
            garrison: 8,
            attack_time: 0.85,
            expansions: 0,
            expand_time: 1.0,
            invade_time: 1.2,
            labs: 0,
            income_mix: [1.0, 0.65, 0.5],
        },
        BotStyle::Expander => Plan {
            builds: EXPANDER_BUILDS,
            research: EXPANDER_RESEARCH,
            ground: &[("trooper", 2.0), ("tank", 2.0), ("lancer", 2.0), ("sentinel", 1.0), ("flak", 1.0)],
            ships: &[("fighter", 2.0), ("bomber", 2.0), ("missile_frigate", 2.0), ("battlecruiser", 2.0), ("ion_frigate", 0.5)],
            garrison: 10,
            attack_time: 1.1,
            expansions: 3,
            expand_time: 0.55,
            invade_time: 1.0,
            labs: 0,
            income_mix: [1.0, 0.6, 0.4],
        },
        BotStyle::Balanced | BotStyle::Random => Plan {
            builds: BALANCED_BUILDS,
            research: BALANCED_RESEARCH,
            ground: &[
                ("trooper", 2.0),
                ("lancer", 2.0),
                ("tank", 3.0),
                ("flak", 1.0),
                ("artillery", 1.0),
                ("sentinel", 2.0),
                ("repair_bot", 0.6),
                ("juggernaut", 2.0),
                ("scout_rover", 0.4),
            ],
            ships: &[("fighter", 2.0), ("bomber", 2.0), ("missile_frigate", 3.0), ("ion_frigate", 1.0), ("battlecruiser", 3.0)],
            garrison: 14,
            attack_time: 1.0,
            expansions: 0,
            expand_time: 1.0,
            invade_time: 1.0,
            labs: 0,
            income_mix: [1.0, 0.6, 0.4],
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cc_core::ContentDb;

    /// Every id a plan names exists (a typo would silently weaken the bot).
    #[test]
    fn plans_name_existing_content() {
        let db = ContentDb::embedded();
        for style in BotStyle::ALL {
            let p = plan(style);
            for rule in p.builds {
                assert!(db.building_kind(rule.kind).is_some(), "{style:?}: building {}", rule.kind);
            }
            for t in p.research {
                assert!(db.tech_kind(t).is_some(), "{style:?}: tech {t}");
            }
            for (u, w) in p.ground.iter().chain(p.ships) {
                assert!(db.unit_kind(u).is_some(), "{style:?}: unit {u}");
                assert!(*w > 0.0);
            }
        }
    }
}
