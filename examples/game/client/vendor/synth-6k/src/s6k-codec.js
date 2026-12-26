// @ts-nocheck
// Synth-6K v2 Universal Binary Container (.s6k) Reader/Writer
// - 64-byte little-endian header ("S6K2") + CRC32C integrity check
// - IEEE-754 half-precision f16 + monotone OT delta coding + byte-plane transposition
// - 32-bit Adaptive Binary Arithmetic Coder (ABAC32, evolved from Project Genesis surfaces.js)
// - Zero runtime dependencies; trivially portable to C/C++/Rust/C#/GDScript.

import {
  CORE_WORDS,
  S6K_AUX_TYPE,
  S6K_CHANNEL_MASK,
  S6K_CODEC,
  S6K_CODEC_LIMITS,
  S6K_EMISSIVE_MODE,
  S6K_FOURCC,
  S6K_HARMONIC_MAX,
  S6K_MAGIC,
  S6K_NCA_HEADER_WORDS,
  S6K_NCAP_FLAG,
  S6K_NTCB_FLAG,
  S6K_NTCB_LIMITS,
  S6K_PROFILE,
  S6K_VERSION_MAJOR,
  S6K_VERSION_MINOR,
  S6kFormatError,
  W,
  resolveChannelSlots,
} from './s6k-schema.js';

export { S6kFormatError, S6K_CODEC_LIMITS };

function toUint8View(input, label) {
  if (input instanceof Uint8Array) return input;
  if (input instanceof ArrayBuffer) return new Uint8Array(input);
  if (ArrayBuffer.isView(input)) return new Uint8Array(input.buffer, input.byteOffset, input.byteLength);
  throw new S6kFormatError(`Invalid ${label}: expected Uint8Array or ArrayBuffer`, 'INVALID_INPUT');
}

function validateChannelMaskStrict(channelMask, context) {
  if (!Number.isInteger(channelMask) || channelMask < 0 || (channelMask & ~0x3f) !== 0) {
    throw new S6kFormatError(
      `Invalid ${context} channelMask 0x${(channelMask >>> 0).toString(16)}: reserved bits set`,
      'INVALID_CHANNEL_MASK',
    );
  }
  if ((channelMask & S6K_CHANNEL_MASK.EMISSIVE_RAMP) && (channelMask & S6K_CHANNEL_MASK.EMISSIVE_RGB)) {
    throw new S6kFormatError(
      `Invalid ${context} channelMask 0x${channelMask.toString(16)}: EMISSIVE_RAMP and EMISSIVE_RGB are mutually exclusive`,
      'INVALID_CHANNEL_MASK',
    );
  }
  try {
    return resolveChannelSlots(channelMask);
  } catch (err) {
    throw new S6kFormatError(`Invalid ${context} channelMask: ${err.message}`, 'INVALID_CHANNEL_MASK');
  }
}

// -----------------------------------------------------------------------------
// IEEE-754 float32 <-> float16 bit-exact conversion
// -----------------------------------------------------------------------------
const _f32 = new Float32Array(1);
const _u32 = new Uint32Array(_f32.buffer);

export function f16ToF32(h) {
  const s = (h & 0x8000) << 16;
  const e = (h >>> 10) & 0x1f;
  const m = h & 0x03ff;
  if (e === 0) {
    if (m === 0) {
      _u32[0] = s;
      return _f32[0];
    }
    let mm = m;
    let ee = -14;
    while ((mm & 0x0400) === 0) {
      mm <<= 1;
      ee--;
    }
    _u32[0] = s | ((ee + 127) << 23) | ((mm & 0x03ff) << 13);
    return _f32[0];
  }
  if (e === 31) {
    _u32[0] = s | 0x7f800000 | (m << 13);
    return _f32[0];
  }
  _u32[0] = s | ((e + 112) << 23) | (m << 13);
  return _f32[0];
}

export function f32ToF16(val) {
  if (!Number.isFinite(val)) return 0;
  _f32[0] = val;
  const x = _u32[0];
  const sign = (x >>> 16) & 0x8000;
  let exp = ((x >>> 23) & 0xff) - 127 + 15;
  let mant = x & 0x007fffff;
  if (exp <= 0) {
    if (exp < -10) return sign;
    mant = (mant | 0x00800000) >>> (1 - exp);
    return sign | ((mant + 0x00001000) >>> 13);
  }
  if (exp >= 31) return sign | 0x7bff;
  let half = sign | (exp << 10) | (mant >>> 13);
  const roundBit = (mant >>> 12) & 1;
  const sticky = (mant & 0x0fff) !== 0 || ((half & 1) === 1);
  if (roundBit && sticky) half++;
  return (half & 0x7fff) >= 0x7c00 ? (sign | 0x7bff) : half;
}

// -----------------------------------------------------------------------------
// CRC32C (Castagnoli)
// -----------------------------------------------------------------------------
const CRC32C_TABLE = (() => {
  const t = new Uint32Array(256);
  for (let i = 0; i < 256; i++) {
    let c = i;
    for (let k = 0; k < 8; k++) c = (c & 1) ? (0x82f63b78 ^ (c >>> 1)) : (c >>> 1);
    t[i] = c >>> 0;
  }
  return t;
})();

export function crc32c(bytes, start = 0, end = bytes.length) {
  let c = 0xffffffff;
  for (let i = start; i < end; i++) {
    c = CRC32C_TABLE[(c ^ bytes[i]) & 0xff] ^ (c >>> 8);
  }
  return (c ^ 0xffffffff) >>> 0;
}

// -----------------------------------------------------------------------------
// 32-bit Adaptive Binary Arithmetic Coder (ABAC32)
// Exact symmetric bit-level range coder with zero-run + bit-tree byte contexts.
// -----------------------------------------------------------------------------
export function abac32Encode(rawBytes) {
  let lo = 0;
  let hi = 0xffffffff;
  const out = [];

  // Bit-tree probability models: 256 nodes for hi-plane/lo-plane separated by context
  // Context 0: isZero byte flag (8 prev-zero-run states)
  // Context 1..255: MSB-first byte bit-tree per plane (hi-byte vs lo-byte)
  const probsZero = Array.from({ length: 16 }, () => [32768, 0]);
  const probsHi = Array.from({ length: 256 }, () => [32768, 0]);
  const probsLo = Array.from({ length: 256 }, () => [32768, 0]);

  const encBit = (c, b) => {
    const r = hi - lo;
    const mid = (lo + Math.imul(r >>> 16, c[0]) + (((r & 0xffff) * c[0]) >>> 16)) >>> 0;
    if (b) hi = mid;
    else lo = (mid + 1) >>> 0;
    while (((lo ^ hi) >>> 24) === 0) {
      out.push((lo >>> 24) & 0xff);
      lo = (lo << 8) >>> 0;
      hi = ((hi << 8) | 0xff) >>> 0;
    }
    c[0] = Math.min(65000, Math.max(536, c[0] + Math.floor(((65535 * b - c[0]) * 2) / (2 * c[1] + 3))));
    c[1] = Math.min(c[1] + 1, 48);
  };

  const half = rawBytes.length >>> 1;
  let zRun = 0;
  for (let i = 0; i < rawBytes.length; i++) {
    const v = rawBytes[i];
    const plane = i < half ? 0 : 1;
    const zCtx = probsZero[(plane << 3) | Math.min(zRun, 7)];
    const isZero = v === 0 ? 1 : 0;
    encBit(zCtx, isZero);
    if (isZero) {
      zRun++;
      continue;
    }
    zRun = 0;
    const tree = plane === 0 ? probsHi : probsLo;
    let node = 1;
    for (let bit = 7; bit >= 0; bit--) {
      const b = (v >>> bit) & 1;
      encBit(tree[node], b);
      node = (node << 1) | b;
    }
  }
  // Flush 4 bytes from lo
  for (let k = 0; k < 4; k++) {
    out.push((lo >>> 24) & 0xff);
    lo = (lo << 8) >>> 0;
  }
  return new Uint8Array(out);
}

export function abac32Decode(packedInput, rawLen) {
  const packed = toUint8View(packedInput, 'ABAC32 payload');
  if (!Number.isSafeInteger(rawLen) || rawLen < 0 || rawLen > S6K_CODEC_LIMITS.MAX_ABAC_RAW_BYTES) {
    throw new S6kFormatError(
      `Invalid ABAC32 output length: ${rawLen} (max ${S6K_CODEC_LIMITS.MAX_ABAC_RAW_BYTES})`,
      'INVALID_ABAC_LEN',
    );
  }
  const plen = packed.byteLength;
  if (plen < 4) {
    throw new S6kFormatError(`Truncated ABAC32 stream: ${plen} B < 4 B minimum`, 'TRUNCATED_ABAC32');
  }
  if (rawLen === 0) return new Uint8Array(0);

  let lo = 0;
  let hi = 0xffffffff;
  let at = 4;
  let padBytes = 0;
  let x = ((packed[0] << 24) | (packed[1] << 16) | (packed[2] << 8) | packed[3]) >>> 0;

  const probZ = new Int32Array(16).fill(32768);
  const cntZ = new Int32Array(16);
  const probHi = new Int32Array(256).fill(32768);
  const cntHi = new Int32Array(256);
  const probLo = new Int32Array(256).fill(32768);
  const cntLo = new Int32Array(256);

  const decBit = (probs, cnts, idx) => {
    const p = probs[idx];
    const c = cnts[idx];
    const r = hi - lo;
    const mid = (lo + Math.imul(r >>> 16, p) + (((r & 0xffff) * p) >>> 16)) >>> 0;
    const b = x <= mid ? 1 : 0;
    if (b) hi = mid;
    else lo = (mid + 1) >>> 0;
    while (((lo ^ hi) >>> 24) === 0) {
      let nextByte = 0;
      if (at < plen) {
        nextByte = packed[at++];
      } else if (++padBytes > 4) {
        throw new S6kFormatError('Truncated ABAC32 stream (unexpected EOF)', 'TRUNCATED_ABAC32');
      }
      x = ((x << 8) | nextByte) >>> 0;
      lo = (lo << 8) >>> 0;
      hi = ((hi << 8) | 0xff) >>> 0;
    }
    const diff = (65535 * b - p) << 1;
    const d = (c << 1) + 3;
    let np = p + (diff >= 0 ? ((diff / d) | 0) : (((diff - d + 1) / d) | 0));
    if (np > 65000) np = 65000;
    else if (np < 536) np = 536;
    probs[idx] = np;
    if (c < 48) cnts[idx] = c + 1;
    return b;
  };

  const out = new Uint8Array(rawLen);
  const half = rawLen >>> 1;
  let zRun = 0;
  for (let i = 0; i < rawLen; i++) {
    const plane = i < half ? 0 : 1;
    const zIdx = (plane << 3) | (zRun < 7 ? zRun : 7);
    if (decBit(probZ, cntZ, zIdx)) {
      out[i] = 0;
      zRun++;
      continue;
    }
    zRun = 0;
    const pTree = plane === 0 ? probHi : probLo;
    const cTree = plane === 0 ? cntHi : cntLo;
    let node = 1;
    for (let bit = 7; bit >= 0; bit--) {
      const b = decBit(pTree, cTree, node);
      node = (node << 1) | b;
    }
    out[i] = node & 0xff;
  }
  return out;
}

// -----------------------------------------------------------------------------
// F16 Delta + Byte-Plane Transpose Transform (for CORE & OT3P)
// -----------------------------------------------------------------------------
function encodeF16PlaneBytes(f32Arr, isCore) {
  const n = f32Arr.length;
  const u16 = new Uint16Array(n);
  for (let i = 0; i < n; i++) u16[i] = f32ToF16(f32Arr[i]);
  if (isCore && n >= W.OT_KNOTS2 + 336) {
    // Delta-encode monotone OT knots (14 curves x 48 knots) in mod-65536
    for (let t = 0; t < 14; t++) {
      const base = W.OT_KNOTS1 + t * 48;
      for (let k = 47; k >= 1; k--) {
        u16[base + k] = (u16[base + k] - u16[base + k - 1]) & 0xffff;
      }
    }
  }
  // Transpose into [hi0..hi_{n-1}, lo0..lo_{n-1}] for strong entropy grouping
  const plane = new Uint8Array(n * 2);
  for (let i = 0; i < n; i++) {
    plane[i] = (u16[i] >>> 8) & 0xff;
    plane[n + i] = u16[i] & 0xff;
  }
  return plane;
}

function decodeF16PlaneBytes(plane, words, isCore) {
  if (!Number.isSafeInteger(words) || words < 0 || plane.byteLength !== words * 2) {
    throw new S6kFormatError(
      `Invalid F16 plane size: got ${plane.byteLength} B for ${words} words (expected ${words * 2} B)`,
      'F16_LENGTH_MISMATCH',
    );
  }
  const u16 = new Uint16Array(words);
  for (let i = 0; i < words; i++) {
    u16[i] = (plane[i] << 8) | plane[words + i];
  }
  if (isCore && words >= W.OT_KNOTS2 + 336) {
    for (let t = 0; t < 14; t++) {
      const base = W.OT_KNOTS1 + t * 48;
      for (let k = 1; k < 48; k++) {
        u16[base + k] = (u16[base + k] + u16[base + k - 1]) & 0xffff;
      }
    }
  }
  const f32 = new Float32Array(words);
  for (let i = 0; i < words; i++) {
    const v = f16ToF32(u16[i]);
    if (!Number.isFinite(v)) {
      throw new S6kFormatError(`Non-finite IEEE-754 f16 value at word ${i}`, 'NON_FINITE_FLOAT');
    }
    f32[i] = v;
  }
  if (isCore && words === CORE_WORDS && Math.abs(f32[0] - 6002) <= 16) f32[0] = 6002;
  return f32;
}

// -----------------------------------------------------------------------------
// Sign-Magnitude ABAC32 Codec for Synth-6K v3 Full-PBR NCA (NCAP Section)
// Encodes quantized 7-bit (W1, W2) and 8-bit (E, tBias, noiseScale) tables +
// 20-byte periodic lattice phase anchor -> full 8-ch PBR NCA packs into ~4.2-5.0 KiB!
// -----------------------------------------------------------------------------
function abac32EncodeNcapSymbols(segments) {
  let lo = 0;
  let hi = 0xffffffff;
  const out = [];

  const probsZero = Array.from({ length: 5 }, () => [32768, 0]);
  const probsSign = Array.from({ length: 5 }, () => [32768, 0]);
  const trees = segments.map(({ bits, unsigned }) => {
    const magBits = unsigned ? bits : (bits - 1);
    return Array.from({ length: 1 << magBits }, () => [32768, 0]);
  });

  const encBit = (c, b) => {
    const r = hi - lo;
    const mid = (lo + Math.imul(r >>> 16, c[0]) + (((r & 0xffff) * c[0]) >>> 16)) >>> 0;
    if (b) hi = mid;
    else lo = (mid + 1) >>> 0;
    while (((lo ^ hi) >>> 24) === 0) {
      out.push((lo >>> 24) & 0xff);
      lo = (lo << 8) >>> 0;
      hi = ((hi << 8) | 0xff) >>> 0;
    }
    c[0] = Math.min(65000, Math.max(536, c[0] + Math.floor(((65535 * b - c[0]) * 2) / (2 * c[1] + 3))));
    c[1] = Math.min(c[1] + 1, 48);
  };

  for (let segIdx = 0; segIdx < segments.length; segIdx++) {
    const { data, bits, unsigned } = segments[segIdx];
    const magBits = unsigned ? bits : (bits - 1);
    const tree = trees[segIdx];
    const zCtx = probsZero[segIdx];
    const sCtx = probsSign[segIdx];
    for (let i = 0; i < data.length; i++) {
      const v = data[i];
      const isZero = v === 0 ? 1 : 0;
      encBit(zCtx, isZero);
      if (isZero) continue;
      let mag;
      if (unsigned) {
        mag = v - 1;
      } else {
        const neg = v < 0 ? 1 : 0;
        encBit(sCtx, neg);
        mag = (neg ? -v : v) - 1;
      }
      let node = 1;
      for (let bit = magBits - 1; bit >= 0; bit--) {
        const b = (mag >>> bit) & 1;
        encBit(tree[node], b);
        node = (node << 1) | b;
      }
    }
  }
  for (let k = 0; k < 4; k++) {
    out.push((lo >>> 24) & 0xff);
    lo = (lo << 8) >>> 0;
  }
  return new Uint8Array(out);
}

