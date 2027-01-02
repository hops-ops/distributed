/** Reproduce the inputs from a focused arena fight for the whole-body audit.
 * Each row is a tick, a player-one chord and an optional player-two chord.
 * Use the actual controller so the recording includes release ticks and
 * wrestling mode, which affect both the branch and the impact timing.
 */
import { FieldInput } from '../src/mobpit/sparring/field-input.ts';

function record(id, duration, steps) {
	const players = [new FieldInput(), new FieldInput()];
	const held = ['', ''];
	const code = key => key === '+' ? 'ShiftLeft' : 'Key' + key;
	const inputs = Array.from({ length: duration }, (_, tick) => {
		const step = steps.find(([at]) => at === tick);
		return players.map((player, i) => {
			const chord = step?.[1 + i] ?? '';
			for (const key of held[i]) if (!chord.includes(key)) player.keyUp(code(key));
			for (const key of chord) player.keyDown(code(key));
			held[i] = chord;
			return player.read(false, false);
		});
	});
	return [id, false, inputs];
}

export function arenaPrograms() {
	return [
		record('whip-0-forward', 75, [[0, 'L'], [30, 'WL']]),
		record('whip-0-back', 75, [[0, 'L'], [30, 'SL']]),
		record('whip-1-forward', 75, [[0, '', 'L'], [30, '', 'WL']]),
		record('whip-1-back', 75, [[0, '', 'L'], [30, '', 'SL']]),
		record('whip-reversed', 95, [[0, 'L'], [30, 'WL'], [35, '', 'U']]),
		record('buffer-slam', 158, [[0, 'L'], [3, 'WK']]),
		record('buffer-knee', 96, [[0, 'L'], [1, 'J']]),
		record('buffer-hip', 149, [[0, 'L'], [4, 'WJ']]),
		record('buffer-reap', 149, [[0, 'L'], [3, 'SK']]),
		record('buffer-shoulder', 149, [[0, 'L'], [2, 'K']]),
		record('slam-mount', 229, [[0, 'L'], [3, 'WK'], [85, 'L'], [117, 'J']]),
		record('reap-mount', 210, [[0, 'L'], [3, 'SK'], [62, 'L'], [91, 'J']]),
		record('buffer-release', 158, [[0, 'SL'], [62, 'L']]),
		record('buffer-ground', 161, [[0, 'SL'], [62, 'J']]),
		record('buffer-takedown', 162, [[0, 'L'], [4, '+J']]),
		record('counter-dodge', 55, Array.from({ length: 7 }, (_, tick) => [tick, 'U'])),
		record('standing-kick', 72, [[0, '+K']]),
		record('cancel-uppercut', 54, [[0, 'K'], [5, 'U']]),
		record('jab-combo', 77, [[0, 'J'], [11, 'J'], [28, 'J']]),
		record('early-counter', 76, [[0, '', 'K'], [6, 'U'], [16, 'K']]),
		record('bridge-against-attack', 172, [[0, '', 'SL'], [67, 'L', 'J']]),
		record('late-body-shot', 52, [[0, '+J']])
	];
}
