import assert from 'node:assert/strict';
import test from 'node:test';

import {
	GameClient,
	GameCloseCode,
	GameConnection,
	GameErrorCode,
	GameKickCode
} from '@hops-ops/distributed/game';

import { FakeNetwork, FakeScheduler, avatar, delta, flush, welcome } from './fixtures/game-harness.mjs';

const host = (conn) => new URL(conn.url).host;

test('Redirect resends the same Hello to the owning host, at most 3 times', async () => {
	const network = new FakeNetwork();
	const scheduler = new FakeScheduler();
	network.onMessage = (conn, message) => {
		if (message.type !== 'Hello') return;
		if (host(conn) === 'lobby.test') {
			conn.send({ type: 'Redirect', zoneId: 'z1', url: 'ws://h2.test/zones/z1' });
			conn.close();
		} else if (host(conn) === 'h2.test') {
			conn.send(welcome());
		}
	};
	let tickets = 0;
	const conn = new GameConnection({
		url: 'ws://lobby.test/zones/z1',
		zoneId: 'z1',
		ticket: () => `ticket-${++tickets}`,
		socket: network.factory,
		scheduler
	});
	const redirects = [];
	conn.on('redirect', (r) => redirects.push(r.url));
	await conn.connect();
	assert.deepEqual(redirects, ['ws://h2.test/zones/z1']);
	assert.equal(conn.url, 'ws://h2.test/zones/z1');
	const [first, second] = network.connections;
	assert.deepEqual(second.lastHello, first.lastHello, 'identical Hello after redirect');
	assert.equal(tickets, 1, 'ticket not re-fetched');
	conn.close();

	// A redirect loop gives up after 3 hops.
	const loop = new FakeNetwork();
	loop.onMessage = (c, m) => {
		if (m.type === 'Hello') {
			c.send({ type: 'Redirect', zoneId: 'z1', url: `ws://h${loop.connections.length}.test/zones/z1` });
			c.close();
		}
	};
	const looping = new GameConnection({
		url: 'ws://h0.test/zones/z1',
		zoneId: 'z1',
		ticket: () => 't',
		socket: loop.factory,
		scheduler
	});
	await assert.rejects(looping.connect(), (e) => e.info.reason === 'too-many-redirects');
	assert.equal(loop.connections.length, 4);
});

test('Kick(RELOAD) waits for the app to reload, then resumes with the token and new version', async () => {
	const network = new FakeNetwork();
	const scheduler = new FakeScheduler();
	let issued = 0;
	network.onMessage = (conn, m) => {
		if (m.type !== 'Hello') return;
		if (m.contentVersion !== 'c1' && m.contentVersion !== 'c2') {
			conn.send({ type: 'Error', code: GameErrorCode.VERSION_MISMATCH, message: 'content c2 required: reload' });
			conn.close(GameCloseCode.REFUSED);
			return;
		}
		issued += 1;
		conn.send(welcome({ reconnectToken: `rt-${issued}`, contentVersion: m.contentVersion }));
	};
	const reloads = [];
	const conn = new GameConnection({
		url: 'ws://game.test/zones/z1',
		zoneId: 'z1',
		ticket: () => 'fresh',
		contentVersion: 'c1',
		socket: network.factory,
		scheduler,
		reloadContent: async (request) => {
			reloads.push(request);
			return request.version ?? 'c2';
		}
	});
	const closes = [];
	conn.on('close', (i) => closes.push(i));
	await conn.connect();
	const server = network.last();
	server.send({ type: 'Freeze', reason: 'content_update', version: 'c2', notes: 'patching' });
	server.send({ type: 'Resume', reason: 'content_update', version: 'c2', notes: '' });
	server.send({ type: 'Kick', code: GameKickCode.RELOAD, message: 'content c2 required' });
	server.close();
	await scheduler.advance(10);
	assert.deepEqual(reloads, [{ version: 'c2', reason: 'kick', message: 'content c2 required' }]);
	const hello = network.last().lastHello;
	assert.equal(hello.contentVersion, 'c2');
	assert.equal(hello.reconnectToken, 'rt-1', 'player held for the grace window');
	assert.equal(hello.ticket, '');
	assert.equal(conn.state, 'open');
	assert.deepEqual(closes, [], 'RELOAD is not session-terminal');
	conn.close();
});

