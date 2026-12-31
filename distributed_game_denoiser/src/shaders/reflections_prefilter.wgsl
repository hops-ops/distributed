// WGSL port of the AMD FidelityFX Denoiser — reflections (FidelityFX SDK v1.1.4):
//   sdk/include/FidelityFX/gpu/denoiser/ffx_denoiser_reflections_reproject.h
//   sdk/include/FidelityFX/gpu/denoiser/ffx_denoiser_reflections_prefilter.h
//   sdk/include/FidelityFX/gpu/denoiser/ffx_denoiser_reflections_resolve_temporal.h
//   sdk/include/FidelityFX/gpu/denoiser/ffx_denoiser_reflections_common.h
//   sdk/include/FidelityFX/gpu/denoiser/ffx_denoiser_reflections_config.h
//   sdk/include/FidelityFX/gpu/denoiser/ffx_denoiser_reflections_callbacks_glsl.h
//   sdk/src/backends/vk/shaders/denoiser/ffx_denoiser_*_reflections_pass.glsl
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
// FFX_DNSR_Reflections_ClipAABB is from "Temporal Reprojection Anti-Aliasing"
// (https://github.com/playdeadgames/temporal), Copyright (c) 2015 Playdead, MIT.
//
// Port notes (deviations from the source):
// - The fp32 (non-FFX_HALF) paths are ported; LDS holds f32 instead of packed half.
// - The tile list is optional: the classifier that builds FFX's denoiser tile list
//   belongs to SSSR / hybrid reflections, not the denoiser. Without one, every 8x8
//   tile is dispatched. With one (tiledWgsl), reproject / prefilter / resolve run
//   indirectly over the listed tiles only, as FFX does; the args may be 2-D (tile
//   index = wg.y * nwg.x + wg.x, bounded by the tile count). The prepare pass stays
//   full-screen. The per-pixel roughness gates (IsGlossyReflection /
//   IsMirrorReflection) are unchanged.
// - Ray length comes from a separate hit-distance texture instead of radiance.w;
//   misses (0) map to Params.missDistance (environment ~ at infinity).
// - The host's end-of-frame copy jobs (depth / normal / roughness history) are
//   replaced by a prepare pass writing ping-pong copies (normal.xyz + roughness.w
//   in one rgba16float, depth in r32float).
// - Scalar history (depth, variance, sample count) lives in r32float, which core
//   WebGPU cannot filter; SampleXHistory() use an exact manual bilinear
//   (clamp-to-edge) instead of the hardware linear sampler.
// - OOB texel fetches at the screen border are clamped (FFX relies on robust
//   buffer access returning 0).
// - isnan/isinf are bit tests (WGSL lets compilers assume finite math).
// - Port addition, off by default (P.sampleFlags = 0 runs the source's math unchanged): sample
//   affinity in the prefilter's neighbour weights and the temporal resolve's local statistics.
//   FFX filters one radiance signal with normal / depth / roughness weights only, so a dark
//   ray-traced hit next to a bright screen-space hit on the same surface blends with it.
//   Bits: 1 keeps samples of different hit sources apart (SpecularInputs.hitSource: miss / screen /
//   traced); 2 weights by relative hit distance, exp(-k |t_p - t_q| / (t_p + t_q)); 4 applies them
//   to the resolve's statistics too (else the prefilter only); 8 lets a miss match any source;
//   16 keeps FFX's clip box width in the resolve, centred on the centre's own samples.
// - Port addition, off by default (P.resolveFlags = 0): the temporal resolve's early-out for black
//   radiance (output 0, history dropped) skipped, so a black sample accumulates like any other.
// - Port addition, on by default (P.resolveFlags bits 2 and 4, preserveEnergy; issue #28). FFX suppresses
//   fireflies in two places, and both take light away where rare bright samples are the signal: the 8x8
//   average weights each sample by exp(-0.3 luminance) (bit 2 makes it a plain mean), and the prefilter
//   weights every tap by its radiance distance to that average (bit 4 drops that weight; the normal,
//   depth and variance weights stay).


