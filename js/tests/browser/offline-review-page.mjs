/** Bundled into the page by `offline-review.mjs`: the real store, and a service beside it. */
import { openOffline } from '../../dist/offline/index.js';
import { createDistributedReplica } from '../../dist/replica/index.js';
import { Service, artifact } from '../fixtures/offline-world.mjs';

window.start = ({ user, session, online = true }, queries) => {
	const service = new Service();
	const replica = createDistributedReplica({
		transport: {
			async fetch(request) {
				if (!online) throw new TypeError('fetch failed');
				return service.answer(session, request.artifact.id.slice('query:'.length));
			}
		}
	});
	window.open_ = (name) => {
		window.offline = openOffline(replica, {
			user: name,
			models: ['notes', 'todos'],
			lifetimeMs: 3_600_000
		});
	};
	open_(user);
	const watches = queries.map((query) =>
		replica.watch(artifact(query, service.schema), {}, { live: false })
	);
	window.shown = () => JSON.stringify(watches.map((watch) => watch.get().data));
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
	const [copy] = await all('copy');
	const queries = await all('queries');
	database.close();
	return { user: copy?.user, queries: queries.length, text: JSON.stringify(queries) };
};
