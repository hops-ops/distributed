import './habitats.css';

const hours = [6, 12, 17.95, 22];

export function nextSolarHour(hour: number): number {
	return hours.find(h => h > hour + 0.01) ?? hours[0];
}

export function timeText(hour: number): string {
	const minute = Math.round(hour * 60) % 1440;
	return [Math.floor(minute / 60), minute % 60].map(n => String(n).padStart(2, '0')).join(':');
}

export function habitatShortcut(e: KeyboardEvent): boolean {
	return !e.repeat && !e.altKey && !e.metaKey && !e.ctrlKey && !(e.target instanceof HTMLInputElement || e.target instanceof HTMLSelectElement);
}

/** The shared play HUD. The compass leads to the controls available on each renderer. */
export function habitatHeading(signal: AbortSignal, fallback = false, hasClock = true) {
	const controls = fallback ? 'Debug overlay' : 'World controls';
	const key = fallback ? 'O' : 'B';
	const target = fallback ? 'habitat-debug' : 'habitat-controls';
	const header = document.createElement('section');
	header.className = 'habitat-heading';
	header.innerHTML = `<button class="habitat-compass" type="button" aria-label="${controls}" aria-controls="${target}" aria-expanded="false" aria-keyshortcuts="${key}" title="${controls} (${key})">
	<svg viewBox="0 0 64 64" fill="none" stroke="currentColor" aria-hidden="true">
		<path d="M32 1 59 32 32 63 5 32Z M32 10 51 32 32 54 13 32Z"/>
		<circle cx="32" cy="32" r="13"/><path fill="currentColor" d="M32 13 35 29 46 32 35 35 32 51 29 35 18 32 29 29Z"/>
	</svg></button><div><small></small><h1>Mob Pit</h1>
	<button class="habitat-weather" type="button" title="Cycle local weather (T)" aria-keyshortcuts="T"></button>
	<button class="habitat-time" type="button" title="Cycle time of day (Y)" aria-keyshortcuts="Y"></button></div>`;
	const compass = header.querySelector<HTMLButtonElement>('.habitat-compass')!;
	const button = header.querySelector<HTMLButtonElement>('.habitat-weather')!;
	const clock = header.querySelector<HTMLButtonElement>('.habitat-time')!;
	if (!hasClock) clock.remove();
	const coords = header.querySelector('small')!;
	const title = header.querySelector('h1')!;
	let roomX: number | undefined, roomY: number | undefined;
	const guide = document.createElement('div');
	guide.className = 'habitat-guide';
	guide.classList.add('with-charges');
	const movement = '<kbd>WASD</kbd> Move';
	const ranged = '<kbd>R</kbd> Laser <kbd>Z</kbd> Blast';
	const jumpKey = '<kbd>Q</kbd> <span class="jump-hint">Jump</span>';
	const tunnel = '<span class="dig-hint"><kbd>Shift+X</kbd> Tunnel</span>';
	const map = '<kbd>M</kbd> Map <kbd>H</kbd> Hide';
	if (fallback) {
		guide.innerHTML = `${movement} <kbd>Space</kbd> Strike ${ranged} ${tunnel} <kbd>E</kbd> Dash ${jumpKey} <kbd>V</kbd> View <kbd>O</kbd> Debug ${map}`;
	} else {
		guide.classList.add('shoulder-guide');
		guide.innerHTML = `<span>${movement} ${jumpKey} <kbd>E</kbd> Dodge <kbd>Space</kbd> Combo <kbd>Shift</kbd> Guard ${ranged}</span>
			<span>${tunnel} <kbd>F</kbd> Use <kbd>L</kbd> Find <kbd>V</kbd> View <kbd>B</kbd> World ${map}</span>`;
	}
	const jump = guide.querySelector('.jump-hint')!;
	document.body.append(header, guide);
	signal.addEventListener('abort', () => {
		header.remove();
		guide.remove();
	}, { once: true });
	return {
		compass,
		button,
		clock,
		flight(equipped: boolean) {
			const text = equipped ? 'Hold to fly' : 'Jump';
			if (jump.textContent !== text) jump.textContent = text;
		},
		room(name: string, x: number, y: number) {
			if (x !== roomX || y !== roomY) {
				roomX = x;
				roomY = y;
				coords.textContent = fallback ? `${x}, ${y} · WebGL 2` : `Mob Pit   /   ${x}, ${y}`;
			}
			if (title.textContent !== name) title.textContent = name;
		},
		weather(phase: string, live: boolean) {
			const text = `${phase} · ${live ? 'Live' : 'Local'}`;
			if (button.textContent !== text) button.textContent = text;
		},
		time(hour: number) {
			const text = timeText(hour);
			if (clock.textContent !== text) clock.textContent = text;
		}
	};
}
