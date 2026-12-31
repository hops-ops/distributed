import assert from 'node:assert/strict';
import test from 'node:test';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';
import { createServer } from 'vite';
import { weaponMoves } from '../src/mobpit/sparring/weapons.ts';
import { moves } from '../src/mobpit/sparring/moves.ts';
import { webGpuArgs } from './helpers/webgpu-launch.mjs';

// The local mat needs neither a room nor a prediction guest. Serve the real
// page with its compiled renderer and allow the bank next to that renderer.
async function openMat(t, query) {
	const root = fileURLToPath(new URL('../', import.meta.url));
	const server = await createServer({
		root, configFile: false, logLevel: 'warn',
		optimizeDeps: { noDiscovery: true, include: [] },
		server: {
			host: '127.0.0.1', port: 0, hmr: false,
			fs: { allow: [root, fileURLToPath(new URL('../../renderer/vesper/motion/sparring/', import.meta.url))] }
		}
	});
	t.after(() => server.close());
	await server.listen();
	const browser = await chromium.launch({
		channel: 'chromium', executablePath: process.env.MOBPIT_CHROMIUM, headless: true,
		args: webGpuArgs(process.env.MOBPIT_WEBGPU_SWIFTSHADER === '1')
	});
	t.after(() => browser.close());
	const page = await browser.newPage({ viewport: { width: 1200, height: 780 }, hasTouch: true });
	page.setDefaultTimeout(30_000);
	const errors = [];
	page.on('pageerror', error => errors.push(error.message));
	page.on('console', m => {
		if (/Invalid CommandBuffer|does not match the size of the other attachments/.test(m.text())) errors.push(m.text());
	});
	page.on('websocket', ws => { if (new URL(ws.url()).pathname.startsWith('/zones/')) errors.push(ws.url()); });
	await page.goto(server.resolvedUrls.local[0] + 'mobpit/sparring/?' + query);
	const stage = page.locator('#stage');
	const time = page.locator('#timeline');
	await page.waitForFunction(() => document.querySelector('#overlay').hidden || document.querySelector('#heading').textContent.startsWith('Unable'));
	assert.ok(await page.locator('#overlay').isHidden(), await page.locator('#detail').textContent());
	return { page, stage, time, errors };
}

test('Open Mat plays both roles through the rules, including counter windows and recovery', { timeout: 150_000 }, async t => {
	const { page, stage, time, errors } = await openMat(t, 'move=shoulder&swap=1&tick=67');
	assert.equal(await page.locator('#tag').textContent(), 'Shoulder throw');
	assert.equal(await page.locator('#p1 h2').textContent(), 'Lyra');
	assert.equal(await page.locator('#pause').getAttribute('aria-label'), 'Resume');
	assert.equal(await time.inputValue(), '67');
	assert.equal(await page.locator('#beat:visible').textContent(), 'Shoulder throw');
	await page.locator('#swap').click();
	assert.equal(await page.locator('#p1 h2').textContent(), 'Kael');
	assert.equal(await time.inputValue(), '67');

	// Each timeline input runs the same controller sequence as continuous
	// playback. Check what actually scored, including parries and reversals.
	const cases = {
		boxing: [39, 'Hook'], uppercut: [15, 'Uppercut'], body: [12, 'Body shot'], parry: [15, 'Parried'],
		kick: [18, 'Push kick'], knee: [46, 'Clinch knee'], shoulder: [67, 'Shoulder throw'],
		hip: [64, 'Hip throw'], reap: [59, 'Outer reap'], reversal: [65, 'Outer reap'], shot: [41, 'Double-leg'],
		slam: [82, 'Body slam'], ground: [92, 'Ground punch'], cover: [92, 'Blocked'],
		bridge: [105, 'Bridge escape'], sprawl: [28, 'Sprawl']
	};
	assert.deepEqual(moves.map(m => m.id), Object.keys(cases));
	for (const m of moves) {
		const [tick, landed] = cases[m.id];
		await page.locator('#moves').getByText(m.name, { exact: true }).click();
		await time.fill(String(tick));
		assert.equal(await page.locator('#beat:visible').textContent(), landed, m.id);
		await page.locator('#swap').click();
		assert.equal(await time.inputValue(), String(tick));
		assert.equal(await page.locator('#beat:visible').textContent(), landed, m.id);
		await time.fill(String(m.duration));
		assert.equal(await stage.getAttribute('data-action'), 'Ready', m.id);
		assert.equal(await stage.getAttribute('data-partner'), 'Ready', m.id);
	}
	await page.keyboard.press('Comma');
	assert.equal(await time.inputValue(), String(moves.at(-1).duration - 1));
	await page.keyboard.press('Period');
	assert.equal(await time.inputValue(), String(moves.at(-1).duration));
	await page.locator('#finish').click();

	// A live input can begin a bout. Player two wins a grip and chooses a
	// throw. Tapping a demonstration button must never be necessary.
	await page.locator('[data-mode="3"]').click();
	await page.keyboard.press('3');
	await page.waitForFunction(() => document.querySelector('#prompt').textContent.includes('2  Throw'));
	assert.ok(await page.locator('#overlay').isHidden());
	await page.keyboard.press('2');
	await page.waitForFunction(() => document.querySelector('#p1 output').textContent === '76');
	assert.equal(await page.locator('#p2 output').textContent(), '100');

	await page.setViewportSize({ width: 393, height: 852 });
	await page.locator('[data-mode="0"]').tap();
	await page.locator('[data-key="64"]').tap();
	await page.waitForFunction(() => document.querySelector('#prompt').textContent.includes('K  Throw'));
	await page.locator('[data-key="16"]').tap();
	await page.waitForFunction(() => document.querySelector('#stage').dataset.action === 'Knee');
	assert.equal(await page.evaluate(() => document.documentElement.scrollWidth), 393);
	await page.setViewportSize({ width: 1200, height: 780 });
	await page.waitForFunction(() => {
		const canvas = document.querySelector('canvas');
		return canvas.width > 650 && canvas.width === canvas.clientWidth;
	});
	// A standard pad's low modifier and light button select a body shot.
	// Cover the same input path even on CI machines with no controllers.
	await page.evaluate(() => {
		Object.defineProperty(navigator, 'getGamepads', {
			configurable: true,
			value: () => [{ mapping: 'standard', axes: [0, 1], buttons: [{}, {}, { pressed: true }] }]
		});
	});
	await page.locator('[data-mode="0"]').click();
	await page.waitForFunction(() => document.querySelector('#stage').dataset.action === 'BodyShot');
	await page.evaluate(() => { delete navigator.getGamepads; });
	await page.waitForFunction(() => document.querySelector('#stage').dataset.partner === 'Fold');

	// The counter and sparring partners run on the same clock as live input.
	for (const mode of [1, 2]) {
		await page.locator('[data-mode="' + mode + '"]').click();
		await page.locator('#continue').click();
		await page.waitForFunction(() => document.querySelector('#stage').dataset.partner !== 'Ready');
		await page.waitForFunction(() => !document.querySelector('#beat').hidden);
		const hp = Number(await page.locator('#p1 output').textContent());
		assert.ok(mode === 1 ? hp === 100 : hp < 100, 'Only a scoring bout lowers health');
	}
	assert.deepEqual(errors, []);
});

