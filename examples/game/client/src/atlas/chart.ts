import { PIT_WORLD as W, type SurveyMark } from '#mobpit';
import type { RoomGuide } from '../mobpit/map-topography.ts';
import { surveyableRoom } from '../mobpit/map-topography.ts';
import { destination, type Destination } from '../mobpit/survey-marks.ts';
import { TerrainMap } from '../mobpit/map-tiles.ts';
import { radar, type Reading } from './radar.ts';

export type Room = { x: number; y: number };
export type Selection = Room & { site?: Destination };
export const priority: Destination[] = ['vent', 'smithy', 'deep', 'garden', 'home', 'fall', 'tree'];
const ink = '#0a2528';
const gold = '#ffdb8d';
const size = W.roomSize;
const seed = W.defaultSeed;

// A shared stroke drawing for each chart symbol and its bearing selector.
export const symbols: Record<Destination, string> = {
	tree: 'M12 21V10m-3 11h6m-3-7 4-3m-4 6-4-4M7 16c-6 0-6-9-1-9 1-7 11-7 12 0 5 0 5 9-1 9',
	smithy: 'M3 6h12V4h6v6h-4c-3 0-4 5-1 6l2 1v2H6v-2l2-1c2-1 2-5-1-5C5 11 3 8 3 6Z',
	garden: 'M12 21v-6C12 6 18 5 21 5c0 6-2 10-9 10Zm0-3C5 18 3 15 3 9c7 0 9 4 9 9ZM9 4l3 3',
	home: 'M2 11 12 3l10 8M5 10v10h14V10m-9 10v-7h4v7',
	vent: 'M2 20 8 8l4 3 4-3 6 12ZM12 6V2m-4 3L5 2m11 3 3-3',
	fall: 'M3 4h10c4 0 6 3 6 7v4M3 8h9q3 0 3 4v4M3 12h8v3M3 20q2-3 5-1t5 0 5 0 3 0',
	deep: 'M2 6q3-3 5-1t5 0 5 0 5 0M12 10v11m-6-6 6 6 6-6'
};

export function parseCoordinates(input: string): Room | undefined {
	const match = /^([+-]?\d{1,7})(?:\s*[,/]\s*|\s+)([+-]?\d{1,7})$/.exec(input.trim().replaceAll('−', '-'));
	if (!match) return;
	const x = Number(match[1]), y = Number(match[2]);
	return surveyableRoom(x, y) ? { x, y } : undefined;
}

export function matches(guide: RoomGuide, site: Destination) {
	return guide.places.filter(p => destination(p.kind) === site);
}

function land(ctx: CanvasRenderingContext2D, guide: RoomGuide, scale: number) {
	const half = scale / 2;
	const gap = W.doorHalf * scale / size;
	ctx.strokeStyle = '#1b2823a8';
	ctx.lineWidth = Math.max(1.35, W.wallThickness * scale / size);
	ctx.beginPath();
	for (const side of [1, 2, 4, 8]) {
		if (guide.open & side) continue;
		const x = (side === 1 ? 1 : -1) * half;
		const y = (side === 8 ? 1 : -1) * half;
		if (side <= 2) {
			ctx.moveTo(x, -half); ctx.lineTo(x, -gap);
			ctx.moveTo(x, gap); ctx.lineTo(x, half);
		} else {
			ctx.moveTo(-half, y); ctx.lineTo(-gap, y);
			ctx.moveTo(gap, y); ctx.lineTo(half, y);
		}
	}
	ctx.stroke();
	ctx.fillStyle = '#192a24b8';
	ctx.lineWidth = 0.8;
	ctx.strokeStyle = '#ffeab075';
	const unit = scale / size;
	for (const ob of guide.obstacles) {
		ctx.beginPath();
		ctx.arc(unit * ob.x, -unit * ob.y, ob.r * unit, 0, Math.PI * 2);
		ctx.fill();
		ctx.stroke();
	}
}

type Pin = Required<Selection> & { u: number; v: number; active: boolean };
const clip = (v: number) => Math.max(-W.maxRoom, Math.min(W.maxRoom, v));

/** Camera coordinates are in rooms. Only relative pixel offsets pass to
 * canvas, even at the signed limits of the world. */
