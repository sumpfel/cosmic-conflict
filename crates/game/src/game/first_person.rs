//! First-person mode (SCRUM-45) and the personal ship.
//!
//! **On foot**
//! * The HUD's "First person" button sends `EnterFirstPerson`; the server spawns the avatar next
//!   to a command centre / outpost (on the focused planet, else at home) and names it in
//!   `PlayerSnap::avatar`. Every entry spawns a fresh one at the base.
//! * WASD walk (Shift sprints), the mouse looks around, Space jumps.
//! * **One rule for the ground**: you walk up anything up to 45°; anything steeper in front of
//!   you (a cliff, a wall, a building) is climbed at climbing speed while you keep walking into
//!   it, and you step onto its top. Gravity pulls towards the planet's centre and grows with
//!   the planet's radius (same density everywhere), so on small moons you jump higher.
//! * Buildings and landing pads are solid boxes (buildings from their 3D models' bounds).
//! * Esc returns to command mode (the avatar is removed); dying does too.
//! * **Items** (SCRUM-47): look at an item lying on the ground (a short ray from the eyes) and
//!   click to pick it up (`Pickup`); the first thing picked up is held in the hand. Right click
//!   throws the held item away (`Drop`), Tab / I opens the bag (hold something, drop something).
//!   The server owns the bag, the piles and the ranges; this file only aims and asks.
//!
//! **Personal ship** (waits on the landing pad next to the base)
//! * E next to it boards (`Board`), F steps out once it has landed (`Disembark`), on any planet.
//! * R switches the flight mode:
//!   - **Level**: the ship hovers level by itself; E up, Q down, WASD tilt it and it drifts that
//!     way (the thrust is along the ship's up axis), the mouse turns it.
//!   - **Race**: Q / E yaw, A / D roll, W / S pitch, the mouse wheel sets the throttle.
//! * One law for gravity in flight: every planet pulls with `g_surface · (R / d)²`.
//! * Touching the ground lands the ship (no damage).
//!
//! The client moves the avatar / ship and reports its position 10× a second (`AvatarMove`,
//! `ShipMove`); the server only accepts what could have been walked / flown. Enemies see both
//! and shoot at them; a shot-down ship sends its pilot back to command mode.

use std::collections::HashMap;

use bevy::camera::primitives::MeshAabb;
use bevy::input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll, MouseScrollUnit};
use bevy::prelude::*;
use bevy::window::{CursorGrabMode, CursorOptions, PrimaryWindow};
use cc_core::content::{BuildingKind, ContentDb};
use cc_core::item::MILLI;
use cc_core::system::{PAD_RADIUS, Planet, SUN_RADIUS, StarSystem};
use cc_core::{ItemKind, geo};
use cc_protocol::{EntityId, GameCommand, NO_PLANET};

use super::camera::OrbitCam;
use super::models::Models;
use super::scene::MainCamera;
use super::world::{ClientWorld, WorldEntity};
use crate::net::Net;
use crate::Content;

/// Eye height above the feet (m).
pub const EYE_HEIGHT: f32 = 1.7;
/// Walking speed as a fraction of the avatar's speed (Shift = full speed).
const WALK: f32 = 0.6;
/// Take-off speed of a jump (m/s).
const JUMP_SPEED: f32 = 6.5;
/// Gravity (m/s²) on the surface of a planet of `REF_RADIUS` metres; proportional to the radius.
const GRAVITY: f32 = 13.0;
const REF_RADIUS: f32 = 60.0;
/// Steepest ground that is walked up (rise / run = 45°); steeper ground is climbed.
const MAX_SLOPE: f32 = 1.0;
/// Climbing speed up walls and cliffs (m/s).
const CLIMB_SPEED: f32 = 3.5;
/// Mouse look in radians per pixel.
const LOOK: f32 = 0.0022;
const MAX_PITCH: f32 = 1.45;
/// Seconds between position reports to the server.
const SEND_EVERY: f32 = 0.1;
/// Seconds to wait for the server's answer (it sent a notice if it refused).
const WAIT_TIMEOUT: f32 = 3.0;
/// Seconds the camera eases into a new view.
const BLEND_TIME: f32 = 0.35;
/// Building boxes are shrunk around their middle by this much (round models fill their
/// bounds less than a box would).
const BOX_SHRINK: f32 = 0.85;
/// How far an item can be aimed at (m); the server allows a bit more (`PICKUP_RANGE`).
const REACH: f32 = 3.5;
/// An item is hit by the aim ray within this radius around its middle (m).
const AIM_RADIUS: f32 = 0.7;
/// A thrown item lands this far in front of the feet (m).
const THROW_DISTANCE: f32 = 1.6;
/// How close to a storage building's edge its window opens (a bit less than the server's
/// `STORE_RANGE`).
const STORE_REACH: f32 = 4.0;
/// How close to the ship E boards it (a bit less than the server's `BOARD_RANGE`).
const BOARD_REACH: f32 = 7.0;

