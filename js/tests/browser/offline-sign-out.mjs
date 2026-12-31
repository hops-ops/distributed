/**
 * Signing out of a copy that a later version of the application has saved, in a real
 * browser with its own disk: this version cannot open that database, and has to
 * delete it all the same, also while a page of the later version has it open. Not
 * part of `npm test`.
 *
 *   npm run build && PLAYWRIGHT=<directory with node_modules/playwright-core> \
 *     node tests/browser/offline-sign-out.mjs
 */
import assert from 'node:assert/strict';
import { close, inContext, open, wait } from './chromium.mjs';

const databases = () => indexedDB.databases();

try {
	await inContext(async (context) => {
		const later = await open(context, { user: 'ada', session: 'ada' });
		await wait(500);
		const [{ name, version }] = await later.evaluate(databases);
		assert.ok((await later.evaluate(() => disk())).queries > 0, 'there is a copy');
		await later.evaluate(
			([name, version]) =>
				new Promise((resolve, reject) => {
					const request = indexedDB.open(name, version);
					request.onerror = () => reject(request.error);
					request.onsuccess = () => {
						window.held = true;
						request.result.onversionchange = () => {
							request.result.close();
							window.held = false;
						};
						resolve();
					};
				}),
			[name, version + 1]
		);
		const page = await open(context, { user: 'ada', session: 'ada' });
		await wait(500);
		const { reason, error } = await page.evaluate(() => {
			const { reason, error } = offline.get();
			return { reason, error: error?.name };
		});
		assert.deepEqual([reason, error], ['storage-failed', 'VersionError']);
		assert.deepEqual(await page.evaluate(databases), [{ name, version: version + 1 }]);
		assert.equal(await later.evaluate(() => held), true);
		await page.evaluate(() => offline.signOut());
		assert.deepEqual(await page.evaluate(databases), [], 'nothing is left of it');
		assert.equal(await later.evaluate(() => held), false);
		console.log('a copy of a later version is gone after signOut()');
	});
} finally {
	await close();
}
