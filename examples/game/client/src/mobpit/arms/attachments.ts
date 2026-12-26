// Attachments (ARMS-REQ-018): the parts a firearm may carry for a match, what
// each gives and what it costs. The numbers are the rows of the weapon table
// headed 100 and up (ballistics.json), read here and by the room
// (server/sim/src/mobpit/arms/loadouts.rs `Attachment`, `fitted`, `Ballistics::with`), so a
// part means the same on both sides; client/tests/attachment-cases.json holds
// answers both must give alike. No Babylon or DOM import: node tests load it.
//
// A row: `100 + place × 10 + code`, the firearms that take it (a bit per room
// slot), then per cent of the weapon's own (100 unchanged) unless said:
// magnification (×100, 0 the weapon's own), sights-up time, the view round the
// lens (×100, 0 the weapon's own), muzzle speed, penetration, the distances
// damage falls off over, the report's level, how far it carries, the flash,
// recoil, spread from the hip, draw and put-away time, rounds added to the
// magazine (per cent of its own, rounded half up), reload time, and pace with
// the sights up.
//
// Which side applies what: the room applies muzzle speed, penetration, the
// falloff, draw and put-away, the magazine and the reload from its own record
// of the loadout it accepted; the rest (magnification, the view round the
// lens, sights-up time and pace, recoil, spread, report and flash) are how the
// weapon looks, sounds and handles on the client before the room's verdict.
// Recoil and spread are the client's today for every weapon (the client
// authors each round's direction), so a grip's steadier hands are not enforced.

import ROWS from './ballistics.json' with { type: 'json' };
import { LOADOUTS, damageAt, isGun, type Gun, type GunId, type LoadoutId } from './loadouts.ts';
import type { Optic } from './optic.ts';

export type Place = 'optic' | 'muzzle' | 'grip' | 'magazine';
/** Places in the order of the parts byte: two bits each, optic lowest. */
export const PLACES: readonly Place[] = ['optic', 'muzzle', 'grip', 'magazine'];
/** The most parts one firearm carries. */
export const MOST_PARTS = 3;
/** How many of the table's rows are firearms; the rest are attachments. */
const FIREARMS = 5;

export type PartKey = 'prism' | 'scope' | 'suppressor' | 'compensator' | 'grip' | 'magazine';
/** What a part is called and how the chooser names it. The figures are always the table's. */
const NAMES: Record<number, [PartKey, string]> = {
	101: ['prism', 'Prism sight'],
	102: ['scope', 'Long scope'],
	111: ['suppressor', 'Suppressor'],
	112: ['compensator', 'Compensator'],
	121: ['grip', 'Fore grip'],
	131: ['magazine', 'Extended magazine']
};

/** Shares (1 unchanged) a part applies, by what they change. */
export type Effects = {
	zoom: number; ads: number; surround: number; speed: number; penetration: number; falloff: number;
	level: number; carry: number; flash: number; recoil: number; spread: number; draw: number; magazine: number; reload: number; adsMove: number;
};
const EFFECTS: readonly (keyof Effects)[] = ['zoom', 'ads', 'surround', 'speed', 'penetration', 'falloff', 'level', 'carry', 'flash', 'recoil', 'spread', 'draw', 'magazine', 'reload', 'adsMove'];

export type Attachment = { id: number; key: PartKey; name: string; place: Place; code: number; weapons: number; row: readonly number[]; effects: Effects };

export const ATTACHMENTS: readonly Attachment[] = (ROWS as number[][]).slice(FIREARMS).map((row) => {
	const [id, weapons, ...rest] = row;
	const effects = Object.fromEntries(EFFECTS.map((k, i) => [k, rest[i] / 100])) as Effects;
	const [key, name] = NAMES[id] ?? ['grip', 'Part ' + id];
	return { id, key, name, place: PLACES[Math.floor((id - 100) / 10)], code: id % 10, weapons, row, effects };
});

/**
 * Where an optic part's eyepiece sits on each firearm's model, in weapon space (optic.ts): the lens the
 * rendered optic draws into is the part's own (attachment-models.ts builds it there). The long scope keeps the
 * rifle's eyepiece and lengthens the tube ahead of it; the prism stands on the carbine's rail where its red dot was.
 */
