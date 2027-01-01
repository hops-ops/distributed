/**
 * The world of the offline tests with commands: a service that runs them under a
 * ledger, as `execute_typed_command` does (`src/microsvc/service/routes/execute.rs`),
 * and pages of the real client that issue them. A title is what a command made
 * it, so a row says whose command it came from.
 */
import { createHash } from 'node:crypto';
import { canonicalJson } from '../../dist/lib/canonical-json.js';
import { createLazyReplicaCommandRuntime } from '../../dist/replica/lazy.js';
import { macrotask } from './fake-browser.mjs';
import { clientPage } from './offline-client.mjs';
import { HOUR, Service, World } from './offline-world.mjs';
import { COMMAND_SCHEMA_HASH, commandArtifact } from './replica-commands.mjs';

/** How long the ledger repeats an answer (`erased.rs`). */
export const REPLAYS_MS = 30 * 24 * HOUR;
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
	/** What was recorded of each command, by its user and id. */
	ledger = new Map();
	/** Every command that took effect, in order. */
	ran = [];
	/** What a command is answered with, and nothing is recorded, unless this is `undefined`. */
	fails = () => undefined;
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
		const state = this.#recorded(user, commandId)?.state ?? 'unknown';
		const known = { commandId, causationId: `cause:${commandId}`, consistency: 'atomic', expects: [] };
		return {
			data: { commandStatus: { state } },
			...this.envelope(
				user,
				STATUS,
				['unknown', 'expired'].includes(state) ? undefined : { ...known, state }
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
		const failure = this.fails(name, input);
		if (failure !== undefined) return refuse(failure);
		const held = this.ledger.get(`${user}/${commandId}`);
		if (held !== undefined) {
			const same = held.contract === this.contract && held.input === canonicalJson(input);
			if (!same) return refuse('COMMAND_ID_REUSE');
			return this.#recorded(user, commandId).answer?.(operation) ?? refuse('COMMAND_EXPIRED');
		}
		// Repeated in the envelope of whoever asks again.
		const record = (state, answer) => {
			this.ledger.set(`${user}/${commandId}`, {
				state,
				answer,
				contract: this.contract,
				input: canonicalJson(input),
				at: this.#now()
			});
			return answer(operation);
		};
		const { id, ...change } = input;
		const reject = (code, message) =>
			record('rejected', (asked) => this.error(user, asked, code, message));
		if (/refuse/.test(change.title)) return reject('REJECTED', 'not this one');
		const own = /unfit: (\w+)/.exec(change.title);
		if (own !== null) return reject(own[1], 'unfit');
		const table = name === 'secret.write' ? 'secrets' : 'todos';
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
	/** Whether the code of the commands can be loaded. */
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
 * calls what that is given.
 */
export function commandPage(
	world,
	{ user = world.session, offline = {}, session, random, missing, build, lifecycle, late } = {}
) {
	const { service } = world;
	const { contract } = service;
	const artifacts = commandsOf(contract, build);
	const names = Object.keys(artifacts);
	const sent = [];
	const lost = () => {
		throw new TypeError('Failed to fetch');
	};
	const made = clientPage(world, {
		session,
		random,
		missing,
		createCommands: (replica, transport, options) => {
			const create = () => createLazyReplicaCommandRuntime(
				replica,
				transport,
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
					status: {
						name: 'Status',
						document: 'query Status($commandId: ID!) { commandStatus(commandId: $commandId) { state } }',
						operationHash: STATUS,
						protocol: { ...artifacts['todo.create'].protocol, operation: STATUS }
					}
				},
				async () => (world.loads() ? { entries: artifacts } : lost()),
				{ ...options, pureFunctions, ...(lifecycle === undefined ? {} : { lifecycle }) }
			);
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
			.reduce((commands, part) => commands[part], client.commands)(input, options);
		outcomes.set(call.commandId, 'pending');
		call.then(
			({ result }) => outcomes.set(call.commandId, result),
			(error) => outcomes.set(call.commandId, error.code ?? error)
		);
		return call;
	};
	Object.assign(page, { user, contract, client, sent, issue, outcomes, sockets: made.sockets });
	if (offline !== false) page.openOffline(user, offline);
	return page;
}

/** The commands on the disk, as they are there. */
export const kept = (world) => world.profile.raw('distributed-offline:', 'commands');
