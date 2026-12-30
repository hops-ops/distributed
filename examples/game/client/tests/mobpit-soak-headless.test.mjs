/**
 * Headless Mob Pit soak (opt-in: `MOBPIT_SOAK=1`): rooms keep their pace on
 * an aged celld state.
 *
 * A dev state that lived a few days (hundreds of cells, ~90k stored
 * objects) cost rooms 166 dropped ticks per 30 s against 0 on a fresh one,
 * and its restarts took minutes. This ages a state quickly — `ROOMS` rooms
 * woken once, then `CHURN` rooms snapshotting every `AGE_PERSIST_MS` —
 * restarts celld on it (SIGKILL, as the demo stops it) with the worker's
 * real settings and plays: each room must take its player within
 * `MAX_JOIN_MS` (logged: the restart cost) and drop at most
 * `MAX_DROPPED` of its ticks with a late p99 under `MAX_LATE_P99_MS`. It
 * logs each join attempt through socket open, first message and prediction,
 * plus the longest silence on the player's socket and store growth
 * during play (objects per room-hour). Finally
 * one player walks through consecutive rooms in that same store. Each
 * crossing reports admission, first delta, replay count and outcome.
 *
 * The default exercises ~19k objects and ~600 cells. Around 300 rooms + 16 ×
 * 300 s of churn (~70k objects, ~1,400 cells) a restarted `celld dev`
 * recovers rooms at ~18 a minute and refuses players for minutes: that is
 * the size to stay under (see the dev state notes in examples/game/README.md).
 *
 * Env: MOBPIT_SOAK_ROOMS (default 150), MOBPIT_SOAK_AGE_S (default 120),
 * MOBPIT_SOAK_CHURN (default 4), MOBPIT_SOAK_PLAY_S (default 60),
 * MOBPIT_SOAK_BOTS (played rooms, default 4), MOBPIT_SOAK_PERSIST_MS
 * (snapshot interval while played; default the worker's),
 * MOBPIT_SOAK_CROSSINGS (default 3, minimum 2, turn back after every 3),
 * MOBPIT_SOAK_KEEP=1 (keep the
 * aged state), MOBPIT_SOAK_FLEET=N (a local N-node fleet on RustFS instead
 * of `celld dev`; needs docker and the aws CLI).
 */
