import { PIT_WORLD, type MobpitPures, type CityLot, type Platform } from '#mobpit';
import { MARKET, inCoppercross, marketBearing, type CityTravel } from './coppercross.ts';
import { cutProfileAt, drawPassage, nearestPassage, passageProfile, type Passage } from './map-passage.ts';
import { surveyableRoom } from './map-topography.ts';
import { parseRoomSurveys, type Landmark, type SiteKind } from './map-survey.ts';
import { TerrainMap } from './map-tiles.ts';

const ROOM = PIT_WORLD.roomSize;
const MIN = 1.5 * ROOM;
const MAX = 12 * ROOM;
const SITE_RADIUS = 6;
const sites: Record<SiteKind, { mark: string; label: string; color: string }> = {
	garden: { mark: 'G', label: 'Garden', color: '#c0dd91' },
	tree: { mark: 'T', label: 'Fruit tree', color: '#eccb71' },
	smithy: { mark: 'S', label: 'Smithy', color: '#e3ab8b' },
	fall: { mark: 'F', label: 'Waterfall', color: '#a0e5ee' },
	vent: { mark: 'V', label: 'Vent', color: '#f8a075' }
};

/** The same north-up map follows the player in both sizes. Looking ahead
 * never activates a room or asks the server for another subscription. */
