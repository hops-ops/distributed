import { mount, type Mat } from './assets.ts';
import { Inputs } from './controls.ts';
import { digitColors, drawSkeleton, jointOptions, pickJoint, projected, type JointProjection } from './joints.ts';
import { cue, labels, moves, sample, type Status, type Technique } from './moves.ts';
import { weaponCue, weaponMoves } from './weapons.ts';

const find = <T extends Element = HTMLElement>(selector: string) => document.querySelector<T>(selector)!;
const button = (selector: string) => find<HTMLButtonElement>(selector);
const canvas = find<HTMLCanvasElement>('#mat-canvas');
const jointCanvas = find<HTMLCanvasElement>('#joint-overlay');
const jointsButton = button('#joints');
const jointLegend = find('#joint-legend');
const jointName = find<HTMLSelectElement>('#joint-name');
const players = Array.from(document.querySelectorAll<HTMLButtonElement>('#joint-picker button'));
const dialog = find<HTMLDialogElement>('dialog');
const reduced = matchMedia('(prefers-reduced-motion: reduce)');
const modes = Array.from(document.querySelectorAll<HTMLButtonElement>('[data-mode]'));
const kits = Array.from(document.querySelectorAll<HTMLButtonElement>('[data-kit]'));
const cards = new Map<Technique, HTMLButtonElement>();
const overlay = find('#overlay');
const resume = button('#continue');
const names = ['Kael', 'Lyra'];
const label = (selector: string, value: string) => {
	const element = find(selector);
	if (element.textContent !== value) element.textContent = value;
};
const bar = find('#meter');
const timeline = find<HTMLInputElement>('#timeline');
const beat = find('#beat');
let mat: Mat, state: Status, demo: Technique | undefined;
let armed = false;
let showJoints = false, jointDpr = 0;
let focusJoint = { name: '', player: 0 };
let projection: JointProjection | undefined;
let mode = 0, swap = false, paused = false, slow = false, loaded = false;
let last = 0, phase = 0, yaw = 0.14, refresh = true, demoTick = 0;
const inputs = new Inputs(() => {
	if (!loaded || dialog.open || state.winner !== null) return false;
	if (demo) reset();
	if (paused) begin();
	return true;
}, () => mode === 3);

function setOverlay(title: string, description: string, action = '') {
	overlay.hidden = !title;
	label('#heading', title);
	label('#detail', description);
	resume.hidden = !action;
	resume.textContent = action;
}

function pause(value: boolean) {
	if (!loaded || state.winner !== null) return;
	inputs.clear();
	const stoppingDemo = value && !paused && demo;
	paused = value;
	last = 0;
	if (stoppingDemo) {
		// Freeze both the rendered pose and slider on the audit's sample grid.
		phase = demoTick === stoppingDemo.duration ? 0 : Math.floor(phase * 8) / 8;
		sync();
		refresh = true;
	}
	button('#pause').setAttribute('aria-label', paused ? 'Resume' : 'Pause');
	find('#pause-shape').setAttribute('d', paused ? 'M6 4l10 6-10 6Z' : 'M5 3v14M15 3v14');
	label('#scene-note', paused ? 'Paused · period to step' : 'Drag to rotate');
	find('#stage').classList.toggle('paused', paused);
}

