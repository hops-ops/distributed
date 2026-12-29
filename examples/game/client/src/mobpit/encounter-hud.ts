import type { MobPitClient } from './client.ts';
import { rarity, runLines, summary, type RunLines, type RunState } from './encounter.ts';
import { itemName } from './outfit.ts';
import './encounter.css';

type Options = {
	pit: MobPitClient;
	/** The page's top-centre column of banners: the run's banner joins it. */
	stack: HTMLElement;
	signal: AbortSignal;
	/** Another surface owns the keyboard (a dialog, a pause). */
	blocked: () => boolean;
	/** Whether arena item `item` is already worn. */
	worn: (item: number) => boolean;
	/** Quick Equip. False when it cannot be asked for right now. */
	equip: (item: number) => boolean;
};

const hex = (color: number) => '#' + color.toString(16).padStart(6, '0');

/** The arena's banner, its loot toast and its end-of-run card. Every text
 * that did not come from this file is assigned through textContent. */
export function encounterHud({ pit, stack, signal, blocked, worn, equip }: Options) {
	const node = <K extends keyof HTMLElementTagNameMap>(tag: K, cls: string, parent: HTMLElement) => {
		const el = document.createElement(tag);
		el.className = cls;
		parent.append(el);
		return el;
	};
	const banner = node('div', 'pit-run', stack);
	stack.prepend(banner);
	banner.setAttribute('role', 'status');
	banner.hidden = true;
	const title = node('b', '', banner);
	const detail = node('span', '', banner);

	const toast = node('div', 'pit-loot', document.body);
	toast.setAttribute('role', 'status');
	toast.hidden = true;
	const tier = node('small', '', toast);
	const found = node('b', '', toast);
	const note = node('span', '', toast);
	const wear = node('button', '', toast);
	wear.type = 'button';
	wear.innerHTML = 'Equip <kbd>J</kbd>';

	const card = node('section', 'pit-card', document.body);
	card.setAttribute('aria-label', 'Run summary');
	card.hidden = true;
	const heading = node('h2', '', card);
	const rows = node('dl', '', card);
	const again = node('button', '', card);
	again.type = 'button';
	const close = node('button', 'pit-card-close', card);
	close.type = 'button';
	close.textContent = '×';
	close.setAttribute('aria-label', 'Close run summary');

	let lines: RunLines | undefined;
	let dead = false;
	let asked = false;
	let item: number | undefined;
	let toastTimer = 0;

	const hideToast = () => {
		clearTimeout(toastTimer);
		toast.hidden = true;
		item = undefined;
	};
	const quickEquip = () => {
		if (item === undefined || wear.hidden || blocked()) return;
		if (equip(item)) hideToast();
		else note.textContent = dead ? 'Down · press J again once you are back' : 'Cannot equip right now · U opens your character';
	};
	const ready = () => {
		if (lines?.ready && !dead && !blocked()) asked = true;
	};

	wear.addEventListener('click', quickEquip);
	again.addEventListener('click', () => {
		ready();
		again.blur();
	});
	close.addEventListener('click', () => {
		card.hidden = true;
	});
	window.addEventListener('keydown', event => {
		if (event.repeat || event.metaKey || event.ctrlKey || event.altKey || blocked() ||
			(event.target instanceof Element && event.target.closest('input, textarea, select, button, [contenteditable=true]'))) return;
		if (event.code === 'Enter' && lines?.ready) {
			event.preventDefault();
			ready();
		} else if (event.code === 'KeyJ' && !toast.hidden && !wear.hidden) {
			event.preventDefault();
			quickEquip();
		}
	}, { signal });

	pit.on('loot', (event, zone) => {
		if (signal.aborted || zone !== pit.room()) return;
		const grade = rarity(event.rarity);
		item = event.item;
		toast.style.setProperty('--rarity', hex(grade.color));
		tier.textContent = grade.name;
		found.textContent = itemName(event.item);
		const settled = event.status === 'owned' || event.status === 'kept';
		note.textContent = event.status === 'owned' ? 'Yours now' :
			event.status === 'kept' ? 'You already own one' :
			event.status === 'failed' ? 'Lost · the pickup was not saved' : 'Picked up…';
		wear.hidden = !settled || worn(event.item);
		toast.dataset.status = event.status;
		toast.hidden = false;
		clearTimeout(toastTimer);
		toastTimer = window.setTimeout(hideToast, wear.hidden ? 4500 : 14_000);
	});
	pit.on('run', (event, zone) => {
		if (signal.aborted || zone !== pit.room()) return;
		const end = summary(event);
		card.dataset.outcome = end.won ? 'victory' : 'wipe';
		heading.textContent = end.title;
		rows.replaceChildren(...end.rows.map(([label, value]) => {
			const pair = document.createElement('div');
			const dt = document.createElement('dt');
			const dd = document.createElement('dd');
			dt.textContent = label;
			dd.textContent = value;
			pair.append(dt, dd);
			return pair;
		}));
		again.innerHTML = (end.won ? 'Go deeper' : 'Run again') + ' <kbd>Enter</kbd>';
		card.hidden = false;
	});

	signal.addEventListener('abort', () => {
		clearTimeout(toastTimer);
		banner.remove();
		toast.remove();
		card.remove();
	}, { once: true });

	return {
		/** Once a frame: the room's run and whether this player is down. */
		update(state: RunState | undefined, down: boolean): void {
			dead = down;
			lines = runLines(state);
			banner.toggleAttribute('hidden', lines === undefined);
			if (lines === undefined) {
				if (!card.hidden) card.hidden = true;
				asked = false;
				return;
			}
			// A new run is announced: the last one's card has been read. Not
			// "while a wave is on": the summary arrives a moment before the
			// view says the run is over.
			if (banner.dataset.phase !== lines.phase) {
				if (lines.phase === 'telegraph' && state?.wave === 1) card.hidden = true;
				banner.dataset.phase = lines.phase;
			}
			if (title.textContent !== lines.title) title.textContent = lines.title;
			const text = down && lines.ready ? 'Respawning…' : lines.detail;
			if (detail.textContent !== text) detail.textContent = text;
			again.toggleAttribute('disabled', down);
		},
		/** True once after the player asked to start, ready up or run again. */
		takeReady(): boolean {
			const was = asked;
			asked = false;
			return was;
		}
	};
}