test('a stale fresh join gets VERSION_MISMATCH and rejoins after a manual reload', async () => {
	const network = new FakeNetwork();
	const scheduler = new FakeScheduler();
	network.onMessage = (conn, m) => {
		if (m.type !== 'Hello') return;
		if (m.contentVersion !== 'c2') {
			conn.send({ type: 'Error', code: GameErrorCode.VERSION_MISMATCH, message: 'stale content: reload' });
			conn.close(GameCloseCode.REFUSED);
			return;
		}
		conn.send(welcome({ contentVersion: 'c2' }));
	};
	const conn = new GameConnection({
		url: 'ws://game.test/zones/z1',
		zoneId: 'z1',
		ticket: () => 'join-ticket',
		initialTicket: 'join-ticket',
		contentVersion: 'c1',
		socket: network.factory,
		scheduler
	});
	const required = [];
	conn.on('reloadRequired', (r) => required.push(r.reason));
	const joined = conn.connect();
	await scheduler.advance(10);
	assert.equal(conn.state, 'reload-required');
	assert.deepEqual(required, ['version-mismatch']);
	conn.resumeAfterReload('c2');
	const w = await joined;
	assert.equal(w.contentVersion, 'c2');
	assert.equal(network.last().lastHello.ticket, 'join-ticket', 'unconsumed ticket reused');
	conn.close();
});

function handoffClient(network, scheduler) {
	return new GameClient({
		url: (zone) => `ws://game.test/zones/${zone}`,
		ticket: ({ zoneId }) => `fresh:${zoneId}`,
		socket: network.factory,
		scheduler,
		pingIntervalMs: 60_000,
		handoffRetainMs: 100,
		handoffTimeoutMs: 2000,
		prediction: {
			encodeInput: (dx, ctx) => new Uint8Array([dx & 0xff, ctx.interpolationDelayMs]),
			predict: (s, dx, dt) => ({ x: s.x + (dx * dt) / 1000 }),
			controlledEntity: () => 1
		}
	});
}

test('refused handoff returns to the source with the same Hello, then falls back to a fresh ticket', async () => {
	const network = new FakeNetwork();
	const scheduler = new FakeScheduler();
	let sourceAcceptsReturn = true;
	network.onMessage = (conn, m) => {
		if (m.type !== 'Hello') return;
		if (conn.zoneId === 'z2') {
			conn.send({ type: 'Error', code: GameErrorCode.ZONE_FULL, message: 'full' });
			conn.close(GameCloseCode.REFUSED);
		} else if (m.ticket === 'transfer:t1' && !sourceAcceptsReturn) {
			conn.send({ type: 'Error', code: GameErrorCode.UNAUTHORIZED, message: 'used' });
			conn.close(GameCloseCode.REFUSED);
		} else {
			conn.send(welcome({ zoneId: conn.zoneId }));
		}
	};
	const client = handoffClient(network, scheduler);
	const failures = [];
	client.on('handoffFailed', (f) => failures.push([f.stage, f.to]));
	await client.connect('z1');
	network.last('z1').send(delta({ creates: [avatar(1, 5)] }));

	network.last('z1').send({ type: 'Handoff', targetZone: 'z2', transferTicket: 'transfer:t1', ackSeq: 0 });
	network.last('z1').close();
	await scheduler.advance(10);
	assert.equal(network.last('z2').lastHello.ticket, 'transfer:t1');
	assert.equal(network.last('z1').lastHello.ticket, 'transfer:t1', 'same Hello back to the source');
	assert.deepEqual(failures, [['target', 'z2']]);
	assert.equal(client.authority.zoneId, 'z1');
	assert.equal(client.authority.connection.state, 'open');
	assert.ok(client.render().some((e) => e.key === 'z1:1'), 'world kept rendering');
	client.close();

	// Source refuses the return too → fresh ticket from the app.
	sourceAcceptsReturn = false;
	const net2 = new FakeNetwork();
	net2.onMessage = network.onMessage;
	const client2 = handoffClient(net2, scheduler);
	const failures2 = [];
	client2.on('handoffFailed', (f) => failures2.push(f.stage));
	await client2.connect('z1');
	net2.last('z1').send({ type: 'Handoff', targetZone: 'z2', transferTicket: 'transfer:t1', ackSeq: 0 });
	net2.last('z1').close();
	await scheduler.advance(10);
	assert.deepEqual(failures2, ['target', 'return']);
	assert.equal(net2.last('z1').lastHello.ticket, 'fresh:z1');
	assert.equal(client2.authority.connection.state, 'open');
	client2.close();
});

test('handoff holds the predicted entity until the target binds it (no source copy)', async () => {
	const network = new FakeNetwork();
	const scheduler = new FakeScheduler();
	network.onMessage = (conn, m) => {
		if (m.type === 'Hello') conn.send(welcome({ zoneId: conn.zoneId }));
	};
	const client = handoffClient(network, scheduler);
	await client.connect('z1');
	network.last('z1').send(delta({ creates: [avatar(1, 5)] }));
	const own = () => client.render().filter((e) => e.id === 1);
	assert.deepEqual(own().map((e) => [e.key, e.predicted]), [['z1:1', true]]);

	network.last('z1').send({ type: 'Handoff', targetZone: 'z2', transferTicket: 'transfer:t1', ackSeq: 0 });
	await scheduler.advance(10);
	assert.equal(client.authority.zoneId, 'z2');
	// Welcomed by z2 but no Delta yet: one frozen predicted copy, not the
	// source's interpolated (older) one.
	const held = own();
	assert.deepEqual(held.map((e) => [e.key, e.predicted, e.stale]), [['z1:1', true, false]]);
	assert.ok(Math.abs(held[0].fields.x - 5) < 1e-3, 'held at the last predicted position');

	network.last('z2').send(delta({ creates: [avatar(1, 5.5)] }));
	network.last('z1').send(delta({ serverTick: 101, updates: [] }));
	assert.deepEqual(own().map((e) => [e.key, e.predicted]), [['z2:1', true]]);
	client.close();
});