function abac32DecodeNcapSymbols(packedInput, segSpecs) {
  const packed = toUint8View(packedInput, 'ABAC32 symbol payload');
  const plen = packed.byteLength;
  if (plen < 4) {
    throw new S6kFormatError(`Truncated ABAC32 symbol stream: ${plen} B < 4 B minimum`, 'TRUNCATED_ABAC32');
  }
  if (!Array.isArray(segSpecs) || segSpecs.length === 0 || segSpecs.length > 5) {
    throw new S6kFormatError('Invalid ABAC32 segment specification', 'INVALID_ABAC_SEGMENTS');
  }

  let lo = 0;
  let hi = 0xffffffff;
  let at = 4;
  let padBytes = 0;
  let x = ((packed[0] << 24) | (packed[1] << 16) | (packed[2] << 8) | packed[3]) >>> 0;

  // Flat Int32Array context tables (zero tiny-array GC allocations, 100% bit-exact!)
  const probZ = new Int32Array(5).fill(32768);
  const cntZ = new Int32Array(5);
  const probS = new Int32Array(5).fill(32768);
  const cntS = new Int32Array(5);

  const results = new Array(segSpecs.length);
  for (let segIdx = 0; segIdx < segSpecs.length; segIdx++) {
    const { len, bits, unsigned } = segSpecs[segIdx];
    if (!Number.isSafeInteger(len) || len < 0 || len > 65536 || !Number.isInteger(bits) || bits < 2 || bits > 8) {
      throw new S6kFormatError(`Invalid ABAC32 segment[${segIdx}] spec: len=${len}, bits=${bits}`, 'INVALID_ABAC_SEGMENTS');
    }
    const magBits = unsigned ? bits : (bits - 1);
    const treeLen = 1 << magBits;
    const magMask = treeLen - 1;
    const probT = new Int32Array(treeLen).fill(32768);
    const cntT = new Int32Array(treeLen);
    const out = unsigned ? new Uint8Array(len) : new Int8Array(len);

    let pz = probZ[segIdx], cz = cntZ[segIdx];
    let ps = probS[segIdx], cs = cntS[segIdx];

    for (let i = 0; i < len; i++) {
      // Zero bit
      let r = hi - lo;
      let mid = (lo + Math.imul(r >>> 16, pz) + (((r & 0xffff) * pz) >>> 16)) >>> 0;
      let b = x <= mid ? 1 : 0;
      if (b) hi = mid; else lo = (mid + 1) >>> 0;
      while (((lo ^ hi) >>> 24) === 0) {
        let nb = 0;
        if (at < plen) nb = packed[at++];
        else if (++padBytes > 4) throw new S6kFormatError('Truncated ABAC32 symbol stream', 'TRUNCATED_ABAC32');
        x = ((x << 8) | nb) >>> 0;
        lo = (lo << 8) >>> 0;
        hi = ((hi << 8) | 0xff) >>> 0;
      }
      {
        const diff = (65535 * b - pz) << 1;
        const d = (cz << 1) + 3;
        let np = pz + (diff >= 0 ? ((diff / d) | 0) : (((diff - d + 1) / d) | 0));
        if (np > 65000) np = 65000; else if (np < 536) np = 536;
        pz = np;
        if (cz < 48) cz++;
      }
      if (b) {
        out[i] = 0;
        continue;
      }

      // Sign bit (signed segments only)
      let neg = 0;
      if (!unsigned) {
        r = hi - lo;
        mid = (lo + Math.imul(r >>> 16, ps) + (((r & 0xffff) * ps) >>> 16)) >>> 0;
        neg = x <= mid ? 1 : 0;
        if (neg) hi = mid; else lo = (mid + 1) >>> 0;
        while (((lo ^ hi) >>> 24) === 0) {
          let nb = 0;
          if (at < plen) nb = packed[at++];
          else if (++padBytes > 4) throw new S6kFormatError('Truncated ABAC32 symbol stream', 'TRUNCATED_ABAC32');
          x = ((x << 8) | nb) >>> 0;
          lo = (lo << 8) >>> 0;
          hi = ((hi << 8) | 0xff) >>> 0;
        }
        const diff = (65535 * neg - ps) << 1;
        const d = (cs << 1) + 3;
        let np = ps + (diff >= 0 ? ((diff / d) | 0) : (((diff - d + 1) / d) | 0));
        if (np > 65000) np = 65000; else if (np < 536) np = 536;
        ps = np;
        if (cs < 48) cs++;
      }

      // Magnitude binary tree
      let node = 1;
      for (let bit = magBits - 1; bit >= 0; bit--) {
        const pt = probT[node];
        const ct = cntT[node];
        r = hi - lo;
        mid = (lo + Math.imul(r >>> 16, pt) + (((r & 0xffff) * pt) >>> 16)) >>> 0;
        b = x <= mid ? 1 : 0;
        if (b) hi = mid; else lo = (mid + 1) >>> 0;
        while (((lo ^ hi) >>> 24) === 0) {
          let nb = 0;
          if (at < plen) nb = packed[at++];
          else if (++padBytes > 4) throw new S6kFormatError('Truncated ABAC32 symbol stream', 'TRUNCATED_ABAC32');
          x = ((x << 8) | nb) >>> 0;
          lo = (lo << 8) >>> 0;
          hi = ((hi << 8) | 0xff) >>> 0;
        }
        const diff = (65535 * b - pt) << 1;
        const d = (ct << 1) + 3;
        let np = pt + (diff >= 0 ? ((diff / d) | 0) : (((diff - d + 1) / d) | 0));
        if (np > 65000) np = 65000; else if (np < 536) np = 536;
        probT[node] = np;
        if (ct < 48) cntT[node] = ct + 1;
        node = (node << 1) | b;
      }
      const mag = (node & magMask) + 1;
      out[i] = neg ? -mag : mag;
    }
    probZ[segIdx] = pz; cntZ[segIdx] = cz;
    probS[segIdx] = ps; cntS[segIdx] = cs;
    results[segIdx] = out;
  }
  return results;
}

const TWO_PI = Math.PI * 2;

function normalizeHarmonicsInput(ncap) {
  const k = new Int8Array(S6K_HARMONIC_MAX * 2);
  const ampU8 = new Uint8Array(S6K_HARMONIC_MAX);
  const phiU8 = new Uint8Array(S6K_HARMONIC_MAX);
  let hasAny = false;

  if (ncap.harmonics && ncap.harmonics.length > 0) {
    const n = Math.min(ncap.harmonics.length, S6K_HARMONIC_MAX);
    for (let i = 0; i < n; i++) {
      const h = ncap.harmonics[i];
      if (!h) continue;
      const kx = Math.max(-127, Math.min(127, Math.round(h.kx ?? h[0] ?? 0)));
      const ky = Math.max(-127, Math.min(127, Math.round(h.ky ?? h[1] ?? 0)));
      const amp = h.ampU8 !== undefined
        ? Math.max(0, Math.min(255, Math.round(h.ampU8)))
        : Math.max(0, Math.min(255, Math.round(Math.max(0, Math.min(1, h.amp ?? h[2] ?? 0)) * 255)));
      let phi;
      if (h.phiU8 !== undefined) {
        phi = ((Math.round(h.phiU8) % 256) + 256) & 255;
      } else {
        const rad = h.phi ?? h[3] ?? 0;
        const wrapped = ((rad % TWO_PI) + TWO_PI) % TWO_PI;
        phi = Math.round((wrapped / TWO_PI) * 256) & 255;
      }
      k[i * 2] = kx;
      k[i * 2 + 1] = ky;
      ampU8[i] = amp;
      phiU8[i] = phi;
      if (amp > 0 && (kx !== 0 || ky !== 0)) hasAny = true;
    }
  } else if (ncap.harmonicK) {
    for (let i = 0; i < S6K_HARMONIC_MAX; i++) {
      const kx = Math.max(-127, Math.min(127, Math.round(ncap.harmonicK[i * 2] || 0)));
      const ky = Math.max(-127, Math.min(127, Math.round(ncap.harmonicK[i * 2 + 1] || 0)));
      const amp = Math.max(0, Math.min(255, Math.round(ncap.harmonicAmpU8?.[i] ?? 0)));
      const phi = ((Math.round(ncap.harmonicPhiU8?.[i] ?? 0) % 256) + 256) & 255;
      k[i * 2] = kx;
      k[i * 2 + 1] = ky;
      ampU8[i] = amp;
      phiU8[i] = phi;
      if (amp > 0 && (kx !== 0 || ky !== 0)) hasAny = true;
    }
  } else if (ncap.phaseFreq) {
    // Map legacy 2-wave phaseFreq = [kx1, ky1, kx2, ky2] -> Bank A (i=0) & Bank B (i=3)
    const pf = ncap.phaseFreq;
    k[0] = Math.max(-127, Math.min(127, Math.round(pf[0] || 0)));
    k[1] = Math.max(-127, Math.min(127, Math.round(pf[1] || 0)));
    k[6] = Math.max(-127, Math.min(127, Math.round(pf[2] || 0)));
    k[7] = Math.max(-127, Math.min(127, Math.round(pf[3] || 0)));
    if (k[0] !== 0 || k[1] !== 0) { ampU8[0] = 255; hasAny = true; }
    if (k[6] !== 0 || k[7] !== 0) { ampU8[3] = 255; hasAny = true; }
  }

  // Also check anchorGain non-zero so we don't drop harmonics
  const ag = ncap.anchorGain;
  let hasGain = false;
  if (ag) {
    for (let i = 0; i < Math.min(8, ag.length); i++) {
      if (Math.abs(ag[i]) > 1e-5) { hasGain = true; break; }
    }
  }
  return { k, ampU8, phiU8, hasMultiHarmonic: hasAny && hasGain };
}

function buildUnifiedGpuWeightsF32({
  H, L,
  outMean, outStd,
  ns_q, ns_s,
  anchorGain,
  harmonics,
  extMean, extStd,
  slots,
  emissiveIntensity,
  emissiveRamp,
  alphaCutoff,
  alphaSlope,
  alphaCoverage0,
  w1_q, w1_s,
  w2_q, w2_s,
  e_q, e_s,
  tb_q, tb_s,
}) {
  const gpuWords = S6K_NCA_HEADER_WORDS + H * (80 + L + 1);
  const w = new Float32Array(gpuWords);

  // v[0..3] [0..15]: base outMean[0..7], outStd[0..7]
  w.set(outMean.subarray(0, 8), 0);
  w.set(outStd.subarray(0, 8), 8);

  // v[4..35] [16..143]: noiseScale[level * 16 + ch]
  for (let i = 0; i < L * 16; i++) w[16 + i] = ns_q[i] * ns_s;

  // v[36..37] [144..151]: anchorGain[0..7]
  for (let i = 0; i < 8; i++) w[144 + i] = anchorGain[i] || 0;

  // v[38..43] [152..175]: 6-Harmonic Dual Bank (kx, ky, amp, phi)
  for (let i = 0; i < S6K_HARMONIC_MAX; i++) {
    const h = harmonics[i];
    const off = 152 + i * 4;
    w[off + 0] = h.kx;
    w[off + 1] = h.ky;
    w[off + 2] = h.amp;
    w[off + 3] = h.phi;
  }

  // v[44..45] [176..183]: extMean[0..3], extStd[0..3]
  for (let i = 0; i < 4; i++) {
    w[176 + i] = extMean[i] || 0;
    w[180 + i] = extStd[i] || 0;
  }

  // v[46..47] [184..191]: Slot Map & Flags
  w[184] = slots.metallicSlot;
  w[185] = slots.thicknessSlot;
  w[186] = slots.opacitySlot;
  w[187] = slots.emissiveSlot;
  w[188] = slots.anisoSlot;
  w[189] = slots.emissiveMode;
  w[190] = emissiveIntensity;
  w[191] = slots.channelMask;

  // v[48..50] [192..203]: 4-Stop Emissive Ramp c1.rgb, c2.rgb, c3.rgb (.w = 0)
  for (let s = 0; s < 3; s++) {
    w[192 + s * 4 + 0] = emissiveRamp[s * 3 + 0] || 0;
    w[192 + s * 4 + 1] = emissiveRamp[s * 3 + 1] || 0;
    w[192 + s * 4 + 2] = emissiveRamp[s * 3 + 2] || 0;
    w[192 + s * 4 + 3] = 0.0;
  }

  // v[51] [204..207]: Cutout Alpha Meta
  w[204] = alphaCutoff;
  w[205] = alphaSlope;
  w[206] = alphaCoverage0;
  w[207] = 0.0;

  // v[64 .. 64+H*16-1] [256 .. 256+H*64-1]: W1[h * 64 + p]
  const w1Base = S6K_NCA_HEADER_WORDS;
  for (let h = 0; h < H; h++) {
    const sc = w1_s[h];
    const row = h * 64;
    for (let p = 0; p < 64; p++) w[w1Base + row + p] = w1_q[row + p] * sc;
  }

  // v[64+H*16 .. 64+H*20-1] [256+H*64 .. 256+H*80-1]: W2_T[h * 16 + c] (transposed from [16, H] -> [H, 16]!)
  const w2Base = S6K_NCA_HEADER_WORDS + H * 64;
  for (let c = 0; c < 16; c++) {
    const sc = w2_s[c];
    const srcRow = c * H;
    for (let h = 0; h < H; h++) {
      w[w2Base + h * 16 + c] = w2_q[srcRow + h] * sc;
    }
  }

  // E[level * H + h]
  const eBase = S6K_NCA_HEADER_WORDS + H * 80;
  for (let lv = 0; lv < L; lv++) {
    const sc = e_s[lv];
    const row = lv * H;
    for (let h = 0; h < H; h++) w[eBase + row + h] = e_q[row + h] * sc;
  }

  // tBias[h]
  const tBase = eBase + L * H;
  for (let h = 0; h < H; h++) w[tBase + h] = tb_q[h] * tb_s;

  return w;
}

export function encodeNcapSection(ncap) {
  const H = ncap.hiddenH | 0;
  const L = ncap.numLevels | 0;
  if (H < 8 || H > 256 || (H & 3) !== 0 || L < 1 || L > 8) {
    throw new RangeError(`Invalid NCAP dimensions: hiddenH=${H} (must be multiple of 4 in 8..256), numLevels=${L}`);
  }
  const wBits = ncap.weightBits ?? 7;
  if (wBits !== 6 && wBits !== 7 && wBits !== 8) {
    throw new RangeError(`Invalid NCAP weightBits=${wBits} (expected 6, 7, or 8)`);
  }

  const useV5 = Boolean(
    ncap.isV5
    || (ncap.version ?? 0) >= 5
    || ncap.channelMask !== undefined
    || wBits === 8
    || ncap.harmonics !== undefined
    || ncap.harmonicK !== undefined
    || ncap.alphaCutoff !== undefined
    || ncap.emissiveIntensity !== undefined
    || ((ncap.flags ?? 0) & S6K_NCAP_FLAG.V5) !== 0,
  );

  const gpuWords = S6K_NCA_HEADER_WORDS + H * (80 + L + 1);

  if (!useV5) {
    // Legacy v3.1/v4.0 NCAP wire format (100% bit-compatible with existing tests & presets!)
    const auxType = (ncap.auxType ?? 0) & 3;
    const flags = ((ncap.flags ?? 0) & 0x78) | (wBits === 7 ? 1 : 0) | (auxType << 1);
    const f16Count = 16 + 8 + H + 16 + L + (auxType > 0 ? 2 : 0);
    const headBytes = 20 + f16Count * 2;
    const head = new Uint8Array(headBytes);
    const dv = new DataView(head.buffer);
    dv.setUint16(0, H, true);
    dv.setUint8(2, L);
    dv.setUint8(3, flags);
    for (let i = 0; i < 8; i++) dv.setUint8(4 + i, ncap.levelSteps?.[i] ?? 0);
    dv.setUint16(12, f32ToF16(ncap.tb_s), true);
    dv.setUint16(14, f32ToF16(ncap.ns_s), true);
    const pf = ncap.phaseFreq ?? [0, 0, 0, 0];
    for (let i = 0; i < 4; i++) dv.setInt8(16 + i, Math.max(-127, Math.min(127, Math.round(pf[i] || 0))));

    let pos = 20;
    const writeF16Arr = (arr, n) => {
      for (let i = 0; i < n; i++) {
        dv.setUint16(pos, f32ToF16(arr?.[i] ?? 0), true);
        pos += 2;
      }
    };
    writeF16Arr(ncap.outMean, 8);
    writeF16Arr(ncap.outStd, 8);
    writeF16Arr(ncap.anchorGain ?? [0, 0, 0, 0, 0, 0, 0, 0], 8);
    writeF16Arr(ncap.w1_s, H);
    writeF16Arr(ncap.w2_s, 16);
    writeF16Arr(ncap.e_s, L);
    if (auxType > 0) {
      dv.setUint16(pos, f32ToF16(ncap.auxMean ?? 0), true); pos += 2;
      dv.setUint16(pos, f32ToF16(ncap.auxStd ?? 0), true); pos += 2;
    }

    const symBytes = abac32EncodeNcapSymbols([
      { data: ncap.w1_q, bits: wBits, unsigned: false },
      { data: ncap.w2_q, bits: wBits, unsigned: false },
      { data: ncap.e_q, bits: 8, unsigned: false },
      { data: ncap.tb_q, bits: 8, unsigned: false },
      { data: ncap.ns_q, bits: 7, unsigned: true },
    ]);

    const combined = new Uint8Array(headBytes + symBytes.length);
    combined.set(head, 0);
    combined.set(symBytes, headBytes);
    return { bytes: combined, gpuWords };
  }

  // Synth-6K v5.0 Extended NCAP Binary Layout (flags & 0x80 == 0x80)
  let channelMask = ncap.channelMask;
  if (channelMask === undefined) {
    const auxType = (ncap.auxType ?? 0) & 3;
    channelMask = auxType === 1 ? S6K_CHANNEL_MASK.METALLIC : (auxType === 2 ? S6K_CHANNEL_MASK.THICKNESS : 0);
  }
  const slots = resolveChannelSlots(channelMask);
  const K_ext = slots.extCount;

  const harm = normalizeHarmonicsInput(ncap);
  const hasMultiHarmonic = harm.hasMultiHarmonic;
  const hasAlphaMeta = Boolean((slots.channelMask & S6K_CHANNEL_MASK.OPACITY) || ncap.alphaCutoff !== undefined || ncap.alphaSlope !== undefined);
  const hasEmissiveHdr = Boolean(slots.emissiveMode !== S6K_EMISSIVE_MODE.NONE || ncap.emissiveIntensity !== undefined);
  const hasEmissiveRamp = Boolean(slots.channelMask & S6K_CHANNEL_MASK.EMISSIVE_RAMP);

  const wBitsCode = wBits === 8 ? 2 : (wBits === 7 ? 1 : 0);
  const flags = S6K_NCAP_FLAG.V5
    | (wBitsCode & S6K_NCAP_FLAG.WBITS_MASK)
    | (hasMultiHarmonic ? S6K_NCAP_FLAG.MULTI_HARMONIC : 0)
    | (hasAlphaMeta ? S6K_NCAP_FLAG.ALPHA_META : 0)
    | (hasEmissiveHdr ? S6K_NCAP_FLAG.EMISSIVE_HDR : 0);

  const headBytes = 18
    + (hasMultiHarmonic ? 40 : 0)
    + (16 + K_ext * 2) * 2
    + (hasAlphaMeta ? 6 : 0)
    + (hasEmissiveHdr ? (2 + (hasEmissiveRamp ? 18 : 0)) : 0)
    + (H + 16 + L) * 2;

  const head = new Uint8Array(headBytes);
  const dv = new DataView(head.buffer);
  dv.setUint16(0, H, true);
  dv.setUint8(2, L);
  dv.setUint8(3, flags);
  for (let i = 0; i < 8; i++) dv.setUint8(4 + i, ncap.levelSteps?.[i] ?? 0);
  dv.setUint16(12, f32ToF16(ncap.tb_s), true);
  dv.setUint16(14, f32ToF16(ncap.ns_s), true);
  dv.setUint8(16, slots.channelMask);
  dv.setUint8(17, 0);

  let pos = 18;
  const writeF16Arr = (arr, n) => {
    for (let i = 0; i < n; i++) {
      dv.setUint16(pos, f32ToF16(arr?.[i] ?? 0), true);
      pos += 2;
    }
  };

  if (hasMultiHarmonic) {
    for (let i = 0; i < S6K_HARMONIC_MAX * 2; i++) dv.setInt8(pos++, harm.k[i]);
    for (let i = 0; i < S6K_HARMONIC_MAX; i++) dv.setUint8(pos++, harm.ampU8[i]);
    for (let i = 0; i < S6K_HARMONIC_MAX; i++) dv.setUint8(pos++, harm.phiU8[i]);
    writeF16Arr(ncap.anchorGain ?? [0, 0, 0, 0, 0, 0, 0, 0], 8);
  }

  writeF16Arr(ncap.outMean, 8);
  writeF16Arr(ncap.outStd, 8);
  if (K_ext > 0) {
    const em = ncap.extMean ?? (ncap.auxMean !== undefined ? [ncap.auxMean, 0, 0, 0] : [0, 0, 0, 0]);
    const es = ncap.extStd ?? (ncap.auxStd !== undefined ? [ncap.auxStd, 0, 0, 0] : [0, 0, 0, 0]);
    writeF16Arr(em, K_ext);
    writeF16Arr(es, K_ext);
  }

  if (hasAlphaMeta) {
    dv.setUint16(pos, f32ToF16(ncap.alphaCutoff ?? 0.5), true); pos += 2;
    dv.setUint16(pos, f32ToF16(ncap.alphaSlope ?? 2.5), true); pos += 2;
    dv.setUint16(pos, f32ToF16(ncap.alphaCoverage0 ?? 1.0), true); pos += 2;
  }

  if (hasEmissiveHdr) {
    dv.setUint16(pos, f32ToF16(ncap.emissiveIntensity ?? 1.0), true); pos += 2;
    if (hasEmissiveRamp) {
      writeF16Arr(ncap.emissiveRamp ?? [0.4, 0.05, 0.0, 0.9, 0.35, 0.02, 1.0, 0.92, 0.65], 9);
    }
  }

  writeF16Arr(ncap.w1_s, H);
  writeF16Arr(ncap.w2_s, 16);
  writeF16Arr(ncap.e_s, L);

  const symBytes = abac32EncodeNcapSymbols([
    { data: ncap.w1_q, bits: wBits, unsigned: false },
    { data: ncap.w2_q, bits: wBits, unsigned: false },
    { data: ncap.e_q, bits: 8, unsigned: false },
    { data: ncap.tb_q, bits: 8, unsigned: false },
    { data: ncap.ns_q, bits: 7, unsigned: true },
  ]);

  const combined = new Uint8Array(headBytes + symBytes.length);
  combined.set(head, 0);
  combined.set(symBytes, headBytes);
  return { bytes: combined, gpuWords };
}

