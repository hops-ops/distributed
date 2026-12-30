import { HabitatSound } from '../habitat-sound.ts';
import type { Instruments } from './state.ts';
import { padPressed } from '../../shared/input.ts';
import { approachHint, arrivals, course, hoverCue, nextDestination, waypoints, type Course } from './navigation.ts';
import { canEngage, type Cruise } from './cruise.ts';
import { flightFeedback } from './feedback.ts';
import './flight.css';

const typeName = (slot: number) => slot % 2 ? 'K-61' : 'NX 42';
const machine = (slot: number) => slot % 2 ? 'Helicopter' : 'Plane';
const digits = (n: number) => String(Math.round(n)).padStart(3, '0');
const wrap = (n: number) => ((n % 360) + 360) % 360;
const put = (e: HTMLElement, value: string) => {
	if (e.textContent !== value) e.textContent = value;
};
type Project = (x: number, y: number, up: number) => Float64Array;

function guidance(s: Instruments, pad: boolean, route: Course | undefined, hasFlown: boolean): [string, string] {
	const use = pad ? 'Y' : 'F';
	const lift = pad ? 'RT' : 'Space';
	const lower = pad ? 'LT' : 'Shift';
	const heli = s.slot % 2 === 1;
	if (!s.slot) {
		if (s.door < 0) return ['', 'Pilot seat occupied'];
		if (s.door) return [use, `Hold to board   ·   ${typeName(s.door)}`];
		if (!s.closest) return ['', 'All aircraft in use'];
		return [pad ? 'L' : 'WASD', 'Walk to a pilot door'];
	}
	if (s.phase === 1) return ['', 'Boarding'];
	if (!s.air && s.speed < .42 && s.door < 0 && (s.phase === 2 || s.phase === 3)) {
		if (s.phase === 2) return [pad ? 'X' : 'R', 'Door blocked   ·   Start to reposition'];
		return [heli ? lift : pad ? 'L ↑' : 'W', heli ? 'Door blocked   ·   Lift to level ground' : 'Door blocked   ·   Taxi clear'];
	}
	if (s.phase === 2) return [pad ? 'X' : 'R', heli ? 'Start turbine' : 'Start engine'];
	if (s.phase === 4) return ['', 'Shutting down'];
	if (s.phase === 5) return ['', 'Climbing out'];
	if (s.phase === 6) return ['', 'Impact   ·   Returning to the field'];
	if (s.boundary) return ['', 'Airspace limit   ·   Turning inland'];
	if (s.cut) {
		if (!s.air) {
			if (s.speed >= .42) return heli ? ['', 'Engine off   ·   Skids sliding'] : ['B', 'Brake to a stop'];
			if (s.damage > 0) return [use, 'Hard landing   ·   Hold to exit'];
			if (s.door >= 0) return [use, 'Hold to shut down and exit'];
			return [pad ? 'X' : 'R', 'Door blocked   ·   Restart to reposition'];
		}
		if (heli && s.height < 4.2 && s.climb < -2.4) return [lift, 'Flare   ·   Cushion touchdown'];
		if (s.damage > 0) return [heli ? lower : '', heli ? 'Rotor strike   ·   Lower collective' : 'Wing strike   ·   Land ahead'];
		if (heli && s.rpm < .84) return [lower, 'Autorotation   ·   Lower collective'];
		return [pad ? 'X' : 'R', heli ? 'Autorotation   ·   Restart turbine' : 'Gliding   ·   Restart engine'];
	}
	if ((heli && s.rpm < .88) || (!heli && s.rpm < .22)) return ['', heli ? 'Rotors spooling up' : 'Engine starting'];
	if (s.air) {
		if (!heli && (s.airspeed < 14.8 || s.stall > .28)) return [pad ? 'L ↑' : 'W', 'Stall   ·   Lower nose and add power'];
		// The collective governor is already reducing the normal descent
		// rate below ten metres. Warn only if that reduction is late.
		if (s.height < (heli ? 3.5 : 8) && s.climb < -5.1) return [lift, heli ? 'Arrest descent' : 'Flare'];
		const approach = route && approachHint(s, route, pad);
		if (approach) return approach;
		if (!heli && s.height < 28 && s.climb < -0.6 && s.speed < 43) {
			return [pad ? 'L ↓ + LT' : 'S + Shift', 'Reduce power to land'];
		}
		if (s.height < 5 && s.climb <= 0 && heli) return [lower, 'Lower onto the skids'];
		return ['', ''];
	}
	if (s.ticks > 0 || (hasFlown && s.speed < .42)) return [use, 'Hold to shut down and exit'];
	if (heli) return [lift, 'Raise collective to lift off'];
	if (s.speed >= .42 && s.power < .18) return ['B', 'Brake to a stop'];
	if (s.airspeed >= 17) return [lift, 'Rotate   ·   Ease the nose up'];
	if (s.speed < .42 && s.power < .1) return [pad ? 'L ↑' : 'W', 'Advance throttle'];
	return ['', 'Rotate at 34 kt'];
}

