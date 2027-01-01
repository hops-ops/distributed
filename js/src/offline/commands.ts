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
import type { KeptCommand, OfflineBrowser, OfflineDatabase } from './database.js';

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
	/** That of the store which the replica has now. */
	current(): ReplicaCommandQueue | undefined;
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
	/** Have the copy hold what the replica takes in by then. */
	save(): Promise<unknown>;
	/*
	 * The database. Each of these yields `undefined` if the store ends. One that was called
	 * before that is done all the same, unless the epoch is another.
	 */
	keep(
		command: Omit<KeptCommand, 'order' | 'user'> & Partial<Pick<KeptCommand, 'order'>>
	): Promise<number | undefined>;
	take(sends: (command: KeptCommand) => boolean): Promise<readonly KeptCommand[] | undefined>;
	settle(
		order: number,
		how: Parameters<OfflineDatabase['settle']>[1]
	): Promise<boolean | undefined>;
	/** Tell the other pages. */
	tell(message: 'look' | CommandOutcome): void;
}>;

/** Why a command has left the queue, or is left to its user. */
export type CommandOutcome = Readonly<{ commandId: string }> &
	(Readonly<{ result: ReplicaCommandTransportResult }> | Failure);

/** `ran`: nobody can tell that it did not. `refused`: its user has to decide. */
type Failure = Readonly<{ message: string; ran: boolean; refused: boolean }>;

/** Who waits for a command as the store ends, and whether the disk is known to have it. */
export type Waiting = Map<string, Readonly<{ reject(error: unknown): void; kept: boolean }>>;

/** A command while it is prepared: its prediction is shown, and it can be sent. */
type Wire = Readonly<{
	send: Required<ReplicaCommandSend>;
	request: ReplicaCommandTransportRequest;
	plan: ReplicaRevalidationPlan;
	resolve(result: ReplicaCommandTransportResult): void;
	reject(error: unknown): void;
}>;