test('handoffFrame: the prediction continues through a handoff in the target frame, inputs reach the target, nothing is lost', async () => {
	const network = new FakeNetwork();
	const scheduler = new FakeScheduler();
	const inputs = { z1: [], z2: [] };
	let welcomeZ2 = false;
	network.onMessage = (conn, m) => {
		if (m.type === 'Hello' && (conn.zoneId !== 'z2' || welcomeZ2)) conn.send(welcome({ zoneId: conn.zoneId }));
		if (m.type === 'Input') inputs[conn.zoneId].push(m.seq);
	};
	// Zone-local x; z2 starts 10 m further on (its x = world x − 10).
	const client = new GameClient({
		url: (zone) => `ws://game.test/zones/${zone}`,
		ticket: ({ zoneId }) => `fresh:${zoneId}`,
		socket: network.factory,
		scheduler,
		pingIntervalMs: 60_000,
		handoffRetainMs: 100,
		handoffTimeoutMs: 2000,
		prediction: {
			encodeInput: (dx) => new Uint8Array([dx & 0xff]),
			predict: (s, dx, dt) => ({ x: s.x + (dx * dt) / 1000 }),
			controlledEntity: () => 1,
			handoffFrame: (fields, from, to) => (from === 'z1' && to === 'z2' ? { ...fields, x: fields.x - 10 } : undefined),
			smoothSteps: false
		}
	});
	const world = (e) => (e.zoneId === 'z2' ? 10 : 0) + e.fields.x;
	const own = () => client.render().filter((e) => e.id === 1);
	await client.connect('z1');
	network.last('z1').send(delta({ creates: [avatar(1, 9.5)] }));
	client.sendInput(10, 100); // +1 → 10.5 (z1 hands off before applying it: ackSeq 0)
	assert.ok(Math.abs(world(own()[0]) - 10.5) < 1e-3, `predicted: ${JSON.stringify(own())}`);

	network.last('z1').send({ type: 'Handoff', targetZone: 'z2', transferTicket: 'transfer:t1', ackSeq: 0 });
	await scheduler.advance(10);
	// Not welcomed yet: predicted on in z2's frame, the inputs kept.
	client.sendInput(10, 100);
	client.sendInput(10, 100);
	let shown = own();
	assert.deepEqual(shown.map((e) => [e.key, e.predicted]), [['z2:1', true]]);
	assert.ok(Math.abs(world(shown[0]) - 12.5) < 1e-3, `continued: ${world(shown[0])}`);
	assert.deepEqual(inputs.z2, []);

	// Welcomed: the input z1 never applied, then the kept ones, go to the
	// target (after its first try timed out into the return path, retried).
	welcomeZ2 = true;
	network.last('z2').close();
	await scheduler.advance(2000);
	assert.equal(inputs.z2.length, 3, `sent to z2: ${inputs.z2}`);
	// The target admitted the entity where z1 last had it (9.5 → z2's −0.5)
	// and has applied none of the three yet: replayed, they put it where it
	// was drawn, so there is nothing to ease back.
	network.last('z2').send(delta({ ackSeq: 0, creates: [avatar(1, -0.5)] }));
	network.last('z1').send(delta({ serverTick: 101, updates: [] }));
	shown = own();
	assert.deepEqual(shown.map((e) => [e.key, e.predicted]), [['z2:1', true]]);
	assert.ok(Math.abs(world(shown[0]) - 12.5) < 1e-3, `where it was shown: ${world(shown[0])}`);
	await scheduler.advance(1000);
	assert.ok(Math.abs(world(own()[0]) - 12.5) < 1e-3, `the target's prediction keeps every input: ${world(own()[0])}`);
	client.close();
});

