import { PIT_WORLD, type ArmsHit, type GunfireEvent } from '#mobpit';
import { parseRoom, ROOM_SIZE, type MobPitClient, type Vec3 } from '../client.ts';
import type { HabitatSound, SoundCue } from '../habitat-sound.ts';
import { distance, Flight, STEP } from './flight.ts';
import { LOADOUTS } from './loadouts.ts';
import { ReportedPaths } from './reports.ts';
import { BLAST, IMPACT, type ImpactLook, materialOf } from './materials.ts';
import { Grenades, BOUNCE, REST, STUCK, THROW, SMOKE, POUCH, bearingTo } from './thrown.ts';
import { Clouds, drawn } from './smoke.ts';
import { passBy, Suppression } from './suppression.ts';
import { solid, useWorld, type Point } from './sight.ts';

export type Warning = { bearing: number; distance: number };
export type Particle = {
	kind: 'cloud' | 'fragments' | 'mark' | 'water' | 'blast' | 'flash' | 'canister' | 'bolt' | 'rocket' | 'trail';
	age?: number;
	sparks?: number;
	speed?: [number, number];
	sparkLife?: [number, number];
	chips?: ImpactLook['chips'];
	clearance?: number;
	ceiling?: number;
	burst?: boolean;
};

export type Effect = (
	points: Vec3[],
	color: number,
	radius: number,
	ms: number,
	key?: string,
	normal?: Vec3,
	look?: Particle
) => string;
export type FeedbackOptions = {
	pit: MobPitClient;
	sound: HabitatSound;
	signal: AbortSignal;
	effect: Effect;
	reduceFlashes(): boolean;
	hit(damage: number, head: boolean, down: boolean): void;
	/** Zero strength samples the local water surface without raising debris. */
	blast(zone: string, at: Vec3, strength: 0 | 1): number | void;
	knock(strength: number, angle: number): void;
	hurt(bearing: number): void;
};
/** Hold back the first few visual samples of a burst when a slow frame
 * would skip its ignition. Never move a fuse, gameplay smoke or the time
 * of a hit. Hidden tabs and long suspensions should resume in the present. */
export function burstHold(elapsedMs: number, ageMs: number, heldMs: number) {
	if (elapsedMs >= 1500 || ageMs > 950) return 0;
	return Math.max(0, Math.min(520 - heldMs, Math.min(elapsedMs, ageMs) - 80));
}

const clock = () => performance.now() / 1000;
export const scene = (p: Vec3): Point => ({ x: p[0], y: p[2], z: p[1] });
export const position = (p: Point): Vec3 => [p.x, p.z, p.y];
const colour = (c: readonly number[]) =>
	(Math.round(c[0] * 255) << 16) | (Math.round(c[1] * 255) << 8) | Math.round(c[2] * 255);
const base = (zone: string): [number, number] => {
	const [x, y] = parseRoom(zone) ?? [0, 0];
	return [x * ROOM_SIZE, y * ROOM_SIZE];
};
/** A rocket, flown here from its launch until it meets something or the room says where
 * it ended, and then the smoke that it left. */
type Rocket = { flight: Flight; path: Vec3[]; aside: Vec3; born: number; steps: number; met: boolean; ended: number };
const SMOKE_LASTS = 3.6;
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

