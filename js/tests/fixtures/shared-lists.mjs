/**
 * A page of several queries at a service in `snapshot` mode, unless a query says what it
 * `reads`: nothing in an answer or a frame says which of two is the later one. Queries with
 * the same `list` have the same arguments, so they share its rows, and each selects `fields`
 * of its own.
 *
 * The service reads when a request arrives there, and a stream when it begins and, a while
 * after a commit, again. As the origin does, it sends a frame only if that says something
 * that the last one of the stream did not.
 */
import { createDistributedReplica } from '../../dist/replica/index.js';
import { FakeScheduler } from './game-harness.mjs';
import { Todos, wireFrame } from './replica-todos.mjs';

/** Let everything arrive that does not wait for a timer. */
async function arrive() {
	for (let turn = 0; turn < 3; turn += 1) await new Promise((resolve) => setImmediate(resolve));
}

const scalar = (field) => ({
	kind: 'scalar',
	responseKey: field,
	field,
	codec: field === 'id' ? 'ID' : 'String',
	nullable: false
});

const stored = (typename, members) => ({
	typename,
	storage: { kind: 'normalized', model: typename, identityFields: ['id'] },
	members: [scalar('id'), ...members]
});

/** A list of its own in each row. */
const notes = {
	kind: 'branch',
	semantic: 'relationship',
	responseKey: 'notes',
	field: 'notes',
	cardinality: 'many',
	nullable: false,
	dependencies: ['todos', 'notes'],
	relationship: {
		field: 'notes',
		targetModel: 'NoteView',
		kind: 'has_many',
		keyMapping: { kind: 'direct', local: ['id'], remote: ['todo_id'] },
		maintenance: 'revalidate',
		dependencies: ['todos', 'notes']
	},
	selection: stored('NoteView', [scalar('text')])
};

/** The lists of a query, by the name that each has in an answer. */
const listsOf = ({ list = 'all', and }) => ({ todos: list, ...(and && { others: and }) });

const operation = (name, query) => ({
	...Todos,
	id: `query:${name}`,
	protocol: { ...Todos.protocol, operation: `query:${name}` },
	live: { ...Todos.live, id: `live:${name}` },
	roots: Object.entries(listsOf(query)).map(([responseKey, list]) => ({
		...Todos.roots[0],
		responseKey,
		arguments: {
			list: { kind: 'literal', value: list },
			...(query.limit && { limit: { kind: 'literal', value: query.limit } })
		},
		...(query.limit && {
			coverage: { kind: 'offset', offsetArgument: 'offset', limitArgument: 'limit' }
		}),
		selection: stored(
			'TodoView',
			query.fields.map((field) => (field === 'notes' ? notes : scalar(field)))
		)
	}))
});

/** In milliseconds: a request and its answer, a stream and its frames, and from a commit to the read. */
const LATENCY = { there: 10, back: 10, begin: 10, frame: 10, wake: 25 };

const evidence = (model, { id, revision, gone = false }, path) => ({
	...(path && { path }),
	model,
	scopeToken: `record:${model}:${id}`,
	incarnation: '1',
	revision: String(revision),
	tombstone: gone
});

/**
 * `queries`: `{ [name]: { fields, list, members, and, reads, sql, limit } }`. A list has the rows of
 * which `members(row)` holds: what `lists` says of it, unless a query has its own. With
 * `and`, the name of another list, an answer has that one too, as `others`. `reads(live)`
 * names the projections whose positions an answer and a frame of it have, or none: `todos`
 * moves with each commit, `notes` if rows came or went. As at the origin, those of two
 * queries do not compare, unless they have the same `sql`, or all if `comparable`.
 * A row has a note of its own, and those that its `noted` names. Rows that are `gone`
 * have evidence of that.
 * `latency` has some of {@link LATENCY}, or is a function of which and whose it is. With
 * `again` each stream repeats its first frame after so long. A page that sends more than
 * `most` requests or streams is answered no more, so that a test of it ends.
 */
