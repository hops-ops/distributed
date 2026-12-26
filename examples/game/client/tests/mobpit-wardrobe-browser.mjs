import assert from 'node:assert/strict';
import test from 'node:test';

import { choose, cutHair, figures, presets, sculpt, wardrobeFrame } from '../src/mobpit/outfit.ts';
import { openPit, startBrowserPit } from './helpers/webgpu-browser.mjs';

async function expectSelection(page, { look, gear, physique = 0 }) {
	await page.waitForFunction(([look, gear, physique]) => {
		const { client, renderer } = window.mobpit;
		const peer = client.render().find(e => e.kind === 1 && e.fields.name === 'Kael')?.fields;
		return peer?.look === look && peer?.gear === gear && peer?.physique === physique && renderer.avatarStats()[2] === 1 + (look & 1);
	}, [look, gear, physique]);
}

test('WebGPU fitting stays private, rejects locked equipment and replicates the saved character', { timeout: 180_000 }, async () => {
	const h = await startBrowserPit();
	try {
		// Hold the first ticket past the neighbour watch refresh. A fresh
		// guest must still own the same character after the page reloads.
		let newGuests = 0;
		const slowJoin = async page => {
			page.on('request', r => {
				if (r.url().endsWith('/dev/ticket') && !r.postDataJSON().guest) newGuests++;
			});
			await page.route('**/dev/ticket', async route => {
				const response = await route.fetch();
				await page.waitForTimeout(1150);
				await route.fulfill({ response });
			}, { times: 1 });
		};
		const [{ page, errors }, peer] = await Promise.all([
			openPit(h, 'webgpu', 'Kael', 'pit.0.0', { creator: 1, world: 'habitats', camera: 'close' }, slowJoin),
			openPit(h, 'webgpu', 'Lyra', 'pit.0.0')
		]);
		const panel = page.locator('dialog.vr');
		const op = key => panel.locator('[data-op=' + key + ']');
		const pick = (field, i) => panel.locator('[data-field=' + field + '] [data-value="' + i + '"]').click();
		await panel.locator('canvas[data-rendered]').waitFor();
		await peer.page.keyboard.press('KeyK');
		const catalog = await page.evaluate(() => JSON.parse(window.mobpit.renderer.wardrobeCatalog()));
		const preset = presets(catalog);
		const initial = { look: catalog.starters[0], gear: preset.Everyday };
		await expectSelection(peer.page, initial);
		const light = panel.getByLabel('Preview lighting');
		const sample = panel.getByLabel('Preview condition');
		await light.selectOption('2');
		await sample.selectOption('1');
		await op('zoom').click();
		await sample.selectOption('2');
		await light.selectOption('1');
		await expectSelection(peer.page, initial);
		const worn = await peer.page.evaluate(() =>
			window.mobpit.client.render().find(e => e.kind === 1 && e.fields.name === 'Kael').fields);
		assert.equal(worn.wear, 0);
		assert.equal(worn.condition & 0xffff, 0);
		await op('zoom').click();
		const field = key => catalog.features.find(f => f.key === key);
		const look = choose(choose(choose(initial.look, field('frame'), 1), field('beard'), 0), field('hair'), 4);
		const edited = { look: choose(look, field('nose'), 7), gear: preset.Training };

		await pick('frame', 1);
		await pick('hair', 2);
		await pick('hair', 5);
		await pick('hair', 4);
		await panel.locator('[data-field=nose] input').press('End');
		await op('kit').click();
		await panel.locator('[data-preset=Ranger]').click();
		assert.equal(await op('save').isDisabled(), true);
		assert.match(await panel.locator('.vr-status').textContent(), /Not yours yet: .+ find it in an arena/);
		await op('guard').click();
		await op('fly').click();
		await expectSelection(peer.page, initial);
		// Bypass the disabled button with the actual wire command. The room
		// must enforce ownership independently of the editor.
		const result = await page.evaluate(frame => new Promise(resolve => {
			const { pit, client } = window.mobpit;
			pit.on('wardrobe', e => resolve(e));
			client.sendInput(frame);
		}), wardrobeFrame({ look: edited.look, gear: preset.Ranger }, true));
		assert.deepEqual([result.status, result.gear, result.revision], ['locked', initial.gear, 0]);

		await panel.locator('[data-preset=Training]').click();
		await op('save').click();
		await panel.waitFor({ state: 'hidden' });
		await expectSelection(peer.page, edited);
		await page.waitForFunction(({ look, gear }) => {
			const me = window.mobpit.pit.me()?.fields;
			return me?.look === look && me?.gear === gear && !(me.travel & 16);
		}, edited);

		await page.keyboard.press('KeyU');
		assert.equal(await light.inputValue(), '0');
		assert.equal(await sample.inputValue(), '0');
		await panel.locator('[data-preset=Everyday]').click();
		await page.keyboard.press('Escape');
		await panel.waitFor({ state: 'hidden' });
		await expectSelection(peer.page, edited);
		const principal = await page.evaluate(() => window.mobpit.api.last.principal);
		await page.reload();
		await panel.locator('canvas[data-rendered]').waitFor();
		assert.equal(await page.evaluate(() => window.mobpit.api.last.principal), principal);
		assert.equal(newGuests, 1);
		assert.equal(await panel.locator('[data-field=hair] [aria-pressed=true]').textContent(), 'Ponytail');
		assert.equal(await panel.locator('[data-field=nose] input').inputValue(), '7');
		await op('kit').click();
		assert.equal(await panel.locator('[data-preset=Training]').getAttribute('aria-pressed'), 'true');
		// The second haircut bank, the signed shape channels and the high
		// gear bits must all survive a preset switch and a real save.
		await op('features').click();
		const measure = key => panel.locator('[data-field=' + key + '] input');
		const body = key => catalog.physique.find(f => f.key === key);
		const slot = key => catalog.slots.find(f => f.key === key);
		await panel.locator('[data-figure=Lean]').click();
		await op('side').click();
		assert.equal(await measure('seat').inputValue(), '-7');
		await measure('seat').press('Home');
		await measure('chest').press('End');
		assert.equal(await measure('seat').inputValue(), '-8');
		assert.equal(await measure('hipWidth').inputValue(), '-5');
		await op('back').click();
		await op('front').click();
		await panel.locator('[data-jump=groom]').click();
		await pick('hair',14);
		await op('kit').click();
		await panel.locator('[data-preset=Rider]').click();
		assert.equal(await op('save').isDisabled(), false);
		await pick('shell',7);
		await panel.locator('[data-jump=footwear]').click();
		await pick('feet',5);
		assert.equal(await op('boots').getAttribute('aria-pressed'),'true');
		await expectSelection(peer.page,edited);
		const {Lean} = figures(catalog);
		const changed = cutHair({
			look: choose(edited.look,field('build'),Lean.build),
			gear: choose(choose(preset.Rider,slot('shell'),7),slot('feet'),5),
			physique: sculpt(sculpt(Lean.physique,body('seat'),-8),body('chest'),7)
		},field('hair'),catalog,14);
		await op('save').click();
		await panel.waitFor({state:'hidden'});
		await expectSelection(peer.page,changed);
		await page.keyboard.press('KeyU');
		await op('features').click();
		await op('neutral').click();
		assert.equal(await measure('seat').inputValue(),'0');
		await op('cancel').click();
		await panel.waitFor({state:'hidden'});
		await expectSelection(peer.page,changed);
		await page.reload();
		await panel.locator('canvas[data-rendered]').waitFor();
		assert.equal(await measure('seat').inputValue(),'-8');
		assert.equal(await measure('chest').inputValue(),'7');
		assert.equal(await panel.locator('[data-field=hair] [aria-pressed=true]').textContent(),'Space buns');
		await op('kit').click();
		assert.equal(await panel.locator('[data-field=feet] [aria-pressed=true]').textContent(),'Work boots');
		assert.equal(await panel.locator('[data-field=shell] [aria-pressed=true]').getAttribute('data-value'),'7');
		assert.equal(await page.evaluate(() => window.mobpit.api.last.principal), principal);
		assert.equal(newGuests, 1);
		await page.setViewportSize({ width: 390, height: 844 });
		await page.waitForFunction(() => {
			const canvas = document.querySelector('dialog.vr canvas');
			return Math.abs(canvas.width / canvas.height - canvas.clientWidth / canvas.clientHeight) < .01;
		});
		assert.equal(await panel.evaluate(el => el.scrollWidth > el.clientWidth), false);
		assert.deepEqual([...errors, ...peer.errors], []);
	} finally {
		await h.stop();
	}
});
