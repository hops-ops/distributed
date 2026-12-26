import { ARENA, BUTTON, type PitInput } from '#mobpit';

export type Selection = { look: number; gear: number };
export type Field = { key: string; shift: number; mask: number; high?: number; ranks: readonly number[] };
export type Catalog = {
	version: number;
	features: Field[];
	slots: Field[];
	colors: Record<string, number[]>;
	starters: [number, number];
	everyday: number;
};

export function read(word: number, field: Field): number {
	const low = (word >>> field.shift) & field.mask;
	return field.high === undefined ? low : low + ((word >>> field.high) & 1) * (field.mask + 1);
}

export function choose(word: number, field: Field, value: number): number {
	const max = field.ranks.length ? field.ranks.length - 1 : field.mask;
	if (!Number.isInteger(value) || value < 0 || value > max) throw new RangeError(field.key);
	if (field.high !== undefined) {
		word = (word & ~(1 << field.high)) | (Number(value > field.mask) << field.high);
	}
	return ((word & ~(field.mask << field.shift)) | ((value & field.mask) << field.shift)) >>> 0;
}

/** Which arena item a slot's choice is, or -1 for a choice nobody has to own. */
export function itemIndex(slot: string, choice: number): number {
	return ARENA.items.findIndex(item => item.slot === slot && item.choice === choice);
}

/** The items `gear` wears that `owned` (the wardrobe's mask) does not cover. */
export function unowned(slots: Field[], gear: number, owned: number): number[] {
	return slots.map(slot => itemIndex(slot.key, read(gear, slot))).filter(item => item >= 0 && !((owned >>> item) & 1));
}

/** `gear` with arena item `item` put on. */
export function wearing(slots: Field[], gear: number, item: number): number {
	const { slot, choice } = ARENA.items[item];
	return choose(gear, slots.find(field => field.key === slot)!, choice);
}

export function itemName(item: number): string {
	const found = ARENA.items[item];
	return (found && items[found.slot]?.[found.choice + 1]) ?? 'Unknown item';
}

export function wardrobeFrame({ look, gear }: Selection, explore: boolean): PitInput {
	return {
		mx: gear & 127, my: (gear >>> 7) & 127,
		buttons: BUTTON.bedTwo | BUTTON.noComp | (explore ? BUTTON.explore : 0),
		yaw: 0, pitch: 0, shot: look & 0xffff, delayMs: look >>> 16
	};
}

// Labels and sample combinations are presentation only. Field layout,
// available choices and the required rank come from the shared Rust catalog.
export const features: Record<string, string> = {
	frame: 'Body', hair: 'Haircut', beard: 'Beard', skin: 'Skin tone', hairColor: 'Hair color', eyes: 'Eyes',
	height: 'Height', build: 'Build', face: 'Jaw', nose: 'Nose', dye: 'Shirt dye', trim: 'Legwear dye'
};
export const styles: Record<string, string[]> = {
	frame: ['Man', 'Woman'], hair: ['Swept', 'Braided', 'Bob', 'Shaved', 'Ponytail', 'Mohawk'], beard: ['Off', 'On']
};
export const items: Record<string, string[]> = {
	sword: ['Main hand', 'Fists', 'Longsword'],
	shield: ['Off hand', 'Free', 'Round shield'],
	base: ['Underwear', 'Boxers', 'Skyweave boxers'],
	shirt: ['Top', 'Sport top', 'T-shirt'],
	legs: ['Legs', 'Base', 'Shorts', 'Jeans'],
	feet: ['Feet', 'Bare', 'Sneakers', 'Steel boots'],
	coat: ['Outerwear', 'Off', 'Ranger tunic'],
	neck: ['Neck', 'Off', 'Crimson cowl'],
	waist: ['Waist', 'Off', 'Utility belt'],
	shoulders: ['Shoulders', 'Off', 'Steel harness'],
	arms: ['Arms', 'Off', 'Steel bracers']
};
export const finds = ['Everyday clothes', 'Longsword', 'Round shield', 'Skyweave boxers', 'Ranger outfit', 'Steel armor'];
export function presets(catalog: Catalog): Record<string, number> {
	const preset = (parts: Record<string, number>) => catalog.slots.reduce((gear, slot) =>
		choose(gear, slot, parts[slot.key] ?? 0), 0);
	return {
		Everyday: catalog.everyday,
		Training: preset({ shirt: 1, legs: 1, feet: 1 }),
		'Base layers': 0,
		Ranger: preset({ shirt: 1, feet: 2, coat: 1, shoulders: 1, arms: 1, waist: 1, neck: 1, sword: 1, shield: 1, base: 1 })
	};
}
