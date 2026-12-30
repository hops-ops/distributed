import type { RenderFrame, RenderRecording } from './render-recording.ts';

// Fixed simulation inputs keep comparisons independent of the live weather,
// account, system time and browser frame cadence. The camera settles for the
// first 60 frames, orbits, then holds still for the final still image.
export const scenes = {
	market: [20, -60, 20.5, 1, 9.5],
	meadow: [2, -7, 15.4, 3, 3.25],
	forest: [-88, -94, 16.4, 0, 5],
	caverns: [8, -1, 11, 3, 6],
	portrait: [2, -7, 17.2, 3, 2.5],
	sea: [6, 8, 15.4, 3, 10.8]
} as const;

export function referenceRecording(name: keyof typeof scenes,
	terrainSamples: (seed: number, x: number, y: number) => Float32Array): RenderRecording {
	const [rx, ry, hour, weather, distance] = scenes[name];
	const seed = 0x0b1d5eed;
	const terrain = terrainSamples(seed, rx, ry);
	const [x, y, z] = name === 'meadow' ? [-14.5, 9.6, 1.36] : [0, 0, terrain[Math.floor(terrain.length / 2)]];
	const portrait = name === 'portrait';
	const frames: RenderFrame[] = [];
	const player = JSON.stringify([{ k: 'subject', kind: 'player', x, y, rx, ry, z, mine: true,
		hp: 100, avatar: 0, face: portrait ? 1.65 : 0 }]);
	for (let i = 0; i < 240; i++) {
		const t = Math.max(0, Math.min(1, (i - 60) / 150));
		const ms = 1000 / 60;
		const commands: RenderFrame['commands'] = i ? [] : [
			['setFocus', seed, rx, ry], ['worldMode', 0, false, false], ['setDaylight', hour, 0.25, 0, false],
			['setWeather', weather], ['setGrass', 3, 1, name === 'forest' ? 2 : 1, true, 0]
		];
		commands.push(['setFollow', rx * 40 + x, z + (portrait ? 1.55 : 1.2), ry * 40 + y, ms], ['sync', player, ms]);
		frames.push({
			ms, version: 'reference', commands,
			camera: [(portrait ? -0.45 : 2.85) + (portrait ? 0.7 : 2.25) * t, portrait ? 0.16 : 0.32,
				distance, 0, 0, 0, Math.PI / 2, 0]
		});
	}
	return { format: 'mobpit-view-1', habitats: true, airfield: false, practice: 0, avatars: 0, size: [1280, 720, 1], frames };
}
