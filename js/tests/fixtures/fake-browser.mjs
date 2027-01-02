/**
 * One browser profile and its tabs: IndexedDB, BroadcastChannel, Web Locks, page
 * events, timers and the wall clock, as far as offline use needs them.
 *
 * What is modelled is what goes wrong in a real browser: a transaction ends as
 * soon as no request of it is pending, all of it is undone when it aborts, a
 * newer version waits for older connections, and a killed tab takes its
 * unfinished work with it. The disk works off requests to open in their order,
 * and lets a transaction that writes begin when all before it have ended; but
 * each tab hears of what happened to it, and of what others say, in its own
 * time ({@link FakeProfile.latency}).
 */
import { FakeScheduler } from './game-harness.mjs';

const turns = [];
const turn = () => {
	turns.shift()();
	// After all that this one has set going.
	if (turns.length > 0) queueMicrotask(() => process.nextTick(turn));
};
/**
 * A turn of the browser's event loop: whatever is due in promises runs before
 * it. The loop of Node is left out, for a busy machine is slow to come back to it.
 */
export const macrotask = () =>
	new Promise((resolve) => {
		if (turns.push(resolve) === 1) process.nextTick(turn);
	});

/** `Promise.withResolvers`, which Node has since version 22. */
export const deferred = () => {
	const made = {};
	made.promise = new Promise((resolve, reject) => Object.assign(made, { resolve, reject }));
	return made;
};

/** More requests than any page of a walk has sent, over days without a network. */
export const DAYS = 10_000;
let runaway;
/**
 * `fetch`, for a page that may send the same again without end. As no timer of
 * Node runs meanwhile, not even that of the test, the test fails here instead.
 * No page of this file is answered any more, and soon the file ends, for a test
 * may wait for such an answer. `enough`: more than the page has any reason to send.
 */
export function bounded(fetch, enough = 1_000) {
	let sent = 0;
	return async (...request) => {
		if (runaway === undefined && (sent += 1) > enough) {
			runaway = new Error(`a page sent ${enough} requests`);
			void Promise.reject(runaway);
			setTimeout(() => process.exit(1), 1_000);
		}
		if (runaway !== undefined) throw runaway;
		return fetch(...request);
	};
}
const failure = (name, message = name) => new DOMException(message, name);

export class FakeProfile {
	/** Every timer of every tab. Disks and messages take no time. */
	clock = new FakeScheduler(() => this.settle());
	/**
	 * How far the wall clock is ahead of the timers: they stand still while the
	 * device sleeps, and whoever sets the clock does not move them.
	 */
	shifted = 0;
	/**
	 * What fails, and with which error: opening the database (`open`), a
	 * transaction that adds something (`put`), or one that does so before it has
	 * deleted anything (`full`).
	 */
	fail = {};
	/** The next transaction that adds something fails, and those after it do not. */
	failsOnce(error) {
		const next = () => {
			delete this.fail.put;
			return error;
		};
		Object.defineProperty(this.fail, 'put', { configurable: true, get: next });
	}
	/** How many turns of the event loop a tab waits for the next thing it hears. */
	latency = () => 1;
	databases = new Map();
	channels = new Set();
	/** Who holds each lock, and behind them who waits for it. */
	locks = new Map();
	/** What each transaction asked for, in order. */
	durabilities = [];
	/** Runs after a transaction of a tab has changed the disk, before anybody hears of it. */
	committed = () => undefined;
	/** What a transaction that writes waits for, before the disk has any of it. */
	writes = () => undefined;
	busy = 0;
	/** Nothing that is begun from now on is answered. */
	stopped = false;

	constructor(start = Date.UTC(2026, 0, 1)) {
		this.clock.time = start;
	}

	/** The wall clock. */
	now() {
		return this.clock.now() + this.shifted;
	}

	tab(missing = []) {
		return new FakeTab(this, missing);
	}

	/**
	 * Let every pending request, message and promise finish; no time passes. What goes on
	 * without a pause would never finish: then it is stopped, and the test fails.
	 */
	async settle() {
		for (let quiet = 0, turns = 0; quiet < 4; quiet += 1, turns += 1) {
			await macrotask();
			if (this.busy > 0) quiet = -1;
			// The longest that is sound has less than 10,000.
			if ((this.stopped ||= turns > 100_000)) throw new Error('it goes on without a pause');
		}
	}

	/** Let time pass, with everything due in it. */
	advance(ms) {
		return this.clock.advance(ms);
	}

