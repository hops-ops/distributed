// @ts-nocheck
// Synth-6K v2 Universal Material Schema (Single Source of Truth)
// Shared across JS codec, Dawn/Browser WebGPU baker, Slang shaders, Python/Node extractor, and Godot/Unity adapters.

export const S6K_MAGIC = 0x324B3653; // "S6K2" little-endian
export const S6K_VERSION_MAJOR = 2;
export const S6K_VERSION_MINOR = 0;

export class S6kFormatError extends Error {
  constructor(message, code = 'S6K_FORMAT_ERROR') {
    super(message);
    this.name = 'S6kFormatError';
    this.code = code;
  }
}

export const S6K_CODEC_LIMITS = Object.freeze({
  HEADER_BYTES: 64,
  DIR_ENTRY_BYTES: 16,
  MAX_FILE_BYTES: 16 * 1024 * 1024,      // 16 MiB absolute container safety cap
  MAX_SECTIONS: 16,                      // Max directory entries in one .s6k container
  MAX_F32_SECTION_WORDS: 4096,           // Max f32 words for CORE/HARM/ATOM/MPDE/OT3P (CORE=2176)
  MAX_SECTION_WORDS: 32768,              // Max uint16 directory words (covers NCAP up to H=256, L=8 -> 23,040)
  MIN_NCAP_H: 8,
  MAX_NCAP_H: 256,
  MIN_NCAP_L: 1,
  MAX_NCAP_L: 8,
  MAX_NATIVE_RES_LOG2: 16,
  MAX_HALO_PX: 1024,
  MAX_ABAC_RAW_BYTES: 1024 * 1024,       // 1 MiB cap for standalone abac32Decode
  MAX_RANS_PIXELS: 2048 * 2048,          // 4,194,304 px per group (2048x2048 ceiling)
  MAX_NTCB_RGBA_BYTES: 96 * 1024 * 1024, // 96 MiB combined G0+G1 unpacked RGBA ceiling
});

export const S6K_PROFILE = Object.freeze({
  CLASSIC_6K: 0,
  ULTRA_16K: 1,
  BLUEPRINT_160K: 2,
  NTC_1536K: 3,
});

export const S6K_CODEC = Object.freeze({
  RAW_F32: 0,
  F16_DELTA_TRANSPOSE: 1,
  ABAC32_F16: 2,
  ABAC32_NCAP: 3,
  RANS_NTCB: 4,
});

export const S6K_AUX_TYPE = Object.freeze({
  NONE: 0,
  METALLIC: 1,
  TRANSLUCENCY: 2,
});

export const S6K_CHANNEL_MASK = Object.freeze({
  NONE: 0x00,
  METALLIC: 0x01,
  THICKNESS: 0x02,
  OPACITY: 0x04,
  EMISSIVE_RAMP: 0x08,
  EMISSIVE_RGB: 0x10,
  ANISOTROPY: 0x20,
});

export const S6K_NCAP_FLAG = Object.freeze({
  WBITS_MASK: 0x03,
  MULTI_HARMONIC: 0x04,
  ALPHA_META: 0x08,
  EMISSIVE_HDR: 0x10,
  V5: 0x80,
});

export const S6K_EMISSIVE_MODE = Object.freeze({
  NONE: 0,
  RAMP4: 1,
  RGB_YCOCG: 2,
});

export const S6K_HARMONIC_MAX = 6;
export const S6K_NCA_HEADER_WORDS = 256; // 64 x float4 (1,024 B)
export const S6K_RAW_MAGIC = 0x57523653; // "S6RW" little-endian flat binary handoff

