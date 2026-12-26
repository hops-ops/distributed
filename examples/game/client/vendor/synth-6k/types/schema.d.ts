// TypeScript declarations for `synth-6k/schema`

export declare const S6K_MAGIC: 0x324B3653;
export declare const S6K_RAW_MAGIC: 0x57523653;
export declare const S6K_VERSION_MAJOR: 2;
export declare const S6K_VERSION_MINOR: 0;

export declare class S6kFormatError extends Error {
  code: string;
  constructor(message: string, code?: string);
}

export declare const S6K_CODEC_LIMITS: Readonly<{
  HEADER_BYTES: 64;
  DIR_ENTRY_BYTES: 16;
  MAX_FILE_BYTES: number;
  MAX_SECTIONS: 16;
  MAX_F32_SECTION_WORDS: 4096;
  MAX_SECTION_WORDS: 32768;
  MIN_NCAP_H: 8;
  MAX_NCAP_H: 256;
  MIN_NCAP_L: 1;
  MAX_NCAP_L: 8;
  MAX_NATIVE_RES_LOG2: 16;
  MAX_HALO_PX: 1024;
  MAX_ABAC_RAW_BYTES: number;
  MAX_RANS_PIXELS: number;
  MAX_NTCB_RGBA_BYTES: number;
}>;
export declare const CORE_WORDS: 2176;
export declare const CORE_VEC4S: 544;
export declare const CORE_UNPACKED_BYTES: 8704;
export declare const CLASSIC_MAX_BYTES: 6144;
export declare const ULTRA_MAX_BYTES: 16384;
export declare const BLUEPRINT_MAX_BYTES: 163840;
export declare const NTC_MAX_BYTES: 1572864;
export declare const HALO_PX: 64;
export declare const QUAD_CORE: 1024;
export declare const VIRTUAL_APRON: 4;
export declare const S6K_HARMONIC_MAX: 6;
export declare const S6K_NCA_HEADER_WORDS: 256;

export declare const S6K_PROFILE: Readonly<{
  CLASSIC_6K: 0;
  ULTRA_16K: 1;
  BLUEPRINT_160K: 2;
  NTC_1536K: 3;
}>;

export declare const S6K_CODEC: Readonly<{
  RAW_F32: 0;
  F16_DELTA_TRANSPOSE: 1;
  ABAC32_F16: 2;
  ABAC32_NCAP: 3;
  RANS_NTCB: 4;
}>;

export declare const S6K_AUX_TYPE: Readonly<{
  NONE: 0;
  METALLIC: 1;
  TRANSLUCENCY: 2;
}>;

export declare const S6K_CHANNEL_MASK: Readonly<{
  NONE: 0x00;
  METALLIC: 0x01;
  THICKNESS: 0x02;
  OPACITY: 0x04;
  EMISSIVE_RAMP: 0x08;
  EMISSIVE_RGB: 0x10;
  ANISOTROPY: 0x20;
}>;

export declare const S6K_NCAP_FLAG: Readonly<{
  WBITS_MASK: 0x03;
  MULTI_HARMONIC: 0x04;
  ALPHA_META: 0x08;
  EMISSIVE_HDR: 0x10;
  V5: 0x80;
}>;

export declare const S6K_EMISSIVE_MODE: Readonly<{
  NONE: 0;
  RAMP4: 1;
  RGB_YCOCG: 2;
}>;

export declare const S6K_FOURCC: Readonly<{
  CORE: number;
  HARM: number;
  ATOM: number;
  MPDE: number;
  OT3P: number;
  NCAP: number;
  NTCB: number;
}>;

export declare const S6K_NTCB_FLAG: Readonly<{
  BORDER_CLAMP: 0x01;
  HAS_FINE_NCA: 0x02;
  ALPHA_META: 0x04;
  EMISSIVE_HDR: 0x08;
}>;

export declare const S6K_NTCB_LIMITS: Readonly<{
  C0: 16;
  C1: 8;
  D_IN: 56;
  H_MLP: 64;
  NUM_HIDDEN: 2;
  D_OUT: 16;
  GPU_VEC4S: 2224;
  GPU_WORDS: 8896;
  MIN_GRID_DIM: 16;
  MAX_GRID_DIM: 2048;
  MIN_BITS: 2;
  MAX_BITS: 8;
  RANS_M_BITS: 12;
  RANS_M: 4096;
  MODE_Q_HALO_TIER2: 12;
  MODE_Q_HALO_TIER3: 0;
}>;

export declare const SHARED_FILTER_F32: Float32Array;
export declare const W: Readonly<Record<string, number>>;

export type S6kAuxType = 0 | 1 | 2;
export type S6kEmissiveMode = 0 | 1 | 2;
export type S6kAuxChannel = 0 | 1 | 2 | 3 | 'r' | 'g' | 'b' | 'a' | 'R' | 'G' | 'B' | 'A' | 'gray' | 'grayscale' | null;
export type S6kFormat = 'auto' | 'bc7' | 'bc7-rgba-unorm' | 'bc7+bc5' | 'astc' | 'astc-4x4-unorm' | 'rgba8';
export type S6kColorSpace = 'linear' | 'srgb';
export type S6kBcMode = 'color' | 'data' | 'normal' | 'uniform';

export interface S6kChannelSlots {
  channelMask: number;
  extCount: number;
  metallicSlot: number;
  thicknessSlot: number;
  opacitySlot: number;
  emissiveSlot: number;
  emissiveMode: S6kEmissiveMode;
  anisoSlot: number;
}

export interface S6kHarmonicWave {
  kx: number;
  ky: number;
  amp: number;
  phi: number;
}

export declare function resolveChannelSlots(channelMask?: number): S6kChannelSlots;
export declare function createDefaultCorePreset(seed?: number): Float32Array;
export declare function mipChainBytesBC(size: number, blockBytes?: number): number;
export declare function mipChainBytesRGBA8(size: number): number;
