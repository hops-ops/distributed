import { FRAME_LENGTH } from '../habitat-sound.ts';

// The range and yard have no terrain weather feed. Drive the same guest
// from the open water north of the cranes and wind from the west. The
// soundscape smooths the control values and generates the wave wash.
export class Harbour {
	private readonly values = new Float32Array(FRAME_LENGTH);

	listen(seconds: number, yaw: number, shelter: number, level: number) {
		const f = this.values;
		const gust = 0.5 + 0.26 * Math.sin(seconds * 0.79) + 0.24 * Math.sin(seconds * 0.31 + 0.27);
		const wave = 0.5 + 0.34 * Math.sin(seconds * 1.13) + 0.16 * Math.cos(seconds * 1.76);
		// Weather and water offsets follow renderer/audio/src/lib.rs. Keep
		// the slower swell on one shore as the listener turns.
		f[1] = level * (0.065 + gust * 0.026);
		f[4] = shelter;
		f[8] = level * gust * 0.045;
		f[9] = -0.64 * Math.sin(yaw);
		f[51] = level * (0.084 + wave * 0.072) * (1 - 0.7 * shelter);
		f[52] = -0.72 * Math.cos(yaw);
		return this;
	}

	soundFrame() {
		return this.values;
	}
}
