/// <reference types="@webgpu/types" />
// TypeScript declarations for `synth-6k` & `synth-6k/gelatin` (exact parity with `src/gelatin-synth6k.js`)

export {
  S6kBakeError,
  S6kDeviceLostError,
  S6kSizeError,
  Synth6kBaker,
  bcnRowStrideVec4,
  validateBakeSize,
  validateRectDimensions,
} from './baker.js';
export type {
  GelatinPbrMaterialProps,
  S6kAntiRepeatOptions,
  S6kAstcEncodeOptions,
  S6kAstcEncodeResult,
  S6kBakeAuxPackTarget,
  S6kBakeGelatinMaterialOptions,
  S6kBakeMaterialOptions,
  S6kBakedMaterial,
  S6kEncodeLayerOptions,
  S6kEncodeLayerPairOptions,
  S6kEnsureReadyOptions,
  S6kGelatinMaterial,
  S6kPackAuxOptions,
  S6kPackAuxResult,
  S6kPassthroughCallback,
  S6kPassthroughSource,
  S6kSurfaceEdit,
  S6kSurfaceEditResult,
} from './baker.js';

export {
  crc32c,
  decodeNtcbSection,
  decodeS6k,
  encodeNtcbSection,
  encodeS6k,
} from './codec.js';
export type {
  S6kDecodedPreset,
  S6kNcapEncodeInput,
  S6kNcapSection,
  S6kNtcbEncodeInput,
  S6kNtcbSection,
  S6kPresetInput,
} from './codec.js';

export { GpuResourceLedger } from './ledger.js';
export type { S6kLedgerSnapshot } from './ledger.js';

export {
  BLUEPRINT_MAX_BYTES,
  CLASSIC_MAX_BYTES,
  CORE_WORDS,
  NTC_MAX_BYTES,
  S6K_AUX_TYPE,
  S6K_CHANNEL_MASK,
  S6K_CODEC,
  S6K_CODEC_LIMITS,
  S6K_EMISSIVE_MODE,
  S6K_FOURCC,
  S6K_HARMONIC_MAX,
  S6K_MAGIC,
  S6K_NCAP_FLAG,
  S6K_NCA_HEADER_WORDS,
  S6K_NTCB_FLAG,
  S6K_NTCB_LIMITS,
  S6K_PROFILE,
  S6K_RAW_MAGIC,
  S6K_VERSION_MAJOR,
  S6K_VERSION_MINOR,
  S6kFormatError,
  ULTRA_MAX_BYTES,
  W,
  mipChainBytesBC,
  mipChainBytesRGBA8,
  resolveChannelSlots,
} from './schema.js';
export type {
  S6kAuxChannel,
  S6kAuxType,
  S6kBcMode,
  S6kChannelSlots,
  S6kColorSpace,
  S6kEmissiveMode,
  S6kFormat,
  S6kHarmonicWave,
} from './schema.js';

export { S6kVirtualTileCache } from './virtual-cache.js';

export {
  S6kDecodeWorkerPool,
  createDecodeWorkerPool,
  decodeS6kAsync,
  terminateDefaultDecodePool,
} from './worker.js';
export type {
  S6kDecodeInput,
  S6kDecodeWorkerPoolOptions,
  S6kDecodeWorkerPoolStats,
} from './worker.js';

import type {
  S6kAntiRepeatOptions,
  S6kAstcEncodeOptions,
  S6kAstcEncodeResult,
  S6kBakeGelatinMaterialOptions,
  S6kBakeMaterialOptions,
  S6kBakedMaterial,
  S6kEncodeLayerOptions,
  S6kEncodeLayerPairOptions,
  S6kEnsureReadyOptions,
  S6kGelatinMaterial,
  S6kPackAuxOptions,
  S6kPackAuxResult,
  S6kPassthroughSource,
  S6kSurfaceEdit,
  S6kSurfaceEditResult,
  Synth6kBaker,
} from './baker.js';
import type { S6kDecodedPreset, S6kPresetInput } from './codec.js';
import type { GpuResourceLedger, S6kLedgerSnapshot } from './ledger.js';
import type { S6kAuxChannel, S6kBcMode, S6kColorSpace } from './schema.js';
import type { S6kVirtualTileCache } from './virtual-cache.js';

export type GelatinGpuContext =
  | GPUDevice
  | { device: GPUDevice }
  | { renderer: { device?: GPUDevice; getDevice?: () => GPUDevice } }
  | { gpu: { device?: GPUDevice; getDevice?: () => GPUDevice } }
  | { getDevice: () => GPUDevice };

