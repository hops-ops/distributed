import { BUTTON, RUN_PHASES, fightFields, isFight, type FightFields, type PitFields, type PitInput } from '#mobpit';
import { PAD } from '../../shared/input.ts';
import type { HabitatSound } from '../habitat-sound.ts';
import type { MobPitClient } from '../client.ts';
import { choose, read, type Catalog } from '../outfit.ts';
import { readyFrame } from '../encounter.ts';
import type { Drawn } from '../webgpu.ts';
import { bank } from './assets.ts';
import type { FightStart } from './destination.ts';
import { FieldInput } from './field-input.ts';
import { fieldHud, type ArenaStatus, type Device } from './field-hud.ts';

export interface FightRenderer {
	setFightMotions(data: Uint8Array): void;
	fightFrame(key: string, frame: Uint8Array): string;
	view(): string;
	setView(mode: string): void;
	forwardX(): number;
	forwardY(): number;
}

type Options = {
	pit: MobPitClient;
	signal: AbortSignal;
	catalog: Catalog;
	start: FightStart | undefined;
	blocked(): boolean;
	view(): FightRenderer;
	sword(gear: number): boolean;
	playerName(): string;
	travel: boolean;
	sound: HabitatSound;
	audio?: HTMLInputElement;
	pulse(heavy: boolean): void;
};
type Round = { view: FightFields; state: ArenaStatus; rival?: Drawn };
type Start = { slot: number; target: number; armed: boolean; sent?: number };

const LIVE = 1, SPAR = 2, PRACTICE = 3, COUNTER = 4, LEAVE = 5;
const refusal = ['', 'Finish your current action first.', 'Get within 5 m on the same level.',
	'Move onto clear, level ground for throws.', 'That space or opponent is taken.', 'Equip a sword and shield for an armed wave fight.'];

// One exclusive PitInput. The room owns both positions, all timing and damage.
export function fightCommand(slot: number, id: number, keys = 0, armed = false): PitInput {
	return {
		buttons: BUTTON.bedOne | BUTTON.bedTwo | BUTTON.noComp | BUTTON.aim,
		mx: slot, my: Number(armed), shot: keys, delayMs: id, yaw: 0, pitch: 0
	};
}

