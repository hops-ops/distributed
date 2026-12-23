import { PIT_WORLD as W } from '#mobpit';
import { destinationName, destinations, type Destination } from '../mobpit/survey-marks.ts';
import type { RoomGuide } from '../mobpit/map-topography.ts';
import { matches, parseCoordinates, priority, symbols, worldChart, type Selection } from './chart.ts';
import type { Reading } from './radar.ts';
import './explore.css';

const hint: Record<Destination, string> = {
	garden: 'Use F beside a ripe plant. The bed grows back after harvest.',
	smithy: 'Use F at the furnace. Follow the heat and strike the billet on the beat.',
	tree: 'Look for the fruit among the branches. Press F when it ripens.',
	fall: 'Follow the pool to its spring. Meltwater feeds the cascade.',
	home: 'Follow the lane to the nearest house and its garden walls.',
	vent: 'Look down into the fissure from the rim. The drop is lethal.',
	deep: 'Hold X to dive in open water. Release it to surface.'
};
const label = (site: Destination) => site === 'home' ? 'Houses' : destinationName[site];
const pair = ({ x, y }: Selection) => x + ', ' + y;
const symbol = (site: Destination) => '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="' + symbols[site] + '"/></svg>';

export function openAtlas() {
	if (document.querySelector('.journey')) return;
	const dialog = document.createElement('dialog');
	dialog.className = 'journey';
	dialog.setAttribute('aria-labelledby', 'journey-name');
	dialog.innerHTML = `
		<div class="journey-bar">
			<strong id="journey-name">World atlas</strong>
			<form>
				<input type="text" name="coordinates" aria-label="Room coordinates, X and Y" placeholder="X, Y" required autocomplete="off" spellcheck="false" />
				<button type="submit">Go</button>
			</form>
			<button type="button" class="journey-random" title="Explore a random room" aria-label="Random room">
				<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M3 5h2c6 0 8 14 14 14h2m-3-3 3 3-3 3M3 19h2c2 0 3-1 5-4m4-6c2-3 3-4 5-4h2m-3-3 3 3-3 3"/></svg>
				<span>Random room</span>
			</button>
			<button type="button" aria-label="Close atlas" class="journey-close">×</button>
		</div>
		<div class="journey-body">
			<div class="journey-chart">
				<canvas tabindex="0" autofocus aria-label="Terrain map. Select with arrow keys. Zoom with plus and minus." aria-describedby="journey-tip"></canvas>
				<div class="journey-compass" aria-hidden="true"><b>N</b><img src="/mobpit/compass.svg" alt="" width="32" height="32" /></div>
				<div class="journey-layers">
					<select aria-label="Highlight landmarks"><option value="">All landmarks</option></select>
					<button type="button" class="journey-storms" aria-pressed="false">
						<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M6 15C-1 15 1 5 7 7c2-6 11-5 11 2 6-1 6 7 0 6M13 10l-4 6h5l-4 6"/></svg>Storms
					</button>
				</div>
				<div class="journey-zoom">
					<button type="button" aria-label="Centre selected room" title="Centre selected room">
						<svg viewBox="0 0 24 24" aria-hidden="true"><circle cx="12" cy="12" r="7"/><path d="M12 1v6m0 10v6M1 12h6m10 0h6"/></svg>
					</button>
					<button type="button" aria-label="Zoom out">−</button>
					<button type="button" aria-label="Zoom in">+</button>
				</div>
				<div id="journey-tip">Drag to explore · Choose a room or a landmark</div>
			</div>
			<section class="journey-notes">
				<div class="journey-head" aria-live="polite">
					<small></small><strong></strong>
					<div class="journey-stats"></div>
				</div>
				<div class="journey-route">
					<small>Set a bearing</small>
					<div class="journey-sites"></div>
					<p class="journey-hint"></p>
					<div class="journey-fuel">
						<button type="button"><svg viewBox="0 0 24 24" aria-hidden="true"><path d="M12 2c3 5 1 7 4 10 1-2 2-4 2-6 6 8 4 16-6 16-9 0-11-8-6-14 0 4 2 5 3 5 0-4 3-7 3-11Z"/></svg>Find dry fuel</button>
						<p role="status" class="journey-fuel-status"></p>
					</div>
				</div>
				<div class="journey-weather" hidden>
					<small>Live forecast</small>
					<div class="journey-reading"></div>
					<div class="journey-key" aria-hidden="true"><span>Light rain</span><i></i><span>Heavy</span></div>
					<div class="journey-track">
						<svg viewBox="0 0 25 25" aria-hidden="true"><path d="M2 4h18c5 0 4 5 1 5H7c-4 0-4 5 0 5h10c3 0 3 4 0 4h-6l2 4"/></svg>
						<strong>Nearest tornado</strong>
					</div>
					<p class="journey-distance"></p>
					<button type="button" class="journey-watch"><span>Find a lookout</span>
						<svg viewBox="0 0 24 24" aria-hidden="true"><path d="m6 18 12-12M7 6h11v11"/></svg>
					</button>
					<p class="journey-explain">The line forecasts 40 seconds of travel. The red strip marks the danger zone.</p>
				</div>
				<div class="journey-launch">
					<p>Mapped at low water. Rain, snowmelt and ice change the crossing in play.</p>
					<a class="enter" href="/mobpit/webgpu/">Enter room <span aria-hidden="true">→</span></a>
				</div>
			</section>
		</div>`;
	document.body.append(dialog);
	const node = <T extends HTMLElement = HTMLElement>(selector: string) => dialog.querySelector<T>(selector)!;
	const canvas = node<HTMLCanvasElement>('canvas');
	const input = node<HTMLInputElement>('input');
	const filter = node<HTMLSelectElement>('select');
	const name = node('.journey-head strong'), address = node('.journey-head small');
	const stats = node('.journey-stats'), sites = node('.journey-sites'), guideNote = node('.journey-hint');
	const launch = node<HTMLAnchorElement>('.enter');
	const layers = node<HTMLButtonElement>('.journey-storms');
	const weather = node('.journey-weather'), report = node('.journey-reading'), distance = node('.journey-distance');
	const watch = node<HTMLButtonElement>('.journey-watch');
	const fuel = node<HTMLButtonElement>('.journey-fuel button');
	const fuelStatus = node('.journey-fuel-status');
	let search = 0;
	let expiry: ReturnType<typeof setTimeout> | undefined;
	function clearFuel() {
		search++;
		if (expiry !== undefined) clearTimeout(expiry);
		expiry = undefined;
		fuelStatus.textContent = '';
	}
	const note = node('.journey-launch p'), tip = node('#journey-tip');
	const baseNote = note.textContent, baseTip = tip.textContent;
	let observing = false;
	let vantage: Selection | undefined;
	const [centre, out, into] = dialog.querySelectorAll<HTMLButtonElement>('.journey-zoom button');
	const [, hx, hy, target] = location.hash.split('/');
	let selected: Selection = parseCoordinates(hx + ',' + hy) ?? { x: 22, y: -16 };
	let current: RoomGuide | undefined;
	let error = false;
	const chart = worldChart(canvas, room => choose(room), drawGuide, () => {
		if (!dialog.open || error) return;
		error = true;
		if (observing) forecast();
		if (current) return;
		guideNote.textContent = 'The survey could not load. Enter the room or reopen the map to retry.';
		name.textContent = 'Uncharted';
	}, forecast);
	const requested = destinations.find(key => target === key);
	function forecast(row?: Reading) {
		vantage = row?.watch;
		watch.disabled = !vantage;
		if (!row) {
			report.textContent = error ? 'Forecast unavailable. Reopen the map to retry.' : 'Reading the front…';
			node('.journey-watch span').textContent = 'Find a lookout';
			note.textContent = 'The forecast uses the world seed and your device clock.';
			distance.textContent = '';
			return;
		}
		report.textContent = 'Wind ' + row.wind.toFixed(1) + ' m/s · Rain ' + row.rain + '% · ' + (row.peak ? 'Peak in ' + row.peak + ' s' : 'Peak now');
		distance.textContent = row.distance + ' m ' + row.bearing + ' of the room centre';
		node('.journey-watch span').textContent = vantage ? 'Find a lookout' : 'No lookout nearby';
		note.textContent = row.distance < 32
			? 'A tornado is close to this room. Choose a lookout to see the storm from farther away.'
			: 'Choose a lookout off the projected path. Storms keep moving as you enter.';
	}
	function showStorms(on: boolean) {
		clearFuel();
		observing = on;
		layers.setAttribute('aria-pressed', String(on));
		dialog.classList.toggle('tracking', on);
		node('.journey-route').hidden = on;
		weather.hidden = !on;
		note.textContent = on ? 'The forecast uses the world seed and your device clock.' : baseNote;
		tip.textContent = on ? 'Tornado path · 10 seconds between marks' : baseTip;
		if (on) {
			filter.value = '';
			chart.show();
		}
		chart.storms(on);
		const guide = current;
		route(!on && guide ? priority.find(site => matches(guide, site).length) : undefined);
	}
	layers.onclick = () => showStorms(!observing);
	watch.onclick = () => {
		if (!vantage) return;
		choose(vantage);
		canvas.focus({ preventScroll: true });
	};
	fuel.onclick = () => {
		clearFuel();
		const request = search;
		const job = { seed: W.defaultSeed, x: selected.x, y: selected.y, second: Math.floor(Date.now() / 1000) };
		fuel.disabled = true;
		fuelStatus.textContent = 'Surveying nearby orchards…';
		const accepted = chart.sampleFuel(job, reply => {
			fuel.disabled = false;
			if (!dialog.open || request !== search || observing) return;
			if (!reply) {
				fuelStatus.textContent = 'Dry fuel survey unavailable. Try reopening the map.';
				return;
			}
			const result = reply.result;
			if (!result.found) {
				fuelStatus.textContent = 'No dry orchard in this area. Try another room or wait for the weather to change.';
				return;
			}
			const remaining = Math.max(0, result.drySeconds - Math.max(0, Math.floor(Date.now() / 1000) - reply.job.second));
			if (!remaining) {
				fuelStatus.textContent = 'The forecast has expired. Search again.';
				return;
			}
			choose({ x: result.x, y: result.y, site: 'tree' });
			fuelStatus.textContent = `Forecast suggests dry fuel for about ${remaining} s. ${result.edge ? 'Fuel across a downwind edge. ' : ''}Check for fresh burns when you arrive.`;
			expiry = setTimeout(() => {
				fuelStatus.textContent = 'Forecast expired. Search again or check the live orchard on arrival.';
			}, remaining * 1000);
			canvas.focus({ preventScroll: true });
		});
		if (!accepted) {
			fuel.disabled = false;
			fuelStatus.textContent = 'Dry fuel survey unavailable. Try again in a moment.';
		}
	};

	function choose(room: Selection) {
		clearFuel();
		selected = room;
		current = undefined;
		input.setCustomValidity('');
		input.value = pair(room);
		address.textContent = 'Room  /  ' + pair(room).replaceAll('-', '−');
		name.textContent = error ? 'Uncharted' : 'Surveying…';
		stats.replaceChildren();
		sites.replaceChildren();
		if (!error) guideNote.textContent = '';
		chart.change(selected);
		route(room.site);
	}
	function route(site?: Destination) {
		if (observing) site = undefined;
		selected = { x: selected.x, y: selected.y, site };
		chart.change(selected, false);
		const parameters = new URLSearchParams({ world: 'habitats', zone: 'pit.' + selected.x + '.' + selected.y, weather: 'live', hour: '15.5' });
		const bearing = observing ? 'storm' : site;
		if (bearing) parameters.set('find', bearing);
		launch.href = '/mobpit/webgpu/?' + parameters;
		history.replaceState(history.state, '', '#map/' + selected.x + '/' + selected.y + (bearing ? '/' + bearing : ''));
		for (const button of sites.querySelectorAll('button')) {
			button.setAttribute('aria-pressed', String(site === button.dataset.site));
		}
		if (!current) return;
		guideNote.textContent = site ? hint[site] : 'Enter without a bearing. Press L in the room to cycle through landmarks.';
	}
	function drawGuide(guide?: RoomGuide) {
		if (!guide || current === guide) return;
		current = guide;
		name.textContent = W.biomes[guide.biome] ?? 'Wilds';
		const water = guide.coverage + '% water' + (guide.deepest ? ' · ' + guide.deepest.toFixed(1) + ' m deep' : '');
		stats.textContent = water + (guide.boss ? ' · Boss' : ' · Danger ' + guide.danger);
		const available = priority.filter(site => matches(guide, site).length > 0);
		const buttons = available.map(site => {
			const button = document.createElement('button');
			button.type = 'button';
			button.dataset.site = site;
			button.innerHTML = symbol(site);
			const count = matches(guide, site).length;
			button.append(site === 'home' ? (count === 1 ? 'House' : count + ' houses') : label(site));
			button.addEventListener('click', () => route(selected.site === site ? undefined : site));
			return button;
		});
		sites.replaceChildren(...buttons);
		if (!available.length) sites.textContent = 'Open country';
		const preferred = selected.site ?? activeFilter();
		route(preferred ? (available.includes(preferred) ? preferred : undefined) : available[0]);
	}
	function activeFilter() { return destinations.find(key => key === filter.value); }
	for (const key of priority) filter.add(new Option(label(key), key));
	filter.addEventListener('change', () => {
		if (observing) showStorms(false);
		const key = activeFilter();
		chart.show(key);
		route(key && current && matches(current, key).length ? key : undefined);
	});
	node('form').addEventListener('submit', event => {
		event.preventDefault();
		const room = parseCoordinates(input.value);
		if (!room) {
			input.setCustomValidity('Enter X and Y between −' + W.maxRoom + ' and ' + W.maxRoom + ', separated by a comma.');
			input.reportValidity();
			return;
		}
		choose(room);
		canvas.focus({ preventScroll: true });
	});
	input.addEventListener('input', () => input.setCustomValidity(''));
	input.addEventListener('focus', () => input.select());
	node('.journey-random').onclick = () => {
		const randomAxis = () => Math.floor(Math.random() * (2 * W.maxRoom + 1)) - W.maxRoom;
		choose({ x: randomAxis(), y: randomAxis() });
	};
	node('.journey-close').onclick = () => dialog.close();
	centre.onclick = () => chart.change(selected);
	out.onclick = () => chart.zoom(1 / 1.35);
	into.onclick = () => chart.zoom(1.35);
	dialog.addEventListener('click', event => {
		if (event.target === dialog) dialog.close();
	});
	dialog.addEventListener('close', () => {
		clearFuel();
		chart.dispose();
		dialog.remove();
		history.replaceState(history.state, '', location.pathname + location.search);
		document.querySelector<HTMLElement>('.atlas-open')?.focus({ preventScroll: true });
	}, { once: true });
	dialog.showModal();
	choose({ ...selected, site: requested });
	if (target === 'storm') showStorms(true);
}
