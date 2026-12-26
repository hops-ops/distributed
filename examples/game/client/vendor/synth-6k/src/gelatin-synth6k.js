// @ts-nocheck
// Synth-6K v6.0 Standard `@gelatin/engine` Integration (src/gelatin-synth6k.js)
// - 100% browser-safe & Node Dawn-safe ES module (ZERO node:* imports; bundles cleanly into single-file Vite/Rolldown HTML!)
// - Accepts WebGPU GPUDevice OR any Gelatin GPU context ({ device }, { renderer: { device } }, { gpu: { device } }, { getDevice() })
// - Auto-detects Gelatin's Symbol.for('gelatin.gpuVramLedger') (trackVram: 'auto', zero double-wrapping!)
// - Supports ALL 3 tiers: Tier 1 Classic (<= 6 KiB) / Ultra (<= 16 KiB), Tier 2 Blueprint (<= 160 KiB, NTC-MLP + residual fine NCA),
//   and Tier 3 NTC (<= 1.5 MiB, continuous 1:1 photographic neural texture compression) with 0.0 ms Tier 1 / Ultra Water overhead!
// - Zero-stall pipelined multi-material `bakeAtlasArray` with in-pass Aux packing & paired BC7 passthrough encoding
// - Universal 12-ch glTF 2.0 / Gelatin v19 PBR drop-in baker (`bakeGelatinMaterial`): baseColor (+Castaño cutout alpha),
//   normal, metallicRoughness/occlusion, emissive (+HDR intensity), anisotropy (+BC7 sign-align), thickness & height!

import {
  S6kBakeError,
  S6kDeviceLostError,
  S6kSizeError,
  Synth6kBaker,
  bcnRowStrideVec4,
  validateBakeSize,
  validateRectDimensions,
} from './s6k-baker.js';
import { crc32c, decodeNtcbSection, decodeS6k, encodeNtcbSection, encodeS6k } from './s6k-codec.js';
import { GpuResourceLedger } from './s6k-ledger.js';
import {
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
  S6K_NCA_HEADER_WORDS,
  S6K_NCAP_FLAG,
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
} from './s6k-schema.js';
import { S6kVirtualTileCache } from './s6k-virtual-cache.js';
import {
  S6kDecodeWorkerPool,
  createDecodeWorkerPool,
  decodeS6kAsync,
  terminateDefaultDecodePool,
} from './s6k-worker-decode.js';

export {
  Synth6kBaker,
  S6kBakeError,
  S6kSizeError,
  S6kDeviceLostError,
  S6kFormatError,
  S6K_CODEC_LIMITS,
  validateBakeSize,
  validateRectDimensions,
  bcnRowStrideVec4,
  GpuResourceLedger,
  S6kVirtualTileCache,
  S6kDecodeWorkerPool,
  createDecodeWorkerPool,
  decodeS6kAsync,
  terminateDefaultDecodePool,
  decodeS6k,
  encodeS6k,
  decodeNtcbSection,
  encodeNtcbSection,
  crc32c,
  CLASSIC_MAX_BYTES,
  ULTRA_MAX_BYTES,
  BLUEPRINT_MAX_BYTES,
  NTC_MAX_BYTES,
  CORE_WORDS,
  S6K_AUX_TYPE,
  S6K_CHANNEL_MASK,
  S6K_CODEC,
  S6K_EMISSIVE_MODE,
  S6K_FOURCC,
  S6K_HARMONIC_MAX,
  S6K_MAGIC,
  S6K_NCA_HEADER_WORDS,
  S6K_NCAP_FLAG,
  S6K_NTCB_FLAG,
  S6K_NTCB_LIMITS,
  S6K_PROFILE,
  S6K_RAW_MAGIC,
  S6K_VERSION_MAJOR,
  S6K_VERSION_MINOR,
  W,
  mipChainBytesBC,
  mipChainBytesRGBA8,
  resolveChannelSlots,
};

