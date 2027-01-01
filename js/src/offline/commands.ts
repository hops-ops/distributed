import { backoffDelay } from '../lib/backoff.js';
import { reportUnhandledError } from '../lib/report.js';
import {
	parseGraphqlResponseExtensions,
	type DistributedProtocolEnvelope
} from '../protocol.js';
import { ReplicaCommandRuntimeError } from '../replica/command-runtime/errors.js';
import { waitForCommandOperation } from '../replica/command-runtime/lib/util.js';
import type {
	ReplicaCommandCaller,
	ReplicaCommandQueue,
	ReplicaCommandSend,
	ReplicaCommandTransport,
	ReplicaCommandTransportRequest,
	ReplicaCommandTransportResult
} from '../replica/command-runtime/types.js';
import { ReplicaCommandContractError } from '../replica/commands/errors.js';
import type { ReplicaPreparedCommand } from '../replica/commands/types.js';
import { LIVE_FAILURE_RETRY_JITTER } from '../replica/distributed-replica/constants.js';
import { sameScope } from '../replica/distributed-replica/hydration.js';
import type { ReplicaRevalidationPlan } from '../replica/types.js';
import type { KeptCommand, OfflineBrowser } from './database.js';

/** When the store asks for a query, or sends a command, that got no answer that counts. */
export const ASK_AGAIN = { baseMs: 2_000, maxMs: 60_000, jitter: LIVE_FAILURE_RETRY_JITTER };

/** What the queue needs of its store. */
type QueueHost = Readonly<{
	browser: OfflineBrowser;
	/** Of the lock: one page of all that share the database sends. */
	name: string;
	random: () => number;
	/** The kept commands were read; until then, and no longer, a new one waits. */
	opened: Promise<void>;
	isOpen(): boolean;
	/** Whether a command that touches these tables is to be kept. */
	keeps(tables: readonly string[]): boolean;
	/** The server has named the user of the store to this page. */
	named(): boolean;
	/** Or it has not been reached: in any case commands can be prepared for that user. */
	authorized(): boolean;
	caller(): ReplicaCommandCaller | undefined;
	/** The rights of this session are others than the page knows. */
	outdated(): void;
	refetch(plan: ReplicaRevalidationPlan): void;
	/* The database. Each of these yields `undefined` if the store ends. */
	keep(command: Omit<KeptCommand, 'order' | 'user'>): Promise<true | undefined>;
	take(sends: (commandId: string) => boolean): Promise<readonly KeptCommand[] | undefined>;
	settle(
		commandId: string,
		how?: Readonly<{ unsent?: boolean; refused?: string }>
	): Promise<boolean | undefined>;
	/** Tell the other pages. */
	tell(message: 'look' | CommandOutcome): void;
}>;

/** Why a command has left the queue, or is left to its user. */
export type CommandOutcome = Readonly<{ commandId: string }> &
	(
		| Readonly<{ result: ReplicaCommandTransportResult }>
		| Readonly<{
				code: 'REPLICA_COMMAND_REJECTED' | 'REPLICA_COMMAND_TRANSPORT_AMBIGUOUS';
				message: string;
				refused?: boolean;
		  }>
	);

/** A command while it is prepared: its prediction is shown, and it can be sent. */
type Wire = Readonly<{
	send: ReplicaCommandSend;
	request: ReplicaCommandTransportRequest;
	plan: ReplicaRevalidationPlan;
	resolve(result: ReplicaCommandTransportResult): void;
	reject(error: unknown): void;
}>;

type Entry = {
	readonly id: string;
	input: unknown;
	/** Prepares it, and settles once it was answered or can wait no longer. */
	run: (input: unknown) => Promise<unknown>;
	/** Who issued it on this page, and waits. */
	caller:
		| Readonly<{
				signal?: AbortSignal;
				resolve(receipt: never): void;
				reject(error: unknown): void;
		  }>
		| undefined;
	/** The `#doubts` there were when it was issued, here. */
	readonly since: number | undefined;
	/** The `#round` it was prepared in, while that lasts. */
	round: number | undefined;
	name: string | undefined;
	/** Whether it is on the disk, once that is known; `undefined`: not to be kept. */
	kept: Promise<boolean> | undefined;
	onDisk: boolean;
	wire: Wire | undefined;
	/** It could not be prepared: not before the pause ends. */
	rests: boolean;
	/** It was answered: nothing prepares it again. */
	over: boolean;
	/** Another page had the answer, so it tells of a failure that nobody waits for. */
	heard: boolean;
	/** What to ask for again once it has ended: its answer may be an old one. */
	refetch: ReplicaRevalidationPlan | undefined;
};

