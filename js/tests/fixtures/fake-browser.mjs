/**
 * One browser profile and its tabs: IndexedDB, Web Locks, BroadcastChannel,
 * page events, timers and the wall clock, as far as offline use needs them.
 *
 * What is modelled is what goes wrong in a real browser: a transaction ends as
 * soon as no request of it is pending, all of it is undone when it aborts, a
 * newer version waits for older connections, a lock dies with its tab, and a
 * killed tab takes its unfinished work with it.
 */
import { FakeScheduler } from './game-harness.mjs';

const macrotask = () => new Promise((resolve) => setImmediate(resolve));
const failure = (name, message = name) => new DOMException(message, name);

export class FakeProfile {
	/** Wall clock and every timer of every tab. */
	clock = new FakeScheduler();
	/**
	 * What fails, and with which error: opening the database (`open`), a
	 * transaction that adds something (`put`; a full disk still deletes), or the
	 * locks (`locks`).
	 */
	fail = {};
	databases = new Map();
	channels = new Set();
	locks = new Map();
	busy = 0;

	constructor(start = Date.UTC(2026, 0, 1)) {
		this.clock.time = start;
	}

	tab(missing = []) {
		return new FakeTab(this, missing);
	}

	/** Let every pending request, message and promise finish; no time passes. */
	async settle() {
		for (let quiet = 0; quiet < 4; quiet += 1) {
			await macrotask();
			if (this.busy > 0) quiet = -1;
		}
	}

	/** Let time pass, with everything due in it. */
	async advance(ms) {
		await this.settle();
		await this.clock.advance(ms);
		await this.settle();
	}

	/** Raw contents of one object store, without any of the module's checks. */
	raw(name, store) {
		return [...(this.databases.get(name)?.stores.get(store)?.rows.values() ?? [])];
	}

	/** Everything on disk as text, to search for what must not be there. */
	rawText() {
		return JSON.stringify(
			[...this.databases].map(([name, { stores }]) => [
				name,
				[...stores].map(([store, { rows }]) => [store, [...rows]])
			])
		);
	}

	async work(run) {
		this.busy += 1;
		try {
			return await run();
		} finally {
			this.busy -= 1;
		}
	}
}

/** One tab. Its members are the globals the offline store reads. */
export class FakeTab {
	#profile;
	#timers = new Set();
	#listeners = new Map();
	connections = new Set();
	alive = true;
	/** Which messages arrive in time; a page the browser froze hears none. */
	hears = () => true;

