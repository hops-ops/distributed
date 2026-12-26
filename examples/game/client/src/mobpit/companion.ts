import { BUTTON, type PitInput, type PlayerFields } from '#mobpit';
import './companion.css';

type Owner = Pick<PlayerFields, 'pet' | 'level' | 'petCd' | 'petFlight' | 'dead' | 'drive' | 'hp'>;

/** One command per frame. Selection, ability power and contact are confirmed by the owner snapshot. */
export function companionHud(parent: HTMLElement, signal: AbortSignal, blocked: () => boolean) {
	const row = document.createElement('div');
	row.className = 'pit-companion';
	row.innerHTML = `
		<button type="button" aria-keyshortcuts="4">
			<svg viewBox="0 0 32 24" fill="currentColor" aria-hidden="true">
				<path d="M1 2q8 1 15 9Q23 3 31 2l-5 6 4-1-6 5 3-.4-7 4-4 6-4-6-7-4 3 .4-6-5 4 1z"/>
			</svg>
			<span></span><kbd>4</kbd>
		</button>
		<button type="button" aria-keyshortcuts="5"><span></span><kbd>5</kbd></button>`;
	parent.prepend(row);
	const [call, power] = Array.from(row.querySelectorAll('button')) as [HTMLButtonElement, HTMLButtonElement];
	const name = call.querySelector('span')!;
	const skill = power.querySelector('span')!;
	let pet = 0;
	let queued: number | undefined;
	let retryAt = 0;
	let attempts = 0;
	let waiting = 0;
	let last = '';
	let previousLevel = 0;
	const choose = () => {
		if (blocked() || call.disabled) return;
		queued = (pet + 1) % 3;
		attempts = retryAt = 0;
	};
	const cast = () => {
		if (!blocked() && pet && !power.disabled && queued === undefined) {
			queued = 3;
			retryAt = 0;
		}
	};
	call.addEventListener('click', choose, { signal });
	power.addEventListener('click', cast, { signal });
	window.addEventListener('keydown', (event) => {
		if (event.repeat || event.defaultPrevented || event.metaKey || event.ctrlKey || event.altKey ||
			(event.target instanceof HTMLElement && event.target.closest('input, textarea, select, [contenteditable]'))) return;
		if (event.code === 'Digit4') choose();
		if (event.code === 'Digit5') cast();
	}, { signal });
	signal.addEventListener('abort', () => row.remove(), { once: true });

	return {
		take(explore: boolean): PitInput | undefined {
			const shot = queued;
			const now = performance.now();
			if (shot === undefined || now < retryAt) return;
			if (blocked()) {
				queued = undefined;
				return;
			}
			// A room can shed an input during startup or a doorway crossing.
			// Repeat only absolute choices. A cast must never fire later by surprise.
			if (shot === 3) {
				queued = undefined;
				waiting = now + 1800;
			} else if (++attempts >= 4) {
				queued = undefined;
			} else {
				retryAt = now + 750;
			}
			return {
				mx: 0, my: 0, yaw: 0, pitch: 0, shot, delayMs: 0,
				buttons: BUTTON.bedTwo | BUTTON.noComp | BUTTON.dive | (explore ? BUTTON.explore : 0)
			};
		},
		show(owner: Owner) {
			const { level, petCd, petFlight, drive, dead, hp } = owner;
			if (owner.pet !== pet || petFlight || petCd) waiting = 0;
			pet = owner.pet;
			if (dead || queued === pet) queued = undefined;
			const owl = pet === 2;
			const action = (petFlight >> 5) & 7;
			const left = waiting - performance.now();
			const status = drive || dead ? 'Away' : action ? ['', owl ? 'Silent rush' : 'Talons', 'Stoop', 'Mending'][action] :
				petCd ? petCd + ' s' : owl && hp >= 100 ? 'Mend · Full' :
				left > 0 && left < 1250 ? 'No target' : owl ? 'Mend' : 'Stoop';
			const key = [pet, level, status, petCd, !!drive, dead].join('/');
			if (last === key) return;
			last = key;
			name.textContent = pet ? (owl ? 'Rime' : 'Ember') + ' · Lv ' + level : 'Call hawk';
			const trait = owl ? 'Interrupts ordinary enemies winding up a slam' : 'Deals 5 extra damage to enemies at or below one-third health';
			const unlock = level >= 2 ? trait : 'Level 2 · ' + trait;
			call.title = ['Call Ember, a hawk that strikes when you attack',
				'Ember · ' + unlock + '. Switch to Rime, a healing owl',
				'Rime · ' + unlock + '. Recall your owl'][pet] ?? '';
			row.classList.toggle('veteran', !!pet && level >= 2);
			if (previousLevel && level > previousLevel && pet && !matchMedia('(prefers-reduced-motion: reduce)').matches) {
				call.animate([{ boxShadow: '0 0 16px 3px var(--plume)' }, { boxShadow: 'none' }], 1400);
			}
			previousLevel = level;
			call.disabled = dead;
			row.dataset.pet = String(pet);
			power.hidden = !pet;
			power.disabled = !!(drive || dead || petCd || action || (owl && hp >= 100));
			power.title = owl ? 'Restore your health' : 'Dive at the nearest visible enemy within 8 m';
			skill.textContent = status ?? '';
		}
	};
}
