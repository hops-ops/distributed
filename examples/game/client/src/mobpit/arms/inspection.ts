// The same projection is used for every interaction. Zoom after projection
// keeps a rotated stock away from the near clip plane. Pan is measured in
// CSS pixels so the point under the wheel or pinch stays under the finger.
export function inspection(surface: HTMLElement) {
	let yaw = 0,
		tilt = 0,
		x = 0,
		y = 0,
		scale = 1;
	const pointers = new Map<number, PointerEvent>();
	const rotate = (dx: number, dy: number) => {
		yaw = (yaw + dx) % 360;
		tilt = Math.min(90, Math.max(-90, tilt + dy));
		surface.toggleAttribute('data-tilted', Math.abs(tilt) > 15);
	};
	const pan = (dx: number, dy: number) => {
		const clamp = (v: number, extent: number) => {
			const limit = 0.5 * (scale - 1) * extent;
			return Math.min(limit, Math.max(-limit, v));
		};
		x = clamp(x + dx, surface.clientWidth);
		y = clamp(y + dy, surface.clientHeight);
	};
	function zoom(factor: number, px?: number, py?: number) {
		const next = Math.max(1, Math.min(4, scale * factor));
		if (next === scale) return;
		const rect = surface.getBoundingClientRect();
		const dx = px === undefined ? 0 : px - rect.x - rect.width / 2;
		const dy = py === undefined ? 0 : py - rect.y - rect.height / 2;
		const diff = next / scale - 1;
		scale = next;
		pan((x - dx) * diff, (y - dy) * diff);
		surface.dataset.zoom = scale.toFixed(1);
	}
	function reset() {
		yaw = tilt = x = y = 0;
		scale = 1;
		delete surface.dataset.zoom;
		surface.removeAttribute('data-tilted');
	}
	surface.ondblclick = reset;
	surface.oncontextmenu = (e) => e.preventDefault();
	surface.addEventListener(
		'wheel',
		(e) => {
			e.preventDefault();
			const delta = e.deltaY * (e.deltaMode === 0 ? 1 : 16);
			zoom(Math.exp(-delta * 0.0018), e.clientX, e.clientY);
		},
		{ passive: false }
	);
	surface.onpointerdown = (e) => {
		surface.setPointerCapture(e.pointerId);
		pointers.set(e.pointerId, e);
	};
	surface.onlostpointercapture = (e) => pointers.delete(e.pointerId);
	surface.onpointermove = (e) => {
		const previous = pointers.get(e.pointerId);
		if (!previous) return;
		pointers.set(e.pointerId, e);
		const dx = e.clientX - previous.clientX,
			dy = e.clientY - previous.clientY;
		if (pointers.size === 2) {
			const anchor = Array.from(pointers.values()).find((p) => p.pointerId !== e.pointerId)!;
			const distance = (a: PointerEvent) => Math.max(1, Math.hypot(a.clientX - anchor.clientX, a.clientY - anchor.clientY));
			zoom(
				distance(e) / distance(previous),
				(previous.clientX + anchor.clientX) / 2,
				(previous.clientY + anchor.clientY) / 2
			);
			pan(dx / 2, dy / 2);
		} else if (e.shiftKey || e.buttons & 2) pan(dx, dy);
		else rotate(-dx * 0.55, dy * 0.55);
	};
	surface.onkeydown = (e) => {
		if (e.key === 'Home') reset();
		else if (['+', '=', '-'].includes(e.key)) zoom(e.key === '-' ? 0.8 : 1.25);
		else if (e.key.startsWith('Arrow')) {
			const dx = e.key === 'ArrowLeft' ? -1 : e.key === 'ArrowRight' ? 1 : 0;
			const dy = e.key === 'ArrowUp' ? -1 : e.key === 'ArrowDown' ? 1 : 0;
			if (e.shiftKey) pan(dx * 24, dy * 24);
			else rotate(dx * 10, dy * 10);
		} else return;
		e.preventDefault();
		e.stopPropagation();
	};
	return {
		rotate,
		zoom,
		pan,
		reset,
		get rotation() {
			return [yaw, tilt];
		},
		get projection() {
			return [(2 * x) / window.innerWidth, (-2 * y) / window.innerHeight, scale];
		}
	};
}
