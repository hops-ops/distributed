// @ts-nocheck
// Synth-6K v6.0 Zero-Dependency Off-Main-Thread Worker Decoder (src/s6k-worker-decode.js)
// - Runs `decodeS6k()` off the main thread in both Browsers (ESM Web Worker) and Node (worker_threads).
// - Zero external dependencies, zero static `node:*` imports (Vite / Rolldown / browser ESM bundle safe!).
// - Transfers decoded TypedArray ArrayBuffers zero-copy back to the main thread for bit-identical output.

import { decodeS6k } from './s6k-codec.js';

function collectTransferables(value, outSet = new Set()) {
  if (!value || typeof value !== 'object') return outSet;
  if (value instanceof ArrayBuffer) {
    outSet.add(value);
    return outSet;
  }
  if (ArrayBuffer.isView(value)) {
    if (value.buffer instanceof ArrayBuffer) outSet.add(value.buffer);
    return outSet;
  }
  if (Array.isArray(value)) {
    for (let i = 0; i < value.length; i++) collectTransferables(value[i], outSet);
    return outSet;
  }
  for (const k of Object.keys(value)) {
    collectTransferables(value[k], outSet);
  }
  return outSet;
}

function serializeError(err) {
  return {
    name: err?.name || 'Error',
    message: err?.message || String(err),
    code: err?.code ?? null,
  };
}

function deserializeError(info) {
  const err = new Error(info?.message || 'Synth-6K worker decode failed');
  err.name = info?.name || 'Error';
  if (info?.code !== null && info?.code !== undefined) err.code = info.code;
  return err;
}

function toDecodeBytes(input, transferInput) {
  if (input instanceof Uint8Array) {
    if (transferInput && input.byteOffset === 0 && input.byteLength === input.buffer.byteLength) {
      return { bytes: input, transfer: [input.buffer] };
    }
    const copy = new Uint8Array(input.byteLength);
    copy.set(input);
    return { bytes: copy, transfer: [copy.buffer] };
  }
  if (input instanceof ArrayBuffer) {
    if (transferInput) return { bytes: new Uint8Array(input), transfer: [input] };
    const copy = new Uint8Array(input.byteLength);
    copy.set(new Uint8Array(input));
    return { bytes: copy, transfer: [copy.buffer] };
  }
  if (ArrayBuffer.isView(input)) {
    const copy = new Uint8Array(input.byteLength);
    copy.set(new Uint8Array(input.buffer, input.byteOffset, input.byteLength));
    return { bytes: copy, transfer: [copy.buffer] };
  }
  throw new TypeError('decodeS6kAsync expects a Uint8Array, ArrayBuffer, or TypedArray view');
}

// -----------------------------------------------------------------------------
// Dual Worker Entry Point (Browser ESM WorkerGlobalScope OR Node worker_threads)
// -----------------------------------------------------------------------------
const _isBrowserWorker = (
  typeof self !== 'undefined'
  && typeof window === 'undefined'
  && typeof document === 'undefined'
  && typeof self.postMessage === 'function'
  && typeof WorkerGlobalScope !== 'undefined'
  && self instanceof WorkerGlobalScope
);

if (_isBrowserWorker) {
  self.onmessage = (ev) => {
    const { id, bytes } = ev.data || {};
    try {
      const decoded = decodeS6k(bytes);
      const transfers = [...collectTransferables(decoded)];
      self.postMessage({ id, ok: true, decoded }, transfers);
    } catch (err) {
      self.postMessage({ id, ok: false, error: serializeError(err) });
    }
  };
}

const _nodeProc = globalThis['process'];
const _isNodeRuntime = Boolean(_nodeProc && _nodeProc.versions && _nodeProc.versions.node);