test('handoffFrame: the doorway bridge starts where the entity was drawn, not at the undrawn prediction', async () => {
	const network = new FakeNetwork();
	const scheduler = new FakeScheduler();
	network.onMessage = (conn, m) => {
		// The target stays silent: the bridge is what is drawn.
		if (m.type === 'Hello' && conn.zoneId === 'z1') conn.send(welcome({ zoneId: conn.zoneId }));
	};
	const client = new GameClient({
		url: (zone) => `ws://game.test/zones/${zone}`,
		ticket: ({ zoneId }) => `fresh:${zoneId}`,
		socket: network.factory,
		scheduler,
		pingIntervalMs: 60_000,
		handoffTimeoutMs: 2000,
		prediction: {
			encodeInput: (dx) => new Uint8Array([dx & 0xff]),
			predict: (s, dx, dt) => ({ x: s.x + (dx * dt) / 1000 }),
			controlledEntity: () => 1,
			handoffFrame: (fields, from, to) => (from === 'z1' && to === 'z2' ? { ...fields, x: fields.x - 10 } : undefined)
		}
	});
	const world = (e) => (e.zoneId === 'z2' ? 10 : 0) + e.fields.x;
	const own = () => client.render().filter((e) => e.id === 1);
	await client.connect('z1');
	network.last('z1').send(delta({ creates: [avatar(1, 9)] }));
	// A stalled frame: the input pacer catches up four 100 ms steps at once
	// (+0.4 m each). They are drawn as motion from where the entity was.
	for (let i = 0; i < 4; i += 1) client.sendInput(4, 100);
	const drawn = world(own()[0]);
	assert.ok(Math.abs(drawn - 9) < 1e-3, `drawn at the start of the catch-up: ${drawn}`);

	// The doorway's Handoff lands before the next frame.
	network.last('z1').send({ type: 'Handoff', targetZone: 'z2', transferTicket: 'transfer:t1', ackSeq: 0 });
	await scheduler.advance(10);
	const bridge = own();
	assert.deepEqual(bridge.map((e) => [e.key, e.predicted]), [['z2:1', true]]);
	// Nothing new was predicted: the frame shows what the last one did, not
	// the 1.6 m of undrawn prediction.
	assert.ok(Math.abs(world(bridge[0]) - drawn) < 1e-3, `bridge jumped from ${drawn} to ${world(bridge[0])}`);
	client.close();
});

test('handoffFrame: only the inputs after the source\'s ackSeq go to the target', async () => {
	const network = new FakeNetwork();
	const scheduler = new FakeScheduler();
	const sent = [];
	network.onMessage = (conn, m) => {
		if (m.type === 'Hello') conn.send(welcome({ zoneId: conn.zoneId }));
		if (m.type === 'Input' && conn.zoneId === 'z2') sent.push(m.payload[0]);
	};
	const client = new GameClient({
		url: (zone) => `ws://game.test/zones/${zone}`,
		ticket: ({ zoneId }) => `fresh:${zoneId}`,
		socket: network.factory,
		scheduler,
		pingIntervalMs: 60_000,
		prediction: {
			encodeInput: (dx) => new Uint8Array([dx & 0xff]),
			predict: (s, dx, dt) => ({ x: s.x + (dx * dt) / 1000 }),
			controlledEntity: () => 1,
			handoffFrame: (fields) => ({ ...fields }),
			smoothSteps: false
		}
	});
	await client.connect('z1');
	network.last('z1').send(delta({ creates: [avatar(1, 0)] }));
	client.sendInput(1, 100);
	client.sendInput(2, 100);
	client.sendInput(3, 100);
	client.render(); // a drawn frame: what the handoff bridge starts from
	// z1 applied seq 1 and 2 (no Delta acked them yet), then handed off.
	network.last('z1').send({ type: 'Handoff', targetZone: 'z2', transferTicket: 'transfer:t1', ackSeq: 2 });
	await scheduler.advance(10);
	assert.deepEqual(sent, [3], 'the one input z1 never applied, once');
	client.close();
});

test('a silent handoff target times out into the return path', async () => {
	const network = new FakeNetwork();
	const scheduler = new FakeScheduler();
	network.onMessage = (conn, m) => {
		if (m.type === 'Hello' && conn.zoneId !== 'z2') conn.send(welcome({ zoneId: conn.zoneId }));
	};
	const client = handoffClient(network, scheduler);
	const failures = [];
	client.on('handoffFailed', (f) => failures.push(f.reason));
	await client.connect('z1');
	network.last('z1').send({ type: 'Handoff', targetZone: 'z2', transferTicket: 'transfer:t9', ackSeq: 0 });
	network.last('z1').close();
	await scheduler.advance(1000);
	assert.deepEqual(failures, []);
	await scheduler.advance(1500);
	assert.deepEqual(failures, ['timeout']);
	assert.equal(network.last('z2').closed, true);
	assert.equal(client.authority.zoneId, 'z1');
	assert.equal(network.last('z1').lastHello.ticket, 'transfer:t9');
	client.close();
});