// --- Ship ------------------------------------------------------------------------------------
/// Height of the ship's middle above what it stands on (m).
const SHIP_CLEARANCE: f32 = 1.2;
/// Level mode: tilt at full WASD (rad), vertical acceleration of E / Q (m/s²), air drag (1/s).
const LEVEL_TILT: f32 = 0.5;
const LEVEL_LIFT: f32 = 9.0;
const LEVEL_DRAG: f32 = 0.35;
/// Race mode: turn rates (rad/s) and drag along / across the nose (1/s). The full-throttle
/// thrust is `top speed × RACE_DRAG`, so the top speed is reached with the throttle open.
const RACE_YAW: f32 = 1.4;
const RACE_PITCH: f32 = 1.6;
const RACE_ROLL: f32 = 2.4;
const RACE_DRAG: f32 = 0.35;
const RACE_SIDE_DRAG: f32 = 1.4;
/// Chase camera: metres behind and above the ship.
const CHASE_BACK: f32 = 13.0;
const CHASE_UP: f32 = 4.0;
/// Slower than this (m/s) on the ground counts as landed (the pilot may step out).
const LANDED_SPEED: f32 = 3.0;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Mode {
    /// The normal RTS view.
    #[default]
    Command,
    /// Asked the server for an avatar, waiting for it to appear.
    Entering { waited: f32 },
    Walking,
    /// Asked to board the ship, waiting for the server.
    Boarding { waited: f32 },
    Flying,
    /// Asked to step out of the ship, waiting for the avatar.
    Disembarking { waited: f32 },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FlightMode {
    #[default]
    Level,
    Race,
}

/// What the HUD shows while flying.
#[derive(Clone, Copy, Debug)]
pub struct ShipHud {
    pub mode: FlightMode,
    pub throttle: f32,
    pub speed: f32,
    pub altitude: f32,
    pub landed: bool,
    pub ship: EntityId,
}

#[derive(Clone, Copy, Debug)]
struct Flight {
    ship: EntityId,
    pos: Vec3,
    rot: Quat,
    vel: Vec3,
    /// Level mode: heading along the ground and tilt (x: nose down, y: right wing down).
    heading: Vec3,
    tilt: Vec2,
    throttle: f32,
    landed: bool,
    altitude: f32,
    eye: Vec3,
}

#[derive(Resource, Default)]
pub struct FirstPerson {
    pub mode: Mode,
    pub flight_mode: FlightMode,
    /// On foot next to the own ship (the HUD shows "E: board").
    pub near_ship: bool,
    pub climbing: bool,
    /// The bag window is open (the cursor is free, no mouse look, no clicks in the world).
    pub bag_open: bool,
    /// The item pile the eyes are aimed at, close enough to pick up.
    aimed: Option<EntityId>,
    /// An own storage building close enough to put items in and take them out.
    near_store: Option<EntityId>,
    /// Seconds until the held weapon may fire again (the server enforces it too).
    fire_cd: f32,
    /// The avatar (kept while the server removes it, so it stays hidden).
    avatar: Option<EntityId>,
    planet: u16,
    /// Unit direction from the planet's centre to the feet.
    dir: Vec3,
    /// Distance of the feet from the planet's centre.
    feet: f32,
    /// Speed away from the centre (m/s).
    vel_up: f32,
    /// Looking direction along the ground (tangent at `dir`).
    forward: Vec3,
    pitch: f32,
    on_ground: bool,
    flight: Option<Flight>,
    send_in: f32,
    sent: Vec3,
    blend: Option<(Transform, f32)>,
    /// Solid box per building kind in model space (min, max), from the 3D models.
    boxes: HashMap<BuildingKind, (Vec3, Vec3)>,
}

impl FirstPerson {
    pub fn walking(&self) -> bool {
        self.mode == Mode::Walking
    }

    pub fn flying(&self) -> bool {
        self.mode == Mode::Flying
    }

    /// The camera and the keys belong to the avatar or the ship (not to the RTS view).
    pub fn in_body(&self) -> bool {
        matches!(self.mode, Mode::Walking | Mode::Flying | Mode::Boarding { .. } | Mode::Disembarking { .. })
    }

    pub fn avatar(&self) -> Option<EntityId> {
        self.avatar
    }

    pub fn aimed(&self) -> Option<EntityId> {
        self.aimed
    }

    pub fn near_store(&self) -> Option<EntityId> {
        self.near_store
    }

    /// Where a thrown item lands: a little in front of the feet (unit direction from the
    /// planet's centre).
    pub fn throw_spot(&self) -> [f32; 3] {
        (self.dir + self.forward * (THROW_DISTANCE / self.feet)).normalize().to_array()
    }

    pub fn ship_hud(&self) -> Option<ShipHud> {
        let f = self.flight.filter(|_| self.flying())?;
        Some(ShipHud { mode: self.flight_mode, throttle: f.throttle, speed: f.vel.length(), altitude: f.altitude, landed: f.landed, ship: f.ship })
    }

    /// The HUD button: ask the server for an avatar (at a base on `planet` if possible).
    pub fn request_enter(&mut self, net: &Net, planet: u16) {
        if self.mode == Mode::Command {
            net.command(GameCommand::EnterFirstPerson { planet });
            self.mode = Mode::Entering { waited: 0.0 };
        }
    }
}

/// Run condition for the RTS camera and input: not while the avatar or ship has the controls.
pub fn command_view(fp: Res<FirstPerson>) -> bool {
    !fp.in_body()
}

/// A building or landing pad as a solid box standing on the planet.
struct Solid {
    pos: Vec3,
    to_local: Quat,
    /// Distance of the box's floor from the planet's centre.
    base_r: f32,
    min: Vec3,
    max: Vec3,
}

/// Distance from the planet's centre of what you stand on at `dir`: terrain or a roof.
fn ground_at(planet: &Planet, solids: &[Solid], dir: Vec3) -> f32 {
    let mut h = planet.radius + planet.height(dir);
    for s in solids {
        let local = s.to_local * (planet.center + dir * s.base_r - s.pos);
        if (s.min.x..=s.max.x).contains(&local.x) && (s.min.z..=s.max.z).contains(&local.z) {
            h = h.max(s.base_r + s.max.y);
        }
    }
    h
}

/// The bounds of a model's meshes (model space), or a box from the footprint radius.
fn model_box(models: &Models, meshes: &Assets<Mesh>, key: &str, radius: f32) -> (Vec3, Vec3) {
    let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
    for part in models.parts(key) {
        let Some(aabb) = meshes.get(&part.mesh).and_then(|m| m.get_aabb()) else { continue };
        let (c, h) = (Vec3::from(aabb.center), Vec3::from(aabb.half_extents));
        for i in 0..8 {
            let s = Vec3::new(if i & 1 == 0 { -1.0 } else { 1.0 }, if i & 2 == 0 { -1.0 } else { 1.0 }, if i & 4 == 0 { -1.0 } else { 1.0 });
            let p = part.transform.transform_point(c + h * s);
            lo = lo.min(p);
            hi = hi.max(p);
        }
    }
    if hi.x < lo.x {
        return (Vec3::new(-radius, 0.0, -radius), Vec3::new(radius, radius * 1.2, radius));
    }
    let mid = (lo + hi) * 0.5;
    let shrink = Vec3::new(BOX_SHRINK, 1.0, BOX_SHRINK);
    (mid + (lo - mid) * shrink, mid + (hi - mid) * shrink)
}

/// Every landing pad on `planet` as a flat box.
fn pad_solids(world: &ClientWorld, planet: &Planet) -> Vec<Solid> {
    world
        .players
        .iter()
        .filter_map(|p| world.system.landing_pad(p.slot))
        .filter(|pad| pad.planet == planet.id)
        .map(|pad| {
            let r = PAD_RADIUS * 0.9;
            Solid {
                pos: planet.center + pad.dir * pad.bottom,
                to_local: Quat::from_rotation_arc(Vec3::Y, pad.dir).inverse(),
                base_r: pad.bottom,
                min: Vec3::new(-r, 0.0, -r),
                max: Vec3::new(r, pad.top - pad.bottom, r),
            }
        })
        .collect()
}

fn solids(world: &ClientWorld, content: &ContentDb, boxes: &mut HashMap<BuildingKind, (Vec3, Vec3)>, models: &Models, meshes: &Assets<Mesh>, planet: &Planet) -> Vec<Solid> {
    let mut v: Vec<Solid> = world
        .buildings
        .values()
        .filter(|b| b.snap.planet == planet.id)
        .map(|b| {
            let def = content.building(b.snap.kind);
            let (min, mut max) = *boxes.entry(b.snap.kind).or_insert_with(|| model_box(models, meshes, &def.model, def.radius));
            // Construction sites grow (same scale as `world::interpolate`).
            max.y *= 0.15 + 0.85 * b.snap.progress.clamp(0.0, 1.0);
            Solid { pos: b.pos, to_local: Quat::from_rotation_arc(Vec3::Y, b.up).inverse(), base_r: (b.pos - planet.center).length(), min, max }
        })
        .collect();
    v.extend(pad_solids(world, planet));
    v
}

/// The planet whose surface is closest to `pos`, and the height above its base sphere.
fn nearest_planet(sys: &StarSystem, pos: Vec3) -> Option<(&Planet, f32)> {
    sys.planets.iter().map(|p| (p, pos.distance(p.center) - p.radius)).min_by(|a, b| a.1.total_cmp(&b.1))
}

/// Pull of every planet: `g_surface · (R / d)²`, with `g_surface` proportional to the radius.
fn gravity_at(sys: &StarSystem, pos: Vec3) -> Vec3 {
    sys.planets
        .iter()
        .map(|p| {
            let rel = p.center - pos;
            let d = rel.length().max(p.radius);
            let g = GRAVITY * p.radius / REF_RADIUS * (p.radius / d).powi(2);
            rel / d * g
        })
        .sum()
}

fn grab_cursor(q: &mut Query<&mut CursorOptions, With<PrimaryWindow>>, on: bool) {
    if let Ok(mut c) = q.single_mut() {
        c.grab_mode = if on { CursorGrabMode::Locked } else { CursorGrabMode::None };
        c.visible = !on;
    }
}

/// Back to the command view, looking at where the avatar / ship was.
fn leave(fp: &mut FirstPerson, orbit: Option<&mut OrbitCam>, world: &ClientWorld, cursor: &mut Query<&mut CursorOptions, With<PrimaryWindow>>) {
    grab_cursor(cursor, false);
    if let Some(f) = fp.flight
        && fp.flying()
        && let Some((p, _)) = nearest_planet(&world.system, f.pos)
    {
        fp.planet = p.id;
        fp.dir = (f.pos - p.center).normalize_or(Vec3::Y);
    }
    fp.mode = Mode::Command;
    fp.climbing = false;
    fp.bag_open = false;
    fp.aimed = None;
    fp.near_store = None;
    fp.near_ship = false;
    fp.flight = None;
    fp.blend = None;
    if let (Some(o), Some(p)) = (orbit, world.system.planet(fp.planet)) {
        o.focus_planet(&world.system, p.id);
        o.look_at_dir(fp.dir);
        o.target_dist = p.radius + p.height(fp.dir) + 45.0;
        o.dist = o.target_dist;
    }
}

/// Starts walking as avatar `id` at `dir` on `planet`, looking along `look`.
fn start_walking(fp: &mut FirstPerson, planet: &Planet, solids: &[Solid], id: EntityId, dir: Vec3, look: Vec3, from: Transform) {
    fp.avatar = Some(id);
    fp.planet = planet.id;
    fp.dir = dir;
    fp.feet = ground_at(planet, solids, dir);
    fp.vel_up = 0.0;
    fp.forward = (look - dir * look.dot(dir)).normalize_or(dir.any_orthonormal_vector());
    fp.pitch = 0.0;
    fp.on_ground = true;
    fp.climbing = false;
    fp.send_in = SEND_EVERY;
    fp.sent = dir;
    fp.blend = Some((from, 1.0));
    fp.flight = None;
    fp.mode = Mode::Walking;
}

/// Eases `pose` from where the camera was before a mode switch.
fn blended(fp: &mut FirstPerson, mut pose: Transform, dt: f32) -> Transform {
    if let Some((from, w)) = fp.blend {
        let w = w - dt / BLEND_TIME;
        fp.blend = (w > 0.0).then_some((from, w));
        let a = 1.0 - w.max(0.0);
        let a = a * a * (3.0 - 2.0 * a);
        pose.translation = from.translation.lerp(pose.translation, a);
        pose.rotation = from.rotation.slerp(pose.rotation, a);
    }
    pose
}

#[allow(clippy::too_many_arguments)]
pub fn first_person(
    time: Res<Time>,
    (keys, mouse): (Res<ButtonInput<KeyCode>>, Res<ButtonInput<MouseButton>>),
    (motion, scroll): (Res<AccumulatedMouseMotion>, Res<AccumulatedMouseScroll>),
    world: Option<Res<ClientWorld>>,
    content: Res<Content>,
    (models, meshes, net): (Res<Models>, Res<Assets<Mesh>>, Res<Net>),
    mut fp: ResMut<FirstPerson>,
    mut orbit: Option<ResMut<OrbitCam>>,
    mut cam_q: Query<&mut Transform, With<MainCamera>>,
    (mut vis_q, mut tr_q): (Query<&mut Visibility>, Query<&mut Transform, Without<MainCamera>>),
    mut cursor_q: Query<&mut CursorOptions, With<PrimaryWindow>>,
    mut egui: bevy_egui::EguiContexts,
    mut dev_started: Local<bool>,
) {
    let Some(world) = world else { return };
    let content = &content.0;
    let dt = time.delta_secs().min(0.05);
    let ui_keys = egui.ctx_mut().map(|c| c.egui_wants_keyboard_input()).unwrap_or(false);
    let me = world.my_stats();
    let mine = me.and_then(|s| s.avatar);
    let my_ship = me.and_then(|s| s.ship);
    let piloting = me.is_some_and(|s| s.piloting);
    let pressed = |k: KeyCode| !ui_keys && keys.pressed(k);
    let tapped = |k: KeyCode| !ui_keys && keys.just_pressed(k);
    let Ok(cam_now) = cam_q.single().copied() else { return };

    // Development helper: `CC_FIRST_PERSON=1` steps out as soon as the match runs.
    if !*dev_started && std::env::var_os("CC_FIRST_PERSON").is_some() && me.is_some() {
        *dev_started = true;
        fp.request_enter(&net, world.home_planet().unwrap_or(0));
    }

    // My own body is never drawn (the camera is inside it), also while it is being removed.
    if let Some(id) = fp.avatar {
        match world.units.get(&id) {
            Some(u) => {
                if let Ok(mut v) = vis_q.get_mut(u.entity) {
                    v.set_if_neq(Visibility::Hidden);
                }
            }
            None if !fp.walking() => fp.avatar = None,
            None => {}
        }
    }

    match fp.mode {
        Mode::Command => return,
        Mode::Entering { waited } => {
            let ready = mine.and_then(|id| world.units.get(&id).map(|u| (id, u))).filter(|(_, u)| u.snap.planet != NO_PLANET);
            let Some((id, u)) = ready else {
                fp.mode = if waited + dt > WAIT_TIMEOUT { Mode::Command } else { Mode::Entering { waited: waited + dt } };
                return;
            };
            let planet = &world.system.planets[u.snap.planet as usize];
            let dir = Vec3::from_array(u.snap.pos).normalize_or(Vec3::Y);
            let solids = solids(&world, content, &mut fp.boxes, &models, &meshes, planet);
            start_walking(&mut fp, planet, &solids, id, dir, cam_now.forward().as_vec3(), cam_now);
            grab_cursor(&mut cursor_q, true);
            // Lighting, shadows and labels follow the focused planet.
            if let Some(o) = orbit.as_deref_mut() {
                o.focus_planet(&world.system, planet.id);
            }
            return;
        }
        Mode::Boarding { waited } => {
            let ship = my_ship.and_then(|id| world.units.get(&id).map(|u| (id, u)));
            match ship {
                Some((id, u)) if piloting => {
                    let pos = Vec3::from_array(u.snap.pos);
                    let up = nearest_planet(&world.system, pos).map(|(p, _)| (pos - p.center).normalize_or(Vec3::Y)).unwrap_or(Vec3::Y);
                    let heading = (fp.forward - up * fp.forward.dot(up)).normalize_or(up.any_orthonormal_vector());
                    fp.flight = Some(Flight {
                        ship: id,
                        pos,
                        rot: Transform::IDENTITY.looking_to(heading, up).rotation,
                        vel: Vec3::ZERO,
                        heading,
                        tilt: Vec2::ZERO,
                        throttle: 0.0,
                        landed: true,
                        altitude: 0.0,
                        eye: cam_now.translation,
                    });
                    fp.flight_mode = FlightMode::Level;
                    fp.blend = Some((cam_now, 1.0));
                    fp.send_in = SEND_EVERY;
                    fp.sent = pos;
                    fp.near_ship = false;
                    fp.mode = Mode::Flying;
                }
                _ if waited + dt > WAIT_TIMEOUT => fp.mode = Mode::Walking,
                _ => fp.mode = Mode::Boarding { waited: waited + dt },
            }
            return;
        }
        Mode::Disembarking { waited } => {
            let ready = mine.and_then(|id| world.units.get(&id).map(|u| (id, u))).filter(|(_, u)| u.snap.planet != NO_PLANET);
            match ready {
                Some((id, u)) => {
                    let planet = &world.system.planets[u.snap.planet as usize];
                    let dir = Vec3::from_array(u.snap.pos).normalize_or(Vec3::Y);
                    let look = fp.flight.map(|f| f.rot * Vec3::NEG_Z).unwrap_or(cam_now.forward().as_vec3());
                    let solids = solids(&world, content, &mut fp.boxes, &models, &meshes, planet);
                    start_walking(&mut fp, planet, &solids, id, dir, look, cam_now);
                    if let Some(o) = orbit.as_deref_mut() {
                        o.focus_planet(&world.system, planet.id);
                    }
                }
                None if waited + dt > WAIT_TIMEOUT => fp.mode = Mode::Flying,
                None => fp.mode = Mode::Disembarking { waited: waited + dt },
            }
            return;
        }
        Mode::Walking | Mode::Flying => {}
    }

    if fp.flying() {
        // Shot down (the server sent a notice) or Esc: back to command mode.
        let alive = piloting && fp.flight.is_some_and(|f| Some(f.ship) == my_ship && world.units.contains_key(&f.ship));
        if !alive || tapped(KeyCode::Escape) {
            if alive {
                net.command(GameCommand::LeaveFirstPerson);
            }
            leave(&mut fp, orbit.as_deref_mut(), &world, &mut cursor_q);
            return;
        }
        let Some(mut f) = fp.flight else { return };
        let Some((planet, _)) = nearest_planet(&world.system, f.pos) else { return };
        let up = (f.pos - planet.center).normalize_or(Vec3::Y);

        if tapped(KeyCode::KeyR) {
            fp.flight_mode = match fp.flight_mode {
                FlightMode::Level => FlightMode::Race,
                FlightMode::Race => FlightMode::Level,
            };
            let nose = f.rot * Vec3::NEG_Z;
            f.heading = (nose - up * nose.dot(up)).normalize_or(up.any_orthonormal_vector());
            f.tilt = Vec2::ZERO;
        }
        if tapped(KeyCode::KeyF) {
            if f.landed && f.vel.length() < LANDED_SPEED {
                net.command(GameCommand::Disembark);
                fp.flight = Some(f);
                fp.mode = Mode::Disembarking { waited: 0.0 };
                return;
            }
        }
        let axis = |neg: KeyCode, pos: KeyCode| pressed(pos) as i32 as f32 - pressed(neg) as i32 as f32;
        let gravity = gravity_at(&world.system, f.pos);
        let acc = match fp.flight_mode {
            FlightMode::Level => {
                // Turn with the mouse; WASD tilt the ship, which then drifts that way.
                f.heading = Quat::from_axis_angle(up, -motion.delta.x * LOOK) * f.heading;
                f.heading = (f.heading - up * f.heading.dot(up)).normalize_or(up.any_orthonormal_vector());
                let target = Vec2::new(axis(KeyCode::KeyS, KeyCode::KeyW), axis(KeyCode::KeyA, KeyCode::KeyD)) * LEVEL_TILT;
                f.tilt += (target - f.tilt) * (1.0 - (-dt * 4.0).exp());
                let level = Transform::IDENTITY.looking_to(f.heading, up).rotation;
                let want = level * Quat::from_rotation_x(-f.tilt.x) * Quat::from_rotation_z(-f.tilt.y);
                f.rot = f.rot.slerp(want, 1.0 - (-dt * 8.0).exp());
                // Thrust along the ship's up axis: holds it against gravity, E / Q add or remove.
                let ship_up = f.rot * Vec3::Y;
                let hold = gravity.length() + axis(KeyCode::KeyQ, KeyCode::KeyE) * LEVEL_LIFT;
                let thrust = hold.max(0.0) / ship_up.dot(up).max(0.5);
                gravity + ship_up * thrust - f.vel * LEVEL_DRAG
            }
            FlightMode::Race => {
                let yaw = axis(KeyCode::KeyE, KeyCode::KeyQ);
                let pitch = axis(KeyCode::KeyW, KeyCode::KeyS);
                let roll = axis(KeyCode::KeyA, KeyCode::KeyD);
                f.rot = (f.rot
                    * Quat::from_rotation_y(yaw * RACE_YAW * dt)
                    * Quat::from_rotation_x(pitch * RACE_PITCH * dt)
                    * Quat::from_rotation_z(-roll * RACE_ROLL * dt))
                .normalize();
                let wheel = match scroll.unit {
                    MouseScrollUnit::Line => scroll.delta.y,
                    MouseScrollUnit::Pixel => scroll.delta.y / 40.0,
                };
                f.throttle = (f.throttle + wheel * 0.08).clamp(0.0, 1.0);
                let top = world.stats_of(world.me).map(|s| s.unit(world.units[&f.ship].snap.kind).speed).unwrap_or(140.0);
                let nose = f.rot * Vec3::NEG_Z;
                let along = nose * f.vel.dot(nose);
                gravity + nose * f.throttle * top * RACE_DRAG - along * RACE_DRAG - (f.vel - along) * RACE_SIDE_DRAG
            }
        };
        f.vel += acc * dt;
        f.pos += f.vel * dt;

        // Ground (terrain, roofs, pads) and the sun.
        let rel = f.pos - planet.center;
        let dir = rel.normalize_or(Vec3::Y);
        let near_ground = rel.length() - planet.radius - planet.relief < 60.0;
        let floor = if near_ground {
            let solids = solids(&world, content, &mut fp.boxes, &models, &meshes, planet);
            ground_at(planet, &solids, dir) + SHIP_CLEARANCE
        } else {
            planet.radius + planet.height(dir) + SHIP_CLEARANCE
        };
        let r = rel.length();
        if r <= floor {
            f.pos = planet.center + dir * floor;
            let into = f.vel.dot(dir);
            if into < 0.0 {
                f.vel -= dir * into;
            }
            f.vel *= (-dt * 3.0).exp();
        }
        f.landed = r <= floor + 0.15;
        f.altitude = (r - floor + SHIP_CLEARANCE).max(0.0);
        if f.pos.length() < SUN_RADIUS * 1.15 {
            let n = f.pos.normalize_or(Vec3::Y);
            f.pos = n * SUN_RADIUS * 1.15;
            f.vel -= n * f.vel.dot(n).min(0.0);
        }
        f.pos = f.pos.clamp_length_max(12_000.0);

        // The ship is drawn where it is flown (not where the last snapshot put it).
        if let Some(u) = world.units.get(&f.ship)
            && let Ok(mut t) = tr_q.get_mut(u.entity)
        {
            *t = Transform::from_translation(f.pos).with_rotation(f.rot);
        }

        // Chase camera.
        let (cam_up, behind) = match fp.flight_mode {
            FlightMode::Level => (up, f.heading),
            FlightMode::Race => (f.rot * Vec3::Y, f.rot * Vec3::NEG_Z),
        };
        let want = f.pos - behind * CHASE_BACK + cam_up * CHASE_UP;
        f.eye = f.eye.lerp(want, 1.0 - (-dt * 8.0).exp());
        let er = f.eye - planet.center;
        let ed = er.normalize_or(Vec3::Y);
        let eye_floor = planet.radius + planet.height(ed) + 1.0;
        if er.length() < eye_floor {
            f.eye = planet.center + ed * eye_floor;
        }
        let pose = Transform::from_translation(f.eye).looking_at(f.pos + behind * 4.0 + cam_up, cam_up);
        let pose = blended(&mut fp, pose, dt);
        if let Ok(mut t) = cam_q.single_mut() {
            *t = pose;
        }
        if let Some(o) = orbit.as_deref_mut()
            && o.focus != Some(planet.id)
        {
            o.focus = Some(planet.id);
        }

        fp.send_in -= dt;
        if fp.send_in <= 0.0 && f.pos.distance(fp.sent) > 1e-4 {
            net.command(GameCommand::ShipMove { pos: f.pos.to_array() });
            fp.sent = f.pos;
            fp.send_in = SEND_EVERY;
        }
        fp.flight = Some(f);
        return;
    }

    // --- Walking -------------------------------------------------------------------------------
    // Died (the server sent a notice), removed, or Esc: back to command mode. With the bag open
    // Esc closes the bag first.
    let alive = mine.is_some() && mine == fp.avatar && fp.avatar.is_some_and(|id| world.units.contains_key(&id));
    if alive && fp.bag_open && tapped(KeyCode::Escape) {
        fp.bag_open = false;
        grab_cursor(&mut cursor_q, true);
        return;
    }
    if !alive || tapped(KeyCode::Escape) {
        if alive {
            net.command(GameCommand::LeaveFirstPerson);
        }
        leave(&mut fp, orbit.as_deref_mut(), &world, &mut cursor_q);
        return;
    }
    let Some(planet) = world.system.planet(fp.planet) else { return };
    let solids = solids(&world, content, &mut fp.boxes, &models, &meshes, planet);
    let up = fp.dir;

    // Board the own ship standing next to me.
    let feet_pos = planet.center + fp.dir * fp.feet;
    fp.near_ship = my_ship.and_then(|id| world.units.get(&id)).is_some_and(|u| u.pos.distance(feet_pos) < BOARD_REACH);
    if fp.near_ship && !fp.bag_open && tapped(KeyCode::KeyE) {
        net.command(GameCommand::Board);
        fp.mode = Mode::Boarding { waited: 0.0 };
        return;
    }

    // The nearest storage building of mine within reach (Tab opens the bag together with it).
    fp.near_store = world
        .buildings
        .values()
        .filter(|b| b.snap.owner == world.me && b.snap.planet == fp.planet && b.snap.progress >= 1.0)
        .filter_map(|b| {
            let r = content.building(b.snap.kind).storage.as_ref().map(|_| content.building(b.snap.kind).radius)?;
            let d = b.pos.distance(feet_pos);
            (d <= r + STORE_REACH).then_some((d - r, b.snap.id))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, id)| id);

    // --- Look ----------------------------------------------------------------------------------
    if tapped(KeyCode::Tab) || tapped(KeyCode::KeyI) {
        fp.bag_open = !fp.bag_open;
        grab_cursor(&mut cursor_q, !fp.bag_open);
    }
    let d = if fp.bag_open { Vec2::ZERO } else { motion.delta };
    if d != Vec2::ZERO {
        fp.forward = Quat::from_axis_angle(up, -d.x * LOOK) * fp.forward;
        fp.pitch = (fp.pitch - d.y * LOOK).clamp(-MAX_PITCH, MAX_PITCH);
    }
    fp.forward = (fp.forward - up * fp.forward.dot(up)).normalize_or(up.any_orthonormal_vector());
    let right = fp.forward.cross(up);

    // --- Walk / climb --------------------------------------------------------------------------
    let mut wish = Vec3::ZERO;
    for (ks, v) in [
        ([KeyCode::KeyW, KeyCode::ArrowUp], fp.forward),
        ([KeyCode::KeyS, KeyCode::ArrowDown], -fp.forward),
        ([KeyCode::KeyD, KeyCode::ArrowRight], right),
        ([KeyCode::KeyA, KeyCode::ArrowLeft], -right),
    ] {
        if ks.iter().any(|k| pressed(*k)) {
            wish += v;
        }
    }
    let wish = wish.normalize_or_zero();
    let kind = content.avatar_kind().unwrap_or(0);
    let top_speed = world.stats_of(world.me).map(|s| s.unit(kind).speed).unwrap_or(content.unit(kind).speed);
    let sprint = pressed(KeyCode::ShiftLeft) || pressed(KeyCode::ShiftRight);
    let speed = top_speed * if sprint { 1.0 } else { WALK };
    let mut climbing = false;
    if wish != Vec3::ZERO {
        let step = speed * dt;
        let q = Quat::from_axis_angle(up.cross(wish).normalize(), step / fp.feet);
        let next = (q * fp.dir).normalize();
        let rise = ground_at(planet, &solids, next) - fp.feet;
        if rise <= step * MAX_SLOPE + 0.02 {
            fp.dir = next;
            fp.forward = q * fp.forward;
        } else {
            // Too steep to walk: a wall or a cliff. Climb it while walking into it.
            climbing = true;
        }
    }
    fp.climbing = climbing;

    // --- Gravity, jumping, landing -------------------------------------------------------------
    let gravity = GRAVITY * planet.radius / REF_RADIUS;
    let was_on_ground = fp.on_ground;
    fp.vel_up -= gravity * dt;
    if climbing {
        fp.vel_up = CLIMB_SPEED;
    } else if was_on_ground && tapped(KeyCode::Space) {
        fp.vel_up = JUMP_SPEED;
    }
    fp.feet += fp.vel_up * dt;
    let floor = ground_at(planet, &solids, fp.dir);
    // Walking downhill keeps the feet on the ground (stepping off a roof does not).
    if was_on_ground && fp.vel_up <= 0.0 && fp.feet - floor < speed * dt * MAX_SLOPE + 0.05 {
        fp.feet = floor;
    }
    fp.on_ground = fp.feet <= floor;
    if fp.on_ground {
        fp.feet = floor;
        fp.vel_up = fp.vel_up.max(0.0);
    }

    // --- Camera --------------------------------------------------------------------------------
    let up = fp.dir;
    fp.forward = (fp.forward - up * fp.forward.dot(up)).normalize_or(up.any_orthonormal_vector());
    let eye = planet.center + up * (fp.feet + EYE_HEIGHT);
    let look = fp.forward * fp.pitch.cos() + up * fp.pitch.sin();
    let pose = blended(&mut fp, Transform::from_translation(eye).looking_to(look, up), dt);
    if let Ok(mut t) = cam_q.single_mut() {
        *t = pose;
    }

    // --- Items: aim, pick up, throw ------------------------------------------------------------
    let aim = look.normalize_or(fp.forward);
    fp.aimed = world
        .piles
        .values()
        .filter(|p| p.snap.planet == fp.planet)
        .filter_map(|p| {
            let middle = p.pos + (p.pos - planet.center).normalize_or(Vec3::Y) * 0.15;
            geo::ray_sphere(eye, aim, middle, AIM_RADIUS).filter(|t| *t <= REACH).map(|t| (t, p.snap.id))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, id)| id);
    if !fp.bag_open {
        if mouse.just_pressed(MouseButton::Left)
            && let Some(pile) = fp.aimed
        {
            net.command(GameCommand::Pickup { pile });
        }
        // Holding a weapon: the left button fires (held down = automatic), unless an item lies
        // in the aim, which a click picks up first.
        fp.fire_cd = (fp.fire_cd - dt).max(0.0);
        if mouse.pressed(MouseButton::Left)
            && fp.aimed.is_none()
            && fp.fire_cd <= 0.0
            && let Some(w) = me.and_then(|s| s.hand).and_then(|k| content.item(k).weapon)
        {
            net.command(GameCommand::Fire { dir: aim.to_array() });
            fp.fire_cd = w.cooldown;
        }
        if mouse.just_pressed(MouseButton::Right)
            && let Some(item) = me.and_then(|s| s.hand)
        {
            net.command(GameCommand::Drop { item, amount: MILLI as u64, dir: fp.throw_spot() });
        }
    }

    // --- Tell the server -----------------------------------------------------------------------
    fp.send_in -= dt;
    if fp.send_in <= 0.0 && fp.dir.distance(fp.sent) > 1e-6 {
        net.command(GameCommand::AvatarMove { dir: fp.dir.to_array() });
        fp.sent = fp.dir;
        fp.send_in = SEND_EVERY;
    }
}

/// The held item, drawn as a child of the camera at the lower right.
#[derive(Component)]
pub struct HandVisual;

/// Shows the item in the hand while walking (a box in the item's colour and size).
pub fn hand_item(
    mut commands: Commands,
    fp: Res<FirstPerson>,
    world: Option<Res<ClientWorld>>,
    content: Res<Content>,
    (mut meshes, mut materials): (ResMut<Assets<Mesh>>, ResMut<Assets<StandardMaterial>>),
    cam_q: Query<Entity, With<MainCamera>>,
    shown_q: Query<Entity, With<HandVisual>>,
    mut shown: Local<Option<ItemKind>>,
) {
    let want: Option<ItemKind> = world.as_deref().and_then(|w| w.my_stats()).and_then(|s| s.hand).filter(|_| fp.walking());
    if want == *shown && shown_q.iter().next().is_some() == want.is_some() {
        return;
    }
    for e in &shown_q {
        commands.entity(e).despawn();
    }
    *shown = want;
    let (Some(kind), Ok(cam)) = (want, cam_q.single()) else { return };
    let Some(look) = content.0.item(kind).portable else { return };
    let (w, h, l) = look.size;
    let (r, g, b) = look.color;
    // Held like a torch: forward, a little to the right, tilted up.
    let t = Transform::from_xyz(0.34, -0.3, -0.9 - l * 0.1).with_rotation(Quat::from_euler(EulerRot::YXZ, 0.25, 0.3, 0.0));
    commands.entity(cam).with_child((
        HandVisual,
        t,
        Mesh3d(meshes.add(Cuboid::new(w, h, l))),
        MeshMaterial3d(materials.add(StandardMaterial { base_color: Color::srgb_u8(r, g, b), perceptual_roughness: 0.9, ..default() })),
    ));
}

#[derive(Component)]
pub struct LandingPadVisual;

/// Draws every player's landing pad (a dark platform with a ring in the player's colour).
pub fn spawn_landing_pads(
    mut commands: Commands,
    world: Option<Res<ClientWorld>>,
    existing: Query<(), With<LandingPadVisual>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let Some(world) = world else { return };
    if !existing.is_empty() || world.players.is_empty() {
        return;
    }
    let deck = materials.add(StandardMaterial { base_color: Color::srgb(0.16, 0.18, 0.21), metallic: 0.6, perceptual_roughness: 0.45, ..default() });
    for player in &world.players {
        let Some(pad) = world.system.landing_pad(player.slot) else { continue };
        let p = &world.system.planets[pad.planet as usize];
        let rot = Quat::from_rotation_arc(Vec3::Y, pad.dir);
        let height = pad.top - pad.bottom;
        let (r, g, b) = cc_core::PLAYER_COLORS[player.color as usize % cc_core::PLAYER_COLORS.len()];
        let glow = materials.add(StandardMaterial {
            base_color: Color::srgb_u8(r, g, b),
            emissive: LinearRgba::from(Color::srgb_u8(r, g, b)) * 6.0,
            ..default()
        });
        commands
            .spawn((
                WorldEntity,
                LandingPadVisual,
                Transform::from_translation(p.center + pad.dir * (pad.bottom + height * 0.5)).with_rotation(rot),
                Visibility::default(),
                Mesh3d(meshes.add(Cylinder::new(PAD_RADIUS, height))),
                MeshMaterial3d(deck.clone()),
            ))
            .with_children(|c| {
                c.spawn((
                    Transform::from_xyz(0.0, height * 0.5 + 0.02, 0.0),
                    Mesh3d(meshes.add(Torus::new(PAD_RADIUS * 0.72, PAD_RADIUS * 0.8))),
                    MeshMaterial3d(glow),
                ));
            });
    }
}

/// Leaving the match: no grabbed cursor, nothing left over for the next one.
pub fn reset(mut fp: ResMut<FirstPerson>, mut cursor_q: Query<&mut CursorOptions, With<PrimaryWindow>>) {
    *fp = FirstPerson::default();
    grab_cursor(&mut cursor_q, false);
}

#[cfg(test)]
mod tests {
    use super::*;
    use cc_core::settings::MatchSettings;

    fn system() -> StarSystem {
        cc_core::system::generate(&MatchSettings::default(), 2)
    }

    #[test]
    fn a_box_is_a_roof_only_over_its_footprint() {
        let sys = system();
        let p = sys.planets[0].clone();
        let dir = p.start_dir;
        let pos = p.center + dir * (p.radius + p.height(dir));
        let solid = Solid {
            pos,
            to_local: Quat::from_rotation_arc(Vec3::Y, dir).inverse(),
            base_r: (pos - p.center).length(),
            min: Vec3::new(-3.0, 0.0, -3.0),
            max: Vec3::new(3.0, 8.0, 3.0),
        };
        let solids = [solid];
        let on_roof = ground_at(&p, &solids, dir);
        assert!((on_roof - (p.radius + p.height(dir) + 8.0)).abs() < 1e-3);
        let beside = cc_core::geo::offset(dir, 0.5, 6.0 / p.radius);
        assert!((ground_at(&p, &solids, beside) - (p.radius + p.height(beside))).abs() < 1e-3);
    }

    #[test]
    fn gravity_points_down_and_falls_off_with_distance() {
        let sys = system();
        let p = &sys.planets[0];
        let up = p.start_dir;
        let surface = gravity_at(&sys, p.center + up * p.radius);
        let far = gravity_at(&sys, p.center + up * p.radius * 2.0);
        assert!(surface.normalize().dot(-up) > 0.99, "pulls towards the centre");
        let g = GRAVITY * p.radius / REF_RADIUS;
        assert!((surface.length() - g).abs() < g * 0.05);
        // Inverse square: twice as far, a quarter of the pull (other planets add a little).
        assert!((far.length() / surface.length() - 0.25).abs() < 0.03);
    }
}
