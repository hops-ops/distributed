/**
 * Mob Pit on WebGPU (`three-rs-wasm`), beside the Babylon page.
 *
 * Networking stays in `client.ts`: zone watches, doorway handoffs and
 * `handoffFrame`. Prediction calls `pit_step` inside the renderer wasm
 * (`pitStepFields`) instead of the generated scratch-buffer module.
 * Room meshes are built in that same wasm from `pit_room` / `terrain`.
 * Proximity wake and the bow path still use the generated pure module.
 *
 * The wasm package is a build output (`examples/game/renderer/build.sh` →
 * `public/mobpit-renderer/`). This module loads it with a runtime import so
 * `tsc` and the default Vite build do not require it, and so Vite dev does
 * not try to transform a file under `public/`.
 */
import { InputPacer, type EntityFields, type FieldValue, type RenderedEntity } from '@hops-ops/distributed/game';

import {
	BUTTON,
	PIT_RULES,
	isMob,
	isPillar,
	isPit,
	isPlayer,
	mobFields,
	playerFields,
	type PitInput
} from '../generated/mobpit/index.ts';
import { DevApi } from '../shared/dev-api.ts';
import { Hud } from '../shared/hud.ts';
import { cameraRelative, InputSampler, PAD, rightStick, toAxis } from '../shared/input.ts';
import {
	createMobPitClient,
	DEFAULT_ZONE,
	MobPitApi,
	parseRoom,
	ROOM_SIZE,
	withoutHomeCopies,
	type MobPitClient
} from './client.ts';

const GLUE_PATH = '/mobpit-renderer/mobpit_renderer.js';
/** Radians per pixel, matching the renderer's `look` (first, then orbit). */
const LOOK_PX = { first: 0.0025, orbit: 0.005 } as const;
const STICK_YAW = 2.6;
const STICK_PITCH = 1.6;
const CLICK_SLOP_PX = 5;

type PitView = {
	setFocus(seed: number, x: number, y: number): void;
	setFollow(x: number, up: number, y: number): void;
	sync(json: string): void;
	render(): void;
	forwardX(): number;
	forwardY(): number;
	aimYaw(): number;
	aimPitch(): number;
	view(): string;
	setView(view: string): void;
	look(dx: number, dy: number): void;
	info(): string;
};

type RendererGlue = {
	default: () => Promise<unknown>;
	pitStepFields(state: Float64Array, input: Float64Array, seed: number, x: number, y: number): Float64Array;
	PitRenderer: { mount(canvas: HTMLCanvasElement): Promise<PitView> };
};

const params = new URLSearchParams(location.search);
const forcedZone = params.get('zone') ?? undefined;
const storedName = (() => {
	try {
		return localStorage.getItem('game-demos.name') ?? undefined;
	} catch {
		return undefined;
	}
})();
const name = params.get('name') ?? storedName;
const pinContent = params.has('old');
const WAKE_KEY = 'game-demos.mobpit.wake';
const wakeInitial = (() => {
	try {
		return localStorage.getItem(WAKE_KEY) !== 'off';
	} catch {
		return true;
	}
})();

function stageCanvas(): HTMLCanvasElement {
	const node = document.getElementById('stage');
	if (!(node instanceof HTMLCanvasElement)) throw new Error('missing #stage canvas');
	return node;
}
const canvas = stageCanvas();

const status = document.getElementById('webgpu-status');
function fail(message: string): void {
	if (status === null) return;
	status.hidden = false;
	status.textContent = message;
}

const num = (value: FieldValue | undefined): number => (typeof value === 'number' ? value : 0);

async function loadRenderer(): Promise<{ step: RendererGlue['pitStepFields']; view: PitView }> {
	// Vite rewrites `import()` and then refuses to transform a file under
	// `public/` (`?import` → 500). A runtime import fetches the static file,
	// and tsc never resolves the gitignored wasm package.
	const gluePath = GLUE_PATH;
	let glue: RendererGlue;
	try {
		const importGlue = new Function('url', 'return import(url)') as (url: string) => Promise<RendererGlue>;
		glue = await importGlue(gluePath);
		await glue.default();
	} catch (error) {
		throw new Error(
			`WebGPU renderer is not built (${String(error)}). From examples/game/renderer run ./build.sh, then reload. The Babylon page at /mobpit/ does not need it.`
		);
	}
	try {
		const view = await glue.PitRenderer.mount(canvas as HTMLCanvasElement);
		return { step: glue.pitStepFields, view };
	} catch (error) {
		throw new Error(`WebGPU mount failed (${String(error)}). three-rs-wasm has no WebGL2 fallback; use /mobpit/ on this browser.`);
	}
}

function packState(state: EntityFields): Float64Array {
	return new Float64Array([
		num(state.x),
		num(state.y),
		num(state.vx),
		num(state.vy),
		num(state.dash),
		num(state.cd),
		num(state.z),
		num(state.vz),
		num(state.air),
		num(state.buf),
		state.held === true ? 1 : 0
	]);
}

