import { isPlainRecord } from '../../../lib/is-plain-record.js';
import { createReplicaCommandId } from '../../command-id.js';
import { generateDefault } from '../../commands/clone.js';
import type { ReplicaCommandInputDefault } from '../../commands/types.js';
import { ReplicaCommandContractError } from '../../commands/errors.js';
import { replicaCommandIssued } from '../symbols.js';
import type {
	IssuedCommandOptions,
	ReplicaCommandAuthoritySnapshot,
	ReplicaCommandCall,
	ReplicaCommandCallOptions,
	ReplicaCommandCaller,
	ReplicaCommandQueue
} from '../types.js';
import { commandFailure, PageCommand, type PageOrder } from './order.js';
import { commandSession, mayRepeat } from './session.js';

/** The bound commands of a runtime, by name. */
export type SendCommands = Map<
	string,
	Readonly<{
		hasInput: boolean;
		send(
			input: unknown,
			callOptions: ReplicaCommandCallOptions<unknown>
		): ReplicaCommandCall<unknown, unknown>;
	}>
>;

export function commandCaller(
	commands: SendCommands,
	order: PageOrder,
	preload: () => Promise<void>
): ReplicaCommandCaller {
	return Object.freeze({
		order,
		async call(name, input, options) {
			const command = commands.get(name);
			if (command === undefined || command.hasInput !== (input !== undefined)) {
				throw new ReplicaCommandContractError('REPLICA_COMMAND_INPUT_INVALID', name);
			}
			return command.send(input, options);
		},
		preload
	});
}

/**
 * Start one command call: fix its command id, its place among those of the page and whose
 * session it is issued in, and generate its declared input defaults now, so the caller
 * holds its id and input synchronously, then dispatch with exactly those values, or have
 * the offline store do so in time.
 *
 * Only absent top-level defaults are generated here; the dispatch validates
 * the whole input as before and rejects the returned promise when it is
 * invalid.
 */
export function sendCommand(
	defaults: readonly ReplicaCommandInputDefault[] | undefined,
	hasInput: boolean,
	input: unknown,
	callOptions: ReplicaCommandCallOptions<unknown> | IssuedCommandOptions,
	authority: () => ReplicaCommandAuthoritySnapshot,
	queue: () => ReplicaCommandQueue | undefined,
	order: PageOrder,
	dispatch: (input: unknown, callOptions: IssuedCommandOptions) => Promise<unknown>,
	loads?: boolean
): ReplicaCommandCall<unknown, unknown> {
	// One that was issued before goes through here again: its code is loaded by now, or the
	// offline store prepares it.
	const again = replicaCommandIssued in callOptions;
	let command: PageCommand;
	try {
		const sentInput = hasInput
			? withGeneratedDefaults(defaults ?? [], input, callOptions)
			: undefined;
		if (again) {
			command = callOptions[replicaCommandIssued];
			command.input = sentInput;
		} else {
			const commandId = callOptions.commandId ?? createReplicaCommandId();
			const session = commandSession(authority(), queue()?.user);
			command = order.enter(new PageCommand(commandId, session, sentInput));
		}
	} catch (error) {
		return Object.freeze(
			Object.assign(Promise.reject(error), {
				commandId: callOptions.commandId ?? '',
				input: hasInput ? input : undefined
			})
		) as ReplicaCommandCall<unknown, unknown>;
	}
	const { commandId, input: sentInput } = command;
	const options = { ...callOptions, commandId, [replicaCommandIssued]: command };
	const run = (signal = options.signal): Promise<unknown> =>
		dispatch(command.input, { ...options, ...(signal === undefined ? {} : { signal }) });
	// If there is no store any more, it ends with the one that it was issued with.
	const sends = (): Promise<unknown> =>
		(queue() ?? command.queue)?.issue(options, run, loads) ?? run();
	const settles = async (): Promise<unknown> => {
		try {
			return await sends().catch((error: unknown) => {
				if (mayRepeat(command, error, authority)) return sends();
				throw error;
			});
		} catch (error) {
			throw commandFailure(command, error);
		} finally {
			if (!command.kept) order.leave((one) => one === command);
		}
	};
	return Object.freeze(
		Object.assign(again ? sends() : settles(), { commandId, input: sentInput })
	) as ReplicaCommandCall<unknown, unknown>;
}

function withGeneratedDefaults(
	defaults: readonly ReplicaCommandInputDefault[],
	input: unknown,
	callOptions: ReplicaCommandCallOptions<unknown>
): unknown {
	if (defaults.length === 0 || !isPlainRecord(input)) return input;
	let filled: Record<string, unknown> | undefined;
	for (const entry of defaults) {
		if (entry.path.length !== 1) continue;
		const field = entry.path[0]!;
		const present =
			Object.prototype.hasOwnProperty.call(input, field) &&
			(input as Record<string, unknown>)[field] !== undefined;
		if (present) continue;
		filled ??= { ...(input as Record<string, unknown>) };
		filled[field] = generateDefault(entry, callOptions.generators, `input.${field}`);
	}
	return filled === undefined ? input : Object.freeze(filled);
}