const GELATIN_VRAM_LEDGER_SYM = Symbol.for('gelatin.gpuVramLedger');
const isPow2 = (n) => Number.isSafeInteger(n) && n > 0 && (n & (n - 1)) === 0;

/**
 * Resolve a raw `GPUDevice` from a `GPUDevice` directly or any standard `@gelatin/engine` GPU context:
 * `GPUDevice`, `{ device }`, `{ renderer: { device } }`, `{ gpu: { device } }`, or `{ getDevice() }`.
 */
export function resolveGpuDevice(deviceOrCtx) {
  let dev = null;
  if (deviceOrCtx && typeof deviceOrCtx === 'object') {
    if (typeof deviceOrCtx.createBuffer === 'function' && typeof deviceOrCtx.createTexture === 'function') {
      dev = deviceOrCtx;
    } else if (typeof deviceOrCtx.getDevice === 'function') {
      dev = deviceOrCtx.getDevice();
    } else {
      dev = deviceOrCtx.device
        ?? deviceOrCtx.renderer?.device
        ?? (typeof deviceOrCtx.renderer?.getDevice === 'function' ? deviceOrCtx.renderer.getDevice() : null)
        ?? deviceOrCtx.gpu?.device
        ?? (typeof deviceOrCtx.gpu?.getDevice === 'function' ? deviceOrCtx.gpu.getDevice() : null);
    }
  }
  if (!dev || typeof dev.createBuffer !== 'function' || typeof dev.createTexture !== 'function') {
    throw new TypeError(
      '[synth-6k/gelatin] Expected a WebGPU GPUDevice or Gelatin GPU context '
      + '({ device }, { renderer: { device } }, { gpu: { device } }, or { getDevice() }).',
    );
  }
  return dev;
}

/** Return the installed `@gelatin/engine` device-level VRAM ledger on `device`, or `null`. */
export function getGelatinVramLedger(deviceOrCtx) {
  const dev = resolveGpuDevice(deviceOrCtx);
  return dev[GELATIN_VRAM_LEDGER_SYM] ?? null;
}

/**
 * Pack the 64-byte `S6kLiveParams` uniform (`Float32Array(16)`) for zero-rebake live Wetness,
 * Kubelka-Munk Moss/Patina, Convexity Edge Wear, Roughness Bias, and Heitz-Neyret Non-Tiling.
 */
export function packLiveUniform({
  wetness = 0.0,
  patina = 0.0,
  edgeWear = 0.0,
  wear = edgeWear,
  roughBias = 0.0,
  coatKc = null,
  coatSc = null,
  coatDepth = 1.2,
  meanRough = null,
  meanAlbLin = null,
  nonTileBlend = 0.0,
  preset = null,
} = {}, out = new Float32Array(16)) {
  const core = preset?.coreF32 instanceof Float32Array ? preset.coreF32 : (preset instanceof Float32Array ? preset : null);
  const kc = coatKc ?? (core ? [core[W.LIVE_MOSS_KC], core[W.LIVE_MOSS_KC + 1], core[W.LIVE_MOSS_KC + 2]] : [2.6, 1.1, 3.2]);
  const sc = coatSc ?? (core ? [core[W.LIVE_MOSS_SC], core[W.LIVE_MOSS_SC + 1], core[W.LIVE_MOSS_SC + 2]] : [0.9, 1.3, 0.7]);
  const mR = meanRough ?? (core && core[W.MEAN_RGH] > 0 ? core[W.MEAN_RGH] : 0.65);
  const mA = meanAlbLin ?? (core ? [core[W.MEAN_ALB], core[W.MEAN_ALB + 1], core[W.MEAN_ALB + 2]] : [0.3, 0.3, 0.3]);

  out[0] = wetness;
  out[1] = patina;
  out[2] = wear;
  out[3] = roughBias;
  out[4] = kc[0];
  out[5] = kc[1];
  out[6] = kc[2];
  out[7] = coatDepth;
  out[8] = sc[0];
  out[9] = sc[1];
  out[10] = sc[2];
  out[11] = mR;
  out[12] = mA[0];
  out[13] = mA[1];
  out[14] = mA[2];
  out[15] = nonTileBlend;
  return out;
}

