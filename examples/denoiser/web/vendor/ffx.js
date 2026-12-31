// src/common.ts
function mat4(m) {
  const out = new Float32Array(16);
  for (let i = 0; i < 16; i++) out[i] = m[i];
  return out;
}
function mul(a, b) {
  const o = new Float32Array(16);
  for (let c = 0; c < 4; c++) {
    for (let r = 0; r < 4; r++) {
      let s = 0;
      for (let k = 0; k < 4; k++) s += a[k * 4 + r] * b[c * 4 + k];
      o[c * 4 + r] = s;
    }
  }
  return o;
}
function invert(m) {
  const a = Array.from(m);
  const [a00, a01, a02, a03, a10, a11, a12, a13, a20, a21, a22, a23, a30, a31, a32, a33] = a;
  const b00 = a00 * a11 - a01 * a10, b01 = a00 * a12 - a02 * a10, b02 = a00 * a13 - a03 * a10;
  const b03 = a01 * a12 - a02 * a11, b04 = a01 * a13 - a03 * a11, b05 = a02 * a13 - a03 * a12;
  const b06 = a20 * a31 - a21 * a30, b07 = a20 * a32 - a22 * a30, b08 = a20 * a33 - a23 * a30;
  const b09 = a21 * a32 - a22 * a31, b10 = a21 * a33 - a23 * a31, b11 = a22 * a33 - a23 * a32;
  let det = b00 * b11 - b01 * b10 + b02 * b09 + b03 * b08 - b04 * b07 + b05 * b06;
  if (!det) return new Float32Array(16);
  det = 1 / det;
  return new Float32Array([
    (a11 * b11 - a12 * b10 + a13 * b09) * det,
    (a02 * b10 - a01 * b11 - a03 * b09) * det,
    (a31 * b05 - a32 * b04 + a33 * b03) * det,
    (a22 * b04 - a21 * b05 - a23 * b03) * det,
    (a12 * b08 - a10 * b11 - a13 * b07) * det,
    (a00 * b11 - a02 * b08 + a03 * b07) * det,
    (a32 * b02 - a30 * b05 - a33 * b01) * det,
    (a20 * b05 - a22 * b02 + a23 * b01) * det,
    (a10 * b10 - a11 * b08 + a13 * b06) * det,
    (a01 * b08 - a00 * b10 - a03 * b06) * det,
    (a30 * b04 - a31 * b02 + a33 * b00) * det,
    (a21 * b02 - a20 * b04 - a23 * b00) * det,
    (a11 * b07 - a10 * b09 - a12 * b06) * det,
    (a00 * b09 - a01 * b07 + a02 * b06) * det,
    (a31 * b01 - a30 * b03 - a32 * b00) * det,
    (a20 * b03 - a21 * b01 + a22 * b00) * det
  ]);
}
function eyeFromView(view) {
  const inv = invert(view);
  return [inv[12], inv[13], inv[14]];
}
var isDepthFormat = (f) => f.startsWith("depth");
var PassTimer = class {
  constructor(device, maxPasses = 16) {
    this.device = device;
    this.capacity = maxPasses * 2;
    this.querySet = device.createQuerySet({ type: "timestamp", count: this.capacity });
    this.resolve = device.createBuffer({
      size: this.capacity * 8,
      usage: GPUBufferUsage.QUERY_RESOLVE | GPUBufferUsage.COPY_SRC
    });
  }
  device;
  timings = /* @__PURE__ */ new Map();
  querySet;
  resolve;
  free = [];
  names = [];
  capacity;
  static supported(device) {
    return device.features.has("timestamp-query");
  }
  /** Call once per frame before the first pass. */
  begin() {
    this.names = [];
  }
  /** timestampWrites for the next compute pass. */
  pass(name) {
    const i = this.names.length;
    if (2 * i + 1 >= this.capacity) return void 0;
    this.names.push(name);
    return { querySet: this.querySet, beginningOfPassWriteIndex: 2 * i, endOfPassWriteIndex: 2 * i + 1 };
  }
  /** Record the resolve + readback copy into `encoder` (before finish()). */
  end(encoder) {
    const n = this.names.length;
    if (!n) return void 0;
    const names = this.names.slice();
    const read = this.free.pop() ?? this.device.createBuffer({
      size: this.capacity * 8,
      usage: GPUBufferUsage.MAP_READ | GPUBufferUsage.COPY_DST
    });
    encoder.resolveQuerySet(this.querySet, 0, n * 2, this.resolve, 0);
    encoder.copyBufferToBuffer(this.resolve, 0, read, 0, n * 16);
    return () => {
      read.mapAsync(GPUMapMode.READ, 0, n * 16).then(() => {
        const t = new BigInt64Array(read.getMappedRange(0, n * 16));
        let total = 0;
        for (let i = 0; i < n; i++) {
          const ms = Number(t[2 * i + 1] - t[2 * i]) / 1e6;
          total += ms;
          this.timings.set(names[i], ms);
        }
        this.timings.set("total", total);
        read.unmap();
        this.free.push(read);
      }).catch(() => {
      });
    };
  }
  destroy() {
    this.querySet.destroy();
    this.resolve.destroy();
    for (const b of this.free) b.destroy();
  }
};

