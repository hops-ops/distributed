/// <reference types="@webgpu/types" />
// TypeScript declarations for `synth-6k/virtual-cache`

import type { Synth6kBaker } from './baker.js';
import type { S6kPresetInput } from './codec.js';
import type { GpuResourceLedger } from './ledger.js';

export declare class S6kVirtualTileCache {
  baker: Synth6kBaker;
  device: GPUDevice;
  ledger: GpuResourceLedger | null;
  maxMaterials: number;
  poolSlots: number;
  coarseSize: number;
  virtualSize: number;
  apronW: number;
  coarseTex0: GPUTexture;
  coarseTex1: GPUTexture;
  poolTex0: GPUTexture;
  poolTex1: GPUTexture;
  pageTableBuf: GPUBuffer;
  feedbackGpuBuf: GPUBuffer;
  constructor(baker: Synth6kBaker, opts?: { maxMaterials?: number; poolSlots?: number; coarseSize?: number; virtualSize?: number; bc5Normals?: boolean });
  registerMaterial(matId: number, presetInput: S6kPresetInput): Promise<{ matId: number; coarseBakeMs: number }>;
  ensureQuadrant(matId: number, qx: number, qy: number): Promise<{ hit: boolean; slot: number; bakeMs: number }>;
  serviceFeedback(opts?: { maxTilesPerFrame?: number }): Promise<Array<{ hit: boolean; slot: number; bakeMs: number }>>;
  stats(): { maxMaterials: number; registeredMaterials: number; poolSlots: number; occupiedSlots: number; coarseMiB: number | null; finePoolMiB: number | null; totalResidentMiB: number | null };
  dispose(): void;
}
