// One owner of the foreground, input mode and cue routing for the standalone
// game and signed-in host. Fixed-step decisions go on the existing command
// clock. Rendering, listening and mouse turns follow the browser frame.
import { BUTTON, PIT_RULES, type PitInput, type PlayerFields } from '#mobpit';
import { activeGamepad } from '../../shared/input.ts';
import { ROOM_SIZE, TIERS, type MobPitClient, type Vec3 } from '../client.ts';
import type { HabitatSound, SoundCue } from '../habitat-sound.ts';
import { armsSettings } from './arms-settings.ts';
import { codeAt, fitted } from './attachments.ts';
import { ArmsPerf } from './perf.ts';
import { armed, enlist, DEG, grenadeWord, height, inventory, wrap } from './command.ts';
import { controls } from './controls.ts';
import { direction, feedback, scene, type Effect } from './feedback.ts';
import { Emphasis } from './emphasis.ts';
import { Focus, FOCUS, focusWanted, radii } from './focus.ts';
import { Gunplay, SWAY, type Intent } from './gunplay.ts';
import { ease, flourishPose, PULLED, smooth, wallTarget } from './hands.ts';
import { createHud } from './hud.ts';
import { leanFit, leanToward, leanWanted, LEAN_REACH } from './lean.ts';
import { load, save, matchKit, type Kit } from './loadout.ts';
import { gun, GUN_IDS, isGun, loadoutAt, type GunId } from './loadouts.ts';
import { rack, charge, HANDS, isCharge, type Item, type Sector } from './rack.ts';
import type { Carried } from './shapes.ts';
import { focalRatio, verticalFov, zoomedFov } from './look.ts';
import { CloseStrike } from './close.ts';
import { MOVES, slideStick } from './moves.ts';
import { lensShown, opticWanted, surroundFov } from './optic.ts';
import { Rumble, type Sought } from './pad-aim.ts';
import { reach } from './sight.ts';
import { StanceKeys, type Stand } from './stances.ts';
import { darkening } from './suppression.ts';
import { grenade, KIND_NAMES, SMOKE, type Kind } from './thrown.ts';
import { kickStrength, ViewMotion } from './view-motion.ts';
import { training } from './training.ts';
import { Harbour } from './harbour.ts';
import { destination, visit } from './yard-site.ts';
import { Walkthrough, type Where } from './walkthrough.ts';

type View = {
	streetRide(): string | undefined;
	setRange(tick: number, fallen: number): void;
	view(): string;
	setView(view: string): void;
	look(dx: number, dy: number): void;
	aimYaw(): number;
	aimPitch(): number;
	setFirearm(json: string): void;
	firearmStats(): Uint32Array;
};
type Actor = {
	k: string;
	x: number;
	y: number;
	z: number;
	rx: number;
	ry: number;
	tier: number;
	kind: 'player' | 'mob' | 'ghost' | 'resident' | 'aircraft';
	drive?: number;
	mine: boolean;
	dead: boolean;
	hp: number;
	vx?: number;
	vy?: number;
	vz?: number;
	airborne?: boolean;
	travel?: number;
	arms?: number;
	ammo?: number;
	face?: number;
	tie?: 'mate' | 'foe' | 'apart';
};
type Options = {
	travel: boolean;
	defending(): boolean;
	fighting(): boolean;
	pit: MobPitClient;
	view(): View;
	signal: AbortSignal;
	params: URLSearchParams;
	drawn: boolean;
	sound: HabitatSound;
	audio?: HTMLInputElement;
	canvas: HTMLCanvasElement;
	effect: Effect;
	debris(zone: string, at: Vec3, strength: 0 | 1): number | void;
	playersReady(): boolean;
	paused(): boolean;
	/** The weapon wheel is open. */
	choosing(): boolean;
	reduced(): boolean;
};
const STEP = 1 / 30;
const PIXEL = 0.0025;
const storage = () => {
	try {
		return globalThis.localStorage;
	} catch {
		return undefined;
	}
};
const read = (key: string, fallback: number) => {
	try {
		const value = storage()?.getItem('mobpit.arms.' + key);
		return value != null && Number.isFinite(Number(value)) ? Number(value) : fallback;
	} catch {
		return fallback;
	}
};
const write = (key: string, n: number) => {
	try {
		storage()?.setItem('mobpit.arms.' + key, String(n));
	} catch {
		/* Session only. */
	}
};
const grounded = (mode: number) => [0, 4].includes(mode & 7);