test('interpolation delay and view tick are exposed for lag compensation', async () => {
	const network = new FakeNetwork();
	const scheduler = new FakeScheduler();
	network.onMessage = (conn, m) => {
		if (m.type === 'Hello') conn.send(welcome({ serverTime: 10_000 }));
	};
	const client = handoffClient(network, scheduler);
	await client.connect('z1');
	assert.equal(client.authority.replica.interpolationDelayMs, 100, '2 patches at 20 Hz');
	network.last('z1').send(delta({ creates: [avatar(1, 0)] }));
	scheduler.time = 1000; // serverNow = 11000 → tick 100 + 30
	const ctx = client.inputContext();
	assert.deepEqual(ctx, { zoneId: 'z1', interpolationDelayMs: 100, viewTick: 127, clientTick: 130 });
	client.sendInput(1);
	const [input] = network.last('z1').inputs();
	assert.equal(input.clientTick, 130);
	assert.deepEqual([...input.payload], [1, 100], 'encodeInput received the context');
	client.close();
});

test('a reloaded content version is presented on later handoffs; setContentVersion patches live', async () => {
	const network = new FakeNetwork();
	const scheduler = new FakeScheduler();
	network.onMessage = (conn, m) => {
		if (m.type === 'Hello') conn.send(welcome({ zoneId: conn.zoneId, contentVersion: 'c2' }));
	};
	const client = new GameClient({
		url: (zone) => `ws://game.test/zones/${zone}`,
		ticket: ({ zoneId }) => `fresh:${zoneId}`,
		contentVersion: 'c1',
		socket: network.factory,
		scheduler,
		pingIntervalMs: 60_000,
		reloadContent: async (request) => request.version ?? 'c2'
	});
	await client.connect('hub');
	assert.equal(client.contentVersion, 'c1');
	network.last('hub').send({ type: 'Kick', code: GameKickCode.RELOAD, message: 'content c2 required' });
	network.last('hub').close();
	await scheduler.advance(10);
	assert.equal(network.last('hub').lastHello.contentVersion, 'c2', 'reloaded connection resumes on c2');
	assert.equal(client.contentVersion, 'c2', 'client learns the reloaded version');

	// The next zone (handoff target) must not present the stale option value.
	network.last('hub').send({ type: 'Handoff', targetZone: 'field', transferTicket: 'transfer:t1', ackSeq: 0 });
	network.last('hub').close();
	await scheduler.advance(10);
	assert.equal(network.last('field').lastHello.contentVersion, 'c2');

	// Live patch: reconnects of the current connection and new ones present c3.
	client.setContentVersion('c3');
	assert.equal(client.authority.connection.contentVersion, 'c3');
	await client.observe('meadow');
	assert.equal(network.last('meadow').lastHello.contentVersion, 'c3');
	client.authority.connection.dropTransport();
	await scheduler.advance(10);
	assert.equal(network.last('field').lastHello.contentVersion, 'c3');
	client.close();
});

// GZH-AC-003.1. A celld transfer is redeemable at the destination only.
for (const cause of ['refusal', 'timeout', 'target close', 'client close']) {
	test(`rejoin-source recovery after ${cause} never presents a transfer to the source`, async (t) => {
		const network = new FakeNetwork();
		const scheduler = new FakeScheduler();
		const issued = [], hellos = [], metrics = [], failures = [], completions = [];
		let targetSocket;
		network.onMessage = (conn, m) => {
			if (m.type !== 'Hello') return;
			hellos.push([conn.zoneId, m.ticket]);
			if (conn.zoneId === 'z1') conn.send(welcome({ zoneId: 'z1' }));
		};
		const client = new GameClient({
			url: (zone) => `ws://game.test/zones/${zone}`,
			ticket: ({ zoneId }) => `fresh:${issued.push(zoneId)}`,
			socket: (url) => {
				const socket = network.factory(url);
				if (socket.server.zoneId === 'z2') targetSocket = socket;
				return socket;
			},
			scheduler,
			reconnect: false, // A transport close is terminal for this attempt.
			handoffRecovery: 'rejoin-source',
			handoffTimeoutMs: 100
		});
		t.after(() => client.close());
		client.on('handoffMetrics', (m) => metrics.push(m));
		client.on('handoffFailed', (f) => failures.push(f));
		client.on('handoffComplete', (h) => completions.push(h));
		await client.connect('z1');
		const source = network.last('z1');
		source.send({ type: 'Handoff', targetZone: 'z2', transferTicket: 'transfer:t1', ackSeq: 0 });
		source.close();
		await scheduler.advance(25);
		assert.deepEqual(hellos, [['z1', 'fresh:1'], ['z2', 'transfer:t1']]);

		// Queue a real wire message before closing. ServerConn.send() would
		// silently discard a send attempted after the socket closed.
		const receive = targetSocket.onmessage;
		let lateWelcome;
		targetSocket.onmessage = (event) => { lateWelcome = () => receive(event); };
		targetSocket.server.send(welcome({ zoneId: 'z2' }));
		targetSocket.onmessage = receive;

		if (cause === 'refusal') {
			targetSocket.server.send({ type: 'Error', code: GameErrorCode.ZONE_FULL, message: 'full' });
			targetSocket.server.close(GameCloseCode.REFUSED);
		} else if (cause === 'target close') {
			targetSocket.server.close(1006);
		} else if (cause === 'client close') {
			client.close();
		}
		await scheduler.advance(100);
		assert.ok(targetSocket.server.closed);
		lateWelcome();
		await scheduler.advance(100);
		assert.deepEqual(completions, []);
		if (cause === 'client close') {
			assert.deepEqual(issued, ['z1']);
			assert.equal(hellos.length, 2);
			assert.equal(client.authority, undefined);
			return;
		}
		assert.deepEqual(issued, ['z1', 'z1']);
		assert.deepEqual(hellos, [['z1', 'fresh:1'], ['z2', 'transfer:t1'], ['z1', 'fresh:2']]);
		assert.equal(client.authority.zoneId, 'z1');
		assert.equal(client.authority.connection.state, 'open');
		assert.equal(failures.length, 1);
		assert.equal(failures[0].stage, 'target');
		assert.equal(metrics.length, 1);
		const m = metrics[0];
		assert.deepEqual([m.from, m.to, m.stage, m.outcome], ['z1', 'z2', 'target', 'failed']);
		assert.equal(m.welcomeMs, undefined);
		assert.equal(m.durationMs, cause === 'timeout' ? 100 : 25);
		assert.equal(m.replayedInputs, 0);
		assert.ok(m.reason);
		assert.equal(m.reason, failures[0].reason);
	});
}

