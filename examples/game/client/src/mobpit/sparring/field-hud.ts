import { DOWN, EVADE, GRAB, GUARD, HEAVY, LEFT, LIGHT, RIGHT, UP, labels, type Status } from './moves.ts';
import { MODIFIER } from './field-input.ts';
import './field.css';

export type Device = 'keys' | 'pad' | 'ps';
export type StreetHud = {
	device: Device;
	locked: boolean;
	paired: boolean;
	hostile: boolean;
	hp: number;
	playerHp: number;
	stumble?: number;
	knockdown?: number;
	running?: boolean;
	distance: number;
	point?: [number, number];
	next?: { point?: [number, number]; hostile: boolean };
	status?: Status;
	approachingGrip: boolean;
	tightGrip: boolean;
	closing: boolean;
	direction: number;
	armed: boolean;
};

type Hint = [bits: number, key: string, action: string];
type Guidance = {
	context: 'standing' | 'approach' | 'grapple' | 'defense' | 'ground' | 'action' | 'down';
	title: string;
	hints: Hint[];
	detail?: string;
	urgent?: boolean;
	fraction?: number;
	directional?: boolean;
};

const devices = {
	keys: { light: 'J', heavy: 'K', grab: 'L', guard: 'U', evade: 'E', modifier: 'Shift', focus: 'Tab', directions: ['W', 'S', 'A', 'D'] },
	pad: { light: 'X', heavy: 'A', grab: 'B', guard: 'Y', evade: 'RB', modifier: 'RT', focus: 'LT', directions: ['↑', '↓', '←', '→'] },
	ps: { light: '□', heavy: '✕', grab: '○', guard: '△', evade: 'R1', modifier: 'R2', focus: 'L2', directions: ['↑', '↓', '←', '→'] }
};

/** Describe the available actions, including the throw chosen by the current
 * direction. No state is changed by evaluating the prompt. */
