import { PIT_WORLD, type ArmsHit, type GunfireEvent } from '#mobpit';
import { parseRoom, ROOM_SIZE, type MobPitClient, type Vec3 } from '../client.ts';
import type { HabitatSound, SoundCue } from '../habitat-sound.ts';
import { distance } from './flight.ts';
import { IMPACT, materialOf } from './materials.ts';
import { Grenades, BOUNCE, REST, STUCK, THROW, SMOKE } from './thrown.ts';
import { Clouds, drawn } from './smoke.ts';
import { passBy, Suppression } from './suppression.ts';
import { solid, useWorld, type Point } from './sight.ts';

export type Effect = (points: Vec3[], color: number, radius: number, ms: number, key?: string, normal?: Vec3) => string;
export type FeedbackOptions = {
	pit: MobPitClient;
	sound: HabitatSound;
	signal: AbortSignal;
	effect: Effect;
	hit(damage: number, head: boolean, down: boolean): void;
	knock(strength: number): void;
};
const clock = () => performance.now() / 1000;
export const scene = (p: Vec3): Point => ({ x: p[0], y: p[2], z: p[1] });
export const position = (p: Point): Vec3 => [p.x, p.z, p.y];
const colour = (c: readonly number[]) =>
	(Math.round(c[0] * 255) << 16) | (Math.round(c[1] * 255) << 8) | Math.round(c[2] * 255);
const base = (zone: string): [number, number] => {
	const [x, y] = parseRoom(zone) ?? [0, 0];
	return [x * ROOM_SIZE, y * ROOM_SIZE];
};
const xyz = (zone: string, p: { x: number; y: number; z: number }): Vec3 => {
	const [x, y] = base(zone);
	return [x + p.x, y + p.y, p.z];
};
export const direction = (yaw: number, pitch: number): Vec3 => [
	Math.cos(yaw) * Math.cos(pitch),
	Math.sin(yaw) * Math.cos(pitch),
	Math.sin(pitch)
];
export const offset = (a: Vec3, d: Vec3, t: number): Vec3 => [a[0] + d[0] * t, a[1] + d[1] * t, a[2] + d[2] * t];