test('Sword and shield resolves each drill and returns to unarmed play', { timeout: 150_000 }, async t => {
	const { page, stage, time, errors } = await openMat(t, 'kit=sword&move=sword-parry&tick=16');
	assert.equal(await stage.getAttribute('data-kit'), 'sword');
	assert.equal(await page.locator('#beat:visible').textContent(), 'Parried');
	// The command clock advances through the pause. Seeking inside it
	// keeps the contact pose and separation until stagger begins.
	const gap = await stage.getAttribute('data-gap');
	for (const tick of [16, 20, 21]) {
		await time.fill(String(tick));
		assert.equal(await stage.getAttribute('data-gap'), gap);
		assert.equal(await stage.getAttribute('data-hit-stop'), String(21 - tick));
		assert.equal(await stage.getAttribute('data-partner'), tick === 21 ? 'Stagger' : 'Cleave');
	}
	const contacts = {
		slash: [[10, 'Slash']], cleave: [[16, 'Cleave']], 'shield-bash': [[19, 'Shield bash']],
		'shield-block': [[34, 'Blocked']], 'sword-parry': [[16, 'Parried'], [33, 'Slash']],
		'cancel-dodge': [[16, 'Evaded']]
	};
	assert.deepEqual(weaponMoves.map(m => m.id), Object.keys(contacts));
	for (const move of weaponMoves) {
		await page.locator('#moves').getByText(move.name, { exact: true }).click();
		if (move.id === 'cancel-dodge') {
			await time.fill('13');
			assert.equal(await stage.getAttribute('data-action'), 'Cleave');
			assert.equal(await stage.getAttribute('data-can-cancel'), 'true');
			await time.fill('14');
			assert.equal(await stage.getAttribute('data-action'), 'Slip');
		}
		for (const [tick, outcome] of contacts[move.id]) {
			await time.fill(String(tick));
			assert.equal(Number(await stage.getAttribute('data-hit-stop')) > 0, outcome !== 'Evaded', move.id);
			assert.equal(await page.locator('#beat:visible').textContent(), outcome, move.id);
			await page.locator('#swap').click();
			assert.equal(await time.inputValue(), String(tick));
			assert.equal(await page.locator('#beat:visible').textContent(), outcome, move.id);
		}
		await time.fill(String(move.duration));
		assert.equal(await stage.getAttribute('data-action'), 'Ready');
		assert.equal(await stage.getAttribute('data-partner'), 'Ready');
	}

	// Holding a shield past the parry window blocks the sword. A bash
	// breaks the same guard. Neither player can enter the clinch here.
	await page.locator('[data-mode="3"]').click();
	await page.keyboard.down('ShiftRight');
	await page.waitForFunction(() => document.querySelector('#stage').dataset.partner === 'Cover');
	await page.keyboard.press('j');
	await page.waitForFunction(() => document.querySelector('#beat').textContent === 'Blocked');
	assert.equal(await page.locator('#p2 output').textContent(), '100');
	await page.waitForFunction(() => document.querySelector('#stage').dataset.action === 'Ready');
	await page.keyboard.down('d');
	await page.waitForFunction(() => Number(document.querySelector('#stage').dataset.gap) <= 1200);
	await page.keyboard.press('l');
	await page.waitForFunction(() => document.querySelector('#p2 output').textContent === '92');
	await page.keyboard.up('d');
	await page.keyboard.up('ShiftRight');
	await page.locator('[data-mode="0"]').click();
	await page.setViewportSize({ width: 393, height: 852 });
	await page.locator('[data-key="32"]').tap();
	await page.waitForFunction(() => document.querySelector('#stage').dataset.action === 'Cleave');
	assert.equal(await page.evaluate(() => document.documentElement.scrollWidth), 393);
	await page.locator('[data-kit="unarmed"]').tap();
	assert.equal(await stage.getAttribute('data-kit'), 'unarmed');
	assert.equal(await page.locator('#moves button').count(), moves.length);
	await page.locator('[data-key="64"]').tap();
	await page.waitForFunction(() => document.querySelector('#stage').dataset.action === 'Clinch');
	assert.deepEqual(errors, []);
});
