/**
 * When a page asks again (`src/offline/index.ts`): in the turns of each query, and
 * at no other time. A pause is as long as it can be, unless `share` says otherwise.
 */
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { replicaOffline } from '../dist/replica/offline-hook.js';
import { GraphqlWsError } from '../dist/websocket.js';
import { macrotask } from './fixtures/fake-browser.mjs';
import { clientPage } from './fixtures/offline-client.mjs';
import { LIFETIME, SAVED, World } from './fixtures/offline-world.mjs';
import { walk } from './fixtures/offline-walk-5.mjs';

const SECOND = 1_000;
const MINUTE = 60;
/** Jitter takes nothing from a pause, or as much as it can: a half. */
const SHARES = [1, 0.5];

/** When a query is asked for that is lost at once: after 2, 4, 8, 16, 32 and then 60 s. */
function turns(share, until) {
	const at = [0];
	for (let pause = 2; at.at(-1) + pause * share <= until; pause = Math.min(60, pause * 2)) {
		at.push(at.at(-1) + pause * share);
	}
	return at;
}

async function arrive(tasks = 40) {
	for (let task = 0; task < tasks; task += 1) await macrotask();
}

/** A world in which ada saw `queries` and closed the page. */
async function visited(queries = ['all']) {
	const world = new World();
	const page = world.open();
	for (const query of queries) page.render(query);
	await world.advance(SAVED);
	await page.close();
	return world;
}

const lost = () => {
	throw new TypeError('Failed to fetch');
};

/** A page whose requests `answer` answers, and when it asked for what, in seconds. */
function asking(world, { answer = lost, share = 1, offline = true, ...options } = {}) {
	const start = world.profile.clock.now();
	const asked = [];
	const opened = clientPage(world, {
		...options,
		random: () => (1 - share) * 2,
		answer: (query) => {
			asked.push([query, Math.round((world.profile.clock.now() - start) / 100) / 10]);
			return answer(query, asked.length);
		}
	});
	if (offline) opened.page.openOffline('ada');
	const times = (wanted = 'all') => asked.flatMap(([query, at]) => (query === wanted ? [at] : []));
	return { ...opened, asked, times };
}

/** Let time pass, and what does not wait for a timer arrive. */
async function pass(world, seconds, each = () => undefined) {
	for (let at = 0; at < seconds * 2; at += 1) {
		await arrive(20);
		await each(at / 2);
		await world.advance(SECOND / 2);
	}
}

/* Pauses. */

for (const share of [1, 0.75, 0.5]) {
	test(`a query that is lost is asked for after pauses of ${share * 100} %`, async () => {
		const world = await visited();
		const { page, times } = asking(world, { share });
		page.render('all');
		await pass(world, 10 * MINUTE);
		assert.deepEqual(times(), turns(share, 10 * MINUTE));
		assert.equal(times().length, { 1: 14, 0.75: 18, 0.5: 24 }[share]);
	});
}

test('`online` has the schedule of a query begin again, with a turn at once', async () => {
	const world = await visited();
	const { page, times } = asking(world);
	page.render('all');
	await pass(world, 5 * MINUTE);
	const before = times().length;
	page.tab.dispatch('online');
	await pass(world, MINUTE);
	assert.deepEqual(times().slice(before), turns(1, MINUTE).map((at) => at + 5 * MINUTE));
});

test('and that of a query that the page has left, for when it shows it again', async () => {
	const world = await visited();
	const { page, times } = asking(world);
	page.render('all');
	await pass(world, 20);
	page.leave('all');
	page.tab.dispatch('online');
	assert.equal(page.state.unconfirmed, false);
	await pass(world, 1);
	page.render('all');
	await pass(world, 10);
	assert.deepEqual(times(), [0, 2, 6, 14, 21, 23, 27]);
});

