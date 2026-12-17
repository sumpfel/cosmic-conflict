//! Game content (units, buildings, research, combat rules), defined in `data/*.ron` and embedded
//! at compile time.
//!
//! String ids in the files are resolved to compact numeric kinds (`u16` indices) and validated
//! when the database is loaded. The content hash is compared between client and server.

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};

use crate::Res;
use crate::item::{Amounts, Inventory, ItemDef, ItemKind, milli};
use crate::research::{Stat, TechDef, TechKind};

pub type UnitKind = u16;
pub type BuildingKind = u16;

/// Item amounts as written in the data files (costs, income per second):
/// `(metal: 100, crystal: 50)`, or `()` for free. Any resource item from `data/items.ron` works.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cost {
    written: Vec<(String, f32)>,
    /// Resolved when the content is loaded.
    pub amounts: Amounts,
}

impl Cost {
    pub fn is_zero(&self) -> bool {
        self.amounts.is_empty()
    }

    fn resolve(&mut self, owner: &str, ids: &HashMap<String, ItemKind>, items: &[ItemDef]) -> Result<(), String> {
        for (name, value) in &self.written {
            let kind = *ids.get(name).ok_or_else(|| format!("{owner}: unknown item {name}"))?;
            if items[kind as usize].resource.is_none() {
                return Err(format!("{owner}: {name} is not a resource, so it cannot be a cost or income"));
            }
            if !value.is_finite() || *value < 0.0 {
                return Err(format!("{owner}: {name} cannot be negative"));
            }
            self.amounts.add(kind, milli(*value));
        }
        Ok(())
    }
}

impl<'de> Deserialize<'de> for Cost {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Written;
        impl<'de> serde::de::Visitor<'de> for Written {
            type Value = Cost;

            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("item amounts like (metal: 100)")
            }

            fn visit_unit<E>(self) -> Result<Cost, E> {
                Ok(Cost::default())
            }

            fn visit_map<M: serde::de::MapAccess<'de>>(self, mut map: M) -> Result<Cost, M::Error> {
                let mut cost = Cost::default();
                while let Some(entry) = map.next_entry::<String, f32>()? {
                    cost.written.push(entry);
                }
                Ok(cost)
            }
        }
        d.deserialize_any(Written)
    }
}

impl Serialize for Cost {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_map(self.written.iter().map(|(k, v)| (k, v)))
    }
}

/// The header every content row shares (units, buildings, items). Code that only needs these
/// works for all three; what a thing *does* is in its optional components.
pub trait Def {
    fn id(&self) -> &str;
    fn name(&self) -> &str;
    fn description(&self) -> &str;
    fn tags(&self) -> &[String];
    fn model(&self) -> &str;
    fn icon(&self) -> &str;
    /// No longer offered; the row stays so that old ids keep resolving.
    fn obsolete(&self) -> bool;
}

macro_rules! impl_def {
    ($($t:ty),*) => {$(
        impl Def for $t {
            fn id(&self) -> &str { &self.id }
            fn name(&self) -> &str { &self.name }
            fn description(&self) -> &str { &self.description }
            fn tags(&self) -> &[String] { &self.tags }
            fn model(&self) -> &str { &self.model }
            fn icon(&self) -> &str { &self.icon }
            fn obsolete(&self) -> bool { self.obsolete }
        }
    )*};
}

impl_def!(UnitDef, BuildingDef, ItemDef);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Domain {
    /// Walks on a planet's surface.
    Ground,
    /// Flies through space (and hovers in low orbit over planets).
    Space,
}

/// What a weapon does to armour and shields (multipliers in `data/combat.ron`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum DamageKind {
    /// Bullets, cannon shells, railgun slugs.
    #[default]
    Kinetic,
    /// Beams: precise, good against light targets, reflected by heavy plating.
    Laser,
    /// Missiles, bombs, shells: cracks buildings, usually with splash.
    Explosive,
    /// Superheated plasma: melts heavy armour.
    Plasma,
    /// Ion / EMP: tears down shields, weak against bare hulls.
    Ion,
}

impl DamageKind {
    pub const ALL: [DamageKind; 5] = [DamageKind::Kinetic, DamageKind::Laser, DamageKind::Explosive, DamageKind::Plasma, DamageKind::Ion];

