import { PIT_WORLD as W, type StormChart } from '#mobpit';
import type { StormReply, TerrainMap } from '../mobpit/map-tiles.ts';
import { conditions, lookout, type Room } from './forecast.ts';

const side = 65, cell = 10, size = W.roomSize;
const stops = [
	[0, 18, 56, 76, 0], [0.06, 28, 126, 167, 22], [0.25, 37, 163, 214, 118],
	[0.48, 37, 229, 216, 158], [0.72, 225, 231, 121, 170], [1, 255, 142, 80, 202]
];

function rainMap(chart: StormChart) {
	const map = document.createElement('canvas');
	map.width = map.height = side;
	const ctx = map.getContext('2d')!;
	const image = ctx.createImageData(side, side);
	for (let i = 0; i < chart.rain.length; i++) {
		const f = chart.rain[i] / 255;
		let j = 1;
		while (j < stops.length - 1 && stops[j][0] < f) ++j;
		const a = stops[j - 1], b = stops[j], u = (f - a[0]) / (b[0] - a[0]);
		for (let c = 0; c < 4; ++c) image.data[i * 4 + c] = a[c + 1] + u * (b[c + 1] - a[c + 1]);
	}
	ctx.putImageData(image, 0, 0);
	return map;
}

// Keep the terrain readable through heavy rain. Isolines give the shower
// edges definition even on screens where blues are difficult to distinguish.
function contour(chart: StormChart, level: number) {
	const path = new Path2D(), r = chart.rain;
	const corners = [[0, 0], [1, 0], [1, 1], [0, 1]];
	for (let y = 0; y < side - 1; y++) for (let x = 0; x < side - 1; x++) {
		const i = y * side + x;
		const values = [r[i], r[i + 1], r[i + side + 1], r[i + side]];
		let start = true;
		// Pair ambiguous saddle crossings around the isolated corners.
		const high = values[0] >= level;
		const inside = values[0] + values[1] + values[2] + values[3] >= 4 * level;
		for (let j = 0; j < 4; j++) {
			const a = (j + Number(high !== inside)) % 4, b = (a + 1) % 4;
			if ((values[a] < level) === (values[b] < level)) continue;
			const t = (level - values[a]) / (values[b] - values[a]);
			const u = x + corners[a][0] + t * (corners[b][0] - corners[a][0]);
			const v = y + corners[a][1] + t * (corners[b][1] - corners[a][1]);
			if (start) path.moveTo(u, v);
			else path.lineTo(u, v);
			start = !start;
		}
	}
	return path;
}

function drawTrack(ctx: CanvasRenderingContext2D, path: [number, number][], metre: number) {
	const [x, y] = path[0];
	const ribbon = new Path2D();
	ribbon.moveTo(x, y);
	for (const p of path.slice(1)) ribbon.lineTo(...p);
	ctx.lineCap = 'round';
	ctx.lineWidth = 14 * metre;
	ctx.strokeStyle = '#ef653959';
	ctx.stroke(ribbon);
	ctx.lineWidth = 4;
	ctx.strokeStyle = '#142228bd';
	ctx.stroke(ribbon);
	ctx.strokeStyle = '#fff4cc';
	ctx.setLineDash([6, 6]);
	ctx.lineWidth = 1.8;
	ctx.stroke(ribbon);
	ctx.setLineDash([]);
	for (let i = 2; i < path.length; i += 2) {
		const [a, b] = path[i];
		ctx.beginPath();
		ctx.arc(a, b, 4, 0, 2 * Math.PI);
		ctx.fillStyle = '#182a2a';
		ctx.strokeStyle = '#fff4cc';
		ctx.fill();
		ctx.stroke();
		if (i === path.length - 1) {
			ctx.save();
			ctx.translate(a, b);
			ctx.rotate(Math.atan2(b - path[i - 1][1], a - path[i - 1][0]));
			ctx.beginPath();
			ctx.moveTo(-5, -6);
			ctx.lineTo(4, 0);
			ctx.lineTo(-5, 6);
			ctx.lineWidth = 3;
			ctx.stroke();
			ctx.restore();
		}
	}
	ctx.save();
	ctx.translate(x, y);
	ctx.lineWidth = 2;
	ctx.beginPath();
	ctx.arc(0, 0, 7 * metre, 0, 2 * Math.PI);
	ctx.fillStyle = '#e9502b7a';
	ctx.fill();
	ctx.strokeStyle = '#ffd181';
	ctx.stroke();
	ctx.beginPath();
	ctx.arc(0, 0, 13, 0, 2 * Math.PI);
	ctx.fillStyle = '#652f27';
	ctx.fill();
	ctx.stroke();
	ctx.beginPath();
	for (let i = 0; i < 3; ++i) {
		ctx.moveTo(0, 3);
		ctx.bezierCurveTo(6, 3, 8, -4, 6, -7);
		ctx.rotate(2 * Math.PI / 3);
	}
	ctx.strokeStyle = '#fff7e3';
	ctx.stroke();
	ctx.restore();
}

