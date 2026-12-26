/// <reference types="@webgpu/types" />
// TypeScript declarations for `synth-6k/baker`

import type { S6kPresetInput } from './codec.js';
import type { GpuResourceLedger, S6kLedgerSnapshot } from './ledger.js';
import type { S6kAuxChannel, S6kAuxType, S6kBcMode, S6kChannelSlots, S6kColorSpace, S6kFormat } from './schema.js';

export type S6kPassthroughCallback = (ctx: {
  device: GPUDevice;
  texture: GPUTexture;
  view: GPUTextureView;
  size: number;
  layer: number;
}) => void | Promise<void>;

export type S6kPassthroughSource =
  | GPUTexture
  | Uint8Array
  | ArrayBuffer
  | ArrayBufferView
  | ImageBitmap
  | HTMLCanvasElement
  | OffscreenCanvas
  | HTMLImageElement
  | S6kPassthroughCallback;

export interface S6kEnsureReadyOptions {
  legacy?: boolean;
  nca?: boolean;
  living?: boolean;
  astc?: boolean;
  v5Ext?: boolean;
  v6Ntc?: boolean;
}

export interface S6kAntiRepeatOptions {
  outW?: number;
  outH?: number;
  scale?: number;
  uvRepeat?: number;
  seed?: number;
  tileOffset?: readonly [number, number];
  meanAlbLin?: readonly [number, number, number];
  meanRough?: number;
  contrastPreserve?: number;
  rotate?: boolean | '90' | '180';
  seamless?: boolean;
  wrapPeriod?: number;
  heightSharpen?: number;
}

export interface S6kSurfaceEdit {
  x?: number;
  y?: number;
  x2?: number | null;
  y2?: number | null;
  normalized?: boolean;
  shape?: 'circle' | 'capsule';
  radius?: number;
  heightDelta?: number;
  wetness?: number;
  patina?: number;
  wear?: number;
  rimStrength?: number;
  normalStrength?: number;
  wrap?: boolean;
  coatKc?: readonly [number, number, number];
  coatSc?: readonly [number, number, number];
  coatDepth?: number;
  roughBias?: number;
}

export interface S6kSurfaceEditResult {
  editMs: number;
  dirtyRect: { x: number; y: number; width: number; height: number };
  dirtyTiles: number;
  totalTiles: number;
  touchedFraction: number;
}

export interface S6kAstcEncodeOptions {
  uniformWeights?: boolean;
  enableDualPlane?: boolean;
  dualPlaneAlpha?: boolean;
  anisoSignAlign?: boolean;
}

export interface S6kAstcEncodeResult {
  blocks: Uint8Array;
  blocksX: number;
  blocksY: number;
  width: number;
  height: number;
  encodeMs: number;
}

export interface S6kBakeAuxPackTarget {
  dstTex: GPUTexture;
  prevTex?: GPUTexture | null;
  channelMode: 0 | 1 | 2 | 3 | 4;
  initZero?: boolean;
  forceAlphaOne?: boolean;
}

export interface S6kBakeMaterialOptions {
  size?: number;
  mode?: 'auto' | 'tiled' | 'monolithic';
  format?: S6kFormat;
  generateMips?: boolean;
  seedOffset?: number;
  detailSeed?: number | null;
  detailStrength?: number;
  maxResidual?: number | null;
  antiRepeat?: boolean | S6kAntiRepeatOptions | null;
  unbounded?: boolean;
  overrideOtEnabled?: boolean | null;
  overrideDtcwtJ?: number | null;
  captureDiagnostics?: boolean;
  targetTex0?: GPUTexture | null;
  targetTex1?: GPUTexture | null;
  targetLayer?: number | null;
  targetLayer0?: number | null;
  targetLayer1?: number | null;
  wait?: boolean;
  auxPack?: S6kBakeAuxPackTarget | null;
}

export interface S6kBakedMaterial {
  slug: string;
  tex0: GPUTexture | null;
  tex1: GPUTexture | null;
  albedoRoughTex: GPUTexture | null;
  normalAoHeightTex: GPUTexture | null;
  format0: GPUTextureFormat;
  format1: GPUTextureFormat;
  layer0: number | null;
  layer1: number | null;
  isBC: boolean;
  isASTC?: boolean;
  isCompressed?: boolean;
  antiRepeat?: boolean;
  isNca?: boolean;
  isNtc?: boolean;
  isBlueprint?: boolean;
  isV5?: boolean;
  isV6?: boolean;
  borderClamp?: boolean;
  profile?: number;
  hiddenH?: number;
  channelMask?: number;
  auxType?: S6kAuxType;
  numLevels?: number;
  size: number;
  mipCount: number;
  bakeMs: number;
  residentBytes: number;
  residentMiB: number;
  height512: Float32Array | null;
  aoHeightScale: number;
  ledgerSnapshot: S6kLedgerSnapshot | null;
  readMipRGBA8(which: 0 | 1 | '0' | '1' | 'tex0' | 'tex1', mip?: number): Promise<Uint8Array>;
  readMipRawBytes(which: 0 | 1 | '0' | '1' | 'tex0' | 'tex1', mip?: number): Promise<Uint8Array>;
  destroy(): void;
}