export function decodeNcapSection(sliceInput) {
  const slice = toUint8View(sliceInput, 'NCAP section');
  if (slice.byteLength < 20) {
    throw new S6kFormatError(`Truncated NCAP section header: ${slice.byteLength} B < 20 B`, 'TRUNCATED_NCAP');
  }
  const dv = new DataView(slice.buffer, slice.byteOffset, slice.byteLength);
  const H = dv.getUint16(0, true);
  const L = dv.getUint8(2);
  const flags = dv.getUint8(3);
  if (H < S6K_CODEC_LIMITS.MIN_NCAP_H || H > S6K_CODEC_LIMITS.MAX_NCAP_H || (H & 3) !== 0) {
    throw new S6kFormatError(
      `Invalid NCAP hiddenH=${H} (must be multiple of 4 in ${S6K_CODEC_LIMITS.MIN_NCAP_H}..${S6K_CODEC_LIMITS.MAX_NCAP_H})`,
      'INVALID_NCAP_DIMS',
    );
  }
  if (L < S6K_CODEC_LIMITS.MIN_NCAP_L || L > S6K_CODEC_LIMITS.MAX_NCAP_L) {
    throw new S6kFormatError(
      `Invalid NCAP numLevels=${L} (must be in ${S6K_CODEC_LIMITS.MIN_NCAP_L}..${S6K_CODEC_LIMITS.MAX_NCAP_L})`,
      'INVALID_NCAP_DIMS',
    );
  }
  const isV5 = (flags & S6K_NCAP_FLAG.V5) !== 0;
  const levelSteps = new Uint8Array(8);
  for (let i = 0; i < 8; i++) levelSteps[i] = dv.getUint8(4 + i);
  const tb_s = f16ToF32(dv.getUint16(12, true));
  const ns_s = f16ToF32(dv.getUint16(14, true));
  if (!Number.isFinite(tb_s) || !Number.isFinite(ns_s)) {
    throw new S6kFormatError('Non-finite NCAP header scale (tb_s or ns_s)', 'NON_FINITE_FLOAT');
  }

  let pos;
  const readF16 = () => {
    const v = f16ToF32(dv.getUint16(pos, true));
    pos += 2;
    if (!Number.isFinite(v)) {
      throw new S6kFormatError(`Non-finite IEEE-754 f16 value in NCAP header at byte ${pos - 2}`, 'NON_FINITE_FLOAT');
    }
    return v;
  };
  const readF16Arr = (n) => {
    const out = new Float32Array(n);
    for (let i = 0; i < n; i++) out[i] = readF16();
    return out;
  };

  let wBits;
  let channelMask;
  let slots;
  let auxType;
  let phaseFreq = new Int8Array(4);
  let anchorGain = new Float32Array(8);
  let harmonics = Array.from({ length: S6K_HARMONIC_MAX }, () => ({ kx: 0, ky: 0, amp: 0, phi: 0, ampU8: 0, phiU8: 0 }));
  let outMean;
  let outStd;
  let extMean = new Float32Array(4);
  let extStd = new Float32Array(4);
  let alphaCutoff = 0.5;
  let alphaSlope = 2.5;
  let alphaCoverage0 = 1.0;
  let emissiveIntensity = 1.0;
  let emissiveRamp = new Float32Array(9);
  let w1_s;
  let w2_s;
  let e_s;

  if (!isV5) {
    // 100% Bit-Exact v3.1 / v4.0 Legacy Decode
    wBits = (flags & 1) ? 7 : 6;
    auxType = (flags >>> 1) & 3;
    if (auxType > S6K_AUX_TYPE.TRANSLUCENCY) {
      throw new S6kFormatError(`Invalid legacy NCAP auxType=${auxType}`, 'INVALID_NCAP_FLAGS');
    }
    const expectedHead = 20 + (16 + 8 + H + 16 + L + (auxType > 0 ? 2 : 0)) * 2;
    if (slice.byteLength < expectedHead + 4) {
      throw new S6kFormatError(
        `Truncated legacy NCAP section: ${slice.byteLength} B < ${expectedHead + 4} B`,
        'TRUNCATED_NCAP',
      );
    }
    channelMask = auxType === 1 ? S6K_CHANNEL_MASK.METALLIC : (auxType === 2 ? S6K_CHANNEL_MASK.THICKNESS : 0);
    slots = validateChannelMaskStrict(channelMask, 'NCAP');

    for (let i = 0; i < 4; i++) phaseFreq[i] = dv.getInt8(16 + i);
    // Map legacy 2 waves -> Bank A (i=0) & Bank B (i=3)
    if (phaseFreq[0] !== 0 || phaseFreq[1] !== 0) {
      harmonics[0] = { kx: phaseFreq[0], ky: phaseFreq[1], amp: 1.0, phi: 0.0, ampU8: 255, phiU8: 0 };
    }
    if (phaseFreq[2] !== 0 || phaseFreq[3] !== 0) {
      harmonics[3] = { kx: phaseFreq[2], ky: phaseFreq[3], amp: 1.0, phi: 0.0, ampU8: 255, phiU8: 0 };
    }

    pos = 20;
    outMean = readF16Arr(8);
    outStd = readF16Arr(8);
    anchorGain = readF16Arr(8);
    w1_s = readF16Arr(H);
    w2_s = readF16Arr(16);
    e_s = readF16Arr(L);
    if (auxType > 0) {
      extMean[0] = readF16();
      extStd[0] = readF16();
    }
  } else {
    // Synth-6K v5.0 Extended NCAP Decode
    const validV5Flags = S6K_NCAP_FLAG.V5
      | S6K_NCAP_FLAG.WBITS_MASK
      | S6K_NCAP_FLAG.MULTI_HARMONIC
      | S6K_NCAP_FLAG.ALPHA_META
      | S6K_NCAP_FLAG.EMISSIVE_HDR;
    if ((flags & ~validV5Flags) !== 0) {
      throw new S6kFormatError(`Invalid NCAP v5 flags: 0x${flags.toString(16)} (reserved bits set)`, 'INVALID_NCAP_FLAGS');
    }
    const wBitsCode = flags & S6K_NCAP_FLAG.WBITS_MASK;
    if (wBitsCode > 2) {
      throw new S6kFormatError(`Invalid NCAP v5 weightBits code: ${wBitsCode}`, 'INVALID_NCAP_FLAGS');
    }
    wBits = wBitsCode === 2 ? 8 : (wBitsCode === 1 ? 7 : 6);
    const hasMultiHarmonic = (flags & S6K_NCAP_FLAG.MULTI_HARMONIC) !== 0;
    const hasAlphaMeta = (flags & S6K_NCAP_FLAG.ALPHA_META) !== 0;
    const hasEmissiveHdr = (flags & S6K_NCAP_FLAG.EMISSIVE_HDR) !== 0;

    channelMask = dv.getUint8(16);
    const reserved17 = dv.getUint8(17);
    if (reserved17 !== 0) {
      throw new S6kFormatError(`Invalid NCAP v5 reserved byte[17]=0x${reserved17.toString(16)}`, 'INVALID_NCAP_FLAGS');
    }
    slots = validateChannelMaskStrict(channelMask, 'NCAP v5');
    const K_ext = slots.extCount;
    const hasEmissiveRamp = hasEmissiveHdr && ((channelMask & S6K_CHANNEL_MASK.EMISSIVE_RAMP) !== 0);
    const expectedHead = 18
      + (hasMultiHarmonic ? 40 : 0)
      + (16 + K_ext * 2) * 2
      + (hasAlphaMeta ? 6 : 0)
      + (hasEmissiveHdr ? (2 + (hasEmissiveRamp ? 18 : 0)) : 0)
      + (H + 16 + L) * 2;
    if (slice.byteLength < expectedHead + 4) {
      throw new S6kFormatError(
        `Truncated v5 NCAP section: ${slice.byteLength} B < ${expectedHead + 4} B`,
        'TRUNCATED_NCAP',
      );
    }

    auxType = (channelMask & S6K_CHANNEL_MASK.METALLIC)
      ? S6K_AUX_TYPE.METALLIC
      : ((channelMask & S6K_CHANNEL_MASK.THICKNESS) ? S6K_AUX_TYPE.TRANSLUCENCY : S6K_AUX_TYPE.NONE);

    pos = 18;
    if (hasMultiHarmonic) {
      const kArr = new Int8Array(S6K_HARMONIC_MAX * 2);
      const aArr = new Uint8Array(S6K_HARMONIC_MAX);
      const pArr = new Uint8Array(S6K_HARMONIC_MAX);
      for (let i = 0; i < S6K_HARMONIC_MAX * 2; i++) kArr[i] = dv.getInt8(pos++);
      for (let i = 0; i < S6K_HARMONIC_MAX; i++) aArr[i] = dv.getUint8(pos++);
      for (let i = 0; i < S6K_HARMONIC_MAX; i++) pArr[i] = dv.getUint8(pos++);
      anchorGain = readF16Arr(8);
      for (let i = 0; i < S6K_HARMONIC_MAX; i++) {
        harmonics[i] = {
          kx: kArr[i * 2],
          ky: kArr[i * 2 + 1],
          amp: aArr[i] / 255.0,
          phi: (pArr[i] / 256.0) * TWO_PI,
          ampU8: aArr[i],
          phiU8: pArr[i],
        };
      }
      // Populate legacy phaseFreq with primary Bank A (i=0) & Bank B (i=3) wavevectors
      phaseFreq[0] = harmonics[0].kx;
      phaseFreq[1] = harmonics[0].ky;
      phaseFreq[2] = harmonics[3].kx;
      phaseFreq[3] = harmonics[3].ky;
    }

    outMean = readF16Arr(8);
    outStd = readF16Arr(8);
    if (K_ext > 0) {
      const em = readF16Arr(K_ext);
      const es = readF16Arr(K_ext);
      extMean.set(em, 0);
      extStd.set(es, 0);
    }

    if (hasAlphaMeta) {
      alphaCutoff = readF16();
      alphaSlope = readF16();
      alphaCoverage0 = readF16();
    }

    if (hasEmissiveHdr) {
      emissiveIntensity = readF16();
      if (hasEmissiveRamp) {
        emissiveRamp = readF16Arr(9);
      }
    }

    w1_s = readF16Arr(H);
    w2_s = readF16Arr(16);
    e_s = readF16Arr(L);
  }

  const [w1_q, w2_q, e_q, tb_q, ns_q] = abac32DecodeNcapSymbols(slice.subarray(pos), [
    { len: H * 64, bits: wBits, unsigned: false },
    { len: 16 * H, bits: wBits, unsigned: false },
    { len: L * H, bits: 8, unsigned: false },
    { len: H, bits: 8, unsigned: false },
    { len: L * 16, bits: 7, unsigned: true },
  ]);

  const gpuWeightsF32 = buildUnifiedGpuWeightsF32({
    H, L,
    outMean, outStd,
    ns_q, ns_s,
    anchorGain,
    harmonics,
    extMean, extStd,
    slots,
    emissiveIntensity,
    emissiveRamp,
    alphaCutoff,
    alphaSlope,
    alphaCoverage0,
    w1_q, w1_s,
    w2_q, w2_s,
    e_q, e_s,
    tb_q, tb_s,
  });

  const activeAuxSlot = slots.metallicSlot >= 0 ? slots.metallicSlot : (slots.thicknessSlot >= 0 ? slots.thicknessSlot : 0);

  return {
    isV5,
    hiddenH: H,
    numLevels: L,
    flags,
    weightBits: wBits,
    channelMask,
    slots,
    auxType,
    auxMean: auxType > 0 ? extMean[activeAuxSlot] : 0,
    auxStd: auxType > 0 ? extStd[activeAuxSlot] : 0,
    extMean,
    extStd,
    levelSteps,
    phaseFreq,
    harmonics,
    anchorGain,
    outMean,
    outStd,
    alphaCutoff,
    alphaSlope,
    alphaCoverage0,
    emissiveIntensity,
    emissiveRamp,
    gpuWeightsF32,
  };
}

// -----------------------------------------------------------------------------
// Synth-6K v6.0 4-Way RGBA-Group Interleaved 2D-MED + M=4096 rANS32 Codec (NTCB)
// - Zero WASM, pure JS: strictly 31-bit positive Int32 states (RANS_L = 0x8000, max = 0x7fffffff -> 0 HeapNumber boxing!)
// - Packed u32 LUT (sym | freq<<8 | offset<<20) + 32-bit RGBA pixel load/store -> < 4 ms Tier 2, < 13 ms Tier 3!
// - 2 contexts per channel (flat: a===c && b===c, edge: otherwise) + 2-byte constant-context guard (freq <= 4095!)
// -----------------------------------------------------------------------------
const RANS_L = 0x8000;
const RANS_M = 4096;
const RANS_M_MASK = 0xfff;

