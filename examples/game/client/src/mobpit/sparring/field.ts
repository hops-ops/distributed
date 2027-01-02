import { BUTTON, PIT_WORLD, fightFields, isFight, type FightFields, type PitInput } from '#mobpit';
import type { Sample } from '../../shared/input.ts';
import type { HabitatSound } from '../habitat-sound.ts';
import type { MobPitClient } from '../client.ts';
import type { Drawn } from '../webgpu.ts';
import { bank } from './assets.ts';
import { FightAudio, freshFightContact, type PlaceSound } from './fight-audio.ts';
import { FieldInput, MODIFIER } from './field-input.ts';
import { fieldHud, type Device } from './field-hud.ts';
import { DOWN, EVADE, GRAB, GUARD, HEAVY, LEFT, LIGHT, RIGHT, UP, type Status } from './moves.ts';
import { angle, approachBlocked, approachLimit, attemptDisposition, choosePerson, contactInput, cyclePerson, entryStrength, gripCorrection, landedThrow, orbitStep, pairedOrbitRate, redirectStrike, refuseAttempt, runningToward, shoulderAngle, throwHeading, type Attempt, type Pedestrian, type Point } from './street-focus.ts';

export interface FightRenderer {
	setFightMotions(data: Uint8Array): void;
	fightFrame(key: string, frame: Uint8Array): string;
	fightSoundSources(key: string): Float64Array;
	fightSoundTick(key: string): number | undefined;
	streetPeople(seconds: number): Float32Array;
	streetMarker(rx: number, ry: number, walker: number): Float64Array;
	view(): string;
	forwardX(): number;
	forwardY(): number;
	project(x: number, up: number, y: number): Float64Array;
	cameraState(): Float64Array;
	setCameraBearing(yaw: number): void;
}

type Options = {
	pit: MobPitClient;
	signal: AbortSignal;
	start: boolean;
	blocked(): boolean;
	view(): FightRenderer;
	sound: HabitatSound;
	pulse(heavy: boolean): void;
	onPress(): void;
};
type Contact = { row: FightFields; state: Status; stepAt: number };

const PURSUIT = 7;
const STRIKE = LIGHT | HEAVY | GRAB, ACTIONS = STRIKE | GUARD | EVADE;
const refusal = ['', 'Finish your current action first.', 'Get closer on the same level.',
	'There’s no room for that move here.', 'Someone else has that grip.',
	'No room to throw. Try a knee or an Irish whip.'];

/** Only the instant of commitment and the animation ticks use the
 * exclusive frame. Walking, circling and letting go use normal PitInput. */
export function fightCommand(playing: boolean, id: number, keys: number, yaw: number, running = false): PitInput {
	return {
		buttons: BUTTON.bedOne | BUTTON.bedTwo | BUTTON.noComp | BUTTON.aim,
		mx: running ? 2 : Number(playing), my: 0, shot: running ? LIGHT : keys, delayMs: id, yaw, pitch: 0
	};
}