test('a list that another query made incomplete waits for its turn too', async () => {
	const world = await visited();
	let network = lost;
	const { page, times } = asking(world, {
		answer: (query) => (query === 'states' ? network() : undefined)
	});
	network = () => undefined;
	page.render('states');
	await arrive();
	network = lost;
	void page.refresh('states');
	await pass(world, 20);
	assert.equal(page.shown('states').complete, true, 'the control');
	assert.deepEqual(times('states'), [0, 0, 2, 6, 14]);
	world.service.write('ada', 'todos', '9');
	network = () => undefined;
	page.render('all');
	await pass(world, 9);
	assert.equal(page.shown('states').complete, false, 'the control: it lacks a column of the new row');
	assert.equal(times('states').length, 5);
	await pass(world, 2);
	assert.equal(page.shown('states').complete, true);
});

test('a query that gets a 503 is asked for when the copy of another comes, and no more often', async () => {
	const world = await visited(['all', 'notes']);
	const answers = { all: lost, notes: () => new Response('', { status: 503 }) };
	const { page, times } = asking(world, { answer: (query) => answers[query]() });
	page.render('all');
	page.render('notes');
	await pass(world, 10 * MINUTE);
	assert.equal(times().length, 14);
	// The 503 takes the copy off, and it comes again once `all` is lost twice in a row.
	const comes = times().filter((_, turn) => turn % 2 === 1);
	assert.deepEqual(times('notes'), [0, ...comes]);
	// So it finds out by itself that there is no network any more.
	answers.notes = lost;
	await pass(world, 2 * MINUTE);
	assert.equal(page.shown('notes').complete, true);
});

/* Live queries: a stream that answers says nothing of the requests that are lost. */

for (const share of SHARES) {
	for (const late of [0.15, 1, 10, 30]) {
		const what = `whose requests are lost after ${late} s, with pauses of ${share * 100} %`;
		const answer = (page) => async () => {
			await new Promise((resolve) => page().tab.setTimeout(resolve, late * SECOND));
			lost();
		};
		/** The requests and streams of a live query in ten minutes. */
		const rate = async (offline, begins) => {
			const world = await visited();
			let streams = 0;
			const { page, times } = asking(world, {
				share,
				offline,
				answer: answer(() => page),
				begins: (push) => {
					streams += 1;
					begins(push, page);
				}
			});
			page.render('all', { live: true });
			await pass(world, 10 * MINUTE);
			return { requests: times().length, streams };
		};

		test(`a live query ${what}, costs what it does without a store`, async () => {
			const begins = (push) => push();
			assert.deepEqual(await rate(true, begins), { requests: 1, streams: 1 });
			assert.deepEqual(await rate(false, begins), { requests: 1, streams: 1 }, 'the control');
		});

		test(`and its schedule while its stream says nothing, ${what}`, async () => {
			const { requests, streams } = await rate(true, () => undefined);
			assert.ok(requests <= turns(share, 10 * MINUTE).length, `${requests} requests`);
			assert.ok(requests >= 10, 'the control: they are lost');
			assert.equal(streams, 1);
		});

		test(`which ends once that answers, ${what}`, async () => {
			const begins = (push, page) => void page.tab.setTimeout(push, 20 * SECOND);
			const { requests, streams } = await rate(true, begins);
			assert.ok(requests <= turns(share, 20).length, `${requests} requests`);
			assert.equal(streams, 1);
		});
	}
}

test('a turn does not begin a stream anew that is there, also if the page has all of the query', async () => {
	const world = await visited();
	let network = () => undefined;
	let streams = 0;
	const { page, times } = asking(world, {
		answer: () => network(),
		begins: (push) => {
			streams += 1;
			push();
		}
	});
	page.render('all', { live: true });
	await pass(world, 5);
	network = lost;
	const before = [times().length, streams];
	void page.refresh('all');
	await pass(world, 10 * MINUTE);
	assert.equal(page.shown('all').complete, true, 'the control');
	assert.deepEqual([times().length, streams], [before[0] + turns(1, 10 * MINUTE).length, before[1]]);
});

