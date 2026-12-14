//! The deep-space backdrop: a huge sphere that follows the camera (`scene::follow_stars`) with
//! the sky shader (`assets/shaders/sky.wesl`).
//!
//! The Milky Way (bright core, lumpy star clouds, dark dust lanes) and the coloured emission
//! nebulae are dozens of noise octaves per direction but never change, so they are baked once
//! into a cube map on background threads at start-up (`bake_sky`, ~0.5 s; until then the sky
//! shows stars only). The shader adds what needs the pixel size per pixel: three layers of
//! anti-aliased, twinkling stars (denser along the galaxy) and a few distant galaxies. The noise
//! here is a port of `planet_common.wesl` (same hashes, same look).

use bevy::asset::RenderAssetUsages;
use bevy::image::{ImageSampler, ImageSamplerDescriptor};
use bevy::mesh::MeshVertexBufferLayoutRef;
use bevy::pbr::{MaterialPipeline, MaterialPipelineKey};
use bevy::prelude::*;
use bevy::render::render_resource::{
    AsBindGroup, Extent3d, RenderPipelineDescriptor, ShaderType, SpecializedMeshPipelineError, TextureDimension, TextureFormat,
    TextureViewDescriptor, TextureViewDimension,
};
use bevy::shader::ShaderRef;
use crossbeam_channel::Receiver;

use super::scene::{STAR_DISTANCE, StarField};

/// Edge length of each cube map face (texels). A texel covers ~5 screen pixels; the baked
/// features are all much larger.
const BAKE_SIZE: usize = 512;
/// Noise octaves of the baked sky.
const BAKE_OCTAVES: i32 = 5;

pub struct SkyPlugin;

impl Plugin for SkyPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(MaterialPlugin::<SkyMaterial>::default())
            .add_systems(Startup, spawn_sky)
            .add_systems(Update, finish_sky_bake);
    }
}

/// Mirrors `SkyParams` in `sky.wesl`.
#[derive(Clone, Copy, Debug, PartialEq, ShaderType)]
pub struct SkyParams {
    /// xyz: normal of the galactic plane, w: unused.
    pub band: Vec4,
    /// xyz: direction of the galactic core, w: overall brightness.
    pub core: Vec4,
    /// x: seed, y: nebula strength, z: star brightness, w: twinkle amount.
    pub misc: Vec4,
}

impl Default for SkyParams {
    fn default() -> Self {
        // The galaxy crosses the sky at a slant to the system's plane, its core low on one side.
        let band = Vec3::new(0.25, 1.0, 0.35).normalize();
        let towards = Vec3::new(1.0, -0.2, -0.6);
        let core = (towards - band * towards.dot(band)).normalize();
        SkyParams { band: band.extend(0.0), core: core.extend(1.0), misc: Vec4::new(17.0, 1.0, 1.0, 1.0) }
    }
}

#[derive(Asset, TypePath, AsBindGroup, Clone, Debug)]
pub struct SkyMaterial {
    #[uniform(0)]
    pub params: SkyParams,
    /// The baked galaxy and nebulae (a black 1-texel cube until the bake is done).
    #[texture(1, dimension = "cube")]
    #[sampler(2)]
    pub baked: Handle<Image>,
}

impl Material for SkyMaterial {
    fn fragment_shader() -> ShaderRef {
        "shaders/sky.wesl".into()
    }

    fn enable_prepass() -> bool {
        false
    }

    fn enable_shadows() -> bool {
        false
    }

    fn specialize(
        _pipeline: &MaterialPipeline,
        descriptor: &mut RenderPipelineDescriptor,
        _layout: &MeshVertexBufferLayoutRef,
        _key: MaterialPipelineKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        // Seen from inside.
        descriptor.primitive.cull_mode = None;
        Ok(())
    }
}

/// The bake running on a background thread.
#[derive(Resource)]
struct SkyBake {
    rx: Receiver<Vec<u8>>,
    material: Handle<SkyMaterial>,
}

fn cube_image(size: usize, data: Vec<u8>) -> Image {
    let mut image = Image::new(
        Extent3d { width: size as u32, height: size as u32, depth_or_array_layers: 6 },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba16Float,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.texture_view_descriptor = Some(TextureViewDescriptor { dimension: Some(TextureViewDimension::Cube), ..default() });
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor::linear());
    image
}