export function arenaFights(options: Options) {
	const { pit, signal, catalog } = options;
	const input = new FieldInput();
	const held = new Set<string>();
	const dye = catalog.features.find(field => field.key === 'dye')!;
	const shorts = choose(catalog.everyday, catalog.slots.find(field => field.key === 'legs')!, 1);
	let round: Round | undefined, pending: Start | undefined;
	let leaving = false, waves = false, autoFocus = false;
	let firstView: string | undefined;
	let knockout: { pair: Drawn[]; until: number } | undefined;
	let device: Device = 'keys';
	let intro = options.start;
	let phase = 'none', zone = '', target = 0, wielding = false;
	let ltDown: number | undefined, previousPad = 0, padPaused = false, stickReady = false;
	let install: Promise<void> | undefined, installed: FightRenderer | undefined;
	let disabled = false, retryAt = 0;
	const cache = new Map<string, Round>();
	const busy = () => !!round || !!pending;
	const live = () => phase === 'active';
	const ready = () => ['idle', 'victory', 'wipe'].includes(phase);
	const hud = fieldHud(signal, action => {
		if (action === 'sound') {
			if (options.audio) options.audio.click();
			else if (options.sound.running) options.sound.stop();
			else void options.sound.start().catch(() => hud.message('Sound unavailable on this device.'));
		} else if (action === 'leave') exit();
		else if (action === 'waves') exit(true);
		else if (action === 'focus') focus();
		else if (action === 'kit') restart(!round?.state.armed);
		else if (action === 'rematch') restart();
		else start(action === 'practice' ? PRACTICE : action === 'counter' ? COUNTER : SPAR, 0, !!round?.state.armed);
	}, (bits, pointer) => input.touch(bits, pointer), options.travel);

	// Use exactly one confirmed contact, independent of drawing frequency.
	// A reconnect must not play a whole history of old hits.
	function impact(s: Round['state']) {
		const e = s.event;
		// A batch of snapshots can arrive after the hands close but before
		// the throw selection opens. The grip is still current throughout
		// that interval. Never replay its pulse once a throw has begun.
		const grip = e.kind === 'Gripped' && s.action[0] === 'Clinch';
		const freshTicks = grip ? (s.window?.[0] ?? 5) : 5;
		if (!e.serial || s.tick - e.tick > freshTicks || document.hidden) return;
		const pan = s.face * (e.who ? -0.21 : 0.21);
		const hard = s.health.includes(0) || e.points >= 16;
		if (e.kind === 'Landed' && e.action !== 'Whip') {
			const floor = ['Double', 'Hip', 'Reap', 'Shoulder', 'Slam', 'Bridge'].includes(e.action);
			options.sound.cue(floor ? 'land' : 'bashHit', { level: hard ? 1 : 0.7, pan });
		} else if (e.kind === 'Blocked' || e.kind === 'Parried') {
			options.sound.cue(s.armed ? 'clink' : 'bashHit', { level: 0.65, pan });
		} else if (e.kind === 'Gripped' || e.kind === 'Escaped' || e.kind === 'Reversed' || e.action === 'Whip') {
			options.sound.cue('throw', { level: 0.42, pan });
		} else return;
		if (device !== 'keys') options.pulse(hard);
	}

	function prepare() {
		if (installed === options.view() || install || disabled) return;
		const view = options.view();
		install = fetch(bank, { signal }).then(async res => {
			if (!res.ok) throw Error('Unavailable motions');
			const data = new Uint8Array(await res.arrayBuffer());
			if (signal.aborted || view !== options.view()) return;
			view.setFightMotions(data);
			installed = view;
			cache.clear();
		}).catch(() => {
			if (signal.aborted || view !== options.view()) return;
			// A failed download must release the controls and original
			// camera. Only an explicit new start should retry the request.
			disabled = true;
			autoFocus = false;
			if (busy()) finish();
			hud.message('Could not load wrestling moves. Choose Spar or Engage to retry.');
		}).finally(() => { install = undefined; });
	}

	function start(slot: number, rival: number, armed: boolean) {
		if (options.blocked() || pending || !zone || (rival ? !live() : !ready())) return;
		disabled = false;
		prepare();
		input.clear();
		// S+grab and Shift+strike also work as the opening move from play.
		for (const key of held) input.keyDown(key);
		leaving = false;
		pending = { slot, target: rival, armed };
		firstView ??= options.view().view();
		if (options.view().view() === 'first') {
			if (document.pointerLockElement) document.exitPointerLock();
			options.view().setView('third');
		}
	}

	function restart(armed = !!round?.state.armed) {
		if (!round || round.view.rival) return;
		start([PRACTICE, COUNTER, SPAR][round.state.mode] ?? SPAR, 0, armed);
	}

	function finish() {
		round = pending = knockout = undefined;
		stickReady = false;
		leaving = false;
		input.clear();
		if (firstView === 'first') options.view().setView(firstView);
		firstView = undefined;
		hud.close();
	}

	function exit(fightWaves = false) {
		if (fightWaves && !ready()) return;
		waves = fightWaves;
		autoFocus = fightWaves;
		input.clear();
		if (round || pending?.sent !== undefined) leaving = true;
		else finish();
	}

	function focus() {
		if (busy()) exit();
		else if (live()) {
			if (target) start(LIVE, target, wielding);
			else hud.message('Face an unclaimed raider within 5 m.');
		} else if (ready()) start(SPAR, 0, false);
	}

	const off = pit.on('fightRefused', ({ reason }, inZone) => {
		if (zone !== inZone || !pending) return;
		pending = undefined;
		retryAt = performance.now() + 850;
		if (!round) finish();
		hud.message(refusal[reason] || 'Cannot start here.');
	});
	signal.addEventListener('abort', () => { off(); input.clear(); }, { once: true });

	// Capture before the gear, shooting and movement shortcuts. Releases
	// still reach their owners, so holding a key through a transition is safe.
	window.addEventListener('keydown', e => {
		if (e.ctrlKey || e.metaKey || e.altKey || options.blocked() ||
			e.target instanceof HTMLElement && e.target.closest('input, select, textarea, [contenteditable=true], dialog')) return;
		if (!busy() && !(ready() || live())) return;
		const key = e.code;
		if (['KeyW', 'KeyA', 'KeyS', 'KeyD', 'ArrowUp', 'ArrowLeft', 'ArrowDown', 'ArrowRight', 'ShiftLeft', 'ShiftRight'].includes(key)) held.add(key);
		if (key === 'Tab' && (e.target === document.body || e.target instanceof HTMLCanvasElement)) {
			if (!e.repeat && !e.shiftKey) focus();
			else if (e.shiftKey) return;
		} else if (!busy() && live() && target && ['KeyJ', 'KeyK', 'KeyL'].includes(key) && !e.repeat) {
			focus();
			input.keyDown(key);
		} else if (!busy()) return;
		else if (key === 'Escape') { if (!e.repeat) exit(); }
		else if (key === 'KeyR') { if (!e.repeat) restart(); }
		else if (key === 'KeyG') { if (!e.repeat) restart(!round?.state.armed); }
		else if (key === 'Enter' && !(e.target instanceof HTMLButtonElement)) { if (!e.repeat) exit(true); }
		else if (key === 'Tab' || (e.target instanceof HTMLButtonElement && ['Enter', 'Space'].includes(key))) return;
		else if (!e.repeat) input.keyDown(key);
		e.preventDefault();
		e.stopImmediatePropagation();
		device = 'keys';
	}, { capture: true, signal });
	window.addEventListener('keyup', e => { held.delete(e.code); input.keyUp(e.code); }, { capture: true, signal });
	const suspendInput = () => { held.clear(); input.clear(); ltDown = undefined; padPaused = true; hud.clearChoice(); };
	window.addEventListener('blur', suspendInput, { signal });
	document.addEventListener('visibilitychange', () => { if (document.hidden) suspendInput(); }, { signal });

	function pad(devicePad: Gamepad | undefined, blocked: boolean) {
		const pad = devicePad?.mapping === 'standard' ? devicePad : undefined;
		const buttons = pad?.buttons.reduce((bits, btn, i) => btn.pressed ? bits | (1 << i) : bits, 0) ?? 0;
		const paused = blocked || options.blocked();
		if (!pad || paused || padPaused) {
			if (!pad) device = 'keys';
			stickReady = false;
			hud.clearChoice();
			ltDown = undefined;
			previousPad = buttons;
			padPaused = paused;
			input.pad(pad, false);
			if (paused) input.clear();
			return;
		}
		const edge = buttons & ~previousPad;
		previousPad = buttons;
		if (!busy() && !live() && !ready()) {
			input.pad(pad, false);
			return;
		}
		if (edge || pad.axes.some(v => Math.abs(v) > 0.38)) device = /playstation|dualsense|dualshock|054c/i.test(pad.id) ? 'ps' : 'pad';
		if (edge & 64) ltDown = performance.now();
		if (!(buttons & 64) && ltDown !== undefined) {
			if (performance.now() - ltDown < 200) focus();
			ltDown = undefined;
		}
		if (!busy() && live() && target && (edge & 6)) focus();
		if (busy()) {
			// One step per right-stick flick. Never arm an option with a
			// camera input held through the transition into the fight.
			const x = pad.axes[2] ?? 0;
			if (Math.abs(x) < 0.28) stickReady = !!round && !pending;
			else if (stickReady && Math.abs(x) > 0.65 && round && !pending) {
				hud.browse(Math.sign(x));
				stickReady = false;
			}
			if (edge & (1 << PAD.menu)) restart();
			else if (edge & (1 << PAD.r3) && round && !pending) hud.choose();
			input.pad(pad);
		} else input.pad(pad, false);
	}

	function command(): PitInput | undefined {
		if (pending) {
			if (pending.sent === undefined && installed === options.view()) {
				pending.sent = performance.now();
				return fightCommand(pending.slot, pending.target, input.read(pending.armed, false), pending.armed);
			}
			if (pending.sent && performance.now() - pending.sent > 2400) {
				pending = undefined;
				if (!round) finish();
				hud.message('No confirmation from the arena. Try again.');
			}
			// Do not replay an opening grab while the room answers. Keep
			// presses made during the wait for the first confirmed tick.
			return fightCommand(0, round?.view.round ?? 0);
		}
		if (round) {
			if (leaving) return fightCommand(LEAVE, round.view.round);
			const s = round.state;
			const grip = s.lead !== null || s.action[0] === 'Reach' || s.approachingGrip;
			const until = (s.cue[1] ?? -Infinity) - s.age[1];
			const reversing = !s.armed && !s.hitStop && s.parryReady[0] && (s.action[0] === 'Ready' || s.canCancel[0]) &&
				until > 0 && until <= s.reversalTicks && s.gap <= s.reach[1];
			return fightCommand(0, round.view.round, options.blocked() ? 0 : input.read(s.armed, grip, reversing));
		}
		if (waves) {
			waves = false;
			return readyFrame(false);
		}
	}

	function update(drawn: Drawn[], me: Drawn | undefined, stats: PitFields | undefined, now: number) {
		const run = stats?.run ?? 0;
		const here = pit.room() ?? '';
		if (zone !== here) {
			if (busy()) finish();
			held.clear();
			zone = here;
			cache.clear();
			waves = autoFocus = false;
			target = 0;
		}
		phase = RUN_PHASES[run] ?? 'none';
		const playable = pit.arrival.snapshot()?.status === 'playable' && me && !me.dead && !me.drive && !me.airborne;
		if (!playable || !run || !me) {
			if (busy() && (me?.dead || !zone || me?.drive || me?.airborne)) finish();
			hud.available(playable && !run && !options.blocked() ? 'travel' : 'none', false);
			return;
		}
		wielding = options.sword(me.gear ?? catalog.everyday);
		const authority = pit.client.authority;
		// Use the latest authoritative checkpoint. Interpolated room entities
		// are deliberately behind it and would shorten reversal windows.
		const active = authority?.replica.entities().filter(isFight).map(fightFields) ?? [];
		let own: Round | undefined;
		const view = options.view();
		if (active.length || pending) prepare();
		const seen = new Set<string>();
		const mine = pit.hello()?.entity;
		const claimed = new Set<number>();
		const rows = new Map(drawn.map(d => [d.k, d]));
		for (const f of active) {
			claimed.add(f.rival);
			if (installed !== view) continue;
			const owner = rows.get(zone + ':' + f.owner);
			const key = zone + ':' + f.owner + '/' + f.round;
			let match = cache.get(key);
			let rival = f.rival ? rows.get(zone + ':' + f.rival) : undefined;
			if (!owner || owner.dead) continue;
			// A final contact can arrive after removal of the mob row. Use
			// its last outfit until the room releases the contact pause.
			if (!rival && f.knockout && match?.rival) {
				rival = match.rival;
				drawn.push(rival);
			}
			if (f.rival && !rival) continue;
			seen.add(key);
			if (match?.view.playback !== f.playback) {
				match = { view: f, state: JSON.parse(view.fightFrame(key, f.playback)), rival };
				cache.set(key, match);
			} else match.view = f;
			const { state } = match;
			state.approachingGrip = f.approachingGrip;
			const trainer = 1 - (owner.avatar ?? 0);
			const opponent: Drawn = rival ?? {
				k: key + '/trainer', kind: 'player', avatar: trainer, look: choose(catalog.starters[trainer], dye,
					read(owner.look ?? 0, dye) === 2 ? 5 : 2),
				gear: shorts, tier: 0, dead: false, mine: false, hp: 100,
				rx: owner.rx, ry: owner.ry, x: f.x, y: f.y, z: f.z, face: f.yaw
			};
			if (!rival) drawn.push(opponent);
			if (f.owner === mine) {
				if (rival) {
					state.health = [owner.hp, f.knockout ? 0 : rival.hp];
					if (f.knockout) state.winner = 0;
				}
				if (round?.view.round !== f.round || round.state.event.serial !== state.event.serial) impact(state);
				own = match;
				if (pending?.sent !== undefined && f.round !== round?.view.round) pending = undefined;
				round = match;
				hud.draw(state, device, options.playerName(), trainer ? 'Lyra' : 'Kael',
					rival ? stats?.wave : undefined, leaving, options.sound.running);
			}
			const pair: Drawn[] = [owner, opponent].map((d, i) => {
				// Clone the displayed row. The original also belongs to the
				// damage and handoff histories and must stay in world space.
				return { ...d, dead: false, fight: [key, i, state.armed], x: f.x, y: f.y, z: f.z, face: f.yaw,
					swing: 0, vx: 0, vy: 0, combo: 0, shot: 0, defense: 0, dash: 0, tele: 0, state: 0, interest: 0, arms: 0, held: false };
			});
			drawn[drawn.indexOf(owner)] = pair[0];
			drawn[drawn.indexOf(opponent)] = pair[1];
			if (f.owner === mine) knockout = f.knockout && autoFocus ? { pair, until: now + 300 } : undefined;
		}
		for (const key of cache.keys()) if (!seen.has(key)) cache.delete(key);
		if (!own && round && !active.some(f => f.owner === mine)) {
			if (knockout && autoFocus && live()) round = undefined;
			else finish();
		}
		target = 0;
		if (live() && !busy()) {
			let best = -Infinity;
			for (const d of drawn) {
				if (d.kind !== 'mob' || d.raider === undefined || d.dead || !d.k.startsWith(here + ':')) continue;
				const id = Number(d.k.slice(here.length + 1));
				if (claimed.has(id)) continue;
				const dx = d.x - me.x, dy = d.y - me.y;
				const gap = Math.hypot(dx, dy);
				if (gap > 5 || Math.abs(d.z - me.z) > 0.2) continue;
				const score = (dx * view.forwardX() + dy * view.forwardY()) / Math.max(0.1, gap) - gap * 0.16;
				if (score > best) { best = score; target = id; }
			}
			if (autoFocus && target && now >= retryAt && !options.blocked()) focus();
		}
		// Keep just the last confirmed poses and camera across the round trip
		// to claim the next raider. The old round cannot send any more input.
		if (knockout && !round) {
			if (!pending) finish();
			else if (!autoFocus || !live() || now > knockout.until || installed !== view) {
				knockout = undefined;
				hud.close();
			} else {
				for (const actor of knockout.pair) {
					const index = drawn.findIndex(d => d.k === actor.k);
					if (index < 0) drawn.push(actor);
					else drawn[index] = actor;
				}
			}
		}
		if (intro && (ready() || live()) && !busy() && !options.blocked()) {
			if (intro === 'waves') {
				intro = undefined;
				if (live()) autoFocus = true;
				else exit(true);
			} else if (ready()) {
				const choice = intro;
				intro = undefined;
				start(choice === 'practice' ? PRACTICE : choice === 'counter' ? COUNTER : SPAR, 0, choice === 'sword');
			} else {
				// An invitation to train must never engage a live opponent.
				intro = undefined;
				hud.message('A wave is underway. Choose Spar when the arena is idle.');
			}
		}
		hud.available(busy() || options.blocked() ? 'none' : phase, !!target);
	}

	return { busy, update, command, pad, state: () => round?.state };
}