function assemble(reply: StormReply) {
	const layer = rainMap(reply.chart);
	const light = contour(reply.chart, 46), heavy = contour(reply.chart, 161);
	return { reply, layer, light, heavy };
}

export type Reading = ReturnType<typeof conditions> & { job: Room; watch?: Room };

/** A new sample replaces the previous chart once per second. Closing the
 * map releases the clock and dropping out of Storms stops all sampling. */
export function radar(tiles: TerrainMap, redraw: () => void, observe: (row?: Reading) => void) {
	let timer: ReturnType<typeof setInterval> | undefined;
	let frame: ReturnType<typeof assemble> | undefined;
	let center: Room | undefined;
	const matches = (p: Room) => p.x === center?.x && p.y === center.y;
	function expired(second: number) { return Math.abs(second - Date.now() / 1000) > 4; }
	function request() {
		if (!center || document.hidden) return;
		const second = Math.floor(Date.now() / 1000);
		if (frame && expired(frame.reply.job.second)) {
			frame = undefined;
			observe();
			redraw();
		}
		if (frame?.reply.job.second === second && matches(frame.reply.job)) return;
		tiles.sampleStorm({ seed: W.defaultSeed, ...center, second }, reply => {
			if (!matches(reply.job) || expired(reply.job.second)) {
				request();
				return;
			}
			frame = assemble(reply);
			observe({ ...conditions(reply), job: reply.job, watch: lookout(reply) });
			redraw();
		});
	}
	function stop() {
		if (timer !== undefined) clearInterval(timer);
		document.removeEventListener('visibilitychange', request);
		timer = undefined;
		frame = undefined;
		center = undefined;
	}
	function start(room: Room) {
		if (matches(room)) return;
		center = { x: room.x, y: room.y };
		observe();
		if (timer === undefined) {
			timer = setInterval(request, 1000);
			document.addEventListener('visibilitychange', request);
		}
		request();
	}
	function draw(ctx: CanvasRenderingContext2D, cx: number, cy: number, scale: number, width: number, height: number) {
		if (!frame || !center || expired(frame.reply.job.second)) return;
		const { reply, layer, light, heavy } = frame;
		const x = width / 2 + (reply.job.x - cx) * scale, y = height / 2 - (reply.job.y - cy) * scale;
		const metre = scale / size, step = cell * metre;
		ctx.save();
		ctx.fillStyle = '#061c28a1';
		ctx.fillRect(0, 0, width, height);
		ctx.save();
		ctx.translate(x - step * (side - 1) / 2, y - step * (side - 1) / 2);
		ctx.scale(step, step);
		ctx.imageSmoothingEnabled = true;
		ctx.drawImage(layer, -0.5, -0.5, side, side);
		ctx.lineWidth = 1 / step;
		ctx.strokeStyle = '#8fede89e';
		ctx.stroke(light);
		ctx.strokeStyle = '#fff5b690';
		ctx.stroke(heavy);
		ctx.restore();
		for (const track of reply.chart.paths) {
			const path = track.points.map(p => [x + p.x / 10 * metre, y - p.y / 10 * metre] as [number, number]);
			if (path.some(([px, py]) => px > -scale && px < width + scale && py > -scale && py < height + scale))
				drawTrack(ctx, path, metre);
		}
		ctx.restore();
	}
	return { start, stop, draw };
}