    pub fn label(self) -> &'static str {
        match self {
            DamageKind::Kinetic => "Kinetic",
            DamageKind::Laser => "Laser",
            DamageKind::Explosive => "Explosive",
            DamageKind::Plasma => "Plasma",
            DamageKind::Ion => "Ion",
        }
    }
}

/// How a target's hull takes damage.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ArmorClass {
    /// Infantry, drones, scouts, probes.
    #[default]
    Light,
    /// Walkers, robots, fighters, frigates.
    Medium,
    /// Tanks, heavy mechs, capital ships.
    Heavy,
    /// Buildings.
    Structure,
}

impl ArmorClass {
    pub const ALL: [ArmorClass; 4] = [ArmorClass::Light, ArmorClass::Medium, ArmorClass::Heavy, ArmorClass::Structure];

    pub fn label(self) -> &'static str {
        match self {
            ArmorClass::Light => "Light",
            ArmorClass::Medium => "Medium",
            ArmorClass::Heavy => "Heavy",
            ArmorClass::Structure => "Structure",
        }
    }
}

fn structure() -> ArmorClass {
    ArmorClass::Structure
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Weapon {
    pub damage: f32,
    pub range: f32,
    /// Seconds between shots.
    pub cooldown: f32,
    /// Can hit targets on a planet's surface.
    pub ground: bool,
    /// Can hit ships.
    pub space: bool,
    #[serde(default)]
    pub kind: DamageKind,
    /// Radius (m) around the target in which other enemies take `CombatRules::splash_damage`.
    #[serde(default)]
    pub splash: f32,
}

/// Detection ranges in metres. The simulation does not hide anything yet (fog of war is a
/// separate feature); these values say what each sensor is meant to reveal:
///
/// * `sight`: optical — full information within range, blocked by the planet's horizon.
/// * `radar`: contacts on the planet's surface and in low orbit, through the horizon, without
///   unit types (blips).
/// * `seismic`: moving ground units on the *same planet* through the horizon.
/// * `deep`: ships in open space (long range, no ground contacts).
/// * `detect`: reveals stealthed units. The simulation already uses this one: a stealthed unit
///   cannot be targeted by a player unless one of their detectors is in range.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sensors {
    pub sight: f32,
    pub radar: f32,
    pub seismic: f32,
    pub deep: f32,
    pub detect: f32,
}

impl Sensors {
    /// The largest range of any sensor.
    pub fn max_range(&self) -> f32 {
        self.sight.max(self.radar).max(self.seismic).max(self.deep).max(self.detect)
    }
}

/// An effect on the owner's own things nearby (shield generators, repair robots).
/// Affects buildings and ground units on the same planet (ships only when the source flies).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Aura {
    pub radius: f32,
    /// Extra shield capacity for everything in range (the strongest aura counts, no stacking).
    pub shield: f32,
    /// Shield points per second recharged by the aura.
    pub shield_regen: f32,
    /// Hit points per second restored to damaged units and finished buildings in range.
    pub repair: f32,
}

/// Where a building is listed in the build menu.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum BuildGroup {
    #[default]
    Economy,
    Production,
    Research,
    Defence,
    Sensors,
}

impl BuildGroup {
    pub const ALL: [BuildGroup; 5] = [BuildGroup::Economy, BuildGroup::Production, BuildGroup::Research, BuildGroup::Defence, BuildGroup::Sensors];

