/** World interactions use the normal command stream. All map coordinates
 * stay room-local until a projection, even on the outer edges of the world. */
import { firePatchFields, isFirePatch, isPit, pitFields, PIT_WORLD } from '#mobpit';
import type { RenderedEntity } from '@hops-ops/distributed/game';
import { parseRoom } from './client.ts';
import { habitatShortcut } from './habitat-heading.ts';
import { destinations, destinationName } from './survey-marks.ts';
import { seedCatalog, type Bed } from './seed-catalog.ts';
import './expedition.css';

type XY = [number, number];
export type ExpeditionInfo = {
	action?: string;
	mode: number;
	garden?: XY;
	tree?: XY;
	orchard?: string;
	smithy?: XY;
	fall?: XY;
	cascade?: [flow: number, frozen: number];
	home?: XY;
	homeRoom?: XY;
	localHome?: boolean;
	homeSearch?: boolean;
	design?: boolean;
	airborne: number;
	vent?: XY;
	deep?: XY | null;
	storm?: XY;
	wildfire?: XY | null;
	year: number;
	smithing: boolean;
	elapsed: number;
	plots: number[];
	varieties: number[];
	bed?: Bed | null;
	heat: number;
	metal: number;
	stage: number;
	epoch: number;
	cold: number;
	next: number;
	wind: XY;
	rain: number;
	level: number;
	depth: number;
	submerged: number;
	snow: number;
	overflow: number;
	melt: number;
	scorched: number;
	struck: number;
	broken: number;
	vortex: XY;
	dangerRadius: number;
};

type Scene = {
	observeLife(packet: string): void;
	worldInfo(): string;
	streetRide(): string | undefined;
	streetPose(): Float64Array;
	setCamera(alpha: number, beta: number, radius: number): void;
	forwardX(): number;
	forwardY(): number;
};

const places = [...destinations, 'wildfire', 'storm'] as const;
const title = { ...destinationName, wildfire: 'Nearest fire', storm: 'Tornado' };
type Place = typeof places[number];

function landmark(place: Place, info: ExpeditionInfo): string {
	if (place === 'tree' && info.orchard) return title.tree + ' · ' + info.orchard;
	if (place !== 'fall' || !info.cascade) return title[place];
	const [flow, frozen] = info.cascade;
	if (frozen > 0.7) return 'Frozen falls';
	if (frozen > 0.24) return 'Icy falls';
	return flow > 0.67 ? 'Swollen falls' : flow < 0.26 ? 'Spring trickle' : 'Waterfall';
}
type Player = { rx: number; ry: number; x: number; y: number; dead: boolean; vx?: number; vy?: number; drive?: number; dash?: number; travel?: number };

