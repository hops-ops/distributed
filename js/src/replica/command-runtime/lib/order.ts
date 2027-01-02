import { ReplicaCommandContractError } from '../../commands/errors.js';
import { sameSession } from '../../distributed-replica/hydration.js';
import { ReplicaCommandRuntimeError } from '../errors.js';
import type { ReplicaCommandQueue, ReplicaCommandSession } from '../types.js';
import { waitForCommandOperation } from './util.js';

/** A command of this page, from its call until nothing more is to come of it. */
export class PageCommand {
	/** Those it changes, by a key each. Until it is prepared it may be any. */
	rows: readonly string[] | undefined;
	/** How many attempts may have reached the server, which has not said that they did not run. */
	sent = 0;
	/** The offline store that prepares it, unless it goes as without one. */
	queue: ReplicaCommandQueue | undefined;
	/** It is on the disk, or on its way there, and stays if its store ends. */
	kept = false;
	/** Its place there, once it has one. */
	order: number | undefined;
	/** Of the authority that it was prepared under last. */
	generation: number | undefined;

	constructor(
		readonly commandId: string,
		/** In which it was issued: it is prepared for no other. */
		public session: ReplicaCommandSession,
		/** With all that was generated for it: a copy, once it was prepared. */
		public input: unknown
	) {}
}

/** Whether both are of one session and change the same row, as far as is known. */
const meets = ({ session, rows }: PageCommand, command: PageCommand): boolean =>
	(session.user === undefined || sameSession(session, command.session)) &&
	(rows === undefined || rows.some((row) => command.rows!.includes(row)));

const orders = new WeakMap<object, PageOrder>();

/** Of the commands of a page, whichever of its runtimes and stores they come from. */
export function pageOrder(replica: object): PageOrder {
	let order = orders.get(replica);
	if (order === undefined) orders.set(replica, (order = new PageOrder()));
	return order;
}

/**
 * The commands of a page of which something is still to come, in the order of issue: the
 * one place that decides what a command waits for. Each attempt to send one waits for all
 * that came before it and change a row that it changes too. A store that is opened,
 * replaced, slow or gone decides where a command is written, and nothing of this.
 */
export class PageOrder {
	#commands: PageCommand[] = [];
	/** Until one has left, or there is another store. */
	change!: Promise<void>;
	#resolve = (): void => undefined;

	constructor() {
		this.changed();
	}

	changed(): void {
		this.#resolve();
		this.change = new Promise((resolve) => {
			this.#resolve = resolve;
		});
	}

	/** One that is issued now comes last. */
	enter(command: PageCommand): PageCommand {
		this.#commands.push(command);
		return command;
	}

	/** That of one on the disk, which the page may have left there. */
	find({
		commandId,
		order,
		input,
		user,
		tenant
	}: ReplicaCommandSession &
		Readonly<{ commandId: string; order: number; input?: unknown }>): PageCommand {
		const known = this.#commands.find((one) => one.commandId === commandId && one.order === order);
		if (known !== undefined) return known;
		const found = new PageCommand(commandId, { user, tenant }, input);
		found.kept = true;
		return this.place(found, order);
	}

	/**
	 * Those on the disk are in the order they have there. So one that is found there comes
	 * before whatever the page has issued since the one before it.
	 */
	place(command: PageCommand, order: number): PageCommand {
		command.order = order;
		const at = this.#commands.indexOf(command);
		const before = this.#commands.reduce((last, one, index) => (one.order! < order ? index : last), -1);
		if (at > before) return command;
		if (at >= 0) this.#commands.splice(at, 1);
		this.#commands.splice(before + Number(at < 0), 0, command);
		return command;
	}

	/** Nothing more is to come of these. */
	leave(which: (command: PageCommand) => boolean): void {
		this.#commands = this.#commands.filter((command) => !which(command));
		this.changed();
	}

	filter(which: (command: PageCommand) => boolean): PageCommand[] {
		return this.#commands.filter(which);
	}

	/** The first that it has to wait for. One that has left waits for nothing. */
	ahead(command: PageCommand): PageCommand | undefined {
		const at = this.#commands.indexOf(command);
		return this.#commands.find((one, index) => index < at && meets(one, command));
	}

	/** Whether the disk has one that is to wait for it, or is given it now. */
	overtaken(command: PageCommand): boolean {
		const at = this.#commands.indexOf(command);
		return this.#commands.some((one, index) => index > at && one.kept && meets(one, command));
	}

	/** Until nothing is ahead of it. One that is on the disk runs only if a store `sends` it. */
	async turn(
		command: PageCommand,
		signal: AbortSignal | undefined,
		sends: () => boolean
	): Promise<void> {
		for (let ahead; (ahead = this.ahead(command)) !== undefined; ) {
			if (ahead.kept && !sends()) {
				throw new ReplicaCommandRuntimeError('REPLICA_COMMAND_ABORTED', {
					commandId: command.commandId
				});
			}
			await waitForCommandOperation(this.change, signal);
		}
	}
}

/** Each of these says that it did not run. So does whatever keeps it from being prepared. */
const DID_NOT_RUN = new Set<unknown>([
	'REPLICA_COMMAND_ABORTED',
	'REPLICA_COMMAND_AUTHORITY_UNAVAILABLE',
	'REPLICA_COMMAND_ID_IN_USE',
	'REPLICA_COMMAND_RELOADING',
	'REPLICA_COMMAND_SCOPE_INVALIDATED'
]);

/**
 * What its caller is told of a command that has failed: the one place that decides whether
 * it may hear that it did not run. That is so only if no attempt was sent, or the server
 * has said of each that it did not.
 */
export function commandFailure({ commandId, sent }: PageCommand, error: unknown): unknown {
	const { code, recovery } = (error ?? {}) as Partial<ReplicaCommandRuntimeError>;
	if (sent === 0 || !(DID_NOT_RUN.has(code) || error instanceof ReplicaCommandContractError)) {
		return error;
	}
	return new ReplicaCommandRuntimeError('REPLICA_COMMAND_TRANSPORT_AMBIGUOUS', {
		commandId,
		cause: error,
		recovery
	});
}
