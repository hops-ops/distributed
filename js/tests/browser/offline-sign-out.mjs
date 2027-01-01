/**
 * Signing out of a copy that a later version of the application has saved, in a real
 * browser with its own disk: this version cannot use that database, and has to delete
 * what is in it all the same, also while a page of the later version has it open. The
 * database itself stays, for there may be commands of somebody else in it. Not part of
 * `npm test`.
 *
 *   npm run build && PLAYWRIGHT=<directory with node_modules/playwright-core> \
 *     node tests/browser/offline-sign-out.mjs
 */
import assert from 'node:assert/strict';
import { close, inContext, open, wait } from './chromium.mjs';

const databases = () => indexedDB.databases();
/** What each store of a database has, of whichever version it is. */
const rows = (name) =>
	new Promise((resolve, reject) => {
		const request = indexedDB.open(name);
		request.onerror = () => reject(request.error);
		request.onsuccess = () => {
			const database = request.result;
			const all = {};
			const transaction = database.transaction(database.objectStoreNames);
			for (const store of database.objectStoreNames) {
				transaction.objectStore(store).getAll().onsuccess = ({ target }) => (all[store] = target.result);
			}
			transaction.oncomplete = () => (database.close(), resolve(all));
		};
	});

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
		const before = await page.evaluate(rows, name);
		assert.ok(before.queries.length > 0, 'it is still there');
		assert.match(JSON.stringify(before), /ada/);
		await page.evaluate(() => offline.signOut());
		const left = await page.evaluate(rows, name);
		assert.deepEqual([left.queries, left.commands], [[], []], 'nothing is left of it');
		assert.doesNotMatch(JSON.stringify(left), /ada/, 'nor whose it was');
		assert.deepEqual(await page.evaluate(databases), [{ name, version: version + 1 }]);
		assert.equal(await later.evaluate(() => held), true);
		console.log(`a copy of a later version is gone after signOut(): ${JSON.stringify(left)}`);
	});
} finally {
	await close();
}
