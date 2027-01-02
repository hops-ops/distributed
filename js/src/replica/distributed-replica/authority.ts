import type { GraphqlVariables } from '../../types.js';
import type {
	DistributedProtocolEnvelope,
	DistributedTrustedPreset
} from '../../protocol.js';
import type {
	ReplicaCommandAuthoritySnapshot,
	ReplicaCommandSurfaceContract
} from '../command-runtime/types.js';
import { matchReplicaTrustedPresetInventory } from '../commands/presets.js';
import { validateReplicaOperationBinding } from '../operation-binding.js';
import type {
	ReplicaAuthoritativeScope,
	ReplicaOperationArtifact,
	ReplicaWriteSource
} from '../types.js';
import { protocolInvalid } from './clocks.js';
import { EMPTY_TRUSTED_PRESETS } from './constants.js';
import {
	canonicalTrustedPresets,
	trustedPresetDescriptorFingerprint,
	trustedPresetInventoryFingerprint,
	validatedCommandAuthorityContract
} from './helpers.js';
import { sameScope } from './hydration.js';
import type { ReplicaLentAuthority } from '../offline-hook.js';
import type {
	ProtocolGeneration,
	RegisteredCommandAuthorityContract,
	ReplicaArtifactBinding
} from './types.js';

/** A scope and its trusted presets, staged by a result and not yet adopted. */
type StagedAuthority = {
	readonly scope: ProtocolGeneration;
	readonly trustedPresets: readonly DistributedTrustedPreset[];
};

/**
 * Whose data the replica holds and which generated surface it serves: the
 * authoritative scope the server established, its trusted presets, the
 * artifact and command contracts bound so far, and the local generation
 * counter and abort signal that fence work begun under an earlier scope.
 *
 * `purge` empties the replica. It runs when a result or artifact contradicts
 * the scope in force, before the contradiction is reported.
 */
export class ReplicaAuthority {
	readonly #onDispose: (() => void) | undefined;
	readonly #reportObserverErrors: (errors: unknown[]) => void;
	readonly #purge: () => void;
	#commandContract: RegisteredCommandAuthorityContract | undefined;
	#binding: ReplicaArtifactBinding | undefined;
	#scope: ProtocolGeneration | undefined;
	/** In place of the scope while no server has answered ({@link lend}). */
	#lent: ReplicaLentAuthority | undefined;
	/** The scopes that an answer has moved this page off. */
	readonly #left = new Set<string>();
	#trustedPresets: readonly DistributedTrustedPreset[] = EMPTY_TRUSTED_PRESETS;
	#sequence = 0;
	#abort = new AbortController();

	constructor(options: {
		onDispose: (() => void) | undefined;
		reportObserverErrors: (errors: unknown[]) => void;
		purge: () => void;
	}) {
		this.#onDispose = options.onDispose;
		this.#reportObserverErrors = options.reportObserverErrors;
		this.#purge = options.purge;
	}

	get scope(): ProtocolGeneration | undefined {
		return this.#scope;
	}

	/** Counts authorization generations of this replica; never reset. */
	get sequence(): number {
		return this.#sequence;
	}

	get trustedPresets(): readonly DistributedTrustedPreset[] {
		return this.#lent?.trustedPresets ?? this.#trustedPresets;
	}

	get protocolHash(): string | undefined {
		return this.#commandContract?.protocolHash;
	}

	publicScope(): ReplicaAuthoritativeScope | undefined {
		const scope = this.#scope;
		return scope === undefined
			? undefined
			: Object.freeze({
					protocolVersion: scope.protocolVersion,
					schemaHash: scope.schemaHash,
					authorizationGeneration: scope.authorizationGeneration,
					cacheScope: scope.cacheScope,
					...(scope.user === undefined ? {} : { user: scope.user }),
					...(scope.tenant === undefined ? {} : { tenant: scope.tenant })
				});
	}

	commandSnapshot(): ReplicaCommandAuthoritySnapshot {
		return Object.freeze({
			generation: this.#sequence,
			scope: this.#lent?.scope ?? this.publicScope(),
			trustedPresets: this.trustedPresets,
			signal: this.#abort.signal
		});
	}

