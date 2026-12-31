/** Bundled by `offline-cut.mjs`: the real store on the real transport, and nothing beside it. */
import { openOffline } from '../../dist/offline/index.js';
import { createDistributedReplica, createReplicaGraphqlTransport } from '../../dist/replica/index.js';
import { Service, artifact } from '../fixtures/offline-world.mjs';

window.start = (queries, offline = true) => {
	const replica = createDistributedReplica({
		transport: createReplicaGraphqlTransport({ getUrl: () => '/graphql', getAuth: () => ({}) })
	});
	window.changes = 0;
	if (offline) {
		window.offline = openOffline(replica, { user: 'ada', models: ['notes', 'todos'], lifetimeMs: 3_600_000 });
		let shows = false;
		window.offline.subscribe(({ unconfirmed }) => {
			if (unconfirmed !== shows) window.changes += 1;
			shows = unconfirmed;
		});
	}
	const { schema } = new Service();
	const watches = queries.map((query) => replica.watch(artifact(query, schema), {}, { live: false }));
	window.shown = () => JSON.stringify(watches.map((watch) => watch.get().data));
};
