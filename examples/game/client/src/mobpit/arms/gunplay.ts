// How a field weapon handles between the trigger and the room's verdict:
// timing, spread, view kick, reload stages, sprint recovery and heat.
// No renderer or network access, so the same step runs in node tests.
import { LOADOUTS, gun, isGun, type Gun, type GunId, type LoadoutId } from './loadouts.ts';
import { fit } from './attachments.ts';
import { FLOURISH, type Flourish } from './hands.ts';
import { SUPPRESSION } from './suppression.ts';
import { MOVES } from './moves.ts';

export type Intent = {
	/** Trigger and aim are held states. The rest are presses this frame. */
	fire: boolean;
	ads: boolean;
	reload: boolean;
	melee: boolean;
	/** The body is sprinting right now. */
	sprint: boolean;
	/** Ground speed as a fraction of walking pace. */
	speed: number;
	airborne: boolean;
	low: boolean;
	/** Lying flat (a crawl). `low` is also set. */
	prone?: boolean;
	/** The hold-breath control is held (Shift or the left stick click behind a scope). */
	breath?: boolean;
	/** Inspect was pressed this frame. */
	inspect?: boolean;
	/** Suppression now, 0 to 1 (suppression.ts): a scope sways more under it. Nothing else reads it, so outside a scope it moves nothing. */
	suppressed?: number;
	/** Hands are busy: swimming, climbing, a menu or a grapple. */
	blocked: boolean;
	/** The weapon is mounted on cover: recoil climbs `MOUNT.kick` as far and the scope sways `MOUNT.sway` as much. */
	mounted?: boolean;
	/** The feet came down from a jump or a fall this frame: the cone widens for `MOVES.landing`. */
	landed?: boolean;
	/** Sliding: fired at the hip only, the cone as wide as in the air. */
	sliding?: boolean;
	/**
	 * Standing at Fathom Range's recoil wall, outside any match: a single round leaves along the
	 * sights (no cone, no bloom; a shotgun keeps its pellets' spread). The kick follows
	 * the weapon's own pattern without its random part, so two bursts of one
	 * weapon held alike leave the same marks. Nothing else sets it; a match is never fired this way.
	 */
	pattern?: boolean;
};

/**
 * Mounted on cover: the share of the climb and of the sway that is left. The spec halves the climb;
 * "most sway removed" is taken as 85% of it.
 */
export const MOUNT = { kick: 0.5, sway: 0.15 } as const;
/** Landing: the air's spread added at the touchdown, eased to nothing over `MOVES.landing`. */
export const LANDING = { spread: 1 } as const;

/**
 * Scope sway: how far the scoped rifle's line wanders, in
 * degrees, by stance, while the eye is through the scope. Moving scales the
 * stance's own sway up to `moving` at walking pace. A held breath steadies it
 * to `breath` of itself for at most `hold` seconds; the lungs then refill over
 * `refill` seconds from empty, and until they are full the sway is worse than
 * at rest, by up to `winded` again when empty.
 */
export const SWAY = {
	standing: 0.42,
	crouched: 0.24,
	prone: 0.1,
	moving: 1.2,
	breath: 0.15,
	hold: 4,
	refill: 5,
	winded: 0.9,
	settle: 6
} as const;
export type Breath = {
	/** Seconds of held breath left. */
	lungs: number;
	holding: boolean;
	/** Held to the end: no breath can be held again until the lungs are full. */
	gasping: boolean;
};

/** Where the line has wandered at `time` for an amplitude, degrees right and up. Deterministic and independent of the frame rate. */
export function swayAt(time: number, amplitude: number) {
	const w = 2 * Math.PI;
	return {
		x: amplitude * (0.8 * Math.sin(w * 0.31 * time) + 0.2 * Math.sin(w * 0.77 * time + 1)),
		y: amplitude * (0.55 * Math.sin(w * 0.47 * time + 0.5) + 0.15 * Math.sin(w * 1.13 * time))
	};
}

