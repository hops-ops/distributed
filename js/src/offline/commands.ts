import { backoffDelay } from '../lib/backoff.js';
import { reportUnhandledError } from '../lib/report.js';
import {
	parseGraphqlResponseExtensions,
	type DistributedProtocolEnvelope
} from '../protocol.js';
import { ReplicaCommandRuntimeError } from '../replica/command-runtime/errors.js';
import type { PageCommand, PageOrder } from '../replica/command-runtime/lib/order.js';
import { waitForCommandOperation } from '../replica/command-runtime/lib/util.js';
import { replicaCommandIssued } from '../replica/command-runtime/symbols.js';
import type {
	IssuedCommandOptions,
	ReplicaCommandCaller,
	ReplicaCommandQueue,
	ReplicaCommandSend,
	ReplicaCommandSession,
	ReplicaCommandTransport,
	ReplicaCommandTransportRequest,
	ReplicaCommandTransportResult
} from '../replica/command-runtime/types.js';
import type { ReplicaPreparedCommand } from '../replica/commands/types.js';
import { LIVE_FAILURE_RETRY_JITTER } from '../replica/distributed-replica/constants.js';
import { sameScope } from '../replica/distributed-replica/hydration.js';
import type { ReplicaRevalidationPlan } from '../replica/types.js';
import { MAX_KEPT, type KeptCommand, type OfflineBrowser, type OfflineDatabase } from './database.js';

/** When the store asks for a query, or sends a command, that got no answer that counts. */
export const ASK_AGAIN = { baseMs: 2_000, maxMs: 60_000, jitter: LIVE_FAILURE_RETRY_JITTER };

/** What the queue needs of its store. */
type QueueHost = Readonly<{
	user: string;
	browser: OfflineBrowser;
	/** Of the lock: one page of all that share the database sends. */
	name: string;
	random: () => number;
	/** The kept commands were read; until then, and no longer, a new one waits. */
	opened: Promise<void>;
	/** That of the store which the replica has now, unless it has ended. */
	current(): ReplicaCommandQueue | undefined;
	/** Of the commands of the page, whichever store has them, once it can have any. */
	order(): PageOrder | undefined;
	/** Whether this is whose session the store is for. */
	mine(session: ReplicaCommandSession): boolean;
	/** Whether a command that touches these tables is to be kept. */
	keeps(tables: readonly string[]): boolean;
	/** The server has named the user of the store to this page. */
	named(): boolean;
	/** Or it has not been reached: in any case commands can be prepared for that user. */
	authorized(): boolean;
	caller(): ReplicaCommandCaller | undefined;
	/** This is another session than the page knows. */
	moved(envelope: DistributedProtocolEnvelope): void;
	refetch(plan: ReplicaRevalidationPlan): void;
	/** Have the copy hold what the replica takes in by then. */
	save(): Promise<unknown>;
	/*
	 * The database. Each of these yields `undefined` if the store ends, and `take` while it
	 * is not known whose session this is. One that was called before the store ends is done
	 * all the same, unless the epoch is another.
	 */
	/** `begins`, as the disk is there for it, says whether it still is to be kept. */
	keep(
		command: Omit<KeptCommand, 'order'> & Partial<Pick<KeptCommand, 'order'>>,
		begins: () => boolean
	): Promise<number | 'full' | 'withdrawn' | undefined>;
	take(sends: (command: KeptCommand) => boolean): Promise<readonly KeptCommand[] | undefined>;
	settle(
		order: number,
		how: Parameters<OfflineDatabase['settle']>[1]
	): Promise<Readonly<{ sent: boolean }> | false | undefined>;
	/** Tell the other pages. */
	tell(message: 'look' | CommandOutcome): void;
}>;

/** Why a command has left the queue, or is left to its user. */
export type CommandOutcome = Readonly<{ commandId: string }> &
	(Readonly<{ result: ReplicaCommandTransportResult }> | Failure);

