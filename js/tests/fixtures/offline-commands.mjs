/**
 * The world of the offline tests with commands: a service that runs them under a
 * ledger, as `execute_typed_command` does (`src/microsvc/service/routes/execute.rs`)
 * by `classify_reservation` (`src/command_ledger/record.rs`), and pages of the real
 * client that issue them. A title is what a command made it, so a row says whose
 * command it came from.
 */
import { createHash } from 'node:crypto';
import { canonicalJson } from '../../dist/lib/canonical-json.js';
import { createReplicaCommandRuntime } from '../../dist/replica/index.js';
import { createLazyReplicaCommandRuntime } from '../../dist/replica/lazy.js';
import { macrotask } from './fake-browser.mjs';
import { clientPage } from './offline-client.mjs';
import { HOUR, Service, World, userOf } from './offline-world.mjs';
import {
	COMMAND_SCHEMA_HASH,
	commandArtifact,
	eventualResponse,
	projectionObservation
} from './replica-commands.mjs';

/** How long the ledger repeats an answer (`erased.rs`). */
export const REPLAYS_MS = 30 * 24 * HOUR;
/** How long it takes an attempt that it has heard nothing of for one that still runs. */
const LEASE_MS = 30_000;
const TODO = Object.freeze({ id: 'Todo', identityFields: Object.freeze(['id']) });
const hash = (text) => `sha256:${createHash('sha256').update(text).digest('hex')}`;
export const schemaHash = (contract) => (contract === 1 ? COMMAND_SCHEMA_HASH : hash(`${contract}`));
const STATUS = hash('status');

/**
 * The commands as a page has them that was built for `contract`. From the third one
 * on `todo.finish` takes one more value, and there is no `todo.rename`. Another
 * `build` for the same contract asks for the answers in other words.
 */
function commandsOf(contract, build = '') {
	const upsert = (name, field, options) => {
		const artifact = commandArtifact({
			model: TODO,
			name,
			field,
			atomic: true,
			preview: true,
			schemaHash: schemaHash(contract),
			...options
		});
		const operationHash = hash(name + build);
		const protocol = { ...artifact.protocol, operation: operationHash };
		return Object.freeze({ ...artifact, operationHash, protocol });
	};
	return {
		'todo.create': Object.freeze({
			...upsert('todo.create', 'title', { more: ['done'] }),
			inputDefaults: { version: 1, defaults: [{ path: ['id'], generator: 'uuid_v7' }] }
		}),
		...(contract < 3 ? { 'todo.rename': upsert('todo.rename', 'title') } : {}),
		'todo.finish': upsert('todo.finish', 'done', { more: contract < 3 ? [] : ['title'] }),
		'todo.cheer': cheering(upsert('todo.cheer', 'title')),
		// The server projects it later than it answers.
		'todo.add': upsert('todo.add', 'title', { atomic: false, more: ['done'] }),
		'secret.write': upsert('secret.write', 'title', { dependencies: ['todos', 'secrets'] })
	};
}

/** Its prediction is computed from the row that is shown, and not from its input. */
function cheering(artifact) {
	const { preview, ...projection } = artifact.projection;
	const [{ mutation, ...of }] = preview.operations;
	const reduce = { ...of, fn: 'cheer', scope: mutation.scope, args: [], assign: ['title'] };
	return Object.freeze({
		...artifact,
		projection: { ...projection, preview: { ...preview, operations: [] }, pureReduces: [reduce] }
	});
}
const pureFunctions = { cheer: ({ title }) => ({ title: `${title}!` }) };

export class CommandService extends Service {
	schema = COMMAND_SCHEMA_HASH;
	contract = 1;
	sorted = true;
	/** What was recorded of each command, by its session and id. */
	ledger = new Map();
	/** Every command that took effect, in order. */
	ran = [];
	/**
	 * The code a command is answered with, unless this is `undefined`. With `INTERNAL` its
	 * attempt is given up, and with `crash` it ends without an answer, and holds its lease.
	 * Nothing is recorded of another.
	 */
	fails = () => undefined;
	/** What its projector has not done yet, and what it has, as the answers say it. */
	backlog = [];
	observed = [];
	lags = false;
	#now;

