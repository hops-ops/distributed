/** Renderer-independent Mob Pit HUD panels, world map, and durable fact notifications. */
import type { RenderedEntity } from '@hops-ops/distributed/game';
import {
	CONTENT_PACKS,
	GATE_ROOM,
	PIT_WORLD,
	WEATHER,
	isMob,
	isPlayer,
	isPit,
	mobFields,
	playerFields,
	pitFields,
	type CityLot,
	type CitySolid,
	type Platform,
	type Ramp
} from '#mobpit';
import { drawFloor, drawStreet, floorAt, parkedRides, rideNear, type ParkedRide } from './map-city.ts';
import { cityStanding } from './pieces.ts';
import { host } from './host.ts';
import { surveyableRoom } from './map-topography.ts';
import { mapView } from './map-view.ts';
import type { DevApi } from '../shared/dev-api.ts';
import type { Hud } from '../shared/hud.ts';
import {
	createBoardWatcher,
	DEFAULT_ZONE,
	parseRoom,
	ROOM_SIZE,
	roomZone,
	TIERS,
	type BoardSnapshot,
	type MobPitApi,
	type MobPitClient,
	type RoomInfo,
	type RoomStatus,
	type TiersAround
} from './client.ts';

const HALF = PIT_WORLD.half;
const PLAYER_HP = 100;
export const BIOME_COLOR = ['#8a8f99', '#c9a86a', '#3f7d4e', '#7fbf6a'];

export function div(className: string, parent: HTMLElement): HTMLDivElement {
	const d = document.createElement('div');
	d.className = className;
	parent.append(d);
	return d;
}