struct Params {
  invProjection: mat4x4f,
  invView: mat4x4f,
  prevViewProjection: mat4x4f,
  renderSize: vec2u,
  inverseRenderSize: vec2f,
  motionVectorScale: vec2f,
  normalsUnpackMul: f32,
  normalsUnpackAdd: f32,
  isRoughnessPerceptual: u32,
  temporalStabilityFactor: f32,
  roughnessThreshold: f32,
  missDistance: f32,
  tileCountIndex: u32,  // tiled passes: u32 index of the tile count in tile_count
  tileListBase: u32,    // tiled passes: u32 index of the first tile in tile_list
  sampleFlags: u32,    // port addition: sample affinity bits (0 = FFX as is)
  hitDistanceWeight: f32,
  resolveFlags: u32,   // port addition: 1 = black samples keep the history (keepHistoryOnBlack); 2 | 4 = preserveEnergy
  paramsPad0: u32,
  paramsPad1: u32,
  paramsPad2: u32,
  prevInvProjection: mat4x4f,
};
@group(0) @binding(0) var<uniform> P: Params;

const GAUSSIAN_K: f32 = 3.0;
const RADIANCE_WEIGHT_BIAS: f32 = 0.6;
const RADIANCE_WEIGHT_VARIANCE_K: f32 = 0.1;
const AVG_RADIANCE_LUMINANCE_WEIGHT: f32 = 0.3;
const PREFILTER_VARIANCE_WEIGHT: f32 = 4.4;
const REPROJECT_SURFACE_DISCARD_VARIANCE_WEIGHT: f32 = 1.5;
const PREFILTER_VARIANCE_BIAS: f32 = 0.1;
const PREFILTER_NORMAL_SIGMA: f32 = 512.0;
const PREFILTER_DEPTH_SIGMA: f32 = 4.0;
const DISOCCLUSION_NORMAL_WEIGHT: f32 = 1.4;
const DISOCCLUSION_DEPTH_WEIGHT: f32 = 1.0;
const DISOCCLUSION_THRESHOLD: f32 = 0.9;
const REPROJECTION_NORMAL_SIMILARITY_THRESHOLD: f32 = 0.9999;
const LOCAL_NEIGHBORHOOD_RADIUS: i32 = 4;
fn samplesForRoughness(r: f32) -> f32 { return 1.0 - exp(-r * 100.0); }

// Port addition (off when P.sampleFlags == 0): how much sample q may stand in for p, from each
// one's ray length (misses at P.missDistance) and hit source code.
fn sampleAffinity(pt: f32, ps: f32, qt: f32, qs: f32) -> f32 {
  var w = 1.0;
  // bit 3: a miss (code 0) has affinity with any source; only two different hit sources are kept apart
  if ((P.sampleFlags & 1u) != 0u && abs(ps - qs) > 0.5 && ((P.sampleFlags & 8u) == 0u || (ps > 0.5 && qs > 0.5))) { w = 0.0; }
  if ((P.sampleFlags & 2u) != 0u) { w *= exp(-P.hitDistanceWeight * abs(pt - qt) / max(pt + qt, 1.0e-6)); }
  return w;
}
fn rayLengthOrMiss(t: f32) -> f32 { return select(t, P.missDistance, t <= 0.0); }
// Which hit sources a workgroup's 16x16 neighbourhood holds (one bit per code): where it holds one
// (or, with bit 3, one hit source plus misses) and no hit-distance weight is on, every affinity is
// 1 and the shaders take FFX's own path.
fn sourceBit(code: f32) -> u32 { return 1u << min(u32(code), 31u); }
fn groupNeedsAffinity(mask: u32) -> bool {
  if ((P.sampleFlags & 2u) != 0u) { return true; }
  return countOneBits(select(mask, mask & 6u, (P.sampleFlags & 8u) != 0u)) > 1u;
}