export function resolveChannelSlots(channelMask = 0) {
  const mask = (channelMask | 0) & 0x3f;
  if ((mask & S6K_CHANNEL_MASK.EMISSIVE_RAMP) && (mask & S6K_CHANNEL_MASK.EMISSIVE_RGB)) {
    throw new RangeError('Invalid channelMask: EMISSIVE_RAMP (0x08) and EMISSIVE_RGB (0x10) are mutually exclusive');
  }
  let next = 0;
  const metallicSlot  = (mask & S6K_CHANNEL_MASK.METALLIC)  ? next++ : -1;
  const thicknessSlot = (mask & S6K_CHANNEL_MASK.THICKNESS) ? next++ : -1;
  const opacitySlot   = (mask & S6K_CHANNEL_MASK.OPACITY)   ? next++ : -1;
  let emissiveSlot = -1;
  let emissiveMode = S6K_EMISSIVE_MODE.NONE;
  if (mask & S6K_CHANNEL_MASK.EMISSIVE_RAMP) {
    emissiveSlot = next;
    next += 1;
    emissiveMode = S6K_EMISSIVE_MODE.RAMP4;
  } else if (mask & S6K_CHANNEL_MASK.EMISSIVE_RGB) {
    emissiveSlot = next;
    next += 3;
    emissiveMode = S6K_EMISSIVE_MODE.RGB_YCOCG;
  }
  let anisoSlot = -1;
  if (mask & S6K_CHANNEL_MASK.ANISOTROPY) {
    anisoSlot = next;
    next += 2;
  }
  if (next > 4) {
    throw new RangeError(`channelMask 0x${mask.toString(16)} requires ${next} g2 channels (> 4 max)`);
  }
  return {
    channelMask: mask,
    extCount: next,
    metallicSlot,
    thicknessSlot,
    opacitySlot,
    emissiveSlot,
    emissiveMode,
    anisoSlot,
  };
}

export const S6K_FOURCC = Object.freeze({
  CORE: 0x45524F43, // "CORE"
  HARM: 0x4D524148, // "HARM" (Ultra extra harmonics 16..63)
  ATOM: 0x4D4F5441, // "ATOM" (Ultra extra bent-atom prototypes 24..95)
  MPDE: 0x4544504D, // "MPDE" (Ultra 32-hidden local micro-PDE readout)
  OT3P: 0x5033544F, // "OT3P" (Ultra pass-3 7D FOBI-OT)
  NCAP: 0x5041434E, // "NCAP" (Synth-6K v3-v5 Full-PBR Multi-Scale Neural Cellular Automaton)
  NTCB: 0x4243544E, // "NTCB" (Synth-6K v6.0 Neural Texture Compression / Blueprint Pyramid + MLP)
});

export const S6K_NTCB_FLAG = Object.freeze({
  BORDER_CLAMP: 0x01,
  HAS_FINE_NCA: 0x02,
  ALPHA_META: 0x04,
  EMISSIVE_HDR: 0x08,
});

export const S6K_NTCB_LIMITS = Object.freeze({
  C0: 16,
  C1: 8,
  D_IN: 56,
  H_MLP: 64,
  NUM_HIDDEN: 2,
  D_OUT: 16,
  GPU_VEC4S: 2224,       // 8,896 floats = 35,584 B unpacked GPU MLP buffer (u_ntc)
  GPU_WORDS: 8896,
  MIN_GRID_DIM: 16,
  MAX_GRID_DIM: 2048,
  MIN_BITS: 2,
  MAX_BITS: 8,
  RANS_M_BITS: 12,
  RANS_M: 4096,
  MODE_Q_HALO_TIER2: 12,
  MODE_Q_HALO_TIER3: 0,
});

export const CORE_WORDS = 2176;          // 544 x vec4<f32> = 8,704 B unpacked GPU uniform buffer
export const CORE_VEC4S = CORE_WORDS / 4;
export const CORE_UNPACKED_BYTES = CORE_WORDS * 4;
export const CLASSIC_MAX_BYTES = 6144;   // Hard 6 KiB cap for Classic .s6k files
export const ULTRA_MAX_BYTES = 16384;    // Hard 16 KiB cap for Ultra .s6k files
export const BLUEPRINT_MAX_BYTES = 163840; // Hard 160 KiB cap for Tier 2 Blueprint .s6k files
export const NTC_MAX_BYTES = 1572864;      // Hard 1.5 MiB cap for Tier 3 NTC .s6k files

export const HALO_PX = 64;               // 37 DTCWT + 4 morph/PDE + 16 near-AO + 2 bilat + 4 apron = 63 <= 64
export const QUAD_CORE = 1024;
export const VIRTUAL_APRON = 4;          // 1024 + 2*4 = 1032 (258*4 at mip 0, 129*4 at mip 1 -> exact BC7 blocks!)

