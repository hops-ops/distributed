import type { PlayerFields } from '#mobpit';
import { CompanionOrders, petCoat, petKind } from './companion-input.ts';
import { activeGamepad } from '../shared/input.ts';
import './companion.css';

type Owner = Pick<PlayerFields, 'pet' | 'level' | 'petStatus' | 'dead' | 'drive' | 'hp'>;

const species = [
	{
		name: 'Ember', animal: 'Hawk', attack: 'Talons', power: 'Stoop',
		hint: 'Dive at an enemy within 8\u00a0m', trait: '+5 vs enemies at ⅓ HP or less',
		icon: 'M1 3q6 0 11 7Q17 3 23 3l-4 5 3-1-5 5 3-1-5 4-3 6-3-6-5-4 3 1-5-5 3 1z'
	},
	{
		name: 'Rime', animal: 'Owl', attack: 'Silent rush', power: 'Mend',
		hint: 'Restore your health', trait: 'Interrupts ordinary enemies before a slam',
		icon: 'M3 2l6 3q3-1 6 0l6-3-1 9q-2 9-8 11Q6 20 4 11zM5 9a3 3 0 1 0 6 0 3 3 0 1 0-6 0m8 0a3 3 0 1 0 6 0 3 3 0 1 0-6 0M10 13l2 3 2-3z'
	},
	{
		name: 'Bramble', animal: 'Dog', attack: 'Bite', power: 'Guard',
		coats: [['Sable', '#583931', '#d7924f'], ['Black and tan', '#20212b', '#bb8049'], ['Frost', '#8895a2', '#eeeae1']],
		hint: 'Halve slam and falling debris damage for 4\u00a0s', trait: 'Each bite restores 3\u00a0HP',
		icon: 'M4 2l6 4h4l6-4-1 7 2 5-4 2-2 5h-6l-2-5-4-2 2-5zM7 10l3 1v2H8zm10 0-3 1v2h2zm-8 6 3 3 3-3z'
	},
	{
		name: 'Miso', animal: 'Cat', attack: 'Rake', power: 'Pounce',
		coats: [['Ginger', '#b05521', '#f1a64c'], ['Silver', '#697589', '#d6dce2'], ['Tuxedo', '#222536', '#fff2d7']],
		hint: 'Leap at an enemy within 8\u00a0m', trait: '+6 damage above half enemy HP',
		icon: 'M3 3l6 4q3-1 6 0l6-4-1 9 2 4-5 3-5 2-5-2-5-3 2-4zM6 11q0 4 4 3 0-2-4-3m12 0q0 4-4 3 0-2 4-3m-8 5 2 2 2-2z'
	},
	{
		name: 'Flint', animal: 'Goat', attack: 'Headbutt', power: 'Charge',
		coats: [['Chestnut', '#71432a', '#e4ccb0'], ['Ivory', '#b98c60', '#ffedc8'], ['Slate', '#2a3541', '#aab7bf']],
		hint: 'Stagger a non-boss for 1\u00a0s', trait: 'Shockwave deals 8 damage within 2\u00a0m',
		icon: 'M2 1q0 8 6 9l-7-1q1 4 6 4l2 6 3 4 3-4 2-6q5 0 6-4l-7 1q6-1 6-9-3 6-8 6h-4Q5 7 2 1m5 10 3 1v2zm10 0-3 1v2zm-7 6 2 2 2-2z'
	}
];
const paw = 'M12 10c-3 0-8 6-8 9 0 5 6 1 8 1s8 4 8-1c0-3-5-9-8-9M1 9a2 3 0 1 0 4 0 2 3 0 1 0-4 0m5-4a2.4 3.5 0 1 0 5 0 2.4 3.5 0 1 0-5 0m7 0a2.4 3.5 0 1 0 5 0 2.4 3.5 0 1 0-5 0m6 4a2 3 0 1 0 4 0 2 3 0 1 0-4 0';
const icon = (path: string) => `<svg viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><path fill-rule="evenodd" d="${path}"/></svg>`;

