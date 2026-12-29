import type { PlayerFields, TrainingEvent } from '#mobpit';
import { bondRank, guide, guidePanel, species } from './companion-guide.ts';
import { CompanionOrders, greeting, greetingBlocked, petCharm, petCoat, petKind } from './companion-input.ts';
import type { FieldAction } from './field-pad.ts';
import './companion.css';

type Owner = Pick<PlayerFields, 'pet' | 'level' | 'petStatus' | 'dead' | 'drive' | 'hp'>;

const paw = 'M12 10c-3 0-8 6-8 9 0 5 6 1 8 1s8 4 8-1c0-3-5-9-8-9M1 9a2 3 0 1 0 4 0 2 3 0 1 0-4 0m5-4a2.4 3.5 0 1 0 5 0 2.4 3.5 0 1 0-5 0m7 0a2.4 3.5 0 1 0 5 0 2.4 3.5 0 1 0-5 0m6 4a2 3 0 1 0 4 0 2 3 0 1 0-4 0';
const heart = 'M12 21.5C10.5 20 1.5 14 1.5 7.9a5.7 5.7 0 0 1 10.5-3.1 5.7 5.7 0 0 1 10.5 3.1C22.5 14 13.5 20 12 21.5Z';
const icon = (path: string) => `<svg viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><path fill-rule="evenodd" d="${path}"/></svg>`;