function reset(next?: Technique) {
	if (!loaded) return;
	inputs.clear();
	if (next !== demo) inspectJoint(0, '');
	demo = next;
	demoTick = 0;
	phase = 0;
	refresh = true;
	mat.reset(demo ? 3 : mode, swap, armed);
	state = JSON.parse(mat.status());
	pause(false);
	for (const [i, el] of modes.entries()) el.setAttribute('aria-pressed', String(mode === i));
	for (const [move, el] of cards) {
		el.setAttribute('aria-pressed', String(move === demo));
		el.disabled = mode !== 0;
	}
	find('#finish').hidden = !demo;
	find('#review').hidden = !demo;
	if (demo) timeline.max = String(demo.duration);
	label('#instruction', mode === 0 ? 'Select a move to see it on the mat.' : 'Return to Practice for demos.');
	label('#p1 small', mode === 3 ? 'Player 1' : 'You');
	label('#p2 small', mode === 3 ? 'Player 2' : mode === 2 ? 'CPU' : 'Partner');
	label('#p1 h2', names[Number(swap)]);
	label('#p2 h2', names[Number(!swap)]);
	label('#connection', demo ? 'Technique demo' : ['Free practice', 'Counter drill', 'CPU sparring', 'Local versus'][mode]);
	document.body.classList.toggle('swap', swap);
	document.body.classList.toggle('demo', !!demo);
	setOverlay('', '');
	if (!demo && mode > 0) {
		pause(true);
		setOverlay(['', 'Read the attack', 'Spar with ' + names[Number(!swap)], 'Two players'][mode],
			['', armed ? 'Tap guard just before a blow lands. Bash breaks a held shield.' : 'Tap guard just before contact. Break a grip with grab.', 'First to empty the other health bar wins.', 'Player 1 uses WASD and JKL. Player 2 uses arrows and 123.'][mode], 'Begin');
	}
	sync();
}

// Replay links and the review slider share the audit's 240 Hz sample grid.
// Keep the controller on whole ticks and draw the requested fraction once.
function reviewTick() {
	return demoTick + (paused ? Math.floor(phase * 8) / 8 : 0);
}

function sync() {
	for (const [i, id] of ['#p1', '#p2'].entries()) {
		const hp = demo ? 100 : state.health[i];
		label(id + ' output', String(hp));
		find(id + ' i').style.transform = 'scaleX(' + hp / 100 + ')';
	}
	if (demo) {
		timeline.value = String(reviewTick());
		label('#time', timeline.value + ' / ' + demo.duration);
	}
	const [tag, prompt, amount] = demo
		? [demo.name, demo.tip, undefined] as const
		: armed ? weaponCue(state, mode) : cue(state, mode);
	label('#tag', tag);
	label('#prompt', prompt);
	bar.hidden = amount === undefined;
	if (amount !== undefined) bar.style.transform = 'scaleX(' + Math.max(0, Math.min(1, amount)) + ')';
	const hit = state.event;
	beat.hidden = hit.serial === 0 || state.tick - hit.tick > 19;
	if (!beat.hidden) {
		const caption = hit.kind === 'Landed' ? (labels[hit.action] ?? hit.action) : hit.kind;
		label('#beat', caption + (hit.points && !demo && mode >= 2 ? '  +' + hit.points : ''));
		beat.dataset.who = String(hit.who);
	}
	const grip = state.lead === 0 && state.action[0] === 'Clinch';
	const top = state.lead === 0 && state.action[0] === 'Control';
	const held = state.lead === 1 && ['Control', 'Clinch'].includes(state.action[0]);
	label('[data-key="16"] span', armed ? 'Slash' : grip ? 'Knee' : top ? 'Punch' : 'Light');
	label('[data-key="32"] span', armed ? 'Cleave' : grip ? 'Throw' : 'Heavy');
	label('[data-key="64"] span', armed ? 'Bash' : grip || top ? 'Release' : held ? 'Escape' : 'Grab');
	find('[data-key="256"]').classList.toggle('waiting', state.slip[0] > 0);
	find('#stage').dataset.kit = armed ? 'sword' : 'unarmed';
	find('#stage').dataset.hitStop = String(state.hitStop);
	find('#stage').dataset.gap = String(state.gap);
	find('#stage').dataset.canCancel = String(state.canCancel[0]);
	find('#stage').dataset.action = state.action[0];
	find('#stage').dataset.partner = state.action[1];
	if (state.winner !== null) {
		paused = true;
		inputs.clear();
		const who = names[state.winner ^ Number(swap)];
		setOverlay(who + ' wins', 'Deciding move · ' + (labels[hit.action] ?? hit.action), 'Rematch');
	}
}

function step() {
	if (state.winner !== null) return;
	if (demo && demoTick === demo.duration) {
		mat.reset(3, swap, armed);
		demoTick = 0;
	}
	const [a, b] = demo ? sample(demo, demoTick++) : inputs.read();
	mat.step(a, b);
	state = JSON.parse(mat.status());
	sync();
	refresh = true;
}