    pub fn label(self) -> &'static str {
        match self {
            BuildGroup::Economy => "Economy",
            BuildGroup::Production => "Production",
            BuildGroup::Research => "Research",
            BuildGroup::Defence => "Defence",
            BuildGroup::Sensors => "Sensors",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UnitDef {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub domain: Domain,
    pub cost: Cost,
    /// A colonizer's starter cargo: taken from the planet it is trained on, in addition to
    /// `cost`, and put into the storage of the building it founds.
    #[serde(default)]
    pub cargo: Cost,
    /// Training time in seconds.
    pub time: f32,
    pub pop: u32,
    pub hp: f32,
    #[serde(default)]
    pub armor_class: ArmorClass,
    /// Subtracted from every hit on the hull (see `CombatRules::min_damage`).
    #[serde(default)]
    pub armor: f32,
    /// Shield points that absorb damage before the hull.
    #[serde(default)]
    pub shield: f32,
    /// Shield points per second, after `CombatRules::shield_delay` seconds without a hit.
    #[serde(default)]
    pub shield_regen: f32,
    /// Metres per second.
    pub speed: f32,
    /// Collision / selection radius in metres.
    pub radius: f32,
    #[serde(default)]
    pub weapon: Option<Weapon>,
    #[serde(default)]
    pub sensors: Sensors,
    /// Cannot be targeted unless an enemy detector is in range (firing reveals it briefly).
    #[serde(default)]
    pub stealth: bool,
    #[serde(default)]
    pub aura: Option<Aura>,
    #[serde(default)]
    pub builds: Vec<String>,
    /// Founds its building on arrival and is used up.
    #[serde(default)]
    pub colonizer: bool,
    /// The player's own body in first-person mode: never trained, spawned at the base on
    /// `GameCommand::EnterFirstPerson`, moved by the client, takes no orders.
    #[serde(default)]
    pub avatar: bool,
    /// The player's own ship: never trained, waits on the landing pad next to the base, flown
    /// from first person (`GameCommand::Board`), takes no orders.
    #[serde(default)]
    pub personal_ship: bool,
    /// Grams the unit's bag holds (avatar only; 0 = no bag). See `GameCommand::Pickup`.
    #[serde(default)]
    pub bag: u64,
    /// Research needed before it can be trained.
    #[serde(default)]
    pub tech: Vec<String>,
    /// Tags research effects can target. "unit" and "ground" / "ship" are added on load.
    #[serde(default)]
    pub tags: Vec<String>,
    /// Model key for the client.
    pub model: String,
    #[serde(default)]
    pub icon: String,
    #[serde(default)]
    pub obsolete: bool,
    /// How many of these every player begins with.
    #[serde(default)]
    pub start: u32,
}

impl UnitDef {
    /// What training it takes from the planet's stock: `cost` plus the starter `cargo`.
    pub fn price(&self) -> Amounts {
        let mut all = self.cost.amounts.clone();
        all.add_all(&self.cargo.amounts);
        all
    }

    /// Moved by its player's client (avatar or personal ship): takes no orders, not trained.
    pub fn piloted(&self) -> bool {
        self.avatar || self.personal_ship
    }
}

/// A building that is a container: while finished it holds part of its planet's stock, and the
/// avatar can put items in and take them out (`GameCommand::Deposit` / `Withdraw`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Storage {
    /// Kilograms it holds (items weigh `mass` grams per unit).
    pub capacity: f32,
    /// Only items with one of these tags fit; empty = everything.
    #[serde(default)]
    pub filter: Vec<String>,
}

impl Storage {
    /// A fresh, empty container of this size.
    pub fn container(&self) -> Inventory {
        Inventory { max_mass: Some((self.capacity * 1000.0) as u64), filter: self.filter.clone(), items: Amounts::default() }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BuildingDef {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub group: BuildGroup,
    pub cost: Cost,
    /// Construction time in seconds (one builder).
    pub time: f32,
    pub hp: f32,
    #[serde(default = "structure")]
    pub armor_class: ArmorClass,
    #[serde(default)]
    pub armor: f32,
    #[serde(default)]
    pub shield: f32,
    #[serde(default)]
    pub shield_regen: f32,
    pub radius: f32,
    #[serde(default)]
    pub pop: u32,
    #[serde(default)]
    pub income: Cost,
    #[serde(default)]
    pub trains: Vec<String>,
    /// Finished buildings the owner needs before this one can be started.
    #[serde(default)]
    pub requires: Vec<String>,
    /// Research needed before it can be built.
    #[serde(default)]
    pub tech: Vec<String>,
    /// Runs research projects (`data/research.ron`).
    #[serde(default)]
    pub research: bool,
    /// Holds items of its planet's stock (see [`Storage`]).
    #[serde(default)]
    pub storage: Option<Storage>,
    #[serde(default)]
    pub extracts: bool,
    #[serde(default)]
    pub rate: f32,
    #[serde(default)]
    pub weapon: Option<Weapon>,
    #[serde(default)]
    pub sensors: Sensors,
    #[serde(default)]
    pub aura: Option<Aura>,
    #[serde(default)]
    pub core: bool,
    /// Tags research effects can target. "building" is added on load.
    #[serde(default)]
    pub tags: Vec<String>,
    pub model: String,
    #[serde(default)]
    pub icon: String,
    #[serde(default)]
    pub obsolete: bool,
    /// The building every player begins with (exactly one row).
    #[serde(default)]
    pub start: bool,
}

/// Damage multipliers of one damage kind against each armour class and against shields.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Multipliers {
    pub light: f32,
    pub medium: f32,
    pub heavy: f32,
    pub structure: f32,
    pub shield: f32,
}

impl Multipliers {
    pub fn vs(&self, class: ArmorClass) -> f32 {
        match class {
            ArmorClass::Light => self.light,
            ArmorClass::Medium => self.medium,
            ArmorClass::Heavy => self.heavy,
            ArmorClass::Structure => self.structure,
        }
    }
}

/// `data/combat.ron`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CombatRules {
    pub multipliers: BTreeMap<DamageKind, Multipliers>,
    /// A hit always does at least this fraction of its (multiplied) damage, whatever the armour.
    pub min_damage: f32,
    /// Seconds without being hit before shields recharge.
    pub shield_delay: f32,
    /// Fraction of a weapon's damage dealt to the other enemies in its splash radius.
    pub splash_damage: f32,
    /// Seconds a stealthed unit can be targeted by everyone after it fired.
    pub reveal_time: f32,
}

impl CombatRules {
    pub fn mult(&self, kind: DamageKind) -> Multipliers {
        self.multipliers[&kind]
    }

