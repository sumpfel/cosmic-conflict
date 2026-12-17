//! Deterministic star-system generation.
//!
//! A sun sits at the origin. Every player gets an identical **home planet** (Terran, in the
//! habitable zone) on a ring around it. The host picks the planet count: the neutral planets that
//! split evenly are generated for one sector and rotated into every other sector (symmetric and
//! fair); the leftovers go wherever they fit.
//! A neutral's type follows its distance from the sun (`Biome::for_distance`): lava and rock
//! close in, deserts and toxic worlds, temperate worlds, ice, then gas and ice giants (some
//! ringed). Every type has gameplay pros and cons (`Biome::traits`). Resource deposits cover the **whole globe**
//! of every planet (Fibonacci-sphere spread); home planets additionally get a guaranteed
//! cluster next to the start.
//!
//! Generated identically on the server and on every client from the seed (see `rng.rs` for
//! the determinism rules); `StarSystem::hash` is compared after loading.

use std::f32::consts::{PI, TAU};

use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};

use crate::content::{FNV_OFFSET, fnv1a};
use crate::geo;
use crate::rng::{Noise, Rng};
use crate::settings::MatchSettings;
use crate::Res;

pub const SUN_RADIUS: f32 = 110.0;
/// Height above the surface at which ships hover over a planet.
pub const ORBIT_ALTITUDE: f32 = 16.0;
pub const HOME_RADIUS: f32 = 60.0;
pub const NO_PLANET: u16 = u16::MAX;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Biome {
    Terran,
    Desert,
    Ice,
    Volcanic,
    Barren,
    Jungle,
    Toxic,
    /// Jupiter-like: no solid ground, buildings float on the cloud deck.
    GasGiant,
    /// Neptune-like: a cold, blue giant.
    IceGiant,
}

/// What a planet type means for the economy and the army on it (1.0 = normal).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Traits {
    /// Housing of buildings here (farmland feeds more people).
    pub pop: f32,
    /// Extractor speed.
    pub mining: f32,
    /// Construction speed.
    pub build: f32,
    /// Ground unit speed.
    pub speed: f32,
    /// Deposit mix: weights of metal, crystal, gas.
    pub deposits: [f32; 3],
    pub pros: &'static str,
    pub cons: &'static str,
}

impl Biome {
    pub const ALL: [Biome; 9] = [
        Biome::Terran,
        Biome::Desert,
        Biome::Ice,
        Biome::Volcanic,
        Biome::Barren,
        Biome::Jungle,
        Biome::Toxic,
        Biome::GasGiant,
        Biome::IceGiant,
    ];

    pub fn is_giant(self) -> bool {
        matches!(self, Biome::GasGiant | Biome::IceGiant)
    }

    /// Pros and cons of the type. Terran (every home) is the baseline: best for living on.
    pub fn traits(self) -> Traits {
        let t = |pop, mining, build, speed, deposits, pros, cons| Traits { pop, mining, build, speed, deposits, pros, cons };
        match self {
            Biome::Terran => t(1.0, 1.0, 1.0, 1.0, [0.45, 0.3, 0.25], "Fertile farmland: full housing, no weak spot", "Ordinary deposits"),
            Biome::Jungle => t(1.0, 0.9, 0.8, 0.8, [0.3, 0.3, 0.4], "Fertile: full housing, extra gas", "Dense growth: building and ground units 20% slower"),
            Biome::Desert => t(0.7, 1.15, 1.15, 1.1, [0.35, 0.55, 0.1], "Firm sand: building +15%, extractors +15%, rich in crystal", "Little water: housing −30%"),
            Biome::Toxic => t(0.5, 1.2, 0.9, 0.9, [0.2, 0.25, 0.55], "Rich in gas, extractors +20%", "Poisonous air: housing −50%"),
            Biome::Volcanic => t(0.4, 1.4, 0.75, 0.9, [0.6, 0.35, 0.05], "Molten riches: extractors +40%, lots of metal", "Heat: housing −60%, building 25% slower"),
            Biome::Barren => t(0.6, 1.0, 1.25, 1.2, [0.75, 0.15, 0.1], "Low gravity: building +25%, ground units +20% faster", "No air: housing −40%, mostly metal"),
            Biome::Ice => t(0.6, 0.85, 0.85, 0.85, [0.15, 0.7, 0.15], "Frozen crystal fields", "Cold: housing −40%, machines 15% slower"),
            Biome::GasGiant => t(0.3, 1.5, 0.7, 0.7, [0.0, 0.05, 0.95], "Huge, endless gas, extractors +50%", "Floating platforms: housing −70%, no metal, everything slow"),
            Biome::IceGiant => t(0.3, 1.3, 0.7, 0.7, [0.0, 0.45, 0.55], "Huge, gas and crystal, extractors +30%", "Floating platforms: housing −70%, no metal, everything slow"),
        }
    }