type Entry = {
	readonly id: string;
	input: unknown;
	/** Prepares it, and settles once it was answered or can wait no longer. */
	run: (input: unknown, signal: AbortSignal) => Promise<unknown>;
	/** Ends that, if it is not to be sent any more. */
	readonly stop: AbortController;
	/** Another attempt than the one under way, if one is, may have reached the server. */
	sent: boolean;
	/** Who issued it on this page, and waits. */
	caller:
		| Readonly<{ resolve(receipt: never): void; reject(error: unknown): void }>
		| undefined;
	/** The `#doubts` there were when it was issued, here. */
	since: number | undefined;
	/** The `#round` it was prepared in, while that lasts. */
	round: number | undefined;
	name: string | undefined;
	/** Whether it is on the disk, once that is known; `undefined`: not to be kept. */
	kept: Promise<boolean> | undefined;
	/** Its place there, once it has one. */
	order: number | undefined;
	wire: Wire | undefined;
	/** It could not be prepared: not before the pause ends. */
	rests: boolean;
	/** It was answered: nothing prepares it again. */
	over: boolean;
	/** Another page had the answer, so it tells of a failure that nobody waits for. */
	heard: boolean;
	/** What to ask for again once it has ended: its answer may be an old one. */
	refetch: ReplicaRevalidationPlan | undefined;
	/** Another one that has its id on the disk by now, for when this one has ended. */
	next: KeptCommand | undefined;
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
	/**
	 * Those this page has told of, as long as they may be on the disk. It deletes what it
	 * has `answered`; of what it has `heard` another page does, unless that has ended.
	 */
	readonly #told = new Map<string, 'answered' | 'heard' | 'refused'>();
	/** What is to be asked for again, by the name of the command, and when that is next. */
	readonly #stale = new Map<string, ReplicaRevalidationPlan>();
	#asking: ReturnType<typeof setTimeout> | undefined;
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
	/** The disk has failed, and has no command of this page: they are sent as without a store. */
	#free = false;

	constructor(host: QueueHost) {
		this.#host = host;
	}

	/* What the command runtime asks. */

	async issue<T>(
		{ commandId: id, signal }: Readonly<{ commandId: string; signal?: AbortSignal }>,
		input: unknown,
		run: (input: unknown, signal?: AbortSignal) => Promise<T>
	): Promise<T> {
		const ended = this.#closed;
		if (!this.#host.isOpen()) await this.#host.opened;
		const current = this.#host.current();
		// Another store has taken the place of this one meanwhile.
		if (this.#closed && current !== undefined && current !== this) {
			return current.issue({ commandId: id, ...(signal === undefined ? {} : { signal }) }, input, run);
		}
		// Of one that is kept this is the call that prepares it, or else as without a store.
		if (ended || this.#entries.has(id)) return run(input);
		const entry = this.#enter(id, input, run);
		const givesUp = (): void => void this.#giveUp(entry, signal!.reason);
		if (signal?.aborted) givesUp();
		signal?.addEventListener('abort', givesUp);
		return new Promise<T>((resolve, reject) => {
			entry.caller = { resolve, reject };
			entry.since = this.#doubts;
			this.#attempt(entry);
		}).finally(() => signal?.removeEventListener('abort', givesUp));
	}

	keep(
		{ commandId, name, input, revalidation: plan }: ReplicaPreparedCommand<unknown, unknown>,
		send: ReplicaCommandSend
	): ReplicaCommandTransport['dispatch'] | undefined {
		const entry = this.#entries.get(commandId);
		if (entry?.round === undefined) return undefined;
		// Without a question for it nobody could tell whose session it would be sent in.
		const tables = send.status === undefined ? [] : plan.dependencies;
		const keeps = entry.kept !== undefined || this.#host.keeps(tables);
		if (this.#closed) {
			if (!keeps || this.#free) return undefined;
			throw aborted(commandId);
		}
		if (keeps) {
			send.kept();
			if (entry.kept === undefined) {
				Object.assign(entry, { name, input });
				entry.kept = this.#store(entry);
			}
		}
		return async (request, onWire) => {
			// Until it is answered the prediction can be taken back.
			onWire?.('waiting');
			if (!(await entry.kept)) {
				// The store has ended before the disk had it, which may have one that came first.
				if (keeps && !this.#free) throw aborted(commandId);
				await send.unkept;
				const doubts = this.#doubts;
				await send.ready;
				// It has waited for those that are kept: whose session is it now?
				if (doubts !== this.#doubts) throw aborted(commandId);
				onWire?.('sending');
				return send.dispatch(request, onWire);
			}
			if (this.#closed || entry.over) throw pending(commandId);
			request.signal?.throwIfAborted();
			return new Promise((resolve, reject) => {
				entry.wire = { send: send as Wire['send'], request, plan, resolve, reject };
				this.wake();
			});
		};
	}

	/* What the store tells. */

	/** All commands of the user that are on the disk. */
	adopt(commands: readonly KeptCommand[]): void {
		if (this.#closed) return;
		const there = new Map(commands.map((command) => [command.commandId, command]));
		for (const command of commands) {
			const { commandId, order, sent, refused } = command;
			const entry = this.#entries.get(commandId);
			const told = this.#told.get(commandId);
			if (refused === undefined) {
				if (entry !== undefined || told === 'answered') continue;
				// The page that had its answer has ended before it could delete it.
				if (told === 'heard') void this.#forget(commandId, order);
				// One that was refused is there again if its user has decided so.
				else this.#restore(command);
				continue;
			}
			const outcome = { commandId, message: refused, ran: sent, refused: true };
			// Another page has found that out just now, or it is so from an earlier visit.
			if (entry !== undefined) {
				this.heard(outcome);
			} else if (told !== 'refused') {
				this.#told.set(commandId, 'refused');
				this.#answer(this.#restore(command), outcome);
			}
		}
		for (const [commandId, told] of this.#told) {
			if (told === 'heard' && !there.has(commandId)) this.#told.delete(commandId);
		}
		for (const entry of this.#entries.values()) {
			const { id, order } = entry;
			const now = there.get(id);
			if (order === undefined || entry.over || now?.order === order) continue;
			// Another page had its answer, or its caller there gave it up, and this page
			// has not heard of it. Who waits here gets the answer: the server repeats it.
			if (entry.caller !== undefined && now === undefined) {
				entry.sent = true;
				void this.#store(entry);
			} else {
				Object.assign(entry, { heard: true, refetch: entry.wire?.plan, next: now });
				this.#answer(entry, { message: 'not known to this page', ran: true, refused: false });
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
		this.#told.set(entry.id, 'refused' in outcome && outcome.refused ? 'refused' : 'heard');
		this.#answer(entry, outcome);
		void this.#host.save();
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

	/** Stop. Who waits for a command that the disk has, or is about to, the store tells. */
	close(failed: boolean): Waiting {
		const waiting: Waiting = new Map();
		if (this.#closed) return waiting;
		this.#closed = true;
		this.doubt();
		this.#host.browser.clearTimeout(this.#timer);
		const entries = [...this.#entries.values()].filter(({ over }) => !over);
		this.#free = failed && entries.every(({ order }) => order === undefined);
		// Nobody needs to hear of these once more. But one that was refused may be there again.
		for (const [id, told] of this.#told) {
			if (told !== 'refused') waiting.set(id, { reject: () => undefined, kept: true });
		}
		for (const entry of entries) {
			const { id, caller, order } = entry;
			if (entry.kept === undefined || this.#free) continue;
			if (caller !== undefined) {
				waiting.set(id, { reject: caller.reject, kept: order !== undefined });
			}
			entry.caller = undefined;
			entry.wire?.reject(pending(id));
		}
		return waiting;
	}

	/* One command. */

	#enter(id: string, input: unknown, run: Entry['run']): Entry {
		const entry: Entry = {
			id,
			input,
			run,
			stop: new AbortController(),
			sent: false,
			caller: undefined,
			since: undefined,
			round: undefined,
			name: undefined,
			kept: undefined,
			order: undefined,
			wire: undefined,
			rests: false,
			over: false,
			heard: false,
			refetch: undefined,
			next: undefined
		};
		this.#entries.set(id, entry);
		return entry;
	}

	/** One that is on the disk, and that nobody here waits for. */
	#restore({ commandId, name, input, sent, order }: Omit<KeptCommand, 'user'>): Entry {
		const entry = this.#enter(commandId, input, async (kept) => {
			const caller = this.#host.caller();
			if (caller === undefined) throw new ReplicaCommandRuntimeError('REPLICA_COMMAND_DISPOSED');
			return caller.call(name, kept, commandId);
		});
		return Object.assign(entry, { name, sent, order, kept: Promise.resolve(true) });
	}

	async #store(entry: Entry): Promise<boolean> {
		const { id: commandId, name, input, sent, order } = entry;
		entry.order = await this.#host.keep({
			commandId,
			name: name!,
			sent,
			...(input === undefined ? {} : { input }),
			...(order === undefined ? {} : { order })
		});
		if (entry.order === undefined) return false;
		// Nothing is sent from here at the moment; maybe another page does.
		if (this.#timer !== undefined) this.#host.tell('look');
		this.wake();
		return true;
	}

	#attempt(entry: Entry): void {
		entry.round = this.#round;
		entry.run(entry.input, entry.stop.signal).then(
			(receipt) => {
				entry.caller?.resolve(receipt as never);
				this.#end(entry);
			},
			(error: unknown) => this.#stopped(entry, error)
		);
	}

	/** Its caller waits no longer. One that the server may have stays, and goes on. */
	async #giveUp(entry: Entry, reason: unknown): Promise<void> {
		if (entry.kept === undefined || !(await entry.kept)) return entry.stop.abort(reason);
		const { id, caller, order } = entry;
		// It has an answer, or the store has ended and tells of it.
		if (entry.over || caller === undefined) return;
		entry.caller = undefined;
		if (!(await this.#host.settle(order!, 'unsent'))) return caller.reject(pending(id));
		// Not before it has ended: who hears that may issue another one under its id.
		entry.caller = { ...caller, reject: () => caller.reject(aborted(id)) };
		this.#answer(entry, { message: 'taken back', ran: false, refused: false });
	}

	/** A preparation has ended without a receipt. */
	async #stopped(entry: Entry, error: unknown): Promise<void> {
		entry.wire = undefined;
		const kept = await entry.kept;
		const ended = entry.round !== this.#round;
		// Not before: nothing prepares it again until this is known.
		entry.round = undefined;
		if (!kept || entry.over || this.#closed || errorCode(error) === 'REPLICA_COMMAND_DISPOSED') {
			if (entry.caller !== undefined) entry.caller.reject(error);
			else if (entry.over && !entry.heard) reportUnhandledError(error);
			return this.#end(entry);
		}
		if (errorCode(error) === 'REPLICA_COMMAND_INPUT_INVALID') {
			// There is no such command any more, or it takes another input.
			const { message } = error as Error;
			return this.#refuse(entry, { message, ran: entry.sent, refused: true });
		} else if (!ended) {
			entry.rests = true;
			this.#rest();
		}
		this.prepare();
	}

	#end(entry: Entry): void {
		this.#entries.delete(entry.id);
		if (entry.next !== undefined) this.#restore(entry.next);
		if (entry.refetch !== undefined) this.#stale.set(entry.name!, entry.refetch);
		this.#refetch();
		this.prepare();
		// The queue may have stopped at this one, for it was being prepared.
		if (this.#entries.size > 0) this.wake();
	}

	/**
	 * Ask for what the answers leave in doubt: at once, and while more commands wait, each
	 * of which may leave the same, once a minute.
	 */
	#refetch(): void {
		if (this.#asking !== undefined && this.#entries.size > 0 && !this.#closed) return;
		const { browser, refetch } = this.#host;
		browser.clearTimeout(this.#asking);
		this.#asking = undefined;
		const plans = [...this.#stale.values()];
		if (plans.length === 0) return;
		this.#stale.clear();
		refetch({
			dependencies: plans.flatMap(({ dependencies }) => dependencies),
			models: plans.flatMap(({ models }) => models),
			relationships: plans.flatMap(({ relationships }) => relationships)
		});
		this.#asking = browser.setTimeout(() => {
			this.#asking = undefined;
			this.#refetch();
		}, ASK_AGAIN.maxMs);
	}

	/** Leave it to its user. */
	#refuse(entry: Entry, failure: Failure): void {
		this.#answer(entry, failure);
		// Who reads the disk before this is done finds one that is still to be sent.
		this.#told.set(entry.id, 'answered');
		const { message: refused, ran: sent } = failure;
		void this.#host.settle(entry.order!, { refused, sent }).then(() => {
			this.#told.set(entry.id, 'refused');
			this.#host.tell('look');
		});
	}

	/** Delete one that was answered. If it is there again later, a page needs its answer. */
	async #forget(commandId: string, order: number): Promise<void> {
		this.#told.set(commandId, 'answered');
		await this.#host.settle(order, 'answered');
		this.#told.delete(commandId);
		this.wake();
	}

	/** Have the command runtime end it, as if it had sent it just now. */
	#answer(entry: Entry, outcome: CommandOutcome | Failure): void {
		entry.over = true;
		if ('result' in outcome) return entry.wire!.resolve(outcome.result);
		const error = new ReplicaCommandRuntimeError(
			outcome.ran ? 'REPLICA_COMMAND_TRANSPORT_AMBIGUOUS' : 'REPLICA_COMMAND_REJECTED',
			{ commandId: entry.id, cause: new Error(outcome.message) }
		);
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
		// The `#doubts` there were when the server has confirmed whose session this is.
		let confirmed: number | undefined;
		const fresh = ({ since }: Entry): boolean => since === this.#doubts && this.#host.named();
		while (!this.#closed) {
			this.#woken = false;
			let taken: Wire | undefined;
			let doubts = this.#doubts;
			const commands = await this.#host.take(({ commandId, order }) => {
				const entry = this.#entries.get(commandId);
				if (entry?.wire === undefined || entry.order !== order) return false;
				doubts = this.#doubts;
				if (confirmed !== doubts && !fresh(entry)) return false;
				taken = entry.wire;
				return true;
			});
			if (commands === undefined) return;
			this.adopt(commands);
			const first = commands.find(({ refused }) => refused === undefined);
			const entry = first && this.#entries.get(first.commandId);
			const wire = entry?.wire;
			// Nothing is left, or it is being prepared, and wakes the queue then.
			if (wire === undefined) return;
			entry!.sent = first!.sent;
			if (taken !== undefined) {
				if (!(await this.#send(entry!, taken, doubts))) return this.#rest();
			} else {
				doubts = this.#doubts;
				// Or it was not ready yet as the disk was read, or another has its id: again.
				if (confirmed !== doubts && !(await this.#confirm(wire))) return this.#rest();
				confirmed = doubts;
			}
		}
	}

	/** Nothing but time, and the browser that says there is a network, ends this. */
	#rest(): void {
		if (this.#closed || this.#timer !== undefined) return;
		const { browser, random } = this.#host;
		const pause = backoffDelay(this.#pause, { ...ASK_AGAIN, random });
		this.#timer = browser.setTimeout(() => this.#rested(), pause);
		this.#pause += 1;
		this.#host.tell('look');
	}

	#rested(): void {
		this.#timer = undefined;
		// Whatever has waited, whose session is it now?
		this.#doubts += 1;
		for (const entry of this.#entries.values()) entry.rests = false;
		this.prepare();
		this.wake();
	}

	/** Whether the session is the one that the command was prepared for. */
	async #confirm({ send, request }: Wire): Promise<boolean> {
		const result = await waitForCommandOperation(send.status(), request.signal);
		return this.#envelope(result, send) !== undefined;
	}

	/**
	 * Send a command, as long as the `#doubts` are those it was taken with. Yields whether
	 * it has left the queue, and rejects if it got no answer: nobody knows then whether it
	 * has arrived.
	 */
	async #send(entry: Entry, wire: Wire, doubts: number): Promise<boolean> {
		const { send, request } = wire;
		const assertCurrent = (): void => {
			if (doubts !== this.#doubts) throw aborted(entry.id);
		};
		// One from the disk was there before them, and one of these may wait for it.
		if (entry.since !== undefined) await waitForCommandOperation(send.unkept, request.signal);
		assertCurrent();
		const sending = send.dispatch(request, (state) => {
			if (state === 'waiting') return;
			assertCurrent();
			send.assertDispatchOpen();
		});
		const result = await waitForCommandOperation(sending, request.signal);
		const outcome = await this.#judge(entry, wire, result);
		if (outcome === undefined || this.#closed) return false;
		// Without locks another page may have had the answer first, and told it.
		if (entry.wire !== wire) return true;
		this.#pause = 1;
		if (entry.sent || !('result' in outcome)) entry.refetch = wire.plan;
		if ('refused' in outcome && outcome.refused) {
			this.#refuse(entry, outcome);
			return true;
		}
		// In this order: whoever finds it gone should know why, and have what it did.
		this.#host.tell(outcome);
		this.#told.set(entry.id, 'answered');
		this.#answer(entry, outcome);
		await this.#host.save();
		await this.#forget(entry.id, entry.order!);
		return true;
	}

	/**
	 * What an answer says of the command, or `undefined` if the server has recorded
	 * nothing: it is sent again then. Only what stands in an answer of this session
	 * counts, not what a proxy or a page of another version says.
	 */
	async #judge(
		{ id: commandId, sent }: Entry,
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
				return { commandId, message, ran: true, refused: false };
			// The command itself may have said so, which is recorded, or what comes before
			// it: the user lacks the role, or the contract has another input.
			case 'FORBIDDEN':
			case 'BAD_REQUEST':
			case 'NOT_FOUND':
			case 'UNAUTHORIZED': {
				const recorded = this.#envelope(await send.status(), send);
				if (recorded === undefined) return undefined;
				if (recorded.command?.state === 'rejected') {
					return { commandId, message, ran: false, refused: false };
				}
				if (code === 'UNAUTHORIZED') return undefined;
				return { commandId, message, ran: sent, refused: true };
			}
		}
		return undefined;
	}

	/** Of an answer, which a failed request has none of, to the session it was prepared for. */
	#envelope(
		{ extensions }: ReplicaCommandTransportResult,
		{ scope }: ReplicaCommandSend
	): DistributedProtocolEnvelope | undefined {
		const distributed = parseGraphqlResponseExtensions(extensions)?.distributed;
		if (distributed === undefined || sameScope(distributed, scope)) return distributed;
		this.#host.outdated();
		return undefined;
	}
}

function aborted(commandId: string): ReplicaCommandRuntimeError {
	return new ReplicaCommandRuntimeError('REPLICA_COMMAND_ABORTED', { commandId });
}

function pending(commandId: string): ReplicaCommandRuntimeError {
	return new ReplicaCommandRuntimeError('REPLICA_COMMAND_OUTCOME_PENDING', { commandId });
}

function errorCode(error: unknown): string | undefined {
	return error instanceof ReplicaCommandRuntimeError || error instanceof ReplicaCommandContractError
		? error.code
		: undefined;
}