// Replay from neutral, including counter inputs and both sides of the grip.
// The longest example costs 183 simulation steps and one GPU draw.
function seek(tick: number) {
	if (!demo) return;
	pause(true);
	const frame = Math.round(Math.max(0, Math.min(demo.duration, tick)) * 8) / 8;
	demoTick = Math.floor(frame);
	phase = frame - demoTick;
	mat.reset(3, swap, armed);
	for (let i = 0; i < demoTick; i++) mat.step(...sample(demo, i));
	state = JSON.parse(mat.status());
	sync();
	refresh = true;
}

function inspectJoint(player: number, name: string) {
	focusJoint = { player, name };
	for (const [i, button] of players.entries()) button.setAttribute('aria-pressed', String(i === player));
	jointName.value = name;
	find('#inspected-joint').hidden = !name;
	label('#inspected-joint', name ? '◎ P' + (player + 1) + ' · ' + name.replaceAll('_', ' ') : '');
	refresh = true;
}

function setJoints(value: boolean) {
	showJoints = value;
	jointsButton.setAttribute('aria-pressed', String(value));
	jointCanvas.hidden = jointLegend.hidden = !value;
	if (!value) {
		jointCanvas.width = jointCanvas.height = 1;
		projection = undefined;
	}
	refresh = true;
}

function paintJoints() {
	// Use the last rendered pose, after interpolation and camera projection.
	// The GPU surface may have a different backing resolution from the overlay.
	const data: JointProjection = JSON.parse(mat.joints());
	projection = data;
	if (jointName.options.length === 1) {
		jointOptions(jointName, data.players[0]);
		// Only now can a report link be validated against the rendered rig.
		const { player, name } = focusJoint;
		if (name) inspectJoint(player, data.players[player].joints.some(j => j.name === name) ? name : '');
	}
	const { width, height } = canvas.getBoundingClientRect();
	if (!width || !height) return;
	jointDpr = devicePixelRatio;
	const w = Math.max(1, Math.round(width * jointDpr));
	const h = Math.max(1, Math.round(height * jointDpr));
	if (jointCanvas.width !== w) jointCanvas.width = w;
	if (jointCanvas.height !== h) jointCanvas.height = h;
	const ctx = jointCanvas.getContext('2d');
	if (!ctx) throw Error('Joint overlay needs a 2D canvas.');
	ctx.setTransform(w / width, 0, 0, h / height, 0, 0);
	ctx.clearRect(0, 0, width, height);
	const colors = ['#ffbd6d', '#83cbff'];
	data.players.forEach((player, i) => drawSkeleton(ctx, player, colors[i ^ Number(swap)], {
		scaleX: width / data.width, scaleY: height / data.height, colorDigits: true
	}));
	const { player, name } = focusJoint;
	const point = name && data.players[player].joints.find(j => j.name === name);
	if (point && projected(point)) {
		ctx.beginPath();
		ctx.arc(point.x * width / data.width, point.y * height / data.height, 11, 0, 2 * Math.PI);
		ctx.lineWidth = 5;
		ctx.strokeStyle = '#091214';
		ctx.stroke();
		ctx.lineWidth = 2.5;
		ctx.strokeStyle = '#fff';
		ctx.stroke();
	}
}

function render(time: number) {
	const elapsed = last ? Math.min(100, Math.max(0, time - last)) : 0;
	last = time;
	if (!paused && !dialog.open && !document.hidden) {
		phase += elapsed * mat.hz * (slow ? 0.0005 : 0.001);
		while (phase >= 1 && !paused) {
			step();
			phase -= 1;
		}
		refresh = true;
	}
	if (showJoints && jointDpr !== devicePixelRatio) refresh = true;
	if (refresh) {
		refresh = false;
		try {
			mat.draw(phase, elapsed, reduced.matches, yaw);
		} catch (error) {
			failure(error);
			return;
		}
		if (showJoints) {
			try {
				paintJoints();
			} catch (error) {
				// An unavailable inspection feature must leave gameplay usable.
				console.warn('Joint overlay unavailable', error);
				setJoints(false);
				jointsButton.disabled = true;
				jointsButton.title = 'Joint overlay unavailable';
			}
		}
	}
	requestAnimationFrame(render);
}

