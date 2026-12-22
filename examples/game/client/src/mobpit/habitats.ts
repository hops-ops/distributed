import './habitats.css';

// The order of the first four phases is the borough protocol. Snow is local.
const phases = ['storm', 'rain', 'clearing', 'clear', 'snow'];
const modes = ['live', 'clear', 'rain', 'storm', 'snow', 'clearing'];

export function habitatHud(params: URLSearchParams) {
	const header = document.createElement('section');
	header.className = 'habitat-heading';
	header.innerHTML = `<svg viewBox="0 0 64 64" fill="none" stroke="currentColor" aria-hidden="true">
		<path d="M32 1 59 32 32 63 5 32Z M32 10 51 32 32 54 13 32Z"/>
		<circle cx="32" cy="32" r="13"/><path fill="currentColor" d="M32 13 35 29 46 32 35 35 32 51 29 35 18 32 29 29Z"/>
	</svg><div><small></small><h1>Mob Pit</h1>
	<button type="button" title="Cycle local weather (T)" aria-keyshortcuts="T"></button></div>`;
	const button = header.querySelector('button')!;
	const coords = header.querySelector('small')!;
	const title = header.querySelector('h1')!;
	const guide = document.createElement('div');
	guide.className = 'habitat-guide';
	guide.innerHTML = '<kbd>WASD</kbd> Move <kbd>Space</kbd> Strike <kbd>R</kbd> Laser <kbd>E</kbd> Dash <kbd>Q</kbd> Jump <kbd>V</kbd> View <kbd>O</kbd> Details';
	document.body.append(header, guide);
	let mode = Math.max(0, modes.indexOf(params.get('weather') ?? 'live'));
	function cycle() {
		mode = (mode + 1) % modes.length;
		button.blur();
	}
	button.onclick = cycle;
	window.addEventListener('keydown', (e) => {
		if (!e.repeat && !e.altKey && !e.metaKey && !e.ctrlKey && e.key.toLowerCase() === 't' && !(e.target instanceof HTMLInputElement)) cycle();
	});
	return {
		debug(on: boolean) {
			document.body.classList.toggle('habitat-play', !on);
		},
		room(name: string, x: number, y: number) {
			coords.textContent = `Mob Pit   /   ${x}, ${y}`;
			title.textContent = name;
		},
		weather(live: number) {
			const phase = mode === 0 ? live : phases.indexOf(modes[mode]!);
			const text = `${phases[phase]} · ${mode === 0 ? 'Live' : 'Local'}`;
			if (button.textContent !== text) button.textContent = text;
			return phase;
		}
	};
}