export const EYEPIECES: Partial<Record<PartKey, Partial<Record<GunId, Pick<Optic, 'lens' | 'radius'> & { eye?: number }>>>> = {
	// `eye`: metres from the sight the eye sits behind it with the sights up (viewmodel.ts `ads.eye`): a prism's eye relief.
	prism: { assault: { lens: [0, 0.104, -0.004], radius: 0.0125, eye: 0.16 } },
	scope: { rifle: { lens: [0, 0.093, -0.108], radius: 0.0216 } }
};

const SLOT_BIT = (id: GunId) => 1 << LOADOUTS[id].slot;

export function attachment(place: Place, code: number): Attachment | undefined {
	return ATTACHMENTS.find((a) => a.place === place && a.code === code);
}
export const fits = (a: Attachment, id: GunId) => (a.weapons & SLOT_BIT(id)) !== 0;
/** Every part `id` can take in `place`. */
export const partsFor = (id: GunId, place: Place) => ATTACHMENTS.filter((a) => a.place === place && fits(a, id));
/** Whether a firearm takes any part at all: the Prism Lance takes none. */
export const takesParts = (id: GunId) => ATTACHMENTS.some((a) => fits(a, id));

export const codeAt = (parts: number, place: Place) => (parts >> (2 * PLACES.indexOf(place))) & 3;
export const withCode = (parts: number, place: Place, code: number) => {
	const shift = 2 * PLACES.indexOf(place);
	return ((parts & ~(3 << shift)) | ((code & 3) << shift)) & 0xff;
};

/** The parts a byte names on `id`, by place; undefined when one is not in the table, `id` cannot take it, or there are more than three. */
export function fitted(id: GunId, parts: number): Partial<Record<Place, Attachment>> | undefined {
	if (!Number.isInteger(parts) || parts < 0 || parts > 255) return;
	const out: Partial<Record<Place, Attachment>> = {};
	let n = 0;
	for (const place of PLACES) {
		const c = codeAt(parts, place);
		if (!c) continue;
		const a = attachment(place, c);
		if (!a || !fits(a, id)) return;
		out[place] = a;
		n++;
	}
	return n <= MOST_PARTS ? out : undefined;
}

/** Whole milliseconds scaled by a share, rounded half up as the room rounds them. */
const ms = (seconds: number, share: number) => Math.floor((Math.round(seconds * 1000) * Math.round(share * 100) + 50) / 100) / 1000;

const cache = new Map<string, Gun>();
/**
 * The firearm `id` with `parts` fitted: the room's numbers changed as the room changes them (whole milliseconds,
 * rounds rounded half up, each part in place order), and the client's own. The weapon itself when nothing is
 * fitted or the byte is not a fit the table allows.
 */
export function fit(id: GunId, parts: number): Gun {
	const base: Gun = LOADOUTS[id];
	const on = parts ? fitted(id, parts) : undefined;
	if (!on || !Object.keys(on).length) return base;
	const key = id + ':' + parts;
	const known = cache.get(key);
	if (known) return known;
	let g: Gun = { ...base, parts, spread: { ...base.spread }, kick: { ...base.kick }, report: { level: 1, carry: 1, flash: 1 } };
	for (const place of PLACES) {
		const a = on[place];
		if (!a) continue;
		const e = a.effects, report = g.report!;
		const eye = EYEPIECES[a.key]?.[id];
		if (e.zoom > 0) {
			g.zoom = e.zoom;
			g.scope = true;
			if (eye) g.optic = { lens: eye.lens, radius: eye.radius, surround: e.surround > 0 ? e.surround : g.optic?.surround ?? 1.3 };
			if (eye?.eye) g.adsEye = eye.eye;
		}
		g = {
			...g,
			adsTime: g.adsTime * e.ads,
			adsMove: g.adsMove * e.adsMove,
			speed: g.speed * e.speed,
			penetration: g.penetration * e.penetration,
			falloff: [g.falloff[0] * e.falloff, g.falloff[1] * e.falloff],
			draw: ms(g.draw, e.draw),
			putAway: ms(g.putAway, e.draw),
			magazine: g.magazine + Math.floor((g.magazine * Math.round(e.magazine * 100) + 50) / 100),
			reload: g.reload * e.reload,
			reloadEmpty: g.reloadEmpty * e.reload,
			singly: g.singly && { start: g.singly.start * e.reload, shell: g.singly.shell * e.reload, finish: g.singly.finish * e.reload },
			kick: { ...g.kick, pattern: g.kick.pattern.map(([up, side]) => [up * e.recoil, side * e.recoil] as const) },
			spread: { ...g.spread, hip: g.spread.hip * e.spread },
			report: { level: report.level * e.level, carry: report.carry * e.carry, flash: report.flash * e.flash }
		};
	}
	cache.set(key, g);
	return g;
}