fn spawn_sky(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<SkyMaterial>>,
) {
    let params = SkyParams::default();
    let placeholder = images.add(cube_image(1, vec![0; 6 * 8]));
    let material = materials.add(SkyMaterial { params, baked: placeholder });
    commands.spawn((
        StarField,
        Mesh3d(meshes.add(Sphere::new(STAR_DISTANCE).mesh().uv(64, 32))),
        MeshMaterial3d(material.clone()),
        Transform::default(),
        bevy::light::NotShadowCaster,
        bevy::light::NotShadowReceiver,
    ));
    let (tx, rx) = crossbeam_channel::bounded(1);
    let spawned = std::thread::Builder::new().name("sky bake".into()).spawn(move || {
        let _ = tx.send(bake_sky(&params, BAKE_SIZE));
    });
    if spawned.is_ok() {
        commands.insert_resource(SkyBake { rx, material });
    }
}

fn finish_sky_bake(
    mut commands: Commands,
    bake: Option<Res<SkyBake>>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<SkyMaterial>>,
) {
    let Some(bake) = bake else { return };
    match bake.rx.try_recv() {
        Ok(data) => {
            let baked = images.add(cube_image(BAKE_SIZE, data));
            if let Some(mut m) = materials.get_mut(&bake.material) {
                m.baked = baked;
            }
            commands.remove_resource::<SkyBake>();
        }
        Err(crossbeam_channel::TryRecvError::Empty) => {}
        Err(crossbeam_channel::TryRecvError::Disconnected) => commands.remove_resource::<SkyBake>(),
    }
}

// ------------------------------------------------------------------ bake

/// Direction through texel (`s`, `t`, both 0..1 across the face, `t` downwards) of cube face
/// `face` (+X, -X, +Y, -Y, +Z, -Z: the wgpu / Vulkan convention).
pub fn cube_texel_dir(face: usize, s: f32, t: f32) -> Vec3 {
    let (sc, tc) = (2.0 * s - 1.0, 2.0 * t - 1.0);
    match face {
        0 => Vec3::new(1.0, -tc, -sc),
        1 => Vec3::new(-1.0, -tc, sc),
        2 => Vec3::new(sc, 1.0, tc),
        3 => Vec3::new(sc, -1.0, -tc),
        4 => Vec3::new(sc, -tc, 1.0),
        _ => Vec3::new(-sc, -tc, -1.0),
    }
    .normalize()
}

/// The galaxy and nebulae for every texel of a `size`² cube map, as RGBA16F bytes (faces in
/// order, rows top to bottom). Runs the six faces in parallel.
pub fn bake_sky(params: &SkyParams, size: usize) -> Vec<u8> {
    let faces: Vec<Vec<u8>> = std::thread::scope(|scope| {
        let jobs: Vec<_> = (0..6)
            .map(|face| {
                scope.spawn(move || {
                    let mut out = Vec::with_capacity(size * size * 8);
                    for y in 0..size {
                        for x in 0..size {
                            let d = cube_texel_dir(face, (x as f32 + 0.5) / size as f32, (y as f32 + 0.5) / size as f32);
                            let c = sky_color(params, d);
                            for v in [c.x, c.y, c.z, 1.0] {
                                out.extend_from_slice(&f16_bits(v).to_le_bytes());
                            }
                        }
                    }
                    out
                })
            })
            .collect();
        jobs.into_iter().map(|j| j.join().unwrap_or_else(|_| vec![0; size * size * 8])).collect()
    });
    faces.concat()
}

/// Linear HDR colour of the baked part of the sky in direction `d`.
pub fn sky_color(sky: &SkyParams, d: Vec3) -> Vec3 {
    let gw = band_weight(sky, d);
    let mut col = Vec3::new(0.0012, 0.0014, 0.0028) * (1.0 + 2.0 * gw);
    col += galaxy(sky, d, BAKE_OCTAVES) * 0.03;
    col += nebulae(sky, d, BAKE_OCTAVES) * 0.07 * sky.misc.y;
    col * sky.core.w
}

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Where the galaxy is: 1 in the middle of the band (also in the shader, for the star density).
fn band_weight(sky: &SkyParams, d: Vec3) -> f32 {
    let b = d.dot(sky.band.truncate());
    let core = d.dot(sky.core.truncate()) * 0.5 + 0.5;
    let width = 0.08 + 0.1 * core * core;
    (-b * b / (2.0 * width * width)).exp()
}

