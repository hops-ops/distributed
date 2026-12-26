/// <reference types="@webgpu/types" />
// TypeScript declarations for `synth-6k/ledger`

export interface S6kLedgerSnapshot {
  liveBytes: number;
  peakBytes: number;
  steadyMiB: number;
  peakMiB: number;
  activeHandles: number;
  allocCount?: number;
  destroyCount?: number;
  byCategoryBytes?: Record<string, number>;
  byCategoryMiB?: Record<string, number>;
  liveMB?: number;
  peakMB?: number;
  liveTextures?: number;
  liveBuffers?: number;
  source?: 'gelatin' | string;
}

export declare class GpuResourceLedger {
  device: GPUDevice;
  liveBytes: number;
  peakBytes: number;
  allocCount: number;
  destroyCount: number;
  constructor(device: GPUDevice);
  createBuffer(desc: GPUBufferDescriptor, category?: string): GPUBuffer;
  createTexture(desc: GPUTextureDescriptor, category?: string): GPUTexture;
  snapshot(): S6kLedgerSnapshot;
}