test('nor one that the server refused for good', async () => {
	const world = await visited();
	let network = () => undefined;
	let streams = 0;
	const { page, sockets, times } = asking(world, {
		answer: () => network(),
		begins: (push) => {
			streams += 1;
			push();
		}
	});
	page.render('all', { live: true });
	await pass(world, 5);
	const [id] = sockets[0].subscriptions.keys();
	sockets[0].reply({ type: 'error', id, payload: [{ message: 'no', extensions: { code: 'NO' } }] });
	await arrive();
	assert.equal(page.shown('all').live, 'error', 'the control: it is refused');
	network = lost;
	const before = times().length;
	void page.refresh('all');
	await pass(world, 20);
	network = () => undefined;
	await pass(world, MINUTE);
	assert.ok(times().length > before + 2, 'the control: it is asked for until it is answered');
	assert.equal(streams, 1);
});

test('a frame leaves the schedule of a live query where it was', async () => {
	const world = await visited();
	const { page, sockets, times } = asking(world, { begins: () => undefined });
	page.render('all', { live: true });
	await pass(world, 31);
	assert.deepEqual(times(), [0, 2, 6, 14, 30]);
	sockets[0].push();
	await arrive();
	assert.equal(page.shown('all').status, 'ready', 'the control: it is answered');
	// The stream is lost, and as it opens again the query is read over HTTP too.
	sockets[0].onclose({ code: 1006 });
	await pass(world, MINUTE);
	assert.deepEqual(times().slice(5), [32, 64]);
	// Once a turn has nothing to ask for the next schedule begins anew.
	sockets[1].push();
	await pass(world, 2 * MINUTE);
	assert.equal(times().length, 7);
	void page.refresh('all');
	await pass(world, 10);
	assert.deepEqual(times().slice(7).map((at) => at - times()[7]), [0, 2, 6]);
});

test('only for the date of the copy does the store begin a stream anew, and in its turns', async () => {
	const world = await visited();
	let network = () => undefined;
	let streams = 0;
	let begins = (push) => push();
	const { page, times } = asking(world, {
		answer: () => network(),
		begins: (push) => {
			streams += 1;
			begins(push);
		}
	});
	page.render('all', { live: true });
	await arrive();
	assert.deepEqual([times().length, streams], [1, 1]);
	await world.advance(LIFETIME / 2);
	network = async () => {
		await arrive(20);
		lost();
	};
	page.tab.dispatch('online');
	await pass(world, 10 * MINUTE);
	assert.deepEqual([times().length, streams], [2, 2], 'its first frame has the new date');
	const { confirmedAt } = world.stored[0];
	assert.ok(world.profile.clock.now() - confirmedAt < 11 * MINUTE * SECOND);
	// If the new stream says nothing the store asks again, ever more rarely.
	begins = () => undefined;
	await world.advance(LIFETIME / 2);
	page.tab.dispatch('online');
	await pass(world, 10 * MINUTE);
	const requests = times().length - 2;
	assert.ok(requests > 5 && requests <= turns(1, 10 * MINUTE).length, `${requests} requests`);
	assert.equal(streams, 3, 'what the third says, whenever it does, has the new date');
});