export interface S6kEncodeLayerOptions {
  size?: number | null;
  width?: number | null;
  height?: number | null;
  generateMips?: boolean;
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
  wait?: boolean;
}

export interface S6kEncodeLayerPairOptions {
  dstTexB?: GPUTexture;
  size?: number | null;
  generateMips?: boolean;
  mipCount?: number | null;
  srcLayerA?: number;
  srcLayerB?: number;
  srcWidthA?: number | null;
  srcHeightA?: number | null;
  srcWidthB?: number | null;
  srcHeightB?: number | null;
  hasMips?: boolean;
  hasMipsA?: boolean;
  hasMipsB?: boolean;
  colorSpace?: S6kColorSpace;
  colorSpaceA?: S6kColorSpace;
  colorSpaceB?: S6kColorSpace;
  bcModeA?: S6kBcMode;
  bcModeB?: S6kBcMode;
  enableMode5?: boolean;
  uniformWeights?: boolean;
  wrap?: boolean;
  wrapA?: boolean;
  wrapB?: boolean;
  wait?: boolean;
}

export interface S6kPackAuxOptions {
  size?: number | null;
  dstLayer?: number;
  initZero?: boolean;
  forceAlphaOne?: boolean;
  generateMips?: boolean;
  seedOffset?: number;
  detailSeed?: number | null;
  detailStrength?: number;
  maxResidual?: number | null;
  wait?: boolean;
}

export interface S6kPackAuxResult {
  slug: string;
  auxType: S6kAuxType;
  channelMode: number;
  size: number;
  mipCount: number;
  layer: number;
  bakeMs: number;
}

export interface S6kBakeGelatinMaterialOptions {
  size?: number;
  format?: 'auto' | 'bc7' | 'bc7-rgba-unorm' | 'astc' | 'astc-4x4-unorm' | 'rgba8';
  generateMips?: boolean;
  includeHeight?: boolean;
  includeAux?: boolean;
  seedOffset?: number;
  detailSeed?: number | null;
  detailStrength?: number;
  maxResidual?: number | null;
  antiRepeat?: boolean | S6kAntiRepeatOptions | null;
  fallbackMetallic?: number;
  fallbackThickness?: number;
  label?: string | null;
  wait?: boolean;
}

export interface GelatinPbrMaterialProps {
  color: [number, number, number];
  roughness: number;
  metallic: number;
  normalStrength: number;
  aoStrength: number;
  baseColorTexture: GPUTexture;
  normalTexture: GPUTexture;
  metallicRoughnessTexture: GPUTexture;
  occlusionTexture: GPUTexture;
  alphaMode?: 'MASK';
  alphaCutoff?: number;
  doubleSided?: boolean;
  emissiveTexture?: GPUTexture;
  emissive?: [number, number, number];
  emissiveIntensity?: number;
  anisotropyTexture?: GPUTexture;
  anisotropy?: number;
  anisoAngle?: number;
  thicknessTexture?: GPUTexture;
  thickness?: number;
}

export interface S6kGelatinMaterial {
  slug: string;
  baseColorTexture: GPUTexture;
  normalTexture: GPUTexture;
  metallicRoughnessTexture: GPUTexture;
  occlusionTexture: GPUTexture;
  heightTexture: GPUTexture | null;
  thicknessTexture: GPUTexture | null;
  emissiveTexture: GPUTexture | null;
  anisotropyTexture: GPUTexture | null;
  materialProps: GelatinPbrMaterialProps;
  channelMask: number;
  slots: S6kChannelSlots;
  auxType: S6kAuxType;
  hasMetallic: boolean;
  hasThickness: boolean;
  hasTranslucency: boolean;
  hasOpacity: boolean;
  hasEmissive: boolean;
  hasAnisotropy: boolean;
  isNtc?: boolean;
  isBlueprint?: boolean;
  borderClamp?: boolean;
  alphaCutoff: number | null;
  emissiveIntensity: number;
  format: GPUTextureFormat;
  isBC: boolean;
  size: number;
  mipCount: number;
  bakeMs: number;
  residentBytes: number;
  residentMiB: number;
  dispose(): void;
  destroy(): void;
}

export declare class S6kBakeError extends Error {
  code: string;
  gpuErrors?: string[];
  constructor(message: string, opts?: { code?: string; gpuErrors?: string[] | null; cause?: unknown });
}

export declare class S6kSizeError extends S6kBakeError {
  size: number | null;
  min: number | null;
  max: number | null;
  constructor(message: string, opts?: { size?: number | null; min?: number | null; max?: number | null });
}

