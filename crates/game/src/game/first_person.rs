//! First-person mode (SCRUM-45): step out of the command view and walk on a planet as your own
//! Commander.
//!
//! * The HUD's "First person" button sends `EnterFirstPerson`; the server spawns the avatar next
//!   to a command centre / outpost (on the focused planet, else at home) and names it in
//!   `PlayerSnap::avatar`. Every entry spawns a fresh one at the base.
//! * WASD walk (Shift sprints), the mouse looks around, Space jumps.
//! * **One rule for the ground**: you walk up anything up to 45°; anything steeper in front of
//!   you (a cliff, a wall, a building) is climbed at climbing speed while you keep walking into
//!   it, and you step onto its top. Gravity pulls towards the planet's centre and grows with
//!   the planet's radius (same density everywhere), so on small moons you jump higher.
//! * Buildings are solid boxes from their 3D models' bounds.
//! * The client moves the avatar and reports its position 10× a second (`AvatarMove`); the
//!   server only accepts steps it could have walked. Enemies see it and shoot at it.
//! * Esc returns to command mode (the avatar is removed); dying does too.

use std::collections::HashMap;

use bevy::camera::primitives::MeshAabb;
use bevy::input::mouse::AccumulatedMouseMotion;
use bevy::prelude::*;
use bevy::window::{CursorGrabMode, CursorOptions, PrimaryWindow};
use cc_core::content::{BuildingKind, ContentDb};
use cc_core::system::Planet;
use cc_protocol::{EntityId, GameCommand, NO_PLANET};

use super::camera::OrbitCam;
use super::models::Models;
use super::scene::MainCamera;
use super::world::ClientWorld;
use crate::net::Net;
use crate::Content;

/// Eye height above the feet (m).
pub const EYE_HEIGHT: f32 = 1.7;
/// Walking speed as a fraction of the avatar's speed (Shift = full speed).
const WALK: f32 = 0.6;
/// Take-off speed of a jump (m/s).
const JUMP_SPEED: f32 = 6.5;
/// Gravity (m/s²) on a planet of `REF_RADIUS` metres; proportional to the radius.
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
/// Seconds to wait for the server's avatar before giving up (it sent a notice why).
const ENTER_TIMEOUT: f32 = 3.0;
/// Seconds the camera eases into the first-person view.
const BLEND_TIME: f32 = 0.35;
/// Building boxes are shrunk around their middle by this much (round models fill their
/// bounds less than a box would).
const BOX_SHRINK: f32 = 0.85;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Mode {
    /// The normal RTS view.
    #[default]
    Command,
    /// Asked the server for an avatar, waiting for it to appear.
    Entering { waited: f32 },
    Walking,
}

#[derive(Resource, Default)]
pub struct FirstPerson {
    pub mode: Mode,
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
    pub climbing: bool,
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

    pub fn avatar(&self) -> Option<EntityId> {
        self.avatar
    }

    /// The HUD button: ask the server for an avatar (at a base on `planet` if possible).
    pub fn request_enter(&mut self, net: &Net, planet: u16) {
        if self.mode == Mode::Command {
            net.command(GameCommand::EnterFirstPerson { planet });
            self.mode = Mode::Entering { waited: 0.0 };
        }
    }
}

/// Run condition for the RTS camera and input: not while walking.
pub fn command_view(fp: Res<FirstPerson>) -> bool {
    !fp.walking()
}

/// A building as a solid box standing on the planet.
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

fn solids(world: &ClientWorld, content: &ContentDb, boxes: &mut HashMap<BuildingKind, (Vec3, Vec3)>, models: &Models, meshes: &Assets<Mesh>, planet: &Planet) -> Vec<Solid> {
    world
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
        .collect()
}

fn grab_cursor(q: &mut Query<&mut CursorOptions, With<PrimaryWindow>>, on: bool) {
    if let Ok(mut c) = q.single_mut() {
        c.grab_mode = if on { CursorGrabMode::Locked } else { CursorGrabMode::None };
        c.visible = !on;
    }
}

/// Back to the command view, looking at where the avatar stood.
fn leave(fp: &mut FirstPerson, orbit: Option<&mut OrbitCam>, world: &ClientWorld, cursor: &mut Query<&mut CursorOptions, With<PrimaryWindow>>) {
    grab_cursor(cursor, false);
    fp.mode = Mode::Command;
    fp.climbing = false;
    fp.blend = None;
    if let (Some(o), Some(p)) = (orbit, world.system.planet(fp.planet)) {
        o.focus_planet(&world.system, p.id);
        o.look_at_dir(fp.dir);
        o.target_dist = p.radius + p.height(fp.dir) + 45.0;
        o.dist = o.target_dist;
    }
}

