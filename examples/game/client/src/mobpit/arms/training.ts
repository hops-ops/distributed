import type { ArmsHit, GunfireEvent, DuelEvent, RangeHitEvent } from '#mobpit';
import type { MobPitClient } from '../client.ts';
import { wrap } from './command.ts';
import { Drill, WARDEN } from './drill.ts';
import { loadoutAt, gun, isGun } from './loadouts.ts';
import type { feedback } from './feedback.ts';
import {
	CLOSED,
	FREE,
	LIVE,
	OVER,
	READY,
	ROUND,
	WAITING,
	WISH,
	TEAMS,
	Tally,
	decides,
	felt,
	fightersOf,
	modeName,
	refusal,
	sideNames,
	standings,
	tieOf,
	type Fighter,
	type Wish
} from './match.ts';
import { RANGE, WallMarks, atWall, hitLine, onWall } from './range.ts';
import { Recap, recapLines, type Fire } from './recap.ts';
import { TIERS, WardenLog, type Player, type Store } from './warden.ts';
import { destination, RANGE_ZONE, YARD_ZONE } from './yard-site.ts';
import './training.css';

type View = {
	aimYaw(): number;
	aimPitch(): number;
	look(dx: number, dy: number): void;
	setRange(tick: number, fallen: number): void;
};
type Options = {
	pit: MobPitClient;
	fx: ReturnType<typeof feedback>;
	signal: AbortSignal;
	view(): View;
	note(message: string, ms?: number): void;
	sound(): void;
	winningHit(): void;
	ready(): void;
	lockKit(word: number): void;
	unlockKit(): void;
	store?: Store;
	seed(): number;
	params: URLSearchParams;
};
const seconds = (t: number) => Math.ceil(Math.max(0, t));
const text = (e: HTMLElement, s: string) => {
	if (e.textContent !== s) e.textContent = s;
};
const formatClock = (time: number) => Math.floor(seconds(time) / 60) + ':' + String(seconds(time) % 60).padStart(2, '0');