    /// Applies a hit of `damage` to a target with `shield` points left (reduced in place).
    /// Returns the damage that reaches the hull.
    pub fn hit(&self, damage: f32, kind: DamageKind, class: ArmorClass, armor: f32, shield: &mut f32) -> f32 {
        let m = self.mult(kind);
        let mut rest = damage;
        if *shield > 0.0 && m.shield > 0.0 {
            let against_shield = damage * m.shield;
            let absorbed = against_shield.min(*shield);
            *shield -= absorbed;
            rest = damage * (1.0 - absorbed / against_shield);
        }
        if rest <= 0.0 {
            return 0.0;
        }
        let hull = rest * m.vs(class);
        (hull - armor).max(hull * self.min_damage)
    }
}

/// The loaded, validated content with resolved references.
#[derive(Clone, Debug)]
pub struct ContentDb {
    pub items: Vec<ItemDef>,
    pub units: Vec<UnitDef>,
    pub buildings: Vec<BuildingDef>,
    pub techs: Vec<TechDef>,
    pub combat: CombatRules,
    /// Per unit: the building kinds it can build.
    pub unit_builds: Vec<Vec<BuildingKind>>,
    /// Per building: the unit kinds it trains.
    pub building_trains: Vec<Vec<UnitKind>>,
    /// Per building: the buildings it requires.
    pub building_requires: Vec<Vec<BuildingKind>>,
    /// Per unit / building / tech: the research it needs.
    pub unit_tech: Vec<Vec<TechKind>>,
    pub building_tech: Vec<Vec<TechKind>>,
    pub tech_requires: Vec<Vec<TechKind>>,
    item_ids: HashMap<String, ItemKind>,
    unit_ids: HashMap<String, UnitKind>,
    building_ids: HashMap<String, BuildingKind>,
    tech_ids: HashMap<String, TechKind>,
    /// FNV-1a over all data files (client and server must agree).
    pub hash: u64,
}

const ITEMS_RON: &str = include_str!("../../../data/items.ron");
const UNITS_RON: &str = include_str!("../../../data/units.ron");
const BUILDINGS_RON: &str = include_str!("../../../data/buildings.ron");
const RESEARCH_RON: &str = include_str!("../../../data/research.ron");
const COMBAT_RON: &str = include_str!("../../../data/combat.ron");

pub fn fnv1a(hash: u64, bytes: &[u8]) -> u64 {
    let mut h = hash;
    for b in bytes {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100_0000_01b3);
    }
    h
}

pub const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;