for (const [late, what, answer] of [
	[3, 'lost', lost],
	[5, 'not answered', () => new Promise(() => undefined)]
]) {
	test(`once if its frames may not be stored, ${late} s late, and requests are ${what}`, async () => {
		const world = await visited(['all', 'count']);
		let streams = 0;
		let begins = (push) => push();
		const { page, sockets, times } = asking(world, {
			answer: (query) => (query === 'all' && streams > 0 ? answer() : undefined),
			begins: (push, query) => (query === 'all' ? begins(push) : push())
		});
		page.render('count', { live: true });
		page.render('all', { live: true });
		await arrive();
		await world.advance(LIFETIME / 2);
		const before = times().length;
		const whole = world.service.answer.bind(world.service);
		world.service.answer = (user, query) => {
			const answer = whole(user, query);
			if (query === 'count') return answer;
			answer.extensions.distributed.snapshot.records = [];
			return { ...answer, data: {}, errors: [{ message: 'the list failed', path: ['todos'] }] };
		};
		begins = (push) => {
			streams += 1;
			page.tab.setTimeout(push, late * SECOND);
		};
		await pass(world, 10 * MINUTE, () => {
			// Other answers do not have it asked for sooner.
			for (const socket of sockets) {
				const others = [...socket.subscriptions].filter(([, { query }]) => query === 'count');
				if (!socket.closed) socket.push(others.map(([id]) => id));
			}
		});
		assert.equal(page.shown('all').complete, true, 'the control: it keeps what it had');
		const [requests, most] = [times().length - before, turns(1, 10 * MINUTE).length];
		assert.equal(streams, 1);
		const least = what === 'lost' ? 6 : 1;
		assert.ok(requests >= least && requests <= most, `${requests} requests`);
		// Nor is it needed: once a frame may be stored its date is that of the stream.
		world.service.answer = whole;
		for (const socket of sockets) if (!socket.closed) socket.push();
		await pass(world, 1);
		const { confirmedAt } = world.stored.find(({ key }) => key.includes('query:all'));
		assert.ok(world.profile.clock.now() - confirmedAt < 11 * MINUTE * SECOND);
	});
}

test('and if a live query of the same list overtakes each answer', async () => {
	const world = await visited(['all', 'states']);
	const { page, sockets, times } = asking(world, {
		answer: async (query) => {
			if (query === 'all') await new Promise((resolve) => page.tab.setTimeout(resolve, SECOND));
		}
	});
	page.render('states', { live: true });
	page.render('all');
	await pass(world, 2);
	await world.advance(LIFETIME / 2);
	const before = times().length;
	await pass(world, 10 * MINUTE, () => {
		for (const socket of sockets) if (!socket.closed) socket.push();
	});
	assert.equal(page.shown('all').status, 'ready', 'the control: it is answered');
	const requests = times().length - before;
	assert.ok(requests > 5 && requests <= turns(1, 10 * MINUTE).length, `${requests} requests`);
});

/* Nor does an application that opens the store anew. */

/** At each of these seconds the page opens its store anew, with `between` in between. */
async function opening(world, { page }, seconds, until, between) {
	await pass(world, until, async (at) => {
		if (!seconds.includes(at)) return;
		page.offline.destroy();
		if (between !== undefined) await between();
		page.openOffline('ada');
	});
}

for (const query of ['all', 'secrets']) {
	test(`a store that is opened anew goes on with the schedule of a lost query: ${query}`, async () => {
		const world = await visited();
		const opened = asking(world);
		opened.page.render(query);
		const often = Array.from({ length: 300 }, (_, at) => 5 + at);
		await opening(world, opened, often, 10 * MINUTE);
		assert.deepEqual(opened.times(query), turns(1, 10 * MINUTE));
	});
}

test('opened at once it shows the copy, and later than that after the next turn', async () => {
	for (const [between, copied] of [
		[undefined, true],
		[() => macrotask(), false]
	]) {
		const world = await visited();
		const opened = asking(world);
		opened.page.render('all');
		const seen = [];
		await pass(world, 20);
		await opening(world, opened, [0], 1, between);
		seen.push(opened.page.shown('all').complete, opened.page.state.unconfirmed);
		// Without a store the page asks as its copy goes, and that says nothing to the next one.
		const without = copied ? [] : [20];
		assert.deepEqual(opened.times(), [0, 2, 6, 14, ...without]);
		await pass(world, 10);
		seen.push(opened.page.shown('all').complete);
		assert.deepEqual(seen, [copied, copied, true]);
		assert.deepEqual(opened.times(), [0, 2, 6, 14, ...without, 30]);
	}
});