export function fieldArms(o: Options) {
	const { pit, view, canvas, params, signal, sound } = o;
	const kit = load(storage()),
		settings = armsSettings(),
		walk = new Walkthrough(storage());
	const perf = new ArmsPerf();
	const close = new CloseStrike();
	const emphasis = new Emphasis();
	let latched = false;
	const stanceKeys = new StanceKeys(),
		motion = new ViewMotion(),
		focus = new Focus();
	const rumble = new Rumble(() => settings.values.rumble);
	let preference: Kit | undefined;
	let play = new Gunplay();
	play.parts = kit.parts;
	let id: GunId | undefined,
		previous = kit.sidearm;
	let saved = 'third',
		volume = Math.min(1, Math.max(0, read('volume', 0.83))),
		mute = false;
	let seed = read('seed', 0) >>> 0,
		sceneActive = false,
		away = false;
	let lastHp = 0,
		stepAt = 0,
		nextBeat = 0,
		steps = 0,
		hp = 100;
	let stance: Stand,
		lean = 0,
		speed = 0,
		strafe = 0,
		vertical = 0,
		air = false,
		travel = 0,
		sprint = false;
	let focal = 1,
		turnX = 0,
		turnY = 0;
	let mounted = false,
		mountYaw = 0,
		mountPitch = 0,
		wall = 0,
		sprintMix = 0;
	let slide = 0,
		rest = 0,
		vector = [0, 0],
		throws = 0,
		released = -Infinity,
		pin = 0,
		smoke = false,
		// The trigger throws: a grenade was taken from the wheel.
		throwing = false;
	let counts = inventory((2 << 24) | (1 << 26)),
		kind: Kind = kit.grenade;
	let heldPin = false;
	let fired: { weapon: GunId; at: number } | undefined;
	let lastIntent: Intent = {
		ads: false,
		fire: false,
		sprint: false,
		speed: 0,
		low: false,
		airborne: false,
		blocked: false,
		melee: false,
		reload: false
	};
	let targets: Sought[] = [];
	let lastActor: Actor | undefined;
	const feet = new Map<string, Vec3>();
	const moving = new Map<string, { x: number; y: number; steps: number; last: number }>();
	const stanceCode = () => (slide > 0 ? 1 : stance === 'crawl' ? 2 : stance === 'sneak' ? 1 : 0);
	// A grapple occupies the controls. The street and the listener keep moving.
	const paused = () => o.paused() || document.hidden;
	const busy = () => o.fighting() || paused();
	const soundOn = () => !mute && volume > 0;
	const options = () => settings.values;
	const reduceFlashes = () => o.reduced() || options().reduceFlashes;
	const shake = () => o.reduced() || options().viewMotion !== 'full';
	const activate = () => {
		if (!soundOn() || sound.running || busy() || navigator.userActivation?.hasBeenActive === false) return;
		void sound.start().catch(() => {
			mute = true;
			hud.note('Audio unavailable on this device');
		});
	};
	const cue = (name: SoundCue, kind = 0, level = 1, pan = 0) => {
		if (name === 'reload') perf.first('reload');
		if (soundOn()) sound.cue(name, { level, pan, kind, enclosure: fx.enclosure });
	};
	const report = (weapon: GunId, heat = 0, floor = 0) => {
		const texture = weapon === 'laser' ? Math.round(heat * 15) << 10 : codeAt(kit.parts[weapon] ?? 0, 'muzzle') << 8;
		// Bits 14–16 carry the landing surface for local ejected cases.
		cue('shot', gun(weapon).slot | texture | (floor << 14));
	};
	const fx = feedback({
		pit,
		signal,
		sound,
		effect: o.effect,
		reduceFlashes,
		blast(zone, at, strength) {
			perf.first('blast');
			return o.debris(zone, at, strength);
		},
		hit(damage, head, down) {
			if (!id) return;
			perf.first('hit');
			hud.hit(damage, head, down);
			cue(down ? 'down' : head ? 'head' : 'hit');
			if (down) rumble.play(activeGamepad(), 'kill');
		},
		hurt(bearing) {
			if (id) hud.hurt(bearing);
		},
		knock(strength, angle) {
			if (id) motion.knock(angle, strength);
		}
	});

	function reset() {
		input.clear();
		stanceKeys.reset();
		stance = undefined;
		motion.reset();
		focus.reset();
		lean = 0;
		slide = rest = pin = 0;
		released = -Infinity;
		heldPin = false;
		fired = undefined;
		close.cancel();
		latched = false;
		mounted = sprint = false;
		turnX = turnY = 0;
	}
	function equip(next: GunId) {
		if (preference && next !== kit.primary && next !== kit.sidearm) {
			hud.note('Match kit locked · G to swap');
			return;
		}
		throwing = false;
		if (!id) {
			saved = view().view();
			view().setView('first');
			activate();
			reset();
			play.readyNext();
			lastHp = 0;
		}
		if (id === next) return;
		if (id) previous = id;
		latched = mounted = false;
		close.cancel();
		id = next;
		play.equip(next);
		hud.selected(next);
		cue('equip');
	}
	function stow() {
		if (!id) return;
		practice.leave();
		emphasis.reset();
		reset();
		id = undefined;
		throwing = false;
		rumble.stop(activeGamepad());
		if (document.pointerLockElement === canvas) document.exitPointerLock();
		view().setFirearm('');
		sceneActive = false;
		view().setView(saved);
		const fresh = new Gunplay();
		fresh.shotId = play.shotId;
		Object.assign(fresh.ammo, play.ammo);
		fresh.parts = kit.parts;
		play = fresh;
		hud.show(false, busy());
		sound.listener(0, 0, soundOn() ? volume : 0);
	}
	/** From the wheel. What it does not know is not carried here, and leaves the hands empty. */
	function take(next: Carried) {
		if (next === 'grenade' || next === 'smoke') {
			if (!id) equip(kit.primary);
			throwing = true;
			smoke = next === 'smoke';
		} else if (GUN_IDS.includes(next as GunId)) equip(next as GunId);
		else stow();
	}
	/** What the wheel offers: in a match only the kit, and nothing that digs where the floor is fixed. */
	function offer(next: Carried): Item | undefined {
		if (next === 'hands') return HANDS;
		if (isCharge(next)) return destination(pit.room()) === 'field' ? charge(next) : undefined;
		if (next === 'grenade' || next === 'smoke') {
			const left = next === 'smoke' ? counts.smoke : counts.grenades;
			return {
				id: next,
				name: KIND_NAMES[next === 'smoke' ? SMOKE : kit.grenade],
				stock: `× ${left}`,
				use: { keys: 'Hold click', pad: 'Hold RT' }
			};
		}
		if (preference && next !== kit.primary && next !== kit.sidearm) return undefined;
		const g = gun(next);
		return { id: next, name: g.name, stock: g.heat ? 'No limit' : `${play.ammo[next].mag} / ${play.ammo[next].reserve}` };
	}
	const hud = createHud(
		{
			settings,
			travel: o.travel ? (place) => visit(place) : undefined,
			place: () => destination(pit.room()),
			kit,
			equip,
			stow,
			pause() {
				reset();
			},
			locked: () => !!preference,
			store() {
				if (preference) return;
				save(kit, storage());
				practice.changed();
			},
			fit(current, parts) {
				if (preference || !fitted(current, parts)) return;
				kit.parts[current] = parts;
				const ammo = play.ammo[current],
					cap = play.gunOf(current).magazine;
				if (ammo.mag > cap) {
					ammo.reserve += ammo.mag - cap;
					ammo.mag = cap;
				}
				play.reload = undefined;
				if (id === current) play.raise = 0;
				cue('rack');
				save(kit, storage());
				practice.changed();
			},
			seed(value) {
				if (value !== undefined) {
					seed = value >>> 0;
					write('seed', seed);
					cue('magin');
				}
				return seed;
			},
			results: () => practice.results(),
			audition(weapon) {
				activate();
				report(weapon);
			},
			sound(value) {
				if (value !== undefined) {
					volume = value;
					mute = false;
					write('volume', value);
					sound.listener(0, 0, volume);
					activate();
				}
				return mute ? 0 : volume;
			},
			tutorial() {
				if (!walk.start()) hud.note('Walkthrough completed');
			}
		},
		signal
	);
	const practice = training({
		pit,
		fx,
		signal,
		view,
		params,
		store: storage(),
		seed: () => seed,
		sound: () => cue('call'),
		ready() {
			if (!id) return;
			reset();
			play.resetAim();
			if (id !== kit.primary) play.readyNext();
			equip(kit.primary);
			hud.refresh();
		},
		lockKit(word) {
			// Keep the player's own choice for the next match. The room may
			// already have locked the previous fit when the last edit arrived.
			preference ??= { ...kit };
			Object.assign(kit, matchKit(word, preference));
			play.parts = kit.parts;
			hud.close();
			if (id) equip(kit.primary);
		},
		unlockKit() {
			if (!preference) return;
			Object.assign(kit, preference);
			play.parts = kit.parts;
			preference = undefined;
			hud.refresh();
		},
		winningHit: () => emphasis.start(options().viewMotion, reduceFlashes()),
		note: hud.note
	});
	const input = controls({
		press: (at) => perf.press(at),
		training: practice.action,
		canvas,
		signal,
		options,
		equip,
		stow,
		paused: busy,
		choosing: o.choosing,
		interactOnY: () => o.defending() || !!o.view().streetRide(),
		modal: () => hud.modal,
		current: () => id,
		primary: () => kit.primary,
		paired: () => !!preference,
		previous: () => equip(id === kit.primary ? kit.sidearm : id === kit.sidearm ? kit.primary : previous),
		panel: hud.open,
		navigate: hud.navigate,
		skip: () => walk.skip(),
		gesture: activate,
		aim: () => ({ yaw: view().aimYaw(), pitch: view().aimPitch(), ads: play.ads, focal }),
		turn(yaw, pitch) {
			const camera = view();
			if (mounted) {
				const x = wrap(camera.aimYaw() - mountYaw),
					y = camera.aimPitch() - mountPitch;
				yaw = Math.max(-MOVES.mountYaw, Math.min(MOVES.mountYaw, x + yaw)) - x;
				pitch = Math.max(-MOVES.mountPitch, Math.min(MOVES.mountPitch, y + pitch)) - y;
			}
			play.steer(pitch / DEG, -yaw / DEG);
			camera.look(-yaw / PIXEL, -pitch / PIXEL);
			turnX -= yaw;
			turnY += pitch;
		}
	});
	o.audio?.addEventListener(
		'change',
		() => {
			mute = !o.audio?.checked;
		},
		{ signal }
	);
	const unwatch = settings.subscribe((values) => {
		if (values.reduceFlashes || values.viewMotion === 'off') emphasis.reset();
		if (!values.rumble) rumble.stop(activeGamepad());
	});
	signal.addEventListener(
		'abort',
		() => {
			unwatch();
			rumble.stop(activeGamepad());
		},
		{ once: true }
	);
	const desired = params.get('weapon');
	const startWith = GUN_IDS.find((k) => desired === k || desired === String(gun(k).slot));
	if (o.drawn || startWith || params.get('fps') === '1') equip(startWith ?? kit.primary);
	if (params.get('walkthrough') === '1') walk.start();

	function step(base: PitInput, body: PlayerFields): PitInput {
		const selection = practice.selection(o.playersReady);
		if (selection === null) return { ...base, mx: 0, my: 0, buttons: BUTTON.explore };
		if (selection) return enlist(hud.modal || practice.hold ? { ...base, mx: 0, my: 0 } : base, kit, selection);
		if (!id) {
			if (!practice.pending) return base;
			return armed(base, {
				smoke: kit.smoke,
				id: kit.primary,
				parts: kit.parts[kit.primary] ?? 0,
				seed,
				ads: false,
				sprint: false,
				stance: 0,
				lean: 0,
				reload: false,
				jump: false,
				strike: false,
				delay: 0,
				gear: practice.gear()
			});
		}
		const unavailable = busy() || input.away || !grounded(body.travel) || !!lastActor?.dead || body.dead;
		if (unavailable || hud.modal || practice.hold) {
			if (!away) reset();
			away = true;
			play.step(STEP, {
				...lastIntent,
				blocked: true,
				ads: false,
				fire: false,
				sprint: false,
				reload: false,
				melee: false
			});
			const idle = { ...base, mx: 0, my: 0, buttons: BUTTON.explore, yaw: wrap(base.yaw) };
			if (unavailable && !practice.pending)
				return grounded(body.travel)
					? idle
					: { ...base, buttons: base.buttons & (BUTTON.jump | BUTTON.dive | BUTTON.interact | BUTTON.explore) };
			return armed(idle, {
				smoke: kit.smoke,
				id,
				seed,
				parts: kit.parts[id] ?? 0,
				ads: false,
				sprint: false,
				stance: 0,
				lean: 0,
				reload: false,
				jump: false,
				strike: false,
				delay: 0,
				gear: practice.gear()
			});
		}
		away = false;
		const opts = options(),
			keys = input.sample();
		if (throwing) {
			keys.grenade ||= keys.fire;
			keys.fire = false;
		}
		const time = play.time;
		const fwd = direction(base.yaw, base.pitch);
		const movingNow = Math.hypot(base.mx, base.my) > 20;
		const landed = air && body.air === 0;
		if (landed) {
			motion.land(Math.abs(vertical));
			cue('land');
		}
		air = body.air > 0;
		vertical = body.vz;
		speed = Math.hypot(body.vx, body.vy);
		strafe = (base.mx * Math.sin(base.yaw) - base.my * Math.cos(base.yaw)) / 127;
		if (keys.low && !stanceKeys.held) {
			if (sprint && speed >= MOVES.slideFrom && !rest && !air) {
				slide = MOVES.slideTicks;
				rest = MOVES.slideRest;
				vector = [base.mx, base.my];
				cue('slide');
			}
			stance = stanceKeys.press(time, opts.crouch, stance);
		}
		if (!keys.low && stanceKeys.held) stance = stanceKeys.release(time, opts.crouch, stance);
		stance = stanceKeys.frame(time, opts.crouch, stance);
		if (keys.jump) {
			stance = undefined;
			slide = 0;
			stanceKeys.moved(time);
		}
		if (rest) rest--;
		if (slide > 0) {
			const scale = slideStick(MOVES.slideTicks - slide);
			base = { ...base, mx: Math.round(vector[0] * scale), my: Math.round(vector[1] * scale) };
			slide--;
		}
		const a = stanceCode();
		if (keys.kind && !pin) {
			if (smoke ? counts.grenades : counts.smoke) {
				smoke = !smoke;
				hud.note(KIND_NAMES[smoke ? SMOKE : kit.grenade], 750);
			} else hud.note(smoke ? 'No grenades left' : 'No smoke left', 850);
		}
		if (!pin) {
			if (smoke && !kit.smoke && !counts.smoke) smoke = false;
			kind = smoke ? SMOKE : kit.grenade;
		}
		const count = kind === SMOKE ? counts.smoke : counts.grenades;
		if (keys.grenade && !heldPin && !pin) {
			if (count > 0) {
				pin = time + STEP;
				cue('pin');
			} else hud.note('Pouch empty', 700);
		}
		heldPin = keys.grenade;
		let gear = practice.gear();
		if (pin && kind === 0 && time - pin >= grenade(0).fuse) pin = 0;
		if (pin && !gear) {
			const hold = keys.grenade && time - pin < 7.5;
			gear = grenadeWord(kind, hold, keys.ads);
			if (!hold) {
				pin = 0;
				throws++;
				released = time;
				cue('throw');
			}
		}
		sprint = keys.sprint && !a && !air && movingNow && !keys.ads && !play.wantsWalk && !keys.fire && !gear;
		const low = a > 0;
		const wanted = leanWanted(keys, { sprinting: sprint, air, prone: a === 2, sliding: slide > 0 });
		const upright: Vec3 = [
			fx.ear[0] - Math.sin(base.yaw) * lean * LEAN_REACH,
			fx.ear[1] + Math.cos(base.yaw) * lean * LEAN_REACH,
			fx.ear[2]
		];
		lean = leanToward(lean, wanted, STEP);
		if (lean)
			lean = leanFit(
				{ lean, stance: low ? 'crouched' : 'standing', facing: base.yaw, height: low ? 1.3 : 1.74 },
				scene(upright),
				reach
			);
		const obstruction = fx.trace(fx.ear, fwd, 0.65);
		const restLine: Vec3 = [fx.ear[0], fx.ear[1], fx.ear[2] - 0.32];
		const canBrace =
			!movingNow &&
			!air &&
			!slide &&
			!gear &&
			!pin &&
			(keys.mount || latched || (keys.ads && keys.melee)) &&
			(obstruction < MOVES.mountReach ||
				fx.trace(restLine, fwd, MOVES.mountReach) < MOVES.mountReach ||
				fx.trace(fx.ear, [Math.sin(base.yaw), -Math.cos(base.yaw), 0], MOVES.mountReach) < MOVES.mountReach ||
				fx.trace(fx.ear, [-Math.sin(base.yaw), Math.cos(base.yaw), 0], MOVES.mountReach) < MOVES.mountReach);
		if (!canBrace || !keys.ads) latched = false;
		const toggle = keys.melee && (mounted || (keys.ads && canBrace));
		if (toggle) latched = !mounted;
		const brace = canBrace && (latched || keys.mount);
		if (brace && !mounted) {
			cue('shoulder', 1);
			mountYaw = base.yaw;
			mountPitch = base.pitch;
		}
		mounted = brace;
		wall = ease(wall, wallTarget(obstruction, Infinity, play.ads), STEP, 7);
		const intent: Intent = {
			...keys,
			melee: keys.melee && !toggle,
			fire: keys.fire && !gear,
			ads: keys.ads && !gear && !slide,
			blocked: !!gear,
			sprint,
			speed: speed / 4,
			airborne: air,
			low,
			prone: a === 2,
			sliding: slide > 0,
			landed,
			mounted,
			pattern: practice.pattern,
			suppressed: fx.suppression.level
		};
		lastIntent = intent;
		const holding = play.breath.holding;
		const shouldered = play.ads > 0.5;
		const { shots, cues } = play.step(STEP, intent);
		if (holding !== play.breath.holding) cue('breath', play.breath.holding ? 1 : play.breath.gasping ? 2 : 0);
		if (shouldered !== play.ads > 0.5) cue('shoulder', Number(!shouldered));
		const eye = scene(fx.ear);
		if (gear || slide || keys.jump || air || a || !play.bash) close.cancel();
		else if (cues.includes('bash')) close.begin(time, eye, base.yaw, targets);
		const { strike, stick } = close.advance(time, eye, base.yaw, targets, cues.includes('bashHit'));
		if (stick) base = { ...base, ...stick };
		for (const c of cues) if (c !== 'loaded' && c !== 'bashHit') cue(c);
		const shot = shots[0];
		if (shot) {
			fired = { weapon: shot.weapon, at: performance.now() };
			perf.shot(fired.at);
			perf.first('shot');
			if (shot.weapon === 'laser') perf.first('blast');
			report(shot.weapon, play.heat, lastActor ? footing(lastActor) : 0);
			rumble.play(activeGamepad(), 'fire');
			motion.kick(kickStrength(play.gun?.kick.pattern[0]?.[0] ?? 1));
		}
		const context = pit.client.authority;
		if (strike) practice.strike();
		const clock = context && (shot || strike) ? pit.client.inputContext(context) : undefined;
		const delay =
			clock && context
				? context.connection.tickTime(clock.clientTick) - context.connection.serverNow() + clock.interpolationDelayMs
				: 0;
		walk.observe(
			{
				turned: keys.turned,
				moved: speed * STEP,
				ads: play.ads > 0.8,
				shots: play.shotId,
				reloading: !!play.reload,
				weapon: play.weapon,
				throws,
				lean
			},
			where()
		);
		return armed(base, {
			smoke: kit.smoke,
			id,
			seed,
			parts: kit.parts[id] ?? 0,
			ads: play.ads > 0.5 && !slide && !stick,
			sprint: sprint || !!stick,
			stance: a,
			sliding: slide > 0,
			lean,
			reload: !!play.reload,
			jump: keys.jump,
			strike,
			shot,
			delay,
			gear
		});
	}

	function where(): Where {
		return {
			match: practice.inMatch,
			blocked: away || hud.modal,
			armed: !!id,
			gun: !!play.gun,
			grenades: counts.smoke + counts.grenades > 0,
			reloadable: play.reserve > 0 && play.mag < (play.gun?.magazine ?? 0)
		};
	}

	function footing(row: Actor) {
		const room = destination(pit.room());
		if (room === 'range') return 0;
		if (room === 'yard') return row.z > 2.4 ? 1 : 0;
		return row.z < 0 ? 4 : 3;
	}
	let harbour: Harbour | undefined;
	let windAt = 0;
	function observe(now: number, dt: number, me: Actor | undefined, rows: Actor[]) {
		targets = [];
		feet.clear();
		lastActor = me;
		if (!me) return;
		const yaw = view().aimYaw();
		const across = id ? lean * LEAN_REACH : 0;
		const ear: Vec3 = [
			me.x + me.rx * ROOM_SIZE + Math.sin(yaw) * across,
			me.y + me.ry * ROOM_SIZE - Math.cos(yaw) * across,
			me.z + height(stanceCode())
		];
		const audio = soundOn() && sound.running;
		for (const row of rows) {
			if (row.dead || row.kind === 'ghost' || row.kind === 'aircraft') continue;
			const at: Vec3 = [row.x + row.rx * ROOM_SIZE, row.y + row.ry * ROOM_SIZE, row.z];
			feet.set(row.k, [row.x, row.y, row.z]);
			if (id && row.kind === 'mob')
				targets.push({
					key: row.k,
					...scene(at),
					height: PIT_RULES.mobHeights[row.tier] ?? 1.5,
					radius: TIERS[row.tier]?.radius ?? 0.32
				});
			if (id && row.tie === 'foe') {
				const code = ((row.arms ?? 0) >>> 13) & 3;
				const stance = code === 2 ? 'prone' : code === 1 ? 'crouched' : 'standing';
				targets.push({
					key: row.k,
					...scene(at),
					height: code === 2 ? 0.8 : code === 1 ? 1.3 : 1.74,
					radius: 0.3,
					pose: { stance, facing: row.face }
				});
			}
			if (!audio || row.mine || row.airborne || row.drive || row.k === 'range-warden') continue;
			const last = moving.get(row.k);
			const delta = last ? Math.hypot(last.x - at[0], last.y - at[1]) : 0;
			const step = (last?.steps ?? 0) + (delta < 1 ? delta : 0);
			if (step > 1.65) fx.placed('step', [at[0], at[1], at[2] + 0.14], footing(row), 0.67);
			moving.set(row.k, { x: at[0], y: at[1], steps: step > 1.65 ? 0 : step, last: now });
		}
		fx.update(ear, yaw, dt, soundOn() && !paused(), feet);
		if (sound.running && now >= windAt && destination(pit.room()) !== 'field') {
			// Let the workbench play a gun in isolation. Fade the air in
			// again through the guest when the player returns to the yard.
			const level = id && soundOn() && !busy() && !hud.modal ? volume : 0;
			harbour ??= new Harbour();
			sound.update(harbour.listen(now / 1000, yaw, fx.enclosure, level));
			windAt = now + 125;
		}
		for (const [key, item] of moving) if (now - item.last > 1000) moving.delete(key);
		if (!id) return;
		hp = practice.health ?? me.hp;
		if (hp < lastHp) {
			motion.knock(hud.woundDirection(yaw) ?? Math.PI, Math.min(1, (lastHp - hp) / 24));
			rumble.play(activeGamepad(), 'hit');
			cue(me.dead || hp === 0 ? 'fell' : 'hurt');
		}
		if (hp > 0 && hp < 30 && now > nextBeat) {
			cue('heart');
			nextBeat = now + 540 + hp * 10;
		}
		lastHp = hp;
		if (me.ammo !== undefined) {
			counts = inventory(me.ammo);
			const weapon = loadoutAt((me.arms ?? 0) & 15);
			if (isGun(weapon)) {
				play.sync(weapon, counts.mag, counts.reserve);
				if (weapon === 'laser' && play.time - play.lastShot > 0.65 && !play.venting) play.heat = counts.heat;
			}
		}
		if (grounded(me.travel ?? 0) && !air && speed > 0.16 && !away) {
			travel += speed * dt;
			if (travel >= stepAt) {
				stepAt = travel + (sprint ? 1.89 : stance ? 1.07 : 1.55);
				cue('step', footing(me), sprint ? 0.96 : stance ? 0.36 : 0.64, steps++ % 2 ? 0.13 : -0.13);
			}
		}
		sound.listener(hp > 0 && hp < 30 ? 1 : 0, Math.round(fx.suppression.level * 50) / 50, soundOn() ? volume : 0);
	}

	function frame(now: number, dt: number, me: Actor | undefined, rows: Actor[], elapsed: number) {
		observe(now, dt, me, rows);
		const camera = view();
		const blocked = busy() || !!me?.dead || !me || !grounded(me.travel ?? 0);
		hud.show(!!id, blocked);
		if (!id || blocked || !isGun(play.weapon)) {
			if (sceneActive) {
				camera.setFirearm('');
				sceneActive = false;
			}
			emphasis.reset();
			return 0;
		}
		if (camera.view() !== 'first') camera.setView('first');
		const opts = options();
		// A selection changes the workbench immediately. The held weapon
		// still completes its normal put-away and draw on the input clock.
		const preview = hud.preview;
		const g = play.gunOf(preview ? id : play.weapon);
		const ads = preview ? 0 : smooth(play.ads);
		motion.mode = opts.viewMotion;
		const shown = emphasis.step(elapsed);
		const move = motion.step({ dt: Math.min(dt, shown), travel, speed, strafe, sprint, air, vertical, lean });
		if (!hud.modal) {
			const kick = play.viewKick(Math.min(elapsed, 0.25));
			camera.look((kick.side * DEG) / PIXEL, (-kick.up * DEG) / PIXEL);
		}
		const aspect = canvas.clientWidth / Math.max(1, canvas.clientHeight);
		const hipFov = verticalFov(opts.fov + move.widen, aspect);
		const aimed = hipFov + (zoomedFov(hipFov, g.zoom) - hipFov) * ads;
		focal = focalRatio(aimed, hipFov);
		const lens = !preview && opticWanted(opts.renderedOptic, g.optic, true);
		const scope = lens ? lensShown(play.ads) : 0;
		const fov = lens && g.optic ? surroundFov(hipFov, ads, g.optic) : aimed;
		const flat = !!g.scope && !lens && ads > 0.92;
		const focusAt = focus.step({ dt, aimed: ads, reloading: !!play.reload, scope });
		const blur =
			!preview && focusWanted(opts, { flashes: reduceFlashes(), motion: opts.viewMotion !== 'full' })
				? radii(focusAt, 1)
				: { sights: 0, reload: 0 };
		const { dp, dr } = flourishPose(play.flourish, play.weapon);
		const shakeScale = opts.viewMotion === 'off' ? 0 : opts.viewMotion === 'reduced' ? 0.33 : 1;
		const lag = (1 - ads) * shakeScale;
		const shift = [(move.x + turnX * 0.06) * lag, (move.y + move.weapon.y + turnY * 0.04) * lag, move.z * lag].map(
			(v, i) => 1000 * (v + dp[i] + PULLED.dp[i] * wall)
		);
		const turn = [
			(move.yaw - turnX * 6) * lag,
			(move.pitch + move.weapon.pitch - turnY * 6) * lag,
			move.roll * 0.32 * (1 - ads)
		].map((v, i) => v + dr[i] + PULLED.dr[i] * wall);
		turnX = ease(Math.min(0.4, Math.max(-0.4, turnX)), 0, dt, 14);
		turnY = ease(Math.min(0.4, Math.max(-0.4, turnY)), 0, dt, 14);
		sprintMix = ease(sprintMix, sprint || slide ? 1 : 0, dt, 13);
		const frame = {
			slot: g.slot,
			parts: g.parts ?? 0,
			seed,
			hipFov,
			fov,
			ads: play.ads,
			raise: play.raise,
			reload: play.reloading,
			loading: play.reload ? { mag: 0, start: 1, shell: 2, finish: 3 }[play.reload.stage] : 0,
			emptyReload: !!play.reload?.empty,
			sprint: sprintMix,
			bash: play.bash ? play.bash.time / play.bash.length : 0,
			// Commands run at the room tick. Animate the action, ejection and
			// muzzle plume on the finer presentation clock between ticks.
			shotAge: fired?.weapon === play.weapon ? Math.max(0, (now - fired.at) / 1000) : 9,
			shot: play.shotId & 4095,
			heat: play.heat,
			time: now / 1000,
			scope,
			zoom: g.zoom,
			blur: blur.sights,
			focus: [FOCUS.soft, FOCUS.sharp, blur.reload],
			lean: lean * LEAN_REACH,
			height: height(stanceCode()),
			roll: move.roll * DEG,
			release: pin ? 0 : Math.min(1, (play.time - released) / 0.32),
			throwable: pin ? Math.min(1, (play.time - pin + 0.05) * 5) : 0,
			kind,
			reduced: shake(),
			noFlash: reduceFlashes(),
			dry: !play.mag,
			shift,
			turn,
			preview,
			bench: preview ? hud.bench : undefined,
			inspection: preview ? hud.inspection : undefined
		};
		camera.setFirearm(JSON.stringify({ ...frame, flat }));
		sceneActive = true;
		const gap = (Math.tan(play.cone(lastIntent) * DEG) * canvas.clientHeight) / (2 * Math.tan(fov / 2));
		const pose = mounted
			? 'Braced'
			: slide
				? 'Sliding'
				: sprint
					? 'Sprint'
					: stance === 'crawl'
						? 'Prone'
						: stance
							? 'Crouched'
							: Math.abs(lean) > 0.2
								? 'Leaning'
								: 'On foot';
		const info = play.venting
			? 'Cooling'
			: play.reload
				? 'Reloading'
				: pin
					? 'Release to throw'
					: play.breath.holding
						? `Steady  ${Math.round((100 * play.breath.lungs) / SWAY.hold)}%`
						: play.breath.gasping
							? 'Recovering'
							: !g.heat && !play.mag
								? 'Empty'
								: '';
		hud.update({
			id: play.weapon,
			play,
			hp,
			bearing: wrap(camera.aimYaw()),
			warnings: fx.warnings,
			gap,
			pose,
			now,
			grenade: kind,
			count: kind === SMOKE ? counts.smoke : counts.grenades,
			fuse: pin && kind === 0 ? Math.max(0, grenade(0).fuse - (play.time - pin)) : 0,
			status: info,
			locked: input.locked,
			drag: input.drag,
			flat,
			suppressed: darkening(fx.suppression.level, opts.viewMotion),
			smoke: fx.clouds.inside(scene(fx.ear), now / 1000),
			device: input.device,
			card: walk.card(where(), input.device)
		});
		return (elapsed - shown) * 1000;
	}
	return {
		perf,
		burst: fx.burst,
		placed: fx.placed,
		reduceFlashes,
		pulse(heavy: boolean) {
			rumble.play(activeGamepad(), heavy ? 'hit' : 'fire');
		},
		take,
		sectors: (): Sector[] => rack(offer),
		/** What is in hand, if anything of this is. */
		get hand(): Carried | undefined {
			return id && throwing ? (smoke ? 'smoke' : 'grenade') : id;
		},
		/** Hold Tab for the scores where there are some. */
		get scores() {
			return !!id && destination(pit.room()) !== 'field';
		},
		peer: practice.peer,
		get pending() {
			return practice.pending;
		},
		updatePractice(now: number, dt: number, me?: Actor) {
			if (!me || destination(pit.room()) === 'field') return;
			const a = stanceCode();
			practice.update(
				now,
				dt,
				{
					x: me.x,
					y: me.y,
					z: me.z,
					facing: view().aimYaw(),
					health: hp,
					stance: a === 2 ? 'prone' : a === 1 ? 'crouched' : 'standing',
					height: a === 2 ? 0.8 : a === 1 ? 1.3 : 1.74,
					lean,
					speed,
					reloading: !!play.reload,
					firing: play.time - play.lastShot < 0.25
				},
				!!id
			);
			const rival = practice.warden;
			return rival ? { ...rival, tie: 'foe' as const } : undefined;
		},
		hiddenBySmoke(row: Actor) {
			return (
				fx.clouds.live.size > 0 &&
				fx.clouds.hides(
					scene(fx.ear),
					scene([row.x + row.rx * ROOM_SIZE, row.y + row.ry * ROOM_SIZE, row.z + 1.45]),
					performance.now() / 1000
				)
			);
		},
		get active() {
			return !!id;
		},
		get modal() {
			return hud.modal;
		},
		step,
		stow,
		frame,
		pad(dt: number) {
			input.pad(dt, scene(fx.ear), targets);
		},
		diagnostics() {
			return {
				id,
				seed,
				parts: id ? (kit.parts[id] ?? 0) : 0,
				locked: !!preference,
				ads: play.ads,
				lean,
				stance: stanceCode(),
				mounted,
				mag: play.mag,
				reserve: play.reserve,
				heat: play.heat,
				vent: play.venting,
				shot: play.shotId,
				reloading: play.reloading,
				inspect: play.flourish?.kind,
				modal: hud.modal,
				inspection: hud.preview ? hud.inspection : undefined,
				weapon: play.weapon,
				audio: sound.running,
				cues: sound.cueCount,
				emphases: emphasis.count,
				arms: lastActor?.arms,
				ammo: lastActor?.ammo,
				grenades: counts.grenades,
				smoke: counts.smoke,
				clouds: fx.clouds.live.size,
				warnings: fx.warnings.length,
				training: practice.diagnostics(),
				...fx.stats
			};
		}
	};
}
