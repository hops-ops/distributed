// WGSL port of the AMD FidelityFX Denoiser — shadows (FidelityFX SDK v1.1.4):
//   sdk/include/FidelityFX/gpu/denoiser/ffx_denoiser_shadows_prepare.h
//   sdk/include/FidelityFX/gpu/denoiser/ffx_denoiser_shadows_tileclassification.h
//   sdk/include/FidelityFX/gpu/denoiser/ffx_denoiser_shadows_filter.h
//   sdk/include/FidelityFX/gpu/denoiser/ffx_denoiser_shadows_util.h
//   sdk/include/FidelityFX/gpu/denoiser/ffx_denoiser_shadows_callbacks_glsl.h
//   sdk/src/backends/vk/shaders/denoiser/ffx_denoiser_*shadow*_pass.glsl
//
// This file is part of the FidelityFX SDK.
//
// Copyright (C) 2024 Advanced Micro Devices, Inc.
//
// Permission is hereby granted, free of charge, to any person obtaining a copy
// of this software and associated documentation files(the "Software"), to deal
// in the Software without restriction, including without limitation the rights
// to use, copy, modify, merge, publish, distribute, sublicense, and /or sell
// copies of the Software, and to permit persons to whom the Software is
// furnished to do so, subject to the following conditions :
//
// The above copyright notice and this permission notice shall be included in
// all copies or substantial portions of the Software.
//
// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
// IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
// FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
// AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
// LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
// OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN
// THE SOFTWARE.
//
// Port notes (deviations from the HLSL/GLSL source, all behavior-preserving
// unless stated):
// - Wave intrinsics: ffxWaveOr (prepare) -> workgroup atomicOr; ffxWaveAllTrue
//   (tile classification) -> the source's own LDS fallback path, made uniform
//   with workgroupUniformLoad; ffxQuadReadX/Y (closest velocity) -> workgroup
//   memory exchange with the x^1 / y^1 neighbor (ffxRemapForWaveReduction only
//   exists to make quads out of wave lanes, so lanes map 1:1 to the 8x8 tile).
// - FFX_HALF: the source's filter only has an fp16 path (the fp32 path is a
//   stub). Here everything is fp32 (no shader-f16 requirement); LDS holds
//   f32 instead of packed half2.
// - Prepare: the source packs a per-8x4-tile *ray hit* bitmask written by the
//   ray tracer. Our input is per-pixel visibility, so prepare thresholds it
//   (visibility >= threshold -> lit bit) and also copies depth into an r32float
//   ping-pong pair (replacing the host-side "copy depth -> previous depth" job,
//   and letting every later pass read a plain float texture whatever the
//   caller's depth format).
// - Uniformity: tile metadata is broadcast through workgroupUniformLoad so the
//   filter's LDS barrier stays in uniform control flow.


struct Params {
  projInv: mat4x4f,
  reproj: mat4x4f,
  viewProjInv: mat4x4f,
  eye: vec3f,
  firstFrame: i32,
  dims: vec2i,
  invDims: vec2f,
  mvScale: vec2f,
  normUnpack: vec2f,
  depthSigma: f32,
  invertedDepth: u32,
  visThreshold: f32,
  _pad: f32,
  prevProjInv: mat4x4f,
};
@group(0) @binding(0) var<uniform> P: Params;

fn tileCountX() -> u32 { return (u32(P.dims.x) + 7u) / 8u; }
fn roundedDivide(v: u32, d: u32) -> u32 { return (v + d - 1u) / d; }
fn tileIndexFromPixel(p: vec2u) -> vec2u { return vec2u(p.x / 8u, p.y / 4u); }
fn linearTileIndex(t: vec2u) -> u32 { return t.y * tileCountX() + t.x; }
fn bitMaskFromPixel(p: vec2u) -> u32 { return 1u << ((p.y % 4u) * 8u + (p.x % 8u)); }

const TILE_META_DATA_CLEAR_MASK: u32 = 1u;
const TILE_META_DATA_LIGHT_MASK: u32 = 2u;

