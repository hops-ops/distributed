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
@group(0) @binding(2) var t_normal: texture_2d<f32>;
@group(0) @binding(3) var t_input: texture_2d<f32>;
@group(0) @binding(4) var<storage, read> tile_metadata: array<u32>;
@group(0) @binding(5) var o_output: texture_storage_2d<rgba16float, write>;

const PASS_INDEX: u32 = 2u;
const STEP_SIZE: i32 = 4;

var<workgroup> wg_input: array<array<vec2f, 16>, 16>;
var<workgroup> wg_depth: array<array<f32, 16>, 16>;
var<workgroup> wg_normals: array<array<vec3f, 16>, 16>;
var<workgroup> wg_meta: u32;

fn loadNormals(p: vec2i) -> vec3f {
  let n = textureLoad(t_normal, p, 0).xyz * P.normUnpack.x + P.normUnpack.y;
  return safeNormalize(n);
}

fn loadWithOffset(did: vec2i, offset: vec2i, gtid: vec2i) {
  let p = clamp(did + offset, vec2i(0), P.dims - 1);
  let idx = gtid + offset;
  wg_normals[idx.y][idx.x] = loadNormals(p);
  wg_input[idx.y][idx.x] = textureLoad(t_input, p, 0).xy;
  wg_depth[idx.y][idx.x] = textureLoad(t_depth, p, 0).r;
}

fn initializeGroupSharedMemory(did_in: vec2i, gtid: vec2i) {
  let did = did_in - 4;
  loadWithOffset(did, vec2i(0, 0), gtid); // X
  loadWithOffset(did, vec2i(8, 0), gtid); // A
  loadWithOffset(did, vec2i(0, 8), gtid); // B
  loadWithOffset(did, vec2i(8, 8), gtid); // C
}

fn shadowSimilarity(x1: f32, x2: f32, sigma: f32) -> f32 { return exp(-abs(x1 - x2) / sigma); }
fn depthSimilarity(x1: f32, x2: f32, sigma: f32) -> f32 { return exp(-abs(x1 - x2) / sigma); }
fn normalSimilarity(x1: vec3f, x2: vec3f) -> f32 { return pow(saturate(dot(x1, x2)), 32.0); }

fn filteredVariance(pos: vec2i) -> f32 {
  let kern = array<array<f32, 2>, 2>(array<f32, 2>(1.0 / 4.0, 1.0 / 8.0), array<f32, 2>(1.0 / 8.0, 1.0 / 16.0));
  var variance = 0.0;
  for (var y = -1; y <= 1; y++) {
    for (var x = -1; x <= 1; x++) {
      let w = kern[abs(x)][abs(y)];
      let q = pos + vec2i(x, y);
      variance += w * wg_input[q.y][q.x].y;
    }
  }
  return variance;
}

// returns (weight_sum, shadow_sum.x, shadow_sum.y)
fn denoiseFromGroupSharedMemory(did: vec2i, gtid: vec2i, depth: f32) -> vec3f {
  let shadow_center = wg_input[gtid.y][gtid.x];
  let normal_center = wg_normals[gtid.y][gtid.x];
  var weight_sum = 1.0;
  var shadow_sum = shadow_center;
  let variance = filteredVariance(gtid);
  let std_deviation = sqrt(max(variance + 1e-9, 0.0));
  let depth_center = linearDepth(vec2f(did), depth);
  let kern = array<f32, 3>(1.0, 2.0 / 3.0, 1.0 / 6.0);
  for (var y = -1; y <= 1; y++) {
    for (var x = -1; x <= 1; x++) {
      let stp = vec2i(x, y) * STEP_SIZE;
      let gi = gtid + stp;
      let di = did + stp;
      var depth_neigh = wg_depth[gi.y][gi.x];
      let normal_neigh = wg_normals[gi.y][gi.x];
      let shadow_neigh = wg_input[gi.y][gi.x];
      let sky = (x == 0 && y == 0) || depth_neigh >= 1.0 || depth_neigh <= 0.0;
      depth_neigh = linearDepth(vec2f(di), depth_neigh);
      var w = kern[abs(x)] * kern[abs(y)];
      w *= shadowSimilarity(shadow_center.x, shadow_neigh.x, std_deviation);
      w *= depthSimilarity(depth_center, depth_neigh, P.depthSigma);
      w *= normalSimilarity(normal_center, normal_neigh);
      w *= select(1.0, 0.0, sky);
      shadow_sum += vec2f(w, w * w) * shadow_neigh;
      weight_sum += w;
    }
  }
  return vec3f(weight_sum, shadow_sum);
}

@compute @workgroup_size(8, 8)
fn main(@builtin(local_invocation_id) lid: vec3u, @builtin(workgroup_id) gid3: vec3u,
        @builtin(global_invocation_id) gdid: vec3u, @builtin(local_invocation_index) li: u32) {
  let gid = gid3.xy;
  let did = vec2i(gdid.xy);
  let gtid = vec2i(lid.xy);
  let inb = all(did < P.dims);
  if (li == 0u) { wg_meta = tile_metadata[gid.y * tileCountX() + gid.x]; }
  let md = workgroupUniformLoad(&wg_meta);
  let is_cleared = (md & TILE_META_DATA_CLEAR_MASK) != 0u;
  let all_in_light = (md & TILE_META_DATA_LIGHT_MASK) != 0u;

  var do_write = false;
  var results = vec2f(0.0);
  if (is_cleared) {
    if (PASS_INDEX != 1u) {
      // All-sky tiles are cleared without the light bit. Those pixels are
      // non-receivers and must stay lit. Receivers keep the cleared value.
      let pd = clamp(did, vec2i(0), P.dims - 1);
      let depth = textureLoad(t_depth, pd, 0).r;
      let is_receiver = depth > 0.0 && depth < 1.0;
      results.x = select(1.0, select(0.0, 1.0, all_in_light), is_receiver);
      do_write = true;
    }
  } else {
    // FFX_DNSR_Shadows_ApplyFilterWithPrecache
    var weight_sum = 1.0;
    var shadow_sum = vec2f(0.0);
    initializeGroupSharedMemory(did, gtid);
    workgroupBarrier();
    let pd = clamp(did, vec2i(0), P.dims - 1);
    let depth = textureLoad(t_depth, pd, 0).r;
    let needs_denoiser = inb && depth > 0.0 && depth < 1.0;
    if (needs_denoiser) {
      let r = denoiseFromGroupSharedMemory(did, gtid + 4, depth);
      weight_sum = r.x;
      shadow_sum = r.yz;
      results = vec2f(shadow_sum.x / weight_sum, shadow_sum.y / (weight_sum * weight_sum));
      do_write = true;
    } else if (inb) {
      // Sky and other non-receivers stay lit. The host clears the target to 1.
      results = vec2f(1.0, 0.0);
      do_write = true;
    }
  }

  if (do_write && inb) {
    // Recover some of the contrast lost during denoising
    let shadow_remap = max(1.2 - results.y, 1.0);
    let mean = select(results.x, pow(abs(results.x), shadow_remap), results.x < 0.999);
    textureStore(o_output, did, rn16_4(vec4f(mean, 0.0, 0.0, 1.0)));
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
