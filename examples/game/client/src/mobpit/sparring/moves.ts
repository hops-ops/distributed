// The practice button replays controller input through the same simulation.
// It cannot choose the winner of an exchange or play a raw motion instead.
export const LEFT = 1, RIGHT = 2, UP = 4, DOWN = 8;
export const LIGHT = 16, HEAVY = 32, GRAB = 64, GUARD = 128, EVADE = 256;

type Step = [tick: number, command: number, defender?: number, held?: number];
export interface Technique {
	id: string;
	name: string;
	group: string;
	keys: string[];
	steps: Step[];
	duration: number;
	tip: string;
}

const grip = (key: number): Step[] => [[0, GRAB], [30, key]];
export const moves: Technique[] = [
	{ id: 'boxing', name: 'Jab · cross · hook', group: 'Boxing', keys: ['Hold J'], steps: [[0, LIGHT, 0, 44]], duration: 74,
		tip: 'Hold light to chain three punches.' },
	{ id: 'uppercut', name: 'Uppercut', group: 'Boxing', keys: ['K'], steps: [[0, HEAVY]], duration: 57,
		tip: 'Step inside the guard for a rising punch.' },
	{ id: 'body', name: 'Body shot', group: 'Boxing', keys: ['S + J'], steps: [[0, DOWN | LIGHT]], duration: 53,
		tip: 'Step close. Press low and light to hook the ribs.' },
	{ id: 'parry', name: 'Parry & return', group: 'Boxing', keys: ['Shift', 'J'], steps: [[0, 0, HEAVY], [11, GUARD, 0, 6], [19, LIGHT]], duration: 66,
		tip: 'Tap guard just before impact. Return a jab.' },
	{ id: 'kick', name: 'Push kick', group: 'Clinch & kicks', keys: ['S + K'], steps: [[0, DOWN | HEAVY]], duration: 63,
		tip: 'Use low + heavy from standing to create space.' },
	{ id: 'knee', name: 'Clinch knee', group: 'Clinch & kicks', keys: ['L', 'J'], steps: grip(LIGHT), duration: 81,
		tip: 'Grab, then press light when the grip settles.' },
	{ id: 'shoulder', name: 'Shoulder throw', group: 'Judo', keys: ['L', 'K'], steps: grip(HEAVY), duration: 143,
		tip: 'Press heavy from the clinch to switch sides.' },
	{ id: 'hip', name: 'Hip throw', group: 'Judo', keys: ['L', 'W + J'], steps: grip(UP | LIGHT), duration: 138,
		tip: 'From the clinch, hold high and press light to turn the hip across.' },
	{ id: 'reap', name: 'Outer reap', group: 'Judo', keys: ['L', 'S + K'], steps: grip(DOWN | HEAVY), duration: 138,
		tip: 'Hold low as you press heavy in the clinch.' },
	{ id: 'reversal', name: 'Throw reversal', group: 'Judo', keys: ['Shift'], steps: [[0, 0, GRAB], [30, 0, HEAVY], [36, GUARD]], duration: 144,
		tip: 'Tap guard when the opponent commits to a throw.' },
	{ id: 'shot', name: 'Double-leg', group: 'Wrestling', keys: ['S + L'], steps: [[0, DOWN | GRAB]], duration: 150,
		tip: 'Use low + grab from standing to shoot for the legs.' },
	{ id: 'slam', name: 'Body slam', group: 'Wrestling', keys: ['L', 'W + K'], steps: grip(UP | HEAVY), duration: 160,
		tip: 'In a clinch, hold high and press heavy to lift.' },
	{ id: 'ground', name: 'Ground punch', group: 'Wrestling', keys: ['S + L', 'J'], steps: [[0, DOWN | GRAB], [73, LIGHT]], duration: 159,
		tip: 'After the double-leg, press light once you have top control.' },
	{ id: 'cover', name: 'Ground guard', group: 'Wrestling', keys: ['Shift'], steps: [[0, 0, DOWN | GRAB], [73, 0, LIGHT], [82, GUARD, 0, 18]], duration: 159,
		tip: 'Hold guard through the ground punch to take less damage.' },
	{ id: 'bridge', name: 'Bridge escape', group: 'Wrestling', keys: ['L'], steps: [[0, 0, DOWN | GRAB], [73, GRAB]], duration: 183,
		tip: 'Tap grab from underneath as the bridge window opens.' },
	{ id: 'sprawl', name: 'Sprawl', group: 'Wrestling', keys: ['Shift'], steps: [[0, 0, DOWN | GRAB], [10, GUARD]], duration: 100,
		tip: 'Tap guard as the shot reaches your legs to take control.' }
];

export function sample(move: Technique, tick: number): [number, number] {
	for (const [start, a, b = 0, count = 1] of move.steps) {
		if (tick >= start && tick < start + count) return [a, b];
	}
	return [0, 0];
}

