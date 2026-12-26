import { playerFields, type WardrobeEvent } from '#mobpit';
import type { MobPitClient } from './client.ts';
import {
	choose, cutHair, features, figures, finds, fittingFrames, haircut, itemIndex, itemName, measure, presets, read,
	requiredRank, sculpt, styles, unowned,
	type Catalog, type Field, type Selection
} from './outfit.ts';
import './wardrobe.css';

export type FittingRoom = {
	draw(
		look: number, gear: number, angle: number, zoom: number, action: number, elapsed: number,
		light: number, sample: number, condition: number, wear: number, equipped: number, physique: number
	): void;
	free(): void;
};

type Options = {
	pit: MobPitClient;
	catalog: Catalog;
	preview: (canvas: HTMLCanvasElement) => Promise<FittingRoom>;
	signal: AbortSignal;
	blocked: () => boolean;
	start: 'create' | 'open' | 'play';
};

const lines: Record<string, string> = {
	person: 'M8 3l4-1 4 1 1 5-2 5-3 2-3-2-2-5z M9 14l-6 3-1 5h20l-1-5-6-3',
	sword: 'M3 21l6-6m-4-4 8 8M8 14 17 4l5-2-2 5-10 9',
	shield: 'M3 5l9-3 9 3v7l-3 6-6 4-6-4-3-6zM12 3v18M4 9h16',
	base: 'M3 6h18l1 12h-8l-2-5-2 5H2z M4 9h16',
	shirt: 'M8 3l-6 4 2 5 3-1v10h10V11l3 1 2-5-6-4c0 5-8 5-8 0z',
	legs: 'M5 3h14l1 18h-6l-2-11-2 11H4zM6 7h12',
	feet: 'M4 3h9l1 10 7 3v5H3zM4 7h9M4 18h17',
	coat: 'M9 2 4 5l2 7-2 9 8-2 8 2-2-9 2-7-5-3-3 5zM12 7v12M6 12h12',
	neck: 'M3 6q9-6 18 0l-1 8-8 7-8-7zM3 7q9 7 18 0M5 12l7 4 7-4',
	waist: 'M2 9h20v6H2zM9 7h6v10H9zM5 12h1M18 12h1',
	shoulders: 'M3 16C1 10 6 4 12 4s11 6 9 12l-9 4zM3 12l9 4 9-4',
	arms: 'M5 3h14l-2 18H7zM7 16l10-6M6 11l12-6',
	glasses: 'M2 10l1 6 3 2h2l2-2 1-6zM13 10l1 6 2 2h2l3-2 1-6zM11 12h2M2 10l2-4M22 10l-2-4',
	shell: 'M12 2l7 10a7.5 7.5 0 1 1-14 0zM8 14a4 4 0 0 0 4 4',
	lock: 'M5 10h14v11H5zM8 10V7a4 4 0 118 0v3M12 14v3',
	rotate: 'M5 9C-1 11 2 16 12 16s13-5 7-7M4 6l1 4-4 1M12 3v18',
	shuffle: 'M3 6h4c4 0 6 12 10 12h4l-3 3M3 18h4c4 0 6-12 10-12h4l-3-3M18 9l3-3M18 15l3 3',
	close: 'M5 5l14 14M19 5 5 19',
	check: 'M3 12l6 6L21 5',
	reset: 'M3 10a9 9 0 119 11 9 9 0 01-8-5M3 4v6h6'
};
function icon(key: string) {
	return `<svg viewBox="0 0 24 24" aria-hidden="true"><path d="${lines[key]}"/></svg>`;
}