#[allow(clippy::too_many_arguments)]
pub fn first_person(
    time: Res<Time>,
    keys: Res<ButtonInput<KeyCode>>,
    motion: Res<AccumulatedMouseMotion>,
    world: Option<Res<ClientWorld>>,
    content: Res<Content>,
    (models, meshes, net): (Res<Models>, Res<Assets<Mesh>>, Res<Net>),
    mut fp: ResMut<FirstPerson>,
    mut orbit: Option<ResMut<OrbitCam>>,
    mut cam_q: Query<&mut Transform, With<MainCamera>>,
    mut vis_q: Query<&mut Visibility>,
    mut cursor_q: Query<&mut CursorOptions, With<PrimaryWindow>>,
    mut egui: bevy_egui::EguiContexts,
    mut dev_started: Local<bool>,
) {
    let Some(world) = world else { return };
    let content = &content.0;
    let dt = time.delta_secs().min(0.05);
    let ui_keys = egui.ctx_mut().map(|c| c.egui_wants_keyboard_input()).unwrap_or(false);
    let mine = world.my_stats().and_then(|s| s.avatar);

    // Development helper: `CC_FIRST_PERSON=1` steps out as soon as the match runs.
    if !*dev_started && std::env::var_os("CC_FIRST_PERSON").is_some() && world.my_stats().is_some() {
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
                fp.mode = if waited + dt > ENTER_TIMEOUT { Mode::Command } else { Mode::Entering { waited: waited + dt } };
                return;
            };
            let Ok(t) = cam_q.single() else { return };
            let planet = &world.system.planets[u.snap.planet as usize];
            let dir = Vec3::from_array(u.snap.pos).normalize_or(Vec3::Y);
            let solids = solids(&world, content, &mut fp.boxes, &models, &meshes, planet);
            let look = t.forward().as_vec3();
            fp.avatar = Some(id);
            fp.planet = planet.id;
            fp.dir = dir;
            fp.feet = ground_at(planet, &solids, dir);
            fp.vel_up = 0.0;
            fp.forward = (look - dir * look.dot(dir)).normalize_or(dir.any_orthonormal_vector());
            fp.pitch = 0.0;
            fp.on_ground = true;
            fp.climbing = false;
            fp.send_in = SEND_EVERY;
            fp.sent = dir;
            fp.blend = Some((*t, 1.0));
            fp.mode = Mode::Walking;
            grab_cursor(&mut cursor_q, true);
            // Lighting, shadows and labels follow the focused planet.
            if let Some(o) = orbit.as_deref_mut() {
                o.focus_planet(&world.system, planet.id);
            }
            return;
        }
        Mode::Walking => {}
    }

    // Died (the server sent a notice), removed, or Esc: back to command mode.
    let alive = mine.is_some() && mine == fp.avatar && fp.avatar.is_some_and(|id| world.units.contains_key(&id));
    if !alive || (!ui_keys && keys.just_pressed(KeyCode::Escape)) {
        if alive {
            net.command(GameCommand::LeaveFirstPerson);
        }
        leave(&mut fp, orbit.as_deref_mut(), &world, &mut cursor_q);
        return;
    }
    let Some(planet) = world.system.planet(fp.planet) else { return };
    let solids = solids(&world, content, &mut fp.boxes, &models, &meshes, planet);
    let up = fp.dir;

    // --- Look ----------------------------------------------------------------------------------
    let d = motion.delta;
    if d != Vec2::ZERO {
        fp.forward = Quat::from_axis_angle(up, -d.x * LOOK) * fp.forward;
        fp.pitch = (fp.pitch - d.y * LOOK).clamp(-MAX_PITCH, MAX_PITCH);
    }
    fp.forward = (fp.forward - up * fp.forward.dot(up)).normalize_or(up.any_orthonormal_vector());
    let right = fp.forward.cross(up);

    // --- Walk / climb --------------------------------------------------------------------------
    let pressed = |ks: [KeyCode; 2]| !ui_keys && keys.any_pressed(ks);
    let mut wish = Vec3::ZERO;
    for (ks, v) in [
        ([KeyCode::KeyW, KeyCode::ArrowUp], fp.forward),
        ([KeyCode::KeyS, KeyCode::ArrowDown], -fp.forward),
        ([KeyCode::KeyD, KeyCode::ArrowRight], right),
        ([KeyCode::KeyA, KeyCode::ArrowLeft], -right),
    ] {
        if pressed(ks) {
            wish += v;
        }
    }
    let wish = wish.normalize_or_zero();
    let kind = content.avatar_kind().unwrap_or(0);
    let top_speed = world.stats_of(world.me).map(|s| s.unit(kind).speed).unwrap_or(content.unit(kind).speed);
    let speed = top_speed * if pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]) { 1.0 } else { WALK };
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
    } else if was_on_ground && !ui_keys && keys.just_pressed(KeyCode::Space) {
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
    let mut pose = Transform::from_translation(eye).looking_to(look, up);
    if let Some((from, w)) = fp.blend {
        let w = w - dt / BLEND_TIME;
        fp.blend = (w > 0.0).then_some((from, w));
        let a = 1.0 - w.max(0.0);
        let a = a * a * (3.0 - 2.0 * a);
        pose.translation = from.translation.lerp(pose.translation, a);
        pose.rotation = from.rotation.slerp(pose.rotation, a);
    }
    if let Ok(mut t) = cam_q.single_mut() {
        *t = pose;
    }

    // --- Tell the server -----------------------------------------------------------------------
    fp.send_in -= dt;
    if fp.send_in <= 0.0 && fp.dir.distance(fp.sent) > 1e-6 {
        net.command(GameCommand::AvatarMove { dir: fp.dir.to_array() });
        fp.sent = fp.dir;
        fp.send_in = SEND_EVERY;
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

    fn planet() -> Planet {
        cc_core::system::generate(&MatchSettings::default(), 2).planets[0].clone()
    }

    #[test]
    fn a_box_is_a_roof_only_over_its_footprint() {
        let p = planet();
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
}
