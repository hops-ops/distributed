const canvas = document.getElementById('stage');
const status = document.getElementById('status');
const note = document.getElementById('note');
const solsticeCard = document.getElementById('solstice-card');

if (!(canvas instanceof HTMLCanvasElement) || status === null) {
	throw new Error('missing canvas');
}

const glue = await import('./pkg/gi_compare.js');
await glue.default();
const app = await glue.CompareApp.mount(canvas);
window.giCompare = app;

const params = new URLSearchParams(location.search);
if (params.get('mode')) {
	app.setMode(params.get('mode'));
}
if (params.get('view')) {
	app.setViewpoint(params.get('view'));
	app.setPlaying(false);
}

function setActive(selector, attr, value) {
	for (const button of document.querySelectorAll(selector)) {
		button.classList.toggle('active', button.getAttribute(attr) === value);
	}
}

for (const button of document.querySelectorAll('[data-mode]')) {
	button.addEventListener('click', () => {
		const mode = button.getAttribute('data-mode');
		if (mode === 'solstice') {
			solsticeCard.hidden = false;
			setActive('[data-mode]', 'data-mode', 'solstice');
			status.textContent = 'Solstice stays on its own viewer. This canvas is unchanged.';
			return;
		}
		solsticeCard.hidden = true;
		app.setMode(mode);
		setActive('[data-mode]', 'data-mode', mode);
	});
}

for (const button of document.querySelectorAll('[data-view]')) {
	button.addEventListener('click', () => {
		const view = button.getAttribute('data-view') ?? '';
		app.setViewpoint(view);
		app.setPlaying(view === '');
		document.getElementById('play').textContent = view === '' ? 'Pause' : 'Play path';
		setActive('[data-view]', 'data-view', view);
	});
}

document.getElementById('play').addEventListener('click', (event) => {
	const playing = event.currentTarget.textContent !== 'Pause';
	app.setPlaying(playing);
	if (playing) {
		app.setViewpoint('');
		setActive('[data-view]', 'data-view', '');
	}
	event.currentTarget.textContent = playing ? 'Pause' : 'Play path';
});

document.getElementById('rebake').addEventListener('click', () => {
	app.bake();
});

let adapterLabel = '';
navigator.gpu?.requestAdapter().then(async (adapter) => {
	const info = adapter?.info ?? (adapter?.requestAdapterInfo ? await adapter.requestAdapterInfo() : null);
	if (info) {
		adapterLabel = [info.vendor, info.architecture, info.description, info.device].filter(Boolean).join(' · ');
	}
});

function paint(stats) {
	document.getElementById('adapter').textContent = adapterLabel || stats.adapter;
	document.getElementById('device').textContent = stats.deviceType + (stats.software ? ' · software' : '');
	document.getElementById('cpu').textContent = `${stats.cpuMs.toFixed(2)} ms`;
	document.getElementById('gpu').textContent = stats.gpuMs > 0 ? `${stats.gpuMs.toFixed(2)} ms` : 'n/a';
	document.getElementById('bake').textContent = stats.bakeMs > 0 ? `${stats.bakeMs.toFixed(1)} ms` : 'not baked';
	document.getElementById('memory').textContent = `${(stats.memoryBytes / (1024 * 1024)).toFixed(2)} MiB`;
	const name = adapterLabel || stats.adapter;
	const software = stats.software || /swiftshader|llvmpipe|software/i.test(name);
	if (software) {
		note.textContent =
			`Adapter ${name} is software or unclassified. These timings are not real GPU performance.`;
	} else {
		note.textContent = `Timings name this adapter: ${name}.`;
	}
}

let last = performance.now();
let gpuStart = 0;
const frame = (now) => {
	const dt = now - last;
	last = now;
	try {
		gpuStart = performance.now();
		app.render(dt);
		const stats = JSON.parse(app.status());
		paint(stats);
		status.textContent = `${stats.mode} · frame ${stats.frames}`;
		if (navigator.gpu) {
			navigator.gpu.requestAdapter().then((adapter) => adapter?.requestDevice()).then((device) => {
				device?.queue.onSubmittedWorkDone().then(() => {
					app.setGpuMs(performance.now() - gpuStart);
				});
			}).catch(() => {});
		}
	} catch (error) {
		status.textContent = String(error);
		console.error(error);
		return;
	}
	requestAnimationFrame(frame);
};
requestAnimationFrame(frame);
