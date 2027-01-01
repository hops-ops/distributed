import { ARENA } from '#mobpit';
import { DOWN, EVADE, GRAB, GUARD, HEAVY, LEFT, LIGHT, RIGHT, UP, labels, type Status } from './moves.ts';
import { MODIFIER } from './field-input.ts';
import './field.css';

export type Device = 'keys' | 'pad' | 'ps';
type Action = 'sound' | 'leave' | 'waves' | 'focus' | 'kit' | 'rematch' | 'spar' | 'practice' | 'counter';
type Hint = [number, string, string];

const devices = {
	keys: ['J', 'K', 'L', 'U', 'E', 'W', 'S', 'Shift', 'A', 'D'],
	pad: ['X', 'A', 'B', 'Y', 'LB', '↑', '↓', 'RT', '←', '→'],
	ps: ['□', '✕', '○', '△', 'L1', '↑', '↓', 'R2', '←', '→']
};
const names = ['Training', 'Counters', 'Sparring', 'Versus', 'Arena wave'];

export type ArenaStatus = Status & { mode: number; approachingGrip: boolean };

export function guidance(s: ArenaStatus, device: Device): { title: string; hints: Hint[]; urgent?: boolean; fraction?: number } {
	const [x, a, b, y, evade, up, down, rt, left, right] = devices[device];
	const heavy = device === 'keys' ? a : rt + '+' + x;
	const [me, them] = s.action;
	const age = s.age[1];
	const foe = s.lead === 1;
	const pair = s.lead !== null;
	const window = s.window;
	const progress = window && age >= window[0] && age <= window[1] ? (window[1] - age + 1) / (window[1] - window[0] + 1) : undefined;
	const reverse: Hint = [GUARD, y, s.armed ? 'Parry' : 'Reverse'];
	const dodge: Hint = [EVADE, evade, 'Dodge'];
	const neutral: Hint[] = [[LEFT, left, 'Left'], [RIGHT, right, 'Right']];
	const event = s.event;
	const recent = event.serial && s.tick - event.tick <= 20;
	const results: Record<string, string> = { Missed: 'Out of reach', Blocked: 'Blocked', Parried: 'Parried',
		Evaded: 'Dodged', Escaped: 'Grip broken', Reversed: 'Reversed', Gripped: 'Grip secured', Held: 'Top control' };
	const result = event.kind === 'Landed'
		? (event.who ? 'Taken · ' : '') + labels[event.action] + (event.points && s.mode === 2 ? '  −' + event.points : '')
		: results[event.kind];
	if (s.winner !== null) return { title: s.mode === 4 ? 'Raider down' : s.winner === 0 ? 'You won' : 'Partner wins', hints: [] };
	if (s.mode === 2 && s.health.includes(0)) return { title: result || 'Knockdown', hints: [] };
	if (!s.armed && (me === 'Clinch' || me === 'Reach' || s.approachingGrip) && !foe) {
		return { title: me === 'Clinch' ? 'Front grapple' : 'Choose a follow-up', fraction: progress,
			hints: [[LIGHT, x, 'Knee'], [HEAVY, a, 'Throw'], [UP | LIGHT, up+'+'+x, 'Hip toss'],
				[UP | HEAVY, up+'+'+a, 'Slam'], [DOWN | HEAVY, down+'+'+a, 'Reap'],
				[MODIFIER | LIGHT, rt+'+'+x, 'Takedown'], [GRAB, b, 'Irish whip']] };
	}
	if (foe && me === 'Clinch') return { title: age < 3 ? 'Caught' : 'Break their grip', urgent: age >= 3, fraction: progress, hints: [[GRAB, b, 'Escape']] };
	if (!foe && s.mount != null) return s.mount
		? { title: 'Following to the mat', hints: [] }
		: { title: result || labels[me], hints: [[GRAB, b, 'Mount']] };
	if (me === 'Mount') return foe
		? { title: 'Prepare to bridge', hints: [] }
		: { title: 'Taking control', hints: [[LIGHT, x, 'Ground punch']] };
	if (me === 'Control') return foe
		? { title: 'Underneath', urgent: progress !== undefined, fraction: progress, hints: [[GRAB, b, 'Bridge'], [GUARD, y, 'Hold to cover']] }
		: { title: 'On top', fraction: progress, hints: [[LIGHT, x, 'Ground punch'], [GRAB, b, 'Let up']] };
	if (foe && me === 'Ground') return { title: 'Ground punch', hints: [[GUARD, y, 'Cover']], urgent: !!progress, fraction: progress };
	const until = (s.cue[1] ?? -100) - age;
	const warning = s.reversalTicks + 4;
	const incoming = !pair && !s.hitStop && (me === 'Ready' || me === 'Cover' || s.canCancel[0]) &&
		until > 0 && until <= warning && s.gap <= s.reach[1] + 180;
	if (foe && progress !== undefined) return { title: 'Reverse now', urgent: true, fraction: progress, hints: [reverse] };
	if (incoming) {
		const now = until <= s.reversalTicks && s.gap <= s.reach[1];
		const title = s.parry[0] > 0 ? (s.armed ? 'Parrying' : 'Reversing') :
			!s.parryReady[0] || !now ? labels[them] + ' incoming' : s.armed ? 'Parry now' : 'Reverse now';
		const hints = s.parryReady[0] ? [reverse] : [];
		if (!s.slip[0]) hints.push(dodge);
		return { title, urgent: now && !s.parry[0], fraction: until / warning, hints };
	}
	if (s.mode === 1 && !event.serial && me === 'Ready' && them === 'Ready') {
		return { title: 'Watch for the wind-up', hints: [reverse, dodge] };
	}
	if (s.canCancel[0]) return { title: labels[me], hints: [[GUARD, y, s.armed ? 'Cancel to guard' : 'Feint'], [EVADE, evade, 'Cancel to dodge']] };
	if (pair) return { title: recent && result || (foe ? 'Defend · ' : '') + labels[me], hints: foe ? [reverse] : [] };
	const title = recent && result || (me !== 'Ready' ? labels[me] :
		s.gap > (s.armed ? 1500 : 1250) ? 'Close the distance' :
		!s.tick ? s.armed ? 'Strike to begin' : 'Grab, then choose a throw' : 'In range');
	if (s.armed) return { title, hints: [...neutral, [LIGHT, x, 'Slash'], [HEAVY, heavy, 'Cleave'],
		[GRAB, b, 'Bash'], [GUARD, y, 'Guard / parry'], dodge] };
	return { title, hints: [...neutral, [LIGHT, x, 'Strike'], [HEAVY, heavy, 'Heavy'], [GRAB, b, 'Grab'],
		[DOWN | GRAB, down+'+'+b, 'Double-leg'],
		[MODIFIER | LIGHT, rt+'+'+(device === 'keys' ? x : y), 'Body shot'],
		[MODIFIER | HEAVY, rt+'+'+(device === 'keys' ? a : device === 'ps' ? 'R1' : 'RB'), 'Kick'],
		[GUARD, y, 'Reverse · hold to dodge']] };
}

