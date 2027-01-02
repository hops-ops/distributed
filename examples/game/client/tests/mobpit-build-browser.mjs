import assert from 'node:assert/strict';
import test from 'node:test';
import { openPit, startBrowserPit } from './helpers/webgpu-browser.mjs';

/** The room's list of what players built, as a page knows it. */
const records = page => page.evaluate(() => {
	const lists = window.mobpit.client.render().filter(e => e.kind === 12 && !e.stale);
	return lists.sort((a, b) => a.id - b.id).flatMap(e => [...e.fields.records]);
});

const playable = page => page.waitForFunction(() => window.mobpit?.pit?.arrival.snapshot()?.status === 'playable', null, { timeout: 60_000 });

const frames = page => page.evaluate(() => new Promise(done => requestAnimationFrame(() => requestAnimationFrame(done))));

/** Nobody is there any more, and the room has written down what it knows. */
async function asleep(h, zone) {
	for (let i = 0; i < 300; i++) {
		const { rooms } = await (await fetch(`${h.url}/dev/mobpit/rooms`)).json();
		if (rooms.find(room => room.zone === zone)?.status === 'hibernated') return;
		await new Promise(done => setTimeout(done, 200));
	}
	assert.fail(`${zone} never sleeps`);
}

async function choose(page, part, button) {
	for (let i = 0; i < 12; i++) {
		if (await page.locator('.build-bar output').textContent() === part) return;
		await page.getByRole('button', { name: button }).click();
	}
	assert.fail(`no part ${part}`);
}

/** Move the pointer about until the part in hand fits, and click there. Elsewhere if the
 * room, which knows better, has not changed then. */
async function clicks(page, changed) {
	const { width, height } = page.viewportSize();
	const spots = [0.55, 0.62, 0.7, 0.48, 0.4, 0.32].flatMap(y => [0.5, 0.42, 0.58, 0.34, 0.66, 0.26, 0.74].map(x => [x * width, y * height]));
	const said = new Set();
	// What was built last is drawn a little later than the room has it.
	for (const end = Date.now() + 20_000; Date.now() < end;) {
		for (const [x, y] of spots) {
			await page.mouse.move(x, y);
			await frames(page);
			said.add(await page.locator('.build-bar p').textContent());
			if (await page.locator('.build-bar[data-fits]').count() === 0) continue;
			await page.mouse.click(x, y);
			if (await changed()) return;
		}
	}
	assert.fail(`nowhere: ${[...said].join(', ')}`);
}

/** Whether the room's list has this length soon. */
const lists = (page, count, timeout = 30_000) => page.waitForFunction(count => window.mobpit.client.render()
	.filter(e => e.kind === 12 && !e.stale).reduce((all, e) => all + e.fields.records.length, 0) === count, count, { timeout }).then(() => true, () => false);

test('what somebody builds, another one sees at once, and it is there after a restart of the server', { timeout: 300_000 }, async () => {
	const h = await startBrowserPit();
	try {
		const zone = 'pit.0.1';
		const [mason, guest] = await Promise.all([
			openPit(h, 'Mason', zone, { world: 'habitats' }),
			openPit(h, 'Guest', zone, { world: 'habitats' })
		]);
		const both = [mason.page, guest.page];
		await Promise.all(both.map(playable));
		const bar = mason.page.locator('.build-bar');
		assert.equal(await bar.isVisible(), false);
		await mason.page.keyboard.press('KeyC');
		await bar.waitFor();
		let count = 0;
		// A camp and its first platform are two records of eight bytes.
		for (const [part, more] of [['Platform', 16], ['Wall', 8], ['Steps', 8]]) {
			await choose(mason.page, part, 'Next part');
			count += more;
			await clicks(mason.page, () => lists(mason.page, count));
			assert.ok(await lists(guest.page, count));
			if (part === 'Wall') await choose(mason.page, 'Platform', 'Part before');
		}
		const built = await records(mason.page);
		assert.deepEqual(await records(guest.page), built);
		// Escape leaves it, and a click is a blow again.
		await mason.page.keyboard.press('Escape');
		await bar.waitFor({ state: 'hidden' });

		// The room has saved it once it sleeps.
		const url = mason.page.url();
		await guest.page.close();
		await mason.page.goto('about:blank');
		await asleep(h, zone);
		await h.server.restartCelld();
		await h.server.restart();
		await mason.page.goto(url);
		await playable(mason.page);
		await mason.page.waitForFunction(() => window.mobpit.client.render().some(e => e.kind === 12 && !e.stale));
		assert.deepEqual(await records(mason.page), built);
		// It is drawn: one can point at it, and take it down.
		await mason.page.keyboard.press('KeyC');
		await choose(mason.page, 'Take down', 'Part before');
		// Not the platform: the others hang on it.
		await clicks(mason.page, () => lists(mason.page, count + 8, 3000));
		assert.deepEqual([...mason.errors, ...guest.errors], []);
	} finally {
		await h.stop();
	}
});
