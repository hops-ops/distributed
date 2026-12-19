// Offline Mob Pit doorway example. Only the two room endpoints and their
// clocks are scripted. The SDK encodes, predicts and forwards actual inputs.
import { GameClient } from '@hops-ops/distributed/game';
import { avatar, delta, FakeNetwork, FakeScheduler, welcome } from '../tests/fixtures/game-harness.mjs';
import { registry } from './runner.mjs';
import { recordTrace, SampleWindow, TransferTrace } from './trace.mjs';

const source = 'pit.0.0';
const destination = 'pit.1.0';
const surface = { name: 'mobpit', schemaVersion: 3, protocolVersion: 1 };
const fixtures = ['mobpit', 'mobpit-fail', 'mobpit-missing', 'mobpit-altered'];
const actions = ['enter', 'move', 'cross', 'arrive'];
const checks = ['arrived', 'forwarded', 'position', 'screenshot'];

function meta(fixture) {
	// The planted observation shares the control's initial state and schedule.
	return {
		build: 'sdk-doorway-v1', schema: 'avatar-1', content: 'rooms-v1',
		config: fixture === 'mobpit-altered' ? 'mobpit' : fixture,
		initial: 'west-at-zero', seed: 0,
		faults: [{ attempt: 1, kind: 'delay', room: destination, ms: 40 }]
	};
}

async function run({ fixture, step, signal }) {
	const clock = new FakeScheduler();
	const network = new FakeNetwork();
	const client = new GameClient({
		url: room => 'ws://game.test/' + room,
		socket: network.factory,
		ticket: () => 'fixture-only',
		scheduler: clock,
		reconnect: false,
		prediction: {
			controlledEntity: () => 1,
			predict: (state, dx) => ({ x: state.x + dx }),
			encodeInput: dx => Uint8Array.of(dx),
			handoffFrame: state => state
		}
	});
	const trace = new TransferTrace({ run: 'doorway', actor: 'visitor', now: clock.now });
	const detach = trace.attach(client);
	const samples = new SampleWindow({ now: clock.now });
	const observe = () => samples.push({
		attempt: trace.current, tick: client.authority?.replica.serverTick, pending: client.predictor?.pending.length
	});
	// The fixture grid is in whole metres. Round the codec's quantized f32.
	function position() {
		const x = client.authority.replica.get(1)?.fields.x;
		return Number.isFinite(x) ? Math.round(x) : null;
	}
	network.onMessage = (server, message) => {
		if (server.zoneId === source && message.type === 'Hello') {
			server.send(welcome({ zoneId: source, serverTick: 419 }));
		}
	};
	try {
		step('enter');
		await client.connect(source);
		const west = network.last(source);
		west.send(delta({ serverTick: 420, creates: [avatar(1, 0)] }));
		const sourceX = position();
		step('move');
		client.sendInput(1);
		client.sendInput(2);
		observe();
		step('cross');
		// In the failed fixture an excessive acknowledgement drops input 2.
		west.send({ type: 'Handoff', targetZone: destination, transferTicket: 'fixture-only',
			ackSeq: fixture === 'mobpit-fail' ? 2 : 1 });
		await clock.advance(7);
		client.sendInput(3);
		const east = network.last(destination);
		east.send(welcome({ zoneId: destination, serverTick: 1 }));
		observe();
		await clock.advance(meta(fixture).faults[0].ms);
		signal.throwIfAborted();
		step('arrive');
		const creates = fixture === 'mobpit-missing' ? [] : [avatar(1, fixture === 'mobpit-altered' ? 6 : 5)];
		east.send(delta({ serverTick: 2, ackSeq: 1, creates }));
		observe();
		const inputs = east.inputs();
		const x = position();
		return {
			fixture, sourceX,
			checks: {
				arrived: client.authority.zoneId === destination && client.authority.replica.serverTick === 2,
				forwarded: inputs.length === 2 && inputs[0].payload[0] === 2 && inputs[1].payload[0] === 3,
				// Both recorded variations land inside the doorway.
				position: x == null ? undefined : x >= 5 && x <= 6,
				screenshot: 'skipped'
			},
			trace: trace.snapshot(), samples: samples.snapshot(),
			capture: { tick: client.authority.replica.serverTick, x, inputCount: inputs.length }
		};
	} finally {
		detach();
		client.close();
	}
}

function project({ fixture, sourceX, trace, samples, capture }, record) {
	const evidence = { trace, samples, capture };
	if (record) {
		const [a] = trace.attempts;
		evidence.recording = recordTrace(meta(fixture), ['ackSeq', 'x'], [
			{ attempt: a.attempt, room: a.from, tick: a.sourceTick, fields: { ackSeq: a.ackSeq, x: sourceX } },
			{ attempt: a.attempt, room: a.to, tick: a.firstTick, fields: { ackSeq: a.firstAck, x: capture.x } }
		]);
	}
	return evidence;
}

export function register() {
	const driver = { id: 'doorway', fixtures, roles: ['visitor'], surface, actions, checks, meta, run, project };
	return registry(fixtures.map(id => ({
		scenario: {
			version: 1, id, fixture: id, driver: driver.id, surface, roles: driver.roles, steps: actions,
			checks: checks.map(id => ({ id, required: id !== 'screenshot' })), timeoutMs: 5000
		},
		driver
	})));
}

if (import.meta.main) {
	const { main } = await import('./cli.mjs');
	await main(register());
}
