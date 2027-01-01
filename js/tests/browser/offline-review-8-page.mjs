/** Bundled by `offline-review-8.mjs`: the real store on the real transport, and nothing beside it. */
import { openOffline } from '../../dist/offline/index.js';
import { createDistributedReplica, createReplicaGraphqlTransport } from '../../dist/replica/index.js';
import { Service, artifact } from '../fixtures/offline-world.mjs';

/**
 * `swaps`: the page shows another view while `unconfirmed`, with watches of its own on
 * the `same` queries, or with none (`away`). Or it opens the store `anew`, as an effect
 * does that reads `unconfirmed` too.
 */
window.start = (queries, { offline = true, live = false, swaps = 'none', socketPort } = {}) => {
	const replica = createDistributedReplica({
		transport: createReplicaGraphqlTransport({
			getUrl: () => '/graphql',
			getAuth: () => ({}),
			webSocket: class extends WebSocket {
				constructor(url, protocols) {
					super(url.replace(location.port, socketPort), protocols);
				}
			}
		})
	});
	const { schema } = new Service();
	const view = () => {
		const watches = queries.map((query) => replica.watch(artifact(query, schema), {}, { live }));
		return () => watches.forEach((watch) => watch.destroy());
	};
	const send = window.fetch.bind(window);
	window.asked = 0;
	/** How often each query was asked for. */
	window.each = {};
	window.stores = 0;
	window.fetch = (...given) => {
		window.asked += 1;
		const [, query] = /^\w+ (\w+)/.exec(JSON.parse(given[1].body).query);
		window.each[query] = (window.each[query] ?? 0) + 1;
		return send(...given);
	};
	const open = () => {
		window.stores += 1;
		return openOffline(replica, { user: 'ada', models: ['notes', 'todos'], lifetimeMs: 3_600_000 });
	};
	const effect = () => {
		const store = open();
		const { unconfirmed: seen } = store.get();
		let again = false;
		const stop = store.subscribe(({ unconfirmed }) => {
			window.copied ||= unconfirmed;
			if (unconfirmed === seen || again) return;
			again = true;
			queueMicrotask(() => {
				stop();
				store.destroy();
				effect();
			});
		});
	};
	if (swaps === 'anew') {
		view();
		return effect();
	}
	const store = offline && open();
	let end = view();
	if (!offline) return;
	let was = false;
	store.subscribe(({ unconfirmed }) => {
		window.copied ||= unconfirmed;
		if (swaps === 'none' || unconfirmed === was) return;
		was = unconfirmed;
		// The effects of the old view end before those of the new one begin.
		queueMicrotask(() => {
			end();
			end = swaps === 'away' && unconfirmed ? () => undefined : view();
		});
	});
};
