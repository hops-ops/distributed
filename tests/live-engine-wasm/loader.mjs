/** What a page needs to call the spike: about two kilobytes. */

const utf8 = new TextEncoder();
let scratch = new DataView(new ArrayBuffer(1 << 16));

/** A value in the binary form `src/compact.rs` reads. */
export function encode(value) {
	let at = 0;
	const room = (bytes) => {
		if (at + bytes <= scratch.byteLength) return;
		const grown = new Uint8Array(Math.max(scratch.byteLength * 2, at + bytes));
		grown.set(new Uint8Array(scratch.buffer, 0, at));
		scratch = new DataView(grown.buffer);
	};
	const text = (value) => {
		room(4 + value.length * 3);
		const { written } = utf8.encodeInto(value, new Uint8Array(scratch.buffer, at + 4));
		scratch.setUint32(at, written, true);
		at += 4 + written;
	};
	const write = (value) => {
		room(9);
		if (value === null || value === undefined) scratch.setUint8(at++, 0);
		else if (value === false) scratch.setUint8(at++, 1);
		else if (value === true) scratch.setUint8(at++, 2);
		else if (typeof value === 'number') {
			const integer = Number.isSafeInteger(value);
			scratch.setUint8(at++, integer ? 3 : 4);
			if (integer) scratch.setBigInt64(at, BigInt(value), true);
			else scratch.setFloat64(at, value, true);
			at += 8;
		} else if (typeof value === 'string') {
			scratch.setUint8(at++, 5);
			text(value);
		} else {
			const list = Array.isArray(value);
			const entries = list ? value : Object.keys(value);
			scratch.setUint8(at++, list ? 6 : 7);
			scratch.setUint32(at, entries.length, true);
			at += 4;
			for (const entry of entries) {
				if (list) write(entry);
				else {
					text(entry);
					write(value[entry]);
				}
			}
		}
	};
	write(value);
	return new Uint8Array(scratch.buffer, 0, at);
}

export function bind(wasm, encoded = encode) {
	return {
		/** Call an export, with `argument` as its input when there is one. */
		call(name, argument, ...numbers) {
			if (argument !== undefined) {
				const input = encoded(argument);
				// Reserving may grow the memory, which replaces its buffer.
				const at = wasm.reserve(input.length);
				new Uint8Array(wasm.memory.buffer).set(input, at);
			}
			const answer = wasm[name](...numbers);
			if (answer === -1) throw new TypeError(`the live engine refused ${name}`);
			return answer;
		},
		output: (length) => [...new Uint32Array(wasm.memory.buffer, wasm.output(), length)]
	};
}