export function createMobPitPanels(options: {
	pit: MobPitClient;
	api: DevApi;
	pitApi: MobPitApi;
	hud: Hud;
	pinContent: boolean;
	params: URLSearchParams;
	debug: () => boolean;
	compact?: () => boolean;
	heading?: (name: string, x: number, y: number) => void;
	popup: (key: string, zone: string, x: number, y: number, text: string, className: string, ttlMs: number) => void;
}) {
	const { pit, api, pitApi, hud, pinContent, params, debug, popup } = options;
	const { client } = pit;
	// ---- side panels: XP bar, durable facts graph, mini leaderboard ----
	const xpPanel = div('pit-xp', document.body);
	// First person: your health in the HUD (your own head and its bar are hidden).
	const hpRow = div('pit-hp', xpPanel);
	const hpLabel = div('pit-hp-label', hpRow);
	const hpFillBar = div('pit-hp-fill', div('pit-hp-bar', hpRow));
	hpRow.style.display = 'none';
	const xpLabel = div('pit-xp-label', xpPanel);
	const xpBar = div('pit-xp-bar', xpPanel);
	const xpFill = div('pit-xp-fill', xpBar);
	const factsPanel = div('pit-facts', document.body);
	factsPanel.innerHTML = `<h2>Durable facts</h2>
		<div class="pit-big"><span data-k="pending">0</span><small> pending</small> <span data-k="saved">0</span><small> saved ✓</small></div>
		<canvas width="260" height="90"></canvas>
		<div class="pit-legend"><span class="c-pending">■ pending facts</span> <span class="c-tick">■ tick interval (ms)</span></div>
		<div class="pit-note" data-k="note">Kills settle in your Crawler cell next to the room on celld; the tick never waits for them.</div>
		<h2>Leaderboard <a href="/leaderboard/" target="_blank">open ↗</a></h2>
		<ol data-k="board"></ol>`;
	const graph = factsPanel.querySelector('canvas') as HTMLCanvasElement;
	const field = (k: string) => factsPanel.querySelector(`[data-k="${k}"]`) as HTMLElement;
	const pendingLabel = field('pending');
	const savedLabel = field('saved');
	const setText = (node: HTMLElement, value: string) => {
		if (node.textContent !== value) node.textContent = value;
	};
	const deathBanner = div('pit-death', document.body);
	// Top centre, one column: the borough's world event (scheduled by its cell;
	// a banner while it runs), then the toasts under it.
	const topStack = div('pit-top', document.body);
	const eventBanner = div('pit-event', topStack);
	eventBanner.style.display = 'none';
	const eventName = document.createTextNode('');
	const eventDetail = document.createElement('span');
	eventBanner.append(eventName, eventDetail);
	const EVENT_TEXT: Record<string, string> = {
		invasion: 'Mobs pursue from afar and respawn immediately',
		frenzy: 'Mobs move 40% faster',
		blessing: 'You heal five times faster'
	};
	deathBanner.style.display = 'none';
	// ---- live content: freeze overlay, old-client banner, admin panel ----
	const freezeOverlay = div('pit-freeze', document.body);
	freezeOverlay.style.display = 'none';
	const staleBanner = div('pit-stale', document.body);
	staleBanner.style.display = 'none';
	client.on('resume', (zone, message) => {
		if (zone !== client.authority?.zoneId || (message.version === '' && message.notes === '')) return;
		const pack = CONTENT_PACKS.find((p) => p.version === message.version);
		toast(`World updated to ${pack?.name ?? message.version}${message.notes === '' ? '' : ` — ${message.notes}`}`, true);
	});
	const adminParam = host ? null : params.get('admin');
	const adminSecret = (() => {
		try {
			if (adminParam !== null) localStorage.setItem('game-demos.mobpit.admin', adminParam);
			return adminParam ?? localStorage.getItem('game-demos.mobpit.admin') ?? undefined;
		} catch {
			return adminParam ?? undefined;
		}
	})();
	if (!host && adminSecret !== undefined && adminSecret !== '') {
		const panel = div('pit-admin', document.body);
		panel.innerHTML = `<h2>World admin <small>(dev, admin secret)</small></h2>
			<input data-k="notes" placeholder="change notes (default: the pack's)" />
			<label><input type="checkbox" data-k="hard" /> hard (reload old clients now)</label>
			<div data-k="packs"></div><div class="pit-note" data-k="result"></div>`;
		const q = (k: string) => panel.querySelector(`[data-k="${k}"]`) as HTMLInputElement;
		for (const pack of CONTENT_PACKS) {
			const button = document.createElement('button');
			button.textContent = `Roll out ${pack.name}`;
			button.addEventListener('click', () => {
				q('result').textContent = 'rolling out…';
				pitApi
					.rollout(adminSecret, { version: pack.version, notes: q('notes').value.trim() || undefined, hard: q('hard').checked })
					.then(() => (q('result').textContent = `rolling out ${pack.name}: every room freezes, then resumes on it`))
					.catch((error: unknown) => (q('result').textContent = String(error)));
			});
			q('packs').append(button);
		}
	}

	// ---- rooms: minimap from the zone status read model, toasts, debug ----
	const roomsPanel = div('pit-rooms', document.body);
	roomsPanel.innerHTML = `<h2>Rooms <small data-k="here"></small> <small class="chart-hint">M · map</small></h2>
		<canvas width="256" height="256" title="Scroll to zoom"></canvas>
		<div class="pit-legend"><span class="c-active">⌞ active</span> <span class="c-dormant">⌞ dormant</span> <span class="c-hibernated">⌞ asleep</span> <span class="c-water">≈ water</span> <span class="c-watched">┄ watched</span> <span class="c-watched">⌞ kept awake</span> <span class="c-me">▲ you</span> <span class="c-other">● players</span> <span class="c-mob">● mobs</span></div>
		<div class="pit-debug" data-k="debug"></div>`;
	const roomsMap = roomsPanel.querySelector('canvas') as HTMLCanvasElement;
	const parking = new Map<string, ParkedRide[]>();
	const chart = mapView(roomsPanel, pit.pures, (lots, x, y, lx, ly, radius) => {
		const zone = roomZone(x, y);
		return rideNear(parking.get(zone), lx, ly, radius)?.name
			?? floorAt(lots, damage.get(zone), lx, ly, 0)?.lot.name
			?? (Math.min(Math.abs(lx), Math.abs(ly)) < 3.06 ? 'Street' : 'Pavement');
	});
	const roomsField = (k: string) => roomsPanel.querySelector(`[data-k="${k}"]`) as HTMLElement;
	const toasts = div('pit-toasts', topStack);
	const rooms = new Map<string, RoomStatus>();
	let roomRevision = 0;
	let roomInfo: RoomInfo | undefined;
	/** Recent room info samples (one activation), for the dropped-tick rate. */
	const tickSamples: { at: number; activation: string; dropped: number }[] = [];
	/** Window of the overlay's dropped-tick count. */
	const DROP_WINDOW_MS = 30_000;
	const STATUS_COLOR: Record<string, string> = { active: '#4caf50', dormant: '#f2c94c', hibernated: '#6c7aa0' };

	function toast(text: string, important = false): void {
		const t = div(important ? 'pit-toast important' : 'pit-toast', toasts);
		t.textContent = text;
		setTimeout(() => t.remove(), 5000);
	}

	async function pollRooms(): Promise<void> {
		for (;;) {
			try {
				const { rooms: rows } = await pitApi.rooms();
				for (const row of rows) {
					const before = rooms.get(row.zone);
					if (!before || before.status !== row.status || before.players !== row.players || before.node !== row.node) roomRevision++;
					if (before !== undefined && before.status !== row.status) {
						if (row.status === 'active' && row.restored && row.activations > before.activations) {
							toast(`${row.zone} woke up from hibernation — its mobs are back`);
						} else if (row.status === 'hibernated') {
							toast(`${row.zone} went to sleep (snapshot in celld storage)`);
						}
					}
					rooms.set(row.zone, row);
				}
			} catch {
				// The services restarting: keep the last view.
			}
			await new Promise((r) => setTimeout(r, 500));
		}
	}
	if (!host) void pollRooms();

	async function pollRoomInfo(): Promise<void> {
		for (;;) {
			const here = pit.room();
			if (debug() && here !== undefined) {
				roomInfo = await pitApi.roomInfo(here).catch(() => roomInfo);
				if (roomInfo !== undefined && roomInfo.zone === here) {
					const now = performance.now();
					const last = tickSamples.at(-1);
					if (last !== undefined && last.activation !== `${roomInfo.zone}/${roomInfo.activation}`) tickSamples.length = 0;
					tickSamples.push({ at: now, activation: `${roomInfo.zone}/${roomInfo.activation}`, dropped: roomInfo.droppedTicks });
					while (tickSamples.length > 1 && now - tickSamples[0]!.at > DROP_WINDOW_MS) tickSamples.shift();
				}
			}
			await new Promise((r) => setTimeout(r, 1000));
		}
	}
	void pollRoomInfo();

	let tiers: TiersAround | undefined;
	async function pollTiers(): Promise<void> {
		for (;;) {
			const here = pit.room();
			if (here !== undefined) {
				const next = await pitApi.tiers(here).catch(() => tiers);
				if (tiers !== next) roomRevision++;
				tiers = next;
			}
			await new Promise((r) => setTimeout(r, 2000));
		}
	}
	if (!host) void pollTiers();

	/** A dot on the minimap, in world metres (room (x, y) is centred on (x, y) × ROOM_SIZE). */
	type MiniDot = { wx: number; wy: number; z: number; kind: 'me' | 'player' | 'mob'; tier: number; face: number; dead: boolean };
	const miniDots: MiniDot[] = [];
	let miniMe: MiniDot | undefined;
	const damage = new Map<string, Uint8Array>();
	const parked = new Map<string, Uint8Array>();
	// Perspective and map markers are live. Only invalidate the stationary
	// background when the wall damage or parked vehicles actually change.
	function changed(before: Uint8Array | undefined, now: Uint8Array) {
		return before === undefined || (before !== now &&
			(before.length !== now.length || before.some((byte, i) => byte !== now[i])));
	}
	type Box = { x0: number; y0: number; x1: number; y1: number };
	type MiniLayout = {
		biome: number;
		obstacles: { x: number; y: number; r: number }[];
		ramps: readonly Ramp[];
		holes: readonly Box[];
		platforms: readonly Platform[];
		city: readonly CitySolid[];
		lots: readonly CityLot[];
		open: number;
	};
	const roomLayouts = new Map<string, MiniLayout>();
	function roomLayout(seed: number, x: number, y: number): MiniLayout | undefined {
		if (!pit.pures.loaded() || !surveyableRoom(x, y)) return undefined;
		const key = `${seed}:${x}:${y}`;
		let layout = roomLayouts.get(key);
		if (layout === undefined) {
			const room = pit.pures.pitRoom({ seed, x, y });
			layout = {
				biome: room.biome,
				obstacles: room.obstacles.map(({ x, y, r }) => ({ x, y, r })),
				ramps: room.ramps,
				holes: room.holes,
				platforms: room.platforms,
				city: room.city,
				lots: room.city.length ? pit.pures.cityDirectory({ seed, x, y }).lots : [],
				open: room.open
			};
			if (roomLayouts.size > 400) roomLayouts.clear();
			roomLayouts.set(key, layout);
		}
		return layout;
	}
	const mod = (n: number, m: number) => ((n % m) + m) % m;

	const backdrop = document.createElement('canvas');
	let previousX: number | undefined, previousY: number | undefined;
	let painted = '';
	backdrop.addEventListener('contextrestored', () => { painted = ''; });

	/**
	 * The minimap: a top-down map that follows you every frame. Rooms show their
	 * biome floor, walls with doorway gaps and obstacles; the room's state (zone
	 * status read model) is shown in the corners; you, other players and mobs are
	 * dots at their live positions (your room and the watched rooms next door).
	 * A watched neighbour has dashed cyan corners; one you keep awake
	 * (proximity wake) solid ones.
	 */
	function drawRooms(): void {
		const ctx = roomsMap.getContext('2d');
		const here = parseRoom(pit.room() ?? DEFAULT_ZONE);
		if (ctx === null || here === undefined) return;
		const width = chart.width, height = width;
		const density = roomsMap.width / width;
		ctx.setTransform(density, 0, 0, density, 0, 0);
		const seed = pit.hello()?.seed ?? PIT_WORLD.defaultSeed;
		const ox = here[0] * ROOM_SIZE, oy = here[1] * ROOM_SIZE;
		const wx = miniMe?.wx ?? ox, wy = miniMe?.wy ?? oy;
		const elevation = miniMe?.z ?? 0;
		const local = roomLayout(seed, here[0], here[1]);
		const broken = damage.get(roomZone(here[0], here[1]));
		const floor = !chart.expanded && local?.lots.length
			? floorAt(local.lots, broken, wx - ox, wy - oy, elevation) : undefined;
		const b = floor?.lot.bounds;
		// Fit the whole floor inside the round compass. Keep the player's
		// outdoor zoom and the large map independent from the plan.
		const miniSpanM = b ? Math.max(b.x1 - b.x0, b.y1 - b.y0) * 1.56 : chart.span;
		const s = width / miniSpanM;
		const cx = b ? ox + (b.x0 + b.x1) / 2 : wx;
		const cy = b ? oy + (b.y0 + b.y1) / 2 : wy;
		const toMap = (wx: number, wy: number): [number, number] => [width / 2 + (wx - cx) * s, height / 2 - (wy - cy) * s];
		ctx.fillStyle = floor ? '#0c2329' : '#0b0d12';
		ctx.fillRect(0, 0, width, height);
		chart.tiles.prepare(seed, wx, wy, chart.span);
		chart.floor(floor && `${floor.lot.name} · ${floor.label}`);
		options.heading?.(floor?.lot.name ?? chart.tiles.nameAt(seed, here[0], here[1]), here[0], here[1]);
		chart.refreshSurvey(seed);
		if (floor && local) {
			drawFloor(ctx, floor, local.city, broken, s, (x, y) => toMap(ox + x, oy + y));
			drawMarkers(ctx, toMap, width, elevation, floor.label);
			chart.read(ctx, seed, wx, wy, width, roomLayout);
			return;
		}
		// While travelling draw directly at the exact fractional centre. Once
		// stationary, reuse the room layer under live dots, sites and readings.
		const stationary = cx === previousX && cy === previousY;
		previousX = cx;
		previousY = cy;
		const layer = stationary ? backdrop.getContext('2d') : null;
		if (layer) {
			let key = [seed, here[0], here[1], width, density, miniSpanM, elevation, roomRevision,
				chart.tiles.rasterVersion, pit.pures.loaded(), debug()].join(':');
			for (const zone of pit.near()) key += '+near:' + zone;
			for (const [zone, state] of pit.neighbours()) if (state === 'watching') key += '+watch:' + zone;
			if (key !== painted) {
				if (backdrop.width !== roomsMap.width) backdrop.width = roomsMap.width;
				if (backdrop.height !== roomsMap.height) backdrop.height = roomsMap.height;
				layer.setTransform(density, 0, 0, density, 0, 0);
				drawTerrain(layer, here, seed, cx, cy, toMap);
				painted = key;
			}
			ctx.drawImage(backdrop, 0, 0, width, height);
		} else {
			painted = '';
			drawTerrain(ctx, here, seed, cx, cy, toMap);
		}
		// Your interest ring.
		const viewRadius = pit.hello()?.viewRadius;
		if (miniMe !== undefined && viewRadius !== undefined) {
			ctx.strokeStyle = '#ffffff22';
			ctx.lineWidth = 1;
			ctx.beginPath();
			ctx.arc(width / 2, height / 2, viewRadius * s, 0, Math.PI * 2);
			ctx.stroke();
		}
		chart.drawSites(ctx, toMap, width);
		drawMarkers(ctx, toMap, width);
		ctx.save();
		ctx.textAlign = 'center';
		ctx.font = 'bold 13px system-ui, sans-serif';
		ctx.strokeStyle = '#14262c';
		ctx.lineWidth = 3;
		ctx.fillStyle = '#fff0c6';
		ctx.strokeText('N', width / 2, 17);
		ctx.fillText('N', width / 2, 17);
		const metres = Math.max(10, Math.round(miniSpanM / 6 / 10) * 10);
		const barX = width / 2 - metres * s / 2;
		const barY = height - 18;
		ctx.strokeText(`${metres} m`, width / 2, barY - 5);
		ctx.fillText(`${metres} m`, width / 2, barY - 5);
		const bar = () => {
			ctx.beginPath();
			ctx.moveTo(barX, barY - 2);
			ctx.lineTo(barX, barY);
			ctx.lineTo(barX + metres * s, barY);
			ctx.lineTo(barX + metres * s, barY - 2);
			ctx.stroke();
		};
		bar();
		ctx.strokeStyle = '#fff0c6';
		ctx.lineWidth = 1.25;
		bar();
		ctx.restore();
		chart.read(ctx, seed, cx, cy, width, roomLayout);
	}

	type ToMap = (wx: number, wy: number) => [number, number];
	function drawTerrain(ctx: CanvasRenderingContext2D, here: [number, number], seed: number, cx: number, cy: number, toMap: ToMap): void {
		const width = chart.width, height = width;
		const miniSpanM = chart.span;
		const elevation = miniMe?.z ?? 0;
		const s = width / miniSpanM;
		ctx.fillStyle = '#0b0d12';
		ctx.fillRect(0, 0, width, height);
		let surveyed = 0;
		let visible = 0;
		const reach = Math.ceil(miniSpanM / ROOM_SIZE / 2) + 1;
		const rx0 = Math.round(cx / ROOM_SIZE);
		const ry0 = Math.round(cy / ROOM_SIZE);
		const door = PIT_WORLD.doorHalf;
		// Node names only say something when the rooms run on more than one node.
		const manyNodes = new Set([...rooms.values()].map((r) => r.node).filter((n) => n !== '')).size > 1;
		ctx.font = '10px monospace';
		for (let ry = ry0 - reach; ry <= ry0 + reach; ry++) {
			for (let rx = rx0 - reach; rx <= rx0 + reach; rx++) {
				if (!surveyableRoom(rx, ry)) continue;
				const [x0, y0] = toMap(rx * ROOM_SIZE - HALF, ry * ROOM_SIZE + HALF);
				const size = HALF * 2 * s;
				if (x0 + size <= 0 || x0 >= width || y0 + size <= 0 || y0 >= height) continue;
				const zone = roomZone(rx, ry);
				const row = rooms.get(zone);
				const layout = roomLayout(seed, rx, ry);
				const tile = chart.tiles.get(seed, rx, ry);
				visible += 1;
				if (layout?.city.length && s > 0.6) {
					ctx.fillStyle = '#163035';
					ctx.fillRect(x0, y0, size, size);
					surveyed += 1;
				} else if (tile) {
					// Snap the abutting raster rectangles to shared display pixels.
					// Their world-coordinate shores align without a drawn seam.
					const x = Math.round(x0), y = Math.round(y0);
					ctx.drawImage(tile, x, y, Math.round(x0 + size) - x, Math.round(y0 + size) - y);
					surveyed += 1;
				} else {
					ctx.fillStyle = `${BIOME_COLOR[layout?.biome ?? 0] ?? '#333'}${row === undefined ? '33' : '66'}`;
					ctx.fillRect(x0, y0, size, size);
				}
				// Obstacles.
				if (layout !== undefined && s > 0.6) {
					if (layout.city.length || parking.has(zone)) drawStreet(ctx, ...toMap(rx * ROOM_SIZE, ry * ROOM_SIZE), s, HALF, parking.get(zone), layout.city.length > 0);
					ctx.fillStyle = '#0b0d12aa';
					for (const o of layout.obstacles) {
						const [ox, oy] = toMap(rx * ROOM_SIZE + o.x, ry * ROOM_SIZE + o.y);
						ctx.beginPath();
						ctx.arc(ox, oy, Math.max(1, o.r * s), 0, Math.PI * 2);
						ctx.fill();
					}
				}
				// Ramps: their footprint, red when too steep to walk.
				if (layout !== undefined && s > 0.6) {
					for (const r of layout.ramps) {
						const [ax, ay] = toMap(rx * ROOM_SIZE + r.x0, ry * ROOM_SIZE + r.y1);
						ctx.fillStyle = r.degrees <= 45 ? '#c9c2b088' : '#d0703f99';
						ctx.fillRect(ax, ay, (r.x1 - r.x0) * s, (r.y1 - r.y0) * s);
					}
					// Holes black, then platforms and stepping stones over them.
					const box = (b: Box, fill: string) => {
						const [ax, ay] = toMap(rx * ROOM_SIZE + b.x0, ry * ROOM_SIZE + b.y1);
						ctx.fillStyle = fill;
						ctx.fillRect(ax, ay, (b.x1 - b.x0) * s, (b.y1 - b.y0) * s);
					};
					const slice = zone === pit.room() ? elevation + 0.52 : 0.52;
					const broken = damage.get(zone);
					for (const c of layout.city) {
						if (c.base <= slice && c.top > slice && cityStanding(broken, c.member)) box(c, '#f7d698');
					}
					for (const h of layout.holes) box(h, '#000000ee');
					for (const p of layout.platforms) box(p, p.height > 0 ? '#b8a88caa' : '#8c7f6acc');
				}
				// Walls with a doorway gap in the middle of each.
				ctx.strokeStyle = '#d2c6a2bf';
				ctx.lineWidth = 1;
				const wall = (ax: number, ay: number, bx: number, by: number) => {
					ctx.beginPath();
					ctx.moveTo(...toMap(rx * ROOM_SIZE + ax, ry * ROOM_SIZE + ay));
					ctx.lineTo(...toMap(rx * ROOM_SIZE + bx, ry * ROOM_SIZE + by));
					ctx.stroke();
				};
				// Open sides (no wall) are left out.
				const open = layout?.open ?? 0;
				for (const sign of [-1, 1]) {
					if ((open & (sign > 0 ? 4 : 8)) === 0) {
						wall(-HALF, sign * HALF, -door, sign * HALF);
						wall(door, sign * HALF, HALF, sign * HALF);
					}
					if ((open & (sign > 0 ? 1 : 2)) === 0) {
						wall(sign * HALF, -HALF, sign * HALF, -door);
						wall(sign * HALF, door, sign * HALF, HALF);
					}
				}
				// Keep status and proximity marks clear of the middle of each
				// side, where the traversable doorway and watercourse cross.
				const statusMark = (color: string, inset: number, line: number, dashed = false) => {
					ctx.strokeStyle = color;
					ctx.lineWidth = line;
					if (dashed) ctx.setLineDash([3, 3]);
					const length = Math.min(size * 0.13, 8);
					ctx.beginPath();
					for (const sx of [-1, 1]) for (const sy of [-1, 1]) {
						const x = x0 + (sx < 0 ? inset : size - inset);
						const y = y0 + (sy < 0 ? inset : size - inset);
						ctx.moveTo(x - sx * length, y);
						ctx.lineTo(x, y);
						ctx.lineTo(x, y - sy * length);
					}
					ctx.stroke();
					if (dashed) ctx.setLineDash([]);
				};
				const status = row === undefined ? undefined : STATUS_COLOR[row.status];
				if (status !== undefined) statusMark(status, 3, 1.5);
				const watched = pit.neighbours().get(zone);
				if (pit.near().has(zone)) statusMark('#4dd0e1', 6, 1.5);
				else if (watched === 'watching' && !(rx === here[0] && ry === here[1])) statusMark('#4dd0e1', 6, 1, true);
				if (size > 36) {
					ctx.fillStyle = '#e6e9ef';
					if (row !== undefined && row.players > 0) ctx.fillText(`${row.players}p`, x0 + 6, y0 + 14);
					if (debug() && manyNodes && row !== undefined && row.node !== '')
						ctx.fillText(row.node.replace(/^(celld-|node-)/, ''), x0 + 6, y0 + size - 6);
				}
				// Boss rooms: a red mark (grey while the boss is down) and the hood's tier.
				const hood = tiers?.hoods.find((h) => h.bossRoom[0] === rx && h.bossRoom[1] === ry);
				if (hood !== undefined) {
					const [bx, by] = toMap(rx * ROOM_SIZE, ry * ROOM_SIZE);
					ctx.fillStyle = hood.bossDown ? '#777' : '#ff2d55';
					ctx.beginPath();
					ctx.arc(bx, by, Math.max(4, 3 * s), 0, Math.PI * 2);
					ctx.fill();
					ctx.fillStyle = '#fff';
					ctx.fillText(`T${hood.tier}`, bx + 7, by - 5);
				}
			}
		}
		if (debug()) {
			// Hood (3 × 3 rooms) and borough (9 × 9) borders: the left / bottom wall of
			// every room whose index is a multiple of 3 (9).
			for (let r = rx0 - reach; r <= rx0 + reach; r++) {
				if (mod(r, 3) !== 0) continue;
				const borough = mod(r, 9) === 0;
				const [x] = toMap(r * ROOM_SIZE - HALF, 0);
				ctx.strokeStyle = borough ? '#ffd166' : '#8a6dd1';
				ctx.lineWidth = borough ? 2.5 : 1.25;
				ctx.beginPath();
				ctx.moveTo(x, 0);
				ctx.lineTo(x, height);
				ctx.stroke();
			}
			for (let r = ry0 - reach; r <= ry0 + reach; r++) {
				if (mod(r, 3) !== 0) continue;
				const borough = mod(r, 9) === 0;
				const [, y] = toMap(0, r * ROOM_SIZE - HALF);
				ctx.strokeStyle = borough ? '#ffd166' : '#8a6dd1';
				ctx.lineWidth = borough ? 2.5 : 1.25;
				ctx.beginPath();
				ctx.moveTo(0, y);
				ctx.lineTo(width, y);
				ctx.stroke();
			}
		}
		const progress = `${surveyed}/${visible}`;
		if (roomsMap.dataset.surveyed !== progress) roomsMap.dataset.surveyed = progress;
	}

	function drawMarkers(ctx: CanvasRenderingContext2D, toMap: (wx: number, wy: number) => [number, number],
		width: number, elevation?: number, label?: string) {
		// Mobs, other players, then you on top.
		for (const d of miniDots) {
			if (elevation !== undefined && Math.abs(d.z - elevation) > 1.9) continue;
			const [x, y] = toMap(d.wx, d.wy);
			if (x < -4 || y < -4 || x > width + 4 || y > width + 4) continue;
			ctx.fillStyle = d.kind === 'mob' ? (d.tier >= 4 ? '#ff2d55' : '#ff8a65') : d.dead ? '#666' : '#64b5f6';
			ctx.beginPath();
			ctx.arc(x, y, d.kind === 'mob' ? (d.tier >= 4 ? 3.5 : 2) : 3, 0, Math.PI * 2);
			ctx.fill();
		}
		if (miniMe !== undefined) {
			const [x, y] = toMap(miniMe.wx, miniMe.wy);
			const f = miniMe.face;
			const tip = (a: number, r: number): [number, number] => [x + Math.cos(f + a) * r, y - Math.sin(f + a) * r];
			ctx.fillStyle = miniMe.dead ? '#888' : '#ffffff';
			ctx.strokeStyle = '#0b0d12';
			ctx.lineWidth = 1.5;
			ctx.beginPath();
			ctx.moveTo(...tip(0, 8));
			ctx.lineTo(...tip(2.5, 5));
			ctx.lineTo(...tip(-2.5, 5));
			ctx.closePath();
			ctx.stroke();
			ctx.fill();
		}
		ctx.save();
		ctx.textAlign = 'center';
		ctx.font = 'bold 13px system-ui, sans-serif';
		ctx.strokeStyle = '#14262c';
		ctx.lineWidth = 3;
		ctx.fillStyle = '#fff0c6';
		ctx.strokeText('N', width / 2, 17);
		ctx.fillText('N', width / 2, 17);
		if (label) {
			ctx.font = 'bold 19px system-ui, sans-serif';
			ctx.fillText(label, width / 2, width - 17);
		}
		ctx.restore();
	}

	function renderDebug(): void {
		const el = roomsField('debug');
		roomsField('here').textContent = pit.room() ?? '';
		if (!debug()) {
			el.textContent = '';
			return;
		}
		const info = roomInfo;
		if (info === undefined || info.zone !== pit.room()) {
			el.textContent = 'room object: …';
			return;
		}
		const node = info.node === '' ? 'unknown (celld does not tell code its node; set CELLD_ZONE_NODES)' : info.node;
		el.innerHTML =
			`<b>celld object</b> ${info.zone}<br>node ${node}<br>isolate ${info.isolate} · activation ${info.activation}` +
			`<br>wakes ${info.wakes} · ${info.restored ? 'restored from snapshot' : 'fresh'} · ${info.players} players` +
			`<br>tick ${info.hz} Hz · late p50 ${info.lateMs.p50.toFixed(1)} / p99 ${info.lateMs.p99.toFixed(1)} ms` +
			// Some worker clocks stay fixed for a synchronous turn.
			(info.workMs?.p99 > 0 ? `<br>tick work p50 ${info.workMs.p50.toFixed(1)} / p99 ${info.workMs.p99.toFixed(1)} ms` : '') +
			`<br>${tickHealth(info)}`;
	}

	/**
	 * Dropped ticks over the last ~30 s: a room on a degraded celld state shows
	 * a rising count (and a late p99 in the hundreds of ms) before play feels
	 * it. Red past 1 % of the window's ticks.
	 */
	function tickHealth(info: RoomInfo): string {
		const first = tickSamples[0];
		const last = tickSamples.at(-1);
		if (first === undefined || last === undefined || last.at - first.at < 2000) {
			return `dropped ticks ${info.droppedTicks} (measuring…)`;
		}
		const span = last.at - first.at;
		const recent = last.dropped - first.dropped;
		const bad = recent > (info.hz * span) / 1000 / 100 || info.lateMs.p99 > 50;
		const color = bad ? '#ff6b6b' : '#7bd88f';
		return `<span style="color:${color}">dropped ticks ${recent} in ${Math.round(span / 1000)} s</span> · ${info.droppedTicks} this activation`;
	}

	pit.on('kill', (kill, zoneId) => {
		// Entity ids are per room: a kill next door is never yours.
		const mine = zoneId === pit.room() && kill.killer === pit.hello()?.entity;
		const tier = TIERS[kill.tier]?.name ?? 'Mob';
		if (mine) popup(kill.key, zoneId, kill.x, kill.y, `${tier} slain · saving…`, 'pending', 60_000);
		else popup(kill.key, zoneId, kill.x, kill.y, `${kill.killerName} slew a ${tier}`, 'other', 2000);
	});
	let savedCount = 0;
	pit.on('saved', (saved, zoneId) => {
		if (saved.ok) {
			savedCount += 1;
			const waited = saved.waitedMs >= 200 ? ` (${(saved.waitedMs / 1000).toFixed(1)} s)` : '';
			popup(saved.key, zoneId, saved.x, saved.y, `+${saved.xp} XP saved ✓${waited}`, 'saved', 2500);
		} else {
			popup(saved.key, zoneId, saved.x, saved.y, `save failed: ${saved.error ?? '?'}`, 'failed', 4000);
		}
	});
	pit.on('bossDown', (b, zoneId) => {
		if (zoneId === pit.room()) toast(`${b.by} felled the boss! The hood is now tier ${b.hoodTier} — its rooms get tougher`, true);
	});
	let lastWeather: number | undefined;
	let lastEvent = '';
	pit.on('world', (w, zoneId) => {
		if (zoneId !== pit.room()) return;
		if (w.event !== lastEvent && w.event !== '') toast(`World event in borough ${w.boroughX},${w.boroughY}: ${w.event}`);
		lastEvent = w.event;
		if (lastWeather !== undefined && w.weather > lastWeather) toast(`The sky over the borough lifts: ${WEATHER[w.weather]}`);
		lastWeather = w.weather;
	});
	pit.on('died', (d) => {
		deathBanner.textContent = 'You died — respawning…';
		deathBanner.style.display = '';
		setTimeout(() => (deathBanner.style.display = 'none'), d.respawnMs);
	});
	pit.on('hello', (hello) => {
		if (hello.restored)
			toast(`You entered ${roomZone(hello.roomX, hello.roomY)}: restored from hibernation (${hello.roomKills} kills here so far)`);
	});
	const boards = createBoardWatcher(host ? undefined : pitApi, 1000);
	boards.on((board) => renderBoard(board));

	function renderBoard(board: BoardSnapshot): void {
		const me = host?.principal ?? api.last?.principal;
		const list = field('board');
		list.replaceChildren(
			...board.kills.slice(0, 5).map((row) => {
				const li = document.createElement('li');
				li.textContent = `${row.name} — ${row.score} kills`;
				if (row.member === me) li.className = 'me';
				return li;
			})
		);
	}

	// ---- durable-facts graph ----
	type Sample = { pending: number; tick: number };
	const samples: Sample[] = [];
	let lastSampleAt = 0;

	function drawGraph(): void {
		const ctx = graph.getContext('2d');
		if (ctx === null) return;
		const { width, height } = graph;
		ctx.clearRect(0, 0, width, height);
		ctx.strokeStyle = '#2a3240';
		ctx.beginPath();
		ctx.moveTo(0, height - 0.5);
		ctx.lineTo(width, height - 0.5);
		ctx.stroke();
		const maxPending = Math.max(4, ...samples.map((s) => s.pending));
		const series = (pick: (s: Sample) => number, max: number, color: string) => {
			ctx.strokeStyle = color;
			ctx.lineWidth = 2;
			ctx.beginPath();
			samples.forEach((s, i) => {
				const x = (i / 119) * width;
				const y = height - 2 - (Math.min(pick(s), max) / max) * (height - 6);
				if (i === 0) ctx.moveTo(x, y);
				else ctx.lineTo(x, y);
			});
			ctx.stroke();
		};
		series((s) => s.tick, 100, '#6cc4ff');
		series((s) => s.pending, maxPending, '#f2a65a');
		ctx.fillStyle = '#8793a6';
		ctx.font = '10px monospace';
		ctx.fillText(`pending max ${maxPending}`, 4, 10);
		ctx.fillText('tick 0–100 ms', width - 80, 10);
	}

	function update(now: number, rendered: readonly RenderedEntity[], me: { hp: number; dead: boolean } | undefined, first: boolean): void {
		const hello = pit.hello();
		const authority = client.authority;
		const here = pit.room();
		const stats = rendered.find((e) => isPit(e) && e.zoneId === here);
		const fields = stats === undefined ? undefined : pitFields(stats);
		const pending = fields?.pending ?? 0;
		const tickMs = fields?.tickMs ?? 0;
		miniDots.length = 0;
		const unseen = new Set(damage.keys());
		for (const entity of rendered) {
			if (entity.stale) continue;
			const room = parseRoom(entity.zoneId);
			if (room === undefined) continue;
			const wx = room[0] * ROOM_SIZE;
			const wy = room[1] * ROOM_SIZE;
			if (isPit(entity)) {
				const roomState = pitFields(entity);
				const zone = entity.zoneId;
				unseen.delete(zone);
				if (changed(damage.get(zone), roomState.cityDamage)) {
					damage.set(zone, roomState.cityDamage);
					roomRevision++;
				}
				if (changed(parked.get(zone), roomState.parking)) {
					parked.set(zone, roomState.parking);
					if (roomState.parking.length) parking.set(zone, parkedRides(roomState.parking));
					else parking.delete(zone);
					roomRevision++;
				}
			} else if (isMob(entity)) {
				const m = mobFields(entity);
				miniDots.push({ wx: wx + m.x, wy: wy + m.y, z: m.z, kind: 'mob', tier: m.tier || 1, face: m.face, dead: false });
			} else if (isPlayer(entity)) {
				const p = playerFields(entity);
				const mine =
					entity.predicted ||
					(authority !== undefined && hello !== undefined && entity.zoneId === authority.zoneId && entity.id === hello.entity);
				const face = p.drive ? ((p.drive >>> 8) & 16383) * Math.PI / 8192 : p.face;
				const dot: MiniDot = { wx: wx + p.x, wy: wy + p.y, z: p.z, kind: mine ? 'me' : 'player', tier: 0, face, dead: p.dead };
				if (mine) miniMe = dot;
				else miniDots.push(dot);
			}
		}
		for (const zone of unseen) {
			damage.delete(zone);
			parked.delete(zone);
			parking.delete(zone);
			roomRevision++;
		}
		const compact = options.compact?.() ?? false;
		hpRow.style.display = (first || compact) && me !== undefined ? '' : 'none';
		if (me !== undefined) {
			const share = me.dead ? 0 : Math.max(0, Math.min(1, me.hp / PLAYER_HP));
			setText(hpLabel, me.dead ? 'HP — dead' : `HP ${me.hp} / ${PLAYER_HP}`);
			hpFillBar.style.width = `${share * 100}%`;
			const hpClass = `pit-hp-fill${share < 0.3 ? ' low' : share < 0.6 ? ' mid' : ''}`;
			if (hpFillBar.className !== hpClass) hpFillBar.className = hpClass;
		}
		const w = pit.world();
		hud.row(
			'Hood',
			w === undefined ? '—' : `${w.hoodX},${w.hoodY} · tier ${w.hoodTier} · boss ${w.bossDown ? `down (${w.lastBy})` : 'standing'}`
		);
		hud.row(
			'Borough',
			w === undefined ? '—' : `${w.boroughX},${w.boroughY} · ${WEATHER[w.weather]} · ${w.boroughBossesDown}/9 bosses down`
		);
		hud.row('City', w === undefined || w.banner === '' ? '—' : w.banner);
		const left = w === undefined || w.event === '' ? 0 : Math.max(0, Math.round((w.eventUntilMs - Date.now()) / 1000));
		hud.row('World event', w === undefined || w.event === '' ? 'none (the borough schedules the next)' : `${w.event} · ${left} s left`);
		eventBanner.style.display = w !== undefined && w.event !== '' ? '' : 'none';
		if (w !== undefined && w.event !== '') {
			const label = w.event.toUpperCase() + ' · ' + left + 's';
			if (eventName.data !== label) {
				eventName.data = label;
				eventDetail.textContent = EVENT_TEXT[w.event] ? ' · ' + EVENT_TEXT[w.event] : '';
			}
		}
		const c = pit.content();
		hud.row(
			'Content',
			`${c.pack.name}${pinContent ? ' (old client: no live patch)' : ''} · world ${CONTENT_PACKS.find((p) => p.version === c.worldVersion)?.name ?? c.worldVersion}${c.reloads.length > 0 ? ` · ${c.reloads.length} reload(s)` : ''}`
		);
		freezeOverlay.style.display = c.frozen === undefined ? 'none' : '';
		if (c.frozen !== undefined) {
			const target = CONTENT_PACKS.find((p) => p.version === c.frozen!.version)?.name ?? c.frozen.version;
			freezeOverlay.innerHTML = `<b>SYSTEM: an administrator has paused the world to update it to ${target}.</b><br/>${c.frozen.notes}`;
		}
		staleBanner.style.display = c.stale ? '' : 'none';
		if (c.stale) {
			const world = CONTENT_PACKS.find((p) => p.version === c.worldVersion)?.name ?? c.worldVersion;
			staleBanner.textContent = `Your client runs ${c.pack.name}; the world runs ${world}. Only the entrance (${GATE_ROOM}) lets you through — it updates you.${c.staleNotice === undefined ? '' : ' (that doorway is closed to you)'}`;
		}
		const profile = pit.profile();
		if (profile !== undefined) {
			const span = Math.max(1, profile.nextLevelXp - profile.levelXp);
			xpFill.style.width = `${Math.min(100, ((profile.xp - profile.levelXp) / span) * 100).toFixed(1)}%`;
			setText(xpLabel, compact
				? `Level ${profile.level}  ·  ${profile.xp} / ${profile.nextLevelXp} XP  ·  ${profile.kills} kills`
				: `Level ${profile.level} · ${profile.xp} XP · ${profile.kills} kills · next level at ${profile.nextLevelXp} XP (${profile.source === 'cell' ? 'loaded from cell' : 'saved'})`
			);
		} else {
			setText(xpLabel, 'Loading your Crawler cell…');
		}
		setText(pendingLabel, String(pending));
		setText(savedLabel, String(savedCount));
		drawRooms();
		if (now - lastSampleAt > 250) {
			renderDebug();
			lastSampleAt = now;
			samples.push({ pending, tick: tickMs });
			if (samples.length > 120) samples.shift();
			drawGraph();
		}
	}

	return { update, toast, boards, rooms, xpPanel, top: topStack, setSurvey: chart.setSurvey };
}