/**
 * The commands that are kept until the server has recorded an answer to them.
 * `index.ts` states the rules.
 *
 * Each is on the disk before it is sent, and sent when it is the first there. The
 * ledger of the server runs a command id once, and repeats its answer, so to send
 * one again is always safe, and the way to learn what became of it.
 *
 * While a command waits, the command runtime holds it as one that it is about to
 * send (`keep`). If its preparation ends before it is answered, for the authority
 * ended under which it was prepared, it is prepared again (`prepare`), from the call
 * the page made or, after a reload, from the disk.
 */
export class CommandQueue implements ReplicaCommandQueue {
	readonly #host: QueueHost;
	/** In the order of issue, as far as this page knows. */
	readonly #entries = new Map<string, Entry>();
	/** Those this page has told of: it has their answer, or their user has to decide. */
	readonly #told = new Map<string, 'answered' | 'refused'>();
	/** Raised as the authority ends under which commands were prepared. */
	#round = 0;
	/** Raised whenever the session may have become another's. */
	#doubts = 0;
	/** Which pause is next, and the one that runs: nothing is sent meanwhile. */
	#pause = 1;
	#timer: ReturnType<typeof setTimeout> | undefined;
	#passing = false;
	#woken = false;
	#closed = false;

	constructor(host: QueueHost) {
		this.#host = host;
	}

	/* What the command runtime asks. */

