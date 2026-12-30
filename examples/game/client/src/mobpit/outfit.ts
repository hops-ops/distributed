import { ARENA, BUTTON, type PitInput } from '#mobpit';

export type Selection = { look: number; gear: number; physique: number };
export type Field = { key: string; shift: number; mask: number; high?: number; ranks: readonly number[] };
export type Catalog = {
	version: number;
	heightCm: number[][];
	legBases: number[];
	shellBases: number[];
	hairBank: Field;
	physique: Field[];
	collection: {
		hair: string[];
		items: Record<string, string[]>;
		sets: [string, number, Record<string, number>][];
	};
	features: Field[];
	slots: Field[];
	colors: Record<string, number[]>;
	starters: [number, number];
	everyday: number;
};

function upperMask(field: Field): number {
	const mask = 2 ** Math.ceil(Math.log2(field.ranks.length)) - 1;
	return Math.floor(mask / (field.mask + 1));
}

export function read(word: number, field: Field): number {
	const low = (word >>> field.shift) & field.mask;
	return field.high === undefined ? low : low + ((word >>> field.high) & upperMask(field)) * (field.mask + 1);
}

export function choose(word: number, field: Field, value: number): number {
	const max = field.ranks.length ? field.ranks.length - 1 : field.mask;
	if (!Number.isInteger(value) || value < 0 || value > max) throw new RangeError(field.key);
	if (field.high !== undefined) {
		const bank = Math.floor(value / (field.mask + 1));
		word = (word & ~(upperMask(field) << field.high)) | (bank << field.high);
	}
	return ((word & ~(field.mask << field.shift)) | ((value & field.mask) << field.shift)) >>> 0;
}

/** Which arena item a slot's choice is, or -1 for a choice nobody has to own. */
export function itemIndex(slot: string, choice: number, ranks?: readonly number[]): number {
	// Alternate styles with the same grant share one arena unlock.
	return ARENA.items.findIndex(item => item.slot === slot && (item.choice === choice ||
		(!!ranks?.[choice] && ranks[choice] === ranks[item.choice])));
}

export function requiredRank(slots: Field[], gear: number): number {
	return Math.max(...slots.map(slot => slot.ranks[read(gear, slot)] ?? Infinity));
}

/** The items `gear` wears that `owned` (the wardrobe's mask) does not cover. */
export function unowned(slots: Field[], gear: number, owned: number): number[] {
	return slots.map(slot => itemIndex(slot.key, read(gear, slot), slot.ranks)).filter(item => item >= 0 && !((owned >>> item) & 1));
}

/** `gear` with arena item `item` put on. */
export function wearing(slots: Field[], gear: number, item: number): number {
	const { slot, choice } = ARENA.items[item];
	return choose(gear, slots.find(field => field.key === slot)!, choice);
}

// The HUD also runs without the renderer's wardrobe catalog.
const dropNames: Record<string, string> = {
	sword: 'Longsword', shield: 'Round shield', base: 'Skyweave boxers', coat: 'Ranger tunic',
	neck: 'Crimson cowl', waist: 'Utility belt', shoulders: 'Steel harness', arms: 'Steel bracers', feet: 'Steel boots'
};
export function itemName(item: number): string {
	return dropNames[ARENA.items[item]?.slot] ?? 'Unknown item';
}

export function wardrobeFrame({ look, gear }: Pick<Selection, 'look' | 'gear'>, explore: boolean): PitInput {
	return {
		mx: gear & 127, my: (gear >>> 7) & 127,
		buttons: BUTTON.bedTwo | BUTTON.noComp | (explore ? BUTTON.explore : 0),
		// The command consumes movement and view together. These fractions
		// round-trip through the game's fixed-point input quantizer.
		yaw: ((gear >>> 14) & 511) / 256, pitch: (gear >>> 23) / 512,
		shot: look & 0xffff, delayMs: look >>> 16
	};
}

// Keep the old 16-byte movement packet and commit the complete fitting
// only when the room receives a matching second half. Retry both together.
export function fittingFrames(selection: Selection, explore: boolean): PitInput[] {
	const { look, gear, physique } = selection;
	const tag = (((look << 13) | (look >>> 19)) ^ gear) >>> 0;
	const first = wardrobeFrame(selection, explore);
	// Without the dive bit this would be an arena ready command.
	const buttons = first.buttons | BUTTON.bedOne | BUTTON.dive;
	return [
		{ ...first, buttons },
		{ ...wardrobeFrame({ look: tag, gear: physique }, explore), buttons: buttons | BUTTON.aim }
	];
}

export function measure(physique: number, field: Field) {
	const n = read(physique, field);
	return n < 8 ? n : n - 16;
}

export function sculpt(physique: number, field: Field, value: number) {
	if (!Number.isInteger(value) || value < -8 || value > 7) throw new RangeError(field.key);
	return choose(physique, field, value & 15);
}

// Build, then the eight local controls in PHYSIQUE order. Height, frame,
// complexion, face, hair and equipment remain the player's own.
export function figures(catalog: Catalog) {
	const profiles: Record<string, number[]> = {
		Default: [3, 0, 0, 0, 0, 0, 0, 0, 0],
		Lean: [1, -3, -6, -3, -5, -5, -7, -5, -4],
		Athletic: [3, 4, 2, -3, -3, -2, -2, 3, 4],
		Broad: [5, 6, 3, 2, 0, 0, -3, 2, 5],
		Full: [6, 1, 3, 4, 4, 4, 4, 5, 2]
	};
	return Object.fromEntries(Object.entries(profiles).map(([name, [build, ...values]]) => [name, {
		build,
		physique: catalog.physique.reduce((word, field, i) => sculpt(word, field, values[i]), 0)
	}]));
}

// Labels and sample combinations are presentation only. Field layout,
// available choices and the required rank come from the shared Rust catalog.
export const features: Record<string, string> = {
	shoulderWidth: 'Shoulders', chest: 'Chest', waistSize: 'Waist', belly: 'Belly', hipWidth: 'Hip width',
	seat: 'Seat depth', thighs: 'Thighs', armsSize: 'Arm size',
	frame: 'Body', hair: 'Haircut', beard: 'Beard', skin: 'Skin tone', hairColor: 'Hair color', eyes: 'Eyes',
	height: 'Height', build: 'Build', face: 'Jaw', nose: 'Nose', dye: 'Shirt dye', trim: 'Legwear dye'
};
export const styles: Record<string, string[]> = {
	frame: ['Man', 'Woman'], beard: ['Off', 'On']
};
export const finds = ['Everyday clothes', 'Melee weapons', 'Shields', 'Skyweave boxers', 'Ranger outfit', 'Armor'];
export function presets(catalog: Catalog): Record<string, number> {
	return Object.fromEntries(catalog.collection.sets.map(([name, , parts]) => [
		name, catalog.slots.reduce((gear, slot) => choose(gear, slot, parts[slot.key] ?? 0), 0)
	]));
}

// A haircut spans both words. Outfits preserve all appearance choices.
export function haircut({ look, gear }: Selection, field: Field, catalog: Catalog) {
	return read(look, field) + field.ranks.length * read(gear, catalog.hairBank);
}

export function cutHair({ look, gear, physique }: Selection, field: Field, catalog: Catalog, index: number): Selection {
	return {
		physique,
		look: choose(look, field, index % field.ranks.length),
		gear: choose(gear, catalog.hairBank, Math.floor(index / field.ranks.length))
	};
}