// Port addition: sky / unwritten normals (0,0,0) must not become NaN filter weights.
fn safeNormalize(n: vec3f) -> vec3f {
  let l2 = dot(n, n);
  return select(vec3f(0.0, 0.0, 1.0), n * inverseSqrt(l2), l2 > 1e-12);
}

fn linearDepth(did: vec2f, depth: f32) -> f32 {
  let uv = (did + 0.5) * P.invDims;
  let ndc = 2.0 * vec2f(uv.x, 1.0 - uv.y) - 1.0;
  let projected = P.projInv * vec4f(ndc, depth, 1.0);
  return abs(projected.z / projected.w);
}

fn linearDepthPrev(did: vec2f, depth: f32) -> f32 {
  let uv = (did + 0.5) * P.invDims;
  let ndc = 2.0 * vec2f(uv.x, 1.0 - uv.y) - 1.0;
  let projected = P.prevProjInv * vec4f(ndc, depth, 1.0);
  return abs(projected.z / projected.w);
}

@group(0) @binding(1) var t_depth: texture_2d<f32>;
@group(0) @binding(2) var t_velocity: texture_2d<f32>;
@group(0) @binding(3) var t_normal: texture_2d<f32>;
@group(0) @binding(4) var t_history: texture_2d<f32>;
@group(0) @binding(5) var t_prev_depth: texture_2d<f32>;
@group(0) @binding(6) var t_prev_moments: texture_2d<f32>;
@group(0) @binding(7) var s_linear: sampler;
@group(0) @binding(8) var<storage, read_write> tile_metadata: array<u32>;
@group(0) @binding(9) var o_reprojection: texture_storage_2d<rgba16float, write>;
@group(0) @binding(10) var o_moments: texture_storage_2d<rgba16float, write>;
@group(0) @binding(11) var<storage, read> shadow_mask: array<u32>;

const KW = array<f32, 9>(0.110829288, 0.106799584, 0.0955684671, 0.0794126550, 0.0612766269, 0.0439066218, 0.0292142831, 0.0180505518, 0.0103565659);
const KERNEL_RADIUS: i32 = 8;

var<workgroup> wg_false_count: atomic<u32>;
var<workgroup> wg_false_uniform: u32;
var<workgroup> wg_neighborhood: array<array<f32, 24>, 8>;
var<workgroup> wg_quad_depth: array<f32, 64>;
var<workgroup> wg_quad_velocity: array<vec2f, 64>;

fn loadDepth(p: vec2i) -> f32 { return textureLoad(t_depth, p, 0).r; }
fn isShadowReceiver(p: vec2i) -> bool { let d = loadDepth(p); return d > 0.0 && d < 1.0; }
fn loadNormals(p: vec2i) -> vec3f {
  let n = textureLoad(t_normal, p, 0).xyz * P.normUnpack.x + P.normUnpack.y;
  return safeNormalize(n);
}
fn loadVelocity(p: vec2i) -> vec2f { return textureLoad(t_velocity, p, 0).xy * P.mvScale; }
fn loadRaytracedShadowMask(i: u32) -> u32 { return shadow_mask[i]; }

// FFX_DNSR_Shadows_ThreadGroupAllTrue, LDS path (wave size != 64 on most WebGPU targets).
fn threadGroupAllTrue(val: bool, li: u32) -> bool {
  workgroupBarrier();
  if (li == 0u) { atomicStore(&wg_false_count, 0u); }
  workgroupBarrier();
  if (!val) { atomicStore(&wg_false_count, 1u); }
  workgroupBarrier();
  // atomicLoad is not a uniform value. Broadcast through one writer so the
  // later workgroup barriers stay in uniform control flow.
  if (li == 0u) { wg_false_uniform = atomicLoad(&wg_false_count); }
  return workgroupUniformLoad(&wg_false_uniform) == 0u;
}