	constructor(now) {
		super();
		this.#now = now;
	}

	/** Another version of the application, with other contracts of its commands. */
	deploy(contract) {
		this.contract = contract;
		this.schema = schemaHash(contract);
	}

	text(user, table, row) {
		return row.title;
	}

	/** Its tokens are such as a projection can name. */
	scope(user) {
		const { cacheScope, ...scope } = super.scope(user);
		const token = createHash('sha256').update(cacheScope).digest('base64url');
		return { ...scope, cacheScope: `v1.cache-scope.${token}` };
	}

	answer(user, query) {
		const answer = super.answer(user, query);
		answer.extensions.distributed.snapshot.observations = this.observed
			.filter((one) => one.user === user)
			.map((one) => projectionObservation(one, TODO));
		return answer;
	}

	project() {
		for (const step of this.backlog.splice(0)) step();
	}

	write(user, table, id, change) {
		const title = this.rows(user)[table].get(id)?.title ?? `${user}/${table}/${id}`;
		super.write(user, table, id, { title, ...change });
	}

	envelope(user, operation, command) {
		return {
			extensions: {
				distributed: {
					...this.scope(user),
					operation,
					trustedPresets: [],
					...(command === undefined ? {} : { command })
				}
			}
		};
	}

	error(user, operation, code, message = code) {
		return {
			data: null,
			errors: [{ message, extensions: { code } }],
			...(user === undefined ? {} : this.envelope(user, operation))
		};
	}

	status(user, commandId) {
		const { state = 'unknown', consistency, answer } = this.#recorded(user, commandId) ?? {};
		const known = { commandId, causationId: `cause:${commandId}`, consistency, expects: [], state };
		return {
			data: { commandStatus: { state } },
			...this.envelope(
				user,
				STATUS,
				['unknown', 'expired'].includes(state)
					? undefined
					: consistency === 'eventual' && answer !== undefined
						? answer(STATUS).extensions.distributed.command
						: known
			)
		};
	}

