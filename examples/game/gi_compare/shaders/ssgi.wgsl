// Screen-space GI matching the three-rs-wasm gallery SSGINode settings:
// two slices, eight steps, depth + view normals + lit colour. The gallery
// demo writes those buffers from a custom MRT; this pass reads a beauty
// target and a normal prepass from the library renderer instead.

struct Camera {
    inv_proj: mat4x4<f32>,
    proj: mat4x4<f32>,
    view: mat4x4<f32>,
    texel: vec2<f32>,
    near: f32,
    far: f32,
    frame: u32,
    radius: f32,
    intensity: f32,
    _pad: vec2<f32>,
}

@group(0) @binding(0) var<uniform> camera: Camera;
@group(0) @binding(1) var depth_tex: texture_depth_2d;
@group(0) @binding(2) var normal_tex: texture_2d<f32>;
@group(0) @binding(3) var color_tex: texture_2d<f32>;
@group(0) @binding(4) var history_tex: texture_2d<f32>;
@group(0) @binding(5) var linear_samp: sampler;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> VsOut {
    var out: VsOut;
    let x = f32((i << 1u) & 2u);
    let y = f32(i & 2u);
    out.uv = vec2<f32>(x, y);
    out.pos = vec4<f32>(x * 2.0 - 1.0, 1.0 - y * 2.0, 0.0, 1.0);
    return out;
}

fn load_depth(uv: vec2<f32>) -> f32 {
    let dims = vec2<f32>(textureDimensions(depth_tex));
    let px = vec2<i32>(clamp(uv, vec2<f32>(0.0), vec2<f32>(0.999)) * dims);
    return textureLoad(depth_tex, px, 0);
}

fn view_pos(uv: vec2<f32>, depth: f32) -> vec3<f32> {
    // three-rs-wasm stores WebGPU 0..1 depth; its projection is the Three.js
    // OpenGL matrix, so lift depth into clip z before the inverse.
    let clip = vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, depth * 2.0 - 1.0, 1.0);
    let view = camera.inv_proj * clip;
    return view.xyz / view.w;
}

fn hash(p: vec2<f32>) -> f32 {
    return fract(sin(dot(p, vec2<f32>(127.1, 311.7))) * 43758.5453);
}

@fragment
fn fs_ssgi(in: VsOut) -> @location(0) vec4<f32> {
    let uv = in.uv;
    let depth = load_depth(uv);
    if depth >= 0.9999 {
        return vec4<f32>(0.0, 0.0, 0.0, 1.0);
    }
    let origin = view_pos(uv, depth);
    let n_sample = textureSampleLevel(normal_tex, linear_samp, uv, 0.0).xyz;
    let normal = normalize(n_sample * 2.0 - 1.0);
    let noise = hash(uv * vec2<f32>(f32(camera.frame % 64u) + 1.0, 19.7));
    var gi = vec3<f32>(0.0);
    var ao = 0.0;
    var weight = 0.0;
    let slices = 2;
    let steps = 8;
    for (var slice = 0; slice < slices; slice++) {
        let angle = (f32(slice) + noise) * 3.14159265 / f32(slices);
        let dir = vec2<f32>(cos(angle), sin(angle));
        for (var step = 1; step <= steps; step++) {
            let t = (f32(step) - noise) / f32(steps);
            let offset = dir * t * camera.radius * camera.texel * 48.0;
            for (var side = 0; side < 2; side++) {
                let suv = uv + select(offset, -offset, side == 1);
                if any(suv < vec2<f32>(0.0)) || any(suv > vec2<f32>(1.0)) {
                    continue;
                }
                let sd = load_depth(suv);
                if sd >= 0.9999 {
                    continue;
                }
                let sample_pos = view_pos(suv, sd);
                let delta = sample_pos - origin;
                let dist = length(delta);
                if dist < 0.02 || dist > 2.4 {
                    continue;
                }
                let dir_n = delta / dist;
                let ndot = max(dot(normal, dir_n), 0.0);
                if ndot <= 0.0 {
                    continue;
                }
                let sample_n = normalize(textureSampleLevel(normal_tex, linear_samp, suv, 0.0).xyz * 2.0 - 1.0);
                let facing = max(dot(sample_n, -dir_n), 0.0);
                let falloff = ndot * facing / (1.0 + dist * dist * 2.0);
                let radiance = textureSampleLevel(color_tex, linear_samp, suv, 0.0).rgb;
                gi += radiance * falloff;
                ao += ndot * (1.0 - smoothstep(0.0, 1.6, dist));
                weight += falloff;
            }
        }
    }
    if weight > 0.0 {
        gi /= weight;
    }
    ao = clamp(1.0 - ao / f32(slices * steps * 2), 0.35, 1.0);
    let current = vec4<f32>(gi * camera.intensity, ao);
    let history = textureSampleLevel(history_tex, linear_samp, uv, 0.0);
    let blend = select(0.12, 1.0, camera.frame < 2u);
    return mix(history, current, blend);
}

@group(0) @binding(0) var<uniform> camera_c: Camera;
@group(0) @binding(1) var beauty_tex: texture_2d<f32>;
@group(0) @binding(2) var gi_tex: texture_2d<f32>;
@group(0) @binding(3) var comp_samp: sampler;

@fragment
fn fs_composite(in: VsOut) -> @location(0) vec4<f32> {
    let beauty = textureSampleLevel(beauty_tex, comp_samp, in.uv, 0.0);
    let gi = textureSampleLevel(gi_tex, comp_samp, in.uv, 0.0);
    let rgb = beauty.rgb * gi.a + gi.rgb * beauty.rgb;
    return vec4<f32>(rgb, 1.0);
}

@group(0) @binding(0) var blit_tex: texture_2d<f32>;
@group(0) @binding(1) var blit_samp: sampler;

@fragment
fn fs_blit(in: VsOut) -> @location(0) vec4<f32> {
    return textureSampleLevel(blit_tex, blit_samp, in.uv, 0.0);
}
