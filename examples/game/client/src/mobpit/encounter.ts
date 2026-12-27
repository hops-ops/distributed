import { ARENA, BUTTON, RUN_PHASES, type PitFields, type PitInput, type RunEvent } from '#mobpit';

// What an arena's run looks like in words. The room decides everything:
// this module only reads its HUD view and its two events.

export type RunState = Pick<PitFields, 'run' | 'wave' | 'left' | 'wait' | 'depth'>;
export type RunLines = { phase: string; title: string; detail: string; ready: boolean };

export const RARITIES = [
	{ name: 'Common', color: 0xc9d1d9 },
	{ name: 'Uncommon', color: 0x4fd67a },
	{ name: 'Rare', color: 0x4f9dff },
	{ name: 'Epic', color: 0xc77dff }
] as const;

export function rarity(index: number) {
	return RARITIES[Math.min(Math.max(index, 0), RARITIES.length - 1)];
}

/** The exclusive input frame that says "ready" from anywhere in the room. */
export function readyFrame(explore: boolean): PitInput {
	return {
		mx: 0, my: 0, yaw: 0, pitch: 0, shot: 0, delayMs: 0,
		buttons: BUTTON.bedOne | BUTTON.bedTwo | BUTTON.noComp | (explore ? BUTTON.explore : 0)
	};
}

/** The banner of an arena room, or nothing in any other room. `ready` is
 * whether a ready frame (or the rune) would do something now. */
export function runLines(state: RunState | undefined): RunLines | undefined {
	const phase = RUN_PHASES[state?.run ?? 0];
	if (state === undefined || phase === undefined || phase === 'none') return undefined;
	const of = `Wave ${state.wave} of ${ARENA.waves}`;
	const deeper = state.depth ? ` · depth ${state.depth + 1}` : '';
	const seconds = Math.ceil(state.wait / 4);
	switch (phase) {
		case 'idle':
			return { phase, ready: true, title: 'Arena' + deeper, detail: 'Stand on the rune or press Enter to begin' };
		case 'telegraph':
			return { phase, ready: false, title: of + deeper, detail: 'Incoming' };
		case 'active':
			return { phase, ready: false, title: of + deeper, detail: `${state.left} left` };
		case 'breather':
			return {
				phase, ready: true, title: `Wave ${state.wave} cleared`,
				detail: `Next wave in ${seconds} s · Enter to start now`
			};
		case 'victory':
			return { phase, ready: true, title: 'Arena cleared' + deeper, detail: 'Enter to go deeper' };
		default:
			return { phase, ready: true, title: 'Wiped', detail: 'Enter to run again' };
	}
}

/** The end-of-run card. */
export function summary(run: RunEvent): { won: boolean; title: string; rows: [string, string][] } {
	const won = run.outcome === 1;
	return {
		won,
		title: won ? 'Arena cleared' : 'Wiped',
		rows: [
			['Waves', `${run.waves} of ${ARENA.waves}`],
			['Kills', String(run.kills)],
			['Damage', String(run.damage)],
			['Loot', String(run.loot)],
			['Depth', String(run.depth + 1)]
		]
	};
}

/** What a mob of an arena's wave is drawn as. */
export type Cast = 'raider' | 'stalker' | 'mauler';

/**
 * The cast of a wave, by the order its mobs were spawned in: a pack of
 * stalkers first, then raiders running with them, then raiders with maulers.
 * Looks only: every mob of a wave fights alike until the director sends
 * archetypes of its own.
 */
export function castOf(wave: number, slot: number): Cast {
	if (wave <= 1) return 'stalker';
	if (wave === 2) return slot % 2 === 0 ? 'raider' : 'stalker';
	return (['mauler', 'raider', 'stalker'] as const)[slot % 3];
}