fn isGlossyReflection(roughness: f32) -> bool { return roughness < P.roughnessThreshold; }
fn isMirrorReflection(roughness: f32) -> bool { return roughness < 0.0001; }

fn safeNormalize(n: vec3f) -> vec3f {
  let l2 = dot(n, n);
  return select(vec3f(0.0, 0.0, 1.0), n * inverseSqrt(l2), l2 > 1e-12);
}
fn notFinite(v: f32) -> bool { return (bitcast<u32>(v) & 0x7f800000u) == 0x7f800000u; }
fn anyNotFinite3(v: vec3f) -> bool { return notFinite(v.x) || notFinite(v.y) || notFinite(v.z); }

fn clampPx(p: vec2i) -> vec2i { return clamp(p, vec2i(0), vec2i(P.renderSize) - 1); }

fn projectPosition(origin: vec3f, m: mat4x4f) -> vec3f {
  var projected = m * vec4f(origin, 1.0);
  var p = projected.xyz / projected.w;
  p = vec3f(0.5 * p.xy + 0.5, p.z);
  p.y = 1.0 - p.y;
  return p;
}
fn invProjectPosition(coord_in: vec3f, m: mat4x4f) -> vec3f {
  var coord = coord_in;
  coord.y = 1.0 - coord.y;
  coord = vec3f(2.0 * coord.xy - 1.0, coord.z);
  let projected = m * vec4f(coord, 1.0);
  return projected.xyz / projected.w;
}
fn getLinearDepth(uv: vec2f, depth: f32) -> f32 {
  return abs(invProjectPosition(vec3f(uv, depth), P.invProjection).z);
}
fn getHistoryLinearDepth(uv: vec2f, depth: f32) -> f32 {
  return abs(invProjectPosition(vec3f(uv, depth), P.prevInvProjection).z);
}
fn screenSpaceToViewSpace(c: vec3f) -> vec3f { return invProjectPosition(c, P.invProjection); }
fn worldSpaceToScreenSpacePrevious(p: vec3f) -> vec3f { return projectPosition(p, P.prevViewProjection); }
fn viewSpaceToWorldSpace(v: vec4f) -> vec3f { return (P.invView * v).xyz; }

fn roundUp8(v: vec2u) -> vec2u {
  let rd = v & vec2u(~7u);
  return select(rd + 8u, v, rd == v);
}

fn luminance(c: vec3f) -> f32 { return max(dot(c, vec3f(0.299, 0.587, 0.114)), 0.001); }
fn computeTemporalVariance(history_radiance: vec3f, radiance: vec3f) -> f32 {
  let hl = luminance(history_radiance);
  let l = luminance(radiance);
  let diff = abs(hl - l) / max(max(hl, l), 0.5);
  return diff * diff;
}

fn clipAABB(aabb_min: vec3f, aabb_max: vec3f, prev_sample: vec3f) -> vec3f {
  let aabb_center = 0.5 * (aabb_max + aabb_min);
  let extent_clip = 0.5 * (aabb_max - aabb_min) + 0.001;
  let color_vector = prev_sample - aabb_center;
  let cvc = abs(color_vector / extent_clip);
  let max_abs_unit = max(max(cvc.x, cvc.y), cvc.z);
  if (max_abs_unit > 1.0) { return aabb_center + color_vector / max_abs_unit; }
  return prev_sample;
}

fn localNeighborhoodKernelWeight(i: f32) -> f32 {
  let radius = f32(LOCAL_NEIGHBORHOOD_RADIUS) + 1.0;
  return exp(-GAUSSIAN_K * (i * i) / (radius * radius));
}

// roughness stored as provided in .w of the prepared normal/roughness texture
fn toLinearRoughness(raw: f32) -> f32 { return select(raw, raw * raw, P.isRoughnessPerceptual != 0u); }

