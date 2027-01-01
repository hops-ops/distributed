import { isPlainRecord } from '../../../lib/is-plain-record.js';
import { createReplicaCommandId } from '../../command-id.js';
import { generateDefault } from '../../commands/clone.js';
import type { ReplicaCommandInputDefault } from '../../commands/types.js';
import { ReplicaCommandContractError } from '../../commands/errors.js';
import { replicaCommandIssuedIn } from '../symbols.js';
import type {
	IssuedCommandOptions,
	ReplicaCommandAuthoritySnapshot,
	ReplicaCommandCall,
	ReplicaCommandCallOptions,
	ReplicaCommandCaller,
	ReplicaCommandQueue,
	ReplicaCommandSession
} from '../types.js';
import { commandSession } from './session.js';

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
	preload: () => Promise<void>
): ReplicaCommandCaller {
	return Object.freeze({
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
 * Start one command call: fix its command id, note whose session it is issued in
 * and generate its declared input defaults now, so the caller holds its id and input
 * synchronously, then dispatch with exactly those values, or have the offline store
 * do so in time.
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
	queue: ReplicaCommandQueue | undefined,
	dispatch: (input: unknown, callOptions: IssuedCommandOptions) => Promise<unknown>
): ReplicaCommandCall<unknown, unknown> {
	let commandId: string;
	let sentInput: unknown;
	let session: ReplicaCommandSession;
	try {
		commandId = callOptions.commandId ?? createReplicaCommandId();
		session =
			// A lazy call goes through here again once its code is loaded.
			replicaCommandIssuedIn in callOptions
				? callOptions[replicaCommandIssuedIn]
				: commandSession(authority(), queue?.user);
		sentInput = hasInput
			? withGeneratedDefaults(defaults ?? [], input, callOptions)
			: undefined;
	} catch (error) {
		return Object.freeze(
			Object.assign(Promise.reject(error), {
				commandId: callOptions.commandId ?? '',
				input: hasInput ? input : undefined
			})
		) as ReplicaCommandCall<unknown, unknown>;
	}
	const options = { ...callOptions, commandId, [replicaCommandIssuedIn]: session };
	const promise =
		queue === undefined
			? dispatch(sentInput, options)
			: queue.issue(options, sentInput, (input, signal = options.signal, of = session) =>
					dispatch(input, {
						...options,
						[replicaCommandIssuedIn]: of,
						...(signal === undefined ? {} : { signal })
					})
				);
	return Object.freeze(
		Object.assign(promise, { commandId, input: sentInput })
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