// Only constant catalog labels and numeric values enter this markup.
// Player names and network messages are always assigned through textContent.
function controls(field: Field, catalog: Catalog): string {
	const { key, ranks } = field;
	const slot = catalog.slots.includes(field);
	const local = catalog.physique.includes(field);
	const colors = catalog.colors[key];
	const { items, hair } = catalog.collection;
	const labels = slot ? items[key]!.slice(1) : key === 'hair' ? hair : styles[key];
	const title = slot ? items[key]![0] : features[key];
	const choices = colors ? colors.map(n => '#' + n.toString(16).padStart(6, '0')) : labels;
	const tag = slot ? icon(key) : '';
	const buttons = choices?.map((label, i) =>
		`<button type="button" data-value="${i}" aria-label="${title} · ${label}" title="${label}"${colors ? ` style="--swatch:${label}"` : ''}>${colors ? '' : label}${ranks[i] ? icon('lock') : ''}</button>`
	).join('');
	return `<div class="vr-field" data-field="${key}" role="group" aria-label="${title}">
		<span>${tag}${title}</span>
		${buttons ? `<div class="${colors ? 'vr-swatches' : 'vr-options'}">${buttons}</div>`
			: `<div class="vr-range"><input type="range" min="${local ? -8 : 0}" max="${local ? 7 : field.mask}" step="1" aria-label="${title}"><output></output></div>`}
	</div>`;
}