// returns (all_in_light, all_in_shadow)
fn searchSpatialRegion(gid: vec2u) -> vec2<bool> {
  let base_tile = vec2i(tileIndexFromPixel(gid * 8u));
  let tmax = vec2i(i32(roundedDivide(u32(P.dims.x), 8u)), i32(roundedDivide(u32(P.dims.y), 4u))) - 1;
  var or_mask = 0u;
  var and_mask = 0xFFFFFFFFu;
  for (var j = -2; j <= 3; j++) {
    for (var i = -1; i <= 1; i++) {
      let ti = clamp(base_tile + vec2i(i, j), vec2i(0), tmax);
      let m = loadRaytracedShadowMask(linearTileIndex(vec2u(ti)));
      or_mask |= m;
      and_mask &= m;
    }
  }
  return vec2<bool>(and_mask == 0xFFFFFFFFu, or_mask == 0u);
}

fn isDisoccluded(did: vec2i, depth: f32, velocity: vec2f) -> bool {
  let dims = P.dims;
  let uv = (vec2f(did) + 0.5) * P.invDims;
  let ndc = (2.0 * uv - 1.0) * vec2f(1.0, -1.0);
  let previous_uv = uv + velocity;
  var disoccluded = true;
  if (all(previous_uv > vec2f(0.0)) && all(previous_uv < vec2f(1.0))) {
    let normal = loadNormals(did);
    var clip = P.reproj * vec4f(ndc, depth, 1.0);
    clip.z /= clip.w;
    let homogeneous = P.viewProjInv * vec4f(ndc, depth, 1.0);
    let world_position = homogeneous.xyz / homogeneous.w;
    let view_direction = normalize(P.eye - world_position);
    var z_alignment = 1.0 - dot(view_direction, normal);
    z_alignment = pow(max(z_alignment, 0.0), 8.0);
    let linear_depth = linearDepthPrev(vec2f(did), clip.z);
    let idx = vec2i(previous_uv * vec2f(dims));
    let previous_depth = linearDepthPrev(vec2f(idx), textureLoad(t_prev_depth, idx, 0).r);
    let depth_difference = abs(previous_depth - linear_depth) / linear_depth;
    let depth_tolerance = mix(1e-2, 1e-1, z_alignment);
    disoccluded = depth_difference >= depth_tolerance;
  }
  return disoccluded;
}

fn closer(a: f32, b: f32) -> bool {
  if (P.invertedDepth != 0u) { return a > b; }
  return a < b;
}

// FFX_DNSR_Shadows_GetClosestVelocity: 2x2 min-depth velocity via QuadReadX/Y.
fn closestVelocity(did: vec2i, depth: f32, gtid: vec2u, li: u32) -> vec2f {
  var cv = loadVelocity(did);
  var cd = depth;
  wg_quad_depth[li] = cd;
  wg_quad_velocity[li] = cv;
  workgroupBarrier();
  let nx = gtid.y * 8u + (gtid.x ^ 1u);
  var nd = wg_quad_depth[nx];
  var nv = wg_quad_velocity[nx];
  if (closer(nd, cd)) { cd = nd; cv = nv; }
  workgroupBarrier();
  wg_quad_depth[li] = cd;
  wg_quad_velocity[li] = cv;
  workgroupBarrier();
  let ny = (gtid.y ^ 1u) * 8u + gtid.x;
  nd = wg_quad_depth[ny];
  nv = wg_quad_velocity[ny];
  if (closer(nd, cd)) { cd = nd; cv = nv; }
  return cv;
}

// The horizontal part of a 17x17 local neighborhood kern
fn horizontalNeighborhood(did: vec2i) -> f32 {
  if (did.y < 0 || did.y >= P.dims.y) { return 0.0; }
  let tile_index = vec2u(u32(did.x) / 8u, u32(did.y) / 4u);
  let lti = linearTileIndex(tile_index);
  let first = tile_index.x == 0u;
  let last = tile_index.x == (roundedDivide(u32(P.dims.x), 8u) - 1u);
  var left_tile = 0u;
  if (!first) { left_tile = loadRaytracedShadowMask(lti - 1u); }
  let center_tile = loadRaytracedShadowMask(lti);
  var right_tile = 0u;
  if (!last) { right_tile = loadRaytracedShadowMask(lti + 1u); }
  let row_base = (u32(did.y) % 4u) * 8u;
  let left = (left_tile >> row_base) & 0xFFu;
  let center = (center_tile >> row_base) & 0xFFu;
  let right = (right_tile >> row_base) & 0xFFu;
  var nb = left | (center << 8u) | (right << 16u);
  nb = nb >> (u32(did.x) % 8u);
  var moment = 0.0;
  for (var i = 0u; i < 8u; i++) {
    if (((1u << i) & nb) != 0u) { moment += KW[8u - i]; }
  }
  if (((1u << 8u) & nb) != 0u) { moment += KW[0]; }
  for (var i = 1u; i <= 8u; i++) {
    if (((1u << (8u + i)) & nb) != 0u) { moment += KW[i]; }
  }
  return moment;
}

