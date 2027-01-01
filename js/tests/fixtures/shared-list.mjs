/**
 * A page at a server whose queries list the same rows, in each of the ways in which an
 * answer or a frame can fail in part.
 */
import { createDistributedReplica } from '../../dist/replica/index.js';
import { FakeScheduler } from './game-harness.mjs';
import { Todos, wireFrame } from './replica-todos.mjs';

export const TEN_MINUTES = 600_000;
export const WHOLE = [{ id: 'todo-1', title: 'one' }, { id: 'todo-2', title: 'two' }];
export const FAILED = [{ message: 'the title failed', path: ['todos', 0, 'title'] }];

const operation = (name, field) => ({
	...Todos,
	id: `query:${name}`,
	protocol: { ...Todos.protocol, operation: `query:${name}` },
	live: { ...Todos.live, id: `live:${name}` },
	roots: Todos.roots.map((root) => ({
		...root,
		selection: {
			...root.selection,
			members: root.selection.members.map((member) =>
				member.field === 'title' ? { ...member, responseKey: field, field } : member
			)
		}
	}))
});

export const whole = wireFrame;
export const partly = ({ rows: [first, ...others], ...options }) => ({
	...wireFrame({ rows: [{ ...first, title: null }, ...others], ...options }),
	errors: FAILED
});
/** It lists rows that it says failed altogether. */
export const invalid = (options) => ({ ...whole(options), errors: [{ message: 'something failed' }] });
/** It does not say which version its rows are. */
export const incomplete = (options) => whole({ ...options, records: [] });

/**
 * A page at a server that answers requests for a query with `http`, and its streams with
 * `stream`, one frame or several, each so many milliseconds `late`. It is asked for the
 * `title` of each row, or for another `field`, which a page that has the list lacks.
 */
export function served(queries, mode = 'snapshot', random = () => 0) {
	const scheduler = new FakeScheduler();
	const page = { scheduler, requests: [], streams: [], position: 1, rows: WHOLE };
	const comparable = mode === 'resumable';
	const after = (ms) =>
		new Promise((resolve) => (ms > 0 ? scheduler.setTimeout(resolve, ms) : setImmediate(resolve)));
	const fieldOf = (name) => queries[name].field ?? 'title';
	const options = (id) => {
		const [, name] = id.split(':');
		const field = fieldOf(name);
		return {
			rows: page.rows.map((row) => ({ id: row.id, [field]: row[field] ?? `${field} of ${row.id}` })),
			operation: id,
			position: String(page.position),
			snapshotScope: `snapshot:${name}`,
			indexesComparable: comparable
		};
	};
	page.replica = createDistributedReplica({
		scheduler,
		random,
		transport: {
			async fetch({ artifact: { id } }) {
				page.requests.push(id);
				// A page that never comes to rest is stopped here.
				if (page.requests.length > 500) return new Promise(() => undefined);
				const { http, late: [ms] = [0, 0] } = queries[id.slice('query:'.length)];
				await after(ms);
				return http(options(id));
			},
			subscribe({ operationId: id }, observer) {
				const stream = { id, observer, open: true };
				page.streams.push(stream);
				const query = queries[id.slice('live:'.length)];
				const { late: [, ms] = [0, 0] } = query;
				stream.push = async () => {
					await after(ms);
					const frames = query.stream({ ...options(id), live: { mode, reset: true } });
					for (const frame of [frames].flat()) if (stream.open) observer.next(frame);
				};
				void stream.push();
				return () => (stream.open = false);
			}
		}
	});
	page.show = (name, live = true) => {
		const watch = page.replica.watch(operation(name, fieldOf(name)), {}, { live });
		watch.subscribe(() => undefined);
		return watch;
	};
	/** The rows are others from now on, and each stream has a frame. */
	page.commit = async (rows) => {
		page.rows = rows;
		page.position += 1;
		await Promise.all(page.streams.filter(({ open }) => open).map(({ push }) => push()));
	};
	page.cost = () => [page.requests.length, page.streams.length];
	return page;
}
