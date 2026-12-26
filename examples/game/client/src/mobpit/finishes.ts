/** Caldera packs are native bake outputs. The manifest and selected texture
 * set are independent of the renderer bundle, and of the simulated room. */
const ROOT = '/mobpit-renderer/materials/';
type Entry = { id: string; kind: string; label: string; file: string; byte_length: number };
type Catalog = { revision: number; size: number; materials: Entry[] };
type Target = { setFinish(tag: string, side: number, packed: Uint8Array): void };

async function catalog(signal: AbortSignal) {
	const response = await fetch(ROOT + 'manifest.json', { signal });
	if (!response.ok) throw new Error('Material catalog unavailable');
	const data: Catalog = await response.json();
	const side = data.size;
	if (data.revision !== 1 || !Number.isInteger(side) || side < 16 || side > 2048 || !Array.isArray(data.materials) ||
		data.materials.some(entry => !/^[a-z0-9_-]+$/.test(entry.id) || entry.file !== entry.id + '.rgba' || entry.byte_length !== 12 * side ** 2)) {
		throw new Error('Incompatible material pack');
	}
	return data;
}

export function finishes(select: HTMLSelectElement, status: HTMLElement, initial: string | null, signal: AbortSignal, restore: (id: string) => void) {
	let view: Target | undefined;
	let library: Catalog | undefined;
	let revision = 0;
	let request: AbortController | undefined;
	let applied = 'auto';
	let wanted = initial ?? 'auto';
	let suspended = false;
	const detach = () => {
		revision++;
		request?.abort();
		view = undefined;
		applied = 'auto';
	};
	signal.addEventListener('abort', detach, { once: true });
	async function choose(id: string) {
		wanted = id;
		const version = ++revision;
		request?.abort();
		const target = view;
		if (!target || !library || suspended) return;
		const entry = library.materials.find(m => m.id === id);
		const next = entry?.id ?? 'auto';
		select.value = next;
		if (wanted !== next) {
			wanted = next;
			restore(next);
		}
		status.textContent = '';
		if (applied === next) return;
		try {
			if (entry) {
				status.textContent = 'Applying ' + entry.label + '…';
				request = new AbortController();
				const response = await fetch(ROOT + entry.file, { signal: request.signal });
				if (!response.ok) throw new Error('Missing texture');
				const bytes = new Uint8Array(await response.arrayBuffer());
				if (bytes.length !== entry.byte_length) throw new Error('Incomplete texture');
				if (revision !== version) return;
				target.setFinish(next, library.size, bytes);
			} else {
				target.setFinish('auto', 0, new Uint8Array());
			}
			applied = next;
			select.dataset.applied = applied;
			status.textContent = '';
		} catch {
			if (revision === version) {
				// A device remount reads wanted again. Roll back every source of
				// selection state together, including the shareable URL.
				wanted = applied;
				select.value = applied;
				restore(applied);
				status.textContent = 'Finish unavailable. Kept the previous material.';
			}
		}
	}
	select.addEventListener('input', () => void choose(select.value), { signal });
	select.disabled = true;
	void catalog(signal).then(data => {
		library = data;
		const groups = new Map<string, HTMLOptGroupElement>();
		for (const entry of data.materials) {
			let group = groups.get(entry.kind);
			if (!group) {
				group = document.createElement('optgroup');
				group.label = entry.kind;
				select.append(group);
				groups.set(entry.kind, group);
			}
			group.append(new Option(entry.label, entry.id));
		}
		select.disabled = false;
		void choose(wanted);
	}).catch(() => {
		if (!signal.aborted && !suspended) status.textContent = 'Using local stone. Material library unavailable.';
	});
	return {
		attach(renderer: Target) {
			detach();
			view = renderer;
			select.dataset.applied = suspended ? 'concept' : 'auto';
			void choose(wanted);
		},
		detach,
		// A reference retains the selected catalog recipe, while its own
		// material occupies the renderer. Cancel any outstanding catalog
		// fetch before the reference takes ownership.
		suspend() {
			suspended = true;
			revision++;
			request?.abort();
			select.dataset.applied = 'concept';
			status.textContent = 'Reference active on generated buildings. Selecting masonry restores regional buildings.';
		},
		resume(reapply = true) {
			if (!suspended) return;
			suspended = false;
			applied = 'auto';
			select.dataset.applied = 'auto';
			status.textContent = '';
			if (reapply) void choose(wanted);
		},
		reset() { void choose('auto'); }
	};
}
