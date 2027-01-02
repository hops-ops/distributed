// The weapon wheel: hold R1 or Tab, point at a sector, let go. What it offers and
// what is in hand belong to the page. Nothing here stops the game or the feet.
import { activeGamepad, padPressed } from '../../shared/input.ts';
import { padLabel } from './bindings.ts';
import { facing, turn, type Sector, type Wheel } from './rack.ts';
import { icon, type Carried } from './shapes.ts';
import './wheel.css';

type Options = {
	canvas: HTMLCanvasElement;
	signal: AbortSignal;
	sectors(): readonly Sector[];
	/** What is in hand. */
	hand(): Carried;
	take(id: Carried): void;
	/** Menus, rides and the like have the controls. An open wheel closes, and nothing is taken. */
	blocked(): boolean;
	/** Whether Tab opens it here. */
	tab(): boolean;
};

const SIZE = 560;
const [INNER, OUTER] = [132, 262];
const spot = (angle: number, r: number) => `${(r * Math.sin(angle)).toFixed(1)} ${(-r * Math.cos(angle)).toFixed(1)}`;

/** A sector of the ring, with a gap to the next one. */
function slice(i: number, count: number) {
	const middle = (2 * Math.PI * i) / count,
		half = Math.PI / count;
	const edge = (r: number, side: number) => spot(middle + side * (half - 3 / r), r);
	return `M${edge(INNER, -1)}L${edge(OUTER, -1)}A${OUTER} ${OUTER} 0 0 1 ${edge(OUTER, 1)}L${edge(INNER, 1)}A${INNER} ${INNER} 0 0 0 ${edge(INNER, -1)}Z`;
}