export function guidance(info: StreetHud): Guidance {
	const { status: s, device, armed } = info;
	const { light, heavy, grab, guard, evade, modifier, directions } = devices[device];
	const mod = (key: string) => modifier + '+' + key;
	const dodge: Hint = [EVADE, evade, 'Dodge'];
	const reverse: Hint = [GUARD, guard, armed ? 'Parry' : 'Reverse'];
	const me = s?.action[0] ?? 'Ready', them = s?.action[1] ?? 'Ready';
	const age = s?.age[1] ?? 0;
	const foe = s?.lead === 1, pair = s?.lead != null;
	const window = s?.window;
	const progress = window && age >= window[0] && age <= window[1]
		? (window[1] - age + 1) / (window[1] - window[0] + 1) : undefined;
	if (info.playerHp <= 0 || info.hp <= 0) return { context: 'down', title: '', hints: [] };

	if (info.knockdown) return { context: 'down', title: info.knockdown < 24 ? 'Knocked down' : 'Getting up', hints: [] };
	if (me === 'Clothesline') return { context: 'action', title: 'Clothesline', hints: [] };
	if (info.stumble) return { context: 'down', title: info.stumble < 23 ? 'Stumbled' : 'Getting up', hints: [] };
	if (!armed && !foe && (me === 'Clinch' || me === 'Reach' || info.approachingGrip)) {
		const dir = info.direction & (UP | DOWN | LEFT | RIGHT);
		const side = Number(!!(dir & RIGHT)) - Number(!!(dir & LEFT));
		const lightName = dir & UP || side ? 'Hip throw' : dir & DOWN ? 'Double-leg' : 'Knee';
		const heavyName = dir & UP || (side && side === (s?.face ?? 1)) ? 'Slam' : dir & DOWN || side ? 'Reap' : 'Shoulder';
		const aim = [UP, DOWN, LEFT, RIGHT].map((bit, i) => dir & bit ? directions[i] : '').filter(Boolean).join('+');
		const directed = (key: string) => aim ? aim + '+' + key : key;
		const detail = info.tightGrip ? (dir ? 'Go neutral for a knee' : 'Try a knee or whip')
			: device === 'keys' ? 'WASD changes throw' : 'Left stick changes throw';
		return {
			context: 'grapple', title: info.tightGrip ? 'No room to throw' : me === 'Clinch' ? 'Grapple' : 'Choose a follow-up',
			detail, directional: true, fraction: progress,
			hints: [[dir | LIGHT, directed(light), lightName], [dir | HEAVY, directed(heavy), heavyName],
				[MODIFIER | LIGHT, mod(light), 'Takedown'], [dir | GRAB, directed(grab), 'Irish whip'],
				[EVADE, evade, me === 'Clinch' ? 'Let go' : 'Cancel']]
		};
	}
	if (foe && me === 'Clinch') return { context: 'grapple', title: age < 4 ? 'Caught' : 'Break the grip', urgent: age >= 4, fraction: progress, hints: [[GRAB, grab, 'Escape']] };
	if (!foe && s?.mount != null) return s.mount
		? { context: 'ground', title: 'Following down', hints: [] }
		: { context: 'ground', title: 'Opponent down', detail: 'Move to step away', hints: [[GRAB, grab, 'Mount']] };
	if (me === 'Mount') return foe
		? { context: 'ground', title: 'Prepare to bridge', hints: [] }
		: { context: 'ground', title: 'Mounting', hints: [[LIGHT, light, 'Ground punch']] };
	if (me === 'Control') return foe
		? { context: 'ground', title: 'Underneath', urgent: progress !== undefined, fraction: progress, hints: [[GRAB, grab, 'Bridge'], [GUARD, guard, 'Hold cover']] }
		: { context: 'ground', title: 'Top control', detail: 'Move to stand', fraction: progress, hints: [[LIGHT, light, 'Ground punch'], [GRAB, grab, 'Let up']] };
	if (foe && me === 'Ground') return { context: 'ground', title: 'Ground punch', hints: [[GUARD, guard, 'Hold cover']] };
	if (foe && progress !== undefined) return { context: 'defense', title: armed ? 'Parry now' : 'Reverse now', urgent: true, fraction: progress, hints: [reverse] };
	if (s) {
		const until = (s.cue[1] ?? -100) - age;
		const warning = s.reversalTicks + 4;
		const incoming = !pair && !s.hitStop && (me === 'Ready' || me === 'Cover' || s.canCancel[0]) &&
			until > 0 && until <= warning && s.gap <= s.reach[1] + 180;
		if (incoming) {
			const now = until <= s.reversalTicks && s.gap <= s.reach[1] && s.parryReady[0];
			const title = s.parry[0] ? armed ? 'Parrying' : 'Reversing' : now ? armed ? 'Parry now' : 'Reverse now' : (labels[them] ?? them) + ' incoming';
			return { context: 'defense', title, urgent: now && !s.parry[0], fraction: until / warning,
				hints: [...(s.parryReady[0] ? [reverse] : []), ...(!s.slip[0] ? [dodge] : [])] };
		}
		if (s.canCancel[0]) return { context: 'action', title: labels[me] ?? me, hints: [[GUARD, guard, armed ? 'Cancel to guard' : 'Feint'], [EVADE, evade, 'Cancel to dodge']] };
		if (pair) {
			const landed = !foe && s.event.action === me && (s.event.kind === 'Landed' || s.event.kind === 'Blocked');
			const detail = landed && (me === 'Double' || me === 'Ground') ? 'Move to stand'
				: landed && s.canMove ? 'Move to step away' : undefined;
			return { context: 'action', title: labels[me] ?? me, detail, hints: foe && window && age < window[0] ? [reverse] : [] };
		}
	}
	const title = info.closing ? 'Closing distance' : me !== 'Ready' ? labels[me] ?? me : info.locked && info.distance > (armed ? 1.5 : 1.25) ? 'Approach' : '';
	const heavyKey = device === 'keys' ? heavy : mod(light);
	const hints: Hint[] = armed
		? [[LIGHT, light, 'Slash'], [HEAVY, heavyKey, 'Cleave'], [GRAB, grab, 'Bash'], [GUARD, guard, 'Guard'], dodge]
		: [[LIGHT, light, info.running ? 'Clothesline' : 'Strike'], [HEAVY, heavyKey, 'Heavy'], [GRAB, grab, 'Grab'], [MODIFIER | GRAB, mod(grab), 'Double-leg'],
			[MODIFIER | HEAVY, mod(device === 'keys' ? heavy : evade), 'Push kick'], dodge];
	if (!armed && (info.hostile || s)) hints.push([GUARD, guard, 'Reverse / dodge']);
	return { context: info.closing || title === 'Approach' ? 'approach' : 'standing', title, hints };
}

