/**
 * A page of the real client with a session cookie: the browser sends the cookie
 * with every request and with the upgrade of a socket, so a socket stays in the
 * session of whoever was signed in when it was opened (`on_connection_init` in
 * `src/graphql/http.rs`).
 */
import { createDistributedClient } from '../../dist/client.js';
import { bounded, macrotask } from './fake-browser.mjs';

const named = (document) => /^\w+ (\w+)/.exec(document)[1];
const ENDPOINT = 'http://service/graphql';

/** An answer that sends whoever asked to `location`. */
export const redirect = (location, status = 302) =>
	new Response(null, { status, headers: { location } });

/**
 * `answer(query, body)` answers a request, if it is not the service that does, and
 * `begins(push, query)` has a stream begin with its first frame, now or later. A
 * redirect is followed as a browser does, to the service or elsewhere. Without
 * `differences` the server is one that sends complete frames only. A socket that
 * is made without a network does not open. With `random` pauses are as long as they
 * can be, unless a test says otherwise. `enough`: as of `bounded`.
 */
export function clientPage(
	world,
	{
		answer,
		begins = (push) => push(),
		differences = false,
		session = { getAuth: () => ({}) },
		random = () => 0,
		createCommands,
		missing,
		enough
	} = {}
) {
	const page = world.open({ offline: false, missing });
	const { setTimeout, clearTimeout } = page.tab;
	const sockets = [];
	class CookieSocket {
		user = world.session;
		closed = false;
		/** What is subscribed to on it: the last frame of each, by its id. */
		subscriptions = new Map();
		constructor() {
			sockets.push(this);
			if (world.online) void macrotask().then(() => this.onopen?.({}));
		}
		reply(message) {
			void macrotask().then(() => this.onmessage?.({ data: JSON.stringify(message) }));
		}
		send(text) {
			const { type, id, payload } = JSON.parse(text);
			if (type === 'connection_init') this.reply({ type: 'connection_ack' });
			if (type === 'complete') this.subscriptions.delete(id);
			if (type !== 'subscribe') return;
			const asked = payload.extensions?.distributed?.differences === true;
			const query = named(payload.query);
			this.subscriptions.set(id, { query, asked, number: 0 });
			begins(() => this.push([id]), query);
		}
		/** The next frame of everything that is subscribed to. */
		push(ids = [...this.subscriptions.keys()]) {
			for (const id of ids) {
				const last = this.subscriptions.get(id);
				if (last === undefined) continue;
				if (last.query === 'board') {
					this.reply({ type: 'next', id, payload: { data: { board: (last.number += 1) } } });
					continue;
				}
				const next = liveFrame(world.service.answer(this.user, last.query), (last.number += 1));
				const changed = differences && last.asked && last.number > 1;
				this.reply({ type: 'next', id, payload: changed ? difference(last.frame, next) : next });
				last.frame = next;
			}
		}
		close() {
			this.closed = true;
			this.subscriptions.clear();
		}
	}
	const client = createDistributedClient({
		url: ENDPOINT,
		onAuthError: () => undefined,
		session,
		fetch: bounded(async (_, { body, redirect: mode }) => {
			// A page that has ended asks for nothing.
			if (!page.tab.alive) return new Promise(() => undefined);
			const asked = JSON.parse(body);
			const query = named(asked.query);
			page.requests.push(query);
			await macrotask();
			if (!world.online) throw new TypeError('Failed to fetch');
			const own = await answer?.(query, asked);
			const location = own?.headers?.get('location');
			if (location && mode === 'manual') {
				// All that a browser tells of it.
				return { type: 'opaqueredirect', status: 0, text: async () => '' };
			}
			if (location && new URL(location, ENDPOINT).origin !== new URL(ENDPOINT).origin) {
				// It was followed to a page that no script of another origin may read.
				throw new TypeError('Failed to fetch');
			}
			if (own !== undefined && !location) return own;
			if (world.session === null) return Response.json({ error: 'signed out' }, { status: 401 });
			return Response.json(world.service.answer(world.session, query));
		}, enough),
		webSocket: CookieSocket,
		...(createCommands === undefined ? {} : { createCommands }),
		replica: {
			scheduler: { now: () => world.profile.clock.now(), setTimeout, clearTimeout },
			random
		}
	});
	page.replica = client.replica;
	return { page, client, sockets };
}

/** The answer to a query as frame `number` of its live operation. */
export function liveFrame(answer, number) {
	const { distributed } = answer.extensions;
	distributed.operation = distributed.operation.replace('query:', 'live:');
	distributed.live = { mode: 'snapshot', reset: true, cursors: [], frame: number };
	Object.assign(distributed.snapshot, { indexesComparable: false, indexes: [] });
	return answer;
}

/** `next` as the server says it to who has `last`: one list of rows without lists. */
function difference(last, next) {
	const [root] = Object.keys(next.data);
	const rows = ({ data, extensions }) =>
		data[root].map((row, at) => ({
			row,
			evidence: extensions.distributed.snapshot.records.find(({ path }) => path[1] === String(at))
		}));
	const before = rows(last);
	const items = rows(next).map(({ row, evidence }) => {
		const place = before.findIndex(({ evidence: { scopeToken, incarnation } }) =>
			scopeToken === evidence.scopeToken && incarnation === evidence.incarnation);
		if (place < 0) return { value: row, records: [{ ...evidence, path: [] }] };
		const was = before[place];
		if (was.evidence.revision === evidence.revision) return [place, 1];
		const changed = Object.entries(row).filter(([name, value]) => was.row[name] !== value);
		return [
			place,
			{
				fields: Object.fromEntries(changed.map(([name, value]) => [name, { value }])),
				revision: [evidence.incarnation, evidence.revision]
			}
		];
	});
	const { protocolVersion, snapshot, live } = next.extensions.distributed;
	const { indexes, observations } = snapshot;
	return {
		data: null,
		extensions: {
			distributed: {
				protocolVersion,
				difference: { frame: live.frame, change: { items }, indexes, observations }
			}
		}
	};
}