fn index<T: Def>(items: &[T], what: &str) -> Result<HashMap<String, u16>, String> {
    let mut ids = HashMap::new();
    for (i, x) in items.iter().enumerate() {
        if ids.insert(x.id().to_string(), i as u16).is_some() {
            return Err(format!("duplicate {what} id {}", x.id()));
        }
    }
    Ok(ids)
}

fn resolve(ids: &HashMap<String, u16>, owner: &str, what: &str, list: &[String]) -> Result<Vec<u16>, String> {
    list.iter().map(|id| ids.get(id).copied().ok_or_else(|| format!("{owner}: unknown {what} {id}"))).collect()
}

fn check_weapon(owner: &str, w: &Option<Weapon>) -> Result<(), String> {
    if let Some(w) = w
        && (w.damage <= 0.0 || w.range <= 0.0 || w.cooldown <= 0.0 || w.splash < 0.0 || !(w.ground || w.space))
    {
        return Err(format!("{owner}: a weapon needs positive damage, range and cooldown and something to hit"));
    }
    Ok(())
}

impl ContentDb {
    /// The content compiled into the binary.
    pub fn embedded() -> Self {
        Self::load(ITEMS_RON, UNITS_RON, BUILDINGS_RON, RESEARCH_RON, COMBAT_RON).expect("embedded content is valid")
    }