export function feedback({ pit, sound, signal, effect, hit, knock }: FeedbackOptions) {
	const suppression = new Suppression();
	const grenades = new Map<string, Grenades>();
	const clouds = new Clouds((c, p) => [p.x - c.base[0], p.z - c.base[1], p.y]);
	const stats = { accepted: 0, impacts: 0, damage: 0, down: 0, throws: 0, bursts: 0, reflections: 0, received: 0 };
	let ear: Vec3 = [0, 0, 1.5],
		yaw = 0,
		enclosure = 0,
		checkAt = 0;
	let enabled = true;
	const own = (zone: string, by: number) => pit.room() === zone && pit.hello()?.entity === by;
	const active = new Map<string, number>();
	const trace = (from: Vec3, dir: Vec3, range: number) => {
		if (!pit.pures.loaded()) return Infinity;
		const x = Math.round(from[0] / ROOM_SIZE),
			y = Math.round(from[1] / ROOM_SIZE);
		const h = pit.pures.laserPath({
			seed: pit.hello()?.seed ?? PIT_WORLD.defaultSeed,
			roomX: x,
			roomY: y,
			x: from[0] - x * ROOM_SIZE,
			y: from[1] - y * ROOM_SIZE,
			z: from[2],
			dx: dir[0],
			dy: dir[1],
			dz: dir[2]
		})[0];
		if (!h || !(h.nx || h.ny || h.nz)) return Infinity;
		const d = distance(from, [x * ROOM_SIZE + h.x, y * ROOM_SIZE + h.y, h.z]);
		return d < range ? d : Infinity;
	};
	useWorld((p, d, n) => trace(position(p), position(d), n));
	signal.addEventListener(
		'abort',
		() => {
			clouds.clear();
			useWorld(undefined);
		},
		{ once: true }
	);

	function placed(name: SoundCue, at: Vec3, kind = 0, level = 1) {
		if (!enabled || !sound.running) return;
		const metres = distance(at, ear);
		const pan = ((at[0] - ear[0]) * Math.sin(yaw) - (at[1] - ear[1]) * Math.cos(yaw)) / Math.max(0.5, metres);
		const blocked = metres > 1 && !solid(scene(ear), scene(at));
		sound.cue(name, { kind, level, pan, metres, enclosure, blocked });
	}

	function contacts(zone: string, hits: readonly ArmsHit[], mine: boolean) {
		let damage = 0,
			head = false,
			down = false,
			near = Infinity,
			played = 0;
		for (const h of hits) {
			if (!h.kind || h.kind === 7) continue;
			const p = xyz(zone, h);
			const normal: Vec3 = [h.nx, h.ny, h.nz];
			const look = IMPACT[materialOf(h.material)];
			const bounce = h.kind === 3;
			if (bounce) stats.reflections++;
			stats.impacts++;
			if (played++ < 2) {
				const plate = h.kind === 4;
				placed(
					plate ? 'plate' : bounce ? 'ricochet' : 'impact',
					p,
					plate ? Number(h.zone === 1) + 2 * Number(h.down) : h.material,
					played === 1 ? 1 : 0.45
				);
			}
			const c = bounce ? 0x59eeff : colour(look.sparks.count ? look.sparks.colour : look.chips.colour);
			effect([p], c, bounce ? 0.11 : 0.074, 140, undefined, normal);
			const mark = look.mark;
			if (mark && !bounce) effect([offset(p, normal, 0.008)], colour(mark.tint), mark.size * 0.5, 3200);
			near = Math.min(near, distance(p, ear));
			if (h.damage > 0) {
				damage += h.damage;
				head ||= h.zone === 1;
				down ||= h.down;
			}
		}
		if (!mine) suppression.round({ strike: near });
		else if (damage) {
			stats.damage += damage;
			if (down) stats.down++;
			hit(damage, head, down);
		}
	}

	function gunfire(g: GunfireEvent, zone: string) {
		const mine = own(g.source || zone, g.by);
		const start = xyz(zone, g);
		const dir: Vec3 = [g.dx, g.dy, g.dz];
		const laser = g.slot === 8;
		if (g.step === 0) {
			if (mine) stats.accepted++;
			else {
				stats.received++;
				placed('shot', start, g.slot | (((g.parts >>> 2) & 3) << 8));
				effect([offset(start, dir, 0.69)], laser ? 0x62ecff : 0xffbb62, 0.073, 52);
			}
		}
		const traces = new Map<number, Vec3[]>();
		for (const h of g.hits) {
			const key = zone + ':' + g.by + ':' + g.shot + ':' + h.round;
			const from = mine
				? offset([start[0] + Math.sin(yaw) * 0.09, start[1] - Math.cos(yaw) * 0.09, start[2] - 0.098], dir, 0.54)
				: start;
			const points = traces.get(h.round) ?? [from];
			const end = xyz(zone, h);
			if (!mine && points.length === 1 && h.round === 0 && !active.has(key)) {
				const pass = passBy(scene(start), scene(dir), scene(end), scene(ear));
				if (pass && pass.miss < 3) {
					suppression.round({ pass: pass.miss });
					placed('whiz', offset(start, dir, pass.along), 0, 0.85);
					active.set(key, clock() + 1);
				}
			}
			points.push(end);
			traces.set(h.round, points);
		}
		for (const [i, points] of traces) {
			if (laser) {
				effect(points, 0x2fbded, 0.024, 160);
				effect(points, 0xbfffff, 0.009, 90);
			} else if (i < 3 && (!mine || g.slot !== 4 || g.shot % 3 === 1)) {
				effect(points, 0xffda88, 0.006, 64);
			}
		}
		contacts(zone, g.hits, mine);
	}

	pit.on('gunfire', gunfire);
	pit.on('thrown', (report, zone) => {
		let track = grenades.get(zone);
		if (!track) {
			track = new Grenades();
			grenades.set(zone, track);
		}
		track.heard(report, clock());
		if (report.what === THROW) {
			if (own(zone, report.by)) stats.throws++;
			else placed('throw', xyz(zone, report));
		}
		if ([BOUNCE, STUCK, REST].includes(report.what)) placed('clink', xyz(zone, report));
	});
	pit.on('smoke', (r, zone) => clouds.heard(r, base(zone), clock()));

	return {
		stats,
		suppression,
		trace,
		placed,
		clouds,
		gunfire,
		contacts,
		get enclosure() {
			return enclosure;
		},
		get ear() {
			return ear;
		},
		update(at: Vec3, heading: number, dt: number, listen: boolean, feet: Map<string, Vec3>) {
			ear = at;
			yaw = heading;
			enabled = listen;
			const now = clock();
			if (now > checkAt && listen) {
				const roof = trace(ear, [0, 0, 1], 10);
				const left = trace(ear, [-Math.sin(yaw), Math.cos(yaw), 0], 9);
				const right = trace(ear, [Math.sin(yaw), -Math.cos(yaw), 0], 9);
				const wall = (metres: number) => 1 - Math.min(metres, 9) / 9;
				enclosure = (roof < 10 ? 0.64 : 0.04) + (wall(left) + wall(right)) * 0.18;
				checkAt = now + 0.28;
			}
			for (const [key, time] of active) if (time < now) active.delete(key);
			suppression.step(dt);
			for (const [zone, track] of grenades) {
				const [x, y] = base(zone);
				for (const g of track.due(now)) {
					if (!g.burst) continue;
					stats.bursts++;
					const p: Vec3 = [g.burst.at[0] + x, g.burst.at[1] + y, g.burst.at[2]];
					placed(g.kind === SMOKE ? 'hiss' : 'blast', p);
					if (g.kind !== SMOKE) {
						knock(Math.min(1, 4 / Math.max(0.01, distance(p, ear))));
						effect([p], 0xffc363, 0.74, 118);
						effect([p], 0xffae46, 0.87, 306, undefined, [0, 0, 1]);
					}
					contacts(zone, g.burst.hits, own(zone, g.by));
				}
				for (const g of track.live.values()) {
					if (now - g.pinned > 18) {
						track.live.delete(g.key);
						continue;
					}
					if (g.hand) continue;
					const p = track.at(g, now, (id) => feet.get(zone + ':' + id));
					effect(
						[[p[0] + x, p[1] + y, p[2]]],
						g.kind === SMOKE ? 0xc9ebdb : 0xf97242,
						0.088,
						50,
						'grenade:' + zone + ':' + g.key
					);
				}
				if (!track.live.size) grenades.delete(zone);
			}
			clouds.step(now);
			for (const c of clouds.live.values()) {
				const r = drawn(clouds.ageMs(c, now));
				const p: Vec3 = [c.centre[0] + c.base[0], c.centre[1] + c.base[1], c.centre[2]];
				if (r < 0.001) continue;
				effect([p], 0x899996, r * 0.94, 80, 'smoke:' + c.key);
				for (let i = 0; i < 9; i++) {
					const a = i * 2.4 + now * 0.16;
					const d: Vec3 = [0.62 * Math.cos(a), 0.62 * Math.sin(a), 0.42 * Math.sin(a * 2.32)];
					effect(
						[offset(p, d, r)],
						i % 2 ? 0x9ca8a4 : 0x899491,
						r * (0.39 + 0.05 * Math.cos(i + now * 2)),
						80,
						'puff:' + c.key + ':' + i
					);
				}
			}
		}
	};
}
