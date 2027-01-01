/** Bundled by `offline-cut.mjs`: the real store on the real transport, and nothing beside it. */
import { openOffline } from '../../dist/offline/index.js';
import { createDistributedReplica, createReplicaGraphqlTransport } from '../../dist/replica/index.js';
import { Service, artifact } from '../fixtures/offline-world.mjs';

window.start = (queries, { offline = true, live = false, socketPort } = {}) => {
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
	if (offline) openOffline(replica, { user: 'ada', models: ['notes', 'todos'], lifetimeMs: 3_600_000 });
	const { schema } = new Service();
	const watch = (query, live) => replica.watch(artifact(query, schema), {}, { live });
	window.count = live ? watch('count', true) : undefined;
	window.watches = queries.map((query) => watch(query, false));
	/** How often the first query came to show something, or ceased to. */
	window.changes = 0;
	let shows = false;
	window.watches[0].subscribe(({ complete }) => {
		if (complete !== shows) window.changes += 1;
		shows = complete;
	});
};
