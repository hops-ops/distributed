import { habitatHeading, habitatShortcut, nextSolarHour, timeText } from './habitat-heading.ts';
import { HabitatSound } from './habitat-sound.ts';
import { exportConcept, generateConcept, type GeneratedConcept, type ConceptMetadata } from './concept.ts';
import { finishes } from './finishes.ts';
import { outlook, type Station } from './outlook.ts';
import type { ExpeditionInfo } from './expedition.ts';

// The first four phases belong to the borough protocol. All overrides are local.
const phases = ['storm', 'rain', 'clearing', 'clear', 'snow', 'fog', 'cloudy', 'drizzle', 'fair'];
const modes = ['live', 'clear', 'rain', 'storm', 'snow', 'clearing', 'fog', 'cloudy', 'drizzle', 'fair', 'front'];
const seasons = ['spring', 'summer', 'autumn', 'winter', 'live'];
const clouds = ['auto', 'anvil', 'lenticular', 'cloudStreets', 'spiral'];
const spectra = ['weather', 'harbor', 'windsea', 'squall'];
const label = (id: string) => id.replace(/([a-z])([A-Z])/g, '$1 $2').replace(/^./, c => c.toUpperCase());
function conditions(f: ExpeditionInfo) {
	if (f.rain > 0.08) {
		if (f.cold >= 0.65) return 'snow';
		if (f.cold >= 0.35) return 'sleet';
		return f.rain > 0.58 ? 'downpour' : f.rain > 0.25 ? 'rain' : 'drizzle';
	}
	if (Math.hypot(...f.wind) > 9) return 'high wind';
	return f.next < 26 ? 'gathering clouds' : 'fair';
}

function forecast(f: ExpeditionInfo) {
	const wind = Math.round(Math.hypot(...f.wind));
	const season = label(seasons[Math.floor(f.year * 4) % 4]);
	const peak = f.cold > 0.65 ? 'snow peak' : 'rain peak';
	return season + ' · ' + conditions(f) + ' · ' + wind + ' m/s · ' + peak + ' in ' + Math.ceil(f.next) + ' s';
}
type Planting = [id: string, title: string, aquatic: boolean, species: number];

export interface HabitatRenderer extends Station {
	setClouds(formation: number): void;
	setConcept(metadata: string, side: number, packed: Uint8Array): void;
	worldMode(forecast: number, seasonal: boolean, roots: boolean): void;
	setReducedMotion(reduced: boolean): void;
	setDaylight(hour: number, season: number, scale: number, flashes: boolean): void;
	solarHour(): number;
	setPlanting(id: string): boolean;
	plantingCatalog(): string;
	setOcean(profile: number, foam: number, lifetime: number, wash: number, drainage: number): void;
	oceanCompute(): boolean;
	fireCatalog(): string;
	setFire(id: string, palette: string, lit: boolean): boolean;
	setFinish(tag: string, side: number, packed: Uint8Array): void;
	soundFrame(): Float32Array;
}

function options(select: HTMLSelectElement, choices: string[], wanted: string | null, fallback: string) {
	for (const choice of choices) select.add(new Option(label(choice), choice));
	select.value = wanted && choices.includes(wanted) ? wanted : fallback;
}