// Names and numbers go through textContent. The rest is drawn from local tables.
export function weaponWheel(o: Options) {
	const el = document.createElement('div');
	el.className = 'wheel';
	el.hidden = true;
	el.innerHTML = `<svg viewBox="${-SIZE / 2} ${-SIZE / 2} ${SIZE} ${SIZE}" aria-hidden="true"></svg>
		<div class="wheel-ring" role="listbox" aria-label="Weapons"></div>
		<div class="wheel-hub" role="status"><small></small><b></b><span></span><i aria-hidden="true"></i></div>`;
	const chip = document.createElement('div');
	chip.className = 'wheel-chip';
	chip.hidden = true;
	chip.innerHTML = '<i aria-hidden="true"></i><span></span><kbd></kbd>';
	document.body.append(el, chip);
	const get = (root: Element, s: string) => root.querySelector<HTMLElement>(s)!;
	const [ring, hub, art] = [get(el, '.wheel-ring'), get(el, '.wheel-hub'), el.querySelector('svg')!];

	let wheel: Wheel = { open: false, sector: 0, at: [] };
	let sectors: readonly Sector[] = [];
	let key = false,
		step = 0,
		steps = 0,
		mouse = { x: 0, y: 0 };
	let quiet = false,
		drawn = '',
		shown = '';

	function build() {
		art.innerHTML = sectors.map((_, i) => `<path d="${slice(i, sectors.length)}"/>`).join('');
		ring.replaceChildren(
			...sectors.map((sector, i) => {
				const option = document.createElement('div');
				option.setAttribute('role', 'option');
				const [x, y] = spot((2 * Math.PI * i) / sectors.length, (INNER + OUTER) / 2).split(' ');
				option.style.left = `${50 + (100 * Number(x)) / SIZE}%`;
				option.style.top = `${50 + (100 * Number(y)) / SIZE}%`;
				option.innerHTML = '<i></i><small></small>';
				option.setAttribute('aria-disabled', String(!sector.items.length));
				return option;
			})
		);
	}

	function draw() {
		const now = JSON.stringify([wheel, sectors]);
		if (drawn === now) return;
		drawn = now;
		for (const [i, sector] of sectors.entries()) {
			const item = sector.items[wheel.at[i]],
				on = i === wheel.sector;
			art.children[i].classList.toggle('on', on);
			art.children[i].classList.toggle('none', !item);
			const option = ring.children[i] as HTMLElement;
			option.setAttribute('aria-selected', String(on));
			option.setAttribute('aria-label', `${sector.name}: ${item ? [item.name, item.stock].filter(Boolean).join(', ') : 'none'}`);
			get(option, 'i').innerHTML = item ? icon(item.id) : '';
			get(option, 'small').textContent = item?.stock ?? '';
		}
		const sector = sectors[wheel.sector],
			item = sector?.items[wheel.at[wheel.sector]];
		get(hub, 'small').textContent = sector?.name ?? '';
		get(hub, 'b').textContent = item?.name ?? '';
		get(hub, 'span').textContent = item?.stock ?? '';
		get(hub, 'i').innerHTML =
			sector?.items.length > 1 ? sector.items.map((_, i) => `<u${i === wheel.at[wheel.sector] ? ' class="on"' : ''}></u>`).join('') : '';
	}

	function close() {
		wheel = { ...wheel, open: false };
		key = false;
		el.hidden = true;
	}

	/** Read the pad and show it. Once for each frame, and as often as one likes. */
	function update() {
		const pad = activeGamepad(),
			standard = pad?.mapping === 'standard';
		const arrows = Number(standard && padPressed(15, pad)) - Number(standard && padPressed(14, pad));
		if (arrows !== steps) step += arrows;
		steps = arrows;
		const held = key || (standard && padPressed(5, pad) && document.hasFocus());
		if (o.blocked()) close();
		else if (held || wheel.open) {
			if (!wheel.open) {
				sectors = o.sectors();
				wheel = facing(sectors, o.hand());
				mouse = { x: 0, y: 0 };
				step = 0;
				drawn = '';
				build();
				el.hidden = false;
			}
			const [x, y] = key ? [mouse.x, mouse.y] : [pad?.axes[2] ?? 0, -(pad?.axes[3] ?? 0)];
			const next = turn(wheel, { held, x, y, step }, sectors.map((s) => s.items.length));
			if (next.open) {
				const fresh = o.sectors();
				if (fresh.length === sectors.length) sectors = fresh;
				wheel = next;
				draw();
			} else {
				const item = sectors[wheel.sector]?.items[wheel.at[wheel.sector]];
				close();
				if (item && item.id !== o.hand()) o.take(item.id);
			}
		}
		step = 0;
		// A trigger that was pressed meanwhile has to come up before it fires.
		quiet = wheel.open || (quiet && (pad?.buttons[7]?.value ?? 0) > 0.05);
		label(standard);
	}

	function label(pad: boolean) {
		const hand = o.hand();
		const item = o.blocked() || wheel.open ? undefined : o.sectors().flatMap((s) => s.items).find((i) => i.id === hand && i.use);
		const text = item?.use ? padLabel(pad ? item.use.pad : item.use.keys) : '';
		if (shown === (item?.name ?? '') + text) return;
		shown = (item?.name ?? '') + text;
		chip.hidden = !item;
		if (!item) return;
		get(chip, 'i').innerHTML = icon(item.id);
		get(chip, 'span').textContent = item.name;
		get(chip, 'kbd').textContent = text;
	}

	const capture = { capture: true, passive: false, signal: o.signal };
	window.addEventListener(
		'keydown',
		(e) => {
			if (wheel.open && e.code.startsWith('Arrow')) {
				// Without a mouse: round the ring, and through a sector.
				const [dx, dy] = [Number(e.code === 'ArrowRight') - Number(e.code === 'ArrowLeft'), Number(e.code === 'ArrowDown') - Number(e.code === 'ArrowUp')];
				const sizes = sectors.map((s) => s.items.length),
					count = sizes.length;
				let sector = wheel.sector;
				if (dx) do sector = (sector + dx + count) % count;
				while (!sizes[sector]);
				wheel = { ...wheel, sector };
				mouse = { x: 0, y: 0 };
				step += dy;
				e.preventDefault();
				e.stopImmediatePropagation();
			}
			// The browser keeps the key while something else has the focus.
			const free = document.activeElement === null || document.activeElement === document.body || document.activeElement === o.canvas;
			if (e.code !== 'Tab' || e.shiftKey || e.ctrlKey || e.metaKey || e.altKey || !(key || (free && o.tab() && !o.blocked()))) return;
			e.preventDefault();
			key = true;
			update();
		},
		capture
	);
	window.addEventListener(
		'keyup',
		(e) => {
			if (e.code !== 'Tab' || !key) return;
			key = false;
			update();
		},
		capture
	);
	window.addEventListener(
		'mousemove',
		(e) => {
			if (!wheel.open) return;
			e.stopImmediatePropagation();
			if (document.pointerLockElement) {
				const [x, y] = [mouse.x + e.movementX / 90, mouse.y - e.movementY / 90];
				const far = Math.max(1, Math.hypot(x, y));
				mouse = { x: x / far, y: y / far };
			} else mouse = { x: (e.clientX - innerWidth / 2) / INNER, y: (innerHeight / 2 - e.clientY) / INNER };
		},
		capture
	);
	window.addEventListener(
		'wheel',
		(e) => {
			if (!wheel.open) return;
			e.preventDefault();
			e.stopImmediatePropagation();
			step += Math.sign(e.deltaY);
		},
		capture
	);
	for (const press of ['pointerdown', 'mousedown', 'click'] as const)
		window.addEventListener(
			press,
			(e) => {
				if (!wheel.open) return;
				e.preventDefault();
				e.stopImmediatePropagation();
			},
			capture
		);
	window.addEventListener('blur', close, { signal: o.signal });
	o.signal.addEventListener(
		'abort',
		() => {
			el.remove();
			chip.remove();
		},
		{ once: true }
	);
	return {
		update,
		get open() {
			return wheel.open;
		},
		/** The trigger belongs to the wheel, and for as long as it stays down after that. */
		get quiet() {
			return quiet;
		},
		/** One charge for each pull of the trigger. */
		spent() {
			quiet = true;
		}
	};
}