// All-Mip Smooth 8-Angle Pollen (1990) 6-tap Paraunitary Hilbert Filterbank (192 bytes)
export const SHARED_FILTER_F32 = new Float32Array([
  -0.205411367, 0.192874394, 0.845511258, 0.442870001, 0.0670068904, 0.071362386,
  -0.071362386, 0.0670068904, -0.442870001, 0.845511258, -0.192874394, -0.205411367,
  0.460574544, 0.707066522, 0.4553422, -0.135976014, -0.208809963, 0.136016273,
  -0.136016273, -0.208809963, 0.135976014, 0.4553422, -0.707066522, 0.460574544,
  0.684990161, -0.217038224, -0.0794661746, 0.603541503, 0.101582795, 0.320603503,
  -0.320603503, 0.101582795, -0.603541503, -0.0794661746, 0.217038224, 0.684990161,
  0.647950014, -0.240211588, -0.0531342418, 0.644423069, 0.112291009, 0.3028953,
  -0.3028953, 0.112291009, -0.644423069, -0.0531342418, 0.240211588, 0.647950014,
]);

// Exact word offsets in CORE (2,176 f32s)
export const W = Object.freeze({
  // 0..15: Header / global scales
  MAGIC_VER: 0,          // 6002.0
  PROFILE: 1,            // 0 = Classic, 1 = Ultra
  SEED: 2,
  PHYS_SIZE_M: 3,
  HEIGHT_AMP: 4,
  SLOPE_SCALE: 5,
  AO_RADIUS_PX: 6,
  CAVITY_BETA: 7,
  BASE_WETNESS: 8,
  FILM_MM: 9,
  MACRO_WARP_AMP: 10,
  DTCWT_J: 11,           // 0..3
  OT_ENABLED: 12,        // 0/1
  PDE_STEPS: 13,         // 0..16
  UNBOUNDED: 14,         // 0 = T^2 periodic, 1 = infinite world-space
  MICRO_STRENGTH: 15,

  // 16..63: 12 x vec4<i32> toroidal lattices
  LATTICES: 16,          // 12 * 4 = 48 words

  // 64..127: Operator 1A — Generalized Warped Staggered-Bond & Laguerre/Voronoi Cells
  CELL_WEIGHT: 64,
  CELL_MBOND: 65,        // 4 words: a, b, c, d
  CELL_STAG_NUM: 69,
  CELL_STAG_DEN: 70,
  CELL_PARQUET90: 71,
  CELL_JITTER: 72,
  CELL_LP_EXP: 73,
  CELL_FACET_AMP: 74,
  CELL_GROOVE_W: 75,
  CELL_BEVEL_W: 76,
  CELL_GROOVE_DEP: 77,
  CELL_DOME_AMP: 78,
  CELL_DOME_GAMMA: 79,
  CELL_SLIP_AMP: 80,
  CELL_TILT_AMP: 81,
  CELL_UV_JUMP: 82,
  CELL_ALB_JIT: 83,
  CELL_RGH_JIT: 84,
  CELL_WARP_FREQ: 85,
  CELL_WARP_AMP: 86,
  CELL_RAD_VAR: 87,
  MORTAR_RGB: 88,        // 3 words (linear RGB)
  MORTAR_RGH: 91,
  CELL_RGB0: 92,         // 3 words (linear RGB)
  CELL_RGH0: 95,
  CELL_RGB1: 96,         // 3 words
  CELL_RGH1: 99,
  CELL_RGB2: 100,        // 3 words
  CELL_RGH2: 103,
  CELL_BASE_H: 104,
  CELL_ASPECT: 105,
  MORTAR_CAV: 106,
  MORTAR_WET: 107,
  CELL_EDGE_SHARP: 108,
  CELL_BEVEL_LIP: 109,
  CELL_GROOVE_WARP: 110,
  CELL_PROB1: 111,       // cumulative prob for phase 0 -> 1
  CELL_PROB2: 112,       // cumulative prob for phase 1 -> 2
  CELL_CRACK_IN_CELL: 113,

  // 128..255: Operator 1B — 16-Mode Warped 2D Fourier-Gabor Harmonic Bank (16 * 8 = 128)
  HARM_BASE: 128,
  HARM_COUNT_CORE: 16,
  HARM_STRIDE: 8,        // [mx, my, phase, shapeKappa, ampH, ampL, ampC, ampR]

  // 256..543: Operator 1C — 24-Prototype Toroidal Bent-Atom Codebook (4 scales x 6 protos * 12 = 288)
  ATOM_BASE: 256,
  ATOM_COUNT_CORE: 24,
  ATOM_STRIDE: 12,       // [density, invW, invL, bend, sharpK, angleMu, angleSpread, dH_sym, dH_step, dL, dC, dR]

  // 544..591: Operator 1D — Stress-Relieved Fracture & Raised-Vein Network + Macro Base
  FRAC_WEIGHT: 544,
  FRAC_SIGN: 545,        // -1 = crack, +1 = raised vein
  FRAC_F1: 546,
  FRAC_F2: 547,
  FRAC_F3: 548,
  FRAC_W1: 549,
  FRAC_W2: 550,
  FRAC_W3: 551,
  FRAC_D1: 552,
  FRAC_D2: 553,
  FRAC_D3: 554,
  FRAC_LSIG2: 555,
  FRAC_LSIG3: 556,
  FRAC_BETASIG: 557,
  FRAC_TAUMIN: 558,
  FRAC_ANGLE1: 559,
  FRAC_WARP_AMP: 560,
  FRAC_BEVEL_W: 561,
  FRAC_SLIP: 562,
  FRAC_TILT: 563,
  FRAC_RGB: 564,         // 3 words (linear RGB infill/vein)
  FRAC_RGH: 567,
  FRAC_BLEND: 568,
  FRAC_BREAK: 569,
  FRAC_DA3: 570,
  FRAC_CAV_GAIN: 571,
  MACRO_AMP: 572,
  MACRO_RIDGE_AMP: 573,
  MACRO_SHELF_AMP: 574,
  MACRO_STRATA_AMP: 575,
  BASE_LAB: 576,         // 3 words: OKLab (L0, a0, b0)
  BASE_RGH: 579,
  MACRO_L_AMP: 580,
  MACRO_C_AMP: 581,
  MACRO_R_AMP: 582,
  STRATA_FREQ: 583,
  STRATA_SHARP: 584,
  STRATA_DIP: 585,

  // 592..655: Closed-Form 16x4 Height-to-Appearance Morphology Regressor (64 words)
  MORPH_W: 592,          // 16 basis * 4 targets (dL, da, db, dR)

  // 656..1103: Stage 2 — 8-Octave DTCWT + Complex Fine Coherence + Kahane Cascade (448 words)
  CHROMA_COS: 656,
  CHROMA_SIN: 657,
  GMAC_RE: 658,
  GMAC_IM: 659,
  VAR_COARSE: 660,
  RHO_COARSE_L: 661,
  RHO_COARSE_C: 662,
  ALPHA_COARSE: 663,
  ALPHA_FINE: 664,       // 3 words (j=1..3)
  GAMMA_EXP: 667,
  SCAF_BLEND_H: 668,
  MICRO_STR_L: 669,
  MICRO_STR_C: 670,
  MICRO_STR_R: 671,
  RMS_FINE_H: 672,       // 24 words (j=1..4, l=0..5)
  VAR_FINE_H: 696,       // 24 words (j=1..4, l=0..5)
  RMS_FINE_L: 720,       // 18 words (j=1..3, l=0..5)
  RMS_FINE_C: 738,       // 18 words (j=1..3, l=0..5)
  RMS_FINE_R: 756,       // 18 words (j=1..3, l=0..5)
  RHO_FINE_LH: 774,      // 36 words (18 complex pairs: re, im)
  RHO_FINE_CH: 810,      // 36 words (18 complex pairs: re, im)
  RHO_FINE_RH: 846,      // 36 words (18 complex pairs: re, im)
  DA_FINE: 882,          // 108 words (3 levels * 6x6)
  G_PHASE_FINE: 990,     // 108 words (3 levels * 6 dirs * 3 taps * 2 re/im)
  RMS_J8: 1098,          // 4 words (H, L, C, R at j=8)
  MACRO_ALB_GAIN: 1102,
  MACRO_RGH_GAIN: 1103,

  // 1104..1199: Stage 2 Coarse RMS j=4..7 x 4 ch (H,L,C,R) x 6 dirs (96 words)
  // Layout: 1104 + ch * 24 + (j - 4) * 6 + l
  RMS_COARSE: 1104,

  // 1200..1231: Stage 3 PDE + Stage 4/5 Physical Optics (32 words)
  PDE_TAL_RATE: 1200,
  PDE_RAIN_GX: 1201,
  PDE_RAIN_GY: 1202,
  PDE_RETAIN: 1203,
  PDE_SOL_RATE: 1204,
  PDE_BIO_RATE: 1205,
  PDE_CURV_SCALE: 1206,
  PDE_DIFF_W: 1207,
  COAT_KC: 1208,         // 3 words
  COAT_SC: 1211,         // 3 words
  COAT_DEPTH: 1214,
  COAT_ROUGH: 1215,
  WET_REXT: 1216,
  WET_RIMAX: 1217,
  WET_KAPPA: 1218,       // 3 words
  MEN_LVL: 1221,
  MEN_ROUGH: 1222,
  MEN_STRENGTH: 1223,
  C_LEAN: 1224,
  MICRO_AO_GAIN: 1225,
  NZ_FLOOR: 1226,
  H_BIAS: 1227,
  H_GAIN: 1228,
  BILAT_SIG_H: 1229,
  NEAR_AO_W: 1230,
  FAR_AO_W: 1231,

  // 1232..2127: Stage 5 — 2-Pass Decoupled-AO 7D Whitened-FOBI OT (896 words)
  OT_MU_SYN: 1232,       // 7 words
  OT_MU_REF: 1239,       // 7 words
  OT_W1: 1246,
  OT_W2: 1247,
  OT_W_WHITEN: 1248,     // 49 words (7x7)
  OT_C_COLOR: 1297,      // 49 words (7x7)
  OT_U1: 1346,           // 49 words (7x7)
  OT_U2: 1395,           // 49 words (7x7)
  OT_BOUNDS: 1444,       // 12 words: [minL, minA, minB, minNx, minNy, minR, minV, maxL, maxC, radLim, maxR, maxV]
  OT_KNOTS1: 1456,       // 336 words (7 * 48)
  OT_KNOTS2: 1792,       // 336 words (7 * 48)

  // 2128..2175: Live-Control Metadata & Ultra Extension Flags (48 words)
  METAL_BASE: 2128,
  METAL_TINT: 2129,      // 3 words
  LIVE_MOSS_KC: 2132,    // 3 words
  LIVE_MOSS_SC: 2135,    // 3 words
  LIVE_WEAR_RGH: 2138,
  LIVE_WEAR_ALB: 2139,
  MEAN_ALB: 2140,        // 3 words (linear mean albedo for Heitz-Neyret non-tiling)
  MEAN_RGH: 2143,
  STD_ALB: 2144,
  STD_RGH: 2145,
  ULTRA_HARM_EXTRA: 2146, // 0..48 extra harmonics in HARM section
  ULTRA_ATOM_EXTRA: 2147, // 0..72 extra atom prototypes in ATOM section
  ULTRA_PDE_ON: 2148,     // 0/1
  ULTRA_OT3_W: 2149,      // 0..1 pass-3 OT blend weight
  MORPH_GAIN: 2150,       // 0..1 scalar gate on 16x4 height morphology
  HEIGHT_PX_SCALE: 2151,  // architecture-independent pixel-height scaling factor (replaces hard-coded 0.16/0.95)
});