// Exercise real encoded transfers without tying the input loop to render().
function crossingHarness(t, options = {}) {
	const network = new FakeNetwork();
	const scheduler = new FakeScheduler();
	const metrics = [];
	network.onMessage = (conn, m) => {
		if (m.type === 'Hello' && conn.zoneId === 'z1') {
			conn.send(welcome({ zoneId: 'z1', role: m.ticket === 'watch' ? 'observer' : 'player' }));
		}
	};
	const client = new GameClient({
		url: (zone) => `ws://game.test/zones/${zone}`,
		ticket: ({ zoneId }) => `fresh:${zoneId}`,
		observerTicket: () => 'watch',
		socket: network.factory,
		scheduler,
		reconnect: false,
		prediction: {
			encodeInput: (dx) => new Uint8Array([dx]),
			predict: (s, dx) => ({ x: s.x + dx }),
			controlledEntity: () => 1,
			handoffFrame: (s, from, to) => ({ x: s.x + (Number(from[1]) - Number(to[1])) * 10 }),
			...options
		}
	});
	t.after(() => client.close());
	client.on('handoffMetrics', (m) => metrics.push(m));
	const zone = (id) => network.last(id);
	const transfer = (from, targetZone, ackSeq) =>
		zone(from).send({ type: 'Handoff', targetZone, transferTicket: 'transfer:t1', ackSeq });
	const inputs = (id) => zone(id).inputs().map((m) => [m.seq, m.payload[0]]);
	return { client, scheduler, zone, transfer, metrics, inputs };
}

for (const intermediateDelta of [true, false]) {
	test(`handoff without a render, intermediate delta = ${intermediateDelta}`, async (t) => {
		const { client, scheduler, zone, transfer, metrics, inputs } = crossingHarness(t);
		await client.connect('z1');
		zone('z1').send(delta({ creates: [avatar(1, 9)] }));
		client.sendInput(1);
		client.sendInput(2);
		transfer('z1', 'z2', 1);
		await scheduler.advance(15);
		client.sendInput(3);
		assert.ok(Math.abs(client.predicted().x - 5) < 0.001);
		client.on('authority', (id) => { if (id === 'z2') client.sendInput(4); });
		zone('z2').send(welcome({ zoneId: 'z2' }));
		assert.deepEqual(inputs('z2'), [[1, 2], [2, 3], [3, 4]]);
		await scheduler.advance(20);
		if (intermediateDelta) zone('z2').send(delta({ ackSeq: 1, creates: [avatar(1, 2)] }));
		transfer('z2', 'z3', 2);
		await scheduler.advance(10);
		client.sendInput(5);
		assert.ok(Math.abs(client.predicted().x - 4) < 0.001);
		zone('z3').send(welcome({ zoneId: 'z3' }));
		await scheduler.advance(5);
		zone('z3').send(delta({ ackSeq: 0, creates: [avatar(1, -5)] }));
		assert.deepEqual(inputs('z3'), [[1, 4], [2, 5]]);
		assert.deepEqual(metrics.map((m) => [m.outcome, m.welcomeMs, m.durationMs, m.replayedInputs]), [
			[intermediateDelta ? 'complete' : 'forwarded', 15, 35, 2],
			['complete', 10, 15, 2]
		]);
		assert.ok(Math.abs(client.predicted().x - 4) < 0.001);
		assert.deepEqual(client.render().map((e) => e.key), ['z3:1']);
		// A watcher can reuse the retired replica while its old avatar is stale.
		await client.observe('z1');
		zone('z1').send(delta({ creates: [avatar(7, 1)] }));
		assert.deepEqual(client.render().map((e) => e.key).sort(), ['z1:7', 'z3:1']);
	});
}

