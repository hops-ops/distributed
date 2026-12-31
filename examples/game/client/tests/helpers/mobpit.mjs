/**
 * Headless Mob Pit helpers: the rooms and cells on their own `celld dev`,
 * the services (`game-demos mobpit`) on a throwaway data dir, and a
 * scripted hunter that walks to the nearest mob, faces it and swings until
 * `done()` is true.
 */
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

import { BUTTON, CORRECTIONS, isMob, isPlayer, mobFields, PIT_RULES, PIT_WORLD, playerFields } from '../../src/generated/mobpit/index.ts';
import { mobFloor } from '../../src/mobpit/ranged-capsule.ts';
import { freePort, startCelld } from './celld.mjs';
import { sleep, startDemo } from './demo-server.mjs';
import { writeDiag } from './diag.mjs';
import { startFleet } from './fleet.mjs';

// First-person archers aim halfway up the drawn mob, including in a
// neighbouring room where the water depth can differ from the shooter's.
export function mobCentreHeight(pit, mob, zone = pit.room()) {
	const [x, y] = zone.split('.').slice(1).map(Number);
	const base = mob.z ?? mobFloor(pit.pures, { seed: pit.hello().seed, x, y }, mob.x, mob.y);
	return base + (PIT_RULES.mobHeights[mob.tier] ?? 1) / 2;
}

/** The services' admin secret in the tests (live content rollouts). */
export const ADMIN_SECRET = 'mobpit-test-admin-secret';

export function tempDataDir() {
	return mkdtempSync(join(tmpdir(), 'mobpit-js-'));
}

/** Rooms go dormant and to sleep fast (tests wait for both). */
const FAST_ROOMS = { ZONE_DORMANT_AFTER_MS: '1000', ZONE_HIBERNATE_AFTER_MS: '1500' };

/**
 * celld (rooms + cells) + `game-demos <demo>` (mobpit / leaderboard: the
 * services) on a fixed port that celld's outbox relay targets.
 * `roomsUrl` is where rooms are reached: the services' gateway, which
 * routes `/zones/{room}` to celld. `restart()` restarts only the
 * services (same port, data dir and cells); `restartCelld()` kills celld
 * and starts it again on its state (rooms, cells); `stop()` stops both
 * and removes the data dir.
 */
export async function startPit(demo = 'mobpit', vars = {}) {
	// `freePort` releases the port before the services bind it, so a test
	// file running alongside can take it first: start again on a new one.
	for (let attempt = 1; ; attempt += 1) {
		try {
			return await startPitOnce(demo, vars);
		} catch (error) {
			if (attempt >= 3 || !/exited with/.test(String(error?.message))) throw error;
			console.error(`startPit: ${error.message} (attempt ${attempt}); retrying on a new port`);
		}
	}
}

async function startPitOnce(demo, vars) {
	const port = await freePort();
	const celld = await startCelld({ relayPort: port, vars: { ...FAST_ROOMS, ...vars } });
	const dataDir = tempDataDir();
	const env = { ...celld.env, MOBPIT_DATA_DIR: dataDir, DG_DEMO_ADMIN_SECRET: ADMIN_SECRET };
	let server;
	try {
		server = await startDemo(demo, { env, port });
	} catch (error) {
		await celld.stop();
		rmSync(dataDir, { recursive: true, force: true });
		throw error;
	}
	return {
		celld,
		get roomsUrl() {
			return server.httpUrl;
		},
		get httpUrl() {
			return server.httpUrl;
		},
		async restart() {
			await server.stop();
			server = await startDemo(demo, { env, port });
		},
		restartCelld: () => celld.restart(),
		async stop() {
			await server.stop();
			await celld.stop();
			rmSync(dataDir, { recursive: true, force: true });
		}
	};
}

/**
 * `startPit` on a local celld fleet (`nodes` nodes on one RustFS bucket,
 * see `fleet.mjs`): rooms are entered through the gateway, which sends
 * them to the first node; celld places them. `redeploy(vars)` deploys the
 * worker again with `vars` over the worker's own (not over the earlier
 * ones). Null when the fleet's tools are missing (docker, aws CLI, celld).
 */
export async function startPitFleet(demo = 'mobpit', vars = {}, nodes = 3) {
	const port = await freePort();
	const fleet = await startFleet({ relayPort: port, nodes, vars: { ...FAST_ROOMS, ...vars } });
	if (fleet === null) return null;
	const dataDir = tempDataDir();
	const env = { ...fleet.env, MOBPIT_DATA_DIR: dataDir, DG_DEMO_ADMIN_SECRET: ADMIN_SECRET };
	let server;
	try {
		server = await startDemo(demo, { env, port });
	} catch (error) {
		await fleet.stop();
		rmSync(dataDir, { recursive: true, force: true });
		throw error;
	}
	return {
		fleet,
		get roomsUrl() {
			return server.httpUrl;
		},
		get httpUrl() {
			return server.httpUrl;
		},
		redeploy: (more) => fleet.redeploy({ ...FAST_ROOMS, ...more }),
		async stop() {
			await server.stop();
			await fleet.stop();
			rmSync(dataDir, { recursive: true, force: true });
		}
	};
}

