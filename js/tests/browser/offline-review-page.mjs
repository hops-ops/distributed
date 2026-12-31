/** Bundled into every page by `chromium.mjs`: the real store, and a service beside it. */
import { GraphqlHttpError } from '../../dist/index.js';
import { openOffline } from '../../dist/offline/index.js';
import { createDistributedReplica, createReplicaGraphqlTransport } from '../../dist/replica/index.js';
import { Service, artifact } from '../fixtures/offline-world.mjs';

/**
 * Open a page for `user`. Whose session it is says `session` or, without it,
 * the browser (`localStorage.session`), as a cookie would. `shift`: how far the
 * clock of this page is ahead. `opening`: how long the disk takes to open the
 * database. `latency`: how long an answer is under way. Without `offline` the
 * page has no store, until it calls `open_`.
 */
window.start = ({ user, session, shift = 0, opening = 0, latency = 0, offline = true }, queries) => {
	const { now } = Date;
	Date.now = () => now() + shift;
	if (opening > 0) {
		const { open } = IDBFactory.prototype;
		IDBFactory.prototype.open = function (...args) {
			const request = open.apply(this, args);
			return new Proxy(request, {
				get: (_, name) => request[name],
				set(_, name, handler) {
					request[name] = name === 'onsuccess' ? () => setTimeout(handler, opening) : handler;
					return true;
				}
			});
		};
	}
	const service = new Service();
	const http = createReplicaGraphqlTransport({
		getUrl: () => `/alive?${latency}`,
		getAuth: () => ({})
	});
	const replica = createDistributedReplica({
		transport: {
			refuseRedirects: http.refuseRedirects,
			async fetch(request) {
				// The server has answered by now; it is the answer that is under way.
				const whose = session ?? localStorage.getItem('session');
				await http.query(request.document, {}, request.signal);
				if (whose === null) throw new GraphqlHttpError(401);
				return service.answer(whose, request.artifact.id.slice('query:'.length));
			}
		}
	});
	window.open_ = (name) => {
		const called = performance.now();
		window.offline = openOffline(replica, {
			user: name,
			models: ['notes', 'todos'],
			lifetimeMs: 3_600_000
		});
		window.offline.subscribe(({ status }) => {
			if (status === 'on') window.openedIn ??= performance.now() - called;
		});
	};
	if (offline) open_(user);
	const watches = queries.map((query) =>
		replica.watch(artifact(query, service.schema), {}, { live: false })
	);
	window.shown = () => JSON.stringify(watches.map((watch) => watch.get().data));
	window.errors = () => watches.flatMap((watch) => watch.get().errors.map(({ message }) => message));
	window.refresh = () => Promise.all(watches.map((watch) => watch.refresh()));
	/** All that was ever on the screen. */
	window.seen = new Set();
	for (const watch of watches) watch.subscribe(() => seen.add(shown()));
};

window.disk = async () => {
	const settled = (request) =>
		new Promise((resolve, reject) => {
			request.onsuccess = () => resolve(request.result);
			request.onerror = () => reject(request.error);
		});
	const { name } = (await indexedDB.databases())[0];
	const database = await settled(indexedDB.open(name));
	const all = (store) => settled(database.transaction(store).objectStore(store).getAll());
	const [head] = await all('copy');
	const queries = await all('queries');
	database.close();
	return { user: head?.owner?.user, queries: queries.length, text: JSON.stringify(queries) };
};