	constructor(profile, missing) {
		this.#profile = profile;
		const tab = this;
		this.Date = { now: () => profile.clock.now() };
		this.IDBKeyRange = {
			upperBound: (upper, open = false) => ({ holds: (key) => (open ? key < upper : key <= upper) }),
			lowerBound: (lower, open = false) => ({ holds: (key) => (open ? key > lower : key >= lower) })
		};
		this.indexedDB = { open: (name, version) => openDatabase(profile, tab, name, version) };
		this.navigator = {
			locks: { request: (name, options, callback) => requestLock(profile, tab, name, options, callback) }
		};
		this.BroadcastChannel = class {
			onmessage = null;
			#closed = false;
			constructor(name) {
				this.name = name;
				this.tab = tab;
				profile.channels.add(this);
			}
			postMessage(message) {
				if (this.#closed) throw failure('InvalidStateError');
				const data = structuredClone(message);
				const receivers = [...profile.channels].filter(
					(channel) => channel !== this && channel.name === this.name
				);
				void profile.work(async () => {
					await macrotask();
					for (const channel of receivers) {
						if (channel.tab.alive && channel.tab.hears(data) && profile.channels.has(channel)) {
							channel.onmessage?.({ data: structuredClone(data) });
						}
					}
				});
			}
			close() {
				this.#closed = true;
				profile.channels.delete(this);
			}
		};
		for (const name of missing) {
			if (name === 'locks') this.navigator = {};
			else this[name] = undefined;
		}
	}

	setTimeout = (callback, ms) => {
		if (ms > 2 ** 31 - 1) throw new Error('a browser fires a timer this long at once');
		const id = this.#profile.clock.setTimeout(() => {
			this.#timers.delete(id);
			callback();
		}, ms);
		this.#timers.add(id);
		return id;
	};

	clearTimeout = (id) => {
		this.#timers.delete(id);
		this.#profile.clock.clearTimeout(id);
	};

	addEventListener = (type, listener) => {
		if (!this.#listeners.has(type)) this.#listeners.set(type, new Set());
		this.#listeners.get(type).add(listener);
	};

	removeEventListener = (type, listener) => {
		this.#listeners.get(type)?.delete(listener);
	};

	dispatch(type) {
		for (const listener of [...(this.#listeners.get(type) ?? [])]) listener({ type });
	}

	listenerCount() {
		return [...this.#listeners.values()].reduce((count, set) => count + set.size, 0);
	}

	/** The tab is gone at once: nothing of it runs any more. */
	kill() {
		this.alive = false;
		for (const id of this.#timers) this.#profile.clock.clearTimeout(id);
		this.#timers.clear();
		this.#listeners.clear();
		for (const connection of [...this.connections]) connection.die();
		for (const channel of [...this.#profile.channels]) {
			if (channel.tab === this) this.#profile.channels.delete(channel);
		}
		for (const queue of this.#profile.locks.values()) {
			for (const entry of [...queue]) if (entry.tab === this) entry.drop();
		}
	}
}

/* Web Locks: exclusive, first come first served. */

function requestLock(profile, tab, name, { signal } = {}, callback) {
	if (profile.fail.locks !== undefined) return Promise.reject(profile.fail.locks);
	if (signal?.aborted) return Promise.reject(signal.reason);
	if (!profile.locks.has(name)) profile.locks.set(name, []);
	const queue = profile.locks.get(name);
	return new Promise((resolve, reject) => {
		const entry = { tab, granted: false };
		const next = () => {
			const first = queue[0];
			if (first === undefined || first.granted) return;
			first.granted = true;
			void profile.work(macrotask).then(() => queue.includes(first) && first.grant());
		};
		entry.drop = () => {
			const at = queue.indexOf(entry);
			if (at === -1) return;
			queue.splice(at, 1);
			next();
		};
		entry.grant = () => {
			Promise.resolve(callback({ name, mode: 'exclusive' }))
				.then(resolve, reject)
				.finally(entry.drop);
		};
		signal?.addEventListener('abort', () => {
			if (entry.granted) return;
			entry.drop();
			reject(signal.reason);
		});
		queue.push(entry);
		next();
	});
}

/* IndexedDB. */

function openDatabase(profile, tab, name, version) {
	const request = newRequest();
	if (!profile.databases.has(name)) {
		profile.databases.set(name, {
			version: 0,
			stores: new Map(),
			connections: new Set(),
			opened: Promise.resolve(),
			tail: Promise.resolve()
		});
	}
	const database = profile.databases.get(name);
	const open = async () => {
		await macrotask();
		if (profile.fail.open !== undefined) return failRequest(request, profile.fail.open);
		if (version < database.version) return failRequest(request, failure('VersionError'));
		if (version > database.version) {
			for (const connection of [...database.connections]) connection.onversionchange?.({});
			await macrotask();
			if (database.connections.size > 0) {
				request.onblocked?.({});
				// Waits as long as it takes, which must not keep `settle` waiting.
				profile.busy -= 1;
				await new Promise((unblock) => (database.unblock = unblock));
				profile.busy += 1;
			}
			if (!tab.alive) return;
			const upgrade = new FakeConnection(profile, tab, database);
			request.result = upgrade;
			const versions = { version: database.version, stores: new Map(database.stores) };
			database.version = version;
			try {
				request.onupgradeneeded?.({ oldVersion: versions.version, newVersion: version });
			} catch (error) {
				Object.assign(database, versions);
				upgrade.die();
				return failRequest(request, error);
			}
			await macrotask();
			return request.onsuccess?.({});
		}
		if (!tab.alive) return;
		request.result = new FakeConnection(profile, tab, database);
		request.onsuccess?.({});
	};
	// One request after the other, so that two tabs cannot both upgrade.
	database.opened = database.opened.then(() => profile.work(open));
	return request;
}

class FakeConnection {
	onversionchange = null;
	onclose = null;
	#profile;
	#tab;
	#database;
	#closed = false;
	#open = 0;
	dead = false;

	constructor(profile, tab, database) {
		this.#profile = profile;
		this.#tab = tab;
		this.#database = database;
		database.connections.add(this);
		tab.connections.add(this);
	}

	get objectStoreNames() {
		return [...this.#database.stores.keys()];
	}

	createObjectStore(name, { keyPath } = {}) {
		if (this.#database.stores.has(name)) throw failure('ConstraintError');
		const store = { keyPath, indexes: new Map(), rows: new Map() };
		this.#database.stores.set(name, store);
		return { createIndex: (index, path) => store.indexes.set(index, path) };
	}

	deleteObjectStore(name) {
		if (!this.#database.stores.delete(name)) throw failure('NotFoundError');
	}

	/** Ends once the transactions that began before are done, as in a browser. */
	close() {
		this.#closed = true;
		this.#leave();
	}

	die() {
		this.dead = true;
		this.#closed = true;
		this.#open = 0;
		this.#leave();
	}

	#leave() {
		if (!this.#closed || this.#open > 0) return;
		this.#database.connections.delete(this);
		this.#tab.connections.delete(this);
		if (this.#database.connections.size === 0) this.#database.unblock?.();
	}

	transaction(names, mode) {
		if (this.#closed) throw failure('InvalidStateError', 'the connection is closing');
		for (const name of names) {
			if (!this.#database.stores.has(name)) throw failure('NotFoundError');
		}
		const transaction = new FakeTransaction(this.#profile, this, this.#database, names, mode);
		this.#open += 1;
		// One at a time is an order a browser may choose too.
		this.#database.tail = this.#database.tail.then(() =>
			this.#profile.work(async () => {
				await transaction.run();
				this.#open = Math.max(0, this.#open - 1);
				this.#leave();
			})
		);
		return transaction;
	}
}

class FakeTransaction {
	error = null;
	oncomplete = null;
	onabort = null;
	#profile;
	#connection;
	#database;
	#names;
	#mode;
	#requests = [];
	#active = true;
	#aborted = false;
	#added = false;

	constructor(profile, connection, database, names, mode) {
		this.#profile = profile;
		this.#connection = connection;
		this.#database = database;
		this.#names = names;
		this.#mode = mode;
		void macrotask().then(() => (this.#active = false));
	}

	abort() {
		if (this.#aborted || this.#requests === undefined) throw failure('InvalidStateError');
		this.#aborted = true;
	}

	async run() {
		// Requests made in the task that created the transaction come first.
		await macrotask();
		const before = new Map(
			this.#names.map((name) => [name, new Map(this.#database.stores.get(name).rows)])
		);
		while (!this.#aborted && !this.#connection.dead && this.#requests.length > 0) {
			const { request, work } = this.#requests.shift();
			this.#active = true;
			try {
				request.result = work();
				request.onsuccess?.({});
			} catch (error) {
				this.error = request.error = error;
				request.onerror?.({});
				this.#aborted = true;
			}
			await macrotask();
			this.#active = false;
		}
		this.#requests = undefined;
		if (!this.#aborted && this.#added && this.#profile.fail.put !== undefined) {
			this.error = this.#profile.fail.put;
			this.#aborted = true;
		}
		if (this.#aborted || this.#connection.dead) {
			for (const [name, rows] of before) this.#database.stores.get(name).rows = rows;
			if (!this.#connection.dead) this.onabort?.({});
		} else {
			this.oncomplete?.({});
		}
		await macrotask();
	}

	objectStore(name) {
		if (!this.#names.includes(name)) throw failure('NotFoundError');
		const store = this.#database.stores.get(name);
		const ask = (work, writes = false) => {
			if (!this.#active || this.#requests === undefined) throw failure('TransactionInactiveError');
			if (writes && this.#mode !== 'readwrite') throw failure('ReadOnlyError');
			const request = newRequest();
			this.#requests.push({ request, work });
			return request;
		};
		return {
			get: (key) => ask(() => structuredClone(store.rows.get(key))),
			put: (value, key) => {
				const copy = structuredClone(value);
				this.#added = true;
				return ask(() => {
					const at = store.keyPath === undefined ? key : copy[store.keyPath];
					if (at === undefined) throw failure('DataError');
					store.rows.set(at, copy);
					return at;
				}, true);
			},
			delete: (key) => ask(() => void store.rows.delete(key), true),
			clear: () => ask(() => store.rows.clear(), true),
			index: (index) => {
				const path = store.indexes.get(index);
				if (path === undefined) throw failure('NotFoundError');
				return {
					getAllKeys: (range) =>
						ask(() =>
							[...store.rows]
								.filter(([, row]) => typeof row[path] === 'number' && range.holds(row[path]))
								.sort(([, left], [, right]) => left[path] - right[path])
								.map(([key]) => key)
						)
				};
			}
		};
	}
}

function newRequest() {
	return { result: undefined, error: null, onsuccess: null, onerror: null, onblocked: null, onupgradeneeded: null };
}

function failRequest(request, error) {
	request.error = error;
	request.onerror?.({});
}