function speed() {
	slow = !slow;
	label('#speed', slow ? '½×' : '1×');
	button('#speed').setAttribute('aria-pressed', String(slow));
}

function begin() {
	if (state.winner !== null) reset();
	setOverlay('', '');
	pause(false);
}

for (const [i, el] of modes.entries()) el.onclick = () => { mode = i; reset(); };
button('#swap').onclick = () => {
	swap = !swap;
	if (demo) {
		const frame = reviewTick(), stop = paused;
		reset(demo);
		seek(frame);
		if (!stop) pause(false);
	} else reset();
};
timeline.oninput = () => seek(timeline.valueAsNumber);
button('#prev').onclick = () => seek(reviewTick() - 1);
button('#next').onclick = () => seek(reviewTick() + 1);
button('#speed').onclick = speed;
jointsButton.onclick = () => setJoints(!showJoints);
jointName.onchange = () => inspectJoint(focusJoint.player, jointName.value);
for (const [i, button] of players.entries()) button.onclick = () => inspectJoint(i, focusJoint.name);
for (const [digit, color] of Object.entries(digitColors)) {
	find(`[data-digit="${digit}"]`).style.color = color;
}
button('#reset').onclick = () => reset(demo);
button('#finish').onclick = () => reset();
button('#pause').onclick = () => paused ? begin() : pause(true);
resume.onclick = begin;
function showKit() {
	for (const el of kits) el.setAttribute('aria-pressed', String(el.dataset.kit === (armed ? 'sword' : 'unarmed')));
	document.body.classList.toggle('armed', armed);
	find('#pad .modifiers').hidden = armed;
	label('[data-key="128"] span', armed ? 'Cover' : 'Guard');
	// Preserve the linked motion credits when switching back to unarmed.
	find('#credit').hidden = armed;
	find('#weapon-credit').hidden = !armed;
	find('#unarmed-help').hidden = armed;
	find('#weapon-help').hidden = !armed;
	for (const [id, hands, sword] of [
		['#help-light', 'Light chain', 'Slash'], ['#help-heavy', 'Heavy', 'Cleave'],
		['#help-grab', 'Grab / escape', 'Shield bash'], ['#help-guard', 'Guard / parry', 'Cover / parry']
	] as const) label(id, armed ? sword : hands);
	find('#help-modifiers').hidden = armed;
	const list = find('#moves');
	list.replaceChildren();
	cards.clear();
	let lastGroup = '';
	for (const move of armed ? weaponMoves : moves) {
		if (lastGroup !== move.group) {
			const group = document.createElement('h3');
			group.textContent = move.group;
			lastGroup = move.group;
			list.append(group);
		}
		const el = document.createElement('button');
		const title = document.createElement('span');
		title.textContent = move.name;
		el.append(title);
		for (const [i, key] of move.keys.entries()) {
			if (i) el.append('›');
			const cap = document.createElement('kbd');
			cap.textContent = key;
			el.append(cap);
		}
		el.title = move.tip;
		el.onclick = () => {
			reset(move);
			if (matchMedia('(max-width: 850px)').matches) find('#stage').scrollIntoView({ block: 'start' });
		};
		list.append(el);
		cards.set(move, el);
	}
	label('#count', String(cards.size));
}

for (const el of kits) el.onclick = () => {
	if (!loaded || armed === (el.dataset.kit === 'sword')) return;
	armed = el.dataset.kit === 'sword';
	showKit();
	reset();
	const url = new URL(location.href);
	if (armed) url.searchParams.set('kit', 'sword');
	else url.searchParams.delete('kit');
	url.searchParams.delete('move');
	url.searchParams.delete('tick');
	url.searchParams.delete('joint');
	url.searchParams.delete('player');
	// The standalone file can be opened with a kit query, but file://
	// browsing contexts cannot safely rewrite their query through History.
	if (url.protocol !== 'file:') history.replaceState(null, '', url);
};

