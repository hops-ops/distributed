// TypeScript declarations for `synth-6k/codec`

import type { S6kAuxType, S6kChannelSlots, S6kHarmonicWave } from './schema.js';
export { S6K_CODEC_LIMITS, S6kFormatError } from './schema.js';

export interface S6kNcapSection {
  isV5: boolean;
  hiddenH: number;
  numLevels: number;
  flags: number;
  weightBits: 6 | 7 | 8;
  channelMask: number;
  slots: S6kChannelSlots;
  auxType: S6kAuxType;
  auxMean: number;
  auxStd: number;
  extMean: Float32Array;
  extStd: Float32Array;
  harmonics: S6kHarmonicWave[];
  alphaCutoff: number;
  alphaSlope: number;
  alphaCoverage0: number;
  emissiveIntensity: number;
  emissiveRamp: Float32Array;
  levelSteps: Uint8Array;
  phaseFreq: Int8Array;
  anchorGain: Float32Array;
  outMean: Float32Array;
  outStd: Float32Array;
  gpuWeightsF32: Float32Array;
}

export interface S6kNcapEncodeInput {
  isV5?: boolean;
  hiddenH: number;
  numLevels: number;
  flags?: number;
  weightBits?: 6 | 7 | 8;
  channelMask?: number;
  auxType?: S6kAuxType;
  auxMean?: number;
  auxStd?: number;
  extMean?: ArrayLike<number>;
  extStd?: ArrayLike<number>;
  harmonics?: ReadonlyArray<S6kHarmonicWave>;
  harmonicK?: ArrayLike<number>;
  harmonicAmpU8?: ArrayLike<number>;
  harmonicPhiU8?: ArrayLike<number>;
  alphaCutoff?: number;
  alphaSlope?: number;
  alphaCoverage0?: number;
  emissiveIntensity?: number;
  emissiveRamp?: ArrayLike<number>;
  levelSteps: ArrayLike<number>;
  phaseFreq?: ArrayLike<number>;
  anchorGain?: ArrayLike<number>;
  outMean: ArrayLike<number>;
  outStd: ArrayLike<number>;
  w1_q: Int8Array;
  w1_s: Float32Array;
  w2_q: Int8Array;
  w2_s: Float32Array;
  e_q: Int8Array;
  e_s: Float32Array;
  tb_q: Int8Array;
  tb_s: number;
  ns_q: Uint8Array;
  ns_s: number;
}

export interface S6kNtcbSection {
  version: number;
  flags: number;
  borderClamp: boolean;
  hasFineNca: boolean;
  channelMask: number;
  slots: S6kChannelSlots;
  auxType: S6kAuxType;
  auxMean: number;
  auxStd: number;
  W0: number;
  H0: number;
  C0: number;
  bits0: number;
  W1: number;
  H1: number;
  C1: number;
  bits1: number;
  H_mlp: number;
  numHidden: number;
  maxResidual: number;
  outMean: Float32Array;
  outStd: Float32Array;
  extMean: Float32Array;
  extStd: Float32Array;
  alphaCutoff: number;
  alphaSlope: number;
  alphaCoverage0: number;
  emissiveIntensity: number;
  emissiveRamp: Float32Array;
  g0Min: Float32Array;
  g0Scale: Float32Array;
  g1Min: Float32Array;
  g1Scale: Float32Array;
  g0Rgba: Uint8Array;
  g1Rgba: Uint8Array;
  uNtcF32: Float32Array;
  pbrWeightsF32: Float32Array;
  byteBreakdown: { mlpBytes: number; g0Bytes: number; g1Bytes: number; totalBytes: number };
}