	/** Raw contents of one object store, without any of the module's checks. */
	raw(name, store) {
		return [...(this.databases.get(name)?.stores.get(store)?.rows.values() ?? [])];
	}

	/** The person clears the site's data while its pages are open. */
	clearSiteData() {
		for (const { connections } of this.databases.values()) {
			for (const connection of [...connections]) {
				connection.die();
				connection.onclose?.({});
			}
		}
		this.databases.clear();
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

	/** Tell a tab something, after all that is on its way to it on the same line. */
	tell(line, tab, run) {
		line.last = line.last.then(() =>
			this.work(async () => {
				for (let turns = this.latency(); turns > 0; turns -= 1) await macrotask();
				if (tab.alive) run();
			})
		);
		return line.last;
	}

	/** A tab asks for a lock, or has done with it: the first in line has it. */
	line(name, change) {
		const before = this.locks.get(name) ?? [];
		const after = change(before);
		this.locks.set(name, after);
		if (after[0] !== before[0]) after[0]?.grant();
	}

	async work(run) {
		if (this.stopped) return new Promise(() => undefined);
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
	/** What the disk tells this tab. */
	line = { last: Promise.resolve() };
	alive = true;
	/** Which messages arrive; a page the browser froze hears none. */
	hears = () => true;
	/** Whether it hears that a transaction has ended; a disk may hang, and nobody says so. */
	told = () => true;
	/** How far the clock is ahead of the profile's, as this tab reads it. */
	shifted = 0;

	constructor(profile, missing) {
		this.#profile = profile;
		const tab = this;
		this.Date = { now: () => profile.now() + this.shifted };
		this.IDBKeyRange = {
			upperBound: (upper) => ({ holds: (key) => key <= upper }),
			lowerBound: (lower) => ({ holds: (key) => key >= lower })
		};
		this.indexedDB = {
			open: (name, version) => openDatabase(profile, tab, name, version),
			deleteDatabase: (name) => openDatabase(profile, tab, name, 'none')
		};
		this.BroadcastChannel = class {
			onmessage = null;
			line = { last: Promise.resolve() };
			#closed = false;
			constructor(name) {
				this.name = name;
				this.tab = tab;
				profile.channels.add(this);
			}
			postMessage(message) {
				if (this.#closed) throw failure('InvalidStateError');
				// What is left of a page that is gone says nothing.
				if (!tab.alive) return;
				const data = structuredClone(message);
				const receivers = [...profile.channels].filter(
					(channel) => channel !== this && channel.name === this.name
				);
				for (const channel of receivers) {
					profile.tell(channel.line, channel.tab, () => {
						if (channel.tab.hears(data) && profile.channels.has(channel)) {
							channel.onmessage?.({ data: structuredClone(data) });
						}
					});
				}
			}
			close() {
				this.#closed = true;
				profile.channels.delete(this);
			}
		};
		this.navigator = {
			locks: {
				request: (name, run) => {
					const { promise, resolve, reject } = deferred();
					// What is left of a page that is gone asks for nothing.
					if (!tab.alive) return promise;
					const lock = {
						tab,
						grant: () =>
							void macrotask()
								.then(run)
								.finally(() => profile.line(name, (all) => all.filter((one) => one !== lock)))
								// Who asked hears of it in a turn of its own.
								.finally(macrotask)
								.then(resolve, reject)
					};
					profile.line(name, (all) => [...all, lock]);
					return promise;
				}
			}
		};
		for (const name of missing) this[name] = undefined;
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

	timerCount() {
		return this.#timers.size;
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
		for (const name of [...this.#profile.locks.keys()]) {
			this.#profile.line(name, (all) => all.filter(({ tab }) => tab !== this));
		}
	}
}

/* IndexedDB. */

/** With `none` for a version it is deleted instead. */
function openDatabase(profile, tab, name, asked) {
	const request = newRequest();
	if (!profile.databases.has(name)) {
		profile.databases.set(name, {
			version: 0,
			stores: new Map(),
			connections: new Set(),
			opened: Promise.resolve(),
			/** The end of the last transaction that writes, and of those that read since. */
			written: Promise.resolve(),
			read: []
		});
	}
	const database = profile.databases.get(name);
	const open = async () => {
		await macrotask();
		if (profile.fail.open !== undefined) return failRequest(request, profile.fail.open);
		const version = asked === 'none' ? undefined : (asked ?? Math.max(database.version, 1));
		if (version < database.version) return failRequest(request, failure('VersionError'));
		if (version === undefined || version > database.version) {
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
			if (version === undefined) {
				Object.assign(database, { version: 0, stores: new Map() });
				return profile.tell(tab.line, tab, () => request.onsuccess?.({}));
			}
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
			return profile.tell(tab.line, tab, () => request.onsuccess?.({}));
		}
		if (!tab.alive) return;
		request.result = new FakeConnection(profile, tab, database);
		// The next in line does not wait until this tab has heard.
		profile.tell(tab.line, tab, () => request.onsuccess?.({}));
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

	createObjectStore(name, { keyPath, autoIncrement = false } = {}) {
		if (this.#database.stores.has(name)) throw failure('ConstraintError');
		const last = autoIncrement ? 0 : undefined;
		const store = { keyPath, last, indexes: new Map(), rows: new Map(), gets: [], puts: [] };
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

	transaction(names, mode, { durability } = {}) {
		if (this.#closed) throw failure('InvalidStateError', 'the connection is closing');
		for (const name of names) {
			if (!this.#database.stores.has(name)) throw failure('NotFoundError');
		}
		const transaction = new FakeTransaction(
			this.#profile, this.#tab, this, this.#database, names, mode
		);
		this.#open += 1;
		this.#profile.durabilities.push(durability);
		const database = this.#database;
		const before = mode === 'readwrite' ? [database.written, ...database.read] : [database.written];
		const ended = Promise.all(before).then(() =>
			this.#profile.work(async () => {
				await transaction.run();
				this.#open = Math.max(0, this.#open - 1);
				this.#leave();
			})
		);
		if (mode === 'readwrite') Object.assign(database, { written: ended, read: [] });
		else database.read.push(ended);
		return transaction;
	}
}

class FakeTransaction {
	error = null;
	oncomplete = null;
	onabort = null;
	#profile;
	#tab;
	#connection;
	#database;
	#names;
	#mode;
	#requests = [];
	#active = true;
	#aborted = false;
	#added = false;
	#freed = false;

	constructor(profile, tab, connection, database, names, mode) {
		this.#profile = profile;
		this.#tab = tab;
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
			try {
				request.result = work();
			} catch (error) {
				this.error = request.error = error;
				this.#aborted = true;
			}
			await this.#tell(() => {
				this.#active = true;
				if (request.error === null) request.onsuccess?.({});
				else request.onerror?.({});
			});
			await macrotask();
			this.#active = false;
		}
		const stuck = this.#mode === 'readwrite' ? this.#profile.writes() : undefined;
		if (stuck !== undefined) {
			this.#profile.busy -= 1;
			await stuck;
			this.#profile.busy += 1;
		}
		this.#requests = undefined;
		const failure = this.#added && !this.#aborted ? this.#profile.fail.put : undefined;
		if (failure !== undefined) {
			this.error = failure;
			this.#aborted = true;
		}
		if (this.#aborted || this.#connection.dead) {
			for (const [name, rows] of before) this.#database.stores.get(name).rows = rows;
		} else if (this.#mode === 'readwrite') {
			this.#profile.committed(this.#tab);
		}
		// The next transaction does not wait until this tab has heard.
		if (!this.#tab.told()) return;
		void this.#tell(() => (this.#aborted ? this.onabort : this.oncomplete)?.({}));
	}

	#tell(run) {
		return this.#profile.tell(this.#tab.line, this.#tab, () => {
			if (!this.#connection.dead) run();
		});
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
			get: (key) =>
				ask(() => {
					store.gets.push(key);
					return structuredClone(store.rows.get(key));
				}),
			put: (value, key) => {
				const copy = structuredClone(value);
				this.#added = true;
				return ask(() => {
					if (store.last !== undefined) copy[store.keyPath] ??= store.last + 1;
					const at = store.keyPath === undefined ? key : copy[store.keyPath];
					if (at === undefined) throw failure('DataError');
					if (this.#profile.fail.full !== undefined && !this.#freed) throw this.#profile.fail.full;
					if (store.last !== undefined) store.last = Math.max(store.last, at);
					store.puts.push(at);
					store.rows.set(at, copy);
					return at;
				}, true);
			},
			getAll: () =>
				ask(() =>
					[...store.rows]
						.sort(([left], [right]) => (left < right ? -1 : 1))
						.map(([, row]) => structuredClone(row))
				),
			delete: (key) => ask(() => void store.rows.delete(key), true),
			clear: () =>
				ask(() => {
					this.#freed ||= store.rows.size > 0;
					store.rows.clear();
				}, true),
			index: (index) => {
				const path = store.indexes.get(index);
				if (path === undefined) throw failure('NotFoundError');
				return {
					getAllKeys: (range = { holds: () => true }) =>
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
