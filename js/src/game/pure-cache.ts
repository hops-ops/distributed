/** Optional bounded persistent storage for deterministic pure-function results. */
export interface PureCacheRecord {
	key: string;
	bytes: ArrayBuffer;
	checksum: string;
}

export interface PureCacheStore {
	read(slot: number): Promise<unknown>;
	write(slot: number, value: PureCacheRecord): Promise<void>;
	close(): void;
}

export interface PureCacheStats {
	hits: number;
	misses: number;
	corrupt: number;
	fallbacks: number;
	bypasses: number;
	writes: number;
	writeFailures: number;
}

export interface PersistentPureCacheOptions<Result> {
	/** Revision of the actual generator and output format. Undefined bypasses storage. */
	identity: () => string | undefined;
	open: () => Promise<PureCacheStore>;
	slots: number;
	/** Maximum payload bytes per slot. */
	maxBytes: number;
	/** Only return bytes for valid, losslessly representable values. */
	encode: (value: Result) => ArrayBuffer | undefined;
	/** Validate the game's output format before returning a cached value. */
	decode: (bytes: ArrayBuffer) => Result | undefined;
	timeout?: number;
	report?: (stats: PureCacheStats) => void;
}

const DEFAULT_TIMEOUT = 60;
// Bound the metadata as well as the payload in each slot.
const MAX_KEY_LENGTH = 4096;

function bounded<T>(work: Promise<T>, ms: number): Promise<T> {
	return new Promise((resolve, reject) => {
		const timer = setTimeout(() => reject(Error('Pure cache timed out')), ms);
		work.then(value => { clearTimeout(timer); resolve(value); }, error => { clearTimeout(timer); reject(error); });
	});
}

export async function contentHash(bytes: ArrayBuffer): Promise<string> {
	const digest = await crypto.subtle.digest('SHA-256', bytes);
	return Array.from(new Uint8Array(digest), value => value.toString(16).padStart(2, '0')).join('');
}

/** The caller supplies a canonical, exact encoding of all generator inputs. */
export function pureCacheKey(generator: string | undefined, input: string): string | undefined {
	if (!generator) return;
	const key = JSON.stringify([generator, input]);
	return key.length <= MAX_KEY_LENGTH ? key : undefined;
}

export function pureCacheSlot(key: string, slots: number): number {
	let hash = 2166136261;
	for (let i = 0; i < key.length; i++) hash = Math.imul(hash ^ key.charCodeAt(i), 16777619);
	return (hash >>> 0) % slots;
}

async function checksum(key: string, bytes: ArrayBuffer): Promise<string> {
	const prefix = new TextEncoder().encode(key);
	const combined = new Uint8Array(prefix.length + 1 + bytes.byteLength);
	combined.set(prefix);
	combined.set(new Uint8Array(bytes), prefix.length + 1);
	return contentHash(combined.buffer);
}

/** Each slot read or replacement is atomic, including across workers sharing the database. */
export function openPureCacheStore(factory: IDBFactory,
	{ database, store, timeout = DEFAULT_TIMEOUT }: { database: string; store: string; timeout?: number }): Promise<PureCacheStore> {
	return new Promise((resolve, reject) => {
		const request = factory.open(database, 1);
		let failed = false;
		const fail = () => { failed = true; reject(Error('Pure cache database unavailable')); };
		request.onupgradeneeded = () => request.result.createObjectStore(store);
		request.onerror = request.onblocked = fail;
		request.onsuccess = () => {
			const db = request.result;
			if (failed) { db.close(); return; }
			db.onversionchange = () => db.close();
			const operation = <T>(mode: IDBTransactionMode, action: (objectStore: IDBObjectStore) => IDBRequest<T>): Promise<T> => {
				return new Promise((done, error) => {
					const tx = db.transaction(store, mode);
					const result = action(tx.objectStore(store));
					const timer = setTimeout(() => {
						try { tx.abort(); } catch { /* Transaction already ended. */ }
						error(Error('Pure cache transaction timed out'));
					}, timeout);
					tx.oncomplete = () => { clearTimeout(timer); done(result.result); };
					tx.onerror = tx.onabort = () => { clearTimeout(timer); error(tx.error ?? Error('Pure cache transaction failed')); };
				});
			};
			resolve({
				read: slot => operation('readonly', objectStore => objectStore.get(slot)),
				write: async (slot, value) => { await operation('readwrite', objectStore => objectStore.put(value, slot)); },
				close: () => db.close()
			});
		};
	});
}