export function createDefaultCorePreset(seed = 311) {
  const p = new Float32Array(CORE_WORDS);
  p[W.MAGIC_VER] = 6002.0;
  p[W.PROFILE] = S6K_PROFILE.CLASSIC_6K;
  p[W.SEED] = seed;
  p[W.PHYS_SIZE_M] = 1.0;
  p[W.HEIGHT_AMP] = 0.08;
  p[W.SLOPE_SCALE] = 0.35;
  p[W.AO_RADIUS_PX] = 36.0;
  p[W.CAVITY_BETA] = 0.75;
  p[W.BASE_WETNESS] = 0.0;
  p[W.FILM_MM] = 0.0;
  p[W.MACRO_WARP_AMP] = 0.35;
  p[W.DTCWT_J] = 3.0;
  p[W.OT_ENABLED] = 1.0;
  p[W.PDE_STEPS] = 6.0;
  p[W.UNBOUNDED] = 0.0;
  p[W.MICRO_STRENGTH] = 1.0;

  // Default rotated odd-coprime T^2 lattices (zero mod-4 beat!)
  const defaultLats = [
    [5, -1, 1, 5],       [7, 2, -2, 7],       [11, -3, 3, 11],
    [13, 3, -3, 13],     [23, -7, 7, 23],     [41, 11, -11, 41],
    [131, -35, 35, 131], [223, 59, -59, 223],
    // 4 bent-atom scales (coarse -> fine)
    [13, 5, -5, 13],     [29, -11, 11, 29],   [67, 25, -25, 67],   [149, -53, 53, 149],
  ];
  for (let i = 0; i < 12; i++) p.set(defaultLats[i], W.LATTICES + i * 4);

  p[W.CELL_STAG_DEN] = 1.0;
  p[W.CELL_LP_EXP] = 2.0;
  p[W.CELL_DOME_GAMMA] = 1.5;
  p[W.CELL_ASPECT] = 1.0;
  p[W.BASE_LAB] = 0.5;
  p[W.BASE_RGH] = 0.7;

  p[W.CHROMA_COS] = 1.0;
  p[W.CHROMA_SIN] = 0.0;
  p[W.ALPHA_COARSE] = 0.45;
  p[W.ALPHA_FINE + 0] = 0.45;
  p[W.ALPHA_FINE + 1] = 0.45;
  p[W.ALPHA_FINE + 2] = 0.45;
  p[W.GAMMA_EXP] = 0.55;
  p[W.SCAF_BLEND_H] = 0.85;
  p[W.MICRO_STR_L] = 1.0;
  p[W.MICRO_STR_C] = 1.0;
  p[W.MICRO_STR_R] = 1.0;

  p[W.PDE_CURV_SCALE] = 2.0;
  p[W.PDE_DIFF_W] = 0.16;
  p[W.WET_REXT] = 0.020059;
  p[W.WET_RIMAX] = 0.58;
  p[W.WET_KAPPA + 0] = 0.03;
  p[W.WET_KAPPA + 1] = 0.05;
  p[W.WET_KAPPA + 2] = 0.10;
  p[W.MEN_LVL] = 0.45;
  p[W.MEN_ROUGH] = 0.08;
  p[W.MEN_STRENGTH] = 0.85;
  p[W.C_LEAN] = 0.18;
  p[W.MICRO_AO_GAIN] = 0.35;
  p[W.NZ_FLOOR] = 0.32;
  p[W.H_BIAS] = 0.5;
  p[W.H_GAIN] = 0.5;
  p[W.BILAT_SIG_H] = 0.08;
  p[W.NEAR_AO_W] = 1.0;
  p[W.FAR_AO_W] = 0.85;

  // Identity 7x7 OT defaults
  for (let i = 0; i < 7; i++) {
    p[W.OT_W_WHITEN + i * 7 + i] = 1.0;
    p[W.OT_C_COLOR + i * 7 + i] = 1.0;
    p[W.OT_U1 + i * 7 + i] = 1.0;
    p[W.OT_U2 + i * 7 + i] = 1.0;
  }
  p.set([0.01, -0.35, -0.35, -0.95, -0.95, 0.045, 0.0, 0.99, 0.35, 0.95, 0.98, 1.0], W.OT_BOUNDS);

  // Default live moss/patina Kubelka-Munk optical coefficients
  p[W.LIVE_MOSS_KC + 0] = 2.6;
  p[W.LIVE_MOSS_KC + 1] = 1.1;
  p[W.LIVE_MOSS_KC + 2] = 3.2;
  p[W.LIVE_MOSS_SC + 0] = 0.9;
  p[W.LIVE_MOSS_SC + 1] = 1.3;
  p[W.LIVE_MOSS_SC + 2] = 0.7;
  p[W.LIVE_WEAR_RGH] = -0.22;
  p[W.LIVE_WEAR_ALB] = 0.14;
  p[W.MORPH_GAIN] = 1.0;
  p[W.HEIGHT_PX_SCALE] = 0.25;
  return p;
}

export function mipChainBytesRGBA8(size) {
  let total = 0;
  for (let w = size; w >= 1; w >>= 1) {
    total += w * w * 4;
    if (w === 1) break;
  }
  return total;
}

export function mipChainBytesBC(size, bytesPerBlock = 16) {
  let total = 0;
  for (let w = size; w >= 1; w >>= 1) {
    const bw = Math.max(1, (w + 3) >> 2);
    total += bw * bw * bytesPerBlock;
    if (w === 1) break;
  }
  return total;
}