if (_isNodeRuntime) {
  const _wtSpec = ['node', 'worker_threads'].join(':');
  import(_wtSpec).then((wt) => {
    if (!wt.isMainThread && wt.parentPort) {
      wt.parentPort.on('message', (msg) => {
        const { id, bytes } = msg || {};
        try {
          const decoded = decodeS6k(bytes);
          const transfers = [...collectTransferables(decoded)];
          wt.parentPort.postMessage({ id, ok: true, decoded }, transfers);
        } catch (err) {
          wt.parentPort.postMessage({ id, ok: false, error: serializeError(err) });
        }
      });
    }
  }).catch(() => {});
}

// -----------------------------------------------------------------------------
// Worker Pool Implementation (Browser Web Worker / Node worker_threads / Safe Fallback)
// -----------------------------------------------------------------------------
export class S6kDecodeWorkerPool {
  constructor({
    maxWorkers = null,
    workerUrl = null,
    fallbackMainThread = true,
  } = {}) {
    const hw = (typeof navigator !== 'undefined' && Number.isFinite(navigator.hardwareConcurrency))
      ? navigator.hardwareConcurrency
      : 4;
    this.maxWorkers = Math.max(1, Math.min(8, maxWorkers ?? Math.min(4, Math.max(1, hw - 1))));
    this.workerUrl = workerUrl;
    this.fallbackMainThread = Boolean(fallbackMainThread);
    this._workers = [];
    this._spawning = 0;
    this._queue = [];
    this._nextId = 1;
    this._terminated = false;
    this._mode = 'uninitialized';
    this._wtModP = null;
    this._decodedCount = 0;
  }

  async _spawnWorker() {
    const url = this.workerUrl ?? new URL('./s6k-worker-decode.js', import.meta.url);

    // 1. Browser Web Worker (standard ESM module worker)
    if (typeof Worker === 'function' && !_isNodeRuntime) {
      const w = new Worker(url, { type: 'module', name: `s6k-decode-${this._workers.length}` });
      this._mode = 'browser-worker';
      const slot = {
        kind: 'browser',
        raw: w,
        busy: false,
        current: null,
      };
      w.onmessage = (ev) => this._onWorkerMessage(slot, ev.data);
      w.onerror = (ev) => this._onWorkerFatal(slot, new Error(ev?.message || 'Web Worker error'));
      this._workers.push(slot);
      return slot;
    }

    // 2. Node worker_threads (dynamic non-static import -> 0 browser bundler impact!)
    if (_isNodeRuntime) {
      if (!this._wtModP) {
        const wtSpec = ['node', 'worker_threads'].join(':');
        this._wtModP = import(wtSpec);
      }
      const wt = await this._wtModP;
      const w = new wt.Worker(url);
      w.unref?.();
      this._mode = 'node-worker-threads';
      const slot = {
        kind: 'node',
        raw: w,
        busy: false,
        current: null,
      };
      w.on('message', (data) => this._onWorkerMessage(slot, data));
      w.on('error', (err) => this._onWorkerFatal(slot, err));
      w.on('exit', (code) => {
        if (code !== 0 && slot.current) {
          this._onWorkerFatal(slot, new Error(`Synth-6K decode worker exited with code ${code}`));
        }
      });
      this._workers.push(slot);
      return slot;
    }

    return null;
  }

  _onWorkerMessage(slot, data) {
    const job = slot.current;
    slot.current = null;
    slot.busy = false;
    if (job) {
      if (data?.ok) {
        this._decodedCount++;
        job.resolve(data.decoded);
      } else {
        job.reject(deserializeError(data?.error));
      }
    }
    this._pump();
  }

  _onWorkerFatal(slot, err) {
    const job = slot.current;
    slot.current = null;
    slot.busy = false;
    const idx = this._workers.indexOf(slot);
    if (idx >= 0) this._workers.splice(idx, 1);
    try { slot.raw.terminate?.(); } catch {}
    if (job) job.reject(err instanceof Error ? err : new Error(String(err)));
    this._pump();
  }