test('an effect that opens the store and reads `unconfirmed` opens two for each lost request', async () => {
	const world = await visited(['all', 'count', 'open']);
	const { page, times } = asking(world);
	let stores = 0;
	const effect = () => {
		stores += 1;
		page.openOffline('ada');
		const store = page.offline;
		const was = store.get().unconfirmed;
		const stop = store.subscribe(({ unconfirmed }) => {
			if (unconfirmed === was) return;
			queueMicrotask(() => {
				if (page.offline !== store) return;
				stop();
				store.destroy();
				effect();
			});
		});
	};
	for (const query of ['all', 'count', 'open']) page.render(query);
	effect();
	await pass(world, 10 * MINUTE);
	// What was under way as the store was opened anew is sent once more.
	const asked = ['all', 'count', 'open'].map((query) => times(query).length);
	for (const each of asked) assert.ok(each >= 14 && each <= 15, `${each} requests`);
	const lost = asked.reduce((sum, each) => sum + each);
	assert.ok(stores > 14 && stores <= 2 * lost + 1, `${stores} stores`);
});

test('each store that opens begins a live stream once, and asks for nothing more', async () => {
	const world = await visited(['all', 'count']);
	let streams = 0;
	const { page, times } = asking(world, {
		begins: (push) => {
			streams += 1;
			push();
		}
	});
	page.render('all');
	page.render('count', { live: true });
	await pass(world, MINUTE, (at) => {
		if (at > 0 && at % 10 === 0) page.openOffline('ada');
	});
	assert.equal(streams, 1 + 5);
	assert.deepEqual(times('count'), [0]);
	assert.deepEqual(times(), turns(1, MINUTE));
});

test('what was under way as a store was opened is sent once more, and then in its turns', async () => {
	const world = await visited();
	let network = [];
	const { page, times } = asking(world, {
		answer: () => new Promise((_, reject) => network.push(() => reject(new TypeError('lost'))))
	});
	const lose = async () => {
		for (const end of network.splice(0)) end();
		await arrive();
	};
	page.render('all');
	await arrive();
	for (let store = 0; store < 5; store += 1) {
		page.openOffline('ada');
		await lose();
	}
	assert.deepEqual(times(), [0, 0]);
	// The second was lost to a store that did not see it leave: who knows where it was sent?
	assert.equal(page.state.unconfirmed, false);
	await pass(world, 2);
	await lose();
	assert.deepEqual(times(), [0, 0, 2]);
	assert.equal(page.state.unconfirmed, true);
});

for (const [name, end] of [
	['a sign-out', ({ page }) => page.offline.signOut()],
	['a refusal', async ({ page }) => {
		page.render('notes');
		await arrive();
		page.leave('notes');
	}],
	['an answer to somebody else', async ({ page }, world) => {
		world.session = 'bob';
		page.render('open');
		await arrive();
		assert.equal(page.state.reason, 'user-mismatch');
	}],
	['another credential', ({ client }) => client.invalidateAuthorization()],
	['another credential while no user was named', ({ page, client }) => {
		page.openOffline(null);
		client.invalidateAuthorization();
	}]
]) {
	test(`${name} ends the schedules for the next store too`, async () => {
		const world = await visited();
		const opened = asking(world, {
			answer: (query) => {
				if (query === 'notes') return Response.json({}, { status: 401 });
				return query === 'all' ? lost() : undefined;
			}
		});
		const { page, times } = opened;
		page.render('all');
		await pass(world, 20);
		await end(opened, world);
		page.offline.destroy();
		await arrive();
		const before = times().length;
		page.openOffline(world.session);
		await pass(world, 10);
		const [first, ...after] = times().slice(before);
		assert.deepEqual([first, ...after.map((at) => at - first)], [20, 2, 6]);
	});
}

test('nor does the next store wait for a query that was answered before it opened', async () => {
	const world = await visited();
	let network = lost;
	const { page, times } = asking(world, { answer: () => network() });
	page.render('all');
	await pass(world, 40);
	page.offline.destroy();
	network = () => undefined;
	await page.refresh('all');
	network = lost;
	page.openOffline('ada');
	await arrive();
	void page.refresh('all');
	await pass(world, 10);
	assert.deepEqual(times().slice(-3), [40, 42, 46]);
});

test('a clock that was set back meanwhile has nothing wait for longer than a minute', async () => {
	const world = await visited();
	const { page, asked } = asking(world);
	page.render('all');
	await pass(world, 20);
	page.offline.destroy();
	world.profile.shifted = -LIFETIME;
	page.openOffline('ada');
	const before = asked.length;
	await pass(world, MINUTE);
	assert.equal(asked.length, before + 1);
});