export function wardrobe({ pit, catalog, preview, signal, blocked, start }: Options) {
	const slot = Object.fromEntries(catalog.slots.map(f => [f.key, f]));
	const feature = Object.fromEntries(catalog.features.map(f => [f.key, f]));
	const body = Object.fromEntries(catalog.physique.map(f => [f.key, f]));
	const all = { ...slot, ...feature, ...body };
	const profiles = figures(catalog);
	const samples = presets(catalog);
	const effects: Record<string, string> = {
		base: 'Hold Q to fly, even under clothing', sword: '+5 melee damage', shield: 'Full frontal block',
		feet: '−1 damage per hit', arms: '−1 damage per hit', shoulders: '−1 damage per hit'
	};
	const rows = (...keys: string[]) => keys.map(key => controls(all[key], catalog)).join('');
	const launcher = document.createElement('button');
	launcher.className = 'vr-launch';
	launcher.type = 'button';
	launcher.innerHTML = icon('person') + 'Character <kbd>U</kbd>';
	launcher.disabled = true;
	const notice = document.createElement('div');
	notice.className = 'vr-notice';
	notice.setAttribute('role', 'status');
	notice.hidden = true;

	const panel = document.createElement('dialog');
	panel.className = 'vr';
	panel.setAttribute('aria-label', 'Your character');
	panel.innerHTML = `
		<div class="vr-scene">
			<canvas aria-label="Character preview. Drag to rotate." tabindex="0"></canvas>
			<div class="vr-loading" role="status">Preparing preview…</div>
			<div class="vr-identity"><small>Mob Pit</small><h2></h2></div>
			<div class="vr-rotate"><button type="button" data-op="left" aria-label="Rotate left">‹</button>
				<span>${icon('rotate')} Drag to turn</span><button type="button" data-op="right" aria-label="Rotate right">›</button></div>
			<div class="vr-studio" role="group" aria-label="Preview only">
				<select aria-label="Preview lighting" name="light" title="Preview lighting">
					<option value="0">Studio</option>
					<option value="1">Sunset</option>
					<option value="2">Moonlight</option>
				</select>
				<select aria-label="Preview condition" name="sample" title="Preview only. Your actual condition is saved during play.">
					<option value="0">As worn</option>
					<option value="4">Clean</option>
					<option value="1">Rain</option>
					<option value="2">Battle wear</option>
					<option value="3">Ash</option>
				</select>
			</div>
			<div class="vr-pose">
				<button type="button" data-op="zoom">${icon('person')}Face</button>
				<button type="button" data-op="boots">${icon('feet')}Feet</button>
				<button type="button" data-op="strike">${icon('sword')}Strike</button>
				<button type="button" data-op="guard">${icon('shield')}Guard</button>
				<button type="button" data-op="fly" hidden>Fly</button>
			</div>
		</div>
		<div class="vr-deck">
			<header>
				<div class="vr-tabs">
					<button type="button" data-op="features">Appearance</button>
					<button type="button" data-op="kit">Equipment</button>
				</div>
				<button type="button" data-op="cancel" aria-label="Cancel changes" title="Cancel changes (Esc)">${icon('close')}</button>
			</header>
			<div class="vr-scroll">
				<section class="vr-features">
					<nav class="vr-jump" aria-label="Appearance sections">
						<button type="button" data-jump="body">Body</button>
						<button type="button" data-jump="shape">Proportions</button>
						<button type="button" data-jump="face">Face</button>
						<button type="button" data-jump="groom">Hair</button>
					</nav>
					<div class="vr-rule" data-group="body">Physique <button type="button" data-op="randomize">${icon('shuffle')}Randomize</button></div>
					${rows('frame','skin','height')}
					<div class="vr-figures">${Object.keys(profiles).map(p => `<button type="button" data-figure="${p}">${p}</button>`).join('')}</div>
					<div class="vr-rule" data-group="shape">Proportions
						<button type="button" data-op="neutral">Reset shape</button>
					</div>
					<div class="vr-views" role="group" aria-label="Check proportions">
						<button type="button" data-op="front">Front</button>
						<button type="button" data-op="side">Side</button>
						<button type="button" data-op="back">Back</button>
					</div>
					${rows('build',...catalog.physique.map(f => f.key))}
					<div class="vr-rule" data-group="face">Face</div>
					${rows('face','nose','eyes')}
					<div class="vr-rule" data-group="groom">Hair</div>
					${rows('hairColor','beard','hair')}
				</section>
				<section class="vr-kit" hidden>
					<nav class="vr-jump" aria-label="Equipment sections">
						<button type="button" data-jump="sets">Outfits</button>
						<button type="button" data-jump="layers">Clothes</button>
						<button type="button" data-jump="footwear">Shoes</button>
						<button type="button" data-jump="accessories">Extras</button>
						<button type="button" data-jump="combat">Combat</button>
					</nav>
					<div class="vr-rule" data-group="sets">Outfits</div>
					<div class="vr-presets">${Object.keys(samples).map(p => `<button type="button" data-preset="${p}">${p}${requiredRank(catalog.slots, samples[p]) ? icon('lock') : ''}</button>`).join('')}</div>
					<div class="vr-rule" data-group="layers">Layers</div>
					${rows('coat','shell','shirt','dye','legs','trim','base')}
					<div class="vr-rule" data-group="footwear">Footwear</div>
					${rows('feet')}
					<div class="vr-rule" data-group="accessories">Accessories</div>
					${rows('glasses','neck','waist')}
					<div class="vr-rule" data-group="combat">Weapons & armor</div>
					${rows('sword','shield','shoulders','arms')}
				</section>
			</div>
			<footer>
				<p class="vr-status" role="status"></p>
				<div><button type="button" data-op="reset">${icon('reset')}Reset</button>
				<button type="button" data-op="save"></button></div>
			</footer>
		</div>`;
	document.body.append(launcher, notice, panel);
	const by = <T extends HTMLElement>(query: string) => panel.querySelector<T>(query)!;
	const op = (key: string) => by<HTMLButtonElement>(`[data-op="${key}"]`);
	const canvas = by<HTMLCanvasElement>('canvas');
	const light = by<HTMLSelectElement>('[name="light"]');
	const sample = by<HTMLSelectElement>('[name="sample"]');
	const name = by('h2');
	const status = by('.vr-status');
	const loading = by('.vr-loading');
	const save = op('save');
	const fields = [...panel.querySelectorAll<HTMLElement>('[data-field]')];
	const tabs = [op('features'), op('kit')];
	const motion = matchMedia('(prefers-reduced-motion: reduce)');
	let selected: Selection = { look: catalog.starters[0], gear: catalog.everyday, physique: 0 };
	let current: WardrobeEvent | undefined;
	let fitting: FittingRoom | undefined, mounting = false;
	let target = 0, zoom = 0, angle = -0.18, action = 0, hit = 0, hitAt = 0;
	let pointer: { x: number; initial: number } | undefined;
	let frames: ReturnType<typeof fittingFrames> = [];
	let saving = false, queued = false, sentAt = 0;
	let timer = 0, toastTimer = 0, releaseTimer = 0;
	let auto = start !== 'play';
	let equipment = false;
	let feedback = '';
	// What a quick equip from outside the panel says once it is saved.
	let equipped: string | undefined;
	const worn = (key: string) => read(selected.gear, slot[key]);
	const announce = (text: string) => {
		notice.textContent = text;
		notice.hidden = false;
		clearTimeout(toastTimer);
		toastTimer = window.setTimeout(() => { notice.hidden = true; }, 4200);
	};
	const lacking = () => unowned(catalog.slots, selected.gear, current?.owned ?? 0);
	const locked = () => lacking().length > 0;
	const dirty = () => selected.look !== current?.look || selected.gear !== current?.gear || selected.physique !== current?.physique;
	const setView = (value: number) => {
		target = value;
		op('zoom').innerHTML = icon('person') + (value === 1 ? 'Body' : 'Face');
		op('boots').innerHTML = icon('feet') + (value === -1 ? 'Body' : 'Feet');
		op('zoom').setAttribute('aria-pressed', String(value === 1));
		op('boots').setAttribute('aria-pressed', String(value === -1));
	};
	function show() {
		if (!current) return;
		for (const node of fields) {
			const field = all[node.dataset.field!];
			const { ranks } = field;
			const local = body[field.key];
			const value = local ? measure(selected.physique, field) : field === feature.hair ? haircut(selected, field, catalog)
				: read(slot[field.key] ? selected.gear : selected.look, field);
			const range = node.querySelector('input');
			if (range) {
				range.value = String(value);
				node.querySelector('output')!.textContent = local ? (value > 0 ? '+' : '') + value : String(value + 1);
			}
			for (const b of node.querySelectorAll('button')) {
				const choice = Number(b.dataset.value);
				b.setAttribute('aria-pressed', String(value === choice));
				const needed = ranks[choice] ?? 0;
				const item = itemIndex(field.key, choice, ranks);
				const missing = item >= 0 && !((current.owned >>> item) & 1);
				b.classList.toggle('vr-locked', missing);
				const perk = needed && effects[field.key] ? ' · ' + effects[field.key] : '';
				const unlock = missing ? ` · Unlock at ${needed} ${needed === 1 ? 'kill' : 'kills'} or find it in an arena` : '';
				b.title = b.getAttribute('aria-label') + perk + unlock;
				b.setAttribute('aria-description', (perk + unlock).replace(/^ · /, ''));
			}
		}
		for (const b of panel.querySelectorAll<HTMLButtonElement>('[data-preset]')) {
			const preset = samples[b.dataset.preset!];
			b.setAttribute('aria-pressed', String(preset === choose(selected.gear, catalog.hairBank, 0)));
			const rank = requiredRank(catalog.slots, preset);
			const missing = unowned(catalog.slots, preset, current.owned).length > 0;
			b.classList.toggle('vr-locked', missing);
			b.title = missing ? `Preview · Unlock at ${rank} kills or find the pieces in an arena` : b.dataset.preset!;
		}
		for (const b of panel.querySelectorAll<HTMLButtonElement>('[data-figure]')) {
			const match = profiles[b.dataset.figure!];
			b.setAttribute('aria-pressed', String(match.build === read(selected.look, feature.build) && match.physique === selected.physique));
		}
		for (const [i, tab] of tabs.entries()) tab.setAttribute('aria-pressed', String(i === +equipment));
		by('.vr-features').hidden = equipment;
		by('.vr-kit').hidden = !equipment;
		by('.vr-scroll').inert = saving;
		op('fly').hidden = !worn('base');
		if (!worn('base') && action === 5) action = 0;
		for (const [key, code] of [['guard',4],['fly',5]] as const)
			op(key).setAttribute('aria-pressed', String(action === code));
		save.disabled = saving || locked() || (!dirty() && current.revision > 0);
		op('reset').disabled = saving || !dirty();
		op('cancel').disabled = saving;
		save.innerHTML = icon('check') + (saving ? 'Saving…' : current.revision ? 'Save changes' : 'Create character');
		const missing = lacking().map(itemName).join(', ');
		const steel = Number(!!worn('shoulders')) + Number(!!worn('arms')) + Number(worn('feet') === 2);
		const perks = [
			worn('sword') && '+5 melee damage', worn('shield') && 'Full frontal block',
			worn('base') && 'Hold Q to fly', steel && '−' + steel + ' per hit'
		].filter(Boolean);
		status.classList.toggle('vr-alert', locked() || !!feedback);
		status.textContent = feedback || (missing
			? `Preview only · Not yours yet: ${missing}. Earn it with kills or find it in an arena.`
			: perks.join(' · ') || (current.rank < 5
				? `Next unlock · ${finds[current.rank + 1]} at ${current.rank + 1} ${current.rank ? 'kills' : 'kill'}`
				: 'All equipment unlocked'));
	}

	function tab(kit: boolean) {
		equipment = kit;
		by('.vr-scroll').scrollTop = 0;
		setView(0);
		show();
	}

	async function mount() {
		if (fitting || mounting) return;
		mounting = true;
		loading.hidden = false;
		loading.textContent = 'Preparing preview…';
		try {
			const room = await preview(canvas);
			if (signal.aborted) room.free();
			else fitting = room;
		} catch (error) {
			loading.textContent = 'Preview unavailable. Reopen to retry.';
			console.warn('Fitting room unavailable', error);
		} finally {
			mounting = false;
		}
	}

	function open(kit: boolean) {
		if (!current || blocked() || panel.open || document.querySelector('dialog[open], .pit-rooms.chart-open')) return;
		auto = false;
		clearTimeout(releaseTimer);
		if (document.pointerLockElement) document.exitPointerLock();
		launcher.removeAttribute('data-new');
		notice.hidden = true;
		selected = { look: current.look, gear: current.gear, physique: current.physique };
		name.textContent = '';
		feedback = '';
		angle = -0.18;
		zoom = action = hit = 0;
		sample.value = light.value = '0';
		setView(0);
		panel.showModal();
		tab(kit);
		panel.focus({ preventScroll: true });
		void mount();
	}

	function reset() {
		if (current) selected = { look: current.look, gear: current.gear, physique: current.physique };
		feedback = '';
		show();
	}

	function edit(field: Field, value: number) {
		if (saving) return;
		const key = slot[field.key] ? 'gear' : 'look';
		if (field === feature.frame) {
			// Carry over deliberate edits. Untouched hair follows the new preset.
			const old = catalog.starters[read(selected.look, field)];
			for (const part of [feature.hair, feature.beard]) {
				if (part === feature.hair && read(selected.gear, catalog.hairBank)) continue;
				if (read(selected.look, part) === read(old, part))
					selected.look = choose(selected.look, part, read(catalog.starters[value], part));
			}
		}
		if (body[field.key]) selected.physique = sculpt(selected.physique, field, value);
		else if (field === feature.hair) selected = cutHair(selected, field, catalog, value);
		else selected[key] = choose(selected[key], field, value);
		if (body[field.key] || field === feature.build || field === feature.height) setView(0);
		else if (field === slot.feet) setView(-1);
		else if (field === feature.hair || field === slot.glasses) setView(1);
		else if (key === 'gear' && field !== slot.neck) setView(0);
		feedback = '';
		if (field === slot.shell && worn('coat') < 2) feedback = 'Choose a jacket, hoodie or vest to see the outer dye.';
		if (field === slot.shirt && worn('coat') && worn('coat') !== 6) feedback = 'Your top is under the jacket. Take it off to see the top.';
		show();
	}

	function cancel() {
		if (!saving) panel.close();
	}

	function release() {
		fitting?.free();
		fitting = undefined;
		delete canvas.dataset.rendered;
	}

	function submit(): boolean {
		if (saving || !current || locked() || save.disabled) return false;
		if (pit.me()?.fields.dead) {
			feedback = 'Wait for respawn before saving.';
			show();
			return false;
		}
		frames = [];
		saving = queued = true;
		feedback = '';
		timer = window.setTimeout(() => {
			saving = queued = false;
			feedback = 'Save not confirmed. Reconnect or try again.';
			if (equipped) announce('Equip not confirmed. Press U to try again.');
			equipped = undefined;
			show();
		}, 9000);
		show();
		return true;
	}

	launcher.addEventListener('click', () => open(!!current?.revision || launcher.hasAttribute('data-new')));
	panel.addEventListener('cancel', event => {
		event.preventDefault();
		cancel();
	});
	panel.addEventListener('close', () => {
		if (panel.open) return;
		pointer = undefined;
		action = 0;
		launcher.blur();
		// Keep quick comparisons instant. Release the private stage when
		// the player returns to the game for a while.
		clearTimeout(releaseTimer);
		releaseTimer = window.setTimeout(release, 20_000);
	});
	window.addEventListener('keydown', event => {
		if (event.code !== 'KeyU' || event.repeat || event.metaKey || event.ctrlKey || event.altKey ||
			(event.target instanceof Element && event.target.closest('input, textarea, select, [contenteditable=true]'))) return;
		if (!panel.open && !blocked()) {
			event.preventDefault();
			open(!!current?.revision || launcher.hasAttribute('data-new'));
		}
	}, { signal });
	panel.addEventListener('keydown', event => {
		event.stopPropagation();
		if (event.code === 'KeyU' && !event.repeat) cancel();
		if (event.target !== canvas) return;
		if (event.key === 'ArrowRight') angle += 0.18;
		if (event.key === 'ArrowLeft') angle -= 0.18;
	});
	panel.addEventListener('keyup', event => event.stopPropagation());
	canvas.addEventListener('pointerdown', event => {
		canvas.setPointerCapture(event.pointerId);
		pointer = { x: event.clientX, initial: angle };
	});
	canvas.addEventListener('pointermove', event => {
		if (pointer) angle = pointer.initial + (event.clientX - pointer.x) * 0.012;
	});
	canvas.addEventListener('lostpointercapture', () => { pointer = undefined; });
	canvas.addEventListener('wheel', event => {
		event.preventDefault();
		setView(Number(event.deltaY < 0));
	}, { passive: false });
	panel.addEventListener('input', event => {
		if (!(event.target instanceof HTMLInputElement)) return;
		const key = event.target.closest<HTMLElement>('[data-field]')?.dataset.field;
		if (key) edit(all[key], event.target.valueAsNumber);
	});
	panel.addEventListener('click', event => {
		const button = event.target instanceof Element ? event.target.closest('button') : null;
		if (!button || button.disabled) return;
		const { value, preset, op, jump, figure } = button.dataset;
		if (jump) {
			const region = by(`[data-group="${jump}"]`);
			const scroll = by('.vr-scroll');
			scroll.scrollTop += region.getBoundingClientRect().top - scroll.getBoundingClientRect().top - button.parentElement!.offsetHeight;
			setView(jump === 'footwear' ? -1 : ['face','groom'].includes(jump) ? 1 : 0);
			return;
		}
		if ((figure || op === 'neutral') && !saving) {
			const profile = profiles[figure || 'Default'];
			selected.look = choose(selected.look, feature.build, profile.build);
			selected.physique = profile.physique;
			feedback = '';
			setView(0);
			show();
		} else if (value !== undefined) {
			const key = button.closest<HTMLElement>('[data-field]')!.dataset.field!;
			edit(all[key], Number(value));
		} else if (preset && !saving) {
			selected.gear = choose(samples[preset], catalog.hairBank, read(selected.gear, catalog.hairBank));
			setView(0);
			feedback = '';
			show();
		} else switch (op) {
			case 'features': tab(false); break;
			case 'kit': tab(true); break;
			case 'cancel': cancel(); break;
			case 'save': submit(); break;
			case 'reset': reset(); break;
			case 'front': setView(0); angle = 0; break;
			case 'side': setView(0); angle = -Math.PI / 2; break;
			case 'back': setView(0); angle = Math.PI; break;
			case 'left': angle -= Math.PI / 4; break;
			case 'right': angle += Math.PI / 4; break;
			case 'zoom': setView(target === 1 ? 0 : 1); break;
			case 'boots': setView(target === -1 ? 0 : -1); break;
			case 'strike': {
				setView(0);
				hit = performance.now() - hitAt < 950 ? hit % 3 + 1 : 1;
				hitAt = performance.now();
				action = hit;
				show();
				break;
			}
			case 'guard':
			case 'fly': {
				setView(0);
				const code = op === 'guard' ? 4 : 5;
				action = action === code ? 0 : code;
				show();
				break;
			}
			case 'randomize':
				selected.physique = catalog.physique.reduce((word, f) =>
					sculpt(word, f, Math.floor(Math.random() * 13) - 6), 0);
				selected.gear = choose(selected.gear, catalog.hairBank, Math.floor(Math.random() * 2));
				selected.look = catalog.features.reduce((word, f) =>
					choose(word, f, Math.floor(Math.random() * (f.ranks.length || f.mask + 1))), 0);
				if (read(selected.look, feature.frame)) selected.look = choose(selected.look, feature.beard, 0);
				feedback = '';
				show();
				break;
		}
	});

	pit.on('wardrobe', (event, zone) => {
		if (signal.aborted || (pit.room() && zone !== pit.room())) return;
		if (current && event.revision < current.revision) return;
		const before = current;
		current = event;
		launcher.disabled = false;
		if (event.status === 'earned' && event.rank > (before?.rank ?? 0)) {
			launcher.setAttribute('data-new', '');
			announce(`${finds[event.rank]} unlocked  ·  U to equip`);
		}
		if (saving && ['saved', 'locked', 'failed', 'conflict'].includes(event.status)) {
			clearTimeout(timer);
			saving = queued = false;
			if (event.status === 'saved' && !dirty()) {
				panel.close();
				announce(equipped ?? (worn('base') ? 'Skyweave active  ·  Hold Q to fly' : 'Character saved'));
			} else if (equipped) {
				announce(event.status === 'locked' ? 'That item is not yours yet.' : 'Could not equip. Press U to try again.');
			} else {
				feedback = event.status === 'failed' ? 'Save failed. Try again.' :
					event.status === 'locked' ? 'This item is still locked.' : 'Your character changed elsewhere. Reset to load it.';
			}
			equipped = undefined;
		} else if (!saving && panel.open && before && event.revision !== before.revision) {
			feedback = 'Your character changed elsewhere. Reset to load it.';
		}
		if (panel.open) show();
		if (start === 'create' && event.revision) auto = false;
	});

	signal.addEventListener('abort', () => {
		clearTimeout(timer);
		clearTimeout(toastTimer);
		clearTimeout(releaseTimer);
		launcher.remove();
		panel.remove();
		notice.remove();
		release();
	}, { once: true });
	return {
		open: () => panel.open,
		/** What the character wears and owns, once its profile has loaded. */
		current: () => current,
		/** Save `gear` on the current look without opening the panel (an
		 * arena's Quick Equip). False when it cannot be asked for now. */
		equip(gear: number, done: string): boolean {
			if (!current || saving || panel.open || blocked()) return false;
			selected = { look: current.look, gear, physique: current.physique };
			show();
			if (!submit()) return false;
			equipped = done;
			return true;
		},
		take(now: number) {
			if (!saving) return;
			if (!frames.length) {
				if (!queued && now - sentAt < 1300) return;
				queued = false;
				sentAt = now;
				frames = fittingFrames(selected, true);
			}
			return frames.shift();
		},
		draw(elapsed: number) {
			// A session menu or a renderer recovery can overlap the first
			// profile read. Wait until both input and the player are ready.
			if (auto && current && pit.me()) open(false);
			if (!panel.open) return;
			if (!name.textContent) {
				const me = pit.me();
				if (me) name.title = name.textContent = playerFields(me).name;
			}
			if (!fitting) return;
			zoom = motion.matches ? target : zoom + (target - zoom) * (1 - Math.exp(-0.016 * elapsed));
			try {
				const me = pit.me();
				const live = me && playerFields(me);
				fitting.draw(
					selected.look, selected.gear, angle, zoom, action, elapsed,
					Number(light.value), Number(sample.value),
					live?.condition ?? 0, live?.wear ?? 0, live?.gear ?? 0, selected.physique
				);
				if (action >= 1 && action <= 3) action = 0;
				loading.hidden = true;
				canvas.dataset.rendered = 'true';
			} catch (error) {
				release();
				loading.hidden = false;
				loading.textContent = 'Preview interrupted. Reopen to retry.';
				console.warn('Fitting room draw failed', error);
			}
		}
	};
}
