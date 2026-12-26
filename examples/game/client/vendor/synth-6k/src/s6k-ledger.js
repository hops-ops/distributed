// @ts-nocheck
// Honest GPU Resource Ledger for Synth-6K v2
// Tracks exact allocated, steady, peak, and post-dispose bytes for RGBA8, F32, BC7, BC5, and BC4 textures & buffers.

function textureBytes(desc) {
  const w = desc.size.width ?? desc.size[0] ?? 1;
  const h = desc.size.height ?? desc.size[1] ?? 1;
  const d = desc.size.depthOrArrayLayers ?? desc.size[2] ?? 1;
  const fmt = desc.format || 'rgba8unorm';
  const mips = desc.mipLevelCount ?? 1;
  let total = 0;

  const isBc16 = /^(bc7|bc5|bc3|bc2|bc6h)/.test(fmt);
  const isBc8 = /^(bc4|bc1)/.test(fmt);
  const bpp = /rgba32/.test(fmt) ? 16 : /rgba16|rg32/.test(fmt) ? 8 : /r8/.test(fmt) ? 1 : 4;

  for (let m = 0; m < mips; m++) {
    const mw = Math.max(1, w >> m);
    const mh = Math.max(1, h >> m);
    if (isBc16 || isBc8) {
      const bw = Math.max(1, (mw + 3) >> 2);
      const bh = Math.max(1, (mh + 3) >> 2);
      total += bw * bh * d * (isBc16 ? 16 : 8);
    } else {
      total += mw * mh * d * bpp;
    }
  }
  return total;
}

export class GpuResourceLedger {
  constructor(device) {
    this.device = device;
    this.live = new Map();
    this.liveBytes = 0;
    this.peakBytes = 0;
    this.byCategory = {};
    this.allocCount = 0;
    this.destroyCount = 0;
  }

  _track(handle, bytes, category = 'materials') {
    if (!handle || this.live.has(handle)) return handle;
    this.live.set(handle, { bytes, category });
    this.liveBytes += bytes;
    if (this.liveBytes > this.peakBytes) this.peakBytes = this.liveBytes;
    this.byCategory[category] = (this.byCategory[category] || 0) + bytes;
    this.allocCount++;

    const origDestroy = handle.destroy?.bind(handle);
    if (origDestroy) {
      handle.destroy = () => {
        this._untrack(handle);
        origDestroy();
      };
    }
    return handle;
  }

  _untrack(handle) {
    const rec = this.live.get(handle);
    if (!rec) return;
    this.live.delete(handle);
    this.liveBytes -= rec.bytes;
    this.byCategory[rec.category] = Math.max(0, (this.byCategory[rec.category] || 0) - rec.bytes);
    this.destroyCount++;
  }

  createBuffer(desc, category = 'materials-scratch') {
    return this._track(this.device.createBuffer(desc), desc.size, category);
  }

  createTexture(desc, category = 'materials') {
    return this._track(this.device.createTexture(desc), textureBytes(desc), category);
  }

  snapshot() {
    const byCatMiB = {};
    for (const [k, v] of Object.entries(this.byCategory)) {
      byCatMiB[k] = +(v / 1048576).toFixed(3);
    }
    return {
      liveBytes: this.liveBytes,
      peakBytes: this.peakBytes,
      steadyMiB: +(this.liveBytes / 1048576).toFixed(3),
      peakMiB: +(this.peakBytes / 1048576).toFixed(3),
      activeHandles: this.live.size,
      allocCount: this.allocCount,
      destroyCount: this.destroyCount,
      byCategoryBytes: { ...this.byCategory },
      byCategoryMiB: byCatMiB,
    };
  }
}