test('a page may render as it hears that a store takes the place of another', async () => {
	const world = await visited(['all', 'open']);
	const { page, times } = asking(world);
	page.render('all');
	await pass(world, 1);
	let shown;
	page.offline.subscribe(({ status }) => {
		if (status === 'off') shown ??= page.render('open');
	});
	page.openOffline('ada');
	await pass(world, 10);
	assert.equal(shown.get().complete, true);
	assert.deepEqual(times('open'), [1, 3, 7]);
});

/* Leaving does not forget. */

for (const share of SHARES) {
	for (const [view, again] of [
		['the same query', true],
		['no query', false]
	]) {
		test(`a page that shows a view with ${view} beside the copy asks as one that does not, ${share * 100} %`, async () => {
			const world = await visited();
			const { page, times } = asking(world, { share });
			page.render('all');
			let was = false;
			let swaps = 0;
			page.offline.subscribe(({ unconfirmed }) => {
				if (unconfirmed === was) return;
				was = unconfirmed;
				swaps += 1;
				queueMicrotask(() => {
					// The view before ends first, as effects do.
					page.leave('all');
					if (again || !unconfirmed) page.render('all');
				});
			});
			await pass(world, 10 * MINUTE);
			assert.deepEqual(times(), turns(share, 10 * MINUTE));
			assert.ok(swaps >= (again ? 1 : 10), 'the control: the views change');
		});
	}
}

test('a page that shows a query again at the moment that its copy goes asks for it once', async () => {
	const world = await visited();
	const { page, times } = asking(world);
	page.render('all');
	let was = false;
	page.offline.subscribe(({ unconfirmed }) => {
		if (unconfirmed === was) return;
		was = unconfirmed;
		// At once, as no framework does.
		if (unconfirmed) queueMicrotask(() => page.leave('all'));
		else page.render('all');
	});
	await pass(world, 10 * MINUTE);
	assert.deepEqual(times(), turns(1, 10 * MINUTE));
});

test('nor does it keep a schedule from before if the credential changes at that moment', async () => {
	const world = await visited();
	const { page, client, times } = asking(world);
	page.render('all');
	await pass(world, 15);
	page.leave('all');
	page.offline.subscribe(({ unconfirmed }) => {
		if (!unconfirmed) page.render('all');
	});
	client.invalidateAuthorization();
	await pass(world, 20);
	// One that the change gave up at once is no request in a browser.
	assert.deepEqual([...new Set(times())], [0, 2, 6, 14, 15, 17, 21, 29]);
});

test('a renewed credential has a query asked for at once, and who signs in its schedule begin anew', async () => {
	for (const [how, after] of [['renewed', [0, 16]], ['signed in', [0, 2, 6, 14, 30]]]) {
		const world = await visited();
		let token = 1;
		let refuse = false;
		let notify;
		const { page, times } = asking(world, {
			session: {
				getAuth: () => ({ accessToken: `ada-${token}` }),
				renew: async () => void (token += 1),
				subscribe: (listener) => ((notify = listener), () => undefined)
			},
			answer: (query) => {
				if (query !== 'notes' || !refuse) return lost();
				refuse = false;
				return Response.json({}, { status: 401 });
			}
		});
		page.render('all');
		await pass(world, 20);
		const before = times().length;
		if (how === 'renewed') {
			// Another query finds out that the credential has expired.
			refuse = true;
			page.render('notes');
		} else {
			token += 1;
			notify();
		}
		await pass(world, 40);
		assert.deepEqual([...new Set(times().slice(before))].map((at) => at - 20), after, how);
	}
});