function quantizeFreqTable4096(counts, Q) {
  let total = 0;
  let numUsed = 0;
  let lastUsed = 0;
  for (let s = 0; s < Q; s++) {
    const c = counts[s];
    if (c > 0) {
      total += c;
      numUsed++;
      lastUsed = s;
    }
  }
  if (numUsed === 0) return { isConst: true, constSym: 0, freq: null, cdf: null, numUsed: 0 };
  if (numUsed === 1) return { isConst: true, constSym: lastUsed, freq: null, cdf: null, numUsed: 1 };

  const freq = new Uint16Array(Q);
  let sum = 0;
  const scale = RANS_M / total;
  for (let s = 0; s < Q; s++) {
    if (counts[s] > 0) {
      let f = Math.round(counts[s] * scale);
      if (f < 1) f = 1;
      freq[s] = f;
      sum += f;
    }
  }
  // Adjust rounding error so sum === 4096 exact and every used symbol has 1 <= freq <= 4095
  if (sum < RANS_M) {
    let bestS = 0;
    let bestC = -1;
    for (let s = 0; s < Q; s++) {
      if (counts[s] > bestC) { bestC = counts[s]; bestS = s; }
    }
    freq[bestS] += (RANS_M - sum);
  } else if (sum > RANS_M) {
    let rem = sum - RANS_M;
    while (rem > 0) {
      let bestS = -1;
      let bestF = 1;
      for (let s = 0; s < Q; s++) {
        if (freq[s] > bestF) { bestF = freq[s]; bestS = s; }
      }
      const take = Math.min(rem, bestF - 1);
      freq[bestS] -= take;
      rem -= take;
    }
  }
  const cdf = new Uint16Array(Q);
  let acc = 0;
  for (let s = 0; s < Q; s++) {
    cdf[s] = acc;
    acc += freq[s];
  }
  return { isConst: false, constSym: 0, freq, cdf, numUsed };
}

function writeFreqTable(outBytes, tbl, Q) {
  if (tbl.isConst) {
    outBytes.push(1, tbl.constSym & 0xff);
    return;
  }
  if (tbl.numUsed * 3 + 1 < Q * 2) {
    outBytes.push(2, tbl.numUsed & 0xff);
    for (let s = 0; s < Q; s++) {
      const f = tbl.freq[s];
      if (f > 0) {
        outBytes.push(s & 0xff, f & 0xff, (f >>> 8) & 0xff);
      }
    }
  } else {
    outBytes.push(3);
    for (let s = 0; s < Q; s++) {
      const f = tbl.freq[s];
      outBytes.push(f & 0xff, (f >>> 8) & 0xff);
    }
  }
}

// Reusable synchronous scratch LUT pool (8 x 16 KiB Int32Array -> 0 GC allocs + 0 unsigned HeapNumber boxing!)
const _ransLutPool = [
  new Int32Array(RANS_M), new Int32Array(RANS_M),
  new Int32Array(RANS_M), new Int32Array(RANS_M),
  new Int32Array(RANS_M), new Int32Array(RANS_M),
  new Int32Array(RANS_M), new Int32Array(RANS_M),
];
const _ransSymSeen = new Uint32Array(8); // 256-bit duplicate-symbol guard (0 GC allocs)

function scanFreqTableHeader(slice, posRef, Q) {
  const end = slice.byteLength;
  if (posRef.pos >= end) {
    throw new S6kFormatError('Truncated rANS32 frequency table header', 'TRUNCATED_RANS_TABLE');
  }
  const mode = slice[posRef.pos++];
  if (mode === 1) {
    if (posRef.pos >= end) {
      throw new S6kFormatError('Truncated rANS32 constant-symbol table', 'TRUNCATED_RANS_TABLE');
    }
    const sym = slice[posRef.pos++];
    if (sym >= Q) {
      throw new S6kFormatError(`Invalid rANS32 constant symbol ${sym} >= Q=${Q}`, 'INVALID_RANS_SYMBOL');
    }
    return { isConst: true, maxFreq: RANS_M };
  }
  let acc = 0;
  let maxFreq = 0;
  if (mode === 2) {
    if (posRef.pos >= end) {
      throw new S6kFormatError('Truncated rANS32 sparse count', 'TRUNCATED_RANS_TABLE');
    }
    const n = slice[posRef.pos++];
    if (n < 2 || n > Q) {
      throw new S6kFormatError(`Invalid rANS32 sparse symbol count n=${n} for Q=${Q}`, 'INVALID_RANS_TABLE');
    }
    if (posRef.pos + n * 3 > end) {
      throw new S6kFormatError('Truncated rANS32 sparse frequency table', 'TRUNCATED_RANS_TABLE');
    }
    _ransSymSeen.fill(0);
    for (let k = 0; k < n; k++) {
      const sym = slice[posRef.pos++];
      const f = slice[posRef.pos] | (slice[posRef.pos + 1] << 8);
      posRef.pos += 2;
      if (sym >= Q) {
        throw new S6kFormatError(`Invalid rANS32 symbol ${sym} >= Q=${Q}`, 'INVALID_RANS_SYMBOL');
      }
      const wIdx = sym >>> 5;
      const wBit = 1 << (sym & 31);
      if ((_ransSymSeen[wIdx] & wBit) !== 0) {
        throw new S6kFormatError(`Duplicate rANS32 symbol ${sym} in sparse table`, 'INVALID_RANS_TABLE');
      }
      _ransSymSeen[wIdx] |= wBit;
      if (f < 1 || f >= RANS_M || acc + f > RANS_M) {
        throw new S6kFormatError(`Invalid rANS32 frequency f=${f} (acc=${acc})`, 'INVALID_RANS_SUM');
      }
      if (f > maxFreq) maxFreq = f;
      acc += f;
    }
  } else if (mode === 3) {
    if (posRef.pos + Q * 2 > end) {
      throw new S6kFormatError('Truncated rANS32 dense frequency table', 'TRUNCATED_RANS_TABLE');
    }
    for (let sym = 0; sym < Q; sym++) {
      const f = slice[posRef.pos] | (slice[posRef.pos + 1] << 8);
      posRef.pos += 2;
      if (f > 0) {
        if (f >= RANS_M || acc + f > RANS_M) {
          throw new S6kFormatError(`Invalid rANS32 dense frequency f=${f} (acc=${acc})`, 'INVALID_RANS_SUM');
        }
        if (f > maxFreq) maxFreq = f;
        acc += f;
      }
    }
  } else {
    throw new S6kFormatError(`Invalid rANS32 table mode: ${mode}`, 'INVALID_RANS_MODE');
  }
  if (acc !== RANS_M) {
    throw new S6kFormatError(`Corrupt rANS32 frequency table: sum=${acc} != ${RANS_M}`, 'INVALID_RANS_SUM');
  }
  return { isConst: false, maxFreq };
}

function preflightRans4Group(slice, W, H, bits) {
  const Q = 1 << bits;
  const posRef = { pos: 0 };
  let minBitsPerPx = 0;
  let anyActive = false;
  for (let ch = 0; ch < 4; ch++) {
    const tf = scanFreqTableHeader(slice, posRef, Q);
    const te = scanFreqTableHeader(slice, posRef, Q);
    if (!tf.isConst || !te.isConst) anyActive = true;
    if (!tf.isConst && !te.isConst) {
      const mf = tf.maxFreq >= te.maxFreq ? tf.maxFreq : te.maxFreq;
      if (mf > 0 && mf < RANS_M) minBitsPerPx += -Math.log2(mf / RANS_M);
    }
  }
  const ptr = posRef.pos;
  const sliceLen = slice.byteLength;
  if (ptr + 16 > sliceLen) {
    throw new S6kFormatError('Truncated rANS32 initial states', 'TRUNCATED_RANS_STREAM');
  }
  const streamBytes = sliceLen - (ptr + 16);
  if ((streamBytes & 1) !== 0) {
    throw new S6kFormatError(`Odd rANS32 stream byte length: ${streamBytes}`, 'INVALID_RANS_STREAM');
  }
  const dvS = new DataView(slice.buffer, slice.byteOffset + ptr, 16);
  const u0 = dvS.getUint32(0, true);
  const u1 = dvS.getUint32(4, true);
  const u2 = dvS.getUint32(8, true);
  const u3 = dvS.getUint32(12, true);
  if (u0 < RANS_L || u0 > 0x7fffffff || u1 < RANS_L || u1 > 0x7fffffff
    || u2 < RANS_L || u2 > 0x7fffffff || u3 < RANS_L || u3 > 0x7fffffff) {
    throw new S6kFormatError('Invalid rANS32 initial state (must lie in [0x8000, 0x7fffffff])', 'INVALID_RANS_STATE');
  }
  if (!anyActive) {
    if (streamBytes !== 0 || u0 !== RANS_L || u1 !== RANS_L || u2 !== RANS_L || u3 !== RANS_L) {
      throw new S6kFormatError('Corrupt constant-plane rANS32 stream', 'INVALID_RANS_STREAM');
    }
    return;
  }
  const minExpectedBytes = Math.floor((0.85 * W * H * minBitsPerPx) / 8) - 32;
  if (minExpectedBytes > 0 && streamBytes < minExpectedBytes) {
    throw new S6kFormatError(
      `rANS32 stream too short for ${W}x${H} group: ${streamBytes} B < min ${minExpectedBytes} B`,
      'TRUNCATED_RANS_STREAM',
    );
  }
}

function readFreqTablePackedLut(slice, posRef, Q, poolSlot) {
  const end = slice.byteLength;
  if (posRef.pos >= end) {
    throw new S6kFormatError('Truncated rANS32 frequency table header', 'TRUNCATED_RANS_TABLE');
  }
  const mode = slice[posRef.pos++];
  if (mode === 1) {
    if (posRef.pos >= end) {
      throw new S6kFormatError('Truncated rANS32 constant-symbol table', 'TRUNCATED_RANS_TABLE');
    }
    const sym = slice[posRef.pos++];
    if (sym >= Q) {
      throw new S6kFormatError(`Invalid rANS32 constant symbol ${sym} >= Q=${Q}`, 'INVALID_RANS_SYMBOL');
    }
    return { lut: null, constSym: sym, maxFreq: RANS_M };
  }
  const lut = _ransLutPool[poolSlot];
  let acc = 0;
  let maxFreq = 0;
  if (mode === 2) {
    if (posRef.pos >= end) {
      throw new S6kFormatError('Truncated rANS32 sparse count', 'TRUNCATED_RANS_TABLE');
    }
    const n = slice[posRef.pos++];
    if (n < 2 || n > Q) {
      throw new S6kFormatError(`Invalid rANS32 sparse symbol count n=${n} for Q=${Q}`, 'INVALID_RANS_TABLE');
    }
    if (posRef.pos + n * 3 > end) {
      throw new S6kFormatError('Truncated rANS32 sparse frequency table', 'TRUNCATED_RANS_TABLE');
    }
    _ransSymSeen.fill(0);
    for (let k = 0; k < n; k++) {
      const sym = slice[posRef.pos++];
      const f = slice[posRef.pos] | (slice[posRef.pos + 1] << 8);
      posRef.pos += 2;
      if (sym >= Q) {
        throw new S6kFormatError(`Invalid rANS32 symbol ${sym} >= Q=${Q}`, 'INVALID_RANS_SYMBOL');
      }
      const wIdx = sym >>> 5;
      const wBit = 1 << (sym & 31);
      if ((_ransSymSeen[wIdx] & wBit) !== 0) {
        throw new S6kFormatError(`Duplicate rANS32 symbol ${sym} in sparse table`, 'INVALID_RANS_TABLE');
      }
      _ransSymSeen[wIdx] |= wBit;
      if (f < 1 || f >= RANS_M || acc + f > RANS_M) {
        throw new S6kFormatError(`Invalid rANS32 frequency f=${f} (acc=${acc})`, 'INVALID_RANS_SUM');
      }
      if (f > maxFreq) maxFreq = f;
      const base = (sym & 0xff) | ((f & 0xfff) << 8);
      for (let d = 0; d < f; d++) lut[acc + d] = base | (d << 20);
      acc += f;
    }
  } else if (mode === 3) {
    if (posRef.pos + Q * 2 > end) {
      throw new S6kFormatError('Truncated rANS32 dense frequency table', 'TRUNCATED_RANS_TABLE');
    }
    for (let sym = 0; sym < Q; sym++) {
      const f = slice[posRef.pos] | (slice[posRef.pos + 1] << 8);
      posRef.pos += 2;
      if (f > 0) {
        if (f >= RANS_M || acc + f > RANS_M) {
          throw new S6kFormatError(`Invalid rANS32 dense frequency f=${f} (acc=${acc})`, 'INVALID_RANS_SUM');
        }
        if (f > maxFreq) maxFreq = f;
        const base = (sym & 0xff) | ((f & 0xfff) << 8);
        for (let d = 0; d < f; d++) lut[acc + d] = base | (d << 20);
        acc += f;
      }
    }
  } else {
    throw new S6kFormatError(`Invalid rANS32 table mode: ${mode}`, 'INVALID_RANS_MODE');
  }
  if (acc !== RANS_M) {
    throw new S6kFormatError(`Corrupt rANS32 frequency table: sum=${acc} != ${RANS_M}`, 'INVALID_RANS_SUM');
  }
  return { lut, constSym: 0, maxFreq };
}

export function rans4EncodeRgbaGroup(planes4, W, H, bits) {
  const Q = 1 << bits;
  const qMask = Q - 1;
  const N = W * H;

  const syms = [new Uint8Array(N), new Uint8Array(N), new Uint8Array(N), new Uint8Array(N)];
  const ctxs = [new Uint8Array(N), new Uint8Array(N), new Uint8Array(N), new Uint8Array(N)];
  const tables = [];

  for (let ch = 0; ch < 4; ch++) {
    const p = planes4[ch];
    const sy = syms[ch];
    const ct = ctxs[ch];
    const cnt0 = new Uint32Array(Q);
    const cnt1 = new Uint32Array(Q);

    let idx = 0;
    for (let y = 0; y < H; y++) {
      const hasTop = y > 0;
      const topRow = idx - W;
      for (let x = 0; x < W; x++) {
        const a = x > 0 ? p[idx - 1] : 0;
        const b = hasTop ? p[topRow + x] : 0;
        const c = (x > 0 && hasTop) ? p[topRow + x - 1] : 0;
        const mx = a >= b ? a : b;
        const mn = a <= b ? a : b;
        let pred = c >= mx ? mn : (c <= mn ? mx : (a + b - c));
        if (pred < 0) pred = 0;
        else if (pred > qMask) pred = qMask;

        const q = p[idx] & qMask;
        const sym = (q - pred) & qMask;
        sy[idx] = sym;
        if (a === c && b === c) {
          ct[idx] = 0;
          cnt0[sym]++;
        } else {
          ct[idx] = 1;
          cnt1[sym]++;
        }
        idx++;
      }
    }
    tables.push([quantizeFreqTable4096(cnt0, Q), quantizeFreqTable4096(cnt1, Q)]);
  }

  // Backward 4-way interleaved rANS32 encode (lanes 3 -> 2 -> 1 -> 0 so forward decode reads 0 -> 1 -> 2 -> 3)
  let s0 = RANS_L;
  let s1 = RANS_L;
  let s2 = RANS_L;
  let s3 = RANS_L;
  const u16Rev = [];
  const sy0 = syms[0], sy1 = syms[1], sy2 = syms[2], sy3 = syms[3];
  const ct0 = ctxs[0], ct1 = ctxs[1], ct2 = ctxs[2], ct3 = ctxs[3];
  const t0 = tables[0], t1 = tables[1], t2 = tables[2], t3 = tables[3];

  for (let i = N - 1; i >= 0; i--) {
    {
      const tb = t3[ct3[i]];
      if (!tb.isConst) {
        const sym = sy3[i];
        const f = tb.freq[sym];
        const xMax = f * 524288; // ((0x8000 >>> 12) << 16) * f <= 0x7ff80000 < 0x7fffffff!
        while (s3 >= xMax) { u16Rev.push(s3 & 0xffff); s3 >>>= 16; }
        s3 = Math.imul((s3 / f) | 0, RANS_M) + (s3 % f) + tb.cdf[sym];
      }
    }
    {
      const tb = t2[ct2[i]];
      if (!tb.isConst) {
        const sym = sy2[i];
        const f = tb.freq[sym];
        const xMax = f * 524288;
        while (s2 >= xMax) { u16Rev.push(s2 & 0xffff); s2 >>>= 16; }
        s2 = Math.imul((s2 / f) | 0, RANS_M) + (s2 % f) + tb.cdf[sym];
      }
    }
    {
      const tb = t1[ct1[i]];
      if (!tb.isConst) {
        const sym = sy1[i];
        const f = tb.freq[sym];
        const xMax = f * 524288;
        while (s1 >= xMax) { u16Rev.push(s1 & 0xffff); s1 >>>= 16; }
        s1 = Math.imul((s1 / f) | 0, RANS_M) + (s1 % f) + tb.cdf[sym];
      }
    }
    {
      const tb = t0[ct0[i]];
      if (!tb.isConst) {
        const sym = sy0[i];
        const f = tb.freq[sym];
        const xMax = f * 524288;
        while (s0 >= xMax) { u16Rev.push(s0 & 0xffff); s0 >>>= 16; }
        s0 = Math.imul((s0 / f) | 0, RANS_M) + (s0 % f) + tb.cdf[sym];
      }
    }
  }

  const headerArr = [];
  for (let ch = 0; ch < 4; ch++) {
    writeFreqTable(headerArr, tables[ch][0], Q);
    writeFreqTable(headerArr, tables[ch][1], Q);
  }
  const out = new Uint8Array(headerArr.length + 16 + u16Rev.length * 2);
  out.set(headerArr, 0);
  const dv = new DataView(out.buffer, out.byteOffset, out.byteLength);
  let pos = headerArr.length;
  dv.setUint32(pos + 0, s0 >>> 0, true);
  dv.setUint32(pos + 4, s1 >>> 0, true);
  dv.setUint32(pos + 8, s2 >>> 0, true);
  dv.setUint32(pos + 12, s3 >>> 0, true);
  pos += 16;
  for (let k = u16Rev.length - 1; k >= 0; k--) {
    const w = u16Rev[k];
    out[pos++] = w & 0xff;
    out[pos++] = (w >>> 8) & 0xff;
  }
  return out;
}

