import './arrival-page.css';

/** Covers the canvas while the first shaders are translated and what stands in
 * the place comes in. Behind the words is an in-engine still. */
export function arrivalPage(signal: AbortSignal, still: 'castle' | 'kestrel' | 'practice', area: string, name: string, doing: string, stage?: (message: string) => void) {
	const page = document.createElement('section');
	page.className = `pit-arrival ${still}`;
	const [small, title, label] = ['small', 'h1', 'span'].map((tag) => document.createElement(tag)) as [HTMLElement, HTMLElement, HTMLElement];
	small.textContent = area;
	title.textContent = name;
	label.textContent = 'Loading your character…';
	label.setAttribute('role', 'status');
	const words = document.createElement('div');
	const bar = document.createElement('progress');
	bar.setAttribute('aria-label', 'Character download');
	const retry = document.createElement('button');
	retry.type = 'button';
	retry.textContent = 'Retry';
	retry.hidden = true;
	words.append(small, title, label, bar, retry);
	page.append(words);
	document.body.append(page);
	const remove = () => page.remove();
	signal.addEventListener('abort', remove, { once: true });
	function progress(fraction?: number) {
		if (fraction === undefined) {
			label.textContent = 'Loading your character…';
			bar.removeAttribute('value');
		} else {
			bar.value = fraction;
			if (fraction >= 1) label.textContent = 'Preparing your character…';
		}
	}

	// The field can target players as soon as they join. The practice
	// rooms are safe until enlistment. Retry on the same renderer.
	async function install(attempt: () => Promise<boolean>) {
		while (!signal.aborted) {
			try {
				const installed = await attempt();
				bar.hidden = true;
				label.textContent = doing;
				return installed;
			} catch (error) {
				if (signal.aborted) break;
				console.warn('Mob Pit could not load Vesper characters.', error);
				if (document.pointerLockElement) document.exitPointerLock();
				page.classList.remove('arrived');
				document.body.append(page);
				label.textContent = 'Your character couldn’t load.';
				bar.hidden = true;
				stage?.('');
				retry.hidden = false;
				retry.focus();
				await new Promise<void>(resolve => {
					const resume = () => {
						signal.removeEventListener('abort', resume);
						resolve();
					};
					signal.addEventListener('abort', resume, { once: true });
					retry.addEventListener('click', resume, { once: true, signal });
				});
				retry.hidden = true;
				bar.hidden = false;
				progress();
			}
		}
		return false;
	}

	return {
		install, progress,
		characters() {
			progress();
			bar.hidden = false;
			page.classList.remove('arrived');
			if (!page.isConnected) document.body.append(page);
		},
		joining(place: string) {
			label.textContent = place;
			bar.hidden = true;
		},
		show() {
			if (!page.isConnected || page.classList.contains('arrived')) return;
			stage?.('');
			page.classList.add('arrived');
			window.setTimeout(() => {
				if (page.classList.contains('arrived')) remove();
			}, 550);
		}
	};
}