for (const [id, credits] of [['#guide', false], ['#licenses', true]] as const) {
	button(id).onclick = () => {
		inputs.clear();
		label('#dialog-title', credits ? 'Credits' : 'Controls');
		find('#help').hidden = credits;
		find('#notices').hidden = !credits;
		dialog.showModal();
	};
}
dialog.onclose = () => { last = 0; };
window.addEventListener('keydown', e => {
	if (!loaded || dialog.open || e.target instanceof HTMLSelectElement || e.repeat || e.ctrlKey || e.metaKey || e.altKey) return;
	if (e.code === 'Escape') paused ? begin() : pause(true);
	if (e.code === 'KeyR') reset(demo);
	if (e.code === 'KeyT') speed();
	if (demo && (e.code === 'Comma' || e.code === 'Period')) {
		seek(reviewTick() + (e.code === 'Period' ? 1 : -1));
	} else if (e.code === 'Period' && paused && overlay.hidden) {
		phase = 0;
		step();
	}
});

let drag: { id: number; x: number; y: number; angle: number; moved: boolean } | undefined;
canvas.onpointerdown = e => {
	if (drag || e.button !== 0) return;
	drag = { id: e.pointerId, x: e.clientX, y: e.clientY, angle: yaw, moved: false };
	canvas.setPointerCapture(e.pointerId);
};
canvas.onpointermove = e => {
	if (drag?.id !== e.pointerId) return;
	if (showJoints && !drag.moved && Math.hypot(e.clientX - drag.x, e.clientY - drag.y) < 5) return;
	drag.moved = true;
	yaw = Math.max(-0.67, Math.min(0.67, drag.angle + (e.clientX - drag.x) * 0.005));
	refresh = true;
};
canvas.onpointerup = e => {
	if (drag?.id !== e.pointerId || drag.moved || !projection) return;
	const pick = pickJoint(projection, canvas.getBoundingClientRect(), e);
	if (pick) inspectJoint(pick.player, pick.name);
};
canvas.onlostpointercapture = e => { if (drag?.id === e.pointerId) drag = undefined; };
canvas.ondblclick = () => { yaw = 0; refresh = true; };
window.addEventListener('blur', () => {
	inputs.clear();
	if (loaded && !demo && mode > 0) pause(true);
});
document.addEventListener('visibilitychange', () => {
	last = 0;
	inputs.clear();
	if (document.hidden && loaded) pause(true);
});

// GpuApp owns the backing store and its matching depth and color targets.
// A paused mat still needs a new render when its CSS size changes.
new ResizeObserver(() => { refresh = true; }).observe(canvas);

function failure(error: unknown) {
	console.error(error);
	loaded = false;
	setJoints(false);
	jointsButton.disabled = true;
	setOverlay('Unable to open the mat', String(error), 'Retry');
	resume.onclick = () => location.reload();
}

async function boot() {
	mat = await mount(canvas, text => label('#detail', text));
	loaded = true;
	jointsButton.disabled = typeof mat.joints !== 'function';
	if (jointsButton.disabled) jointsButton.title = 'Update the renderer for joint inspection';
	const query = new URLSearchParams(location.search);
	const requested = [...moves, ...weaponMoves].find(m => m.id === query.get('move'));
	armed = requested ? weaponMoves.includes(requested) : query.get('kit') === 'sword';
	swap = (!!requested || armed) && query.get('swap') === '1';
	showKit();
	reset(requested);
	// Review links replay the drill up to a simulation tick, just like the slider.
	const tick = query.get('tick');
	if (requested && tick && /^\d+(?:\.\d+)?$/.test(tick)) seek(Number(tick));
	const joint = query.get('joint');
	if (requested && joint && !jointsButton.disabled) {
		focusJoint = { name: joint, player: query.get('player') === '2' ? 1 : 0 };
		setJoints(true);
	}
	requestAnimationFrame(render);
}
void boot().catch(failure);