/** `ran`: nobody can tell that it did not. `refused`: its user has to decide. */
type Failure = Readonly<{ message: string; ran: boolean; refused: boolean }>;

/** Who waits for a command as the store ends, and whether the disk has been given it. */
export type Waiting = Map<
	string,
	Readonly<{ command?: PageCommand; reject(error: unknown): void; kept: Promise<boolean> }>
>;

/** A command while it is prepared: its prediction is shown, and it can be sent. */
type Wire = Readonly<{
	send: Required<ReplicaCommandSend>;
	request: ReplicaCommandTransportRequest;
	plan: ReplicaRevalidationPlan;
	resolve(result: ReplicaCommandTransportResult): void;
	reject(error: unknown): void;
}>;

class Entry {
	/** Ends its preparation, if it is not to be sent any more. */
	readonly stop = new AbortController();
	/** Who issued it on this page, and waits. */
	caller: Readonly<{ resolve(receipt: never): void; reject(error: unknown): void }> | undefined;
	/** The `#doubts` there were when it was issued, here. */
	since: number | undefined;
	/** The `#round` it was prepared in, while that lasts. */
	round: number | undefined;
	name: string | undefined;
	/** Whether it is on the disk, once that is known; `undefined`: it was not prepared yet. */
	kept: Promise<boolean> | undefined;
	/** The disk was given it. Until then it only waits for that. */
	written = false;
	wire: Wire | undefined;
	/** It could not be prepared: not before the pause ends. */
	rests = false;
	/** It was answered: nothing prepares it again. */
	over = false;
	/** What its caller is told then, if that is not for the command runtime to say. */
	failure: ReplicaCommandRuntimeError | undefined;
	/** Another page had the answer, so it tells of a failure that nobody waits for. */
	heard = false;
	/** What to ask for again once it has ended: its answer may be an old one. */
	refetch: ReplicaRevalidationPlan | undefined;
	/** Another one that has its id on the disk by now, for when this one has ended. */
	next: KeptCommand | undefined;