export interface S6kAtlasPresetSlot {
  preset: S6kPresetInput;
  albedoRoughLayer?: number | null;
  normalAoHeightLayer?: number | null;
  layer?: number | null;
  layer0?: number | null;
  layer1?: number | null;
  auxChannel?: S6kAuxChannel;
  seedOffset?: number;
  detailSeed?: number | null;
  detailStrength?: number;
  maxResidual?: number | null;
  unbounded?: boolean;
  mode?: 'auto' | 'tiled' | 'monolithic';
  overrideOtEnabled?: boolean | null;
  overrideDtcwtJ?: number | null;
  name?: string;
}

export interface S6kAtlasPassthroughSlot {
  layer: number;
  source?: S6kPassthroughSource | null;
  copyFromLayer?: number | null;
  passthrough?: boolean;
  mipCount?: number | null;
  srcLayer?: number;
  srcWidth?: number | null;
  srcHeight?: number | null;
  hasMips?: boolean;
  colorSpace?: S6kColorSpace;
  bcMode?: S6kBcMode | null;
  enableMode5?: boolean;
  uniformWeights?: boolean;
  wrap?: boolean;
  name?: string;
}

export type S6kAtlasSlot = S6kAtlasPresetSlot | S6kAtlasPassthroughSlot;

export interface S6kAtlasLayerReport {
  kind: 's6k' | 'passthrough' | 'copy' | 'reserved';
  slug: string;
  layer0: number | null;
  layer1: number | null;
  auxChannel?: S6kAuxChannel;
  copiedFrom?: number;
  bakeMs: number;
  aoHeightScale?: number;
}

export interface S6kAtlasProgressEvent extends S6kAtlasLayerReport {
  index: number;
  completed: number;
  total: number;
  slot: S6kAtlasSlot;
}

export interface S6kBakeAtlasArrayOptions {
  size?: number;
  format?: 'auto' | 'bc7' | 'bc7-rgba-unorm' | 'astc' | 'astc-4x4-unorm' | 'rgba8';
  generateMips?: boolean;
  layerCount?: number | null;
  totalLayers?: number | null;
  targetTexture?: GPUTexture | null;
  mode?: 'auto' | 'tiled' | 'monolithic';
  extraUsage?: number;
  label?: string;
  passthroughLayers?: readonly S6kAtlasPassthroughSlot[] | null;
  auxLayer?: number | null;
  auxForceAlphaOne?: boolean;
  pipeline?: boolean;
  onProgress?: ((ev: S6kAtlasProgressEvent) => void) | null;
}

export interface S6kAtlasArray {
  texture: GPUTexture;
  view: GPUTextureView;
  createView(desc?: GPUTextureViewDescriptor): GPUTextureView;
  format: GPUTextureFormat;
  isBC: boolean;
  size: number;
  layerCount: number;
  auxLayer: number | null;
  mipCount: number;
  totalBakeMs: number;
  residentBytes: number;
  residentMiB: number;
  layers: S6kAtlasLayerReport[];
  encodeLayer(layer: number, source: S6kPassthroughSource, opts?: S6kEncodeLayerOptions): Promise<{ bakeMs: number; layer: number; size: number; mipCount: number; format: GPUTextureFormat }>;
  encodeLayerPair(layerA: number, sourceA: S6kPassthroughSource, layerB: number, sourceB: S6kPassthroughSource, opts?: S6kEncodeLayerPairOptions): Promise<{ bakeMs: number; layers: [number, number]; size: number; mipCount: number; format: GPUTextureFormat }>;
  packAuxChannel(preset: S6kPresetInput, channelIdx: S6kAuxChannel, dstLayer?: number, opts?: S6kPackAuxOptions): Promise<S6kPackAuxResult>;
  copyLayer(srcLayer: number, dstLayer: number, opts?: { mipCount?: number | null; wait?: boolean }): Promise<void>;
  ledgerSnapshot: S6kLedgerSnapshot | null;
  dispose(): void;
  destroy(): void;
}

export interface S6kLiveUniformParams {
  wetness?: number;
  patina?: number;
  edgeWear?: number;
  wear?: number;
  roughBias?: number;
  coatKc?: readonly [number, number, number] | null;
  coatSc?: readonly [number, number, number] | null;
  coatDepth?: number;
  meanRough?: number | null;
  meanAlbLin?: readonly [number, number, number] | null;
  nonTileBlend?: number;
  preset?: S6kDecodedPreset | Float32Array | null;
}

