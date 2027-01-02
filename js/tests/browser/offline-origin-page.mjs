/** Bundled by `origin.mjs`: the client generated for `tests/e2e-ui`, with a store. */
import { createDistributedClient } from '../../dist/client.js';
import { canonicalJson } from '../../dist/lib/canonical-json.js';
import { openOffline } from '../../dist/offline/index.js';
import { replicaCommandLayerHeld } from '../../dist/replica/command-runtime/symbols.js';
import { Operation_ChatMessages as ChatMessages } from 'generated/operations/chat-messages';
import { Operation_Todos as Todos } from 'generated/operations/todos';
import * as commands from 'the-commands';

window.start = ({ user, token, renews = false, live = true }) => {
	window.token = token;
	window.seen = [];
	let used;
	const client = createDistributedClient({
		url: '/graphql',
		session: {
			getAuth: () => ({ accessToken: (used = window.token) }),
			// Renewal takes until the test ends it, as a sign-in dialog does.
			...(renews ? { renew: () => new Promise((done) => (window.renewed = done)) } : {})
		},
		onAuthError: () => undefined,
		createCommands: commands.createLazyCommands ?? commands.createCommands
	});
	/** How often the server has refused the session of a store. */
	let refusals = 0;
	/**
	 * What the page may have known nobody after for a while, which matters to a command whose
	 * code is still loading: another store, and another token once it was used.
	 */
	const doubts = () => (commands.createLazyCommands === undefined ? '' : `${stores} ${used}`);
	let stores = 0;
	Object.assign(window, {
		client,
		open_: (name) => {
			stores += 1;
			window.offline = openOffline(client.replica, {
				user: name,
				models: ['todos', 'chat_messages', 'auth_users'],
				lifetimeMs: 3_600_000
			});
			offline.subscribe(({ reason }) => (refusals += Number(reason === 'refused')));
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

	/** Issues a command as an application does, and `note`s what becomes of it. */
	/** The callers that wait, by the command. */
	const waiting = new Map();
	window.issue = (name, input) => {
		const [model, verb] = name.split('.');
		const gives = new AbortController();
		const before = [refusals, doubts()].join();
		const call = client.commands[model][verb](input, { signal: gives.signal });
		const { commandId } = call;
		note({ commandId, name, input: call.input, store: window.offline?.get() });
		waiting.set(commandId, gives);
		void client.preloadCommands().then(() => note({ commandId, loaded: true }));
		call.then(
			() => note({ commandId, outcome: 'succeeded' }),
			(error) => note({ commandId, outcome: error.code ?? String(error), lost: before !== [refusals, doubts()].join() })
		).finally(() => waiting.delete(commandId));
	};
	/** The caller of the last one that waits does so no longer. */
	window.giveUp = () => {
		const [commandId, gives] = [...waiting].at(-1) ?? [];
		gives?.abort();
		return commandId;
	};
	addEventListener('error', ({ error }) => {
		note({ commandId: error?.commandId, outcome: error?.code ?? String(error) });
	});
	window.predicted = (ids) => ids.filter((id) => client.replica[replicaCommandLayerHeld](id));
	/** What each query shows, and what the server answers to who asks without a client. */
	window.canonical = () => Object.values(watches).map((watch) => canonicalJson(watch.get().data ?? null));
	window.fresh = () =>
		Promise.all(
			[[Todos, {}], [ChatMessages, { limit: 25 }]].map(async ([{ document }, variables]) => {
				const { data } = await ask(document, variables);
				// Only the replica asks for this one, to know the rows by.
				return canonicalJson(
					JSON.parse(JSON.stringify(data, (key, value) => key === '_distributed_typename' ? undefined : value))
				);
			})
		);
};

/** A request past the client, but of the same surface: the ledger tells no other. */
window.ask = async (query, variables) => {
	const { surface, schemaHash } = Todos.protocol;
	const response = await fetch('/graphql', {
		method: 'POST',
		headers: { 'content-type': 'application/json', authorization: `Bearer ${token}` },
		body: JSON.stringify({ query, variables, extensions: { distributed: { client: { surface, schemaHash } } } })
	});
	return response.json();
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