fn computeLocalNeighborhood(did: vec2i, gtid: vec2u) -> f32 {
  var acc = 0.0;
  let upper = horizontalNeighborhood(vec2i(did.x, did.y - 8));
  let center = horizontalNeighborhood(did);
  let lower = horizontalNeighborhood(vec2i(did.x, did.y + 8));
  wg_neighborhood[gtid.x][gtid.y] = upper;
  wg_neighborhood[gtid.x][gtid.y + 8u] = center;
  wg_neighborhood[gtid.x][gtid.y + 16u] = lower;
  workgroupBarrier();
  acc += center * KW[0];
  acc += upper * KW[KERNEL_RADIUS];
  acc += lower * KW[KERNEL_RADIUS];
  for (var i = 1; i < KERNEL_RADIUS; i++) {
    let u = wg_neighborhood[gtid.x][u32(8 + i32(gtid.y) - i)];
    let l = wg_neighborhood[gtid.x][u32(8 + i32(gtid.y) + i)];
    acc += (u + l) * KW[i];
  }
  return acc;
}

fn writeTileMetaData(gid: vec2u, gtid: vec2u, is_cleared: bool, all_in_light: bool) {
  if (all(gtid == vec2u(0u))) {
    let light_mask = select(0u, TILE_META_DATA_LIGHT_MASK, all_in_light);
    let clear_mask = select(0u, TILE_META_DATA_CLEAR_MASK, is_cleared);
    tile_metadata[gid.y * tileCountX() + gid.x] = light_mask | clear_mask;
  }
}

fn clearTargets(did: vec2u, gtid: vec2u, gid: vec2u, shadow_value: f32, is_receiver: bool, all_in_light: bool, inb: bool) {
  writeTileMetaData(gid, gtid, true, all_in_light);
  if (inb) {
    textureStore(o_reprojection, did, rn16_4(vec4f(shadow_value, 0.0, 0.0, 0.0))); // mean, variance
    let temporal_sample_count = select(0.0, 1.0, is_receiver);
    textureStore(o_moments, did, rn16_4(vec4f(shadow_value, 0.0, temporal_sample_count, 0.0)));
  }
}