export function rans4DecodeRgbaGroup(sliceInput, W, H, bits, dstRgba, dstByteOffset = 0) {
  const slice = toUint8View(sliceInput, 'rANS32 RGBA group');
  if (!Number.isInteger(W) || !Number.isInteger(H) || W < 1 || H < 1
    || W > S6K_NTCB_LIMITS.MAX_GRID_DIM || H > S6K_NTCB_LIMITS.MAX_GRID_DIM
    || W * H > S6K_CODEC_LIMITS.MAX_RANS_PIXELS) {
    throw new S6kFormatError(`Invalid rANS32 group dimensions: ${W}x${H}`, 'INVALID_RANS_DIMS');
  }
  if (!Number.isInteger(bits) || bits < S6K_NTCB_LIMITS.MIN_BITS || bits > S6K_NTCB_LIMITS.MAX_BITS) {
    throw new S6kFormatError(`Invalid rANS32 bit depth: ${bits}`, 'INVALID_RANS_BITS');
  }
  if (!(dstRgba instanceof Uint8Array) || !Number.isSafeInteger(dstByteOffset) || dstByteOffset < 0
    || ((dstRgba.byteOffset + dstByteOffset) & 3) !== 0
    || dstByteOffset + W * H * 4 > dstRgba.byteLength) {
    throw new S6kFormatError('Invalid rANS32 destination RGBA buffer or alignment', 'INVALID_RANS_DST');
  }

  const Q = 1 << bits;
  const qMask = Q - 1;
  const posRef = { pos: 0 };
  const sliceLen = slice.byteLength;

  const t0F = readFreqTablePackedLut(slice, posRef, Q, 0);
  const t0E = readFreqTablePackedLut(slice, posRef, Q, 1);
  const t1F = readFreqTablePackedLut(slice, posRef, Q, 2);
  const t1E = readFreqTablePackedLut(slice, posRef, Q, 3);
  const t2F = readFreqTablePackedLut(slice, posRef, Q, 4);
  const t2E = readFreqTablePackedLut(slice, posRef, Q, 5);
  const t3F = readFreqTablePackedLut(slice, posRef, Q, 6);
  const t3E = readFreqTablePackedLut(slice, posRef, Q, 7);

  const l0F = t0F.lut, l0E = t0E.lut, k0F = t0F.constSym, k0E = t0E.constSym;
  const l1F = t1F.lut, l1E = t1E.lut, k1F = t1F.constSym, k1E = t1E.constSym;
  const l2F = t2F.lut, l2E = t2E.lut, k2F = t2F.constSym, k2E = t2E.constSym;
  const l3F = t3F.lut, l3E = t3E.lut, k3F = t3F.constSym, k3E = t3E.constSym;

  let ptr = posRef.pos;
  if (ptr + 16 > sliceLen) {
    throw new S6kFormatError('Truncated rANS32 initial states', 'TRUNCATED_RANS_STREAM');
  }
  const streamBytes = sliceLen - (ptr + 16);
  if ((streamBytes & 1) !== 0) {
    throw new S6kFormatError(`Odd rANS32 stream byte length: ${streamBytes}`, 'INVALID_RANS_STREAM');
  }

  // Strictly signed 31-bit positive Int32 states (0x8000 .. 0x7fffffff -> 0 HeapNumber boxing!)
  const dvS = new DataView(slice.buffer, slice.byteOffset + ptr, 16);
  const u0 = dvS.getUint32(0, true);
  const u1 = dvS.getUint32(4, true);
  const u2 = dvS.getUint32(8, true);
  const u3 = dvS.getUint32(12, true);
  if (u0 < RANS_L || u0 > 0x7fffffff || u1 < RANS_L || u1 > 0x7fffffff
    || u2 < RANS_L || u2 > 0x7fffffff || u3 < RANS_L || u3 > 0x7fffffff) {
    throw new S6kFormatError('Invalid rANS32 initial state (must lie in [0x8000, 0x7fffffff])', 'INVALID_RANS_STATE');
  }
  let s0 = u0 | 0;
  let s1 = u1 | 0;
  let s2 = u2 | 0;
  let s3 = u3 | 0;
  ptr += 16;

  // Information-theoretic lower-bound check before entering pixel decode loop
  const anyActive = Boolean(l0F || l0E || l1F || l1E || l2F || l2E || l3F || l3E);
  if (!anyActive) {
    if (streamBytes !== 0 || s0 !== RANS_L || s1 !== RANS_L || s2 !== RANS_L || s3 !== RANS_L) {
      throw new S6kFormatError('Corrupt constant-plane rANS32 stream', 'INVALID_RANS_STREAM');
    }
  } else {
    let minBitsPerPx = 0;
    if (l0F && l0E) { const mf = t0F.maxFreq >= t0E.maxFreq ? t0F.maxFreq : t0E.maxFreq; if (mf < RANS_M) minBitsPerPx += -Math.log2(mf / RANS_M); }
    if (l1F && l1E) { const mf = t1F.maxFreq >= t1E.maxFreq ? t1F.maxFreq : t1E.maxFreq; if (mf < RANS_M) minBitsPerPx += -Math.log2(mf / RANS_M); }
    if (l2F && l2E) { const mf = t2F.maxFreq >= t2E.maxFreq ? t2F.maxFreq : t2E.maxFreq; if (mf < RANS_M) minBitsPerPx += -Math.log2(mf / RANS_M); }
    if (l3F && l3E) { const mf = t3F.maxFreq >= t3E.maxFreq ? t3F.maxFreq : t3E.maxFreq; if (mf < RANS_M) minBitsPerPx += -Math.log2(mf / RANS_M); }
    const minExpectedBytes = Math.floor((0.85 * W * H * minBitsPerPx) / 8) - 32;
    if (minExpectedBytes > 0 && streamBytes < minExpectedBytes) {
      throw new S6kFormatError(
        `rANS32 stream too short for ${W}x${H} group: ${streamBytes} B < min ${minExpectedBytes} B`,
        'TRUNCATED_RANS_STREAM',
      );
    }
  }

  // Aligned signed Int32 RGBA pixel view (1 load + 1 store per 4 channels, 0 bit-31 HeapNumber boxing!)
  const u32 = new Int32Array(dstRgba.buffer, dstRgba.byteOffset + dstByteOffset, W * H);
  if (!anyActive && k0F === 0 && k0E === 0 && k1F === 0 && k1E === 0 && k2F === 0 && k2E === 0 && k3F === 0 && k3E === 0) {
    u32.fill(0);
    return { endStates: [s0, s1, s2, s3], bytesRead: ptr };
  }
  let dst32 = 0;

  // Row 0 (b = 0, c = 0 -> pred = a, ctx = (a === 0 ? flat : edge))
  {
    let a0 = 0, a1 = 0, a2 = 0, a3 = 0;
    for (let x = 0; x < W; x++) {
      let sym, p;
      {
        const isF = a0 === 0;
        const lut = isF ? l0F : l0E;
        if (lut) {
          p = lut[s0 & 0xfff];
          sym = p & 0xff;
          s0 = (Math.imul((p >>> 8) & 0xfff, s0 >> 12) + (p >>> 20)) | 0;
          if (s0 < 0x8000) { if (ptr >= sliceLen) throw new S6kFormatError('Truncated rANS32 stream', 'TRUNCATED_RANS_STREAM'); s0 = (s0 << 16) | slice[ptr] | (slice[ptr + 1] << 8); ptr += 2; }
        } else { sym = isF ? k0F : k0E; }
        a0 = (a0 + sym) & qMask;
      }
      {
        const isF = a1 === 0;
        const lut = isF ? l1F : l1E;
        if (lut) {
          p = lut[s1 & 0xfff];
          sym = p & 0xff;
          s1 = (Math.imul((p >>> 8) & 0xfff, s1 >> 12) + (p >>> 20)) | 0;
          if (s1 < 0x8000) { if (ptr >= sliceLen) throw new S6kFormatError('Truncated rANS32 stream', 'TRUNCATED_RANS_STREAM'); s1 = (s1 << 16) | slice[ptr] | (slice[ptr + 1] << 8); ptr += 2; }
        } else { sym = isF ? k1F : k1E; }
        a1 = (a1 + sym) & qMask;
      }
      {
        const isF = a2 === 0;
        const lut = isF ? l2F : l2E;
        if (lut) {
          p = lut[s2 & 0xfff];
          sym = p & 0xff;
          s2 = (Math.imul((p >>> 8) & 0xfff, s2 >> 12) + (p >>> 20)) | 0;
          if (s2 < 0x8000) { if (ptr >= sliceLen) throw new S6kFormatError('Truncated rANS32 stream', 'TRUNCATED_RANS_STREAM'); s2 = (s2 << 16) | slice[ptr] | (slice[ptr + 1] << 8); ptr += 2; }
        } else { sym = isF ? k2F : k2E; }
        a2 = (a2 + sym) & qMask;
      }
      {
        const isF = a3 === 0;
        const lut = isF ? l3F : l3E;
        if (lut) {
          p = lut[s3 & 0xfff];
          sym = p & 0xff;
          s3 = (Math.imul((p >>> 8) & 0xfff, s3 >> 12) + (p >>> 20)) | 0;
          if (s3 < 0x8000) { if (ptr >= sliceLen) throw new S6kFormatError('Truncated rANS32 stream', 'TRUNCATED_RANS_STREAM'); s3 = (s3 << 16) | slice[ptr] | (slice[ptr + 1] << 8); ptr += 2; }
        } else { sym = isF ? k3F : k3E; }
        a3 = (a3 + sym) & qMask;
      }
      u32[dst32++] = a0 | (a1 << 8) | (a2 << 16) | (a3 << 24);
    }
  }

  const allActive = Boolean(l0F && l0E && l1F && l1E && l2F && l2E && l3F && l3E);

  // Rows 1 .. H - 1
  if (allActive) {
    // Specialized ZERO-NULL-CHECK TurboFan Int32 fast path (99% of RGBA groups!)
    for (let y = 1; y < H; y++) {
      let top32 = dst32 - W;
      const tpx0 = u32[top32++];
      let c0 = tpx0 & 0xff;
      let c1 = (tpx0 >>> 8) & 0xff;
      let c2 = (tpx0 >>> 16) & 0xff;
      let c3 = (tpx0 >>> 24) & 0xff;

      let p;
      p = (c0 === 0 ? l0F : l0E)[s0 & 0xfff];
      s0 = (Math.imul((p >>> 8) & 0xfff, s0 >> 12) + (p >>> 20)) | 0;
      if (s0 < 0x8000) { if (ptr >= sliceLen) throw new S6kFormatError('Truncated rANS32 stream', 'TRUNCATED_RANS_STREAM'); s0 = (s0 << 16) | slice[ptr] | (slice[ptr + 1] << 8); ptr += 2; }
      let a0 = (c0 + (p & 0xff)) & qMask;

      p = (c1 === 0 ? l1F : l1E)[s1 & 0xfff];
      s1 = (Math.imul((p >>> 8) & 0xfff, s1 >> 12) + (p >>> 20)) | 0;
      if (s1 < 0x8000) { if (ptr >= sliceLen) throw new S6kFormatError('Truncated rANS32 stream', 'TRUNCATED_RANS_STREAM'); s1 = (s1 << 16) | slice[ptr] | (slice[ptr + 1] << 8); ptr += 2; }
      let a1 = (c1 + (p & 0xff)) & qMask;

      p = (c2 === 0 ? l2F : l2E)[s2 & 0xfff];
      s2 = (Math.imul((p >>> 8) & 0xfff, s2 >> 12) + (p >>> 20)) | 0;
      if (s2 < 0x8000) { if (ptr >= sliceLen) throw new S6kFormatError('Truncated rANS32 stream', 'TRUNCATED_RANS_STREAM'); s2 = (s2 << 16) | slice[ptr] | (slice[ptr + 1] << 8); ptr += 2; }
      let a2 = (c2 + (p & 0xff)) & qMask;

      p = (c3 === 0 ? l3F : l3E)[s3 & 0xfff];
      s3 = (Math.imul((p >>> 8) & 0xfff, s3 >> 12) + (p >>> 20)) | 0;
      if (s3 < 0x8000) { if (ptr >= sliceLen) throw new S6kFormatError('Truncated rANS32 stream', 'TRUNCATED_RANS_STREAM'); s3 = (s3 << 16) | slice[ptr] | (slice[ptr + 1] << 8); ptr += 2; }
      let a3 = (c3 + (p & 0xff)) & qMask;

      u32[dst32++] = a0 | (a1 << 8) | (a2 << 16) | (a3 << 24);

      for (let x = 1; x < W; x++) {
        const tpx = u32[top32++];
        let b, mx, mn, pred;

        b = tpx & 0xff;
        if (a0 === c0 && b === c0) {
          p = l0F[s0 & 0xfff];
          s0 = (Math.imul((p >>> 8) & 0xfff, s0 >> 12) + (p >>> 20)) | 0;
          if (s0 < 0x8000) { if (ptr >= sliceLen) throw new S6kFormatError('Truncated rANS32 stream', 'TRUNCATED_RANS_STREAM'); s0 = (s0 << 16) | slice[ptr] | (slice[ptr + 1] << 8); ptr += 2; }
          a0 = (a0 + (p & 0xff)) & qMask;
        } else {
          p = l0E[s0 & 0xfff];
          s0 = (Math.imul((p >>> 8) & 0xfff, s0 >> 12) + (p >>> 20)) | 0;
          if (s0 < 0x8000) { if (ptr >= sliceLen) throw new S6kFormatError('Truncated rANS32 stream', 'TRUNCATED_RANS_STREAM'); s0 = (s0 << 16) | slice[ptr] | (slice[ptr + 1] << 8); ptr += 2; }
          mx = a0 >= b ? a0 : b; mn = a0 <= b ? a0 : b;
          pred = c0 >= mx ? mn : (c0 <= mn ? mx : (a0 + b - c0));
          if (pred < 0) pred = 0; else if (pred > qMask) pred = qMask;
          a0 = (pred + (p & 0xff)) & qMask;
        }
        c0 = b;

        b = (tpx >>> 8) & 0xff;
        if (a1 === c1 && b === c1) {
          p = l1F[s1 & 0xfff];
          s1 = (Math.imul((p >>> 8) & 0xfff, s1 >> 12) + (p >>> 20)) | 0;
          if (s1 < 0x8000) { if (ptr >= sliceLen) throw new S6kFormatError('Truncated rANS32 stream', 'TRUNCATED_RANS_STREAM'); s1 = (s1 << 16) | slice[ptr] | (slice[ptr + 1] << 8); ptr += 2; }
          a1 = (a1 + (p & 0xff)) & qMask;
        } else {
          p = l1E[s1 & 0xfff];
          s1 = (Math.imul((p >>> 8) & 0xfff, s1 >> 12) + (p >>> 20)) | 0;
          if (s1 < 0x8000) { if (ptr >= sliceLen) throw new S6kFormatError('Truncated rANS32 stream', 'TRUNCATED_RANS_STREAM'); s1 = (s1 << 16) | slice[ptr] | (slice[ptr + 1] << 8); ptr += 2; }
          mx = a1 >= b ? a1 : b; mn = a1 <= b ? a1 : b;
          pred = c1 >= mx ? mn : (c1 <= mn ? mx : (a1 + b - c1));
          if (pred < 0) pred = 0; else if (pred > qMask) pred = qMask;
          a1 = (pred + (p & 0xff)) & qMask;
        }
        c1 = b;

        b = (tpx >>> 16) & 0xff;
        if (a2 === c2 && b === c2) {
          p = l2F[s2 & 0xfff];
          s2 = (Math.imul((p >>> 8) & 0xfff, s2 >> 12) + (p >>> 20)) | 0;
          if (s2 < 0x8000) { if (ptr >= sliceLen) throw new S6kFormatError('Truncated rANS32 stream', 'TRUNCATED_RANS_STREAM'); s2 = (s2 << 16) | slice[ptr] | (slice[ptr + 1] << 8); ptr += 2; }
          a2 = (a2 + (p & 0xff)) & qMask;
        } else {
          p = l2E[s2 & 0xfff];
          s2 = (Math.imul((p >>> 8) & 0xfff, s2 >> 12) + (p >>> 20)) | 0;
          if (s2 < 0x8000) { if (ptr >= sliceLen) throw new S6kFormatError('Truncated rANS32 stream', 'TRUNCATED_RANS_STREAM'); s2 = (s2 << 16) | slice[ptr] | (slice[ptr + 1] << 8); ptr += 2; }
          mx = a2 >= b ? a2 : b; mn = a2 <= b ? a2 : b;
          pred = c2 >= mx ? mn : (c2 <= mn ? mx : (a2 + b - c2));
          if (pred < 0) pred = 0; else if (pred > qMask) pred = qMask;
          a2 = (pred + (p & 0xff)) & qMask;
        }
        c2 = b;

        b = (tpx >>> 24) & 0xff;
        if (a3 === c3 && b === c3) {
          p = l3F[s3 & 0xfff];
          s3 = (Math.imul((p >>> 8) & 0xfff, s3 >> 12) + (p >>> 20)) | 0;
          if (s3 < 0x8000) { if (ptr >= sliceLen) throw new S6kFormatError('Truncated rANS32 stream', 'TRUNCATED_RANS_STREAM'); s3 = (s3 << 16) | slice[ptr] | (slice[ptr + 1] << 8); ptr += 2; }
          a3 = (a3 + (p & 0xff)) & qMask;
        } else {
          p = l3E[s3 & 0xfff];
          s3 = (Math.imul((p >>> 8) & 0xfff, s3 >> 12) + (p >>> 20)) | 0;
          if (s3 < 0x8000) { if (ptr >= sliceLen) throw new S6kFormatError('Truncated rANS32 stream', 'TRUNCATED_RANS_STREAM'); s3 = (s3 << 16) | slice[ptr] | (slice[ptr + 1] << 8); ptr += 2; }
          mx = a3 >= b ? a3 : b; mn = a3 <= b ? a3 : b;
          pred = c3 >= mx ? mn : (c3 <= mn ? mx : (a3 + b - c3));
          if (pred < 0) pred = 0; else if (pred > qMask) pred = qMask;
          a3 = (pred + (p & 0xff)) & qMask;
        }
        c3 = b;

        u32[dst32++] = a0 | (a1 << 8) | (a2 << 16) | (a3 << 24);
      }
    }
  } else {
    // General path supporting constant-context planes (0 stream bits!)
    for (let y = 1; y < H; y++) {
      let top32 = dst32 - W;
      const tpx0 = u32[top32++];
      let c0 = tpx0 & 0xff;
      let c1 = (tpx0 >>> 8) & 0xff;
      let c2 = (tpx0 >>> 16) & 0xff;
      let c3 = (tpx0 >>> 24) & 0xff;

      let a0, a1, a2, a3, sym, p;
      {
        const isF = c0 === 0, lut = isF ? l0F : l0E;
        if (lut) { p = lut[s0 & 0xfff]; sym = p & 0xff; s0 = (Math.imul((p >>> 8) & 0xfff, s0 >> 12) + (p >>> 20)) | 0; if (s0 < 0x8000) { if (ptr >= sliceLen) throw new S6kFormatError('Truncated rANS32 stream', 'TRUNCATED_RANS_STREAM'); s0 = (s0 << 16) | slice[ptr] | (slice[ptr + 1] << 8); ptr += 2; } } else sym = isF ? k0F : k0E;
        a0 = (c0 + sym) & qMask;
      }
      {
        const isF = c1 === 0, lut = isF ? l1F : l1E;
        if (lut) { p = lut[s1 & 0xfff]; sym = p & 0xff; s1 = (Math.imul((p >>> 8) & 0xfff, s1 >> 12) + (p >>> 20)) | 0; if (s1 < 0x8000) { if (ptr >= sliceLen) throw new S6kFormatError('Truncated rANS32 stream', 'TRUNCATED_RANS_STREAM'); s1 = (s1 << 16) | slice[ptr] | (slice[ptr + 1] << 8); ptr += 2; } } else sym = isF ? k1F : k1E;
        a1 = (c1 + sym) & qMask;
      }
      {
        const isF = c2 === 0, lut = isF ? l2F : l2E;
        if (lut) { p = lut[s2 & 0xfff]; sym = p & 0xff; s2 = (Math.imul((p >>> 8) & 0xfff, s2 >> 12) + (p >>> 20)) | 0; if (s2 < 0x8000) { if (ptr >= sliceLen) throw new S6kFormatError('Truncated rANS32 stream', 'TRUNCATED_RANS_STREAM'); s2 = (s2 << 16) | slice[ptr] | (slice[ptr + 1] << 8); ptr += 2; } } else sym = isF ? k2F : k2E;
        a2 = (c2 + sym) & qMask;
      }
      {
        const isF = c3 === 0, lut = isF ? l3F : l3E;
        if (lut) { p = lut[s3 & 0xfff]; sym = p & 0xff; s3 = (Math.imul((p >>> 8) & 0xfff, s3 >> 12) + (p >>> 20)) | 0; if (s3 < 0x8000) { if (ptr >= sliceLen) throw new S6kFormatError('Truncated rANS32 stream', 'TRUNCATED_RANS_STREAM'); s3 = (s3 << 16) | slice[ptr] | (slice[ptr + 1] << 8); ptr += 2; } } else sym = isF ? k3F : k3E;
        a3 = (c3 + sym) & qMask;
      }
      u32[dst32++] = a0 | (a1 << 8) | (a2 << 16) | (a3 << 24);

      for (let x = 1; x < W; x++) {
        const tpx = u32[top32++];
        let b, mx, mn, pred;

        b = tpx & 0xff;
        if (a0 === c0 && b === c0) {
          if (l0F) { p = l0F[s0 & 0xfff]; sym = p & 0xff; s0 = (Math.imul((p >>> 8) & 0xfff, s0 >> 12) + (p >>> 20)) | 0; if (s0 < 0x8000) { if (ptr >= sliceLen) throw new S6kFormatError('Truncated rANS32 stream', 'TRUNCATED_RANS_STREAM'); s0 = (s0 << 16) | slice[ptr] | (slice[ptr + 1] << 8); ptr += 2; } } else sym = k0F;
          a0 = (a0 + sym) & qMask;
        } else {
          if (l0E) { p = l0E[s0 & 0xfff]; sym = p & 0xff; s0 = (Math.imul((p >>> 8) & 0xfff, s0 >> 12) + (p >>> 20)) | 0; if (s0 < 0x8000) { if (ptr >= sliceLen) throw new S6kFormatError('Truncated rANS32 stream', 'TRUNCATED_RANS_STREAM'); s0 = (s0 << 16) | slice[ptr] | (slice[ptr + 1] << 8); ptr += 2; } } else sym = k0E;
          mx = a0 >= b ? a0 : b; mn = a0 <= b ? a0 : b;
          pred = c0 >= mx ? mn : (c0 <= mn ? mx : (a0 + b - c0));
          if (pred < 0) pred = 0; else if (pred > qMask) pred = qMask;
          a0 = (pred + sym) & qMask;
        }
        c0 = b;

        b = (tpx >>> 8) & 0xff;
        if (a1 === c1 && b === c1) {
          if (l1F) { p = l1F[s1 & 0xfff]; sym = p & 0xff; s1 = (Math.imul((p >>> 8) & 0xfff, s1 >> 12) + (p >>> 20)) | 0; if (s1 < 0x8000) { if (ptr >= sliceLen) throw new S6kFormatError('Truncated rANS32 stream', 'TRUNCATED_RANS_STREAM'); s1 = (s1 << 16) | slice[ptr] | (slice[ptr + 1] << 8); ptr += 2; } } else sym = k1F;
          a1 = (a1 + sym) & qMask;
        } else {
          if (l1E) { p = l1E[s1 & 0xfff]; sym = p & 0xff; s1 = (Math.imul((p >>> 8) & 0xfff, s1 >> 12) + (p >>> 20)) | 0; if (s1 < 0x8000) { if (ptr >= sliceLen) throw new S6kFormatError('Truncated rANS32 stream', 'TRUNCATED_RANS_STREAM'); s1 = (s1 << 16) | slice[ptr] | (slice[ptr + 1] << 8); ptr += 2; } } else sym = k1E;
          mx = a1 >= b ? a1 : b; mn = a1 <= b ? a1 : b;
          pred = c1 >= mx ? mn : (c1 <= mn ? mx : (a1 + b - c1));
          if (pred < 0) pred = 0; else if (pred > qMask) pred = qMask;
          a1 = (pred + sym) & qMask;
        }
        c1 = b;

        b = (tpx >>> 16) & 0xff;
        if (a2 === c2 && b === c2) {
          if (l2F) { p = l2F[s2 & 0xfff]; sym = p & 0xff; s2 = (Math.imul((p >>> 8) & 0xfff, s2 >> 12) + (p >>> 20)) | 0; if (s2 < 0x8000) { if (ptr >= sliceLen) throw new S6kFormatError('Truncated rANS32 stream', 'TRUNCATED_RANS_STREAM'); s2 = (s2 << 16) | slice[ptr] | (slice[ptr + 1] << 8); ptr += 2; } } else sym = k2F;
          a2 = (a2 + sym) & qMask;
        } else {
          if (l2E) { p = l2E[s2 & 0xfff]; sym = p & 0xff; s2 = (Math.imul((p >>> 8) & 0xfff, s2 >> 12) + (p >>> 20)) | 0; if (s2 < 0x8000) { if (ptr >= sliceLen) throw new S6kFormatError('Truncated rANS32 stream', 'TRUNCATED_RANS_STREAM'); s2 = (s2 << 16) | slice[ptr] | (slice[ptr + 1] << 8); ptr += 2; } } else sym = k2E;
          mx = a2 >= b ? a2 : b; mn = a2 <= b ? a2 : b;
          pred = c2 >= mx ? mn : (c2 <= mn ? mx : (a2 + b - c2));
          if (pred < 0) pred = 0; else if (pred > qMask) pred = qMask;
          a2 = (pred + sym) & qMask;
        }
        c2 = b;

        b = (tpx >>> 24) & 0xff;
        if (a3 === c3 && b === c3) {
          if (l3F) { p = l3F[s3 & 0xfff]; sym = p & 0xff; s3 = (Math.imul((p >>> 8) & 0xfff, s3 >> 12) + (p >>> 20)) | 0; if (s3 < 0x8000) { if (ptr >= sliceLen) throw new S6kFormatError('Truncated rANS32 stream', 'TRUNCATED_RANS_STREAM'); s3 = (s3 << 16) | slice[ptr] | (slice[ptr + 1] << 8); ptr += 2; } } else sym = k3F;
          a3 = (a3 + sym) & qMask;
        } else {
          if (l3E) { p = l3E[s3 & 0xfff]; sym = p & 0xff; s3 = (Math.imul((p >>> 8) & 0xfff, s3 >> 12) + (p >>> 20)) | 0; if (s3 < 0x8000) { if (ptr >= sliceLen) throw new S6kFormatError('Truncated rANS32 stream', 'TRUNCATED_RANS_STREAM'); s3 = (s3 << 16) | slice[ptr] | (slice[ptr + 1] << 8); ptr += 2; } } else sym = k3E;
          mx = a3 >= b ? a3 : b; mn = a3 <= b ? a3 : b;
          pred = c3 >= mx ? mn : (c3 <= mn ? mx : (a3 + b - c3));
          if (pred < 0) pred = 0; else if (pred > qMask) pred = qMask;
          a3 = (pred + sym) & qMask;
        }
        c3 = b;

        u32[dst32++] = a0 | (a1 << 8) | (a2 << 16) | (a3 << 24);
      }
    }
  }
  if (ptr !== sliceLen) {
    throw new S6kFormatError(`rANS32 stream length mismatch: read ${ptr} B of ${sliceLen} B`, 'RANS_LENGTH_MISMATCH');
  }
  if (s0 !== RANS_L || s1 !== RANS_L || s2 !== RANS_L || s3 !== RANS_L) {
    throw new S6kFormatError('rANS32 terminal state mismatch (corrupt bitstream)', 'INVALID_RANS_TERMINAL');
  }
  return { endStates: [s0, s1, s2, s3], bytesRead: ptr };
}

