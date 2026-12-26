/** Read the same routed water as the local room. Time navigation only
 * changes the inspection cursor, never simulation or preview settings. */
export type Station = { waterForecast(): Float32Array };

function relative(seconds: number) {
	if (seconds === 0) return 'Now';
	return '+' + Math.floor(seconds / 60) + ':' + String(seconds % 60).padStart(2, '0');
}

function offset(metres: number) {
	const cm = Math.round(metres * 100);
	return (cm > 0 ? '+' : cm < 0 ? '−' : '') + Math.abs(cm) + ' cm';
}

export function outlook(station: HTMLElement, signal: AbortSignal) {
	const element = document.createElement('div');
	element.className = 'basin-chart';
	element.innerHTML = `
		<div class="basin-key"><span>Water level</span><span>Rain</span><span>Snow</span><span>Drag · 3 min</span></div>
		<div class="basin-plot">
			<svg viewBox="-5 -3 280 65" preserveAspectRatio="none" aria-hidden="true">
				<path class="basin-grid" d="M0 0H270M0 26H270M0 52H270M90 0V60M180 0V60"/>
				<path class="basin-rain"/><path class="basin-snow"/>
				<path class="basin-fill"/><path class="basin-line"/>
				<g><path d="M0 0V59"/><circle r="3.3"/></g>
			</svg>
			<input type="range" aria-label="Inspect the shared water forecast" title="Drag or use the arrow keys to inspect water level over the next three minutes" min="0" max="45" step="1" value="0"/>
		</div>
		<div class="basin-cursor"><strong></strong><span></span></div>`;
	station.append(element);
	const get = (name: string) => element.querySelector<SVGPathElement>('.basin-' + name)!;
	const input = element.querySelector('input')!;
	const cursor = element.querySelector('g')!;
	const dot = cursor.querySelector('circle')!;
	const at = element.querySelector('.basin-cursor strong')!;
	const detail = element.querySelector('.basin-cursor span')!;
	const stride = 6;
	let data: Float32Array | undefined;
	let last: Station | undefined;
	let refreshed = -1;
	const x = (i: number) => 270 * i / Number(input.max);
	// The shared catchment ranges from −4 to +26 cm. Leave the axis
	// fixed so the player can compare water heights between rooms.
	const y = (metres: number) => Math.round(520 - 2000 * metres) / 10;
	function inspect() {
		if (!data?.length) return;
		const index = input.valueAsNumber;
		const i = index * stride;
		const level = data[i + 1];
		cursor.setAttribute('transform', 'translate(' + x(index) + ',0)');
		dot.setAttribute('cy', String(y(level)));
		const time = relative(data[i]);
		const rain = data[i + 2];
		const snow = data[i + 3];
		const runoff = data[i + 4] > 0.05 ? 'meltwater' : data[i + 5] > 0.05 ? 'overflow' : '';
		const sky = rain + snow < 0.07 ? 'dry' : snow > rain ? 'snow' : rain > 0.55 ? 'heavy rain' : 'rain';
		const label = [offset(level), sky, runoff].filter(Boolean).join(' · ');
		at.textContent = time;
		detail.textContent = label;
		input.setAttribute('aria-valuetext', time + ', ' + label);
	}
	input.addEventListener('input', inspect, { signal });
	return {
		input,
		reset() {
			input.value = '0';
			refreshed = -1;
			inspect();
		},
		update(view: Station, now: number) {
			if (view === last && now >= refreshed && now - refreshed < 1) return;
			data = view.waterForecast();
			if (data.length < stride * 2 || data.length % stride !== 0) return;
			refreshed = now;
			last = view;
			input.max = String(data.length / stride - 1);
			let line = '', rain = '', snow = '';
			for (let i = 0; i < data.length; i += stride) {
				const h = Math.round(data[i + 2] * 57);
				const k = Math.round(data[i + 3] * 57);
				const u = x(i / stride);
				if (h) rain += 'M' + u + ' 60v-' + h;
				if (k) snow += 'M' + u + ' ' + (60 - h) + 'v-' + k;
				line += (i ? 'L' : 'M') + u + ' ' + y(data[i + 1]);
			}
			get('rain').setAttribute('d', rain);
			get('snow').setAttribute('d', snow);
			get('fill').setAttribute('d', line + 'V60H0Z');
			get('line').setAttribute('d', line);
			inspect();
		}
	};
}