    /// The planet type for an orbit `t` times as far from the sun as the home planets;
    /// `roll` in [0, 1) picks between the types of that zone.
    pub fn for_distance(t: f32, roll: f32) -> Biome {
        let pick = |options: &[(f32, Biome)]| options.iter().find(|(p, _)| roll < *p).map_or(options[options.len() - 1].1, |o| o.1);
        if t < 0.7 {
            pick(&[(0.65, Biome::Volcanic), (1.0, Biome::Barren)])
        } else if t < 0.9 {
            pick(&[(0.5, Biome::Desert), (1.0, Biome::Toxic)])
        } else if t < 1.2 {
            pick(&[(0.45, Biome::Terran), (0.8, Biome::Jungle), (1.0, Biome::Desert)])
        } else if t < 1.5 {
            pick(&[(0.7, Biome::Ice), (1.0, Biome::Barren)])
        } else if t < 1.75 {
            pick(&[(0.7, Biome::GasGiant), (1.0, Biome::IceGiant)])
        } else {
            pick(&[(0.6, Biome::IceGiant), (1.0, Biome::GasGiant)])
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Biome::Terran => "Terran",
            Biome::Desert => "Desert",
            Biome::Ice => "Ice",
            Biome::Volcanic => "Volcanic",
            Biome::Barren => "Barren",
            Biome::Jungle => "Jungle",
            Biome::Toxic => "Toxic",
            Biome::GasGiant => "Gas giant",
            Biome::IceGiant => "Ice giant",
        }
    }