function buildNtcbPbrWeightsF32({
  outMean, outStd, extMean, extStd, slots,
  emissiveIntensity, emissiveRamp, alphaCutoff, alphaSlope, alphaCoverage0,
}) {
  const w = new Float32Array(S6K_NCA_HEADER_WORDS);
  w.set(outMean.subarray(0, 8), 0);
  w.set(outStd.subarray(0, 8), 8);
  for (let i = 0; i < 4; i++) {
    w[176 + i] = extMean[i] || 0;
    w[180 + i] = extStd[i] || 0;
  }
  w[184] = slots.metallicSlot;
  w[185] = slots.thicknessSlot;
  w[186] = slots.opacitySlot;
  w[187] = slots.emissiveSlot;
  w[188] = slots.anisoSlot;
  w[189] = slots.emissiveMode;
  w[190] = emissiveIntensity;
  w[191] = slots.channelMask;
  for (let s = 0; s < 3; s++) {
    w[192 + s * 4 + 0] = emissiveRamp[s * 3 + 0] || 0;
    w[192 + s * 4 + 1] = emissiveRamp[s * 3 + 1] || 0;
    w[192 + s * 4 + 2] = emissiveRamp[s * 3 + 2] || 0;
    w[192 + s * 4 + 3] = 0.0;
  }
  w[204] = alphaCutoff;
  w[205] = alphaSlope;
  w[206] = alphaCoverage0;
  w[207] = 0.0;
  return w;
}

function buildNtcbGpuMlpF32({ g0Min, g0Scale, g1Min, g1Scale, w0_q, w0_s, b0, w1_q, w1_s, b1, w2_q, w2_s, b2 }) {
  const u = new Float32Array(S6K_NTCB_LIMITS.GPU_WORDS);
  // v[0..3]: 255 * g0Scale, v[4..7]: g0Min
  for (let i = 0; i < 16; i++) {
    u[0 + i] = g0Scale[i] * 255.0;
    u[16 + i] = g0Min[i];
  }
  // v[8..9]: 255 * g1Scale, v[10..11]: g1Min
  for (let i = 0; i < 8; i++) {
    u[32 + i] = g1Scale[i] * 255.0;
    u[40 + i] = g1Min[i];
  }
  // v[12..15]: b2
  for (let i = 0; i < 16; i++) u[48 + i] = b2[i];

  // v[16..911] [64..3647]: W0[64 x 56]
  for (let h = 0; h < 64; h++) {
    const sc = w0_s[h];
    const row = h * 56;
    for (let i = 0; i < 56; i++) u[64 + row + i] = w0_q[row + i] * sc;
  }
  // v[912..927] [3648..3711]: b0[64]
  for (let h = 0; h < 64; h++) u[3648 + h] = b0[h];

  // v[928..1951] [3712..7807]: W1[64 x 64]
  for (let j = 0; j < 64; j++) {
    const sc = w1_s[j];
    const row = j * 64;
    for (let k = 0; k < 64; k++) u[3712 + row + k] = w1_q[row + k] * sc;
  }
  // v[1952..1967] [7808..7871]: b1[64]
  for (let j = 0; j < 64; j++) u[7808 + j] = b1[j];

  // v[1968..2223] [7872..8895]: W2_T[64 x 16] (transposed from [16, 64]!)
  for (let c = 0; c < 16; c++) {
    const sc = w2_s[c];
    const srcRow = c * 64;
    for (let j = 0; j < 64; j++) u[7872 + j * 16 + c] = w2_q[srcRow + j] * sc;
  }
  return u;
}