	constructor(
		readonly command: PageCommand,
		/** Prepares it, and settles once it was answered or can wait no longer. */
		readonly run: (signal: AbortSignal) => Promise<unknown>
	) {}
}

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
	readonly #entries = new Map<string, Entry>();
	/**
	 * Those this page has told of, as long as they may be on the disk. It deletes what it
	 * has `answered`; of what it has `heard` another page does, unless that has ended. One
	 * that was refused stays in its place there, and another one under its id has another.
	 */
	readonly #told = new Map<string, 'answered' | 'heard' | number>();
	/** The places of those that another page has refused, and told of, if it has not ended. */
	readonly #hearsay = new Set<number>();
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
	open = true;
	/** It has ended for the disk has failed: what that does not have is sent as without a store. */
	#failed = false;
	/** What was issued before the store has opened; `undefined` once it has, or has ended. */
	#early: (() => void)[] | undefined = [];

	constructor(host: QueueHost) {
		this.#host = host;
		void host.opened.then(() => this.begin());
	}

	get user(): string {
		return this.#host.user;
	}

	/* What the command runtime asks. */

	issue<T>(options: IssuedCommandOptions, run: (signal?: AbortSignal) => Promise<T>): Promise<T> {
		const { commandId, signal, [replicaCommandIssued]: command } = options;
		// This is what prepares it (`#attempt`).
		if (command.queue === this) return run();
		if (signal?.aborted) return Promise.reject(aborted(commandId));
		const entry = new Entry(command, run);
		let givesUp!: () => void;
		return new Promise<T>((resolve, reject) => {
			const caller = (entry.caller = { resolve, reject });
			givesUp = () => void this.#giveUp(entry, caller, signal!.reason);
			signal?.addEventListener('abort', givesUp);
			const begins = (): void => {
				if (signal?.aborted) return;
				const current = this.#host.current();
				if (!this.open && current !== undefined) {
					// Another store has taken the place of this one while it waited.
					signal?.removeEventListener('abort', givesUp);
					return resolve(current.issue(options, run));
				}
				if (this.#entries.has(commandId)) {
					return reject(new ReplicaCommandRuntimeError('REPLICA_COMMAND_ID_IN_USE', { commandId }));
				}
				entry.since = this.#doubts;
				this.#enter(entry);
			};
			if (this.#early !== undefined) return void this.#early.push(begins);
			begins();
			this.prepare();
		}).finally(() => signal?.removeEventListener('abort', givesUp));
	}

	keep(
		{ commandId, name, revalidation: plan }: ReplicaPreparedCommand<unknown, unknown>,
		send: ReplicaCommandSend
	): Promise<ReplicaCommandTransport['dispatch'] | undefined> | undefined {
		const entry = this.#entries.get(commandId)!;
		if (entry.kept === undefined) {
			// Without a question for it nobody could tell whose session it would be sent in.
			const tables = send.status === undefined ? [] : plan.dependencies;
			if (!this.#host.keeps(tables) || this.#failed) return this.#frees(entry);
			if (!this.open) throw aborted(commandId);
			entry.name = name;
			entry.kept = this.#store(entry);
		}
		return this.#kept(entry, send, plan);
	}

	async #kept(
		entry: Entry,
		send: ReplicaCommandSend,
		plan: ReplicaRevalidationPlan
	): Promise<ReplicaCommandTransport['dispatch'] | undefined> {
		const { commandId } = entry.command;
		if (!(await entry.kept)) {
			if (this.#failed && entry.failure === undefined) return this.#frees(entry);
			throw entry.failure ?? aborted(commandId);
		}
		return async (request, onWire) => {
			// Until it is answered the prediction can be taken back.
			onWire?.('waiting');
			if (!this.open || entry.over) throw pending(commandId);
			request.signal?.throwIfAborted();
			return new Promise((resolve, reject) => {
				entry.wire = { send: send as Wire['send'], request, plan, resolve, reject };
				this.wake();
			});
		};
	}

	/** Nothing of the store is for it: it has ended, or the command runtime sends it. */
	#frees(entry: Entry): undefined {
		const { command } = entry;
		command.queue = undefined;
		if (this.#entries.get(command.commandId) === entry) this.#entries.delete(command.commandId);
	}

	/* What the store tells. */

	/**
	 * These are on the disk, of the session, or of any of its user as long as that is not
	 * known: each has its place in the order of the page, and what is not there has none.
	 */
	found(commands: readonly KeptCommand[]): void {
		const order = this.#host.order()!;
		const there = commands
			.filter(({ commandId, refused }) => refused === undefined && !this.#told.has(commandId))
			.map((command) => order.find(command));
		order.leave(
			(one) => one.kept && one.queue !== this && this.#host.mine(one.session) && !there.includes(one)
		);
	}

	/** All commands of the session that are on the disk. */
	adopt(commands: readonly KeptCommand[]): void {
		if (!this.open) return;
		this.found(commands);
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
				this.#hearsay.add(order);
				this.heard(outcome);
			} else if (told !== order) {
				this.#told.set(commandId, order);
				this.#answer(this.#restore(command), outcome);
			}
		}
		for (const [commandId, told] of this.#told) {
			if (told === 'heard' && !there.has(commandId)) this.#told.delete(commandId);
		}
		for (const entry of this.#entries.values()) {
			const { commandId, order } = entry.command;
			const now = there.get(commandId);
			if (order === undefined || entry.over || now?.order === order) continue;
			// Another page had its answer, or its caller there gave it up, and this page
			// has not heard of it. Who waits here gets the answer: the server repeats it.
			if (entry.caller !== undefined && now === undefined) {
				entry.command.sent = 1;
				// Not before it can be sent from here: the others would do that again and again.
				if (entry.wire !== undefined) void this.#store(entry);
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
		// That page deletes it, unless it ends before: once it has done either, look.
		if (entry === undefined) this.wake();
		// One that is not prepared for this answer is sent again, and gets its own.
		if (entry?.wire === undefined || entry.over) return;
		if ('result' in outcome) {
			const { send, request } = entry.wire;
			const envelope = this.#envelope(outcome.result, send);
			if (envelope?.operation !== request.operationHash) return;
		}
		entry.heard = true;
		const refused = 'refused' in outcome && outcome.refused;
		this.#told.set(outcome.commandId, refused ? entry.command.order! : 'heard');
		this.#answer(entry, outcome);
		void this.#host.save();
	}

	/** Prepare, in order, what is not: to show its prediction, and to have it sent. */
	prepare(): void {
		if (this.#entries.size === 0) return;
		const mine = this.#host.order()!.filter(({ queue }) => queue === this);
		const entries = mine.flatMap(({ commandId }) => this.#entries.get(commandId) ?? []);
		// The preparations of an earlier round are about to end.
		const older = ({ round }: Entry): boolean => round !== undefined && round !== this.#round;
		if (this.open && entries.some(older)) return;
		const waiting = entries.filter(({ round, over }) => round === undefined && !over);
		const authorized = this.open && this.#host.authorized();
		// One that is not kept, or not yet, is not to wait, and comes after what came before it.
		const now = waiting.some(({ kept }) => kept === undefined);
		for (const entry of waiting) {
			if (entry.kept === undefined || (authorized && (now || !entry.rests))) this.#attempt(entry);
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

	/** Whether this page has told that the one in this place was refused. */
	tells(commandId: string, order: number): boolean {
		return this.#told.get(commandId) === order && !this.#hearsay.has(order);
	}

	/** Stop. Who waits for a command that the disk has, or is about to, the store tells. */
	close(failed: boolean): Waiting {
		const waiting: Waiting = new Map();
		if (!this.open) return waiting;
		this.open = false;
		this.#failed = failed;
		this.doubt();
		this.#host.browser.clearTimeout(this.#timer);
		// Nobody needs to hear of these once more. But one that was refused may be there again.
		for (const [id, told] of this.#told) {
			if (typeof told === 'string') waiting.set(id, { reject: () => undefined, kept: Promise.resolve(true) });
		}
		for (const entry of this.#entries.values()) {
			const { command, caller, kept } = entry;
			// What a disk that has failed may not have: once that is known.
			if (kept === undefined || entry.over || (failed && command.order === undefined)) continue;
			if (caller !== undefined) waiting.set(command.commandId, { command, reject: caller.reject, kept });
			entry.caller = undefined;
			entry.wire?.reject(pending(command.commandId));
		}
		this.prepare();
		// What waits for one that is kept hears that nobody sends that now.
		this.#host.order()?.changed();
		return waiting;
	}

	/** What has waited for the store goes on, and nothing that is issued from now on waits. */
	begin(): void {
		const early = this.#early ?? [];
		this.#early = undefined;
		for (const begins of early) begins();
		this.prepare();
	}

	/* One command. */

	#enter(entry: Entry): void {
		entry.command.queue = this;
		this.#entries.set(entry.command.commandId, entry);
	}

	/** One that is on the disk, and that nobody here waits for. */
	#restore(kept: KeptCommand): Entry {
		const command = this.#host.order()!.find(kept);
		const { commandId, input } = command;
		const entry = new Entry(command, (signal) =>
			this.#host.caller()!.call(kept.name, input, { commandId, signal, [replicaCommandIssued]: command })
		);
		command.sent = Number(kept.sent);
		entry.name = kept.name;
		entry.kept = Promise.resolve(true);
		this.#enter(entry);
		return entry;
	}

	async #store(entry: Entry): Promise<boolean> {
		const { command } = entry;
		const { commandId, session, input, sent, order } = command;
		command.kept = true;
		const place = await this.#host.keep(
			{
				commandId,
				user: session.user!,
				tenant: session.tenant,
				name: entry.name!,
				sent: sent > 0,
				...(input === undefined ? {} : { input }),
				...(order === undefined ? {} : { order })
			},
			() => (entry.written = !entry.stop.signal.aborted)
		);
		const kept = typeof place === 'number';
		if (kept) {
			this.#host.order()!.place(command, place);
			// Nothing is sent from here at the moment; maybe another page does.
			if (this.#timer !== undefined) this.#host.tell('look');
			this.wake();
		} else {
			command.kept = false;
			if (place === 'full') {
				entry.failure = new ReplicaCommandRuntimeError('REPLICA_COMMAND_QUEUE_FULL', { commandId });
			}
		}
		// Nobody prepares it at the moment who would hear of that.
		if (entry.round === undefined && (!this.open || !kept)) {
			if (this.#failed && order === undefined) {
				entry.kept = undefined;
				this.prepare();
			} else void this.#stopped(entry, kept ? pending(commandId) : aborted(commandId));
		}
		return kept;
	}

	#attempt(entry: Entry): void {
		entry.round = this.#round;
		entry.run(entry.stop.signal).then(
			(receipt) => {
				entry.caller?.resolve(receipt as never);
				this.#end(entry);
			},
			(error: unknown) => this.#stopped(entry, error)
		);
	}

	/** Its caller waits no longer. One that the server may have stays, and goes on. */
	async #giveUp(entry: Entry, caller: Entry['caller'], reason: unknown): Promise<void> {
		const { command } = entry;
		const { commandId: id } = command;
		if (!entry.written) {
			// The disk may take its time, or never be there. So may who says for whom it is prepared.
			Object.assign(entry, { caller, kept: undefined });
			command.kept = false;
			entry.stop.abort(reason);
			if (entry.round === undefined) void this.#stopped(entry, aborted(id));
			return;
		}
		if (!(await entry.kept)) return entry.stop.abort(reason);
		// It has an answer, or the store has ended and tells of it.
		if (entry.over || entry.caller === undefined) return;
		entry.caller = undefined;
		if (!(await this.#host.settle(command.order!, 'unsent'))) return caller!.reject(pending(id));
		// Not before it has ended: who hears that may issue another one under its id.
		entry.caller = { ...caller!, reject: () => caller!.reject(aborted(id)) };
		this.#answer(entry, { message: 'taken back', ran: false, refused: false });
	}

	/** A preparation has ended without a receipt. */
	async #stopped(entry: Entry, error: unknown): Promise<void> {
		const { command } = entry;
		const { code } = error as { code?: string };
		entry.wire = undefined;
		if (code === 'REPLICA_COMMAND_INPUT_INVALID' && !entry.over && this.open && (await entry.kept)) {
			// There is no such command any more, or it takes another input.
			await this.#refuse(entry, (error as Error).message);
		}
		const ended = entry.round !== this.#round;
		entry.round = undefined;
		if (!command.kept || entry.over || !this.open || code === 'REPLICA_COMMAND_DISPOSED') {
			const failure = entry.failure ?? error;
			if (entry.caller !== undefined) entry.caller.reject(failure);
			else if (entry.over && !entry.heard) reportUnhandledError(failure);
			return this.#end(entry);
		}
		entry.rests = !ended;
		if (!ended) this.#rest();
		this.prepare();
	}

	#end(entry: Entry): void {
		this.#frees(entry);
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
		if (this.#asking !== undefined && this.#entries.size > 0 && this.open) return;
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

	/** Leave it to its user: on the disk first, for who hears that it did not run goes by that. */
	async #refuse(entry: Entry, message: string, sent?: boolean): Promise<void> {
		const { commandId, order } = entry.command;
		const done = await this.#host.settle(order!, { refused: message, sent });
		// Another page had its answer: `adopt` finds it gone. Or the next store tells of it.
		if (!done || !this.open) return;
		this.#told.set(commandId, order!);
		this.#host.tell('look');
		this.#answer(entry, { message, ran: done.sent, refused: true });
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
		this.#host.order()!.leave((one) => one === entry.command);
		if ('result' in outcome) return entry.wire!.resolve(outcome.result);
		entry.failure = new ReplicaCommandRuntimeError(
			outcome.ran ? 'REPLICA_COMMAND_TRANSPORT_AMBIGUOUS' : 'REPLICA_COMMAND_REJECTED',
			{ commandId: entry.command.commandId, cause: new Error(outcome.message) }
		);
		if (entry.wire !== undefined) entry.wire.reject(entry.failure);
		else if (entry.round === undefined) void this.#stopped(entry, entry.failure);
	}

	/* The queue. */

	/** Send what there is, unless a pause runs: then that is for its end. */
	wake(): void {
		if (!this.open || this.#timer !== undefined || this.#host.order() === undefined) return;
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
		const ahead = ({ command }: Entry): PageCommand | undefined => this.#host.order()!.ahead(command);
		while (this.open) {
			this.#woken = false;
			let taken: Wire | undefined;
			let doubts = this.#doubts;
			const commands = await this.#host.take(({ commandId, order }) => {
				const entry = this.#entries.get(commandId);
				if (entry?.wire === undefined || entry.command.order !== order) return false;
				doubts = this.#doubts;
				if (confirmed !== doubts && !fresh(entry)) return false;
				if (ahead(entry) !== undefined) return false;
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
			entry!.command.sent = Number(first!.sent);
			const before = ahead(entry!);
			if (before !== undefined) {
				// One that was kept and is gone from there is put back, and wakes the queue.
				if (before.kept) return;
				await waitForCommandOperation(this.#host.order()!.change, wire.request.signal).catch(() => undefined);
				continue;
			}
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
		if (!this.open || this.#timer !== undefined) return;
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
			if (doubts !== this.#doubts) throw aborted(entry.command.commandId);
		};
		assertCurrent();
		const sending = send.dispatch(request, (state) => {
			if (state === 'waiting') return;
			assertCurrent();
			send.assertDispatchOpen();
		});
		const result = await waitForCommandOperation(sending, request.signal);
		const outcome = await this.#judge(entry, wire, result);
		if (outcome === undefined || !this.open) return false;
		// Without locks another page may have had the answer first, and told it.
		if (entry.wire !== wire) return true;
		this.#pause = 1;
		if (entry.command.sent > 0 || !('result' in outcome)) entry.refetch = wire.plan;
		if ('refused' in outcome && outcome.refused) {
			await this.#refuse(entry, outcome.message, outcome.ran);
			return true;
		}
		// In this order: whoever finds it gone should know why, and have what it did.
		this.#host.tell(outcome);
		this.#told.set(outcome.commandId, 'answered');
		this.#answer(entry, outcome);
		await this.#host.save();
		await this.#forget(outcome.commandId, entry.command.order!);
		return true;
	}

	/**
	 * What an answer says of the command, or `undefined` if the server has recorded
	 * nothing: it is sent again then. Only what stands in an answer of this session
	 * counts, not what a proxy or a page of another version says.
	 */
	async #judge(
		{ command: { commandId, sent } }: Entry,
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
				// Without locks another page may have sent it at the same time.
				const alone = this.#host.browser.navigator?.locks !== undefined;
				return { commandId, message, ran: sent > 0 || !alone, refused: true };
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
		this.#host.moved(distributed);
		return undefined;
	}
}

function aborted(commandId: string): ReplicaCommandRuntimeError {
	return new ReplicaCommandRuntimeError('REPLICA_COMMAND_ABORTED', { commandId });
}

function pending(commandId: string): ReplicaCommandRuntimeError {
	return new ReplicaCommandRuntimeError('REPLICA_COMMAND_OUTCOME_PENDING', { commandId });
}