/** A direct-mapped cache. Collisions are misses, not aliases for a different input. */
export class PersistentPureCache<Result> {
	readonly stats: PureCacheStats = { hits: 0, misses: 0, corrupt: 0, fallbacks: 0, bypasses: 0, writes: 0, writeFailures: 0 };
	readonly #options: PersistentPureCacheOptions<Result>;
	readonly #timeout: number;
	#store?: PureCacheStore;
	#opening?: Promise<PureCacheStore>;
	#disabled = false;
	#writing = false;

	constructor(options: PersistentPureCacheOptions<Result>) {
		this.#options = options;
		this.#timeout = options.timeout ?? DEFAULT_TIMEOUT;
		if (!Number.isSafeInteger(options.slots) || options.slots < 1 || !Number.isSafeInteger(options.maxBytes) || options.maxBytes < 1 ||
			!Number.isFinite(this.#timeout) || this.#timeout < 0) throw new RangeError('Invalid pure cache limit');
	}

	dispose(): void {
		this.#disabled = true;
		try { this.#store?.close(); } catch { /* Storage already closed. */ }
		this.#store = undefined;
	}

	#getStore(): Promise<PureCacheStore> {
		if (this.#store) return Promise.resolve(this.#store);
		// Share a single open across concurrent callers. Close even an open that
		// succeeds after the cache was disabled or the deadline expired.
		return this.#opening ??= Promise.resolve().then(() => this.#options.open()).then(store => {
			if (this.#disabled) {
				store.close();
				throw Error('Pure cache disabled');
			}
			return this.#store = store;
		});
	}

	async #decode(record: Partial<PureCacheRecord>, key: string): Promise<Result | undefined> {
		if (!(record.bytes instanceof ArrayBuffer) || record.bytes.byteLength > this.#options.maxBytes ||
			typeof record.checksum !== 'string' || await checksum(key, record.bytes) !== record.checksum) return;
		try { return this.#options.decode(record.bytes); } catch { /* Invalid game payload. */ }
	}

	async #lookup(key: string, slot: number): Promise<Result | undefined> {
		const store = await this.#getStore();
		const record = await store.read(slot);
		if (this.#disabled) return;
		if (record && typeof record === 'object' && (record as Partial<PureCacheRecord>).key === key) {
			const result = await this.#decode(record as Partial<PureCacheRecord>, key);
			if (this.#disabled) return;
			if (result !== undefined) { this.stats.hits++; return result; }
			this.stats.corrupt++;
		}
		this.stats.misses++;
	}

	/** Storage never changes the generator's failure or success semantics. */
	async get(input: string | undefined, cacheable: boolean, generate: () => Result | Promise<Result>): Promise<Result> {
		if (!cacheable) { this.stats.bypasses++; return generate(); }
		let key: string | undefined;
		try { if (input !== undefined) key = pureCacheKey(this.#options.identity(), input); } catch { /* No usable identity. */ }
		if (key === undefined || this.#disabled) { this.stats.fallbacks++; return generate(); }
		const slot = pureCacheSlot(key, this.#options.slots);
		try {
			const result = await bounded(this.#lookup(key, slot), this.#timeout);
			if (result !== undefined && !this.#disabled) return result;
		} catch {
			this.dispose();
		}
		if (this.#disabled) { this.stats.fallbacks++; return generate(); }
		const result = await generate();
		// Keep at most one background write in flight, independent of replies.
		if (!this.#writing && !this.#disabled) this.#write(key, slot, result);
		return result;
	}

	#write(key: string, slot: number, result: Result): void {
		this.#writing = true;
		void (async () => {
			try {
				const bytes = this.#options.encode(result);
				if (!(bytes instanceof ArrayBuffer) || bytes.byteLength > this.#options.maxBytes) return;
				const payload = bytes.slice(0);
				await bounded((async () => {
					const hash = await checksum(key, payload);
					if (this.#disabled) return;
					await this.#store!.write(slot, { key, bytes: payload, checksum: hash });
					if (!this.#disabled) this.stats.writes++;
				})(), this.#timeout);
			} catch {
				this.stats.writeFailures++;
				this.dispose();
			} finally {
				this.#writing = false;
				try { this.#options.report?.({ ...this.stats }); } catch { /* Optional telemetry. */ }
			}
		})();
	}
}