/** A firearm by id with its parts when it carries any: `parts` by id, from a loadout. */
export function gunWith(id: LoadoutId, parts: Partial<Record<GunId, number>> | undefined): Gun | undefined {
	return isGun(id) ? fit(id, parts?.[id] ?? 0) : undefined;
}

/** Every attachment gives something and costs something: which of its changes are better and which worse for the bearer. */
export function tradeOf(a: Attachment, id: GunId): { gives: (keyof Effects)[]; costs: (keyof Effects)[] } {
	const g = LOADOUTS[id] as Gun, e = a.effects, gives: (keyof Effects)[] = [], costs: (keyof Effects)[] = [];
	// Higher is better for these; lower is better for the rest. A report that carries less, a flash hidden: quieter is better.
	const higher = new Set<keyof Effects>(['speed', 'penetration', 'falloff', 'adsMove']);
	for (const k of EFFECTS) {
		const v = e[k];
		if (k === 'zoom' || k === 'surround') continue;
		// Rounds added to the magazine are counted from none; every other share from the weapon's own.
		if (v === (k === 'magazine' ? 0 : 1)) continue;
		(k === 'magazine' || higher.has(k) === v > 1 ? gives : costs).push(k);
	}
	// Magnification against the weapon's own sights; the view round the lens: more is a narrower view, a cost.
	if (e.zoom > 0) (e.zoom > g.zoom ? gives : costs).push('zoom');
	if (e.surround > 0) (e.surround > (g.optic?.surround ?? g.zoom) ? costs : gives).push('surround');
	return { gives, costs };
}

const pct = (v: number) => (v > 1 ? '+' : '−') + Math.round(Math.abs(v - 1) * 100) + '%';
const db = (v: number) => (v > 1 ? '+' : '−') + Math.abs(20 * Math.log10(v)).toFixed(1) + ' dB';
const r1 = (v: number) => Math.round(v * 10) / 10;

/**
 * What `a` does on `id`, in plain figures from the table: the gives first, then the costs. Written from the numbers
 * each time, never by hand, so the chooser cannot say what the table does not.
 */
export function describe(a: Attachment, id: GunId): { gives: string[]; costs: string[] } {
	const g = LOADOUTS[id] as Gun, f = fit(id, withCode(0, a.place, a.code)), e = a.effects, trade = tradeOf(a, id);
	const say = (k: keyof Effects): string => {
		switch (k) {
			case 'zoom': return `${r1(e.zoom)}× magnification (sights ${r1(g.zoom)}×)`;
			case 'surround': return `view round the lens ${r1(e.surround)}× (narrower)`;
			case 'ads': return `sights up in ${Math.round(f.adsTime * 1000)} ms (${pct(e.ads)})`;
			case 'adsMove': return `pace behind the sights ${pct(e.adsMove)}`;
			case 'speed': return `muzzle speed ${Math.round(f.speed)} m/s (${pct(e.speed)})`;
			case 'penetration': return `penetration ${Math.round(f.penetration)} mm (${pct(e.penetration)})`;
			case 'falloff': {
				const at = Math.round((g.falloff[0] + g.falloff[1]) / 2);
				return `damage falls off from ${r1(f.falloff[0])}–${r1(f.falloff[1])} m (was ${g.falloff[0]}–${g.falloff[1]}); at ${at} m ${Math.round(damageAt(f, at))} (was ${Math.round(damageAt(g, at))})`;
			}
			case 'level': return `report ${db(e.level)}`;
			case 'carry': return `heard to ${Math.round(e.carry * 100)}% of the distance`;
			case 'flash': return e.flash === 0 ? 'no muzzle flash' : `flash ${pct(e.flash)}`;
			case 'recoil': return `recoil ${pct(e.recoil)}`;
			case 'spread': return `spread from the hip ${pct(e.spread)}`;
			case 'draw': return `draw ${Math.round(f.draw * 1000)} ms, put away ${Math.round(f.putAway * 1000)} ms (${pct(e.draw)})`;
			case 'magazine': return `${f.magazine} rounds (was ${g.magazine})`;
			case 'reload': return `reload ${r1(f.reload)} s (${pct(e.reload)})`;
		}
	};
	return { gives: trade.gives.map(say), costs: trade.costs.map(say) };
}
