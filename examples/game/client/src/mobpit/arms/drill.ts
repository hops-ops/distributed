// The Warden is a private practice opponent, as in Meridian. The room
// still accepts the player's shots and throws. Constrain our hit tests to
// their *reported* paths, so the Warden cannot be hit through solid cover.
import type { ArmsHit, GunfireEvent, ThrownEvent } from '#mobpit';
import { ROOM_SIZE } from '../client.ts';
import { fit } from './attachments.ts';
import { type feedback, scene } from './feedback.ts';
import { distance, Pierce, type V3 } from './flight.ts';
import { ReportedPaths } from './reports.ts';
import { damageAt, isGun, loadoutAt } from './loadouts.ts';
import { LIVE, READY, ROUND, OVER, Tally } from './match.ts';
import { MOVES } from './moves.ts';
import { type Fire } from './recap.ts';
import { meetShape, partClass, PART_ZONE, regions, type Part } from './regions.ts';
import { clear, solid } from './sight.ts';
import { BURST, exposure, grenade, harm, kindOf, LIFT, SMOKE } from './thrown.ts';
import { flyRound, TIERS, Warden, WardenLog, type Player, type V } from './warden.ts';
import { NODES, YARD, YARD_ZONE } from './yard-site.ts';

export const WARDEN = 0x3fffffff;
// Matches CRATE_BOARDS in the room. Only crates admit an exit during a private drill.
const CRATE_BOARDS = 50;
const triple = (p: V): V3 => [p.x, p.y, p.z];
export const world = ([x, y, z]: V3): V3 => [YARD.zoneX * ROOM_SIZE + x, YARD.zoneY * ROOM_SIZE + y, z];
const unblocked = (a: V3, b: V3) => solid(scene(world(a)), scene(world(b)));
const sight = (a: V, b: V) => clear(scene(world(triple(a))), scene(world(triple(b))));
type Options = {
	fx: ReturnType<typeof feedback>;
	seed: number;
	tier: number;
	log: WardenLog;
	entity: number;
	tally(f: Fire): void;
	ready(): void;
	finished(won: boolean): void;
};
type Score = [number, number];
const contact = (at: V3, target: number, damage: number, part: Part, down: boolean, round = 0): ArmsHit => ({
	x: at[0],
	y: at[1],
	z: at[2],
	nx: 0,
	ny: 0,
	nz: 1,
	round,
	kind: 5,
	material: 5,
	damage,
	target,
	zone: PART_ZONE[part],
	down
});

