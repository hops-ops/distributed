import type { FireHit } from './recap.ts';

// A match at Fathom Yard as the room tells it (ARMS-REQ-020): one on one, two
// teams, or every fighter for themselves, up to the room's limit. No rendering or
// no DOM: the yard draws it, the world asks who is on whose side, and the tests
// read it as the room's events would make it.

/** One on one, two teams, every fighter for themselves (duel.rs `DUEL`, `TEAMS`, `FREE`). */
export const DUEL = 0,
	TEAMS = 1,
	FREE = 2;
/** What `10 + wish` asks of the ground (duel.rs `LEAVE` to `FORM_FREE`). */
export const WISH = { leave: 0, ask: 1, practise: 2, teams: 3, free: 4, edit: 5 } as const;
export type Wish = (typeof WISH)[keyof typeof WISH];
/** Why the room refused an ask (duel.rs `FULL`, `UNDER_WAY`; PitEvent::MatchRefused). */
export const FULL = 1,
	UNDER_WAY = 2,
	UNFIT = 3,
	LATE = 4;
/** Phases (duel.rs). WAITING also covers a match forming. */
export const WAITING = 0,
	READY = 1,
	LIVE = 2,
	ROUND = 3,
	OVER = 4,
	CLOSED = 5;
/** The two ends of the yard, as a team is named: the west end starts at the duel's first mark. */
export const TEAM_NAMES = ['West', 'East'] as const;

/** The room's word about the ground (PitEvent::Duel), as the generated client decodes it. */
export type MatchWord = {
	phase: number;
	round: number;
	mode: number;
	fighters: readonly { entity: number; side: number; health: number; gone: boolean }[];
	/** Names in the fighters' order, only when the roster changed; empty otherwise. */
	names: readonly string[];
	score: ArrayLike<number>;
	took: number;
	ms: number;
	limit: number;
};
export type Fighter = { entity: number; name: string; side: number; health: number; gone: boolean };

/**
 * The fighters of a word, named: from the word's own names when it carries them (and remembered in `known`), from
 * `known` when it does not.
 */
export function fightersOf(word: MatchWord, known: Map<number, string>): Fighter[] {
	return word.fighters.map((f, i) => {
		const name = word.names.length === word.fighters.length ? word.names[i] : (known.get(f.entity) ?? '');
		if (word.names.length === word.fighters.length && f.entity) known.set(f.entity, name);
		return { entity: f.entity, name, side: f.side, health: f.health, gone: f.gone };
	});
}

/** How many sides a match has: two for a duel or teams, one a fighter for a free-for-all. */
export function sidesOf(mode: number, fighters: readonly Fighter[]): number {
	return mode === FREE ? fighters.length : 2;
}

/** What each side is called: a fighter's name, or a team's end and its number of fighters still in the match. */
export function sideNames(mode: number, fighters: readonly Fighter[]): string[] {
	if (mode !== TEAMS) {
		const names = Array.from({ length: sidesOf(mode, fighters) }, () => '');
		for (const f of fighters) names[f.side] = f.name;
		return names;
	}
	return TEAM_NAMES.map((end, side) => `${end} · ${fighters.filter((f) => f.side === side && !f.gone).length}`);
}

/**
 * Each side's health as a share of 100: a fighter's own, or a team's total over all its fighters still in the match
 * (the room calls time on that total, duel.rs `call_time`).
 */
export function sideHealth(mode: number, fighters: readonly Fighter[]): number[] {
	const sides = sidesOf(mode, fighters),
		total = new Array<number>(sides).fill(0),
		count = new Array<number>(sides).fill(0);
	for (const f of fighters) {
		if (f.gone) continue;
		total[f.side] += f.health;
		count[f.side]++;
	}
	return total.map((t, s) => (count[s] ? t / count[s] : 0));
}

/**
 * How a body stands to the traveller during a match: `foe` (both fight, on different sides), `mate` (both fight, on
 * one side), `apart` (it fights and the traveller only watches), or undefined (no match, or it does not fight).
 * A teammate is never an assist's candidate and its rounds never suppress; an onlooker feels nothing of the match.
 */
export type Tie = 'foe' | 'mate' | 'apart';
export function tieOf(fighters: readonly Fighter[] | undefined, me: number | undefined, entity: number): Tie | undefined {
	if (!fighters || entity === me) return;
	const them = fighters.find((f) => f.entity === entity && !f.gone);
	if (!them) return;
	const mine = me === undefined ? undefined : fighters.find((f) => f.entity === me && !f.gone);
	if (!mine) return 'apart';
	return mine.side === them.side ? 'mate' : 'foe';
}