export interface S6kNtcbEncodeInput {
  W0: number;
  H0: number;
  W1: number;
  H1: number;
  C0?: 16;
  C1?: 8;
  H_mlp?: 64;
  numHidden?: 2;
  bits0: number;
  bits1: number;
  flags?: number;
  borderClamp?: boolean;
  hasFineNca?: boolean;
  channelMask?: number;
  maxResidual?: number;
  outMean: ArrayLike<number>;
  outStd: ArrayLike<number>;
  extMean?: ArrayLike<number>;
  extStd?: ArrayLike<number>;
  alphaCutoff?: number;
  alphaSlope?: number;
  alphaCoverage0?: number;
  emissiveIntensity?: number;
  emissiveRamp?: ArrayLike<number>;
  g0Min: ArrayLike<number>;
  g0Scale: ArrayLike<number>;
  g1Min: ArrayLike<number>;
  g1Scale: ArrayLike<number>;
  w0_s: ArrayLike<number>;
  b0: ArrayLike<number>;
  w1_s: ArrayLike<number>;
  b1: ArrayLike<number>;
  w2_s: ArrayLike<number>;
  b2: ArrayLike<number>;
  w0_q: Int8Array;
  w1_q: Int8Array;
  w2_q: Int8Array;
  g0_q: Uint8Array;
  g1_q: Uint8Array;
}

export interface S6kDecodedPreset {
  magic: number;
  version: string;
  profile: number;
  flags: number;
  totalBytes: number;
  crc32c: number;
  seed: number;
  nativeResLog2: number;
  haloPx: number;
  coreWords: number;
  physSizeM: number;
  heightScaleM: number;
  slug: string;
  coreF32: Float32Array;
  sections: {
    HARM?: Float32Array;
    ATOM?: Float32Array;
    MPDE?: Float32Array;
    OT3P?: Float32Array;
    NCAP?: S6kNcapSection;
    NTCB?: S6kNtcbSection;
    [name: string]: Float32Array | S6kNcapSection | S6kNtcbSection | undefined;
  };
  sectionStats: Array<{
    name: string;
    codec: number;
    words: number;
    encodedBytes: number;
  }>;
}

export type S6kPresetInput = Uint8Array | ArrayBuffer | ArrayBufferView | Float32Array | S6kDecodedPreset;

export declare function f16ToF32(h: number): number;
export declare function f32ToF16(val: number): number;
export declare function crc32c(bytes: Uint8Array, start?: number, end?: number): number;
export declare function abac32Encode(rawBytes: Uint8Array): Uint8Array;
export declare function abac32Decode(packed: Uint8Array, rawLen: number): Uint8Array;
export declare function encodeNcapSection(ncap: S6kNcapEncodeInput): { bytes: Uint8Array; gpuWords: number };
export declare function decodeNcapSection(slice: Uint8Array): S6kNcapSection;
export declare function rans4EncodeRgbaGroup(planes4: ReadonlyArray<Uint8Array>, W: number, H: number, bits: number): Uint8Array;
export declare function rans4DecodeRgbaGroup(slice: Uint8Array, W: number, H: number, bits: number, dstRgba: Uint8Array, dstByteOffset?: number): Uint8Array;
export declare function encodeNtcbSection(ntcb: S6kNtcbEncodeInput): { bytes: Uint8Array; byteBreakdown: { mlpBytes: number; g0Bytes: number; g1Bytes: number; totalBytes: number } };
export declare function decodeNtcbSection(slice: Uint8Array): S6kNtcbSection;
export declare function encodeS6k(opts: {
  slug?: string;
  profile?: number;
  flags?: number;
  seed?: number;
  nativeResLog2?: number;
  haloPx?: number;
  physSizeM?: number;
  heightScaleM?: number;
  coreF32: Float32Array;
  extraSections?: { HARM?: Float32Array; ATOM?: Float32Array; MPDE?: Float32Array; OT3P?: Float32Array; NCAP?: S6kNcapEncodeInput; NTCB?: S6kNtcbEncodeInput };
  useAbac?: boolean;
}): Uint8Array;
export declare function decodeS6k(input: Uint8Array | ArrayBuffer): S6kDecodedPreset;
