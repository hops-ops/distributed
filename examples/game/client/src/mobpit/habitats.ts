import { habitatHeading, habitatShortcut, nextSolarHour, timeText } from './habitat-heading.ts';
import { HabitatSound } from './habitat-sound.ts';
import { finishes } from './finishes.ts';

// The first four phases belong to the borough protocol. All overrides are local.
const phases = ['storm', 'rain', 'clearing', 'clear', 'snow', 'fog', 'cloudy', 'drizzle', 'fair'];
const modes = ['live', 'clear', 'rain', 'storm', 'snow', 'clearing', 'fog', 'cloudy', 'drizzle', 'fair'];
const seasons = ['spring', 'summer', 'autumn', 'winter'];
const spectra = ['weather', 'harbor', 'windsea', 'squall'];
const label = (id: string) => id.replace(/([a-z])([A-Z])/g, '$1 $2').replace(/^./, c => c.toUpperCase());
type Planting = [id: string, title: string, aquatic: boolean, species: number];

export interface HabitatRenderer {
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
		<div class="habitat-headline"><span>Local world</span><button type="button" aria-label="Close world controls">×</button></div>
		<label>Sun <output></output><input id="habitat-hour" type="range" min="0" max="23.9833333333" step="0.0166666667"></label>
		<div class="habitat-row">
			<label>Clock<select name="rate"><option value="0">Still</option><option value="60">24 minutes</option><option value="360">4 minutes</option><option value="1440">1 minute</option></select></label>
			<label>Season<select name="season"></select></label>
		</div>
		<div class="habitat-row">
			<label>Weather<select name="weather"></select></label>
			<label>Waves<select name="sea"></select></label>
		</div>
		<label>Planting<select name="plants"><option value="auto">Local climate</option></select></label>
		<label>Masonry<select name="finish"><option value="auto">Regional stone</option></select></label>
		<span class="habitat-note" role="status" id="habitat-finish-status"></span>
		<div class="habitat-row">
			<label>Fire<select name="fire"></select></label>
			<label>Flame<select name="palette"></select></label>
		</div>
		<details class="habitat-shore"><summary>Shoreline</summary>
			<label>Foam<input name="foam" type="range" min="0.05" max="3" step="0.05"></label>
			<label>Retention<input name="lifetime" type="range" min="0.05" max="3" step="0.05"></label>
			<label>Wash-off<input name="wash" type="range" min="0.05" max="3" step="0.05"></label>
			<label>Drainage<input name="drainage" type="range" min="0.05" max="3" step="0.05"></label>
		</details>
		<label class="habitat-flash"><input type="checkbox" name="flashes"> Lightning flashes</label>
		<div class="habitat-row">
			<label class="habitat-flash"><input type="checkbox" name="sound"> Sound</label>
			<label class="habitat-volume">Volume<input type="range" name="volume" min="0" max="1" step=".01" value=".62"></label>
		</div>
		<span class="habitat-note" role="status" id="habitat-audio-status"></span>
		<footer><span>H &nbsp; Hide interface</span><button type="button">Reset</button></footer>`;
	const select = (name: string) => panel.querySelector<HTMLSelectElement>(`[name="${name}"]`)!;
	const rate = select('rate');
	const season = select('season');
	const weather = select('weather');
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
	const output = panel.querySelector('output')!;
	const shore = [...panel.querySelectorAll<HTMLInputElement>('.habitat-shore input')];
	const motion = window.matchMedia('(prefers-reduced-motion: reduce)');
	const hour = Number(params.get('hour') ?? '17.95');
	options(season, seasons, params.get('season'), 'summer');
	options(weather, modes, params.get('weather'), 'live');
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
		renderer?.setDaylight(sun.valueAsNumber, season.selectedIndex / 4, Number(rate.value), flashes.checked && !motion.matches);
		renderer?.setOcean(sea.selectedIndex - 1, ...shore.map(control => control.valueAsNumber) as [number, number, number, number]);
		renderer?.setPlanting(plants.value);
		renderer?.setFire(fuel.value === 'off' ? 'brazier' : fuel.value, palette.value, fuel.value !== 'off');
	}
	function remember() {
		const url = new URL(location.href);
		const values = { hour: String(+sun.valueAsNumber.toFixed(4)), flashes: flashes.checked ? '1' : '0' };
		for (const [key, value] of Object.entries(values)) url.searchParams.set(key, value);
		for (const control of [rate, season, weather, sea, plants, finish, fuel, palette, ...shore]) url.searchParams.set(control.name, control.value);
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
		sun.valueAsNumber = 17.95;
		rate.value = '0';
		season.value = 'summer';
		weather.value = 'live';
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
		if (event.target === audio || event.target === volume || event.target === finish) return;
		if (event.target === sun) rate.value = '0';
		apply();
	});
	panel.addEventListener('change', (event) => {
		if (event.target instanceof HTMLSelectElement) event.target.blur();
		if (event.target !== volume && event.target !== audio) remember();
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
		weather(live: number, view: HabitatRenderer) {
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
				apply();
			}
			sound.update(view);
			if (rate.value !== '0') {
				const now = view.solarHour();
				sun.valueAsNumber = now;
				display(now);
			}
			const phase = mode === 0 ? live : phases.indexOf(modes[mode]);
			heading.weather(phases[phase]!, mode === 0);
			return phase;
		}
	};
}
