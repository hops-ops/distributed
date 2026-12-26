# Synth-6K Binary Container Format Specification (`.s6k`)

**Container Magic:** `"S6K2"` (`0x324B3653` little-endian)  
**Container Version:** `2.0` (`versionMajor = 2`, `versionMinor = 0`)  
**Supported Material Tiers:** Tier 1 Classic (`<= 6 KiB`), Tier 1 Ultra (`<= 16 KiB`), Tier 2 Blueprint (`<= 160 KiB`), Tier 3 NTC (`<= 1.5 MiB` default / up to `16 MiB` container safety ceiling)  
**Reference Implementation:** `src/s6k-schema.js` and `src/s6k-codec.js`

This document specifies the complete binary wire layout, entropy codecs, quantization math, validation rules, and hard limits of the `.s6k` format with enough precision to implement an independent, bit-exact third-party decoder in C, C++, Rust, C#, Python, or GDScript.

---

## 1. Conventions & Primitive Types

- **Byte Order:** All multi-byte integers (`u16`, `u32`), FourCC identifiers, and floating-point values (`f16`, `f32`) are stored in **little-endian** byte order, **except** the `ABAC32` range-coder byte stream (Section 5.3 & 5.4), which shifts bytes MSB-first (big-endian).
- **Integer Types:** `u8` (unsigned 8-bit), `i8` (two's-complement signed 8-bit), `u16` (unsigned 16-bit LE), `u32` (unsigned 32-bit LE).
- **Floating-Point Types:**
  - `f32`: IEEE-754 binary32 (little-endian).
  - `f16`: IEEE-754 binary16 (little-endian `u16`: 1 sign bit, 5 exponent bits biased by 15, 10 mantissa bits).
    - `e == 0, m == 0`: signed zero (`±0.0`).
    - `e == 0, m != 0`: subnormal `(-1)^s * 2^(-14) * (m / 1024)`.
    - `1 <= e <= 30`: normal `(-1)^s * 2^(e - 15) * (1 + m / 1024)`.
    - `e == 31`: `±Infinity` (`m == 0`) or `NaN` (`m != 0`). **Conforming decoders MUST reject non-finite (`NaN` or `±Infinity`) `f16` or `f32` values in headers and sections.**
    - Conforming encoders convert non-finite inputs to `0x0000`, round normal/subnormal values to nearest-even, and clamp overflow to `±65504.0` (`0x7BFF` / `0xFBFF`).

---

## 2. File Layout & 64-Byte Container Header

Every `.s6k` file consists of three contiguous regions:

```
+--------------------------------------------+ 0x00
| 64-byte Container Header ("S6K2")          |
+--------------------------------------------+ 0x40
| Section Directory (16 * sectionCount B)    |
+--------------------------------------------+ 0x40 + 16 * sectionCount
| Section Payloads (variable length)         |
+--------------------------------------------+ totalBytes
```

### 2.1 Header Fields (`0x00..0x3F`)

| Offset | Size | Type | Field | Valid Values & Semantics |
|---:|---:|---|---|---|
| `0x00` | 4 | `u32` | `magic` | MUST equal `0x324B3653` (ASCII `"S6K2"`). |
| `0x04` | 2 | `u16` | `versionMajor` | MUST equal `2`. |
| `0x06` | 2 | `u16` | `versionMinor` | Currently `0` (minor increments are backward-compatible within major `2`). |
| `0x08` | 2 | `u16` | `profile` | `0 = CLASSIC_6K`, `1 = ULTRA_16K`, `2 = BLUEPRINT_160K`, `3 = NTC_1536K`. Values `> 3` MUST be rejected. |
| `0x0A` | 2 | `u16` | `flags` | Container-level bitflags (currently `0`). |
| `0x0C` | 4 | `u32` | `totalBytes` | Total byte length of the `.s6k` file. MUST equal the actual input buffer length and `64 <= totalBytes <= 16,777,216`. |
| `0x10` | 4 | `u32` | `crc32c` | Castagnoli CRC32C computed over bytes `[0x14 .. totalBytes)` (Section 3). |
| `0x14` | 4 | `u32` | `seed` | Default synthesis PRNG seed (unsigned 32-bit). |
| `0x18` | 2 | `u16` | `nativeResLog2` | Log2 of native authoring resolution (`0..16`, typically `12` for `4096`). |
| `0x1A` | 2 | `u16` | `haloPx` | Seamless tile halo padding in pixels (`0..1024`, typically `64`). |
| `0x1C` | 2 | `u16` | `sectionCount` | Number of 16-byte directory entries (`1..16`). MUST satisfy `64 + 16 * sectionCount <= totalBytes`. |
| `0x1E` | 2 | `u16` | `coreWords` | Unpacked `CORE` float32 word count. MUST equal `2176`. |
| `0x20` | 4 | `f32` | `physSizeM` | Physical tile size in metres (MUST be finite). |
| `0x24` | 4 | `f32` | `heightScaleM` | Peak displacement amplitude in metres (MUST be finite). |
| `0x28` | 24 | `u8[24]` | `slug` | UTF-8 material slug, NUL-terminated (up to 23 UTF-8 bytes; trailing bytes zero-padded). |

---

## 3. Integrity Checksum (`CRC32C`)

Bytes `[0x14 .. totalBytes)` are protected by **CRC-32C (Castagnoli)**:

- **Polynomial:** `0x1EDC6F41` (bit-reversed / LSB-first: `0x82F63B78`)
- **Initial Value:** `0xFFFFFFFF`
- **Reflected Input / Output:** `true` / `true`
- **Final XOR:** `0xFFFFFFFF`
- **Standard Check Vector:** `crc32c("123456789") == 0xE3069283`

Note that bytes `0x00..0x13` (`magic`, `version`, `profile`, `flags`, `totalBytes`, `crc32c`) are validated explicitly before CRC verification and are excluded from the CRC byte range. Decoders MUST reject any file whose computed CRC32C does not match the `u32` at `0x10`.

---

## 4. Section Directory (`0x40 .. 0x40 + 16 * sectionCount - 1`)

Each directory entry is **16 bytes**:

| Offset | Size | Type | Field | Description |
|---:|---:|---|---|---|
| `+0x00` | 4 | `u32` | `fourcc` | 4-byte ASCII section tag (little-endian `u32`). |
| `+0x04` | 2 | `u16` | `codec` | Section payload codec ID (`0..4`, Section 5). |
| `+0x06` | 2 | `u16` | `words` | Unpacked `f32` word count (`2176` for `CORE`; GPU word count for `NCAP`; `0` for `NTCB`; `1..4096` for float sections). |
| `+0x08` | 4 | `u32` | `offset` | Byte offset of section payload from start of file. |
| `+0x0C` | 4 | `u32` | `length` | Encoded byte length of section payload. |

### 4.1 Defined FourCC Section Tags

| Tag | LE `u32` | Allowed Codecs | `words` Constraint | Role |
|---|---:|---|---|---|
| `"CORE"` | `0x45524F43` | `0`, `1`, `2` | `== 2176` | **Required.** Classic/Ultra synthesis parameters + live-control metadata. |
| `"HARM"` | `0x4D524148` | `0`, `1`, `2` | `1..384` (up to `4096`) | Optional Ultra extra harmonics (`<= 48 × 8` f32s). |
| `"ATOM"` | `0x4D4F5441` | `0`, `1`, `2` | `1..864` (up to `4096`) | Optional Ultra extra bent-atom prototypes (`<= 72 × 12` f32s). |
| `"MPDE"` | `0x4544504D` | `0`, `1`, `2` | `1..4096` | Optional Ultra local micro-PDE readout weights. |
| `"OT3P"` | `0x5033544F` | `0`, `1`, `2` | `1..497` (up to `4096`) | Optional Ultra pass-3 7D FOBI-OT (`49 + 7*64 = 497` f32s). |
| `"NCAP"` | `0x5041434E` | `3` (`ABAC32_NCAP`) | `0`, `expectedV5`, or legacy `144/160 + body` (Section 6.2) | Full-PBR multi-scale Neural Cellular Automaton weights (Tier 1 Classic/Ultra, or Tier 2 Blueprint fine residual NCA). |
| `"NTCB"` | `0x4243544E` | `4` (`RANS_NTCB`) | `== 0` | v6.0 Neural Texture Compression / Blueprint latent pyramid + 2-hidden-layer MLP (Tier 2 & Tier 3). |

### 4.2 Mandatory Upfront Directory Validation

Before decoding any section payload, a conforming decoder MUST validate every entry `i` in `0 .. sectionCount - 1`:

1. `fourcc` MUST NOT appear more than once in the directory (no duplicate sections).
2. `codec` MUST be in `0..4`.
3. `offset >= 64 + 16 * sectionCount`, `offset <= totalBytes`, `length > 0`, and `offset + length <= totalBytes` (using 64-bit / overflow-safe addition).
4. A `"CORE"` section MUST be present, MUST use codec `0`, `1`, or `2`, and MUST have `words == 2176`.
5. Codec `3` (`ABAC32_NCAP`) MUST only appear on `"NCAP"` (`words <= 32768`); Codec `4` (`RANS_NTCB`) MUST only appear on `"NTCB"` (`words == 0`).
6. Codec `0` (`RAW_F32`) MUST have `1 <= words <= 4096` and `length == words * 4`.
7. Codec `1` (`F16_DELTA_TRANSPOSE`) MUST have `1 <= words <= 4096` and `length == words * 2`.
8. Codec `2` (`ABAC32_F16`) MUST have `1 <= words <= 4096` and `length >= 4`.

---

## 5. Section Codecs (`0..4`)

| ID | Constant | Payload Encoding |
|---:|---|---|
| `0` | `RAW_F32` | Uncompressed little-endian `f32[words]`. Every float MUST be finite. |
| `1` | `F16_DELTA_TRANSPOSE` | Byte-plane transposed IEEE-754 `f16[words]` (+ OT-knot delta coding on `CORE`). |
| `2` | `ABAC32_F16` | `ABAC32` byte-stream compression over a Codec 1 byte-plane buffer of length `words * 2`. |
| `3` | `ABAC32_NCAP` | `NCAP` binary header + 5-segment sign-magnitude `ABAC32` weight bitstream (Section 6.2). |
| `4` | `RANS_NTCB` | `NTCB` binary header + 3-segment `ABAC32` MLP weights + 6 interleaved `rANS32` + 2D-MED RGBA latent groups (Section 6.3). |

### 5.1 Codec 1: `F16_DELTA_TRANSPOSE`

Given an encoded slice `plane` of exact byte length `2 * words`:

1. **Untranspose high/low bytes** into `u16[words]`:
   ```c
   for (int i = 0; i < words; i++) {
     u16[i] = ((uint16_t)plane[i] << 8) | plane[words + i];
   }
   ```
2. **Inverse monotone OT-knot delta** (ONLY when `fourcc == "CORE"` and `words >= 2128`):
   - For each curve `t` in `0..13` (7 curves at `OT_KNOTS1 = 1456`, 7 curves at `OT_KNOTS2 = 1792`), each with 48 knots:
     ```c
     int base = 1456 + t * 48;
     for (int k = 1; k < 48; k++) {
       u16[base + k] = (u16[base + k] + u16[base + k - 1]) & 0xFFFF;
     }
     ```
3. **Convert `u16[i]` -> `f32[i]`** via IEEE-754 binary16 conversion. Reject any non-finite value (`NaN` / `±Inf`).
4. **Magic-word snap** (ONLY when `fourcc == "CORE"` and `words == 2176`):
   - If `fabsf(f32[0] - 6002.0f) <= 16.0f`, snap `f32[0] = 6002.0f` (compensates for f16 quantization of `6002.0`, whose nearest f16 is `6000.0`).

### 5.2 Codec 2: `ABAC32_F16` (32-Bit Adaptive Binary Arithmetic Coder)

Decodes `rawLen = words * 2` bytes from `packed[0..plen-1]` (`plen >= 4`), then runs Codec 1 inverse transform.

#### State & Initialization
- `uint32_t lo = 0, hi = 0xFFFFFFFF;`
- `size_t at = 4, padBytes = 0;`
- `uint32_t x = (packed[0] << 24) | (packed[1] << 16) | (packed[2] << 8) | packed[3];`
- Context models (each stores `(prob, cnt)` initialized to `(32768, 0)`):
  - `probsZero[16]`: zero-byte indicator contexts indexed by `(plane << 3) | min(zRun, 7)`.
  - `probsHi[256]`: MSB-first binary tree (`nodes 1..255`) for the high-byte plane (`i < rawLen >> 1`).
  - `probsLo[256]`: MSB-first binary tree (`nodes 1..255`) for the low-byte plane (`i >= rawLen >> 1`).

#### Primitive `decBit(prob, cnt)`
```c
uint32_t r = hi - lo;
uint32_t mid = lo + ((r >> 16) * prob) + (((r & 0xFFFFu) * prob) >> 16);
uint32_t b = (x <= mid) ? 1u : 0u;
if (b) hi = mid; else lo = mid + 1u;

while (((lo ^ hi) >> 24) == 0u) {
  uint8_t nextByte = 0;
  if (at < plen) {
    nextByte = packed[at++];
  } else if (++padBytes > 4) {
    return ERROR_TRUNCATED_ABAC32;
  }
  x = (x << 8) | nextByte;
  lo <<= 8;
  hi = (hi << 8) | 0xFFu;
}

int32_t diff = ((int32_t)(65535u * b) - (int32_t)prob) * 2;
int32_t den  = (int32_t)cnt * 2 + 3;
// Arithmetic floor division (rounds toward -infinity)
int32_t step = (diff >= 0) ? (diff / den) : ((diff - den + 1) / den);
int32_t np   = (int32_t)prob + step;
prob = (uint32_t)(np < 536 ? 536 : (np > 65000 ? 65000 : np));
if (cnt < 48) cnt++;
```

#### Byte Decode Loop (`i = 0 .. rawLen - 1`)
1. `plane = (i < (rawLen >> 1)) ? 0 : 1`.
2. Decode `isZero = decBit(probsZero[(plane << 3) | min(zRun, 7)])`.
3. If `isZero == 1`: `out[i] = 0; zRun++; continue;`.
4. Otherwise: `zRun = 0`, pick `tree = (plane == 0) ? probsHi : probsLo`, `node = 1`:
   - For `bit = 7` down to `0`: `b = decBit(tree[node]); node = (node << 1) | b;`.
   - `out[i] = node & 0xFF`.

*(Encoder flushes 4 bytes from `lo` MSB-first after the last byte.)*

### 5.3 Sign-Magnitude `ABAC32` Symbol Coder (Used by `NCAP` and `NTCB` MLP)

Uses the **exact same** `decBit(prob, cnt)` range-coder state, renormalization, `padBytes <= 4` guard, and probability update as Section 5.2, over an ordered list of `S` segments (`S = 5` for `NCAP`, `S = 3` for `NTCB` MLP).

Each segment `s` has `(len, bits, unsigned)` with `2 <= bits <= 8` and `magBits = unsigned ? bits : (bits - 1)`:
- One zero-flag context `probZ[s]` (initialized `(32768, 0)`).
- One sign-flag context `probS[s]` (initialized `(32768, 0)`, used only when `!unsigned`).
- One magnitude binary tree `probT[1 .. (1 << magBits) - 1]` (each initialized `(32768, 0)`).

For each symbol `i = 0 .. len - 1`:
1. If `decBit(probZ[s]) == 1`: emit `0` and continue.
2. If `!unsigned`: `neg = decBit(probS[s])`; else `neg = 0`.
3. `node = 1`; for `bit = magBits - 1` down to `0`: `node = (node << 1) | decBit(probT[node])`.
4. `mag = (node & ((1 << magBits) - 1)) + 1`.
5. Emit `neg ? -mag : mag` (`u8` if `unsigned`, `i8` if signed).

---

## 6. Section Payload Layouts & Quantization Math

### 6.1 Extended PBR Channel Mask (`channelMask`) & `g2` Slot Allocation

Used by `NCAP` v5 (`flags & 0x80 != 0`) and `NTCB` v6. Only bits `0..5` (`0x00..0x3F`) are valid; bits `6..7` MUST be `0`.

| Bit | Mask | Constant | `g2` Channels Used | Semantics |
|---:|---:|---|---:|---|
| 0 | `0x01` | `METALLIC` | 1 | Linear metallic `[0, 1]` |
| 1 | `0x02` | `THICKNESS` | 1 | Translucency / subsurface thickness `[0, 1]` |
| 2 | `0x04` | `OPACITY` | 1 | Cutout alpha / opacity `[0, 1]` |
| 3 | `0x08` | `EMISSIVE_RAMP` | 1 | Scalar emissive temperature mapped through 4-stop RGB ramp |
| 4 | `0x10` | `EMISSIVE_RGB` | 3 | Full 3-channel YCoCg emissive color |
| 5 | `0x20` | `ANISOTROPY` | 2 | 2D anisotropy vector `(strength * cos(2θ), strength * sin(2θ))` |

**Validation & Deterministic Slot Assignment (`resolveChannelSlots`):**
1. `EMISSIVE_RAMP (0x08)` and `EMISSIVE_RGB (0x10)` are **mutually exclusive** (both set MUST be rejected).
2. Slots are assigned sequentially starting at `next = 0` in the exact order: `METALLIC (+1)` -> `THICKNESS (+1)` -> `OPACITY (+1)` -> `EMISSIVE_RAMP (+1)` or `EMISSIVE_RGB (+3)` -> `ANISOTROPY (+2)`. Unassigned slots have index `-1`.
3. Total extended channels `K_ext = next` MUST satisfy `K_ext <= 4`.

---

### 6.2 `NCAP` Section (`fourcc = "NCAP"`, `codec = 3`)

The `NCAP` section encodes a multi-scale full-PBR Neural Cellular Automaton with hidden width `H` (`8 <= H <= 256`, `H % 4 == 0`) and `L` mip scales (`1 <= L <= 8`).

#### Common Fixed Prefix (`bytes 0..15`, minimum section size `>= 20` bytes)

| Offset | Size | Type | Field | Constraints |
|---:|---:|---|---|---|
| `0` | 2 | `u16` | `H` | Hidden channel count: `8 <= H <= 256` and `(H & 3) == 0`. |
| `2` | 1 | `u8` | `L` | Pyramid level count: `1 <= L <= 8`. |
| `3` | 1 | `u8` | `flags` | Bit 7 (`0x80`) selects **v5 Extended** (`1`) vs **v3.1/v4.0 Legacy** (`0`). |
| `4` | 8 | `u8[8]` | `levelSteps` | NCA iteration steps per pyramid level `0..7`. |
| `12` | 2 | `f16` | `tb_s` | Global `tBias` dequantization scale (MUST be finite). |
| `14` | 2 | `f16` | `ns_s` | Global `noiseScale` dequantization scale (MUST be finite). |

#### Branch A: Legacy v3.1 / v4.0 (`(flags & 0x80) == 0`)
- `wBits = (flags & 0x01) ? 7 : 6`.
- `auxType = (flags >> 1) & 0x03`: `0 = NONE`, `1 = METALLIC` (`channelMask = 0x01`), `2 = TRANSLUCENCY` (`channelMask = 0x02`). `auxType == 3` MUST be rejected.
- `bytes 16..19`: `i8 phaseFreq[4]` (`[kx0, ky0, kx3, ky3]`, mapped to harmonic slots `0` and `3` with `amp = 1.0, phi = 0.0` when non-zero).
- Starting at `pos = 20`, contiguous `f16` arrays (all MUST be finite):
  1. `outMean[8]` (16 B), `outStd[8]` (16 B), `anchorGain[8]` (16 B)
  2. `w1_s[H]` (`2*H` B), `w2_s[16]` (32 B), `e_s[L]` (`2*L` B)
  3. If `auxType > 0`: `extMean[0]` (2 B), `extStd[0]` (2 B).
- Exact header byte length: `headBytes = 20 + (16 + 8 + H + 16 + L + (auxType > 0 ? 2 : 0)) * 2`. Remaining bytes `slice[headBytes..]` are the 5-segment `ABAC32` bitstream (MUST be `>= 4` bytes).

#### Branch B: v5.0 Extended (`(flags & 0x80) != 0`)
- `flags` bitmask:
  - Bits `0..1` (`0x03`): `wBitsCode` (`0 -> 6`, `1 -> 7`, `2 -> 8`; `3` MUST be rejected).
  - Bit `2` (`0x04`): `MULTI_HARMONIC` (includes 40-byte 6-harmonic bank).
  - Bit `3` (`0x08`): `ALPHA_META` (includes 6-byte alpha cutout metadata).
  - Bit `4` (`0x10`): `EMISSIVE_HDR` (includes 2-byte intensity + optional 18-byte ramp).
  - Bits `5..6` (`0x60`): reserved, MUST be `0`.
- `byte 16`: `u8 channelMask` (validated via Section 6.1 -> `K_ext` in `0..4`).
- `byte 17`: `u8 reserved` (MUST be `0`).
- Starting at `pos = 18`:
  1. If `MULTI_HARMONIC`:
     - `i8 k[12]` (`6` pairs `(kx, ky)`), `u8 ampU8[6]` (`amp = ampU8 / 255.0`), `u8 phiU8[6]` (`phi = (phiU8 / 256.0) * 2π`), `f16 anchorGain[8]` (16 B) — total **40 bytes**.
  2. `f16 outMean[8]` (16 B), `f16 outStd[8]` (16 B).
  3. If `K_ext > 0`: `f16 extMean[K_ext]`, `f16 extStd[K_ext]` (`4 * K_ext` B).
  4. If `ALPHA_META`: `f16 alphaCutoff`, `f16 alphaSlope`, `f16 alphaCoverage0` (6 B; defaults `0.5, 2.5, 1.0`).
  5. If `EMISSIVE_HDR`: `f16 emissiveIntensity` (2 B; default `1.0`), and if `(channelMask & 0x08) != 0`, `f16 emissiveRamp[9]` (18 B: 3 linear RGB stops `c1, c2, c3`).
  6. `f16 w1_s[H]`, `f16 w2_s[16]`, `f16 e_s[L]`.
- Remaining bytes `slice[headBytes..]` are the 5-segment `ABAC32` bitstream (MUST be `>= 4` bytes).

#### `NCAP` 5-Segment `ABAC32` Symbol Stream & Dequantization Math

Decoded in order using Section 5.3:

| Seg | Name | Count | Bits | Signed | Dequantization Formula |
|---:|---|---:|---:|---|---|
| 0 | `w1_q` | `H * 64` | `wBits` | signed (`i8`) | `W1[h, p] = w1_q[h*64 + p] * w1_s[h]` |
| 1 | `w2_q` | `16 * H` | `wBits` | signed (`i8`) | `W2_T[h, c] = w2_q[c*H + h] * w2_s[c]` *(transposed `[16, H] -> [H, 16]` for GPU!)* |
| 2 | `e_q` | `L * H` | `8` | signed (`i8`) | `E[lv, h] = e_q[lv*H + h] * e_s[lv]` |
| 3 | `tb_q` | `H` | `8` | signed (`i8`) | `tBias[h] = tb_q[h] * tb_s` |
| 4 | `ns_q` | `L * 16` | `7` | unsigned (`u8`) | `noiseScale[lv, c] = ns_q[lv*16 + c] * ns_s` |

#### Unified GPU Weight Buffer (`gpuWeightsF32`, `256 + H * (80 + L + 1)` floats)

| Float Range | `vec4` Range | Contents |
|---|---|---|
| `0..7` | `v[0..1]` | `outMean[0..7]` (`OKLab L,a,b, Roughness, Nx, Ny, AO, Height`) |
| `8..15` | `v[2..3]` | `outStd[0..7]` |
| `16..143` | `v[4..35]` | `noiseScale[lv * 16 + c]` (`L <= 8` levels, zero-padded) |
| `144..151` | `v[36..37]` | `anchorGain[0..7]` |
| `152..175` | `v[38..43]` | 6 harmonics: `(kx, ky, amp, phi)` × 6 |
| `176..183` | `v[44..45]` | `extMean[0..3]`, `extStd[0..3]` |
| `184..191` | `v[46..47]` | `[metallicSlot, thicknessSlot, opacitySlot, emissiveSlot, anisoSlot, emissiveMode, emissiveIntensity, channelMask]` |
| `192..203` | `v[48..50]` | `emissiveRamp` stops `c1.rgb, 0`, `c2.rgb, 0`, `c3.rgb, 0` |
| `204..207` | `v[51]` | `[alphaCutoff, alphaSlope, alphaCoverage0, 0.0]` |
| `208..255` | `v[52..63]` | Reserved zero padding (`0.0`) |
| `256 .. 256+64H-1` | — | `W1[h * 64 + p]` |
| `256+64H .. 256+80H-1` | — | `W2_T[h * 16 + c]` (transposed) |
| `256+80H .. 256+(80+L)H-1` | — | `E[lv * H + h]` |
| `256+(80+L)H .. 256+(81+L)H-1` | — | `tBias[h]` |

*Legacy Directory `words` Note:* Legacy v3.1/v4.0 encoders wrote `dir.words = 160 + H*(80+L+1)` (or `144 + H*(80+L+1)`) before the GPU header expanded to `256` words in v5.0. Decoders MUST accept `dir.words == 0`, `dir.words == 256 + body`, or (when `!isV5`) `dir.words == 160 + body` or `144 + body`.

---

### 6.3 `NTCB` Section (`fourcc = "NTCB"`, `codec = 4`)

Encodes Synth-6K v6.0 Tier 2 Blueprint (coarse+mid latent pyramid + 2-hidden MLP + optional sibling fine `NCAP` section) and Tier 3 NTC (full latent pyramid + 2-hidden MLP).

#### Fixed 20-Byte Header (`bytes 0..19`)

| Offset | Size | Type | Field | Constraints |
|---:|---:|---|---|---|
| `0` | 1 | `u8` | `version` | MUST equal `6`. |
| `1` | 1 | `u8` | `flags` | Bit 0 (`0x01`): `BORDER_CLAMP`; Bit 1 (`0x02`): `HAS_FINE_NCA`; Bit 2 (`0x04`): `ALPHA_META`; Bit 3 (`0x08`): `EMISSIVE_HDR`. Bits `4..7` (`0xF0`) MUST be `0`. |
| `2` | 1 | `u8` | `channelMask` | Validated via Section 6.1 (`0x00..0x3F`, `K_ext <= 4`). |
| `3` | 1 | `u8` | `bitsPacked` | `bits0 = bitsPacked & 0x0F`, `bits1 = (bitsPacked >> 4) & 0x0F`. Both MUST be in `2..8`. |
| `4` | 2 | `u16` | `W0` | Coarse grid `G0` width (`16..2048`). |
| `6` | 2 | `u16` | `H0` | Coarse grid `G0` height (`16..2048`). |
| `8` | 2 | `u16` | `W1` | Fine grid `G1` width (`16..2048`). |
| `10` | 2 | `u16` | `H1` | Fine grid `G1` height (`16..2048`). |
| `12` | 1 | `u8` | `C0` | `G0` channels: MUST equal `16` (4 RGBA groups). |
| `13` | 1 | `u8` | `C1` | `G1` channels: MUST equal `8` (2 RGBA groups). |
| `14` | 1 | `u8` | `H_mlp` | MLP hidden width: MUST equal `64`. |
| `15` | 1 | `u8` | `numHidden` | MLP hidden layers: MUST equal `2`. |
| `16` | 2 | `f16` | `maxResidual` | Fine NCA residual cap (MUST be finite and `>= 0.0`). |
| `18` | 2 | `u16` | `reserved` | MUST equal `0`. |

Combined unpacked RGBA grid memory MUST satisfy `16 * W0 * H0 + 8 * W1 * H1 <= 96 MiB` (`100,663,296` bytes).

#### Variable `f16` Metadata & Quantization Scales (starting at `pos = 20`)

Every `f16` value MUST be finite:
1. `outMean[8]`, `outStd[8]` (32 B).
2. If `K_ext > 0`: `extMean[K_ext]`, `extStd[K_ext]` (`4 * K_ext` B).
3. If `flags & ALPHA_META`: `alphaCutoff`, `alphaSlope`, `alphaCoverage0` (6 B).
4. If `flags & EMISSIVE_HDR`: `emissiveIntensity` (2 B), and if `(channelMask & 0x08) != 0`, `emissiveRamp[9]` (18 B).
5. Latent grid dequantization tables (96 B): `g0Min[16]`, `g0Scale[16]`, `g1Min[8]`, `g1Scale[8]`.
6. MLP per-row scales & biases (576 B): `w0_s[64]`, `b0[64]`, `w1_s[64]`, `b1[64]`, `w2_s[16]`, `b2[16]`.

#### Framed Entropy Payloads (Immediately Following `b2[16]`)

All 7 framed payloads MUST sum to **exactly** `slice.byteLength` (no truncation, no trailing bytes):

1. **MLP Weights:** `u32 mlpLen` (`>= 4`) followed by `mlpLen` bytes of 3-segment signed 8-bit `ABAC32` (Section 5.3):
   - Seg 0: `w0_q[64 * 56]` (`3,584` signed 8-bit ints)
   - Seg 1: `w1_q[64 * 64]` (`4,096` signed 8-bit ints)
   - Seg 2: `w2_q[16 * 64]` (`1,024` signed 8-bit ints)
2. **Coarse Grid `G0` (4 RGBA Groups):** For `grp = 0..3`, `u32 grpLen` (`>= 32`) followed by `grpLen` bytes encoded with `rANS32` + 2D-MED (Section 6.4) at dimensions `(W0, H0)` and bit depth `bits0`, outputting tightly packed `RGBA8` (`W0 * H0 * 4` bytes, storing quantized integers in `[0 .. (1 << bits0) - 1]`, later uploaded as `rgba8unorm` so hardware sampling yields `q / 255.0`).
3. **Fine Grid `G1` (2 RGBA Groups):** For `grp = 0..1`, `u32 grpLen` (`>= 32`) followed by `grpLen` bytes encoded with `rANS32` + 2D-MED at dimensions `(W1, H1)` and bit depth `bits1`, outputting tightly packed `RGBA8` (`W1 * H1 * 4` bytes).

#### `NTCB` GPU Buffers (`uNtcF32` & `pbrWeightsF32`)

- **`uNtcF32` (`8,896` floats = `2,224 × vec4<f32>` = `35,584 B`):**
  - `[0..15]`: `g0Scale[c] * 255.0` (pre-multiplied by `255.0` so `texel * (g0Scale*255) + g0Min == q * g0Scale + g0Min` on `rgba8unorm` textures!)
  - `[16..31]`: `g0Min[0..15]`
  - `[32..39]`: `g1Scale[c] * 255.0`
  - `[40..47]`: `g1Min[0..7]`
  - `[48..63]`: `b2[0..15]`
  - `[64..3647]`: `W0[h * 56 + i] = w0_q[h*56 + i] * w0_s[h]` (`64 × 56`)
  - `[3648..3711]`: `b0[0..63]`
  - `[3712..7807]`: `W1[j * 64 + k] = w1_q[j*64 + k] * w1_s[j]` (`64 × 64`)
  - `[7808..7871]`: `b1[0..63]`
  - `[7872..8895]`: `W2_T[j * 16 + c] = w2_q[c*64 + j] * w2_s[c]` (`64 × 16`, transposed from `[16, 64]`)
- **`pbrWeightsF32` (`256` floats):** Identical to words `0..255` of `NCAP`'s `gpuWeightsF32` header (with `noiseScale`, `anchorGain`, and `harmonics` zeroed).

---

### 6.4 4-Way Interleaved 2D-MED + `M = 4096` `rANS32` Group Format

Each RGBA group encodes 4 quantized `W × H` planes (`ch = 0, 1, 2, 3`) with alphabet size `Q = 1 << bits` (`2 <= bits <= 8`, mask `qMask = Q - 1`).

#### 6.4.1 Frequency Tables (8 Tables in Order)

Eight frequency tables appear sequentially at offset `0` of the group slice:
`(ch0_flat, ch0_edge, ch1_flat, ch1_edge, ch2_flat, ch2_edge, ch3_flat, ch3_edge)`.

Each table starts with a 1-byte `mode`:
- **`mode == 1` (Constant Context, 2 bytes):** `[0x01, u8 constSym]`. MUST satisfy `constSym < Q`. Consumes **0** bits from the rANS32 stream.
- **`mode == 2` (Sparse Table, `2 + 3 * n` bytes):** `[0x02, u8 n, (u8 sym, u16 freq) × n]`.
  - MUST satisfy `2 <= n <= Q`.
  - Every `sym` MUST satisfy `sym < Q` and appear **at most once** (no duplicate symbols).
  - Every `freq` MUST satisfy `1 <= freq <= 4095`.
  - Total `sum(freq)` MUST equal **`4096` (`M`)** exactly.
- **`mode == 3` (Dense Table, `1 + 2 * Q` bytes):** `[0x03, u16 freq[0..Q-1]]`.
  - Every non-zero `freq` MUST satisfy `1 <= freq <= 4095`.
  - Total `sum(freq)` MUST equal **`4096` (`M`)** exactly.
- Any other `mode` MUST be rejected.

Each active table (`mode` 2 or 3) defines a 4096-entry lookup table mapping slot `r ∈ [0, 4095]` to `(sym, freq, offset)` where `cdf[sym] <= r < cdf[sym] + freq[sym]` and `offset = r - cdf[sym]`.

#### 6.4.2 Initial States & Stream Bytes

Immediately following the 8 frequency tables:
1. **16-byte Initial State Block:** Four little-endian `u32` rANS32 states `s0, s1, s2, s3` (one per channel `0..3`).
   - Every initial state MUST satisfy **`0x8000 <= s <= 0x7FFFFFFF`** (strictly positive 31-bit integer).
2. **Renormalization Stream:** Remaining `streamBytes = groupLen - (tablesEnd + 16)` bytes.
   - `streamBytes` MUST be **even** (`(streamBytes & 1) == 0`), containing little-endian `u16` words.
   - If all 8 tables are constant (`mode == 1`), `streamBytes` MUST equal `0` and `s0 == s1 == s2 == s3 == 0x8000`.

#### 6.4.3 Forward Decode & 2D-MED Reconstruction

Pixels are decoded in raster order (`y = 0 .. H - 1`, `x = 0 .. W - 1`), and within each pixel in channel order **`ch = 0, 1, 2, 3`** (matching the encoder's reverse pass `i = N-1..0`, `ch = 3..0`).

For pixel `(x, y)` and channel `ch`:
1. Neighbors (out-of-bounds neighbors are `0`):
   - `a = (x > 0) ? pixel(x - 1, y) : 0`
   - `b = (y > 0) ? pixel(x, y - 1) : 0`
   - `c = (x > 0 && y > 0) ? pixel(x - 1, y - 1) : 0`
2. Context selection:
   - `isFlat = (a == c && b == c)` -> select `ch_flat` if `isFlat`, else `ch_edge`.
3. Symbol decode:
   - If selected table is constant (`mode == 1`): `sym = constSym`.
   - Else (active table):
     ```c
     uint32_t slot = s & 0xFFFu;
     (sym, freq, offset) = LUT[slot];
     s = freq * (s >> 12) + offset;
     if (s < 0x8000u) {
       if (ptr + 2 > groupLen) return ERROR_TRUNCATED_RANS_STREAM;
       uint16_t word = slice[ptr] | ((uint16_t)slice[ptr + 1] << 8);
       ptr += 2;
       s = (s << 16) | word;
     }
     ```
     *Arithmetic Safety Invariant:* Because `0x8000 <= s <= 0x7FFFFFFF` and `1 <= freq <= 4095`, `0 <= offset < freq`, the intermediate `freq * (s >> 12) + offset` is strictly in `[8, 0x7FF7FFFF]`, and after renormalization `s` is strictly in `[0x00080000, 0x7FFFFFFF]`. Signed 32-bit overflow is mathematically impossible.
4. 2D-MED prediction & residual reconstruction:
   - If `isFlat`: `pred = a` (note `a == b == c`).
   - Else:
     ```c
     int mx = (a >= b) ? a : b;
     int mn = (a <= b) ? a : b;
     int pred = (c >= mx) ? mn : ((c <= mn) ? mx : (a + b - c));
     if (pred < 0) pred = 0; else if (pred > qMask) pred = qMask;
     ```
   - Reconstructed quantized sample: `q = (pred + sym) & qMask`.
5. **Mandatory Terminal Check** (after decoding all `W * H` pixels):
   - `ptr` MUST equal `groupLen` (no unconsumed trailing bytes).
   - `s0 == 0x8000 && s1 == 0x8000 && s2 == 0x8000 && s3 == 0x8000` (exact terminal states).

---

## 7. `CORE` Word Map Summary (`2,176 × f32`)

All `CORE` offsets are defined authoritatively in `src/s6k-schema.js` (`export const W`):

| Word Range | Count | Block |
|---|---:|---|
| `0..15` | 16 | Header/global scales (`MAGIC_VER=6002.0`, `PROFILE`, `SEED`, `PHYS_SIZE_M`, `HEIGHT_AMP`, `SLOPE_SCALE`, `AO_RADIUS_PX`, `CAVITY_BETA`, `BASE_WETNESS`, `FILM_MM`, `MACRO_WARP_AMP`, `DTCWT_J`, `OT_ENABLED`, `PDE_STEPS`, `UNBOUNDED`, `MICRO_STRENGTH`) |
| `16..63` | 48 | 12 × `vec4<i32>` rotated toroidal lattices |
| `64..127` | 64 | Operator 1A: Warped staggered-bond & Laguerre/Voronoi cells |
| `128..255` | 128 | Operator 1B: 16-mode warped 2D Fourier-Gabor harmonic bank (`16 × 8`) |
| `256..543` | 288 | Operator 1C: 24-prototype toroidal bent-atom codebook (`24 × 12`) |
| `544..591` | 48 | Operator 1D: Fracture/vein network + OKLab macro base |
| `592..655` | 64 | 16×4 height-to-appearance morphology regressor |
| `656..1199` | 544 | Stage 2: 8-octave DTCWT, complex fine coherence, Kahane cascade & coarse RMS |
| `1200..1231` | 32 | Stage 3 PDE & Stage 4/5 physical optics (Kubelka-Munk coat, Lekner-Dorf wetness) |
| `1232..2127` | 896 | Stage 5: 2-pass decoupled-AO 7D whitened-FOBI OT (includes `14 × 48` delta-coded knots at `1456..2127`) |
| `2128..2175` | 48 | Live-control metadata (metal, moss, wear, Heitz-Neyret mean/std, Ultra extension counts) |

---

## 8. Versioning Rules & Hard Security Limits

### 8.1 Versioning Rules
- **Container `versionMajor`:** MUST equal `2`. Any other major version MUST be rejected as incompatible.
- **Container `versionMinor`:** Decoders accept any minor version within major `2`; new features use new FourCC sections or guarded section flag bits.
- **Section Compatibility:**
  - `NCAP`: `(flags & 0x80) == 0` decodes v3.1/v4.0 legacy payloads; `(flags & 0x80) != 0` decodes v5.0 extended payloads. Reserved flag bits MUST be `0`.
  - `NTCB`: `version` byte MUST equal `6`; reserved flag bits (`0xF0`) and reserved bytes `18..19` MUST be `0`.

### 8.2 Hard Decoder Limits (`S6K_CODEC_LIMITS` & `S6K_NTCB_LIMITS`)

Decoders MUST enforce these limits **before** allocating output buffers or running entropy loops, and reject violations with a structured format error (`S6kFormatError` in JS) — never raw out-of-bounds buffer exceptions or unbounded CPU loops:

| Limit | Value | Purpose |
|---|---:|---|
| Minimum container size | `64 B` | 64-byte header |
| Maximum container size | `16 MiB` (`16,777,216 B`) | Prevents runaway memory allocation |
| Section count (`sectionCount`) | `1 .. 16` | Bounds directory scan |
| Float section `words` (Codecs 0–2) | `1 .. 4,096` | Bounds `CORE`/`HARM`/`ATOM`/`MPDE`/`OT3P` |
| Directory `words` ceiling | `<= 32,768` | Covers `NCAP` up to `H=256, L=8` (`23,040`) |
| `NCAP` hidden width `H` | `8 .. 256` (`H % 4 == 0`) | Bounds NCA weights and GPU uniform size |
| `NCAP` levels `L` | `1 .. 8` | Bounds pyramid depth |
| `NTCB` grid dims `W0, H0, W1, H1` | `16 .. 2048` each | Bounds per-group pixels (`<= 4,194,304 px`) |
| `NTCB` combined RGBA grids | `<= 96 MiB` | Bounds `16*W0*H0 + 8*W1*H1` allocation |
| `NTCB` bit depths `bits0, bits1` | `2 .. 8` | Bounds `Q = 1 << bits <= 256` |
| `NTCB` fixed MLP shape | `C0=16, C1=8, H_mlp=64, numHidden=2` | Matches shader MLP layout |
| `ABAC32` EOF zero-pad guard | `<= 4` synthetic bytes | Aborts truncated arithmetic streams immediately |
| `rANS32` frequency sum | `=== 4096` (`1 <= f <= 4095`) | Enforces exact CDF and prevents `LUT` OOB |
| `rANS32` preflight Shannon bound | `streamBytes >= floor(0.85 * W * H * sum(-log2(maxF/4096)) / 8) - 32` | Rejects forged oversized `(W, H)` grids in `O(1)` before RGBA buffer allocation |

### 8.3 Profile Size Budgets (Authoring Guidelines)

| Profile ID | Name | Target File Budget |
|---:|---|---:|
| `0` | `CLASSIC_6K` | `<= 6,144 B` (`6 KiB`) |
| `1` | `ULTRA_16K` | `<= 16,384 B` (`16 KiB`) |
| `2` | `BLUEPRINT_160K` | `<= 163,840 B` (`160 KiB`) |
| `3` | `NTC_1536K` | `<= 1,572,864 B` (`1.5 MiB` default; experimental 4K grids may exceed this while staying within `MAX_FILE_BYTES`) |

---

## Appendix A: Internal Training Interchange (`.s6kraw`, `"S6RW"`)

Training scripts (`tools/s6k-train-nca.py`, `tools/s6k-train-ntc.py`) exchange uncompressed quantized tensors with `tools/s6k-pack-nca.mjs` via an internal flat binary format identified by `u32 magic = 0x57523653` (`"S6RW"`). `.s6kraw` is **not** a runtime distribution format and is never consumed by `decodeS6k()`; third-party runtime decoders only need to implement the `"S6K2"` `.s6k` container specified in Sections 1–8 above.