    pub fn load(items_ron: &str, units_ron: &str, buildings_ron: &str, research_ron: &str, combat_ron: &str) -> Result<Self, String> {
        let items: Vec<ItemDef> = ron::from_str(items_ron).map_err(|e| format!("items.ron: {e}"))?;
        let mut units: Vec<UnitDef> = ron::from_str(units_ron).map_err(|e| format!("units.ron: {e}"))?;
        let mut buildings: Vec<BuildingDef> = ron::from_str(buildings_ron).map_err(|e| format!("buildings.ron: {e}"))?;
        let mut techs: Vec<TechDef> = ron::from_str(research_ron).map_err(|e| format!("research.ron: {e}"))?;
        let combat: CombatRules = ron::from_str(combat_ron).map_err(|e| format!("combat.ron: {e}"))?;
        let item_ids = index(&items, "item")?;
        let unit_ids = index(&units, "unit")?;
        let building_ids = index(&buildings, "building")?;
        let mut tech_ids = HashMap::new();
        for (i, t) in techs.iter().enumerate() {
            if tech_ids.insert(t.id.clone(), i as u16).is_some() {
                return Err(format!("duplicate tech id {}", t.id));
            }
        }
        for i in &items {
            check_weapon(&i.id, &i.weapon)?;
            if i.weapon.is_some() && i.portable.is_none() {
                return Err(format!("item {}: a weapon must be portable so that it can be held", i.id));
            }
        }
        for r in Res::ALL {
            let row = items.get(r.item() as usize);
            if !row.is_some_and(|i| i.id == r.label().to_lowercase() && i.resource.is_some()) {
                return Err(format!("items.ron: row {} must be the resource {}", r.item() + 1, r.label().to_lowercase()));
            }
        }
        for u in &mut units {
            u.cost.resolve(&u.id, &item_ids, &items)?;
            u.cargo.resolve(&u.id, &item_ids, &items)?;
        }
        for b in &mut buildings {
            b.cost.resolve(&b.id, &item_ids, &items)?;
            b.income.resolve(&b.id, &item_ids, &items)?;
        }
        for t in &mut techs {
            t.cost.resolve(&t.id, &item_ids, &items)?;
        }

        let mut unit_builds = Vec::new();
        let mut unit_tech = Vec::new();
        for u in &units {
            unit_builds.push(resolve(&building_ids, &u.id, "building", &u.builds)?);
            unit_tech.push(resolve(&tech_ids, &u.id, "tech", &u.tech)?);
        }
        let mut building_trains = Vec::new();
        let mut building_requires = Vec::new();
        let mut building_tech = Vec::new();
        for b in &buildings {
            building_trains.push(resolve(&unit_ids, &b.id, "unit", &b.trains)?);
            building_requires.push(resolve(&building_ids, &b.id, "building", &b.requires)?);
            building_tech.push(resolve(&tech_ids, &b.id, "tech", &b.tech)?);
        }
        let tech_requires = techs.iter().map(|t| resolve(&tech_ids, &t.id, "tech", &t.requires)).collect::<Result<Vec<_>, _>>()?;

        for u in &units {
            if u.hp <= 0.0 || u.speed <= 0.0 || u.time <= 0.0 {
                return Err(format!("unit {}: hp, speed and time must be positive", u.id));
            }
            if u.colonizer && u.domain != Domain::Space {
                return Err(format!("unit {}: colonizers must fly", u.id));
            }
            if !u.cargo.is_zero() && !u.colonizer {
                return Err(format!("unit {}: only a colonizer carries a starter cargo", u.id));
            }
            if u.avatar && (u.domain != Domain::Ground || u.pop != 0 || u.colonizer || !u.builds.is_empty()) {
                return Err(format!("unit {}: an avatar walks, needs no housing and builds nothing", u.id));
            }
            if u.bag > 0 && !u.avatar {
                return Err(format!("unit {}: only an avatar has a bag", u.id));
            }
            if u.personal_ship && (u.domain != Domain::Space || u.pop != 0 || u.colonizer || u.avatar) {
                return Err(format!("unit {}: a personal ship flies and needs no housing", u.id));
            }
            if u.sensors.sight <= 0.0 {
                return Err(format!("unit {}: needs a sight range", u.id));
            }
            if u.armor < 0.0 || u.shield < 0.0 || u.shield_regen < 0.0 {
                return Err(format!("unit {}: armour and shields cannot be negative", u.id));
            }
            check_weapon(&u.id, &u.weapon)?;
        }
        for b in &buildings {
            if b.hp <= 0.0 || b.time <= 0.0 || b.radius <= 0.0 {
                return Err(format!("building {}: hp, time and radius must be positive", b.id));
            }
            if let Some(st) = &b.storage
                && (!st.capacity.is_finite() || st.capacity <= 0.0)
            {
                return Err(format!("building {}: storage needs a positive capacity", b.id));
            }
            if b.extracts && b.rate <= 0.0 {
                return Err(format!("building {}: an extractor needs a rate", b.id));
            }
            if b.sensors.sight <= 0.0 {
                return Err(format!("building {}: needs a sight range", b.id));
            }
            if b.armor < 0.0 || b.shield < 0.0 || b.shield_regen < 0.0 {
                return Err(format!("building {}: armour and shields cannot be negative", b.id));
            }
            check_weapon(&b.id, &b.weapon)?;
        }
        for t in &techs {
            if t.time <= 0.0 || t.tier == 0 {
                return Err(format!("tech {}: time and tier must be positive", t.id));
            }
            for e in &t.effects {
                if e.mul < 0.0 || !e.add.is_finite() || !e.mul.is_finite() {
                    return Err(format!("tech {}: invalid effect on {:?}", t.id, e.stat));
                }
                if e.damage.is_some() && !matches!(e.stat, Stat::Damage | Stat::Range | Stat::Cooldown | Stat::Splash) {
                    return Err(format!("tech {}: `damage` only filters weapon stats", t.id));
                }
            }
        }
        // Prerequisites come from lower tiers (so the tree has no cycles).
        for (k, t) in techs.iter().enumerate() {
            for r in &tech_requires[k] {
                if techs[*r as usize].tier >= t.tier {
                    return Err(format!("tech {}: requires {} of the same or a higher tier", t.id, techs[*r as usize].id));
                }
            }
        }
        for k in DamageKind::ALL {
            if !combat.multipliers.contains_key(&k) {
                return Err(format!("combat.ron: no multipliers for {k:?}"));
            }
        }
        if !(0.0..=1.0).contains(&combat.min_damage) || !(0.0..=1.0).contains(&combat.splash_damage) {
            return Err("combat.ron: min_damage and splash_damage are fractions".into());
        }
        if buildings.iter().any(|b| b.start && b.storage.is_none()) {
            return Err("the `start` building needs `storage`: the start stock goes into it".into());
        }
        if buildings.iter().filter(|b| b.start).count() != 1 {
            return Err("exactly one building needs `start: true`".into());
        }
        if !units.iter().any(|u| u.start > 0 && u.domain == Domain::Ground) {
            return Err("at least one ground unit needs a `start` count".into());
        }

        // Implicit tags for research effects.
        for u in &mut units {
            u.tags.push("unit".into());
            u.tags.push(if u.domain == Domain::Ground { "ground" } else { "ship" }.into());
        }
        for b in &mut buildings {
            b.tags.push("building".into());
        }
        let mut hash = FNV_OFFSET;
        for file in [items_ron, units_ron, buildings_ron, research_ron, combat_ron] {
            hash = fnv1a(hash, file.as_bytes());
        }
        Ok(ContentDb {
            items,
            units,
            buildings,
            techs,
            combat,
            unit_builds,
            building_trains,
            building_requires,
            unit_tech,
            building_tech,
            tech_requires,
            item_ids,
            unit_ids,
            building_ids,
            tech_ids,
            hash,
        })
    }

