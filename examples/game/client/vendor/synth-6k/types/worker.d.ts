// TypeScript declarations for `synth-6k/worker`

import type { S6kDecodedPreset } from './codec.js';

export type S6kDecodeInput = Uint8Array | ArrayBuffer | ArrayBufferView;

export interface S6kDecodeWorkerPoolOptions {
  maxWorkers?: number | null;
  workerUrl?: string | URL | null;
  fallbackMainThread?: boolean;
}

export interface S6kDecodeWorkerPoolStats {
  mode: 'uninitialized' | 'browser-worker' | 'node-worker-threads' | 'main-thread-fallback' | string;
  maxWorkers: number;
  activeWorkers: number;
  busyWorkers: number;
  queuedJobs: number;
  decodedCount: number;
  terminated: boolean;
}

export declare class S6kDecodeWorkerPool {
  maxWorkers: number;
  workerUrl: string | URL | null;
  fallbackMainThread: boolean;
  constructor(opts?: S6kDecodeWorkerPoolOptions);
  decode(input: S6kDecodeInput, opts?: { transferInput?: boolean }): Promise<S6kDecodedPreset>;
  stats(): S6kDecodeWorkerPoolStats;
  terminate(): void;
  dispose(): void;
}

export declare function createDecodeWorkerPool(opts?: S6kDecodeWorkerPoolOptions): S6kDecodeWorkerPool;
export declare function decodeS6kAsync(
  input: S6kDecodeInput,
  opts?: { pool?: S6kDecodeWorkerPool | null; transferInput?: boolean; fallbackMainThread?: boolean },
): Promise<S6kDecodedPreset>;
export declare function terminateDefaultDecodePool(): void;