function bindings(s: Instruments, pad: boolean): string[][] {
	const active = s.phase === 2 || s.phase === 3;
	const heli = !!(s.slot % 2);
	const keys = (keyboard: string, gamepad: string, action: string) => [pad ? gamepad : keyboard, action];
	const view = keys('V', 'R3', s.slot ? 'Camera' : 'View');
	if (!s.slot) return [keys('Drag', 'R', 'Look'), keys('F', 'Y', 'Hold to board'), view];
	if (!active) return [];
	const list = [
		keys(heli ? 'WASD' : 'W / S', 'L' + (heli ? '' : ' ↕'), heli ? 'Cyclic' : 'Throttle'),
		...heli ? [] : [keys('A / D', 'L ↔', s.air ? 'Bank' : 'Steer')],
		keys('Q / E', 'LB / RB', 'Yaw'),
		keys('Space / Shift', 'RT / LT', heli ? 'Lift' : 'Pitch'),
		...heli || s.air ? [] : [keys('B', 'B', 'Brake')],
		view
	];
	if (s.phase === 3 && !s.damage) {
		if (s.cut) list.push(keys('R', 'X', 'Restart'));
		else if (s.air) list.push(keys('K', '↓', 'Cut engine'));
	}
	if (!s.air && s.speed < .42 && s.door >= 0) list.push(keys('F', 'Y', 'Hold to exit'));
	return list;
}

/** The overlay projects the actual step and never supplies a boarding
 * action. Its only interactive controls are navigation and presentation. */