    pub fn item_kind(&self, id: &str) -> Option<ItemKind> {
        self.item_ids.get(id).copied()
    }

    pub fn item(&self, k: ItemKind) -> &ItemDef {
        &self.items[k as usize]
    }

    /// The items the player's stock holds, with their interface colour.
    pub fn resources(&self) -> impl Iterator<Item = (ItemKind, &ItemDef, (u8, u8, u8))> {
        self.items.iter().enumerate().filter_map(|(k, i)| Some((k as ItemKind, i, i.resource?.color)))
    }

    pub fn unit_kind(&self, id: &str) -> Option<UnitKind> {
        self.unit_ids.get(id).copied()
    }

    /// The unit used as the player's body in first-person mode.
    pub fn avatar_kind(&self) -> Option<UnitKind> {
        self.units.iter().position(|u| u.avatar).map(|k| k as UnitKind)
    }

    /// The unit every player gets as a personal ship on the landing pad.
    pub fn personal_ship_kind(&self) -> Option<UnitKind> {
        self.units.iter().position(|u| u.personal_ship).map(|k| k as UnitKind)
    }

    pub fn building_kind(&self, id: &str) -> Option<BuildingKind> {
        self.building_ids.get(id).copied()
    }

    pub fn tech_kind(&self, id: &str) -> Option<TechKind> {
        self.tech_ids.get(id).copied()
    }

    pub fn unit(&self, k: UnitKind) -> &UnitDef {
        &self.units[k as usize]
    }

    pub fn building(&self, k: BuildingKind) -> &BuildingDef {
        &self.buildings[k as usize]
    }

    pub fn tech(&self, k: TechKind) -> &TechDef {
        &self.techs[k as usize]
    }

    /// Units and buildings that need this tech (for the research screen).
    pub fn unlocked_by(&self, tech: TechKind) -> (Vec<UnitKind>, Vec<BuildingKind>) {
        let units = (0..self.units.len() as UnitKind).filter(|k| self.unit_tech[*k as usize].contains(&tech)).collect();
        let buildings = (0..self.buildings.len() as BuildingKind).filter(|k| self.building_tech[*k as usize].contains(&tech)).collect();
        (units, buildings)
    }

    /// Buildings that can run research.
    pub fn labs(&self) -> impl Iterator<Item = BuildingKind> + '_ {
        (0..self.buildings.len() as BuildingKind).filter(|k| self.building(*k).research)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_content_loads() {
        let db = ContentDb::embedded();
        assert!(db.units.len() >= 5);
        let cc = db.building_kind("command_center").unwrap();
        assert!(db.building(cc).core);
        assert!(!db.building_trains[cc as usize].is_empty());
        let drone = db.unit_kind("drone").unwrap();
        assert!(db.unit_builds[drone as usize].contains(&db.building_kind("extractor").unwrap()));
        assert!(db.labs().count() >= 1, "research needs a lab");
    }

    #[test]
    fn a_new_resource_is_one_row() {
        let items = ITEMS_RON.trim_end().strip_suffix(']').unwrap().to_string()
            + r#"(id: "water", name: "Water", resource: Some((color: (1, 2, 3))))]"#;
        let units = UNITS_RON.replacen("cost: (metal: 50)", "cost: (metal: 50, water: 2.5)", 1);
        let db = ContentDb::load(&items, &units, BUILDINGS_RON, RESEARCH_RON, COMBAT_RON).unwrap();
        let water = db.item_kind("water").unwrap();
        let drone = db.unit(db.unit_kind("drone").unwrap());
        assert_eq!(drone.cost.amounts.get(water), 2500);
        assert_eq!(db.resources().count(), 4);
    }