export function habitatHud(params: URLSearchParams, signal: AbortSignal) {
	const heading = habitatHeading(signal);
	const { compass, button, clock } = heading;
	const panel = document.createElement('section');
	panel.id = 'habitat-controls';
	panel.setAttribute('aria-label', 'World controls');
	panel.hidden = true;
	panel.innerHTML = `
		<div class="habitat-headline"><span>World controls</span><button type="button" aria-label="Close world controls">×</button></div>
		<div role="tablist" aria-label="World settings">
			<button id="sky-tab" role="tab" aria-controls="sky-options" type="button">Sky &amp; sea</button>
			<button id="land-tab" role="tab" aria-controls="land-options" type="button">Land</button>
			<button id="play-tab" role="tab" aria-controls="play-options" type="button">Play &amp; sound</button>
		</div>
		<section role="tabpanel" id="sky-options" aria-labelledby="sky-tab">
			<div class="habitat-forecast" hidden>
				<strong>Live conditions</strong>
				<span></span>
				<small>This forecast stays live during local previews.</small>
			</div>
			<label>Sun <output></output><input id="habitat-hour" type="range" min="0" max="23.9833333333" step="0.0166666667"></label>
			<div class="habitat-row">
				<label>Clock<select name="rate"><option value="0">Still</option><option value="60">24 minutes</option><option value="360">4 minutes</option><option value="1440">1 minute</option></select></label>
				<label>Season<select name="season"></select></label>
			</div>
			<div class="habitat-row">
				<label>Weather<select name="weather"></select></label>
				<label>Waves<select name="sea"></select></label>
			</div>
			<label>Cloud formation<select name="clouds"></select></label>
			<details class="habitat-shore"><summary>Shoreline</summary>
				<label>Foam<input name="foam" type="range" min="0.05" max="3" step="0.05"></label>
				<label>Retention<input name="lifetime" type="range" min="0.05" max="3" step="0.05"></label>
				<label>Wash-off<input name="wash" type="range" min="0.05" max="3" step="0.05"></label>
				<label>Drainage<input name="drainage" type="range" min="0.05" max="3" step="0.05"></label>
			</details>
		</section>
		<section role="tabpanel" id="land-options" aria-labelledby="land-tab">
			<label>Planting<select name="plants"><option value="auto">Local climate</option></select></label>
			<label>Masonry<select name="finish"><option value="auto">Regional stone</option></select></label>
			<span class="habitat-note" role="status" id="habitat-finish-status"></span>
			<details class="habitat-concept concept">
				<summary>Build from a reference image</summary>
				<div class="concept-panel">
					<span class="habitat-note">Choose a front view to shape the roofs, windows and materials. Your image stays on this device.</span>
					<input type="file" name="concept" aria-label="Choose a facade image" accept="image/jpeg,image/png">
					<output class="concept-report" role="status"></output>
					<button class="concept-export" type="button" hidden>Export building (.glb)</button>
					<button class="concept-remove" type="button" hidden>Restore regional buildings</button>
				</div>
			</details>
			<label class="habitat-flash"><input type="checkbox" name="roots"> Show a cutaway of garden roots</label>
			<div class="habitat-row">
				<label>Fire<select name="fire"></select></label>
				<label>Flame<select name="palette"></select></label>
			</div>
			<span class="habitat-note">These settings change your view. Fire spread and harvests stay shared.</span>
		</section>
		<section role="tabpanel" id="play-options" aria-labelledby="play-tab">
			<label class="habitat-flash"><input type="checkbox" name="explore"> Explore quietly until I attack</label>
			<span class="habitat-note">Attacks draw monsters for five seconds. Fire and other hazards still hurt.</span>
			<label class="habitat-flash"><input type="checkbox" name="flashes"> Lightning flashes</label>
			<div class="habitat-row">
				<label class="habitat-flash"><input type="checkbox" name="sound"> Sound</label>
				<label class="habitat-volume">Volume<input type="range" name="volume" min="0" max="1" step=".01" value=".62"></label>
			</div>
			<span class="habitat-note" role="status" id="habitat-audio-status"></span>
			<dl class="field-keys">
				<dt>F</dt><dd>Harvest, craft, douse fire or use a skiff</dd>
				<dt>X</dt><dd>Hold to dive, release to surface</dd>
				<dt>E</dt><dd>Dash or break thin ice</dd>
				<dt>L</dt><dd>Point to the next local landmark</dd>
				<dt>M</dt><dd>Chart water routes and ice</dd>
				<dt>H</dt><dd>Hide the interface</dd>
			</dl>
		</section>
		<footer><a href="/">← World atlas</a><button type="button">Reset</button></footer>`;
	const tabs = [...panel.querySelectorAll<HTMLButtonElement>('[role=tab]')];
	const sections = tabs.map(tab => panel.querySelector<HTMLElement>('#' + tab.getAttribute('aria-controls'))!);
	function selectSection(index: number) {
		for (const [i, tab] of tabs.entries()) {
			tab.setAttribute('aria-selected', String(index === i));
			tab.tabIndex = index === i ? 0 : -1;
			sections[i].hidden = i !== index;
		}
	}
	for (const [i, tab] of tabs.entries()) {
		tab.onclick = () => {
			selectSection(i);
			tab.blur();
		};
		tab.onkeydown = (e) => {
			if (!['ArrowRight', 'ArrowLeft', 'Home', 'End'].includes(e.key)) return;
			e.preventDefault();
			const delta = e.key === 'ArrowRight' ? 1 : -1;
			const index = e.key === 'Home' ? 0 : e.key === 'End' ? tabs.length - 1 : (i + delta + tabs.length) % tabs.length;
			selectSection(index);
			tabs[index].focus();
		};
	}
	const requested = params.get('panel');
	const defaultPanel = params.get('find') === 'home' || params.get('roots') === '1' ? 'land' : 'sky';
	const start = tabs.findIndex(t => t.id === (requested ?? defaultPanel) + '-tab');
	selectSection(Math.max(0, start));
	const select = (name: string) => panel.querySelector<HTMLSelectElement>(`[name="${name}"]`)!;
	const rate = select('rate');
	const season = select('season');
	const station = panel.querySelector<HTMLElement>('.habitat-forecast')!;
	const observations = station.querySelector('span')!;
	const previewNote = station.querySelector('small')!;
	const chart = outlook(station, signal);
	let lastInfo: ExpeditionInfo | undefined;
	const weather = select('weather');
	const formation = select('clouds');
	const sea = select('sea');
	const plants = select('plants');
	const fuel = select('fire');
	const palette = select('palette');
	const finish = select('finish');
	const library = finishes(finish, panel.querySelector<HTMLElement>('#habitat-finish-status')!, params.get('finish'), signal, id => {
		const url = new URL(location.href);
		if (id === 'auto') url.searchParams.delete('finish');
		else url.searchParams.set('finish', id);
		history.replaceState(history.state, '', url);
	});
	const sound = new HabitatSound(signal);
	const audio = panel.querySelector<HTMLInputElement>('[name="sound"]')!;
	const volume = panel.querySelector<HTMLInputElement>('[name="volume"]')!;
	const soundStatus = panel.querySelector<HTMLElement>('#habitat-audio-status')!;
	sound.volume(volume.valueAsNumber);
	audio.addEventListener('change', async () => {
		if (!audio.checked) {
			sound.stop();
			soundStatus.textContent = '';
			return;
		}
		soundStatus.textContent = 'Starting environmental audio…';
		try {
			await sound.start();
			soundStatus.textContent = '';
		} catch {
			audio.checked = false;
			soundStatus.textContent = 'Sound unavailable on this device.';
		}
	});
	volume.addEventListener('input', () => sound.volume(volume.valueAsNumber));
	const sun = panel.querySelector<HTMLInputElement>('#habitat-hour')!;
	const flashes = panel.querySelector<HTMLInputElement>('[name="flashes"]')!;
	const output = panel.querySelector('#sky-options output')!;
	const shore = [...panel.querySelectorAll<HTMLInputElement>('.habitat-shore input[type=range]')];
	const roots = panel.querySelector<HTMLInputElement>('[name=roots]')!;
	roots.checked = params.get('roots') === '1';
	const explore = panel.querySelector<HTMLInputElement>('[name=explore]')!;
	explore.checked = params.get('explore') !== '0';
	const source = panel.querySelector<HTMLInputElement>('[name=concept]')!;
	const report = panel.querySelector<HTMLOutputElement>('.concept-report')!;
	const clear = panel.querySelector<HTMLButtonElement>('.concept-remove')!;
	const exportBuilding = panel.querySelector<HTMLButtonElement>('.concept-export')!;
	let image: GeneratedConcept | undefined;
	let job: AbortController | undefined;
	let exporting: AbortController | undefined;
	const stopExport = () => {
		exporting?.abort();
		exporting = undefined;
		exportBuilding.disabled = false;
	};
	exportBuilding.onclick = async () => {
		const reference = image;
		if (!reference || exporting) return;
		const running = new AbortController();
		exporting = running;
		exportBuilding.disabled = true;
		report.value = 'Preparing building GLB…';
		try {
			const bytes = await exportConcept(reference, running.signal);
			if (running.signal.aborted || exporting !== running || image !== reference) return;
			const data = JSON.parse(reference.metadata) as ConceptMetadata;
			const url = URL.createObjectURL(new Blob([bytes.slice().buffer], { type: 'model/gltf-binary' }));
			const link = document.createElement('a');
			link.href = url;
			link.download = 'mobpit-' + data.style.roof + '-building.glb';
			document.body.append(link);
			link.click();
			link.remove();
			setTimeout(() => URL.revokeObjectURL(url), 1000);
			report.value = data.summary + ' Building exported.';
		} catch (error) {
			if (!running.signal.aborted) report.value = error instanceof Error ? error.message : 'Building export failed.';
		} finally {
			if (exporting === running) {
				exporting = undefined;
				exportBuilding.disabled = false;
			}
		}
	};
	const removeImage = (reapply = true) => {
		job?.abort();
		job = undefined;
		stopExport();
		if (image) {
			// Clear the authored geometry before a regular material is
			// applied. The catalog resumes its independently selected recipe.
			renderer?.setConcept('', 0, new Uint8Array());
			image = undefined;
			library.resume(reapply);
		}
		source.value = '';
		report.value = '';
		clear.hidden = true;
		exportBuilding.hidden = true;
	};
	clear.onclick = () => removeImage();
	// The capture listener runs before the catalog's own input handler.
	// Selecting ordinary masonry cancels a pending import or clears an
	// active concept, then lets the requested catalog material take over.
	finish.addEventListener('input', () => {
		if (image || job) removeImage(false);
	}, { capture: true, signal });
	source.addEventListener('change', async () => {
		const file = source.files?.[0];
		if (!file) return;
		job?.abort();
		stopExport();
		const running = new AbortController();
		job = running;
		report.value = 'Reading the facade and baking materials…';
		clear.hidden = false;
		try {
			const result = await generateConcept(file, finish.value, running.signal);
			if (running.signal.aborted || job !== running) return;
			const data = JSON.parse(result.metadata) as ConceptMetadata;
			// Stop catalog traffic before atomically replacing geometry and
			// material; this also persists through a device remount.
			library.suspend();
			try {
				renderer?.setConcept(result.metadata, result.side, result.packed);
			} catch (error) {
				if (!image) library.resume();
				throw error;
			}
			image = result;
			exportBuilding.hidden = false;
			report.value = data.summary;
		} catch (error) {
			if (!running.signal.aborted) {
				report.value = error instanceof Error ? error.message : 'This image could not be processed.';
			}
		} finally {
			if (job === running) job = undefined;
		}
	}, { signal });
	signal.addEventListener('abort', () => { job?.abort(); stopExport(); }, { once:true });
	const motion = window.matchMedia('(prefers-reduced-motion: reduce)');
	const hour = Number(params.get('hour') ?? '17.95');
	options(season, seasons, params.get('season'), 'live');
	options(weather, modes, params.get('weather'), 'live');
	options(formation, clouds, params.get('clouds'), 'auto');
	options(sea, spectra, params.get('sea'), 'weather');
	sun.valueAsNumber = Number.isFinite(hour) && hour >= 0 && hour < 24 ? hour : 17.95;
	rate.value = params.get('rate') ?? '0';
	if (!rate.value) rate.value = '0';
	for (const control of shore) {
		const value = Number(params.get(control.name) ?? '1');
		control.valueAsNumber = Number.isFinite(value) ? value : 1;
	}
	flashes.checked = !motion.matches && params.get('flashes') !== '0';
	flashes.disabled = motion.matches;
	motion.addEventListener('change', () => {
		flashes.disabled = motion.matches;
		if (motion.matches) flashes.checked = false;
		apply();
	}, { signal });
	document.body.append(panel);
	let renderer: HabitatRenderer | undefined;
	let populated = false;
	let mode = weather.selectedIndex;
	let hidden = false;

	function show(on: boolean) {
		if (on && document.pointerLockElement) document.exitPointerLock();
		panel.hidden = !on;
		compass.setAttribute('aria-expanded', String(on));
		compass.blur();
	}
	function hide(value: boolean) {
		hidden = value;
		if (value) show(false);
		document.body.classList.toggle('habitat-hidden', value);
	}
	function display(hour: number) {
		const text = timeText(hour);
		if (clock.textContent === text) return;
		clock.textContent = text;
		output.textContent = text;
		sun.setAttribute('aria-valuetext', text);
	}
	function apply() {
		mode = weather.selectedIndex;
		display(sun.valueAsNumber);
		renderer?.setReducedMotion(motion.matches);
		renderer?.setClouds(formation.selectedIndex);
		renderer?.worldMode(weather.value === 'live' ? 1 : weather.value === 'front' ? 2 : 0, season.value === 'live', roots.checked);
		renderer?.setDaylight(sun.valueAsNumber, season.value === 'live' ? .25 : season.selectedIndex / 4, Number(rate.value), flashes.checked && !motion.matches);
		renderer?.setOcean(sea.selectedIndex - 1, ...shore.map(control => control.valueAsNumber) as [number, number, number, number]);
		renderer?.setPlanting(plants.value);
		renderer?.setFire(fuel.value === 'off' ? 'brazier' : fuel.value, palette.value, fuel.value !== 'off');
	}
	function remember() {
		const url = new URL(location.href);
		const values = { explore: explore.checked ? '1' : '0', roots: roots.checked ? '1' : '0', hour: String(+sun.valueAsNumber.toFixed(4)), flashes: flashes.checked ? '1' : '0' };
		for (const [key, value] of Object.entries(values)) url.searchParams.set(key, value);
		for (const control of [rate, season, weather, formation, sea, plants, finish, fuel, palette, ...shore]) url.searchParams.set(control.name, control.value);
		history.replaceState(history.state, '', url);
	}
	function cycle() {
		weather.selectedIndex = (mode + 1) % modes.length;
		apply();
		remember();
		button.blur();
	}
	function nextHour() {
		sun.valueAsNumber = nextSolarHour(sun.valueAsNumber);
		rate.value = '0';
		apply();
		remember();
		clock.blur();
	}
	compass.onclick = () => show(panel.hidden);
	button.onclick = cycle;
	clock.onclick = nextHour;
	panel.querySelector('button')!.onclick = () => show(false);
	panel.querySelector<HTMLButtonElement>('footer button')!.onclick = () => {
		chart.reset();
		sun.valueAsNumber = 17.95;
		rate.value = '0';
		season.value = 'live';
		roots.checked = false;
		explore.checked = true;
		removeImage(false);
		weather.value = 'live';
		formation.value = 'auto';
		sea.value = 'weather';
		plants.value = 'auto';
		fuel.value = 'brazier';
		palette.value = 'auto';
		library.reset();
		audio.checked = false;
		sound.stop();
		volume.value = '0.62';
		sound.volume(volume.valueAsNumber);
		soundStatus.textContent = '';
		for (const control of shore) control.value = '1';
		flashes.checked = !motion.matches;
		apply();
		remember();
	};
	panel.addEventListener('input', (event) => {
		if (event.target === chart.input || event.target === audio || event.target === volume || event.target === finish || event.target === source) return;
		if (event.target === sun) rate.value = '0';
		apply();
	});
	panel.addEventListener('change', (event) => {
		if (event.target instanceof HTMLSelectElement) event.target.blur();
		if (event.target !== chart.input && event.target !== volume && event.target !== audio && event.target !== source) remember();
	});
	panel.addEventListener('keydown', (e) => {
		if (e.key === 'Tab') return;
		e.stopPropagation();
		if (e.repeat || e.altKey || e.metaKey || e.ctrlKey || e.target instanceof HTMLSelectElement) return;
		const key = e.key.toLowerCase();
		if (key === 'escape' || key === 'b') show(false);
		if (key === 'h') hide(true);
	});
	window.addEventListener('keydown', (e) => {
		if (!habitatShortcut(e)) return;
		switch (e.key.toLowerCase()) {
			case 't': cycle(); break;
			case 'y': nextHour(); break;
			case 'b': hide(false); show(panel.hidden); break;
			case 'h': hide(!hidden); break;
			case 'escape': show(false); break;
		}
	}, { signal });
	signal.addEventListener('abort', () => {
		panel.remove();
		document.body.classList.remove('habitat-play', 'habitat-hidden');
	}, { once: true });
	return {
		detach() {
			library.detach();
			renderer = undefined;
		},
		debug(on: boolean) {
			if (on) { hide(false); show(false); }
			document.body.classList.toggle('habitat-play', !on);
		},
		room: heading.room,
		exploring: () => explore.checked,
		weather(live: number, view: HabitatRenderer, info?: ExpeditionInfo) {
			if (renderer !== view) {
				if (!populated) {
					populated = true;
					const [sources, colors] = JSON.parse(view.fireCatalog()) as [string[], string[]];
					const hearths = ['brazier', 'barrel', 'campfire', 'forge', 'sconce', 'torch'];
					options(fuel, [...hearths.filter(id => sources.includes(id)), 'off'], params.get('fire'), 'brazier');
					options(palette, ['auto', ...colors], params.get('palette'), 'auto');
					const catalog = JSON.parse(view.plantingCatalog()) as Planting[];
					for (const aquatic of [false, true]) {
						const group = document.createElement('optgroup');
						group.label = aquatic ? 'Water' : 'Land';
						for (const [id, name] of catalog.filter(entry => entry[2] === aquatic).sort((a, b) => a[1].localeCompare(b[1]))) {
							group.append(new Option(label(name), id));
						}
						plants.append(group);
					}
					const wanted = params.get('plants');
					if (wanted && catalog.some(row => row[0] === wanted)) plants.value = wanted;
					hide(params.get('hud') === '0');
					if (!hidden && params.get('controls') === '1') show(true);
				}
				renderer = view;
				library.attach(view);
				if (image) view.setConcept(image.metadata, image.side, image.packed);
				apply();
			}
			sound.update(view);
			if (rate.value !== '0') {
				const now = view.solarHour();
				sun.valueAsNumber = now;
				display(now);
			}
			const phase = mode === 0 ? live : weather.value === 'front' ? 0 : phases.indexOf(modes[mode]);
			if (info?.epoch && !panel.hidden && !sections[0].hidden && info !== lastInfo) {
				const text = forecast(info);
				chart.update(view, info.epoch);
				if (text !== observations.textContent) observations.textContent = text;
				station.hidden = false;
				previewNote.hidden = mode === 0 && season.value === 'live';
				lastInfo = info;
			}
			const sky = mode === 0 ? (info?.epoch ? conditions(info) : 'weather') : weather.value === 'front' ? 'front' : phases[phase]!;
			heading.weather(sky, mode === 0);
			return phase;
		}
	};
}