export function sharedLists(
	queries,
	{ lists = {}, latency = {}, mode = 'snapshot', again, most = 20_000, comparable = false } = {}
) {
	const takes =
		typeof latency === 'function' ? latency : (which) => latency[which] ?? LATENCY[which];
	const scheduler = new FakeScheduler(arrive);
	const page = {
		scheduler,
		rows: [],
		gone: [],
		requests: [],
		streams: [],
		watches: {},
		/**
		 * `whole`; `partly`: the last field of the first row fails; `failed`: the list does;
		 * `behind`: as it was before the last commit; `invalid`: without its evidence;
		 * `unread`: it could not be read, so there is no result, and a stream ends. A
		 * stream may be `silent`.
		 */
		http: () => 'whole',
		stream: () => 'whole'
	};
	let position = 1;
	/** Where the projections are, and where they were before the last commit. */
	let at = { todos: 1, notes: 1 };
	let was = at;
	/** What each commit did to a row: a stream with positions says it of those it does not show. */
	const changes = [];
	const after = (which, name, run) => scheduler.setTimeout(run, takes(which, name));

	/** What the service says now to who asks for `name`. */
	const read = (name, how, live) => {
		const resumable = () => (mode === 'resumable' ? ['todos'] : undefined);
		const { fields, members, reads = resumable, sql = name } = queries[name];
		const behind = how === 'behind';
		const scope = comparable ? '' : sql;
		const indexes = reads(live)?.map((projection) => {
			const position = String((behind ? was : at)[projection]);
			return {
				projection,
				scopeToken: `index:${scope}:${projection}`,
				position,
				resume: { projection, position, token: `resume:${scope}:${projection}:${position}` }
			};
		});
		const delivery = indexes === undefined ? 'snapshot' : 'resumable';
		const records = [];
		const data = {};
		for (const [key, list] of Object.entries(listsOf(queries[name]))) {
			const listed = (behind ? page.before : page.rows).filter(
				members ?? lists[list] ?? (() => true)
			);
			data[key] = listed.map((row, at) => {
				const path = [key, String(at)];
				records.push(evidence('TodoView', row, path));
				const values = { id: row.id };
				for (const field of fields) values[field] = row[field] ?? `${field} of ${row.id}`;
				if (fields.includes('notes')) {
					values.notes = [row.id, ...(row.noted ?? [])].map((id) => ({
						id: `note-${id}`,
						text: `of ${id}`
					}));
					for (const [nth, { id }] of values.notes.entries()) {
						records.push(evidence('NoteView', { id, revision: 1 }, [...path, 'notes', String(nth)]));
					}
				}
				if (how === 'partly' && key === 'todos' && at === 0) values[fields.at(-1)] = null;
				return values;
			});
		}
		const payload = wireFrame({
			records,
			indexes,
			operation: `${live ? 'live' : 'query'}:${name}`,
			snapshotScope: `snapshot:${scope}`,
			indexesComparable: delivery === 'resumable',
			...(live && {
				live: {
					mode: delivery,
					// As the origin: a stream that begins anew goes on from its cursor.
					reset: delivery === 'snapshot',
					cursors: indexes?.map(({ resume }) => resume)
				}
			})
		});
		payload.data = data;
		const path = { partly: ['todos', 0, fields.at(-1)], failed: ['todos'] }[how];
		if (path !== undefined) {
			if (how === 'failed') data.todos = null;
			payload.errors = [{ message: 'it failed', path }];
			// Nor is there evidence of what is not there.
			payload.extensions.distributed.snapshot.records = records.filter(
				(record) => !path.every((step, at) => record.path[at] === String(step))
			);
		}
		payload.extensions.distributed.snapshot.records.push(
			...page.gone.map((row) => evidence('TodoView', { ...row, gone: true }))
		);
		if (how === 'invalid') payload.extensions.distributed.snapshot.records = [];
		if (how === 'unread') {
			payload.data = null;
			payload.errors = [{ message: 'it could not be read' }];
			delete payload.extensions.distributed.snapshot;
			delete payload.extensions.distributed.live;
		}
		return payload;
	};

	/** The rows that were written since the position `from` and that a frame does not show. */
	const replay = ({ extensions: { distributed } }, from) => {
		const { snapshot, live } = distributed;
		if (live?.mode !== 'resumable' || from === undefined) return;
		const shown = new Set(snapshot.records.map(({ scopeToken }) => scopeToken));
		const last = new Map(changes.filter(({ revision }) => revision > from).map((row) => [row.id, row]));
		for (const row of last.values()) {
			const written = evidence('TodoView', row);
			if (!shown.has(written.scopeToken)) snapshot.records.push(written);
		}
	};
	const todosAt = (cursors) => {
		const position = cursors?.find(({ projection }) => projection === 'todos')?.position;
		return position === undefined ? undefined : Number(position);
	};

	page.replica = createDistributedReplica({
		scheduler,
		random: () => 0,
		transport: {
			fetch({ artifact: { id } }) {
				const name = id.slice('query:'.length);
				page.requests.push(name);
				return new Promise((resolve) => {
					if (page.requests.length > most) return;
					after('there', name, () => {
						const answer = read(name, page.http(name), false);
						after('back', name, () => resolve(answer));
					});
				});
			},
			subscribe({ operationId, resume }, observer) {
				const name = operationId.slice('live:'.length);
				const stream = { name, observer, open: true, said: undefined, waking: false };
				let from = todosAt(resume);
				page.streams.push(stream);
				let arrives = 0;
				const send = (frame, last) => {
					// Frames of one stream stay in order.
					arrives = Math.max(arrives, scheduler.time + takes('frame', name));
					scheduler.setTimeout(() => {
						if (!stream.open) return;
						observer.next(frame);
						if (last) observer.complete();
					}, arrives - scheduler.time);
				};
				const look = () => {
					stream.waking = false;
					if (!stream.open || page.stream(name) === 'silent') return;
					const how = page.stream(name);
					const frame = read(name, how, true);
					const said = JSON.stringify(frame);
					// What was written and is not shown is no reason to send a frame.
					replay(frame, from);
					from = todosAt(frame.extensions.distributed.live?.cursors);
					if (said === stream.said) return;
					if (stream.said === undefined && again !== undefined) {
						scheduler.setTimeout(() => stream.open && send(frame), again);
					}
					stream.said = said;
					send(frame, how === 'unread');
				};
				stream.wake = () => {
					if (!stream.open || stream.said === undefined || stream.waking) return;
					stream.waking = true;
					after('wake', name, look);
				};
				if (page.streams.length <= most) after('begin', name, look);
				return () => (stream.open = false);
			}
		}
	});
	page.show = (name, live = true) => {
		const watch = page.replica.watch(operation(name, queries[name]), {}, { live });
		watch.subscribe(() => undefined);
		page.watches[name] = watch;
		return watch;
	};
	/** `change(rows)` returns the rows as they are from now on; those it made have a new revision. */
	page.commit = (change) => {
		position += 1;
		page.before = page.rows;
		page.rows = change(page.rows).map((row) =>
			page.before.includes(row) ? row : { ...row, revision: position }
		);
		const has = (rows, { id }) => rows.some((row) => row.id === id);
		const gone = page.before.filter((row) => !has(page.rows, row));
		const came = page.rows.some((row) => !has(page.before, row));
		was = at;
		at = { todos: position, notes: at.notes + Number(came || gone.length > 0) };
		changes.push(
			...page.rows.filter(({ revision }) => revision === position),
			...gone.map(({ id }) => ({ id, revision: position, gone: true }))
		);
		for (const stream of page.streams) stream.wake();
	};
	/** What `name` shows and how it is, and what it would show if it were asked for now. */
	page.shown = (name) => {
		const { data, status, complete, stale, fetching } = page.watches[name].get();
		return { rows: data.todos, others: data.others, status, complete, stale, fetching };
	};
	page.fresh = (name) => {
		const { todos: rows, others } = read(name, 'whole', false).data;
		return { rows, others, status: 'ready', complete: true, stale: false, fetching: false };
	};
	page.ids = (name) => page.watches[name].get().data.todos?.map(({ id }) => id).join();
	page.cost = () => ({ requests: page.requests.length, streams: page.streams.length });
	return page;
}

/** Commits that add, edit and remove the row with an id. */
export const add = (id, fields = {}) => (rows) => [...rows, { id, ...fields }];
export const edit = (id, fields) => (rows) =>
	rows.map((row) => (row.id === id ? { ...row, ...fields } : row));
export const remove = (id) => (rows) => rows.filter((row) => row.id !== id);