/**
 * Walk to room-local `(tx, ty)` (one command frame per tick), steering
 * around the room's obstacles, and record in `seen.max` how many rooms
 * were near at most.
 */
export async function walkTo(pit, obstacles, [tx, ty], seen = { max: 0 }, timeoutMs = 20_000) {
	const deadline = Date.now() + timeoutMs;
	for (;;) {
		const me = pit.me();
		const p = me && me.zoneId === pit.room() ? playerFields(me) : undefined;
		seen.max = Math.max(seen.max, pit.near().size);
		if (p !== undefined && Math.hypot(tx - p.x, ty - p.y) < 0.4) break;
		if (Date.now() > deadline) throw new Error(`walk to ${tx},${ty} timed out at ${p?.x},${p?.y}`);
		let input = { mx: 0, my: 0, buttons: 0 };
		if (p !== undefined && !p.dead) {
			let dx = tx - p.x;
			let dy = ty - p.y;
			const len = Math.max(Math.hypot(dx, dy), 1e-3);
			dx /= len;
			dy /= len;
			// Push away from obstacles close ahead (slide around them).
			for (const o of obstacles) {
				const ox = p.x - o.x;
				const oy = p.y - o.y;
				const d = Math.hypot(ox, oy);
				const clear = d - o.r - PIT_WORLD.playerRadius;
				if (clear < 1.5 && ox * dx + oy * dy < 0) {
					const k = 0.8 / Math.max(clear, 0.15);
					// Sideways around it, on the side the target is.
					const side = Math.sign(-oy * (tx - o.x) + ox * (ty - o.y)) || 1;
					dx += ((side * -oy) / d) * k + (ox / d) * k * 0.3;
					dy += ((side * ox) / d) * k + (oy / d) * k * 0.3;
				}
			}
			const n = Math.max(Math.hypot(dx, dy), 1e-3);
			const slow = Math.min(1, len / 1.5);
			input = { mx: Math.round((dx / n) * 127 * Math.max(slow, 0.35)), my: Math.round((dy / n) * 127 * Math.max(slow, 0.35)), buttons: 0 };
		}
		pit.client.sendInput(input);
		await sleep(1000 / 30);
	}
	pit.client.sendInput({ mx: 0, my: 0, buttons: 0 });
}

/**
 * Walk to the doorway on side `[dx, dy]` and through it (one command frame
 * per tick) until the client's authority is the next room and the own
 * player is predicted there again. Returns the new room and the own world
 * position sampled every frame on the way (`{ t, room, x, y, bound }`;
 * `bound`: a room has bound the player, false on the handoff bridge). `along`
 * is how far off the side's middle to cross (an open side: anywhere).
 *
 * Arrived means the next room bound the player (the predictor is active
 * again), not only that it is drawn there: from the Handoff on, the client
 * draws its own player in the next room, predicted, before that room has
 * even welcomed it (the handoff bridge). A slow room can still refuse the
 * handoff then (and a gate reloads a stale client first), so a walk that
 * stopped on the bridge could leave the player elsewhere. Until the room
 * binds it the walk goes on, through the doorway again if it came back.
 */