// exact bilinear of an r32float texture at uv (clamp-to-edge), = textureSampleLevel w/ linear sampler
fn bilinear1(t: texture_2d<f32>, uv: vec2f) -> f32 {
  let size = vec2f(P.renderSize);
  let p = uv * size - 0.5;
  let f = fract(p);
  let i = vec2i(floor(p));
  let a = textureLoad(t, clampPx(i), 0).x;
  let b = textureLoad(t, clampPx(i + vec2i(1, 0)), 0).x;
  let c = textureLoad(t, clampPx(i + vec2i(0, 1)), 0).x;
  let d = textureLoad(t, clampPx(i + vec2i(1, 1)), 0).x;
  return mix(mix(a, b, f.x), mix(c, d, f.x), f.y);
}

@group(0) @binding(1) var t_depth: texture_2d<f32>;
@group(0) @binding(2) var t_normrough: texture_2d<f32>;
@group(0) @binding(3) var t_radiance: texture_2d<f32>;
@group(0) @binding(4) var t_variance: texture_2d<f32>;
@group(0) @binding(5) var t_avg_radiance: texture_2d<f32>;
@group(0) @binding(6) var s_linear: sampler;
@group(0) @binding(7) var o_radiance: texture_storage_2d<rgba16float, write>;
@group(0) @binding(8) var o_variance: texture_storage_2d<r32float, write>;
@group(0) @binding(9) var t_raylength: texture_2d<f32>;
@group(0) @binding(10) var t_hit_source: texture_2d<f32>;

struct NS { radiance: vec3f, variance: f32, normal: vec3f, depth: f32 };
var<workgroup> wg_rv: array<array<vec4f, 16>, 16>;  // radiance, variance
var<workgroup> wg_nd: array<array<vec4f, 16>, 16>;  // normal, linear depth
var<workgroup> wg_ts: array<array<vec2f, 16>, 16>;  // ray length, hit source (port addition)
var<workgroup> wg_source_mask: atomic<u32>;          // port addition (sourceBit)

fn loadNS(idx: vec2i) -> NS {
  let a = wg_rv[idx.y][idx.x];
  let b = wg_nd[idx.y][idx.x];
  return NS(a.xyz, a.w, b.xyz, b.w);
}

fn initializeGroupSharedMemory(did_in: vec2i, gtid: vec2i) {
  let did = did_in - 4;
  let offs = array<vec2i, 4>(vec2i(0, 0), vec2i(8, 0), vec2i(0, 8), vec2i(8, 8));
  for (var i = 0; i < 4; i++) {
    let p = clampPx(did + offs[i]);
    let q = gtid + offs[i];
    let radiance = textureLoad(t_radiance, p, 0).xyz;
    let variance = textureLoad(t_variance, p, 0).x;
    let normal = textureLoad(t_normrough, p, 0).xyz;
    let uv = (vec2f(p) + 0.5) / vec2f(P.renderSize);
    let depth = getLinearDepth(uv, textureLoad(t_depth, p, 0).x);
    wg_rv[q.y][q.x] = vec4f(radiance, variance);
    wg_nd[q.y][q.x] = vec4f(normal, depth);
    if (P.sampleFlags != 0u) {
      let code = floor(textureLoad(t_hit_source, p, 0).r + 0.5);
      var t = 0.0;
      if ((P.sampleFlags & 2u) != 0u) { t = rayLengthOrMiss(textureLoad(t_raylength, p, 0).r); }
      wg_ts[q.y][q.x] = vec2f(t, code);
      atomicOr(&wg_source_mask, sourceBit(code));
    }
  }
}

