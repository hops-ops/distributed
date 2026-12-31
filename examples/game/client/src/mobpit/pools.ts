/** Signed elevations from earth::Pools. Zero liquid is different from a
 * post outside the patch, which still follows the regional water field. */
export type PoolLevels = Map<number, number | null>;

export function poolLevels(bytes: Uint8Array, count: number): PoolLevels {
	const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
	const levels: PoolLevels = new Map();
	let after = 0;
	for (let at = 0; at < bytes.length;) {
		if (at + 3 > bytes.length) throw new Error('Truncated water run');
		const start = view.getUint16(at, true), n = view.getUint8(at + 2);
		at += 3;
		if (start < after || !n || start + n > count || at + n * 2 > bytes.length)
			throw new Error('Invalid water run');
		after = start + n;
		for (let i = start; i < after; i++, at += 2) {
			const h = view.getInt16(at, true);
			if (h !== -32768 && (h > 0 || h < -14600)) throw new Error('Invalid water elevation');
			levels.set(i, h === -32768 ? null : h / 1000);
		}
	}
	return levels;
}

/** Sample just the wet part of a triangle so a high, dry bank cannot
 * pull the water up a slope. Undefined leaves the natural tide alone. */
export function poolLevel(levels: PoolLevels, k: number, nx: number, x: number, y: number, bed?: readonly number[]) {
	let amount = 0, weight = 0, dry = false;
	const add = (i: number, w: number) => {
		if (w <= 0) return;
		const h = levels.get(i);
		if (h === null) dry = true;
		else if (h !== undefined) { amount += h * w; weight += w; }
	};
	add(k, 1 - Math.max(x, y));
	add(k + nx + 1, Math.min(x, y));
	add(k + (x > y ? 1 : nx), Math.abs(x - y));
	if (!weight) return dry ? null : undefined;
	const level = amount / weight;
	if (!dry || !bed) return level;
	// A front follows the newly exposed slope into a dry corner. A
	// high corner instead intersects the pool at the water's height.
	const dryDrop = (i: number, y: number) => levels.get(i) === null ? Math.min(0, y - 0.012 - level) : 0;
	return level + dryDrop(k, bed[0]!) * (1 - Math.max(x, y))
		+ dryDrop(k + nx + 1, bed[3]!) * Math.min(x, y)
		+ (x > y ? dryDrop(k + 1, bed[1]!) : dryDrop(k + nx, bed[2]!)) * Math.abs(x - y);
}
