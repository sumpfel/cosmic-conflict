// Deep space around the system, drawn on a huge sphere that follows the camera (directions only,
// so it never moves with the camera). The Milky Way and the nebulae come baked in a cube map
// (`game/sky.rs`, `bake_sky`: same noise, computed once); per pixel come the stars in three
// brightness layers, denser along the galaxy, anti-aliased to the pixel size and twinkling a
// little, and a few distant galaxies. Outputs scene-referred HDR (bloom makes bright stars glow).

import bevy_pbr::render::{
    forward_io::VertexOutput,
    mesh_view_bindings::{view, globals},
};
import super::planet_common::{PI, pcg3d};

struct SkyParams {
    // xyz: normal of the galactic plane, w: unused
    band: vec4<f32>,
    // xyz: direction of the galactic core, w: overall brightness
    core: vec4<f32>,
    // x: seed, y: nebula strength, z: star brightness, w: twinkle amount
    misc: vec4<f32>,
};

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> sky: SkyParams;
// The galaxy and nebulae (linear HDR), baked by `sky.rs`.
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var baked: texture_cube<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var baked_sampler: sampler;

fn hash3(a: u32, b: u32, c: u32) -> vec3<f32> {
    let h = pcg3d(vec3<u32>(a, b, c));
    return vec3<f32>(h & vec3<u32>(0xffffffu)) / 16777215.0;
}

// Cube face (z: 0..5) and equal-angle coordinates (xy: -1..1) of a unit direction.
fn cube_face(d: vec3<f32>) -> vec3<f32> {
    let a = abs(d);
    var uv: vec2<f32>;
    var face: f32;
    if (a.x >= a.y && a.x >= a.z) {
        uv = d.yz / a.x;
        face = select(1.0, 0.0, d.x > 0.0);
    } else if (a.y >= a.z) {
        uv = d.xz / a.y;
        face = select(3.0, 2.0, d.y > 0.0);
    } else {
        uv = d.xy / a.z;
        face = select(5.0, 4.0, d.z > 0.0);
    }
    return vec3<f32>(atan(uv) * (4.0 / PI), face);
}

// Inverse of `cube_face`.
fn cube_dir(uv: vec2<f32>, face: f32) -> vec3<f32> {
    let t = tan(uv * (PI / 4.0));
    let f = u32(face + 0.5);
    let s = select(-1.0, 1.0, (f & 1u) == 0u);
    var d: vec3<f32>;
    if (f < 2u) {
        d = vec3<f32>(s, t.x, t.y);
    } else if (f < 4u) {
        d = vec3<f32>(t.x, s, t.y);
    } else {
        d = vec3<f32>(t.x, t.y, s);
    }
    return normalize(d);
}

// Black-body-ish tint: 0 = cool red dwarf, 0.5 = sun-like, 1 = hot blue giant.
fn star_tint(t: f32) -> vec3<f32> {
    let red = vec3<f32>(1.0, 0.55, 0.32);
    let white = vec3<f32>(1.0, 0.93, 0.84);
    let blue = vec3<f32>(0.62, 0.75, 1.0);
    return mix(mix(red, white, smoothstep(0.0, 0.45, t)), blue, smoothstep(0.62, 1.0, t));
}

// Where the galaxy is: 1 in the middle of the band, falling off above and below it.
fn band_weight(d: vec3<f32>) -> f32 {
    let b = dot(d, sky.band.xyz);
    let core = dot(d, sky.core.xyz) * 0.5 + 0.5;
    let width = 0.08 + 0.1 * core * core;
    return exp(-b * b / (2.0 * width * width));
}

