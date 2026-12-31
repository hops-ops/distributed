import type { RenderFrame, RenderRecording } from './render-recording.ts';

// Use the ordinary renderer boundary for every take. Changes of zone,
// poses, lighting, combat and damage never go back to a server.
export const scenes = {
	market: [20, -60, 20.5, 1, 9.5],
	meadow: [2, -7, 15.4, 3, 3.25],
	forest: [4, 0, 15.4, 2, 5],
	caverns: [9, -1, 11, 3, 6],
	portrait: [2, -7, 17.2, 3, 3],
	sea: [6, 8, 15.4, 3, 10.8],
	combat: [20, -60, 18.6, 2, 6.5],
	doorway: [23, -6, 12, 3, 9],
	flight: [428, -106, 14, 3, 10]
} as const;

const seed = 0x0b1d5eed;
const side = 40;
const ms = 1000 / 60;
const clamp = (n: number) => Math.max(0, Math.min(1, n));

function combat(i: number, commands: RenderFrame['commands']) {
	const first = 94;
	const lifetime = 860;
	const elapsed = (i - first) * ms;
	if (i === first) {
		// Coppercross Guild Hall, lot 2, ground storey, south bay 1.
		// Two-bit grade 3 takes out the same masonry the live city test hits.
		const city = Array(129).fill(0);
		city[128] = 3 << 2;
		commands.push(['observePieces', JSON.stringify([{ rx: 20, ry: -60, damage: [], city, loose: [] }])]);
	}
	// Use the grenade volume from arms/feedback.ts. A surface normal
	// selects an impact disc, which cannot contain a volumetric blast.
	if (elapsed < 0 || elapsed >= lifetime + ms) return;
	commands.push(['effects', JSON.stringify(elapsed >= lifetime ? [] : [{
		id: 'breach', points: [[20 * side + 8.75, -60 * side + 4.9, 0.8]],
		color: 0xffc363, radius: 1.56, born: first * ms, opacity: 1,
		look: { kind: 'blast', age: elapsed / lifetime, clearance: 0.8 }
	}])]);
}

export function referenceRecording(name: keyof typeof scenes,
	terrainSamples: (seed: number, x: number, y: number) => Float32Array): RenderRecording {
	const [rx, ry, hour, weather, distance] = scenes[name];
	const airfield = name === 'flight';
	const habitats = !airfield && name !== 'doorway';
	const portrait = name === 'portrait';
	const environmentOnly = airfield || name === 'sea' || name === 'caverns';
	const ground = habitats ? terrainSamples(seed, rx, ry) : [0];
	const center = ground[Math.floor(ground.length / 2)];
	const [x, y, z] = name === 'meadow' || portrait ? [-14.5, 9.6, 1.36] :
		name === 'combat' ? [8.75, 1.9, 0] : [0, 0, center];
	const frames: RenderFrame[] = [];
	for (let i = 0; i < 240; i++) {
		// Warm up for 60 frames. The final target arrives at frame 211.
		// Camera smoothing can continue while that target stays fixed.
		const t = clamp((i - 60) / 150);
		const commands: RenderFrame['commands'] = [];
		if (i === 0) {
			commands.push(['setFocus', seed, rx, ry]);
			if (habitats) commands.push(['worldMode', 0, false, false], ['setDaylight', hour, 0.25, 0, false],
				['setWeather', weather], ['setGrass', 3, 1, name === 'forest' ? 2 : 1, true, 0]);
		}
		let target = [rx * side + x, z + 1.2, ry * side + y];
		let yaw = 2.85 + 2.25 * t;
		let pitch = 0.32;
		let look = Math.PI / 2;
		const player = { k: 'subject', kind: 'player', x, y, rx: Number(rx), ry: Number(ry), z, mine: true,
			hp: 100, avatar: 0, face: 0, vx: 0 };
		const actors = environmentOnly ? [] : [player];
		if (portrait) {
			// Film the remote Vesper from eye height as the rig turns.
			// First person keeps the lens clear of the ordinary orbit stop.
			if (i === 0) commands.push(['setView', 'first']);
			player.mine = false;
			look = Math.PI - 0.42 + 0.7 * t;
			target = [target[0] - 0.85 * Math.cos(look), z + 1.05, target[2] - 0.85 * Math.sin(look)];
		} else if (name === 'sea') {
			target[1] = 1.5;
			pitch = 0.25;
		} else if (name === 'doorway') {
			const offset = 14 + 12 * t;
			const room = Number(offset >= 20);
			if (i === 135) commands.push(['setFocus', seed, rx + 1, ry]);
			player.x = offset - side * room;
			player.rx = rx + room;
			player.vx = t > 0 && t < 1 ? 4.8 : 0;
			target[0] = rx * side + offset;
			yaw = 1.5 * Math.PI + 0.22 * t;
			actors.push({ ...player, k: 'visitor', mine: false, avatar: 1,
				rx: rx + 1, x: -12 - 6 * t, y: 1.4, vx: -2.4, face: Math.PI });
		} else if (airfield) {
			yaw = 0.25 + 1.08 * t;
			pitch = 0.26 + 0.12 * t;
			target = [rx * side + 42 * t, 38 + 64 * t, ry * side - 10 + 215 * t];
		} else if (name === 'combat') {
			yaw = 0.2 - 0.35 * t;
			pitch = 0.18;
			combat(i, commands);
		}
		commands.push(['setFollow', target[0], target[1], target[2], i === 0 ? 2000 : ms],
			['sync', JSON.stringify(actors), ms]);
		frames.push({ ms, version: 'reference', commands, camera: [yaw, pitch, distance, 0, 0, 0, look, 0] });
	}
	return {
		format: 'mobpit-view-1', habitats, airfield, practice: 0,
		...(environmentOnly ? {} : { avatars: 0 }), size: [1280, 720, 1], frames
	};
}
