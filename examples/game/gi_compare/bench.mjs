/** Capture matched timings and screenshots for each lighting mode. */
import { mkdirSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { spawn } from 'node:child_process';
import { setTimeout as delay } from 'node:timers/promises';
import { deflateSync } from 'node:zlib';

function png(width, height, rgba) {
	const stride = width * 4;
	const raw = Buffer.alloc((stride + 1) * height);
	for (let y = 0; y < height; y++) {
		raw[y * (stride + 1)] = 0;
		Buffer.from(rgba.subarray(y * stride, y * stride + stride)).copy(raw, y * (stride + 1) + 1);
	}
	const chunk = (type, data) => {
		const body = Buffer.concat([Buffer.from(type), data]);
		const len = Buffer.alloc(4);
		len.writeUInt32BE(data.length);
		const crc = Buffer.alloc(4);
		crc.writeUInt32BE(crc32(body));
		return Buffer.concat([len, body, crc]);
	};
	const ihdr = Buffer.alloc(13);
	ihdr.writeUInt32BE(width, 0);
	ihdr.writeUInt32BE(height, 4);
	ihdr[8] = 8;
	ihdr[9] = 6;
	return Buffer.concat([
		Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]),
		chunk('IHDR', ihdr),
		chunk('IDAT', deflateSync(raw)),
		chunk('IEND', Buffer.alloc(0)),
	]);
}

function crc32(buf) {
	let c = ~0;
	for (const b of buf) {
		c ^= b;
		for (let k = 0; k < 8; k++) c = (c >>> 1) ^ (0xedb88320 & -(c & 1));
	}
	return ~c >>> 0;
}

const url = process.argv[2] ?? 'http://127.0.0.1:8765/';
const chrome = process.argv[3];
const outFile = process.argv[4] ?? 'results/bench.json';
if (!chrome) {
	console.error('usage: bench.mjs URL CHROME OUT.json');
	process.exit(1);
}

const views = ['doorway', 'thin-wall', 'bleed', 'corner', 'mover'];
const modes = ['baseline', 'probes', 'ssgi'];
const shotDir = join(dirname(outFile), 'screenshots');
mkdirSync(shotDir, { recursive: true });

const port = 9223;
const child = spawn(
	chrome,
	[
		`--remote-debugging-port=${port}`,
		'--headless=new',
		'--no-first-run',
		'--no-default-browser-check',
		'--enable-unsafe-webgpu',
		'--enable-features=Vulkan',
		'--use-angle=swiftshader',
		'--disable-gpu-sandbox',
		`--user-data-dir=/tmp/gi-compare-chrome`,
		'about:blank',
	],
	{ stdio: 'ignore' },
);

async function waitForDebugger() {
	for (let i = 0; i < 50; i++) {
		try {
			const res = await fetch(`http://127.0.0.1:${port}/json/version`);
			if (res.ok) return res.json();
		} catch {
			await delay(100);
		}
	}
	throw new Error('Chrome debugger did not start');
}

function cdp(ws, method, params = {}) {
	const id = cdp.next++;
	ws.send(JSON.stringify({ id, method, params }));
	return new Promise((resolve, reject) => {
		const onMessage = (event) => {
			const message = JSON.parse(event.data);
			if (message.id !== id) return;
			ws.removeEventListener('message', onMessage);
			if (message.error) reject(new Error(message.error.message));
			else resolve(message.result);
		};
		ws.addEventListener('message', onMessage);
	});
}
cdp.next = 1;

try {
	const version = await waitForDebugger();
	const ws = new WebSocket(version.webSocketDebuggerUrl);
	await new Promise((resolve, reject) => {
		ws.addEventListener('open', resolve);
		ws.addEventListener('error', reject);
	});
	const { targetId } = await cdp(ws, 'Target.createTarget', { url: 'about:blank' });
	const { sessionId } = await cdp(ws, 'Target.attachToTarget', { targetId, flatten: true });
	const send = (method, params = {}) => {
		const id = cdp.next++;
		ws.send(JSON.stringify({ id, method, params, sessionId }));
		return new Promise((resolve, reject) => {
			const onMessage = (event) => {
				const message = JSON.parse(event.data);
				if (message.id !== id) return;
				ws.removeEventListener('message', onMessage);
				if (message.error) reject(new Error(JSON.stringify(message.error)));
				else resolve(message.result);
			};
			ws.addEventListener('message', onMessage);
		});
	};
	await send('Page.enable');
	await send('Runtime.enable');
	await send('Emulation.setDeviceMetricsOverride', {
		width: 1280,
		height: 720,
		deviceScaleFactor: 1,
		mobile: false,
	});

	const report = { url, modes: {}, screenshots: [] };
	for (const mode of modes) {
		await send('Page.navigate', { url: `${url}?mode=${mode}&view=doorway` });
		await delay(2500);
		const samples = [];
		for (const view of views) {
			await send('Runtime.evaluate', {
				expression: `window.giCompare.setMode(${JSON.stringify(mode)}); window.giCompare.setViewpoint(${JSON.stringify(view)}); window.giCompare.setPlaying(false);`,
			});
			await delay(700);
			const { result } = await send('Runtime.evaluate', {
				expression: 'window.giCompare.status()',
				returnByValue: true,
			});
			const stats = JSON.parse(result.value);
			const pixels = await send('Runtime.evaluate', {
				expression: 'window.giCompare.readback()',
				awaitPromise: true,
				returnByValue: true,
			});
			if (pixels.exceptionDetails) {
				throw new Error(pixels.exceptionDetails.text + ' ' + (pixels.exceptionDetails.exception?.description ?? ''));
			}
			const raw = pixels.result.value;
			const bytes = Array.isArray(raw) ? Uint8Array.from(raw) : Uint8Array.from(Object.values(raw ?? {}));
			const width = bytes[0] | (bytes[1] << 8) | (bytes[2] << 16) | (bytes[3] << 24);
			const height = bytes[4] | (bytes[5] << 8) | (bytes[6] << 16) | (bytes[7] << 24);
			let lit = 0;
			for (let i = 8; i < bytes.length; i += 16) {
				if (bytes[i] | bytes[i + 1] | bytes[i + 2]) lit++;
			}
			samples.push({ view, lit, width, height, ...stats });
			const name = `${mode}-${view}.png`;
			writeFileSync(join(shotDir, name), png(width, height, bytes.subarray(8)));
			report.screenshots.push(name);
			const pageShot = await send('Page.captureScreenshot', { format: 'png' });
			writeFileSync(join(shotDir, `${mode}-${view}-page.png`), Buffer.from(pageShot.data, 'base64'));
		}
		report.modes[mode] = samples;
	}
	writeFileSync(outFile, JSON.stringify(report, null, 2));
	console.log(JSON.stringify(report.modes.baseline[0], null, 2));
	ws.close();
} finally {
	child.kill('SIGKILL');
}