/**
 * Whether a body may be a target of the traveller's rounds as the client draws them, and so a candidate for assist:
 * never a teammate, whose body the room's rounds pass through (duel.rs `opposed`).
 */
export function targetable(tie: Tie | undefined): boolean {
	return tie !== 'mate';
}

/** Whether a body's rounds near the traveller are heard as a crack, and felt as suppression (ARMS-REQ-023). */
export function felt(tie: Tie | undefined) {
	return { crack: tie !== 'apart', suppress: tie !== 'apart' && tie !== 'mate' };
}

/**
 * Whether putting `target` down takes the round for the traveller's side: no fighter of another side would still
 * stand. In a duel every down is the decider; in a larger match only the last of the other sides.
 */
export function decides(fighters: readonly Fighter[] | undefined, me: number | undefined, target: number): boolean {
	const mine = fighters?.find((f) => f.entity === me && !f.gone);
	if (!fighters || !mine) return false;
	return !fighters.some((f) => f.entity !== target && !f.gone && f.health > 0 && f.side !== mine.side);
}

/** What the traveller is told when the room refuses an ask (PitEvent::MatchRefused). */
export function refusal(reason: number, limit: number): string {
	if (reason === FULL)
		return `The match is full: ${limit} fighters is the most the yard admits. Watch, and ask for the next.`;
	if (reason === UNDER_WAY) return 'A match is under way. Nobody joins one in progress: watch, and ask for the next.';
	if (reason === UNFIT) return 'Check the weapons and fittings in Loadout.';
	if (reason === LATE) return 'Match in progress. Your change is saved for the next match.';
	return 'The yard refused.';
}

/** The kind of match in a word or two. */
export function modeName(mode: number): string {
	return mode === TEAMS ? 'Team match' : mode === FREE ? 'Free-for-all' : 'Duel';
}

/**
 * Rows of the board or the summary: every fighter with its side's rounds, ordered as the board reads. Teams by end,
 * the traveller's first; a free-for-all by rounds taken, then by health; fighters who left last.
 */
export function standings(mode: number, fighters: readonly Fighter[], score: ArrayLike<number>, me: number | undefined) {
	const mine = fighters.find((f) => f.entity === me)?.side;
	const rows = fighters.map((f, index) => ({ ...f, index, rounds: score[f.side] ?? 0, me: f.entity === me }));
	return rows.sort((a, b) => {
		if (a.gone !== b.gone) return a.gone ? 1 : -1;
		if (mode === TEAMS && a.side !== b.side) return a.side === mine ? -1 : b.side === mine ? 1 : a.side - b.side;
		if (mode === FREE && a.rounds !== b.rounds) return b.rounds - a.rounds;
		return mode === FREE && a.health !== b.health ? b.health - a.health : a.index - b.index;
	});
}

// Keep the last 32 volleys. Projectiles have at most 32 steps of life,
// so earlier serials can safely be reused when the shot counter wraps.
export class Tally {
	shots = 0;
	hits = 0;
	heads = 0;
	damage = 0;
	readonly #landed = new Map<number, number>();

	fired(serial: number, pellets: number) {
		if (this.#landed.has(serial)) return;
		if (this.#landed.size === 32) this.#landed.delete(this.#landed.keys().next().value!);
		this.#landed.set(serial, 0);
		this.shots += pellets;
	}

	landed(serial: number, pellet: number) {
		return !!((this.#landed.get(serial) ?? 0) & (1 << pellet));
	}

	/** Count a pellet once for accuracy even if it passes through a second
	 * opponent on a later tick. Bash and blast still contribute damage. */
	wound(hit: Pick<FireHit, 'kind' | 'damage' | 'zone'>, serial?: number, pellet = 0) {
		if (hit.kind !== 5 || hit.damage <= 0) return;
		this.damage += hit.damage;
		if (serial === undefined) return;
		if (hit.zone === 1) this.heads++;
		const landed = this.#landed.get(serial);
		if (landed !== undefined && !(landed & (1 << pellet))) {
			this.#landed.set(serial, landed | (1 << pellet));
			this.hits++;
		}
	}

	get accuracy() {
		return this.shots ? Math.round((100 * this.hits) / this.shots) + '%' : '—';
	}
}
