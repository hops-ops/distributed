import { trips } from './trips.ts';

const element = <T extends HTMLElement = HTMLElement>(id: string) => document.getElementById(id) as T;
const number = (i: number) => String(i + 1).padStart(2, '0');
const routes = element<HTMLSelectElement>('routes');

function createIndex() {
	let group: HTMLOptGroupElement | undefined;
	let shelf: HTMLDivElement;
	return trips.map((stop, i) => {
		if (!group || group.label !== stop.section) {
			const title = document.createElement('div');
			title.className = 'section';
			title.textContent = stop.section;
			shelf = document.createElement('div');
			shelf.className = 'shelf';
			element('chapters').append(title, shelf);
			group = document.createElement('optgroup');
			group.label = stop.section;
			routes.append(group);
		}
		const link = document.createElement('a');
		link.href = '#' + stop.key;
		const index = document.createElement('span');
		index.textContent = number(i);
		link.append(index, stop.title);
		shelf.append(link);
		group.append(new Option(stop.title, stop.key));
		return link;
	});
}

function directions(text: string) {
	return text.split(/\[([A-Z]|Space)\]/).map((str, i) => {
		if (i % 2 === 0) return str;
		const key = document.createElement('kbd');
		key.textContent = str;
		return key;
	});
}

function neighbour(i: number, direction: 1 | -1) {
	const stop = trips[(i + trips.length + direction) % trips.length];
	const link = element<HTMLAnchorElement>(direction === 1 ? 'next' : 'previous');
	link.href = '#' + stop.key;
	const arrow = document.createElement('b');
	arrow.textContent = direction === 1 ? '→' : '←';
	if (direction === 1) link.replaceChildren(stop.title, arrow);
	else link.replaceChildren(arrow, stop.title);
}

const chapters = createIndex();

function show() {
	const i = Math.max(0, trips.findIndex(stop => '#' + stop.key === location.hash));
	const stop = trips[i];
	document.title = stop.title + ' · Field guide · Mob Pit';
	chapters.forEach((link, j) => {
		if (j === i) link.setAttribute('aria-current', 'page');
		else link.removeAttribute('aria-current');
	});
	routes.value = stop.key;
	element('place').textContent = stop.title;
	const zone = new URL(stop.href, location.href).searchParams.get('zone');
	const address = zone ? zone.split('.').slice(1).join(', ').replaceAll('-', '−') : 'Live map';
	element('address').textContent = 'Mob Pit   /   ' + address;
	element<HTMLImageElement>('art').src = new URL(`./${stop.photo}.webp`, import.meta.url).href;
	const play = element<HTMLAnchorElement>('play');
	const arrow = document.createElement('span');
	arrow.textContent = '↗';
	play.href = stop.href;
	play.replaceChildren(stop.action, arrow);
	element('steps').replaceChildren(...directions(stop.guide));
	element('observe').replaceChildren(...directions(stop.tips));
	const flight = stop.key === 'airfield';
	element('flight-controls').hidden = !flight;
	element('world-controls').hidden = flight;
	const more = element('more');
	more.replaceChildren();
	if (stop.extra) {
		const other = document.createElement('a');
		other.href = stop.extra[1];
		other.textContent = stop.extra[0] + ' ↗';
		more.append(other);
	}
	neighbour(i, -1);
	neighbour(i, 1);
	element('count').textContent = number(i) + '   /   ' + trips.length;
}

routes.addEventListener('change', () => { location.hash = routes.value; });
window.addEventListener('hashchange', () => {
	show();
	if (matchMedia('(max-width: 830px)').matches) window.scrollTo(0, 0);
});
show();
