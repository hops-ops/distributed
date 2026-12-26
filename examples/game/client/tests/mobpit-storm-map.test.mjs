import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { PIT_WORLD as W, createMobpitPures } from '#mobpit';
import { conditions, lookout } from '../src/atlas/forecast.ts';

const source = readFileSync(new URL('../src/generated/mobpit/wasm/mobpit.wasm', import.meta.url));

test('storm lookouts respect world limits and clear the projected track between samples', async () => {
	const pures = createMobpitPures(source);
	await pures.ready;
	const span = W.roomSize, edge = W.maxRoom;
	let choices = 0;
	for (const [x, y] of [[22, -16], [-137, -418], [edge, -edge], [-edge, edge], [edge, edge], [-edge, -edge]]) {
		for (const second of [0, 87, 191, 192, 1795000319, 1798021100]) {
			const job = { seed: W.defaultSeed, x, y, second };
			const chart = pures.stormChart(job);
			const reply = { kind: 'storm', job, chart };
			const row = conditions(reply);
			assert.ok(row.rain >= 0 && row.rain <= 100 && row.wind > 0);
			const choice = lookout(reply);
			if (!choice) {
				assert.ok(Math.abs(x) === edge, 'an interior chart should find an observation room');
				continue;
			}
			choices++;
			assert.ok(Math.abs(choice.x) <= edge && Math.abs(choice.y) <= edge);
			const corrected = pures.stormChart({ ...job, ...choice });
			const eye = corrected.paths[0].points[0];
			const distance = Math.hypot(eye.x, eye.y) / 10;
			assert.ok(distance >= 45 && distance <= 100);
			const dx = (choice.x - x) * span, dy = (choice.y - y) * span;
			for (const path of chart.paths) {
				for (let i = 1; i < path.points.length; ++i) {
					const a = path.points[i - 1], b = path.points[i];
					for (let tenth = 0; tenth <= 10; ++tenth) {
						const t = tenth / 10;
						const px = (a.x * (1 - t) + b.x * t) / 10;
						const py = (a.y * (1 - t) + b.y * t) / 10;
						assert.ok(Math.hypot(px - dx, py - dy) >= 31 - 1e-6);
					}
				}
			}
		}
	}
	assert.ok(choices > 12, 'include lookouts near the edge');
});
