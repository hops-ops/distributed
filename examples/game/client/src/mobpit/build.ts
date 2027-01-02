/**
 * Building. The part in one's hands shows where one points at, as the renderer
 * works it out. A click asks the room for it, which has the last word.
 */
import { BUTTON, type PitInput } from '#mobpit';
import { habitatShortcut } from './habitat-heading.ts';
import './build.css';

export interface BuildView {
	/** Returns {@link Plan} as JSON, if that part goes anywhere there. Shows none without a kind. */
	planPart?(kind: number | undefined, turned: number, x: number, y: number): string | undefined;
	view(): string;
}

type Plan = { input: PitInput; no: string | null };

// In the order of the simulation's `Kind::ALL`. The one after them takes a part down.
const PARTS = ['Platform', 'Floor', 'Stairs', 'Steps', 'Post', 'Wall', 'Doorway', 'Window', 'Roof', 'Gable, left', 'Gable, right', 'Take down'];
/** How far the wheel turns from one part to the next one. */
const NOTCH = 60;

export function buildMode(canvas: HTMLCanvasElement, signal: AbortSignal, blocked: () => boolean) {
	const bar = document.createElement('section');
	bar.className = 'build-bar';
	bar.hidden = true;
	bar.setAttribute('aria-label', 'Building');
	bar.innerHTML = `<p role="status"></p>
		<div><button type="button" aria-label="Part before">‹</button><output></output><button type="button" aria-label="Next part">›</button></div>
		<small><kbd>Wheel</kbd> Part <kbd>R</kbd> Turn <kbd>Click</kbd> <span></span> <kbd>C</kbd> Done</small>`;
	document.body.append(bar);
	signal.addEventListener('abort', () => bar.remove(), { once: true });
	const [status, name, verb] = ['p', 'output', 'small span'].map(at => bar.querySelector<HTMLElement>(at)!);
	const [before, after] = bar.querySelectorAll('button');
	let on = false, kind = 0, turned = 0, wheel = 0;
	let pointer = { x: 0, y: 0 };
	let text: string | undefined, plan: Plan | undefined;
	const takes = () => kind === PARTS.length - 1;
	const show = () => {
		bar.hidden = !on;
		name.textContent = PARTS[kind];
		verb.textContent = takes() ? 'Take down' : 'Build';
		status.textContent = '';
	};
	const set = (active: boolean) => {
		on = active;
		show();
	};
	const choose = (step: number) => {
		kind = (kind + step + PARTS.length) % PARTS.length;
		show();
	};
	before.addEventListener('click', () => { choose(-1); before.blur(); });
	after.addEventListener('click', () => { choose(1); after.blur(); });
	window.addEventListener('keydown', event => {
		if (!habitatShortcut(event)) return;
		if (event.code === 'KeyC') set(!on && !blocked());
		else if (!on) return;
		else if (event.code === 'KeyR') turned = (turned + (event.shiftKey ? 3 : 1)) % 4;
		else if (event.code === 'Escape') set(false);
	}, { signal });
	canvas.addEventListener('pointermove', event => {
		const box = canvas.getBoundingClientRect();
		pointer = { x: 2 * (event.clientX - box.left) / box.width - 1, y: 1 - 2 * (event.clientY - box.top) / box.height };
	}, { signal });
	canvas.addEventListener('wheel', event => {
		if (!on) return;
		event.preventDefault();
		wheel += event.deltaY * (event.deltaMode === WheelEvent.DOM_DELTA_LINE ? 20 : 1);
		const steps = Math.trunc(wheel / NOTCH);
		wheel -= steps * NOTCH;
		if (steps) choose(Math.sign(steps));
	}, { signal, passive: false });

	return {
		active: () => on,
		stop: () => set(false),
		/** Once per frame, before it is drawn. */
		refresh(view: BuildView) {
			if (on && blocked()) set(false);
			if (!on && !text) return;
			const { x, y } = view.view() === 'first' ? { x: 0, y: 0 } : pointer;
			const next = view.planPart?.(on ? kind : undefined, turned, x, y);
			if (next === text && status.textContent) return;
			text = next;
			plan = next === undefined ? undefined : JSON.parse(next);
			status.textContent = plan ? plan.no ?? (takes() ? 'This comes down' : 'Fits here') : takes() ? 'Point at something that was built' :
				kind === 0 ? 'Point at the ground' : 'Point at where it holds on to something';
			bar.toggleAttribute('data-fits', plan?.no === null);
		},
		/** The frame that asks for it, if somebody `clicked`. */
		take(clicked: boolean, explore: boolean): PitInput | undefined {
			if (!on || !clicked || !plan || plan.no !== null) return;
			return { ...plan.input, buttons: plan.input.buttons | (explore ? BUTTON.explore : 0) };
		}
	};
}
