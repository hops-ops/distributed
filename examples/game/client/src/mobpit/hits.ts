/** Camera-facing TsubuNova cards for server-confirmed combat moments. */

export const HIT_SHEETS = {
	blade: 0,
	heavy: 0,
	parry: 1,
	block: 1
} as const;

export type HitSheet = keyof typeof HIT_SHEETS;

export const HIT_PLAY: Record<HitSheet, { ms: number; size: number }> = {
	blade: { ms: 340, size: 0.78 },
	heavy: { ms: 400, size: 0.96 },
	parry: { ms: 360, size: 0.88 },
	block: { ms: 320, size: 0.76 }
};

export function hitLook(sheet: HitSheet): { kind: 'hit'; sheet: number } {
	return { kind: 'hit', sheet: HIT_SHEETS[sheet] };
}

/** Classic pit mobs are short boxes. The card sits on the body, not the
 * health bar: tier 1 is 0.9 m tall, and the taller tiers follow the renderer. */
export function mobHitLift(tier: number | undefined): number {
	const height = [0.9, 0.9, 1.5, 2, 2.8][tier ?? 1] ?? 0.9;
	return height * 0.55;
}

/** Above the shoulders. Cross Parry's slash sits low in its tile, so the
 * card origin is raised until the flash meets the raised guard. */
export const DEFENSE_LIFT = 1.78;

/** Combo 3 is the overhead finish. A classic strike drops about 34, so
 * damage alone would mark every hit as heavy. */
export function meleeSheet(combo: number | undefined, _drop: number): HitSheet {
	return combo === 3 ? 'heavy' : 'blade';
}

export function defenseSheet(defense: number | undefined): HitSheet | undefined {
	if (defense === 3) return 'block';
	if (defense === 4) return 'parry';
	return undefined;
}

/** A nearby player is in a melee exchange when the replicated swing is
 * still up, or when the combo chain has not expired. Swing can fall to 0
 * before a slow frame observes the HP drop; combo stays for the chain. */
export function swingingMelee(
	players: readonly { kind: string; swing?: number; combo?: number; rx: number; ry: number; x: number; y: number }[],
	victim: { rx: number; ry: number; x: number; y: number },
	roomSize: number,
	range: number
): { combo?: number } | undefined {
	let best: { combo?: number; distance: number } | undefined;
	for (const player of players) {
		if (player.kind !== 'player' || (!player.swing && !player.combo)) continue;
		const distance = Math.hypot((player.rx - victim.rx) * roomSize + player.x - victim.x, (player.ry - victim.ry) * roomSize + player.y - victim.y);
		if (distance > range) continue;
		if (best === undefined || distance < best.distance) best = { combo: player.combo, distance };
	}
	return best;
}

