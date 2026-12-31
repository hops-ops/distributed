import { RIGHT, EVADE, LIGHT, HEAVY, GRAB, GUARD, PARRY_TICKS, labels, type Status, type Technique } from './moves.ts';

// Demonstrations feed the same input masks as live sword-and-shield play.
// Each one starts from neutral and leaves enough time for both fighters to recover.
export const weaponMoves: Technique[] = [
	{ id: 'slash', name: 'Sword slash', group: 'Sword', keys: ['J'], steps: [[0, LIGHT]], duration: 55,
		tip: 'A quick cut across the opening in the guard.' },
	{ id: 'cleave', name: 'Heavy cleave', group: 'Sword', keys: ['K'], steps: [[0, HEAVY]], duration: 66,
		tip: 'A committed overhead attack with a longer wind-up.' },
	{ id: 'shield-bash', name: 'Shield bash', group: 'Shield', keys: ['L'], steps: [[0, RIGHT, GUARD, 4], [4, 0, GUARD, 6], [10, GRAB, GUARD], [11, 0, GUARD, 24]], duration: 65,
		tip: 'Move close and bash to break an opponent’s held guard.' },
	{ id: 'shield-block', name: 'Shield block', group: 'Shield', keys: ['Hold Shift'], steps: [[0, GUARD, 0, 18], [18, GUARD, HEAVY], [19, GUARD, 0, 24]], duration: 72,
		tip: 'Hold the shield up through the blow to block the cut.' },
	{ id: 'sword-parry', name: 'Parry & riposte', group: 'Shield', keys: ['Shift', 'J'], steps: [[0, 0, HEAVY], [13, GUARD], [23, LIGHT]], duration: 66,
		tip: 'Tap cover just before contact. Riposte with a slash.' },
	{ id: 'cancel-dodge', name: 'Cleave feint', group: 'Defense', keys: ['K', 'E'], steps: [[0, 0, HEAVY], [8, HEAVY], [13, EVADE]], duration: 58,
		tip: 'Start a cleave, then dodge during the wind-up to avoid the return cut.' }
];

export function weaponCue(s: Status, mode: number): [string, string, number?] {
	// During wind-up, show the first live contact tick from the simulation.
	// A newly pressed shield guards the next five ticks, so the countdown
	// uses the same five-tick timing as unarmed practice.
	if (!s.hitStop && s.canCancel[0]) {
		return [labels[s.action[0]], s.slip[0] ? 'Shift to cancel into guard' : 'Cancel with Shift or E'];
	}
	const incoming = s.active[1]?.[0] ?? s.cue[1];
	const till = incoming === null ? null : incoming - s.age[1];
	const partnerInRange = s.reach[1] >= s.gap;
	if (mode !== 3 && till !== null && till >= 0 && partnerInRange) {
		const bash = s.action[1] === 'Bash';
		return [labels[s.action[1]], till < PARRY_TICKS ? 'Tap Shift now to parry' : bash ? 'Prepare to parry the bash' : 'Prepare to block or parry',
			(till + 1) / ((incoming ?? 0) + 1)];
	}
	if (s.parry[0] > 0) return ['Shield raised', 'Parry ready', s.parry[0] / PARRY_TICKS];
	if (s.action[0] === 'Cover') return ['Shield raised', 'Hold Shift to block · Bash can break your guard'];
	if (s.action[0] !== 'Ready') {
		const window = s.active[0];
		if (window && s.age[0] <= window[1]) {
			const contact = s.age[0] >= window[0];
			const range = s.reach[0] >= s.gap;
			return [labels[s.action[0]], range ? (contact ? 'In striking range' : 'Wind-up') : 'Out of reach',
				contact ? 1 : s.age[0] / Math.max(1, window[0])];
		}
		return [mode === 3 ? 'P1' : 'You', labels[s.action[0]]];
	}
	if (s.gap > s.maxReach) return ['Out of reach', 'Close the distance  ' + (s.face > 0 ? '→' : '←')];
	if (s.action[1] === 'Stagger') return ['Opening', 'J  Riposte'];
	if (mode === 1) return ['Counter drill', 'Tap Shift just before impact'];
	return [mode === 0 ? 'Free practice' : mode === 3 ? 'Two players' : 'Sparring', 'J  Slash   ·   K  Cleave   ·   L  Bash'];
}
