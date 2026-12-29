import { FIELDS, KEYS, RETICLE_COLOURS, type ArmsSettings, type Field, type OptionKey } from './arms-settings.ts';
import { BINDINGS, type Device, glyph, padLabel } from './bindings.ts';
import { codeAt, describe, fit, fitted, partsFor, PLACES, withCode, type Place } from './attachments.ts';
import { ORDER } from './command.ts';
import { type Kit, POUCH_PLACES, PRIMARIES, SIDEARMS } from './loadout.ts';
import { gun, type Gun, type GunId } from './loadouts.ts';
import { rangeCard } from './range.ts';
import { inspection } from './inspection.ts';
import { panelPad } from './panel-pad.ts';
import type { Gunplay } from './gunplay.ts';
import { grenade, KIND_NAMES, type Kind } from './thrown.ts';
import type { Card } from './walkthrough.ts';
import './hud.css';
import type { Warning } from './feedback.ts';

import type { Destination } from './yard-site.ts';
import type { WardenLog } from './warden.ts';

type Tab = 'bench' | 'controls' | 'travel';

function ballistics(g: Gun) {
	const stations = rangeCard(g);
	const row = (name: string, key: 'torso' | 'head' | 'ms' | 'cm') =>
		`<tr><th scope="row">${name}</th>${stations.map(({ hit }) => hit
			? `<td>${hit[key]}</td>`
			: '<td aria-label="Out of range">—</td>').join('')}</tr>`;
	return `<table class="fp-ballistics" aria-label="Direct hits at the marked distances with level aim">
		<thead><tr><th>${g.pellets > 1 ? 'Per pellet' : 'Direct hit'}</th>${stations.map(s => `<th scope="col">${s.metres} m</th>`).join('')}</tr></thead>
		<tbody>${row('Torso · HP', 'torso')}${row('Head · HP', 'head')}
		${g.speed ? row('Flight · ms', 'ms') + row('Drop · cm', 'cm') : ''}</tbody></table>`;
}
const sites = {
	field: {
		name: 'Mob Pit',
		path: 'M3 40 17 13 23 22 30 9 49 40H3Zm8-15 6 3 6-6m3-4 6 6 4-5M18 40l7-13 8 13',
		detail: 'Explore the world and hunt mobs. Resume in your last room.'
	},
	range: {
		name: '100 m range',
		path: 'M26 7a19 19 0 1 0 .01 0M26 15a11 11 0 1 0 .01 0M26 2v11m0 26v11M2 26h11m26 0h11M26 24a2 2 0 1 0 .01 0',
		detail: 'Steel plates, moving targets and a recoil board. J to refill, Y to reset.'
	},
	yard: {
		name: 'Fathom Yard',
		path: 'M3 40V24h25v16H3Zm5-3V27m5 10V27m5 10V27m5 10V27m5-3v-7h20v23H28m5-3V20m5 17V20m5 17V20M10 24V10h18v14m-13-3v-8m7 8v-8',
		detail: 'J for a duel, N for teams or U for free-for-all. Hold Tab for scores.'
	}
} as const;

const audition = `<button type="button" data-act="audition"><svg aria-hidden="true" viewBox="0 0 20 20" stroke="currentColor" stroke-width="1.6" fill="none"><path d="M2 7h3l4-4v14l-4-4H2zM12 6q4 4 0 8M15 3q7 7 0 14"/></svg>Test sound</button>`;
const finishes = ['Tide', 'Dune', 'Cobalt', 'Ember', 'Lichen', 'Chalk'];
const colours = ['#386568', '#917252', '#446391', '#a64637', '#708344', '#e6e9dd'];
const mountName = { optic: 'Optic', muzzle: 'Muzzle', grip: 'Grip', magazine: 'Magazine' };
const mode = { pistol: 'Semi', rifle: 'Bolt', assault: 'Auto', shotgun: 'Pump', laser: 'Pulse' };
const shapes: Record<GunId, string> = {
	assault: 'M1 9h8l6-3h18V4h3V1h9v4h3v2h22v2h12v4H70v2H50v4l3 7-9 1-3-11h-8l-3 10h-7l3-11h-9L3 20H1z',
	pistol: 'M18 4h3V2h4v2h31V2h3v2h4v9H43v7H32l-2 8H17l6-16h-5zM34 14l-1 4h8v-4z',
	rifle:
		'M1 12l13-2h12l4-3h5V5h-8V1h8l2 1h11l4-2h4v6h-5l-3-1h-5v3h15v2h23v3H57l-2 2H44l-1 6h-8v-6h-8l-5 8h-6l4-9H14L3 20H1z',
	shotgun: 'M1 12l13-4h13V6h14v2h40v4H70v4H48v-2H25l-4 9h-6l2-10-14 8H1z',
	laser: 'M3 8h22l4-4h9V2h9v3h8v3h8V6h5v2h10v3h4v4h-6v3H59v2H46l-3-4H32l-4 10h-9l3-11h-8L5 18z'
};
const icon = (id: GunId) =>
	`<svg viewBox="0 0 84 29" aria-hidden="true"><path fill="currentColor" fill-rule="evenodd" d="${shapes[id]}"/></svg>`;