function write(node: HTMLElement, value: string) {
	if (node.textContent !== value) node.textContent = value;
}

function healthValue(value: number) { return Math.max(0, Math.min(100, value)); }

export function fieldHud(signal: AbortSignal, press: (bits: number, pointer?: number) => void, focus: () => void, next: () => void) {
	const root = document.createElement('div');
	root.className = 'street-fight-ui';
	root.innerHTML = `
		<div id="street-fight-target" class="street-fight-marker" aria-label="Pedestrian" hidden>
			<div class="street-fight-health" role="progressbar" aria-label="Pedestrian health" aria-valuemin="0" aria-valuemax="100" hidden><i></i></div>
			<i class="street-fight-chevron" aria-hidden="true"></i>
		</div>
		<div class="street-fight-marker street-fight-next" aria-hidden="true" hidden>
			<span>Next</span><i class="street-fight-chevron"></i>
		</div>
		<div class="street-fight-panel">
			<div class="street-fight-note" role="status" hidden></div>
			<section id="street-fight-controls" aria-label="Street combat" hidden>
				<div class="street-fight-context" hidden>
					<strong class="street-fight-prompt" role="status"></strong>
					<small class="street-fight-detail" hidden></small>
				</div>
				<div class="street-fight-keys" role="group" aria-label="Combat actions"></div>
				<div class="street-fight-focus">
					<button type="button" class="street-fight-cycle" aria-label="Next pedestrian" hidden></button>
					<button type="button" data-action="focus" aria-pressed="false"><kbd></kbd><span>Focus</span></button>
				</div>
				<div class="street-fight-directions" role="group" aria-label="Throw direction" hidden></div>
				<i class="street-fight-window" aria-hidden="true" hidden></i>
			</section>
		</div>`;
	const get = <T extends HTMLElement = HTMLElement>(selector: string) => root.querySelector<T>(selector)!;
	const marker = get('#street-fight-target'), chevron = get('.street-fight-chevron');
	const nextMarker = get('.street-fight-next');
	const health = get('.street-fight-health'), healthFill = get('.street-fight-health i');
	const controls = get('#street-fight-controls'), context = get('.street-fight-context');
	const prompt = get('.street-fight-prompt'), detail = get('.street-fight-detail'), keyRow = get('.street-fight-keys');
	const directional = get('.street-fight-directions'), reversal = get('.street-fight-window'), notice = get('.street-fight-note');
	const focusButton = get<HTMLButtonElement>('[data-action=focus]'), focusKey = get('[data-action=focus] kbd'), focusLabel = get('[data-action=focus] span');
	const cycle = get<HTMLButtonElement>('.street-fight-cycle');
	cycle.onclick = e => { if (e.detail) cycle.blur(); next(); };
	const coarse = matchMedia('(pointer: coarse)');
	focusButton.onclick = e => { if (e.detail) focusButton.blur(); focus(); };

	const release = (e: PointerEvent) => press(0, e.pointerId);
	window.addEventListener('pointerup', release, { signal, capture: true });
	window.addEventListener('pointercancel', release, { signal, capture: true });
	function actionButton(bits: number, key: string, action: string, direction = false) {
		const button = document.createElement('button');
		button.type = 'button';
		button.dataset.bits = String(bits);
		const cap = document.createElement('kbd');
		cap.textContent = key;
		button.append(cap);
		if (direction) button.setAttribute('aria-label', action);
		else button.append(action);
		button.onpointerdown = e => {
			if (e.button !== 0) return;
			e.preventDefault();
			press(bits, e.pointerId);
		};
		button.onclick = e => { if (e.detail === 0) press(bits); };
		return button;
	}
	for (const [bits, key, text] of [[UP, '↑', 'Forward'], [DOWN, '↓', 'Back'], [LEFT, '←', 'Left'], [RIGHT, '→', 'Right']] as Hint[]) {
		directional.append(actionButton(bits, key, text, true));
	}

	document.body.append(root);
	let timer = 0, last = '';
	function place(node: HTMLElement, point: StreetHud['point'], hostile: boolean) {
		if (!point || !point.every(Number.isFinite) || point[0] < 0 || point[0] > innerWidth || point[1] < 0 || point[1] > innerHeight) {
			node.hidden = true;
			return;
		}
		node.style.transform = `translate(${point[0]}px, ${point[1]}px) translate(-50%, -100%)`;
		node.dataset.hostile = String(hostile);
		node.hidden = false;
	}
	function close() {
		marker.hidden = nextMarker.hidden = controls.hidden = true;
	}
	function clearMessage() {
		clearTimeout(timer);
		notice.hidden = true;
	}
	signal.addEventListener('abort', () => { root.remove(); clearTimeout(timer); }, { once: true });
	return {
		close,
		clearMessage,
		message(text: string) {
			write(notice, text);
			notice.hidden = false;
			clearTimeout(timer);
			timer = window.setTimeout(clearMessage, 2400);
		},
		draw(info: StreetHud) {
			const { device, point, hostile, locked, next } = info;
			const hp = healthValue(info.hp), focused = locked && !next;
			place(nextMarker, next?.point, !!next?.hostile);
			place(marker, focused || hostile || hp < 100 ? point : undefined, hostile);
			if (!marker.hidden) {
				marker.dataset.locked = String(focused);
				chevron.hidden = !focused;
				health.hidden = !hostile && hp >= 100;
				health.setAttribute('aria-valuenow', String(hp));
				healthFill.style.transform = `scaleX(${hp / 100})`;
			}
			const g = guidance(info);
			controls.hidden = !locked && !g.hints.length && !g.title;
			controls.dataset.device = device;
			controls.dataset.locked = String(locked);
			controls.dataset.context = g.context;
			controls.classList.toggle('urgent', !!g.urgent);
			context.hidden = !g.title && !g.detail;
			write(prompt, g.title);
			detail.hidden = !g.detail;
			write(detail, g.directional && coarse.matches && device === 'keys' && !info.tightGrip ? 'Hold a direction' : g.detail ?? '');
			directional.hidden = !g.directional;
			reversal.hidden = g.fraction === undefined;
			reversal.style.transform = `scaleX(${Math.max(0, Math.min(1, g.fraction ?? 0))})`;
			focusButton.setAttribute('aria-pressed', String(locked));
			write(focusKey, devices[device].focus);
			write(focusLabel, locked ? 'End focus' : 'Focus');
			cycle.hidden = !locked && !info.paired;
			write(cycle, coarse.matches && device === 'keys' ? 'Next' : device === 'keys' ? '[ ] Target' : `Hold ${devices[device].focus} + right stick`);
			focusButton.title = device === 'keys' ? 'Toggle focus · [ and ] cycle pedestrians' : `Tap ${devices[device].focus} to toggle focus. Hold it and flick the right stick to cycle.`;
			const hint = g.hints.map(h => h.join('/')).join(' ');
			if (hint !== last) {
				last = hint;
				keyRow.replaceChildren(...g.hints.map(([bits, key, action]) => actionButton(bits, key, action)));
			}
			keyRow.hidden = !g.hints.length;
		}
	};
}