export interface CreateGelatinSynth6kOptions {
  ledger?: GpuResourceLedger | null;
  trackVram?: 'auto' | boolean;
  label?: string;
}

export interface GelatinSynth6kInstance {
  device: GPUDevice;
  baker: Synth6kBaker;
  ledger: GpuResourceLedger | null;
  gelatinLedger: { snapshot(topN?: number): S6kLedgerSnapshot; resetPeak?(): void } | null;
  hasGelatinLedger: boolean;
  supportsBC: boolean;
  supportsASTC: boolean;
  readonly isDeviceLost: boolean;
  ensureReady(opts?: S6kEnsureReadyOptions): Promise<Synth6kBaker>;
  bakeMaterial(presetInput: S6kPresetInput, opts?: S6kBakeMaterialOptions): Promise<S6kBakedMaterial>;
  bakeGelatinMaterial(presetInput: S6kPresetInput, opts?: S6kBakeGelatinMaterialOptions): Promise<S6kGelatinMaterial>;
  bakeAtlasArray(slots?: readonly S6kAtlasSlot[], opts?: S6kBakeAtlasArrayOptions): Promise<S6kAtlasArray>;
  encodeLayerToTexture(targetTexture: GPUTexture | { texture: GPUTexture }, layer: number, source: S6kPassthroughSource, opts?: S6kEncodeLayerOptions): Promise<{ bakeMs: number; layer: number; size: number; mipCount: number; format: GPUTextureFormat }>;
  encodeLayerToAtlas(srcTex: S6kPassthroughSource, srcLayer: number, dstAtlas: GPUTexture | S6kAtlasArray, dstLayer: number, opts?: S6kEncodeLayerOptions): Promise<{ bakeMs: number; layer: number; size: number; mipCount: number; format: GPUTextureFormat }>;
  encodeLayerPairToAtlas(srcA: S6kPassthroughSource, srcLayerA: number, srcB: S6kPassthroughSource, srcLayerB: number, dstAtlas: GPUTexture | S6kAtlasArray, dstLayerA: number, dstLayerB: number, opts?: S6kEncodeLayerPairOptions): Promise<{ bakeMs: number; layers: [number, number]; size: number; mipCount: number; format: GPUTextureFormat }>;
  encodeAstc4x4Blocks(srcRgbaOrTex: Uint8Array | GPUTexture, width: number, height?: number, opts?: S6kAstcEncodeOptions): Promise<S6kAstcEncodeResult>;
  applyAntiRepeat(src0Tex: GPUTexture, src1Tex: GPUTexture, opts?: S6kAntiRepeatOptions): Promise<{ tex0: GPUTexture; tex1: GPUTexture; width: number; height: number; bakeMs: number; readRGBA8(which: 0 | 1): Promise<Uint8Array>; destroy(): void }>;
  applySurfaceEdit(tex0: GPUTexture, tex1: GPUTexture, edit?: S6kSurfaceEdit, opts?: { layer?: number; wait?: boolean }): Promise<S6kSurfaceEditResult>;
  packAuxChannel(presetInput: S6kPresetInput, dstTexOrAtlas: GPUTexture | S6kAtlasArray, channelIdx?: S6kAuxChannel, opts?: S6kPackAuxOptions): Promise<S6kPackAuxResult>;
  copyAtlasLayer(atlasOrTex: GPUTexture | S6kAtlasArray, srcLayer: number, dstLayer: number, opts?: { mipCount?: number | null; wait?: boolean }): Promise<void>;
  createVirtualCache(opts?: { maxMaterials?: number; poolSlots?: number; coarseSize?: number; virtualSize?: number; bc5Normals?: boolean }): S6kVirtualTileCache;
  packLiveUniform: typeof packLiveUniform;
  releaseScratch(): void;
  vramSnapshot(): S6kLedgerSnapshot | null;
  dispose(): void;
}

export declare function resolveGpuDevice(deviceOrCtx: GelatinGpuContext): GPUDevice;
export declare function getGelatinVramLedger(deviceOrCtx: GelatinGpuContext): { snapshot(topN?: number): S6kLedgerSnapshot; resetPeak?(): void } | null;
export declare function packLiveUniform(params?: S6kLiveUniformParams, out?: Float32Array): Float32Array;
export declare function createGelatinSynth6k(deviceOrCtx: GelatinGpuContext, opts?: CreateGelatinSynth6kOptions): GelatinSynth6kInstance;