/** Selection, contact and cooldowns come from the authoritative player snapshot. */
export function companionHud(parent: HTMLElement, signal: AbortSignal, blocked: () => boolean,
	connected: () => boolean, prepare: (kind: number) => void) {
	const row = document.createElement('div');
	row.className = 'pit-companion';
	row.innerHTML = `
		<button type="button" class="pet-cycle" aria-keyshortcuts="7">${icon(species[0].icon)}<span></span><kbd>7</kbd></button>
		<button type="button" class="pet-choose" aria-label="Choose companion" aria-controls="pit-pet-list" aria-expanded="false"
			title="Choose a companion (9)" aria-keyshortcuts="9">${icon(paw)}<span>Pets</span></button>
		<div id="pit-pet-list" role="group" aria-label="Companions" hidden>
			${guide}
			<div class="pet-actions">
				<button type="button" class="pet-greet" hidden>${icon(heart)}<span></span></button>
				<button type="button" class="pet-camera" aria-keyshortcuts="0" aria-pressed="false" hidden><span>Focus companion</span><kbd>0</kbd></button>
				<button type="button" data-kind="0">Recall companion</button>
			</div>
		</div>
		<button type="button" class="pet-earned-toast" hidden aria-live="polite"></button>
		<button type="button" class="pet-power" aria-keyshortcuts="8"><span></span><kbd>8</kbd></button>`;
	parent.prepend(row);
	const call = row.querySelector<HTMLButtonElement>('.pet-cycle')!;
	const list = row.querySelector<HTMLDivElement>('#pit-pet-list')!;
	const toggle = row.querySelector<HTMLButtonElement>('.pet-choose')!;
	const power = row.querySelector<HTMLButtonElement>('.pet-power')!;
	const panel = guidePanel(list);
	const toast = row.querySelector<HTMLButtonElement>('.pet-earned-toast')!;
	const recall = list.querySelector<HTMLButtonElement>('button[data-kind="0"]')!;
	const options = [...panel.roster, recall];
	const greet = list.querySelector<HTMLButtonElement>('.pet-greet')!;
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
	let known: TrainingEvent | undefined;
	const empty = new Uint8Array(species.length);
	let rejected = 0;
	let preview = 1;
	let until = 0;
	let refused = false;
	const notice = (message: string) => {
		toast.textContent = message;
		toast.hidden = false;
		until = performance.now() + 5200;
	};
	const notify = (i: number, next: number) => {
		const named = species[i].name + ' · Bond ' + (next + 1);
		notice(named + (next === 1 ? ' · Choose a charm' : ' · Charms improved'));
	};

	const menu = (open: boolean) => {
		if (open && (blocked() || toggle.disabled || !toggle.getClientRects().length)) return;
		list.hidden = !open;
		toggle.setAttribute('aria-expanded', String(open));
		if (open) {
			toast.hidden = true;
			options[(pet || preview) - 1].focus();
		}
		else if (list.contains(document.activeElement)) toggle.focus({ preventScroll: true });
	};
	toast.addEventListener('click', () => menu(true), { signal });
	list.querySelector('.pet-close')!.addEventListener('click', () => menu(false), { signal });
	for (const [i, button] of panel.roster.entries()) {
		const show = () => { preview = i + 1; };
		button.addEventListener('focus', show, { signal });
		button.addEventListener('pointerenter', show, { signal });
	}
	panel.buttons.forEach((button, choice) => {
		button.addEventListener('click', () => {
			if (blocked() || button.disabled || orders.charm !== undefined || button.getAttribute('aria-pressed') === 'true') return;
			rejected = 0;
			orders.equip(pet, choice, performance.now());
		}, { signal });
	});
	const portrait = () => {
		if (!camera.hidden && !blocked()) {
			menu(false);
			setFocus(!focus);
		}
	};
	camera.addEventListener('click', portrait, { signal });
	greet.addEventListener('click', () => {
		if (blocked() || greet.disabled || !pet || !connected()) return;
		if (orders.greet(pet)) menu(false);
	}, { signal });
	const choose = (kind: number) => {
		if (blocked() || call.disabled) return;
		menu(false);
		if (kind) prepare(kind);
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
	const move = (direction: 'up' | 'down' | 'left' | 'right') => {
		const enabled = [...list.querySelectorAll<HTMLButtonElement>('button:enabled')]
			.filter(button => !button.closest('[hidden]'));
		const current = document.activeElement as HTMLButtonElement;
		const backwards = direction === 'up' || direction === 'left';
		const horizontal = direction === 'left' || direction === 'right';
		let to = enabled[(enabled.indexOf(current) + (backwards ? -1 : 1) + enabled.length) % enabled.length];
		// On a wide layout Right jumps from the roster to the pet’s gear.
		if (horizontal && panel.roster.includes(current) && !matchMedia('(max-width: 650px)').matches) {
			to = (backwards ? (enabled.includes(greet) ? greet : enabled.at(-1)) :
				enabled.find(b => b.closest('.pet-card, .pet-actions'))) ?? to;
		}
		to?.focus();
	};
	window.addEventListener('keydown', (event) => {
		if (event.defaultPrevented || event.metaKey || event.ctrlKey || event.altKey ||
			(event.target instanceof HTMLElement && event.target.closest('input, textarea, select, [contenteditable]'))) return;
		if (!list.hidden) {
			const direction = { ArrowDown: 'down', ArrowUp: 'up', ArrowLeft: 'left', ArrowRight: 'right' } as const;
			const key = direction[event.code as keyof typeof direction];
			if (key) {
				event.preventDefault();
				move(key);
				return;
			}
		}
		if (event.repeat) return;
		if (!list.hidden && ['Escape', 'KeyH', 'KeyB', 'KeyO', 'KeyM'].includes(event.code)) menu(false);
		if (event.code === 'Digit7') cycle();
		if (event.code === 'Digit8') cast();
		if (event.code === 'Digit9') menu(list.hidden);
		if (event.code === 'Digit0') portrait();
		if (event.code === 'Minus') recolor(((orders.coat ?? coat) + 1) % swatches.length);
		if (event.code === 'Escape' && focus) setFocus(false);
	}, { signal });
	signal.addEventListener('abort', () => row.remove(), { once: true });

	const cycleKey = call.querySelector('kbd')!;
	const powerKey = power.querySelector('kbd')!;
	const cameraKey = camera.querySelector('kbd')!;
	let padHints = false;
	const hints = (pad: boolean) => {
		if (padHints === pad) return;
		padHints = pad;
		row.classList.toggle('pad', pad);
		cycleKey.textContent = pad ? '↔' : '7';
		powerKey.textContent = pad ? '↑' : '8';
		cameraKey.textContent = pad ? '↓' : '0';
	};
	window.addEventListener('keydown', () => hints(false), { signal });

	return {
		open: () => !list.hidden,
		onPad(action: Exclude<FieldAction, 'blast'> | undefined) {
			hints(!!action);
			if (!action) return;
			if (action === 'menu') menu(list.hidden);
			else if (!list.hidden) {
				if (action === 'back') menu(false);
				else if (action === 'accept') {
					if (document.activeElement instanceof HTMLButtonElement && list.contains(document.activeElement)) {
						document.activeElement.click();
					}
				} else if (action === 'up' || action === 'down' || action === 'left' || action === 'right') {
					move(action);
				}
			} else if (action === 'ability') cast();
			else if (action === 'camera') portrait();
			else if (action === 'previous' || action === 'next') cycle(action === 'previous' ? -1 : 1);
		},
		take(explore: boolean) {
			if (blocked()) {
				orders.clear();
				return;
			}
			return orders.take(performance.now(), connected(), explore);
		},
		focused: () => focus,
		show(owner: Owner, firstPerson: boolean, training: TrainingEvent | undefined) {
			const { level, petStatus, drive, dead, hp } = owner;
			const action = (petStatus >> 5) & 7;
			const cooldown = (petStatus >> 8) & 15;
			const guard = (petStatus >> 12) & 7;
			const noTarget = !!(petStatus & 0x8000);
			const visiting = greeting(petStatus);
			const declined = greetingBlocked(petStatus);
			if (!refused && declined && list.hidden && !blocked()) {
				notice('After combat, stand still in an open spot near your companion.');
			}
			refused = declined;
			if (pet !== petKind(owner.pet)) rejected = 0;
			pet = petKind(owner.pet);
			coat = petCoat(owner.pet);
			camera.toggleAttribute('hidden', firstPerson || !pet || !!drive || dead);
			if (camera.hidden && focus) setFocus(false);
			orders.observe(owner.pet, dead);
			if (!list.hidden && (blocked() || dead)) menu(false);
			const changed = training !== known;
			if (changed && training) {
				rejected = training.rejected;
				if (rejected) orders.rejectCharm(rejected);
				if (training.earned && known && list.hidden) {
					for (const [i, xp] of training.xp.entries()) {
						const next = bondRank(xp);
						if (next > bondRank(known.xp[i])) notify(i, next);
					}
				}
				known = training;
			}
			if (!toast.hidden && (performance.now() >= until || dead || blocked())) toast.hidden = true;
			const who = species[pet - 1];
			const owlFull = pet === 2 && hp >= 100;
			const status = drive || dead ? 'Away' : guard ? 'Guard ' + guard + ' s' :
				action === 1 ? who?.attack : action ? who?.power :
				cooldown ? cooldown + ' s' : owlFull ? 'Mend · Full' :
				noTarget ? 'No target' : who?.power;
			const key = [owner.pet, level, status, cooldown, !!drive, dead, action, visiting, pet || preview, orders.charm, rejected].join('/');
			if (!changed && last === key) return;
			last = key;
			name.textContent = who ? who.name + ' · Lv ' + level : 'Call hawk';
			call.querySelector('path')!.setAttribute('d', visiting ? heart : (who ?? species[0]).icon);
			row.toggleAttribute('data-greeting', visiting);
			greet.hidden = !who;
			greet.disabled = !!(drive || dead || action || visiting);
			if (who) {
				const verb = pet < 3 ? 'Greet' : pet === 5 ? 'Scratch' : 'Pet';
				greet.querySelector('span')!.textContent = verb + ' ' + who.name;
				greet.title = 'Stand still near ' + who.name + ' outside combat';
			}
			const next = species[pet];
			const unlock = level >= 2 ? '' : 'Level 2 · ';
			call.title = (who ? who.name + ' · ' + unlock + who.trait + '. ' : '') +
				(next ? 'Call ' + next.name + ' the ' + next.animal.toLowerCase() : 'Recall companion');
			const charm = petCharm(owner.pet);
			const current = document.activeElement as HTMLButtonElement;
			panel.render({ level, pet, preview, coat, charm, pending: orders.charm, rejected,
				cooldown, lock: dead, xp: known?.xp ?? empty });
			// When a save hides the focused Remove button or a cast disables gear,
			// keep the D-pad and keyboard in the book.
			if (!list.hidden && (panel.buttons.includes(current) || current === greet) && (current.disabled || current.hidden)) {
				(current === greet || panel.buttons[1].disabled ? panel.roster[(pet || preview) - 1] : panel.buttons[1]).focus();
			}
			recall.disabled = !pet;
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
			row.classList.toggle('veteran', level >= 2);
			if (previousLevel && level > previousLevel && pet && !matchMedia('(prefers-reduced-motion: reduce)').matches) {
				call.animate([{ boxShadow: '0 0 16px 3px var(--pet-tint)' }, { boxShadow: 'none' }], 1400);
			}
			previousLevel = level;
			toggle.disabled = call.disabled = dead;
			row.dataset.pet = String(pet);
			power.hidden = !who;
			power.disabled = !!(drive || dead || cooldown || action || owlFull);
			power.title = who?.hint ?? '';
			row.dataset.charm = String(charm);
			skill.textContent = status ?? '';
		}
	};
}