// One layer of stars: at most one per cell of an n x n grid on each cube face, kept in the middle
// half of its cell so no neighbour cell needs checking. `px`: pixel size (radians).
fn star_layer(d: vec3<f32>, px: f32, n: f32, density: f32, layer: u32, flux_lo: f32, flux_hi: f32, time: f32) -> vec3<f32> {
    let c = cube_face(d);
    let cell = floor((c.xy * 0.5 + 0.5) * n);
    let ci = vec2<u32>(max(cell, vec2<f32>(0.0)));
    let face = u32(c.z + 0.5);
    let seed = u32(sky.misc.x);
    let h = hash3(ci.x + layer * 7919u, ci.y + seed, face * 131u + layer * 17u);
    // More stars along the galaxy.
    let local_density = density * (0.45 + 1.1 * band_weight(d));
    if (h.x > local_density) {
        return vec3<f32>(0.0);
    }
    let sp = (cell + 0.25 + 0.5 * h.yz) / n * 2.0 - 1.0;
    let r = length(d - cube_dir(sp, c.z));
    let sigma = px * 0.7;
    let fall = exp(-r * r / (2.0 * sigma * sigma));
    if (fall < 1e-3) {
        return vec3<f32>(0.0);
    }
    let h2 = hash3(ci.y * 3u + layer, ci.x + 91u * face, seed + 7u * layer + 1u);
    // Many faint stars, few bright ones.
    let flux = mix(flux_lo, flux_hi, pow(h2.x, 5.0));
    let twinkle = 1.0 + sky.misc.w * 0.3 * sin(time * (1.5 + 3.5 * h2.z) + h2.z * 61.0) * smoothstep(0.2, 0.9, h2.x);
    return star_tint(h2.y) * flux * fall * twinkle;
}

// A few faint, tilted spiral smudges far beyond the galaxy.
fn distant_galaxies(d: vec3<f32>) -> vec3<f32> {
    let n = 5.0;
    let c = cube_face(d);
    let cell = floor((c.xy * 0.5 + 0.5) * n);
    let ci = vec2<u32>(max(cell, vec2<f32>(0.0)));
    let h = hash3(ci.x + 401u, ci.y + 977u, u32(c.z + 0.5) + u32(sky.misc.x) * 3u);
    if (h.x > 0.55) {
        return vec3<f32>(0.0);
    }
    let center = cube_dir((cell + 0.3 + 0.4 * h.yz) / n * 2.0 - 1.0, c.z);
    let rel = d - center * dot(d, center);
    if (dot(rel, rel) > 0.0016) {
        return vec3<f32>(0.0);
    }
    // Tangent frame, turned and squashed by the hash.
    let t0 = normalize(cross(center, select(vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(1.0, 0.0, 0.0), abs(center.y) > 0.9)));
    let t1 = cross(center, t0);
    let h2 = hash3(ci.y + 13u, ci.x + 29u, u32(c.z + 0.5) + 5u);
    let ang = h2.x * PI;
    let size = 0.006 + 0.01 * h2.y;
    let x = (dot(rel, t0) * cos(ang) + dot(rel, t1) * sin(ang)) / size;
    let y = (-dot(rel, t0) * sin(ang) + dot(rel, t1) * cos(ang)) / (size * (0.25 + 0.5 * h2.z));
    let r = sqrt(x * x + y * y);
    let arms = 0.6 + 0.4 * sin(atan2(y, x) * 2.0 - r * 7.0);
    let glow = exp(-r * 3.0) * arms + exp(-r * r * 40.0) * 1.5;
    return mix(vec3<f32>(0.75, 0.8, 1.0), vec3<f32>(1.0, 0.85, 0.65), exp(-r * 4.0)) * glow;
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let d = normalize(in.world_position.xyz - view.world_position);
    let time = globals.time;
    // Angular size of a pixel (centre of the screen).
    let px = 2.0 / (view.clip_from_view[1][1] * max(view.viewport.w, 1.0));

    // Background, Milky Way and nebulae (baked), distant galaxies.
    var col = textureSampleLevel(baked, baked_sampler, d, 0.0).rgb;
    col += distant_galaxies(d) * 0.05 * sky.core.w;

    let sb = sky.misc.z;
    col += star_layer(d, px, 320.0, 0.30, 0u, 0.015, 0.12, time) * sb;
    col += star_layer(d, px, 140.0, 0.38, 1u, 0.08, 0.9, time) * sb;
    col += star_layer(d, px, 48.0, 0.42, 2u, 0.5, 30.0, time) * sb;
    return vec4<f32>(col, 1.0);
}