const emblem = '<svg viewBox="0 0 42 42" width="42" height="42" fill="none" stroke="currentColor" stroke-width="1.6" aria-hidden="true"><path d="M21 1 39 11v20L21 41 3 31V11Z"/><path d="m11 12 19 19M31 12 12 31M10 12l5 1 13 13-3 2-13-13ZM32 12l-5 1-13 13 3 2 13-13Z" fill="currentColor"/><path d="m10 25 7 7m15-7-7 7"/></svg>';

function write(node: HTMLElement, text: string) {
	if (node.textContent !== text) node.textContent = text;
}

export function fieldHud(signal: AbortSignal, run: (action: Action) => void, press: (bits: number, pointer?: number) => void, travel: boolean) {
	const root = document.createElement('div');
	root.className = 'fight-ui';
	root.innerHTML = `
		<button type="button" class="fight-enter" data-action="focus" hidden>${emblem}<span>Spar</span> <kbd>Tab</kbd></button>
		<div role="status" class="fight-note" hidden></div>
		<section class="fight-session" hidden aria-label="Arena combat">
			<div class="fight-score">
				<div class="fight-player"><div><strong></strong><span></span></div><div class="fight-vital"><i></i></div><small></small></div>
				<div class="fight-mark">${emblem}<b></b></div>
				<div class="fight-player opponent"><div><strong></strong><span></span></div><div class="fight-vital"><i></i></div><small></small></div>
			</div>
			<div class="fight-bottom">
				<div class="fight-guide"><div class="fight-prompt" role="status"></div><i></i></div>
				<div class="fight-keys"></div>
				<nav class="fight-options" aria-label="Bout controls">
					<span class="fight-stick" hidden></span>
					<div class="fight-modes">
						<button type="button" data-action="spar">Spar</button>
						<button type="button" data-action="practice">Practice</button>
						<button type="button" data-action="counter">Counters</button>
					</div>
					<button type="button" data-action="kit"><span></span> <kbd>G</kbd></button>
					<button type="button" data-action="rematch">Restart <kbd>R</kbd></button>
					<button type="button" data-action="waves">Fight waves <kbd>↵</kbd></button>
					<button type="button" data-action="sound" aria-pressed="false">Sound off</button>
					<button type="button" data-action="leave">Leave <kbd>Tab</kbd></button>
				</nav>
			</div>
		</section>`;
	const get = (selector: string) => root.querySelector<HTMLElement>(selector)!;
	const enter = get('.fight-enter'), notice = get('.fight-note'), session = get('.fight-session');
	const mode = get('.fight-mark b'), guide = get('.fight-guide'), prompt = get('.fight-prompt'), bar = get('.fight-guide i');
	const keyRow = get('.fight-keys'), kit = get('[data-action=kit] span');
	const audio = get('[data-action=sound]');
	// A prompt can be replaced between pointerdown and pointerup, so
	// match releases at the window even after the button disappears.
	const release = (e: PointerEvent) => press(0, e.pointerId);
	window.addEventListener('pointerup', release, { signal, capture: true });
	window.addEventListener('pointercancel', release, { signal, capture: true });
	const players = Array.from(root.querySelectorAll<HTMLElement>('.fight-player')).map(p => ({
		name: p.querySelector('strong')!, hp: p.querySelector('span')!, fill: p.querySelector('i')!, move: p.querySelector('small')!
	}));
	const modes = Array.from(root.querySelectorAll('.fight-modes button'));
	const options = Array.from(root.querySelectorAll<HTMLButtonElement>('.fight-options button'));
	const stick = get('.fight-stick');
	let selected: HTMLButtonElement | undefined;
	function select(button?: HTMLButtonElement) {
		selected?.classList.remove('pad-focus');
		selected = button;
		selected?.classList.add('pad-focus');
	}
	for (const button of root.querySelectorAll<HTMLButtonElement>('[data-action]')) button.onclick = () => {
		button.blur();
		select();
		run(button.dataset.action as Action);
	};
	const link = document.createElement('a');
	if (travel) {
		const url = new URL(location.href);
		for (const k of ['city', 'toward', 'creator', 'fps', 'yard', 'range', 'warden']) url.searchParams.delete(k);
		url.searchParams.set('zone', ARENA.nearest);
		url.searchParams.set('fight', 'spar');
		link.href = url.href;
		link.innerHTML = emblem + ' Sparring';
		link.className = 'fight-enter';
		link.hidden = true;
		root.append(link);
	}
	document.body.append(root);
	let timer = 0, last = '', entry = '';
	const entryName = get('.fight-enter span');
	signal.addEventListener('abort', () => { close(); root.remove(); clearTimeout(timer); }, { once: true });
	function close() {
		select();
		session.hidden = true;
		document.body.classList.remove('in-fight');
	}
	return {
		close,
		clearChoice: () => select(),
		browse(direction: number) {
			const choices = options.filter(b => b.getClientRects().length);
			if (!choices.length) return;
			const active = choices.find(b => b.matches('.fight-modes [aria-pressed=true]'));
			const from = selected ?? active ?? (direction < 0 ? choices[0] : choices.at(-1)!);
			select(choices[(choices.indexOf(from) + direction + choices.length) % choices.length]);
		},
		choose() {
			selected?.click();
		},
		message(text: string) {
			notice.hidden = false;
			write(notice, text);
			clearTimeout(timer);
			timer = window.setTimeout(() => { notice.hidden = true; }, 2600);
		},
		available(phase: string, target: boolean) {
			const key = phase + Number(target);
			if (entry === key) return;
			entry = key;
			const warmup = ['idle', 'victory', 'wipe'].includes(phase);
			enter.hidden = !(warmup || phase === 'active');
			link.hidden = phase !== 'travel';
			write(entryName, warmup ? 'Spar' : target ? 'Engage' : 'Focus');
		},
		draw(s: ArenaStatus, device: Device, name: string, partner: string, wave: number | undefined, leaving: boolean, sound: boolean) {
			const live = wave !== undefined;
			const hp = s.health;
			if (session.hidden) {
				document.body.classList.add('in-fight');
				session.hidden = false;
				notice.hidden = true;
			}
			if (live !== session.classList.contains('live') || device === 'keys' && selected) select();
			session.classList.toggle('live', live);
			if (session.dataset.device !== device) {
				session.dataset.device = device;
				stick.hidden = device === 'keys';
				write(stick, device === 'ps' ? 'Right stick ↔ · R3 select' : 'Right stick ↔ · Click to select');
			}
			if (audio.getAttribute('aria-pressed') !== String(sound)) {
				audio.setAttribute('aria-pressed', String(sound));
				write(audio, sound ? 'Sound on' : 'Sound off');
			}
			write(mode, live ? 'Wave ' + wave : names[s.mode]);
			write(kit, s.armed ? 'Unarmed' : 'Sword & shield');
			modes.forEach((btn,i) => {
				const active = String([2,0,1][i] === s.mode);
				if (btn.getAttribute('aria-pressed') !== active) btn.setAttribute('aria-pressed', active);
			});
			players.forEach((p,i) => {
				write(p.name, i === 0 ? name : live ? 'Raider' : partner);
				write(p.hp, String(hp[i]));
				p.fill.style.transform = 'scaleX(' + Math.min(100,hp[i])/100 + ')';
				write(p.move, hp[i] === 0 ? 'Down' : labels[s.action[i]]);
			});
			const g = guidance(s, device);
			write(prompt, leaving ? 'Disengaging' : g.title);
			guide.classList.toggle('urgent', !!g.urgent);
			bar.hidden = g.fraction === undefined;
			bar.style.transform = 'scaleX(' + (g.fraction ?? 1) + ')';
			const hint = g.hints.map(h => h.join('/')).join(' ');
			if (hint === last) return;
			last = hint;
			keyRow.replaceChildren();
			for (const [bits, key, label] of g.hints) {
				const button = document.createElement('button');
				button.type = 'button';
				const cap = document.createElement('kbd');
				cap.textContent = key;
				button.append(cap, label);
				button.onpointerdown = e => { e.preventDefault(); press(bits, e.pointerId); };
				button.onclick = e => { if (e.detail === 0) press(bits); button.blur(); };
				keyRow.append(button);
			}
		}
	};
}