export function mapView(panel: HTMLElement, pures: MobpitPures,
	street: (lots: readonly CityLot[], x: number, y: number, lx: number, ly: number, radius: number) => string,
	travel?: CityTravel) {
	const tiles = new TerrainMap(pures);
	const canvas = panel.querySelector('canvas')!;
	const header = document.createElement('div');
	header.className = 'chart-heading';
	header.innerHTML = `
		<div><small></small><strong>Waterways</strong></div>
		<button type="button" aria-label="Zoom out">−</button>
		<button type="button" aria-label="Zoom in">+</button>
		<button type="button" aria-label="Close map" title="Close map (M)">×</button>`;
	const key = document.createElement('div');
	key.className = 'chart-key';
	key.innerHTML = '<span>Shallow <i></i> Deep</span><span class="street-key">Cars <i></i> Rides</span><button type="button"></button><b></b>';
	const inspect = key.querySelector('button')!;
	const profile = document.createElement('section');
	profile.className = 'chart-profile';
	profile.setAttribute('aria-live', 'polite');
	const features = document.createElement('div');
	features.className = 'chart-features';
	features.hidden = true;
	features.innerHTML = '<span><i class="chart-ice"></i>Ice</span>' + Object.values(sites).map(site =>
		`<span><i style="color:${site.color}">${site.mark}</i>${site.label}</span>`).join('');
	const flame = document.createElement('span');
	flame.innerHTML = '<i class="chart-flame"></i>Fire';
	const scar = document.createElement('span');
	scar.innerHTML = '<i class="chart-ash"></i>Burn scar';
	const cuts = document.createElement('span'), tunnels = document.createElement('span');
	cuts.innerHTML = '<i class="chart-cut"></i>Cut';
	tunnels.innerHTML = '<i class="chart-tunnel"></i>Tunnel';
	cuts.hidden = tunnels.hidden = true;
	const streetHint = document.createElement('span');
	streetHint.className = 'street-hint';
	streetHint.textContent = 'Point or tap to identify a building or parked ride';
	features.append(cuts, tunnels, flame, scar, streetHint);
	const market = document.createElement('button');
	market.className = 'chart-market';
	market.type = 'button';
	market.title = 'Mark the market in room ' + MARKET.x + ', ' + MARKET.y + ' on the compass';
	market.innerHTML = '<i aria-hidden="true">↑</i>Coppercross <span></span><b>Track</b>';
	const arrow = market.querySelector('i')!, bearing = market.querySelector('span')!;
	const tracking = market.querySelector('b')!;
	const destination = document.createElement('div');
	destination.className = 'chart-destination';
	destination.hidden = true;
	destination.append(market);
	const visit = document.createElement('a');
	visit.className = 'chart-visit';
	visit.setAttribute('data-sveltekit-reload', '');
	if (travel) destination.append(visit);
	panel.prepend(header, destination);
	panel.append(key, features, profile);
	const location = header.querySelector('small')!;
	const heading = header.querySelector('strong')!;
	const reading = key.querySelector('b')!;
	const [out, into, close] = header.querySelectorAll('button');
	const events = new AbortController();
	const { signal } = events;
	let guiding = false;
	market.setAttribute('aria-pressed', 'false');
	market.addEventListener('click', () => {
		guiding = !guiding;
		market.setAttribute('aria-pressed', String(guiding));
		tracking.textContent = guiding ? 'Clear' : 'Track';
	}, { signal });
	let expanded = false;
	let span = ROOM * 3;
	let pointer: { u: number; v: number } | undefined;
	let pinned: { x: number; y: number; axis?: Passage['axis']; excavation?: boolean } | undefined;
	let selectionSeed: number | undefined;
	let retry = 0;
	let provider: (() => string) | undefined;
	let surveyAt = -Infinity;
	let surveySeed: number | undefined;
	let profileVersion = -1;
	const centre = { x: 0, y: 0 };

	function setSurvey(next?: () => string) {
		provider = next;
		surveySeed = undefined;
		surveyAt = -Infinity;
		if (!next) {
			tiles.setSurvey([]);
			cuts.hidden = tunnels.hidden = true;
		}
	}
	function refreshSurvey(seed: number, now = performance.now()) {
		if (!provider || surveySeed === seed && now - surveyAt < 1000) return;
		surveySeed = seed;
		surveyAt = now;
		try {
			const result = parseRoomSurveys(provider());
			if (result) {
				tiles.setSurvey(result);
				cuts.hidden = !result.some(room => room.earth?.cuts.size);
				tunnels.hidden = !result.some(room => room.earth?.roofs);
			}
		} catch { /* Renderer may still be loading. Retry on the next survey. */ }
	}
	function nearSite(x: number, y: number, range: number): Landmark | undefined {
		let best: Landmark | undefined;
		for (const site of tiles.liveSites) {
			const distance = Math.hypot(x - site.x, y - site.y);
			if (distance < range) { range = distance; best = site; }
		}
		return best;
	}
	// Soft falloff joins adjacent patches into a readable fire front.
	// Reuse two tiny stamps as the map scrolls beneath the player.
	function stamp(stops: [number, string][]) {
		const image = document.createElement('canvas');
		image.width = image.height = 48;
		const layer = image.getContext('2d')!;
		const fade = layer.createRadialGradient(24, 24, 0, 24, 24, 24);
		for (const [offset, color] of stops) fade.addColorStop(offset, color);
		layer.fillStyle = fade;
		layer.fillRect(0, 0, 48, 48);
		return image;
	}
	let flames: HTMLCanvasElement | undefined, ashes: HTMLCanvasElement | undefined;
	function drawSites(ctx: CanvasRenderingContext2D, toMap: (x: number, y: number) => [number, number], width: number) {
		// Each mark is centred on the same fuel as its 3D volume. Cooled
		// damage is useful on the big map but obscures routes on the minimap.
		let active = false, damaged = false;
		const radius = Math.max(3.6, 3.3 * width / span);
		ctx.save();
		for (const cell of tiles.liveBurns) {
			if (!expanded && cell.heat < 2) continue;
			const [x, y] = toMap(cell.x, cell.y);
			if (x < 0 || y < 0 || x > width || y > width) continue;
			const hot = cell.heat >= 2;
			active ||= hot;
			damaged ||= !hot;
			if (hot) {
				flames ??= stamp([[0, '#fff59e'], [.24, '#ffb03f'], [.52, '#e74615e0'], [.8, '#901c11aa'], [1, '#700b0300']]);
				ctx.globalAlpha = .46 + .075 * cell.heat;
			} else {
				ashes ??= stamp([[0, '#1d1922'], [.6, '#261e21d6'], [.8, '#68515366'], [1, '#968e7e00']]);
				ctx.globalAlpha = .42 + .072 * cell.char;
			}
			ctx.drawImage((hot ? flames : ashes)!, x - radius, y - radius, radius * 2, radius * 2);
		}
		ctx.restore();
		if (!expanded) return;
		if (flame.hidden === active) flame.hidden = !active;
		if (scar.hidden === damaged) scar.hidden = !damaged;
		ctx.save();
		ctx.font = 'bold 9px system-ui, sans-serif';
		ctx.textAlign = 'center';
		ctx.textBaseline = 'middle';
		for (const site of tiles.liveSites) {
			const [x,y] = toMap(site.x, site.y);
			if (x < 0 || y < 0 || x > width || y > width) continue;
			const style = sites[site.kind];
			ctx.beginPath();
			ctx.arc(x, y, SITE_RADIUS, 0, Math.PI * 2);
			ctx.fillStyle = '#102d2e';
			ctx.fill();
			ctx.strokeStyle = ctx.fillStyle = style.color;
			ctx.lineWidth = 1;
			ctx.stroke();
			ctx.fillText(style.mark, x, y);
		}
		ctx.restore();
	}
	function select(point?: typeof pinned) {
		pointer = undefined;
		pinned = point;
		retry = 0;
		profile.hidden = point?.axis === undefined;
		profile.textContent = profile.hidden ? '' : 'Surveying…';
		panel.classList.toggle('chart-inspecting', !profile.hidden);
		inspect.textContent = point ? 'Clear pin' : 'Passage';
		inspect.title = point ? 'Clear the pinned reading' : 'Inspect the nearest passage';
		inspect.setAttribute('aria-expanded', String(!profile.hidden));
	}

	function zoom(factor: number) {
		span = Math.min(MAX, Math.max(MIN, span * factor));
		out.disabled = span === MAX;
		into.disabled = span === MIN;
	}
	function floor(label?: string) {
		if ((canvas.dataset.floor ?? '') === (label ?? '')) return;
		if (label) canvas.dataset.floor = label;
		else delete canvas.dataset.floor;
		canvas.title = label ? label + ' · Open street map (M)' : 'Open map (M) · scroll to zoom';
		canvas.setAttribute('aria-label', (label ? 'North-up floor plan. ' : 'North-up topographic map of water, land and players. ') + canvas.title);
	}
	function show(on: boolean) {
		if (on && document.pointerLockElement) document.exitPointerLock();
		expanded = on;
		floor();
		select();
		panel.classList.toggle('chart-open', on);
		canvas.width = canvas.height = on ? 640 : 256;
		canvas.setAttribute('aria-expanded', String(on));
		canvas.title = on ? 'Tap a passage or excavation for a cross-section, or tap elsewhere to pin depth · scroll to zoom' : 'Open map (M) · scroll to zoom';
		canvas.setAttribute('aria-label', 'North-up topographic map of water, land and players. ' + canvas.title);
	}
	function relative(e: MouseEvent) {
		const bounds = canvas.getBoundingClientRect();
		return { u: (e.clientX - bounds.left) / bounds.width - 0.5, v: 0.5 - (e.clientY - bounds.top) / bounds.height };
	}
	function at(p: { u: number; v: number }) {
		return { x: centre.x + p.u * span, y: centre.y + p.v * span };
	}
	show(false);
	canvas.tabIndex = 0;
	canvas.setAttribute('role', 'button');
	canvas.setAttribute('aria-keyshortcuts', 'M');
	// A map tap must not redirect the next Space strike to the HUD.
	panel.addEventListener('pointerdown', e => { if (e.button === 0) e.preventDefault(); });
	panel.addEventListener('keydown', e => { if (e.code === 'Space') e.stopPropagation(); });
	canvas.addEventListener('click', e => {
		if (!expanded) show(true);
		else {
			const hit = at(relative(e));
			const gate = nearestPassage(hit.x, hit.y);
			const snap = Math.min(PIT_WORLD.doorHalf, Math.max(1.2, span * 0.018));
			const near = gate && Math.hypot(hit.x - gate.x, hit.y - gate.y) <= snap;
			const bed = selectionSeed === undefined ? undefined : tiles.sampleAt(selectionSeed, hit.x, hit.y);
			if (pinned && Math.hypot(hit.x - pinned.x, hit.y - pinned.y) < span * 0.024) select();
			else if (!near && (bed?.roof || bed?.cut)) select(cutProfileAt(hit.x, hit.y));
			else select(nearSite(hit.x, hit.y, SITE_RADIUS / 320 * span) ?? (near ? gate : hit));
		}
	});
	canvas.addEventListener('pointermove', e => {
		if (!expanded || pinned || e.pointerType === 'touch') return;
		pointer = relative(e);
	});
	canvas.addEventListener('pointerleave', () => { pointer = undefined; });
	canvas.addEventListener('wheel', e => {
		e.preventDefault();
		if (canvas.dataset.floor) show(true);
		zoom(Math.exp(e.deltaY * 0.0015));
	}, { passive: false });
	canvas.addEventListener('keydown', e => {
		if (e.code !== 'Enter' && e.code !== 'Space') return;
		e.preventDefault();
		e.stopPropagation();
		if (!e.repeat) show(!expanded);
	});
	inspect.onclick = () => select(pinned ? undefined : nearestPassage(centre.x, centre.y));
	out.onclick = () => zoom(1.5);
	into.onclick = () => zoom(1 / 1.5);
	close.onclick = e => {
		show(false);
		if (e.detail === 0) canvas.focus({ preventScroll: true });
	};
	window.addEventListener('keydown', e => {
		if (e.repeat || e.ctrlKey || e.metaKey || e.altKey || e.defaultPrevented ||
			(e.target instanceof HTMLElement && e.target.closest('input, select, textarea, [contenteditable]'))) return;
		if (e.code === 'KeyM' && !document.body.classList.contains('habitat-hidden')) {
			document.querySelector<HTMLButtonElement>('.habitat-compass[aria-expanded="true"]')?.click();
			show(!expanded);
		} else if (expanded && ['Escape', 'KeyH', 'KeyB', 'KeyO'].includes(e.code)) show(false);
	}, { signal });
	window.addEventListener('pagehide', e => {
		if (e.persisted) return;
		tiles.dispose();
		events.abort();
	}, { signal });

	function guide(ctx: CanvasRenderingContext2D, seed: number, cx: number, cy: number, width: number) {
		if (!expanded && (!guiding || canvas.dataset.floor)) return;
		const rx = Math.round(cx / ROOM), ry = Math.round(cy / ROOM);
		const available = seed === PIT_WORLD.defaultSeed && surveyableRoom(rx, ry);
		if (expanded && destination.hidden === available) destination.hidden = !available;
		if (!available) return;
		const { angle, metres, label } = marketBearing(cx, cy, ROOM);
		if (expanded) {
			if (travel) {
				const inside = inCoppercross(rx, ry);
				const href = inside ? travel.entrance : travel.market;
				if (visit.getAttribute('href') !== href) {
					visit.href = href;
					visit.textContent = inside ? 'Entrance' : 'Visit';
					visit.setAttribute('aria-label', inside ? 'Return to entrance' : 'Visit Coppercross');
				}
			}
			if (bearing.textContent !== label) bearing.textContent = label;
			const rotation = 'rotate(' + Math.round(angle * 180 / Math.PI) + 'deg)';
			if (arrow.style.transform !== rotation) arrow.style.transform = rotation;
		}
		if (!guiding || metres < 6) return;
		// The minimap clips to a circle. Stay inside the north tick and
		// scale bar. Switch to a ring when the actual junction is visible.
		const limit = width / 2 - 38;
		const radius = width * metres / span;
		ctx.save();
		ctx.translate(width / 2, width / 2);
		ctx.rotate(angle);
		ctx.translate(0, -Math.min(limit, radius));
		ctx.beginPath();
		if (radius > limit) {
			ctx.moveTo(0, -9);
			ctx.lineTo(7, 6);
			ctx.lineTo(0, 3);
			ctx.lineTo(-7, 6);
			ctx.closePath();
			ctx.fillStyle = '#ffe598';
			ctx.fill();
			ctx.strokeStyle = '#102526';
			ctx.lineWidth = 2;
		} else {
			ctx.arc(0, 0, 7, 0, Math.PI * 2);
			ctx.strokeStyle = '#102526';
			ctx.lineWidth = 5;
			ctx.stroke();
			ctx.strokeStyle = '#ffe598';
			ctx.lineWidth = 2.5;
		}
		ctx.stroke();
		ctx.restore();
	}

	function read(ctx: CanvasRenderingContext2D, seed: number, cx: number, cy: number, width: number,
		layout: (seed: number, x: number, y: number) => { platforms: readonly Platform[]; lots: readonly CityLot[] } | undefined) {
		centre.x = cx;
		centre.y = cy;
		guide(ctx, seed, cx, cy, width);
		if (!expanded) return;
		if (selectionSeed !== undefined && selectionSeed !== seed) select();
		selectionSeed = seed;
		if (pinned && Math.max(Math.abs(pinned.x - cx), Math.abs(pinned.y - cy)) > span / 2) select();
		const point = pointer ? at(pointer) : pinned;
		const { x, y } = point ?? centre;
		const rx = Math.round(x / ROOM), ry = Math.round(y / ROOM);
		const local = layout(seed, rx, ry);
		const urban = !!local?.lots.length && width / span > 0.6;
		const hideFeatures = !urban && !tiles.hasSurvey;
		if (features.hidden !== hideFeatures) features.hidden = hideFeatures;
		const title = urban ? 'Street map' : 'Waterways';
		if (heading.textContent !== title) {
			heading.textContent = title;
			key.classList.toggle('urban', urban);
			features.classList.toggle('urban', urban);
		}
		const water = tiles.waterAt(seed, x, y);
		const site = point && nearSite(x, y, SITE_RADIUS / width * span);
		const room = (pinned?.axis && !pinned.excavation
			? `${rx - Number(pinned.axis === 'x')}, ${ry - Number(pinned.axis === 'y')} ↔ ${rx}, ${ry}`
			: `Room ${rx}, ${ry}`) + (provider ? water.live ? " · live" : " · base chart" : "") + (site ? " · " + sites[site.kind].label : "");
		const burn = point && tiles.liveBurns.find(b => Math.hypot(b.x - x, b.y - y) < Math.max(1.8, 4 * span / width));
		const place = room + (burn ? burn.heat >= 2 ? ' · Fire' : ' · Burn scar' : '');
		if (location.textContent !== place) location.textContent = location.title = place;
		const sample = tiles.sampleAt(seed, x, y);
		const height = sample == null ? sample : sample.height;
		const depth = height == null ? height : water.level - height;
		if (profileVersion !== tiles.surveyVersion) {
			profileVersion = tiles.surveyVersion;
			if (pinned?.axis) retry = 0;
		}
		if (pinned?.axis && retry !== Infinity && performance.now() >= retry) {
			const gate = { x, y, axis: pinned.axis, excavation: !!pinned.excavation };
			const result = passageProfile(gate, (wx, wy) => tiles.heightAt(seed, wx, wy),
				(wx, wy) => tiles.waterAt(seed, wx, wy), (wx, wy) => tiles.sampleAt(seed, wx, wy)?.roof);
			if (result) drawPassage(profile, gate, result, sample?.cut);
			else if (!tiles.surveying) profile.textContent = 'Survey unavailable';
			retry = result || !tiles.surveying ? Infinity : performance.now() + 100;
		}
		const lx = x - rx * ROOM, ly = y - ry * ROOM;
		const platform = local?.platforms.some(
			p => lx >= p.x0 && lx <= p.x1 && ly >= p.y0 && ly <= p.y1);
		let value: string;
		if (!surveyableRoom(rx, ry)) value = 'World edge';
		else if (sample?.roof) value = sample.roof.base > sample.height ? 'Tunnel' : 'Bank';
		else if (sample?.cut && depth != null && depth <= 0) value = Math.max(0.1, sample.cut).toFixed(1) + ' m cut';
		else if (urban) value = street(local.lots, rx, ry, lx, ly, Math.max(2.2, 6 * span / width));
		else if (platform) value = 'Platform';
		else if (depth === undefined) value = tiles.surveying ? 'Surveying…' : 'Unavailable';
		else if (depth === null) value = 'Gap';
		else value = depth <= 0 ? 'Dry' : Math.max(1, Math.round(depth * 100)) + ' cm' + (water.ice ? ' · ice' : '');
		const label = (point ? 'Here' : 'You') + ' · ' + value;
		if (reading.textContent !== label) reading.textContent = label;
		if (!point) return;
		ctx.save();
		ctx.translate(width * (0.5 + (x - cx) / span), width * (0.5 - (y - cy) / span));
		if (pinned?.axis) {
			const end = width * 5 / span;
			ctx.beginPath();
			ctx.moveTo(-end, 0);
			ctx.lineTo(end, 0);
			ctx.moveTo(0, -end);
			ctx.lineTo(0, end);
			ctx.strokeStyle = '#072734';
			ctx.lineWidth = 2.25;
			ctx.stroke();
			ctx.strokeStyle = '#ffe4a4';
			ctx.lineWidth = 1;
			ctx.stroke();
		}
		ctx.beginPath();
		ctx.arc(0, 0, 5, 0, 2 * Math.PI);
		ctx.strokeStyle = '#09232a';
		ctx.lineWidth = 3;
		ctx.stroke();
		ctx.strokeStyle = '#ffe4a4';
		ctx.lineWidth = 1.5;
		ctx.stroke();
		ctx.restore();
	}
	return { tiles, read, setSurvey, refreshSurvey, drawSites, floor, get expanded() { return expanded; }, get span() { return span; }, get width() { return expanded ? 320 : 256; } };
}