export declare class S6kDeviceLostError extends S6kBakeError {
  reason: string;
  lostMessage: string;
  constructor(info?: { reason?: string; message?: string } | null);
}

export declare function validateBakeSize(
  device: GPUDevice | null | undefined,
  size: number,
  opts?: { min?: number; max?: number | null; requirePow2?: boolean; label?: string },
): number;

export declare function validateRectDimensions(
  device: GPUDevice | null | undefined,
  width: number,
  height: number,
  opts?: { min?: number; blockAligned?: boolean; label?: string },
): { width: number; height: number };

export declare function bcnRowStrideVec4(w: number): { blocksX: number; bytesPerRow: number; strideVec4: number };

export declare class Synth6kBaker {
  device: GPUDevice;
  ledger: GpuResourceLedger | null;
  supportsBC: boolean;
  supportsASTC: boolean;
  readonly isDeviceLost: boolean;
  pipelineCompileMs: number;
  static normalizeAuxChannelMode(channelIdx: S6kAuxChannel): 0 | 1 | 2 | 3 | 4;
  constructor(device: GPUDevice, opts?: { ledger?: GpuResourceLedger | null });
  ensureReady(opts?: S6kEnsureReadyOptions): Promise<void>;
  bakeMaterial(presetInput: S6kPresetInput, opts?: S6kBakeMaterialOptions): Promise<S6kBakedMaterial>;
  bakeGltfPbr(presetInput: S6kPresetInput, opts?: S6kBakeGelatinMaterialOptions): Promise<S6kGelatinMaterial>;
  packAuxChannel(presetInput: S6kPresetInput, dstAuxTex: GPUTexture, channelIdx?: S6kAuxChannel, opts?: S6kPackAuxOptions): Promise<S6kPackAuxResult>;
  encodeRGBA8Layer(source: S6kPassthroughSource, dstTex: GPUTexture, dstLayer?: number, opts?: S6kEncodeLayerOptions): Promise<{ bakeMs: number; layer: number; size: number; width?: number; height?: number; mipCount: number; format: GPUTextureFormat }>;
  encodeRGBA8LayerPair(sourceA: S6kPassthroughSource, sourceB: S6kPassthroughSource, dstTex: GPUTexture, layerA: number, layerB: number, opts?: S6kEncodeLayerPairOptions): Promise<{ bakeMs: number; layers: [number, number]; size: number; mipCount: number; format: GPUTextureFormat }>;
  encodeAstc4x4Blocks(srcRgbaOrTex: Uint8Array | GPUTexture, width: number, height?: number, opts?: S6kAstcEncodeOptions): Promise<S6kAstcEncodeResult>;
  bakeVirtualApronTile(presetInput: S6kPresetInput, qx: number, qy: number, dstBc0: GPUTexture, dstBc1: GPUTexture, slotLayer: number, opts?: { virtualSize?: number; apron?: number; seedOffset?: number; bc5Normals?: boolean }): Promise<{ bakeMs: number; apronW: number; slotLayer: number }>;
  applyLivingPreview(src0Tex: GPUTexture, src1Tex: GPUTexture, size: number, opts?: { wetness?: number; patina?: number; wear?: number; roughBias?: number; coatKc?: readonly [number, number, number]; coatSc?: readonly [number, number, number]; coatDepth?: number }): Promise<{ tex0: GPUTexture; tex1: GPUTexture; readRGBA8(which: 0 | 1): Promise<Uint8Array>; destroy(): void }>;
  applyAntiRepeat(src0Tex: GPUTexture, src1Tex: GPUTexture, opts?: S6kAntiRepeatOptions): Promise<{ tex0: GPUTexture; tex1: GPUTexture; width: number; height: number; bakeMs: number; readRGBA8(which: 0 | 1): Promise<Uint8Array>; destroy(): void }>;
  applySurfaceEdit(tex0: GPUTexture, tex1: GPUTexture, edit?: S6kSurfaceEdit, opts?: { layer?: number; wait?: boolean }): Promise<S6kSurfaceEditResult>;
  readTextureMipRGBA8(texture: GPUTexture, mip: number, w: number, layer?: number, h?: number): Promise<Uint8Array>;
  readTextureMipRaw(texture: GPUTexture, mip: number, w: number, layer?: number, isBC?: boolean, h?: number): Promise<Uint8Array>;
  verifyWaveletImpulse(size?: number, levels?: number): Promise<{ size: number; levels: number; maxAbsErr: number; energyRatio: number; passed: boolean }>;
  verifyCavityEndpoints(): Promise<{ tested: number; violations: number; passed: boolean }>;
  verifyGradWrap(presetInput: S6kPresetInput, opts?: { size?: number }): Promise<{ nonFinite: number; maxWrapErrU: number; maxWrapErrV: number; maxWrapErrUV: number; maxEdgeErr: number; maxGradErr: number; passed: boolean }>;
  releaseScratch(): void;
  dispose(): void;
}
