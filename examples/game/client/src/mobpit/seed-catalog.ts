import { BUTTON } from '#mobpit';
import './seed-catalog.css';

export type Bed = { plot: number; name: string; seconds: number; remaining: number; within: boolean };
type Seed = [id: number, name: string, botanical: string];
const groups = [
	{ name: 'Roots', from: 1, to: 10 },
	{ name: 'Fruit', from: 11, to: 19 },
	{ name: 'Greens', from: 20, to: 31 }
];

/** The catalogue is a local preference until Plant is pressed at an open
 * bed. Only the room can replace a crop or grant another planting window. */
export function seedCatalog(layer: HTMLElement, list: () => string, signal: AbortSignal) {
	const offer = document.createElement('button');
	offer.type = 'button';
	offer.className = 'seed-offer';
	offer.setAttribute('aria-haspopup', 'dialog');
	offer.hidden = true;
	layer.append(offer);
	const panel = document.createElement('dialog');
	panel.className = 'seed-catalog';
	panel.setAttribute('aria-labelledby', 'seed-title');
	panel.innerHTML = `
		<header><div><small>Kitchen garden</small><h2 id="seed-title">Seed collection</h2></div>
			<button type="button" aria-label="Close seed collection">×</button></header>
		<div class="seed-tabs" role="group" aria-label="Crop types"></div>
		<div class="seed-grid" role="group" aria-label="Choose a seed"></div>
		<footer>
			<div class="seed-choice"><div><strong></strong><i></i></div><button type="button"></button></div>
			<div class="seed-hint"></div>
		</footer>`;
	document.body.append(panel);
	const tabs = panel.querySelector<HTMLElement>('.seed-tabs')!;
	const grid = panel.querySelector<HTMLElement>('.seed-grid')!;
	const bedLabel = panel.querySelector('small')!;
	const cultivar = panel.querySelector('strong')!;
	const subtitle = panel.querySelector('i')!;
	const hint = panel.querySelector<HTMLElement>('.seed-hint')!;
	const commit = panel.querySelector<HTMLButtonElement>('footer button')!;
	let bed: Bed | undefined;
	let seeds: Seed[] | undefined;
	let selected: Seed | undefined;
	let pending = 0;
	let page = 0;
	let room = '';

	function refresh() {
		if (!selected || !panel.open) return;
		const open = !!bed?.remaining;
		const canPlant = open && !!bed?.within;
		bedLabel.textContent = bed ? 'Kitchen garden  /  Bed ' + (bed.plot + 1) : 'Kitchen garden';
		cultivar.textContent = selected[1];
		subtitle.textContent = selected[2];
		commit.textContent = canPlant ? 'Plant now' : 'Keep selection';
		hint.textContent = !bed ? 'Find a garden with L. Harvest with F to open a bed for 15 seconds.'
			: canPlant ? bed.remaining + ' s to replant · Ready in ' + bed.seconds + ' s · Replaces ' + bed.name
			: open ? 'Step onto bed ' + (bed.plot + 1) + ' to plant · ' + bed.remaining + ' s left'
			: 'Harvest the ' + bed.name.toLowerCase() + ' with F to open this bed for 15 seconds.';
	}

	function select(seed: Seed) {
		selected = seed;
		for (const item of grid.querySelectorAll('button')) {
			const current = item.value === String(seed[0]);
			item.setAttribute('aria-pressed', String(current));
			item.tabIndex = current ? 0 : -1;
		}
		refresh();
	}

	function browse(index: number) {
		page = index;
		const { from, to } = groups[index];
		for (const item of tabs.querySelectorAll('button')) item.setAttribute('aria-pressed', String(item.value === String(index)));
		const options = seeds!.filter(([id]) => id >= from && id <= to);
		grid.replaceChildren();
		for (const seed of options) {
			const [id, name] = seed;
			const item = document.createElement('button');
			item.type = 'button';
			item.value = String(id);
			const art = document.createElement('span');
			const n = id - 1;
			art.style.backgroundPosition = (n % 8) * 100 / 7 + '% ' + Math.floor(n / 8) * 100 / 3 + '%';
			item.append(art, name);
			item.onclick = () => select(seed);
			grid.append(item);
		}
		select(options.find(([id]) => id === selected?.[0]) ?? options[0]);
	}

	for (const [index, group] of groups.entries()) {
		const button = document.createElement('button');
		button.type = 'button';
		button.value = String(index);
		button.textContent = group.name;
		button.onclick = () => browse(index);
		tabs.append(button);
	}

	function open() {
		if (panel.open) return;
		if (document.pointerLockElement) document.exitPointerLock();
		seeds ??= JSON.parse(list()) as Seed[];
		panel.showModal();
		browse(page);
		grid.querySelector('button[aria-pressed=true]')?.scrollIntoView({ block: 'nearest' });
		grid.querySelector<HTMLButtonElement>('button[aria-pressed=true]')?.focus({ preventScroll: true });
	}

	offer.onclick = open;
	panel.querySelector('header button')!.addEventListener('click', () => panel.close());
	commit.onclick = () => {
		if (selected && bed?.within && bed.remaining) {
			pending = (selected[0] * BUTTON.seedOne) | ((bed.plot + 1) * BUTTON.bedOne);
		}
		panel.close();
	};
	panel.addEventListener('keydown', event => {
		// Chromium can still target the closing button until the next
		// frame. Let movement resume on the first key after close().
		if (!panel.open) return;
		// Keep arrow key navigation, game shortcuts and combat separate.
		event.stopPropagation();
		if (event.code === 'KeyI' && !event.repeat) panel.close();
		if (event.altKey || event.ctrlKey || event.metaKey) return;
		if (/^Digit[1-3]$/.test(event.code)) {
			browse(Number(event.code.at(-1)) - 1);
			grid.querySelector<HTMLButtonElement>('button[aria-pressed=true]')?.focus();
		}
		if (!grid.contains(event.target as Node)) return;
		const delta = { ArrowLeft: -1, ArrowRight: 1, ArrowUp: -4, ArrowDown: 4 }[event.key];
		if (delta === undefined) return;
		event.preventDefault();
		const items = [...grid.querySelectorAll('button')];
		const index = items.findIndex(item => item.tabIndex === 0);
		const next = items[(index + delta + items.length) % items.length];
		next.click();
		next.focus();
	});
	signal.addEventListener('abort', () => { panel.close(); panel.remove(); }, { once: true });
	return {
		open,
		browsing: () => panel.open,
		update(next: Bed | null | undefined, current: string, unavailable: boolean) {
			if (unavailable || current !== room || next?.plot !== bed?.plot || !next?.remaining || !next.within) pending = 0;
			if (unavailable || current !== room) panel.close();
			room = current;
			bed = next ?? undefined;
			offer.toggleAttribute('hidden', !bed?.remaining || unavailable);
			if (!offer.hidden && bed) {
				offer.toggleAttribute('disabled', !bed.within);
				offer.textContent = (bed.within ? 'I  Choose seeds' : 'Step closer to plant') + ' · ' + bed.remaining + ' s';
			}
			refresh();
		},
		take() {
			const buttons = pending;
			pending = 0;
			return buttons;
		}
	};
}
