import type { inspection } from './inspection.ts';

// Use the workbench's existing controls and events so that a pad edit
// previews, validates and persists exactly like a mouse or keyboard edit.
export type PanelFrame = {
	dt: number;
	pressed(i: number): boolean;
	down(i: number): boolean;
	x: number;
	y: number;
	lx: number;
	ly: number;
};

type Control = HTMLButtonElement | HTMLInputElement | HTMLSelectElement;
const wrap = <T>(list: T[], i: number) => list[(i + list.length) % list.length];
const preferred = (row: Control[]) => row.find((c) => c.getAttribute('aria-pressed') === 'true') ?? row[0];

function rows(page: HTMLElement): Control[][] {
	const groups = new Map<Element, Control[]>();
	for (const c of page.querySelectorAll<Control>('button:enabled, input:enabled, select:enabled')) {
		const group = c.closest('.fp-rack, .fp-finishes, .fp-mount') ?? c;
		const list = groups.get(group);
		if (list) list.push(c);
		else groups.set(group, [c]);
	}
	return Array.from(groups.values());
}

export function panelPad(panel: HTMLDialogElement, page: HTMLElement, viewer: ReturnType<typeof inspection>) {
	let repeat = 0;
	const focus = (c?: Control) => {
		if (!c) return;
		panel.dataset.pad = '';
		c.focus({ preventScroll: true });
		c.scrollIntoView({ block: 'nearest', inline: 'nearest' });
	};
	panel.addEventListener('pointerdown', () => {
		delete panel.dataset.pad;
	});
	panel.addEventListener('close', () => {
		delete panel.dataset.pad;
	});
	return ({ dt, pressed, down, x, y, lx, ly }: PanelFrame) => {
		if (panel.dataset.tab === 'bench') {
			if (pressed(11)) viewer.reset();
			if (Math.hypot(x, y) > 0.18) viewer.rotate(-x * 135 * dt, y * 110 * dt);
			if (Math.hypot(lx, ly) > 0.18) viewer.pan(lx * 440 * dt, ly * 440 * dt);
			if (down(6) !== down(7)) viewer.zoom(Math.exp((down(7) ? 1.5 : -1.5) * dt));
		}
		if (pressed(1)) {
			panel.querySelector<HTMLButtonElement>('[data-act="close"]')!.click();
			return;
		}
		if (pressed(5) || pressed(4)) {
			const tabs = Array.from(panel.querySelectorAll<HTMLButtonElement>('nav [aria-pressed]'));
			const i = tabs.findIndex((t) => t.getAttribute('aria-pressed') === 'true');
			wrap(tabs, i + (pressed(5) ? 1 : -1)).click();
			focus(preferred(rows(page)[0]));
			return;
		}
		if (pressed(2)) {
			page.querySelector<HTMLButtonElement>('[data-act="audition"]')?.click();
			return;
		}

		const dx = Number(down(15)) - Number(down(14)),
			dy = Number(down(13)) - Number(down(12));
		// Use the same bounded frame delta as the sticks. A pause while a
		// model uploads must not turn a single press into another edit.
		repeat -= dt;
		const edge = [12, 13, 14, 15].some(pressed);
		const first = pressed(8) || pressed(9);
		if (!first && !pressed(0) && !(edge || ((dx || dy) && repeat <= 0))) return;
		repeat = edge ? 0.39 : 0.1;
		const list = rows(page);
		if (!list.length) return;
		const active = document.activeElement as Control;
		const i = list.findIndex((r) => r.includes(active));
		if (first || i < 0) {
			focus(preferred(list[0]));
			return;
		}
		const row = list[i];
		if (dy) {
			focus(preferred(wrap(list, i + dy)));
			return;
		}
		if (dx && row.length > 1) {
			focus(wrap(row, row.indexOf(active) + dx));
			return;
		}
		const select = active instanceof HTMLSelectElement;
		if (select) {
			active.selectedIndex = (active.selectedIndex + (dx || 1) + active.length) % active.length;
		} else if (active instanceof HTMLInputElement && ['number', 'range'].includes(active.type)) {
			if (!dx) return;
			if (dx > 0) active.stepUp();
			else active.stepDown();
		} else if (pressed(0) || (dx && active instanceof HTMLInputElement)) active.click();
		else return;
		if (select || (active instanceof HTMLInputElement && active.type !== 'checkbox')) {
			active.dispatchEvent(new Event('input', { bubbles: true }));
			active.dispatchEvent(new Event('change', { bubbles: true }));
		}
		if (!panel.open) return;
		// A gun, fitting, seed or kit change rebuilds the rows.
		if (!active.isConnected) {
			const replacement = rows(page)[i];
			if (replacement) focus(preferred(replacement));
		}
	};
}