export class Drill {
	readonly options: Options;
	readonly brain: Warden;
	readonly #paths = new ReportedPaths();
	readonly scores: Score = [0, 0];
	readonly stats = [new Tally(), new Tally()];
	get shots(): Score {
		return [this.stats[0].shots, this.stats[1].shots];
	}
	get hits(): Score {
		return [this.stats[0].hits, this.stats[1].hits];
	}
	readonly name: string;
	phase = READY;
	round = 1;
	health = 100;
	elapsed = 0;
	left = 2.5;
	took = 2;
	finished = false;
	#sinceHurt = 0;
	#flash = 0;
	#foot = 0;
	#reach = 0;
	#fired = false;
	#facing = 0;
	constructor(options: Options, p: Player) {
		this.options = options;
		this.brain = new Warden({
			nodes: NODES,
			floor: YARD.floor,
			sight,
			traversable: (a, b) => unblocked(triple(a), triple(b)),
			seed: options.seed,
			tier: options.tier
		});
		this.name = 'Warden ' + TIERS[options.tier].rank;
		this.#reset(p);
	}
	#reset(p: Player) {
		this.#paths.clear();
		this.options.ready();
		this.health = 100;
		this.phase = READY;
		this.left = 2.5;
		this.#sinceHurt = this.#foot = this.#reach = this.#flash = 0;
		this.#fired = false;
		this.brain.place(p);
	}
	#finish(side: number) {
		this.took = side;
		if (side < 2) this.scores[side]++;
		if (this.scores.includes(3)) {
			this.phase = OVER;
			this.left = 7;
			this.options.log.record({
				tier: this.options.tier,
				won: side === 0,
				rounds: this.scores,
				seconds: this.elapsed,
				shots: this.shots,
				hits: this.hits,
				at: Date.now()
			});
			this.options.finished(side === 0);
		} else {
			this.phase = ROUND;
			this.left = 3.2;
		}
	}
	#hit(at: V3, points: number, part: Part, fire: Fire, serial?: number, pellet?: number) {
		const damage = Math.min(this.brain.hp, Math.max(1, Math.round(points)));
		const down = this.brain.hurt(damage, part);
		const h = contact(at, WARDEN, damage, part, down, pellet);
		this.stats[0].wound(h, serial, pellet);
		this.options.fx.contacts(YARD_ZONE, [h], true);
		this.options.tally({ ...fire, hits: [h] });
		if (down) this.#finish(0);
	}
	// The room sends the complete beam or each ballistic contact, in
	// order. A pass through a crate resumes at its exit, at reduced power.
	shot(g: GunfireEvent) {
		if (this.phase !== LIVE || g.by !== this.options.entity) return;
		const weapon = loadoutAt(g.slot);
		if (!isGun(weapon)) return;
		const kit = fit(weapon, g.parts);
		if (g.step === 0) {
			this.stats[0].fired(g.shot, kit.pellets);
			this.#fired = true;
		}
		const paths = this.#paths.read(YARD_ZONE, g);
		if (!paths.size) return;
		const b = this.brain;
		const shape = regions('standing', 1.74, b.face);
		for (const [round, trace] of paths) {
			if (this.phase !== LIVE) break;
			if (this.stats[0].landed(g.shot, round)) continue;
			let p = triple(trace.from);
			let flown = trace.flown;
			const pierce = new Pierce(kit.penetration);
			for (let i = 0; i < trace.exits; i++) pierce.through(CRATE_BOARDS);
			for (const h of trace.hits) {
				const q = triple(h), n = distance(q, p);
				if (h.kind === 7) {
					if (!pierce.through(CRATE_BOARDS)) break;
				} else if (n > 1e-4) {
					const dir = q.map((x, i) => (x - p[i]) / n) as V3;
					const met = meetShape(shape, [b.x, b.y, YARD.floor], p, dir, n);
					if (met) {
						const at = p.map((x, i) => x + dir[i] * met.t) as V3;
						// Ballistics::points rounds and caps before the room applies the share.
						const base = damageAt(kit, flown + met.t, partClass(met.part));
						const points = Math.min(100, Math.round(base)) * pierce.share();
						this.#hit(at, points, met.part, g, g.shot, round);
						break;
					}
				}
				p = q;
				flown += n;
			}
		}
	}
	blast(g: ThrownEvent) {
		if (g.by !== this.options.entity || g.what !== BURST || g.kind === SMOKE || this.phase !== LIVE) return;
		const b = this.brain;
		const item = grenade(kindOf(g.kind));
		const hit = exposure(
			[g.x, g.y, g.z + LIFT],
			[b.x, b.y, YARD.floor],
			regions('standing', 1.74, b.face),
			item.radius,
			unblocked
		);
		if (hit)
			this.#hit([b.x, b.y, YARD.floor + 1], harm(item, hit.distance), hit.part, { ...g, slot: 0, weapon: 'Grenade' });
	}
	bash(p: Player) {
		const b = this.brain;
		const angle = Math.atan2(b.y - p.y, b.x - p.x) - p.facing;
		if (this.phase !== LIVE || Math.cos(angle) < Math.cos(MOVES.strikeArc)) return;
		const hit = exposure(
			[p.x, p.y, p.z + p.height * 0.7],
			[b.x, b.y, YARD.floor],
			regions('standing', 1.74, b.face),
			MOVES.strikeReach + 0.25,
			unblocked
		);
		if (hit)
			this.#hit([b.x, b.y, YARD.floor + 1], MOVES.strikePoints, hit.part, {
				...p,
				by: this.options.entity,
				slot: 0,
				hits: [],
				weapon: 'Bash'
			});
	}
	step(dt: number, p: Player) {
		if (this.finished) return;
		this.left -= dt;
		this.elapsed += dt;
		this.#flash = Math.max(0, this.#flash - dt);
		if (this.left <= 0) {
			if (this.phase === OVER) {
				this.finished = true;
				return;
			}
			if (this.phase === ROUND) {
				if (this.took < 2) this.round++;
				this.#reset(p);
			} else if (this.phase === READY) {
				this.phase = LIVE;
				this.left = 90;
			} else this.#finish(this.health > this.brain.hp ? 0 : this.health < this.brain.hp ? 1 : 2);
		}
		if (this.phase !== LIVE) return;
		this.#sinceHurt += dt;
		if (this.#sinceHurt > 4.5) this.health = Math.min(100, this.health + 22 * dt);
		const b = this.brain,
			{ fx, entity, tally } = this.options;
		const before = b.drawn;
		p = { ...p, health: this.health, firing: this.#fired };
		this.#fired = false;
		const out = b.step(dt, p, true);
		const pos = world([b.x, b.y, YARD.floor + 1.32]);
		// A full gait cycle goes from one right heel strike to the next.
		// Count travel rather than time so a stop never adds a phantom step.
		const after = b.drawn;
		const travel = Math.hypot(after.x - before.x, after.y - before.y);
		this.#reach = Math.min(1.1, 0.4 + 0.15 * b.speed);
		const next = this.#foot + travel / this.#reach;
		if (Math.floor(next) > Math.floor(this.#foot)) {
			const left = Math.floor(next) % 2 === 1;
			const offset = left ? 0.13 : -0.13;
			const sole = world([after.x - Math.sin(b.face) * offset, after.y + Math.cos(b.face) * offset, YARD.floor + 0.075]);
			fx.placed('step', sole, left ? 5 : 6, 0.66);
		}
		this.#foot = next % 2;
		for (const c of out.calls) {
			fx.placed('call', pos, c.call === 'reload' ? 1 : 0, 0.78);
			if (c.call === 'reload') fx.placed('magout', pos);
		}
		for (const r of out.rounds) {
			this.#flash = 0.09;
			const serial = this.stats[1].shots + 1;
			this.stats[1].fired(serial, 1);
			const path = flyRound(
				r,
				(from, dir, length) => {
					const t = fx.trace(world(triple(from)), triple(dir), length);
					return t < length ? { t } : undefined;
				},
				p
			);
			const q = path.path[path.path.length - 1];
			const met = path.strike;
			let hit: ArmsHit;
			if (met) {
				const damage = Math.min(this.health, b.wound(r, met.part, path.flown, path.share));
				this.health -= damage;
				this.#sinceHurt = 0;
				hit = contact(q, entity, Math.round(damage), met.part, this.health <= 0);
				this.stats[1].wound(hit, serial);
			} else hit = { ...contact(q, 0, 0, 'torso', false), kind: 1, material: 0 };
			const report: GunfireEvent = {
				...r.from,
				dx: r.dir.x,
				dy: r.dir.y,
				dz: r.dir.z,
				step: 0,
				slot: 4,
				source: '',
				parts: 0,
				shot: serial,
				by: WARDEN,
				hits: [hit]
			};
			fx.gunfire(report, YARD_ZONE);
			tally(report);
			if (this.health <= 0) {
				this.#finish(1);
				break;
			}
		}
		this.#facing = b.face;
	}
	actor() {
		const b = this.brain;
		const pitch = Math.round((Math.max(-1.5, Math.min(1.5, b.aim)) + 1.5) * 85);
		const arms =
			4 | (b.shouldered ? 1 << 12 : 0) | (3 << 15) | (pitch << 18) | (this.#flash ? 3 << 26 : 0) | (b.reload ? 1 << 28 : 0);
		return {
			k: 'range-warden',
			warden: [this.#foot * 0.5, this.#reach],
			kind: 'player' as const,
			avatar: 0,
			rx: YARD.zoneX,
			ry: YARD.zoneY,
			x: b.drawn.x,
			y: b.drawn.y,
			z: YARD.floor,
			face: b.face,
			vx: b.speed * Math.cos(this.#facing),
			vy: b.speed * Math.sin(this.#facing),
			hp: b.hp,
			tier: 0,
			mine: false,
			dead: b.hp <= 0,
			arms,
			ammo: 3 << 28
		};
	}
	diagnostics() {
		const b = this.brain;
		return {
			x: b.x,
			y: b.y,
			z: YARD.floor,
			hp: b.hp,
			doing: b.doing,
			visible: b.clear,
			tier: this.options.tier,
			phase: this.phase,
			shots: this.shots,
			hits: this.hits,
			health: this.health,
			round: this.round,
			score: this.scores
		};
	}
}