  _pump() {
    if (this._terminated || this._queue.length === 0) return;
    let idle = null;
    for (let i = 0; i < this._workers.length; i++) {
      if (!this._workers[i].busy) {
        idle = this._workers[i];
        break;
      }
    }
    if (idle) {
      const job = this._queue.shift();
      idle.busy = true;
      idle.current = job;
      try {
        idle.raw.postMessage({ id: job.id, bytes: job.bytes }, job.transfer);
      } catch (err) {
        idle.busy = false;
        idle.current = null;
        job.reject(err);
        this._pump();
      }
      return;
    }
    if (this._workers.length + this._spawning < this.maxWorkers) {
      const job = this._queue.shift();
      this._spawning++;
      this._spawnWorker().then((slot) => {
        this._spawning--;
        if (this._terminated) {
          try { slot?.raw?.terminate?.(); } catch {}
          job.reject(new Error('S6kDecodeWorkerPool was terminated'));
          return;
        }
        if (!slot) {
          if (this.fallbackMainThread) {
            this._mode = 'main-thread-fallback';
            try {
              const dec = decodeS6k(job.bytes);
              this._decodedCount++;
              job.resolve(dec);
            } catch (err) {
              job.reject(err);
            }
          } else {
            job.reject(new Error('Web Workers are unavailable in this environment'));
          }
          this._pump();
          return;
        }
        slot.busy = true;
        slot.current = job;
        try {
          slot.raw.postMessage({ id: job.id, bytes: job.bytes }, job.transfer);
        } catch (err) {
          slot.busy = false;
          slot.current = null;
          job.reject(err);
          this._pump();
        }
      }, (err) => {
        this._spawning--;
        if (this.fallbackMainThread && !this._terminated) {
          this._mode = 'main-thread-fallback';
          try {
            const dec = decodeS6k(job.bytes);
            this._decodedCount++;
            job.resolve(dec);
          } catch (decErr) {
            job.reject(decErr);
          }
          this._pump();
        } else {
          job.reject(err);
        }
      });
    }
  }

  decode(input, { transferInput = false } = {}) {
    if (this._terminated) {
      return Promise.reject(new Error('S6kDecodeWorkerPool has been terminated'));
    }
    let payload;
    try {
      payload = toDecodeBytes(input, transferInput);
    } catch (err) {
      return Promise.reject(err);
    }
    return new Promise((resolve, reject) => {
      this._queue.push({
        id: this._nextId++,
        bytes: payload.bytes,
        transfer: payload.transfer,
        resolve,
        reject,
      });
      this._pump();
    });
  }

  stats() {
    return {
      mode: this._mode,
      maxWorkers: this.maxWorkers,
      activeWorkers: this._workers.length,
      busyWorkers: this._workers.filter((w) => w.busy).length,
      queuedJobs: this._queue.length,
      decodedCount: this._decodedCount,
      terminated: this._terminated,
    };
  }

  terminate() {
    this._terminated = true;
    const err = new Error('S6kDecodeWorkerPool terminated');
    while (this._queue.length > 0) {
      this._queue.shift().reject(err);
    }
    for (const slot of this._workers) {
      if (slot.current) {
        slot.current.reject(err);
        slot.current = null;
      }
      try { slot.raw.terminate?.(); } catch {}
    }
    this._workers.length = 0;
  }

  dispose() {
    this.terminate();
  }
}

export function createDecodeWorkerPool(opts = {}) {
  return new S6kDecodeWorkerPool(opts);
}

let _defaultPool = null;

export function decodeS6kAsync(input, { pool = null, transferInput = false, fallbackMainThread = true } = {}) {
  if (pool) return pool.decode(input, { transferInput });
  if (!_defaultPool || _defaultPool._terminated) {
    _defaultPool = new S6kDecodeWorkerPool({ fallbackMainThread });
  }
  return _defaultPool.decode(input, { transferInput });
}

export function terminateDefaultDecodePool() {
  if (_defaultPool) {
    _defaultPool.terminate();
    _defaultPool = null;
  }
}