export function flightDisplay(canvas: HTMLCanvasElement, signal: AbortSignal, host: boolean, market?: string) {
	const root = document.createElement('div');
	root.className = 'ks';
	root.innerHTML = `
		<header>
			<svg class="ks-emblem" viewBox="0 0 58 42" aria-hidden="true">
				<path d="M2 6h18l9 18 9-18h18l-5 6H42L29 36 16 12H7zm8 10h6l4 7h-4zm38 0h-6l-4 7h4zM26 2h6l-3 12z" fill="currentColor"/>
			</svg>
			<div><small>Mob Pit &nbsp; / &nbsp; Airfield</small><strong>Kestrel Sound</strong></div>
		</header>
		<nav>
			<button class="ks-dusk" type="button" aria-label="Dusk lighting" aria-pressed="false" aria-keyshortcuts="L" title="Fly at dusk (L)">
				<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round" stroke-width="1.75" width="19" height="19" aria-hidden="true">
					<path d="M20.5 14.3A9 9 0 0 1 9.7 3.5a8.9 8.9 0 1 0 10.8 10.8Z"/><path d="M16 3v6m-3-3h6"/>
				</svg>
			</button>
			<button class="ks-volume" type="button" aria-label="Sound" aria-pressed="false" title="Sound">
				<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round" stroke-width="1.75" width="19" height="19" aria-hidden="true">
					<path d="M2 9h4l6-5v16l-6-5H2z"/><path class="ks-waves" d="M15 8q4 4 0 8m3-11q7 7 0 14"/><path class="ks-silent" d="m16 9 6 6m-6 0 6-6"/>
				</svg>
			</button>
			<button class="ks-guide" title="Show or hide instruments" type="button" aria-pressed="true"><kbd>H</kbd> HUD</button>
			<a class="ks-atlas" href="${host ? '/pit?airfield=0' : '/'}">Leave field <span>↗</span></a>
		</nav>
		<div class="ks-compass" hidden><div class="ks-tape"></div><b></b></div>
		<div class="ks-nav" hidden><i>▲</i><span></span></div>
		<div class="ks-localizer" hidden><i></i><b></b></div>
		<div class="ks-hover" hidden aria-label="Hover position"><i></i><b></b><em></em></div>
		<div class="ks-instruments" hidden>
			<div class="ks-name"><span></span><span class="ks-wind"></span></div>
			<div class="ks-data">
				<div><small>Airspeed</small><b data-ks="speed"></b> KT</div>
				<div><small>Height</small><b data-ks="height"></b> M</div>
				<div><small>Vertical</small><b data-ks="climb"></b> M/S</div>
			</div>
			<div class="ks-engine"><span></span><i></i><b></b></div>
		</div>
		<div class="ks-prompt" hidden role="status"><kbd></kbd><span></span><i></i></div>
		<div class="ks-controls"></div>`;
	document.body.append(root);
	document.body.classList.add('ks-field');
	document.title = 'Kestrel Sound · Mob Pit';
	signal.addEventListener('abort', () => { root.remove(); document.body.classList.remove('ks-field'); });
	const el = (selector: string) => root.querySelector<HTMLElement>(selector)!;
	const region = el('header strong');
	const prompt = el('.ks-prompt');
	const button = el('.ks-prompt kbd');
	const hint = el('.ks-prompt span');
	const progress = el('.ks-prompt i');
	const nav = el('.ks-nav');
	const navIcon = el('.ks-nav i');
	const navTitle = el('.ks-nav span');
	const localizer = el('.ks-localizer');
	const deviation = el('.ks-localizer b');
	const hover = el('.ks-hover');
	const aim = el('.ks-hover i');
	const drift = el('.ks-hover b');
	const trend = el('.ks-hover em');
	const controls = el('.ks-controls');
	const name = el('.ks-name span');
	const gauges = el('.ks-instruments');
	const compass = el('.ks-compass');
	const tape = el('.ks-tape');
	const head = el('.ks-compass b');
	const speed = el('[data-ks="speed"]');
	const height = el('[data-ks="height"]');
	const climb = el('[data-ks="climb"]');
	const power = el('.ks-engine b');
	const bar = el('.ks-engine i');
	const engine = el('.ks-engine span');
	const leave = el('.ks-atlas');
	const guide = el('.ks-guide');
	const sound = new HabitatSound(signal, true);
	const volume = el('.ks-volume');
	let enabled = false;
	let gesture = true;
	try { gesture = localStorage.getItem('mobpit-flight-mute') !== 'yes'; } catch { /* session preference */ }
	const listen = (on: boolean) => {
		enabled = on;
		volume.setAttribute('aria-pressed', String(on));
		volume.title = on ? 'Mute sound' : 'Enable sound';
		if (!on) return sound.stop();
		sound.volume(.66);
		void sound.start().catch(() => {
			enabled = false;
			volume.setAttribute('aria-pressed', 'false');
			volume.title = 'Audio unavailable. Click to retry.';
		});
	};
	const unlock = (event: Event) => {
		if (!gesture || root.hidden || (event.target instanceof Element && event.target.closest('a, button, input, dialog'))) return;
		gesture = false;
		listen(true);
	};
	window.addEventListener('keydown', unlock, { signal });
	window.addEventListener('pointerdown', unlock, { signal });
	volume.addEventListener('click', () => {
		gesture = false;
		listen(!enabled);
		try { localStorage.setItem('mobpit-flight-mute', enabled ? 'no' : 'yes'); } catch { /* session preference */ }
		volume.blur();
	}, { signal });
	const markers = Array.from({ length: 4 }, () => {
		const e = document.createElement('div');
		e.className = 'ks-marker';
		e.hidden = true;
		e.innerHTML = '<span></span><i></i>';
		root.append(e);
		return { e, label: e.querySelector('span')! };
	});
	for (let mark = -60; mark <= 420; mark += 5) {
		const tick = document.createElement('i');
		const direction = wrap(mark);
		tick.style.left = `${mark * 5}px`;
		if (!(mark % 15)) tick.textContent = ({ 0: 'N', 90: 'E', 180: 'S', 270: 'W' } as Record<number, string>)[direction] ?? digits(direction);
		tape.append(tick);
	}
	const wind = el('.ks-wind');
	const feedback = flightFeedback();
	let listing = '';
	let show = true;
	let next = 0;
	let selected = false;
	let lastSlot = 0;
	let hasFlown = false;
	const lighting = el('.ks-dusk');
	let dusk = false;
	let padDusk = false;
	const toggleDusk = () => {
		dusk = !dusk;
		lighting.setAttribute('aria-pressed', String(dusk));
		lighting.title = dusk ? 'Fly in daylight (L)' : 'Fly at dusk (L)';
	};
	lighting.addEventListener('click', () => { toggleDusk(); lighting.blur(); }, { signal });
	let padNext = false;
	let padUse = false;
	let atGate = false;
	function enterMarket() {
		if (!market || !atGate || root.hidden) return;
		atGate = false;
		location.assign(market);
	}
	const toggle = () => {
		show = !show;
		root.classList.toggle('ks-clean', !show);
		guide.setAttribute('aria-pressed', String(show));
	};
	const cycle = () => {
		if (!lastSlot) return;
		selected = true;
		next = nextDestination(next, lastSlot);
	};
	guide.addEventListener('click', () => { toggle(); guide.blur(); }, { signal });
	window.addEventListener('keydown', (event) => {
		if (event.repeat || event.ctrlKey || event.metaKey || event.altKey || root.hidden) return;
		if (event.code === 'KeyH') toggle();
		if (event.code === 'KeyL') toggleDusk();
		if (event.code === 'KeyM') cycle();
		if (event.code === 'KeyF') enterMarket();
	}, { signal });
	return {
		get dusk() { return dusk; },
		destination() { return waypoints[next]; },
		visible(visible: boolean) {
			if (root.hidden === visible) {
				root.hidden = !visible;
				sound.volume(visible ? .66 : .13);
			}
		},
		sound(view: { soundFrame(): Float32Array }) {
			if (enabled) sound.update(view);
		},
		update(s: Instruments, pad: boolean, cruise: Cruise, first: boolean, fx: number, fy: number, project: Project) {
			const mounted = !!s.slot;
			const flying = mounted && (s.phase === 2 || s.phase === 3);
			const heli = !!(s.slot % 2);
			root.dataset.phase = String(s.phase);
			root.dataset.slot = String(s.slot);
			root.classList.toggle('ks-cockpit', first && mounted);
			root.classList.toggle('ks-flying', mounted);
			leave.hidden = mounted;
			if (s.slot !== lastSlot) {
				lastSlot = s.slot;
				next = heli ? 2 : 3;
				selected = false;
			}
			// Keep the landing prompt when the overlay is toggled during a flight.
			hasFlown = s.phase === 3 && (s.air || hasFlown);
			const up = padPressed(12);
			if (up && !padNext) cycle();
			padNext = up;
			const left = padPressed(14);
			if (left && !padDusk && !root.hidden) toggleDusk();
			padDusk = left;
			const gate = market ? arrivals(s) : undefined;
			atGate = !!gate?.enter;
			const use = padPressed(3);
			if (use && !padUse) enterMarket();
			padUse = use;
			feedback(s, pad && !root.hidden);
			if (!show) return;
			put(region, s.x < -14200 ? 'Coppercross' : Math.abs(s.x + 8334) < 1420 ? 'Breakwater' :
				s.x < -3100 ? 'West Passage' : 'Kestrel Sound');
			const route = flying && (selected || s.air) ? course(s, next) : undefined;
			const engaged = cruise === 'engaged';
			const available = !!route && canEngage(s, route);
			let [key, text] = guidance(s, pad, route, hasFlown);
			if (gate?.enter) {
				key = pad ? 'Y' : 'F';
				text = 'Enter Coppercross market';
			} else if (gate && !s.door) {
				key = pad ? 'L' : 'WASD';
				text = 'Walk to the arrivals hall';
			}
			if (!text && s.air) {
				if (cruise === 'released') text = 'Manual control   ·   Approach ahead';
				if (cruise === 'busy') text = 'Release flight controls to engage cruise';
				if (cruise === 'unavailable') text = s.slot % 2
					? 'Cruise needs 22 m clearance and a 2.2 km leg'
					: 'Cruise needs 22 m clearance and a long east–west leg';
			}
			prompt.hidden = !text;
			button.hidden = !key;
			put(button, key);
			put(hint, text);
			progress.style.transform = `scaleX(${s.phase === 0 || s.phase === 2 || s.phase === 3 ? Math.min(1, s.ticks / 12) : 0})`;
			prompt.classList.toggle('ks-alert', s.phase === 6 || s.cut || s.boundary || text.startsWith('Door blocked') || text.startsWith('Stall') || text === 'Flare' || text === 'Arrest descent');
			const keyset = [s.slot, s.phase, s.air, s.speed < .42, s.door < 0, s.cut, !!s.damage, pad, available, engaged].join('-');
			if (listing !== keyset) {
				listing = keyset;
				const list = bindings(s, pad);
				if (flying) list.push([pad ? '↑' : 'M', 'Destination']);
				if (available || engaged) list.push([pad ? '→' : 'J', engaged ? 'Disconnect' : 'Cruise']);
				controls.replaceChildren(...list.map(([shortcut, label]) => {
					const row = document.createElement('span');
					const kbd = document.createElement('kbd');
					kbd.textContent = shortcut;
					row.append(kbd, label);
					return row;
				}));
			}
			gauges.hidden = compass.hidden = !flying;
			nav.hidden = true;
			localizer.hidden = !route?.runway || engaged;
			nav.classList.toggle('ks-cruise', engaged);
			hover.hidden = true;
			if (flying) {
				put(name, `${typeName(s.slot)}   /   ${machine(s.slot)}`);
				const from = wrap(Math.round(270 - Math.atan2(s.windNorth, s.windEast) * 180 / Math.PI));
				put(wind, `Wind ${digits(from)}°  ${Math.round(Math.hypot(s.windEast, s.windNorth) * 1.94384)} kt`);
				put(speed, String(Math.round(s.airspeed * 1.94384)));
				put(height, String(Math.round(s.height)));
				put(climb, (s.climb > .05 ? '+' : '') + s.climb.toFixed(1));
				const amount = heli || s.rpm < .22 || s.cut ? s.rpm : s.power;
				put(engine, s.cut ? (heli ? 'Free rotor' : 'Prop RPM') : heli ? 'Rotor RPM' : s.rpm < .22 ? 'RPM' : 'Throttle');
				bar.style.setProperty('--fill', (100 * amount).toFixed(1) + '%');
				put(power, Math.round(amount * 100) + '%');
				put(head, digits(s.heading));
				tape.style.transform = `translateX(${-s.heading * 5}px)`;
				if (route) {
					const { site, runway, distance, bearing } = route;
					nav.hidden = false;
					if (runway && !engaged) {
						const { remaining, end, cross } = runway;
						const label = remaining > 0 ? Math.round(remaining) + ' m to threshold' : 'Over runway';
						put(navTitle, `${site.name}   /   RWY ${end}   ·   ${label}`);
						deviation.style.transform = `translateX(${Math.max(-59, Math.min(59, cross * 3.8))}px)`;
						localizer.classList.toggle('ks-aligned', Math.abs(cross) < 3.5);
					} else if (heli && s.air && distance < 96) {
						const { pad: target, stop, settled } = hoverCue(s, route);
						hover.hidden = false;
						hover.classList.toggle('ks-settled', settled);
						aim.style.transform = `translate(${29*target.x}px,${29*target.y}px)`;
						drift.style.transform = `translate(${29*stop.x}px,${29*stop.y}px)`;
						trend.style.transform = `rotate(${Math.atan2(stop.y, stop.x)}rad) scaleX(${Math.hypot(stop.x, stop.y)})`;
						const above = route.height >= 0 ? 'above' : 'below';
						put(navTitle, `${site.name}   ·   ${Math.round(distance)} m   /   ${Math.round(Math.abs(route.height))} m ${above}`);
					} else {
						const range = distance >= 1000 ? (distance / 1000).toFixed(1) + ' km' : Math.round(distance) + ' m';
						const closure = ((site.x - s.x) * s.vx + (site.y - s.y) * s.vy) / Math.max(distance, 1);
						const seconds = Math.round(distance / Math.max(1, closure));
						const eta = distance > 1200 && closure > 10 ? '   ·   ' + Math.floor(seconds / 60) + ':' + String(seconds % 60).padStart(2, '0') : '';
						put(navTitle, `${engaged ? 'CRUISE   /   ' : ''}${site.name}   /   ${site.strip}    ·    ${range}${eta}`);
					}
					navIcon.style.transform = `rotate(${bearing}rad)`;
				}
			}
			const visible = new Set<number>();
			if (!mounted && !s.door) {
				for (let i = 0; i < s.anchors.length; i += 5) {
					const slot = s.anchors[i], x = s.anchors[i+1], y = s.anchors[i+2], z = s.anchors[i+3];
					const d = Math.hypot(x - s.x, y - s.y);
					if (d > 19 && slot !== s.closest || s.anchors[i+4]) continue;
					const pt = project(x, y, z + .28);
					const marker = markers[slot - 1];
					if (!marker || pt.length !== 2 || pt[0] < 65 || pt[0] > canvas.clientWidth - 65) continue;
					visible.add(slot);
					marker.e.style.transform = `translate3d(${pt[0]}px,${pt[1]}px,0) translate(-50%,0)`;
					put(marker.label, typeName(slot) + '  ·  ' + Math.max(1, Math.round(d)) + ' m');
				}
				if (!visible.size && s.closest) {
					nav.hidden = false;
					put(navTitle, `${typeName(s.closest)}   ·   ${Math.round(s.distance)} m`);
					navIcon.style.transform = `rotate(${Math.atan2(fy, fx) - s.bearing}rad)`;
				}
			}
			if (gate) {
				nav.hidden = false;
				put(navTitle, gate.enter ? 'Coppercross   /   Arrivals' : `Coppercross market   ·   ${Math.round(gate.distance)} m`);
				navIcon.style.transform = `rotate(${Math.atan2(fy, fx) - gate.bearing}rad)`;
			}
			markers.forEach(({ e }, i) => {e.hidden = !visible.has(i + 1);});
		}
	};
}