	/**
	 * Before a server has answered, have commands prepared under what it last said
	 * to this user, as a stored copy has it; `undefined` ends that. What was
	 * prepared so far is aborted. An answer under the same scope takes its place and
	 * changes nothing for those commands, and one under another scope purges them.
	 */
	lend(lent: ReplicaLentAuthority | undefined): void {
		this.#lent = lent;
		this.#abort.abort();
		this.#abort = new AbortController();
	}

	registerCommands(contract: ReplicaCommandSurfaceContract): void {
		const next = validatedCommandAuthorityContract(contract);
		const current = this.#commandContract;
		if (current !== undefined && current.fingerprint !== next.fingerprint) {
			throw new TypeError(
				'command inventory does not match the active replica client surface'
			);
		}

		const binding = this.#binding;
		if (binding === undefined) {
			this.#binding = Object.freeze({
				version: 1,
				schemaHash: next.schemaHash,
				surfaceIdentity: next.surfaceIdentity,
				trustedPresets: next.trustedPresets
			});
		} else if (
			binding.version !== 1 ||
			binding.schemaHash !== next.schemaHash ||
			(
				binding.surfaceIdentity !== undefined &&
				binding.surfaceIdentity !== next.surfaceIdentity
			) ||
			(
				binding.trustedPresets !== undefined &&
				trustedPresetDescriptorFingerprint(binding.trustedPresets) !==
					trustedPresetDescriptorFingerprint(next.trustedPresets)
			)
		) {
			throw new TypeError(
				'command inventory does not match the active replica client surface'
			);
		} else if (
			binding.surfaceIdentity === undefined ||
			binding.trustedPresets === undefined
		) {
			this.#binding = Object.freeze({
				...binding,
				...(binding.surfaceIdentity === undefined
					? { surfaceIdentity: next.surfaceIdentity }
					: {}),
				...(binding.trustedPresets === undefined
					? { trustedPresets: next.trustedPresets }
					: {})
			});
		}

		if (this.#scope !== undefined) {
			try {
				matchReplicaTrustedPresetInventory(
					next.trustedPresets,
					this.#trustedPresets
				);
			} catch (error) {
				this.#purge();
				throw error;
			}
		}
		this.#commandContract = next;
	}

	bindArtifact<TData, TVariables extends GraphqlVariables>(
		artifact: ReplicaOperationArtifact<TData, TVariables>
	): void {
		const next = validateReplicaOperationBinding(artifact);
		if (this.#scope !== undefined) {
			try {
				matchReplicaTrustedPresetInventory(
					next.trustedPresets,
					this.#trustedPresets
				);
			} catch (error) {
				this.#purge();
				throw error;
			}
		}
		const current = this.#binding;
		if (current === undefined) {
			this.#binding = Object.freeze({
				version: next.version,
				schemaHash: next.schemaHash,
				surfaceIdentity: next.surfaceIdentity,
				trustedPresets: next.trustedPresets
			});
			return;
		}
		if (
			(
				current.surfaceIdentity === undefined ||
				current.trustedPresets === undefined
			) &&
			current.version === next.version &&
			current.schemaHash === next.schemaHash &&
			(
				current.surfaceIdentity === undefined ||
				current.surfaceIdentity === next.surfaceIdentity
			) &&
			(
				current.trustedPresets === undefined ||
				trustedPresetDescriptorFingerprint(current.trustedPresets) ===
					trustedPresetDescriptorFingerprint(next.trustedPresets)
			)
		) {
			this.#binding = Object.freeze({
				...current,
				surfaceIdentity: next.surfaceIdentity,
				trustedPresets: next.trustedPresets
			});
			return;
		}
		if (
			current.version !== next.version ||
			current.schemaHash !== next.schemaHash ||
			(
				current.surfaceIdentity !== undefined &&
				current.surfaceIdentity !== next.surfaceIdentity
			) ||
			(
				current.trustedPresets !== undefined &&
				trustedPresetDescriptorFingerprint(
					current.trustedPresets
				) !== trustedPresetDescriptorFingerprint(next.trustedPresets)
			)
		) {
			throw new TypeError(
				'replica artifact schema does not match the active replica binding'
			);
		}
	}

	/**
	 * Check a result's envelope against its artifact, then stage the scope and
	 * trusted presets it carries. A result from another scope purges the
	 * replica first; `commit` adopts the staged values once it is admitted.
	 */
	stage<TData, TVariables extends GraphqlVariables>(
		artifact: ReplicaOperationArtifact<TData, TVariables>,
		envelope: DistributedProtocolEnvelope,
		source: ReplicaWriteSource
	): StagedAuthority {
		const binding = artifact.protocol;
		if (binding === undefined) {
			protocolInvalid('extensions.distributed');
		}
		if (binding.version !== 1) {
			throw new TypeError('replica artifact protocol version is unsupported');
		}
		if (binding.schemaHash !== envelope.schemaHash) {
			if (this.#scope !== undefined) this.#purge();
			protocolInvalid('extensions.distributed.schemaHash');
		}
		const expectedOperation =
			source === 'live' ? artifact.live?.id : binding.operation;
		if (
			expectedOperation === undefined ||
			envelope.operation !== expectedOperation
		) {
			protocolInvalid('extensions.distributed.operation');
		}
		const scope = this.#stageScope(envelope);
		return {
			scope,
			trustedPresets: this.#stageTrustedPresets(
				envelope.trustedPresets,
				scope,
				artifact
			)
		};
	}

	/** The same for an answer that only says which session it came from, if of this contract. */
	stageSession(envelope: DistributedProtocolEnvelope): StagedAuthority | undefined {
		if (this.#commandContract!.schemaHash !== envelope.schemaHash) return undefined;
		const scope = this.#stageScope(envelope);
		return {
			scope,
			trustedPresets: this.#stageTrustedPresets(envelope.trustedPresets, scope)
		};
	}

	/**
	 * Whether an answer is from a server that does not agree with the one this page is
	 * with: it has a scope that the page was moved off, or the schema of another client.
	 * One for another user or tenant is not: nobody is shown what is no longer theirs.
	 */
	contradicts(
		schemaHash: string,
		answer: Partial<ProtocolGeneration> | undefined
	): boolean {
		const scope = this.#scope;
		if (scope === undefined || answer?.cacheScope === undefined) return false;
		// An older server may name no tenant.
		const { user, tenant = answer.tenant } = scope;
		if (answer.user !== user || (answer.tenant ?? tenant) !== tenant) return false;
		return (
			answer.schemaHash !== schemaHash ||
			(answer.cacheScope !== scope.cacheScope && this.#left.has(answer.cacheScope))
		);
	}

	commit(staged: StagedAuthority): void {
		this.#lent = undefined;
		this.#trustedPresets = staged.trustedPresets;
		this.#scope = staged.scope;
	}

	/**
	 * End the authorization generation: fence everything begun under it and
	 * abort its command dispatches. The owner closes the transports next.
	 */
	close(): void {
		this.#sequence += 1;
		try {
			this.#onDispose?.();
		} catch (error) {
			this.#reportObserverErrors([error]);
		}
		this.#abort.abort();
		this.#abort = new AbortController();
	}

	/** Forget the scope; the bound artifact and command contracts stay. */
	reset(): void {
		this.#lent = undefined;
		this.#trustedPresets = EMPTY_TRUSTED_PRESETS;
		this.#scope = undefined;
	}

	/** Why a dehydrated state of `scope` cannot be hydrated here, if so. */
	hydrationRejection(
		scope: ProtocolGeneration,
		trustedPresets: readonly DistributedTrustedPreset[],
		mode: 'merge' | 'reauthorize'
	): 'invalid' | 'artifact-mismatch' | 'active-scope-mismatch' | undefined {
		const binding = this.#binding;
		if (binding !== undefined && binding.schemaHash !== scope.schemaHash) {
			return 'artifact-mismatch';
		}
		const current = this.#scope;
		if (
			current !== undefined &&
			(
				current.protocolVersion !== scope.protocolVersion ||
				current.schemaHash !== scope.schemaHash ||
				current.authorizationGeneration !== scope.authorizationGeneration ||
				current.cacheScope !== scope.cacheScope
			)
		) {
			return 'active-scope-mismatch';
		}
		if (mode === 'reauthorize' && current === undefined) {
			return 'active-scope-mismatch';
		}
		try {
			const expected =
				binding?.trustedPresets !== undefined
					? binding.trustedPresets
					: this.#commandContract?.trustedPresets;
			if (expected !== undefined) {
				matchReplicaTrustedPresetInventory(expected, trustedPresets);
			}
			if (
				current !== undefined &&
				trustedPresetInventoryFingerprint(this.#trustedPresets) !==
					trustedPresetInventoryFingerprint(trustedPresets)
			) {
				throw new TypeError(
					'trusted presets changed within one authoritative cache scope'
				);
			}
		} catch {
			return 'invalid';
		}
		return undefined;
	}

	/** Adopt the scope of an admitted dehydrated state. */
	hydrate(
		scope: ProtocolGeneration,
		trustedPresets: readonly DistributedTrustedPreset[]
	): void {
		const binding = this.#binding;
		this.#lent = undefined;
		this.#trustedPresets = trustedPresets;
		this.#scope = this.#named(scope);
		this.#binding = Object.freeze({
			version: 1,
			schemaHash: scope.schemaHash,
			...(binding?.surfaceIdentity !== undefined
				? { surfaceIdentity: binding.surfaceIdentity }
				: {}),
			...(binding?.trustedPresets !== undefined
				? { trustedPresets: binding.trustedPresets }
				: {})
		});
	}

	#stageScope(envelope: DistributedProtocolEnvelope): ProtocolGeneration {
		const next: ProtocolGeneration = {
			protocolVersion: 1,
			cacheScope: envelope.cacheScope,
			schemaHash: envelope.schemaHash,
			authorizationGeneration: envelope.authorizationGeneration,
			...(envelope.user === undefined ? {} : { user: envelope.user }),
			...(envelope.tenant === undefined ? {} : { tenant: envelope.tenant })
		};
		const current = this.#lent?.scope ?? this.#scope;
		if (current !== undefined && !sameScope(current, next)) {
			this.#left.add(current.cacheScope);
			this.#purge();
		}
		return this.#named(next);
	}

	/** `next`, or the scope in force if that is the same, with the names that `next` adds. */
	#named(next: ProtocolGeneration): ProtocolGeneration {
		const current = this.#scope;
		return current !== undefined && sameScope(current, next) ? { ...next, ...current } : next;
	}

	#stageTrustedPresets<TData, TVariables extends GraphqlVariables>(
		incoming: readonly DistributedTrustedPreset[],
		nextScope: ProtocolGeneration,
		artifact?: ReplicaOperationArtifact<TData, TVariables>
	): readonly DistributedTrustedPreset[] {
		const presets = canonicalTrustedPresets(incoming);
		try {
			const commandDescriptors = this.#commandContract?.trustedPresets;
			const operationDescriptors =
				artifact === undefined
					? commandDescriptors!
					: validateReplicaOperationBinding(artifact).trustedPresets;
			if (
				commandDescriptors !== undefined &&
				trustedPresetDescriptorFingerprint(operationDescriptors) !==
					trustedPresetDescriptorFingerprint(commandDescriptors)
			) {
				throw new TypeError(
					'operation and command trusted preset contracts differ'
				);
			}
			matchReplicaTrustedPresetInventory(operationDescriptors, presets);
			if (this.#scope === undefined || !sameScope(this.#scope, nextScope)) return presets;
			if (
				trustedPresetInventoryFingerprint(this.#trustedPresets) !==
				trustedPresetInventoryFingerprint(presets)
			) {
				throw new TypeError(
					'trusted presets changed within one authoritative cache scope'
				);
			}
			// The same presets keep their identity: index maintenance reuses
			// what it derived from them while they are unchanged.
			return this.#trustedPresets;
		} catch {
			if (this.#scope !== undefined) this.#purge();
			protocolInvalid('extensions.distributed.trustedPresets');
		}
	}
}
