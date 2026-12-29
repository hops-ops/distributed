// Render a reference take with exactly the guest the AudioWorklet loads.
// After renderer/build.sh, run node renderer/audio/audition.mjs /tmp/mobpit.wav.
import { readFile, writeFile } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';
import { Harbour } from '../../client/src/mobpit/arms/harbour.ts';
import { CUE } from '../../client/src/mobpit/habitat-sound.ts';

const file = process.argv[2];
if (!file) throw new Error('Give an output WAV path');
const rate = Number(process.argv[3] ?? 48000);
if (!Number.isInteger(rate) || rate < 8000 || rate > 192000) {
	throw new Error('Give a whole-number sample rate from 8000 to 192000 Hz');
}
const bytes = await readFile(
	fileURLToPath(new URL('../../client/public/mobpit-renderer/mobpit_audio.wasm', import.meta.url))
);
const { instance } = await WebAssembly.instantiate(bytes, {});
const bus = instance.exports;
bus.audio_init(rate, 0xc0ffee);
const take = [];
const harbour = new Harbour();
// Preview the same wind and surf as the training grounds. Walk out of
// the covered bay after the second burst, looking towards the quay.
for (let time = 0; time < 21; time += 0.125) take.push({ time, air: true });
const cue = (time, name, kind = 0, pan = 0, metres = 0, room = 0.42, wall = false) =>
	take.push({ time, name, kind, pan, metres, room, wall });
// A firing bay, open ground, the covered rifle station and a hard wall
// off the player's right shoulder. Zero is an open side.
for (const [time, left, right, roof] of [
	[0, 1.6, 3.7, 1.8],
	[2.75, 0, 19, 0],
	[3.87, 5.5, 9, 1.65],
	[5.8, 0, 3.3, 0],
	[9.3, 18, 14, 0],
	[16, 2.5, 6, 3]
]) {
	take.push({ time, walls: [left, right, roof] });
}
cue(0.08, 'equip');
cue(0.2, 'shoulder', 1);
cue(0.45, 'shot', 2);
cue(0.86, 'shot', 2);
cue(1.46, 'magout');
cue(1.99, 'magin');
cue(2.38, 'rack');
for (let i = 0; i < 6; i++) {
	cue(2.95 + i * 0.092, 'shot', 4, 0, 0, 0.08);
	cue(2.98 + i * 0.092, 'impact', i % 3, 0.38, 10);
}
cue(3.45, 'down');
cue(3.94, 'breath', 1);
cue(4.48, 'shot', 3, 0, 0, 0.87);
cue(4.58, 'plate', 3, -0.32, 100);
cue(5.41, 'breath');
cue(4.6, 'head');
cue(6.07, 'shot', 5);
cue(6.99, 'shell');
cue(7.55, 'shell');
cue(8.1, 'shot', 4 | 256);
cue(8.27, 'shot', 4 | 256);
cue(8.73, 'shot', 3, -0.86, 25, 0.3, true);
cue(8.76, 'whiz', 0, 0.88);
cue(8.8, 'impact', 1, 0.84, 4);
cue(9.51, 'pin');
cue(9.8, 'throw');
cue(10.17, 'clink', 0, -0.29);
cue(10.82, 'blast', 0, -0.24, 9, 0.55);
for (let i = 0; i < 5; i++) cue(12.4 + i * 0.4, 'shot', 8 | (Math.round(Math.min(1, (i + 1) * 0.24) * 15) << 10));
cue(14, 'vent');
cue(15.7, 'cooled');

for (let i = 0; i < 4; i++) cue(16.32 + i * 0.37, 'step', i > 1 ? 1 : 3, i % 2 ? 0.15 : -0.15);
cue(17.81, 'slide');
cue(17.78, 'step', 5, -0.86, 8);
cue(18.08, 'call', 1, -0.56, 6);
cue(18.19, 'step', 6, -0.67, 6);
cue(18.53, 'step', 5, -0.51, 5);
cue(18.95, 'shot', 4, -0.56, 13, 0.27);
cue(19.04, 'whiz', 0, 0.71);
cue(19.24, 'shot', 4);
cue(19.27, 'plate', 2, 0.09, 19);

const frames = rate * 21;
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
		if (c.air) {
			const open = Math.min(1, Math.max(0, c.time - 8.2));
			const frame = harbour.listen(c.time, open * Math.PI * 0.45, 0.68 - open * 0.57, 1).soundFrame();
			new Float32Array(bus.memory.buffer, bus.audio_frame_ptr(), frame.length).set(frame);
			bus.audio_update();
		} else if (c.walls) bus.audio_space(...c.walls);
		else bus.audio_cue(CUE[c.name], c.kind, 1, c.pan, c.metres, c.room, Number(c.wall), 0);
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
