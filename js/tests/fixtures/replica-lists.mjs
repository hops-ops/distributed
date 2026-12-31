/**
 * Locally maintained lists of todos (ordered, filtered, paged), the wire
 * frames of each one's own projector, and by-id frames that prove a command
 * without touching a list. Shared by the replica tests about list membership.
 */
import { COMMAND_SCHEMA_HASH, TOKEN_CACHE_SCOPE } from './replica-commands.mjs';
import { Todo, Todos, wireFrame } from './replica-todos.mjs';

export const SCOPE = Object.freeze({
	schemaHash: COMMAND_SCHEMA_HASH,
	authorizationGeneration: 'auth-1',
	cacheScope: TOKEN_CACHE_SCOPE
});

const ID_FIELD = Object.freeze({
	field: 'id',
	scalar: 'ID',
	codec: 'string',
	nullable: false
});

const literal = (value) => Object.freeze({ kind: 'literal', value });

/**
 * A locally maintained list of todos ordered by id. `root` overrides the
 * root's plan (`arguments` are added to `order_by`): a filter, an offset or
 * a cursor window.
 */
function todoList({ id, live, direction, root = {} }) {
	const order = Object.freeze([Object.freeze({ id: direction })]);
	return Object.freeze({
		...Todos,
		id,
		protocol: Object.freeze({
			...Todos.protocol,
			schemaHash: COMMAND_SCHEMA_HASH,
			operation: id
		}),
		live: Object.freeze({ ...Todos.live, id: live }),
		roots: Object.freeze([
			Object.freeze({
				...Todos.roots[0],
				coverage: Object.freeze({ kind: 'complete' }),
				order: Object.freeze({
					input: literal(order),
					fields: Object.freeze([ID_FIELD]),
					tieBreakers: Object.freeze([ID_FIELD])
				}),
				pagination: Object.freeze({
					kind: 'complete',
					insert: 'local',
					delete: 'local',
					reorder: 'local',
					stableUpdate: 'local'
				}),
				...root,
				arguments: Object.freeze({
					order_by: literal(order),
					...(root.arguments ?? {})
				})
			})
		])
	});
}

export const Ascending = todoList({
	id: 'query:todos-asc',
	live: 'live:todos-asc',
	direction: 'asc'
});
export const Descending = todoList({
	id: 'query:todos-desc',
	live: 'live:todos-desc',
	direction: 'desc'
});
/** `todos(where: {title: {_eq: "posted"}})`. */
export const Posted = todoList({
	id: 'query:todos-posted',
	live: 'live:todos-posted',
	direction: 'asc',
	root: {
		arguments: { where: literal({ title: { _eq: 'posted' } }) },
		filter: Object.freeze({
			input: literal({ title: { _eq: 'posted' } }),
			fields: Object.freeze([
				Object.freeze({ ...ID_FIELD, operators: Object.freeze(['_eq']) }),
				Object.freeze({
					field: 'title',
					scalar: 'String',
					codec: 'string',
					nullable: false,
					operators: Object.freeze(['_eq'])
				})
			]),
			relationships: Object.freeze([]),
			rowPolicy: Object.freeze({ kind: 'unrestricted' })
		})
	}
});

/** An offset page of `limit` todos starting at `offset`. */
function offsetPage(name, offset, limit) {
	return todoList({
		id: `query:todos-${name}`,
		live: `live:todos-${name}`,
		direction: 'asc',
		root: {
			arguments: { offset: literal(offset), limit: literal(limit) },
			coverage: Object.freeze({
				kind: 'offset',
				offsetArgument: 'offset',
				limitArgument: 'limit',
				defaultLimit: 100,
				maxLimit: 1000
			}),
			pagination: Object.freeze({
				kind: 'offset',
				insert: 'local',
				delete: 'local',
				reorder: 'local',
				stableUpdate: 'local'
			})
		}
	});
}
export const FirstTwo = offsetPage('first-two', 0, 2);
export const SecondPage = offsetPage('second-page', 2, 2);
/** A cursor window, which the runtime never maintains locally. */
export const CursorPage = todoList({
	id: 'query:todos-cursor',
	live: 'live:todos-cursor',
	direction: 'asc',
	root: {
		arguments: { after: literal('cursor-a'), first: literal(2) },
		coverage: Object.freeze({
			kind: 'cursor',
			afterArgument: 'after',
			firstArgument: 'first'
		}),
		pagination: Object.freeze({
			kind: 'cursor',
			insert: 'local',
			delete: 'local',
			reorder: 'local',
			stableUpdate: 'local'
		})
	}
});