test('a query that is shown again within its pause is as it was left', async () => {
	const world = await visited();
	const { page, times } = asking(world);
	page.render('all');
	await pass(world, 20);
	assert.equal(page.shown('all').complete, true, 'the control: there is a copy');
	page.leave('all');
	await pass(world, 5);
	page.render('all');
	assert.equal(page.shown('all').complete, true);
	assert.equal(page.state.unconfirmed, true);
	await pass(world, 40);
	assert.deepEqual(times(), [0, 2, 6, 14, 30, 62]);
});

test('later than the replica knows why it failed, it waits for its turn as `loading`', async () => {
	const world = await visited();
	const { page, times } = asking(world);
	page.render('secrets');
	await pass(world, 63);
	page.leave('secrets');
	await pass(world, 20);
	assert.equal(page.render('secrets').get().status, 'error');
	page.leave('secrets');
	await pass(world, 32);
	const { status, fetching } = page.render('secrets').get();
	assert.deepEqual([status, fetching], ['loading', false]);
	await pass(world, 10);
	assert.deepEqual(times('secrets'), [0, 2, 6, 14, 30, 62, 122]);
	assert.equal(page.shown('secrets').status, 'error');
});

test('so is one that may not be stored, and one that is lost only when it is left', async () => {
	const world = await visited();
	const { page, times } = asking(world, {
		answer: async (query) => {
			if (query === 'open') await arrive(10);
			lost();
		}
	});
	page.render('secrets');
	page.render('open');
	await arrive(4);
	page.leave('open');
	await arrive();
	page.leave('secrets');
	for (const query of ['secrets', 'open']) page.render(query);
	await pass(world, 10);
	assert.deepEqual(times('secrets'), [0, 2, 6]);
	assert.deepEqual(times('open'), [0, 2, 6]);
});

test('what changed in a query just before it is left is saved', async () => {
	const world = await visited(['all', 'open']);
	const { page } = asking(world, { answer: () => undefined });
	for (const query of ['all', 'open']) page.render(query);
	await pass(world, 2);
	world.service.write('ada', 'todos', '1');
	await page.refresh('open');
	page.leave('all');
	await pass(world, 1);
	const saved = world.stored.find(({ key }) => key.includes('query:all'));
	assert.match(JSON.stringify(saved.cache), /todos\/1@1\.2/);
});

test('what changes in a query that is left is not saved', async () => {
	const world = await visited(['all', 'open']);
	const { page } = asking(world, { answer: () => undefined });
	for (const query of ['all', 'open']) page.render(query);
	await pass(world, 1);
	const saved = () => world.stored.map(({ key, cache }) => [key, JSON.stringify(cache)]);
	const before = new Map(saved());
	page.leave('all');
	world.service.write('ada', 'todos', '1');
	await page.refresh('open');
	await pass(world, 1);
	const changed = saved().filter(([key, cache]) => before.get(key) !== cache).map(([key]) => key);
	assert.equal(changed.length, 1);
	assert.match(changed[0], /query:open/);
	// Shown again, it is.
	page.render('all');
	await pass(world, 1);
	assert.equal(saved().filter(([key, cache]) => before.get(key) !== cache).length, 2);
});

/** What the replica of a page keeps of the schedules of its queries. */
function kept({ replica }) {
	const door = replica[replicaOffline];
	let turns;
	replica[replicaOffline] = (observer) => {
		const host = door(observer);
		turns = host.turns;
		return host;
	};
	return () => [...turns.keys()].map((key) => /query:(\w+)/.exec(key)[1]);
}