function packInput(input: PitInput): Float64Array {
	return new Float64Array([input.mx, input.my, input.buttons, input.yaw, input.pitch, input.shot, input.delayMs]);
}

function unpackStep(next: Float64Array): Record<string, FieldValue> {
	return {
		x: next[0] ?? 0,
		y: next[1] ?? 0,
		vx: next[2] ?? 0,
		vy: next[3] ?? 0,
		dash: next[4] ?? 0,
		cd: next[5] ?? 0,
		z: next[6] ?? 0,
		vz: next[7] ?? 0,
		air: next[8] ?? 0,
		buf: next[9] ?? 0,
		held: (next[10] ?? 0) !== 0
	};
}

type Drawn = {
	k: string;
	kind: 'player' | 'mob';
	rx: number;
	ry: number;
	x: number;
	y: number;
	z: number;
	face: number;
	tier: number;
	mine: boolean;
	dead: boolean;
};

function drawnOf(entity: RenderedEntity, mine: boolean): Drawn | undefined {
	if (entity.stale || isPit(entity) || isPillar(entity)) return undefined;
	const room = parseRoom(entity.zoneId);
	if (room === undefined) return undefined;
	if (isMob(entity)) {
		const mob = mobFields(entity);
		return {
			k: entity.key,
			kind: 'mob',
			rx: room[0],
			ry: room[1],
			x: mob.x,
			y: mob.y,
			z: 0,
			face: mob.face,
			tier: mob.tier,
			mine: false,
			dead: false
		};
	}
	if (!isPlayer(entity)) return undefined;
	const player = playerFields(entity);
	return {
		k: entity.key,
		kind: 'player',
		rx: room[0],
		ry: room[1],
		x: player.x,
		y: player.y,
		z: player.z,
		face: player.face,
		tier: 0,
		mine,
		dead: player.dead
	};
}

const api = new DevApi({ name: () => name });
const pitApi = new MobPitApi();

void loadRenderer()
	.then(({ step, view }) => start(step, view))
	.catch((error: unknown) => fail(error instanceof Error ? error.message : String(error)));