export type Frame = {
	id: GunId;
	play: Gunplay;
	hp: number;
	bearing: number;
	warnings: readonly Warning[];
	gap: number;
	pose: string;
	now: number;
	grenade: Kind;
	count: number;
	fuse: number;
	status: string;
	locked: boolean;
	drag: boolean;
	flat: boolean;
	suppressed: number;
	smoke: boolean;
	device: Device;
	card?: Card;
};

type Controls = {
	place(): Destination;
	travel?: (place: Destination) => void;
	equip(id: GunId): void;
	stow(): void;
	fit(id: GunId, parts: number): void;
	kit: Kit;
	locked(): boolean;
	store(): void;
	pause(on: boolean): void;
	settings: ArmsSettings;
	seed(number?: number): number;
	sound(value?: number): number;
	audition(id: GunId): void;
	results(): ReturnType<WardenLog['byTier']>;
	tutorial(): void;
};

function line(el: Element, s: string) {
	if (el.textContent !== s) el.textContent = s;
}

// All HTML interpolations below come from the local tuning tables. Player
// and room text goes through textContent.
export function createHud(actions: Controls, signal: AbortSignal) {
	const el = document.createElement('div');
	el.className = 'fp';
	el.innerHTML = `
		<button class="fp-launch" type="button" title="Equip primary weapon">${icon(actions.kit.primary)} Firearms <kbd>${ORDER.indexOf(actions.kit.primary) + 1}</kbd></button>
		<section class="fp-field" hidden>
			<div class="fp-haze"></div><div class="fp-scope" hidden></div>
			<div class="fp-threats" aria-hidden="true"></div>
			<div class="fp-compass"><b></b> <span></span></div>
			<div class="fp-fuse" hidden><b></b><i></i></div>
			<div class="fp-reticle"><i></i><i></i><i></i><i></i><b></b></div>
			<div class="fp-hit" hidden><i></i><i></i><i></i><i></i><b></b></div>
			<div class="fp-state" role="status"></div>
			<div class="fp-vitals"><strong></strong><div><small></small><div class="fp-meter"><i></i></div></div></div>
			<div class="fp-interact"></div>
			<div class="fp-ammo">
				<div class="fp-mag"><strong></strong><span></span><div class="fp-gun"></div></div>
				<div class="fp-meter"><i></i></div>
				<div class="fp-name"><b></b><small></small></div>
				<div class="fp-pouch"></div>
			</div>
			<div class="fp-guide" hidden></div>
			<div class="fp-keys">
				<button type="button" data-act="bench"><kbd>L</kbd> Loadout</button>
				<button type="button" data-act="controls"><kbd>I</kbd> Controls</button>
				<button type="button" data-act="stow"><kbd>H</kbd> Holster</button>
			</div>
		</section>
		<dialog class="fp-panel" aria-label="Firearms">
			<nav><button data-act="bench">Loadout</button>${actions.travel ? '<button data-act="travel">Travel</button>' : ''}<button data-act="controls">Controls</button>
			<button type="button" data-act="close" aria-label="Close">×</button></nav>
			<div class="fp-page"></div>
			<div class="fp-inspect" tabindex="0" aria-label="Rotate with arrows, zoom with plus or minus, pan with Shift and arrows, reset with Home">
				<small></small>
				<span>Drag to rotate <b>·</b> Scroll to zoom <b>·</b> Double-click to reset</span>
			</div>
			<footer><button type="button" data-act="close"><span></span><kbd>Esc</kbd></button></footer>
		</dialog>`;
	document.body.append(el);
	const get = <T extends HTMLElement = HTMLElement>(s: string) => el.querySelector<T>(s)!;
	const launch = get<HTMLButtonElement>('.fp-launch');
	const field = get('.fp-field');
	const panel = get<HTMLDialogElement>('.fp-panel');
	const page = get('.fp-page');
	const inspect = get('.fp-inspect');
	const viewer = inspection(inspect);
	const reticle = get('.fp-reticle'),
		marker = get('.fp-hit'),
		prompt = get('.fp-interact');
	const rounds = get('.fp-mag strong'),
		reserve = get('.fp-mag span'),
		bar = get('.fp-ammo i');
	const state = get('.fp-state'),
		life = get('.fp-vitals strong'),
		health = get('.fp-vitals i'),
		pose = get('.fp-vitals small');
	const needle = get('.fp-compass b'),
		heading = get('.fp-compass span');
	const guide = get('.fp-guide'),
		haze = get('.fp-haze'),
		scope = get('.fp-scope');
	const pouch = get('.fp-pouch'),
		fuse = get('.fp-fuse'),
		seconds = get('.fp-fuse b');
	const threats = get('.fp-threats');
	const alerts: HTMLElement[] = [];
	const wounds: { arc: HTMLElement; bearing: number; time: number }[] = [];
	const rotation = (bearing: number, yaw: number) => bearing + yaw - Math.PI / 2;
	function threatsAt(f: Frame) {
		while (wounds.length && f.now - wounds[0].time > 900) wounds.shift()!.arc.remove();
		for (const { arc, bearing, time } of wounds) {
			arc.style.transform = `rotate(${rotation(bearing, f.bearing)}rad)`;
			arc.style.opacity = String(Math.min(1, (900 - f.now + time) / 600));
		}
		while (alerts.length > f.warnings.length) alerts.pop()!.remove();
		for (const [i, w] of f.warnings.entries()) {
			if (!alerts[i]) {
				const el = document.createElement('div');
				el.className = 'fp-danger';
				el.innerHTML =
					'<svg viewBox="0 0 28 32" fill="currentColor"><path d="M14 0 7 6h14zM9 9h9v5l5 3 1 8-4 6H8l-4-6 1-8 4-3zM19 9h3l5 10-2 1-5-9z"/></svg>';
				alerts.push(el);
				threats.append(el);
			}
			const angle = rotation(w.bearing, f.bearing);
			const el = alerts[i];
			el.style.transform = `rotate(${angle}rad) translateY(clamp(-135px,-17vmin,-60px))`;
			el.classList.toggle('near', w.distance < 4);
		}
	}
	let current: GunId = actions.kit.primary;
	let last: GunId | undefined;
	let tab: Tab = 'bench';
	let until = 0;
	let message = '',
		expires = 0;
	let lastGuide = '';
	let showKeys = true;
	let device: Device = 'keyboard';
	function prompts(next: Device) {
		if (next === device) return;
		device = next;
		const label = (key: string, button: string) => (next === 'keyboard' ? key : padLabel(button, next));
		line(get('.fp-keys [data-act=bench] kbd'), label('L', 'View'));
		line(get('.fp-keys [data-act=controls] kbd'), label('I', 'Menu'));
		line(get('.fp-keys [data-act=stow] kbd'), label('H', '↑'));
		line(get('.fp-panel footer kbd'), label('Esc', 'B'));
		line(
			get('.fp-inspect span'),
			label(
				'Drag to rotate   ·   Scroll to zoom   ·   Double-click to reset',
				'RS rotate   ·   LT / RT zoom   ·   X listen   ·   LB / RB tabs'
			)
		);
	}
	const { settings, kit } = actions;

	function option(key: OptionKey) {
		const f: Field = FIELDS[key],
			value = settings.values[key];
		const control =
			f.kind === 'range'
				? `<span><input type="range" min="${f.min}" max="${f.max}" step="${f.step}" value="${value}" data-option="${key}"><output>${value}${f.unit}</output></span>`
				: f.kind === 'switch'
					? `<input type="checkbox" data-option="${key}" ${value ? 'checked' : ''}>`
					: `<select data-option="${key}">${f.choices.map((x) => `<option value="${x}" ${x === value ? 'selected' : ''}>${f.names?.[x] ?? x}</option>`).join('')}</select>`;
		return `<label>${f.label}${control}</label>`;
	}

	function kitPicker(role: 'primary' | 'sidearm', choices: readonly GunId[]) {
		return `<label>${role === 'primary' ? 'Primary' : 'Sidearm'}<select data-kit="${role}">${choices
			.filter((id) => role === 'primary' || id !== kit.primary)
			.map((id) => `<option value="${id}" ${kit[role] === id ? 'selected' : ''}>${gun(id).name}</option>`)
			.join('')}</select></label>`;
	}
	function socket(place: Place, parts: number) {
		const choices = partsFor(current, place);
		if (!choices.length) return '';
		const code = codeAt(parts, place);
		const buttons = [{ name: 'Stock', code: 0 }, ...choices].map((a) => {
			const next = withCode(parts, place, a.code);
			const allowed = !!fitted(current, next);
			return `<button data-fit="${next}" aria-pressed="${code === a.code}" ${allowed ? '' : 'disabled'}>${a.name}</button>`;
		});
		const on = choices.find((a) => a.code === code);
		const trade = on ? describe(on, current) : undefined;
		return `<div class="fp-mount"><small>${mountName[place]}</small><div>${buttons.join('')}</div>${trade ? `<p>${trade.gives.join(' · ')} <em>${trade.costs.join(' · ')}</em></p>` : ''}</div>`;
	}
	function renderPage(reset = false) {
		const top = reset ? 0 : page.scrollTop;
		panel
			.querySelectorAll('nav button:not(:last-child)')
			.forEach((b) => b.setAttribute('aria-pressed', String(b.getAttribute('data-act') === tab)));
		panel.dataset.tab = tab;
		const here = actions.place();
		line(get('.fp-panel footer span'), 'Back to ' + sites[here].name);
		if (tab === 'bench') {
			const parts = kit.parts[current] ?? 0,
				g = fit(current, parts),
				seed = actions.seed();
			line(get('.fp-inspect small'), g.name + '   /   ' + finishes[seed % 6] + '    #' + seed);
			page.innerHTML = `<div class="fp-rack">${ORDER.map((id, n) => `<button aria-label="${gun(id).name}" aria-pressed="${id === current}" data-id="${id}"><kbd>${n + 1}</kbd>${icon(id)}</button>`).join('')}</div>
				${actions.locked() ? '<p>Match kit locked until results · G to swap</p>' : ''}
				<div class="fp-model"><div><small>${g.label}</small><h2>${g.name}</h2></div>${audition}</div>
				<div class="fp-spec"><span><b>${g.damage[0]}${g.pellets > 1 ? ' × ' + g.pellets : ''}</b>Damage</span><span><b>${Math.round(60 / g.interval)}</b>RPM</span><span><b>${g.zoom}×</b>Zoom</span><span><b>${g.magazine || '∞'}</b>Capacity</span></div>
				<h3>Finish <span>${finishes[seed % 6]}</span></h3>
				<div class="fp-finishes">${colours.map((c, i) => `<button style="--paint:${c}" data-seed="${i}" aria-label="${finishes[i]}" aria-pressed="${i === seed % 6}"></button>`).join('')}</div>
				<label>Build seed <input type="number" min="0" max="4294967295" data-number value="${seed}"><button data-act="roll">Shuffle</button></label>
				<h3>Fittings <span>${PLACES.filter((p) => codeAt(parts, p)).length} / 3</span></h3>
				${PLACES.map((place) => socket(place, parts)).join('') || '<p>Integral optic and power cell</p>'}
				${ballistics(g)}
				<h3>Quick swap</h3>${kitPicker('primary', PRIMARIES)}${kitPicker('sidearm', SIDEARMS)}
				<label>Grenade<select data-kit="grenade"><option value="0">Fragmentation</option><option value="1" ${kit.grenade ? 'selected' : ''}>Sticky</option></select></label>
				<label>Pouch<select data-kit="smoke">${[0, 1, 2].map((n) => `<option value="${n}" ${kit.smoke === n ? 'selected' : ''}>${POUCH_PLACES - n} explosive · ${n} smoke</option>`).join('')}</select></label>
				<p>Once you use a charge, pouch changes apply on refill.</p>`;
			if (actions.locked()) {
				page.querySelectorAll<HTMLButtonElement | HTMLSelectElement>('[data-fit],[data-kit],[data-id]').forEach((b) => {
					b.disabled = b.dataset.id !== kit.primary && b.dataset.id !== kit.sidearm;
				});
			}
		} else if (tab === 'travel') {
			page.innerHTML = `<h3>Destination <span>Here · ${sites[here].name}</span></h3>
			${(['field', 'range', 'yard'] as const)
				.map((place) => {
					const { name, path, detail } = sites[place];
					const selected = here === place;
					return `<button type="button" class="fp-route" data-place="${place}" ${selected ? 'aria-current="location" disabled' : ''}>
					<svg viewBox="0 0 52 52" fill="none" stroke-width="1.6" stroke="currentColor" aria-hidden="true"><path d="${path}"/></svg>
					<span><strong>${name}</strong>${detail}</span><b aria-hidden="true">${selected ? '●' : '→'}</b></button>`;
				})
				.join('')}
			<h3>Warden practice <span>Solo · Fathom Yard</span></h3>
			<p>Press <kbd>Y</kbd> to pick a tier. <kbd>Shift + J</kbd> starts a match. Press <kbd>J</kbd> to leave.</p>
			<table class="fp-record" aria-label="Warden practice results on this device"><thead><tr><th>Tier</th><th>Won</th><th>Lost</th><th>Accuracy</th></tr></thead><tbody>
			${actions
				.results()
				.map(
					(r) =>
						`<tr><th>${r.rank}</th><td>${r.won}</td><td>${r.lost}</td><td>${r.played ? Math.round(100 * r.yours) + '%' : '—'}</td></tr>`
				)
				.join('')}
			</tbody></table>`;
		} else {
			page.innerHTML = `<h3>Field sound</h3><label>Effects volume<span><input type="range" data-volume min="0" max="100" value="${Math.round(actions.sound() * 100)}"><output>${Math.round(actions.sound() * 100)}%</output></span></label>
			<div class="fp-audio"><span>${gun(current).name}</span>${audition}</div>
			<h3>Bindings</h3><div class="fp-bindings">${BINDINGS.map((b) => `<span>${b.name}</span><kbd>${b.keys.label}</kbd><kbd>${padLabel(b.pad.label, device)}</kbd>`).join('')}
			<span>Jump</span><kbd>Space</kbd><kbd>A</kbd><span>Sprint / breath</span><kbd>Shift</kbd><kbd>L3</kbd>
			<span>Inspect</span><kbd>T</kbd><kbd>${padLabel('RB', device)}</kbd><span>Brace</span><kbd>M</kbd><kbd>${padLabel('LT + RS click', device)}</kbd>
			<span>Loadout</span><kbd>L</kbd><kbd>${padLabel('View', device)}</kbd><span>Duel / refill</span><kbd>J</kbd><kbd>↓</kbd>
			<span>Warden practice</span><kbd>Shift + J</kbd><kbd>${padLabel('LB + ↓', device)}</kbd></div>
			<button type="button" data-act="tutorial">Practice the controls</button>
			${(['both', 'mouse', 'stick', 'view', 'reticle'] as const)
				.map(
					(group) =>
						`<h3>${{ both: 'Handling', mouse: 'Mouse', stick: 'Controller', view: 'Camera', reticle: 'Reticle' }[group]}</h3>${KEYS.filter(
							(k) => FIELDS[k].group === group
						)
							.map(option)
							.join('')}`
				)
				.join('')}
			<button data-act="reset">Reset controls</button>`;
		}
		previewAvailability();
		page.scrollTop = top;
	}
	function previewAvailability() {
		const b = page.querySelector<HTMLButtonElement>('[data-act=audition]');
		if (b) {
			b.disabled = !actions.sound();
			b.title = b.disabled ? 'Turn up effects volume in Controls' : 'Preview the fitted weapon without firing';
		}
	}
	function close() {
		if (!panel.open) return;
		panel.close();
		actions.pause(false);
	}
	function open(next: Tab) {
		if (panel.open && tab === next) {
			close();
			return;
		}
		tab = next;
		actions.pause(true);
		if (document.pointerLockElement) document.exitPointerLock();
		renderPage(true);
		if (!panel.open) panel.showModal();
	}
	panel.addEventListener('cancel', (e) => {
		e.preventDefault();
		close();
	});
	launch.onclick = () => actions.equip(kit.primary);
	el.addEventListener('click', (e) => {
		const button = (e.target as Element).closest<HTMLButtonElement>('button');
		if (!button || button.disabled) return;
		const { act, id, fit, seed } = button.dataset;
		const place = button.dataset.place;
		if (place === 'yard' || place === 'range' || place === 'field') {
			actions.store();
			actions.travel?.(place);
			return;
		}
		if (act === 'close') close();
		else if (act === 'audition') actions.audition(current);
		else if (act === 'bench' || act === 'controls' || act === 'travel') {
			if (!panel.open || tab !== act) open(act);
		} else if (act === 'stow') actions.stow();
		else if (act === 'tutorial') {
			close();
			actions.tutorial();
		} else if (act === 'reset') {
			settings.reset();
			renderPage();
		} else if (act === 'roll') {
			actions.seed(crypto.getRandomValues(new Uint32Array(1))[0]);
			renderPage();
		} else if (seed !== undefined) {
			const next = actions.seed() - (actions.seed() % 6) + Number(seed);
			actions.seed(next > 0xffffffff ? next - 6 : next);
			renderPage();
		} else if (id) {
			actions.equip(id as GunId);
			current = id as GunId;
			renderPage();
		} else if (fit !== undefined) {
			actions.fit(current, Number(fit));
			renderPage();
		}
	});
	page.addEventListener('input', (e) => {
		const target = e.target as HTMLInputElement;
		const key = target.dataset.option as OptionKey | undefined;
		const output = target.parentElement?.querySelector('output');
		if (key) {
			const f: Field = FIELDS[key];
			const v = settings.set(
				key,
				f.kind === 'switch' ? target.checked : f.kind === 'range' ? target.valueAsNumber : (target.value as never)
			);
			if (output && f.kind === 'range') line(output, String(v) + f.unit);
		} else if (target.hasAttribute('data-volume')) {
			actions.sound(target.valueAsNumber / 100);
			previewAvailability();
			if (output) line(output, target.value + '%');
		}
	});
	page.addEventListener('change', (e) => {
		const target = e.target as HTMLInputElement;
		const key = target.dataset.kit;
		if (key && actions.locked()) return;
		if (key === 'grenade') kit.grenade = target.value === '1' ? 1 : 0;
		else if (key === 'smoke') kit.smoke = target.value === '2' ? 2 : target.value === '0' ? 0 : 1;
		else if (key === 'primary' || key === 'sidearm') {
			kit[key] = target.value as GunId;
			if (kit.primary === kit.sidearm) kit.sidearm = 'pistol';
			launch.innerHTML = `${icon(kit.primary)} Firearms <kbd>${ORDER.indexOf(kit.primary) + 1}</kbd>`;
		} else if (target.hasAttribute('data-number'))
			actions.seed(Math.min(4294967295, Math.max(0, target.valueAsNumber)) >>> 0);
		else return;
		actions.store();
		renderPage();
	});

	signal.addEventListener(
		'abort',
		() => {
			el.remove();
			document.body.classList.remove('fp-active');
		},
		{ once: true }
	);
	return {
		open,
		close,
		navigate: panelPad(panel, page, viewer),
		get inspection() {
			return viewer.projection;
		},
		get modal() {
			return panel.open;
		},
		get preview() {
			return panel.open && tab === 'bench';
		},
		get bench() {
			const rect = panel.getBoundingClientRect();
			// A negative fraction docks the inspector above the workbench in portrait mode.
			const edge =
				window.innerWidth <= 650 ? rect.top / Math.max(1, window.innerHeight) - 1 : rect.right / window.innerWidth;
			return [edge, ...viewer.rotation];
		},
		selected(id: GunId) {
			if (id !== current) viewer.reset();
			current = id;
		},
		refresh() {
			if (panel.open) renderPage();
		},
		note(text: string, ms = 1400) {
			message = text;
			expires = performance.now() + ms;
		},
		hurt(bearing: number) {
			const time = performance.now();
			if (wounds.length >= 6) wounds.shift()!.arc.remove();
			const arc = document.createElement('div');
			arc.className = 'fp-wound';
			threats.append(arc);
			wounds.push({ arc, bearing, time });
		},
		woundDirection(yaw: number) {
			const last = wounds.at(-1);
			if (last && performance.now() - last.time < 300) return rotation(last.bearing, yaw);
		},
		hit(damage: number, head: boolean, down: boolean) {
			until = performance.now() + 310;
			marker.classList.toggle('down', down);
			marker.classList.toggle('head', !down && head);
			line(get('.fp-hit b'), (down ? 'DOWN  ' : head ? 'HEAD  ' : '') + damage);
		},
		show(on: boolean, blocked: boolean) {
			document.body.classList.toggle('fp-active', on && !blocked);
			field.toggleAttribute('hidden', !on || blocked || panel.open);
			launch.toggleAttribute('hidden', on || blocked);
		},
		update(f: Frame) {
			const s = settings.values,
				g = f.play.gunOf(f.id),
				p = f.play;
			if (last !== f.id) {
				last = f.id;
				get('.fp-gun').innerHTML = icon(f.id);
				line(get('.fp-name b'), g.name);
				line(get('.fp-name small'), mode[f.id]);
			}
			const ratio = g.heat ? p.heat : p.mag / g.magazine;
			const pct = (v: number) => Math.round(100 * v) + '%';
			line(rounds, g.heat ? pct(p.heat) : String(p.mag).padStart(2, '0'));
			line(reserve, g.heat ? 'HEAT' : '/ ' + p.reserve);
			bar.style.width = pct(ratio);
			get('.fp-ammo').classList.toggle('low', g.heat ? ratio > 0.75 : ratio < 0.24);
			line(life, String(f.hp));
			line(pose, f.pose);
			health.style.width = pct(f.hp / 100);
			life.classList.toggle('low', f.hp < 30);
			line(pouch, `${glyph('throw', f.device)}   ${KIND_NAMES[f.grenade]}  × ${f.count}`);
			const degree = Math.round((450 - (f.bearing * 180) / Math.PI) % 360) % 360;
			line(needle, ['N', 'NE', 'E', 'SE', 'S', 'SW', 'W', 'NW'][Math.round(degree / 45) % 8]);
			line(heading, String(degree).padStart(3, '0') + '°');
			line(state, f.now < expires ? message : f.status);
			threatsAt(f);
			marker.toggleAttribute('hidden', f.now > until);
			scope.toggleAttribute('hidden', !f.flat);
			fuse.toggleAttribute('hidden', !f.fuse);
			if (f.fuse) {
				line(seconds, f.fuse.toFixed(1) + 's');
				fuse.style.setProperty('--time', pct(f.fuse / grenade(0).fuse));
				fuse.classList.toggle('urgent', f.fuse < 1.2);
			}
			reticle.toggleAttribute('hidden', p.ads > 0.58 || !!p.flourish || p.raise < 0.93 || f.hp <= 0 || !!f.fuse);
			if (reticle.dataset.shape !== s.reticleShape) reticle.dataset.shape = s.reticleShape;
			reticle.style.setProperty('--t', s.reticleThickness + 'px');
			reticle.style.setProperty('--s', s.reticleSize + 'px');
			reticle.style.setProperty('--gap', Math.min(96, Math.max(4, f.gap)) + 'px');
			reticle.style.color = RETICLE_COLOURS[s.reticleColour];
			haze.style.opacity = String(f.smoke ? 1 : f.suppressed);
			haze.classList.toggle('smoke', f.smoke);
			prompts(f.device);
			if (showKeys !== !f.locked) {
				showKeys = !f.locked;
				get('.fp-keys').hidden = !showKeys;
			}
			line(prompt, f.locked ? '' : f.device !== 'keyboard' ? '' : f.drag ? 'Drag to look' : 'Click to capture mouse');
			guide.toggleAttribute('hidden', !f.card);
			if (f.card && lastGuide !== f.card.text) {
				lastGuide = f.card.text;
				line(guide, `${f.card.index}/${f.card.total}    ${f.card.text}    ·    ${f.card.skip}`);
			}
		}
	};
}