    #[test]
    fn broken_item_references_are_reported() {
        let load = |items: &str, units: &str| ContentDb::load(items, units, BUILDINGS_RON, RESEARCH_RON, COMBAT_RON).unwrap_err();
        let typo = UNITS_RON.replacen("cost: (metal: 50)", "cost: (metall: 50)", 1);
        assert!(load(ITEMS_RON, &typo).contains("unknown item metall"));
        let twice = ITEMS_RON.trim_end().strip_suffix(']').unwrap().to_string() + r#"(id: "gas", name: "Gas")]"#;
        assert!(load(&twice, UNITS_RON).contains("duplicate item id gas"));
    }

    #[test]
    fn every_unit_can_be_trained() {
        let db = ContentDb::embedded();
        assert!(db.avatar_kind().is_some(), "first-person mode needs an avatar unit");
        assert!(db.personal_ship_kind().is_some(), "every player gets a personal ship");
        for (k, u) in db.units.iter().enumerate().filter(|(_, u)| !u.piloted()) {
            assert!(db.building_trains.iter().any(|t| t.contains(&(k as UnitKind))), "{} is never trained", u.id);
        }
    }

    #[test]
    fn every_building_can_be_built() {
        let db = ContentDb::embedded();
        for (k, b) in db.buildings.iter().enumerate() {
            assert!(db.unit_builds.iter().any(|t| t.contains(&(k as BuildingKind))), "{} is never built", b.id);
        }
    }

    #[test]
    fn every_tech_does_something() {
        let db = ContentDb::embedded();
        for (k, t) in db.techs.iter().enumerate() {
            let (u, b) = db.unlocked_by(k as TechKind);
            let required = db.tech_requires.iter().any(|r| r.contains(&(k as TechKind)));
            assert!(!t.effects.is_empty() || !u.is_empty() || !b.is_empty() || required, "{} has no effect", t.id);
        }
    }

    #[test]
    fn every_effect_matches_something() {
        let db = ContentDb::embedded();
        for t in &db.techs {
            for e in &t.effects {
                let units = db.units.iter().any(|u| e.matches(&u.tags, u.weapon.as_ref()));
                let buildings = db.buildings.iter().any(|b| e.matches(&b.tags, b.weapon.as_ref()));
                assert!(units || buildings, "{}: the {:?} effect matches nothing", t.id, e.stat);
            }
        }
    }

    #[test]
    fn armour_shields_and_damage_kinds() {
        let db = ContentDb::embedded();
        let c = &db.combat;
        // Armour subtracts, but never below the minimum fraction.
        let mut s = 0.0;
        let light = c.hit(10.0, DamageKind::Kinetic, ArmorClass::Light, 0.0, &mut s);
        let armoured = c.hit(10.0, DamageKind::Kinetic, ArmorClass::Light, 4.0, &mut s);
        let bunker = c.hit(10.0, DamageKind::Kinetic, ArmorClass::Light, 100.0, &mut s);
        assert!(armoured < light && bunker > 0.0 && (bunker - light * c.min_damage).abs() < 1e-4);
        // A shield takes the hit first; ion is better at it than kinetic.
        let mut shield = 50.0;
        assert_eq!(c.hit(10.0, DamageKind::Kinetic, ArmorClass::Heavy, 0.0, &mut shield), 0.0);
        let after_kinetic = shield;
        let mut shield = 50.0;
        c.hit(10.0, DamageKind::Ion, ArmorClass::Heavy, 0.0, &mut shield);
        assert!(shield < after_kinetic);
        // An almost empty shield lets the rest through.
        let mut shield = 1.0;
        assert!(c.hit(20.0, DamageKind::Kinetic, ArmorClass::Medium, 0.0, &mut shield) > 0.0);
        assert_eq!(shield, 0.0);
        // Plasma is the anti-armour weapon, explosives crack buildings.
        assert!(c.mult(DamageKind::Plasma).heavy > c.mult(DamageKind::Kinetic).heavy);
        assert!(c.mult(DamageKind::Explosive).structure > c.mult(DamageKind::Laser).structure);
    }
}
