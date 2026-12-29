import { PIT_RULES, type BondRank } from '#mobpit';

export const species = [
	{
		name: 'Ember', animal: 'Hawk', attack: 'Talons', power: 'Stoop',
		hint: 'Dive at an enemy within 8\u00a0m', trait: '+5 vs enemies at ⅓ HP or less',
		icon: 'M1 3q6 0 11 7Q17 3 23 3l-4 5 3-1-5 5 3-1-5 4-3 6-3-6-5-4 3 1-5-5 3 1z'
	},
	{
		name: 'Rime', animal: 'Owl', attack: 'Silent Rush', power: 'Mend',
		hint: 'Restore your health', trait: 'Interrupts ordinary enemies before a slam',
		icon: 'M3 2l6 3q3-1 6 0l6-3-1 9q-2 9-8 11Q6 20 4 11zM5 9a3 3 0 1 0 6 0 3 3 0 1 0-6 0m8 0a3 3 0 1 0 6 0 3 3 0 1 0-6 0M10 13l2 3 2-3z'
	},
	{
		name: 'Bramble', animal: 'Dog', attack: 'Bite', power: 'Guard',
		coats: [['Sable', '#583931', '#d7924f'], ['Black and tan', '#20212b', '#bb8049'], ['Frost', '#8895a2', '#eeeae1']],
		hint: 'Halve slam and falling debris damage', trait: 'Each bite restores 3\u00a0HP',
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

const rules = PIT_RULES.companions;
const ranks = rules.ranks;
const top = ranks.length - 1;
const fang = `<path d="M6 3.5 17 2l2 5.5-10 3L5 8zM7 12l11-3c-.3 6.4-5 11.1-13 13 3-3.8 3.8-6.5 2-10"/>`;
const star = `<path fill-rule="evenodd" d="M12 0 15 9 24 12 15 15 12 24 9 15 0 12 9 9zm0 7-1.3 3.7L7 12l3.7 1.3L12 17l1.3-3.7L17 12l-3.7-1.3z"/><path d="m4 3 4 4-1 1zm17 0-4 5-1-1zm0 18-5-4 1-1zM3 21l4-5 1 1z"/>`;
export const bondRank = (xp: number) => ranks.reduce((index, r, i) => xp >= r.xp ? i : index, 0);
const secs = (ticks: number) => (ticks / 30) + '\u00a0s';

// One atlas generated in WebGPU. Birds occupy the first row, followed
// by one row for each ground animal, in coat order.
const portrait = (kind: number) => `<span class="pet-print" aria-hidden="true"
	style="--row:${Math.max(0, kind - 2)};--col:${kind < 3 ? kind - 1 : 0}"></span>`;

const charm = (i: number, label: string, path: string) => `
	<button type="button" class="pet-charm" data-charm="${i}" aria-pressed="false">
		<svg viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">${path}</svg>
		<span><b>${label}</b><small></small></span>
	</button>`;

export const guide = `
	<header><span>Companions</span><small></small><button type="button" class="pet-close" aria-label="Close companions">×</button></header>
	<div class="pet-book">
		<div class="pet-roster" role="group" aria-label="Choose an animal">
			${species.map(({name, animal, power}, i) => `
				<button type="button" data-kind="${i + 1}" aria-pressed="false">
					${portrait(i + 1)}
					<span><span><b>${name}</b><span class="pet-type"> · ${animal}</span></span>
						<span class="pet-power-name">${power}</span><small></small>
					</span>
				</button>`).join('')}
		</div>
		<section class="pet-card" aria-label="Companion details">
			<div class="pet-heading"><h3></h3><span class="pet-bond"></span></div>
			<div class="pet-track" role="progressbar" aria-label="Bond progress"><i></i></div>
			<div class="pet-earned"><span></span><span></span></div>
			<dl class="pet-skills">
				<dt></dt><dd></dd><dt></dt><dd></dd><dt></dt><dd></dd>
			</dl>
			<div class="pet-coats" role="group" aria-label="Coat" aria-keyshortcuts="-" hidden>
				<span></span><kbd>-</kbd>
				<button type="button"></button><button type="button"></button><button type="button"></button>
			</div>
			<div class="pet-training">
				<div class="pet-charm-label"><span>Charm</span><button type="button" data-charm="0">Remove</button></div>
				<div class="pet-paths" role="group" aria-label="Equip a charm">
					${charm(1, 'Fang', fang)}${charm(2, 'Star', star)}
				</div>
				<p role="status"></p>
			</div>
		</section>
	</div>`;

type Stats = {
	lock: boolean;
	level: number;
	pet: number;
	preview: number;
	coat: number;
	charm: number;
	pending?: number;
	rejected: number;
	cooldown: number;
	xp: Uint8Array;
};

function effect(kind: number, which: number, rank: BondRank) {
	if (which === 1) return `+${rank.fangDamage} damage` + (rank.fangHaste ? ` · ${secs(rank.fangHaste)} faster` : '');
	const stat = kind === 3 ? `+${rank.starGuard}\u00a0s` : kind === 2 ? `+${rank.starPower} HP` : `+${rank.starPower} damage`;
	return stat + (rank.starHaste ? ` · ${rank.starHaste}\u00a0s sooner` : '');
}

function ability(pet: number, power: number, extraGuard: number) {
	if (pet === 3) return `Half slam and debris damage for ${rules.guardSeconds + extraGuard}\u00a0s`;
	if (pet === 2) return `Restore up to ${power} HP`;
	if (pet === 5) return `${power} damage · 1\u00a0s stagger on non-bosses`;
	return `${power} damage within 8\u00a0m`;
}

export function guidePanel(list: HTMLElement) {
	const roster = [...list.querySelectorAll<HTMLButtonElement>('.pet-roster button')];
	const card = list.querySelector<HTMLElement>('.pet-card')!;
	const names = [...card.querySelectorAll('dt')];
	const details = [...card.querySelectorAll('dd')];
	const track = card.querySelector<HTMLElement>('.pet-track')!;
	const progress = card.querySelectorAll('.pet-earned span');
	const heading = list.querySelector('header small')!;
	const bondLabel = card.querySelector('.pet-bond')!;
	const title = card.querySelector('h3')!;
	const message = card.querySelector('.pet-training p')!;
	const buttons = [...card.querySelectorAll<HTMLButtonElement>('button[data-charm]')];
	const labels = buttons.map(b => b.querySelector('small'));
	const portraits = roster.map(b => b.querySelector<HTMLElement>('.pet-print')!);
	const ranksByAnimal = roster.map(b => b.querySelector('small')!);

	return {
		roster,
		buttons,
		render({ lock, level, pet, preview, coat, charm, pending, rejected, cooldown, xp }: Stats) {
			heading.textContent = 'Shared level ' + level;
			roster.forEach((b, i) => {
				const active = i + 1 === pet;
				b.setAttribute('aria-pressed', String(active));
				const rank = 'Bond ' + (bondRank(xp[i]) + 1);
				const { name, animal, power } = species[i];
				b.setAttribute('aria-label', `${name} · ${animal}, ${power}, ${rank}`);
				ranksByAnimal[i].textContent = rank;
				if (active && pet >= 3) portraits[i].style.setProperty('--col', String(coat));
			});

			const kind = pet || preview;
			const index = kind - 1;
			const who = species[index];
			const value = xp[index];
			const tier = bondRank(value);
			const rank = ranks[tier];
			const next = ranks[tier + 1];
			const cap = next?.xp ?? ranks[top].xp;
			const fill = value / cap;
			card.dataset.kind = String(kind);
			title.textContent = who.name + ' · ' + who.animal;
			bondLabel.textContent = 'Bond ' + (tier + 1) + (next ? '' : ' · Master');
			progress[0].textContent = `${value} / ${cap} XP`;
			progress[1].textContent = next ? `${cap - value} XP to ${tier ? 'Bond ' + (tier + 2) : 'unlock charms'}` : 'Fully trained';
			track.style.setProperty('--earned', (100 * fill) + '%');
			track.setAttribute('aria-valuemin', '0');
			track.setAttribute('aria-valuenow', String(value));
			track.setAttribute('aria-valuemax', String(cap));
			track.setAttribute('aria-valuetext', progress[0].textContent);

			const skill = rules.skills[index];
			const boost = Math.min(Math.max(0, level - 1), rules.bonusLimit);
			const auto = charm === 1 ? rank : ranks[0];
			const special = charm === 2 ? rank : ranks[0];
			const damage = skill.attack + boost + auto.fangDamage;
			names[0].textContent = who.attack;
			details[0].textContent = `${damage} damage every ${secs(skill.recovery - auto.fangHaste)}`;
			names[1].textContent = who.power;
			details[1].textContent = ability(kind, skill.power + 2 * boost + special.starPower, special.starGuard);
			names[2].textContent = level >= rules.traitLevel ? 'Active' : 'Lv ' + rules.traitLevel;
			details[2].textContent = who.trait;

			const disabled = !pet || !tier || lock || !!cooldown;
			buttons.forEach((b, i) => {
				b.disabled = disabled;
				// Keep keyboard focus during an asynchronous save.
				b.setAttribute('aria-disabled', String(disabled || pending !== undefined));
				if (i) b.setAttribute('aria-pressed', String(i === charm));
				b.toggleAttribute('data-pending', i === pending);
				if (i) {
					const target = i === 1 ? who.attack : who.power;
					labels[i]!.textContent = target + ' ' + effect(kind, i, ranks[Math.max(1, tier)]);
					b.title = i === charm ? 'Equipped' : `Improve ${target}`;
				} else b.hidden = !charm;
			});
			const interval = rules.cooldownSeconds - special.starHaste;
			const ready = !pet ? `Call ${who.name} to earn bond XP together.` :
				!tier ? 'Each kill with this pet earns bond XP.' :
				cooldown ? `Change charms in ${cooldown}\u00a0s.` :
				!charm ? 'Choose one charm. You can switch after cooldown.' :
				`${who.power} recharges in ${interval}\u00a0s. ${next ? 'Bond XP improves both charms.' : 'Master trim unlocked.'}`;
			message.textContent = rejected && rejected === pet ? 'Couldn’t save the charm. Try again.' :
				pending !== undefined ? 'Saving charm…' : ready;
		}
	};
}