export const labels: Record<string, string> = {
	Ready: 'Ready', Clothesline: 'Clothesline', Jab: 'Jab', Cross: 'Cross', Hook: 'Hook', Uppercut: 'Uppercut',
	BodyShot: 'Body shot', Fold: 'Body hit', Hip: 'Hip throw', Ground: 'Ground punch',
	Cover: 'Guard', Slip: 'Dodge', Hit: 'Hit', Stagger: 'Stagger', Reach: 'Grab',
	Shoot: 'Double-leg', Lift: 'Push kick', Clinch: 'Clinch', Knee: 'Clinch knee',
	Shoulder: 'Shoulder throw', Reap: 'Outer reap', Double: 'Double-leg', Sprawl: 'Sprawl', Control: 'Top control',
	Bridge: 'Bridge escape', Slam: 'Body slam', Kick: 'Push kick', Break: 'Break', Rise: 'Recovery', Whip: 'Irish whip', Mount: 'Mount',
	Slash: 'Slash', Cleave: 'Cleave', Bash: 'Shield bash'
};

export const PARRY_TICKS = 5;

export interface Status {
	mount: boolean | null;
	hitStop: number;
	/** A follow-through that the world motor can take over. */
	canMove: boolean;
	/** Remaining time in a confirmed recovery, including hit-stop. */
	moveInMs: number | null;
	/** Solo knockdown age and heading relative to a released grip. */
	exitFall: [age: number, turn: number] | null;
	canCancel: boolean[];
	tick: number;
	winner: number | null;
	health: number[];
	face: number;
	gap: number;
	action: string[];
	age: number[];
	cue: (number | null)[];
	/** The shared action definitions supply these for weapon timing and range. */
	armed: boolean;
	active: ([number, number] | null)[];
	reach: number[];
	maxReach: number;
	parry: number[];
	parryReady: boolean[];
	reversalTicks: number;
	slip: number[];
	lead: number | null;
	window: [number, number] | null;
	event: { serial: number; tick: number; who: number; kind: string; action: string; points: number };
}

export function cue(s: Status, mode: number): [string, string, number?] {
	const p = s.lead ?? 0;
	const action = s.action[p], age = s.age[p];
	const local = mode === 3;
	if (s.lead !== null) {
		const lead = local ? 'P' + (p + 1) : 'You';
		const defend = local ? 'P' + (2 - p) : 'You';
		const grab = local && p === 0 ? '3' : 'L';
		const guard = local && p === 0 ? 'Right Shift' : 'Shift';
		const open = s.window && age >= s.window[0] && age <= s.window[1];
		const left = s.window ? (s.window[1] + 1 - age) / (s.window[1] + 1 - s.window[0]) : 0;
		if (action === 'Clinch') {
			if (p === 1 && !local) return age >= 4 ? ['Break the grip', 'Tap L to escape', left] : ['Caught', 'Get ready to break'];
			if (!open) return ['Clinch', 'Closing the grip'];
			return [local ? lead + '  /  Clinch' : 'Clinch', p === 0 ? 'J  Knee     K  Throw     L  Release' : '1  Knee     2  Throw     3  Release', left];
		}
		if (action === 'Control') {
			if (!open) return ['Wrestling', 'Settling into control'];
			if (local) return [lead + ' on top', (p === 0 ? 'J' : '1') + '  Punch     ' + grab + '  Bridge', left];
			if (p === 0) return ['Top control', 'J  Punch     L  Release', left];
			return ['Underneath', 'Tap L to bridge', left];
		}
		if (action === 'Ground' && (local || p === 1) && open) {
			return [defend + '  /  Ground punch', 'Hold ' + guard + ' to cover', left];
		}
		if (open && (p === 1 || local)) return [defend + '  /  Reverse', 'Tap ' + guard + ' now', left];
		return [p === 0 || local ? lead : 'Partner', labels[action]];
	}
	const incoming = s.cue[1], till = incoming === null ? null : incoming - s.age[1];
	if (!local && till !== null && till >= 0) {
		const sprawl = s.action[1] === 'Shoot';
		return [labels[s.action[1]], till < PARRY_TICKS ? 'Tap Shift now' : sprawl ? 'Prepare to sprawl' : 'Prepare to parry', (till + 1) / ((incoming ?? 0) + 1)];
	}
	if (s.action[0] === 'Rise') return ['Recovery', 'Back to your feet'];
	if (s.parry[0] > 0) return ['Guard', 'Parry ready'];
	if (s.action[0] !== 'Ready') return [local ? 'P1' : 'You', labels[s.action[0]]];
	if (s.gap > 1280) return ['Out of reach', 'Close the distance  ' + (s.face > 0 ? '→' : '←')];
	if (mode === 0) return ['Free practice', 'Hold J to box   ·   Press L to clinch'];
	if (mode === 1) return ['Counter drill', 'Parry the next attack'];
	return [local ? 'Two players' : 'Sparring', 'Guard, strike or grab'];
}