	async issue<T>(
		{ commandId: id, signal }: Readonly<{ commandId: string; signal?: AbortSignal }>,
		input: unknown,
		run: (input: unknown) => Promise<T>
	): Promise<T> {
		if (!this.#host.isOpen()) await this.#host.opened;
		// Of one that is kept this is the call that prepares it, or else as without a store.
		if (this.#closed || this.#entries.has(id)) return run(input);
		return new Promise<T>((resolve, reject) => {
			this.#attempt(this.#enter(id, input, run, { signal, resolve, reject }));
		});
	}

	keep(
		{ commandId, name, input, revalidation: plan }: ReplicaPreparedCommand<unknown, unknown>,
		send: ReplicaCommandSend
	): ReplicaCommandTransport['dispatch'] | undefined {
		const entry = this.#entries.get(commandId);
		if (entry?.round === undefined) return undefined;
		if (entry.kept === undefined) {
			if (this.#closed || !this.#host.keeps(plan.dependencies)) return undefined;
			Object.assign(entry, { name, input });
			entry.kept = this.#store(entry);
		}
		return async (request, onWire) => {
			// Until it is answered the prediction can be taken back.
			onWire?.('waiting');
			if (!(await entry.kept)) {
				await send.ready;
				return send.dispatch(request, onWire);
			}
			if (this.#closed || entry.over) throw pending(commandId);
			request.signal?.throwIfAborted();
			return new Promise((resolve, reject) => {
				entry.wire = { send, request, plan, resolve, reject };
				this.wake();
			});
		};
	}

	/* What the store tells. */

	/** All commands of the user that are on the disk. */
	adopt(commands: readonly KeptCommand[]): void {
		if (this.#closed) return;
		const there = new Set(commands.map(({ commandId }) => commandId));
		for (const { commandId: id, name, input, refused } of commands) {
			const entry = this.#entries.get(id);
			const told = this.#told.get(id);
			if (refused === undefined) {
				// One that was refused is there again if its user has decided so.
				if (entry === undefined && told !== 'answered') this.#restore(id, name, input);
				continue;
			}
			const outcome = { commandId: id, message: refused, refused: true } as const;
			// Another page has found that out just now, or it is so from an earlier visit.
			if (entry !== undefined) this.heard({ ...outcome, code: 'REPLICA_COMMAND_REJECTED' });
			else if (told !== 'refused') {
				this.#answer(this.#restore(id, name, input), {
					...outcome,
					code: 'REPLICA_COMMAND_REJECTED'
				});
			}
		}
		for (const entry of this.#entries.values()) {
			if (!entry.onDisk || entry.over || there.has(entry.id)) continue;
			// Another page had its answer, or its caller there gave it up, and this page
			// has not heard of it. Who waits here gets the answer: the server repeats it.
			if (entry.caller !== undefined) void this.#store(entry);
			else {
				Object.assign(entry, { heard: true, refetch: entry.wire?.plan });
				this.#answer(entry, {
					commandId: entry.id,
					code: 'REPLICA_COMMAND_TRANSPORT_AMBIGUOUS',
					message: 'answered to another page'
				});
			}
		}
		this.prepare();
	}

	/** Another page has an answer. */
	heard(outcome: CommandOutcome): void {
		const entry = this.#entries.get(outcome.commandId);
		// One that is not prepared for this answer is sent again, and gets its own.
		if (entry?.wire === undefined || entry.over) return;
		if ('result' in outcome) {
			const { send, request } = entry.wire;
			const envelope = this.#envelope(outcome.result, send);
			if (envelope?.operation !== request.operationHash) return;
		}
		entry.heard = true;
		this.#answer(entry, outcome);
	}

	/** Prepare, in order, what is not: to show its prediction, and to have it sent. */
	prepare(): void {
		if (this.#closed || !this.#host.authorized()) return;
		const entries = [...this.#entries.values()].filter(({ over }) => !over);
		// The preparations of an earlier round are about to end.
		if (entries.some(({ round }) => round !== undefined && round !== this.#round)) return;
		for (const entry of entries) {
			if (entry.round === undefined && !entry.rests) this.#attempt(entry);
		}
	}

	/** The authority has ended under which commands were prepared. */
	restart(): void {
		this.#round += 1;
	}

	/** The session may have become another's. */
	doubt(): void {
		this.#doubts += 1;
	}

	/** There is a network again. */
	online(): void {
		this.#host.browser.clearTimeout(this.#timer);
		this.#pause = 1;
		this.#rested();
	}

	/** This page may be about to end: others send what it leaves. */
	leave(): void {
		if (this.#entries.size > 0) this.#host.tell('look');
	}

	/** Stop. Who waits for a command that is on the disk is to be told by the store. */
	close(): Map<string, (error: unknown) => void> {
		this.#closed = true;
		this.#host.browser.clearTimeout(this.#timer);
		const waiting = new Map<string, (error: unknown) => void>();
		for (const entry of this.#entries.values()) {
			if (entry.over || !(entry.onDisk || entry.wire !== undefined)) continue;
			if (entry.caller !== undefined) waiting.set(entry.id, entry.caller.reject);
			entry.caller = undefined;
			entry.wire?.reject(pending(entry.id));
		}
		return waiting;
	}

	/* One command. */

	#enter(
		id: string,
		input: unknown,
		run: Entry['run'],
		caller?: Entry['caller']
	): Entry {
		const entry: Entry = {
			id,
			input,
			run,
			caller,
			since: caller === undefined ? undefined : this.#doubts,
			round: undefined,
			name: undefined,
			kept: undefined,
			onDisk: false,
			wire: undefined,
			rests: false,
			over: false,
			heard: false,
			refetch: undefined
		};
		this.#entries.set(id, entry);
		return entry;
	}

	/** One that is on the disk, and that nobody here waits for. */
	#restore(id: string, name: string, input: unknown): Entry {
		const entry = this.#enter(id, input, async (kept) => {
			const caller = this.#host.caller();
			if (caller === undefined) throw new ReplicaCommandRuntimeError('REPLICA_COMMAND_DISPOSED');
			return caller.call(name, kept, id);
		});
		return Object.assign(entry, { name, kept: Promise.resolve(true), onDisk: true });
	}

	async #store(entry: Entry): Promise<boolean> {
		const { id: commandId, name, input } = entry;
		const command = { commandId, name: name!, ...(input === undefined ? {} : { input }) };
		if (!(await this.#host.keep(command))) return false;
		entry.onDisk = true;
		// Nothing is sent from here at the moment; maybe another page does.
		if (this.#timer !== undefined) this.#host.tell('look');
		else this.wake();
		return true;
	}

	#attempt(entry: Entry): void {
		entry.round = this.#round;
		entry.run(entry.input).then(
			(receipt) => {
				entry.caller?.resolve(receipt as never);
				this.#end(entry);
			},
			(error: unknown) => this.#stopped(entry, error)
		);
	}

	/** A preparation has ended without a receipt. */
	async #stopped(entry: Entry, error: unknown): Promise<void> {
		entry.wire = undefined;
		const kept = await entry.kept;
		const aborted = entry.caller?.signal?.aborted === true;
		const ended = entry.round !== this.#round;
		entry.round = undefined;
		if (
			!kept ||
			entry.over ||
			this.#closed ||
			errorCode(error) === 'REPLICA_COMMAND_DISPOSED' ||
			(aborted && (await this.#host.settle(entry.id, { unsent: true })))
		) {
			if (entry.caller !== undefined) entry.caller.reject(error);
			else if (entry.over && !entry.heard) reportUnhandledError(error);
			return this.#end(entry);
		}
		if (aborted) {
			// The server may have it, so it stays, and nobody waits for it.
			entry.caller!.reject(pending(entry.id));
			this.#restore(entry.id, entry.name!, entry.input);
		} else if (errorCode(error) === 'REPLICA_COMMAND_INPUT_INVALID') {
			// There is no such command any more, or it takes another input.
			this.#leaveToUser(entry, (error as Error).message);
			return this.#stopped(entry, error);
		} else if (!ended) {
			entry.rests = true;
			this.#rest();
		}
		this.prepare();
	}

	#end(entry: Entry): void {
		this.#entries.delete(entry.id);
		if (entry.refetch !== undefined) this.#host.refetch(entry.refetch);
		this.prepare();
	}

	#leaveToUser(entry: Entry, message: string): void {
		entry.over = true;
		// Whoever reads the disk before it is done finds one that is still to be sent.
		this.#told.set(entry.id, 'answered');
		void this.#host.settle(entry.id, { refused: message }).then(() => {
			this.#told.set(entry.id, 'refused');
			this.#host.tell('look');
		});
	}

