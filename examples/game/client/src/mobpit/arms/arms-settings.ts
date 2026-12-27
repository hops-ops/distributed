// Every firearm option and its default (ARMS-REQ-013). One store, kept on this
// device under one storage key, read by everything that applies an option:
// the mouse, the thumbstick, the camera, the weapon in the hands and the
// reticle. No other module holds a default of its own. Plain data with no
// Babylon or DOM import at load, so node:test can load it: storage and the
// system's reduced-motion query are passed in, or found on first use.
// Stored values are untrusted: each is checked against its field and clamped
// on read, and anything unusable falls back to the default.

export const STORAGE_KEY = 'mobpit.arms.settings.v1';
/** The record's version. A record of any other version is ignored. */
export const VERSION = 1;

export type Hold = 'hold' | 'toggle';
/** Thumbstick response. `standard` is the curve the game drew before this store; `linear` follows the stick; `dynamic` is finer near the centre. */
export type Curve = 'linear' | 'standard' | 'dynamic';
/** Camera motion of ARMS-REQ-007: none, bounded and small, or all of it. */
export type ViewMotion = 'off' | 'reduced' | 'full';
export type ReticleShape = 'cross' | 'dot' | 'both';
export type ReticleColour = 'white' | 'yellow' | 'cyan' | 'violet' | 'orange';

/** Every option. Keys are the names consumers read; there are no others. */
export type ArmsOptions = {
	// Mouse (ARMS-REQ-005).
	/** Multiplies the view's turn per mouse count at the hip. 1 is the game's own rate. */
	sensitivity: number;
	/** Further multiplier on the mouse behind the sights, on top of the zoom's own scaling. */
	sightsMultiplier: number;
	invertY: boolean;
	/** Horizontal field of view at the hip, degrees. */
	fov: number;
	// Keyboard and controller alike (ARMS-REQ-005, ARMS-REQ-022).
	aim: Hold;
	crouch: Hold;
	sprint: Hold;
	// Thumbstick (ARMS-REQ-006).
	/** Inner dead zone as a fraction of full deflection. */
	deadZone: number;
	curve: Curve;
	/** Multiplies the stick's horizontal and vertical turn rates. */
	stickX: number;
	stickY: number;
	/** Further multiplier on the stick behind the sights. */
	stickSights: number;
	stickInvertY: boolean;
	/** Extra turn speed that ramps in at full deflection, as a fraction of the base rate (0 = none). */
	turnRamp: number;
	/** Slowdown, following and the room's draw onto a body, for a thumbstick only. */
	assist: boolean;
	/** Turn toward a visible body as the sights come up. */
	nudge: boolean;
	rumble: boolean;
	// View (ARMS-REQ-007, ARMS-REQ-019, ARMS-REQ-021).
	viewMotion: ViewMotion;
	reduceFlashes: boolean;
	depthOfField: boolean;
	/** A scope draws the magnified world in its optic; off, the flat overlay. */
	renderedOptic: boolean;
	// Reticle (ARMS-REQ-013).
	reticleShape: ReticleShape;
	/** Length of each arm of the cross, CSS pixels. */
	reticleSize: number;
	/** Width of each arm, and the side of the dot, CSS pixels. */
	reticleThickness: number;
	reticleColour: ReticleColour;
};
export type OptionKey = keyof ArmsOptions;

export type Group = 'mouse' | 'both' | 'stick' | 'view' | 'reticle';
type Base = { readonly label: string; readonly group: Group };
export type RangeField = Base & { readonly kind: 'range'; readonly min: number; readonly max: number; readonly step: number; readonly value: number; readonly unit: string };
export type SwitchField = Base & { readonly kind: 'switch'; readonly value: boolean };
export type ChoiceField<T extends string = string> = Base & { readonly kind: 'choice'; readonly choices: readonly T[]; readonly names: Readonly<Record<T, string>>; readonly value: T };
export type Field = RangeField | SwitchField | ChoiceField;
type FieldOf<V> = [V] extends [number] ? RangeField : [V] extends [boolean] ? SwitchField : ChoiceField<V & string>;

const HOLD = { choices: ['hold', 'toggle'], names: { hold: 'Hold', toggle: 'Toggle' } } as const;

/**
 * The fields in the order the panel shows them, with each one's range and its
 * default. Two defaults also follow the system (see `defaults`).
 */
