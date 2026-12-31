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

@group(0) @binding(1) var t_vis: texture_2d<f32>;
@group(0) @binding(2) var t_depth: texture_2d<f32>;
@group(0) @binding(3) var o_depth: texture_storage_2d<r32float, write>;
@group(0) @binding(4) var<storage, read_write> shadow_mask: array<u32>;

var<workgroup> wg_mask: atomic<u32>;

@compute @workgroup_size(8, 4)
fn main(@builtin(local_invocation_id) lid: vec3u, @builtin(workgroup_id) gid: vec3u,
        @builtin(local_invocation_index) li: u32) {
  if (li == 0u) { atomicStore(&wg_mask, 0u); }
  workgroupBarrier();
  let dims = vec2u(P.dims);
  let did = gid.xy * vec2u(8u, 4u) + lid.xy;
  let p = min(did, dims - 1u);
  let d = textureLoad(t_depth, p, 0).r;
  if (all(did < dims)) { textureStore(o_depth, did, vec4f(d, 0.0, 0.0, 0.0)); }
  // FFX: lane_mask = hit_light ? bit : 0; StoreShadowMask(tile, WaveOr(lane_mask))
  if (textureLoad(t_vis, p, 0).r >= P.visThreshold) {
    atomicOr(&wg_mask, 1u << (lid.y * 8u + lid.x));
  }
  workgroupBarrier();
  if (li == 0u) { shadow_mask[gid.y * tileCountX() + gid.x] = atomicLoad(&wg_mask); }
}