function normalizeLayerIndex(val, name) {
  if (val === null || val === undefined) return null;
  if (!Number.isSafeInteger(val) || val < 0) {
    throw new RangeError(`[synth-6k/gelatin] ${name} must be a non-negative integer, got ${val}`);
  }
  return val;
}

function normalizeGelatinSnapshot(g) {
  if (!g) return null;
  const liveBytes = Number(g.liveBytes ?? 0);
  const peakBytes = Number(g.peakBytes ?? 0);
  return {
    ...g,
    liveBytes,
    peakBytes,
    steadyMiB: g.liveMB ?? +(liveBytes / 1048576).toFixed(3),
    peakMiB: g.peakMB ?? +(peakBytes / 1048576).toFixed(3),
    activeHandles: (g.liveTextures ?? 0) + (g.liveBuffers ?? 0),
    source: 'gelatin',
  };
}

/**
 * Create a standard `@gelatin/engine` (v1.7 / v1.8 / v19-ready) Synth-6K v4.0 material synthesizer instance.
 *
 * Accepts a `GPUDevice` or any Gelatin GPU context (`{ device }`, `{ renderer: { device } }`, `{ gpu: { device } }`,
 * or `{ getDevice() }`).
 *
 * `trackVram` defaults to `'auto'`: automatically detects Gelatin's `Symbol.for('gelatin.gpuVramLedger')` on `device`
 * to avoid double-wrapping `createBuffer`/`createTexture`/`.destroy()`, while automatically attaching a standalone
 * `GpuResourceLedger` when running outside Gelatin (e.g. raw WebGPU or Node Dawn).
 */