export type Shot = {
	id: number;
	weapon: GunId;
	/** Gunplay clock at the shot, which can precede the end of the frame. */
	at: number;
	/** Bore movement since the last rendered view, including any drift of a shell.
	 * The room scatters the pellets around this centre. */
	centre: { x: number; y: number };
	/** Each projectile's offset from the aim, degrees right and up. */
	pellets: { x: number; y: number }[];
	ads: number;
	/** Cone half-angle used, for the reticle and receipts. */
	cone: number;
};

export type Cue =
	| 'dry'
	| 'equip'
	| 'reload'
	| 'magout'
	| 'magin'
	| 'shell'
	| 'rack'
	| 'loaded'
	| 'vent'
	| 'cooled'
	| 'bash'
	| 'bashHit'
	| 'empty';

export type Reload = {
	/** Seconds into the current stage and its length. */
	time: number;
	length: number;
	stage: 'mag' | 'start' | 'shell' | 'finish';
	/** Started from an empty weapon, so it ends by chambering a round. */
	empty: boolean;
	/** Rounds are in the weapon. The rest of the motion can be cut short. */
	loaded: boolean;
	marks: number;
};

const BUFFER = 0.14;
const clamp = (v: number, lo = 0, hi = 1) => Math.max(lo, Math.min(hi, v));

/** Only the on-wire sequence and the room's copy of the pattern wrap. */
export const serial = (id: number) => ((id - 1) % 1023) + 1;

// The room's scatter() uses the aim bit. The player can move the centre
// of a shell, but even crouching can't squeeze the eight pellets together.
function shellRadius(g: Gun, ads: number, sliding?: boolean) {
	if (g.pellets === 1) return 0;
	return ads > 0.5 && !sliding ? g.spread.ads : g.spread.hip;
}

/** Deterministic per-shot scatter. The room can repeat it from the shot id. */
export function scatter(seed: number) {
	let s = (Math.imul(seed, 2654435761) ^ 0x9e3779b9) >>> 0;
	return () => {
		s = (Math.imul(s, 1664525) + 1013904223) >>> 0;
		return s / 4294967296;
	};
}

/** `count` offsets spread evenly by area through a cone of `radius` degrees. */
export function pattern(seed: number, count: number, radius: number) {
	const next = scatter(seed);
	return Array.from({ length: count }, () => {
		const r = radius * Math.sqrt(next()),
			a = 2 * Math.PI * next();
		return { x: r * Math.cos(a), y: r * Math.sin(a) };
	});
}

export class Gunplay {
	weapon: LoadoutId = 'fists';
	readonly ammo: Record<GunId, { mag: number; reserve: number }> = {
		pistol: { mag: 12, reserve: 48 },
		rifle: { mag: 8, reserve: 32 },
		assault: { mag: 30, reserve: 90 },
		shotgun: { mag: 6, reserve: 24 },
		laser: { mag: 0, reserve: 0 },
		launcher: { mag: 1, reserve: 19 }
	};
	time = 0;
	/** 0 at the hip, 1 on the sights. */
	ads = 0;
	/** 0 holstered, 1 ready. While a change of weapon lowers the old one, how far it is still up. */
	raise = 1;
	/**
	 * A change of weapon: the weapon in hand goes down for the put-away time of the one
	 * the room last knew in hand, `left` of `length` seconds, from `from` of the way up; then `to` rises
	 * for its draw. Nothing fires, aims or reloads meanwhile.
	 */
	stow?: { to: LoadoutId; left: number; length: number; from: number };
	/** Inspecting, or readying at a match's first draw: yields at once to the trigger, the sights, a reload or a strike. */
	flourish?: Flourish;
	#readying = false;
	sprintOut = 0;
	bloom = 0;
	heat = 0;
	venting = 0;
	reload?: Reload;
	bash?: { time: number; length: number; landed: boolean };
	burst = 0;
	lastShot = -9;
	shotId = 0;
	fireHeld = false;
	/** The scope's sway now: degrees the line has wandered right and up of the look, and its amplitude. */
	readonly sway = { x: 0, y: 0, amplitude: 0 };
	readonly breath: Breath = { lungs: SWAY.hold, holding: false, gasping: false };
	/** Rounds changed locally at this time. Room counts are ignored briefly after. */
	touched = -9;
	#next = 0;
	#wasFire = false;
	#fireAt = -9;
	#reloadAt = -9;
	#meleeAt = -9;
	#emptyAt = -9;
	// The weapon responds on input ticks. The view may be several ticks
	// behind, or present the same tick several times at high frame rates.
	#kick = { up: 0, side: 0 };
	#climbed = { up: 0, side: 0 };
	#shownSway = { x: 0, y: 0 };
	/** When the feet last came down from a jump or a fall. */
	#landedAt = -9;
	#rng = scatter(1);