@compute @workgroup_size(8, 8)
fn main(@builtin(local_invocation_id) lid: vec3u, @builtin(workgroup_id) gid3: vec3u,
        @builtin(local_invocation_index) li: u32) {
  let gtid = lid.xy;
  let gid = gid3.xy;
  let did = gid * 8u + gtid;
  let inb = all(did < vec2u(P.dims));
  let pdid = vec2i(min(did, vec2u(P.dims) - 1u));

  let is_receiver = inb && isShadowReceiver(pdid);
  let skip_sky = threadGroupAllTrue(!is_receiver, li);
  if (skip_sky) {
    clearTargets(did, gtid, gid, 0.0, is_receiver, false, inb);
    return;
  }

  let region = searchSpatialRegion(gid);
  let all_in_light = region.x;
  let all_in_shadow = region.y;
  let shadow_value = select(0.0, 1.0, all_in_light);
  let can_skip = all_in_light || all_in_shadow;
  let skip_tile = threadGroupAllTrue(can_skip, li);
  if (skip_tile) {
    clearTargets(did, gtid, gid, shadow_value, is_receiver, all_in_light, inb);
    return;
  }

  writeTileMetaData(gid, gtid, false, false);

  let depth = loadDepth(pdid);
  let velocity = closestVelocity(pdid, depth, gtid, li);
  let local_neighborhood = computeLocalNeighborhood(vec2i(did), gtid);

  let uv = (vec2f(did) + 0.5) * P.invDims;
  let history_uv = uv + velocity;
  let history_pos = vec2i(history_uv * vec2f(P.dims));

  let shadow_tile = loadRaytracedShadowMask(linearTileIndex(tileIndexFromPixel(did)));

  var moments_current = vec3f(0.0);
  var variance = 0.0;
  var shadow_clamped = 0.0;
  if (is_receiver) {
    let hit_light = (shadow_tile & bitMaskFromPixel(did)) != 0u;
    let shadow_current = select(0.0, 1.0, hit_light);
    {
      let disoccluded = isDisoccluded(pdid, depth, velocity);
      let prev_load = textureLoad(t_prev_moments, clamp(history_pos, vec2i(0), P.dims - 1), 0).xyz;
      let previous_moments = select(prev_load, vec3f(0.0), disoccluded);
      let old_m = previous_moments.x;
      let old_s = previous_moments.y;
      let sample_count = previous_moments.z + 1.0;
      let new_m = old_m + (shadow_current - old_m) / sample_count;
      let new_s = old_s + (shadow_current - old_m) * (shadow_current - new_m);
      variance = select(1.0, new_s / (sample_count - 1.0), sample_count > 1.0);
      moments_current = vec3f(new_m, new_s, sample_count);
    }
    {
      let mean = local_neighborhood;
      let spatial_variance = max(local_neighborhood - mean * mean, 0.0);
      let std_deviation = sqrt(spatial_variance);
      let nmin = mean - 0.5 * std_deviation;
      let nmax = mean + 0.5 * std_deviation;
      var shadow_previous = shadow_current;
      if (P.firstFrame == 0) {
        shadow_previous = textureSampleLevel(t_history, s_linear, history_uv, 0.0).x;
      }
      shadow_clamped = clamp(shadow_previous, nmin, nmax);
      let sigma = 20.0;
      let temporal_discontinuity = (shadow_previous - mean) / max(0.5 * std_deviation, 0.001);
      let sample_counter_damper = exp(-temporal_discontinuity * temporal_discontinuity / sigma);
      moments_current.z *= sample_counter_damper;
      if (moments_current.z < 16.0) {
        let variance_boost = max(16.0 - moments_current.z, 1.0);
        variance = max(variance, spatial_variance);
        variance *= variance_boost;
      }
    }
    let history_weight = sqrt(max(8.0 - moments_current.z, 0.0) / 8.0);
    shadow_clamped = mix(shadow_clamped, shadow_current, mix(0.05, 1.0, history_weight));
  }

  if (inb) {
    textureStore(o_reprojection, did, rn16_4(vec4f(shadow_clamped, variance, 0.0, 0.0)));
    textureStore(o_moments, did, rn16_4(vec4f(moments_current, 0.0)));
  }
}

fn rn16f(x: f32) -> f32 {
  let b = bitcast<u32>(x);
  let s = b & 0x80000000u;
  let a = b & 0x7fffffffu;
  if (a >= 0x7f800000u) { return x; }
  if (a >= 0x38800000u) {
    let r = (a + 0xfffu + ((a >> 13u) & 1u)) & 0xffffe000u;
    if (r >= 0x47800000u) { return bitcast<f32>(s | 0x7f800000u); }
    return bitcast<f32>(s | r);
  }
  let e = a >> 23u;
  if (e < 102u) { return bitcast<f32>(s); }
  let m = (a & 0x7fffffu) | 0x800000u;
  let sh = 126u - e;
  let hw = 1u << (sh - 1u);
  let lo = m & ((hw << 1u) - 1u);
  var q = m >> sh;
  if (lo > hw || (lo == hw && (q & 1u) == 1u)) { q = q + 1u; }
  return bitcast<f32>(s | bitcast<u32>(ldexp(f32(q), -24)));
}
fn rn16_4(v: vec4f) -> vec4f {
  let c = clamp(v, vec4f(-65504.0), vec4f(65504.0));
  return vec4f(rn16f(c.x), rn16f(c.y), rn16f(c.z), rn16f(c.w));
}
