import { WEATHER } from '../generated/mobpit/index.ts';

export const SKY: Record<string, { clear: string; clearM: number; fadeM: number; light: number }> = {
	storm: { clear: '#1c2230', clearM: 12, fadeM: 34, light: 0.7 },
	rain: { clear: '#2e3a4a', clearM: 16, fadeM: 40, light: 0.8 },
	clearing: { clear: '#56708c', clearM: 24, fadeM: 50, light: 0.95 },
	clear: { clear: '#8fc3f0', clearM: 36, fadeM: 70, light: 1.1 }
};

/** Light tint per biome (highlands, steppe, forest, meadow). */
export const BIOME_LIGHT = ['#d6dcea', '#ffe1b3', '#b9dfb4', '#eaf6cf'];

/** Fog and darkness of the current room, from its borough and boss proximity. */
export function roomSkyAt(weather: number, bossDistance: number) {
	const sky = SKY[WEATHER[weather] ?? 'storm'] ?? SKY.storm!;
	const near = Math.max(0, 1 - bossDistance / 6);
	const close = 1 - 0.5 * near;
	return { clear: sky.clear, clearM: sky.clearM * close, fadeM: sky.fadeM * close, light: sky.light * (1 - 0.2 * near), near };
}