export function createGelatinSynth6k(deviceOrCtx, {
  ledger = null,
  trackVram = 'auto',
  label = 's6k-gelatin',
} = {}) {
  const device = resolveGpuDevice(deviceOrCtx);
  const gelatinLedger = device[GELATIN_VRAM_LEDGER_SYM] ?? null;

  let activeLedger = null;
  if (ledger) {
    activeLedger = ledger;
  } else if (trackVram === true) {
    activeLedger = new GpuResourceLedger(device);
  } else if (trackVram === 'auto' && !gelatinLedger) {
    activeLedger = new GpuResourceLedger(device);
  }

  const baker = new Synth6kBaker(device, { ledger: activeLedger });
  const supportsBC = baker.supportsBC;
  const supportsASTC = baker.supportsASTC;
  const vcaches = new Set();

  function createTex(desc, cat = 'materials') {
    return activeLedger ? activeLedger.createTexture(desc, cat) : device.createTexture(desc);
  }

  async function ensureReady(opts) {
    await baker.ensureReady(opts);
    return baker;
  }

  async function bakeMaterial(presetInput, opts = {}) {
    return baker.bakeMaterial(presetInput, opts);
  }

  /**
   * Bake a universal 12-channel glTF 2.0 / `@gelatin/engine` v19-ready PBR texture set using `cs_nca_pack_ext`,
   * alpha-weighted Toksvig/LEAN + GPU Castaño cutout coverage mips, `cs_pack_gltf_pbr`, and `FLAG_ANISO_SIGN_ALIGN` BC7.
   * Allocates ONLY active channels (`null` when absent). `materialProps` passes directly into Gelatin `Material(...)` / `scene.add()`.
   */
  async function bakeGelatinMaterial(presetInput, {
    size = 1024,
    format = 'bc7',
    generateMips = true,
    includeHeight = true,
    includeAux = true,
    seedOffset = 0,
    detailSeed = null,
    detailStrength = 1.0,
    maxResidual = null,
    fallbackMetallic = 0.0,
    fallbackThickness = 0.0,
    label: matLabel = null,
    wait = true,
  } = {}) {
    return baker.bakeGltfPbr(presetInput, {
      size,
      format,
      generateMips,
      includeHeight,
      includeAux,
      seedOffset,
      detailSeed,
      detailStrength,
      maxResidual,
      fallbackMetallic,
      fallbackThickness,
      label: matLabel,
      wait,
    });
  }

  /**
   * Encode (BC7/BC5) or copy (RGBA8) a single 2D/array slice — supports both square (`size`) and
   * non-square (`width`, `height`, e.g. `2172x724` BC7 sky plates) targets with 0 B scratch leaks!
   */
  async function encodeLayerToTexture(targetTexture, layer, source, opts = {}) {
    const tex = targetTexture?.texture ?? targetTexture;
    return baker.encodeRGBA8Layer(source, tex, layer, opts);
  }

  /**
   * Encode (BC7) or copy (RGBA8) a single 2D slice of an existing `GPUTexture` (or RGBA8/ImageBitmap/callback)
   * directly into `dstLayer` of `dstAtlas` (uses v4.0 `skipTex0`/`skipTex1` for 2x faster single-slice BC7!).
   */
  async function encodeLayerToAtlas(srcTex, srcLayer, dstAtlas, dstLayer, opts = {}) {
    const tex = dstAtlas?.texture ?? dstAtlas;
    return baker.encodeRGBA8Layer(srcTex, tex, dstLayer, {
      srcLayer: srcLayer ?? 0,
      ...opts,
    });
  }

  /**
   * Encode (BC7) or copy (RGBA8) TWO passthrough slices simultaneously in ONE single `cs_encode_bcn_pair` dispatch!
   */
  async function encodeLayerPairToAtlas(srcA, srcLayerA, srcB, srcLayerB, dstAtlas, dstLayerA, dstLayerB, opts = {}) {
    const tex = dstAtlas?.texture ?? dstAtlas;
    return baker.encodeRGBA8LayerPair(srcA, srcB, tex, dstLayerA, dstLayerB, {
      srcLayerA: srcLayerA ?? 0,
      srcLayerB: srcLayerB ?? 0,
      ...opts,
    });
  }

  /**
   * Pack an NCAP preset's 9th physical Aux channel (Metallic or Translucency) into channel `channelIdx`
   * (`0='r', 1='g', 2='b', 3='a'`, or `'gray'/null`) of `dstTexOrAtlas`.
   */
  async function packAuxChannel(presetInput, dstTexOrAtlas, channelIdx = 0, opts = {}) {
    const tex = dstTexOrAtlas?.texture ?? dstTexOrAtlas;
    return baker.packAuxChannel(presetInput, tex, channelIdx, opts);
  }

  /** Copy all mip levels from `srcLayer` to `dstLayer` inside the same `texture_2d_array` (BC7 & RGBA8 safe). */
  async function copyAtlasLayer(atlasOrTex, srcLayer, dstLayer, { mipCount = null, wait = true } = {}) {
    const tex = atlasOrTex?.texture ?? atlasOrTex;
    const isBC = /^bc[1-7]/.test(tex.format ?? '');
    const mips = mipCount ?? tex.mipLevelCount ?? 1;
    const w0 = tex.width;
    const h0 = tex.height;
    const enc = device.createCommandEncoder();
    for (let m = 0; m < mips; m++) {
      const mw = isBC ? Math.max(4, w0 >> m) : Math.max(1, w0 >> m);
      const mh = isBC ? Math.max(4, h0 >> m) : Math.max(1, h0 >> m);
      enc.copyTextureToTexture(
        { texture: tex, mipLevel: m, origin: [0, 0, srcLayer] },
        { texture: tex, mipLevel: m, origin: [0, 0, dstLayer] },
        [mw, mh, 1],
      );
    }
    device.queue.submit([enc.finish()]);
    if (wait) {
      await device.queue.onSubmittedWorkDone();
    }
  }

  /**
   * Zero-stall pipelined multi-material atlas baker:
   * Bakes arbitrary `.s6k` presets (+ optional in-pass 9th-channel `auxLayer` + passthrough layers)
   * directly into a single GPU `texture_2d_array` (`bc7-rgba-unorm` or `rgba8unorm`, full mip chain!)
   * submitting all GPU work back-to-back with ONE single `await device.queue.onSubmittedWorkDone()` at the end.
   *
   * Optional in-pass Aux packing:
   *  - Pass `auxLayer: 37` in options and `auxChannel: 0 | 1 | 2 | 3 | 'r' | 'g' | 'b' | 'a'` on any `.s6k` slot
   *    to pack Metallic/Translucency straight from the already-computed NCA state with ZERO redundant NCA runs!
   */
  async function encodeAstc4x4Blocks(srcRgbaOrTex, width, height = width, opts = {}) {
    return baker.encodeAstc4x4Blocks(srcRgbaOrTex, width, height, opts);
  }

  async function applyAntiRepeat(src0Tex, src1Tex, opts = {}) {
    return baker.applyAntiRepeat(src0Tex, src1Tex, opts);
  }

  async function applySurfaceEdit(tex0, tex1, edit, opts = {}) {
    return baker.applySurfaceEdit(tex0, tex1, edit, opts);
  }

  async function bakeAtlasArray(slots = [], {
    size = 1024,
    format = 'auto',
    generateMips = true,
    layerCount = null,
    totalLayers = null,
    targetTexture = null,
    mode = 'auto',
    extraUsage = 0,
    label: atlasLabel = `${label}-atlas`,
    passthroughLayers = null,
    auxLayer = null,
    auxForceAlphaOne = true,
    pipeline = true,
    onProgress = null,
  } = {}) {
    baker._assertNotLost();
    const t0 = performance.now();
    validateBakeSize(device, size, { min: 64, max: 4096, label: 'bakeAtlasArray size' });
    if (!Array.isArray(slots)) {
      throw new TypeError('[synth-6k/gelatin] bakeAtlasArray expects slots to be an array.');
    }

    const resolvedAuxLayer = normalizeLayerIndex(auxLayer, 'auxLayer');
    const combined = passthroughLayers?.length ? [...slots, ...passthroughLayers] : [...slots];

    let maxLayer = resolvedAuxLayer !== null ? resolvedAuxLayer : -1;
    let hasAnyAuxSlot = false;
    let writesAuxAlpha = false;

    const normalized = combined.map((slot, idx) => {
      if (!slot || typeof slot !== 'object') {
        throw new TypeError(`[synth-6k/gelatin] Slot #${idx} must be an object.`);
      }
      const hasPreset = slot.preset !== undefined && slot.preset !== null;
      if (hasPreset) {
        const layer0 = normalizeLayerIndex(
          slot.albedoRoughLayer !== undefined ? slot.albedoRoughLayer : (slot.layer0 !== undefined ? slot.layer0 : slot.layer),
          `slots[${idx}].albedoRoughLayer`,
        );
        const layer1 = normalizeLayerIndex(
          slot.normalAoHeightLayer !== undefined ? slot.normalAoHeightLayer : slot.layer1,
          `slots[${idx}].normalAoHeightLayer`,
        );
        if (layer0 === null && layer1 === null) {
          throw new RangeError(`[synth-6k/gelatin] Preset slot #${idx} must specify albedoRoughLayer and/or normalAoHeightLayer.`);
        }
        if (layer0 !== null && layer1 !== null && layer0 === layer1) {
          throw new RangeError(`[synth-6k/gelatin] Preset slot #${idx} cannot map albedoRoughLayer and normalAoHeightLayer to the same layer (${layer0}).`);
        }
        let auxMode = null;
        if (slot.auxChannel !== undefined && slot.auxChannel !== null) {
          auxMode = Synth6kBaker.normalizeAuxChannelMode(slot.auxChannel);
          hasAnyAuxSlot = true;
          if (auxMode === 4) writesAuxAlpha = true;
        }
        if (layer0 !== null) maxLayer = Math.max(maxLayer, layer0);
        if (layer1 !== null) maxLayer = Math.max(maxLayer, layer1);
        return { kind: 's6k', slot, layer0, layer1, auxMode };
      }

      const layer = normalizeLayerIndex(
        slot.layer !== undefined ? slot.layer : slot.albedoRoughLayer,
        `slots[${idx}].layer`,
      );
      if (layer === null) {
        throw new RangeError(`[synth-6k/gelatin] Passthrough slot #${idx} must specify a layer index.`);
      }
      const copyFromLayer = normalizeLayerIndex(slot.copyFromLayer, `slots[${idx}].copyFromLayer`);
      if (copyFromLayer !== null) maxLayer = Math.max(maxLayer, copyFromLayer);
      maxLayer = Math.max(maxLayer, layer);
      return { kind: copyFromLayer !== null ? 'copy' : 'passthrough', slot, layer0: layer, layer1: copyFromLayer, auxMode: null };
    });

    if (hasAnyAuxSlot && resolvedAuxLayer === null) {
      throw new RangeError('[synth-6k/gelatin] Slots with auxChannel require options.auxLayer to be specified.');
    }

    const requestedLayers = layerCount ?? totalLayers;
    const resolvedLayers = requestedLayers !== null && requestedLayers !== undefined
      ? requestedLayers
      : Math.max(1, targetTexture?.depthOrArrayLayers ?? (maxLayer + 1));

    if (!Number.isSafeInteger(resolvedLayers) || resolvedLayers < 1) {
      throw new RangeError(`[synth-6k/gelatin] layerCount must be a positive integer, got ${resolvedLayers}`);
    }
    if (maxLayer >= resolvedLayers) {
      throw new RangeError(`[synth-6k/gelatin] Slot layer index ${maxLayer} exceeds atlas layerCount (${resolvedLayers}).`);
    }

    const resolvedFmt = targetTexture
      ? { format0: targetTexture.format, isBC: /^bc[1-7]/.test(targetTexture.format), isASTC: /^astc-4x4/.test(targetTexture.format), isCompressed: /^(?:bc[1-7]|astc-4x4)/.test(targetTexture.format) }
      : baker._resolveCompressedFormat(format, { allowBc5: false });
    await baker.ensureReady({ nca: hasAnyAuxSlot, astc: resolvedFmt.isASTC });

    const gpuFormat = resolvedFmt.format0;
    const actualIsBC = resolvedFmt.isBC;
    const actualIsASTC = resolvedFmt.isASTC;
    const actualIsCompressed = resolvedFmt.isCompressed;
    const mipCount = targetTexture
      ? targetTexture.mipLevelCount
      : (generateMips ? (Math.floor(Math.log2(size)) + 1) : 1);

    const ownsTexture = !targetTexture;
    const usage = GPUTextureUsage.TEXTURE_BINDING | GPUTextureUsage.COPY_DST | GPUTextureUsage.COPY_SRC
      | (actualIsCompressed ? 0 : GPUTextureUsage.STORAGE_BINDING)
      | extraUsage;

    return baker._runGuarded(async (owned) => {
    const texture = targetTexture ?? createTex({
      label: atlasLabel,
      size: [size, size, resolvedLayers],
      mipLevelCount: mipCount,
      format: gpuFormat,
      usage,
    }, 'materials');
    if (ownsTexture) owned.push(texture);

    const reports = [];
    const waitPerSlot = !pipeline;
    let auxPair = null;
    let auxWrittenCount = 0;
    let auxCurTex = null;
    if (hasAnyAuxSlot && resolvedAuxLayer !== null) {
      auxPair = baker._getAuxWorkPair(size, mipCount);
    }

    try {
      const total = normalized.length;
      for (let i = 0; i < total; i++) {
        const entry = normalized[i];
        const { kind, slot, layer0, layer1, auxMode } = entry;
        let report;

        if (kind === 's6k') {
          let auxPack = null;
          if (auxMode !== null && auxPair) {
            const isFirst = auxWrittenCount === 0;
            const dstAuxTex = (auxWrittenCount & 1) === 0 ? auxPair.texA : auxPair.texB;
            const prevAuxTex = isFirst ? null : auxCurTex;
            auxPack = {
              dstTex: dstAuxTex,
              prevTex: prevAuxTex,
              channelMode: auxMode,
              initZero: isFirst,
              forceAlphaOne: Boolean(auxForceAlphaOne && !writesAuxAlpha),
            };
            auxCurTex = dstAuxTex;
            auxWrittenCount++;
          }

          const res = await baker.bakeMaterial(slot.preset, {
            size,
            mode: slot.mode ?? mode,
            format: actualIsASTC ? 'astc' : (actualIsBC ? 'bc7' : 'rgba8'),
            generateMips: mipCount > 1,
            seedOffset: slot.seedOffset ?? 0,
            detailSeed: slot.detailSeed ?? null,
            detailStrength: slot.detailStrength ?? 1.0,
            maxResidual: slot.maxResidual ?? null,
            unbounded: Boolean(slot.unbounded),
            overrideOtEnabled: slot.overrideOtEnabled ?? null,
            overrideDtcwtJ: slot.overrideDtcwtJ ?? null,
            targetTex0: layer0 !== null ? texture : null,
            targetTex1: layer1 !== null ? texture : null,
            targetLayer0: layer0,
            targetLayer1: layer1,
            wait: waitPerSlot,
            auxPack,
            _reentrant: true,
          });
          report = {
            kind: 's6k',
            slug: slot.name ?? res.slug,
            layer0,
            layer1,
            auxChannel: auxMode !== null ? slot.auxChannel : null,
            bakeMs: res.bakeMs,
            aoHeightScale: res.aoHeightScale,
          };
        } else if (kind === 'copy') {
          const ct0 = performance.now();
          await copyAtlasLayer(texture, layer1, layer0, { mipCount, wait: waitPerSlot });
          report = {
            kind: 'copy',
            slug: slot.name ?? `copy-L${layer1}-to-L${layer0}`,
            layer0,
            layer1: null,
            copiedFrom: layer1,
            bakeMs: +(performance.now() - ct0).toFixed(2),
          };
        } else if (slot.source !== undefined && slot.source !== null) {
          const res = await baker.encodeRGBA8Layer(slot.source, texture, layer0, {
            size,
            generateMips: mipCount > 1,
            mipCount: slot.mipCount ?? mipCount,
            srcLayer: slot.srcLayer ?? 0,
            srcWidth: slot.srcWidth ?? null,
            srcHeight: slot.srcHeight ?? null,
            hasMips: Boolean(slot.hasMips),
            colorSpace: slot.colorSpace ?? 'linear',
            bcMode: slot.bcMode ?? null,
            enableMode5: Boolean(slot.enableMode5),
            uniformWeights: Boolean(slot.uniformWeights),
            wrap: slot.wrap !== false,
            wait: waitPerSlot,
            _reentrant: true,
          });
          report = {
            kind: 'passthrough',
            slug: slot.name ?? `layer-${layer0}`,
            layer0,
            layer1: null,
            bakeMs: res.bakeMs,
          };
        } else {
          report = {
            kind: 'reserved',
            slug: slot.name ?? `layer-${layer0}`,
            layer0,
            layer1: null,
            bakeMs: 0,
          };
        }

        reports.push(report);
        if (typeof onProgress === 'function') {
          onProgress({
            index: i,
            completed: i + 1,
            total,
            slot,
            ...report,
          });
        }
      }

      if (auxCurTex && resolvedAuxLayer !== null) {
        baker._finalizeAuxToAtlas(auxCurTex, texture, resolvedAuxLayer, {
          size,
          mipCount,
          generateMips: mipCount > 1,
        });
      }

      if (pipeline) {
        await baker._raceLost(device.queue.onSubmittedWorkDone());
        baker._flushDeferredDestroy();
      }
    } finally {}

    const perLayerBytes = actualIsCompressed
      ? (mipCount > 1 ? mipChainBytesBC(size, 16) : ((Math.max(4, size) >> 2) ** 2) * 16)
      : (mipCount > 1 ? mipChainBytesRGBA8(size) : size * size * 4);
    const residentBytes = perLayerBytes * resolvedLayers;
    const viewDesc = {
      dimension: '2d-array',
      baseMipLevel: 0,
      mipLevelCount: mipCount,
      baseArrayLayer: 0,
      arrayLayerCount: resolvedLayers,
    };
    const view = texture.createView(viewDesc);

    const disposeAtlas = () => {
      if (ownsTexture) texture.destroy();
    };

    return {
      texture,
      view,
      createView: (desc = {}) => texture.createView({ ...viewDesc, ...desc }),
      format: gpuFormat,
      isBC: actualIsBC,
      isASTC: actualIsASTC,
      isCompressed: actualIsCompressed,
      size,
      layerCount: resolvedLayers,
      auxLayer: auxCurTex ? resolvedAuxLayer : null,
      mipCount,
      totalBakeMs: +(performance.now() - t0).toFixed(2),
      residentBytes,
      residentMiB: +(residentBytes / 1048576).toFixed(3),
      layers: reports,
      encodeLayer: (layer, source, opts = {}) => baker.encodeRGBA8Layer(source, texture, layer, {
        size,
        generateMips: mipCount > 1,
        ...opts,
      }),
      encodeLayerPair: (layerA, sourceA, layerB, sourceB, opts = {}) => baker.encodeRGBA8LayerPair(
        sourceA, sourceB, texture, layerA, layerB, { size, generateMips: mipCount > 1, ...opts },
      ),
      packAuxChannel: (preset, channelIdx, dstLayer = resolvedAuxLayer ?? 0, opts = {}) => baker.packAuxChannel(
        preset, texture, channelIdx, { size, dstLayer, generateMips: mipCount > 1, ...opts },
      ),
      copyLayer: (srcLayer, dstLayer, opts = {}) => copyAtlasLayer(texture, srcLayer, dstLayer, { mipCount, ...opts }),
      ledgerSnapshot: vramSnapshot(),
      dispose: disposeAtlas,
      destroy: disposeAtlas,
    };
    }, { wait: true });
  }

  function createVirtualCache(vcOpts = {}) {
    const vc = new S6kVirtualTileCache(baker, vcOpts);
    vcaches.add(vc);
    const origDispose = vc.dispose.bind(vc);
    vc.dispose = () => {
      vcaches.delete(vc);
      origDispose();
    };
    return vc;
  }

  function releaseScratch() {
    baker.releaseScratch();
  }

  function vramSnapshot() {
    if (activeLedger) return activeLedger.snapshot();
    if (gelatinLedger && typeof gelatinLedger.snapshot === 'function') {
      return normalizeGelatinSnapshot(gelatinLedger.snapshot());
    }
    return null;
  }

  function dispose() {
    for (const vc of [...vcaches]) vc.dispose();
    vcaches.clear();
    baker.dispose();
  }

  return {
    device,
    baker,
    ledger: activeLedger,
    gelatinLedger,
    hasGelatinLedger: Boolean(gelatinLedger),
    supportsBC,
    supportsASTC,
    get isDeviceLost() { return baker.isDeviceLost; },
    ensureReady,
    bakeMaterial,
    bakeGelatinMaterial,
    bakeAtlasArray,
    encodeLayerToTexture,
    encodeLayerToAtlas,
    encodeLayerPairToAtlas,
    encodeAstc4x4Blocks,
    applyAntiRepeat,
    applySurfaceEdit,
    packAuxChannel,
    copyAtlasLayer,
    createVirtualCache,
    packLiveUniform,
    releaseScratch,
    vramSnapshot,
    dispose,
  };
}