test('a predicted handoff carries the simulation endpoint and respects the display toggle', async (t) => {
	const { client, scheduler, zone, transfer } = crossingHarness(t, { handoffPose: 'predicted' });
	await client.connect('z1');
	zone('z1').send(delta({ creates: [avatar(1, 9)] }));
	client.sendInput(4, 100);
	assert.ok(Math.abs(client.render()[0].fields.x - 9) < 0.001);
	transfer('z1', 'z2', 0);
	await scheduler.advance(10);
	assert.ok(Math.abs(client.predicted().x - 3) < 0.001);
	client.setPredictionEnabled(false);
	assert.ok(client.render().every((e) => !e.predicted));
	client.setPredictionEnabled(true);
	assert.ok(Math.abs(client.render()[0].fields.x - 3) < 0.001);
	zone('z2').send(welcome({ zoneId: 'z2' }));
	zone('z2').send(delta({ ackSeq: 1, creates: [avatar(1, 3)] }));
	transfer('z2', 'z1', 1);
	await scheduler.advance(10);
	assert.deepEqual(client.render().map((e) => [e.key, e.stale]), [['z1:1', false]]);
	zone('z1').send(delta({ creates: [avatar(1, 13)] }));
	assert.deepEqual(client.render().map((e) => e.key), ['z1:1']);
});

test('a timed-out handoff releases the previous observer and its proximity wake', async t => {
	const { client, scheduler, zone, transfer } = crossingHarness(t);
	await client.connect('z1');
	const watching = client.observe('z2', { near: true });
	await scheduler.advance(1);
	const prior = zone('z2');
	prior.send(welcome({ zoneId: 'z2', role: 'observer' }));
	await watching;

	transfer('z1', 'z2', 0);
	await scheduler.advance(20);
	assert.notEqual(zone('z2'), prior);
	assert.equal(prior.closed, false, 'the watcher supplies updates until admission settles');
	await scheduler.advance(10_000);
	assert.equal(zone('z2').closed, true);
	assert.equal(prior.closed, true, 'a failed crossing must not keep the destination awake');
});

test('a player ahead of a slow room stands still at the input limit and is never thrown back', async t => {
	const { client, zone, scheduler, transfer, inputs, metrics } = crossingHarness(t, { maxPending: 3 });
	const x = () => Math.round(client.predicted().x * 100) / 100;
	const walk = (steps) => Array.from({ length: steps }, () => {
		client.sendInput(1);
		return x();
	});
	await client.connect('z1');
	zone('z1').send(delta({ creates: [avatar(1, 14)] }));
	// The source is behind: what it has not acknowledged is still replayed.
	assert.deepEqual(walk(5), [15, 16, 17, 17, 17]);
	assert.deepEqual(inputs('z1'), [[1, 1], [2, 1], [3, 1]]);
	zone('z1').send(delta({ ackSeq: 1, creates: [avatar(1, 15)] }));
	assert.equal(x(), 17);
	assert.deepEqual(walk(2), [18, 18]);
	// The target is late: the source's unacknowledged steps count as well.
	transfer('z1', 'z2', 3);
	await scheduler.advance(10);
	assert.equal(client.pendingInputCount, 1);
	assert.deepEqual(walk(4), [9, 10, 10, 10]);
	assert.equal(client.pendingInputCount, 3);
	zone('z2').send(welcome({ zoneId: 'z2' }));
	assert.deepEqual(inputs('z2'), [[1, 1], [2, 1], [3, 1]]);
	assert.deepEqual(walk(1), [10]);
	// The room's own steps, one after the other, end where the player waits.
	for (const ackSeq of [1, 2, 3]) {
		zone('z2').send(delta({ ackSeq, creates: [avatar(1, ackSeq + 7)] }));
		assert.equal(x(), 10);
	}
	assert.deepEqual(walk(1), [11]);
	assert.equal(metrics[0].replayedInputs, 3);
});

function expectCrossingX(client, drawn, predicted) {
	const entities = client.render().filter((e) => e.predicted);
	assert.equal(entities.length, 1);
	const actual = entities[0].fields.x;
	assert.ok(Math.abs(actual - drawn) < 0.001, `drew ${actual}, expected ${drawn}`);
	assert.ok(Math.abs(client.predicted().x - predicted) < 0.001);
}