export async function walkThroughDoor(pit, [dx, dy], timeoutMs = 30_000, along = 1.7) {
	const { client } = pit;
	const from = pit.room();
	const last = Date.now() + 4 * timeoutMs;
	let deadline = Date.now() + timeoutMs;
	const trace = [];
	let blocked = 0;
	let aside = 0;
	const settled = () => {
		const room = pit.room();
		const me = pit.me();
		return room !== from && client.predictor?.active === true && me?.predicted === true && me.zoneId === room;
	};
	const seen = handoffEvents(client);
	try {
		for (let after = 0; after < 10; after += settled() ? 1 : 0) {
			if (Date.now() > deadline) throw await doorTimeout(pit, from, [dx, dy], seen.events, trace);
			seen.sample();
			const me = pit.me();
			const at = pit.position();
			if (at !== undefined) trace.push({ t: Date.now(), room: me.zoneId, predicted: me.predicted, dead: playerFields(me).dead, bound: client.predictor?.active === true, ...at });
			// Killed on the way: it starts over from where the room puts it.
			const dead = at !== undefined && playerFields(me).dead;
			if (dead) deadline = Math.min(Date.now() + timeoutMs, last);
			let input = { mx: 0, my: 0, buttons: 0 };
			if (at !== undefined) {
				// Beside the pillar on the door's axis, through the gap, and on
				// into the next room (world coordinates: the rooms are one world).
				const [rx, ry] = from.split('.').slice(1).map(Number);
				const size = 2 * 20;
				const tx = rx * size + (dx !== 0 ? dx * 24 : along);
				const ty = ry * size + (dy !== 0 ? dy * 24 : along);
				let ddx = tx - at.x;
				let ddy = ty - at.y;
				const len = Math.max(Math.hypot(ddx, ddy), 1e-3);
				// A wall square in its way holds it for good: step aside then,
				// left and right in turn and further each time. (Not in the
				// doorway, where it waits for the next room.)
				const before = trace.at(-16);
				if (aside === 0 && !dead && len > 5 && before !== undefined && Math.hypot(at.x - before.x, at.y - before.y) < 0.5) {
					blocked += 1;
					aside = 15 * blocked;
				}
				if (aside > 0) {
					aside -= 1;
					const side = blocked % 2 === 0 ? 1 : -1;
					[ddx, ddy] = [-side * ddy, side * ddx];
				}
				input = { mx: Math.round((ddx / len) * 127), my: Math.round((ddy / len) * 127), buttons: 0 };
			}
			client.sendInput(input);
			await sleep(1000 / 30);
		}
		return { room: pit.room(), trace };
	} finally {
		seen.stop();
	}
}

/**
 * What the client saw of its handoffs while `stop()` is not called: the
 * SDK's handoff, membership and content events, and each change of the
 * authority or its connection state (`sample()`, once per frame).
 */
function handoffEvents(client) {
	const events = [];
	const log = (type, value) => {
		events.push({ t: Date.now(), type, ...value });
		if (events.length > 200) events.shift();
	};
	const welcome = (zone, w) => ({ zone, sessionId: w.sessionId, contentVersion: w.contentVersion, role: w.role });
	const offs = [
		client.on('handoff', ({ from, to, message }) => log('handoff', { from, to, ackSeq: message.ackSeq })),
		client.on('handoffComplete', (e) => log('handoffComplete', e)),
		client.on('handoffFailed', (e) => log('handoffFailed', e)),
		client.on('authority', (zone, w) => log('authority', welcome(zone, w))),
		client.on('welcome', (zone, w) => log('welcome', welcome(zone, w))),
		client.on('kick', (zone, m) => log('kick', { zone, code: m.code, message: m.message })),
		client.on('error', (zone, m) => log('error', { zone, code: m.code, message: m.message })),
		client.on('reloadRequired', (zone, r) => log('reloadRequired', { zone, ...r })),
		client.on('freeze', (zone) => log('freeze', { zone })),
		client.on('resume', (zone, m) => log('resume', { zone, version: m.version })),
		client.on('zoneClosed', (zone, info) => log('zoneClosed', { zone, ...info }))
	];
	let last = '';
	return {
		events,
		sample() {
			const a = client.authority;
			const now = `${a?.zoneId} ${a?.connection.state}`;
			if (now !== last) log('state', { authority: a?.zoneId, connection: a?.connection.state });
			last = now;
		},
		stop: () => offs.forEach((off) => off())
	};
}

/**
 * The error for a door walk that timed out, with the client's view of the
 * handoff and both rooms' `/info` (the cell side: awake, ticking, players,
 * content); also written to GAME_DIAG_DIR when set (diag.mjs).
 */