	/** With another contract, or without the role, the ledger does not say what it has. */
	#recorded(user, commandId) {
		const entry = this.ledger.get(`${user}/${commandId}`);
		if (entry?.contract !== this.contract || this.role === 'guest') return undefined;
		return this.#now() - entry.at > REPLAYS_MS ? { state: 'expired' } : entry;
	}

	/** `expected`: in which session it was prepared. */
	command(user, name, { commandId, input }, operation, expected) {
		const refuse = (code, message) => this.error(user, operation, code, message);
		const artifact = commandsOf(this.contract)[name];
		if (expected !== undefined && expected !== this.scope(user).cacheScope) {
			return refuse('SESSION_CHANGED');
		}
		if (artifact === undefined) return this.error();
		if (this.role === 'guest') return refuse('FORBIDDEN');
		const fields = artifact.input.definition.fields.map((field) => field.name);
		if (fields.some((field) => input[field] === undefined)) return refuse('BAD_REQUEST');
		const failure = this.fails(name, input, commandId);
		const attempted = failure === 'INTERNAL' || failure === 'crash';
		if (failure !== undefined && !attempted) return refuse(failure);
		const asked = canonicalJson([name, this.contract, input]);
		const held = this.ledger.get(`${user}/${commandId}`);
		if (held !== undefined) {
			if (this.#now() - held.at > REPLAYS_MS) return refuse('COMMAND_EXPIRED');
			if (held.asked !== asked) return refuse('COMMAND_ID_REUSE');
			if (held.answer !== undefined) return held.answer(operation);
			if (held.lease > this.#now()) return refuse('COMMAND_IN_PROGRESS');
		}
		const consistency = artifact.consistency;
		const entry = { state: 'in_progress', consistency, asked, contract: this.contract, at: this.#now(), lease: 0 };
		this.ledger.set(`${user}/${commandId}`, entry);
		if (failure === 'crash') return void (entry.lease = this.#now() + LEASE_MS);
		if (attempted) return refuse(failure);
		// Repeated in the envelope of whoever asks again.
		const record = (state, answer) => {
			Object.assign(entry, { state, answer });
			return answer(operation);
		};
		const { id, ...change } = input;
		const reject = (code, message) =>
			record('rejected', (asked) => this.error(user, asked, code, message));
		if (/refuse/.test(change.title)) return reject('REJECTED', 'not this one');
		const own = /unfit: (\w+)/.exec(change.title);
		if (own !== null) return reject(own[1], 'unfit');
		if (consistency === 'eventual') {
			this.ran.push({ user, commandId, name, input });
			this.backlog.push(() => {
				// A row that has been made since stays as it is.
				if (!this.rows(user).todos.has(id)) this.write(user, 'todos', id, change);
				this.observed.push({ user, commandId });
				entry.state = 'atomic';
			});
			if (!this.lags) this.project();
			const { mutationField } = artifact;
			return record(entry.state === 'atomic' ? 'atomic' : 'succeeded_pending_projection', (operationHash) => {
				const request = { commandId, mutationField, operationHash, variables: { input } };
				const { data, extensions } = eventualResponse(request, this.scope(user), { model: TODO, fields: change });
				Object.assign(extensions.distributed, this.scope(user));
				Object.assign(extensions.distributed.command, {
					state: entry.state,
					observations: entry.state === 'atomic' ? [projectionObservation(request, TODO)] : []
				});
				return { data, extensions };
			});
		}
		const table = this.rows(user).secrets.has(id) ? 'secrets' : 'todos';
		this.write(user, table, id, change);
		this.ran.push({ user, commandId, name, input });
		const { incarnation, revision } = this.rows(user)[table].get(id);
		return record('atomic', (asked) => ({
			data: { [artifact.mutationField]: input },
			...this.envelope(user, asked, {
				commandId,
				causationId: `cause:${commandId}`,
				state: 'atomic',
				consistency: 'atomic',
				expects: [],
				records: [
					{
						model: 'Todo',
						scopeToken: `record:${user}:${table}:${id}`,
						incarnation: String(incarnation),
						revision: String(revision),
						tombstone: false
					}
				]
			})
		}));
	}
}

export class CommandWorld extends World {
	/** Whether the answer to this request is lost, after the server did what it asks. */
	silences = () => false;
	/** What something before the service answers in place of it. */
	answers = () => undefined;
	/** With which status a command is answered. */
	status = 200;
	/** Whether the code of the commands can be loaded, now or later. */
	loads = () => true;

	constructor() {
		super();
		this.service = new CommandService(() => this.profile.now());
	}
}

/**
 * A page of the real client with the commands of the service. `sent` is every command
 * and every question for one that left it. `issue` runs one and notes its `outcomes`:
 * the value, or the code of the error. With `late` the page has no commands until it
 * calls what that is given, and its commands go `through` a transport of its own. With
 * `eager` it has their code from the start, and `world.loads` says nothing.
 */
export function commandPage(
	world,
	{ user = userOf(world.session), offline = {}, session, random, missing, build, lifecycle, late, eager = false, enough, through = (transport) => transport } = {}
) {
	const { service } = world;
	const { contract } = service;
	const artifacts = commandsOf(contract, build);
	const names = Object.keys(artifacts);
	const sent = [];
	const lost = () => {
		throw new TypeError('Failed to fetch');
	};
	let runtime;
	const made = clientPage(world, {
		session,
		random,
		missing,
		enough,
		createCommands: (replica, transport, options) => {
			const status = {
				name: 'Status',
				document: 'query Status($commandId: ID!) { commandStatus(commandId: $commandId) { state } }',
				operationHash: STATUS,
				protocol: { ...artifacts['todo.create'].protocol, operation: STATUS }
			};
			const given = { ...options, pureFunctions, ...(lifecycle === undefined ? {} : { lifecycle }) };
			const lazily = () => createLazyReplicaCommandRuntime(
				replica,
				through(transport),
				{
					commands: Object.fromEntries(
						names.map((name) => [
							name,
							{
								operationHash: artifacts[name].operationHash,
								hasInput: true,
								inputDefaults: artifacts[name].inputDefaults?.defaults
							}
						])
					),
					status
				},
				async () => ((await world.loads()) ? { entries: artifacts } : lost()),
				given
			);
			const create = () => (runtime = eager
				? createReplicaCommandRuntime(replica, through(transport), artifacts, { ...given, status })
				: lazily());
			return late === undefined ? create() : void late(create);
		},
		answer: (query, { variables, extensions }) => {
			const name = names.find((known) => query === `Client_${known.replace('.', '_')}`);
			const { page } = made;
			const command = name !== undefined || query === 'Status';
			if (command) {
				const { commandId, input } = variables;
				sent.push({ name: name ?? 'status', commandId, input, session: world.session, at: world.profile.clock.now() });
			}
			return world.profile.work(async () => {
				for (let turns = world.transit('there'); turns > 0; turns -= 1) await macrotask();
				if (!world.online || world.loses(query)) lost();
				const answer = () => {
					if (world.session === null) return undefined;
					if (world.failing) return new Response('{}', { status: 503 });
					const instead = world.answers(query);
					if (instead !== undefined) return instead;
					if (page.schema !== service.schema) {
						return Response.json({ errors: [{ message: 'of another version' }] });
					}
					if (!command) return Response.json(service.answer(world.session, query));
					if (name === undefined) {
						return Response.json(service.status(world.session, variables.commandId));
					}
					const { operationHash } = artifacts[name];
					const expected = extensions?.distributed?.cacheScope;
					const answered = service.command(world.session, name, variables, operationHash, expected);
					if (answered === undefined) lost();
					return Response.json(answered, { status: world.status });
				};
				const response = answer();
				const silenced = world.silences(query, variables);
				for (let turns = world.transit('back'); turns > 0; turns -= 1) await macrotask();
				if (silenced) lost();
				return response;
			});
		}
	});
	const { page, client } = made;
	const outcomes = new Map();
	const issue = (name, input, options) => {
		const call = name
			.split('.')
			.reduce((commands, part) => commands[part], (runtime ?? client).commands)(input, options);
		outcomes.set(call.commandId, 'pending');
		call.then(
			({ result }) => outcomes.set(call.commandId, result),
			(error) => outcomes.set(call.commandId, error.code ?? error)
		);
		return call;
	};
	Object.assign(page, { user, contract, client, sent, issue, outcomes, runtime: () => runtime, sockets: made.sockets });
	if (offline !== false) page.openOffline(user, offline);
	return page;
}

/** The commands on the disk, as they are there. */
export const kept = (world) => world.profile.raw('distributed-offline:', 'commands');

/** The databases that a page opens from now on are there `page.slow` ms after they were opened. */
export function slowly(page, clock) {
	const { indexedDB } = page.tab;
	page.tab.indexedDB = {
		...indexedDB,
		open: (...of) => {
			const request = indexedDB.open(...of);
			const late = {
				get result() {
					return request.result;
				},
				get error() {
					return request.error;
				}
			};
			const { slow } = page;
			request.onupgradeneeded = () => late.onupgradeneeded?.();
			request.onerror = () => late.onerror?.();
			request.onsuccess = () => void (slow > 0 ? clock.setTimeout(() => late.onsuccess(), slow) : late.onsuccess());
			return late;
		}
	};
}