export function encodeNtcbSection(ntcb) {
  const C0 = ntcb.C0 ?? S6K_NTCB_LIMITS.C0;
  const C1 = ntcb.C1 ?? S6K_NTCB_LIMITS.C1;
  const H_mlp = ntcb.H_mlp ?? S6K_NTCB_LIMITS.H_MLP;
  const numHidden = ntcb.numHidden ?? S6K_NTCB_LIMITS.NUM_HIDDEN;
  const W0 = ntcb.W0 | 0;
  const H0 = ntcb.H0 | 0;
  const W1 = ntcb.W1 | 0;
  const H1 = ntcb.H1 | 0;
  const bits0 = ntcb.bits0 | 0;
  const bits1 = ntcb.bits1 | 0;

  if (C0 !== 16 || C1 !== 8 || H_mlp !== 64 || numHidden !== 2) {
    throw new RangeError(`Unsupported NTCB MLP/channel config: C0=${C0}, C1=${C1}, H_mlp=${H_mlp}, numHidden=${numHidden}`);
  }
  if (W0 < 16 || H0 < 16 || W1 < 16 || H1 < 16 || W0 > 2048 || H0 > 2048 || W1 > 2048 || H1 > 2048) {
    throw new RangeError(`Invalid NTCB grid dims: G0=${W0}x${H0}, G1=${W1}x${H1}`);
  }
  if (bits0 < 2 || bits0 > 8 || bits1 < 2 || bits1 > 8) {
    throw new RangeError(`Invalid NTCB bit depths: bits0=${bits0}, bits1=${bits1}`);
  }

  const slots = resolveChannelSlots(ntcb.channelMask ?? 0);
  const K_ext = slots.extCount;
  const borderClamp = Boolean(ntcb.borderClamp || ((ntcb.flags ?? 0) & S6K_NTCB_FLAG.BORDER_CLAMP));
  const hasFineNca = Boolean(ntcb.hasFineNca || ((ntcb.flags ?? 0) & S6K_NTCB_FLAG.HAS_FINE_NCA));
  const hasAlphaMeta = Boolean((slots.channelMask & S6K_CHANNEL_MASK.OPACITY) || ntcb.alphaCutoff !== undefined || ((ntcb.flags ?? 0) & S6K_NTCB_FLAG.ALPHA_META));
  const hasEmissiveHdr = Boolean(slots.emissiveMode !== S6K_EMISSIVE_MODE.NONE || ntcb.emissiveIntensity !== undefined || ((ntcb.flags ?? 0) & S6K_NTCB_FLAG.EMISSIVE_HDR));
  const hasEmissiveRamp = Boolean(slots.channelMask & S6K_CHANNEL_MASK.EMISSIVE_RAMP);

  const flags = (borderClamp ? S6K_NTCB_FLAG.BORDER_CLAMP : 0)
    | (hasFineNca ? S6K_NTCB_FLAG.HAS_FINE_NCA : 0)
    | (hasAlphaMeta ? S6K_NTCB_FLAG.ALPHA_META : 0)
    | (hasEmissiveHdr ? S6K_NTCB_FLAG.EMISSIVE_HDR : 0);

  // Encode MLP Q8 weights via ABAC32 (~7.5-8.0 KiB)
  const mlpBytes = abac32EncodeNcapSymbols([
    { data: ntcb.w0_q, bits: 8, unsigned: false },
    { data: ntcb.w1_q, bits: 8, unsigned: false },
    { data: ntcb.w2_q, bits: 8, unsigned: false },
  ]);

  // Encode G0 (4 RGBA groups) & G1 (2 RGBA groups) via 4-way RGBA-group 2D-MED + M=4096 rANS32!
  const g0PlaneLen = W0 * H0;
  const g1PlaneLen = W1 * H1;
  const g0Groups = [];
  for (let grp = 0; grp < 4; grp++) {
    const planes = [0, 1, 2, 3].map((k) => {
      const c = grp * 4 + k;
      return ntcb.g0_q.subarray(c * g0PlaneLen, (c + 1) * g0PlaneLen);
    });
    g0Groups.push(rans4EncodeRgbaGroup(planes, W0, H0, bits0));
  }
  const g1Groups = [];
  for (let grp = 0; grp < 2; grp++) {
    const planes = [0, 1, 2, 3].map((k) => {
      const c = grp * 4 + k;
      return ntcb.g1_q.subarray(c * g1PlaneLen, (c + 1) * g1PlaneLen);
    });
    g1Groups.push(rans4EncodeRgbaGroup(planes, W1, H1, bits1));
  }

  const headBytes = 20
    + (16 + K_ext * 2) * 2
    + (hasAlphaMeta ? 6 : 0)
    + (hasEmissiveHdr ? (2 + (hasEmissiveRamp ? 18 : 0)) : 0)
    + (16 * 2 + 8 * 2) * 2       // g0Min, g0Scale, g1Min, g1Scale
    + (64 * 4 + 16 * 2) * 2      // w0_s, b0, w1_s, b1, w2_s, b2
    + 4;                         // u32 mlpBytes.length

  let g0TotalBytes = 0;
  for (const g of g0Groups) g0TotalBytes += 4 + g.byteLength;
  let g1TotalBytes = 0;
  for (const g of g1Groups) g1TotalBytes += 4 + g.byteLength;

  const totalLen = headBytes + mlpBytes.byteLength + g0TotalBytes + g1TotalBytes;
  const out = new Uint8Array(totalLen);
  const dv = new DataView(out.buffer);

  dv.setUint8(0, 6);
  dv.setUint8(1, flags);
  dv.setUint8(2, slots.channelMask);
  dv.setUint8(3, (bits0 & 0x0f) | ((bits1 & 0x0f) << 4));
  dv.setUint16(4, W0, true);
  dv.setUint16(6, H0, true);
  dv.setUint16(8, W1, true);
  dv.setUint16(10, H1, true);
  dv.setUint8(12, C0);
  dv.setUint8(13, C1);
  dv.setUint8(14, H_mlp);
  dv.setUint8(15, numHidden);
  dv.setUint16(16, f32ToF16(ntcb.maxResidual ?? 0.0), true);
  dv.setUint16(18, 0, true);

  let pos = 20;
  const writeF16Arr = (arr, n) => {
    for (let i = 0; i < n; i++) {
      dv.setUint16(pos, f32ToF16(arr?.[i] ?? 0), true);
      pos += 2;
    }
  };

  writeF16Arr(ntcb.outMean, 8);
  writeF16Arr(ntcb.outStd, 8);
  if (K_ext > 0) {
    writeF16Arr(ntcb.extMean ?? [0, 0, 0, 0], K_ext);
    writeF16Arr(ntcb.extStd ?? [0, 0, 0, 0], K_ext);
  }
  if (hasAlphaMeta) {
    dv.setUint16(pos, f32ToF16(ntcb.alphaCutoff ?? 0.5), true); pos += 2;
    dv.setUint16(pos, f32ToF16(ntcb.alphaSlope ?? 2.5), true); pos += 2;
    dv.setUint16(pos, f32ToF16(ntcb.alphaCoverage0 ?? 1.0), true); pos += 2;
  }
  if (hasEmissiveHdr) {
    dv.setUint16(pos, f32ToF16(ntcb.emissiveIntensity ?? 1.0), true); pos += 2;
    if (hasEmissiveRamp) writeF16Arr(ntcb.emissiveRamp ?? [0.4, 0.05, 0, 0.9, 0.35, 0.02, 1, 0.92, 0.65], 9);
  }

  writeF16Arr(ntcb.g0Min, 16);
  writeF16Arr(ntcb.g0Scale, 16);
  writeF16Arr(ntcb.g1Min, 8);
  writeF16Arr(ntcb.g1Scale, 8);
  writeF16Arr(ntcb.w0_s, 64);
  writeF16Arr(ntcb.b0, 64);
  writeF16Arr(ntcb.w1_s, 64);
  writeF16Arr(ntcb.b1, 64);
  writeF16Arr(ntcb.w2_s, 16);
  writeF16Arr(ntcb.b2, 16);

  dv.setUint32(pos, mlpBytes.byteLength, true); pos += 4;
  out.set(mlpBytes, pos); pos += mlpBytes.byteLength;

  for (const g of g0Groups) {
    dv.setUint32(pos, g.byteLength, true); pos += 4;
    out.set(g, pos); pos += g.byteLength;
  }
  for (const g of g1Groups) {
    dv.setUint32(pos, g.byteLength, true); pos += 4;
    out.set(g, pos); pos += g.byteLength;
  }

  return {
    bytes: out,
    stats: {
      headerBytes: headBytes,
      mlpBytes: mlpBytes.byteLength,
      g0Bytes: g0TotalBytes,
      g1Bytes: g1TotalBytes,
      totalBytes: out.byteLength,
    },
  };
}

export function decodeNtcbSection(sliceInput) {
  const slice = toUint8View(sliceInput, 'NTCB section');
  if (slice.byteLength < 20) {
    throw new S6kFormatError(`Truncated NTCB header: ${slice.byteLength} B < 20 B`, 'TRUNCATED_NTCB');
  }
  const dv = new DataView(slice.buffer, slice.byteOffset, slice.byteLength);
  const version = dv.getUint8(0);
  if (version !== 6) {
    throw new S6kFormatError(`Unsupported NTCB version: ${version}`, 'UNSUPPORTED_NTCB_VERSION');
  }
  const flags = dv.getUint8(1);
  const validNtcbFlags = S6K_NTCB_FLAG.BORDER_CLAMP
    | S6K_NTCB_FLAG.HAS_FINE_NCA
    | S6K_NTCB_FLAG.ALPHA_META
    | S6K_NTCB_FLAG.EMISSIVE_HDR;
  if ((flags & ~validNtcbFlags) !== 0) {
    throw new S6kFormatError(`Invalid NTCB flags: 0x${flags.toString(16)} (reserved bits set)`, 'INVALID_NTCB_FLAGS');
  }
  const channelMask = dv.getUint8(2);
  const bitsPacked = dv.getUint8(3);
  const bits0 = bitsPacked & 0x0f;
  const bits1 = (bitsPacked >>> 4) & 0x0f;
  const W0 = dv.getUint16(4, true);
  const H0 = dv.getUint16(6, true);
  const W1 = dv.getUint16(8, true);
  const H1 = dv.getUint16(10, true);
  const C0 = dv.getUint8(12);
  const C1 = dv.getUint8(13);
  const H_mlp = dv.getUint8(14);
  const numHidden = dv.getUint8(15);
  const maxResidual = f16ToF32(dv.getUint16(16, true));
  const reserved18 = dv.getUint16(18, true);

  if (reserved18 !== 0) {
    throw new S6kFormatError(`Invalid NTCB reserved bytes[18..19]=0x${reserved18.toString(16)}`, 'INVALID_NTCB_FLAGS');
  }
  if (!Number.isFinite(maxResidual) || maxResidual < 0) {
    throw new S6kFormatError(`Invalid NTCB maxResidual: ${maxResidual}`, 'NON_FINITE_FLOAT');
  }
  if (C0 !== S6K_NTCB_LIMITS.C0 || C1 !== S6K_NTCB_LIMITS.C1
    || H_mlp !== S6K_NTCB_LIMITS.H_MLP || numHidden !== S6K_NTCB_LIMITS.NUM_HIDDEN) {
    throw new S6kFormatError(
      `Unsupported NTCB MLP/channel config: C0=${C0}, C1=${C1}, H_mlp=${H_mlp}, numHidden=${numHidden}`,
      'INVALID_NTCB_CONFIG',
    );
  }
  if (bits0 < S6K_NTCB_LIMITS.MIN_BITS || bits0 > S6K_NTCB_LIMITS.MAX_BITS
    || bits1 < S6K_NTCB_LIMITS.MIN_BITS || bits1 > S6K_NTCB_LIMITS.MAX_BITS) {
    throw new S6kFormatError(`Invalid NTCB bit depths: bits0=${bits0}, bits1=${bits1}`, 'INVALID_NTCB_BITS');
  }
  if (W0 < S6K_NTCB_LIMITS.MIN_GRID_DIM || H0 < S6K_NTCB_LIMITS.MIN_GRID_DIM
    || W1 < S6K_NTCB_LIMITS.MIN_GRID_DIM || H1 < S6K_NTCB_LIMITS.MIN_GRID_DIM
    || W0 > S6K_NTCB_LIMITS.MAX_GRID_DIM || H0 > S6K_NTCB_LIMITS.MAX_GRID_DIM
    || W1 > S6K_NTCB_LIMITS.MAX_GRID_DIM || H1 > S6K_NTCB_LIMITS.MAX_GRID_DIM) {
    throw new S6kFormatError(`Invalid NTCB grid dimensions: G0=${W0}x${H0}, G1=${W1}x${H1}`, 'INVALID_NTCB_DIMS');
  }
  const g0LayerBytes = W0 * H0 * 4;
  const g1LayerBytes = W1 * H1 * 4;
  if (4 * g0LayerBytes + 2 * g1LayerBytes > S6K_CODEC_LIMITS.MAX_NTCB_RGBA_BYTES) {
    throw new S6kFormatError(
      `NTCB unpacked grid allocation exceeds ${S6K_CODEC_LIMITS.MAX_NTCB_RGBA_BYTES} B limit`,
      'INVALID_NTCB_DIMS',
    );
  }

  const slots = validateChannelMaskStrict(channelMask, 'NTCB');
  const K_ext = slots.extCount;
  const borderClamp = (flags & S6K_NTCB_FLAG.BORDER_CLAMP) !== 0;
  const hasFineNca = (flags & S6K_NTCB_FLAG.HAS_FINE_NCA) !== 0;
  const hasAlphaMeta = (flags & S6K_NTCB_FLAG.ALPHA_META) !== 0;
  const hasEmissiveHdr = (flags & S6K_NTCB_FLAG.EMISSIVE_HDR) !== 0;
  const hasEmissiveRamp = hasEmissiveHdr && ((channelMask & S6K_CHANNEL_MASK.EMISSIVE_RAMP) !== 0);
  const auxType = (channelMask & S6K_CHANNEL_MASK.METALLIC)
    ? S6K_AUX_TYPE.METALLIC
    : ((channelMask & S6K_CHANNEL_MASK.THICKNESS) ? S6K_AUX_TYPE.TRANSLUCENCY : S6K_AUX_TYPE.NONE);

  // Upfront exact header + structural framing check BEFORE decoding MLP or allocating G0/G1 buffers!
  const headerBytes = 20
    + (16 + K_ext * 2) * 2
    + (hasAlphaMeta ? 6 : 0)
    + (hasEmissiveHdr ? (2 + (hasEmissiveRamp ? 18 : 0)) : 0)
    + (16 * 2 + 8 * 2) * 2
    + (64 * 4 + 16 * 2) * 2;
  if (slice.byteLength < headerBytes + 4) {
    throw new S6kFormatError(`Truncated NTCB header/metadata: ${slice.byteLength} B < ${headerBytes + 4} B`, 'TRUNCATED_NTCB');
  }

  let scan = headerBytes;
  const mlpLen = dv.getUint32(scan, true);
  scan += 4;
  if (mlpLen < 4 || scan + mlpLen > slice.byteLength) {
    throw new S6kFormatError(`Invalid NTCB MLP payload length: ${mlpLen}`, 'TRUNCATED_NTCB');
  }
  const mlpOff = scan;
  scan += mlpLen;

  const g0Specs = [];
  let g0EncodedBytes = 0;
  for (let grp = 0; grp < 4; grp++) {
    if (scan + 4 > slice.byteLength) {
      throw new S6kFormatError(`Truncated NTCB G0[${grp}] length field`, 'TRUNCATED_NTCB');
    }
    const grpLen = dv.getUint32(scan, true);
    scan += 4;
    if (grpLen < 32 || scan + grpLen > slice.byteLength) {
      throw new S6kFormatError(`Invalid NTCB G0[${grp}] payload length: ${grpLen}`, 'TRUNCATED_NTCB');
    }
    g0Specs.push({ off: scan, len: grpLen });
    scan += grpLen;
    g0EncodedBytes += 4 + grpLen;
  }

  const g1Specs = [];
  let g1EncodedBytes = 0;
  for (let grp = 0; grp < 2; grp++) {
    if (scan + 4 > slice.byteLength) {
      throw new S6kFormatError(`Truncated NTCB G1[${grp}] length field`, 'TRUNCATED_NTCB');
    }
    const grpLen = dv.getUint32(scan, true);
    scan += 4;
    if (grpLen < 32 || scan + grpLen > slice.byteLength) {
      throw new S6kFormatError(`Invalid NTCB G1[${grp}] payload length: ${grpLen}`, 'TRUNCATED_NTCB');
    }
    g1Specs.push({ off: scan, len: grpLen });
    scan += grpLen;
    g1EncodedBytes += 4 + grpLen;
  }

  if (scan !== slice.byteLength) {
    throw new S6kFormatError(`NTCB section length mismatch: framed ${scan} B != ${slice.byteLength} B`, 'NTCB_LENGTH_MISMATCH');
  }

  // Preflight all 6 rANS32 group headers + Shannon lower bounds BEFORE allocating multi-MB RGBA grids!
  for (let grp = 0; grp < 4; grp++) {
    preflightRans4Group(slice.subarray(g0Specs[grp].off, g0Specs[grp].off + g0Specs[grp].len), W0, H0, bits0);
  }
  for (let grp = 0; grp < 2; grp++) {
    preflightRans4Group(slice.subarray(g1Specs[grp].off, g1Specs[grp].off + g1Specs[grp].len), W1, H1, bits1);
  }

  let pos = 20;
  const readF16 = () => {
    const v = f16ToF32(dv.getUint16(pos, true));
    pos += 2;
    if (!Number.isFinite(v)) {
      throw new S6kFormatError(`Non-finite IEEE-754 f16 value in NTCB header at byte ${pos - 2}`, 'NON_FINITE_FLOAT');
    }
    return v;
  };
  const readF16Arr = (n) => {
    const out = new Float32Array(n);
    for (let i = 0; i < n; i++) out[i] = readF16();
    return out;
  };

  const outMean = readF16Arr(8);
  const outStd = readF16Arr(8);
  const extMean = new Float32Array(4);
  const extStd = new Float32Array(4);
  if (K_ext > 0) {
    extMean.set(readF16Arr(K_ext), 0);
    extStd.set(readF16Arr(K_ext), 0);
  }

  let alphaCutoff = 0.5;
  let alphaSlope = 2.5;
  let alphaCoverage0 = 1.0;
  if (hasAlphaMeta) {
    alphaCutoff = readF16();
    alphaSlope = readF16();
    alphaCoverage0 = readF16();
  }

  let emissiveIntensity = 1.0;
  let emissiveRamp = new Float32Array(9);
  if (hasEmissiveHdr) {
    emissiveIntensity = readF16();
    if (hasEmissiveRamp) {
      emissiveRamp = readF16Arr(9);
    }
  }

  const g0Min = readF16Arr(16);
  const g0Scale = readF16Arr(16);
  const g1Min = readF16Arr(8);
  const g1Scale = readF16Arr(8);
  const w0_s = readF16Arr(64);
  const b0 = readF16Arr(64);
  const w1_s = readF16Arr(64);
  const b1 = readF16Arr(64);
  const w2_s = readF16Arr(16);
  const b2 = readF16Arr(16);

  const [w0_q, w1_q, w2_q] = abac32DecodeNcapSymbols(slice.subarray(mlpOff, mlpOff + mlpLen), [
    { len: 64 * 56, bits: 8, unsigned: false },
    { len: 64 * 64, bits: 8, unsigned: false },
    { len: 16 * 64, bits: 8, unsigned: false },
  ]);

  const g0Rgba = new Uint8Array(4 * g0LayerBytes);
  for (let grp = 0; grp < 4; grp++) {
    const { off, len } = g0Specs[grp];
    rans4DecodeRgbaGroup(slice.subarray(off, off + len), W0, H0, bits0, g0Rgba, grp * g0LayerBytes);
  }

  const g1Rgba = new Uint8Array(2 * g1LayerBytes);
  for (let grp = 0; grp < 2; grp++) {
    const { off, len } = g1Specs[grp];
    rans4DecodeRgbaGroup(slice.subarray(off, off + len), W1, H1, bits1, g1Rgba, grp * g1LayerBytes);
  }

  const uNtcF32 = buildNtcbGpuMlpF32({ g0Min, g0Scale, g1Min, g1Scale, w0_q, w0_s, b0, w1_q, w1_s, b1, w2_q, w2_s, b2 });
  const pbrWeightsF32 = buildNtcbPbrWeightsF32({
    outMean, outStd, extMean, extStd, slots,
    emissiveIntensity, emissiveRamp, alphaCutoff, alphaSlope, alphaCoverage0,
  });

  const activeAuxSlot = slots.metallicSlot >= 0 ? slots.metallicSlot : (slots.thicknessSlot >= 0 ? slots.thicknessSlot : 0);

  return {
    version,
    flags,
    borderClamp,
    hasFineNca,
    channelMask,
    slots,
    auxType,
    auxMean: auxType > 0 ? extMean[activeAuxSlot] : 0,
    auxStd: auxType > 0 ? extStd[activeAuxSlot] : 0,
    W0, H0, C0, bits0,
    W1, H1, C1, bits1,
    H_mlp, numHidden,
    maxResidual,
    outMean, outStd,
    extMean, extStd,
    alphaCutoff, alphaSlope, alphaCoverage0,
    emissiveIntensity, emissiveRamp,
    g0Min, g0Scale, g1Min, g1Scale,
    g0Rgba,
    g1Rgba,
    uNtcF32,
    pbrWeightsF32,
    byteBreakdown: { mlpBytes: mlpLen, g0Bytes: g0EncodedBytes, g1Bytes: g1EncodedBytes, totalBytes: slice.byteLength },
  };
}