/** One todo by id: a frame that proves a command without touching a list. */
function todoById(id) {
	return Object.freeze({
		...Todos,
		id: `query:todo-by-id:${id}`,
		document: `query TodoById { todo(id: "${id}") { id title } }`,
		protocol: Object.freeze({
			...Todos.protocol,
			schemaHash: COMMAND_SCHEMA_HASH,
			operation: `query:todo-by-id:${id}`
		}),
		live: undefined,
		roots: Object.freeze([
			Object.freeze({
				...Todos.roots[0],
				responseKey: 'todo',
				field: 'todo',
				cardinality: 'one',
				nullable: true,
				arguments: Object.freeze({ id: literal(id) })
			})
		])
	});
}
export const TodoById = todoById('todo-2');

const LISTS = new Map([
	[Ascending, { projection: 'todos-asc-projector', scope: 'todos-asc' }],
	[Descending, { projection: 'todos-desc-projector', scope: 'todos-desc' }],
	[Posted, { projection: 'todos-posted-projector', scope: 'todos-posted' }],
	[FirstTwo, { projection: 'todos-first-two-projector', scope: 'todos-first-two' }],
	[SecondPage, { projection: 'todos-second-page-projector', scope: 'todos-second-page' }],
	[CursorPage, { projection: 'todos-cursor-projector', scope: 'todos-cursor' }]
]);

const TITLES = Object.freeze({
	'todo-1': 'first',
	'todo-2': 'posted',
	'todo-3': 'third',
	'todo-4': 'fourth'
});

/**
 * A frame of `list`; `live` makes it that list's live snapshot,
 * `observations` the causations its projectors observed, `comparable:
 * false` hides its index position, and `otherProjection` adds a second
 * projector's index to the frame, as a query reading two read models does.
 */
export function listFrame(
	list,
	{
		position,
		ids,
		live = false,
		observations = [],
		comparable = true,
		titles = {},
		otherProjection
	}
) {
	const { projection, scope } = LISTS.get(list);
	const own = {
		projection,
		scopeToken: `index:${scope}`,
		position,
		resume: { projection, position, token: `resume:${position}` }
	};
	const indexes =
		otherProjection === undefined || !comparable
			? undefined
			: [
					own,
					{
						projection: otherProjection,
						scopeToken: `index:${otherProjection}`,
						position,
						resume: {
							projection: otherProjection,
							position,
							token: `resume:${otherProjection}:${position}`
						}
					}
				];
	return wireFrame({
		schemaHash: COMMAND_SCHEMA_HASH,
		cacheScope: TOKEN_CACHE_SCOPE,
		operation: live ? list.live.id : list.id,
		projection,
		indexScope: `index:${scope}`,
		snapshotScope: `snapshot:${scope}`,
		position,
		rows: ids.map((id) => ({ id, title: titles[id] ?? TITLES[id] })),
		observations,
		indexesComparable: comparable,
		...(indexes === undefined ? {} : { indexes }),
		...(live
			? {
					live: {
						mode: 'resumable',
						...(indexes === undefined
							? {}
							: { cursors: indexes.map(({ resume }) => resume) })
					}
				}
			: {})
	});
}

export function writeList(replica, list, options) {
	replica.writeResult(
		list,
		{},
		listFrame(list, options),
		options.live === true ? 'live' : 'network'
	);
}

/**
 * A by-id frame for `id` (default `todo-2`) at `position` (its row revision)
 * that carries `observations` and `command` (a receipt status), proving or
 * failing commands. `tombstone` deletes the row instead.
 */
export function writeTodo(
	replica,
	{
		id = 'todo-2',
		position,
		observations = [],
		command,
		title = TITLES[id],
		tombstone = false
	}
) {
	const record = {
		model: Todo.id,
		scopeToken: `record:${id}`,
		incarnation: '1',
		revision: position,
		tombstone
	};
	const artifact = todoById(id);
	const frame = wireFrame({
		schemaHash: COMMAND_SCHEMA_HASH,
		cacheScope: TOKEN_CACHE_SCOPE,
		operation: artifact.id,
		projection: 'todo-by-id-projector',
		indexScope: `index:todo-by-id:${id}`,
		snapshotScope: `snapshot:todo-by-id:${id}`,
		position,
		rows: [],
		records: [tombstone ? record : { path: ['todo'], ...record }],
		observations,
		...(command === undefined ? {} : { command })
	});
	frame.data = { todo: tombstone ? null : { id, title } };
	replica.writeResult(artifact, {}, frame, 'network');
}

export function listed(replica, list) {
	return replica.read(list, {}).data.todos.map(({ id }) => id);
}

export function titled(replica, list) {
	return replica.read(list, {}).data.todos.map(({ id, title }) => `${id}:${title}`);
}