	/**
	 * The parts fitted to each firearm (attachments.ts), as the room last said it keeps them: its
	 * parts bytes. Empty outside the yard's room and before the room answers, and every weapon is its own.
	 */
	parts: Partial<Record<GunId, number>> = {};
	/** A firearm as this simulation fires it: with its fitted parts. */
	gunOf(id: GunId): Gun {
		return fit(id, this.parts[id] ?? 0);
	}
	get gun(): Gun | undefined {
		return isGun(this.weapon) ? this.gunOf(this.weapon) : undefined;
	}
	get mag() {
		return isGun(this.weapon) ? this.ammo[this.weapon].mag : 0;
	}
	get reserve() {
		return isGun(this.weapon) ? this.ammo[this.weapon].reserve : 0;
	}
	/** Sprinting has to stop before the weapon can come up. */
	get wantsWalk() {
		return this.fireHeld || this.time - this.#fireAt < BUFFER;
	}
	get ready() {
		return this.raise >= 1 && !this.stow && this.sprintOut <= 0 && !this.bash && this.venting <= 0;
	}
	/** The weapon the room is told is in hand: the one being changed to, while the old one goes down. */
	get target(): LoadoutId {
		return this.stow?.to ?? this.weapon;
	}
	/** Fraction of the whole reload, for a meter. */
	get reloading() {
		const r = this.reload;
		return r ? clamp(r.time / r.length) : 0;
	}

	/**
	 * Change weapon. A firearm the room knew in hand is put away first, for its whole put-away time, then
	 * the new one is drawn: never sooner than the room's draw gate (arms.rs `drawn_after`) lets it fire.
	 */
	equip(id: LoadoutId, cues?: Cue[]) {
		const leaving = this.target;
		if (id === leaving) return;
		const away = isGun(leaving) ? this.gunOf(leaving).putAway : 0;
		if (away > 0) {
			this.stow = { to: id, left: away, length: away, from: this.raise };
			this.reload = undefined;
			this.bash = undefined;
			this.flourish = undefined;
			this.burst = 0;
			this.#fireAt = this.#reloadAt = this.#meleeAt = -9;
			cues?.push('equip');
			return;
		}
		this.#change(id, cues);
	}

	/** Start the readying motion when the next weapon is up: the first draw of a match. */
	readyNext() {
		this.#readying = true;
	}