export const FIELDS: { readonly [K in OptionKey]: FieldOf<ArmsOptions[K]> } = {
	sensitivity: { kind: 'range', group: 'mouse', label: 'Mouse sensitivity', min: 0.1, max: 5, step: 0.05, value: 1, unit: '×' },
	sightsMultiplier: { kind: 'range', group: 'mouse', label: 'Mouse behind sights', min: 0.2, max: 2, step: 0.05, value: 1, unit: '×' },
	invertY: { kind: 'switch', group: 'mouse', label: 'Invert mouse vertical', value: false },
	fov: { kind: 'range', group: 'both', label: 'Field of view', min: 70, max: 110, step: 1, value: 90, unit: '°' },
	aim: { kind: 'choice', group: 'both', label: 'Aim', ...HOLD, value: 'hold' },
	crouch: { kind: 'choice', group: 'both', label: 'Crouch', ...HOLD, value: 'toggle' },
	sprint: { kind: 'choice', group: 'both', label: 'Sprint', ...HOLD, value: 'hold' },
	deadZone: { kind: 'range', group: 'stick', label: 'Stick dead zone', min: 0, max: 0.4, step: 0.01, value: 0.16, unit: '' },
	curve: { kind: 'choice', group: 'stick', label: 'Stick response', choices: ['linear', 'standard', 'dynamic'], names: { linear: 'Linear', standard: 'Standard', dynamic: 'Dynamic' }, value: 'standard' },
	stickX: { kind: 'range', group: 'stick', label: 'Stick horizontal', min: 0.2, max: 3, step: 0.05, value: 1, unit: '×' },
	stickY: { kind: 'range', group: 'stick', label: 'Stick vertical', min: 0.2, max: 3, step: 0.05, value: 1, unit: '×' },
	stickSights: { kind: 'range', group: 'stick', label: 'Stick behind sights', min: 0.2, max: 2, step: 0.05, value: 1, unit: '×' },
	stickInvertY: { kind: 'switch', group: 'stick', label: 'Invert stick vertical', value: false },
	turnRamp: { kind: 'range', group: 'stick', label: 'Turn ramp', min: 0, max: 1, step: 0.05, value: 0.5, unit: '' },
	assist: { kind: 'switch', group: 'stick', label: 'Aim assist', value: true },
	nudge: { kind: 'switch', group: 'stick', label: 'Nudge toward a target on aim', value: false },
	rumble: { kind: 'switch', group: 'stick', label: 'Rumble', value: true },
	viewMotion: { kind: 'choice', group: 'view', label: 'View motion', choices: ['off', 'reduced', 'full'], names: { off: 'Off', reduced: 'Reduced', full: 'Full' }, value: 'full' },
	reduceFlashes: { kind: 'switch', group: 'view', label: 'Reduce impact flashes', value: false },
	depthOfField: { kind: 'switch', group: 'view', label: 'Soften the weapon behind sights', value: true },
	renderedOptic: { kind: 'switch', group: 'view', label: 'See through the scope', value: true },
	reticleShape: { kind: 'choice', group: 'reticle', label: 'Reticle', choices: ['cross', 'dot', 'both'], names: { cross: 'Cross', dot: 'Dot', both: 'Both' }, value: 'both' },
	reticleSize: { kind: 'range', group: 'reticle', label: 'Reticle size', min: 4, max: 20, step: 1, value: 9, unit: ' px' },
	reticleThickness: { kind: 'range', group: 'reticle', label: 'Reticle thickness', min: 1, max: 4, step: 1, value: 2, unit: ' px' },
	reticleColour: { kind: 'choice', group: 'reticle', label: 'Reticle colour', choices: ['white', 'yellow', 'cyan', 'violet', 'orange'], names: { white: 'White', yellow: 'Yellow', cyan: 'Cyan', violet: 'Violet', orange: 'Orange' }, value: 'white' }
};
export const KEYS = Object.keys(FIELDS) as OptionKey[];

/**
 * Reticle colours. Chosen to stay apart from one another under protanopia,
 * deuteranopia and tritanopia: `arms-settings.test.mjs` simulates each and
 * checks every pair. The reticle's dark outline keeps any of them visible on
 * a bright ground.
 */
export const RETICLE_COLOURS: Readonly<Record<ReticleColour, string>> = {
	white: '#f6f2e6',
	yellow: '#ffd400',
	cyan: '#00d0ff',
	violet: '#a020ff',
	orange: '#ff6a00'
};

/** Every default. View motion starts reduced, and depth of field off, when the system asks for reduced motion. */
export function defaults(reducedMotion = false): ArmsOptions {
	const out = {} as Record<OptionKey, unknown>;
	for (const key of KEYS) out[key] = FIELDS[key].value;
	if (reducedMotion) {
		out.viewMotion = 'reduced';
		out.depthOfField = false;
		out.reduceFlashes = true;
	}
	return out as ArmsOptions;
}

/** `raw` as a value of `key`, clamped into its range and onto its step, or undefined when it cannot be one. */
export function clampOption<K extends OptionKey>(key: K, raw: unknown): ArmsOptions[K] | undefined {
	const field: Field = FIELDS[key];
	if (field.kind === 'range') {
		if (typeof raw !== 'number' || !Number.isFinite(raw)) return;
		const stepped = field.min + Math.round((raw - field.min) / field.step) * field.step;
		return +Math.max(field.min, Math.min(field.max, stepped)).toFixed(6) as ArmsOptions[K];
	}
	if (field.kind === 'switch') return typeof raw === 'boolean' ? (raw as ArmsOptions[K]) : undefined;
	return typeof raw === 'string' && field.choices.includes(raw) ? (raw as ArmsOptions[K]) : undefined;
}

/** What the store needs of `localStorage`. */
export type KeyValue = { getItem(key: string): string | null; setItem(key: string, value: string): void; removeItem(key: string): void };
export type Listener = (values: Readonly<ArmsOptions>, changed: readonly OptionKey[]) => void;

