/** Portable input programs shared by native audits and rendered review. */
import { readFile } from 'node:fs/promises';
import { moves, sample } from '../src/mobpit/sparring/moves.ts';
import { weaponMoves } from '../src/mobpit/sparring/weapons.ts';

export const techniques = [...moves, ...weaponMoves];

export function matPrograms() {
	return techniques.map(move => [move.id, weaponMoves.includes(move),
		Array.from({ length: move.duration }, (_, tick) => sample(move, tick))]);
}

export function validProgramId(id) {
	return typeof id === 'string' && /^[a-z0-9][a-z0-9_-]{0,63}$/i.test(id);
}

export function safeJsonBasename(name) {
	return typeof name === 'string' && /^[a-z0-9][a-z0-9_.-]{0,120}\.json$/i.test(name);
}

export async function loadPrograms(path) {
	if (path === undefined) return undefined;
	const programs = JSON.parse(await readFile(path, 'utf8'));
	if (!Array.isArray(programs) || !programs.length) throw new Error('Expected a nonempty array of [id, armed, inputPairs] programs');
	const ids = new Set();
	for (const [index, entry] of programs.entries()) {
		if (!Array.isArray(entry) || entry.length !== 3) throw new Error(`Program ${index + 1}: expected [id, armed, inputPairs]`);
		const [id, armed, inputs] = entry;
		if (!validProgramId(id)) {
			throw new Error(`Program ${index + 1}: ID must use 1–64 ASCII letters, digits, hyphens or underscores and start with a letter or digit`);
		}
		if (ids.has(id.toLowerCase())) throw new Error(`Duplicate program ID ${id}`);
		ids.add(id.toLowerCase());
		if (typeof armed !== 'boolean' || !Array.isArray(inputs) || !inputs.length) throw new Error(`${id}: expected a boolean kit flag and a nonempty input pair array`);
		for (const [tick, pair] of inputs.entries()) {
			if (!Array.isArray(pair) || pair.length !== 2 || !pair.every(n => Number.isInteger(n) && n >= 0 && n <= 65535)) {
				throw new Error(`${id}: tick ${tick} requires two unsigned 16-bit masks`);
			}
		}
	}
	return programs;
}