async function doorTimeout(pit, from, [dx, dy], events, trace) {
	const { client } = pit;
	const [rx, ry] = from.split('.').slice(1).map(Number);
	const to = `pit.${rx + dx}.${ry + dy}`;
	const conn = (c) => ({
		url: c.url,
		state: c.state,
		contentVersion: c.contentVersion,
		sessionId: c.sessionId,
		welcomed: c.welcome !== undefined,
		lastSeq: c.lastSeq,
		frozen: c.frozen
	});
	const base = client.authority?.connection.url ?? client.zones()[0]?.connection.url;
	const info = async (zone) => {
		if (base === undefined) return { error: 'no connection url' };
		const url = `${base.replace(/^ws/, 'http').replace(/\/zones\/[^/]*$/, '')}/zones/${encodeURIComponent(zone)}/info`;
		try {
			const response = await fetch(url, { signal: AbortSignal.timeout(3_000) });
			return response.ok ? await response.json() : { error: `HTTP ${response.status}` };
		} catch (error) {
			return { error: String(error) };
		}
	};
	const predictor = client.predictor;
	const pending = predictor?.pending ?? [];
	const dump = {
		door: [dx, dy],
		from,
		to,
		at: new Date().toISOString(),
		room: pit.room(),
		contentVersion: client.contentVersion,
		authority: client.authority && { zone: client.authority.zoneId, ...conn(client.authority.connection) },
		zones: client.zones().map((z) => ({ zone: z.zoneId, role: z.role, ...conn(z.connection) })),
		predictor: predictor && {
			active: predictor.active,
			entityId: predictor.entityId,
			lastAck: predictor.lastAck,
			pending: pending.length,
			pendingSeqs: pending.length === 0 ? [] : [pending[0].seq, pending[pending.length - 1].seq]
		},
		events,
		trace: trace.slice(-40),
		rooms: { [from]: await info(from), [to]: await info(to) }
	};
	const path = writeDiag(`door-${from}-${dx},${dy}`, dump);
	const text = JSON.stringify(dump);
	return new Error(
		`walk through door ${dx},${dy} timed out${path ? ` (dump: ${path})` : ''}\n${text.length > 16_000 ? `${text.slice(0, 16_000)}…` : text}`
	);
}

/** How long the SDK eases a position correction (the player's `x`/`y` policy). */
const SWITCH_EASE_MS = Math.max(CORRECTIONS.player.x.durationMs, CORRECTIONS.player.y.durationMs);

/** The interval `walkThroughDoor` asks for between samples. */
const FRAME_MS = 1000 / 30;

/**
 * Largest move (m) per 30 Hz frame between consecutive samples of a
 * `walkThroughDoor` trace. The position is the one rendered at the moment
 * of the sample and the sampler sleeps on the wall clock, so a sample taken
 * late has walked further at the same speed: a move over a longer gap
 * counts in proportion (a jump is still a jump: it is not walked in time).
 * Not steps: a death's respawn, and the switch from the handoff
 * bridge to the target's state (from each sample a room bound the player
 * again, for the correction's ease).
 *
 * The switch is a correction like any other, bounded in time, not in size.
 * The bridge goes on predicting in the target's frame what was drawn, and
 * the target replays every input the source did not apply (the Handoff's
 * `ack_seq`), but the inputs the client predicted *before* the Handoff
 * reached it were predicted in the source's frame: past its crossing line
 * the source's step holds the player at the room's bound. The slower the
 * handoff (a busy room), the more of them; the target walks them on, and
 * the drawn player eases there (snaps above `snapAbove`).
 */
export function largestStep(trace) {
	let max = 0;
	let switched;
	for (let i = 1; i < trace.length; i += 1) {
		if (trace[i].bound && !trace[i - 1].bound) switched = trace[i].t;
		// Any step that overlaps the ease (it may end a frame past it).
		if (switched !== undefined && trace[i - 1].t - switched < SWITCH_EASE_MS) continue;
		if (trace[i].dead || trace[i - 1].dead) continue;
		const frames = Math.max(1, (trace[i].t - trace[i - 1].t) / FRAME_MS);
		max = Math.max(max, Math.hypot(trace[i].x - trace[i - 1].x, trace[i].y - trace[i - 1].y) / frames);
	}
	return max;
}

/** Hunt mobs (one command frame per 30 Hz tick) until `done()` or timeout. */
export async function hunt(pit, done, timeoutMs = 45_000) {
	const { client } = pit;
	const deadline = Date.now() + timeoutMs;
	while (!done()) {
		if (Date.now() > deadline) throw new Error('hunt timed out');
		const rendered = client.render();
		const room = pit.room?.();
		const meEntity = rendered.find((e) => e.id === pit.hello()?.entity && isPlayer(e) && (room === undefined || e.zoneId === room));
		const me = meEntity && playerFields(meEntity);
		const mobs = rendered.filter((e) => isMob(e) && !e.stale && (room === undefined || e.zoneId === room)).map(mobFields);
		let input = { mx: 0, my: 0, buttons: 0 };
		if (me !== undefined && mobs.length > 0 && !me.dead) {
			const target = mobs
				.map((m) => ({ m, d: Math.hypot(m.x - me.x, m.y - me.y) }))
				.sort((a, b) => a.d - b.d)[0];
			const dx = target.m.x - me.x;
			const dy = target.m.y - me.y;
			const near = target.d < 1.9;
			const k = (near ? 40 : 127) / Math.max(target.d, 1e-3);
			input = { mx: Math.round(dx * k), my: Math.round(dy * k), buttons: near ? BUTTON.attack : 0 };
		}
		client.sendInput(input);
		await sleep(1000 / 30);
	}
}
