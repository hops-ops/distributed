// Render a reference take with exactly the guest the AudioWorklet loads.
// After renderer/build.sh, run node renderer/audio/audition.mjs /tmp/mobpit.wav.
import { readFile, writeFile } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';
import { CUE } from '../../client/src/mobpit/habitat-sound.ts';

const file = process.argv[2];
if (!file) throw new Error('Give an output WAV path');
const bytes = await readFile(fileURLToPath(new URL('../../client/public/mobpit-renderer/mobpit_audio.wasm', import.meta.url)));
const { instance } = await WebAssembly.instantiate(bytes, {});
const bus = instance.exports;
const rate = 48000;
bus.audio_init(rate, 0xc0ffee);
const take = [];
const cue = (time, name, kind = 0, pan = 0, metres = 0, room = 0.42, wall = false) =>
	take.push({ time, name, kind, pan, metres, room, wall });
cue(0.08, 'equip');
cue(0.45, 'shot', 2);
cue(0.86, 'shot', 2);
cue(1.46, 'magout');
cue(1.99, 'magin');
cue(2.38, 'rack');
for (let i = 0; i < 6; i++) {
	cue(2.95 + i * 0.092, 'shot', 4, 0, 0, .08);
	cue(2.98 + i * 0.092, 'impact', i % 3, 0.38, 10);
}
cue(3.45, 'down');
cue(4.48, 'shot', 3, 0, 0, .87);
cue(4.58, 'impact', 1, -.32, 17);
cue(4.6, 'head');
cue(6.07, 'shot', 5);
cue(6.99, 'shell');
cue(7.55, 'shell');
cue(8.1, 'shot', 4 | 256);
cue(8.27, 'shot', 4 | 256);
cue(8.73, 'shot', 3, -.86, 25, .3, true);
cue(8.76, 'whiz', 0, .88);
cue(8.8, 'impact', 1, .84, 4);
cue(9.51, 'pin');
cue(9.8, 'throw');
cue(10.17, 'clink', 0, -.29);
cue(10.82, 'blast', 0, -.24, 9, .55);
for (let i = 0; i < 5; i++) cue(12.4 + i * .4, 'shot', 8);
cue(14, 'vent');
cue(15.7, 'cooled');

const frames = rate * 17;
const pcm = Buffer.alloc(44 + frames * 4);
pcm.write('RIFF');
pcm.writeUInt32LE(pcm.length - 8, 4);
pcm.write('WAVEfmt ', 8);
pcm.writeUInt32LE(16, 16);
pcm.writeUInt16LE(1, 20);
pcm.writeUInt16LE(2, 22);
pcm.writeUInt32LE(rate, 24);
pcm.writeUInt32LE(rate * 4, 28);
pcm.writeUInt16LE(4, 32);
pcm.writeUInt16LE(16, 34);
pcm.write('data', 36);
pcm.writeUInt32LE(frames * 4, 40);
take.sort((a, b) => a.time - b.time);
let pos = 0;
while (pos < frames) {
	const next = take.length ? Math.round(take[0].time * rate) : frames;
	if (pos === next) {
		const c = take.shift();
		bus.audio_cue(CUE[c.name], c.kind, 1, c.pan, c.metres, c.room, Number(c.wall));
		continue;
	}
	const size = bus.audio_render(Math.min(128, next - pos));
	for (const [ch, ptr] of [bus.audio_left_ptr(), bus.audio_right_ptr()].entries()) {
		const src = new Float32Array(bus.memory.buffer, ptr, size);
		for (let i = 0; i < size; i++) {
			if (!Number.isFinite(src[i]) || Math.abs(src[i]) > 1) throw new Error('Invalid sample');
			pcm.writeInt16LE(Math.round(32767 * src[i]), 44 + (pos + i) * 4 + ch * 2);
		}
	}
	pos += size;
}
await writeFile(file, pcm, { flag: 'wx' });
