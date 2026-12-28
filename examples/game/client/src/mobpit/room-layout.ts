import type { PitRoomContext, PitRoomLayout } from '#mobpit';

/**
 * Reuse the immutable Wasm layout across doorway prediction, proximity
 * checks and drawing. Keep a 5×5 neighborhood per client. Live damage,
 * players and terrain edits travel separately on the room connections.
 */
export function cacheRoomLayouts(generate: (at: PitRoomContext) => PitRoomLayout) {
	const layouts = new Map<string, PitRoomLayout>();
	return (at: PitRoomContext): PitRoomLayout => {
		const key = `${at.seed}:${at.x}:${at.y}`;
		const layout = layouts.get(key) ?? generate(at);
		layouts.delete(key);
		layouts.set(key, layout);
		if (layouts.size > 25) layouts.delete(layouts.keys().next().value!);
		return layout;
	};
}