// src/f16.ts
var F16_FORMATS = ["rgba16float", "rg16float", "r16float"];
var RN16_WGSL = (
  /* wgsl */
  `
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
`
);
var rnF = new Float32Array(1);
var rnU = new Uint32Array(rnF.buffer);
function closeParen(code, from) {
  let depth = 1;
  for (let i = from; i < code.length; i++) {
    const c = code[i];
    if (c === "(" || c === "[") depth++;
    else if (c === ")" || c === "]") {
      depth--;
      if (depth === 0) return i;
    }
  }
  return -1;
}
function topCommas(code, a, b) {
  const out = [];
  let depth = 0;
  for (let i = a; i < b; i++) {
    const c = code[i];
    if (c === "(" || c === "[") depth++;
    else if (c === ")" || c === "]") depth--;
    else if (c === "," && depth === 0) out.push(i);
  }
  return out;
}
function f16StorageNames(code) {
  const re = new RegExp(`var\\s+(\\w+)\\s*:\\s*texture_storage_2d<\\s*(${F16_FORMATS.join("|")})\\s*,`, "g");
  return [...code.matchAll(re)].map((m) => m[1]);
}
function roundF16Stores(code) {
  const names = new Set(f16StorageNames(code));
  if (!names.size) return code;
  const re = /textureStore\s*\(\s*(\w+)\s*,/g;
  let out = "";
  let last = 0;
  let n = 0;
  for (let m = re.exec(code); m; m = re.exec(code)) {
    if (!names.has(m[1])) continue;
    const open = code.indexOf("(", m.index);
    const close = closeParen(code, open + 1);
    if (close < 0) throw new Error(`roundF16Stores: unbalanced textureStore(${m[1]}, ...)`);
    const commas = topCommas(code, open + 1, close);
    if (commas.length !== 2) throw new Error(`roundF16Stores: textureStore(${m[1]}, ...) with ${commas.length + 1} arguments`);
    const value = code.slice(commas[1] + 1, close);
    out += code.slice(last, commas[1] + 1) + ` rn16_4(${value.trim()})`;
    last = close;
    re.lastIndex = close;
    n++;
  }
  if (!n) return code;
  return out + code.slice(last) + RN16_WGSL;
}
var withF16Rounding = (code, mode) => mode === "nearest" ? roundF16Stores(code) : code;

// src/shaders/shadows.ts
var PARAMS_WGSL = (
  /* wgsl */
  `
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
`
);
function prepareWgsl(depthIsDepthFormat) {
  return (
    /* wgsl */
    `
${PARAMS_WGSL}
@group(0) @binding(1) var t_vis: texture_2d<f32>;
@group(0) @binding(2) var t_depth: ${depthIsDepthFormat ? "texture_depth_2d" : "texture_2d<f32>"};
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
  let d = ${depthIsDepthFormat ? "textureLoad(t_depth, p, 0)" : "textureLoad(t_depth, p, 0).r"};
  if (all(did < dims)) { textureStore(o_depth, did, vec4f(d, 0.0, 0.0, 0.0)); }
  // FFX: lane_mask = hit_light ? bit : 0; StoreShadowMask(tile, WaveOr(lane_mask))
  if (textureLoad(t_vis, p, 0).r >= P.visThreshold) {
    atomicOr(&wg_mask, 1u << (lid.y * 8u + lid.x));
  }
  workgroupBarrier();
  if (li == 0u) { shadow_mask[gid.y * tileCountX() + gid.x] = atomicLoad(&wg_mask); }
}
`
  );
}
function kernelWeights() {
  const R = 8;
  const kw = (i) => Math.exp(-3 * i * i / ((R + 1) * (R + 1)));
  let sum = kw(0);
  for (let c = 1; c <= R; c++) sum += 2 * kw(c);
  return Array.from({ length: R + 1 }, (_, i) => (kw(i) / sum).toPrecision(9));
}
var TILE_CLASSIFICATION_WGSL = (
  /* wgsl */
  `
${PARAMS_WGSL}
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

const KW = array<f32, 9>(${kernelWeights().join(", ")});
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
    textureStore(o_reprojection, did, vec4f(shadow_value, 0.0, 0.0, 0.0)); // mean, variance
    let temporal_sample_count = select(0.0, 1.0, is_receiver);
    textureStore(o_moments, did, vec4f(shadow_value, 0.0, temporal_sample_count, 0.0));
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
    textureStore(o_reprojection, did, vec4f(shadow_clamped, variance, 0.0, 0.0));
    textureStore(o_moments, did, vec4f(moments_current, 0.0));
  }
}
`
);
function filterWgsl(pass) {
  const step = [1, 2, 4][pass];
  return (
    /* wgsl */
    `
${PARAMS_WGSL}
@group(0) @binding(1) var t_depth: texture_2d<f32>;
@group(0) @binding(2) var t_normal: texture_2d<f32>;
@group(0) @binding(3) var t_input: texture_2d<f32>;
@group(0) @binding(4) var<storage, read> tile_metadata: array<u32>;
@group(0) @binding(5) var o_output: texture_storage_2d<rgba16float, write>;

const PASS_INDEX: u32 = ${pass}u;
const STEP_SIZE: i32 = ${step};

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
      let pd = clamp(did, vec2i(0), P.dims - 1);
      let depth = textureLoad(t_depth, pd, 0).r;
      let is_receiver = depth > 0.0 && depth < 1.0;
      results.x = select(select(0.0, 1.0, all_in_light), select(1.0, select(0.0, 1.0, all_in_light), is_receiver), PASS_INDEX == 2u);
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
      // Passes 0 and 1 keep the previous zero history. Only the final pass
      // writes visibility 1 for sky and other non-receivers.
      results = vec2f(select(0.0, 1.0, PASS_INDEX == 2u), 0.0);
      do_write = true;
    }
  }

  if (do_write && inb) {
${pass === 2 ? `    // Recover some of the contrast lost during denoising
    let shadow_remap = max(1.2 - results.y, 1.0);
    let mean = select(results.x, pow(abs(results.x), shadow_remap), results.x < 0.999);
    textureStore(o_output, did, vec4f(mean, 0.0, 0.0, 1.0));` : `    textureStore(o_output, did, vec4f(results, 0.0, 0.0));`}
  }
}
`
  );
}

// src/shadows.ts
var PARAMS_SIZE = 320;
var storageTex = () => GPUTextureUsage.STORAGE_BINDING | GPUTextureUsage.TEXTURE_BINDING;
var FfxShadowDenoiser = class {
  name = "ffx-shadows";
  device;
  opts;
  timer;
  width = 0;
  height = 0;
  frame = 0;
  needsReset = true;
  params;
  sampler;
  layouts = {};
  pipes = {};
  shadowMask;
  tileMeta;
  depth = [];
  moments = [];
  scratch = [];
  output;
  constructor(device, options = {}) {
    this.device = device;
    this.opts = {
      depthSimilaritySigma: options.depthSimilaritySigma ?? 1,
      visibilityThreshold: options.visibilityThreshold ?? 0.5,
      timestamps: options.timestamps ?? true,
      f16Rounding: options.f16Rounding ?? "nearest"
    };
    if (this.opts.timestamps && PassTimer.supported(device)) this.timer = new PassTimer(device);
    this.params = device.createBuffer({ size: PARAMS_SIZE, usage: GPUBufferUsage.UNIFORM | GPUBufferUsage.COPY_DST });
    this.sampler = device.createSampler({ magFilter: "linear", minFilter: "linear", addressModeU: "clamp-to-edge", addressModeV: "clamp-to-edge" });
    this.createPipelines();
  }
  get gpuTimings() {
    return this.timer?.timings;
  }
  createPipelines() {
    const d = this.device;
    const C = GPUShaderStage.COMPUTE;
    const uni = { binding: 0, visibility: C, buffer: { type: "uniform" } };
    const tex = (binding, sampleType = "unfilterable-float") => ({ binding, visibility: C, texture: { sampleType } });
    const sto = (binding, format) => ({ binding, visibility: C, storageTexture: { access: "write-only", format } });
    const buf = (binding, type) => ({ binding, visibility: C, buffer: { type } });
    for (const kind of ["depth", "float"]) {
      this.layouts[`prepare_${kind}`] = d.createBindGroupLayout({
        label: `ffx-shadows prepare (${kind})`,
        entries: [uni, tex(1), tex(2, kind === "depth" ? "depth" : "unfilterable-float"), sto(3, "r32float"), buf(4, "storage")]
      });
    }
    this.layouts.tile = d.createBindGroupLayout({
      label: "ffx-shadows tile_classification",
      entries: [
        uni,
        tex(1),
        tex(2),
        tex(3),
        tex(4, "float"),
        tex(5),
        tex(6),
        { binding: 7, visibility: C, sampler: { type: "filtering" } },
        buf(8, "storage"),
        sto(9, "rgba16float"),
        sto(10, "rgba16float"),
        buf(11, "read-only-storage")
      ]
    });
    this.layouts.filter = d.createBindGroupLayout({
      label: "ffx-shadows filter",
      entries: [uni, tex(1), tex(2), tex(3), buf(4, "read-only-storage"), sto(5, "rgba16float")]
    });
    const make = (name, code, layout) => {
      this.pipes[name] = d.createComputePipeline({
        label: `ffx-shadows ${name}`,
        layout: d.createPipelineLayout({ bindGroupLayouts: [layout] }),
        compute: { module: d.createShaderModule({ label: `ffx-shadows ${name}`, code: withF16Rounding(code, this.opts.f16Rounding) }), entryPoint: "main" }
      });
    };
    make("prepare_depth", prepareWgsl(true), this.layouts.prepare_depth);
    make("prepare_float", prepareWgsl(false), this.layouts.prepare_float);
    make("tile", TILE_CLASSIFICATION_WGSL, this.layouts.tile);
    make("filter0", filterWgsl(0), this.layouts.filter);
    make("filter1", filterWgsl(1), this.layouts.filter);
    make("filter2", filterWgsl(2), this.layouts.filter);
  }
  configure({ width, height }) {
    this.destroyTargets();
    this.width = width;
    this.height = height;
    const d = this.device;
    const tex = (label, format, extra = 0) => d.createTexture({ label: `ffx-shadows ${label}`, size: [width, height], format, usage: storageTex() | extra });
    const tilesX = Math.ceil(width / 8);
    this.shadowMask = d.createBuffer({ label: "ffx-shadows mask", size: 4 * tilesX * Math.ceil(height / 4), usage: GPUBufferUsage.STORAGE });
    this.tileMeta = d.createBuffer({ label: "ffx-shadows tile metadata", size: 4 * tilesX * Math.ceil(height / 8), usage: GPUBufferUsage.STORAGE });
    this.depth = [tex("depth0", "r32float"), tex("depth1", "r32float")];
    const RA = GPUTextureUsage.RENDER_ATTACHMENT;
    this.moments = [tex("moments0", "rgba16float", RA), tex("moments1", "rgba16float", RA)];
    this.scratch = [tex("scratch0", "rgba16float", RA), tex("scratch1", "rgba16float", RA)];
    this.output = tex("output", "rgba16float", GPUTextureUsage.COPY_SRC);
    this.needsReset = true;
    this.frame = 0;
  }
  resetHistory() {
    this.needsReset = true;
  }
  dispatch(inputs, guides, camera) {
    if (!this.output) throw new Error("FfxShadowDenoiser: call configure() before dispatch()");
    const { width: W, height: H } = this;
    for (const [k, t] of [["visibility", inputs.visibility], ["depth", guides.depth], ["normal", guides.normal], ["motion", guides.motion]]) {
      if (t.width !== W || t.height !== H) throw new Error(`FfxShadowDenoiser: ${k} is ${t.width}x${t.height}, configured ${W}x${H}`);
    }
    const d = this.device;
    const first = this.needsReset;
    const V = mat4(camera.view), Pm = mat4(camera.projection), Vp = mat4(camera.prevView);
    const VP = mul(Pm, V);
    const viewProjInv = invert(VP);
    const projInv = invert(Pm);
    const prevPm = mat4(camera.prevProjection);
    const reproj = mul(prevPm, mul(Vp, viewProjInv));
    const prevProjInv = invert(prevPm);
    const eye = camera.position ?? eyeFromView(V);
    const buf = new ArrayBuffer(PARAMS_SIZE);
    const f = new Float32Array(buf), i32 = new Int32Array(buf), u32 = new Uint32Array(buf);
    f.set(projInv, 0);
    f.set(reproj, 16);
    f.set(viewProjInv, 32);
    f.set(eye, 48);
    i32[51] = first ? 1 : 0;
    i32[52] = W;
    i32[53] = H;
    f[54] = 1 / W;
    f[55] = 1 / H;
    f[56] = -0.5;
    f[57] = 0.5;
    f[58] = 1;
    f[59] = 0;
    f[60] = this.opts.depthSimilaritySigma;
    u32[61] = camera.reversedDepth ? 1 : 0;
    f[62] = this.opts.visibilityThreshold;
    f.set(prevProjInv, 64);
    d.queue.writeBuffer(this.params, 0, buf);
    const enc = d.createCommandEncoder({ label: "ffx-shadows" });
    if (first) {
      for (const t of [...this.moments, ...this.scratch]) {
        enc.beginRenderPass({ colorAttachments: [{ view: t.createView(), loadOp: "clear", storeOp: "store", clearValue: [0, 0, 0, 0] }] }).end();
      }
    }
    const cur = this.frame & 1;
    const depthCur = this.depth[cur], depthPrev = this.depth[cur ^ 1];
    const momentsPrev = this.moments[cur], momentsCur = this.moments[cur ^ 1];
    const [s0, s1] = this.scratch;
    const v = (t) => t.createView();
    const depthIn = isDepthFormat(guides.depth.format) ? guides.depth.createView({ aspect: "depth-only" }) : guides.depth.createView();
    const kind = isDepthFormat(guides.depth.format) ? "depth" : "float";
    const P = { binding: 0, resource: { buffer: this.params } };
    const bg = (layout, entries) => d.createBindGroup({ layout: this.layouts[layout], entries: [P, ...entries.map((e, i) => ({ ...e, binding: i + 1 }))] });
    const R = (resource) => ({ binding: 0, resource });
    const tilesX = Math.ceil(W / 8);
    const groups8x8 = [tilesX, Math.ceil(H / 8)];
    const run = (name, pipe, group, [x, y]) => {
      const pass = enc.beginComputePass({ label: `ffx-shadows ${name}`, timestampWrites: this.timer?.pass(name) });
      pass.setPipeline(this.pipes[pipe]);
      pass.setBindGroup(0, group);
      pass.dispatchWorkgroups(x, y);
      pass.end();
    };
    this.timer?.begin();
    run("prepare", `prepare_${kind}`, bg(`prepare_${kind}`, [
      R(v(inputs.visibility)),
      R(depthIn),
      R(v(depthCur)),
      R({ buffer: this.shadowMask })
    ]), [tilesX, Math.ceil(H / 4)]);
    run("tile_classification", "tile", bg("tile", [
      R(v(depthCur)),
      R(v(guides.motion)),
      R(v(guides.normal)),
      R(v(s1)),
      R(v(depthPrev)),
      R(v(momentsPrev)),
      R(this.sampler),
      R({ buffer: this.tileMeta }),
      R(v(s0)),
      R(v(momentsCur)),
      R({ buffer: this.shadowMask })
    ]), groups8x8);
    const filter = (i, input, out) => run(`filter_${i}`, `filter${i}`, bg("filter", [
      R(v(depthCur)),
      R(v(guides.normal)),
      R(v(input)),
      R({ buffer: this.tileMeta }),
      R(v(out))
    ]), groups8x8);
    filter(0, s0, s1);
    filter(1, s1, s0);
    filter(2, s0, this.output);
    const after = this.timer?.end(enc);
    d.queue.submit([enc.finish()]);
    after?.();
    this.needsReset = false;
    this.frame++;
    return this.output;
  }
  destroyTargets() {
    for (const t of [...this.depth, ...this.moments, ...this.scratch]) t.destroy();
    this.output?.destroy();
    this.shadowMask?.destroy();
    this.tileMeta?.destroy();
    this.depth = [];
    this.moments = [];
    this.scratch = [];
    this.output = this.shadowMask = this.tileMeta = void 0;
  }
  dispose() {
    this.destroyTargets();
    this.params.destroy();
    this.timer?.destroy();
  }
};

// src/shaders/reflections.ts
var REFLECTION_PARAMS_WGSL = (
  /* wgsl */
  `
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
`
);
var FULL_SCREEN_MAIN = "@compute @workgroup_size(8, 8)\nfn main(@builtin(local_invocation_id) lid: vec3u, @builtin(global_invocation_id) gdid: vec3u) {";
function tiledWgsl(code) {
  if (!code.includes(FULL_SCREEN_MAIN)) throw new Error("tiledWgsl: entry point not found");
  return code.replace(
    FULL_SCREEN_MAIN,
    /* wgsl */
    `
@group(1) @binding(0) var<storage, read> tile_list: array<u32>;
@group(1) @binding(1) var<storage, read> tile_count: array<u32>;
@compute @workgroup_size(8, 8)
fn main(@builtin(local_invocation_id) lid: vec3u, @builtin(workgroup_id) wg: vec3u,
        @builtin(num_workgroups) nwg: vec3u) {
  let tile_index = wg.y * nwg.x + wg.x;
  if (tile_index >= tile_count[P.tileCountIndex]) { return; }
  let tile = tile_list[P.tileListBase + tile_index];
  let gdid = vec3u(vec2u(tile & 0xffffu, tile >> 16u) + lid.xy, 0u);`
  );
}
function reflectionPrepareWgsl(depthIsDepthFormat) {
  return (
    /* wgsl */
    `
${REFLECTION_PARAMS_WGSL}
@group(0) @binding(1) var t_depth_in: ${depthIsDepthFormat ? "texture_depth_2d" : "texture_2d<f32>"};
@group(0) @binding(2) var t_normal_in: texture_2d<f32>;
@group(0) @binding(3) var t_rough_in: texture_2d<f32>;
@group(0) @binding(4) var o_depth: texture_storage_2d<r32float, write>;
@group(0) @binding(5) var o_normrough: texture_storage_2d<rgba16float, write>;

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3u) {
  if (any(id.xy >= P.renderSize)) { return; }
  let d = ${depthIsDepthFormat ? "textureLoad(t_depth_in, id.xy, 0)" : "textureLoad(t_depth_in, id.xy, 0).r"};
  let n = safeNormalize(P.normalsUnpackMul * textureLoad(t_normal_in, id.xy, 0).xyz + P.normalsUnpackAdd);
  let r = textureLoad(t_rough_in, id.xy, 0).r;
  textureStore(o_depth, id.xy, vec4f(d, 0.0, 0.0, 0.0));
  textureStore(o_normrough, id.xy, vec4f(n, r));
}
`
  );
}
var REPROJECT_WGSL = (
  /* wgsl */
  `
${REFLECTION_PARAMS_WGSL}
@group(0) @binding(1) var t_depth: texture_2d<f32>;
@group(0) @binding(2) var t_normrough: texture_2d<f32>;
@group(0) @binding(3) var t_motion: texture_2d<f32>;
@group(0) @binding(4) var t_radiance: texture_2d<f32>;
@group(0) @binding(5) var t_raylength: texture_2d<f32>;
@group(0) @binding(6) var t_radiance_history: texture_2d<f32>;
@group(0) @binding(7) var t_depth_history: texture_2d<f32>;
@group(0) @binding(8) var t_normrough_history: texture_2d<f32>;
@group(0) @binding(9) var t_variance_history: texture_2d<f32>;
@group(0) @binding(10) var t_sample_count_history: texture_2d<f32>;
@group(0) @binding(11) var s_linear: sampler;
@group(0) @binding(12) var o_reprojected: texture_storage_2d<rgba16float, write>;
@group(0) @binding(13) var o_variance: texture_storage_2d<r32float, write>;
@group(0) @binding(14) var o_sample_count: texture_storage_2d<r32float, write>;
@group(0) @binding(15) var o_avg_radiance: texture_storage_2d<rgba16float, write>;

var<workgroup> wg_radiance: array<array<vec4f, 16>, 16>;

fn loadRadiance(p: vec2i) -> vec3f { return textureLoad(t_radiance, clampPx(p), 0).xyz; }
fn loadDepth(p: vec2i) -> f32 { return textureLoad(t_depth, p, 0).r; }
fn loadNormal(p: vec2i) -> vec3f { return textureLoad(t_normrough, p, 0).xyz; }
fn loadRoughness(p: vec2i) -> f32 { return toLinearRoughness(textureLoad(t_normrough, p, 0).w); }
fn loadMotionVector(p: vec2i) -> vec2f { return P.motionVectorScale * textureLoad(t_motion, p, 0).xy; }
fn loadRayLength(p: vec2i) -> f32 {
  let t = textureLoad(t_raylength, p, 0).r;
  return select(t, P.missDistance, t <= 0.0);
}
fn sampleRadianceHistory(uv: vec2f) -> vec3f { return textureSampleLevel(t_radiance_history, s_linear, uv, 0.0).xyz; }
fn loadRadianceHistory(p: vec2i) -> vec3f { return textureLoad(t_radiance_history, clampPx(p), 0).xyz; }
fn sampleNormalHistory(uv: vec2f) -> vec3f {
  return safeNormalize(textureSampleLevel(t_normrough_history, s_linear, uv, 0.0).xyz);
}
fn loadNormalHistory(p: vec2i) -> vec3f { return safeNormalize(textureLoad(t_normrough_history, clampPx(p), 0).xyz); }
fn sampleRoughnessHistory(uv: vec2f) -> f32 {
  return toLinearRoughness(textureSampleLevel(t_normrough_history, s_linear, uv, 0.0).w);
}
fn sampleDepthHistory(uv: vec2f) -> f32 { return bilinear1(t_depth_history, uv); }
fn loadDepthHistory(p: vec2i) -> f32 { return textureLoad(t_depth_history, clampPx(p), 0).r; }
fn sampleVarianceHistory(uv: vec2f) -> f32 { return bilinear1(t_variance_history, uv); }
fn sampleNumSamplesHistory(uv: vec2f) -> f32 { return bilinear1(t_sample_count_history, uv); }

fn initializeGroupSharedMemory(did_in: vec2i, gtid: vec2i) {
  let did = did_in - 4;
  let offs = array<vec2i, 4>(vec2i(0, 0), vec2i(8, 0), vec2i(0, 8), vec2i(8, 8));
  for (var i = 0; i < 4; i++) {
    let q = gtid + offs[i];
    wg_radiance[q.y][q.x] = vec4f(loadRadiance(did + offs[i]), 0.0);
  }
}

fn getLuminanceWeight(v: vec3f) -> f32 {
  return max(exp(-luminance(v) * AVG_RADIANCE_LUMINANCE_WEIGHT), 1.0e-2);
}

fn getHitPositionReprojection(did: vec2i, uv: vec2f, reflected_ray_length: f32) -> vec2f {
  let z = loadDepth(did);
  var view_space_ray = screenSpaceToViewSpace(vec3f(uv, z));
  let surface_depth = length(view_space_ray);
  let ray_length = surface_depth + reflected_ray_length;
  view_space_ray /= surface_depth;
  view_space_ray *= ray_length;
  let world_hit_position = viewSpaceToWorldSpace(vec4f(view_space_ray, 1.0));
  let prev_hit_position = worldSpaceToScreenSpacePrevious(world_hit_position);
  return prev_hit_position.xy;
}

fn getDisocclusionFactor(normal: vec3f, history_normal: vec3f, linear_depth: f32, history_linear_depth: f32) -> f32 {
  return 1.0
    * exp(-abs(1.0 - max(0.0, dot(normal, history_normal))) * DISOCCLUSION_NORMAL_WEIGHT)
    * exp(-abs(history_linear_depth - linear_depth) / linear_depth * DISOCCLUSION_DEPTH_WEIGHT);
}

struct Moments { mean: vec3f, variance: vec3f };

fn estimateLocalNeighborhoodInGroup(gtid: vec2i) -> Moments {
  var m = Moments(vec3f(0.0), vec3f(0.0));
  var acc = 0.0;
  for (var j = -LOCAL_NEIGHBORHOOD_RADIUS; j <= LOCAL_NEIGHBORHOOD_RADIUS; j++) {
    for (var i = -LOCAL_NEIGHBORHOOD_RADIUS; i <= LOCAL_NEIGHBORHOOD_RADIUS; i++) {
      let q = gtid + vec2i(i, j);
      let radiance = wg_radiance[q.y][q.x].xyz;
      let w = localNeighborhoodKernelWeight(f32(i)) * localNeighborhoodKernelWeight(f32(j));
      acc += w;
      m.mean += radiance * w;
      m.variance += radiance * radiance * w;
    }
  }
  m.mean /= acc;
  m.variance /= acc;
  m.variance = abs(m.variance - m.mean * m.mean);
  return m;
}

fn dot2(a: vec3f) -> f32 { return dot(a, a); }

struct Pick { disocclusion_factor: f32, reprojection_uv: vec2f, reprojection: vec3f };

fn pickReprojection(did: vec2i, gtid: vec2i, screen_size: vec2u, roughness: f32, ray_length: f32) -> Pick {
  var o = Pick(0.0, vec2f(0.0), vec3f(0.0));
  let local_neighborhood = estimateLocalNeighborhoodInGroup(gtid);
  let uv = (vec2f(did) + 0.5) / vec2f(screen_size);
  let normal = loadNormal(did);
  var history_normal: vec3f;
  var history_linear_depth: f32;
  {
    let motion_vector = loadMotionVector(did);
    let surface_reprojection_uv = uv + motion_vector;
    let hit_reprojection_uv = getHitPositionReprojection(did, uv, ray_length);
    let surface_normal = sampleNormalHistory(surface_reprojection_uv);
    let hit_normal = sampleNormalHistory(hit_reprojection_uv);
    let surface_history = sampleRadianceHistory(surface_reprojection_uv);
    let hit_history = sampleRadianceHistory(hit_reprojection_uv);
    let hit_normal_similarity = dot(safeNormalize(hit_normal), safeNormalize(normal));
    let surface_normal_similarity = dot(safeNormalize(surface_normal), safeNormalize(normal));
    let hit_roughness = sampleRoughnessHistory(hit_reprojection_uv);
    let surface_roughness = sampleRoughnessHistory(surface_reprojection_uv);
    if (hit_normal_similarity > REPROJECTION_NORMAL_SIMILARITY_THRESHOLD
        && hit_normal_similarity + 1.0e-3 > surface_normal_similarity
        && abs(hit_roughness - roughness) < abs(surface_roughness - roughness) + 1.0e-3) {
      history_normal = hit_normal;
      history_linear_depth = getHistoryLinearDepth(hit_reprojection_uv, sampleDepthHistory(hit_reprojection_uv));
      o.reprojection_uv = hit_reprojection_uv;
      o.reprojection = hit_history;
    } else {
      if (dot2(surface_history - local_neighborhood.mean) <
          REPROJECT_SURFACE_DISCARD_VARIANCE_WEIGHT * length(local_neighborhood.variance)) {
        history_normal = surface_normal;
        history_linear_depth = getHistoryLinearDepth(surface_reprojection_uv, sampleDepthHistory(surface_reprojection_uv));
        o.reprojection_uv = surface_reprojection_uv;
        o.reprojection = surface_history;
      } else {
        // FFX returns with reprojection_uv / reprojection unset (undefined in HLSL).
        o.disocclusion_factor = 0.0;
        o.reprojection_uv = surface_reprojection_uv;
        return o;
      }
    }
  }
  let depth = loadDepth(did);
  let linear_depth = getLinearDepth(uv, depth);
  o.disocclusion_factor = getDisocclusionFactor(normal, history_normal, linear_depth, history_linear_depth);
  if (o.disocclusion_factor > DISOCCLUSION_THRESHOLD) { return o; }

  if (o.disocclusion_factor < DISOCCLUSION_THRESHOLD) {
    let dudv = 1.0 / vec2f(screen_size);
    let base_uv = o.reprojection_uv;
    for (var y = -1; y <= 1; y++) {
      for (var x = -1; x <= 1; x++) {
        let suv = base_uv + vec2f(f32(x), f32(y)) * dudv;
        let hn = sampleNormalHistory(suv);
        let hld = getHistoryLinearDepth(suv, sampleDepthHistory(suv));
        let w = getDisocclusionFactor(normal, hn, linear_depth, hld);
        if (w > o.disocclusion_factor) {
          o.disocclusion_factor = w;
          o.reprojection_uv = suv;
        }
      }
    }
    o.reprojection = sampleRadianceHistory(o.reprojection_uv);
  }

  // Rare slow path - triggered only on the edges.
  if (o.disocclusion_factor < DISOCCLUSION_THRESHOLD) {
    let fs = vec2f(screen_size);
    let uvx = fract(fs.x * o.reprojection_uv.x + 0.5);
    let uvy = fract(fs.y * o.reprojection_uv.y + 0.5);
    let rtc = vec2i(floor(fs * o.reprojection_uv - 0.5));
    let r00 = loadRadianceHistory(rtc + vec2i(0, 0));
    let r10 = loadRadianceHistory(rtc + vec2i(1, 0));
    let r01 = loadRadianceHistory(rtc + vec2i(0, 1));
    let r11 = loadRadianceHistory(rtc + vec2i(1, 1));
    let n00 = loadNormalHistory(rtc + vec2i(0, 0));
    let n10 = loadNormalHistory(rtc + vec2i(1, 0));
    let n01 = loadNormalHistory(rtc + vec2i(0, 1));
    let n11 = loadNormalHistory(rtc + vec2i(1, 1));
    let d00 = getHistoryLinearDepth(o.reprojection_uv, loadDepthHistory(rtc + vec2i(0, 0)));
    let d10 = getHistoryLinearDepth(o.reprojection_uv, loadDepthHistory(rtc + vec2i(1, 0)));
    let d01 = getHistoryLinearDepth(o.reprojection_uv, loadDepthHistory(rtc + vec2i(0, 1)));
    let d11 = getHistoryLinearDepth(o.reprojection_uv, loadDepthHistory(rtc + vec2i(1, 1)));
    let half_t = DISOCCLUSION_THRESHOLD / 2.0;
    var w = vec4f(
      select(0.0, 1.0, getDisocclusionFactor(normal, n00, linear_depth, d00) > half_t),
      select(0.0, 1.0, getDisocclusionFactor(normal, n10, linear_depth, d10) > half_t),
      select(0.0, 1.0, getDisocclusionFactor(normal, n01, linear_depth, d01) > half_t),
      select(0.0, 1.0, getDisocclusionFactor(normal, n11, linear_depth, d11) > half_t));
    w.x = w.x * (1.0 - uvx) * (1.0 - uvy);
    w.y = w.y * uvx * (1.0 - uvy);
    w.z = w.z * (1.0 - uvx) * uvy;
    w.w = w.w * uvx * uvy;
    let ws = max(w.x + w.y + w.z + w.w, 1.0e-3);
    w /= ws;
    o.reprojection = r00 * w.x + r10 * w.y + r01 * w.z + r11 * w.w;
    let hld = d00 * w.x + d10 * w.y + d01 * w.z + d11 * w.w;
    let hn = n00 * w.x + n10 * w.y + n01 * w.z + n11 * w.w;
    o.disocclusion_factor = getDisocclusionFactor(normal, hn, linear_depth, hld);
  }
  o.disocclusion_factor = select(o.disocclusion_factor, 0.0, o.disocclusion_factor < DISOCCLUSION_THRESHOLD);
  return o;
}

@compute @workgroup_size(8, 8)
fn main(@builtin(local_invocation_id) lid: vec3u, @builtin(global_invocation_id) gdid: vec3u) {
  let screen_size = P.renderSize;
  let max_samples = 32.0;
  let did = vec2i(gdid.xy);
  var gtid = vec2i(lid.xy);
  let inb = all(gdid.xy < screen_size);
  let pd = clampPx(did);

  initializeGroupSharedMemory(did, gtid);
  workgroupBarrier();
  gtid += 4;

  let roughness = loadRoughness(pd);
  var radiance = loadRadiance(pd);
  let ray_length = loadRayLength(pd);

  if (isGlossyReflection(roughness)) {
    let pick = pickReprojection(pd, gtid, screen_size, roughness, ray_length);
    let ruv = pick.reprojection_uv;
    if (ruv.x > 0.0 && ruv.y > 0.0 && ruv.x < 1.0 && ruv.y < 1.0) {
      let prev_variance = sampleVarianceHistory(ruv);
      var num_samples = sampleNumSamplesHistory(ruv) * pick.disocclusion_factor;
      let s_max_samples = max(8.0, max_samples * samplesForRoughness(roughness));
      num_samples = min(s_max_samples, num_samples + 1.0);
      let new_variance = computeTemporalVariance(radiance, pick.reprojection);
      if (pick.disocclusion_factor < DISOCCLUSION_THRESHOLD) {
        if (inb) {
          textureStore(o_reprojected, did, vec4f(0.0));
          textureStore(o_variance, did, vec4f(1.0));
          textureStore(o_sample_count, did, vec4f(1.0));
        }
      } else {
        let variance_mix = mix(new_variance, prev_variance, 1.0 / num_samples);
        if (inb) {
          textureStore(o_reprojected, did, vec4f(pick.reprojection, 0.0));
          textureStore(o_variance, did, vec4f(variance_mix));
          textureStore(o_sample_count, did, vec4f(num_samples));
        }
        // Mix in reprojection for radiance mip computation
        radiance = mix(radiance, pick.reprojection, 0.3);
      }
    } else if (inb) {
      textureStore(o_reprojected, did, vec4f(0.0));
      textureStore(o_variance, did, vec4f(1.0));
      textureStore(o_sample_count, did, vec4f(1.0));
    }
  } else if (inb) {
    textureStore(o_reprojected, did, vec4f(0.0));
    textureStore(o_variance, did, vec4f(0.0));
    textureStore(o_sample_count, did, vec4f(0.0));
  }

  // Downsample 8x8 -> 1 radiance using groupshared memory
  var weight = select(getLuminanceWeight(radiance), 1.0, (P.resolveFlags & 2u) != 0u);
  radiance *= weight;
  if (!inb || anyNotFinite3(radiance) || weight > 1.0e3) {
    radiance = vec3f(0.0);
    weight = 0.0;
  }
  gtid -= 4;
  workgroupBarrier(); // everyone is done reading the neighborhood before it is overwritten
  wg_radiance[gtid.y][gtid.x] = vec4f(radiance, weight);
  workgroupBarrier();
  for (var i = 2; i <= 8; i = i * 2) {
    let ox = gtid.x * i;
    let oy = gtid.y * i;
    let ix = gtid.x * i + i / 2;
    let iy = gtid.y * i + i / 2;
    if (ix < 8 && iy < 8) {
      let sum = wg_radiance[oy][ox] + wg_radiance[iy][ox] + wg_radiance[oy][ix] + wg_radiance[iy][ix];
      wg_radiance[oy][ox] = sum;
    }
    workgroupBarrier();
  }
  if (gtid.x == 0 && gtid.y == 0) {
    let sum = wg_radiance[0][0];
    let weight_acc = max(sum.w, 1.0e-3);
    textureStore(o_avg_radiance, gdid.xy / 8u, vec4f(sum.xyz / weight_acc, 0.0));
  }
}
`
);
var PREFILTER_WGSL = (
  /* wgsl */
  `
${REFLECTION_PARAMS_WGSL}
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
    textureStore(o_radiance, did, vec4f(resolved_radiance, resolved_radiance.z));
    textureStore(o_variance, did, vec4f(resolved_variance));
  }
}
`
);
var RESOLVE_TEMPORAL_WGSL = (
  /* wgsl */
  `
${REFLECTION_PARAMS_WGSL}
@group(0) @binding(1) var t_normrough: texture_2d<f32>;
@group(0) @binding(2) var t_radiance: texture_2d<f32>;
@group(0) @binding(3) var t_variance: texture_2d<f32>;
@group(0) @binding(4) var t_sample_count: texture_2d<f32>;
@group(0) @binding(5) var t_avg_radiance: texture_2d<f32>;
@group(0) @binding(6) var t_reprojected: texture_2d<f32>;
@group(0) @binding(7) var s_linear: sampler;
@group(0) @binding(8) var o_radiance: texture_storage_2d<rgba16float, write>;
@group(0) @binding(9) var o_variance: texture_storage_2d<r32float, write>;
@group(0) @binding(10) var t_raylength: texture_2d<f32>;
@group(0) @binding(11) var t_hit_source: texture_2d<f32>;

const RADIANCE_THRESHOLD: f32 = 0.0001;
var<workgroup> wg_radiance: array<array<vec3f, 16>, 16>;
var<workgroup> wg_ts: array<array<vec2f, 16>, 16>;  // ray length, hit source (port addition)
var<workgroup> wg_source_mask: atomic<u32>;          // port addition (sourceBit)

fn initializeGroupSharedMemory(did_in: vec2i, gtid: vec2i) {
  let did = did_in - 4;
  let offs = array<vec2i, 4>(vec2i(0, 0), vec2i(8, 0), vec2i(0, 8), vec2i(8, 8));
  for (var i = 0; i < 4; i++) {
    let q = gtid + offs[i];
    wg_radiance[q.y][q.x] = textureLoad(t_radiance, clampPx(did + offs[i]), 0).xyz;
    if ((P.sampleFlags & 4u) != 0u) {
      let p = clampPx(did + offs[i]);
      let code = floor(textureLoad(t_hit_source, p, 0).r + 0.5);
      var t = 0.0;
      if ((P.sampleFlags & 2u) != 0u) { t = rayLengthOrMiss(textureLoad(t_raylength, p, 0).r); }
      wg_ts[q.y][q.x] = vec2f(t, code);
      atomicOr(&wg_source_mask, sourceBit(code));
    }
  }
}

struct Moments { mean: vec3f, variance: vec3f };
fn estimateLocalNeighborhoodInGroup(gtid: vec2i) -> Moments {
  var m = Moments(vec3f(0.0), vec3f(0.0));
  var acc = 0.0;
  for (var j = -LOCAL_NEIGHBORHOOD_RADIUS; j <= LOCAL_NEIGHBORHOOD_RADIUS; j++) {
    for (var i = -LOCAL_NEIGHBORHOOD_RADIUS; i <= LOCAL_NEIGHBORHOOD_RADIUS; i++) {
      let q = gtid + vec2i(i, j);
      let radiance = wg_radiance[q.y][q.x];
      let w = localNeighborhoodKernelWeight(f32(i)) * localNeighborhoodKernelWeight(f32(j));
      acc += w;
      m.mean += radiance * w;
      m.variance += radiance * radiance * w;
    }
  }
  m.mean /= acc;
  m.variance /= acc;
  m.variance = abs(m.variance - m.mean * m.mean);
  return m;
}

// Port addition: the same moments over the neighbours whose samples have affinity with the centre
// (sampleAffinity), and over all of them (FFX's) in the same loop. mixed = some neighbour was
// weighted down (the 8x8 average then mixes sources).
struct AffineMoments { m: Moments, full: Moments, mixed: bool };
fn estimateAffineNeighborhoodInGroup(gtid: vec2i) -> AffineMoments {
  var m = Moments(vec3f(0.0), vec3f(0.0));
  var f = Moments(vec3f(0.0), vec3f(0.0));
  var acc = 0.0;
  var full = 0.0;
  let c = wg_ts[gtid.y][gtid.x];
  for (var j = -LOCAL_NEIGHBORHOOD_RADIUS; j <= LOCAL_NEIGHBORHOOD_RADIUS; j++) {
    for (var i = -LOCAL_NEIGHBORHOOD_RADIUS; i <= LOCAL_NEIGHBORHOOD_RADIUS; i++) {
      let q = gtid + vec2i(i, j);
      let radiance = wg_radiance[q.y][q.x];
      let t = wg_ts[q.y][q.x];
      let k = localNeighborhoodKernelWeight(f32(i)) * localNeighborhoodKernelWeight(f32(j));
      let w = k * sampleAffinity(c.x, c.y, t.x, t.y);
      full += k;
      f.mean += radiance * k;
      f.variance += radiance * radiance * k;
      acc += w;
      m.mean += radiance * w;
      m.variance += radiance * radiance * w;
    }
  }
  m.mean /= acc; // the centre has affinity 1 with itself, so acc > 0
  m.variance /= acc;
  m.variance = abs(m.variance - m.mean * m.mean);
  f.mean /= full;
  f.variance /= full;
  f.variance = abs(f.variance - f.mean * f.mean);
  return AffineMoments(m, f, acc < 0.999 * full);
}

@compute @workgroup_size(8, 8)
fn main(@builtin(local_invocation_id) lid: vec3u, @builtin(global_invocation_id) gdid: vec3u) {
  let did = vec2i(gdid.xy);
  var gtid = vec2i(lid.xy);
  let inb = all(gdid.xy < P.renderSize);
  let pd = clampPx(did);
  let history_clip_weight = P.temporalStabilityFactor;
  if ((P.sampleFlags & 4u) != 0u) {
    if (all(lid.xy == vec2u(0u))) { atomicStore(&wg_source_mask, 0u); }
    workgroupBarrier();
  }
  initializeGroupSharedMemory(did, gtid);
  workgroupBarrier();
  let affine = (P.sampleFlags & 4u) != 0u && groupNeedsAffinity(atomicLoad(&wg_source_mask));
  gtid += 4;
  let radiance = wg_radiance[gtid.y][gtid.x];
  // Port addition (P.resolveFlags bit 1, off by default): FFX writes 0 (output and next frame's history)
  // wherever this frame's prefiltered radiance is black. Where black is a sample (a dark environment, a
  // sparse glossy reflection whose rays all missed this frame), that erases the history: keep going instead.
  if (radiance.x + radiance.y + radiance.z < RADIANCE_THRESHOLD && (P.resolveFlags & 1u) == 0u) {
    if (inb) {
      textureStore(o_radiance, did, vec4f(0.0));
      textureStore(o_variance, did, vec4f(0.0));
    }
    return;
  }
  var new_signal = radiance;
  let roughness = toLinearRoughness(textureLoad(t_normrough, pd, 0).w);
  var new_variance = textureLoad(t_variance, pd, 0).x;
  if (isGlossyReflection(roughness)) {
    let num_samples = textureLoad(t_sample_count, pd, 0).x;
    let uv8 = (vec2f(did) + 0.5) / vec2f(roundUp8(P.renderSize));
    var avg_radiance = textureSampleLevel(t_avg_radiance, s_linear, uv8, 0.0).xyz;
    let old_signal = textureLoad(t_reprojected, pd, 0).xyz;
    var ln: Moments;
    if (!affine) {
      ln = estimateLocalNeighborhoodInGroup(gtid);
    } else {
      // port addition: statistics of the centre's own samples; where the 8x8 average mixes in
      // other ones, their local mean stands in for it
      let a = estimateAffineNeighborhoodInGroup(gtid);
      ln = a.m;
      if (a.mixed) {
        if ((P.sampleFlags & 16u) != 0u) {
          // bit 4: centre the boxes on the centre's own samples, but keep FFX's box width
          let w = sqrt(a.full.variance) + length(a.full.mean - avg_radiance);
          ln = Moments(a.m.mean, w * w);
        }
        avg_radiance = a.m.mean;
      }
    }
    // Clip history based on the current local statistics
    let color_std = (sqrt(ln.variance) + length(ln.mean - avg_radiance)) * history_clip_weight * 1.4;
    ln.mean = mix(ln.mean, avg_radiance, vec3f(0.2));
    let radiance_min = ln.mean - color_std;
    let radiance_max = ln.mean + color_std;
    let clipped_old_signal = clipAABB(radiance_min, radiance_max, old_signal);
    let accumulation_speed = 1.0 / max(num_samples, 1.0);
    let weight = 1.0 - accumulation_speed;
    // Blend with average for small sample count
    new_signal = mix(new_signal, avg_radiance, 1.0 / max(num_samples + 1.0, 1.0));
    // Clip outliers
    {
      let rmin = avg_radiance - color_std;
      let rmax = avg_radiance + color_std;
      new_signal = clipAABB(rmin, rmax, new_signal);
    }
    // Blend with history
    new_signal = mix(new_signal, clipped_old_signal, weight);
    new_variance = mix(computeTemporalVariance(new_signal, clipped_old_signal), new_variance, weight);
    if (anyNotFinite3(new_signal) || notFinite(new_variance)) {
      new_signal = vec3f(0.0);
      new_variance = 0.0;
    }
  }
  if (inb) {
    textureStore(o_radiance, did, vec4f(new_signal, new_signal.z));
    textureStore(o_variance, did, vec4f(new_variance));
  }
}
`
);

// src/reflections.ts
var PARAMS_SIZE2 = 336;
var storageTex2 = () => GPUTextureUsage.STORAGE_BINDING | GPUTextureUsage.TEXTURE_BINDING;
var FfxReflectionDenoiser = class {
  name = "ffx-reflections";
  device;
  opts;
  /**
   * `previous uv = uv + motionVectorScale * guides.motion` (see the option of the
   * same name). Read at every dispatch(), so it can be set between frames.
   */
  motionVectorScale;
  timer;
  width = 0;
  height = 0;
  frame = 0;
  needsReset = true;
  params;
  sampler;
  noHitSource;
  layouts = {};
  pipes = {};
  tiledPipes;
  // created on the first tiled dispatch
  noCount;
  // u32 0xffffffff: tile count when the args are exact
  depth = [];
  normRough = [];
  result = [];
  // rgba16float: temporal result = output + radiance history
  finalVariance = [];
  // r32float
  lastVariance;
  // finalVariance[cur] of the last dispatch
  sampleCount = [];
  // r32float
  avgRadiance = [];
  // rgba16float, ceil(W/8) x ceil(H/8)
  reprojected;
  reprojVariance;
  prefiltered;
  prefilterVariance;
  constructor(device, options = {}) {
    this.device = device;
    this.opts = {
      temporalStabilityFactor: options.temporalStabilityFactor ?? 0.3,
      roughnessThreshold: options.roughnessThreshold ?? 1,
      roughnessIsPerceptual: options.roughnessIsPerceptual ?? true,
      missDistance: options.missDistance,
      currentFrameStatistics: options.currentFrameStatistics ?? true,
      timestamps: options.timestamps ?? true,
      separateHitSources: options.separateHitSources ?? false,
      hitDistanceWeight: options.hitDistanceWeight ?? 0,
      missesMatchAnySource: options.missesMatchAnySource ?? false,
      keepHistoryOnBlack: options.keepHistoryOnBlack ?? false,
      preserveEnergy: options.preserveEnergy ?? true,
      f16Rounding: options.f16Rounding ?? "nearest"
    };
    const mvs = options.motionVectorScale ?? [-0.5, 0.5];
    this.motionVectorScale = [mvs[0], mvs[1]];
    if (this.opts.timestamps && PassTimer.supported(device)) this.timer = new PassTimer(device);
    this.params = device.createBuffer({ size: PARAMS_SIZE2, usage: GPUBufferUsage.UNIFORM | GPUBufferUsage.COPY_DST });
    this.sampler = device.createSampler({ magFilter: "linear", minFilter: "linear", addressModeU: "clamp-to-edge", addressModeV: "clamp-to-edge" });
    this.noHitSource = device.createTexture({ label: "ffx-reflections no hit source", size: [1, 1], format: "r32float", usage: GPUTextureUsage.TEXTURE_BINDING });
    this.createPipelines();
  }
  /** Change the options that need no new resources (the next dispatch uses them). */
  setOptions(options) {
    for (const [k, v] of Object.entries(options)) if (v !== void 0) this.opts[k] = v;
  }
  /** The current options. */
  get options() {
    return { ...this.opts };
  }
  get gpuTimings() {
    return this.timer?.timings;
  }
  /**
   * The temporal variance written by the last dispatch() (r32float, configured size;
   * FFX's `variance` output of resolve_temporal), or undefined before the first
   * dispatch. This is what FFX SSSR's classifier reads as its variance history to
   * trace extra rays where the denoiser is unsure (variance-guided tracing): read it
   * after this frame's dispatch() and before the next one, e.g. in next frame's tracer.
   * The texture alternates between two allocations frame to frame and is replaced on
   * configure(), so fetch it every frame. Read-only: bind it for sampling only.
   * Meaningful only where roughness < roughnessThreshold; it is 0 where the radiance
   * is black, and rougher pixels carry whatever passed through the earlier passes.
   */
  get variance() {
    return this.lastVariance;
  }
  createPipelines() {
    const d = this.device;
    const C = GPUShaderStage.COMPUTE;
    const uni = { binding: 0, visibility: C, buffer: { type: "uniform" } };
    const tex = (binding, sampleType = "unfilterable-float") => ({ binding, visibility: C, texture: { sampleType } });
    const sto = (binding, format) => ({ binding, visibility: C, storageTexture: { access: "write-only", format } });
    const smp = (binding) => ({ binding, visibility: C, sampler: { type: "filtering" } });
    for (const kind of ["depth", "float"]) {
      this.layouts[`prepare_${kind}`] = d.createBindGroupLayout({
        label: `ffx-reflections prepare (${kind})`,
        entries: [uni, tex(1, kind === "depth" ? "depth" : "unfilterable-float"), tex(2), tex(3), sto(4, "r32float"), sto(5, "rgba16float")]
      });
    }
    this.layouts.reproject = d.createBindGroupLayout({
      label: "ffx-reflections reproject",
      entries: [
        uni,
        tex(1),
        tex(2),
        tex(3),
        tex(4),
        tex(5),
        tex(6, "float"),
        tex(7),
        tex(8, "float"),
        tex(9),
        tex(10),
        smp(11),
        sto(12, "rgba16float"),
        sto(13, "r32float"),
        sto(14, "r32float"),
        sto(15, "rgba16float")
      ]
    });
    this.layouts.prefilter = d.createBindGroupLayout({
      label: "ffx-reflections prefilter",
      entries: [uni, tex(1), tex(2), tex(3), tex(4), tex(5, "float"), smp(6), sto(7, "rgba16float"), sto(8, "r32float"), tex(9), tex(10)]
    });
    this.layouts.resolve = d.createBindGroupLayout({
      label: "ffx-reflections resolve_temporal",
      entries: [uni, tex(1), tex(2), tex(3), tex(4), tex(5, "float"), tex(6), smp(7), sto(8, "rgba16float"), sto(9, "r32float"), tex(10), tex(11)]
    });
    this.layouts.tiles = d.createBindGroupLayout({
      label: "ffx-reflections tiles",
      entries: [0, 1].map((binding) => ({ binding, visibility: C, buffer: { type: "read-only-storage" } }))
    });
    const make = (name, code, layout) => {
      this.pipes[name] = d.createComputePipeline({
        label: `ffx-reflections ${name}`,
        layout: d.createPipelineLayout({ bindGroupLayouts: [layout] }),
        compute: { module: d.createShaderModule({ label: `ffx-reflections ${name}`, code: withF16Rounding(code, this.opts.f16Rounding) }), entryPoint: "main" }
      });
    };
    make("prepare_depth", reflectionPrepareWgsl(true), this.layouts.prepare_depth);
    make("prepare_float", reflectionPrepareWgsl(false), this.layouts.prepare_float);
    make("reproject", REPROJECT_WGSL, this.layouts.reproject);
    make("prefilter", PREFILTER_WGSL, this.layouts.prefilter);
    make("resolve", RESOLVE_TEMPORAL_WGSL, this.layouts.resolve);
  }
  createTiledPipelines() {
    const d = this.device;
    const pipes = {};
    for (const [name, code] of [["reproject", REPROJECT_WGSL], ["prefilter", PREFILTER_WGSL], ["resolve", RESOLVE_TEMPORAL_WGSL]]) {
      pipes[name] = d.createComputePipeline({
        label: `ffx-reflections ${name} (tiles)`,
        layout: d.createPipelineLayout({ bindGroupLayouts: [this.layouts[name], this.layouts.tiles] }),
        compute: { module: d.createShaderModule({ label: `ffx-reflections ${name} (tiles)`, code: withF16Rounding(tiledWgsl(code), this.opts.f16Rounding) }), entryPoint: "main" }
      });
    }
    this.noCount = d.createBuffer({ label: "ffx-reflections no tile count", size: 4, usage: GPUBufferUsage.STORAGE, mappedAtCreation: true });
    new Uint32Array(this.noCount.getMappedRange()).fill(4294967295);
    this.noCount.unmap();
    return this.tiledPipes = pipes;
  }
  configure({ width, height }) {
    this.destroyTargets();
    this.width = width;
    this.height = height;
    const d = this.device;
    const RA = GPUTextureUsage.RENDER_ATTACHMENT;
    const tex = (label, format, extra = 0, w = width, h = height) => d.createTexture({ label: `ffx-reflections ${label}`, size: [w, h], format, usage: storageTex2() | RA | extra });
    const pair = (label, format, extra = 0, w = width, h = height) => [tex(`${label}0`, format, extra, w, h), tex(`${label}1`, format, extra, w, h)];
    this.depth = pair("depth", "r32float");
    this.normRough = pair("normal+roughness", "rgba16float");
    this.result = pair("result", "rgba16float", GPUTextureUsage.COPY_SRC);
    this.finalVariance = pair("variance", "r32float");
    this.sampleCount = pair("sample count", "r32float");
    this.avgRadiance = pair("avg radiance", "rgba16float", 0, Math.ceil(width / 8), Math.ceil(height / 8));
    this.reprojected = tex("reprojected radiance", "rgba16float");
    this.reprojVariance = tex("reproject variance", "r32float");
    this.prefiltered = tex("prefiltered radiance", "rgba16float");
    this.prefilterVariance = tex("prefilter variance", "r32float");
    this.needsReset = true;
    this.frame = 0;
  }
  resetHistory() {
    this.needsReset = true;
  }
  dispatch(inputs, guides, camera) {
    if (!this.reprojected) throw new Error("FfxReflectionDenoiser: call configure() before dispatch()");
    if (!guides.roughness) throw new Error("FfxReflectionDenoiser: guides.roughness is required");
    const { width: W, height: H } = this;
    for (const [k, t] of [
      ["radiance", inputs.radiance],
      ["hitDistance", inputs.hitDistance],
      ["depth", guides.depth],
      ["normal", guides.normal],
      ["motion", guides.motion],
      ["roughness", guides.roughness],
      ...inputs.hitSource ? [["hitSource", inputs.hitSource]] : []
    ]) {
      if (t.width !== W || t.height !== H) throw new Error(`FfxReflectionDenoiser: ${k} is ${t.width}x${t.height}, configured ${W}x${H}`);
    }
    const d = this.device;
    const tiles = inputs.tiles;
    if (tiles) {
      for (const k of ["listOffset", "countOffset", "indirectOffset"]) {
        if ((tiles[k] ?? 0) % 4) throw new Error(`FfxReflectionDenoiser: tiles.${k} must be a multiple of 4`);
      }
    }
    const tiledPipes = tiles ? this.tiledPipes ?? this.createTiledPipelines() : void 0;
    const V = mat4(camera.view), Pm = mat4(camera.projection);
    const prevVP = mul(mat4(camera.prevProjection), mat4(camera.prevView));
    const buf = new ArrayBuffer(PARAMS_SIZE2);
    const f = new Float32Array(buf), u32 = new Uint32Array(buf);
    f.set(invert(Pm), 0);
    f.set(invert(V), 16);
    f.set(prevVP, 32);
    u32[48] = W;
    u32[49] = H;
    f[50] = 1 / W;
    f[51] = 1 / H;
    f[52] = this.motionVectorScale[0];
    f[53] = this.motionVectorScale[1];
    f[54] = 1;
    f[55] = 0;
    u32[56] = this.opts.roughnessIsPerceptual ? 1 : 0;
    f[57] = this.opts.temporalStabilityFactor;
    f[58] = this.opts.roughnessThreshold;
    f[59] = this.opts.missDistance ?? camera.far;
    u32[60] = tiles?.count ? (tiles.countOffset ?? 0) / 4 : 0;
    u32[61] = (tiles?.listOffset ?? 0) / 4;
    const sourceOn = this.opts.separateHitSources && !!inputs.hitSource;
    const distanceOn = this.opts.hitDistanceWeight > 0;
    u32[62] = sourceOn || distanceOn ? (sourceOn ? 1 : 0) | (distanceOn ? 2 : 0) | 4 | 16 | (sourceOn && this.opts.missesMatchAnySource ? 8 : 0) : 0;
    f[63] = this.opts.hitDistanceWeight;
    u32[64] = (this.opts.keepHistoryOnBlack ? 1 : 0) | (this.opts.preserveEnergy ? 6 : 0);
    f.set(invert(mat4(camera.prevProjection)), 68);
    d.queue.writeBuffer(this.params, 0, buf);
    const enc = d.createCommandEncoder({ label: "ffx-reflections" });
    if (this.needsReset) {
      for (const t of [
        ...this.sampleCount,
        ...this.avgRadiance,
        this.reprojected,
        ...this.result,
        ...this.finalVariance,
        ...this.depth,
        ...this.normRough
      ]) {
        enc.beginRenderPass({ colorAttachments: [{ view: t.createView(), loadOp: "clear", storeOp: "store", clearValue: [0, 0, 0, 0] }] }).end();
      }
    }
    const cur = this.frame & 1, prev = cur ^ 1;
    const v = (t) => t.createView();
    const kind = isDepthFormat(guides.depth.format) ? "depth" : "float";
    const depthIn = kind === "depth" ? guides.depth.createView({ aspect: "depth-only" }) : guides.depth.createView();
    const P = { binding: 0, resource: { buffer: this.params } };
    const bg = (layout, entries) => d.createBindGroup({
      layout: this.layouts[layout],
      entries: [P, ...entries.map((resource, i) => ({ binding: i + 1, resource }))]
    });
    const groups = [Math.ceil(W / 8), Math.ceil(H / 8)];
    const tilesGroup = tiles && d.createBindGroup({
      layout: this.layouts.tiles,
      entries: [
        { binding: 0, resource: { buffer: tiles.list } },
        { binding: 1, resource: { buffer: tiles.count ?? this.noCount } }
      ]
    });
    const run = (name, pipe, group, tiled = false) => {
      const pass = enc.beginComputePass({ label: `ffx-reflections ${name}`, timestampWrites: this.timer?.pass(name) });
      if (tiled && tiles && tiledPipes) {
        pass.setPipeline(tiledPipes[pipe]);
        pass.setBindGroup(0, group);
        pass.setBindGroup(1, tilesGroup);
        pass.dispatchWorkgroupsIndirect(tiles.indirect, tiles.indirectOffset ?? 0);
      } else {
        pass.setPipeline(this.pipes[pipe]);
        pass.setBindGroup(0, group);
        pass.dispatchWorkgroups(groups[0], groups[1]);
      }
      pass.end();
    };
    const statIdx = this.opts.currentFrameStatistics ? cur : prev;
    this.timer?.begin();
    run("prepare", `prepare_${kind}`, bg(`prepare_${kind}`, [
      depthIn,
      v(guides.normal),
      v(guides.roughness),
      v(this.depth[cur]),
      v(this.normRough[cur])
    ]));
    run("reproject", "reproject", bg("reproject", [
      v(this.depth[cur]),
      v(this.normRough[cur]),
      v(guides.motion),
      v(inputs.radiance),
      v(inputs.hitDistance),
      v(this.result[prev]),
      v(this.depth[prev]),
      v(this.normRough[prev]),
      v(this.finalVariance[prev]),
      v(this.sampleCount[prev]),
      this.sampler,
      v(this.reprojected),
      v(this.reprojVariance),
      v(this.sampleCount[cur]),
      v(this.avgRadiance[cur])
    ]), true);
    run("prefilter", "prefilter", bg("prefilter", [
      v(this.depth[cur]),
      v(this.normRough[cur]),
      v(inputs.radiance),
      v(this.reprojVariance),
      v(this.avgRadiance[statIdx]),
      this.sampler,
      v(this.prefiltered),
      v(this.prefilterVariance),
      v(inputs.hitDistance),
      v(inputs.hitSource ?? this.noHitSource)
    ]), true);
    run("resolve_temporal", "resolve", bg("resolve", [
      v(this.normRough[cur]),
      v(this.prefiltered),
      v(this.prefilterVariance),
      v(this.sampleCount[statIdx]),
      v(this.avgRadiance[statIdx]),
      v(this.reprojected),
      this.sampler,
      v(this.result[cur]),
      v(this.finalVariance[cur]),
      v(inputs.hitDistance),
      v(inputs.hitSource ?? this.noHitSource)
    ]), true);
    const after = this.timer?.end(enc);
    d.queue.submit([enc.finish()]);
    after?.();
    this.needsReset = false;
    this.frame++;
    this.lastVariance = this.finalVariance[cur];
    return this.result[cur];
  }
  destroyTargets() {
    for (const t of [...this.depth, ...this.normRough, ...this.result, ...this.finalVariance, ...this.sampleCount, ...this.avgRadiance]) t.destroy();
    for (const t of [this.reprojected, this.reprojVariance, this.prefiltered, this.prefilterVariance]) t?.destroy();
    this.depth = [];
    this.normRough = [];
    this.result = [];
    this.finalVariance = [];
    this.sampleCount = [];
    this.avgRadiance = [];
    this.lastVariance = void 0;
    this.reprojected = this.reprojVariance = this.prefiltered = this.prefilterVariance = void 0;
  }
  dispose() {
    this.destroyTargets();
    this.params.destroy();
    this.noCount?.destroy();
    this.noHitSource.destroy();
    this.timer?.destroy();
  }
};

// src/shaders/gi1.ts
var GI1_MAX_CHANGE_BOXES = 16;
var GI1_PARAMS_WGSL = (
  /* wgsl */
  `
struct Params {
  // Current inverse view-projection (jittered when the frame is), positions relative to the
  // current eye.
  invViewProj: mat4x4f,
  // Previous frame's inverse view-projection, positions relative to the CURRENT eye.
  prevInvViewProj: mat4x4f,
  // Linear depth from device depth d: -(x * d + y) / (z * d + w), from the inverse projection.
  linearDepth: vec4f,
  renderSize: vec2u,
  inverseRenderSize: vec2f,
  // guides.motion (NDC delta) -> Capsaicin's uv velocity (current - previous, y down).
  motionScale: vec2f,
  // g_ScreenProbesConstants.cell_size: world size per unit distance of about one probe tile.
  cellSize: f32,
  // FLAG_* below.
  flags: u32,
  // Port addition: the history clip's width in standard deviations (0 = off, Capsaicin as is)
  // and the radius of its spatial neighbourhood.
  clipGamma: f32,
  clipRadius: i32,
  // Port addition: changed regions (world boxes relative to the current eye).
  changeCount: u32,
  _pad0: u32,
  changeBoxes: array<vec4f, ${GI1_MAX_CHANGE_BOXES * 2}>,  // min, max pairs
};
@group(0) @binding(0) var<uniform> P: Params;

const FLAG_HISTORY_VALID: u32 = 1u;
const FLAG_HINT_IN_ALPHA: u32 = 2u;
const FLAG_REVERSED_DEPTH: u32 = 4u;
const FLAG_NORMALS_UNORM: u32 = 8u;
const FLAG_ALL_CHANGED: u32 = 16u;

// gi_denoiser.hlsl:26
const kGIDenoiser_MaxBlurMask: f32 = 8.0;
// Port addition (changeReset): the history kept inside a changed region, in samples.
const CHANGED_HISTORY_SAMPLES: f32 = 3.0;
// Port addition (historyClamp): the short history's length in samples.
const SHORT_HISTORY_SAMPLES: f32 = 4.0;
const LARGEST_HALF: f32 = 65504.0;

fn luminance(color: vec3f) -> f32 {
  return dot(color, vec3f(0.2126, 0.7152, 0.0722)); // math/color.hlsl:34-37
}

// transformPointProjection(uv, depth, transform) (math/transform.hlsl:94-113).
fn transformPointProjection(uv: vec2f, depth: f32, transform: mat4x4f) -> vec3f {
  let ret = transform * vec4f(2.0 * vec2f(uv.x, 1.0 - uv.y) - 1.0, depth, 1.0);
  return ret.xyz / ret.w;
}

// View-space distance along the view axis (toLinearDepth's role).
fn linearDepth(depth: f32) -> f32 {
  return -(P.linearDepth.x * depth + P.linearDepth.y) / (P.linearDepth.z * depth + P.linearDepth.w);
}

fn clampTexel(st: vec2f) -> vec2i {
  return clamp(vec2i(floor(st * vec2f(P.renderSize))), vec2i(0), vec2i(P.renderSize) - 1);
}

fn atFarPlane(depth: f32) -> bool {
  return select(depth >= 1.0, depth <= 0.0, (P.flags & FLAG_REVERSED_DEPTH) != 0u);
}

// NaN or infinity, by the bits: WGSL lets compilers assume finite maths, so x != x can fold away.
fn isFinite(x: f32) -> bool {
  return (bitcast<u32>(x) & 0x7f800000u) != 0x7f800000u;
}
fn isFinite3(v: vec3f) -> bool {
  return isFinite(v.x) && isFinite(v.y) && isFinite(v.z);
}

// GIDenoiser_RemoveNaNs (gi_denoiser.hlsl:64-91): squashes, saturates and unsquashes, so a NaN
// or infinite value comes out finite (at most 1e4). The non-finite case is explicit (0, what
// HLSL's saturate(NaN) gives) rather than left to saturate.
fn removeNaNs1(c: f32) -> f32 {
  var color = c / (1.0 + c);
  color = select(0.0, color, isFinite(color));
  color = saturate(color);
  return color / max(1.0 - color, 1e-4);
}
fn removeNaNs3(c: vec3f) -> vec3f {
  return vec3f(removeNaNs1(c.x), removeNaNs1(c.y), removeNaNs1(c.z));
}

// The half nearest to value, a tie to the even one (pmndrs/gi's rcNearestHalf, MIT): written
// before every half store, since stores and pack2x16float truncate on some GPUs.
fn nearestHalf(value: f32) -> f32 {
  let clamped = clamp(value, -LARGEST_HALF, LARGEST_HALF);
  let bits = pack2x16float(vec2f(clamped, 0.0)) & 0xffffu;
  let magnitude = abs(clamped);
  let packedMagnitude = abs(unpack2x16float(bits).x);
  if (magnitude == packedMagnitude) {
    return unpack2x16float(bits).x;
  }
  var lower = bits;
  var upper = bits + 1u;
  if (packedMagnitude > magnitude) {
    lower = bits - 1u;
    upper = bits;
  } else if ((bits & 0x7fffu) >= 0x7bffu) {
    return unpack2x16float(bits).x;
  }
  let below = magnitude - abs(unpack2x16float(lower).x);
  let above = abs(unpack2x16float(upper).x) - magnitude;
  let upperIsEven = (upper & 1u) == 0u;
  return unpack2x16float(select(lower, upper, above < below || (above == below && upperIsEven))).x;
}
fn nearestHalf4(v: vec4f) -> vec4f {
  return vec4f(nearestHalf(v.x), nearestHalf(v.y), nearestHalf(v.z), nearestHalf(v.w));
}
`
);
function guidesWgsl(depthIsDepthFormat, first) {
  return (
    /* wgsl */
    `
@group(0) @binding(${first}) var depthBuffer: ${depthIsDepthFormat ? "texture_depth_2d" : "texture_2d<f32>"};  // g_DepthBuffer
@group(0) @binding(${first + 1}) var shadingNormalBuffer: texture_2d<f32>;  // g_ShadingNormalBuffer

fn loadDepth(p: vec2u) -> f32 {
  return ${depthIsDepthFormat ? "textureLoad(depthBuffer, p, 0)" : "textureLoad(depthBuffer, p, 0).x"};
}

// The signed shading normal, zero on the sky (Capsaicin decodes its unorm normal as 2n - 1).
fn loadNormal(p: vec2u) -> vec3f {
  var normal = textureLoad(shadingNormalBuffer, p, 0).xyz;
  if (dot(normal, normal) == 0.0 || atFarPlane(loadDepth(p))) {
    return vec3f(0.0);
  }
  if ((P.flags & FLAG_NORMALS_UNORM) != 0u) {
    normal = 2.0 * normal - 1.0;
  }
  return normal;
}
`
  );
}
function gi1KeepWgsl(depthIsDepthFormat) {
  return (
    /* wgsl */
    `
${GI1_PARAMS_WGSL}
${guidesWgsl(depthIsDepthFormat, 1)}
@group(0) @binding(3) var depthOut: texture_storage_2d<r32float, write>;
@group(0) @binding(4) var normalOut: texture_storage_2d<rgba16float, write>;

@compute @workgroup_size(8, 8, 1)
fn main(@builtin(global_invocation_id) did: vec3u) {
  if (any(did.xy >= P.renderSize)) {
    return; // out of bounds
  }
  textureStore(depthOut, did.xy, vec4f(loadDepth(did.xy), 0.0, 0.0, 0.0));
  textureStore(normalOut, did.xy, vec4f(loadNormal(did.xy), 0.0));
}
`
  );
}
function gi1ReprojectWgsl(depthIsDepthFormat) {
  return (
    /* wgsl */
    `
${GI1_PARAMS_WGSL}
// g_GIDenoiser_ColorBuffer as InterpolateScreenProbes left it: irradiance, hint in alpha.
@group(0) @binding(1) var colorIn: texture_2d<f32>;
${guidesWgsl(depthIsDepthFormat, 2)}
@group(0) @binding(4) var velocityBuffer: texture_2d<f32>;           // g_VelocityBuffer (guides.motion)
@group(0) @binding(5) var previousColorBuffer: texture_2d<f32>;      // g_GIDenoiser_PreviousColorBuffer
@group(0) @binding(6) var previousDepthBuffer: texture_2d<f32>;      // g_PreviousDepthBuffer
@group(0) @binding(7) var previousDetailsBuffer: texture_2d<f32>;    // g_PreviousDetailsBuffer (previous normal)
@group(0) @binding(8) var previousDeltaMaskBuffer: texture_2d<u32>;  // g_GIDenoiser_PreviousColorDeltaBuffer (low half)
@group(0) @binding(9) var previousShortBuffer: texture_2d<f32>;      // port addition: short history
@group(0) @binding(10) var colorBuffer: texture_storage_2d<rgba16float, write>;  // g_GIDenoiser_ColorBuffer
@group(0) @binding(11) var shortBuffer: texture_storage_2d<rgba16float, write>;  // port addition
@group(0) @binding(12) var deltaMaskBuffer: texture_storage_2d<r32uint, write>;  // colour delta | blur mask << 16

// R8_SNORM's conversion (round to nearest /127), so the radius FilterGI reads is Capsaicin's.
fn snorm8(value: f32) -> f32 {
  return round(clamp(value, -1.0, 1.0) * 127.0) / 127.0;
}

fn toYCoCg(c: vec3f) -> vec3f {
  return vec3f(dot(c, vec3f(0.25, 0.5, 0.25)), dot(c, vec3f(0.5, 0.0, -0.5)), dot(c, vec3f(-0.25, 0.5, -0.25)));
}
fn fromYCoCg(c: vec3f) -> vec3f {
  return vec3f(c.x + c.y - c.z, c.x + c.z, c.x - c.y - c.z);
}

// Port addition: is this point (relative to the current eye) inside a changed region?
fn inChangedRegion(world: vec3f) -> bool {
  if ((P.flags & FLAG_ALL_CHANGED) != 0u) {
    return true;
  }
  for (var i = 0u; i < P.changeCount; i++) {
    if (all(world >= P.changeBoxes[2u * i].xyz) && all(world <= P.changeBoxes[2u * i + 1u].xyz)) {
      return true;
    }
  }
  return false;
}

// Port addition: the spatial standard deviation of this frame's input around the pixel, per
// YCoCg channel. Sky pixels, non-finite samples and, with the hint, samples not to keep are
// left out.
fn spatialSigma(did: vec2u) -> vec3f {
  var m1 = vec3f(0.0);
  var m2 = vec3f(0.0);
  var n = 0.0;
  let hint = (P.flags & FLAG_HINT_IN_ALPHA) != 0u;
  for (var dy = -P.clipRadius; dy <= P.clipRadius; dy++) {
    for (var dx = -P.clipRadius; dx <= P.clipRadius; dx++) {
      let p = vec2u(clamp(vec2i(did) + vec2i(dx, dy), vec2i(0), vec2i(P.renderSize) - 1));
      let c = textureLoad(colorIn, p, 0);
      let normal = loadNormal(p);
      if (dot(normal, normal) == 0.0 || (hint && c.w <= 0.0) || !isFinite3(c.xyz)) {
        continue;
      }
      let y = toYCoCg(c.xyz);
      m1 += y;
      m2 += y * y;
      n += 1.0;
    }
  }
  if (n == 0.0) {
    return vec3f(0.0);
  }
  let mean = m1 / n;
  return sqrt(max(m2 / n - mean * mean, vec3f(0.0)));
}

// Port addition: a colour clipped toward the box around centre (YCoCg), Playdead's ClipAABB
// toward the centre as FFX reflections' resolve does.
fn clipToBox(value: vec3f, centre: vec3f, extent: vec3f) -> vec3f {
  let v = toYCoCg(value) - centre;
  let units = abs(v / max(extent, vec3f(1e-7)));
  let largest = max(units.x, max(units.y, units.z));
  if (largest <= 1.0) {
    return value;
  }
  return fromYCoCg(centre + v / largest);
}

@compute @workgroup_size(8, 8, 1)
fn main(@builtin(global_invocation_id) id: vec3u) {
  let did = id.xy;
  if (any(did >= P.renderSize)) {
    return; // out of bounds
  }

  var color = textureLoad(colorIn, did, 0);
  if ((P.flags & FLAG_HINT_IN_ALPHA) == 0u) {
    color.w = 1.0; // no hint: every pixel is a sample to keep
  }
  if (!isFinite3(color.xyz)) {
    color = vec4f(0.0); // port: a non-finite sample is not kept
  }
  var lighting = vec4f(0.0);
  var shortHistory = vec4f(0.0); // port addition: rgb mean of about 4 samples, a: luminance variance
  let normal = loadNormal(did);

  var alpha_blend = 1.0;
  var color_delta = 0.0;
  var weight = 0.0;
  var changed = false;
  let bufferDimensions = vec2f(P.renderSize);
  let uv = (vec2f(did) + 0.5) / bufferDimensions;
  let is_sky_pixel = dot(normal, normal) == 0.0;
  let historyValid = (P.flags & FLAG_HISTORY_VALID) != 0u;

  if (!is_sky_pixel) {
    let velocity = textureLoad(velocityBuffer, did, 0).xy * P.motionScale;
    let previous_uv = uv - velocity;

    let depth = loadDepth(did);

    if (all(previous_uv > vec2f(0.0)) && all(previous_uv < vec2f(1.0))) {
      let world = transformPointProjection(uv, depth, P.invViewProj);
      var cell_size = length(world) * P.cellSize; // distance(g_Eye, world), the eye at the origin
      changed = inChangedRegion(world);

      // pow(t, 6.0) as products: WGSL's pow is exp2(y * log2(x)), undefined at x = 0 (facing the camera).
      let grazing = 1.0 - max(dot(normalize(-world), normalize(normal)), 0.0);
      let grazing3 = grazing * grazing * grazing;
      cell_size *= mix(1.0, 5.0, grazing3 * grazing3);

      let texel_size = P.inverseRenderSize;

      let kOneOverSqrtOfTwo = 0.707107;

      for (var y = -1.0; y <= 1.0; y += 1.0) {
        for (var x = -1.0; x <= 1.0; x += 1.0) {
          let st = previous_uv + vec2f(x, y) * texel_size;
          let texel = clampTexel(st);
          let c = textureLoad(previousColorBuffer, texel, 0);
          let previous_normal = textureLoad(previousDetailsBuffer, texel, 0).xyz;
          let previous_depth = textureLoad(previousDepthBuffer, texel, 0).x;

          // Port: with no history (first frame, after resetHistory) every sample is invalid, as
          // Capsaicin's freshly zeroed buffers are; a caller's previous depth at the far plane is sky.
          if (!historyValid || c.w < 1.0 || dot(previous_normal, previous_normal) == 0.0 || atFarPlane(previous_depth)) {
            continue; // skip invalid sample(s)
          }

          let previous_world = transformPointProjection(st, previous_depth, P.prevInvViewProj);

          if (distance(world, previous_world) < cell_size && dot(normal, previous_normal) > 0.95) {
            let subpixel_dist = distance(floor(st * bufferDimensions) + 0.5, previous_uv * bufferDimensions);
            let w = saturate(1.0 - subpixel_dist * kOneOverSqrtOfTwo);

            color_delta += w * unpack2x16float(textureLoad(previousDeltaMaskBuffer, texel, 0).x).x;
            lighting += w * c;
            shortHistory += w * textureLoad(previousShortBuffer, texel, 0);
            weight += w;
          }
        }
      }

      if (weight > 0.0) {
        let s = sign(color_delta);
        color_delta = removeNaNs1(abs(color_delta) / weight);
        color_delta *= s; // restore delta

        // Capsaicin: lighting = GIDenoiser_RemoveNaNs(lighting / weight), which caps the sum.
        // Port: the same on the count and on the mean (see the port notes).
        let count = removeNaNs1(lighting.w / weight);
        let mean = removeNaNs3(lighting.xyz / weight / max(count, 1.0));
        lighting = vec4f(mean * max(count, 1.0), count);
        shortHistory = vec4f(removeNaNs3(shortHistory.xyz / weight), removeNaNs1(shortHistory.w / weight));
      }

      if (color.w > 0.0) {
        let lumaA = luminance(color.xyz);
        // Capsaicin's delta, on the unclipped history, so the history length still adapts.
        let lumaB = luminance(lighting.xyz / max(lighting.w, 1.0));

        color_delta = mix(color_delta, lumaA - lumaB, 1.0 / 8.0); // smoothed delta
        alpha_blend = saturate(1.0 - abs(color_delta) / max(lumaB, 1e-4));
      }
    }
  }

  let blur_mask = select(-1.0, max(kGIDenoiser_MaxBlurMask - lighting.w, 0.0), !is_sky_pixel);

  // Port addition (changeReset): inside a changed region, keep at most 3 samples so the new
  // one weighs a quarter, and cap the history at Capsaicin's 4 (alpha_blend 0).
  if (changed && weight > 0.0) {
    alpha_blend = 0.0;
    if (lighting.w > CHANGED_HISTORY_SAMPLES) {
      lighting *= CHANGED_HISTORY_SAMPLES / lighting.w;
    }
  }

  // Port addition (historyClamp): the short history takes this frame's sample (a running mean
  // over at most 4, its luminance variance updated the exponential Welford way: storing the
  // variance itself, not E[l\xB2], keeps it exact in a half where E[l\xB2] - E[l]\xB2 would cancel),
  // then bounds the long history's mean.
  if (color.w > 0.0) {
    if (weight > 0.0) {
      let a = 1.0 / min(max(lighting.w, 0.0) + 1.0, SHORT_HISTORY_SAMPLES);
      let lumaDelta = luminance(color.xyz) - luminance(shortHistory.xyz);
      let variance = (1.0 - a) * (shortHistory.w + a * lumaDelta * lumaDelta);
      shortHistory = vec4f(mix(shortHistory.xyz, color.xyz, a), variance);
    } else {
      shortHistory = vec4f(color.xyz, 0.0);
    }
  } else if (weight == 0.0) {
    shortHistory = vec4f(color.xyz, 0.0); // a fallback sample, shown but not kept
  }
  if (P.clipGamma > 0.0 && weight > 0.0 && !is_sky_pixel) {
    // The box's half width: the short mean's standard error (its samples' deviation over
    // sqrt(4)) once the history holds 4 samples; before that the input's spatial deviation
    // too, since a young short history says little. (A spatial deviation on a mature pixel
    // would widen the box on every gradient, a contact shadow's edge, and keep the trail.)
    let temporalSigma = sqrt(max(shortHistory.w, 0.0));
    let mature = lighting.w >= SHORT_HISTORY_SAMPLES;
    let sigma = select(max(spatialSigma(did), vec3f(temporalSigma)), vec3f(temporalSigma / sqrt(SHORT_HISTORY_SAMPLES)), mature);
    let extent = P.clipGamma * sigma;
    let count = max(lighting.w, 1.0);
    lighting = vec4f(clipToBox(lighting.xyz / count, toYCoCg(shortHistory.xyz), extent) * count, lighting.w);
  }

  if (color.w > 0.0 || lighting.w < 1.0) { // append new sample
    lighting += vec4f(color.xyz, select(-1.0, 1.0, color.w > 0.0));
  }

  let vignette_uv = uv * (1.0 - uv.yx);
  let vignette = sqrt(sqrt(15.0 * vignette_uv.x * vignette_uv.y)); // pow(x, 0.25)
  let max_sample_count = max(mix(4.0, 8.0 * min(abs(lighting.w), kGIDenoiser_MaxBlurMask), alpha_blend) * vignette, 1.0);

  if (lighting.w > max_sample_count) { // evict old samples from the history
    lighting *= (max_sample_count / lighting.w);
  }

  let mask = nearestHalf(snorm8(blur_mask / kGIDenoiser_MaxBlurMask));
  textureStore(deltaMaskBuffer, did, vec4u(pack2x16float(vec2f(nearestHalf(color_delta), mask)), 0u, 0u, 0u));
  textureStore(colorBuffer, did, nearestHalf4(lighting));
  textureStore(shortBuffer, did, nearestHalf4(shortHistory));
}
`
  );
}
function gi1FilterWgsl(vertical, depthIsDepthFormat) {
  return (
    /* wgsl */
    `
${GI1_PARAMS_WGSL}
@group(0) @binding(1) var previousColorBuffer: texture_2d<f32>; // this pass's input (Capsaicin's naming)
@group(0) @binding(2) var deltaMaskBuffer: texture_2d<u32>;     // the blur mask in the high half
${guidesWgsl(depthIsDepthFormat, 3)}
@group(0) @binding(5) var colorBuffer: texture_storage_2d<rgba16float, write>;
${vertical ? "@group(0) @binding(6) var irradianceBuffer: texture_storage_2d<rgba16float, write>;" : ""}

const blurDirection = vec2i(${vertical ? "0, 1" : "1, 0"}); // g_BlurDirection

// GIDenoiser_GetBlurRadius (gi_denoiser.hlsl:42-54).
fn getBlurRadius(pos: vec2u) -> i32 {
  var blur_radius = 0;
  let blur_mask = unpack2x16float(textureLoad(deltaMaskBuffer, pos, 0).x).y * kGIDenoiser_MaxBlurMask;

  if (blur_mask > 0.0) {
    blur_radius = i32(max(blur_mask, 1.0) + 0.5);
  }

  return blur_radius;
}

@compute @workgroup_size(8, 8, 1)
fn main(@builtin(global_invocation_id) id: vec3u) {
  let did = id.xy;
  if (any(did >= P.renderSize)) {
    return; // out of bounds
  }

  var lighting = textureLoad(previousColorBuffer, did, 0);
  let blur_radius = getBlurRadius(did);

  if (blur_radius > 0) {
    var weight = 1.0;
    var color = lighting.xyz / max(lighting.w, 1.0);

    let center_depth = linearDepth(loadDepth(did));
    let center_normal = loadNormal(did);

    for (var r = -blur_radius; r <= blur_radius; r++) {
      let pos = vec2u(clamp(vec2i(did) + r * blurDirection, vec2i(0), vec2i(P.renderSize) - 1));
      let c = textureLoad(previousColorBuffer, pos, 0);

      if (c.w > 0.0) {
        let depth = linearDepth(loadDepth(pos));
        let normal = loadNormal(pos);

        let depth_diff = 1.0 - (center_depth / depth);
        let depth_factor = exp2(-select(2e1, 2e2, lighting.w > 0.0) * abs(depth_diff));
        var normal_factor = max(dot(normal, center_normal), 0.0);
        normal_factor *= normal_factor;
        normal_factor *= normal_factor;

        let w = depth_factor * select(1.0, normal_factor, lighting.w > 0.0);

        color += w * (c.xyz / max(c.w, 1.0));
        weight += w;
      }
    }

    lighting = vec4f((color / weight) * max(lighting.w, 1.0), lighting.w);
  }
${vertical ? `
  textureStore(irradianceBuffer, did, nearestHalf4(vec4f(lighting.xyz / max(lighting.w, 1.0), 1.0)));` : ""}

  textureStore(colorBuffer, did, nearestHalf4(lighting));
}
`
  );
}

// src/gi1.ts
var PARAMS_SIZE3 = 768;
var WORKGROUP = 8;
var storageTex3 = () => GPUTextureUsage.STORAGE_BINDING | GPUTextureUsage.TEXTURE_BINDING;
function translation(x, y, z) {
  const m = new Float32Array(16);
  m[0] = m[5] = m[10] = m[15] = 1;
  m[12] = x;
  m[13] = y;
  m[14] = z;
  return m;
}
function mul64(a, b) {
  const o = new Array(16).fill(0);
  for (let c = 0; c < 4; c++) {
    for (let r = 0; r < 4; r++) {
      let s = 0;
      for (let k = 0; k < 4; k++) s += a[k * 4 + r] * b[c * 4 + k];
      o[c * 4 + r] = s;
    }
  }
  return o;
}
var Gi1Denoiser = class {
  name = "gi1";
  device;
  opts;
  timer;
  width = 0;
  height = 0;
  frame = 0;
  needsReset = true;
  /** The sub-pixel jitter of the previous frame (pixels), for its inverse view-projection. */
  prevJitter = [0, 0];
  /** Changed regions still within `changeFrames`, with the frame they were reported. */
  recentChanges = [];
  /** A global change keeps every pixel's history short until this frame (inclusive). */
  everythingChangedUntil = -1;
  /** Whether the previous frame's depth / normal came from the denoiser's own copies. */
  usedOwnCopies = null;
  params;
  layouts = {};
  pipes = {};
  color = [];
  shortHistory = [];
  deltaMask = [];
  keptDepth;
  keptNormal;
  output;
  constructor(device, options = {}) {
    this.device = device;
    this.opts = {
      probeSize: options.probeSize ?? 8,
      hintInAlpha: options.hintInAlpha ?? false,
      normalEncoding: options.normalEncoding ?? "signed",
      timestamps: options.timestamps ?? true,
      historyClamp: options.historyClamp ?? "neighbourhood",
      historyClip: options.historyClip ?? 2,
      historyClipRadius: options.historyClipRadius ?? 1,
      changeReset: options.changeReset ?? true,
      changeFrames: options.changeFrames ?? 8
    };
    if (this.opts.timestamps && PassTimer.supported(device)) this.timer = new PassTimer(device);
    this.params = device.createBuffer({ label: "gi1 params", size: PARAMS_SIZE3, usage: GPUBufferUsage.UNIFORM | GPUBufferUsage.COPY_DST });
    this.createPipelines();
  }
  get gpuTimings() {
    return this.timer?.timings;
  }
  // The options below can change between frames.
  set historyClamp(value) {
    this.opts.historyClamp = value;
  }
  get historyClamp() {
    return this.opts.historyClamp;
  }
  set historyClip(value) {
    this.opts.historyClip = value;
  }
  get historyClip() {
    return this.opts.historyClip;
  }
  set historyClipRadius(value) {
    this.opts.historyClipRadius = value;
  }
  get historyClipRadius() {
    return this.opts.historyClipRadius;
  }
  set changeReset(value) {
    this.opts.changeReset = value;
  }
  get changeReset() {
    return this.opts.changeReset;
  }
  set changeFrames(value) {
    this.opts.changeFrames = value;
  }
  get changeFrames() {
    return this.opts.changeFrames;
  }
  set normalEncoding(value) {
    this.opts.normalEncoding = value;
  }
  get normalEncoding() {
    return this.opts.normalEncoding;
  }
  set hintInAlpha(value) {
    this.opts.hintInAlpha = value;
  }
  get hintInAlpha() {
    return this.opts.hintInAlpha;
  }
  /**
   * The latest frame's colour delta and blur mask (r32uint: pack2x16float(delta, mask), the
   * mask being the snorm8 values Capsaicin's R8_SNORM holds: blur radius / 8, -1/8 on the sky).
   * Internal; exposed for tests and debug views.
   */
  get debugDeltaMask() {
    return this.deltaMask[this.frame - 1 & 1];
  }
  /** GPU bytes held now (the previous depth / normal copies only once the denoiser keeps its own). */
  get memoryBytes() {
    const textures = [...this.color, ...this.shortHistory, ...this.deltaMask, this.keptDepth, this.keptNormal, this.output];
    const bytesPerPixel = { rgba16float: 8, r32uint: 4, r32float: 4 };
    return textures.reduce((sum, t) => sum + (t ? t.width * t.height * (bytesPerPixel[t.format] ?? 0) : 0), 0);
  }
  createPipelines() {
    const d = this.device;
    const C = GPUShaderStage.COMPUTE;
    const uni = { binding: 0, visibility: C, buffer: { type: "uniform" } };
    const tex = (binding, sampleType = "unfilterable-float") => ({ binding, visibility: C, texture: { sampleType } });
    const sto = (binding, format) => ({ binding, visibility: C, storageTexture: { access: "write-only", format } });
    const make = (name, code, layout) => {
      this.pipes[name] = d.createComputePipeline({
        label: `gi1 ${name}`,
        layout: d.createPipelineLayout({ bindGroupLayouts: [layout] }),
        compute: { module: d.createShaderModule({ label: `gi1 ${name}`, code }), entryPoint: "main" }
      });
    };
    for (const kind of ["depth", "float"]) {
      const isDepth = kind === "depth";
      const depth = (binding) => tex(binding, isDepth ? "depth" : "unfilterable-float");
      const layout = (name, entries) => {
        const l = d.createBindGroupLayout({ label: `gi1 ${name} (${kind})`, entries: [uni, ...entries] });
        this.layouts[`${name}_${kind}`] = l;
        return l;
      };
      make(`reproject_${kind}`, gi1ReprojectWgsl(isDepth), layout("reproject", [
        tex(1),
        depth(2),
        tex(3),
        tex(4),
        tex(5),
        tex(6),
        tex(7),
        tex(8, "uint"),
        tex(9),
        sto(10, "rgba16float"),
        sto(11, "rgba16float"),
        sto(12, "r32uint")
      ]));
      make(`filter_x_${kind}`, gi1FilterWgsl(false, isDepth), layout("filter_x", [
        tex(1),
        tex(2, "uint"),
        depth(3),
        tex(4),
        sto(5, "rgba16float")
      ]));
      make(`filter_y_${kind}`, gi1FilterWgsl(true, isDepth), layout("filter_y", [
        tex(1),
        tex(2, "uint"),
        depth(3),
        tex(4),
        sto(5, "rgba16float"),
        sto(6, "rgba16float")
      ]));
      make(`keep_${kind}`, gi1KeepWgsl(isDepth), layout("keep", [depth(1), tex(2), sto(3, "r32float"), sto(4, "rgba16float")]));
    }
  }
  configure({ width, height }) {
    this.destroyTargets();
    this.width = width;
    this.height = height;
    const d = this.device;
    const tex = (label, format, extra = 0) => d.createTexture({ label: `gi1 ${label}`, size: [width, height], format, usage: storageTex3() | extra });
    this.color = [tex("color0", "rgba16float"), tex("color1", "rgba16float")];
    this.shortHistory = [tex("short0", "rgba16float"), tex("short1", "rgba16float")];
    const copySrc = GPUTextureUsage.COPY_SRC;
    this.deltaMask = [tex("deltaMask0", "r32uint", copySrc), tex("deltaMask1", "r32uint", copySrc)];
    this.output = tex("output", "rgba16float", copySrc);
    this.needsReset = true;
    this.frame = 0;
    this.usedOwnCopies = null;
  }
  /** Drops all history at the next frame (a cut). Scene changes use `changedRegions` instead. */
  resetHistory() {
    this.needsReset = true;
    this.recentChanges = [];
    this.everythingChangedUntil = -1;
  }
  dispatch(inputs, guides, camera) {
    const enc = this.device.createCommandEncoder({ label: "gi1" });
    this.timer?.begin();
    const output = this.record(enc, inputs, guides, camera, this.timer);
    const after = this.timer?.end(enc);
    this.device.queue.submit([enc.finish()]);
    after?.();
    return output;
  }
  /**
   * One frame recorded into the caller's encoder (see TemporalDenoiser.encode). The frame's
   * constants go to one uniform buffer through `queue.writeBuffer`, so encode one frame per
   * instance before each submit: a second `encode` on the same instance before the submit
   * overwrites the first one's constants.
   */
  encode(encoder, inputs, guides, camera) {
    return this.record(encoder, inputs, guides, camera, void 0);
  }
  /** This frame's soft-reset regions: the boxes reported in the last `changeFrames` frames, or everything. */
  changesFor(regions) {
    const frame = this.frame;
    const keep = Math.max(1, Math.round(this.opts.changeFrames));
    if (!this.opts.changeReset) {
      this.recentChanges = [];
      this.everythingChangedUntil = -1;
      return { everything: false, boxes: [] };
    }
    if (regions === "everything") this.everythingChangedUntil = frame + keep - 1;
    else if (regions) for (const box of regions) this.recentChanges.push({ box, frame });
    this.recentChanges = this.recentChanges.filter((change) => change.frame > frame - keep);
    const everything = frame <= this.everythingChangedUntil || this.recentChanges.length > GI1_MAX_CHANGE_BOXES;
    return { everything, boxes: everything ? [] : this.recentChanges.map((change) => change.box) };
  }
  record(enc, inputs, guides, camera, timer) {
    if (!this.output) throw new Error("Gi1Denoiser: call configure() before dispatch()");
    const { width: W, height: H } = this;
    const sized = [
      ["radiance", inputs.radiance],
      ["depth", guides.depth],
      ["normal", guides.normal],
      ["motion", guides.motion],
      ["previousDepth", guides.previousDepth],
      ["previousNormal", guides.previousNormal]
    ];
    for (const [k, t] of sized) {
      if (t && (t.width !== W || t.height !== H)) throw new Error(`Gi1Denoiser: ${k} is ${t.width}x${t.height}, configured ${W}x${H}`);
    }
    if (!guides.previousDepth !== !guides.previousNormal) {
      throw new Error("Gi1Denoiser: give both guides.previousDepth and guides.previousNormal, or neither");
    }
    if (guides.previousDepth && isDepthFormat(guides.previousDepth.format)) {
      throw new Error("Gi1Denoiser: guides.previousDepth must be a float colour texture (r32float), not a depth format");
    }
    const d = this.device;
    const ownCopies = !guides.previousDepth;
    if (ownCopies && !this.keptDepth) {
      const tex = (label, format) => d.createTexture({ label: `gi1 ${label}`, size: [W, H], format, usage: storageTex3() });
      this.keptDepth = tex("previous depth", "r32float");
      this.keptNormal = tex("previous normal", "rgba16float");
    }
    if (ownCopies && this.usedOwnCopies === false) this.needsReset = true;
    const changes = this.changesFor(inputs.changedRegions);
    const historyValid = !this.needsReset;
    const jitter = camera.jitter ?? [0, 0];
    const jitterMatrix = (j) => translation(-2 * j[0] / W, 2 * j[1] / H, 0);
    const V = mat4(camera.view), Vp = mat4(camera.prevView);
    const eye = camera.position ?? eyeFromView(V);
    const toEye = translation(eye[0], eye[1], eye[2]);
    const viewProj = mul64(mul64(jitterMatrix(jitter), camera.projection), mul64(V, toEye));
    const prevViewProj = mul64(mul64(jitterMatrix(this.prevJitter), camera.prevProjection), mul64(Vp, toEye));
    const invViewProj = invert(Float32Array.from(viewProj));
    const prevInvViewProj = invert(Float32Array.from(prevViewProj));
    const projInv = invert(mat4(camera.projection));
    const fovY = 2 * Math.atan(1 / camera.projection[5]);
    const cellSize = Math.tan(fovY * this.opts.probeSize * Math.max(1 / H, H / (W * W)));
    const buf = new ArrayBuffer(PARAMS_SIZE3);
    const f = new Float32Array(buf), u32 = new Uint32Array(buf);
    f.set(invViewProj, 0);
    f.set(prevInvViewProj, 16);
    f[32] = projInv[10];
    f[33] = projInv[14];
    f[34] = projInv[11];
    f[35] = projInv[15];
    u32[36] = W;
    u32[37] = H;
    f[38] = 1 / W;
    f[39] = 1 / H;
    f[40] = 0.5;
    f[41] = -0.5;
    f[42] = cellSize;
    u32[43] = (historyValid ? 1 : 0) | (this.opts.hintInAlpha ? 2 : 0) | (camera.reversedDepth ? 4 : 0) | (this.opts.normalEncoding === "unorm" ? 8 : 0) | (changes.everything ? 16 : 0);
    f[44] = this.opts.historyClamp === "neighbourhood" ? this.opts.historyClip : 0;
    new Int32Array(buf)[45] = Math.max(0, Math.round(this.opts.historyClipRadius));
    u32[46] = changes.boxes.length;
    changes.boxes.forEach((box, i) => {
      f.set([box.min[0] - eye[0], box.min[1] - eye[1], box.min[2] - eye[2], 0], 48 + i * 8);
      f.set([box.max[0] - eye[0], box.max[1] - eye[1], box.max[2] - eye[2], 0], 52 + i * 8);
    });
    d.queue.writeBuffer(this.params, 0, buf);
    const cur = this.frame & 1, prev = cur ^ 1;
    const v = (t) => t.createView();
    const kind = isDepthFormat(guides.depth.format) ? "depth" : "float";
    const depthIn = kind === "depth" ? guides.depth.createView({ aspect: "depth-only" }) : guides.depth.createView();
    const previousDepth = guides.previousDepth ?? this.keptDepth;
    const previousNormal = guides.previousNormal ?? this.keptNormal;
    const P = { binding: 0, resource: { buffer: this.params } };
    const bg = (layout, resources) => d.createBindGroup({ layout: this.layouts[`${layout}_${kind}`], entries: [P, ...resources.map((resource, i) => ({ binding: i + 1, resource }))] });
    const groups = [Math.ceil(W / WORKGROUP), Math.ceil(H / WORKGROUP)];
    const run = (name, group) => {
      const pass = enc.beginComputePass({ label: `gi1 ${name}`, timestampWrites: timer?.pass(name) });
      pass.setPipeline(this.pipes[`${name}_${kind}`]);
      pass.setBindGroup(0, group);
      pass.dispatchWorkgroups(groups[0], groups[1]);
      pass.end();
    };
    run("reproject", bg("reproject", [
      v(inputs.radiance),
      depthIn,
      v(guides.normal),
      v(guides.motion),
      v(this.color[prev]),
      v(previousDepth),
      v(previousNormal),
      v(this.deltaMask[prev]),
      v(this.shortHistory[prev]),
      v(this.color[cur]),
      v(this.shortHistory[cur]),
      v(this.deltaMask[cur])
    ]));
    run("filter_x", bg("filter_x", [v(this.color[cur]), v(this.deltaMask[cur]), depthIn, v(guides.normal), v(this.color[prev])]));
    run("filter_y", bg("filter_y", [
      v(this.color[prev]),
      v(this.deltaMask[cur]),
      depthIn,
      v(guides.normal),
      v(this.color[cur]),
      v(this.output)
    ]));
    if (ownCopies) run("keep", bg("keep", [depthIn, v(guides.normal), v(this.keptDepth), v(this.keptNormal)]));
    this.needsReset = false;
    this.usedOwnCopies = ownCopies;
    this.prevJitter = [jitter[0], jitter[1]];
    this.frame++;
    return this.output;
  }
  destroyTargets() {
    for (const t of [...this.color, ...this.shortHistory, ...this.deltaMask]) t.destroy();
    this.keptDepth?.destroy();
    this.keptNormal?.destroy();
    this.output?.destroy();
    this.color = [];
    this.shortHistory = [];
    this.deltaMask = [];
    this.keptDepth = this.keptNormal = this.output = void 0;
  }
  dispose() {
    this.destroyTargets();
    this.params.destroy();
    this.timer?.destroy();
  }
};
export {
  FfxReflectionDenoiser,
  FfxShadowDenoiser,
  Gi1Denoiser
};