export function streetFights(options: Options) {
	const { pit, signal } = options;
	const input = new FieldInput();
	const audio = new FightAudio();
	const cache = new Map<string, Contact>();
	let me: Drawn | undefined, people: Pedestrian[] = [], zone = '';
	let contact: Contact | undefined, attempt: Attempt | undefined, guardAction: number | undefined;
	let tightGrip: number | undefined;
	let hapticObserved: Contact | undefined;
	// An attack on a selected second person belongs to that person, even
	// if the first impact is still finishing when the press arrives.
	let follow: { keys: number; id: number; lock: number; until: number } | undefined;
	let leaving: Contact | undefined;
	let locked = 0, near: Pedestrian | undefined, threat: Pedestrian | undefined;
	let device: Device = 'keys', intro = options.start;
	let ltDown = false, previousPad = 0, stickReady = false, cycled = false;
	let install: Promise<void> | undefined, installed: FightRenderer | undefined, retry = 0;
	let manualUntil = 0, shoulder = 1;
	// Choose the side that keeps the camera over the roadway and out of
	// the shopfronts at the four market corners.
	function shoulderSide(p: Pedestrian, me: Point) {
		const back = Math.atan2(me.y - p.y, me.x - p.x);
		const clearance = (angle: number) => Math.min(Math.abs(me.x + 4 * Math.cos(angle)), Math.abs(me.y + 4 * Math.sin(angle)));
		return clearance(back + 0.54) <= clearance(back - 0.54) ? 1 : -1;
	}
	function movement(body: Point) {
		const target = selected();
		if (me && target && !target.knockdown && !target.stumble && !options.blocked()) return { x: target.x - body.x, y: target.y - body.y };
	}
	const busy = () => !!contact || !!attempt;
	const active = () => !!me && !!(near || locked || busy() || threat ||
		people.some(p => p.available && p.distance <= 3.5 && !p.knockdown && !p.stumble));
	const selected = () => people.find(p => p.id === locked);
	const forward = () => ({ x: options.view().forwardX(), y: options.view().forwardY() });
	const hud = fieldHud(signal, (bits, pointer) => {
		if (bits && options.blocked()) return;
		input.touch(bits, pointer);
		if (bits & ACTIONS) options.onPress();
	}, focus, () => cycle(1));

	// Use exactly one confirmed contact, independent of drawing frequency.
	// A reconnect must not play a whole history of old hits.
	function impact(own: Contact) {
		if (device === 'keys' || document.hidden || !document.hasFocus()) {
			hapticObserved = undefined;
			return;
		}
		const previous = contact?.row.action === own.row.action ? contact.state : undefined;
		const watching = hapticObserved?.row.action === own.row.action && hapticObserved.state.tick === previous?.tick;
		hapticObserved = own;
		const s = own.state;
		if (freshFightContact(previous, s, watching) &&
			['Landed', 'Blocked', 'Parried', 'Gripped', 'Escaped', 'Reversed'].includes(s.event.kind)) {
			options.pulse(s.health.includes(0) || s.event.points >= 16);
		}
	}

	function prepare() {
		const view = options.view();
		if (installed === view || install || performance.now() < retry) return;
		install = fetch(bank, { signal }).then(async res => {
			if (!res.ok) throw Error('Unavailable motions');
			const data = new Uint8Array(await res.arrayBuffer());
			if (signal.aborted || view !== options.view()) return;
			view.setFightMotions(data);
			installed = view;
			audio.clear();
			hapticObserved = undefined;
			cache.clear();
		}).catch(() => {
			if (signal.aborted || view !== options.view()) return;
			retry = performance.now() + 5000;
			abandon();
			hud.message('Wrestling moves are still loading. Retrying shortly.');
		}).finally(() => { install = undefined; });
	}

	function abandon() {
		if (!attempt) return;
		input.discardActions();
		attempt = undefined;
	}

	function focus() {
		if (!me || options.blocked()) return;
		hud.clearMessage();
		if (locked) {
			locked = 0;
			abandon();
			return;
		}
		locked = near?.id ?? 0;
		if (!locked) hud.message('Look toward someone within 5 m.');
		else if (near) shoulder = shoulderSide(near, me);
		manualUntil = 0;
	}

	function cycle(direction: number) {
		if (!me || options.blocked()) return;
		// Grabbing someone without a lock still gives "next" a starting point.
		const from = locked || (contact && !contact.row.mobile && contact.row.rival);
		if (!from) return focus();
		const p = cyclePerson(people, me, from, direction);
		if (!p || p.id === from) {
			hud.message('No other pedestrian in reach. Move within 5 m.');
			return;
		}
		hud.clearMessage();
		locked = p.id;
		shoulder = shoulderSide(p, me);
		if (attempt && attempt.id !== locked) abandon();
		manualUntil = 0;
	}

	const off = pit.on('fightRefused', ({ reason }, inZone) => {
		if (zone !== inZone || !me) return;
		attempt = refuseAttempt(reason, attempt, performance.now(), input);
		if (attempt) return;
		// The feet still fit. Keep this hint tied to the same grip and
		// clear it as soon as the next choice starts.
		if (reason === 5 && contact) {
			tightGrip = contact.row.action;
			return;
		}
		hud.message(refusal[reason] ?? 'Move closer.');
	});
	signal.addEventListener('abort', off, { once: true });

	// Observe direction and modifier edges without taking them away from
	// walking. Own combat shortcuts only when they apply in this world.
	window.addEventListener('keydown', e => {
		if (e.ctrlKey || e.metaKey || e.altKey || options.blocked() ||
			e.target instanceof HTMLElement && e.target.closest('input, select, textarea, [contenteditable=true], dialog')) return;
		const key = e.code;
		if (['KeyW', 'KeyA', 'KeyS', 'KeyD', 'ArrowUp', 'ArrowLeft', 'ArrowDown', 'ArrowRight', 'ShiftLeft', 'ShiftRight'].includes(key)) {
			if (!e.repeat) input.keyDown(key);
			return;
		}
		if (!me || !active()) return;
		let pressed = false;
		if (key === 'Tab' && !e.shiftKey && (e.target === document.body || e.target instanceof HTMLCanvasElement)) {
			if (!e.repeat) focus();
		} else if (key === 'BracketLeft' || key === 'BracketRight') {
			if (!e.repeat) cycle(key === 'BracketLeft' ? -1 : 1);
		} else if (key === 'Escape' && (locked || attempt)) {
			locked = 0;
			abandon();
		} else if (key === 'Space' && !(e.target instanceof HTMLButtonElement) && (busy() || locked)) {
			if (!e.repeat) {
				input.touch(LIGHT);
				pressed = true;
			}
		} else if (['KeyJ', 'KeyK', 'KeyL'].includes(key) ||
			((locked || busy() || threat) && (key === 'KeyU' || key === 'KeyE'))) {
			if (!e.repeat) pressed = input.keyDown(key);
		} else return;
		e.preventDefault();
		e.stopImmediatePropagation();
		device = 'keys';
		if (pressed) options.onPress();
	}, { capture: true, signal });
	window.addEventListener('keyup', e => input.keyUp(e.code), { capture: true, signal });

	function suspend() {
		audio.clear();
		hapticObserved = undefined;
		input.clear();
		follow = undefined;
		ltDown = false;
		stickReady = false;
		if (!attempt?.sent) attempt = undefined;
	}
	window.addEventListener('blur', suspend, { signal });
	document.addEventListener('visibilitychange', () => { if (document.hidden) suspend(); }, { signal });
	const manual = () => { manualUntil = performance.now() + 1500; };
	window.addEventListener('wheel', manual, { passive: true, signal });
	window.addEventListener('pointermove', event => { if (event.buttons) manual(); }, { signal });

	function pad(devicePad: Gamepad | undefined, blocked: boolean) {
		const pad = devicePad?.mapping === 'standard' ? devicePad : undefined;
		const buttons = pad?.buttons.reduce((bits, btn, i) => btn.pressed ? bits | (1 << i) : bits, 0) ?? 0;
		const edge = buttons & ~previousPad;
		previousPad = buttons;
		if (!pad || blocked || !active() || options.blocked()) {
			if (!pad) device = 'keys';
			ltDown = false;
			input.pad(pad, false);
			return;
		}
		if (edge || pad.axes.some(v => Math.abs(v) > 0.38)) device = /playstation|dualsense|dualshock|054c/i.test(pad.id) ? 'ps' : 'pad';
		if (edge & 64) {
			ltDown = true;
			cycled = false;
			stickReady = Math.abs(pad.axes[2] ?? 0) < 0.28;
		}
		if (ltDown) {
			const x = pad.axes[2] ?? 0;
			// LT + L3 digs. Otherwise, distinguish a tap from a cycle by
			// actual stick use, even if a streaming frame took over 200 ms.
			if (buttons & (1 << 10)) cycled = true;
			if (!(buttons & 64)) {
				if (!cycled) focus();
				ltDown = false;
			} else if (Math.abs(x) < 0.28) stickReady = true;
			else if (stickReady && Math.abs(x) > 0.65) {
				cycle(Math.sign(x));
				stickReady = false;
				cycled = true;
			}
		} else if (Math.hypot(pad.axes[2] ?? 0, pad.axes[3] ?? 0) > 0.25) manual();
		input.pad(pad);
	}

	/** Let the world keep its movement and vehicle actions. Y interacts
	 * until the player actually has somebody to defend against. */
	const ownsY = () => !!me && !!(threat || locked || busy() || input.modifiedY);

	function sample(s: Sample): Sample {
		if (!active() || options.blocked() || device === 'keys') return s;
		return { ...s, action: false, fire: false, guard: false, alt: false,
			interact: !ownsY() && s.interact, jump: (!busy() || !!contact?.state.canMove) && s.jump };
	}

	// Tie a fast second press to the exact accepted input sequence,
	// even before the room has told us the new action id.
	function sent(frame: PitInput, seq: number | undefined) {
		if (!attempt || frame.shot === 0 || !frame.delayMs) return;
		if (frame.mx === 0 && frame.delayMs === attempt.id && attempt.keys & STRIKE) {
			if (seq === undefined) attempt.sent = undefined;
			else attempt.opener = seq % 65535 + 1;
		} else if (frame.mx === 3) {
			if (seq === undefined) {
				// A reply can still arrive before we try again. Keep this
				// press available to either the grip or the tagged retry.
				input.restoreAttack(frame.shot);
				attempt.queued = undefined;
			} else attempt.opener = undefined;
		}
	}

	function command(raw: PitInput, body: Point & { vx: number; vy: number }): PitInput | undefined {
		if (!me || zone !== pit.room()) return;
		const blocked = options.blocked();
		const moving = Math.hypot(raw.mx, raw.my) > 20;
		const stepping = moving || !!(raw.buttons & (BUTTON.jump | BUTTON.interact));
		let target = selected();
		// Keep deliberate focus while watching a fall. Once we leave, the
		// camera and stick belong to the street again, even after a side swap.
		const now = performance.now();
		// A late room update must not extend a confirmed recovery. Only
		// predict walking. A new move still needs the actual release.
		const step = contact && (contact.state.canMove || moving && !follow && now >= contact.stepAt) ? contact : undefined;
		const landing = step && landedThrow(step.state) ? step.row.rival : undefined;
		if (stepping && (target?.knockdown || target?.stumble || landing === locked)) {
			locked = 0;
			target = undefined;
		}
		const aim = (p: Pedestrian) => Math.atan2(p.y - body.y, p.x - body.x);
		const walk = () => {
			if (blocked || raw.buttons & (BUTTON.jump | BUTTON.interact)) return raw;
			const { mx, my } = approachLimit(body, people, locked, raw.mx, raw.my, landing);
			if (target) return { ...raw, mx, my, buttons: raw.buttons | BUTTON.aim, yaw: aim(target) };
			return raw.mx === mx && raw.my === my ? raw : { ...raw, mx, my };
		};
		if (attempt && now > attempt.until) abandon();
		if (follow && (follow.lock !== locked || now > follow.until || blocked)) follow = undefined;
		let directed: number | undefined;
		if (contact && leaving?.row.action !== contact.row.action) {
			const s = contact.state;
			const grip = s.lead !== null || s.action[0] === 'Reach';
			const until = (s.cue[1] ?? -Infinity) - s.age[1];
			const reversing = !s.hitStop && s.parryReady[0] && (s.action[0] === 'Ready' || s.canCancel[0]) &&
				until > 0 && until <= s.reversalTicks && s.gap <= s.reach[1];
			let keys = blocked || attempt ? 0 : input.read(false, grip, reversing);
			// A fresh combo or mount command supersedes this recovery,
			// including when the reply to that press is still in flight.
			if (keys & ACTIONS) contact.stepAt = Infinity;
			const changing = locked && locked !== contact.row.rival;
			const choosing = grip && (s.action[0] === 'Reach' || s.action[0] === 'Clinch' ||
				s.action[0] === 'Control' || s.action[0] === 'Mount' || s.mount != null && !!(keys & GRAB));
			if (!contact.row.mobile && !choosing && keys & STRIKE) {
				const next = changing ? locked : !locked && moving ?
					redirectStrike(s, keys, contact.row.rival, people, me, { x: raw.mx, y: raw.my })?.id : undefined;
				if (next) {
					follow = { keys, id: next, lock: locked, until: now + 360 };
					keys = 0;
				}
			}
			const mode = contactInput(contact.row, attempt, locked, keys, guardAction);
			if (mode === 'approach') {
				// An unsent approach can continue even if its own target
				// starts a windup. Another incoming swing must not redirect it.
				directed = keys;
			} else if (mode === 'walk') {
				return walk();
			} else if (s.canMove && follow) {
				leaving = contact;
			} else if (step && stepping && !follow && !(keys & ACTIONS)) {
				leaving = contact;
				return walk();
			} else {
				// Touch movement arrives as world axes. Tell the room to push
				// off on top, or to drop an early hook when leaving this target.
				const pushOff = moving && s.lead === 0 && ['Double', 'Control', 'Ground'].includes(s.action[0]);
				const endCombo = (moving || follow) && (s.action[0] === 'Jab' || s.action[0] === 'Cross');
				if ((pushOff || endCombo) && !(keys & (ACTIONS | UP | DOWN | LEFT | RIGHT))) keys |= UP;
				guardAction = keys & GUARD ? contact.row.action : undefined;
				return fightCommand(true, contact.row.action, keys, throwHeading(keys, forward()));
			}
		}
		if (blocked) {
			suspend();
			return;
		}
		if (!attempt) {
			const queued = follow;
			const keys = queued?.keys ?? directed ?? input.read(false, false);
			follow = undefined;
			if (keys & ACTIONS) {
				const toward = moving ? { x: raw.mx, y: raw.my } : forward();
				const reach = keys & GRAB ? 3.5 : 2.5;
				if (keys & STRIKE && (target?.stumble || target?.knockdown)) {
					locked = 0;
					target = undefined;
				}
				const person = queued ? people.find(p => p.id === queued.id && !p.stumble && !p.knockdown)
					: keys & STRIKE ? target ?? choosePerson(people, body, toward, reach, true) : threat;
				if (person && person.available && person.distance <= (keys & STRIKE ? target ? PURSUIT : reach : 1.28)) {
					if (!target) shoulder = shoulderSide(person, me);
					const running = !target && (keys & (STRIKE | MODIFIER)) === LIGHT && runningToward(body, person, toward);
					hud.clearMessage();
					attempt = { id: person.id, keys, running, until: now + 2400 };
				} else if (keys & STRIKE) {
					hud.message('Move closer and face someone to attack.');
				} else if (keys & EVADE) {
					return { ...raw, buttons: raw.buttons | BUTTON.dash | BUTTON.aim };
				}
			}
		}
		if (attempt) {
			// Leave the remainder of the input queue intact during the
			// approach. A fast grab and throw is two distinct presses.
			const p = people.find(p => p.id === attempt?.id);
			const idle = { ...raw, mx: 0, my: 0, buttons: raw.buttons & BUTTON.explore };
			if (attempt.sent !== undefined) {
				if (attempt.opener && !blocked) {
					if (!attempt.queued) {
						const keys = input.followUp(!!(attempt.keys & GRAB) && !(attempt.keys & MODIFIER));
						if (keys) attempt.queued = { keys, yaw: throwHeading(keys, forward()) };
					}
					if (attempt.queued) {
						const { keys, yaw } = attempt.queued;
						return { ...fightCommand(true, attempt.opener, keys, yaw), mx: 3 };
					}
				}
				// A slow acknowledgement must not pin the player in place.
				// The room will still reject movement during committed contact.
				return stepping && now - attempt.sent > 150 ? walk() : idle;
			}
			if (input.evading) {
				abandon();
				return { ...raw, buttons: raw.buttons | BUTTON.dash | BUTTON.aim };
			}
			if (!p?.available || p.stumble || p.knockdown || p.distance > (attempt.retried ? 2.65 : PURSUIT + 0.4) ||
				raw.buttons & (BUTTON.jump | BUTTON.interact)) {
				abandon();
				return;
			}
			const yaw = aim(p), dx = Math.cos(yaw), dy = Math.sin(yaw);
			if (!(attempt.keys & GRAB) && raw.mx * dx + raw.my * dy < -62) {
				abandon();
				return;
			}
			const gap = Math.hypot(body.x - p.x, body.y - p.y);
			const strength = entryStrength(attempt, p, { x: dx, y: dy }, gap);
			if (strength && attempt.keys & STRIKE) {
				if (approachBlocked(attempt, body, now)) {
					abandon();
					hud.message('Path blocked. Move around the obstacle.');
					return walk();
				}
				return { ...idle, mx: Math.round(dx * strength), my: Math.round(dy * strength), buttons: idle.buttons | BUTTON.aim, yaw };
			}
			if (installed !== options.view()) return idle;
			attempt.sent = now;
			attempt.until = now + 1300;
			return fightCommand(false, p.id, attempt.keys, yaw, attempt.running);
		}
		const result = walk();
		if (result !== raw) return result;
	}

	function renderContact(row: FightFields, block: string, drawn: Drawn[], view: FightRenderer, seen: Set<string>) {
		const parts = block.split('.');
		const resident: Drawn = {
			k: 'street/' + parts[1] + '/' + parts[2] + '/' + (row.rival - 1), kind: 'resident', walker: row.rival,
			rx: Number(parts[1]), ry: Number(parts[2]), tier: 0,
			x: row.x, y: row.y, z: row.z, face: row.face, vx: row.vx, vy: row.vy,
			hp: row.hp, dead: !row.hp && !row.action && !row.knockdown && !row.stumble, mine: false, street_facing: !!row.owner,
			stumble: installed === view ? row.stumble : 0, knockdown: installed === view ? row.knockdown : 0
		};
		drawn.push(resident);
		if (!row.owner) return;
		const index = drawn.findIndex(d => d.k === block + ':' + row.owner);
		const owner = drawn[index];
		if (!owner || owner.dead || owner.drive) return;
		const dx = row.x - owner.x, dy = row.y - owner.y;
		const gap = Math.hypot(dx, dy);
		resident.street_ready = !row.running && !row.stumble && !row.knockdown && gap < 3.8 && row.hp > 0;
		if (gap < 3.4 && row.hp && !row.stumble && !row.knockdown && !owner.swing && !owner.shot && !owner.arms &&
			(dx * Math.cos(owner.face) + dy * Math.sin(owner.face)) > 0.12 * gap) owner.street_ready = true;
		if (!row.action || installed !== view || !row.playback.length) return;
		const key = block + '/' + row.action;
		seen.add(key);
		let current = cache.get(key);
		const previous = current?.state;
		if (current?.row.playback !== row.playback) {
			const state: Status = JSON.parse(view.fightFrame(key, row.playback));
			state.health = [owner.hp, row.hp];
			// Keep one deadline per recovery. Repeated snapshots and late
			// delivery of earlier ticks cannot restart its countdown.
			let stepAt = Infinity;
			if (state.moveInMs != null) {
				stepAt = current && current.state.moveInMs != null &&
					current.state.event.serial === state.event.serial && current.state.action[0] === state.action[0]
					? current.stepAt : performance.now() + state.moveInMs;
			}
			current = { row, state, stepAt };
			cache.set(key, current);
		}
		// Two real roots in city space. Leave prediction and the ordinary
		// player history alone, including when someone else is watching.
		const fight = { key, side: 0 as const, yaw: row.yaw };
		const stepped = owner.mine && block === zone && leaving?.row.action === row.action &&
			(current.state.canMove || performance.now() >= current.stepAt) ? leaving : undefined;
		// Release both skeletons together. Otherwise a late room reply
		// can leave a pedestrian suspended in the final paired pose
		// even after the player has run away. The room owns knockouts.
		if (stepped && row.hp > 0) {
			audio.clear(key);
			const fall = stepped.state.exitFall;
			if (fall) {
				resident.knockdown = fall[0];
				resident.face = row.yaw + fall[1];
				resident.street_ready = false;
				owner.street_ready = false;
			}
			return;
		}
		drawn[index] = row.mobile || stepped ? { ...owner, street_free: true, fight }
			: { ...owner, fight, x: row.px, y: row.py, z: row.pz,
			swing: 0, vx: 0, vy: 0, combo: 0, shot: 0, defense: 0, dash: 0, arms: 0, held: false };
		resident.fight = { key, side: 1, yaw: row.yaw };
		if (previous !== current.state && options.sound.running && !document.hidden) {
			audio.observe(key, previous, current.state, drawn[index], resident);
		}
		if (owner.mine && block === zone && !stepped) return current;
	}

	function update(drawn: Drawn[], local: Drawn | undefined, other: Map<string, FightFields[]>, now: number, dt: number) {
		if (!options.sound.running || document.hidden) audio.clear();
		const here = pit.room() ?? '';
		if (zone !== here) {
			suspend();
			locked = 0;
			cache.clear();
			attempt = contact = guardAction = leaving = undefined;
			zone = here;
		}
		const view = options.view();
		const clock = pit.streetSeconds();
		const walkers = view.streetPeople(clock);
		const rows = pit.client.authority?.replica.entities().filter(isFight).map(fightFields) ?? [];
		if (walkers.length || rows.length || other.size) prepare();
		const seen = new Set<string>();
		let own: Contact | undefined;
		for (const row of rows) own = renderContact(row, zone, drawn, view, seen) ?? own;
		for (const [block, records] of other) {
			for (const row of records) renderContact(row, block, drawn, view, seen);
		}
		for (const key of cache.keys()) if (!seen.has(key)) {
			audio.clear(key);
			cache.delete(key);
		}
		if (own) {
			// A failed target switch can also happen mid-grip. Let the next
			// confirmed move replace its hint, even without a new approach.
			if (contact?.row.action !== own.row.action || contact.state.action[0] !== own.state.action[0]) hud.clearMessage();
			impact(own);
			local = drawn.find(row => row.mine && row.kind === 'player') ?? local;
			const disposition = attemptDisposition(attempt, own.row);
			if (disposition === 'accepted') attempt = undefined;
			else if (disposition === 'abandon') abandon();
		} else hapticObserved = undefined;
		if (leaving && (!rows.some(r => r.action === leaving?.row.action) || own)) leaving = undefined;
		if (contact?.row.action !== own?.row.action) guardAction = undefined;
		contact = own;
		if (tightGrip !== own?.row.action || own?.state.action[0] !== 'Clinch') tightGrip = undefined;
		people = [];
		near = threat = undefined;
		me = local;
		if (!me || me.drive || me.dead || me.airborne || pit.arrival.snapshot()?.status !== 'playable') {
			locked = 0;
			if (me) input.clear();
			me = attempt = follow = undefined;
			hud.close();
			return local;
		}

		for (let i = 0; i + 8 < walkers.length; i += 9) {
			if (walkers[i] !== me.rx || walkers[i + 1] !== me.ry) continue;
			const id = walkers[i + 2];
			const row = rows.find(r => r.rival === id);
			const x = row?.x ?? walkers[i + 3], y = row?.y ?? walkers[i + 4], z = row?.z ?? walkers[i + 5];
			const hp = row?.hp ?? 100;
			const distance = Math.hypot(x - me.x, y - me.y);
			const hostile = !!row?.owner && row.owner === pit.hello()?.entity;
			const available = !!walkers[i + 8] && hp > 0 && (!row?.owner || hostile) && Math.abs(me.z - z) <= 0.4;
			const visible = distance <= 5 && view.project(me.rx * PIT_WORLD.roomSize + x, z + 1.25, me.ry * PIT_WORLD.roomSize + y).length === 2;
			// The same fallen body still blocks our next stride or strike
			// while the room confirms the separation.
			const released = leaving && row?.action === leaving.row.action ? leaving.state.exitFall : null;
			const p = { id, x, y, z, distance, hp, hostile, available, visible,
				running: row?.running, stumble: row?.stumble, knockdown: released?.[0] ?? row?.knockdown,
				vx: row?.vx ?? walkers[i + 6], vy: row?.vy ?? walkers[i + 7] };
			people.push(p);
			if (hostile && available && !p.stumble && !p.knockdown && !p.running && distance < (threat?.distance ?? 5)) threat = p;
		}
		if (intro && walkers.length && clock && people.length && view.view() === 'third') {
			// The direct street link arrives at the ordinary market spawn.
			// Set only the bearing. A full orbit would replace the selected
			// Habitats framing, including its shoulder offset and running zoom.
			// Prefer someone approaching the corner over someone who is
			// about to leave it while the last city meshes stream in.
			const cost = (p: Pedestrian) => Math.hypot(p.x + 1.15 * p.vx - me!.x, p.y + 1.15 * p.vy - me!.y);
			const p = people.filter(p => p.available).sort((a, b) => cost(a) - cost(b))[0];
			if (p) {
				shoulder = shoulderSide(p, me);
				const offset = shoulderAngle(0.52, p.distance, view.cameraState()[2], innerWidth / innerHeight);
				view.setCameraBearing(Math.atan2(me.y - p.y, me.x - p.x) + shoulder * offset);
				intro = false;
			}
		}
		near = choosePerson(people, me, forward());
		const lock = selected();
		if (!lock?.available || lock.distance > 10) locked = 0;
		const target = selected();
		const facing = target ?? (!attempt?.running && people.find(p => p.id === attempt?.id));
		const tracking = facing && !facing.knockdown && !facing.stumble && (!own || own.row.mobile) ? facing : undefined;
		if (tracking) {
			me.street_facing = true;
			// Bring up the hands on the way in, including the round trip
			// for the opener. Only the room can put anyone in a grip.
			const closing = attempt?.id === tracking.id && tracking.distance < 2.4;
			if ((closing || tracking.hostile && tracking.distance < 3.4) && !me.swing && !me.shot && !me.arms) me.street_ready = true;
			me.face = Math.atan2(tracking.y - me.y, tracking.x - me.x);
		}
		const orbit = own && !own.row.mobile ? pairedOrbitRate(own.state.action[0], own.state.age[0], locked === own.row.rival) : 0;
		const pair = orbit ? own?.row : undefined;
		const gap = pair ? Math.hypot(pair.x - me.x, pair.y - me.y) : tracking?.distance ?? 0;
		if ((pair || gap > 0.4) && view.view() === 'third' && !options.blocked() && now >= manualUntil) {
			const [yaw, , zoom] = view.cameraState();
			// Hold the same shoulder between punches so the camera
			// does not swing back seven degrees on every release.
			const reveal = pair || target?.hostile ? 0.84 : 0.72;
			const offset = shoulderAngle(pair ? reveal : Math.min(reveal, 1.75 / gap), gap, zoom, innerWidth / innerHeight);
			const error = pair ? gripCorrection(yaw, pair.yaw, shoulder, offset) : angle(me.face - Math.PI + shoulder * offset - yaw);
			const delta = orbitStep(error, pair ? orbit : 4.5, dt);
			if (delta) view.setCameraBearing(yaw + delta);
		}
		const current = (own?.row.mobile && target ? target : people.find(p => p.id === (own?.row.rival ?? attempt?.id)))
			?? target ?? threat ?? near;
		if (!current || options.blocked()) {
			hud.close();
			return local;
		}
		if (locked || busy() || current.hostile) me.street_target = current.id;
		// Cycling in a grip selects the next person without changing the
		// current throw. Keep its prompts and health on the actual pair.
		const { rx, ry } = me;
		const marker = (person: Pedestrian): [number, number] | undefined => {
			const point = view.streetMarker(rx, ry, person.id);
			return point.length === 2 ? [point[0], point[1]] : undefined;
		};
		hud.draw({
			device, locked: !!target, paired: !!own && !own.row.mobile,
			hostile: current.hostile, hp: current.hp, playerHp: me.hp,
			next: target && target !== current ? { point: marker(target), hostile: target.hostile } : undefined,
			distance: current.distance, point: marker(current),
			status: own?.state, armed: false, closing: !!attempt, tightGrip: tightGrip !== undefined, stumble: current.stumble, knockdown: current.knockdown,
			running: !locked && runningToward(me, current),
			approachingGrip: !!attempt && !!(attempt.keys & GRAB) && !(attempt.keys & MODIFIER),
			direction: input.direction & (UP | DOWN | LEFT | RIGHT)
		});
		return local;
	}

	return {
		playSounds: (emit: PlaceSound) => audio.play(options.view(), emit),
		update, command, sent, pad, sample, movement, busy, cycling: () => ltDown,
		needsInput: () => active() && !options.blocked(),
		defending: ownsY,
		state: () => ({ zone, locked, near: near?.id, threat: threat?.id, approaching: attempt?.id,
			loaded: installed === options.view(), people, mobile: contact?.row.mobile, status: contact?.state, target: contact?.row.rival })
	};
}
