// @ts-nocheck
// Synth-6K v2 Mode-Q Aproned Virtual Tile Cache (S6kVirtualTileCache)
// Holds up to 32 simultaneous 4096^2 PBR materials in <= 82.3 MiB steady resident VRAM!
//   - Tier 0 (Pinned Coarse BC7 Array): [512, 512, maxMaterials], 10 mips -> 21.33 MiB for 32 materials
//   - Tier 1 (Aproned Fine BC7 Pool):   [1032, 1032, poolSlots], 2 mips (1032^2 + 516^2) -> 2.539 MiB/slot
//   - 4-px true halo apron enables seamless 8x anisotropic filtering across virtual quadrant borders!
//   - 64-byte atomic GPU feedback buffer + frame-budgeted async LRU (max 1 quadrant/frame)

import { QUAD_CORE, VIRTUAL_APRON } from './s6k-schema.js';
import { validateBakeSize } from './s6k-baker.js';

export class S6kVirtualTileCache {
  constructor(baker, {
    maxMaterials = 32,
    poolSlots = 24,
    coarseSize = 512,
    virtualSize = 4096,
    bc5Normals = false,
  } = {}) {
    baker._assertNotLost?.();
    validateBakeSize(baker.device, coarseSize, { min: 64, max: 4096, label: 'coarseSize' });
    validateBakeSize(baker.device, virtualSize, { min: 1024, max: 4096, label: 'virtualSize' });
    this.baker = baker;
    this.device = baker.device;
    this.ledger = baker.ledger;
    this.maxMaterials = maxMaterials;
    this.poolSlots = poolSlots;
    this.coarseSize = coarseSize;
    this.virtualSize = virtualSize;
    this.apronW = QUAD_CORE + 2 * VIRTUAL_APRON; // 1032
    this.bc5Normals = bc5Normals;

    this.presets = new Array(maxMaterials).fill(null);
    this.materialCount = 0;

    // LRU page table: key = matId * 16 + qy * 4 + qx
    this.pageToSlot = new Map();
    this.slotMeta = Array.from({ length: poolSlots }, (_, i) => ({ slot: i, key: -1, lastUsedFrame: -1, fade: 0 }));
    this.frameIndex = 0;

    const useBC = baker.supportsBC;
    const useASTC = !useBC && Boolean(baker.supportsASTC);
    const isCompressed = useBC || useASTC;
    const fmt0 = useBC ? 'bc7-rgba-unorm' : (useASTC ? 'astc-4x4-unorm' : 'rgba8unorm');
    const fmt1 = useBC ? (bc5Normals ? 'bc5-rg-unorm' : 'bc7-rgba-unorm') : (useASTC ? 'astc-4x4-unorm' : 'rgba8unorm');
    const usage = GPUTextureUsage.TEXTURE_BINDING | GPUTextureUsage.COPY_DST | GPUTextureUsage.COPY_SRC
      | (isCompressed ? 0 : GPUTextureUsage.STORAGE_BINDING);
    const mkTex = (desc, cat) => this.ledger ? this.ledger.createTexture(desc, cat) : this.device.createTexture(desc);
    const mkBuf = (desc, cat) => this.ledger ? this.ledger.createBuffer(desc, cat) : this.device.createBuffer(desc);

    const coarseMips = Math.floor(Math.log2(coarseSize)) + 1;
    this.coarseTex0 = mkTex({ label: 's6k-vcache-coarse0', size: [coarseSize, coarseSize, maxMaterials], mipLevelCount: coarseMips, format: fmt0, usage }, 'vcache-coarse');
    this.coarseTex1 = mkTex({ label: 's6k-vcache-coarse1', size: [coarseSize, coarseSize, maxMaterials], mipLevelCount: coarseMips, format: fmt1, usage }, 'vcache-coarse');

    this.poolTex0 = mkTex({ label: 's6k-vcache-pool0', size: [this.apronW, this.apronW, poolSlots], mipLevelCount: 2, format: fmt0, usage }, 'vcache-fine-pool');
    this.poolTex1 = mkTex({ label: 's6k-vcache-pool1', size: [this.apronW, this.apronW, poolSlots], mipLevelCount: 2, format: fmt1, usage }, 'vcache-fine-pool');

    // Page table uniform: maxMaterials * 16 quadrants * 4 bytes (u16 slot|0xFFFF, u8 fade, u8 flags)
    this.pageTableCpu = new Uint32Array(maxMaterials * 16).fill(0x0000ffff);
    this.pageTableBuf = mkBuf({
      label: 's6k-vcache-pagetable',
      size: this.pageTableCpu.byteLength,
      usage: GPUBufferUsage.UNIFORM | GPUBufferUsage.COPY_DST,
    }, 'vcache-meta');
    this.device.queue.writeBuffer(this.pageTableBuf, 0, this.pageTableCpu);

    // 64-byte atomic GPU feedback bitmask (512 bits = 32 materials x 16 quadrants!)
    this.feedbackBytes = Math.max(64, Math.ceil((maxMaterials * 16) / 32) * 4);
    this.feedbackGpuBuf = mkBuf({
      label: 's6k-vcache-feedback-gpu',
      size: this.feedbackBytes,
      usage: GPUBufferUsage.STORAGE | GPUBufferUsage.COPY_SRC | GPUBufferUsage.COPY_DST,
    }, 'vcache-meta');
    this.feedbackReadBuf = mkBuf({
      label: 's6k-vcache-feedback-read',
      size: this.feedbackBytes,
      usage: GPUBufferUsage.COPY_DST | GPUBufferUsage.MAP_READ,
    }, 'vcache-meta');
  }