	/** Have the command runtime end it, as if it had sent it just now. */
	#answer(entry: Entry, outcome: CommandOutcome): void {
		entry.over = true;
		this.#told.set(entry.id, 'refused' in outcome ? 'refused' : 'answered');
		if ('result' in outcome) return entry.wire!.resolve(outcome.result);
		const error = new ReplicaCommandRuntimeError(outcome.code, {
			commandId: entry.id,
			cause: new Error(outcome.message)
		});
		if (entry.wire !== undefined) entry.wire.reject(error);
		else if (entry.round === undefined) void this.#stopped(entry, error);
	}

	/* The queue. */

	/** Send what there is, unless a pause runs: then that is for its end. */
	wake(): void {
		if (this.#closed || this.#timer !== undefined) return;
		this.#woken = true;
		if (this.#passing) return;
		this.#passing = true;
		const { browser, name } = this.#host;
		const pass = (): Promise<void> => this.#pass();
		Promise.resolve(browser.navigator?.locks?.request(name, pass) ?? pass())
			.catch(() => this.#rest())
			.finally(() => {
				this.#passing = false;
				if (this.#woken) this.wake();
			});
	}

	/** No page sends anything else meanwhile, where the browser has locks. */
	async #pass(): Promise<void> {
		// Whether the server has confirmed since the last doubt whose session this is.
		let confirmed = false;
		const fresh = ({ since }: Entry): boolean => since === this.#doubts && this.#host.named();
		while (!this.#closed && this.#timer === undefined) {
			this.#woken = false;
			let taken: Wire | undefined;
			const commands = await this.#host.take((id) => {
				const entry = this.#entries.get(id);
				if (entry?.wire !== undefined && (confirmed || fresh(entry))) taken = entry.wire;
				return taken !== undefined;
			});
			if (commands === undefined) return;
			this.adopt(commands);
			const first = commands.find(({ refused }) => refused === undefined);
			const entry = first && this.#entries.get(first.commandId);
			// Nothing is left, or it is being prepared, and wakes the queue then.
			if (entry?.wire === undefined) return;
			if (taken === undefined) {
				if (confirmed || !(await this.#confirm(entry.wire))) return this.#rest();
				confirmed = true;
			} else if (!(await this.#send(entry, taken, first!.sent === true))) {
				return this.#rest();
			}
		}
	}

	/** Nothing but time, and the browser that says there is a network, ends this. */
	#rest(): void {
		if (this.#closed || this.#timer !== undefined) return;
		const { browser, random } = this.#host;
		this.#doubts += 1;
		const pause = backoffDelay(this.#pause, { ...ASK_AGAIN, random });
		this.#timer = browser.setTimeout(() => this.#rested(), pause);
		this.#pause += 1;
		this.#host.tell('look');
	}

	#rested(): void {
		this.#timer = undefined;
		for (const entry of this.#entries.values()) entry.rests = false;
		this.prepare();
		this.wake();
	}

	/** Whether the session is the one that the command was prepared for. */
	async #confirm({ send, request }: Wire): Promise<boolean> {
		try {
			const result = await waitForCommandOperation(send.status(), request.signal);
			return this.#envelope(result, send) !== undefined;
		} catch {
			return false;
		}
	}

	/** Send a command. Yields whether it has left the queue. */
	async #send(entry: Entry, wire: Wire, before: boolean): Promise<boolean> {
		let outcome: CommandOutcome | undefined;
		try {
			const { send, request } = wire;
			await waitForCommandOperation(send.ready, request.signal);
			const sending = send.dispatch(request, (state) => {
				if (state === 'waiting') return;
				request.signal?.throwIfAborted();
				send.assertDispatchOpen();
			});
			const result = await waitForCommandOperation(sending, request.signal);
			outcome = await this.#judge(entry.id, wire, result);
		} catch {
			// It got no answer, and nobody knows whether it has arrived.
		}
		if (outcome === undefined || this.#closed) return false;
		this.#pause = 1;
		if (before || !('result' in outcome)) entry.refetch = wire.plan;
		this.#answer(entry, outcome);
		if ('refused' in outcome) this.#leaveToUser(entry, outcome.message);
		else {
			// In this order: whoever finds it gone should know why.
			this.#host.tell(outcome);
			void this.#host.settle(entry.id);
		}
		return true;
	}

	/**
	 * What an answer says of the command, or `undefined` if the server has recorded
	 * nothing: it is sent again then. Only what stands in an answer of this session
	 * counts, not what a proxy or a page of another version says.
	 */
	async #judge(
		commandId: string,
		{ send }: Wire,
		result: ReplicaCommandTransportResult
	): Promise<CommandOutcome | undefined> {
		const errors = result.errors ?? [];
		const code = errors[0]?.extensions?.code;
		const message = errors[0]?.message ?? '';
		if (result.status === 409 && code === 'CLIENT_UPDATE_REQUIRED') send.updateRequired();
		const envelope = this.#envelope(result, send);
		if (envelope === undefined) return undefined;
		const { command } = envelope;
		if (command !== undefined) {
			if (command.commandId !== commandId) return undefined;
			if (command.state === 'unknown' || command.state === 'in_progress') return undefined;
			return { commandId, result };
		}
		if (errors.length > 0 && errors.every(({ extensions }) => extensions?.code === 'REJECTED')) {
			return { commandId, result };
		}
		switch (code) {
			// It has one under this id, and does not say which: it is too old, or from
			// before the contract of the command changed.
			case 'COMMAND_ID_REUSE':
			case 'COMMAND_EXPIRED':
				return { commandId, code: 'REPLICA_COMMAND_TRANSPORT_AMBIGUOUS', message };
			// The user lacks the role for it.
			case 'FORBIDDEN':
				return { commandId, code: 'REPLICA_COMMAND_REJECTED', message, refused: true };
			// The command itself may have said so, which is recorded, or what comes before it.
			case 'BAD_REQUEST':
			case 'NOT_FOUND':
			case 'UNAUTHORIZED': {
				const recorded = this.#envelope(await send.status(), send);
				if (recorded === undefined) return undefined;
				if (recorded.command?.state === 'rejected') {
					return { commandId, code: 'REPLICA_COMMAND_REJECTED', message };
				}
				if (code === 'UNAUTHORIZED') return undefined;
				return { commandId, code: 'REPLICA_COMMAND_REJECTED', message, refused: true };
			}
		}
		return undefined;
	}

	/** Of an answer to the session that the command was prepared for. */
	#envelope(
		{ status, extensions }: ReplicaCommandTransportResult,
		{ scope }: ReplicaCommandSend
	): DistributedProtocolEnvelope | undefined {
		if (!(status >= 200 && status < 300)) return undefined;
		const distributed = parseGraphqlResponseExtensions(extensions)?.distributed;
		if (distributed === undefined || sameScope(distributed, scope)) return distributed;
		this.#host.outdated();
		return undefined;
	}
}

function pending(commandId: string): ReplicaCommandRuntimeError {
	return new ReplicaCommandRuntimeError('REPLICA_COMMAND_OUTCOME_PENDING', { commandId });
}

function errorCode(error: unknown): string | undefined {
	return error instanceof ReplicaCommandRuntimeError || error instanceof ReplicaCommandContractError
		? error.code
		: undefined;
}
