/**
 * When a page asks again (`src/offline/index.ts`): in the turns of each query, and
 * at no other time. A pause is as long as it can be, unless `share` says otherwise.
 */
import assert from 'node:assert/strict';
import { test } from 'node:test';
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
	// If the new stream says nothing the store tries again, ever more rarely.
	begins = () => undefined;
	await world.advance(LIFETIME / 2);
	page.tab.dispatch('online');
	await pass(world, 10 * MINUTE);
	const most = turns(1, 10 * MINUTE).length;
	assert.ok(times().length - 2 <= most && streams - 2 <= most, `${times().length - 2}, ${streams - 2}`);
});

for (const [late, what, answer] of [
	[3, 'lost', lost],
	[5, 'not answered', () => new Promise(() => undefined)]
]) {
	test(`as rarely if its frames may not be stored, ${late} s late, and requests are ${what}`, async () => {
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
		assert.ok(streams > 5 && streams <= most, `${streams} streams`);
		assert.ok(requests <= most, `${requests} requests`);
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

test('what is known of a query that is left is gone two pauses later, and nothing asked for it', async () => {
	const world = await visited();
	const { page, times } = asking(world);
	page.render('all');
	await pass(world, 20);
	page.leave('all');
	const { unconfirmed } = page.state;
	assert.equal(unconfirmed, true, 'until its next turn');
	await pass(world, 11);
	assert.equal(page.state.unconfirmed, false);
	await pass(world, 33);
	assert.equal(page.tab.timerCount(), 0);
	assert.deepEqual(times(), [0, 2, 6, 14]);
	// It begins as any other.
	page.render('all');
	await pass(world, 7);
	assert.deepEqual(times().slice(4).map((at) => at - times()[4]), [0, 2, 6]);
});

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

/** `OFFLINE_SEED` walks one seed, `OFFLINE_SEEDS` how many. */
const seeds =
	process.env.OFFLINE_SEED === undefined
		? Array.from({ length: Number(process.env.OFFLINE_SEEDS ?? 60) }, (_, at) => at + 1)
		: [Number(process.env.OFFLINE_SEED)];

for (const [name, options] of [
	['no request, with a cookie', { lasting: 'requests' }],
	['no request, with tokens', { lasting: 'requests', bearer: true }],
	['some requests with a 503, with a cookie', { lasting: 'some' }],
	['some requests with a 503, with tokens', { lasting: 'some', bearer: true }]
]) {
	test(`pages whose sockets are answered in the end, and ${name}`, async () => {
		for (const seed of seeds) assert.equal(await walk(seed, options), undefined);
	});
}