export function expedition(params: URLSearchParams, signal: AbortSignal, catalogue: () => string, paused?: () => boolean) {
	const layer = document.createElement('div');
	layer.className = 'field-actions';
	layer.innerHTML = `
		<div class="field-risk" hidden><span role="status"></span><b aria-hidden="true"></b><svg viewBox="0 0 20 20" aria-label="Escape direction"><path d="M10 1 17 18 10 14 3 18Z"/></svg></div>
		<div class="field-bearing" hidden><svg viewBox="0 0 20 20" aria-hidden="true"><path d="M10 1 17 18 10 14 3 18Z"/></svg><span></span></div>
		<div class="field-message" role="status" hidden></div>
		<div class="field-work" hidden>
			<div><span></span><output></output></div>
			<div class="field-temperature"><i></i></div>
		</div>
		<div class="field-depth" hidden></div>
		<div class="field-wheels" hidden>
			<div><strong></strong><span></span><output></output><small>km/h</small></div>
			<div class="wheel-gauge"><i></i></div>
			<div class="wheel-keys">
				<div><b>W S</b> <em></em></div><div><b>A D</b> Steer</div>
				<div><b>Space</b> Brake</div><div><b>E</b> Handbrake</div>
			</div>
		</div>
		<button class="field-use" type="button" hidden></button>
		<button class="field-dive" type="button" hidden>Hold to dive</button>`;
	document.body.append(layer);
	const seeds = seedCatalog(layer, catalogue, signal);
	const message = layer.querySelector<HTMLElement>('.field-message')!;
	const use = layer.querySelector<HTMLButtonElement>('.field-use')!;
	const work = layer.querySelector<HTMLElement>('.field-work')!;
	const process = work.querySelector('span')!;
	const reading = work.querySelector('output')!;
	const gauge = work.querySelector('i')!;
	const depth = layer.querySelector<HTMLElement>('.field-depth')!;
	const panel = layer.querySelector<HTMLElement>('.field-wheels')!;
	const rideName = panel.querySelector('strong')!;
	const pedals = panel.querySelector('em')!;
	const speed = panel.querySelector('output')!;
	const gear = panel.querySelector('span')!;
	const needle = panel.querySelector('i')!;
	const controls = panel.querySelector<HTMLElement>('.wheel-keys')!;
	const keys = controls.querySelectorAll('b');
	const keyboard = Array.from(keys, b => b.textContent);
	const controller = ['RT LT', 'Left stick', 'X', 'B'];
	let padHints = false;
	const handbrake = panel.querySelector<HTMLElement>('.wheel-keys > :last-child')!;
	const dive = layer.querySelector<HTMLButtonElement>('.field-dive')!;
	const bearing = layer.querySelector<HTMLElement>('.field-bearing')!;
	const arrow = bearing.querySelector('svg')!;
	const destination = bearing.querySelector('span')!;
	const risk = layer.querySelector<HTMLElement>('.field-risk')!;
	const warning = risk.querySelector('span')!;
	const range = risk.querySelector('b')!;
	const retreat = risk.querySelector('svg')!;
	const request = params.get('find');
	let target: Place | undefined = places.find(p => p === request);
	let markedHome: { origin: XY; at: XY } | undefined;
	let origin: XY | undefined;
	let turn = target !== undefined;
	let info: ExpeditionInfo | undefined;
	let previous = '';
	let refreshed = 0;
	let lastSample = 0;
	let until = 0;
	let current = '';
	let f = false;
	let tap = false;
	let pull = false;
	let dash = false;
	let x = false;
	let hold = false;
	function reset() { f = tap = pull = dash = x = hold = false; }
	function announce(text: string) {
		message.textContent = text;
		message.hidden = false;
		until = performance.now() + 2200;
	}
	function next() {
		markedHome = undefined;
		const options = places.filter(p => info?.[p]);
		if (!options.length) return announce('No landmarks in this room');
		const i = target === undefined ? -1 : options.indexOf(target);
		target = options[i + 1];
		turn = target !== undefined;
		if (target === undefined) announce('Bearing cleared');
	}
	window.addEventListener('keydown', e => {
		if (paused?.() || !habitatShortcut(e)) return;
		if (e.code === 'KeyF') {
			f = tap = true;
			pull = e.shiftKey;
		}
		if (e.code === 'KeyX' && !e.shiftKey) x = true;
		if (e.code === 'KeyL') next();
		if (e.code === 'KeyI' && !document.querySelector('.pit-rooms.chart-open')) seeds.open();
	}, { signal });
	window.addEventListener('keyup', e => {
		if (e.code === 'KeyF') f = false;
		if (e.code === 'KeyX') x = false;
	}, { signal });
	window.addEventListener('blur', reset, { signal });
	use.addEventListener('click', e => {
		if (info?.mode === 4) dash = true;
		else { tap = true; pull = e.shiftKey; }
		use.blur();
	});
	dive.addEventListener('pointerdown', e => {
		hold = true;
		dive.setPointerCapture(e.pointerId);
	});
	for (const event of ['pointerup', 'pointercancel', 'lostpointercapture']) {
		dive.addEventListener(event, () => { hold = false; });
	}
	signal.addEventListener('abort', () => layer.remove(), { once: true });

	return {
		announce,
		browseSeeds() { if (!paused?.()) seeds.open(); },
		browsing: seeds.browsing,
		invalidate() {
			previous = '';
			info = undefined;
			seeds.update(undefined, current, true);
			reset();
		},
		markHome() {
			if (!origin || !info?.design || !info.home) return;
			// Preserve the chosen building through room handoffs even if
			// a different house is nearer on the other side of a door.
			markedHome = { origin, at: info.home };
			target = 'home';
			turn = true;
			announce('House marked · L to change landmark');
		},
		sample() {
			const blocked = paused?.() || seeds.browsing();
			const sowing = seeds.take();
			if (blocked || sowing) reset();
			const result = { pull, interact: f || tap, dive: x || hold, dash, sowing: blocked ? 0 : sowing };
			tap = dash = false;
			if (!f) pull = false;
			return result;
		},
		read() { return info; },
		refresh(view: Scene, rendered: readonly RenderedEntity[], me: Player | undefined, now: number, usingPad: boolean) {
			if (me === undefined) {
				if (!panel.hidden) panel.hidden = true;
				seeds.update(undefined, '', true);
				return;
			}
			const id = me.rx + '.' + me.ry;
			if (id !== current) {
				if (current && !markedHome && target !== 'wildfire') target = undefined;
				origin = [me.rx, me.ry];
				current = id;
				seeds.update(undefined, id, true);
				info = undefined;
				previous = '';
				lastSample = 0;
			}
			if (now - lastSample >= 100 || !info) {
				lastSample = now;
				const frames = [];
				const patches = new Map<string, string[]>();
				for (const row of rendered) {
					if (row.stale || !isFirePatch(row)) continue;
					const rows = patches.get(row.zoneId) ?? [];
					rows.push(firePatchFields(row).data);
					patches.set(row.zoneId, rows);
				}
				for (const row of rendered) {
					if (!isPit(row) || row.stale) continue;
					const at = parseRoom(row.zoneId);
					if (!at) continue;
					const { epoch, strike, cracksLo, cracksHi, crops, plantings, workshop, woodland, airborne, fireline, street } = pitFields(row);
					frames.push({ rx: at[0], ry: at[1], epoch, strike, cracksLo, cracksHi, crops, plantings, workshop, woodland, airborne, fireline, street: [...(street ?? [])], firePatches: patches.get(row.zoneId) });
				}
				const packet = JSON.stringify(frames);
				if (packet !== previous || now - refreshed > 1250) {
					view.observeLife(packet);
					refreshed = now;
					previous = packet;
				}
				const hadFire = info?.wildfire;
				info = JSON.parse(view.worldInfo()) as ExpeditionInfo;
				seeds.update(info.bed, id, me.dead || !!paused?.() || !info.epoch);
				if (!info.epoch) return;
				if (markedHome && !info.design) {
					markedHome = undefined;
					target = undefined;
				}
				if (now >= until && !message.hidden) message.hidden = true;
				if (hadFire && !info.wildfire && target === 'wildfire') {
					target = undefined;
					turn = false;
					if (message.hidden && !me.dead) announce('No nearby fire in sight');
				}
				const ride = view.streetRide();
				const enclosed = ride === 'Car' || ride === 'Truck' || ride === 'Taxi';
				const skates = ride === 'Inline skates';
				const driving = !!me.drive && !!ride && !me.dead;
				const seats = enclosed ? view.streetPose()[18] : 0;
				const seat = driving ? (me.travel ?? 0) >>> 6 : 0;
				const inMotion = driving && !!me.dash;
				const passenger = seat !== 0;
				const capacity = ride === 'Truck' ? 3 : 15;
				const metres = Math.hypot(me.vx ?? 0, me.vy ?? 0);
				panel.toggleAttribute('hidden', !driving);
				if (driving) {
					if (padHints !== usingPad) {
						padHints = usingPad;
						keys.forEach((b, i) => { b.textContent = (usingPad ? controller : keyboard)[i]; });
					}
					const angle = (((me.drive ?? 0) >>> 8) & 16383) * Math.PI / 8192;
					const forward = Math.cos(angle) * (me.vx ?? 0) + Math.sin(angle) * (me.vy ?? 0);
					const push = skates || ride === 'Skateboard';
					pedals.textContent = push ? 'Push / reverse' : ride === 'Bicycle' ? 'Pedal / reverse' : 'Drive / reverse';
					gear.hidden = !enclosed;
					rideName.textContent = passenger ? (seat > 1 ? 'Rear seat' : 'Passenger') : ride;
					controls.hidden = passenger;
					speed.textContent = String(Math.round(metres * 3.6)).padStart(2, '0');
					gear.textContent = forward < -0.15 ? 'R' : forward > 0.15 ? 'D' : 'P';
					panel.classList.toggle('braking', !!((me.drive ?? 0) & (1 << 29)));
					needle.style.transform = 'scaleX(' + Math.min(1, metres / 16).toFixed(3) + ')';
					handbrake.hidden = !enclosed;
				}
				let action = info.action ?? '';
				if (driving) {
					if (inMotion) action = ((me.dash ?? 0) & 64) ? 'Pulled out' : ((me.dash ?? 0) & 128) ? 'Getting out' : 'Getting in';
					else if (metres > 0.65) action = '';
					else action = enclosed ? 'F  Get out' : skates ? 'F  Remove skates' : 'F  Get off';
				} else if (seats) {
					const chord = usingPad ? 'LT + Y' : 'Shift + F';
					const choice = !(seats & 1) ? 'F  Drive' : seats === capacity ? 'Full' : ride === 'Taxi' ? 'F  Take taxi' : 'F  Ride along';
					action = choice + ' · ' + chord + '  Pull out';
				} else if (ride) {
					action = skates ? 'F  Put on inline skates' : (enclosed ? 'F  Drive ' : 'F  Ride ') + ride.toLowerCase();
				}
				work.toggleAttribute('hidden', !info.smithing || !info.stage || me.dead);
				if (!work.hidden) {
					const cooling = info.stage === 2 || info.stage === 5;
					const steel = info.stage <= 2;
					process.textContent = ['Ready', 'Crucible', 'Cast billet', 'Anvil', 'Weld', 'Launch pad'][info.stage];
					const liquid = Math.round(info.metal * 100);
					reading.textContent = steel ? liquid + '% molten' : Math.round(info.heat * 100) + '% heat';
					work.classList.toggle('cooling', cooling);
					gauge.style.transform = 'scaleX(' + info.heat.toFixed(3) + ')';
				}
				use.toggleAttribute('hidden', !action || me.dead || info.mode === 2);
				action = action.replace('X  Dive    F  Board skiff', 'F  Board skiff');
				use.toggleAttribute('disabled', !action.startsWith('F ') && info.mode !== 4);
				if (ride && usingPad) action = action.replace(/^F /, 'Y ');
				if (target !== 'tree' && info.orchard && action.includes('figs')) action += ' · ' + info.orchard;
				if (use.textContent !== action) use.textContent = action;
				dive.toggleAttribute('hidden', info.depth <= PIT_WORLD.diveDepthMm / 1000 || me.dead || info.mode === 3 || info.mode === 4);
				const diveText = info.mode === 2 ? 'Release X to surface' : 'X  Hold to dive';
				if (dive.textContent !== diveText) dive.textContent = diveText;
				depth.toggleAttribute('hidden', info.depth < 0.15 || me.dead);
				const label = ['Wading', 'Swimming', 'Diving', 'Skiff', 'Ice'][info.mode] ?? 'Water';
				const depthText = label + '  ·  ' + info.depth.toFixed(2) + ' m deep';
				if (depth.textContent !== depthText) depth.textContent = depthText;
				// The weather and motion controls may hide or relocate the
				// visible funnel. Only the live front can damage the player.
				const radius = info.dangerRadius;
				const distance = Math.hypot(...info.vortex);
				risk.toggleAttribute('hidden', me.dead || !(distance < radius + 24));
				if (!risk.hidden) {
					const inside = distance < radius;
					const danger = inside ? 'Inside tornado' : 'Live tornado nearby';
					risk.classList.toggle('inside', inside);
					if (warning.textContent !== danger) warning.textContent = danger;
					range.textContent = Math.round(distance) + ' m · Move away';
				}
			}
			if (!risk.hidden && info) {
				const [vx, vy] = info.vortex;
				const angle = Math.atan2(-vx, -vy) - Math.atan2(view.forwardX(), view.forwardY());
				retreat.style.transform = 'rotate(' + angle + 'rad)';
			}
			const point = markedHome ? [
				(markedHome.origin[0] - me.rx) * PIT_WORLD.roomSize + markedHome.at[0],
				(markedHome.origin[1] - me.ry) * PIT_WORLD.roomSize + markedHome.at[1]
			] : target && info?.[target];
			bearing.toggleAttribute('hidden', !point || me.dead || !risk.hidden);
			bearing.classList.toggle('fire-bearing', target === 'wildfire');
			if (point && target) {
				const dx = point[0] - me.x;
				const dy = point[1] - me.y;
				const distance = Math.hypot(dx, dy);
				if (turn && distance > 0.2) {
					// Look past the shoulder so the player's cape cannot hide the
					// workpiece when the foundry is already within reach.
					const working = target === 'smithy' && distance <= 2.8;
					const azimuth = Math.atan2(-dy, -dx) + (working ? 0.76 : 0);
					if (target === 'storm') view.setCamera(azimuth, 1.45, 17.5);
					// Frame the roof as well as the wall when an authored
					// tower is almost on top of the character.
					else if (target === 'home' && info.design) view.setCamera(azimuth, 1.405, Math.max(8.8, Math.min(20, 23 - distance * 0.82)));
					else if (target === 'home') view.setCamera(azimuth, 1.31, distance < 10 ? 8.7 : 11.8);
					else if (target === 'fall') view.setCamera(azimuth, 1.26, distance < 12 ? 6.8 : 10.2);
					else if (target === 'deep') view.setCamera(azimuth, 0.96, 6.4);
					else view.setCamera(azimuth, working ? 1.08 : 1.20, working ? 6 : Math.min(12, 6.4 + distance * 0.30));
					turn = false;
				}
				const angle = Math.atan2(dx, dy) - Math.atan2(view.forwardX(), view.forwardY());
				arrow.style.transform = 'rotate(' + angle + 'rad)';
				const name = markedHome ? 'Your design' : landmark(target, info);
				destination.textContent = name + '  ·  ' + Math.round(distance) + ' m';
			}
		}
	};
}