    /// Elevation (in [-1, 1]) below which the surface is a flat sea (water, ice, lava, acid).
    pub fn sea_level(self) -> Option<f32> {
        match self {
            Biome::Terran => Some(-0.05),
            Biome::Jungle => Some(-0.12),
            Biome::Ice => Some(-0.1),
            Biome::Volcanic => Some(-0.25),
            Biome::Toxic => Some(-0.15),
            Biome::Desert | Biome::Barren | Biome::GasGiant | Biome::IceGiant => None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Planet {
    pub id: u16,
    pub name: String,
    pub center: Vec3,
    pub radius: f32,
    pub biome: Biome,
    /// Seed for the terrain noise.
    pub seed: u64,
    /// Index of the player (in match order) whose home this is.
    pub home: Option<u8>,
    /// Where the command center of the home player stands (unit direction).
    pub start_dir: Vec3,
    /// Height of the terrain relief in metres.
    pub relief: f32,
    /// Has a ring system like Saturn (cosmetic).
    pub rings: bool,
}

impl Planet {
    /// Terrain elevation in [-1, 1] for a unit direction (smooth, seamless on the sphere).
    pub fn elevation(&self, dir: Vec3) -> f32 {
        let n = Noise::new(self.seed);
        let p = dir * 2.3;
        let base = n.fbm(p.x + 11.0, p.y - 3.0, p.z + 7.0, 6);
        let q = dir * 3.1;
        let ridges = n.ridged(q.x - 5.0, q.y + 9.0, q.z + 2.0, 4);
        let e = base * 0.75 + (ridges - 0.35) * 0.6;
        // Flatten the start area so the base sits on even ground.
        let flat = if self.home.is_some() {
            crate::rng::smoothstep(0.10, 0.30, geo::angle_between(dir, self.start_dir))
        } else {
            1.0
        };
        (e * flat).clamp(-1.0, 1.0)
    }

    /// Height above the base radius in metres.
    pub fn height(&self, dir: Vec3) -> f32 {
        let e = self.elevation(dir);
        match self.biome.sea_level() {
            Some(sea) => e.max(sea) * self.relief,
            None => e * self.relief,
        }
    }

    /// World position of the terrain surface in direction `dir`.
    pub fn surface(&self, dir: Vec3) -> Vec3 {
        self.center + dir * (self.radius + self.height(dir))
    }

    /// World position on the base sphere (used by the simulation; the terrain is cosmetic).
    pub fn ground(&self, dir: Vec3) -> Vec3 {
        self.center + dir * self.radius
    }

    /// Where ships hover over `dir`.
    pub fn orbit_point(&self, dir: Vec3) -> Vec3 {
        self.center + dir * (self.radius + self.relief + ORBIT_ALTITUDE)
    }

    /// Surface distance in metres between two directions.
    pub fn arc(&self, a: Vec3, b: Vec3) -> f32 {
        geo::angle_between(a, b) * self.radius
    }
}

#[derive(Clone, Debug)]
pub struct Deposit {
    pub id: u32,
    pub planet: u16,
    pub dir: Vec3,
    pub kind: Res,
    pub amount: f32,
}

#[derive(Clone, Debug)]
pub struct StarSystem {
    pub planets: Vec<Planet>,
    pub deposits: Vec<Deposit>,
    pub hash: u64,
}

/// Radius of the landing pad of a player's personal ship (m).
pub const PAD_RADIUS: f32 = 4.0;
/// How far the landing pad is from the start base (m).
const PAD_DISTANCE: f32 = 20.0;

/// The landing pad next to a home planet's start base, where the personal ship waits.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LandingPad {
    pub planet: u16,
    /// Unit direction of its middle.
    pub dir: Vec3,
    /// Distance of its flat top from the planet's centre (above every bump under it).
    pub top: f32,
    /// Distance of its foot from the planet's centre (below every dip under it).
    pub bottom: f32,
}

impl StarSystem {
    pub fn home_of(&self, slot: u8) -> Option<&Planet> {
        self.planets.iter().find(|p| p.home == Some(slot))
    }

    /// The landing pad on the home planet of `slot`: 20 m from the base, on the first side
    /// without a resource deposit underneath. The same on the server and every client.
    pub fn landing_pad(&self, slot: u8) -> Option<LandingPad> {
        let p = self.home_of(slot)?;
        let around = |dir: Vec3| (0..8).map(move |i| geo::offset(dir, i as f32 * TAU / 8.0, PAD_RADIUS / p.radius));
        let dir = (0..12)
            .map(|k| geo::offset(p.start_dir, 2.6 + k as f32 * TAU / 12.0, PAD_DISTANCE / p.radius))
            .find(|d| !self.deposits.iter().any(|dep| dep.planet == p.id && p.arc(dep.dir, *d) < PAD_RADIUS + 4.0))
            .unwrap_or_else(|| geo::offset(p.start_dir, 2.6, PAD_DISTANCE / p.radius));
        let heights: Vec<f32> = around(dir).chain([dir]).map(|d| p.height(d)).collect();
        let hi = heights.iter().copied().fold(f32::MIN, f32::max);
        let lo = heights.iter().copied().fold(f32::MAX, f32::min);
        Some(LandingPad { planet: p.id, dir, top: p.radius + hi + 0.4, bottom: p.radius + lo - 1.0 })
    }

    pub fn planet(&self, id: u16) -> Option<&Planet> {
        self.planets.get(id as usize)
    }

    /// The planet whose sphere (including relief) the ray hits first, and the hit direction.
    pub fn pick(&self, origin: Vec3, ray: Vec3) -> Option<(u16, Vec3)> {
        let mut best: Option<(f32, u16)> = None;
        for p in &self.planets {
            if let Some(t) = geo::ray_sphere(origin, ray, p.center, p.radius + p.relief * 0.3)
                && best.is_none_or(|(bt, _)| t < bt)
            {
                best = Some((t, p.id));
            }
        }
        best.map(|(t, id)| {
            let p = &self.planets[id as usize];
            (id, (origin + ray * t - p.center).normalize())
        })
    }
}

const NAMES: [&str; 32] = [
    "Aurelia", "Boreas", "Caldera", "Draxis", "Elysium", "Fenris", "Gaia Prime", "Helion", "Icarus", "Juno",
    "Kepler", "Lumen", "Midas", "Nyx", "Orion", "Pyra", "Quorra", "Rhea", "Solace", "Tethys", "Umbra", "Vesta",
    "Wraith", "Xandar", "Ymir", "Zephyr", "Arcadia", "Brontes", "Cygnus", "Delphi", "Erebus", "Faros",
];

/// A planet before it is copied into each sector.
struct Template {
    center: Vec3,
    radius: f32,
    biome: Biome,
    rings: bool,
    seed: u64,
    /// Relative deposit layout (canonical frame).
    deposits: Vec<(Vec3, Res, f32)>,
}

fn rich_kind(rng: &mut Rng, weights: [f32; 3]) -> Res {
    let total: f32 = weights.iter().sum();
    let mut x = rng.f32() * total;
    for (i, w) in weights.iter().enumerate() {
        if x < *w {
            return Res::ALL[i];
        }
        x -= w;
    }
    Res::Metal
}

fn base_amount(kind: Res) -> f32 {
    match kind {
        Res::Metal => 2500.0,
        Res::Crystal => 1800.0,
        Res::Gas => 1500.0,
    }
}

/// Deposits spread over the whole globe. `start` (canonical +Y) keeps its surroundings free
/// for the base and gets a guaranteed cluster.
fn deposit_pattern(rng: &mut Rng, radius: f32, weights: [f32; 3], abundance: f32, home: bool) -> Vec<(Vec3, Res, f32)> {
    let mut out = Vec::new();
    let count = ((radius * radius * 0.0125) as usize).max(8);
    let golden = PI * (3.0 - 5.0f32.sqrt());
    for i in 0..count {
        let y = 1.0 - 2.0 * (i as f32 + 0.5) / count as f32;
        let r = (1.0 - y * y).max(0.0).sqrt();
        let th = golden * i as f32;
        let jitter = Vec3::new(rng.range(-1.0, 1.0), rng.range(-1.0, 1.0), rng.range(-1.0, 1.0)) * 0.12;
        let dir = (Vec3::new(libm::cosf(th) * r, y, libm::sinf(th) * r) + jitter).normalize();
        if home && geo::angle_between(dir, Vec3::Y) < 0.42 {
            continue;
        }
        let kind = rich_kind(rng, weights);
        let amount = base_amount(kind) * abundance * rng.range(0.8, 1.25);
        out.push((dir, kind, amount));
    }
    if home {
        // The guaranteed cluster around the start: 3 metal, 2 crystal, 1 gas.
        let ring = [
            (0.0, Res::Metal),
            (0.9, Res::Metal),
            (1.8, Res::Metal),
            (2.9, Res::Crystal),
            (3.9, Res::Crystal),
            (5.1, Res::Gas),
        ];
        for (az, kind) in ring {
            let ang = 0.26 + rng.range(0.0, 0.05);
            let dir = (Vec3::Y * libm::cosf(ang)
                + (Vec3::X * libm::cosf(az) + Vec3::Z * libm::sinf(az)) * libm::sinf(ang))
            .normalize();
            out.push((dir, kind, base_amount(kind) * abundance * 1.2));
        }
    }
    out
}

/// A neutral planet's position, size and type at orbit `t` (times the home ring) and angle `ang`.
fn neutral_spot(r: &mut Rng, ring: f32, t: f32, ang: f32) -> (Vec3, f32, Biome) {
    let dist = ring * t;
    let y = r.range(-70.0, 70.0);
    let biome = Biome::for_distance(t, r.f32());
    let radius = if biome.is_giant() { r.range(80.0, 115.0) } else { r.range(26.0, 52.0) };
    (Vec3::new(libm::cosf(ang) * dist, y, libm::sinf(ang) * dist), radius, biome)
}

/// Rings, seed and deposits of a neutral planet that found its spot.
fn neutral(r: &mut Rng, center: Vec3, radius: f32, biome: Biome, abundance: f32) -> Template {
    let rings = r.chance(match biome {
        Biome::GasGiant | Biome::IceGiant => 0.55,
        Biome::Ice | Biome::Barren => 0.1,
        _ => 0.0,
    });
    let deposits = deposit_pattern(r, radius, biome.traits().deposits, abundance * 1.3, false);
    Template { center, radius, biome, rings, seed: r.next_u64(), deposits }
}

/// Generates the star system for `players` players (at least one) with `settings.planets`
/// planets (at least one per player).
pub fn generate(settings: &MatchSettings, players: usize) -> StarSystem {
    let p = players.max(1);
    let total = (settings.planets as usize).max(p);
    let root = Rng::new(settings.seed);
    let abundance = settings.abundance.factor();
    let ring = 520.0 + 110.0 * p as f32;
    let rot = root.fork(1).angle();
    let sector = TAU / p as f32;

    let mut names: Vec<&str> = NAMES.to_vec();
    let mut nr = root.fork(9);
    for i in (1..names.len()).rev() {
        let j = nr.range_u32(0, i as u32 + 1) as usize;
        names.swap(i, j);
    }

    // Home planet in sector 0 (all others are rotated copies).
    let home_center = Vec3::new(libm::cosf(rot) * ring, 0.0, libm::sinf(rot) * ring);
    let mut hr = root.fork(2);
    let home_deposits = deposit_pattern(&mut hr, HOME_RADIUS, [0.5, 0.3, 0.2], abundance, true);
    let home_seed = hr.next_u64();

    // Neutral planets for sector 0: as many as split evenly between the players, spread from
    // close to the sun out to the giants' zone (one distance band each, so every system has
    // inner and outer worlds).
    let mut tr = root.fork(3);
    let mut templates: Vec<Template> = Vec::new();
    let count = (total - p) / p;
    for band in 0..count {
        for _ in 0..80 {
            let t = 0.45 + 1.55 * (band as f32 + tr.f32()) / count as f32;
            let ang = rot + sector * tr.range(0.22, 0.78) + if p == 1 { tr.range(0.0, TAU) } else { 0.0 };
            let (center, radius, biome) = neutral_spot(&mut tr, ring, t, ang);
            if ring * t - radius < SUN_RADIUS * 2.2 {
                continue;
            }
            // Keep clear of every home, every other neutral and their rotated copies.
            let mut ok = true;
            for s in 0..p {
                let q = geo::rot_y(sector * s as f32);
                if (q * home_center).distance(center) < HOME_RADIUS + radius + 140.0 {
                    ok = false;
                }
                for t in &templates {
                    if (q * t.center).distance(center) < t.radius + radius + 110.0 {
                        ok = false;
                    }
                }
            }
            // A neutral must not collide with its own copies either.
            for s in 1..p {
                if (geo::rot_y(sector * s as f32) * center).distance(center) < radius * 2.0 + 110.0 {
                    ok = false;
                }
            }
            if !ok {
                continue;
            }
            templates.push(neutral(&mut tr, center, radius, biome, abundance));
            break;
        }
    }

    // The rest (the count does not split evenly, or a sector was too crowded) goes wherever
    // it fits, not symmetric. Crowded systems push the search further out.
    let mut taken: Vec<(Vec3, f32)> = (0..p).map(|s| (geo::rot_y(sector * s as f32) * home_center, HOME_RADIUS + 30.0)).collect();
    for s in 0..p {
        taken.extend(templates.iter().map(|t| (geo::rot_y(sector * s as f32) * t.center, t.radius)));
    }
    let mut er = root.fork(4);
    let mut extras: Vec<Template> = Vec::new();
    for attempt in 0..20_000 {
        if taken.len() >= total {
            break;
        }
        let t = er.range(0.45, 2.0 + attempt as f32 / 4000.0);
        let ang = er.range(0.0, TAU);
        let (center, radius, biome) = neutral_spot(&mut er, ring, t, ang);
        if ring * t - radius < SUN_RADIUS * 2.2 || taken.iter().any(|(c, r)| c.distance(center) < r + radius + 110.0) {
            continue;
        }
        taken.push((center, radius));
        extras.push(neutral(&mut er, center, radius, biome, abundance));
    }

    // One name per planet; past the list they come round again as "… II".
    let name = |id: u16| {
        let n = names[id as usize % names.len()];
        if (id as usize) < names.len() { n.to_string() } else { format!("{n} II") }
    };
    let mut planets = Vec::new();
    let mut deposits = Vec::new();
    let add_deposits = |planet: u16, q: Quat, list: &[(Vec3, Res, f32)], deposits: &mut Vec<Deposit>| {
        for (d, kind, amount) in list {
            let id = deposits.len() as u32;
            deposits.push(Deposit { id, planet, dir: (q * *d).normalize(), kind: *kind, amount: amount.floor() });
        }
    };
    for s in 0..p {
        let q = geo::rot_y(sector * s as f32);
        let center = q * home_center;
        // The base faces the sun (lit side), tilted towards the north.
        let to_sun = -center.normalize();
        let start_dir = (to_sun * libm::cosf(0.45) + Vec3::Y * libm::sinf(0.45)).normalize();
        let id = planets.len() as u16;
        planets.push(Planet {
            id,
            name: name(id),
            center,
            radius: HOME_RADIUS,
            biome: Biome::Terran,
            seed: home_seed,
            home: Some(s as u8),
            start_dir,
            relief: HOME_RADIUS * 0.035,
            rings: false,
        });
        add_deposits(id, Quat::from_rotation_arc(Vec3::Y, start_dir), &home_deposits, &mut deposits);
    }
    // Every sector's copy of the templates, then the leftovers as they are.
    let neutrals = (0..p)
        .flat_map(|s| templates.iter().map(move |t| (geo::rot_y(sector * s as f32), t)))
        .chain(extras.iter().map(|t| (Quat::IDENTITY, t)));
    for (q, t) in neutrals {
        let id = planets.len() as u16;
        planets.push(Planet {
            id,
            name: name(id),
            center: q * t.center,
            radius: t.radius,
            biome: t.biome,
            seed: t.seed,
            home: None,
            start_dir: Vec3::Y,
            // A giant's "ground" is a calm cloud deck.
            relief: t.radius * if t.biome.is_giant() { 0.004 } else { 0.045 },
            rings: t.rings,
        });
        add_deposits(id, q, &t.deposits, &mut deposits);
    }

    let mut h = FNV_OFFSET;
    for pl in &planets {
        for v in [pl.center.x, pl.center.y, pl.center.z, pl.radius] {
            h = fnv1a(h, &v.to_bits().to_le_bytes());
        }
        h = fnv1a(h, &[pl.biome as u8, pl.rings as u8]);
    }
    for d in &deposits {
        for v in [d.dir.x, d.dir.y, d.dir.z, d.amount] {
            h = fnv1a(h, &v.to_bits().to_le_bytes());
        }
        h = fnv1a(h, &[d.kind as u8]);
    }
    StarSystem { planets, deposits, hash: h }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn settings(seed: u64, planets: u8) -> MatchSettings {
        MatchSettings { seed, planets, ..Default::default() }
    }

    #[test]
    fn deterministic() {
        let a = generate(&settings(5, 9), 3);
        let b = generate(&settings(5, 9), 3);
        assert_eq!(a.hash, b.hash);
        let c = generate(&settings(6, 9), 3);
        assert_ne!(a.hash, c.hash);
    }

    #[test]
    fn every_player_has_a_home_with_resources_all_over() {
        for players in 1..=8 {
            for planets in [1, players as u8 + 1, 3 * players as u8, MatchSettings::MAX_PLANETS] {
                let sys = generate(&settings(42 + players as u64, planets), players);
                // Exactly the host's count, never fewer than one per player.
                assert_eq!(sys.planets.len(), (planets as usize).max(players), "{players} players, {planets} planets");
                for slot in 0..players as u8 {
                    let home = sys.home_of(slot).expect("home planet");
                    let deps: Vec<_> = sys.deposits.iter().filter(|d| d.planet == home.id).collect();
                    assert!(deps.len() >= 30, "{} deposits", deps.len());
                    // Near the start: every resource.
                    for r in Res::ALL {
                        assert!(
                            deps.iter().any(|d| d.kind == r && geo::angle_between(d.dir, home.start_dir) < 0.4),
                            "no {r:?} near the start"
                        );
                    }
                    // And on the far side of the globe too.
                    assert!(deps.iter().any(|d| d.dir.dot(home.start_dir) < -0.5));
                    // The start faces the sun.
                    assert!(home.start_dir.dot(-home.center.normalize()) > 0.5);
                }
            }
        }
    }

    #[test]
    fn planets_do_not_overlap() {
        for seed in 0..30 {
            for (players, planets) in [(1, 40), (2, 9), (2, 40), (3, 8), (4, 40), (8, 40)] {
                let sys = generate(&settings(seed, planets), players);
                for a in &sys.planets {
                    assert!(a.center.length() - a.radius > SUN_RADIUS * 1.5, "planet in the sun");
                    for b in &sys.planets {
                        if a.id < b.id {
                            assert!(a.center.distance(b.center) > a.radius + b.radius + 40.0, "seed {seed}: overlap");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn homes_are_identical() {
        let sys = generate(&settings(9, 8), 4);
        let count = |slot: u8| {
            let id = sys.home_of(slot).unwrap().id;
            let mut c = [0usize; 3];
            let mut amount = 0.0;
            for d in sys.deposits.iter().filter(|d| d.planet == id) {
                c[d.kind.idx()] += 1;
                amount += d.amount;
            }
            (c, amount as u64)
        };
        let first = count(0);
        for s in 1..4 {
            assert_eq!(count(s), first);
        }
    }

    #[test]
    fn planet_types_follow_the_distance_from_the_sun() {
        let mut counts = std::collections::HashMap::new();
        for seed in 0..60 {
            let sys = generate(&settings(seed, 10), 2);
            let ring = sys.planets[0].center.length();
            for p in &sys.planets {
                if p.home.is_some() {
                    assert_eq!(p.biome, Biome::Terran);
                    continue;
                }
                *counts.entry(p.biome).or_insert(0) += 1;
                let t = p.center.length() / ring;
                match p.biome {
                    Biome::Volcanic => assert!(t < 0.75, "lava world at {t}"),
                    Biome::GasGiant | Biome::IceGiant => assert!(t > 1.45 && p.radius > HOME_RADIUS, "giant at {t}"),
                    Biome::Terran | Biome::Jungle => assert!((0.85..1.25).contains(&t), "temperate at {t}"),
                    Biome::Ice => assert!(t > 1.15, "ice at {t}"),
                    _ => {}
                }
                assert!(!p.rings || matches!(p.biome, Biome::GasGiant | Biome::IceGiant | Biome::Ice | Biome::Barren));
            }
        }
        // Every type shows up.
        assert_eq!(counts.len(), Biome::ALL.len(), "{counts:?}");
        // Giants hold no metal; Terran is the best place to live.
        let sys = generate(&settings(3, 12), 2);
        for g in sys.planets.iter().filter(|p| p.biome.is_giant()) {
            assert!(sys.deposits.iter().all(|d| d.planet != g.id || d.kind != Res::Metal));
        }
        assert!(Biome::ALL.iter().all(|b| b.traits().pop <= Biome::Terran.traits().pop));
    }
}