export function training(o: Options) {
	const { pit, fx } = o;
	const el = document.createElement('aside');
	el.className = 'fp-training';
	el.hidden = true;
	el.innerHTML = `<strong></strong><b></b><p></p><table class="fp-standings" aria-label="Match statistics" hidden>
		<thead><tr><th>Fighter</th><th>HP</th><th>Acc.</th><th>Heads</th><th>Dmg</th><th>Wins</th></tr></thead>
		<tbody></tbody></table>
    <svg viewBox="-150 -240 300 240" role="img" aria-label="Current and previous group on the recoil wall" hidden>
    <path fill="none" stroke="#9bafb847" d="M-150 -120H150 M0 0V-240"/><g></g></svg>
    <small></small>`;
	document.querySelector('.fp-field')!.append(el);
	const get = (s: string) => el.querySelector<HTMLElement>(s)!;
	const title = get('strong'),
		info = get('b'),
		desc = get('p'),
		foot = get('small'),
		board = get('.fp-standings'),
		chart = get('svg');
	const log = new WardenLog(o.store);
	const recap = new Recap();
	const results = new Map<number, Tally>();
	const known = new Map<number, string>();
	const marks = new WallMarks();
	let match: DuelEvent | undefined,
		fighters: Fighter[] = [],
		mine: Fighter | undefined;
	let last: RangeHitEvent | undefined,
		lastAt = 0,
		clock = 0,
		until = 0,
		hits = 0,
		downs = 0;
	let tick = 0,
		tickAt = 0,
		fallen = 0,
		wish: Wish | undefined,
		initial = true;
	let drill: Drill | undefined,
		tier = 0;
	let me: Player | undefined,
		tab = false;
	let waitingForTurn: number | undefined;
	try {
		tier = Math.max(0, Math.min(TIERS.length - 1, Number(o.store?.getItem('mobpit.arms.tier')) | 0));
	} catch {
		/* session only */
	}
	const player = () => pit.hello()?.entity;
	const here = () => destination(pit.room());
	const local = (zone: string) => pit.room() === zone;
	// Warden practice is private. During a real round, bystanders
	// cannot obscure the sight picture or mask a fighter's footsteps.
	function present(id: number) {
		if (id === player()) return true;
		// Peer filtering runs just before the first local update starts the drill.
		if (drill || (initial && here() === 'yard' && o.params.has('warden'))) return false;
		return !mine || !match || match.phase === WAITING || fighters.some((f) => f.entity === id && !f.gone);
	}
	fx.audience(present, (id) => felt(drill || match?.phase !== LIVE ? undefined : tieOf(fighters, player(), id)));
	const tally = (f: Fire) => {
		const id = player();
		if (!me || id === undefined) return;
		if (
			f.by === id &&
			f.hits.some(
				(h) => h.kind === 5 && h.down && h.target !== id && (drill ? h.target === WARDEN : decides(fighters, id, h.target))
			)
		)
			o.winningHit();
		recap.heard(f, id, me, (i) => (i === WARDEN ? drill?.name : known.get(i)), performance.now());
	};
	function score(by: number, hits: readonly ArmsHit[], fire?: GunfireEvent) {
		if (match?.phase !== LIVE) return;
		const shooter = fighters.find((f) => f.entity === by && !f.gone);
		if (!shooter) return;
		let row = results.get(by);
		if (!row) {
			row = new Tally();
			results.set(by, row);
		}
		if (fire?.step === 0) {
			const id = loadoutAt(fire.slot);
			if (isGun(id)) row.fired(fire.shot, gun(id).pellets);
		}
		for (const hit of hits) {
			if (fighters.some((f) => f.entity === hit.target && f.side !== shooter.side)) row.wound(hit, fire?.shot, hit.round);
		}
	}
	function setTier(next: number) {
		tier = Math.max(0, Math.min(TIERS.length - 1, next));
		try {
			o.store?.setItem('mobpit.arms.tier', String(tier));
		} catch {
			/* session only */
		}
	}
	const request = (w: Wish) => {
		wish = w;
		o.sound();
	};
	function start() {
		const entity = player();
		if (!me || entity === undefined || mine || here() !== 'yard') return;
		fx.clearRound();
		drill = new Drill(
			{
				fx,
				entity,
				log,
				tier,
				seed: o.seed() || 0x738ba2,
				tally,
				finished(won) {
					setTier(tier + (won ? 1 : -1));
				},
				ready() {
					recap.life();
					request(WISH.practise);
				}
			},
			me
		);
	}
	function leave() {
		if (mine) request(WISH.leave);
		if (drill) {
			drill = undefined;
			fx.clearRound();
			recap.life();
			o.note('Practice ended');
		}
	}
	function action(code: string, shift = false, down = true) {
		const place = here();
		if (place === 'field') return false;
		if (code === 'Tab') {
			tab = down;
			return true;
		}
		if (!down) return false;
		if (place === 'range') {
			if (code === 'KeyJ') {
				request(WISH.practise);
				o.note('Ammunition replenished');
				return true;
			}
			if (code === 'KeyY') {
				marks.clear();
				hits = downs = 0;
				last = undefined;
				showMarks();
				o.note('Score reset');
				return true;
			}
			return false;
		}
		if (code === 'KeyY' && !mine && !drill) {
			setTier((tier + 1) % TIERS.length);
			o.note('Warden ' + TIERS[tier].rank);
			return true;
		}
		if (!['KeyJ', 'KeyN', 'KeyU'].includes(code)) return false;
		if (drill?.phase === OVER && code === 'KeyJ') {
			start();
			return true;
		}
		if (mine && match?.phase === OVER) {
			if (code === 'KeyJ') {
				request(WISH.ask);
				o.note('Rematch requested');
			}
			return true;
		}
		if (mine || drill) {
			if (code === 'KeyJ') leave();
			return true;
		}
		if (code === 'KeyJ' && shift) start();
		else request(code === 'KeyN' ? WISH.teams : code === 'KeyU' ? WISH.free : WISH.ask);
		return true;
	}
	function align(yaw: number) {
		const v = o.view();
		v.look(-wrap(yaw - v.aimYaw()) / 0.0025, v.aimPitch() / 0.0025);
	}

	function showMarks() {
		const dots = chart.querySelector('g')!;
		dots.replaceChildren();
		for (const [group, colour] of [
			[marks.previous, '#789294'],
			[marks.current, '#ffc771']
		] as const) {
			for (const [x, y] of group) {
				const dot = document.createElementNS('http://www.w3.org/2000/svg', 'circle');
				dot.setAttribute('cx', String(x * 100));
				dot.setAttribute('cy', String(-y * 100));
				dot.setAttribute('r', '3.3');
				dot.setAttribute('fill', colour);
				dots.append(dot);
			}
		}
	}
	pit.on('rangeState', (r, zone) => {
		if (zone !== RANGE_ZONE || !local(zone)) return;
		tick = r.tick;
		fallen = r.fallen;
		tickAt = performance.now();
	});
	pit.on('rangeHit', (r, zone) => {
		if (zone !== RANGE_ZONE || r.by !== player() || !local(zone)) return;
		last = r;
		lastAt = performance.now();
		hits++;
		if (r.down) downs++;
	});
	pit.on('gunfire', (r, zone) => {
		if (!local(zone) || r.source) return;
		if (zone === RANGE_ZONE && r.by === player()) {
			for (const h of r.hits)
				if (h.kind === 1 && onWall(h.x, h.y, h.z)) {
					marks.add(h.x - RANGE.wall.x, h.z - RANGE.floor - RANGE.wall.foot, performance.now());
					showMarks();
				}
		}
		if (zone !== YARD_ZONE) return;
		if (drill) drill.shot(r);
		else {
			score(r.by, r.hits, r);
			if (mine) tally(r);
		}
	});
	pit.on('thrown', (r, zone) => {
		if (zone !== YARD_ZONE || !local(zone)) return;
		if (drill) drill.blast(r);
		else if (r.hits.length) {
			score(r.by, r.hits);
			if (mine) tally({ ...r, slot: 0, weapon: 'Grenade' });
		}
	});
	pit.on('bash', (r, zone) => {
		if (zone !== YARD_ZONE || !local(zone) || drill || !present(r.by)) return;
		score(r.by, [r.hit]);
		if (mine) tally({ ...r, slot: 0, hits: [r.hit], weapon: 'Bash' });
	});
	pit.on('matchRefused', (r, zone) => {
		if (local(zone)) o.note(refusal(r.reason, r.limit), 3500);
	});
	pit.on('duel', (r, zone) => {
		if (zone !== YARD_ZONE || !local(zone)) return;
		const before = match?.phase;
		if (r.phase === CLOSED || (r.phase === READY && r.round === 1 && before !== READY)) results.clear();
		if (r.phase === CLOSED) {
			o.unlockKit();
			match = mine = undefined;
			fighters = [];
			if (!drill) recap.life();
			known.clear();
			return;
		}
		match = r;
		fighters = fightersOf(r, known);
		mine = fighters.find((f) => f.entity === player() && !f.gone);
		until = performance.now() + r.ms;
		if (!mine || r.phase === OVER) o.unlockKit();
		if (mine) {
			drill = undefined;
			if (r.phase === LIVE && before !== LIVE) {
				const accepted = r.fighters[fighters.indexOf(mine)].kit;
				o.lockKit(accepted);
			}
			if (r.phase === READY && before !== READY) {
				o.ready();
				fx.clearRound();
				const i = fighters.indexOf(mine);
				waitingForTurn = r.mode === FREE ? undefined : mine.side === 0 ? 0 : Math.PI;
				if (r.mode === FREE && i >= 0) waitingForTurn = NaN;
				recap.life();
			}
			if (before !== r.phase && r.phase !== WAITING) o.sound();
		}
	});

	function range(now: number, p: Player) {
		const ctx = pit.client.authority;
		// The network clock and interpolation delay match the one sent on
		// each volley. The event supplies a bounded fallback during startup.
		const elapsed = Math.max(0, Math.min(400, now - tickAt));
		let t = tick + elapsed * 0.03;
		if (ctx && tickAt) {
			const input = pit.client.inputContext(ctx);
			const at = ctx.connection.serverNow() - (input?.interpolationDelayMs ?? 0);
			const aligned = tick + (at - ctx.connection.tickTime(tick)) * 0.03;
			if (Math.abs(aligned - t) < 14) t = aligned;
		}
		clock = t;
		o.view().setRange(t, fallen);
		const wall = atWall(p.x, p.y);
		chart.toggleAttribute('hidden', !wall);
		text(title, wall ? 'Recoil wall' : 'Fathom Range');
		if (wall) {
			text(info, `${marks.current.length} on board`);
			text(desc, 'Gold    Current burst\nGrey    Previous burst');
		} else if (last && now - lastAt < 5300) {
			const h = hitLine(last);
			text(info, h.target + (last.down ? '   /   Down' : ''));
			text(desc, `${h.region}   ·   ${h.damage} damage\n${h.distance}   ·   ${h.time}`);
		} else {
			text(info, `${hits} hits   /   ${downs} down`);
			text(desc, 'Orange fixed   ·   Cyan moving\n10   /   25   /   50   /   100 m\n←   Recoil wall   6.5 m');
		}
		text(foot, 'J  Refill    Y  Reset    L  Travel');
	}
	let lastBoard = '';
	function showResults() {
		const rows = drill
			? [
					{ label: 'You', me: true, hp: drill.health, rounds: drill.scores[0], tally: drill.stats[0] },
					{ label: drill.name, me: false, hp: drill.brain.hp, rounds: drill.scores[1], tally: drill.stats[1] }
				]
			: match
				? standings(match.mode, fighters, match.score, player()).map((r) => ({
						label: (match!.mode === TEAMS ? (r.side ? 'E · ' : 'W · ') : '') + r.name,
						me: r.me,
						hp: r.gone ? -1 : r.health,
						rounds: r.rounds,
						tally: results.get(r.entity)
					}))
				: [];
		const signature = JSON.stringify(rows);
		if (signature === lastBoard) return;
		lastBoard = signature;
		const body = board.querySelector('tbody')!;
		body.replaceChildren();
		for (const { label, me, hp, rounds, tally } of rows) {
			const tr = body.insertRow();
			if (me) tr.className = 'self';
			for (const value of [
				label,
				hp < 0 ? 'Out' : Math.ceil(hp),
				tally?.accuracy ?? '—',
				tally?.heads ?? 0,
				tally?.damage ?? 0,
				rounds
			]) {
				tr.insertCell().textContent = String(value);
			}
		}
	}

	function yard(now: number) {
		const phase = drill?.phase ?? match?.phase;
		const left = drill?.left ?? (until - now) / 1000;
		const score = drill?.scores ?? match?.score ?? [];
		const sides = drill ? ['You', drill.name] : match ? sideNames(match.mode, fighters) : [];
		board.hidden = phase === undefined || (!tab && phase !== OVER);
		if (!board.hidden) showResults();
		if (phase === undefined) {
			text(title, 'Fathom Yard');
			text(info, 'First to three');
			text(desc, `J   Duel      N   Teams      U   Free-for-all\nShift + J   Warden ${TIERS[tier].rank}   ·   Y   Tier`);
			text(foot, 'L   Loadout and travel');
			return;
		}
		text(title, drill ? drill.name + '   /   Practice' : match ? modeName(match.mode) : 'Fathom Yard');
		if (phase === WAITING) {
			text(info, (mine ? 'Joined' : 'Join') + `   ·   ${fighters.length} / ${match!.limit}`);
			text(desc, until > now ? `Starting in ${seconds(left)} s` : mine ? 'Waiting for another fighter' : 'J   Join match');
			text(foot, mine ? 'J   Leave      Tab   Roster' : 'Tab   Roster');
			return;
		}
		const took = drill?.took ?? match?.took ?? 0;
		const round = drill?.round ?? match?.round ?? 1;
		const winner = sides[took];
		const heading =
			phase === READY
				? `Ready   ·   ${seconds(left)}`
				: phase === OVER
					? `${winner ?? 'Nobody'} won`
					: phase === ROUND
						? winner
							? `${winner} took round ${round}`
							: 'Round drawn'
						: `Round ${round}   ·   ${formatClock(left)}`;
		text(info, heading);
		const show = recap.card && (phase === ROUND || phase === OVER || mine?.health === 0);
		if (show && recap.card) {
			const c = recapLines(recap.card);
			text(desc, `${c.who}    ·    ${c.how}\n${c.where}     ${c.damage}`);
		} else if (score.length <= 2) {
			text(desc, sides.map((s, i) => s + '   ' + (score[i] ?? 0)).join('      /      '));
		} else text(desc, mine ? `${mine.name}    /    ${score[mine.side] ?? 0} rounds` : `${fighters.length} fighters`);
		text(
			foot,
			drill
				? phase === OVER
					? `J   Rematch   ·   Warden ${TIERS[tier].rank}`
					: 'J   Leave practice      Tab   Scores'
				: mine && phase === OVER
					? 'J   Rematch'
					: (mine ? 'J   Leave      ' : 'Watching      ') + 'Tab   Scores'
		);
	}
	return {
		action,
		results: () => log.byTier(),
		leave,
		changed() {
			if (mine && (match?.phase === WAITING || match?.phase === READY) && wish === undefined) wish = WISH.edit;
		},
		selection(playersReady: () => boolean) {
			if (wish === undefined || wish === WISH.practise || wish === WISH.leave) return;
			// Leave the wish queued until we can draw everyone in the match.
			if (!playersReady()) return null;
			const action = wish + 10;
			wish = undefined;
			return action;
		},
		get pending() {
			return wish !== undefined;
		},
		get hold() {
			return drill
				? drill.phase !== LIVE
				: !!(mine && match && match.phase !== WAITING && (match.phase !== LIVE || mine.health <= 0));
		},
		get inMatch() {
			return !!drill || !!mine;
		},
		get health() {
			return drill ? Math.ceil(drill.health) : mine?.health;
		},
		get warden() {
			return drill?.actor();
		},
		get pattern() {
			return here() === 'range' && !!me && atWall(me.x, me.y);
		},
		peer(id: number) {
			const fighter = fighters.find((f) => f.entity === id && !f.gone);
			const tie = tieOf(fighters, player(), id);
			return { tie, health: fighter?.health, hidden: !present(id) };
		},
		strike() {
			if (me) drill?.bash(me);
		},
		gear() {
			const w = wish;
			wish = undefined;
			return w === undefined ? 0 : w + 10;
		},
		update(now: number, dt: number, p: Player, armed: boolean) {
			const place = here();
			el.hidden = !armed || place === 'field';
			if (place === 'field') return;
			me = p;
			if (initial && armed) {
				align(place === 'yard' ? 0 : Math.PI / 2);
				initial = false;
				if (place === 'yard' && o.params.has('warden')) {
					tier = Math.max(0, Math.min(2, (Number(o.params.get('warden')) || 1) - 1));
					start();
				}
			}
			if (place === 'range') {
				range(now, p);
				return;
			}
			if (waitingForTurn !== undefined) {
				align(Number.isNaN(waitingForTurn) ? Math.atan2(-p.y, -p.x) : waitingForTurn);
				waitingForTurn = undefined;
			}
			if (drill) {
				drill.step(dt, p);
				if (drill.finished) {
					drill = undefined;
					fx.clearRound();
				}
			}
			yard(now);
		},
		diagnostics() {
			return {
				place: here(),
				tick: clock,
				fallen,
				last,
				hits,
				downs,
				marks: marks.current.length,
				phase: match?.phase,
				score: match ? Array.from(match.score) : undefined,
				me: mine,
				fighters,
				results: Object.fromEntries(results),
				recap: recap.card,
				warden: drill?.diagnostics()
			};
		}
	};
}
