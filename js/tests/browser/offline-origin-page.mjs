/** Bundled by `offline-origin.mjs`: the client generated for `tests/e2e-ui`, with a store. */
import { createDistributedClient } from '../../dist/client.js';
import { openOffline } from '../../dist/offline/index.js';
import { Operation_ChatMessages as ChatMessages, Operation_Todos as Todos, createCommands } from 'generated';

window.start = ({ user, token, renews = false, live = true }) => {
	window.token = token;
	window.seen = [];
	const client = createDistributedClient({
		url: '/graphql',
		session: {
			getAuth: () => ({ accessToken: window.token }),
			// Renewal takes until the test ends it, as a sign-in dialog does.
			...(renews ? { renew: () => new Promise((done) => (window.renewed = done)) } : {})
		},
		onAuthError: () => undefined,
		createCommands
	});
	Object.assign(window, {
		client,
		open_: (name) => {
			window.offline = openOffline(client.replica, {
				user: name,
				models: ['todos', 'chat_messages'],
				lifetimeMs: 3_600_000
			});
		}
	});
	if (user !== undefined) open_(user);
	const watches = {
		todos: client.replica.watch(Todos, {}, { live }),
		chat: client.replica.watch(ChatMessages, { limit: 25 }, { live })
	};
	window.shown = () => JSON.stringify(Object.values(watches).map((watch) => watch.get().data));
	window.state = () => ({
		...offline.get(),
		error: String(offline.get().error ?? ''),
		user: client.replica.scope?.user,
		stale: Object.values(watches).map((watch) => watch.get().stale)
	});
	window.refresh = () => Promise.allSettled(Object.values(watches).map((watch) => watch.refresh()));
	for (const watch of Object.values(watches)) watch.subscribe(() => seen.push(shown()));
};

/** All that this origin has in IndexedDB. */
window.disk = async () => {
	const settled = (request) =>
		new Promise((resolve, reject) => {
			request.onsuccess = () => resolve(request.result);
			request.onerror = () => reject(request.error);
		});
	const found = {};
	for (const { name } of await indexedDB.databases()) {
		const database = await settled(indexedDB.open(name));
		for (const store of database.objectStoreNames) {
			found[store] = await settled(database.transaction(store).objectStore(store).getAll());
		}
		database.close();
	}
	return found;
};
