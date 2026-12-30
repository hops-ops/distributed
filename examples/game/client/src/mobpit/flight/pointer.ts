/** When seated, a left drag deflects a spring-centred stick. Starting
 * the drag anywhere on the canvas sets its neutral point. A right drag
 * is free look, including in the cockpit. Leave the walking orbit alone. */
export function flightPointer(canvas: HTMLCanvasElement, signal: AbortSignal, seated: () => boolean,
	look: (dx: number, dy: number) => void) {
	const stick = { x: 0, y: 0 };
	let drag: { id: number; look: boolean; x: number; y: number; radius: number } | undefined;
	const ring = document.createElement('div');
	ring.className = 'ks-stick';
	const dot = document.createElement('i');
	ring.append(dot);
	const release = () => {
		if (!drag) return;
		drag = undefined;
		stick.x = stick.y = 0;
		ring.remove();
	};
	const end = (event: PointerEvent) => {
		if (event.pointerId === drag?.id) release();
	};
	const options = { signal, capture: true };
	canvas.addEventListener('contextmenu', event => { if (seated()) event.preventDefault(); }, options);
	canvas.addEventListener('pointerdown', event => {
		if (drag || !seated() || event.pointerType !== 'mouse' || !(event.button === 0 || event.button === 2)) return;
		event.stopImmediatePropagation();
		event.preventDefault();
		if (document.pointerLockElement !== canvas) canvas.setPointerCapture(event.pointerId);
		const radius = Math.min(100, Math.max(46, canvas.clientHeight * .12));
		drag = { id: event.pointerId, look: event.button === 2, x: 0, y: 0, radius };
		if (!drag.look) {
			ring.style.width = ring.style.height = radius * 2 + 'px';
			ring.style.left = event.clientX + 'px';
			ring.style.top = event.clientY + 'px';
			dot.style.transform = '';
			document.body.append(ring);
		}
	}, options);
	canvas.addEventListener('pointermove', event => {
		if (event.pointerId !== drag?.id) return;
		if (!seated() || !(event.buttons & (drag.look ? 2 : 1))) return release();
		if (drag.look) return look(event.movementX, event.movementY);
		drag.x += event.movementX / drag.radius;
		drag.y += event.movementY / drag.radius;
		const length = Math.hypot(drag.x, drag.y);
		const scale = Math.max(length, 1);
		drag.x /= scale;
		drag.y /= scale;
		const gain = length <= .06 ? 0 : Math.min(1, (length - .06) / .94) / Math.min(length, 1);
		stick.x = drag.x * gain;
		stick.y = drag.y * gain;
		dot.style.transform = `translate(${drag.x * drag.radius}px, ${drag.y * drag.radius}px)`;
	}, options);
	window.addEventListener('pointerup', end, options);
	window.addEventListener('pointercancel', end, options);
	canvas.addEventListener('lostpointercapture', end, options);
	window.addEventListener('blur', release, options);
	document.addEventListener('pointerlockchange', release, options);
	signal.addEventListener('abort', release, { once: true });
	return { stick, dragging: () => !!drag, release };
}