/**
 * The options in force. Only options the player has chosen are stored, so an
 * option never chosen keeps following its default (and the system's reduced
 * motion). `values` is replaced, never mutated, on every change.
 */
export class ArmsSettings {
	#values: Readonly<ArmsOptions>;
	#chosen: Partial<ArmsOptions> = {};
	#reduced: boolean;
	readonly #storage: KeyValue | undefined;
	readonly #reducedMotion: () => boolean;
	readonly #listeners = new Set<Listener>();

	constructor({ storage, reducedMotion = () => false }: { storage?: KeyValue; reducedMotion?: () => boolean } = {}) {
		this.#storage = storage;
		this.#reducedMotion = reducedMotion;
		this.#reduced = safe(reducedMotion, false);
		this.#chosen = this.#read();
		this.#values = this.#merge();
	}

	get values(): Readonly<ArmsOptions> {
		return this.#values;
	}
	get<K extends OptionKey>(key: K): ArmsOptions[K] {
		return this.#values[key];
	}
	/** True when the player chose this option, rather than it following the default. */
	chosen(key: OptionKey) {
		return key in this.#chosen;
	}

	/** Choose a value. It is clamped, stored and announced at once. Returns the value in force. */
	set<K extends OptionKey>(key: K, raw: ArmsOptions[K]): ArmsOptions[K] {
		const value = clampOption(key, raw);
		if (value === undefined) return this.#values[key];
		const was = this.#values[key];
		this.#chosen = { ...this.#chosen, [key]: value };
		this.#write();
		if (was !== value) this.#apply([key]);
		return value;
	}

	/** Forget every choice: every option returns to its default and the record is removed. */
	reset() {
		this.#chosen = {};
		try {
			this.#storage?.removeItem(STORAGE_KEY);
		} catch {
			/* Storage refused; the defaults still hold for this page. */
		}
		this.#apply();
	}

	/** Read the record again (another tab changed it) and follow the system's reduced motion again. */
	reload() {
		this.#reduced = safe(this.#reducedMotion, this.#reduced);
		this.#chosen = this.#read();
		this.#apply();
	}

	/** Called with the new values and the keys that changed, after every change. Returns the unsubscribe. */
	subscribe(listener: Listener): () => void {
		this.#listeners.add(listener);
		return () => this.#listeners.delete(listener);
	}

	#merge(): Readonly<ArmsOptions> {
		return Object.freeze({ ...defaults(this.#reduced), ...this.#chosen });
	}

	/** Recompute and announce, if anything (or only the given keys) changed. */
	#apply(keys: readonly OptionKey[] = KEYS) {
		const was = this.#values;
		this.#values = this.#merge();
		const changed = keys.filter((k) => was[k] !== this.#values[k]);
		if (!changed.length) return;
		for (const listener of [...this.#listeners]) {
			try {
				listener(this.#values, changed);
			} catch (error) {
				console.error(error);
			}
		}
	}

	#read(): Partial<ArmsOptions> {
		let raw: string | null | undefined;
		try {
			raw = this.#storage?.getItem(STORAGE_KEY);
		} catch {
			return {};
		}
		if (!raw) return {};
		let record: unknown;
		try {
			record = JSON.parse(raw);
		} catch {
			return {};
		}
		if (!record || typeof record !== 'object' || (record as { v?: unknown }).v !== VERSION) return {};
		const values = (record as { values?: unknown }).values;
		if (!values || typeof values !== 'object' || Array.isArray(values)) return {};
		const out: Partial<Record<OptionKey, unknown>> = {};
		for (const key of KEYS) {
			if (!Object.hasOwn(values, key)) continue;
			const value = clampOption(key, (values as Record<string, unknown>)[key]);
			if (value !== undefined) out[key] = value;
		}
		return out as Partial<ArmsOptions>;
	}

	#write() {
		try {
			this.#storage?.setItem(STORAGE_KEY, JSON.stringify({ v: VERSION, values: this.#chosen }));
		} catch {
			/* Private browsing or a full quota: the choice still holds for this page. */
		}
	}
}

function safe<T>(read: () => T, fallback: T): T {
	try {
		return read();
	} catch {
		return fallback;
	}
}

let shared: ArmsSettings | undefined;

/** The page's one store, on `localStorage`, following the system's reduced motion and other tabs. */
export function armsSettings(): ArmsSettings {
	if (shared) return shared;
	const g = globalThis as typeof globalThis & { localStorage?: KeyValue; matchMedia?: (q: string) => MediaQueryList; addEventListener?: Window['addEventListener'] };
	let storage: KeyValue | undefined;
	try {
		storage = g.localStorage;
	} catch {
		/* Storage is blocked: options last for this page only. */
	}
	const query = safe(() => g.matchMedia?.('(prefers-reduced-motion: reduce)'), undefined);
	const store = (shared = new ArmsSettings({ storage, reducedMotion: () => !!query?.matches }));
	query?.addEventListener?.('change', () => store.reload());
	g.addEventListener?.('storage', (e: StorageEvent) => {
		if (e.key === STORAGE_KEY || e.key === null) store.reload();
	});
	return store;
}
