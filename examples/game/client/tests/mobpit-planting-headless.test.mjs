/** Harvest and sow through ordinary player input, with a second live room
 * replica and a fresh visitor after the room returns from hibernation. */
import assert from 'node:assert/strict';
import test from 'node:test';
import { BUTTON, PIT_WORLD, isPit, pitFields, playerFields } from '../src/generated/mobpit/index.ts';
import { createMobPitClient, MobPitApi } from '../src/mobpit/client.ts';
import { DevApi } from '../src/shared/dev-api.ts';
import { eventually, memoryStorage, sleep, until } from './helpers/demo-server.mjs';
import { startPit } from './helpers/mobpit.mjs';

const zone = 'pit.-12.18';
const plot = 1; // The surveyed garden centre is the middle of its three plots.
const seed = 31;

function plotState(pit) {
	const row = pit.client.render().find(e => isPit(e) && e.zoneId === zone && !e.stale);
	if (!row) return undefined;
	const state = pitFields(row);
	const packed = (state.plantings >>> (10 * plot)) & 1023;
	return {
		seed: packed & 31,
		remaining: (packed >>> 5) & 15,
		sown: (packed & 512) !== 0,
		crop: (state.crops >>> (plot * 8)) & 255,
		otherBeds: state.plantings & ~(1023 << (10 * plot))
	};
}

async function command(pit, buttons) {
	assert.notEqual(pit.client.sendInput({ mx: 0, my: 0, buttons: BUTTON.explore | buttons }), undefined,
		'normal input frame was accepted by the connection');
	await sleep(40);
	pit.client.sendInput({ mx: 0, my: 0, buttons: BUTTON.explore });
}

async function walkToPlot(pit, [x, y]) {
	const deadline = Date.now() + 12_000;
	for (;;) {
		const me = pit.me();
		assert.equal(me?.zoneId, zone);
		const p = playerFields(me);
		assert.ok(!p.dead, 'gardener remains alive on the quiet approach');
		const dx = x - p.x, dy = y - p.y;
		const distance = Math.hypot(dx, dy);
		if (distance < 0.30) break;
		assert.ok(Date.now() < deadline, `walk to garden (${x}, ${y}) stalled at (${p.x}, ${p.y})`);
		const speed = 127 * Math.min(1, distance / 1.3) / distance;
		pit.client.sendInput({ mx: Math.round(dx * speed), my: Math.round(dy * speed), buttons: BUTTON.explore });
		await sleep(34);
	}
	for (let n = 0; n < 5; n++) {
		pit.client.sendInput({ mx: 0, my: 0, buttons: BUTTON.explore });
		await sleep(34);
	}
	const p = playerFields(pit.me());
	assert.ok(Math.hypot(p.x - x, p.y - y) < 0.65, 'standing on the middle plot');
	assert.equal(p.travel & 7, 0, 'ground travel at the garden');
}

function sowButtons(variety) {
	return variety * BUTTON.seedOne | (plot + 1) * BUTTON.bedOne;
}

test('shared crop choice survives ordinary harvest, sowing, repeated input and a returning visitor', { timeout: 120_000 }, async () => {
	assert.ok(BUTTON.seedOne && BUTTON.bedOne, 'planting input flags exist in the generated game surface');
	const server = await startPit('mobpit');
	const clients = [];
	const open = async name => {
		const api = new DevApi({ base: server.httpUrl, name: () => name, storage: memoryStorage() });
		const pit = createMobPitClient({ api, roomsBase: server.roomsUrl, wake: false });
		clients.push(pit.client);
		await pit.client.connect(zone);
		await pit.ready;
		await until(() => pit.client.predictor?.active && pit.me()?.zoneId === zone && plotState(pit), 10_000, 'bound garden authority');
		assert.equal(pit.hello().seed, PIT_WORLD.defaultSeed);
		return pit;
	};
	try {
		const gardener = await open('Gardener');
		const [x, y] = zone.split('.').slice(1).map(Number);
		const garden = gardener.pures.fieldGuide({ seed: gardener.hello().seed, x, y }).places.find(p => p.kind === 1);
		assert.ok(garden, 'the default fixture has a shared surveyed garden');
		await walkToPlot(gardener, [garden.x, garden.y]);
		const witness = await open('Garden witness');
		await command(witness, 0);
		const both = condition => [gardener, witness].every(pit => {
			const state = plotState(pit);
			return state && condition(state);
		});
		await until(() => both(s => s.crop === 255 && s.seed === 0 && s.remaining === 0 && !s.sown), 5000, 'both clients see the mature default crop');
		const activity = [];
		gardener.on('activity', e => activity.push(e.message));
		await command(gardener, BUTTON.interact);
		await until(() => activity.some(text => text.includes('Harvest gathered')), 5000, 'authority acknowledges the harvest');
		await until(() => both(s => s.crop < 32 && s.seed === 0 && s.remaining > 0 && !s.sown && s.otherBeds === 0), 5000, 'both clients see the harvested bed and its sow window');

		await command(gardener, sowButtons(seed));
		await until(() => activity.includes('Seed planted'), 5000, 'authority acknowledges the selected seed');
		const planted = s => s.seed === seed && s.remaining === 0 && s.sown && s.otherBeds === 0;
		await until(() => both(planted), 5000, 'both clients see the same selected crop');
		const afterSow = Math.max(plotState(gardener).crop, plotState(witness).crop);
		assert.ok(afterSow < 32, 'the new crop starts small');

		// A late copy of the sow input with a different variety cannot open
		// the consumed planting window again or replace the chosen seed.
		const prior = activity.length;
		await command(gardener, sowButtons(5));
		await until(() => activity.slice(prior).includes('Harvest before sowing'), 5000, 'authority rejects a stale sow request');
		await until(() => both(s => planted(s) && s.crop > afterSow + 3), 8000, 'both replicas preserve the seed and see its new growth');
		const beforeSleep = Math.min(plotState(gardener).crop, plotState(witness).crop);

		gardener.client.close();
		witness.client.close();
		const pitApi = new MobPitApi(server.httpUrl, server.roomsUrl);
		await eventually(async () => (await pitApi.rooms()).rooms.some(r => r.zone === zone && r.status === 'hibernated'), 30_000, 'garden room hibernation');
		assert.equal((await pitApi.roomInfo(zone)).awake, false);
		const visitor = await open('Returning garden visitor');
		assert.equal(visitor.hello().restored, true, 'visitor observes the restored authority snapshot');
		await until(() => {
			const state = plotState(visitor);
			return state && state.seed === seed && state.remaining === 0 && state.otherBeds === 0 && state.crop >= beforeSleep;
		}, 5000, 'fresh visitor sees the persisted crop choice and growth');
		const restored = plotState(visitor);
		assert.ok(restored.sown || restored.crop === 255, 'sown marker survives until the chosen crop matures');
	} finally {
		for (const client of clients) client.close();
		await server.stop();
	}
});