export function worldChart(canvas: HTMLCanvasElement, select: (room: Selection) => void, update: (guide?: RoomGuide) => void, failed: () => void, observe: (row?: Reading) => void) {
	const ctx = canvas.getContext('2d')!;
	const paths = new Map(priority.map(site => [site, new Path2D(symbols[site])]));
	const tiles = new TerrainMap(undefined, { changed: redraw, failed });
	const weather = radar(tiles, redraw, observe);
	let storms = false;
	let selected: Selection = { x: 0, y: 0 };
	let filter: Destination | undefined;
	let cx = 0, cy = 0;
	let width = 1, height = 1, scale = 145;
	let landScale = scale, fitStorms = false;
	let frame = 0;
	let pins: Pin[] = [];
	let drag: { id: number; x: number; y: number; cx: number; cy: number; moved: boolean } | undefined;
	const observer = new ResizeObserver(redraw);
	observer.observe(canvas);

	function redraw() {
		if (!frame) frame = requestAnimationFrame(draw);
	}
	function draw() {
		frame = 0;
		width = canvas.clientWidth;
		height = canvas.clientHeight;
		if (!width || !height) return;
		const dpr = Math.min(devicePixelRatio || 1, 2);
		const w = Math.round(width * dpr), h = Math.round(height * dpr);
		if (canvas.width !== w || canvas.height !== h) {
			canvas.width = w;
			canvas.height = h;
		}
		ctx.setTransform(w / width, 0, 0, h / height, 0, 0);
		ctx.fillStyle = '#102a2b';
		ctx.fillRect(0, 0, width, height);
		// Include the eye at a 100 m lookout, with space for the tools on
		// small phones. Keep a manual zoom until the user changes layers.
		if (fitStorms) scale = Math.min(145, Math.min(width, height) / 6.1);
		const min = Math.max(storms ? 48 : 68, width / 12, height / 12);
		scale = Math.max(min, Math.min(310, Math.round(scale)));
		const cols = width / scale, rows = height / scale;
		tiles.prepare(seed, cx * size, cy * size, cols * size, rows * size);
		const x0 = Math.floor(cx - cols / 2 + 0.5), x1 = Math.ceil(cx + cols / 2 - 0.5);
		const y0 = Math.floor(cy - rows / 2 + 0.5), y1 = Math.ceil(cy + rows / 2 - 0.5);
		const left = (x: number) => Math.round(width / 2 + (x - cx - 0.5) * scale);
		const top = (y: number) => Math.round(height / 2 + (cy - y - 0.5) * scale);
		const marks: Pin[] = [];
		const focus = tiles.guideAt(seed, selected.x, selected.y);
		update(focus);
		for (let y = y0; y <= y1; y++) for (let x = x0; x <= x1; x++) {
			if (!surveyableRoom(x, y)) continue;
			const u = left(x), v = top(y);
			const tile = tiles.get(seed, x, y), guide = tiles.guideAt(seed, x, y);
			const active = x === selected.x && y === selected.y;
			if (tile) ctx.drawImage(tile, u, v, scale, scale);
			ctx.strokeStyle = '#f7eecc30';
			ctx.lineWidth = 1;
			ctx.setLineDash([2, 5]);
			ctx.strokeRect(u, v, scale, scale);
			ctx.setLineDash([]);
			if (!guide) continue;
			ctx.save();
			ctx.translate(u + scale / 2, v + scale / 2);
			land(ctx, guide, scale);
			ctx.restore();
			if (storms) continue;
			const visible = filter ? [filter] : priority;
			const pin = (p: SurveyMark, site: Destination) => {
				marks.push({ x, y, u: u + scale * (0.5 + p.x / size), v: v + scale * (0.5 - p.y / size),
					site, active: active && selected.site === site });
			};
			for (const site of visible) {
				const specimens = matches(guide, site);
				if (!specimens.length) continue;
				if (active || filter || scale >= 195) specimens.forEach(p => pin(p, site));
				else pin(specimens[0], site);
				if (!filter && !active && scale < 195) break;
			}
			if (filter && !active && !matches(guide, filter).length) {
				ctx.fillStyle = '#081d24a8';
				ctx.fillRect(u, v, scale, scale);
			}
		}
		if (storms) weather.draw(ctx, cx, cy, scale, width, height);
		const u = left(selected.x), v = top(selected.y);
		ctx.lineWidth = 2;
		ctx.fillStyle = '#ffd8871a';
		ctx.fillRect(u, v, scale, scale);
		ctx.strokeStyle = gold;
		ctx.strokeRect(u + 1, v + 1, scale - 2, scale - 2);
		ctx.lineWidth = 4;
		for (const dx of [0, 1]) for (const dy of [0, 1]) {
			const a = u + 2 + dx * (scale - 4), b = v + 2 + dy * (scale - 4);
			ctx.beginPath();
			ctx.moveTo(a + (1 - 2 * dx) * 11, b);
			ctx.lineTo(a, b);
			ctx.lineTo(a, b + (1 - 2 * dy) * 11);
			ctx.stroke();
		}
		// Keep the chosen target visible even in dense village centres.
		const radius = scale < 110 ? 10 : 13;
		pins = [];
		for (const pin of marks.sort((a, b) => Number(b.active) - Number(a.active))) {
			if (pins.some(p => Math.hypot(p.u - pin.u, p.v - pin.v) < 2 * radius - 1)) continue;
			pins.push(pin);
			const tint = pin.active ? ink : filter ? gold : '#fff3ce';
			ctx.save();
			ctx.translate(pin.u, pin.v);
			ctx.beginPath();
			ctx.arc(0, 0, radius + (pin.active ? 2 : 0), 0, Math.PI * 2);
			ctx.lineWidth = pin.active ? 2 : 1;
			ctx.fillStyle = pin.active ? gold : '#0b2227ef';
			ctx.strokeStyle = tint;
			ctx.fill();
			ctx.stroke();
			ctx.scale(radius / 17, radius / 17);
			ctx.translate(-12, -12);
			ctx.lineWidth = 2;
			ctx.lineCap = ctx.lineJoin = 'round';
			ctx.stroke(paths.get(pin.site)!);
			ctx.restore();
		}
		const bar = scale * 10 / size;
		ctx.fillStyle = '#092124dd';
		ctx.fillRect(15, height - 42, bar + 59, 26);
		ctx.fillStyle = '#fff6d9';
		ctx.font = '600 11px system-ui';
		ctx.fillText('10 m', 32 + bar, height - 25);
		ctx.fillRect(25, height - 29, bar, 2);
		for (const x of [25, 25 + bar - 2]) ctx.fillRect(x, height - 33, 2, 5);
	}
	function change(next: Selection, center = true) {
		selected = next;
		if (center) { cx = next.x; cy = next.y; }
		if (storms) weather.start(selected);
		redraw();
	}
	function zoom(factor: number) {
		fitStorms = false;
		scale *= factor;
		redraw();
	}
	canvas.addEventListener('pointerdown', event => {
		if (event.button !== 0 || drag) return;
		canvas.setPointerCapture(event.pointerId);
		drag = { id: event.pointerId, x: event.clientX, y: event.clientY, cx, cy, moved: false };
	});
	canvas.addEventListener('pointermove', event => {
		if (!drag || event.pointerId !== drag.id) return;
		const dx = event.clientX - drag.x, dy = event.clientY - drag.y;
		if (!drag.moved && Math.hypot(dx, dy) < 5) return;
		drag.moved = true;
		cx = clip(drag.cx - dx / scale);
		cy = clip(drag.cy + dy / scale);
		redraw();
	});
	canvas.addEventListener('lostpointercapture', event => {
		if (drag?.id === event.pointerId) drag = undefined;
	});
	canvas.addEventListener('pointerup', event => {
		if (!drag || event.pointerId !== drag.id) return;
		const moved = drag.moved;
		drag = undefined;
		if (moved) {
			// Forecast values refer to the room at the centre of the lens.
			if (storms) select({ x: Math.round(cx), y: Math.round(cy) });
			return;
		}
		const rect = canvas.getBoundingClientRect();
		const u = event.clientX - rect.left, v = event.clientY - rect.top;
		const pin = pins.find(p => Math.hypot(u - p.u, v - p.v) <= 15);
		if (pin) return select({ x: pin.x, y: pin.y, site: pin.site });
		const x = Math.round(cx + (u - width / 2) / scale), y = Math.round(cy - (v - height / 2) / scale);
		if (surveyableRoom(x, y)) select({ x, y, site: filter });
	});
	canvas.addEventListener('wheel', event => {
		event.preventDefault();
		if (!event.deltaY) return;
		zoom(Math.exp(-Math.sign(event.deltaY) * Math.min(0.23, Math.abs(event.deltaY) / 380)));
	}, { passive: false });
	canvas.addEventListener('keydown', event => {
		if (event.altKey || event.ctrlKey || event.metaKey) return;
		const { x, y } = selected;
		switch (event.key) {
			case 'ArrowLeft': select({ x: clip(x - 1), y, site: filter }); break;
			case 'ArrowRight': select({ x: clip(x + 1), y, site: filter }); break;
			case 'ArrowUp': select({ x, y: clip(y + 1), site: filter }); break;
			case 'ArrowDown': select({ x, y: clip(y - 1), site: filter }); break;
			case '+': case '=': zoom(1.3); break;
			case '-': zoom(1 / 1.3); break;
			default: return;
		}
		event.preventDefault();
	});
	return {
		change, zoom,
		sampleFuel: tiles.sampleFuel.bind(tiles),
		show(site?: Destination) { filter = site; redraw(); },
		storms(on: boolean) {
			if (on === storms) return;
			storms = on;
			fitStorms = on;
			if (!on) {
				scale = landScale;
				weather.stop();
			} else {
				landScale = scale;
				cx = selected.x;
				cy = selected.y;
				weather.start(selected);
			}
			redraw();
		},
		dispose() {
			weather.stop();
			observer.disconnect();
			cancelAnimationFrame(frame);
			tiles.dispose();
		}
	};
}