function start(step: RendererGlue['pitStepFields'], view: PitView): void {
	let pit: MobPitClient | undefined = undefined;
	const predict = (state: EntityFields, input: PitInput, _dtMs: number): Record<string, FieldValue> => {
		// `pit` is still unset while createMobPitClient runs. Until hello and
		// the authority room exist, return nothing: the same as the scratch
		// module before setContext. Read the room at call time so a doorway
		// handoff (authority already moved) steps in the new room.
		if (pit === undefined) return {};
		const hello = pit.hello();
		const room = parseRoom(pit.room() ?? '');
		if (hello === undefined || room === undefined) return {};
		return unpackStep(step(packState(state), packInput(input), hello.seed, room[0], room[1]));
	};
	pit = createMobPitClient({
		api,
		pinContent,
		wake: wakeInitial,
		liveVersion: async () => (await pitApi.content()).state?.version ?? '',
		predict
	});
	const client = pit.client;

	const hud = new Hud({
		title: 'Mob Pit · WebGPU',
		hint: 'three-rs-wasm WebGPU. WASD move · Space attack · R / click laser · E dash · Q jump · V first person · drag orbits · wheel zooms. Babylon stays at /mobpit/.',
		client,
		devApi: api
	});
	hud.toggle('Client prediction', true, (on) => client.setPredictionEnabled(on), 'p');
	hud.toggle('First-person view (click to look)', false, (on) => view.setView(on ? 'first' : 'third'), 'v', PAD.r3);
	let compensated = true;
	hud.toggle('Lag compensation (ranged)', true, (on) => (compensated = on), 'c', PAD.view);
	hud.toggle(
		'Wake rooms in reach',
		wakeInitial,
		(on) => {
			pit?.setWakeRooms(on);
			try {
				localStorage.setItem(WAKE_KEY, on ? 'on' : 'off');
			} catch {
				// Private mode: the toggle still applies for this page.
			}
		},
		'n'
	);

	const sampler = new InputSampler();
	const commandFrames = new InputPacer({ tickRate: () => client.authority?.connection.welcome?.tickRate });
	let fireQueued = false;
	let lastFireAt = 0;
	window.addEventListener('keydown', (event) => {
		if (event.code === 'KeyR' && !event.repeat) fireQueued = true;
	});
	let clickFrom: { x: number; y: number } | undefined;
	canvas.addEventListener('pointerdown', (event) => {
		if (event.button !== 0) return;
		if (view.view() === 'first') {
			if (document.pointerLockElement !== canvas) {
				void canvas.requestPointerLock?.();
				return;
			}
			fireQueued = true;
			return;
		}
		clickFrom = { x: event.clientX, y: event.clientY };
	});
	window.addEventListener('pointerup', (event) => {
		if (event.button !== 0 || clickFrom === undefined) return;
		if (Math.hypot(event.clientX - clickFrom.x, event.clientY - clickFrom.y) <= CLICK_SLOP_PX) fireQueued = true;
		clickFrom = undefined;
	});
	document.addEventListener('mousemove', (event) => {
		if (view.view() !== 'first' || document.pointerLockElement !== canvas) return;
		view.look(event.movementX, event.movementY);
	});

	const sendCommandFrame = (): void => {
		const sample = sampler.sample();
		if (sample.fire) fireQueued = true;
		const move = cameraRelative(sample, { x: view.forwardX(), y: view.forwardY() });
		const first = view.view() === 'first';
		let input: PitInput = {
			mx: toAxis(move.x),
			my: toAxis(move.y),
			buttons: (sample.action ? BUTTON.attack : 0) | (sample.alt ? BUTTON.dash : 0) | (sample.jump ? BUTTON.jump : 0) | (first ? BUTTON.aim : 0),
			yaw: view.aimYaw(),
			pitch: view.aimPitch(),
			shot: 0,
			delayMs: 0
		};
		const now = performance.now();
		if (fireQueued && now - lastFireAt >= (PIT_RULES.fireCooldown * 1000) / 30) {
			const shot = pit?.aimShot(input.yaw, input.pitch, compensated, first);
			if (shot !== undefined) {
				input = { ...input, ...shot.input, buttons: input.buttons | shot.input.buttons };
				lastFireAt = now;
			}
		}
		fireQueued = false;
		client.sendInput(input);
	};

	const crosshair = document.createElement('div');
	crosshair.className = 'pit-crosshair';
	crosshair.textContent = '+';
	document.body.append(crosshair);

	let last = performance.now();
	const frame = (now: number): void => {
		const dt = Math.min(now - last, 50) / 1000;
		last = now;
		const stick = rightStick();
		if (stick.x !== 0 || stick.y !== 0) {
			if (view.view() === 'first') {
				view.look((stick.x * STICK_YAW * dt) / LOOK_PX.first, (-stick.y * STICK_PITCH * dt) / LOOK_PX.first);
			} else {
				view.look((stick.x * STICK_YAW * dt) / LOOK_PX.orbit, (stick.y * STICK_PITCH * dt) / LOOK_PX.orbit);
			}
		}
		commandFrames.update(now, sendCommandFrame);
		const hello = pit?.hello();
		const here = parseRoom(pit?.room() ?? '');
		if (hello !== undefined && here !== undefined) view.setFocus(hello.seed, here[0], here[1]);
		const rendered = withoutHomeCopies(client.render());
		const authority = client.authority;
		const drawn: Drawn[] = [];
		let me: { hp: number; dead: boolean; x: number; y: number; z: number } | undefined;
		for (const entity of rendered) {
			const mine =
				entity.predicted ||
				(authority !== undefined && hello !== undefined && entity.zoneId === authority.zoneId && entity.id === hello.entity);
			const row = drawnOf(entity, mine);
			if (row === undefined) continue;
			drawn.push(row);
			if (mine && isPlayer(entity)) {
				const player = playerFields(entity);
				me = { hp: player.hp, dead: player.dead, x: row.rx * ROOM_SIZE + player.x, y: row.ry * ROOM_SIZE + player.y, z: player.z };
			}
		}
		if (me !== undefined) view.setFollow(me.x, me.z + 1.2, me.y);
		try {
			view.sync(JSON.stringify(drawn));
			view.render();
		} catch (error) {
			fail(`WebGPU frame failed: ${String(error)}`);
			return;
		}
		crosshair.style.display = view.view() === 'first' ? '' : 'none';
		hud.frame({ entities: rendered.length });
		hud.row('Renderer', view.info());
		hud.row('Prediction', client.predictionEnabled ? 'on (pit_step in the renderer wasm)' : 'off (raw round trip)');
		hud.row('Pending inputs', String(client.predictor?.pending.length ?? 0));
		hud.row('HP', me === undefined ? '—' : me.dead ? 'dead' : String(me.hp));
		const awake = [...(pit?.near() ?? [])];
		hud.row('Wake rooms in reach (N)', pit?.wakeRooms() ? (awake.length === 0 ? 'on · no doorway in reach' : `on · ${awake.join(', ')}`) : 'off');
		hud.row('View', view.view());
		requestAnimationFrame(frame);
	};
	requestAnimationFrame(frame);

	void (async () => {
		const live = await pitApi.content().catch(() => undefined);
		client.setContentVersion(live?.state?.version ?? '');
		const zone = forcedZone ?? (await pitApi.startRoom(api.guest).catch(() => DEFAULT_ZONE));
		await client.connect(zone);
		hud.row('Status', 'connected');
	})().catch((error: unknown) => hud.row('Status', `failed: ${String(error)}`));
}
