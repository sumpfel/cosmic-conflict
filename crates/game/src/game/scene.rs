//! The space scene: camera, the deep-space sky (`sky.rs`), the sun and its light, and the
//! home-screen backdrop.

use bevy::camera::{Exposure, Hdr};
use bevy::core_pipeline::tonemapping::Tonemapping;
use bevy::light::{CascadeShadowConfigBuilder, ShadowFilteringMethod};
use bevy::post_process::bloom::Bloom;
use bevy::prelude::*;
use cc_core::system::{Biome, Planet, SUN_RADIUS};

use super::models::Models;
use super::planet_mesh::planet_mesh;
use super::planet_render::{BASE_EV100, PlanetAssets, SUN_COLOR, SunMaterial, SunShadowLight, spawn_planet_visual};
use crate::settings::Settings;

#[derive(Component)]
pub struct MainCamera;

#[derive(Component)]
pub struct StarField;

#[derive(Component)]
pub struct MenuBackdrop;

#[derive(Component)]
pub struct SunLight;

pub const STAR_DISTANCE: f32 = 40_000.0;

pub fn setup_scene(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut sun_materials: ResMut<Assets<SunMaterial>>,
) {
    // Anti-aliasing, bloom and the shadow filter follow the graphics settings
    // (`planet_render::apply_graphics`).
    commands.spawn((
        MainCamera,
        Camera3d::default(),
        Hdr,
        ShadowFilteringMethod::Gaussian,
        Camera { clear_color: ClearColorConfig::Custom(Color::BLACK), ..default() },
        Projection::Perspective(PerspectiveProjection { fov: 0.8, near: 0.2, far: STAR_DISTANCE * 1.5, ..default() }),
        Tonemapping::TonyMcMapface,
        Bloom::NATURAL,
        Exposure { ev100: BASE_EV100 },
        Msaa::Sample4,
        Transform::from_xyz(0.0, 300.0, 1200.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));
    commands.insert_resource(GlobalAmbientLight { color: Color::srgb(0.55, 0.65, 1.0), brightness: 120.0, ..default() });


    // The sun: a boiling emissive sphere, a soft corona and the light of the whole system.
    let sun_color = Vec3::new(90.0, 55.0, 20.0);
    let sun_mat = sun_materials.add(SunMaterial::surface(sun_color));
    let corona = sun_materials.add(SunMaterial::corona(sun_color, SUN_RADIUS, 0.035));
    let sphere = meshes.add(Sphere::new(1.0).mesh().ico(48).expect("ico"));
    commands
        .spawn((
            Mesh3d(sphere.clone()),
            MeshMaterial3d(sun_mat),
            Transform::from_scale(Vec3::splat(SUN_RADIUS)),
            bevy::light::NotShadowCaster,
        ))
        .with_children(|c| {
            // Must not cast: the directional shadow light starts in the sun.
            c.spawn((Mesh3d(sphere), MeshMaterial3d(corona), Transform::from_scale(Vec3::splat(3.2)), bevy::light::NotShadowCaster));
        });
    commands.spawn((
        SunLight,
        PointLight {
            color: SUN_COLOR,
            intensity: 1.6e10,
            range: 100_000.0,
            radius: SUN_RADIUS,
            shadow_maps_enabled: false,
            ..default()
        },
        Transform::default(),
    ));
    // Sunlight with shadows for the planet in view (aimed and faded by `planet_render`).
    commands.spawn((
        SunShadowLight,
        DirectionalLight { color: SUN_COLOR, illuminance: 0.0, shadow_maps_enabled: false, ..default() },
        Transform::default(),
        CascadeShadowConfigBuilder { num_cascades: 3, minimum_distance: 0.1, maximum_distance: 200.0, first_cascade_far_bound: 40.0, overlap_proportion: 0.25 }
            .build(),
    ));
}

/// The star field is "infinitely" far away: it follows the camera.
pub fn follow_stars(cam: Query<&GlobalTransform, With<MainCamera>>, mut stars: Query<&mut Transform, With<StarField>>) {
    let Ok(cam) = cam.single() else { return };
    for mut t in &mut stars {
        t.translation = cam.translation();
    }
}

const BACKDROP: Vec3 = Vec3::new(1100.0, 0.0, 0.0);
/// Where the home-screen camera rests and what it looks at.
const BACKDROP_CAM: Vec3 = Vec3::new(1110.0, 55.0, 245.0);
const BACKDROP_LOOK: Vec3 = Vec3::new(1015.0, 10.0, 0.0);

/// The home-screen intro clock (seconds of `Time`), shared by the menu overlay (`ui/menu.rs`:
/// hyperspace streaks, flash, title) and the camera. `None` until the menu starts it.
#[derive(Resource, Default)]
pub struct MenuIntro {
    pub start: Option<f32>,
    /// Models loaded, backdrop built and the frame rate steady: the jump may start (until then
    /// the menu shows a loading screen, so start-up hitches never land inside the warp).
    pub ready: bool,
}

/// Sets `MenuIntro::ready` once the models are loaded, the backdrop exists and 20 frames in a
/// row took under 25 ms, or at the latest 4 s after the models arrived (slow PCs).
pub fn menu_intro_ready(
    time: Res<Time>,
    models: Option<Res<Models>>,
    backdrop: Query<(), With<MenuBackdrop>>,
    mut intro: ResMut<MenuIntro>,
    mut steady: Local<(u32, f32)>,
) {
    if intro.ready {
        *steady = (0, 0.0);
        return;
    }
    if !models.is_some_and(|m| m.ready) || backdrop.is_empty() {
        *steady = (0, 0.0);
        return;
    }
    steady.0 = if time.delta_secs() < 0.025 { steady.0 + 1 } else { 0 };
    steady.1 += time.delta_secs();
    intro.ready = steady.0 >= 20 || steady.1 > 4.0;
}

/// When the jump to hyperspace ends with the white flash (seconds into the intro).
pub const WARP_END: f32 = 2.0;
/// How long the camera takes to brake from the drop-out point to its place.
const ARRIVE: f32 = 2.6;
/// Normal field of view (see `setup_scene`); the arrival starts much wider.
const FOV: f32 = 0.8;

/// After the flash, the camera drops out of warp far behind its place and brakes hard towards
/// the planet, unrolling and narrowing the field of view as it settles.
pub fn menu_camera_intro(
    time: Res<Time>,
    intro: Res<MenuIntro>,
    backdrop: Query<(), With<MenuBackdrop>>,
    mut cam: Query<(&mut Transform, &mut Projection), With<MainCamera>>,
    mut finished: Local<Option<f32>>,
) {
    if backdrop.is_empty() || (intro.start.is_some() && *finished == intro.start) {
        return;
    }
    let Ok((mut t, mut proj)) = cam.single_mut() else { return };
    // Before the jump the camera already waits at the drop-out point, so everything it will
    // see there is drawn (and its shaders compiled) behind the loading screen.
    let k = intro.start.map_or(0.0, |s| ((time.elapsed_secs() - s - WARP_END) / ARRIVE).clamp(0.0, 1.0));
    let rest = (1.0 - k).powi(4);
    let back = (BACKDROP_CAM - BACKDROP_LOOK).normalize();
    *t = Transform::from_translation(BACKDROP_CAM + back * 1400.0 * rest).looking_at(BACKDROP_LOOK, Vec3::Y);
    t.rotate_local_z(rest * 0.5);
    if let Projection::Perspective(p) = &mut *proj {
        p.fov = FOV + 0.9 * rest;
    }
    if k >= 1.0 {
        *finished = intro.start;
    }
}

/// A lone home world filling the right half of the home screen. Runs every frame on the home
/// screen and spawns the backdrop when it is missing (the models are created at start-up).
#[allow(clippy::too_many_arguments)]
pub fn ensure_menu_backdrop(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut planet_assets: PlanetAssets,
    models: Option<Res<Models>>,
    settings: Res<Settings>,
    existing: Query<Entity, With<MenuBackdrop>>,
    mut built_with: Local<u32>,
    mut cam: Query<&mut Transform, With<MainCamera>>,
) {
    let Some(models) = models else { return };
    let subdivisions = settings.graphics.planet_subdivisions(60.0);
    if !existing.is_empty() {
        // Rebuild when the planet mesh setting changes.
        if *built_with != subdivisions {
            for e in &existing {
                commands.entity(e).despawn();
            }
        }
        return;
    }
    let planet = Planet {
        id: 0,
        name: "Backdrop".into(),
        center: BACKDROP,
        radius: 60.0,
        biome: Biome::Terran,
        seed: 1234,
        home: None,
        start_dir: Vec3::Y,
        relief: 2.4,
        rings: false,
    };
    let mesh = meshes.add(planet_mesh(&planet, subdivisions));
    spawn_planet_visual(&mut commands, &mut planet_assets, models.sphere.clone(), &planet, mesh, MenuBackdrop);
    *built_with = subdivisions;
    if let Ok(mut t) = cam.single_mut() {
        *t = Transform::from_translation(BACKDROP_CAM).looking_at(BACKDROP_LOOK, Vec3::Y);
    }
}

pub fn despawn_menu_backdrop(mut commands: Commands, q: Query<Entity, With<MenuBackdrop>>) {
    for e in &q {
        commands.entity(e).despawn();
    }
}

pub fn spin_backdrop(time: Res<Time>, mut q: Query<&mut Transform, With<MenuBackdrop>>) {
    for mut t in &mut q {
        t.rotate_y(time.delta_secs() * 0.02);
    }
}