export function feedback({ pit, sound, signal, effect, reduceFlashes, hit, blast, knock, hurt }: FeedbackOptions) {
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
	const paths = new ReportedPaths();
	const rockets = new Map<string, Rocket>();
	const warnings: Warning[] = [];
	let present = (_entity: number) => true;
	let feels = (_entity: number) => ({ crack: true, suppress: true });
	function clearRound() {
		grenades.clear();
		warnings.length = 0;
		clouds.clear();
		active.clear();
		paths.clear();
		rockets.clear();
	}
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

	function placed(name: SoundCue, at: Vec3, kind = 0, level = 1, listener = ear) {
		if (!enabled || !sound.running) return;
		const metres = distance(at, listener);
		const dx = at[0] - listener[0], dy = at[1] - listener[1];
		const pan = (dx * Math.sin(yaw) - dy * Math.cos(yaw)) / Math.max(0.5, metres);
		const rear = Math.max(0, -(dx * Math.cos(yaw) + dy * Math.sin(yaw)) / Math.max(0.5, metres));
		const blocked = metres > 1 && !solid(scene(listener), scene(at));
		sound.cue(name, { kind, level, pan, metres, enclosure, blocked, rear });
	}

	function fragments(at: Vec3, normal: Vec3, look: ImpactLook, source: 'hit' | 'bounce' | 'burst' = 'hit', ceiling?: number) {
		const { sparks, chips } = look;
		const hot = reduceFlashes() ? 0 : sparks.count;
		const life = Math.max(hot ? sparks.life[1] : 0, chips.count ? chips.life[1] : 0);
		if (!life) return;
		effect([at], source === 'bounce' ? 0x59eeff : colour(sparks.colour), 1, life * 1000, undefined, normal, {
			kind: 'fragments', burst: source === 'burst' || undefined, ceiling, sparks: hot, speed: sparks.power, sparkLife: sparks.life, chips
		});
	}

	// Charges and thrown grenades share one visual response. Their damage,
	// audio, reaction and clocks still come from the two distinct events.
	function burst(p: Vec3, level: number | void, size = 1) {
		const scale = Math.min(2.35, Math.sqrt(size));
		if (level !== undefined) {
			const surface: Vec3 = [p[0], p[1], level];
			fragments(surface, [0, 0, 1], IMPACT.water, 'burst');
			effect([surface], 0xd6faff, 2.5 * scale, 970, undefined, [0, 0, 1], { kind: 'water', burst: true });
			return;
		}
		// Start just clear of the bed. A roof that survived the cut
		// stops the rising fireball and fragments beneath the road.
		const above = trace([p[0], p[1], p[2] + 0.06], [0, 0, 1], 7);
		const ceiling = Number.isFinite(above) ? above + 0.06 : undefined;
		if (!reduceFlashes()) {
			const below = trace(p, [0, 0, -1], 2);
			effect([p], 0xffc363, 2.1 * scale, 1560, undefined, undefined, {
				kind: 'blast', burst: true, ceiling, clearance: Number.isFinite(below) ? below : undefined
			});
		}
		fragments(p, [0, 0, 1], BLAST, 'burst', ceiling);
	}

	function contacts(zone: string, hits: readonly ArmsHit[], mine: boolean, origin?: Vec3, suppress = true) {
		// One compass arc per volley, including multi-pellet impacts. Use
		// the shooter's origin instead of the point on our own capsule.
		if (origin && hits.some((h) => h.kind === 5 && h.damage > 0 && own(zone, h.target))) {
			hurt(bearingTo(scene(ear), scene(origin)).bearing);
		}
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
			fragments(p, normal, look, bounce ? 'bounce' : 'hit');
			const mark = look.mark;
			if (mark && !bounce && h.kind !== 4)
				effect([p], colour(mark.tint), mark.size * 0.5, mark.spreads ? 530 : 4200, undefined, normal, {
					kind: mark.spreads ? 'water' : 'mark'
				});
			near = Math.min(near, distance(p, ear));
			if (h.damage > 0) {
				damage += h.damage;
				head ||= h.zone === 1;
				down ||= h.down;
			}
		}
		if (!mine) {
			if (suppress) suppression.round({ strike: near });
		} else if (damage) {
			stats.damage += damage;
			if (down) stats.down++;
			hit(damage, head, down);
		}
	}

	// A pass can follow a reflection or an exit. Measure only the open leg
	// beside the listener, and play at most one crack per volley.
	function nearMiss(key: string, from: Vec3, end: Vec3, suppress: boolean) {
		if (active.has(key)) return;
		const length = distance(from, end);
		if (length < 1e-4) return;
		const travel = end.map((x, j) => (x - from[j]) / length) as Vec3;
		const pass = passBy(scene(from), scene(travel), scene(end), scene(ear));
		if (!pass || pass.miss >= 3) return;
		if (suppress) suppression.round({ pass: pass.miss });
		placed('whiz', offset(from, travel, pass.along), 0, 0.85);
		active.set(key, clock() + 1);
	}

	function rocket(g: GunfireEvent, zone: string) {
		const key = `${g.source || zone}/${g.by}/${g.shot}`;
		if (g.step === 0) {
			// It leaves the tube on the shoulder, and is on the line of the eye after a while.
			const start = xyz(zone, g);
			const dir: Vec3 = [g.dx, g.dy, g.dz];
			const side = Math.hypot(dir[0], dir[1]) || 1;
			const aside: Vec3 = [(dir[1] / side) * 0.12, (-dir[0] / side) * 0.12, -0.09];
			const from = offset(start, dir, 0.6);
			rockets.set(key, { flight: new Flight(from, dir, LOADOUTS.launcher.speed), path: [offset(from, aside, 1)], aside, born: clock(), steps: 0, met: false, ended: 0 });
			if (!own(g.source || zone, g.by) && !reduceFlashes())
				effect([offset(start, dir, -0.8)], 0xffb060, 0.7, 900, undefined, undefined, { kind: 'blast' });
		}
		const end = g.hits.find((h) => h.kind !== 7);
		const flying = rockets.get(key);
		if (!end || !flying) return;
		if (flying.met) flying.path.pop();
		flying.path.push(xyz(zone, end));
		flying.ended = clock();
	}

	function smoke(key: string, r: Rocket, now: number) {
		const { speed, range } = LOADOUTS.launcher;
		let trail = r.path;
		while (!r.ended && !r.met && (r.steps + 1) * STEP <= now - r.born) {
			const [from, to] = r.flight.step();
			const leg = distance(from, to);
			const way = to.map((v, i) => (v - from[i]) / leg) as Vec3;
			const wall = trace(from, way, leg);
			r.met = wall < Infinity;
			// A few legs are enough for so slight a bend.
			if (r.met) r.path.push(offset(from, way, wall));
			else if (++r.steps % 5 === 0) r.path.push(offset(to, r.aside, Math.max(0, 1 - r.steps / 6)));
		}
		if (!r.ended && !r.met) {
			const late = now - r.born - r.steps * STEP;
			const way = r.flight.velocity.map((v) => v / Math.hypot(...r.flight.velocity)) as Vec3;
			const at = offset(offset(r.flight.at, r.flight.velocity, late), r.aside, Math.max(0, 1 - (r.steps + late / STEP) / 6));
			trail = [...r.path, at];
			effect([at], 0x5e6a3c, 0.15, 50, 'rocket:' + key, way, { kind: 'rocket', age: late });
			if (!reduceFlashes())
				effect([offset(at, way, -0.42)], 0xffa54a, 0.14 + 0.03 * Math.sin(now * 90), 50, 'flame:' + key, undefined, { kind: 'flash', age: 0.1 });
		}
		if (!r.ended && now - r.born > range / speed) {
			r.path = trail;
			r.ended = now;
		}
		effect(trail, 0xffffff, 0.5, 80, 'trail:' + key, undefined, { kind: 'trail', age: now - r.born, speed: [speed, 0] });
	}

	function gunfire(g: GunfireEvent, zone: string) {
		const mine = own(g.source || zone, g.by);
		const start = xyz(zone, g);
		const dir: Vec3 = [g.dx, g.dy, g.dz];
		const laser = g.slot === LOADOUTS.laser.slot;
		const response = feels(g.by);
		if (g.step === 0) {
			if (mine) stats.accepted++;
			else {
				stats.received++;
				placed('shot', start, g.slot | (((g.parts >>> 2) & 3) << 8));
				if (!reduceFlashes() && ((g.parts >>> 2) & 3) !== 1)
					effect([offset(start, dir, 0.69)], laser ? 0x62ecff : 0xffbb62, 0.143, 64, undefined, undefined, {
						kind: 'flash'
					});
			}
		}
		if (g.slot === LOADOUTS.launcher.slot) {
			rocket(g, zone);
			// What it meets goes up in the blast. Only targets count points.
			contacts(zone, g.hits.filter((h) => h.damage > 0), mine, start, response.suppress);
			return;
		}
		for (const [i, path] of paths.read(zone, g)) {
			const origin = xyz(zone, path.from);
			const from = mine && !path.exits
				? offset([start[0] + Math.sin(yaw) * 0.09, start[1] - Math.cos(yaw) * 0.09, start[2] - 0.098], dir, 0.54)
				: origin;
			const points = [from];
			let at = origin;
			const key = zone + ':' + g.source + ':' + g.by + ':' + g.shot;
			for (const h of path.hits) {
				const end = xyz(zone, h);
				if (!mine && response.crack && h.kind !== 7 && i === 0) nearMiss(key, at, end, response.suppress);
				at = end;
				points.push(end);
			}
			if (laser) {
				effect(points, 0x2fbded, 0.024, 525);
				if (!reduceFlashes()) effect(points, 0xbfffff, 0.009, 135);
			} else if (i < 3 && (!mine || g.slot !== 4 || g.shot % 3 === 1)) {
				effect(points, 0xffda88, 0.006, 64);
			}
		}
		contacts(zone, g.hits, mine, start, response.suppress);
	}

	pit.on('gunfire', (g, zone) => {
		if (present(g.by)) gunfire(g, zone);
	});
	pit.on('bash', (r, zone) => {
		if (!r.hit.damage || !present(r.by)) return;
		const mine = own(zone, r.by);
		placed('bashHit', xyz(zone, r.hit), 0, 0.88);
		contacts(zone, [r.hit], mine, xyz(zone, r), feels(r.by).suppress);
	});
	pit.on('thrown', (report, zone) => {
		if (!present(report.by)) return;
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
	pit.on('smoke', (r, zone) => {
		if (r.what || present(r.by)) clouds.heard(r, base(zone), clock());
	});

	return {
		audience(visible: typeof present, response: typeof feels) {
			present = visible;
			feels = response;
		},
		clearRound,
		warnings,
		stats,
		suppression,
		trace,
		placed,
		clouds,
		gunfire,
		contacts,
		burst,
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
				const roof = trace(ear, [0, 0, 1], 24);
				const left = trace(ear, [-Math.sin(yaw), Math.cos(yaw), 0], 24);
				const right = trace(ear, [Math.sin(yaw), -Math.cos(yaw), 0], 24);
				sound.space(left, right, roof);
				const wall = (metres: number) => 1 - Math.min(metres, 9) / 9;
				enclosure = (roof < 10 ? 0.64 : 0.04) + (wall(left) + wall(right)) * 0.18;
				checkAt = now + 0.28;
			}
			for (const [key, time] of active) if (time < now) active.delete(key);
			suppression.step(dt);
			warnings.length = 0;
			for (const [zone, track] of grenades) {
				const [x, y] = base(zone);
				for (const g of track.due(now)) {
					if (!g.burst || !present(g.by)) continue;
					stats.bursts++;
					const p: Vec3 = [g.burst.at[0] + x, g.burst.at[1] + y, g.burst.at[2]];
					placed(g.kind === SMOKE ? 'hiss' : 'blast', p);
					if (g.kind !== SMOKE) {
						const level = blast(zone, g.burst.at, reduceFlashes() ? 0 : 1);
						const d = feels(g.by).suppress ? distance(p, ear) : Infinity;
						if (d < 15) suppression.round({ strike: d });
						if (d < 10) knock(1.5 * (1 - d / 10), yaw - Math.atan2(p[1] - ear[1], p[0] - ear[0]));
						burst(p, level);
					}
					contacts(zone, g.burst.hits, own(zone, g.by), p, feels(g.by).suppress);
				}
				for (const g of track.live.values()) {
					if (now - g.pinned > 18) {
						track.live.delete(g.key);
						continue;
					}
					if (!present(g.by) || (g.hand && own(zone, g.by))) continue;
					const carrier = g.hand ? feet.get(zone + ':' + g.by) : undefined;
					const p = carrier ?? track.at(g, now, (id) => feet.get(zone + ':' + id));
					const world: Vec3 = [p[0] + x, p[1] + y, p[2]];
					if (g.kind !== SMOKE && feels(g.by).suppress) {
						const warning = bearingTo(scene(ear), scene(world));
						if (warning.distance <= POUCH.marker) warnings.push(warning);
					}
					if (g.hand) continue;
					// Release from the hand prop before drawing the world
					// mesh. The track deliberately trails authority by 100 ms.
					const step = track.stepAt(g, now);
					if (own(zone, g.by) && step < 0.8) continue;
					const rest = g.legs.at(-1);
					const age = STEP * (rest?.held ? Math.min(step, rest.step) : step);
					effect(
						[world],
						g.kind === SMOKE ? 0x9eabae : g.kind === 1 ? 0xc4482b : 0x5e6a3c,
						0.05,
						50,
						'grenade:' + zone + ':' + g.key,
						undefined,
						{
							kind: 'canister',
							age
						}
					);
				}
				if (!track.live.size) grenades.delete(zone);
			}
			for (const [key, r] of rockets) {
				if (r.ended && now - r.ended > SMOKE_LASTS) rockets.delete(key);
				else smoke(key, r, now);
			}
			clouds.step(now);
			for (const c of clouds.live.values()) {
				const r = drawn(clouds.ageMs(c, now));
				const p: Vec3 = [c.centre[0] + c.base[0], c.centre[1] + c.base[1], c.centre[2]];
				if (r < 0.001) continue;
				effect([p], 0x899996, r * 1.1, 80, 'smoke:' + c.key, undefined, {
					kind: 'cloud',
					age: clouds.ageMs(c, now) / 1000
				});
			}
		}
	};
}