	#change(id: LoadoutId, cues?: Cue[]) {
		this.stow = undefined;
		this.flourish = undefined;
		if (id === this.weapon) {
			this.raise = 0;
			return;
		}
		this.weapon = id;
		this.reload = undefined;
		this.bash = undefined;
		this.raise = 0;
		this.ads = 0;
		this.burst = 0;
		this.bloom = 0;
		this.venting = 0;
		if (id === 'fists') this.resetAim();
		this.#next = this.time;
		this.#fireAt = this.#reloadAt = this.#meleeAt = -9;
		cues?.push('equip');
	}

	/** Lower the old weapon, then raise the new one with what is left of the frame. Returns the seconds of draw this frame. */
	#lower(dt: number, cues: Cue[]) {
		const s = this.stow;
		if (!s) return dt;
		s.left -= dt;
		if (s.left > 0) {
			this.raise = (s.from * s.left) / s.length;
			return 0;
		}
		this.#change(s.to, cues);
		return -s.left;
	}

	/** Adopt the room's count unless a local shot or reload is still in flight. */
	sync(id: GunId, mag: number, reserve: number) {
		if (this.time - this.touched < 0.9 || (this.reload && this.weapon === id)) return;
		const a = this.ammo[id];
		a.mag = mag;
		a.reserve = reserve;
	}

	/** Current cone half-angle in degrees. */
	cone(intent: Pick<Intent, 'speed' | 'airborne' | 'low' | 'sliding' | 'pattern'>) {
		const g = this.gun;
		if (!g) return 0;
		const shell = shellRadius(g, this.ads, intent.sliding);
		if (intent.pattern) return shell;
		const s = g.spread,
			aimed = this.ads * this.ads * (3 - 2 * this.ads);
		const base = shell ? 0 : s.hip + (s.ads - s.hip) * aimed;
		const moving = s.move * clamp(intent.speed, 0, 1.6) * (1 - 0.72 * aimed);
		// A landing costs accuracy for a quarter of a second: the air's spread, easing out. A slide is as wide as the air.
		const landing = 1 - clamp((this.time - this.#landedAt) / MOVES.landing);
		const air =
			intent.airborne || intent.sliding
				? s.air * (1 - 0.45 * aimed)
				: landing > 0
					? s.air * LANDING.spread * landing * (1 - 0.45 * aimed)
					: 0;
		const stance = intent.low && !intent.airborne ? s.crouch : 1;
		return shell + Math.max(0, (base + moving + this.bloom * (1 - 0.78 * aimed)) * stance + air);
	}

	/** A new spawn or a holster no longer owns the previous camera. */
	resetAim() {
		this.#climbed.up = this.#climbed.side = this.#kick.up = this.#kick.side = 0;
		this.#shownSway.x = this.#shownSway.y = this.sway.x = this.sway.y = this.sway.amplitude = 0;
	}

	/** Recover only the interval after the hold ends, up to the shot or
	 * the tick boundary. No render callback can shorten this interval. */
	#recover(g: Gun, from: number, until: number) {
		const start = this.lastShot + Math.max(0.09, g.interval * 1.35);
		const dt = until - Math.max(from, start);
		if (dt <= 0) return;
		const keep = Math.exp(-dt * g.kick.recover);
		this.#kick.up *= keep;
		this.#kick.side *= keep;
	}

	/** Render one increment of the kick and scope sway in degrees. */
	viewKick(dt: number) {
		const k = 1 - Math.exp(-dt * 42);
		const up = (this.#kick.up - this.#climbed.up) * k;
		const side = (this.#kick.side - this.#climbed.side) * k;
		this.#climbed.up += up;
		this.#climbed.side += side;
		const x = this.sway.x - this.#shownSway.x;
		const y = this.sway.y - this.#shownSway.y;
		this.#shownSway.x = this.sway.x;
		this.#shownSway.y = this.sway.y;
		return { up: up + y, side: side + x };
	}

	/** The player's own correction. Pulling against the climb spends it, so
	 * recentring never drags a held aim below its target. */
	steer(up: number, side: number) {
		const spend = (value: number, pull: number) =>
			value * pull >= 0 ? value : Math.abs(pull) >= Math.abs(value) ? 0 : value + pull;
		const c = this.#climbed;
		const u = spend(c.up, up);
		const s = spend(c.side, side);
		this.#kick.up = spend(this.#kick.up, u - c.up);
		this.#kick.side = spend(this.#kick.side, s - c.side);
		c.up = u;
		c.side = s;
	}

	/** The sway the stance and pace call for, before breath and the scope's blend. */
	static swayFor(intent: Pick<Intent, 'speed' | 'low' | 'prone'>) {
		const base = intent.prone ? SWAY.prone : intent.low ? SWAY.crouched : SWAY.standing;
		return base * (1 + (SWAY.moving / SWAY.standing - 1) * clamp(intent.speed));
	}

	/** Breath and sway for this step. Only a scoped weapon on its sights sways or lets the breath be held. */
	#breathe(dt: number, intent: Intent, g: Gun | undefined) {
		const b = this.breath,
			scoped = !!g?.scope && this.ads > 0.5;
		b.holding = !!intent.breath && scoped && !b.gasping && b.lungs > 0;
		if (b.holding) {
			b.lungs = Math.max(0, b.lungs - dt);
			if (b.lungs === 0) {
				b.holding = false;
				b.gasping = true;
			}
		} else {
			b.lungs = Math.min(SWAY.hold, b.lungs + (dt * SWAY.hold) / SWAY.refill);
			if (b.lungs >= SWAY.hold) b.gasping = false;
		}
		const breath = b.holding ? SWAY.breath : 1 + SWAY.winded * (1 - b.lungs / SWAY.hold);
		const aimed = g?.scope ? this.ads * this.ads * (3 - 2 * this.ads) : 0;
		// Under fire a scope sways more: a factor on the sway, so at the hip and on an open sight, where there is none, it adds none.
		const target =
			Gunplay.swayFor(intent) *
			breath *
			aimed *
			(1 + SUPPRESSION.sway * clamp(intent.suppressed ?? 0)) *
			(intent.mounted ? MOUNT.sway : 1);
		const a = (this.sway.amplitude += (target - this.sway.amplitude) * (1 - Math.exp(-dt * SWAY.settle)));
		Object.assign(this.sway, swayAt(this.time, a));
	}

	startReload(cues?: Cue[]) {
		const g = this.gun;
		if (!g || !isGun(this.weapon) || this.reload || this.bash || g.heat || this.raise < 1 || this.stow) return false;
		const a = this.ammo[this.weapon];
		if (a.mag >= g.magazine || a.reserve <= 0) return false;
		const empty = a.mag === 0;
		this.reload = g.singly
			? { time: 0, length: g.singly.start, stage: 'start', empty, loaded: false, marks: 0 }
			: { time: 0, length: empty ? g.reloadEmpty : g.reload, stage: 'mag', empty, loaded: false, marks: 0 };
		cues?.push('reload');
		return true;
	}

	#advanceReload(dt: number, intent: Intent, cues: Cue[]) {
		const r = this.reload,
			g = this.gun;
		if (!r || !g || !isGun(this.weapon)) return;
		const a = this.ammo[this.weapon];
		r.time += dt;
		const p = r.time / r.length;
		const mark = (bit: number, at: number, cue: Cue) => {
			if (p >= at && !(r.marks & bit)) {
				r.marks |= bit;
				cues.push(cue);
			}
		};
		if (r.stage === 'mag') {
			mark(1, 0.12, 'magout');
			mark(2, g.loaded, 'magin');
			if (p >= g.loaded && !r.loaded) {
				const n = Math.min(a.reserve, g.magazine - a.mag);
				a.mag += n;
				a.reserve -= n;
				r.loaded = true;
				this.touched = this.time;
				cues.push('loaded');
			}
			if (r.empty) mark(4, 0.86, 'rack');
			if (p >= 1) this.reload = undefined;
			return;
		}
		const s = g.singly!;
		if (r.stage === 'start' && p >= 1)
			Object.assign(r, { stage: 'shell', time: 0, length: s.shell, marks: 0, loaded: false });
		else if (r.stage === 'shell') {
			if (p >= g.loaded && !r.loaded) {
				a.mag++;
				a.reserve--;
				r.loaded = true;
				this.touched = this.time;
				cues.push('shell', 'loaded');
			}
			if (p >= 1) {
				const more = a.mag < g.magazine && a.reserve > 0 && !intent.fire && this.time - this.#fireAt > BUFFER;
				Object.assign(
					r,
					more
						? { time: 0, length: s.shell, marks: 0, loaded: false }
						: { stage: 'finish', time: 0, length: s.finish, marks: 0, loaded: true }
				);
			}
		} else if (r.stage === 'finish') {
			if (r.empty) mark(1, 0.3, 'rack');
			if (p >= 1) this.reload = undefined;
		}
	}

	step(dt: number, intent: Intent) {
		const shots: Shot[] = [],
			cues: Cue[] = [];
		const from = this.time;
		this.time += dt;
		if (intent.landed) this.#landedAt = this.time;
		const drawing = this.#lower(dt, cues);
		const g = this.gun;
		const pressed = intent.fire && !this.#wasFire;
		this.#wasFire = intent.fire;
		this.fireHeld = intent.fire && !intent.blocked;
		if (pressed) this.#fireAt = this.time;
		if (intent.reload) this.#reloadAt = this.time;
		if (intent.melee) this.#meleeAt = this.time;
		this.raise = Math.min(1, this.raise + drawing / (g?.draw ?? 0.3));
		// The trigger, the sights, a reload or a strike cut a flourish in the frame they come.
		if (
			this.flourish &&
			(intent.fire || intent.ads || intent.reload || intent.melee || intent.sprint || intent.blocked || !g)
		)
			this.flourish = undefined;
		if (!g || !isGun(this.weapon) || intent.blocked) {
			if (g) this.#recover(g, from, this.time);
			this.ads = Math.max(0, this.ads - dt / 0.12);
			this.bloom = 0;
			this.#breathe(dt, intent, undefined);
			if (intent.blocked) this.reload = this.bash = undefined;
			return { shots, cues };
		}
		const a = this.ammo[this.weapon];

		// A sprint has to finish lowering the weapon before it fires.
		if (intent.sprint && this.ads < 0.05) this.sprintOut = g.sprintOut;
		else this.sprintOut = Math.max(0, this.sprintOut - dt);

		if (this.bash) {
			this.bash.time += dt;
			if (!this.bash.landed && this.bash.time >= 0.11) {
				this.bash.landed = true;
				cues.push('bashHit');
			}
			if (this.bash.time >= this.bash.length) this.bash = undefined;
		} else if (
			this.time - this.#meleeAt < BUFFER &&
			this.raise >= 1 &&
			!this.stow &&
			!(this.reload && !this.reload.loaded && this.reload.stage === 'mag' && this.reload.time / this.reload.length > 0.25)
		) {
			this.#meleeAt = -9;
			this.reload = undefined;
			this.bash = { time: 0, length: 0.52, landed: false };
			cues.push('bash');
		}

		if (g.heat) {
			if (this.venting > 0) {
				this.venting = Math.max(0, this.venting - dt);
				this.heat = Math.max(0, this.heat - dt / g.heat.vent);
				if (this.venting === 0) {
					this.heat = 0;
					cues.push('cooled');
				}
			} else if (this.time - this.lastShot > 0.45) this.heat = Math.max(0, this.heat - g.heat.cool * dt);
		}

		// Reload on request, or by itself shortly after the last round.
		const wantsReload =
			this.time - this.#reloadAt < BUFFER ||
			(a.mag === 0 &&
				a.reserve > 0 &&
				!g.heat &&
				this.time - this.#emptyAt > 0.22 &&
				(!intent.fire || this.time - this.lastShot > 0.4));
		if (wantsReload && !this.reload && !this.bash && this.raise >= 1 && this.startReload(cues)) this.#reloadAt = -9;
		if (this.reload || this.bash) this.flourish = undefined;
		// Once the rounds are in, the trigger cuts the rest of the motion.
		const r = this.reload;
		if (
			r &&
			(pressed || (g.automatic && intent.fire)) &&
			a.mag > 0 &&
			(r.loaded || r.stage === 'start' || r.stage === 'shell') &&
			(r.stage !== 'mag' || r.loaded)
		) {
			this.reload = undefined;
			this.#next = Math.max(this.#next, this.time);
		}
		this.#advanceReload(dt, intent, cues);

		const aiming = intent.ads && !this.reload && !this.bash && this.raise >= 1 && !this.stow && this.venting <= 0;
		this.ads = clamp(this.ads + (aiming ? dt / g.adsTime : -dt / (g.adsTime * 0.8)));
		this.#breathe(dt, intent, g);

		if (this.time - this.lastShot > g.kick.reset) this.burst = 0;
		if (this.time - this.lastShot > Math.max(0.1, g.interval * 1.2))
			this.bloom = Math.max(0, this.bloom - g.spread.settle * dt);

		// Inspect from a weapon at rest; readying when a match's first draw is up.
		if (this.ready && !this.reload && !this.flourish && this.ads < 0.05 && !intent.fire && !intent.ads) {
			if (this.#readying) this.flourish = { kind: 'ready', time: 0, length: FLOURISH.ready };
			else if (intent.inspect) this.flourish = { kind: 'inspect', time: 0, length: FLOURISH.inspect };
		}
		if (this.ready) this.#readying = false;
		const f = this.flourish;
		if (f && (f.time += dt) >= f.length) this.flourish = undefined;

		const semi = this.time - this.#fireAt < BUFFER;
		let trigger = g.automatic ? intent.fire : semi;
		let guard = 0;
		let advanced = from;
		while (trigger && this.ready && !this.reload && guard++ < 4) {
			const at = Math.max(this.#next, from);
			if (at > this.time) break;
			if (!g.heat && a.mag <= 0) {
				if (pressed || semi) {
					cues.push('dry');
					this.#fireAt = -9;
				}
				if (this.#emptyAt < this.lastShot) this.#emptyAt = this.time;
				this.#next = this.time + 0.2;
				break;
			}
			const id = ++this.shotId;
			const cone = this.cone(intent);
			const shell = shellRadius(g, this.ads, intent.sliding);
			const pellets = shell ? pattern(serial(id), g.pellets, shell) : pattern(id, 1, cone);
			this.#recover(g, advanced, at);
			advanced = at;
			// The camera already contains the climb and sway it has shown.
			// Apply only the difference, even for two shots between frames.
			const centre = {
				x: this.#kick.side - this.#climbed.side + this.sway.x - this.#shownSway.x,
				y: this.#kick.up - this.#climbed.up + this.sway.y - this.#shownSway.y
			};
			if (shell && cone > shell) {
				// A separate seed keeps the landing or movement penalty independent
				// of the first pellet. Only this centre travels in the command.
				const [drift] = pattern(-id, 1, cone - shell);
				centre.x += drift.x;
				centre.y += drift.y;
			}
			for (const p of pellets) {
				p.x += centre.x;
				p.y += centre.y;
			}
			shots.push({ id, weapon: this.weapon, at, centre, pellets, ads: this.ads, cone });
			this.lastShot = at;
			this.touched = this.time;
			this.#next = at + g.interval;
			if (g.heat) {
				this.heat += g.heat.shot;
				if (this.heat >= 1) {
					this.heat = 1;
					this.venting = g.heat.vent;
					cues.push('vent');
				}
			} else if (--a.mag === 0) {
				this.#emptyAt = this.time;
				cues.push('empty');
			}
			const k = g.kick,
				n = k.pattern.length;
			const step = k.pattern[this.burst < n ? this.burst : k.loop + ((this.burst - k.loop) % Math.max(1, n - k.loop))];
			const scale = (1 + (g.kick.ads - 1) * this.ads) * (intent.low ? 0.86 : 1) * (intent.mounted ? MOUNT.kick : 1);
			const jitter = intent.pattern ? 0 : k.jitter;
			const wobble = () => 1 + jitter * (this.#rng() * 2 - 1);
			this.#kick.up += step[0] * scale * wobble();
			this.#kick.side += (step[1] * wobble() + (this.#rng() - 0.5) * jitter * step[0] * 0.4) * scale;
			this.burst++;
			this.bloom = Math.min(g.spread.max, this.bloom + g.spread.bloom);
			if (!g.automatic) {
				this.#fireAt = -9;
				trigger = false;
			}
		}
		this.#recover(g, advanced, this.time);
		return { shots, cues };
	}
}
