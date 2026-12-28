import './arrival-page.css';

/** Covers the canvas while the first shaders are translated and what stands in
 * the place comes in. Behind the words is an in-engine still. */
export function arrivalPage(signal: AbortSignal, still: 'castle' | 'kestrel', area: string, name: string, doing: string) {
	// The figures are what takes longest to come.
	const figures = Object.assign(document.createElement('link'), {
		rel: 'preload', as: 'fetch', crossOrigin: 'anonymous', href: '/mobpit-renderer/vesper/vesper-v2.zst'
	});
	document.head.append(figures);
	const page = document.createElement('section');
	page.className = `pit-arrival ${still}`;
	const [small, title, label] = ['small', 'h1', 'span'].map((tag) => document.createElement(tag)) as [HTMLElement, HTMLElement, HTMLElement];
	small.textContent = area;
	title.textContent = name;
	label.textContent = doing;
	label.setAttribute('role', 'status');
	const words = document.createElement('div');
	words.append(small, title, label);
	page.append(words);
	document.body.append(page);
	const remove = () => { page.remove(); figures.remove(); };
	signal.addEventListener('abort', remove, { once: true });
	return {
		joining(place: string) { label.textContent = place; },
		show() {
			if (!page.isConnected || page.classList.contains('arrived')) return;
			page.classList.add('arrived');
			window.setTimeout(remove, 550);
		}
	};
}