/** Selection, contact and cooldowns come from the authoritative player snapshot. */
export function companionHud(parent: HTMLElement, signal: AbortSignal, blocked: () => boolean, connected: () => boolean) {
	const row = document.createElement('div');
	row.className = 'pit-companion';
	row.innerHTML = `
		<button type="button" class="pet-cycle" aria-keyshortcuts="4">${icon(species[0].icon)}<span></span><kbd>4</kbd></button>
		<button type="button" class="pet-choose" aria-label="Choose companion" aria-controls="pit-pet-list" aria-expanded="false"
			title="Choose a companion (6)" aria-keyshortcuts="6">${icon(paw)}<span>Pets</span></button>
		<div id="pit-pet-list" role="group" aria-label="Companions" hidden>
			<header>Companions <small></small></header>
			<div class="pet-coats" role="group" aria-label="Coat" aria-keyshortcuts="8" hidden>
				<span></span><kbd>8</kbd>
				<button type="button"></button><button type="button"></button><button type="button"></button>
			</div>
			${species.map((animal, i) => `
				<button type="button" data-kind="${i + 1}" aria-pressed="false">
					${icon(animal.icon)}
					<span class="pet-info">
						<span class="pet-name"><span><b>${animal.name}</b> · ${animal.animal}</span>
							<em>Auto · ${animal.attack}</em></span>
						<span>${animal.power} · ${animal.hint}</span>
						<small><strong>Lv 2</strong> · ${animal.trait}</small>
					</span>
				</button>`).join('')}
			<div class="pet-actions">
				<button type="button" class="pet-camera" aria-keyshortcuts="7" aria-pressed="false" hidden><span>Focus companion</span><kbd>7</kbd></button>
				<button type="button" data-kind="0">Recall companion</button>
			</div>
		</div>
		<button type="button" class="pet-power" aria-keyshortcuts="5"><span></span><kbd>5</kbd></button>`;
	parent.prepend(row);
	const call = row.querySelector<HTMLButtonElement>('.pet-cycle')!;
	const list = row.querySelector<HTMLDivElement>('#pit-pet-list')!;
	const toggle = row.querySelector<HTMLButtonElement>('.pet-choose')!;
	const power = row.querySelector<HTMLButtonElement>('.pet-power')!;
	const options = [...list.querySelectorAll<HTMLButtonElement>('button[data-kind]')];
	const camera = list.querySelector<HTMLButtonElement>('.pet-camera')!;
	const coats = list.querySelector<HTMLDivElement>('.pet-coats')!;
	const swatches = [...coats.querySelectorAll('button')];
	let coat = 0;
	let focus = false;
	const setFocus = (on: boolean) => {
		focus = on;
		camera.setAttribute('aria-pressed', String(on));
		camera.querySelector('span')!.textContent = on ? 'Return to player' : 'Focus companion';
	};
	const name = call.querySelector('span')!;
	const skill = power.querySelector('span')!;
	let pet = 0;
	const orders = new CompanionOrders();
	let last = '';
	let previousLevel = 0;

	const menu = (open: boolean) => {
		if (open && (blocked() || toggle.disabled || !toggle.getClientRects().length)) return;
		list.hidden = !open;
		toggle.setAttribute('aria-expanded', String(open));
		if (open) options[pet ? pet - 1 : 0].focus();
		else if (list.contains(document.activeElement)) toggle.focus({ preventScroll: true });
	};
	const portrait = () => {
		if (!camera.hidden && !blocked()) {
			menu(false);
			setFocus(!focus);
		}
	};
	camera.addEventListener('click', portrait, { signal });
	const choose = (kind: number) => {
		if (blocked() || call.disabled) return;
		menu(false);
		orders.choose(kind, performance.now());
	};
	const cycle = (step = 1) => {
		const from = orders.choice ?? pet;
		const count = species.length + 1;
		choose((from + step + count) % count);
	};
	const recolor = (index: number) => {
		if (!blocked() && !call.disabled && !coats.hidden) orders.recolor(pet, index, performance.now());
	};
	swatches.forEach((button, i) => button.addEventListener('click', () => recolor(i), { signal }));
	const cast = () => {
		if (!blocked() && !power.disabled && connected()) orders.cast(pet);
	};
	for (const option of options) {
		option.addEventListener('click', () => choose(Number(option.dataset.kind)), { signal });
	}
	call.addEventListener('click', () => cycle(), { signal });
	power.addEventListener('click', cast, { signal });
	toggle.addEventListener('click', () => menu(list.hidden), { signal });
	document.addEventListener('pointerdown', e => {
		if (!list.hidden && !row.contains(e.target as Node)) menu(false);
	}, { signal });
	window.addEventListener('keydown', (event) => {
		if (event.defaultPrevented || event.metaKey || event.ctrlKey || event.altKey ||
			(event.target instanceof HTMLElement && event.target.closest('input, textarea, select, [contenteditable]'))) return;
		if (!list.hidden && ['ArrowDown', 'ArrowUp'].includes(event.code)) {
			event.preventDefault();
			const enabled = [...list.querySelectorAll<HTMLButtonElement>('button:enabled')]
				.filter(button => !button.closest('[hidden]'));
			const now = enabled.indexOf(document.activeElement as HTMLButtonElement);
			enabled[(now + (event.code === 'ArrowUp' ? -1 : 1) + enabled.length) % enabled.length]?.focus();
			return;
		}
		if (event.repeat) return;
		if (!list.hidden && ['Escape', 'KeyH', 'KeyB', 'KeyO', 'KeyM'].includes(event.code)) menu(false);
		if (event.code === 'Digit4') cycle();
		if (event.code === 'Digit5') cast();
		if (event.code === 'Digit6') menu(list.hidden);
		if (event.code === 'Digit7') portrait();
		if (event.code === 'Digit8') recolor(((orders.coat ?? coat) + 1) % swatches.length);
		if (event.code === 'Escape' && focus) setFocus(false);
	}, { signal });
	signal.addEventListener('abort', () => row.remove(), { once: true });

	// Read one edge per press on a standard D-pad. Ignore diagonal input
	// and require a release after focus changes, pauses or a reconnect.
	let padIndex: number | undefined;
	let held = true;
	const cycleKey = call.querySelector('kbd')!;
	const powerKey = power.querySelector('kbd')!;
	const cameraKey = camera.querySelector('kbd')!;
	let padHints = false;
	const hints = (pad: boolean) => {
		if (padHints === pad) return;
		padHints = pad;
		cycleKey.textContent = pad ? '↔' : '4';
		powerKey.textContent = pad ? '↑' : '5';
		cameraKey.textContent = pad ? '↓' : '7';
	};
	window.addEventListener('keydown', () => hints(false), { signal });
	window.addEventListener('blur', () => { held = true; }, { signal });

	return {
		open: () => !list.hidden,
		pollPad() {
			const pad = activeGamepad();
			if (!pad || pad.mapping !== 'standard') {
				padIndex = undefined;
				hints(false);
				return;
			}
			const up = !!pad.buttons[12]?.pressed;
			const down = !!pad.buttons[13]?.pressed;
			const left = !!pad.buttons[14]?.pressed;
			const right = !!pad.buttons[15]?.pressed;
			const pressed = Number(up) + Number(down) + Number(left) + Number(right);
			const inactive = document.hidden || !document.hasFocus() || blocked() || !list.hidden;
			const edge = !held && padIndex === pad.index && pressed === 1;
			padIndex = pad.index;
			held = pressed > 0 || inactive;
			if (!edge || inactive) return;
			hints(true);
			if (up) cast();
			else if (down) portrait();
			else cycle(left ? -1 : 1);
		},
		take(explore: boolean) {
			if (blocked()) {
				orders.clear();
				return;
			}
			return orders.take(performance.now(), connected(), explore);
		},
		focused: () => focus,
		show(owner: Owner, firstPerson: boolean) {
			const { level, petStatus, drive, dead, hp } = owner;
			const action = (petStatus >> 5) & 7;
			const cooldown = (petStatus >> 8) & 15;
			const guard = (petStatus >> 12) & 7;
			const noTarget = !!(petStatus & 0x8000);
			pet = petKind(owner.pet);
			coat = petCoat(owner.pet);
			camera.hidden = firstPerson || pet < 3 || !!drive || dead;
			if (camera.hidden && focus) setFocus(false);
			orders.observe(owner.pet, dead);
			if (!list.hidden && (blocked() || dead)) menu(false);
			const who = species[pet - 1];
			const owlFull = pet === 2 && hp >= 100;
			const status = drive || dead ? 'Away' : guard ? 'Guard ' + guard + ' s' :
				action === 1 ? who?.attack : action ? who?.power :
				cooldown ? cooldown + ' s' : owlFull ? 'Mend · Full' :
				noTarget ? 'No target' : who?.power;
			const key = [owner.pet, level, status, cooldown, !!drive, dead, action].join('/');
			if (last === key) return;
			last = key;
			name.textContent = who ? who.name + ' · Lv ' + level : 'Call hawk';
			call.querySelector('path')!.setAttribute('d', (who ?? species[0]).icon);
			const next = species[pet];
			const unlock = level >= 2 ? '' : 'Level 2 · ';
			call.title = (who ? who.name + ' · ' + unlock + who.trait + '. ' : '') +
				(next ? 'Call ' + next.name + ' the ' + next.animal.toLowerCase() : 'Recall companion');
			list.querySelector('header small')!.textContent = 'Shared level ' + level;
			coats.hidden = !who?.coats;
			if (who?.coats && row.dataset.appearance !== String(owner.pet)) {
				coats.querySelector('span')!.textContent = 'Coat · ' + who.coats[coat][0];
				who.coats.forEach(([title, back, front], i) => {
					const button = swatches[i];
					button.title = title + ' coat';
					button.setAttribute('aria-label', button.title);
					button.setAttribute('aria-pressed', String(i === coat));
					button.style.setProperty('--marking', back);
					button.style.setProperty('--coat', front);
				});
			}
			row.dataset.appearance = String(owner.pet);
			for (const option of options) {
				const kind = Number(option.dataset.kind);
				if (kind) option.setAttribute('aria-pressed', String(kind === pet));
				else option.disabled = !pet;
			}
			row.classList.toggle('veteran', level >= 2);
			if (level !== previousLevel) {
				for (const tier of list.querySelectorAll('strong')) tier.textContent = level >= 2 ? 'Active' : 'Lv 2';
			}
			if (previousLevel && level > previousLevel && pet && !matchMedia('(prefers-reduced-motion: reduce)').matches) {
				call.animate([{ boxShadow: '0 0 16px 3px var(--pet-tint)' }, { boxShadow: 'none' }], 1400);
			}
			previousLevel = level;
			toggle.disabled = call.disabled = dead;
			row.dataset.pet = String(pet);
			power.hidden = !who;
			power.disabled = !!(drive || dead || cooldown || action || owlFull);
			power.title = who?.hint ?? '';
			skill.textContent = status ?? '';
		}
	};
}