fn edgeStoppingNormalWeight(np: vec3f, nq: vec3f) -> f32 { return pow(max(dot(np, nq), 0.0), PREFILTER_NORMAL_SIGMA); }
fn edgeStoppingDepthWeight(cd: f32, nd: f32) -> f32 { return exp(-abs(cd - nd) * cd * PREFILTER_DEPTH_SIGMA); }
fn radianceWeight(cr: vec3f, nr: vec3f, variance: f32) -> f32 {
  if ((P.resolveFlags & 4u) != 0u) { return 1.0; }
  return max(exp(-(RADIANCE_WEIGHT_BIAS + variance * RADIANCE_WEIGHT_VARIANCE_K) * length(cr - nr)), 1.0e-2);
}

const SAMPLE_OFFSETS = array<vec2i, 15>(
  vec2i(0, 1), vec2i(-2, 1), vec2i(2, -3), vec2i(-3, 0), vec2i(1, 2), vec2i(-1, -2), vec2i(3, 0), vec2i(-3, 3),
  vec2i(0, -3), vec2i(-1, -1), vec2i(2, 1), vec2i(-2, -2), vec2i(1, 0), vec2i(0, 2), vec2i(3, -1));

@compute @workgroup_size(8, 8)
fn main(@builtin(local_invocation_id) lid: vec3u, @builtin(global_invocation_id) gdid: vec3u) {
  let did = vec2i(gdid.xy);
  var gtid = vec2i(lid.xy);
  let inb = all(gdid.xy < P.renderSize);
  let pd = clampPx(did);
  let center_roughness = toLinearRoughness(textureLoad(t_normrough, pd, 0).w);
  if (P.sampleFlags != 0u) {
    if (all(lid.xy == vec2u(0u))) { atomicStore(&wg_source_mask, 0u); }
    workgroupBarrier();
  }
  initializeGroupSharedMemory(did, gtid);
  workgroupBarrier();
  let affine = P.sampleFlags != 0u && groupNeedsAffinity(atomicLoad(&wg_source_mask));
  gtid += 4;
  let center = loadNS(gtid);
  var resolved_radiance = center.radiance;
  var resolved_variance = center.variance;
  let needs_denoiser = center.variance > 0.0 && isGlossyReflection(center_roughness) && !isMirrorReflection(center_roughness);
  if (needs_denoiser) {
    let uv8 = (vec2f(did) + 0.5) / vec2f(roundUp8(P.renderSize));
    let avg_radiance = textureSampleLevel(t_avg_radiance, s_linear, uv8, 0.0).xyz;
    // FFX_DNSR_Reflections_Resolve
    var accumulated_weight = radianceWeight(avg_radiance, center.radiance, center.variance);
    var accumulated_radiance = center.radiance * accumulated_weight;
    var accumulated_variance = center.variance * accumulated_weight * accumulated_weight;
    let variance_weight = max(PREFILTER_VARIANCE_BIAS, 1.0 - exp(-(center.variance * PREFILTER_VARIANCE_WEIGHT)));
    for (var i = 0; i < 15; i++) {
      let nb = loadNS(gtid + SAMPLE_OFFSETS[i]);
      var w = 1.0;
      w *= edgeStoppingNormalWeight(center.normal, nb.normal);
      w *= edgeStoppingDepthWeight(center.depth, nb.depth);
      w *= radianceWeight(avg_radiance, nb.radiance, center.variance);
      w *= variance_weight;
      if (affine) {
        let ct = wg_ts[gtid.y][gtid.x];
        let nq = gtid + SAMPLE_OFFSETS[i];
        let nt = wg_ts[nq.y][nq.x];
        w *= sampleAffinity(ct.x, ct.y, nt.x, nt.y);
      }
      accumulated_weight += w;
      accumulated_radiance += w * nb.radiance;
      accumulated_variance += w * w * nb.variance;
    }
    resolved_radiance = accumulated_radiance / accumulated_weight;
    resolved_variance = accumulated_variance / (accumulated_weight * accumulated_weight);
  }
  if (inb) {
    textureStore(o_radiance, did, rn16_4(vec4f(resolved_radiance, resolved_radiance.z)));
    textureStore(o_variance, did, vec4f(resolved_variance));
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