for (const delayed of [false, true]) {
	test(`translated steps continue across handoff, delayed welcome = ${delayed}`, async (t) => {
		const { client, scheduler, zone, transfer, inputs } = crossingHarness(t, { handoffPose: 'interpolated' });
		await client.connect('z1');
		zone('z1').send(delta({ creates: [avatar(1, 9)] }));
		client.sendInput(2, 100);
		await scheduler.advance(25);
		expectCrossingX(client, 9.5, 11);
		transfer('z1', 'z2', 0);
		await scheduler.advance(10);
		expectCrossingX(client, -0.3, 1);
		if (delayed) {
			await scheduler.advance(65);
			expectCrossingX(client, 1, 1);
			client.sendInput(2, 100);
			await scheduler.advance(25);
			expectCrossingX(client, 1.5, 3);
		}
		zone('z2').send(welcome({ zoneId: 'z2' }));
		const x = delayed ? 3 : 1;
		assert.deepEqual(inputs('z2'), delayed ? [[1, 2], [2, 2]] : [[1, 2]]);
		zone('z2').send(delta({ ackSeq: delayed ? 2 : 1, creates: [avatar(1, x)] }));
		expectCrossingX(client, delayed ? 1.5 : -0.3, x);
		await scheduler.advance(20);
		expectCrossingX(client, delayed ? 1.9 : 0.1, x);
		await scheduler.advance(delayed ? 55 : 45);
		expectCrossingX(client, x, x);
	});
}

test('a forwarded step survives two translations and eases only the destination error', async (t) => {
	const { client, scheduler, zone, transfer, inputs } = crossingHarness(t, { handoffPose: 'interpolated' });
	await client.connect('z1');
	zone('z1').send(delta({ creates: [avatar(1, 9)] }));
	client.sendInput(12, 100);
	transfer('z1', 'z2', 0);
	await scheduler.advance(10);
	zone('z2').send(welcome({ zoneId: 'z2' }));
	transfer('z2', 'z3', 0);
	await scheduler.advance(15);
	expectCrossingX(client, -8, 1);
	zone('z3').send(welcome({ zoneId: 'z3' }));
	assert.deepEqual(inputs('z3'), [[1, 12]]);
	zone('z3').send(delta({ ackSeq: 1, creates: [avatar(1, 2)] }));
	expectCrossingX(client, -8, 2);
	await scheduler.advance(50);
	expectCrossingX(client, -1.5, 2);
	await scheduler.advance(50);
	expectCrossingX(client, 2, 2);
});

test('interpolated handoff honors disabled step smoothing', async (t) => {
	const { client, scheduler, zone, transfer } = crossingHarness(t, { handoffPose: 'interpolated', smoothSteps: false });
	await client.connect('z1');
	zone('z1').send(delta({ creates: [avatar(1, 9)] }));
	client.sendInput(2, 100);
	transfer('z1', 'z2', 0);
	await scheduler.advance(10);
	expectCrossingX(client, 1, 1);
	client.sendInput(2, 100);
	expectCrossingX(client, 3, 3);
});

test('a late control event releases the bridge and respects earlier acknowledgements', async (t) => {
	const { client, scheduler, zone, transfer, inputs } = crossingHarness(t, { controlledEntity: undefined });
	await client.connect('z1');
	client.sendInput(2);
	transfer('z1', 'z2', 0);
	await scheduler.advance(10);
	client.sendInput(3);
	zone('z2').send(welcome({ zoneId: 'z2' }));
	assert.deepEqual(inputs('z2'), [[1, 2], [2, 3]]);
	zone('z2').send(delta({ ackSeq: 1, creates: [avatar(2, 2)] }));
	client.setControlledEntity(2);
	assert.ok(Math.abs(client.predicted().x - 5) < 0.001);
	transfer('z2', 'z1', 2);
	await scheduler.advance(10);
	zone('z1').send(delta({ creates: [avatar(3, 15)] }));
	client.setControlledEntity(3);
	assert.deepEqual(client.render().map((e) => e.key), ['z1:3']);
});

test('terminal close after admission stops prediction and never reclaims the ticket', async (t) => {
	const { client, scheduler, zone, transfer, metrics } = crossingHarness(t);
	await client.connect('z1');
	zone('z1').send(delta({ creates: [avatar(1, 9)] }));
	transfer('z1', 'z2', 0);
	await scheduler.advance(10);
	zone('z2').send(welcome({ zoneId: 'z2' }));
	zone('z2').close(1006);
	await scheduler.advance(50);
	client.sendInput(42);
	assert.equal(client.predicted(), undefined);
	assert.deepEqual(metrics.map((m) => [m.outcome, m.welcomeMs]), [['failed', 10]]);
	assert.equal(client.authority.zoneId, 'z2');
});

test('closing the client from zoneClosed cancels recovery', async (t) => {
	const { client, scheduler, transfer } = crossingHarness(t);
	await client.connect('z1');
	client.on('zoneClosed', (id) => { if (id === 'z2') client.close(); });
	transfer('z1', 'z2', 0);
	await scheduler.advance(10_001);
	assert.equal(client.authority, undefined);
});