/// The Milky Way: a wavy band, thicker towards the bright core, with lumpy star clouds and dark
/// dust lanes along its middle.
fn galaxy(sky: &SkyParams, d: Vec3, octaves: i32) -> Vec3 {
    let s = sky.misc.x;
    let seed = Vec3::new(s * 0.13, -s * 0.07, s * 0.05);
    let toward_core = d.dot(sky.core.truncate());
    let core01 = toward_core * 0.5 + 0.5;
    let b = d.dot(sky.band.truncate()) + fbm(d * 2.5 + seed, 2) * 0.05;
    let width = 0.07 + 0.1 * core01 * core01;
    let disk = (-b * b / (2.0 * width * width)).exp();
    let bulge = (-(1.0 - toward_core) * 7.0).exp() * (-b * b / 0.03).exp();
    let clouds = fbm(d * 7.0 + seed, octaves);
    let mut lum = disk * (0.25 + 0.75 * smoothstep(-0.3, 0.45, clouds)) * (0.35 + 0.65 * core01) + bulge * 1.6;
    let lane_b = b - 0.012;
    let lane = (-lane_b * lane_b / (2.0 * (width * 0.38).powi(2))).exp();
    let dust = lane * smoothstep(-0.2, 0.25, fbm(d * 11.0 + seed + Vec3::new(4.0, 1.0, 9.0), octaves));
    lum *= 1.0 - 0.85 * dust;
    let blue = Vec3::new(0.5, 0.6, 0.95);
    let warm = Vec3::new(1.0, 0.78, 0.55);
    blue.lerp(warm, (bulge * 2.5 + core01 * 0.35 + dust * 0.4).clamp(0.0, 1.0)) * lum
}

/// Emission nebulae: domain-warped gas in a few regions of the sky, magenta / red and teal, with
/// brighter knots.
fn nebulae(sky: &SkyParams, d: Vec3, octaves: i32) -> Vec3 {
    let s = sky.misc.x;
    let seed = Vec3::new(s * 0.31, s * 0.17, -s * 0.11);
    let region = smoothstep(0.0, 0.35, fbm(d * 1.3 + seed + Vec3::new(3.0, 7.0, 1.0), 2));
    if region <= 0.0 {
        return Vec3::ZERO;
    }
    let p = d * 2.6 + seed;
    let warp = Vec3::new(
        gnoise(p * 0.9 + Vec3::new(5.2, 1.3, 7.7)),
        gnoise(p * 0.9 + Vec3::new(9.1, 4.4, 2.8)),
        gnoise(p * 0.9 + Vec3::new(3.3, 8.6, 6.1)),
    );
    let q = p + warp * 1.1;
    let gas = (fbm(q, octaves) * 1.6 + 0.35).clamp(0.0, 1.0).powf(1.8) * region;
    let knots = (fbm(q * 2.7 + Vec3::new(1.7, -2.1, 0.4), (octaves - 1).max(1)) + 0.1).clamp(0.0, 1.0).powi(3) * gas;
    let hue = smoothstep(-0.25, 0.3, gnoise(d * 1.6 + seed * 2.0));
    let magenta = Vec3::new(0.95, 0.18, 0.42);
    let teal = Vec3::new(0.12, 0.58, 0.85);
    magenta.lerp(teal, hue) * gas + Vec3::new(1.0, 0.62, 0.7) * knots * 1.5
}

// ------------------------------------------------------------------ noise (port of the shader's)

fn pcg3d(v: [u32; 3]) -> [u32; 3] {
    let mut v = v.map(|x| x.wrapping_mul(1664525).wrapping_add(1013904223));
    v[0] = v[0].wrapping_add(v[1].wrapping_mul(v[2]));
    v[1] = v[1].wrapping_add(v[2].wrapping_mul(v[0]));
    v[2] = v[2].wrapping_add(v[0].wrapping_mul(v[1]));
    v = v.map(|x| x ^ (x >> 16));
    v[0] = v[0].wrapping_add(v[1].wrapping_mul(v[2]));
    v[1] = v[1].wrapping_add(v[2].wrapping_mul(v[0]));
    v[2] = v[2].wrapping_add(v[0].wrapping_mul(v[1]));
    v
}

fn grad3(i: Vec3) -> Vec3 {
    let h = pcg3d([i.x as i32 as u32, i.y as i32 as u32, i.z as i32 as u32]);
    let g = |x: u32| (x & 0xffff) as f32 * (2.0 / 65535.0) - 1.0;
    Vec3::new(g(h[0]), g(h[1]), g(h[2]))
}