for (const query of ['all', 'secrets']) {
	test(`the copy of a query that is left goes with its next turn, its schedule later: ${query}`, async () => {
		const world = await visited();
		const { page, times } = asking(world, { offline: false });
		const known = kept(page);
		page.openOffline('ada');
		page.render(query);
		await pass(world, 20);
		page.leave(query);
		assert.equal(page.state.unconfirmed, query === 'all', 'until its next turn');
		await pass(world, 11);
		assert.equal(page.state.unconfirmed, false);
		// Its turn came while it was away, so it is asked for as it is there again.
		await pass(world, 3 * MINUTE);
		page.render('count');
		page.leave('count');
		await pass(world, MINUTE);
		assert.deepEqual(known(), [query, 'count']);
		assert.equal(page.tab.timerCount(), 0);
		assert.deepEqual(times(query), [0, 2, 6, 14]);
		page.render(query);
		await pass(world, 2 * MINUTE);
		const back = times(query).slice(4);
		assert.ok(back[0] - 271 <= 0.5, `${back[0]} s`);
		assert.deepEqual(back.slice(1).map((at) => at - back[0]), [32, 92]);
		// Later than that its schedule begins as any other, and nothing is kept of it.
		page.leave(query);
		await pass(world, 7 * MINUTE);
		page.render('open');
		page.leave('open');
		await pass(world, 3);
		assert.deepEqual(known(), ['open']);
		const asked = times(query).length;
		page.render(query);
		await pass(world, 7);
		const [first, ...after] = times(query).slice(asked);
		assert.deepEqual(after.map((at) => at - first), [2, 6]);
	});
}

for (const [name, end, reason] of [
	['signs out', ({ page }) => page.offline.signOut(), 'signed-out'],
	['ends its store', ({ page }) => page.offline.destroy(), 'closed'],
	['is refused', ({ page }) => void page.render('notes'), 'refused'],
	['is told of another credential', ({ page }) => page.replica.invalidateAuthorization(), undefined]
]) {
	test(`nothing is known of a query that was left once the page ${name}`, async () => {
		const world = await visited();
		const opened = asking(world, {
			answer: (query) => (query === 'notes' ? Response.json({}, { status: 401 }) : lost())
		});
		const { page, times } = opened;
		page.render('all');
		await pass(world, 20);
		page.leave('all');
		assert.equal(page.state.unconfirmed, true, 'the control');
		await end(opened);
		await arrive();
		const off = { status: 'off', unconfirmed: false, reason };
		assert.deepEqual(page.state, reason ? off : { status: 'on', unconfirmed: false });
		const before = times().length;
		page.render('all');
		assert.equal(page.shown('all').complete, false);
		await arrive();
		assert.equal(times().length, before + 1, 'it is asked for at once, as any other');
		assert.equal(page.shown('all').complete, false);
	});
}

/* A refusal, by whatever road it comes: two more in `offline-review-9.test.mjs`. */

test('a socket that was refused an older credential is no refusal, and no answer', async () => {
	const world = await visited();
	const sent = [];
	const page = world.open({
		replica: {
			transport: {
				fetch: async () => {
					sent.push(Math.round((world.profile.clock.now() - start) / SECOND));
					// As the connection says it once the credential is renewed.
					throw new GraphqlWsError('token expired', true, 4401);
				},
				onAnswer: () => () => undefined
			}
		}
	});
	const start = world.profile.clock.now();
	page.render('all');
	await pass(world, 10);
	assert.equal(page.state.status, 'on');
	assert.equal(world.stored.length, 1);
	assert.deepEqual(sent, [0, 2, 6]);
});

/** `OFFLINE_SEED` walks one seed, `OFFLINE_SEEDS` how many. */
const seeds =
	process.env.OFFLINE_SEED === undefined
		? Array.from({ length: Number(process.env.OFFLINE_SEEDS ?? 60) }, (_, at) => at + 1)
		: [Number(process.env.OFFLINE_SEED)];

for (const [name, options] of [
	['no request, with a cookie', { lasting: 'requests' }],
	['no request, with tokens', { lasting: 'requests', bearer: true }],
	['some requests with a 503, with a cookie', { lasting: 'some' }],
	['some requests with a 503, with tokens', { lasting: 'some', bearer: true }],
	['no request, with other views for the copy', { lasting: 'requests', views: true }],
	['some with a 503, with other views', { lasting: 'some', views: true }],
	['no request, and stores that are opened anew', { lasting: 'requests', views: true, anew: true }],
	['some with a 503, and stores anew', { lasting: 'some', views: true, anew: true }]
]) {
	test(`pages whose sockets are answered in the end, and ${name}`, async () => {
		for (const seed of seeds) assert.equal(await walk(seed, options), undefined);
	});
}
