import assert from 'node:assert/strict';

/** Send both edges together. A browser round trip between them can turn
 * a focus tap into a 200 ms weapon-wheel hold on a busy renderer. */
export async function tapFocus(page) {
	await Promise.all([page.keyboard.down('Tab'), page.keyboard.up('Tab')]);
}

/** Open an unarmed fight with a visible passerby and confirm damage in
 * the player's own room. Keep the whole approach on a single deadline. */
export async function strikeWalker(page, kind, ready, step) {
	// A software presentation can outlast the entire exchange. Record
	// the hit while the player still owns the fight and has this walker locked.
	await page.evaluate(kind => {
		const { client, pit, fight } = window.mobpit;
		client.on('delta', zone => {
			const target = fight().locked;
			if (!target || zone !== client.authority?.zoneId) return;
			const owner = pit.hello()?.entity;
			const person = client.authority.replica.entities().find(e =>
				e.kind === kind && e.fields.rival === target && e.fields.owner === owner);
			if (!person) return;
			// A successful automatic approach supersedes a range refusal.
			window.streetRefusal = undefined;
			if (person.fields.hp < 100) window.streetHit = target;
		});
		pit.on('fightRefused', ({ reason }, zone) => {
			if (zone === client.authority?.zoneId) window.streetRefusal = reason;
		});
	}, kind);
	const until = performance.now() + ready.timeout;
	for (let attempt = 1; ; attempt++) {
		await page.waitForFunction(() => {
			const m = window.mobpit, s = m.fight(), me = m.pit.me().fields;
			// Face an approaching walker once the player has stopped.
			if (me.vx || me.vy || s.approaching) return false;
			const p = s.people.find(p => p.available && p.distance < 1.25 &&
				Math.abs(p.z - me.z) < 0.2 && (p.x - me.x) * p.vx + (p.y - me.y) * p.vy <= 0);
			if (!p) return false;
			m.renderer.setCameraBearing(Math.atan2(me.y - p.y, me.x - p.x) + 0.42);
			return s.near === p.id && p.visible;
		}, null, { ...ready, timeout: Math.max(1, until - performance.now()) });
		await tapFocus(page);
		const target = await page.evaluate(() => window.mobpit.fight().locked);
		assert.ok(target > 0);
		step('street focus ' + target);
		await page.keyboard.press('j');
		const outcome = await page.waitForFunction(() => {
			if (window.streetHit) return { hit: window.streetHit };
			if (window.streetRefusal && !window.mobpit.fight().approaching) return { refusal: window.streetRefusal };
		}, null, { polling: 50, timeout: 15_000 }).catch(async error => {
			const state = await page.evaluate(() => {
				const { locked, approaching, people } = window.mobpit.fight();
				return { locked, approaching, person: people.find(p => p.id === locked), refusal: window.streetRefusal };
			});
			throw new Error('No response to street strike ' + JSON.stringify(state), { cause: error });
		});
		const { hit, refusal } = await outcome.jsonValue();
		// A moving pedestrian may leave reach between focus and the jab.
		// Only a confirmed distance refusal permits another approach.
		if (refusal !== 2 || attempt === 3) {
			assert.equal(hit, target, JSON.stringify({ target, hit, refusal }));
			break;
		}
		step('walker left reach');
		if (await page.evaluate(() => window.mobpit.fight().locked)) await tapFocus(page);
		await page.evaluate(() => { window.streetRefusal = undefined; });
	}
}