// -----------------------------------------------------------------------------
// Encode / Decode Full .s6k v2.0-v6.0 Binary Container (CORE + NCAP + NTCB!)
// -----------------------------------------------------------------------------
export function encodeS6k({
  slug = 'material',
  profile = S6K_PROFILE.CLASSIC_6K,
  flags = 0,
  seed = 311,
  nativeResLog2 = 12,
  haloPx = 64,
  physSizeM = 1.0,
  heightScaleM = 0.08,
  coreF32,
  extraSections = {}, // { HARM?, ATOM?, MPDE?, OT3P?, NCAP?, NTCB? }
  useAbac = true,
}) {
  if (!(coreF32 instanceof Float32Array) || coreF32.length !== CORE_WORDS) {
    throw new Error(`coreF32 must be Float32Array(${CORE_WORDS}), got ${coreF32?.length}`);
  }

  const secSpecs = [{ fourcc: S6K_FOURCC.CORE, data: coreF32, kind: 'core' }];
  for (const [name, payload] of Object.entries(extraSections)) {
    if (!payload) continue;
    const fourcc = S6K_FOURCC[name];
    if (!fourcc) throw new Error(`Unknown .s6k section: ${name}`);
    if (name === 'NCAP') {
      secSpecs.push({ fourcc, data: payload, kind: 'ncap' });
    } else if (name === 'NTCB') {
      secSpecs.push({ fourcc, data: payload, kind: 'ntcb' });
    } else if (payload.length > 0) {
      secSpecs.push({ fourcc, data: payload, kind: 'f32' });
    }
  }

  const encodedSecs = secSpecs.map((s) => {
    if (s.kind === 'ncap') {
      const { bytes, gpuWords } = encodeNcapSection(s.data);
      return { fourcc: s.fourcc, codec: S6K_CODEC.ABAC32_NCAP, words: gpuWords, bytes };
    }
    if (s.kind === 'ntcb') {
      const { bytes } = encodeNtcbSection(s.data);
      return { fourcc: s.fourcc, codec: S6K_CODEC.RANS_NTCB, words: 0, bytes };
    }
    const plane = encodeF16PlaneBytes(s.data, s.kind === 'core');
    if (useAbac) {
      const abac = abac32Encode(plane);
      if (abac.length < plane.length) {
        return { fourcc: s.fourcc, codec: S6K_CODEC.ABAC32_F16, words: s.data.length, bytes: abac };
      }
    }
    return { fourcc: s.fourcc, codec: S6K_CODEC.F16_DELTA_TRANSPOSE, words: s.data.length, bytes: plane };
  });

  const headerBytes = 64;
  const dirBytes = encodedSecs.length * 16;
  let payloadTotal = 0;
  for (const s of encodedSecs) payloadTotal += s.bytes.length;
  const totalBytes = headerBytes + dirBytes + payloadTotal;

  const buf = new ArrayBuffer(totalBytes);
  const dv = new DataView(buf);
  const u8 = new Uint8Array(buf);

  // 64-byte LE header
  dv.setUint32(0x00, S6K_MAGIC, true);
  dv.setUint16(0x04, S6K_VERSION_MAJOR, true);
  dv.setUint16(0x06, S6K_VERSION_MINOR, true);
  dv.setUint16(0x08, profile, true);
  dv.setUint16(0x0a, flags, true);
  dv.setUint32(0x0c, totalBytes, true);
  dv.setUint32(0x10, 0, true); // crc32c filled below
  dv.setUint32(0x14, seed >>> 0, true);
  dv.setUint16(0x18, nativeResLog2, true);
  dv.setUint16(0x1a, haloPx, true);
  dv.setUint16(0x1c, encodedSecs.length, true);
  dv.setUint16(0x1e, CORE_WORDS, true);
  dv.setFloat32(0x20, physSizeM, true);
  dv.setFloat32(0x24, heightScaleM, true);
  const slugBytes = new TextEncoder().encode(slug.slice(0, 23));
  u8.set(slugBytes, 0x28);

  // Directory + Payload
  let dataOff = headerBytes + dirBytes;
  for (let i = 0; i < encodedSecs.length; i++) {
    const s = encodedSecs[i];
    const dirOff = headerBytes + i * 16;
    dv.setUint32(dirOff + 0, s.fourcc, true);
    dv.setUint16(dirOff + 4, s.codec, true);
    dv.setUint16(dirOff + 6, s.words, true);
    dv.setUint32(dirOff + 8, dataOff, true);
    dv.setUint32(dirOff + 12, s.bytes.length, true);
    u8.set(s.bytes, dataOff);
    dataOff += s.bytes.length;
  }

  const checksum = crc32c(u8, 0x14, totalBytes);
  dv.setUint32(0x10, checksum, true);
  return u8;
}

export function decodeS6k(input) {
  const u8 = toUint8View(input, '.s6k file');
  if (u8.byteLength < S6K_CODEC_LIMITS.HEADER_BYTES) {
    throw new S6kFormatError('Invalid .s6k: file smaller than 64-byte header', 'TRUNCATED_HEADER');
  }
  if (u8.byteLength > S6K_CODEC_LIMITS.MAX_FILE_BYTES) {
    throw new S6kFormatError(
      `Invalid .s6k: file size ${u8.byteLength} B exceeds ${S6K_CODEC_LIMITS.MAX_FILE_BYTES} B limit`,
      'FILE_TOO_LARGE',
    );
  }
  const dv = new DataView(u8.buffer, u8.byteOffset, u8.byteLength);

  const magic = dv.getUint32(0x00, true);
  if (magic !== S6K_MAGIC) {
    throw new S6kFormatError(`Invalid .s6k magic: 0x${magic.toString(16)}`, 'BAD_MAGIC');
  }
  const major = dv.getUint16(0x04, true);
  const minor = dv.getUint16(0x06, true);
  if (major !== S6K_VERSION_MAJOR) {
    throw new S6kFormatError(`Unsupported .s6k major version: ${major}`, 'UNSUPPORTED_VERSION');
  }

  const profile = dv.getUint16(0x08, true);
  if (profile > S6K_PROFILE.NTC_1536K) {
    throw new S6kFormatError(`Invalid .s6k profile: ${profile}`, 'INVALID_PROFILE');
  }
  const flags = dv.getUint16(0x0a, true);
  const totalBytes = dv.getUint32(0x0c, true);
  if (totalBytes !== u8.byteLength) {
    throw new S6kFormatError(`.s6k size mismatch: header=${totalBytes} B, actual=${u8.byteLength} B`, 'SIZE_MISMATCH');
  }
  const expectedCrc = dv.getUint32(0x10, true);
  const actualCrc = crc32c(u8, 0x14, totalBytes);
  if (expectedCrc !== actualCrc) {
    throw new S6kFormatError(
      `.s6k CRC32C mismatch: header=0x${expectedCrc.toString(16)}, actual=0x${actualCrc.toString(16)}`,
      'CRC_MISMATCH',
    );
  }

  const seed = dv.getUint32(0x14, true);
  const nativeResLog2 = dv.getUint16(0x18, true);
  const haloPx = dv.getUint16(0x1a, true);
  const sectionCount = dv.getUint16(0x1c, true);
  const coreWords = dv.getUint16(0x1e, true);
  const physSizeM = dv.getFloat32(0x20, true);
  const heightScaleM = dv.getFloat32(0x24, true);

  if (nativeResLog2 > S6K_CODEC_LIMITS.MAX_NATIVE_RES_LOG2) {
    throw new S6kFormatError(`Invalid .s6k nativeResLog2: ${nativeResLog2}`, 'INVALID_HEADER');
  }
  if (haloPx > S6K_CODEC_LIMITS.MAX_HALO_PX) {
    throw new S6kFormatError(`Invalid .s6k haloPx: ${haloPx}`, 'INVALID_HEADER');
  }
  if (coreWords !== CORE_WORDS) {
    throw new S6kFormatError(`Invalid .s6k coreWords: ${coreWords} (expected ${CORE_WORDS})`, 'INVALID_CORE_WORDS');
  }
  if (!Number.isFinite(physSizeM) || !Number.isFinite(heightScaleM)) {
    throw new S6kFormatError('Invalid .s6k non-finite physical scale in header', 'NON_FINITE_FLOAT');
  }
  if (sectionCount < 1 || sectionCount > S6K_CODEC_LIMITS.MAX_SECTIONS) {
    throw new S6kFormatError(
      `Invalid .s6k sectionCount: ${sectionCount} (must be 1..${S6K_CODEC_LIMITS.MAX_SECTIONS})`,
      'INVALID_SECTION_COUNT',
    );
  }
  const dirEnd = S6K_CODEC_LIMITS.HEADER_BYTES + sectionCount * S6K_CODEC_LIMITS.DIR_ENTRY_BYTES;
  if (dirEnd > totalBytes) {
    throw new S6kFormatError(
      `Truncated .s6k section directory: needs ${dirEnd} B, file is ${totalBytes} B`,
      'TRUNCATED_DIRECTORY',
    );
  }

  const slugRaw = u8.subarray(0x28, 0x40);
  const nul = slugRaw.indexOf(0);
  const slug = new TextDecoder().decode(nul >= 0 ? slugRaw.subarray(0, nul) : slugRaw);

  // Upfront directory bounds & schema validation BEFORE decoding any section payload!
  const fourccToName = Object.fromEntries(Object.entries(S6K_FOURCC).map(([k, v]) => [v, k]));
  const seenFourcc = new Set();
  const dirEntries = [];
  let hasCore = false;

  for (let i = 0; i < sectionCount; i++) {
    const dirOff = S6K_CODEC_LIMITS.HEADER_BYTES + i * S6K_CODEC_LIMITS.DIR_ENTRY_BYTES;
    const fourcc = dv.getUint32(dirOff + 0, true);
    const codec = dv.getUint16(dirOff + 4, true);
    const words = dv.getUint16(dirOff + 6, true);
    const offset = dv.getUint32(dirOff + 8, true);
    const length = dv.getUint32(dirOff + 12, true);
    const name = fourccToName[fourcc] || `0x${fourcc.toString(16)}`;
    const isCore = fourcc === S6K_FOURCC.CORE;

    if (seenFourcc.has(fourcc)) {
      throw new S6kFormatError(`Duplicate .s6k section: ${name}`, 'DUPLICATE_SECTION');
    }
    seenFourcc.add(fourcc);

    if (codec > S6K_CODEC.RANS_NTCB) {
      throw new S6kFormatError(`Unsupported .s6k section codec: ${codec} (section ${name})`, 'UNSUPPORTED_CODEC');
    }
    if (offset < dirEnd || offset > totalBytes || length === 0 || offset + length > totalBytes) {
      throw new S6kFormatError(
        `Section ${name} out of bounds: offset=${offset}, length=${length}, file=${totalBytes} B`,
        'SECTION_OUT_OF_BOUNDS',
      );
    }

    if (isCore) {
      hasCore = true;
      if (codec !== S6K_CODEC.RAW_F32 && codec !== S6K_CODEC.F16_DELTA_TRANSPOSE && codec !== S6K_CODEC.ABAC32_F16) {
        throw new S6kFormatError(`Invalid codec ${codec} for CORE section`, 'INVALID_SECTION_CODEC');
      }
      if (words !== CORE_WORDS) {
        throw new S6kFormatError(`Invalid CORE section words=${words} (expected ${CORE_WORDS})`, 'INVALID_CORE_WORDS');
      }
    }

    if (codec === S6K_CODEC.ABAC32_NCAP) {
      if (fourcc !== S6K_FOURCC.NCAP) {
        throw new S6kFormatError(`Codec ABAC32_NCAP used on non-NCAP section ${name}`, 'INVALID_SECTION_CODEC');
      }
      if (words > S6K_CODEC_LIMITS.MAX_SECTION_WORDS) {
        throw new S6kFormatError(`Invalid NCAP section words=${words}`, 'INVALID_SECTION_WORDS');
      }
    } else if (codec === S6K_CODEC.RANS_NTCB) {
      if (fourcc !== S6K_FOURCC.NTCB) {
        throw new S6kFormatError(`Codec RANS_NTCB used on non-NTCB section ${name}`, 'INVALID_SECTION_CODEC');
      }
      if (words !== 0) {
        throw new S6kFormatError(`Invalid NTCB section words=${words} (expected 0)`, 'INVALID_SECTION_WORDS');
      }
    } else if (codec === S6K_CODEC.RAW_F32) {
      if (words < 1 || words > S6K_CODEC_LIMITS.MAX_F32_SECTION_WORDS) {
        throw new S6kFormatError(`Invalid RAW_F32 section ${name} words=${words}`, 'INVALID_SECTION_WORDS');
      }
      if (length !== words * 4) {
        throw new S6kFormatError(`RAW_F32 section ${name} length=${length} != ${words * 4}`, 'RAW_F32_LENGTH_MISMATCH');
      }
    } else if (codec === S6K_CODEC.F16_DELTA_TRANSPOSE) {
      if (words < 1 || words > S6K_CODEC_LIMITS.MAX_F32_SECTION_WORDS) {
        throw new S6kFormatError(`Invalid F16 section ${name} words=${words}`, 'INVALID_SECTION_WORDS');
      }
      if (length !== words * 2) {
        throw new S6kFormatError(`F16 section ${name} length=${length} != ${words * 2}`, 'F16_LENGTH_MISMATCH');
      }
    } else if (codec === S6K_CODEC.ABAC32_F16) {
      if (words < 1 || words > S6K_CODEC_LIMITS.MAX_F32_SECTION_WORDS) {
        throw new S6kFormatError(`Invalid ABAC32_F16 section ${name} words=${words}`, 'INVALID_SECTION_WORDS');
      }
      if (length < 4) {
        throw new S6kFormatError(`Truncated ABAC32_F16 section ${name}: ${length} B < 4 B`, 'TRUNCATED_ABAC32');
      }
    }

    dirEntries.push({ fourcc, codec, words, offset, length, name, isCore });
  }

  if (!hasCore) {
    throw new S6kFormatError('.s6k missing CORE section', 'MISSING_CORE');
  }

  const sections = {};
  const sectionStats = [];
  let coreF32 = null;

  for (const entry of dirEntries) {
    const { codec, words, offset, length, name, isCore } = entry;
    const slice = u8.subarray(offset, offset + length);

    let decodedSec;
    if (codec === S6K_CODEC.ABAC32_NCAP) {
      decodedSec = decodeNcapSection(slice);
      const expectedV5 = decodedSec.gpuWeightsF32.length;
      const bodyWords = decodedSec.hiddenH * (80 + decodedSec.numLevels + 1);
      const validLegacyWords = !decodedSec.isV5 && (words === 160 + bodyWords || words === 144 + bodyWords);
      if (words !== 0 && words !== expectedV5 && !validLegacyWords) {
        throw new S6kFormatError(
          `NCAP directory words=${words} != decoded gpuWords=${expectedV5}`,
          'INVALID_SECTION_WORDS',
        );
      }
    } else if (codec === S6K_CODEC.RANS_NTCB) {
      decodedSec = decodeNtcbSection(slice);
    } else if (codec === S6K_CODEC.RAW_F32) {
      decodedSec = new Float32Array(slice.buffer.slice(slice.byteOffset, slice.byteOffset + slice.byteLength));
      for (let k = 0; k < decodedSec.length; k++) {
        if (!Number.isFinite(decodedSec[k])) {
          throw new S6kFormatError(`Non-finite float32 in section ${name} at word ${k}`, 'NON_FINITE_FLOAT');
        }
      }
    } else if (codec === S6K_CODEC.F16_DELTA_TRANSPOSE) {
      decodedSec = decodeF16PlaneBytes(slice, words, isCore);
    } else {
      const plane = abac32Decode(slice, words * 2);
      decodedSec = decodeF16PlaneBytes(plane, words, isCore);
    }

    if (isCore) coreF32 = decodedSec;
    else sections[name] = decodedSec;
    sectionStats.push({ name, codec, words, encodedBytes: length });
  }

  return {
    magic,
    version: `${major}.${minor}`,
    profile,
    flags,
    totalBytes,
    crc32c: actualCrc,
    seed,
    nativeResLog2,
    haloPx,
    coreWords,
    physSizeM,
    heightScaleM,
    slug,
    coreF32,
    sections,
    sectionStats,
  };
}