/// Gradient noise, about -1..1 (`gnoise` in `planet_common.wesl`).
pub fn gnoise(x: Vec3) -> f32 {
    let i = x.floor();
    let f = x - i;
    let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let v = |o: Vec3| grad3(i + o).dot(f - o);
    let va = v(Vec3::new(0.0, 0.0, 0.0));
    let vb = v(Vec3::new(1.0, 0.0, 0.0));
    let vc = v(Vec3::new(0.0, 1.0, 0.0));
    let vd = v(Vec3::new(1.0, 1.0, 0.0));
    let ve = v(Vec3::new(0.0, 0.0, 1.0));
    let vf = v(Vec3::new(1.0, 0.0, 1.0));
    let vg = v(Vec3::new(0.0, 1.0, 1.0));
    let vh = v(Vec3::new(1.0, 1.0, 1.0));
    va + u.x * (vb - va)
        + u.y * (vc - va)
        + u.z * (ve - va)
        + u.x * u.y * (va - vb - vc + vd)
        + u.y * u.z * (va - vc - ve + vg)
        + u.z * u.x * (va - vb - ve + vf)
        + u.x * u.y * u.z * (-va + vb + vc - vd + ve - vf - vg + vh)
}

fn octave_shift(p: Vec3) -> Vec3 {
    Vec3::new(0.80 * p.y + 0.60 * p.z, -0.80 * p.x + 0.36 * p.y - 0.48 * p.z, -0.60 * p.x - 0.48 * p.y + 0.64 * p.z) * 2.03
        + Vec3::new(17.1, -3.7, 9.3)
}

/// fBm of `gnoise` (`fbm` in `planet_common.wesl`).
pub fn fbm(p0: Vec3, octaves: i32) -> f32 {
    let (mut p, mut a, mut s) = (p0, 0.5, 0.0);
    for _ in 0..octaves {
        s += a * gnoise(p);
        p = octave_shift(p);
        a *= 0.5;
    }
    s
}

/// IEEE half-float bits of a finite, non-negative-or-small `v` (truncating).
fn f16_bits(v: f32) -> u16 {
    let x = v.to_bits();
    let sign = ((x >> 16) & 0x8000) as u16;
    let exp = ((x >> 23) & 0xff) as i32 - 127 + 15;
    let mant = x & 0x7f_ffff;
    if exp <= 0 {
        if exp < -10 {
            return sign;
        }
        return sign | ((mant | 0x80_0000) >> (14 - exp)) as u16;
    }
    if exp >= 31 {
        return sign | 0x7c00;
    }
    sign | ((exp as u16) << 10) | (mant >> 13) as u16
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_floats_round_trip() {
        let back = |b: u16| {
            let e = ((b >> 10) & 0x1f) as i32;
            let m = (b & 0x3ff) as f32;
            if e == 0 { m * 2f32.powi(-24) } else { (1.0 + m / 1024.0) * 2f32.powi(e - 15) }
        };
        for v in [0.0, 1.0, 0.5, 0.0012, 0.03, 2.5, 1e-5] {
            let r = back(f16_bits(v));
            assert!((r - v).abs() <= v * 2e-3 + 1e-7, "{v} -> {r}");
        }
    }

    #[test]
    fn cube_faces_point_along_their_axes_and_meet_at_the_edges() {
        for (face, axis) in [Vec3::X, Vec3::NEG_X, Vec3::Y, Vec3::NEG_Y, Vec3::Z, Vec3::NEG_Z].into_iter().enumerate() {
            assert!(cube_texel_dir(face, 0.5, 0.5).dot(axis) > 0.999, "face {face}");
        }
        // The right edge of +Z is the left edge of +X (both seen from inside, rows downwards).
        let a = cube_texel_dir(4, 1.0, 0.3);
        let b = cube_texel_dir(0, 0.0, 0.3);
        assert!(a.distance(b) < 1e-5, "{a} vs {b}");
    }

    #[test]
    fn the_galaxy_is_brighter_than_the_poles_of_its_band() {
        let sky = SkyParams::default();
        let core = sky_color(&sky, sky.core.truncate()).length();
        let pole = sky_color(&sky, sky.band.truncate()).length();
        assert!(core > pole * 5.0, "{core} vs {pole}");
        let c = sky_color(&sky, Vec3::new(0.3, -0.5, 0.8).normalize());
        assert!(c.is_finite() && c.min_element() >= 0.0);
    }
}