import assert from 'node:assert/strict';
import { readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import test from 'node:test';

import { createMobPitClient, MobPitApi, ROOM_SIZE, roomUrl, roomZone } from '../src/mobpit/client.ts';
import { DevApi } from '../src/shared/dev-api.ts';
import { memoryStorage, sleep, until } from './helpers/demo-server.mjs';
import { storeObjects } from './helpers/celld.mjs';
import { startPit, startPitFleet, walkThroughDoor, walkTo } from './helpers/mobpit.mjs';

const SOAK = process.env.MOBPIT_SOAK === '1';
const env = (key, fallback) => Number(process.env[key] ?? fallback);
const ROOMS = env('MOBPIT_SOAK_ROOMS', 150);
const AGE_S = env('MOBPIT_SOAK_AGE_S', 120);
const CHURN = env('MOBPIT_SOAK_CHURN', 4);
const PLAY_S = env('MOBPIT_SOAK_PLAY_S', 60);
const BOTS = env('MOBPIT_SOAK_BOTS', 4);
const CROSSINGS = env('MOBPIT_SOAK_CROSSINGS', 3);
const FLEET = env('MOBPIT_SOAK_FLEET', 0);
// The default seed puts three consecutive colonnades here, each with
// a clear east-west lane through the middle and no floor trenches.
const ROUTE = [23, 24, 25, 26].map((x) => roomZone(x, -6));
/** Snapshot interval while aging: many durable writes, fast. */
const AGE_PERSIST_MS = '50';
/** Share of a room's ticks it may drop while played. */
const MAX_DROPPED = 0.01;
const MAX_LATE_P99_MS = 50;
/**
 * How long a room may take to take a player after the restart. A crashed
 * `celld dev` recovers every cell before rooms answer (~80 s at ~730
 * cells on a loaded laptop), so this only catches the pathological.
 */
const MAX_JOIN_MS = 180_000;

/** GZH-AC-004.1. Keep sending 30 Hz input through each transfer, including
 * the interval when the view is predicted and the next room is asleep. */
async function sustainedCrossings(pit) {
	const { client } = pit;
	const metrics = [];
	const off = client.on('handoffMetrics', (m) => {
		metrics.push(m);
		// Log failures immediately, even if the walk times out or the
		// client recovers and eventually reaches the destination.
		console.log('aged handoff', JSON.stringify(m));
	});
	try {
		const { seed, roomX: x, roomY: y } = pit.hello();
		await walkTo(pit, pit.pures.pitRoom({ seed, x, y }).obstacles, [12, 0]);
		let at = 0;
		let dx = 1;
		for (let i = 0; i < CROSSINGS; i++) {
			if (at === ROUTE.length - 1) dx = -1;
			if (at === 0) dx = 1;
			const from = ROUTE[at], to = ROUTE[at + dx];
			const leg = `crossing ${i + 1}: ${from} → ${to}`;
			const { room, trace } = await walkThroughDoor(pit, [dx, 0], 30_000, 0);
			assert.equal(room, to, leg);
			assert.equal(metrics.length, i + 1, `${leg}: expected one attempt, got ${JSON.stringify(metrics.slice(i))}`);
			const m = metrics[i];
			assert.deepEqual([m.from, m.to, m.stage, m.outcome], [from, to, 'target', 'complete'], leg);
			assert.ok(Number.isFinite(m.welcomeMs) && m.welcomeMs >= 0, `${leg}: invalid welcome timing`);
			assert.ok(Number.isFinite(m.durationMs) && m.durationMs >= m.welcomeMs, `${leg}: invalid first delta timing`);
			assert.ok(Number.isSafeInteger(m.replayedInputs) && m.replayedInputs >= 0, `${leg}: invalid replay count`);

			// The rendered bridge can cross even if the server refused the
			// transfer. Check the destination's own replicated pose as well.
			const fields = client.authority.replica.get(pit.hello().entity)?.fields;
			assert.ok(trace.length >= 2, `${leg}: no travel samples`);
			assert.ok(fields && !fields.dead && !trace.some((s) => s.dead), `${leg}: no live player`);
			const depth = ROOM_SIZE / 2 + dx * fields.x;
			assert.ok(depth > 0 && depth < ROOM_SIZE / 2, `${leg}: server placed player ${depth} m inside the destination`);
			const metres = dx * (trace.at(-1).x - trace[0].x);
			assert.ok(metres > 1, `${leg}: only ${metres} m of forward motion`);
			console.log(`${leg}: advanced ${metres.toFixed(2)} m, server ${depth.toFixed(2)} m inside`);
			at += dx;
		}
	} finally {
		off();
	}
}

// A server can meet its tick budget while clients wait for delivery. Record
// silence across all player attempts, including the edges of the play window.
// Never reset the clock on reconnect. Neighbour traffic cannot fill a gap.
function watchDelivery(player, start) {
	let previous = start;
	let longest = 0;
	let offset = 0;
	let messages = 0;
	function sample(now) {
		if (now - previous > longest) {
			longest = now - previous;
			offset = previous - start;
		}
		previous = now;
	}
	function onMessage() {
		sample(performance.now());
		messages++;
	}
	const initial = player.attempts;
	player.onMessage = onMessage;
	return end => {
		player.onMessage = undefined;
		sample(end);
		return { messages, longest, offset, open: player.socket?.readyState === WebSocket.OPEN, reconnects: player.attempts - initial };
	};
}

test('rooms keep their pace on a long-lived celld state', { skip: !SOAK && 'set MOBPIT_SOAK=1', timeout: 1_800_000 }, async () => {
	assert.ok(Number.isSafeInteger(CROSSINGS) && CROSSINGS >= 2, 'MOBPIT_SOAK_CROSSINGS must be at least 2');
	const server = FLEET > 0
		? await startPitFleet('mobpit', { ZONE_PERSIST_MS: AGE_PERSIST_MS }, FLEET)
		: await startPit('mobpit', { ZONE_PERSIST_MS: AGE_PERSIST_MS });
	assert.ok(server !== null, 'MOBPIT_SOAK_FLEET needs docker, the aws CLI and CELLD_BIN');
	const clients = new Set();
	const info = (zone) => new MobPitApi(server.httpUrl, server.roomsUrl).roomInfo(zone);

	function leave(pit) {
		pit.close();
		clients.delete(pit);
	}

	async function enter(zone, name, wake = true, socket = undefined) {
		const api = new DevApi({ base: server.httpUrl, name: () => name, storage: memoryStorage() });
		const pit = createMobPitClient({ api, roomsBase: server.roomsUrl, wake, socket });
		clients.add(pit);
		try {
			await pit.client.connect(zone);
			await pit.ready;
			await until(() => pit.me()?.predicted === true, 20_000, `${name} in ${zone}`);
		} catch (error) {
			leave(pit);
			throw error;
		}
		return pit;
	}

	/** `enter`, retried (a room failing while celld recovers) up to `MAX_JOIN_MS`. */
	async function joinRetrying(zone, name, wake = true) {
		const t0 = Date.now();
		for (let attempts = 1; ; attempts += 1) {
			// Use one client clock. The worker can record a Welcome long before
			// the connection delivers it. The SDK can retry before prediction.
			const started = performance.now();
			const elapsed = () => Math.round(performance.now() - started);
			const timing = { zone, attempt: attempts };
			const player = { attempts: 0 };
			const target = new URL(roomUrl(zone, server.roomsUrl)).href;
			function socket(url) {
				const ws = new WebSocket(url);
				if (ws.url === target) {
					player.socket = ws;
					timing.sockets = ++player.attempts;
					timing.createdMs ??= elapsed();
					ws.addEventListener('open', () => { timing.openMs ??= elapsed(); }, { once: true });
					ws.addEventListener('message', () => {
						timing.firstMessageMs ??= elapsed();
						if (player.socket === ws) player.onMessage?.();
					});
				}
				return ws;
			}
			try {
				const pit = await enter(zone, name, wake, socket);
				timing.predictedMs = elapsed();
				console.log('admission', JSON.stringify(timing));
				return { pit, ms: Date.now() - t0, attempts, player };
			} catch (error) {
				console.log('failed admission', JSON.stringify({ ...timing, failedMs: elapsed() }));
				if (Date.now() - t0 > MAX_JOIN_MS) throw error;
				await sleep(1000);
			}
		}
	}

	/** Wander (a slow circle, 30 Hz command frames) until `until` (ms epoch). */
	async function wander(pit, untilMs, phase = 0) {
		for (let i = 0; Date.now() < untilMs; i += 1) {
			const a = phase + i / 45;
			pit.client.sendInput({ mx: Math.round(Math.cos(a) * 90), my: Math.round(Math.sin(a) * 90), buttons: 0 });
			await sleep(1000 / 30);
		}
	}

	try {
		// Age: wake many rooms once (cells, activity objects, snapshots) …
		const started = Date.now();
		const zones = Array.from({ length: ROOMS }, (_, i) => ROUTE[i] ?? `pit.${(i % 20) - 10}.${Math.floor(i / 20) - 8}`);
		for (let i = 0; i < zones.length; i += BOTS * 2) {
			await Promise.all(
				zones.slice(i, i + BOTS * 2).map(async (zone, k) => {
					const pit = await enter(zone, `Ager${k}`);
					await wander(pit, Date.now() + 1500, k);
					leave(pit);
				})
			);
		}
		// … then keep a few rooms busy, snapshotting every AGE_PERSIST_MS.
		const busy = await Promise.all(Array.from({ length: CHURN }, (_, k) => enter(`pit.${20 + (k % 4)}.${20 + Math.floor(k / 4)}`, `Churn${k}`)));
		await Promise.all(busy.map((pit, k) => wander(pit, Date.now() + AGE_S * 1000, k)));
		for (const pit of busy) leave(pit);
		const objects = FLEET > 0 ? '?' : storeObjects(server.celld.project);
		const cells = FLEET > 0 ? '?' : readdirSync(join(server.celld.project, '.celld/dev/runtime')).length;
		console.log(`aged in ${Math.round((Date.now() - started) / 1000)} s: ${ROOMS} rooms woken, ${cells} cells, ${objects} stored objects`);

		// The aged state with the worker's own settings: celld restarted on
		// it (dev), or the worker deployed again (fleet; rooms pick it up as
		// they wake).
		const persist = process.env.MOBPIT_SOAK_PERSIST_MS;
		if (FLEET > 0) {
			server.redeploy(persist === undefined ? {} : { ZONE_PERSIST_MS: persist });
		} else {
			setVar(server.celld.project, 'ZONE_PERSIST_MS', persist);
			await server.restartCelld();
		}
		await sleep(30_000);

		// Play: one bot per room; measure each room's ticks over the window.
		const playZones = Array.from({ length: BOTS }, (_, k) => `pit.${-7 + k * 3}.0`);
		const joined = await Promise.all(playZones.map((zone, k) => joinRetrying(zone, `Soak${k}`)));
		for (const [k, j] of joined.entries()) console.log(`${playZones[k]}: joined after ${j.ms} ms (${j.attempts} attempts)`);
		for (const [k, j] of joined.entries()) assert.ok(j.ms <= MAX_JOIN_MS, `${playZones[k]} took ${j.ms} ms to take a player`);
		const players = joined.map((j) => j.pit);
		await sleep(3000);
		const before = await Promise.all(playZones.map(info));
		const storedBefore = FLEET > 0 ? undefined : storeObjects(server.celld.project);
		const start = performance.now();
		const delivery = joined.map(j => watchDelivery(j.player, start));
		const t0 = Date.now();
		await Promise.all(players.map((pit, k) => wander(pit, t0 + PLAY_S * 1000, k)));
		const end = performance.now();
		const received = delivery.map(finish => finish(end));
		const after = await Promise.all(playZones.map(info));
		const seconds = (Date.now() - t0) / 1000;
		if (typeof storedBefore === 'number') {
			const grown = storeObjects(server.celld.project) - storedBefore;
			console.log(`store grew by ${grown} objects in ${seconds.toFixed(0)} s of ${BOTS} rooms played (${((grown / BOTS / seconds) * 3600).toFixed(0)} per room-hour)`);
		}
		const rows = playZones.map((zone, k) => {
			const dropped = after[k].droppedTicks - before[k].droppedTicks;
			const ticks = after[k].hz * seconds;
			return {
				zone, dropped, share: dropped / ticks, delivery: received[k],
				lateP99: after[k].lateMs.p99, workP99: after[k].workMs.p99,
				same: after[k].activation === before[k].activation
			};
		});
		for (const r of rows) {
			// A timer can stay fixed for a whole synchronous worker turn.
			const work = r.workP99 > 0 ? r.workP99.toFixed(1) + ' ms' : 'below clock resolution';
			console.log(`${r.zone}: dropped ${r.dropped} (${(r.share * 100).toFixed(2)} %) · late p99 ${r.lateP99.toFixed(1)} ms · tick work p99 ${work}`);
			const { messages, longest, offset, open, reconnects } = r.delivery;
			console.log(`${r.zone}: ${messages} player socket messages · longest silence ${longest.toFixed(1)} ms at +${(offset / 1000).toFixed(2)} s · socket ${open ? 'open' : 'closed'} · ${reconnects} reconnects`);
		}
		// Keep this outside the steady-room measurement. Disable proximity
		// wake so doors lead to real cold admissions after the restart.
		for (const pit of players) leave(pit);
		const traveller = await joinRetrying(ROUTE[0], 'Traveller', false);
		await sustainedCrossings(traveller.pit);
		for (const r of rows) {
			assert.ok(r.delivery.messages > 0 && r.delivery.open, `${r.zone} lost its player`);
			assert.ok(r.same, `${r.zone} restarted while measured`);
			assert.ok(r.share <= MAX_DROPPED, `${r.zone} dropped ${r.dropped} ticks in ${seconds.toFixed(0)} s`);
			assert.ok(r.lateP99 <= MAX_LATE_P99_MS, `${r.zone} late p99 ${r.lateP99} ms`);
		}
	} finally {
		for (const c of clients) c.close();
		await server.stop();
	}
});

/** Set (or with `undefined` remove) a worker var in the project's `.dev.vars`. */
function setVar(project, key, value) {
	const path = join(project, '.dev.vars');
	const lines = readFileSync(path, 'utf8').split('\n').filter((l) => l !== '' && !l.startsWith(`${key}=`));
	if (value !== undefined) lines.push(`${key}=${value}`);
	writeFileSync(path, `${lines.join('\n')}\n`);
}
