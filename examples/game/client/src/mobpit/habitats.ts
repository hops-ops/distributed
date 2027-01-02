import { sceneLinks } from './launch.ts';
import { habitatHeading, habitatShortcut, nextSolarHour, timeText } from './habitat-heading.ts';
import { guestAirfield } from './flight/navigation.ts';
import { seasons, weatherModes, weatherPhases as phases } from './sky-settings.ts';
import { HabitatSound } from './habitat-sound.ts';
import { conceptControls } from './concept-controls.ts';
import { regionControls, type RegionRenderer } from './region-controls.ts';
import { finishes } from './finishes.ts';
import { outlook, type Station } from './outlook.ts';
import { cloudControls, type CloudRenderer } from './cloud-controls.ts';
import type { ExpeditionInfo } from './expedition.ts';

const modes = [...weatherModes, 'front'];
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

export interface HabitatRenderer extends Station, RegionRenderer, CloudRenderer {
	setConcept(metadata: string, side: number, packed: Uint8Array): void;
	worldMode(forecast: number, seasonal: boolean, roots: boolean): void;
	setReducedMotion(reduced: boolean): void;
	setDaylight(hour: number, season: number, scale: number, flashes: boolean): void;
	solarHour(): number;
	setGrass?(quality: number, height: number, wind: number, interaction: boolean, form: number): void;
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

export function habitatHud(params: URLSearchParams, signal: AbortSignal, markHome: () => void, browseSeeds: () => void, signedIn = false, chooseCamera?: (preset: string) => void) {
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
				<small>Local previews leave water, fire and ice on the shared clock. <button type="button">Use live weather</button></small>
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
			<details class="habitat-clouds"></details>
			<details class="habitat-shore"><summary>Shoreline</summary>
				<label>Foam<input name="foam" type="range" min="0.05" max="3" step="0.05"></label>
				<label>Retention<input name="lifetime" type="range" min="0.05" max="3" step="0.05"></label>
				<label>Wash-off<input name="wash" type="range" min="0.05" max="3" step="0.05"></label>
				<label>Drainage<input name="drainage" type="range" min="0.05" max="3" step="0.05"></label>
			</details>
		</section>
		<section role="tabpanel" id="land-options" aria-labelledby="land-tab">
			<label>Planting<select name="plants"><option value="auto">Local climate</option></select></label>
			<details class="habitat-grass" hidden>
				<summary>Grass fields <span class="grass-quality"></span></summary>
				<div class="grass-editor">
					<div class="grass-selects">
						<label>Density<select name="grass"><option value="off">Off</option><option value="low">Low</option><option value="normal">Normal</option><option value="lush">Lush</option></select></label>
						<label>Variety<select name="grassForm"><option value="local">Local mix</option><option value="rye">Meadow rye</option><option value="fescue">Fine fescue</option><option value="oat">Woodland oats</option></select></label>
					</div>
					<div class="grass-sliders">
						<label>Height <output for="grass-height"></output><input id="grass-height" name="grassHeight" type="range" min=".5" max="1.6" step=".05"></label>
						<label>Wind <output for="grass-wind"></output><input id="grass-wind" name="grassWind" type="range" min="0" max="2" step=".05"></label>
					</div>
					<label class="habitat-flash"><input type="checkbox" name="grassTouch"> Bend around passing characters</label>
				</div>
			</details>
			<button class="habitat-seeds" type="button" aria-haspopup="dialog">Browse seeds · I</button>
			<details class="habitat-concept region">
				<summary>Landscape materials from an image</summary>
				<div class="concept-panel region-panel"></div>
			</details>
			<label>Masonry<select name="finish"><option value="auto">Regional stone</option></select></label>
			<span class="habitat-note" role="status" id="habitat-finish-status"></span>
			<details class="habitat-concept concept">
				<summary>Build from a reference image</summary>
				<div class="concept-panel">
					<span class="habitat-note">Choose a front view to shape the roofs, windows and materials. Your image stays on this device.</span>
					<input type="file" name="concept" aria-label="Choose a facade image" accept="image/jpeg,image/png">
					<output class="concept-report" role="status"></output>
					<button class="concept-cancel" type="button" hidden>Cancel import</button>
					<div class="concept-editor" hidden>
						<div class="concept-source"><span class="concept-filename"></span><span class="concept-confidence"></span></div>
						<figure class="concept-preview">
							<canvas role="img" aria-label="Reference facade"></canvas>
							<figcaption><label><input type="checkbox" name="concept-guides" checked> Measured evidence</label><span><i></i>Roof <i></i>Sample <i></i>Bays</span></figcaption>
						</figure>
						<div class="concept-choices">
							<label>Roof<select name="concept-roof" aria-label="Roof"></select></label>
							<label>Storeys<select name="concept-storeys" aria-label="Storeys"></select></label>
							<label>Window bays<select name="concept-bays" aria-label="Window bays"></select></label>
							<label>Columns<select name="concept-columns" aria-label="Columns"></select></label>
						</div>
						<div class="concept-roof-rise"><label for="concept-rise">Roof rise <output></output></label><input id="concept-rise" name="concept-rise" type="range" min="0.03" max="1.5" step="0.01" aria-label="Roof rise"></div>
						<label class="concept-material">Facade material<select name="concept-material" aria-label="Facade material"></select></label>
						<small class="concept-state" role="status"></small>
						<div class="concept-site" hidden></div>
						<div class="concept-actions"><button class="concept-apply" type="button">Apply building</button><button class="concept-inferred" type="button">Reset inferred values</button></div>
					</div>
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
			<label>Camera<select name="camera"><option value="exploration">Exploration</option><option value="combat">Combat</option><option value="overview">Overview</option></select></label>
			<label class="habitat-flash"><input type="checkbox" name="explore"> Explore quietly until I attack</label>
			<span class="habitat-note">Attacks draw monsters for five seconds. Fire and other hazards still hurt.</span>
			<label class="habitat-flash"><input type="checkbox" name="flashes"> Lightning flashes</label>
			<div class="habitat-row">
				<label class="habitat-flash"><input type="checkbox" name="sound"> Sound</label>
				<label class="habitat-volume">Volume<input type="range" name="volume" min="0" max="1" step=".01" value=".62"></label>
			</div>
			<span class="habitat-note" role="status" id="habitat-audio-status"></span>
			<dl class="field-keys">
				<dt>U</dt><dd>Customize your character and equip earned gear</dd>
				<dt>7 / 8</dt><dd>Cycle companions or use their ability</dd>
				<dt>9 / 0</dt><dd>Choose a pet or focus the camera on your dog, cat or goat</dd>
				<dt>−</dt><dd>Change your dog, cat or goat’s coat</dd>
				<dt>D-pad</dt><dd>With firearms holstered, left and right cycle pets, up uses the ability, down toggles the close camera</dd>
				<dt>Tab</dt><dd>Tap to focus a nearby pedestrian or release focus. Hold for the weapon wheel, point with the mouse and let go. The mouse wheel goes through a sector. On a controller, hold LB / L1, point with the right stick and use the D-pad.</dd>
				<dt>W W</dt><dd>Tap twice and hold to sprint. On a controller, click the left stick (L3).</dd>
				<dt>Space</dt><dd>Hold for a three-strike fist or sword combo</dd>
				<dt>Z</dt><dd>Blast the ground five metres ahead or use the first-person crosshair (V). On a controller, hold LB / L1 and take it from the wheel.</dd>
				<dt>Shift + Z</dt><dd>Set off a demolition charge there. It takes a few to bring down a temple or a castle. In first person (V) it goes off where you look, up to 22 metres away. On a controller, hold LT and press up on the D-pad.</dd>
				<dt>Shift + X</dt><dd>Dig a tunnel with weapons holstered, or take it from the wheel (LB / L1). Start on dry ground. Aim uphill in first person to dig an exit.</dd>
				<dt>Q</dt><dd>Jump or hold to fly with Skyweave boxers</dd>
				<dt>Shift</dt><dd>Face your attacker and hold to block. Press just before impact to parry.</dd>
				<dt>E</dt><dd>Dodge in the direction you move or break thin ice. In a street fight, use RB / R1 to dodge or let go of a grip.</dd>
				<dt>F</dt><dd>Harvest, craft, douse fire or use a skiff</dd>
				<dt>X</dt><dd>Hold to dive, release to surface</dd>
				<dt>L</dt><dd>Point to the next local landmark</dd>
				<dt>I</dt><dd>Choose seeds and replant harvested beds</dd>
				<dt>M</dt><dd>Chart water routes, ice and fires</dd>
				<dt>H</dt><dd>Hide the interface</dd>
			</dl>
		</section>
		<footer><a href="/">← Home</a><a href="${signedIn ? '/pit?airfield=1' : guestAirfield(params)}">Airfield ↗</a><button type="button">Reset</button></footer>`;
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
	const camera = select('camera');
	if (params.get('camera') === 'close') camera.add(new Option('Close demo', 'close'));
	camera.value = params.get('camera') ?? 'exploration';
	if (!camera.value) camera.value = 'exploration';
	camera.addEventListener('change', () => chooseCamera?.(camera.value), { signal });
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
	const grass = panel.querySelector<HTMLDetailsElement>('.habitat-grass')!;
	const grassQuality = select('grass');
	const grassForm = select('grassForm');
	const grassHeight = grass.querySelector<HTMLInputElement>('[name=grassHeight]')!;
	const grassWind = grass.querySelector<HTMLInputElement>('[name=grassWind]')!;
	const grassTouch = grass.querySelector<HTMLInputElement>('[name=grassTouch]')!;
	grassQuality.value = params.get('grass') ?? 'normal';
	if (!grassQuality.value) grassQuality.value = 'normal';
	grassForm.value = params.get('grassForm') ?? 'local';
	if (!grassForm.value) grassForm.value = 'local';
	for (const control of [grassHeight, grassWind]) {
		const value = Number(params.get(control.name) ?? '1');
		control.valueAsNumber = Number.isFinite(value) ? value : 1;
	}
	grassTouch.checked = params.get('grassTouch') !== '0';

	function applyGrass() {
		grass.querySelector('.grass-quality')!.textContent = grassQuality.selectedOptions[0].text;
		const enabled = grassQuality.value !== 'off';
		for (const control of [grassHeight, grassWind]) {
			const text = control.valueAsNumber.toFixed(2).replace(/0$/, '') + '×';
			grass.querySelector('output[for="' + control.id + '"]')!.textContent = text;
			control.setAttribute('aria-valuetext', text);
			control.disabled = !enabled;
		}
		grassForm.disabled = grassTouch.disabled = !enabled;
		renderer?.setGrass?.(grassQuality.selectedIndex, grassHeight.valueAsNumber, grassWind.valueAsNumber, grassTouch.checked, grassForm.selectedIndex);
	}
	const fuel = select('fire');
	const palette = select('palette');
	const finish = select('finish');
	const library = finishes(finish, panel.querySelector<HTMLElement>('#habitat-finish-status')!, params.get('finish'), signal, id => {
		if (!sceneLinks) return;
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
	const concept = conceptControls(panel, finish, signal, (asset, hadActive) => {
		library.suspend();
		try { renderer?.setConcept(asset.metadata, asset.side, asset.packed); }
		catch (error) {
			if (!hadActive) library.resume();
			throw error;
		}
	}, reapply => {
		renderer?.setConcept('', 0, new Uint8Array());
		library.resume(reapply);
	});
	const motion = window.matchMedia('(prefers-reduced-motion: reduce)');
	const site = panel.querySelector<HTMLElement>('.concept-site')!;
	const foundation = document.createElement('span');
	const mark = document.createElement('button');
	mark.type = 'button';
	mark.textContent = 'Mark house';
	mark.onclick = () => {
		markHome();
		show(false);
	};
	site.append(foundation, mark);
	function locateDesign(info?: ExpeditionInfo) {
		site.hidden = !concept.active() || !info?.design;
		if (site.hidden || !info) return;
		const room = info.homeRoom;
		const text = info.localHome ? 'Your design is built in this room.'
			: room ? 'Follow the bearing to your design in room ' + room.join(', ') + '.'
				: info.homeSearch ? 'Looking for dry ground…'
					: 'No dry foundation nearby. Explore farther inland to see your design.';
		if (text !== foundation.textContent) foundation.textContent = text;
		mark.hidden = !info.home;
	}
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
	const cloudShape = cloudControls(panel.querySelector<HTMLDetailsElement>('.habitat-clouds')!, formation, params, signal, remember);
	formation.addEventListener('change', () => cloudShape.update(renderer), { signal });
	const region = regionControls(panel.querySelector<HTMLElement>('.region-panel')!, signal);
	let populated = false;
	let mode = weather.selectedIndex;
	let hidden = false;
	let openedFromPlay = false;

	function show(on: boolean) {
		if (on && document.pointerLockElement) document.exitPointerLock();
		// Until the next paint a hidden control can still receive keydown.
		// Return focus before the panel can swallow the next game shortcut.
		const active = document.activeElement;
		if (on) openedFromPlay = active === document.body || active instanceof HTMLCanvasElement;
		const returnFocus = !on && panel.contains(active);
		panel.hidden = !on;
		compass.setAttribute('aria-expanded', String(on));
		// Tab selects a pedestrian during play and navigates the HUD
		// when the panel was opened via the compass.
		if (returnFocus && openedFromPlay && active instanceof HTMLElement) active.blur();
		else if (returnFocus) compass.focus({ preventScroll: true });
		else compass.blur();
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
		cloudShape.update(renderer);
		renderer?.worldMode(weather.value === 'live' ? 1 : weather.value === 'front' ? 2 : 0, season.value === 'live', roots.checked);
		renderer?.setDaylight(sun.valueAsNumber, season.value === 'live' ? .25 : season.selectedIndex / 4, Number(rate.value), flashes.checked && !motion.matches);
		renderer?.setOcean(sea.selectedIndex - 1, ...shore.map(control => control.valueAsNumber) as [number, number, number, number]);
		renderer?.setPlanting(plants.value);
		renderer?.setFire(fuel.value === 'off' ? 'brazier' : fuel.value, palette.value, fuel.value !== 'off');
	}
	function remember() {
		if (!sceneLinks) return;
		const url = new URL(location.href);
		const values = { explore: explore.checked ? '1' : '0', roots: roots.checked ? '1' : '0', hour: String(+sun.valueAsNumber.toFixed(4)), flashes: flashes.checked ? '1' : '0' };
		for (const [key, value] of Object.entries(values)) url.searchParams.set(key, value);
		for (const control of [rate, season, weather, formation, sea, plants, finish, fuel, palette, camera, ...shore]) url.searchParams.set(control.name, control.value);
		cloudShape.write(url.searchParams);
		if (!grass.hidden) {
			for (const control of [grassQuality, grassForm, grassHeight, grassWind]) url.searchParams.set(control.name, control.value);
			url.searchParams.set('grassTouch', grassTouch.checked ? '1' : '0');
		}
		history.replaceState(history.state, '', url);
	}
	function cycle() {
		weather.selectedIndex = (mode + 1) % modes.length;
		apply();
		remember();
		button.blur();
	}
	function followWeather() {
		season.value = 'live';
		weather.value = 'live';
		formation.value = 'auto';
		sea.value = 'weather';
	}
	previewNote.querySelector('button')!.onclick = () => {
		followWeather();
		apply();
		remember();
		weather.focus({ preventScroll: true });
	};
	function nextHour() {
		sun.valueAsNumber = nextSolarHour(sun.valueAsNumber);
		rate.value = '0';
		apply();
		remember();
		clock.blur();
	}
	compass.onclick = () => show(panel.hidden);
	panel.querySelector<HTMLButtonElement>('.habitat-seeds')!.onclick = browseSeeds;
	button.onclick = cycle;
	clock.onclick = nextHour;
	panel.querySelector('button')!.onclick = () => show(false);
	panel.querySelector<HTMLButtonElement>('footer button')!.onclick = () => {
		chart.reset();
		camera.value = 'exploration';
		chooseCamera?.(camera.value);
		sun.valueAsNumber = 17.95;
		rate.value = '0';
		followWeather();
		roots.checked = false;
		explore.checked = true;
		concept.remove(false);
		region.clear();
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
		grassQuality.value = 'normal';
		grassForm.value = 'local';
		grassHeight.value = grassWind.value = '1';
		grassTouch.checked = true;
		applyGrass();
		flashes.checked = !motion.matches;
		apply();
		remember();
	};
	panel.addEventListener('input', (event) => {
		if (event.target === camera) return;
		if (event.target instanceof Element && event.target.closest('.habitat-grass')) {
			applyGrass();
			return;
		}
		if (event.target === chart.input || event.target === audio || event.target === volume || event.target === finish || (event.target instanceof Element && event.target.closest('.concept-panel,.habitat-clouds'))) return;
		if (event.target === sun) rate.value = '0';
		apply();
	});
	panel.addEventListener('change', (event) => {
		if (event.target instanceof Element && event.target.closest('.concept-panel')) return;
		if (event.target instanceof HTMLSelectElement) event.target.blur();
		if (event.target !== chart.input && event.target !== volume && event.target !== audio) remember();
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
		blast(distance: number, pan: number) { sound.blast(distance, pan); },
		sound,
		/** The previewed season as a fraction of a year from spring, if one is chosen. */
		season: (): number | undefined => (season.value === 'live' ? undefined : season.selectedIndex / 4),
		/** The play panel and the field controls share one worklet and volume. */
		audio,
		detach() {
			library.detach();
			region.detach();
			renderer = undefined;
			grass.hidden = true;
			cloudShape.update(undefined);
		},
		debug(on: boolean) {
			if (on) { hide(false); show(false); }
			document.body.classList.toggle('habitat-play', !on);
		},
		room: heading.room,
		flight: heading.flight,
		companion: (kind: number, flight: number) => sound.companion(kind, flight),
		exploring: () => explore.checked,
		controlsOpen: () => !panel.hidden,
		cameraPreset(value: string) {
			camera.value = value;
			remember();
		},
		addSetting(control: HTMLElement) {
			panel.querySelector('.habitat-headline')!.after(control);
		},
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
				grass.hidden = typeof view.setGrass !== 'function';
				if (!grass.hidden) applyGrass();
				region.attach(view);
				library.attach(view);
				const image = concept.active();
				if (image) view.setConcept(image.metadata, image.side, image.packed);
				apply();
			}
			if (audio.checked) sound.update(view);
			if (rate.value !== '0') {
				const now = view.solarHour();
				sun.valueAsNumber = now;
				display(now);
			}
			const phase = mode === 0 ? live : weather.value === 'front' ? 0 : phases.indexOf(modes[mode]);
			if (!panel.hidden && !sections[1].hidden) locateDesign(info);
			if (info?.epoch && !panel.hidden && !sections[0].hidden && info !== lastInfo) {
				const text = forecast(info);
				chart.update(view, info.epoch);
				if (text !== observations.textContent) observations.textContent = text;
				station.hidden = false;
				previewNote.hidden = mode === 0 && season.value === 'live' && sea.value === 'weather' && formation.value === 'auto';
				lastInfo = info;
			}
			const sky = mode === 0 ? (info?.epoch ? conditions(info) : 'weather') : weather.value === 'front' ? 'front' : phases[phase]!;
			heading.weather(sky, mode === 0);
			return phase;
		}
	};
}