  // Register material and immediately populate its pinned 512^2 Tier-0 coarse BC7/ASTC layer
  async registerMaterial(matId, presetInput) {
    this.baker._assertNotLost?.();
    if (matId < 0 || matId >= this.maxMaterials) throw new Error(`matId ${matId} out of range`);
    this.presets[matId] = presetInput;
    this.materialCount = Math.max(this.materialCount, matId + 1);
    const res = await this.baker.bakeMaterial(presetInput, {
      size: this.coarseSize,
      mode: 'monolithic',
      format: this.bc5Normals ? 'bc7+bc5' : 'auto',
      generateMips: true,
      targetTex0: this.coarseTex0,
      targetTex1: this.coarseTex1,
      targetLayer: matId,
    });
    return { matId, coarseBakeMs: res.bakeMs };
  }

  _evictLruSlot() {
    let best = this.slotMeta[0];
    for (const s of this.slotMeta) {
      if (s.key === -1) return s;
      if (s.lastUsedFrame < best.lastUsedFrame) best = s;
    }
    if (best.key !== -1) {
      this.pageToSlot.delete(best.key);
      this.pageTableCpu[best.key] = 0x0000ffff;
    }
    return best;
  }

  // Request one quadrant (matId, qx, qy) into the 1032^2 aproned BC7 pool (LRU-managed)
  async ensureQuadrant(matId, qx, qy) {
    this.baker._assertNotLost?.();
    this.frameIndex++;
    const key = matId * 16 + qy * 4 + qx;
    const hitSlot = this.pageToSlot.get(key);
    if (hitSlot !== undefined) {
      const m = this.slotMeta[hitSlot];
      m.lastUsedFrame = this.frameIndex;
      m.fade = 255;
      this.pageTableCpu[key] = (hitSlot & 0xffff) | (255 << 16);
      this.device.queue.writeBuffer(this.pageTableBuf, key * 4, this.pageTableCpu, key, 1);
      return { hit: true, slot: hitSlot, bakeMs: 0 };
    }

    const preset = this.presets[matId];
    if (!preset) throw new Error(`Material ${matId} not registered in S6kVirtualTileCache`);
    const victim = this._evictLruSlot();
    const res = await this.baker.bakeVirtualApronTile(preset, qx, qy, this.poolTex0, this.poolTex1, victim.slot, {
      virtualSize: this.virtualSize,
      bc5Normals: this.bc5Normals,
    });

    victim.key = key;
    victim.lastUsedFrame = this.frameIndex;
    victim.fade = 255;
    this.pageToSlot.set(key, victim.slot);
    this.pageTableCpu[key] = (victim.slot & 0xffff) | (255 << 16);
    this.device.queue.writeBuffer(this.pageTableBuf, 0, this.pageTableCpu);
    return { hit: false, slot: victim.slot, bakeMs: res.bakeMs };
  }

  // Poll 64-byte atomic feedback buffer and stream up to maxTilesPerFrame missing quadrants
  async serviceFeedback({ maxTilesPerFrame = 1 } = {}) {
    this.baker._assertNotLost?.();
    const enc = this.device.createCommandEncoder();
    enc.copyBufferToBuffer(this.feedbackGpuBuf, 0, this.feedbackReadBuf, 0, this.feedbackBytes);
    enc.clearBuffer(this.feedbackGpuBuf, 0, this.feedbackBytes);
    this.device.queue.submit([enc.finish()]);

    await this.baker._raceLost(this.feedbackReadBuf.mapAsync(GPUMapMode.READ, 0, this.feedbackBytes));
    const words = new Uint32Array(this.feedbackReadBuf.getMappedRange(0, this.feedbackBytes).slice(0));
    this.feedbackReadBuf.unmap();

    const streamed = [];
    for (let w = 0; w < words.length && streamed.length < maxTilesPerFrame; w++) {
      let mask = words[w];
      while (mask !== 0 && streamed.length < maxTilesPerFrame) {
        const bit = 31 - Math.clz32(mask & -mask);
        mask &= mask - 1;
        const pageId = w * 32 + bit;
        const matId = pageId >> 4;
        const q = pageId & 15;
        if (matId < this.maxMaterials && this.presets[matId]) {
          streamed.push(await this.ensureQuadrant(matId, q & 3, q >> 2));
        }
      }
    }
    return streamed;
  }

  stats() {
    const snap = this.ledger ? this.ledger.snapshot() : null;
    return {
      maxMaterials: this.maxMaterials,
      registeredMaterials: this.materialCount,
      poolSlots: this.poolSlots,
      occupiedSlots: this.pageToSlot.size,
      coarseMiB: snap?.byCategoryMiB?.['vcache-coarse'] ?? null,
      finePoolMiB: snap?.byCategoryMiB?.['vcache-fine-pool'] ?? null,
      totalResidentMiB: snap ? +((snap.byCategoryMiB['vcache-coarse'] || 0) + (snap.byCategoryMiB['vcache-fine-pool'] || 0)).toFixed(3) : null,
    };
  }

  dispose() {
    this.coarseTex0?.destroy();
    this.coarseTex1?.destroy();
    this.poolTex0?.destroy();
    this.poolTex1?.destroy();
    this.pageTableBuf?.destroy();
    this.feedbackGpuBuf?.destroy();
    this.feedbackReadBuf?.destroy();
    this.pageToSlot.clear();
  }
}
